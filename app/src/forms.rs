//! The forms for a project, a section, a label, a filter and a team's
//! folder.

use olo_kit::{
    Child, Cx, Element, FocusHandle, InteractiveElement as _, IntoElement as _, KeyDownEvent, Messenger, MouseButton, MouseDownEvent, ParentElement as _, ScrollHandle, SharedString, Styled as _,
    View, div, metrics as m, px, theme,
    widgets::{CheckBox, MenuField, ScrollView, StringView, TextControl, TextField, TextFieldEvent, text_field},
};
use std::sync::Arc;
use tickbox_core::{
    Book, Id, World,
    edit::{self, FilterForm, ProjectForm},
    filter::Fault,
    look::Layout,
    model::{Filter, Folder, Label, Limits, Project, Section},
    places::{self, Place},
};

use crate::{
    acts, marks, panel, say,
    win::{After, Main, Msg as Say},
    words::{self, w},
};

const WIDE: f32 = 360.0;
const LABELS: f32 = 92.0;

/// The column of labels: as wide as the widest in this language.
fn labels() -> f32 {
    panel::labels(LABELS, &[w("Name:"), w("Description:"), w("Colour:"), w("Under:"), w("Layout:"), w("Icon:"), w("Team:"), w("Folder:"), w("Query:")])
}

fn wide() -> f32 {
    WIDE + labels() - LABELS
}
/// The description's box: three lines.
const HIGH: f32 = 60.0;

enum About {
    /// The one that is changed, if there is one; else a new one.
    Project(Option<Arc<Project>>),
    Section(Option<Arc<Section>>, Id),
    Label(Option<Arc<Label>>),
    /// Somebody else's, by its name: it gets another on every task.
    Shared(String),
    /// Of the account, or of this team.
    Filter(Option<Arc<Filter>>, Option<Id>),
    Folder(Option<Arc<Folder>>, Id),
}

impl About {
    fn coloured(&self) -> bool {
        matches!(self, About::Project(_) | About::Label(_) | About::Filter(..))
    }

    fn described(&self) -> bool {
        matches!(self, About::Project(_) | About::Section(..))
    }
}

pub enum Msg {
    Colour(usize),
    Parent(usize),
    Team(usize),
    Folder(usize),
    Icon(Option<&'static str>),
    Layout(usize),
    Favourite(bool),
    Typed,
}

pub struct Form {
    about: About,
    name: Child<TextField>,
    description: Child<TextField>,
    scroll: ScrollHandle,
    colour: usize,
    /// The projects it can go under, and which.
    parents: Vec<(Option<Id>, String)>,
    parent: usize,
    /// The teams it can be in, the person's own projects first, and the
    /// folders of the one that is chosen.
    teams: Vec<(Option<Id>, String)>,
    team: usize,
    folder: usize,
    layout: Layout,
    icon: Option<String>,
    /// The keyboard's place among the pictures.
    pictures: FocusHandle,
    favourite: bool,
    /// Names that are taken, for a label.
    taken: Vec<String>,
    query: Child<TextField>,
    /// What the query finds as it stands: how many, and the first few.
    found: Found,
    book: Arc<Book>,
    to: Messenger<Say>,
}

#[derive(Default)]
struct Found {
    fault: Option<Fault>,
    n: usize,
    first: Vec<(u8, String)>,
}

fn colour(name: &str) -> usize {
    // (One this version doesn't know is drawn as charcoal, as Todoist's
    // own apps do.)
    words::COLOURS.iter().position(|c| c.0 == name).unwrap_or(17)
}

/// A colour few others have yet, for a new one.
fn next_colour<'a>(used: impl Iterator<Item = &'a str>) -> usize {
    let mut n = [0usize; 20];
    for c in used {
        n[colour(c)] += 1;
    }
    // (Charcoal, grey and taupe last: they say "no colour".)
    (0..17).min_by_key(|i| (n[*i], *i)).unwrap_or(0)
}

