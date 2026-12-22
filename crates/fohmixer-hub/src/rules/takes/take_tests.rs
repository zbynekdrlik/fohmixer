use super::tests::*;
use super::*;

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
