//! What Todoist keeps outside the sync: what happened, how much was done,
//! templates, a project's e-mail address and the backups. All of it is
//! asked for when a window shows it, and none of it is kept.

use std::collections::BTreeMap;

use jiff::{Timestamp, civil::Date};
use serde_json::{Value, json};

use crate::{
    model::{Id, as_id, id_of, number, text, yes},
    net::{Api, Fault, escape},
};

/// The kinds of thing that something happened to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Thing {
    Task,
    Comment,
    Project,
    Section,
}

impl Thing {
    pub const ALL: [Thing; 4] = [Thing::Task, Thing::Comment, Thing::Project, Thing::Section];

    pub fn word(self) -> &'static str {
        match self {
            Thing::Task => "item",
            Thing::Comment => "note",
            Thing::Project => "project",
            Thing::Section => "section",
        }
    }
}

/// Something that happened.
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub thing: Thing,
    pub id: Id,
    /// "added", "updated", "deleted", "completed", "uncompleted",
    /// "archived", "unarchived", "shared" or "left".
    pub what: String,
    pub at: Timestamp,
    pub project: Option<Id>,
    pub task: Option<Id>,
    /// None for something Todoist did by itself.
    pub who: Option<Id>,
    /// The task's text, the comment's, or the name.
    pub name: String,
    /// The same as it was before, when that changed.
    pub before: Option<String>,
    /// The new date, when that changed: None in it is no date.
    pub day: Option<Option<String>>,
    /// Who it was given to, when that changed.
    pub given: Option<Option<Id>>,
    /// The description is what changed.
    pub described: bool,
}

impl Event {
    pub fn read(v: &Value) -> Option<Event> {
        let thing = Thing::ALL.into_iter().find(|t| t.word() == text(v, "object_type"))?;
        let x = &v["extra_data"];
        let said = |k: &str| x.get(k).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_owned);
        let name = said("content").or_else(|| said("name")).unwrap_or_default();
        Some(Event {
            thing,
            id: id_of(v, "object_id")?,
            what: text(v, "event_type").into(),
            at: text(v, "event_date").parse().ok()?,
            project: id_of(v, "parent_project_id"),
            task: id_of(v, "parent_item_id"),
            who: id_of(v, "initiator_id"),
            before: said("last_content").or_else(|| said("last_name")).filter(|b| *b != name),
            day: x.get("last_due_date").is_some().then(|| said("due_date")),
            given: x.get("last_responsible_uid").is_some().then(|| x.get("responsible_uid").and_then(as_id)),
            described: x.get("last_description").is_some(),
            name,
        })
    }
}

/// Which events are asked for.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Which {
    pub project: Option<Id>,
    pub task: Option<Id>,
    pub who: Option<Id>,
    pub thing: Option<Thing>,
    /// "completed" alone, say.
    pub what: Option<String>,
}

/// A page of what happened, newest first, and where the next one begins.
pub fn activity(api: &Api, which: &Which, cursor: Option<&str>) -> Result<(Vec<Event>, Option<String>), Fault> {
    let mut path = "activities?limit=100".to_owned();
    let mut ask = |k: &str, v: Option<&str>| {
        if let Some(v) = v {
            path.push_str(&format!("&{k}={}", escape(v)));
        }
    };
    match &which.task {
        // (A task's own story, with its comments.)
        Some(t) => {
            ask("object_type", Some("item"));
            ask("object_id", Some(t));
            ask("include_child_objects", Some("true"));
        }
        None => ask("object_type", which.thing.map(Thing::word)),
    }
    ask("parent_project_id", which.project.as_deref());
    ask("initiator_id", which.who.as_deref());
    ask("event_type", which.what.as_deref());
    ask("cursor", cursor);
    let v = api.get(&path)?;
    let events = v["results"].as_array().into_iter().flatten().filter_map(Event::read).collect();
    Ok((events, v["next_cursor"].as_str().filter(|c| !c.is_empty()).map(str::to_owned)))
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Streak {
    pub count: i64,
    pub start: Option<Date>,
    pub end: Option<Date>,
}

impl Streak {
    fn read(v: &Value) -> Streak {
        let day = |k: &str| text(v, k).get(..10).and_then(|d| d.parse().ok());
        Streak { count: number(v, "count").unwrap_or(0), start: day("start"), end: day("end") }
    }
}

/// A day or a week, and what was completed in it by project.
#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    pub from: Date,
    pub to: Date,
    pub done: i64,
    pub projects: Vec<(Id, i64)>,
}

