//! Display…: the layout of a place, what its tasks are put together and
//! sorted by, and which of them show. They are Todoist's own settings, so
//! the phone shows the same.

use std::sync::Arc;

use olo_kit::{
    ClickEvent, Cx, Element, IntoElement as _, Messenger, ParentElement as _, SharedString, Styled as _, View, agent, canvas, div, metrics as m, px, style, theme,
    widgets::{Button, CheckBox, MenuField, StringView, button_width},
};
use tickbox_core::{
    Book, World,
    look::{self, Age, Days, Layout, Only, Whose},
    model::Tint,
    places::{By, Place, Sort},
};

use crate::{
    hub::{Ear, Told, hub},
    list, marks, panel,
    win::{Main, Msg as Say},
    words::{self, w},
};

const WIDE: f32 = 340.0;
const LABELS: f32 = 82.0;
/// About how high it is with every setting it can have.
const HIGH: f32 = 455.0;

/// The column of labels: as wide as the widest in this language.
fn labels() -> f32 {
    panel::labels(LABELS, &[w("Layout:"), w("Group by:"), w("Sort by:"), w("Order:"), w("Date:"), w("Deadline:"), w("Priority:"), w("Labels:"), w("Assignee:"), w("Show:"), w("Colour by:")])
}

/// Wide enough for the menus, and for the buttons at its foot.
fn wide() -> f32 {
    let foot: f32 = [w("Save for Everyone"), w("Reset"), w("Done")].iter().map(|b| button_width(b, false) + m::SPACING + 4.0).sum();
    (WIDE + labels() - LABELS).max(foot + 2.0 * m::WINDOW_INSET)
}

pub fn layout_name(l: Layout) -> SharedString {
    match l {
        Layout::List => w("List"),
        Layout::Board => w("Board"),
        Layout::Calendar => w("Calendar"),
        Layout::Table => w("Table"),
    }
}

pub fn sort_name(by: By) -> SharedString {
    match by {
        By::Manual => w("Manual"),
        By::Smart => w("Smart"),
        By::Name => w("Name"),
        By::Date => w("Date"),
        By::Added => w("Added"),
        By::Deadline => w("Deadline"),
        By::Priority => w("Priority"),
        By::Project => w("Project"),
        By::Assignee => w("Assignee"),
        By::Label => w("Label"),
    }
}

fn group_name(by: look::By) -> SharedString {
    match by {
        look::By::Date => w("Date"),
        look::By::Added => w("Added"),
        look::By::Deadline => w("Deadline"),
        look::By::Priority => w("Priority"),
        look::By::Label => w("Label"),
        look::By::Assignee => w("Assignee"),
        look::By::Project => w("Project"),
    }
}

/// Which settings of a place aren't as Todoist has them at first. (What
/// only some of the tasks show by, `Only` says itself.)
struct Changed {
    layout: bool,
    group: bool,
    sort: bool,
    completed: bool,
}

impl Changed {
    fn of(place: &Place, world: &World) -> Changed {
        let (s, own) = (Sort::of(place, world), place.project(world).is_some());
        Changed {
            // (A project's layout is the project's own.)
            layout: !own && place.layout(world) != Layout::List,
            group: look::By::of(place, world).is_some(),
            sort: s.descending || s.by != if own { By::Manual } else { By::Smart },
            completed: place.view(world).show_completed,
        }
    }
}

/// How many there are.
pub fn changed(v: &Main) -> usize {
    let c = Changed::of(&v.place, v.shown());
    c.layout as usize + c.group as usize + c.sort as usize + v.show_completed() as usize + Only::of(&v.place, v.shown()).count()
}

/// A setting, with a dot before it when it isn't as it is at first.
fn marked(changed: bool, setting: impl olo_kit::IntoElement) -> Element {
    let row = div().relative().child(setting);
    if !changed {
        return row.into_element();
    }
    let dot = canvas(|g, b| {
        // (The blue of text: the look's highlight is too dark for so small
        // a sign on a dark ground.)
        marks::disc(g, b.center(), 5.0, style::c(theme::palette().hue_text(olo_theme::Hue::Blue)));
        g.agent(agent::Node { role: "Image", name: Some(w("Changed")), bounds: b, enabled: true, ..Default::default() });
    });
    row.child(dot.paint_key(0).absolute().left(px(-(m::WINDOW_INSET + 5.0) / 2.0)).top(px((m::CONTROL_HEIGHT - 5.0) / 2.0)).w(px(5.0)).h(px(5.0))).into_element()
}

