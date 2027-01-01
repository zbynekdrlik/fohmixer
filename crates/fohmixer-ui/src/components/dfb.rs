//! dfb's module on a microphone's track (#364, #372; `behave::dfb`): its
//! [`Module`] as the page knows it, and the key right above SEL on the
//! microphone's strip. A hold of SEL's length switches the module of this
//! microphone alone, a tap does nothing: the key stands beside the fader.

use fohmixer_proto::layout::{MeterSource, Strip};
use leptos::prelude::*;
use serde_json::json;

use super::hold_key::{Flash, HoldKey};
use super::key_of;
use crate::behave::dfb::{DfbLook, amount, is_on, look, wanted};
use crate::behave::hold::HOLD_MS;
use crate::behave::lufs::track_key;
use crate::binding::{SubSpec, strip_subs};
use crate::store::{LiveStore, Slot};

/// A microphone's module: Live's `Amount` of it and the hub's word.
#[derive(Clone, Copy)]
pub struct Module {
    store: LiveStore,
    spec: StoredValue<SubSpec>,
    slot: RwSignal<Slot>,
    /// What the key and the channel's page show.
    pub look: Memo<DfbLook>,
}

impl Module {
    /// The module of a strip; none on a track without one.
    pub fn of(store: LiveStore, strip: &Strip) -> Option<Self> {
        let spec = strip_subs(strip, MeterSource::Level).dfb?;
        let slot = store.slot(&spec);
        let track = StoredValue::new(track_key(&strip.binding));
        let look = Memo::new(move |_| {
            let item = track
                .try_with_value(|track| {
                    let (instance, target) = track.as_ref()?;
                    store
                        .dfb
                        .try_with(|d| d.module(instance, target).cloned())?
                })
                .flatten();
            slot.try_with(|s| look(s, item.as_ref()))
                .unwrap_or(DfbLook::Unknown)
        });
        Some(Self {
            store,
            spec: StoredValue::new(spec),
            slot,
            look,
        })
    }

    /// The key its writes go under (the flight recorder's).
    pub fn keys(self) -> Vec<String> {
        self.spec.try_with_value(key_of).into_iter().collect()
    }

    /// Whether it is on, as Live said last; none until then, and none
    /// without the hub.
    pub fn on(self) -> Option<bool> {
        let connected = self.store.connected.try_get().unwrap_or(false);
        self.slot
            .try_with(|s| is_on(s.number()))
            .flatten()
            .filter(|_| connected)
    }

    /// The same, for a touch (it follows nothing).
    fn on_now(self) -> Option<bool> {
        untrack(move || self.on())
    }

    /// What a hold would switch it to now.
    fn wanted(self) -> Option<bool> {
        let look = self.look.try_get().unwrap_or(DfbLook::Unknown);
        wanted(self.on(), look)
    }

    /// Switches it; `flash` hears a refusal.
    pub fn switch(self, on: bool, flash: Flash) {
        let _ = self.spec.try_with_value(|s| {
            self.store.set(
                &s.instance,
                &s.target,
                &s.prop,
                json!(amount(on)),
                true,
                Some(flash),
            )
        });
    }
}

/// The key above SEL: `DFB` and under it what the module does.
#[component]
pub fn DfbKey(module: Module) -> impl IntoView {
    let can = Signal::derive(move || module.wanted().is_some());
    let wanted = move || untrack(move || module.wanted());
    let already = move |on: &bool| module.on_now() == Some(*on);
    let act = move |on: bool, flash: Flash| module.switch(on, flash);
    let shown = move || module.look.try_get().unwrap_or(DfbLook::Unknown);
    let state = Signal::derive(move || shown().name());
    view! {
        <HoldKey
            keys=module.keys()
            wanted=wanted
            already=already
            can=can
            act=act
            button="dfb"
            class="strip-dfb"
            testid="dfb-key"
            label="DFB (hold)"
            state=state
            hold_ms=HOLD_MS
        >
            <span class="strip-dfb-key" aria-hidden="true">
                <b>"DFB"</b>
                <i data-testid="dfb-word">{move || shown().short()}</i>
            </span>
        </HoldKey>
    }
}
