//! What moves: rows that make room, a task that is dropped, a circle that
//! fills. Each movement answers what just happened, or where something
//! went, and is over in a fifth of a second. (The sparks of a goal that was
//! reached, in [`crate::cheer`], take longer, and nobody waits for them.)
//!
//! Only what the person does in a window moves there. What the sync brings
//! appears at once. A place is never held for a movement: the rows a click
//! or a key finds are those of the moment, and a list is laid out as it
//! will stand before anything moves.
//!
//! How far a movement is follows from when it began, so frames that don't
//! come (a busy computer, a window nobody sees) shorten nothing and delay
//! nothing.
//!
//! Every movement goes on from one frame of the window to the next
//! (`Main::go_on`), and never by `Painter::paint_again_within`. A window has
//! one clock for that, which is set for the first that asks. The line at
//! the present hour in a calendar asks for the next minute, and a circle
//! that asked for the next frame after it stood still for that minute.

use std::{
    collections::{HashMap, HashSet},
    hash::Hash,
    ops::Range,
    rc::Rc,
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use olo_kit::{BorderStyle, Bounds, ContentMask, Painter, Pixels, point, px, quad, style, theme};
use olo_theme::Rgba;

/// Rows that make room, and a dropped task on its way to its place.
pub const SLIDE: Duration = Duration::from_millis(200);
/// A circle that fills, its tick, and the line through the title.
pub const TICK: Duration = Duration::from_millis(280);
/// An edit made here is in the windows well within this. What changes a
/// list later is somebody else's.
const HERE: Duration = Duration::from_millis(600);
/// In so many places at once a list can open and close. With more, rows go
/// every way and none can be followed.
const MOST: usize = 6;

static ON: AtomicBool = AtomicBool::new(true);

/// Account ▸ Animations. Off, it takes the light away too.
pub fn set(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

/// `TICKBOX_MOTION` makes every movement so many times slower, and the wait
/// before one, for a test or a picture. With 0 nothing moves. `300,1` slows
/// the movements alone.
fn slowed() -> (f32, f32) {
    static BY: OnceLock<(f32, f32)> = OnceLock::new();
    *BY.get_or_init(|| {
        let said = std::env::var("TICKBOX_MOTION").unwrap_or_default();
        let mut by = said.split(',').map(|n| n.parse().ok());
        let first = by.next().flatten().unwrap_or(1.0);
        (first, by.next().flatten().unwrap_or(first))
    })
}

fn slower() -> f32 {
    slowed().0
}

/// Whether anything moves. Reduce motion, in Olo's Preferences, stops it in
/// every program.
pub fn moves() -> bool {
    lights() && !olo_kit::reduce_motion()
}

/// Whether the light on a row shows. It says where something is and stays in
/// its place, so Reduce motion leaves it, as Olo leaves its own.
fn lights() -> bool {
    ON.load(Ordering::Relaxed) && slower() > 0.0
}

/// How long a completed row stays before it goes: its circle and its line are
/// done after a third of that, and the rest is for a look at it.
pub fn linger() -> Duration {
    wait(Duration::from_millis(800))
}

/// How long the header says that a goal was reached.
pub fn glad() -> Duration {
    wait(Duration::from_secs(6))
}

fn wait(usual: Duration) -> Duration {
    usual.mul_f32(slowed().1.max(1.0))
}

/// How far what began at `since` is, from 0 to 1.
pub fn progress(since: Instant, long: Duration) -> f32 {
    if moves() { (since.elapsed().as_secs_f32() / (long.as_secs_f32() * slower())).min(1.0) } else { 1.0 }
}

/// Fast at first, and slowing down to where it ends, as Olo's windows do.
pub fn eased(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

/// The part of `t` between `from` and `to`, itself from 0 to 1.
pub fn part(t: f32, from: f32, to: f32) -> f32 {
    ((t - from) / (to - from)).clamp(0.0, 1.0)
}

/// An edit made in this window a moment ago.
#[derive(Default)]
pub struct Here(Option<Instant>);

impl Here {
    pub fn now(&mut self) {
        self.0 = Some(Instant::now());
    }

    pub fn is(&self) -> bool {
        self.0.is_some_and(|at| at.elapsed() < HERE)
    }

    pub fn forget(&mut self) {
        self.0 = None;
    }
}

/// How far a completed task is drawn: the colour fills the circle, the
/// tick comes in it, and a line goes through the title.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tick {
    pub fill: f32,
    pub mark: f32,
    pub line: f32,
}

impl From<bool> for Tick {
    fn from(done: bool) -> Tick {
        if done { Tick::DONE } else { Tick { fill: 0.0, mark: 0.0, line: 0.0 } }
    }
}

impl Tick {
    pub const DONE: Tick = Tick { fill: 1.0, mark: 1.0, line: 1.0 };

    /// For the drawing of a task, completed at `since` if that was a moment
    /// ago.
    pub fn of(done: bool, since: Option<Instant>) -> Tick {
        if done { Tick::at(since.map_or(1.0, |s| progress(s, TICK))) } else { false.into() }
    }

    /// For the key of that drawing.
    pub fn key(self) -> [u32; 3] {
        [self.fill, self.mark, self.line].map(f32::to_bits)
    }

    fn at(t: f32) -> Tick {
        Tick { fill: eased(part(t, 0.0, 0.5)), mark: part(t, 0.35, 0.75), line: eased(part(t, 0.35, 1.0)) }
    }
}

/// A row as it stands once nothing moves: which it is, how tall, and what
/// it is, to draw it while it goes.
pub struct Row<T> {
    pub key: u64,
    pub high: f32,
    pub what: T,
}

/// A row as it will stand.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct To {
    pub key: u64,
    pub high: f32,
    /// Somebody types in it: it has its new height at once.
    pub still: bool,
}

/// Rows that went, in the room they still have before row `before`.
pub struct Gone<T> {
    pub before: usize,
    pub rows: Vec<Row<T>>,
    high: f32,
}

/// The rows at one moment.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Placed {
    /// Where each begins, and last where they end.
    pub tops: Rc<[f32]>,
    /// How much of each shows.
    pub own: Vec<f32>,
    /// The room of each [`Gone`]: its top and its height.
    pub gone: Vec<(f32, f32)>,
}

