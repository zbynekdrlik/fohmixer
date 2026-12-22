use std::collections::BTreeSet;

use super::song::tests::songs;
use super::*;

fn slots(slots: &[u32]) -> BTreeSet<u32> {
    slots.iter().copied().collect()
}

fn read(playing: i64, empty: Option<&[u32]>) -> Checked {
    Checked {
        input: Ok(()),
        playing: Some(playing),
        empty: empty.map(slots),
    }
}

/// Two helper tracks (184 and 185), read and armed, slots 0 to 3 empty; the
/// switch on, arrangement record off, 120 bpm; Live stands at 100.
fn ready() -> Takes {
    let mut takes = Takes::new(&[
        ("Vox 1".into(), "Vox 1 REC take".into()),
        ("Vox 2".into(), "Vox 2 REC take".into()),
    ]);
    takes.set_tracks(vec![Ok(184), Ok(185)], Ok(()));
    takes.set_switch(Ok(false));
    takes.set_record_mode(Some(false));
    takes.set_tempo(Some(120.0));
    takes.set_songs(songs());
    takes.set_arm(0, Ok(true));
    takes.set_arm(1, Ok(true));
    let all = [0, 1, 2, 3];
    takes.checked(Ok(vec![read(-2, Some(&all)), read(-2, Some(&all))]));
    takes.transport(Some(false), 0.0);
    takes.position(Some(100.0), 0.0);
    takes
}

/// The same, playing since 1000 ms: run 1 fired in both slots 0.
fn playing() -> Takes {
    let mut takes = ready();
    assert_eq!(fires(&takes.transport(Some(true), 1000.0)).len(), 1);
    takes
}

/// The run and the (track, slot) pairs of every fire.
fn fires(acts: &[Act]) -> Vec<(u64, Vec<(u32, u32)>)> {
    acts.iter()
        .filter_map(|act| match act {
            Act::Fire { run, shots } => {
                Some((*run, shots.iter().map(|s| (s.track, s.slot)).collect()))
            }
            _ => None,
        })
        .collect()
}

fn stops(acts: &[Act]) -> Vec<Vec<u32>> {
    acts.iter()
        .filter_map(|act| match act {
            Act::Stop { tracks } => Some(tracks.clone()),
            _ => None,
        })
        .collect()
}

fn names(acts: &[Act]) -> Vec<(u32, u32, String)> {
    acts.iter()
        .filter_map(|act| match act {
            Act::Name { track, slot, name } => Some((*track, *slot, name.clone())),
            _ => None,
        })
        .collect()
}

/// The record of `step`, if one is among the acts, and whether it warns.
fn logged(acts: &[Act], step: &str) -> Option<(Value, bool)> {
    acts.iter().find_map(|act| match act {
        Act::Log { fields, warn } if fields["step"] == step => Some((fields.clone(), *warn)),
        _ => None,
    })
}

fn why(acts: &[Act], step: &str) -> String {
    let (fields, _) = logged(acts, step).unwrap_or_else(|| panic!("no {step} in {acts:?}"));
    fields["why"].as_str().unwrap_or_default().to_string()
}

fn look_after(acts: &[Act]) -> Option<u64> {
    let mut looks = acts.iter().filter_map(|act| match act {
        Act::Look { after_ms, .. } => Some(*after_ms),
        _ => None,
    });
    let first = looks.next();
    assert_eq!(looks.next(), None, "one chain of looks");
    first
}

fn recording(time: f64, start: f64) -> Seen {
    Seen {
        time: Some(time),
        position: Some(time - start),
        recording: Some(true),
        playing: Some(true),
    }
}

const NOTHING: Seen = Seen {
    time: Some(101.0),
    position: None,
    recording: None,
    playing: None,
};

/// A look of `run` at a playing Live, each slot as `seen`.
fn look(takes: &mut Takes, run: u64, seen: &[Seen]) -> Vec<Act> {
    let shots = takes.looks(run);
    let epoch = takes.epoch();
    takes.looked(run, epoch, &shots, Some(true), Some(true), seen)
}

/// Both takes measured at 100.25 and 100.5.
fn measured(takes: &mut Takes) -> Vec<Act> {
    let mut acts = Vec::new();
    for i in 0..MEASURES {
        let time = 101.0 + i as f64 * 0.25;
        acts = look(takes, 1, &[recording(time, 100.25), recording(time, 100.5)]);
    }
    acts
}

// --- what is compared ---

#[test]
fn the_spread_is_the_widest_distance() {
    assert_eq!(spread(&[]), 0.0);
    assert_eq!(spread(&[3.0]), 0.0);
    assert_eq!(spread(&[3.0, 1.5, 2.0]), 1.5);
}

#[test]
fn an_input_is_its_type_and_its_channel() {
    assert_eq!(same_input(("Ext. In", "3"), ("Ext. In", "3")), Ok(()));
    assert_eq!(
        same_input(("Ext. In", "4"), ("Ext. In", "3")),
        Err("its input Ext. In 4 is not the vocal track's Ext. In 3".into())
    );
    assert!(same_input(("No Input", "3"), ("Ext. In", "3")).is_err());
}

#[test]
fn a_track_is_found_by_its_one_exact_name() {
    let names = ["Vox 1", "Vox 1 REC take", "Vox 2", "Vox 2"].map(|n| Some(n.to_string()));
    assert_eq!(find_track(&names, "Vox 1"), Ok(0));
    assert_eq!(find_track(&names, "Vox 1 REC take"), Ok(1));
    assert_eq!(
        find_track(&names, "Vox 2"),
        Err("two tracks are named \"Vox 2\"".into())
    );
    assert_eq!(
        find_track(&names, "vox 1"),
        Err("no track is named \"vox 1\"".into())
    );
    assert_eq!(find_track(&[None, names[0].clone()], "Vox 1"), Ok(1));
}

