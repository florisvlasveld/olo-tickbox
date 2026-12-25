//! One round with Todoist: files that comments wait for, then the
//! changes that wait, then what is new there; until nothing waits. A
//! crash anywhere in it loses nothing: a command is marked as sent
//! before it is, and goes again with the same ID when no answer was
//! stored.

use std::{path::Path, sync::OnceLock, time::Instant};

use jiff::{Timestamp, ToSpan as _, Zoned, tz::TimeZone};
use serde_json::{Value, json};

use crate::{
    command::State,
    model::{Id, World, id_of, text},
    net::{Api, Fault, Guard, escape},
    store::{ASKABLE, Store, Trouble},
};

/// Every kind there is: a new one is stored too, for a later version.
const KINDS: &[&str] = &["all"];

/// Raised when the copy starts to keep something it left out before.
/// Todoist tells only what changed, so a copy an older Tickbox made is
/// then read in full, once.
const READS: &str = "2";

/// Commands in one request, and their bytes: Todoist's limits are 100 and
/// 1 MiB.
const MOST: usize = 100;
const MOST_BYTES: usize = 900 << 10;

/// Objects asked about one by one in one round.
const MOST_ASKED: usize = 100;

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Report {
    pub sent: usize,
    pub refused: usize,
    /// Changes Todoist will be asked again to make.
    pub again: usize,
    pub full: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Failure {
    /// Another program of ours is at it: its result arrives through the
    /// store.
    Busy,
    Net(Fault),
    Store(Trouble),
}

impl From<Trouble> for Failure {
    fn from(t: Trouble) -> Failure {
        Failure::Store(t)
    }
}

impl From<Fault> for Failure {
    fn from(f: Fault) -> Failure {
        Failure::Net(f)
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Failure::Busy => f.write_str("another sync is running"),
            Failure::Net(e) => e.fmt(f),
            Failure::Store(e) => e.fmt(f),
        }
    }
}

/// Now, in this computer's zone. `TICKBOX_NOW` sets another start for a
/// test or a picture, and the clock goes on from there.
pub fn clock() -> Zoned {
    static FROM: OnceLock<Option<(Zoned, Instant)>> = OnceLock::new();
    let set = FROM.get_or_init(|| Some((std::env::var("TICKBOX_NOW").ok()?.parse().ok()?, Instant::now())));
    match set {
        Some((z, at)) => z.saturating_add(jiff::Span::new().seconds(at.elapsed().as_secs() as i64)),
        None => Timestamp::now().to_zoned(TimeZone::system()),
    }
}

pub fn now() -> i64 {
    clock().timestamp().as_second()
}

/// One round. `stop` is asked between requests.
pub fn round(store: &Store, api: &Api, now: i64, stop: &dyn Fn() -> bool) -> Result<Report, Failure> {
    let Some(_lock) = store.sync_lock()? else { return Err(Failure::Busy) };
    if let Some(until) = store.meta("wait_until")?.and_then(|u| u.parse::<i64>().ok()).filter(|u| *u > now) {
        return Err(Fault::Wait(until - now).into());
    }
    let done = rounds(store, api, now, stop);
    if let Err(Failure::Net(Fault::Wait(s))) = &done {
        store.set_meta("wait_until", &(now + s).to_string())?;
    }
    done
}

fn rounds(store: &Store, api: &Api, now: i64, stop: &dyn Fn() -> bool) -> Result<Report, Failure> {
    let mut report = Report::default();
    let writes = api.guard != Guard::ReadOnly;
    if writes {
        send_files(store, api, &mut report)?;
    }
    // (Each turn either sends something new or reads what is left: the
    // bound is for a server that never settles.)
    for _ in 0..200 {
        if stop() {
            return Err(Fault::Stopped.into());
        }
        let taken = if writes { store.take(MOST, MOST_BYTES, now)? } else { Vec::new() };
        let known = store.meta("reads")?.as_deref() == Some(READS);
        let token = store.meta("sync_token")?.filter(|_| known).unwrap_or_else(|| "*".into());
        let (commands, wires): (Vec<_>, Vec<_>) = taken.into_iter().unzip();
        let within = |c: &Value, project: &str| in_project(store, c, project);
        let answer = match api.sync(&token, KINDS, &wires, &within) {
            Ok(a) => a,
            Err(Fault::Guarded(why)) => {
                // The guard names the first it won't let out. Each of
                // those stays here, refused with its reason; the rest go
                // in the next turn.
                let mut kept = 0;
                for (q, w) in commands.iter().zip(&wires) {
                    if let Err(Fault::Guarded(why)) = check(api, w, &within) {
                        kept += store.refuse(q.seq, &why)?;
                    }
                }
                if kept == 0 {
                    return Err(Fault::Guarded(why).into());
                }
                report.refused += kept;
                continue;
            }
            // A token Todoist no longer takes: everything is read anew.
            // (Asked once more without the commands, to know which of the
            // two it didn't take.)
            Err(Fault::Refused(400, why)) if token != "*" => match api.sync(&token, KINDS, &[], &within) {
                Err(Fault::Refused(400, _)) => {
                    store.set_meta("sync_token", "*")?;
                    continue;
                }
                Err(e) => return Err(e.into()),
                Ok(a) => {
                    store.settle(&a, &[], now)?;
                    return Err(Fault::Refused(400, why).into());
                }
            },
            Err(e) => return Err(e.into()),
        };
        let first = token == "*" && store.meta("synced")?.is_none();
        let settled = store.settle(&answer, &commands, now)?;
        report.sent += commands.len() - settled.again;
        report.again = settled.again;
        report.refused += settled.refused;
        report.full |= settled.full;
        if settled.full && !known {
            store.set_meta("reads", READS)?;
        }
        if let Some(s) = settled.wait {
            return Err(Fault::Wait(s.clamp(1, 3600)).into());
        }
        if settled.full && !first {
            completed_since(store, api, now)?;
        }
        // (A full answer names the teams and not who is in them.)
        if settled.full && answer.get("workspaces").and_then(Value::as_array).is_some_and(|w| !w.is_empty()) {
            store.keep_objects("workspace_users", &crate::web::team(api)?)?;
        }
        // Something failed at Todoist's side: the next round tries again.
        // Otherwise go on while there was something to send, until every
        // accepted change has come back.
        if settled.again > 0 || (commands.is_empty() && settled.unseen == 0 && !settled.full) {
            break;
        }
    }
    confirm(store, api, stop)?;
    Ok(report)
}

