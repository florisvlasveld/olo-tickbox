//! The panel for a date, a deadline, or a new day for several tasks: a
//! field that reads what is typed, the days people pick most, a month,
//! and under it the time, the duration and the repeat.

use jiff::{civil::Date, civil::Time};
use olo_kit::{
    Bounds, Child, ClickEvent, Cx, Element, IntoElement as _, ParentElement as _, Pixels, SharedString, Styled as _, View, WindowCx, clock, div, metrics as m, px, style, theme,
    widgets::{CheckBox, MenuField, MonthGrid, TextControl, TextField, TextFieldEvent, control, month::Day, text_field},
};
use tickbox_core::{
    Id, World,
    model::{At, Due, Task},
    when::{self, Context, Repeat, Rule, Unit, plus, weekday},
};

use crate::{
    acts::{Act, on_day},
    marks, panel, say,
    win::{Main, Msg as Say, next_weekday},
    words::{self, w},
};

const WIDE: f32 = 292.0;
const LABELS: f32 = 82.0;

/// The column of labels: as wide as the widest in this language.
fn labels() -> f32 {
    panel::labels(LABELS, &[w("Time:"), w("Duration:"), w("Repeat:"), w("Every:"), w("Count from:"), w("Until:")])
}

fn wide() -> f32 {
    WIDE + labels() - LABELS
}

