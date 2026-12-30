//! What a person does, as Todoist's commands, with the commands that take
//! it back. A step may hold many tasks and is one Undo.

use std::sync::Arc;

use jiff::civil::Date;
use serde_json::{Map, Value, json};

use crate::{
    command::{Command, new_id},
    key,
    model::{Due, Duration, Filter, Folder, Id, Label, Note, Notice, Person, Project, Remind, Section, Spot, Status, Task, ViewOption, World},
    quick::Quick,
};

/// What a step was, for "Undo …".
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Did {
    Add,
    Change,
    Complete,
    Uncomplete,
    Date,
    Deadline,
    Duration,
    Priority,
    Labels,
    Move,
    Reorder,
    Delete,
    Duplicate,
    Comment,
    Reminder,
    Fold,
    Project,
    Section,
    Label,
    Display,
    Settings,
    Archive,
    Filter,
    Assign,
    Folder,
    Share,
    Notice,
    Reaction,
}

impl Did {
    pub const ALL: [Did; 28] = [
        Did::Add,
        Did::Change,
        Did::Complete,
        Did::Uncomplete,
        Did::Date,
        Did::Deadline,
        Did::Duration,
        Did::Priority,
        Did::Labels,
        Did::Move,
        Did::Reorder,
        Did::Delete,
        Did::Duplicate,
        Did::Comment,
        Did::Reminder,
        Did::Fold,
        Did::Project,
        Did::Section,
        Did::Label,
        Did::Display,
        Did::Settings,
        Did::Archive,
        Did::Filter,
        Did::Assign,
        Did::Folder,
        Did::Share,
        Did::Notice,
        Did::Reaction,
    ];
}

#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub did: Did,
    pub forward: Vec<Command>,
    /// Empty for what can't be taken back.
    pub back: Vec<Command>,
}

impl Step {
    pub fn new(did: Did) -> Step {
        Step { did, forward: Vec::new(), back: Vec::new() }
    }

    fn both(did: Did, forward: Command, back: Command) -> Step {
        Step { did, forward: vec![forward], back: vec![back] }
    }

    /// One more change in the same step. What is taken back goes in the
    /// opposite order.
    pub fn and(mut self, more: Step) -> Step {
        self.forward.extend(more.forward);
        let mut back = more.back;
        back.append(&mut self.back);
        self.back = back;
        self
    }

    pub fn all(did: Did, steps: impl IntoIterator<Item = Step>) -> Step {
        steps.into_iter().fold(Step::new(did), Step::and)
    }

    pub fn is_empty(&self) -> bool {
        self.forward.is_empty()
    }
}

fn update(kind: &str, id: &str, fields: Value) -> Command {
    let mut m: Map<String, Value> = fields.as_object().cloned().unwrap_or_default();
    m.insert("id".into(), json!(id));
    Command::new(kind, Value::Object(m))
}

/// A new task, as a form or Quick Add has it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct New {
    pub title: String,
    pub description: String,
    pub project: Option<Id>,
    pub section: Option<Id>,
    pub parent: Option<Id>,
    pub due: Option<Due>,
    pub deadline: Option<Date>,
    pub minutes: Option<i64>,
    pub priority: u8,
    pub labels: Vec<String>,
    /// Who is to do it.
    pub who: Option<Id>,
    pub reminders: Vec<Remind>,
    /// Right after this one, instead of at the end.
    pub after: Option<Id>,
    /// Right before this one.
    pub before: Option<Id>,
}

impl New {
    /// What a window keeps while the app becomes a newer one.
    pub fn save(&self) -> Value {
        let remind = |r: &Remind| match r {
            Remind::Before(m) => json!(m),
            Remind::At(d) => d.json(),
            Remind::Place(p) => p.json(),
        };
        json!({
            "title": self.title, "description": self.description, "project": self.project, "section": self.section, "parent": self.parent,
            "due": due_json(self.due.as_ref()), "deadline": self.deadline.map(|d| d.to_string()), "minutes": self.minutes, "priority": self.priority,
            "labels": self.labels, "reminders": self.reminders.iter().map(remind).collect::<Vec<_>>(), "after": self.after, "before": self.before, "who": self.who,
        })
    }

