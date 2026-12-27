//! A goal that was reached: sparks from the circle that did it, and a few
//! words in the header.
//!
//! Todoist keeps the count, on every device, so it is asked for it once a
//! task was completed in this window. Whether goals are celebrated at all
//! is Todoist's own setting. Without movement the words come alone.

use std::{
    cell::RefCell,
    f32::consts::TAU,
    time::{Duration, Instant},
};

use jiff::civil::Date;
use olo_kit::{Cx, Element, IntoElement as _, Pixels, Point, ScrollHandle, SharedString, Styled as _, canvas, point, px, style, theme};
use olo_theme::Hue;
use tickbox_core::{
    Id,
    look::Layout,
    places::Place,
    sync::Failure,
    web::{self, Goal, Stats},
};

use crate::{
    marks, motion,
    win::{Main, Msg as Say},
    words::w,
};

/// An answer later than this is about something from before.
const SOON: Duration = Duration::from_secs(15);
/// Todoist may count a task a moment after it took it.
const AGAIN: Duration = Duration::from_secs(3);
/// How long the sparks fly.
const FLY: Duration = Duration::from_millis(800);
/// How far they come from the circle's middle, at most.
const FAR: f32 = 46.0;

#[derive(Debug)]
pub enum Msg {
    Counted(Count, bool, Option<Box<Stats>>),
    Again(Count),
}

/// Tasks completed here, that Todoist's count is asked for.
#[derive(Debug, Clone, Copy)]
pub struct Count {
    tasks: i64,
    since: Instant,
    /// They are written down, and go to Todoist.
    written: bool,
}

#[derive(Default)]
pub struct State {
    waits: Option<Count>,
    /// What was completed last, and where its circle was drawn.
    last: Option<Id>,
    circle: RefCell<Option<Circle>>,
    /// The place and the layout it was drawn in.
    laid: Option<(Place, Layout)>,
    /// What was celebrated already.
    had: Vec<(Goal, Date)>,
    now: Option<Cheer>,
}

struct Cheer {
    goal: Goal,
    since: Instant,
    from: Option<Circle>,
}

/// The middle of a circle, in something that scrolls. What is drawn in
/// there doesn't know how far that is.
#[derive(Clone)]
struct Circle {
    middle: Point<Pixels>,
    within: Vec<ScrollHandle>,
}

impl Circle {
    /// Where it is in the window, when it can be seen.
    fn at(&self) -> Option<Point<Pixels>> {
        let at = self.within.iter().fold(self.middle, |at, s| at + s.offset());
        self.within.iter().all(|s| s.bounds().contains(&at)).then_some(at)
    }
}

impl State {
    /// For the drawing of a task's circle, with what it scrolls in.
    pub fn drawn(&self, id: &Id, middle: Point<Pixels>, within: impl FnOnce() -> Vec<ScrollHandle>) {
        if self.last.as_ref() == Some(id) {
            *self.circle.borrow_mut() = Some(Circle { middle, within: within() });
        }
    }

    /// What the header says of it.
    pub fn says(&self) -> Option<SharedString> {
        self.now.as_ref().map(|c| match c.goal {
            Goal::Day => w("You reached today's goal"),
            Goal::Week => w("You reached this week's goal"),
        })
    }

    pub fn until(&self) -> Option<Instant> {
        self.now.as_ref().map(|c| c.since + motion::glad())
    }

    pub fn tick(&mut self, at: Instant) {
        if self.until().is_some_and(|t| t <= at) {
            self.now = None;
        }
    }
}

/// These were completed here a moment ago.
pub fn completed(v: &mut Main, ids: &[Id]) {
    if !v.shown().user.celebrates {
        return;
    }
    // (What is under a task is completed with it.)
    fn with_all(v: &Main, id: &Id) -> i64 {
        1 + v.shown().children(id).iter().filter(|t| !t.checked).map(|t| with_all(v, &t.id)).sum::<i64>()
    }
    let tasks = ids.iter().map(|id| with_all(v, id)).sum::<i64>() + v.cheer.waits.map_or(0, |c| c.tasks);
    v.cheer.waits = Some(Count { tasks, since: Instant::now(), written: false });
    v.cheer.last = ids.last().cloned();
    v.cheer.circle.take();
    v.cheer.laid = v.laid.clone();
}

