//! What is open over the control column (#348): the rules' buttons in the
//! marks' place, or MORE's keys over the layouts and the rail. This file
//! carries `behave::column::Fold` out: the page's fingers and one timer into
//! it, what stands after each into two signals the column's parts read, and
//! each change to the flight recorder. One for the surface (a context), made
//! with it, so a new layout's column finds it as it was.

use std::time::Duration;

use leptos::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

use super::down_of;
use crate::behave::column::{Fold, Opened, Spot};
use crate::diag;
use crate::diag::trace::{self, TabStep};
use crate::dom;

/// The page's fingers, heard before any control's own handler.
const FINGERS: [&str; 3] = ["pointerdown", "pointerup", "pointercancel"];

/// AUTOTUNE's singers' panel: while it is open its button stays.
const HELD: &str = ".tpanel";

type FingerListener = Closure<dyn FnMut(web_sys::PointerEvent)>;

/// What is open over the column.
#[derive(Clone, Copy)]
pub struct ColumnFold {
    fold: StoredValue<Fold>,
    opened: RwSignal<Opened>,
    guarded: RwSignal<bool>,
    timer: StoredValue<Option<TimeoutHandle>>,
}

impl ColumnFold {
    /// Nothing open; its listeners and its timer go with the component that
    /// starts it.
    pub fn start() -> Self {
        let this = Self {
            fold: StoredValue::new(Fold::default()),
            opened: RwSignal::new(Opened::Nothing),
            guarded: RwSignal::new(false),
            timer: StoredValue::new(None),
        };
        let listener: FingerListener =
            Closure::wrap(Box::new(move |ev: web_sys::PointerEvent| this.heard(&ev)));
        if let Some(window) = web_sys::window() {
            for name in FINGERS {
                let _ = window.add_event_listener_with_callback_and_bool(
                    name,
                    listener.as_ref().unchecked_ref(),
                    true,
                );
            }
        }
        let fingers = StoredValue::new_local(Some(listener));
        let hidden = window_event_listener_untyped("visibilitychange", move |_| {
            if dom::hidden() {
                this.change("hidden", |fold, _| fold.hidden());
            }
        });
        // The cleanup writes no signal of its own.
        on_cleanup(move || {
            hidden.remove();
            this.clear_timer();
            if let (Some(Some(listener)), Some(window)) =
                (fingers.try_update_value(Option::take), web_sys::window())
            {
                for name in FINGERS {
                    let _ = window.remove_event_listener_with_callback_and_bool(
                        name,
                        listener.as_ref().unchecked_ref(),
                        true,
                    );
                }
            }
        });
        this
    }

    /// What is open, read tracked.
    pub fn opened(self) -> Opened {
        self.opened.try_get().unwrap_or_default()
    }

    /// The keys that just came under a finger take no touch yet, read
    /// tracked.
    pub fn guarded(self) -> bool {
        self.guarded.try_get().unwrap_or(false)
    }

    /// The marks were tapped.
    pub fn open_rules(self) {
        self.change("tap", Fold::open_rules);
    }

    /// The key MORE was tapped.
    pub fn tap_more(self) {
        self.change("tap", Fold::tap_more);
    }

    /// A key came to stand in the column by itself, or left it.
    pub fn key_moved(self) {
        self.change("moved", Fold::key_moved);
    }

    /// What was open is done with (`Fold::close`).
    pub fn close(self) {
        self.change("done", Fold::close);
    }

    /// A finger came down or lifted, anywhere on the page.
    fn heard(self, ev: &web_sys::PointerEvent) {
        let id = ev.pointer_id();
        if ev.type_() != "pointerdown" {
            self.change("up", |fold, now| fold.up(id, now));
            return;
        }
        let at = dom::event_element(ev);
        let within = |spot: &str| {
            at.as_ref()
                .is_some_and(|el| el.closest(spot).ok().flatten().is_some())
        };
        let spot = Spot::of(within(".rail"), within(".column"));
        self.change("down", |fold, now| fold.down(down_of(ev), spot, now));
    }

    /// Hands `act` to the decision, then shows what stands after it.
    fn change(self, why: &str, act: impl FnOnce(&mut Fold, f64)) {
        let now = dom::now();
        let _ = self.fold.try_update_value(|fold| act(fold, now));
        self.show(why, now);
    }

    /// Shows and times what stands at `now`; `why` is the recorder's word for
    /// a change it finds.
    fn show(self, why: &str, now: f64) {
        let held = self.held();
        let Some(after) = self.fold.try_update_value(|fold| fold.settle(now, held)) else {
            return;
        };
        if self.opened.try_get_untracked() != Some(after.opened) {
            let _ = self.opened.try_set(after.opened);
            let opened = after.opened.name();
            diag::record(&trace::tab(dom::epoch_now(), TabStep::Fold { opened, why }));
        }
        if self.guarded.try_get_untracked() != Some(after.guarded) {
            let _ = self.guarded.try_set(after.guarded);
        }
        self.clear_timer();
        let timer = after.again.and_then(|ms| {
            let look = move || self.show("idle", dom::now());
            set_timeout_with_handle(look, Duration::from_millis(ms.ceil() as u64)).ok()
        });
        let _ = self.timer.try_set_value(timer);
    }

    /// Something a rule opened is open. Asked only while the column is open:
    /// every finger on a fader comes through here.
    fn held(self) -> bool {
        self.opened.try_get_untracked().unwrap_or_default() != Opened::Nothing
            && web_sys::window()
                .and_then(|w| w.document())
                .and_then(|d| d.query_selector(HELD).ok().flatten())
                .is_some()
    }

    fn clear_timer(self) {
        if let Some(Some(handle)) = self.timer.try_update_value(Option::take) {
            handle.clear();
        }
    }
}
