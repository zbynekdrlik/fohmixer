//! One key acted on by a 1 s hold (#172 ARM and REC, #90 Presenter's stage
//! layouts, #220 the Claps strip's TAP): `components::press` with
//! `behave::rail::rail_press`. It acts once at `RAIL_HOLD_MS` with the
//! finger still down (#298); a tap does nothing unless the key has a `tap`
//! (#220, handed the down's own page time at the lift). Each step goes to
//! the flight recorder as a `rail` step with the key's `button` and keys. A
//! press that cannot act (`can` false: the fill shows only for a key that
//! can act; `wanted` none at the down or at the hold) shows no fill and
//! flashes refused at the hold. A key can ask for a longer hold (`hold_ms`,
//! #319's trim: 2 s; its stylesheet's fill takes as long).

use leptos::prelude::*;

use super::press::HoldPress;
use super::{fail_flash, owns_touches, trace_rail};
use crate::behave::hold::{Held, Hold, held};
use crate::behave::rail::RAIL_HOLD_MS;

/// The failure flash a key's action hands its write.
pub type Flash = Box<dyn FnOnce(String)>;

/// A key's tap (#220), handed the down's page time (epoch ms).
pub type Tap = std::sync::Arc<dyn Fn(f64) + Send + Sync>;

/// One key: `wanted` is what a hold begun now acts with (none: it is
/// refused), read at the down and kept (#298), and read again at the hold
/// for whether it can act still; `already` whether that is so already, then
/// the hold does nothing; `can` whether a press shows its fill; `act` the
/// hold's action, handed the key's failure flash.
/// `name` goes to the root's `data-name`.
#[component]
pub fn HoldKey<V, W, R, A>(
    keys: Vec<String>,
    wanted: W,
    already: R,
    #[prop(into)] can: Signal<bool>,
    act: A,
    button: &'static str,
    class: &'static str,
    testid: &'static str,
    #[prop(into)] label: String,
    #[prop(into)] state: Signal<&'static str>,
    #[prop(optional)] name: Option<String>,
    #[prop(optional)] tap: Option<Tap>,
    #[prop(default = RAIL_HOLD_MS)] hold_ms: f64,
    children: Children,
) -> impl IntoView
where
    V: Clone + Send + Sync + 'static,
    W: Fn() -> Option<V> + Copy + Send + Sync + 'static,
    R: Fn(&V) -> bool + Copy + Send + Sync + 'static,
    A: Fn(V, Flash) + Copy + Send + Sync + 'static,
{
    let touch_keys = keys.clone();
    let keys = StoredValue::new(keys);
    let tap = StoredValue::new(tap);
    let failed = RwSignal::new(false);
    let step = move |what: &str, pointer: i32| {
        let _ = keys.try_with_value(|k| trace_rail(what, button, k, pointer));
    };
    let acts = move |pointer: i32, target: Option<V>| {
        let done = target.as_ref().is_some_and(already);
        let held = held(target, wanted().is_some(), done);
        step(held.step(), pointer);
        match held {
            Held::Act(value) => act(value, fail_flash(failed)),
            Held::Already => {}
            Held::Refused => fail_flash(failed)(format!("{button} cannot be switched now")),
        }
    };
    // A tap does nothing, unless the key takes one (#220).
    let tapped = move |pointer: i32, at: f64| {
        step("tap", pointer);
        let _ = tap.try_with_value(|t| {
            if let Some(t) = t {
                t(at);
            }
        });
    };
    let press = HoldPress::new(Hold::with(hold_ms), step, wanted, acts, tapped);
    let on_down = move |ev: web_sys::PointerEvent| {
        ev.prevent_default();
        press.down(&ev);
    };
    let fill = Memo::new(move |_| {
        press.filling() && press.target().is_some() && can.try_get().unwrap_or(false)
    });
    let filling = move || fill.try_get().unwrap_or(false).to_string();
    let shown = move || state.try_get().unwrap_or("off");
    view! {
        <button
            type="button"
            class=class
            use:owns_touches=touch_keys
            class:failed=move || failed.try_get().unwrap_or(false)
            data-testid=testid
            data-name=name
            aria-label=label
            data-state=shown
            data-holding=filling
            on:pointerdown=on_down
            on:pointermove=move |ev| press.moved(&ev)
            on:pointerup=move |ev| press.up(&ev)
            on:pointercancel=move |ev| press.cancel(&ev)
            on:lostpointercapture=move |ev| press.cancel(&ev)
        >
            {children()}
        </button>
    }
}
