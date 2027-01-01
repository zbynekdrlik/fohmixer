use fohmixer_proto::happening::HappeningKind;
use fohmixer_proto::layout::{Anchor, LufsSpec};
use fohmixer_proto::songmap::{Cue, build};

use super::*;

fn strip(instance: &str, label: &str) -> HappeningStripCfg {
    HappeningStripCfg {
        instance: instance.into(),
        label: label.into(),
    }
}

fn point(instance: &str, label: &str, index: u32) -> LufsPoint {
    LufsPoint {
        instance: instance.into(),
        anchor: Anchor::TrackAt { index },
        target: format!("live_set tracks {index}"),
        spec: LufsSpec { target: None },
        label: label.into(),
        mic: false,
    }
}

fn item(instance: &str, index: u32, tenths: Option<i16>) -> LufsItem {
    LufsItem {
        instance: instance.into(),
        target: format!("live_set tracks {index}"),
        tenths,
        voice: None,
        problem: None,
    }
}

fn muted(mute: Option<bool>) -> Fader {
    Fader {
        volume: None,
        mute,
        pan: None,
        arm: None,
    }
}

#[test]
fn a_strip_is_found_by_its_mixer_and_label() {
    let points = [
        point("band", "CG", 1),
        point("mbc", "CG", 1),
        point("mbc", "Hand", 2),
    ];
    assert_eq!(point_of(&strip("mbc", "CG"), &points), Some(&points[1]));
    assert_eq!(point_of(&strip("mbc", "Hand"), &points), Some(&points[2]));
    assert_eq!(point_of(&strip("band", "Hand"), &points), None);
}

#[test]
fn a_strip_without_a_loudness_point_is_missing() {
    let cfg = HappeningCfg {
        speech: vec![strip("mbc", "Hand"), strip("mbc", "Gone")],
        music: vec![strip("band", "Hand"), strip("band", "CG")],
        songs: "band".into(),
    };
    let points = [point("band", "CG", 1), point("mbc", "Hand", 2)];
    assert_eq!(missing_of(&cfg, &points), ["mbc Gone", "band Hand"]);
}

#[test]
fn a_source_is_open_and_sounds_as_its_own_strip_does() {
    let points = [
        point("band", "A", 1),
        point("mbc", "B", 1),
        point("mbc", "C", 2),
    ];
    let items = [
        item("band", 1, Some(-200)),
        item("mbc", 1, Some(-700)),
        item("mbc", 2, Some(-300)),
    ];
    let key =
        |instance: &str, index: u32| (instance.to_string(), format!("live_set tracks {index}"));
    let faders = BTreeMap::from([
        (key("band", 1), muted(Some(false))),
        (key("mbc", 1), muted(Some(true))),
        (key("mbc", 2), muted(None)),
    ]);
    let strips = [
        strip("mbc", "B"),
        strip("mbc", "C"),
        strip("band", "A"),
        strip("band", "gone"),
    ];
    let sources = sources_of(&strips, &points, &items, &faders);
    let told: Vec<_> = sources
        .iter()
        .map(|s| (s.label.as_str(), s.open, s.sounds))
        .collect();
    assert_eq!(
        told,
        [
            ("B", Some(false), false),
            ("C", None, true),
            ("A", Some(true), true),
            ("gone", None, false),
        ]
    );
    assert_eq!(sources[2].instance, "band");
}

#[test]
fn any_strip_of_a_live_makes_it_heard() {
    // No configured one among them: a singer who speaks.
    let points = [
        point("band", "A", 1),
        point("band", "B", 2),
        point("mbc", "C", 1),
    ];
    let quiet = Some(-451);
    let heard = |b: Option<i16>, c: Option<i16>| {
        let items = [
            item("band", 1, quiet),
            item("band", 2, b),
            item("mbc", 1, c),
        ];
        live_sounds("band", &points, &items, &BTreeMap::new())
    };
    assert!(heard(Some(-450), quiet));
    assert!(!heard(quiet, Some(-200)), "another Live's");
    assert!(!heard(None, None));
}

