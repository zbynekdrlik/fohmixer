use std::collections::{BTreeMap as Map, BTreeSet};

use fohmixer_proto::songmap::{Cue, build};
use tokio::sync::mpsc::UnboundedReceiver;

use super::super::RouterIo;
use super::super::tests::records;
use super::wire::{SHOT, input_of, input_reads, one_time};
use super::*;
use crate::config::TakesPair;
use crate::live::client::{Asked, LiveError, Script, scripted};
use crate::rules::HubState;
use crate::rules::takes::Seen;

fn ok(data: Value) -> Value {
    json!({"ok": true, "data": data})
}

fn no(error: &str) -> Value {
    json!({"ok": false, "error": error})
}

fn cfg() -> TakesCfg {
    TakesCfg {
        instance: "band".into(),
        switch: "TAKES #".into(),
        pairs: vec![TakesPair {
            vocal: "Vox 1".into(),
            helper: "Vox 1 REC take".into(),
        }],
    }
}

struct Rig {
    router: Router,
    own: UnboundedReceiver<RouterMsg>,
    records: std::sync::mpsc::Receiver<Value>,
    script: Script,
}

/// A router with the rule, its `band` Live answered by the test.
fn rig(dir: &std::path::Path) -> Rig {
    let (live, script) = scripted("band");
    let (tx, own) = tokio::sync::mpsc::unbounded_channel();
    let (events, records) = crate::events::EventLog::channel(1024);
    let mut router = Router::new(
        Map::from([("band".to_string(), live)]),
        HubState::default(),
        dir.to_path_buf(),
        RouterIo { tx, events },
    )
    .with_takes(Some(cfg()));
    router.states.get_mut("band").expect("band").online = true;
    Rig {
        router,
        own,
        records,
        script,
    }
}

impl Rig {
    fn io(&self) -> &TakesIo {
        self.router.takes.as_ref().unwrap()
    }

    /// The next message of the takes' own, handed to the router; one that
    /// never comes fails the test.
    async fn turn(&mut self) {
        loop {
            let next = tokio::time::timeout(Duration::from_secs(60), self.own.recv());
            let msg = next.await.expect("a message in time").expect("a message");
            if let RouterMsg::Takes(msg) = msg {
                return self.router.takes_msg(msg);
            }
        }
    }

    /// The next call a task makes to Live.
    async fn asked(&mut self) -> Asked {
        for _ in 0..1000 {
            if let Some(asked) = self.script.try_call() {
                return asked;
            }
            tokio::task::yield_now().await;
        }
        panic!("no call came");
    }

    fn list(&mut self, names: &[&str]) {
        let list: Vec<Value> = names.iter().map(|n| json!({"name": n})).collect();
        let key = hub_key("band", SONG, TRACKS, false);
        self.router.reverb.lists.insert(key, Value::from(list));
        self.router.takes_lists();
    }

    /// Hands a value of `target` `prop` to the rule as the flush does.
    fn heard(&mut self, target: &str, prop: &str, value: Option<Value>, error: Option<&str>) {
        self.router.takes_delivery(vec![ValueItem {
            sub: hub_key("band", target, prop, false),
            value,
            display: None,
            error: error.map(str::to_string),
        }]);
    }

    fn keys(&self) -> Vec<String> {
        self.io().subs.keys().cloned().collect()
    }

    fn steps(&self, step: &str) -> Vec<Value> {
        records(&self.records)
            .into_iter()
            .filter(|r| r["step"] == step)
            .collect()
    }

