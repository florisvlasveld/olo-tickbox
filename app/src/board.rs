//! A place as a board: a column for each section, a card for each task.
//! Cards drag between the columns and within them.

use std::{cell::Cell, rc::Rc};

use olo_kit::{
    Bounds, Cx, Element, InteractiveElement as _, IntoElement as _, MouseButton, MouseDownEvent, MouseMoveEvent, Painter, ParentElement as _, Pixels, Point, ScrollHandle, Styled as _, agent, canvas,
    div, metrics as m, point, px, size, style, theme,
    widgets::{Button, SCROLL_BAR, ScrollView, StringView},
};
use tickbox_core::{
    Id,
    edit::To,
    places::{By, Heading, Place, Row, Sort},
};

use crate::{
    card, list,
    marks::{self, CHECK, Fact, Mark},
    say,
    view::{does, tool},
    win::{Main, Spot},
    words::w,
};

const COLUMN: f32 = 236.0;
const GAP: f32 = 12.0;
const HEAD: f32 = 36.0;
const CARD_GAP: f32 = 8.0;
const LINE: f32 = 18.0;
const PAD: f32 = 12.0;
const TEXT: f32 = PAD + CHECK + 10.0;
const NEW: f32 = 28.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    pub row: Row,
    facts: Vec<Vec<Fact>>,
    title: Vec<String>,
    project: Option<(String, String)>,
    who: Option<String>,
    waiting: bool,
    top: f32,
    high: f32,
}

pub struct Column {
    pub heading: Heading,
    name: String,
    pub cards: Vec<Card>,
    scroll: ScrollHandle,
    open: usize,
}

#[derive(Default)]
pub struct State {
    pub columns: Vec<Column>,
    scroll: ScrollHandle,
    pub drag: Option<Drag>,
    /// The card, and whether the pointer is on its circle.
    hover: Option<(usize, usize, bool)>,
    /// Where the columns are in the window, as last drawn.
    area: Rc<Cell<Bounds<Pixels>>>,
    wide: f32,
}

pub struct Drag {
    ids: Vec<Id>,
    from: Point<Pixels>,
    at: Option<Point<Pixels>>,
    /// The column, and before which of its cards.
    to: Option<(usize, usize)>,
    said: bool,
}

fn column_width(room: f32) -> f32 {
    // (One column in a narrow window leaves a part of the next in sight.)
    COLUMN.min((room - 2.0 * m::WINDOW_INSET - 28.0).max(180.0))
}

pub fn lay(v: &mut Main) {
    let world = v.world.clone();
    let wide = if v.board.wide > 0.0 { column_width(v.board.wide) } else { COLUMN };
    let (refused, stuck, bells) = (v.refused(), v.stuck(), marks::with_reminders(&world));
    let elsewhere = !matches!(v.place, Place::Inbox | Place::Project(_));
    let mut out = Vec::new();
    let font = marks::plain();
    for g in &v.groups {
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
            let facts = marks::facts(&world, t, &v.now, r.kids, refused.contains(&t.id), day, world.notes_of(&t.id).len(), bells.contains(&t.id));
            let who = marks::whose(&world, t);
            let room = wide - TEXT - PAD - if who.is_some() { marks::PERSON + 6.0 } else { 0.0 };
            let title = marks::wrapped(&crate::markdown::plain(t.name()), style::PLAIN_SIZE, &font, room, 3);
            let project = elsewhere.then(|| marks::project_of(&world, &t.project)).flatten();
            let facts = marks::flow(&facts, wide - TEXT - PAD, 2);
            let lines = title.len() + facts.len() + project.is_some() as usize;
            let high = 20.0 + LINE * lines as f32;
            cards.push(Card { row: r.clone(), facts, title, project, who, waiting: stuck.contains(&t.id), top: y, high });
            y += high + CARD_GAP;
        }
        let kept = v.board.columns.iter().find(|c| c.heading == g.heading).map(|c| c.scroll.clone());
        let name = if g.heading == Heading::Plain { w("No Section").to_string() } else { list::heading_words(v, &g.heading) };
        out.push(Column { heading: g.heading.clone(), name, open: cards.iter().filter(|c| !c.row.task.checked).count(), cards, scroll: kept.unwrap_or_default() });
    }
    v.board.columns = out;
}

