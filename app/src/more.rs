//! What shows that a column of cards goes on: a fade at each end that has
//! more of them, and Olo's slim scroll bar in the gap beside it, there when
//! it is wanted. Neither takes room from the cards.

use olo_kit::{
    Bounds, Cx, Element, InteractiveElement as _, IntoElement, ParentElement as _, ScrollHandle, Styled as _, View, agent, canvas, div, fill, linear_color_stop, linear_gradient, point, px,
    style, theme,
    widgets::{ScrollView, SlimScrollBar},
};

use crate::words::w;

/// How far a fade reaches: more than the widest gap between two cards, so
/// where a column ends in a gap, a card's edge fades all the same. (Olo's
/// notifications found that over 24 points it looks like a fault.)
const FADE: f32 = 24.0;
/// The gap between two columns, and what is left of it on the right of the
/// bar's own room. The bar has seven points on both sides, and five at least
/// when it is wide under the pointer: any closer and the cards look stuck to
/// it.
pub const GAP: f32 = 20.0;
const RIGHT: f32 = 5.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum End {
    Top,
    Foot,
}

/// The fade at an end of what `scroll` scrolls: cards from its top down to
/// `foot`. It comes as they go out of sight, a point for each point, so it
/// never appears at once.
pub fn fades(scroll: &ScrollHandle, end: End, foot: f32) -> Element {
    let at = scroll.clone();
    let e = canvas(move |g, b| {
        let from = -f32::from(at.offset().y);
        let gone = match end {
            End::Top => from,
            End::Foot => foot - from - f32::from(at.bounds().size.height),
        };
        if gone < 0.5 {
            return;
        }
        let b: Bounds<_> = style::snap(g, b);
        let ground = style::c(theme::palette().panel_background).opacity((gone / FADE).min(1.0));
        let (angle, name) = match end {
            End::Top => (0.0, w("More Tasks Above")),
            End::Foot => (180.0, w("More Tasks Below")),
        };
        g.paint_quad(fill(b, linear_gradient(angle, linear_color_stop(ground.opacity(0.0), 0.0), linear_color_stop(ground, 1.0))));
        g.agent(agent::Node { role: "Image", name: Some(name), bounds: b, enabled: true, ..Default::default() });
    })
    .paint_key(style::key((scroll.id(), end, foot.to_bits())))
    .watch_scroll(scroll)
    .absolute()
    .left(px(0.0))
    .right(px(0.0))
    .h(px(FADE));
    match end {
        End::Top => e.top(px(0.0)),
        End::Foot => e.bottom(px(0.0)),
    }
}

/// How far a fade leaves a card of this height clear when it is brought into
/// a view of `seen`: all the way, or in the middle where that doesn't fit.
pub fn clear(high: f32, seen: f32) -> f32 {
    ((seen - high) / 2.0).clamp(0.0, FADE)
}

/// The bar, for a box with the cards and the gap in it. It is a view of its
/// own, so that scrolling draws it again and not the whole window.
pub struct Bar {
    scroll: ScrollHandle,
}

impl Bar {
    pub fn new(scroll: &ScrollHandle) -> Bar {
        Bar { scroll: scroll.clone() }
    }
}

/// What scrolls up and down and leaves a sweep to the side to what is around
/// it. (Olo's own `ScrollView` takes that one too, and goes up or down.)
pub fn upright(scroll: &ScrollHandle, bar: bool, what: impl IntoElement) -> Element {
    let within = div().size_full().track_scroll(scroll).overflow_scroll().child(what);
    ScrollView::new(scroll).border(false).vertical(bar).background(theme::palette().document_background).scrolls_itself(true).child(within).into_element()
}

impl View for Bar {
    type Message = ();

    fn body(&mut self, _: &mut Cx<Self>) -> Element {
        let s = &self.scroll;
        let (top, shown) = (-f32::from(s.offset().y), f32::from(s.bounds().size.height));
        let to = s.clone();
        let bar = SlimScrollBar::new("bar", top, shown, shown + f32::from(s.max_offset().height)).on_scroll(move |top, cx| to.set_offset(cx, point(px(0.0), px(-*top))));
        div().absolute().left(px(0.0)).top(px(0.0)).bottom(px(0.0)).right(px(RIGHT)).on_scroll_of(s, |_, cx| cx.invalidate_owner()).child(bar).into_element()
    }
}
