//! The sidebar: the places, the favourites and the projects under one
//! another. The kit's own has no levels, no folding, ten colours and no
//! rows to drop a task on, so it is drawn here with the kit's grounds and
//! measures.

use std::{rc::Rc, sync::Arc};

use olo_kit::{
    Bounds, Cx, Element, FocusHandle, InteractiveElement as _, IntoElement as _, KeyDownEvent, Menu, MouseButton, MouseDownEvent, MouseMoveEvent, Painter, ParentElement as _, Pixels, Point,
    ScrollHandle, Styled as _, View as _, agent, canvas, div, metrics as m, point, px, size, style, theme,
    widgets::{Button, ScrollView, button_width_of, sidebar},
};
use tickbox_core::{
    Id, World,
    edit::{self, FilterForm},
    model::Project,
    places::Place,
    when::plus,
};

use crate::{
    acts,
    forms::In,
    marks::{self, Mark},
    say,
    sizes::sized,
    view::{does, tool},
    win::{After, HEADER, Main, place_name},
    words::{count, w},
};

/// The colour of the funnel that stands for all filters.
pub const FILTERS: &str = "blue";
const OVER: f32 = 6.0;
const PAD: f32 = 6.0;
/// A sign after a name, with the gap before it.
const AFTER: f32 = 17.0;
const ICON_X: f32 = 14.0;
const NAME_X: f32 = ICON_X + 16.0 + 6.0;
const LEVEL: f32 = 14.0;