fn find(v: &Main, id: &Id) -> Option<(usize, usize)> {
    v.board.columns.iter().enumerate().find_map(|(k, c)| c.cards.iter().position(|x| x.row.task.id == *id).map(|i| (k, i)))
}

pub fn reveal(v: &Main, id: &Id) {
    let Some((k, i)) = find(v, id) else { return };
    let c = &v.board.columns[k];
    c.scroll.reveal_span(px(c.cards[i].top), px(c.cards[i].top + c.cards[i].high));
}

/// The focus goes to another card: along its column, or to the one beside.
pub fn step(v: &mut Main, across: isize, down: isize, cx: &mut Cx<Main>) -> bool {
    let at = v.on.as_ref().and_then(|id| find(v, id));
    let cols = &v.board.columns;
    let to = match at {
        None => cols.iter().position(|c| !c.cards.is_empty()).map(|k| (k, 0)),
        Some((k, i)) if across == 0 => Some((k, (i as isize + down).clamp(0, cols[k].cards.len() as isize - 1) as usize)),
        Some((k, i)) => {
            let mut n = k as isize + across;
            loop {
                match usize::try_from(n).ok().and_then(|n| cols.get(n)) {
                    None => break None,
                    Some(c) if !c.cards.is_empty() => break Some((n as usize, i.min(c.cards.len() - 1))),
                    _ => n += across,
                }
            }
        }
    };
    if let Some((k, i)) = to {
        let id = cols[k].cards[i].row.task.id.clone();
        let wide = column_width(v.board.wide);
        let x = (wide + GAP) * k as f32;
        v.board.scroll.reveal(cx, px(x), px(x + wide));
        v.on = Some(id.clone());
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
    let wide = column_width(v.board.wide);
    let x = f32::from(p.x - area.left() - v.board.scroll.offset().x) - m::WINDOW_INSET;
    let k = (x / (wide + GAP)).floor();
    let k = usize::try_from(k as i32).ok().filter(|k| *k < v.board.columns.len())?;
    let y = f32::from(p.y - area.top()) - HEAD - f32::from(v.board.columns[k].scroll.offset().y);
    let x = x - k as f32 * (wide + GAP);
    (x < wide).then_some((k, y, x))
}

fn card_at(v: &Main, p: Point<Pixels>) -> Option<(usize, usize, f32, f32)> {
    let (k, y, x) = at(v, p)?;
    // (Not one scrolled under the column's name.)
    if f32::from(p.y - v.board.area.get().top()) < HEAD {
        return None;
    }
    let i = v.board.columns[k].cards.iter().position(|c| (c.top..c.top + c.high).contains(&y))?;
    Some((k, i, x, y - v.board.columns[k].cards[i].top))
}

/// Whether a point of a card is on the circle that completes it.
fn on_circle(t: &tickbox_core::model::Task, x: f32, y: f32) -> bool {
    !t.uncompletable() && x < PAD + CHECK + 5.0 && y < 19.0 + CHECK / 2.0 + 5.0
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
    let t = v.board.columns[k].cards[i].row.task.clone();
    let id = t.id.clone();
    if on_circle(&t, x, y) {
        v.on = Some(id.clone());
        v.check(&id, cx);
        return;
    }
    if e.modifiers.platform || e.modifiers.shift {
        v.choose(&id, e.modifiers.shift, cx);
        return;
    }
    let ids = if v.chosen.contains(&id) { v.chosen.clone() } else { vec![id.clone()] };
    v.on = Some(id);
    v.board.drag = Some(Drag { ids, from: e.position, at: None, to: None, said: false });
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
    if d.ids.iter().any(|i| v.shown().tasks.get(i).is_none_or(|t| !v.may_change(&t.project))) {
        v.board.drag = None;
        return;
    }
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
        if let Some(id) = v.on.clone() {
            card::open(v, &id, cx);
        }
        return;
    }
    // (On a place in the sidebar, as from the list.)
    if let Some(p) = d.at.and_then(|at| crate::side::place_at(v, at)) {
        list::drop_on(v, &d.ids, list::Drop::Place(p), cx);
        return;
    }
    let Some((k, slot)) = d.to else { return };
    let c = &v.board.columns[k];
    let after = c.cards.iter().filter(|x| !x.row.task.checked).take(slot).map(|x| x.row.task.id.clone()).filter(|id| !d.ids.contains(id)).last();
    let to = match &c.heading {
        Heading::Section(s) => list::Drop::Slot { to: To::Section(s.clone()), after, line: 0, depth: 0 },
        Heading::Plain => match v.project() {
            Some(p) => list::Drop::Slot { to: To::Project(p), after, line: 0, depth: 0 },
            None => return,
        },
        h if list::gives(h) => list::Drop::Into(h.clone(), 0),
        _ => return,
    };
    list::drop_on(v, &d.ids, to, cx);
}

