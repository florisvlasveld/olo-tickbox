//! A place as a table: the list's lines on Olo's column list, with a
//! column for each thing a task has. A click on a title sorts, a click on
//! a cell opens the menu or panel for what it shows.

use std::{cell::Cell as Kept, rc::Rc};

use olo_kit::{
    Bounds, Cx, Element, InteractiveElement as _, IntoElement as _, MouseButton, Painter, ParentElement as _, Pixels, Point, SharedString, Styled as _, agent, canvas, div, metrics as m, point, px,
    size, style, theme,
    widgets::{Cell, Column, ColumnListView, ListModel, SCROLL_BAR},
};
use olo_theme::{Hue, Palette, Rgba};
use serde_json::{Map, Value, json};
use tickbox_core::{
    model::{Columns, Task},
    places::{By, Heading, Place, Sort, nearness},
};

use crate::{
    list::{self, Item, Line},
    marks::{self, Mark},
    say,
    sizes::sized,
    win::{Main, Which, with_command},
    words::{self, w},
};

const CIRCLE: f32 = 14.0;
/// The circle's left, and the title's.
const LEFT: f32 = 20.0;
const TITLE: f32 = LEFT + CIRCLE + 8.0;
const INDENT: f32 = 16.0;

/// What a column shows. Todoist's own names for them are its words for
/// the same fields (it documents `due` and `labels`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Task,
    Date,
    Deadline,
    Priority,
    Labels,
    Assignee,
    Project,
    Added,
    AddedBy,
}

impl Field {
    const ALL: [Field; 9] = [Field::Task, Field::Date, Field::Deadline, Field::Priority, Field::Labels, Field::Assignee, Field::Project, Field::Added, Field::AddedBy];

    pub fn word(self) -> &'static str {
        match self {
            Field::Task => "content",
            Field::Date => "due",
            Field::Deadline => "deadline",
            Field::Priority => "priority",
            Field::Labels => "labels",
            Field::Assignee => "assignee",
            Field::Project => "project",
            Field::Added => "added_date",
            Field::AddedBy => "added_by",
        }
    }

    pub fn name(self) -> SharedString {
        match self {
            Field::Task => w("Task"),
            Field::Date => w("Date"),
            Field::Deadline => w("Deadline"),
            Field::Priority => w("Priority"),
            Field::Labels => w("Labels"),
            Field::Assignee => w("Assignee"),
            Field::Project => w("Project"),
            Field::Added => w("Added"),
            Field::AddedBy => w("Added by"),
        }
    }

    fn width(self) -> f32 {
        match self {
            Field::Task => 240.0,
            Field::Date => 124.0,
            Field::Deadline | Field::Added => 84.0,
            Field::Priority => 84.0,
            Field::Labels => 140.0,
            Field::Assignee | Field::Project | Field::AddedBy => 116.0,
        }
    }

    fn sort(self) -> Option<By> {
        Some(match self {
            Field::Task => By::Name,
            Field::Date => By::Date,
            Field::Deadline => By::Deadline,
            Field::Priority => By::Priority,
            Field::Assignee => By::Assignee,
            Field::Project => By::Project,
            Field::Added => By::Added,
            Field::Labels | Field::AddedBy => return None,
        })
    }

    /// The command a click on its cell gives.
    fn does(self) -> Option<&'static str> {
        Some(match self {
            Field::Date => "date",
            Field::Deadline => "deadline",
            Field::Priority => "priority",
            Field::Labels => "labels",
            Field::Assignee => "assign",
            Field::Project => "move",
            Field::Task | Field::Added | Field::AddedBy => return None,
        })
    }
}

pub struct State {
    pub model: ListModel,
    /// The columns as they were last shown.
    fields: Vec<Field>,
    columns: Rc<[Column]>,
    /// What the model was made for: the place, Todoist's settings for its
    /// columns, and whether changes stay on this computer.
    of: Option<(Place, Columns)>,
    /// Which model it is: its list is another element than the last one's,
    /// or the window would keep that one's layout and this one's scroller
    /// would not know where it is.
    nth: u64,
    /// The column of the last press.
    at: usize,
    area: Rc<Kept<Bounds<Pixels>>>,
}

impl Default for State {
    fn default() -> State {
        State { model: ListModel::new(true), fields: Vec::new(), columns: Rc::new([]), of: None, nth: 0, at: 0, area: Rc::default() }
    }
}