// --- the start ---

#[test]
fn a_play_start_in_a_song_fires_the_first_empty_slot_of_each_helper() {
    let mut takes = ready();
    let acts = takes.transport(Some(true), 1000.0);
    assert_eq!(fires(&acts), vec![(1, vec![(184, 0), (185, 0)])]);
    assert!(matches!(acts[0], Act::Fire { .. }), "the fire goes first");
    assert!(stops(&acts).is_empty());
    let (fields, warn) = logged(&acts, "fire").unwrap();
    assert!(!warn);
    assert_eq!(fields["song"], "001 One");
    assert_eq!(fields["pos"], 100.0);
    assert_eq!(
        fields["slots"],
        json!([{"track": "Vox 1 REC take", "slot": 0}, {"track": "Vox 2 REC take", "slot": 0}])
    );
    assert_eq!(takes.status("band").phase, TakesPhase::Recording);
    assert_eq!(takes.status("band").song.as_deref(), Some("001 One"));
    // The song goes on: nothing more is fired.
    assert!(takes.position(Some(101.0), 1500.0).is_empty());
}

#[test]
fn a_start_a_few_beats_before_the_song_is_one_take_through_its_start() {
    let mut takes = ready();
    takes.position(Some(194.0), 500.0);
    let acts = takes.transport(Some(true), 1000.0);
    assert_eq!(fires(&acts).len(), 1);
    assert_eq!(logged(&acts, "fire").unwrap().0["song"], "002 Two");
    for beat in 1..12 {
        let at = 1000.0 + f64::from(beat) * 500.0;
        assert!(takes.position(Some(194.0 + f64::from(beat)), at).is_empty());
    }
}

#[test]
fn a_start_outside_every_song_waits_for_the_song() {
    let mut takes = ready();
    takes.position(Some(390.0), 500.0);
    let acts = takes.transport(Some(true), 1000.0);
    assert!(fires(&acts).is_empty());
    assert_eq!(why(&acts, "idle"), "no song at the playhead");
    assert_eq!(
        takes.status("band").why.as_deref(),
        Some("no song at the playhead")
    );
    assert!(takes.position(Some(391.0), 1500.0).is_empty(), "said once");
    let acts = takes.position(Some(392.0), 2000.0);
    assert_eq!(fires(&acts).len(), 1);
    assert_eq!(takes.status("band").why, None);
}

#[test]
fn it_fires_only_while_live_plays_with_the_switch_on_and_arrangement_record_off() {
    let mut takes = ready();
    assert!(
        fires(&takes.position(Some(101.0), 500.0)).is_empty(),
        "Live stands"
    );
    let mut off = ready();
    off.set_switch(Ok(true));
    let acts = off.transport(Some(true), 1000.0);
    assert!(fires(&acts).is_empty());
    assert_eq!(why(&acts, "idle"), "the switch track is muted");
    // Unmuted in the song: the takes begin there, and the tracks are read.
    let acts = off.set_switch(Ok(false));
    assert_eq!(off.slots_due(), [true; 2]);
    assert_eq!(fires(&acts).len(), 1);
    assert!(acts.contains(&Act::Check { after_ms: 0 }));

    let mut record = ready();
    record.set_record_mode(Some(true));
    let acts = record.transport(Some(true), 1000.0);
    assert!(fires(&acts).is_empty());
    assert_eq!(why(&acts, "idle"), "arrangement record is on");
    assert_eq!(fires(&record.set_record_mode(Some(false))).len(), 1);
}

#[test]
fn an_input_not_known_yet_is_waited_for() {
    let mut takes = Takes::new(&[("Vox 1".into(), "Vox 1 REC take".into())]);
    assert_eq!(takes.slots_due(), [false], "it has no track yet");
    takes.position(Some(100.0), 0.0);
    let expect = |acts: &[Act], what: &str| {
        assert!(fires(acts).is_empty());
        assert_eq!(why(acts, "idle"), what);
    };
    expect(
        &takes.transport(Some(true), 0.0),
        "the switch track's mute is not known yet",
    );
    expect(
        &takes.set_tracks(vec![Ok(7)], Err("no track is named X".into())),
        "the switch track: no track is named X",
    );
    assert_eq!(takes.slots_due(), [true], "no slots were read");
    takes.transport(Some(false), 0.0);
    assert_eq!(takes.slots_due(), [true], "still none");
    takes.transport(Some(true), 0.0);
    expect(
        &takes.set_switch(Ok(false)),
        "the record button is not known yet",
    );
    expect(
        &takes.set_record_mode(Some(false)),
        "the song map is not read yet",
    );
    expect(
        &takes.set_songs(songs()),
        "the helper tracks are not read yet",
    );
    assert!(
        takes.set_arm(0, Ok(true)).is_empty(),
        "its input is not read"
    );
    let acts = takes.checked(Ok(vec![read(-2, Some(&[5]))]));
    assert_eq!(fires(&acts), vec![(1, vec![(7, 5)])]);
    assert_eq!(takes.slots_due(), [false]);
}

// --- refusals ---

/// What makes a helper track unfit.
type Spoil = fn(&mut Takes);

