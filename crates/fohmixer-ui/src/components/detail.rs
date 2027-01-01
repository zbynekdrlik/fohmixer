//! The channel detail (spec F27, D17; #71 PR D; the approved mockup
//! `docs/mockups/channel-detail-v2.html`): a hold on a strip's SEL opens that
//! channel over the whole screen, focused work on it alone. A bar (back to
//! the mix, the name chip in the strip's colour (#164), its group and
//! instance),
//! then on the left (the left thumb) the mute, Live's dB and a tall fader
//! with its scale and meter, on the right (the right thumb) the pan with
//! Live's display string and CENTER; in the middle the channel's Pro-Q 4
//! instances (#71 PR E, `components/eq.rs`) and, on a `+LUFS` strip, its
//! LUFS history under a tab of its own (#219, `components/detail_lufs.rs`). Its parts are the strip's components, its
//! subscriptions `binding::detail_subs` (the surface's wanted set has them
//! through `binding::wanted_subs`), its look `detail.css`.

use std::time::Duration;

use fohmixer_proto::colors::ColorKey;
use fohmixer_proto::layout::{Strip, StripKind};
use leptos::prelude::*;
use serde_json::json;

use super::buttons::{Corner, MuteView, Partner, anchor_name};
use super::channel_select::ChannelSelect;
use super::detail_alarm::{DetailMuteAlarm, strip_alarm};
use super::detail_color::{DetailColor, strip_colour};
use super::detail_dfb::DetailDfb;
use super::detail_guard::{DetailMuteGuard, strip_guard, strip_guard_mark};
use super::detail_layouts::DetailLayouts;
use super::detail_lufs::DetailMiddleBox;
use super::detail_scenes::DetailScenes;
use super::dfb::Module;
use super::eq::EqCards;
use super::fader::{FaderView, Law, Target};
use super::fader_link::{FaderFollowView, FaderLinkView, link_parts};
use super::listen::ListenKey;
use super::meter::{MeterView, StatusView};
use super::pan::PanView;
use super::strip::{DbView, ScaleView};
use super::{
    Settings, fail_flash, key_of, owns_touches, readiness, readiness_now, trace_detail, trace_touch,
};
use crate::behave::colour::colour_style;
use crate::behave::fader::home_volume;
use crate::behave::hold::guard_left;
use crate::behave::label::shown_label;
use crate::behave::pan::has_none;
use crate::behave::reverb::held_low;
use crate::behave::scale::unity_style;
use crate::binding::channels::Picked;
use crate::binding::{CLOSE_EXIT, SubSpec, detail_keys, detail_subs};
use crate::dom;
use crate::store::{LiveStore, Readiness, Slot};

/// The channel detail's strip, as held (`Nav.detail` on the surface), and
/// when a hold opened it: a context, so a hold on a strip's SEL opens it, its
/// exit and a new layout close it. Each open and close goes to the flight
/// recorder with the strip's keys.
#[derive(Clone, Copy)]
pub struct DetailStrip {
    /// The strip as held.
    pub strip: RwSignal<Option<Strip>>,
    /// When a hold opened it (the page clock, `dom::now`): the opening
    /// guard counts from it (`behave::hold::guard_left`).
    pub opened_at: StoredValue<f64>,
}

impl DetailStrip {
    /// A hold opened `strip`'s detail (`why`: `check`, the hold's check;
    /// `lift`, a lift after the hold) by pointer `pointer`.
    pub fn open(self, strip: Strip, why: &str, pointer: i32) {
        trace_detail("open", Some(why), &detail_keys(&strip), Some(pointer));
        let _ = self.opened_at.try_set_value(dom::now());
        let _ = self.strip.try_set(Some(strip));
    }

    /// The channel selector opened another fader of the pool (#205, the
    /// tested `binding::channels::picked`; #148's ◀ ▶ before it), by
    /// pointer `pointer`: recorded as an open with its `why` and keys. The
    /// opening guard is not started again (it is for a second tap at SEL's
    /// spot).
    pub fn pick(self, picked: Picked, pointer: i32) {
        trace_detail("open", Some(picked.why), &picked.keys, Some(pointer));
        let _ = self.strip.try_set(Some(picked.strip));
    }

