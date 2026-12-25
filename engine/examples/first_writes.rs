//! The first changes in a real account, in one project that was made for
//! it: does Todoist answer as the stand-in does?
//!
//!     tools/first-writes PROJECT-ID "ITS NAME"
//!
//! The token comes from the login keyring where Tickbox keeps it, or from
//! standard input with --ask, and stays in this process. The guard lets
//! out changes to that one project alone. It stops when the project has
//! another name. Everything it makes has "tickbox-check" in its name and
//! is deleted at the end, whatever went wrong. No reminder rings: they are
//! years away, and Todoist is told to add none by itself.
//!
//! --only=dates,views does those parts alone (protocol, dates, views,
//! engine). --dates=FILE reads other dates, a line each: "en", a tab and
//! the words.
//!
//! What it prints is about its own tasks only.

use std::{cell::RefCell, collections::BTreeSet, sync::Arc};

use jiff::civil::date;
use serde_json::{Value, json};
use tickbox_core::{
    Book, Command, Id, Store, account,
    edit::{self, History, New, Step, To},
    key,
    model::{At, Due, Remind, Task, World, text, yes},
    net::{Api, Fault, Guard, Token},
    sync,
    when::{self, Context, What},
};

type Any = Box<dyn std::error::Error>;

/// It stops by itself, so that it always gets to tidying up.
const LONG: std::time::Duration = std::time::Duration::from_secs(150);

fn late() -> bool {
    static BEGUN: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    BEGUN.get_or_init(std::time::Instant::now).elapsed() > LONG
}

const MARK: &str = "tickbox-check";
const KINDS: &[&str] = &["items", "sections", "notes", "reminders", "view_options"];

fn main() {
    let args: Vec<String> = std::env::args().skip(1).filter(|a| !a.starts_with("--")).collect();
    let [project, name] = &args[..] else {
        eprintln!("usage: first_writes [--ask] PROJECT-ID NAME");
        std::process::exit(2);
    };
    if let Err(why) = account::secrets() {
        eprintln!("{why}");
        std::process::exit(2);
    }
    let token = if std::env::args().any(|a| a == "--ask") {
        let mut typed = String::new();
        std::io::stdin().read_line(&mut typed).expect("the token on standard input");
        Token::new(&typed)
    } else {
        account::current().and_then(|a| a.token().ok())
    };
    let Some(token) = token else {
        eprintln!("There is no token.");
        std::process::exit(2);
    };
    let api = Api::new(&account::server(), token, Guard::OneProject(project.as_str().into()));
    if let Err(e) = all(&api, project, name) {
        println!("\nIt stopped here: {e}");
        std::process::exit(1);
    }
}

fn all(api: &Api, project: &str, name: &str) -> Result<(), Any> {
    let p = api.get(&format!("projects/{project}")).map_err(|e| e.to_string())?;
    if !text(&p, "name").eq_ignore_ascii_case(name) {
        return Err(format!("the project {project} isn't called {name:?}").into());
    }
    late();
    let raw = Raw::new(api, project)?;
    println!("In {name:?}, with {} tasks and {} sections of its own.", raw.tasks.len(), raw.sections.len());
    let done = parts(&raw);
    // (Whatever happened, what was made goes away.)
    let tidy = raw.tidy();
    done?;
    tidy
}

fn option(name: &str) -> Option<String> {
    std::env::args().find_map(|a| a.strip_prefix(name).map(str::to_owned))
}

fn parts(raw: &Raw) -> Result<(), Any> {
    let only = option("--only=");
    for (name, part) in [("protocol", protocol as fn(&Raw) -> Result<(), Any>), ("dates", dates), ("views", views), ("engine", engine)] {
        if only.as_ref().is_none_or(|o| o.split(',').any(|o| o == name)) {
            part(raw)?;
        }
    }
    Ok(())
}

fn says(what: &str, as_thought: bool, more: &str) {
    println!("{} {what}{}{more}", if as_thought { "  as thought:" } else { "  DIFFERENT: " }, if more.is_empty() { "" } else { ": " });
}

/// Requests made by hand, to see the answers as they come.
struct Raw<'a> {
    api: &'a Api,
    project: String,
    token: RefCell<String>,
    known: RefCell<BTreeSet<String>>,
    tasks: BTreeSet<String>,
    sections: BTreeSet<String>,
    view: Option<Value>,
}

fn list<'a>(answer: &'a Value, kind: &str) -> impl Iterator<Item = &'a Value> {
    answer.get(kind).and_then(Value::as_array).into_iter().flatten()
}

fn find<'a>(answer: &'a Value, kind: &str, id: &str) -> Option<&'a Value> {
    list(answer, kind).find(|v| text(v, "id") == id)
}

