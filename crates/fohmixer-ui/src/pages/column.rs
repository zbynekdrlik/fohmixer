//! The control column between a page's two sides (#63; by use since #348,
//! the owner's approved `docs/mockups/column-use-v1.html`), one for the rows
//! page and the sectors page. From the top: the phone's ✕, the head (the
//! mixer pages, ABLESET, DECK and MORE two by two, then the pager's tabs, the
//! views and SOLO ✕ where there are any), the middle (what the page puts
//! `above` the rail: the layouts, STREAM LUFS, the arrows; then the rules'
//! marks, LOCK, what stands there by itself from MORE, and the stage
//! miniature) and the foot (`foot`). What is touched at every service stands
//! in it, the rules that run by themselves are small rows whose tap opens
//! their buttons, and the rest lies behind MORE, whose keys open over the
//! middle alone, so the head and the foot stay. `behave::column` decides;
//! `components::{fold, rule_marks, more}` carry it out. Every control is
//! mounted once and stays, whatever is open.

use fohmixer_proto::layout::{Binding, Control, Layout, Page};
use leptos::html;
use leptos::prelude::*;
use serde_json::json;

use crate::behave::ableset::tab_dot;
use crate::behave::arrange_drag::Arrange;
use crate::behave::column::{
    ABLESET, DECK, Rank, is_wide, more_dot, page_pick_same, rank, whole_rows,
};
use crate::behave::iem::tab_dot as iem_dot;
use crate::behave::label::line_room;
use crate::behave::solo::soloed;
use crate::binding::{SubSpec, page_solos, solo_sub};
use crate::components::fold::ColumnFold;
use crate::components::hall::HallKey;
use crate::components::lock::LockKey;
use crate::components::more::{MoreItem, MoreKey, MoreKeys};
use crate::components::rule_marks::{RuleFeeds, RuleMarks};
use crate::components::{ControlView, fail_flash, key_of, owns_touches};
use crate::diag;
use crate::diag::trace::{self, TabStep};
use crate::dom;
use crate::pages::iem::IemTab;
use crate::pages::presenter::StageMini;
use crate::pages::surface::{Extra, Head, Nav, PagerRight};
use crate::store::{LiveStore, Slot};

mod foot;
mod tabs;

use foot::ColumnFoot;
use tabs::{PresenterTab, ReviewTab, TagsKey, presenter_away};

/// The shade under a phone's open column (#63): a tap on it closes the
/// column, and the faders under it take no touch meanwhile.
#[component]
pub(crate) fn ColumnShade() -> impl IntoView {
    let nav = expect_context::<Nav>();
    move || {
        nav.column_open.try_get().unwrap_or(false).then(|| {
            // It owns its touches (#43 PR G); it writes no key.
            let no_keys: Vec<String> = Vec::new();
            view! {
                <div
                    class="column-shade"
                    use:owns_touches=no_keys
                    data-testid="column-shade"
                    on:pointerdown=move |ev| close_column(nav, &ev)
                ></div>
            }
        })
    }
}

/// The phone's column closes at `ev` (its ✕, the shade).
fn close_column(nav: Nav, ev: &web_sys::PointerEvent) {
    ev.prevent_default();
    nav.open_column(false);
}

