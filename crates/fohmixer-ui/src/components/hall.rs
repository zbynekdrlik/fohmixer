//! The key HALL in the column under LOCK (#366): how loud it is where the
//! tablet lies, the mean of the last ten seconds, or in a word why there is
//! no level. It stands there on and off (#367: a key that hides when it is
//! off is gone), on every page but the MBC operator's. A tap at its lift switches the tablet's microphone: a
//! browser lets a page's audio start only in a user's gesture, and on a touch
//! screen the lift is one. The decisions are `behave::hall`, the microphone
//! `crate::hall::Hall`; `hall.css` the look.

use leptos::prelude::*;

use super::{owns_touches, trace_touch};
use crate::behave::hall::{LABEL, in_hall, says};
use crate::behave::label::word_room;
use crate::hall::Hall;
use crate::store::LiveStore;

#[component]
pub fn HallKey() -> impl IntoView {
    let store = expect_context::<LiveStore>();
    let here = Memo::new(move |_| {
        store
            .instances
            .try_with(|lives| in_hall(lives.keys().map(String::as_str)))
            .unwrap_or(false)
    });
    use_context::<Hall>().map(|hall| {
        view! {
            <Show when=move || here.try_get().unwrap_or(false)>
                <Key hall=hall />
            </Show>
        }
    })
}

#[component]
fn Key(hall: Hall) -> impl IntoView {
    let mic = move || hall.mic.try_get().unwrap_or_default();
    let line = Memo::new(move |_| says(mic(), hall.mean.try_get().flatten()));
    let down = StoredValue::new(None::<i32>);
    let on_down = move |ev: web_sys::PointerEvent| {
        ev.prevent_default();
        let _ = down.try_set_value(Some(ev.pointer_id()));
    };
    let on_cancel = move |_: web_sys::PointerEvent| {
        let _ = down.try_set_value(None);
    };
    let on_up = move |ev: web_sys::PointerEvent| {
        ev.prevent_default();
        let pressed = down.try_update_value(Option::take).flatten();
        if super::listen::lifted_on(&ev, pressed) {
            trace_touch("tap", &[], ev.pointer_id());
            hall.tap();
        }
    };
    // The key owns its touches (#43 PR G); it writes no key.
    let no_keys: Vec<String> = Vec::new();
    view! {
        <button
            type="button"
            class="btn rule-btn hall-key"
            use:owns_touches=no_keys
            data-testid="hall-key"
            data-state=move || mic().name()
            aria-pressed=move || mic().is_on().to_string()
            aria-label="Measure how loud the hall is with this tablet's microphone"
            on:pointerdown=on_down
            on:pointerup=on_up
            on:pointercancel=on_cancel
        >
            <span class="btn-text" style=word_room(LABEL)>
                {LABEL}
            </span>
            <span class="btn-sub" data-testid="hall-level">
                {move || line.try_get().unwrap_or_default()}
            </span>
        </button>
    }
}
