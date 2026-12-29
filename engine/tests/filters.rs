//! Filter queries: Doist's own rows for how each is read, and the help
//! centre's examples for what each finds, on a made-up account.

use std::sync::Arc;

use jiff::{Zoned, civil::date, tz::TimeZone};
use serde_json::{Value, json};
use tickbox_core::{
    World,
    dates::{self, Why},
    filter::{self, Against, Fault, Field, Node, Side, Test, Who},
    look::{self, Age, Days, Layout, Only, Whose},
    model::{Duration, Filter, Folder, Person, Project, Section, Task, User, ViewOption, Workspace},
    places::{self, Heading, Look, Place},
    when::Context,
};

fn now() -> Zoned {
    // A Wednesday.
    date(2030, 10, 23).at(10, 0, 0, 0).to_zoned(TimeZone::get("Europe/Amsterdam").unwrap()).unwrap()
}

fn context(lang: &str) -> Context {
    Context::new(now(), &User { lang: lang.into(), ..User::default() })
}

/// Every phrase of Doist's in nineteen languages is the word it should be,
/// and says whether its list is about dates.
#[test]
fn doists_own_rows() {
    let mut wrong = Vec::new();
    let mut n = 0;
    for line in include_str!("filter-rows.txt").lines().filter(|l| !l.starts_with('#')) {
        let [lang, query, token, dates]: [&str; 4] = line.split('\t').collect::<Vec<_>>().try_into().unwrap();
        n += 1;
        let parts = filter::read(query, &context(if lang.is_empty() { "en" } else { lang }));
        let [part] = &parts[..] else { panic!("{query}: {} lists", parts.len()) };
        let when = |f: Field, s: Side| matches!(&part.what, Ok(Node::Is(Test::When(a, b, _))) if (*a, *b) == (f, s));
        let is = |found: fn(&Test) -> bool| matches!(&part.what, Ok(Node::Is(t)) if found(t));
        let right = match token {
            "" => part.what.is_ok(),
            "NO_PRIORITY" => is(|t| *t == Test::Priority(4)),
            "PRIORITY" => is(|t| *t == Test::Priority(1)),
            "OVERDUE" => is(|t| *t == Test::Overdue),
            "WITHIN_DAYS" => is(|t| matches!(t, Test::Within(_))),
            "NO_DUE_DATE" => is(|t| *t == Test::NoDue),
            "NO_DATE" => is(|t| *t == Test::NoDate),
            "NO_DEADLINE" => is(|t| *t == Test::NoDeadline),
            "NO_TIME" => is(|t| *t == Test::NoTime),
            "NO_LABELS" => is(|t| *t == Test::NoLabels),
            "TO_ME" => is(|t| *t == Test::AssignedTo(Who::Me)),
            "TO_OTHERS" => is(|t| *t == Test::AssignedTo(Who::Others)),
            "ALL" | "VIEW_ALL" => is(|t| *t == Test::All),
            "LABEL" => is(|t| matches!(t, Test::Label(_))),
            "PROJECT" => is(|t| matches!(t, Test::Projects(_))),
            "PROJECT_SINGLE" => is(|t| matches!(t, Test::Project(_))),
            "SECTION" => is(|t| matches!(t, Test::Section(_))),
            "SEARCH" => is(|t| matches!(t, Test::Search(_))),
            "ASSIGNED_TO" => is(|t| matches!(t, Test::AssignedTo(Who::Named(_)))),
            "ASSIGNED_BY" => is(|t| matches!(t, Test::AssignedBy(Who::Named(_)))),
            "ADDED_BY" => is(|t| matches!(t, Test::AddedBy(Who::Named(_)))),
            "ASSIGNED" => is(|t| *t == Test::Assigned),
            "SHARED" => is(|t| *t == Test::Shared),
            "SUBTASK" => is(|t| *t == Test::Subtask),
            "DUE_RECURRING" => is(|t| *t == Test::Repeats),
            "UNCOMPLETABLE" => is(|t| *t == Test::Uncompletable),
            "WORKSPACE_SINGLE" => is(|t| matches!(t, Test::Workspace(_))),
            "DUE" => when(Field::Due, Side::On),
            "DUE_BEFORE" => when(Field::Due, Side::Before),
            "DUE_AFTER" => when(Field::Due, Side::After),
            "DATE" => when(Field::Date, Side::On),
            "DATE_BEFORE" => when(Field::Date, Side::Before),
            "DATE_AFTER" => when(Field::Date, Side::After),
            "DEADLINE" => when(Field::Deadline, Side::On),
            "DEADLINE_BEFORE" => when(Field::Deadline, Side::Before),
            "DEADLINE_AFTER" => when(Field::Deadline, Side::After),
            "CREATED" => when(Field::Added, Side::On),
            "CREATED_BEFORE" => when(Field::Added, Side::Before),
            "CREATED_AFTER" => when(Field::Added, Side::After),
            t => panic!("{t} is new"),
        };
        if !right || part.dates != (dates == "true") {
            wrong.push(format!("{line} -> {:?} {}", part.what, part.dates));
        }
    }
    assert!(n > 1600);
    assert!(wrong.is_empty(), "{} of {n}:\n{}", wrong.len(), wrong.join("\n"));
}