/// The control column of a page with the controls `rail` and the layout's
/// `global` ones, each in its place (`behave::column::rank`).
#[component]
pub(crate) fn Column(
    rail: Vec<Control>,
    global: Vec<Control>,
    node: NodeRef<html::Nav>,
    /// What the page has over the rail.
    above: AnyView,
    /// The sectors page's ARRANGE key, the first of MORE's tools.
    #[prop(optional)]
    arrange: Option<AnyView>,
) -> impl IntoView {
    let nav = expect_context::<Nav>();
    let fold = expect_context::<ColumnFold>();
    let store = nav.store;
    provide_context(RuleFeeds::new());
    let rail_ref = NodeRef::<html::Div>::new();
    let (mut rules, mut staying, mut behind) = (Vec::new(), Vec::new(), Vec::new());
    for control in rail.into_iter().chain(global) {
        match rank(&control) {
            Rank::Rule => rules.push(control),
            Rank::Column => staying.push(control),
            Rank::More => behind.push(control),
        }
    }
    let draw = |controls: Vec<Control>| {
        controls
            .into_iter()
            .map(|control| view! { <ControlView control=control /> })
            .collect_view()
    };
    let rules = draw(rules);
    let staying = draw(staying);
    let has_iem = move || store.iem.try_with(Option::is_some).unwrap_or(false);
    let has_presenter = move || store.presenter.try_with(Option::is_some).unwrap_or(false);
    let has_recordings = move || store.review.try_get().unwrap_or(false);
    let pages = view! {
        <Show when=has_iem>
            <MoreItem>
                <IemTab />
            </MoreItem>
        </Show>
        <Show when=has_presenter>
            <MoreItem>
                <PresenterTab />
            </MoreItem>
        </Show>
        <Show when=has_recordings>
            <MoreItem>
                <ReviewTab />
            </MoreItem>
        </Show>
    }
    .into_any();
    // ARRANGE's key stands in the column while the mode is on.
    let arranging = Signal::derive(move || nav.arrange.try_with(Arrange::is_on).unwrap_or(false));
    let tools = view! {
        {arrange.map(|key| view! { <MoreItem up=arranging>{key}</MoreItem> })}
        <MoreItem>
            <TagsKey />
        </MoreItem>
    }
    .into_any();
    // It owns its touches (#43 PR G); it writes no key.
    let close_keys: Vec<String> = Vec::new();
    view! {
        <nav
            class="column"
            data-testid="column"
            data-opened=move || fold.opened().name()
            data-guard=move || fold.guarded().to_string()
            node_ref=node
        >
            <button
                type="button"
                class="column-close"
                use:owns_touches=close_keys
                data-testid="column-close"
                on:pointerdown=move |ev| close_column(nav, &ev)
            >
                "✕ CLOSE"
            </button>
            <ColumnHead />
            <div class="column-mid">
                {above}
                <div class="rail" data-testid="rail" node_ref=rail_ref>
                    <RuleMarks />
                    <div class="rail-main">
                        <div class="rules" data-testid="rules">
                            {rules}
                        </div>
                        {staying}
                        <LockKey />
                        <HallKey />
                        <MoreKeys pages=pages controls=behind tools=tools />
                    </div>
                    <StageMini rail=rail_ref />
                </div>
            </div>
            <ColumnFoot />
        </nav>
    }
}

/// A page as the column lists it: its layout index, id and title.
pub type PageEntry = (usize, String, String);

/// The column's page tabs and its VIEWS (#68), each `(index, id, title)`
/// in the layout's order: a page is a tab, a view a VIEWS button, and a
/// pool-only view (#184: a linked Live's tag group, its faders only in
/// ARRANGE's pool) neither.
pub fn column_pages(layout: &Layout) -> (Vec<PageEntry>, Vec<PageEntry>) {
    let entry = |(i, p): (usize, &Page)| (i, p.id.clone(), p.title.clone());
    let tabs = layout
        .pages
        .iter()
        .enumerate()
        .filter(|(_, p)| !p.view)
        .map(entry)
        .collect();
    let views = layout
        .pages
        .iter()
        .enumerate()
        .filter(|(_, p)| p.view && !p.pool_only)
        .map(entry)
        .collect();
    (tabs, views)
}

