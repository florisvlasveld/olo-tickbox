//! Productivity: how the goals of today and this week stand, how long they
//! were kept, and what was completed lately. The goals are set here.

use std::rc::Rc;

use olo_kit::{
    Bounds, Child, ClickEvent, Cx, Element, FocusHandle, IntoElement as _, Messenger, Painter, ParentElement as _, Pixels, SharedString, Styled as _, View, agent, canvas, div, metrics as m,
    open_window, point, px, size, style, theme,
    widgets::{Button, CheckBox, MenuField, StringView, TextControl, TextField, TextFieldEvent, text_field},
};
use olo_theme::Hue;
use serde_json::json;
use tickbox_core::{
    edit,
    sync::Failure,
    web::{self, Stats},
};

use crate::{
    hub::hub,
    list, marks, panel, say,
    win::{After, Main, Msg as Say},
    words::{self, count, w},
};

const WIDE: f32 = 480.0;
/// How high the bars of the charts can be, with their numbers.
const HIGH: f32 = 104.0;

pub enum Msg {
    Read(Result<Box<Stats>, String>),
    Slow,
    Again,
    Typed,
    Off(usize),
    Away(bool),
    Karma(bool),
    Save,
}

/// The goals as they are in the form.
#[derive(Clone, PartialEq)]
struct Goals {
    day: String,
    week: String,
    /// From Monday.
    off: [bool; 7],
    away: bool,
    karma: bool,
}

pub struct Productivity {
    frame: FocusHandle,
    stats: Option<Stats>,
    slow: bool,
    trouble: Option<String>,
    day: Child<TextField>,
    week: Child<TextField>,
    now: Goals,
    was: Goals,
    to: Messenger<Say>,
}

pub fn open(v: &mut Main, cx: &mut Cx<Main>) {
    if v.account.is_none() || v.raised("productivity") {
        return;
    }
    let to = cx.messenger();
    let window = open_window(panel::small(w("Productivity"), WIDE), move |cx| {
        let field = |cx: &mut Cx<Productivity>, name: SharedString| {
            let f = text_field(cx, |f| f.name(name).max_len(4).no_controls());
            cx.subscribe(&f, |_: &mut Productivity, e: &TextFieldEvent, cx| match e {
                TextFieldEvent::Entered => cx.send(Msg::Save),
                TextFieldEvent::Changed => cx.send(Msg::Typed),
                _ => {}
            });
            f
        };
        let (day, week) = (field(cx, w("Tasks each day")), field(cx, w("Tasks each week")));
        let none = Goals { day: String::new(), week: String::new(), off: [false; 7], away: false, karma: true };
        ask(cx);
        Productivity { frame: FocusHandle::new(), stats: None, slow: false, trouble: None, day, week, now: none.clone(), was: none, to }
    });
    v.keep_window("productivity", move || olo_kit::raise(Some(&window)));
}

fn ask(cx: &mut Cx<Productivity>) {
    cx.after(std::time::Duration::from_millis(500), Msg::Slow);
    cx.work(|| crate::hub::ask(|_, api| web::stats(api).map(Box::new).map_err(Failure::Net)).map_err(|e| list::trouble(&e)), Msg::Read);
}

/// A bar for each day or week, its number over it, and the goal as a line
/// across them. What is said under a bar is for people, `long` for agents.
struct Bar {
    short: String,
    /// The same, for a column too narrow for it.
    brief: Option<String>,
    long: String,
    n: i64,
    off: bool,
}

