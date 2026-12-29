//! The account's window: who is signed in, what is sent, what runs in the
//! background, and the settings of Todoist's that change what the app
//! does. And the form to sign in with.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use olo_kit::{
    Child, ClickEvent, Cx, Element, IntoElement as _, Messenger, ParentElement as _, SharedString, Styled as _, View, div, metrics as m, open_window, px, style,
    widgets::{Button, CheckBox, MenuField, StringView, TextControl, TextField, TextFieldEvent, open_alert, text_field},
};
use serde_json::{Value, json};
use tickbox_core::{
    Book,
    account::{self, Refusal, TOKEN_PAGE},
    edit,
    places::Place,
};

use crate::{
    hub::{Ear, Sync, Told, hub, now},
    panel, say,
    win::{After, Main, Msg as Say, Settings},
    words::{self, count, w},
};

const WIDE: f32 = 420.0;
const LABELS: f32 = 140.0;

/// The column of labels: as wide as the widest in this language.
fn labels() -> f32 {
    panel::labels(LABELS, &[w("Open with:"), w("Week starts on:"), w("“Next week” is:"), w("“Weekend” is:"), w("Automatic reminder:")])
}

fn wide() -> f32 {
    WIDE + labels() - LABELS
}

pub enum Msg {
    Told(Told),
    ReadOnly(bool),
    Background(bool),
    Animations(bool),
    Updates(bool),
    Notify(usize),
    Page(usize),
    Week(usize),
    NextWeek(usize),
    Weekend(usize),
    Auto(usize),
    Reset(bool),
    SignOut,
    Out(Result<(), String>),
}

pub struct Account {
    book: Arc<Book>,
    who: Option<account::Account>,
    sync: Sync,
    running: bool,
    settings: Settings,
    to: Messenger<Say>,
    trouble: Option<String>,
    _ear: Ear,
}

/// Minutes before a task's time that Todoist reminds by itself.
const AUTO: [i64; 8] = [-1, 0, 10, 30, 45, 60, 120, 180];

pub fn open(v: &mut Main, cx: &mut Cx<Main>) {
    if v.account_window.as_ref().is_some_and(|raise| raise()) {
        return;
    }
    if v.account.is_none() {
        sign_in(v, cx);
        return;
    }
    let (to, settings) = (cx.messenger(), v.settings.clone());
    let window = open_window(panel::small(w("Account"), wide()), move |cx| {
        let me = cx.messenger();
        let ear = hub().listen(move |t| _ = me.send(Msg::Told(t)));
        let (sync, running) = hub().state();
        Account { book: hub().book(), who: hub().account(), sync, running, settings, to, trouble: None, _ear: ear }
    });
    v.account_window = Some(Box::new(move || olo_kit::raise(Some(&window))));
}

/// Todoist's page of the account's plan and settings.
const MANAGE: &str = "https://app.todoist.com/app/settings/account";

impl Account {
    fn user(&self, field: &str, value: Value, was: Value) {
        self.to.send(Say::Change(edit::user(json!({ field: value }), json!({ field: was })), After::Step));
    }

    fn pages(&self) -> Vec<(String, SharedString)> {
        let mut all = vec![("inbox".to_owned(), w("Inbox")), ("today".to_owned(), w("Today")), ("upcoming".to_owned(), w("Upcoming"))];
        let now = &self.book.shown.user.start_page;
        // (A project, a label or a filter chosen in Todoist is kept.)
        if !all.iter().any(|p| p.0 == *now) {
            let name = crate::win::place_of(now, &self.book.shown).and_then(|p| match p {
                Place::Project(id) => self.book.shown.projects.get(&id).map(|p| p.name.clone().into()),
                Place::Label(l) => Some(l.into()),
                _ => None,
            });
            all.push((now.clone(), name.unwrap_or_else(|| w("As chosen in Todoist"))));
        }
        all
    }