    /// The detail closes (`why`: `exit`, `layout`, `conflict`; `pointer`
    /// the exit's finger).
    pub fn close(self, why: &str, pointer: Option<i32>) {
        let keys = self
            .strip
            .try_with_untracked(|held| held.as_ref().map(detail_keys))
            .flatten()
            .unwrap_or_default();
        trace_detail("close", Some(why), &keys, pointer);
        let _ = self.strip.try_set(None);
    }
}

/// The bar's line beside the name chip: the group's title and the Live
/// instance (a return's with "ret").
pub fn bar_text(title: Option<&str>, instance: &str, ret: bool) -> String {
    let instance = if ret {
        format!("{instance} · ret")
    } else {
        instance.to_string()
    };
    match title {
        Some(title) => format!("{title} · {instance}"),
        None => instance,
    }
}

/// CENTER (F11, #71): a tap writes the pan's centre, panning 0.0, as a final
/// `set` (#43); it owns its touches with the pan's key, and waits for Live's
/// value like the pan (I8). The pan's dot shows the write's state.
#[component]
fn CentreView(state: RwSignal<Slot>, spec: SubSpec) -> impl IntoView {
    let store = expect_context::<LiveStore>();
    let slot = state;
    let keys = vec![key_of(&spec)];
    let touch_keys = keys.clone();
    let keys = StoredValue::new(keys);
    let spec = StoredValue::new(spec);
    let failed = RwSignal::new(false);
    let on_down = move |ev: web_sys::PointerEvent| {
        if readiness_now(&[slot]) != Readiness::Ready {
            return;
        }
        ev.prevent_default();
        let _ = keys.try_with_value(|k| trace_touch("tap", k, ev.pointer_id()));
        let _ = spec.try_with_value(|s| {
            store.set(
                &s.instance,
                &s.target,
                &s.prop,
                json!(0.0),
                true,
                Some(fail_flash(failed)),
            )
        });
    };
    let state = Memo::new(move |_| readiness(&[slot]));
    let binding = move || state.try_get().map_or("waiting", |s| s.name());
    let disabled = move || state.try_get().map_or("true", |s| s.disabled());
    view! {
        <button
            type="button"
            class="detail-centre"
            use:owns_touches=touch_keys
            class:failed=move || failed.try_get().unwrap_or(false)
            data-testid="detail-centre"
            data-binding=binding
            aria-disabled=disabled
            on:pointerdown=on_down
        >
            "CENTER"
        </button>
    }
}

