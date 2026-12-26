use fohmixer_proto::layout::{Anchor, LufsSpec};
use fohmixer_proto::review::reads::DayPart;
use fohmixer_proto::review::{ReviewEnd, ReviewSong};
use jiff::civil::Weekday;

use super::*;
use crate::day_files::ymd;
use crate::review::keep::{append, name_of};
use crate::review::times::day_named;
use crate::rules::lufs::history::HOLE;

/// Sunday 20.12.2026, 09:00:00 in Bratislava.
const NINE: u64 = 1_797_753_600_000;
const MINUTE: u64 = 60_000;
const DAY: u64 = 24 * 60 * MINUTE;

fn zone() -> TimeZone {
    TimeZone::get("Europe/Bratislava").unwrap()
}

fn recording(started_ms: u64, len_ms: u64, gaps: Option<ReviewGaps>) -> Recording {
    let file = name_of(started_ms);
    Recording {
        day: ymd(keep::day_of(&file).unwrap()),
        file,
        song: ReviewSong {
            number: 12,
            name: "First Song".into(),
            start: 64.0,
        },
        started_ms,
        len_ms,
        bytes: 1,
        gaps,
        ended: ReviewEnd::NextSong,
    }
}

fn gaps(lead_ms: u64, hole_ms: u64) -> Option<ReviewGaps> {
    Some(ReviewGaps {
        lead_ms,
        holes: 1,
        hole_ms,
        dropped: 0,
    })
}

fn folder(recordings: &[Recording]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for recording in recordings {
        append(dir.path(), recording).unwrap();
    }
    dir
}

fn starts(takes: &[Take]) -> Vec<u64> {
    takes.iter().map(|t| t.recording.started_ms).collect()
}

#[test]
fn the_days_are_the_walls_the_newest_first_each_once() {
    // 23:30 UTC on Saturday is Sunday already.
    let saturday_night = NINE - 9 * 60 * MINUTE + 30 * MINUTE;
    let all = [
        recording(NINE - 7 * DAY, 60_000, None),
        recording(NINE, 60_000, None),
        recording(saturday_night, 60_000, None),
    ];
    assert_eq!(all[2].day, "2026-12-19");
    let dir = folder(&all);
    let days = days(dir.path(), &zone()).unwrap().days;
    assert_eq!(days, ["2026-12-20", "2026-12-13"]);
    let sunday = day_named("2026-12-20").unwrap();
    let takes = of_day(dir.path(), &zone(), sunday).unwrap();
    assert_eq!(starts(&takes), [saturday_night, NINE], "by their time");
    let other = day_named("2026-12-19").unwrap();
    assert!(of_day(dir.path(), &zone(), other).unwrap().is_empty());
    let nothing = tempfile::tempdir().unwrap();
    assert!(
        super::days(nothing.path(), &zone())
            .unwrap()
            .days
            .is_empty()
    );
}

#[test]
fn a_song_with_less_than_twenty_seconds_of_sound_is_not_listed() {
    let all = [
        recording(NINE, 20_000, None),
        recording(NINE + MINUTE, 19_999, None),
        recording(NINE + 2 * MINUTE, 30_000, gaps(4_000, 6_000)),
        recording(NINE + 3 * MINUTE, 30_000, gaps(4_001, 6_000)),
        recording(NINE + 4 * MINUTE, 1_000, gaps(4_000, 0)),
    ];
    let dir = folder(&all);
    let mut foreign = recording(NINE, 60_000, None);
    foreign.file = "../secrets".into();
    append(dir.path(), &foreign).unwrap();
    let sunday = day_named("2026-12-20").unwrap();
    let takes = of_day(dir.path(), &zone(), sunday).unwrap();
    assert_eq!(starts(&takes), [NINE, NINE + 2 * MINUTE]);
}

#[test]
fn a_recording_is_found_by_its_own_name_in_the_index_alone() {
    let kept = recording(NINE, 60_000, None);
    let dir = folder(std::slice::from_ref(&kept));
    let written_now = name_of(NINE + MINUTE);
    std::fs::write(keep::path_of(dir.path(), &written_now, keep::SOUND), "x").unwrap();
    let (found, path) = find(dir.path(), &kept.file, keep::SOUND).unwrap().unwrap();
    assert_eq!(found, kept);
    assert_eq!(path, dir.path().join(format!("{}.opus", kept.file)));
    for other in [
        written_now.as_str(),
        "recordings",
        "",
        "..",
        &format!("../{}", kept.file),
        &format!("{}.opus", kept.file),
        &format!("{}/x", kept.file),
    ] {
        assert!(
            find(dir.path(), other, keep::SOUND).unwrap().is_none(),
            "{other}"
        );
    }
    // An index with a foreign name in it opens nothing either.
    let mut foreign = kept;
    foreign.file = "../secrets".into();
    append(dir.path(), &foreign).unwrap();
    assert!(
        find(dir.path(), "../secrets", keep::SOUND)
            .unwrap()
            .is_none()
    );
}

