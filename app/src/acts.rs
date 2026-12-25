//! What a person does to one task or to several, whichever window it was
//! asked in: a menu, a key, a panel, a card's field or the command line.

use std::sync::Arc;

use jiff::{Zoned, civil::Date};
use tickbox_core::{
    Id, World,
    edit::{self, Did, Step, To},
    model::{At, Due, Duration, Remind, Task},
    when,
};

use crate::{say, words::w};

#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    Complete,
    Uncomplete,
    /// Ends a repeating task.
    ForGood,
    /// Another date, or none. A repeat is given up for it.
    Due(Option<Due>),
    /// Another day: the time and the repeat stay.
    Day(Date),
    /// Another day and time, or a day without a time. The repeat stays.
    Slot(Date, Option<jiff::civil::Time>),
    /// A repeating task to its next date, another to tomorrow.
    Postpone,
    Deadline(Option<Date>),
    /// In minutes.
    Duration(Option<i64>),
    /// 1 the most urgent, 4 none.
    Priority(u8),
    Label(String, bool),
    /// Whose it is to do.
    Assign(Option<Id>),
    Move(To),
    Remind(Remind),
    DropReminder(Id),
    Duplicate,
    Delete,
}

/// The tasks to do it to, without those that go along with one above them.
fn tops(w: &World, ids: &[Id]) -> Vec<Id> {
    let above = |id: &Id| {
        let mut up = w.tasks.get(id).and_then(|t| t.parent.clone());
        let mut n = 0;
        while let Some(p) = up {
            if ids.contains(&p) {
                return true;
            }
            up = w.tasks.get(&p).and_then(|t| t.parent.clone());
            n += 1;
            if n > 20 {
                break;
            }
        }
        false
    };
    ids.iter().filter(|id| !above(id)).cloned().collect()
}

/// The due date of a task put on another day.
pub fn on_day(t: &Task, day: Date, now: &Zoned) -> Due {
    match &t.due {
        Some(d) => {
            let at = d.at.as_ref().map_or(At::Day(day), |a| a.on(day, now.time_zone()));
            if d.recurring { Due { at: Some(at), ..d.clone() } } else { Due::on(at) }
        }
        None => Due::on(At::Day(day)),
    }
}

/// `act` done to `ids`, as one step for Undo.
pub fn step(world: &World, ids: &[Id], act: &Act, now: &Zoned) -> Step {
    let each = |did: Did, ids: &[Id], f: &dyn Fn(&Task) -> Step| Step::all(did, ids.iter().filter_map(|id| world.tasks.get(id)).map(|t| f(t)));
    let none = Step::new;
    match act {
        Act::Complete => {
            let one = |t: &Task| if t.uncompletable() || t.closing { none(Did::Complete) } else { edit::complete(world, t) };
            each(Did::Complete, &tops(world, ids), &one)
        }
        Act::ForGood => each(Did::Complete, &tops(world, ids), &|t| edit::complete_for_good(world, t)),
        Act::Uncomplete => Step::all(Did::Uncomplete, ids.iter().filter_map(|id| world.done.get(id)).map(|t| edit::uncomplete(t))),
        Act::Due(d) => each(Did::Date, ids, &|t| if t.due == *d { none(Did::Date) } else { edit::due(world, t, d.clone()) }),
        Act::Day(day) => each(Did::Date, ids, &|t| {
            let d = Some(on_day(t, *day, now));
            if t.due == d { none(Did::Date) } else { edit::due(world, t, d) }
        }),
        Act::Slot(day, time) => each(Did::Date, ids, &|t| {
            let had = t.due.as_ref().and_then(|d| d.at.clone()).unwrap_or(At::Day(*day));
            let at = had.at(*day, *time, now.time_zone());
            let d = Some(match &t.due {
                Some(d) if d.recurring => Due { at: Some(at), ..d.clone() },
                _ => Due::on(at),
            });
            if t.due == d { none(Did::Date) } else { edit::due(world, t, d) }
        }),
        Act::Postpone => each(Did::Date, ids, &|t| {
            let next = t.due.as_ref().and_then(|d| Some(Due { at: Some(when::postponed(d, now)?), ..d.clone() }));
            next.map_or(none(Did::Date), |d| edit::due(world, t, Some(if d.recurring { d } else { Due::on(d.at.clone().expect("just given")) })))
        }),
        Act::Deadline(d) => each(Did::Deadline, ids, &|t| if t.deadline == *d { none(Did::Deadline) } else { edit::deadline(t, *d) }),
        Act::Duration(m) => each(Did::Duration, ids, &|t| {
            let d = m.map(Duration::minutes);
            if t.duration == d { none(Did::Duration) } else { edit::duration(t, d) }
        }),
        Act::Priority(p) => {
            let api = 5 - (*p).clamp(1, 4);
            each(Did::Priority, ids, &|t| if t.priority == api { none(Did::Priority) } else { edit::priority(t, api) })
        }
        Act::Label(name, on) => {
            let mut all = Step::new(Did::Labels);
            for t in ids.iter().filter_map(|id| world.tasks.get(id)).filter(|t| t.labels.contains(name) != *on) {
                let mut one = edit::label(world, t, name, *on);
                // (A new label is made once.)
                if !all.is_empty() {
                    one.forward.retain(|c| c.kind != "label_add");
                }
                all = all.and(one);
            }
            all
        }
        Act::Assign(who) => {
            let may = |t: &&Arc<Task>| who.as_ref().is_none_or(|p| world.assignable(&t.project).iter().any(|x| x.id == *p));
            Step::all(Did::Assign, ids.iter().filter_map(|id| world.tasks.get(id)).filter(|t| t.responsible != *who).filter(may).map(|t| edit::assign(t, who.as_ref())))
        }
        Act::Move(to) => Step::all(Did::Move, tops(world, ids).iter().filter_map(|id| world.tasks.get(id)).filter(|t| To::of(t) != *to).filter_map(|t| edit::move_to(world, t, to, None))),
        Act::Remind(r) => each(Did::Reminder, ids, &|t| edit::remind(t, r)),
        Act::DropReminder(id) => edit::drop_reminder(world, id),
        Act::Duplicate => each(Did::Duplicate, &tops(world, ids), &|t| edit::duplicate(world, t).0),
        Act::Delete => each(Did::Delete, &tops(world, ids), &|t| edit::delete(t)),
    }
}

