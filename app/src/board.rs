//! A place as a board: a column for each section, a card for each task.
//! Cards drag between the columns and within them.

use std::{cell::Cell, rc::Rc, sync::Arc};

use olo_kit::{
    Bounds, Child, Cx, Element, InteractiveElement as _, IntoElement as _, MouseButton, MouseDownEvent, MouseMoveEvent, Painter, ParentElement as _, Pixels, Point, ScrollHandle, Styled as _, agent,
    canvas, div, metrics as m, point, px, size, style, theme,
    widgets::{Button, SCROLL_BAR, ScrollView, StringView},
};
use tickbox_core::{
    Id,
    edit::To,
    look::Only,
    model::Task,
    places::{By, Group, Heading, Place, Row, Sort},
};

use crate::{
    card, list,
    markdown::Rich,
    marks::{self, CHECK, Fact, Mark, Part},
    more::{self, Bar, End, GAP},
    motion::{self, Slide},
    say,
    sizes::{Sizes, sized},
    view::{does, tool},
    win::{Main, Spot, with_command},
    words::w,
};

const HEAD: f32 = 36.0;
/// The middle of a column's heading, from its top.
pub const FIRST: f32 = 20.0;
const PAD: f32 = 12.0;
const TEXT: f32 = PAD + CHECK + 10.0;
/// A subtask on the card of the task over it: its circle stands under that
/// one's title.
const SMALL: f32 = 14.0;
const UNDER: f32 = TEXT + SMALL + 8.0;
/// One level of subtasks further.
const DEEPER: f32 = 14.0;
/// Over the first of them.
const OVER: f32 = 4.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    pub row: Row,
    facts: Vec<Vec<Fact>>,
    title: Vec<Rich>,
    project: Option<marks::Home>,
    who: Option<String>,
    waiting: bool,
    /// Its open subtasks, while they are shown.
    under: Vec<Under>,
    /// Whether it was completed when it was last laid out: on its way out
    /// it is drawn as it stood.
    done: bool,
    top: f32,
    high: f32,
}

#[derive(Debug, Clone, PartialEq)]
struct Under {
    task: Arc<Task>,
    depth: usize,
    done: bool,
}

/// The subtasks a card shows, those of its subtasks under them.
fn under(v: &Main, id: &Id, depth: usize, out: &mut Vec<Under>) {
    for task in v.world.children(id) {
        let id = task.id.clone();
        out.push(Under { depth, done: task.checked || v.lingering.contains_key(&id), task });
        if depth < 5 {
            under(v, &id, depth + 1, out);
        }
    }
}

pub struct Column {
    pub heading: Heading,
    name: String,
    /// What its section is about.
    about: String,
    pub cards: Vec<Card>,
    scroll: ScrollHandle,
    bar: Option<Child<Bar>>,
    open: usize,
    /// Its cards make room for each other.
    pub slide: Option<Slide<Card>>,
}

#[derive(Default)]
pub struct State {
    pub columns: Vec<Column>,
    scroll: ScrollHandle,
    pub drag: Option<Drag>,
    /// The card, and what of it the pointer is on.
    pub hover: Option<(usize, usize, On)>,
    /// Where the columns are in the window, as last drawn.
    area: Rc<Cell<Bounds<Pixels>>>,
    wide: f32,
    /// What the columns' heads have besides their names: a line, when a
    /// section says what it is about.
    about: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum On {
    Card,
    Circle,
    Part(Part),
    /// A subtask, and whether it is on that one's circle.
    Under(usize, bool),
}

pub struct Drag {
    ids: Vec<Id>,
    from: Point<Pixels>,
    at: Option<Point<Pixels>>,
    /// The column, and before which of its cards.
    to: Option<(usize, usize)>,
    said: bool,
    /// The press was on the card's date: let go there, it is changed.
    date: bool,
    /// It was on a subtask, which stays on its card.
    stays: bool,
}

/// The heads of the columns, all of them as high.
fn head(v: &Main) -> f32 {
    HEAD + v.board.about
}

fn column_width(room: f32, z: Sizes) -> f32 {
    // (One column in a narrow window leaves a part of the next in sight.)
    z.column().min((room - 2.0 * m::WINDOW_INSET - 28.0).max(180.0))
}

/// The columns and their cards. With `moves`, those that change because of
/// an edit made here make room for each other.
pub fn lay(v: &mut Main, moves: bool) {
    let mut old = std::mem::take(&mut v.board.columns);
    v.board.about = if v.groups.iter().all(|g| list::about_words(v, &g.heading).is_empty()) { 0.0 } else { marks::about_high() };
    let seen = f32::from(v.board.area.get().size.height) - head(v);
    let world = v.world.clone();
    let wide = if v.board.wide > 0.0 { column_width(v.board.wide, sized()) } else { sized().column() };
    let (refused, stuck, bells) = (v.refused(), v.stuck(), marks::with_reminders(&world));
    let elsewhere = !matches!(v.place, Place::Inbox | Place::Project(_));
    let mut out = Vec::new();
    let (font, z) = (marks::plain(), sized());
    // (The line for a new task has a column to stand in, also when it is the
    // first under its heading.)
    let first = v.adding.as_ref().and_then(|a| match &a.at {
        Spot::End(h) if v.groups.iter().all(|g| g.heading != *h) => Some(Group::new(h.clone())),
        _ => None,
    });
    for g in v.groups.iter().chain(&first) {
        // (What stands in no section has a column only when there is
        // something in it, or nothing else.)
        if g.heading == Heading::Plain && g.rows.is_empty() && v.groups.len() > 1 && !matches!(&v.adding, Some(a) if a.at == Spot::End(Heading::Plain)) {
            continue;
        }
        let day = if let Heading::Day(d) = g.heading { Some(d) } else { None };
        let mut y = 0.0;
        let mut cards = Vec::new();
        for r in g.rows.iter().filter(|r| r.depth == 0) {
            let t = &r.task;
            let mut facts = marks::facts(&world, t, &v.now, r.kids, refused.contains(&t.id), day, world.notes_of(&t.id).len(), bells.contains(&t.id));
            let mut row = r.clone();
            let mut kids = Vec::new();
            if v.opened.contains(&t.id) && !t.checked {
                under(v, &t.id, 0, &mut kids);
            }
            row.folds = !kids.is_empty() || !t.checked && r.kids.0 < r.kids.1;
            row.folded = row.folds && kids.is_empty();
            if let Some(Fact::Subtasks(.., arrow)) = facts.iter_mut().find(|f| matches!(f, Fact::Subtasks(..))) {
                *arrow = row.folds.then_some(row.folded);
            }
            let who = marks::whose(&world, t);
            let room = wide - TEXT - PAD - if who.is_some() { marks::PERSON + 6.0 } else { 0.0 };
            let title = Rich::title(t.name()).lines(sized().plain(), &font, room, 3);
            let project = elsewhere.then(|| marks::Home::of(&world, &t.project)).flatten();
            let facts = marks::flow(&facts, wide - TEXT - PAD, 2);
            let lines = title.len() + facts.len() + project.is_some() as usize;
            let high = z.card_room() + z.card_line() * lines as f32 + if kids.is_empty() { 0.0 } else { OVER + z.card_under() * kids.len() as f32 };
            cards.push(Card { row, facts, title, project, who, waiting: stuck.contains(&t.id), under: kids, done: t.checked || v.lingering.contains_key(&t.id), top: y, high });
            y += high + z.card_gap();
        }
        let mut was = old.iter().position(|c| c.heading == g.heading).map(|n| old.swap_remove(n));
        let (kept, bar) = was.as_mut().map(|c| (c.scroll.clone(), c.bar.take())).unwrap_or_default();
        let slide = was.filter(|c| moves && (v.here.is() || c.slide.is_some())).and_then(|c| {
            let key = |x: &Card| motion::key(v.book.now(&x.row.task.id));
            let now = cards.iter().map(|x| motion::To { key: key(x), high: x.high + z.card_gap(), still: false }).collect();
            let stood = c.cards.into_iter().map(|x| motion::Row { key: key(&x), high: x.high + z.card_gap(), what: x }).collect();
            Slide::on(c.slide, stood, now, seen, v.scale)
        });
        let name = if g.heading == Heading::Plain { w("No Section").to_string() } else { list::heading_words(v, &g.heading) };
        out.push(Column { heading: g.heading.clone(), name, about: list::about_words(v, &g.heading), open: cards.iter().filter(|c| !c.row.task.checked).count(), cards, scroll: kept, bar, slide });
    }
    v.board.columns = out;
}

impl Column {
    /// Where a card is now: its top, and how much of it shows.
    fn stands(&self, i: usize) -> (f32, f32) {
        let c = &self.cards[i];
        self.slide.as_ref().map_or((c.top, c.high), |s| (s.at.tops[i], s.at.own[i].min(c.high)))
    }