/// The account the help centre's examples are tried on. Each task is a
/// letter.
fn account() -> World {
    let mut w = World { user: User { id: "1".into(), name: "Sam Example".into(), email: "sam@example.org".into(), ..User::default() }, ..World::default() };
    for (id, name, email) in [("2", "Mona Example", "mona@example.org"), ("3", "Steve Gray", "steve@example.org")] {
        w.people.insert(id.into(), Arc::new(Person { id: id.into(), name: name.into(), email: email.into(), image: None }));
    }
    w.workspaces.insert("90".into(), Arc::new(Workspace::read(&json!({ "id": "90", "name": "Doist" })).unwrap()));
    w.folders.insert("f".into(), Arc::new(Folder::read(&json!({ "id": "f", "name": "Design team", "workspace_id": "90" })).unwrap()));
    for (id, name, more) in [
        ("inbox", "Inbox", json!({ "inbox_project": true })),
        ("work", "Work", json!({})),
        ("school", "School", json!({})),
        ("science", "Science", json!({ "parent_id": "school" })),
        ("site", "Site (new)", json!({ "workspace_id": "90", "folder_id": "f", "is_shared": true })),
    ] {
        let mut v = json!({ "id": id, "name": name });
        v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        w.projects.insert(id.into(), Arc::new(Project::read(&v).unwrap()));
    }
    w.user.inbox = Some("inbox".into());
    w.sections.insert("meet".into(), Arc::new(Section::read(&json!({ "id": "meet", "name": "Meetings", "project_id": "work" })).unwrap()));
    let day = |d: &str| json!({ "date": d });
    let each: [(&str, &str, &str, Value); 12] = [
        ("a", "work", "Meeting notes", json!({ "due": day("2030-10-23"), "priority": 4, "labels": ["email"] })),
        ("b", "work", "Send an email to the printer", json!({ "due": day("2030-10-23T11:00:00"), "section_id": "meet", "priority": 3 })),
        ("c", "inbox", "Email, then send the photos", json!({ "labels": ["home stuff"] })),
        ("d", "inbox", "Pay the rent", json!({ "due": { "date": "2030-10-20", "is_recurring": true, "string": "every month" }, "priority": 2 })),
        ("e", "science", "Read https://example.org", json!({ "deadline": day("2030-10-25") })),
        ("f", "school", "Homework", json!({ "due": day("2030-10-28"), "parent_id": "g" })),
        ("g", "school", "Essay", json!({ "due": day("2030-10-26") })),
        ("h", "site", "Site plan", json!({ "responsible_uid": "2", "assigned_by_uid": "1" })),
        ("i", "site", "Logo", json!({ "responsible_uid": "1", "assigned_by_uid": "3", "due": day("2030-10-31") })),
        ("j", "site", "Invoice", json!({ "responsible_uid": "2", "assigned_by_uid": "3", "due": day("2030-11-01"), "added_by_uid": "2" })),
        ("k", "work", "* A line", json!({ "due": day("2030-10-22T23:00:00") })),
        ("l", "inbox", "An old one", json!({ "due": day("2030-11-05"), "deadline": day("2030-10-21"), "added_at": "2028-01-03T09:00:00Z" })),
    ];
    for (id, project, content, more) in each {
        let mut v = json!({ "id": id, "project_id": project, "content": content, "priority": 1, "labels": [], "added_at": "2030-10-23T06:00:00Z", "added_by_uid": "1" });
        v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        w.tasks.insert(id.into(), Arc::new(Task::read(&v).unwrap()));
    }
    w
}

