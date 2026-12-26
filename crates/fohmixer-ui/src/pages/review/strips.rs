//! The recording's strips: the app's own (`components::strip::StripView`),
//! read from the history at the moment shown, and who set each fader.

use std::sync::Arc;

use fohmixer_proto::layout::MeterSource;
use leptos::prelude::*;

use crate::auth::Session;
use crate::behave::review::moves::{By, who};
use crate::behave::review::song::Song;
use crate::behave::review::strips::{mute_slot, volume_slot};
use crate::binding::{StripSubs, strip_subs};
use crate::components::Settings;
use crate::components::strip::StripView;
use crate::store::LiveStore;

#[component]
pub fn Strips(song: Arc<Song>, at: Memo<u64>, session: RwSignal<Session>) -> impl IntoView {
    // Never started: no socket, nothing a strip could do goes anywhere.
    let store = LiveStore::new(session);
    provide_context(store);
    store.painted(song.colors.clone());
    let settings = Settings {
        shaping: false,
        meter_source: MeterSource::Lr,
        law: song.law,
    };
    let subs: Vec<StripSubs> = song
        .strips
        .iter()
        .map(|strip| strip_subs(strip, settings.meter_source))
        .collect();
    let told = song.clone();
    let shown = StoredValue::new(vec![(None, None); subs.len()]);
    Effect::new(move |_| {
        let Some(t) = at.try_get() else { return };
        for (nth, (strip, subs)) in told.history.strips.iter().zip(&subs).enumerate() {
            let values = &strip.values;
            let stands = (
                values.volume.step(t).map(|step| step.t),
                values.mute.step(t).map(|step| step.t),
            );
            // Only what changed is told: a frame has every strip's values.
            let before = shown.try_update_value(|all| std::mem::replace(&mut all[nth], stands));
            let Some(before) = before else { return };
            if let Some(volume) = subs.volume.as_ref().filter(|_| before.0 != stands.0) {
                store.stood(volume, volume_slot(values, t));
            }
            if let Some(mute) = subs.mute.as_ref().filter(|_| before.1 != stands.1) {
                store.stood(mute, mute_slot(values, t));
            }
        }
    });
    let loud = song.clone();
    let readings = Memo::new(move |_| at.try_get().map(|t| loud.readings(t)));
    Effect::new(move |_| {
        if let Some(Some(items)) = readings.try_get() {
            store.sounded(items);
        }
    });
    let slots = song
        .strips
        .iter()
        .enumerate()
        .map(|(nth, strip)| {
            let of = song.clone();
            let by = Memo::new(move |_| who(&of.history, nth, at.try_get()?));
            view! {
                <div class="slot">
                    <StripView strip=strip.clone() settings=settings read_only=true />
                    {move || by.try_get().flatten().map(Badge)}
                </div>
            }
        })
        .collect_view();
    view! {
        <div class="st" data-testid="review-strips">
            <div class="mix" inert=true>
                {slots}
            </div>
        </div>
    }
}

/// Who set the fader: the engineer's hand or a rule of the tablet.
#[expect(non_snake_case, reason = "a view, named as one")]
fn Badge(by: By) -> impl IntoView {
    let hand = by == By::Hand;
    view! {
        <span class="who" class:hand=hand data-testid="who">
            {by.text()}
        </span>
    }
}