#[test]
fn a_track_that_cannot_record_is_refused_aloud_and_the_other_records() {
    let cases: [(Spoil, &str); 4] = [
        (|t| drop(t.set_arm(0, Ok(false))), "not armed"),
        (
            |t| drop(t.set_arm(0, Err("no listener".into()))),
            "no listener",
        ),
        (
            |t| {
                drop(t.checked(Ok(vec![read(-2, Some(&[])), read(-2, Some(&[2]))])));
            },
            "no empty slot",
        ),
        (
            |t| {
                let mut other = read(-2, None);
                other.input = Err("its input differs".into());
                drop(t.checked(Ok(vec![other, read(-2, None)])));
            },
            "its input differs",
        ),
    ];
    for (spoil, want) in cases {
        let mut takes = ready();
        spoil(&mut takes);
        assert_eq!(
            takes.status("band").tracks[0].problem.as_deref(),
            Some(want)
        );
        let acts = takes.transport(Some(true), 1000.0);
        let shots = &fires(&acts)[0].1;
        assert_eq!(shots.len(), 1);
        assert_eq!(shots[0].0, 185);
        assert!(stops(&acts).is_empty(), "nothing of it ran");
        let (fields, warn) = logged(&acts, "fire").unwrap();
        assert!(warn, "a refusal is a warning");
        assert_eq!(
            fields["refused"],
            json!([{"track": "Vox 1 REC take", "why": want}])
        );
        let status = takes.status("band");
        assert_eq!(status.tracks[0].problem.as_deref(), Some(want));
        assert_eq!(status.tracks[1].problem, None);
        assert_eq!(status.tracks[1].slot, Some(shots[0].1));
    }
}

#[test]
fn a_missing_helper_track_is_named_and_with_none_left_nothing_fires() {
    let mut takes = ready();
    let missing = || Err("no track of that name".to_string());
    takes.set_tracks(vec![missing(), missing()], Ok(()));
    let acts = takes.transport(Some(true), 1000.0);
    assert!(fires(&acts).is_empty());
    assert_eq!(
        why(&acts, "idle"),
        "no helper track can record: Vox 1 REC take: no track of that name; \
         Vox 2 REC take: no track of that name"
    );
    assert!(
        takes.position(Some(101.0), 1500.0).is_empty(),
        "said once a start"
    );
}

#[test]
fn the_check_says_what_is_wrong_before_the_first_song_only_with_the_switch_on() {
    let mut takes = ready();
    takes.set_arm(1, Ok(false));
    let acts = takes.checked(Ok(vec![read(-2, None), read(-2, None)]));
    let (fields, warn) = logged(&acts, "checked").unwrap();
    assert!(warn);
    assert_eq!(fields["problems"], "Vox 2 REC take: not armed");
    assert_eq!(fields["empty"], json!([4, 4]));
    takes.set_switch(Ok(true));
    let acts = takes.checked(Ok(vec![read(-2, None), read(-2, None)]));
    assert!(!logged(&acts, "checked").unwrap().1);
    takes.set_arm(1, Ok(true));
    takes.set_switch(Ok(false));
    let acts = takes.checked(Ok(vec![read(-2, None), read(-2, None)]));
    assert!(!logged(&acts, "checked").unwrap().1);
}

#[test]
fn a_failed_check_refuses_every_track_with_its_words() {
    let mut takes = ready();
    let acts = takes.checked(Err("instance offline".into()));
    assert!(logged(&acts, "checked").unwrap().1);
    let acts = takes.transport(Some(true), 1000.0);
    assert!(why(&acts, "idle").contains("not read: instance offline"));
}

#[test]
fn a_slot_that_holds_a_clip_is_passed_over() {
    let mut takes = playing();
    let shots = takes.looks(1);
    let acts = takes.fired(1, &shots, Some(true), &[Ok(true), Ok(false)], 9, 1500.0);
    assert_eq!(fires(&acts), vec![(1, vec![(184, 1)])]);
    assert!(logged(&acts, "filled").unwrap().1);
    assert_eq!(look_after(&acts), None, "the second fire's answer looks");
    assert_eq!(
        takes.slots_due(),
        [true, false],
        "its slots known are wrong"
    );
    let shots = vec![takes.looks(1)[0]];
    let acts = takes.fired(1, &shots, Some(true), &[Ok(true)], 9, 1500.0);
    assert_eq!(fires(&acts), vec![(1, vec![(184, 2)])]);
    // The third one filled: given up, and nothing plays on.
    let shots = vec![takes.looks(1)[0]];
    let acts = takes.fired(1, &shots, Some(true), &[Ok(true)], 9, 1500.0);
    assert!(fires(&acts).is_empty());
    assert_eq!(stops(&acts), vec![vec![184]]);
    assert!(logged(&acts, "refused").unwrap().1);
    assert_eq!(
        takes.status("band").tracks[0].problem.as_deref(),
        Some("its slots held clips")
    );
    assert_eq!(takes.looks(1).len(), 1, "the other goes on");
    assert_eq!(look_after(&acts), Some(LOOK_MS));
}

#[test]
fn a_filled_slot_with_no_other_empty_ends_there() {
    let mut takes = ready();
    takes.checked(Ok(vec![read(-2, Some(&[3])), read(-2, Some(&[0]))]));
    takes.transport(Some(true), 1000.0);
    let shots = takes.looks(1);
    let acts = takes.fired(1, &shots, Some(true), &[Ok(true), Ok(false)], 9, 1500.0);
    assert!(fires(&acts).is_empty());
    assert_eq!(stops(&acts), vec![vec![184]]);
}