    /// Everything known: the tracks found and read (slots 0 and 1 empty),
    /// the switch on, one song from beat 0, Live standing there.
    async fn ready(&mut self) {
        self.router.takes_connected("band");
        self.list(&["TAKES #", "Vox 1", "Vox 1 REC take"]);
        self.turn().await;
        let first = self.asked().await;
        assert_eq!(first.commands, pair_reads(2, 1, true));
        first.answer(checked_slots("3", 2));
        let slots = self.asked().await;
        assert_eq!(
            slots.commands,
            [
                get("live_set tracks 2 clip_slots 0", "has_clip"),
                get("live_set tracks 2 clip_slots 1", "has_clip")
            ]
        );
        slots.answer(vec![ok(json!(false)), ok(json!(false))]);
        self.turn().await;
        self.heard(SONG, "record_mode", Some(json!(false)), None);
        self.heard(SONG, SONG_TIME, Some(json!(1.0)), None);
        self.heard(SONG, TEMPO, Some(json!(120.0)), None);
        self.heard("live_set tracks 2", "arm", Some(json!(true)), None);
        let map = build(
            &[Cue {
                name: "001 One {C 120}".into(),
                time: Some(0.0),
            }],
            &[],
        );
        let acts = self
            .router
            .takes
            .as_mut()
            .unwrap()
            .rule
            .set_songs(songs_of(&map));
        self.router.takes_do(acts);
        self.heard("live_set tracks 0", "mute", Some(json!(false)), None);
        // The switch reads the tracks again.
        self.turn().await;
        self.asked().await.answer(checked_slots("3", 2));
        self.asked()
            .await
            .answer(vec![ok(json!(false)), ok(json!(false))]);
        self.turn().await;
    }
}

/// A pair's first answers: the helper's input `channel` (the vocal's is 3),
/// nothing playing, `slots` slots.
fn checked_slots(channel: &str, slots: usize) -> Vec<Value> {
    let slot = json!({"$obj": true, "path": "live_set tracks 2 clip_slots 0", "name": "",
        "id": "1", "class": "ClipSlot"});
    vec![
        ok(json!("Ext. In")),
        ok(json!(channel)),
        ok(json!("Ext. In")),
        ok(json!("3")),
        ok(json!(-2)),
        ok(Value::from(vec![slot; slots])),
    ]
}

fn shot() -> Shot {
    Shot {
        helper: 0,
        track: 2,
        slot: 0,
    }
}

#[test]
fn the_commands_are_lives_own_calls_without_quantization() {
    let commands = fire_commands(&[shot()]);
    assert_eq!(
        commands,
        [
            json!({"target": "live_set", "name": "get_prop", "args": {"prop": "is_playing"}}),
            json!({"target": "live_set tracks 2 clip_slots 0", "name": "get_prop",
                "args": {"prop": "has_clip"}}),
            json!({"target": "live_set tracks 2 clip_slots 0", "name": "fire", "args": {
                "launch_quantization": {"$enum": "Live.Song.Quantization.q_no_q"},
                "force_legato": false}}),
        ]
    );
    assert_eq!(
        stop_command(2),
        json!({"target": "live_set tracks 2", "name": "stop_all_clips", "args": [false]})
    );
    let clip = "live_set tracks 2 clip_slots 0 clip";
    assert_eq!(
        look_commands(&[shot()]),
        [
            get("live_set", "is_playing"),
            get("live_set", "back_to_arranger"),
            get("live_set", "current_song_time"),
            get(clip, "playing_position"),
            get("live_set", "current_song_time"),
            get(clip, "is_recording"),
            get(clip, "is_playing"),
        ]
    );
    let reads = pair_reads(2, 1, false);
    assert_eq!(reads.len(), 5);
    assert_eq!(
        reads[0],
        get("live_set tracks 2 input_routing_type", "display_name")
    );
    assert_eq!(
        reads[3],
        get("live_set tracks 1 input_routing_channel", "display_name")
    );
}

#[test]
fn an_input_is_read_against_the_vocal_tracks() {
    let slots = |helper: Value, vocal: Value| {
        let ext = || ok(json!("Ext. In"));
        vec![ext(), helper, ext(), vocal]
    };
    let three = || ok(json!("3"));
    let same = slots(three(), three());
    assert_eq!(input_against(&same, Ok(())), Input::Same);
    assert_eq!(
        input_against(&same, Err("two tracks".into())),
        Input::Failed("two tracks".into())
    );
    assert_eq!(
        input_against(&slots(ok(json!("4")), three()), Ok(())),
        Input::Other("its input Ext. In 4 is not the vocal track's Ext. In 3".into())
    );
    let failed = |slots: &[Value]| match input_against(slots, Ok(())) {
        Input::Failed(why) => why,
        other => panic!("{other:?}"),
    };
    assert!(failed(&slots(no("gone"), three())).starts_with("its input did not read"));
    assert!(failed(&slots(three(), no("gone"))).starts_with("the vocal track: "));
    assert!(failed(&same[..3]).starts_with("the vocal track: "));
}