    fn last(&self) -> String {
        if self.running {
            return w("Syncing…").into();
        }
        let when = self.book.synced().map(|t| words::moment_of(t, &now()));
        match (&self.sync, when) {
            (Sync::Rest, Some(t)) => say!("Last synced {}.", t),
            (Sync::Rest, None) => w("Not synced yet.").into(),
            (Sync::Token, _) => w("Todoist no longer accepts the token.").into(),
            (Sync::Locked, _) => w("The login keyring is locked, so the app can't sign in.").into(),
            (Sync::Disk(why), _) => say!("The copy on this computer can't be used: {}", why),
            (Sync::Wait(t), _) => say!("Todoist asked to wait until {}.", words::moment_of(*t, &now())),
            (Sync::Offline, Some(t)) => say!("Offline. Last synced {}.", t),
            (Sync::Offline, None) => w("Offline.").into(),
            (Sync::Failing(_), Some(t)) => say!("Can't reach Todoist. Last synced {}.", t),
            (Sync::Failing(_), None) => w("Can't reach Todoist.").into(),
        }
    }

    fn sign_out(&mut self, cx: &mut Cx<Self>) {
        let waiting = self.book.unsent() + self.book.undecided().count();
        let to = cx.messenger();
        let out = move || _ = to.send(Msg::SignOut);
        if waiting == 0 {
            open_alert(cx, &w("Sign Out"), "warning", &w("Sign out? The copy of your tasks on this computer is removed. Todoist keeps them."), &[&w("Cancel"), &w("Sign Out")], move |c, _| {
                if *c == Some(1) {
                    out();
                }
            });
            return;
        }
        let what = count(waiting, "1 change hasn't reached Todoist. It is lost when you sign out now.", "{n} changes haven't reached Todoist. They are lost when you sign out now.");
        open_alert(cx, &w("Sign Out"), "warning", &what, &[&w("Cancel"), &w("Sign Out Anyway"), &w("Sync First")], move |c, _| match c {
            Some(1) => out(),
            Some(2) => hub().sync_now(),
            _ => {}
        });
    }
}

fn weekdays() -> Vec<SharedString> {
    (0..7).map(|d| words::begun(words::weekday_in_line(d)).into()).collect()
}

impl View for Account {
    type Message = Msg;

    fn message(&mut self, message: Msg, cx: &mut Cx<Self>) {
        let u = self.book.shown.user.clone();
        match message {
            Msg::Told(Told::Book(b)) => self.book = b,
            Msg::Told(Told::Face | Told::Settings | Told::News) => {}
            Msg::Told(Told::Sync(s, r)) => (self.sync, self.running) = (s, r),
            Msg::Told(Told::Account(a)) => {
                if a.is_none() {
                    cx.close_window();
                }
                self.who = a;
            }
            Msg::ReadOnly(on) => _ = self.to.send(Say::Command(format!("read-only:{}", if on { "on" } else { "off" }))),
            Msg::Background(on) => {
                self.settings.background = on;
                self.to.send(Say::Command(format!("background:{}", if on { "on" } else { "off" })));
            }
            Msg::Animations(on) => {
                self.settings.animations = on;
                self.to.send(Say::Command(format!("animations:{}", if on { "on" } else { "off" })));
            }
            Msg::Updates(on) => {
                self.settings.updates = on;
                self.to.send(Say::Command(format!("updates:{}", if on { "on" } else { "off" })));
            }
            Msg::Notify(i) => {
                if let Some((word, _, on)) = self.settings.told().get(i) {
                    self.settings.tell(word, !on);
                    self.to.send(Say::Command(format!("notify:{word}:{}", if *on { "off" } else { "on" })));
                }
            }
            Msg::Page(i) => {
                if let Some(p) = self.pages().get(i) {
                    self.user("start_page", json!(p.0), json!(u.start_page));
                }
            }
            Msg::Week(i) => self.user("start_day", json!(i + 1), json!(u.week_start)),
            Msg::NextWeek(i) => self.user("next_week", json!(i + 1), json!(u.next_week)),
            Msg::Weekend(i) => self.user("weekend_start_day", json!(i + 1), json!(u.weekend)),
            Msg::Auto(i) => self.user("auto_reminder", json!(AUTO[i.min(AUTO.len() - 1)]), json!(u.auto_reminder)),
            Msg::Reset(on) => _ = self.to.send(Say::Change(edit::reset_subtasks(on), After::Step)),
            Msg::SignOut => {
                let Some(who) = self.who.clone() else { return };
                cx.work(move || account::sign_out(&who).map_err(|e| refused(&e)), Msg::Out);
            }
            Msg::Out(Ok(())) => {
                crate::service::forget();
                hub().open();
            }
            Msg::Out(Err(why)) => self.trouble = Some(why),
        }
        cx.invalidate();
    }