/// Every project this one can go under: not itself, nor what is under it.
fn parents(world: &World, of: Option<&Id>) -> Vec<(Option<Id>, String)> {
    let mut out = vec![(None, w("None").to_string())];
    let mut skip: Option<usize> = None;
    for (p, depth) in world.project_tree() {
        if skip.is_some_and(|d| depth > d) {
            continue;
        }
        skip = (Some(&p.id) == of).then_some(depth);
        if skip.is_none() {
            out.push((Some(p.id.clone()), format!("{}{}", "    ".repeat(depth), p.name)));
        }
    }
    out
}

struct Start {
    title: SharedString,
    about: About,
    name: String,
    description: String,
    query: String,
    colour: usize,
    parents: Vec<(Option<Id>, String)>,
    parent: usize,
    teams: Vec<(Option<Id>, String)>,
    team: Option<Id>,
    folder: Option<Id>,
    layout: Layout,
    icon: Option<String>,
    favourite: bool,
    taken: Vec<String>,
    /// The description is what it was opened for.
    describe: bool,
}

impl Start {
    fn new(title: SharedString, about: About) -> Start {
        Start {
            title,
            about,
            name: String::new(),
            description: String::new(),
            query: String::new(),
            colour: 0,
            parents: Vec::new(),
            parent: 0,
            teams: Vec::new(),
            team: None,
            folder: None,
            layout: Layout::List,
            icon: None,
            favourite: false,
            taken: Vec::new(),
            describe: false,
        }
    }
}

fn show(v: &mut Main, s: Start, cx: &mut Cx<Main>) {
    let to = cx.messenger();
    let book = v.book.clone();
    panel::open(&mut v.picker, s.title.clone(), wide(), move |cx| {
        let name = text_field(cx, |f| f.name(w("Name")).with_text(s.name).max_len(120));
        let scroll = ScrollHandle::new();
        let description = text_field(cx, |f| f.name(w("Description")).multiline(false).with_text(s.description).max_len(edit::DESCRIPTION).scrolled_by(&scroll));
        cx.subscribe(&name, |v: &mut Form, e: &TextFieldEvent, cx| match e {
            TextFieldEvent::Entered => v.done(cx),
            TextFieldEvent::Changed => cx.send(Msg::Typed),
            _ => {}
        });
        cx.subscribe(&description, |_: &mut Form, e: &TextFieldEvent, cx| {
            if matches!(e, TextFieldEvent::Changed) {
                cx.send(Msg::Typed);
            }
        });
        let query = text_field(cx, |f| f.name(w("Query")).hint(w("p1 & overdue")).with_text(s.query).max_len(tickbox_core::filter::LONGEST));
        cx.subscribe(&query, |v: &mut Form, e: &TextFieldEvent, cx| match e {
            TextFieldEvent::Entered => v.done(cx),
            TextFieldEvent::Changed => {
                v.find(cx);
                cx.send(Msg::Typed);
            }
            _ => {}
        });
        name.update(cx, |f, cx| f.select_all_text(cx));
        if s.describe {
            description.update(cx, |f, cx| f.caret_to_end(cx));
            description.focus(cx);
        } else {
            name.focus(cx);
        }
        let team = s.teams.iter().position(|t| t.0 == s.team).unwrap_or(0);
        let mut v = Form {
            about: s.about,
            name,
            description,
            scroll,
            colour: s.colour,
            parents: s.parents,
            parent: s.parent,
            teams: s.teams,
            team,
            folder: 0,
            layout: s.layout,
            icon: s.icon,
            pictures: FocusHandle::new(),
            favourite: s.favourite,
            taken: s.taken,
            query,
            found: Found::default(),
            book,
            to,
        };
        v.folder = v.folders().iter().position(|f| f.0 == s.folder).unwrap_or(0);
        v.find(cx);
        v
    });
}

/// Where a new project goes: under another, or in a team and one of its
/// folders.
#[derive(Default)]
pub struct In {
    pub under: Option<Id>,
    pub team: Option<Id>,
    pub folder: Option<Id>,
    /// Its description has the keyboard.
    pub describe: bool,
}

