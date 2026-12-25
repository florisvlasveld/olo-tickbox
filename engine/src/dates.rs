//! What a calendar shows of a place: the tasks that are due, the
//! deadlines, the days a repeat comes again, and what was completed, each
//! on its day. And the tasks to plan: those that are late and those
//! without a date.

use std::sync::Arc;

use jiff::{
    Zoned,
    civil::{Date, Time},
};

use crate::{
    look::Only,
    model::{Task, World},
    places::{Look, Place},
    when::{self, Context, plus},
};

/// Why a task stands on a day.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Why {
    Due,
    Deadline,
    /// A repeating task comes back this day.
    Later,
    Done,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Dated {
    pub task: Arc<Task>,
    pub why: Why,
    pub day: Date,
    /// How many days it takes: one, unless its duration is in days.
    pub days: i32,
    pub time: Option<Time>,
    /// How long it takes, for one with a time that says so.
    pub minutes: Option<i64>,
}

#[derive(Debug, Clone, Default)]
pub struct Dates {
    /// By day, those without a time first.
    pub on: Vec<Dated>,
    pub late: Vec<Arc<Task>>,
    pub bare: Vec<Arc<Task>>,
}

/// What `place` has from `from` until before `to`.
pub fn dated(w: &World, place: &Place, look: &Look, from: Date, to: Date, now: &Zoned) -> Dates {
    let (tz, today) = (now.time_zone(), now.date());
    let context = Context::new(now.clone(), &w.user);
    let against = crate::filter::Against::new(w, now);
    let only = Only::of(place, w).nodes(&context);
    // (A filter's parts are one here.)
    let parts: Vec<_> = match place {
        Place::Filter(id) => w.filters.get(id).map(|f| crate::filter::read(&f.query, &context)).unwrap_or_default().into_iter().filter_map(|p| p.what.ok()).collect(),
        _ => Vec::new(),
    };
    let project = place.project(w).cloned();
    let here = |t: &Task| {
        (match place {
            Place::Inbox | Place::Project(_) => Some(&t.project) == project.as_ref(),
            Place::Today | Place::Upcoming => w.listed(t) && w.mine(t),
            Place::Label(l) => w.listed(t) && t.labels.contains(l),
            Place::Mine => w.listed(t) && t.responsible.as_ref() == Some(&w.user.id),
            Place::Filter(_) => w.listed(t) && parts.iter().any(|n| against.holds(n, t)),
            _ => false,
        }) && only.iter().all(|n| against.holds(n, t))
    };
    let mut all = Dates::default();
    let within = |d: Date, days: i32| d < to && plus(d, days) > from;
    for t in w.tasks.values().filter(|t| !t.checked && here(t)) {
        let day = t.day(tz);
        match day {
            None => all.bare.push(t.clone()),
            Some(d) if d < today => all.late.push(t.clone()),
            _ => {}
        }
        let time = t.due.as_ref().and_then(|d| d.at.as_ref()).and_then(|a| a.time(tz));
        let days = t.duration.filter(|d| d.days).map_or(1, |d| d.amount.clamp(1, 366) as i32);
        let minutes = t.duration.filter(|d| !d.days).map(|d| d.amount);
        let one = |why: Why, day: Date| Dated { task: t.clone(), why, day, days, time, minutes };
        if let Some(d) = day.filter(|d| within(*d, days)) {
            all.on.push(one(Why::Due, d));
        }
        if let Some(d) = t.deadline.filter(|d| Some(*d) != day && within(*d, 1)) {
            all.on.push(Dated { task: t.clone(), why: Why::Deadline, day: d, days: 1, time: None, minutes: None });
        }
        if let (Some(due), Some(mut d)) = (t.due.as_ref().filter(|d| d.recurring), day)
            && let Some(repeat) = repeat(due, now, w)
        {
            // (A repeat that is late comes next after today, whatever day
            // its rule would give before.)
            for _ in 0..400 {
                let Some(next) = repeat.next(d).filter(|n| *n > d && *n < to) else { break };
                if next >= from && next > today {
                    all.on.push(one(Why::Later, next));
                }
                d = next;
            }
        }
    }
    if look.show_completed {
        for t in w.done.values().filter(|t| here(t)) {
            let Some(at) = t.completed.map(|c| c.to_zoned(tz.clone()).date()).filter(|d| within(*d, 1)) else { continue };
            // (At its hour when it was done on its day.)
            let time = t.due.as_ref().and_then(|d| d.at.as_ref()).filter(|a| a.day(tz) == at).and_then(|a| a.time(tz));
            all.on.push(Dated { task: t.clone(), why: Why::Done, day: at, days: 1, time, minutes: t.duration.filter(|d| !d.days).map(|d| d.amount) });
        }
    }
    let weight = |t: &Task| (t.p(), t.day_order, t.order);
    all.on.sort_by(|a, b| (a.day, a.time, a.why, weight(&a.task), &a.task.id).cmp(&(b.day, b.time, b.why, weight(&b.task), &b.task.id)));
    all.late.sort_by(|a, b| (a.day(tz), weight(a), &a.id).cmp(&(b.day(tz), weight(b), &b.id)));
    all.bare.sort_by(|a, b| (weight(a), &a.id).cmp(&(weight(b), &b.id)));
    all
}

/// The rule of a repeating date, when its words are read here.
fn repeat(due: &crate::model::Due, now: &Zoned, w: &World) -> Option<when::Repeat> {
    let c = Context { lang: due.lang.clone(), ..Context::new(now.clone(), &w.user) };
    match when::read(&due.string, &c)?.what {
        when::What::Repeat(_, _, r) => Some(r),
        _ => None,
    }
}
