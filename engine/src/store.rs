//! The copy of an account on this computer: one SQLite file, which the
//! windows, the service and the command line all use. What Todoist said
//! (`object`) and what still has to go there (`command`) are kept apart,
//! so an answer can't overwrite a change that hasn't been sent, and
//! taking a refused change out brings the old value back.
//!
//! Every write is one transaction, flushed to the disk before it returns.

use std::{
    collections::{HashMap, HashSet},
    fs::{File, TryLockError},
    path::{Path, PathBuf},
    time::Duration,
};

use olo_sync::Mutex;
use rusqlite::{Connection, OptionalExtension as _, Transaction, TransactionBehavior, params};
use serde_json::{Value, json};

use crate::{
    command::{Command, Queued, State, apply, joined, new_id},
    model::{Id, Task, ViewOption, World, id_of, text, yes},
};

/// The version of this file's format.
const FORMAT: i64 = 1;

/// How long Todoist surely remembers a command's ID, less a day.
const REMEMBERED: i64 = 13 * 24 * 60 * 60;

/// Why the copy couldn't be read or written.
#[derive(Debug, Clone, PartialEq)]
pub enum Trouble {
    /// A newer version of the app wrote this file.
    Newer,
    DiskFull,
    Other(String),
}

impl std::fmt::Display for Trouble {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Trouble::Newer => f.write_str("a newer version of Tickbox made this copy"),
            Trouble::DiskFull => f.write_str("the disk is full"),
            Trouble::Other(e) => f.write_str(e),
        }
    }
}

impl From<rusqlite::Error> for Trouble {
    fn from(e: rusqlite::Error) -> Trouble {
        match e.sqlite_error_code() {
            Some(rusqlite::ErrorCode::DiskFull) => Trouble::DiskFull,
            _ => Trouble::Other(e.to_string()),
        }
    }
}

impl From<std::io::Error> for Trouble {
    fn from(e: std::io::Error) -> Trouble {
        if e.kind() == std::io::ErrorKind::StorageFull { Trouble::DiskFull } else { Trouble::Other(e.to_string()) }
    }
}

type Result<T> = std::result::Result<T, Trouble>;

/// How sure we are of an object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    Known,
    /// A full answer left it out. It stays as it was while Todoist is
    /// asked about it.
    Unconfirmed,
    /// Todoist says it isn't there, without saying it was deleted. It is
    /// kept, out of the lists, until the person removes it.
    Missing,
    /// Todoist said `is_deleted`. Its row stays, empty, so that a window
    /// learns of it.
    Deleted,
}

impl Standing {
    fn from_code(n: i64) -> Standing {
        [Standing::Known, Standing::Unconfirmed, Standing::Missing].get(n as usize).copied().unwrap_or(Standing::Deleted)
    }
}

#[derive(Debug, Clone)]
pub struct Row {
    pub kind: String,
    pub id: Id,
    pub json: Value,
    pub standing: Standing,
}

/// What a window reads: the rows that changed since it last looked, and
/// the queue as it is now.
#[derive(Debug, Default)]
pub struct News {
    pub change: i64,
    pub rows: Vec<Row>,
    pub done: Vec<Value>,
    pub queue: Vec<Queued>,
    pub temp: HashMap<Id, Id>,
    pub meta: HashMap<String, String>,
}

/// What an answer did.
#[derive(Debug, Default, PartialEq)]
pub struct Settled {
    pub refused: usize,
    /// Commands Todoist couldn't carry out now: they go again.
    pub again: usize,
    /// Seconds Todoist asked to wait.
    pub wait: Option<i64>,
    /// Accepted commands whose object hasn't come yet.
    pub unseen: usize,
    pub full: bool,
}

pub struct Store {
    pub folder: PathBuf,
    db: Mutex<Connection>,
}