pub fn project(v: &mut Main, edit: Option<Id>, into: In, cx: &mut Cx<Main>) {
    if v.read_only() || v.account.is_none() {
        return;
    }
    let world = v.shown();
    let was = edit.as_ref().and_then(|id| world.projects.get(id)).cloned();
    if was.is_none()
        && let Some(why) = acts::no_room_for_project(world, into.team.as_ref())
    {
        v.say(&why, cx);
        return;
    }
    let parents = parents(world, was.as_ref().map(|p| &p.id));
    // (Todoist moves a project into a team and out of it, and from one
    // team to another not at all.)
    let own = was.as_ref().and_then(|p| p.workspace.clone());
    let mut teams = vec![(None, w("None").to_string())];
    teams.extend(world.workspaces_in_order().into_iter().filter(|s| !s.guest() && own.as_ref().is_none_or(|o| *o == s.id)).map(|s| (Some(s.id.clone()), s.name.clone())));
    let describe = into.describe;
    let into = was.as_ref().map_or(into, |p| In { under: p.parent.clone(), team: p.workspace.clone(), folder: p.folder.clone(), describe });
    let parent = parents.iter().position(|p| p.0 == into.under).unwrap_or(0);
    let start = Start { parents, parent, teams, team: into.team, folder: into.folder, describe, ..Start::new(w("New Project"), About::Project(None)) };
    let start = match was {
        Some(p) => Start {
            title: w("Edit Project"),
            name: p.name.clone(),
            description: p.description.clone(),
            colour: colour(&p.color),
            layout: Layout::read(&p.view),
            icon: p.icon.clone(),
            favourite: p.favorite,
            about: About::Project(Some(p)),
            ..start
        },
        None => Start { colour: next_colour(world.projects.values().filter(|p| !p.inbox && !p.archived).map(|p| p.color.as_str())), ..start },
    };
    show(v, start, cx);
}

pub fn section(v: &mut Main, project: &Id, id: Option<Id>, describe: bool, cx: &mut Cx<Main>) {
    if !v.may_change(project) {
        return;
    }
    let world = v.shown();
    let was = id.and_then(|i| world.sections.get(&i)).cloned();
    if was.is_none()
        && let Some(why) = acts::no_room_for_section(world, project)
    {
        v.say(&why, cx);
        return;
    }
    let start = Start {
        name: was.as_ref().map(|s| s.name.clone()).unwrap_or_default(),
        description: was.as_ref().map(|s| s.description.clone()).unwrap_or_default(),
        describe,
        ..Start::new(if was.is_some() { w("Edit Section") } else { w("New Section") }, About::Section(was, project.clone()))
    };
    show(v, start, cx);
}

pub fn label(v: &mut Main, id: Option<Id>, cx: &mut Cx<Main>) {
    if v.read_only() || v.account.is_none() {
        return;
    }
    let world = v.shown();
    let was = id.and_then(|i| world.labels.get(&i)).cloned();
    let start = Start {
        name: was.as_ref().map(|l| l.name.clone()).unwrap_or_default(),
        colour: was.as_ref().map_or_else(|| next_colour(world.labels.values().map(|l| l.color.as_str())), |l| colour(&l.color)),
        favourite: was.as_ref().is_some_and(|l| l.favorite),
        taken: world.labels.values().filter(|l| was.as_ref().is_none_or(|w| w.id != l.id)).map(|l| l.name.to_lowercase()).collect(),
        ..Start::new(if was.is_some() { w("Edit Label") } else { w("New Label") }, About::Label(was))
    };
    show(v, start, cx);
}

/// Another name for a label that isn't one of this account's.
pub fn shared_label(v: &mut Main, name: &str, cx: &mut Cx<Main>) {
    if v.read_only() {
        return;
    }
    show(v, Start { name: name.to_owned(), ..Start::new(w("Rename Shared Label"), About::Shared(name.to_owned())) }, cx);
}

pub fn filter(v: &mut Main, id: Option<Id>, team: Option<Id>, cx: &mut Cx<Main>) {
    if v.read_only() || v.account.is_none() {
        return;
    }
    let world = v.shown();
    let was = id.and_then(|i| world.filters.get(&i)).cloned();
    if was.is_none()
        && let Some(why) = acts::no_room_for_filter(world, team.as_ref())
    {
        v.say(&why, cx);
        return;
    }
    let start = Start {
        name: was.as_ref().map(|f| f.name.clone()).unwrap_or_default(),
        query: was.as_ref().map(|f| f.query.clone()).unwrap_or_default(),
        colour: was.as_ref().map_or_else(|| next_colour(world.filters.values().map(|f| f.color.as_str())), |f| colour(&f.color)),
        favourite: was.as_ref().is_some_and(|f| f.favorite),
        ..Start::new(if was.is_some() { w("Edit Filter") } else { w("New Filter") }, About::Filter(was, team))
    };
    show(v, start, cx);
}

