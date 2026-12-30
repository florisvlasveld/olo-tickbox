//! The engine against the stand-in server: what must not go wrong
//! between a person's edits and Todoist.

use std::{collections::BTreeSet, path::Path};

use jiff::{Zoned, civil::date, tz::TimeZone};
use serde_json::{Value, json};
use tickbox_core::{
    Book, Command, Id, State, Store, World,
    command::KNOWN,
    edit::{self, FilterForm, History, New, ProjectForm, Step, To},
    model::{At, Due, Note, Remind, text, yes},
    net::{Api, Fault as Net, Guard, Token},
    places::{self, Heading, Look, Place},
    remind,
    standin::{Fault, Standin, TOKEN},
    sync::{self, Failure, Report},
};

/// A computer with the app: its folder, its store and the way out.
struct Desk {
    _dir: tempfile::TempDir,
    store: Store,
    api: Api,
    clock: std::cell::Cell<i64>,
}

fn api(server: &Standin, guard: Guard) -> Api {
    Api::new(&server.url(), Token::new(TOKEN).unwrap(), guard)
}

impl Desk {
    fn new(server: &Standin) -> Desk {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        Desk { _dir: dir, store, api: api(server, Guard::Everything), clock: sync::now().into() }
    }

    /// One that has synced once.
    fn ready(server: &Standin) -> Desk {
        let d = Desk::new(server);
        d.sync();
        d
    }

    fn round(&self) -> Result<Report, Failure> {
        self.clock.set(self.clock.get() + 1);
        sync::round(&self.store, &self.api, self.clock.get(), &|| false)
    }

    fn sync(&self) -> Report {
        self.round().unwrap()
    }

    fn book(&self) -> Book {
        Book::open(&self.store).unwrap()
    }

    fn go(&self, step: &Step) {
        self.store.enqueue(&step.forward, self.clock.get()).unwrap();
    }

    /// The task with this name, as a window shows it.
    fn task(&self, title: &str) -> Option<std::sync::Arc<tickbox_core::model::Task>> {
        self.book().shown.tasks.values().find(|t| t.title == title).cloned()
    }

    /// Takes a step back as a window does.
    fn undo(&self, h: &mut History) {
        let back = h.undo().unwrap();
        if !self.store.withdraw(&back.withdraw).unwrap() {
            self.store.enqueue(&back.send, self.clock.get()).unwrap();
        }
    }
}

fn plain(title: &str) -> New {
    New { title: title.into(), ..New::default() }
}

fn bytes_in(dir: &Path) -> Vec<u8> {
    let mut all = Vec::new();
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        if e.path().is_dir() { all.extend(bytes_in(&e.path())) } else { all.extend(std::fs::read(e.path()).unwrap()) }
    }
    all
}

/// The first sync brings everything, and the token stays out of the
/// files, the addresses and the bodies.
#[test]
fn the_first_sync() {
    let server = Standin::start("ordinary");
    let d = Desk::ready(&server);
    let b = d.book();
    let open = server.all("items").iter().filter(|t| !yes(t, "checked")).count();
    assert_eq!((b.shown.tasks.len(), b.unsent()), (open, 0));
    assert_eq!(b.shown.user.name, "Sam Example");
    assert!(server.asked().iter().all(|a| a.signed), "the token goes in the header alone");
    let files = bytes_in(d._dir.path());
    for secret in [TOKEN, "standin-push"] {
        assert!(!files.windows(secret.len()).any(|w| w == secret.as_bytes()), "{secret} is on the disk");
    }
    assert_eq!(format!("{:?}", Token::new(TOKEN).unwrap()), "(token)");
}

/// Todoist carried a change out and its answer got lost, whole or in
/// part. The change goes again under the same ID and happens once.
#[test]
fn a_lost_answer_adds_nothing_twice() {
    for fault in [Fault::DropAnswer, Fault::CutAnswer] {
        let server = Standin::start("ordinary");
        let d = Desk::ready(&server);
        let (step, id) = edit::add(&d.book().shown, &plain("Buy a hose"));
        d.go(&step);
        server.fault(fault.clone());
        assert!(matches!(d.round(), Err(Failure::Net(Net::Unreachable(_)))), "{fault:?}");
        assert!(d.task("Buy a hose").is_some(), "it still shows");
        assert_eq!(d.book().unsent(), 1);
        d.sync();
        assert_eq!(server.all("items").iter().filter(|t| text(t, "content") == "Buy a hose").count(), 1, "{fault:?}");
        let b = d.book();
        assert_eq!((b.unsent(), b.queue.len()), (0, 0));
        assert_eq!(*b.now(&id), *text(&server.task("Buy a hose").unwrap(), "id"), "the ID it had here leads to the real one");
    }
}

/// The program is killed between marking a change as sent and sending
/// it: the next start sends it.
#[test]
fn a_change_survives_a_crash() {
    let server = Standin::start("ordinary");
    let d = Desk::ready(&server);
    d.go(&edit::add(&d.book().shown, &plain("Buy a hose")).0);
    assert_eq!(d.store.take(100, 1 << 20, d.clock.get()).unwrap().len(), 1);
    let again = Desk { store: Store::open(d._dir.path()).unwrap(), _dir: tempfile::tempdir().unwrap(), api: api(&server, Guard::Everything), clock: d.clock.clone() };
    assert!(again.task("Buy a hose").is_some());
    again.sync();
    assert!(server.task("Buy a hose").is_some());
}

/// Another device changes the task while an edit of it waits here. Both
/// changes are there afterwards, and the one that waits never flickers
/// back.
#[test]
fn an_edit_and_a_change_from_elsewhere_both_hold() {
    let server = Standin::start("ordinary");
    let d = Desk::ready(&server);
    let t = d.task("Book the ferry").unwrap();
    let step = Step::all(edit::Did::Change, [edit::title(&t, "Book the early ferry"), edit::label(&d.book().shown, &t, "phone", true)]);
    d.go(&step);
    server.elsewhere("item_update", json!({ "id": &*t.id, "description": "From Den Helder", "labels": ["waiting"], "content": "Book a ferry" })).unwrap();
    // It is read first, by a program that may not write.
    let reader = Api::new(&server.url(), Token::new(TOKEN).unwrap(), Guard::ReadOnly);
    sync::round(&d.store, &reader, d.clock.get(), &|| false).unwrap();
    let shown = d.book().shown.tasks[&t.id].clone();
    assert_eq!((shown.title.as_str(), shown.description.as_str(), shown.labels.clone()), ("Book the early ferry", "From Den Helder", vec!["waiting".to_owned(), "phone".into()]));
    d.sync();
    let now = server.object("items", &t.id).unwrap();
    assert_eq!((&now["content"], &now["description"], &now["labels"]), (&json!("Book the early ferry"), &json!("From Den Helder"), &json!(["waiting", "phone"])));
    assert_eq!(d.book().shown.tasks[&t.id].labels, ["waiting", "phone"]);
}

/// A full answer that leaves things out removes nothing. Each is asked
/// for: one is there after all. One was deleted and one isn't known any
/// more, which Todoist answers in the same way (seen on 2026-12-25), so
/// both are kept apart until the person removes them.
#[test]
fn what_is_missing_is_not_deleted() {
    let server = Standin::start("ordinary");
    let d = Desk::ready(&server);
    let id = |t: &str| d.task(t).unwrap().id.clone();
    let (there, deleted, gone) = (id("Book the ferry"), id("Pick the handles"), id("Send the minutes"));
    server.forget_tokens();
    server.fault(Fault::LeaveOut(there.to_string()));
    server.elsewhere("item_delete", json!({ "id": &*deleted })).unwrap();
    server.vanish("items", &gone);
    let r = d.sync();
    assert!(r.full);
    let b = d.book();
    assert!(b.shown.tasks.contains_key(&there), "it was only left out");
    assert!(!b.shown.tasks.contains_key(&deleted) && !b.shown.tasks.contains_key(&gone));
    assert_eq!(b.lost.iter().map(|l| (l.kind.as_str(), l.name.as_str())).collect::<BTreeSet<_>>(), [("items", "Pick the handles"), ("items", "Send the minutes")].into());
    d.store.forget("items", &gone).unwrap();
    d.store.forget("items", &deleted).unwrap();
    assert!(d.book().lost.is_empty());
}

/// Todoist says that a task is deleted and nothing of its comments and
/// reminders. They don't turn up later as things it no longer has.
#[test]
fn what_went_with_a_task_is_not_listed_as_lost() {
    let server = Standin::start("ordinary");
    let d = Desk::ready(&server);
    let t = d.task("Book the ferry").unwrap();
    d.go(&edit::comment("item_id", &t.id, "Take the bikes", None, None));
    d.go(&edit::remind(&t, &Remind::At(Due::on(At::Local(date(2035, 5, 1).at(9, 0, 0, 0))))));
    d.sync();
    server.elsewhere("item_delete", json!({ "id": &*t.id })).unwrap();
    d.sync();
    server.forget_tokens();
    assert!(d.sync().full);
    let b = d.book();
    assert!(!b.shown.tasks.contains_key(&t.id));
    assert_eq!(b.lost, []);
}

