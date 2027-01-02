use fohmixer_proto::layout::{Anchor, Binding, CtrlId};
use fohmixer_proto::listen::{AudioClientMsg, AudioState};
use serde_json::json;

use super::*;

fn target(track: &str) -> Target {
    Target {
        instance: "band".to_string(),
        track: track.to_string(),
        label: track.to_uppercase(),
    }
}

fn start(track: &str) -> Act {
    Act::Send(AudioClientMsg::ListenStart {
        instance: "band".to_string(),
        track: track.to_string(),
    })
}

const PLAY: Act = Act::Line(rules::Act::Play);
const OPEN: Act = Act::Line(rules::Act::Open);
const END: [Act; 2] = [Act::Line(rules::Act::Close), Act::Line(rules::Act::Silence)];

fn again(turn: u32) -> Vec<Act> {
    vec![Act::Line(rules::Act::OpenAgain(turn))]
}

fn binding(anchor: Anchor) -> Binding {
    Binding {
        instance: "band".to_string(),
        anchor,
        path: None,
    }
}

/// A tap on `track`'s detail, its name not known yet: the ask.
fn tap(l: &mut Listen, track: &str) -> u64 {
    let (acts, n) = l.tap(track.to_uppercase(), Can::Play);
    assert_eq!(acts, [PLAY, OPEN]);
    n.expect("an ask")
}

/// A tap on `track`'s detail, answered at once with its track.
fn tap_on(l: &mut Listen, track: &str) {
    let n = tap(l, track);
    assert_eq!(l.answer(n, Some(target(track))), []);
}

fn say(l: &mut Listen, state: AudioState, track: &str) -> Vec<Act> {
    l.status(state, Some("band"), Some(track))
}

/// Listening to `track`, its sound heard.
fn listening(track: &str) -> Listen {
    let mut l = Listen::default();
    tap_on(&mut l, track);
    assert_eq!(l.opened(), [start(track)]);
    assert_eq!(say(&mut l, AudioState::Listening, track), []);
    l.packet(Player::Sounds);
    assert_eq!(state_name(l.phase()), "listening");
    l
}

/// Another channel's detail shown, answered at once.
fn follow_to(l: &mut Listen, track: &str) -> Vec<Act> {
    let n = l.follow(track.to_uppercase()).expect("lit");
    l.answer(n, Some(target(track)))
}

#[test]
fn a_track_by_name_is_known_and_one_by_place_is_read() {
    assert_eq!(
        track_name(&binding(Anchor::Track {
            name: "Vox 1".into()
        })),
        TrackName::Known("Vox 1".into())
    );
    assert_eq!(
        track_name(&binding(Anchor::Return {
            name: "A-Reverb".into()
        })),
        TrackName::Known("A-Reverb".into())
    );
    assert_eq!(
        track_name(&binding(Anchor::TrackAt { index: 3 })),
        TrackName::Read("live_set tracks 3".into())
    );
    assert_eq!(
        track_name(&binding(Anchor::ReturnAt { index: 1 })),
        TrackName::Read("live_set return_tracks 1".into())
    );
    assert_eq!(
        track_name(&binding(Anchor::Master)),
        TrackName::Read("live_set master_track".into())
    );
    let mixers = Anchor::Strip {
        id: "strip:12".into(),
    };
    let id = TrackName::Known("strip:12".into());
    assert_eq!(track_name(&binding(mixers)), id);
    assert_eq!(track_name(&binding(Anchor::Song)), TrackName::None);
    assert_eq!(
        track_name(&binding(Anchor::Ctrl { id: CtrlId::Stage })),
        TrackName::None
    );
}

