use fohmixer_proto::takes::TakesWatch;

use super::super::song::tests::songs;
use super::super::tests::{NOTHING, fires, look, measured, playing, read, ready, recording};
use super::super::{HALT_MS, MISSES, Seen, Takes};

/// A take whose clip was stopped.
const ENDED: Seen = Seen {
    time: Some(103.0),
    position: Some(0.0),
    recording: Some(false),
    playing: Some(false),
};

fn seen(time: f64) -> [Seen; 2] {
    [recording(time, 100.25), recording(time, 100.5)]
}

#[test]
fn fired_takes_are_ready_until_live_is_seen_recording_every_one() {
    let mut takes = playing();
    assert_eq!(takes.watch(), TakesWatch::Ready, "fired, not seen yet");
    look(&mut takes, 1, &[recording(101.0, 100.25), NOTHING]);
    assert_eq!(takes.watch(), TakesWatch::Ready, "one of two");
    look(&mut takes, 1, &seen(101.25));
    assert_eq!(takes.watch(), TakesWatch::Recording);
    takes.transport(Some(false), 2000.0);
    assert_eq!(takes.watch(), TakesWatch::Ready, "Live stands");
}

#[test]
fn a_take_nobody_sees_record_is_missing_after_some_beats() {
    // 120 bpm: a beat is 500 ms.
    let mut takes = playing();
    takes.position(Some(107.5), 4750.0);
    assert_eq!(takes.watch(), TakesWatch::Ready);
    takes.position(Some(108.0), 5000.0);
    assert_eq!(takes.watch(), TakesWatch::NotRec, "8 beats and no answer");
    look(&mut takes, 1, &seen(108.0));
    assert_eq!(takes.watch(), TakesWatch::Recording);
    // Once seen, its age says nothing.
    takes.position(Some(108.5), 5250.0);
    assert_eq!(takes.watch(), TakesWatch::Recording);
}

#[test]
fn an_unseen_take_is_not_missed_by_a_jump_that_is_not_judged_yet() {
    let mut takes = playing();
    takes.position(Some(150.0), 1100.0);
    assert_eq!(takes.watch(), TakesWatch::Ready);
}

#[test]
fn a_take_that_ends_early_or_never_begins_leaves_the_song_not_recorded() {
    let mut takes = playing();
    measured(&mut takes);
    assert_eq!(takes.watch(), TakesWatch::Recording);
    look(&mut takes, 1, &[recording(103.0, 100.25), ENDED]);
    assert_eq!(takes.watch(), TakesWatch::NotRec, "one of two ended");
    // The next song records both again.
    takes.position(Some(199.9), 50_950.0);
    takes.position(Some(200.0), 51_000.0);
    assert_eq!(takes.watch(), TakesWatch::Ready);

    let mut takes = playing();
    for _ in 1..MISSES {
        look(&mut takes, 1, &[recording(101.0, 100.25), NOTHING]);
        assert_eq!(takes.watch(), TakesWatch::Ready);
    }
    look(&mut takes, 1, &[recording(101.0, 100.25), NOTHING]);
    assert_eq!(takes.watch(), TakesWatch::NotRec);
}

#[test]
fn a_helper_that_cannot_record_is_missing_only_while_a_song_plays() {
    // One of two: the other's take runs.
    let mut takes = ready();
    takes.set_arm(1, Ok(false));
    assert_eq!(takes.watch(), TakesWatch::Ready, "Live stands");
    takes.transport(Some(true), 1000.0);
    assert_eq!(takes.watch(), TakesWatch::NotRec);
    // None can: no takes run at all.
    let mut takes = ready();
    takes.set_arm(0, Ok(false));
    takes.set_arm(1, Ok(false));
    assert_eq!(takes.watch(), TakesWatch::Ready);
    takes.transport(Some(true), 1000.0);
    assert_eq!(takes.watch(), TakesWatch::NotRec);
    takes.transport(Some(false), 2000.0);
    assert_eq!(takes.watch(), TakesWatch::Ready);
}

#[test]
fn a_play_outside_every_song_is_ready() {
    let mut takes = ready();
    takes.position(Some(390.0), 500.0);
    takes.transport(Some(true), 1000.0);
    assert_eq!(takes.watch(), TakesWatch::Ready);
}