/// The days people pick most: the nearest first, and each day once.
fn near(today: Date, weekend: i8, next_week: i8) -> Vec<(SharedString, Date)> {
    let mut days = vec![
        (w("Today"), today),
        (w("Tomorrow"), plus(today, 1)),
        (w("This Weekend"), next_weekday(plus(today, -1), weekend)),
        (w("Next Week"), next_weekday(today, next_week)),
    ];
    days.sort_by_key(|(_, d)| *d);
    days.dedup_by_key(|(_, d)| *d);
    days
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum What {
    Date,
    Deadline,
    /// New days for tasks that are overdue.
    Reschedule,
}

/// What the panel begins with.
pub struct Ask {
    what: What,
    several: bool,
    due: Option<Due>,
    deadline: Option<Date>,
    minutes: Option<i64>,
    context: Context,
    /// Days with a task on them.
    marked: Vec<Date>,
    durations: bool,
}

impl Ask {
    pub fn new(what: What, tasks: &[&Task], world: &World, context: Context) -> Ask {
        let one = if let [t] = tasks { Some(*t) } else { None };
        let tz = context.now.time_zone();
        let mut marked: Vec<Date> = world.tasks.values().filter_map(|t| t.day(tz)).collect();
        marked.sort();
        marked.dedup();
        Ask {
            what,
            several: one.is_none(),
            due: one.and_then(|t| t.due.clone()),
            deadline: one.and_then(|t| t.deadline),
            minutes: one.and_then(|t| t.duration).filter(|d| !d.days).map(|d| d.amount),
            marked,
            durations: world.limits.durations,
            context,
        }
    }
}

pub fn open(v: &mut Main, ids: Vec<Id>, what: What, cx: &mut Cx<Main>) {
    let tasks: Vec<_> = ids.iter().filter_map(|i| v.shown().tasks.get(i)).cloned().collect();
    let ask = Ask::new(what, &tasks.iter().map(|t| &**t).collect::<Vec<_>>(), v.shown(), v.context());
    let at = v.place_for_panel(&ids, if what == What::Deadline { panel::About::Deadline } else { panel::About::Date });
    let to = cx.messenger();
    show(&mut v.picker, ask, at, cx, move |act| _ = to.send(Say::Act(ids.clone(), act)));
}

/// Opens the panel under the part `at` of the window; `done` hears what was
/// set.
pub fn show(kept: &mut Option<panel::Closer>, ask: Ask, at: Option<Bounds<Pixels>>, cx: &mut WindowCx, done: impl Fn(Act) + Send + 'static) {
    let title = match ask.what {
        What::Date => w("Date"),
        What::Deadline => w("Deadline"),
        What::Reschedule => w("Reschedule"),
    };
    let high = if ask.what == What::Date { 510.0 } else { 390.0 };
    panel::hang(kept, title, (wide(), high), at, cx, move |cx| Panel::new(cx, ask, Box::new(done)));
}

/// A date as the field says it: read there again, it is the same one. Empty
/// for no date, and for one that can't be said so.
fn in_field(due: Option<&Due>, c: &Context) -> String {
    let Some(d) = due else { return String::new() };
    let Some(at) = d.at.as_ref().filter(|_| !d.recurring) else { return d.string.clone() };
    let tz = c.now.time_zone();
    let (day, time) = (at.day(tz), at.time(tz));
    let written = |year: bool| clock::written_date(day.year().into(), day.month() as u8, day.day() as u8, false, year);
    // (“3 December” is the next one: a day that has passed needs its year.)
    [written(false), written(true), day.to_string()]
        .into_iter()
        .map(|d| time.map_or_else(|| d.clone(), |t| format!("{d} {}", words::time(t))))
        .find(|said| when::read(said, c).and_then(|f| f.due()?.at).is_some_and(|a| a.day(tz) == day && a.time(tz) == time))
        .unwrap_or_default()
}

/// The form behind Custom….
struct Custom {
    every: Child<TextField>,
    unit: usize,
    days: [bool; 7],
    from_completion: bool,
    end: Child<TextField>,
}

const UNITS: [Unit; 5] = [Unit::Day, Unit::Workday, Unit::Week, Unit::Month, Unit::Year];

pub enum Msg {
    Typed,
    TimeTyped,
    Turn(i32, u8),
    Repeat(usize),
    Minutes(usize),
    Fixed(bool),
    Unit(usize),
    From(usize),
    Day(usize, bool),
}

pub struct Panel {
    ask: Ask,
    field: Child<TextField>,
    /// What the field says when it opens: emptied, there is to be no date.
    said: String,
    time_field: Child<TextField>,
    /// What the panel would set now.
    due: Option<Due>,
    deadline: Option<Date>,
    minutes: Option<i64>,
    /// The typed words can't be read.
    unread: Option<String>,
    time_unread: bool,
    changed: bool,
    shown: (i32, u8),
    custom: Option<Custom>,
    done: Box<dyn Fn(Act)>,
}

fn day_of(d: Date) -> Day {
    Day { year: d.year() as i32, month: d.month() as u8, day: d.day() as u8 }
}

fn date_of(d: &Day) -> Option<Date> {
    Date::new(d.year as i16, d.month as i8, d.day as i8).ok()
}

impl Panel {
    fn new(cx: &mut Cx<Self>, ask: Ask, done: Box<dyn Fn(Act)>) -> Panel {
        let (z, tz) = (ask.context.now.clone(), ask.context.now.time_zone().clone());
        let said = match ask.what {
            What::Deadline => in_field(ask.deadline.map(|d| Due::on(At::Day(d))).as_ref(), &ask.context),
            _ => in_field(ask.due.as_ref(), &ask.context),
        };
        let hint = if ask.what == What::Date { w("“fri 9:00”, “every 2 weeks”") } else { w("“fri”, “15 jan”") };
        let field = text_field(cx, |f| f.name(w("Date")).hint(hint).with_text(said.clone()));
        cx.subscribe(&field, |v: &mut Panel, e: &TextFieldEvent, cx| match e {
            TextFieldEvent::Changed => cx.send(Msg::Typed),
            TextFieldEvent::Entered => v.set(cx),
            _ => {}
        });
        field.focus(cx);
        // (What is typed takes its place.)
        field.update(cx, |f, cx| f.select_all_text(cx));
        let time = ask.due.as_ref().and_then(|d| d.time(&tz));
        let time_field = text_field(cx, |f| f.name(w("Time")).hint(w("None")).with_text(time.map(words::time).unwrap_or_default()));
        cx.subscribe(&time_field, |v: &mut Panel, e: &TextFieldEvent, cx| match e {
            TextFieldEvent::Changed => cx.send(Msg::TimeTyped),
            TextFieldEvent::Entered => v.set(cx),
            _ => {}
        });
        let at = if ask.what == What::Deadline { ask.deadline } else { ask.due.as_ref().and_then(|d| d.day(&tz)) }.unwrap_or(z.date());
        Panel {
            due: ask.due.clone(),
            deadline: ask.deadline,
            minutes: ask.minutes,
            shown: (at.year() as i32, at.month() as u8),
            field,
            said,
            time_field,
            unread: None,
            time_unread: false,
            changed: false,
            custom: None,
            done,
            ask,
        }
    }

    fn typed(&mut self, cx: &mut Cx<Self>) {
        let text = self.field.read(cx).text().trim().to_owned();
        self.unread = None;
        self.changed = true;
        if text.is_empty() {
            (self.due, self.deadline, self.changed) = if self.said.is_empty() { (self.ask.due.clone(), self.ask.deadline, false) } else { (None, None, true) };
            let time = self.due.as_ref().and_then(|d| d.time(self.ask.context.now.time_zone())).map(words::time).unwrap_or_default();
            self.time_field.update(cx, |f, cx| f.set_text(time, cx));
            return;
        }
        let c = &self.ask.context;
        let found = when::read(&text, c).filter(|f| f.span == (0..text.len()));
        match found {
            Some(f) => {
                if let Some(m) = f.minutes {
                    self.minutes = Some(m);
                }
                let due = f.due();
                if self.ask.what == What::Deadline {
                    match due.as_ref().and_then(|d| d.day(c.now.time_zone())) {
                        Some(d) if !due.as_ref().is_some_and(|d| d.recurring) => self.deadline = Some(d),
                        None if due.is_none() => self.deadline = None,
                        _ => self.unread = Some(w("A deadline is one day, without a time or a repeat.").into()),
                    }
                } else {
                    self.due = due;
                }
                let day = if self.ask.what == What::Deadline { self.deadline } else { self.due.as_ref().and_then(|d| d.day(c.now.time_zone())) };
                if let Some(d) = day {
                    self.shown = (d.year() as i32, d.month() as u8);
                }
                let time = self.due.as_ref().and_then(|d| d.time(c.now.time_zone())).map(words::time).unwrap_or_default();
                self.time_field.update(cx, |f, cx| f.set_text(time, cx));
            }
            // (Todoist knows more languages than this app.)
            None if self.ask.what == What::Date && !when::reads(&c.lang) => self.due = Some(Due { at: None, string: text, lang: c.lang.clone(), recurring: false }),
            None => self.unread = Some(say!("Tickbox can't read “{}” as a date.", text)),
        }
    }

    /// The due date with another time, its repeat kept.
    fn time_typed(&mut self, cx: &mut Cx<Self>) {
        let text = self.time_field.read(cx).text().trim().to_owned();
        let c = &self.ask.context;
        let time = if text.is_empty() {
            None
        } else {
            let line = format!("today {text}");
            match when::read(&line, &Context { lang: "en".into(), ..c.clone() }).filter(|f| f.span == (0..line.len())).and_then(|f| f.due()?.time(c.now.time_zone())) {
                Some(t) => Some(t),
                None => {
                    self.time_unread = true;
                    return;
                }
            }
        };
        self.time_unread = false;
        self.changed = true;
        self.due = self.timed(time);
        self.say_again(cx);
    }

    /// The field says what was chosen below it.
    fn say_again(&mut self, cx: &mut Cx<Self>) {
        let said = in_field(self.due.as_ref(), &self.ask.context);
        self.unread = None;
        self.field.update(cx, |f, cx| f.set_text(said, cx));
    }

    fn timed(&self, time: Option<Time>) -> Option<Due> {
        let c = &self.ask.context;
        let tz = c.now.time_zone();
        let day = self.due.as_ref().and_then(|d| d.day(tz)).unwrap_or(c.now.date());
        let at = match time {
            Some(t) => At::Local(day.to_datetime(t)),
            None => At::Day(day),
        };
        match self.repeat() {
            Some(r) => {
                let r = Repeat { time, ..r };
                let (string, lang) = r.words(&c.lang, c)?;
                Some(Due { at: Some(at), string, lang: lang.into(), recurring: true })
            }
            None => Some(Due::on(at)),
        }
    }

    /// The repeat as it is now, read from its words.
    fn repeat(&self) -> Option<Repeat> {
        let d = self.due.as_ref().filter(|d| d.recurring)?;
        let c = Context { lang: d.lang.clone(), ..self.ask.context.clone() };
        match when::read(&d.string, &c)?.what {
            when::What::Repeat(_, _, r) => Some(r),
            _ => None,
        }
    }

    fn repeats(&mut self, rule: Option<Repeat>) {
        let c = &self.ask.context;
        let tz = c.now.time_zone();
        self.changed = true;
        let was = self.due.as_ref().and_then(|d| d.at.clone());
        let Some(r) = rule else {
            self.due = was.map(Due::on);
            return;
        };
        let r = Repeat { time: was.as_ref().and_then(|a| a.time(tz)), ..r };
        let Some((string, lang)) = r.words(&c.lang, c) else { return };
        let from = was.as_ref().map(|a| a.day(tz)).unwrap_or(c.now.date());
        let first = r.first(from).unwrap_or(from);
        let at = match r.time {
            Some(t) => At::Local(first.to_datetime(t)),
            None => At::Day(first),
        };
        self.due = Some(Due { at: Some(at), string, lang: lang.into(), recurring: true });
    }

    /// The repeats of the menu, for the day that is set.
    fn choices(&self) -> Vec<(SharedString, Option<Rule>)> {
        let c = &self.ask.context;
        let d = self.due.as_ref().and_then(|d| d.day(c.now.time_zone())).unwrap_or(c.now.date());
        let name = words::weekday_in_line(weekday(d) as u8 - 1);
        let yearly = olo_kit::clock::written_date(d.year().into(), d.month() as u8, d.day() as u8, false, false);
        vec![
            (w("None"), None),
            (w("Every Day"), Some(Rule::Every(1, Unit::Day))),
            (w("Every Weekday"), Some(Rule::Every(1, Unit::Workday))),
            (say!("Every Week on {}", name).into(), Some(Rule::Weekdays(vec![weekday(d)], 1))),
            (say!("Every Month on Day {}", d.day()).into(), Some(Rule::Days(vec![d.day()]))),
            (say!("Every Year on {}", yearly).into(), Some(Rule::Dates(vec![(d.month(), d.day())]))),
        ]
    }

    fn start_custom(&mut self, cx: &mut Cx<Self>) {
        let r = self.repeat();
        let day = self.due.as_ref().and_then(|d| d.day(self.ask.context.now.time_zone())).unwrap_or(self.ask.context.now.date());
        let (n, unit, days) = match r.as_ref().map(|r| &r.rule) {
            Some(Rule::Every(n, u)) => (*n, UNITS.iter().position(|x| x == u).unwrap_or(2), Vec::new()),
            Some(Rule::Weekdays(d, n)) => (*n, 2, d.clone()),
            _ => (1, 2, vec![weekday(day)]),
        };
        let every = text_field(cx, |f| f.name(w("Every")).with_text(n.to_string()).max_len(3));
        let end = text_field(cx, |f| f.name(w("Until")).hint(w("Never")).with_text(r.as_ref().and_then(|r| r.end).map(|d| d.to_string()).unwrap_or_default()));
        for f in [&every, &end] {
            cx.subscribe(f, |v: &mut Panel, e: &TextFieldEvent, cx| match e {
                TextFieldEvent::Changed => v.customised(cx),
                TextFieldEvent::Entered => v.set(cx),
                _ => {}
            });
        }
        every.update(cx, |f, cx| f.select_all_text(cx));
        every.focus(cx);
        let mut on = [false; 7];
        for d in days {
            on[(d as usize - 1).min(6)] = true;
        }
        self.custom = Some(Custom { every, unit, days: on, from_completion: r.is_some_and(|r| r.from_completion), end });
        self.customised(cx);
    }

    /// Builds the repeat from the form.
    fn customised(&mut self, cx: &mut Cx<Self>) {
        let Some(k) = &self.custom else { return };
        let n = k.every.read(cx).text().trim().parse::<i32>().ok().filter(|n| (1..=999).contains(n));
        let end = k.end.read(cx).text().trim().to_owned();
        let c = &self.ask.context;
        let end_day = when::read(&end, c).filter(|f| f.span == (0..end.len())).and_then(|f| f.due()).filter(|d| !d.recurring).and_then(|d| d.day(c.now.time_zone()));
        cx.invalidate();
        let Some(n) = n else {
            self.unread = Some(w("Type how many, from 1 to 999.").into());
            return;
        };
        if !end.is_empty() && end_day.is_none() {
            self.unread = Some(say!("Tickbox can't read “{}” as a date.", end));
            return;
        }
        self.unread = None;
        let days: Vec<i8> = k.days.iter().enumerate().filter(|d| *d.1).map(|d| d.0 as i8 + 1).collect();
        let unit = UNITS[k.unit];
        let rule = if unit == Unit::Week && !days.is_empty() { Rule::Weekdays(days, n) } else { Rule::Every(n, unit) };
        let r = Repeat { rule, from_completion: k.from_completion, time: None, start: None, end: end_day };
        self.repeats(Some(r));
        self.say_again(cx);
    }

    /// A day was picked: that is what people mostly come for, so it is
    /// set at once, with whatever else was changed.
    fn pick(&mut self, day: Option<Date>, cx: &mut Cx<Self>) {
        let act = match (self.ask.what, day) {
            (What::Deadline, d) => Act::Deadline(d),
            (_, None) => Act::Due(None),
            (What::Reschedule, Some(d)) => Act::Day(d),
            (What::Date, Some(d)) if self.ask.several && !self.changed => Act::Day(d),
            (What::Date, Some(d)) => {
                let t = Task { due: self.due.clone(), ..Default::default() };
                Act::Due(Some(on_day(&t, d, &self.ask.context.now)))
            }
        };
        self.send_minutes();
        (self.done)(act);
        cx.close_window();
    }

    fn send_minutes(&self) {
        if self.ask.what == What::Date && self.minutes != self.ask.minutes && self.ask.durations {
            (self.done)(Act::Duration(self.minutes));
        }
    }

    fn set(&mut self, cx: &mut Cx<Self>) {
        if self.unread.is_some() || self.time_unread {
            return;
        }
        if self.changed {
            (self.done)(match self.ask.what {
                What::Deadline => Act::Deadline(self.deadline),
                _ => Act::Due(self.due.clone()),
            });
        }
        self.send_minutes();
        cx.close_window();
    }

    /// What it would set, in words.
    fn understood(&self) -> (String, bool) {
        let c = &self.ask.context;
        if let Some(why) = &self.unread {
            return (why.clone(), true);
        }
        if self.time_unread {
            return (w("Tickbox can't read that time. Try “9:00”.").into(), true);
        }
        if self.ask.what == What::Deadline {
            return (self.deadline.map_or_else(|| w("No deadline").into(), |d| words::day_in_full(d, c.now.date())), false);
        }
        if self.ask.several && !self.changed {
            return (w("For each of the tasks").into(), false);
        }
        let Some(d) = &self.due else { return (w("No date").into(), false) };
        let Some(at) = &d.at else {
            return (w("Todoist will read this when it syncs.").into(), false);
        };
        let tz = c.now.time_zone();
        let mut said = words::day_in_full(at.day(tz), c.now.date());
        if let Some(t) = at.time(tz) {
            said = format!("{said}, {}", words::time(t));
        }
        if d.recurring {
            said = format!("{said}, {}", d.string);
        }
        (said, false)
    }

    /// The days people pick most, each with its weekday.
    fn quick(&self, cx: &mut Cx<Self>) -> Element {
        let c = &self.ask.context;
        let today = c.now.date();
        let mut rows: Vec<(SharedString, Option<Date>)> = near(today, c.weekend, c.next_week).into_iter().map(|(name, day)| (name, Some(day))).collect();
        if self.ask.what != What::Reschedule {
            rows.push((if self.ask.what == What::Deadline { w("No Deadline") } else { w("No Date") }, None));
        }
        let mut col = div().w_full().flex().flex_col();
        for (name, day) in rows {
            let when = day.map(|d| olo_kit::clock::weekday_name(weekday(d) as u8 - 1, true).to_string()).unwrap_or_default();
            let key = style::key((&name, &when));
            let (label, said) = (name.clone(), when.clone());
            col = col.child(
                control(SharedString::from(format!("day-{name}")), wide() - 2.0 * m::WINDOW_INSET, 22.0, move |g, b, s| {
                    let p = theme::palette();
                    if s.hovered || s.focused {
                        let r = olo_kit::Bounds { origin: olo_kit::point(b.left() - px(6.0), b.top()), size: olo_kit::size(b.size.width + px(12.0), b.size.height) };
                        g.paint_quad(olo_kit::fill(style::snap(g, r), style::c(style::hovered_ground(&p, p.panel_background))).corner_radii(px(m::CARD_RADIUS)));
                    }
                    style::label(g, b.left(), b.center().y, style::Align::Left, label.clone(), style::PLAIN_SIZE, marks::plain(), style::c(p.panel_text));
                    style::label(g, b.right(), b.center().y, style::Align::Right, said.clone(), style::PLAIN_SIZE, marks::plain(), style::secondary_text(&p));
                })
                .look(key)
                .focusable()
                .agent_value("Button", name, when)
                .on_click(cx.listener(move |v: &mut Panel, _: &ClickEvent, cx| v.pick(day, cx))),
            );
        }
        col.into_element()
    }

    fn foot(&mut self, cx: &mut Cx<Self>) -> Element {
        let c = self.ask.context.clone();
        let tz = c.now.time_zone();
        let mut col = div().w_full().flex().flex_col().gap(px(m::STACK));
        let time = self.due.as_ref().and_then(|d| d.time(tz));
        col = col.child(TextControl::new(cx, &self.time_field).label(w("Time:")).divider(labels()).error(self.time_unread));
        if time.is_some() {
            let fixed = matches!(self.due.as_ref().and_then(|d| d.at.as_ref()), Some(At::Fixed(..)));
            col = col.child(div().pl(px(labels())).child(CheckBox::new(w("In This Time Zone"), fixed).on_toggle(cx.msg_with(|on: &bool| Msg::Fixed(*on)))));
        }
        let mut lengths = LENGTHS.to_vec();
        if let Some(m) = self.minutes.filter(|m| !lengths.contains(m)) {
            lengths.push(m);
        }
        let names: Vec<SharedString> = lengths.iter().map(|m| if *m == 0 { w("None") } else { words::minutes(*m).into() }).collect();
        let at = lengths.iter().position(|m| *m == self.minutes.unwrap_or(0)).unwrap_or(0);
        let room = wide() - 2.0 * m::WINDOW_INSET;
        col = col.child(
            MenuField::new("duration", names, at)
                .label(w("Duration:"))
                .divider(labels())
                .width(room)
                .enabled(self.ask.durations && time.is_some())
                .on_change(cx.msg_with(|i: &usize| Msg::Minutes(*i))),
        );
        // (The repeat it has is in the menu too, when it is another one.)
        let mut names: Vec<SharedString> = self.choices().into_iter().map(|c| c.0).collect();
        let now = self.repeat();
        let recurring = self.due.as_ref().is_some_and(|d| d.recurring);
        let known = now.as_ref().filter(|r| !r.from_completion && r.start.is_none() && r.end.is_none()).and_then(|r| self.choices().iter().position(|c| c.1.as_ref() == Some(&r.rule)));
        let at = match (recurring, known) {
            (false, _) => 0,
            (true, Some(i)) => i,
            (true, None) => {
                names.push(self.due.as_ref().map(|d| d.string.clone()).unwrap_or_default().into());
                names.len() - 1
            }
        };
        names.push(w("Custom…"));
        col = col.child(MenuField::new("repeat", names, at).label(w("Repeat:")).divider(labels()).width(room).on_change(cx.msg_with(|i: &usize| Msg::Repeat(*i))));
        if let Some(k) = &self.custom {
            let units = [w("days"), w("weekdays"), w("weeks"), w("months"), w("years")].to_vec();
            col = col.child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(m::TIGHT))
                    .child(div().w(px(labels() + 56.0)).child(TextControl::new(cx, &k.every).label(w("Every:")).divider(labels())))
                    .child(MenuField::new("unit", units, k.unit).name(w("Unit")).width(room - labels() - 56.0 - m::TIGHT).on_change(cx.msg_with(|i: &usize| Msg::Unit(*i)))),
            );
            let n = k.every.read(cx).text().trim().parse::<i32>().unwrap_or(1);
            if UNITS[k.unit] == Unit::Week && n <= 2 {
                let mut days = div().pl(px(labels())).flex().flex_row().gap(px(2.0));
                let first = (c.week_start.clamp(1, 7) - 1) as usize;
                for i in (0..7).map(|n| (first + n) % 7) {
                    let on = k.days[i];
                    let name = olo_kit::clock::weekday_name(i as u8, true);
                    let full = words::begun(words::weekday_in_line(i as u8));
                    let said: String = name.chars().take(2).collect();
                    let across = ((room - labels()) - 12.0) / 7.0;
                    days = days.child(
                        control(SharedString::from(format!("weekday-{i}")), across, 24.0, move |g, b, s| {
                            let p = theme::palette();
                            let b = style::snap(g, b);
                            let ground = if on { style::selection_ground(&p, p.panel_background, true) } else { p.document_background };
                            g.paint_quad(olo_kit::fill(b, marks::line(&p)).corner_radii(px(m::CARD_RADIUS)));
                            let w1 = px(marks::whole(g, 1.0));
                            let inner = olo_kit::Bounds { origin: olo_kit::point(b.left() + w1, b.top() + w1), size: olo_kit::size(b.size.width - w1 * 2.0, b.size.height - w1 * 2.0) };
                            g.paint_quad(olo_kit::fill(inner, style::c(ground)).corner_radii(px(m::CARD_RADIUS) - w1));
                            let ink = if on { style::selection_text(&p, p.document_text, true) } else { p.document_text };
                            style::label(g, b.center().x, b.center().y, style::Align::Center, said.clone(), style::DETAIL_SIZE, if on { marks::bold() } else { marks::plain() }, style::c(ink));
                            if s.focused {
                                style::frame_rect(g, b, style::c(p.control_highlight));
                            }
                        })
                        .look(on)
                        .focusable()
                        .agent("CheckBox", full, Some(on))
                        .on_click(cx.msg_with(move |_: &ClickEvent| Msg::Day(i, !on))),
                    );
                }
                col = col.child(days);
            }
            let from = [w("The date"), w("The day it was completed")].to_vec();
            col = col.child(MenuField::new("from", from, k.from_completion as usize).label(w("Count from:")).divider(labels()).width(room).on_change(cx.msg_with(|i: &usize| Msg::From(*i))));
            col = col.child(TextControl::new(cx, &k.end).label(w("Until:")).divider(labels()));
        }
        col.into_element()
    }
}

