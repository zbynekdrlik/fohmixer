use serde_json::json;

use super::*;
use crate::rules::lufs::history::{PointMinute, SetMinute, encode};

/// 2026-12-20, 00:00 UTC.
const DAY: i64 = 1_797_724_800_000;

fn asked(words: &[&str]) -> Ask {
    ask(words).unwrap()
}

#[test]
fn the_words_give_the_day_its_window_and_the_options() {
    let plain = asked(&["2026-12-20", "09:05", "11:30"]);
    assert_eq!(plain.day, day_files::parse_ymd("2026-12-20").unwrap());
    assert_eq!(plain.from, DAY + (9 * 60 + 5) * 60_000);
    assert_eq!(plain.to, DAY + (11 * 60 + 30) * 60_000);
    assert_eq!((plain.goal, plain.readings), (-25, None));
    let more = asked(&[
        "2026-12-20",
        "00:00",
        "24:00",
        "--readings",
        "/copies",
        "--target",
        "-23",
    ]);
    assert_eq!((more.from, more.to, more.goal), (DAY, DAY + DAY_MS, -23));
    assert_eq!(more.readings, Some(PathBuf::from("/copies")));
}

#[test]
fn bad_words_say_what_is_wrong() {
    for (words, why) in [
        (&["2026-12-20", "09:00"][..], "usage"),
        (&["2026-13-20", "09:00", "10:00"][..], "no day"),
        (&["2026-12-20", "9:00", "10:00"][..], "no time"),
        (&["2026-12-20", "09:60", "10:00"][..], "no time"),
        (&["2026-12-20", "09:00", "24:01"][..], "no time"),
        (&["2026-12-20", "09:00", "ab:cd"][..], "no time"),
        (&["2026-12-20", "10:00", "10:00"][..], "ends before"),
        (
            &["2026-12-20", "09:00", "10:00", "--target", "x"][..],
            "no whole LUFS",
        ),
        (&["2026-12-20", "09:00", "10:00", "--target"][..], "usage"),
        (
            &["2026-12-20", "09:00", "10:00", "--other", "1"][..],
            "usage",
        ),
    ] {
        let said = ask(words).unwrap_err();
        assert!(said.contains(why), "{words:?}: {said}");
    }
}

fn state(target: &str, label: &str, state: &str) -> String {
    json!({"ev": "lufs", "ts": 1, "what": "state", "instance": "band",
        "target": target, "label": label, "state": state})
    .to_string()
}

#[test]
fn a_mic_is_named_by_the_last_input_state_of_its_place() {
    let events = [
        state("live_set tracks 3", "Old name", "off"),
        state("live_set tracks 3", "Vox 1", "in")
            .replace(r#""ev""#, r#""mic":true,"ev""#),
        state("live_set tracks 5", "Vocals", "plain"),
        state("live_set tracks 6", "Vox 2", "none"),
        r#"{"ev":"other","what":"state","instance":"band","target":"t","label":"x","state":"in"}"#
            .to_string(),
        r#"{"ev":"lufs","what":"problem","instance":"band","target":"t","label":"x","state":"in"}"#
            .to_string(),
        r#"{"ev":"lufs","what":"state","instance":"mbc","target":"t","label":"STREAM LUFS","mic":false,"state":"in"}"#
            .to_string(),
        r#"{"what":"state", torn"#.to_string(),
    ]
    .join("\n");
    assert_eq!(
        labels(&events),
        BTreeMap::from([(
            ("band".to_string(), "live_set tracks 3".to_string()),
            "Vox 1".to_string()
        )])
    );
}

/// The minute `m` of the day: track 3 at `reading`, the set playing (or
/// not), song 7.
fn minute(m: i64, reading: i16, plays: bool) -> String {
    let slots = |v: i16| encode(&[v; 60]);
    MinuteLine {
        m: DAY + m * 60_000,
        points: vec![
            PointMinute {
                instance: "band".into(),
                target: "live_set tracks 3".into(),
                values: slots(reading),
                faders: None,
            },
            PointMinute {
                instance: "band".into(),
                target: "live_set tracks 5".into(),
                values: slots(-140),
                faders: None,
            },
        ],
        sets: vec![SetMinute {
            instance: "band".into(),
            plays: slots(i16::from(plays)),
            songs: slots(7),
            names: BTreeMap::from([(7, "Morning Light".to_string())]),
        }],
    }
    .text()
}

fn readings() -> String {
    let mut lines = vec![
        // The rehearsal, before the window: louder.
        minute(539, -250, true),
        minute(540, -293, true),
        "torn".to_string(),
        minute(541, -293, false),
        minute(542, -293, true),
        minute(543, -293, true),
        // Past its end.
        minute(544, -250, true),
    ];
    lines.push(String::new());
    lines.join("\n")
}

#[test]
fn a_past_day_is_built_from_the_seconds_of_its_window() {
    let ask = asked(&["2026-12-20", "09:00", "09:04"]);
    let labels = labels(&state("live_set tracks 3", "Vox 1", "in"));
    let lines = lines(&ask, &readings(), &labels);
    assert_eq!(lines.len(), 1, "a point without a label is no mic");
    let line = &lines[0];
    assert_eq!(
        (line.day.as_str(), line.label.as_str()),
        ("2026-12-20", "Vox 1")
    );
    assert_eq!(
        (line.level, line.off, line.goal),
        (Some(-293), Some(4), -25)
    );
    assert_eq!((line.secs, line.trim), (180, None));
    assert_eq!(line.first, DAY + 540 * 60_000);
    assert_eq!(line.last, DAY + 544 * 60_000 - 1000);
    let song = &line.parts[0].songs[0];
    assert_eq!(
        (song.n, song.name.as_str(), song.secs),
        (7, "Morning Light", 180)
    );
}

/// A data folder with the day's readings and event log.
fn data() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (folder, name, text) in [
        ("lufs", "lufs-2026-12-20.jsonl", readings()),
        (
            "logs",
            "events-2026-12-20.jsonl",
            state("live_set tracks 3", "Vox 1", "in"),
        ),
    ] {
        std::fs::create_dir(dir.path().join(folder)).unwrap();
        std::fs::write(dir.path().join(folder).join(name), text).unwrap();
    }
    dir
}