/// How much was done.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stats {
    /// Oldest first.
    pub days: Vec<Span>,
    pub weeks: Vec<Span>,
    pub completed: i64,
    pub karma: i64,
    /// "up", "down" or "-".
    pub trend: String,
    pub graph: Vec<(Date, i64)>,
    pub daily_goal: i64,
    pub weekly_goal: i64,
    /// Weekdays from 1 that don't count.
    pub days_off: Vec<i64>,
    pub vacation: bool,
    pub karma_off: bool,
    pub day_streak: Streak,
    pub best_day_streak: Streak,
    pub week_streak: Streak,
    pub best_week_streak: Streak,
}

/// A goal for the tasks completed in a day or a week.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Goal {
    Day,
    Week,
}

impl Stats {
    /// Each goal there is, how many were completed for it, and how many
    /// are asked for. The week's says more than the day's.
    fn goals(&self, today: Date) -> impl Iterator<Item = (Goal, i64, i64)> {
        let day = self.days.iter().find(|d| d.from == today).map_or(0, |d| d.done);
        let week = self.weeks.iter().find(|w| w.from <= today && today <= w.to).map_or(0, |w| w.done);
        let on = !self.vacation && !self.karma_off;
        [(Goal::Week, week, self.weekly_goal), (Goal::Day, day, self.daily_goal)].into_iter().filter(move |g| on && g.2 > 0)
    }

    /// The goal that the last `n` completed tasks reached.
    pub fn reached(&self, today: Date, n: i64) -> Option<Goal> {
        self.goals(today).find(|(_, done, goal)| done >= goal && done - n < *goal).map(|g| g.0)
    }

    /// `n` more would reach one: they may not be counted yet.
    pub fn nearly(&self, today: Date, n: i64) -> bool {
        self.goals(today).any(|(_, done, goal)| done < goal && done + n >= goal)
    }

    pub fn read(v: &Value) -> Stats {
        let day = |v: &Value, k: &str| text(v, k).get(..10).and_then(|d| d.parse::<Date>().ok());
        let spans = |list: &str, from: &str, to: &str| {
            let mut all: Vec<Span> = v[list]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|s| {
                    let projects = s["items"].as_array().into_iter().flatten().filter_map(|i| Some((id_of(i, "id")?, number(i, "completed").unwrap_or(0)))).collect();
                    Some(Span { from: day(s, from)?, to: day(s, to)?, done: number(s, "total_completed").unwrap_or(0), projects })
                })
                .collect();
            all.sort_by_key(|s| s.from);
            all
        };
        let g = &v["goals"];
        let on = |k: &str| yes(g, k) || number(g, k).is_some_and(|n| n != 0);
        Stats {
            days: spans("days_items", "date", "date"),
            weeks: spans("week_items", "from", "to"),
            completed: number(v, "completed_count").unwrap_or(0),
            karma: v["karma"].as_f64().unwrap_or(0.0).round() as i64,
            trend: text(v, "karma_trend").into(),
            graph: v["karma_graph_data"].as_array().into_iter().flatten().filter_map(|p| Some((day(p, "date")?, number(p, "karma_avg")?))).collect(),
            daily_goal: number(g, "daily_goal").unwrap_or(0),
            weekly_goal: number(g, "weekly_goal").unwrap_or(0),
            days_off: g["ignore_days"].as_array().into_iter().flatten().filter_map(Value::as_i64).collect(),
            vacation: on("vacation_mode"),
            karma_off: on("karma_disabled"),
            day_streak: Streak::read(&g["current_daily_streak"]),
            best_day_streak: Streak::read(&g["max_daily_streak"]),
            week_streak: Streak::read(&g["current_weekly_streak"]),
            best_week_streak: Streak::read(&g["max_weekly_streak"]),
        }
    }
}

pub fn stats(api: &Api) -> Result<Stats, Fault> {
    Ok(Stats::read(&api.get("tasks/completed/stats")?))
}

#[derive(Debug, Clone, PartialEq)]
pub struct Template {
    pub id: String,
    pub name: String,
    pub about: String,
    /// Made by this person or their team, and not by Doist.
    pub own: bool,
    pub team: bool,
    pub can_edit: bool,
    pub by: String,
}

impl Template {
    pub fn read(v: &Value) -> Option<Template> {
        let id = v.get("id").and_then(Value::as_str).filter(|i| !i.is_empty())?.to_owned();
        let team = v.get("workspace_id").is_some_and(|w| !w.is_null());
        let can_edit = yes(v, "can_edit");
        Some(Template { id, name: text(v, "name").into(), about: text(v, "short_description").into(), own: team || can_edit, team, can_edit, by: text(&v["creator"], "name").into() })
    }
}