#[test]
fn a_play_whose_song_or_place_is_not_known_records_nothing_and_says_so() {
    let known = |takes: &mut Takes| {
        takes.set_tracks(vec![Ok(184), Ok(185)], Ok(()));
        takes.set_switch(Ok(false));
        takes.set_record_mode(Some(false));
        takes.set_arm(0, Ok(true));
        takes.set_arm(1, Ok(true));
        takes.checked(Ok(vec![read(-2, Some(&[0])), read(-2, Some(&[0]))]));
    };
    let pairs = [
        ("Vox 1".to_string(), "Vox 1 REC take".to_string()),
        ("Vox 2".to_string(), "Vox 2 REC take".to_string()),
    ];
    // No song map.
    let mut takes = Takes::new(&pairs);
    known(&mut takes);
    takes.position(Some(100.0), 0.0);
    assert_eq!(takes.watch(), TakesWatch::Ready, "Live stands");
    takes.transport(Some(true), 1000.0);
    assert_eq!(takes.watch(), TakesWatch::NotRec);
    // No playhead.
    let mut takes = Takes::new(&pairs);
    known(&mut takes);
    takes.set_songs(songs());
    takes.transport(Some(true), 1000.0);
    assert_eq!(takes.watch(), TakesWatch::NotRec);
    // The record button not known: the takes wait for it.
    let mut takes = ready();
    takes.set_record_mode(None);
    takes.transport(Some(true), 1000.0);
    assert_eq!(takes.watch(), TakesWatch::NotRec);
}

#[test]
fn the_switch_off_is_off_but_its_running_takes_go_on() {
    let mut takes = ready();
    takes.set_switch(Ok(true));
    assert_eq!(takes.watch(), TakesWatch::Off);
    takes.transport(Some(true), 1000.0);
    assert_eq!(takes.watch(), TakesWatch::Off, "a song plays");

    let mut takes = playing();
    measured(&mut takes);
    takes.set_switch(Ok(true));
    assert_eq!(takes.watch(), TakesWatch::Recording);
    // One of two ends early: the song is not whole.
    look(&mut takes, 1, &[recording(103.0, 100.25), ENDED]);
    assert_eq!(takes.watch(), TakesWatch::NotRec);
    // Both: nothing records and nothing should, though the song goes on.
    look(&mut takes, 1, &[ENDED]);
    assert_eq!(takes.watch(), TakesWatch::Off);
    takes.transport(Some(false), 3000.0);
    assert_eq!(takes.watch(), TakesWatch::Off);
}

#[test]
fn a_song_whose_takes_all_ended_is_not_recorded_to_its_end() {
    let mut takes = playing();
    measured(&mut takes);
    look(&mut takes, 1, &[ENDED, ENDED]);
    assert_eq!(takes.watch(), TakesWatch::NotRec);
    takes.position(Some(110.0), 6000.0);
    assert_eq!(takes.watch(), TakesWatch::NotRec);
}

#[test]
fn a_switch_that_is_not_known_says_nothing() {
    let mut takes = ready();
    takes.set_switch(Err("no track is named X".into()));
    assert_eq!(takes.watch(), TakesWatch::Unknown);
    takes.offline();
    assert_eq!(takes.watch(), TakesWatch::Unknown);
}

#[test]
fn arrangement_record_leaves_only_the_switch_to_say() {
    let mut takes = ready();
    takes.set_record_mode(Some(true));
    takes.transport(Some(true), 1000.0);
    assert_eq!(takes.watch(), TakesWatch::Ready, "in a song, not missed");
    takes.set_switch(Ok(true));
    assert_eq!(takes.watch(), TakesWatch::Off);
    // Switched on in a jump that is not judged yet, the run is still there.
    let mut takes = playing();
    measured(&mut takes);
    takes.position(Some(150.0), 1100.0);
    takes.set_record_mode(Some(true));
    assert_eq!(takes.watch(), TakesWatch::Ready);
}

#[test]
fn a_jump_and_a_halt_are_waited_out() {
    // A jump from the gap into a song.
    let mut takes = ready();
    takes.position(Some(390.0), 500.0);
    takes.transport(Some(true), 1000.0);
    takes.position(Some(100.0), 1100.0);
    assert_eq!(takes.watch(), TakesWatch::Ready);
    // A fire that came after the stop: Live is being stopped.
    let mut takes = playing();
    takes.fired(
        1,
        &takes.looks(1),
        Some(false),
        &[Ok(false), Ok(false)],
        5,
        1100.0,
    );
    assert_eq!(takes.watch(), TakesWatch::Ready);
    // Live's longest answer later it plays on: the song is recorded again.
    assert!(fires(&takes.position(Some(106.2), 1099.0 + HALT_MS)).is_empty());
    let acts = takes.position(Some(106.3), 1100.0 + HALT_MS);
    assert_eq!(fires(&acts).len(), 1);
}
