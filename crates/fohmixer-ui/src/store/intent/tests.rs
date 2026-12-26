use super::*;
use serde_json::json;

const TARGET: &str = "live_set tracks[name=Hand1 #] mixer_device volume";
const AT: (&str, &str, &str) = ("band", TARGET, "value");

fn key() -> String {
    set_key("band", TARGET, "value")
}

#[test]
fn a_write_is_a_set_with_the_next_sequence_number() {
    let mut intents = Intents::<&str>::default();
    assert!(intents.is_empty());
    let (key, msg) = intents.set(AT, json!(0.5), 1_000.5, false, None);
    assert!(!intents.is_empty());
    assert_eq!(
        key,
        "band|live_set tracks[name=Hand1 #] mixer_device volume|value"
    );
    assert_eq!(
        msg,
        ClientMsg::Set {
            instance: "band".into(),
            target: TARGET.into(),
            prop: "value".into(),
            value: json!(0.5),
            seq: 1,
            t: 1_000.5,
            is_final: false,
        }
    );
    // The sequence is the page's, over every key.
    let (_, mute) = intents.set(
        ("band", "live_set tracks 1", "mute"),
        json!(true),
        1_001.0,
        true,
        None,
    );
    assert!(matches!(
        mute,
        ClientMsg::Set {
            seq: 2,
            is_final: true,
            ..
        }
    ));
    let (_, again) = intents.set(AT, json!(0.6), 1_002.0, true, None);
    assert!(matches!(again, ClientMsg::Set { seq: 3, .. }));
    // One intent per key: the latest.
    assert_eq!(intents.len(), 2);
    assert_eq!(
        intents.open(&key),
        Some(&Intent {
            seq: 3,
            value: json!(0.6),
            t: 1_002.0,
            is_final: true,
        })
    );
}

#[test]
fn an_ack_at_least_as_new_closes_the_intent() {
    let mut intents = Intents::<&str>::default();
    intents.set(AT, json!(0.5), 1.0, false, Some("first"));
    intents.set(AT, json!(0.6), 2.0, false, Some("second"));
    // The ack of seq 1: a newer write is on its way.
    assert_eq!(
        intents.ack(&AckItem::applied(&key(), 1, None)),
        Acked::Stale
    );
    assert_eq!(intents.open(&key()).map(|i| i.seq), Some(2));
    assert_eq!(
        intents.ack(&AckItem::applied(&key(), 2, None)),
        Acked::Confirmed
    );
    assert!(intents.is_empty());
    assert_eq!(
        intents.handler(&key()),
        None,
        "a confirmed write's handler goes"
    );
    // Nothing open: stale.
    assert_eq!(
        intents.ack(&AckItem::applied(&key(), 2, None)),
        Acked::Stale
    );
    // A newer seq than the intent's closes it too.
    intents.set(AT, json!(0.7), 3.0, true, None);
    assert_eq!(
        intents.ack(&AckItem::applied(&key(), 9, Some(json!(0.7)))),
        Acked::Confirmed
    );
    assert!(intents.is_empty());
}

#[test]
fn an_error_fails_with_the_latest_writes_handler() {
    let mut intents = Intents::<&str>::default();
    intents.set(AT, json!(0.4), 1.0, false, Some("old"));
    intents.set(AT, json!(0.5), 2.0, true, Some("flash"));
    assert_eq!(
        intents.ack(&AckItem::failed(&key(), 2, "instance offline")),
        Acked::Failed("instance offline".into(), Some("flash"))
    );
    assert!(intents.is_empty());
    // A write without a handler drops the one before.
    intents.set(AT, json!(0.5), 3.0, false, Some("flash"));
    intents.set(AT, json!(0.6), 4.0, false, None);
    assert_eq!(
        intents.ack(&AckItem::failed(&key(), 4, "refused")),
        Acked::Failed("refused".into(), None)
    );
}