/// What a calendar shows from the 21st up to and with the 27th: the day,
/// the letter, the hour, and what isn't simply due.
#[test]
fn a_week_of_a_place() {
    let mut w = account();
    let change = |w: &mut World, id: &str, f: &dyn Fn(&mut Task)| {
        let mut t = Task::clone(&w.tasks[id]);
        f(&mut t);
        w.tasks.insert(id.into(), Arc::new(t));
    };
    change(&mut w, "d", &|t| {
        let d = t.due.as_mut().unwrap();
        (d.string, d.lang) = ("every other day".into(), "en".into());
    });
    change(&mut w, "b", &|t| t.duration = Some(Duration::minutes(90)));
    change(&mut w, "g", &|t| t.duration = Some(Duration { amount: 3, days: true }));
    let mut done = Task::clone(&w.tasks["k"]);
    (done.id, done.checked, done.completed) = ("z".into(), true, "2030-10-22T10:00:00Z".parse().ok());
    w.done.insert("z".into(), Arc::new(done));
    let week = |place: &Place, show_completed: bool| {
        let all = dates::dated(&w, place, &Look { show_completed, ..Look::default() }, date(2030, 10, 21), date(2030, 10, 28), &now());
        let on: Vec<String> = all
            .on
            .iter()
            .map(|i| {
                let why = match i.why {
                    Why::Due => "",
                    Why::Deadline => " deadline",
                    Why::Later => " again",
                    Why::Done => " done",
                };
                let time = i.time.map(|t| format!(" {}:{:02}", t.hour(), t.minute())).unwrap_or_default();
                let long = i.minutes.map(|m| format!(" {m} min")).unwrap_or_default();
                format!("{}{}{time}{long}{}{why}", i.day.day(), i.task.id, if i.days > 1 { format!(" {} days", i.days) } else { String::new() })
            })
            .collect();
        let ids = |l: &[Arc<Task>]| l.iter().map(|t| t.id.to_string()).collect::<String>();
        format!("{} | {} | {}", on.join(", "), ids(&all.late), ids(&all.bare))
    };
    // (Late since the 20th: every other day is the 24th and the 26th.)
    assert_eq!(week(&Place::Inbox, false), "21l deadline, 24d again, 26d again | d | c");
    assert_eq!(week(&Place::Project("work".into()), false), "22k 23:00, 23a, 23b 11:00 90 min | k | ");
    assert_eq!(week(&Place::Project("work".into()), true), "22k 23:00, 22z 23:00 done, 23a, 23b 11:00 90 min | k | ");
    assert_eq!(week(&Place::Project("school".into()), false), "26g 3 days |  | ");
    assert_eq!(week(&Place::Label("email".into()), false), "23a |  | ");
    // (Two parts are one calendar, and a task in both is there once.)
    w.filters.insert("q".into(), Arc::new(Filter::read(&json!({ "id": "q", "name": "Two", "query": "today, #Work" })).unwrap()));
    let all = dates::dated(&w, &Place::Filter("q".into()), &Look::default(), date(2030, 10, 21), date(2030, 10, 28), &now());
    assert_eq!(all.on.iter().map(|i| &*i.task.id).collect::<String>(), "kab");
}