    /// The foot of the cards and of the room under them: once nothing
    /// moves, and now.
    fn foot(&self) -> (f32, f32) {
        let rest = self.cards.last().map_or(0.0, |x| x.top + x.high + sized().card_gap());
        (rest, self.slide.as_ref().and_then(|s| s.at.tops.last().copied()).unwrap_or(rest))
    }
}

/// The tops of a column's cards, and the last one's foot.
fn tops(c: &Column) -> Vec<f32> {
    c.cards.iter().map(|x| x.top).chain(c.cards.last().map(|x| x.top + x.high)).collect()
}

/// Lays the cards out in other sizes than they were in: what is looked at
/// stays where it is.
pub fn refit(v: &mut Main, was: Sizes, cx: &mut Cx<Main>) {
    let stood: Vec<(Heading, Vec<f32>)> = v.board.columns.iter().map(|c| (c.heading.clone(), tops(c))).collect();
    let above = head(v);
    lay(v, false);
    let lower = crate::view::lower(v, was) + head(v) - above;
    let on = v.on.as_ref().and_then(|id| find(v, id));
    let high = f32::from(v.board.area.get().size.height) - head(v);
    for (k, c) in v.board.columns.iter().enumerate() {
        let Some((_, old)) = stood.iter().find(|s| s.0 == c.heading) else { continue };
        let at = on.filter(|o| o.0 == k).map(|o| o.1);
        let now: Vec<f32> = tops(c).iter().map(|y| y + lower).collect();
        let y = crate::sizes::stays(old, &now, f32::from(c.scroll.offset().y), high, at);
        c.scroll.set_offset_once_laid_out(cx, point(px(0.0), px(y)));
    }
    let x = f32::from(v.board.scroll.offset().x) * (column_width(v.board.wide, sized()) + GAP) / (column_width(v.board.wide, was) + GAP);
    v.board.scroll.set_offset_once_laid_out(cx, point(px(x), px(0.0)));
}

fn find(v: &Main, id: &Id) -> Option<(usize, usize)> {
    v.board.columns.iter().enumerate().find_map(|(k, c)| c.cards.iter().position(|x| x.row.task.id == *id).map(|i| (k, i)))
}

/// A card's place, its column first, and which of its subtasks.
type Stop = (usize, usize, Option<usize>);

/// Every task on the board, down each column: the cards and the subtasks
/// that show on them.
fn stops(v: &Main) -> impl Iterator<Item = (Stop, &Id)> {
    v.board.columns.iter().enumerate().flat_map(|(k, c)| {
        c.cards.iter().enumerate().flat_map(move |(i, x)| {
            let own = std::iter::once(((k, i, None), &x.row.task.id));
            own.chain(x.under.iter().enumerate().map(move |(n, u)| ((k, i, Some(n)), &u.task.id)))
        })
    })
}

fn row_of(v: &Main, at: Stop) -> usize {
    stops(v).position(|s| s.0 == at).unwrap_or(0)
}

pub fn ids(v: &Main) -> Vec<Id> {
    stops(v).map(|s| s.1.clone()).collect()
}

/// Where a task is: the place with the keyboard, when it has more.
fn stop_of(v: &Main, id: &Id) -> Option<Stop> {
    let on = stops(v).nth(v.on_row).filter(|s| s.1 == id);
    on.or_else(|| stops(v).find(|s| s.1 == id)).map(|s| s.0)
}

/// The top and the height of a card, or of one of its subtasks, in its
/// column.
fn stretch(c: &Card, n: Option<usize>) -> (f32, f32) {
    n.map_or((c.top, c.high), |n| (c.top + c.under_at(n), sized().card_under()))
}

pub fn reveal(v: &Main, id: &Id) {
    let Some((k, i, n)) = stop_of(v, id) else { return };
    let c = &v.board.columns[k];
    let (top, high) = stretch(&c.cards[i], n);
    let clear = more::clear(high, f32::from(c.scroll.bounds().size.height));
    c.scroll.reveal_span(px((top - clear).max(0.0)), px(top + high + clear));
}

fn entry_high() -> f32 {
    sized().card_room() + sized().card_line()
}

/// Brings the line for a new task into view, and the names under it.
pub fn reveal_entry(v: &Main) {
    let Some(c) = v.adding.as_ref().and_then(|a| v.board.columns.iter().find(|c| a.at == Spot::End(c.heading.clone()))) else { return };
    let top = c.foot().0;
    c.scroll.reveal_span(px(top), px(top + entry_high() + v.names.as_ref().map_or(0.0, |n| n.high()) + m::SPACING));
}

/// The focus goes to another card: along its column, or to the one beside.
pub fn step(v: &mut Main, across: isize, down: isize, cx: &mut Cx<Main>) -> bool {
    let at = v.on.as_ref().and_then(|id| stop_of(v, id));
    let cols = &v.board.columns;
    let to = match at {
        None => cols.iter().position(|c| !c.cards.is_empty()).map(|k| (k, 0, None)),
        Some(at) if across == 0 => {
            let all: Vec<Stop> = stops(v).map(|s| s.0).filter(|s| s.0 == at.0).collect();
            let i = all.iter().position(|s| *s == at).unwrap_or(0);
            all.get((i as isize + down).clamp(0, all.len() as isize - 1) as usize).copied()
        }
        Some((k, i, _)) => {
            let mut n = k as isize + across;
            loop {
                match usize::try_from(n).ok().and_then(|n| cols.get(n)) {
                    None => break None,
                    Some(c) if !c.cards.is_empty() => break Some((n as usize, i.min(c.cards.len() - 1), None)),
                    _ => n += across,
                }
            }
        }
    };
    if let Some((row, (at, id))) = to.and_then(|to| stops(v).enumerate().find(|s| s.1.0 == to)) {
        let (k, id) = (at.0, id.clone());
        let wide = column_width(v.board.wide, sized());
        let x = (wide + GAP) * k as f32;
        v.board.scroll.reveal(cx, px(x), px(x + wide));
        (v.on, v.on_row) = (Some(id.clone()), row);
        reveal(v, &id);
        cx.invalidate();
    }
    true
}

/// The column a point is over, where in its cards that is (from the top
/// of the first), and how far from the column's left.
fn at(v: &Main, p: Point<Pixels>) -> Option<(usize, f32, f32)> {
    let area = v.board.area.get();
    if !area.contains(&p) {
        return None;
    }
    let wide = column_width(v.board.wide, sized());
    let x = f32::from(p.x - area.left() - v.board.scroll.offset().x) - m::WINDOW_INSET;
    let k = (x / (wide + GAP)).floor();
    let k = usize::try_from(k as i32).ok().filter(|k| *k < v.board.columns.len())?;
    let y = f32::from(p.y - area.top()) - head(v) - f32::from(v.board.columns[k].scroll.offset().y);
    let x = x - k as f32 * (wide + GAP);
    (x < wide).then_some((k, y, x))
}

fn card_at(v: &Main, p: Point<Pixels>) -> Option<(usize, usize, f32, f32)> {
    let (k, y, x) = at(v, p)?;
    // (Not one scrolled under the column's name.)
    if f32::from(p.y - v.board.area.get().top()) < head(v) {
        return None;
    }
    let c = &v.board.columns[k];
    let i = (0..c.cards.len()).find(|i| (c.stands(*i).0..c.stands(*i).0 + c.stands(*i).1).contains(&y))?;
    Some((k, i, x, y - c.stands(i).0))
}

/// The parts of a card's facts that a click is for.
fn parts(v: &Main, c: &Card) -> Vec<Part> {
    let date = v.date_opens(&c.row.task).then_some(Part::Date);
    date.into_iter().chain(c.row.folds.then_some(Part::Subtasks)).collect()
}

/// What of a card a point `x` and `y` from its top left is on.
fn on(v: &Main, c: &Card, x: f32, y: f32) -> On {
    let t = &c.row.task;
    if !t.uncompletable() && x < PAD + CHECK + 5.0 && y < sized().card_first() + CHECK / 2.0 + 5.0 {
        return On::Circle;
    }
    if let Some(n) = (0..c.under.len()).find(|n| (c.under_at(*n)..c.under_at(*n) + sized().card_under()).contains(&y)) {
        let left = under_x(&c.under[n]) - UNDER + TEXT;
        return On::Under(n, !c.under[n].task.uncompletable() && (left - 4.0..left + SMALL + 4.0).contains(&x));
    }
    let (parts, right) = (parts(v, c), px(column_width(v.board.wide, sized()) - PAD));
    let part = c.facts.iter().enumerate().find_map(|(n, line)| marks::part_at(line, &parts, point(px(x), px(y)), px(TEXT), right, px(c.line(n))));
    part.map_or(On::Card, On::Part)
}

/// Where a subtask's title begins, from its card's left.
fn under_x(u: &Under) -> f32 {
    UNDER + DEEPER * u.depth as f32
}

impl Card {
    /// The middle of a line of its facts, from its top.
    fn line(&self, n: usize) -> f32 {
        sized().card_first() + sized().card_line() * (self.title.len() + n) as f32
    }

