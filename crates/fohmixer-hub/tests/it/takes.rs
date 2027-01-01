//! The vocal takes in Session slots end to end (#299) on SimLive: a set of
//! our own (invented names) with two vocal tracks, their helper tracks, the
//! switch track and three songs. A start in a song records each vocal into
//! its helper's first empty slot, named with the song and the take's exact
//! start; a jump and the next song take the next slots; a stop leaves no
//! clip that would play at the next start; the switch and the arrangement
//! record button hold it back; a take somebody else ends is said; and
//! without `[takes]` the hub follows and reads nothing for it.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::time::Duration;

use fohmixer_hub::config::{Config, TakesCfg, TakesPair};
use fohmixer_proto::client::{RecState, RecWatch, ServerMsg};
use fohmixer_proto::takes::{TakesPhase, TakesStatus, TakesWatch};
use serde_json::{Value, json};

use crate::support::{Client, Host, TestHub, runtime, serial};

const SECS_5: Duration = Duration::from_secs(5);
/// The tracks of [`site`].
const SWITCH: u32 = 0;
const VOX_1: u32 = 1;
const VOX_2: u32 = 2;
const TAKE_1: u32 = 3;
const TAKE_2: u32 = 4;

/// Song 1 runs into song 2; a gap before song 3. The first helper's slot 0
/// holds an old take. The E2E's set too (`e2e/tests/rec.spec.ts`).
fn site() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sim/fixtures/takes-site.json")
}

fn pairs() -> Vec<TakesPair> {
    [1, 2]
        .map(|n| TakesPair {
            vocal: format!("Vox {n}"),
            helper: format!("Vox {n} REC take"),
        })
        .to_vec()
}

fn config(dir: &Path, host: &Host, takes: bool) -> Config {
    let mut config = Config::defaults(dir);
    config.instances = vec![host.cfg()];
    config.layout_poll_ms = 100;
    config.lufs.port = 0;
    config.listen.port = 0;
    config.claps.port = 0;
    config.claps.device_port = 0;
    config.takes = takes.then(|| TakesCfg {
        instance: "band".into(),
        switch: "TAKES #".into(),
        pairs: pairs(),
    });
    config
}

/// Runs a command of Live's and checks that it went through.
async fn live(c: &mut Client, target: &str, name: &str) {
    let command = json!({"target": target, "name": name, "args": []});
    let slots = c.cmd("band", vec![command]).await.unwrap();
    assert_eq!(slots[0]["ok"], json!(true), "{slots:?}");
}

fn slot(track: u32, slot: u32) -> String {
    format!("live_set tracks {track} clip_slots {slot}")
}

async fn takes_until(hub: &TestHub, check: impl Fn(&TakesStatus) -> bool) -> TakesStatus {
    hub.status_until(SECS_5, |s| s.takes.as_ref().is_some_and(&check))
        .await
        .takes
        .unwrap()
}

/// The `takes` records of `step`.
fn steps(records: &[Value], step: &str) -> Vec<Value> {
    records
        .iter()
        .filter(|r| r["ev"] == "takes" && r["step"] == step)
        .cloned()
        .collect()
}

/// Waits for `n` records of `step`.
async fn step(hub: &TestHub, step: &str, n: usize) -> Vec<Value> {
    let records = hub
        .events_until(SECS_5, |r| steps(r, step).len() >= n)
        .await;
    steps(&records, step)
}

/// Waits until the helper tracks were read with `n` checks done.
async fn ready(hub: &TestHub) {
    takes_until(hub, |s| s.tracks.iter().all(|t| t.problem.is_none())).await;
}

