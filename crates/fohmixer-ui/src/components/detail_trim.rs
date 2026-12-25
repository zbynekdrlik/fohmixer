//! A mic's input trim in the channel detail (#319, the owner's approved
//! mockup `docs/mockups/trim-v1.html`): the verdict box over `INPUT`'s
//! graph and the `ALL MICS` tab. Every decision is `behave::trim`; this is
//! the glue: the hub's `trims` and the kept days into its functions, and
//! what they give onto the page. The change itself is
//! `components::trim_change`. `trim.css`.

use std::time::Duration;

use fohmixer_proto::trim::TrimItem;
use leptos::prelude::*;

use super::buttons::anchor_name;
use super::detail::DetailStrip;
use super::detail_color::strip_colour;
use super::detail_lufs::{DetailMiddle, offset_at, wall_ms};
use super::owns_touches;
use super::sheet::{DragList, LiftKey, after_lift};
use super::trim_change::TrimChangeSheet;
use crate::behave::colour::swatch_style;
use crate::behave::label::shown_label;
use crate::behave::lufs::point_key;
use crate::behave::lufs_history::{Tab, utc_day};
use crate::behave::trim::when::{Moment, next_chance};
use crate::behave::trim::{
    AllMics, DAYS_EVERY_MS, Fit, MicRow, all_mics, db_text, goal_number, goal_text, last_change,
    need_text, told_lines, verdict, writable,
};
use crate::binding::channels::{picked, strip_of_point};
use crate::store::LiveStore;

/// Reads the kept days now, at each change of a trim and once a minute while
/// the caller shows them; what it gives is its clock.
pub fn watch_days(store: LiveStore) -> RwSignal<i64> {
    let now = RwSignal::new(wall_ms());
    let changed = Memo::new(move |_| store.trims.try_with(|t| last_change(t.items())).flatten());
    // An outage forgets the trims (`None`): nobody is there to read from.
    Effect::new(move |before: Option<()>| {
        let turned = changed.try_get().flatten().is_some();
        if turned || before.is_none() {
            store.read_trim_days();
        }
    });
    let ticker = StoredValue::new(None::<IntervalHandle>);
    let tick = move || {
        let _ = now.try_set(wall_ms());
        store.read_trim_days();
    };
    if let Ok(handle) = set_interval_with_handle(tick, Duration::from_millis(DAYS_EVERY_MS)) {
        let _ = ticker.try_set_value(Some(handle));
    }
    on_cleanup(move || {
        if let Some(Some(handle)) = ticker.try_update_value(Option::take) {
            handle.clear();
        }
    });
    now
}

/// A mic as `INPUT` and the warning follow it.
#[derive(Clone, Copy)]
pub struct Mic {
    pub store: LiveStore,
    /// Its point: the Live set and the track's target.
    pub key: StoredValue<(String, String)>,
    /// Its name as the strip shows it.
    pub name: StoredValue<String>,
    /// What the hub last told of it.
    pub item: Memo<Option<TrimItem>>,
    /// The clock of the kept days' last read.
    pub now: RwSignal<i64>,
}

impl Mic {
    /// The mic of the point `key`, its strip named `name`.
    pub fn new(store: LiveStore, key: (String, String), name: String) -> Self {
        let key = StoredValue::new(key);
        let item = Memo::new(move |_| {
            key.try_with_value(|(instance, target)| {
                store.trims.try_with(|t| t.mic(instance, target).cloned())
            })
            .flatten()
            .flatten()
        });
        Self {
            store,
            key,
            name: StoredValue::new(name),
            item,
            now: watch_days(store),
        }
    }
}

/// The verdict box: the shown service's loudness against the target, in
/// words, the trims and the way to their change.
#[component]
pub fn VerdictBox(mic: Mic, day: Memo<Option<i64>>, goal: i8) -> impl IntoView {
    let today = move || utc_day(mic.now.try_get().unwrap_or(0));
    let said = Memo::new(move |_| {
        let day = day.try_get().flatten();
        mic.item
            .try_with(|item| {
                mic.store
                    .trim_days
                    .try_with(|days| verdict(item.as_ref(), days, day, today()))
            })
            .flatten()
            .unwrap_or_else(|| verdict(None, &Default::default(), None, 0))
    });
    let fit = move || said.try_with(|v| v.fit.map(Fit::name)).flatten();
    let when = move || said.try_with(|v| v.when.clone());
    let number = move || said.try_with(|v| v.number());
    let say = move || said.try_with(|v| v.say.clone());
    let note = move || said.try_with(|v| v.note.clone());
    let trims = Memo::new(move |_| {
        mic.item
            .try_with(|i| i.as_ref().map(|i| i.trims.clone()))
            .flatten()
            .unwrap_or_default()
    });
    let trim_views = move || {
        trims
            .try_get()
            .unwrap_or_default()
            .into_iter()
            .map(|t| {
                let device = t.name.clone();
                view! {
                    <div class="v-num" data-testid="trim-now" data-device=device>
                        <small>{t.name}</small>
                        <b>{db_text(t.tenths)}</b>
                    </div>
                }
            })
            .collect_view()
    };
    let told = move || {
        trims
            .try_with(|t| told_lines(t, today()))
            .unwrap_or_default()
            .into_iter()
            .map(|line| view! { <div class="v-told" data-testid="trim-told">{line}</div> })
            .collect_view()
    };
    let fixed = Memo::new(move |_| !trims.try_with(|t| writable(t)).unwrap_or(false));
    let open = RwSignal::new(false);
    let no_keys: Vec<String> = Vec::new();
    let on_change = move |ev: web_sys::PointerEvent| {
        ev.prevent_default();
        let _ = open.try_set(true);
    };
    let sheet = move || {
        open.try_get()
            .unwrap_or(false)
            .then(|| view! { <TrimChangeSheet mic=mic open=open /> })
    };
    view! {
        <div class="verdict" data-testid="trim-verdict" data-fit=fit>
            <div class="v-num">
                <small data-testid="trim-when">{when}</small>
                <b data-testid="trim-level">{number}</b>
            </div>
            <div class="v-num dim">
                <small>"TARGET"</small>
                <b data-testid="trim-goal">{goal_number(goal)}</b>
            </div>
            <div class="v-say">
                <b data-testid="trim-say">{say}</b>
                <small data-testid="trim-note">{note}</small>
            </div>
            <div class="v-trim">
                {trim_views}
                <button
                    type="button"
                    class="v-btn"
                    data-testid="trim-change"
                    hidden=move || fixed.try_get().unwrap_or(true)
                    use:owns_touches=no_keys
                    on:pointerdown=on_change
                >
                    "CHANGE TRIM…"
                </button>
            </div>
            {told}
        </div>
        {sheet}
    }
}

