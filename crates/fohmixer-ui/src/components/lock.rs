//! The key LOCK behind MORE (#346, #383; the words and what a hold does:
//! `behave::lock`): a [`HoldKey`] in the look of a two-line rail button. While
//! a person holds the sets it stands in the column, to be given back. Not
//! there on a hub that keeps no locks. The hub's
//! answer to the hold is the new state, shown at once; a refusal flashes the
//! key and the state the hub reads next says why.

use fohmixer_proto::lock::{LOCK, LockPress, LockView};
use leptos::prelude::*;

use super::hold_key::{Flash, HoldKey};
use super::more::MoreItem;
use super::scene_news::local_hours_minutes;
use crate::behave::eq::hh_mm;
use crate::behave::label::word_room;
use crate::behave::lock::{HELD, LABEL, already, look, press};
use crate::store::LiveStore;
use crate::{auth, dom, net};

/// The page's local time of `at` (unix seconds).
fn clock(at: u64) -> String {
    let (hours, minutes) = local_hours_minutes(at as f64 * 1000.0);
    hh_mm(hours, minutes)
}

/// Sends `press`; what the hub answers is shown, or `flash` says it failed.
async fn send(store: LiveStore, press: LockPress, flash: Flash) {
    let body = serde_json::to_string(&press).unwrap_or_default();
    let why = match net::put_json(LOCK, &body).await {
        Ok((200, body)) => match serde_json::from_str::<LockView>(&body) {
            Ok(view) => {
                let _ = store.lock.try_set(Some(view));
                return;
            }
            Err(e) => format!("not a lock's state: {e}"),
        },
        Ok((status, body)) => {
            if status == 401 {
                auth::ask(store.session);
            }
            format!("HTTP {status}: {}", net::api_message(&body))
        }
        Err(why) => format!("no answer: {why}"),
    };
    dom::log(&format!("the lock: {why}"));
    flash(why);
}

/// The key, once the hub said who works in the sets.
#[component]
pub fn LockKey() -> impl IntoView {
    let store = expect_context::<LiveStore>();
    let there = Memo::new(move |_| store.lock.try_with(Option::is_some).unwrap_or(false));
    move || there.try_get().unwrap_or(false).then(|| view! { <Key /> })
}

#[component]
fn Key() -> impl IntoView {
    let store = expect_context::<LiveStore>();
    let read = move |f: &dyn Fn(&LockView, bool) -> (&'static str, String)| {
        let connected = store.connected.try_get().unwrap_or(false);
        store
            .lock
            .try_with(|view| view.as_ref().map(|view| f(view, connected)))
            .flatten()
            .unwrap_or_default()
    };
    let looks = Memo::new(move |_| read(&|view, connected| look(view, connected, clock)));
    let state = Signal::derive(move || looks.try_get().unwrap_or_default().0);
    let text = move || looks.try_get().unwrap_or_default().1;
    let wanted = move || {
        let connected = store.connected.try_get_untracked().unwrap_or(false);
        store
            .lock
            .try_with_untracked(|view| view.as_ref().and_then(|view| press(view, connected)))
            .flatten()
    };
    let done = move |press: &LockPress| {
        store
            .lock
            .try_with_untracked(|view| view.as_ref().is_some_and(|view| already(view, press)))
            .unwrap_or(false)
    };
    let act = move |press: LockPress, flash: Flash| {
        leptos::task::spawn_local(send(store, press, flash));
    };
    let held = Signal::derive(move || state.try_get() == Some(HELD));
    let can = Signal::derive(move || state.try_get().is_some_and(|state| state != "unknown"));
    view! {
        <MoreItem up=held>
            <HoldKey
                keys=Vec::new()
                wanted=wanted
                already=done
                can=can
                act=act
                button="lock"
                class="btn rule-btn lock-key"
                testid="lock-key"
                label="Lock Ableton for the engineer (hold)"
                state=state
            >
                <span class="btn-text" style=word_room(LABEL)>
                    {LABEL}
                </span>
                <span class="btn-sub" data-testid="lock-who">
                    {text}
                </span>
                <span class="hold" aria-hidden="true"></span>
            </HoldKey>
        </MoreItem>
    }
}