    /// The top of a subtask, from its own.
    fn under_at(&self, n: usize) -> f32 {
        let z = sized();
        self.high - z.card_room() / 2.0 - z.card_under() * (self.under.len() - n) as f32
    }
}

/// A card from its title on, or for a `date` from there, or one of its
/// subtasks: what a panel about it hangs under. None when it can't be seen.
pub fn part_of(v: &Main, id: &Id, date: bool) -> Option<Bounds<Pixels>> {
    let (k, i, n) = stop_of(v, id)?;
    let c = &v.board.columns[k].cards[i];
    let (area, (top, high)) = (v.board.area.get(), stretch(c, n));
    let (from, to) = match n {
        Some(n) => (under_x(&c.under[n]) - TEXT, under_x(&c.under[n]) - TEXT + 1.0),
        None => c.facts.iter().find_map(|l| marks::part_in(l, Part::Date, f32::MAX)).filter(|_| date).unwrap_or((0.0, 1.0)),
    };
    let left = area.left() + v.board.scroll.offset().x + px(m::WINDOW_INSET + (column_width(v.board.wide, sized()) + GAP) * k as f32 + TEXT + from);
    let r = Bounds { origin: point(left, area.top() + px(head(v) + top) + v.board.columns[k].scroll.offset().y), size: size(px(to - from), px(high)) };
    let cards = Bounds { origin: point(area.left(), area.top() + px(head(v))), size: size(area.size.width, area.size.height - px(head(v))) };
    Some(r.intersect(&cards)).filter(|r| r.size.height > px(0.0) && r.size.width > px(0.0))
}

fn press(v: &mut Main, e: &MouseDownEvent, cx: &mut Cx<Main>) {
    let typing = v.adding.is_some() && !v.entry.read(cx).text().trim().is_empty();
    if v.adding.is_some() && !typing {
        v.adding = None;
        v.rework(cx);
    }
    v.focus.focus(cx);
    cx.invalidate();
    let Some((k, i, x, y)) = card_at(v, e.position) else {
        v.on = None;
        return;
    };
    let c = &v.board.columns[k].cards[i];
    let (folded, on) = (c.row.folded, on(v, c, x, y));
    let n = if let On::Under(n, _) = on { Some(n) } else { None };
    let id = n.map_or(&c.row.task, |n| &c.under[n].task).id.clone();
    v.on_row = row_of(v, (k, i, n));
    if matches!(on, On::Circle | On::Under(_, true)) {
        v.on = Some(id.clone());
        v.check(&id, cx);
        return;
    }
    if with_command(&e.modifiers) || e.modifiers.shift {
        v.choose(&id, e.modifiers.shift, cx);
        return;
    }
    if on == On::Part(Part::Subtasks) {
        v.fold(&id, !folded, cx);
        return;
    }
    let ids = if v.chosen.contains(&id) { v.chosen.clone() } else { vec![id.clone()] };
    v.on = Some(id);
    v.board.drag = Some(Drag { ids, from: e.position, at: None, to: None, said: false, date: on == On::Part(Part::Date), stays: n.is_some() });
}

pub fn moved(v: &mut Main, e: &MouseMoveEvent, cx: &mut Cx<Main>) {
    let Some(d) = &v.board.drag else { return };
    if e.pressed_button != Some(MouseButton::Left) {
        v.board.drag = None;
        cx.invalidate();
        return;
    }
    let far = f32::from(e.position.x - d.from.x).abs().max(f32::from(e.position.y - d.from.y).abs());
    if d.at.is_none() && far < 5.0 {
        return;
    }
    if d.stays || d.ids.iter().any(|i| v.shown().tasks.get(i).is_none_or(|t| !v.may_change(&t.project))) {
        v.board.drag = None;
        return;
    }
    // (Whatever still moved is there now.)
    v.board.columns.iter_mut().for_each(|c| c.slide = None);
    let to = at(v, e.position).map(|(k, y, _)| {
        let cards = &v.board.columns[k].cards;
        (k, cards.iter().filter(|c| !c.row.task.checked).position(|c| y < c.top + c.high / 2.0).unwrap_or(cards.iter().filter(|c| !c.row.task.checked).count()))
    });
    let sorted = Sort::of(&v.place, v.shown()).by != By::Manual;
    let own = v.on.as_ref().and_then(|i| find(v, i)).map(|f| f.0);
    // (Another column takes it wherever; within one, only an order made
    // by hand can be changed by hand.)
    let to = to.filter(|(k, _)| !sorted || Some(*k) != own);
    let how = (sorted && to.is_none()).then(|| say!("Sorted by {}. Choose Manual in Display to reorder.", v.sorted_by()));
    if let Some(d) = &mut v.board.drag {
        (d.at, d.to) = (Some(e.position), to);
        if let Some(how) = how
            && !std::mem::replace(&mut d.said, true)
        {
            olo_kit::tip::show_now(cx, "sorted", how, Bounds { origin: e.position, size: size(px(1.0), px(18.0)) });
        }
    }
    cx.invalidate();
}

pub fn release(v: &mut Main, cx: &mut Cx<Main>) {
    let Some(d) = v.board.drag.take() else { return };
    olo_kit::tip::hide(cx);
    cx.invalidate();
    if d.at.is_none() {
        let Some(id) = v.on.clone() else { return };
        if d.date {
            v.pressed_at = part_of(v, &id, true);
            crate::date::open(v, vec![id], crate::date::What::Date, cx);
            v.pressed_at = None;
        } else {
            card::open(v, &id, cx);
        }
        return;
    }
    let Some(at) = d.at else { return };
    let card = v.on.as_ref().and_then(|id| find(v, id)).map(|(k, i)| v.board.columns[k].cards[i].clone());
    list::let_go(v, &d.ids, drops(v, &d, at), at - ghost_from(), card, cx);
}

/// Where a card that is let go there would go.
fn drops(v: &Main, d: &Drag, at: Point<Pixels>) -> Option<list::Drop> {
    // (On a place in the sidebar, as from the list.)
    if let Some(p) = crate::side::place_at(v, at) {
        return Some(list::Drop::Place(p));
    }
    let (k, slot) = d.to?;
    let c = &v.board.columns[k];
    let after = c.cards.iter().filter(|x| !x.row.task.checked).take(slot).map(|x| x.row.task.id.clone()).filter(|id| !d.ids.contains(id)).last();
    match &c.heading {
        Heading::Section(s) => Some(list::Drop::Slot { to: To::Section(s.clone()), after, line: 0, depth: 0 }),
        Heading::Plain => Some(list::Drop::Slot { to: To::Project(v.project()?), after, line: 0, depth: 0 }),
        h if list::gives(h) => Some(list::Drop::Into(h.clone(), 0)),
        _ => None,
    }
}

fn card_key(v: &Main, k: usize) -> u64 {
    let c = &v.board.columns[k];
    let on: Vec<bool> = c.cards.iter().map(|x| selected(v, &x.row.task.id)).collect();
    let under: Vec<_> = c.cards.iter().flat_map(|x| &x.under).map(|u| (&u.task.title, u.depth, u.task.priority, v.done(&u.task).key(), selected(v, &u.task.id))).collect();
    let cards: Vec<_> =
        c.cards.iter().map(|x| (&x.facts, &x.title, &x.project, &x.who, x.waiting, x.row.task.priority, v.done(&x.row.task).key(), x.row.task.uncompletable(), x.top.to_bits())).collect();
    let held: Vec<_> = c.cards.iter().map(|x| (held(v, &x.row.task.id), list::lands(v, &x.row.task.id))).collect();
    let lit: Vec<u32> = c.cards.iter().map(|x| v.light(&x.row.task.id).to_bits()).collect();
    let way = c.slide.as_ref().map(|s| s.far.to_bits());
    style::key(((cards, on, held, under), v.focused, v.board.hover.filter(|h| h.0 == k), way, lit, crate::faces::turn()))
}

fn held(v: &Main, id: &Id) -> bool {
    v.board.drag.as_ref().is_some_and(|d| d.at.is_some() && d.ids.contains(id)) || list::held(v, id)
}

fn selected(v: &Main, id: &Id) -> bool {
    v.chosen.contains(id) || v.chosen.is_empty() && v.on.as_ref() == Some(id)
}

fn paint(v: &Main, g: &mut Painter, b: Bounds<Pixels>, k: usize) {
    olo_kit::review::own_grid(g, b);
    let p = theme::palette();
    let col = &v.board.columns[k];
    let at = |g: &Painter, top: f32, high: f32| style::snap(g, Bounds { origin: point(b.left(), b.top() + px(top)), size: size(b.size.width, px(high)) });
    if let Some(s) = &col.slide {
        for (gone, (top, high)) in s.gone.iter().zip(&s.at.gone) {
            let r = at(g, *top, *high);
            motion::partly(g, r, *high, 1.0 - s.far, p.panel_background, |g| {
                let mut y = *top;
                for c in &gone.rows {
                    if y >= top + high {
                        break;
                    }
                    paint_card(v, g, at(g, y, c.what.high), &c.what, None, true, &p);
                    y += c.high;
                }
            });
        }
    }
    for (i, c) in col.cards.iter().enumerate() {
        let (top, shown) = col.stands(i);
        tell(v, g, at(g, top, shown), c);
        // (The place of one that is still on its way there is empty.)
        if list::lands(v, &c.row.task.id) {
            continue;
        }
        let r = at(g, top, c.high);
        let hover = v.board.hover.filter(|h| (h.0, h.1) == (k, i)).map(|h| h.2);
        match col.slide.as_ref().and_then(|s| s.stands(i)) {
            None => paint_card(v, g, r, c, hover, false, &p),
            // (One that grows has its own foot all the way.)
            Some((_, strong)) => {
                let own = if strong < 1.0 { r } else { at(g, top, shown) };
                motion::partly(g, r, shown, strong, p.panel_background, |g| paint_card(v, g, own, c, hover, false, &p));
            }
        }
        motion::light(g, at(g, top, shown), v.light(&c.row.task.id));
    }
}

/// `gone`: the card isn't in the column any more.
fn paint_card(v: &Main, g: &mut Painter, r: Bounds<Pixels>, c: &Card, hover: Option<On>, gone: bool, p: &olo_theme::Palette) {
    let t = &c.row.task;
    let on = !gone && selected(v, &t.id);
    let (ground, one) = list::ground(v, on, hover.is_some(), p);
    let edge = if on { style::c(p.control_highlight) } else { marks::line(p) };
    g.paint_quad(olo_kit::fill(r, edge).corner_radii(px(m::CARD_RADIUS)));
    let w1 = px(marks::whole(g, 1.0));
    let inner = Bounds { origin: point(r.left() + w1, r.top() + w1), size: size(r.size.width - w1 * 2.0, r.size.height - w1 * 2.0) };
    g.paint_quad(olo_kit::fill(inner, style::c(ground)).corner_radii(px(m::CARD_RADIUS) - w1));
    let done = if gone { c.done } else { t.checked || v.lingering.contains_key(&t.id) };
    let tick = if gone { done.into() } else { v.done(t) };
    let quiet = one.unwrap_or_else(|| style::secondary_text(p));
    let ink = if held(v, &t.id) { quiet } else { one.unwrap_or_else(|| style::c(p.document_text)) };
    let first = r.top() + px(sized().card_first());
    let circle = point(r.left() + px(PAD + CHECK / 2.0), first);
    if !t.uncompletable() {
        marks::check(g, circle, CHECK, t.p(), tick, ground, p);
        let column = || find(v, &t.id).map(|(k, _)| v.board.columns[k].scroll.clone());
        v.cheer.drawn(&t.id, circle, || column().into_iter().chain([v.board.scroll.clone()]).collect());
        if hover == Some(On::Circle) && !done && v.may_change(&t.project) {
            marks::check_over(g, circle, CHECK, t.p(), ground, p);
        }
    }
    let x = r.left() + px(TEXT);
    let right = r.right() - px(PAD);
    let mut cy = first;
    let mut end = right;
    if let Some(name) = &c.who {
        marks::person(g, point(right - px(marks::PERSON / 2.0), first), marks::PERSON, name, &say!("Assigned to {}", name), ground);
        end -= px(marks::PERSON + 6.0);
    }
    for l in &c.title {
        marks::title(g, l, x, cy, sized().plain(), end - x, (ink, quiet), tick);
        cy += px(sized().card_line());
    }
    for line in &c.facts {
        if let Some(On::Part(part)) = hover {
            marks::part_over(g, line, part, x, right, cy, ground, p);
        }
        marks::second_line(g, line, x, right, cy, ground, p, one);
        cy += px(sized().card_line());
    }
    if let Some(home) = &c.project {
        home.sign(g, x, cy, ground);
        style::label_fit(g, x + px(marks::MARK), cy, style::Align::Left, home.name.clone(), sized().detail(), marks::plain(), quiet, right - x - px(marks::MARK));
    }
    if c.waiting {
        marks::mark(g, Mark::Waiting, r.right() - px(16.0), r.top() + px(11.0), quiet);
    }
    for (n, u) in c.under.iter().enumerate() {
        let row = Bounds { origin: point(r.left() + px(TEXT - 6.0), r.top() + px(c.under_at(n))), size: size(r.size.width - px(TEXT - 6.0 + 6.0), px(sized().card_under())) };
        let over = if let Some(On::Under(k, circle)) = hover.filter(|h| matches!(h, On::Under(k, _) if *k == n)) { Some((k, circle)) } else { None };
        let on = !gone && selected(v, &u.task.id);
        // (On a card that is selected the ground is that one's.)
        let (ground, ink, quiet) = if on || over.is_some() && one.is_none() {
            let (ground, one) = list::ground(v, on, true, p);
            let ground = if on { ground } else { style::hovered_ground(p, ground) };
            g.paint_quad(olo_kit::fill(style::snap(g, row), style::c(ground)).corner_radii(px(m::CARD_RADIUS)));
            (ground, one.unwrap_or_else(|| style::c(p.document_text)), one.unwrap_or_else(|| style::secondary_text(p)))
        } else {
            (ground, ink, quiet)
        };
        let x = r.left() + px(under_x(u));
        let circle = point(x - px(UNDER - TEXT - SMALL / 2.0), row.center().y);
        let tick = if gone { u.done.into() } else { v.done(&u.task) };
        if !u.task.uncompletable() {
            marks::check(g, circle, SMALL, u.task.p(), tick, ground, p);
            if over.is_some_and(|o| o.1) && !u.done && v.may_change(&u.task.project) {
                marks::check_over(g, circle, SMALL, u.task.p(), ground, p);
            }
        }
        marks::title(g, &Rich::title(u.task.name()), x, circle.y, sized().detail(), row.right() - px(4.0) - x, (ink, quiet), tick);
    }
}

/// What agents are told of a card that stands in `r`.
fn tell(v: &Main, g: &mut Painter, r: Bounds<Pixels>, c: &Card) {
    let t = &c.row.task;
    let name = crate::markdown::plain(t.name());
    let (on, may) = (selected(v, &t.id), v.may_change(&t.project));
    let circle = Bounds { origin: point(r.left() + px(PAD), r.top() + px(sized().card_first() - CHECK / 2.0)), size: size(px(CHECK), px(CHECK)) };
    // (The card before its circle: `told` says why.)
    g.agent(agent::Node {
        role: "ListItem",
        name: Some(name.clone().into()),
        value: marks::told(t.p(), &c.facts.concat(), c.project.as_ref(), c.who.as_deref(), c.waiting),
        bounds: r,
        enabled: true,
        clickable: true,
        selected: Some(on),
        focused: on && v.focused,
        ..Default::default()
    });
    if !t.uncompletable() && circle.bottom() <= r.bottom() {
        let done = t.checked || v.lingering.contains_key(&t.id);
        g.agent(agent::Node { role: "CheckBox", name: Some(name.into()), bounds: circle, enabled: may, clickable: true, checked: Some(done), ..Default::default() });
    }
    for (n, line) in c.facts.iter().enumerate() {
        marks::tell_parts(g, line, &parts(v, c), c.row.folded, r.left() + px(TEXT), r.right() - px(PAD), r.top() + px(c.line(n)));
    }
    for (n, u) in c.under.iter().enumerate() {
        let row = Bounds { origin: point(r.left() + px(TEXT), r.top() + px(c.under_at(n))), size: size(r.size.width - px(TEXT + PAD), px(sized().card_under())) };
        if row.bottom() > r.bottom() {
            break;
        }
        let (name, on) = (crate::markdown::plain(u.task.name()), selected(v, &u.task.id));
        let circle = Bounds { origin: point(r.left() + px(under_x(u) - UNDER + TEXT), row.center().y - px(SMALL / 2.0)), size: size(px(SMALL), px(SMALL)) };
        let value = marks::told(u.task.p(), &[], None, None, false);
        g.agent(agent::Node {
            role: "ListItem",
            name: Some(name.clone().into()),
            value,
            bounds: row,
            enabled: true,
            clickable: true,
            selected: Some(on),
            focused: on && v.focused,
            ..Default::default()
        });
        if !u.task.uncompletable() {
            g.agent(agent::Node { role: "CheckBox", name: Some(name.into()), bounds: circle, enabled: may, clickable: true, checked: Some(u.done), ..Default::default() });
        }
    }
}

pub fn view(v: &mut Main, room: f32, high: f32, cx: &mut Cx<Main>) -> Element {
    if v.board.wide != room {
        v.board.wide = room;
        lay(v, false);
    }
    let wide = column_width(room, sized());
    let high = high.max(head(v) + 80.0);
    let n = v.board.columns.len();
    let may = v.project().is_some_and(|p| v.may_change(&p));
    let sections = matches!(v.place, Place::Inbox | Place::Project(_));
    // (The last card goes before the board says that it is empty. The days
    // of Upcoming stay, and so does what a project begins with: its first
    // sections are made there.)
    let begins = n > 0 && (v.place == Place::Upcoming || sections && may) && Only::of(&v.place, v.shown()).is_empty();
    if !begins
        && v.board.columns.iter().all(|c| c.slide.is_none())
        && let Some(e) = list::nothing(v, cx)
    {
        return e;
    }
    let all = (n + (sections && may) as usize) as f32 * (wide + GAP) - GAP + 2.0 * m::WINDOW_INSET;
    let mut row = div().flex().flex_row().gap(px(GAP)).px(px(m::WINDOW_INSET)).flex_shrink_0().w(px(all.max(room))).h(px(if all > room + 0.5 { high - SCROLL_BAR } else { high }));
    for k in 0..n {
        row = row.child(column(v, k, wide, cx));
    }
    if sections && may {
        row = row.child(div().w(px(wide)).flex_shrink_0().pt(px(6.0)).child(div().flex().child(Button::new(w("New Section…")).id("new-section").small().on_click(does(cx, "new-section")))));
    }
    let area = v.board.area.clone();
    let scroll = v.board.scroll.clone();
    let ghost = ghost(v, wide);
    div()
        .relative()
        .size_full()
        // (Its own ground, as a list has: a column may stand anywhere against
        // the window's edge.)
        .child(
            canvas(move |g, b| {
                style::fill_rect(g, style::snap(g, b), style::c(theme::palette().panel_background));
                area.set(b)
            })
            .paint_key(style::key((room.to_bits(), high.to_bits())))
            .absolute()
            .inset_0(),
        )
        .on_mouse_down(MouseButton::Left, cx.listener(|v: &mut Main, e: &MouseDownEvent, cx| press(v, e, cx)))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|v: &mut Main, e: &MouseDownEvent, cx| {
                v.focus.focus(cx);
                if let Some((k, i, x, y)) = card_at(v, e.position) {
                    let c = &v.board.columns[k].cards[i];
                    let n = if let On::Under(n, _) = on(v, c, x, y) { Some(n) } else { None };
                    let id = n.map_or(&c.row.task, |n| &c.under[n].task).id.clone();
                    v.on_row = row_of(v, (k, i, n));
                    v.task_menu(&id, e.position, cx);
                } else if let Some((k, ..)) = at(v, e.position)
                    && let Heading::Section(s) = v.board.columns[k].heading.clone()
                {
                    list::section_menu(v, &s, e.position, cx);
                }
            }),
        )
        .on_mouse_move(cx.listener(|v: &mut Main, e: &MouseMoveEvent, cx| {
            let over = card_at(v, e.position).map(|(k, i, x, y)| (k, i, on(v, &v.board.columns[k].cards[i], x, y)));
            if v.board.hover != over && e.pressed_button.is_none() {
                v.board.hover = over;
                cx.invalidate();
            }
        }))
        .child(ScrollView::new(&scroll).border(false).horizontal(all > room + 0.5).vertical(false).child(row))
        .children(ghost)
        .into_element()
}

