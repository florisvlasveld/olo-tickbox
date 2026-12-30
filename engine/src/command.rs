//! Todoist's commands, and what each does to the copy on this computer.
//! A change the person makes is one or more commands: they are written to
//! the queue, applied on top of what Todoist last said ([`apply`]), and
//! sent by the sync as they stand.

use std::sync::Arc;

use jiff::Timestamp;
use serde_json::{Map, Value, json};

use crate::model::{
    Attachment, Due, Duration, Filter, Folder, Id, Label, Member, Note, Person, Project, Remind, Reminder, Section, Spot, Status, Task, ViewOption, World, id_of, ids, number, text, yes,
};

/// Commands the write guard lets out. One that isn't here is refused
/// before it reaches the network.
pub const KNOWN: &[&str] = &[
    "item_add",
    "item_update",
    "item_move",
    "item_reorder",
    "item_delete",
    "item_complete",
    "item_uncomplete",
    "item_close",
    "item_update_date_complete",
    "user_item_order_update",
    "project_add",
    "project_update",
    "project_move",
    "project_reorder",
    "project_archive",
    "project_unarchive",
    "project_delete",
    "section_add",
    "section_update",
    "section_move",
    "section_reorder",
    "section_archive",
    "section_unarchive",
    "section_delete",
    "label_add",
    "label_update",
    "label_update_orders",
    "label_delete",
    "note_add",
    "note_update",
    "note_delete",
    "reminder_add",
    "reminder_update",
    "reminder_delete",
    "view_options_set",
    "view_options_delete",
    "project_view_options_defaults_set",
    "user_update",
    "user_settings_update",
    "update_goals",
    "filter_add",
    "filter_update",
    "filter_update_orders",
    "filter_delete",
    "workspace_filter_add",
    "workspace_filter_update",
    "workspace_filter_update_orders",
    "workspace_filter_delete",
    "label_rename",
    "label_delete_occurrences",
    "folder_add",
    "folder_update",
    "folder_delete",
    "workspace_update",
    "project_move_to_workspace",
    "project_move_to_personal",
    "project_change_role",
    "project_leave",
    "share_project",
    "delete_collaborator",
    "accept_invitation",
    "reject_invitation",
    "biz_accept_invitation",
    "biz_reject_invitation",
    "live_notifications_mark_read",
    "live_notifications_mark_unread",
    "live_notifications_mark_read_all",
    "note_reaction_add",
    "note_reaction_remove",
];

#[derive(Debug, Clone, PartialEq)]
pub struct Command {
    pub uuid: String,
    pub kind: String,
    pub args: Value,
    pub temp_id: Option<String>,
}

pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

impl Command {
    pub fn new(kind: &str, args: Value) -> Command {
        debug_assert!(KNOWN.contains(&kind), "{kind}");
        Command { uuid: new_id(), kind: kind.into(), args, temp_id: None }
    }

    /// Whether it changes only how something is looked at: its layout,
    /// order, groups, columns and what of it shows.
    pub fn is_look(&self) -> bool {
        match self.kind.as_str() {
            "view_options_set" | "view_options_delete" => true,
            "project_update" => self.args.as_object().is_some_and(|a| a.keys().all(|k| k == "id" || k == "view_style")),
            _ => false,
        }
    }

    /// One that makes a new thing, under an ID of ours until Todoist gives
    /// its own.
    pub fn making(kind: &str, temp_id: &str, args: Value) -> Command {
        Command { temp_id: Some(temp_id.into()), ..Command::new(kind, args) }
    }

    /// The thing it is about: its ID, or the temporary one it makes.
    pub fn about(&self) -> Option<Id> {
        self.temp_id.as_deref().map(Id::from).or_else(|| id_of(&self.args, "id")).or_else(|| id_of(&self.args, "item_id"))
    }

    /// Whether an ID stands anywhere in what it says.
    pub fn names(&self, id: &str) -> bool {
        fn within(v: &Value, id: &str) -> bool {
            match v {
                Value::String(s) => s == id,
                Value::Array(a) => a.iter().any(|v| within(v, id)),
                Value::Object(m) => m.iter().any(|(k, v)| k == id || within(v, id)),
                _ => false,
            }
        }
        within(&self.args, id)
    }

    /// Every place that names `old` names `new` from now on: a thing got
    /// its real ID while commands about it were still waiting.
    pub fn rename(&mut self, old: &str, new: &str) -> bool {
        fn within(v: &mut Value, old: &str, new: &str) -> bool {
            match v {
                Value::String(s) if s == old => {
                    *s = new.into();
                    true
                }
                Value::Array(a) => a.iter_mut().fold(false, |any, v| within(v, old, new) | any),
                Value::Object(m) => {
                    let mut any = false;
                    if let Some(v) = m.remove(old) {
                        m.insert(new.into(), v);
                        any = true;
                    }
                    m.values_mut().fold(any, |any, v| within(v, old, new) | any)
                }
                _ => false,
            }
        }
        within(&mut self.args, old, new)
    }

