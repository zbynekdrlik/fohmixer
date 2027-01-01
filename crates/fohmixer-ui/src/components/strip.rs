//! A mixer strip (spec F2–F5, F8–F13; the redesign, #21; held in the hands,
//! #63; the owner's mockup v8, #151): at the top the name button, the mute,
//! as the strip's top edge (37 px, calm: the strip's colour, chosen in the
//! channel detail's COLOR since #164, only as a 3 px edge), the name first and one marks line under it, with the status
//! light and Live's dB readout on the line under it (a hand holding the
//! tablet covers the bottom of the screen, so nothing to read sits there);
//! then the fader zone: the info column (the LUFS slot, the group's name
//! on the first strip of its run, #127, and the strip's Live set, #211:
//! no instance pill), the fader with the stereo meter in its track,
//! the dB scale on its right, and SEL at the bottom left, whose hold opens
//! the channel detail, with the key of dfb's module above it on a microphone
//! that has one (#364), the ARM key above that on an armable track (#172) and
//! the Claps strip's TAP column there (#220).
//! The pan left the strip for the channel detail (#71,
//! D17: at the foot the iPad's home bar waits for a swipe, and pans are
//! rarely used), so the strip neither draws nor subscribes it
//! (`StripSubs::shown`).

use std::time::Duration;

use fohmixer_proto::layout::Strip;
use leptos::prelude::*;

use super::buttons::{Corner, MuteView, Partner, anchor_name};
use super::claps::ClapsColumn;
use super::detail::DetailStrip;
use super::detail_alarm::strip_alarm;
use super::detail_color::strip_colour;
use super::detail_guard::{strip_guard, strip_guard_mark};
use super::dfb::{DfbKey, Module};
use super::fader::{FaderView, Law, Target};
use super::fader_link::link_parts;
use super::meter::StatusView;
use super::rec::ArmKey;
use super::{Settings, key_of, owns_touches, trace_detail};
use crate::arrange::GroupLabel;
use crate::behave::db_text::db_text_at;
use crate::behave::fader::{VolumeLaw, home_volume};
use crate::behave::hold::{HINT_MS, HOLD_MS, Hold, Lift};
use crate::behave::label::{line_room, mark_look, set_text, shown_label};
use crate::behave::live_down::LiveWord;
use crate::behave::lufs::{
    COIL, LufsLook, SpringLook, glyphs, kind_name, look as lufs_look_of, point_key, spring,
};
use crate::behave::mute_alarm::strip_attr;
use crate::behave::reverb::held_low;
use crate::behave::scale::{is_home_tick, tick_label, tick_pos, ticks, unity_style};
use crate::behave::trim::advice;
use crate::binding::{detail_keys, strip_subs};
use crate::dom;
use crate::store::{LiveStore, Slot};

/// The dB scale beside a fader: the labels of the fader's volume law at the
/// fader positions of their levels. It takes no touch: the fader over the
/// scale gets it. A strip's sits right of its fader's track (#151,
/// `strip.css`), the detail's left of its meter.
#[component]
pub fn ScaleView(
    law: VolumeLaw,
    /// The strip's home level (#225): its label is the brighter one.
    #[prop(default = None)]
    home_db: Option<f64>,
) -> impl IntoView {
    let labels = ticks(law)
        .iter()
        .map(|db| {
            let top = format!("top:{:.3}%;", (1.0 - tick_pos(law, *db)) * 100.0);
            let unity = is_home_tick(*db, home_db);
            view! {
                <span class="tick" class:unity=unity data-db=db.to_string() style=top>
                    {tick_label(*db)}
                </span>
            }
        })
        .collect_view();
    view! { <div class="scale" data-testid="scale" aria-hidden="true">{labels}</div> }
}

/// An input point's spring (#151, mockup v13, the owner's sketch): small and
/// calm, left of the track on the meter's own scale: a thin line at the
/// target, a thin coil, a short line at the reading (`behave::lufs::spring`).
/// The fader paints over it; no touch.
#[component]
fn LufsSpring(look: Memo<Option<SpringLook>>) -> impl IntoView {
    let state = move || look.try_get().flatten().map_or("none", |l| l.state());
    let vars = move || {
        look.try_get()
            .flatten()
            .map(|l| l.vars())
            .unwrap_or_default()
    };
    view! {
        <div class="lufs-spring" data-testid="lufs-spring" data-l=state style=vars aria-hidden="true">
            <div class="goal" data-testid="spring-goal"></div>
            <svg class="coil" data-testid="spring-coil" viewBox="0 0 6 100" preserveAspectRatio="none">
                <polyline points=COIL></polyline>
            </svg>
            <div class="now" data-testid="spring-now"></div>
        </div>
    }
}