    pub fn restore(v: &Value) -> New {
        let text = |key: &str| v[key].as_str().unwrap_or_default().to_owned();
        let id = |key: &str| v[key].as_str().map(Id::from);
        let remind = |r: &Value| r.as_i64().map(Remind::Before).or_else(|| r.get("loc_lat").map(|_| Remind::Place(Spot::read(r)))).or_else(|| Due::read(r).map(Remind::At));
        New {
            title: text("title"),
            description: text("description"),
            project: id("project"),
            section: id("section"),
            parent: id("parent"),
            due: Due::read(&v["due"]),
            deadline: v["deadline"].as_str().and_then(|d| d.parse().ok()),
            minutes: v["minutes"].as_i64(),
            priority: v["priority"].as_u64().map_or(1, |p| p.clamp(1, 4) as u8),
            labels: v["labels"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect(),
            reminders: v["reminders"].as_array().into_iter().flatten().filter_map(remind).collect(),
            after: id("after"),
            before: id("before"),
            who: id("who"),
        }
    }
}

/// Todoist's own limits on text.
pub const TITLE: usize = 500;
pub const DESCRIPTION: usize = 16383;
pub const COMMENT: usize = 15000;

/// Text of more than one line, as it is sent: of the control characters
/// that a paste can bring, only line breaks and tabs stay.
fn long(text: &str) -> String {
    text.chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\t')).collect()
}

/// Adds a task; the ID it has until Todoist gives one.
pub fn add(w: &World, n: &New) -> (Step, Id) {
    let id: Id = new_id().into();
    let mut step = Step::new(Did::Add);
    for l in n.labels.iter().filter(|l| w.label(l).is_none()) {
        // (A label that is new is the person's own from now on.)
        step.forward.push(Command::making("label_add", &new_id(), json!({ "name": l })));
    }
    let mut a = json!({ "content": n.title });
    let mut put = |k: &str, v: Value| a[k] = v;
    if !n.description.is_empty() {
        put("description", json!(long(&n.description)));
    }
    // (One of these three says where: a section or a parent knows its
    // project, and Todoist wants the project with them.)
    if let Some(p) = n.project.as_ref().or(w.inbox()) {
        put("project_id", json!(&**p));
    }
    if let Some(s) = &n.section {
        put("section_id", json!(&**s));
    }
    if let Some(p) = &n.parent {
        put("parent_id", json!(&**p));
    }
    if n.priority > 1 {
        put("priority", json!(n.priority));
    }
    if let Some(d) = &n.due {
        put("due", d.json());
        put("auto_reminder", json!(n.reminders.is_empty()));
    }
    if let Some(d) = n.deadline {
        put("deadline", json!({ "date": d.to_string() }));
    }
    if let Some(p) = &n.who {
        put("responsible_uid", json!(&**p));
    }
    if let Some(m) = n.minutes {
        put("duration", Duration::minutes(m).json());
    }
    if !n.labels.is_empty() {
        put("labels", json!(n.labels));
    }
    let mut beside = Vec::new();
    if let Some((other, after)) = n.after.as_ref().map(|t| (t, true)).or(n.before.as_ref().map(|t| (t, false)))
        && let Some(t) = w.tasks.get(other)
    {
        let all = w.siblings(t);
        if let Some(at) = all.iter().position(|s| s.id == t.id).map(|i| i + after as usize) {
            let new = Slot { id: id.clone(), key: None, order: 0 };
            let (own, rest) = place(&all.iter().map(|t| Slot::from(&**t)).collect::<Vec<_>>(), new, at);
            match own {
                Some(k) => put("order_key", json!(k)),
                None => beside = rest,
            }
        }
    }
    step.forward.push(Command::making("item_add", &id, a));
    step.forward.extend(beside);
    for r in &n.reminders {
        step.forward.push(Command::making("reminder_add", &new_id(), remind_args(&id, r)));
    }
    step.back.push(update("item_delete", &id, json!({})));
    (step, id)
}

fn remind_args(task: &str, r: &Remind) -> Value {
    match r {
        Remind::Before(m) => json!({ "item_id": task, "type": "relative", "minute_offset": m }),
        Remind::At(d) => json!({ "item_id": task, "type": "absolute", "due": d.json() }),
        Remind::Place(p) => {
            let mut v = p.json();
            v["item_id"] = json!(task);
            v["type"] = json!("location");
            v
        }
    }
}

pub fn title(t: &Task, title: &str) -> Step {
    Step::both(Did::Change, update("item_update", &t.id, json!({ "content": title })), update("item_update", &t.id, json!({ "content": t.title })))
}

pub fn description(t: &Task, text: &str) -> Step {
    Step::both(Did::Change, update("item_update", &t.id, json!({ "description": long(text) })), update("item_update", &t.id, json!({ "description": t.description })))
}

pub fn priority(t: &Task, priority: u8) -> Step {
    Step::both(Did::Priority, update("item_update", &t.id, json!({ "priority": priority })), update("item_update", &t.id, json!({ "priority": t.priority })))
}

fn due_json(d: Option<&Due>) -> Value {
    d.map_or(Value::Null, Due::json)
}

fn dated(t: &Task, due: Option<&Due>) -> Step {
    Step::both(Did::Date, update("item_update", &t.id, json!({ "due": due_json(due) })), update("item_update", &t.id, json!({ "due": due_json(t.due.as_ref()) })))
}

/// Gives a task a date, or takes it away. A task that gets a time and has
/// no reminder gets the account's automatic one, as in Todoist's apps.
pub fn due(w: &World, t: &Task, due: Option<Due>) -> Step {
    let mut step = dated(t, due.as_ref());
    let timed = |d: &Due| matches!(d.at, Some(crate::model::At::Local(_) | crate::model::At::Fixed(..)));
    let had = t.due.as_ref().is_some_and(timed);
    if due.as_ref().is_some_and(timed) && !had && w.user.auto_reminder >= 0 && w.reminders_of(&t.id).is_empty() {
        let minutes = if w.limits.reminders { w.user.auto_reminder } else { 0 };
        if w.limits.reminders || w.limits.reminders_at_due {
            step = step.and(remind(t, &Remind::Before(minutes)));
        }
    }
    step
}

pub fn deadline(t: &Task, day: Option<Date>) -> Step {
    let v = |d: Option<Date>| json!({ "deadline": d.map(|d| json!({ "date": d.to_string() })) });
    Step::both(Did::Deadline, update("item_update", &t.id, v(day)), update("item_update", &t.id, v(t.deadline)))
}

pub fn duration(t: &Task, d: Option<Duration>) -> Step {
    let v = |d: Option<Duration>| json!({ "duration": d.map(Duration::json) });
    Step::both(Did::Duration, update("item_update", &t.id, v(d)), update("item_update", &t.id, v(t.duration)))
}

/// Gives a task to somebody, or to nobody.
pub fn assign(t: &Task, who: Option<&Id>) -> Step {
    let to = |w: Option<&Id>| update("item_update", &t.id, json!({ "responsible_uid": w.map(|w| &**w) }));
    Step::both(Did::Assign, to(who), to(t.responsible.as_ref()))
}

/// Puts a label on a task or takes it off. A name that isn't a label yet
/// becomes one.
pub fn label(w: &World, t: &Task, name: &str, on: bool) -> Step {
    let (add, take) = (json!({ "~label+": [name] }), json!({ "~label-": [name] }));
    let (f, b) = if on { (add, take) } else { (take, add) };
    let mut step = Step::both(Did::Labels, update("item_update", &t.id, f), update("item_update", &t.id, b));
    if on && w.label(name).is_none() {
        step.forward.insert(0, Command::making("label_add", &new_id(), json!({ "name": name })));
    }
    step
}

/// A title that was changed, and what the words typed in it say of the task:
/// `q` has those. A field they say nothing of stays as it is, and so does the
/// title when nothing is left of it.
pub fn retitle(w: &World, t: &Task, new: &str, q: &Quick) -> Step {
    let mut all = Vec::new();
    if !new.is_empty() && new != t.title {
        all.push(title(t, new));
    }
    if !q.description.is_empty() {
        // (What was typed never hides what was there.)
        let was = t.description.trim_end();
        all.push(description(t, &if was.is_empty() { q.description.clone() } else { format!("{was}\n{}", q.description) }));
    }
    let to = match (&q.section, &q.project) {
        (Some(s), _) => (t.section.as_ref() != Some(s)).then(|| To::Section(s.clone())),
        (None, Some(p)) => (t.project != *p).then(|| To::Project(p.clone())),
        (None, None) => None,
    };
    all.extend(to.and_then(|to| move_to(w, t, &to, None)));
    match &q.due {
        // (A reminder that was typed comes in place of the automatic one.)
        Some(d) if t.due.as_ref() != Some(d) => all.push(if q.reminders.is_empty() { due(w, t, Some(d.clone())) } else { dated(t, Some(d)) }),
        None if q.undated && t.due.is_some() => all.push(due(w, t, None)),
        _ => {}
    }
    if let Some(d) = q.deadline.filter(|d| t.deadline != Some(*d)) {
        all.push(deadline(t, Some(d)));
    }
    if let Some(m) = q.minutes.map(Duration::minutes).filter(|m| t.duration != Some(*m)) {
        all.push(duration(t, Some(m)));
    }
    if let Some(p) = q.priority.filter(|p| t.priority != *p) {
        all.push(priority(t, p));
    }
    all.extend(q.labels.iter().filter(|l| !t.labels.contains(l)).map(|l| label(w, t, l, true)));
    if let Some(p) = q.who.as_ref().filter(|p| t.responsible.as_ref() != Some(p)) {
        all.push(assign(t, Some(p)));
    }
    let has: Vec<Remind> = w.reminders_of(&t.id).iter().map(|r| r.when.clone()).collect();
    all.extend(q.reminders.iter().filter(|r| !has.contains(r)).map(|r| remind(t, r)));
    // (One change has its own name in the menu.)
    if all.len() == 1 { all.remove(0) } else { Step::all(Did::Change, all) }
}

/// Completes a task: a repeating one goes to its next date, which Todoist
/// gives.
pub fn complete(w: &World, t: &Task) -> Step {
    if t.recurring() {
        let forward = if w.reset_subtasks && w.done.values().any(|d| d.parent.as_ref() == Some(&t.id)) {
            // (Todoist doesn't apply that setting by itself.)
            update("item_update_date_complete", &t.id, json!({ "is_forward": 1, "reset_subtasks": 1 }))
        } else {
            update("item_close", &t.id, json!({}))
        };
        return Step::both(Did::Complete, forward, update("item_update_date_complete", &t.id, json!({ "due": due_json(t.due.as_ref()), "is_forward": 0 })));
    }
    Step { did: Did::Complete, forward: vec![update("item_close", &t.id, json!({}))], back: reopened(w, t) }
}

/// Opens a task and what was completed with it, each in the place it
/// had: Todoist puts one that is opened again at the end.
fn reopened(w: &World, t: &Task) -> Vec<Command> {
    let one = |id: &Id, key: &Option<String>| {
        let place = key.as_ref().map(|k| update("item_update", id, json!({ "order_key": k })));
        std::iter::once(update("item_uncomplete", id, json!({}))).chain(place)
    };
    let mut all: Vec<Command> = one(&t.id, &t.key).collect();
    all.extend(w.under(&t.id).iter().filter_map(|u| w.tasks.get(u)).flat_map(|u| one(&u.id, &u.key)));
    all
}

/// Ends a repeating task: it and its subtasks are completed for good.
pub fn complete_for_good(w: &World, t: &Task) -> Step {
    Step { did: Did::Complete, forward: vec![update("item_complete", &t.id, json!({}))], back: reopened(w, t) }
}

/// Completes a repeating task and brings its subtasks back.
pub fn complete_and_reset(t: &Task) -> Step {
    Step::both(
        Did::Complete,
        update("item_update_date_complete", &t.id, json!({ "is_forward": 1, "reset_subtasks": 1 })),
        update("item_update_date_complete", &t.id, json!({ "due": due_json(t.due.as_ref()), "is_forward": 0 })),
    )
}

pub fn uncomplete(t: &Task) -> Step {
    let mut step = Step::both(Did::Uncomplete, update("item_uncomplete", &t.id, json!({})), update("item_complete", &t.id, json!({ "from_undo": true })));
    step.forward.extend(t.key.as_ref().map(|k| update("item_update", &t.id, json!({ "order_key": k }))));
    step
}

pub fn delete(t: &Task) -> Step {
    Step { did: Did::Delete, forward: vec![update("item_delete", &t.id, json!({}))], back: Vec::new() }
}

pub fn fold(t: &Task, folded: bool) -> Step {
    Step::both(Did::Fold, update("item_update", &t.id, json!({ "is_collapsed": folded })), update("item_update", &t.id, json!({ "is_collapsed": t.collapsed })))
}

/// Something in an ordered list.
struct Slot {
    id: Id,
    key: Option<String>,
    order: i64,
}

impl From<&Task> for Slot {
    fn from(t: &Task) -> Slot {
        Slot { id: t.id.clone(), key: t.key.clone(), order: t.order }
    }
}

/// Where a thing goes when it is put at `at` among the others: its own
/// new key when that is enough, else the commands that write every place
/// anew.
fn place(others: &[Slot], new: Slot, at: usize) -> (Option<String>, Vec<Command>) {
    place_in(others, new, at, "item_update", "item_reorder", "items", "child_order")
}

fn place_in(others: &[Slot], new: Slot, at: usize, update_kind: &str, reorder_kind: &str, list: &str, field: &str) -> (Option<String>, Vec<Command>) {
    let others: Vec<&Slot> = others.iter().filter(|s| s.id != new.id).collect();
    let at = at.min(others.len());
    if others.iter().all(|s| s.key.is_some()) {
        let around = |i: Option<usize>| i.and_then(|i| others.get(i)).and_then(|s| s.key.as_deref());
        if let Some(k) = key::between(around(at.checked_sub(1)), around(Some(at))) {
            return (Some(k), Vec::new());
        }
        // Two with the same key, or a key that can't be read.
        let mut ids: Vec<&Id> = others.iter().map(|s| &s.id).collect();
        ids.insert(at, &new.id);
        return (None, ids.iter().zip(key::spread(ids.len())).map(|(id, k)| update(update_kind, id, json!({ "order_key": k }))).collect());
    }
    let mut ids: Vec<&Id> = others.iter().map(|s| &s.id).collect();
    ids.insert(at, &new.id);
    let items: Vec<Value> = ids.iter().enumerate().map(|(n, id)| json!({ "id": &***id, field: n + 1 })).collect();
    (None, vec![Command::new(reorder_kind, json!({ list: items }))])
}

/// Puts a task at a place among its siblings, `at` counted without it.
pub fn reorder(w: &World, t: &Task, at: usize) -> Step {
    let all: Vec<Slot> = w.siblings(t).iter().map(|t| Slot::from(&**t)).collect();
    order(Did::Reorder, &all, t.into(), at, "item_update", "item_reorder", "items", "child_order")
}

#[allow(clippy::too_many_arguments)]
fn order(did: Did, all: &[Slot], it: Slot, at: usize, update_kind: &str, reorder_kind: &str, list: &str, field: &str) -> Step {
    let mut step = Step::new(did);
    let id = it.id.clone();
    let (own, rest) = place_in(all, it, at, update_kind, reorder_kind, list, field);
    if let Some(k) = own {
        step.forward.push(update(update_kind, &id, json!({ "order_key": k })));
        if let Some(was) = all.iter().find(|s| s.id == id).and_then(|s| s.key.clone()) {
            step.back.push(update(update_kind, &id, json!({ "order_key": was })));
        }
        return step;
    }
    step.forward = rest;
    if all.iter().all(|s| s.key.is_some()) {
        step.back = all.iter().map(|s| update(update_kind, &s.id, json!({ "order_key": s.key }))).collect();
    } else {
        let items: Vec<Value> = all.iter().map(|s| json!({ "id": &*s.id, field: s.order })).collect();
        step.back.push(Command::new(reorder_kind, json!({ list: items })));
    }
    step
}

/// Where a task can go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum To {
    Project(Id),
    Section(Id),
    Under(Id),
}

