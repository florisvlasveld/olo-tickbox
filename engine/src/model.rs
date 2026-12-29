//! What Todoist's objects are, as the app reads them from their JSON. The
//! JSON itself is kept in the store as it came; these hold what is shown
//! and changed. A field that is missing or of another type reads as
//! empty, so one odd object doesn't stop the rest.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::Arc,
};

use jiff::{Timestamp, civil::Date, civil::DateTime, civil::Time, tz::TimeZone};
use serde_json::{Map, Value, json};

/// A Todoist ID, or one of ours for a thing Todoist hasn't seen yet.
pub type Id = Arc<str>;

pub fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

/// An ID that may be null. Old answers have some as numbers.
pub fn id_of(v: &Value, key: &str) -> Option<Id> {
    as_id(v.get(key)?)
}

pub fn ids(v: &Value, key: &str) -> Vec<Id> {
    v.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(as_id).collect()
}

pub fn as_id(v: &Value) -> Option<Id> {
    match v {
        Value::String(s) if !s.is_empty() && s != "0" => Some(s.as_str().into()),
        Value::Number(n) if n.as_i64() != Some(0) => Some(n.to_string().into()),
        _ => None,
    }
}

pub fn yes(v: &Value, key: &str) -> bool {
    match v.get(key) {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_i64() == Some(1),
        _ => false,
    }
}

pub fn number(v: &Value, key: &str) -> Option<i64> {
    v.get(key).and_then(|n| n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)))
}

fn owned(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_owned)
}

fn moment(v: &Value, key: &str) -> Option<Timestamp> {
    text(v, key).parse().ok()
}

/// When something is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum At {
    /// A day, with no time.
    Day(Date),
    /// A time that is the same on every clock ("floating").
    Local(DateTime),
    /// A moment, in the zone it was set in.
    Fixed(Timestamp, String),
}

impl At {
    /// Its day on this computer's clock.
    pub fn day(&self, tz: &TimeZone) -> Date {
        match self {
            At::Day(d) => *d,
            At::Local(t) => t.date(),
            At::Fixed(t, _) => t.to_zoned(tz.clone()).date(),
        }
    }

    pub fn time(&self, tz: &TimeZone) -> Option<Time> {
        match self {
            At::Day(_) => None,
            At::Local(t) => Some(t.time()),
            At::Fixed(t, _) => Some(t.to_zoned(tz.clone()).time()),
        }
    }

    /// The moment it comes, for one that has a time.
    pub fn moment(&self, tz: &TimeZone) -> Option<Timestamp> {
        match self {
            At::Day(_) => None,
            At::Local(t) => t.to_zoned(tz.clone()).ok().map(|z| z.timestamp()),
            At::Fixed(t, _) => Some(*t),
        }
    }

    /// The same time on another day, for a task that is moved and keeps
    /// its hour.
    pub fn on(&self, day: Date, tz: &TimeZone) -> At {
        match self {
            At::Day(_) => At::Day(day),
            At::Local(t) => At::Local(day.to_datetime(t.time())),
            At::Fixed(t, zone) => {
                let time = t.to_zoned(tz.clone()).time();
                match day.to_datetime(time).to_zoned(tz.clone()) {
                    Ok(z) => At::Fixed(z.timestamp(), zone.clone()),
                    Err(_) => At::Day(day),
                }
            }
        }
    }

    /// On this day at this time of this computer's clock, or without one.
    /// A moment stays one in its own zone.
    pub fn at(&self, day: Date, time: Option<Time>, tz: &TimeZone) -> At {
        let Some(time) = time else { return At::Day(day) };
        let local = day.to_datetime(time);
        match self {
            At::Fixed(_, zone) => local.to_zoned(tz.clone()).map_or(At::Local(local), |z| At::Fixed(z.timestamp(), zone.clone())),
            _ => At::Local(local),
        }
    }

    /// As Todoist writes it.
    pub fn date(&self) -> String {
        match self {
            At::Day(d) => d.to_string(),
            At::Local(t) => format!("{}T{:02}:{:02}:{:02}", t.date(), t.hour(), t.minute(), t.second()),
            At::Fixed(t, _) => t.strftime("%Y-%m-%dT%H:%M:%SZ").to_string(),
        }
    }

    pub fn read(date: &str, zone: Option<&str>) -> Option<At> {
        if date.len() == 10 {
            return date.parse().ok().map(At::Day);
        }
        if date.ends_with('Z') {
            return date.parse().ok().map(|t| At::Fixed(t, zone.unwrap_or("UTC").to_owned()));
        }
        date.parse().ok().map(At::Local)
    }
}

/// A task's or a reminder's date, and its repeat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Due {
    /// None for a repeat Todoist hasn't worked out yet: the app doesn't
    /// guess its first day.
    pub at: Option<At>,
    /// The words that set it.
    pub string: String,
    pub lang: String,
    pub recurring: bool,
}

impl Due {
    pub fn on(at: At) -> Due {
        Due { string: at.date(), at: Some(at), lang: "en".into(), recurring: false }
    }

    pub fn repeat(string: &str, lang: &str) -> Due {
        Due { at: None, string: string.into(), lang: lang.into(), recurring: true }
    }

    pub fn read(v: &Value) -> Option<Due> {
        v.as_object()?;
        let zone = v.get("timezone").and_then(Value::as_str);
        let at = At::read(text(v, "date"), zone);
        let string = text(v, "string").to_owned();
        if at.is_none() && string.is_empty() {
            return None;
        }
        Some(Due { at, string, lang: owned(v, "lang").unwrap_or_else(|| "en".into()), recurring: yes(v, "is_recurring") || yes(v, "~recurring") })
    }

    /// What a command says to set it. One date goes as that date, so that
    /// "tomorrow" typed without a network keeps its meaning until it is
    /// sent. A repeat goes as its words: Todoist works out its days.
    /// (Keys that begin with "~" are ours and are never sent.)
    pub fn json(&self) -> Value {
        let mut m = Map::new();
        if self.recurring {
            m.insert("string".into(), json!(self.string));
            m.insert("lang".into(), json!(self.lang));
            m.insert("~recurring".into(), json!(true));
        }
        match &self.at {
            Some(at) => {
                m.insert("date".into(), json!(at.date()));
                if let At::Fixed(_, zone) = at {
                    m.insert("timezone".into(), json!(zone));
                }
                if self.recurring {
                    m.insert("is_recurring".into(), json!(true));
                }
            }
            None if !self.recurring => {
                m.insert("string".into(), json!(self.string));
                m.insert("lang".into(), json!(self.lang));
            }
            None => {}
        }
        Value::Object(m)
    }

    pub fn day(&self, tz: &TimeZone) -> Option<Date> {
        self.at.as_ref().map(|a| a.day(tz))
    }