/// A strip's info column (#151, mockups v8 and v9): left of the cap's
/// widest reach, the zone's height: the LUFS caption (`LUFS` over `IN` or
/// `OUT`, two 8 px lines) and the reading (`behave::lufs::look`; the
/// owner's ruling of 29.10, mockup v10 A: bold, nearly white, the column's
/// width, one decimal, green only within an input point's ±1 LU band,
/// `−∞` in silence, one span per character so a narrow strip stacks them;
/// no reading, a problem or a strip without `+LUFS` show nothing, their
/// rows kept), and on the first
/// strip of a group's run `group_name`, the group's name read bottom to
/// top, in grey (#127; one colour per strip, its own), and the strip's own
/// Live set (#211, `behave::label::set_text`: none when the group's name
/// already says it), both in `.strip-side` (`group.css`: the set under the
/// group's name, yielding whole when the zone is short). Over ARM and SEL a
/// mic whose trim is off says by how much to turn it (#319, #378: `TRIM`
/// over `+3`, calm, `trim.css`). It takes no touch: the fader under it gets it.
#[component]
fn InfoColumn(
    group_name: Signal<Option<GroupLabel>>,
    #[prop(into)] lufs: Signal<LufsLook>,
    kind: Option<&'static str>,
    instance: String,
    trim: Memo<Option<String>>,
) -> impl IntoView {
    let trim_hint = move || {
        let hint = trim.try_get().flatten()?;
        Some(view! {
            <div class="trim-hint" data-testid="trim-hint">
                <span>"TRIM"</span>
                <b>{hint}</b>
            </div>
        })
    };
    let set_instance = instance.clone();
    let set = move || {
        let text = group_name
            .try_with(|g| set_text(&instance, g.as_ref().map(|l| l.text.as_str())))
            .flatten()?;
        let at = set_instance.clone();
        Some(view! {
            <span class="strip-set" data-testid="strip-set" data-instance=at>
                {text}
            </span>
        })
    };
    let side = move || {
        group_name
            .try_get()
            .flatten()
            .map(|GroupLabel { text, instance }| {
                let room = line_room(&text);
                view! {
                    <span
                        class="group-side"
                        data-testid="group-side"
                        data-instance=instance
                        style=room
                    >
                        {text}
                    </span>
                }
            })
    };
    let state = move || lufs.try_with(|l| l.state.as_str()).unwrap_or("none");
    // One span per character (`behave::lufs::glyphs`): a narrow strip
    // stacks them upright (the owner's ruling of 29.10, v10 A). The spans
    // are kept by their place and each reads its character and class from
    // one memo, so a new value rewrites them in place (#151 review: 5 to
    // 10 Hz on every `+LUFS` strip rebuilt every span, ui-rust.md "paint
    // little per frame").
    let shown = Memo::new(move |_| {
        lufs.try_with(|l| glyphs(l.text.as_deref()))
            .unwrap_or_default()
    });
    let places = move || 0..shown.try_with(Vec::len).unwrap_or(0);
    let glyph = move |place: usize| {
        let at = move || shown.try_with(|g| g.get(place).copied()).flatten();
        let class = move || at().map_or("g", |(_, class)| class);
        let ch = move || at().map(|(ch, _)| ch.to_string()).unwrap_or_default();
        view! { <span class=class>{ch}</span> }
    };
    let line = move |i: usize| {
        move || {
            lufs.try_with(|l| l.caption.map(|c| c[i]))
                .flatten()
                .unwrap_or_default()
        }
    };
    let captioned = move || {
        lufs.try_with(|l| l.caption.is_some())
            .unwrap_or(false)
            .to_string()
    };
    let cap_kind = kind;
    view! {
        <div class="strip-col" data-testid="strip-col" aria-hidden="true">
            <div class="lufs-cap" data-testid="lufs-cap" data-kind=cap_kind data-shown=captioned>
                <span>{line(0)}</span>
                <span>{line(1)}</span>
            </div>
            <div class="lufs" data-testid="lufs" data-kind=kind data-l=state>
                <For each=places key=|place| *place children=glyph />
            </div>
            <div class="strip-side" data-testid="strip-side">
                {side}
                {set}
            </div>
            {trim_hint}
        </div>
    }
}