/// `ALL MICS`: every input point's last services, its trim and the
/// suggested one; a tap on a mic opens its `INPUT`.
#[component]
pub fn AllMicsTable() -> impl IntoView {
    let store = expect_context::<LiveStore>();
    let now = watch_days(store);
    let table = Memo::new(move |_| {
        let today = utc_day(now.try_get().unwrap_or(0));
        store
            .trims
            .try_with(|t| {
                store
                    .trim_days
                    .try_with(|days| all_mics(t.items(), days, today))
            })
            .flatten()
            .unwrap_or_default()
    });
    let goal = move || store.trims.try_with(|t| goal_text(t.items()));
    let day_names = Memo::new(move |_| table.try_with(|t| t.days.clone()).unwrap_or_default());
    let days = move || {
        day_names
            .try_get()
            .unwrap_or_default()
            .into_iter()
            .map(|day| view! { <th data-testid="am-day">{day}</th> })
            .collect_view()
    };
    let rows = move || table.try_with(|t| t.rows.clone()).unwrap_or_default();
    let chance = move || {
        let t = now.try_get().unwrap_or(0);
        next_chance(Moment::at(t, offset_at(t)))
    };
    let need = move || table.try_with(|t: &AllMics| need_text(t));
    view! {
        <div class="am" data-testid="all-mics">
            <div class="am-head">
                <b>"INPUT LEVEL AFTER THE TRIM"</b>
                <span data-testid="am-goal">{goal}</span>
            </div>
            <DragList class="am-list" testid="am-list">
                <table>
                    <thead>
                        <tr>
                            <th></th>
                            {days}
                            <th>"TRIM NOW"</th>
                            <th>"SUGGESTED"</th>
                        </tr>
                    </thead>
                    <tbody>
                        <For each=rows key=MicRow::clone children=|row| view! { <MicLineRow row=row /> } />
                    </tbody>
                </table>
            </DragList>
            <div class="am-foot">
                <b data-testid="am-chance">{chance}</b>
                <span data-testid="am-need">{need}</span>
            </div>
        </div>
    }
}

/// One mic of the table, its strip's colour before its name; its tap (at
/// its lift, so a finger can scroll the list) opens the strip on `INPUT`.
#[component]
fn MicLineRow(row: MicRow) -> impl IntoView {
    let store = expect_context::<LiveStore>();
    let detail = use_context::<DetailStrip>();
    let middle = use_context::<DetailMiddle>().unwrap_or_default();
    let strip = store
        .layout
        .try_with_untracked(|l| strip_of_point(l.as_ref()?, &row.instance, &row.target))
        .flatten();
    let name = strip.as_ref().map_or_else(
        || row.label.clone(),
        |s| shown_label(s.label.as_deref(), &anchor_name(&s.binding)),
    );
    let colour = strip.as_ref().map(|s| strip_colour(store, s));
    let bar = move || swatch_style(colour.and_then(|c| c.try_get().flatten()));
    let strip = StoredValue::new(strip);
    let key = LiftKey::default();
    let on_up = move |ev: web_sys::PointerEvent| {
        if !key.up(&ev) {
            return;
        }
        let pointer = ev.pointer_id();
        after_lift(move || {
            let (Some(detail), Some(strip)) = (detail, strip.try_get_value().flatten()) else {
                return;
            };
            let _ = middle.tab.try_set(Tab::Lufs);
            let shown = detail
                .strip
                .try_with_untracked(|s| s.as_ref().and_then(point_key))
                .flatten();
            if shown != point_key(&strip) {
                detail.pick(picked(&strip), pointer);
            }
        });
    };
    let cells = row
        .cells
        .into_iter()
        .map(|(text, off)| {
            view! { <td data-testid="am-service" data-off=off.to_string()>{text}</td> }
        })
        .collect_view();
    let told = row
        .told
        .map(|text| view! { <small data-testid="am-told">{text}</small> });
    let no_keys: Vec<String> = Vec::new();
    view! {
        <tr
            data-testid="am-row"
            data-label=row.label
            data-turn=row.turn.to_string()
            use:owns_touches=no_keys
            on:pointerdown=move |ev| key.down(&ev)
            on:pointermove=move |ev| key.moved(&ev)
            on:pointerup=on_up
            on:pointercancel=move |ev| key.cancel(&ev)
            on:lostpointercapture=move |ev| key.cancel(&ev)
        >
            <th scope="row">
                <i style=bar></i>
                <span>{name}{told}</span>
            </th>
            {cells}
            <td class="am-trim" data-testid="am-trim">{row.trim}</td>
            <td class="am-to" data-testid="am-to">{row.suggested}</td>
        </tr>
    }
}