/// The words of a menu's choices, and what the window's command says for
/// each.
const DAYS: [(&str, Option<Days>); 6] =
    [("", None), ("overdue", Some(Days::Overdue)), ("today", Some(Days::Today)), ("week", Some(Days::Week)), ("with", Some(Days::With)), ("without", Some(Days::Without))];
/// How many days the calendar shows: 0 is a month.
const SPANS: [u8; 4] = [7, 3, 1, 0];

pub enum Msg {
    Told(Arc<Book>),
    /// One of the window's commands.
    Do(String),
}

pub struct Display {
    book: Arc<Book>,
    place: Place,
    to: Messenger<Say>,
    _ear: Ear,
}

pub fn open(v: &mut Main, cx: &mut Cx<Main>) {
    if v.place.view_key(v.shown()).is_none() {
        return;
    }
    let (to, book, place) = (cx.messenger(), v.book.clone(), v.place.clone());
    // (Under its button, also when a key or a menu asks for it.)
    panel::hang(&mut v.picker, w("Display"), (wide(), HIGH), v.display_at.get(), cx, move |cx| {
        let me = cx.messenger();
        let ear = hub().listen(move |t| {
            if let Told::Book(b) = t {
                me.send(Msg::Told(b));
            }
        });
        Display { book, place, to, _ear: ear }
    });
}

/// The labels the place can be made to show, and the people.
fn all_labels(w: &World) -> Vec<String> {
    w.labels_in_order().iter().map(|l| l.name.clone()).chain(w.shared_labels()).collect()
}

fn people(place: &Place, w: &World) -> Vec<(String, SharedString)> {
    let mut out: Vec<(String, SharedString)> =
        [("", words::w("Anyone")), ("me", words::w("Me")), ("me-or-nobody", words::w("Me or Nobody")), ("nobody", words::w("Nobody")), ("others", words::w("Others"))]
            .into_iter()
            .map(|(k, n)| (k.to_owned(), n))
            .collect();
    if let Some(p) = place.project(w) {
        out.extend(w.assignable(p).into_iter().filter(|p| p.id != w.user.id).map(|p| (p.name.clone(), p.name.into())));
    }
    out
}

impl View for Display {
    type Message = Msg;

    fn message(&mut self, message: Msg, cx: &mut Cx<Self>) {
        match message {
            Msg::Told(b) => self.book = b,
            Msg::Do(command) => _ = self.to.send(Say::Command(command)),
        }
        cx.invalidate();
    }

    fn command(&mut self, command: &str, cx: &mut Cx<Self>) -> bool {
        if command == "close" {
            cx.close_window();
            return true;
        }
        false
    }

    fn body(&mut self, cx: &mut Cx<Self>) -> Element {
        let world = &self.book.shown;
        let (place, may) = (&self.place, !hub().read_only());
        let room = wide() - 2.0 * m::WINDOW_INSET;
        let view = place.view(world);
        // A menu whose choices are commands of the window's.
        let menu = |id: &'static str, label: SharedString, names: Vec<SharedString>, at: usize, commands: Vec<String>, cx: &mut Cx<Display>| {
            let to = cx.msg_with(move |i: &usize| Msg::Do(commands.get(*i).cloned().unwrap_or_default()));
            MenuField::new(id, names, at).label(label).divider(labels()).width(room).on_change(to)
        };
        let mut col = panel::form(cx);
        let changed = Changed::of(place, world);

        let layouts: Vec<Layout> = Layout::ALL.into_iter().filter(|l| place.allows(*l, world)).collect();
        let layout = place.layout(world);
        let at = layouts.iter().position(|l| *l == layout).unwrap_or(0);
        let names = layouts.iter().map(|l| layout_name(*l)).collect();
        col = col.child(marked(changed.layout, menu("layout", w("Layout:"), names, at, layouts.iter().map(|l| format!("layout:{}", l.word())).collect(), cx)));
        if layouts.len() < Layout::ALL.len() {
            col = col.child(div().pl(px(labels())).child(panel::note(w("Your plan has no calendar and table."), false)));
        }