fn card_key(v: &Main, k: usize) -> u64 {
    let c = &v.board.columns[k];
    let on: Vec<bool> = c.cards.iter().map(|x| selected(v, &x.row.task.id)).collect();
    let cards: Vec<_> = c
        .cards
        .iter()
        .map(|x| (&x.facts, &x.title, &x.project, &x.who, x.waiting, x.row.task.priority, x.row.task.checked || v.lingering.contains_key(&x.row.task.id), x.row.task.uncompletable(), x.top.to_bits()))
        .collect();
    let held = v.board.drag.as_ref().filter(|d| d.at.is_some()).map(|d| &d.ids);
    style::key((cards, on, v.focused, v.board.hover.filter(|h| h.0 == k), held, crate::faces::turn()))
}

fn selected(v: &Main, id: &Id) -> bool {
    v.chosen.contains(id) || v.chosen.is_empty() && v.on.as_ref() == Some(id)
}

fn paint(v: &Main, g: &mut Painter, b: Bounds<Pixels>, k: usize) {
    olo_kit::review::own_grid(g, b);
    let p = theme::palette();
    for (i, c) in v.board.columns[k].cards.iter().enumerate() {
        let r = style::snap(g, Bounds { origin: point(b.left(), b.top() + px(c.top)), size: size(b.size.width, px(c.high)) });
        let hover = v.board.hover.filter(|h| (h.0, h.1) == (k, i)).map(|h| h.2);
        paint_card(v, g, r, c, hover, &p);
    }
}

