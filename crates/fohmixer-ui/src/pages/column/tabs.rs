//! MORE's keys that are no control of a Live (#348): PRESENTER (#90), REVIEW
//! (#320) and the tag manual's TAGS (#68); IEM MIXER's is `pages::iem`'s and
//! ARRANGE's `pages::sectors`'s. A choice of one closes MORE.

use leptos::prelude::*;

use crate::app::{Place, Turn};
use crate::behave::presenter::{TAB_TITLE, tab_dot};
use crate::components::owns_touches;
use crate::pages::surface::{Extra, Nav};
use crate::store::LiveStore;

/// Whether this hub has a Presenter and it (or the hub) is unreachable, read
/// tracked.
pub(super) fn presenter_away(store: LiveStore) -> bool {
    let online = store
        .presenter
        .try_with(|p| p.as_ref().map(|p| p.online))
        .flatten();
    let connected = store.connected.try_get().unwrap_or(false);
    online.is_some_and(|online| tab_dot(online, connected))
}

/// Presenter's key: a small red dot while Presenter (or the hub) is
/// unreachable, no words.
#[component]
pub(super) fn PresenterTab() -> impl IntoView {
    let nav = expect_context::<Nav>();
    let offline = move || presenter_away(nav.store);
    let lit = move || nav.shown_extra() == Extra::Presenter;
    // A tab owns its touches (#43 PR G); it writes no key.
    let no_keys: Vec<String> = Vec::new();
    view! {
        <button
            type="button"
            class="tab"
            use:owns_touches=no_keys
            class:selected=lit
            data-testid="presenter-tab"
            data-selected=move || lit().to_string()
            data-offline=move || offline().to_string()
            on:pointerdown=move |_| nav.show_extra(Extra::Presenter)
        >
            {TAB_TITLE}
            <Show when=offline>
                <i class="tab-dot" data-testid="presenter-dot"></i>
            </Show>
        </button>
    }
}

/// The way to the recordings of the band's mix (#320): a page in the mixer's
/// place, not a pane beside its faders, so it is never the one lit.
#[component]
pub(super) fn ReviewTab() -> impl IntoView {
    let turn = expect_context::<Turn>();
    // A tab owns its touches (#43 PR G); it writes no key.
    let no_keys: Vec<String> = Vec::new();
    view! {
        <button
            type="button"
            class="tab"
            use:owns_touches=no_keys
            data-testid="review-tab"
            on:pointerdown=move |_| turn.to(Place::Review)
        >
            "REVIEW"
        </button>
    }
}

/// The tag manual's key (#68): opens the manual over the screen.
#[component]
pub(super) fn TagsKey() -> impl IntoView {
    let nav = expect_context::<Nav>();
    // It owns its touches (#43 PR G); it writes no key.
    let no_keys: Vec<String> = Vec::new();
    view! {
        <button
            type="button"
            class="tab"
            use:owns_touches=no_keys
            data-testid="manual-open"
            on:pointerdown=move |ev| {
                ev.prevent_default();
                nav.fold.close();
                nav.open_manual();
            }
        >
            "TAGS"
        </button>
    }
}