/// Todoist puts a task that is opened again at the end of its list. An
/// undo gives it, and what was completed with it, the place it had.
#[test]
fn an_undone_completion_comes_back_in_its_place() {
    let server = Standin::start("empty");
    let d = Desk::ready(&server);
    for n in ["one", "two", "three"] {
        d.go(&edit::add(&d.book().shown, &plain(n)).0);
    }
    let two = d.task("two").unwrap();
    for n in ["a", "b"] {
        d.go(&edit::add(&d.book().shown, &New { parent: Some(two.id.clone()), project: Some(two.project.clone()), ..plain(n) }).0);
    }
    d.sync();
    let order = || {
        let w = d.book().base;
        let two = d.task("two").unwrap();
        w.siblings(&two).iter().chain(&w.children(&two.id)).map(|t| t.title.clone()).collect::<Vec<_>>()
    };
    let was = order();
    assert_eq!(was, ["one", "two", "three", "a", "b"]);
    let (mut h, step) = (History::default(), edit::complete(&d.book().shown, &d.task("two").unwrap()));
    d.go(&step);
    h.push(step);
    d.sync();
    assert!(d.task("two").is_none());
    d.undo(&mut h);
    d.sync();
    assert_eq!(order(), was);
}

/// Three are completed in one step and another after it. One of the three
/// comes back with what was under it, and the others stay completed.
#[test]
fn one_of_several_completed_tasks_comes_back() {
    let server = Standin::start("ordinary");
    let d = Desk::ready(&server);
    for n in ["one", "two", "three", "four"] {
        d.go(&edit::add(&d.book().shown, &plain(n)).0);
    }
    let two = d.task("two").unwrap();
    d.go(&edit::add(&d.book().shown, &New { parent: Some(two.id.clone()), project: Some(two.project.clone()), ..plain("under two") }).0);
    let open = || ["one", "two", "under two", "three", "four"].into_iter().filter(|n| d.task(n).is_some()).collect::<Vec<_>>();
    for sent in [true, false] {
        if sent {
            d.sync();
        }
        let (mut h, w) = (History::default(), d.book().shown.clone());
        let done = |names: &[&str]| Step::all(edit::Did::Complete, names.iter().map(|n| edit::complete(&w, &d.task(n).unwrap())));
        for step in [done(&["one", "two", "three"]), done(&["four"])] {
            d.go(&step);
            h.push(step);
        }
        if sent {
            d.sync();
        }
        assert!(open().is_empty());
        let book = d.book();
        let back = h.undo_completing(&two.id, &|id| book.now(id)).unwrap();
        if !d.store.withdraw(&back.withdraw).unwrap() {
            d.store.enqueue(&back.send, d.clock.get()).unwrap();
        }
        assert_eq!(open(), ["two", "under two"]);
        // It isn't there to be taken back again, and Undo goes on with the rest.
        assert!(h.undo_completing(&two.id, &|id| book.now(id)).is_none());
        d.undo(&mut h);
        assert_eq!(open(), ["two", "under two", "four"]);
        d.undo(&mut h);
        assert_eq!(open().len(), 5);
    }
}

/// Todoist answers 400 for an ID it can't read. A thing with one is kept
/// apart as well, and isn't asked for in every round.
#[test]
fn an_id_todoist_cannot_read_is_asked_for_once() {
    let server = Standin::start("ordinary");
    let d = Desk::ready(&server);
    let project = d.task("Book the ferry").unwrap().project.clone();
    d.store.settle(&json!({ "items": [{ "id": "123-old", "project_id": &*project, "content": "From long ago" }] }), &[], d.clock.get()).unwrap();
    assert!(d.task("From long ago").is_some());
    server.forget_tokens();
    d.sync();
    assert!(d.task("From long ago").is_none());
    assert_eq!(d.book().lost.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["From long ago"]);
    d.sync();
    assert_eq!(server.asked().iter().filter(|a| a.path.contains("123-old")).count(), 1);
}

/// While the server can't be asked, what a full answer left out stays in
/// its list.
#[test]
fn what_is_missing_stays_until_todoist_answers() {
    let server = Standin::start("ordinary");
    let d = Desk::ready(&server);
    let t = d.task("Book the ferry").unwrap();
    server.forget_tokens();
    server.vanish("items", &t.id);
    let stop = std::cell::Cell::new(0);
    // (Stopped before the first question.)
    let r = sync::round(&d.store, &d.api, d.clock.get(), &|| {
        stop.set(stop.get() + 1);
        server.asked().last().is_some_and(|a| a.path.ends_with("/sync")) && stop.get() > 2
    });
    assert_eq!(r, Err(Failure::Net(Net::Stopped)));
    assert!(d.task("Book the ferry").is_some());
    d.sync();
    assert!(d.task("Book the ferry").is_none());
}

/// Todoist says no. The person sees which change and why, the list shows
/// what Todoist has, and the change can go again or be let go.
#[test]
fn a_refusal_waits_for_the_person() {
    let server = Standin::start("ordinary");
    let d = Desk::ready(&server);
    let t = d.task("Book the ferry").unwrap();
    d.go(&edit::title(&t, "Book the early ferry"));
    server.fault(Fault::Refuse("item_update".into(), "The task can't be changed now".into()));
    assert_eq!(d.sync().refused, 1);
    let b = d.book();
    let no = b.refused().next().unwrap();
    assert_eq!(no.refusal.as_deref(), Some("The task can't be changed now"));
    assert_eq!(b.shown.tasks[&t.id].title, "Book the ferry");
    assert_eq!(d.sync().sent, 0, "it isn't sent again by itself");
    d.store.retry(no.seq).unwrap();
    assert!(d.task("Book the early ferry").is_some());
    d.sync();
    assert!(server.task("Book the early ferry").is_some());
    assert_eq!(d.book().queue.len(), 0);
}

/// A new project is refused, and with it wait the tasks that were put in
/// it: none lands elsewhere and none is lost.
#[test]
fn what_needs_a_refused_thing_waits_with_it() {
    let server = Standin::start("free");
    let d = Desk::ready(&server);
    let (p, project) = edit::add_project(&ProjectForm { name: "Attic".into(), color: "teal".into(), ..ProjectForm::default() });
    let (t, _) = edit::add(&d.book().shown, &New { project: Some(project), ..plain("Lay the floor") });
    d.go(&p);
    d.go(&t);
    d.go(&edit::add(&d.book().shown, &plain("Something else")).0);
    assert_eq!(d.sync().refused, 2);
    assert!(d.book().refused().all(|q| q.refusal.as_deref() == Some("Maximum number of projects reached")), "the task has its project's reason");
    assert!(server.task("Lay the floor").is_none());
    assert!(server.task("Something else").is_some(), "the rest goes on");
    // There is room now.
    let old = server.all("projects").into_iter().find(|p| text(p, "name") == "Work").unwrap();
    server.elsewhere("project_archive", json!({ "id": old["id"] })).unwrap();
    d.store.retry(d.book().refused().next().unwrap().seq).unwrap();
    d.sync();
    let attic = server.all("projects").into_iter().find(|p| text(p, "name") == "Attic").unwrap();
    assert_eq!(server.task("Lay the floor").unwrap()["project_id"], attic["id"]);
}

/// Trouble at Todoist's side, or too many requests: the change goes again
/// later, and Todoist's wait is kept to.
#[test]
fn trouble_there_is_waited_out() {
    let server = Standin::start("ordinary");
    let d = Desk::ready(&server);
    let t = d.task("Book the ferry").unwrap();
    d.go(&edit::priority(&t, 4));
    server.fault(Fault::Stumble("item_update".into()));
    let r = d.sync();
    assert_eq!((r.again, r.refused), (1, 0));
    assert_eq!(d.book().unsent(), 1);
    server.fault(Fault::Status(503));
    assert!(matches!(d.round(), Err(Failure::Net(Net::Server(_)))));
    server.fault(Fault::Status(429));
    assert_eq!(d.round(), Err(Failure::Net(Net::Wait(30))));
    let asked = server.asked().len();
    assert!(matches!(d.round(), Err(Failure::Net(Net::Wait(1..30)))));
    assert_eq!(server.asked().len(), asked, "nothing is asked before the wait is over");
    d.clock.set(d.clock.get() + 60);
    d.sync();
    assert_eq!(server.object("items", &t.id).unwrap()["priority"], json!(4));
}

/// A change that may or may not have arrived, two weeks ago, isn't sent
/// again by itself: Todoist may have forgotten its ID.
#[test]
fn an_old_unanswered_change_is_asked_about() {
    let server = Standin::start("ordinary");
    let d = Desk::ready(&server);
    d.go(&edit::add(&d.book().shown, &plain("Buy a hose")).0);
    server.fault(Fault::DropAnswer);
    d.round().unwrap_err();
    d.clock.set(d.clock.get() + 15 * 24 * 3600);
    d.sync();
    let b = d.book();
    assert_eq!(b.undecided().map(|q| q.state).collect::<Vec<_>>(), [State::Asked]);
    assert_eq!(server.all("items").iter().filter(|t| text(t, "content") == "Buy a hose").count(), 1);
    d.store.discard(b.undecided().next().unwrap().seq).unwrap();
    assert_eq!(d.book().shown.tasks.values().filter(|t| t.title == "Buy a hose").count(), 1);
}

