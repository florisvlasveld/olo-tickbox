//! A sweep of two fingers to the side, or a notch of the wheel with ⇧, over
//! the days: the week after, or the week before.

use std::time::{Duration, Instant};

use olo_kit::{Cx, ScrollKind, ScrollWheelEvent, TouchPhase, View as _, px};

use crate::win::Main;

/// How far fingers go before they mean it, and how much of a notch does.
/// (How many points a notch has is the person's own choice, in Olo's
/// Preferences.)
const FAR: f32 = 40.0;
const NOTCH: f32 = 8.0;
/// A notch comes in over some frames: its first turns, and the rest of it
/// is let go. (As Olo's viewer turns pages.)
const REST: Duration = Duration::from_millis(250);

/// One sweep turns once, however far it goes or glides.
#[derive(Default)]
pub struct Sweep {
    far: f32,
    turned: bool,
    lifted: bool,
    notch: f32,
    at: Option<Instant>,
}

impl Sweep {
    /// Whether this turns: true is on, false is back.
    fn turn(&mut self, e: &ScrollWheelEvent, now: Instant) -> Option<bool> {
        if matches!(e.touch_phase, TouchPhase::Ended) {
            self.lifted = true;
            return None;
        }
        // (The glide after the fingers is part of their sweep.)
        if e.kind == ScrollKind::Fingers && (self.lifted || matches!(e.touch_phase, TouchPhase::Started)) {
            (self.far, self.turned, self.lifted) = (0.0, false, false);
        }
        let by = e.delta.pixel_delta(px(20.0));
        let (x, y) = (f32::from(by.x), f32::from(by.y));
        if x.abs() <= y.abs() {
            return None;
        }
        let turns = if e.kind == ScrollKind::Wheel {
            if self.at.is_some_and(|at| now.duration_since(at) < REST) {
                return None;
            }
            self.notch += x;
            let turns = (self.notch.abs() >= NOTCH).then_some(self.notch < 0.0);
            if turns.is_some() {
                (self.notch, self.at) = (0.0, Some(now));
            }
            turns
        } else {
            self.far += x;
            (!self.turned && self.far.abs() >= FAR).then_some(self.far < 0.0)
        };
        self.turned |= turns.is_some();
        turns
    }
}

/// The wheel or the fingers over the days of Upcoming, or over a calendar.
pub fn swept(v: &mut Main, e: &ScrollWheelEvent, cx: &mut Cx<Main>) {
    cx.stop_propagation();
    let Some(on) = v.sweep.turn(e, Instant::now()) else { return };
    // (Not under a card, nor while a task is dragged or typed.)
    let typing = v.adding.is_some() && !v.entry.read(cx).text().trim().is_empty();
    if v.card.is_none() && !v.cal.drags() && !typing {
        v.command(if on { "week:next" } else { "week:back" }, cx);
    }
}

#[cfg(test)]
mod tests {
    use olo_kit::{ScrollDelta, point};

    use super::*;

    fn event(kind: ScrollKind, touch_phase: TouchPhase, x: f32, y: f32) -> ScrollWheelEvent {
        ScrollWheelEvent { delta: ScrollDelta::Pixels(point(px(x), px(y))), touch_phase, kind, ..Default::default() }
    }

    fn turns(s: &mut Sweep, now: Instant, events: &[(ScrollKind, TouchPhase, f32, f32)]) -> Vec<bool> {
        events.iter().filter_map(|(k, p, x, y)| s.turn(&event(*k, *p, *x, *y), now)).collect()
    }

    #[test]
    fn a_sweep_turns_once_with_its_glide() {
        use ScrollKind::{Fingers, Glide};
        use TouchPhase::{Ended, Moved, Started};
        let (mut s, now) = (Sweep::default(), Instant::now());
        let long = [(Fingers, Started, -30.0, 2.0), (Fingers, Moved, -90.0, 5.0), (Fingers, Moved, -90.0, 0.0), (Fingers, Ended, 0.0, 0.0), (Glide, Started, -60.0, 0.0), (Glide, Moved, -60.0, 0.0), (Glide, Ended, 0.0, 0.0)];
        assert_eq!(turns(&mut s, now, &long), [true]);
        assert_eq!(turns(&mut s, now, &long), [true], "the next one turns too");
        // A flick: the fingers lift before it is far enough.
        assert_eq!(turns(&mut s, now, &[(Fingers, Started, 25.0, 0.0), (Fingers, Ended, 0.0, 0.0), (Glide, Started, 20.0, 0.0), (Glide, Moved, 90.0, 0.0), (Glide, Ended, 0.0, 0.0)]), [false]);
        // Up and down with a little to the side, and a finger that rests.
        assert!(turns(&mut s, now, &[(Fingers, Started, -20.0, 60.0), (Fingers, Moved, -30.0, 90.0), (Fingers, Moved, -9.0, 0.0), (Fingers, Ended, 0.0, 0.0)]).is_empty());
    }

    #[test]
    fn a_notch_turns_once_at_any_speed() {
        use ScrollKind::Wheel;
        use TouchPhase::Moved;
        for speed in [0.25, 1.0, 4.0] {
            let (mut s, start) = (Sweep::default(), Instant::now());
            for n in 0..3 {
                let steps = [24.0, 12.0, 6.0, 3.0, 2.0, 1.0].map(|x: f32| (Wheel, Moved, -x * speed, 0.0));
                assert_eq!(turns(&mut s, start + REST * n, &steps), [true], "notch {n} at {speed}");
            }
        }
        assert!(turns(&mut Sweep::default(), Instant::now(), &[(Wheel, Moved, 0.0, -48.0)]).is_empty(), "without ⇧ it turns nothing");
    }
}