impl To {
    fn args(&self) -> Value {
        match self {
            To::Project(p) => json!({ "project_id": &**p }),
            To::Section(s) => json!({ "section_id": &**s }),
            To::Under(t) => json!({ "parent_id": &**t }),
        }
    }

    /// Where a task is now.
    pub fn of(t: &Task) -> To {
        match (&t.parent, &t.section) {
            (Some(p), _) => To::Under(p.clone()),
            (_, Some(s)) => To::Section(s.clone()),
            _ => To::Project(t.project.clone()),
        }
    }

    /// What stands there now.
    pub fn holds(&self, w: &World) -> Vec<Arc<Task>> {
        match self {
            To::Project(p) => w.roots(p, None),
            To::Section(s) => w.sections.get(s).map(|x| w.roots(&x.project, Some(s))).unwrap_or_default(),
            To::Under(t) => w.children(t),
        }
    }
}

/// Moves a task: to the end there, or to a place among what is there.
/// None when it would go under itself.
pub fn move_to(w: &World, t: &Task, to: &To, at: Option<usize>) -> Option<Step> {
    if let To::Under(p) = to
        && (*p == t.id || w.under(&t.id).contains(p))
    {
        return None;
    }
    if To::of(t) == *to {
        return Some(at.map_or(Step::new(Did::Move), |at| reorder(w, t, at)));
    }
    let mut step = Step::both(Did::Move, update("item_move", &t.id, to.args()), update("item_move", &t.id, To::of(t).args()));
    if let Some(k) = &t.key {
        step.back.push(update("item_update", &t.id, json!({ "order_key": k })));
    }
    if let Some(at) = at {
        let there: Vec<Slot> = to.holds(w).iter().map(|t| Slot::from(&**t)).collect();
        if at < there.len() {
            let (own, rest) = place(&there, t.into(), at);
            step.forward.extend(own.map(|k| update("item_update", &t.id, json!({ "order_key": k }))));
            step.forward.extend(rest);
        }
    }
    Some(step)
}

