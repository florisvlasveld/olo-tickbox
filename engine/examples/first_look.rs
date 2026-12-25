//! The first meeting with a real account: reads it once, compares what
//! Todoist sends with what the engine expects, and keeps nothing.
//!
//!     tools/first-look
//!
//! The token comes from standard input, or with --signed-in from the
//! login keyring where Tickbox keeps it, and stays in this process. The
//! guard lets no command and no file out. The copy goes into a folder of
//! its own that is removed at the end.
//!
//! What it prints can be shown to someone else: how many there are of each
//! kind, names of fields, and what Todoist answered. It prints no title,
//! no name, no comment and no address. The one thing it prints that a
//! person typed is the date of a repeating task ("every 3rd friday") when
//! Tickbox can't read it.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;
use tickbox_core::{
    Book, Store, account,
    model::{Due, Task, text, yes},
    net::{Api, Fault, Guard, Token},
    push, sync,
    when::{self, Context, What},
};

/// What the engine looks for in each kind. A field that no object has may
/// have another name at Todoist.
const EXPECTED: [(&str, &[&str]); 6] = [
    (
        "items",
        &[
            "id",
            "project_id",
            "section_id",
            "parent_id",
            "content",
            "description",
            "priority",
            "labels",
            "due",
            "deadline",
            "duration",
            "child_order",
            "order_key",
            "day_order",
            "checked",
            "added_at",
            "completed_at",
            "responsible_uid",
            "is_collapsed",
            "is_deleted",
        ],
    ),
    (
        "projects",
        &[
            "id",
            "name",
            "description",
            "color",
            "icon",
            "parent_id",
            "child_order",
            "order_key",
            "default_order_key",
            "is_favorite",
            "is_archived",
            "is_deleted",
            "is_frozen",
            "is_collapsed",
            "is_shared",
            "inbox_project",
            "view_style",
            "workspace_id",
        ],
    ),
    ("sections", &["id", "project_id", "name", "description", "section_order", "order_key", "is_archived", "is_deleted", "is_collapsed"]),
    ("labels", &["id", "name", "color", "item_order", "order_key", "is_favorite", "is_deleted"]),
    ("notes", &["id", "item_id", "content", "posted_at", "posted_uid", "file_attachment", "is_deleted"]),
    ("reminders", &["id", "item_id", "notify_uid", "type", "due", "minute_offset", "is_deleted"]),
];

/// The kinds the engine keeps or knowingly leaves alone.
const KNOWN: [&str; 6] = ["full_sync", "sync_token", "temp_id_mapping", "user", "user_settings", "user_plan_limits"];

fn main() {
    let token = if std::env::args().any(|a| a == "--signed-in") {
        account::current().ok_or(account::Refusal::Token).and_then(|a| a.token()).unwrap_or_else(|e| {
            eprintln!("Tickbox has no token here: {e:?}");
            std::process::exit(2);
        })
    } else {
        let mut typed = String::new();
        std::io::stdin().read_line(&mut typed).expect("the token on standard input");
        Token::new(&typed).unwrap_or_else(|| {
            eprintln!("That isn't a token.");
            std::process::exit(2);
        })
    };
    if let Err(why) = account::secrets() {
        eprintln!("{why}");
        std::process::exit(2);
    }
    let api = Api::new(&account::server(), token, Guard::ReadOnly);
    let did = if std::env::args().any(|a| a == "--listen") { listen(&api) } else { look(&api) };
    if let Err(e) = did {
        println!("\nIt stopped here: {e}");
        std::process::exit(1);
    }
}

/// How long --listen listens.
const LONG: std::time::Duration = std::time::Duration::from_secs(120);

/// Listens on the account's push address once. It says how each message
/// is built, and none of the values in it but a word such as
/// "sync_needed".
fn listen(api: &Api) -> Result<(), Box<dyn std::error::Error>> {
    let user = api.get("user").map_err(|e| e.to_string())?;
    let address = text(&user, "websocket_url").to_owned();
    if address.is_empty() {
        println!("Todoist gives this account no push address.");
        return Ok(());
    }
    println!("Listening for two minutes. Nothing is sent.\nNow change something in Todoist, on your phone or in the browser: add a task, then complete it.");
    let stop = push::Stop::default();
    let (ends, begun) = (stop.clone(), std::time::Instant::now());
    std::thread::spawn(move || {
        std::thread::sleep(LONG);
        ends.stop();
    });
    let mut n = 0;
    push::listen(&address, &account::server(), &stop, &mut |m| {
        n += 1;
        let said = serde_json::from_slice(m).map_or_else(|_| "not JSON".to_owned(), |v| shape(&v, 0));
        println!("after {} s, {} bytes: {said}", begun.elapsed().as_secs(), m.len());
    })
    .map_err(|e| e.to_string())?;
    println!("{n} messages in {} s.", begun.elapsed().as_secs());
    Ok(())
}

