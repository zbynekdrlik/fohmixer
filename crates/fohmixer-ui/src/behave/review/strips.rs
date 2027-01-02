//! The recording's strips as the app's own: a layout's strip for each strip
//! of the history, and what its fader, its mute and its loudness stood at.

use std::collections::BTreeMap;

use fohmixer_proto::colors::ColorsDoc;
use fohmixer_proto::layout::{Anchor, Binding, Strip};
use fohmixer_proto::review::history::{History, Strip as HistoryStrip, Track, Values};
use fohmixer_proto::review::reads::{ReviewLook, ReviewLooks};
use fohmixer_proto::sectors::StripRef;
use fohmixer_proto::volume::value2db;
use serde_json::Value;

use super::show::weekday;
use crate::behave::db_text::db_text;
use crate::binding::sectors::detail_ref;
use crate::store::Slot;

/// How each strip of the history looks today, by its Live set and label (of
/// two with one label the first is the first); none: the layout has it no
/// more.
pub fn looks_of<'a>(history: &History, looks: &'a ReviewLooks) -> Vec<Option<&'a ReviewLook>> {
    let mut taken: BTreeMap<(&str, &str), usize> = BTreeMap::new();
    history
        .strips
        .iter()
        .map(|strip| {
            let nth = taken.entry((&strip.instance, &strip.label)).or_default();
            let look = looks
                .strips
                .iter()
                .filter(|look| look.instance == strip.instance && look.label == strip.label)
                .nth(*nth);
            *nth += 1;
            look
        })
        .collect()
}

/// The strips the page draws. Each has a track of its own number, which is
/// nobody's in Live: only the page's own values are kept under it.
pub fn strips(history: &History, looks: &[Option<&ReviewLook>]) -> Vec<Strip> {
    history
        .strips
        .iter()
        .zip(looks)
        .zip(0..)
        .map(|((strip, look), index)| Strip {
            binding: Binding {
                instance: strip.instance.clone(),
                anchor: Anchor::TrackAt { index },
                path: None,
            },
            strip_kind: strip.kind,
            wide: false,
            mute_guard: false,
            pinned: false,
            label: Some(strip.label.clone()),
            mark: None,
            mute_links: Vec::new(),
            reverb: false,
            claps: false,
            dfb: false,
            dfb_number: None,
            fader_link: None,
            fader_follows: Vec::new(),
            lufs: look.and_then(|look| look.lufs),
            home_db: look.and_then(|look| look.home_db),
        })
        .collect()
}

/// The strips' colours, as the hub's own document.
pub fn colors(strips: &[Strip], looks: &[Option<&ReviewLook>]) -> ColorsDoc {
    strips
        .iter()
        .zip(looks)
        .filter_map(|(strip, look)| Some((detail_ref(strip)?, look.as_ref()?.color?)))
        .fold(ColorsDoc::empty(), |doc, (strip, color)| {
            doc.with(&strip, Some(color))
        })
}

/// A strip's fader at `t`, as the hub would say it, with Live's dB beside it.
pub fn volume_slot(values: &Values, t: u64) -> Slot {
    slot(&values.volume, t, |volume| {
        (Value::from(volume), Some(live_db(volume)))
    })
}

/// A strip's mute at `t`.
pub fn mute_slot(values: &Values, t: u64) -> Slot {
    slot(&values.mute, t, |mute| (Value::from(mute), None))
}

/// Where a fader stood in the recording, beside the live one (#344).
#[derive(Debug, Clone, PartialEq)]
pub struct Stood {
    /// Live's volume, 0 to 1.
    pub volume: f64,
    /// The day and the dB, `SUN 0.0`, or `SUN MUTED`.
    pub text: String,
}

/// Where the strip `of` stood at `t` of a recording of `day` (`2026-12-27`);
/// none: the recording has no such strip, or not yet.
pub fn stood(history: &History, of: &StripRef, day: &str, t: u64) -> Option<Stood> {
    let same = |strip: &&HistoryStrip| strip.instance == of.instance && strip.label == of.label;
    let values = &history.strips.iter().find(same)?.values;
    let volume = values.volume.held(t)?;
    let level = if values.mute.held(t) == Some(true) {
        "MUTED".to_string()
    } else {
        db_text(&live_db(volume))?.text
    };
    let text = format!("{} {level}", weekday(day));
    Some(Stood { volume, text })
}

/// The value at `t`; one whose Live went away is the last one, stale; none
/// before the first.
fn slot<T: Copy + PartialEq>(
    track: &Track<T>,
    t: u64,
    told: impl Fn(T) -> (Value, Option<String>),
) -> Slot {
    let Some((step, held)) = track.step(t).zip(track.held(t)) else {
        return Slot::Pending;
    };
    let (value, display) = told(held);
    let at = step.t as f64;
    if step.v.is_some() {
        Slot::Value { value, display, at }
    } else {
        Slot::Stale { value, display, at }
    }
}

/// A volume as Live writes it.
fn live_db(volume: f64) -> String {
    let db = value2db(volume);
    if db.is_finite() {
        format!("{db:.2} dB")
    } else {
        "-inf dB".to_string()
    }
}

/// The strip's loudness at `t`, from the seconds of the clock it was kept by.
pub fn reading(look: &ReviewLook, started_ms: u64, t: u64) -> Option<i16> {
    let second = (started_ms + t) / 1000 - started_ms / 1000;
    let kept = look.readings.get(usize::try_from(second).ok()?)?;
    *kept
}

#[cfg(test)]
mod tests {
    use fohmixer_proto::colors::ColorKey;
    use fohmixer_proto::layout::{FaderLaw, LufsSpec};
    use serde_json::json;

    use super::*;
    use crate::behave::review::fixture::{history, volume};

