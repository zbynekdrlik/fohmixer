//! The marks (#348, the owner's approved `docs/mockups/column-use-v1.html`):
//! STAGE, REVERB and AUTOTUNE run by themselves, so in the column each is a
//! small row with what it does now, and a tap on the field opens their
//! buttons (`components::rail`), which hold as they always did. A row reads
//! what its button shows, so the two never disagree: every rule's button is
//! in the page all the time and says here what it shows ([`RuleFeeds`]). The
//! words are `behave::column::marks`'s, the opening `components::fold`'s.

use leptos::prelude::*;

use super::fold::ColumnFold;
use super::owns_touches;
use crate::behave::column::Opened;
use crate::behave::column::marks::{mark, name};
use crate::behave::rail::{RailLook, Rule};
use crate::store::{LiveStore, Readiness};

/// What a rule's button shows, for its row.
#[derive(Clone, Copy)]
pub struct RuleFeed {
    pub rule: Rule,
    pub look: Memo<RailLook>,
    pub state: Memo<Readiness>,
}

/// The rules of the column, each added by its button as it is made (a
/// context of the column, which they live and go with).
#[derive(Clone, Copy)]
pub struct RuleFeeds(RwSignal<Vec<RuleFeed>>);

impl RuleFeeds {
    pub fn new() -> Self {
        Self(RwSignal::new(Vec::new()))
    }

    /// A rule's button is there.
    pub fn add(self, feed: RuleFeed) {
        let _ = self.0.try_update(|all| all.push(feed));
    }
}

impl Default for RuleFeeds {
    fn default() -> Self {
        Self::new()
    }
}

/// The field with a row for each of the column's rules; not there on a page
/// without one.
#[component]
pub fn RuleMarks() -> impl IntoView {
    let feeds = expect_context::<RuleFeeds>();
    let fold = expect_context::<ColumnFold>();
    move || {
        let feeds = feeds.0.try_get().unwrap_or_default();
        (!feeds.is_empty()).then(|| {
            let rows = feeds
                .into_iter()
                .map(|feed| view! { <MarkRow feed=feed /> })
                .collect_view();
            // The field owns its touches (#43 PR G); it writes no key.
            let no_keys: Vec<String> = Vec::new();
            view! {
                <button
                    type="button"
                    class="rule-marks"
                    use:owns_touches=no_keys
                    data-testid="rule-marks"
                    title="Open the buttons"
                    aria-expanded=move || (fold.opened() == Opened::Rules).to_string()
                    on:pointerdown=move |ev| {
                        ev.prevent_default();
                        fold.open_rules();
                    }
                >
                    {rows}
                </button>
            }
        })
    }
}

/// One rule's row: its light, its name and what it does now.
#[component]
fn MarkRow(feed: RuleFeed) -> impl IntoView {
    let store = expect_context::<LiveStore>();
    let RuleFeed { rule, look, state } = feed;
    let row = Memo::new(move |_| {
        let ready = state.try_get().unwrap_or(Readiness::Waiting);
        look.try_with(|look| {
            store
                .autotune
                .try_with(|tune| mark(rule, ready, look, tune.shown()))
        })
        .flatten()
    });
    let lit = move || row.try_with(|r| r.as_ref().is_some_and(|r| r.lit));
    let lit = move || lit().unwrap_or(false).to_string();
    let tone = move || row.try_with(|r| r.as_ref().map(|r| r.tone.name()));
    let word = move || row.try_with(|r| r.as_ref().map(|r| r.word.clone()));
    view! {
        <span
            class="mark"
            data-testid="rule-mark"
            data-rule=rule.button()
            data-lit=lit
            data-tone=move || tone().flatten()
        >
            <i class="mark-light"></i>
            <span>{name(rule)}</span>
            <b data-testid="mark-word">{move || word().flatten()}</b>
        </span>
    }
}
