//! Templates: Todoist's and this person's own, with what each one holds.
//! A new project is made from one, or its tasks go into a project there
//! is. And the form that keeps a project as a template.

use std::sync::Arc;

use olo_kit::{
    Bounds, Child, ClickEvent, Cx, Element, InteractiveElement as _, IntoElement as _, KeyDownEvent, Messenger, MouseButton, MouseDownEvent, MouseMoveEvent, Painter, ParentElement as _, Pixels,
    ScrollHandle, SharedString, Styled as _, View, WindowOptions, agent, div, metrics as m, open_window, point, px, size, style, theme,
    widgets::{Button, CheckBox, MenuField, ScrollView, SegmentedControl, StringView, TextControl, TextField, TextFieldEvent, open_alert, text_field},
};
use tickbox_core::{
    Id,
    sync::Failure,
    web::{self, Inside, Template},
    when::fold,
};

use crate::{
    files,
    hub::hub,
    list, marks, panel, say,
    win::{Main, Msg as Say},
    words::{count, w},
};

const SIZE: (f32, f32) = (680.0, 460.0);
const LEFT: f32 = 270.0;
const ROW: f32 = 44.0;
const LINE: f32 = 22.0;

pub enum Msg {
    Own(usize),
    All(u32, Result<Vec<Template>, String>),
    Slow(u32),
    Typed,
    Choose(usize),
    Inside(String, Result<Inside, String>),
    Into(usize),
    Use,
    Add,
    Delete,
    Gone(Result<(), String>),
    Used(Result<Option<Id>, String>),
    Added(Result<(), String>),
}

pub struct Templates {
    field: Child<TextField>,
    own: bool,
    all: Vec<Template>,
    shown: Vec<Template>,
    /// The one chosen, by its ID.
    on: Option<String>,
    inside: Option<(String, Result<Inside, String>)>,
    lines: Vec<(bool, usize, String)>,
    run: u32,
    busy: bool,
    slow: bool,
    /// One is being used, kept or deleted.
    doing: bool,
    trouble: Option<String>,
    hover: Option<usize>,
    /// The project that was open, which one can be added to.
    project: Option<(Id, String)>,
    /// Where a new project goes: a team, or none.
    teams: Vec<(Option<Id>, SharedString)>,
    team: usize,
    scroll: ScrollHandle,
    right: ScrollHandle,
    to: Messenger<Say>,
}

pub fn open(v: &mut Main, cx: &mut Cx<Main>) {
    if v.account.is_none() || v.raised("templates") {
        return;
    }
    let world = v.shown();
    let project = v.project().filter(|p| v.may_change(p)).and_then(|p| marks::project_of(world, &p).map(|n| (p, n.0)));
    let mut teams = vec![(None, w("My Projects"))];
    teams.extend(world.workspaces_in_order().into_iter().filter(|t| !t.guest()).map(|t| (Some(t.id.clone()), t.name.clone().into())));
    let to = cx.messenger();
    let window = open_window(WindowOptions::new(w("Templates"), SIZE.0, SIZE.1).min_size(480.0, 300.0).keep_size("templates").child(), move |cx| {
        let field = text_field(cx, |f| f.name(w("Find")).hint(w("Find")).pass_empty_up_down());
        cx.subscribe(&field, |_: &mut Templates, e: &TextFieldEvent, cx| {
            if matches!(e, TextFieldEvent::Changed) {
                cx.send(Msg::Typed);
            }
        });
        field.focus(cx);
        let mut v = Templates {
            field,
            own: false,
            all: Vec::new(),
            shown: Vec::new(),
            on: None,
            inside: None,
            lines: Vec::new(),
            run: 0,
            busy: false,
            slow: false,
            doing: false,
            trouble: None,
            hover: None,
            project,
            teams,
            team: 0,
            scroll: ScrollHandle::new(),
            right: ScrollHandle::new(),
            to,
        };
        v.ask(cx);
        v
    });
    v.keep_window("templates", move || olo_kit::raise(Some(&window)));
}

