use serde_json::json;

use super::*;
use crate::layout::Anchor;
use crate::markers::{TagProblem, parse};

const NOW: i64 = 1_798_711_200_100;

fn said(state: &str, at: f64, more: &str) -> DfbDoes {
    read(
        Some(&format!(
            r#"{{"at": {at}, "state": "{state}", "takes_db": 3.24, "howls": 1{more}}}"#
        )),
        NOW,
    )
}

#[test]
fn the_file_says_what_the_module_does() {
    let at = 1_798_711_200.1;
    assert_eq!(said("waits", at, ""), DfbDoes::Waits);
    assert_eq!(said("looks", at, ""), DfbDoes::Looks);
    assert_eq!(said("off", at, ""), DfbDoes::Off);
    assert_eq!(
        said("knows", at, r#", "fault": false"#),
        DfbDoes::Knows { tenths: 32 }
    );
    // What it takes away is told without a sign, whichever it writes.
    let takes = |db: &str| {
        read(
            Some(&format!(
                r#"{{"at": {at}, "state": "knows", "takes_db": {db}}}"#
            )),
            NOW,
        )
    };
    assert_eq!(takes("-12.06"), DfbDoes::Knows { tenths: 121 });
    assert_eq!(takes("0"), DfbDoes::Knows { tenths: 0 });
    assert_eq!(takes("4000.0"), DfbDoes::Knows { tenths: 999 });
}

#[test]
fn an_old_file_a_fault_or_none_is_a_module_that_fails() {
    let at = 1_798_711_200.1;
    // To the millisecond: 3 s old still counts, and one from ahead alike.
    for (away, does) in [
        (3.0, DfbDoes::Waits),
        (3.001, DfbDoes::Fails),
        (-3.0, DfbDoes::Waits),
        (-3.001, DfbDoes::Fails),
    ] {
        assert_eq!(said("waits", at - away, ""), does, "{away}");
    }
    assert_eq!(said("knows", at, r#", "fault": true"#), DfbDoes::Fails);
    assert_eq!(said("dances", at, ""), DfbDoes::Fails);
    assert_eq!(read(Some("{\"at\": 1"), NOW), DfbDoes::Fails);
    assert_eq!(read(None, NOW), DfbDoes::Fails);
}

#[test]
fn a_mixer_says_it_in_the_words_of_the_file() {
    let says = |does: &str, takes_db| {
        let does = Some(does.to_string());
        InMixer {
            does,
            takes_db,
            passed_by: None,
        }
        .says()
    };
    assert_eq!(says("waits", None), Some(DfbDoes::Waits));
    assert_eq!(says("looks", Some(0.0)), Some(DfbDoes::Looks));
    assert_eq!(says("off", Some(3.2)), Some(DfbDoes::Off));
    let knows = |tenths| Some(DfbDoes::Knows { tenths });
    assert_eq!(says("knows", Some(3.2)), knows(32));
    assert_eq!(says("knows", Some(4000.0)), knows(999));
}

#[test]
fn a_module_in_a_mixer_works_only_by_a_word_that_says_so() {
    let knows = InMixer {
        does: Some("knows".into()),
        ..InMixer::default()
    };
    assert_eq!(knows.says(), None, "how much is not known");
    let newer = InMixer {
        does: Some("dances".into()),
        takes_db: Some(3.2),
        passed_by: None,
    };
    assert_eq!(newer.says(), None);
    assert_eq!(InMixer::default().says(), None, "it starts");
    let passed_by = InMixer {
        passed_by: Some("it takes too long".into()),
        ..knows
    };
    assert_eq!(passed_by.says(), Some(DfbDoes::Fails));
}

#[test]
fn each_microphone_has_its_own_file() {
    assert_eq!(file_name(0), "now.json");
    assert_eq!(file_name(1), "now-1.json");
    assert_eq!(file_name(16), "now-16.json");
}

#[test]
fn a_page_is_told_the_state_beside_the_track() {
    let item = |does| DfbItem {
        instance: "master".into(),
        target: "live_set tracks 3".into(),
        does,
        full: false,
    };
    for (does, told) in [
        (
            DfbDoes::Knows { tenths: 32 },
            json!({"state": "knows", "tenths": 32}),
        ),
        (DfbDoes::Waits, json!({"state": "waits"})),
        (DfbDoes::Fails, json!({"state": "fails"})),
    ] {
        let mut wanted = json!({"instance": "master", "target": "live_set tracks 3"});
        for (key, value) in told.as_object().unwrap() {
            wanted[key] = value.clone();
        }
        assert_eq!(serde_json::to_value(item(does)).unwrap(), wanted);
        assert_eq!(
            serde_json::from_value::<DfbItem>(wanted).unwrap(),
            item(does)
        );
    }
    let full = DfbItem {
        full: true,
        ..item(DfbDoes::Off)
    };
    assert_eq!(
        serde_json::to_value(full).unwrap(),
        json!({"instance": "master", "target": "live_set tracks 3", "state": "off", "full": true})
    );
}

#[test]
fn the_tag_marks_the_track_of_a_module() {
    let marker = parse(r#""Hand 1" +G:HANDS +DFB"#);
    assert!(marker.dfb && marker.problems.is_empty());
    assert!(!parse(r#""Hand 1" +G:HANDS"#).dfb);
    // Alone it is a strip's tag, and the strip has no name: a problem.
    assert!(!parse("+MUTE:VOX1 +DFB").problems.is_empty());
    assert!(parse("+MUTE:VOX1").problems.is_empty());
}

#[test]
fn the_tag_may_say_the_number_of_the_modules_file() {
    for (tag, number) in [("+DFB", None), ("+DFB:1", Some(1)), ("+DFB:16", Some(16))] {
        let marker = parse(&format!(r#""Hand 1" +G:HANDS {tag}"#));
        assert!(marker.dfb && marker.problems.is_empty(), "{tag}");
        assert_eq!(marker.dfb_number, number, "{tag}");
    }
    for tag in ["+DFB:", "+DFB:0", "+DFB:17", "+DFB:x"] {
        let marker = parse(&format!(r#""Hand 1" +G:HANDS {tag}"#));
        let problem = TagProblem::UnknownTag { tag: tag.into() };
        assert_eq!(marker.problems, vec![problem], "{tag}");
        assert!(!marker.dfb && marker.dfb_number.is_none(), "{tag}");
    }
    let mut layout = serde_json::to_value(layout()).unwrap();
    let strip = &mut layout["pages"][0]["rows"][0]["sections"][0]["controls"][0];
    strip["dfb_number"] = json!(4);
    let layout: Layout = serde_json::from_value(layout).unwrap();
    assert_eq!(layout.dfb_tracks()[0].number, Some(4));
}

fn layout() -> Layout {
    let strip = |anchor: serde_json::Value, dfb: bool| {
        json!({"kind": "strip", "strip_kind": "standard", "dfb": dfb,
               "binding": {"instance": "master", "anchor": anchor}})
    };
    let (first, second) = (
        json!({"kind": "track_at", "index": 3}),
        json!({"kind": "track", "name": "Hand2 #"}),
    );
    serde_json::from_value(json!({
        "schema": 2, "default_page": "foh",
        "pages": [{"id": "foh", "title": "FOH", "rows": [{"sections": [
            {"kind": "group", "id": "a", "controls": [
                strip(first.clone(), true), strip(json!({"kind": "track_at", "index": 4}), false)]},
            {"kind": "group", "id": "b", "controls": [strip(first, true), strip(second, true)]}
        ]}]}]
    }))
    .unwrap()
}

#[test]
fn each_track_with_a_module_is_there_once() {
    let track = |target: &str| DfbTrack {
        instance: "master".into(),
        target: target.into(),
        number: None,
    };
    assert_eq!(
        layout().dfb_tracks(),
        vec![
            track("live_set tracks 3"),
            track("live_set tracks[name=Hand2 #]")
        ]
    );
}

#[test]
fn the_key_switches_the_amount_of_the_module_on_its_own_track() {
    let layout = layout();
    let amounts: Vec<_> = layout
        .controls()
        .into_iter()
        .filter_map(|c| match c {
            Control::Strip(strip) => Some(strip.dfb_amount()),
            _ => None,
        })
        .collect();
    let first = amounts[0].as_ref().expect("a module");
    assert_eq!(first.anchor, Anchor::TrackAt { index: 3 });
    assert_eq!(
        first.target().unwrap(),
        "live_set tracks 3 devices[name=dfb] parameters[name=Amount]"
    );
    assert_eq!(amounts[1], None);
}
