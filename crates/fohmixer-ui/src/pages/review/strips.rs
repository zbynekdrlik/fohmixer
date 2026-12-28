//! The recording's strips: the app's own (`components::strip::StripView`),
//! read from the history at the moment shown, and who set each fader. Only
//! those that can be heard on it, without the ones somebody hid (#344);
//! while somebody chooses, each has its × and the hidden ones wait beside.

use std::sync::Arc;

use fohmixer_proto::layout::MeterSource;
use fohmixer_proto::sectors::StripRef;
use leptos::prelude::*;

use crate::auth::Session;
use crate::behave::review::by::By;
use crate::behave::review::song::Song;
use crate::behave::review::strips::{mute_slot, volume_slot};
use crate::behave::review::view::{Choice, strip_ref};
use crate::binding::{StripSubs, strip_subs};
use crate::components::Settings;
use crate::components::strip::StripView;
use crate::store::LiveStore;

#[component]
pub fn Strips(
    song: Arc<Song>,
    at: Memo<u64>,
    session: RwSignal<Session>,
    choice: RwSignal<Choice>,
) -> impl IntoView {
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
    let choosing = Memo::new(move |_| choice.try_with(Choice::choosing) == Some(true));
    let put = move |strip: &StripRef, hidden: bool| {
        let _ = choice.try_update(|choice| choice.put(strip, hidden));
    };
    let mut slots = Vec::new();
    let mut back = Vec::new();
    for nth in song.offered.iter().copied() {
        let (strip, of) = (song.strips[nth].clone(), song.clone());
        let name = strip_ref(&song.history.strips[nth]);
        let label = name.label.clone();
        let (hide, show) = (name.clone(), name.clone());
        let hidden = Memo::new(move |_| choice.try_with(|c| c.view().hides(&name)) == Some(true));
        let by = Memo::new(move |_| of.setters.at(nth, at.try_get()?));
        let cross = move || {
            let (hide, says) = (hide.clone(), format!("Hide {}", hide.label));
            (choosing.try_get() == Some(true)).then(|| {
                view! {
                    <button
                        type="button"
                        class="x"
                        data-testid="hide"
                        aria-label=says
                        on:click=move |_| put(&hide, true)
                    >
                        "×"
                    </button>
                }
            })
        };
        slots.push(view! {
            <Show when=move || hidden.try_get() == Some(false)>
                <div class="slot">
                    <div inert=true>
                        <StripView strip=strip.clone() settings=settings read_only=true />
                        {move || by.try_get().flatten().map(Badge)}
                    </div>
                    {cross.clone()}
                </div>
            </Show>
        });
        back.push(view! {
            <Show when=move || hidden.try_get() == Some(true) && choosing.try_get() == Some(true)>
                <button
                    type="button"
                    data-testid="unhide"
                    on:click={
                        let show = show.clone();
                        move |_| put(&show, false)
                    }
                >
                    <i>"+"</i>
                    {label.clone()}
                </button>
            </Show>
        });
    }
    let column = view! {
        <div class="hid" class:gone=move || choosing.try_get() != Some(true) data-testid="hidden">
            <h4>"HIDDEN"</h4>
            {back}
        </div>
    };
    view! {
        <div class="row">
            <div class="st" data-testid="review-strips">
                <div class="mix">{slots}</div>
            </div>
            {column}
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
