//! The press of every button that acts by a hold (#298, the owner's ruling
//! of 2026-12-22: a hold acts while the finger holds, never at its lift):
//! the rail buttons (`components::rail`), the hold keys
//! (`components::hold_key`) and a guarded mute (`components::buttons`). It
//! carries out `behave::hold::Hold`: one check a little after the hold acts,
//! once, with the finger still down (`act`); a lift before it is the tap
//! (`tap`); a slide past 10 px, a cancel, a lost capture, a hidden page, or
//! the next primary down of its type anywhere on the page (#124: a press
//! whose end never came) end a press still filling with nothing done, and
//! after the act the rest of the press does nothing and records nothing.

use std::time::Duration;

use leptos::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

use super::down_of;
use crate::behave::hold::{Hold, Lift};
use crate::behave::rail::{restarted, stale_press};
use crate::diag::perf::Pointer;
use crate::dom;

/// The page-wide `pointerdown` listener (capture phase), kept to remove it
/// in the cleanup.
type DownListener = Closure<dyn FnMut(web_sys::PointerEvent)>;

/// One button's press. `step` hears the flight recorder's steps (`press`,
/// `slid`, `cancel`, `lost`) with the pointer; `act` and `tap` record their
/// own.
#[derive(Clone, Copy)]
pub struct HoldPress<S, A, T> {
    hold: StoredValue<Hold>,
    /// The press's pointer type (#124: only a primary down of its type ends
    /// a press whose end never came).
    kind: StoredValue<Option<Pointer>>,
    /// The press's down, its own page time (epoch ms).
    at: StoredValue<f64>,
    check: StoredValue<Option<TimeoutHandle>>,
    filling: RwSignal<bool>,
    step: S,
    act: A,
    tap: T,
}

impl<S, A, T> HoldPress<S, A, T>
where
    S: Fn(&str, i32) + Copy + Send + Sync + 'static,
    A: Fn(i32) + Copy + Send + Sync + 'static,
    T: Fn(i32, f64) + Copy + Send + Sync + 'static,
{
    /// A press of `hold`: `act` is what the hold does, handed the pointer;
    /// `tap` a lift before it, handed the pointer and the down's page time.
    /// Its timer and listeners go with the component that makes it.
    pub fn new(hold: Hold, step: S, act: A, tap: T) -> Self {
        let press = Self {
            hold: StoredValue::new(hold),
            kind: StoredValue::new(None),
            at: StoredValue::new(0.0),
            check: StoredValue::new(None),
            filling: RwSignal::new(false),
            step,
            act,
            tap,
        };
        // Before any control's handler sees the down (#124, review I1).
        let listener: DownListener = Closure::wrap(Box::new(move |ev: web_sys::PointerEvent| {
            let pressing = press.hold.try_with_value(Hold::pressing).flatten();
            let kind = press.kind.try_get_value().flatten();
            if stale_press(pressing, kind, down_of(&ev)).is_some() {
                press.lose();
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
        });
        press
    }

    /// Whether a press is down that has not acted yet (tracked: the fill).
    pub fn filling(self) -> bool {
        self.filling.try_get().unwrap_or(false)
    }

    /// The button's `pointerdown`: whether it is the press now.
    pub fn down(self, ev: &web_sys::PointerEvent) -> bool {
        let id = ev.pointer_id();
        let before = self.hold.try_with_value(Hold::filling).flatten();
        let pressed = self
            .hold
            .try_update_value(|h| h.down(id, ev.is_primary(), dom::now()))
            .unwrap_or(false);
        if !pressed {
            return false;
        }
        // A down of another type took over a press still filling (#130 N2).
        if let Some(old) = restarted(before, id) {
            (self.step)("lost", old);
        }
        let _ = self.kind.try_set_value(Pointer::parse(&ev.pointer_type()));
        let _ = self.at.try_set_value(dom::event_epoch(ev));
        (self.step)("press", id);
        if let Some(el) = dom::current_element(ev) {
            let _ = el.set_pointer_capture(id);
        }
        self.clear_check();
        let after = self
            .hold
            .try_with_value(Hold::check_after)
            .unwrap_or_default();
        let timer = set_timeout_with_handle(
            move || {
                let _ = self.check.try_set_value(None);
                let acts = self
                    .hold
                    .try_update_value(|h| h.open(dom::now()))
                    .unwrap_or(false);
                // The fill goes before the act, so the value it turns never
                // shows a fill of the opposite.
                self.settle();
                if acts {
                    (self.act)(id);
                }
            },
            Duration::from_millis(after),
        );
        let _ = self.check.try_set_value(timer.ok());
        self.settle();
        true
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
            .try_update_value(|h| h.up(id, dom::now()))
            .unwrap_or(Lift::Nothing);
        self.settle();
        match lift {
            Lift::Tap => (self.tap)(id, self.at.try_get_value().unwrap_or(0.0)),
            Lift::Open => (self.act)(id),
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

    /// The press's end never came, or the page went hidden.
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