    fn command(&mut self, command: &str, cx: &mut Cx<Self>) -> bool {
        match command {
            "sign-out" => self.sign_out(cx),
            "sync" => hub().sync_now(),
            "close" => cx.close_window(),
            _ => return false,
        }
        true
    }

    fn body(&mut self, cx: &mut Cx<Self>) -> Element {
        let world = &self.book.shown;
        let u = &world.user;
        let room = wide() - 2.0 * m::WINDOW_INSET;
        let ro = hub().read_only();
        let (name, email) = self.who.as_ref().map(|a| (a.name.clone(), a.email.clone())).unwrap_or_default();
        let plan = match world.limits.plan_name() {
            "" => email.clone(),
            p => format!("{email}, {p}"),
        };
        let who = div()
            .flex()
            .flex_row()
            .items_center()
            .child(div().flex_1().min_w_0().flex().flex_col().gap(px(2.0)).child(StringView::new(name).bold(true).cut(true)).child(StringView::new(plan).dim(true).cut(true)))
            .child(Button::new(w("Manage in Todoist")).id("manage").small().on_click(|_: &ClickEvent, _| olo_kit::links::open_with_policy(MANAGE, olo_kit::links::Policy::WebOnly)));
        let status = crate::status::said(world, &now());
        let set = if status.is_some() { w("Change Status…") } else { w("Set Status…") };
        let to = self.to.clone();
        let status = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(m::STACK))
            .child(div().flex_1().min_w_0().child(StringView::new(status.unwrap_or_else(|| w("No status").into())).dim(world.user.status.is_none()).cut(true)))
            .child(Button::new(set).id("status").small().enabled(!ro).on_click(move |_: &ClickEvent, _| _ = to.send(Say::Command("status".into()))));
        let sync = div().flex().flex_row().items_center().gap(px(m::STACK)).child(div().flex_1().min_w_0().child(StringView::new(self.last()).wrap(true))).child(if self.running {
            Button::new(w("Stop")).id("stop").small().on_click(|_: &ClickEvent, _| hub().stop())
        } else {
            Button::new(w("Sync Now")).id("sync").small().on_click(|_: &ClickEvent, _| hub().sync_now())
        });
        // (Olo's Reduce motion goes before the switch here, which keeps what
        // was chosen.)
        let still = olo_kit::reduce_motion();
        let mut here = div()
            .flex()
            .flex_col()
            .gap(px(m::TIGHT))
            .child(CheckBox::new(w("Read-Only"), ro).on_toggle(cx.msg_with(|on: &bool| Msg::ReadOnly(*on))))
            .child(div().pl(px(22.0)).child(panel::note(w("Nothing you change here is sent to Todoist."), false)))
            .child(CheckBox::new(w("Keep notifications and sync running when no window is open"), self.settings.background).wrap().on_toggle(cx.msg_with(|on: &bool| Msg::Background(*on))))
            .child(
                MenuField::many("notify", self.settings.told().map(|t| t.1).to_vec(), self.settings.told().map(|t| t.2).to_vec(), w("None"))
                    .label(w("Notifications for:"))
                    .divider(labels())
                    .width(room)
                    .enabled(self.settings.background)
                    .on_change(cx.msg_with(|i: &usize| Msg::Notify(*i))),
            )
            .child(CheckBox::new(w("Animations"), self.settings.animations && !still).enabled(!still).on_toggle(cx.msg_with(|on: &bool| Msg::Animations(*on))));
        if crate::update::updates().is_some() {
            here = here
                .child(CheckBox::new(w("Check for Updates Automatically"), self.settings.updates).wrap().on_toggle(cx.msg_with(|on: &bool| Msg::Updates(*on))))
                .child(div().pl(px(22.0)).child(panel::note(w("Asks GitHub which versions there are. Nothing about you or your tasks is sent."), false)));
        }
        let pages = self.pages();
        let page = pages.iter().position(|p| p.0 == u.start_page).unwrap_or(1);
        let day = |d: i8| (d.clamp(1, 7) - 1) as usize;
        let mut auto: Vec<SharedString> = AUTO.iter().map(|m| if *m < 0 { w("None") } else { words::before(*m).into() }).collect();
        let at = AUTO.iter().position(|m| *m == u.auto_reminder).unwrap_or_else(|| {
            auto.push(words::before(u.auto_reminder).into());
            auto.len() - 1
        });
        let menu = |id: &'static str, label: SharedString, all: Vec<SharedString>, at: usize| MenuField::new(id, all, at).label(label).divider(labels()).width(room).enabled(!ro);
        let theirs = div()
            .flex()
            .flex_col()
            .gap(px(m::STACK))
            .child(menu("page", w("Open with:"), pages.into_iter().map(|p| p.1).collect(), page).on_change(cx.msg_with(|i: &usize| Msg::Page(*i))))
            .child(menu("week", w("Week starts on:"), weekdays(), day(u.week_start)).on_change(cx.msg_with(|i: &usize| Msg::Week(*i))))
            .child(menu("next-week", w("“Next week” is:"), weekdays(), day(u.next_week)).on_change(cx.msg_with(|i: &usize| Msg::NextWeek(*i))))
            .child(menu("weekend", w("“Weekend” is:"), weekdays(), day(u.weekend)).on_change(cx.msg_with(|i: &usize| Msg::Weekend(*i))))
            .child(menu("auto", w("Automatic reminder:"), auto, at).on_change(cx.msg_with(|i: &usize| Msg::Auto(*i))))
            .child(
                div()
                    .pl(px(labels()))
                    .child(CheckBox::new(w("Reopen subtasks when a repeating task is completed"), world.reset_subtasks).wrap().enabled(!ro).on_toggle(cx.msg_with(|on: &bool| Msg::Reset(*on)))),
            );
        let mut col = panel::form(cx)
            .gap(px(m::WINDOW_INSET))
            .child(who)
            .child(status)
            .child(sync)
            .child(here)
            .child(div().flex().flex_col().gap(px(m::STACK)).child(StringView::new(w("In your Todoist account")).bold(true)).child(theirs));
        if let Some(t) = &self.trouble {
            col = col.child(panel::note(t.clone(), true));
        }
        col.child(
            div()
                .flex()
                .flex_row()
                .child(Button::new(w("Sign Out…")).id("sign-out").on_click(cx.listener(|v: &mut Account, _: &ClickEvent, cx| v.sign_out(cx))))
                .child(div().flex_1())
                .child(Button::new(w("Done")).id("done").default(true).on_click(cx.listener(|_: &mut Account, _: &ClickEvent, cx| cx.close_window()))),
        )
        .into_element()
    }
}

