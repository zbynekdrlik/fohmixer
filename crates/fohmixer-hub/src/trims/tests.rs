use fohmixer_proto::trim::ChangeBy;

use super::*;
use crate::rules::lufs::known::TrimId;

pub(super) fn mic_line(day: &str, label: &str, level: i16) -> MicLine {
    MicLine {
        day: day.to_string(),
        instance: "band".to_string(),
        target: "live_set tracks 3".to_string(),
        label: label.to_string(),
        goal: -25,
        first: 1000,
        last: 2000,
        secs: 600,
        level: Some(level),
        off: Some(4),
        trim: Some(-40),
        input: None,
        parts: Vec::new(),
    }
}

fn change(ms: i64, new: i16) -> TrimChange {
    TrimChange {
        ms,
        instance: "band".to_string(),
        label: "Vox 1".to_string(),
        device: "Trim IN 1".to_string(),
        old: -40,
        new,
        by: ChangeBy::Page,
    }
}

fn date(text: &str) -> UtcDate {
    day_files::parse_ymd(text).unwrap()
}

/// 2026-12-20, 10:00 UTC.
const SUNDAY: i64 = 1_797_760_800_000;

#[test]
fn a_mics_line_takes_the_place_of_its_older_one_and_the_rest_stays() {
    let old = |line| format!("{}\n", text_of(&line));
    let mut other = mic_line("2026-12-20", "Vox 1", -280);
    other.instance = "mbc".to_string();
    let text = [
        old(KeptLine::Mic(mic_line("2026-12-20", "Vox 1", -290))),
        old(KeptLine::Mic(other.clone())),
        old(KeptLine::Change(change(5, 0))),
        "\n{\"kind\":\"later\",\"x\":1}\n".to_string(),
        old(KeptLine::Mic(mic_line("2026-12-20", "Vox 2", -300))),
    ]
    .concat();
    let new = KeptLine::Mic(mic_line("2026-12-20", "Vox 1", -285));
    let merged = merged(&text, vec![new.clone()]);
    assert_eq!(
        kept_lines(&merged),
        [
            KeptLine::Mic(other),
            KeptLine::Change(change(5, 0)),
            KeptLine::Mic(mic_line("2026-12-20", "Vox 2", -300)),
            new,
        ]
    );
    // A newer hub's line is kept as it is.
    assert!(merged.contains("{\"kind\":\"later\",\"x\":1}\n"));
    assert_eq!(merged.lines().count(), 5);
}

#[test]
fn a_change_never_takes_a_line_away() {
    let text = format!("{}\n", text_of(&KeptLine::Change(change(5, 0))));
    let merged = merged(&text, vec![KeptLine::Change(change(5, 0))]);
    assert_eq!(merged.lines().count(), 2);
}

#[test]
fn the_newest_days_with_a_line_are_read_and_the_changes_since() {
    let dir = tempfile::tempdir().unwrap();
    let day = |text: &str, lines| put(dir.path(), date(text), lines).unwrap();
    for (text, level) in [
        ("2026-12-13", -290),
        ("2026-12-17", -291),
        ("2026-12-20", -292),
    ] {
        day(text, vec![KeptLine::Mic(mic_line(text, "Vox 1", level))]);
    }
    day("2026-12-18", vec![KeptLine::Change(change(18, 0))]);
    day("2026-12-13", vec![KeptLine::Change(change(13, -10))]);
    day("2026-12-20", vec![KeptLine::Change(change(20, 10))]);
    std::fs::write(dir.path().join("today.json"), "{}").unwrap();
    let read = |days| {
        let read = read_days(dir.path(), days);
        (
            read.lines
                .iter()
                .filter_map(|l| l.level)
                .collect::<Vec<_>>(),
            read.changes.iter().map(|c| c.ms).collect::<Vec<_>>(),
        )
    };
    assert_eq!(read(2), (vec![-292, -291], vec![18, 20]));
    assert_eq!(read(9), (vec![-292, -291, -290], vec![13, 18, 20]));
    assert_eq!(read(0), (vec![], vec![]));
    let none = read_days(&dir.path().join("none"), 3);
    assert_eq!(none, TrimDays::default());
}

#[test]
fn a_days_mics_are_its_lines_alone() {
    let dir = tempfile::tempdir().unwrap();
    let store = TrimStore::start(dir.path()).unwrap();
    let sunday = "2026-12-20";
    let line = |label: &str| mic_line(sunday, label, -290);
    store.write(Job::Change(change(SUNDAY, 0)));
    store.write(Job::Lines {
        day: date(sunday),
        lines: vec![line("Vox 1"), line("Vox 2")],
    });
    // The writes asked before are in it.
    assert_eq!(store.of_day(date(sunday)), [line("Vox 1"), line("Vox 2")]);
    assert_eq!(store.of_day(date("2026-12-19")), []);
}

#[test]
fn the_thread_writes_in_order_and_the_files_read_back() {
    let dir = tempfile::tempdir().unwrap();
    let store = TrimStore::start(dir.path()).unwrap();
    assert_eq!(store.today(), Judge::default());
    assert_eq!(store.known(), KnownTrims::default());
    let mut judge = Judge::default();
    judge.begin("2026-12-20");
    let mut known = KnownTrims::default();
    let id = TrimId {
        instance: "band",
        label: "Vox 1",
        device: "Trim IN 1",
    };
    known.opened(&id, -40, 1);
    store.write(Job::Lines {
        day: date("2026-12-20"),
        lines: vec![mic_line("2026-12-20", "Vox 1", -290)],
    });
    store.write(Job::Change(change(SUNDAY, 0)));
    store.write(Job::File {
        name: TODAY,
        text: serde_json::to_string(&judge).unwrap(),
    });
    store.write(Job::File {
        name: KNOWN,
        text: serde_json::to_string(&known).unwrap(),
    });
    // Everything asked before a read of the days is in them.
    let days = store.days(3);
    assert_eq!(days.lines, [mic_line("2026-12-20", "Vox 1", -290)]);
    assert_eq!(days.changes, [change(SUNDAY, 0)]);
    assert_eq!((store.today(), store.known()), (judge, known));
    for n in 1..50 {
        store.write(Job::Change(change(SUNDAY + n, 0)));
        assert_eq!(store.days(3).changes.len() as i64, n + 1);
    }
}

#[test]
fn a_file_that_does_not_parse_begins_anew() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join(FOLDER)).unwrap();
    std::fs::write(dir.path().join(FOLDER).join(TODAY), "{torn").unwrap();
    let (store, _rx) = TrimStore::channel(dir.path());
    assert_eq!(store.today(), Judge::default());
    // No folder at all: nothing kept, nothing written.
    let off = TrimStore::default();
    off.write(Job::Change(change(1, 0)));
    assert_eq!(off.days(3), TrimDays::default());
}

#[test]
fn a_day_that_cannot_be_read_is_never_written_over() {
    let dir = tempfile::tempdir().unwrap();
    let day = date("2026-12-20");
    let lines = || vec![KeptLine::Change(change(1, 0))];
    put(dir.path(), day, lines()).unwrap();
    let path = day_path(dir.path(), day);
    assert_eq!(
        kept_lines(&std::fs::read_to_string(&path).unwrap()),
        lines()
    );
    // Not a text: what it held stays for a person to look at.
    std::fs::write(&path, [0xff, 0xfe]).unwrap();
    let error = put(dir.path(), day, lines()).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
    assert_eq!(std::fs::read(&path).unwrap(), [0xff, 0xfe]);
}