fn locale() -> String {
    hub().book().shown.user.lang.clone()
}

impl Templates {
    fn ask(&mut self, cx: &mut Cx<Self>) {
        self.run += 1;
        (self.busy, self.slow, self.trouble) = (true, false, None);
        let (run, own) = (self.run, self.own);
        cx.after(std::time::Duration::from_millis(500), Msg::Slow(run));
        cx.work(move || crate::hub::ask(|_, api| web::templates(api, own, "", &locale()).map_err(Failure::Net)).map_err(|e| list::trouble(&e)), move |r| Msg::All(run, r));
    }

    fn chosen(&self) -> Option<&Template> {
        self.shown.iter().find(|t| Some(&t.id) == self.on.as_ref())
    }

    fn at(&self) -> Option<usize> {
        self.shown.iter().position(|t| Some(&t.id) == self.on.as_ref())
    }

    fn find(&mut self, cx: &mut Cx<Self>) {
        let sought = fold(self.field.read(cx).text().trim());
        self.shown = self.all.iter().filter(|t| sought.is_empty() || fold(&t.name).contains(&sought) || fold(&t.about).contains(&sought)).cloned().collect();
        if self.at().is_none() {
            self.on = None;
            self.choose(0, cx);
        }
        cx.invalidate();
    }

    fn choose(&mut self, i: usize, cx: &mut Cx<Self>) {
        let Some(t) = self.shown.get(i).cloned() else {
            (self.on, self.inside) = (None, None);
            self.lines.clear();
            return;
        };
        self.scroll.reveal_span(px(i as f32 * ROW), px((i + 1) as f32 * ROW));
        cx.invalidate();
        if self.on.as_ref() == Some(&t.id) {
            return;
        }
        (self.on, self.inside) = (Some(t.id.clone()), None);
        self.lines.clear();
        self.right.set_offset(cx, point(px(0.0), px(0.0)));
        let (id, team) = (t.id.clone(), t.team);
        cx.work(move || crate::hub::ask(|_, api| web::inside(api, &t.id, team, &locale()).map_err(Failure::Net)).map_err(|e| list::trouble(&e)), move |r| Msg::Inside(id, r));
    }

    fn may(&self) -> bool {
        self.on.is_some() && !self.doing && !hub().read_only() && hub().book().shown.limits.templates
    }

    fn rows(&self, g: &mut Painter, b: Bounds<Pixels>) {
        olo_kit::review::own_grid(g, b);
        let p = theme::palette();
        for (i, t) in self.shown.iter().enumerate() {
            let r = Bounds { origin: point(b.left(), b.top() + px(ROW * i as f32)), size: size(b.size.width, px(ROW)) };
            let on = Some(&t.id) == self.on.as_ref();
            let mut ground = p.document_background;
            if on {
                ground = style::selection_ground(&p, ground, true);
            } else if self.hover == Some(i) {
                ground = style::hovered_ground(&p, ground);
            }
            if on || self.hover == Some(i) {
                style::fill_rect(g, style::snap(g, r), style::c(ground));
            }
            let ink = if on { style::selection_text(&p, p.document_text, true) } else { p.document_text };
            let quiet = if on { style::c(ink) } else { style::secondary_text(&p) };
            let (x, room) = (r.left() + px(10.0), r.size.width - px(20.0));
            let about = crate::markdown::plain(&t.about.replace('\n', " "));
            let cy = if about.is_empty() { r.center().y } else { r.top() + px(15.0) };
            style::label_fit(g, x, cy, style::Align::Left, t.name.clone(), style::PLAIN_SIZE, marks::plain(), style::c(ink), room);
            if !about.is_empty() {
                style::label_fit(g, x, r.top() + px(32.0), style::Align::Left, about.clone(), style::DETAIL_SIZE, marks::plain(), quiet, room);
            }
            g.agent(agent::Node {
                role: "ListItem",
                name: Some(t.name.clone().into()),
                value: (!about.is_empty()).then(|| about.into()),
                bounds: r,
                enabled: true,
                clickable: true,
                selected: Some(on),
                ..Default::default()
            });
        }
    }