#[test]
fn a_fire_live_refuses_is_said_and_one_with_no_answer_is_looked_at() {
    let mut takes = playing();
    let shots = takes.looks(1);
    let acts = takes.fired(
        1,
        &shots,
        Some(true),
        &[Err("live error: no".into()), Ok(false)],
        9,
        1500.0,
    );
    let (fields, warn) = logged(&acts, "refused").unwrap();
    assert!(warn);
    assert_eq!(
        fields["tracks"],
        json!([{"track": "Vox 1 REC take", "slot": 0, "why": "live error: no"}])
    );
    assert_eq!(stops(&acts), vec![vec![184]]);
    assert_eq!(logged(&acts, "fired").unwrap().0["ms"], 9);

    let mut takes = playing();
    let acts = takes.fire_failed(1, "no result within 3 s");
    assert_eq!(why(&acts, "refused"), "no result within 3 s");
    assert_eq!(look_after(&acts), Some(LOOK_MS));
    assert_eq!(takes.looks(1).len(), 2);
    assert!(takes.fire_failed(2, "late").is_empty(), "no such run");
    takes.transport(Some(false), 2000.0);
    assert!(takes.fire_failed(1, "late").is_empty(), "the run ended");
}

// --- the start of a take ---

#[test]
fn a_takes_start_is_the_median_of_its_reads_and_names_it() {
    let mut takes = playing();
    let shots = takes.looks(1);
    let acts = takes.fired(1, &shots, Some(true), &[Ok(false), Ok(false)], 9, 1500.0);
    assert_eq!(look_after(&acts), Some(LOOK_MS));
    let acts = look(&mut takes, 1, &[recording(101.0, 100.25), NOTHING]);
    assert!(names(&acts).is_empty());
    assert_eq!(look_after(&acts), Some(LOOK_MS));
    assert!(takes.status("band").tracks[0].recording);
    assert!(!takes.status("band").tracks[1].recording);

    let mut takes = playing();
    let acts = measured(&mut takes);
    assert_eq!(
        names(&acts),
        vec![
            (184, 0, "001 One @100.25".to_string()),
            (185, 0, "001 One @100.5".to_string())
        ]
    );
    let (fields, warn) = logged(&acts, "measured").unwrap();
    assert!(!warn);
    assert_eq!(fields["start"], 100.25);
    assert_eq!(fields["sure"], true);
    assert_eq!(fields["after_play"], 0.25);
    assert_eq!(fields["into_song"], 0.25);
    assert_eq!(look_after(&acts), Some(WATCH_MS), "watched from now on");
}

#[test]
fn what_is_missing_counts_from_the_play_and_from_the_songs_start() {
    let mut takes = ready();
    takes.position(Some(196.0), 500.0);
    takes.transport(Some(true), 1000.0);
    let mut acts = Vec::new();
    for _ in 0..MEASURES {
        acts = look(&mut takes, 1, &[recording(198.0, 196.25), NOTHING]);
    }
    let (fields, _) = logged(&acts, "measured").unwrap();
    assert_eq!(fields["after_play"], 0.25);
    assert_eq!(fields["into_song"], -3.75, "it began before the song");
}

#[test]
fn a_start_whose_reads_spread_is_unsure() {
    for (off, sure) in [(0.5e-4, true), (2e-4, false)] {
        let mut takes = playing();
        let mut acts = Vec::new();
        for i in 0..MEASURES {
            let start = 100.25 + if i == 0 { off } else { 0.0 };
            acts = look(&mut takes, 1, &[recording(101.0, start), NOTHING]);
        }
        let (fields, warn) = logged(&acts, "measured").unwrap();
        assert_eq!((fields["sure"] == true, warn), (sure, !sure));
        assert_eq!(names(&acts)[0].2.ends_with(" unsure"), !sure);
        assert!(
            names(&acts)[0].2.starts_with("001 One @100.25"),
            "the median"
        );
    }
}

#[test]
fn a_start_exactly_at_the_bound_is_sure() {
    let mut takes = playing();
    let at = |time: f64| Seen {
        time: Some(time),
        position: Some(0.0),
        recording: Some(true),
        playing: Some(true),
    };
    let mut acts = Vec::new();
    for i in 0..MEASURES {
        let seen = at(if i == 0 { SPREAD_MAX } else { 0.0 });
        acts = look(&mut takes, 1, &[seen, seen]);
    }
    assert_eq!(names(&acts)[0].2, "001 One @0");
    for _ in 0..DRIFTS {
        let acts = look(&mut takes, 1, &[at(SPREAD_MAX), at(0.0)]);
        assert_eq!(acts.len(), 1, "still on its line");
    }
}

#[test]
fn a_take_with_its_name_that_ends_early_keeps_it() {
    let mut takes = playing();
    measured(&mut takes);
    let mut ended = recording(105.0, 100.25);
    ended.recording = Some(false);
    let acts = look(&mut takes, 1, &[ended, recording(105.0, 100.5)]);
    assert!(logged(&acts, "early_end").is_some());
    assert!(names(&acts).is_empty());
}

#[test]
fn a_take_that_leaves_its_line_is_unsure_once() {
    let mut takes = playing();
    measured(&mut takes);
    let on = [recording(105.0, 100.25), recording(105.0, 100.5)];
    let acts = look(&mut takes, 1, &on);
    assert_eq!(acts.len(), 1, "only the next look: {acts:?}");
    let off = [recording(106.0, 101.25), recording(106.0, 100.5)];
    // One look off is a jump whose position is on its way; back on the line
    // it starts over.
    for seen in [off, on, off] {
        let acts = look(&mut takes, 1, &seen);
        assert_eq!(acts.len(), 1, "{acts:?}");
    }
    let acts = look(&mut takes, 1, &off);
    assert_eq!(
        names(&acts),
        vec![(184, 0, "001 One @100.25 unsure".into())]
    );
    let (fields, warn) = logged(&acts, "drifted").unwrap();
    assert!(warn);
    assert_eq!(fields["off"], 1.0);
    assert_eq!(look(&mut takes, 1, &off).len(), 1, "said once");
}

