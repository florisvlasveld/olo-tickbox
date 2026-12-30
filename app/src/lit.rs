//! The words of a line that were understood, on a ground of their own, and
//! fields whose text is one line however many it is broken into.
//!
//! Only the ground is drawn here, under the field. The field draws its text
//! over it, with the cursor, the selection and what an input method is
//! composing. (The kit colours the words of a field of one line and not of one
//! that wraps.)

use std::{cell::Cell, ops::Range, rc::Rc};

use olo_kit::{
    Bounds, Child, Cx, Element, Font, Hsla, IntoElement as _, KeyDownEvent, Painter, Pixels, SharedString, Styled as _, TextRun, View, WindowCx, canvas, point, px, size, style, theme,
    widgets::TextField,
};
use tickbox_core::quick::Mark;

use crate::marks;

/// What the kit's field colours its text by.
type Colors = Rc<dyn Fn(&str, &olo_theme::Palette) -> Vec<(Range<usize>, Hsla)>>;

/// How far the ground is drawn beyond the field, at its left and right.
const ROOM: f32 = 4.0;
/// The most a ground goes past its word.
const PAST: f32 = 2.0;
/// What stays free between the grounds of two words.
const APART: f32 = 1.0;
const ROUND: f32 = 3.0;
/// From the baseline up and down, in parts of the text's size: as much above
/// a capital as below a "g".
const UP: f32 = 0.95;
const DOWN: f32 = 0.31;

/// Whether the text of a field of one line is wider than the field. It then
/// scrolls sideways, and only the kit knows how far. So its words are coloured
/// instead, by the kit.
#[derive(Clone, Default)]
pub struct Over(Rc<Cell<bool>>);

impl Over {
    /// The ink of the words that were understood, while they have no ground.
    pub fn colors(&self, marks: &[Mark]) -> Option<Colors> {
        if marks.is_empty() {
            return None;
        }
        let (over, spans) = (self.0.clone(), spans(marks));
        Some(Rc::new(move |text: &str, p: &olo_theme::Palette| {
            let ink = style::c(p.hue_text(olo_theme::Hue::Blue));
            spans.iter().filter(|s| over.get() && s.end <= text.len()).map(|s| (s.clone(), ink)).collect()
        }))
    }
}

fn spans(marks: &[Mark]) -> Vec<Range<usize>> {
    marks.iter().map(|m| m.span.clone()).collect()
}

/// The grounds of the words that were understood, to stand right before the
/// field in the same box. `one` is for a field of one line, and without it the
/// text wraps. `font` is the field's.
pub fn under(text: &str, marks: &[Mark], (font, font_size): (Font, f32), one: Option<&Over>) -> Option<Element> {
    if marks.is_empty() {
        return None;
    }
    let (text, spans, one) = (SharedString::from(text.to_owned()), spans(marks), one.cloned());
    let key = style::key((&text, &spans, font_size.to_bits(), font.weight.0.to_bits(), one.is_some()));
    let drawn = canvas(move |g, b| {
        let field = Bounds { origin: point(b.left() + px(ROOM), b.top()), size: size(b.size.width - px(2.0 * ROOM), b.size.height) };
        let ground = marks::understood(&theme::palette());
        for r in grounds(g, field, &text, &spans, (&font, font_size), one.as_ref()) {
            g.paint_quad(olo_kit::fill(r, ground).corner_radii(px(ROUND)));
        }
    })
    .paint_key(key)
    .absolute()
    .top_0()
    .bottom_0()
    .left(px(-ROOM))
    .right(px(-ROOM));
    Some(drawn.into_element())
}