    pub fn time(&self, tz: &TimeZone) -> Option<Time> {
        self.at.as_ref().and_then(|a| a.time(tz))
    }

    /// "every!": counted from the day it was completed.
    pub fn from_completion(&self) -> bool {
        self.recurring && self.string.contains('!')
    }
}

/// How long a task takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Duration {
    pub amount: i64,
    pub days: bool,
}

impl Duration {
    pub fn minutes(amount: i64) -> Duration {
        Duration { amount, days: false }
    }

    pub fn read(v: &Value) -> Option<Duration> {
        let amount = number(v, "amount").or_else(|| text(v, "amount").parse().ok()).filter(|n| *n > 0)?;
        Some(Duration { amount, days: text(v, "unit") == "day" })
    }

    pub fn json(self) -> Value {
        json!({ "amount": self.amount, "unit": if self.days { "day" } else { "minute" } })
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Task {
    pub id: Id,
    pub project: Id,
    pub section: Option<Id>,
    pub parent: Option<Id>,
    pub title: String,
    pub description: String,
    /// 1 to 4 as Todoist's API has it: 4 is the most urgent. The person
    /// sees it the other way round, [`Task::p`].
    pub priority: u8,
    pub due: Option<Due>,
    pub deadline: Option<Date>,
    pub duration: Option<Duration>,
    pub labels: Vec<String>,
    pub key: Option<String>,
    pub order: i64,
    pub day_order: i64,
    pub collapsed: bool,
    pub checked: bool,
    pub completed: Option<Timestamp>,
    pub added: Option<Timestamp>,
    pub responsible: Option<Id>,
    pub assigned_by: Option<Id>,
    pub added_by: Option<Id>,
    /// Completed here, and Todoist hasn't said the next date yet.
    pub closing: bool,
}

/// A date without a time, as deadlines are.
fn date_in(v: &Value, key: &str) -> Option<Date> {
    text(v.get(key)?, "date").get(..10)?.parse().ok()
}

impl Task {
    pub fn read(v: &Value) -> Option<Task> {
        Some(Task {
            id: id_of(v, "id")?,
            project: id_of(v, "project_id").unwrap_or_default(),
            section: id_of(v, "section_id"),
            parent: id_of(v, "parent_id"),
            title: text(v, "content").to_owned(),
            description: text(v, "description").to_owned(),
            priority: number(v, "priority").unwrap_or(1).clamp(1, 4) as u8,
            due: v.get("due").and_then(Due::read),
            deadline: date_in(v, "deadline"),
            duration: v.get("duration").and_then(Duration::read),
            labels: v.get("labels").and_then(Value::as_array).map(|l| l.iter().filter_map(Value::as_str).map(str::to_owned).collect()).unwrap_or_default(),
            key: owned(v, "order_key"),
            order: number(v, "child_order").unwrap_or(0),
            day_order: number(v, "day_order").unwrap_or(-1),
            collapsed: yes(v, "is_collapsed"),
            checked: yes(v, "checked"),
            completed: moment(v, "completed_at"),
            added: moment(v, "added_at"),
            responsible: id_of(v, "responsible_uid"),
            assigned_by: id_of(v, "assigned_by_uid"),
            added_by: id_of(v, "added_by_uid"),
            closing: false,
        })
    }

    /// Its priority as a person says it: 1 the most urgent, 4 none.
    pub fn p(&self) -> u8 {
        5 - self.priority.clamp(1, 4)
    }

    /// A task whose name begins with "* " can't be completed.
    pub fn uncompletable(&self) -> bool {
        self.title.starts_with("* ")
    }

    /// The name without the mark for one that can't be completed.
    pub fn name(&self) -> &str {
        self.title.strip_prefix("* ").unwrap_or(&self.title)
    }

    pub fn recurring(&self) -> bool {
        self.due.as_ref().is_some_and(|d| d.recurring)
    }

    /// The day it stands on in a list by days: its date, or its deadline
    /// when it has no date.
    pub fn day(&self, tz: &TimeZone) -> Option<Date> {
        self.due.as_ref().and_then(|d| d.day(tz)).or(self.deadline)
    }

    /// Whether its date has passed: a day before today, or a time today
    /// that is over.
    pub fn overdue(&self, now: &jiff::Zoned) -> bool {
        let tz = now.time_zone();
        match self.due.as_ref().and_then(|d| d.at.as_ref()) {
            Some(at) => match at.moment(tz) {
                Some(t) => t < now.timestamp(),
                None => at.day(tz) < now.date(),
            },
            None => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Project {
    pub id: Id,
    pub name: String,
    pub description: String,
    pub color: String,
    pub icon: Option<String>,
    pub parent: Option<Id>,
    pub key: Option<String>,
    pub order: i64,
    pub collapsed: bool,
    pub shared: bool,
    pub favorite: bool,
    pub archived: bool,
    /// Over what the plan allows: it can be read and not changed.
    pub frozen: bool,
    pub inbox: bool,
    /// "list", "board", "calendar" or "table".
    pub view: String,
    pub workspace: Option<Id>,
    /// The folder of a workspace's project.
    pub folder: Option<Id>,
    /// What this person may do in it, where others are ("ADMIN").
    pub role: Option<String>,
    /// Who made it, where Todoist says so.
    pub creator: Option<Id>,
    /// The role somebody who joins gets.
    pub joins_as: Option<String>,
}

impl Project {
    pub fn read(v: &Value) -> Option<Project> {
        Some(Project {
            id: id_of(v, "id")?,
            name: text(v, "name").to_owned(),
            description: text(v, "description").to_owned(),
            color: owned(v, "color").unwrap_or_else(|| "charcoal".into()),
            icon: owned(v, "icon"),
            parent: id_of(v, "parent_id"),
            key: owned(v, "order_key").or_else(|| owned(v, "default_order_key")),
            order: number(v, "child_order").unwrap_or(0),
            collapsed: yes(v, "is_collapsed"),
            shared: yes(v, "is_shared") || yes(v, "shared"),
            favorite: yes(v, "is_favorite"),
            archived: yes(v, "is_archived"),
            frozen: yes(v, "is_frozen"),
            inbox: yes(v, "inbox_project"),
            view: owned(v, "view_style").unwrap_or_else(|| "list".into()),
            workspace: id_of(v, "workspace_id"),
            folder: id_of(v, "folder_id"),
            role: owned(v, "role"),
            creator: id_of(v, "creator_uid"),
            joins_as: owned(v, "collaborator_role_default"),
        })
    }

    /// Whether its tasks can be given to people.
    pub fn assigns(&self) -> bool {
        self.shared || self.workspace.is_some()
    }
}

/// A saved query. One of a team belongs to its workspace.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Filter {
    pub id: Id,
    pub name: String,
    pub query: String,
    pub description: String,
    pub color: String,
    pub key: Option<String>,
    pub order: i64,
    pub favorite: bool,
    /// Over what the plan allows: it works and can't be changed.
    pub frozen: bool,
    pub workspace: Option<Id>,
}

impl Filter {
    pub fn read(v: &Value) -> Option<Filter> {
        Some(Filter {
            id: id_of(v, "id")?,
            name: text(v, "name").to_owned(),
            query: text(v, "query").to_owned(),
            description: text(v, "description").to_owned(),
            color: owned(v, "color").unwrap_or_else(|| "charcoal".into()),
            key: owned(v, "order_key"),
            order: number(v, "item_order").unwrap_or(0),
            favorite: yes(v, "is_favorite"),
            frozen: yes(v, "is_frozen"),
            workspace: id_of(v, "workspace_id"),
        })
    }

    /// Todoist's word for the kind, as commands and view options have it.
    pub fn kind(&self) -> &'static str {
        if self.workspace.is_some() { "workspace_filter" } else { "filter" }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Workspace {
    pub id: Id,
    pub name: String,
    pub role: String,
    pub collapsed: bool,
    /// What the team's own plan allows.
    pub limits: Limits,
}

impl Workspace {
    pub fn read(v: &Value) -> Option<Workspace> {
        Some(Workspace {
            id: id_of(v, "id")?,
            name: text(v, "name").to_owned(),
            role: text(v, "role").to_owned(),
            collapsed: yes(v, "is_collapsed"),
            limits: v.get("limits").map(Limits::read).unwrap_or_default(),
        })
    }

    /// A guest sees the projects they were asked into and adds none.
    pub fn guest(&self) -> bool {
        self.role == "GUEST"
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Folder {
    pub id: Id,
    pub name: String,
    pub workspace: Id,
    pub key: Option<String>,
    pub order: i64,
}

impl Folder {
    pub fn read(v: &Value) -> Option<Folder> {
        Some(Folder {
            id: id_of(v, "id")?,
            name: text(v, "name").to_owned(),
            workspace: id_of(v, "workspace_id")?,
            key: owned(v, "default_order_key"),
            order: number(v, "child_order").or_else(|| number(v, "default_order")).unwrap_or(0),
        })
    }
}

/// Somebody's place in a shared project.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Member {
    pub project: Id,
    pub person: Id,
    /// Asked, and hasn't answered yet.
    pub invited: bool,
    pub role: Option<String>,
}

impl Member {
    pub fn read(v: &Value) -> Option<Member> {
        Some(Member { project: id_of(v, "project_id")?, person: id_of(v, "user_id")?, invited: text(v, "state") == "invited", role: owned(v, "role") })
    }
}

/// Something Todoist tells this person about what others did.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Notice {
    pub id: Id,
    /// Todoist's word: "note_added", "item_assigned".
    pub kind: String,
    pub from: Option<Id>,
    /// Their name, when Todoist sent it along.
    pub name: String,
    pub at: Option<Timestamp>,
    pub unread: bool,
    pub task: Option<Id>,
    pub project: Option<Id>,
    /// The task's name, the comment, the project or the workspace.
    pub text: String,
    pub subject: String,
    /// An invitation's ID and secret, while it waits for an answer.
    pub invitation: Option<(String, String)>,
    /// How it was answered: "accepted", "rejected".
    pub state: String,
}

/// What a notification is about, for the switch that turns each off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum About {
    Comments,
    Assignments,
    Completed,
    /// Invitations, and who joined, declined or left.
    People,
}

impl Notice {
    /// None for what is only listed: a goal reached, a project archived.
    pub fn about(&self) -> Option<About> {
        Some(match self.kind.as_str() {
            "note_added" => About::Comments,
            "item_assigned" => About::Assignments,
            "item_completed" | "item_uncompleted" => About::Completed,
            "project_archived" | "daily_goal_reached" | "weekly_goal_reached" => return None,
            _ if self.known() => About::People,
            _ => return None,
        })
    }

    pub fn read(v: &Value) -> Option<Notice> {
        let kind = text(v, "notification_type").to_owned();
        let either = |a: &str, b: &str| owned(v, a).or_else(|| owned(v, b)).unwrap_or_default();
        let state = text(v, "state").to_owned();
        let asks = matches!(kind.as_str(), "share_invitation_sent" | "workspace_invitation_created") && !matches!(state.as_str(), "accepted" | "rejected");
        let secret = id_of(v, "invitation_id").map(|i| i.to_string()).zip(owned(v, "invitation_secret"));
        Some(Notice {
            id: id_of(v, "id")?,
            from: id_of(v, "from_uid"),
            name: v.get("from_user").and_then(|u| owned(u, "full_name")).unwrap_or_default(),
            at: moment(v, "created_at").or_else(|| moment(v, "created")),
            unread: yes(v, "is_unread"),
            task: id_of(v, "item_id"),
            project: id_of(v, "project_id"),
            text: match kind.as_str() {
                "note_added" => text(v, "note_content").to_owned(),
                "user_removed_from_project" => text(v, "removed_name").to_owned(),
                _ => String::new(),
            },
            subject: match kind.as_str() {
                "note_added" | "item_assigned" | "item_completed" | "item_uncompleted" => text(v, "item_content").to_owned(),
                k if k.contains("workspace") => text(v, "workspace_name").to_owned(),
                "daily_goal_reached" | "weekly_goal_reached" => number(v, "count").map(|n| n.to_string()).unwrap_or_default(),
                _ => either("project_name", "workspace_name"),
            },
            invitation: secret.filter(|_| asks),
            state,
            kind,
        })
    }

    /// Whether this app has words for it. Todoist's own messages about
    /// plans and offers are left to Todoist.
    pub fn known(&self) -> bool {
        Notice::KINDS.contains(&self.kind.as_str())
    }

    pub const KINDS: &[&str] = &[
        "share_invitation_sent",
        "share_invitation_accepted",
        "share_invitation_rejected",
        "user_left_project",
        "user_removed_from_project",
        "item_assigned",
        "item_completed",
        "item_uncompleted",
        "note_added",
        "workspace_invitation_created",
        "workspace_invitation_accepted",
        "workspace_invitation_rejected",
        "project_archived",
        "removed_from_workspace",
        "daily_goal_reached",
        "weekly_goal_reached",
    ];
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Section {
    pub id: Id,
    pub project: Id,
    pub name: String,
    pub description: String,
    pub key: Option<String>,
    pub order: i64,
    pub collapsed: bool,
    pub archived: bool,
}

impl Section {
    pub fn read(v: &Value) -> Option<Section> {
        Some(Section {
            id: id_of(v, "id")?,
            project: id_of(v, "project_id")?,
            name: text(v, "name").to_owned(),
            description: text(v, "description").to_owned(),
            key: owned(v, "order_key"),
            order: number(v, "section_order").unwrap_or(0),
            collapsed: yes(v, "is_collapsed"),
            archived: yes(v, "is_archived"),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Label {
    pub id: Id,
    pub name: String,
    pub color: String,
    pub key: Option<String>,
    pub order: i64,
    pub favorite: bool,
}

impl Label {
    pub fn read(v: &Value) -> Option<Label> {
        Some(Label {
            id: id_of(v, "id")?,
            name: text(v, "name").to_owned(),
            color: owned(v, "color").unwrap_or_else(|| "charcoal".into()),
            key: owned(v, "order_key"),
            order: number(v, "item_order").unwrap_or(0),
            favorite: yes(v, "is_favorite"),
        })
    }
}

/// A file that hangs on a comment.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Attachment {
    pub name: String,
    pub size: i64,
    pub kind: String,
    pub url: String,
    /// Not sent yet: the copy that waits on this computer.
    pub waiting: Option<String>,
}

impl Attachment {
    pub fn read(v: &Value) -> Option<Attachment> {
        v.as_object()?;
        Some(Attachment {
            name: owned(v, "file_name").or_else(|| owned(v, "title")).unwrap_or_else(|| text(v, "file_url").rsplit('/').next().unwrap_or("").to_owned()),
            size: number(v, "file_size").unwrap_or(0),
            kind: text(v, "file_type").to_owned(),
            url: text(v, "file_url").to_owned(),
            waiting: owned(v, "~path"),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Note {
    pub id: Id,
    /// The task it hangs on; None for a project's comment.
    pub task: Option<Id>,
    pub project: Option<Id>,
    pub text: String,
    pub by: Option<Id>,
    pub at: Option<Timestamp>,
    pub file: Option<Attachment>,
    /// Who was told of it.
    pub told: Vec<Id>,
    /// Each sign, and who gave it.
    pub reactions: BTreeMap<String, Vec<Id>>,
}

impl Note {
    pub fn read(v: &Value) -> Option<Note> {
        Some(Note {
            id: id_of(v, "id")?,
            task: id_of(v, "item_id"),
            project: id_of(v, "project_id"),
            text: text(v, "content").to_owned(),
            by: id_of(v, "posted_uid"),
            at: moment(v, "posted_at"),
            file: v.get("file_attachment").and_then(Attachment::read),
            told: ids(v, "uids_to_notify"),
            reactions: v
                .get("reactions")
                .and_then(Value::as_object)
                .into_iter()
                .flatten()
                .map(|(sign, who)| (sign.clone(), who.as_array().into_iter().flatten().filter_map(as_id).collect::<Vec<_>>()))
                .filter(|(_, who)| !who.is_empty())
                .collect(),
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Remind {
    /// So many minutes before the task's time.
    Before(i64),
    At(Due),
    /// By place: rings on phones only.
    Place(Spot),
}

/// Where a reminder rings.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Spot {
    pub name: String,
    /// As Todoist has them, so that nothing is rounded.
    pub lat: String,
    pub long: String,
    /// On leaving it rather than on arriving.
    pub leaving: bool,
    /// In metres.
    pub radius: i64,
}

impl Spot {
    pub fn read(v: &Value) -> Spot {
        // (Degrees come as text, and as figures from some clients.)
        let degrees = |key: &str| match v.get(key) {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Number(n)) => n.to_string(),
            _ => String::new(),
        };
        Spot { name: text(v, "name").to_owned(), lat: degrees("loc_lat"), long: degrees("loc_long"), leaving: text(v, "loc_trigger") == "on_leave", radius: number(v, "radius").unwrap_or(100) }
    }

    pub fn json(&self) -> Value {
        json!({ "name": self.name, "loc_lat": self.lat, "loc_long": self.long, "loc_trigger": if self.leaving { "on_leave" } else { "on_enter" }, "radius": self.radius })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Reminder {
    pub id: Id,
    pub task: Id,
    pub who: Option<Id>,
    pub when: Remind,
}

impl Reminder {
    pub fn read(v: &Value) -> Option<Reminder> {
        let when = match text(v, "type") {
            "relative" => Remind::Before(number(v, "minute_offset").unwrap_or(0)),
            "absolute" => Remind::At(v.get("due").and_then(Due::read)?),
            "location" => Remind::Place(Spot::read(v)),
            _ => return None,
        };
        Some(Reminder { id: id_of(v, "id")?, task: id_of(v, "item_id")?, who: id_of(v, "notify_uid"), when })
    }
}

/// How a place is laid out and sorted, as Todoist keeps it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ViewOption {
    pub sorted_by: Option<String>,
    pub descending: bool,
    pub grouped_by: Option<String>,
    pub filtered_by: Option<String>,
    pub show_completed: bool,
    pub mode: Option<String>,
    /// A query about deadlines alone.
    pub deadline: Option<String>,
    pub calendar: Calendar,
    /// The table's columns: the names in their order, those that are
    /// hidden, and widths.
    pub columns: Columns,
}

/// How the calendar shows a place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Calendar {
    pub month: bool,
    /// 1, 3 or 7.
    pub days: u8,
    pub color: Tint,
}

impl Default for Calendar {
    fn default() -> Self {
        Calendar { month: false, days: 7, color: Tint::Priority }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tint {
    Priority,
    Label,
    Project,
}

impl Tint {
    pub const ALL: [Tint; 3] = [Tint::Priority, Tint::Label, Tint::Project];

    /// As a command of the app names it.
    pub fn word(self) -> &'static str {
        match self {
            Tint::Priority => "priority",
            Tint::Label => "label",
            Tint::Project => "project",
        }
    }
}

impl Calendar {
    pub fn read(v: &Value) -> Calendar {
        let mut c = Calendar { month: text(v, "layout").eq_ignore_ascii_case("month"), ..Calendar::default() };
        if let Some(n) = number(v, "visible_day_count").filter(|n| matches!(n, 1 | 3 | 7)) {
            c.days = n as u8;
        }
        c.color = match text(v, "color").to_uppercase().as_str() {
            "LABEL" => Tint::Label,
            "PROJECT" => Tint::Project,
            _ => Tint::Priority,
        };
        c
    }

    pub fn json(self) -> Value {
        let color = match self.color {
            Tint::Priority => "PRIORITY",
            Tint::Label => "LABEL",
            Tint::Project => "PROJECT",
        };
        json!({ "layout": if self.month { "MONTH" } else { "WEEK" }, "visible_day_count": self.days, "color": color })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Columns {
    pub order: Vec<String>,
    pub hidden: BTreeSet<String>,
    /// Said to show, for one that doesn't unless it is asked for.
    pub shown: BTreeSet<String>,
    pub widths: BTreeMap<String, i64>,
}

impl Columns {
    /// A patch, as Todoist takes them: null takes a width away.
    pub fn take(&mut self, v: &Value) {
        if v.is_null() {
            *self = Columns::default();
        }
        let new = Columns::read(v);
        if v.get("order").is_some() {
            self.order = new.order;
        }
        for (name, p) in v.get("properties").and_then(Value::as_object).into_iter().flatten() {
            if p.get("is_hidden").is_some() || p.is_null() {
                self.hidden.retain(|h| h != name);
                self.shown.retain(|h| h != name);
            }
            if p.get("width").is_some() || p.is_null() {
                self.widths.remove(name);
            }
        }
        self.hidden.extend(new.hidden);
        self.shown.extend(new.shown);
        self.widths.extend(new.widths);
    }

    /// All of it, as Todoist takes it.
    pub fn json(&self) -> Value {
        let mut of = serde_json::Map::new();
        for name in self.hidden.iter().chain(&self.shown).chain(self.widths.keys()) {
            of.insert(name.clone(), self.one(name));
        }
        json!({ "order": self.order, "properties": of })
    }

    /// The patch that makes these of `was`.
    pub fn from(&self, was: &Columns) -> Value {
        let mut v = self.json();
        for name in was.hidden.iter().chain(&was.shown).chain(was.widths.keys()) {
            if v["properties"].get(name).is_none() {
                v["properties"][name] = Value::Null;
            }
        }
        v
    }

    fn one(&self, name: &str) -> Value {
        let hidden = if self.hidden.iter().any(|h| h == name) { Some(true) } else { self.shown.iter().any(|h| h == name).then_some(false) };
        json!({ "is_hidden": hidden, "width": self.widths.get(name) })
    }

    /// The patch that takes `patch` back.
    pub fn back(&self, patch: &Value) -> Value {
        if patch.is_null() {
            return self.json();
        }
        let mut out = json!({});
        if patch.get("order").is_some() {
            out["order"] = if self.order.is_empty() { Value::Null } else { json!(self.order) };
        }
        for (name, p) in patch.get("properties").and_then(Value::as_object).into_iter().flatten() {
            let mut was = self.one(name);
            if let (Some(was), Some(p)) = (was.as_object_mut(), p.as_object()) {
                was.retain(|k, _| p.contains_key(k));
            }
            out["properties"][name] = was;
        }
        out
    }

    fn read(v: &Value) -> Columns {
        let mut c = Columns { order: v.get("order").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect(), ..Columns::default() };
        for (name, p) in v.get("properties").and_then(Value::as_object).into_iter().flatten() {
            match p.get("is_hidden").and_then(Value::as_bool) {
                Some(true) => drop(c.hidden.insert(name.clone())),
                Some(false) => drop(c.shown.insert(name.clone())),
                None => {}
            }
            if let Some(w) = number(p, "width").filter(|w| *w > 0) {
                c.widths.insert(name.clone(), w);
            }
        }
        c
    }
}

impl ViewOption {
    pub fn read(v: &Value) -> ViewOption {
        let said = |key: &str| owned(v, key).map(|s| s.to_lowercase());
        ViewOption {
            sorted_by: said("sorted_by"),
            descending: said("sort_order").as_deref() == Some("desc"),
            grouped_by: said("grouped_by"),
            filtered_by: owned(v, "filtered_by"),
            show_completed: yes(v, "show_completed_tasks"),
            mode: said("view_mode"),
            deadline: owned(v, "deadline"),
            calendar: v.get("calendar_settings").map(Calendar::read).unwrap_or_default(),
            columns: v.get("property_settings").map(Columns::read).unwrap_or_default(),
        }
    }

    /// All of it, as Todoist takes it.
    pub fn json(&self) -> Value {
        let mut v = json!({
            "sorted_by": self.sorted_by, "sort_order": if self.descending { "desc" } else { "asc" }, "grouped_by": self.grouped_by, "filtered_by": self.filtered_by,
            "show_completed_tasks": self.show_completed, "view_mode": self.mode.as_deref().unwrap_or("list"), "deadline": self.deadline, "calendar_settings": self.calendar.json()
        });
        if self.columns != Columns::default() {
            v["property_settings"] = self.columns.json();
        }
        v
    }

    /// The name one is kept under: the place's kind, and which one.
    pub fn name(kind: &str, object: Option<&str>) -> String {
        match object {
            Some(o) if !o.is_empty() => format!("{}:{o}", kind.to_lowercase()),
            _ => kind.to_lowercase(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Person {
    pub id: Id,
    pub name: String,
    pub email: String,
    /// The name of their picture at Todoist's.
    pub image: Option<String>,
}

impl Person {
    pub fn read(v: &Value) -> Option<Person> {
        Some(Person {
            id: id_of(v, "id").or_else(|| id_of(v, "user_id"))?,
            name: text(v, "full_name").to_owned(),
            email: owned(v, "email").or_else(|| owned(v, "user_email")).unwrap_or_default(),
            image: owned(v, "image_id"),
        })
    }

    /// What stands for them where there is no picture.
    pub fn letter(&self) -> String {
        let name = if self.name.trim().is_empty() { &self.email } else { &self.name };
        name.trim().chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_else(|| "?".into())
    }
}

/// What a person tells the others about themselves.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Status {
    pub message: String,
    pub emoji: String,
    pub until: Option<Timestamp>,
    /// Notifications of what others do wait; reminders still come.
    pub quiet: bool,
    /// Days don't count for the goals.
    pub away: bool,
}

impl Status {
    pub fn read(v: &Value) -> Option<Status> {
        v.as_object()?;
        let effect = |key: &str| v.pointer(&format!("/effects/{key}")).is_some_and(|e| e.is_object());
        let s = Status {
            message: text(v, "message").to_owned(),
            emoji: text(v, "emoji").to_owned(),
            until: moment(v, "active_until"),
            quiet: effect("pause_notifications"),
            away: effect("pause_activity"),
        };
        (!s.message.is_empty() || !s.emoji.is_empty()).then_some(s)
    }

    pub fn json(&self) -> Value {
        let said = |s: &str| if s.is_empty() { Value::Null } else { json!(s) };
        let effect = |on: bool| if on { json!({}) } else { Value::Null };
        json!({
            "message": said(&self.message), "emoji": said(&self.emoji), "active_until": self.until.map(|t| t.strftime("%Y-%m-%dT%H:%M:%SZ").to_string()),
            "effects": { "pause_notifications": effect(self.quiet), "pause_activity": effect(self.away) }
        })
    }

    /// Whether it holds at this moment.
    pub fn now(&self, at: Timestamp) -> bool {
        self.until.is_none_or(|u| u > at)
    }
}

/// Who is signed in, and the settings of theirs the app follows.
#[derive(Debug, Clone, PartialEq)]
pub struct User {
    pub id: Id,
    pub name: String,
    pub email: String,
    pub inbox: Option<Id>,
    /// Weekdays from 1 (Monday) to 7.
    pub week_start: i8,
    pub next_week: i8,
    pub weekend: i8,
    pub month_first: bool,
    /// Minutes before a task's time that Todoist reminds by itself; -1
    /// for not at all.
    pub auto_reminder: i64,
    pub lang: String,
    pub start_page: String,
    pub image: Option<String>,
    pub status: Option<Status>,
    /// Todoist celebrates a goal that is reached, and measures them.
    pub celebrates: bool,
}

impl Default for User {
    fn default() -> Self {
        User {
            id: Id::default(),
            name: String::new(),
            email: String::new(),
            inbox: None,
            week_start: 1,
            next_week: 1,
            weekend: 6,
            month_first: false,
            auto_reminder: 0,
            lang: "en".into(),
            start_page: "today".into(),
            image: None,
            status: None,
            celebrates: false,
        }
    }
}

impl User {
    pub fn read(v: &Value) -> Option<User> {
        let day = |key: &str, otherwise: i8| number(v, key).filter(|n| (1..=7).contains(n)).map_or(otherwise, |n| n as i8);
        Some(User {
            id: id_of(v, "id")?,
            name: text(v, "full_name").to_owned(),
            email: text(v, "email").to_owned(),
            inbox: id_of(v, "inbox_project_id"),
            week_start: day("start_day", 1),
            next_week: day("next_week", 1),
            weekend: day("weekend_start_day", 6),
            month_first: number(v, "date_format") == Some(1),
            auto_reminder: number(v, "auto_reminder").unwrap_or(0),
            lang: owned(v, "dateist_lang").or_else(|| owned(v, "lang")).map_or_else(|| "en".into(), |l| l.get(..2).unwrap_or("en").to_lowercase()),
            start_page: owned(v, "start_page").unwrap_or_else(|| "today".into()),
            image: owned(v, "image_id"),
            status: v.get("status").and_then(Status::read),
            celebrates: yes(v, "is_celebrations_enabled") && !yes(&v["features"], "karma_disabled"),
        })
    }
}

/// What the plan allows. A limit Todoist doesn't send isn't one.
#[derive(Debug, Clone, PartialEq)]
pub struct Limits {
    pub plan: String,
    pub projects: i64,
    pub sections: i64,
    pub tasks: i64,
    pub labels: i64,
    pub reminders: bool,
    pub reminders_at_due: bool,
    pub deadlines: bool,
    pub durations: bool,
    pub comments: bool,
    pub uploads: bool,
    pub upload_mb: i64,
    pub filters: i64,
    pub team_filters: i64,
    pub calendar: bool,
    pub table: bool,
    pub icons: bool,
    pub activity: bool,
    /// Days back the activity goes.
    pub activity_days: i64,
    pub templates: bool,
    pub backups: bool,
    pub mail: bool,
    pub places: i64,
    pub trends: bool,
    pub people: i64,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            plan: String::new(),
            projects: i64::MAX,
            sections: i64::MAX,
            tasks: i64::MAX,
            labels: i64::MAX,
            reminders: true,
            reminders_at_due: true,
            deadlines: true,
            durations: true,
            comments: true,
            uploads: true,
            upload_mb: i64::MAX,
            filters: i64::MAX,
            team_filters: i64::MAX,
            calendar: true,
            table: true,
            icons: true,
            activity: true,
            activity_days: i64::MAX,
            templates: true,
            backups: true,
            mail: true,
            places: i64::MAX,
            trends: true,
            people: i64::MAX,
        }
    }
}

impl Limits {
    pub fn read(v: &Value) -> Limits {
        let v = v.get("current").unwrap_or(v);
        let most = |key: &str| number(v, key).filter(|n| *n >= 0).unwrap_or(i64::MAX);
        let may = |key: &str| v.get(key).and_then(Value::as_bool).unwrap_or(true);
        Limits {
            plan: text(v, "plan_name").to_owned(),
            projects: most("max_projects"),
            sections: most("max_sections"),
            tasks: most("max_tasks"),
            labels: most("max_labels"),
            reminders: may("reminders"),
            reminders_at_due: may("reminders_at_due"),
            deadlines: may("deadlines"),
            durations: may("durations"),
            comments: may("comments"),
            uploads: may("uploads"),
            upload_mb: most("upload_limit_mb"),
            filters: if may("filters") { most("max_filters") } else { 0 },
            team_filters: if may("workspace_filters") { most("max_workspace_filters") } else { 0 },
            calendar: may("calendar_layout"),
            table: may("table_layout"),
            icons: may("project_icons"),
            activity: may("activity_log"),
            activity_days: most("activity_log_limit"),
            templates: may("templates"),
            backups: may("automatic_backups"),
            mail: may("email_forwarding"),
            places: most("max_reminders_location"),
            trends: may("weekly_trends"),
            people: most("max_collaborators"),
        }
    }

    pub fn plan_name(&self) -> &'static str {
        match self.plan.to_lowercase().as_str() {
            "free" | "beginner" | "free_new" | "free_old" => "Beginner",
            p if p.contains("business") || p.contains("team") => "Business",
            "" => "",
            _ => "Pro",
        }
    }
}

/// Everything there is to show: what Todoist said, or that with this
/// computer's own changes on top ([`crate::Book`] has both). A copy costs
/// little, since the objects themselves are shared.
#[derive(Debug, Clone, Default)]
pub struct World {
    pub user: User,
    pub limits: Limits,
    /// Completing a repeating task brings its subtasks back.
    pub reset_subtasks: bool,
    pub tasks: HashMap<Id, Arc<Task>>,
    pub done: HashMap<Id, Arc<Task>>,
    pub projects: HashMap<Id, Arc<Project>>,
    pub sections: HashMap<Id, Arc<Section>>,
    pub labels: HashMap<Id, Arc<Label>>,
    pub notes: HashMap<Id, Arc<Note>>,
    pub reminders: HashMap<Id, Arc<Reminder>>,
    pub people: HashMap<Id, Arc<Person>>,
    /// Those of the workspaces, whether or not a project is shared.
    pub team: HashMap<Id, Arc<(Id, Person)>>,
    /// Who is in which shared project, under "project:person".
    pub members: HashMap<Id, Arc<Member>>,
    pub workspaces: HashMap<Id, Arc<Workspace>>,
    pub folders: HashMap<Id, Arc<Folder>>,
    /// The person's own, and the teams'.
    pub filters: HashMap<Id, Arc<Filter>>,
    pub notices: HashMap<Id, Arc<Notice>>,
    /// Places reminders were set for before: a name and degrees.
    pub spots: HashMap<Id, Arc<Spot>>,
    /// Where a task stands in Today when that is sorted by hand.
    pub day_keys: HashMap<Id, String>,
    /// How many completed subtasks a task has, by Todoist's count: a
    /// sync's answer has the open ones only.
    pub done_under: HashMap<Id, usize>,
    pub views: HashMap<Id, Arc<ViewOption>>,
}

/// Sorted as Todoist sorts siblings: by their keys, and by number for an
/// account that has no keys yet.
pub fn by_key<'a>(a: (&'a Option<String>, i64), b: (&'a Option<String>, i64)) -> std::cmp::Ordering {
    match (a.0, b.0) {
        (Some(x), Some(y)) => x.cmp(y),
        _ => a.1.cmp(&b.1),
    }
}

impl World {
    pub fn inbox(&self) -> Option<&Id> {
        self.user.inbox.as_ref().or_else(|| self.projects.values().find(|p| p.inbox).map(|p| &p.id))
    }

    /// The tasks right under this one, in order.
    pub fn children(&self, of: &str) -> Vec<Arc<Task>> {
        let mut found: Vec<_> = self.tasks.values().filter(|t| t.parent.as_deref() == Some(of)).cloned().collect();
        found.sort_by(|a, b| by_key((&a.key, a.order), (&b.key, b.order)).then_with(|| a.id.cmp(&b.id)));
        found
    }

    /// The tasks at the top of a project's section (or of the project,
    /// outside its sections), in order.
    pub fn roots(&self, project: &str, section: Option<&str>) -> Vec<Arc<Task>> {
        let mut found: Vec<_> = self.tasks.values().filter(|t| t.parent.is_none() && *t.project == *project && t.section.as_deref() == section).cloned().collect();
        found.sort_by(|a, b| by_key((&a.key, a.order), (&b.key, b.order)).then_with(|| a.id.cmp(&b.id)));
        found
    }

    /// The tasks that stand beside this one, itself among them.
    pub fn siblings(&self, task: &Task) -> Vec<Arc<Task>> {
        match &task.parent {
            Some(p) => self.children(p),
            None => self.roots(&task.project, task.section.as_deref()),
        }
    }

    /// Everything under a task, at any depth.
    pub fn under(&self, id: &str) -> Vec<Id> {
        let mut all: Vec<Id> = Vec::new();
        let mut next: Vec<Id> = vec![id.into()];
        while let Some(of) = next.pop() {
            for t in self.tasks.values().filter(|t| t.parent.as_ref() == Some(&of)) {
                if !all.contains(&t.id) {
                    all.push(t.id.clone());
                    next.push(t.id.clone());
                }
            }
        }
        all
    }

    pub fn sections_of(&self, project: &str) -> Vec<Arc<Section>> {
        let mut found: Vec<_> = self.sections.values().filter(|s| *s.project == *project && !s.archived).cloned().collect();
        found.sort_by(|a, b| by_key((&a.key, a.order), (&b.key, b.order)).then_with(|| a.id.cmp(&b.id)));
        found
    }

    /// The projects right under this one (or at the top), in order. The
    /// Inbox and archived ones aren't among them.
    pub fn projects_under(&self, parent: Option<&str>) -> Vec<Arc<Project>> {
        let top = |p: &Project| p.parent.as_ref().is_none_or(|q| self.projects.get(q).is_none_or(|q| q.archived));
        let mut found: Vec<_> =
            self.projects.values().filter(|p| !p.archived && !p.inbox && p.workspace.is_none() && if parent.is_none() { top(p) } else { p.parent.as_deref() == parent }).cloned().collect();
        found.sort_by(|a, b| by_key((&a.key, a.order), (&b.key, b.order)).then_with(|| a.id.cmp(&b.id)));
        found
    }

    /// Every project that is shown, a parent before its own, with how deep
    /// each stands.
    pub fn project_tree(&self) -> Vec<(Arc<Project>, usize)> {
        fn walk(w: &World, parent: Option<&str>, depth: usize, out: &mut Vec<(Arc<Project>, usize)>) {
            for p in w.projects_under(parent) {
                let id = p.id.clone();
                out.push((p, depth));
                if depth < 8 {
                    walk(w, Some(&id), depth + 1, out);
                }
            }
        }
        let mut out = Vec::new();
        walk(self, None, 0, &mut out);
        out
    }

    pub fn labels_in_order(&self) -> Vec<Arc<Label>> {
        let mut found: Vec<_> = self.labels.values().cloned().collect();
        found.sort_by(|a, b| by_key((&a.key, a.order), (&b.key, b.order)).then_with(|| a.name.cmp(&b.name)));
        found
    }

    /// The filters of this person, or those of a workspace.
    pub fn filters_in_order(&self, workspace: Option<&str>) -> Vec<Arc<Filter>> {
        let mut found: Vec<_> = self.filters.values().filter(|f| f.workspace.as_deref() == workspace).cloned().collect();
        found.sort_by(|a, b| by_key((&a.key, a.order), (&b.key, b.order)).then_with(|| a.name.cmp(&b.name)));
        found
    }

    /// Labels that tasks have and that aren't among this person's own:
    /// they came with a shared project.
    pub fn shared_labels(&self) -> Vec<String> {
        let own: std::collections::HashSet<&str> = self.labels.values().map(|l| l.name.as_str()).collect();
        let mut found: Vec<String> = self.tasks.values().filter(|t| self.listed(t)).flat_map(|t| t.labels.iter()).filter(|l| !own.contains(l.as_str())).cloned().collect();
        found.sort();
        found.dedup();
        found
    }

    pub fn workspaces_in_order(&self) -> Vec<Arc<Workspace>> {
        let mut found: Vec<_> = self.workspaces.values().cloned().collect();
        found.sort_by(|a, b| crate::when::fold(&a.name).cmp(&crate::when::fold(&b.name)).then_with(|| a.id.cmp(&b.id)));
        found
    }

    pub fn folders_in(&self, workspace: &str) -> Vec<Arc<Folder>> {
        let mut found: Vec<_> = self.folders.values().filter(|f| *f.workspace == *workspace).cloned().collect();
        found.sort_by(|a, b| by_key((&a.key, a.order), (&b.key, b.order)).then_with(|| a.name.cmp(&b.name)));
        found
    }

    /// A workspace's projects in one of its folders, or outside them.
    pub fn projects_in(&self, workspace: &str, folder: Option<&str>) -> Vec<Arc<Project>> {
        let mut found: Vec<_> =
            self.projects.values().filter(|p| !p.archived && p.workspace.as_deref() == Some(workspace) && p.folder.as_deref().filter(|f| self.folders.contains_key(*f)) == folder).cloned().collect();
        found.sort_by(|a, b| by_key((&a.key, a.order), (&b.key, b.order)).then_with(|| a.id.cmp(&b.id)));
        found
    }

    /// Somebody by their ID: this person, someone they share with, or
    /// someone of their team.
    pub fn person(&self, id: &str) -> Option<Person> {
        if *self.user.id == *id {
            let u = &self.user;
            return Some(Person { id: u.id.clone(), name: u.name.clone(), email: u.email.clone(), image: u.image.clone() });
        }
        self.people.get(id).map(|p| (**p).clone()).or_else(|| self.team.values().find(|t| *t.1.id == *id).map(|t| t.1.clone()))
    }

    /// Who is in a project, this person first and then by name. Those who
    /// haven't answered an invitation come last.
    pub fn members_of(&self, project: &str) -> Vec<(Person, Arc<Member>)> {
        let mut found: Vec<_> = self.members.values().filter(|m| *m.project == *project).filter_map(|m| Some((self.person(&m.person)?, m.clone()))).collect();
        found.sort_by(|(a, m), (b, n)| (m.invited, a.id != self.user.id, crate::when::fold(&a.name), &a.id).cmp(&(n.invited, b.id != self.user.id, crate::when::fold(&b.name), &b.id)));
        found
    }

    /// Whom a project's task can be given to.
    pub fn assignable(&self, project: &str) -> Vec<Person> {
        let mut all: Vec<Person> = self.members_of(project).into_iter().filter(|(_, m)| !m.invited).map(|(p, _)| p).collect();
        if !all.iter().any(|p| p.id == self.user.id)
            && let Some(me) = self.person(&self.user.id)
        {
            all.insert(0, me);
        }
        all
    }

    /// Whether anything here is shared with anybody.
    pub fn shares(&self) -> bool {
        !self.members.is_empty() || !self.workspaces.is_empty() || self.projects.values().any(|p| p.shared && !p.archived)
    }

    /// Notifications, unread first and the newest on top.
    pub fn notices_in_order(&self) -> Vec<Arc<Notice>> {
        let mut found: Vec<_> = self.notices.values().filter(|n| n.known()).cloned().collect();
        found.sort_by(|a, b| b.unread.cmp(&a.unread).then_with(|| b.at.cmp(&a.at)).then_with(|| a.id.cmp(&b.id)));
        found
    }

    pub fn unread(&self) -> usize {
        self.notices.values().filter(|n| n.known() && n.unread).count()
    }

    /// The limits that hold for a project: its workspace's own, or this
    /// person's.
    pub fn limits_of(&self, project: &str) -> &Limits {
        self.projects.get(project).and_then(|p| p.workspace.as_ref()).and_then(|w| self.workspaces.get(w)).map_or(&self.limits, |w| &w.limits)
    }

    pub fn label(&self, name: &str) -> Option<&Arc<Label>> {
        self.labels.values().find(|l| l.name == name)
    }

    pub fn notes_of(&self, task: &str) -> Vec<Arc<Note>> {
        let mut found: Vec<_> = self.notes.values().filter(|n| n.task.as_deref() == Some(task)).cloned().collect();
        found.sort_by(|a, b| a.at.cmp(&b.at).then_with(|| a.id.cmp(&b.id)));
        found
    }

    /// The comments on a project itself, the oldest first.
    pub fn notes_on(&self, project: &str) -> Vec<Arc<Note>> {
        let mut found: Vec<_> = self.notes.values().filter(|n| n.task.is_none() && n.project.as_deref() == Some(project)).cloned().collect();
        found.sort_by(|a, b| a.at.cmp(&b.at).then_with(|| a.id.cmp(&b.id)));
        found
    }

    pub fn reminders_of(&self, task: &str) -> Vec<Arc<Reminder>> {
        let mut found: Vec<_> = self.reminders.values().filter(|r| &*r.task == task).cloned().collect();
        found.sort_by_key(|r| match &r.when {
            Remind::Before(m) => (0, *m, String::new()),
            Remind::At(d) => (1, 0, d.at.as_ref().map(At::date).unwrap_or_default()),
            Remind::Place(p) => (2, 0, p.name.clone()),
        });
        found
    }

    /// Whether a task can be seen in lists: it isn't completed, and its
    /// project isn't archived.
    pub fn listed(&self, t: &Task) -> bool {
        !t.checked && self.in_use(t)
    }

    /// Whether a task's project isn't archived. Lists that show completed
    /// tasks ask this of those.
    pub fn in_use(&self, t: &Task) -> bool {
        self.projects.get(&t.project).is_none_or(|p| !p.archived)
    }

    /// Whether a task in a list of days is this person's to do: not given
    /// to someone else.
    pub fn mine(&self, t: &Task) -> bool {
        t.responsible.as_ref().is_none_or(|r| *r == self.user.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The three kinds of date are read and written back as Todoist's
    /// documentation has them, and a repeat goes as its words.
    #[test]
    fn dates_are_read_and_said_as_todoist_does() {
        let due = |v: Value| Due::read(&v).unwrap();
        let day = due(json!({"date": "2026-12-25", "timezone": null, "string": "25 dec", "lang": "nl", "is_recurring": false}));
        assert_eq!(day.json(), json!({"date": "2026-12-25"}));
        let local = due(json!({"date": "2026-12-25T09:30:00.000000", "timezone": null, "string": "x", "lang": "en", "is_recurring": false}));
        assert_eq!(local.json(), json!({"date": "2026-12-25T09:30:00"}));
        let fixed = due(json!({"date": "2026-12-25T08:30:00.000000Z", "timezone": "Europe/Amsterdam", "string": "x", "lang": "en", "is_recurring": false}));
        assert_eq!(fixed.json(), json!({"date": "2026-12-25T08:30:00Z", "timezone": "Europe/Amsterdam"}));
        let tz = TimeZone::get("Europe/Amsterdam").unwrap();
        assert_eq!(fixed.time(&tz).unwrap().to_string(), "09:30:00");
        let repeat = Due::repeat("every fri", "en");
        assert_eq!(repeat.json(), json!({"string": "every fri", "lang": "en", "~recurring": true}));
        assert!(Due::read(&repeat.json()).unwrap().recurring);
        // One we can't read stays a date in words, and nothing breaks.
        assert_eq!(Due::read(&json!({"date": "soon", "string": "soon"})).unwrap().at, None);
        assert_eq!(Due::read(&Value::Null), None);
    }

    /// An object with a field missing, null or of another type is still
    /// shown with what it does have.
    #[test]
    fn an_odd_object_is_read_as_far_as_it_goes() {
        let t = Task::read(&json!({"id": 12, "content": "Call", "priority": 9, "due": "x", "labels": [1, "a"], "section_id": null, "is_collapsed": 1})).unwrap();
        assert_eq!((&*t.id, t.title.as_str(), t.p(), t.labels.len(), t.collapsed), ("12", "Call", 1, 1, true));
        assert!(Task::read(&json!({"content": "no id"})).is_none());
    }
}