/// Waits until Live shows both helper tracks armed, or neither.
async fn armed(c: &mut Client, on: bool) {
    let until = tokio::time::Instant::now() + SECS_5;
    for track in [TAKE_1, TAKE_2] {
        let target = format!("live_set tracks {track}");
        while c.get("band", &target, "arm").await != json!(on) {
            assert!(tokio::time::Instant::now() < until, "{target} arm {on}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

/// No helper track holds a clip that would play at the next start.
async fn nothing_waits(c: &mut Client) {
    for track in [TAKE_1, TAKE_2] {
        let target = format!("live_set tracks {track}");
        for prop in ["playing_slot_index", "fired_slot_index"] {
            let index = c.get("band", &target, prop).await;
            assert!(index.as_i64().unwrap() < 0, "{target} {prop} {index}");
        }
    }
}

#[test]
fn a_song_is_recorded_named_and_stopped_and_the_next_start_plays_no_take() {
    let _serial = serial();
    runtime().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let host = Host::start_site("band", &site(), 0, 0.0);
        let hub = TestHub::start_config(config(dir.path(), &host, true)).await;
        let mut c = hub.client().await;
        c.instance_state("band", true, Some(false), SECS_5).await;
        ready(&hub).await;
        // The song map comes with a read of its own.
        step(&hub, "checked", 1).await;

        live(&mut c, "live_set", "start_playing").await;
        let status = takes_until(&hub, |s| s.tracks.iter().all(|t| t.recording)).await;
        assert_eq!(status.phase, TakesPhase::Recording);
        assert_eq!(status.song.as_deref(), Some("001 One"));
        assert_eq!(
            status.tracks.iter().map(|t| t.slot).collect::<Vec<_>>(),
            [Some(1), Some(0)],
            "each helper's first empty slot"
        );
        // Each take is named with its start: the song time less the clip's
        // position, whenever it is read.
        let measured = step(&hub, "measured", 2).await;
        for (record, track, at) in [(&measured[0], TAKE_1, 1), (&measured[1], TAKE_2, 0)] {
            assert_eq!(record["sure"], json!(true), "{record}");
            let start = record["start"].as_f64().unwrap();
            assert!((0.0..2.0).contains(&start), "{record}");
            let clip = format!("{} clip", slot(track, at));
            let name = c.get("band", &clip, "name").await;
            let (song, beats) = name.as_str().unwrap().rsplit_once(" @").unwrap();
            assert_eq!(song, "001 One");
            assert_eq!(beats.parse::<f64>().unwrap(), start);
        }

        live(&mut c, "live_set", "stop_playing").await;
        let ended = step(&hub, "ended", 1).await;
        assert_eq!(ended[0]["why"], "stop");
        nothing_waits(&mut c).await;
        assert!(steps(&hub.events(), "plays_back").is_empty());

        // The next start: the first takes stay silent, new slots record.
        live(&mut c, "live_set", "start_playing").await;
        step(&hub, "measured", 4).await;
        for (track, old, new) in [(TAKE_1, 1, 2), (TAKE_2, 0, 1)] {
            let old = format!("{} clip", slot(track, old));
            assert_eq!(c.get("band", &old, "is_playing").await, json!(false));
            let new = format!("{} clip", slot(track, new));
            assert_eq!(c.get("band", &new, "is_recording").await, json!(true));
        }
        // The vocal tracks and the switch got nothing.
        for track in [SWITCH, VOX_1] {
            let has = c.get("band", &slot(track, 0), "has_clip").await;
            assert_eq!(has, json!(false));
        }
        live(&mut c, "live_set", "stop_playing").await;
        step(&hub, "ended", 2).await;
        hub.stop().await;
    });
}

#[test]
fn a_jump_the_next_song_and_a_songs_end_each_do_their_part() {
    let _serial = serial();
    runtime().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let mut host = Host::start_site("band", &site(), 0, 0.0);
        let hub = TestHub::start_config(config(dir.path(), &host, true)).await;
        let mut c = hub.client().await;
        c.instance_state("band", true, Some(false), SECS_5).await;
        ready(&hub).await;

        // A start a few beats before the third song belongs to it.
        host.song_time(396.0);
        live(&mut c, "live_set", "start_playing").await;
        let fired = step(&hub, "fire", 1).await;
        assert_eq!(fired[0]["song"], "003 Three");
        let measured = step(&hub, "measured", 2).await;
        assert!(measured[0]["into_song"].as_f64().unwrap() < 0.0);

        // A jump into the first song while Live plays, near its end.
        host.song_time(198.0);
        let fired = step(&hub, "fire", 2).await;
        assert_eq!(fired[1]["song"], "002 Two", "within the lead");
        let ended = step(&hub, "ended", 1).await;
        assert_eq!(ended[0]["why"], "jump");

        // Out of the song: its takes end, nothing plays in the gap.
        host.song_time(299.0);
        step(&hub, "fire", 3).await;
        let ended = step(&hub, "ended", 3).await;
        assert_eq!(ended[2]["why"], "the song's end");
        takes_until(&hub, |s| {
            s.why.as_deref() == Some("no song at the playhead")
        })
        .await;
        nothing_waits(&mut c).await;
        assert_eq!(
            c.get("band", "live_set", "is_playing").await,
            json!(true),
            "Live plays on"
        );
        hub.stop().await;
    });
}