fn grounds(g: &Painter, field: Bounds<Pixels>, text: &SharedString, spans: &[Range<usize>], (font, font_size): (&Font, f32), one: Option<&Over>) -> Vec<Bounds<Pixels>> {
    let shape = |text: SharedString, wide: Option<Pixels>| {
        let run = TextRun { len: text.len(), font: font.clone(), color: Hsla::default(), background_color: None, underline: None, strikethrough: None, size: None };
        g.text_system().shape_text(text, px(font_size), &[run], wide, None).map(|l| l.into_vec()).unwrap_or_default()
    };
    let high = TextField::line_height_for(g.scale_factor(), font_size);
    let lines = shape(text.clone(), one.is_none().then_some(field.size.width));
    // (The kit's own test for whether it scrolls.)
    if let Some(Over(over)) = one {
        over.set(lines.first().is_some_and(|l| l.unwrapped_layout.width + style::hairline(g) > field.size.width));
        if over.get() {
            return Vec::new();
        }
    }
    let past = shape(" ".into(), None).first().map_or(0.0, |l| (f32::from(l.unwrapped_layout.width) - APART) / 2.0).clamp(0.0, PAST);
    let mut out = Vec::new();
    let (mut start, mut top) = (0, field.top());
    for l in &lines {
        for span in spans.iter().filter(|s| s.start >= start && s.end <= start + l.len()) {
            // (Word by word: the space a row ends with has no ground.)
            let mut rows: Vec<Bounds<Pixels>> = Vec::new();
            for word in words(&text[span.clone()]) {
                let at = span.start - start + word.start..span.start - start + word.end;
                for r in l.range_rects(point(field.left(), top), high, olo_kit::TextAlign::Left, None, at) {
                    match rows.last_mut().filter(|row| row.top() == r.top()) {
                        Some(row) => row.size.width = r.right() - row.left(),
                        None => rows.push(r),
                    }
                }
            }
            out.extend(rows.into_iter().map(|r| {
                let baseline = match one {
                    Some(_) => style::snap_coord(g, field.center().y + px(font_size * style::CAP_HEIGHT / 2.0)),
                    None => style::paragraph_baseline(g, r.top(), f32::from(high), font_size, font.clone()),
                };
                style::snap(g, Bounds::from_corners(point(r.left() - px(past), baseline - px(font_size * UP)), point(r.right() + px(past), baseline + px(font_size * DOWN))))
            }));
        }
        start += l.len() + 1;
        top += high * (l.wrap_boundaries().len() + 1) as f32;
    }
    out
}

/// Where the words of `text` are, in bytes.
fn words(text: &str) -> impl Iterator<Item = Range<usize>> + '_ {
    text.split_whitespace().map(|w| {
        let at = w.as_ptr() as usize - text.as_ptr() as usize;
        at..at + w.len()
    })
}

/// A text as a title can have it: a break or a tab is a space, and other
/// control characters are left out.
pub fn unbroken(text: &str) -> String {
    let text = text.replace("\r\n", "\n");
    text.chars().filter_map(|c| if matches!(c, '\n' | '\r' | '\t') { Some(' ') } else { (!c.is_control()).then_some(c) }).collect()
}

/// Takes the line breaks out of a field that wraps and holds a title. They
/// come with what is pasted. (`no_controls` leaves them out without a space,
/// and two words became one.)
pub fn keep_unbroken<V: View>(f: &Child<TextField>, cx: &mut Cx<V>) {
    let (text, at) = (f.read(cx).text().to_owned(), f.read(cx).selection());
    if !text.chars().any(char::is_control) {
        return;
    }
    let to = |i: usize| unbroken(&text[..i]).len();
    let (line, at) = (unbroken(&text), to(at.start)..to(at.end));
    f.update(cx, |f, cx| {
        f.set_text(line, cx);
        f.set_selection(at, cx);
    });
}

/// ⇧Return begins no new line in such a field. (Heard before the field.)
pub fn is_break(e: &KeyDownEvent) -> bool {
    let held = &e.keystroke.modifiers;
    e.keystroke.key == "enter" && (held.shift || held.alt) && !crate::win::with_command(held)
}

pub fn no_break(e: &KeyDownEvent, cx: &mut WindowCx) {
    if is_break(e) {
        cx.stop_propagation();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_break_in_a_title_is_a_space() {
        assert_eq!(unbroken("Buy oak\r\nSand it\n\tOil\u{7} it"), "Buy oak Sand it  Oil it");
    }

    #[test]
    fn words_are_where_they_stand() {
        let text = "// Één  dag ";
        assert_eq!(words(text).map(|r| &text[r]).collect::<Vec<_>>(), ["//", "Één", "dag"]);
    }
}