fn paint_card(v: &Main, g: &mut Painter, r: Bounds<Pixels>, c: &Card, hover: Option<bool>, p: &olo_theme::Palette) {
    let t = &c.row.task;
    let on = selected(v, &t.id);
    let (ground, one) = list::ground(v, on, hover.is_some(), p);
    let edge = if on { style::c(p.control_highlight) } else { marks::line(p) };
    g.paint_quad(olo_kit::fill(r, edge).corner_radii(px(m::CARD_RADIUS)));
    let w1 = px(marks::whole(g, 1.0));
    let inner = Bounds { origin: point(r.left() + w1, r.top() + w1), size: size(r.size.width - w1 * 2.0, r.size.height - w1 * 2.0) };
    g.paint_quad(olo_kit::fill(inner, style::c(ground)).corner_radii(px(m::CARD_RADIUS) - w1));
    let done = t.checked || v.lingering.contains_key(&t.id);
    let held = v.board.drag.as_ref().is_some_and(|d| d.at.is_some() && d.ids.contains(&t.id));
    let quiet = one.unwrap_or_else(|| style::secondary_text(p));
    let ink = if done || held { quiet } else { one.unwrap_or_else(|| style::c(p.document_text)) };
    let first = r.top() + px(19.0);
    let circle = point(r.left() + px(PAD + CHECK / 2.0), first);
    if !t.uncompletable() {
        marks::check(g, circle, CHECK, t.p(), done, ground, p);
        if hover == Some(true) && !done && v.may_change(&t.project) {
            marks::check_over(g, circle, CHECK, t.p(), ground, p);
        }
        g.agent(agent::Node {
            role: "CheckBox",
            name: Some(crate::markdown::plain(t.name()).into()),
            bounds: Bounds { origin: point(circle.x - px(CHECK / 2.0), circle.y - px(CHECK / 2.0)), size: size(px(CHECK), px(CHECK)) },
            enabled: v.may_change(&t.project),
            clickable: true,
            checked: Some(done),
            ..Default::default()
        });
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
        let at = style::label_fit(g, x, cy, style::Align::Left, l.clone(), style::PLAIN_SIZE, marks::plain(), ink, end - x);
        if done {
            style::hline(g, at.left(), at.right(), at.center().y, ink);
        }
        cy += px(LINE);
    }
    for line in &c.facts {
        marks::second_line(g, line, x, right, cy, ground, p, one);
        cy += px(LINE);
    }
    if let Some((name, color)) = &c.project {
        marks::dot(g, point(x + px(3.5), cy), marks::colour(color, ground));
        style::label_fit(g, x + px(11.0), cy, style::Align::Left, name.clone(), style::DETAIL_SIZE, marks::plain(), quiet, right - x - px(11.0));
    }
    if c.waiting {
        marks::mark(g, Mark::Waiting, r.right() - px(16.0), r.top() + px(11.0), quiet);
    }
    g.agent(agent::Node {
        role: "ListItem",
        name: Some(crate::markdown::plain(t.name()).into()),
        value: Some(marks::said(&c.facts.concat()).into()),
        bounds: r,
        enabled: true,
        clickable: true,
        selected: Some(on),
        focused: on && v.focused,
        ..Default::default()
    });
}

