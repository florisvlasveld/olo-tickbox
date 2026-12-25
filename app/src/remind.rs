//! A task's reminders: those it has, each with a cross, and a new one by
//! how long before the task or by a date and a time.

use std::sync::Arc;

use olo_kit::{
    Child, ClickEvent, Cx, Element, IntoElement as _, Messenger, ParentElement as _, SharedString, Styled as _, View, div, metrics as m, px,
    widgets::{Button, MenuField, StringView, TextControl, TextField, TextFieldEvent, button_width, text_field},
};
use tickbox_core::{Book, Id, model::Remind, when};

use crate::{
    acts::Act,
    hub::{Ear, Told, hub, now},
    marks::Mark,
    panel, say,
    view::tool_for,
    win::{Main, Msg as Say},
    words::{self, w},
};

/// The choices for "before the task", in minutes.
pub const BEFORE: [i64; 9] = [0, 10, 30, 45, 60, 120, 180, 24 * 60, 7 * 24 * 60];
const LABELS: f32 = 92.0;
const FIELD: f32 = 132.0;
const BUTTON: f32 = 72.0;

/// The column of labels: as wide as the widest in this language.
fn labels() -> f32 {
    panel::labels(LABELS, &[w("Remind:"), w("At:")])
}

/// The choices' words, and how much room they and Add take.
fn choices() -> (Vec<SharedString>, f32, f32) {
    let names: Vec<SharedString> = BEFORE.iter().map(|b| words::before(*b).into()).collect();
    let field = MenuField::new("before", names.clone(), 0).natural_width().ceil().max(FIELD);
    (names, field, button_width(&w("Add"), false).max(BUTTON))
}

fn wide() -> f32 {
    let (_, field, button) = choices();
    labels() + field + m::STACK + button + 2.0 * m::WINDOW_INSET
}

pub enum Msg {
    Told(Told),
    Before(usize),
    Typed,
    Drop(Id),
}

pub struct Reminders {
    book: Arc<Book>,
    task: Id,
    before: usize,
    at: Child<TextField>,
    found: Option<Remind>,
    unread: Option<String>,
    to: Messenger<Say>,
    _ear: Ear,
}

pub fn open(v: &mut Main, task: Id, cx: &mut Cx<Main>) {
    let (to, book) = (cx.messenger(), v.book.clone());
    panel::open(&mut v.picker, w("Reminders"), wide(), move |cx| {
        let at = text_field(cx, |f| f.name(w("Date and Time")).hint(w("“tomorrow 9:00”")));
        cx.subscribe(&at, |v: &mut Reminders, e: &TextFieldEvent, cx| match e {
            TextFieldEvent::Changed => cx.send(Msg::Typed),
            TextFieldEvent::Entered => v.add_at(cx),
            _ => {}
        });
        let me = cx.messenger();
        let ear = hub().listen(move |t| _ = me.send(Msg::Told(t)));
        Reminders { book, task, before: 1, at, found: None, unread: None, to, _ear: ear }
    });
}

impl Reminders {
    fn send(&self, act: Act) {
        self.to.send(Say::Act(vec![self.book.now(&self.task)], act));
    }

    fn add_at(&mut self, cx: &mut Cx<Self>) {
        if let Some(r) = self.found.take() {
            self.send(Act::Remind(r));
            self.at.update(cx, |f, cx| f.set_text("", cx));
        }
        cx.invalidate();
    }

    fn read(&mut self, cx: &mut Cx<Self>) {
        let text = self.at.read(cx).text().trim().to_owned();
        (self.found, self.unread) = (None, None);
        if text.is_empty() {
            return;
        }
        let c = crate::words::reads(now(), &self.book.shown.user);
        let found = when::read(&text, &c).filter(|f| f.span == (0..text.len())).and_then(|f| f.due());
        match found {
            Some(d) if d.time(c.now.time_zone()).is_some() || d.recurring => self.found = Some(Remind::At(d)),
            Some(_) => self.unread = Some(w("Type a time too, as in “tomorrow 9:00”.").into()),
            None => self.unread = Some(say!("Tickbox can't read “{}” as a date.", text)),
        }
    }
}

impl View for Reminders {
    type Message = Msg;

