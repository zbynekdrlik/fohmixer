use std::collections::BTreeSet;

use super::song::tests::songs;
use super::*;

pub(super) fn slots(slots: &[u32]) -> BTreeSet<u32> {
    slots.iter().copied().collect()
}

pub(super) fn read(playing: i64, empty: Option<&[u32]>) -> Checked {
    Checked {
        input: Input::Same,
        playing: Some(playing),
        empty: empty.map(slots),
    }
}

/// When a fire of [`playing`]'s run 1 counts as never answered.
const UNASKED: f64 = 1000.0 + HALT_MS;

/// Two helper tracks (184 and 185), read and armed, slots 0 to 3 empty; the
/// switch on, arrangement record off, 120 bpm; Live stands at 100.
pub(super) fn ready() -> Takes {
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

/// The same, playing since 1000 ms: run 1 fired in both slots 0, and not
/// answered. A start after a stop waits for that answer until [`UNASKED`].
pub(super) fn playing() -> Takes {
    let mut takes = ready();
    assert_eq!(fires(&takes.transport(Some(true), 1000.0)).len(), 1);
    takes
}

/// The run and the (track, slot) pairs of every fire.
pub(super) fn fires(acts: &[Act]) -> Vec<(u64, Vec<(u32, u32)>)> {
    acts.iter()
        .filter_map(|act| match act {
            Act::Fire { run, shots } => {
                Some((*run, shots.iter().map(|s| (s.track, s.slot)).collect()))
            }
            _ => None,
        })
        .collect()
}

pub(super) fn stops(acts: &[Act]) -> Vec<Vec<u32>> {
    acts.iter()
        .filter_map(|act| match act {
            Act::Stop { tracks } => Some(tracks.clone()),
            _ => None,
        })
        .collect()
}

pub(super) fn names(acts: &[Act]) -> Vec<(u32, u32, String)> {
    acts.iter()
        .filter_map(|act| match act {
            Act::Name { track, slot, name } => Some((*track, *slot, name.clone())),
            _ => None,
        })
        .collect()
}

/// The record of `step`, if one is among the acts, and whether it warns.
pub(super) fn logged(acts: &[Act], step: &str) -> Option<(Value, bool)> {
    acts.iter().find_map(|act| match act {
        Act::Log { fields, warn } if fields["step"] == step => Some((fields.clone(), *warn)),
        _ => None,
    })
}

pub(super) fn why(acts: &[Act], step: &str) -> String {
    let (fields, _) = logged(acts, step).unwrap_or_else(|| panic!("no {step} in {acts:?}"));
    fields["why"].as_str().unwrap_or_default().to_string()
}

pub(super) fn look_after(acts: &[Act]) -> Option<u64> {
    let mut looks = acts.iter().filter_map(|act| match act {
        Act::Look { after_ms, .. } => Some(*after_ms),
        _ => None,
    });
    let first = looks.next();
    assert_eq!(looks.next(), None, "one chain of looks");
    first
}

pub(super) fn recording(time: f64, start: f64) -> Seen {
    Seen {
        time: Some(time),
        position: Some(time - start),
        recording: Some(true),
        playing: Some(true),
    }
}

pub(super) const NOTHING: Seen = Seen {
    time: Some(101.0),
    position: None,
    recording: None,
    playing: None,
};

/// A look of `run` at a playing Live, each slot as `seen`.
pub(super) fn look(takes: &mut Takes, run: u64, seen: &[Seen]) -> Vec<Act> {
    let shots = takes.looks(run);
    let epoch = takes.epoch();
    takes.looked(run, epoch, &shots, Some(true), Some(true), seen)
}

/// Both takes measured at 100.25 and 100.5.
pub(super) fn measured(takes: &mut Takes) -> Vec<Act> {
    let mut acts = Vec::new();
    for i in 0..MEASURES {
        let time = 101.0 + i as f64 * 0.25;
        acts = look(takes, 1, &[recording(time, 100.25), recording(time, 100.5)]);
    }
    acts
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
                other.input = Input::Failed("its input did not read".into());
                drop(t.checked(Ok(vec![other, read(-2, None)])));
            },
            "its input did not read",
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

/// A read of a helper with another microphone than its vocal track.
fn other(playing: i64) -> Checked {
    Checked {
        input: Input::Other("its input differs".into()),
        playing: Some(playing),
        empty: None,
    }
}

/// The helpers whose input is asked to follow, act by act.
fn follows(acts: &[Act]) -> Vec<Vec<usize>> {
    acts.iter()
        .filter_map(|act| match act {
            Act::Follow { helpers } => Some(helpers.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn another_microphone_follows_and_the_song_waits_for_it() {
    let mut takes = ready();
    let acts = takes.checked(Ok(vec![read(-2, None), other(-2)]));
    assert_eq!(follows(&acts), [vec![1]]);
    let (fields, warn) = logged(&acts, "input").unwrap();
    assert_eq!(
        (&fields["tracks"], warn),
        (
            &json!([{"track": "Vox 2 REC take", "why": "its input differs", "waits": false}]),
            false
        )
    );
    assert_eq!(
        takes.status("band").tracks[1].problem,
        None,
        "not known yet"
    );
    let acts = takes.transport(Some(true), 1000.0);
    assert!(follows(&acts).is_empty(), "asked once");
    assert_eq!(why(&acts, "idle"), "the helper tracks are not read yet");
    // An answer of before the tracks moved says nothing.
    let epoch = takes.epoch();
    assert!(takes.followed(epoch + 1, &[1], &[Ok(())]).is_empty());
    let acts = takes.followed(epoch, &[1], &[Ok(())]);
    assert_eq!(
        logged(&acts, "followed").unwrap(),
        (
            json!({"step": "followed", "tracks": ["Vox 2 REC take"], "refused": [],
                "again": false}),
            false
        )
    );
    assert_eq!(fires(&acts), [(1, vec![(184, 0), (185, 0)])]);
}

#[test]
fn a_microphone_that_does_not_follow_twice_is_said_and_the_other_track_records() {
    let mut takes = ready();
    takes.checked(Ok(vec![other(-2), read(-2, None)]));
    let busy = || [Err("busy".to_string())];
    let refused = json!([{"track": "Vox 1 REC take", "why": "busy"}]);
    // Once: Live may have done it all the same, so the track is read again.
    let acts = takes.followed(takes.epoch(), &[0], &busy());
    let (fields, warn) = logged(&acts, "followed").unwrap();
    assert!(warn);
    assert_eq!(
        (&fields["refused"], &fields["again"]),
        (&refused, &json!(true))
    );
    assert!(acts.contains(&Act::Check { after_ms: CHECK_MS }));
    assert_eq!(takes.status("band").tracks[0].problem, None);
    let acts = takes.checked(Ok(vec![other(-2), read(-2, None)]));
    assert_eq!(follows(&acts), [vec![0]]);
    let acts = takes.followed(takes.epoch(), &[0], &busy());
    let (fields, _) = logged(&acts, "followed").unwrap();
    assert_eq!(
        (&fields["refused"], &fields["again"]),
        (&refused, &json!(false))
    );
    assert!(!acts.contains(&Act::Check { after_ms: CHECK_MS }));
    let status = takes.status("band");
    assert_eq!(status.tracks[0].problem.as_deref(), Some("busy"));
    let acts = takes.transport(Some(true), 1000.0);
    assert_eq!(fires(&acts), [(1, vec![(185, 0)])]);
    // The next check asks again, twice too.
    takes.transport(Some(false), 2000.0);
    let acts = takes.checked(Ok(vec![other(-2), read(-2, None)]));
    assert_eq!(follows(&acts), [vec![0]]);
    takes.followed(takes.epoch(), &[0], &busy());
    assert_eq!(takes.status("band").tracks[0].problem, None);
}

#[test]
fn a_microphone_that_followed_counts_its_refusals_anew() {
    let mut takes = ready();
    for answer in [Err("busy".to_string()), Ok(()), Err("busy".to_string())] {
        takes.checked(Ok(vec![other(-2), read(-2, None)]));
        takes.followed(takes.epoch(), &[0], &[answer]);
        assert_eq!(takes.status("band").tracks[0].problem, None);
    }
    // And so does another microphone.
    takes.vocal_input(0);
    takes.checked(Ok(vec![other(-2), read(-2, None)]));
    takes.followed(takes.epoch(), &[0], &[Err("busy".into())]);
    assert_eq!(takes.status("band").tracks[0].problem, None);
}

#[test]
fn a_microphone_changed_in_a_song_counts_for_the_next_one_without_a_stop() {
    let mut takes = playing();
    assert_eq!(takes.vocal_input(0), [Act::Check { after_ms: 0 }]);
    assert_eq!(takes.status("band").phase, TakesPhase::Recording);
    takes.fired(
        1,
        &takes.looks(1),
        Some(true),
        &[Ok(false), Ok(false)],
        9,
        1100.0,
    );
    // The next song begins before the check's answer: nothing is fired with
    // the microphone of before.
    takes.position(Some(200.0), 1400.0);
    let acts = takes.position(Some(200.1), 1450.0);
    assert!(fires(&acts).is_empty());
    assert_eq!(stops(&acts), [vec![184, 185]]);
    let acts = takes.checked(Ok(vec![other(-2), read(-2, None)]));
    assert!(fires(&acts).is_empty());
    assert_eq!(follows(&acts), [vec![0]], "the song waits for it");
    let acts = takes.followed(takes.epoch(), &[0], &[Ok(())]);
    assert_eq!(fires(&acts), [(2, vec![(184, 1), (185, 1)])]);
}

#[test]
fn an_answer_of_before_another_change_says_nothing() {
    let mut takes = ready();
    takes.checked(Ok(vec![read(-2, None), other(-2)]));
    takes.vocal_input(1);
    for answer in [Ok(()), Err("busy".to_string())] {
        assert!(takes.followed(takes.epoch(), &[1], &[answer]).is_empty());
    }
    let acts = takes.transport(Some(true), 1000.0);
    assert_eq!(why(&acts, "idle"), "the helper tracks are not read yet");
    let acts = takes.checked(Ok(vec![read(-2, None), read(-2, None)]));
    assert_eq!(fires(&acts).len(), 1);
}

#[test]
fn an_input_follows_only_while_live_stands_or_a_song_waits_for_it() {
    // Live plays with the takes switched off.
    let mut off = ready();
    off.set_switch(Ok(true));
    off.transport(Some(true), 1000.0);
    let one = || Ok(vec![other(-2), read(-2, None)]);
    assert!(follows(&off.checked(one())).is_empty());
    off.transport(Some(false), 2000.0);
    assert_eq!(follows(&off.checked(one())), [vec![0]]);

    // Outside every song; the song begins.
    let mut before = ready();
    before.position(Some(390.0), 500.0);
    before.transport(Some(true), 1000.0);
    assert!(follows(&before.checked(one())).is_empty());
    assert_eq!(follows(&before.position(Some(392.0), 2000.0)), [vec![0]]);

    // A track without a take while the other one records.
    let mut one_lost = ready();
    one_lost.set_arm(0, Err("gone".into()));
    one_lost.transport(Some(true), 1000.0);
    assert!(follows(&one_lost.checked(Ok(vec![other(-2), read(0, None)]))).is_empty());

    // Whether Live plays is not known.
    let mut unheard = ready();
    unheard.transport(None, 1000.0);
    assert!(follows(&unheard.checked(one())).is_empty());
}

#[test]
fn a_running_take_keeps_its_microphone_until_it_is_over() {
    let mut takes = playing();
    assert_eq!(takes.vocal_input(0), [Act::Check { after_ms: 0 }]);
    let acts = takes.checked(Ok(vec![other(0), read(0, None)]));
    assert!(follows(&acts).is_empty());
    let (fields, _) = logged(&acts, "input").unwrap();
    assert_eq!(fields["tracks"][0]["waits"], true);
    let acts = takes.transport(Some(false), 2000.0);
    assert!(follows(&acts).is_empty(), "its stop is not proved yet");
    let acts = takes.checked(Ok(vec![other(0), read(-2, None)]));
    assert!(follows(&acts).is_empty(), "it still runs");
    let acts = takes.checked(Ok(vec![other(-2), read(-2, None)]));
    assert_eq!(follows(&acts), [vec![0]]);
}

#[test]
fn a_vocal_tracks_other_input_is_compared_before_the_next_take() {
    let mut takes = ready();
    assert_eq!(takes.vocal_input(1), [Act::Check { after_ms: 0 }]);
    let acts = takes.transport(Some(true), 1000.0);
    assert_eq!(why(&acts, "idle"), "the helper tracks are not read yet");
    let acts = takes.checked(Ok(vec![read(-2, None), read(-2, None)]));
    assert_eq!(fires(&acts).len(), 1);
    assert!(logged(&acts, "input").is_none(), "nothing differs");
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
            "beats": 1.75, "recorded": true, "sure": true})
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
fn the_record_of_the_end_says_where_the_first_jump_was() {
    // Also when a stop follows the jump at once.
    let mut takes = playing();
    takes.position(Some(101.0), 1500.0);
    takes.position(Some(400.0), 1530.0);
    takes.position(Some(150.0), 1560.0);
    let acts = takes.transport(Some(false), 1570.0);
    let (ended, _) = logged(&acts, "ended").unwrap();
    assert_eq!(
        (&ended["why"], &ended["jump"]),
        (&json!("stop"), &json!(101.0))
    );
    // The next takes have a jump of their own, or none.
    takes.transport(Some(true), UNASKED);
    let acts = takes.transport(Some(false), UNASKED + 100.0);
    assert_eq!(logged(&acts, "ended").unwrap().0["jump"], Value::Null);

    let mut takes = playing();
    takes.position(Some(400.0), 1530.0);
    let acts = takes.position(Some(400.1), 1560.0);
    assert_eq!(logged(&acts, "ended").unwrap().0["jump"], 100.0);
}

#[test]
fn a_take_that_ends_by_itself_after_a_jump_says_so_too() {
    let mut ended = recording(400.0, 299.0);
    ended.recording = Some(false);
    for jump in [None, Some(100.0)] {
        let mut takes = playing();
        if jump.is_some() {
            takes.position(Some(400.0), 1030.0);
        }
        let acts = look(&mut takes, 1, &[ended, recording(400.0, 299.0)]);
        let (early, _) = logged(&acts, "early_end").unwrap();
        assert_eq!(early["jump"], json!(jump));
    }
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
fn a_start_waits_for_the_answer_of_a_fire_that_a_stop_overtook() {
    let started = || {
        let mut takes = playing();
        let shots = takes.looks(1);
        takes.transport(Some(false), 1050.0);
        // Live plays again before the fire is answered: maybe by it.
        assert!(takes.transport(Some(true), 1080.0).is_empty());
        assert!(takes.position(Some(100.1), 1090.0).is_empty());
        (takes, shots)
    };
    let (mut takes, shots) = started();
    let acts = takes.fired(1, &shots, Some(false), &[Ok(false), Ok(false)], 9, 1100.0);
    assert_eq!(acts[0], Act::Halt);
    assert!(
        takes.position(Some(100.2), 1110.0).is_empty(),
        "its own start"
    );

    // It was somebody's start.
    let (mut takes, shots) = started();
    assert!(
        takes
            .fired(1, &shots, Some(true), &[Ok(false), Ok(false)], 9, 1100.0)
            .is_empty()
    );
    assert_eq!(fires(&takes.position(Some(100.2), 1110.0)).len(), 1);

    let (mut takes, _) = started();
    assert!(takes.fire_failed(1, "no answer").is_empty());
    assert_eq!(fires(&takes.position(Some(100.2), 1110.0)).len(), 1);

    // Nor longer than Live's longest answer.
    let (mut takes, _) = started();
    let last = 1000.0 + HALT_MS;
    assert!(takes.position(Some(100.2), last - 1.0).is_empty());
    assert_eq!(fires(&takes.position(Some(100.3), last)).len(), 1);

    // The same with the second fire of a run, into other slots.
    let mut takes = playing();
    let shots = takes.looks(1);
    let acts = takes.fired(1, &shots, Some(true), &[Ok(true), Ok(false)], 9, 1020.0);
    assert_eq!(fires(&acts).len(), 1);
    takes.transport(Some(false), 1050.0);
    assert!(takes.transport(Some(true), 1080.0).is_empty());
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
    takes.transport(Some(true), UNASKED);
    let acts = takes.fired(
        1,
        &shots,
        Some(true),
        &[Err("no".into()), Ok(true)],
        9,
        UNASKED + 500.0,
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
        UNASKED + 500.0,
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
    let acts = takes.transport(Some(true), UNASKED);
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
    takes.transport(Some(true), UNASKED);
    takes.transport(Some(false), UNASKED + 1000.0);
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
fn a_helper_that_comes_back_is_read_before_it_records() {
    let mut takes = ready();
    takes.set_tracks(vec![Err("gone".into()), Ok(185)], Ok(()));
    takes.set_tracks(vec![Ok(190), Ok(185)], Ok(()));
    takes.set_arm(0, Ok(true));
    let acts = takes.transport(Some(true), 1000.0);
    assert_eq!(why(&acts, "idle"), "the helper tracks are not read yet");
    let acts = takes.checked(Ok(vec![read(-2, Some(&[3])), read(-2, None)]));
    assert_eq!(fires(&acts), vec![(1, vec![(190, 3), (185, 0)])]);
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
    let told = log(json!({"step": "switch", "on": false, "error": null}));
    assert_eq!(acts[0], told);
    // It takes the arms along, once (#347).
    assert_eq!(arms(&acts), [(false, vec![184, 185])]);
    assert!(takes.set_switch(Ok(true)).is_empty());
    let acts = takes.set_switch(Err("no listener".into()));
    assert!(arms(&acts).is_empty());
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

/// What was asked of the helpers' arms: on or off, and the tracks.
fn arms(acts: &[Act]) -> Vec<(bool, Vec<u32>)> {
    acts.iter()
        .filter_map(|act| match act {
            Act::Arm { on, tracks } => Some((*on, tracks.iter().map(|(_, t)| *t).collect())),
            _ => None,
        })
        .collect()
}

/// Live's answer for both tracks of [`ready`] to the last arm asked.
fn arm_answer(takes: &mut Takes, on: bool, answers: [Result<bool, String>; 2]) -> Vec<Act> {
    let epoch = takes.epoch();
    takes.armed(on, epoch, &[(0, 184), (1, 185)], &answers)
}

/// [`ready`] with the switch off and both tracks disarmed.
fn off() -> Takes {
    let mut takes = ready();
    assert_eq!(arms(&takes.set_switch(Ok(true))), [(false, vec![184, 185])]);
    arm_answer(&mut takes, false, [Ok(false), Ok(false)]);
    takes
}

#[test]
fn the_switch_arms_the_helper_tracks_and_disarms_them() {
    let mut takes = ready();
    let acts = takes.set_switch(Ok(true));
    assert_eq!(arms(&acts), [(false, vec![184, 185])]);
    let (fields, warn) = logged(&acts, "arm").unwrap();
    assert!(!warn);
    assert_eq!(fields["on"], json!(false));
    assert_eq!(
        fields["tracks"],
        json!(["Vox 1 REC take", "Vox 2 REC take"])
    );
    assert!(arm_answer(&mut takes, false, [Ok(false), Ok(false)]).is_empty());
    // Heard from Live too: nothing more to do, and no problem.
    assert!(takes.set_arm(0, Ok(false)).is_empty());
    let problems = |takes: &Takes| {
        let tracks = takes.status("band").tracks;
        tracks.into_iter().map(|t| t.problem).collect::<Vec<_>>()
    };
    assert_eq!(problems(&takes), [None, None], "off is as it should be");
    let acts = takes.set_switch(Ok(false));
    assert_eq!(arms(&acts), [(true, vec![184, 185])]);
    assert_eq!(problems(&takes), [None, None], "on their way");
    arm_answer(&mut takes, true, [Ok(true), Ok(true)]);
    assert_eq!(fires(&takes.transport(Some(true), 1000.0)).len(), 1);
}

#[test]
fn a_song_waits_for_the_arms_on_their_way() {
    let mut takes = off();
    takes.transport(Some(true), 1000.0);
    let acts = takes.set_switch(Ok(false));
    assert_eq!(arms(&acts).len(), 1);
    assert!(fires(&acts).is_empty());
    assert_eq!(why(&acts, "idle"), "the helper tracks are not read yet");
    // One of them heard before the answer: still no take of one alone.
    assert!(fires(&takes.set_arm(0, Ok(true))).is_empty());
    let acts = arm_answer(&mut takes, true, [Ok(true), Ok(true)]);
    assert_eq!(fires(&acts), [(1, vec![(184, 0), (185, 0)])]);
}

#[test]
fn an_arm_first_heard_is_made_the_switchs_and_one_changed_by_hand_stays() {
    let mut takes = off();
    // A set opened with them on, or a hub that went before it disarmed them.
    takes.offline();
    takes.set_switch(Ok(true));
    assert!(takes.set_arm(0, Ok(true)).is_empty(), "no track yet");
    takes.set_tracks(vec![Ok(184), Ok(185)], Ok(()));
    assert_eq!(arms(&takes.set_arm(0, Ok(true))), [(false, vec![184])]);
    assert!(arms(&takes.set_arm(1, Ok(false))).is_empty(), "off already");
    // Armed by hand later: it is left alone, in both ways.
    assert!(arms(&takes.set_arm(1, Ok(true))).is_empty());
    let mut takes = ready();
    assert!(arms(&takes.set_arm(1, Ok(false))).is_empty());
    let tracks = takes.status("band").tracks;
    assert_eq!(tracks[1].problem.as_deref(), Some("not armed"));
    // A switch nobody can hear changes nothing.
    assert!(arms(&takes.set_switch(Err("gone".into()))).is_empty());
}

#[test]
fn a_running_take_is_over_before_its_track_is_disarmed() {
    let mut takes = playing();
    measured(&mut takes);
    assert!(arms(&takes.set_switch(Ok(true))).is_empty());
    let acts = takes.transport(Some(false), 9000.0);
    assert_eq!(stops(&acts), [vec![184, 185]]);
    assert!(arms(&acts).is_empty(), "the stop is not proved");
    // The first track still holds its clip.
    let acts = takes.checked(Ok(vec![read(0, None), read(-2, None)]));
    assert_eq!(arms(&acts), [(false, vec![185])]);
    let acts = takes.checked(Ok(vec![read(-2, None), read(-2, None)]));
    assert_eq!(arms(&acts), [(false, vec![184])]);
}

#[test]
fn an_arm_live_refuses_is_said_and_asked_for_three_times() {
    let mut takes = off();
    takes.set_switch(Ok(false));
    for no in 1..=ARMS {
        let acts = arm_answer(&mut takes, true, [Err("busy".into()), Ok(true)]);
        let again = no < ARMS;
        let (fields, warn) = logged(&acts, "arm_refused").unwrap();
        assert!(warn);
        assert_eq!(fields["again"], json!(again), "{no}");
        assert_eq!(
            fields["tracks"],
            json!([{"track": "Vox 1 REC take", "why": "busy"}])
        );
        assert_eq!(acts.contains(&Act::Check { after_ms: ARM_MS }), again);
        // The others record meanwhile.
        let tracks = takes.status("band").tracks;
        assert_eq!(tracks[0].problem.as_deref(), Some("not armed"));
        assert_eq!(tracks[1].problem, None);
        let acts = takes.checked(Ok(vec![read(-2, None), read(-2, None)]));
        let asked: &[(bool, Vec<u32>)] = &[(true, vec![184])];
        assert_eq!(arms(&acts), if again { asked } else { &[] }, "{no}");
    }
    // The switch, or another list, begins anew.
    takes.set_switch(Ok(true));
    assert_eq!(arms(&takes.set_switch(Ok(false))), [(true, vec![184, 185])]);
    let acts = arm_answer(&mut takes, true, [Ok(false), Ok(true)]);
    let (fields, _) = logged(&acts, "arm_refused").unwrap();
    assert_eq!(fields["tracks"][0]["why"], "Live left it as it was");
    assert_eq!(fields["again"], json!(true));
}

#[test]
fn the_switch_turned_back_at_once_ends_as_it_stands() {
    let mut takes = ready();
    assert_eq!(arms(&takes.set_switch(Ok(true))), [(false, vec![184, 185])]);
    // The first answer has not come, and Live still tells them armed.
    assert_eq!(arms(&takes.set_switch(Ok(false))), [(true, vec![184, 185])]);
    let acts = arm_answer(&mut takes, false, [Err("busy".into()), Ok(false)]);
    assert!(
        logged(&acts, "arm_refused").is_none(),
        "the later one counts"
    );
    takes.transport(Some(true), 1000.0);
    let acts = arm_answer(&mut takes, true, [Ok(true), Ok(true)]);
    assert_eq!(fires(&acts).len(), 1);
}

#[test]
fn an_answer_of_another_list_is_void() {
    let mut takes = off();
    takes.set_switch(Ok(false));
    let epoch = takes.epoch();
    takes.set_tracks(vec![Ok(190), Ok(191)], Ok(()));
    let both = [(0, 184), (1, 185)];
    let acts = takes.armed(true, epoch, &both, &[Ok(true), Ok(true)]);
    assert!(acts.is_empty());
    assert_eq!(arms(&takes.set_arm(0, Ok(false))), [(true, vec![190])]);
}