pub fn folder(v: &mut Main, id: Option<Id>, team: Id, cx: &mut Cx<Main>) {
    if v.read_only() || v.account.is_none() {
        return;
    }
    let was = id.and_then(|i| v.shown().folders.get(&i)).cloned();
    let start = Start { name: was.as_ref().map(|f| f.name.clone()).unwrap_or_default(), ..Start::new(if was.is_some() { w("Rename Folder") } else { w("New Folder") }, About::Folder(was, team)) };
    show(v, start, cx);
}

impl Form {
    fn typed(&self, cx: &Cx<Self>) -> String {
        self.name.read(cx).text().trim().to_owned()
    }

    fn taken(&self, cx: &Cx<Self>) -> bool {
        self.taken.contains(&self.typed(cx).to_lowercase())
    }

    fn team(&self) -> Option<&Id> {
        self.teams.get(self.team).and_then(|t| t.0.as_ref())
    }

    /// The folders of the team it is in, and none of them.
    fn folders(&self) -> Vec<(Option<Id>, String)> {
        let Some(team) = self.team() else { return Vec::new() };
        std::iter::once((None, w("None").to_string())).chain(self.book.shown.folders_in(team).into_iter().map(|f| (Some(f.id.clone()), f.name.clone()))).collect()
    }

    /// Runs the query as it is typed.
    fn find(&mut self, cx: &mut Cx<Self>) {
        if !matches!(self.about, About::Filter(..)) {
            return;
        }
        let now = crate::hub::now();
        let query = self.query.read(cx).text().to_owned();
        let context = words::reads(now.clone(), &self.book.shown.user);
        let fault = tickbox_core::filter::fault(&query, &context);
        let (mut n, mut first) = (0, Vec::new());
        if fault.is_none() {
            let mut world = self.book.shown.clone();
            let id: Id = "~typed".into();
            world.filters.insert(id.clone(), Arc::new(Filter { id: id.clone(), query, ..Filter::default() }));
            let mut seen = std::collections::HashSet::new();
            for r in places::lay(&world, &Place::Filter(id), &places::Look::default(), &now).iter().flat_map(|g| &g.rows).filter(|r| seen.insert(r.task.id.clone())) {
                n += 1;
                if n <= 5 {
                    first.push((r.task.p(), crate::markdown::plain(r.task.name())));
                }
            }
        }
        self.found = Found { fault, n, first };
    }

    fn able(&self, cx: &Cx<Self>) -> bool {
        !self.typed(cx).is_empty() && !self.taken(cx) && (!matches!(self.about, About::Filter(..)) || self.found.fault.is_none())
    }