/// Minutes, and 0 for none.
const LENGTHS: [i64; 8] = [0, 15, 30, 45, 60, 90, 120, 180];

impl View for Panel {
    type Message = Msg;

    fn message(&mut self, message: Msg, cx: &mut Cx<Self>) {
        match message {
            Msg::Typed => {
                self.custom = None;
                self.typed(cx);
            }
            Msg::TimeTyped => self.time_typed(cx),
            Msg::Turn(y, m) => self.shown = (y, m),
            Msg::Repeat(i) => {
                let all = self.choices();
                self.custom = None;
                match all.get(i) {
                    Some((_, rule)) => {
                        let r = rule.clone().map(|rule| Repeat { rule, from_completion: false, time: None, start: None, end: None });
                        self.repeats(r);
                        self.say_again(cx);
                    }
                    // (The last is Custom…; one before it is what it is.)
                    None if i > all.len() || !self.due.as_ref().is_some_and(|d| d.recurring) || self.known() => self.start_custom(cx),
                    None => {}
                }
            }
            Msg::Minutes(i) => {
                if let Some(m) = LENGTHS.get(i) {
                    self.minutes = (*m > 0).then_some(*m);
                }
            }
            Msg::Fixed(on) => {
                let tz = self.ask.context.now.time_zone().clone();
                if let Some(Due { at: Some(at), .. }) = &mut self.due {
                    let (day, time) = (at.day(&tz), at.time(&tz));
                    if let Some(t) = time {
                        let local = day.to_datetime(t);
                        *at = match local.to_zoned(tz.clone()) {
                            Ok(z) if on => At::Fixed(z.timestamp(), tz.iana_name().unwrap_or("UTC").to_owned()),
                            _ => At::Local(local),
                        };
                        self.changed = true;
                    }
                }
            }
            Msg::Unit(i) => {
                if let Some(k) = &mut self.custom {
                    k.unit = i;
                }
                self.customised(cx);
            }
            Msg::From(i) => {
                if let Some(k) = &mut self.custom {
                    k.from_completion = i == 1;
                }
                self.customised(cx);
            }
            Msg::Day(i, on) => {
                if let Some(k) = &mut self.custom {
                    k.days[i] = on;
                }
                self.customised(cx);
            }
        }
        cx.invalidate();
    }