#[test]
fn a_superseded_ack_closes_only_at_its_sequence() {
    let mut intents = Intents::<&str>::default();
    intents.set(AT, json!(0.5), 2.0, false, Some("flash"));
    intents.set(AT, json!(0.6), 3.0, true, Some("flash"));
    // Seq 1 lost to another client, but this page's seq 2 is on its way.
    assert_eq!(intents.ack(&AckItem::superseded(&key(), 1)), Acked::Stale);
    assert_eq!(
        intents.ack(&AckItem::failed(&key(), 1, "late")),
        Acked::Stale
    );
    assert_eq!(intents.len(), 1);
    assert_eq!(
        intents.ack(&AckItem::superseded(&key(), 2)),
        Acked::Superseded
    );
    assert!(intents.is_empty());
    assert_eq!(
        intents.handler(&key()),
        None,
        "a superseded write's handler goes"
    );
    // Another key's ack leaves an intent alone.
    intents.set(AT, json!(0.1), 4.0, true, None);
    assert_eq!(
        intents.ack(&AckItem::applied("band|live_set|tempo", 3, None)),
        Acked::Stale
    );
    assert_eq!(intents.len(), 1);
}

#[test]
fn a_write_the_socket_could_not_take_stays_open_with_its_handler() {
    let mut intents = Intents::<&str>::default();
    let (key, _) = intents.set(AT, json!(0.5), 1.0, true, Some("flash"));
    assert_eq!(intents.open(&key).map(|i| i.seq), Some(1), "still open");
    // A stale ack keeps the handler of the newer write.
    intents.set(AT, json!(0.6), 2.0, true, Some("newer"));
    assert_eq!(intents.ack(&AckItem::failed(&key, 1, "late")), Acked::Stale);
    assert_eq!(
        intents.ack(&AckItem::failed(&key, 2, "refused")),
        Acked::Failed("refused".into(), Some("newer"))
    );
}

#[test]
fn each_state_has_its_name_its_openness_and_its_ghost() {
    let all = [
        State::Confirmed,
        State::Sending,
        State::Unconfirmed,
        State::NotSent,
    ];
    assert_eq!(
        all.map(State::name),
        ["confirmed", "sending", "unconfirmed", "not_sent"]
    );
    assert_eq!(all.map(State::is_open), [false, true, true, true]);
    assert_eq!(all.map(State::shows_ghost), [false, false, true, true]);
}

#[test]
fn a_control_of_several_keys_shows_its_most_urgent_state() {
    use State::*;
    assert_eq!(most_urgent([]), Confirmed);
    assert_eq!(most_urgent([Confirmed, Confirmed]), Confirmed);
    assert_eq!(most_urgent([Confirmed, Sending]), Sending);
    assert_eq!(most_urgent([Sending, Unconfirmed, Confirmed]), Unconfirmed);
    assert_eq!(most_urgent([Unconfirmed, NotSent, Sending]), NotSent);
    assert_eq!(most_urgent([NotSent, Confirmed]), NotSent);
    assert_eq!(most_urgent([Unconfirmed]), Unconfirmed);
}

#[test]
fn the_bounds_are_one_and_two_seconds() {
    assert_eq!(UNCONFIRMED_MS, 1000.0);
    assert_eq!(RESEND_MAX_AGE_MS, 2000.0);
}

#[test]
fn a_release_is_unconfirmed_after_1000_ms_without_its_ack() {
    let mut intents = Intents::<&str>::default();
    assert_eq!(intents.state(&key(), 0.0), State::Confirmed, "no write");
    // A held control's write is on its way however long it waits.
    intents.set(AT, json!(0.5), 100.0, false, None);
    assert_eq!(intents.state(&key(), 100.0), State::Sending);
    assert_eq!(intents.state(&key(), 60_000.0), State::Sending, "held");
    // Let go at 200: 999 ms later it is still sending, 1000 ms later not.
    intents.release(&key(), 200.0);
    assert_eq!(intents.state(&key(), 1_199.0), State::Sending);
    assert_eq!(
        intents.state(&key(), 1_200.0_f64.next_down()),
        State::Sending
    );
    assert_eq!(intents.state(&key(), 1_200.0), State::Unconfirmed);
    assert_eq!(intents.state(&key(), 50_000.0), State::Unconfirmed);
    // A final write (a tap, a release with an unsent move) is let go at
    // its own time.
    let (mute, _) = intents.set(
        ("band", "live_set tracks 1", "mute"),
        json!(true),
        500.0,
        true,
        None,
    );
    assert_eq!(intents.state(&mute, 1_499.0), State::Sending);
    assert_eq!(intents.state(&mute, 1_500.0), State::Unconfirmed);
    // The ack closes it.
    intents.ack(&AckItem::applied(&mute, 2, None));
    assert_eq!(intents.state(&mute, 1_600.0), State::Confirmed);
    assert_eq!(intents.state(&key(), 1_600.0), State::Unconfirmed);
}