    fn done(&mut self, cx: &mut Cx<Self>) {
        let name = self.typed(cx);
        if !self.able(cx) {
            return;
        }
        let description = self.description.read(cx).text().trim_end().to_owned();
        let was = match &self.about {
            About::Project(Some(p)) => Some(&p.color),
            About::Label(Some(l)) => Some(&l.color),
            About::Filter(Some(f), _) => Some(&f.color),
            _ => None,
        };
        // (Left alone, it stays what it was, known here or not.)
        let color = was.filter(|c| colour(c) == self.colour).cloned().unwrap_or_else(|| words::COLOURS[self.colour].0.to_owned());
        let (workspace, folder) = (self.team().cloned(), self.folders().get(self.folder).and_then(|f| f.0.clone()));
        let parent = self.parents.get(self.parent).and_then(|p| p.0.clone()).filter(|_| workspace.is_none());
        let (step, after) = match &self.about {
            About::Project(was) => {
                let f = ProjectForm { name, description, color, icon: self.icon.clone(), parent, workspace, folder, view: self.layout.word().into(), favorite: self.favourite };
                match was {
                    Some(p) => (edit::change_project(p, &f), After::Step),
                    None => {
                        let (step, id) = edit::add_project(&f);
                        (step, After::Place(Place::Project(id)))
                    }
                }
            }
            About::Section(Some(s), _) => (edit::change_section(s, &name, &description), After::Step),
            About::Section(None, project) => (edit::add_section(project, &name, &description).0, After::Step),
            About::Label(Some(l)) => (edit::change_label(l, &name, &color, self.favourite), After::Step),
            About::Label(None) => (edit::add_label(&name, &color, self.favourite).0, After::Step),
            About::Shared(was) => (if *was == name { edit::Step::new(edit::Did::Label) } else { edit::rename_shared_label(was, &name) }, After::Step),
            About::Filter(was, team) => {
                let f = FilterForm {
                    name,
                    query: self.query.read(cx).text().trim().to_owned(),
                    description: was.as_ref().map(|f| f.description.clone()).unwrap_or_default(),
                    color,
                    favorite: self.favourite,
                    workspace: team.clone(),
                };
                match was {
                    Some(old) => (edit::change_filter(old, &f), After::Step),
                    None => {
                        let (step, id) = edit::add_filter(&f);
                        (step, After::Place(Place::Filter(id)))
                    }
                }
            }
            About::Folder(Some(f), _) => (edit::rename_folder(f, &name), After::Step),
            About::Folder(None, team) => (edit::add_folder(team, &name).0, After::Step),
        };
        self.to.send(Say::Change(step, after));
        cx.close_window();
    }
}

/// A cell of the pictures to choose from.
const CELL: f32 = 24.0;

impl Form {
    fn limits(&self) -> &Limits {
        self.team().and_then(|t| self.book.shown.workspaces.get(t)).map_or(&self.book.shown.limits, |t| &t.limits)
    }

    /// The layouts the plan has, and the one it is in.
    fn layouts(&self) -> Vec<Layout> {
        let l = self.limits();
        Layout::ALL
            .into_iter()
            .filter(|x| *x == self.layout || !matches!(x, Layout::Calendar) && !matches!(x, Layout::Table) || *x == Layout::Calendar && l.calendar || *x == Layout::Table && l.table)
            .collect()
    }

    /// What the query finds, or where it stops making sense.
    fn results(&self, typed: bool) -> Element {
        if !typed {
            return panel::note(w("Words such as today, overdue, p1, #project and @label, with & for “and”, | for “or” and ! for “not”."), false);
        }
        if let Some(f) = &self.found.fault {
            return panel::note(words::fault(f), true);
        }
        let mut col = div()
            .flex()
            .flex_col()
            .child(panel::note(if self.found.n == 0 { w("No tasks match it now.").to_string() } else { words::count(self.found.n, "1 task matches:", "{n} tasks match:") }, false));
        for (p1, title) in &self.found.first {
            let (p1, title) = (*p1, title.clone());
            let key = olo_kit::style::key((p1, &title));
            col = col.child(
                olo_kit::canvas(move |g, b| {
                    use olo_kit::style;
                    let p = theme::palette();
                    marks::check(g, olo_kit::point(b.left() + px(7.0), b.center().y), 12.0, p1, false, p.panel_background, &p);
                    let at =
                        style::label_fit(g, b.left() + px(20.0), b.center().y, style::Align::Left, title.clone(), style::DETAIL_SIZE, marks::plain(), style::c(p.panel_text), b.size.width - px(20.0));
                    g.agent(olo_kit::agent::Node::label(title.clone(), at));
                })
                .paint_key(key)
                .w_full()
                .h(px(18.0)),
            );
        }
        col.into_element()
    }