    /// What the chosen one holds: its sections and their tasks.
    fn outline(&self, g: &mut Painter, b: Bounds<Pixels>) {
        let p = theme::palette();
        for (i, (section, depth, name)) in self.lines.iter().enumerate() {
            let r = Bounds { origin: point(b.left(), b.top() + px(LINE * i as f32)), size: size(b.size.width, px(LINE)) };
            let cy = r.center().y;
            let mut x = r.left() + px(10.0 + 16.0 * *depth as f32);
            if !section {
                marks::check(g, point(x + px(6.0), cy), 12.0, 4, false, p.document_background, &p);
                x += px(20.0);
            }
            style::label_fit(g, x, cy, style::Align::Left, name.clone(), style::PLAIN_SIZE, if *section { marks::bold() } else { marks::plain() }, style::c(p.document_text), r.right() - px(10.0) - x);
            g.agent(agent::Node { role: if *section { "Heading" } else { "ListItem" }, name: Some(name.clone().into()), bounds: r, enabled: true, ..Default::default() });
        }
    }

    fn step(&mut self, by: isize, cx: &mut Cx<Self>) {
        let to = self.at().map_or(0, |i| i.saturating_add_signed(by)).min(self.shown.len().saturating_sub(1));
        self.choose(to, cx);
    }

    fn use_it(&mut self, cx: &mut Cx<Self>) {
        let Some(t) = self.on.clone().filter(|_| self.may()) else { return };
        (self.doing, self.trouble) = (true, None);
        let team = self.teams.get(self.team).and_then(|t| t.0.clone());
        cx.work(move || crate::hub::ask(|_, api| web::use_template(api, &t, team.as_deref(), &locale()).map_err(Failure::Net)).map_err(|e| list::trouble(&e)), Msg::Used);
    }

    fn add(&mut self, cx: &mut Cx<Self>) {
        let Some((t, (p, _))) = self.on.clone().zip(self.project.clone()).filter(|_| self.may()) else { return };
        (self.doing, self.trouble) = (true, None);
        cx.work(move || crate::hub::ask(|_, api| web::add_template(api, &t, &p, &locale()).map_err(Failure::Net)).map_err(|e| list::trouble(&e)), Msg::Added);
    }

    fn delete(&mut self, cx: &mut Cx<Self>) {
        let Some(t) = self.chosen().filter(|t| t.own && t.can_edit && self.may()).cloned() else { return };
        let me = cx.messenger();
        let what = say!("Delete the template “{}”? This can't be undone. Projects made from it stay.", t.name);
        open_alert(cx, &w("Delete Template"), "warning", &what, &[&w("Cancel"), &w("Delete")], move |c, _| {
            if *c == Some(1) {
                me.send(Msg::Delete);
            }
        });
    }
}

impl View for Templates {
    type Message = Msg;

