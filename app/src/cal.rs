//! A place as a calendar: a week, three days or a day by the hour with
//! what has no time above it, or a month. Tasks are dragged to another
//! day or hour, their foot is dragged for how long they take, and a drag
//! over empty hours makes a new one.

use std::{cell::Cell, rc::Rc, sync::Arc};

use jiff::{
    ToSpan as _,
    civil::{Date, Time},
};
use olo_kit::{
    Bounds, Cx, Element, InteractiveElement as _, IntoElement as _, Menu, MouseButton, MouseDownEvent, MouseMoveEvent, Painter, ParentElement as _, Pixels, Point, ScrollHandle, Styled as _,
    View as _, agent, canvas, div, metrics as m, point, px, size, style, theme,
    widgets::{SCROLL_BAR, ScrollView},
};
use olo_theme::{Palette, Rgba, mix};
use tickbox_core::{
    Id,
    dates::{self, Dated, Why},
    model::{Task, Tint},
    places::Look,
    when::{plus, weekday},
};

use crate::{
    acts::Act,
    card, list,
    marks::{self, Mark},
    motion, say,
    sizes::{Sizes, sized},
    win::{Main, Spot, with_command},
    words::{self, count, w},
};

/// The least width of the column of hours, left of the days.
const GUTTER: f32 = 54.0;
/// How many rows what has no time takes, before “3 more”.
const MOST: usize = 4;
const PLAN: f32 = 220.0;
/// How wide the place is for the list of what to plan to fit beside it.
pub const ROOM_FOR_PLAN: f32 = 640.0;
/// The least width of a day: fewer show in a narrow window.
const LEAST: f32 = 66.0;
/// Under this the header has no room for which days show.
const SMALL: f32 = 532.0;
/// A block under this has no circle: its edge has the colour.
const SLIM: f32 = 60.0;
const CIRCLE: f32 = 12.0;
/// A block's corners.
const ROUND: f32 = 3.0;
const SNAP: i32 = 15;
const DAY: i32 = 24 * 60;

/// Something without a time: its row, and how many days it runs on.
#[derive(Clone, Copy)]
struct Bar {
    item: usize,
    col: usize,
    span: usize,
    row: usize,
}

/// Something with a time: from which minute to which, and beside how many
/// others.
#[derive(Clone, Copy)]
struct Slab {
    item: usize,
    col: usize,
    from: i32,
    to: i32,
    lane: usize,
    lanes: usize,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Target {
    Day(Date),
    Minute(Date, i32),
    /// The list at the right: no date.
    Plan,
}

#[derive(Clone, Copy, PartialEq)]
enum Doing {
    /// A task goes to another day or hour; `grab` is how many minutes
    /// from its top it was taken.
    Move { why: Why, grab: i32, minutes: i32 },
    /// Its foot goes to another minute.
    Foot(Date, i32),
    /// A new one, from here.
    New(Date, i32),
}

pub struct Drag {
    id: Option<Id>,
    what: Doing,
    from: Point<Pixels>,
    at: Option<Point<Pixels>>,
    to: Option<Target>,
}

#[derive(Clone, Copy, PartialEq)]
enum Hit {
    /// A task, and what of it: its circle, or its foot.
    Item(usize, Part),
    More(usize),
    Day(Date),
    Minute(Date, i32),
    Plan(usize),
    /// The list's empty part.
    Beside,
}

#[derive(Clone, Copy, PartialEq)]
enum Part {
    Circle,
    Body,
    Foot,
}

#[derive(Default)]
pub struct State {
    /// The day the person went to; today when none.
    pub from: Option<Date>,
    /// Whether the list of what to plan shows (Settings has it).
    plan: bool,
    first: Date,
    /// Columns, and weeks in a month.
    cols: usize,
    weeks: usize,
    month: bool,
    items: Vec<Dated>,
    bars: Vec<Bar>,
    slabs: Vec<Slab>,
    /// Rows used by what has no time, with those that aren't shown.
    rows: usize,
    /// The row of a new task's line, under what its day has.
    fresh: usize,
    /// Whether what has no time has two lines.
    tall: bool,
    late: Vec<Arc<Task>>,
    bare: Vec<Arc<Task>>,
    digest: u64,
    scroll: ScrollHandle,
    /// A month whose weeks don't all fit.
    month_scroll: ScrollHandle,
    beside: ScrollHandle,
    pub drag: Option<Drag>,
    hover: Option<Hit>,
    /// Where the days' names and the rows under them are in the window
    /// (in a month: where its weeks are), and the hours that show.
    head: Rc<Cell<Bounds<Pixels>>>,
    grid: Rc<Cell<Bounds<Pixels>>>,
    side: Rc<Cell<Bounds<Pixels>>>,
    wide: f32,
    high: f32,
    /// The column of hours: as wide as “all day” is in this language.
    gutter: f32,
    placed: bool,
}

/// The least height of a week in a month: its number and a task.
fn week_least() -> f32 {
    sized().number() + 1.0 + step_down()
}

/// From one task without a time to the next below it.
fn step_down() -> f32 {
    sized().block() + 2.0
}

/// A block with two lines.
fn tall() -> f32 {
    sized().block() + sized().block_line()
}

impl State {
    /// Another place opens.
    pub fn leave(&mut self) {
        (self.from, self.drag, self.hover, self.placed) = (None, None, None, false);
    }

    pub fn drags(&self) -> bool {
        self.drag.is_some()
    }

    /// The tasks that show, in the order of their days.
    pub fn ids(&self) -> Vec<Id> {
        let mut out: Vec<Id> = Vec::new();
        for i in &self.items {
            if !out.contains(&i.task.id) {
                out.push(i.task.id.clone());
            }
        }
        out
    }

    /// The days it shows, for the header.
    pub fn said(&self, today: Date) -> String {
        if self.month {
            return words::month(plus(self.first, 7));
        }
        let days = words::span(self.first, plus(self.first, self.cols.max(1) as i32 - 1), today);
        match self.items.iter().filter(|i| i.why == Why::Due).count() {
            0 => days,
            n => format!("{days} · {}", count(n, "1 to do", "{n} to do")),
        }
    }

    fn shows_plan(&self) -> bool {
        self.plan && self.wide >= ROOM_FOR_PLAN
    }

    /// How wide the calendar itself is.
    fn main(&self) -> f32 {
        self.wide - if self.shows_plan() { PLAN } else { 0.0 }
    }

    fn step(&self) -> f32 {
        let room = match (self.month, self.tight()) {
            (true, false) => self.main(),
            (true, true) => self.main() - SCROLL_BAR,
            _ => self.main() - self.gutter - SCROLL_BAR,
        };
        (room / self.cols.max(1) as f32).max(20.0)
    }

    /// Whether a month's weeks need more height than there is.
    fn tight(&self) -> bool {
        self.month && self.high - sized().names() < week_least() * self.weeks as f32
    }

    /// How many days fit of those that Display asks for: all, three or
    /// one.
    fn fitting(&self, days: usize) -> usize {
        let room = self.main() - self.gutter - SCROLL_BAR;
        [days, 3].into_iter().find(|n| self.wide == 0.0 || *n <= days && room >= sized().wide(LEAST) * *n as f32).unwrap_or(1)
    }

    /// From one row of what has no time to the next.
    fn lane(&self) -> f32 {
        if self.tall { tall() + 2.0 } else { step_down() }
    }

    /// Two lines for what has no time, as long as three rows of it leave
    /// the hours their room.
    fn measure(&mut self) {
        let step = self.step();
        self.tall = !self.month
            && self.rows <= 3
            && self.high >= 400.0
            && self.bars.iter().any(|b| {
                let name = crate::markdown::plain(self.items[b.item].task.name());
                style::text_width_app(&name, sized().detail(), &marks::plain()) > step * b.span as f32 - 12.0 - CIRCLE - 4.0
            });
    }

    fn shown_rows(&self) -> usize {
        self.rows.min(MOST)
    }

    /// The names and what has no time.
    fn head_high(&self) -> f32 {
        sized().names() + self.lane() * (self.shown_rows() + (self.rows > MOST) as usize).max(1) as f32 + 8.0
    }

    fn day(&self, col: usize) -> Date {
        plus(self.first, col as i32)
    }

    fn col(&self, d: Date) -> Option<usize> {
        let n = d.since((jiff::Unit::Day, self.first)).ok()?.get_days();
        usize::try_from(n).ok().filter(|n| *n < self.cols * self.weeks.max(1))
    }

