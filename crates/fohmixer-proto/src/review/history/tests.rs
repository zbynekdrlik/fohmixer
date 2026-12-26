use serde_json::json;

use super::*;
use crate::review::position;

fn strip(label: &str, track: Option<&str>, volume: Value, mute: Value) -> Value {
    json!({"instance": "band", "track": track, "label": label, "kind": "standard",
        "volume": volume, "mute": mute})
}

fn head() -> Value {
    json!({"v": 1, "hub": "2.2.0", "started_ms": 1_000_000,
        "song": {"number": 12, "name": "First Song", "start": 64.0},
        "mark": {"t": 0, "beat": 64.0, "tempo": 120.0, "playing": true},
        "path": [{"instance": "band", "track": "To Hall", "volume": 0.85, "mute": false},
                 {"instance": "master", "track": "PA", "volume": 0.7, "mute": false}],
        "tap": 1,
        "strips": [strip("VOX", None, json!(0.7), json!(false)),
                   strip("KEYS", Some("Keys"), json!(null), json!(null))]})
}

fn read(head: Value, lines: &[Value]) -> Option<History> {
    let mut text = head.to_string();
    for line in lines {
        text += &format!("\n{line}");
    }
    History::read(&text)
}

fn volumes(history: &History, strip: usize) -> Vec<(u64, Option<f64>, Option<&str>)> {
    let steps = history.strips[strip].values.volume.steps();
    steps.iter().map(|s| (s.t, s.v, s.by.as_deref())).collect()
}

#[test]
fn a_value_holds_from_its_step_to_the_next_one() {
    let history = read(
        head(),
        &[
            json!({"t": 4200, "c": [{"strip": 0, "p": "volume", "v": 0.5, "by": "page 3"},
                                    {"path": 1, "p": "mute", "v": true, "by": "live"}]}),
            json!({"t": 6000, "c": [{"strip": 0, "p": "volume", "v": null, "by": "live"},
                                    {"strip": 1, "p": "mute", "v": true, "by": "rule:scenes"}]}),
        ],
    )
    .unwrap();
    let vox = &history.strips[0];
    assert_eq!((vox.instance.as_str(), vox.label.as_str()), ("band", "VOX"));
    let at = |t| vox.values.volume.at(t);
    assert_eq!(
        (at(0), at(4199), at(4200)),
        (Some(0.7), Some(0.7), Some(0.5))
    );
    assert_eq!((at(5999), at(6000)), (Some(0.5), None));
    assert_eq!(vox.values.mute.at(60_000), Some(false));
    let keys = &history.strips[1].values;
    assert_eq!((keys.volume.at(9), keys.mute.at(5999)), (None, None));
    assert_eq!(keys.mute.at(6000), Some(true));
    assert_eq!(
        keys.mute.step(6000).unwrap().by.as_deref(),
        Some("rule:scenes")
    );
    assert_eq!(history.path[0].mute.at(9000), Some(false));
    assert_eq!(history.path[1].mute.at(4199), Some(false));
    assert_eq!(history.path[1].mute.at(4200), Some(true));
    assert_eq!(history.path[1].volume.at(4200), Some(0.7));
}

#[test]
fn a_value_is_held_over_a_time_it_was_not_known() {
    let history = read(
        head(),
        &[
            json!({"t": 1000, "c": [{"strip": 0, "p": "volume", "v": null, "by": "live"},
                                    {"strip": 1, "p": "mute", "v": true, "by": "live"}]}),
            json!({"t": 3000, "c": [{"strip": 0, "p": "volume", "v": 0.4, "by": "live"}]}),
        ],
    )
    .unwrap();
    let volume = &history.strips[0].values.volume;
    assert_eq!((volume.at(1000), volume.held(1000)), (None, Some(0.7)));
    assert_eq!(volume.held(2999), Some(0.7));
    assert_eq!((volume.held(0), volume.held(3000)), (Some(0.7), Some(0.4)));
    let mute = &history.strips[1].values.mute;
    assert_eq!((mute.held(999), mute.held(1000)), (None, Some(true)));
}

#[test]
fn only_what_made_a_value_moved_a_fader() {
    let to = |t: u64, v: Value, by: &str| json!({"t": t, "c": [{"strip": 0, "p": "volume", "v": v, "by": by}]});
    let history = read(
        head(),
        &[
            to(1000, json!(0.5), "page 3"),
            // Its Live went away and came back as it was.
            to(2000, json!(null), "live"),
            to(3000, json!(0.5), "live"),
            // It came back elsewhere.
            to(4000, json!(null), "live"),
            to(5000, json!(0.7), "live"),
        ],
    )
    .unwrap();
    let made = |strip: usize| {
        let made = history.strips[strip].values.volume.made();
        made.map(|s| (s.t, s.v, s.by.as_deref()))
            .collect::<Vec<_>>()
    };
    let expected = [
        (0, Some(0.7), None),
        (1000, Some(0.5), Some("page 3")),
        (5000, Some(0.7), Some("live")),
    ];
    assert_eq!(made(0), expected);
    assert_eq!(made(1), [], "never known");
}

