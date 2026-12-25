//! What goes to Todoist outside `/sync`, against the stand-in: what comes
//! back is read, and what the guard forbids never leaves the computer.

use tickbox_core::{
    Id, World,
    look::{self, Gives},
    model::text,
    net::{Api, Fault, Guard, Token},
    spots,
    standin::{Standin, TOKEN},
    sync,
    web::{self, Thing, Which},
    when::Context,
};

const LOCALE: &str = "en_GB";

fn api(server: &Standin, guard: Guard) -> Api {
    Api::new(&server.url(), Token::new(TOKEN).unwrap(), guard)
}

fn project(server: &Standin, name: &str) -> Id {
    let p = server.all("projects").into_iter().find(|p| text(p, "name") == name).unwrap_or_else(|| panic!("no project {name}"));
    text(&p, "id").into()
}

/// Names of a project's open tasks, in the order of their making.
fn tasks(server: &Standin, project: &str) -> Vec<String> {
    let mut all: Vec<_> = server.all("items").into_iter().filter(|t| text(t, "project_id") == project && t["checked"] != true).collect();
    all.sort_by_key(|t| text(t, "id").to_owned());
    all.iter().map(|t| text(t, "content").to_owned()).collect()
}

/// Everything that writes, each about the project it is given.
type Write = (&'static str, fn(&Api, &str) -> Result<(), Fault>);
const WRITES: &[Write] = &[
    ("add a template", |a, p| web::add_template(a, "none", p, LOCALE)),
    ("import into it", |a, p| web::import(a, "x", b"TYPE,CONTENT\n", Some(p)).map(drop)),
    ("a mail address", |a, p| web::address(a, "project", p, p).map(drop)),
    ("drop the address", |a, p| web::drop_address(a, "project", p, p)),
];
/// Those that are about the account.
const WIDER: &[Write] = &[
    ("use a template", |a, _| web::use_template(a, "none", None, LOCALE).map(drop)),
    ("save a template", |a, p| web::save_template(a, p, "x", "", "red", false)),
    ("delete a template", |a, _| web::delete_template(a, "none")),
    ("import a new project", |a, _| web::import(a, "x", b"TYPE,CONTENT\n", None).map(drop)),
];

/// Read-Only refuses every one of them, and the narrow guard lets out only
/// what is about its own project.
#[test]
fn the_guard_holds_for_what_sync_has_no_command_for() {
    let server = Standin::start("ordinary");
    let (kitchen, other) = (project(&server, "Kitchen"), project(&server, "Inbox"));
    let before = (server.all("projects").len(), server.all("items").len());
    let refused = |r: Result<(), Fault>, what: &str| assert!(matches!(r, Err(Fault::Guarded(_))), "{what} wasn't refused: {r:?}");
    let asked = server.asked().len();
    let reads = api(&server, Guard::ReadOnly);
    for (name, write) in WRITES.iter().chain(WIDER) {
        refused(write(&reads, &kitchen), name);
    }
    let one = api(&server, Guard::OneProject(kitchen.clone()));
    for (name, write) in WIDER {
        refused(write(&one, &kitchen), name);
    }
    assert_eq!(server.asked().len(), asked, "something was sent all the same");
    for (name, write) in WRITES {
        refused(write(&one, &other), name);
        assert!(!matches!(write(&one, &kitchen), Err(Fault::Guarded(_))), "{name}: its own project was refused");
    }
    assert_eq!((server.all("projects").len(), server.all("items").len()), before);
}

/// A project kept as a template, used, poured into another and deleted;
/// and the same by way of a CSV file.
#[test]
fn a_project_travels_as_a_template_and_as_csv() {
    let server = Standin::start("ordinary");
    let api = api(&server, Guard::Everything);
    let kitchen = project(&server, "Kitchen");
    let was = tasks(&server, &kitchen);
    assert!(web::templates(&api, true, "", LOCALE).unwrap().iter().all(|t| t.name != "Next kitchen"));
    web::save_template(&api, &kitchen, "Next kitchen", "For the next one", "red", false).unwrap();
    let t = web::templates(&api, true, "next", LOCALE).unwrap().into_iter().find(|t| t.name == "Next kitchen").unwrap();
    assert!(t.own && !t.team);
    let inside = web::inside(&api, &t.id, false, LOCALE).unwrap();
    assert_eq!(inside.tasks, was.len());
    assert_eq!(inside.sections.iter().map(|s| s.1.len()).sum::<usize>(), was.len());
    let sorted = |mut v: Vec<String>| {
        v.sort();
        v
    };
    let new = web::use_template(&api, &t.id, None, LOCALE).unwrap().unwrap();
    assert_ne!(new, kitchen);
    assert_eq!(sorted(tasks(&server, &new)), sorted(was.clone()));
    let inbox = project(&server, "Inbox");
    let n = tasks(&server, &inbox).len();
    web::add_template(&api, &t.id, &inbox, LOCALE).unwrap();
    assert_eq!(tasks(&server, &inbox).len(), n + was.len());
    web::delete_template(&api, &t.id).unwrap();
    assert!(web::templates(&api, true, "next", LOCALE).unwrap().is_empty());
    assert!(!web::templates(&api, false, "", LOCALE).unwrap().is_empty(), "Doist's own");

    let csv = web::csv(&api, &kitchen, true).unwrap();
    assert!(csv.starts_with("TYPE,CONTENT"), "{csv}");
    // (A quote and a line end in the name stay out of the request's own.)
    let new = web::import(&api, "Kitchen \"two\"\r\nX: y", csv.as_bytes(), None).unwrap().unwrap();
    assert_eq!(sorted(tasks(&server, &new)), sorted(was));
    assert!(matches!(web::import(&api, "x", b"not a template", None), Err(Fault::Refused(400, _))));
}

#[test]
fn an_address_for_mail_stays_until_it_is_removed() {
    let server = Standin::start("ordinary");
    let api = api(&server, Guard::Everything);
    let kitchen = project(&server, "Kitchen");
    let first = web::address(&api, "project", &kitchen, &kitchen).unwrap();
    assert!(first.contains('@'));
    assert_eq!(web::address(&api, "project", &kitchen, &kitchen).unwrap(), first);
    web::drop_address(&api, "project", &kitchen, &kitchen).unwrap();
    let copies = web::backups(&api).unwrap();
    assert!(copies.len() == 3 && copies.is_sorted_by(|a, b| a.0 > b.0), "newest first: {copies:?}");
}

/// The story of a project, of one kind of thing and of one task, each a
/// part of the whole.
#[test]
fn activity_is_asked_for_by_project_kind_and_task() {
    let server = Standin::start("shared");
    let api = api(&server, Guard::ReadOnly);
    let ask = |which: Which| {
        let (mut all, mut next) = web::activity(&api, &which, None).unwrap();
        while let Some(c) = next {
            let (more, after) = web::activity(&api, &which, Some(&c)).unwrap();
            all.extend(more);
            next = after;
        }
        all
    };
    let all = ask(Which::default());
    assert!(!all.is_empty() && all.is_sorted_by(|a, b| a.at >= b.at));
    let p = all.iter().find_map(|e| e.project.clone()).unwrap();
    let of = ask(Which { project: Some(p.clone()), ..Default::default() });
    assert!(!of.is_empty() && of.iter().all(|e| e.project.as_ref() == Some(&p)));
    let done = ask(Which { thing: Some(Thing::Task), what: Some("completed".into()), ..Default::default() });
    assert!(!done.is_empty() && done.iter().all(|e| e.thing == Thing::Task && e.what == "completed"));
    let t = done[0].id.clone();
    let story = ask(Which { task: Some(t.clone()), ..Default::default() });
    assert!(story.iter().any(|e| e.what == "completed") && story.iter().all(|e| e.id == t || e.task.as_ref() == Some(&t)));
}

/// The goals that were set are the ones that come back, and the days are
/// in order.
#[test]
fn what_was_done_and_the_goals_are_read() {
    let server = Standin::start("shared");
    let api = api(&server, Guard::Everything);
    let command = tickbox_core::Command::new("update_goals", serde_json::json!({ "daily_goal": 7, "weekly_goal": 31, "ignore_days": [6], "vacation_mode": 1, "karma_disabled": 0 }));
    let sent = [serde_json::json!({ "type": command.kind, "uuid": command.uuid, "args": command.args })];
    api.sync("*", &["user"], &sent, &|_, _| true).unwrap();
    let s = web::stats(&api).unwrap();
    assert_eq!((s.daily_goal, s.weekly_goal, s.days_off, s.vacation, s.karma_off), (7, 31, vec![6], true, false));
    assert!(s.days.len() == 7 && s.days.is_sorted_by(|a, b| a.from < b.from));
    assert!(s.weeks.len() == 4 && s.weeks.is_sorted_by(|a, b| a.to < b.from));
}

/// The tasks that were just completed reached a goal when it is met with
/// them and wasn't without them.
#[test]
fn a_goal_is_reached_once() {
    let today: jiff::civil::Date = "2026-12-23".parse().unwrap();
    let stats = |day: i64, week: i64, vacation: i64, karma_disabled: i64| {
        web::Stats::read(&serde_json::json!({
            "days_items": [{ "date": "2026-12-22", "total_completed": 9 }, { "date": "2026-12-23", "total_completed": day }],
            "week_items": [{ "from": "2026-12-21", "to": "2026-12-27", "total_completed": week }],
            "goals": { "daily_goal": 5, "weekly_goal": 25, "vacation_mode": vacation, "karma_disabled": karma_disabled },
        }))
    };
    for (day, week, n, reached, nearly) in [
        (5, 12, 1, Some(web::Goal::Day), false),
        (6, 12, 1, None, false),
        (6, 12, 2, Some(web::Goal::Day), false),
        (4, 12, 1, None, true),
        (3, 12, 1, None, false),
        (5, 25, 1, Some(web::Goal::Week), false),
        (8, 25, 1, Some(web::Goal::Week), false),
    ] {
        let s = stats(day, week, 0, 0);
        assert_eq!((s.reached(today, n), s.nearly(today, n)), (reached, nearly), "{day} today and {week} this week, {n} of them now");
    }
    // Todoist doesn't measure them on holiday, or without Karma.
    for s in [stats(5, 25, 1, 0), stats(5, 25, 0, 1), stats(4, 24, 1, 0)] {
        assert!(s.reached(today, 1).is_none() && !s.nearly(today, 1));
    }
}

/// What the search over OpenStreetMap answers: a street without a name is
/// called by its address, and one place isn't shown twice.
#[test]
fn places_are_told_apart() {
    let v = serde_json::json!({ "features": [
        { "geometry": { "coordinates": [4.9, 52.37] }, "properties": { "name": "Market", "street": "Damrak", "housenumber": "1", "city": "Amsterdam", "country": "Netherlands" } },
        { "geometry": { "coordinates": [4.9, 52.38] }, "properties": { "name": "Market", "street": "Damrak", "housenumber": "1", "city": "Amsterdam", "country": "Netherlands" } },
        { "geometry": { "coordinates": [4.8, 53.05] }, "properties": { "street": "Kikkertstraat", "housenumber": "3", "city": "De Cocksdorp" } },
        { "geometry": {}, "properties": { "name": "Nowhere" } },
        { "geometry": { "coordinates": [1, 2] }, "properties": {} },
    ] });
    let found = spots::read(&v);
    let lines: Vec<_> = found.iter().map(|f| (f.name.as_str(), f.about.as_str())).collect();
    assert_eq!(lines, [("Market", "Damrak 1, Amsterdam, Netherlands"), ("Kikkertstraat 3", "De Cocksdorp")]);
    assert_eq!((found[0].spot.lat.as_str(), found[0].spot.long.as_str(), found[0].spot.radius), ("52.37", "4.9", spots::RADIUS));
}

/// A task added to a filter's list gets what the query says of all in it,
/// and nothing that is only one of several ways in.
#[test]
fn a_filter_gives_a_new_task_what_it_asks_for() {
    let server = Standin::start("ordinary");
    let dir = tempfile::tempdir().unwrap();
    let store = tickbox_core::Store::open(dir.path()).unwrap();
    sync::round(&store, &api(&server, Guard::ReadOnly), sync::now(), &|| false).unwrap();
    let w: World = tickbox_core::Book::open(&store).unwrap().shown;
    let c = Context::new(sync::clock(), &w.user);
    let today = c.now.date();
    let gives = |q: &str| look::gives(&w, q, &c);
    let kitchen = project(&server, "Kitchen");
    assert_eq!(gives("today & p1 & @PHONE & #kitchen"), Gives { day: Some(today), priority: Some(1), labels: vec!["phone".into()], project: Some(kitchen) });
    for q in ["p1 | p2", "!p1", "@ph*", "no date", "nonsense(", "(@phone | @waiting) & !subtask"] {
        assert_eq!(gives(q), Gives::default(), "{q}");
    }
}