/// The columns the place can have, in the person's order, and whether
/// each shows.
pub fn all(place: &Place, w: &tickbox_core::World) -> Vec<(Field, bool)> {
    let set = place.view(w).columns.clone();
    let project = place.project(w);
    let people = project.map_or(w.shares(), |p| w.projects.get(p).is_some_and(|p| p.assigns()));
    let can = |f: &Field| match f {
        Field::Deadline => w.limits.deadlines,
        Field::Assignee | Field::AddedBy => people,
        Field::Project => project.is_none(),
        _ => true,
    };
    let shows = |f: Field| match f {
        Field::Task => true,
        // (They show once they are asked for.)
        Field::Added | Field::AddedBy => set.shown.iter().any(|h| h == f.word()),
        _ => !set.hidden.iter().any(|h| h == f.word()),
    };
    let mut out: Vec<Field> = vec![Field::Task];
    out.extend(set.order.iter().filter_map(|o| Field::ALL.into_iter().skip(1).find(|f| f.word() == o)));
    for f in Field::ALL {
        if !out.contains(&f) {
            out.push(f);
        }
    }
    let mut seen = Vec::new();
    out.retain(|f| {
        can(f) && !seen.contains(f) && {
            seen.push(*f);
            true
        }
    });
    out.into_iter().map(|f| (f, shows(f))).collect()
}

/// Shows a column or hides it.
pub fn toggle(v: &mut Main, word: &str, cx: &mut Cx<Main>) -> bool {
    let Some((f, on)) = all(&v.place, v.shown()).into_iter().find(|(f, _)| f.word() == word && *f != Field::Task) else { return false };
    v.set_view(json!({ "property_settings": { "properties": { f.word(): { "is_hidden": on } } } }), cx);
    true
}

/// What a click on a title asks for.
fn sorted(v: &mut Main, cx: &mut Cx<Main>) {
    let Some((column, up)) = v.table.model.state().sort else { return };
    let Some(by) = v.table.fields.get(column).and_then(|f| f.sort()) else { return };
    // (The first click sorts the way that Display does.)
    let first = Sort::of(&v.place, v.shown()).by != by;
    let way = match up {
        _ if first => "",
        true => ":asc",
        false => ":desc",
    };
    olo_kit::View::command(v, &format!("sort:{}{way}", by.word()), cx);
}

/// The columns as they stand, left to right, and how wide each is.
fn arranged(v: &Main) -> (Vec<usize>, Vec<f32>) {
    let t = &v.table;
    (t.model.column_order(&t.columns), (0..t.columns.len()).map(|c| f32::from(t.model.cell_bounds(&t.columns, 0, c).size.width)).collect())
}

/// The button was let go. The column list says nothing when a column was
/// moved or resized: it shows when they stand otherwise than they were
/// given. Todoist is told, and gives them so from then on.
pub fn let_go(v: &mut Main, cx: &mut Cx<Main>) {
    if !v.is_table() {
        return;
    }
    let (order, widths) = arranged(v);
    let fields = v.table.fields.clone();
    let mut patch = Map::new();
    if !order.iter().copied().eq(0..fields.len()) {
        // (With what is hidden, and what another app put there.)
        let mut names: Vec<String> = order.iter().map(|c| fields[*c]).filter(|f| *f != Field::Task).map(|f| f.word().to_owned()).collect();
        for o in &v.place.view(v.shown()).columns.order {
            if !names.contains(o) {
                names.push(o.clone());
            }
        }
        patch.insert("order".into(), json!(names));
    }
    // (The last one fills what is left: its width is nobody's choice.)
    let each: Map<String, Value> = (fields.iter().zip(v.table.columns.iter()).zip(&widths).enumerate())
        .filter(|(c, ((_, given), wide))| order.last() != Some(c) && (given.width - **wide).abs() >= 1.0)
        .map(|(_, ((f, _), wide))| (f.word().to_owned(), json!({ "width": wide.round() as i64 })))
        .collect();
    if !each.is_empty() {
        patch.insert("properties".into(), Value::Object(each));
    }
    if !patch.is_empty() {
        v.set_view(json!({ "property_settings": patch }), cx);
    }
}