#[test]
fn a_release_marks_only_an_open_write_and_only_once() {
    let mut intents = Intents::<&str>::default();
    intents.release(&key(), 50.0);
    assert_eq!(
        intents.state(&key(), 5_000.0),
        State::Confirmed,
        "nothing open"
    );
    assert!(intents.is_empty());
    intents.set(AT, json!(0.5), 100.0, false, None);
    assert_eq!(intents.open(&key()).map(|i| i.is_final), Some(false));
    intents.release(&key(), 200.0);
    intents.release(&key(), 900.0);
    assert_eq!(
        intents.state(&key(), 1_200.0),
        State::Unconfirmed,
        "the first release counts"
    );
    assert_eq!(
        intents.open(&key()).map(|i| i.is_final),
        Some(true),
        "a released write is final"
    );
    // A new touch's move is held again until its own release.
    intents.set(AT, json!(0.6), 1_300.0, false, None);
    assert_eq!(intents.state(&key(), 9_000.0), State::Sending);
}

/// The `set` of `(instance, target, prop)` in `sets`.
fn set_of<'a>(sets: &'a [ClientMsg], prop_of: &str) -> &'a ClientMsg {
    sets.iter()
        .find(|m| matches!(m, ClientMsg::Set { prop, .. } if prop == prop_of))
        .expect("a set of that prop")
}

#[test]
fn an_instance_back_gets_its_held_writes_and_releases_younger_than_2000_ms() {
    let mut intents = Intents::<&str>::default();
    let held_at = ("band", "live_set tracks 1", "panning");
    let (held, _) = intents.set(held_at, json!(-0.2), 10.0, false, None);
    let (young, _) = intents.set(AT, json!(0.6), 20.0, false, Some("flash"));
    intents.release(&young, 1_000.0);
    let (other, _) = intents.set(("master", TARGET, "value"), json!(0.3), 1_000.0, true, None);
    // The band instance is back 1999.x ms after the release.
    let now = 3_000.0_f64.next_down();
    let resend = intents.resend("band", now);
    assert!(resend.not_sent.is_empty());
    assert_eq!(resend.sets.len(), 2, "the master's write waits for its own");
    assert_eq!(
        set_of(&resend.sets, "panning"),
        &ClientMsg::Set {
            instance: "band".into(),
            target: "live_set tracks 1".into(),
            prop: "panning".into(),
            value: json!(-0.2),
            seq: 4,
            t: now,
            is_final: false,
        },
        "a held control's value, as a new set at the time it goes"
    );
    assert_eq!(
        set_of(&resend.sets, "value"),
        &ClientMsg::Set {
            instance: "band".into(),
            target: TARGET.into(),
            prop: "value".into(),
            value: json!(0.6),
            seq: 5,
            t: now,
            is_final: true,
        },
        "a release younger than 2000 ms, final"
    );
    // Only an ack of the new sequence numbers closes them.
    assert_eq!(
        intents.ack(&AckItem::applied(&young, 2, None)),
        Acked::Stale
    );
    assert_eq!(
        intents.ack(&AckItem::applied(&held, 4, None)),
        Acked::Confirmed
    );
    assert_eq!(
        intents.ack(&AckItem::failed(&young, 5, "refused")),
        Acked::Failed("refused".into(), Some("flash"))
    );
    // The master is back: its write goes, numbered after the others.
    let master = intents.resend("master", 1_500.0);
    assert!(matches!(
        master.sets.as_slice(),
        [ClientMsg::Set { seq: 6, .. }]
    ));
    assert_eq!(
        intents.open(&other).map(|i| (i.seq, i.t)),
        Some((6, 1_500.0))
    );
}