/// Under the task above it, as its last subtask.
pub fn indent(w: &World, t: &Task) -> Option<Step> {
    let all = w.siblings(t);
    let at = all.iter().position(|s| s.id == t.id)?;
    move_to(w, t, &To::Under(all.get(at.checked_sub(1)?)?.id.clone()), None)
}

/// Out of the task it is under, to right after that.
pub fn outdent(w: &World, t: &Task) -> Option<Step> {
    let above = w.tasks.get(t.parent.as_ref()?)?;
    let at = w.siblings(above).iter().position(|s| s.id == above.id)?;
    move_to(w, t, &To::of(above), Some(at + 1))
}

/// Gives a task its place in Today when that is sorted by hand: between
/// the two it was dropped between. `all` is the day as it stands.
pub fn place_today(w: &World, all: &[Id], id: &Id, at: usize) -> Step {
    let slots: Vec<Slot> = all.iter().map(|i| Slot { id: i.clone(), key: w.day_keys.get(i).cloned(), order: 0 }).collect();
    let set = |id: &Id, k: Option<&str>| Command::new("user_item_order_update", json!({ "item_id": &**id, "scope": "day", "order_key": k }));
    let others: Vec<&Slot> = slots.iter().filter(|s| s.id != *id).collect();
    let at = at.min(others.len());
    let mut step = Step::new(Did::Reorder);
    let around = |i: Option<usize>| i.and_then(|i| others.get(i)).and_then(|s| s.key.as_deref());
    // (With a key on every one of them, one is enough; the first time
    // each gets its own.)
    if others.iter().all(|s| s.key.is_some())
        && let Some(k) = key::between(around(at.checked_sub(1)), around(Some(at)))
    {
        step.forward.push(set(id, Some(&k)));
        step.back.push(set(id, w.day_keys.get(id).map(String::as_str)));
        return step;
    }
    let mut ids: Vec<&Id> = others.iter().map(|s| &s.id).collect();
    ids.insert(at, id);
    for (i, k) in ids.iter().zip(key::spread(ids.len())) {
        step.forward.push(set(i, Some(&k)));
        step.back.push(set(i, w.day_keys.get(*i).map(String::as_str)));
    }
    step
}

/// A copy of a task and all under it, right after it.
pub fn duplicate(w: &World, t: &Task) -> (Step, Id) {
    fn copy(w: &World, t: &Task, to: New, step: &mut Step) -> Id {
        let (one, id) = add(
            w,
            &New {
                title: t.title.clone(),
                description: t.description.clone(),
                due: t.due.clone(),
                deadline: t.deadline,
                minutes: t.duration.filter(|d| !d.days).map(|d| d.amount),
                priority: t.priority,
                labels: t.labels.clone(),
                ..to
            },
        );
        step.forward.extend(one.forward);
        for k in w.children(&t.id) {
            copy(w, &k, New { project: Some(t.project.clone()), section: t.section.clone(), parent: Some(id.clone()), ..New::default() }, step);
        }
        id
    }
    let mut step = Step::new(Did::Duplicate);
    let id = copy(w, t, New { project: Some(t.project.clone()), section: t.section.clone(), parent: t.parent.clone(), after: Some(t.id.clone()), ..New::default() }, &mut step);
    step.back.push(update("item_delete", &id, json!({})));
    (step, id)
}

pub fn remind(t: &Task, r: &Remind) -> Step {
    let id = new_id();
    Step { did: Did::Reminder, forward: vec![Command::making("reminder_add", &id, remind_args(&t.id, r))], back: vec![update("reminder_delete", &id, json!({}))] }
}

pub fn drop_reminder(w: &World, id: &Id) -> Step {
    let mut step = Step { did: Did::Reminder, forward: vec![update("reminder_delete", id, json!({}))], back: Vec::new() };
    if let Some(r) = w.reminders.get(id) {
        step.back.push(Command::making("reminder_add", &new_id(), remind_args(&r.task, &r.when)));
    }
    step
}

/// A comment on a task or a project. A file waits in the outbox under
/// `path` until it is sent.
pub fn comment(on: &str, id: &str, text: &str, file: Option<Value>, tell: Option<&[Id]>) -> Step {
    let mut a = json!({ on: id, "content": long(text) });
    if let Some(who) = tell {
        a["uids_to_notify"] = who.iter().map(|w| json!(&**w)).collect();
    }
    if let Some(f) = file {
        a["file_attachment"] = f;
    }
    let new = new_id();
    Step { did: Did::Comment, forward: vec![Command::making("note_add", &new, a)], back: vec![update("note_delete", &new, json!({}))] }
}

pub fn change_comment(id: &str, was: &str, text: &str) -> Step {
    Step::both(Did::Comment, update("note_update", id, json!({ "content": long(text) })), update("note_update", id, json!({ "content": was })))
}

pub fn delete_comment(id: &str) -> Step {
    Step { did: Did::Comment, forward: vec![update("note_delete", id, json!({}))], back: Vec::new() }
}

/// Puts this person's sign on a comment, or takes it off.
pub fn react(n: &Note, sign: &str, me: &Id) -> Step {
    let with = |kind: &str| update(kind, &n.id, json!({ "reaction": sign }));
    let (add, take) = (with("note_reaction_add"), with("note_reaction_remove"));
    if n.reactions.get(sign).is_some_and(|who| who.contains(me)) { Step::both(Did::Reaction, take, add) } else { Step::both(Did::Reaction, add, take) }
}

/// Whom Todoist's apps would tell of a comment by themselves: whoever was
/// told of the last one and who wrote that, and those that are named in it
/// with "@"; without the writer. The first one goes to who made the task,
/// who is to do it and who gave it. (Doist's own command line has the rule.)
pub fn told(w: &World, t: &Task, text: &str) -> Vec<Id> {
    let first = || [&t.added_by, &t.responsible, &t.assigned_by].into_iter().flatten().cloned().collect();
    let mut who = w.notes_of(&t.id).last().map_or_else(first, of_the_last);
    who.extend(mentioned(w, &t.project, text));
    others(w, &t.project, who)
}

/// The same for a comment on a project. That is nobody's, so the first one
/// tells only those that are named in it.
pub fn told_of_project(w: &World, project: &str, text: &str) -> Vec<Id> {
    let mut who = w.notes_on(project).last().map(of_the_last).unwrap_or_default();
    who.extend(mentioned(w, project, text));
    others(w, project, who)
}

fn of_the_last(n: &std::sync::Arc<Note>) -> Vec<Id> {
    n.told.iter().chain(&n.by).cloned().collect()
}

/// Those of them that are in the project, each once, without the writer.
fn others(w: &World, project: &str, mut who: Vec<Id>) -> Vec<Id> {
    let there: Vec<Id> = w.assignable(project).into_iter().map(|p| p.id).collect();
    let mut seen = Vec::new();
    who.retain(|p| {
        *p != w.user.id && there.contains(p) && !seen.contains(p) && {
            seen.push(p.clone());
            true
        }
    });
    who
}

/// The people of a project whose names stand in a text after an "@".
pub fn mentioned(w: &World, project: &str, text: &str) -> Vec<Id> {
    let text = crate::when::fold(text);
    w.assignable(project).into_iter().filter(|p| !p.name.is_empty() && text.contains(&format!("@{}", crate::when::fold(&p.name)))).map(|p| p.id).collect()
}

/// What the project form holds.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProjectForm {
    pub name: String,
    pub description: String,
    pub color: String,
    pub icon: Option<String>,
    pub parent: Option<Id>,
    pub workspace: Option<Id>,
    pub folder: Option<Id>,
    /// "list", "board", "calendar" or "table".
    pub view: String,
    pub favorite: bool,
}