    /// The pictures, the plain dot first, the chosen one framed.
    fn icons(&self, room: f32, cx: &mut Cx<Self>) -> Element {
        use olo_kit::{style, widgets::control};
        let across = ((room - labels()) / CELL).floor().max(1.0);
        let (may, color) = (self.limits().icons, words::COLOURS[self.colour].0);
        let row = across as isize;
        let mut grid =
            div().relative().w(px(across * CELL)).flex().flex_row().flex_wrap().track_focus(&self.pictures).tab_stop().on_key_down(cx.listener(move |v: &mut Form, e: &KeyDownEvent, cx| {
                let by = match e.keystroke.key.as_str() {
                    "left" => -1,
                    "right" => 1,
                    "up" => -row,
                    "down" => row,
                    _ => return,
                };
                let all: Vec<Option<&'static str>> = std::iter::once(None).chain(crate::signs::all().map(Some)).collect();
                let at = all.iter().position(|n| *n == v.icon.as_deref()).unwrap_or(0) as isize + by;
                if let Some(n) = usize::try_from(at).ok().and_then(|i| all.get(i)).filter(|_| v.limits().icons) {
                    cx.send(Msg::Icon(*n));
                }
                cx.stop_propagation();
            }));
        let lit = self.pictures.is_focused(cx);
        for name in std::iter::once(None).chain(crate::signs::all().map(Some)) {
            let on = self.icon.as_deref() == name;
            let said = name.map_or_else(|| w("No Icon"), crate::signs::said);
            let cell = control(format!("icon-{}", name.unwrap_or("none")), CELL, CELL, move |g, b, s| {
                let p = theme::palette();
                let b = style::snap(g, b);
                let mut ground = p.panel_background;
                if on {
                    ground = style::selection_ground(&p, ground, true);
                } else if s.hovered && s.enabled {
                    ground = style::hovered_ground(&p, ground);
                }
                if on || s.hovered && s.enabled {
                    style::fill_rect(g, b, style::c(ground));
                }
                if on && lit {
                    style::frame_rect(g, b, style::c(p.control_highlight));
                }
                let r = style::snap_centred(g, b.center(), 16.0, 16.0);
                let ink = marks::colour(color, ground);
                match name {
                    Some(n) => _ = crate::signs::paint(g, r, n, style::c(ink), ground),
                    None => marks::big_dot(g, r, ink, &p),
                }
            })
            .look((on, lit, color))
            .enabled(may || name.is_none())
            .tip(said.clone())
            .agent("RadioButton", said, None)
            .on_click(cx.msg_with(move |_: &olo_kit::ClickEvent| Msg::Icon(name)));
            grid = grid.child(cell);
        }
        div().w_full().flex().flex_row().child(div().w(px(labels())).flex_shrink_0().h(px(CELL)).flex().items_center().child(StringView::new(w("Icon:")))).child(grid).into_element()
    }
}

impl View for Form {
    type Message = Msg;

    fn message(&mut self, message: Msg, cx: &mut Cx<Self>) {
        match message {
            Msg::Colour(i) => self.colour = i,
            Msg::Parent(i) => self.parent = i,
            Msg::Team(i) => (self.team, self.folder) = (i, 0),
            Msg::Folder(i) => self.folder = i,
            Msg::Icon(i) => self.icon = i.map(str::to_owned),
            Msg::Layout(i) => self.layout = self.layouts().get(i).copied().unwrap_or(Layout::List),
            Msg::Favourite(on) => self.favourite = on,
            Msg::Typed => {}
        }
        cx.invalidate();
    }

    fn command(&mut self, command: &str, cx: &mut Cx<Self>) -> bool {
        let (name, rest) = command.split_once(':').unwrap_or((command, ""));
        match name {
            "name" => {
                let rest = rest.to_owned();
                self.name.update(cx, |f, cx| f.set_text(rest, cx));
            }
            "query" => {
                let rest = rest.to_owned();
                self.query.update(cx, |f, cx| f.set_text(rest, cx));
                self.find(cx);
            }
            "icon" if rest.is_empty() || crate::signs::known(rest) => self.icon = (!rest.is_empty()).then(|| rest.to_owned()),
            "colour" if !rest.is_empty() => self.colour = colour(rest),
            "done" => self.done(cx),
            "close" => cx.close_window(),
            _ => return false,
        }
        cx.invalidate();
        true
    }

    fn window_activated(&mut self, active: bool, cx: &mut Cx<Self>) {
        if active {
            panel::catch_up(&self.name, cx);
        }
    }

