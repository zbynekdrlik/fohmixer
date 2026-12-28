use serde_json::{Value, json};

use super::*;
use crate::volume::volume_of;

/// A history of a way of three tracks at 0 dB, the middle one tapped, and
/// these changes.
fn history(lines: &[Value]) -> History {
    let way =
        |track: &str| json!({"instance": "master", "track": track, "volume": 0.85, "mute": false});
    let head = json!({"v": 1, "hub": "2.2.0", "started_ms": 1_797_753_600_400_u64,
        "song": {"number": 12, "name": "First Song", "start": 64.0},
        "mark": {"t": 0, "beat": 64.0, "tempo": 120.0, "playing": true},
        "path": [way("To Hall"), way("Band In"), way("PA")],
        "tap": 1, "strips": []});
    let lines: Vec<String> = lines.iter().map(Value::to_string).collect();
    History::read(&format!("{head}\n{}", lines.join("\n"))).unwrap()
}

/// A line of one change on the way.
fn way(t: u64, path: usize, part: &str, v: &Value) -> Value {
    json!({"t": t, "c": [{"path": path, "p": part, "v": v, "by": "live"}]})
}

fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-3, "{a} is not {b}");
}

#[test]
fn the_faders_behind_the_tap_are_heard_and_the_one_before_it_is_not() {
    let heard = Heard::of(&history(&[
        // Before the tap: in the sound already.
        way(1_000, 0, "volume", &json!(volume_of(-20.0))),
        way(2_000, 1, "volume", &json!(volume_of(-6.0))),
        way(3_000, 2, "volume", &json!(volume_of(-14.0))),
    ]));
    close(heard.at(0), 1.0);
    close(heard.at(1_999), 1.0);
    close(heard.at(2_000), 0.5012);
    close(heard.at(2_999), 0.5012);
    // Both together: -20 dB.
    close(heard.at(3_000), 0.1);
    close(heard.at(900_000), 0.1);
}

#[test]
fn a_mute_behind_the_tap_is_silence_until_it_opens() {
    let heard = Heard::of(&history(&[
        way(1_000, 0, "mute", &json!(true)),
        way(2_000, 2, "mute", &json!(true)),
        way(3_000, 2, "mute", &json!(false)),
    ]));
    let at: Vec<f64> = [0, 1_000, 2_000, 2_999, 3_000]
        .map(|t| heard.at(t))
        .to_vec();
    assert_eq!(at, [1.0, 1.0, 0.0, 0.0, 1.0]);
}

#[test]
fn a_fader_all_the_way_down_is_silence() {
    let heard = Heard::of(&history(&[way(5, 1, "volume", &json!(0.0))]));
    assert_eq!((heard.at(4), heard.at(5)), (1.0, 0.0));
}

#[test]
fn a_song_over_0_db_is_played_lower_as_a_whole() {
    let louder = json!(volume_of(3.0));
    let heard = Heard::of(&history(&[way(1_000, 2, "volume", &louder)]));
    close(heard.at(0), 0.7079);
    close(heard.at(1_000), 1.0);
}

#[test]
fn the_hall_gets_a_song_over_0_db_as_loud_as_it_was() {
    let louder = json!(volume_of(3.0));
    let lower = json!(volume_of(-6.0));
    let heard = Heard::stood(&history(&[
        way(1_000, 1, "volume", &louder),
        way(2_000, 2, "volume", &louder),
        way(3_000, 1, "volume", &lower),
        way(4_000, 2, "mute", &json!(true)),
    ]));
    close(heard.at(999), 1.0);
    close(heard.at(1_000), 1.4125);
    close(heard.at(2_000), 1.9953);
    close(heard.at(3_000), 0.7079);
    assert_eq!(heard.at(4_000), 0.0);
}

#[test]
fn a_live_that_went_away_kept_its_faders() {
    let null = json!(null);
    let heard = Heard::of(&history(&[
        way(1_000, 1, "volume", &json!(volume_of(-20.0))),
        way(2_000, 1, "volume", &null),
        way(3_000, 2, "mute", &json!(true)),
        way(4_000, 2, "mute", &null),
    ]));
    close(heard.at(2_000), 0.1);
    assert_eq!(heard.at(4_000), 0.0);
}

#[test]
fn nothing_known_of_the_way_is_as_recorded() {
    let mut history = history(&[]);
    history.head.tap = 3;
    assert_eq!(Heard::of(&history).at(7), 1.0);
    assert_eq!(Heard(Vec::new()).at(7), 1.0);
}
