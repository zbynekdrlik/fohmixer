use super::*;

const MIC: Mic<'static> = Mic {
    instance: "band",
    target: "live_set tracks 3",
    label: "Vox 1",
    goal: -25,
};
const DAY: &str = "2026-12-20";

fn judge() -> Judge {
    let mut judge = Judge::default();
    judge.begin(DAY);
    judge
}

/// `n` counted seconds of `reading` from second `from`.
fn sing(judge: &mut Judge, from: i64, n: i64, reading: i16) {
    for s in from..from + n {
        judge.second(&MIC, s * 1000, reading, None);
    }
}

fn verdict(judge: &Judge) -> Verdict {
    judge.verdict(MIC.instance, MIC.label)
}

#[test]
fn a_track_passes_its_input_open_and_monitored_in_or_auto_and_armed() {
    use Monitoring::{Auto, In, Off};
    for (state, arm, yes) in [
        (Some(In), None, true),
        (Some(In), Some(false), true),
        (Some(Auto), Some(true), true),
        (Some(Auto), Some(false), false),
        (Some(Auto), None, false),
        (Some(Off), Some(true), false),
        (None, Some(true), false),
    ] {
        assert_eq!(passes(state, arm, Some(false)), yes, "{state:?} {arm:?}");
        assert!(!passes(state, arm, Some(true)), "muted: {state:?} {arm:?}");
        assert!(!passes(state, arm, None), "not said: {state:?} {arm:?}");
    }
    let of: Vec<_> = (-1..=3).map(Monitoring::of).collect();
    assert_eq!(of, [None, Some(In), Some(Auto), Some(Off), None]);
}

#[test]
fn a_second_counts_while_the_set_plays_the_mic_passes_and_somebody_sings() {
    assert_eq!(counts(Some(true), true, Some(-399)), Some(-399));
    assert_eq!(counts(Some(true), true, Some(-400)), None, "not above -40");
    assert_eq!(counts(Some(true), true, None), None);
    assert_eq!(counts(Some(false), true, Some(-250)), None, "stopped");
    assert_eq!(counts(None, true, Some(-250)), None, "transport unknown");
    assert_eq!(counts(Some(true), false, Some(-250)), None, "old takes");
}

#[test]
fn a_shown_verdict_moves_only_past_three_quarters_of_a_db() {
    assert_eq!(moved(None, 43), 4);
    assert_eq!(moved(None, 45), 5, "a half goes away from zero");
    assert_eq!(moved(None, -45), -5);
    // 4 stands from 3.3 to 4.7 (tenths: 0.7 dB either way), not at 0.8.
    for (missing, next) in [(33, 4), (32, 3), (47, 4), (48, 5), (-10, -1)] {
        assert_eq!(moved(Some(4), missing), next, "{missing}");
    }
}

#[test]
fn the_hint_comes_at_3_db_and_goes_under_2() {
    for (on, off, shows) in [
        (false, 2, false),
        (false, 3, true),
        (false, -3, true),
        (true, 2, true),
        (true, -2, true),
        (true, 1, false),
        (true, 0, false),
    ] {
        assert_eq!(hinted(on, off), shows, "{on} {off}");
    }
}

#[test]
fn a_verdict_takes_two_minutes_of_singing() {
    let mut judge = judge();
    assert_eq!(verdict(&judge), Verdict::default());
    sing(&mut judge, 10, 119, -293);
    assert_eq!(
        verdict(&judge),
        Verdict {
            level: None,
            off: None,
            hint: None,
            secs: 119,
            first: Some(10_000),
        }
    );
    assert!(judge.lines().is_empty());
    sing(&mut judge, 129, 1, -293);
    assert_eq!(
        verdict(&judge),
        Verdict {
            level: Some(-293),
            off: Some(4),
            hint: Some(4),
            secs: 120,
            first: Some(10_000),
        }
    );
    // Another mic knows nothing of it.
    assert_eq!(judge.verdict("band", "Vox 2"), Verdict::default());
    assert_eq!(judge.verdict("mbc", "Vox 1"), Verdict::default());
}

#[test]
fn a_mic_is_its_live_set_and_its_label() {
    let mut judge = judge();
    let other = Mic {
        label: "Vox 2",
        ..MIC
    };
    let elsewhere = Mic {
        instance: "master",
        ..MIC
    };
    sing(&mut judge, 0, 200, -290);
    judge.second(&other, 200_000, -250, None);
    judge.second(&elsewhere, 201_000, -250, None);
    let secs: Vec<_> = judge
        .mics
        .iter()
        .map(|m| (m.instance.as_str(), m.label.as_str(), m.parts.len()))
        .collect();
    assert_eq!(
        secs,
        [
            ("band", "Vox 1", 1),
            ("band", "Vox 2", 1),
            ("master", "Vox 1", 1),
        ]
    );
}