/// A column of rows on its way from how it stood to how it will stand.
/// Rows that come are uncovered from their top, rows that go are covered
/// from their foot, and the others move over by as much. So no row ever
/// lies over another, and none is squeezed.
pub struct Slide<T> {
    since: Instant,
    rows: Vec<To>,
    /// Each row's height as this began.
    from: Vec<f32>,
    came: Vec<Range<usize>>,
    pub gone: Vec<Gone<T>>,
    /// How much of the column can be seen: a longer run of rows than that
    /// needn't take its time.
    seen: f32,
    scale: f32,
    /// How far it is, eased, and where that puts the rows.
    pub far: f32,
    pub at: Placed,
}

impl<T> Slide<T> {
    /// From the rows that stood there, some of them on their way (`way`),
    /// to those that will. None when nothing moves, or too much at once.
    pub fn on(way: Option<Slide<T>>, stood: Vec<Row<T>>, now: Vec<To>, seen: f32, scale: f32) -> Option<Slide<T>> {
        // (The same rows, one of them taller: they were on their way there
        // and still are.)
        let mut way = way.filter(|w| w.far < 1.0);
        if let Some(w) = way.as_mut().filter(|w| w.rows.iter().map(|r| r.key).eq(now.iter().map(|r| r.key))) {
            for (i, to) in now.iter().enumerate() {
                if !w.came(i) {
                    w.from[i] = if to.still { to.high } else { (w.at.own[i] - to.high * w.far) / (1.0 - w.far) };
                }
            }
            (w.rows, w.scale) = (now, scale);
            w.place();
            return way;
        }
        Slide::between(merged(way, stood), now, seen, scale)
    }