/// Where the cell of the last press begins, for the menu it opens.
pub fn cell_left(v: &Main) -> Pixels {
    let t = &v.table;
    let c = t.at.min(t.columns.len().saturating_sub(1));
    t.model.rows_bounds().left() + t.model.scroll().offset().x + if c == 0 { px(TITLE) } else { t.model.cell_bounds(&t.columns, 0, c).left() }
}

/// Where the titles begin and end in the window, and how far a subtask's
/// stands in.
pub fn titles(v: &Main) -> (Pixels, Pixels, f32) {
    let t = &v.table;
    let left = t.model.rows_bounds().left() + t.model.scroll().offset().x;
    let wide = if t.columns.is_empty() { px(0.0) } else { t.model.cell_bounds(&t.columns, 0, 0).size.width };
    (left + px(TITLE), left + wide - px(m::CELL_INSET), INDENT)
}

/// A click that was let go on a cell: what it opens, if anything.
pub fn pressed(v: &mut Main, cx: &mut Cx<Main>) -> bool {
    let Some(does) = v.table.fields.get(v.table.at).and_then(|f| f.does()) else { return false };
    if v.on.as_ref().and_then(|id| v.task(id)).is_none_or(|t| t.checked || !v.may_change(&t.project)) {
        return false;
    }
    olo_kit::View::command(v, does, cx)
}

/// A press on row `i`.
fn press(v: &mut Main, i: usize, at: Point<Pixels>, cx: &mut Cx<Main>) {
    let Some(line) = v.lines.get(i).cloned().filter(|l| !matches!(l, Line::Entry(_))) else { return };
    v.on_row = v.lines[..i].iter().filter(|l| l.id().is_some()).count();
    let x = f32::from(at.x - v.table.model.rows_bounds().left() - v.table.model.scroll().offset().x);
    let keys = cx.modifiers();
    let typing = v.adding.is_some() && !v.entry.read(cx).text().trim().is_empty();
    if v.renaming.is_some() {
        v.renamed(cx);
    }
    if v.adding.is_some() && !typing {
        v.adding = None;
        v.rework(cx);
    }
    v.focus.focus(cx);
    cx.invalidate();
    let t = &v.table;
    let column = (0..t.columns.len()).find(|c| {
        let b = t.model.cell_bounds(&t.columns, i, *c);
        (f32::from(b.left())..f32::from(b.right())).contains(&x)
    });
    v.table.at = column.unwrap_or(0);
    let Line::Task(it) = &line else {
        // (Its row has no link at the right and no menu's arrow.)
        list::press_line(v, line, 0.0, at, cx);
        return;
    };
    let id = it.row.task.id.clone();
    if v.table.at == 0 {
        let shift = INDENT * it.row.depth.min(5) as f32;
        if it.row.folds && (shift..LEFT + shift - 1.0).contains(&x) {
            v.fold(&id, !it.row.folded, cx);
            return;
        }
        if (LEFT + shift - 1.0..TITLE + shift - 3.0).contains(&x) && !it.row.task.uncompletable() {
            v.on = Some(id.clone());
            v.check(&id, cx);
            return;
        }
    }
    if with_command(&keys) || keys.shift {
        v.choose(&id, keys.shift, cx);
        return;
    }
    let ids = if v.chosen.contains(&id) { v.chosen.clone() } else { vec![id.clone()] };
    v.on = Some(id);
    v.drag = Some(list::Drag::new(ids, at, it.row.depth));
}

/// What a row's cells show, besides what its line in the list does.
fn key(v: &Main, i: usize) -> u64 {
    match v.lines.get(i) {
        Some(Line::Task(it)) => {
            let t = &it.row.task;
            let world = &v.world;
            let labels: Vec<_> = t.labels.iter().map(|l| (l.clone(), world.label(l).map(|l| l.color.clone()))).collect();
            let project = marks::Home::of(world, &t.project);
            let people = [&t.responsible, &t.added_by].map(|p| p.as_ref().and_then(|p| world.person(p)).map(|p| p.name.clone()));
            style::key((list::line_key(v, i), format!("{:?} {:?} {:?}", t.due, t.deadline, t.duration), labels, project, people, t.added.map(|a| a.as_second())))
        }
        _ => list::line_key(v, i),
    }
}