/// Completed tasks are there under the rule for the others: not a
/// colleague's in Today and Upcoming, and none of an archived project. A
/// list and a calendar have the same.
#[test]
fn completed_tasks_are_ones_own() {
    let mut w = account();
    w.projects.insert("old".into(), Arc::new(Project::read(&json!({ "id": "old", "name": "Old", "is_archived": true })).unwrap()));
    w.filters.insert("q".into(), Arc::new(Filter::read(&json!({ "id": "q", "name": "Email", "query": "@email" })).unwrap()));
    w.tasks.clear();
    for (id, project, who) in [("mine", "site", json!("1")), ("nobody's", "site", json!(null)), ("a colleague's", "site", json!("2")), ("archived", "old", json!(null))] {
        let v = json!({ "id": id, "project_id": project, "content": id, "priority": 1, "labels": ["email"], "responsible_uid": who, "checked": true, "completed_at": "2030-10-23T07:00:00Z" });
        w.done.insert(id.into(), Arc::new(Task::read(&v).unwrap()));
    }
    let own = "mine, nobody's";
    let shared = "a colleague's, mine, nobody's";
    let look = Look { show_completed: true, ..Look::default() };
    for (place, there) in [(Place::Today, own), (Place::Upcoming, own), (Place::Mine, "mine"), (Place::Label("email".into()), shared), (Place::Filter("q".into()), shared)] {
        let said = |mut found: Vec<String>| {
            found.sort();
            found.join(", ")
        };
        let list = said(places::lay(&w, &place, &look, &now()).iter().flat_map(|g| &g.rows).map(|r| r.task.id.to_string()).collect());
        let calendar = said(dates::dated(&w, &place, &look, date(2030, 10, 21), date(2030, 10, 28), &now()).on.iter().map(|i| i.task.id.to_string()).collect());
        assert_eq!((list.as_str(), calendar.as_str()), (there, there), "{place:?}");
    }
    w.views.insert(Place::Today.view_key(&w).unwrap().as_str().into(), Arc::new(ViewOption { grouped_by: Some("priority".into()), ..ViewOption::default() }));
    let piled: usize = places::lay(&w, &Place::Today, &look, &now()).iter().map(|g| g.rows.len()).sum();
    assert_eq!(piled, 2, "grouped");
}

/// What a query finds: a list of letters for each of its lists.
fn finds(w: &World, query: &str) -> String {
    let (now, c) = (now(), context("en"));
    let against = Against::new(w, &now);
    filter::read(query, &c)
        .into_iter()
        .map(|p| {
            let n = p.what.unwrap_or_else(|e| panic!("{query}: {e:?}"));
            let mut found: Vec<&str> = w.tasks.values().filter(|t| against.holds(&n, t)).map(|t| &*t.id).collect();
            found.sort();
            found.concat()
        })
        .collect::<Vec<_>>()
        .join(",")
}

