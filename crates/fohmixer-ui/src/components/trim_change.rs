//! The warning a trim is changed through (#319, the owner's ruling of
//! 2026-12-25 and his approved mockup `docs/mockups/trim-v1.html`): now and
//! new, the suggestion, what changes behind the trim, the day against the
//! change, `LEAVE IT AS IT IS` and a 2 s hold that writes while the finger
//! holds. A tap beside it leaves too. What it opens on, says and writes is
//! `behave::trim`; this is the glue. `trim.css`.

use fohmixer_proto::trim::{TrimDevice, text};
use leptos::prelude::*;

use super::detail_lufs::offset_at;
use super::detail_trim::Mic;
use super::hold_key::{Flash, HoldKey};
use super::owns_touches;
use super::sheet::close_later;
use crate::behave::trim::when::{Moment, wrong_time};
use crate::behave::trim::{
    CHANGE_HOLD_MS, Suggested, db_text, effects, failed_text, key_text, opens_on, stepped,
    suggested, suggestion_for, way_back, words, writes,
};

/// A line of the warning, its strong words drawn so.
fn strong_words(line: &str) -> Vec<AnyView> {
    words(line)
        .into_iter()
        .map(|(strong, text)| match strong {
            true => view! { <b>{text}</b> }.into_any(),
            false => text.into_any(),
        })
        .collect()
}

/// The warning over the whole detail while `open`.
#[component]
pub fn TrimChangeSheet(mic: Mic, open: RwSignal<bool>) -> impl IntoView {
    let trims = Memo::new(move |_| {
        mic.item
            .try_with(|i| i.as_ref().map(|i| i.trims.clone()))
            .flatten()
            .unwrap_or_default()
    });
    let hint = Memo::new(move |_| -> Option<Suggested> {
        mic.item
            .try_with(|i| {
                mic.store
                    .trim_days
                    .try_with(|days| suggested(i.as_ref()?, days))
            })
            .flatten()
            .flatten()
    });
    let opening = move |at: usize| {
        let hint = hint.try_get_untracked().flatten();
        trims
            .try_with_untracked(|t| opens_on(t, at, hint))
            .flatten()
    };
    // The mic's last trim, as the suggestion is made for it.
    let last = trims
        .try_with_untracked(Vec::len)
        .unwrap_or(0)
        .saturating_sub(1);
    let at = RwSignal::new(last);
    let new = RwSignal::new(opening(last));
    let trim = Memo::new(move |_| -> Option<TrimDevice> {
        let at = at.try_get()?;
        trims.try_with(|t| t.get(at).cloned()).flatten()
    });
    let now = Memo::new(move |_| trim.try_get().flatten().and_then(|t| t.tenths));
    let leave = move |ev: web_sys::PointerEvent| {
        ev.prevent_default();
        let _ = open.try_set(false);
    };
    let step = move |up: bool| {
        move |ev: web_sys::PointerEvent| {
            ev.prevent_default();
            let _ = new.try_update(|n| *n = n.map(|n| stepped(n, up)));
        }
    };
    let several = Memo::new(move |_| {
        let names = |t: &Vec<TrimDevice>| t.iter().map(|t| t.name.clone()).collect::<Vec<_>>();
        trims
            .try_with(names)
            .filter(|n| n.len() > 1)
            .unwrap_or_default()
    });
    let devices = move || {
        let keys = several
            .try_get()
            .unwrap_or_default()
            .into_iter()
            .enumerate();
        keys.map(|(i, name)| {
            let no_keys: Vec<String> = Vec::new();
            let on = move || (at.try_get() == Some(i)).to_string();
            let pick = move |ev: web_sys::PointerEvent| {
                ev.prevent_default();
                let _ = at.try_set(i);
                let _ = new.try_set(opening(i));
            };
            view! {
                <button
                    type="button"
                    class="tw-device"
                    data-testid="tw-device"
                    aria-pressed=on
                    use:owns_touches=no_keys
                    on:pointerdown=pick
                >
                    {name}
                </button>
            }
        })
        .collect_view()
    };
    let back = Memo::new(move |_| {
        let device = trim.try_get().flatten()?.name;
        let new = new.try_get().flatten();
        mic.item
            .try_with(|i| {
                mic.store
                    .trim_days
                    .try_with(|days| way_back(&days.changes, i.as_ref()?, &device, new))
            })
            .flatten()
            .flatten()
    });
    let back_key = move || {
        let old = back.try_get().flatten()?;
        let no_keys: Vec<String> = Vec::new();
        let on_down = move |ev: web_sys::PointerEvent| {
            ev.prevent_default();
            let _ = new.try_set(Some(old));
        };
        Some(view! {
            <button
                type="button"
                class="tw-device"
                data-testid="tw-back"
                use:owns_touches=no_keys
                on:pointerdown=on_down
            >
                {format!("BACK TO {}", text(old))}
            </button>
        })
    };
    let suggestion = Memo::new(move |_| {
        let (at, hint) = (at.try_get()?, hint.try_get().flatten());
        trims.try_with(|t| suggestion_for(t, at, hint))
    });
    let suggested_value = move || suggestion.try_get().flatten().map(|(value, _)| value);
    let suggested_from = move || suggestion.try_get().flatten().map(|(_, from)| from);
    let changes = move || {
        let delta = now.try_get().flatten().zip(new.try_get().flatten());
        effects(delta.map_or(0, |(now, new)| new - now))
            .into_iter()
            .map(|line| view! { <li data-testid="tw-effect">{strong_words(&line)}</li> })
            .collect_view()
    };
    let when = move || {
        let t = mic.now.try_get().unwrap_or(0);
        wrong_time(Moment::at(t, offset_at(t))).map(|day| {
            view! {
                <p class="tw-when" data-testid="tw-when">
                    <b>{day}</b>
                    " Change trims on "
                    <b>"Thursday before the rehearsal at 17:00"</b>
                    ", so there is time to tune the songs."
                </p>
            }
        })
    };
    let shades: [Vec<String>; 4] = Default::default();
    let [shade_keys, minus_keys, plus_keys, leave_keys] = shades;
    view! {
        <div class="sheet" data-testid="trim-sheet">
            <div
                class="sheet-shade"
                use:owns_touches=shade_keys
                data-testid="trim-shade"
                on:pointerdown=leave
            ></div>
            <div class="tw" role="dialog" aria-label="Change the trim">
                <h2>"CHANGE THE TRIM OF " {mic.name.try_get_value()}</h2>
                <div class="tw-devices" hidden=move || several.try_with(Vec::is_empty).unwrap_or(true)>
                    {devices}
                </div>
                <div class="tw-row">
                    <div class="tw-num">
                        <small>"NOW"</small>
                        <b data-testid="tw-now">{move || db_text(now.try_get().flatten())}</b>
                    </div>
                    <span class="tw-arrow" aria-hidden="true">"→"</span>
                    <div class="tw-num new">
                        <small>"NEW"</small>
                        <b data-testid="tw-new">{move || db_text(new.try_get().flatten())}</b>
                    </div>
                    <div class="tw-steps">
                        <button
                            type="button"
                            data-testid="tw-minus"
                            aria-label="1 dB less"
                            use:owns_touches=minus_keys
                            on:pointerdown=step(false)
                        >
                            "−"
                        </button>
                        <button
                            type="button"
                            data-testid="tw-plus"
                            aria-label="1 dB more"
                            use:owns_touches=plus_keys
                            on:pointerdown=step(true)
                        >
                            "+"
                        </button>
                        {back_key}
                    </div>
                    <div class="tw-num tw-hint">
                        <small>"SUGGESTED"</small>
                        <b data-testid="tw-suggested">{suggested_value}</b>
                        <small data-testid="tw-source">{suggested_from}</small>
                    </div>
                </div>
                <div class="tw-warn">
                    <h3>"⚠ THIS CHANGES EVERYTHING BEHIND THE TRIM"</h3>
                    <ul>{changes}</ul>
                </div>
                {when}
                <TrimWrite mic=mic trim=trim new=new open=open>
                    <button
                        type="button"
                        class="tw-key tw-leave"
                        data-testid="tw-leave"
                        use:owns_touches=leave_keys
                        on:pointerdown=leave
                    >
                        "LEAVE IT AS IT IS"
                    </button>
                </TrimWrite>
            </div>
        </div>
    }
}