/// Names after the label's tag, as many as fit.
fn labels<'a>(g: &mut Painter, c: &mut Cell, all: impl Iterator<Item = (&'a str, &'a str)>, ground: Rgba) {
    let (mut x, cy, right) = (c.bounds.left() + px(m::CELL_INSET), c.bounds.center().y, c.bounds.right() - px(m::CELL_INSET));
    let mut said = Vec::new();
    for (name, color) in all {
        said.push(name.to_owned());
        if x + px(24.0) > right {
            continue;
        }
        marks::tag(g, x, cy, 11.0, marks::colour(color, ground), ground);
        let sign = px(marks::MARK);
        x = style::label_fit(g, x + sign, cy, style::Align::Left, name.to_owned(), sized().plain(), marks::plain(), c.text_color, right - x - sign).right() + px(10.0);
    }
    if !said.is_empty() {
        says(g, c, said.join(", "), true);
    }
}

/// What a cell says, for agents too, and whether a click on it opens a panel.
fn says(g: &mut Painter, c: &mut Cell, said: impl Into<String>, clickable: bool) {
    let said = said.into();
    g.agent(agent::Node { role: "Cell", name: Some(said.clone().into()), bounds: c.bounds, enabled: true, clickable, ..Default::default() });
    c.say(said);
}

/// A cell's words, in the person's text size.
fn say_in(g: &mut Painter, c: &mut Cell, said: impl Into<String>, ink: olo_kit::Hsla, opens: bool) {
    let (said, b) = (said.into(), c.bounds);
    style::label_fit(g, b.left() + px(m::CELL_INSET), b.center().y, style::Align::Left, said.clone(), sized().plain(), marks::plain(), ink, b.size.width - px(2.0 * m::CELL_INSET));
    says(g, c, said, opens);
}