#[test]
fn an_input_is_set_to_the_vocal_tracks_own_and_both_are_read_back() {
    let commands = follow_commands(&[(184, 15), (186, 17)]);
    assert_eq!(commands.len(), 2 * 6);
    assert_eq!(
        commands[..2],
        ["input_routing_type", "input_routing_channel"].map(|of| json!({
            "target": "live_set tracks 184", "name": "set_prop",
            "args": {"prop": of, "value": {"path": format!("live_set tracks 15 {of}")}}}))
    );
    assert_eq!(commands[2..4], input_reads(184));
    assert_eq!(commands[4..6], input_reads(15));
    assert_eq!(commands[6]["target"], "live_set tracks 186");

    let read = |helper: &str| {
        let ext = || ok(json!("Ext. In"));
        let set = || ok(Value::Null);
        vec![
            set(),
            set(),
            ext(),
            ok(json!(helper)),
            ext(),
            ok(json!("3")),
        ]
    };
    let mut refused = read("3");
    refused[1] = no("not here");
    let slots = [read("3"), read("4"), refused].concat();
    let each = follow_answers(4, &slots);
    assert_eq!(each[0], Ok(()));
    assert!(each[1].as_ref().unwrap_err().contains("Ext. In 4"));
    assert!(each[2].as_ref().unwrap_err().contains("not here"));
    assert_eq!(each[3], Err("no answer".to_string()));
}

#[test]
fn an_arm_is_set_and_read_back_track_by_track() {
    assert_eq!(
        arm_commands(&[(0, 184), (1, 185)], true),
        [184, 185]
            .map(|track| format!("live_set tracks {track}"))
            .iter()
            .flat_map(|track| [
                json!({"target": track, "name": "set_prop",
                    "args": {"prop": "arm", "value": true}}),
                json!({"target": track, "name": "get_prop", "args": {"prop": "arm"}}),
            ])
            .collect::<Vec<_>>()
    );
    let answers = [
        ok(Value::Null),
        ok(json!(true)),
        no("cannot be armed"),
        ok(json!(false)),
        ok(Value::Null),
        ok(json!("?")),
    ];
    let read = arm_answers(4, &answers);
    assert_eq!(read[0], Ok(true));
    assert!(read[1].as_ref().unwrap_err().contains("cannot be armed"));
    assert_eq!(read[2], Err("its arm did not read".to_string()));
    assert_eq!(read[3], Err("no answer".to_string()));
}

#[test]
fn a_fires_answers_are_read_slot_by_slot() {
    let shot = |plays: Value, has: Value, fire: Value| [plays, has, fire];
    let on = || ok(json!(true));
    let gone = || no("no such slot");
    let slots = [
        shot(on(), ok(json!(false)), ok(Value::Null)),
        shot(on(), ok(json!(true)), ok(Value::Null)),
        shot(on(), ok(json!(false)), no("cannot fire")),
        shot(on(), gone(), gone()),
    ]
    .concat();
    let (played, each) = fire_answers(5, &slots);
    assert_eq!(played, Some(true));
    assert_eq!(
        each,
        [
            Ok(false),
            Ok(true),
            Err("cannot fire".into()),
            Err("no such slot".into()),
            Err("no answer".into())
        ]
    );
    // Live stopped between two shots of one batch.
    let slots = [
        shot(on(), ok(json!(false)), ok(Value::Null)),
        shot(ok(json!(false)), ok(json!(false)), ok(Value::Null)),
    ]
    .concat();
    assert_eq!(fire_answers(2, &slots).0, Some(false));
    // A refused fire started nothing.
    let slots = [
        shot(on(), ok(json!(false)), ok(Value::Null)),
        shot(ok(json!(false)), ok(json!(false)), no("cannot fire")),
    ]
    .concat();
    assert_eq!(fire_answers(2, &slots).0, Some(true));
    assert_eq!(fire_answers(1, &slots[SHOT..]).0, Some(true));
    assert_eq!(fire_answers(0, &[]), (None, vec![]));
}