    fn between(was: Vec<(f32, Row<T>)>, now: Vec<To>, seen: f32, scale: f32) -> Option<Slide<T>> {
        let at: HashMap<u64, usize> = was.iter().enumerate().map(|(i, w)| (w.1.key, i)).collect();
        let old: Vec<Option<usize>> = now.iter().map(|n| at.get(&n.key).copied()).collect();
        let stays = longest(&old);
        // (Those that moved, counted by what moved together.)
        let moved = |i: usize| old[i].filter(|_| !stays[i]);
        let blocks = (0..now.len()).filter(|i| moved(*i).is_some_and(|o| *i == 0 || moved(*i - 1).is_none_or(|b| b + 1 != o))).count();
        if blocks > MOST {
            return None;
        }
        let mut came: Vec<Range<usize>> = Vec::new();
        let mut from = Vec::with_capacity(now.len());
        let mut to: Vec<Option<usize>> = vec![None; was.len()];
        for (i, n) in now.iter().enumerate() {
            if let Some(w) = old[i].filter(|_| stays[i]) {
                to[w] = Some(i);
                from.push(if n.still { n.high } else { was[w].0 });
                continue;
            }
            match came.last_mut() {
                Some(run) if run.end == i => run.end = i + 1,
                _ => came.push(i..i + 1),
            }
            from.push(0.0);
        }
        let (mut gone, mut before): (Vec<Gone<T>>, usize) = (Vec::new(), 0);
        for ((high, row), to) in was.into_iter().zip(to) {
            match to {
                Some(i) => before = i + 1,
                None => match gone.last_mut() {
                    Some(g) if g.before == before => {
                        g.high += high;
                        g.rows.push(row);
                    }
                    _ => gone.push(Gone { before, high, rows: vec![row] }),
                },
            }
        }
        for g in &mut gone {
            g.high = g.high.min(seen);
        }
        let still = came.is_empty() && gone.is_empty() && from.iter().zip(&now).all(|(a, b)| (a - b.high).abs() < 0.01);
        if still || came.len() + gone.len() > MOST {
            return None;
        }
        let mut s = Slide { since: Instant::now(), rows: now, from, came, gone, seen, scale, far: 0.0, at: Placed::default() };
        s.place();
        Some(s)
    }

    /// Goes on to where it is by now. False once it is over.
    pub fn step(&mut self) -> bool {
        let t = progress(self.since, SLIDE);
        self.far = eased(t);
        self.place();
        t < 1.0
    }

    /// Whether this row came, or moved here from elsewhere in the column.
    pub fn came(&self, row: usize) -> bool {
        self.came.iter().any(|r| r.contains(&row))
    }

    /// How a row stands: how much of it shows, and how strongly it is
    /// drawn. None when it is as it will be.
    pub fn stands(&self, row: usize) -> Option<(f32, f32)> {
        let (own, high) = (self.at.own[row], self.rows[row].high);
        let strong = if self.came(row) { self.far } else { 1.0 };
        let room = self.at.tops[row + 1] - self.at.tops[row];
        let whole = [own, room].iter().all(|h| (h - high).abs() < 0.5 / self.scale);
        (!whole || strong < 1.0).then_some((own, strong))
    }

    fn place(&mut self) {
        let e = self.far;
        // (A height on a whole device pixel, whatever stands above it.)
        let whole = |y: f32| (y * self.scale).round() / self.scale;
        let mut own: Vec<f32> = self.from.iter().zip(&self.rows).map(|(a, b)| a + (b.high - a) * e).collect();
        for run in &self.came {
            let all: f32 = self.rows[run.clone()].iter().map(|r| r.high).sum();
            let mut left = if e < 1.0 { all.min(self.seen) * e } else { all };
            for i in run.clone() {
                own[i] = left.clamp(0.0, self.rows[i].high);
                left -= self.rows[i].high;
            }
        }
        let mut tops = Vec::with_capacity(own.len() + 1);
        let (mut shown, mut rooms) = (Vec::with_capacity(own.len()), Vec::with_capacity(self.gone.len()));
        let mut y = 0.0;
        let mut gone = self.gone.iter().peekable();
        for i in 0..=own.len() {
            if let Some(g) = gone.next_if(|g| g.before == i) {
                let foot = y + g.high * (1.0 - e);
                rooms.push((whole(y), whole(foot) - whole(y)));
                y = foot;
            }
            tops.push(whole(y));
            if let Some(high) = own.get(i) {
                shown.push(whole(y + high) - whole(y));
                y += high;
            }
        }
        self.at = Placed { tops: tops.into(), own: shown, gone: rooms };
    }
}