/// Why signing in or out didn't work, in a sentence.
fn refused(e: &Refusal) -> String {
    match e {
        Refusal::Token => w("Todoist doesn't know this token. Copy it again from its settings.").into(),
        Refusal::Net(_) => w("Can't reach Todoist. Check the network and try again.").into(),
        Refusal::Locked => w("The login keyring is locked. Unlock it to store the token.").into(),
        Refusal::Keyring(why) => say!("The login keyring can't be used: {}", why),
        Refusal::Store(why) => say!("The copy on this computer can't be used: {}", crate::words::disk(why)),
        Refusal::Another(email) => say!("This token is for another account. Sign out of {} first.", email),
        Refusal::Stopped => String::new(),
    }
}

pub enum InMsg {
    Typed,
    ReadOnly(bool),
    Done(u64, Result<(), Refusal>),
}

pub struct SignIn {
    token: Child<TextField>,
    read_only: bool,
    /// The try that is on its way, and what stops it.
    asking: Option<(u64, Arc<AtomicBool>)>,
    run: u64,
    trouble: Option<String>,
}

pub fn sign_in(v: &mut Main, _: &mut Cx<Main>) {
    if v.account_window.as_ref().is_some_and(|raise| raise()) {
        return;
    }
    let read_only = v.account.is_some() && v.read_only();
    let window = open_window(panel::small(w("Sign In to Todoist"), WIDE), move |cx| {
        let token = text_field(cx, |f| f.name(w("API Token")).password(true));
        cx.subscribe(&token, |v: &mut SignIn, e: &TextFieldEvent, cx| match e {
            TextFieldEvent::Entered => v.ask(cx),
            TextFieldEvent::Changed => cx.send(InMsg::Typed),
            _ => {}
        });
        token.focus(cx);
        SignIn { token, read_only, asking: None, run: 0, trouble: None }
    });
    panel::form_opened(&window);
    v.account_window = Some(Box::new(move || olo_kit::raise(Some(&window))));
}