    fn command(&mut self, command: &str, cx: &mut Cx<Self>) -> bool {
        let (name, rest) = command.split_once(':').unwrap_or((command, ""));
        match name {
            "type" => {
                let rest = rest.to_owned();
                self.field.update(cx, |f, cx| f.set_text(rest, cx));
                self.typed(cx);
                cx.invalidate();
            }
            "set" => self.set(cx),
            "close" => cx.close_window(),
            _ => return false,
        }
        true
    }

    fn window_activated(&mut self, active: bool, cx: &mut Cx<Self>) {
        if active {
            panel::catch_up(&self.field, cx);
        }
    }

    fn body(&mut self, cx: &mut Cx<Self>) -> Element {
        let today = self.ask.context.now.date();
        let tz = self.ask.context.now.time_zone().clone();
        let (said, trouble) = self.understood();
        let day = if self.ask.what == What::Deadline { self.deadline } else { self.due.as_ref().and_then(|d| d.day(&tz)) };
        // (Not compact: there today's outline touches its number when it is
        // the chosen day too, as it often is here.)
        let mut month = MonthGrid::new(w("Month"), self.shown.0, self.shown.1, day_of(today))
            .week_start((self.ask.context.week_start.clamp(1, 7) - 1) as u8)
            .marked(self.ask.marked.iter().map(|d| day_of(*d)).collect::<Vec<_>>())
            .on_pick(cx.listener(|v: &mut Panel, d: &Day, cx| v.pick(date_of(d), cx)))
            .on_turn(cx.msg_with(|t: &(i32, u8)| Msg::Turn(t.0, t.1)));
        if let Some(d) = day.filter(|_| !(self.ask.several && !self.changed)) {
            month = month.chosen(day_of(d), day_of(d));
        }
        let mut col = panel::form(cx)
            .child(div().flex().flex_col().gap(px(4.0)).child(TextControl::new(cx, &self.field).error(self.unread.is_some())).child(panel::note(said, trouble)))
            .child(self.quick(cx))
            .child(div().flex().justify_center().child(month));
        if self.ask.what == What::Date {
            col = col.child(self.foot(cx));
        }
        let verb = match self.ask.what {
            What::Date => w("Set Date"),
            What::Deadline => w("Set Deadline"),
            What::Reschedule => w("Reschedule"),
        };
        let able = self.unread.is_none() && !self.time_unread && (self.changed || self.minutes != self.ask.minutes);
        col.child(panel::buttons(verb, able, cx, |_: &mut Panel, cx| cx.close_window(), |v: &mut Panel, cx| v.set(cx))).into_element()
    }
}