        if layout == Layout::Table {
            let columns: Vec<_> = crate::table::all(place, world).into_iter().skip(1).collect();
            let commands: Vec<String> = columns.iter().map(|c| format!("column:{}", c.0.word())).collect();
            let to = cx.msg_with(move |i: &usize| Msg::Do(commands.get(*i).cloned().unwrap_or_default()));
            let menu = MenuField::many("columns", columns.iter().map(|c| c.0.name()).collect::<Vec<_>>(), columns.iter().map(|c| c.1).collect::<Vec<_>>(), w("None"));
            col = col.child(menu.label(w("Columns:")).divider(labels()).width(room).on_change(to));
        }
        if layout == Layout::Calendar {
            let c = view.calendar;
            let now = if c.month { 0 } else { c.days };
            let names = SPANS.iter().map(|n| match n {
                0 => w("A Month"),
                1 => w("A Day"),
                3 => w("Three Days"),
                _ => w("A Week"),
            });
            let at = SPANS.iter().position(|n| *n == now).unwrap_or(0);
            col = col.child(menu("days", w("Show:"), names.collect(), at, SPANS.iter().map(|n| format!("calendar-days:{n}")).collect(), cx));
            let mut tints = vec![(Tint::Priority, w("Priority")), (Tint::Label, w("Label"))];
            if place.project(world).is_none() {
                tints.push((Tint::Project, w("Project")));
            }
            let at = tints.iter().position(|t| t.0 == c.color).unwrap_or(0);
            let commands = tints.iter().map(|t| format!("calendar-colour:{}", t.0.word())).collect();
            col = col.child(menu("tint", w("Colour by:"), tints.into_iter().map(|t| t.1).collect(), at, commands, cx));
        } else {
            let groups = look::By::at(place, world);
            if !groups.is_empty() {
                let now = look::By::of(place, world);
                let at = now.and_then(|n| groups.iter().position(|g| *g == n)).map_or(0, |i| i + 1);
                let names = std::iter::once(w("None")).chain(groups.iter().map(|g| group_name(*g))).collect();
                let commands = std::iter::once("group:".into()).chain(groups.iter().map(|g| format!("group:{}", g.word()))).collect();
                col = col.child(marked(changed.group, menu("group", w("Group by:"), names, at, commands, cx)));
            }
            let s = Sort::of(place, world);
            let sorts = list::sorts(place, world);
            let at = sorts.iter().position(|b| *b == s.by).unwrap_or(0);
            let names = sorts.iter().map(|b| sort_name(*b)).collect();
            col = col.child(marked(changed.sort, menu("sort", w("Sort by:"), names, at, sorts.iter().map(|b| format!("sort:{}", b.word())).collect(), cx)));
            if !matches!(s.by, By::Manual | By::Smart) {
                let names = vec![w("Ascending"), w("Descending")];
                col = col.child(menu("way", w("Order:"), names, s.descending as usize, vec!["descending:false".into(), "descending:true".into()], cx));
            }
        }
        let completed = CheckBox::new(w("Completed Tasks"), view.show_completed).on_toggle(cx.msg_with(|_: &bool| Msg::Do("show-completed".into())));
        col = col.child(marked(changed.completed, div().pl(px(labels())).child(completed)));

