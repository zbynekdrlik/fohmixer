//! The finger of a held press is gone though its pointer event never came
//! (#298): a hold acts under the finger, so a press whose end iOS did not
//! deliver (#124) would write by itself at its check. `components::press`
//! listens to [`SIGNS`] on the page and asks [`finger_gone`]:
//!
//! - `touchcancel`: the system took the touch. Another finger's counts too:
//!   WebKit's event lists no touch left, so nothing tells them apart, and an
//!   ended hold writes nothing;
//! - `touchend` with no touch left on the page;
//! - `gesturestart`, a pinch's start (WebKit), though the page saw no second
//!   finger: the iPad's record of 2026-10-15 (a `down`, a `gesturestart`
//!   34 ms later, no end). With a second finger known it says nothing.
//!
//! **A sign is only a doubt until the page's next task.** The Pointer Events
//! specification gives no order between touch and pointer events ("does not
//! provide any advice" on browsers with both), and iOS' own dispatch is not
//! in WebKit's open source; but WebKit makes both kinds from one platform
//! touch event inside one task (`EventHandler::handleTouchEvent` of its
//! other ports, the pointer event first). So after a sign the press
//! waits one task: a `pointerup` beside its `touchend`, before or after it,
//! is the lift it always was, and a second finger whose down comes right
//! after the `gesturestart` it caused still counts. Then the question is
//! asked again.
//!
//! What stays possible: iOS takes the finger and sends no event of any kind.
//! Then the hold acts at its end, as if the finger were still there.

use super::Down;
use crate::diag::perf::Pointer;

/// The page's events that can say a finger is gone.
pub const SIGNS: [&str; 3] = [TOUCH_CANCEL, TOUCH_END, GESTURE_START];

const TOUCH_CANCEL: &str = "touchcancel";
/// The one whose list of touches left counts.
pub const TOUCH_END: &str = "touchend";
const GESTURE_START: &str = "gesturestart";

/// An event that can say a finger is gone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sign {
    TouchCancel,
    /// A touch ended, `left` others still on the page.
    TouchEnd {
        left: u32,
    },
    GestureStart,
}

impl Sign {
    /// The sign an event named `name` is; `left` the touches still on the
    /// page (a `touchend`'s).
    pub fn of(name: &str, left: u32) -> Option<Self> {
        match name {
            TOUCH_CANCEL => Some(Self::TouchCancel),
            TOUCH_END => Some(Self::TouchEnd { left }),
            GESTURE_START => Some(Self::GestureStart),
            _ => None,
        }
    }
}

/// Whether `sign` says the finger of a press by a pointer of type `kind` is
/// gone; `second`: the page knows of another finger. Only a finger's press
/// ends so.
pub fn finger_gone(sign: Sign, kind: Option<Pointer>, second: bool) -> bool {
    kind == Some(Pointer::Touch)
        && match sign {
            Sign::TouchCancel => true,
            Sign::TouchEnd { left } => left == 0,
            Sign::GestureStart => !second,
        }
}

/// Whether `down`, anywhere on the page, is another finger beside the press
/// of pointer `pressing`. (A finger already there when the press began shows
/// in the press's own down: it is not primary.)
pub fn second_finger(pressing: Option<i32>, down: Down) -> bool {
    down.kind == Some(Pointer::Touch) && pressing.is_some_and(|old| old != down.id)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FINGER: Option<Pointer> = Some(Pointer::Touch);

    #[test]
    fn a_cancelled_or_last_ended_touch_says_the_finger_is_gone() {
        for second in [false, true] {
            assert!(finger_gone(Sign::TouchCancel, FINGER, second));
            assert!(finger_gone(Sign::TouchEnd { left: 0 }, FINGER, second));
            assert!(
                !finger_gone(Sign::TouchEnd { left: 1 }, FINGER, second),
                "another touch ended, one is left"
            );
        }
    }

    #[test]
    fn a_pinchs_start_says_so_only_without_a_second_finger() {
        assert!(finger_gone(Sign::GestureStart, FINGER, false));
        assert!(!finger_gone(Sign::GestureStart, FINGER, true));
    }

    #[test]
    fn only_a_fingers_press_ends_by_a_touch() {
        for kind in [Some(Pointer::Mouse), Some(Pointer::Pen), None] {
            for sign in [
                Sign::TouchCancel,
                Sign::TouchEnd { left: 0 },
                Sign::GestureStart,
            ] {
                assert!(!finger_gone(sign, kind, false), "{kind:?} {sign:?}");
            }
        }
    }

    #[test]
    fn each_listened_event_is_a_sign_and_no_other() {
        assert_eq!(SIGNS, ["touchcancel", "touchend", "gesturestart"]);
        assert_eq!(Sign::of("touchcancel", 2), Some(Sign::TouchCancel));
        assert_eq!(Sign::of("touchend", 2), Some(Sign::TouchEnd { left: 2 }));
        assert_eq!(Sign::of("gesturestart", 0), Some(Sign::GestureStart));
        assert_eq!(Sign::of("touchstart", 0), None);
    }

    #[test]
    fn a_second_finger_is_another_touch_beside_the_press() {
        assert!(second_finger(Some(5), Down::touch(6, false)));
        assert!(!second_finger(Some(5), Down::touch(5, true)), "its own");
        assert!(!second_finger(None, Down::touch(6, false)), "no press");
        let mouse = Down {
            id: 1,
            kind: Some(Pointer::Mouse),
            primary: true,
        };
        assert!(!second_finger(Some(5), mouse));
    }
}