#[test]
fn a_looks_answers_are_read_clip_by_clip() {
    let look = |before: f64, after: f64| {
        [
            ok(json!(before)),
            ok(json!(0.5)),
            ok(json!(after)),
            ok(json!(true)),
            ok(json!(false)),
        ]
    };
    let empty = [
        ok(json!(10.5)),
        no("no clip"),
        ok(json!(10.5)),
        no("no clip"),
        no("no clip"),
    ];
    let slots: Vec<Value> = [ok(json!(true)), ok(json!(false))]
        .into_iter()
        .chain(look(10.5, 10.5))
        .chain(look(10.5, 10.52))
        .chain(empty)
        .collect();
    let (played, back, seen) = look_answers(&slots);
    assert_eq!((played, back), (Some(true), Some(false)));
    let of = |time, position, recording, playing| Seen {
        time,
        position,
        recording,
        playing,
    };
    assert_eq!(
        seen,
        [
            of(Some(10.5), Some(0.5), Some(true), Some(false)),
            // Read over two of Live's ticks: no time belongs to the position.
            of(None, Some(0.5), Some(true), Some(false)),
            of(Some(10.5), None, None, None),
        ]
    );
}

#[test]
fn the_song_time_counts_only_when_it_stood_still() {
    assert_eq!(one_time(Some(0.0), Some(1e-4)), Some(0.0));
    assert_eq!(one_time(Some(0.0), Some(1.1e-4)), None);
    assert_eq!(one_time(Some(8.0), Some(4.0)), None, "a jump back");
    assert_eq!(one_time(None, Some(4.0)), None);
    assert_eq!(one_time(Some(4.0), None), None);
}

#[test]
fn a_slot_is_empty_only_when_live_says_so() {
    let slots = [
        ok(json!(false)),
        ok(json!(true)),
        no("gone"),
        ok(json!(false)),
    ];
    assert_eq!(empty_of(&slots), BTreeSet::from([0, 3]));
    assert_eq!(
        input_of(&[ok(json!("Ext. In")), no("gone")]),
        Err("its input did not read: gone".into())
    );
}

#[tokio::test(start_paused = true)]
async fn a_start_fires_the_slot_looks_at_it_names_it_and_a_stop_ends_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    rig.ready().await;
    let _ = records(&rig.records);
    rig.router.takes_transport("other", Some(true));
    assert!(rig.script.try_call().is_none(), "another instance's start");
    rig.router.takes_transport("band", Some(true));
    // The fire is queued in the same turn.
    let fire = rig.script.try_call().expect("the fire");
    assert_eq!(fire.commands, fire_commands(&[shot()]));
    fire.answer(vec![ok(json!(true)), ok(json!(false)), ok(Value::Null)]);
    rig.turn().await;
    for _ in 0..5 {
        rig.turn().await;
        let look = rig.asked().await;
        assert_eq!(look.commands, look_commands(&[shot()]));
        look.answer(vec![
            ok(json!(true)),
            ok(json!(true)),
            ok(json!(3.0)),
            ok(json!(1.75)),
            ok(json!(3.0)),
            ok(json!(true)),
            ok(json!(true)),
        ]);
        rig.turn().await;
    }
    let name = rig.asked().await;
    assert_eq!(
        name.commands,
        [
            json!({"target": "live_set tracks 2 clip_slots 0 clip", "name": "set_prop",
            "args": {"prop": "name", "value": "001 One @1.25"}})
        ]
    );
    let status = rig.router.takes_status().unwrap();
    assert_eq!(status.instance, "band");
    assert!(status.tracks[0].recording);
    // Live refuses the name: written three times, each refusal said.
    name.answer(vec![no("busy")]);
    let mut names = 1;
    let until = tokio::time::Instant::now() + Duration::from_millis(10 * RETRY_MS);
    while tokio::time::Instant::now() < until {
        rig.turn().await;
        while let Some(asked) = rig.script.try_call() {
            if asked.commands[0]["name"] == "set_prop" {
                names += 1;
                asked.answer(vec![no("busy")]);
            }
        }
    }
    assert_eq!(names, 3);
    let said: Vec<Value> = rig
        .steps("failed")
        .into_iter()
        .map(|r| r["what"].clone())
        .filter(|what| what != "look")
        .collect();
    assert_eq!(said, ["name 1/3", "name 2/3", "name 3/3"]);
    rig.router.takes_transport("band", Some(false));
    let stop = rig.script.try_call().expect("the stop");
    assert_eq!(stop.commands, [stop_command(2)]);
    stop.answer(vec![no("no such track")]);
    let mut failed = Vec::new();
    while !failed.contains(&json!("stop_all_clips")) {
        rig.turn().await;
        failed.extend(rig.steps("failed").iter().map(|r| r["what"].clone()));
    }
}