pub fn add_project(f: &ProjectForm) -> (Step, Id) {
    let id = new_id();
    let mut a = json!({ "name": f.name, "color": f.color, "view_style": if f.view.is_empty() { "list" } else { &f.view }, "is_favorite": f.favorite });
    if !f.description.is_empty() {
        a["description"] = json!(f.description);
    }
    if let Some(p) = &f.parent {
        a["parent_id"] = json!(&**p);
    }
    if let Some(i) = &f.icon {
        a["icon"] = json!(i);
    }
    if let Some(s) = &f.workspace {
        a["workspace_id"] = json!(&**s);
        a["folder_id"] = json!(f.folder.as_deref());
    }
    (Step { did: Did::Project, forward: vec![Command::making("project_add", &id, a)], back: vec![update("project_delete", &id, json!({}))] }, id.into())
}

/// Only what differs is said, so that a change made elsewhere stays.
pub fn change_project(p: &Project, f: &ProjectForm) -> Step {
    let (mut new, mut was) = (Map::new(), Map::new());
    let mut set = |k: &str, a: Value, b: Value| {
        if a != b {
            new.insert(k.into(), b);
            was.insert(k.into(), a);
        }
    };
    set("name", json!(p.name), json!(f.name));
    set("description", json!(p.description), json!(f.description));
    set("color", json!(p.color), json!(f.color));
    set("is_favorite", json!(p.favorite), json!(f.favorite));
    set("icon", json!(p.icon), json!(f.icon));
    set("view_style", json!(p.view), json!(f.view));
    let mut step = Step::new(Did::Project);
    if !new.is_empty() {
        step = step.and(Step::both(Did::Project, update("project_update", &p.id, Value::Object(new)), update("project_update", &p.id, Value::Object(was))));
    }
    if p.workspace != f.workspace {
        let at = |s: Option<&Id>, folder: Option<&Id>| match s {
            Some(s) => Command::new("project_move_to_workspace", json!({ "project_id": &*p.id, "workspace_id": &**s, "folder_id": folder.map(|f| &**f) })),
            None => Command::new("project_move_to_personal", json!({ "project_id": &*p.id })),
        };
        step.forward.push(at(f.workspace.as_ref(), f.folder.as_ref()));
        // (Todoist can't move one from a workspace into another, and one
        // that comes back is a new move: no Undo.)
        step.back.clear();
    } else if p.folder != f.folder && f.workspace.is_some() {
        step = step.and(folder_of(p, f.folder.as_ref()));
    } else if p.parent != f.parent {
        step = step.and(move_project(p, f.parent.as_ref()));
    }
    step
}

/// Puts a team's project in a folder, or outside them.
pub fn folder_of(p: &Project, to: Option<&Id>) -> Step {
    let set = |f: Option<&Id>, from: Option<&Id>| {
        let workspace = p.workspace.as_deref();
        match (f, from) {
            (Some(f), _) => Some(Command::new("folder_update", json!({ "id": &**f, "workspace_id": workspace, "add_project_ids": [&*p.id] }))),
            (None, Some(f)) => Some(Command::new("folder_update", json!({ "id": &**f, "workspace_id": workspace, "remove_project_ids": [&*p.id] }))),
            (None, None) => None,
        }
    };
    let mut step = Step::new(Did::Project);
    step.forward.extend(set(to, p.folder.as_ref()));
    step.back.extend(set(p.folder.as_ref(), to));
    step
}

pub fn add_folder(workspace: &str, name: &str) -> (Step, Id) {
    let id = new_id();
    (
        Step {
            did: Did::Folder,
            forward: vec![Command::making("folder_add", &id, json!({ "name": name, "workspace_id": workspace }))],
            back: vec![Command::new("folder_delete", json!({ "id": id, "workspace_id": workspace }))],
        },
        id.into(),
    )
}

pub fn rename_folder(f: &Folder, name: &str) -> Step {
    let to = |n: &str| Command::new("folder_update", json!({ "id": &*f.id, "workspace_id": &*f.workspace, "name": n }));
    Step::both(Did::Folder, to(name), to(&f.name))
}

pub fn delete_folder(f: &Folder) -> Step {
    Step { did: Did::Folder, forward: vec![Command::new("folder_delete", json!({ "id": &*f.id, "workspace_id": &*f.workspace }))], back: Vec::new() }
}

pub fn fold_workspace(id: &str, folded: bool) -> Step {
    let set = |on: bool| Command::new("workspace_update", json!({ "id": id, "is_collapsed": on }));
    Step::both(Did::Fold, set(folded), set(!folded))
}

pub fn move_project(p: &Project, under: Option<&Id>) -> Step {
    let to = |q: Option<&Id>| update("project_move", &p.id, json!({ "parent_id": q.map(|q| &**q) }));
    let mut step = Step::both(Did::Project, to(under), to(p.parent.as_ref()));
    if let Some(k) = &p.key {
        step.back.push(update("project_update", &p.id, json!({ "order_key": k })));
    }
    step
}

/// One field of a project.
pub fn set_project(p: &Project, key: &str, value: Value, was: Value) -> Step {
    Step::both(Did::Project, update("project_update", &p.id, json!({ key: value })), update("project_update", &p.id, json!({ key: was })))
}

/// Puts a project at a place among those beside it, under another when
/// that is where it was dropped.
pub fn place_project(w: &World, p: &Project, under: Option<&Id>, at: usize) -> Option<Step> {
    if under.is_some_and(|u| crate::command::under_project(w, &p.id).contains(u)) {
        return None;
    }
    let there = match &p.workspace {
        Some(s) => w.projects_in(s, p.folder.as_deref()),
        None => w.projects_under(under.map(|u| &**u)),
    };
    let beside: Vec<Slot> = there.iter().map(|p| Slot { id: p.id.clone(), key: p.key.clone(), order: p.order }).collect();
    let it = Slot { id: p.id.clone(), key: p.key.clone(), order: p.order };
    let mut step = if p.parent.as_ref() == under { Step::new(Did::Project) } else { move_project(p, under) };
    if step.is_empty() || at < beside.len() {
        step = step.and(order(Did::Project, &beside, it, at, "project_update", "project_reorder", "projects", "child_order"));
    }
    Some(step)
}

/// Archives a project with those under it, or brings one back. Todoist
/// brings back each alone, at the top and at the end, so taking an
/// archiving back says for each where it was.
pub fn archive_project(w: &World, p: &Project, archive: bool) -> Step {
    if !archive {
        return Step::both(Did::Archive, update("project_unarchive", &p.id, json!({})), update("project_archive", &p.id, json!({})));
    }
    let mut step = Step::new(Did::Archive);
    step.forward.push(update("project_archive", &p.id, json!({})));
    for q in crate::command::under_project(w, &p.id).iter().filter_map(|id| w.projects.get(id)).filter(|q| !q.archived) {
        step.back.push(update("project_unarchive", &q.id, json!({})));
        if let Some(parent) = &q.parent {
            step.back.push(update("project_move", &q.id, json!({ "parent_id": &**parent })));
        }
        if let Some(k) = &q.key {
            step.back.push(update("project_update", &q.id, json!({ "order_key": k })));
        }
    }
    step
}

pub fn delete_project(id: &str) -> Step {
    Step { did: Did::Delete, forward: vec![update("project_delete", id, json!({}))], back: Vec::new() }
}