/// Live's dB readout in TouchOSC's form (one decimal, no unit, white exactly
/// at 0 dB).
#[component]
pub fn DbView(
    state: RwSignal<Slot>,
    /// The strip's home level (#225): white exactly there, 0 dB without.
    #[prop(optional)]
    home_db: f64,
) -> impl IntoView {
    let text = Memo::new(move |_| {
        state
            .try_with(|s| s.display().and_then(|d| db_text_at(d, home_db)))
            .flatten()
    });
    let shown = move || text.try_get().flatten().map(|t| t.text).unwrap_or_default();
    let unity = move || text.try_get().flatten().is_some_and(|t| t.unity);
    view! {
        <span class="db" class:unity=unity data-testid="db">{shown}</span>
    }
}

/// SEL at a strip's bottom left (#151, mockup v8; ☰ on the readout line
/// before, #71, F27): a hold of `HOLD_MS` opens the strip's channel detail
/// (`behave::hold`; the key fills meanwhile, `data-holding`, a CSS
/// transition), a tap shows the hint for `HINT_MS` (`data-hint`: the
/// stylesheet's text above the key, no layout change), a finger that
/// slides further than `SLIDE_PX` ends the press with neither (a fader grab
/// that lands on SEL). It owns its touches and writes no key; each step
/// (press, slid, tap, open) goes to the flight recorder with the strip's
/// keys (`binding::detail_keys`); a conflicted strip's is inert like the
/// rest of it (`states.css`).
#[component]
fn DetailKey(strip: Strip, detail: DetailStrip) -> impl IntoView {
    let keys = StoredValue::new(detail_keys(&strip));
    let strip = StoredValue::new(strip);
    let hold = StoredValue::new(Hold::default());
    let check = StoredValue::new(None::<TimeoutHandle>);
    let hint_off = StoredValue::new(None::<TimeoutHandle>);
    let holding = RwSignal::new(false);
    let hint = RwSignal::new(false);
    // The timers go with the strip (the cleanup writes no signal of its own).
    on_cleanup(move || {
        for timer in [check, hint_off] {
            if let Some(Some(handle)) = timer.try_update_value(Option::take) {
                handle.clear();
            }
        }
    });
    // The fill shows the press (`Hold::holding`); a press over waits for no
    // check.
    let settle = move || {
        let pressing = hold.try_with_value(Hold::holding).unwrap_or(false);
        if !pressing && let Some(Some(handle)) = check.try_update_value(Option::take) {
            handle.clear();
        }
        let _ = holding.try_set(pressing);
    };
    // The flight recorder hears each step with the strip's keys.
    let step = move |what: &str, pointer: i32| {
        let _ = keys.try_with_value(|k| trace_detail(what, None, k, Some(pointer)));
    };
    // `why`: `check` (the hold's check) or `lift` (a lift after the hold).
    let open = move |why: &str, pointer: i32| {
        if let Some(held) = strip.try_get_value() {
            detail.open(held, why, pointer);
        }
    };
    let show_hint = move || {
        let _ = hint.try_set(true);
        if let Some(Some(handle)) = hint_off.try_update_value(Option::take) {
            handle.clear();
        }
        let timer = set_timeout_with_handle(
            move || {
                let _ = hint_off.try_set_value(None);
                let _ = hint.try_set(false);
            },
            Duration::from_millis(HINT_MS as u64),
        );
        let _ = hint_off.try_set_value(timer.ok());
    };
    let on_down = move |ev: web_sys::PointerEvent| {
        ev.prevent_default();
        let id = ev.pointer_id();
        let primary = ev.is_primary();
        let pressed = hold
            .try_update_value(|h| h.down(id, primary, dom::now()))
            .unwrap_or(false);
        if !pressed {
            return;
        }
        step("press", id);
        if let Some(el) = dom::current_element(&ev) {
            let _ = el.set_pointer_capture(id);
        }
        if let Some(Some(handle)) = check.try_update_value(Option::take) {
            handle.clear();
        }
        // One check a little after the hold (as a rail button's), so a
        // coarse clock never finds the press a hair short of it.
        let timer = set_timeout_with_handle(
            move || {
                let _ = check.try_set_value(None);
                let opens = hold
                    .try_update_value(|h| h.open(dom::now()))
                    .unwrap_or(false);
                settle();
                if opens {
                    open("check", id);
                }
            },
            Duration::from_millis(HOLD_MS as u64 + 20),
        );
        let _ = check.try_set_value(timer.ok());
        settle();
    };
    // A finger that slides off the press ends it (`Hold::moved`).
    let on_move = move |ev: web_sys::PointerEvent| {
        let id = ev.pointer_id();
        let (x, y) = (f64::from(ev.client_x()), f64::from(ev.client_y()));
        let ended = hold
            .try_update_value(|h| h.moved(id, x, y))
            .unwrap_or(false);
        if ended {
            step("slid", id);
            settle();
        }
    };
    let on_up = move |ev: web_sys::PointerEvent| {
        let id = ev.pointer_id();
        let lift = hold
            .try_update_value(|h| h.up(id, dom::now()))
            .unwrap_or(Lift::Nothing);
        settle();
        match lift {
            Lift::Open => open("lift", id),
            Lift::Tap => {
                step("tap", id);
                show_hint();
            }
            Lift::Nothing => {}
        }
    };
    // A cancelled pointer, or one whose capture was lost: no tap.
    let on_cancel = move |ev: web_sys::PointerEvent| {
        let id = ev.pointer_id();
        let _ = hold.try_update_value(|h| h.cancel(id));
        settle();
    };
    // It owns its touches (#43 PR G); it writes no key.
    let no_keys: Vec<String> = Vec::new();
    view! {
        <button
            type="button"
            class="strip-sel"
            use:owns_touches=no_keys
            data-testid="detail-key"
            aria-label="Channel detail (hold)"
            data-holding=move || holding.try_get().unwrap_or(false).to_string()
            data-hint=move || hint.try_get().unwrap_or(false).to_string()
            on:pointerdown=on_down
            on:pointermove=on_move
            on:pointerup=on_up
            on:pointercancel=on_cancel
            on:lostpointercapture=on_cancel
        >
            <span class="strip-sel-key" aria-hidden="true">
                <span class="strip-sel-word">"SEL"</span>
            </span>
        </button>
    }
}