fn point(target: Option<i8>) -> LufsPoint {
    LufsPoint {
        instance: "band".into(),
        anchor: Anchor::Master,
        target: "live_set tracks 3".into(),
        spec: LufsSpec { target },
        label: "BACKING".into(),
        mic: false,
    }
}

fn takes(recordings: &[Recording]) -> Vec<Take> {
    recordings
        .iter()
        .map(|recording| Take {
            at: local(recording.started_ms, &zone()).unwrap(),
            recording: recording.clone(),
        })
        .collect()
}

#[test]
fn the_backing_tracks_level_is_the_reading_less_the_fader() {
    // Two songs of 20 s, 10 s between them; the first starts in a second.
    let two = takes(&[
        recording(NINE + 400, 20_000, None),
        recording(NINE + 30_000, 20_000, None),
    ]);
    let (from, to) = window(&two).unwrap();
    assert_eq!((from, to), (NINE as i64 + 400, NINE as i64 + 50_000));
    let mut seconds = Seconds {
        readings: vec![-200; 50],
        faders: vec![-30; 50],
    };
    // The song between them is nobody's; the second one's fader is up.
    seconds.readings[20..30].fill(0);
    seconds.faders[30..].fill(20);
    let output = |seconds: &Seconds| backing(&two, &point(None), seconds);
    assert_eq!(output(&seconds), [Some(-170), Some(-220)]);
    // An input point's reading has no fader in it.
    let input = backing(&two, &point(Some(-20)), &seconds);
    assert_eq!(input, [Some(-200), Some(-200)]);
    // Ten seconds of sound say how loud it was, nine do not.
    seconds.readings[..10].fill(-700);
    seconds.faders[30..41].fill(-700);
    seconds.faders[41] = HOLE;
    assert_eq!(output(&seconds), [Some(-170), None]);
    seconds.faders[40] = 20;
    seconds.faders[41] = 20;
    assert_eq!(output(&seconds), [Some(-170), Some(-220)]);
    assert_eq!(window(&[]), None);
}

#[test]
fn a_days_list_says_the_part_the_clock_and_what_is_missing() {
    let sunday = day_named("2026-12-20").unwrap();
    let services = [ServiceTime::new(Weekday::Sunday, 10, 0)];
    let two = takes(&[
        recording(NINE - 4 * MINUTE, 199_000, gaps(320, 0)),
        recording(NINE + 61 * MINUTE, 200_000, None),
    ]);
    let mic = |label: &str, off: Option<i8>| MicLine {
        day: "2026-12-20".into(),
        instance: "band".into(),
        target: "live_set tracks 1".into(),
        label: label.into(),
        goal: -20,
        first: 0,
        last: 0,
        secs: 0,
        level: None,
        off,
        trim: None,
        parts: Vec::new(),
    };
    let mics = vec![mic("VOX 1", Some(5)), mic("VOX 2", None)];
    let list = songs(sunday, two, &services, vec![None, Some(-170)], mics);
    assert_eq!(list.day, "2026-12-20");
    let [first, second] = &list.songs[..] else {
        panic!("two songs");
    };
    assert_eq!(first.file, name_of(NINE - 4 * MINUTE));
    assert_eq!(
        (first.part, first.clock_s),
        (DayPart::Rehearsal, 8 * 3600 + 56 * 60)
    );
    assert_eq!(
        (first.len_ms, first.gaps, first.backing),
        (199_000, gaps(320, 0), None)
    );
    assert_eq!(
        (second.part, second.clock_s),
        (DayPart::Service, 10 * 3600 + 60)
    );
    assert_eq!((second.gaps, second.backing), (None, Some(-170)));
    assert_eq!(second.song.title(), "012 First Song");
    let mics: Vec<_> = list
        .mics
        .iter()
        .map(|m| (m.label.as_str(), m.off))
        .collect();
    assert_eq!(mics, [("VOX 1", Some(5)), ("VOX 2", None)]);
}

#[test]
fn each_look_with_a_loudness_point_gets_its_own_seconds() {
    let look = |label: &str, lufs: bool| ReviewLook {
        instance: "band".into(),
        label: label.into(),
        color: None,
        home_db: None,
        reverb: false,
        lufs: lufs.then_some(LufsSpec { target: None }),
        readings: Vec::new(),
    };
    let of = |readings: &[i16]| Seconds {
        readings: readings.to_vec(),
        faders: vec![HOLE; readings.len()],
    };
    let strips = vec![
        look("VOX", true),
        look("KEYS", false),
        look("PA", true),
        look("X", true),
    ];
    let got = looks(strips, vec![of(&[-200, HOLE]), of(&[HOLE, HOLE])]);
    let readings: Vec<_> = got.iter().map(|l| l.readings.clone()).collect();
    assert_eq!(readings, [vec![Some(-200), None], vec![], vec![], vec![]]);
}
