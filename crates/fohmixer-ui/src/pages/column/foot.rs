//! The control column's foot (#148, the owner's ruling of 29.10.2026): what
//! the page tells, small and dim, under everything that is touched.

use leptos::prelude::*;

use crate::app::version_text;
use crate::behave::live_down::{LiveWord, foot_lives};
use crate::components::listen::ListenLine;
use crate::components::login_line::LoginLine;
use crate::components::owns_touches;
use crate::components::rec::RecKey;
use crate::components::scene_news::{NowLine, SceneLine};
use crate::store::{Badge, LiveStore};

/// The foot: the login line and LOG OUT where the login is worth a line
/// (#184), what goes on, then the status (the dropout counter, the badges,
/// REC, the version); a red state stays red. The Stream Deck's capture
/// listener lifts no hold on a down there, as in the head (`.column-foot`).
#[component]
pub(super) fn ColumnFoot() -> impl IntoView {
    view! {
        <div class="column-foot" data-testid="column-foot">
            <LoginLine />
            <SceneLine />
            <NowLine />
            <ListenLine />
            <StatusCluster />
        </div>
    }
}

/// The dropout counter (#43, §4.4; the owner's ruling of 2026-10-03): a
/// small number, the link's dropouts since the last tap, red while one
/// lasts; a tap resets it to 0. No words, no sound, no blinking: space on
/// the tablet is scarce and live mixing must not be disturbed.
#[component]
fn DropoutCounter() -> impl IntoView {
    let store = expect_context::<LiveStore>();
    let counter = store.dropouts;
    let on_down = move |ev: web_sys::PointerEvent| {
        ev.prevent_default();
        store.reset_dropouts();
    };
    let active = move || counter.get().active;
    // The counter is a tap target: it owns its touches (#43 PR G).
    let no_keys: Vec<String> = Vec::new();
    view! {
        <button
            type="button"
            class="dropouts"
            use:owns_touches=no_keys
            class:active=active
            data-testid="dropouts"
            data-active=move || active().to_string()
            on:pointerdown=on_down
        >
            {move || counter.get().count.to_string()}
        </button>
    }
}

/// The dropout counter, one short line per Live in words (#178, the owner's
/// approved mockup live-down-v2 with the main session's ruling: `BAND not
/// running` / `no set` / `on`; `—` while the page has no hub connection,
/// which the counter shows; a busy Live's word in the warning colour), and
/// the version, at the column's foot. The foot keeps its height in every
/// state, so the rail and the stage miniature never lose room to it; the
/// hint lives on the down strips.
#[component]
fn StatusCluster() -> impl IntoView {
    let store = expect_context::<LiveStore>();
    let badges = move || {
        let words = store.live.try_get().unwrap_or_default();
        let instances = store.instances.try_get().unwrap_or_default();
        // Another hub's Live (#184) is left out while this hub holds its own.
        let shown = foot_lives(&instances);
        instances
            .into_iter()
            .filter(|(name, _)| shown.contains(name))
            .map(|(name, instance)| {
                let state = Badge::of(&instance).name();
                let word = words.get(&name).copied();
                let live = word.map(LiveWord::name);
                let text = word.map_or("—", LiveWord::word);
                let instance_name = name.clone();
                view! {
                    <span
                        class={format!("badge {state}")}
                        data-testid="badge"
                        data-instance=instance_name
                        data-state=state
                        data-live=live
                    >
                        <span class="badge-name">{name}</span>
                        <span class="badge-word" data-testid="badge-word">{text}</span>
                    </span>
                }
            })
            .collect_view()
    };
    view! {
        <div class="status-cluster">
            <DropoutCounter />
            // The badges in a box of their own (no box on a tablet:
            // `display: contents`), so a low phone's foot wraps a third
            // instance's badge under the others (#148 review).
            <span class="badges">{badges}</span>
            <RecKey />
            <span class="version" data-testid="version">{version_text()}</span>
        </div>
    }
}