fn bars(g: &mut Painter, b: Bounds<Pixels>, all: &[Bar], goal: i64) {
    let p = theme::palette();
    let quiet = style::secondary_text(&p);
    let (top, foot) = (b.top() + px(16.0), b.bottom() - px(18.0));
    let most = all.iter().map(|x| x.n).max().unwrap_or(0).max(goal).max(1) as f32;
    let tall = |n: i64| (foot - top) * (n as f32 / most);
    let step = b.size.width / all.len().max(1) as f32;
    let ink = style::c(p.hue(Hue::Blue));
    // (All of them or none, so that the row reads as one.)
    let brief = all.iter().any(|x| x.brief.is_some() && px(style::text_width_app(&x.short, style::DETAIL_SIZE, &marks::plain())) > step - px(2.0));
    if goal > 0 {
        let y = foot - tall(goal);
        style::hline(g, b.left(), b.right(), y, marks::line(&p));
    }
    for (i, x) in all.iter().enumerate() {
        let cx = b.left() + step * (i as f32 + 0.5);
        let wide = px(24.0).min(step - px(4.0));
        if x.n > 0 {
            let r = Bounds { origin: point(cx - wide / 2.0, foot - tall(x.n)), size: size(wide, tall(x.n)) };
            style::fill_rect(g, style::snap(g, r), ink);
        }
        // (On its own ground, so that the goal's line doesn't run through
        // the number.)
        let said = x.n.to_string();
        let half = px(style::text_width_app(&said, style::DETAIL_SIZE, &marks::plain()) / 2.0 + 2.0);
        let cy = foot - tall(x.n) - px(8.0);
        style::fill_rect(g, Bounds { origin: point(cx - half, cy - px(6.0)), size: size(half * 2.0, px(12.0)) }, style::c(p.panel_background));
        style::label(g, cx, cy, style::Align::Center, said, style::DETAIL_SIZE, marks::plain(), if x.n > 0 { style::c(p.panel_text) } else { quiet });
        style::label(g, cx, b.bottom() - px(7.0), style::Align::Center, x.brief.as_ref().filter(|_| brief).unwrap_or(&x.short).clone(), style::DETAIL_SIZE, marks::plain(), quiet);
        let r = Bounds { origin: point(cx - step / 2.0, b.top()), size: size(step, b.size.height) };
        let value = if x.off { format!("{}, {}", x.n, w("day off")) } else { x.n.to_string() };
        g.agent(agent::Node { role: "Image", name: Some(x.long.clone().into()), value: Some(value.into()), bounds: r, enabled: true, ..Default::default() });
    }
    style::hline(g, b.left(), b.right(), foot, marks::line(&p));
}

/// How far a goal is: what it is about, the bar, and “3 of 5”.
fn meter(name: SharedString, done: i64, goal: i64, labels: f32) -> Element {
    let said = if goal > 0 { say!("{} of {}", done, goal) } else { done.to_string() };
    let key = style::key((&name, &said));
    canvas(move |g, b| {
        let p = theme::palette();
        let cy = b.center().y;
        style::label(g, b.left(), cy, style::Align::Left, name.clone(), style::PLAIN_SIZE, marks::plain(), style::c(p.panel_text));
        let end = style::label(g, b.right(), cy, style::Align::Right, said.clone(), style::PLAIN_SIZE, marks::bold(), style::c(p.panel_text)).left().min(b.right() - px(64.0));
        let from = b.left() + px(labels);
        let track = style::snap(g, Bounds { origin: point(from, cy - px(4.0)), size: size(end - px(m::SPACING) - from, px(8.0)) });
        style::fill_rect(g, track, marks::line(&p));
        let part = if goal > 0 { (done as f32 / goal as f32).clamp(0.0, 1.0) } else { 0.0 };
        if part > 0.0 {
            let filled = Bounds { origin: track.origin, size: size(track.size.width * part, track.size.height) };
            style::fill_rect(g, style::snap(g, filled), style::c(p.hue(Hue::Blue)));
        }
        g.agent(agent::Node { role: "ProgressBar", name: Some(name.clone()), value: Some(said.clone().into()), bounds: b, enabled: true, ..Default::default() });
    })
    .paint_key(key)
    .w_full()
    .h(px(20.0))
    .into_element()
}

fn number(text: &str) -> Option<i64> {
    text.trim().parse().ok().filter(|n| (0..=9999).contains(n))
}

impl Productivity {
    fn typed(&mut self, cx: &mut Cx<Self>) {
        self.now.day = self.day.read(cx).text().trim().to_owned();
        self.now.week = self.week.read(cx).text().trim().to_owned();
    }

    fn ready(&self) -> bool {
        self.stats.is_some() && !hub().read_only() && self.now != self.was && number(&self.now.day).is_some() && number(&self.now.week).is_some()
    }

    fn save(&mut self, cx: &mut Cx<Self>) {
        self.typed(cx);
        let (Some(day), Some(week)) = (number(&self.now.day), number(&self.now.week)) else { return };
        if !self.ready() {
            return;
        }
        let off: Vec<i64> = (1..=7).filter(|d| self.now.off[*d as usize - 1]).collect();
        let fields = json!({ "daily_goal": day, "weekly_goal": week, "ignore_days": off, "vacation_mode": self.now.away as i64, "karma_disabled": !self.now.karma as i64 });
        self.to.send(Say::Change(edit::goals(fields), After::Quiet));
        self.was = self.now.clone();
        if let Some(s) = &mut self.stats {
            (s.daily_goal, s.weekly_goal, s.days_off, s.vacation, s.karma_off) = (day, week, off, self.now.away, !self.now.karma);
        }
    }