#[test]
fn a_look_without_both_numbers_measures_nothing() {
    let mut takes = playing();
    let mut seen = recording(101.0, 100.25);
    seen.time = None;
    for _ in 0..2 * MEASURES {
        let acts = look(&mut takes, 1, &[seen, seen]);
        assert_eq!(look_after(&acts), Some(LOOK_MS));
        assert_eq!(acts.len(), 1);
    }
    assert!(
        takes.status("band").tracks[0].recording,
        "it records all the same"
    );
    assert_eq!(why(&takes.transport(Some(false), 3000.0), "ended"), "stop");
}

// --- the ends ---

#[test]
fn a_stop_ends_the_takes_stops_the_clips_and_checks_them() {
    let mut takes = playing();
    measured(&mut takes);
    let acts = takes.transport(Some(false), 5000.0);
    assert_eq!(
        acts[0],
        Act::Stop {
            tracks: vec![184, 185]
        }
    );
    assert!(acts.contains(&Act::Check { after_ms: CHECK_MS }));
    assert!(names(&acts).is_empty(), "both have their names");
    let (fields, warn) = logged(&acts, "ended").unwrap();
    assert!(!warn);
    assert_eq!(fields["why"], "stop");
    assert_eq!(
        fields["takes"][0],
        json!({"track": "Vox 1 REC take", "slot": 0, "name": "001 One @100.25",
            "beats": 1.75, "recorded": true})
    );
    assert_eq!(takes.status("band").phase, TakesPhase::Idle);
    // The next start takes the next slots.
    let acts = takes.transport(Some(true), 9000.0);
    assert_eq!(fires(&acts), vec![(2, vec![(184, 1), (185, 1)])]);
}

#[test]
fn a_transport_that_cannot_be_heard_ends_the_takes_too() {
    let mut takes = playing();
    let acts = takes.transport(None, 5000.0);
    assert_eq!(stops(&acts).len(), 1);
    assert_eq!(why(&acts, "ended"), "the transport is not known");
}

#[test]
fn a_take_ended_before_its_start_was_sure_is_named_unsure() {
    let mut takes = playing();
    look(&mut takes, 1, &[recording(101.0, 100.25), NOTHING]);
    let acts = takes.transport(Some(false), 1300.0);
    assert_eq!(
        names(&acts),
        vec![
            (184, 0, "001 One @100.25 unsure".to_string()),
            (185, 0, "001 One @? unsure".to_string())
        ]
    );
}

#[test]
fn the_songs_end_ends_the_takes_and_nothing_starts_in_the_gap() {
    let mut takes = ready();
    takes.position(Some(298.0), 500.0);
    takes.transport(Some(true), 1000.0);
    let acts = takes.position(Some(299.9), 2000.0);
    assert!(acts.is_empty());
    let acts = takes.position(Some(300.0), 2050.0);
    assert!(fires(&acts).is_empty());
    assert_eq!(stops(&acts), vec![vec![184, 185]]);
    assert_eq!(why(&acts, "ended"), "the song's end");
    assert_eq!(why(&acts, "idle"), "no song at the playhead");
}

#[test]
fn a_song_that_runs_into_the_next_gets_takes_of_its_own() {
    let mut takes = ready();
    takes.position(Some(190.0), 500.0);
    takes.transport(Some(true), 1000.0);
    for (pos, ms) in [(193.0, 2500.0), (196.0, 4000.0), (199.0, 5500.0)] {
        assert!(takes.position(Some(pos), ms).is_empty());
    }
    let acts = takes.position(Some(200.0), 6000.0);
    assert_eq!(fires(&acts), vec![(2, vec![(184, 1), (185, 1)])]);
    assert!(stops(&acts).is_empty(), "the fire ends the old takes");
    assert_eq!(logged(&acts, "ended").unwrap().0["song"], "001 One");
    assert_eq!(logged(&acts, "fire").unwrap().0["song"], "002 Two");
}

#[test]
fn a_jump_waits_until_the_playhead_moves_on_then_fires_anew() {
    for to in [400.0, 150.0] {
        let mut takes = playing();
        measured(&mut takes);
        let acts = takes.position(Some(to), 1500.0);
        assert_eq!(acts.len(), 1);
        assert_eq!(logged(&acts, "jump").unwrap().0["to"], to);
        assert!(takes.position(Some(to), 1530.0).is_empty(), "it stands");
        let acts = takes.position(Some(to + 0.1), 1560.0);
        assert_eq!(fires(&acts), vec![(2, vec![(184, 1), (185, 1)])]);
        assert_eq!(why(&acts, "ended"), "jump");
        assert!(takes.position(Some(to + 0.2), 1610.0).is_empty(), "once");
    }
}

#[test]
fn a_jump_that_stops_there_fires_nothing() {
    let mut takes = playing();
    takes.position(Some(400.0), 1500.0);
    let acts = takes.transport(Some(false), 1530.0);
    assert!(fires(&acts).is_empty());
    assert_eq!(stops(&acts).len(), 1);
    assert!(takes.position(Some(400.1), 1560.0).is_empty());
}