    fn message(&mut self, message: Msg, cx: &mut Cx<Self>) {
        match message {
            Msg::Told(Told::Book(b)) => {
                self.book = b;
                let id = self.book.now(&self.task);
                if !self.book.shown.tasks.contains_key(&id) {
                    cx.close_window();
                }
            }
            Msg::Told(_) => {}
            Msg::Before(i) => self.before = i,
            Msg::Typed => self.read(cx),
            Msg::Drop(id) => self.send(Act::DropReminder(id)),
        }
        cx.invalidate();
    }

    fn body(&mut self, cx: &mut Cx<Self>) -> Element {
        let world = &self.book.shown;
        let id = self.book.now(&self.task);
        let z = now();
        let timed = world.tasks.get(&id).and_then(|t| t.due.as_ref()).is_some_and(|d| d.time(z.time_zone()).is_some());
        let limits = &world.limits;
        let mut col = panel::form(cx);
        // (Those by place have a panel of their own.)
        let all: Vec<_> = world.reminders_of(&id).into_iter().filter(|r| !matches!(r.when, Remind::Place(_))).collect();
        if all.is_empty() {
            col = col.child(StringView::new(w("This task has no reminders.")).dim(true));
        } else {
            let mut rows = div().w_full().flex().flex_col();
            for r in &all {
                let said = words::remind(&r.when, &z);
                let gone = r.id.clone();
                let row = div().w_full().h(px(24.0)).flex().flex_row().items_center().child(div().flex_1().min_w_0().child(StringView::new(said.clone()).cut(true)));
                let row = row.child(tool_for(format!("drop-{gone}"), say!("Remove: {}", said), Mark::Cross, cx.msg_with(move |_: &ClickEvent| Msg::Drop(gone.clone()))));
                rows = rows.child(row);
            }
            col = col.child(rows);
        }
        let own = limits.reminders;
        let (names, field, button) = choices();
        let field = labels() + field;
        let may_before = timed && (own || limits.reminders_at_due && BEFORE[self.before] == 0);
        let pick = BEFORE[self.before];
        col = col.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(m::STACK))
                .child(
                    MenuField::new("before", names, self.before)
                        .label(w("Remind:"))
                        .divider(labels())
                        .width(field)
                        .enabled(timed && (own || limits.reminders_at_due))
                        .on_change(cx.msg_with(|i: &usize| Msg::Before(*i))),
                )
                .child(
                    Button::new(w("Add"))
                        .id("add-before")
                        .min_width(button)
                        .enabled(may_before)
                        .on_click(cx.listener(move |v: &mut Reminders, _: &ClickEvent, _| v.send(Act::Remind(Remind::Before(pick))))),
                ),
        );
        if !timed {
            col = col.child(panel::note(w("Give the task a time to be reminded before it."), false));
        } else if !own && !may_before {
            col = col.child(panel::note(w("Not in your plan"), false));
        }
        self.at.update(cx, |f, cx| f.set_enabled(own, cx));
        // (Return adds what stands in the field: closing would lose it.)
        let typed = !self.at.read(cx).text().trim().is_empty();
        col = col.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(m::STACK))
                .child(TextControl::new(cx, &self.at).label(w("At:")).divider(labels()).width(field).error(self.unread.is_some()))
                .child(Button::new(w("Add")).id("add-at").default(typed).min_width(button).enabled(self.found.is_some()).on_click(cx.listener(|v: &mut Reminders, _: &ClickEvent, cx| v.add_at(cx)))),
        );
        let said = match (&self.found, &self.unread) {
            (_, Some(why)) => panel::note(why.clone(), true),
            (Some(r), _) => panel::note(words::remind(r, &z), false),
            _ if !own => panel::note(w("Not in your plan"), false),
            _ => panel::note("", false),
        };
        col.child(said)
            .child(div().flex().justify_end().child(Button::new(w("Done")).id("done").default(!typed).min_width(button).on_click(cx.listener(|_: &mut Reminders, _: &ClickEvent, cx| cx.close_window()))))
            .into_element()
    }

    fn command(&mut self, command: &str, cx: &mut Cx<Self>) -> bool {
        match command.split_once(':').unwrap_or((command, "")) {
            ("close", _) => cx.close_window(),
            ("before", m) => {
                let Ok(m) = m.parse() else { return false };
                self.send(Act::Remind(Remind::Before(m)));
            }
            ("at", text) if !text.is_empty() => {
                let text = text.to_owned();
                self.at.update(cx, |f, cx| f.set_text(text, cx));
                self.read(cx);
                self.add_at(cx);
            }
            _ => return false,
        }
        true
    }
}