    /// Every ID of ours it names that has a real one by now, as `real`
    /// knows them, becomes that.
    pub fn resolve(&mut self, real: &mut dyn FnMut(&str) -> Option<String>) {
        fn within(v: &mut Value, real: &mut dyn FnMut(&str) -> Option<String>) {
            match v {
                // (Ours are UUIDs: 36 letters with dashes.)
                Value::String(s) if s.len() == 36 && s.as_bytes()[8] == b'-' => {
                    if let Some(r) = real(s) {
                        *s = r;
                    }
                }
                Value::Array(a) => a.iter_mut().for_each(|v| within(v, real)),
                Value::Object(m) => {
                    for k in m.keys().filter(|k| k.len() == 36 && k.as_bytes()[8] == b'-').cloned().collect::<Vec<_>>() {
                        if let Some(r) = real(&k)
                            && let Some(v) = m.remove(&k)
                        {
                            m.insert(r, v);
                        }
                    }
                    m.values_mut().for_each(|v| within(v, real));
                }
                _ => {}
            }
        }
        within(&mut self.args, real);
    }

    /// As it is sent. Keys that begin with "~" are ours: the labels to add
    /// and to take away become the whole list Todoist wants, from what it
    /// last said (`base`), so that a label another device added meanwhile
    /// stays.
    pub fn wire(&self, base: &World) -> Value {
        fn clean(v: &Value) -> Value {
            match v {
                Value::Object(m) => Value::Object(m.iter().filter(|(k, _)| !k.starts_with('~')).map(|(k, v)| (k.clone(), clean(v))).collect()),
                Value::Array(a) => Value::Array(a.iter().map(clean).collect()),
                other => other.clone(),
            }
        }
        let mut args = clean(&self.args);
        if self.kind == "item_update"
            && let Some(id) = id_of(&self.args, "id")
            && (self.args.get("~label+").is_some() || self.args.get("~label-").is_some())
        {
            let mut labels = base.tasks.get(&id).map(|t| t.labels.clone()).unwrap_or_default();
            change_labels(&mut labels, &self.args);
            args["labels"] = json!(labels);
        }
        if self.kind.starts_with("view_options_") || self.kind == "project_view_options_defaults_set" {
            // (Todoist takes these in capitals alone, whatever its
            // documentation shows.)
            for key in ["view_type", "view_mode", "grouped_by", "sorted_by", "sort_order"] {
                if let Some(s) = args.get(key).and_then(Value::as_str).map(str::to_uppercase) {
                    args[key] = json!(s);
                }
            }
        }
        let mut m = json!({ "type": self.kind, "uuid": self.uuid, "args": args });
        if let Some(t) = &self.temp_id {
            m["temp_id"] = json!(t);
        }
        m
    }
}

fn change_labels(labels: &mut Vec<String>, args: &Value) {
    let list = |key: &str| args.get(key).and_then(Value::as_array).cloned().unwrap_or_default();
    for gone in list("~label-") {
        labels.retain(|l| Some(l.as_str()) != gone.as_str());
    }
    for new in list("~label+") {
        if let Some(new) = new.as_str()
            && !labels.iter().any(|l| l == new)
        {
            labels.push(new.into());
        }
    }
}

/// How far a command has come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Waiting,
    /// Sent, and no answer read: it goes again with the same ID, which
    /// Todoist carries out once.
    Sent,
    /// Todoist said yes. It stays on top until the changed object has come.
    Accepted,
    /// Todoist gave a final no. The person decides.
    Refused,
    /// Sent so long ago without an answer that Todoist may have forgotten
    /// it. Sending it again could do it twice, so the person is asked.
    Asked,
}

impl State {
    pub fn code(self) -> i64 {
        self as i64
    }

    pub fn from_code(n: i64) -> State {
        [State::Waiting, State::Sent, State::Accepted, State::Refused].get(n as usize).copied().unwrap_or(State::Asked)
    }
}

/// A command in the queue.
#[derive(Debug, Clone, PartialEq)]
pub struct Queued {
    pub seq: i64,
    pub command: Command,
    pub state: State,
    /// Todoist's reason, in its own words.
    pub refusal: Option<String>,
    /// When it was made, and first sent (seconds since 1970).
    pub made: i64,
    pub sent: Option<i64>,
}

impl Queued {
    pub fn shows(&self) -> bool {
        self.state != State::Refused
    }

    /// Not settled with Todoist yet.
    pub fn unsent(&self) -> bool {
        matches!(self.state, State::Waiting | State::Sent | State::Asked)
    }
}

fn note<T: Clone>(map: &mut std::collections::HashMap<Id, Arc<T>>, id: &str, change: impl FnOnce(&mut T)) {
    if let Some(it) = map.get_mut(id) {
        change(Arc::make_mut(it));
    }
}

fn set<T>(args: &Value, key: &str, read: impl FnOnce(&Value) -> T, into: &mut T) {
    if let Some(v) = args.get(key) {
        *into = read(v);
    }
}

fn said(v: &Value) -> String {
    v.as_str().unwrap_or("").to_owned()
}

fn said_or_none(v: &Value) -> Option<String> {
    v.as_str().filter(|s| !s.is_empty()).map(str::to_owned)
}

fn is_yes(v: &Value) -> bool {
    v.as_bool().unwrap_or(false)
}