/// One strip; `group_name` the group's name when the strip starts a run
/// (#127, `InfoColumn`). Its Live set is said in its info column (#211),
/// never by a pill in its head (the #63 instance tag is gone).
///
/// `read_only`: a recording's strip (#320), which nobody can touch: without
/// the keys at its foot, and without a level, which nobody recorded.
#[component]
pub fn StripView(
    strip: Strip,
    settings: Settings,
    #[prop(optional, into)] group_name: Signal<Option<GroupLabel>>,
    #[prop(optional)] read_only: bool,
    /// Live's volume the fader stood at in a recording: a line there (#344).
    #[prop(optional, into)]
    stood: Signal<Option<f64>>,
) -> impl IntoView {
    let store = expect_context::<LiveStore>();
    // The strip its SEL opens the detail of (#71, #151).
    let key_strip = strip.clone();
    // The ARM key above SEL (#172).
    let arm_strip = strip.clone();
    // The Claps strip's TAP column above SEL (#220).
    let claps_strip = strip.clone();
    let claps_attr = strip.claps.then_some("true");
    // dfb's module on a microphone (#364): its key above SEL.
    let module = (!read_only).then(|| Module::of(store, &strip)).flatten();
    let dfb_attr = module.map(|_| "true");
    let subs = strip_subs(&strip, settings.meter_source);
    // The fader link (#130, D18): a leader's partners and switch, a
    // partner's leaders, the corner's mark.
    let parts = link_parts(store, &strip, &subs, settings.law);
    let volume = subs.volume.as_ref().map(|s| store.slot(s));
    let mute = subs.mute.as_ref().map(|s| store.slot(s));
    // The strip's colour, chosen on the tablet (#164): its edge only.
    let color = Some(strip_colour(store, &strip));
    // The mute alarm's mark (#188): while the strip is marked and muted
    // `alarm.css` blinks its name button and frame red.
    let alarm = strip_alarm(store, &strip);
    let alarm_attr = move || strip_attr(alarm.try_get().unwrap_or(false));
    let meters: Vec<RwSignal<Slot>> = subs.meters.iter().map(|s| store.slot(s)).collect();
    // The status light: every value the strip shows; it never blinks with
    // them (#151).
    let all: Vec<RwSignal<Slot>> = [volume, mute]
        .into_iter()
        .flatten()
        .chain(meters.iter().copied().filter(|_| !read_only))
        .collect();
    let name = anchor_name(&strip.binding);
    let label = shown_label(strip.label.as_deref(), &name);
    let label_attr = label.clone();
    let instance = strip.binding.instance.clone();

    let link_on = parts.link_on;
    let flink = parts.flink;
    let link_partners = parts.partners;
    // A reverb strip (#130, D18): REVERB's marks on its fader, and its
    // readout in the rule's colour while the rule holds it low.
    let reverb = strip.reverb;
    // The strip's home (#225): its unity mark and its double tap's target.
    let home_db = strip.home_db;
    let home_level = home_volume(home_db);
    let volume_key = StoredValue::new(subs.volume.as_ref().map(key_of).unwrap_or_default());
    let low = move || {
        reverb
            && store
                .reverb
                .try_with(|r| volume_key.try_with_value(|k| held_low(r.shown(), k)))
                .flatten()
                .unwrap_or(false)
    };
    let readout_aut = move || if low() { "low" } else { "" };
    let fader = volume.zip(subs.volume.clone()).map(|(slot, spec)| {
        let targets = vec![Target {
            spec: Some(spec),
            slot,
            law: Law::Volume(settings.law),
        }];
        // The stereo pair in the fader's track (#151).
        let track_meters = meters.clone();
        view! {
            <FaderView
                targets=targets
                shaping={settings.shaping}
                partners=link_partners
                link_on=link_on
                reverb=reverb
                meters=track_meters
                home_level=home_level
            />
        }
    });
    // A marker problem (#68): a conflict disables the strip, any other
    // problem marks it; the word replaces Live's dB on the readout line.
    let look = mark_look(strip.mark);
    let mark = look.map(|(mark, _)| mark);
    // The linked mute (#127): each partner's mute, read and written with
    // the strip's own. The name button's marks line (#151) holds a
    // problem's `!`, the chain, the fader link's mark and `MUTED`; no RET.
    let partners: Vec<Partner> = subs
        .linked
        .iter()
        .map(|spec| Partner {
            spec: spec.clone(),
            slot: store.slot(spec),
        })
        .collect();
    let corner: Option<Corner> = Some(Corner {
        flag: mark == Some("problem"),
    });
    // The loudness reading (#151): the hub's point for this strip's track,
    // read only on a `+LUFS` strip; a problem is the marks line's `!`.
    let lufs_spec = strip.lufs;
    let lufs_kind = kind_name(lufs_spec);
    let lufs_key = StoredValue::new(point_key(&strip));
    let lufs_look = Memo::new(move |_| {
        let point = lufs_key
            .try_with_value(|key| {
                key.as_ref().and_then(|(instance, target)| {
                    store.lufs.try_with(|l| l.point(instance, target))
                })
            })
            .flatten()
            .unwrap_or_default();
        lufs_look_of(point.tenths, point.problem, lufs_spec)
    });
    let spring_law = settings.law;
    let spring_look = Memo::new(move |_| {
        let voice = lufs_key
            .try_with_value(|key| {
                key.as_ref().and_then(|(instance, target)| {
                    store.lufs.try_with(|l| l.point(instance, target).voice)
                })
            })
            .flatten()
            .flatten();
        spring(voice, lufs_spec, spring_law)
    });
    // The mic's trim (#319): by how much to turn it, while the last
    // services ask for a turn (#369: also when nobody sings today).
    let trim_hint = Memo::new(move |_| -> Option<String> {
        lufs_key
            .try_with_value(|key| {
                let (instance, target) = key.as_ref()?;
                store.trims.try_with(|trims| {
                    let item = trims.mic(instance, target)?;
                    store.trim_days.try_with(|days| advice(item, days))?
                })?
            })
            .flatten()
    });
    let trim_attr = move || trim_hint.try_get().flatten().map(|_| "true");
    let spring_view = lufs_spec
        .and_then(|s| s.target)
        .map(|_| view! { <LufsSpring look=spring_look /> });
    let lufs_flag =
        Signal::derive(move || lufs_look.try_with(|l| l.problem.is_some()).unwrap_or(false));
    let lufs_problem = move || lufs_look.try_with(|l| l.problem).flatten();
    // The mute's guard (#162): the layout's (`+MG`, the frame's list) or
    // the hub's mark set in the detail (#203). A change mounts the mute
    // again, so only a guarded mute holds the hold's listeners.
    let guard = strip_guard(&strip, strip_guard_mark(store, &strip));
    let mute_view = mute.zip(subs.mute.clone()).map(|(slot, spec)| {
        move || {
            let guarded = guard.try_get().unwrap_or(strip.mute_guard);
            let spec = spec.clone();
            let label = label.clone();
            let partners = partners.clone();
            untrack(move || {
                view! {
                    <MuteView
                        state=slot
                        spec=spec
                        guarded=guarded
                        label=label
                        color=color
                        partners=partners
                        corner=corner
                        flink=flink
                        lufs_flag=lufs_flag
                    />
                }
            })
        }
    });
    let home_at = strip.home_db.unwrap_or(0.0);
    let db = volume.map(|slot| view! { <DbView state=slot home_db=home_at /> });
    let mark_word = look.map(|(_, word)| {
        view! { <span class="strip-mark" data-testid="strip-mark">{word}</span> }
    });
    // A Live that is down (#178, mockup live-down-v2): the strip dimmed,
    // the word under its name in the marks line's place, `—` on the
    // readout, never red.
    let live_of = instance.clone();
    let down = Memo::new(move |_| {
        store
            .live
            .try_with(|all| all.get(&live_of).copied())
            .flatten()
            .filter(|w| *w != LiveWord::On)
    });
    let live_attr = move || down.try_get().flatten().map(LiveWord::name);
    let why = move || {
        down.try_get()
            .flatten()
            .and_then(LiveWord::strip_word)
            .map(|word| {
                view! { <span class="strip-why" data-testid="strip-why">{word}</span> }
            })
    };
    let hint_of = instance.clone();
    // The strip's Live set in its info column (#211).
    let set_of = instance.clone();
    let hint = move || {
        down.try_get()
            .flatten()
            .and_then(|word| {
                let view = store
                    .instances
                    .try_with(|all| all.get(&hint_of).cloned())
                    .flatten()
                    .unwrap_or_default();
                word.hint(&hint_of, &view).map(str::to_string)
            })
            .map(|text| {
                view! { <span class="strip-hint" data-testid="strip-hint">{text}</span> }
            })
    };
    let down_db = move || {
        down.try_get().flatten().map(|_| {
            view! { <span class="db-down" data-testid="strip-down-db">"—"</span> }
        })
    };
    let kind = format!("{:?}", strip.strip_kind).to_lowercase();
    // Each attribute its own copy (the macro may move a value into a child
    // before an attribute reads it).
    let strip_instance = instance;
    let wide = strip.wide;
    let law = settings.law;
    // The unity mark at the strip's home on the fader's law (#225; 0 dB
    // unless its Tuner carries `+HOME:<dB>`; `strip.css` `.fader::after`).
    let unity = unity_style(law, home_level);
    // Where no channel detail can open (#344: the review's page), no SEL.
    let detail = use_context::<DetailStrip>();
    let stood = move || {
        let volume = stood.try_get().flatten()?;
        let top = format!("top:{:.3}%", (1.0 - law.to_pos(volume)) * 100.0);
        Some(view! {
            <div class="strip-stood" aria-hidden="true">
                <i data-testid="stood" style=top></i>
            </div>
        })
    };
    let keys = (!read_only).then(|| {
        view! {
            {detail.map(|detail| view! { <DetailKey strip=key_strip detail=detail /> })}
            {module.map(|module| view! { <DfbKey module=module /> })}
            <ArmKey strip=arm_strip />
            <ClapsColumn strip=claps_strip />
        }
    });
    // The fader link's mark (#130): `link.css` gives a leader's cap line
    // the accent.
    let flink_attr = move || flink.try_get().unwrap_or_default().name();
    view! {
        <div
            class="strip"
            class:wide=wide
            data-testid="strip"
            data-track=name
            data-label=label_attr
            data-instance=strip_instance
            data-kind=kind
            data-mark=mark
            data-flink=flink_attr
            data-lufs=lufs_kind
            data-lufs-problem=lufs_problem
            data-live=live_attr
            data-mute-alarm=alarm_attr
            data-claps=claps_attr
            data-trim=trim_attr
            data-dfb=dfb_attr
        >
            <div class="strip-head">
                {mute_view}
                {why}
                <div class="strip-info">
                    <div class="strip-readout" data-testid="strip-readout" data-aut=readout_aut>
                        <StatusView slots=all />
                        {db}
                        {mark_word}
                        {down_db}
                    </div>
                </div>
            </div>
            <div class="strip-zone" style=unity>
                {hint}
                <InfoColumn
                    group_name=group_name
                    lufs=lufs_look
                    kind=lufs_kind
                    instance=set_of
                    trim=trim_hint
                />
                <ScaleView law=law home_db=home_db />
                {spring_view}
                {fader}
                {stood}
                {keys}
            </div>
        </div>
    }
}