#[test]
fn a_strip_is_read_when_its_device_says_how_loud_it_is() {
    let points = [point("band", "A", 1), point("mbc", "B", 1)];
    let read = |labels: &[(&str, &str)], items: &[LufsItem]| {
        let strips: Vec<_> = labels.iter().map(|(i, l)| strip(i, l)).collect();
        are_read(&strips, &points, items)
    };
    let (a, b) = (("band", "A"), ("mbc", "B"));
    let silent = item("band", 1, Some(-700));
    assert!(read(&[a], std::slice::from_ref(&silent)));
    // Its device is gone, or never was.
    assert!(!read(&[a], &[item("band", 1, None)]));
    assert!(!read(&[a], &[item("mbc", 1, Some(-700))]));
    assert!(!read(&[("band", "gone")], std::slice::from_ref(&silent)));
    // One of two is not enough.
    let both = [silent.clone(), item("mbc", 1, None)];
    assert!(!read(&[a, b], &both));
    assert!(read(&[], &[]));
}

#[test]
fn a_microphone_with_a_target_is_heard_after_its_fader_and_mute() {
    // Its reading is taken before them (an input point).
    let mut mic = point("band", "Mic", 1);
    mic.spec.target = Some(-14);
    let key = ("band".to_string(), "live_set tracks 1".to_string());
    let heard = |fader: Option<Fader>| {
        let faders = fader.map(|f| (key.clone(), f)).into_iter().collect();
        let items = [item("band", 1, Some(-200))];
        let points = std::slice::from_ref(&mic);
        sources_of(&[strip("band", "Mic")], points, &items, &faders)[0].sounds
    };
    let at = |mute: bool, volume: f64| {
        Some(Fader {
            volume: Some(volume),
            ..muted(Some(mute))
        })
    };
    // 0 dB.
    assert!(heard(at(false, 0.85)));
    assert!(!heard(at(true, 0.85)));
    // The fader down.
    assert!(!heard(at(false, 0.0)));
    assert!(!heard(None));
}

#[test]
fn a_place_is_counted_from_its_songs_start() {
    let cue = |name: &str, time: f64| Cue {
        name: name.into(),
        time: Some(time),
    };
    let map = build(
        &[
            cue("001 First", 16.0),
            cue("SONG END", 80.0),
            cue("002 Second", 100.0),
            cue("SONG END", 180.0),
            // Its number once more.
            cue("001 First again", 200.0),
            cue("SONG END", 260.0),
        ],
        &[],
    );
    assert_eq!(place_in(&map, 20.0), Some((1, 4.0)));
    assert_eq!(place_in(&map, 100.0), Some((2, 0.0)));
    assert_eq!(place_in(&map, 90.0), None);
    assert_eq!(place_in(&map, 210.0), Some((1, 10.0)));
}

#[test]
fn a_hub_begins_with_neither_at_its_own_time() {
    let state = beginning(5000);
    assert_eq!(state.kind, HappeningKind::None);
    assert_eq!((state.since_ms, state.at_ms), (5000, 5000));
}

#[test]
fn the_hall_is_quiet_once_nothing_was_heard_for_a_pauses_length() {
    use HappeningKind::{Music, None as Neither, Speech};
    assert_eq!(quiet(Speech, Some(60_000)), Err(HallWhy::Speech));
    assert_eq!(quiet(Music, Some(60_000)), Err(HallWhy::Music));
    assert_eq!(quiet(Neither, Some(PAUSE_MS)), Ok(()));
    assert_eq!(quiet(Neither, Some(PAUSE_MS - 1)), Err(HallWhy::Unheard));
    assert_eq!(quiet(Neither, None), Err(HallWhy::Unheard), "never judged");
}

#[test]
fn readers_are_told_what_is_new_and_once_a_second() {
    let at = |at_ms: i64, kind: HappeningKind| Happening {
        kind,
        at_ms,
        ..Happening::default()
    };
    let old = at(5000, HappeningKind::Music);
    assert!(!is_due(&at(5999, HappeningKind::Music), &old));
    assert!(is_due(&at(6000, HappeningKind::Music), &old));
    assert!(is_due(&at(5100, HappeningKind::Speech), &old));
    // The computer's clock was set back.
    assert!(is_due(&at(1000, HappeningKind::Music), &old));
    assert_eq!(EVERY_MS, 1000);
}