    /// The first row of a day with nothing in it.
    fn free_row(&self, col: usize) -> usize {
        (0..).find(|r| !self.bars.iter().any(|b| b.row == *r && b.col <= col && col < b.col + b.span)).unwrap_or(0)
    }

    fn bar(&self, b: &Bar) -> Bounds<Pixels> {
        let step = self.step();
        Bounds { origin: point(px(self.gutter + step * b.col as f32 + 2.0), px(sized().names() + 2.0 + self.lane() * b.row as f32)), size: size(px(step * b.span as f32 - 5.0), px(self.lane() - 2.0)) }
    }

    /// Within the 24 hours.
    fn slab(&self, s: &Slab) -> Bounds<Pixels> {
        let step = self.step();
        let lane = (step - 5.0) / s.lanes as f32;
        let y = s.from as f32 / 60.0 * sized().hour();
        let high = ((s.to - s.from) as f32 / 60.0 * sized().hour()).max(sized().hour() / 2.0) - 1.0;
        Bounds { origin: point(px(self.gutter + step * s.col as f32 + 2.0 + lane * s.lane as f32), px(y)), size: size(px(lane - 1.0), px(high)) }
    }

    /// A month's week is this high, and holds so many rows.
    fn cell(&self) -> (f32, usize) {
        let high = ((self.high - sized().names()) / self.weeks.max(1) as f32).max(week_least());
        (high, ((high - sized().number() - 1.0) / step_down()).floor().max(1.0) as usize)
    }