    fn shown(&self, s: &Stats) -> Element {
        let world = &hub().book().shown;
        let today = crate::hub::now().date();
        let mut labels = vec![w("Today"), w("This Week"), w("Daily goal:"), w("Weekly goal:"), w("Completed:")];
        if !s.karma_off {
            labels.push(w("Karma:"));
        }
        let wide = panel::labels(110.0, &labels);
        let day = s.days.iter().find(|d| d.from == today).map_or(0, |d| d.done);
        let week = s.weeks.iter().find(|d| d.from <= today && today <= d.to).map_or(0, |d| d.done);
        let fact = |label: SharedString, value: String| {
            div()
                .flex()
                .flex_row()
                .child(div().w(px(wide)).flex_shrink_0().child(StringView::new(label).dim(true)))
                .child(div().flex_1().min_w_0().child(StringView::new(value).cut(true)))
                .into_element()
        };
        let kept = |now: String, most: String, best: i64, count: i64| if best > count { say!("{}, at most {}", now, most) } else { now };
        let days = |n: i64| count(n.max(0) as usize, "1 day in a row", "{n} days in a row");
        let weeks = |n: i64| count(n.max(0) as usize, "1 week in a row", "{n} weeks in a row");
        let mut facts = div()
            .flex()
            .flex_col()
            .gap(px(m::TIGHT))
            .child(fact(w("Daily goal:"), kept(days(s.day_streak.count), s.best_day_streak.count.to_string(), s.best_day_streak.count, s.day_streak.count)))
            .child(fact(w("Weekly goal:"), kept(weeks(s.week_streak.count), s.best_week_streak.count.to_string(), s.best_week_streak.count, s.week_streak.count)))
            .child(fact(w("Completed:"), count(s.completed.max(0) as usize, "1 task", "{n} tasks")));
        if !s.karma_off {
            let points = style::thousands(s.karma.max(0) as usize);
            facts = facts.child(fact(
                w("Karma:"),
                match s.trend.as_str() {
                    "up" => say!("{}, going up", points),
                    "down" => say!("{}, going down", points),
                    _ => points,
                },
            ));
        }
        let off = |d: jiff::civil::Date| s.days_off.contains(&(d.weekday().to_monday_one_offset() as i64));
        let of_days: Rc<[Bar]> = (s.days.iter()).map(|d| Bar { short: words::weekday_short(d.from), brief: None, long: words::day_long(d.from), n: d.done, off: off(d.from) }).collect();
        let of_weeks: Rc<[Bar]> = (s.weeks.iter())
            .map(|d| {
                let now = d.from <= today && today <= d.to;
                Bar {
                    short: if now { w("Now").into() } else { words::day_month(d.from) },
                    brief: (!now).then(|| words::day_month_brief(d.from)),
                    long: say!("Week of {}", words::day_month(d.from)),
                    n: d.done,
                    off: false,
                }
            })
            .collect();
        let chart = |title: SharedString, all: Rc<[Bar]>, goal: i64, wide: f32| {
            let key = style::key((all.iter().map(|b| (&b.short, b.n)).collect::<Vec<_>>(), goal));
            div()
                .flex()
                .flex_col()
                .gap(px(m::STACK))
                .w(px(wide))
                .flex_shrink_0()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .child(div().flex_1().min_w_0().child(StringView::new(title).bold(true).cut(true)))
                        .child(StringView::new(if goal > 0 { say!("Goal: {}", goal) } else { String::new() }).dim(true)),
                )
                .child(canvas(move |g, b| bars(g, b, &all, goal)).paint_key(key).w_full().h(px(HIGH)))
                .into_element()
        };
        // (Seven days beside four weeks, whose names are longer.)
        let trends = world.limits.trends && !s.weeks.is_empty();
        let room = WIDE - 2.0 * m::WINDOW_INSET;
        let part = ((room - 24.0) * 0.52).floor();
        let mut charts = div().flex().flex_row().gap(px(24.0)).child(chart(w("Last 7 Days"), of_days, s.daily_goal, if trends { part } else { room }));
        if trends {
            charts = charts.child(chart(w("Last 4 Weeks"), of_weeks, s.weekly_goal, room - 24.0 - part));
        }
        div()
            .flex()
            .flex_col()
            .gap(px(m::WINDOW_INSET))
            .child(div().flex().flex_col().gap(px(m::TIGHT)).child(meter(w("Today"), day, s.daily_goal, wide)).child(meter(w("This Week"), week, s.weekly_goal, wide)))
            .child(charts)
            .child(facts)
            .into_element()
    }

    fn form(&mut self, cx: &mut Cx<Self>) -> Element {
        let ro = hub().read_only();
        let wide = panel::labels(110.0, &[w("Each day:"), w("Each week:"), w("Days off:")]);
        for f in [&self.day, &self.week] {
            f.update(cx, |f, cx| f.set_enabled(!ro, cx));
        }
        let line = |label: SharedString, field: &Child<TextField>, cx: &mut Cx<Self>| {
            div()
                .flex()
                .flex_row()
                .items_center()
                .child(div().w(px(wide)).flex_shrink_0().child(StringView::new(label)))
                .child(div().w(px(64.0)).flex_shrink_0().child(TextControl::new(cx, field)))
                .child(div().pl(px(m::STACK)).child(StringView::new(w("tasks")).dim(true)))
                .into_element()
        };
        let days: Vec<SharedString> = (0..7).map(|d| words::begun(words::weekday_in_line(d)).into()).collect();
        div()
            .flex()
            .flex_col()
            .gap(px(m::STACK))
            .child(StringView::new(w("Goals")).bold(true))
            .child(line(w("Each day:"), &self.day, cx))
            .child(line(w("Each week:"), &self.week, cx))
            .child(MenuField::many("off", days, self.now.off.to_vec(), w("None")).label(w("Days off:")).divider(wide).width(wide + 220.0).enabled(!ro).on_change(cx.msg_with(|i: &usize| Msg::Off(*i))))
            .child(CheckBox::new(w("On holiday: missed days don't count"), self.now.away).wrap().enabled(!ro).on_toggle(cx.msg_with(|on: &bool| Msg::Away(*on))))
            .child(CheckBox::new(w("Keep Karma points"), self.now.karma).enabled(!ro).on_toggle(cx.msg_with(|on: &bool| Msg::Karma(*on))))
            .into_element()
    }
}