/// The rows that stood there with those among them that were still going,
/// and how much of each showed.
fn merged<T>(way: Option<Slide<T>>, stood: Vec<Row<T>>) -> Vec<(f32, Row<T>)> {
    let Some(w) = way.filter(|w| w.rows.len() == stood.len()) else { return stood.into_iter().map(|r| (r.high, r)).collect() };
    let there: HashSet<u64> = stood.iter().map(|r| r.key).collect();
    let mut out = Vec::with_capacity(stood.len() + w.gone.len());
    let mut stood = stood.into_iter().zip(w.at.own);
    let mut rooms = w.at.gone.into_iter();
    let mut nth = 0;
    for g in w.gone {
        out.extend(stood.by_ref().take(g.before - nth).map(|(r, own)| (own, r)));
        nth = g.before;
        let mut left = rooms.next().map_or(0.0, |r| r.1);
        for mut r in g.rows {
            let own = left.clamp(0.0, r.high);
            left -= r.high;
            // (One that moved is there twice for a while.)
            if there.contains(&r.key) {
                r.key = key(("gone", r.key));
            }
            if own > 0.0 {
                out.push((own, r));
            }
        }
    }
    out.extend(stood.map(|(r, own)| (own, r)));
    out
}

/// Which rows stay where they are when others move: the longest run of
/// them that is in the order it was in.
fn longest(from: &[Option<usize>]) -> Vec<bool> {
    // (`ends[n]`: the row that ends the best run of n + 1 so far.)
    let mut ends: Vec<usize> = Vec::new();
    let mut before: Vec<Option<usize>> = vec![None; from.len()];
    for (i, at) in from.iter().enumerate() {
        let Some(at) = at else { continue };
        let n = ends.partition_point(|e| from[*e] < Some(*at));
        before[i] = n.checked_sub(1).map(|n| ends[n]);
        if n == ends.len() {
            ends.push(i);
        } else {
            ends[n] = i;
        }
    }
    let mut stays = vec![false; from.len()];
    let mut at = ends.last().copied();
    while let Some(i) = at {
        stays[i] = true;
        at = before[i];
    }
    stays
}

/// Draws what changes from the left: `f` is asked for what it becomes
/// (true), as far as `to`, and for what it was after that.
pub fn swept(g: &mut Painter, b: Bounds<Pixels>, to: f32, mut f: impl FnMut(&mut Painter, bool)) {
    if to <= 0.0 || to >= 1.0 {
        return f(g, to >= 1.0);
    }
    // (With room for what stands out of it: an accent, a slanted letter.)
    let (top, foot) = (b.top() - px(8.0), b.bottom() + px(8.0));
    let x = b.left() + b.size.width * to;
    g.with_content_mask(Some(ContentMask { bounds: Bounds::from_corners(point(b.left() - px(8.0), top), point(x, foot)) }), |g| f(g, true));
    g.with_content_mask(Some(ContentMask { bounds: Bounds::from_corners(point(x, top), point(b.right() + px(8.0), foot)) }), |g| f(g, false));
}

/// Draws a row or a card that comes or goes: `shown` of its height, from
/// its top, and as strongly as `strong` on its `ground`.
pub fn partly(g: &mut Painter, b: Bounds<Pixels>, shown: f32, strong: f32, ground: Rgba, f: impl FnOnce(&mut Painter)) {
    let bounds = Bounds { origin: b.origin, size: olo_kit::size(b.size.width, px(shown)) };
    g.with_content_mask(Some(ContentMask { bounds }), |g| {
        f(g);
        // (The ground over it. Each piece drawn paler would show what is
        // under it: a circle's ring through its middle.)
        if strong < 1.0 {
            let mut over = style::c(ground);
            over.a = 1.0 - strong;
            style::fill_rect(g, bounds, over);
        }
    });
}

/// The light on a row that says "here", as Olo lights a setting that its
/// palette found, and as long. It comes, stays and goes.
const COMING: f32 = 0.15;
const GOING: f32 = 0.45;