/// "Copy of Kitchen": its sections and open tasks, without comments and
/// reminders, as Todoist does it.
pub fn duplicate_project(w: &World, p: &Project, name: &str) -> (Step, Id) {
    let form = ProjectForm {
        name: name.into(),
        description: p.description.clone(),
        color: p.color.clone(),
        icon: p.icon.clone(),
        parent: p.parent.clone(),
        workspace: p.workspace.clone(),
        folder: p.folder.clone(),
        view: p.view.clone(),
        favorite: false,
    };
    let (mut step, id) = add_project(&form);
    copy_tasks(w, w.roots(&p.id, None), &id, None, None, &mut step);
    for s in w.sections_of(&p.id) {
        let new = new_id();
        step.forward.push(Command::making("section_add", &new, json!({ "name": s.name, "project_id": &*id, "description": s.description })));
        copy_tasks(w, w.roots(&p.id, Some(&s.id)), &id, Some(new.into()), None, &mut step);
    }
    (step, id)
}

fn copy_tasks(w: &World, tasks: Vec<Arc<Task>>, project: &Id, section: Option<Id>, parent: Option<Id>, step: &mut Step) {
    for t in tasks {
        let new = New {
            title: t.title.clone(),
            description: t.description.clone(),
            due: t.due.clone(),
            deadline: t.deadline,
            minutes: t.duration.filter(|d| !d.days).map(|d| d.amount),
            priority: t.priority,
            labels: t.labels.clone(),
            project: Some(project.clone()),
            section: section.clone(),
            parent: parent.clone(),
            ..New::default()
        };
        let (one, id) = add(w, &new);
        step.forward.extend(one.forward);
        copy_tasks(w, w.children(&t.id), project, section.clone(), Some(id), step);
    }
}

pub fn add_section(project: &Id, name: &str, description: &str) -> (Step, Id) {
    let id = new_id();
    let mut a = json!({ "name": name, "project_id": &**project });
    if !description.is_empty() {
        a["description"] = json!(description);
    }
    (Step { did: Did::Section, forward: vec![Command::making("section_add", &id, a)], back: vec![update("section_delete", &id, json!({}))] }, id.into())
}

pub fn change_section(s: &Section, name: &str, description: &str) -> Step {
    if s.name == name && s.description == description {
        return Step::new(Did::Section);
    }
    Step::both(
        Did::Section,
        update("section_update", &s.id, json!({ "name": name, "description": description })),
        update("section_update", &s.id, json!({ "name": s.name, "description": s.description })),
    )
}

pub fn fold_section(s: &Section, folded: bool) -> Step {
    Step::both(Did::Fold, update("section_update", &s.id, json!({ "is_collapsed": folded })), update("section_update", &s.id, json!({ "is_collapsed": s.collapsed })))
}

pub fn place_section(w: &World, s: &Section, at: usize) -> Step {
    let all: Vec<Slot> = w.sections_of(&s.project).iter().map(|s| Slot { id: s.id.clone(), key: s.key.clone(), order: s.order }).collect();
    order(Did::Section, &all, Slot { id: s.id.clone(), key: s.key.clone(), order: s.order }, at, "section_update", "section_reorder", "sections", "section_order")
}

pub fn move_section(s: &Section, project: &Id) -> Step {
    Step::both(Did::Section, update("section_move", &s.id, json!({ "project_id": &**project })), update("section_move", &s.id, json!({ "project_id": &*s.project })))
}

/// Archiving a section completes its tasks. They stay completed when it
/// comes back, so this isn't something Undo can put right.
pub fn archive_section(s: &Section) -> Step {
    Step { did: Did::Archive, forward: vec![update("section_archive", &s.id, json!({}))], back: Vec::new() }
}

pub fn delete_section(id: &str) -> Step {
    Step { did: Did::Delete, forward: vec![update("section_delete", id, json!({}))], back: Vec::new() }
}

pub fn duplicate_section(w: &World, s: &Section, name: &str) -> (Step, Id) {
    let (mut step, id) = add_section(&s.project, name, &s.description);
    copy_tasks(w, w.roots(&s.project, Some(&s.id)), &s.project, Some(id.clone()), None, &mut step);
    (step, id)
}

pub fn add_label(name: &str, color: &str, favorite: bool) -> (Step, Id) {
    let id = new_id();
    let a = json!({ "name": name, "color": color, "is_favorite": favorite });
    (Step { did: Did::Label, forward: vec![Command::making("label_add", &id, a)], back: vec![update("label_delete", &id, json!({}))] }, id.into())
}

pub fn change_label(l: &Label, name: &str, color: &str, favorite: bool) -> Step {
    let (mut new, mut was) = (Map::new(), Map::new());
    for (k, a, b) in [("name", json!(l.name), json!(name)), ("color", json!(l.color), json!(color)), ("is_favorite", json!(l.favorite), json!(favorite))] {
        if a != b {
            new.insert(k.into(), b);
            was.insert(k.into(), a);
        }
    }
    if new.is_empty() {
        return Step::new(Did::Label);
    }
    Step::both(Did::Label, update("label_update", &l.id, Value::Object(new)), update("label_update", &l.id, Value::Object(was)))
}

pub fn place_label(w: &World, l: &Label, at: usize) -> Step {
    let all: Vec<Slot> = w.labels_in_order().iter().map(|l| Slot { id: l.id.clone(), key: l.key.clone(), order: l.order }).collect();
    place_named(Did::Label, &all, &l.id, at, "label_update", "label_update_orders")
}

/// Labels and filters: for these the whole order is one map.
fn place_named(did: Did, all: &[Slot], id: &Id, at: usize, update_kind: &str, orders_kind: &str) -> Step {
    if all.iter().all(|s| s.key.is_some())
        && let Some(it) = all.iter().find(|s| s.id == *id)
    {
        return order(did, all, Slot { id: id.clone(), key: it.key.clone(), order: it.order }, at, update_kind, orders_kind, "", "");
    }
    let mut ids: Vec<&Id> = all.iter().map(|s| &s.id).filter(|i| *i != id).collect();
    ids.insert(at.min(ids.len()), id);
    let map = |of: &mut dyn Iterator<Item = (&Id, i64)>| Command::new(orders_kind, json!({ "id_order_mapping": Value::Object(of.map(|(i, n)| (i.to_string(), json!(n))).collect()) }));
    Step::both(did, map(&mut ids.iter().enumerate().map(|(n, i)| (*i, n as i64 + 1))), map(&mut all.iter().map(|s| (&s.id, s.order))))
}

