//! What Tickbox draws itself: Todoist's circles and colours on Olo's
//! grounds, the small marks of a row's second line, and that line.

use jiff::Zoned;
use olo_kit::{Bounds, FontWeight, Hsla, Painter, PathBuilder, Pixels, Point, SharedString, point, px, size, style, widgets::sidebar::paint_dot};
use olo_theme::{Hue, Palette, Rgba, ThemeMode};
use tickbox_core::{
    Id, World,
    model::Task,
    places::{Nearness, nearness},
};

use crate::{
    motion::{Tick, swept},
    signs::P,
    sizes::sized,
    words::{self, w},
};

/// The completion circle, and where it and the title stand in a row.
pub const CHECK: f32 = 18.0;
pub const CHECK_X: f32 = 16.0;
pub const TEXT_X: f32 = CHECK_X + CHECK + 10.0;
/// One level of subtasks: their circles stand under the title above them.
pub const INDENT: f32 = TEXT_X - CHECK_X;

/// `points` as a whole number of device pixels, one at the least.
pub fn whole(g: &Painter, points: f32) -> f32 {
    (points * g.scale_factor()).round().max(1.0) / g.scale_factor()
}

pub fn plain() -> olo_kit::Font {
    style::ui_font(FontWeight::NORMAL)
}

pub fn bold() -> olo_kit::Font {
    style::ui_font(FontWeight::BOLD)
}

/// Todoist's colour of this name, moved until it can be told from the
/// ground it is on.
pub fn colour(name: &str, ground: Rgba) -> Rgba {
    let [r, g, b] = words::COLOURS.iter().find(|c| c.0 == name).map_or([0x80; 3], |c| c.2);
    olo_theme::readable([r, g, b, 255], ground, 2.2)
}

/// A priority's colour, 1 the most urgent.
pub fn priority(p: u8, ground: Rgba, pal: &Palette) -> Rgba {
    match p {
        1 => olo_theme::readable([0xD1, 0x45, 0x3B, 255], ground, 3.0),
        2 => olo_theme::readable([0xEB, 0x89, 0x09, 255], ground, 2.2),
        3 => olo_theme::readable([0x24, 0x6F, 0xE0, 255], ground, 3.0),
        _ => olo_theme::mix(ground, pal.panel_text, 0.5),
    }
}

/// The ground of a word that was understood in a line: a marker pen's yellow.
/// By day it is the look's yellow made pale. (A look's yellow is dark enough to
/// read on white, and mixed with white it turns to khaki.)
pub fn understood(p: &Palette) -> Hsla {
    let yellow = p.hue(olo_theme::Hue::Yellow);
    match p.mode {
        ThemeMode::Light => Hsla { s: 0.95, l: 0.81, ..style::c(yellow) },
        ThemeMode::Dark => style::c(olo_theme::mix(p.document_background, yellow, 0.36)),
    }
}

/// A line between rows, on the document's ground.
pub fn rule(p: &Palette) -> Hsla {
    style::c(olo_theme::mix(p.document_background, p.panel_text, if p.mode == ThemeMode::Light { 0.13 } else { 0.2 }))
}

/// A line between two tasks: there to follow, not to see.
pub fn between(p: &Palette) -> Hsla {
    style::c(olo_theme::mix(p.document_background, p.panel_text, if p.mode == ThemeMode::Light { 0.075 } else { 0.11 }))
}

/// A line between the window's parts, on the panel's ground.
pub fn line(p: &Palette) -> Hsla {
    style::c(olo_theme::mix(p.panel_background, p.panel_text, 0.22))
}

pub fn disc(g: &mut Painter, middle: Point<Pixels>, across: f32, c: Hsla) {
    let b = style::snap_centred(g, middle, across, across);
    g.paint_quad(olo_kit::fill(b, c).corner_radii(b.size.width / 2.0));
}

/// The circle that completes a task, `across` wide: a ring and a pale
/// fill in its priority's colour. Without a priority the ring is thinner,
/// so that it says so without its colour too. `done` says whether it is
/// completed, or how far that is drawn.
pub fn check(g: &mut Painter, middle: Point<Pixels>, across: f32, p: u8, done: impl Into<Tick>, ground: Rgba, pal: &Palette) {
    let hue = priority(p, ground, pal);
    let done: Tick = done.into();
    disc(g, middle, across, style::c(hue));
    // (It fills from the ring inwards, up to the last whole pixel.)
    let ring = whole(g, if p < 4 { 2.0 } else { 1.5 });
    let pale = (across - 2.0 * ring) * (1.0 - done.fill);
    if pale * g.scale_factor() >= 2.0 {
        disc(g, middle, pale, style::c(if p < 4 { olo_theme::mix(ground, hue, 0.12) } else { ground }));
    }
    if done.mark > 0.0 {
        let k = across / CHECK;
        let mark = Bounds { origin: point(middle.x - px(4.5 * k), middle.y - px(3.5 * k)), size: size(px(9.0 * k), px(7.0 * k)) };
        // (Cut out of the circle: the ground's own colour, which the circle
        // stands out from in every theme.)
        swept(g, mark, done.mark, |g, drawn| {
            if drawn {
                style::check_mark(g, mark, style::c(ground));
            }
        });
    }
}