/// The lists in an answer, and how one of each is told apart.
const LISTS: &[&str] = &[
    "items",
    "projects",
    "sections",
    "labels",
    "notes",
    "project_notes",
    "reminders",
    "filters",
    "view_options",
    "user_item_orders",
    "collaborators",
    "collaborator_states",
    "live_notifications",
    "completed_info",
    "workspaces",
    "workspace_users",
    "workspace_filters",
    "folders",
    "project_view_options_defaults",
    "locations",
];

/// Single objects in an answer.
const SINGLES: &[&str] = &["user", "user_settings", "user_plan_limits", "stats", "settings_notifications", "role_actions", "live_notifications_last_read_id"];

/// What can be asked for by its ID when a full answer leaves it out.
pub const ASKABLE: &[&str] = &["items", "projects", "sections", "labels", "notes", "project_notes", "reminders", "filters", "folders", "workspaces"];

fn id_in(kind: &str, v: &Value) -> Option<String> {
    let joined = |keys: &[&str]| {
        let parts: Vec<String> = keys.iter().filter_map(|k| id_of(v, k)).map(|i| i.to_string()).collect();
        (!parts.is_empty()).then(|| parts.join(":"))
    };
    match kind {
        "view_options" | "project_view_options_defaults" => Some(ViewOption::name(text(v, "view_type"), v.get("object_id").or_else(|| v.get("project_id")).and_then(Value::as_str))),
        "user_item_orders" => Some(format!("{}:{}", text(v, "scope"), id_of(v, "item_id")?)),
        "collaborator_states" => joined(&["project_id", "user_id"]),
        "workspace_users" => joined(&["workspace_id", "user_id"]),
        "completed_info" => joined(&["project_id", "section_id", "item_id"]),
        // (A location is a list: its name and two figures.)
        "locations" => v.as_array().map(|l| l.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("|")).filter(|s| !s.is_empty()),
        _ => id_of(v, "id").map(|i| i.to_string()),
    }
}

