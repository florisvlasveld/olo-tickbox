//! What a person tells the others about themselves: a sign, a few words,
//! until when, and whether Todoist's notifications wait meanwhile.

use jiff::{ToSpan as _, Zoned};
use olo_kit::{
    Child, ClickEvent, Cx, Element, IntoElement as _, Messenger, ParentElement as _, SharedString, Styled as _, View, div, metrics as m,
    widgets::{Button, CheckBox, MenuField, TextControl, TextField, TextFieldEvent, text_field},
};
use tickbox_core::{
    edit,
    model::{Status, World},
    when::plus,
};

use crate::{
    hub::{hub, now},
    panel, say,
    win::{After, Main, Msg as Say},
    words::{self, w},
};

const WIDE: f32 = 400.0;

/// The signs to choose from, and what each is called.
const SIGNS: [(&str, &str); 8] = [("💬", "Words"), ("🏖️", "Beach"), ("🤒", "Ill"), ("🎯", "Target"), ("🏠", "House"), ("✈️", "Plane"), ("🍽️", "Meal"), ("🎉", "Party")];

/// The signs' names, for the test that finds the words.
#[cfg(test)]
pub fn names() -> impl Iterator<Item = &'static str> {
    SIGNS.iter().map(|s| s.1)
}

/// “🏖️ On the island until 3 January”, or nothing.
pub fn said(world: &World, now: &Zoned) -> Option<String> {
    let s = world.user.status.as_ref().filter(|s| s.now(now.timestamp()))?;
    let what = format!("{} {}", s.emoji, s.message).trim().to_owned();
    Some(match s.until {
        Some(t) => say!("{} until {}", what, words::moment(t, now)),
        None => what,
    })
}

pub enum Msg {
    Typed,
    Sign(usize),
    Until(usize),
    Quiet(bool),
    Away(bool),
    Save,
    Clear,
}

pub struct Form {
    message: Child<TextField>,
    sign: String,
    until: usize,
    quiet: bool,
    away: bool,
    was: Option<Status>,
    to: Messenger<Say>,
}

pub fn open(v: &mut Main, cx: &mut Cx<Main>) {
    if v.account.is_none() || v.read_only() {
        return;
    }
    let (to, was) = (cx.messenger(), v.shown().user.status.clone());
    panel::open(&mut v.picker, w("Status"), WIDE, move |cx| {
        let had = was.clone().filter(|s| s.now(now().timestamp())).unwrap_or_default();
        let message = text_field(cx, |f| f.name(w("Status")).hint(w("In a meeting, on leave")).max_len(80).with_text(had.message.clone()));
        cx.subscribe(&message, |_: &mut Form, e: &TextFieldEvent, cx| match e {
            TextFieldEvent::Entered => cx.send(Msg::Save),
            TextFieldEvent::Changed => cx.send(Msg::Typed),
            _ => {}
        });
        message.focus(cx);
        let until = if had.until.is_some() { 5 } else { 0 };
        let sign = if had.emoji.is_empty() { SIGNS[0].0.to_owned() } else { had.emoji.clone() };
        Form { message, sign, until, quiet: had.quiet, away: had.away, was, to }
    });
}

impl Form {
    fn signs(&self) -> Vec<(String, SharedString)> {
        let mut all: Vec<(String, SharedString)> = SIGNS.iter().map(|(s, name)| ((*s).to_owned(), format!("{s} {}", w(name)).into())).collect();
        if !all.iter().any(|a| a.0 == self.sign) {
            all.push((self.sign.clone(), self.sign.clone().into()));
        }
        all
    }