fn column(v: &mut Main, k: usize, wide: f32, cx: &mut Cx<Main>) -> Element {
    let c = &v.board.columns[k];
    let (name, n) = (c.name.clone(), c.open);
    let heading = c.heading.clone();
    let quiet = heading == Heading::Plain;
    let key = style::key((&name, n));
    let title = canvas(move |g, b| {
        let p = theme::palette();
        let ink = if quiet { style::secondary_text(&p) } else { style::c(p.panel_text) };
        let at = style::label_fit(g, b.left(), b.top() + px(FIRST), style::Align::Left, name.clone(), sized().plain(), marks::bold(), ink, b.size.width - px(28.0));
        style::label(g, at.right() + px(8.0), b.top() + px(FIRST), style::Align::Left, n.to_string(), sized().plain(), marks::plain(), style::secondary_text(&p));
        g.agent(agent::Node { role: "Heading", name: Some(name.clone().into()), value: Some(n.to_string().into()), bounds: at, enabled: true, ..Default::default() });
    })
    .paint_key(key)
    .flex_1()
    .min_w_0()
    .h_full();
    let about = c.about.clone();
    let mut head = div().w_full().h(px(HEAD)).flex_shrink_0().flex().flex_row().items_center().child(title);
    if let Heading::Section(s) = &heading {
        let s = s.clone();
        let more = tool(
            format!("section-{s}"),
            w("Section"),
            Mark::More,
            cx.listener(move |v: &mut Main, _: &olo_kit::ClickEvent, cx| {
                let b = cx.listener_bounds();
                list::section_menu(v, &s, point(b.left(), b.bottom()), cx);
            }),
        );
        head = head.child(more);
    }
    let about = (!about.is_empty()).then(|| {
        let opens = v.project().is_some_and(|p| v.may_change(&p));
        let line = crate::view::about(&about, wide, opens, if let Heading::Section(s) = &heading { format!("section-describe:{s}") } else { String::new() }, cx);
        div().absolute().left(px(0.0)).top(px(FIRST + 2.0 + (v.board.about / 2.0).round())).child(line)
    });
    let head = div().relative().w_full().h(px(self::head(v))).flex_shrink_0().child(head).children(about);
    let (rest, foot) = c.foot();
    let adding = matches!(&v.adding, Some(a) if a.at == Spot::End(heading.clone()));
    let may = !v.read_only() && list::takes_tasks(&v.place) && v.project().is_none_or(|p| v.may_change(&p)) && !matches!(heading, Heading::Overdue | Heading::Unread(..));
    let last = if adding {
        // (The names offered under it need room to stand in.)
        entry_high() + v.names.as_ref().map_or(2.0, |n| n.high())
    } else if may {
        sized().short_row()
    } else {
        0.0
    };
    // (Not narrower beside a bar: the titles were broken for this width.)
    let mut body = div()
        .relative()
        .w(px(wide))
        .h(px(foot.max(rest) + last + m::SPACING))
        .child(olo_kit::view_canvas::<Main>(move |v, g, b| paint(v, g, b, k)).key_by::<Main>(move |v| card_key(v, k)).absolute().inset_0());
    if adding {
        let p4 = v.typed.priority.map_or(4, |a| 5 - a);
        let face = canvas(move |g, b| {
            let p = theme::palette();
            let b = style::snap(g, b);
            style::fill_rect(g, b, style::c(p.document_background));
            style::frame_rect(g, b, style::c(p.control_highlight));
            marks::check(g, point(b.left() + px(PAD + CHECK / 2.0), b.center().y), CHECK, p4, false, p.document_background, &p);
        })
        .paint_key(p4 as u64)
        .absolute()
        .inset_0();
        let hint = v.entry.read(cx).text().is_empty().then(|| div().absolute().inset_0().flex().flex_row().items_center().child(StringView::new(w("New Task")).size(sized().plain()).dim(true)));
        body = body.child(
            div()
                .absolute()
                .left(px(0.0))
                .right(px(0.0))
                .top(px(foot))
                .h(px(entry_high()))
                .child(face)
                .child(
                    div()
                        .absolute()
                        .left(px(TEXT))
                        .right(px(6.0))
                        .top(px((entry_high() - m::CONTROL_HEIGHT) / 2.0))
                        .h(px(m::CONTROL_HEIGHT))
                        .children(hint)
                        .child(div().absolute().inset_0().children(v.understood(cx)).child(&v.entry))
                        .capture_key_down(cx.listener(list::name_key))
                        .on_mouse_up(MouseButton::Left, cx.listener(|v: &mut Main, _: &olo_kit::MouseUpEvent, cx| v.unread_word(cx))),
                )
                .on_mouse_down(MouseButton::Left, |_: &MouseDownEvent, cx| cx.stop_propagation()),
        );
        if let Some(n) = &v.names {
            let pick = cx.listener(|v: &mut Main, i: &usize, cx| v.take_name(*i, cx));
            let names = div().absolute().left(px(0.0)).top(px(foot + entry_high())).child(n.view(wide, pick));
            body = body.child(names.on_mouse_down(MouseButton::Left, |_: &MouseDownEvent, cx| cx.stop_propagation()));
        }
    } else if may {
        let word = format!("end:{}", crate::win::heading_word(&heading));
        let line = olo_kit::widgets::control(format!("new-in-{k}"), wide, sized().short_row(), |g, b, s| {
            let p = theme::palette();
            let ink = if s.hovered || s.focused { style::c(p.panel_text) } else { style::secondary_text(&p) };
            marks::mark(g, Mark::Plus, b.left() + px(PAD + 4.0), b.center().y, ink);
            style::label(g, b.left() + px(TEXT), b.center().y, style::Align::Left, w("New Task"), sized().plain(), marks::plain(), ink);
        })
        .focusable()
        .agent("Button", w("New Task"), None)
        .on_click(cx.listener(move |v: &mut Main, _: &olo_kit::ClickEvent, cx| v.add_at(&word, cx)));
        body = body.child(div().absolute().left(px(0.0)).right(px(0.0)).top(px(foot)).child(line).on_mouse_down(MouseButton::Left, |_: &MouseDownEvent, cx| cx.stop_propagation()));
    }
    if let Some((to, slot)) = v.board.drag.as_ref().filter(|d| d.at.is_some()).and_then(|d| d.to)
        && to == k
    {
        let open: Vec<&Card> = v.board.columns[k].cards.iter().filter(|c| !c.row.task.checked).collect();
        let y = open.get(slot).map_or_else(|| open.last().map_or(2.0, |c| c.top + c.high + sized().card_gap() / 2.0), |c| (c.top - sized().card_gap() / 2.0).max(1.0));
        body = body.child(
            canvas(|g, b| {
                let p = theme::palette();
                let r = style::snap_centred(g, b.center(), f32::from(b.size.width), 2.0);
                style::fill_rect(g, r, style::c(p.control_highlight));
            })
            .absolute()
            .left(px(0.0))
            .right(px(0.0))
            .top(px(y - 1.0))
            .h(px(2.0)),
        );
    }
    let c = &mut v.board.columns[k];
    let scroll = c.scroll.clone();
    let bar = &*c.bar.get_or_insert_with(|| cx.new_view(|_| Bar::new(&scroll)));
    // (The gap beside it scrolls the column too, and has its bar. What only
    // goes up and down takes a sweep to the side as well, so it goes both
    // ways, with nothing to the side: such a sweep is the board's.)
    let whole = || div().absolute().left(px(0.0)).top(px(0.0)).bottom(px(0.0));
    let cards = div()
        .relative()
        .w_full()
        .flex_1()
        .min_h_0()
        .child(canvas(olo_kit::review::scroll_area).paint_key(0).absolute().inset_0())
        .child(whole().id(format!("cards-{}", scroll.id())).w(px(wide + GAP)).track_scroll(&scroll).overflow_scroll().child(body))
        .child(more::fades(&scroll, End::Top, rest - sized().card_gap()))
        .child(more::fades(&scroll, End::Foot, rest - sized().card_gap()))
        .child(whole().w(px(wide + GAP)).child(bar));
    div().w(px(wide)).h_full().flex_shrink_0().flex().flex_col().child(head).child(cards).into_element()
}

