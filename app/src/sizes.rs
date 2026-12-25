//! How large tasks are drawn and how much room they have: the person's
//! two choices (View ▸ Bigger Text, View ▸ Row Spacing), and every measure
//! that follows from them. A row grows with its text by itself, and the
//! spacing comes on top, so that any two choices go together. Menus,
//! buttons, dialogs and Quick Add keep the kit's size.
//!
//! Every measure is a whole number of points, and at the usual sizes it is
//! what `docs/UX.md` says.

use std::sync::atomic::{AtomicU16, Ordering};

use olo_kit::style;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Spacing {
    Compact,
    Standard,
    Roomy,
}

impl Spacing {
    pub const ALL: [Spacing; 3] = [Spacing::Compact, Spacing::Standard, Spacing::Roomy];

    /// Its word in the settings and in commands.
    pub fn word(self) -> &'static str {
        match self {
            Spacing::Compact => "compact",
            Spacing::Standard => "standard",
            Spacing::Roomy => "roomy",
        }
    }

    pub fn of(word: &str) -> Option<Spacing> {
        Spacing::ALL.into_iter().find(|s| s.word() == word)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Sizes {
    /// A title's size in points.
    text: u8,
    pub spacing: Spacing,
}

/// What Tickbox comes with: Olo's own text size.
pub const USUAL: Sizes = Sizes { text: USUAL_TEXT, spacing: Spacing::Standard };
pub const USUAL_TEXT: u8 = style::PLAIN_SIZE as u8;
pub const LEAST_TEXT: u8 = 11;
pub const MOST_TEXT: u8 = 16;

/// The text's size, and the spacing's place in [`Spacing::ALL`] above it.
static NOW: AtomicU16 = AtomicU16::new(USUAL.packed());

/// The sizes in force, for all of this program's windows.
pub fn sized() -> Sizes {
    let [text, spacing] = NOW.load(Ordering::Relaxed).to_be_bytes();
    Sizes { text, spacing: Spacing::ALL[spacing as usize] }
}

pub fn set(to: Sizes) {
    NOW.store(to.packed(), Ordering::Relaxed);
}

/// Where a list is scrolled to once its rows have other heights, so that
/// the row that stood at the top stands there still: `at` when that one is
/// in view, for the person looks there. `was` and `now` are the rows' tops,
/// and `off` how far it was scrolled (0 or less).
pub fn stays(was: &[f32], now: &[f32], off: f32, high: f32, at: Option<usize>) -> f32 {
    let seen = |i: usize| was.get(i + 1).is_some_and(|foot| foot + off > 0.0 && was[i] + off < high);
    let row = at.filter(|i| seen(*i)).or_else(|| if off < 0.0 { (0..was.len()).find(|i| seen(*i)) } else { None });
    match row.and_then(|i| Some(was.get(i)? + off - now.get(i)?)) {
        Some(to) => to.min(0.0),
        None => 0.0,
    }
}

impl Sizes {
    pub fn new(text: u8, spacing: Spacing) -> Sizes {
        Sizes { text: text.clamp(LEAST_TEXT, MOST_TEXT), spacing }
    }

    const fn packed(self) -> u16 {
        u16::from_be_bytes([self.text, self.spacing as u8])
    }

    pub fn text(self) -> u8 {
        self.text
    }

    // Text.

    pub fn plain(self) -> f32 {
        self.text as f32
    }

    /// A row's second line.
    pub fn detail(self) -> f32 {
        self.plain() + style::DETAIL_SIZE - style::PLAIN_SIZE
    }

    pub fn small(self) -> f32 {
        self.plain() + style::SMALL_SIZE - style::PLAIN_SIZE
    }

    /// An open task's title.
    pub fn lead(self) -> f32 {
        self.plain() + style::LEAD_SIZE - style::PLAIN_SIZE
    }

    fn more(self) -> f32 {
        self.plain() - style::PLAIN_SIZE
    }

    /// `points` for the usual text, and `by` more for each point of it.
    pub fn grown(self, points: f32, by: f32) -> f32 {
        (points + self.more() * by).round()
    }

    /// A width that holds as many letters as `points` does usually.
    pub fn wide(self, points: f32) -> f32 {
        (points * self.plain() / style::PLAIN_SIZE).round()
    }

    /// What the spacing adds to a row.
    fn air(self) -> f32 {
        match self.spacing {
            Spacing::Compact => -4.0,
            Spacing::Standard => 0.0,
            Spacing::Roomy => 8.0,
        }
    }

    /// One line of text in `points`, with `part` of the spacing. It is an
    /// even number of them, so that a sign of 16 or 18 stands in its middle
    /// at every scale.
    fn line(self, points: f32, part: f32) -> f32 {
        ((points + self.air() * part + self.more() * 1.5) / 2.0).round() * 2.0
    }

    // The list.

    pub fn row(self) -> f32 {
        self.line(32.0, 1.0)
    }

    pub fn row_two(self) -> f32 {
        self.grown(44.0 + self.air() * 1.15, 3.0)
    }

    /// From the top of a row with two lines to the middle of its first.
    pub fn first(self) -> f32 {
        self.grown(15.0 + self.air() * 0.5, 0.75)
    }

    pub fn second(self) -> f32 {
        self.first() + self.grown(17.0 + self.air() * 0.15, 1.5)
    }

    pub fn head(self, first: bool) -> f32 {
        if first { self.line(30.0, 0.0) } else { self.line(40.0, 0.5) }
    }

    /// The seven days over Upcoming.
    pub fn week(self) -> f32 {
        self.grown(50.0, 4.0)
    }

    // The sidebar and the table.

    pub fn side_row(self) -> f32 {
        self.line(24.0, 0.5)
    }

    pub fn side_heading(self) -> f32 {
        self.line(22.0, 0.0)
    }

    pub fn table_row(self) -> f32 {
        self.line(24.0, 0.5)
    }

    // The board.

    pub fn column(self) -> f32 {
        self.wide(236.0)
    }

    pub fn card_line(self) -> f32 {
        self.line(18.0, 0.0)
    }

    /// A subtask on a card.
    pub fn card_under(self) -> f32 {
        self.line(20.0, 0.25)
    }

    /// Over and under a card's lines together.
    pub fn card_room(self) -> f32 {
        20.0 + self.air()
    }

    /// From a card's top to the middle of its first line.
    pub fn card_first(self) -> f32 {
        ((self.card_room() + self.card_line()) / 2.0).round()
    }

    pub fn card_gap(self) -> f32 {
        8.0 + self.air() / 2.0
    }

    // The calendar.

    pub fn hour(self) -> f32 {
        self.grown(48.0 + self.air(), 2.0)
    }

    /// The days' names, over the columns.
    pub fn names(self) -> f32 {
        self.line(30.0, 0.0)
    }

    pub fn block(self) -> f32 {
        self.line(18.0, 0.25)
    }

    pub fn block_line(self) -> f32 {
        self.grown(14.0, 1.25)
    }

    /// From the top of a month's cell to its first task, under the number.
    pub fn number(self) -> f32 {
        self.grown(23.0, 1.5)
    }

    // Lines of an open task, and of what is to be planned.

    pub fn short_row(self) -> f32 {
        self.line(28.0, 0.5)
    }

    pub fn short_two(self) -> f32 {
        self.grown(42.0 + self.air() * 0.5, 3.0)
    }

    pub fn short_first(self) -> f32 {
        self.grown(14.0 + self.air() * 0.25, 0.75)
    }

    pub fn short_second(self) -> f32 {
        self.short_first() + self.grown(16.0, 1.5)
    }

    pub fn field(self) -> f32 {
        self.line(26.0, 0.5)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> impl Iterator<Item = Sizes> {
        (LEAST_TEXT..=MOST_TEXT).flat_map(|t| Spacing::ALL.map(|s| Sizes::new(t, s)))
    }

    #[test]
    fn two_lines_of_text_never_touch_each_other_or_the_row() {
        for s in all() {
            let (first, second) = (s.first(), s.second());
            let half = |size: f32| size * style::LINE_HEIGHT / 2.0;
            assert!(first >= half(s.plain()), "{s:?}: the title is cut at the top");
            assert!(second - first >= half(s.plain()) + half(s.detail()) - 1.0, "{s:?}: the lines touch");
            assert!(s.row_two() - second >= half(s.detail()), "{s:?}: the second line is cut");
            assert!([s.row(), s.side_row(), s.table_row(), s.short_row()].iter().all(|r| r % 2.0 == 0.0), "{s:?}: a sign can't stand in the middle");
            for (row, what) in [(s.row(), "list"), (s.side_row(), "sidebar"), (s.table_row(), "table"), (s.short_row(), "card")] {
                assert!(row >= 2.0 * half(s.plain()), "{s:?}: a line of the {what} is cut");
            }
            // (Half an hour holds a line.)
            assert!(s.hour() / 2.0 - 1.0 >= s.detail() * style::LINE_HEIGHT, "{s:?}: half an hour is too low for its title");
        }
    }

    #[test]
    fn a_list_keeps_the_row_that_is_looked_at_where_it_was() {
        let was = [0.0, 40.0, 80.0, 120.0, 160.0, 200.0];
        let now = [0.0, 60.0, 120.0, 180.0, 240.0, 300.0];
        // The first row in view stays, also when a part of it is above.
        assert_eq!(stays(&was, &now, -90.0, 80.0, None), -130.0);
        // The one with the focus stays when it is in view, and only then.
        assert_eq!(stays(&was, &now, -90.0, 80.0, Some(3)), -150.0);
        assert_eq!(stays(&was, &now, -90.0, 80.0, Some(0)), -130.0);
        // The top stays the top.
        assert_eq!(stays(&was, &now, 0.0, 80.0, None), 0.0);
        assert_eq!(stays(&now, &was, 0.0, 80.0, Some(1)), 0.0);
        assert_eq!(stays(&[0.0], &[0.0], 0.0, 80.0, None), 0.0);
    }

    #[test]
    fn bigger_text_and_more_spacing_each_make_a_row_higher() {
        for s in all() {
            for t in all().filter(|t| t.text >= s.text && t.spacing as u8 >= s.spacing as u8 && *t != s) {
                assert!(t.row_two() > s.row_two() && t.row() >= s.row(), "{t:?} is no higher than {s:?}");
            }
        }
    }
}
