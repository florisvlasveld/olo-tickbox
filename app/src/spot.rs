//! A task's reminders at a place: those it has, and a new one by a search
//! for the place. Phones ring for them; this computer doesn't know where
//! it is.

use std::sync::Arc;

use olo_kit::{
    Child, ClickEvent, Cx, Element, IntoElement as _, Messenger, ParentElement as _, SharedString, Styled as _, View, div, metrics as m, px, style, theme,
    widgets::{Button, MenuField, StringView, TextControl, TextField, TextFieldEvent, control, text_field},
};
use tickbox_core::{
    Book, Id,
    model::{Remind, Spot},
    spots::{self, Found},
};

use crate::{
    acts::Act,
    hub::{Ear, Told, hub, now},
    marks::{self, Mark},
    panel, say,
    view::tool_for,
    win::{Main, Msg as Say},
    words::{self, w},
};

const WIDE: f32 = 380.0;
const ROW: f32 = 36.0;
const LABELS: f32 = 72.0;

fn labels() -> f32 {
    panel::labels(LABELS, &[w("Place:"), w("Remind:")])
}

pub enum Msg {
    Told(Told),
    Find,
    Found(u32, Result<Vec<Found>, String>),
    Leaving(bool),
    Take(usize),
    Drop(Id),
}

pub struct Spots {
    book: Arc<Book>,
    task: Id,
    field: Child<TextField>,
    leaving: bool,
    /// The search that runs, or ran last.
    run: u32,
    busy: bool,
    found: Option<Vec<Found>>,
    trouble: Option<String>,
    to: Messenger<Say>,
    _ear: Ear,
}

pub fn open(v: &mut Main, task: Id, cx: &mut Cx<Main>) {
    let (to, book) = (cx.messenger(), v.book.clone());
    panel::open(&mut v.picker, w("Location"), WIDE + labels() - LABELS, move |cx| {
        let field = text_field(cx, |f| f.name(w("Place")).hint(w("A street, a shop, a station")).max_len(200));
        cx.subscribe(&field, |_: &mut Spots, e: &TextFieldEvent, cx| match e {
            TextFieldEvent::Entered => cx.send(Msg::Find),
            TextFieldEvent::Changed => cx.invalidate(),
            _ => {}
        });
        field.focus(cx);
        let me = cx.messenger();
        let ear = hub().listen(move |t| _ = me.send(Msg::Told(t)));
        Spots { book, task, field, leaving: false, run: 0, busy: false, found: None, trouble: None, to, _ear: ear }
    });
}

impl Spots {
    /// What there is to choose from: what was found, or before a search
    /// the places the account has used.
    fn rows(&self) -> Vec<Found> {
        if let Some(f) = &self.found {
            return f.clone();
        }
        let mut used: Vec<Found> = self.book.shown.spots.values().map(|s| Found { spot: (**s).clone(), name: s.name.clone(), about: String::new() }).collect();
        used.sort_by_key(|f| tickbox_core::when::fold(&f.name));
        used.dedup_by(|a, b| a.name == b.name);
        used.truncate(8);
        used
    }

    fn find(&mut self, cx: &mut Cx<Self>) {
        let text = self.field.read(cx).text().trim().to_owned();
        if text.is_empty() {
            (self.found, self.trouble) = (None, None);
            return;
        }
        self.run += 1;
        (self.busy, self.trouble) = (true, None);
        let run = self.run;
        let lang = self.book.shown.user.lang.clone();
        cx.work(move || spots::find(&text, &lang).map_err(|_| w("The search for places didn't answer.").to_string()), move |r| Msg::Found(run, r));
    }

    fn take(&mut self, i: usize) {
        let Some(f) = self.rows().get(i).cloned() else { return };
        let spot = Spot { leaving: self.leaving, ..f.spot };
        self.to.send(Say::Act(vec![self.book.now(&self.task)], Act::Remind(Remind::Place(spot))));
    }
}

impl View for Spots {
    type Message = Msg;

    fn message(&mut self, message: Msg, cx: &mut Cx<Self>) {
        match message {
            Msg::Told(Told::Book(b)) => {
                self.book = b;
                if !self.book.shown.tasks.contains_key(&self.book.now(&self.task)) {
                    cx.close_window();
                }
            }
            Msg::Told(_) => {}
            Msg::Find => self.find(cx),
            Msg::Found(run, r) if run == self.run => {
                self.busy = false;
                match r {
                    Ok(f) => self.found = Some(f),
                    Err(why) => self.trouble = Some(why),
                }
            }
            Msg::Found(..) => {}
            Msg::Leaving(on) => self.leaving = on,
            Msg::Take(i) => self.take(i),
            Msg::Drop(id) => _ = self.to.send(Say::Act(vec![self.book.now(&self.task)], Act::DropReminder(id))),
        }
        cx.invalidate();
    }