/// The pointer, from a dragged card's top left.
fn ghost_from() -> Point<Pixels> {
    point(px(20.0), px(14.0))
}

/// Where a card is in the window once nothing moves: None when that can't
/// be seen.
pub fn place_of(v: &Main, id: &Id) -> Option<Point<Pixels>> {
    let (k, i) = find(v, id)?;
    let (area, c) = (v.board.area.get(), &v.board.columns[k]);
    let x = area.left() + v.board.scroll.offset().x + px(m::WINDOW_INSET + (column_width(v.board.wide, sized()) + GAP) * k as f32);
    let y = area.top() + px(head(v) + c.cards[i].top) + c.scroll.offset().y;
    (area.top() < y && y < area.bottom() && area.left() <= x && x < area.right()).then_some(point(x, y))
}

/// The dragged card under the pointer, or on its way from there to its
/// place.
fn ghost(v: &Main, wide: f32) -> Option<Element> {
    let area = v.board.area.get();
    let (c, at, strong) = match (&v.board.drag, &v.dropped) {
        (Some(d), _) => {
            let (k, i) = find(v, v.on.as_ref()?)?;
            (v.board.columns.get(k)?.cards.get(i)?.clone(), d.at? - ghost_from(), 1.0)
        }
        (None, Some(d)) => {
            let c = d.card.clone()?;
            if d.lands {
                let to = place_of(v, &v.book.now(&d.ids[0]))?;
                (c, d.from + (to - d.from) * d.far(), 1.0)
            } else {
                (c, d.from, 1.0 - d.far())
            }
        }
        _ => return None,
    };
    let high = c.high;
    Some(
        olo_kit::view_canvas::<Main>(move |v, g, b| {
            let p = theme::palette();
            let b = style::snap(g, b);
            g.with_element_opacity(Some(strong), |g| paint_card(v, g, b, &c, None, false, &p));
        })
        .absolute()
        .left(at.x - area.left())
        .top(at.y - area.top())
        .w(px(wide))
        .h(px(high))
        .into_element(),
    )
}