/// Names of fields and kinds of values. A value is shown when it is one
/// word of small letters under a name that says what the message is.
fn shape(v: &Value, deep: usize) -> String {
    match v {
        Value::Object(m) if deep < 4 => {
            let all: Vec<String> = (m.iter())
                .map(|(k, v)| match v.as_str() {
                    Some(s) if matches!(k.as_str(), "type" | "event" | "action" | "kind") && s.len() < 40 && s.bytes().all(|b| b.is_ascii_lowercase() || b"_-:.".contains(&b)) => {
                        format!("{k}: \"{s}\"")
                    }
                    _ => format!("{k}: {}", shape(v, deep + 1)),
                })
                .collect();
            format!("{{{}}}", all.join(", "))
        }
        Value::Array(a) => format!("[{} × {}]", a.len(), a.first().map_or("nothing".into(), |v| shape(v, deep + 1))),
        Value::Object(_) => "object".into(),
        Value::String(_) => "text".into(),
        Value::Number(_) => "number".into(),
        Value::Bool(_) => "true or false".into(),
        Value::Null => "null".into(),
    }
}

fn list<'a>(answer: &'a Value, kind: &str) -> Vec<&'a Value> {
    match answer.get(kind) {
        Some(Value::Array(a)) => a.iter().collect(),
        Some(Value::Object(m)) => m.values().collect(),
        _ => Vec::new(),
    }
}

fn counts(answer: &Value) -> String {
    let n: Vec<String> = answer
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(k, _)| !KNOWN.contains(&k.as_str()))
        .map(|(k, _)| (k, list(answer, k).len()))
        .filter(|(_, n)| *n > 0)
        .map(|(k, n)| format!("{k} {n}"))
        .collect();
    if n.is_empty() { "nothing".into() } else { n.join(", ") }
}