fn status(answer: &Value, command: &Value) -> String {
    match &answer["sync_status"][text(command, "uuid")] {
        Value::String(s) => s.clone(),
        Value::Null => "nothing said".into(),
        v => format!("{} {} ({})", v["http_code"], text(v, "error"), text(v, "error_tag")),
    }
}

fn make(kind: &str, temp: &str, args: Value) -> Value {
    json!({ "type": kind, "uuid": new(), "temp_id": temp, "args": args })
}

fn change(kind: &str, args: Value) -> Value {
    json!({ "type": kind, "uuid": new(), "args": args })
}

fn new() -> String {
    tickbox_core::command::new_id()
}

impl<'a> Raw<'a> {
    fn new(api: &'a Api, project: &str) -> Result<Raw<'a>, Any> {
        let all = api.sync("*", KINDS, &[], &|_, _| false).map_err(|e| e.to_string())?;
        // (What an earlier run left behind isn't the project's own.)
        let left = |v: &Value| text(v, "content").contains(MARK) || text(v, "name").contains(MARK);
        let here = |kind: &str| list(&all, kind).filter(|v| text(v, "project_id") == project && !left(v)).map(|v| text(v, "id").to_owned()).collect();
        Ok(Raw {
            api,
            project: project.into(),
            token: RefCell::new(text(&all, "sync_token").into()),
            known: RefCell::default(),
            tasks: here("items"),
            sections: here("sections"),
            view: list(&all, "view_options").find(|v| text(v, "object_id") == project && !yes(v, "is_deleted")).cloned(),
        })
    }

    /// Sends these. Every ID in them has to be the project's, or of
    /// something made here.
    fn send(&self, commands: &[Value]) -> Result<Value, Fault> {
        self.known.borrow_mut().extend(commands.iter().map(|c| text(c, "temp_id").to_owned()).filter(|t| !t.is_empty()));
        let known = self.known.borrow().clone();
        let within = |c: &Value, project: &str| {
            let ids: Vec<&str> = ["id", "item_id", "parent_id", "section_id", "project_id", "object_id"].iter().map(|k| text(&c["args"], k)).filter(|i| !i.is_empty()).collect();
            let ordered = list(&c["args"], "items").all(|v| known.contains(text(v, "id")));
            ordered && ids.iter().all(|i| *i == project || known.contains(*i)) && (!ids.is_empty() || c["args"].get("items").is_some())
        };
        let answer = self.api.sync(&self.token.borrow(), KINDS, commands, &within)?;
        *self.token.borrow_mut() = text(&answer, "sync_token").into();
        self.known.borrow_mut().extend(answer["temp_id_mapping"].as_object().into_iter().flatten().filter_map(|(_, v)| v.as_str()).map(str::to_owned));
        Ok(answer)
    }

    fn go(&self, commands: &[Value]) -> Result<Value, Any> {
        if late() {
            return Err("it took too long".into());
        }
        self.send(commands).map_err(|e| e.to_string().into())
    }

    fn add(&self, temp: &str, name: &str, more: Value) -> Value {
        let mut a = json!({ "content": format!("{MARK} {name}"), "project_id": self.project, "auto_reminder": false });
        for (k, v) in more.as_object().into_iter().flatten() {
            a[k] = v.clone();
        }
        make("item_add", temp, a)
    }

    /// Deletes what was made here, and nothing else: it has our mark, and
    /// it wasn't there before.
    fn tidy(&self) -> Result<(), Any> {
        let all = self.api.sync("*", KINDS, &[], &|_, _| false).map_err(|e| e.to_string())?;
        let ours = |kind: &str, name: &str, before: &BTreeSet<String>| -> Vec<String> {
            list(&all, kind)
                .filter(|v| text(v, "project_id") == self.project && text(v, name).contains(MARK) && !before.contains(text(v, "id")) && !yes(v, "is_deleted"))
                .map(|v| text(v, "id").to_owned())
                .collect()
        };
        let (mut tasks, sections) = (ours("items", "content", &self.tasks), ours("sections", "name", &self.sections));
        // (Those that were completed aren't in a full answer.)
        let now = jiff::Timestamp::now();
        let (since, until) = (now - jiff::SignedDuration::from_hours(24), now + jiff::SignedDuration::from_mins(1));
        let (done, _) = sync::completed(self.api, sync::Of::Project(&self.project), since, until, None).map_err(|e| e.to_string())?;
        tasks.extend(done.iter().filter(|t| text(t, "content").contains(MARK)).map(|t| text(t, "id").to_owned()));
        self.known.borrow_mut().extend(tasks.iter().chain(&sections).cloned());
        let gone: Vec<Value> = tasks.iter().map(|id| change("item_delete", json!({ "id": id }))).chain(sections.iter().map(|id| change("section_delete", json!({ "id": id })))).collect();
        for some in gone.chunks(100) {
            self.send(some).map_err(|e| e.to_string())?;
        }
        let now = Raw::new(self.api, &self.project)?;
        println!(
            "\nTidied up: {} things deleted. The project has {} tasks and {} sections, as before: {}",
            gone.len(),
            now.tasks.len(),
            now.sections.len(),
            now.tasks == self.tasks && now.sections == self.sections
        );
        Ok(())
    }
}

fn protocol(raw: &Raw) -> Result<(), Any> {
    println!("\nThe same change sent twice");
    let once = raw.add(&new(), "once", json!({}));
    let (a, b) = (raw.go(std::slice::from_ref(&once))?, raw.go(std::slice::from_ref(&once))?);
    let id = |a: &Value, c: &Value| text(&a["temp_id_mapping"], text(c, "temp_id")).to_owned();
    says("both are accepted", status(&a, &once) == "ok" && status(&b, &once) == "ok", &format!("{}, {}", status(&a, &once), status(&b, &once)));
    says("the second names the same task", !id(&a, &once).is_empty() && id(&a, &once) == id(&b, &once), "");
    let there = raw.api.sync("*", &["items"], &[], &|_, _| false).map_err(|e| e.to_string())?;
    let n = list(&there, "items").filter(|t| text(t, "content") == format!("{MARK} once")).count();
    says("there is one task", n == 1, &format!("{n}"));
    says("an answer holds what its commands changed", find(&a, "items", &id(&a, &once)).is_some(), "");
    let again = json!({ "type": once["type"], "uuid": new(), "temp_id": once["temp_id"], "args": once["args"] });
    let c = raw.go(std::slice::from_ref(&again))?;
    println!("  the same temp_id under another uuid: {}, {} task", status(&c, &again), if id(&c, &again) == id(&a, &once) { "the same" } else { "a second" });

    println!("\nPlaces");
    let keys = key::spread(3);
    let three: Vec<Value> = [("one", 2), ("two", 0), ("three", 1)].iter().map(|(n, k)| raw.add(&new(), n, json!({ "order_key": keys[*k] }))).collect();
    let a = raw.go(&three)?;
    let ids: Vec<String> = three.iter().map(|c| id(&a, c)).collect();
    let kept = |a: &Value| -> Vec<String> { ids.iter().map(|i| find(a, "items", i).map_or("not in it".into(), |t| format!("{} / {}", text(t, "order_key"), t["child_order"]))).collect() };
    says("a key that was sent is kept", ids.iter().zip([2, 0, 1]).all(|(i, k)| find(&a, "items", i).is_some_and(|t| text(t, "order_key") == keys[k])), &kept(&a).join(", "));
    let last = raw.add(&new(), "no key", json!({}));
    let b = raw.go(std::slice::from_ref(&last))?;
    let own = find(&b, "items", &id(&b, &last)).map(|t| text(t, "order_key").to_owned()).unwrap_or_default();
    says("a task without a key gets one after the others", own > keys[2], &own);
    let order: Vec<Value> = ids.iter().enumerate().map(|(n, i)| json!({ "id": i, "child_order": n + 1 })).collect();
    let r = change("item_reorder", json!({ "items": order }));
    let c = raw.go(std::slice::from_ref(&r))?;
    let k: Vec<&str> = ids.iter().filter_map(|i| find(&c, "items", i)).map(|t| text(t, "order_key")).collect();
    says("item_reorder writes keys in the new order", k.len() == 3 && k.is_sorted(), &format!("{}; {}", status(&c, &r), kept(&c).join(", ")));

    println!("\nA refusal among others");
    let (bad, good) = (new(), new());
    let some = [
        raw.add(&bad, "never", json!({ "section_id": "not-a-section" })),
        raw.add(&new(), "under the refused one", json!({ "parent_id": bad })),
        raw.add(&good, "after a refusal", json!({})),
        change("item_update", json!({ "id": good, "content": format!("{MARK} after a refusal, renamed") })),
    ];
    raw.known.borrow_mut().insert("not-a-section".into());
    match raw.send(&some) {
        Ok(a) => {
            let said: Vec<String> = some.iter().map(|c| status(&a, c)).collect();
            says("the refused one and what needs it", said[0] != "ok" && said[1] != "ok", &said[..2].join("; "));
            says("those after it are carried out", said[2] == "ok" && said[3] == "ok", &said[2..].join("; "));
        }
        Err(e) => says("the request is answered", false, &e.to_string()),
    }

    println!("\nDeleting");
    let (task, sub, section, inside, note, ring) = (new(), new(), new(), new(), new(), new());
    let a = raw.go(&[
        raw.add(&task, "with things", json!({})),
        raw.add(&sub, "sub", json!({ "parent_id": task })),
        make("note_add", &note, json!({ "item_id": task, "content": format!("{MARK} comment") })),
        make("reminder_add", &ring, json!({ "item_id": task, "type": "absolute", "due": { "date": "2035-05-01T09:00:00" } })),
        make("section_add", &section, json!({ "name": format!("{MARK} section"), "project_id": raw.project })),
        raw.add(&inside, "in the section", json!({ "section_id": section })),
    ])?;
    let real = |t: &str| text(&a["temp_id_mapping"], t).to_owned();
    println!("  made: {}", a["sync_status"].as_object().into_iter().flatten().map(|(_, v)| v.as_str().map_or_else(|| text(v, "error").to_owned(), str::to_owned)).collect::<Vec<_>>().join(", "));
    let b = raw.go(&[change("item_delete", json!({ "id": real(&task) })), change("section_delete", json!({ "id": real(&section) }))])?;
    let mut later = b.clone();
    for (what, kind, id) in [
        ("the task", "items", &task),
        ("its subtask", "items", &sub),
        ("its comment", "notes", &note),
        ("its reminder", "reminders", &ring),
        ("the section", "sections", &section),
        ("the task in it", "items", &inside),
    ] {
        let id = real(id);
        if find(&later, kind, &id).is_none() {
            // (It may come a moment later.)
            let more = raw.go(&[])?;
            if find(&more, kind, &id).is_some() {
                later = more;
            }
        }
        let gone = find(&later, kind, &id);
        says(&format!("{what} is said to be deleted"), gone.is_some_and(|v| yes(v, "is_deleted")), if gone.is_none() { "no word of it" } else { "" });
    }
    for (what, id) in [("the deleted task", &task), ("its subtask", &sub)] {
        match raw.api.get(&format!("tasks/{}", real(id))) {
            Ok(t) => println!("  asked for {what}: an answer, is_deleted {}", t["is_deleted"]),
            Err(e) => println!("  asked for {what}: {e}"),
        }
    }
    Ok(())
}

/// What people type as a date, read here and by Todoist.
const DATES: &[(&str, &[&str])] = &[
    (
        "en",
        &[
            "today",
            "tom",
            "next week",
            "next month",
            "next tuesday",
            "jan 27",
            "27/1",
            "27th",
            "19th",
            "mid January",
            "end of month",
            "tomorrow at 16:00",
            "Fri 7pm",
            "in 5 days",
            "in 3 weeks",
            "this weekend",
            "next weekend",
            "next year",
            "monday",
            "friday",
            "in the evening",
            "tomorrow morning",
            "every day",
            "every weekday",
            "every other day",
            "every fri at noon",
            "every mon, fri",
            "every 2, 15, 27",
            "every 2 weeks on monday",
            "every 2 weeks monday",
            "every 3rd Tuesday",
            "every last Friday",
            "every last day",
            "every quarter",
            "every! 3 days",
            "after 10 days",
            "every 28th",
            "every new year's eve",
            "every 3 workday",
            "every 14 jan, 14 apr",
            "every morning",
            "every monday at 3am",
        ],
    ),
    (
        "nl",
        &[
            "morgen",
            "overmorgen",
            "volgende week",
            "volgende maand",
            "volgende dinsdag",
            "27 januari",
            "eind van de maand",
            "half januari",
            "morgen om 9 uur",
            "vr 19 uur",
            "over 5 dagen",
            "over een week",
            "dit weekend",
            "volgend weekend",
            "volgend jaar",
            "morgenavond",
            "elke dag",
            "iedere werkdag om 9:00",
            "elke 2 weken maandag",
            "elke 2 weken op maandag",
            "om de week",
            "om de 3 dagen",
            "elke maandag en vrijdag",
            "elke eerste maandag",
            "elke laatste vrijdag",
            "elke 28e",
            "maandelijks",
            "elke! 3 weken",
        ],
    ),
    (
        "de",
        &[
            "morgen",
            "übermorgen",
            "nächste Woche",
            "nächsten Monat",
            "nächsten Dienstag",
            "27. Januar",
            "Ende des Monats",
            "morgen um 9 Uhr",
            "in 5 Tagen",
            "in einer Woche",
            "nächstes Jahr",
            "jeden Tag",
            "alle 2 Wochen",
            "alle 2 Wochen Montag",
            "jeden zweiten Tag",
            "jeden Montag und Freitag",
            "jeden ersten Montag",
            "jeden 28.",
            "täglich um 9 Uhr",
        ],
    ),
    (
        "es",
        &[
            "mañana",
            "pasado mañana",
            "la próxima semana",
            "próximo mes",
            "próximo martes",
            "27 de enero",
            "fin de mes",
            "mañana a las 9",
            "en 5 días",
            "dentro de una semana",
            "próximo año",
            "cada día",
            "cada 2 semanas",
            "cada 2 semanas lunes",
            "cada dos días",
            "todos los lunes y viernes",
            "cada primer lunes",
            "cada 28",
            "todos los días a las 9",
        ],
    ),
];

fn dates(raw: &Raw) -> Result<(), Any> {
    println!("\nDates, read here and by Todoist");
    let user = raw.api.sync("*", &["user"], &[], &|_, _| false).map_err(|e| e.to_string())?;
    let user = tickbox_core::model::User::read(&user["user"]).unwrap_or_default();
    let now = jiff::Zoned::now();
    let mut all: Vec<(String, Vec<String>)> = DATES.iter().map(|(l, rows)| ((*l).to_owned(), rows.iter().map(|r| (*r).to_owned()).collect())).collect();
    if let Some(file) = option("--dates=") {
        all.clear();
        for (lang, words) in std::fs::read_to_string(file)?.lines().filter_map(|l| l.split_once('\t')) {
            // (A request holds 100 commands.)
            match all.last_mut().filter(|(l, rows)| l == lang && rows.len() < 90) {
                Some((_, rows)) => rows.push(words.into()),
                None => all.push((lang.into(), vec![words.into()])),
            }
        }
    }
    for (lang, rows) in &all {
        let mut context = Context::new(now.clone(), &user);
        context.lang = lang.clone();
        // (A repeat goes in the words Tickbox sends for it.)
        let words = |d: &str| match when::read(d, &context).map(|f| f.what) {
            Some(What::Repeat(words, ..)) => words,
            _ => d.to_owned(),
        };
        let sent: Vec<Value> = rows.iter().map(|d| raw.add(&new(), d, json!({ "due": { "string": words(d), "lang": lang } }))).collect();
        let a = raw.go(&sent)?;
        let mut same = 0;
        for (d, c) in rows.iter().zip(&sent) {
            let due = find(&a, "items", text(&a["temp_id_mapping"], text(c, "temp_id"))).map(|t| t["due"].clone()).unwrap_or_default();
            let theirs = match status(&a, c).as_str() {
                "ok" if due.is_null() => "no date".to_owned(),
                "ok" => format!("{}{}", text(&due, "date").trim_end_matches(".000000"), if yes(&due, "is_recurring") { " and on" } else { "" }),
                no => no.to_owned(),
            };
            let ours = match when::read(d, &context).map(|f| f.what) {
                Some(What::Once(at)) => at.date(),
                Some(What::Repeat(_, _, r)) => {
                    // Its first day is today at the earliest.
                    let first = r.next(when::plus(now.date(), -1)).map(|f| f.to_string());
                    let day = text(&due, "date").get(..10).unwrap_or("").to_owned();
                    let time = r.time.map(|t| format!("T{t}")).unwrap_or_default();
                    match first {
                        Some(f) if f == day || matches!(r.rule, when::Rule::Every(..)) => format!("{day}{time} and on"),
                        Some(f) => format!("{f}{time} and on"),
                        None => format!("{day}{time} and on"),
                    }
                }
                Some(What::Never) => "no date".into(),
                None => "not read".into(),
            };
            if ours == theirs { same += 1 } else { println!("  DIFFERENT:  {lang} {d:?}: here {ours}, Todoist {theirs}") }
        }
        println!("  {lang}: {same} of {} the same", rows.len());
        // (A project holds 300 tasks.)
        let gone: Vec<Value> = sent.iter().map(|c| text(&a["temp_id_mapping"], text(c, "temp_id"))).filter(|i| !i.is_empty()).map(|i| change("item_delete", json!({ "id": i }))).collect();
        raw.go(&gone)?;
    }
    Ok(())
}

fn views(raw: &Raw) -> Result<(), Any> {
    println!("\nHow the project is looked at");
    let set = |fields: Value| {
        let mut a = json!({ "view_type": "PROJECT", "object_id": raw.project });
        for (k, v) in fields.as_object().into_iter().flatten() {
            a[k] = v.clone();
        }
        change("view_options_set", a)
    };
    let of = |a: &Value| list(a, "view_options").find(|v| text(v, "object_id") == raw.project).cloned().unwrap_or_default();
    let step = |what: &str, c: Value| -> Result<Value, Any> {
        let a = raw.go(std::slice::from_ref(&c))?;
        println!("  {what}: {}, {}", status(&a, &c), of(&a));
        Ok(of(&a))
    };
    step("grouped, sorted, a board", set(json!({ "view_mode": "BOARD", "grouped_by": "PRIORITY", "sorted_by": "ALPHABETICALLY", "sort_order": "DESC", "show_completed_tasks": true })))?;
    let columns = json!({ "order": ["due", "labels", "deadline", "priority"], "properties": { "added_date": { "is_hidden": true }, "due": { "width": 180 } } });
    let v = step("a table with columns", set(json!({ "view_mode": "TABLE", "property_settings": columns })))?;
    says("a change leaves the rest as it was", text(&v, "grouped_by").eq_ignore_ascii_case("priority"), "");
    says("the columns are kept", v["property_settings"]["order"] == columns["order"], "");
    step("back to Todoist's own", change("view_options_delete", json!({ "view_type": "PROJECT", "object_id": raw.project })))?;
    let v = step("sorted, after that", set(json!({ "sorted_by": "DUE_DATE" })))?;
    says("it starts with the defaults", v["grouped_by"].as_str().unwrap_or("").is_empty() && !yes(&v, "show_completed_tasks"), "");
    match &raw.view {
        Some(was) => {
            let mut fields = was.clone();
            if let Some(m) = fields.as_object_mut() {
                m.retain(|k, _| {
                    matches!(k.as_str(), "view_mode" | "grouped_by" | "sorted_by" | "sort_order" | "show_completed_tasks" | "filtered_by" | "deadline" | "calendar_settings" | "property_settings")
                });
            }
            step("as it was before", set(fields))?;
        }
        None => drop(step("as it was before", change("view_options_delete", json!({ "view_type": "PROJECT", "object_id": raw.project })))?),
    }
    Ok(())
}

/// The engine as the windows use it, on a copy that goes away.
struct Desk<'a> {
    store: Store,
    api: &'a Api,
    history: RefCell<History>,
}

