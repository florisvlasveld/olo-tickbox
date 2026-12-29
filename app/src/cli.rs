//! The commands without a window. What they change goes in the same queue
//! as a window's edits.

use std::{
    process::ExitCode,
    sync::Arc,
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use tickbox_core::{
    Book, Command, Id, Queued, World,
    edit::{self, New},
    model::{Filter, Notice, Task},
    places::{self, Heading, Look},
    quick,
    sync::Failure,
};

use crate::{
    acts::{self, Act},
    hub::{hub, now},
    win::place_of,
};

pub const HELP: &str = "Tickbox for Todoist

  tickbox                     opens the window
  tickbox --quick             opens Quick Add
  tickbox --show ID           opens a task, or a place: inbox, today, upcoming,
                              completed, #project, @label or a filter's name
  tickbox --print [PLACE]     prints the tasks of a place as JSON. It can also
                              be a query, such as \"p1 & overdue\"
  tickbox --add \"TEXT\"        adds a task the way Quick Add reads it
  tickbox --done ID           completes a task
  tickbox --sync              talks with Todoist once and prints what happened
  tickbox --check-update      asks GitHub for a newer Tickbox for this Olo
  tickbox --update            installs it, and open windows go on as that
  tickbox --wait              with --add or --done: returns when Todoist has
                              answered

This app is not created by, affiliated with, or supported by Todoist.
";

fn fail(why: impl std::fmt::Display) -> ExitCode {
    eprintln!("tickbox: {why}");
    ExitCode::FAILURE
}

/// The copy as it is on the disk. None, said, when nobody is signed in.
fn book() -> Option<Book> {
    hub().start_quietly();
    let read = hub().wait(Book::open);
    match read {
        Ok(b) => Some(b),
        Err(crate::hub::Not::SignedOut) => {
            _ = fail("nobody is signed in: open Tickbox and sign in to Todoist");
            None
        }
        Err(crate::hub::Not::Store(e)) => {
            _ = fail(format!("the copy on this computer can't be used: {e}"));
            None
        }
        Err(crate::hub::Not::ReadOnly) => None,
    }
}

/// A task for a script: what Todoist calls things, with the names of what
/// it is in.
fn task(b: &Book, t: &Task) -> Value {
    let w = &b.shown;
    let about = |q: &&Queued| crate::win::about_of(&q.command).contains(&t.id);
    let mut v = json!({
        "id": &*t.id,
        "content": t.title,
        "priority": t.p(),
        "project": w.projects.get(&t.project).map(|p| p.name.clone()),
        "labels": t.labels,
        "url": acts::address("task", &t.id),
    });
    let mut put = |k: &str, x: Value| v[k] = x;
    if !t.description.is_empty() {
        put("description", json!(t.description));
    }
    if let Some(s) = t.section.as_ref().and_then(|s| w.sections.get(s)) {
        put("section", json!(s.name));
    }
    if let Some(p) = &t.parent {
        put("parent_id", json!(&**p));
    }
    if let Some(d) = &t.due {
        put("due", d.json());
    }
    if let Some(d) = t.deadline {
        put("deadline", json!(d.to_string()));
    }
    if let Some(d) = t.duration {
        put("duration", d.json());
    }
    if let Some(c) = t.completed {
        put("completed_at", json!(c.to_string()));
    }
    if let Some(q) = b.undecided().find(about) {
        put("refused", json!(q.refusal.clone().unwrap_or_default()));
    } else if b.queue.iter().filter(|q| q.unsent()).any(|q| about(&q)) {
        put("waiting", json!(true));
    }
    v
}

fn heading(w: &World, h: &Heading) -> Option<String> {
    match h {
        Heading::Section(id) => w.sections.get(id).map(|s| s.name.clone()),
        Heading::Day(d) => Some(d.to_string()),
        Heading::Overdue => Some("overdue".into()),
        Heading::Query(q) => Some(q.clone()),
        _ => None,
    }
}

/// `--print [PLACE]`.
pub fn print(place: Option<&str>) -> ExitCode {
    let Some(mut b) = book() else { return ExitCode::FAILURE };
    let word = place.unwrap_or("today");
    let p = match place_of(word, &b.shown) {
        Some(places::Place::Activity) => return fail("the activity log isn't kept on this computer: open it with --show activity"),
        Some(p) => p,
        // (A query is a filter that nobody saved.)
        None => {
            let id: Id = "query".into();
            let f = json!({ "id": id, "name": word, "query": word });
            b.shown.filters.extend(Filter::read(&f).map(|f| (id.clone(), Arc::new(f))));
            places::Place::Filter(id)
        }
    };
    if let Some(out) = other(&b, &p) {
        println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default());
        return ExitCode::SUCCESS;
    }
    let z = now();
    let unread = |g: &places::Group| match &g.heading {
        Heading::Unread(_, why) => Some(format!("no place or filter is called “{word}”. Read as a query: {}", crate::words::fault(why))),
        _ => None,
    };
    let groups = places::lay(&b.shown, &p, &Look { show_completed: matches!(p, places::Place::Completed), ..Default::default() }, &z);
    if let Some(why) = groups.iter().find_map(unread) {
        return fail(why);
    }
    let out: Vec<Value> =
        groups.iter().filter(|g| !g.rows.is_empty()).map(|g| json!({ "heading": heading(&b.shown, &g.heading), "tasks": g.rows.iter().map(|r| task(&b, &r.task)).collect::<Vec<_>>() })).collect();
    println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default());
    ExitCode::SUCCESS
}