fn update_task(t: &mut Task, args: &Value) {
    set(args, "content", said, &mut t.title);
    set(args, "description", said, &mut t.description);
    set(args, "priority", |v| v.as_i64().unwrap_or(1).clamp(1, 4) as u8, &mut t.priority);
    set(args, "due", Due::read, &mut t.due);
    set(args, "deadline", |v| text(v, "date").parse().ok(), &mut t.deadline);
    set(args, "duration", Duration::read, &mut t.duration);
    set(args, "is_collapsed", is_yes, &mut t.collapsed);
    set(args, "order_key", said_or_none, &mut t.key);
    set(args, "child_order", |v| v.as_i64().unwrap_or(0), &mut t.order);
    if let Some(l) = args.get("labels").and_then(Value::as_array) {
        t.labels = l.iter().filter_map(Value::as_str).map(str::to_owned).collect();
    }
    change_labels(&mut t.labels, args);
}

/// The place after the last of these, for a thing that is added or moved.
fn last<'a>(keys: impl Iterator<Item = (&'a Option<String>, i64)>) -> (Option<String>, i64) {
    let mut most: (Option<String>, i64) = (None, -1);
    let mut keyless = false;
    for (key, order) in keys {
        keyless |= key.is_none();
        if key.as_ref() > most.0.as_ref() {
            most.0 = key.clone();
        }
        most.1 = most.1.max(order);
    }
    (if keyless { None } else { crate::key::between(most.0.as_deref(), None) }, most.1 + 1)
}

fn complete(w: &mut World, id: &str, at: Timestamp) {
    let mut all = w.under(id);
    all.push(id.into());
    for id in all {
        if let Some(mut t) = w.tasks.remove(&id) {
            let task = Arc::make_mut(&mut t);
            task.checked = true;
            task.completed = Some(at);
            if let Some(p) = &task.parent {
                *w.done_under.entry(p.clone()).or_default() += 1;
            }
            w.done.insert(id, t);
        }
    }
}

fn delete_task(w: &mut World, id: &str) {
    let mut all = w.under(id);
    all.push(id.into());
    for id in &all {
        w.tasks.remove(id);
        w.done.remove(id);
        w.day_keys.remove(id);
    }
    w.notes.retain(|_, n| n.task.as_ref().is_none_or(|t| !all.contains(t)));
    w.reminders.retain(|_, r| !all.contains(&r.task));
}

/// A task goes under another project, section or task, with everything
/// that hangs under it.
fn place_task(w: &mut World, id: &str, project: Id, section: Option<Id>, parent: Option<Id>) {
    let beside: Vec<Arc<Task>> = match &parent {
        Some(p) => w.children(p),
        None => w.roots(&project, section.as_deref()),
    };
    let (key, order) = last(beside.iter().filter(|t| *t.id != *id).map(|t| (&t.key, t.order)));
    let under = w.under(id);
    note(&mut w.tasks, id, |t| {
        (t.project, t.section, t.parent) = (project.clone(), section.clone(), parent);
        (t.key, t.order) = (key, order);
    });
    for u in under {
        note(&mut w.tasks, &u, |t| (t.project, t.section) = (project.clone(), section.clone()));
    }
}

/// Whether a project goes from this person's lists when they aren't among
/// its people any more. One they made stays, whoever else leaves it, and
/// so does one that doesn't say who made it; a team's can be open to all
/// of the team.
pub(crate) fn needs_me_in_it(w: &World, project: &str) -> bool {
    w.projects.get(project).is_some_and(|p| p.workspace.is_none() && p.creator.as_ref().is_some_and(|c| *c != w.user.id))
}

/// Nothing of a project is shown any more.
pub(crate) fn leave(w: &mut World, project: &str) {
    w.projects.remove(project);
    w.sections.retain(|_, s| *s.project != *project);
    w.tasks.retain(|_, t| *t.project != *project);
    w.members.retain(|_, m| *m.project != *project);
}