fn look(api: &Api) -> Result<(), Box<dyn std::error::Error>> {
    let none = |_: &Value, _: &str| false;
    println!("Reading only. Nothing changes in Todoist, and nothing of this stays on the computer.");

    let all = api.sync("*", &["all"], &[], &none).map_err(|e| e.to_string())?;
    println!("\nEverything at once: full_sync {}, {}", yes(&all, "full_sync"), counts(&all));
    let user = all.get("user").cloned().unwrap_or_default();
    println!("The account: language {:?}, plan {:?}", text(&user, "lang"), all.pointer("/user_plan_limits/current/plan_name").and_then(Value::as_str).unwrap_or("not said"));

    for (kind, expected) in EXPECTED {
        let found = list(&all, kind);
        if found.is_empty() {
            println!("\n{kind}: none, so nothing to compare");
            continue;
        }
        let has: BTreeSet<&str> = found.iter().filter_map(|v| v.as_object()).flat_map(|m| m.keys().map(String::as_str)).collect();
        let absent: Vec<&str> = expected.iter().filter(|f| !has.contains(**f)).copied().collect();
        let extra: Vec<&str> = has.iter().filter(|f| !expected.contains(f)).copied().collect();
        println!("\n{kind}: {} of them", found.len());
        println!("  expected, and in none of them: {}", if absent.is_empty() { "-".into() } else { absent.join(", ") });
        println!("  sent, and not expected: {}", if extra.is_empty() { "-".into() } else { extra.join(", ") });
    }

    // Dates: what the reader makes of the words Todoist holds.
    let tasks: Vec<Task> = list(&all, "items").into_iter().filter_map(Task::read).collect();
    println!("\nTasks that Tickbox can read: {} of {}", tasks.len(), list(&all, "items").len());
    let dues: Vec<(&Task, &Due)> = tasks.iter().filter_map(|t| Some((t, t.due.as_ref()?))).collect();
    println!("With a date: {}, of which {} without a day that can be read", dues.len(), dues.iter().filter(|(_, d)| d.at.is_none()).count());
    let mut unread = BTreeSet::new();
    let mut by_language: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let now = jiff::Zoned::now();
    let book_user = tickbox_core::model::User::read(&user).unwrap_or_default();
    for v in list(&all, "items") {
        let Some(due) = v.get("due").filter(|d| yes(d, "is_recurring")) else { continue };
        let mut context = Context::new(now.clone(), &book_user);
        context.lang = text(due, "lang").to_owned();
        let n = by_language.entry(context.lang.clone()).or_default();
        n.0 += 1;
        if matches!(when::read(text(due, "string"), &context).map(|f| f.what), Some(What::Repeat(..))) {
            n.1 += 1;
        } else {
            unread.insert(format!("{:?} ({})", text(due, "string"), context.lang));
        }
    }
    for (lang, (n, read)) in by_language {
        println!("Repeating, in {lang:?}: {n}, of which Tickbox reads {read}");
    }
    for words in unread {
        println!("  not read: {words}");
    }

    // The archive.
    let archived = api.get("projects/archived?limit=200").map_err(|e| e.to_string())?;
    let gone: BTreeSet<&str> = archived.get("results").and_then(Value::as_array).into_iter().flatten().map(|p| text(p, "id")).collect();
    let here: BTreeSet<&str> = list(&all, "projects").iter().map(|p| text(p, "id")).collect();
    let items = list(&all, "items");
    println!(
        "\nArchived projects: {}. Of those in the full answer: {}, with {} tasks",
        gone.len(),
        gone.intersection(&here).count(),
        items.iter().filter(|t| gone.contains(text(t, "project_id"))).count()
    );
    println!("Tasks in a project that no answer has: {}", items.iter().filter(|t| !gone.contains(text(t, "project_id")) && !here.contains(text(t, "project_id"))).count());

    // What the documentation doesn't say.
    let again = api.sync(text(&all, "sync_token"), &["all"], &[], &none).map_err(|e| e.to_string())?;
    println!("\nAsked again, with nothing changed: full_sync {}, {}", yes(&again, "full_sync"), counts(&again));
    match api.sync("not-a-sync-token", &["user"], &[], &none) {
        Ok(a) => println!("With a sync token that never was: an answer, full_sync {}", yes(&a, "full_sync")),
        Err(e) => println!("With a sync token that never was: {}", said(&e)),
    }
    match api.get("tasks/6x0000000000000x") {
        Ok(_) => println!("A task that never was: an answer"),
        Err(e) => println!("A task that never was: {}", said(&e)),
    }

    // The engine itself, on a copy that goes away.
    let folder = Folder::new()?;
    let store = Store::open(&folder.0).map_err(|e| e.to_string())?;
    let report = sync::round(&store, api, sync::now(), &|| false).map_err(|e| e.to_string())?;
    let shown = Book::open(&store).map_err(|e| e.to_string())?.shown;
    println!(
        "\nThe engine's own copy: {} projects, {} sections, {} tasks, {} labels (sent: {}, refused: {})",
        shown.projects.len(),
        shown.sections.len(),
        shown.tasks.len(),
        shown.labels.len(),
        report.sent,
        report.refused
    );
    drop(store);
    println!("\nDone. The copy is removed.");
    Ok(())
}

/// What went wrong, by its kind: Todoist's own words may name something.
fn said(e: &Fault) -> String {
    match e {
        Fault::Unknown => "404".into(),
        Fault::Refused(n, _) => format!("{n}"),
        Fault::Server(n) => format!("{n}, trouble at Todoist"),
        Fault::Wait(s) => format!("429, wait {s} seconds"),
        Fault::Token => "401".into(),
        _ => "no answer".into(),
    }
}

/// A folder only this person can open, removed when it is let go.
struct Folder(std::path::PathBuf);

impl Folder {
    fn new() -> std::io::Result<Folder> {
        use std::os::unix::fs::DirBuilderExt as _;
        let at = std::path::PathBuf::from(format!("/var/tmp/tickbox-first-look-{}", uuid::Uuid::new_v4()));
        std::fs::DirBuilder::new().mode(0o700).create(&at)?;
        Ok(Folder(at))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        if let Err(e) = std::fs::remove_dir_all(&self.0) {
            eprintln!("{} is still there: {e}", self.0.display());
        }
    }
}