/// The places that hold something other than tasks.
fn other(b: &Book, p: &places::Place) -> Option<Value> {
    let w = &b.shown;
    Some(match p {
        places::Place::Unsent => {
            (b.queue.iter().filter(|q| q.unsent() || q.refusal.is_some())).map(|q| json!({ "change": q.command.kind, "name": crate::list::changed(w, q), "refused": q.refusal })).collect()
        }
        places::Place::Lost => b.lost.iter().map(|l| json!({ "kind": l.kind, "id": l.id, "name": l.name })).collect(),
        places::Place::Labels => (w.filters.values().map(|f| json!({ "kind": "filter", "id": f.id, "name": f.name, "query": f.query })))
            .chain(w.labels.values().map(|l| json!({ "kind": "label", "id": l.id, "name": l.name })))
            .collect(),
        places::Place::Notices => {
            let mut all: Vec<_> = w.notices.values().collect();
            all.sort_by_key(|n| std::cmp::Reverse(n.at));
            let said = |n: &Notice| {
                let (first, text) = crate::words::notice(w, n);
                json!({ "id": n.id, "kind": n.kind, "at": n.at.map(|t| t.to_string()), "unread": n.unread, "title": first, "text": text })
            };
            all.iter().map(|n| said(n)).collect()
        }
        places::Place::Archived => w.projects.values().filter(|p| p.archived).map(|p| json!({ "id": p.id, "name": p.name })).collect(),
        _ => return None,
    })
}

/// Writes an edit down, and with `wait` sends it and says how it went.
fn change(step: edit::Step, wait: bool) -> Result<(), String> {
    if hub().read_only() {
        return Err("Read-Only is on, so nothing can be changed".into());
    }
    let sent = step.forward.clone();
    let made: Vec<Command> = hub().wait(move |s| s.enqueue(&sent, tickbox_core::sync::now())).map_err(|e| crate::win::why_not(&e).unwrap_or_default())?;
    if !wait {
        return Ok(());
    }
    let ids: Vec<String> = made.iter().map(|c| c.uuid.clone()).collect();
    // (A window or the service may be sending it already.)
    let until = Instant::now() + Duration::from_secs(60);
    loop {
        let left = hub().wait(|s| s.queue()).map_err(|e| format!("{e:?}"))?;
        let own: Vec<_> = left.iter().filter(|q| ids.contains(&q.command.uuid)).collect();
        if let Some(why) = own.iter().find_map(|q| q.refusal.clone()) {
            return Err(format!("Todoist refused it: {why}"));
        }
        if !own.iter().any(|q| q.unsent()) {
            return Ok(());
        }
        if Instant::now() > until {
            return Err("it is saved, but Todoist hasn't answered yet".into());
        }
        match round() {
            Ok(_) | Err(Failure::Busy) => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => return Err(format!("it is saved and waits: {}", crate::list::trouble(&e))),
        }
    }
}

fn round() -> Result<tickbox_core::sync::Report, Failure> {
    crate::hub::ask(|store, api| tickbox_core::sync::round(store, api, tickbox_core::sync::now(), &|| false))
}

/// `--add "TEXT"`.
pub fn add(text: &str, wait: bool) -> ExitCode {
    let Some(b) = book() else { return ExitCode::FAILURE };
    let q = quick::read(text, &b.shown, &crate::words::reads(now(), &b.shown.user), None, &quick::Meant::default());
    if q.title.is_empty() {
        return fail("a task needs a title besides its date and signs");
    }
    if q.title.chars().count() > edit::TITLE {
        return fail(format!("a title has at most {} characters", edit::TITLE));
    }
    if q.description.chars().count() > edit::DESCRIPTION {
        return fail(format!("a description has at most {} characters", edit::DESCRIPTION));
    }
    let new = crate::quick::made(&q, &New { priority: 1, ..New::default() }, &b.shown);
    let (step, id) = edit::add(&b.shown, &new);
    if let Err(e) = change(step, wait) {
        return fail(e);
    }
    let Ok(after) = hub().wait(Book::open) else { return ExitCode::FAILURE };
    let id = after.now(&id);
    match after.shown.tasks.get(&id) {
        Some(t) => println!("{}", serde_json::to_string_pretty(&task(&after, t)).unwrap_or_default()),
        None => println!("{}", json!({ "id": &*id })),
    }
    ExitCode::SUCCESS
}

/// `--done ID`.
pub fn done(id: &str, wait: bool) -> ExitCode {
    let Some(b) = book() else { return ExitCode::FAILURE };
    let id = b.now(id);
    let Some(t) = b.shown.tasks.get(&id) else { return fail(format!("no open task has the ID {id}")) };
    if t.uncompletable() {
        return fail("this task can't be completed: its title begins with “* ”");
    }
    match change(acts::step(&b.shown, &[id], &Act::Complete, &now()), wait) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail(e),
    }
}

/// `--sync`.
pub fn sync() -> ExitCode {
    if book().is_none() {
        return ExitCode::FAILURE;
    }
    let until = Instant::now() + Duration::from_secs(60);
    loop {
        match round() {
            Ok(r) => {
                println!("{}", json!({ "sent": r.sent, "refused": r.refused, "waiting": r.again }));
                return ExitCode::SUCCESS;
            }
            Err(Failure::Busy) if Instant::now() < until => std::thread::sleep(Duration::from_millis(200)),
            Err(e) => return fail(crate::list::trouble(&e)),
        }
    }
}