/// A line of a title with its looks, in `room`: in its ink, and in the
/// quiet one with a line through it as far as the task is completed. One
/// that is cut has the whole of it in a tip.
#[allow(clippy::too_many_arguments)]
pub fn title(g: &mut Painter, rich: &crate::markdown::Rich, x: Pixels, cy: Pixels, points: f32, room: Pixels, (ink, quiet): (Hsla, Hsla), done: Tick) {
    let para = |done: bool| rich.one_line(points, &plain(), if done { quiet } else { ink }, f32::from(room).max(0.0), done);
    let (one, cut) = para(done.line >= 1.0);
    let at = point(x, style::snap_coord(g, cy - px(one.h / 2.0)));
    let b = Bounds { origin: at, size: size(px(one.w), px(one.h)) };
    swept(g, b, done.line, |g, done| para(done).0.paint(g, at));
    if cut {
        olo_kit::cut::note(g, rich.text.clone().into(), b);
    }
}

/// One line of a task's title, with a line through it as far as the task is
/// completed: in its ink, and in the quiet one from there on.
#[allow(clippy::too_many_arguments)]
pub fn struck(g: &mut Painter, x: Pixels, cy: Pixels, said: &str, points: f32, room: Pixels, (ink, quiet): (Hsla, Hsla), done: Tick) {
    let wide = px(style::text_width_app(said, points, &plain())).min(room);
    let line = Bounds { origin: point(x, cy - px(points / 2.0)), size: size(wide, px(points)) };
    swept(g, line, done.line, |g, done| {
        let ink = if done { quiet } else { ink };
        let at = style::label_fit(g, x, cy, style::Align::Left, said.to_owned(), points, plain(), ink, room);
        if done {
            style::hline(g, at.left(), at.right(), at.center().y, ink);
        }
    });
}

/// A check mark in the circle the pointer is on: what a click does.
pub fn check_over(g: &mut Painter, middle: Point<Pixels>, across: f32, p: u8, ground: Rgba, pal: &Palette) {
    let k = across / CHECK;
    let mark = Bounds { origin: point(middle.x - px(4.0 * k), middle.y - px(3.0 * k)), size: size(px(8.0 * k), px(6.0 * k)) };
    style::check_mark(g, mark, style::c(priority(p, ground, pal)));
}

/// The most a project's name takes at a row's end, with its sign.
pub const PROJECT: f32 = 203.0;

/// A project's name with its sign at its end, up against `end`: the signs
/// stand under each other. In a narrow list the sign says it alone. Gives
/// back where it begins.
pub fn project_at(g: &mut Painter, end: Pixels, cy: Pixels, wide: Pixels, home: &Home, ground: Rgba, quiet: Hsla) -> Pixels {
    home.sign(g, end - px(11.0), cy, ground);
    let end = end - px(MARK);
    if wide < px(420.0) {
        return end;
    }
    let room = px((f32::from(wide) * 0.28).clamp(84.0, 180.0));
    // (On the line of the title beside it, which is larger. Each centred on
    // its own, they stood a pixel apart.)
    let z = sized();
    let cy = style::baseline_at(g, cy, z.plain()) - px(z.detail() * style::CAP_HEIGHT / 2.0);
    style::label_fit(g, end, cy, style::Align::Right, home.name.clone(), z.detail(), plain(), quiet, room).left() - px(olo_kit::metrics::SPACING)
}

/// The middle of the capitals of text of `points` that is drawn at `cy`.
/// Text stands on a whole device pixel, so that is up to half of one away,
/// and a sign that is put there doesn't stand a whole one off its name.
pub fn level(g: &Painter, cy: Pixels, points: f32) -> Pixels {
    style::baseline_at(g, cy, points) - px(points * style::CAP_HEIGHT / 2.0)
}

pub fn dot(g: &mut Painter, middle: Point<Pixels>, c: Rgba) {
    disc(g, middle, 7.0, style::c(c));
}

/// A project's mark: its picture, else a dot, in its colour.
pub fn project(g: &mut Painter, icon: Bounds<Pixels>, sign: Option<&str>, color: &str, ground: Rgba, p: &Palette) {
    let c = colour(color, ground);
    if !sign.is_some_and(|s| crate::signs::paint(g, icon, s, style::c(c), ground)) {
        big_dot(g, icon, c, p);
    }
}

pub fn big_dot(g: &mut Painter, icon: Bounds<Pixels>, c: Rgba, p: &Palette) {
    paint_dot(g, icon, c, p);
}