/// With the switch on read-only no command leaves, whichever it is, and
/// none is lost: they go when the switch is turned.
#[test]
fn read_only_sends_no_command() {
    let server = Standin::start("ordinary");
    let mut d = Desk::ready(&server);
    d.api = api(&server, Guard::ReadOnly);
    for kind in KNOWN {
        d.store.enqueue(&[Command::new(kind, json!({ "id": "1" }))], 1).unwrap();
    }
    d.sync();
    assert_eq!(server.commands(), Vec::<String>::new());
    assert_eq!(d.book().unsent(), KNOWN.len());
    // Past the queue as well: the way out itself refuses.
    for kind in KNOWN {
        let c = Command::new(kind, json!({ "id": "1" }));
        assert!(matches!(d.api.sync("*", &[], &[json!({ "type": c.kind, "uuid": c.uuid, "args": c.args })], &|_, _| true), Err(Net::Guarded(_))), "{kind}");
    }
    assert!(matches!(d.api.upload(Path::new("/etc/hostname"), "x", "text/plain"), Err(Net::Guarded(_))));
    assert_eq!(server.commands(), Vec::<String>::new());
}

/// In the narrow mode only what is in the named project can change.
#[test]
fn one_project_can_be_written_alone() {
    let server = Standin::start("ordinary");
    let mut d = Desk::ready(&server);
    let trip = d.book().shown.projects.values().find(|p| p.name == "Trip to Texel").unwrap().id.clone();
    d.api = api(&server, Guard::OneProject(trip.clone()));
    let before: Vec<Value> = server.all("items").into_iter().filter(|t| text(t, "project_id") != &*trip).collect();
    let w = d.book().shown;
    let (inside, outside) = (d.task("Book the ferry").unwrap(), d.task("Send the minutes").unwrap());
    d.go(&edit::title(&inside, "Book the early ferry"));
    d.go(&edit::add(&w, &New { project: Some(trip.clone()), ..plain("Buy a map") }).0);
    d.go(&edit::title(&outside, "Never"));
    d.go(&edit::delete(&outside));
    d.go(&edit::move_to(&w, &outside, &To::Project(trip.clone()), None).unwrap());
    d.go(&edit::move_to(&w, &inside, &To::Project(outside.project.clone()), None).unwrap());
    d.go(&edit::add(&w, &plain("In the Inbox")).0);
    d.go(&edit::delete_project(&outside.project));
    d.go(&edit::add_label("new", "red", false).0);
    for (kind, object) in [("PROJECT", Some(&*trip)), ("PROJECT", Some(&*outside.project)), ("TODAY", None)] {
        d.go(&edit::view(&w, kind, object, json!({ "sorted_by": "priority" })));
    }
    d.sync();
    let kept: BTreeSet<String> = d.book().refused().map(|q| format!("{} {}", q.command.kind, text(&q.command.args, "content"))).collect();
    assert_eq!(kept.iter().map(|k| k.trim()).collect::<Vec<_>>(), ["item_add In the Inbox", "item_delete", "item_move", "item_update Never", "label_add", "project_delete", "view_options_set"]);
    assert_eq!(d.book().refused().count(), 9, "{:#?}", d.book().queue);
    assert!(server.task("Book the early ferry").is_some() && server.task("Buy a map").is_some());
    let after: Vec<Value> = server.all("items").into_iter().filter(|t| text(t, "project_id") != &*trip).collect();
    assert_eq!(before, after);
    assert_eq!(server.commands().iter().collect::<BTreeSet<_>>().len(), 3);
    assert_eq!(d.book().base.views.get(&*format!("project:{trip}")).and_then(|v| v.sorted_by.clone()).as_deref(), Some("priority"));
}

/// A whole project made without a connection arrives as it was made.
#[test]
fn things_made_offline_belong_together() {
    let server = Standin::start("ordinary");
    let d = Desk::ready(&server);
    let (p, project) = edit::add_project(&ProjectForm { name: "Attic".into(), color: "teal".into(), view: "board".into(), ..ProjectForm::default() });
    d.go(&p);
    let (s, section) = edit::add_section(&project, "Floor", "");
    d.go(&s);
    let (t, task) = edit::add(
        &d.book().shown,
        &New {
            project: Some(project.clone()),
            section: Some(section),
            due: Some(Due::on(At::Local(date(2030, 5, 1).at(9, 0, 0, 0)))),
            labels: vec!["loud".into()],
            reminders: vec![Remind::Before(30)],
            ..plain("Lay the boards")
        },
    );
    d.go(&t);
    d.go(&edit::add(&d.book().shown, &New { project: Some(project), parent: Some(task.clone()), ..plain("Buy screws") }).0);
    d.go(&edit::comment("item_id", &task, "Mind the pipes", None, None));
    // Long before the sync the person writes on.
    let shown = d.book().shown;
    assert_eq!((shown.children(&task).len(), shown.notes_of(&task).len(), shown.reminders_of(&task).len()), (1, 1, 1));
    d.sync();
    let t = server.task("Lay the boards").unwrap();
    let id = text(&t, "id");
    assert_eq!(t["labels"], json!(["loud"]));
    assert_eq!(server.task("Buy screws").unwrap()["parent_id"], t["id"]);
    assert_eq!(server.object("sections", text(&t, "section_id")).unwrap()["name"], json!("Floor"));
    assert_eq!(server.object("projects", text(&t, "project_id")).unwrap()["view_style"], json!("board"));
    assert_eq!(server.all("notes").iter().filter(|n| text(n, "item_id") == id).count(), 1);
    assert_eq!(server.all("reminders").iter().filter(|r| text(r, "item_id") == id).count(), 1);
    // An edit written with the ID it had here still finds it.
    let mut old = (**shown.tasks.get(&task).unwrap()).clone();
    old.title = "Lay the boards".into();
    d.go(&edit::title(&old, "Lay the oak boards"));
    assert!(d.task("Lay the oak boards").is_some());
    d.sync();
    assert!(server.task("Lay the oak boards").is_some());
    assert_eq!(d.book().queue.len(), 0);
}

/// "Tomorrow" is the day after it was typed, however late it is sent.
#[test]
fn tomorrow_is_fixed_when_it_is_typed() {
    let server = Standin::start("ordinary");
    let d = Desk::ready(&server);
    let monday = date(2030, 10, 21).at(23, 50, 0, 0).to_zoned(TimeZone::UTC).unwrap();
    let w = d.book().shown;
    let q = tickbox_core::quick::read("Water the ferns tomorrow", &w, &tickbox_core::when::Context::new(monday, &w.user), None, &Default::default());
    d.go(&edit::add(&w, &New { due: q.due, ..plain(&q.title) }).0);
    d.sync();
    assert_eq!(server.task("Water the ferns").unwrap()["due"]["date"], json!("2030-10-22"));
}

/// A repeating task that is completed gets its next date from Todoist,
/// and Undo gives the old one back. An ordinary one takes its subtasks
/// along, and Undo brings each of them back.
#[test]
fn completing_and_undoing() {
    let server = Standin::start("ordinary");
    let d = Desk::ready(&server);
    let mut h = History::default();
    let water = d.task("Water the tomatoes").unwrap();
    let was = server.object("items", &water.id).unwrap()["due"].clone();
    let step = edit::complete(&d.book().shown, &water);
    d.go(&step);
    h.push(step);
    assert!(d.task("Water the tomatoes").unwrap().closing, "it shows that its next date is still to come");
    d.sync();
    let next = server.object("items", &water.id).unwrap()["due"].clone();
    assert!(text(&next, "date") > text(&was, "date"), "{next}");
    assert_eq!(d.task("Water the tomatoes").unwrap().due.as_ref().unwrap().string, "every day at 19:00");
    d.undo(&mut h);
    d.sync();
    assert_eq!(server.object("items", &water.id).unwrap()["due"], was);
    assert!(d.task("Water the tomatoes").unwrap().recurring());

    let top = d.task("Choose the worktop").unwrap();
    let open = d.book().shown.children(&top.id).len();
    assert!(open > 1);
    let step = edit::complete(&d.book().shown, &top);
    d.go(&step);
    h.push(step);
    d.sync();
    assert!(yes(&server.object("items", &top.id).unwrap(), "checked"));
    assert!(d.task("Choose the worktop").is_none() && d.task("Collect the samples").is_none());
    assert!(d.book().shown.done.contains_key(&top.id));
    d.undo(&mut h);
    d.sync();
    assert_eq!(d.book().shown.children(&top.id).len(), open);
    assert!(yes(&server.task("Measure the corner").unwrap(), "checked"), "what was done before stays done");
}

/// Everything about an object but what its server keeps for itself.
fn comparable(server: &Standin) -> Vec<Value> {
    let mut all = Vec::new();
    for kind in ["items", "projects", "sections", "labels", "notes", "project_notes", "reminders"] {
        for mut v in server.all(kind) {
            for k in ["updated_at", "completed_at", "note_count"] {
                v.as_object_mut().unwrap().remove(k);
            }
            v["kind"] = json!(kind);
            // (No description is nothing or an empty text.)
            if v.get("description").is_some_and(Value::is_null) {
                v["description"] = json!("");
            }
            all.push(v);
        }
    }
    all
}