/// One command, done to what is shown. A command about something that
/// isn't there (any more) does nothing: Todoist has the last word on it.
/// `at` is when it was made.
pub fn apply(w: &mut World, c: &Command, at: i64) {
    let args = &c.args;
    let id = id_of(args, "id").unwrap_or_default();
    let when = Timestamp::from_second(at).unwrap_or_default();
    let made = || -> Id { c.temp_id.as_deref().unwrap_or("").into() };
    match c.kind.as_str() {
        "item_add" => {
            let mut t = Task { id: made(), priority: 1, day_order: -1, added: Some(when), ..Task::default() };
            t.parent = id_of(args, "parent_id");
            let above = t.parent.as_ref().and_then(|p| w.tasks.get(p)).cloned();
            t.project = id_of(args, "project_id").or_else(|| above.as_ref().map(|a| a.project.clone())).or_else(|| w.inbox().cloned()).unwrap_or_default();
            t.section = id_of(args, "section_id").or_else(|| above.and_then(|a| a.section.clone()));
            let beside = w.siblings(&t);
            (t.key, t.order) = last(beside.iter().map(|t| (&t.key, t.order)));
            update_task(&mut t, args);
            t.responsible = id_of(args, "responsible_uid");
            t.assigned_by = t.responsible.as_ref().map(|_| w.user.id.clone());
            t.added_by = Some(w.user.id.clone());
            w.tasks.insert(t.id.clone(), Arc::new(t));
        }
        "item_update" => {
            let me = w.user.id.clone();
            note(&mut w.tasks, &id, |t| {
                update_task(t, args);
                if args.get("responsible_uid").is_some() {
                    t.responsible = id_of(args, "responsible_uid");
                    t.assigned_by = t.responsible.as_ref().map(|_| me);
                }
            })
        }
        "item_move" => {
            if let Some(p) = id_of(args, "parent_id") {
                if let Some(above) = w.tasks.get(&p).cloned() {
                    place_task(w, &id, above.project.clone(), above.section.clone(), Some(p));
                }
            } else if let Some(s) = id_of(args, "section_id") {
                if let Some(project) = w.sections.get(&s).map(|s| s.project.clone()) {
                    place_task(w, &id, project, Some(s), None);
                }
            } else if let Some(p) = id_of(args, "project_id") {
                place_task(w, &id, p, None, None);
            }
        }
        "item_reorder" => each(args, "items", |id, v| note(&mut w.tasks, id, |t| t.order = number(v, "child_order").unwrap_or(t.order))),
        "item_delete" => delete_task(w, &id),
        "item_complete" => complete(w, &id, when),
        "item_close" => match w.tasks.get(&id) {
            Some(t) if t.recurring() => note(&mut w.tasks, &id, |t| t.closing = true),
            Some(_) => complete(w, &id, when),
            None => {}
        },
        "item_uncomplete" => {
            // (Those above it come back too.)
            let mut next = Some(id);
            while let Some(id) = next.take() {
                if let Some(mut t) = w.done.remove(&id) {
                    let task = Arc::make_mut(&mut t);
                    task.checked = false;
                    task.completed = None;
                    if let Some(n) = task.parent.as_ref().and_then(|p| w.done_under.get_mut(p)) {
                        *n = n.saturating_sub(1);
                    }
                    next = task.parent.clone();
                    w.tasks.insert(id, t);
                }
            }
        }
        "item_update_date_complete" => note(&mut w.tasks, &id, |t| {
            if let Some(due) = args.get("due").and_then(Due::read) {
                t.due = Some(due);
                t.closing = false;
            } else {
                t.closing = true;
            }
        }),
        "user_item_order_update" => {
            if let Some(item) = id_of(args, "item_id") {
                match args.get("order_key").and_then(Value::as_str) {
                    Some(k) => _ = w.day_keys.insert(item, k.into()),
                    None => _ = w.day_keys.remove(&item),
                }
            }
        }
        "project_add" => {
            let mut p = Project { id: made(), color: "charcoal".into(), view: "list".into(), parent: id_of(args, "parent_id"), workspace: id_of(args, "workspace_id"), ..Project::default() };
            p.folder = id_of(args, "folder_id");
            let beside = match &p.workspace {
                Some(s) => w.projects_in(s, p.folder.as_deref()),
                None => w.projects_under(p.parent.as_deref()),
            };
            (p.key, p.order) = last(beside.iter().map(|p| (&p.key, p.order)));
            update_project(&mut p, args);
            w.projects.insert(p.id.clone(), Arc::new(p));
        }
        "project_update" => note(&mut w.projects, &id, |p| update_project(p, args)),
        "project_move" => {
            let parent = id_of(args, "parent_id");
            let beside = w.projects_under(parent.as_deref());
            let (key, order) = last(beside.iter().filter(|p| p.id != id).map(|p| (&p.key, p.order)));
            note(&mut w.projects, &id, |p| (p.parent, p.key, p.order) = (parent, key, order));
        }
        "project_reorder" => each(args, "projects", |id, v| note(&mut w.projects, id, |p| p.order = number(v, "child_order").unwrap_or(p.order))),
        "project_archive" => {
            for id in under_project(w, &id) {
                note(&mut w.projects, &id, |p| p.archived = true);
            }
        }
        "project_unarchive" => {
            let beside = w.projects_under(None);
            let (key, order) = last(beside.iter().map(|p| (&p.key, p.order)));
            note(&mut w.projects, &id, |p| (p.archived, p.parent, p.key, p.order) = (false, None, key, order));
        }
        "project_delete" => {
            let gone = under_project(w, &id);
            w.projects.retain(|id, _| !gone.contains(id));
            w.sections.retain(|_, s| !gone.contains(&s.project));
            w.tasks.retain(|_, t| !gone.contains(&t.project));
            w.done.retain(|_, t| !gone.contains(&t.project));
        }
        "section_add" => {
            let Some(project) = id_of(args, "project_id") else { return };
            let mut s = Section { id: made(), project, ..Section::default() };
            let beside = w.sections_of(&s.project);
            (s.key, s.order) = last(beside.iter().map(|s| (&s.key, s.order)));
            update_section(&mut s, args);
            w.sections.insert(s.id.clone(), Arc::new(s));
        }
        "section_update" => note(&mut w.sections, &id, |s| update_section(s, args)),
        "section_move" => {
            if let Some(project) = id_of(args, "project_id") {
                note(&mut w.sections, &id, |s| s.project = project.clone());
                for t in w.tasks.values_mut().filter(|t| t.section.as_ref() == Some(&id)) {
                    Arc::make_mut(t).project = project.clone();
                }
            }
        }
        "section_reorder" => each(args, "sections", |id, v| note(&mut w.sections, id, |s| s.order = number(v, "section_order").unwrap_or(s.order))),
        "section_archive" => {
            note(&mut w.sections, &id, |s| s.archived = true);
            let within: Vec<Id> = w.tasks.values().filter(|t| t.section.as_ref() == Some(&id)).map(|t| t.id.clone()).collect();
            for t in within {
                complete(w, &t, when);
            }
        }
        "section_unarchive" => note(&mut w.sections, &id, |s| s.archived = false),
        "section_delete" => {
            w.sections.remove(&id);
            let within: Vec<Id> = w.tasks.values().filter(|t| t.section.as_ref() == Some(&id)).map(|t| t.id.clone()).collect();
            for t in within {
                delete_task(w, &t);
            }
        }
        "label_add" => {
            let mut l = Label { id: made(), color: "charcoal".into(), ..Label::default() };
            let beside = w.labels_in_order();
            (l.key, l.order) = last(beside.iter().map(|l| (&l.key, l.order)));
            update_label(&mut l, args);
            w.labels.insert(l.id.clone(), Arc::new(l));
        }
        "label_update" => {
            let old = w.labels.get(&id).map(|l| l.name.clone());
            note(&mut w.labels, &id, |l| update_label(l, args));
            if let (Some(old), Some(new)) = (old, args.get("name").and_then(Value::as_str))
                && old != new
            {
                for t in w.tasks.values_mut().filter(|t| t.labels.contains(&old)) {
                    for l in Arc::make_mut(t).labels.iter_mut().filter(|l| **l == old) {
                        *l = new.into();
                    }
                }
            }
        }
        "label_update_orders" => {
            for (id, n) in args.get("id_order_mapping").and_then(Value::as_object).into_iter().flatten() {
                note(&mut w.labels, id, |l| l.order = n.as_i64().unwrap_or(l.order));
            }
        }
        "label_delete" => {
            if let Some(gone) = w.labels.remove(&id) {
                for t in w.tasks.values_mut().filter(|t| t.labels.contains(&gone.name)) {
                    Arc::make_mut(t).labels.retain(|l| *l != gone.name);
                }
            }
        }
        "note_add" => {
            let n = Note {
                id: made(),
                task: id_of(args, "item_id"),
                project: id_of(args, "project_id"),
                text: text(args, "content").into(),
                by: Some(w.user.id.clone()),
                at: Some(when),
                file: args.get("file_attachment").and_then(Attachment::read),
                told: ids(args, "uids_to_notify"),
                reactions: Default::default(),
            };
            w.notes.insert(n.id.clone(), Arc::new(n));
        }
        "note_update" => note(&mut w.notes, &id, |n| {
            set(args, "content", said, &mut n.text);
            set(args, "file_attachment", Attachment::read, &mut n.file);
        }),
        "note_delete" => _ = w.notes.remove(&id),
        "reminder_add" => {
            let mut v = args.clone();
            v["id"] = json!(c.temp_id);
            if let Some(mut r) = Reminder::read(&v) {
                r.who.get_or_insert_with(|| w.user.id.clone());
                w.reminders.insert(r.id.clone(), Arc::new(r));
            }
        }
        "reminder_update" => note(&mut w.reminders, &id, |r| {
            if let Some(m) = number(args, "minute_offset") {
                r.when = Remind::Before(m);
            }
            if let Some(d) = args.get("due").and_then(Due::read) {
                r.when = Remind::At(d);
            }
            if args.get("loc_lat").is_some() {
                r.when = Remind::Place(Spot::read(args));
            }
        }),
        "note_reaction_add" => {
            let me = w.user.id.clone();
            note(&mut w.notes, &id, |n| {
                let who = n.reactions.entry(text(args, "reaction").to_owned()).or_default();
                if !who.contains(&me) {
                    who.push(me);
                }
            })
        }
        "note_reaction_remove" => {
            let me = w.user.id.clone();
            note(&mut w.notes, &id, |n| {
                if let Some(who) = n.reactions.get_mut(text(args, "reaction")) {
                    who.retain(|u| *u != me);
                }
                n.reactions.retain(|_, who| !who.is_empty());
            })
        }
        "reminder_delete" => _ = w.reminders.remove(&id),
        "view_options_set" => {
            let name = ViewOption::name(text(args, "view_type"), args.get("object_id").and_then(Value::as_str));
            let mut v = w.views.get(name.as_str()).map(|v| (**v).clone()).unwrap_or_default();
            let new = ViewOption::read(args);
            for (key, change) in [
                ("sorted_by", 0),
                ("sort_order", 1),
                ("grouped_by", 2),
                ("filtered_by", 3),
                ("show_completed_tasks", 4),
                ("view_mode", 5),
                ("deadline", 6),
                ("calendar_settings", 7),
                ("property_settings", 8),
            ] {
                if args.get(key).is_some() {
                    match change {
                        0 => v.sorted_by = new.sorted_by.clone(),
                        1 => v.descending = new.descending,
                        2 => v.grouped_by = new.grouped_by.clone(),
                        3 => v.filtered_by = new.filtered_by.clone(),
                        4 => v.show_completed = new.show_completed,
                        5 => v.mode = new.mode.clone(),
                        6 => v.deadline = new.deadline.clone(),
                        7 => v.calendar = new.calendar,
                        _ => v.columns.take(&args["property_settings"]),
                    }
                }
            }
            w.views.insert(name.into(), Arc::new(v));
        }
        "view_options_delete" => _ = w.views.remove(ViewOption::name(text(args, "view_type"), args.get("object_id").and_then(Value::as_str)).as_str()),
        "project_view_options_defaults_set" => {
            let name = ViewOption::name("", args.get("project_id").and_then(Value::as_str));
            let mut v = ViewOption::read(args);
            // (A patch on the columns there were.)
            let mut columns = w.views.get(name.as_str()).map(|v| v.columns.clone()).unwrap_or_default();
            if let Some(p) = args.get("property_settings") {
                columns.take(p);
            }
            v.columns = columns;
            w.views.insert(name.into(), Arc::new(v));
        }
        "user_update" => {
            let u = &mut w.user;
            let day = |v: &Value, was: i8| v.as_i64().filter(|n| (1..=7).contains(n)).map_or(was, |n| n as i8);
            let was = u.clone();
            set(args, "start_day", |v| day(v, was.week_start), &mut u.week_start);
            set(args, "next_week", |v| day(v, was.next_week), &mut u.next_week);
            set(args, "weekend_start_day", |v| day(v, was.weekend), &mut u.weekend);
            set(args, "auto_reminder", |v| v.as_i64().unwrap_or(0), &mut u.auto_reminder);
            set(args, "start_page", said, &mut u.start_page);
            set(args, "status", Status::read, &mut u.status);
        }
        "filter_add" | "workspace_filter_add" => {
            let mut f = Filter { id: made(), color: "charcoal".into(), workspace: id_of(args, "workspace_id"), ..Filter::default() };
            let beside = w.filters_in_order(f.workspace.as_deref());
            (f.key, f.order) = last(beside.iter().map(|f| (&f.key, f.order)));
            update_filter(&mut f, args);
            w.filters.insert(f.id.clone(), Arc::new(f));
        }
        "filter_update" | "workspace_filter_update" => note(&mut w.filters, &id, |f| update_filter(f, args)),
        "filter_update_orders" | "workspace_filter_update_orders" => {
            for (id, n) in args.get("id_order_mapping").and_then(Value::as_object).into_iter().flatten() {
                note(&mut w.filters, id, |f| f.order = n.as_i64().unwrap_or(f.order));
            }
        }
        "filter_delete" | "workspace_filter_delete" => _ = w.filters.remove(&id),
        "label_rename" => {
            let (old, new) = (text(args, "name_old"), text(args, "name_new"));
            for t in w.tasks.values_mut().filter(|t| t.labels.iter().any(|l| l == old)) {
                let labels = &mut Arc::make_mut(t).labels;
                let had = labels.iter().any(|l| l == new);
                for l in labels.iter_mut().filter(|l| *l == old) {
                    *l = new.into();
                }
                if had {
                    let mut seen = false;
                    labels.retain(|l| l != new || !std::mem::replace(&mut seen, true));
                }
            }
        }
        "label_delete_occurrences" => {
            let gone = text(args, "name");
            for t in w.tasks.values_mut().filter(|t| t.labels.iter().any(|l| l == gone)) {
                Arc::make_mut(t).labels.retain(|l| l != gone);
            }
        }
        "folder_add" => {
            let Some(workspace) = id_of(args, "workspace_id") else { return };
            let mut f = Folder { id: made(), name: text(args, "name").into(), workspace, ..Folder::default() };
            let beside = w.folders_in(&f.workspace);
            (f.key, f.order) = last(beside.iter().map(|f| (&f.key, f.order)));
            w.folders.insert(f.id.clone(), Arc::new(f));
        }
        "folder_update" => {
            note(&mut w.folders, &id, |f| {
                set(args, "name", said, &mut f.name);
                set(args, "default_order_key", said_or_none, &mut f.key);
            });
            for (key, into) in [("add_project_ids", Some(id.clone())), ("remove_project_ids", None)] {
                for p in args.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
                    note(&mut w.projects, p, |p| p.folder = into.clone());
                }
            }
        }
        // (Its projects stay in the workspace, outside any folder.)
        "folder_delete" => _ = w.folders.remove(&id),
        "workspace_update" => note(&mut w.workspaces, &id, |s| set(args, "is_collapsed", is_yes, &mut s.collapsed)),
        "project_move_to_workspace" | "project_move_to_personal" => {
            let Some(p) = id_of(args, "project_id") else { return };
            for id in under_project(w, &p) {
                note(&mut w.projects, &id, |p| (p.workspace, p.folder, p.parent) = (id_of(args, "workspace_id"), id_of(args, "folder_id"), None));
            }
        }
        "project_change_role" => {
            if let Some(who) = id_of(args, "user_id") {
                note(&mut w.members, &format!("{id}:{who}"), |m| m.role = args.get("role").and_then(Value::as_str).map(str::to_owned));
            }
        }
        "project_leave" => {
            if let Some(p) = id_of(args, "project_id") {
                leave(w, &p);
            }
        }
        "share_project" => {
            let Some(project) = id_of(args, "project_id") else { return };
            let email = text(args, "email");
            // (Someone who isn't known here yet has no ID until Todoist's
            // answer: the address stands for them.)
            let known = w.people.values().find(|p| p.email.eq_ignore_ascii_case(email)).map(|p| p.id.clone());
            let person = known.unwrap_or_else(|| {
                let id: Id = email.into();
                w.people.insert(id.clone(), Arc::new(Person { id: id.clone(), name: email.into(), email: email.into(), image: None }));
                id
            });
            note(&mut w.projects, &project, |p| p.shared = true);
            let key: Id = format!("{project}:{person}").into();
            w.members.entry(key).or_insert_with(|| Arc::new(Member { project, person, invited: true, role: args.get("role").and_then(Value::as_str).map(str::to_owned) }));
        }
        "delete_collaborator" => {
            let email = text(args, "email");
            let mut who: Vec<Id> = w.people.values().filter(|p| p.email.eq_ignore_ascii_case(email)).map(|p| p.id.clone()).collect();
            // (This person isn't always one of the collaborators sent.)
            if w.user.email.eq_ignore_ascii_case(email) && !who.contains(&w.user.id) {
                who.push(w.user.id.clone());
            }
            if let Some(project) = id_of(args, "project_id") {
                if who.contains(&w.user.id) && needs_me_in_it(w, &project) {
                    leave(w, &project);
                }
                w.members.retain(|_, m| m.project != project || !who.contains(&m.person));
                for t in w.tasks.values_mut().filter(|t| t.project == project && t.responsible.as_ref().is_some_and(|r| who.contains(r))) {
                    Arc::make_mut(t).responsible = None;
                }
            }
        }
        "accept_invitation" | "reject_invitation" | "biz_accept_invitation" | "biz_reject_invitation" => {
            let invitation = text(args, "invitation_id").to_owned();
            let found: Vec<Id> = w.notices.values().filter(|n| n.invitation.as_ref().is_some_and(|i| i.0 == invitation)).map(|n| n.id.clone()).collect();
            for id in found {
                note(&mut w.notices, &id, |n| {
                    (n.invitation, n.unread) = (None, false);
                    n.state = if c.kind.contains("accept") { "accepted" } else { "rejected" }.into();
                });
            }
        }
        "live_notifications_mark_read" | "live_notifications_mark_unread" => {
            for id in args.get("ids").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
                note(&mut w.notices, id, |n| n.unread = c.kind.ends_with("unread"));
            }
        }
        "live_notifications_mark_read_all" => w.notices.values_mut().filter(|n| n.unread).for_each(|n| Arc::make_mut(n).unread = false),
        "user_settings_update" if args.get("reset_recurring_subtasks").is_some() => w.reset_subtasks = yes(args, "reset_recurring_subtasks"),
        _ => {}
    }
}

