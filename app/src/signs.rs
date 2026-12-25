//! The pictures a project can have in place of its dot. Their names are
//! Todoist's; the drawings are Tickbox's own, on a grid of 16, in the
//! project's colour with parts cut out of it.

use olo_kit::{Bounds, Hsla, Painter, PathBuilder, Pixels, Point, SharedString, point, px, size, style};
use olo_theme::Rgba;

use crate::{marks::whole, words::w};

/// A piece of a drawing: in the project's colour, or cut out of it. Paths
/// have M, L, C and Z, as SVG writes them.
pub enum P {
    Fill(&'static str),
    Cut(&'static str),
    Line(f32, &'static str),
    Slit(f32, &'static str),
    Disc(f32, f32, f32),
    Hole(f32, f32, f32),
    Box(f32, f32, f32, f32, f32),
    Slot(f32, f32, f32, f32, f32),
}
use P::{Box, Cut, Disc, Fill, Hole, Line, Slit, Slot};

/// Todoist's name, the English one, and the drawing.
type Sign = (&'static str, &'static str, &'static [P]);

const SIGNS: &[Sign] = &[
    ("briefcase", "Briefcase", &[Line(1.5, "M5.5 5 L5.5 2.5 L10.5 2.5 L10.5 5"), Box(1.0, 5.0, 14.0, 9.0, 1.5), Slit(1.0, "M1 9.5 L15 9.5"), Box(6.5, 8.5, 3.0, 2.0, 0.5)]),
    (
        "folder",
        "Folder",
        &[Fill("M1 4 C1 3 1.5 2.5 2.5 2.5 L6 2.5 L7.5 4 L13.5 4 C14.5 4 15 4.5 15 5.5 L15 12.5 C15 13.5 14.5 14 13.5 14 L2.5 14 C1.5 14 1 13.5 1 12.5 Z"), Slit(1.0, "M1 6.5 L15 6.5")],
    ),
    ("diagram", "Diagram", &[Box(5.5, 1.0, 5.0, 4.5, 0.8), Box(1.0, 10.5, 5.0, 4.5, 0.8), Box(10.0, 10.5, 5.0, 4.5, 0.8), Line(1.25, "M8 5.5 L8 8 M3.5 10.5 L3.5 8 L12.5 8 L12.5 10.5")]),
    ("headset", "Headset", &[Line(1.5, "M2.75 9 C2.75 1 13.25 1 13.25 9"), Box(1.5, 8.0, 3.0, 5.0, 1.2), Box(11.5, 8.0, 3.0, 5.0, 1.2), Line(1.25, "M13.25 12.5 L13.25 14.5 L8.5 14.5")]),
    ("microphone", "Microphone", &[Box(5.5, 1.0, 5.0, 8.5, 2.5), Line(1.25, "M3 7.5 C3 13 13 13 13 7.5 M8 11.5 L8 14.5 M5 14.5 L11 14.5")]),
    ("flag", "Flag", &[Line(1.5, "M3.25 1 L3.25 15"), Fill("M3 1.75 L14 1.75 L11.5 5.25 L14 8.75 L3 8.75 Z")]),
    ("bullseye", "Target", &[Disc(8.0, 8.0, 7.0), Hole(8.0, 8.0, 5.5), Disc(8.0, 8.0, 4.0), Hole(8.0, 8.0, 2.75), Disc(8.0, 8.0, 1.5)]),
    ("house", "House", &[Fill("M8 1.25 L15.25 8 L13.25 8 L13.25 14.5 L2.75 14.5 L2.75 8 L0.75 8 Z"), Slot(6.5, 9.5, 3.0, 5.0, 0.0)]),
    ("heart", "Heart", &[Fill("M8 14.25 C1.5 10 0.75 7.25 0.75 5.5 C0.75 1.5 6.25 0.75 8 4 C9.75 0.75 15.25 1.5 15.25 5.5 C15.25 7.25 14.5 10 8 14.25 Z")]),
    (
        "airplane",
        "Aeroplane",
        &[Fill(
            "M8 0.75 C9 0.75 9.5 2.25 9.5 3.5 L9.5 5.75 L15.25 9.5 L15.25 11 L9.5 9.25 L9.5 12.25 L11.25 13.5 L11.25 14.75 L8 14 L4.75 14.75 L4.75 13.5 L6.5 12.25 L6.5 9.25 L0.75 11 L0.75 9.5 L6.5 5.75 L6.5 3.5 C6.5 2.25 7 0.75 8 0.75 Z",
        )],
    ),
    (
        "gift",
        "Gift",
        &[
            Line(1.25, "M8 5 C4.5 5 3.25 3.25 4.5 2 C5.75 0.75 7.5 2.25 8 5 C8.5 2.25 10.25 0.75 11.5 2 C12.75 3.25 11.5 5 8 5"),
            Box(1.0, 5.0, 14.0, 3.25, 0.5),
            Box(2.0, 9.0, 12.0, 6.0, 0.6),
            Slit(1.25, "M8 5 L8 15"),
        ],
    ),
    ("pin", "Pin", &[Fill("M4.75 1 L11.25 1 L10.5 2.75 L10.5 6 L12.75 8.75 L12.75 10 L3.25 10 L3.25 8.75 L5.5 6 L5.5 2.75 Z"), Line(1.25, "M8 10 L8 15.25")]),
    ("school_cap", "Graduation Cap", &[Fill("M8 2 L15.75 5.75 L8 9.5 L0.25 5.75 Z"), Fill("M3.5 8.5 L8 10.75 L12.5 8.5 L12.5 11.75 C10.25 14 5.75 14 3.5 11.75 Z"), Line(1.0, "M14.75 6 L14.75 11.5")]),
    ("lightbulb", "Light Bulb", &[Disc(8.0, 6.0, 5.0), Fill("M4.75 9 L11.25 9 L10.25 12 L5.75 12 Z"), Slit(0.9, "M4 12 L12 12"), Box(5.75, 12.5, 4.5, 1.25, 0.5), Box(6.5, 14.25, 3.0, 1.0, 0.5)]),
    ("star", "Star", &[Fill("M8 0.9 L9.95 5.65 L15.1 6.05 L11.2 9.4 L12.4 14.4 L8 11.7 L3.6 14.4 L4.8 9.4 L0.9 6.05 L6.05 5.65 Z")]),
    ("command_prompt", "Terminal", &[Box(1.0, 2.0, 14.0, 12.0, 1.75), Slit(1.35, "M3.75 5.25 L6.5 8 L3.75 10.75 M7.75 10.75 L12 10.75")]),
    ("laptop", "Laptop", &[Box(2.5, 2.5, 11.0, 8.5, 1.2), Slot(4.0, 4.0, 8.0, 5.5, 0.0), Fill("M0.5 12 L15.5 12 L14.5 13.75 L1.5 13.75 Z")]),
    ("envelope", "Envelope", &[Box(1.0, 3.0, 14.0, 10.5, 1.25), Slit(1.25, "M1.25 4 L8 9.25 L14.75 4")]),
    (
        "calendar",
        "Calendar",
        &[
            Line(1.5, "M4.75 0.75 L4.75 4 M11.25 0.75 L11.25 4"),
            Box(1.5, 2.5, 13.0, 12.5, 1.5),
            Slot(3.0, 6.0, 10.0, 7.5, 0.4),
            Box(4.25, 7.25, 2.0, 2.0, 0.0),
            Box(7.0, 7.25, 2.0, 2.0, 0.0),
            Box(9.75, 7.25, 2.0, 2.0, 0.0),
            Box(4.25, 10.25, 2.0, 2.0, 0.0),
            Box(7.0, 10.25, 2.0, 2.0, 0.0),
        ],
    ),
    ("person", "Person", &[Disc(8.0, 4.5, 3.4), Fill("M1.5 14.75 C1.5 6.75 14.5 6.75 14.5 14.75 Z")]),
    (
        "sofa",
        "Sofa",
        &[
            Box(3.0, 2.5, 10.0, 7.0, 1.75),
            Slit(1.0, "M3 8.25 L13 8.25"),
            Box(0.75, 6.0, 3.25, 6.5, 1.4),
            Box(12.0, 6.0, 3.25, 6.5, 1.4),
            Box(3.0, 9.0, 10.0, 3.5, 0.4),
            Slit(0.9, "M4.25 7 L4.25 9 M11.75 7 L11.75 9"),
            Line(1.25, "M3 12.25 L3 14.25 M13 12.25 L13 14.25"),
        ],
    ),
    (
        "cup_and_heat_waves",
        "Cup",
        &[
            Line(1.25, "M11.5 8.25 C15.5 7 15.5 12.5 11 11.5"),
            Fill("M1.75 7 L12 7 L12 10.5 C12 15.5 1.75 15.5 1.75 10.5 Z"),
            Line(1.15, "M4.75 5.5 C3.25 4.25 6.25 2.75 4.75 1 M8.75 5.5 C7.25 4.25 10.25 2.75 8.75 1"),
        ],
    ),
    (
        "paintpalette",
        "Palette",
        &[
            Fill("M8 1 C12.25 1 15.25 4 15.25 7.5 C15.25 10 13.25 10.75 11.5 10.4 C9.5 10 8.75 11.25 9.6 12.6 C10.4 14 9.25 15 8 15 C4 15 0.75 11.75 0.75 8 C0.75 4.25 4 1 8 1 Z"),
            Hole(4.0, 8.0, 1.25),
            Hole(5.5, 4.75, 1.25),
            Hole(9.0, 3.75, 1.25),
            Hole(12.25, 6.0, 1.25),
        ],
    ),
    ("broom", "Broom", &[Line(1.6, "M14.5 1.25 L8.75 7"), Fill("M6.75 5.5 L10.5 9.25 C10 12.25 8.25 14.25 5.5 15.25 L0.75 10.5 C3.75 9.75 5.75 8.25 6.75 5.5 Z"), Slit(1.0, "M3 12.75 L5.75 10")]),
    ("sun_max", "Sun", &[Disc(8.0, 8.0, 3.4), Line(1.4, "M8 0.75 L8 3 M8 13 L8 15.25 M0.75 8 L3 8 M13 8 L15.25 8 M2.9 2.9 L4.5 4.5 M11.5 11.5 L13.1 13.1 M2.9 13.1 L4.5 11.5 M11.5 4.5 L13.1 2.9")]),
    ("moon", "Moon", &[Fill("M6.5 1.25 C2.75 2.25 0.75 5.5 1.25 9 C1.75 12.5 4.75 15 8.25 14.85 C11.5 14.7 14.1 12.5 14.75 9.5 C9.5 12.75 3.75 7.5 6.5 1.25 Z")]),
    ("beach_umbrella", "Beach Umbrella", &[Fill("M0.75 8.5 C1 2.25 8.25 -0.5 13 3.5 C14.25 4.5 15 5.75 15.25 7 Z"), Line(1.25, "M8.25 7.5 L9.75 14.5 M1.5 14.5 L14.5 14.5")]),
    ("pizza", "Pizza", &[Fill("M0.75 3.5 C5.25 1 10.75 1 15.25 3.5 L8 15.5 Z"), Slit(1.0, "M1.75 5.5 C6 3.5 10 3.5 14.25 5.5"), Hole(5.9, 7.4, 1.2), Hole(9.9, 7.1, 1.2), Hole(8.0, 10.75, 1.1)]),
    (
        "checkmark_line_3",
        "Checklist",
        &[Line(1.35, "M0.9 3 L2.25 4.4 L4.75 1.5 M0.9 7.75 L2.25 9.15 L4.75 6.25 M0.9 12.5 L2.25 13.9 L4.75 11"), Line(1.5, "M7 3 L15.25 3 M7 7.75 L15.25 7.75 M7 12.5 L15.25 12.5")],
    ),
    ("basketball", "Ball", &[Disc(8.0, 8.0, 7.0), Slit(1.0, "M1 8 L15 8 M8 1 L8 15 M3 2.75 C6.25 6 6.25 10 3 13.25 M13 2.75 C9.75 6 9.75 10 13 13.25")]),
    ("face_smiling", "Smile", &[Disc(8.0, 8.0, 7.0), Hole(5.5, 6.25, 1.1), Hole(10.5, 6.25, 1.1), Slit(1.35, "M4.5 9.5 C6 12.75 10 12.75 11.5 9.5")]),
    (
        "dog",
        "Dog",
        &[
            Fill("M4.5 3.5 C6.5 2.5 9.5 2.5 11.5 3.5 L12.5 9 C12.25 13 10 14.75 8 14.75 C6 14.75 3.75 13 3.5 9 Z"),
            Slit(1.0, "M4.75 3 L3.4 9.25 M11.25 3 L12.6 9.25"),
            Fill("M4.25 2.75 C1.75 1.5 0.5 3.75 0.75 8 C0.9 10 2.4 10 2.9 8.5 Z"),
            Fill("M11.75 2.75 C14.25 1.5 15.5 3.75 15.25 8 C15.1 10 13.6 10 13.1 8.5 Z"),
            Hole(6.1, 7.25, 0.9),
            Hole(9.9, 7.25, 0.9),
            Slot(6.75, 9.75, 2.5, 1.75, 0.8),
        ],
    ),
    ("dollarsign", "Money", &[Line(1.75, "M11.75 5 C11 2.25 4.5 2.25 4.5 5.4 C4.5 8.75 11.75 7.25 11.75 10.6 C11.75 13.75 5 13.75 4.25 11"), Line(1.35, "M8 0.75 L8 15.25")]),
    ("smartphone", "Phone", &[Box(3.75, 0.75, 8.5, 14.5, 1.75), Slot(5.25, 2.5, 5.5, 9.5, 0.0), Hole(8.0, 13.6, 0.75)]),
    (
        "person_2",
        "People",
        &[
            Disc(11.0, 5.0, 2.5),
            Fill("M9 9 C12.5 7.5 15.5 10 15.5 14 L10 14 Z"),
            Slit(1.0, "M7 1.75 C9.5 3 9.5 6.5 8 8 C10 9 11.5 11.5 11.5 15"),
            Disc(5.5, 5.0, 2.9),
            Fill("M0.5 14.5 C0.5 7 10.5 7 10.5 14.5 Z"),
        ],
    ),
    ("chart_line_uptrend_xyaxis_in_square", "Chart", &[Box(1.0, 1.0, 14.0, 14.0, 2.0), Slit(1.0, "M4 3.5 L4 12 L12.75 12"), Slit(1.35, "M5.75 9.75 L7.75 7.25 L9.25 8.5 L12.25 4.75")]),
    (
        "laboratory_flask",
        "Flask",
        &[
            Fill("M5.5 1 L10.5 1 L10.5 2.5 L9.75 2.5 L9.75 6 L14.25 12.75 C15 14 14.25 15 13 15 L3 15 C1.75 15 1 14 1.75 12.75 L6.25 6 L6.25 2.5 L5.5 2.5 Z"),
            Cut("M7.5 2.5 L8.5 2.5 L8.5 6.4 L10.6 9.6 L5.4 9.6 L7.5 6.4 Z"),
        ],
    ),
    ("telescope", "Telescope", &[Fill("M0.75 8.5 L11 2.75 L13 6.75 L2.25 11.25 Z"), Fill("M11.9 1.75 L13.25 1 L15.6 5.75 L14.1 6.5 Z"), Line(1.35, "M8 9 L5 15 M8 9 L11 15")]),
    ("book", "Book", &[Box(2.0, 1.0, 12.0, 14.0, 1.5), Slit(1.0, "M4 12 L14 12"), Slit(1.0, "M5 1 L5 11.5")]),
    (
        "document",
        "Document",
        &[
            Fill("M2.75 2 C2.75 1.25 3.25 0.75 4 0.75 L9.5 0.75 L13.25 4.5 L13.25 14 C13.25 14.75 12.75 15.25 12 15.25 L4 15.25 C3.25 15.25 2.75 14.75 2.75 14 Z"),
            Slit(0.9, "M9 0.75 L9 5 L13.25 5"),
            Slit(1.0, "M5 8.5 L11 8.5 M5 11.5 L11 11.5"),
        ],
    ),
    (
        "sparkles",
        "Sparkles",
        &[
            Fill("M6.25 3 C6.75 7 7.75 8 11.75 8.75 C7.75 9.5 6.75 10.5 6.25 14.5 C5.75 10.5 4.75 9.5 0.75 8.75 C4.75 8 5.75 7 6.25 3 Z"),
            Fill("M12.25 0.5 C12.5 3 13 3.5 15.5 3.75 C13 4 12.5 4.5 12.25 7 C12 4.5 11.5 4 9 3.75 C11.5 3.5 12 3 12.25 0.5 Z"),
            Fill("M12.75 10.25 C12.9 12 13.25 12.4 15 12.5 C13.25 12.6 12.9 13 12.75 14.75 C12.6 13 12.25 12.6 10.5 12.5 C12.25 12.4 12.6 12 12.75 10.25 Z"),
        ],
    ),
    ("video", "Video", &[Box(0.75, 3.5, 10.0, 9.0, 1.75), Fill("M11.5 7 L15.25 4.5 L15.25 11.5 L11.5 9 Z")]),
    (
        "paintbrush",
        "Paintbrush",
        &[Fill("M14.9 1.1 C15.75 2 14 5 9.5 9.25 L6.75 6.5 C11 2 14 0.25 14.9 1.1 Z"), Fill("M5.9 7.4 L8.6 10.1 C8.5 13.75 5 15.25 0.75 14.75 C2.75 13.5 1.75 8.25 5.9 7.4 Z")],
    ),
    ("puzzlepiece_extension", "Puzzle Piece", &[Box(1.5, 4.5, 9.5, 10.0, 0.8), Disc(6.25, 3.75, 2.2), Disc(11.75, 9.5, 2.2), Hole(1.75, 9.5, 1.75)]),
    ("clock", "Clock", &[Disc(8.0, 8.0, 7.0), Slit(1.35, "M8 3.75 L8 8.25 L11 10")]),
    ("pills", "Pills", &[Fill("M2.25 7.75 L7.75 2.25 C11.5 -0.75 16.75 4.5 13.75 8.25 L8.25 13.75 C4.5 16.75 -0.75 11.5 2.25 7.75 Z"), Cut("M8.6 3.4 C11 1.75 14.25 5 12.6 7.4 L10.2 9.8 L6.2 5.8 Z")]),
    (
        "birthday_cake",
        "Cake",
        &[
            Line(1.35, "M4.75 8 L4.75 4.75 M8 8 L8 4.75 M11.25 8 L11.25 4.75"),
            Disc(4.75, 2.75, 1.15),
            Disc(8.0, 2.75, 1.15),
            Disc(11.25, 2.75, 1.15),
            Box(1.25, 7.25, 13.5, 7.75, 1.25),
            Slit(1.1, "M1.25 10.5 C3.5 13 4.5 9 6 10.5 C7.75 13 8.75 9 10.25 10.5 C12 13 13 9 14.75 10.5"),
        ],
    ),
    (
        "stethoscope",
        "Stethoscope",
        &[Line(1.35, "M2 1.5 L2 5 C2 10.25 9.25 10.25 9.25 5 L9.25 1.5 M5.6 9 L5.6 11 C5.6 16 12.75 16 12.75 11 L12.75 9.5"), Disc(12.75, 7.75, 2.2), Hole(12.75, 7.75, 0.9)],
    ),
    (
        "apple",
        "Apple",
        &[
            Fill("M8 4.5 C10.5 2.75 14.75 3.5 14.75 8 C14.75 11.75 12 15.75 10 15.25 C8.5 14.75 7.5 14.75 6 15.25 C4 15.75 1.25 11.75 1.25 8 C1.25 3.5 5.5 2.75 8 4.5 Z"),
            Fill("M7.9 3.6 C7.9 1.75 9.25 0.5 11.25 0.5 C11.25 2.5 9.9 3.6 7.9 3.6 Z"),
        ],
    ),
];

/// The names Todoist takes, in its order.
pub fn all() -> impl Iterator<Item = &'static str> {
    SIGNS.iter().map(|s| s.0)
}

/// The signs' names, for the test that finds the words.
#[cfg(test)]
pub fn names() -> impl Iterator<Item = &'static str> {
    SIGNS.iter().map(|s| s.1)
}

pub fn known(name: &str) -> bool {
    SIGNS.iter().any(|s| s.0 == name)
}

/// What the picture is called.
pub fn said(name: &str) -> SharedString {
    SIGNS.iter().find(|s| s.0 == name).map_or_else(SharedString::default, |s| w(s.1))
}

fn path(data: &str, o: Point<Pixels>, k: f32, mut path: PathBuilder) -> Option<olo_kit::Path<Pixels>> {
    let mut words = data.split_whitespace();
    let at = |x: f32, y: f32| point(o.x + px(x * k), o.y + px(y * k));
    // (A letter stands against its first figure: "M8 1".)
    let mut next: Option<char> = None;
    while let Some(word) = words.next() {
        let mut word = word;
        if let Some(c) = word.chars().next().filter(char::is_ascii_alphabetic) {
            word = &word[1..];
            next = Some(c);
            if c == 'Z' {
                path.close();
                continue;
            }
        }
        let mut n = [word.parse::<f32>().ok()?, 0.0, 0.0, 0.0, 0.0, 0.0];
        let all = if next == Some('C') { 6 } else { 2 };
        for slot in &mut n[1..all] {
            *slot = words.next()?.parse().ok()?;
        }
        match next {
            Some('M') => path.move_to(at(n[0], n[1])),
            Some('C') => path.cubic_bezier_to(at(n[4], n[5]), at(n[0], n[1]), at(n[2], n[3])),
            _ => path.line_to(at(n[0], n[1])),
        }
    }
    path.build().ok()
}

/// Draws the picture of this name in `r`, cut out in the colour of what
/// is behind it. Not one this version knows: nothing, and false.
pub fn paint(g: &mut Painter, r: Bounds<Pixels>, name: &str, ink: Hsla, ground: Rgba) -> bool {
    let Some((_, _, pieces)) = SIGNS.iter().find(|s| s.0 == name) else { return false };
    let o = point(style::snap_coord(g, r.left()), style::snap_coord(g, r.top()));
    draw(g, o, f32::from(r.size.width) / 16.0, pieces, ink, style::c(ground));
    true
}

/// Draws the pieces from `o`, `k` points to a square of their grid.
pub fn draw(g: &mut Painter, o: Point<Pixels>, k: f32, pieces: &[P], ink: Hsla, behind: Hsla) {
    for p in pieces {
        let c = if matches!(p, Cut(_) | Slit(..) | Hole(..) | Slot(..)) { behind } else { ink };
        match p {
            Fill(d) | Cut(d) => {
                if let Some(path) = path(d, o, k, PathBuilder::fill()) {
                    g.paint_path(path, c);
                }
            }
            Line(wide, d) | Slit(wide, d) => {
                let wide = whole(g, wide * k);
                if let Some(path) = path(d, o, k, PathBuilder::stroke(px(wide))) {
                    g.paint_path(path, c);
                }
            }
            Disc(x, y, r) | Hole(x, y, r) => {
                let b = Bounds { origin: point(o.x + px((x - r) * k), o.y + px((y - r) * k)), size: size(px(2.0 * r * k), px(2.0 * r * k)) };
                g.paint_quad(olo_kit::fill(b, c).corner_radii(px(r * k)));
            }
            Box(x, y, wide, high, r) | Slot(x, y, wide, high, r) => {
                let b = style::snap(g, Bounds { origin: point(o.x + px(x * k), o.y + px(y * k)), size: size(px(wide * k), px(high * k)) });
                g.paint_quad(olo_kit::fill(b, c).corner_radii(px(r * k)));
            }
        }
    }
}

/// A funnel: a filter's mark, in its colour.
pub fn funnel(g: &mut Painter, r: Bounds<Pixels>, ink: Hsla) {
    let o = point(style::snap_coord(g, r.left()), style::snap_coord(g, r.top()));
    if let Some(p) = path("M2 3 L14 3 L14 4.5 L9.5 9 L9.5 13.5 L6.5 12 L6.5 9 L2 4.5 Z", o, f32::from(r.size.width) / 16.0, PathBuilder::fill()) {
        g.paint_path(p, ink);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A drawing with a slip in its path would show as nothing.
    #[test]
    fn every_drawing_can_be_read() {
        for (name, pieces) in SIGNS.iter().map(|s| (s.0, s.2)).chain(crate::marks::drawings()) {
            for p in pieces {
                if let Fill(d) | Cut(d) | Line(_, d) | Slit(_, d) = p {
                    let mut left = 0;
                    for word in d.split_whitespace() {
                        let figure = word.trim_start_matches(|c: char| c.is_ascii_alphabetic());
                        if word != figure {
                            assert_eq!(left, 0, "{name}: {d}");
                            left = match &word[..1] {
                                "C" => 6,
                                "Z" => 0,
                                _ => 2,
                            };
                            if word == "Z" {
                                continue;
                            }
                        }
                        assert!(figure.parse::<f32>().is_ok_and(|n| (-1.0..=17.0).contains(&n)), "{name}: {word}");
                        left -= 1;
                    }
                    assert_eq!(left, 0, "{name}: {d}");
                }
            }
        }
    }
}