/// Doist's templates or the person's and their teams', with these words.
pub fn templates(api: &Api, own: bool, words: &str, locale: &str) -> Result<Vec<Template>, Fault> {
    let mut out = Vec::new();
    for source in if own { &["user", "workspace"][..] } else { &["todoist"] } {
        let mut cursor: Option<String> = None;
        for _ in 0..5 {
            let mut path = format!("templates?template_type=project&template_source={source}&limit=100&locale={}", escape(locale));
            if !words.is_empty() {
                path.push_str(&format!("&query={}", escape(words)));
            }
            if let Some(c) = &cursor {
                path.push_str(&format!("&cursor={}", escape(c)));
            }
            let v = api.get(&path)?;
            for mut t in v["results"].as_array().into_iter().flatten().filter_map(Template::read) {
                t.own = own;
                t.team = *source == "workspace";
                if !out.iter().any(|o: &Template| o.id == t.id) {
                    out.push(t);
                }
            }
            cursor = v["next_cursor"].as_str().filter(|c| !c.is_empty()).map(str::to_owned);
            if cursor.is_none() {
                break;
            }
        }
    }
    Ok(out)
}

/// What a template holds: its sections with their tasks, those without a
/// section first. The number is how deep a task stands.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Inside {
    pub tasks: usize,
    pub sections: Vec<(String, Vec<(usize, String)>)>,
}

impl Inside {
    pub fn read(v: &Value) -> Inside {
        let list = |k: &str| v[k].as_array().cloned().unwrap_or_default();
        let (items, mut sections) = (list("items"), list("sections"));
        let order = |v: &Value, k: &str| (text(v, "order_key").to_owned(), number(v, k).unwrap_or(0));
        sections.sort_by_key(|s| order(s, "section_order"));
        let mut under: BTreeMap<(Option<Id>, Option<Id>), Vec<&Value>> = BTreeMap::new();
        for t in &items {
            under.entry((id_of(t, "section_id"), id_of(t, "parent_id"))).or_default().push(t);
        }
        under.values_mut().for_each(|v| v.sort_by_key(|t| order(t, "child_order")));
        type Under<'a> = BTreeMap<(Option<Id>, Option<Id>), Vec<&'a Value>>;
        fn walk(under: &Under, section: &Option<Id>, parent: Option<Id>, deep: usize, out: &mut Vec<(usize, String)>) {
            for t in under.get(&(section.clone(), parent)).into_iter().flatten() {
                out.push((deep, text(t, "content").to_owned()));
                if deep < 5 {
                    walk(under, section, id_of(t, "id"), deep + 1, out);
                }
            }
        }
        let mut out = Inside { tasks: items.len(), sections: Vec::new() };
        for (id, name) in [(None, String::new())].into_iter().chain(sections.iter().map(|s| (id_of(s, "id"), text(s, "name").to_owned()))) {
            let mut tasks = Vec::new();
            walk(&under, &id, None, 0, &mut tasks);
            if id.is_some() || !tasks.is_empty() {
                out.sections.push((name, tasks));
            }
        }
        out
    }
}

pub fn inside(api: &Api, template: &str, team: bool, locale: &str) -> Result<Inside, Fault> {
    let team = if team { "&for_workspace=true" } else { "" };
    Ok(Inside::read(&api.get(&format!("templates/{}/preview?locale={}{team}", escape(template), escape(locale)))?))
}

/// The projects an answer says were made.
fn made(v: &Value) -> Option<Id> {
    id_of(v, "project_id").or_else(|| v["projects"].as_array()?.first().and_then(|p| id_of(p, "id")))
}

/// A new project from a template.
pub fn use_template(api: &Api, template: &str, workspace: Option<&str>, locale: &str) -> Result<Option<Id>, Fault> {
    let v = api.change("POST", &format!("templates/{}/use", escape(template)), Some(&json!({ "locale": locale, "workspace_id": workspace })), None)?;
    Ok(made(&v))
}

/// Puts what a template holds into a project.
pub fn add_template(api: &Api, template: &str, project: &str, locale: &str) -> Result<(), Fault> {
    api.change("POST", "templates/import_into_project_from_template_id", Some(&json!({ "project_id": project, "template_id": template, "locale": locale })), Some(project)).map(|_| ())
}

/// Keeps a project's sections and tasks as a template of the person's.
pub fn save_template(api: &Api, project: &str, name: &str, about: &str, color: &str, team: bool) -> Result<(), Fault> {
    let v = json!({ "template_type": "project", "name": name, "description": about, "project_id": project, "color": color, "for_workspace": team });
    api.change("POST", "templates/user", Some(&v), None).map(|_| ())
}

pub fn delete_template(api: &Api, id: &str) -> Result<(), Fault> {
    api.change("DELETE", &format!("templates/user/{}", escape(id)), None, None).map(|_| ())
}