    /// What is in a cell of the month: the tasks that show, where, and
    /// how many don't.
    fn cell_items(&self, n: usize) -> (Vec<(usize, Bounds<Pixels>)>, usize) {
        let day = self.day(n);
        let all: Vec<usize> = (0..self.items.len()).filter(|i| self.items[*i].day <= day && plus(self.items[*i].day, self.items[*i].days) > day).collect();
        let (high, most) = self.cell();
        let shown = if all.len() > most { most - 1 } else { all.len() };
        let (step, x, y) = (self.step(), (n % 7) as f32, (n / 7) as f32);
        let rows = all.iter().take(shown).enumerate().map(|(k, i)| {
            let o = point(px(step * x + 3.0), px(high * y + sized().number() + step_down() * k as f32));
            (*i, Bounds { origin: o, size: size(px(step - 6.0), px(sized().block())) })
        });
        (rows.collect(), all.len() - shown)
    }
}

fn first_of_week(d: Date, start: i8) -> Date {
    plus(d, -((weekday(d) - start).rem_euclid(7) as i32))
}

pub fn lay(v: &mut Main) {
    let world = v.world.clone();
    let set = v.place.view(&world).calendar;
    let today = v.now.date();
    let at = v.cal.from.unwrap_or(today);
    let start = world.user.week_start;
    let c = &mut v.cal;
    c.plan = v.settings.plan;
    if c.month != set.month {
        // (Another calendar opens where the day is.)
        (c.month, c.placed) = (set.month, false);
    }
    if c.month {
        let first = at.first_of_month();
        c.first = first_of_week(first, start);
        let days = at.last_of_month().since((jiff::Unit::Day, c.first)).map_or(30, |s| s.get_days()) + 1;
        (c.cols, c.weeks) = (7, (days as usize).div_ceil(7));
    } else {
        c.cols = c.fitting(set.days as usize);
        c.weeks = 1;
        c.first = if c.cols == 7 { first_of_week(at, start) } else { at };
    }
    let end = plus(c.first, (c.cols * c.weeks) as i32);
    let look = Look { show_completed: v.show_completed(), ..Look::default() };
    let found = dates::dated(&world, &v.place, &look, v.cal.first, end, &v.now);
    let c = &mut v.cal;
    (c.items, c.late, c.bare) = (found.on, found.late, found.bare);
    (c.bars, c.slabs, c.rows) = (Vec::new(), Vec::new(), 0);
    if !c.month {
        for col in 0..c.cols {
            let day = c.day(col);
            let mut open: Vec<Slab> = Vec::new();
            for (i, it) in c.items.iter().enumerate() {
                // (What began before the first day goes on in it.)
                let begins = it.day.max(c.first);
                if begins != day {
                    continue;
                }
                match it.time {
                    Some(t) if it.day == day => {
                        let from = t.hour() as i32 * 60 + t.minute() as i32;
                        let to = (from + it.minutes.unwrap_or(30).clamp(1, DAY as i64) as i32).min(DAY);
                        open.push(Slab { item: i, col, from, to, lane: 0, lanes: 1 });
                    }
                    _ => {
                        let left = plus(it.day, it.days).since((jiff::Unit::Day, day)).map_or(1, |s| s.get_days()).max(1) as usize;
                        let span = left.min(c.cols - col);
                        let row = (0..).find(|r| !c.bars.iter().any(|b| b.row == *r && b.col < col + span && col < b.col + b.span)).unwrap_or(0);
                        c.rows = c.rows.max(row + 1);
                        c.bars.push(Bar { item: i, col, span, row });
                    }
                }
            }
            beside(&mut open);
            c.slabs.extend(open);
        }
        if let Some(Spot::Slot(d, None)) = v.adding.as_ref().map(|a| &a.at)
            && let Some(col) = c.col(*d)
        {
            c.fresh = c.free_row(col).min(MOST - 1);
            c.rows = c.rows.max(c.fresh + 1);
        }
    }
    c.measure();
    // (What is drawn: the same again needs no drawing.)
    let said: Vec<_> = (c.items.iter())
        .map(|i| {
            let t = &i.task;
            (t.id.to_string(), i.why, i.day.to_string(), format!("{:?} {:?} {}", i.time, i.minutes, i.days), t.priority, t.checked, t.title.clone(), (t.labels.first().cloned(), t.project.to_string()))
        })
        .collect();
    let plan: Vec<_> = c.late.iter().chain(&c.bare).map(|t| (t.id.to_string(), t.title.clone(), t.priority, t.checked)).collect();
    c.digest = style::key((said, plan, c.first.to_string(), (c.cols, c.weeks, set.color.word()), today.to_string()));
}

/// Puts what is at the same time side by side.
fn beside(all: &mut [Slab]) {
    // (As long as it is drawn: a block is never lower than half an hour.)
    let foot = |s: &Slab| s.to.max(s.from + 30);
    all.sort_by_key(|s| (s.from, -s.to));
    let mut from = 0;
    while from < all.len() {
        let (mut to, mut end) = (from + 1, foot(&all[from]));
        while to < all.len() && all[to].from < end {
            end = end.max(foot(&all[to]));
            to += 1;
        }
        let mut lanes: Vec<i32> = Vec::new();
        for s in &mut all[from..to] {
            let free = lanes.iter().position(|e| *e <= s.from).unwrap_or_else(|| {
                lanes.push(0);
                lanes.len() - 1
            });
            lanes[free] = foot(s);
            s.lane = free;
        }
        for s in &mut all[from..to] {
            s.lanes = lanes.len();
        }
        from = to;
    }
}

/// A week on or back, or today.
pub fn turn(v: &mut Main, to: &str, cx: &mut Cx<Main>) {
    let today = v.now.date();
    let at = v.cal.from.unwrap_or(today);
    let by = match to {
        "next" => 1,
        "back" => -1,
        _ => 0,
    };
    v.cal.from = if by == 0 {
        None
    } else if v.cal.month {
        at.first_of_month().checked_add(by.months()).ok()
    } else {
        Some(plus(at, by * v.cal.cols.max(1) as i32))
    };
    if v.cal.from == Some(today) {
        v.cal.from = None;
    }
    v.on = None;
    v.rework(cx);
}

/// The focus goes to another task: up and down through the days, left and
/// right to another day.
pub fn step(v: &mut Main, key: &str, cx: &mut Cx<Main>) -> bool {
    let all = &v.cal.items;
    let at = v.on.as_ref().and_then(|id| all.iter().position(|i| i.task.id == *id));
    let to = match (at, key) {
        (None, _) => all.iter().position(|i| i.day >= v.now.date()).or((!all.is_empty()).then_some(0)),
        (Some(i), "up") => i.checked_sub(1),
        (Some(i), "down") => Some(i + 1).filter(|i| *i < all.len()),
        (Some(i), "left") => all.iter().rposition(|x| x.day < all[i].day).map(|l| all.iter().position(|x| x.day == all[l].day).unwrap_or(l)),
        (Some(i), _) => all.iter().position(|x| x.day > all[i].day),
    };
    if let Some(i) = to {
        let id = all[i].task.id.clone();
        reveal(v, &id);
        v.on = Some(id);
        cx.invalidate();
    }
    true
}

pub fn reveal(v: &Main, id: &Id) {
    if v.cal.month {
        let (high, _) = v.cal.cell();
        if let Some(n) = v.cal.items.iter().find(|i| i.task.id == *id).and_then(|i| v.cal.col(i.day.max(v.cal.first))) {
            v.cal.month_scroll.reveal_span(px(high * (n / 7) as f32), px(high * (n / 7 + 1) as f32));
        }
    } else if let Some(s) = v.cal.slabs.iter().find(|s| v.cal.items[s.item].task.id == *id) {
        let r = v.cal.slab(s);
        v.cal.scroll.reveal_span(r.top(), r.bottom());
    }
}

/// Where a task stands in the window, for the panel of its date. None when
/// it can't be seen.
pub fn place_of(v: &Main, id: &Id) -> Option<Bounds<Pixels>> {
    let c = &v.cal;
    let is = |i: usize| c.items[i].task.id == *id;
    let (area, r) = if c.month {
        let r = (0..c.weeks * 7).find_map(|n| c.cell_items(n).0.into_iter().find(|(i, _)| is(*i)).map(|(_, r)| r))?;
        (c.head.get(), r + point(px(0.0), c.month_scroll.offset().y))
    } else if let Some(b) = c.bars.iter().find(|b| b.row < MOST && is(b.item)) {
        (c.head.get(), c.bar(b))
    } else {
        let s = c.slabs.iter().find(|s| is(s.item))?;
        (c.grid.get(), c.slab(s) + point(px(0.0), c.scroll.offset().y))
    };
    Some((r + area.origin).intersect(&area)).filter(|r| r.size.height > px(0.0) && r.size.width > px(0.0))
}

fn snap(minutes: f32) -> i32 {
    (minutes / SNAP as f32).round() as i32 * SNAP
}

/// The minute a height of the hours is.
fn minute_at(v: &Main, y: Pixels) -> f32 {
    f32::from(y - v.cal.grid.get().top() - v.cal.scroll.offset().y) / sized().hour() * 60.0
}

fn hit(v: &Main, p: Point<Pixels>) -> Option<Hit> {
    let c = &v.cal;
    let part = |i: usize, r: Bounds<Pixels>, p: Point<Pixels>, foot: bool| {
        let it = &c.items[i];
        if foot && p.y > r.bottom() - px(6.0) && it.why == Why::Due {
            Hit::Item(i, Part::Foot)
        } else if r.size.width >= px(SLIM) && matches!(it.why, Why::Due | Why::Done) && p.x < r.left() + px(CIRCLE + 9.0) && p.y < r.top() + px(sized().block()) {
            Hit::Item(i, Part::Circle)
        } else {
            Hit::Item(i, Part::Body)
        }
    };
    if c.shows_plan() && c.side.get().contains(&p) {
        let area = c.side.get();
        let y = f32::from(p.y - area.top() - c.beside.offset().y);
        return Some(plan_rows(c).into_iter().find(|r| y >= r.1 && y < r.1 + sized().short_row()).and_then(|r| r.0).map_or(Hit::Beside, Hit::Plan));
    }
    let head = c.head.get();
    if head.contains(&p) {
        let at = p - head.origin;
        if c.month {
            let at = point(at.x, at.y - c.month_scroll.offset().y);
            let (high, _) = c.cell();
            let (x, y) = ((f32::from(at.x) / c.step()).floor() as usize, (f32::from(at.y) / high).floor());
            let n = usize::try_from(y as i32).ok()? * 7 + x.min(6);
            if n >= c.weeks * 7 {
                return None;
            }
            let (rows, more) = c.cell_items(n);
            if let Some((i, r)) = rows.iter().find(|(_, r)| r.contains(&at)) {
                return Some(part(*i, *r, at, false));
            }
            let below = high * y + sized().number() + step_down() * rows.len() as f32;
            return Some(if more > 0 && f32::from(at.y) >= below { Hit::More(n) } else { Hit::Day(c.day(n)) });
        }
        if let Some((b, r)) = c.bars.iter().filter(|b| b.row < MOST).map(|b| (b, c.bar(b))).find(|(_, r)| r.contains(&at)) {
            return Some(part(b.item, r, at, false));
        }
        let col = usize::try_from(((f32::from(at.x) - c.gutter) / c.step()).floor() as i32).ok().filter(|n| *n < c.cols)?;
        let hidden = c.bars.iter().any(|b| b.row >= MOST && b.col <= col && col < b.col + b.span);
        return Some(if hidden && f32::from(at.y) >= sized().names() + c.lane() * MOST as f32 { Hit::More(col) } else { Hit::Day(c.day(col)) });
    }
    let grid = c.grid.get();
    if !grid.contains(&p) {
        return None;
    }
    let at = point(p.x - grid.left(), p.y - grid.top() - c.scroll.offset().y);
    if let Some((s, r)) = c.slabs.iter().rev().map(|s| (s, c.slab(s))).find(|(_, r)| r.contains(&at)) {
        return Some(part(s.item, r, at, true));
    }
    let col = usize::try_from(((f32::from(at.x) - c.gutter) / c.step()).floor() as i32).ok().filter(|n| *n < c.cols)?;
    Some(Hit::Minute(c.day(col), (minute_at(v, p.y) as i32).clamp(0, DAY - 1)))
}

/// Where New Task puts its line: on the day of the task that has the
/// focus, or today, or the first day that shows.
pub fn day_for_new(v: &Main) -> String {
    let c = &v.cal;
    let on = v.on.as_ref().and_then(|id| c.items.iter().find(|i| i.task.id == *id)).map(|i| i.day);
    let today = Some(v.now.date()).filter(|d| c.col(*d).is_some());
    format!("slot:{}", on.or(today).unwrap_or(c.first))
}

/// Whether tasks can be made here.
fn may_add(v: &Main) -> bool {
    !v.read_only() && list::takes_tasks(&v.place) && v.project().is_none_or(|p| v.may_change(&p))
}

fn press(v: &mut Main, e: &MouseDownEvent, cx: &mut Cx<Main>) {
    let typing = v.adding.is_some() && !v.entry.read(cx).text().trim().is_empty();
    let was = v.adding.is_some();
    if was && !typing {
        v.stop_adding(cx);
    }
    v.focus.focus(cx);
    cx.invalidate();
    let Some(h) = hit(v, e.position) else {
        v.on = None;
        return;
    };
    let drag = |id: Option<Id>, what: Doing| Drag { id, what, from: e.position, at: None, to: None };
    match h {
        Hit::Item(i, part) => {
            let it = v.cal.items[i].clone();
            let id = it.task.id.clone();
            v.on = Some(id.clone());
            if part == Part::Circle && !it.task.uncompletable() {
                v.check(&id, cx);
                return;
            }
            if with_command(&e.modifiers) || e.modifiers.shift {
                v.choose(&id, e.modifiers.shift, cx);
                return;
            }
            let from = it.time.map_or(0, |t| t.hour() as i32 * 60 + t.minute() as i32);
            let minutes = it.minutes.unwrap_or(30) as i32;
            let what = if part == Part::Foot && v.shown().limits_of(&it.task.project).durations {
                Doing::Foot(it.day, from)
            } else {
                let grab = if it.time.is_some() && v.cal.grid.get().contains(&e.position) { (minute_at(v, e.position.y) as i32 - from).max(0) } else { 0 };
                Doing::Move { why: it.why, grab, minutes }
            };
            v.cal.drag = Some(drag(Some(id), what));
        }
        Hit::Plan(i) => {
            let Some(t) = v.cal.late.iter().chain(&v.cal.bare).nth(i).cloned() else { return };
            v.on = Some(t.id.clone());
            if e.position.x < v.cal.side.get().left() + px(m::STACK + CIRCLE + 8.0) && !t.uncompletable() {
                v.check(&t.id, cx);
                return;
            }
            let minutes = t.duration.filter(|d| !d.days).map_or(30, |d| d.amount as i32);
            v.cal.drag = Some(drag(Some(t.id.clone()), Doing::Move { why: Why::Due, grab: 0, minutes }));
        }
        Hit::More(n) => more(v, n, e.position, cx),
        // (The first click beside a new-task line only puts it away.)
        Hit::Day(d) if may_add(v) && !was => v.add_at(&format!("slot:{d}"), cx),
        Hit::Minute(d, at) if may_add(v) && !was => {
            v.on = None;
            v.cal.drag = Some(drag(None, Doing::New(d, at / 30 * 30)));
        }
        _ => v.on = None,
    }
}

/// The tasks a cell or a column has no room for, in a menu.
fn more(v: &mut Main, n: usize, at: Point<Pixels>, cx: &mut Cx<Main>) {
    let c = &v.cal;
    let hidden: Vec<usize> = if c.month {
        let shown: Vec<usize> = c.cell_items(n).0.iter().map(|x| x.0).collect();
        let day = c.day(n);
        (0..c.items.len()).filter(|i| c.items[*i].day <= day && plus(c.items[*i].day, c.items[*i].days) > day && !shown.contains(i)).collect()
    } else {
        c.bars.iter().filter(|b| b.row >= MOST && b.col <= n && n < b.col + b.span).map(|b| b.item).collect()
    };
    let p = theme::palette();
    let mut menu = Menu::new(words::day_in_full(c.day(n), v.now.date()));
    for i in hidden {
        let t = &c.items[i].task;
        let name: String = crate::markdown::plain(t.name()).chars().take(60).collect();
        menu = menu.item(name, format!("open:{}", t.id)).swatch(style::c(marks::priority(t.p(), p.menu_background, &p)));
    }
    let view = cx.view_ref();
    olo_kit::menu::context_menu(cx, menu, at, move |cmd, cx| {
        let cmd = cmd.to_owned();
        view.update(cx, move |v: &mut Main, cx| _ = v.command(&cmd, cx));
    });
}

pub fn moved(v: &mut Main, e: &MouseMoveEvent, cx: &mut Cx<Main>) {
    let Some(d) = &v.cal.drag else { return };
    if e.pressed_button != Some(MouseButton::Left) {
        v.cal.drag = None;
        cx.invalidate();
        return;
    }
    let far = f32::from(e.position.x - d.from.x).abs().max(f32::from(e.position.y - d.from.y).abs());
    if d.at.is_none() && far < 5.0 {
        return;
    }
    let (what, id, last) = (d.what, d.id.clone(), d.at.unwrap_or(d.from));
    if let Some(id) = &id
        && (v.shown().tasks.get(id).is_none_or(|t| !v.may_change(&t.project)) || matches!(what, Doing::Move { why: Why::Later | Why::Done, .. }))
    {
        v.cal.drag = None;
        return;
    }
    // (At the edge of the hours or the weeks they scroll on, for a pointer that goes
    // there: one that comes from the row above only passes it.)
    let grid = v.cal.grid.get();
    let (area, scroll) = if v.cal.month { (v.cal.head.get(), v.cal.month_scroll.clone()) } else { (grid, v.cal.scroll.clone()) };
    if e.position.x > area.left() && e.position.x < area.right() {
        let by = if e.position.y >= last.y && e.position.y > area.bottom() - px(16.0) && e.position.y < area.bottom() + px(40.0) {
            -12.0
        } else if e.position.y < last.y && e.position.y > area.top() && e.position.y < area.top() + px(16.0) {
            12.0
        } else {
            0.0
        };
        if by != 0.0 {
            let y = (f32::from(scroll.offset().y) + by).clamp(-f32::from(scroll.max_offset().height), 0.0);
            scroll.set_offset(cx, point(px(0.0), px(y)));
        }
    }
    let c = &v.cal;
    let col = |x: Pixels, left: Pixels, gutter: f32| (((f32::from(x - left) - gutter) / c.step()).floor().max(0.0) as usize).min(c.cols - 1);
    let to = match what {
        Doing::Foot(day, from) => Some(Target::Minute(day, snap(minute_at(v, e.position.y)).clamp(from + SNAP, DAY))),
        Doing::New(day, from) => Some(Target::Minute(day, snap(minute_at(v, e.position.y)).clamp(from + SNAP, DAY))),
        Doing::Move { why, grab, .. } => {
            if c.shows_plan() && c.side.get().contains(&e.position) {
                (why == Why::Due).then_some(Target::Plan)
            } else if c.head.get().contains(&e.position) {
                match (c.month, hit(v, e.position)) {
                    (true, Some(Hit::Day(d))) => Some(Target::Day(d)),
                    (true, _) => {
                        let (high, _) = c.cell();
                        let row = (f32::from(e.position.y - c.head.get().top() - c.month_scroll.offset().y) / high).floor().clamp(0.0, c.weeks as f32 - 1.0) as usize;
                        Some(Target::Day(c.day(row * 7 + col(e.position.x, c.head.get().left(), 0.0))))
                    }
                    _ => Some(Target::Day(c.day(col(e.position.x, c.head.get().left(), c.gutter)))),
                }
            } else if grid.contains(&e.position) {
                let day = c.day(col(e.position.x, grid.left(), c.gutter));
                Some(if why == Why::Deadline { Target::Day(day) } else { Target::Minute(day, snap(minute_at(v, e.position.y) - grab as f32).clamp(0, DAY - SNAP)) })
            } else {
                None
            }
        }
    };
    if let Some(d) = &mut v.cal.drag {
        (d.at, d.to) = (Some(e.position), to);
    }
    cx.invalidate();
}

fn time_of(minute: i32) -> Time {
    let m = minute.clamp(0, DAY - 1);
    Time::constant((m / 60) as i8, (m % 60) as i8, 0, 0)
}

pub fn release(v: &mut Main, cx: &mut Cx<Main>) {
    let Some(d) = v.cal.drag.take() else { return };
    cx.invalidate();
    let still = d.at.is_none();
    match d.what {
        Doing::New(day, from) => {
            let to = match d.to {
                Some(Target::Minute(_, to)) if !still => to,
                _ => from + 30,
            };
            v.add_at(&format!("slot:{day}T{:02}:{:02}+{}", from / 60, from % 60, to - from), cx);
        }
        _ if still => {
            if let Some(id) = d.id {
                card::open(v, &id, cx);
            }
        }
        Doing::Foot(_, from) => {
            if let (Some(id), Some(Target::Minute(_, to))) = (d.id, d.to) {
                v.act(&[id], &Act::Duration(Some((to - from) as i64)), cx);
            }
        }
        Doing::Move { why, .. } => {
            let Some(id) = d.id else { return };
            if let Some(p) = d.at.and_then(|at| crate::side::place_at(v, at)) {
                list::drop_on(v, &[id], list::Drop::Place(p), cx);
                return;
            }
            let act = match (d.to, why) {
                (Some(Target::Day(day) | Target::Minute(day, _)), Why::Deadline) => Act::Deadline(Some(day)),
                // (On another day of a month it keeps its time.)
                (Some(Target::Day(day)), _) if v.cal.month => Act::Day(day),
                (Some(Target::Day(day)), _) => Act::Slot(day, None),
                (Some(Target::Minute(day, at)), _) => Act::Slot(day, Some(time_of(at))),
                (Some(Target::Plan), _) => Act::Due(None),
                (None, _) => return,
            };
            v.act(&[id], &act, cx);
        }
    }
}

/// The colour a task has in the calendar, as Display says.
fn hue(v: &Main, t: &Task, ground: Rgba, p: &Palette) -> Rgba {
    let world = &v.world;
    match v.place.view(world).calendar.color {
        Tint::Priority => marks::priority(t.p(), ground, p),
        Tint::Label => marks::colour(t.labels.first().and_then(|l| world.label(l)).map_or("charcoal", |l| &l.color), ground),
        Tint::Project => marks::colour(world.projects.get(&t.project).map_or("charcoal", |x| &x.color), ground),
    }
}

/// A task's block. `lines` says whether it can have more than one line, and
/// `within` what it scrolls in.
#[allow(clippy::too_many_arguments)]
fn block(v: &Main, g: &mut Painter, r: Bounds<Pixels>, it: &Dated, hover: bool, lines: bool, within: Option<&ScrollHandle>, p: &Palette) {
    let t = &it.task;
    let r = style::snap(g, r);
    let done = t.checked || v.lingering.contains_key(&t.id);
    let on = v.chosen.contains(&t.id) || v.chosen.is_empty() && v.on.as_ref() == Some(&t.id);
    let held = v.cal.drag.as_ref().is_some_and(|d| d.at.is_some() && d.id.as_ref() == Some(&t.id));
    let tick = v.done(t);
    let faint = done || held || it.why == Why::Later;
    let edge = hue(v, t, p.document_background, p);
    let strength = if faint { 0.08 } else { 0.2 } + if hover { 0.08 } else { 0.0 };
    let ground = mix(p.document_background, edge, strength);
    let slim = r.size.width < px(SLIM);
    if slim {
        // (Without a circle its edge has the colour.)
        g.paint_quad(olo_kit::fill(r, style::c(edge)).corner_radii(px(ROUND)));
        let rest = style::snap(g, Bounds { origin: point(r.left() + px(3.0), r.top()), size: size(r.size.width - px(3.0), r.size.height) });
        style::fill_rect(g, rest, style::c(ground));
    } else {
        g.paint_quad(olo_kit::fill(r, style::c(ground)).corner_radii(px(ROUND)));
    }
    if on {
        let line = style::hairline(g);
        g.paint_quad(olo_kit::fill(r, style::c([0, 0, 0, 0])).corner_radii(px(ROUND)).border_widths(line).border_color(style::c(p.control_highlight)));
    }
    let quiet = style::c(olo_theme::readable(mix(p.document_background, p.document_text, 0.62), ground, 4.5));
    let ink = if held || it.why == Why::Later { quiet } else { style::c(p.document_text) };
    // (Half an hour has room for one line, in its middle.)
    let one = r.size.height < px(2.0 * sized().block_line() + 4.0);
    let cy = if one { r.center().y } else { r.top() + px(sized().block() / 2.0) };
    let mut x = r.left() + px(if slim { 6.0 } else { 4.0 });
    let title = crate::markdown::plain(t.name());
    let mut circle = None;
    if !slim {
        match it.why {
            Why::Deadline => marks::mark(g, Mark::Deadline, x, cy, style::c(edge)),
            Why::Later => marks::mark(g, Mark::Repeat, x, cy, quiet),
            _ if t.uncompletable() => x -= px(CIRCLE + 3.0),
            _ => {
                let middle = point(x + px(CIRCLE / 2.0), cy);
                marks::check(g, middle, CIRCLE, t.p(), tick, ground, p);
                v.cheer.drawn(&t.id, middle, || within.into_iter().cloned().collect());
                circle = Some(agent::Node {
                    role: "CheckBox",
                    name: Some(title.clone().into()),
                    bounds: Bounds { origin: point(middle.x - px(7.0), middle.y - px(7.0)), size: size(px(14.0), px(14.0)) },
                    enabled: v.may_change(&t.project),
                    clickable: true,
                    checked: Some(done),
                    ..Default::default()
                });
            }
        }
        x += px(CIRCLE + 4.0);
    }
    let mut room = r.right() - px(3.0) - x;
    // (In a month's wide cell the time stands at the right.)
    let when = it.time.map(words::time);
    if let Some(t) = when.clone().filter(|_| !lines && r.size.width >= px(sized().wide(116.0))) {
        room = style::label(g, r.right() - px(5.0), cy, style::Align::Right, t, sized().detail(), marks::plain(), quiet).left() - px(6.0) - x;
    }
    let most = if lines { ((f32::from(r.size.height) - 4.0) / sized().block_line()).floor().max(1.0) as usize } else { 1 };
    let font = marks::plain();
    let all = marks::wrapped(&title, sized().detail(), &font, f32::from(room), most);
    let cut = all.last().is_some_and(|l| style::text_width_app(l, sized().detail(), &font) > f32::from(room));
    let mut y = cy;
    let n = all.len();
    for l in all {
        marks::struck(g, x, y, &l, sized().detail(), room, (ink, quiet), tick);
        y += px(sized().block_line());
    }
    if cut {
        olo_kit::cut::note(g, title.clone().into(), r);
    }
    if let Some(t) = when.clone().filter(|_| lines && n < most) {
        style::label_fit(g, x, y, style::Align::Left, t, sized().detail(), font, quiet, room);
    }
    let today = v.now.date();
    let mut said = vec![words::day_in_full(it.day, today)];
    said.extend(when);
    said.extend(it.minutes.map(words::minutes));
    match it.why {
        Why::Deadline => said.push(w("Deadline").into()),
        Why::Later => said.push(w("repeats").into()),
        _ => {}
    }
    if t.p() < 4 {
        said.push(words::priority(t.p()).to_string());
    }
    g.agent(agent::Node {
        role: "ListItem",
        name: Some(title.into()),
        value: Some(said.join(", ").into()),
        bounds: r,
        enabled: true,
        clickable: true,
        selected: Some(on),
        focused: on && v.focused,
        ..Default::default()
    });
    // (After the block: `told` says why.)
    if let Some(circle) = circle {
        g.agent(circle);
    }
}

/// Where a drag would drop, or how a new task would lie.
fn shape(g: &mut Painter, r: Bounds<Pixels>, said: &[String], p: &Palette) {
    let r = style::snap(g, r);
    let line = style::hairline(g);
    g.paint_quad(olo_kit::fill(r, style::c(style::selection_ground(p, p.document_background, true))).corner_radii(px(ROUND)).border_widths(line).border_color(style::c(p.control_highlight)));
    let ink = style::c(style::selection_text(p, p.document_text, true));
    let room = r.size.width - px(10.0);
    let most = ((f32::from(r.size.height) - 4.0) / sized().block_line()).floor().max(1.0) as usize;
    let lines = said.iter().flat_map(|s| marks::wrapped(s, sized().detail(), &marks::plain(), f32::from(room), most));
    for (n, l) in lines.take(most).enumerate() {
        style::label_fit(g, r.left() + px(6.0), r.top() + px(sized().block() / 2.0 + sized().block_line() * n as f32), style::Align::Left, l, sized().detail(), marks::plain(), ink, room);
    }
}

/// Where `r` of the calendar is in the window. Its left edge is as many
/// device pixels from its day's line in every column, at every scale.
fn beside_line(g: &Painter, b: Bounds<Pixels>, r: Bounds<Pixels>) -> Bounds<Pixels> {
    let (gap, scale) = (2.0, g.scale_factor());
    let left = style::snap_coord(g, b.left() + r.left() - px(gap)) + px((gap * scale).ceil() / scale);
    Bounds { origin: point(left, b.top() + r.top()), size: size(b.left() + r.right() - left, r.size.height) }
}

fn columns(v: &Main, g: &mut Painter, b: Bounds<Pixels>, p: &Palette) {
    let c = &v.cal;
    let (step, today) = (c.step(), v.now.date());
    // (A day ends where the next one's line is, worked out the same way:
    // by its width it may be rounded to another pixel.)
    let at = |n: usize| b.left() + px(c.gutter + step * n as f32);
    for n in 0..c.cols {
        let x = at(n);
        if c.day(n) == today && c.cols > 1 {
            let r = Bounds::from_corners(point(x, b.top()), point(at(n + 1), b.bottom()));
            style::fill_rect(g, style::snap(g, r), style::c(mix(p.document_background, p.control_highlight, 0.07)));
        }
        style::vline(g, x, b.top(), b.bottom(), marks::rule(p));
    }
}

/// A day's name and number, today's in a box of ink.
fn day_name(g: &mut Painter, (x, cy): (Pixels, Pixels), name: Option<String>, d: Date, today: Date, dim: bool, p: &Palette) {
    let quiet = style::secondary_text(p);
    let (mut x, alone) = (x, name.is_none());
    if let Some(name) = name {
        x = style::label(g, x, cy, style::Align::Left, name, sized().plain(), marks::plain(), quiet).right() + px(if d == today { 9.0 } else { 6.0 });
    }
    let said = if d.day() == 1 && alone { words::day_month(d) } else { d.day().to_string() };
    if d == today {
        marks::today(g, point(x + px(marks::today_wide(&said) / 2.0 - 4.0), cy), &said, p);
    } else {
        style::label(g, x, cy, style::Align::Left, said, sized().plain(), if dim { marks::plain() } else { marks::bold() }, if dim { quiet } else { style::c(p.document_text) });
    }
}

fn hovered(v: &Main, i: usize) -> bool {
    matches!(v.cal.hover, Some(Hit::Item(n, _)) if n == i)
}

/// The days' names and what has no time.
fn paint_head(v: &Main, g: &mut Painter, b: Bounds<Pixels>) {
    olo_kit::review::own_grid(g, b);
    let p = theme::palette();
    let c = &v.cal;
    let (step, today, quiet) = (c.step(), v.now.date(), style::secondary_text(&p));
    columns(v, g, b, &p);
    for n in 0..c.cols {
        let d = c.day(n);
        let x = b.left() + px(c.gutter + step * n as f32 + 8.0);
        let name = (step >= sized().wide(44.0)).then(|| words::weekday_short(d)).map(|name| if step >= sized().wide(62.0) { name } else { name.chars().take(1).collect() });
        day_name(g, (x, b.top() + px(sized().names() / 2.0)), name, d, today, false, &p);
        if c.cols == 1 && c.wide < SMALL {
            // (A small window's header has no room for the month.)
            style::label(g, b.right() - px(SCROLL_BAR + 8.0), b.top() + px(sized().names() / 2.0), style::Align::Right, words::month(d), sized().plain(), marks::plain(), quiet);
        }
        let r = Bounds { origin: point(x, b.top()), size: size(px(step - 8.0), px(sized().names())) };
        g.agent(agent::Node { role: "Heading", name: Some(words::day_in_full(d, today).into()), bounds: r, enabled: true, ..Default::default() });
        let hidden = c.bars.iter().filter(|b| b.row >= MOST && b.col <= n && n < b.col + b.span).count();
        if hidden > 0 {
            let said = say!("{} more", hidden);
            let at = style::label_fit(
                g,
                x - px(2.0),
                b.top() + px(sized().names() + 2.0 + c.lane() * MOST as f32 + sized().block() / 2.0),
                style::Align::Left,
                said.clone(),
                sized().detail(),
                marks::plain(),
                quiet,
                px(step - 10.0),
            );
            g.agent(agent::Node::button(said, at));
        }
    }
    style::label(g, b.left() + px(c.gutter - 8.0), b.top() + px(sized().names() + 2.0 + sized().block() / 2.0), style::Align::Right, w("all day"), sized().detail(), marks::plain(), quiet);
    for bar in c.bars.iter().filter(|b| b.row < MOST) {
        let r = c.bar(bar);
        block(v, g, beside_line(g, b, r), &c.items[bar.item], hovered(v, bar.item), c.tall, None, &p);
    }
    if let Some(Target::Day(d)) = c.drag.as_ref().filter(|d| d.at.is_some()).and_then(|d| d.to)
        && let Some(n) = c.col(d)
    {
        let r = c.bar(&Bar { item: 0, col: n, span: 1, row: c.free_row(n).min(c.shown_rows().max(1) - 1) });
        shape(g, beside_line(g, b, r), &[dragged(v)], &p);
    }
    style::hline_above(g, b.left(), b.right(), b.bottom(), marks::line(&p));
}

/// The title of the task that is dragged.
fn dragged(v: &Main) -> String {
    v.cal.drag.as_ref().and_then(|d| d.id.as_ref()).and_then(|id| v.task(id)).map(|t| crate::markdown::plain(t.name())).unwrap_or_default()
}

/// “8 AM” on a clock of twelve hours: the minutes say nothing.
fn hour_name(h: i8) -> String {
    let said = words::time(Time::constant(h, 0, 0, 0));
    if olo_kit::clock::twenty_four_hour() { said } else { said.replacen(":00", "", 1) }
}

/// The hours' names and lines, with the days' columns.
fn paint_grid(v: &Main, g: &mut Painter, b: Bounds<Pixels>) {
    olo_kit::review::own_grid(g, b);
    let p = theme::palette();
    columns(v, g, b, &p);
    let (gutter, quiet) = (v.cal.gutter, style::secondary_text(&p));
    for h in 1..24 {
        let y = b.top() + px(sized().hour() * h as f32);
        style::hline(g, b.left() + px(gutter), b.right(), y, marks::rule(&p));
        style::label(g, b.left() + px(gutter - 8.0), y, style::Align::Right, hour_name(h as i8), sized().detail(), marks::plain(), quiet);
    }
}

fn paint_slabs(v: &Main, g: &mut Painter, b: Bounds<Pixels>) {
    let p = theme::palette();
    let c = &v.cal;
    for s in &c.slabs {
        let r = c.slab(s);
        block(v, g, beside_line(g, b, r), &c.items[s.item], hovered(v, s.item), true, Some(&c.scroll), &p);
    }
    let Some((what, to)) = c.drag.as_ref().filter(|d| d.at.is_some()).and_then(|d| Some((d.what, d.to?))) else { return };
    let Target::Minute(day, at) = to else { return };
    let Some(col) = c.col(day) else { return };
    let (from, to) = match what {
        Doing::Move { minutes, .. } => (at, (at + minutes).min(DAY)),
        Doing::Foot(_, from) | Doing::New(_, from) => (from, at),
    };
    let r = c.slab(&Slab { item: 0, col, from, to, lane: 0, lanes: 1 });
    // (The end of it, or the beginning when all of it moves: on one line
    // that has no room for both, what the drag changes.)
    let (first, last) = (words::time(time_of(from)), words::time(time_of(if to >= DAY { 0 } else { to })));
    let both = say!("{} to {}", first, last);
    let fits = style::text_width_app(&both, sized().detail(), &marks::plain()) <= f32::from(r.size.width) - 10.0 || r.size.height >= px(2.0 * sized().block_line() + 4.0);
    let times = match what {
        _ if fits => both,
        Doing::Move { .. } => first,
        _ => last,
    };
    let said: Vec<String> = [times, dragged(v)].into_iter().filter(|s| !s.is_empty()).collect();
    shape(g, beside_line(g, b, r), &said, &p);
}

/// The days' names above a month.
fn paint_names(v: &Main, g: &mut Painter, b: Bounds<Pixels>) {
    olo_kit::review::own_grid(g, b);
    // (The line is above the weeks, which may be scrolled.)
    style::hline_above(g, b.left(), b.right(), b.bottom(), marks::rule(&theme::palette()));
    let (step, quiet) = (v.cal.step(), style::secondary_text(&theme::palette()));
    for n in 0..7 {
        let name = words::weekday_short(v.cal.day(n));
        let name = if step >= sized().wide(44.0) { name } else { name.chars().take(1).collect() };
        style::label(g, b.left() + px(step * n as f32 + 8.0), b.top() + px(sized().names() / 2.0), style::Align::Left, name, sized().detail(), marks::plain(), quiet);
    }
}

fn paint_month(v: &Main, g: &mut Painter, b: Bounds<Pixels>) {
    olo_kit::review::own_grid(g, b);
    let p = theme::palette();
    let c = &v.cal;
    let (step, today, quiet) = (c.step(), v.now.date(), style::secondary_text(&p));
    let (high, _) = c.cell();
    let month = plus(c.first, 7).month();
    let over = c.drag.as_ref().filter(|d| d.at.is_some()).and_then(|d| d.to);
    for n in 0..c.cols * c.weeks {
        let d = c.day(n);
        let at = |col: usize, row: usize| point(b.left() + px(step * col as f32), b.top() + px(high * row as f32));
        let cell = Bounds::from_corners(at(n % 7, n / 7), at(n % 7 + 1, n / 7 + 1));
        let (x, y) = (cell.left(), cell.top());
        if d == today {
            style::fill_rect(g, style::snap(g, cell), style::c(mix(p.document_background, p.control_highlight, 0.07)));
        }
        if over == Some(Target::Day(d)) {
            let r = style::snap(g, cell);
            style::fill_rect(g, r, style::c(style::selection_ground(&p, p.document_background, true)));
        }
        if n % 7 > 0 {
            style::vline(g, x, y, y + px(high), marks::rule(&p));
        }
        if n >= 7 {
            style::hline(g, x, x + px(step), y, marks::rule(&p));
        }
        day_name(g, (x + px(8.0), y + px(sized().grown(12.0, 0.75))), None, d, today, d.month() != month, &p);
        g.agent(agent::Node { role: "Cell", name: Some(words::day_in_full(d, today).into()), bounds: cell, enabled: true, clickable: true, ..Default::default() });
        let (rows, more) = c.cell_items(n);
        for (i, r) in &rows {
            block(v, g, beside_line(g, b, *r), &c.items[*i], hovered(v, *i), false, Some(&c.month_scroll), &p);
        }
        if more > 0 {
            let said = say!("{} more", more);
            let cy = y + px(sized().number() + step_down() * rows.len() as f32 + sized().block() / 2.0);
            let at = style::label_fit(g, x + px(8.0), cy, style::Align::Left, said.clone(), sized().detail(), marks::plain(), quiet, px(step - 12.0));
            g.agent(agent::Node::button(said, at));
        }
    }
}

/// The rows of the list of what to plan: a task's number (or none for a
/// heading), and where it is.
fn plan_rows(c: &State) -> Vec<(Option<usize>, f32)> {
    let (mut out, mut y, mut n) = (Vec::new(), 4.0, 0);
    for group in [&c.late, &c.bare] {
        if group.is_empty() {
            continue;
        }
        out.push((None, y));
        y += sized().short_row();
        for _ in group {
            out.push((Some(n), y));
            y += sized().short_row();
            n += 1;
        }
        y += 8.0;
    }
    out
}

fn paint_plan(v: &Main, g: &mut Painter, b: Bounds<Pixels>) {
    olo_kit::review::own_grid(g, b);
    let p = theme::palette();
    let c = &v.cal;
    let quiet = style::secondary_text(&p);
    let all: Vec<&Arc<Task>> = c.late.iter().chain(&c.bare).collect();
    let mut headings = [(&c.late, w("Overdue")), (&c.bare, w("No Date"))].into_iter().filter(|h| !h.0.is_empty());
    for (n, y) in plan_rows(c) {
        let r = Bounds { origin: point(b.left(), b.top() + px(y)), size: size(b.size.width, px(sized().short_row())) };
        let cy = r.center().y;
        let Some(n) = n else {
            let Some((of, name)) = headings.next() else { continue };
            let at = style::label(g, r.left() + px(m::STACK), cy, style::Align::Left, name.clone(), sized().plain(), marks::bold(), style::c(p.document_text));
            style::label(g, at.right() + px(6.0), cy, style::Align::Left, of.len().to_string(), sized().plain(), marks::plain(), quiet);
            g.agent(agent::Node { role: "Heading", name: Some(name), bounds: at, enabled: true, ..Default::default() });
            continue;
        };
        let t = all[n];
        let on = v.on.as_ref() == Some(&t.id);
        let hover = c.hover == Some(Hit::Plan(n));
        let (ground, one) = list::ground(v, on, hover, &p);
        if on || hover {
            style::fill_rect(g, style::snap(g, r), style::c(ground));
        }
        let ink = one.unwrap_or_else(|| style::c(p.document_text));
        let x = r.left() + px(m::STACK);
        if !t.uncompletable() {
            let tick = v.done(t);
            let middle = point(x + px(CIRCLE / 2.0), cy);
            marks::check(g, middle, CIRCLE, t.p(), tick, ground, &p);
            v.cheer.drawn(&t.id, middle, || vec![c.beside.clone()]);
        }
        let from = x + px(CIRCLE + 6.0);
        let name = crate::markdown::plain(t.name());
        style::label_fit(g, from, cy, style::Align::Left, name.clone(), sized().plain(), marks::plain(), ink, r.right() - px(m::STACK) - from);
        g.agent(agent::Node { role: "ListItem", name: Some(name.into()), bounds: r, enabled: true, clickable: true, selected: Some(on), ..Default::default() });
    }
}

/// What the drawings depend on, besides the tasks.
fn drawn(v: &Main) -> u64 {
    let c = &v.cal;
    let hover = match c.hover {
        Some(Hit::Item(i, _)) => i as i64,
        Some(Hit::Plan(i)) => -2 - i as i64,
        _ => -1,
    };
    let drag = c.drag.as_ref().filter(|d| d.at.is_some()).map(|d| (d.id.clone(), format!("{:?}", d.to)));
    let ticks: Vec<u32> = v.ticked.values().map(|s| motion::progress(*s, motion::TICK).to_bits()).collect();
    style::key((c.digest, hover, &v.on, &v.chosen, v.focused, drag, (v.lingering.len(), ticks), (c.wide.to_bits(), c.high.to_bits(), c.plan)))
}

/// The hours have another height: those in the middle stay there.
pub fn refit(v: &mut Main, was: Sizes, cx: &mut Cx<Main>) {
    lay(v);
    let c = &v.cal;
    if c.month || !c.placed {
        return;
    }
    let half = f32::from(c.grid.get().size.height) / 2.0;
    let middle = (half - f32::from(c.scroll.offset().y)) / was.hour();
    c.scroll.set_offset_once_laid_out(cx, point(px(0.0), px((half - middle * sized().hour()).min(0.0))));
}

/// The room there is, before anything is drawn: the header says which days
/// show, and fewer do in a narrow window.
pub fn fit(v: &mut Main, wide: f32, high: f32) {
    // (22:00 and 10 PM are the widest hours.)
    let words = [w("all day"), hour_name(22).into()];
    let gutter = words.iter().map(|w| style::text_width_app(w, sized().detail(), &marks::plain()).ceil() + 16.0).fold(GUTTER, f32::max);
    if (v.cal.wide, v.cal.high, v.cal.gutter) == (wide, high, gutter) {
        return;
    }
    let days = v.place.view(&v.world).calendar.days as usize;
    (v.cal.wide, v.cal.high, v.cal.gutter) = (wide, high, gutter);
    if !v.cal.month && v.cal.fitting(days) != v.cal.cols {
        lay(v);
    } else {
        v.cal.measure();
    }
}

pub fn view(v: &mut Main, cx: &mut Cx<Main>) -> Element {
    let (wide, high) = (v.cal.wide, v.cal.high);
    let c = &v.cal;
    let (main, step) = (c.main(), c.step());
    let head_high = c.head_high();
    if !c.month && !c.placed {
        // (It begins an hour before now, or before eight on other days.)
        let hour = if c.col(v.now.date()).is_some() { (v.now.hour() as f32 - 1.0).min(16.0) } else { 7.0 };
        c.scroll.set_offset_once_laid_out(cx, point(px(0.0), px((8.0 - sized().hour() * hour).min(0.0))));
        v.cal.placed = true;
    }
    let c = &v.cal;
    if c.tight() && !c.placed {
        // (The week of today is in view, with the one before it.)
        let row = c.col(v.now.date()).map_or(0, |n| n / 7).saturating_sub(1);
        c.month_scroll.set_offset_once_laid_out(cx, point(px(0.0), px(-week_least() * row as f32)));
        v.cal.placed = true;
    }
    let (head, grid, side) = (v.cal.head.clone(), v.cal.grid.clone(), v.cal.side.clone());
    let key = style::key((wide.to_bits(), high.to_bits(), head_high.to_bits(), main.to_bits()));
    let seen = move |cell: Rc<Cell<Bounds<Pixels>>>| canvas(move |_, b| cell.set(b)).paint_key(key).absolute().inset_0();
    let mut body = div().relative().w(px(main)).h_full().flex_shrink_0().flex().flex_col();
    // (Where the line for a new task stands in all of it, and from where on
    // it would show.)
    let mut typed = None;
    if v.cal.month {
        grid.set(Bounds::default());
        let (cell, most) = v.cal.cell();
        let days = olo_kit::view_canvas::<Main>(paint_month).key_by::<Main>(drawn).size_full();
        let long = if v.cal.tight() { cell * v.cal.weeks as f32 } else { (high - sized().names()).floor() };
        let mut all = div().relative().w_full().h(px(long)).child(days);
        if let Some(Spot::Slot(d, None)) = v.adding.as_ref().map(|a| a.at.clone())
            && let Some(n) = v.cal.col(d)
        {
            let row = v.cal.cell_items(n).0.len().min(most.saturating_sub(1));
            let y = cell * (n / 7) as f32 + sized().number() - 3.0 + step_down() * row as f32;
            let (line, x, wide) = entry(v, step * (n % 7) as f32 + 2.0, y, 28.0, main, cx);
            all = all.child(line);
            typed = Some((x, wide, sized().names() + y + f32::from(v.cal.month_scroll.offset().y), 28.0, sized().names()));
        }
        let names = olo_kit::view_canvas::<Main>(paint_names).key_by::<Main>(|v| style::key((v.cal.first.to_string(), v.cal.step().to_bits()))).w_full().h(px(sized().names())).flex_shrink_0();
        let weeks = crate::more::upright(&v.cal.month_scroll, v.cal.tight(), all);
        body = body.child(names).child(div().relative().w_full().flex_1().min_h_0().child(weeks).child(seen(head)));
    } else {
        let names = olo_kit::view_canvas::<Main>(paint_head).key_by::<Main>(drawn).size_full();
        let mut top = div().relative().w_full().h(px(head_high)).flex_shrink_0().child(names).child(seen(head));
        let grid_lines = olo_kit::view_canvas::<Main>(paint_grid).key_by::<Main>(|v| style::key((v.cal.first.to_string(), v.cal.cols, v.now.date().to_string()))).absolute().inset_0();
        let slabs = olo_kit::view_canvas::<Main>(paint_slabs).key_by::<Main>(drawn).absolute().inset_0();
        // The time it is, drawn again as the minute turns: a line behind
        // the tasks, whose titles it would strike through, and a dot at
        // its left in front of them.
        let (at, gutter) = (v.cal.col(v.now.date()), v.cal.gutter);
        let now = |dot: bool| {
            canvas(move |g, b| {
                let Some(col) = at else { return };
                let ink = style::c(theme::palette().document_text);
                let z = crate::hub::now();
                let y = style::snap_coord(g, b.top() + px((z.hour() as f32 * 60.0 + z.minute() as f32) / 60.0 * sized().hour()));
                let x = b.left() + px(gutter + step * col as f32);
                if dot {
                    marks::disc(g, point(x, y), 7.0, ink);
                } else {
                    let r = style::snap(g, Bounds { origin: point(x, y - px(1.0)), size: size(px(step - 4.0), px(2.0)) });
                    style::fill_rect(g, r, ink);
                    g.agent(agent::Node { role: "Label", name: Some(say!("Now: {}", words::time(z.time())).into()), bounds: r, enabled: true, ..Default::default() });
                }
                g.paint_again_within((60 - z.second() as i64).max(1) as f64);
            })
            .paint_key(style::key((at, step.to_bits(), gutter.to_bits())))
            .absolute()
            .inset_0()
        };
        let mut inner = div().relative().w_full().h(px(24.0 * sized().hour())).child(grid_lines).child(now(false)).child(slabs).child(now(true));
        match v.adding.as_ref().map(|a| a.at.clone()) {
            Some(Spot::Slot(d, Some((from, long)))) => {
                if let Some(n) = v.cal.col(d) {
                    let tall = (long as f32 / 60.0 * sized().hour() - 1.0).max(28.0);
                    let y = from as f32 / 60.0 * sized().hour();
                    let (line, x, wide) = entry(v, gutter + step * n as f32 + 2.0, y, tall, main - SCROLL_BAR, cx);
                    inner = inner.child(line);
                    typed = Some((x, wide, head_high + y + f32::from(v.cal.scroll.offset().y), tall, head_high));
                }
            }
            Some(Spot::Slot(d, None)) => {
                if let Some(n) = v.cal.col(d) {
                    let y = sized().names() - 2.0 + v.cal.lane() * v.cal.fresh as f32;
                    let (line, x, wide) = entry(v, gutter + step * n as f32 + 2.0, y, 28.0, main - SCROLL_BAR, cx);
                    top = top.child(line);
                    typed = Some((x, wide, y, 28.0, 0.0));
                }
            }
            _ => {}
        }
        let scroll = v.cal.scroll.clone();
        body = body.child(top).child(div().relative().w_full().flex_1().min_h_0().child(crate::more::upright(&scroll, true, inner)).child(seen(grid)));
    }
    if let (Some((x, wide, y, tall, from)), Some(n)) = (typed, &v.names) {
        // (Over the whole of it: the part with the line in it would cut them.)
        let scroll = if v.cal.month { &v.cal.month_scroll } else { &v.cal.scroll };
        body = body.on_scroll_of(scroll, cx.listener(|_: &mut Main, _: &Point<Pixels>, cx| cx.invalidate()));
        if let Some(top) = n.beside((y, y + tall), (from, high)) {
            let pick = cx.listener(|v: &mut Main, i: &usize, cx| v.take_name(*i, cx));
            let list = div().absolute().left(px(x)).top(px(top)).child(n.view(wide, pick));
            body = body.child(list.on_mouse_down(MouseButton::Left, |_: &MouseDownEvent, cx| cx.stop_propagation()));
        }
    }
    let body = body.on_scroll_wheel(cx.listener(crate::sweep::swept));
    let mut row = div()
        .size_full()
        .flex()
        .flex_row()
        .on_mouse_down(MouseButton::Left, cx.listener(|v: &mut Main, e: &MouseDownEvent, cx| press(v, e, cx)))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|v: &mut Main, e: &MouseDownEvent, cx| {
                v.focus.focus(cx);
                let id = match hit(v, e.position) {
                    Some(Hit::Item(i, _)) => Some(v.cal.items[i].task.id.clone()),
                    Some(Hit::Plan(i)) => v.cal.late.iter().chain(&v.cal.bare).nth(i).map(|t| t.id.clone()),
                    _ => None,
                };
                if let Some(id) = id {
                    v.task_menu(&id, e.position, cx);
                }
            }),
        )
        .on_mouse_move(cx.listener(|v: &mut Main, e: &MouseMoveEvent, cx| {
            let over = hit(v, e.position).filter(|h| matches!(h, Hit::Item(..) | Hit::Plan(_)));
            if v.cal.hover != over && e.pressed_button.is_none() {
                v.cal.hover = over;
                cx.invalidate();
            }
        }))
        .child(body);
    if v.cal.shows_plan() {
        let p = theme::palette();
        let long = plan_rows(&v.cal).last().map_or(0.0, |r| r.1 + sized().short_row() + 8.0);
        let edge = canvas(|g, b| style::vline(g, b.left(), b.top(), b.bottom(), marks::line(&theme::palette()))).paint_key(8).absolute().inset_0();
        let list: Element = if long == 0.0 {
            div().p(px(m::WINDOW_INSET)).child(olo_kit::widgets::StringView::new(w("Every task has a date.")).size(sized().plain()).dim(true).wrap(true)).into_element()
        } else {
            let rows = olo_kit::view_canvas::<Main>(paint_plan).key_by::<Main>(drawn).absolute().inset_0();
            let scroll = v.cal.beside.clone();
            ScrollView::new(&scroll).border(false).auto_hide(true).background(p.document_background).child(div().relative().w_full().h(px(long)).child(rows)).into_element()
        };
        let over = v.cal.drag.as_ref().is_some_and(|d| d.to == Some(Target::Plan));
        let drop = canvas(move |g, b| {
            if over {
                let r = style::snap(g, b);
                style::frame_rect(g, r, style::c(theme::palette().control_highlight));
            }
        })
        .paint_key(over as u64)
        .absolute()
        .inset_0();
        row = row.child(div().relative().w(px(PLAN)).h_full().flex_shrink_0().child(edge).child(div().size_full().pl(px(1.0)).child(list)).child(drop).child(seen(side)));
    }
    row.into_element()
}