pub fn delete_label(id: &str) -> Step {
    Step { did: Did::Delete, forward: vec![update("label_delete", id, json!({}))], back: Vec::new() }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct FilterForm {
    pub name: String,
    pub query: String,
    pub description: String,
    pub color: String,
    pub favorite: bool,
    /// Only when it is made: a filter stays with its team.
    pub workspace: Option<Id>,
}

fn filter_kind(workspace: bool, what: &str) -> String {
    format!("{}filter_{what}", if workspace { "workspace_" } else { "" })
}

pub fn add_filter(f: &FilterForm) -> (Step, Id) {
    let id = new_id();
    let mut a = json!({ "name": f.name, "query": f.query, "color": f.color, "is_favorite": f.favorite });
    if !f.description.is_empty() {
        a["description"] = json!(f.description);
    }
    if let Some(s) = &f.workspace {
        a["workspace_id"] = json!(&**s);
    }
    let team = f.workspace.is_some();
    (Step { did: Did::Filter, forward: vec![Command::making(&filter_kind(team, "add"), &id, a)], back: vec![update(&filter_kind(team, "delete"), &id, json!({}))] }, id.into())
}

pub fn change_filter(f: &Filter, form: &FilterForm) -> Step {
    let (mut new, mut was) = (Map::new(), Map::new());
    for (k, a, b) in [
        ("name", json!(f.name), json!(form.name)),
        ("query", json!(f.query), json!(form.query)),
        ("description", json!(f.description), json!(form.description)),
        ("color", json!(f.color), json!(form.color)),
        ("is_favorite", json!(f.favorite), json!(form.favorite)),
    ] {
        if a != b {
            new.insert(k.into(), b);
            was.insert(k.into(), a);
        }
    }
    if new.is_empty() {
        return Step::new(Did::Filter);
    }
    let kind = filter_kind(f.workspace.is_some(), "update");
    Step::both(Did::Filter, update(&kind, &f.id, Value::Object(new)), update(&kind, &f.id, Value::Object(was)))
}

pub fn delete_filter(f: &Filter) -> Step {
    Step { did: Did::Filter, forward: vec![update(&filter_kind(f.workspace.is_some(), "delete"), &f.id, json!({}))], back: Vec::new() }
}

pub fn place_filter(w: &World, f: &Filter, at: usize) -> Step {
    let team = f.workspace.is_some();
    let all: Vec<Slot> = w.filters_in_order(f.workspace.as_deref()).iter().map(|f| Slot { id: f.id.clone(), key: f.key.clone(), order: f.order }).collect();
    place_named(Did::Filter, &all, &f.id, at, &filter_kind(team, "update"), &filter_kind(team, "update_orders"))
}

pub fn rename_shared_label(old: &str, new: &str) -> Step {
    let to = |a: &str, b: &str| Command::new("label_rename", json!({ "name_old": a, "name_new": b }));
    Step::both(Did::Label, to(old, new), to(new, old))
}

pub fn remove_shared_label(name: &str) -> Step {
    Step { did: Did::Label, forward: vec![Command::new("label_delete_occurrences", json!({ "name": name }))], back: Vec::new() }
}

/// Asks somebody into a project. Todoist sends the e-mail.
pub fn share(project: &str, email: &str, role: Option<&str>) -> Step {
    let mut a = json!({ "project_id": project, "email": email });
    if let Some(r) = role {
        a["role"] = json!(r);
    }
    Step { did: Did::Share, forward: vec![Command::new("share_project", a)], back: Vec::new() }
}

pub fn unshare(project: &str, p: &Person) -> Step {
    Step { did: Did::Share, forward: vec![Command::new("delete_collaborator", json!({ "project_id": project, "email": p.email }))], back: Vec::new() }
}

pub fn set_role(project: &str, person: &str, role: &str, was: Option<&str>) -> Step {
    let to = |r: &str| Command::new("project_change_role", json!({ "id": project, "user_id": person, "role": r }));
    Step { did: Did::Share, forward: vec![to(role)], back: was.map(to).into_iter().collect() }
}

pub fn leave_project(project: &str) -> Step {
    Step { did: Did::Share, forward: vec![Command::new("project_leave", json!({ "project_id": project }))], back: Vec::new() }
}

/// Says yes or no to an invitation.
pub fn answer(n: &Notice, yes: bool) -> Option<Step> {
    let (id, secret) = n.invitation.as_ref()?;
    let kind = match (n.kind.starts_with("workspace"), yes) {
        (false, true) => "accept_invitation",
        (false, false) => "reject_invitation",
        (true, true) => "biz_accept_invitation",
        (true, false) => "biz_reject_invitation",
    };
    let mut step = Step { did: Did::Share, forward: vec![Command::new(kind, json!({ "invitation_id": id, "invitation_secret": secret }))], back: Vec::new() };
    if n.unread {
        step.forward.push(Command::new("live_notifications_mark_read", json!({ "ids": [&*n.id] })));
    }
    Some(step)
}

pub fn read_notices(ids: &[Id], unread: bool) -> Step {
    let ids: Vec<&str> = ids.iter().map(|i| &**i).collect();
    let to = |unread: bool| Command::new(if unread { "live_notifications_mark_unread" } else { "live_notifications_mark_read" }, json!({ "ids": ids }));
    Step::both(Did::Notice, to(unread), to(!unread))
}

pub fn read_all_notices() -> Step {
    Step { did: Did::Notice, forward: vec![Command::new("live_notifications_mark_read_all", json!({}))], back: Vec::new() }
}

pub fn status(new: Option<&Status>, was: Option<&Status>) -> Step {
    let v = |s: Option<&Status>| json!({ "status": s.map(Status::json) });
    user(v(new), v(was))
}

/// The person's goals: tasks in a day and in a week, and the weekdays
/// (from 1) that don't count.
pub fn goals(fields: Value) -> Step {
    Step { did: Did::Settings, forward: vec![Command::new("update_goals", fields)], back: Vec::new() }
}

/// A place goes back to how Todoist shows it by itself.
pub fn reset_view(w: &World, kind: &str, object: Option<&str>) -> Step {
    let mut step = Step::new(Did::Display);
    let Some(was) = w.views.get(crate::model::ViewOption::name(kind, object).as_str()) else { return step };
    let mut a = json!({ "view_type": kind });
    if let Some(o) = object {
        a["object_id"] = json!(o);
    }
    step.back = view(w, kind, object, was.json()).forward;
    step.forward.push(Command::new("view_options_delete", a));
    step
}

/// How this person looks at a shared project becomes how everybody does
/// who hasn't set a way of their own.
pub fn view_for_all(w: &World, project: &str, mode: &str, v: &ViewOption) -> Step {
    let mut a = json!({
        "project_id": project, "view_mode": mode, "grouped_by": v.grouped_by, "sorted_by": v.sorted_by, "sort_order": if v.descending { "desc" } else { "asc" },
        "show_completed_tasks": v.show_completed, "filtered_by": v.filtered_by, "calendar_settings": v.calendar.json()
    });
    let was = w.views.get(crate::model::ViewOption::name("", Some(project)).as_str()).map(|v| v.columns.clone()).unwrap_or_default();
    if v.columns != was {
        a["property_settings"] = v.columns.from(&was);
    }
    Step { did: Did::Display, forward: vec![Command::new("project_view_options_defaults_set", a)], back: Vec::new() }
}

/// How a place is looked at. `kind` and `object` are Todoist's names for
/// it.
pub fn view(w: &World, kind: &str, object: Option<&str>, fields: Value) -> Step {
    let name = crate::model::ViewOption::name(kind, object);
    // (The first change to a project that has a view for everybody begins
    // with that one, or the rest of it would be gone.)
    let of_all = || w.views.get(crate::model::ViewOption::name("", object).as_str()).filter(|_| kind.eq_ignore_ascii_case("project"));
    let mut fields = fields;
    let was = match (w.views.get(name.as_str()), of_all()) {
        (None, Some(all)) => {
            let mut whole = all.json();
            // (Its columns follow, with the change in them.)
            whole.as_object_mut().and_then(|m| m.remove("property_settings"));
            let mut columns = all.columns.clone();
            for (k, v) in fields.as_object().into_iter().flatten() {
                match k.as_str() {
                    "property_settings" => columns.take(v),
                    _ => whole[k] = v.clone(),
                }
            }
            if columns != Default::default() {
                whole["property_settings"] = columns.json();
            }
            fields = whole;
            (**all).clone()
        }
        // (Todoist keeps what a view was before it was put back, and the
        // next change to it brings all of that back. So the first change
        // says the rest as well.)
        (None, None) => {
            let mut whole = json!({ "sorted_by": null, "sort_order": "asc", "grouped_by": null, "filtered_by": null, "show_completed_tasks": false, "view_mode": "list", "deadline": null, "calendar_settings": null, "property_settings": null });
            for (k, v) in fields.as_object().into_iter().flatten() {
                whole[k] = v.clone();
            }
            fields = whole;
            ViewOption::default()
        }
        (own, _) => own.map(|v| (**v).clone()).unwrap_or_default(),
    };
    let with = |fields: Value| {
        let mut a = json!({ "view_type": kind });
        if let Some(o) = object {
            a["object_id"] = json!(o);
        }
        for (k, v) in fields.as_object().into_iter().flatten() {
            a[k] = v.clone();
        }
        Command::new("view_options_set", a)
    };
    let mut old = Map::new();
    for k in fields.as_object().into_iter().flat_map(|m| m.keys()) {
        old.insert(
            k.clone(),
            match k.as_str() {
                // (Null is the place's own way: Today has one of its own.)
                "sorted_by" => json!(was.sorted_by),
                "sort_order" => json!(if was.descending { "desc" } else { "asc" }),
                "show_completed_tasks" => json!(was.show_completed),
                "view_mode" => json!(was.mode.as_deref().unwrap_or("list")),
                "grouped_by" => json!(was.grouped_by),
                "filtered_by" => json!(was.filtered_by),
                "deadline" => json!(was.deadline),
                "calendar_settings" => was.calendar.json(),
                "property_settings" => was.columns.back(&fields[k]),
                _ => Value::Null,
            },
        );
    }
    Step::both(Did::Display, with(fields), with(Value::Object(old)))
}

pub fn user(fields: Value, was: Value) -> Step {
    Step::both(Did::Settings, Command::new("user_update", fields), Command::new("user_update", was))
}

pub fn reset_subtasks(on: bool) -> Step {
    let set = |on: bool| Command::new("user_settings_update", json!({ "reset_recurring_subtasks": on }));
    Step::both(Did::Settings, set(on), set(!on))
}

/// The steps that can be taken back, and brought again. A step that was
/// sent already is taken back by sending the opposite; one that is still
/// waiting is taken out of the queue.
#[derive(Debug, Default)]
pub struct History {
    done: Vec<Step>,
    undone: Vec<Step>,
}

/// What to do with the store for an Undo.
#[derive(Debug, Clone, PartialEq)]
pub struct Back {
    /// Take these out of the queue, if they are all still there.
    pub withdraw: Vec<String>,
    /// Else send these.
    pub send: Vec<Command>,
}

impl History {
    /// The steps as text, for a window that is started anew by an update.
    pub fn save(&self) -> Value {
        let commands = |all: &[Command]| -> Vec<Value> { all.iter().map(|c| json!({ "uuid": c.uuid, "type": c.kind, "args": c.args, "temp_id": c.temp_id })).collect() };
        let steps = |all: &[Step]| -> Vec<Value> { all.iter().map(|s| json!({ "did": s.did as u8, "forward": commands(&s.forward), "back": commands(&s.back) })).collect() };
        json!({ "done": steps(&self.done), "undone": steps(&self.undone) })
    }

    pub fn restore(v: &Value) -> History {
        let list = |v: &Value, key: &str| v.get(key).and_then(Value::as_array).cloned().unwrap_or_default();
        let commands = |v: &Value, key: &str| -> Vec<Command> {
            list(v, key)
                .iter()
                .filter_map(|c| {
                    Some(Command {
                        uuid: c.get("uuid")?.as_str()?.into(),
                        kind: c.get("type")?.as_str()?.into(),
                        args: c.get("args")?.clone(),
                        temp_id: c.get("temp_id").and_then(Value::as_str).map(str::to_owned),
                    })
                })
                .collect()
        };
        let steps = |key: &str| -> Vec<Step> {
            list(v, key).iter().filter_map(|s| Some(Step { did: *Did::ALL.get(s.get("did")?.as_u64()? as usize)?, forward: commands(s, "forward"), back: commands(s, "back") })).collect()
        };
        History { done: steps("done"), undone: steps("undone") }
    }

    pub fn push(&mut self, step: Step) {
        if step.back.is_empty() {
            return;
        }
        self.undone.clear();
        self.done.push(step);
        if self.done.len() > 200 {
            self.done.remove(0);
        }
    }

    pub fn undo_name(&self) -> Option<Did> {
        self.done.last().map(|s| s.did)
    }

    pub fn redo_name(&self) -> Option<Did> {
        self.undone.last().map(|s| s.did)
    }

    pub fn undo(&mut self) -> Option<Back> {
        let step = self.done.pop()?;
        Some(self.back(step))
    }

    /// Takes back that one task was completed, also when other steps came
    /// after it or other tasks were completed with it. Those stay done.
    /// `now` gives the real ID of something that was made here.
    pub fn undo_completing(&mut self, id: &str, now: &dyn Fn(&str) -> Id) -> Option<Back> {
        let id = now(id);
        let about = |c: &Command| c.about().map(|i| now(&i));
        let i = self.done.iter().rposition(|s| s.did == Did::Complete && s.forward.iter().any(|c| about(c).as_ref() == Some(&id)))?;
        let step = self.done.remove(i);
        let tops: Vec<Id> = step.forward.iter().filter_map(about).collect();
        let (mut mine, mut others) = (Step::new(step.did), Step::new(step.did));
        for c in step.forward {
            if about(&c).as_ref() == Some(&id) { &mut mine } else { &mut others }.forward.push(c);
        }
        // (What takes a task back begins with the task, and what was under it
        // follows.)
        let mut its = false;
        for c in step.back {
            if let Some(top) = about(&c).filter(|i| tops.contains(i)) {
                its = top == id;
            }
            if its { &mut mine } else { &mut others }.back.push(c);
        }
        if !others.is_empty() {
            self.done.insert(i, others);
        }
        Some(self.back(mine))
    }

    fn back(&mut self, step: Step) -> Back {
        let send = step.back.iter().map(fresh).collect();
        let back = Back { withdraw: step.forward.iter().map(|c| c.uuid.clone()).collect(), send };
        self.undone.push(step);
        back
    }

    /// The commands of the step that was taken back last, to be done
    /// again: as new ones, for Todoist may have carried out the first.
    /// `now` gives the real ID of something that was made here.
    pub fn redo(&mut self, now: &dyn Fn(&str) -> Id) -> Option<Vec<Command>> {
        let mut step = self.undone.pop()?;
        let mut renamed: Vec<(String, String)> = Vec::new();
        for c in &mut step.forward {
            c.uuid = new_id();
            for (old, new) in &renamed {
                c.rename(old, new);
            }
            if let Some(t) = &mut c.temp_id {
                let new = new_id();
                let old = std::mem::replace(t, new.clone());
                // (A later change may have been written under either ID.)
                let real = now(&old).to_string();
                if real != old {
                    renamed.push((real, new.clone()));
                }
                renamed.push((old, new));
            }
        }
        // What came after it may be about what it made.
        for (old, new) in &renamed {
            for s in self.undone.iter_mut().chain(std::iter::once(&mut step)) {
                for c in s.forward.iter_mut().chain(s.back.iter_mut()) {
                    c.rename(old, new);
                }
            }
        }
        let again = step.forward.clone();
        self.done.push(step);
        Some(again)
    }
}

/// The same command under a new ID, and what it makes under one too.
fn fresh(c: &Command) -> Command {
    Command { uuid: new_id(), temp_id: c.temp_id.as_ref().map(|_| new_id()), ..c.clone() }
}