#[test]
fn the_switch_the_record_button_and_a_wrong_input_hold_it_back_aloud() {
    let _serial = serial();
    runtime().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let host = Host::start_site("band", &site(), 0, 0.0);
        let hub = TestHub::start_config(config(dir.path(), &host, true)).await;
        let mut c = hub.client().await;
        c.instance_state("band", true, Some(false), SECS_5).await;
        ready(&hub).await;

        let switch = format!("live_set tracks {SWITCH}");
        c.set("band", &switch, "mute", json!(true)).await;
        // Nothing is red while the takes are off (#347), and that is no
        // problem of theirs.
        armed(&mut c, false).await;
        ready(&hub).await;
        live(&mut c, "live_set", "start_playing").await;
        takes_until(&hub, |s| {
            s.why.as_deref() == Some("the switch track is muted")
        })
        .await;
        live(&mut c, "live_set", "stop_playing").await;
        c.set("band", "live_set", "record_mode", json!(true)).await;
        c.set("band", &switch, "mute", json!(false)).await;
        armed(&mut c, true).await;
        // One helper disarmed by hand: it is refused, the other records.
        let helper = format!("live_set tracks {TAKE_1}");
        c.set("band", &helper, "arm", json!(false)).await;
        takes_until(&hub, |s| {
            s.tracks[0].problem.as_deref() == Some("not armed")
        })
        .await;
        live(&mut c, "live_set", "start_playing").await;
        takes_until(&hub, |s| {
            s.why.as_deref() == Some("arrangement record is on")
        })
        .await;
        assert!(steps(&hub.events(), "fire").is_empty());
        c.set("band", "live_set", "record_mode", json!(false)).await;
        let fired = step(&hub, "fire", 1).await;
        assert_eq!(
            fired[0]["refused"],
            json!([{"track": "Vox 1 REC take", "why": "not armed"}])
        );
        let status = takes_until(&hub, |s| s.tracks[1].recording).await;
        assert_eq!(status.tracks[0].slot, None);
        hub.stop().await;
    });
}

#[test]
fn takes_that_somebody_ends_in_the_song_are_said_with_the_cause() {
    let _serial = serial();
    runtime().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let host = Host::start_site("band", &site(), 0, 0.0);
        let hub = TestHub::start_config(config(dir.path(), &host, true)).await;
        let mut c = hub.client().await;
        c.instance_state("band", true, Some(false), SECS_5).await;
        ready(&hub).await;
        live(&mut c, "live_set", "start_playing").await;
        takes_until(&hub, |s| s.tracks.iter().all(|t| t.recording)).await;
        c.set("band", "live_set", "back_to_arranger", json!(false))
            .await;
        let early = step(&hub, "early_end", 2).await;
        for record in &early {
            assert_eq!(
                record["why"],
                "Back to Arrangement: every Session clip ended"
            );
            assert_eq!(record["song"], "001 One");
        }
        // Not fired again in this song.
        assert_eq!(steps(&hub.events(), "fire").len(), 1);
        let status = takes_until(&hub, |s| s.tracks.iter().all(|t| t.problem.is_some())).await;
        assert_eq!(status.phase, TakesPhase::Recording);
        hub.stop().await;
    });
}