fn with_id_unless_reminder(v: &Value) -> Value {
    let mut v = v.clone();
    if v["kind"] == "reminders" {
        v["id"] = json!(0);
    }
    v
}

/// A task whose title becomes this line, every word of it typed.
fn retitled(w: &World, t: &tickbox_core::model::Task, line: &str) -> Step {
    let monday = date(2031, 1, 6).at(12, 0, 0, 0).to_zoned(TimeZone::UTC).unwrap();
    let q = tickbox_core::quick::read(line, w, &tickbox_core::when::Context::new(monday, &w.user), Some(&t.project), &Default::default());
    edit::retitle(w, t, &q.title, &q)
}

/// What is typed in a title changes what it names, and nothing else.
#[test]
fn words_in_a_title_change_the_task() {
    let server = Standin::start("ordinary");
    let d = Desk::ready(&server);
    let w = d.book().shown;
    let top = d.task("Choose the worktop").unwrap();
    let garden = w.projects.values().find(|p| p.name == "Garden").unwrap().id.clone();
    // Nothing that it has already is sent again.
    let same = tickbox_core::quick::Quick { project: Some(top.project.clone()), priority: Some(top.priority), labels: top.labels.clone(), due: top.due.clone(), ..Default::default() };
    assert!(edit::retitle(&w, &top, &top.title, &same).is_empty());
    assert_eq!(retitled(&w, &top, "Choose the worktop p4").did, edit::Did::Priority);
    // (And what is left without a title keeps the one it has.)
    d.go(&retitled(&w, &top, "friday 9:00 @phone !30mb // Ask for oak"));
    let is = d.task("Choose the worktop").unwrap();
    assert_eq!((&is.project, is.priority, is.deadline), (&top.project, top.priority, top.deadline));
    assert_eq!(is.due.as_ref().unwrap().at, Some(At::Local(date(2031, 1, 10).at(9, 0, 0, 0))));
    assert_eq!(is.labels, top.labels.iter().cloned().chain(["phone".to_owned()]).collect::<Vec<_>>());
    assert!(is.description.starts_with(top.description.trim_end()) && is.description.ends_with("Ask for oak"), "{}", is.description);
    let step = retitled(&d.book().shown, &is, "Choose it #Garden no date");
    d.go(&step);
    let is = d.task("Choose it").unwrap();
    assert_eq!((&is.project, &is.section, &is.due), (&garden, &None, &None));
    // Typed with a time, a reminder comes in place of the automatic one.
    let ferry = d.task("Book the ferry").unwrap();
    let rings = |line: &str| retitled(&d.book().shown, &ferry, line).forward.iter().filter(|c| c.kind == "reminder_add").count();
    assert_eq!((rings("Book the ferry friday"), rings("Book the ferry friday 9:00"), rings("Book the ferry friday 9:00 !1hb")), (0, 1, 1));
}

/// What was changed without a network reaches Todoist in an order that holds:
/// a task that was changed, moved to a place and changed again gets that place.
#[test]
fn a_place_after_a_move_is_not_sent_before_it() {
    let server = Standin::start("ordinary");
    let d = Desk::ready(&server);
    let garden = d.book().shown.projects.values().find(|p| p.name == "Garden").unwrap().id.clone();
    let ferry = || d.task("Book the ferry").unwrap();
    d.go(&edit::priority(&ferry(), 4));
    d.go(&edit::move_to(&d.book().shown, &ferry(), &To::Project(garden.clone()), Some(0)).unwrap());
    d.go(&edit::deadline(&ferry(), Some(date(2031, 1, 2))));
    let first = |d: &Desk| d.book().shown.roots(&garden, None)[0].title.clone();
    assert_eq!(first(&d), "Book the ferry");
    d.sync();
    assert_eq!((first(&d), ferry().priority, ferry().deadline), ("Book the ferry".into(), 4, Some(date(2031, 1, 2))));
    // The changes before the move are still one, and so are those after it.
    assert_eq!(server.commands(), ["item_update", "item_move", "item_update"]);
}

/// Every kind of edit: what the window shows before the sync is what it
/// shows after it, and Undo leaves Todoist as it was, and Redo as it
/// was made, whether the change had been sent or not.
#[test]
fn every_edit_can_be_taken_back() {
    let server = Standin::start("ordinary");
    let d = Desk::ready(&server);
    let w = d.book().shown;
    let t = |n: &str| w.tasks.values().find(|t| t.title == n).cloned().unwrap();
    let project = |n: &str| w.projects.values().find(|p| p.name == n).cloned().unwrap();
    let section = |n: &str| w.sections.values().find(|s| s.name == n).cloned().unwrap();
    let label = |n: &str| w.label(n).cloned().unwrap();
    let (ferry, top, samples, kitchen, garden, beds, water) =
        (t("Book the ferry"), t("Choose the worktop"), t("Collect the samples"), project("Kitchen"), project("Garden"), project("Raised beds"), section("Water and power"));
    let some_note = w.notes_of(&top.id)[0].clone();
    let some_reminder = w.reminders_of(&top.id)[0].clone();
    let due = Due::on(At::Day(date(2031, 1, 2)));
    let steps: Vec<(&str, Step)> = vec![
        ("add", edit::add(&w, &New { project: Some(kitchen.id.clone()), before: Some(top.id.clone()), ..plain("Before it") }).0),
        ("title", edit::title(&ferry, "X")),
        ("description", edit::description(&ferry, "X")),
        ("words in a title", retitled(&w, &ferry, "Book it #Garden friday 9:00 {sat} !30mb for 45m @phone p1 // By bike")),
        ("a section in a title", retitled(&w, &samples, "Collect /Water and power p1")),
        ("no date in a title", retitled(&w, &ferry, "Book the ferry no date")),
        ("priority", edit::priority(&ferry, 1)),
        ("date", edit::due(&w, &ferry, Some(due))),
        ("time", edit::due(&w, &ferry, Some(Due::on(At::Local(date(2031, 1, 2).at(8, 0, 0, 0)))))),
        ("no date", edit::due(&w, &ferry, None)),
        ("repeat", edit::due(&w, &ferry, Some(Due::repeat("every mon", "en")))),
        ("deadline", edit::deadline(&ferry, Some(date(2031, 1, 2)))),
        ("duration", edit::duration(&top, Some(tickbox_core::model::Duration::minutes(45)))),
        ("label on", edit::label(&w, &ferry, "phone", true)),
        ("label off", edit::label(&w, &t("Order the tiles"), "shop", false)),
        ("complete", edit::complete(&w, &ferry)),
        ("move", edit::move_to(&w, &ferry, &To::Project(garden.id.clone()), Some(0)).unwrap()),
        ("move to section", edit::move_to(&w, &top, &To::Section(water.id.clone()), Some(1)).unwrap()),
        ("move under", edit::move_to(&w, &ferry, &To::Under(top.id.clone()), None).unwrap()),
        ("reorder", edit::reorder(&w, &samples, 0)),
        ("indent", edit::indent(&w, &samples).unwrap()),
        ("outdent", edit::outdent(&w, &samples).unwrap()),
        ("fold", edit::fold(&top, true)),
        ("duplicate", edit::duplicate(&w, &top).0),
        ("reminder", edit::remind(&ferry, &Remind::At(Due::on(At::Local(date(2031, 1, 2).at(8, 0, 0, 0)))))),
        ("comment", edit::comment("item_id", &ferry.id, "X", None, None)),
        ("project comment", edit::comment("project_id", &garden.id, "X", None, None)),
        ("change comment", edit::change_comment(&some_note.id, &some_note.text, "X")),
        ("new project", edit::add_project(&ProjectForm { name: "X".into(), color: "red".into(), ..ProjectForm::default() }).0),
        (
            "change project",
            edit::change_project(
                &beds,
                &ProjectForm {
                    name: "X".into(),
                    color: "red".into(),
                    description: "Y".into(),
                    parent: Some(kitchen.id.clone()),
                    view: "board".into(),
                    favorite: true,
                    icon: Some("house".into()),
                    workspace: None,
                    folder: None,
                },
            ),
        ),
        ("place project", edit::place_project(&w, &garden, None, 0).unwrap()),
        ("project under", edit::place_project(&w, &kitchen, Some(&garden.id), 0).unwrap()),
        ("archive project", edit::archive_project(&w, &garden, true)),
        ("duplicate project", edit::duplicate_project(&w, &kitchen, "Copy of Kitchen").0),
        ("new section", edit::add_section(&garden.id, "X", "Y").0),
        ("change section", edit::change_section(&water, "X", "Y")),
        ("fold section", edit::fold_section(&water, true)),
        ("place section", edit::place_section(&w, &water, 1)),
        ("move section", edit::move_section(&water, &garden.id)),
        ("duplicate section", edit::duplicate_section(&w, &water, "Copy").0),
        ("new label", edit::add_label("X", "red", true).0),
        ("change label", edit::change_label(&label("phone"), "mobile", "red", true)),
        ("place label", edit::place_label(&w, &label("phone"), 3)),
        ("view", edit::view(&w, "project", Some(&kitchen.id), json!({ "sorted_by": "priority", "sort_order": "desc" }))),
        ("today by hand", edit::place_today(&w, &[ferry.id.clone(), top.id.clone()], &top.id, 0)),
        ("reset subtasks", edit::reset_subtasks(true)),
        // (Last: it comes back under another ID.)
        ("drop reminder", edit::drop_reminder(&w, &some_reminder.id)),
    ];
    let ours = |b: &Book| {
        let mut v: Vec<String> = b
            .shown
            .tasks
            .values()
            .map(|t| {
                format!("{} {} {:?} {:?} {:?} {}", t.title, t.description, t.due.as_ref().map(|d| if d.recurring { d.string.clone() } else { format!("{:?}", d.at) }), t.deadline, t.labels, t.priority)
            })
            .collect();
        v.extend(b.shown.projects.values().map(|p| format!("{} {} {} {}", p.name, p.description, p.color, p.archived)));
        v.extend(b.shown.sections.values().map(|p| format!("{} {}", p.name, p.description)));
        v.extend(b.shown.notes.values().map(|p| p.text.clone()));
        let order: Vec<String> = [&kitchen.id, &garden.id]
            .iter()
            .flat_map(|p| places::lay(&b.shown, &Place::Project((*p).clone()), &Look::default(), &Zoned::now()))
            .flat_map(|g| g.rows)
            .map(|r| format!("{}{}", r.depth, r.task.title))
            .collect();
        v.sort();
        (v, order)
    };
    let before = comparable(&server);
    let mut h = History::default();
    for (name, step) in steps {
        assert!(!step.is_empty() && !step.back.is_empty(), "{name}");
        // Taken back before it left: Todoist hears nothing.
        let shown = ours(&d.book());
        d.go(&step);
        h.push(step);
        let after = ours(&d.book());
        d.undo(&mut h);
        assert_eq!(d.book().queue.len(), 0, "{name}");
        assert_eq!(ours(&d.book()), shown, "{name}: taken back here");
        // Again, sent, and taken back.
        let sent = server.commands().len();
        d.store.enqueue(&h.redo(&|id| d.book().now(id)).unwrap(), 1).unwrap();
        d.sync();
        assert!(server.commands().len() > sent);
        if name != "repeat" {
            let now = ours(&d.book());
            let only = |a: &[String], b: &[String]| a.iter().filter(|x| !b.contains(x)).cloned().collect::<Vec<_>>();
            assert_eq!((only(&after.0, &now.0), &after.1), (only(&now.0, &after.0), &now.1), "{name}: the window guessed otherwise than Todoist did");
        }
        let made = comparable(&server);
        assert!(made != before || ["today by hand", "reset subtasks", "view"].contains(&name), "{name} did nothing");
        d.undo(&mut h);
        d.sync();
        let now = comparable(&server);
        if name == "drop reminder" {
            let bare = |all: &[Value]| {
                let mut all: Vec<String> = all.iter().map(|v| with_id_unless_reminder(v).to_string()).collect();
                all.sort();
                all
            };
            assert_eq!(bare(&now), bare(&before));
            continue;
        }
        let (new, lost): (Vec<_>, Vec<_>) = (now.iter().filter(|v| !before.contains(v)).collect(), before.iter().filter(|v| !now.contains(v)).collect());
        assert!(new.is_empty() && lost.is_empty(), "{name}: taken back there, but\nnew: {new:#?}\nlost: {lost:#?}");
        assert_eq!(ours(&d.book()), shown, "{name}");
        assert_eq!(d.book().queue.len(), 0, "{name}");
    }
}