#[test]
fn a_missing_track_of_any_kind_warns() {
    let warns = |switch, helper, vocal| match tracks_log(switch, &[Some(4), helper], &[vocal]) {
        Act::Log { warn, .. } => warn,
        other => panic!("{other:?}"),
    };
    assert!(!warns(Some(1), Some(2), Ok(3)));
    assert!(warns(None, Some(2), Ok(3)));
    assert!(warns(Some(1), None, Ok(3)));
    assert!(warns(Some(1), Some(2), Err("gone".into())));
}

#[test]
fn the_hubs_clock_is_the_walls() {
    assert!(now_ms() > 1.7e12);
}

#[tokio::test(start_paused = true)]
async fn the_values_are_followed_by_name_and_a_failed_one_is_made_afresh() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    rig.router.takes_connected("other");
    assert!(rig.keys().is_empty());
    rig.router.takes_connected("band");
    assert_eq!(rig.keys().len(), 3, "the set's values");
    rig.list(&["TAKES #", "Vox 1", "Vox 1 REC take"]);
    let arm = |track: u32| hub_key("band", &track_target(track), "arm", false);
    assert!(rig.keys().contains(&arm(2)));
    assert!(
        rig.keys()
            .contains(&hub_key("band", "live_set tracks 0", "mute", false))
    );
    // A track inserted above: the helper's arm is followed at its place.
    rig.list(&["TAKES #", "New", "Vox 1", "Vox 1 REC take"]);
    assert!(rig.keys().contains(&arm(3)) && !rig.keys().contains(&arm(2)));
    assert_eq!(rig.keys().len(), 7, "the vocal track's two input boxes too");
    let found = rig.steps("tracks");
    assert_eq!(found.len(), 2);
    assert_eq!(found[1]["helpers"], json!([3]));
    // A value that fails is let go and followed again after a while.
    rig.heard(&track_target(3), "arm", None, Some("no listener"));
    assert!(!rig.keys().contains(&arm(3)));
    let status = rig.router.takes_status().unwrap();
    assert_eq!(status.tracks[0].problem.as_deref(), None, "not read yet");
    while !rig.keys().contains(&arm(3)) {
        rig.turn().await;
    }
    // Offline: nothing is followed.
    rig.router.takes_offline("other");
    assert_eq!(rig.keys().len(), 7);
    let check = rig.io().checks;
    rig.router.takes_offline("band");
    assert!(rig.keys().is_empty());
    assert!(rig.io().checks > check, "a check on its way is void");
}

#[tokio::test(start_paused = true)]
async fn a_value_that_never_comes_stops_being_asked_until_the_next_connect() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    rig.router.takes_connected("band");
    for _ in 0..CONNECT_RETRIES {
        rig.heard(SONG, TEMPO, None, Some("no listener"));
        assert_eq!(rig.keys().len(), 2);
        rig.turn().await;
        assert_eq!(rig.keys().len(), 3);
    }
    rig.heard(SONG, TEMPO, None, Some("no listener"));
    tokio::time::sleep(Duration::from_millis(3 * RETRY_MS)).await;
    assert!(rig.own.try_recv().is_err(), "given up");
    rig.router.takes_connected("band");
    assert_eq!(rig.keys().len(), 3);
}