/// Steps the held drain until it ran a command of `word` (its name and
/// prop).
async fn step_past(host: &mut Host, word: &str) {
    for _ in 0..500 {
        if host.drain("step") == word {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the script never ran {word}");
}

#[test]
fn a_stop_between_two_fires_of_one_batch_leaves_live_stopped() {
    let _serial = serial();
    runtime().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let mut host = Host::start_site("band", &site(), 0, 0.0);
        let hub = TestHub::start_config(config(dir.path(), &host, true)).await;
        let mut c = hub.client().await;
        c.instance_state("band", true, Some(false), SECS_5).await;
        ready(&hub).await;
        // The script runs the batch over several of Live's ticks: the first
        // slot fired, then somebody stops, then the second slot is fired,
        // which starts Live again.
        assert_eq!(host.drain("hold"), "held");
        assert!(host.transport(true));
        step_past(&mut host, "fire -").await;
        assert!(!host.transport(false));
        assert_eq!(host.drain("resume"), "resumed");
        let halt = step(&hub, "halt", 1).await;
        assert_eq!(
            halt[0]["why"],
            "a fire came after the stop and started Live"
        );
        takes_until(&hub, |s| s.phase == TakesPhase::Idle).await;
        // The halt's stop and the slots' own go through; Live stays so.
        tokio::time::sleep(Duration::from_millis(1000)).await;
        assert_eq!(c.get("band", "live_set", "is_playing").await, json!(false));
        nothing_waits(&mut c).await;
        assert_eq!(steps(&hub.events(), "fire").len(), 1, "no start of its own");
        hub.stop().await;
    });
}

#[test]
fn a_take_left_by_a_hub_that_went_is_stopped_by_the_next() {
    let _serial = serial();
    runtime().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let mut host = Host::start_site("band", &site(), 0, 0.0);
        let hub = TestHub::start_config(config(dir.path(), &host, true)).await;
        let mut c = hub.client().await;
        c.instance_state("band", true, Some(false), SECS_5).await;
        ready(&hub).await;
        live(&mut c, "live_set", "start_playing").await;
        takes_until(&hub, |s| s.tracks.iter().all(|t| t.recording)).await;
        hub.stop().await;
        // Live stops while no hub is there: the slots would play back.
        assert!(!host.transport(false));
        let hub = TestHub::start_config(config(dir.path(), &host, true)).await;
        let mut c = hub.client().await;
        c.instance_state("band", true, Some(false), SECS_5).await;
        let left = step(&hub, "left", 1).await;
        assert_eq!(left[0]["tracks"].as_array().unwrap().len(), 2);
        // The check after the stop proves it.
        hub.events_until(SECS_5, |r| {
            let at = r.iter().position(|r| r["step"] == "left").unwrap();
            steps(&r[at + 1..], "checked").len() >= 2
        })
        .await;
        nothing_waits(&mut c).await;
        hub.stop().await;
    });
}

#[test]
fn a_small_jump_right_before_the_stop_leaves_the_takes_unsure() {
    let _serial = serial();
    runtime().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let mut host = Host::start_site("band", &site(), 0, 0.0);
        let hub = TestHub::start_config(config(dir.path(), &host, true)).await;
        let mut c = hub.client().await;
        c.instance_state("band", true, Some(false), SECS_5).await;
        ready(&hub).await;
        live(&mut c, "live_set", "start_playing").await;
        step(&hub, "measured", 2).await;
        let now = c.get("band", "live_set", "current_song_time").await;
        host.song_time(now.as_f64().unwrap() + 1.5);
        assert!(!host.transport(false));
        let ended = step(&hub, "ended", 1).await;
        assert_eq!(ended[0]["jump"], Value::Null, "no jump's size");
        for (take, at) in [(0, slot(TAKE_1, 1)), (1, slot(TAKE_2, 0))] {
            let take = &ended[0]["takes"][take];
            assert_eq!(take["sure"], json!(false), "{take}");
            assert!(take["name"].as_str().unwrap().ends_with(" unsure"));
            let name = c.get("band", &format!("{at} clip"), "name").await;
            assert_eq!(name, take["name"], "written over the sure one");
        }
        hub.stop().await;
    });
}