fn each(args: &Value, key: &str, mut change: impl FnMut(&str, &Value)) {
    for v in args.get(key).and_then(Value::as_array).into_iter().flatten() {
        change(text(v, "id"), v);
    }
}

/// A project and all under it.
pub fn under_project(w: &World, id: &str) -> Vec<Id> {
    let mut all: Vec<Id> = vec![id.into()];
    let mut at = 0;
    while at < all.len() {
        let of = all[at].clone();
        all.extend(w.projects.values().filter(|p| p.parent.as_ref() == Some(&of) && !all.contains(&p.id)).map(|p| p.id.clone()).collect::<Vec<_>>());
        at += 1;
    }
    all
}

fn update_project(p: &mut Project, args: &Value) {
    set(args, "name", said, &mut p.name);
    set(args, "description", said, &mut p.description);
    set(args, "color", said, &mut p.color);
    set(args, "is_favorite", is_yes, &mut p.favorite);
    set(args, "is_collapsed", is_yes, &mut p.collapsed);
    set(args, "view_style", said, &mut p.view);
    set(args, "order_key", said_or_none, &mut p.key);
    set(args, "child_order", |v| v.as_i64().unwrap_or(0), &mut p.order);
    set(args, "icon", said_or_none, &mut p.icon);
}

fn update_filter(f: &mut Filter, args: &Value) {
    set(args, "name", said, &mut f.name);
    set(args, "query", said, &mut f.query);
    set(args, "description", said, &mut f.description);
    set(args, "color", said, &mut f.color);
    set(args, "is_favorite", is_yes, &mut f.favorite);
    set(args, "order_key", said_or_none, &mut f.key);
    set(args, "item_order", |v| v.as_i64().unwrap_or(0), &mut f.order);
}