/// The column's head: the mixer pages' tabs, ABLESET and DECK (each only
/// from a hub with one) and MORE, two by two; the pager's tabs, the views
/// and SOLO ✕ under them. The status is the column's foot ([`ColumnFoot`]).
#[component]
fn ColumnHead() -> impl IntoView {
    let nav = expect_context::<Nav>();
    let Head {
        layout,
        page,
        sub,
        sectored,
    } = expect_context::<Head>();
    // A view (#68) is no page tab: the column's VIEWS shows it; a
    // pool-only view (#184) is neither.
    let (tabs, views) = column_pages(&layout);
    let for_pager = layout.clone();
    // Every read tolerates a disposed value: a layout change disposes the
    // selection while the old column's effects may still run once.
    // While a view is shown (#68), the pager's tabs of the page before it
    // stay, dimmed.
    // The sectors page (#148) has the LAYOUTS block in their place. Under
    // an extra tab they show only while the pager's region lies in the
    // live right half (#148 review, `Extra::pager_tabs`).
    let pager_right = use_context::<PagerRight>();
    let pager_tabs = move || {
        let index = page.try_get().flatten()?;
        let right = pager_right.is_some_and(|p| p.0.try_get().unwrap_or(false));
        if !nav.shown_extra().pager_tabs(right) {
            return None;
        }
        if sectored.try_get().unwrap_or(false) {
            return None;
        }
        let shown = for_pager.pages.get(index)?;
        let (holder, dim) = if shown.view {
            let before = nav.before_view.try_get().flatten()?;
            (for_pager.pages.iter().find(|p| p.id == before)?, true)
        } else {
            (shown, false)
        };
        let buttons = holder
            .pager()?
            .pages
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let entry = (i, s.id.clone(), s.title.clone());
                view! { <PageTab entry=entry level=1 selected=sub /> }
            })
            .collect_view();
        Some(view! {
            <div class="seg" class:dim=dim data-testid="tabbar" data-level="1">
                {buttons}
            </div>
        })
    };
    // The views (#68): a button for each tag group the frame does not show.
    let views_bar = (!views.is_empty()).then(|| {
        let buttons = views
            .into_iter()
            .map(|(index, id, title)| {
                let lit = move || {
                    page.try_get().flatten() == Some(index) && nav.shown_extra() == Extra::None
                };
                // A view's button owns its touches (#43 PR G); it writes no key.
                let no_keys: Vec<String> = Vec::new();
                view! {
                    <button
                        type="button"
                        class="tab view"
                        use:owns_touches=no_keys
                        class:selected=lit
                        data-testid="view"
                        data-page=id
                        data-selected=move || lit().to_string()
                        on:pointerdown=move |_| nav.tap_view(index)
                    >
                        {title}
                    </button>
                }
            })
            .collect_view();
        view! {
            <div class="cap-title" data-testid="views-title">"Views"</div>
            <div class="seg views" data-testid="views">
                {buttons}
            </div>
        }
    });
    let solo = move || {
        let solos = page
            .try_get()
            .flatten()
            .and_then(|i| layout.pages.get(i))
            .map(page_solos)
            .unwrap_or_default();
        view! { <SoloClear bindings=solos /> }
    };
    // `.column-head` draws no box of its own (`display: contents`): it marks
    // the head for the Stream Deck page, whose capture listener lifts no
    // hold on a down there (a tab: outside its page before the column).
    view! {
        <div class="column-head">
            <PagesBar tabs=tabs selected=page />
            {pager_tabs}
            {views_bar}
            {solo}
        </div>
    }
}