fn check(api: &Api, command: &Value, within: &dyn Fn(&Value, &str) -> bool) -> Result<(), Fault> {
    api.lets(std::slice::from_ref(command), within).map_err(Fault::Guarded)
}

/// Whether a command is about something in this project, and leaves it
/// there: for the guard's narrow mode.
fn in_project(store: &Store, c: &Value, project: &str) -> bool {
    let args = &c["args"];
    if text(c, "type").starts_with("view_options_") {
        return text(args, "view_type").eq_ignore_ascii_case("project") && text(args, "object_id") == project;
    }
    if text(c, "type") == "project_update" {
        return text(args, "id") == project && args.as_object().is_some_and(|a| a.keys().all(|k| k == "id" || k == "view_style"));
    }
    let Ok(book) = crate::Book::open(store) else { return false };
    let known = |w: &World, id: &Id| -> Option<Id> {
        let task = |id: &Id| w.tasks.get(id).or_else(|| w.done.get(id)).map(|t| t.project.clone());
        task(id)
            .or_else(|| w.sections.get(id).map(|s| s.project.clone()))
            .or_else(|| w.notes.get(id).and_then(|n| n.project.clone().or_else(|| task(n.task.as_ref()?))))
            .or_else(|| w.reminders.get(id).and_then(|r| task(&r.task)))
    };
    // Where a thing is, is what Todoist last said. What is shown has the
    // waiting changes in it, and with them a task that is only on its way
    // into the project; it is asked for things made here alone.
    let of = |id: &str| -> Option<Id> {
        let id = book.now(id);
        known(&book.base, &id).or_else(|| known(&book.shown, &id))
    };
    // Every ID it names has to be the project or something in it.
    let mut named = false;
    for key in ["id", "item_id", "parent_id", "section_id", "project_id"] {
        if let Some(id) = id_of(args, key) {
            named = true;
            if &*id != project && of(&id).as_deref() != Some(project) {
                return false;
            }
        }
    }
    let lists = ["items", "sections"].iter().filter_map(|k| args.get(*k)).filter_map(Value::as_array).flatten();
    for v in lists {
        named = true;
        if of(text(v, "id")).as_deref() != Some(project) {
            return false;
        }
    }
    named
}

