//! MORE (#348, the owner's approved `docs/mockups/column-use-v1.html`): the
//! column's keys that are needed now and then, behind one key of its head.
//! They open over the layouts and the rail; `components::fold` opens and
//! closes them. Every key is in the page once and all the time, only drawn or
//! not, so a press that goes on when MORE closes is never cut off and
//! TECHALERT's wash is there with its button. A key that is on, or whose track is not
//! in the set, stands in the column by itself, under HALL
//! (`behave::column::stands`).

use fohmixer_proto::layout::Control;
use leptos::prelude::*;

use super::fold::ColumnFold;
use super::params::{targets_of, toggle_state};
use super::voice::VoiceKey;
use super::{ControlView, owns_touches, readiness, slot_of};
use crate::behave::column::{MORE, MoreDot, Opened, flag_on, more_lit, stands, toggle_on};
use crate::binding::{mute_sub, solo_sub};
use crate::store::{LiveStore, Slot};

/// The key MORE: lit while its keys are open or a page chosen there is shown
/// (`behind`), with the `dot` of a page behind it.
#[component]
pub fn MoreKey(
    #[prop(into)] behind: Signal<bool>,
    #[prop(into)] dot: Signal<MoreDot>,
    /// It takes a row of the head.
    #[prop(into)]
    whole: Signal<bool>,
) -> impl IntoView {
    let fold = expect_context::<ColumnFold>();
    let open = move || fold.opened() == Opened::More;
    let lit = move || more_lit(fold.opened(), behind.try_get().unwrap_or(false));
    let dot = move || {
        dot.try_get()
            .and_then(MoreDot::name)
            .map(|name| view! { <i class="more-dot" data-testid="more-dot" data-dot=name></i> })
    };
    // The key owns its touches (#43 PR G); it writes no key.
    let no_keys: Vec<String> = Vec::new();
    view! {
        <button
            type="button"
            class="tab"
            use:owns_touches=no_keys
            class:selected=lit
            class:whole=move || whole.try_get().unwrap_or(false)
            data-testid="more"
            data-selected=move || lit().to_string()
            aria-expanded=move || open().to_string()
            on:pointerdown=move |ev| {
                ev.prevent_default();
                fold.tap_more();
            }
        >
            {MORE}
            {dot}
        </button>
    }
}

/// MORE's keys, in three groups: the `pages`, the column's `controls` that
/// are off most of the time with REC VOICE (#360) after them, and the `tools`
/// (LOCK, #383, and ARRANGE).
#[component]
pub fn MoreKeys(pages: AnyView, controls: Vec<Control>, tools: AnyView) -> impl IntoView {
    let controls = controls
        .into_iter()
        .map(|control| view! { <MoreControl control=control /> })
        .collect_view();
    view! {
        <div class="more-keys" data-testid="more-keys">
            <div class="more-group">{pages}</div>
            <hr />
            <div class="more-group">
                {controls}
                <VoiceKey />
            </div>
            <hr />
            <div class="more-group">{tools}</div>
        </div>
    }
}

/// A place for one of MORE's keys: drawn while MORE is open, and in the
/// column while `up`. As it comes to stand there or leaves it, the keys after
/// it move.
#[component]
pub fn MoreItem(
    #[prop(into, default = Signal::from(false))] up: Signal<bool>,
    children: Children,
) -> impl IntoView {
    let fold = expect_context::<ColumnFold>();
    Effect::new(move |before: Option<bool>| {
        let now = up.try_get().unwrap_or(false);
        if before.is_some_and(|before| before != now) {
            fold.key_moved();
        }
        now
    });
    view! {
        <div class="more-item" data-up=move || up.try_get().unwrap_or(false).to_string()>
            {children()}
        </div>
    }
}

/// One of the rail's controls behind MORE.
#[component]
fn MoreControl(control: Control) -> impl IntoView {
    let up = control_stands(expect_context::<LiveStore>(), &control);
    view! {
        <MoreItem up=up>
            <ControlView control=control />
        </MoreItem>
    }
}

/// Whether `control` stands in the column by itself now: a toggle by its
/// targets, any other by the one flag its button shows.
fn control_stands(store: LiveStore, control: &Control) -> Memo<bool> {
    let spec = match control {
        Control::ParamToggle { targets, .. } => {
            let targets = targets_of(store, targets);
            let slots: Vec<_> = targets.iter().map(|t| t.slot).collect();
            return Memo::new(move |_| {
                stands(toggle_on(toggle_state(&targets, true)), readiness(&slots))
            });
        }
        Control::Solo { binding, .. } => solo_sub(binding),
        Control::Alert { binding, .. } => mute_sub(binding),
        _ => None,
    };
    let slot = slot_of(store, spec.as_ref());
    let control = control.clone();
    Memo::new(move |_| {
        let flag = slot.try_with(Slot::flag).flatten();
        stands(flag_on(&control, flag), readiness(&[slot]))
    })
}