impl SignIn {
    fn ask(&mut self, cx: &mut Cx<Self>) {
        let typed = self.token.read(cx).text().trim().to_owned();
        if typed.is_empty() || self.asking.is_some() {
            return;
        }
        self.run += 1;
        self.trouble = None;
        let (run, stop, read_only) = (self.run, Arc::new(AtomicBool::new(false)), self.read_only);
        self.asking = Some((run, stop.clone()));
        cx.work(move || account::sign_in(&typed, read_only, &|| stop.load(Ordering::Relaxed)).map(|_| ()), move |r| InMsg::Done(run, r));
        cx.invalidate();
    }

    fn stop(&mut self, cx: &mut Cx<Self>) {
        if let Some((_, stop)) = self.asking.take() {
            stop.store(true, Ordering::Relaxed);
        }
        cx.invalidate();
    }
}

impl View for SignIn {
    type Message = InMsg;

    fn message(&mut self, message: InMsg, cx: &mut Cx<Self>) {
        match message {
            InMsg::Typed => {}
            InMsg::ReadOnly(on) => self.read_only = on,
            InMsg::Done(run, r) => {
                if self.asking.as_ref().is_none_or(|a| a.0 != run) {
                    return;
                }
                self.asking = None;
                match r {
                    Ok(()) => {
                        self.token.update(cx, |f, cx| f.clear_secret(cx));
                        hub().open();
                        std::thread::spawn(crate::service::keep_running);
                        cx.close_window();
                    }
                    Err(Refusal::Stopped) => {}
                    Err(e) => self.trouble = Some(refused(&e)),
                }
            }
        }
        cx.invalidate();
    }

    fn command(&mut self, command: &str, cx: &mut Cx<Self>) -> bool {
        match command {
            "sign-in" => self.ask(cx),
            "stop" => self.stop(cx),
            "close" => cx.close_window(),
            _ => return false,
        }
        true
    }

    fn window_closing(&mut self, cx: &mut Cx<Self>) {
        self.stop(cx);
        self.token.update(cx, |f, cx| f.clear_secret(cx));
    }

    fn body(&mut self, cx: &mut Cx<Self>) -> Element {
        let asking = self.asking.is_some();
        self.token.update(cx, |f, cx| f.set_enabled(!asking, cx));
        let typed = !self.token.read(cx).text().trim().is_empty();
        let line = |s: SharedString| StringView::new(s).wrap(true);
        let mut col = panel::form(cx).child(TextControl::new(cx, &self.token).label(w("API Token:")).divider(TextControl::label_room(&w("API Token:"))).error(self.trouble.is_some()));
        if let Some(t) = &self.trouble {
            col = col.child(panel::note(t.clone(), true));
        } else if asking {
            col = col.child(panel::note(w("Asking Todoist…"), false));
        }
        let p = olo_kit::theme::palette();
        col = col
            .child(line(w("Todoist shows your API token under Settings ▸ Integrations ▸ Developer.")))
            .child(line(w("It is kept in this computer's login keyring.")))
            .child(
                div()
                    .flex()
                    .child(Button::new(w("Open Todoist's Settings")).id("page").small().on_click(|_: &ClickEvent, _| olo_kit::links::open_with_policy(TOKEN_PAGE, olo_kit::links::Policy::WebOnly))),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(CheckBox::new(w("Read-Only"), self.read_only).enabled(!asking).on_toggle(cx.msg_with(|on: &bool| InMsg::ReadOnly(*on))))
                    .child(div().pl(px(22.0)).child(panel::note(w("Nothing you change here is sent to Todoist."), false))),
            )
            .child(StringView::new(w("This app is not created by, affiliated with, or supported by Todoist.")).wrap(true).small(true).color(style::secondary_text(&p)));
        if asking {
            col.child(div().mt(px(m::SPACING)).flex().justify_end().child(Button::new(w("Stop")).id("stop").on_click(cx.listener(|v: &mut SignIn, _: &ClickEvent, cx| v.stop(cx))))).into_element()
        } else {
            col.child(panel::buttons(w("Sign In"), typed, cx, |_: &mut SignIn, cx| cx.close_window(), |v: &mut SignIn, cx| v.ask(cx))).into_element()
        }
    }
}