fn lit_for(since: Instant) -> (f32, f32) {
    (since.elapsed().as_secs_f32() / slower(), olo_kit::spotlight::LIT.as_secs_f32())
}

/// How strong it is, from 0 to 1.
pub fn lit(since: Instant) -> f32 {
    let (t, total) = lit_for(since);
    if lights() && t < total { (t / COMING).min((total - t) / GOING).min(1.0) } else { 0.0 }
}

/// Whether it comes or goes at the moment.
pub fn light_moves(since: Instant) -> bool {
    let (t, total) = lit_for(since);
    lights() && t < total && (t < COMING || t > total - GOING)
}

/// When it begins to go.
pub fn light_goes(since: Instant) -> Option<Instant> {
    // (A moment later, so that it goes when it is looked at then.)
    lights().then(|| since + (olo_kit::spotlight::LIT - Duration::from_secs_f32(GOING)).mul_f32(slower()) + Duration::from_millis(5))
}

pub fn light(g: &mut Painter, b: Bounds<Pixels>, strong: f32) {
    if strong <= 0.0 {
        return;
    }
    let mut ring = style::c(theme::palette().navigation_base);
    let mut wash = ring;
    ring.a *= strong;
    wash.a *= 0.12 * strong;
    let line = style::hairline(g) * 2.0;
    let r = style::snap(g, b);
    g.paint_quad(quad(r, px(5.0), wash, line, ring, BorderStyle::Solid));
}