/// Sorting a project, and Today by hand: what Todoist has afterwards is
/// what another device shows.
#[test]
fn the_way_a_place_is_sorted_travels() {
    let server = Standin::start("ordinary");
    let (d, other) = (Desk::ready(&server), Desk::ready(&server));
    let w = d.book().shown;
    let kitchen = w.projects.values().find(|p| p.name == "Kitchen").unwrap().id.clone();
    let rows = |d: &Desk, p: &Place| places::lay(&d.book().shown, p, &Look::default(), &Zoned::now()).into_iter().last().unwrap().rows.into_iter().map(|r| r.task.id.clone()).collect::<Vec<_>>();
    d.go(&edit::view(&w, "project", Some(&kitchen), json!({ "sorted_by": "alphabetically", "sort_order": "desc" })));
    d.go(&edit::view(&w, "today", None, json!({ "sorted_by": "manual" })));
    let (today, project) = (Place::Today, Place::Project(kitchen));
    let day = rows(&d, &today);
    let last = day.last().unwrap().clone();
    d.go(&edit::place_today(&d.book().shown, &day, &last, 0));
    let mine = rows(&d, &today);
    assert_eq!(mine[0], last);
    // The first drag gives every task its place, the next only its own.
    let before = d.book().unsent();
    d.go(&edit::place_today(&d.book().shown, &mine, &mine[2], 1));
    assert_eq!(d.book().unsent(), before + 1);
    d.sync();
    other.sync();
    assert_eq!(rows(&other, &today), [mine[0].clone(), mine[2].clone(), mine[1].clone()].into_iter().chain(mine[3..].iter().cloned()).collect::<Vec<_>>());
    assert_eq!(rows(&other, &project), rows(&d, &project));
    assert_eq!(d.book().shown.tasks[&rows(&other, &project)[0]].title, "Pick the handles");
}

/// What a window shows of everything but the tasks' order.
fn shows(b: &Book) -> Vec<String> {
    let w = &b.shown;
    fn all<K, V: std::fmt::Debug>(m: &std::collections::HashMap<K, V>) -> impl Iterator<Item = String> {
        m.values().map(|v| format!("{v:?}"))
    }
    let mut out: Vec<String> = all(&w.filters).chain(all(&w.folders)).chain(all(&w.projects)).chain(all(&w.workspaces)).chain(all(&w.notes)).chain(all(&w.notices)).chain(all(&w.labels)).collect();
    out.extend(w.tasks.values().map(|t| format!("{} {:?} {:?}", t.title, t.labels, t.responsible)));
    out.extend(w.projects.keys().map(|p| format!("view {p} {:?}", Place::Project(p.clone()).view(w))));
    out.push(format!("{:?}", w.user.status));
    out.sort();
    out
}