#[test]
fn what_the_help_centre_says_each_finds() {
    let w = account();
    let rows = [
        ("search: Meeting", "a"),
        ("search: Meeting & today", "a"),
        ("search: Meeting | search: line", "ak"),
        ("search: send email", "bc"),
        ("search: http", "e"),
        ("subtask", "f"),
        ("!subtask & ##School", "eg"),
        ("date: Oct 26", "g"),
        ("date before: Oct 23", "dk"),
        ("date after: 1/11", "l"),
        // (One without a time is neither before nor after a time on its day.)
        ("date before: +4 hours", "bdk"),
        ("date before: +30 minutes", "dk"),
        ("date before: next week", "abdgk"),
        ("date before: sat", "abdk"),
        ("(date: next week | date after: next week) & date before: 1 week after next week", "fij"),
        ("date before: first day", "abdfgik"),
        ("date: yesterday, today", "k,ab"),
        ("no date", "ceh"),
        ("!no date & !no time", "bk"),
        ("date: today & date before: today at 2pm", "b"),
        ("overdue", "dk"),
        ("over due", "dk"),
        ("od", "dk"),
        ("overdue & !no time, date: today & !no time", "k,b"),
        ("#Inbox & no date, All & !#Inbox & !no date", "c,abfgijk"),
        ("10/26/2030", "g"),
        ("Oct 23rd 11am", "b"),
        ("3 days", "abe"),
        ("-3 days", "dk"),
        ("Monday", "f"),
        ("no deadline", "abcdfghijk"),
        ("!no deadline", "el"),
        ("deadline: today", ""),
        ("deadline after: yesterday & deadline before: in 7 days", "e"),
        ("deadline before: today", "l"),
        ("Oct 25", "e"),
        ("due before: sat", "abdek"),
        ("5 days", "abeg"),
        ("next 5 days", "abeg"),
        ("recurring", "d"),
        ("no time & !recurring", "aefgijl"),
        ("no due date", "ch"),
        ("p1", "a"),
        ("p2", "b"),
        ("p3", "d"),
        ("p4 & #Inbox", "cl"),
        ("No priority & #Inbox", "cl"),
        ("@email", "a"),
        ("@home stuff", "c"),
        ("@h*", "c"),
        ("no labels & #Inbox", "dl"),
        ("#Work", "abk"),
        ("#School", "fg"),
        ("##School", "efg"),
        ("##School & !#Science", "fg"),
        ("/Meetings", "b"),
        ("#Work & /Meetings", "b"),
        ("!/* & !#Inbox", "aefghijk"),
        (r"#Site \(new\)", "hij"),
        ("workspace: My projects", "abcdefgkl"),
        ("##Design team", "hij"),
        ("(workspace: Doist | workspace: Halist)", "hij"),
        ("created: Jan 3 2028", "l"),
        ("created before: -365 days", "l"),
        ("created after: -365 days", "abcdefghijk"),
        ("created: today", "abcdefghijk"),
        ("assigned to: others", "hj"),
        ("assigned to: me", "i"),
        ("assigned to: mona@example.org", "hj"),
        ("assigned by: Steve Gray", "ij"),
        ("assigned by: me", "h"),
        ("assigned", "hij"),
        ("shared & !assigned", ""),
        ("added by: mona example", "j"),
        ("uncompletable", "k"),
        ("(today | overdue) & #Work", "abk"),
        ("today | overdue & #Inbox", "abd"),
    ];
    let wrong: Vec<String> = rows.iter().filter_map(|(q, want)| Some(finds(&w, q)).filter(|f| f != want).map(|f| format!("{q}: {f}, and not {want}"))).collect();
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

/// A query that makes no sense says where it stops doing so.
#[test]
fn what_is_wrong_with_a_query() {
    let c = context("en");
    let here = |s: &str| Some(Fault::Here(s.into()));
    for (q, want) in [
        ("", Some(Fault::Empty)),
        (" , ", Some(Fault::Empty)),
        ("p1 &", Some(Fault::Ends)),
        ("(p1 | p2", Some(Fault::Open)),
        ("p1)", Some(Fault::Open)),
        ("p1 | & p2", here("& p2")),
        ("p1 p2", here("p2")),
        ("today, blursday", Some(Fault::Unread("blursday".into()))),
        ("due before: blursday", Some(Fault::Unread("blursday".into()))),
        ("p1, p2", None),
    ] {
        assert_eq!(filter::fault(q, &c), want, "{q}");
    }
    assert_eq!(filter::fault(&"p1 | ".repeat(300), &c), Some(Fault::TooLong));
    // A name with the characters that mean something else.
    for name in ["Site (new)", "R&D, abroad", "50% | more!", r"back\slash", "star*"] {
        let q = format!("#{}", filter::quote(name));
        let mut w = account();
        Arc::make_mut(w.projects.get_mut("work").unwrap()).name = name.into();
        assert_eq!(finds(&w, &q), if name.starts_with("Site") { "abhijk" } else { "abk" }, "{q}");
    }
}

/// A filter's place: one list for each part, each in its own order, and
/// one that can't be read says so without hiding the others.
#[test]
fn a_filters_place() {
    let mut w = account();
    let mut put = |query: &str| {
        w.filters.insert("q".into(), Arc::new(Filter { id: "q".into(), name: "Q".into(), query: query.into(), ..Filter::default() }));
        let groups = places::lay(&w, &Place::Filter("q".into()), &Look::default(), &now());
        groups.into_iter().map(|g| (g.heading, g.rows.iter().map(|r| &*r.task.id).collect::<String>())).collect::<Vec<_>>()
    };
    // (By date when it is about dates, else by priority.)
    assert_eq!(put("overdue | 5 days"), [(Heading::Plain, "dkbaeg".into())]);
    assert_eq!(put("##Work | #Inbox"), [(Heading::Plain, "abdklc".into())]);
    assert_eq!(
        put("#Work, blursday, @email"),
        [(Heading::Query("#Work".into()), "abk".into()), (Heading::Unread("blursday".into(), Fault::Unread("blursday".into())), String::new()), (Heading::Query("@email".into()), "a".into())]
    );
    let f = w.filters.values().cloned().collect::<Vec<_>>();
    assert_eq!(places::found(&w, f.iter(), &now())["q"], 3, "one that is in two lists counts once");
}

/// Outside its project a task has its subtasks under it only when they are
/// asked for. They aren't counted there, and what is found for itself stays.
#[test]
fn subtasks_outside_their_project() {
    let mut w = account();
    let mut deeper = Task::clone(&w.tasks["f"]);
    (deeper.id, deeper.parent) = ("m".into(), Some("f".into()));
    w.tasks.insert("m".into(), Arc::new(deeper));
    let mut done = Task::clone(&w.tasks["f"]);
    (done.id, done.checked) = ("n".into(), true);
    w.done.insert("n".into(), Arc::new(done));
    w.filters.insert("q".into(), Arc::new(Filter { id: "q".into(), name: "Q".into(), query: "7 days".into(), ..Filter::default() }));
    let rows = |open: &[&str]| {
        let look = Look { open: open.iter().map(|id| (*id).into()).collect(), ..Look::default() };
        let all = places::lay(&w, &Place::Filter("q".into()), &look, &now());
        let said: Vec<String> = all.iter().flat_map(|g| &g.rows).map(|r| format!("{}{}{}", r.depth, r.task.id, if !r.folds { "" } else if r.folded { "+" } else { "-" })).collect();
        (said.join(" "), all.iter().map(|g| g.own().count()).sum::<usize>())
    };
    let (shut, n) = rows(&[]);
    assert_eq!(shut, "0b 0a 0e 0g+ 0f+ 0m");
    assert_eq!(rows(&["g"]), ("0b 0a 0e 0g- 1f+ 0f+ 0m".into(), n));
    assert_eq!(rows(&["g", "f"]), ("0b 0a 0e 0g- 1f- 2m 0f- 1m 0m".into(), n));
}

/// Display's menus and Todoist's queries say the same, both ways.
#[test]
fn what_display_shows_only() {
    let only = Only {
        date: Some(Days::Week),
        deadline: Some(Days::Without),
        added: Some(Age::Older),
        priorities: vec![1, 2],
        labels: vec!["email".into(), "home (old)".into()],
        who: Some(Whose::MeOrNobody),
        other: vec!["search: tap".into()],
    };
    let (query, deadline) = only.queries();
    assert_eq!(deadline.as_deref(), Some("no deadline"));
    let read = Only::read(query.as_deref().unwrap(), deadline.as_deref().unwrap());
    assert_eq!(read, only, "{query:?}");
    assert_eq!(read.count(), 7);
    // As Todoist's own apps write them.
    for (query, want) in [
        ("!assigned", Only { who: Some(Whose::Nobody), ..Only::default() }),
        ("p1", Only { priorities: vec![1], ..Only::default() }),
        ("(p2 | p1) & @email", Only { priorities: vec![1, 2], labels: vec!["email".into()], ..Only::default() }),
        ("overdue", Only { date: Some(Days::Overdue), ..Only::default() }),
        ("assigned to: Mona Example", Only { who: Some(Whose::Person("mona example".into())), ..Only::default() }),
        ("created: today & p1", Only { added: Some(Age::Today), priorities: vec![1], ..Only::default() }),
        ("added after: -7 days", Only { added: Some(Age::Week), ..Only::default() }),
        ("created before: -365 days", Only { other: vec!["created before: -365 days".into()], ..Only::default() }),
        ("#Work", Only { other: vec!["#Work".into()], ..Only::default() }),
        ("", Only::default()),
    ] {
        assert_eq!(Only::read(query, ""), want, "{query}");
    }
    // In a place: subtasks stand by themselves, and grouping puts tasks
    // together by what they have in common.
    let mut w = account();
    let mut see = |place: Place, v: ViewOption| {
        w.views.insert(place.view_key(&w).unwrap().as_str().into(), Arc::new(v));
        places::lay(&w, &place, &Look::default(), &now()).into_iter().map(|g| (g.heading, g.rows.iter().map(|r| format!("{}{}", r.task.id, r.depth)).collect::<String>())).collect::<Vec<_>>()
    };
    let school = Place::Project("school".into());
    assert_eq!(see(school.clone(), ViewOption::default()), [(Heading::Plain, "g0f1".into())]);
    assert_eq!(see(school.clone(), ViewOption { filtered_by: Some("date: Oct 28".into()), ..ViewOption::default() }), [(Heading::Plain, "f0".into())]);
    let by = |by: look::By| ViewOption { grouped_by: Some(by.word().into()), ..ViewOption::default() };
    assert_eq!(see(school.clone(), by(look::By::Date)), [(Heading::Day(date(2030, 10, 26)), "g0".into()), (Heading::Day(date(2030, 10, 28)), "f0".into())]);
    assert_eq!(see(Place::Project("inbox".into()), by(look::By::Priority)), [(Heading::Priority(3), "d0".into()), (Heading::Priority(4), "l0c0".into())]);
    assert_eq!(see(Place::Project("inbox".into()), by(look::By::Label)), [(Heading::Label(Some("home stuff".into())), "c0".into()), (Heading::Label(None), "d0l0".into())]);
    assert_eq!(see(Place::Project("site".into()), by(look::By::Assignee)), [(Heading::Who(Some("1".into())), "i0".into()), (Heading::Who(Some("2".into())), "j0h0".into())]);
    assert_eq!(see(Place::Today, by(look::By::Project)), [(Heading::In("inbox".into()), "d0".into()), (Heading::In("work".into()), "k0b0a0".into())]);
    // Todoist's descending begins with P1, and its ascending with P4.
    let sorted = |descending| ViewOption { sorted_by: Some("priority".into()), descending, ..ViewOption::default() };
    assert_eq!(see(Place::Project("inbox".into()), sorted(true)), [(Heading::Plain, "d0l0c0".into())]);
    assert_eq!(see(Place::Project("inbox".into()), sorted(false)), [(Heading::Plain, "l0c0d0".into())]);
    // A project can't be grouped by project, whatever a view says.
    assert_eq!(see(school, by(look::By::Project)), [(Heading::Plain, "g0f1".into())]);
}

/// Everybody's view of a shared project holds until a person has their
/// own, and a layout the plan lacks is a list.
#[test]
fn a_view_for_everybody() {
    let mut w = account();
    let place = Place::Project("site".into());
    w.views.insert(ViewOption::name("", Some("site")).as_str().into(), Arc::new(ViewOption { sorted_by: Some("created_at".into()), show_completed: true, ..ViewOption::default() }));
    assert_eq!((places::Sort::of(&place, &w).by, place.view(&w).show_completed), (places::By::Added, true));
    w.views.insert(place.view_key(&w).unwrap().as_str().into(), Arc::new(ViewOption { sorted_by: Some("priority".into()), ..ViewOption::default() }));
    assert_eq!((places::Sort::of(&place, &w).by, place.view(&w).show_completed), (places::By::Priority, false));
    w.views.insert("today".into(), Arc::new(ViewOption { mode: Some("calendar".into()), ..ViewOption::default() }));
    w.limits.calendar = false;
    assert_eq!(Place::Today.layout(&w), Layout::List);
    w.limits.calendar = true;
    assert_eq!(Place::Today.layout(&w), Layout::Calendar);
}