    fn body(&mut self, cx: &mut Cx<Self>) -> Element {
        let p = theme::palette();
        let room = wide() - 2.0 * m::WINDOW_INSET;
        let taken = self.taken(cx);
        let mut col = panel::form(cx).child(TextControl::new(cx, &self.name).label(w("Name:")).divider(labels()).error(taken));
        if taken {
            col = col.child(div().pl(px(labels())).child(panel::note(say!("You have a label “{}” already.", self.typed(cx)), true)));
        }
        if let About::Filter(..) = self.about {
            let typed = !self.query.read(cx).text().trim().is_empty();
            let wrong = typed && self.found.fault.is_some();
            col = col.child(TextControl::new(cx, &self.query).label(w("Query:")).divider(labels()).error(wrong)).child(div().pl(px(labels())).child(self.results(typed)));
        }
        if self.about.described() {
            // (In a scroll view, its frame the keyboard's while it has it;
            // a click under the words puts the cursor at their end.)
            let focused = self.description.is_focused(cx);
            let field = div().min_h(px(HIGH - 4.0)).flex().flex_col().px(px(m::TEXT_INSET)).py(px(3.0)).child(&self.description).child(div().flex_1().on_mouse_down(
                MouseButton::Left,
                cx.listener(|v: &mut Form, _: &MouseDownEvent, cx| {
                    v.description.focus(cx);
                    v.description.update(cx, |f, cx| f.caret_to_end(cx));
                }),
            ));
            col = col.child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .child(div().w(px(labels())).flex_shrink_0().h(px(m::CONTROL_HEIGHT)).flex().items_center().child(StringView::new(w("Description:"))))
                    // (Its frame shows the keyboard.)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h(px(HIGH))
                            .on_focus_changed(cx.listener(|_: &mut Form, _: &bool, cx| cx.invalidate()))
                            .child(ScrollView::new(&self.scroll).auto_hide(true).focused(focused).background(p.document_background).child(field)),
                    ),
            );
        }
        if self.about.coloured() {
            let names: Vec<SharedString> = (0..20).map(words::colour_name).collect();
            let swatches = words::COLOURS.iter().enumerate().map(|(i, c)| Some((marks::colour(c.0, p.menu_background), words::colour_name(i)))).collect();
            col = col.child(MenuField::new("colour", names, self.colour).label(w("Colour:")).divider(labels()).width(room).swatches(swatches).on_change(cx.msg_with(|i: &usize| Msg::Colour(*i))));
        }
        if matches!(self.about, About::Project(_)) {
            if self.limits().icons || self.icon.is_some() {
                col = col.child(self.icons(room, cx));
            }
            let names = |all: &[(Option<Id>, String)]| -> Vec<SharedString> { all.iter().map(|p| p.1.clone().into()).collect() };
            if self.teams.len() > 1 {
                col = col.child(MenuField::new("team", names(&self.teams), self.team).label(w("Team:")).divider(labels()).width(room).on_change(cx.msg_with(|i: &usize| Msg::Team(*i))));
            }
            col = col.child(if self.team().is_some() {
                MenuField::new("folder", names(&self.folders()), self.folder).label(w("Folder:")).divider(labels()).width(room).on_change(cx.msg_with(|i: &usize| Msg::Folder(*i)))
            } else {
                MenuField::new("parent", names(&self.parents), self.parent).label(w("Under:")).divider(labels()).width(room).on_change(cx.msg_with(|i: &usize| Msg::Parent(*i)))
            });
            let layouts = self.layouts();
            let at = layouts.iter().position(|l| *l == self.layout).unwrap_or(0);
            let names = layouts.iter().map(|l| crate::display::layout_name(*l)).collect();
            col = col.child(MenuField::new("layout", names, at).label(w("Layout:")).divider(labels()).width(room).on_change(cx.msg_with(|i: &usize| Msg::Layout(*i))));
        }
        if self.about.coloured() {
            col = col.child(div().pl(px(labels())).child(CheckBox::new(w("Favourite"), self.favourite).on_toggle(cx.msg_with(|on: &bool| Msg::Favourite(*on)))));
        }
        let verb = match &self.about {
            About::Project(None) => w("Make Project"),
            About::Section(None, _) => w("Make Section"),
            About::Label(None) => w("Make Label"),
            About::Filter(None, _) => w("Make Filter"),
            About::Folder(None, _) => w("Make Folder"),
            _ => w("Save"),
        };
        let able = self.able(cx);
        col.child(panel::buttons(verb, able, cx, |_: &mut Form, cx| cx.close_window(), |v: &mut Form, cx| v.done(cx))).into_element()
    }
}