impl View for Productivity {
    type Message = Msg;

    fn message(&mut self, message: Msg, cx: &mut Cx<Self>) {
        match message {
            Msg::Read(Ok(s)) => {
                let mut off = [false; 7];
                for d in &s.days_off {
                    if let Some(x) = usize::try_from(*d - 1).ok().and_then(|i| off.get_mut(i)) {
                        *x = true;
                    }
                }
                self.now = Goals { day: s.daily_goal.to_string(), week: s.weekly_goal.to_string(), off, away: s.vacation, karma: !s.karma_off };
                self.was = self.now.clone();
                let (day, week) = (self.now.day.clone(), self.now.week.clone());
                self.day.update(cx, |f, cx| f.set_text(day, cx));
                self.week.update(cx, |f, cx| f.set_text(week, cx));
                self.stats = Some(*s);
            }
            Msg::Read(Err(why)) => self.trouble = Some(why),
            Msg::Slow => self.slow = true,
            Msg::Again => {
                (self.trouble, self.slow) = (None, false);
                ask(cx);
            }
            Msg::Typed => self.typed(cx),
            Msg::Off(i) => match self.now.off.get_mut(i) {
                Some(d) => *d = !*d,
                None => self.now.off = [false; 7],
            },
            Msg::Away(on) => self.now.away = on,
            Msg::Karma(on) => self.now.karma = on,
            Msg::Save => self.save(cx),
        }
        cx.invalidate();
    }

    fn command(&mut self, command: &str, cx: &mut Cx<Self>) -> bool {
        match command.split_once(':').unwrap_or((command, "")) {
            ("close", _) => cx.close_window(),
            ("day-goal", n) => self.day.update(cx, |f, cx| f.set_text(n.to_owned(), cx)),
            ("week-goal", n) => self.week.update(cx, |f, cx| f.set_text(n.to_owned(), cx)),
            ("away", on) => self.now.away = on != "off",
            ("save", _) => self.save(cx),
            _ => return false,
        }
        self.typed(cx);
        cx.invalidate();
        true
    }

    fn body(&mut self, cx: &mut Cx<Self>) -> Element {
        let col = panel::bare_form(&self.frame, cx).gap(px(m::WINDOW_INSET));
        let done = |cx: &mut Cx<Self>| Button::new(w("Done")).id("done").default(true).on_click(cx.listener(|_: &mut Self, _: &ClickEvent, cx| cx.close_window()));
        if let Some(s) = self.stats.clone() {
            let shown = self.shown(&s);
            let form = self.form(cx);
            let foot = if self.now == self.was {
                div().flex().flex_row().justify_end().child(done(cx)).into_element()
            } else {
                panel::buttons(w("Save"), self.ready(), cx, |v, cx| cx.send(Msg::Read(Ok(Box::new(v.stats.clone().unwrap_or_default())))), |v, cx| v.save(cx))
            };
            return col.child(shown).child(form).child(foot).into_element();
        }
        let said = match &self.trouble {
            Some(t) => t.clone(),
            None if self.slow => w("Asking Todoist…").into(),
            None => String::new(),
        };
        let mut foot = div().flex().flex_row().justify_end().gap(px(m::SPACING));
        if self.trouble.is_some() {
            foot = foot.child(Button::new(w("Try Again")).id("again").on_click(cx.msg_with(|_: &ClickEvent| Msg::Again)));
        }
        col.child(div().h(px(48.0)).child(StringView::new(said).dim(self.trouble.is_none()).wrap(true))).child(foot.child(done(cx))).into_element()
    }
}