/// Every kind of edit that sharing, filters and folders bring: the window
/// guesses what Todoist will say, another device hears the same, and Undo
/// leaves both as they were.
#[test]
fn every_edit_of_a_shared_account_is_as_todoist_makes_it() {
    let server = Standin::start("shared");
    // (A label of somebody else's, which only its tasks know.)
    let trip = server.all("projects").into_iter().find(|p| text(p, "name") == "Trip to Texel").unwrap();
    server.elsewhere("item_add", json!({ "project_id": trip["id"], "content": "Dry the tent", "labels": ["tent"] })).unwrap();
    let (d, other) = (Desk::ready(&server), Desk::ready(&server));
    let w = d.book().shown;
    let task = |n: &str| w.tasks.values().find(|t| t.title == n).cloned().unwrap();
    let project = |n: &str| w.projects.values().find(|p| p.name == n).cloned().unwrap();
    let filter = |n: &str| w.filters.values().find(|f| f.name == n).cloned().unwrap();
    let folder = w.folders.values().next().cloned().unwrap();
    let (ferry, trip, office, site, kitchen) = (task("Book the ferry"), project("Trip to Texel"), project("Office"), project("New website"), project("Kitchen"));
    let (urgent, theirs) = (filter("Urgent"), filter("Without an owner"));
    let mona: Id = "4712".into();
    let me = w.user.id.clone();
    let form = |f: &tickbox_core::model::Filter| FilterForm {
        name: "X".into(),
        query: "p1 & today".into(),
        description: "Y".into(),
        color: "red".into(),
        favorite: !f.favorite,
        workspace: f.workspace.clone(),
    };
    let note = w.notes.values().find(|n| n.text.starts_with("The one of 10:30")).cloned().unwrap();
    let news = w.notices.values().find(|n| n.kind == "item_assigned").unwrap().id.clone();
    let status = tickbox_core::model::Status { message: "Diving".into(), emoji: "🤿".into(), quiet: true, ..Default::default() };
    let columns = json!({ "property_settings": { "order": ["labels"], "properties": { "due": { "width": 170 } } }, "view_mode": "table" });
    d.go(&edit::view(&w, "project", Some(&kitchen.id), columns));
    d.sync();
    other.sync();
    let w = d.book().shown;
    let steps: Vec<(&str, Step)> = vec![
        ("assign", edit::assign(&ferry, Some(&mona))),
        ("assign nobody", edit::assign(&ferry, None)),
        ("new filter", edit::add_filter(&form(&urgent)).0),
        ("new team filter", edit::add_filter(&form(&theirs)).0),
        ("change filter", edit::change_filter(&urgent, &form(&urgent))),
        ("change team filter", edit::change_filter(&theirs, &form(&theirs))),
        ("place filter", edit::place_filter(&w, &urgent, 1)),
        ("new folder", edit::add_folder(&folder.workspace, "X").0),
        ("rename folder", edit::rename_folder(&folder, "X")),
        ("into a folder", edit::folder_of(&office, Some(&folder.id))),
        ("out of a folder", edit::folder_of(&site, None)),
        ("fold a team", edit::fold_workspace(&folder.workspace, true)),
        ("react", edit::react(&note, "❤️", &me)),
        ("react no more", edit::react(&note, "👍", &me)),
        ("rename a shared label", edit::rename_shared_label("tent", "camping")),
        ("read", edit::read_notices(&[news], false)),
        ("status", edit::status(Some(&status), None)),
        ("reset a view", edit::reset_view(&w, "project", Some(&kitchen.id))),
    ];
    let before = shows(&d.book());
    let mut h = History::default();
    for (name, step) in steps {
        assert!(!step.is_empty(), "{name}: nothing to do");
        d.go(&step);
        h.push(step);
        let guessed = shows(&d.book());
        assert_ne!(guessed, before, "{name} did nothing here");
        d.sync();
        other.sync();
        let differs = |a: &[String], b: &[String]| a.iter().filter(|x| !b.contains(x)).cloned().collect::<Vec<_>>();
        // (What is new has another ID there, and a key Todoist gave it.)
        if !name.starts_with("new") {
            let now = shows(&d.book());
            assert_eq!(differs(&guessed, &now), differs(&now, &guessed), "{name}: the window guessed otherwise than Todoist did");
        }
        assert_eq!(shows(&d.book()), shows(&other.book()), "{name}: another device");
        assert!(d.book().queue.is_empty(), "{name}: {:?}", d.book().queue);
        d.undo(&mut h);
        d.sync();
        other.sync();
        let now = shows(&d.book());
        assert_eq!(differs(&now, &before), differs(&before, &now), "{name}: taken back");
        assert_eq!(now, shows(&other.book()), "{name}: taken back, on another device");
    }
    // What can't be taken back.
    let steps: Vec<(&str, Step)> = vec![
        ("role", edit::set_role(&office.id, &mona, "READ_WRITE", None)),
        ("share", edit::share(&trip.id, "new@example.org", None)),
        ("unshare", edit::unshare(&trip.id, &w.person(&mona).unwrap())),
        ("no", edit::answer(w.notices.values().find(|n| n.invitation.is_some()).unwrap(), false).unwrap()),
        ("goals", edit::goals(json!({ "daily_goal": 7 }))),
        ("drop a shared label", edit::remove_shared_label("tent")),
        ("drop a filter", edit::delete_filter(&urgent)),
        ("drop a team filter", edit::delete_filter(&theirs)),
        ("drop a folder", edit::delete_folder(&folder)),
        ("read all", edit::read_all_notices()),
        ("leave", edit::leave_project(&trip.id)),
    ];
    for (name, step) in steps {
        let sent = server.commands().len();
        d.go(&step);
        d.sync();
        other.sync();
        assert!(server.commands().len() > sent, "{name} wasn't sent");
        assert!(d.book().queue.is_empty(), "{name}: {:?}", d.book().queue);
        assert_eq!(shows(&d.book()), shows(&other.book()), "{name}: another device");
    }
    // Everybody's view of a project, with its columns and then without.
    let mut mine = tickbox_core::model::ViewOption { sorted_by: Some("priority".into()), ..Default::default() };
    mine.columns.take(&json!({ "order": ["labels", "due"], "properties": { "due": { "width": 170 }, "labels": { "is_hidden": true } } }));
    for v in [mine, Default::default()] {
        d.go(&edit::view_for_all(&d.book().shown, &office.id, "table", &v));
        let guessed = shows(&d.book());
        d.sync();
        other.sync();
        assert_eq!(guessed, shows(&d.book()));
        assert_eq!(guessed, shows(&other.book()));
        assert_eq!(Place::Project(office.id.clone()).view(&d.book().shown).columns, v.columns);
    }
    let w = d.book().shown;
    assert!(!w.projects.contains_key(&trip.id) && w.filters.values().all(|f| f.name != "Urgent" && f.name != "Without an owner"));
    assert_eq!(w.unread(), 0);
}

/// Leaving somebody else's project takes it from the lists, at once and
/// on every device. One's own stays when the last other person goes, even
/// when Todoist then says that nobody is in it.
#[test]
fn a_project_goes_when_i_leave_it_and_stays_when_others_do() {
    let server = Standin::start("shared");
    let (d, other) = (Desk::ready(&server), Desk::ready(&server));
    let has = |b: &Book, name: &str| b.shown.projects.values().any(|p| p.name == name);
    let w = d.book().shown;
    let asked = w.notices.values().find(|n| n.invitation.is_some()).cloned().unwrap();
    d.go(&edit::answer(&asked, true).unwrap());
    d.sync();
    other.sync();
    assert!(has(&d.book(), "Band practice") && has(&other.book(), "Band practice"));
    let w = d.book().shown;
    let id = |name: &str| w.projects.values().find(|p| p.name == name).unwrap().id.clone();
    let (band, trip, me) = (id("Band practice"), id("Trip to Texel"), w.person(&w.user.id).unwrap());
    server.elsewhere("item_add", json!({ "project_id": &*band, "content": "Tune the piano" })).unwrap();
    d.sync();
    d.go(&edit::unshare(&band, &me));
    assert!(!has(&d.book(), "Band practice"));
    for x in [&d, &other] {
        x.sync();
        let b = x.book();
        assert!(b.queue.is_empty(), "{:?}", b.queue);
        assert!(!has(&b, "Band practice"));
        assert!(!b.shown.tasks.values().any(|t| t.title == "Tune the piano"));
    }
    // (The copy keeps what it had: Todoist deleted a membership only.)
    assert!(d.book().base.projects.contains_key(&band));
    for p in w.members_of(&trip) {
        server.elsewhere("delete_collaborator", json!({ "project_id": &*trip, "email": p.0.email })).unwrap();
    }
    d.sync();
    assert!(has(&d.book(), "Trip to Texel") && d.book().shown.members_of(&trip).is_empty());
}

/// Notifications of what others did: only what came after the sign-in,
/// only of the kinds that are on, and none while the status holds them.
#[test]
fn what_others_did_is_told_when_it_may_be() {
    use tickbox_core::model::{About, Status};
    let server = Standin::start("shared");
    let d = Desk::ready(&server);
    let mut w = d.book().shown;
    let now = Zoned::now();
    let at = now.timestamp().as_second();
    let told = |w: &World, shown: &[(String, Option<i64>)], since: i64, about: &[About]| {
        let (all, next) = remind::notices(w, &shown.iter().cloned().collect(), since, about, &now);
        (all.iter().map(|n| n.kind.clone()).collect::<Vec<_>>(), next)
    };
    let all = [About::Comments, About::Assignments, About::Completed, About::People];
    let day = at - 24 * 3600;
    assert_eq!(told(&w, &[], at, &all), (vec![], None));
    // (The one about a completed task was read.)
    assert_eq!(told(&w, &[], day, &all).0.len(), 3);
    assert_eq!(told(&w, &[], day, &[About::Comments]).0, ["note_added"]);
    let comment = remind::notice_key(&w.notices.values().find(|n| n.kind == "note_added").unwrap().id);
    assert_eq!(told(&w, &[(comment.clone(), None)], day, &[About::Comments]), (vec![], None));
    // (The notification server wasn't there: again in a while.)
    assert_eq!(told(&w, &[(comment.clone(), Some(at + 30))], day, &[About::Comments]), (vec![], Some(at + 30)));
    assert_eq!(told(&w, &[(comment, Some(at - 1))], day, &[About::Comments]).0, ["note_added"]);
    let quiet = |until: Option<i64>| Some(Status { message: "Diving".into(), quiet: true, until: until.map(|u| jiff::Timestamp::from_second(u).unwrap()), ..Status::default() });
    w.user.status = quiet(None);
    assert_eq!(told(&w, &[], day, &all), (vec![], None));
    w.user.status = quiet(Some(at + 60));
    assert_eq!(told(&w, &[], day, &all), (vec![], Some(at + 60)));
    w.user.status = quiet(Some(at - 60));
    assert_eq!(told(&w, &[], day, &all).0.len(), 3);
}

/// The columns of a table: each change leaves the others alone, here, at
/// Todoist and on another device, and so does taking it back.
#[test]
fn the_columns_of_a_table_travel() {
    let server = Standin::start("ordinary");
    let (d, other) = (Desk::ready(&server), Desk::ready(&server));
    let kitchen = d.book().shown.projects.values().find(|p| p.name == "Kitchen").unwrap().id.clone();
    let columns = |d: &Desk| Place::Project(kitchen.clone()).view(&d.book().shown).columns.clone();
    let set = |patch: Value| edit::view(&d.book().shown, "project", Some(&kitchen), json!({ "property_settings": patch }));
    let mut h = History::default();
    let mut seen = vec![columns(&d)];
    let steps = [
        json!({ "properties": { "due": { "width": 164 } } }),
        json!({ "order": ["labels", "due"] }),
        json!({ "properties": { "due": { "is_hidden": true }, "added_date": { "is_hidden": false } } }),
        json!({ "properties": { "due": { "is_hidden": false } } }),
    ];
    for patch in steps {
        let step = set(patch);
        d.go(&step);
        h.push(step);
        seen.push(columns(&d));
        d.sync();
        other.sync();
        assert_eq!((&columns(&d), &columns(&other)), (seen.last().unwrap(), seen.last().unwrap()));
    }
    let last = seen.pop().unwrap();
    assert_eq!((last.order, last.hidden.len(), last.widths["due"]), (vec!["labels".to_owned(), "due".into()], 0, 164));
    while let Some(was) = seen.pop() {
        d.undo(&mut h);
        assert_eq!(columns(&d), was);
        d.sync();
        other.sync();
        assert_eq!((&columns(&d), &columns(&other)), (&was, &was));
    }
}