fn update_section(s: &mut Section, args: &Value) {
    set(args, "name", said, &mut s.name);
    set(args, "description", said, &mut s.description);
    set(args, "is_collapsed", is_yes, &mut s.collapsed);
    set(args, "order_key", said_or_none, &mut s.key);
    set(args, "section_order", |v| v.as_i64().unwrap_or(0), &mut s.order);
}

fn update_label(l: &mut Label, args: &Value) {
    set(args, "name", said, &mut l.name);
    set(args, "color", said, &mut l.color);
    set(args, "is_favorite", is_yes, &mut l.favorite);
    set(args, "order_key", said_or_none, &mut l.key);
    set(args, "item_order", |v| v.as_i64().unwrap_or(0), &mut l.order);
}

/// `patch` on top of `v`, as Todoist merges a view's columns: objects go
/// into each other, all else replaces.
fn merge(v: &mut Value, patch: &Value) {
    match (v, patch) {
        (Value::Object(m), Value::Object(p)) => {
            for (k, new) in p {
                merge(m.entry(k.clone()).or_insert(Value::Null), new);
            }
        }
        (v, p) => *v = p.clone(),
    }
}

impl Command {
    /// Whether it is done to the thing with this ID, alone or among others.
    pub fn is_about(&self, id: &str) -> bool {
        let is = |v: &Value| id_of(v, "id").is_some_and(|i| &*i == id);
        is(&self.args) || self.args.as_object().is_some_and(|m| m.values().filter_map(Value::as_array).flatten().any(is))
    }
}