/// Runs the placing tool (`tools/place-takes`) on the hub's data folder:
/// its exit code and what it said.
async fn place_takes(dir: &Path, host: &Host) -> (Option<i32>, String) {
    let port = host.port;
    let locks = crate::support::Locks::start();
    let lock = &locks.url;
    std::fs::write(
        dir.join("fohmixer-hub.toml"),
        format!(
            r#"
[[instances]]
name = "band"
port = {port}
[takes]
instance = "band"
switch = "TAKES #"
pairs = [
    {{ vocal = "Vox 1", helper = "Vox 1 REC take" }},
    {{ vocal = "Vox 2", helper = "Vox 2 REC take" }},
]
[lock]
url = "{lock}"
who = "band/mixer"
sets = [{{ instance = "band", id = "band-live" }}]
"#
        ),
    )
    .unwrap();
    let python = std::env::var("FOHMIXER_PYTHON").unwrap_or_else(|_| "python3".to_string());
    let out = tokio::process::Command::new(python)
        .arg(crate::support::repo().join("tools/place-takes/place_takes.py"))
        .arg("--config")
        .arg(dir.join("fohmixer-hub.toml"))
        .arg("--write")
        .output()
        .await
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout).into_owned();
    (out.status.code(), said)
}

/// The placing tool reads the takes' names and the `takes` records of the
/// event log: both as the hub writes them.
#[test]
fn the_placing_tool_puts_the_hubs_takes_into_the_arrangement() {
    let _serial = serial();
    runtime().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let mut host = Host::start_site("band", &site(), 0, 0.0);
        let hub = TestHub::start_config(config(dir.path(), &host, true)).await;
        let mut c = hub.client().await;
        c.instance_state("band", true, Some(false), SECS_5).await;
        ready(&hub).await;
        live(&mut c, "live_set", "start_playing").await;
        step(&hub, "measured", 2).await;
        host.song_time(250.0);
        let measured = step(&hub, "measured", 4).await;
        let jump = step(&hub, "jump", 1).await[0]["from"].as_f64().unwrap();
        live(&mut c, "live_set", "stop_playing").await;
        let ended = step(&hub, "ended", 2).await;
        assert_eq!(ended[0]["jump"], json!(jump));
        assert_eq!(ended[1]["jump"], Value::Null);
        nothing_waits(&mut c).await;

        let (code, said) = place_takes(dir.path(), &host).await;
        // 1: the old clip in the first slot is no take and stays.
        assert_eq!(code, Some(1), "{said}");
        assert!(said.contains("placed 4, already there 0, left 1"), "{said}");
        for (track, first, second) in [(VOX_1, 0, 2), (VOX_2, 1, 3)] {
            let mut spans = Vec::new();
            for clip in 0..2 {
                let clip = format!("live_set tracks {track} arrangement_clips {clip}");
                let start = c.get("band", &clip, "start_time").await;
                let end = c.get("band", &clip, "end_time").await;
                spans.push((start.as_f64().unwrap(), end.as_f64().unwrap()));
            }
            assert_eq!(spans[0].0, measured[first]["start"].as_f64().unwrap());
            assert!((spans[0].1 - jump).abs() < 1e-5, "{spans:?}, jump {jump}");
            assert_eq!(spans[1].0, measured[second]["start"].as_f64().unwrap());
            assert!(spans[1].1 > spans[1].0);
        }
        let old = c.get("band", &slot(TAKE_1, 0), "has_clip").await;
        assert_eq!(old, json!(true));
        hub.stop().await;
    });
}

/// A person gives `track` the input channel `from` has.
async fn takes_input(c: &mut Client, track: u32, from: u32) {
    let value = json!({"path": format!("live_set tracks {from} input_routing_channel")});
    let track = format!("live_set tracks {track}");
    c.set("band", &track, "input_routing_channel", value).await;
}