impl Desk<'_> {
    fn world(&self) -> Result<World, Any> {
        Ok(Book::open(&self.store).map_err(|e| e.to_string())?.shown)
    }

    fn task(&self, name: &str) -> Result<Arc<Task>, Any> {
        let (w, name) = (self.world()?, format!("{MARK} {name}"));
        let t = w.tasks.values().chain(w.done.values()).find(|t| t.title == name).cloned();
        t.ok_or_else(|| format!("{name:?} isn't here").into())
    }

    fn sync(&self, what: &str) -> Result<(), Any> {
        let r = sync::round(&self.store, self.api, sync::now(), &late).map_err(|e| e.to_string())?;
        let b = Book::open(&self.store).map_err(|e| e.to_string())?;
        for q in b.refused() {
            says(what, false, &format!("{} was refused: {}", q.command.kind, q.refusal.as_deref().unwrap_or("")));
            self.store.discard(q.seq).map_err(|e| e.to_string())?;
        }
        if r.refused == 0 && b.queue.iter().any(|q| q.unsent()) {
            says(what, false, "something still waits");
        }
        Ok(())
    }

    /// A step, sent. What showed here before it was sent has to be what
    /// Todoist then says.
    fn step(&self, what: &str, step: Step) -> Result<(), Any> {
        self.store.enqueue(&step.forward, sync::now()).map_err(|e| e.to_string())?;
        self.history.borrow_mut().push(step);
        self.compare(what)
    }

    fn compare(&self, what: &str) -> Result<(), Any> {
        let before = self.world()?;
        self.sync(what)?;
        let b = Book::open(&self.store).map_err(|e| e.to_string())?;
        let now = |id: &Id| b.now(id);
        let mut wrong = Vec::new();
        for (was, checked) in before.tasks.values().map(|t| (t, false)).chain(before.done.values().map(|t| (t, true))).filter(|(t, _)| t.title.contains(MARK)) {
            let id = now(&was.id);
            let Some(is) = b.base.tasks.get(&id).or_else(|| b.base.done.get(&id)) else {
                wrong.push(format!("{} is gone", was.title));
                continue;
            };
            let place = |t: &Task| format!("{:?} {:?} {}", t.section.as_ref().map(&now), t.parent.as_ref().map(&now), t.project);
            let day = |t: &Task| t.due.as_ref().and_then(|d| d.at.as_ref()).map(At::date);
            for (field, a, b) in [
                ("title", was.title.clone(), is.title.clone()),
                ("description", was.description.clone(), is.description.clone()),
                ("priority", was.priority.to_string(), is.priority.to_string()),
                ("deadline", format!("{:?}", was.deadline), format!("{:?}", is.deadline)),
                ("duration", format!("{:?}", was.duration), format!("{:?}", is.duration)),
                ("completed", checked.to_string(), is.checked.to_string()),
                ("place", place(was), place(is)),
                ("key", was.key.clone().unwrap_or_default(), is.key.clone().unwrap_or_default()),
            ] {
                if a != b && !(field == "key" && a.is_empty()) {
                    wrong.push(format!("{} {field}: here {a}, Todoist {b}", was.title));
                }
            }
            if day(was).is_some() && !was.closing && day(was) != day(is) {
                wrong.push(format!("{} date: here {:?}, Todoist {:?}", was.title, day(was), day(is)));
            }
        }
        for is in b.base.tasks.values().filter(|t| t.title.contains(MARK)) {
            if !before.tasks.keys().any(|i| now(i) == is.id) {
                wrong.push(format!("{} is open at Todoist and not here", is.title));
            }
        }
        // The order within each parent, as it showed and as it is.
        let order = |w: &World| {
            let mut all: Vec<(String, Vec<Id>)> = Vec::new();
            for t in w.tasks.values().filter(|t| t.title.contains(MARK)) {
                let at = format!("{:?}{:?}", t.section.as_ref().map(&now), t.parent.as_ref().map(&now));
                if !all.iter().any(|(a, _)| *a == at) {
                    all.push((at, w.siblings(t).iter().map(|t| now(&t.id)).collect()));
                }
            }
            all.sort();
            all
        };
        if order(&before) != order(&b.base) {
            wrong.push("the order".into());
        }
        says(what, wrong.is_empty(), &wrong.join("; "));
        Ok(())
    }

    fn undo(&self, what: &str) -> Result<(), Any> {
        let back = self.history.borrow_mut().undo().ok_or("nothing to undo")?;
        self.store.enqueue(&back.send, sync::now()).map_err(|e| e.to_string())?;
        self.compare(what)
    }
}