#[test]
fn a_release_2000_ms_old_is_not_sent_again_but_kept_until_touched() {
    let mut intents = Intents::<&str>::default();
    let (key, _) = intents.set(AT, json!(0.6), 0.0, true, None);
    let resend = intents.resend("band", 2_000.0);
    assert!(resend.sets.is_empty(), "too old to send blindly (L4)");
    assert_eq!(resend.not_sent, vec![key.clone()]);
    assert_eq!(intents.state(&key, 2_000.0), State::NotSent);
    assert_eq!(intents.state(&key, 1e9), State::NotSent, "until touched");
    assert_eq!(
        intents.open(&key).map(|i| i.seq),
        Some(1),
        "unsent, not renumbered"
    );
    // A later reconnect neither sends it nor counts it again.
    assert_eq!(intents.resend("band", 2_100.0), Resend::default());
    // A touch on a held write (another instance's, under a finger)
    // changes nothing.
    let (held, _) = intents.set(
        ("master", TARGET, "value"),
        json!(0.1),
        2_150.0,
        false,
        None,
    );
    intents.touch(&held);
    assert_eq!(intents.state(&held, 9_000.0), State::Sending);
    let (mute, _) = intents.set(
        ("band", "live_set tracks 1", "mute"),
        json!(true),
        2_200.0,
        true,
        None,
    );
    assert_eq!(intents.len(), 3);
    // A touch on the not-sent control drops it: confirmed (nothing open).
    intents.touch(&key);
    assert_eq!(intents.state(&key, 2_300.0), State::Confirmed);
    assert_eq!(intents.len(), 2);
    // A release just younger than 2000 ms still goes.
    let resend = intents.resend("band", 4_200.0_f64.next_down());
    assert!(resend.not_sent.is_empty());
    assert!(matches!(
        resend.sets.as_slice(),
        [ClientMsg::Set {
            seq: 4,
            is_final: true,
            ..
        }]
    ));
    let resend = intents.resend("band", 4_200.0);
    assert_eq!(
        resend.not_sent,
        vec![mute.clone()],
        "and then it is too old"
    );
    // A new write on a not-sent key replaces it.
    intents.set(
        ("band", "live_set tracks 1", "mute"),
        json!(false),
        5_000.0,
        true,
        None,
    );
    assert_eq!(intents.state(&mute, 5_000.0), State::Sending);
}

#[test]
fn a_touch_holds_an_open_write_again_and_drops_a_not_sent_one_with_its_handler() {
    let mut intents = Intents::<&str>::default();
    // Released at 0, unconfirmed, touched again at 1500 and held still.
    let (key, _) = intents.set(AT, json!(0.6), 0.0, true, Some("flash"));
    assert_eq!(intents.state(&key, 1_500.0), State::Unconfirmed);
    intents.touch(&key);
    assert_eq!(intents.state(&key, 1_500.0), State::Sending, "held again");
    assert_eq!(intents.open(&key).map(|i| i.is_final), Some(false));
    // Back after 5 s with the finger still on it: a held control's
    // value goes (L4), whatever the age of the first release.
    let resend = intents.resend("band", 5_000.0);
    assert!(resend.not_sent.is_empty());
    assert!(matches!(
        resend.sets.as_slice(),
        [ClientMsg::Set {
            seq: 2,
            is_final: false,
            ..
        }]
    ));
    // Its release counts from the new one.
    intents.release(&key, 6_000.0);
    assert_eq!(intents.state(&key, 6_999.0), State::Sending);
    assert_eq!(intents.state(&key, 7_000.0), State::Unconfirmed);
    // A not-sent write is dropped by a touch, with its handler.
    let resend = intents.resend("band", 8_000.0);
    assert_eq!(resend.not_sent, vec![key.clone()]);
    assert_eq!(intents.handler(&key), Some(&"flash"));
    intents.touch(&key);
    assert_eq!(intents.state(&key, 8_000.0), State::Confirmed);
    assert_eq!(intents.handler(&key), None, "its handler goes with it");
    intents.touch(&key);
    assert!(intents.is_empty(), "nothing open: nothing to touch");
}

#[test]
fn a_number_is_the_same_value_within_one_millionth() {
    assert!(same_number(0.0, 0.0));
    assert!(same_number(0.0, 1e-6) && same_number(1e-6, 0.0));
    assert!(!same_number(0.0, 1e-6_f64.next_up()));
    // Live's float32 of a volume.
    assert!(same_number(0.6, 0.6000000238418579));
    assert!(!same_number(0.6, 0.6001));
    // Relative above 1: a frequency of 2000 Hz within 2 mHz.
    assert!(same_number(2000.0, 2000.0015));
    assert!(same_number(-2000.0, -2000.0015));
    assert!(!same_number(2000.0, 2000.0025));
    assert!(!same_number(-2000.0, -2000.0025));
    assert!(!same_number(1.0, -1.0));
}

