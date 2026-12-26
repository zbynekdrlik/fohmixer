//! The press of every button that acts by a hold (#298, the owner's ruling
//! of 2026-12-22: a hold acts while the finger holds, never at its lift):
//! the rail buttons (`components::rail`), the hold keys
//! (`components::hold_key`) and a guarded mute (`components::buttons`). It
//! carries out `behave::hold::Hold`: one check a little after the hold acts,
//! once, with the finger still down (`act`); a lift before it is the tap
//! (`tap`); a slide past 10 px, a cancel, a lost capture, a hidden page, or
//! the next primary down of its type anywhere on the page (#124: a press
//! whose end never came), or a touch event that says its finger is gone
//! (`behave::gone`) end a press still filling with nothing done, and
//! after the act the rest of the press does nothing and records nothing.
//!
//! What the hold does is read once, at the down (`wanted`), and handed to
//! `act`: a value turned elsewhere meanwhile never turns the hold around.
//! The down and the lift count by their own times (`dom::event_epoch`), the
//! check by the same clock (`dom::epoch_now`): a lift made before the hold's
//! end is a tap however late the page gets to it.

use std::time::Duration;
use wstack_look::finger::Pointer;

use leptos::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

use super::down_of;
use crate::behave::gone::{SIGNS, Sign, TOUCH_END, finger_gone, second_finger};
use crate::behave::hold::{Check, Hold, Lift, YIELD_MS};
use crate::behave::rail::{restarted, stale_press};
use crate::dom;

/// The page-wide `pointerdown` listener (capture phase), kept to remove it
/// in the cleanup.
type DownListener = Closure<dyn FnMut(web_sys::PointerEvent)>;

/// The page-wide listener of `behave::gone::SIGNS`, kept the same way.
type SignListener = Closure<dyn FnMut(web_sys::Event)>;

/// One button's press. `step` hears the flight recorder's steps (`press`,
/// `slid`, `cancel`, `lost`) with the pointer; `act` and `tap` record their
/// own.
pub struct HoldPress<V: Send + Sync + 'static, S, W, A, T> {
    hold: StoredValue<Hold>,
    /// The press's pointer type (#124: only a primary down of its type ends
    /// a press whose end never came).
    kind: StoredValue<Option<Pointer>>,
    /// The press's down, its own page time (epoch ms).
    at: StoredValue<f64>,
    /// Whether the page knows of another finger beside the press's.
    second: StoredValue<bool>,
    /// What the hold will do, as its down found it; none: refused.
    target: RwSignal<Option<V>>,
    /// The press's one timer: its check, a late check's second look, or a
    /// doubt's (`doubt`).
    check: StoredValue<Option<TimeoutHandle>>,
    filling: RwSignal<bool>,
    step: S,
    wanted: W,
    act: A,
    tap: T,
}

// Not derived: a derive would ask the same of `V`, which only its signal
// holds.
impl<V: Send + Sync + 'static, S: Copy, W: Copy, A: Copy, T: Copy> Copy
    for HoldPress<V, S, W, A, T>
{
}
impl<V: Send + Sync + 'static, S: Copy, W: Copy, A: Copy, T: Copy> Clone
    for HoldPress<V, S, W, A, T>
{
    fn clone(&self) -> Self {
        *self
    }
}

