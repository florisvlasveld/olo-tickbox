//! Which reminder rings when. The service asks for the next one and
//! sleeps until then.

use jiff::{Zoned, tz::TimeZone};

use std::{collections::HashMap, sync::Arc};

use crate::model::{About, Id, Notice, Remind, World};

#[derive(Debug, Clone, PartialEq)]
pub struct Ring {
    /// Names this ringing: the reminder and its moment, so that a
    /// repeating task's reminder rings again at its next date.
    pub key: String,
    pub task: Id,
    /// Seconds since 1970.
    pub at: i64,
}

/// Every reminder of this person's with a moment, in order. Those by
/// place ring on phones only.
pub fn rings(w: &World, tz: &TimeZone) -> Vec<Ring> {
    let mut all: Vec<Ring> = w
        .reminders
        .values()
        .filter(|r| r.who.as_ref().is_none_or(|u| *u == w.user.id))
        .filter_map(|r| {
            let t = w.tasks.get(&r.task).filter(|t| w.listed(t) && !t.closing)?;
            let at = match &r.when {
                // (A task without a time has nothing to count back from.)
                Remind::Before(m) => t.due.as_ref()?.at.as_ref()?.moment(tz)?.as_second() - m * 60,
                Remind::At(d) => d.at.as_ref()?.moment(tz)?.as_second(),
                Remind::Place(_) => return None,
            };
            // (Two reminders of one task at one moment ring once.)
            Some(Ring { key: format!("{}@{at}", t.id), task: t.id.clone(), at })
        })
        .collect();
    all.sort_by(|a, b| (a.at, &a.key).cmp(&(b.at, &b.key)));
    all.dedup_by(|a, b| a.key == b.key);
    all
}

/// What the service does now: which ring, and when to look again.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Now {
    pub ring: Vec<Ring>,
    pub next: Option<i64>,
}

/// A reminder older than this isn't shown any more: the computer was off
/// for longer than anyone wants to be reminded of.
const TOO_OLD: i64 = 3 * 24 * 60 * 60;

/// `shown` has the reminders already shown, and until when each is
/// snoozed; `since` is when the account was signed in here, before which
/// nothing rings.
pub fn now(w: &World, shown: &HashMap<String, Option<i64>>, since: i64, now: &Zoned) -> Now {
    let t = now.timestamp().as_second();
    let mut out = Now::default();
    let mut later = |at: i64| out.next = Some(out.next.map_or(at, |n| n.min(at)));
    let mut ring = Vec::new();
    for r in rings(w, now.time_zone()) {
        match shown.get(&r.key) {
            None if r.at > t => later(r.at),
            None if r.at >= since && r.at > t - TOO_OLD => ring.push(r),
            Some(Some(until)) if *until > t => later(*until),
            Some(Some(_)) => ring.push(r),
            _ => {}
        }
    }
    out.ring = ring;
    out
}

/// The name a notice is written down under once it was shown.
pub fn notice_key(id: &str) -> String {
    format!("notice {id}")
}

/// What others did since the account was signed in here (`since`) that
/// nobody saw yet and no notification told, the oldest first, and when to
/// look again. While the person's status holds notifications back they
/// wait.
pub fn notices(w: &World, shown: &HashMap<String, Option<i64>>, since: i64, about: &[About], now: &Zoned) -> (Vec<Arc<Notice>>, Option<i64>) {
    let t = now.timestamp().as_second();
    if let Some(s) = w.user.status.as_ref().filter(|s| s.quiet) {
        let until = s.until.map(|u| u.as_second());
        if until.is_none_or(|u| u > t) {
            return (Vec::new(), until);
        }
    }
    let mut next = None;
    let mut found: Vec<_> = (w.notices.values())
        .filter(|n| n.unread && n.about().is_some_and(|a| about.contains(&a)) && n.at.is_some_and(|at| at.as_second() >= since.max(t - TOO_OLD)))
        .filter(|n| match shown.get(&notice_key(&n.id)) {
            None => true,
            Some(Some(until)) if *until > t => {
                next = Some(next.map_or(*until, |n: i64| n.min(*until)));
                false
            }
            Some(again) => again.is_some(),
        })
        .cloned()
        .collect();
    found.sort_by(|a, b| (a.at, &a.id).cmp(&(b.at, &b.id)));
    (found, next)
}

/// Until when a snooze lasts that says "Tomorrow Morning".
pub fn tomorrow_morning(now: &Zoned) -> i64 {
    let day = crate::when::plus(now.date(), 1);
    day.at(9, 0, 0, 0).to_zoned(now.time_zone().clone()).map_or_else(|_| now.timestamp().as_second() + 24 * 3600, |z| z.timestamp().as_second())
}