#[tokio::test]
async fn a_missing_track_is_recorded_and_a_list_of_an_offline_live_waits() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    rig.router.states.get_mut("band").expect("band").online = false;
    rig.list(&["TAKES #", "Vox 1", "Vox 1 REC take"]);
    assert!(rig.steps("tracks").is_empty());
    rig.router.states.get_mut("band").expect("band").online = true;
    rig.list(&["Vox 1", "Vox 1"]);
    let found = rig.steps("tracks");
    assert_eq!(found.len(), 1);
    assert_eq!(
        (
            &found[0]["switch"],
            &found[0]["helpers"],
            &found[0]["vocals"]
        ),
        (&Value::Null, &json!([null]), &json!([null]))
    );
    let status = rig.router.takes_status().unwrap();
    assert_eq!(
        status.tracks[0].problem.as_deref(),
        Some("the set has not one track \"Vox 1 REC take\"")
    );
    // The same list again says nothing.
    rig.router.takes_lists();
    assert!(rig.steps("tracks").is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_check_is_tried_again_while_live_does_not_answer_and_another_input_follows() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    rig.router.takes_transport("band", Some(false));
    rig.list(&["TAKES #", "Vox 1", "Vox 1 REC take"]);
    rig.heard(&track_target(2), "arm", Some(json!(true)), None);
    rig.turn().await;
    // No answer: asked again.
    let _unanswered = rig.asked().await;
    rig.turn().await; // the check after the stop: void
    rig.turn().await;
    assert!(rig.steps("checked").is_empty(), "not the rule's yet");
    rig.turn().await;
    rig.asked().await.answer(checked_slots("4", 0));
    rig.turn().await;
    let told = rig.steps("input");
    assert_eq!(
        told[0]["tracks"][0]["why"],
        "its input Ext. In 4 is not the vocal track's Ext. In 3"
    );
    let problem = |rig: &Rig| rig.router.takes_status().unwrap().tracks[0].problem.clone();
    let mut kept = vec![ok(Value::Null), ok(Value::Null)];
    kept.extend(checked_slots("4", 0)[..4].to_vec());
    let follow = rig.script.try_call().expect("the follow");
    assert_eq!(follow.commands, follow_commands(&[(2, 1)]));
    follow.answer(kept.clone());
    rig.turn().await;
    // Refused once: read and asked again.
    assert_eq!(problem(&rig), None);
    rig.turn().await;
    rig.asked()
        .await
        .answer(checked_slots("4", 0)[..5].to_vec());
    rig.turn().await;
    let follow = rig.script.try_call().expect("the second follow");
    follow.answer(kept);
    rig.turn().await;
    assert_eq!(
        problem(&rig).as_deref(),
        Some("its input Ext. In 4 is not the vocal track's Ext. In 3")
    );
    assert_eq!(rig.steps("checked").len(), 1, "the second one");
    // A check a newer one replaced is void.
    let old = rig.io().checks;
    rig.router.takes_check_later(0);
    rig.router.takes_checked(old, Err("late".into()));
    assert!(rig.steps("checked").is_empty());
    // A definite failure is the rule's at once.
    let newest = rig.io().checks;
    rig.router.takes_checked(newest, Err("refused: x".into()));
    assert_eq!(problem(&rig).as_deref(), Some("not read: refused: x"));
    let timeout = LiveError::Timeout.to_string();
    rig.router.takes.as_mut().unwrap().check_failures = CONNECT_RETRIES;
    rig.router.takes_checked(newest, Err(timeout.clone()));
    assert_eq!(problem(&rig), Some(format!("not read: {timeout}")));
}

#[tokio::test(start_paused = true)]
async fn a_vocal_tracks_input_is_followed_and_a_follow_without_an_answer_is_said() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    rig.ready().await;
    rig.router.takes_transport("band", Some(false));
    for box_ in INPUT {
        let key = hub_key("band", &track_target(1), box_, false);
        assert!(rig.keys().contains(&key), "{key}");
        let checks = rig.io().checks;
        rig.heard(&track_target(1), box_, Some(json!("4")), None);
        assert_eq!(rig.io().checks, checks + 1, "{box_}");
    }
    // The first check is void, the second reads.
    rig.turn().await;
    rig.turn().await;
    rig.asked()
        .await
        .answer(checked_slots("4", 0)[..5].to_vec());
    rig.turn().await;
    drop(rig.script.try_call().expect("the follow"));
    rig.turn().await;
    let told = rig.steps("followed");
    assert_eq!(told[0]["refused"][0]["track"], "Vox 1 REC take");
}