/// One channel over the whole screen; `group` is its group's title
/// (`binding::group_title`).
#[component]
pub fn DetailView(strip: Strip, group: Option<String>) -> impl IntoView {
    let store = expect_context::<LiveStore>();
    let settings = expect_context::<Settings>();
    let shown = use_context::<DetailStrip>();
    let subs = detail_subs(&strip, settings.meter_source);
    // The fader link (#130, D18): the detail's fader moves a leader's
    // partners as the strip's does; its right box ends with the switch or
    // the note.
    let parts = link_parts(store, &strip, &subs, settings.law);
    let volume = subs.volume.as_ref().map(|s| store.slot(s));
    let pan = subs.pan.as_ref().map(|s| store.slot(s));
    let mute = subs.mute.as_ref().map(|s| store.slot(s));
    // The strip's colour chosen on the tablet (#164): the chip and COLOR.
    let color = strip_colour(store, &strip);
    let colour_strip = strip.clone();
    // The mute alarm's mark (#188): MUTE ALARM's switch.
    let alarm = strip_alarm(store, &strip);
    let alarm_strip = strip.clone();
    // The mute's guard (#162, #203): the layout's or the hub's mark; MUTE
    // GUARD's switch shows the mark.
    let guard_mark = strip_guard_mark(store, &strip);
    let mute_guard = strip_guard(&strip, guard_mark);
    let guard_strip = strip.clone();
    let meters: Vec<RwSignal<Slot>> = subs.meters.iter().map(|s| store.slot(s)).collect();
    // The status light: every value the detail shows (the pan too); it
    // never blinks with them (#151).
    let all: Vec<RwSignal<Slot>> = [volume, pan, mute]
        .into_iter()
        .flatten()
        .chain(meters.iter().copied())
        .collect();
    let name = anchor_name(&strip.binding);
    let label = shown_label(strip.label.as_deref(), &name);
    let label_attr = label.clone();
    let cards_label = label.clone();
    let cards_strip = strip.clone();
    // The middle box's tabs (#219): EQ, and LUFS on a +LUFS strip.
    let middle_strip = strip.clone();
    // The fader sectors (#148): LAYOUTS (#208) and the bar's channel
    // selector (#205).
    let layouts_strip = strip.clone();
    // dfb's module on a microphone (#364).
    let module = Module::of(store, &strip);
    let select_strip = strip.clone();
    // Listen (#210): the 🎧 key beside the chip.
    let listen_strip = strip.clone();
    let chip_label = label.clone();
    // The scene rules (#207): SCENES after LAYOUTS.
    let scenes_strip = strip.clone();
    let instance = strip.binding.instance.clone();
    let ret = strip.strip_kind == StripKind::Return;
    let sub = bar_text(group.as_deref(), &instance, ret);
    let kind = format!("{:?}", strip.strip_kind).to_lowercase();
    let law = settings.law;

    // Right after a hold opens it, its parts take no touch for what is left
    // of OPEN_GUARD_MS (`data-guard`, `detail.css`; `guard_left`: a new
    // layout's remount guards no more): a second tap at SEL's spot would land
    // on the detail's left box (its fader). The detail itself still takes them, so nothing passes
    // through to the strips below. The timer goes with the detail.
    let opened_at = shown
        .and_then(|d| d.opened_at.try_get_value())
        .unwrap_or(f64::NEG_INFINITY);
    let left = guard_left(opened_at, dom::now());
    let guard = RwSignal::new(left > 0.0);
    let guard_off = StoredValue::new(None::<TimeoutHandle>);
    if left > 0.0 {
        let timer = set_timeout_with_handle(
            move || {
                let _ = guard_off.try_set_value(None);
                let _ = guard.try_set(false);
            },
            Duration::from_millis(left.ceil() as u64),
        );
        let _ = guard_off.try_set_value(timer.ok());
    }
    on_cleanup(move || {
        if let Some(Some(handle)) = guard_off.try_update_value(Option::take) {
            handle.clear();
        }
    });
    // Back to the mix: the detail closes (its exit owns its touches and
    // writes no key; the close goes to the flight recorder).
    let close = move |ev: web_sys::PointerEvent| {
        ev.prevent_default();
        if let Some(detail) = shown {
            detail.close(CLOSE_EXIT, Some(ev.pointer_id()));
        }
    };
    // Its two labels: a phone upright shows the short one (`detail.css`).
    let exit_keys: Vec<String> = Vec::new();
    // The name chip in the strip's colour (#164), as the strip's edge.
    let chip = move || colour_style(color.try_get().flatten());
    // The mute with the strip's guard, its look the detail's (dark while
    // the channel sounds, red while muted: `detail.css`).
    let mute_label = "MUTE".to_string();
    let no_colour: Option<Signal<Option<ColorKey>>> = None;
    // A linked mute (#127) writes its partners here too, its chain on the
    // button (no marks line: that is the strip's).
    let no_corner: Option<Corner> = None;
    let partners: Vec<Partner> = subs
        .linked
        .iter()
        .map(|spec| Partner {
            spec: spec.clone(),
            slot: store.slot(spec),
        })
        .collect();
    // A change of the guard mounts the mute again (only a guarded mute
    // holds the hold's listeners).
    let layout_guard = strip.mute_guard;
    let mute_view = mute.zip(subs.mute.clone()).map(|(slot, spec)| {
        move || {
            let guarded = mute_guard.try_get().unwrap_or(layout_guard);
            let spec = spec.clone();
            let label = mute_label.clone();
            let partners = partners.clone();
            untrack(move || {
                view! {
                    <MuteView
                        state=slot
                        spec=spec
                        guarded=guarded
                        label=label
                        color=no_colour
                        partners=partners
                        corner=no_corner
                    />
                }
            })
        }
    });
    let home_at = strip.home_db.unwrap_or(0.0);
    let db = volume.map(|slot| view! { <DbView state=slot home_db=home_at /> });
    let link_on = parts.link_on;
    let link_partners = parts.partners;
    // A reverb strip (#130, D18; PR 5 review M1): REVERB's marks on the
    // detail's fader too, and its readout in the rule's colour while the
    // rule holds it low (the detail covers the strip).
    let reverb = strip.reverb;
    // The strip's home (#225): its unity line and its double tap's target.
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
            law: Law::Volume(law),
        }];
        view! {
            <FaderView
                targets=targets
                shaping={settings.shaping}
                partners=link_partners
                link_on=link_on
                reverb=reverb
                home_level=home_level
            />
        }
    });
    // The fader link (#130): a leader's switch, a partner's note.
    let link_keys: Vec<String> = subs
        .volume
        .iter()
        .chain(&subs.fader_partners)
        .map(key_of)
        .collect();
    let link_box = match (parts.key, parts.follows.is_empty()) {
        (Some(link_key), _) => {
            let labels = parts.labels;
            Some(
                view! {
                    <h2 class="detail-title">"FADER"</h2>
                    <FaderLinkView link_key=link_key labels=labels keys=link_keys />
                }
                .into_any(),
            )
        }
        (None, false) => {
            let follows = parts.follows;
            Some(
                view! {
                    <h2 class="detail-title">"FADER"</h2>
                    <FaderFollowView follows=follows />
                }
                .into_any(),
            )
        }
        (None, true) => None,
    };
    // The unity line at the strip's home on the fader's law (#225; 0 dB
    // unless its Tuner carries `+HOME:<dB>`; `strip.css` `.fader::after`).
    let unity = unity_style(law, home_level);
    let pan_view = pan
        .zip(subs.pan.clone())
        .map(|(slot, spec)| view! { <PanView state=slot spec=spec /> });
    // Live's display string of the pan (subscribed with it).
    let pan_text = move || {
        pan.and_then(|s| {
            s.try_with(|slot| slot.display().map(str::to_string))
                .flatten()
        })
        .unwrap_or_default()
    };
    // A group of strips of a mixer that is no Live has no pan (#379).
    let no_pan = move || {
        pan.and_then(|s| s.try_with(|slot| has_none(slot.value())))
            .unwrap_or(false)
    };
    let centre = pan
        .zip(subs.pan.clone())
        .map(|(slot, spec)| view! { <CentreView state=slot spec=spec /> });
    view! {
        <div
            class="detail"
            data-testid="detail"
            data-track=name
            data-label=label_attr
            data-instance=instance
            data-kind=kind
            data-guard=move || guard.try_get().unwrap_or(false).to_string()
        >
            <div class="detail-bar">
                <button
                    type="button"
                    class="detail-exit"
                    use:owns_touches=exit_keys
                    data-testid="detail-exit"
                    on:pointerdown=close
                >
                    <span class="detail-exit-long">"← BACK TO MIX"</span>
                    <span class="detail-exit-short">"← MIX"</span>
                </button>
                <div class="detail-name">
                    <ChannelSelect strip=select_strip label=chip_label chip=Signal::derive(chip) />
                    <ListenKey strip=listen_strip />
                    <span class="detail-sub" data-testid="detail-sub">
                        {sub}
                    </span>
                </div>
            </div>
            <div class="detail-body">
                <section class="detail-box detail-left" data-testid="detail-left">
                    {mute_view}
                    <div class="detail-readout" data-testid="detail-readout" data-aut=readout_aut>
                        <StatusView slots=all />
                        {db}
                    </div>
                    <div class="detail-fz" style=unity>
                        <ScaleView law=law home_db=home_db />
                        <MeterView levels=meters law=law />
                        {fader}
                    </div>
                </section>
                <DetailMiddleBox strip=middle_strip>
                    <EqCards strip=cards_strip label=cards_label color=color />
                </DetailMiddleBox>
                <section class="detail-box detail-right" data-testid="detail-right">
                    {module.map(|module| view! { <DetailDfb module=module /> })}
                    <div class="detail-pan" hidden=no_pan>
                        <h2 class="detail-title">"PAN"</h2>
                        {pan_view}
                        <div class="detail-pan-row">
                            <span>"L 50"</span>
                            <span class="detail-pan-value" data-testid="pan-display">
                                {pan_text}
                            </span>
                            <span>"R 50"</span>
                        </div>
                        {centre}
                    </div>
                    {link_box}
                    <DetailLayouts strip=layouts_strip />
                    <DetailScenes strip=scenes_strip volume=volume />
                    <DetailMuteAlarm strip=alarm_strip on=alarm />
                    <DetailMuteGuard strip=guard_strip on=guard_mark />
                    <DetailColor strip=colour_strip colour=color />
                </section>
            </div>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bar_names_the_group_and_the_instance() {
        assert_eq!(bar_text(Some("HANDS"), "master", false), "HANDS · master");
        assert_eq!(bar_text(None, "band", false), "band");
        assert_eq!(bar_text(Some("FX"), "master", true), "FX · master · ret");
        assert_eq!(bar_text(None, "band", true), "band · ret");
    }
}
