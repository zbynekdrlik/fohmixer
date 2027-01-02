//! The key REC VOICE behind MORE (#360; the words and what a tap does:
//! `behave::voice`), and in the column under LOCK while it records. Not there
//! on a hub that records no voice. A tap goes to the hub at the finger's
//! down; the hub's answer is the new state, shown at once, or why nothing
//! began, shown for a few seconds on this page alone.

use std::time::Duration;

use fohmixer_proto::voice::{VOICE, VoiceAnswer, VoicePress, VoiceState};
use leptos::prelude::*;

use super::more::MoreItem;
use super::owns_touches;
use crate::behave::label::word_room;
use crate::behave::voice::{Look, SAID_MS, Said, look, press, stands};
use crate::store::LiveStore;
use crate::{auth, dom, net};

/// How often the running time is said anew.
const TICK: Duration = Duration::from_millis(250);

/// Sends `press`; the answer, or why there is none.
async fn send(store: LiveStore, press: VoicePress) -> Result<VoiceAnswer, String> {
    let body = serde_json::to_string(&press).unwrap_or_default();
    match net::put_json(VOICE, &body).await {
        Ok((200, body)) => serde_json::from_str(&body).map_err(|e| format!("no answer of it: {e}")),
        Ok((status, body)) => {
            if status == 401 {
                auth::ask(store.session);
            }
            Err(format!("HTTP {status}: {}", net::api_message(&body)))
        }
        Err(why) => Err(format!("no answer: {why}")),
    }
}

/// The key's place among MORE's controls, once the hub said how it stands.
#[component]
pub fn VoiceKey() -> impl IntoView {
    let store = expect_context::<LiveStore>();
    let there = Memo::new(move |_| store.voice.try_with(Option::is_some).unwrap_or(false));
    let up = Memo::new(move |_| {
        let up = |voice: &Option<(VoiceState, f64)>| voice.as_ref().is_some_and(|v| stands(&v.0));
        store.voice.try_with(up).unwrap_or(false)
    });
    move || {
        there
            .try_get()
            .unwrap_or(false)
            .then(|| view! { <MoreItem up=up><Key /></MoreItem> })
    }
}

#[component]
fn Key() -> impl IntoView {
    let store = expect_context::<LiveStore>();
    let said = RwSignal::new(None::<Said>);
    let failed = RwSignal::new(false);
    let sending = StoredValue::new(false);
    let now = RwSignal::new(dom::now());
    if let Ok(handle) = set_interval_with_handle(
        move || {
            let _ = now.try_set(dom::now());
        },
        TICK,
    ) {
        on_cleanup(move || handle.clear());
    }
    // What the hub said is over after a while.
    let fresh = move |at: f64| said.try_get().flatten().filter(|s| at - s.at < SAID_MS);
    let looks = Memo::new(move |_| {
        let at = now.try_get().unwrap_or_default();
        let connected = store.connected.try_get().unwrap_or(false);
        let (state, came) = store.voice.try_get().flatten().unwrap_or_default();
        look(&state, at - came, fresh(at).map(|s| s.why), connected)
    });
    let part = move |part: fn(Look) -> String| looks.try_get().map(part).unwrap_or_default();
    let on_down = move |ev: web_sys::PointerEvent| {
        ev.prevent_default();
        let at = dom::now();
        let (state, _) = store
            .voice
            .try_get_untracked()
            .flatten()
            .unwrap_or_default();
        let last = said.try_get_untracked().flatten();
        let last = last.filter(|s| at - s.at < SAID_MS);
        let connected = store.connected.try_get_untracked().unwrap_or(false);
        let Some(press) = press(&state, last, at).filter(|_| connected) else {
            return;
        };
        // One start at a time; a stop goes always.
        let starts = press != VoicePress::Stop;
        if starts && sending.try_get_value().unwrap_or(true) {
            return;
        }
        let _ = sending.try_set_value(starts);
        leptos::task::spawn_local(async move {
            let answer = send(store, press).await;
            if starts {
                let _ = sending.try_set_value(false);
            }
            match answer {
                Ok(answer) => {
                    let at = dom::now();
                    let _ = now.try_set(at);
                    // How it stands comes over the socket alone: this answer
                    // may be older than what was told there meanwhile (#385).
                    let _ = said.try_set(answer.refused.map(|why| Said { why, at }));
                }
                Err(why) => {
                    dom::log(&format!("the voice's recording: {why}"));
                    super::fail_flash(failed)(why);
                }
            }
        });
    };
    // The key owns its touches (#43 PR G); it writes no key.
    let no_keys: Vec<String> = Vec::new();
    view! {
        <button
            type="button"
            class="btn rule-btn voice-key"
            use:owns_touches=no_keys
            class:failed=move || failed.try_get().unwrap_or(false)
            data-testid="voice-key"
            data-state=move || part(|look| look.state.to_string())
            aria-label="Record the voice in a silent hall"
            on:pointerdown=on_down
        >
            <span class="btn-text" style=move || part(|look| word_room(look.label))>
                {move || part(|look| look.label.to_string())}
            </span>
            <span class="btn-sub" data-testid="voice-says">
                {move || part(|look| look.sub)}
            </span>
        </button>
    }
}