fn engine(raw: &Raw) -> Result<(), Any> {
    println!("\nThe engine, as the windows use it: what showed at once is what Todoist says after");
    let folder = Folder::new()?;
    let d = Desk { store: Store::open(&folder.0).map_err(|e| e.to_string())?, api: raw.api, history: RefCell::default() };
    d.sync("the first sync")?;
    let (w, project) = (d.world()?, Id::from(raw.project.as_str()));
    let named = |name: &str| New { title: format!("{MARK} {name}"), project: Some(project.clone()), ..New::default() };
    let (s, section) = edit::add_section(&project, &format!("{MARK} shed"), "");
    let all = New {
        section: Some(section.clone()),
        due: Some(Due::on(At::Local(date(2035, 5, 1).at(9, 0, 0, 0)))),
        deadline: Some(date(2035, 5, 3)),
        minutes: Some(45),
        priority: 3,
        description: "A *line* of text".into(),
        reminders: vec![Remind::Before(30)],
        ..named("shelf")
    };
    let (t, shelf) = edit::add(&w, &all);
    let (u, _) = edit::add(&w, &New { section: Some(section.clone()), parent: Some(shelf), ..named("screws") });
    d.step("a section, a task with everything and a subtask", s.and(t).and(u))?;
    println!("  its reminders at Todoist: {}", d.world()?.reminders.values().filter(|r| d.task("shelf").is_ok_and(|t| t.id == r.task)).map(|r| format!("{:?}", r.when)).collect::<Vec<_>>().join(", "));
    let shelf = d.task("shelf")?;
    d.step("another title, text and priority", edit::title(&shelf, &format!("{MARK} long shelf")).and(edit::description(&shelf, "Oak")).and(edit::priority(&shelf, 4)))?;
    d.undo("taken back")?;
    for n in ["a", "b", "c"] {
        d.step(&format!("task {n}"), edit::add(&d.world()?, &named(n)).0)?;
    }
    d.step("the middle one completed", edit::complete(&d.world()?, &*d.task("b")?))?;
    d.undo("and open again, in its place")?;
    let first = d.task("a")?;
    d.step("one between two", edit::add(&d.world()?, &New { after: Some(first.id.clone()), ..named("a and a half") }).0)?;
    let (w, c) = (d.world()?, d.task("c")?);
    let at = w.siblings(&c).iter().position(|t| t.id == first.id).unwrap_or(0);
    d.step("the last one goes up", edit::reorder(&w, &c, at))?;
    d.undo("and back")?;
    let (w, b) = (d.world()?, d.task("b")?);
    let into = d.task("shelf")?.section.clone().ok_or("no section")?;
    d.step("into the section, at the top", edit::move_to(&w, &b, &To::Section(into), Some(0)).ok_or("no move")?)?;
    d.undo("and back to its place")?;
    let (w, b) = (d.world()?, d.task("b")?);
    d.step("under the task above it", edit::indent(&w, &b).ok_or("no indent")?)?;
    d.undo("and out")?;
    d.step("a date", edit::due(&d.world()?, &*d.task("a")?, Some(Due::on(At::Day(date(2035, 6, 1))))))?;
    d.step("no date", edit::due(&d.world()?, &*d.task("a")?, None))?;
    d.undo("the date again")?;
    d.step("another length", edit::duration(&*d.task("shelf")?, None))?;
    d.step("no deadline", edit::deadline(&*d.task("shelf")?, None))?;
    d.step("a copy with its subtask", edit::duplicate(&d.world()?, &*d.task("shelf")?).0)?;
    d.undo("the copy goes")?;
    d.step("completed, with its subtask", edit::complete(&d.world()?, &*d.task("shelf")?))?;
    d.undo("and open again")?;
    d.step("a repeating task", edit::add(&d.world()?, &New { due: Some(Due::repeat("every 2 weeks on monday starting 2035-05-07", "en")), ..named("water") }).0)?;
    let day = || d.task("water").map(|t| t.due.as_ref().and_then(|d| d.at.as_ref()).map(At::date).unwrap_or_default());
    let first = day()?;
    d.step("completed once", edit::complete(&d.world()?, &*d.task("water")?))?;
    let second = day()?;
    d.undo("and taken back")?;
    says("its date went on and came back", first != second && day()? == first, &format!("{first}, {second}, {}", day()?));
    let water = d.task("water")?;
    println!("  its words after that: {:?}", water.due.as_ref().map(|d| d.string.clone()));
    d.step("completed for good", edit::complete_for_good(&d.world()?, &water))?;
    let a = d.task("a")?;
    d.step("a comment", edit::comment("item_id", &a.id, &format!("{MARK} comment"), None, None))?;
    let note = |d: &Desk| -> Result<_, Any> { Ok(d.world()?.notes.values().find(|n| n.task.as_ref() == Some(&a.id)).cloned()) };
    let n = note(&d)?.ok_or("the comment isn't here")?;
    d.step("a sign on it", edit::react(&n, "👍", &d.world()?.user.id))?;
    println!("  its signs: {:?}", note(&d)?.map(|n| n.reactions.keys().cloned().collect::<Vec<_>>()));
    d.step("another text in it", edit::change_comment(&n.id, &n.text, "tickbox-check other words"))?;
    says("the comment has it", note(&d)?.is_some_and(|n| n.text.ends_with("other words")), "");
    d.step("the comment goes", edit::delete_comment(&n.id))?;
    says("and is gone", note(&d)?.is_none(), "");
    let (w, name) = (d.world()?, format!("{MARK} attic"));
    d.step("a second section", edit::add_section(&project, &name, "").0)?;
    let attic = d.world()?.sections.values().find(|s| s.name == name).cloned().ok_or("no attic")?;
    d.step("goes to the top", edit::place_section(&d.world()?, &attic, 0))?;
    let first = d.world()?.sections_of(&project).first().map(|s| s.name.clone());
    says("and is the first", first.as_deref() == Some(&name), "");
    drop(w);
    let shed = d.world()?.sections.values().find(|s| s.name.ends_with("shed")).cloned().ok_or("no shed")?;
    d.step("a section folded", edit::fold_section(&shed, true))?;
    d.step("a section with tasks deleted", edit::delete_section(&shed.id))?;
    let w = d.world()?;
    for mode in ["board", "calendar", "table", "list"] {
        let view = edit::view(&d.world()?, "PROJECT", Some(&project), json!({ "view_mode": mode, "grouped_by": "priority", "sorted_by": "due_date", "sort_order": "desc" }));
        let p = d.world()?.projects.get(&project).cloned().ok_or("no project")?;
        d.step(&format!("shown as a {mode}"), view.and(edit::set_project(&p, "view_style", json!(mode), json!(p.view))))?;
        let w = Book::open(&d.store).map_err(|e| e.to_string())?.base;
        let (v, p) = (w.views.get(tickbox_core::model::ViewOption::name("project", Some(&project)).as_str()).cloned(), w.projects.get(&project).map(|p| p.view.clone()));
        println!("  Todoist has: {:?}, {:?}, {p:?}", v.as_ref().and_then(|v| v.mode.clone()), v.as_ref().and_then(|v| v.sorted_by.clone()));
    }
    // (Todoist keeps the old settings of a view that was put back.)
    d.step("the view put back", edit::reset_view(&d.world()?, "PROJECT", Some(&project)))?;
    d.step("and only grouped", edit::view(&d.world()?, "PROJECT", Some(&project), json!({ "grouped_by": "label" })))?;
    let v = Book::open(&d.store).map_err(|e| e.to_string())?.base.views.get(tickbox_core::model::ViewOption::name("project", Some(&project)).as_str()).cloned().unwrap_or_default();
    says("nothing of the old view is in it", v.sorted_by.is_none() && !v.descending && v.grouped_by.as_deref() == Some("label"), &format!("{v:?}"));
    d.step("put back again", edit::reset_view(&d.world()?, "PROJECT", Some(&project)))?;
    let left: Vec<Command> = w.tasks.values().chain(w.done.values()).filter(|t| t.title.contains(MARK) && t.parent.is_none()).flat_map(|t| edit::delete(t).forward).collect();
    d.step("the rest deleted", Step { did: edit::Did::Delete, forward: left, back: Vec::new() })
}

/// A folder only this person can open, removed when it is let go.
struct Folder(std::path::PathBuf);

impl Folder {
    fn new() -> std::io::Result<Folder> {
        use std::os::unix::fs::DirBuilderExt as _;
        let at = std::path::PathBuf::from(format!("/var/tmp/tickbox-first-writes-{}", new()));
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