#[test]
fn a_jump_out_of_every_song_ends_the_takes() {
    let mut takes = playing();
    takes.position(Some(350.0), 1500.0);
    let acts = takes.position(Some(350.1), 1550.0);
    assert!(fires(&acts).is_empty());
    assert_eq!(stops(&acts).len(), 1);
    assert_eq!(why(&acts, "ended"), "jump");
}

#[test]
fn the_time_live_stood_is_no_jump() {
    let mut takes = ready();
    takes.transport(Some(true), 60_000.0);
    assert!(takes.position(Some(101.0), 60_500.0).is_empty());
    // And a jump is measured from the start, not from the stop.
    let mut takes = ready();
    takes.transport(Some(true), 60_000.0);
    let acts = takes.position(Some(110.0), 60_050.0);
    assert!(logged(&acts, "jump").is_some());
}

#[test]
fn a_track_that_cannot_go_on_at_a_jump_is_stopped() {
    let mut takes = playing();
    takes.set_arm(0, Ok(false));
    takes.position(Some(400.0), 1500.0);
    let acts = takes.position(Some(400.1), 1550.0);
    assert_eq!(fires(&acts), vec![(2, vec![(185, 1)])]);
    assert_eq!(stops(&acts), vec![vec![184]]);
    assert!(acts.contains(&Act::Check { after_ms: CHECK_MS }));
}

#[test]
fn arrangement_record_switched_on_ends_the_takes() {
    let mut takes = playing();
    let acts = takes.set_record_mode(Some(true));
    assert_eq!(stops(&acts), vec![vec![184, 185]]);
    assert_eq!(why(&acts, "ended"), "arrangement record is on");
}

#[test]
fn the_switch_muted_in_a_song_lets_its_takes_go_on() {
    let mut takes = playing();
    let acts = takes.set_switch(Ok(true));
    assert!(stops(&acts).is_empty());
    assert_eq!(takes.looks(1).len(), 2);
    let acts = takes.position(Some(400.0), 1500.0);
    assert!(fires(&acts).is_empty());
    let acts = takes.position(Some(400.1), 1550.0);
    assert!(fires(&acts).is_empty());
    assert_eq!(stops(&acts).len(), 1);
}

#[test]
fn a_track_that_holds_its_clip_after_a_stop_is_stopped_again_then_said() {
    let mut takes = playing();
    takes.transport(Some(false), 2000.0);
    let held = || Ok(vec![read(0, None), read(-2, None)]);
    for _ in 1..STOPS {
        let acts = takes.checked(held());
        assert_eq!(stops(&acts), vec![vec![184]]);
        assert!(acts.contains(&Act::Check { after_ms: CHECK_MS }));
        assert!(logged(&acts, "plays_back").is_none());
    }
    let acts = takes.checked(held());
    assert!(stops(&acts).is_empty());
    let (fields, warn) = logged(&acts, "plays_back").unwrap();
    assert!(warn);
    assert_eq!(fields["tracks"], json!(["Vox 1 REC take"]));
    // Not proved either way: stopped again, as one that holds its clip.
    let mut takes = playing();
    takes.transport(Some(false), 2000.0);
    let mut unread = read(-2, None);
    unread.playing = None;
    let acts = takes.checked(Ok(vec![unread, read(-2, None)]));
    assert_eq!(stops(&acts), vec![vec![184]]);
    let acts = takes.checked(Ok(vec![read(-1, None), read(-2, None)]));
    assert!(stops(&acts).is_empty(), "proved");
    let mut unread = read(-2, None);
    unread.playing = None;
    let acts = takes.checked(Ok(vec![unread, read(-2, None)]));
    assert!(stops(&acts).is_empty(), "none owed");
}

#[test]
fn a_clip_left_from_before_a_lost_connection_is_stopped() {
    let mut takes = ready();
    let acts = takes.checked(Ok(vec![read(0, None), read(-1, None)]));
    assert_eq!(stops(&acts), vec![vec![184]]);
    let (fields, warn) = logged(&acts, "left").unwrap();
    assert!(warn);
    assert_eq!(
        fields["tracks"],
        json!([{"track": "Vox 1 REC take", "slot": 0}])
    );
    assert!(acts.contains(&Act::Check { after_ms: CHECK_MS }));
    let acts = takes.checked(Ok(vec![read(-2, None), read(-1, None)]));
    assert!(stops(&acts).is_empty() && logged(&acts, "left").is_none());
    // Not its own running take, which a check finds playing.
    let mut takes = playing();
    let acts = takes.checked(Ok(vec![read(0, Some(&[0, 1])), read(0, None)]));
    assert!(stops(&acts).is_empty());
    assert_eq!(
        logged(&acts, "checked").unwrap().0["empty"],
        json!([1, 3]),
        "the slot it records in is not empty"
    );
}

// --- a take that ends by itself ---