pub fn view(v: &mut Main, room: f32, high: f32, cx: &mut Cx<Main>) -> Element {
    if v.board.wide != room {
        v.board.wide = room;
        lay(v);
    }
    let wide = column_width(room);
    let high = high.max(HEAD + 80.0);
    let n = v.board.columns.len();
    let may = v.project().is_some_and(|p| v.may_change(&p));
    let sections = matches!(v.place, Place::Inbox | Place::Project(_));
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
        .child(canvas(move |_, b| area.set(b)).paint_key(style::key((room.to_bits(), high.to_bits()))).absolute().inset_0())
        .on_mouse_down(MouseButton::Left, cx.listener(|v: &mut Main, e: &MouseDownEvent, cx| press(v, e, cx)))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|v: &mut Main, e: &MouseDownEvent, cx| {
                v.focus.focus(cx);
                if let Some((k, i, ..)) = card_at(v, e.position) {
                    let id = v.board.columns[k].cards[i].row.task.id.clone();
                    v.task_menu(&id, e.position, cx);
                } else if let Some((k, ..)) = at(v, e.position)
                    && let Heading::Section(s) = v.board.columns[k].heading.clone()
                {
                    list::section_menu(v, &s, e.position, cx);
                }
            }),
        )
        .on_mouse_move(cx.listener(|v: &mut Main, e: &MouseMoveEvent, cx| {
            let over = card_at(v, e.position).map(|(k, i, x, y)| (k, i, on_circle(&v.board.columns[k].cards[i].row.task, x, y)));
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
        let at = style::label_fit(g, b.left(), b.top() + px(20.0), style::Align::Left, name.clone(), style::PLAIN_SIZE, marks::bold(), ink, b.size.width - px(28.0));
        style::label(g, at.right() + px(8.0), b.top() + px(20.0), style::Align::Left, n.to_string(), style::PLAIN_SIZE, marks::plain(), style::secondary_text(&p));
        g.agent(agent::Node { role: "Heading", name: Some(name.clone().into()), value: Some(n.to_string().into()), bounds: at, enabled: true, ..Default::default() });
    })
    .paint_key(key)
    .flex_1()
    .min_w_0()
    .h_full();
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
    let foot = c.cards.last().map_or(0.0, |x| x.top + x.high + CARD_GAP);
    let adding = matches!(&v.adding, Some(a) if a.at == Spot::End(heading.clone()));
    let may = !v.read_only() && list::takes_tasks(&v.place) && v.project().is_none_or(|p| v.may_change(&p)) && !matches!(heading, Heading::Overdue | Heading::Unread(..));
    let last = if adding {
        20.0 + LINE + 2.0
    } else if may {
        NEW
    } else {
        0.0
    };
    let mut body =
        div().relative().w_full().h(px(foot + last + m::SPACING)).child(olo_kit::view_canvas::<Main>(move |v, g, b| paint(v, g, b, k)).key_by::<Main>(move |v| card_key(v, k)).absolute().inset_0());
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
        let hint = v.entry.read(cx).text().is_empty().then(|| div().absolute().inset_0().flex().flex_row().items_center().child(StringView::new(w("New Task")).dim(true)));
        body = body.child(
            div()
                .absolute()
                .left(px(0.0))
                .right(px(0.0))
                .top(px(foot))
                .h(px(20.0 + LINE))
                .child(face)
                .child(
                    div()
                        .absolute()
                        .left(px(TEXT))
                        .right(px(6.0))
                        .top(px((20.0 + LINE - m::CONTROL_HEIGHT) / 2.0))
                        .h(px(m::CONTROL_HEIGHT))
                        .children(hint)
                        .child(div().absolute().inset_0().child(&v.entry)),
                )
                .on_mouse_down(MouseButton::Left, |_: &MouseDownEvent, cx| cx.stop_propagation()),
        );
    } else if may {
        let word = format!("end:{}", crate::win::heading_word(&heading));
        let line = olo_kit::widgets::control(format!("new-in-{k}"), wide, NEW, |g, b, s| {
            let p = theme::palette();
            let ink = if s.hovered || s.focused { style::c(p.panel_text) } else { style::secondary_text(&p) };
            marks::mark(g, Mark::Plus, b.left() + px(PAD + 4.0), b.center().y, ink);
            style::label(g, b.left() + px(TEXT), b.center().y, style::Align::Left, w("New Task"), style::PLAIN_SIZE, marks::plain(), ink);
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
        let y = open.get(slot).map_or_else(|| open.last().map_or(2.0, |c| c.top + c.high + CARD_GAP / 2.0), |c| (c.top - CARD_GAP / 2.0).max(1.0));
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
    let scroll = v.board.columns[k].scroll.clone();
    div()
        .w(px(wide))
        .h_full()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .child(head)
        .child(div().w_full().flex_1().min_h_0().child(ScrollView::new(&scroll).border(false).auto_hide(true).child(body)))
        .into_element()
}

/// The dragged card under the pointer.
fn ghost(v: &Main, wide: f32) -> Option<Element> {
    let d = v.board.drag.as_ref()?;
    let at = d.at?;
    let (k, i) = find(v, v.on.as_ref()?)?;
    let c = v.board.columns.get(k)?.cards.get(i)?.clone();
    let area = v.board.area.get();
    let high = c.high;
    Some(
        olo_kit::view_canvas::<Main>(move |v, g, b| {
            let p = theme::palette();
            let b = style::snap(g, b);
            paint_card(v, g, b, &c, None, &p);
        })
        .absolute()
        .left(at.x - area.left() - px(20.0))
        .top(at.y - area.top() - px(14.0))
        .w(px(wide))
        .h(px(high))
        .into_element(),
    )
}