impl Store {
    /// The copy in this folder, made when there is none. The folder is
    /// readable by this person alone.
    pub fn open(folder: &Path) -> Result<Store> {
        use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(folder)?;
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))?;
        let path = folder.join("copy.db");
        let db = Connection::open(&path)?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
        db.busy_timeout(Duration::from_secs(10))?;
        let format: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if format > FORMAT {
            return Err(Trouble::Newer);
        }
        // (FULL: a change is on the disk when `enqueue` returns, also when
        // the power goes right after.)
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL;")?;
        if format < FORMAT {
            let new = db.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get::<_, i64>(0))? == 0;
            if !new {
                // The file as it was, next to it, before it is converted.
                db.execute("VACUUM INTO ?1", [folder.join(format!("copy-{format}.db")).to_string_lossy()])?;
            }
            db.execute_batch(&format!(
                "BEGIN IMMEDIATE;
                 CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;
                 CREATE TABLE IF NOT EXISTS object(kind TEXT NOT NULL, id TEXT NOT NULL, json TEXT NOT NULL, standing INTEGER NOT NULL, change INTEGER NOT NULL, PRIMARY KEY(kind, id)) WITHOUT ROWID;
                 CREATE INDEX IF NOT EXISTS object_change ON object(change);
                 CREATE TABLE IF NOT EXISTS completed(id TEXT PRIMARY KEY, json TEXT NOT NULL, at TEXT NOT NULL, change INTEGER NOT NULL) WITHOUT ROWID;
                 CREATE TABLE IF NOT EXISTS command(seq INTEGER PRIMARY KEY AUTOINCREMENT, uuid TEXT NOT NULL UNIQUE, kind TEXT NOT NULL, args TEXT NOT NULL, temp_id TEXT, state INTEGER NOT NULL, refusal TEXT, made INTEGER NOT NULL, sent INTEGER);
                 CREATE TABLE IF NOT EXISTS temp_id(temp TEXT PRIMARY KEY, id TEXT NOT NULL) WITHOUT ROWID;
                 CREATE TABLE IF NOT EXISTS reminded(key TEXT PRIMARY KEY, shown INTEGER NOT NULL, until INTEGER) WITHOUT ROWID;
                 PRAGMA user_version={FORMAT};
                 COMMIT;"
            ))?;
        }
        Ok(Store { folder: folder.to_owned(), db: Mutex::new(db) })
    }

    /// One write: all of it or none, and other programs told.
    fn write<T>(&self, work: impl FnOnce(&Transaction, i64) -> Result<T>) -> Result<T> {
        let out = {
            let mut db = self.db.lock().unwrap();
            let t = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let change = meta(&t, "change")?.and_then(|c| c.parse::<i64>().ok()).unwrap_or(0) + 1;
            set_meta(&t, "change", &change.to_string())?;
            let out = work(&t, change)?;
            t.commit()?;
            out
        };
        // (Who watches this file reads what changed. Failing to touch it
        // only makes them later.)
        if let Err(e) = std::fs::write(self.marker(), b"") {
            tracing::warn!("couldn't touch {}: {e}", self.marker().display());
        }
        Ok(out)
    }

    /// The file that is touched after each write.
    pub fn marker(&self) -> PathBuf {
        self.folder.join("changed")
    }

    /// Where files wait that comments will send.
    pub fn outbox(&self) -> PathBuf {
        self.folder.join("files")
    }

    /// Only one program syncs at a time. None: another one is at it, and
    /// what it learns arrives through the file.
    pub fn sync_lock(&self) -> Result<Option<File>> {
        let f = File::options().create(true).truncate(false).write(true).open(self.folder.join("sync.lock"))?;
        match f.try_lock() {
            Ok(()) => Ok(Some(f)),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(e)) => Err(e.into()),
        }
    }

    pub fn meta(&self, key: &str) -> Result<Option<String>> {
        Ok(self.db.lock().unwrap().query_row("SELECT value FROM meta WHERE key=?1", [key], |r| r.get(0)).optional()?)
    }

    pub fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        self.write(|t, _| set_meta(t, key, value))
    }

    /// Commands go into the queue, all or none. They are on the disk when
    /// this returns, and come back with the real IDs of things that got
    /// theirs since the person saw them.
    pub fn enqueue(&self, commands: &[Command], now: i64) -> Result<Vec<Command>> {
        self.write(|t, _| {
            let mut commands = commands.to_vec();
            for c in &mut commands {
                let mut trouble = None;
                c.resolve(&mut |id| {
                    real_of(t, id).unwrap_or_else(|e| {
                        trouble = Some(e);
                        None
                    })
                });
                if let Some(e) = trouble {
                    return Err(e);
                }
                t.execute("INSERT INTO command(uuid, kind, args, temp_id, state, made) VALUES(?1, ?2, ?3, ?4, 0, ?5)", params![c.uuid, c.kind, c.args.to_string(), c.temp_id, now])?;
            }
            Ok(commands)
        })
    }

    /// Everything that changed after `since`, read at one moment.
    pub fn news(&self, since: i64) -> Result<News> {
        let mut db = self.db.lock().unwrap();
        let t = db.transaction()?;
        let mut news = News::default();
        let mut rows = t.prepare_cached("SELECT key, value FROM meta")?;
        for r in rows.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
            let (k, v) = r?;
            news.meta.insert(k, v);
        }
        news.change = news.meta.get("change").and_then(|c| c.parse().ok()).unwrap_or(0);
        let mut rows = t.prepare_cached("SELECT kind, id, json, standing FROM object WHERE change > ?1")?;
        for r in rows.query_map([since], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(3)?)))? {
            let (kind, id, json, standing) = r?;
            news.rows.push(Row { kind, id: id.into(), json: serde_json::from_str(&json).unwrap_or(Value::Null), standing: Standing::from_code(standing) });
        }
        let mut rows = t.prepare_cached("SELECT json FROM completed WHERE change > ?1")?;
        for r in rows.query_map([since], |r| r.get::<_, String>(0))? {
            news.done.push(serde_json::from_str(&r?).unwrap_or(Value::Null));
        }
        let mut rows = t.prepare_cached("SELECT temp, id FROM temp_id")?;
        for r in rows.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
            let (temp, id) = r?;
            news.temp.insert(temp.into(), id.into());
        }
        news.queue = queue(&t)?;
        Ok(news)
    }

    pub fn queue(&self) -> Result<Vec<Queued>> {
        let mut db = self.db.lock().unwrap();
        let t = db.transaction()?;
        queue(&t)
    }

    /// The next commands to send, marked as sent. Changes to one thing
    /// that are still waiting are joined first. A command that was sent
    /// too long ago to be sent safely again is set apart, and so is
    /// whatever needs the thing it makes.
    pub fn take(&self, most: usize, most_bytes: usize, now: i64) -> Result<Vec<(Queued, Value)>> {
        self.write(|t, _| {
            let mut all = queue(t)?;
            for q in all.iter_mut().filter(|q| q.state == State::Sent && q.sent.is_some_and(|s| now - s > REMEMBERED)) {
                q.state = State::Asked;
                t.execute("UPDATE command SET state=?2 WHERE seq=?1", params![q.seq, State::Asked.code()])?;
            }
            // Join what waits: into the first change to the same thing, but
            // never past a move or an end of it. (The place it gets after a
            // move was sent before the move, and lost.)
            let mut i = 0;
            while i < all.len() {
                let mut j = i + 1;
                let id = text(&all[i].command.args, "id").to_owned();
                while all[i].state == State::Waiting && j < all.len() {
                    if all[j].state == State::Waiting
                        && let Some(both) = joined(&all[i].command, &all[j].command)
                    {
                        t.execute("UPDATE command SET args=?2 WHERE seq=?1", params![all[i].seq, both.args.to_string()])?;
                        t.execute("DELETE FROM command WHERE seq=?1", [all[j].seq])?;
                        all[i].command = both;
                        all.remove(j);
                    } else if !id.is_empty() && all[j].command.is_about(&id) {
                        break;
                    } else {
                        j += 1;
                    }
                }
                i += 1;
            }
            let mut held: Vec<Id> = Vec::new();
            let mut out: Vec<(Queued, Value)> = Vec::new();
            let mut bytes = 0;
            for at in 0..all.len() {
                let q = &all[at];
                let file_waits = q.command.args.pointer("/file_attachment/~path").is_some();
                let blocked = matches!(q.state, State::Asked | State::Refused) || file_waits || held.iter().any(|h| q.command.names(h));
                if blocked {
                    held.extend(q.command.temp_id.as_deref().map(Id::from));
                    continue;
                }
                if q.state == State::Accepted {
                    continue;
                }
                let wire = q.command.wire(&before(t, &all[..at], &q.command)?);
                // (As the form field it becomes, where a quote takes three bytes.)
                let size = crate::net::escape(&wire.to_string()).len() + 3;
                if out.len() == most || (!out.is_empty() && bytes + size > most_bytes) {
                    break;
                }
                bytes += size;
                t.execute("UPDATE command SET state=?2, sent=coalesce(sent, ?3) WHERE seq=?1", params![q.seq, State::Sent.code(), now])?;
                out.push((Queued { state: State::Sent, sent: q.sent.or(Some(now)), ..q.clone() }, wire));
            }
            Ok(out)
        })
    }

    /// An answer: its objects, the real IDs, what became of each command
    /// and the new sync token, in one transaction. `sent` are the commands
    /// the request carried.
    pub fn settle(&self, answer: &Value, sent: &[Queued], now: i64) -> Result<Settled> {
        self.write(|t, change| {
            let mut out = Settled { full: yes(answer, "full_sync"), ..Settled::default() };
            // Those Todoist accepted in an earlier round: this answer is
            // newer than they are, so they have done their work.
            t.execute("DELETE FROM command WHERE state=?1", [State::Accepted.code()])?;
            for (temp, real) in answer.get("temp_id_mapping").and_then(Value::as_object).into_iter().flatten() {
                let Some(real) = real.as_str().map(str::to_owned).or_else(|| real.as_i64().map(|n| n.to_string())) else { continue };
                t.execute("INSERT OR REPLACE INTO temp_id(temp, id) VALUES(?1, ?2)", [temp, &real])?;
                for mut q in queue(t)? {
                    if q.command.rename(temp, &real) {
                        t.execute("UPDATE command SET args=?2 WHERE seq=?1", params![q.seq, q.command.args.to_string()])?;
                    }
                }
            }
            let seen = objects(t, answer, change, out.full)?;
            let status = answer.get("sync_status");
            let mut fallen: Vec<i64> = Vec::new();
            for q in sent {
                // (Refused with what it needs, whose reason is the one to
                // tell.)
                if fallen.contains(&q.seq) {
                    continue;
                }
                let Some(said) = status.and_then(|s| s.get(&q.command.uuid)) else {
                    out.again += 1;
                    continue;
                };
                if said.as_str() == Some("ok") {
                    let about = q.command.about().map(|id| real(t, &id)).transpose()?;
                    if about.is_some_and(|id| seen.contains(&*id)) {
                        t.execute("DELETE FROM command WHERE seq=?1", [q.seq])?;
                    } else {
                        t.execute("UPDATE command SET state=?2 WHERE seq=?1", params![q.seq, State::Accepted.code()])?;
                        out.unseen += 1;
                    }
                    continue;
                }
                let code = said.get("http_code").and_then(Value::as_i64).unwrap_or(400);
                let wait = said.pointer("/error_extra/retry_after").and_then(Value::as_i64);
                if code >= 500 || code == 429 || wait.is_some() {
                    out.again += 1;
                    out.wait = out.wait.max(wait);
                    continue;
                }
                let all = refuse(t, q.seq, &reason(said))?;
                out.refused += all.len();
                fallen.extend(all);
            }
            if let Some(token) = answer.get("sync_token").and_then(Value::as_str) {
                set_meta(t, "sync_token", token)?;
            }
            set_meta(t, "synced", &now.to_string())?;
            Ok(out)
        })
    }

    /// A command that can't be sent as it is (its file is gone, the guard
    /// won't let it out for good).
    pub fn refuse(&self, seq: i64, why: &str) -> Result<usize> {
        self.write(|t, _| Ok(refuse(t, seq, why)?.len()))
    }

    /// The file of a comment has been sent: the comment names it now.
    pub fn uploaded(&self, seq: i64, attachment: &Value) -> Result<()> {
        self.write(|t, _| {
            for mut q in queue(t)?.into_iter().filter(|q| q.seq == seq) {
                q.command.args["file_attachment"] = attachment.clone();
                t.execute("UPDATE command SET args=?2 WHERE seq=?1", params![seq, q.command.args.to_string()])?;
            }
            Ok(())
        })
    }

    /// The person lets a change go: it, and what was done to the thing it
    /// would have made.
    pub fn discard(&self, seq: i64) -> Result<()> {
        self.write(|t, _| {
            for seq in with_dependents(t, seq)? {
                t.execute("DELETE FROM command WHERE seq=?1", [seq])?;
            }
            Ok(())
        })
    }

    /// The person wants a change sent again. A refused one goes as a new
    /// request, one that may have arrived long ago under its old ID.
    pub fn retry(&self, seq: i64) -> Result<()> {
        self.write(|t, _| {
            let all = queue(t)?;
            for seq in with_dependents(t, seq)? {
                let refused = all.iter().any(|q| q.seq == seq && q.state == State::Refused);
                if refused {
                    t.execute("UPDATE command SET state=0, refusal=NULL, sent=NULL, uuid=?2 WHERE seq=?1", params![seq, new_id()])?;
                } else {
                    t.execute("UPDATE command SET state=0, sent=NULL WHERE seq=?1", [seq])?;
                }
            }
            Ok(())
        })
    }

    /// Takes commands back that haven't left yet: all of them, or none
    /// when one has. True when they are gone.
    pub fn withdraw(&self, uuids: &[String]) -> Result<bool> {
        self.write(|t, _| {
            let all = queue(t)?;
            let mine: Vec<&Queued> = all.iter().filter(|q| uuids.contains(&q.command.uuid)).collect();
            if mine.len() != uuids.len() || mine.iter().any(|q| q.state != State::Waiting) {
                return Ok(false);
            }
            for q in mine {
                for seq in with_dependents(t, q.seq)? {
                    t.execute("DELETE FROM command WHERE seq=?1", [seq])?;
                }
            }
            Ok(true)
        })
    }

    /// What a full answer left out, to be asked for one by one.
    pub fn unconfirmed(&self) -> Result<Vec<(String, Id)>> {
        let db = self.db.lock().unwrap();
        let mut rows = db.prepare_cached("SELECT kind, id FROM object WHERE standing=1")?;
        let found = rows.query_map([], |r| Ok((r.get::<_, String>(0)?, Id::from(r.get::<_, String>(1)?))))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(found)
    }

    /// What Todoist said about one that was asked for: the object, or
    /// that it doesn't know it.
    pub fn answered(&self, kind: &str, id: &str, said: Option<&Value>) -> Result<()> {
        self.write(|t, change| {
            match said {
                Some(v) => {
                    // (It may answer under the key it knows it by.)
                    if id_in(kind, v).as_deref() == Some(id) {
                        keep(t, kind, v, change)?;
                    } else {
                        t.execute("UPDATE object SET standing=0, change=?3 WHERE kind=?1 AND id=?2", params![kind, id, change])?;
                    }
                }
                None => _ = t.execute("UPDATE object SET standing=2, change=?3 WHERE kind=?1 AND id=?2", params![kind, id, change])?,
            }
            Ok(())
        })
    }

    /// The person removes something Todoist no longer has.
    pub fn forget(&self, kind: &str, id: &str) -> Result<()> {
        self.write(|t, change| {
            t.execute("UPDATE object SET json='null', standing=3, change=?3 WHERE kind=?1 AND id=?2 AND standing=2", params![kind, id, change])?;
            Ok(())
        })
    }

    /// Completed tasks fetched from Todoist's archive.
    pub fn keep_completed(&self, tasks: &[Value]) -> Result<()> {
        self.write(|t, change| {
            for v in tasks {
                keep(t, "items", v, change)?;
            }
            Ok(())
        })
    }

    /// Archived projects fetched on their own: a sync leaves them out.
    pub fn keep_objects(&self, kind: &str, found: &[Value]) -> Result<()> {
        self.write(|t, change| {
            for v in found {
                keep(t, kind, v, change)?;
            }
            Ok(())
        })
    }

    /// Reminders that were shown, by their key, and until when each is
    /// snoozed.
    pub fn reminded(&self) -> Result<HashMap<String, Option<i64>>> {
        let db = self.db.lock().unwrap();
        let mut rows = db.prepare_cached("SELECT key, until FROM reminded")?;
        let found = rows.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<HashMap<_, _>>>()?;
        Ok(found)
    }

    /// Written down before it is shown, so that a restart doesn't show it
    /// twice. Those of 60 days ago are let go.
    pub fn set_reminded(&self, keys: &[(String, Option<i64>)], now: i64) -> Result<()> {
        self.write(|t, _| {
            for (key, until) in keys {
                t.execute("INSERT OR REPLACE INTO reminded(key, shown, until) VALUES(?1, ?2, ?3)", params![key, now, until])?;
            }
            t.execute("DELETE FROM reminded WHERE shown < ?1", [now - 60 * 24 * 60 * 60])?;
            Ok(())
        })
    }
}

