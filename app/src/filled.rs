//! The button that ⌘Return presses, and Return doesn't: where someone writes,
//! Return is a new line. It is filled with the look's own colour. (The ring
//! of the kit's default button says that Return presses it.) One at a time in
//! a window, and never one that deletes.
//!
//! Olo's kit has none. This file is the same in each of the owner's apps for
//! Olo, and Mailroom's is the first of them.

use olo_kit::{
    Bounds, ClickEvent, FontWeight, Painter, Pixels, SharedString, WindowCx, metrics as m, point, px, style, theme,
    widgets::{Control, ControlState, control},
};
use olo_theme::{Rgba, contrast, luminance, mix};

const WHITE: Rgba = [255, 255, 255, 255];
const BLACK: Rgba = [0, 0, 0, 255];

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
#[allow(dead_code)] // (Not every app has a place for each.)
pub enum Size {
    Usual,
    /// As the kit's `Button::small`.
    Small,
    /// A small one in a row with plain text, or with other small ones that
    /// have `Button::beside`: its words stand on their line.
    Beside,
}

/// As the kit has it for its own buttons: the size of the words, the room
/// beside them, the least width, and the height.
fn measures(size: Size) -> (f32, f32, f32, f32) {
    match size {
        Size::Usual => (style::PLAIN_SIZE, m::CONTROL_PAD, 64.0, m::CONTROL_HEIGHT),
        _ => (style::DETAIL_SIZE, m::CONTROL_PAD * 0.6, 48.0, m::SMALL_BUTTON_HEIGHT),
    }
}

/// How wide it is, on the kit's grid of two points: `least` or more, for one
/// that is as wide as the button beside it.
pub fn width(said: &str, size: Size, least: f32) -> f32 {
    let (points, pad, usual, _) = measures(size);
    let words = f32::from(style::text_width(said.to_owned(), points, style::ui_font(FontWeight::SEMIBOLD)));
    ((words + 2.0 * pad).max(usual).max(least) / 2.0).ceil() * 2.0
}

/// How far the kit raises the words of a small button: whole device pixels.
fn lift(g: &Painter, middle: Pixels, size: f32) -> Pixels {
    let s = g.scale_factor();
    let half = px(size * style::CAP_HEIGHT / 2.0);
    let off = f32::from(style::snap_coord(g, middle + half) - (middle + half)) * s;
    px((s + off).floor().max(0.0) / s)
}

/// Its face from top to bottom, and its words. The look has a colour for words
/// on this one. Pointed at and pressed the face goes away from that colour,
/// and so does all of it where one end would be too near to read on.
fn colours(p: &olo_theme::Palette, s: ControlState) -> ([Rgba; 2], Rgba) {
    let ink = p.menu_selected_item_text;
    let away = if luminance(ink) > 0.18 { BLACK } else { WHITE };
    let more = match (s.pressed, s.hovered) {
        (true, _) => 0.2,
        (_, true) => 0.1,
        _ => 0.0,
    };
    let ends = |k: f32| {
        let face = mix(p.control_highlight, away, k);
        if s.pressed { [mix(face, BLACK, 0.06), face] } else { [mix(face, WHITE, 0.07), mix(face, BLACK, 0.07)] }
    };
    let reads = |e: &[Rgba; 2]| e.iter().all(|c| contrast(ink, *c) >= 4.5);
    ((0..40).map(|n| ends(more + n as f32 * 0.02)).find(reads).unwrap_or([away; 2]), ink)
}

/// The button. (One that isn't enabled is faded by the kit, as any control.)
pub fn filled(id: impl Into<SharedString>, said: SharedString, size: Size, least: f32, on_click: impl Fn(&ClickEvent, &mut WindowCx) + 'static) -> Control {
    let name = said.clone();
    let (points, _, _, high) = measures(size);
    control(id.into(), width(&said, size, least), high, move |g, b, s: ControlState| {
        let up = if size == Size::Usual { px(0.0) } else { lift(g, b.center().y, points) };
        let down = if size == Size::Beside { style::baseline_at(g, b.center().y, style::PLAIN_SIZE) - (style::baseline_at(g, b.center().y, points) - up) } else { px(0.0) };
        let b = Bounds { origin: point(b.origin.x, b.origin.y + down), size: b.size };
        let r = style::snap(g, b);
        let ([top, bottom], ink) = colours(&theme::palette(), s);
        let inner = style::inset(g, r, 1.0);
        style::vgradient(g, inner, style::c(top), style::c(bottom));
        style::frame_rect(g, r, style::c(mix(bottom, BLACK, 0.45)));
        let (light, dark) = (mix(top, WHITE, 0.3), mix(bottom, BLACK, 0.2));
        style::bevel(g, inner, style::c(if s.pressed { dark } else { light }), style::c(if s.pressed { light } else { dark }));
        let off = if s.pressed { style::hairline(g) } else { px(0.0) };
        let y = b.center().y - up + off;
        let at = style::label(g, b.center().x + off, y, style::Align::Center, name.clone(), points, style::ui_font(FontWeight::SEMIBOLD), style::c(ink));
        if s.focused {
            style::hline(g, at.left(), at.right(), style::baseline_at(g, y, points) + px(2.0), style::c(ink));
        }
    })
    .look((said.clone(), size))
    .focusable()
    .agent("Button", said, None)
    .on_click(on_click)
}

#[cfg(test)]
mod tests {
    use olo_theme::ThemeMode;

    use super::*;

    #[test]
    fn its_words_read_in_every_look() {
        for look in olo_theme::looks::THEMES.iter().map(|t| t.id) {
            for mode in [ThemeMode::Light, ThemeMode::Dark] {
                let p = olo_theme::looks::palette(look, mode);
                for (pressed, hovered) in [(false, false), (false, true), (true, true)] {
                    let (ends, ink) = colours(&p, ControlState { pressed, hovered, enabled: true, ..Default::default() });
                    for c in ends {
                        assert!(contrast(ink, c) >= 4.5, "{look:?} {mode:?} {pressed} {hovered}: {c:?}");
                    }
                }
            }
        }
    }
}