#[test]
fn a_write_for_the_old_mixer_never_goes_to_the_new_one() {
    // #314: a release still on its way and a held control, at a switch.
    let mut intents = Intents::<&str>::default();
    let (key, _) = intents.set(AT, json!(0.6), 0.0, true, None);
    let (held, _) = intents.set(
        ("band", "live_set tracks 1", "mute"),
        json!(true),
        50.0,
        false,
        None,
    );
    let (other, _) = intents.set(("master", TARGET, "value"), json!(0.1), 60.0, true, None);
    intents.other_mixer("band", 100.0);
    assert_eq!(intents.resend("band", 200.0), Resend::default());
    assert_eq!(intents.state(&key, 200.0), State::NotSent);
    assert_eq!(intents.state(&held, 200.0), State::NotSent);
    assert_eq!(intents.state(&other, 200.0), State::Sending);
    // The finger moves on: that goes to the new mixer.
    intents.set(
        ("band", "live_set tracks 1", "mute"),
        json!(false),
        300.0,
        false,
        None,
    );
    assert_eq!(intents.resend("band", 400.0).sets.len(), 1);
}

#[test]
fn a_write_by_old_track_numbers_is_dropped() {
    // #329: the numbers are other strips' now, so nothing of it may show.
    let mut intents = Intents::<&str>::default();
    let (key, _) = intents.set(AT, json!(0.6), 0.0, true, Some("flash"));
    let (other, _) = intents.set(("master", TARGET, "value"), json!(0.1), 60.0, true, None);
    intents.forget("band");
    assert_eq!(intents.state(&key, 200.0), State::Confirmed);
    assert_eq!(intents.handler(&key), None);
    assert_eq!(intents.resend("band", 200.0), Resend::default());
    assert_eq!(intents.state(&other, 200.0), State::Sending);
}

#[test]
fn a_not_sent_write_live_already_holds_is_closed_by_its_value() {
    let mut intents = Intents::<&str>::default();
    let (key, _) = intents.set(AT, json!(0.6), 0.0, true, Some("flash"));
    // While it is on its way only its ack closes it.
    intents.live_value(&key, &json!(0.6));
    assert_eq!(intents.state(&key, 10.0), State::Sending);
    intents.resend("band", 2_000.0);
    assert_eq!(intents.state(&key, 2_000.0), State::NotSent);
    // Another value: the release never reached Live.
    intents.live_value(&key, &json!(0.5));
    intents.live_value("band|live_set tracks 1|mute", &json!(0.6));
    assert_eq!(intents.state(&key, 2_000.0), State::NotSent);
    // Live's float32 of it: the hub applied it before the link went.
    intents.live_value(&key, &json!(0.6000000238418579));
    assert_eq!(intents.state(&key, 2_000.0), State::Confirmed);
    assert_eq!(intents.handler(&key), None);
    // A flag is the same value only exactly.
    let (mute, _) = intents.set(
        ("band", "live_set tracks 1", "mute"),
        json!(true),
        0.0,
        true,
        None,
    );
    intents.resend("band", 2_000.0);
    intents.live_value(&mute, &json!(false));
    intents.live_value(&mute, &json!(1));
    assert_eq!(intents.state(&mute, 2_000.0), State::NotSent);
    intents.live_value(&mute, &json!(true));
    assert_eq!(intents.state(&mute, 2_000.0), State::Confirmed);
}

#[test]
fn the_recorder_hears_a_release_turn_unconfirmed_once_at_its_release_plus_1000_ms() {
    let mut intents = Intents::<&str>::default();
    let (key, _) = intents.set(AT, json!(0.5), 1_000.0, true, None);
    let (held, _) = intents.set(
        ("band", TARGET, "panning"),
        json!(0.2),
        1_000.0,
        false,
        None,
    );
    assert_eq!(intents.changes(1_999.0), Vec::<Change>::new(), "not yet");
    assert_eq!(
        intents.changes(2_000.0_f64.next_down()),
        Vec::<Change>::new()
    );
    let turned = |at: f64| Change {
        key: key.clone(),
        seq: 1,
        at,
        state: State::Unconfirmed,
    };
    assert_eq!(
        intents.changes(2_000.0),
        vec![turned(2_000.0)],
        "at its release + 1 s"
    );
    assert_eq!(intents.changes(2_100.0), Vec::<Change>::new(), "once");
    assert_eq!(
        intents.state(&held, 60_000.0),
        State::Sending,
        "a held write never turns unconfirmed"
    );
    // A touch holds it again; its next release turns unconfirmed again.
    intents.touch(&key);
    assert_eq!(intents.changes(9_000.0), Vec::<Change>::new(), "held");
    intents.release(&key, 9_000.0);
    assert_eq!(intents.changes(9_500.0), Vec::<Change>::new());
    assert_eq!(
        intents.changes(10_050.0),
        vec![turned(10_000.0)],
        "read at the tick after it, timed at the turn"
    );
}