#[test]
fn the_verdict_is_the_gated_loudness_not_the_mean() {
    let mut judge = judge();
    sing(&mut judge, 0, 200, -280);
    // Breaths between the lines: more than 10 LU under, they fall out.
    sing(&mut judge, 200, 60, -395);
    assert_eq!(verdict(&judge).level, Some(-280));
}

#[test]
fn the_hint_stays_while_the_mic_comes_nearer_and_goes_when_it_fits() {
    let mut judge = judge();
    sing(&mut judge, 0, 120, -280);
    assert_eq!(verdict(&judge).hint, Some(3));
    // Louder from here: 2 dB off still shows, under it not.
    let mut seen = Vec::new();
    for s in 120..2000 {
        judge.second(&MIC, s * 1000, -250, None);
        let v = verdict(&judge);
        if seen.last() != Some(&(v.off, v.hint)) {
            seen.push((v.off, v.hint));
        }
    }
    assert_eq!(
        seen,
        [
            (Some(3), Some(3)),
            (Some(2), Some(2)),
            (Some(1), None),
            (Some(0), None),
        ]
    );
}

#[test]
fn a_turned_trim_starts_the_verdict_anew_and_the_day_keeps_both_parts() {
    let mut judge = judge();
    judge.trim(&MIC, Some(-40));
    sing(&mut judge, 0, 300, -293);
    judge.trim(&MIC, Some(0));
    let v = verdict(&judge);
    assert_eq!((v.off, v.hint, v.secs), (None, None, 0));
    assert_eq!(v.first, Some(0), "the day goes on");
    sing(&mut judge, 400, 60, -253);
    // Too short for a verdict: the day's stays the one of the old trim.
    let line = &judge.lines()[0];
    assert_eq!(
        (line.level, line.off, line.trim),
        (Some(-293), Some(4), Some(-40))
    );
    assert_eq!((line.first, line.last, line.secs), (0, 459_000, 360));
    assert_eq!(line.parts.len(), 2);
    assert_eq!(line.parts[1].off, None);
    sing(&mut judge, 460, 60, -253);
    let line = &judge.lines()[0];
    assert_eq!(
        (line.level, line.off, line.trim),
        (Some(-253), Some(0), Some(0))
    );
    assert_eq!(line.parts[0].trim, Some(-40));
    assert_eq!((line.parts[0].first, line.parts[0].last), (0, 299_000));
    assert_eq!(
        (line.parts[1].first, line.parts[1].last),
        (400_000, 519_000)
    );
}

#[test]
fn another_microphone_starts_the_verdict_anew_as_a_turned_trim_does() {
    let mut judge = judge();
    judge.trim(&MIC, Some(-40));
    judge.input(&MIC, Some("4"));
    sing(&mut judge, 0, 300, -293);
    judge.input(&MIC, Some("6"));
    assert_eq!(verdict(&judge).off, None);
    sing(&mut judge, 300, 60, -253);
    let line = &judge.lines()[0];
    assert_eq!(
        (line.input.as_deref(), line.level),
        (Some("4"), Some(-293)),
        "the newest part with a verdict"
    );
    sing(&mut judge, 360, 60, -253);
    // Live went: the microphone it had stands.
    judge.input(&MIC, None);
    sing(&mut judge, 420, 10, -253);
    let line = &judge.lines()[0];
    assert_eq!((line.input.as_deref(), line.level), (Some("6"), Some(-253)));
    let inputs: Vec<_> = line.parts.iter().map(|p| p.input.as_deref()).collect();
    assert_eq!(inputs, [Some("4"), Some("6")]);
    // The old one back at once: nothing of it goes to the other's part.
    judge.input(&MIC, Some("4"));
    sing(&mut judge, 430, 10, -293);
    assert_eq!(judge.lines()[0].parts.len(), 3);
}

#[test]
fn a_microphone_heard_late_belongs_to_the_part_that_runs() {
    let mut judge = judge();
    sing(&mut judge, 0, 100, -293);
    judge.input(&MIC, Some("4"));
    sing(&mut judge, 100, 100, -293);
    let line = &judge.lines()[0];
    assert_eq!(line.parts.len(), 1);
    assert_eq!((line.input.as_deref(), line.secs), (Some("4"), 200));
}