#[test]
fn a_read_name_is_its_first_slots_text() {
    let ok = Ok(vec![json!({"ok": true, "data": "Vox 1"})]);
    assert_eq!(name_of(&ok), Some("Vox 1".to_string()));
    assert_eq!(name_of(&Ok(vec![json!({"ok": true, "data": ""})])), None);
    assert_eq!(name_of(&Ok(vec![json!({"ok": false, "data": "x"})])), None);
    assert_eq!(name_of(&Ok(vec![json!({"data": "x"})])), None);
    assert_eq!(name_of(&Ok(vec![json!({"ok": true, "data": 3})])), None);
    assert_eq!(name_of(&Ok(Vec::new())), None);
    assert_eq!(name_of(&Err("not connected".into())), None);
}

#[test]
fn a_tap_plays_and_opens_at_once_and_asks_the_hub_when_both_are_there() {
    // The socket first, then the track's name.
    let mut l = Listen::default();
    assert!(!l.is_on());
    let n = tap(&mut l, "Vox 1");
    // Lit while its name is read, the foot naming it.
    assert!(l.is_on());
    assert_eq!(
        (state_name(l.phase()), l.label()),
        ("opening", Some("VOX 1"))
    );
    assert_eq!(l.want(), None);
    assert_eq!(l.opened(), []);
    assert_eq!(l.answer(n, Some(target("Vox 1"))), [start("Vox 1")]);
    assert_eq!(l.want(), Some(&target("Vox 1")));
    // The name first, then the socket.
    let mut l = Listen::default();
    tap_on(&mut l, "Vox 1");
    assert_eq!(l.opened(), [start("Vox 1")]);
    say(&mut l, AudioState::Listening, "Vox 1");
    assert_eq!(state_name(l.phase()), "opening", "no sound yet");
    l.packet(Player::Sounds);
    assert_eq!(
        (state_name(l.phase()), l.label()),
        ("listening", Some("VOX 1"))
    );
}

#[test]
fn a_start_stopped_before_its_tracks_name_is_known_starts_nothing() {
    for is_open in [false, true] {
        let mut l = Listen::default();
        let n = tap(&mut l, "Vox 1");
        if is_open {
            assert_eq!(l.opened(), []);
        }
        // The socket closes, though the hub was asked for nothing on it.
        assert_eq!(l.tap("VOX 1".into(), Can::Play), (END.to_vec(), None));
        assert!(!l.is_on());
        assert_eq!((state_name(l.phase()), l.label()), ("off", Some("VOX 1")));
        // The late answer starts nothing.
        assert_eq!(l.answer(n, Some(target("Vox 1"))), []);
        assert!(!l.is_on());
        assert_eq!(l.want(), None);
        // Nor does it start what is asked for next.
        let next = tap(&mut l, "Vox 2");
        assert_eq!(l.answer(n, Some(target("Vox 1"))), []);
        assert_eq!(l.answer(next, Some(target("Vox 2"))), []);
        assert_eq!(l.opened(), [start("Vox 2")]);
    }
}

#[test]
fn a_second_tap_stops_and_closes() {
    let mut l = listening("Vox 1");
    assert_eq!(l.tap("VOX 1".into(), Can::Play), (END.to_vec(), None));
    assert!(!l.is_on());
    assert_eq!((state_name(l.phase()), l.label()), ("off", Some("VOX 1")));
    // The socket is gone: the next start opens it again.
    tap_on(&mut l, "Vox 2");
    assert_eq!(l.opened(), [start("Vox 2")]);
}

#[test]
fn a_start_with_no_name_ends_it() {
    let mut l = Listen::default();
    let n = tap(&mut l, "Song");
    assert_eq!(l.answer(n, None), END);
    assert!(!l.is_on());
    assert_eq!((state_name(l.phase()), l.label()), ("off", Some("SONG")));
    // Answered once: the same number again does nothing.
    assert_eq!(l.answer(n, Some(target("Vox 1"))), []);
    assert!(!l.is_on());
}

#[test]
fn a_browser_that_cannot_play_is_told_and_nothing_starts() {
    for can in [Can::TooOld, Can::NotSecure] {
        let mut l = Listen::default();
        assert_eq!(l.tap("VOX 1".into(), can), (Vec::new(), None));
        assert!(!l.is_on());
        let shown = (state_name(l.phase()), l.label());
        assert_eq!(shown, ("no_decoder", Some("VOX 1")));
    }
}