    fn look(label: &str, color: Option<ColorKey>) -> ReviewLook {
        ReviewLook {
            instance: "band".into(),
            label: label.into(),
            color,
            home_db: Some(-3.0),
            reverb: true,
            lufs: Some(LufsSpec { target: Some(-25) }),
            readings: vec![Some(-251), None, Some(-240)],
        }
    }

    #[test]
    fn a_strip_looks_as_the_one_of_its_name_on_the_surface() {
        let mut other = look("VOX", Some(ColorKey::Pink));
        other.instance = "master".into();
        let looks = ReviewLooks {
            songs: "band".into(),
            unheard: Vec::new(),
            law: FaderLaw::Live,
            strips: vec![
                other,
                look("PAD", None),
                look("VOX", Some(ColorKey::Teal)),
                look("VOX", Some(ColorKey::Blue)),
            ],
        };
        let history = history(
            &[("VOX", 0.85), ("GONE", 0.85), ("VOX", 0.5), ("PAD", 0.1)],
            &[],
        );
        let found = looks_of(&history, &looks);
        let colours: Vec<_> = found.iter().map(|l| l.map(|l| l.color)).collect();
        assert_eq!(
            colours,
            [
                Some(Some(ColorKey::Teal)),
                None,
                Some(Some(ColorKey::Blue)),
                Some(None),
            ]
        );

        let strips = strips(&history, &found);
        let labels: Vec<_> = strips.iter().filter_map(|s| s.label.as_deref()).collect();
        assert_eq!(labels, ["VOX", "GONE", "VOX", "PAD"]);
        assert_eq!(strips[0].lufs, Some(LufsSpec { target: Some(-25) }));
        assert_eq!(strips[0].home_db, Some(-3.0));
        assert_eq!((strips[1].lufs, strips[1].home_db), (None, None));
        // REVERB's marks need its state, which nobody recorded.
        assert!(!strips[0].reverb);
        let tracks: Vec<_> = strips.iter().map(|s| s.binding.target().unwrap()).collect();
        assert_eq!(tracks[3], "live_set tracks 3");

        let doc = colors(&strips[1..], &found[1..]);
        let of = |at: usize| doc.of(&detail_ref(&strips[at]).unwrap());
        assert_eq!([of(1), of(2), of(3)], [None, Some(ColorKey::Blue), None]);
    }

    #[test]
    fn a_slot_is_the_value_that_stood_there() {
        let mute = json!({"t": 700, "c": [{"strip": 0, "p": "mute", "v": true, "by": "live"}]});
        let gone = json!({"t": 900, "c": [
            {"strip": 0, "p": "volume", "v": null, "by": "live"},
            {"strip": 0, "p": "mute", "v": null, "by": "live"}]});
        let late = json!({"t": 950, "strips": [
            {"instance": "band", "track": "LATE", "label": "LATE", "kind": "standard",
             "volume": 0.0, "mute": false}]});
        let history = history(
            &[("VOX", 0.85)],
            &[volume(500, 0, 0.6, "page 1"), mute, gone, late],
        );
        let vox = &history.strips[0].values;
        let level = |value: f64, display: &str, at: f64| Slot::Value {
            value: json!(value),
            display: Some(display.into()),
            at,
        };
        assert_eq!(volume_slot(vox, 499), level(0.85, "0.00 dB", 0.0));
        assert_eq!(volume_slot(vox, 500), level(0.6, "-10.00 dB", 500.0));
        assert_eq!(mute_slot(vox, 699).flag(), Some(false));
        assert_eq!(mute_slot(vox, 700).flag(), Some(true));
        let stale = Slot::Stale {
            value: json!(0.6),
            display: Some("-10.00 dB".into()),
            at: 900.0,
        };
        assert_eq!(volume_slot(vox, 900), stale);
        assert_eq!(mute_slot(vox, 900).flag(), Some(true));

        // A strip that came later is not known before, and its fader is down.
        let late = &history.strips[1].values;
        assert_eq!(volume_slot(late, 949), Slot::Pending);
        assert_eq!(volume_slot(late, 950), level(0.0, "-inf dB", 950.0));
    }

    #[test]
    fn a_fader_of_that_day_is_told_with_its_day() {
        let mute = json!({"t": 700, "c": [{"strip": 1, "p": "mute", "v": true, "by": "live"}]});
        let gone = json!({"t": 900, "c": [
            {"strip": 1, "p": "volume", "v": null, "by": "live"},
            {"strip": 1, "p": "mute", "v": false, "by": "live"}]});
        let history = history(
            &[("VOX", 0.85), ("PA", 0.85)],
            &[volume(500, 1, 0.6, "page 1"), mute, gone],
        );
        let of = |instance: &str, label: &str| StripRef {
            instance: instance.into(),
            label: label.into(),
        };
        let at = |t| stood(&history, &of("band", "PA"), "2026-12-27", t);
        let says = |volume, text: &str| {
            let text = text.into();
            Some(Stood { volume, text })
        };
        assert_eq!(at(499), says(0.85, "SUN 0.0"));
        assert_eq!(at(500), says(0.6, "SUN −10.0"));
        assert_eq!(at(700), says(0.6, "SUN MUTED"));
        // Its Live went away: where it stood last.
        assert_eq!(at(900), says(0.6, "SUN −10.0"));
        for other in [of("master", "PA"), of("band", "GONE")] {
            assert_eq!(stood(&history, &other, "2026-12-27", 0), None);
        }
    }

    #[test]
    fn a_reading_is_of_its_second_of_the_clock() {
        let look = look("VOX", None);
        let at = [0, 599, 600, 1_599, 1_600, 2_600].map(|t| reading(&look, 8_400, t));
        assert_eq!(at, [Some(-251), Some(-251), None, None, Some(-240), None]);
    }
}