/// Undo of something that was made, then Redo, and the change that came
/// after it: that has to find the new one.
#[test]
fn redo_finds_what_it_made_again() {
    let server = Standin::start("empty");
    let d = Desk::ready(&server);
    let mut h = History::default();
    let (add, id) = edit::add(&d.book().shown, &plain("Buy a hose"));
    d.go(&add);
    h.push(add);
    d.sync();
    let change = edit::priority(&d.task("Buy a hose").unwrap(), 4);
    d.go(&change);
    h.push(change);
    d.sync();
    d.undo(&mut h);
    d.undo(&mut h);
    d.sync();
    assert!(server.task("Buy a hose").is_none());
    for _ in 0..2 {
        d.store.enqueue(&h.redo(&|id| d.book().now(id)).unwrap(), 1).unwrap();
    }
    d.sync();
    let t = server.task("Buy a hose").unwrap();
    assert_eq!(t["priority"], json!(4));
    assert_ne!(text(&t, "id"), &*d.book().now(&id));
}

/// A comment waits for its file, the file for the connection. A file
/// that is gone is a refusal, not an endless wait.
#[test]
fn a_comment_goes_after_its_file() {
    let server = Standin::start("ordinary");
    let d = Desk::ready(&server);
    let t = d.task("Book the ferry").unwrap();
    std::fs::create_dir_all(d.store.outbox()).unwrap();
    let file = d.store.outbox().join("times.txt");
    std::fs::write(&file, "9:30\n10:30\n").unwrap();
    let about = |p: &Path| Some(json!({ "~path": p, "file_name": "times.txt", "file_type": "text/plain", "file_size": 11 }));
    d.go(&edit::comment("item_id", &t.id, "The times", about(&file), None));
    server.fault(Fault::Status(503));
    d.round().unwrap_err();
    let note = d.book().shown.notes_of(&t.id)[0].clone();
    assert!(note.file.as_ref().is_some_and(|f| f.waiting.is_some()), "it shows, and that it waits");
    d.sync();
    let n = server.all("notes").into_iter().find(|n| text(n, "content") == "The times").unwrap();
    assert_eq!((&n["file_attachment"]["file_size"], n["file_attachment"].get("~path")), (&json!(11), None));
    assert!(!file.exists(), "the copy in the outbox has done its work");
    let into = d._dir.path().join("got.txt");
    d.api.download(text(&n["file_attachment"], "file_url"), &into, &|_, _| true).unwrap();
    assert_eq!(std::fs::read_to_string(&into).unwrap(), "9:30\n10:30\n");

    d.go(&edit::comment("item_id", &t.id, "Gone", about(&file), None));
    assert_eq!(d.sync().refused, 1);
}

/// A comment on a project tells whoever the last one told, and who wrote
/// that. The first tells only those that are named in it.
#[test]
fn a_comment_on_a_project_tells_those_of_the_last_one() {
    let server = Standin::start("shared");
    let d = Desk::ready(&server);
    let id = |name: &str| d.book().shown.projects.values().find(|p| p.name == name).unwrap().id.clone();
    let (trip, site) = (id("Trip to Texel"), id("New website"));
    let told = |on: &str, text: &str| {
        let mut who: Vec<String> = edit::told_of_project(&d.book().shown, on, text).iter().map(|p| p.to_string()).collect();
        who.sort();
        who
    };
    assert_eq!(told(&trip, "Who has the tickets?"), [""; 0]);
    assert_eq!(told(&trip, "Who has the tickets, @Mona Example?"), ["4712"]);
    // Ada wrote the last one on the website, and told Mona.
    assert_eq!(told(&site, "Fine"), ["4712", "4714"]);
    // A comment that is told to one goes on with that one, sent or not.
    d.go(&edit::comment("project_id", &site, "For Mona alone", None, Some(&["4712".into()])));
    assert_eq!(told(&site, "And this"), ["4712"]);
    d.sync();
    assert_eq!(told(&site, "And this"), ["4712"]);
}

/// The same on a task, whose first comment goes to who made it, who is to
/// do it and who gave it. Whoever only commented hears of the answer.
#[test]
fn an_answer_on_a_task_tells_those_of_the_last_comment() {
    let server = Standin::start("shared");
    let d = Desk::ready(&server);
    let line = d.task("Write the first line").unwrap();
    let told = |w: &World, text: &str| {
        let mut who: Vec<String> = edit::told(w, &line, text).iter().map(|p| p.to_string()).collect();
        who.sort();
        who
    };
    // Mona gave it.
    let mut w = d.book().shown;
    assert!(w.notes_of(&line.id).is_empty());
    assert_eq!(told(&w, "Is it done?"), ["4712"]);
    // Ada has nothing to do with it, and asks Sam something.
    let asked = Note::read(&json!({ "id": "n1", "item_id": &*line.id, "content": "In English too?", "posted_uid": "4714", "posted_at": "2026-12-20T10:00:00Z", "uids_to_notify": ["4711"] })).unwrap();
    w.notes.insert(asked.id.clone(), asked.into());
    assert_eq!(told(&w, "Yes"), ["4714"]);
    assert_eq!(told(&w, "Yes, says @Mona Example"), ["4712", "4714"]);
    // After a comment that nobody was told of, nobody is, sent or not.
    d.go(&edit::comment("item_id", &line.id, "A note to myself", None, Some(&[])));
    assert_eq!(told(&d.book().shown, "And this"), [""; 0]);
    d.sync();
    assert_eq!(told(&d.book().shown, "And this"), [""; 0]);
}

/// Several programs of ours share the store: a second one that syncs
/// meanwhile does nothing, and sees what the first brought.
#[test]
fn one_sync_at_a_time() {
    let server = Standin::start("ordinary");
    let d = Desk::ready(&server);
    let other = Store::open(d._dir.path()).unwrap();
    let mut book = Book::open(&other).unwrap();
    let held = d.store.sync_lock().unwrap().unwrap();
    assert_eq!(sync::round(&other, &d.api, 1, &|| false), Err(Failure::Busy));
    drop(held);
    server.elsewhere("item_add", json!({ "content": "From the phone" })).unwrap();
    d.sync();
    assert!(book.refresh(&other).unwrap());
    assert!(book.shown.tasks.values().any(|t| t.title == "From the phone"));
    assert!(!book.refresh(&other).unwrap());
}

/// Todoist no longer takes the sync token, or the account's own.
#[test]
fn tokens_that_no_longer_hold() {
    let server = Standin::start("ordinary");
    let d = Desk::ready(&server);
    d.store.set_meta("sync_token", "from another time").unwrap();
    d.go(&edit::add(&d.book().shown, &plain("Buy a hose")).0);
    assert!(d.sync().full);
    assert!(server.task("Buy a hose").is_some());
    server.set_token("another");
    assert_eq!(d.round(), Err(Failure::Net(Net::Token)));
    assert!(d.task("Buy a hose").is_some());
}

/// A copy made by a Tickbox that didn't keep places yet gets them, though
/// they didn't change, and only one round reads everything.
#[test]
fn an_older_copy_is_read_in_full_once() {
    let server = Standin::start("shared");
    let d = Desk::ready(&server);
    let places = |d: &Desk| d.book().shown.spots.len();
    let all = places(&d);
    assert!(all > 0);
    let db = rusqlite::Connection::open(d._dir.path().join("copy.db")).unwrap();
    db.execute_batch("DELETE FROM object WHERE kind='locations'; DELETE FROM meta WHERE key='reads';").unwrap();
    assert_eq!(places(&d), 0);
    assert!(d.sync().full);
    assert_eq!(places(&d), all);
    assert!(!d.sync().full);
}