#[test]
fn another_channel_is_followed_on_the_same_socket() {
    let mut l = Listen::default();
    // Not listening: a channel change asks nothing.
    assert_eq!(l.follow("VOX 2".into()), None);
    let mut l = listening("Vox 1");
    assert_eq!(follow_to(&mut l, "Keys"), [start("Keys")]);
    assert_eq!(
        (state_name(l.phase()), l.label()),
        ("opening", Some("KEYS"))
    );
    // What is still on its way of the old track changes nothing.
    l.packet(Player::Sounds);
    for state in [
        AudioState::Listening,
        AudioState::NoSource,
        AudioState::Taken,
    ] {
        assert_eq!(say(&mut l, state, "Vox 1"), []);
        l.packet(Player::Sounds);
        assert_eq!(state_name(l.phase()), "opening", "{state:?}");
    }
    say(&mut l, AudioState::Listening, "Keys");
    l.packet(Player::Sounds);
    assert_eq!(state_name(l.phase()), "listening");
}

#[test]
fn a_follow_before_the_socket_opened_starts_once_it_opens() {
    let mut l = Listen::default();
    tap_on(&mut l, "Vox 1");
    assert_eq!(follow_to(&mut l, "Vox 2"), []);
    assert_eq!(l.opened(), [start("Vox 2")]);
}

#[test]
fn only_the_newest_ask_is_answered() {
    // Strip A's name read is slow, strip B's comes first: B is followed and
    // A's late answer is stale (the detail shows B).
    let mut l = listening("Vox 1");
    let a = l.follow("A".into()).unwrap();
    let b = l.follow("B".into()).unwrap();
    assert_eq!(l.answer(b, Some(target("B"))), [start("B")]);
    assert_eq!(l.answer(a, Some(target("A"))), []);
    assert_eq!(l.want(), Some(&target("B")));
    // A follow with no name keeps the track heard.
    let c = l.follow("SONG".into()).unwrap();
    assert_eq!(l.label(), Some("SONG"));
    assert_eq!(l.answer(c, None), []);
    assert_eq!((l.want(), l.label()), (Some(&target("B")), Some("B")));
}

#[test]
fn a_channel_change_while_a_start_waits_starts_the_new_channel() {
    let mut l = Listen::default();
    let a = tap(&mut l, "A");
    let b = l.follow("B".into()).unwrap();
    assert!(l.is_on());
    assert_eq!(l.label(), Some("B"));
    assert_eq!(l.answer(a, Some(target("A"))), []);
    assert_eq!(l.answer(b, Some(target("B"))), []);
    assert_eq!(l.opened(), [start("B")]);
}

#[test]
fn a_stop_voids_a_follow_still_asked() {
    let mut l = listening("Vox 1");
    let n = l.follow("VOX 2".into()).unwrap();
    assert_eq!(l.tap("VOX 2".into(), Can::Play), (END.to_vec(), None));
    assert_eq!(l.answer(n, Some(target("Vox 2"))), []);
    assert!(!l.is_on());
}

#[test]
fn the_same_track_again_keeps_listening_with_its_new_label() {
    let mut l = listening("Vox 1");
    let n = l.follow("LEAD".into()).unwrap();
    let renamed = Target {
        label: "LEAD".to_string(),
        ..target("Vox 1")
    };
    assert_eq!(l.answer(n, Some(renamed)), []);
    assert_eq!(
        (state_name(l.phase()), l.label()),
        ("listening", Some("LEAD"))
    );
    // Another instance's track of the same name is another track.
    let n = l.follow("VOX 1".into()).unwrap();
    let master = Target {
        instance: "master".to_string(),
        ..target("Vox 1")
    };
    assert_eq!(
        l.answer(n, Some(master.clone())),
        [Act::Send(master.start())]
    );
}