fn cell(v: &Main, c: &mut Cell, g: &mut Painter) {
    let p = theme::palette();
    let (Some(line), Some(field)) = (v.lines.get(c.row), v.table.fields.get(c.column).copied()) else { return };
    let quiet = style::secondary_text(&p);
    let b = c.bounds;
    let it = match line {
        Line::Task(it) => it,
        _ if c.column > 0 => return,
        Line::Heading { of, said, n, folded, about, .. } => {
            if matches!(of, Heading::Section(_)) {
                marks::mark(g, if *folded { Mark::Fold } else { Mark::Unfold }, b.left() + px(5.0), b.center().y, quiet);
            }
            let ink = if *of == Heading::Overdue { style::c(p.hue_text(Hue::Red)) } else { style::c(p.document_text) };
            let end = style::label_fit(g, b.left() + px(LEFT), b.center().y, style::Align::Left, said.clone(), sized().plain(), marks::bold(), ink, b.size.width - px(LEFT + 24.0)).right();
            let end = if *n > 0 { style::label(g, end + px(6.0), b.center().y, style::Align::Left, n.to_string(), sized().plain(), marks::plain(), quiet).right() } else { end };
            // (Every row is as high as the others here, so it stands beside
            // the name.)
            let from = end + px(m::SPACING);
            if !about.is_empty() && b.right() - from > px(60.0) {
                let at = marks::about(g, about, from, b.right() - px(m::CELL_INSET), b.center().y, quiet);
                g.agent(marks::about_node(about, at, false));
            }
            c.say(said.clone());
            if *n > 0 {
                c.say(n.to_string());
            }
            if *folded {
                c.say(w("folded"));
            }
            return;
        }
        Line::New(_) => {
            marks::mark(g, Mark::Plus, b.left() + px(LEFT + 2.0), b.center().y, quiet);
            style::label_fit(g, b.left() + px(TITLE), b.center().y, style::Align::Left, w("New Task"), sized().plain(), marks::plain(), quiet, b.size.width - px(TITLE));
            c.say(w("New Task"));
            return;
        }
        _ => return,
    };
    let (ground, one) = list::ground(v, list::selected(v, &it.row.task.id), false, &p);
    if one.is_some() {
        // (The keyboard is the window's, which the column list can't
        // know: its rows would stay in the ground of a list without it.)
        style::fill_rect(g, b, style::c(ground));
    }
    c.text_color = one.unwrap_or_else(|| style::c(p.document_text));
    let ink = |c| one.unwrap_or(c);
    let t = &it.row.task;
    let done = t.checked || v.lingering.contains_key(&t.id);
    if done {
        c.text_color = ink(quiet);
    }
    let opens = field.does().is_some();
    match field {
        Field::Task => name(v, c, g, it, done, ground, (one.unwrap_or_else(|| style::c(p.document_text)), ink(quiet)), &p),
        Field::Date => {
            let Some(due) = &t.due else { return };
            let near = due.at.as_ref().map(|a| marks::near_ink(nearness(a, &v.now), &p)).filter(|_| !done);
            let said = words::due(due, &v.now);
            let color = ink(near.unwrap_or(quiet));
            if due.recurring {
                // (After it, so that the dates of a column begin together.)
                let x = b.left() + px(m::CELL_INSET);
                let at = style::label_fit(g, x, b.center().y, style::Align::Left, said.clone(), sized().plain(), marks::plain(), color, b.right() - px(m::CELL_INSET + 16.0) - x);
                marks::mark(g, Mark::Repeat, at.right() + px(5.0), b.center().y, color);
                says(g, c, said, opens);
            } else {
                say_in(g, c, said, color, opens);
            }
        }
        Field::Deadline => {
            let Some(d) = t.deadline else { return };
            let late = d < v.now.date() && !done;
            let color = if late { ink(style::c(p.hue_text(Hue::Red))) } else { c.text_color };
            say_in(g, c, words::day(d, v.now.date()), color, opens);
        }
        Field::Priority if t.p() < 4 => say_in(g, c, words::priority(t.p()), c.text_color, opens),
        Field::Priority => {}
        Field::Labels => labels(g, c, t.labels.iter().map(|l| (l.as_str(), v.world.label(l).map_or("charcoal", |l| l.color.as_str()))), ground),
        Field::Assignee | Field::AddedBy => {
            let who = if field == Field::Assignee { &t.responsible } else { &t.added_by };
            if let Some(who) = who.as_ref().and_then(|r| v.world.person(r)) {
                say_in(g, c, who.name.clone(), c.text_color, opens);
            }
        }
        Field::Project => {
            if let Some(home) = marks::Home::of(&v.world, &t.project) {
                let x = b.left() + px(m::CELL_INSET);
                home.sign(g, x, b.center().y, ground);
                let x = x + px(marks::MARK);
                style::label_fit(g, x, b.center().y, style::Align::Left, home.name.clone(), sized().plain(), marks::plain(), c.text_color, b.right() - px(m::CELL_INSET) - x);
                says(g, c, home.name, opens);
            }
        }
        Field::Added => {
            if let Some(a) = t.added {
                say_in(g, c, words::day(a.to_zoned(v.now.time_zone().clone()).date(), v.now.date()), c.text_color, opens);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn name(v: &Main, c: &mut Cell, g: &mut Painter, it: &Item, done: bool, ground: Rgba, (ink, quiet): (olo_kit::Hsla, olo_kit::Hsla), p: &Palette) {
    let (t, b): (&Task, _) = (&it.row.task, c.bounds);
    let shift = px(INDENT * it.row.depth.min(5) as f32);
    let cy = b.center().y;
    let tick = v.done(t);
    let circle = point(b.left() + px(LEFT + CIRCLE / 2.0) + shift, cy);
    if it.row.folds {
        marks::mark(g, if it.row.folded { Mark::Fold } else { Mark::Unfold }, b.left() + px(5.0) + shift, cy, quiet);
    }
    let said = crate::markdown::plain(t.name());
    let from = b.left() + px(TITLE) + shift;
    let title = Bounds { origin: point(from, b.top()), size: size((b.right() - from).max(px(0.0)), b.size.height) };
    g.agent(agent::Node { role: crate::told::TITLE, name: Some(said.clone().into()), bounds: title, enabled: true, ..Default::default() });
    if it.row.folds {
        marks::tell_arrow(g, say!("Subtasks of {}", said), it.row.folded, b.left() + shift, LEFT - 1.0, cy);
    }
    if !t.uncompletable() {
        marks::check(g, circle, CIRCLE, t.p(), tick, ground, p);
        v.cheer.drawn(&t.id, circle, || vec![v.table.model.scroll()]);
        g.agent(agent::Node {
            role: "CheckBox",
            name: Some(said.clone().into()),
            bounds: Bounds { origin: point(circle.x - px(8.0), cy - px(8.0)), size: size(px(16.0), px(16.0)) },
            enabled: v.may_change(&t.project),
            clickable: true,
            checked: Some(done),
            ..Default::default()
        });
    }
    let mut right = b.right() - px(m::CELL_INSET);
    if it.waiting {
        marks::mark(g, Mark::Waiting, right - px(10.0), cy, quiet);
        right -= px(16.0);
    }
    if v.renaming.as_ref().is_none_or(|r| r.0 != t.id) && !list::lands(v, &t.id) {
        let ink = if list::held(v, &t.id) { quiet } else { ink };
        list::title(g, t, b.left() + px(TITLE) + shift, right, cy, (ink, quiet), tick);
    }
    c.say(said);
}

pub fn view(v: &mut Main, wide: f32, cx: &mut Cx<Main>) -> Element {
    let world = v.world.clone();
    let set = v.place.view(&world).columns.clone();
    let fields: Vec<Field> = all(&v.place, &world).into_iter().filter(|f| f.1).map(|f| f.0).collect();
    let given = |f: Field| set.widths.get(f.word()).map(|w| (*w as f32).clamp(40.0, 1200.0));
    let mut columns: Vec<Column> = (fields.iter())
        .map(|f| {
            let c = Column::new(f.name(), given(*f).unwrap_or(sized().wide(f.width())));
            let c = if f.sort().is_some() { c } else { c.no_sort() };
            if given(*f).is_some() { c } else { c.fits_title() }
        })
        .collect();
    // (The task has what the others leave.)
    if given(Field::Task).is_none() {
        let others: f32 = columns.iter().skip(1).map(|c| c.width).sum();
        columns[0].width = (wide - SCROLL_BAR - 4.0 - others).max(sized().wide(Field::Task.width())).floor();
    }
    columns[0].min_width = 120.0;
    let columns: Rc<[Column]> = columns.into();
    (v.table.fields, v.table.columns) = (fields.clone(), columns.clone());
    let of = Some((v.place.clone(), set));
    if v.table.of != of {
        // (A model keeps what the person did to its columns, for good. So
        // each arrangement of Todoist's has one of its own, or Undo would
        // change nothing here.)
        let was = std::mem::replace(&mut v.table.model, ListModel::new(true));
        if v.table.of.as_ref().map(|o| &o.0) == Some(&v.place) {
            v.table.model.scroll().set_offset_once_laid_out(cx, was.scroll().offset());
        }
        // (The first list a model is shown in reads what this computer
        // kept under its name. Nothing is kept under this one.)
        drop(ColumnListView::new(cx, "todoist-has-them", &v.table.model, columns.clone(), 0, cell).into_element());
        v.table.of = of;
        v.table.nth += 1;
    }

    let model = v.table.model.clone();
    {
        let mut s = model.state_mut();
        s.selected = v.lines.iter().enumerate().filter(|(_, l)| l.id().is_some_and(|id| list::selected(v, id))).map(|(i, _)| i).collect();
        let by = Sort::of(&v.place, &world);
        s.sort = fields.iter().position(|f| f.sort() == Some(by.by)).map(|c| (c, !by.descending));
    }
    let id = format!("tasks-{}", crate::win::place_word(&v.place));
    let mut rows = ColumnListView::new(cx, id, &model, columns.clone(), v.lines.len(), cell)
        .row_height(sized().table_row())
        .row_key(key)
        .border(false)
        .keyboard(false)
        .tab_stop(false)
        .on_press(cx.asks(|v: &mut Main, (row, at): &(usize, Point<Pixels>), cx| {
            press(v, *row, *at, cx);
            true
        }))
        .on_context(cx.listener(|v: &mut Main, (row, at): &(usize, Point<Pixels>), cx| {
            v.focus.focus(cx);
            v.table.at = 0;
            match v.lines.get(*row) {
                Some(Line::Task(it)) => {
                    let id = it.row.task.id.clone();
                    v.task_menu(&id, *at, cx);
                }
                Some(Line::Heading { of: Heading::Section(id), .. }) => {
                    let id = id.clone();
                    list::section_menu(v, &id, *at, cx);
                }
                _ => {}
            }
        }))
        // (A band drawn from under the rows, or a click there.)
        .on_select(cx.listener(|v: &mut Main, _: &(), cx| {
            let rows = v.table.model.selected_rows();
            let ids: Vec<_> = rows.iter().filter_map(|i| v.lines.get(*i)?.id().cloned()).collect();
            v.on = ids.last().cloned();
            v.chosen = if ids.len() > 1 { ids } else { Vec::new() };
            v.focus.focus(cx);
            cx.invalidate();
        }))
        .on_sort(cx.listener(|v: &mut Main, _: &(), cx| sorted(v, cx)));
    let entry = v.lines.iter().position(|l| matches!(l, Line::Entry(_)));
    if let Some(i) = entry {
        let depth = match v.lines[i] {
            Line::Entry(d) => d,
            _ => 0,
        };
        let left = TITLE + INDENT * depth as f32;
        let hint = v
            .entry
            .read(cx)
            .text()
            .is_empty()
            .then(|| div().absolute().inset_0().flex().flex_row().items_center().child(olo_kit::widgets::StringView::new(w("New Task")).size(sized().plain()).dim(true)));
        let field = div()
            .absolute()
            .left(px(left))
            .right(px(2.0))
            .top(px(0.0))
            .h(px(sized().table_row()))
            .children(hint)
            .child(div().absolute().inset_0().children(v.understood(cx)).child(&v.entry))
            .capture_key_down(cx.listener(list::name_key))
            .on_mouse_up(MouseButton::Left, cx.listener(|v: &mut Main, _: &olo_kit::MouseUpEvent, cx| v.unread_word(cx)));
        rows = rows.over_cell(i, 0, div().relative().size_full().child(field));
    }
    let mut offered = v.names.as_ref().and_then(|n| Some((entry?, n, false)));
    if let Some((id, title)) = &v.renaming
        && let Some(i) = v.lines.iter().position(|l| l.id() == Some(id))
        && let Line::Task(it) = &v.lines[i]
    {
        let left = TITLE + INDENT * it.row.depth.min(5) as f32;
        let field = list::renamed(title, cx).absolute().left(px(left)).right(px(2.0)).top(px(0.0)).h(px(sized().table_row()));
        rows = rows.over_cell(i, 0, div().relative().size_full().child(field));
        offered = offered.or(title.names.as_ref().map(|n| (i, n, true)));
    }
    let rows = rows.into_element();

    // Where a drag would drop, and the names offered under the new line.
    let area = v.table.area.clone();
    let seen = {
        let area = area.clone();
        canvas(move |_, b| area.set(b)).paint_key(wide.to_bits() as u64).absolute().inset_0()
    };
    let top = f32::from(model.rows_bounds().top() - area.get().top());
    let y_of = |y: f32| top + y + f32::from(model.scroll().offset().y);
    let mut all = div().relative().size_full().child(div().id(("rows", v.table.nth)).size_full().child(rows)).child(seen);
    let drop = v.drag.as_ref().filter(|d| d.at.is_some()).and_then(|d| d.to.clone());
    let line = match &drop {
        Some(list::Drop::Slot { line, depth, .. }) => Some((list::span(v, *line).0, LEFT + INDENT * *depth as f32, 2.0)),
        Some(list::Drop::Today { line, .. }) => Some((list::span(v, *line).0, LEFT, 2.0)),
        Some(list::Drop::Into(_, k)) => Some((list::span(v, *k).0, 1.0, sized().table_row())),
        _ => None,
    };
    if let Some((y, x, high)) = line {
        let mark = canvas(move |g, b| {
            let c = style::c(theme::palette().control_highlight);
            let b = style::snap(g, b);
            if high > 2.0 { style::frame_rect(g, b, c) } else { style::fill_rect(g, b, c) }
        });
        let at = y_of(y) - if high > 2.0 { 0.0 } else { 1.0 };
        all = all.child(mark.paint_key(high.to_bits() as u64).absolute().left(px(x)).right(px(SCROLL_BAR + 4.0)).top(px(at)).h(px(high)));
    }
    if let Some((i, n, renames)) = offered {
        let (from, to) = list::span(v, i);
        all = all.on_scroll_of(&model.scroll(), cx.listener(|_: &mut Main, _: &Point<Pixels>, cx| cx.invalidate()));
        if let Some(y) = n.beside((y_of(from), y_of(to)), (top, f32::from(area.get().size.height))) {
            let pick = cx.listener(move |v: &mut Main, i: &usize, cx| if renames { v.take_title_name(Which::Own, *i, cx) } else { v.take_name(*i, cx) });
            all = all.child(div().absolute().left(px(TITLE)).top(px(y)).child(n.view(260.0, pick)));
        }
    }
    all.into_element()
}