/// The line for a new task, on its day or its hour. It is wide enough to
/// type in, whatever the column is. With it, where it begins and how wide
/// it is.
fn entry(v: &mut Main, x: f32, y: f32, high: f32, room: f32, cx: &mut Cx<Main>) -> (Element, f32, f32) {
    let wide = (v.cal.step() - 5.0).max(200.0).min(room - 8.0);
    let x = x.min(room - wide - 4.0).max(2.0);
    let face = canvas(|g, b| {
        let p = theme::palette();
        let b = style::snap(g, b);
        style::fill_rect(g, b, style::c(p.document_background));
        style::frame_rect(g, b, style::c(p.control_highlight));
    })
    .paint_key(9)
    .absolute()
    .inset_0();
    let hint =
        v.entry.read(cx).text().is_empty().then(|| div().absolute().inset_0().flex().flex_row().items_center().child(olo_kit::widgets::StringView::new(w("New Task")).size(sized().plain()).dim(true)));
    let field = div()
        .absolute()
        .left(px(6.0))
        .right(px(4.0))
        .top(px(2.0))
        .h(px(m::CONTROL_HEIGHT))
        .children(hint)
        .child(div().absolute().inset_0().children(v.understood(cx)).child(&v.entry))
        .capture_key_down(cx.listener(list::name_key))
        .on_mouse_up(MouseButton::Left, cx.listener(|v: &mut Main, _: &olo_kit::MouseUpEvent, cx| v.unread_word(cx)));
    let line = div().absolute().left(px(x)).top(px(y)).w(px(wide)).h(px(high)).child(face).child(field).on_mouse_down(MouseButton::Left, |_: &MouseDownEvent, cx| cx.stop_propagation());
    (line.into_element(), x, wide)
}