#[test]
fn a_take_that_ends_while_the_song_goes_on_is_said_once_and_not_fired_again() {
    let mut takes = playing();
    look(
        &mut takes,
        1,
        &[recording(100.75, 100.25), recording(100.75, 100.25)],
    );
    let ended = Seen {
        time: Some(101.5),
        position: Some(0.9),
        recording: Some(false),
        playing: Some(false),
    };
    let shots = takes.looks(1);
    let epoch = takes.epoch();
    let acts = takes.looked(
        1,
        epoch,
        &shots,
        Some(true),
        Some(false),
        &[ended, recording(101.5, 100.25)],
    );
    assert_eq!(acts[0], Act::Stop { tracks: vec![184] });
    let (fields, warn) = logged(&acts, "early_end").unwrap();
    assert!(warn);
    assert_eq!(fields["track"], "Vox 1 REC take");
    assert_eq!(fields["beats"], 0.5);
    assert_eq!(fields["at"], 101.5);
    assert_eq!(fields["back_to_arranger"], false);
    let cause = "Back to Arrangement: every Session clip ended";
    assert_eq!(fields["why"], cause);
    assert_eq!(
        names(&acts),
        vec![(184, 0, "001 One @100.25 unsure".into())]
    );
    assert_eq!(look_after(&acts), Some(LOOK_MS), "the other is looked at");
    let status = takes.status("band");
    assert_eq!(status.tracks[0].problem.as_deref(), Some(cause));
    assert_eq!(status.phase, TakesPhase::Recording);
    assert!(
        takes.position(Some(102.0), 2000.0).is_empty(),
        "no new fire"
    );
    assert_eq!(takes.looks(1).len(), 1);
}

#[test]
fn each_cause_of_an_early_end_has_its_words() {
    let again = "the recording ended and the clip plays (its slot fired again, or Session Record)";
    let arrangement = "Back to Arrangement: every Session clip ended";
    assert_eq!(
        cause_of(false, Some(false), true),
        "the track is not armed any more"
    );
    assert_eq!(cause_of(true, Some(false), true), arrangement);
    assert_eq!(cause_of(true, Some(true), true), again);
    assert_eq!(cause_of(true, None, true), again);
    assert_eq!(
        cause_of(true, Some(true), false),
        "the track's clips were stopped"
    );
}

#[test]
fn a_disarmed_track_is_the_cause_of_its_end() {
    let mut takes = playing();
    takes.set_arm(0, Ok(false));
    let mut ended = recording(101.0, 100.0);
    ended.recording = Some(false);
    let acts = look(&mut takes, 1, &[ended, recording(101.0, 100.0)]);
    assert_eq!(why(&acts, "early_end"), "the track is not armed any more");
}

#[test]
fn a_slot_that_never_records_is_said_after_its_looks_and_stopped() {
    let mut takes = playing();
    for _ in 1..MISSES {
        let acts = look(&mut takes, 1, &[NOTHING, recording(101.0, 100.0)]);
        assert!(logged(&acts, "early_end").is_none());
    }
    let acts = look(&mut takes, 1, &[NOTHING, recording(101.0, 100.0)]);
    assert_eq!(why(&acts, "early_end"), "the slot never began to record");
    assert_eq!(stops(&acts), vec![vec![184]]);
    assert_eq!(names(&acts).len(), 1, "an empty slot gets no name");
    assert_eq!(names(&acts)[0].0, 185);
}

#[test]
fn a_look_at_a_stopped_live_a_moved_track_or_an_old_run_says_nothing() {
    let mut takes = playing();
    let mut ended = recording(101.0, 100.0);
    ended.recording = Some(false);
    let shots = takes.looks(1);
    let epoch = takes.epoch();
    for (epoch, played) in [(epoch, Some(false)), (epoch, None), (epoch + 1, Some(true))] {
        let acts = takes.looked(1, epoch, &shots, played, Some(true), &[ended, ended]);
        assert_eq!(acts.len(), 1, "{acts:?}");
        assert_eq!(look_after(&acts), Some(LOOK_MS));
    }
    assert!(
        takes
            .looked(2, epoch, &shots, Some(true), Some(true), &[ended, ended])
            .is_empty()
    );
    assert!(takes.looks(2).is_empty());
    takes.transport(Some(false), 2000.0);
    assert!(takes.looks(1).is_empty());
}

// --- a fire that comes after the stop ---

#[test]
fn a_fire_that_started_live_is_halted_and_its_start_is_not_a_song() {
    let mut takes = playing();
    let shots = takes.looks(1);
    // The stop was heard while the fire was on its way.
    let acts = takes.transport(Some(false), 1050.0);
    assert_eq!(stops(&acts).len(), 1);
    let acts = takes.fired(1, &shots, Some(false), &[Ok(false), Ok(false)], 9, 1500.0);
    assert_eq!(acts[0], Act::Halt);
    assert!(logged(&acts, "halt").unwrap().1);
    assert!(
        takes.transport(Some(true), 1080.0).is_empty(),
        "its own start"
    );
    takes.transport(Some(false), 1120.0);
    assert_eq!(fires(&takes.transport(Some(true), 1500.0)).len(), 1);
}

#[test]
fn a_fire_that_started_live_before_the_stop_is_heard_ends_the_run() {
    let mut takes = playing();
    let shots = takes.looks(1);
    let acts = takes.fired(1, &shots, Some(false), &[Ok(false), Ok(false)], 9, 1500.0);
    assert_eq!(acts[0], Act::Halt);
    assert_eq!(stops(&acts), vec![vec![184, 185]]);
    assert_eq!(takes.status("band").phase, TakesPhase::Idle);
    // Live plays on after all (the halt was lost): the takes come back.
    let last = 1500.0 + HALT_MS;
    assert!(takes.position(Some(101.0), last - 1.0).is_empty());
    assert_eq!(fires(&takes.position(Some(101.1), last)).len(), 1);
}