fn meta(t: &Transaction, key: &str) -> Result<Option<String>> {
    Ok(t.query_row("SELECT value FROM meta WHERE key=?1", [key], |r| r.get(0)).optional()?)
}

fn set_meta(t: &Transaction, key: &str, value: &str) -> Result<()> {
    t.execute("INSERT OR REPLACE INTO meta(key, value) VALUES(?1, ?2)", [key, value])?;
    Ok(())
}

fn queue(t: &Transaction) -> Result<Vec<Queued>> {
    let mut rows = t.prepare_cached("SELECT seq, uuid, kind, args, temp_id, state, refusal, made, sent FROM command ORDER BY seq")?;
    let all = rows
        .query_map([], |r| {
            Ok(Queued {
                seq: r.get(0)?,
                command: Command { uuid: r.get(1)?, kind: r.get(2)?, args: serde_json::from_str(&r.get::<_, String>(3)?).unwrap_or_else(|_| json!({})), temp_id: r.get(4)? },
                state: State::from_code(r.get(5)?),
                refusal: r.get(6)?,
                made: r.get(7)?,
                sent: r.get(8)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(all)
}

/// The task a label change is about, as Todoist will have it when the
/// command arrives: what it last said, and our own earlier commands.
fn before(t: &Transaction, earlier: &[Queued], c: &Command) -> Result<World> {
    let mut w = World::default();
    if c.args.get("~label+").is_none() && c.args.get("~label-").is_none() {
        return Ok(w);
    }
    let Some(id) = id_of(&c.args, "id") else { return Ok(w) };
    let json: Option<String> = t.query_row("SELECT json FROM object WHERE kind='items' AND id=?1", [&*id], |r| r.get(0)).optional()?;
    if let Some(task) = json.and_then(|j| serde_json::from_str(&j).ok()).and_then(|v| Task::read(&v)) {
        w.tasks.insert(id.clone(), task.into());
    }
    for q in earlier.iter().filter(|q| q.shows() && q.command.about().as_ref() == Some(&id)) {
        apply(&mut w, &q.command, q.made);
    }
    Ok(w)
}

fn real_of(t: &Transaction, id: &str) -> Result<Option<String>> {
    Ok(t.query_row("SELECT id FROM temp_id WHERE temp=?1", [id], |r| r.get(0)).optional()?)
}

fn real(t: &Transaction, id: &str) -> Result<Id> {
    Ok(real_of(t, id)?.map_or_else(|| id.into(), Id::from))
}

/// A command and every later one that names the thing it makes.
fn with_dependents(t: &Transaction, seq: i64) -> Result<Vec<i64>> {
    let all = queue(t)?;
    let mut found = vec![seq];
    let mut makes: Vec<String> = all.iter().filter(|q| q.seq == seq).filter_map(|q| q.command.temp_id.clone()).collect();
    for q in all.iter().filter(|q| q.seq > seq) {
        if makes.iter().any(|m| q.command.names(m)) {
            found.push(q.seq);
            makes.extend(q.command.temp_id.clone());
        }
    }
    Ok(found)
}

fn refuse(t: &Transaction, seq: i64, why: &str) -> Result<Vec<i64>> {
    let all = with_dependents(t, seq)?;
    for seq in &all {
        t.execute("UPDATE command SET state=?2, refusal=?3 WHERE seq=?1", params![seq, State::Refused.code(), why])?;
    }
    Ok(all)
}

/// Todoist's reason, in its words: the longer explanation when it gives
/// one.
fn reason(said: &Value) -> String {
    let explained = said.pointer("/error_extra/explanation").and_then(Value::as_str);
    let short = said.get("error").and_then(Value::as_str);
    explained.or(short).unwrap_or("Unknown error").to_owned()
}

/// One object, as it came. Completed tasks go to a table of their own,
/// and one Todoist says is deleted leaves an empty row.
fn keep(t: &Transaction, kind: &str, v: &Value, change: i64) -> Result<Option<String>> {
    let Some(id) = id_in(kind, v) else { return Ok(None) };
    let put = |json: &str, standing: i64| t.execute("INSERT OR REPLACE INTO object(kind, id, json, standing, change) VALUES(?1, ?2, ?3, ?4, ?5)", params![kind, id, json, standing, change]);
    if yes(v, "is_deleted") {
        put("null", 3)?;
        if kind == "items" {
            t.execute("DELETE FROM completed WHERE id=?1", [&id])?;
        }
    } else if kind == "items" && (yes(v, "checked") || !text(v, "completed_at").is_empty()) {
        // (The archive's answers have the time and not always the mark.)
        let mut v = v.clone();
        v["checked"] = json!(true);
        put("null", 3)?;
        t.execute("INSERT OR REPLACE INTO completed(id, json, at, change) VALUES(?1, ?2, ?3, ?4)", params![id, v.to_string(), text(&v, "completed_at"), change])?;
    } else {
        put(&v.to_string(), 0)?;
        if kind == "items" {
            t.execute("DELETE FROM completed WHERE id=?1", [&id])?;
        }
    }
    Ok(Some(id))
}

/// Every object in an answer; the IDs of those that were in it. After a
/// full answer, what it left out is marked, never removed.
fn objects(t: &Transaction, answer: &Value, change: i64, full: bool) -> Result<HashSet<String>> {
    let mut seen = HashSet::new();
    for kind in LISTS {
        let Some(found) = answer.get(*kind) else { continue };
        let all: Vec<&Value> = match found {
            Value::Array(a) => a.iter().collect(),
            Value::Object(m) => m.values().filter(|v| v.is_object()).collect(),
            _ => continue,
        };
        for v in all {
            if let Some(id) = keep(t, kind, v, change)? {
                seen.insert(id);
            }
        }
        if full && ASKABLE.contains(kind) {
            // (What this answer had was just written with this change.)
            t.execute("UPDATE object SET standing=1, change=?2 WHERE kind=?1 AND standing=0 AND change < ?2", params![kind, change])?;
        }
    }
    for kind in SINGLES {
        if let Some(v) = answer.get(*kind).filter(|v| !v.is_null()) {
            let mut v = v.clone();
            if *kind == "user"
                && let Some(user) = v.as_object_mut()
            {
                // Todoist puts the account's token in here, and an address
                // that holds another one. Neither is ever written down.
                user.remove("token");
                user.remove("websocket_url");
            }
            t.execute("INSERT OR REPLACE INTO object(kind, id, json, standing, change) VALUES(?1, '', ?2, 0, ?3)", params![kind, v.to_string(), change])?;
        }
    }
    Ok(seen)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, Store) {
        let d = tempfile::tempdir_in("/var/tmp").unwrap();
        let s = Store::open(&d.path().join("a")).unwrap();
        (d, s)
    }

    /// A newer version's file is left exactly as it is.
    #[test]
    fn an_older_app_leaves_a_newer_file_alone() {
        let (_d, s) = store();
        let folder = s.folder.clone();
        s.db.lock().unwrap().execute_batch("PRAGMA user_version=99; PRAGMA wal_checkpoint(TRUNCATE);").unwrap();
        drop(s);
        let was = std::fs::read(folder.join("copy.db")).unwrap();
        assert_eq!(Store::open(&folder).err(), Some(Trouble::Newer));
        assert_eq!(std::fs::read(folder.join("copy.db")).unwrap(), was);
    }

    /// The account's token arrives inside Todoist's `user` object. No byte
    /// of the files on the disk holds it.
    #[test]
    fn the_token_in_the_user_object_is_not_written() {
        let (_d, s) = store();
        s.settle(&json!({"sync_token": "t1", "user": {"id": "7", "full_name": "Ada", "token": "s3cr3tt0k3n", "websocket_url": "wss://x/?token=0th3rs3cr3t"}}), &[], 1).unwrap();
        let news = s.news(0).unwrap();
        assert_eq!(text(&news.rows[0].json, "full_name"), "Ada");
        for f in std::fs::read_dir(&s.folder).unwrap() {
            let bytes = std::fs::read(f.unwrap().path()).unwrap();
            for secret in ["s3cr3tt0k3n", "0th3rs3cr3t"] {
                assert!(!bytes.windows(secret.len()).any(|w| w == secret.as_bytes()));
            }
        }
    }
}
