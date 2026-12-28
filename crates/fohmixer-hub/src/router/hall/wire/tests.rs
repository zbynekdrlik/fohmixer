use super::*;

const TRACK: &str = "live_set tracks[name=Hall Play]";

fn ok(data: Value) -> Value {
    json!({"ok": true, "data": data})
}

fn no(error: &str) -> Value {
    json!({"ok": false, "error": error})
}

/// `slots` with the one at `at` refused by Live.
fn but(slots: &[Value], at: usize) -> Vec<Value> {
    let mut slots = slots.to_vec();
    slots[at] = no("no");
    slots
}

fn track() -> Track {
    Track::named("Hall Play")
}

#[test]
fn a_track_is_found_by_its_name_and_its_clip_by_the_first_slot() {
    let track = track();
    assert_eq!(
        (&track.track[..], &track.slot[..], &track.clip[..]),
        (
            TRACK,
            "live_set tracks[name=Hall Play] clip_slots 0",
            "live_set tracks[name=Hall Play] clip_slots 0 clip"
        )
    );
}

/// The promise of the design: a recording never moves the PA's fader and
/// never opens its mute.
#[test]
fn no_command_reaches_a_mixer_or_another_track() {
    let track = track();
    let mut all = vec![halt()];
    all.extend(track.sweep());
    all.extend(track.load(Path::new("/data/hall/hall-1.wav")));
    all.extend(track.fire(61_500));
    all.extend(track.pause());
    all.extend(track.look());
    assert_eq!(all.len(), 18);
    for command in all {
        let target = command["target"].as_str().unwrap();
        let name = command["name"].as_str().unwrap();
        let prop = command["args"]["prop"].as_str().unwrap_or("");
        assert!(!target.contains("mixer"), "{command}");
        match (target, name) {
            ("live_set", "stop_playing") => {}
            ("live_set", "get_prop") => assert_eq!(prop, "is_playing"),
            (target, name) if target == track.track => assert_eq!(name, "stop_all_clips"),
            (target, name) if target == track.slot => assert!(
                ["get_prop", "create_audio_clip", "delete_clip", "fire"].contains(&name),
                "{command}"
            ),
            (target, "get_prop") => assert_eq!(target, track.clip),
            (target, name) => {
                assert_eq!((target, name), (&track.clip[..], "set_prop"));
                assert!(["looping", "warping", "loop_start"].contains(&prop));
            }
        }
    }
}

#[test]
fn the_commands_are_lives_own_calls() {
    let track = track();
    let slot = "live_set tracks[name=Hall Play] clip_slots 0";
    let clip = "live_set tracks[name=Hall Play] clip_slots 0 clip";
    let stop = json!({"target": TRACK, "name": "stop_all_clips", "args": [false]});
    assert_eq!(
        track.sweep(),
        [
            get("live_set", "is_playing"),
            get(slot, "has_clip"),
            stop.clone(),
            json!({"target": slot, "name": "delete_clip", "args": []}),
        ]
    );
    assert_eq!(track.pause(), [stop]);
    let put = |prop: &str, value: Value| {
        json!({"target": clip, "name": "set_prop",
            "args": {"prop": prop, "value": value}})
    };
    assert_eq!(
        track.load(Path::new("/data/hall/hall-1.wav")),
        [
            json!({"target": slot, "name": "create_audio_clip",
                "args": ["/data/hall/hall-1.wav"]}),
            put("looping", json!(false)),
            put("warping", json!(false)),
            get(clip, "looping"),
            get(clip, "warping"),
            get(clip, "loop_end"),
        ]
    );
    assert_eq!(
        track.fire(61_500),
        [
            get("live_set", "is_playing"),
            put("loop_start", json!(61.5)),
            json!({"target": slot, "name": "fire", "args": {
                "launch_quantization": {"$enum": "Live.Song.Quantization.q_no_q"},
                "force_legato": false}}),
        ]
    );
    assert_eq!(
        track.look(),
        [
            get("live_set", "is_playing"),
            get(clip, "is_playing"),
            get(clip, "playing_position"),
        ]
    );
    assert_eq!(
        halt(),
        json!({"target": "live_set", "name": "stop_playing", "args": []})
    );
}

#[test]
fn a_sweep_says_what_it_found_and_fails_on_a_clip_that_stays() {
    let found = |clip, ran| Ok(Found { clip, ran });
    let all = [
        ok(json!(true)),
        ok(json!(true)),
        ok(json!(null)),
        ok(json!(null)),
    ];
    assert_eq!(sweep_answer(&all), found(Some(true), true));
    assert_eq!(sweep_answer(&but(&all, 3)), Err("no".into()));
    assert_eq!(sweep_answer(&but(&all, 2)), Err("no".into()));
    assert_eq!(sweep_answer(&all[..3]).ok(), None, "an answer is missing");
    // An empty slot has nothing to delete, and Live says so.
    let empty = [ok(json!(false)), ok(json!(false)), ok(json!(null)), no("e")];
    assert_eq!(sweep_answer(&empty), found(Some(false), false));
    // No such track.
    let none = [ok(json!(true)), no("n"), no("n"), no("n")];
    assert_eq!(sweep_answer(&none), found(None, true));
}

#[test]
fn a_loaded_clip_neither_loops_nor_is_warped() {
    let answer = |loops: bool, warped: bool| {
        [
            ok(json!(null)),
            ok(json!(null)),
            ok(json!(null)),
            ok(json!(loops)),
            ok(json!(warped)),
            ok(json!(240.5)),
        ]
    };
    assert_eq!(load_answer(&answer(false, false)), Ok(Some(240.5)));
    assert_eq!(
        load_answer(&answer(true, false)),
        Err("the clip loops".into())
    );
    assert_eq!(
        load_answer(&answer(false, true)),
        Err("the clip is warped".into())
    );
    for at in 0..6 {
        let answer = but(&answer(false, false), at);
        assert_eq!(load_answer(&answer), Err("no".into()), "{at}");
    }
}

#[test]
fn a_fire_says_whether_live_played_before_it() {
    let all = |ran: Value| [ok(ran), ok(json!(null)), ok(json!(null))];
    assert_eq!(fire_answer(&all(json!(true))), Ok(true));
    assert_eq!(fire_answer(&all(json!(false))), Ok(false));
    assert_eq!(
        fire_answer(&all(json!(null))),
        Err("whether Live plays is not known".into())
    );
    for at in 0..3 {
        assert_eq!(fire_answer(&but(&all(json!(true)), at)), Err("no".into()));
    }
    assert_eq!(pause_answer(&[ok(json!(null))]), Ok(()));
    assert_eq!(pause_answer(&[no("no")]), Err("no".into()));
}

#[test]
fn a_look_sees_the_place_of_a_clip_that_plays_in_a_live_that_plays() {
    let answer = |song: bool, clip: bool| [ok(json!(song)), ok(json!(clip)), ok(json!(61.4996))];
    let seen = |plays| {
        Ok(Look {
            plays,
            at_ms: 61_500,
        })
    };
    assert_eq!(look_answer(&answer(true, true)), seen(true));
    assert_eq!(look_answer(&answer(false, true)), seen(false));
    assert_eq!(look_answer(&answer(true, false)), seen(false));
    // A clip taken out of its slot by hand does not play.
    let gone = [ok(json!(true)), no("n"), no("n")];
    assert_eq!(
        look_answer(&gone),
        Ok(Look {
            plays: false,
            at_ms: 0
        })
    );
    assert_eq!(
        look_answer(&but(&answer(true, true), 0)),
        Err("whether Live plays is not known".into())
    );
}