#[test]
fn a_new_list_of_strips_names_them_anew_and_goes_on_with_the_same_ones() {
    let history = read(
        head(),
        &[
            json!({"t": 1000, "c": [{"strip": 0, "p": "volume", "v": 0.6, "by": "page 3"}]}),
            json!({"t": 2000, "strips": [strip("DRUMS", Some("Drums"), json!(0.4), json!(false)),
                                         strip("VOX", Some("Vox 1"), json!(0.6), json!(false))]}),
            json!({"t": 3000, "c": [{"strip": 1, "p": "volume", "v": 0.2, "by": "live"},
                                    {"strip": 7, "p": "volume", "v": 0.1, "by": "live"},
                                    {"path": 7, "p": "volume", "v": 0.1, "by": "live"}]}),
        ],
    )
    .unwrap();
    let names: Vec<_> = history
        .strips
        .iter()
        .map(|s| (s.label.as_str(), s.track.as_deref()))
        .collect();
    let all = [
        ("VOX", Some("Vox 1")),
        ("KEYS", Some("Keys")),
        ("DRUMS", Some("Drums")),
    ];
    assert_eq!(names, all);
    // The same value told again is no step: who made it stays known.
    let vox = [(0, Some(0.7), None), (1000, Some(0.6), Some("page 3"))];
    assert_eq!(volumes(&history, 0)[..2], vox);
    assert_eq!(volumes(&history, 0)[2..], [(3000, Some(0.2), Some("live"))]);
    // The one that is gone is not known from there on.
    assert_eq!(history.strips[1].values.mute.at(2000), None);
    assert_eq!(volumes(&history, 2), [(2000, Some(0.4), None)]);
    assert_eq!(history.strips[2].values.volume.at(1999), None);
}

#[test]
fn a_strip_that_goes_and_comes_back_is_the_same_one() {
    let history = read(
        head(),
        &[
            json!({"t": 1000, "strips": []}),
            json!({"t": 2000, "strips": [strip("VOX", None, json!(0.7), json!(true))]}),
        ],
    )
    .unwrap();
    let expected = [
        (0, Some(0.7), None),
        (1000, None, None),
        (2000, Some(0.7), None),
    ];
    assert_eq!(volumes(&history, 0), expected);
    assert_eq!(history.strips.len(), 2);
}

#[test]
fn two_strips_of_one_label_stay_two() {
    let two = |a: f64, b: f64| {
        json!([
            strip("VOX", None, json!(a), json!(false)),
            strip("VOX", None, json!(b), json!(false))
        ])
    };
    let mut head = head();
    head["strips"] = two(0.1, 0.2);
    let history = read(head, &[json!({"t": 500, "strips": two(0.1, 0.3)})]).unwrap();
    assert_eq!(volumes(&history, 0), [(0, Some(0.1), None)]);
    assert_eq!(
        volumes(&history, 1),
        [(0, Some(0.2), None), (500, Some(0.3), None)]
    );
}

#[test]
fn the_places_the_levels_and_the_holes_come_in_their_time() {
    let history = read(
        head(),
        &[
            json!({"t": 1980, "marks": [{"t": 1000, "beat": 66.0, "tempo": 120.0, "playing": true},
                                        {"t": 1900, "beat": 80.0, "tempo": 60.0, "playing": true, "jump": true}]}),
            json!({"t": 1000, "rms": -20.5}),
            json!({"t": 2000, "rms": -100.0}),
            json!({"t": 1500, "hole_ms": 300}),
        ],
    )
    .unwrap();
    assert_eq!(position(&history.marks, 500), Some(65.0));
    assert_eq!(position(&history.marks, 2900), Some(81.0));
    assert_eq!(history.rms, [(1000, -20.5), (2000, -100.0)]);
    assert_eq!(history.holes, [(1500, 300)]);
}

#[test]
fn a_line_that_was_cut_off_is_left_out_and_a_file_without_our_head_is_none() {
    let text = format!(
        "{}\n{}\n{{\"t\": 900, \"rm",
        head(),
        json!({"t": 800, "rms": -30.0})
    );
    assert_eq!(History::read(&text).unwrap().rms, [(800, -30.0)]);
    assert_eq!(History::read(""), None);
    assert_eq!(History::read("{\"t\": 800, \"rms\": -30.0}"), None);
    let mut later = head();
    later["v"] = json!(2);
    assert_eq!(read(later, &[]), None);
}