/// The head's first keys, two by two (`behave::column::whole_rows`): the
/// mixer pages, ABLESET, DECK, MORE.
#[component]
fn PagesBar(tabs: Vec<PageEntry>, selected: Memo<Option<usize>>) -> impl IntoView {
    let nav = expect_context::<Nav>();
    let store = nav.store;
    let has_ableset = move || store.ableset.try_with(Option::is_some).unwrap_or(false);
    let has_deck = move || store.deck.try_with(Option::is_some).unwrap_or(false);
    let titles: Vec<bool> = tabs.iter().map(|(_, _, title)| is_wide(title)).collect();
    let whole = Memo::new(move |_| {
        let mut wide = titles.clone();
        wide.resize(
            titles.len() + usize::from(has_ableset()) + usize::from(has_deck()) + 1,
            false,
        );
        whole_rows(&wide)
    });
    let pages = tabs
        .into_iter()
        .enumerate()
        .map(|(at, entry)| {
            let whole = Signal::derive(move || {
                whole
                    .try_with(|whole| whole.get(at).copied())
                    .flatten()
                    .unwrap_or(false)
            });
            view! { <PageTab entry=entry level=0 selected=selected whole=whole /> }
        })
        .collect_view();
    let more_whole = move || whole.try_with(|whole| whole.last().copied()).flatten() == Some(true);
    let ableset_away = move || {
        let online = store
            .ableset
            .try_with(|a| a.as_ref().and_then(|a| a.online))
            .flatten();
        tab_dot(online, store.connected.try_get().unwrap_or(false))
    };
    let deck_away = move || {
        store
            .deck
            .try_with(|d| d.as_ref().is_some_and(|d| !d.online))
            .unwrap_or(false)
    };
    let ableset_title = move || {
        store
            .ableset
            .try_with(|a| a.as_ref().map(|a| a.title.clone()))
            .flatten()
    };
    let deck_title = move || {
        store
            .deck
            .try_with(|d| d.as_ref().map(|d| d.title.clone()))
            .flatten()
    };
    // A page chosen behind MORE lights it; its dot tells of Presenter away
    // and of iemmixer's frame going on out of sight.
    let behind = move || matches!(nav.shown_extra(), Extra::Iem | Extra::Presenter);
    let dot = move || {
        more_dot(
            presenter_away(store),
            iem_dot(nav.iem_alive(), nav.iem_shown()),
        )
    };
    view! {
        <div class="seg col-pages" data-testid="tabbar" data-level="0">
            {pages}
            <Show when=has_ableset>
                <ExtraTab
                    extra=Extra::AbleSet
                    name="ableset"
                    text=ABLESET
                    title=Signal::derive(ableset_title)
                    away=Signal::derive(ableset_away)
                />
            </Show>
            <Show when=has_deck>
                <ExtraTab
                    extra=Extra::Deck
                    name="deck"
                    text=DECK
                    title=Signal::derive(deck_title)
                    away=Signal::derive(deck_away)
                />
            </Show>
            <MoreKey
                behind=Signal::derive(behind)
                dot=Signal::derive(dot)
                whole=Signal::derive(more_whole)
            />
        </div>
    }
}

/// A page's tab in the head (`level` 0, the display face) or a pager's
/// sub-page's (1); the selected one is lit.
#[component]
fn PageTab(
    entry: PageEntry,
    level: usize,
    selected: Memo<Option<usize>>,
    /// It takes a row of the head.
    #[prop(optional, into)]
    whole: Signal<bool>,
) -> impl IntoView {
    let nav = expect_context::<Nav>();
    let (index, id, title) = entry;
    let page_tab = level == 0;
    let lit = move || {
        // A disposed selection (a layout change) lights nothing.
        selected.try_get().flatten() == Some(index)
            && !(page_tab && nav.shown_extra() != Extra::None)
    };
    // A mixer page's pick goes to the recorder (#212: the column's use
    // counted from the event log).
    let picked = StoredValue::new(id.clone());
    let on_down = move |_| {
        if page_tab {
            // Whether it changes anything (`page_pick_same`), read before
            // the select.
            let shown = selected.try_get_untracked().flatten();
            let same = page_pick_same(shown, nav.left_covered_now(), index);
            let _ = picked.try_with_value(|id| {
                diag::record(&trace::tab(dom::epoch_now(), TabStep::Page { id, same }));
            });
        }
        nav.select(level, index);
    };
    let room = line_room(&title);
    // A tab owns its touches (#43 PR G); it writes no key.
    let no_keys: Vec<String> = Vec::new();
    view! {
        <button
            type="button"
            class="tab"
            use:owns_touches=no_keys
            class:page-tab=page_tab
            class:whole=move || whole.try_get().unwrap_or(false)
            class:selected=lit
            style=room
            data-testid="tab"
            data-page=id
            data-selected=move || lit().to_string()
            on:pointerdown=on_down
        >
            {title}
        </button>
    }
}