        // Which of them show.
        let o = Only::of(place, world);
        col = col.child(div().mt(px(m::TIGHT)).child(StringView::new(w("Show only")).bold(true)));
        let days = |none: SharedString, without: SharedString| vec![none, w("Overdue"), w("Today"), w("Next 7 Days"), w("With a Date"), without];
        let position = |d: Option<Days>| DAYS.iter().position(|x| x.1 == d).unwrap_or(0);
        // (Today and Upcoming are by date themselves.)
        if !matches!(place, Place::Today | Place::Upcoming) {
            let commands = DAYS.iter().map(|d| format!("only-date:{}", d.0)).collect();
            col = col.child(marked(o.date.is_some(), menu("only-date", w("Date:"), days(w("Any"), w("No Date")), position(o.date), commands, cx)));
        }
        if world.limits.deadlines || o.deadline.is_some() {
            let mut names = days(w("Any"), w("No Deadline"));
            names[4] = w("With a Deadline");
            let commands = DAYS.iter().map(|d| format!("only-deadline:{}", d.0)).collect();
            col = col.child(marked(o.deadline.is_some(), menu("only-deadline", w("Deadline:"), names, position(o.deadline), commands, cx)));
        }
        let ages = std::iter::once(w("Any")).chain(Age::ALL.iter().map(|a| match a {
            Age::Today => w("Today"),
            Age::Week => w("Last 7 Days"),
            Age::Month => w("Last 30 Days"),
            Age::Older => w("More Than 30 Days Ago"),
        }));
        let at = Age::ALL.iter().position(|a| Some(*a) == o.added).map_or(0, |i| i + 1);
        let commands = std::iter::once("only-added:".into()).chain(Age::ALL.iter().map(|a| format!("only-added:{}", a.word()))).collect();
        col = col.child(marked(o.added.is_some(), menu("only-added", w("Added:"), ages.collect(), at, commands, cx)));
        // Menus to choose several from: a change turns one on or off.
        let many = |id: &'static str, label: SharedString, names: Vec<SharedString>, on: Vec<bool>, commands: Vec<String>, cx: &mut Cx<Display>| {
            let clear = format!("{id}:");
            let to = cx.msg_with(move |i: &usize| Msg::Do(commands.get(*i).cloned().unwrap_or_else(|| clear.clone())));
            MenuField::many(id, names, on, w("Any")).label(label).divider(labels()).width(room).on_change(to)
        };
        let p = olo_kit::theme::palette();
        let levels: Vec<u8> = (1..=4).collect();
        let swatch = levels.iter().map(|n| Some((marks::priority(*n, p.menu_background, &p), words::priority(*n)))).collect();
        let priorities = many(
            "only-priority",
            w("Priority:"),
            levels.iter().map(|n| words::priority(*n)).collect(),
            levels.iter().map(|n| o.priorities.contains(n)).collect(),
            levels.iter().map(|n| format!("only-priority:{n}")).collect(),
            cx,
        );
        col = col.child(marked(!o.priorities.is_empty(), priorities.swatches(swatch)));
        let all = all_labels(world);
        if !all.is_empty() {
            let on = all.iter().map(|l| o.labels.contains(&l.to_lowercase())).collect();
            let names = all.iter().map(|l| l.clone().into()).collect();
            col = col.child(marked(!o.labels.is_empty(), many("only-label", w("Labels:"), names, on, all.iter().map(|l| format!("only-label:{l}")).collect(), cx)));
        }
        if place.project(world).map_or(world.shares(), |p| world.projects.get(p).is_some_and(|p| p.assigns())) && *place != Place::Mine {
            let mut all = people(place, world);
            let now = match &o.who {
                None => "".to_owned(),
                Some(Whose::Me) => "me".into(),
                Some(Whose::MeOrNobody) => "me-or-nobody".into(),
                Some(Whose::Others) => "others".into(),
                Some(Whose::Nobody) => "nobody".into(),
                Some(Whose::Person(n)) => n.clone(),
            };
            let at = all.iter().position(|a| a.0.to_lowercase() == now).unwrap_or_else(|| {
                // (Set in another app, for somebody who isn't in this one.)
                all.push((now.clone(), now.clone().into()));
                all.len() - 1
            });
            let names = all.iter().map(|a| a.1.clone()).collect();
            col = col.child(marked(o.who.is_some(), menu("only-who", w("Assignee:"), names, at, all.iter().map(|a| format!("only-who:{}", a.0)).collect(), cx)));
        }
        if !o.other.is_empty() {
            // (Set in another app: no menu here has it.)
            col = col.child(
                div()
                    .pl(px(labels()))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(m::SPACING))
                    .child(div().flex_1().min_w_0().child(StringView::new(o.other.join(" & ")).small(true).wrap(true)))
                    .child(Button::new(w("Remove")).id("only-other").small().on_click(cx.msg_with(|_: &ClickEvent| Msg::Do("only-other:".into())))),
            );
        }

        if !may {
            col = col.child(panel::note(w("Read-only. Todoist doesn't get this view. It lasts until you close Tickbox."), false));
        }
        let mut foot = div().mt(px(m::SPACING)).flex().flex_row().gap(px(m::SPACING));
        if place.project(world).and_then(|p| world.projects.get(p)).is_some_and(|p| p.assigns()) {
            foot = foot.child(Button::new(w("Save for Everyone")).id("for-all").enabled(may).on_click(cx.msg_with(|_: &ClickEvent| Msg::Do("view-for-all".into()))));
        }
        col.child(
            foot.child(div().flex_1())
                .child(Button::new(w("Reset")).id("reset").on_click(cx.msg_with(|_: &ClickEvent| Msg::Do("reset-display".into()))))
                .child(Button::new(w("Done")).id("done").default(true).on_click(cx.listener(|_: &mut Display, _: &ClickEvent, cx| cx.close_window()))),
        )
        .into_element()
    }
}
