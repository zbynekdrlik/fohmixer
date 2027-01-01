//! The channel detail's DFB (#364, #372): the same switch as the key above
//! SEL, at the head of `detail-right`, where there is room to say in words
//! what the module does. Its title and state as MUTE ALARM's (`alarm-sec`)
//! and two keys, OFF and ON; a tap switches.

use leptos::prelude::*;

use super::dfb::Module;
use super::{fail_flash, owns_touches};
use crate::behave::dfb::{DfbLook, KEYS, word};

/// DFB of the strip shown.
#[component]
pub fn DetailDfb(module: Module) -> impl IntoView {
    let look = move || module.look.try_get().unwrap_or(DfbLook::Unknown);
    let keys = KEYS
        .into_iter()
        .map(|on| view! { <SwitchKey module=module pick=on /> })
        .collect_view();
    view! {
        <div class="alarm-sec dfb-sec" data-testid="detail-dfb" data-state=move || look().name()>
            <div class="col-head">
                <h2 class="detail-title">"DFB"</h2>
                <span class="col-now" data-testid="dfb-now">
                    {move || look().long()}
                </span>
            </div>
            <div class="alarm-keys">{keys}</div>
            <div class="lay-note dfb-note" data-testid="dfb-note">
                {move || look().note()}
            </div>
        </div>
    }
}

/// One key of the switch, pressed while the module is so.
#[component]
fn SwitchKey(module: Module, pick: bool) -> impl IntoView {
    let failed = RwSignal::new(false);
    let on_down = move |ev: web_sys::PointerEvent| {
        ev.prevent_default();
        module.switch(pick, fail_flash(failed));
    };
    let pressed = move || (module.on() == Some(pick)).to_string();
    let touch_keys = module.keys();
    view! {
        <button
            type="button"
            class="col-key alarm-key"
            use:owns_touches=touch_keys
            data-testid="dfb-switch"
            data-on=pick.to_string()
            aria-pressed=pressed
            data-refused=move || failed.try_get().unwrap_or(false).to_string()
            on:pointerdown=on_down
        >
            {word(pick)}
        </button>
    }
}