    fn message(&mut self, message: Msg, cx: &mut Cx<Self>) {
        match message {
            Msg::Own(i) => {
                if self.own != (i == 1) {
                    self.own = i == 1;
                    self.all.clear();
                    self.find(cx);
                    self.ask(cx);
                }
            }
            Msg::All(run, r) if run == self.run => {
                self.busy = false;
                match r {
                    Ok(all) => {
                        self.all = all;
                        self.find(cx);
                    }
                    Err(why) => self.trouble = Some(why),
                }
            }
            Msg::Slow(run) if run == self.run => self.slow = true,
            Msg::All(..) | Msg::Slow(_) => {}
            Msg::Typed => self.find(cx),
            Msg::Choose(i) => self.choose(i, cx),
            Msg::Inside(id, r) => {
                if self.on.as_ref() == Some(&id) {
                    self.lines.clear();
                    for (name, tasks) in r.iter().flat_map(|i| &i.sections) {
                        if !name.is_empty() {
                            self.lines.push((true, 0, name.clone()));
                        }
                        self.lines.extend(tasks.iter().map(|(depth, t)| (false, *depth, crate::markdown::plain(t))));
                    }
                    self.inside = Some((id, r));
                }
            }
            Msg::Into(i) => self.team = i,
            Msg::Use => self.use_it(cx),
            Msg::Add => self.add(cx),
            Msg::Delete => {
                let Some(t) = self.on.clone() else { return };
                self.doing = true;
                cx.work(move || crate::hub::ask(|_, api| web::delete_template(api, &t).map_err(Failure::Net)).map_err(|e| list::trouble(&e)), Msg::Gone);
            }
            Msg::Gone(r) => {
                self.doing = false;
                match r {
                    Ok(()) => self.ask(cx),
                    Err(why) => self.trouble = Some(why),
                }
            }
            Msg::Used(Ok(id)) => {
                self.to.send(Say::Files(files::Msg::Imported(Ok(id))));
                cx.close_window();
            }
            Msg::Added(Ok(())) => {
                self.to.send(Say::Files(files::Msg::Imported(Ok(None))));
                cx.close_window();
            }
            Msg::Used(Err(why)) | Msg::Added(Err(why)) => (self.doing, self.trouble) = (false, Some(why)),
        }
        cx.invalidate();
    }

    fn command(&mut self, command: &str, cx: &mut Cx<Self>) -> bool {
        match command.split_once(':').unwrap_or((command, "")) {
            ("close", _) => cx.close_window(),
            ("yours", _) => cx.send(Msg::Own(1)),
            ("todoist", _) => cx.send(Msg::Own(0)),
            ("find", t) => {
                let t = t.to_owned();
                self.field.update(cx, |f, cx| f.set_text(t, cx));
                self.find(cx);
            }
            ("choose", n) => cx.send(Msg::Choose(n.parse().unwrap_or(0))),
            ("use", _) => self.use_it(cx),
            ("add", _) => self.add(cx),
            ("delete", _) => self.delete(cx),
            _ => return false,
        }
        true
    }