#[test]
fn the_recorder_hears_a_write_not_sent_again_at_the_resend_that_kept_it() {
    let mut intents = Intents::<&str>::default();
    let (key, _) = intents.set(AT, json!(0.5), 1_000.0, true, None);
    assert_eq!(intents.changes(2_500.0).len(), 1, "unconfirmed first");
    let resend = intents.resend("band", 3_500.0);
    assert_eq!(resend.not_sent, vec![key.clone()]);
    assert_eq!(
        intents.changes(3_600.0),
        vec![Change {
            key: key.clone(),
            seq: 1,
            at: 3_500.0,
            state: State::NotSent,
        }]
    );
    assert_eq!(intents.changes(9_000.0), Vec::<Change>::new(), "once");
    // A write sent again (younger than 2 s) is no change; its ack closes it.
    let mut intents = Intents::<&str>::default();
    let (key, _) = intents.set(AT, json!(0.5), 1_000.0, true, None);
    let resend = intents.resend("band", 1_500.0);
    assert_eq!(resend.sets.len(), 1);
    assert_eq!(intents.changes(1_600.0), Vec::<Change>::new());
    let _ = intents.ack(&AckItem::applied(&key, 2, Some(json!(0.5))));
    assert_eq!(intents.changes(5_000.0), Vec::<Change>::new(), "closed");
}

#[test]
fn writes_with_their_own_values_go_in_one_sets() {
    // #130: a linked fader's move, each write its own value.
    let mut intents = Intents::<&str>::default();
    let st = ("band", "live_set tracks 4 mixer_device volume", "value");
    let pa = ("band", "live_set tracks 5 mixer_device volume", "value");
    let (keys, msg) = intents.set_each(
        vec![(st, json!(0.7), None), (pa, json!(0.5), None)],
        10.0,
        false,
    );
    assert_eq!(
        keys,
        vec![
            "band|live_set tracks 4 mixer_device volume|value",
            "band|live_set tracks 5 mixer_device volume|value"
        ]
    );
    let ClientMsg::Sets { sets } = msg else {
        panic!("{msg:?}")
    };
    assert_eq!(
        sets.iter()
            .map(|s| (s.seq, s.value.clone(), s.is_final, s.t))
            .collect::<Vec<_>>(),
        vec![(1, json!(0.7), false, 10.0), (2, json!(0.5), false, 10.0)]
    );
    assert_eq!(
        intents.open(&keys[1]).map(|w| w.value.clone()),
        Some(json!(0.5))
    );
}

#[test]
fn a_linked_mutes_writes_go_as_one_sets_message_each_its_own_intent() {
    // #127: each target a write of its own key, sequence number and
    // handler; one `sets` message carries them all.
    let mut intents = Intents::<&str>::default();
    let (_, before) = intents.set(AT, json!(0.5), 1_000.0, false, None);
    assert!(matches!(before, ClientMsg::Set { seq: 1, .. }));
    let (keys, msg) = intents.set_together(
        vec![
            (("band", "live_set tracks 3", "mute"), Some("own")),
            (
                ("band", "live_set return_tracks 1", "mute"),
                Some("partner"),
            ),
        ],
        &json!(true),
        1_001.5,
        true,
    );
    let own = set_key("band", "live_set tracks 3", "mute");
    let partner = set_key("band", "live_set return_tracks 1", "mute");
    assert_eq!(keys, vec![own.clone(), partner.clone()]);
    let item = |target: &str, seq: u64| SetItem {
        instance: "band".into(),
        target: target.into(),
        prop: "mute".into(),
        value: json!(true),
        seq,
        t: 1_001.5,
        is_final: true,
    };
    assert_eq!(
        msg,
        ClientMsg::Sets {
            sets: vec![
                item("live_set tracks 3", 2),
                item("live_set return_tracks 1", 3)
            ]
        }
    );
    assert_eq!(intents.len(), 3);
    assert_eq!(intents.handler(&own), Some(&"own"));
    assert_eq!(intents.handler(&partner), Some(&"partner"));
    // Acked each on its own: one failed, the other confirmed.
    assert_eq!(
        intents.ack(&AckItem::failed(&partner, 3, "refused")),
        Acked::Failed("refused".into(), Some("partner"))
    );
    assert_eq!(intents.state(&own, 1_002.0), State::Sending);
    assert_eq!(
        intents.ack(&AckItem::applied(&own, 2, None)),
        Acked::Confirmed
    );
    assert_eq!(intents.len(), 1);
}