#[test]
fn singers_that_change_microphones_are_recorded_and_placed_as_themselves() {
    let _serial = serial();
    runtime().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let host = Host::start_site("band", &site(), 0, 0.0);
        let hub = TestHub::start_config(config(dir.path(), &host, true)).await;
        let mut c = hub.client().await;
        c.instance_state("band", true, Some(false), SECS_5).await;
        ready(&hub).await;
        let helpers = |s: &TakesStatus| {
            let of = s.tracks.iter().map(|t| t.helper.clone());
            of.collect::<Vec<_>>()
        };
        let (own, changed) = (
            ["Vox 1 REC take", "Vox 2 REC take"],
            ["Vox 2 REC take", "Vox 1 REC take"],
        );
        assert_eq!(takes_until(&hub, |s| helpers(s) == own).await.why, None);
        takes_input(&mut c, VOX_1, VOX_2).await;
        takes_input(&mut c, VOX_2, TAKE_1).await;
        takes_until(&hub, |s| helpers(s) == changed).await;
        live(&mut c, "live_set", "start_playing").await;
        takes_until(&hub, |s| s.tracks.iter().all(|t| t.recording)).await;
        let measured = step(&hub, "measured", 2).await;
        // Changed back in the song: the running takes stay whose they are.
        takes_input(&mut c, VOX_1, TAKE_1).await;
        takes_input(&mut c, VOX_2, TAKE_2).await;
        live(&mut c, "live_set", "stop_playing").await;
        let ended = step(&hub, "ended", 1).await;
        let singers: Vec<&Value> = ended[0]["takes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| &t["singers"])
            .collect();
        assert_eq!(singers, [&json!(["Vox 2"]), &json!(["Vox 1"])]);
        takes_until(&hub, |s| helpers(s) == own).await;
        // The helper tracks' own inputs were only read.
        for (track, channel) in [(TAKE_1, "3"), (TAKE_2, "4")] {
            let target = format!("live_set tracks {track} input_routing_channel");
            assert_eq!(c.get("band", &target, "display_name").await, json!(channel));
        }
        nothing_waits(&mut c).await;

        let clip = |track: u32, slot_: u32| format!("{} clip", slot(track, slot_));
        let files = [(TAKE_2, 0), (TAKE_1, 1)].map(|(track, at)| clip(track, at));
        let mut want = Vec::new();
        for file in files {
            want.push(c.get("band", &file, "file_path").await);
        }
        let (_, said) = place_takes(dir.path(), &host).await;
        assert!(said.contains("placed 2, already there 0, left 1"), "{said}");
        // Each helper's take has its start, which tells them apart.
        for (i, track) in [VOX_1, VOX_2].into_iter().enumerate() {
            let clip = format!("live_set tracks {track} arrangement_clips 0");
            assert_eq!(c.get("band", &clip, "file_path").await, want[i]);
            let start = c.get("band", &clip, "start_time").await;
            assert_eq!(start, measured[1 - i]["start"]);
        }
        hub.stop().await;
    });
}

/// The first `rec` message that says `takes` and `watch`; what came before
/// the next step is forgotten.
async fn rec_until(c: &mut Client, takes: TakesWatch, watch: RecWatch) -> RecState {
    let told = c
        .wait(SECS_5, |m| match m {
            ServerMsg::Rec(s) if s.takes == Some(takes) && s.watch() == watch => Some(s.clone()),
            _ => None,
        })
        .await;
    c.clear();
    told
}