/// Files first: the comment that carries one can't go before Todoist has
/// it.
fn send_files(store: &Store, api: &Api, report: &mut Report) -> Result<(), Failure> {
    for q in store.queue()?.into_iter().filter(|q| q.state == State::Waiting) {
        let Some(f) = q.command.args.get("file_attachment").filter(|f| f.get("~path").is_some()) else { continue };
        let path = Path::new(text(f, "~path"));
        match api.upload(path, text(f, "file_name"), text(f, "file_type")) {
            Ok(v) => {
                store.uploaded(q.seq, &v)?;
                let _ = std::fs::remove_file(path);
            }
            Err(Fault::Refused(_, why)) => report.refused += store.refuse(q.seq, &why)?,
            Err(Fault::Unknown) => report.refused += store.refuse(q.seq, "Not Found")?,
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

/// After a full answer, what was completed since the last sync is
/// missing from it. The archive says which those are, a page at a time,
/// so that they needn't be asked for one by one.
fn completed_since(store: &Store, api: &Api, now: i64) -> Result<(), Failure> {
    let waits = store.unconfirmed()?;
    if waits.iter().filter(|(k, _)| k == "items").count() < 3 {
        return Ok(());
    }
    let since = Timestamp::from_second(now).unwrap_or_default().checked_sub((80 * 24).hours()).unwrap_or_default();
    let mut cursor = None;
    for _ in 0..25 {
        let (tasks, next) = completed(api, Of::All, since, Timestamp::from_second(now + 60).unwrap_or_default(), cursor.as_deref())?;
        // (Only those we have: the archive is fetched when it is looked
        // at.)
        let ours: Vec<Value> = tasks.into_iter().filter(|t| id_of(t, "id").is_some_and(|id| waits.iter().any(|(k, w)| k == "items" && *w == id))).collect();
        if !ours.is_empty() {
            store.keep_completed(&ours)?;
        }
        cursor = next;
        if cursor.is_none() {
            break;
        }
    }
    Ok(())
}

/// Whose completed tasks are asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Of<'a> {
    All,
    Project(&'a str),
    /// The subtasks of a task.
    Task(&'a str),
}

/// A page of what was completed between two moments (three months at
/// most), newest first, and where the next page begins.
pub fn completed(api: &Api, of: Of, since: Timestamp, until: Timestamp, cursor: Option<&str>) -> Result<(Vec<Value>, Option<String>), Fault> {
    let written = |t: Timestamp| escape(&t.strftime("%Y-%m-%dT%H:%M:%SZ").to_string());
    let mut path = format!("tasks/completed/by_completion_date?since={}&until={}&limit=200", written(since), written(until));
    match of {
        Of::All => {}
        Of::Project(id) => path.push_str(&format!("&project_id={}", escape(id))),
        Of::Task(id) => path.push_str(&format!("&parent_id={}", escape(id))),
    }
    if let Some(c) = cursor {
        path.push_str(&format!("&cursor={}", escape(c)));
    }
    let v = api.get(&path)?;
    let items = v.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
    Ok((items, v.get("next_cursor").and_then(Value::as_str).filter(|c| !c.is_empty()).map(str::to_owned)))
}

/// The projects in the archive, which a sync leaves out.
pub fn archived_projects(store: &Store, api: &Api) -> Result<(), Failure> {
    let mut cursor: Option<String> = None;
    for _ in 0..50 {
        let more = cursor.map(|c| format!("&cursor={}", escape(&c))).unwrap_or_default();
        let v = api.get(&format!("projects/archived?limit=200{more}"))?;
        let found = v.get("results").and_then(Value::as_array).cloned().unwrap_or_default();
        store.keep_objects("projects", &found)?;
        cursor = v.get("next_cursor").and_then(Value::as_str).filter(|c| !c.is_empty()).map(str::to_owned);
        if cursor.is_none() {
            break;
        }
    }
    Ok(())
}

/// What a full answer left out is asked for, one by one. Only Todoist's
/// `is_deleted` removes anything; a thing it doesn't know at all is kept
/// apart for the person to see.
fn confirm(store: &Store, api: &Api, stop: &dyn Fn() -> bool) -> Result<(), Failure> {
    for (kind, id) in store.unconfirmed()?.into_iter().filter(|(k, _)| ASKABLE.contains(&k.as_str())).take(MOST_ASKED) {
        if stop() {
            return Err(Fault::Stopped.into());
        }
        let place = match kind.as_str() {
            "items" => "tasks",
            "notes" | "project_notes" => "comments",
            k => k,
        };
        match api.get(&format!("{place}/{}", escape(&id))) {
            Ok(v) => store.answered(&kind, &id, Some(&v))?,
            // (400 is what Todoist says of an ID it can't read, and this
            // one came from Todoist.)
            Err(Fault::Unknown | Fault::Refused(400, _)) => store.answered(&kind, &id, None)?,
            // (Not an answer to the question: asked again next round.)
            Err(Fault::Refused(n, why)) => tracing::warn!("asking for {kind} {id}: {n} {why}"),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

/// Who a token belongs to, asked before it is kept.
pub fn who(api: &Api) -> Result<Value, Fault> {
    let v = api.sync("*", &["user"], &[], &|_, _| false)?;
    v.get("user").filter(|u| id_of(u, "id").is_some()).cloned().ok_or_else(|| Fault::Unreachable(format!("no user in {}", json!(v.as_object().map(|m| m.keys().collect::<Vec<_>>())))))
}

/// Completed tasks of a project or a task, newest first, kept in the
/// store: a year back at most, and no more than a thousand.
pub fn fetch_completed(store: &Store, api: &Api, of: Of, now: i64) -> Result<(), Failure> {
    let (mut until, mut cursor, mut n) = (Timestamp::from_second(now + 60).unwrap_or_default(), None::<String>, 0);
    // (Todoist answers for three months at a time.)
    for _ in 0..5 {
        let since = until.checked_sub((80 * 24).hours()).unwrap_or(Timestamp::MIN);
        loop {
            let (found, next) = completed(api, of, since, until, cursor.as_deref())?;
            n += found.len();
            store.keep_completed(&found)?;
            cursor = next;
            if n >= 1000 {
                return Ok(());
            }
            if cursor.is_none() {
                break;
            }
        }
        until = since;
    }
    Ok(())
}