#[test]
fn no_source_is_shown_and_the_sound_comes_back() {
    let mut l = listening("Vox 1");
    assert!(!l.knows(AudioState::NoSource));
    say(&mut l, AudioState::NoSource, "Vox 1");
    assert_eq!(state_name(l.phase()), "no_source");
    assert!(l.is_on());
    // It is said every second.
    assert!(l.knows(AudioState::NoSource));
    assert!(!l.knows(AudioState::Listening));
    // Only that the hub is there.
    l.heard();
    assert_eq!(state_name(l.phase()), "no_source");
    say(&mut l, AudioState::Listening, "Vox 1");
    l.packet(Player::Sounds);
    assert_eq!(state_name(l.phase()), "listening");
    // Another instance's status is not ours.
    l.status(AudioState::NoSource, Some("master"), Some("Vox 1"));
    assert_eq!(state_name(l.phase()), "listening");
}

#[test]
fn a_track_that_had_no_sound_from_the_start_is_heard_when_it_comes() {
    let mut l = Listen::default();
    tap_on(&mut l, "Vox 1");
    l.opened();
    say(&mut l, AudioState::NoSource, "Vox 1");
    l.packet(Player::Sounds);
    assert_eq!(state_name(l.phase()), "listening");
}

#[test]
fn what_the_player_says_is_shown() {
    let mut l = listening("Vox 1");
    for (player, name) in [
        (Player::Stopped, "stopped"),
        (Player::Fault, "fault"),
        (Player::Sounds, "listening"),
    ] {
        assert_eq!(l.packet(player), []);
        assert_eq!(state_name(l.phase()), name);
        assert!(l.is_on(), "{name}: a tap ends it");
    }
}

#[test]
fn a_browser_that_never_plays_ends_it_and_names_the_track() {
    // #361: it said that it plays Opus, tried, and never could.
    let mut l = Listen::default();
    tap_on(&mut l, "Vox 1");
    l.opened();
    // What still comes for the track before says nothing of this one.
    assert_eq!(l.packet(Player::Never), []);
    assert!(l.is_on());
    say(&mut l, AudioState::Listening, "Vox 1");
    assert_eq!(l.packet(Player::Never), END);
    assert!(!l.is_on());
    assert_eq!(l.want(), None);
    assert_eq!(
        (state_name(l.phase()), l.label()),
        ("no_decoder", Some("VOX 1"))
    );
    assert_eq!(l.packet(Player::Never), [], "once");
    assert_eq!(l.closed(), [], "and it is not opened again");
}

#[test]
fn taken_ends_it_and_names_the_track() {
    let mut l = listening("Vox 1");
    let n = l.follow("VOX 2".into()).unwrap();
    assert_eq!(say(&mut l, AudioState::Taken, "Vox 1"), END);
    assert!(!l.is_on());
    assert_eq!((state_name(l.phase()), l.label()), ("taken", Some("VOX 1")));
    // The follow asked before is void.
    assert_eq!(l.answer(n, Some(target("Vox 2"))), []);
    // A later status (the socket's last words) changes nothing.
    assert_eq!(l.status(AudioState::Stopped, None, None), []);
    assert_eq!(state_name(l.phase()), "taken");
    assert_eq!(l.closed(), [], "and it is not opened again");
    // The next tap starts afresh, opening the socket.
    tap_on(&mut l, "Vox 1");
}

#[test]
fn refused_ends_it_whatever_it_names() {
    let mut l = listening("Vox 1");
    assert_eq!(l.status(AudioState::Refused, None, None), END);
    assert!(!l.is_on());
    assert_eq!(
        (state_name(l.phase()), l.label()),
        ("refused", Some("VOX 1"))
    );
}

#[test]
fn a_late_refusal_of_a_track_asked_before_a_follow_changes_nothing() {
    let mut l = listening("Vox 1");
    follow_to(&mut l, "Vox 2");
    assert_eq!(say(&mut l, AudioState::Refused, "Vox 1"), []);
    assert!(l.is_on());
    assert_eq!(say(&mut l, AudioState::Refused, "Vox 2"), END);
    assert_eq!(state_name(l.phase()), "refused");
}