/// The key of a page that opens over the left half: ABLESET (#90) or DECK,
/// the Stream Deck (#52). Its `title` is the hub's name of the page; a small
/// red dot, no words, while the page (or the hub) is `away`.
#[component]
fn ExtraTab(
    extra: Extra,
    /// `ableset` or `deck`: the start of its test ids.
    name: &'static str,
    text: &'static str,
    title: Signal<Option<String>>,
    away: Signal<bool>,
) -> impl IntoView {
    let nav = expect_context::<Nav>();
    let lit = move || nav.shown_extra() == extra;
    let away = move || away.try_get().unwrap_or(false);
    let dot = format!("{name}-dot");
    let dot = move || {
        let dot = dot.clone();
        away().then(|| view! { <i class="tab-dot" data-testid=dot></i> })
    };
    // A tab owns its touches (#43 PR G); it writes no key.
    let no_keys: Vec<String> = Vec::new();
    view! {
        <button
            type="button"
            class="tab"
            use:owns_touches=no_keys
            class:selected=lit
            title=move || title.try_get().flatten()
            data-testid=format!("{name}-tab")
            data-selected=move || lit().to_string()
            data-offline=move || away().to_string()
            on:pointerdown=move |_| nav.show_extra(extra)
        >
            {text}
            {dot}
        </button>
    }
}

/// SOLO ✕ (#21): shown while any solo of the page is on; a tap turns them
/// off (owning instance only, X4: each solo's own binding).
#[component]
fn SoloClear(bindings: Vec<Binding>) -> impl IntoView {
    let store = expect_context::<LiveStore>();
    let solos: Vec<(SubSpec, RwSignal<Slot>)> = bindings
        .iter()
        .filter_map(solo_sub)
        .map(|spec| {
            let slot = store.slot(&spec);
            (spec, slot)
        })
        .collect();
    let slots: Vec<RwSignal<Slot>> = solos.iter().map(|(_, s)| *s).collect();
    // The pill owns its touches (#43 PR G) and names the solos it clears.
    let touch_keys: Vec<String> = solos.iter().map(|(spec, _)| key_of(spec)).collect();
    let any = Memo::new(move |_| {
        let states: Vec<Option<bool>> = slots
            .iter()
            .map(|s| s.try_with(Slot::flag).flatten())
            .collect();
        !soloed(&states).is_empty()
    });
    let solos = StoredValue::new(solos);
    let failed = RwSignal::new(false);
    let on_down = move |ev: web_sys::PointerEvent| {
        ev.prevent_default();
        let _ = solos.try_with_value(|all| {
            let states: Vec<Option<bool>> = all
                .iter()
                .map(|(_, s)| s.try_with_untracked(Slot::flag).flatten())
                .collect();
            for i in soloed(&states) {
                let (spec, _) = &all[i];
                // A tap: a final `set` per solo (#43).
                store.set(
                    &spec.instance,
                    &spec.target,
                    &spec.prop,
                    json!(false),
                    true,
                    Some(fail_flash(failed)),
                );
            }
        });
    };
    view! {
        <button
            type="button"
            class="solo-clear"
            use:owns_touches=touch_keys
            class:on=move || any.try_get().unwrap_or(false)
            class:failed=move || failed.try_get().unwrap_or(false)
            data-testid="solo-clear"
            data-on=move || any.try_get().unwrap_or(false).to_string()
            on:pointerdown=on_down
        >
            "SOLO ✕"
        </button>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pool_only_page_is_neither_a_tab_nor_a_view() {
        // #184: a linked Live's tag group (the FOH hub's MBC faders) is in
        // ARRANGE's pool only.
        let layout: Layout = serde_json::from_value(json!({
            "schema": 2, "default_page": "foh",
            "pages": [
                {"id": "foh", "title": "FOH"},
                {"id": "view-TALKSHOW", "title": "TALKSHOW", "view": true},
                {"id": "view-MBC", "title": "MBC", "view": true, "pool_only": true},
                {"id": "cue", "title": "CUE"}
            ]
        }))
        .unwrap();
        let (tabs, views) = column_pages(&layout);
        assert_eq!(
            tabs,
            vec![
                (0, "foh".to_string(), "FOH".to_string()),
                (3, "cue".to_string(), "CUE".to_string())
            ]
        );
        assert_eq!(
            views,
            vec![(1, "view-TALKSHOW".to_string(), "TALKSHOW".to_string())]
        );
    }
}