/// What a step was called, for “Undo Complete”.
pub fn name(d: Did) -> olo_kit::SharedString {
    match d {
        Did::Add => w("New Task"),
        Did::Change => w("Typing"),
        Did::Complete => w("Complete"),
        Did::Uncomplete => w("Reopen"),
        Did::Date => w("Date"),
        Did::Deadline => w("Deadline"),
        Did::Duration => w("Duration"),
        Did::Priority => w("Priority"),
        Did::Labels => w("Labels"),
        Did::Move => w("Move"),
        Did::Reorder => w("Reorder"),
        Did::Delete => w("Delete"),
        Did::Duplicate => w("Duplicate"),
        Did::Comment => w("Comment"),
        Did::Reminder => w("Reminder"),
        Did::Fold => w("Fold"),
        Did::Project => w("Project"),
        Did::Section => w("Section"),
        Did::Label => w("Label"),
        Did::Display => w("Display"),
        Did::Settings => w("Settings"),
        Did::Archive => w("Archive"),
        Did::Filter => w("Filter"),
        Did::Assign => w("Assign"),
        Did::Folder => w("Folder"),
        Did::Share => w("Share"),
        Did::Notice => w("Mark as Read"),
        Did::Reaction => w("Reaction"),
    }
}

/// The page of a task or a project on Todoist's site.
pub fn address(kind: &str, id: &str) -> String {
    format!("https://app.todoist.com/app/{kind}/{id}")
}

/// Tasks as text to paste elsewhere: a line each, those under one
/// indented, with the date.
pub fn as_text(world: &World, ids: &[Id], now: &Zoned) -> String {
    fn one(world: &World, t: &Task, depth: usize, now: &Zoned, out: &mut String) {
        let when = t.due.as_ref().map(|d| format!(" ({})", crate::words::due(d, now))).unwrap_or_default();
        out.push_str(&format!("{}- {}{when}\n", "  ".repeat(depth), t.name()));
        for k in world.children(&t.id) {
            one(world, &k, depth + 1, now, out);
        }
    }
    let mut out = String::new();
    for id in tops(world, ids) {
        if let Some(t) = world.tasks.get(&id).or_else(|| world.done.get(&id)) {
            one(world, t, 0, now, &mut out);
        }
    }
    out.trim_end().to_owned()
}

/// Why one more of something can't be made, if it can't.
pub fn no_room_for_project(w_: &World, workspace: Option<&Id>) -> Option<String> {
    let most = workspace.and_then(|s| w_.workspaces.get(s)).map_or(w_.limits.projects, |s| s.limits.projects);
    let n = w_.projects.values().filter(|p| !p.archived && !p.inbox && p.workspace.as_ref() == workspace).count() as i64;
    (n >= most).then(|| say!("Your plan has {} projects. Archive one, or change the plan in Todoist.", most))
}

pub fn no_room_for_filter(w_: &World, workspace: Option<&Id>) -> Option<String> {
    let most = workspace.and_then(|s| w_.workspaces.get(s)).map_or(w_.limits.filters, |s| s.limits.team_filters);
    let n = w_.filters.values().filter(|f| f.workspace.as_ref() == workspace).count() as i64;
    (n >= most).then(|| if most == 0 { w("Your plan has no filters.").into() } else { say!("Your plan has {} filters.", most) })
}

pub fn no_room_for_section(w_: &World, project: &str) -> Option<String> {
    let name = w_.projects.get(project).map(|p| p.name.clone()).unwrap_or_default();
    (w_.sections_of(project).len() as i64 >= w_.limits_of(project).sections).then(|| say!("{} has {} sections, the most Todoist allows.", name, w_.limits_of(project).sections))
}

pub fn no_room_for_task(w_: &World, project: &str) -> Option<String> {
    let n = w_.tasks.values().filter(|t| *t.project == *project).count() as i64;
    let name = w_.projects.get(project).map(|p| p.name.clone()).unwrap_or_default();
    (n >= w_.limits_of(project).tasks).then(|| say!("{} has {} open tasks, the most Todoist allows.", name, w_.limits_of(project).tasks))
}