#[test]
fn a_status_while_nothing_is_wanted_changes_nothing() {
    let mut l = Listen::default();
    assert_eq!(l.status(AudioState::Refused, None, None), []);
    assert_eq!(state_name(l.phase()), "off");
    // Nor does one before the track's name is known.
    tap(&mut l, "Vox 1");
    assert_eq!(l.status(AudioState::Refused, None, None), []);
    assert_eq!(state_name(l.phase()), "opening");
}

#[test]
fn stopped_changes_nothing_while_listening() {
    let mut l = listening("Vox 1");
    assert_eq!(l.status(AudioState::Stopped, None, None), []);
    assert_eq!(state_name(l.phase()), "listening");
}

#[test]
fn a_lost_socket_opens_again_and_asks_for_the_track_wanted_then() {
    let mut l = listening("Vox 1");
    assert_eq!(l.closed(), again(1));
    assert_eq!((state_name(l.phase()), l.label()), ("lost", Some("VOX 1")));
    assert!(l.is_on());
    // A follow meanwhile waits for the socket, and it still opens again.
    assert_eq!(follow_to(&mut l, "Vox 2"), []);
    assert_eq!(state_name(l.phase()), "lost");
    assert!(l.is_due(1));
    assert!(!l.is_due(0));
    assert_eq!(l.opened(), [start("Vox 2")]);
    // Open again: what comes before the hub's answer is not its sound.
    assert!(!l.is_due(1));
    l.packet(Player::Sounds);
    assert_eq!(state_name(l.phase()), "opening");
    assert_eq!(l.closed(), again(2));
    // A stop meanwhile: none due.
    l.tap("VOX 2".into(), Can::Play);
    assert!(!l.is_due(2));
}

#[test]
fn sockets_that_never_open_end_it_after_three() {
    let mut l = Listen::default();
    tap_on(&mut l, "Vox 1");
    assert_eq!(l.closed(), again(1));
    assert_eq!(l.closed(), again(2));
    assert_eq!(l.closed(), END);
    assert_eq!(
        (state_name(l.phase()), l.label()),
        ("unavailable", Some("VOX 1"))
    );
    assert_eq!(l.want(), None);
    // Once the hub was there, a loss is an outage (a hub restart, a Wi-Fi
    // gap): it keeps trying however long it lasts.
    tap_on(&mut l, "Vox 1");
    l.closed();
    l.closed();
    l.opened();
    l.heard();
    for _ in 0..10 {
        assert!(matches!(
            l.closed()[..],
            [Act::Line(rules::Act::OpenAgain(_))]
        ));
    }
    // A new tap counts afresh.
    l.tap("VOX 1".into(), Can::Play);
    tap_on(&mut l, "Vox 1");
    assert_eq!(l.closed(), again(15));
    assert_eq!(l.closed(), again(16));
    assert_eq!(l.closed(), END);
}

#[test]
fn a_lost_socket_is_opened_once_by_the_answer_or_without_it() {
    let mut l = listening("Vox 1");
    l.closed();
    assert!(l.opens_again(1, true));
    assert!(!l.opens_again(1, true), "the other one comes too late");
    // Nobody is logged in any more: not opened without the answer either.
    l.closed();
    assert!(!l.opens_again(2, false));
    assert!(!l.opens_again(2, true));
    // Stopped meanwhile.
    l.closed();
    l.tap("VOX 1".into(), Can::Play);
    assert!(!l.opens_again(3, true));
}

#[test]
fn a_socket_that_opened_after_the_stop_is_none_for_the_next_tap() {
    let mut l = Listen::default();
    tap_on(&mut l, "Vox 1");
    l.tap("VOX 1".into(), Can::Play);
    assert_eq!(l.opened(), []);
    assert_eq!(state_name(l.phase()), "off");
    tap_on(&mut l, "Vox 2");
    assert_eq!(l.opened(), [start("Vox 2")]);
}