impl<V, S, W, A, T> HoldPress<V, S, W, A, T>
where
    V: Clone + Send + Sync + 'static,
    S: Fn(&str, i32) + Copy + Send + Sync + 'static,
    W: Fn() -> Option<V> + Copy + Send + Sync + 'static,
    A: Fn(i32, Option<V>) + Copy + Send + Sync + 'static,
    T: Fn(i32, f64) + Copy + Send + Sync + 'static,
{
    /// A press of `hold`: `wanted` is what a hold begun now will do (none:
    /// it cannot), read once at the down; `act` does it, handed the pointer
    /// and that target; `tap` is a lift before the hold's end, handed the
    /// pointer and the down's page time. Its timer and listeners go with the
    /// component that makes it.
    pub fn new(hold: Hold, step: S, wanted: W, act: A, tap: T) -> Self {
        let press = Self {
            hold: StoredValue::new(hold),
            kind: StoredValue::new(None),
            at: StoredValue::new(0.0),
            second: StoredValue::new(false),
            target: RwSignal::new(None),
            check: StoredValue::new(None),
            filling: RwSignal::new(false),
            step,
            wanted,
            act,
            tap,
        };
        // Before any control's handler sees the down (#124, review I1).
        let listener: DownListener = Closure::wrap(Box::new(move |ev: web_sys::PointerEvent| {
            let pressing = press.hold.try_with_value(Hold::pressing).flatten();
            let kind = press.kind.try_get_value().flatten();
            let down = down_of(&ev);
            if stale_press(pressing, kind, down).is_some() {
                press.lose();
            } else if second_finger(pressing, down) {
                let _ = press.second.try_set_value(true);
            }
        }));
        if let Some(window) = web_sys::window() {
            let _ = window.add_event_listener_with_callback_and_bool(
                "pointerdown",
                listener.as_ref().unchecked_ref(),
                true,
            );
        }
        let any_down = StoredValue::new_local(Some(listener));
        let signs = press.listen_signs();
        // `visibilitychange` bubbles from the document to the window.
        let hidden = window_event_listener_untyped("visibilitychange", move |_| {
            if dom::hidden() {
                press.lose();
            }
        });
        // The cleanup writes no signal of its own.
        on_cleanup(move || {
            hidden.remove();
            press.clear_check();
            if let (Some(Some(listener)), Some(window)) =
                (any_down.try_update_value(Option::take), web_sys::window())
            {
                let _ = window.remove_event_listener_with_callback_and_bool(
                    "pointerdown",
                    listener.as_ref().unchecked_ref(),
                    true,
                );
            }
            if let (Some(Some(listener)), Some(window)) =
                (signs.try_update_value(Option::take), web_sys::window())
            {
                for name in SIGNS {
                    let _ = window.remove_event_listener_with_callback_and_bool(
                        name,
                        listener.as_ref().unchecked_ref(),
                        true,
                    );
                }
            }
        });
        press
    }

    /// Listens on the window, capture phase, to the events that can say the
    /// press's finger is gone. Passive: it prevents nothing.
    fn listen_signs(self) -> StoredValue<Option<SignListener>, LocalStorage> {
        let listener: SignListener = Closure::wrap(Box::new(move |ev: web_sys::Event| {
            let name = ev.type_();
            // Only a touch event has the list.
            let left = if name == TOUCH_END {
                ev.unchecked_ref::<web_sys::TouchEvent>().touches().length()
            } else {
                0
            };
            if let Some(sign) = Sign::of(&name, left) {
                self.doubt(sign);
            }
        }));
        let options = web_sys::AddEventListenerOptions::new();
        options.set_capture(true);
        options.set_passive(true);
        if let Some(window) = web_sys::window() {
            for name in SIGNS {
                let _ = window.add_event_listener_with_callback_and_add_event_listener_options(
                    name,
                    listener.as_ref().unchecked_ref(),
                    &options,
                );
            }
        }
        StoredValue::new_local(Some(listener))
    }

    /// Whether a press is down that has not acted yet (tracked: the fill).
    pub fn filling(self) -> bool {
        self.filling.try_get().unwrap_or(false)
    }

    /// What the press's hold will do, as its down found it (tracked).
    pub fn target(self) -> Option<V> {
        self.target.try_get().flatten()
    }

    /// The button's `pointerdown`: whether it is the press now.
    pub fn down(self, ev: &web_sys::PointerEvent) -> bool {
        let id = ev.pointer_id();
        let at = Self::time_of(ev);
        let before = self.hold.try_with_value(Hold::filling).flatten();
        let pressed = self
            .hold
            .try_update_value(|h| h.down(id, ev.is_primary(), at))
            .unwrap_or(false);
        if !pressed {
            return false;
        }
        // A down of another type took over a press still filling (#130 N2).
        if let Some(old) = restarted(before, id) {
            (self.step)("lost", old);
        }
        let _ = self.kind.try_set_value(Pointer::named(&ev.pointer_type()));
        let _ = self.at.try_set_value(at);
        // Not primary: another finger was there first.
        let _ = self.second.try_set_value(!ev.is_primary());
        let _ = self.target.try_set((self.wanted)());
        (self.step)("press", id);
        if let Some(el) = dom::current_element(ev) {
            let _ = el.set_pointer_capture(id);
        }
        let after = self
            .hold
            .try_with_value(Hold::check_after)
            .unwrap_or_default();
        self.look_in(after);
        self.settle();
        true
    }

    /// When `ev` happened (`dom::event_epoch`), never after now, so a clock
    /// that disagrees cannot leave a press that is never due.
    fn time_of(ev: &web_sys::PointerEvent) -> f64 {
        dom::event_epoch(ev).min(dom::epoch_now())
    }

    /// The press's timer, in `after` ms, instead of the one it had: its
    /// check.
    fn look_in(self, after: u64) {
        self.start(after, move || self.look());
    }

    fn start(self, after: u64, run: impl FnOnce() + 'static) {
        self.clear_check();
        let timer = set_timeout_with_handle(
            move || {
                let _ = self.check.try_set_value(None);
                run();
            },
            Duration::from_millis(after),
        );
        let _ = self.check.try_set_value(timer.ok());
    }

    /// The press's check.
    fn look(self) {
        let id = self.hold.try_with_value(Hold::pressing).flatten();
        let found = self
            .hold
            .try_update_value(|h| h.check(dom::epoch_now()))
            .unwrap_or(Check::Nothing);
        if found == Check::Yield {
            self.look_in(YIELD_MS);
            return;
        }
        // The fill goes before the act, so the value it turns never shows a
        // fill of the opposite.
        self.settle();
        if let (Check::Act, Some(id)) = (found, id) {
            self.acts(id);
        }
    }

    fn acts(self, id: i32) {
        (self.act)(id, self.target.try_get_untracked().flatten());
    }

    /// Whether `sign` says the press's finger is gone, as the page knows it
    /// now.
    fn gone(self, sign: Sign) -> bool {
        let filling = self.hold.try_with_value(Hold::holding).unwrap_or(false);
        let kind = self.kind.try_get_value().flatten();
        let second = self.second.try_get_value().unwrap_or(false);
        filling && finger_gone(sign, kind, second)
    }

    /// `sign` came. Its lift, or the down of the second finger that caused
    /// it, may be the next event of the same task, so the press waits one
    /// task (its check with it, never acting in between), asks again, and
    /// ends or goes on.
    fn doubt(self, sign: Sign) {
        if !self.gone(sign) {
            return;
        }
        self.start(0, move || {
            if self.gone(sign) {
                self.lose();
                return;
            }
            let left = self
                .hold
                .try_with_value(|h| h.check_left(dom::epoch_now()))
                .unwrap_or_default();
            self.look_in(left);
        });
    }

    /// The button's `pointermove`: a finger that slides off ends the press.
    pub fn moved(self, ev: &web_sys::PointerEvent) {
        let id = ev.pointer_id();
        let (x, y) = (f64::from(ev.client_x()), f64::from(ev.client_y()));
        let slid = self
            .hold
            .try_update_value(|h| h.moved(id, x, y))
            .unwrap_or(false);
        if slid {
            (self.step)("slid", id);
            self.settle();
        }
    }

    /// The button's `pointerup`: a tap, or the act of a hold whose check is
    /// late.
    pub fn up(self, ev: &web_sys::PointerEvent) {
        let id = ev.pointer_id();
        let lift = self
            .hold
            .try_update_value(|h| h.up(id, Self::time_of(ev)))
            .unwrap_or(Lift::Nothing);
        self.settle();
        match lift {
            Lift::Tap => (self.tap)(id, self.at.try_get_value().unwrap_or(0.0)),
            Lift::Open => self.acts(id),
            Lift::Nothing => {}
        }
    }

    /// The button's `pointercancel` and `lostpointercapture`.
    pub fn cancel(self, ev: &web_sys::PointerEvent) {
        let id = ev.pointer_id();
        let ended = self
            .hold
            .try_update_value(|h| h.cancel(id))
            .unwrap_or(false);
        if ended {
            (self.step)("cancel", id);
        }
        self.settle();
    }

    /// The press's end never came, its finger is gone, or the page went
    /// hidden.
    fn lose(self) {
        if let Some(old) = self.hold.try_update_value(Hold::leave).flatten() {
            (self.step)("lost", old);
        }
        self.settle();
    }

    /// The fill follows the press; a press no longer filling waits for no
    /// check.
    fn settle(self) {
        let filling = self.hold.try_with_value(Hold::holding).unwrap_or(false);
        if !filling {
            self.clear_check();
        }
        if self.filling.try_get_untracked() != Some(filling) {
            let _ = self.filling.try_set(filling);
        }
    }

    fn clear_check(self) {
        if let Some(Some(handle)) = self.check.try_update_value(Option::take) {
            handle.clear();
        }
    }
}