    /// When it ends, for each choice of the menu.
    fn ends(&self) -> Vec<(SharedString, Option<jiff::Timestamp>)> {
        let z = now();
        let midnight = |days: i32| plus(z.date(), days).to_zoned(z.time_zone().clone()).ok().map(|z| z.timestamp());
        let sunday = 7 - z.date().weekday().to_monday_zero_offset() as i32;
        let mut all = vec![
            (w("Until I change it"), None),
            (w("For 30 minutes"), z.timestamp().checked_add(30.minutes()).ok()),
            (w("For an hour"), z.timestamp().checked_add(1.hour()).ok()),
            (w("Today"), midnight(1)),
            (w("This Week"), midnight(sunday)),
        ];
        if let Some(t) = self.was.as_ref().and_then(|s| s.until) {
            all.push((say!("Until {}", words::moment(t, &z)).into(), Some(t)));
        }
        all
    }

    fn send(&self, new: Option<&Status>, cx: &mut Cx<Self>) {
        self.to.send(Say::Change(edit::status(new, self.was.as_ref()), After::Step));
        cx.close_window();
    }

    fn save(&mut self, cx: &mut Cx<Self>) {
        let message = self.message.read(cx).text().trim().to_owned();
        if message.is_empty() || hub().read_only() {
            return;
        }
        let until = self.ends().get(self.until).and_then(|e| e.1);
        let new = Status { message, emoji: self.sign.clone(), until, quiet: self.quiet, away: self.away };
        self.send(Some(&new), cx);
    }
}

impl View for Form {
    type Message = Msg;

    fn message(&mut self, message: Msg, cx: &mut Cx<Self>) {
        match message {
            Msg::Typed => {}
            Msg::Sign(i) => {
                if let Some(s) = self.signs().get(i) {
                    self.sign = s.0.clone();
                }
            }
            Msg::Until(i) => self.until = i,
            Msg::Quiet(on) => self.quiet = on,
            Msg::Away(on) => self.away = on,
            Msg::Save => self.save(cx),
            Msg::Clear => self.send(None, cx),
        }
        cx.invalidate();
    }

    fn command(&mut self, command: &str, cx: &mut Cx<Self>) -> bool {
        match command {
            "close" => cx.close_window(),
            "save" => self.save(cx),
            "clear" => self.send(None, cx),
            _ => return false,
        }
        true
    }

    fn body(&mut self, cx: &mut Cx<Self>) -> Element {
        let wide = panel::labels(70.0, &[w("Sign:"), w("Ends:")]);
        let room = WIDE - 2.0 * m::WINDOW_INSET;
        let signs = self.signs();
        let at = signs.iter().position(|s| s.0 == self.sign).unwrap_or(0);
        let menu = |id: &'static str, label: SharedString, all: Vec<SharedString>, at: usize| MenuField::new(id, all, at).label(label).divider(wide).width(room);
        let ready = !self.message.read(cx).text().trim().is_empty();
        let mut foot = panel::buttons(w("Save"), ready, cx, |_, cx| cx.close_window(), |v, cx| v.save(cx));
        if self.was.is_some() {
            foot = div()
                .flex()
                .flex_row()
                .items_end()
                .child(Button::new(w("Clear Status")).id("clear").on_click(cx.msg_with(|_: &ClickEvent| Msg::Clear)))
                .child(div().flex_1())
                .child(foot)
                .into_element();
        }
        panel::form(cx)
            .child(TextControl::new(cx, &self.message))
            .child(menu("sign", w("Sign:"), signs.into_iter().map(|s| s.1).collect(), at).on_change(cx.msg_with(|i: &usize| Msg::Sign(*i))))
            .child(menu("ends", w("Ends:"), self.ends().into_iter().map(|e| e.0).collect(), self.until).on_change(cx.msg_with(|i: &usize| Msg::Until(*i))))
            .child(CheckBox::new(w("Pause notifications about what others do"), self.quiet).wrap().on_toggle(cx.msg_with(|on: &bool| Msg::Quiet(*on))))
            .child(CheckBox::new(w("Don't count these days for my goals"), self.away).wrap().on_toggle(cx.msg_with(|on: &bool| Msg::Away(*on))))
            .child(panel::note(w("People you share projects with see it."), false))
            .child(foot)
            .into_element()
    }
}