#[test]
fn an_answer_of_an_old_run_does_nothing() {
    let mut takes = playing();
    let shots = takes.looks(1);
    takes.transport(Some(false), 2000.0);
    takes.transport(Some(true), 3000.0);
    let acts = takes.fired(
        1,
        &shots,
        Some(true),
        &[Err("no".into()), Ok(true)],
        9,
        1500.0,
    );
    assert!(acts.is_empty());
    assert_eq!(takes.looks(2).len(), 2);
    // An answer for a slot the track left is passed over.
    let acts = takes.fired(
        2,
        &shots,
        Some(true),
        &[Err("no".into()), Ok(true)],
        9,
        1500.0,
    );
    assert!(stops(&acts).is_empty() && fires(&acts).is_empty());
}

// --- the lists and the connection ---

#[test]
fn a_moved_track_keeps_its_take_and_its_arm_is_heard_again() {
    let mut takes = playing();
    let epoch = takes.epoch();
    let acts = takes.set_tracks(vec![Ok(185), Ok(185)], Ok(()));
    assert!(acts.contains(&Act::Check { after_ms: 0 }));
    assert_eq!(takes.slots_due(), [false; 2], "its slots moved with it");
    assert_eq!(takes.epoch(), epoch + 1, "one track moved");
    assert_eq!(takes.looks(1)[0].track, 185);
    assert_eq!(takes.status("band").tracks[0].slot, Some(0));
    // The arm of the one that stayed is kept, the other's waited for.
    takes.checked(Ok(vec![read(0, Some(&[1])), read(0, Some(&[1]))]));
    takes.transport(Some(false), 2000.0);
    let acts = takes.transport(Some(true), 3000.0);
    assert_eq!(why(&acts, "idle"), "the helper tracks are not read yet");
    assert_eq!(fires(&takes.set_arm(0, Ok(true))).len(), 1);
}

#[test]
fn a_list_that_leaves_the_tracks_where_they_are_reads_nothing() {
    let mut takes = playing();
    assert!(takes.set_tracks(vec![Ok(184), Ok(185)], Ok(())).is_empty());
    takes.set_tracks(vec![Ok(184), Err("gone".into())], Ok(()));
    assert_eq!(takes.slots_due(), [false; 2]);
    takes.set_tracks(vec![Ok(184), Ok(190)], Ok(()));
    assert_eq!(
        takes.slots_due(),
        [false, true],
        "a new track's slots are not known"
    );
}

#[test]
fn slots_that_ran_out_are_read_again_after_the_stop() {
    let mut takes = playing();
    takes.transport(Some(false), 2000.0);
    assert_eq!(takes.slots_due(), [false; 2]);
    takes.checked(Ok(vec![read(-2, Some(&[7])), read(-2, Some(&[7, 8]))]));
    takes.transport(Some(true), 3000.0);
    takes.transport(Some(false), 4000.0);
    assert_eq!(
        takes.slots_due(),
        [true, false],
        "only the one that ran out"
    );
}

#[test]
fn a_clip_that_goes_while_it_records_is_said() {
    let mut takes = playing();
    let on = recording(101.0, 100.0);
    for _ in 1..MISSES {
        look(&mut takes, 1, &[NOTHING, on]);
    }
    look(&mut takes, 1, &[on, on]);
    for _ in 1..MISSES {
        let acts = look(&mut takes, 1, &[NOTHING, on]);
        assert!(
            logged(&acts, "early_end").is_none(),
            "counted from the last"
        );
    }
    let acts = look(&mut takes, 1, &[NOTHING, on]);
    assert_eq!(why(&acts, "early_end"), "its clip went");
}

#[test]
fn a_deleted_helper_is_said_with_its_take() {
    let mut takes = playing();
    let acts = takes.set_tracks(vec![Err("no track of that name".into()), Ok(185)], Ok(()));
    let (fields, warn) = logged(&acts, "gone").unwrap();
    assert!(warn);
    assert_eq!(fields["tracks"], json!(["Vox 1 REC take"]));
    assert_eq!(takes.looks(1).len(), 1);
    assert_eq!(
        takes.status("band").tracks[0].problem.as_deref(),
        Some("the track went from the list")
    );
    let acts = takes.transport(Some(false), 2000.0);
    assert_eq!(stops(&acts), vec![vec![185]]);
    let status = takes.status("band");
    assert_eq!(
        status.tracks[0].problem.as_deref(),
        Some("no track of that name")
    );
    // Without a take its going is only its problem.
    let acts = takes.set_tracks(vec![Ok(1), Err("gone".into())], Ok(()));
    assert!(logged(&acts, "gone").is_none());
}

#[test]
fn the_same_switch_heard_again_says_nothing() {
    let mut takes = ready();
    assert!(takes.set_switch(Ok(false)).is_empty());
    let acts = takes.set_switch(Ok(true));
    assert_eq!(
        acts,
        vec![log(json!({"step": "switch", "on": false, "error": null}))]
    );
    let acts = takes.set_switch(Err("no listener".into()));
    let (fields, warn) = logged(&acts, "switch").unwrap();
    assert!(warn);
    assert_eq!(fields["error"], "no listener");
}

#[test]
fn offline_forgets_everything_but_the_numbers() {
    let mut takes = playing();
    let epoch = takes.epoch();
    let acts = takes.offline();
    assert_eq!(why(&acts, "ended"), "Live went offline");
    assert!(takes.epoch() > epoch);
    let status = takes.status("band");
    assert_eq!(status.phase, TakesPhase::Idle);
    assert_eq!(status.tracks[0].helper, "Vox 1 REC take");
    assert_eq!(status.tracks[0].vocal, "Vox 1");
    assert_eq!(
        status.tracks[0].problem.as_deref(),
        Some("the track list is not read yet")
    );
    assert!(takes.offline().is_empty(), "nothing ran");
    assert_eq!(takes.runs, 1, "an answer still out never meets a new run");
}