#[tokio::test(start_paused = true)]
async fn slots_read_before_a_fire_are_old() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    rig.ready().await;
    let _ = records(&rig.records);
    let answer = || {
        Ok(vec![Checked {
            input: Input::Same,
            playing: Some(-2),
            empty: Some(BTreeSet::from([0, 1, 2])),
        }])
    };
    let no = rig.io().checks;
    rig.router.takes_checked(no, answer());
    assert_eq!(rig.steps("checked")[0]["empty"], json!([3]));
    rig.router.takes_transport("band", Some(true));
    let no = rig.io().checks;
    rig.router.takes_checked(no, answer());
    assert_eq!(
        rig.steps("checked")[0]["empty"],
        json!([2]),
        "one was fired"
    );
    assert_eq!(rig.io().checks, no + 1, "and they are read once more");
    // Without slots there is nothing to read again.
    let mut light = answer();
    light.as_mut().unwrap()[0].empty = None;
    rig.router.takes_checked(no + 1, light);
    assert_eq!(rig.io().checks, no + 1);
}

#[tokio::test(start_paused = true)]
async fn a_moved_vocal_track_alone_is_compared_anew() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    rig.list(&["TAKES #", "Vox 1 REC take", "Vox 1", "Other"]);
    let checks = rig.io().checks;
    assert_eq!(checks, 1, "one check for all that changed");
    rig.list(&["TAKES #", "Vox 1 REC take", "Other", "Vox 1"]);
    assert_eq!(rig.io().checks, checks + 1);
    rig.list(&["TAKES #", "Vox 1 REC take", "New", "Vox 1"]);
    assert_eq!(rig.io().checks, checks + 1, "none of ours changed");
}

#[tokio::test(start_paused = true)]
async fn a_name_is_not_written_again_once_the_tracks_moved() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    rig.ready().await;
    let epoch = rig.io().rule.epoch();
    let msg = |epoch| TakesMsg::Name {
        target: "live_set tracks 2 clip_slots 0 clip".into(),
        name: "001 One @1".into(),
        epoch,
        tries: 2,
    };
    rig.router.takes_msg(msg(epoch));
    assert!(rig.script.try_call().is_some());
    rig.list(&["TAKES #", "New", "Vox 1", "Vox 1 REC take"]);
    let _ = records(&rig.records);
    rig.router.takes_msg(msg(epoch));
    assert!(rig.script.try_call().is_none());
    assert_eq!(rig.steps("failed").len(), 1);
    // Nor is a refused one put off to a later write.
    while rig.own.try_recv().is_ok() {}
    rig.router.takes_msg(TakesMsg::Named {
        target: String::new(),
        name: String::new(),
        epoch,
        tries: 1,
        outcome: Err("busy".into()),
    });
    tokio::time::sleep(Duration::from_millis(2 * RETRY_MS)).await;
    while let Ok(msg) = rig.own.try_recv() {
        assert!(!matches!(msg, RouterMsg::Takes(TakesMsg::Name { .. })));
    }
}

#[tokio::test(start_paused = true)]
async fn a_fire_and_a_look_with_no_answer_are_said_and_looked_at_again() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    rig.ready().await;
    rig.router.takes_transport("band", Some(true));
    drop(rig.script.try_call().expect("the fire"));
    rig.turn().await;
    assert_eq!(rig.steps("refused").len(), 1);
    rig.turn().await;
    drop(rig.asked().await);
    rig.turn().await;
    assert_eq!(rig.steps("failed")[0]["what"], "look");
    rig.turn().await;
    assert_eq!(rig.asked().await.commands, look_commands(&[shot()]));
}

#[tokio::test(start_paused = true)]
async fn a_fire_that_started_live_stops_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    rig.ready().await;
    rig.router.takes_transport("band", Some(true));
    let fire = rig.script.try_call().expect("the fire");
    fire.answer(vec![ok(json!(false)), ok(json!(false)), ok(Value::Null)]);
    rig.turn().await;
    let halt = rig.script.try_call().expect("the halt");
    assert_eq!(
        halt.commands,
        [json!({"target": "live_set", "name": "stop_playing", "args": []})]
    );
    assert_eq!(rig.steps("halt").len(), 1);
}