#[derive(Debug, Clone, PartialEq)]
pub enum Row {
    Place(Place, &'static str),
    Heading(&'static str, bool),
    Project {
        id: Id,
        depth: usize,
        folds: bool,
        folded: bool,
        favorite: bool,
    },
    Label(String, String),
    /// Its ID, name and colour.
    Filter(Id, String, String),
    /// A team, over its projects.
    Team(Id, String, bool),
    Folder(Id, String, bool),
}

#[derive(Default)]
pub struct State {
    pub rows: Vec<Row>,
    tops: Vec<f32>,
    pub scroll: ScrollHandle,
    pub focus: Option<FocusHandle>,
    hover: Option<usize>,
    pub drag: Option<Drag>,
    pub focused: bool,
    pub shown: bool,
}

pub struct Drag {
    id: Id,
    depth: usize,
    from: Point<Pixels>,
    at: Option<Point<Pixels>>,
    to: Option<To>,
}

/// Where a dragged project would go.
#[derive(Clone, Hash)]
struct To {
    /// Under which other one, or in which of its team's folders.
    under: Option<Id>,
    folder: Option<Id>,
    /// At which place there.
    at: usize,
    /// Before which row the line stands, and how deep.
    line: usize,
    depth: usize,
}

fn folds(w: &World, id: &Id) -> bool {
    w.projects.values().any(|p| p.parent.as_ref() == Some(id) && !p.archived)
}

pub fn lay(v: &mut Main) {
    let world = &v.book.shown;
    let mut rows = vec![
        Row::Place(Place::Inbox, "folder"),
        Row::Place(Place::Today, "calendar"),
        Row::Place(Place::Upcoming, "datetime"),
        Row::Place(Place::Labels, "funnel"),
        Row::Place(Place::Completed, "todo-done"),
    ];
    if world.shares() || world.unread() > 0 || v.place == Place::Notices {
        rows.push(Row::Place(Place::Notices, "notifications"));
    }
    if v.book.unsent() + v.book.undecided().count() > 0 && (v.sync.stuck() || v.book.undecided().next().is_some()) || v.place == Place::Unsent {
        rows.push(Row::Place(Place::Unsent, "network"));
    }
    if !v.book.lost.is_empty() {
        rows.push(Row::Place(Place::Lost, "info"));
    }
    let folded = |h: &str| v.settings.folded.iter().any(|f| f == h);
    let tree = world.project_tree();
    let teams = world.workspaces_in_order();
    let filters = std::iter::once(None).chain(teams.iter().map(|t| Some(&*t.id))).flat_map(|t| world.filters_in_order(t));
    let liked: Vec<Row> = tree
        .iter()
        .filter(|(p, _)| p.favorite)
        .map(|(p, _)| Row::Project { id: p.id.clone(), depth: 0, folds: false, folded: false, favorite: true })
        .chain(teams.iter().flat_map(|t| team_projects(world, &t.id)).filter(|p| p.favorite).map(|p| Row::Project { id: p.id.clone(), depth: 0, folds: false, folded: false, favorite: true }))
        .chain(filters.filter(|f| f.favorite).map(|f| Row::Filter(f.id.clone(), f.name.clone(), f.color.clone())))
        .chain(world.labels_in_order().into_iter().filter(|l| l.favorite).map(|l| Row::Label(l.name.clone(), l.color.clone())))
        .collect();
    if !liked.is_empty() {
        rows.push(Row::Heading("favorites", folded("favorites")));
        if !folded("favorites") {
            rows.extend(liked);
        }
    }
    if v.account.is_some() {
        rows.push(Row::Heading("projects", folded("projects")));
        if !folded("projects") {
            let mut hidden: Option<usize> = None;
            for (p, depth) in &tree {
                if hidden.is_some_and(|h| *depth > h) {
                    continue;
                }
                hidden = None;
                let has = folds(world, &p.id);
                let folded = has && v.folds.get(&p.id).copied().unwrap_or(p.collapsed);
                if folded {
                    hidden = Some(*depth);
                }
                rows.push(Row::Project { id: p.id.clone(), depth: *depth, folds: has, folded, favorite: false });
            }
        }
        for t in &teams {
            let closed = v.folds.get(&t.id).copied().unwrap_or(t.collapsed);
            rows.push(Row::Team(t.id.clone(), t.name.clone(), closed));
            if closed {
                continue;
            }
            let row = |p: &Arc<Project>, depth: usize| Row::Project { id: p.id.clone(), depth, folds: false, folded: false, favorite: false };
            rows.extend(world.projects_in(&t.id, None).iter().map(|p| row(p, 0)));
            for f in world.folders_in(&t.id) {
                let closed = folded(&f.id);
                rows.push(Row::Folder(f.id.clone(), f.name.clone(), closed));
                if !closed {
                    rows.extend(world.projects_in(&t.id, Some(&f.id)).iter().map(|p| row(p, 1)));
                }
            }
        }
    }
    let mut tops = Vec::with_capacity(rows.len() + 1);
    let whole = |p: f32| (p * v.scale).round() / v.scale;
    // (Level with the first heading beside it, in every size.)
    let mut y = whole(crate::board::FIRST - sized().side_row() / 2.0).max(0.0);
    for r in &rows {
        tops.push(y);
        y += whole(if matches!(r, Row::Heading(..) | Row::Team(..)) { sized().side_heading() + OVER } else { sized().side_row() });
    }
    tops.push(y);
    (v.side.rows, v.side.tops) = (rows, tops);
}

/// Lays the rows out in other sizes than they were in: the first one in
/// view stays the first.
pub fn refit(v: &mut Main, cx: &mut Cx<Main>) {
    let was = std::mem::take(&mut v.side.tops);
    lay(v);
    let s = v.side.scroll.clone();
    let y = crate::sizes::stays(&was, &v.side.tops, f32::from(s.offset().y), f32::from(s.bounds().size.height), None);
    s.set_offset_once_laid_out(cx, point(px(0.0), px(y)));
}

/// A team's projects, those in its folders last.
fn team_projects(w: &World, team: &Id) -> Vec<Arc<Project>> {
    let mut all = w.projects_in(team, None);
    all.extend(w.folders_in(team).iter().flat_map(|f| w.projects_in(team, Some(&f.id))));
    all
}

fn place(r: &Row, world: &World) -> Option<Place> {
    match r {
        Row::Place(p, _) => Some(p.clone()),
        Row::Project { id, .. } => Some(if world.inbox() == Some(id) { Place::Inbox } else { Place::Project(id.clone()) }),
        Row::Label(n, _) => Some(Place::Label(n.clone())),
        Row::Filter(id, ..) => Some(Place::Filter(id.clone())),
        Row::Heading(..) | Row::Team(..) | Row::Folder(..) => None,
    }
}

/// The row that stands for the place that is shown: the one under
/// Projects for a favourite too.
fn chosen(v: &Main) -> Option<usize> {
    let of = |r: &Row| place(r, &v.book.shown).as_ref() == Some(&v.place);
    v.side.rows.iter().rposition(of)
}

fn row_at(v: &Main, at: Point<Pixels>) -> Option<(usize, f32, f32)> {
    let b = v.side.scroll.bounds();
    if !v.side.shown || !b.contains(&at) {
        return None;
    }
    let y = f32::from(at.y - b.top() - v.side.scroll.offset().y);
    let i = v.side.tops.get(1..).unwrap_or_default().partition_point(|end| *end <= y);
    (y >= PAD && i < v.side.rows.len()).then(|| (i, f32::from(at.x - b.left()), y - v.side.tops[i]))
}

/// The place under a dragged task.
pub fn place_at(v: &Main, at: Point<Pixels>) -> Option<Place> {
    place(v.side.rows.get(row_at(v, at)?.0)?, &v.book.shown)
}

fn figure(v: &Main, r: &Row) -> usize {
    let c = &v.counts;
    // (What wasn't read or sent yet is news, not a number of tasks.)
    let news = matches!(r, Row::Place(Place::Unsent | Place::Lost | Place::Notices, _));
    match r {
        _ if !news && !v.settings.sidebar_counts => 0,
        Row::Place(Place::Inbox, _) => c.inbox,
        Row::Place(Place::Today, _) => c.today,
        Row::Place(Place::Unsent, _) => v.book.unsent().max(v.book.undecided().count()),
        Row::Place(Place::Lost, _) => v.book.lost.len(),
        Row::Place(Place::Notices, _) => v.book.shown.unread(),
        Row::Filter(id, ..) => c.filters.get(id).copied().unwrap_or(0),
        Row::Project { id, .. } => c.projects.get(id).copied().unwrap_or(0),
        Row::Label(n, _) => c.labels.get(n).copied().unwrap_or(0),
        _ => 0,
    }
}

fn paint(v: &Main, g: &mut Painter, b: Bounds<Pixels>) {
    let p = theme::palette();
    let on = chosen(v);
    let target = v.drag.as_ref().filter(|d| d.at.is_some()).and_then(|d| match &d.to {
        Some(crate::list::Drop::Place(p)) => Some(p.clone()),
        _ => None,
    });
    for (i, row) in v.side.rows.iter().enumerate() {
        let r = style::snap(g, Bounds { origin: point(b.left(), b.top() + px(v.side.tops[i])), size: size(b.size.width, px(v.side.tops[i + 1] - v.side.tops[i])) });
        let hover = v.side.hover == Some(i);
        let selected = on == Some(i);
        let quiet = style::secondary_text(&p);
        let heading = match row {
            Row::Heading("projects", folded) => Some((w("Projects"), *folded, !v.read_only())),
            Row::Heading(_, folded) => Some((w("Favourites"), *folded, false)),
            Row::Team(id, name, folded) => Some((name.clone().into(), *folded, team_adds(v, id))),
            _ => None,
        };
        if let Some((name, folded, adds)) = heading {
            let cy = r.bottom() - px(sized().side_heading() / 2.0);
            let room = r.size.width - px(2.0 * ICON_X + 30.0);
            let at = style::label_fit(g, r.left() + px(ICON_X), cy, style::Align::Left, name.to_uppercase(), sized().small(), marks::bold(), quiet, room);
            if hover || folded {
                marks::mark(g, if folded { Mark::Fold } else { Mark::Unfold }, at.right() + px(5.0), cy, quiet);
            }
            if adds && hover {
                marks::mark(g, Mark::Plus, r.right() - px(ICON_X + 10.0), cy, quiet);
            }
            g.agent(agent::Node { role: "Heading", name: Some(name), value: folded.then(|| w("folded")), bounds: r, enabled: true, clickable: true, ..Default::default() });
            continue;
        }
        if let Some(c) = sidebar::row_ground(&p, selected, v.side.focused, hover) {
            style::fill_rect(g, r, c);
        }
        let to = place(row, &v.book.shown);
        if target.is_some() && target == to {
            style::frame_rect(g, r, style::c(p.control_highlight));
        }
        let ink = sidebar::row_text(&p, selected, v.side.focused);
        let quiet = if selected { ink } else { quiet };
        let ground = sidebar::row_behind(&p, selected, v.side.focused);
        let cy = r.center().y;
        // (What a name has after it: that others are in the project, and
        // that a team's plan has run out for it.)
        let mut after: Vec<(Mark, olo_kit::SharedString)> = Vec::new();
        let x = if let Row::Project { depth, .. } = row { LEVEL * (*depth).min(5) as f32 } else { 0.0 };
        let icon = style::snap_centred(g, point(r.left() + px(ICON_X + x + 8.0), marks::level(g, cy, sized().plain())), 16.0, 16.0);
        let name: olo_kit::SharedString = match row {
            // (A filter's sign: the loupe is Search's.)
            Row::Place(pl @ Place::Labels, _) => {
                crate::signs::funnel(g, icon, style::c(marks::colour(FILTERS, ground)));
                place_name(v, pl)
            }
            Row::Place(pl, i) => {
                olo_kit::icons::paint(g, icon, i);
                place_name(v, pl)
            }
            Row::Project { id, folds, folded, .. } => {
                let Some(pr) = v.book.shown.projects.get(id) else { continue };
                if *folds && (hover || *folded) {
                    marks::mark(g, if *folded { Mark::Fold } else { Mark::Unfold }, r.left() + px(ICON_X + x - 11.0), cy, quiet);
                }
                marks::project(g, icon, pr.icon.as_deref(), &pr.color, ground, &p);
                // (A team's projects are all for more than one.)
                if pr.shared && pr.workspace.is_none() {
                    after.push((Mark::People, w("Shared")));
                }
                if pr.frozen {
                    after.push((Mark::Lock, w("Frozen")));
                }
                pr.name.clone().into()
            }
            Row::Label(n, c) => {
                marks::tag(g, icon.left() + px(1.0), cy, 14.0, marks::colour(c, ground), ground);
                n.clone().into()
            }
            Row::Filter(_, n, c) => {
                crate::signs::funnel(g, icon, style::c(marks::colour(c, ground)));
                n.clone().into()
            }
            Row::Folder(_, n, folded) => {
                if hover || *folded {
                    marks::mark(g, if *folded { Mark::Fold } else { Mark::Unfold }, r.left() + px(ICON_X - 11.0), cy, quiet);
                }
                crate::signs::paint(g, icon, "folder", quiet, ground);
                n.clone().into()
            }
            Row::Heading(..) | Row::Team(..) => continue,
        };
        let n = figure(v, row);
        let mut end = r.right() - px(ICON_X);
        if n > 0 {
            // (What wasn't read yet is counted in the look's own colour
            // for that.)
            let news = matches!(row, Row::Place(Place::Notices, _)) && !selected;
            let (ink, font) = if news { (style::c(p.unread), marks::bold()) } else { (quiet, marks::plain()) };
            end = style::label(g, end, cy, style::Align::Right, n.to_string(), sized().plain(), font, ink).left() - px(m::TIGHT + 2.0);
        }
        let from = r.left() + px(NAME_X + x);
        end -= px(AFTER * after.len() as f32);
        let at = style::label_fit(g, from, cy, style::Align::Left, name.clone(), sized().plain(), marks::plain(), ink, end - from);
        olo_kit::cut::note(g, name.clone(), at);
        let mut x = at.right() + px(AFTER - 11.0);
        for (mark, said) in after {
            marks::mark(g, mark, x, cy, quiet);
            let bounds = Bounds { origin: point(x, cy - px(6.0)), size: size(px(11.0), px(12.0)) };
            g.agent(agent::Node { role: "Image", name: Some(said), bounds, enabled: true, ..Default::default() });
            x += px(AFTER);
        }
        // (A project says it with its arrow.)
        let shut = matches!(row, Row::Folder(_, _, true));
        let said = match (n, shut) {
            (0, false) => None,
            (0, true) => Some(w("folded")),
            (n, true) => Some(say!("{}, folded", n).into()),
            (n, false) => Some(n.to_string().into()),
        };
        let arrow = if let Row::Project { folds: true, folded, depth, .. } = row { Some((say!("Projects under {}", name), *folded, *depth)) } else { None };
        g.agent(agent::Node {
            role: "ListItem",
            name: Some(name),
            value: said,
            bounds: r,
            enabled: true,
            clickable: true,
            selected: Some(selected),
            focused: selected && v.side.focused,
            ..Default::default()
        });
        if let Some((name, folded, depth)) = arrow {
            marks::tell_arrow(g, name, folded, r.left(), ICON_X + LEVEL * depth.min(5) as f32, cy);
        }
    }
    if let Some(To { line, depth, .. }) = v.side.drag.as_ref().and_then(|d| d.to.as_ref()) {
        let y = b.top() + px(v.side.tops.get(*line).copied().unwrap_or(0.0));
        let from = b.left() + px(ICON_X + LEVEL * *depth as f32);
        let r = style::snap_centred(g, point((from + b.right() - px(ICON_X)) / 2.0, y), f32::from(b.right() - px(ICON_X) - from), 2.0);
        style::fill_rect(g, r, style::c(p.control_highlight));
    }
}

fn key(v: &Main) -> u64 {
    let names: Vec<_> = v.side.rows.iter().map(|r| (place(r, &v.book.shown).map(|p| place_name(v, &p)), figure(v, r), format!("{r:?}"))).collect();
    let colours: Vec<_> =
        v.side.rows.iter().filter_map(|r| if let Row::Project { id, .. } = r { v.book.shown.projects.get(id).map(|p| (&p.color, &p.icon, p.frozen, p.shared)) } else { None }).collect();
    let target = v.drag.as_ref().and_then(|d| d.to.as_ref()).map(|d| format!("{d:?}"));
    let own = v.side.drag.as_ref().and_then(|d| d.to.clone());
    style::key((names, colours, chosen(v), v.side.hover, v.side.focused, target, own))
}

pub fn view(v: &mut Main, cx: &mut Cx<Main>) -> Element {
    v.side.shown = true;
    let focus = v.side.focus.get_or_insert_with(FocusHandle::new).clone();
    v.side.focused = focus.is_focused(cx) && cx.is_window_active();
    let p = theme::palette();
    let high = v.side.tops.last().copied().unwrap_or(0.0) + PAD;
    let rows = olo_kit::view_canvas::<Main>(paint).key_by::<Main>(key).absolute().inset_0();
    let inner = div()
        .relative()
        .w_full()
        .h(px(high))
        .min_h_full()
        .child(rows)
        .on_mouse_down(MouseButton::Left, cx.listener(|v: &mut Main, e: &MouseDownEvent, cx| press(v, e, cx)))
        .on_mouse_down(MouseButton::Right, cx.listener(|v: &mut Main, e: &MouseDownEvent, cx| menu(v, e, cx)))
        .on_mouse_move(cx.listener(|v: &mut Main, e: &MouseMoveEvent, cx| {
            let over = row_at(v, e.position).map(|r| r.0);
            if v.side.hover != over && e.pressed_button.is_none() {
                v.side.hover = over;
                cx.invalidate();
            }
        }))
        .on_hover(cx.listener(|v: &mut Main, on: &bool, cx| {
            if !on && v.side.hover.take().is_some() {
                cx.invalidate();
            }
        }));
    let edge = canvas(|g, b| {
        let p = theme::palette();
        style::vline_left_of(g, b.right(), b.top(), b.bottom(), sidebar::edge(&p));
    })
    .paint_key(3)
    .absolute()
    .inset_0();
    div()
        .size_full()
        .relative()
        .bg(sidebar::ground(&p))
        .track_focus(&focus)
        .tab_stop()
        .on_key_down(cx.listener(|v: &mut Main, e: &KeyDownEvent, cx| keys(v, e, cx)))
        .flex()
        .flex_col()
        .child(top(v, cx))
        .child(div().flex_1().min_h_0().w_full().child(ScrollView::new(&v.side.scroll).border(false).auto_hide(true).background(sidebar::row_behind(&p, false, false)).child(inner)))
        .child(edge)
        .into_element()
}

/// Over the places, in line with the list's name: a new task, and what
/// finds one.
fn top(v: &Main, cx: &mut Cx<Main>) -> Element {
    let new = Button::new(w("New Task")).id("side-new").enabled(!v.read_only()).on_click(does(cx, "quick-add"));
    // (Beside the loupe, whatever the language and however narrow.)
    let room = v.pane.width() - 2.0 * ICON_X + 6.0 - 24.0 - m::TIGHT;
    let new = if button_width_of(w("New Task"), false) > room { new.small() } else { new };
    div()
        .w_full()
        .h(px(HEADER))
        .flex_shrink_0()
        .pl(px(ICON_X))
        // (The loupe ends where the figures do.)
        .pr(px(ICON_X - 6.0))
        .flex()
        .flex_row()
        .items_center()
        .child(new)
        .child(div().flex_1())
        .child(tool("side-search", w("Quick Find"), Mark::Loupe, does(cx, "quick-find")))
        .into_element()
}

fn keys(v: &mut Main, e: &KeyDownEvent, cx: &mut Cx<Main>) {
    if e.keystroke.modifiers.modified() {
        return;
    }
    let by: isize = match e.keystroke.key.as_str() {
        "up" => -1,
        "down" => 1,
        "enter" | "right" | "left" => {
            let on = chosen(v).and_then(|i| v.side.rows.get(i).cloned());
            match (e.keystroke.key.as_str(), on) {
                ("enter", _) => {
                    v.pane.show_rest();
                    v.focus.focus(cx);
                }
                (k, Some(Row::Project { id, folds: true, folded, .. })) if folded == (k == "right") => v.fold(&id, k == "left", cx),
                _ => {}
            }
            cx.stop_propagation();
            cx.invalidate();
            return;
        }
        _ => return,
    };
    cx.stop_propagation();
    let mut i = chosen(v).map_or(if by > 0 { -1 } else { v.side.rows.len() as isize }, |i| i as isize);
    loop {
        i += by;
        let Some(r) = usize::try_from(i).ok().and_then(|i| v.side.rows.get(i)) else { return };
        if let Some(p) = place(r, &v.book.shown) {
            let focus = v.side.focus.clone();
            let beside = !v.pane.alone();
            v.go(p, cx);
            if !beside {
                v.pane.show_pane();
            }
            if let Some(f) = focus {
                f.focus(cx);
            }
            let i = i as usize;
            v.side.scroll.reveal_span(px(v.side.tops[i]), px(v.side.tops[i + 1]));
            return;
        }
    }
}

/// Whether this person can make projects and folders in a team.
fn team_adds(v: &Main, id: &Id) -> bool {
    !v.read_only() && v.shown().workspaces.get(id).is_some_and(|t| !t.guest())
}

/// Folds a heading or a team's folder: on this computer alone.
fn fold_here(v: &mut Main, which: &str, folded: bool, cx: &mut Cx<Main>) {
    v.settings.folded.retain(|f| f != which);
    if !folded {
        v.settings.folded.push(which.into());
    }
    v.save();
    v.rework(cx);
}

fn press(v: &mut Main, e: &MouseDownEvent, cx: &mut Cx<Main>) {
    let Some((i, x, _)) = row_at(v, e.position) else { return };
    let wide = f32::from(v.side.scroll.bounds().size.width);
    match v.side.rows[i].clone() {
        Row::Heading(which, folded) => {
            if which == "projects" && x > wide - ICON_X - 18.0 && !v.read_only() {
                _ = v.command("new-project", cx);
                return;
            }
            fold_here(v, which, folded, cx);
        }
        Row::Team(id, _, folded) => {
            if x > wide - ICON_X - 18.0 && team_adds(v, &id) {
                team_menu(v, &id, e.position, cx);
            } else {
                v.fold(&id, !folded, cx);
            }
        }
        Row::Folder(id, _, folded) => fold_here(v, &id, folded, cx),
        r => {
            if let Row::Project { id, depth, folds: true, folded, .. } = &r
                && x < ICON_X + LEVEL * *depth as f32
            {
                v.fold(id, !folded, cx);
                return;
            }
            if let Row::Project { id, depth, favorite: false, .. } = &r
                && !v.read_only()
            {
                v.side.drag = Some(Drag { id: id.clone(), depth: *depth, from: e.position, at: None, to: None });
            }
            if let Some(p) = place(&r, &v.book.shown) {
                v.go(p, cx);
            }
        }
    }
}

/// The pointer moved with a project held.
pub fn moved(v: &mut Main, e: &MouseMoveEvent, cx: &mut Cx<Main>) {
    let Some(d) = &v.side.drag else { return };
    if e.pressed_button != Some(MouseButton::Left) {
        v.side.drag = None;
        cx.invalidate();
        return;
    }
    let far = f32::from(e.position.x - d.from.x).abs().max(f32::from(e.position.y - d.from.y).abs());
    if d.at.is_none() && far < 5.0 {
        return;
    }
    let to = aim(v, e.position);
    if let Some(d) = &mut v.side.drag {
        (d.at, d.to) = (Some(e.position), to);
    }
    cx.invalidate();
}

fn aim(v: &Main, at: Point<Pixels>) -> Option<To> {
    let d = v.side.drag.as_ref()?;
    let (i, _, y) = row_at(v, at)?;
    let world = &v.book.shown;
    // (A project stays with its team, or with the person's own.)
    let team = world.projects.get(&d.id)?.workspace.clone();
    let first = v.side.rows.iter().position(|r| match (r, &team) {
        (Row::Heading("projects", _), None) => true,
        (Row::Team(id, ..), Some(t)) => id == t,
        _ => false,
    })? + 1;
    let end = v.side.rows[first..].iter().position(|r| matches!(r, Row::Team(..))).map_or(v.side.rows.len(), |n| first + n);
    let k = if y > (v.side.tops[i + 1] - v.side.tops[i]) / 2.0 { i + 1 } else { i };
    if !(first..=end).contains(&k) {
        return None;
    }
    if team.is_some() {
        let above = &v.side.rows[first..k];
        let cut = above.iter().rposition(|r| matches!(r, Row::Folder(..)));
        let folder = cut.and_then(|c| if let Row::Folder(id, ..) = &above[c] { Some(id.clone()) } else { None });
        let at = above[cut.map_or(0, |c| c + 1)..].iter().filter(|r| !matches!(r, Row::Project { id, .. } if *id == d.id)).count();
        return Some(To { under: None, depth: folder.is_some() as usize, folder, at, line: k });
    }
    // (Not under itself, nor under what is under it.)
    let mine = |id: &Id| {
        let mut up = Some(id.clone());
        while let Some(u) = up {
            if u == d.id {
                return true;
            }
            up = world.projects.get(&u).and_then(|p| p.parent.clone());
        }
        false
    };
    let row = |r: &Row| match r {
        Row::Project { id, depth, folded, .. } if !mine(id) => Some((id.clone(), *depth, *folded)),
        _ => None,
    };
    let above = &v.side.rows[first..k];
    let last = above.iter().rev().find_map(row);
    let next = v.side.rows[k..end].iter().find_map(row);
    let most = last.as_ref().map_or(0, |r| if r.2 { r.1 } else { r.1 + 1 }).min(3);
    let least = next.map_or(0, |r| r.1).min(most);
    let depth = (d.depth as i32 + (f32::from(at.x - d.from.x) / LEVEL).round() as i32).clamp(least as i32, most as i32) as usize;
    let (mut under, mut n) = (None, 0);
    for r in above.iter().rev().filter_map(row) {
        if r.1 == depth {
            n += 1;
        } else if r.1 < depth {
            under = Some(r.0);
            break;
        }
    }
    Some(To { under, folder: None, at: n, line: k, depth })
}

pub fn release(v: &mut Main, cx: &mut Cx<Main>) {
    let Some(d) = v.side.drag.take() else { return };
    cx.invalidate();
    let (Some(_), Some(to)) = (d.at, d.to) else { return };
    let step = v.shown().projects.get(&d.id).and_then(|p| {
        if p.workspace.is_some() && p.folder != to.folder {
            return Some(edit::folder_of(p, to.folder.as_ref()));
        }
        edit::place_project(v.shown(), p, to.under.as_ref(), to.at)
    });
    if let Some(step) = step {
        v.change(step, After::Step, cx);
    }
}

fn menu(v: &mut Main, e: &MouseDownEvent, cx: &mut Cx<Main>) {
    let Some((i, ..)) = row_at(v, e.position) else { return };
    match v.side.rows[i].clone() {
        Row::Project { id, .. } => project_menu(v, &id, e.position, cx),
        Row::Label(name, _) => label_menu(v, &name, e.position, cx),
        Row::Filter(id, ..) => filter_menu(v, &id, e.position, cx),
        Row::Team(id, ..) => team_menu(v, &id, e.position, cx),
        Row::Folder(id, ..) => {
            let write = v.shown().folders.get(&id).map(|f| f.workspace.clone()).is_some_and(|t| team_adds(v, &t));
            let add = |m: Menu, english: &'static str, command: &str| m.item(w(english), command.to_owned()).english(english).enabled(write);
            let mut m = add(Menu::new(w("Folder")), "New Project…", "project");
            m = add(m, "Rename…", "rename").separator();
            m = add(m, "Delete…", "delete");
            run(v, m, e.position, cx, move |c| format!("folder-{c}:{id}"));
        }
        Row::Heading("projects", _) => {
            let menu = Menu::new("Projects").item(w("New Project…"), "new-project").english("New Project…").enabled(!v.read_only());
            run(v, menu, e.position, cx, |c| c.to_owned());
        }
        _ => {}
    }
}

/// Opens a menu whose commands become this window's, by `f`.
fn run(_: &Main, menu: Menu, at: Point<Pixels>, cx: &mut Cx<Main>, f: impl Fn(&str) -> String + 'static) {
    let view = cx.view_ref();
    olo_kit::menu::context_menu(cx, menu, at, move |cmd, cx| {
        let command = f(cmd);
        view.update(cx, move |v: &mut Main, cx| _ = v.command(&command, cx));
    });
}

/// The projects that a project stands among, itself with them, in order.
fn beside(v: &Main, p: &Project) -> Vec<Arc<Project>> {
    match &p.workspace {
        Some(team) => v.shown().projects_in(team, p.folder.as_deref()),
        None => v.shown().projects_under(p.parent.as_deref()),
    }
}

pub fn project_menu(v: &mut Main, id: &Id, at: Point<Pixels>, cx: &mut Cx<Main>) {
    let Some(p) = v.shown().projects.get(id) else { return };
    let write = !v.read_only();
    let may = v.may_change(id);
    let add = |m: Menu, english: &'static str, command: &str| m.item(w(english), command.to_owned()).english(english);
    let mut m = add(Menu::new(w("Project")), "New Task Here", "add").enabled(may);
    m = add(m, "New Section…", "section").enabled(may).separator();
    m = add(m, "Edit…", "edit").enabled(write);
    m = add(m, "Comments", "comments").enabled(!v.alone);
    m = add(m, if p.favorite { "Remove from Favourites" } else { "Add to Favourites" }, "favorite").enabled(write);
    m = add(m, "New Project Under It…", "under").enabled(write).separator();
    let all = beside(v, p);
    let n = all.iter().position(|q| q.id == p.id);
    m = add(m, "Move Up", "up").enabled(write && n.is_some_and(|n| n > 0));
    m = add(m, "Move Down", "down").enabled(write && n.is_some_and(|n| n + 1 < all.len())).separator();
    m = add(m, "Share…", "share").enabled(!p.inbox);
    m = add(m, "Copy Link", "link");
    m = add(m, "Duplicate", "duplicate").enabled(may).separator();
    let limits = v.shown().limits_of(id);
    let lacks = |m: Menu, has: bool| if has { m } else { m.enabled(false).detail(w("Not in your plan")) };
    m = lacks(add(m, "Save as Template…", "template").enabled(may), v.shown().limits.templates);
    m = add(m, "Import from CSV…", "import").enabled(may);
    m = add(m, "Export as CSV…", "export");
    m = lacks(add(m, "Mail Address…", "mail").enabled(may), limits.mail).separator();
    m = add(m, "Archive", "archive").enabled(write);
    m = add(m, "Delete…", "delete").enabled(write);
    let id = id.clone();
    run(v, m, at, cx, move |c| format!("project-{c}:{id}"));
}

pub fn label_menu(v: &mut Main, name: &str, at: Point<Pixels>, cx: &mut Cx<Main>) {
    let write = !v.read_only();
    let Some(l) = v.shown().label(name).cloned() else {
        // (Somebody else's: it is only on tasks.)
        let add = |m: Menu, english: &'static str, command: &str| m.item(w(english), command.to_owned()).english(english).enabled(write);
        let mut m = add(Menu::new(w("Label")), "Make It Your Own", "own");
        m = add(m, "Rename…", "rename").separator();
        m = add(m, "Remove from Tasks…", "remove");
        let name = name.to_owned();
        run(v, m, at, cx, move |c| format!("shared-{c}:{name}"));
        return;
    };
    let all = v.shown().labels_in_order();
    let n = all.iter().position(|x| x.id == l.id).unwrap_or(0);
    let add = |m: Menu, english: &'static str, command: &str| m.item(w(english), command.to_owned()).english(english);
    let mut m = add(Menu::new(w("Label")), "Edit…", "edit").enabled(write);
    m = add(m, if l.favorite { "Remove from Favourites" } else { "Add to Favourites" }, "favorite").enabled(write).separator();
    m = add(m, "Move Up", "up").enabled(write && n > 0);
    m = add(m, "Move Down", "down").enabled(write && n + 1 < all.len()).separator();
    m = add(m, "Copy Link", "link").separator();
    m = add(m, "Delete…", "delete").enabled(write);
    let id = l.id.clone();
    run(v, m, at, cx, move |c| format!("label-{c}:{id}"));
}

pub fn filter_menu(v: &mut Main, id: &Id, at: Point<Pixels>, cx: &mut Cx<Main>) {
    let Some(f) = v.shown().filters.get(id).cloned() else { return };
    let write = !v.read_only();
    let all = v.shown().filters_in_order(f.workspace.as_deref());
    let n = all.iter().position(|x| x.id == f.id).unwrap_or(0);
    let add = |m: Menu, english: &'static str, command: &str| m.item(w(english), command.to_owned()).english(english);
    let mut m = add(Menu::new(w("Filter")), "Edit…", "edit").enabled(write && !f.frozen);
    m = add(m, if f.favorite { "Remove from Favourites" } else { "Add to Favourites" }, "favorite").enabled(write && !f.frozen).separator();
    m = add(m, "Move Up", "up").enabled(write && n > 0);
    m = add(m, "Move Down", "down").enabled(write && n + 1 < all.len()).separator();
    m = add(m, "Copy Link", "link");
    m = add(m, "Duplicate", "duplicate").enabled(write).separator();
    m = add(m, "Delete…", "delete").enabled(write);
    let id = id.clone();
    run(v, m, at, cx, move |c| format!("filter-{c}:{id}"));
}

fn team_menu(v: &mut Main, id: &Id, at: Point<Pixels>, cx: &mut Cx<Main>) {
    let write = team_adds(v, id);
    let add = |m: Menu, english: &'static str, command: &str| m.item(w(english), command.to_owned()).english(english).enabled(write);
    let mut m = add(Menu::new(w("Team")), "New Project…", "project");
    m = add(m, "New Folder…", "folder");
    m = add(m, "New Filter…", "filter");
    let id = id.clone();
    run(v, m, at, cx, move |c| format!("team-{c}:{id}"));
}

/// The commands of a project, a section, a label, a filter, a folder and
/// a team.
pub fn command(v: &mut Main, name: &str, rest: &str, cx: &mut Cx<Main>) -> bool {
    match name {
        "older" => crate::list::reach(v, cx),
        "stop-older" => {
            v.older.run += 1;
            v.older.busy = false;
            v.rework(cx);
        }
        // Upcoming, a week on or back.
        "week" if v.is_calendar() => crate::cal::turn(v, rest, cx),
        "week" => {
            let today = v.now.date();
            let from = v.from.unwrap_or(today);
            let to = match rest {
                "next" => plus(from, 7),
                "back" => plus(from, -7),
                _ => today,
            };
            // (There is no week before this one: the list stays as it is.)
            if rest == "back" && v.from.is_none() {
                return true;
            }
            v.from = (to > today).then_some(to);
            v.scroll.set_offset(cx, point(px(0.0), px(0.0)));
            v.rework(cx);
        }
        _ => {
            return match name.split_once('-') {
                Some(("project", what)) => project_command(v, what, rest, cx),
                Some(("section", what)) => crate::list::section_command(v, what, rest, cx),
                Some(("label", what)) => label_command(v, what, rest, cx),
                Some(("shared", what)) => shared_command(v, what, rest, cx),
                Some(("filter", what)) => filter_command(v, what, rest, cx),
                Some(("team", what)) => team_command(v, what, rest, cx),
                Some(("folder", what)) => folder_command(v, what, rest, cx),
                Some(("activity", what)) => crate::log::activity_command(v, what, rest, cx),
                Some(("notice", what)) => crate::log::notice_command(v, what, rest, cx),
                _ => crate::card::command(v, name, rest, cx),
            };
        }
    }
    true
}

fn project_command(v: &mut Main, what: &str, id: &str, cx: &mut Cx<Main>) -> bool {
    let id = if id.is_empty() { v.project().unwrap_or_else(|| "".into()) } else { v.book.now(id) };
    let Some(p) = v.shown().projects.get(&id).cloned() else { return false };
    if what == "link" {
        crate::view::copy(acts::address("project", &id));
        return true;
    }
    if what == "share" {
        crate::share::open(v, id, cx);
        return true;
    }
    if what == "export" {
        crate::files::export(v, id, "", cx);
        return true;
    }
    if what == "comments" {
        return crate::card::comments(v, &id, cx);
    }
    if v.read_only() {
        return false;
    }
    let step = match what {
        "add" => {
            v.go(if p.inbox { Place::Inbox } else { Place::Project(id) }, cx);
            v.add_at("end:", cx);
            return true;
        }
        "section" => {
            crate::forms::section(v, &id, None, false, cx);
            return true;
        }
        "edit" | "describe" => {
            crate::forms::project(v, Some(id), In { describe: what == "describe", ..In::default() }, cx);
            return true;
        }
        "under" => {
            crate::forms::project(v, None, In { under: Some(id), ..In::default() }, cx);
            return true;
        }
        "template" => {
            crate::templates::save(v, &id, cx);
            return true;
        }
        "import" => {
            crate::files::import(v, Some(id), "", cx);
            return true;
        }
        "mail" => {
            crate::files::mail(v, id, cx);
            return true;
        }
        "favorite" => edit::set_project(&p, "is_favorite", (!p.favorite).into(), p.favorite.into()),
        "up" | "down" => {
            let all = beside(v, &p);
            let Some(n) = all.iter().position(|q| q.id == p.id) else { return false };
            let to = if what == "up" { n.checked_sub(1) } else { Some(n + 1).filter(|n| *n < all.len()) };
            let Some(step) = to.and_then(|to| edit::place_project(v.shown(), &p, p.parent.as_ref(), to)) else { return false };
            step
        }
        "duplicate" => edit::duplicate_project(v.shown(), &p, &say!("Copy of {}", p.name)).0,
        "archive" => {
            if v.place == Place::Project(id) {
                v.go(Place::Today, cx);
            }
            edit::archive_project(v.shown(), &p, true)
        }
        "unarchive" => edit::archive_project(v.shown(), &p, false),
        "delete" => {
            delete_project(v, &p, cx);
            return true;
        }
        _ => return false,
    };
    v.change(step, After::Step, cx);
    true
}

fn delete_project(v: &mut Main, p: &Project, cx: &mut Cx<Main>) {
    // (Those under it go with it, and their tasks.)
    let world = v.shown();
    let mut all = vec![p.id.clone()];
    let mut i = 0;
    while i < all.len() {
        let under: Vec<Id> = world.projects.values().filter(|q| q.parent.as_ref() == Some(&all[i])).map(|q| q.id.clone()).collect();
        all.extend(under);
        i += 1;
    }
    let tasks = world.tasks.values().filter(|t| all.contains(&t.project)).count();
    let mut what = say!("Delete the project “{}”?", p.name);
    if tasks > 0 {
        what = format!("{what} {}", count(tasks, "Its task goes too.", "Its {n} tasks go too."));
    }
    if all.len() > 1 {
        what = format!("{what} {}", count(all.len() - 1, "So does the project under it.", "So do the {n} projects under it."));
    }
    what = format!("{what} {}", w("This can't be undone."));
    v.ask(&w("Delete"), &what, &w("Delete"), edit::delete_project(&p.id), After::Step, cx);
}

fn label_command(v: &mut Main, what: &str, id: &str, cx: &mut Cx<Main>) -> bool {
    let id = v.book.now(id);
    let Some(l) = v.shown().labels.get(&id).cloned() else { return false };
    if what == "link" {
        crate::view::copy(acts::address("label", &id));
        return true;
    }
    if v.read_only() {
        return false;
    }
    let at = v.shown().labels_in_order().iter().position(|x| x.id == id).unwrap_or(0);
    let step = match what {
        "edit" => {
            crate::forms::label(v, Some(id), cx);
            return true;
        }
        "favorite" => edit::change_label(&l, &l.name, &l.color, !l.favorite),
        "up" if at > 0 => edit::place_label(v.shown(), &l, at - 1),
        "down" => edit::place_label(v.shown(), &l, at + 1),
        "delete" => {
            let n = v.counts.labels.get(&l.name).copied().unwrap_or(0);
            let mut what = say!("Delete the label “{}”?", l.name);
            if n > 0 {
                what = format!("{what} {}", count(n, "It is taken off its task.", "It is taken off its {n} tasks."));
            }
            what = format!("{what} {}", w("This can't be undone."));
            v.ask(&w("Delete"), &what, &w("Delete"), edit::delete_label(&id), After::Step, cx);
            return true;
        }
        _ => return false,
    };
    v.change(step, After::Step, cx);
    true
}

/// A label that isn't one of this account's.
fn shared_command(v: &mut Main, what: &str, name: &str, cx: &mut Cx<Main>) -> bool {
    if v.read_only() || !v.shown().shared_labels().iter().any(|l| l == name) {
        return false;
    }
    match what {
        "own" => v.change(edit::add_label(name, "charcoal", false).0, After::Step, cx),
        "rename" => crate::forms::shared_label(v, name, cx),
        "remove" => {
            let n = v.counts.labels.get(name).copied().unwrap_or(0);
            let what = format!("{} {}", count(n, "Take the label “{}” off its task?", "Take the label “{}” off its {n} tasks?").replace("{}", name), w("This can't be undone."));
            v.ask(&w("Remove"), &what, &w("Remove"), edit::remove_shared_label(name), After::Step, cx);
        }
        _ => return false,
    }
    true
}

fn filter_command(v: &mut Main, what: &str, id: &str, cx: &mut Cx<Main>) -> bool {
    let id = v.book.now(id);
    let Some(f) = v.shown().filters.get(&id).cloned() else { return false };
    if what == "link" {
        crate::view::copy(acts::address("filter", &id));
        return true;
    }
    if v.read_only() {
        return false;
    }
    let form = |name: String, favorite: bool| FilterForm { name, query: f.query.clone(), description: f.description.clone(), color: f.color.clone(), favorite, workspace: f.workspace.clone() };
    let at = v.shown().filters_in_order(f.workspace.as_deref()).iter().position(|x| x.id == id).unwrap_or(0);
    let step = match what {
        "edit" => {
            crate::forms::filter(v, Some(id), None, cx);
            return true;
        }
        "favorite" => edit::change_filter(&f, &form(f.name.clone(), !f.favorite)),
        "up" if at > 0 => edit::place_filter(v.shown(), &f, at - 1),
        "down" => edit::place_filter(v.shown(), &f, at + 1),
        "duplicate" => {
            if let Some(why) = acts::no_room_for_filter(v.shown(), f.workspace.as_ref()) {
                v.say(&why, cx);
                return true;
            }
            edit::add_filter(&form(say!("Copy of {}", f.name), false)).0
        }
        "delete" => {
            let what = format!("{} {}", say!("Delete the filter “{}”? Its tasks stay.", f.name), w("This can't be undone."));
            v.ask(&w("Delete"), &what, &w("Delete"), edit::delete_filter(&f), After::Step, cx);
            return true;
        }
        _ => return false,
    };
    v.change(step, After::Step, cx);
    true
}

fn team_command(v: &mut Main, what: &str, id: &str, cx: &mut Cx<Main>) -> bool {
    let id: Id = id.into();
    if !team_adds(v, &id) {
        return false;
    }
    match what {
        "project" => crate::forms::project(v, None, In { team: Some(id), ..In::default() }, cx),
        "folder" => crate::forms::folder(v, None, id, cx),
        "filter" => crate::forms::filter(v, None, Some(id), cx),
        _ => return false,
    }
    true
}

fn folder_command(v: &mut Main, what: &str, id: &str, cx: &mut Cx<Main>) -> bool {
    let id = v.book.now(id);
    let Some(f) = v.shown().folders.get(&id).cloned() else { return false };
    if !team_adds(v, &f.workspace) {
        return false;
    }
    match what {
        "project" => crate::forms::project(v, None, In { team: Some(f.workspace.clone()), folder: Some(id), ..In::default() }, cx),
        "rename" => crate::forms::folder(v, Some(id), f.workspace.clone(), cx),
        "delete" => {
            let what = format!("{} {}", say!("Delete the folder “{}”? Its projects stay.", f.name), w("This can't be undone."));
            v.ask(&w("Delete"), &what, &w("Delete"), edit::delete_folder(&f), After::Step, cx);
        }
        _ => return false,
    }
    true
}

/// The project that is dragged, under the pointer.
pub fn ghost(v: &Main, origin: Point<Pixels>) -> Option<Element> {
    let d = v.side.drag.as_ref()?;
    let at = d.at?;
    let name: Rc<str> = v.shown().projects.get(&d.id)?.name.as_str().into();
    let wide = (style::text_width_app(&name, sized().plain(), &marks::plain()) + 24.0).min(240.0);
    let key = style::key(&*name);
    Some(
        canvas(move |g, b| {
            let p = theme::palette();
            let b = style::snap(g, b);
            style::fill_rect(g, b, style::c(p.document_background));
            style::frame_rect(g, b, style::c(p.control_highlight));
            style::label_fit(g, b.left() + px(12.0), b.center().y, style::Align::Left, name.to_string(), sized().plain(), marks::plain(), style::c(p.document_text), b.size.width - px(20.0));
        })
        .paint_key(key)
        .absolute()
        .left(at.x - origin.x + px(10.0))
        .top(at.y - origin.y + px(8.0))
        .w(px(wide))
        .h(px(sized().grown(26.0, 1.5)))
        .into_element(),
    )
}