#[test]
fn the_day_is_written_once_and_never_over_a_kept_one() {
    let dir = data();
    let ask = asked(&["2026-12-20", "09:00", "09:04"]);
    let said = run(dir.path(), &ask).unwrap();
    assert_eq!(
        said,
        "Vox 1: \u{2212}29.3 LUFS, +4 dB to the target -25, 180 s"
    );
    let kept = super::super::read_days(&dir.path().join(FOLDER), 5);
    assert_eq!(kept.lines.len(), 1);
    assert_eq!(kept.lines[0].level, Some(-293));
    let wider = asked(&["2026-12-20", "00:00", "24:00"]);
    let why = run(dir.path(), &wider).unwrap_err().to_string();
    assert!(why.contains("2026-12-20 has its lines already"), "{why}");
    assert_eq!(super::super::read_days(&dir.path().join(FOLDER), 5), kept);
}

#[test]
fn a_kept_day_that_cannot_be_read_stops_the_build() {
    let dir = data();
    let ask = asked(&["2026-12-20", "09:00", "09:04"]);
    let path = day_path(&dir.path().join(FOLDER), ask.day);
    std::fs::create_dir(dir.path().join(FOLDER)).unwrap();
    std::fs::write(&path, b"\xff\n").unwrap();
    let why = run(dir.path(), &ask).unwrap_err().to_string();
    assert!(why.contains("kept file cannot be read"), "{why}");
    assert_eq!(std::fs::read(&path).unwrap(), b"\xff\n");
}

#[test]
fn a_day_that_cannot_be_built_says_why_and_writes_nothing() {
    let dir = data();
    let short = asked(&["2026-12-20", "09:00", "09:01"]);
    let why = run(dir.path(), &short).unwrap_err().to_string();
    assert!(why.contains("no mic was sung long enough"), "{why}");
    let other = asked(&["2026-12-19", "09:00", "10:00"]);
    let why = run(dir.path(), &other).unwrap_err().to_string();
    assert!(why.contains("lufs-2026-12-19.jsonl"), "{why}");
    std::fs::write(dir.path().join("logs/events-2026-12-20.jsonl"), "").unwrap();
    let ask = asked(&["2026-12-20", "09:00", "09:04"]);
    let why = run(dir.path(), &ask).unwrap_err().to_string();
    assert!(why.contains("names no mic"), "{why}");
    assert!(!dir.path().join(FOLDER).exists());
}

#[test]
fn copied_readings_are_read_from_their_folder() {
    let dir = data();
    let copies = tempfile::tempdir().unwrap();
    let name = "lufs-2026-12-20.jsonl";
    std::fs::rename(dir.path().join("lufs").join(name), copies.path().join(name)).unwrap();
    let folder = copies.path().to_str().unwrap();
    let ask = asked(&["2026-12-20", "09:00", "09:04", "--readings", folder]);
    assert!(run(dir.path(), &ask).is_ok());
}