#[tokio::test(start_paused = true)]
async fn the_switch_off_disarms_the_helper_track_and_a_refusal_is_asked_again() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    rig.ready().await;
    rig.heard("live_set tracks 0", "mute", Some(json!(true)), None);
    let arm = rig.script.try_call().expect("the arm");
    assert_eq!(arm.commands, arm_commands(&[(0, 2)], false));
    arm.answer(vec![no("busy"), ok(json!(true))]);
    rig.turn().await;
    let refused = rig.steps("arm_refused");
    assert_eq!(refused[0]["tracks"][0]["track"], "Vox 1 REC take");
    assert!(
        refused[0]["tracks"][0]["why"]
            .as_str()
            .unwrap()
            .contains("busy")
    );
    // The check a while later asks again.
    rig.turn().await;
    rig.asked()
        .await
        .answer(checked_slots("3", 2)[..5].to_vec());
    rig.turn().await;
    let arm = rig.script.try_call().expect("the arm again");
    assert_eq!(arm.commands, arm_commands(&[(0, 2)], false));
    // No answer at all is a refusal too.
    drop(arm);
    rig.turn().await;
    let told: Vec<Value> = records(&rig.records)
        .into_iter()
        .filter(|r| r["step"] == "arm" || r["step"] == "arm_refused")
        .collect();
    let steps: Vec<&Value> = told.iter().map(|r| &r["step"]).collect();
    assert_eq!(steps, ["arm", "arm_refused"], "since the first refusal");
    assert_eq!(told[1]["again"], true);
}

#[test]
fn without_the_table_there_is_no_rule() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    rig.router = rig.router.with_takes(None);
    rig.router.takes_connected("band");
    rig.router.takes_transport("band", Some(true));
    rig.router.takes_songs("band");
    rig.router.takes_lists();
    assert_eq!(rig.router.takes_status(), None);
    assert!(rig.script.try_call().is_none());
    assert!(records(&rig.records).is_empty());
}

#[test]
fn every_step_has_its_words() {
    let steps = [
        "switch",
        "tracks",
        "arm",
        "arm_refused",
        "checked",
        "idle",
        "fire",
        "fired",
        "filled",
        "refused",
        "halt",
        "jump",
        "doubt",
        "measured",
        "drifted",
        "early_end",
        "ended",
        "gone",
        "plays_back",
        "left",
        "input",
        "followed",
        "failed",
    ];
    let words: BTreeSet<&str> = steps
        .iter()
        .map(|step| step_words(&json!({"step": step})))
        .collect();
    assert_eq!(words.len(), steps.len());
    assert!(!words.contains("takes"));
    assert_eq!(step_words(&json!({})), "takes");
}

#[tokio::test]
async fn what_is_followed_already_is_not_asked_for_again() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    rig.router.subs.connected("band");
    rig.router.takes_connected("band");
    rig.list(&["TAKES #", "Vox 1", "Vox 1 REC take"]);
    let asked = rig.router.subs.drain_outgoing();
    assert!(!asked.is_empty());
    let keys = rig.keys();
    rig.router.takes_follow();
    assert_eq!(rig.router.subs.drain_outgoing().len(), 0);
    assert_eq!(rig.keys(), keys);
}

#[tokio::test]
async fn a_stop_live_did_is_no_failure_and_one_it_refused_is_told() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    let done = |outcome| TakesMsg::Done {
        what: "halt",
        outcome,
    };
    rig.router.takes_msg(done(Ok(vec![ok(Value::Null)])));
    assert!(rig.steps("failed").is_empty());
    let refused = done(Ok(vec![ok(Value::Null), no("no such song")]));
    rig.router.takes_msg(refused);
    rig.router.takes_msg(done(Err("timeout".into())));
    let errors: Vec<Value> = rig
        .steps("failed")
        .into_iter()
        .map(|step| step["error"].clone())
        .collect();
    assert_eq!(errors, ["no such song", "timeout"]);
}