/// An edit was written.
pub fn written(v: &mut Main, cx: &mut Cx<Main>) {
    if let Some(c) = &mut v.cheer.waits {
        c.written = true;
        follow(v, cx);
    }
}

/// The book changed: Todoist may have those tasks now.
pub fn follow(v: &mut Main, cx: &mut Cx<Main>) {
    v.cheer.last = v.cheer.last.take().map(|id| v.book.now(&id));
    if v.book.unsent() == 0
        && let Some(c) = v.cheer.waits.take_if(|c| c.written)
    {
        ask(c, false, cx);
    }
}

fn ask(c: Count, again: bool, cx: &mut Cx<Main>) {
    if c.since.elapsed() < SOON {
        cx.work(
            || crate::hub::ask(|_, api| web::stats(api).map(Box::new).map_err(Failure::Net)),
            move |r| Say::Cheer(Msg::Counted(c, again, r.inspect_err(|e| tracing::info!("the day's count: {e:?}")).ok())),
        );
    }
}

pub fn message(v: &mut Main, m: Msg, cx: &mut Cx<Main>) {
    match m {
        Msg::Again(c) => ask(c, true, cx),
        Msg::Counted(_, _, None) => {}
        Msg::Counted(c, again, Some(s)) => {
            let today = v.now.date();
            match s.reached(today, c.tasks) {
                Some(goal) if !v.cheer.had.contains(&(goal, today)) && c.since.elapsed() < SOON => {
                    v.cheer.had.push((goal, today));
                    v.cheer.now = Some(Cheer { goal, since: Instant::now(), from: circle(v) });
                    v.wake(cx);
                    cx.invalidate();
                }
                None if !again && s.nearly(today, c.tasks) => cx.after(AGAIN, Say::Cheer(Msg::Again(c))),
                _ => {}
            }
        }
    }
}

/// Where the circle is, or was: Todoist's answer often comes when the row has
/// gone. None when that is out of view.
fn circle(v: &Main) -> Option<Circle> {
    let there = v.card.is_none() && v.laid == v.cheer.laid;
    v.cheer.circle.borrow().clone().filter(|c| there && c.at().is_some())
}

pub fn flies(v: &Main) -> bool {
    v.cheer.now.as_ref().is_some_and(|c| c.from.is_some() && motion::progress(c.since, FLY) < 1.0)
}

/// The sparks, over the list.
pub fn sparks(v: &Main, origin: Point<Pixels>) -> Option<Element> {
    let c = v.cheer.now.as_ref()?;
    let (from, t) = (c.from.as_ref()?.at()?, motion::progress(c.since, FLY));
    if t >= 1.0 {
        return None;
    }
    let many = match c.goal {
        Goal::Day => 14,
        Goal::Week => 22,
    };
    Some(
        canvas(move |g, b| {
            let p = theme::palette();
            let hues = [Hue::Red, Hue::Orange, Hue::Yellow, Hue::Green, Hue::Blue, Hue::Purple].map(|h| style::c(p.hue(h)));
            g.with_element_opacity(Some(1.0 - motion::part(t, 0.55, 1.0)), |g| {
                for i in 0..many {
                    // (Near and far by turns, so that they aren't one ring.)
                    let (turn, reach) = ((i as f32 + 0.5) / many as f32 * TAU, [0.62, 1.0, 0.8][i % 3]);
                    let far = 10.0 + (FAR - 14.0) * reach * motion::eased(t);
                    let (x, y) = (turn.cos() * far, turn.sin() * far + 6.0 * t * t);
                    let across = [5.0, 4.0, 3.0][i % 3] * (1.0 - 0.4 * t);
                    marks::disc(g, point(b.center().x + px(x), b.center().y + px(y)), across, hues[i % hues.len()]);
                }
            });
        })
        .paint_key(style::key(("sparks", t.to_bits())))
        .absolute()
        .left(from.x - origin.x - px(FAR))
        .top(from.y - origin.y - px(FAR))
        .w(px(2.0 * FAR))
        .h(px(2.0 * FAR))
        .into_element(),
    )
}