/// What names a row, whatever else about it changes.
pub fn key(of: impl Hash) -> u64 {
    style::key(of)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(s: &str) -> Vec<Row<char>> {
        s.chars().map(|c| Row { key: c as u64, high: 30.0, what: c }).collect()
    }

    fn to(s: &str) -> Vec<To> {
        s.chars().map(|c| To { key: c as u64, high: 30.0, still: false }).collect()
    }

    fn slide(was: &str, now: &str) -> Option<Slide<char>> {
        Slide::on(None, rows(was), to(now), 500.0, 2.0)
    }

    fn at(s: &mut Slide<char>, e: f32) -> Placed {
        s.far = e;
        s.place();
        s.at.clone()
    }

    /// A list that jumps as a movement begins or ends, or rows that lie
    /// over each other on the way.
    #[test]
    fn rows_leave_from_where_they_stood_and_never_overlap() {
        for (was, now) in [("abcd", "abd"), ("abcd", "bcd"), ("abcd", "abc"), ("abd", "abcd"), ("abcde", "aebcd"), ("abcde", "bcdea"), ("abc", "axyzc"), ("abcdef", "afx"), ("", "a"), ("a", "")] {
            let mut s = slide(was, now).unwrap();
            let n = now.len();
            // As it begins, a row that stays is where it was.
            let begins = at(&mut s, 0.0);
            for (i, c) in now.chars().enumerate().filter(|(i, _)| !s.came(*i)) {
                assert_eq!(begins.tops[i], 30.0 * was.find(c).unwrap() as f32, "{was} to {now}: {c} at the start");
            }
            assert_eq!(begins.tops[n], 30.0 * was.len() as f32, "{was} to {now}: the foot at the start");
            // At the end, each is where the list has it.
            let ends = at(&mut s, 1.0);
            assert!((0..=n).all(|i| ends.tops[i] == 30.0 * i as f32) && ends.own.iter().all(|h| *h == 30.0), "{was} to {now}: {ends:?}");
            assert!(ends.gone.iter().all(|g| g.1 == 0.0));
            // In between, no row begins before the one above it ends.
            for e in [0.1, 0.35, 0.5, 0.77, 0.9] {
                let p = at(&mut s, e);
                assert!((0..n).all(|i| p.own[i] >= 0.0 && p.tops[i] + p.own[i] <= p.tops[i + 1]), "{was} to {now} at {e}: {p:?}");
                for (g, (top, high)) in s.gone.iter().zip(&p.gone) {
                    assert!(top + high <= p.tops[g.before], "{was} to {now} at {e}: {p:?}");
                }
            }
        }
    }

    /// Every row moving because one did: only that one goes and comes.
    #[test]
    fn a_task_that_moves_is_the_only_one_that_does() {
        let s = slide("abcde", "acdbe").unwrap();
        let gone: Vec<char> = s.gone[0].rows.iter().map(|r| r.what).collect();
        assert_eq!(((0..5).filter(|i| s.came(*i)).collect::<Vec<_>>(), s.gone.len(), s.gone[0].before, gone), (vec![3], 1, 1, vec!['b']));
    }

    /// A second change while the first is on its way: the rows go on from
    /// where they are.
    #[test]
    fn a_change_on_the_way_goes_on_from_there() {
        let mut first = slide("abc", "ac").unwrap();
        at(&mut first, 0.5);
        // It is undone: the row comes back from as much as still showed.
        let mut back = Slide::on(Some(first), rows("ac"), to("abc"), 500.0, 2.0).unwrap();
        assert!(back.gone.is_empty() && back.came.is_empty());
        assert_eq!(*at(&mut back, 0.0).tops, [0.0, 30.0, 45.0, 75.0]);
        assert_eq!(*at(&mut back, 1.0).tops, [0.0, 30.0, 60.0, 90.0]);
        // A task that moved, and moves again before it is there.
        let mut first = slide("abcd", "acdb").unwrap();
        let mid = at(&mut first, 0.5);
        let mut next = Slide::on(Some(first), rows("acdb"), to("bacd"), 500.0, 2.0).unwrap();
        assert_eq!(at(&mut next, 0.0).tops[4], mid.tops[4]);
        assert_eq!(*at(&mut next, 1.0).tops, [0.0, 30.0, 60.0, 90.0, 120.0]);
    }

    /// The line for a new task empties a moment after its task came, and is
    /// lower then: nothing begins again, and nothing jumps.
    #[test]
    fn a_row_that_changes_on_the_way_stops_nothing() {
        let with = |now: &str, high: f32| -> Vec<To> { to(now).into_iter().map(|t| if t.key == 'e' as u64 { To { high, still: true, ..t } } else { t }).collect() };
        let mut stood = rows("abe");
        stood[2].high = 44.0;
        let mut s = Slide::on(None, stood, with("abxe", 44.0), 500.0, 2.0).unwrap();
        let mid = at(&mut s, 0.4);
        let s = Slide::on(Some(s), rows("abxe"), with("abxe", 30.0), 500.0, 2.0).unwrap();
        assert_eq!((s.far, &s.at.tops[..4], s.at.own[3]), (0.4, &mid.tops[..4], 30.0));
        assert!(s.came(2));
        // A row that got a second line meanwhile grows from where it is.
        let mut tall = with("abxe", 30.0);
        tall[0].high = 44.0;
        let s = Slide::on(Some(s), rows("abxe"), tall, 500.0, 2.0).unwrap();
        assert_eq!(s.at.own[0], 30.0);
    }

    /// A list sorted another way whirls about.
    #[test]
    fn a_list_in_another_order_only_changes() {
        assert!(slide("abcdefghijklmnop", "ponmlkjihgfedcba").is_none());
        assert!(slide("abc", "abc").is_none());
    }

    /// A section of a thousand tasks that folds takes no longer to clear
    /// the view than one of ten.
    #[test]
    fn a_long_run_moves_only_as_far_as_can_be_seen() {
        let was: Vec<Row<u64>> = (0..1002).map(|k| Row { key: k, high: 30.0, what: k }).collect();
        let now = [0, 1001].map(|key| To { key, high: 30.0, still: false });
        let s = Slide::on(None, was, now.into(), 500.0, 1.0).unwrap();
        assert_eq!(*s.at.tops, [0.0, 530.0, 560.0]);
    }

    /// A tick that begins before there is a colour to see it on.
    #[test]
    fn a_circle_fills_before_its_tick_is_whole() {
        assert_eq!(Tick::at(0.0), Tick { fill: 0.0, mark: 0.0, line: 0.0 });
        assert_eq!(Tick::at(1.0), Tick::DONE);
        for n in 0..100 {
            let t = Tick::at(n as f32 / 100.0);
            assert!(t.mark == 0.0 || t.fill > 0.9, "{t:?}");
            assert!(t.mark < 1.0 || t.fill == 1.0, "{t:?}");
        }
    }
}