#[test]
fn an_instances_writes_sent_again_go_as_one_sets_message() {
    // #127 review M1: a linked mute's tap sent again after a reconnect
    // still reaches Live in one batch: the instance's writes go again as
    // ONE `sets`, each with its new sequence number.
    let mut intents = Intents::<&str>::default();
    let (_, tapped) = intents.set_together(
        vec![
            (("band", "live_set tracks 3", "mute"), Some("own")),
            (
                ("band", "live_set return_tracks 1", "mute"),
                Some("partner"),
            ),
        ],
        &json!(true),
        1_000.0,
        true,
    );
    assert!(matches!(tapped, ClientMsg::Sets { .. }));
    let (_, _) = intents.set(("master", TARGET, "value"), json!(0.3), 1_000.0, true, None);
    let resend = intents.resend("band", 1_500.0);
    assert_eq!(resend.sets.len(), 2, "the master's write waits for its own");
    let item = |target: &str, seq: u64| SetItem {
        instance: "band".into(),
        target: target.into(),
        prop: "mute".into(),
        value: json!(true),
        seq,
        t: 1_500.0,
        is_final: true,
    };
    assert_eq!(
        resend.messages(),
        vec![ClientMsg::Sets {
            sets: vec![
                item("live_set return_tracks 1", 4),
                item("live_set tracks 3", 5)
            ]
        }]
    );
    // Each acked on its own, as before.
    let own = set_key("band", "live_set tracks 3", "mute");
    assert_eq!(
        intents.ack(&AckItem::failed(&own, 5, "refused")),
        Acked::Failed("refused".into(), Some("own"))
    );
    // One write alone goes as a `sets` of one; nothing to send, no message.
    let master = intents.resend("master", 1_600.0);
    assert!(matches!(
        master.messages().as_slice(),
        [ClientMsg::Sets { sets }] if sets.len() == 1 && sets[0].seq == 6
    ));
    assert_eq!(
        intents.resend("nowhere", 1_700.0).messages(),
        Vec::<ClientMsg>::new()
    );
}

#[test]
fn more_writes_sent_again_than_a_sets_takes_go_as_several() {
    // #127 review M3: a `sets` carries at most MAX_SETS writes (the hub
    // refuses the rest), so a resend of more goes as several, in order.
    // Track numbers of three digits: a key's target is canonical (`09` is
    // `9`), so these keys sort as they were written.
    use fohmixer_proto::client::MAX_SETS;
    let target = |i: usize| format!("live_set tracks {}", 100 + i);
    let mut intents = Intents::<&str>::default();
    for i in 0..=MAX_SETS {
        intents.set(
            ("band", &target(i), "mute"),
            json!(true),
            1_000.0,
            true,
            None,
        );
    }
    let messages = intents.resend("band", 1_500.0).messages();
    let sizes: Vec<usize> = messages
        .iter()
        .map(|m| match m {
            ClientMsg::Sets { sets } => sets.len(),
            _ => 0,
        })
        .collect();
    assert_eq!(sizes, vec![MAX_SETS, 1]);
    let targets: Vec<Vec<String>> = messages
        .iter()
        .map(|m| match m {
            ClientMsg::Sets { sets } => sets.iter().map(|s| s.target.clone()).collect(),
            _ => Vec::new(),
        })
        .collect();
    assert_eq!(targets[0], (0..MAX_SETS).map(target).collect::<Vec<_>>());
    assert_eq!(targets[1], vec![target(MAX_SETS)]);
}