impl Panel {
    /// Whether the repeat it has is one of the menu's.
    fn known(&self) -> bool {
        let all = self.choices();
        self.repeat().is_some_and(|r| !r.from_completion && r.start.is_none() && r.end.is_none() && all.iter().any(|c| c.1.as_ref() == Some(&r.rule)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the field begins with is the date that the task has: nobody
    /// loses a year by looking.
    #[test]
    fn the_field_says_the_date_it_reads() {
        let now: jiff::Zoned = "2026-12-25T14:20:00+01:00[Europe/Amsterdam]".parse().unwrap();
        let c = Context::new(now.clone(), &Default::default());
        for days in (-800..800).step_by(7) {
            let day = now.date().checked_add(jiff::Span::new().days(days)).unwrap();
            for at in [At::Day(day), At::Local(day.at(9, 5, 0, 0)), At::Local(day.at(17, 0, 0, 0))] {
                let said = in_field(Some(&Due::on(at.clone())), &c);
                assert_eq!(when::read(&said, &c).and_then(|f| f.due()?.at), Some(at), "{said}");
            }
        }
        assert_eq!(in_field(None, &c), "");
        assert_eq!(in_field(Some(&Due::repeat("every 2 weeks", "en")), &c), "every 2 weeks");
    }

    /// Whatever today is, and whatever the week settings are: the days to
    /// pick go from near to far, and no day is there twice.
    #[test]
    fn the_days_to_pick_are_in_order_and_there_once() {
        let first: Date = "2026-12-21".parse().unwrap();
        for (n, weekend, next_week) in (0..7).flat_map(|n| (1..=7).flat_map(move |a| (1..=7).map(move |b| (n, a, b)))) {
            let today = plus(first, n);
            let days: Vec<Date> = near(today, weekend, next_week).iter().map(|d| d.1).collect();
            assert!(days.windows(2).all(|d| d[0] < d[1]), "{today}, weekend {weekend}, next week {next_week}: {days:?}");
            assert_eq!(days[..2], [today, plus(today, 1)]);
        }
    }
}