    fn command(&mut self, command: &str, cx: &mut Cx<Self>) -> bool {
        match command.split_once(':').unwrap_or((command, "")) {
            ("close", _) => cx.close_window(),
            ("find", text) => {
                let text = text.to_owned();
                self.field.update(cx, |f, cx| f.set_text(text, cx));
                self.find(cx);
            }
            ("leaving", on) => self.leaving = on == "true",
            ("take", i) => match i.parse() {
                Ok(i) => self.take(i),
                Err(_) => return false,
            },
            _ => return false,
        }
        cx.invalidate();
        true
    }

    fn body(&mut self, cx: &mut Cx<Self>) -> Element {
        let world = &self.book.shown;
        let id = self.book.now(&self.task);
        let limits = world.tasks.get(&id).map_or(&world.limits, |t| world.limits_of(&t.project));
        let has: Vec<_> = world.reminders_of(&id).into_iter().filter(|r| matches!(r.when, Remind::Place(_))).collect();
        let full = has.len() as i64 >= limits.places;
        let may = !hub().read_only() && !full;
        let room = WIDE + labels() - LABELS - 2.0 * m::WINDOW_INSET;
        let mut col = panel::form(cx);
        if !has.is_empty() {
            let mut rows = div().w_full().flex().flex_col();
            for r in &has {
                let (said, gone) = (words::remind(&r.when, &now()), r.id.clone());
                rows = rows.child(div().w_full().h(px(24.0)).flex().flex_row().items_center().child(div().flex_1().min_w_0().child(StringView::new(said.clone()).cut(true))).child(tool_for(
                    format!("drop-{gone}"),
                    say!("Remove: {}", said),
                    Mark::Cross,
                    cx.msg_with(move |_: &ClickEvent| Msg::Drop(gone.clone())),
                )));
            }
            col = col.child(rows);
        }
        if full {
            return col.child(panel::note(if limits.places > 0 { w("The task has as many places as your plan allows.") } else { w("Not in your plan") }, false)).child(self.foot(cx)).into_element();
        }
        let typed = !self.field.read(cx).text().trim().is_empty();
        col = col
            .child(
                MenuField::new("way", vec![w("On Arriving"), w("On Leaving")], self.leaving as usize)
                    .label(w("Remind:"))
                    .divider(labels())
                    .width(room)
                    .enabled(may)
                    .on_change(cx.msg_with(|i: &usize| Msg::Leaving(*i == 1))),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(m::STACK))
                    .child(div().flex_1().min_w_0().child(TextControl::new(cx, &self.field).label(w("Place:")).divider(labels()).error(self.trouble.is_some())))
                    .child(Button::new(w("Find")).id("find").enabled(may && typed && !self.busy).on_click(cx.msg_with(|_: &ClickEvent| Msg::Find))),
            );
        let rows = self.rows();
        let said: Option<(SharedString, bool)> = match (&self.trouble, self.busy, &self.found) {
            (Some(why), ..) => Some((why.clone().into(), true)),
            (_, true, _) => Some((w("Looking…"), false)),
            (.., Some(f)) if f.is_empty() => Some((w("No place has that name."), false)),
            (.., None) if !rows.is_empty() => Some((w("Places you used before:"), false)),
            _ => None,
        };
        if let Some((said, red)) = said {
            col = col.child(div().pl(px(labels())).child(panel::note(said, red)));
        }
        let mut list = div().w_full().flex().flex_col();
        for (i, f) in rows.iter().enumerate() {
            let high = if f.about.is_empty() { 24.0 } else { ROW };
            let (name, about) = (f.name.clone(), f.about.clone());
            list = list.child(
                control(SharedString::from(format!("place-{i}")), room, high, move |g, b, s| {
                    let p = theme::palette();
                    let b = style::snap(g, b);
                    if s.hovered || s.focused {
                        style::fill_rect(g, b, style::c(style::hovered_ground(&p, p.panel_background)));
                    }
                    let x = b.left() + px(8.0);
                    let wide = b.size.width - px(16.0);
                    let first = if about.is_empty() { b.center().y } else { b.top() + px(12.0) };
                    style::label_fit(g, x, first, style::Align::Left, name.clone(), style::PLAIN_SIZE, marks::plain(), style::c(p.panel_text), wide);
                    style::label_fit(g, x, b.top() + px(26.0), style::Align::Left, about.clone(), style::DETAIL_SIZE, marks::plain(), style::secondary_text(&p), wide);
                })
                .look((&f.name, &f.about))
                .focusable()
                .enabled(may)
                .agent_value("ListItem", f.name.clone(), f.about.clone())
                .on_click(cx.msg_with(move |_: &ClickEvent| Msg::Take(i))),
            );
        }
        col.child(list)
            .child(panel::note(w("What you type here goes to Photon, a search over OpenStreetMap. Todoist's app on your phone rings for these reminders, and this computer doesn't."), false))
            .child(self.foot(cx))
            .into_element()
    }
}

impl Spots {
    fn foot(&self, cx: &mut Cx<Self>) -> Element {
        div().flex().justify_end().child(Button::new(w("Done")).id("done").on_click(cx.listener(|_: &mut Spots, _: &ClickEvent, cx| cx.close_window()))).into_element()
    }
}