/// What each place shows, in Todoist's order.
#[test]
fn places_have_their_tasks_in_order() {
    let server = Standin::start("ordinary");
    let d = Desk::ready(&server);
    let now = Zoned::now();
    let day = jiff::ToSpan::hours(24);
    let (done, more) = sync::completed(&d.api, sync::Of::All, now.timestamp() - day * 80, now.timestamp() + day, None).unwrap();
    assert_eq!((done.len(), more), (5, None));
    d.store.keep_completed(&done).unwrap();
    let w = d.book().shown;
    let names = |p: Place, look: Look| -> Vec<(Heading, Vec<String>)> {
        places::lay(&w, &p, &look, &now).into_iter().map(|g| (g.heading, g.rows.into_iter().map(|r| format!("{}{}", "  ".repeat(r.depth), r.task.title)).collect())).collect()
    };
    let today = names(Place::Today, Look::default());
    assert_eq!(today[0], (Heading::Overdue, vec!["Order the tiles".into(), "Send the minutes".into()]));
    // By time, then priority; a repeat on Saturdays only when it is one.
    let mut want = vec!["Water the tomatoes", "Choose the worktop"];
    want.extend(["Book the ferry"]);
    let got: Vec<&str> = today[1].1.iter().map(String::as_str).filter(|t| *t != "Mow the lawn" && *t != "Return the drill to Joost").collect();
    assert_eq!((today[1].0.clone(), got), (Heading::Day(now.date()), want));
    let kitchen = w.projects.values().find(|p| p.name == "Kitchen").unwrap();
    let list = names(Place::Project(kitchen.id.clone()), Look::default());
    assert_eq!(list.iter().map(|g| g.1.len()).collect::<Vec<_>>(), [4, 3, 2]);
    assert_eq!(list[0].1, ["Order the tiles", "Choose the worktop", "  Ask two suppliers for a price", "  Collect the samples"]);
    let with = names(Place::Project(kitchen.id.clone()), Look { show_completed: true, ..Look::default() });
    assert_eq!(
        with[0].1,
        ["Order the tiles", "Choose the worktop", "  Ask two suppliers for a price", "  Collect the samples", "  Measure the corner", "Pay the deposit", "Draw the floor plan", "Choose the paint"]
    );
    let upcoming = names(Place::Upcoming, Look::default());
    assert!(upcoming.len() >= 8 && upcoming[1].0 == Heading::Day(now.date()));
    assert_eq!(names(Place::Label("phone".into()), Look::default())[0].1, ["Call the plumber about the tap", "Ask two suppliers for a price", "Ask Mona for the tent"]);
    assert_eq!(names(Place::Search("TILES grey".into()), Look::default())[0].1, ["Order the tiles"]);
    assert_eq!(names(Place::Search("zzz".into()), Look::default()), []);
    // A task by its ID, and by a link to it, with its title in it or not.
    let id = &*d.task("Order the tiles").unwrap().id;
    for text in [
        id.to_owned(),
        format!("https://app.todoist.com/app/task/{id}"),
        format!(" https://app.todoist.com/app/task/order-the-tiles-{id} "),
        format!("https://todoist.com/app/task/order-the-tiles-{id}?x=1#comment-2"),
    ] {
        assert_eq!(names(Place::Search(text.clone()), Look::default()).first().map(|g| g.1.clone()), Some(vec!["Order the tiles".into()]), "{text}");
    }
    let c = places::counts(&w, &now);
    assert_eq!((c.inbox, c.overdue, c.labels["phone"]), (3, 2, 3));
}

/// Todoist sends no completed subtasks, only how many there are: the row
/// of the task counts them before and after they are fetched.
#[test]
fn completed_subtasks_are_counted_before_they_are_known() {
    let server = Standin::start("ordinary");
    let d = Desk::ready(&server);
    let kids = |d: &Desk| {
        let (w, top) = (d.book().shown, d.task("Choose the worktop").unwrap());
        let rows = places::lay(&w, &Place::Project(top.project.clone()), &Look::default(), &Zoned::now()).remove(0).rows;
        rows.into_iter().find(|r| r.task.id == top.id).unwrap().kids
    };
    assert!(d.book().shown.done.values().all(|t| t.title != "Measure the corner"));
    assert_eq!(kids(&d), (1, 3));
    // One more, here, and taken back before Todoist heard of it.
    let mut h = History::default();
    let step = edit::complete(&d.book().shown, &d.task("Collect the samples").unwrap());
    d.go(&step);
    h.push(step);
    assert_eq!(kids(&d), (2, 3));
    d.undo(&mut h);
    assert_eq!(kids(&d), (1, 3));
    // One more, and Todoist counts it itself.
    let sample = d.task("Collect the samples").unwrap();
    d.go(&edit::complete(&d.book().shown, &sample));
    d.sync();
    assert_eq!(kids(&d), (2, 3));
    server.elsewhere("item_uncomplete", json!({ "id": &*sample.id })).unwrap();
    d.sync();
    assert_eq!(kids(&d), (1, 3));
    // The card fetches them: known now, and counted once.
    let top = d.task("Choose the worktop").unwrap();
    sync::fetch_completed(&d.store, &d.api, sync::Of::Task(&top.id), d.clock.get()).unwrap();
    let done: Vec<String> = d.book().shown.done.values().map(|t| t.title.clone()).collect();
    assert_eq!(done, ["Measure the corner"], "only its own");
    assert_eq!(kids(&d), (1, 3));
}

/// Taking back the first sort of a place gives it Todoist's own way
/// again, which has no name in its API.
#[test]
fn undo_of_a_sort_gives_the_way_it_was() {
    let server = Standin::start("ordinary");
    let d = Desk::ready(&server);
    let sorted = || server.all("view_options").into_iter().find(|v| text(v, "view_type") == "TODAY" || text(v, "view_type") == "today").map(|v| v["sorted_by"].clone());
    let mut h = History::default();
    let step = edit::view(&d.book().shown, "today", None, json!({ "sorted_by": "alphabetically", "sort_order": "asc" }));
    d.go(&step);
    h.push(step);
    d.sync();
    assert_eq!(sorted(), Some(json!("ALPHABETICALLY")), "Todoist takes it in capitals alone");
    d.undo(&mut h);
    d.sync();
    assert_eq!(sorted(), Some(Value::Null));
    assert_eq!(d.book().refused().count(), 0);
}

/// A reminder rings once, again for the next date of a repeat, again
/// after a snooze, and not for what was completed or for last month.
#[test]
fn reminders_ring_once() {
    let server = Standin::start("empty");
    let d = Desk::ready(&server);
    let tz = TimeZone::get("Europe/Amsterdam").unwrap();
    let at = |day: i8, h: i8, m: i8| date(2031, 3, day).at(h, m, 0, 0).to_zoned(tz.clone()).unwrap();
    let nine = Due::on(At::Local(date(2031, 3, 10).at(9, 0, 0, 0)));
    d.go(&edit::add(&d.book().shown, &New { due: Some(nine.clone()), reminders: vec![Remind::Before(30), Remind::At(Due::on(At::Local(date(2031, 3, 10).at(8, 30, 0, 0))))], ..plain("Call Mona") }).0);
    let w = d.book().shown;
    let mut shown = std::collections::HashMap::new();
    let early = remind::now(&w, &shown, 0, &at(10, 8, 0));
    assert_eq!((early.ring.len(), early.next), (0, Some(at(10, 8, 30).timestamp().as_second())));
    let ring = remind::now(&w, &shown, 0, &at(10, 8, 30));
    assert_eq!(ring.ring.len(), 1, "two reminders at one moment ring once");
    shown.insert(ring.ring[0].key.clone(), None);
    assert_eq!(remind::now(&w, &shown, 0, &at(10, 8, 31)), remind::Now::default());
    // Snoozed for ten minutes.
    let until = at(10, 8, 41).timestamp().as_second();
    shown.insert(ring.ring[0].key.clone(), Some(until));
    assert_eq!(remind::now(&w, &shown, 0, &at(10, 8, 40)).next, Some(until));
    assert_eq!(remind::now(&w, &shown, 0, &at(10, 8, 41)).ring.len(), 1);
    // The computer was off: this morning still counts, last week doesn't,
    // and neither does what was before the person signed in here.
    shown.clear();
    assert_eq!(remind::now(&w, &shown, 0, &at(10, 14, 0)).ring.len(), 1);
    assert_eq!(remind::now(&w, &shown, 0, &at(20, 14, 0)).ring.len(), 0);
    assert_eq!(remind::now(&w, &shown, at(10, 12, 0).timestamp().as_second(), &at(10, 14, 0)).ring.len(), 0);
    // Moved to the next day, it rings then too.
    shown.insert(ring.ring[0].key.clone(), None);
    let t = d.task("Call Mona").unwrap();
    d.go(&edit::due(&w, &t, Some(Due::on(At::Local(date(2031, 3, 11).at(9, 0, 0, 0))))));
    assert_eq!(remind::now(&d.book().shown, &shown, 0, &at(11, 8, 30)).ring.len(), 1);
    d.go(&edit::complete(&d.book().shown, &t));
    assert_eq!(remind::now(&d.book().shown, &shown, 0, &at(11, 8, 30)).ring.len(), 0);
}

/// As large an account as Todoist allows is read whole, and a full
/// answer that lacks what was completed meanwhile asks the archive, not
/// for each task by itself.
#[test]
fn a_full_account() {
    let server = Standin::start("full");
    let d = Desk::ready(&server);
    let b = d.book();
    assert_eq!((b.shown.projects.len(), b.shown.tasks.len()), (301, 600 + 298 * 12));
    let p = b.shown.projects.values().find(|p| p.name == "Project 3").unwrap().id.clone();
    let done: Vec<Id> = b.shown.roots(&p, None).iter().map(|t| t.id.clone()).collect();
    for t in &done {
        server.elsewhere("item_complete", json!({ "id": &**t })).unwrap();
    }
    server.forget_tokens();
    let asked = server.asked().len();
    d.sync();
    assert!(server.asked().len() - asked < 6, "{:?}", &server.asked()[asked..]);
    let b = d.book();
    assert!(done.iter().all(|t| !b.shown.tasks.contains_key(t) && b.shown.done.contains_key(t)));
}
