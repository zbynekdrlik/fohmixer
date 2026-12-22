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
fn whether_the_ended_clip_plays_is_in_the_cause() {
    for (plays, want) in [(true, "the recording ended"), (false, "the track's clips")] {
        let mut takes = playing();
        let mut ended = recording(101.0, 100.0);
        ended.recording = Some(false);
        ended.playing = Some(plays);
        let acts = look(&mut takes, 1, &[ended, recording(101.0, 100.0)]);
        assert!(why(&acts, "early_end").starts_with(want), "{plays}");
    }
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

// --- a small jump near the end ---

/// The playhead of [`playing`], moved on as the hub hears it.
struct Head {
    pos: f64,
    ms: f64,
}

impl Head {
    /// Heard `beats` further, every 25 ms at 120 bpm; the last acts.
    fn on(&mut self, takes: &mut Takes, beats: f64) -> Vec<Act> {
        let mut acts = Vec::new();
        for _ in 0..(beats / 0.05).round() as u32 {
            self.pos += 0.05;
            self.ms += 25.0;
            acts.extend(takes.position(Some(self.pos), self.ms));
        }
        acts
    }

    /// Takes that ran `beats` with their looks on the line.
    fn start(beats: f64) -> (Takes, Self) {
        let mut takes = playing();
        let mut head = Self {
            pos: 100.0,
            ms: 1000.0,
        };
        head.on(&mut takes, 1.0);
        measured(&mut takes);
        head.on(&mut takes, beats - 1.0);
        on_line(&mut takes, head.pos);
        (takes, head)
    }
}

/// A look at `time` that finds both takes where they were measured.
fn on_line(takes: &mut Takes, time: f64) -> Vec<Act> {
    look(takes, 1, &[recording(time, 100.25), recording(time, 100.5)])
}

/// How the first take ended by a stop: `sure` in the record, and the names
/// written then.
fn at_the_stop(takes: &mut Takes) -> (Value, Vec<String>) {
    let acts = takes.transport(Some(false), 1e9);
    let (ended, _) = logged(&acts, "ended").unwrap();
    let names = names(&acts).into_iter().map(|(_, _, name)| name).collect();
    (ended["takes"][0]["sure"].clone(), names)
}

#[test]
fn a_small_jump_before_the_end_makes_the_takes_unsure() {
    let unsure = ["001 One @100.25 unsure", "001 One @100.5 unsure"];
    for (off, after) in [
        (2.0, 0.0),
        (0.2, 0.0),
        (0.2, 1.0),
        (-0.2, 0.0),
        (-0.12, 0.3),
    ] {
        let (mut takes, mut head) = Head::start(10.0);
        head.pos += off;
        let heard = head.on(&mut takes, 0.05 + after);
        assert!(logged(&heard, "jump").is_none(), "{off}: not a jump's size");
        let (sure, names) = at_the_stop(&mut takes);
        assert_eq!(sure, json!(false), "{off}");
        assert_eq!(names, unsure, "{off}");
    }
}

#[test]
fn a_take_on_its_line_or_heard_late_once_stays_sure() {
    // The hub was busy for `late` places: it hears them all at once.
    for late in [0, 6] {
        let (mut takes, mut head) = Head::start(10.0);
        head.ms += f64::from(late) * 25.0;
        for _ in 0..late {
            head.pos += 0.05;
            assert!(takes.position(Some(head.pos), head.ms).is_empty());
        }
        head.on(&mut takes, 1.0);
        assert_eq!(at_the_stop(&mut takes), (json!(true), Vec::new()), "{late}");
    }
}

#[test]
fn a_look_after_it_decides_a_doubt() {
    let (mut takes, mut head) = Head::start(10.0);
    // Live was busy: the playhead is heard late, then on its line again.
    head.pos -= 0.2;
    head.on(&mut takes, 0.2);
    let acts = on_line(&mut takes, head.pos);
    assert_eq!(look_after(&acts), Some(LOOK_MS), "soon looked at again");
    let mut before = takes.clone();
    assert_eq!(at_the_stop(&mut before).0, json!(false), "a look of before");
    head.on(&mut takes, 0.5);
    let acts = on_line(&mut takes, head.pos);
    assert_eq!(look_after(&acts), Some(WATCH_MS));
    assert_eq!(at_the_stop(&mut takes), (json!(true), Vec::new()));
}

#[test]
fn only_a_sure_take_seen_on_its_line_decides_a_doubt() {
    let doubted = || {
        let (mut takes, mut head) = Head::start(10.0);
        head.pos += 1.0;
        head.on(&mut takes, 0.05);
        (takes, head)
    };
    // No position read.
    let (mut takes, _) = doubted();
    let mut seen = recording(112.0, 100.25);
    seen.position = None;
    look(&mut takes, 1, &[seen, seen]);
    assert_eq!(at_the_stop(&mut takes).0, json!(false));
    // The first take is not sure any more, the second gives no numbers.
    let (mut takes, _) = doubted();
    for _ in 0..DRIFTS {
        look(&mut takes, 1, &[recording(105.0, 101.25), seen]);
    }
    look(&mut takes, 1, &[recording(112.0, 101.25), seen]);
    let acts = takes.transport(Some(false), 1e9);
    let ended = logged(&acts, "ended").unwrap().0;
    assert_eq!(ended["takes"][1]["sure"], json!(false));
    // Off its line by a heard jump that came after the small one.
    let (mut takes, mut head) = doubted();
    look(
        &mut takes,
        1,
        &[recording(150.0, 140.25), recording(150.0, 140.5)],
    );
    head.pos = 150.0;
    assert!(logged(&head.on(&mut takes, 0.05), "jump").is_some());
    assert_eq!(at_the_stop(&mut takes).0, json!(false));
}

#[test]
fn a_look_after_a_heard_jump_decides_no_doubt() {
    let (mut takes, mut head) = Head::start(10.0);
    head.pos += 1.0;
    head.on(&mut takes, 0.05);
    head.pos = 150.0;
    assert!(logged(&head.on(&mut takes, 0.05), "jump").is_some());
    look(
        &mut takes,
        1,
        &[recording(150.05, 139.0), recording(150.05, 139.25)],
    );
    assert_eq!(at_the_stop(&mut takes).0, json!(false));
}

#[test]
fn a_look_read_before_a_small_jump_back_decides_nothing() {
    let (mut takes, mut head) = Head::start(10.0);
    let was = head.pos;
    head.pos -= 0.2;
    head.on(&mut takes, 0.05);
    on_line(&mut takes, was + 0.04);
    assert_eq!(at_the_stop(&mut takes).0, json!(false));
}

#[test]
fn a_look_read_in_a_pause_before_a_small_jump_forward_decides_nothing() {
    let (mut takes, mut head) = Head::start(10.0);
    let was = head.pos;
    // Nothing is heard for 175 ms, then a place a beat too far.
    head.pos += 1.35;
    head.ms += 175.0;
    head.on(&mut takes, 0.05);
    on_line(&mut takes, was + 0.3);
    assert_eq!(at_the_stop(&mut takes).0, json!(false));
}

#[test]
fn a_doubt_ends_with_its_takes() {
    let mut takes = ready();
    takes.position(Some(190.0), 500.0);
    takes.transport(Some(true), 1000.0);
    let mut head = Head {
        pos: 190.0,
        ms: 1000.0,
    };
    let measure = |takes: &mut Takes, run: u64, time: f64, start: f64| {
        for _ in 0..MEASURES {
            look(
                takes,
                run,
                &[recording(time, start), recording(time, start)],
            );
        }
    };
    measure(&mut takes, 1, 190.5, 190.0);
    head.on(&mut takes, 9.9);
    head.pos += 0.5;
    // The small jump leads into the next song.
    let acts = head.on(&mut takes, 0.05);
    let ended = logged(&acts, "ended").unwrap().0;
    assert_eq!(ended["takes"][0]["sure"], json!(false));
    measure(&mut takes, 2, 200.5, 200.45);
    assert_eq!(at_the_stop(&mut takes), (json!(true), Vec::new()));
}

#[test]
fn two_clocks_that_drift_make_no_doubt_while_the_looks_agree() {
    let (mut takes, mut head) = Head::start(10.0);
    for _ in 0..4 {
        // 0.06 beat slower than the hub's clock.
        head.ms += 30.0;
        assert!(head.on(&mut takes, 1.0).is_empty());
        on_line(&mut takes, head.pos);
    }
}

#[test]
fn a_heard_jump_does_not_take_a_drift_back() {
    let (mut takes, mut head) = Head::start(10.0);
    for _ in 0..DRIFTS {
        look(
            &mut takes,
            1,
            &[recording(150.0, 140.25), recording(150.0, 140.5)],
        );
    }
    head.pos = 150.0;
    head.on(&mut takes, 0.05);
    assert_eq!(at_the_stop(&mut takes).0, json!(false));
}

#[test]
fn one_look_off_the_line_counts_at_the_end_unless_a_heard_jump_explains_it() {
    let shifted = |takes: &mut Takes, by: f64| {
        let time = 112.0;
        look(
            takes,
            1,
            &[recording(time, 100.25 + by), recording(time, 100.5 + by)],
        )
    };
    for (by, jump, sure) in [
        (0.05, None, false),
        (0.05, Some(150.0), false),
        (-0.05, Some(150.0), false),
        (40.0, Some(150.0), true),
        (-8.0, Some(102.0), true),
        (40.0, None, false),
    ] {
        let (mut takes, mut head) = Head::start(10.0);
        let acts = shifted(&mut takes, by);
        assert!(logged(&acts, "drifted").is_none());
        assert_eq!(look_after(&acts), Some(LOOK_MS), "soon looked at again");
        if let Some(to) = jump {
            head.pos = to;
            assert!(logged(&head.on(&mut takes, 0.05), "jump").is_some());
            // The looks after a heard jump say nothing of the take.
            for _ in 0..DRIFTS {
                assert_eq!(shifted(&mut takes, 40.0).len(), 1);
            }
        }
        assert_eq!(at_the_stop(&mut takes).0, json!(sure), "{by} {jump:?}");
    }
}

#[test]
fn a_take_that_ends_by_itself_after_a_small_jump_is_unsure() {
    let (mut takes, mut head) = Head::start(10.0);
    head.pos += 1.0;
    head.on(&mut takes, 0.05);
    let mut ended = recording(111.0, 100.25);
    ended.recording = Some(false);
    let acts = look(&mut takes, 1, &[ended, recording(111.0, 100.5)]);
    assert_eq!(logged(&acts, "early_end").unwrap().0["sure"], json!(false));
    assert_eq!(names(&acts)[0].2, "001 One @100.25 unsure");
}

#[test]
fn a_new_tempo_is_a_new_line_and_none_is_no_line() {
    for tempo in [Some(60.0), None] {
        let (mut takes, mut head) = Head::start(10.0);
        takes.set_tempo(tempo);
        for _ in 0..40 {
            head.pos += 0.025;
            head.ms += 25.0;
            takes.position(Some(head.pos), head.ms);
        }
        assert_eq!(at_the_stop(&mut takes).0, json!(true), "{tempo:?}");
    }
}