#[test]
fn the_recording_watch_says_what_the_takes_do_and_logs_it() {
    let _serial = serial();
    runtime().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let mut host = Host::start_site("band", &site(), 0, 0.0);
        let hub = TestHub::start_config(config(dir.path(), &host, true)).await;
        let mut c = hub.client().await;
        c.instance_state("band", true, Some(false), SECS_5).await;
        ready(&hub).await;

        // Live stands, the switch on: ready, with arrangement record off.
        let told = rec_until(&mut c, TakesWatch::Ready, RecWatch::Ready).await;
        assert_eq!(told.playing, Some(false));
        live(&mut c, "live_set", "start_playing").await;
        let told = rec_until(&mut c, TakesWatch::Recording, RecWatch::Recording).await;
        assert_eq!(told.record_mode, Some(false));
        // Every take ended by somebody while the song goes on.
        c.set("band", "live_set", "back_to_arranger", json!(false))
            .await;
        rec_until(&mut c, TakesWatch::NotRec, RecWatch::NotRec).await;
        // Into the gap: nothing is to be recorded there.
        host.song_time(350.0);
        rec_until(&mut c, TakesWatch::Ready, RecWatch::Ready).await;
        // The third song: it records again, up to the stop.
        host.song_time(420.0);
        rec_until(&mut c, TakesWatch::Recording, RecWatch::Recording).await;
        live(&mut c, "live_set", "stop_playing").await;
        let told = rec_until(&mut c, TakesWatch::Ready, RecWatch::Ready).await;
        assert_eq!(told.playing, Some(false));

        // The switch muted: off, though somebody armed the helper tracks
        // again by hand and Live plays.
        let switch = format!("live_set tracks {SWITCH}");
        c.set("band", &switch, "mute", json!(true)).await;
        armed(&mut c, false).await;
        for track in [TAKE_1, TAKE_2] {
            let target = format!("live_set tracks {track}");
            c.set("band", &target, "arm", json!(true)).await;
        }
        rec_until(&mut c, TakesWatch::Off, RecWatch::Off).await;
        live(&mut c, "live_set", "start_playing").await;
        let told = c
            .wait(SECS_5, |m| match m {
                ServerMsg::Rec(s) if s.playing == Some(true) => Some(s.clone()),
                _ => None,
            })
            .await;
        assert_eq!((told.watch(), told.armed()), (RecWatch::Off, 2));
        // Arrangement record on: the old way's word.
        c.set("band", "live_set", "record_mode", json!(true)).await;
        rec_until(&mut c, TakesWatch::Off, RecWatch::Recording).await;

        let rec: Vec<Value> = hub
            .events_until(SECS_5, |all| {
                all.iter().any(|r| {
                    r["ev"] == "rec" && r["state"] == "recording" && r["record_mode"] == true
                })
            })
            .await
            .into_iter()
            .filter(|r| r["ev"] == "rec")
            .collect();
        let has = |state: &str, prev: &str, why: &str, takes: &str| {
            rec.iter().any(|r| {
                r["state"] == state && r["prev"] == prev && r["why"] == why && r["takes"] == takes
            })
        };
        assert!(has("recording", "ready", "takes", "recording"), "{rec:?}");
        assert!(has("not_rec", "recording", "takes", "not_rec"), "{rec:?}");
        // The stop is told with its cause, never as a recording that stands.
        assert!(has("ready", "recording", "transport", "ready"), "{rec:?}");
        assert!(
            !rec.iter()
                .any(|r| r["is_playing"] == false && r["state"] == "recording"),
            "{rec:?}"
        );
        hub.stop().await;
    });
}

#[test]
fn without_the_table_the_hub_follows_and_records_nothing_for_it() {
    let _serial = serial();
    runtime().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let mut host = Host::start_site("band", &site(), 0, 0.0);
        let hub = TestHub::start_config(config(dir.path(), &host, false)).await;
        let mut c = hub.client().await;
        c.instance_state("band", true, Some(false), SECS_5).await;
        live(&mut c, "live_set", "start_playing").await;
        hub.events_until(SECS_5, |r| {
            r.iter()
                .any(|r| r["ev"] == "transport" && r["playing"] == true)
        })
        .await;
        assert_eq!(hub.status().await.takes, None);
        // The recording watch says nothing of takes: the helper tracks are
        // armed tracks as any other.
        let told = c
            .wait(SECS_5, |m| match m {
                ServerMsg::Rec(s) if s.armed() == 2 && s.playing == Some(true) => Some(s.clone()),
                _ => None,
            })
            .await;
        assert_eq!((told.takes, told.watch()), (None, RecWatch::NotRec));
        assert_eq!(host.listeners("tempo", "live_set"), 0);
        assert_eq!(
            host.listeners("mute", &format!("live_set tracks {SWITCH}")),
            0
        );
        for track in [TAKE_1, TAKE_2] {
            let has = c.get("band", &slot(track, 1), "has_clip").await;
            assert_eq!(has, json!(false));
        }
        assert!(hub.events().iter().all(|r| r["ev"] != "takes"));
        hub.stop().await;
    });
}