#[test]
fn a_kept_day_says_what_its_level_misses_not_the_number_shown_last() {
    // The shown number stands still within 0.75 dB; beside a kept level of
    // -29.4 a "5" would read as a mistake.
    let mut judge = judge();
    sing(&mut judge, 0, 200, -296);
    assert_eq!(verdict(&judge).off, Some(5));
    let mut s = 200;
    while verdict(&judge).level != Some(-294) {
        judge.second(&MIC, s * 1000, -290, None);
        s += 1;
    }
    assert_eq!(verdict(&judge).off, Some(5), "4.4 is within 0.75 of 5");
    let line = &judge.lines()[0];
    assert_eq!((line.level, line.off), (Some(-294), Some(4)));
    assert_eq!(line.parts[0].off, Some(4));
}

#[test]
fn a_part_of_a_few_seconds_is_let_go() {
    let mut judge = judge();
    judge.trim(&MIC, Some(-40));
    sing(&mut judge, 0, 150, -293);
    judge.trim(&MIC, Some(-30));
    sing(&mut judge, 150, 9, -283);
    judge.trim(&MIC, Some(-20));
    sing(&mut judge, 159, 10, -273);
    let trims =
        |judge: &Judge| -> Vec<_> { judge.lines()[0].parts.iter().map(|p| p.trim).collect() };
    assert_eq!(trims(&judge), [Some(-40), Some(-20)], "9 s are no part");
    judge.trim(&MIC, Some(-10));
    sing(&mut judge, 169, 1, -263);
    assert_eq!(trims(&judge), [Some(-40), Some(-20), Some(-10)], "10 s are");
    // Turned back at once: the part before it goes on.
    judge.trim(&MIC, Some(-20));
    sing(&mut judge, 170, 5, -273);
    let line = &judge.lines()[0];
    assert_eq!(trims(&judge), [Some(-40), Some(-20)]);
    assert_eq!(line.parts[1].secs, 15);
}

#[test]
fn a_trim_heard_late_belongs_to_the_part_that_runs() {
    let mut judge = judge();
    judge.trim(&MIC, None);
    sing(&mut judge, 0, 100, -293);
    judge.trim(&MIC, Some(-40));
    sing(&mut judge, 100, 100, -293);
    // Live went: the trim it had stands.
    judge.trim(&MIC, None);
    sing(&mut judge, 200, 10, -293);
    let line = &judge.lines()[0];
    assert_eq!(line.parts.len(), 1);
    assert_eq!((line.trim, line.secs), (Some(-40), 210));
}

#[test]
fn a_line_lists_the_songs_it_was_sung_in() {
    let mut judge = judge();
    for s in 0..130 {
        judge.second(&MIC, s * 1000, -290, Some((7, "Morning Light")));
    }
    for s in 130..140 {
        judge.second(&MIC, s * 1000, -260, Some((9, "Still")));
    }
    for s in 140..149 {
        judge.second(&MIC, s * 1000, -260, Some((11, "Passed by")));
    }
    judge.second(&MIC, 149_000, -260, None);
    let songs = &judge.lines()[0].parts[0].songs;
    let read: Vec<_> = songs
        .iter()
        .map(|s| (s.n, s.name.as_str(), s.secs, s.level))
        .collect();
    assert_eq!(
        read,
        [(7, "Morning Light", 130, -290), (9, "Still", 10, -260)]
    );
}

#[test]
fn a_new_day_starts_empty_and_the_same_one_goes_on() {
    let mut judge = judge();
    sing(&mut judge, 0, 130, -293);
    judge.begin(DAY);
    assert_eq!(verdict(&judge).off, Some(4));
    judge.begin("2026-12-21");
    assert_eq!(verdict(&judge), Verdict::default());
    assert!(judge.lines().is_empty());
    assert_eq!(judge.day(), "2026-12-21");
}

#[test]
fn a_restarted_hub_reads_the_day_back_and_goes_on() {
    let mut judge = judge();
    judge.trim(&MIC, Some(-40));
    for s in 0..100 {
        judge.second(&MIC, s * 1000, -293, Some((7, "Morning Light")));
    }
    let text = serde_json::to_string(&judge).unwrap();
    let mut again: Judge = serde_json::from_str(&text).unwrap();
    assert_eq!(again, judge);
    sing(&mut again, 200, 20, -293);
    assert_eq!(verdict(&again).off, Some(4));
}

#[test]
fn a_moved_track_and_a_new_target_keep_the_mics_day() {
    let mut judge = judge();
    sing(&mut judge, 0, 120, -293);
    let moved = Mic {
        instance: MIC.instance,
        target: "live_set tracks 4",
        label: MIC.label,
        goal: -28,
    };
    judge.second(&moved, 120_000, -293, None);
    let lines = judge.lines();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].target, "live_set tracks 4");
    assert_eq!(
        (lines[0].goal, lines[0].off, lines[0].secs),
        (-28, Some(1), 121)
    );
}