pub fn stroke(g: &mut Painter, w: f32, ink: Hsla, pts: &[(f32, f32)], o: Point<Pixels>) {
    let mut path = PathBuilder::stroke(px(w));
    let h = w / 2.0;
    for (i, (x, y)) in pts.iter().enumerate() {
        let at = point(o.x + px(x + h), o.y + px(y + h));
        if i == 0 { path.move_to(at) } else { path.line_to(at) }
    }
    if let Ok(path) = path.build() {
        g.paint_path(path, ink);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mark {
    Comments,
    Date,
    Repeat,
    Waiting,
    Deadline,
    Flag,
    NoFlag,
    Sub,
    Bell,
    Clock,
    Pin,
    Plus,
    Cross,
    Up,
    Down,
    More,
    Clip,
    Fold,
    Unfold,
    Back,
    On,
    Lock,
    Loupe,
    Link,
    People,
}

/// How wide a mark of the second line is, with the gap after it.
pub const MARK: f32 = 15.0;

const LINE: f32 = 1.0;
/// What says something of a task is drawn in lines, on a grid of 12. Only
/// a flag is filled: it has its priority's colour, as a dot has its
/// project's and a tag its label's.
const DRAWN: &[(Mark, &[P])] = &[
    (Mark::Comments, &[P::Line(LINE, "M3 1 L8 1 C9.1 1 10 1.9 10 3 L10 6 C10 7.1 9.1 8 8 8 L6 8 L3 10.5 L3 8 C1.9 8 1 7.1 1 6 L1 3 C1 1.9 1.9 1 3 1 Z")]),
    (Mark::Date, &[P::Line(LINE, "M3 2 L8 2 C9.1 2 10 2.9 10 4 L10 8 C10 9.1 9.1 10 8 10 L3 10 C1.9 10 1 9.1 1 8 L1 4 C1 2.9 1.9 2 3 2 Z M1 5 L10 5 M3 0 L3 2 M8 0 L8 2")]),
    (Mark::Repeat, &[P::Line(LINE, "M1 5 C1.4 2.7 3.3 1 5.5 1 C7.4 1 9 2 9.8 3.8 M10 1 L10 4 L7 4"), P::Line(LINE, "M10 6 C9.6 8.3 7.7 10 5.5 10 C3.6 10 2 9 1.2 7.2 M1 10 L1 7 L4 7")]),
    (Mark::Waiting, &[P::Line(LINE, "M5 7 L5 1 M2 4 L5 1 L8 4 M1 8 L1 9 C1 9.6 1.4 10 2 10 L8 10 C8.6 10 9 9.6 9 9 L9 8")]),
    (Mark::Deadline, &[P::Line(LINE, "M5.5 1 C8 1 10 3 10 5.5 C10 8 8 10 5.5 10 C3 10 1 8 1 5.5 C1 3 3 1 5.5 1 Z"), P::Disc(5.5, 5.5, 1.75)]),
    (Mark::Flag, &[P::Line(LINE, "M2 1 L2 11"), P::Fill("M2 0.5 L10.5 0.5 L8.5 4 L10.5 7.5 L2 7.5 Z")]),
    (Mark::NoFlag, &[P::Line(LINE, "M2 11 L2 1 L10 1 L8 4 L10 7 L2 7")]),
    (Mark::Sub, &[P::Line(LINE, "M1 0 L1 5 C1 6.4 2.1 7.5 3.5 7.5 L5 7.5"), P::Line(LINE, "M7.5 5 C8.9 5 10 6.1 10 7.5 C10 8.9 8.9 10 7.5 10 C6.1 10 5 8.9 5 7.5 C5 6.1 6.1 5 7.5 5 Z")]),
    (Mark::Bell, &[P::Line(LINE, "M1 8 C2 7 2 6 2 4.5 C2 2.5 3.5 1 5.5 1 C7.5 1 9 2.5 9 4.5 C9 6 9 7 10 8 Z M4 10 C4.8 11 6.2 11 7 10")]),
    (Mark::Clock, &[P::Line(LINE, "M5.5 1 C8 1 10 3 10 5.5 C10 8 8 10 5.5 10 C3 10 1 8 1 5.5 C1 3 3 1 5.5 1 Z M5 3 L5 6 L8 6")]),
    (Mark::Pin, &[P::Line(LINE, "M5.5 11 C3 8 2 6.3 2 4.5 C2 2.5 3.5 1 5.5 1 C7.5 1 9 2.5 9 4.5 C9 6.3 8 8 5.5 11 Z"), P::Disc(5.5, 4.5, 1.25)]),
    (
        Mark::Clip,
        &[P::Line(
            LINE,
            "M9.5 5 L5.4 9.1 C4.2 10.3 2.6 10.3 1.6 9.3 C0.6 8.3 0.6 6.8 1.7 5.7 L6 1.4 C6.8 0.6 8 0.6 8.7 1.3 C9.4 2 9.4 3.1 8.6 3.9 L4.5 8 C4.1 8.4 3.5 8.4 3.1 8 C2.7 7.6 2.7 7 3.1 6.6 L6.5 3.2",
        )],
    ),
    (Mark::Loupe, &[P::Line(1.5, "M4.75 1 C6.8 1 8.5 2.7 8.5 4.75 C8.5 6.8 6.8 8.5 4.75 8.5 C2.7 8.5 1 6.8 1 4.75 C1 2.7 2.7 1 4.75 1 Z M7.5 7.5 L11 11")]),
    (Mark::Lock, &[P::Line(LINE, "M3 5 L7 5 C7.6 5 8 5.4 8 6 L8 9 C8 9.6 7.6 10 7 10 L3 10 C2.4 10 2 9.6 2 9 L2 6 C2 5.4 2.4 5 3 5 Z M3 5 L3 3 C3 1.9 3.9 1 5 1 C6.1 1 7 1.9 7 3 L7 5")]),
    (
        Mark::Link,
        &[
            P::Line(LINE, "M5 3.5 L6.3 2.2 C7.3 1.2 8.8 1.2 9.8 2.2 C10.8 3.2 10.8 4.7 9.8 5.7 L8 7.5 C7 8.5 5.5 8.5 4.5 7.5"),
            P::Line(LINE, "M6 8.5 L4.7 9.8 C3.7 10.8 2.2 10.8 1.2 9.8 C0.2 8.8 0.2 7.3 1.2 6.3 L3 4.5 C4 3.5 5.5 3.5 6.5 4.5"),
        ],
    ),
    (
        Mark::People,
        &[
            P::Line(LINE, "M4 1 C5.1 1 6 1.9 6 3 C6 4.1 5.1 5 4 5 C2.9 5 2 4.1 2 3 C2 1.9 2.9 1 4 1 Z M0 10 C0 8 1.5 7 4 7 C6.5 7 8 8 8 10"),
            P::Line(LINE, "M8 1.2 C8.9 1.4 9.5 2.1 9.5 3 C9.5 3.9 8.9 4.6 8 4.8 M9.5 7.3 C10.5 7.8 11 8.7 11 10"),
        ],
    ),
];
/// A label's tag, on the same grid.
const TAG: &[P] = &[
    P::Fill("M4.4 1.5 L9.5 1.5 C10.3 1.5 11 2.2 11 3 L11 8 C11 8.8 10.3 9.5 9.5 9.5 L4.4 9.5 C4 9.5 3.7 9.3 3.4 9 L0.9 6.2 C0.5 5.8 0.5 5.2 0.9 4.8 L3.4 2 C3.7 1.7 4 1.5 4.4 1.5 Z"),
    P::Hole(4.25, 5.5, 1.0),
];

/// The drawings and what they are called, for the test that reads them.
#[cfg(test)]
pub fn drawings() -> impl Iterator<Item = (&'static str, &'static [P])> {
    DRAWN.iter().map(|d| ("a mark", d.1)).chain([("a tag", TAG)])
}

/// A mark of 11 points, its left at `left` and its middle at `cy`.
pub fn mark(g: &mut Painter, k: Mark, left: Pixels, cy: Pixels, ink: Hsla) {
    let w = whole(g, 1.0);
    let o = point(style::snap_coord(g, left), style::snap_coord(g, cy - px(6.0)));
    if let Some((_, pieces)) = DRAWN.iter().find(|d| d.0 == k) {
        // (Half a line in, so that a straight one covers whole pixels.)
        crate::signs::draw(g, point(o.x + px(w / 2.0), o.y + px(w / 2.0)), 1.0, pieces, ink, ink);
        return;
    }
    let mut s = |pts: &[(f32, f32)]| stroke(g, w, ink, pts, o);
    match k {
        Mark::Plus => {
            s(&[(5.0, 1.0), (5.0, 11.0)]);
            s(&[(0.0, 6.0), (10.0, 6.0)]);
        }
        Mark::Cross => {
            s(&[(1.0, 2.0), (9.0, 10.0)]);
            s(&[(9.0, 2.0), (1.0, 10.0)]);
        }
        Mark::Up => s(&[(1.0, 8.0), (5.0, 4.0), (9.0, 8.0)]),
        Mark::Down | Mark::Unfold => s(&[(1.0, 4.0), (5.0, 8.0), (9.0, 4.0)]),
        Mark::Fold | Mark::On => s(&[(3.0, 2.0), (7.0, 6.0), (3.0, 10.0)]),
        Mark::Back => s(&[(7.0, 2.0), (3.0, 6.0), (7.0, 10.0)]),
        Mark::More => {
            for x in [1.5, 5.5, 9.5] {
                let b = style::snap_centred(g, point(left + px(x), cy), 2.5, 2.5);
                g.paint_quad(olo_kit::fill(b, ink).corner_radii(b.size.width / 2.0));
            }
        }
        _ => {}
    }
}

/// A label's tag in its colour, `across` wide.
pub fn tag(g: &mut Painter, left: Pixels, cy: Pixels, across: f32, c: Rgba, ground: Rgba) {
    let k = across / 12.0;
    let o = point(style::snap_coord(g, left), style::snap_coord(g, cy - px(5.5 * k)));
    crate::signs::draw(g, o, k, TAG, style::c(c), style::c(ground));
}

pub fn today_wide(said: &str) -> f32 {
    (style::text_width_app(said, sized().plain(), &bold()) + 10.0).max(sized().grown(18.0, 1.5))
}

/// Today's number, in a pill of ink round `middle`: in the calendar and
/// over Upcoming alike.
pub fn today(g: &mut Painter, middle: Point<Pixels>, said: &str, p: &Palette) {
    let r = style::snap_centred(g, middle, today_wide(said), sized().grown(18.0, 1.5));
    g.paint_quad(olo_kit::fill(r, style::c(p.document_text)).corner_radii(r.size.height / 2.0));
    style::label(g, r.center().x, middle.y, style::Align::Center, said.to_owned(), sized().plain(), bold(), style::c(p.document_background));
}

/// A person's picture, or their first letter in a circle of their own
/// hue, `across` wide.
/// Its tip is `said`, which begins with their name.
pub fn person(g: &mut Painter, middle: Point<Pixels>, across: f32, name: &str, said: &str, ground: Rgba) {
    let it = olo_kit::person::Someone { handle: name.to_owned().into(), name: name.to_owned().into(), tip: said.to_owned().into() };
    let b = olo_kit::person::mark(g, middle, across, &it, ground);
    if let Some(face) = crate::faces::picture(g, name, b) {
        olo_kit::person::picture(g, b, 0, name, Some(&face), false);
    }
}

/// One thing the second line of a row says.
#[derive(Debug, Clone, PartialEq, Hash)]
pub enum Fact {
    Refused,
    Date {
        said: String,
        repeats: bool,
        at: Option<Nearness>,
    },
    Deadline {
        said: String,
        late: bool,
    },
    /// How long it takes, when no date says it.
    Long(String),
    /// Those done, all of them, and on a card with open ones whether these
    /// are folded: a row has its arrow before the circle.
    Subtasks(usize, usize, Option<bool>),
    Comments(usize),
    Reminder,
    /// The description has one: a title shows its own.
    Link,
    Label(String, String),
    Project(Home),
    Note(String),
}

impl Fact {
    /// How wide it is on the second line, all of it.
    fn wide(&self) -> f32 {
        let text = |t: &str| style::text_width_app(t, sized().detail(), &plain()).ceil();
        match self {
            Fact::Refused => 16.0 + text(&w("Todoist refused the last change")),
            Fact::Date { said, .. } if said.is_empty() => MARK - 4.0,
            Fact::Date { said, .. } | Fact::Deadline { said, .. } | Fact::Long(said) => MARK + text(said),
            Fact::Subtasks(done, all, arrow) => MARK + text(&format!("{done}/{all}")) + if arrow.is_some() { ARROW } else { 0.0 },
            Fact::Comments(n) => MARK + text(&n.to_string()),
            Fact::Reminder | Fact::Link => MARK - 4.0,
            Fact::Label(name, _) => MARK + text(name),
            Fact::Project(home) => MARK + text(&home.name),
            Fact::Note(_) => NOTE,
        }
    }
}

/// What of a second line a click is for: the date, which it changes, and
/// the count of subtasks, which it shows or hides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Part {
    Date,
    Subtasks,
    /// The description under a section's name.
    About,
}

impl Part {
    fn is(self, f: &Fact) -> bool {
        match self {
            Part::Date => matches!(f, Fact::Date { .. }),
            Part::Subtasks => matches!(f, Fact::Subtasks(..)),
            Part::About => false,
        }
    }
}

/// Where a part stands on a second line with this much room, from where
/// that begins.
pub fn part_in(facts: &[Fact], part: Part, room: f32) -> Option<(f32, f32)> {
    let mut x = 0.0;
    for f in facts {
        let mut wide = f.wide();
        // (Without room for its date a deadline is its mark.)
        if matches!(f, Fact::Deadline { .. }) && x + wide > room {
            wide = 10.0;
        }
        if part.is(f) {
            return (part == Part::Date || x + wide <= room).then_some((x, x + wide));
        }
        x += wide + APART;
    }
    None
}

/// Which of these parts of a second line, that begins at `x` with its
/// middle at `cy`, a point is on.
pub fn part_at(facts: &[Fact], parts: &[Part], at: Point<Pixels>, x: Pixels, right: Pixels, cy: Pixels) -> Option<Part> {
    let high = f32::from(at.y - cy).abs() <= sized().detail() / 2.0 + 4.0;
    let on = |p: &Part| part_in(facts, *p, f32::from(right - x)).is_some_and(|(from, to)| (from - 4.0..=to + 4.0).contains(&f32::from(at.x - x)));
    parts.iter().copied().filter(|_| high).find(on)
}

/// Tells agents of the parts that a click is for, and with the count of
/// subtasks whether these are `folded`.
pub fn tell_parts(g: &mut Painter, facts: &[Fact], parts: &[Part], folded: bool, x: Pixels, right: Pixels, cy: Pixels) {
    for part in parts {
        let Some((from, to)) = part_in(facts, *part, f32::from(right - x)) else { continue };
        let it: Vec<Fact> = facts.iter().filter(|f| part.is(f)).cloned().collect();
        // (A date with only the sign for a repeat has no words.)
        let name = Some(said(&it)).filter(|s| !s.is_empty()).unwrap_or_else(|| w("Date").into());
        let high = sized().detail() + 6.0;
        let bounds = Bounds { origin: point(x + px(from), cy - px(high / 2.0)), size: size((px(to - from)).min(right - x - px(from)), px(high)) };
        let (role, checked) = if *part == Part::Date { ("Link", None) } else { ("ToggleButton", Some(!folded)) };
        g.agent(olo_kit::agent::Node { role, name: Some(name.into()), bounds, enabled: true, clickable: true, checked, ..Default::default() });
    }
}

/// The ground under a part that the pointer is on, no further than
/// `right`.
#[allow(clippy::too_many_arguments)]
pub fn part_over(g: &mut Painter, facts: &[Fact], part: Part, x: Pixels, right: Pixels, cy: Pixels, ground: Rgba, p: &Palette) {
    let Some((from, to)) = part_in(facts, part, f32::from(right - x)) else { return };
    let (left, end) = (x + px(from - 4.0), (x + px(to + 4.0)).min(right));
    let r = style::snap_centred(g, point((left + end) / 2.0, cy), f32::from(end - left), sized().detail() + 6.0);
    g.paint_quad(olo_kit::fill(r, style::c(style::hovered_ground(p, ground))).corner_radii(px(olo_kit::metrics::CARD_RADIUS)));
}

/// A label's name is never cut to a letter or two.
const NAME: f32 = 48.0;

/// How many labels with names so wide stand in `room`, with a count of the
/// others. The last one's name may be cut.
fn labels_in(names: &[f32], room: f32, count: impl Fn(usize) -> f32) -> usize {
    let fits = |n: &usize| {
        let before: f32 = names[..n.saturating_sub(1)].iter().map(|w| MARK + w + APART).sum();
        let last = if *n > 0 { MARK + names[n - 1].min(NAME) + APART } else { 0.0 };
        let others = names.len() - n;
        before + last + if others > 0 { count(others) } else { -APART } <= room
    };
    (0..=names.len()).rev().find(fits).unwrap_or(0)
}

/// The room a description needs to be worth its place.
const NOTE: f32 = 90.0;
/// Between two facts.
const APART: f32 = 12.0;
/// The arrow after a count of subtasks, with the gap before it.
const ARROW: f32 = 13.0;

/// The facts on lines of `room`, `most` of them, for a card. A description
/// takes what is left of a line and none of its own.
pub fn flow(facts: &[Fact], room: f32, most: usize) -> Vec<Vec<Fact>> {
    let mut lines: Vec<Vec<Fact>> = Vec::new();
    let mut x = 0.0;
    for f in facts {
        let wide = f.wide();
        let fits = x + wide <= room;
        if !fits && matches!(f, Fact::Note(_)) && !lines.is_empty() {
            continue;
        }
        if lines.is_empty() || !fits && lines.len() < most {
            lines.push(Vec::new());
            x = 0.0;
        }
        x += wide + APART;
        lines.last_mut().expect("just made").push(f.clone());
    }
    lines
}

/// The ink of a date this near: Todoist's four colours, in Olo's hues.
pub fn near_ink(n: Nearness, p: &Palette) -> Hsla {
    match n {
        Nearness::Overdue => style::c(p.hue_text(Hue::Red)),
        Nearness::Today => style::c(p.hue_text(Hue::Green)),
        Nearness::Tomorrow => style::c(p.hue_text(Hue::Brown)),
        Nearness::ThisWeek => style::c(p.hue_text(Hue::Purple)),
        Nearness::Later => style::secondary_text(p),
    }
}

/// What a task's second line says, in its order. `day` is the day the
/// list's own heading names: a date that says only that is left out.
#[allow(clippy::too_many_arguments)]
pub fn facts(world: &World, t: &Task, now: &Zoned, kids: (usize, usize), refused: bool, day: Option<jiff::civil::Date>, comments: usize, bell: bool) -> Vec<Fact> {
    let mut out = Vec::new();
    if refused {
        out.push(Fact::Refused);
    }
    if t.checked {
        return out;
    }
    let mut long = t.duration.map(words::duration);
    if t.closing {
        out.push(Fact::Date { said: w("Next date comes with the next sync").to_string(), repeats: true, at: Some(Nearness::Later) });
    } else if let Some(d) = &t.due {
        let tz = now.time_zone();
        // (Under “Friday 25 December” the row needs only the time.)
        let under = d.at.as_ref().is_some_and(|a| Some(a.day(tz)) == day);
        let said = match d.at.as_ref().and_then(|a| a.time(tz)) {
            Some(at) if under => Some(words::time(at)),
            _ if under => None,
            _ => Some(words::due(d, now)),
        };
        let said = said.map(|s| long.take().map_or(s.clone(), |l| format!("{s} ({l})")));
        if said.is_some() || d.recurring {
            out.push(Fact::Date { said: said.unwrap_or_default(), repeats: d.recurring, at: d.at.as_ref().map(|a| nearness(a, now)) });
        }
    }
    out.extend(long.map(Fact::Long));
    if let Some(d) = t.deadline {
        out.push(Fact::Deadline { said: words::day(d, now.date()), late: d < now.date() });
    }
    if kids.1 > 0 {
        out.push(Fact::Subtasks(kids.0, kids.1, None));
    }
    if comments > 0 {
        out.push(Fact::Comments(comments));
    }
    if bell {
        out.push(Fact::Reminder);
    }
    if crate::markdown::has_link(&t.description) {
        out.push(Fact::Link);
    }
    for l in &t.labels {
        out.push(Fact::Label(l.clone(), world.label(l).map_or_else(|| "charcoal".into(), |l| l.color.clone())));
    }
    if let Some(first) = t.description.lines().map(str::trim).find(|l| !l.is_empty()) {
        out.push(Fact::Note(crate::markdown::plain(first)));
    }
    out
}

/// As much of a description as a tip shows, without its marks. The first
/// line is what stands under the name of what it describes.
pub fn gist(description: &str) -> String {
    const MOST: usize = 600;
    let lines: Vec<String> = description.lines().map(|l| crate::markdown::plain(l.trim())).filter(|l| !l.is_empty()).collect();
    let all = lines.join("\n");
    match all.char_indices().nth(MOST) {
        Some((at, _)) => format!("{}…", all[..at].trim_end()),
        None => all,
    }
}

/// The room that line takes.
pub fn about_high() -> f32 {
    sized().grown(16.0, 1.5)
}

/// The first line of a [`gist`] from `x` on, its middle at `cy`. All of it
/// is in a tip when that is more than what shows.
pub fn about(g: &mut Painter, gist: &str, x: Pixels, right: Pixels, cy: Pixels, ink: Hsla) -> Bounds<Pixels> {
    let first = gist.lines().next().unwrap_or_default();
    let room = (right - x).max(px(0.0));
    let at = style::label_fit(g, x, cy, style::Align::Left, first.to_owned(), sized().detail(), plain(), ink, room);
    if gist.len() > first.len() || px(about_wide(gist)) > room {
        // (Over the kit's own, which has only the line.)
        olo_kit::cut::note(g, gist.to_owned().into(), at);
    }
    at
}

/// What agents are told of it: all of it, and whether a click changes it.
pub fn about_node(gist: &str, at: Bounds<Pixels>, opens: bool) -> olo_kit::agent::Node {
    olo_kit::agent::Node { role: if opens { "Button" } else { "Text" }, name: Some(gist.to_owned().into()), bounds: at, enabled: true, clickable: opens, ..Default::default() }
}

/// How wide the line is, all of it.
pub fn about_wide(gist: &str) -> f32 {
    style::text_width_app(gist.lines().next().unwrap_or_default(), sized().detail(), &plain()).ceil()
}

/// The tasks that have a reminder besides the one Todoist gives every
/// task with a time.
pub fn with_reminders(w: &World) -> std::collections::HashSet<Id> {
    use tickbox_core::model::Remind;
    w.reminders.values().filter(|r| r.when != Remind::Before(w.user.auto_reminder.max(0))).map(|r| r.task.clone()).collect()
}

/// The second line, from `x` on, its middle at `cy`. `selected` is the
/// one ink for all of it on a row that is selected. What doesn't fit goes:
/// labels first from the end, and “+2” says how many, then the
/// description. A deadline without room for its date keeps its mark.
#[allow(clippy::too_many_arguments)]
pub fn second_line(g: &mut Painter, facts: &[Fact], x: Pixels, right: Pixels, cy: Pixels, ground: Rgba, p: &Palette, selected: Option<Hsla>) {
    let quiet = selected.unwrap_or_else(|| style::secondary_text(p));
    let gap = px(APART);
    let mut x = x;
    let say = |g: &mut Painter, x: Pixels, text: SharedString, ink: Hsla| style::label_fit(g, x, cy, style::Align::Left, text, sized().detail(), plain(), ink, (right - x).max(px(0.0))).right();
    let wide = |text: &str| style::text_width_app(text, sized().detail(), &plain()).ceil();
    let fits = |x: Pixels, text: &str| right - x >= px(wide(text));
    let labels: Vec<&str> = facts.iter().filter_map(|f| if let Fact::Label(name, _) = f { Some(name.as_str()) } else { None }).collect();
    let others = |n: usize| format!("+{n}");
    // (Which label comes now, and how many of them there is room for.)
    let (mut nth, mut shown) = (0, None);
    for f in facts {
        if x >= right - px(8.0) {
            break;
        }
        let from = x;
        x = match f {
            Fact::Refused => {
                let ink = selected.unwrap_or_else(|| style::c(p.hue_text(Hue::Red)));
                olo_kit::widgets::error_mark(g, x, style::baseline_at(g, cy, sized().detail()));
                say(g, x + px(16.0), w("Todoist refused the last change"), ink)
            }
            Fact::Date { said, repeats, at } => {
                let ink = selected.unwrap_or_else(|| at.map_or(quiet, |a| near_ink(a, p)));
                mark(g, if *repeats { Mark::Repeat } else { Mark::Date }, x, cy, ink);
                if said.is_empty() { x + px(MARK - 4.0) } else { say(g, x + px(MARK), said.clone().into(), ink) }
            }
            Fact::Deadline { said, late } => {
                let ink = if *late { selected.unwrap_or_else(|| style::c(p.hue_text(Hue::Red))) } else { quiet };
                mark(g, Mark::Deadline, x, cy, ink);
                if fits(x + px(MARK), said) { say(g, x + px(MARK), said.clone().into(), ink) } else { x + px(10.0) }
            }
            Fact::Long(said) => {
                if !fits(x + px(MARK), said) {
                    continue;
                }
                mark(g, Mark::Clock, x, cy, quiet);
                say(g, x + px(MARK), said.clone().into(), quiet)
            }
            Fact::Subtasks(..) | Fact::Comments(_) => {
                let (which, said, arrow) = match f {
                    Fact::Subtasks(done, all, arrow) => (Mark::Sub, format!("{done}/{all}"), *arrow),
                    Fact::Comments(n) => (Mark::Comments, n.to_string(), None),
                    _ => continue,
                };
                if !fits(x + px(MARK + if arrow.is_some() { ARROW } else { 0.0 }), &said) {
                    continue;
                }
                mark(g, which, x, cy, quiet);
                let end = say(g, x + px(MARK), said.into(), quiet);
                match arrow {
                    None => end,
                    Some(folded) => {
                        mark(g, if folded { Mark::Fold } else { Mark::Unfold }, x + px(f.wide() - 10.0), cy, quiet);
                        x + px(f.wide())
                    }
                }
            }
            Fact::Reminder | Fact::Link => {
                mark(g, if *f == Fact::Link { Mark::Link } else { Mark::Bell }, x, cy, quiet);
                x + px(MARK - 4.0)
            }
            Fact::Project(home) => {
                home.sign(g, x, cy, ground);
                say(g, x + px(MARK), home.name.clone().into(), quiet)
            }
            Fact::Label(name, c) => {
                let shown = *shown.get_or_insert_with(|| labels_in(&labels.iter().map(|l| wide(l)).collect::<Vec<_>>(), f32::from(right - x), |n| wide(&others(n))));
                nth += 1;
                if nth <= shown {
                    let rest = labels.len() - shown;
                    let end = if nth == shown && rest > 0 { right - px(APART + wide(&others(rest))) } else { right };
                    tag(g, x, cy, 11.0, colour(c, ground), ground);
                    style::label_fit(g, x + px(MARK), cy, style::Align::Left, name.clone(), sized().detail(), plain(), quiet, end - x - px(MARK)).right()
                } else {
                    let said = others(labels.len() - shown);
                    if nth > shown + 1 || !fits(x, &said) {
                        continue;
                    }
                    let at = style::label(g, x, cy, style::Align::Left, said.clone(), sized().detail(), plain(), quiet);
                    olo_kit::cut::note(g, labels[shown..].join(", ").into(), at);
                    g.agent(olo_kit::agent::Node::label(said, at));
                    at.right()
                }
            }
            Fact::Note(text) => {
                if right - x < px(NOTE) {
                    break;
                }
                say(g, x, text.clone().into(), quiet)
            }
        };
        if x > from {
            x += gap;
        }
    }
}

/// What agents are told of a task beside its title, on a row and on a card:
/// its priority, which is only a colour there, its facts, and what else shows.
pub fn told(priority: u8, facts: &[Fact], home: Option<&Home>, who: Option<&str>, waiting: bool) -> Option<SharedString> {
    let mut all: Vec<String> = Vec::new();
    if priority < 4 {
        all.push(words::priority(priority).to_string());
    }
    all.extend(Some(said(facts)).filter(|s| !s.is_empty()));
    all.extend(home.map(|h| h.name.to_string()));
    all.extend(who.map(|n| crate::say!("Assigned to {}", n)));
    if waiting {
        all.push(if all.is_empty() { w("Not sent yet") } else { w("not sent yet") }.to_string());
    }
    (!all.is_empty()).then(|| all.join(", ").into())
}

/// The arrow before a task or a project that has others under it, for agents:
/// a click from `left` on, `wide` points, is on it, and `cy` is its middle.
pub fn tell_arrow(g: &mut Painter, name: String, folded: bool, left: Pixels, wide: f32, cy: Pixels) {
    let bounds = Bounds { origin: point(left, cy - px(8.0)), size: size(px(wide), px(16.0)) };
    g.agent(olo_kit::agent::Node { role: "ToggleButton", name: Some(name.into()), bounds, enabled: true, clickable: true, checked: Some(!folded), ..Default::default() });
}

/// The same facts as words, for the window's tree.
pub fn said(facts: &[Fact]) -> String {
    facts
        .iter()
        .map(|f| match f {
            Fact::Refused => w("Todoist refused the last change").to_string(),
            Fact::Date { said, repeats, .. } => {
                if *repeats {
                    crate::say!("{}, repeats", said)
                } else {
                    said.clone()
                }
            }
            Fact::Deadline { said, .. } => crate::say!("Deadline {}", said),
            Fact::Long(l) => l.clone(),
            Fact::Subtasks(d, n, _) => crate::say!("{} of {} subtasks done", d, n),
            Fact::Comments(n) => words::count(*n, "1 comment", "{n} comments"),
            Fact::Reminder => w("Reminder").to_string(),
            Fact::Link => w("Link").to_string(),
            Fact::Label(n, _) => format!("@{n}"),
            Fact::Project(home) => home.name.clone(),
            Fact::Note(t) => t.clone(),
        })
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(", ")
}

/// No word that people write is longer: it is an address.
const LONGEST: usize = 30;

/// `text` on lines no wider than `room`, `most` of them; what is left goes
/// on the last, which is cut where it is drawn. An address that is wider
/// than a line goes on on the next.
pub fn wrapped(text: &str, size: f32, font: &olo_kit::Font, room: f32, most: usize) -> Vec<String> {
    let wide = |t: &str| style::text_width_app(t, size, font);
    let mut lines: Vec<String> = vec![String::new()];
    for word in text.split_whitespace() {
        let n = lines.len();
        let last = &mut lines[n - 1];
        let tried = if last.is_empty() { word.to_owned() } else { format!("{last} {word}") };
        if last.is_empty() || n == most || wide(&tried) <= room {
            *last = tried
        } else {
            lines.push(word.to_owned())
        }
        while word.chars().count() > LONGEST && lines.len() < most {
            let last = lines.last_mut().expect("there is one");
            if wide(last) <= room {
                break;
            }
            let ends: Vec<usize> = last.char_indices().map(|c| c.0).skip(1).collect();
            let Some(at) = ends.partition_point(|i| wide(&last[..*i]) <= room).checked_sub(1).map(|k| ends[k]) else { break };
            let rest = last.split_off(at);
            lines.push(rest);
        }
    }
    lines
}

/// The first letter's circle in a row.
pub const PERSON: f32 = 18.0;

/// Whose task it is, for a row: the name, in a project with others.
pub fn whose(w: &World, t: &Task) -> Option<String> {
    let who = t.responsible.as_ref()?;
    w.projects.get(&t.project).filter(|p| p.assigns())?;
    Some(w.person(who).map_or_else(|| crate::words::w("Someone").to_string(), |p| p.name))
}

/// A project's name and colour, as a row in another place has it.
pub fn project_of(w: &World, id: &Id) -> Option<(String, String)> {
    let p = w.projects.get(id)?;
    Some((if p.inbox { crate::words::w("Inbox").to_string() } else { p.name.clone() }, p.color.clone()))
}

/// The project a task is in, as a row in another place has it.
#[derive(Debug, Clone, PartialEq, Hash)]
pub struct Home {
    pub name: String,
    color: String,
    icon: Option<String>,
}

impl Home {
    pub fn of(w: &World, id: &Id) -> Option<Home> {
        let (name, color) = project_of(w, id)?;
        // (The Inbox has no picture of its own in Todoist.)
        let icon = w.projects.get(id).filter(|p| !p.inbox).and_then(|p| p.icon.clone()).filter(|i| crate::signs::known(i));
        Some(Home { name, color, icon })
    }

    /// Its picture, else a dot in the middle of the same place: as wide as
    /// the other signs of a line, from `left` on.
    pub fn sign(&self, g: &mut Painter, left: Pixels, cy: Pixels, ground: Rgba) {
        let (middle, c) = (point(left + px(5.5), cy), colour(&self.color, ground));
        let r = style::snap_centred(g, middle, PICTURE, PICTURE);
        if !self.icon.as_ref().is_some_and(|i| crate::signs::paint(g, r, i, style::c(c), ground)) {
            dot(g, middle, c);
        }
    }
}

/// How wide a project's picture is beside small text.
const PICTURE: f32 = 12.0;

#[cfg(test)]
mod tests {
    use super::*;

    /// With as many labels as there is room for, and room for the count of
    /// the others: a label that is left out is never left out silently.
    #[test]
    fn labels_that_do_not_fit_are_counted() {
        let count = |_: usize| 16.0;
        let names = [80.0, 80.0, 80.0];
        let all = 3.0 * (MARK + 80.0) + 2.0 * APART;
        assert_eq!(labels_in(&names, all, count), 3);
        // (The last name is cut before a label goes.)
        assert_eq!(labels_in(&names, all - 80.0 + NAME, count), 3);
        assert_eq!(labels_in(&names, all - 81.0 + NAME, count), 2);
        assert_eq!(labels_in(&names, MARK + NAME + APART + 16.0, count), 1);
        assert_eq!(labels_in(&names, MARK + NAME + APART + 15.0, count), 0);
        assert_eq!(labels_in(&[20.0], MARK + 20.0, count), 1);
        assert_eq!(labels_in(&[], 0.0, count), 0);
    }
}