    fn body(&mut self, cx: &mut Cx<Self>) -> Element {
        let p = theme::palette();
        let n = self.shown.len();
        let area = self.scroll.clone();
        let row_at = move |y: Pixels| usize::try_from((f32::from(y - area.bounds().top() - area.offset().y) / ROW).floor() as i32).ok();
        let over = row_at.clone();
        let list: Element = if n == 0 {
            let said = match &self.trouble {
                Some(t) => t.clone(),
                None if self.busy && self.slow => w("Asking Todoist…").into(),
                None if self.busy => String::new(),
                None if !self.all.is_empty() => w("Nothing found.").into(),
                None if self.own => w("No templates of your own. Save as Template… in a project's menu makes one.").into(),
                None => w("Todoist sent no templates.").into(),
            };
            let mut col = div().size_full().p(px(m::WINDOW_INSET)).flex().flex_col().items_center().justify_center().gap(px(m::STACK)).child(StringView::new(said).dim(true).wrap(true).centred(true));
            if self.trouble.is_some() && !self.busy {
                col = col.child(Button::new(w("Try Again")).id("again").small().on_click(cx.listener(|v: &mut Self, _: &ClickEvent, cx| v.ask(cx))));
            }
            col.into_element()
        } else {
            let rows = olo_kit::view_canvas::<Self>(|v, g, b| v.rows(g, b)).key_by::<Self>(|v| style::key((v.shown.iter().map(|t| &t.id).collect::<Vec<_>>(), &v.on, v.hover)));
            ScrollView::new(&self.scroll).auto_hide(true).background(p.document_background).child(div().relative().w_full().h(px(n as f32 * ROW)).child(rows.absolute().inset_0())).into_element()
        };
        let left = div()
            .w(px(LEFT))
            .flex_shrink_0()
            .h_full()
            .flex()
            .flex_col()
            .gap(px(m::STACK))
            .child(SegmentedControl::new("whose", [w("Todoist's"), w("Yours")], self.own as usize).width(LEFT).on_choose(cx.msg_with(|i: &usize| Msg::Own(*i))))
            .child(TextControl::new(cx, &self.field))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .on_mouse_move(cx.listener(move |v: &mut Self, e: &MouseMoveEvent, cx| {
                        let at = over(e.position.y).filter(|i| *i < v.shown.len());
                        if v.hover != at {
                            v.hover = at;
                            cx.invalidate();
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |v: &mut Self, e: &MouseDownEvent, cx| {
                            if let Some(i) = row_at(e.position.y).filter(|i| *i < v.shown.len()) {
                                v.choose(i, cx);
                            }
                        }),
                    )
                    .child(list),
            );
        let mut right = div().flex_1().min_w_0().h_full().flex().flex_col().gap(px(m::STACK));
        if let Some(t) = self.chosen().cloned() {
            right = right.child(StringView::new(t.name.clone()).bold(true).cut(true));
            let mut about: Vec<String> = Vec::new();
            if let Some((_, Ok(i))) = &self.inside {
                about.push(count(i.tasks, "1 task", "{n} tasks"));
                let sections = i.sections.iter().filter(|s| !s.0.is_empty()).count();
                if sections > 0 {
                    about.push(count(sections, "1 section", "{n} sections"));
                }
            }
            if !t.by.is_empty() {
                about.push(say!("by {}", t.by));
            }
            right = right.child(StringView::new(about.join(", ")).small(true).dim(true).cut(true));
            let high = self.lines.len() as f32 * LINE + 8.0;
            let lines = olo_kit::view_canvas::<Self>(|v, g, b| v.outline(g, b)).key_by::<Self>(|v| style::key((&v.lines, 1)));
            let held: Element = match &self.inside {
                Some((_, Err(why))) => div().p(px(m::STACK)).child(StringView::new(why.clone()).dim(true).wrap(true)).into_element(),
                _ => div().relative().w_full().h(px(high)).child(lines.absolute().top(px(4.0)).left(px(0.0)).right(px(0.0)).bottom(px(0.0))).into_element(),
            };
            right = right.child(div().flex_1().min_h_0().child(ScrollView::new(&self.right).auto_hide(true).background(p.document_background).child(held)));
            if self.teams.len() > 1 {
                right = right.child(MenuField::new("team", self.teams.iter().map(|t| t.1.clone()).collect(), self.team).label(w("New project in:")).on_change(cx.msg_with(|i: &usize| Msg::Into(*i))));
            }
        }
        if n > 0
            && let Some(t) = &self.trouble
        {
            right = right.child(panel::note(t.clone(), true));
        }
        let may = self.may();
        let mut foot = div().flex().flex_row().flex_wrap().justify_end().gap(px(m::STACK));
        if self.chosen().is_some_and(|t| t.own && t.can_edit) {
            foot = foot.child(Button::new(w("Delete…")).id("delete").enabled(may).on_click(cx.listener(|v: &mut Self, _: &ClickEvent, cx| v.delete(cx))));
            foot = foot.child(div().flex_1());
        }
        if let Some((_, name)) = &self.project {
            foot = foot.child(Button::new(say!("Add to {}", name)).id("add").enabled(may).on_click(cx.msg_with(|_: &ClickEvent| Msg::Add)));
        }
        foot = foot.child(Button::new(w("New Project")).id("use").default(true).enabled(may).on_click(cx.msg_with(|_: &ClickEvent| Msg::Use)));
        div()
            .size_full()
            .p(px(m::WINDOW_INSET))
            .flex()
            .flex_row()
            .gap(px(m::WINDOW_INSET))
            .capture_key_down(cx.listener(|v: &mut Self, e: &KeyDownEvent, cx| {
                match e.keystroke.key.as_str() {
                    "up" => v.step(-1, cx),
                    "down" => v.step(1, cx),
                    "escape" => cx.close_window(),
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .child(left)
            .child(right.child(foot))
            .into_element()
    }
}

/// The form that keeps a project as a template.
pub enum SaveMsg {
    Typed,
    Team(bool),
    Save,
    Kept(Result<(), String>),
}

pub struct Save {
    project: Arc<tickbox_core::model::Project>,
    name: Child<TextField>,
    about: Child<TextField>,
    team: bool,
    busy: bool,
    trouble: Option<String>,
}

pub fn save(v: &mut Main, id: &Id, _: &mut Cx<Main>) {
    let Some(p) = v.shown().projects.get(id).cloned().filter(|_| !v.read_only()) else { return };
    let team = p.workspace.is_some();
    panel::open(&mut v.picker, w("Save as Template"), 400.0, move |cx| {
        let name = text_field(cx, |f| f.name(w("Name")).max_len(120).with_text(p.name.clone()));
        let about = text_field(cx, |f| f.name(w("Description")).max_len(1024));
        for f in [&name, &about] {
            cx.subscribe(f, |_: &mut Save, e: &TextFieldEvent, cx| match e {
                TextFieldEvent::Entered => cx.send(SaveMsg::Save),
                TextFieldEvent::Changed => cx.send(SaveMsg::Typed),
                _ => {}
            });
        }
        name.focus(cx);
        Save { project: p, name, about, team, busy: false, trouble: None }
    });
}

impl View for Save {
    type Message = SaveMsg;

    fn message(&mut self, message: SaveMsg, cx: &mut Cx<Self>) {
        match message {
            SaveMsg::Typed => {}
            SaveMsg::Team(on) => self.team = on,
            SaveMsg::Save => {
                let (name, about) = (self.name.read(cx).text().trim().to_owned(), self.about.read(cx).text().trim().to_owned());
                if name.is_empty() || self.busy {
                    return;
                }
                (self.busy, self.trouble) = (true, None);
                let (p, team) = (self.project.clone(), self.team);
                cx.work(move || crate::hub::ask(|_, api| web::save_template(api, &p.id, &name, &about, &p.color, team).map_err(Failure::Net)).map_err(|e| list::trouble(&e)), SaveMsg::Kept);
            }
            SaveMsg::Kept(Ok(())) => cx.close_window(),
            SaveMsg::Kept(Err(why)) => (self.busy, self.trouble) = (false, Some(why)),
        }
        cx.invalidate();
    }

    fn command(&mut self, command: &str, cx: &mut Cx<Self>) -> bool {
        match command {
            "close" => cx.close_window(),
            "save" => cx.send(SaveMsg::Save),
            _ => return false,
        }
        true
    }

    fn body(&mut self, cx: &mut Cx<Self>) -> Element {
        let wide = panel::labels(80.0, &[w("Name:"), w("Description:")]);
        let line = |label: SharedString, field: &Child<TextField>, cx: &mut Cx<Self>| {
            div().flex().flex_row().items_center().child(div().w(px(wide)).flex_shrink_0().child(StringView::new(label))).child(div().flex_1().min_w_0().child(TextControl::new(cx, field)))
        };
        let ready = !self.busy && !self.name.read(cx).text().trim().is_empty();
        let mut col = panel::form(cx).child(line(w("Name:"), &self.name, cx)).child(line(w("Description:"), &self.about, cx));
        if self.project.workspace.is_some() {
            col = col.child(div().pl(px(wide)).child(CheckBox::new(w("Everybody in the team can use it"), self.team).on_toggle(cx.msg_with(|on: &bool| SaveMsg::Team(*on)))));
        }
        if let Some(t) = &self.trouble {
            col = col.child(panel::note(t.clone(), true));
        }
        col.child(panel::buttons(w("Save"), ready, cx, |_, cx| cx.close_window(), |_, cx| cx.send(SaveMsg::Save))).into_element()
    }
}