/// Two changes to one thing said as one, when the later one only sets
/// what the earlier could have set. Used just before sending; what was
/// sent once is never touched.
pub fn joined(first: &Command, then: &Command) -> Option<Command> {
    let updates = ["item_update", "project_update", "section_update", "label_update", "filter_update", "workspace_filter_update", "view_options_set"];
    if first.kind != then.kind || !updates.contains(&first.kind.as_str()) {
        return None;
    }
    let same = |key: &str| first.args.get(key) == then.args.get(key);
    if !(same("id") && same("view_type") && same("object_id")) {
        return None;
    }
    let mut args: Map<String, Value> = first.args.as_object()?.clone();
    for (key, v) in then.args.as_object()? {
        match key.as_str() {
            "~label+" | "~label-" => {
                let other = if key == "~label+" { "~label-" } else { "~label+" };
                for l in v.as_array()? {
                    if let Some(o) = args.get_mut(other).and_then(Value::as_array_mut) {
                        o.retain(|x| x != l);
                    }
                    let mine = args.entry(key.clone()).or_insert_with(|| json!([])).as_array_mut()?;
                    if !mine.contains(l) {
                        mine.push(l.clone());
                    }
                }
            }
            "labels" => {
                args.remove("~label+");
                args.remove("~label-");
                args.insert(key.clone(), v.clone());
            }
            // (A patch: what the first one said of other columns stays.)
            "property_settings" if v.is_object() && args.get(key).is_some_and(Value::is_object) => merge(args.get_mut(key)?, v),
            _ => _ = args.insert(key.clone(), v.clone()),
        }
    }
    Some(Command { args: Value::Object(args), ..first.clone() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world() -> World {
        let mut w = World::default();
        w.user.inbox = Some("in".into());
        for v in [json!({"id": "in", "name": "Inbox", "inbox_project": true}), json!({"id": "k", "name": "Kitchen"})] {
            let p = Project::read(&v).unwrap();
            w.projects.insert(p.id.clone(), Arc::new(p));
        }
        for v in [
            json!({"id": "1", "project_id": "k", "content": "Tiles", "order_key": "a0", "labels": ["shop"]}),
            json!({"id": "2", "project_id": "k", "content": "Choose", "parent_id": "1", "order_key": "a0"}),
            json!({"id": "3", "project_id": "k", "content": "Water", "order_key": "a1", "due": {"date": "2026-12-24", "string": "every day", "is_recurring": true}}),
        ] {
            let t = Task::read(&v).unwrap();
            w.tasks.insert(t.id.clone(), Arc::new(t));
        }
        w
    }

    /// Labels are sent as the whole list, made from what Todoist last said:
    /// one that another device added while this change waited stays.
    #[test]
    fn a_label_added_elsewhere_survives_ours() {
        let mut base = world();
        let c = Command::new("item_update", json!({"id": "1", "~label+": ["garden"], "~label-": ["shop"]}));
        let mut shown = base.clone();
        apply(&mut shown, &c, 0);
        assert_eq!(shown.tasks["1"].labels, ["garden"]);
        Arc::make_mut(base.tasks.get_mut("1").unwrap()).labels = vec!["shop".into(), "phone".into()];
        let sent = c.wire(&base);
        assert_eq!(sent["args"], json!({"id": "1", "labels": ["phone", "garden"]}), "and none of our own keys are sent");
    }

    /// A parent takes its subtasks along when it is completed, moved or
    /// deleted, and a repeating task stays until Todoist gives the date.
    #[test]
    fn what_hangs_under_a_task_goes_with_it() {
        let mut w = world();
        apply(&mut w, &Command::new("item_move", json!({"id": "1", "project_id": "in"})), 0);
        assert_eq!((&*w.tasks["1"].project, &*w.tasks["2"].project), ("in", "in"));
        apply(&mut w, &Command::new("item_close", json!({"id": "1"})), 5);
        assert!(w.done.contains_key("1") && w.done.contains_key("2") && !w.tasks.contains_key("2"));
        apply(&mut w, &Command::new("item_uncomplete", json!({"id": "2"})), 6);
        assert!(w.tasks.contains_key("1") && w.tasks.contains_key("2"), "a subtask that comes back brings its parent");
        apply(&mut w, &Command::new("item_close", json!({"id": "3"})), 7);
        assert!(w.tasks["3"].closing && w.tasks["3"].due.is_some());
        apply(&mut w, &Command::new("item_delete", json!({"id": "1"})), 8);
        assert_eq!(w.tasks.len(), 1);
    }

    /// Two changes to the same task go as one, and the later wins.
    #[test]
    fn changes_to_one_task_are_joined() {
        let a = Command::new("item_update", json!({"id": "1", "content": "A", "~label+": ["x"], "priority": 4}));
        let b = Command::new("item_update", json!({"id": "1", "content": "B", "~label-": ["x"], "~label+": ["y"]}));
        let j = joined(&a, &b).unwrap();
        assert_eq!(j.uuid, a.uuid);
        assert_eq!(j.args, json!({"id": "1", "content": "B", "priority": 4, "~label+": ["y"], "~label-": ["x"]}));
        assert!(joined(&a, &Command::new("item_update", json!({"id": "2", "content": "B"}))).is_none());
        assert!(joined(&a, &Command::new("item_move", json!({"id": "1", "project_id": "k"}))).is_none());
    }
}