#[test]
fn a_hub_that_says_nothing_is_given_up_after_a_while() {
    // 10 s until its first word, then 3 s from one to the next. That word may
    // come at any time, so it is looked after every 3 s.
    assert_eq!(patience(false, 0.0), Some(3_000));
    assert_eq!(patience(false, 6_999.0), Some(3_000));
    assert_eq!(patience(false, 7_500.0), Some(2_500));
    assert_eq!(patience(false, 9_999.5), Some(1));
    assert_eq!(patience(false, 10_000.0), None);
    assert_eq!(patience(true, 0.0), Some(3_000));
    assert_eq!(patience(true, 1_000.25), Some(2_000));
    assert_eq!(patience(true, 3_000.0), None);
    assert_eq!(patience(true, -5.0), Some(3_000), "a clock that went back");
}

#[test]
fn the_foot_says_what_is_heard_or_why_not() {
    let ended = |why: &str| Phase::Ended(why.to_string());
    for (phase, name, text) in [
        (Phase::Off, "off", None),
        (Phase::Opening, "opening", Some("listening VOX 1")),
        (Phase::Playing, "listening", Some("listening VOX 1")),
        (
            Phase::Silent("no_source".into()),
            "no_source",
            Some("VOX 1: no source"),
        ),
        (
            Phase::Stopped,
            "stopped",
            Some("VOX 1: touch the screen to hear it"),
        ),
        (
            Phase::Fault,
            "fault",
            Some("VOX 1: this browser cannot play it"),
        ),
        (Phase::Lost, "lost", Some("VOX 1: reconnecting")),
        (
            ended("taken"),
            "taken",
            Some("VOX 1: taken by another page"),
        ),
        (ended("refused"), "refused", Some("VOX 1: refused")),
        (
            Phase::TooOld,
            "no_decoder",
            Some("no audio decoder in this browser"),
        ),
        (
            Phase::NotSecure,
            "no_decoder",
            Some("no sound on a page without https"),
        ),
        (
            Phase::NotPlayable,
            "no_decoder",
            Some("VOX 1: this browser cannot play it"),
        ),
        (
            Phase::NoServer,
            "unavailable",
            Some("VOX 1: the hub's Listen does not answer"),
        ),
    ] {
        assert_eq!(state_name(&phase), name);
        assert_eq!(foot_text(&phase, Some("VOX 1")).as_deref(), text, "{name}");
    }
    let unnamed = foot_text(&Phase::Playing, None);
    assert_eq!(unnamed.as_deref(), Some("listening "));
}

#[test]
fn only_the_lift_of_the_finger_that_went_down_is_a_tap() {
    assert!(lift_taps(Some(3), 3, true));
    assert!(!lift_taps(Some(3), 4, true));
    assert!(!lift_taps(None, 3, true));
    assert!(!lift_taps(Some(3), 3, false), "slid off the key");
    let b = (10.0, 20.0, 50.0, 60.0);
    assert!(inside_box(10.0, 20.0, b));
    assert!(inside_box(50.0, 60.0, b));
    assert!(inside_box(30.0, 40.0, b));
    assert!(!inside_box(9.99, 40.0, b));
    assert!(!inside_box(50.01, 40.0, b));
    assert!(!inside_box(30.0, 19.99, b));
    assert!(!inside_box(30.0, 60.01, b));
}

#[test]
fn the_volume_under_a_finger_is_its_place_on_the_slider() {
    assert_eq!(volume_at(50.0, 0.0, 100.0), 0.5);
    assert_eq!(volume_at(30.0, 10.0, 80.0), 0.25);
    assert_eq!(volume_at(-5.0, 0.0, 100.0), 0.0);
    assert_eq!(volume_at(150.0, 0.0, 100.0), 1.0);
    assert_eq!(volume_at(5.0, 0.0, 0.0), 0.0);
    assert_eq!(volume_at(5.0, 0.0, -1.0), 0.0);
    assert_eq!(volume_at(5.0, 0.0, f64::MIN_POSITIVE), 1.0);
}