/// The warning's foot: `LEAVE` (its child) and the hold that writes. One
/// write at a time; the hub's yes closes the warning (a task later, the
/// finger may still be down), its refusal stays to be read. It writes only
/// the value that still shows: another finger can have turned it, or picked
/// another trim, during the hold.
#[component]
fn TrimWrite(
    mic: Mic,
    trim: Memo<Option<TrimDevice>>,
    new: RwSignal<Option<i16>>,
    open: RwSignal<bool>,
    children: Children,
) -> impl IntoView {
    let sent = RwSignal::new(false);
    let failed = RwSignal::new(None::<String>);
    let wanted = move || {
        let ready = mic.store.connected.try_get()? && !sent.try_get()?;
        let (trim, new) = trim.try_get().flatten().zip(new.try_get().flatten())?;
        let tenths = writes(&trim, new).filter(|_| ready)?;
        Some((trim.name, tenths))
    };
    let act = move |(device, tenths): (String, i16), flash: Flash| {
        let Some(key) = mic.key.try_get_value() else {
            return;
        };
        if wanted().as_ref() != Some(&(device.clone(), tenths)) {
            let why = "it was turned during the hold".to_string();
            let _ = failed.try_set(Some(why.clone()));
            flash(why);
            return;
        }
        let _ = sent.try_set(true);
        let _ = failed.try_set(None);
        let done = move |got: Result<_, String>| {
            let _ = sent.try_set(false);
            match got {
                Ok(_) => close_later(open),
                Err(why) => {
                    let _ = failed.try_set(Some(why.clone()));
                    flash(why);
                }
            }
        };
        mic.store.set_trim(key, device, tenths, Box::new(done));
    };
    let words = move || {
        trim.try_get()
            .flatten()
            .zip(new.try_get().flatten())
            .map_or("", |(trim, new)| key_text(&trim, new))
    };
    let state = move || {
        if sent.try_get().unwrap_or(false) {
            "sent"
        } else {
            "off"
        }
    };
    let why = move || {
        let why = failed_text(&failed.try_get().flatten()?);
        Some(view! { <p class="tw-failed" data-testid="tw-failed">{why}</p> })
    };
    let recorded = mic
        .key
        .try_with_value(|(instance, target)| vec![format!("{instance}|{target}|trim")])
        .unwrap_or_default();
    view! {
        {why}
        <div class="tw-keys">
            {children()}
            <HoldKey
                keys=recorded
                wanted=wanted
                already=|_| false
                can=Signal::derive(move || wanted().is_some())
                act=act
                button="trim"
                class="tw-key tw-hold"
                testid="tw-hold"
                label="Hold two seconds to change the trim"
                state=Signal::derive(state)
                hold_ms=CHANGE_HOLD_MS
            >
                <span>{words}</span>
            </HoldKey>
        </div>
    }
}