/// A project as CSV, with its dates as days from now when `relative`.
pub fn csv(api: &Api, project: &str, relative: bool) -> Result<String, Fault> {
    api.text(&format!("templates/file?project_id={}&use_relative_dates={relative}", escape(project)))
}

/// A CSV file becomes a new project, or goes into one there is.
pub fn import(api: &Api, name: &str, bytes: &[u8], into: Option<&str>) -> Result<Option<Id>, Fault> {
    let file = format!("{name}.csv");
    match into {
        Some(p) => api.change_by_file("templates/import_into_project_from_file", &[("project_id", p)], &file, "text/csv", bytes, Some(p)).map(|_| Some(p.into())),
        None => api.change_by_file("templates/create_project_from_file", &[("name", name)], &file, "text/csv", bytes, None).map(|v| made(&v)),
    }
}

/// The address whose mail becomes tasks in a project, or comments on a
/// task. Todoist makes it when it is first asked for.
pub fn address(api: &Api, kind: &str, id: &str, project: &str) -> Result<String, Fault> {
    let v = api.change("PUT", "emails", Some(&json!({ "obj_type": kind, "obj_id": id })), Some(project))?;
    Ok(text(&v, "email").to_owned())
}

/// Mail to that address goes nowhere from now on.
pub fn drop_address(api: &Api, kind: &str, id: &str, project: &str) -> Result<(), Fault> {
    api.change("DELETE", &format!("emails?obj_type={kind}&obj_id={}", escape(id)), None, Some(project)).map(|_| ())
}

/// The copies Todoist made of the account, newest first: a name and where
/// each is.
pub fn backups(api: &Api) -> Result<Vec<(String, String)>, Fault> {
    let v = api.get("backups")?;
    let mut all: Vec<_> = v.as_array().into_iter().flatten().map(|b| (text(b, "version").to_owned(), text(b, "url").to_owned())).filter(|b| !b.0.is_empty()).collect();
    all.sort_by(|a, b| b.0.cmp(&a.0));
    Ok(all)
}

/// The people in a team, which the first sync leaves out.
pub fn team(api: &Api) -> Result<Vec<Value>, Fault> {
    let (mut all, mut cursor) = (Vec::new(), None::<String>);
    for _ in 0..20 {
        let more = cursor.map(|c| format!("&cursor={}", escape(&c))).unwrap_or_default();
        let v = api.get(&format!("workspaces/users?limit=200{more}"))?;
        all.extend(v["workspace_users"].as_array().cloned().unwrap_or_default());
        cursor = v["next_cursor"].as_str().filter(|c| !c.is_empty()).map(str::to_owned);
        if cursor.is_none() {
            break;
        }
    }
    Ok(all)
}

/// The tasks Todoist itself finds for a query, by ID: to hold our own
/// reader against.
pub fn found(api: &Api, query: &str, lang: &str) -> Result<Vec<Id>, Fault> {
    let (mut all, mut cursor) = (Vec::new(), None::<String>);
    for _ in 0..50 {
        let more = cursor.map(|c| format!("&cursor={}", escape(&c))).unwrap_or_default();
        let v = api.get(&format!("tasks/filter?query={}&lang={}&limit=200{more}", escape(query), escape(lang)))?;
        all.extend(v["results"].as_array().into_iter().flatten().filter_map(|t| id_of(t, "id")));
        cursor = v["next_cursor"].as_str().filter(|c| !c.is_empty()).map(str::to_owned);
        if cursor.is_none() {
            break;
        }
    }
    Ok(all)
}

/// Where Todoist's own apps take people's pictures from.
const FACES: &str = "https://dcff1xvirvpfp.cloudfront.net";

/// A person's picture, 60 pixels on a side. Its address is public, so no
/// token goes along.
pub fn face(image: &str) -> Result<Vec<u8>, Fault> {
    if image.is_empty() || !image.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b)) {
        return Err(Fault::Server(404));
    }
    let server = crate::account::server();
    let base = if server == crate::net::TODOIST { FACES.to_owned() } else { format!("{server}/faces") };
    let lost = |e: &dyn std::fmt::Display| Fault::Unreachable(e.to_string());
    let mut a = crate::spots::agent().get(format!("{base}/{image}_medium.jpg")).header("User-Agent", concat!("Tickbox/", env!("CARGO_PKG_VERSION"))).call().map_err(|e| lost(&e))?;
    if !a.status().is_success() {
        return Err(Fault::Server(a.status().as_u16()));
    }
    a.body_mut().with_config().limit(2 << 20).read_to_vec().map_err(|e| lost(&e))
}
