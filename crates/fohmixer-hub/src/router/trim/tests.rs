use std::collections::BTreeMap as Map;
use std::sync::mpsc::Receiver;

use fohmixer_proto::layout::{Anchor, LufsSpec};

use fohmixer_proto::trim::{MicLine, UNANSWERED, Unsaved, value_of};
use tokio::sync::mpsc::UnboundedReceiver;

use super::super::RouterIo;
use super::super::tests::{attach, records};
use super::*;
use crate::live::client::{Asked, LiveEvent, Script, scripted};
use crate::rules::HubState;
use crate::trims::Job;

const TRACK: &str = "live_set tracks 3";
const OUTPUT: &str = "live_set tracks 3 devices 1 parameters 5";
/// Its reference.
const GAIN: &str = "live_set tracks 3 devices 1 #5";
/// 2026-12-20, 10:00 UTC.
const SUNDAY: i64 = 1_797_760_800_000;

fn ok(data: Value) -> Value {
    json!({"ok": true, "data": data})
}

fn mic(target: &str, label: &str) -> LufsPoint {
    LufsPoint {
        instance: "band".into(),
        anchor: Anchor::TrackAt { index: 3 },
        target: target.into(),
        spec: LufsSpec { target: Some(-25) },
        label: label.into(),
        mic: true,
    }
}

/// A track's devices: a Pro-Q first, then one of each name.
fn devices(names: &[&str]) -> Value {
    let list: Vec<Value> = std::iter::once(&"Pro-Q 4")
        .chain(names)
        .enumerate()
        .map(|(i, name)| {
            json!({"$ref": format!("d{i}"), "path": format!("{TRACK} devices {i}"),
                "class": "Device", "name": name})
        })
        .collect();
    Value::from(list)
}

/// The answers of a Utility at `path`.
fn utility(path: &str) -> [Value; 2] {
    let parameter = |i: u32, name: &str| {
        json!({"$ref": format!("{path} #{i}"), "path": format!("{path} parameters {i}"),
            "name": name})
    };
    [
        ok(json!("StereoGain")),
        ok(json!([parameter(0, "Device On"), parameter(5, "Output")])),
    ]
}

struct Rig {
    router: Router,
    own: UnboundedReceiver<RouterMsg>,
    records: Receiver<Value>,
    jobs: Receiver<Job>,
    script: Script,
    _dir: tempfile::TempDir,
}

/// A router whose layout has the mic `Vox 1`, its Live online and answered
/// by the test, its store's writes going to the test.
fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let (live, script) = scripted("band");
    let (tx, own) = tokio::sync::mpsc::unbounded_channel();
    let (events, records) = crate::events::EventLog::channel(1024);
    let (store, jobs) = TrimStore::channel(dir.path());
    let mut router = Router::new(
        Map::from([("band".to_string(), live)]),
        HubState::default(),
        dir.path().to_path_buf(),
        RouterIo { tx, events },
    )
    .with_trims(store);
    router.states.get_mut("band").expect("band").online = true;
    router.lufs.points = vec![mic(TRACK, "Vox 1")];
    router.trim_layout();
    Rig {
        router,
        own,
        records,
        jobs,
        script,
        _dir: dir,
    }
}

impl Rig {
    /// The next message of the trims' own, handed to the router.
    async fn turn(&mut self) {
        loop {
            if let RouterMsg::Trim(msg) = self.own.recv().await.expect("a message") {
                return self.router.trim_msg(msg);
            }
        }
    }

    async fn asked(&mut self) -> Asked {
        for _ in 0..1000 {
            if let Some(asked) = self.script.try_call() {
                return asked;
            }
            tokio::task::yield_now().await;
        }
        panic!("no call came");
    }

    fn heard(&mut self, target: &str, prop: &str, value: Value) {
        self.router.trim_delivery(vec![ValueItem {
            sub: hub_key("band", target, prop, false),
            value: Some(value),
            display: None,
            error: None,
        }]);
    }

    fn failed(&mut self, target: &str, prop: &str, error: &str) {
        self.router.trim_delivery(vec![ValueItem {
            sub: hub_key("band", target, prop, false),
            value: None,
            display: None,
            error: Some(error.to_string()),
        }]);
    }

    fn gain(&mut self, tenths: i16) {
        self.heard(OUTPUT, "value", json!(value_of(tenths)));
    }

    /// The mic's one trim found, at `tenths`.
    async fn found(&mut self, tenths: i16) {
        self.heard(TRACK, "devices", devices(&["Trim IN 1"]));
        self.walked().await;
        self.gain(tenths);
    }

    /// The walk on its way finds the one trim.
    async fn walked(&mut self) {
        let asked = self.asked().await;
        asked.answer(utility(&format!("{TRACK} devices 1")).to_vec());
        self.turn().await;
    }

    /// The set connects (again).
    fn connect(&mut self) {
        self.router.states.get_mut("band").unwrap().online = true;
        self.router.trim_connected("band");
    }

    fn disconnect(&mut self) {
        self.router.states.get_mut("band").unwrap().online = false;
        self.router.trim_offline("band");
    }

    /// The trims as they rest, a while later.
    fn rest(&mut self) {
        let later = crate::events::now_ms() + REST_MS;
        self.router.trim_take(later);
        self.router.trim_tell();
    }

    /// A page's hold: `tenths` for the mic's trim.
    fn set(&mut self, tenths: i16) {
        self.router.trim_msg(set("a", tenths));
    }

    fn keys(&self) -> Vec<String> {
        self.router.trim.subs.keys().cloned().collect()
    }

    fn item(&self) -> &TrimItem {
        &self.router.trim.told[0]
    }

    fn device(&self) -> &TrimDevice {
        &self.item().trims[0]
    }

    /// The strip's mute as the loudness hears it.
    fn muted(&mut self, track: &str, on: bool) {
        let point = ("band".to_string(), track.to_string());
        self.router.lufs.faders.entry(point).or_default().mute = Some(on);
    }

    /// `n` seconds sung at `reading` from second `from`, the set playing,
    /// the mic open and monitored In.
    fn sing(&mut self, from: i64, n: i64, reading: i16) {
        self.muted(TRACK, false);
        self.heard(TRACK, MONITORING, json!({"$enum": "IN", "value": 0}));
        self.router.transport.get_mut("band").unwrap().playing = Some(true);
        let readings = [LufsItem {
            instance: "band".into(),
            target: TRACK.into(),
            tenths: Some(reading),
            voice: None,
            problem: None,
        }];
        for s in from..from + n {
            let ms = SUNDAY + s * 1000;
            self.router.trim_judge(ms, "2026-12-20", &readings);
        }
        self.router.trim_tell();
    }

    fn changes(&self) -> Vec<(i16, i16, ChangeBy)> {
        self.jobs
            .try_iter()
            .filter_map(|job| match job {
                Job::Change(c) => Some((c.old, c.new, c.by)),
                _ => None,
            })
            .collect()
    }
}

fn set(id: &str, tenths: i16) -> TrimMsg {
    TrimMsg::Set {
        client: 1,
        id: id.into(),
        instance: "band".into(),
        target: TRACK.into(),
        device: "Trim IN 1".into(),
        tenths,
    }
}

/// The mic's one trim.
fn vox() -> TrimId<'static> {
    TrimId {
        instance: "band",
        label: "Vox 1",
        device: "Trim IN 1",
    }
}

/// The last `Trims`, and the answers to `set_trim`, a page got.
fn page_told(outbox: &Outbox) -> (Option<Vec<TrimItem>>, Vec<ServerMsg>) {
    let mut trims = None;
    let mut answers = Vec::new();
    for msg in outbox.take().unwrap_or_default() {
        match msg {
            ServerMsg::Trims { items } => trims = Some(items),
            ServerMsg::Result { .. } | ServerMsg::Error { .. } => answers.push(msg),
            _ => {}
        }
    }
    (trims, answers)
}

#[tokio::test]
async fn a_mics_trim_is_found_by_its_name_and_class_and_followed() {
    let mut rig = rig();
    assert_eq!(TRIM_CLIENT, ClientId::MAX - 10);
    assert_eq!(
        rig.keys(),
        [
            hub_key("band", TRACK, MONITORING, false),
            hub_key("band", TRACK, "devices", false),
            hub_key("band", TRACK, INPUT, false),
        ]
    );
    rig.heard(
        TRACK,
        "devices",
        devices(&["Trim IN 1", "Trim", "Trim IN old"]),
    );
    let asked = rig.asked().await;
    // By their references: a path could name another device by now.
    let reads = |id: &str| {
        ["class_name", "parameters"]
            .map(|prop| json!({"target": {"$ref": id}, "name": "get_prop", "args": {"prop": prop}}))
    };
    assert_eq!(asked.commands, [reads("d1"), reads("d3")].concat());
    let (first, third) = (format!("{TRACK} devices 1"), format!("{TRACK} devices 3"));
    // The other is a plug-in with the name of a trim.
    let other = [ok(json!("PluginDevice")), utility(&third)[1].clone()];
    asked.answer([utility(&first), other].concat());
    rig.turn().await;
    assert!(
        rig.keys()
            .contains(&hub_key("band", OUTPUT, "value", false))
    );
    assert_eq!(rig.keys().len(), 4);
    assert_eq!(rig.device().tenths, None, "not said yet");
    rig.gain(-40);
    assert_eq!(
        rig.item().trims,
        [TrimDevice {
            name: "Trim IN 1".into(),
            tenths: Some(-40),
            was: None,
            unsaved: None,
        }]
    );
    assert_eq!(rig.changes(), [], "a first value is no change");
    // The same list again asks nothing.
    rig.heard(
        TRACK,
        "devices",
        devices(&["Trim IN 1", "Trim", "Trim IN old"]),
    );
    assert!(rig.script.try_call().is_none());
}

#[tokio::test]
async fn the_microphone_a_mic_was_sung_into_is_kept_and_told() {
    let mut rig = rig();
    rig.found(-40).await;
    assert_eq!(rig.item().input, None, "not said yet");
    rig.heard(TRACK, INPUT, json!("4 Hand mic"));
    rig.sing(0, 200, -293);
    assert_eq!(rig.item().input.as_deref(), Some("4"));
    assert_eq!(rig.item().off, Some(4));
    rig.heard(TRACK, INPUT, json!("6 Other mic"));
    rig.sing(200, 130, -250);
    assert_eq!(rig.item().input.as_deref(), Some("6"));
    assert_eq!(rig.item().off, Some(0), "the other one's own");
    let line = &rig.router.trim.judge.lines()[0];
    let parts: Vec<_> = line
        .parts
        .iter()
        .map(|p| (p.input.as_deref(), p.level))
        .collect();
    assert_eq!(parts, [(Some("4"), -293), (Some("6"), -250)]);
    // Only renamed: the same one.
    rig.heard(TRACK, INPUT, json!("6 Renamed"));
    rig.sing(330, 20, -250);
    assert_eq!(rig.router.trim.judge.lines()[0].parts.len(), 2);
    // A layout that keeps the mic keeps it, a set that goes does not.
    rig.router.trim_layout();
    assert_eq!(rig.item().input.as_deref(), Some("6"));
    rig.disconnect();
    assert_eq!(rig.item().input, None);
}

#[tokio::test]
async fn two_trims_of_a_track_are_both_shown_in_their_order() {
    let mut rig = rig();
    rig.heard(TRACK, "devices", devices(&["Trim IN 1", "Trim IN 1"]));
    let paths = [1, 2].map(|i| format!("{TRACK} devices {i}"));
    let answers = paths.iter().flat_map(|p| utility(p)).collect();
    rig.asked().await.answer(answers);
    rig.turn().await;
    rig.gain(-40);
    let second = format!("{} parameters 5", paths[1]);
    rig.heard(&second, "value", json!(value_of(15)));
    let trims: Vec<_> = rig
        .item()
        .trims
        .iter()
        .map(|t| (t.name.as_str(), t.tenths))
        .collect();
    assert_eq!(
        trims,
        [("Trim IN 1", Some(-40)), ("Trim IN 1 (2)", Some(15))]
    );
    assert_eq!(rig.item().sum(), Some(-25));
}

#[tokio::test]
async fn a_moved_device_is_followed_anew() {
    let mut rig = rig();
    rig.found(-40).await;
    rig.heard(TRACK, "devices", devices(&["Gate", "Trim IN 1"]));
    let path = format!("{TRACK} devices 2");
    rig.asked().await.answer(utility(&path).to_vec());
    rig.turn().await;
    let moved = format!("{path} parameters 5");
    assert!(
        rig.keys()
            .contains(&hub_key("band", &moved, "value", false))
    );
    assert!(
        !rig.keys()
            .contains(&hub_key("band", OUTPUT, "value", false))
    );
    rig.heard(&moved, "value", json!(value_of(-40)));
    assert_eq!(rig.device().tenths, Some(-40));
    assert_eq!(rig.changes(), []);
}

#[tokio::test(start_paused = true)]
async fn a_read_that_failed_or_was_refused_is_tried_again() {
    let mut rig = rig();
    let list = hub_key("band", TRACK, "devices", false);
    for refused in [false, true] {
        rig.heard(TRACK, "devices", devices(&["Trim IN 1"]));
        let asked = rig.asked().await;
        let mut held = None;
        if refused {
            // A trim whose class cannot be read is no mic without one.
            let no = json!({"ok": false, "error": "Live is busy"});
            asked.answer(vec![no, ok(json!([]))]);
        } else {
            // Nobody answers: the call times out.
            held = Some(asked);
        }
        rig.turn().await;
        assert!(!rig.keys().contains(&list), "to be asked for again");
        let from = tokio::time::Instant::now();
        rig.turn().await;
        assert_eq!(from.elapsed(), Duration::from_millis(RETRY_MS));
        assert!(rig.keys().contains(&list));
        drop(held);
    }
    rig.found(-40).await;
    assert_eq!(rig.device().tenths, Some(-40));
    // A followed value that fails is followed again.
    rig.failed(OUTPUT, "value", "gone");
    assert_eq!(rig.keys().len(), 3);
    rig.turn().await;
    assert_eq!(rig.keys().len(), 4);
}

#[tokio::test(start_paused = true)]
async fn a_value_that_always_fails_is_given_up_and_takes_no_try_from_another() {
    let mut rig = rig();
    let key = hub_key("band", TRACK, MONITORING, false);
    for _ in 0..24 {
        rig.failed(TRACK, MONITORING, "no such property");
        assert!(!rig.keys().contains(&key), "it waits");
        // Another one's try leaves it waiting.
        rig.router.trim_follow();
        assert!(!rig.keys().contains(&key), "it still waits");
        rig.turn().await;
        assert!(rig.keys().contains(&key), "followed again");
    }
    rig.failed(TRACK, MONITORING, "no such property");
    let later = tokio::time::timeout(Duration::from_secs(60), rig.turn()).await;
    assert!(later.is_err(), "the 25th failure in a row");
    assert!(!rig.keys().contains(&key));
    // The others are followed; a new connection begins anew.
    rig.found(-40).await;
    assert_eq!(rig.device().tenths, Some(-40));
    rig.disconnect();
    rig.connect();
    assert!(rig.keys().contains(&key));
    rig.failed(TRACK, MONITORING, "no such property");
    rig.turn().await;
    assert!(rig.keys().contains(&key));
}

#[tokio::test(start_paused = true)]
async fn a_try_due_while_live_is_busy_waits_on() {
    let mut rig = rig();
    let key = hub_key("band", TRACK, MONITORING, false);
    rig.failed(TRACK, MONITORING, "timeout");
    rig.router.states.get_mut("band").unwrap().busy = true;
    rig.turn().await;
    assert!(!rig.keys().contains(&key));
    rig.router.states.get_mut("band").unwrap().busy = false;
    rig.turn().await;
    assert!(rig.keys().contains(&key));
}

#[tokio::test(start_paused = true)]
async fn while_a_tracks_devices_are_read_nothing_is_written_and_nothing_heard_counts() {
    let mut rig = rig();
    let page = attach(&mut rig.router, 1);
    rig.found(-40).await;
    rig.router.trim.known.written(&vox(), -40, 5);
    let busy = "the track or its devices changed and are being read";
    let refused = |rig: &mut Rig| {
        rig.set(0);
        match &page_told(&page).1[..] {
            [ServerMsg::Error { message, .. }] => message.clone(),
            other => panic!("{other:?}"),
        }
    };
    // A device put in before it: until its walk ends the old place names a
    // device that is no trim.
    rig.heard(TRACK, "devices", devices(&["Gate", "Trim IN 1"]));
    let walk = rig.asked().await;
    rig.gain(77);
    rig.rest();
    assert_eq!(refused(&mut rig), busy);
    walk.answer(vec![json!({"ok": false, "error": "no"}), ok(Value::Null)]);
    rig.turn().await;
    // The walk failed: the same until a later one ends.
    rig.rest();
    assert_eq!(refused(&mut rig), busy);
    assert_eq!(rig.changes(), []);
    assert_eq!(rig.device().tenths, Some(-40));
    rig.turn().await;
    rig.heard(TRACK, "devices", devices(&["Gate", "Trim IN 1"]));
    let path = format!("{TRACK} devices 2");
    rig.asked().await.answer(utility(&path).to_vec());
    rig.turn().await;
    let moved = format!("{path} parameters 5");
    rig.heard(&moved, "value", json!(value_of(-40)));
    rig.set(0);
    let asked = rig.asked().await;
    assert_eq!(
        asked.commands[0]["target"],
        json!({"$ref": format!("{path} #5"), "class": "DeviceParameter"})
    );
}

#[tokio::test]
async fn a_new_device_on_the_track_is_no_opened_set() {
    let mut rig = rig();
    rig.found(-40).await;
    let _ = attach(&mut rig.router, 1);
    rig.set(0);
    rig.asked()
        .await
        .answer(vec![ok(Value::Null), ok(json!(0.0))]);
    rig.turn().await;
    let unsaved = rig.device().unsaved;
    assert_eq!(unsaved.map(|u| u.old), Some(Some(-40)));
    assert_eq!(rig.item().changed, unsaved.map(|u| u.ms));
    assert_eq!(rig.changes(), [(-40, 0, ChangeBy::Page)]);
    // Another device behind it, the trim as it was: still not saved.
    rig.heard(TRACK, "devices", devices(&["Trim IN 1", "Echo"]));
    rig.walked().await;
    rig.gain(0);
    rig.rest();
    assert_eq!(
        (rig.device().tenths, rig.device().unsaved),
        (Some(0), unsaved)
    );
    // Turned by hand just before the next one: a hand did it, not the set.
    rig.heard(TRACK, "devices", devices(&["Trim IN 1"]));
    rig.walked().await;
    rig.gain(-15);
    assert_eq!(rig.changes(), [], "it does not rest yet");
    assert_eq!(rig.device().tenths, Some(0));
    rig.rest();
    assert_eq!(rig.changes(), [(0, -15, ChangeBy::Live)]);
    assert_eq!(rig.device().was, None);
}

#[tokio::test]
async fn only_a_set_that_closed_was_saved_or_left() {
    let mut rig = rig();
    rig.found(-40).await;
    let _ = attach(&mut rig.router, 1);
    rig.set(0);
    rig.asked()
        .await
        .answer(vec![ok(Value::Null), ok(json!(0.0))]);
    rig.turn().await;
    let unsaved = rig.device().unsaved;
    // The connection dropped: the same set is open.
    rig.disconnect();
    rig.connect();
    rig.found(0).await;
    assert_eq!(
        (rig.device().tenths, rig.device().unsaved),
        (Some(0), unsaved)
    );
    assert!(unsaved.is_some());
    // The script said the set goes: opened again with the trim it has now,
    // it was saved. The word is kept at once, the hub can stop meanwhile.
    let _ = rig.jobs.try_iter().count();
    rig.router.handle(RouterMsg::Live {
        instance: "band".into(),
        event: LiveEvent::SetClosed,
    });
    let kept: Vec<String> = rig
        .jobs
        .try_iter()
        .filter_map(|job| match job {
            Job::File { name: KNOWN, text } => Some(text),
            _ => None,
        })
        .collect();
    assert_eq!(kept.len(), 1);
    assert!(kept[0].contains(r#""closed":true"#), "{}", kept[0]);
    rig.disconnect();
    rig.connect();
    rig.found(0).await;
    assert_eq!((rig.device().tenths, rig.device().unsaved), (Some(0), None));
}

#[tokio::test]
async fn another_mic_on_the_track_begins_anew() {
    let mut rig = rig();
    rig.found(-40).await;
    rig.sing(0, 1, -293);
    // A track put in before it: its place has the neighbour now.
    rig.router.lufs.points = vec![mic(TRACK, "Vox 0"), mic("live_set tracks 4", "Vox 1")];
    rig.router.trim_layout();
    let told: Vec<_> = rig
        .router
        .trim
        .told
        .iter()
        .map(|i| (i.label.as_str(), i.trims.len()))
        .collect();
    assert_eq!(told, [("Vox 0", 0), ("Vox 1", 0)]);
    assert_eq!(rig.router.trim.mics[0].monitoring, None);
    assert_eq!(rig.keys().len(), 6, "devices, monitoring and input of both");
    // It is walked although its list was heard for the other one.
    rig.found(20).await;
    assert_eq!(rig.device().tenths, Some(20));
    assert_eq!(rig.changes(), []);
}

#[tokio::test]
async fn a_page_writes_the_trim_and_hears_when_live_has_it() {
    let mut rig = rig();
    let page = attach(&mut rig.router, 1);
    rig.found(-40).await;
    rig.sing(0, 130, -293);
    assert_eq!((rig.item().off, rig.item().hint), (Some(4), Some(4)));
    let _ = (page_told(&page), rig.changes());
    rig.router.trim_msg(set("a", 0));
    // A second one while the first is on its way is refused.
    rig.router.trim_msg(set("b", 10));
    let asked = rig.asked().await;
    assert_eq!(
        asked.commands,
        [
            json!({"target": {"$ref": GAIN, "class": "DeviceParameter"}, "name": "set_prop",
                "args": {"prop": "value", "value": 0.0}}),
            json!({"target": {"$ref": GAIN, "class": "DeviceParameter"}, "name": "get_prop",
                "args": {"prop": "value"}}),
        ]
    );
    assert!(rig.script.try_call().is_none());
    // Live tells the new value before it answers the call: no hand did it.
    rig.gain(0);
    rig.router.trim_take(crate::events::now_ms() + REST_MS);
    assert_eq!(rig.changes(), []);
    asked.answer(vec![ok(Value::Null), ok(json!(0.0))]);
    rig.turn().await;
    assert_eq!(rig.device().tenths, Some(0));
    assert_eq!(rig.device().unsaved.and_then(|u: Unsaved| u.old), Some(-40));
    assert_eq!(
        (rig.item().off, rig.item().hint, rig.item().minutes),
        (None, None, 0)
    );
    let (trims, answers) = page_told(&page);
    assert_eq!(trims.as_deref(), Some(rig.router.trim.told.as_slice()));
    assert_eq!(
        answers,
        [
            ServerMsg::Error {
                id: Some("b".into()),
                message: "another change is on its way".into(),
            },
            ServerMsg::Result {
                id: "a".into(),
                data: vec![json!(0)],
            },
        ]
    );
    let mut kept: Vec<MicLine> = Vec::new();
    let mut changes = Vec::new();
    for job in rig.jobs.try_iter() {
        match job {
            Job::Lines { lines, .. } => kept = lines,
            Job::Change(c) => changes.push((c.old, c.new, c.by)),
            Job::File { .. } | Job::Done(_) => {}
        }
    }
    assert_eq!(changes, [(-40, 0, ChangeBy::Page)]);
    assert_eq!((kept[0].off, kept[0].trim), (Some(4), Some(-40)));
    let said: Vec<Value> = records(&rig.records)
        .into_iter()
        .filter(|r| r["ev"] == "trim" && r["what"] == "changed")
        .collect();
    assert_eq!(said.len(), 1);
    assert_eq!(
        (&said[0]["old_db"], &said[0]["new_db"], &said[0]["by"]),
        (&json!(-4.0), &json!(0.0), &json!("page"))
    );
    // The next one may come.
    rig.router.trim_msg(set("c", 10));
    assert!(rig.script.try_call().is_some());
}

#[tokio::test]
async fn a_change_that_cannot_be_is_refused_before_anything_reaches_live() {
    let mut rig = rig();
    let page = attach(&mut rig.router, 1);
    let set = |target: &str, device: &str, tenths| TrimMsg::Set {
        client: 1,
        id: "a".into(),
        instance: "band".into(),
        target: target.into(),
        device: device.into(),
        tenths,
    };
    let refused = |rig: &mut Rig, msg| {
        rig.router.trim_msg(msg);
        match page_told(&page).1.as_slice() {
            [ServerMsg::Error { message, .. }] => message.clone(),
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(
        refused(&mut rig, set(TRACK, "Trim IN 1", 0)),
        "unknown trim"
    );
    rig.heard(TRACK, "devices", devices(&["Trim IN 1"]));
    let answer = utility(&format!("{TRACK} devices 1")).to_vec();
    rig.asked().await.answer(answer);
    rig.turn().await;
    assert_eq!(
        refused(&mut rig, set(TRACK, "Trim IN 1", 0)),
        "the trim is not known yet"
    );
    rig.gain(-40);
    for (msg, why) in [
        (set(TRACK, "Trim IN 1", 5), "no trim to offer: 0.5 dB"),
        (set(TRACK, "Trim IN 1", 250), "no trim to offer: 25 dB"),
        (set(TRACK, "Trim IN 2", 0), "unknown trim"),
        (set("live_set tracks 4", "Trim IN 1", 0), "unknown mic"),
    ] {
        assert_eq!(refused(&mut rig, msg), why);
    }
    // A page whose layout is from before the band came back (#329).
    rig.router.places.came_back("band", 2);
    rig.router.places.shows(1, 1);
    let old = refused(&mut rig, set(TRACK, "Trim IN 1", 0));
    assert_eq!(old, "the track or its devices changed and are being read");
    assert!(rig.script.try_call().is_none());
    rig.router.places.shows(1, 2);
    rig.router.trim_msg(set(TRACK, "Trim IN 1", 0));
    assert!(rig.script.try_call().is_some());
}

#[tokio::test]
async fn a_write_live_does_not_take_is_an_error_and_no_change() {
    let mut rig = rig();
    let page = attach(&mut rig.router, 1);
    rig.found(-40).await;
    for (slots, why) in [
        (
            vec![
                json!({"ok": false, "error": "no such path"}),
                ok(json!(0.0)),
            ],
            "no such path",
        ),
        (vec![ok(Value::Null)], UNANSWERED),
        (
            vec![ok(Value::Null), ok(json!(value_of(-40)))],
            "Live reads -4 dB",
        ),
    ] {
        rig.set(0);
        rig.asked().await.answer(slots);
        rig.turn().await;
        let [ServerMsg::Error { message, .. }] = &page_told(&page).1[..] else {
            panic!("no error");
        };
        assert_eq!(message, why);
        assert_eq!(
            (rig.device().tenths, rig.device().unsaved),
            (Some(-40), None)
        );
    }
    assert_eq!(rig.changes(), []);
}

/// The one error a page got.
fn refused_with(page: &Outbox) -> String {
    match &page_told(page).1[..] {
        [ServerMsg::Error { message, .. }] => message.clone(),
        other => panic!("{other:?}"),
    }
}

#[tokio::test(start_paused = true)]
async fn a_write_a_hanging_live_does_late_is_still_the_pages() {
    let mut rig = rig();
    let page = attach(&mut rig.router, 1);
    rig.found(-40).await;
    rig.set(0);
    // Live hangs: nobody answers in time, the write is queued there.
    let _held = rig.asked().await;
    rig.turn().await;
    assert_eq!(refused_with(&page), UNANSWERED);
    assert_eq!(rig.device().tenths, Some(-40));
    // Another value first (a hand on the way): it is not the page's.
    rig.gain(-10);
    rig.rest();
    assert_eq!(rig.changes(), [(-40, -10, ChangeBy::Live)]);
    // Live goes on and says it: the set has to be saved, at once.
    rig.gain(0);
    rig.router.trim_take(crate::events::now_ms());
    rig.router.trim_tell();
    assert_eq!(rig.changes(), [(-10, 0, ChangeBy::Page)]);
    assert_eq!(
        rig.device().unsaved.map(|u: Unsaved| u.old),
        Some(Some(-10))
    );
    // It came once: the same value again is a hand's.
    rig.gain(-20);
    rig.rest();
    rig.gain(0);
    rig.rest();
    assert_eq!(
        rig.changes(),
        [(0, -20, ChangeBy::Live), (-20, 0, ChangeBy::Live)]
    );
}

#[tokio::test(start_paused = true)]
async fn a_write_answered_makes_one_without_an_answer_void() {
    let mut rig = rig();
    let _page = attach(&mut rig.router, 1);
    rig.found(-40).await;
    rig.set(0);
    let _held = rig.asked().await;
    rig.turn().await;
    // The next one is done after it.
    rig.set(0);
    rig.asked()
        .await
        .answer(vec![ok(Value::Null), ok(json!(0.0))]);
    rig.turn().await;
    assert_eq!(rig.changes(), [(-40, 0, ChangeBy::Page)]);
    rig.gain(-20);
    rig.rest();
    rig.gain(0);
    rig.router.trim_take(crate::events::now_ms());
    assert_eq!(rig.changes(), [(0, -20, ChangeBy::Live)], "a hand's");
}

#[tokio::test(start_paused = true)]
async fn a_value_live_said_without_an_answer_is_the_answer() {
    let mut rig = rig();
    let page = attach(&mut rig.router, 1);
    rig.found(-40).await;
    rig.set(0);
    let _held = rig.asked().await;
    rig.gain(0);
    rig.turn().await;
    let answers = page_told(&page).1;
    assert_eq!(
        answers,
        [ServerMsg::Result {
            id: "a".into(),
            data: vec![json!(0)],
        }]
    );
    assert_eq!(rig.changes(), [(-40, 0, ChangeBy::Page)]);
    assert!(rig.device().unsaved.is_some());
}

#[tokio::test(start_paused = true)]
async fn a_write_the_connection_broke_on_is_the_pages_when_the_set_has_it() {
    for (closed, now, changes, was) in [
        // The same set has it: the page did it, it has to be saved.
        (false, 0, vec![(-40, 0, ChangeBy::Page)], None),
        // It has the value before: the write never came.
        (false, -40, vec![], None),
        // The set went and came: it was saved with it.
        (true, 0, vec![(-40, 0, ChangeBy::Set)], Some(-40)),
    ] {
        let mut rig = rig();
        let page = attach(&mut rig.router, 1);
        rig.found(-40).await;
        rig.set(0);
        drop(rig.asked().await);
        if closed {
            rig.router.trim_set_closed("band");
        }
        rig.disconnect();
        rig.turn().await;
        assert_eq!(refused_with(&page), UNANSWERED);
        rig.connect();
        rig.found(now).await;
        let page_did = !closed && now == 0;
        assert_eq!(rig.changes(), changes, "{closed} {now}");
        assert_eq!(
            (rig.device().was, rig.device().unsaved.is_some()),
            (was, page_did)
        );
        // Whichever it was, nothing is on its way any more.
        assert!(rig.router.trim.late.is_empty());
    }
}

#[tokio::test]
async fn a_busy_live_is_asked_for_no_write() {
    let mut rig = rig();
    let page = attach(&mut rig.router, 1);
    rig.found(-40).await;
    rig.router.states.get_mut("band").unwrap().busy = true;
    rig.set(0);
    assert_eq!(refused_with(&page), "Live is busy");
    assert!(rig.script.try_call().is_none());
}

#[tokio::test]
async fn while_the_sets_tracks_are_read_a_mic_can_be_its_neighbour() {
    let mut rig = rig();
    let page = attach(&mut rig.router, 1);
    // A set loaded: what the first value belongs to is not known yet.
    rig.router.markers_pending = Some(Vec::new());
    rig.found(-40).await;
    rig.rest();
    assert!(rig.router.trim.known.get(&vox()).is_none());
    rig.router.markers_pending = None;
    rig.router.trim_take(crate::events::now_ms());
    assert_eq!(
        rig.router.trim.known.get(&vox()).map(|k| k.tenths),
        Some(-40)
    );
    // The set opened again: the value known is the set's before, no page
    // is told it as the trim's nor writes over what the set opened with.
    rig.router.trim_set_closed("band");
    rig.disconnect();
    rig.connect();
    rig.router.markers_pending = Some(Vec::new());
    rig.found(-50).await;
    assert_eq!(rig.device().tenths, None);
    rig.router.markers_pending = None;
    rig.set(0);
    assert_eq!(refused_with(&page), "the trim is not known yet");
    rig.router.trim_take(crate::events::now_ms());
    rig.router.trim_tell();
    assert_eq!(
        (rig.device().tenths, rig.device().was),
        (Some(-50), Some(-40))
    );
    assert_eq!(rig.changes(), [(-40, -50, ChangeBy::Set)]);
    // A track put in before it: the neighbour's trim has the same name.
    rig.router.markers_pending = Some(Vec::new());
    rig.gain(30);
    rig.rest();
    rig.set(0);
    assert_eq!(
        refused_with(&page),
        "the track or its devices changed and are being read"
    );
    assert!(rig.script.try_call().is_none());
    assert_eq!(rig.changes(), []);
}

#[tokio::test(start_paused = true)]
async fn a_list_given_up_is_walked_again_once_its_devices_change() {
    let mut rig = rig();
    let refuse = || vec![json!({"ok": false, "error": "no"}), ok(Value::Null)];
    let key = hub_key("band", TRACK, "devices", false);
    for _ in 0..24 {
        rig.heard(TRACK, "devices", devices(&["Trim IN 1"]));
        rig.asked().await.answer(refuse());
        rig.turn().await;
        assert!(!rig.keys().contains(&key));
        rig.turn().await;
    }
    rig.heard(TRACK, "devices", devices(&["Trim IN 1"]));
    rig.asked().await.answer(refuse());
    rig.turn().await;
    assert!(rig.keys().contains(&key), "it stays followed");
    // A new layout asks Live for it again.
    rig.router.subs.connected("band");
    let asked = |rig: &mut Rig| {
        let out = rig.router.subs.drain_outgoing();
        out.iter()
            .flat_map(|o| &o.commands)
            .any(|c| c["args"]["prop"] == "devices")
    };
    assert!(asked(&mut rig));
    assert!(!asked(&mut rig));
    rig.router.trim_layout();
    assert!(asked(&mut rig));
    rig.heard(TRACK, "devices", devices(&["Trim IN 1", "Echo"]));
    rig.walked().await;
    rig.gain(-40);
    assert_eq!(rig.device().tenths, Some(-40));
}

#[tokio::test]
async fn a_trim_turned_in_live_counts_once_it_rests() {
    let mut rig = rig();
    rig.found(-40).await;
    rig.gain(-30);
    rig.gain(-15);
    let at = rig.router.trim.mics[0].trims[0].heard.map(|(_, at)| at);
    let rests = at.expect("heard") + REST_MS;
    rig.router.trim_take(rests - 1);
    assert_eq!(rig.changes(), []);
    rig.router.trim_take(rests);
    assert_eq!(rig.changes(), [(-40, -15, ChangeBy::Live)]);
    rig.router.trim_tell();
    assert_eq!((rig.device().tenths, rig.device().was), (Some(-15), None));
}

#[tokio::test]
async fn a_set_opened_again_with_the_old_trim_says_so() {
    let mut rig = rig();
    rig.found(-40).await;
    rig.router.trim.known.written(&vox(), 0, 5);
    rig.router.trim_set_closed("band");
    rig.disconnect();
    assert_eq!(rig.item().trims, [], "nothing is known of a set that went");
    assert!(rig.keys().is_empty());
    rig.router.trim_connected("band");
    assert!(rig.keys().is_empty(), "not online yet");
    rig.connect();
    assert_eq!(rig.keys().len(), 3);
    let _ = rig.changes();
    rig.found(-40).await;
    assert_eq!(
        (rig.device().tenths, rig.device().was),
        (Some(-40), Some(0))
    );
    assert_eq!(rig.changes(), [(0, -40, ChangeBy::Set)]);
}

#[tokio::test]
async fn only_a_mic_with_a_target_is_judged_and_a_name_only_once() {
    let mut rig = rig();
    rig.found(-40).await;
    let mut readout = mic("live_set tracks 9", "STREAM LUFS");
    readout.mic = false;
    let mut output = mic("live_set tracks 8", "Vocals");
    output.spec = LufsSpec { target: None };
    let mut quieter = mic(TRACK, "Vox 1");
    quieter.spec = LufsSpec { target: Some(-28) };
    rig.router.lufs.points = vec![
        readout,
        quieter,
        output,
        mic("live_set tracks 5", "Vox 1"),
        mic("live_set tracks 6", "Vox 2"),
    ];
    rig.router.trim_layout();
    let told: Vec<_> = rig
        .router
        .trim
        .told
        .iter()
        .map(|i| (i.target.as_str(), i.label.as_str(), i.goal, i.trims.len()))
        .collect();
    assert_eq!(
        told,
        [
            (TRACK, "Vox 1", -28, 1),
            ("live_set tracks 6", "Vox 2", -25, 0)
        ],
        "a mic that stays keeps its trims"
    );
    // A page is told at its attach; with no mic there is nothing to say.
    let page = attach(&mut rig.router, 1);
    assert_eq!(page_told(&page).0.map(|t| t.len()), Some(2));
    rig.router.lufs.points = Vec::new();
    rig.router.trim_layout();
    assert_eq!(page_told(&page).0, Some(Vec::new()));
    assert!(rig.keys().is_empty());
    let late = attach(&mut rig.router, 2);
    assert_eq!(page_told(&late).0, None);
}

#[tokio::test]
async fn a_second_counts_only_while_the_track_passes_its_input() {
    let mut rig = rig();
    rig.found(-40).await;
    rig.sing(0, 60, -293);
    let first = rig.item().first;
    assert_eq!((rig.item().minutes, first), (1, Some(SUNDAY)));
    let reading = [LufsItem {
        instance: "band".into(),
        target: TRACK.into(),
        tenths: Some(-293),
        voice: None,
        problem: None,
    }];
    let mut secs = 60;
    let mut minute = |rig: &mut Rig| {
        for s in secs..secs + 60 {
            let ms = SUNDAY + s * 1000;
            rig.router.trim_judge(ms, "2026-12-20", &reading);
        }
        secs += 60;
        rig.router.trim_tell();
        rig.item().minutes
    };
    // Auto and not armed: the old takes play.
    rig.heard(TRACK, MONITORING, json!(1));
    assert_eq!(minute(&mut rig), 1);
    let point = ("band".to_string(), TRACK.to_string());
    rig.router.lufs.faders.entry(point).or_default().arm = Some(true);
    assert_eq!(minute(&mut rig), 2);
    rig.heard(TRACK, MONITORING, json!({"$enum": "OFF", "value": 2}));
    assert_eq!(minute(&mut rig), 2);
    rig.heard(TRACK, MONITORING, json!(0));
    // Muted: its device reads the microphone, and who sings is somebody
    // else with the same one.
    rig.muted(TRACK, true);
    assert_eq!(minute(&mut rig), 2);
    rig.muted(TRACK, false);
    assert_eq!(minute(&mut rig), 3);
    rig.router.transport.get_mut("band").unwrap().playing = Some(false);
    assert_eq!(minute(&mut rig), 3);
}

#[tokio::test]
async fn the_tick_judges_each_second_once_and_keeps_the_day_now_and_then() {
    let mut rig = rig();
    rig.found(-40).await;
    let _ = rig.jobs.try_iter().count();
    rig.sing(0, 130, -293);
    assert_eq!(rig.jobs.try_iter().count(), 0, "nothing kept by itself");
    let kept = |rig: &mut Rig, ms: i64| {
        rig.router.trim_tick(SUNDAY + ms);
        let mut names = Vec::new();
        for job in rig.jobs.try_iter() {
            names.push(match job {
                Job::Lines { day, lines } => format!("{day} {}", lines.len()),
                Job::File { name, .. } => name.to_string(),
                Job::Change(_) => "change".to_string(),
                Job::Done(_) => "done".to_string(),
            });
        }
        names
    };
    let day = ["2026-12-20 1".to_string(), TODAY.to_string()];
    assert_eq!(kept(&mut rig, 200_000), day);
    // Nothing was sung since.
    assert!(kept(&mut rig, 300_000).is_empty());
    rig.sing(301, 1, -293);
    assert!(kept(&mut rig, 200_000 + KEEP_MS - 1).is_empty());
    assert_eq!(kept(&mut rig, 200_000 + KEEP_MS), day);
    // A new day: what is left of the old one is kept first, then it is new.
    rig.sing(302, 1, -293);
    assert_eq!(kept(&mut rig, 86_400_000), day);
    assert_eq!((rig.item().off, rig.item().first), (None, None));
}

#[tokio::test]
async fn a_moved_verdict_is_a_record_and_the_status_has_the_mics() {
    let mut rig = rig();
    rig.found(-40).await;
    let _ = records(&rig.records);
    rig.sing(0, 119, -293);
    assert!(records(&rig.records).is_empty());
    rig.sing(119, 200, -293);
    let said = records(&rig.records);
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(
        (
            &said[0]["what"],
            &said[0]["label"],
            &said[0]["off_db"],
            &said[0]["hint"]
        ),
        (&json!("verdict"), &json!("Vox 1"), &json!(4), &json!(true))
    );
    assert_eq!(said[0]["level_lufs"], json!(-29.3));
    assert_eq!(rig.router.lufs_status().trims, rig.router.trim.told);
}

#[tokio::test]
async fn a_restarted_hub_goes_on_with_the_day_and_its_trims() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join(crate::trims::FOLDER);
    std::fs::create_dir(&folder).unwrap();
    let mut judge = Judge::default();
    judge.begin("2026-12-20");
    let vox = mic(TRACK, "Vox 1");
    let io = MicIo::of(vox.clone()).unwrap();
    for s in 0..130 {
        judge.second(&io.mic(), SUNDAY + s * 1000, -293, None);
    }
    let mut known = KnownTrims::default();
    known.opened(&io.id("Trim IN 1"), 0, 1);
    std::fs::write(folder.join(TODAY), serde_json::to_string(&judge).unwrap()).unwrap();
    std::fs::write(folder.join(KNOWN), serde_json::to_string(&known).unwrap()).unwrap();
    let (store, _jobs) = TrimStore::channel(dir.path());
    let mut rig = rig();
    rig.router = rig.router.with_trims(store);
    rig.router.trim_tell();
    assert_eq!(rig.item().off, Some(4));
    rig.found(-40).await;
    assert_eq!(rig.device().was, Some(0), "changed while the hub was away");
}

#[test]
fn live_says_the_monitoring_as_an_enum_or_a_number() {
    assert_eq!(
        monitoring_of(&json!({"$enum": "AUTO", "value": 1})),
        Some(Monitoring::Auto)
    );
    assert_eq!(monitoring_of(&json!(0)), Some(Monitoring::In));
    assert_eq!(monitoring_of(&json!(null)), None);
    assert_eq!(monitoring_of(&json!(7)), None);
}

const TRACK_2: &str = "live_set tracks 4";
const OUTPUT_2: &str = "live_set tracks 4 devices 1 parameters 5";

fn reading(target: &str, tenths: i16) -> LufsItem {
    LufsItem {
        instance: "band".into(),
        target: target.into(),
        tenths: Some(tenths),
        voice: None,
        problem: None,
    }
}

/// `Vox 1` and `Vox 2`, each with one trim of the same name, at -4 dB and
/// at +2 dB, the table knowing its Live.
async fn duo() -> Rig {
    let mut rig = rig();
    rig.router.subs.connected("band");
    rig.router.lufs.points = vec![mic(TRACK, "Vox 1"), mic(TRACK_2, "Vox 2")];
    rig.router.trim_layout();
    for (track, output, tenths) in [(TRACK, OUTPUT, -40), (TRACK_2, OUTPUT_2, 20)] {
        rig.heard(track, "devices", devices(&["Trim IN 1"]));
        let asked = rig.asked().await;
        asked.answer(utility(&format!("{track} devices 1")).to_vec());
        rig.turn().await;
        rig.heard(output, "value", json!(value_of(tenths)));
    }
    rig
}

impl Rig {
    /// What each mic's one trim is told as.
    fn both(&self) -> Vec<Option<i16>> {
        let told = &self.router.trim.told;
        told.iter().map(|i| i.trims[0].tenths).collect()
    }

    /// The values asked for from Live since the last look.
    fn asked_for(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        for batch in self.router.subs.drain_outgoing() {
            for command in batch.commands {
                if command["name"] == "add_listener" {
                    let prop = command["args"]["prop"].as_str().unwrap();
                    let target = command["target"].as_str().unwrap();
                    out.push(format!("{target} {prop}"));
                }
            }
        }
        out.sort();
        out
    }
}

#[tokio::test]
async fn each_mic_hears_only_its_own_track() {
    let mut rig = duo().await;
    assert_eq!(rig.both(), [Some(-40), Some(20)]);
    rig.heard(TRACK_2, MONITORING, json!({"$enum": "OFF", "value": 2}));
    let mics = &rig.router.trim.mics;
    assert_eq!(mics[0].monitoring, None);
    assert_eq!(mics[1].monitoring, monitoring_of(&json!(2)));
    // Each has its own level, in whatever order the readings come.
    for track in [TRACK, TRACK_2] {
        rig.heard(track, MONITORING, json!({"$enum": "IN", "value": 0}));
        rig.muted(track, false);
    }
    rig.router.transport.get_mut("band").unwrap().playing = Some(true);
    let readings = [reading(TRACK_2, -250), reading(TRACK, -293)];
    for s in 0..130 {
        let ms = SUNDAY + s * 1000;
        rig.router.trim_judge(ms, "2026-12-20", &readings);
    }
    rig.router.trim_tell();
    let told = &rig.router.trim.told;
    assert_eq!((told[0].off, told[1].off), (Some(4), Some(0)));
}

#[tokio::test]
async fn a_page_writes_the_one_mics_trim_it_named() {
    let mut rig = duo().await;
    // Twice: once written, it is that mic's trim that is free again.
    for tenths in [0, 10] {
        rig.router.trim_msg(TrimMsg::Set {
            client: 1,
            id: "a".into(),
            instance: "band".into(),
            target: TRACK_2.into(),
            device: "Trim IN 1".into(),
            tenths,
        });
        let asked = rig.asked().await;
        asked.answer(vec![ok(Value::Null), ok(json!(value_of(tenths)))]);
        rig.turn().await;
        assert_eq!(rig.both(), [Some(-40), Some(tenths)]);
    }
}

#[tokio::test]
async fn only_what_changed_is_asked_for_again() {
    let mut rig = duo().await;
    let all = [
        format!("{TRACK} {DEVICES}"),
        format!("{OUTPUT} value"),
        format!("{TRACK_2} {DEVICES}"),
        format!("{OUTPUT_2} value"),
    ];
    let first = rig.asked_for();
    assert!(all.iter().all(|key| first.contains(key)), "{first:?}");
    rig.router.trim_follow();
    assert_eq!(rig.asked_for(), [""; 0]);
    // A device put in: this track's trim is another place now.
    rig.heard(TRACK_2, "devices", devices(&["Gate", "Trim IN 1"]));
    let path = format!("{TRACK_2} devices 2");
    rig.asked().await.answer(utility(&path).to_vec());
    rig.turn().await;
    assert_eq!(rig.asked_for(), [format!("{path} parameters 5 value")]);
    // Another mic on the first track: its devices are listed for it, and
    // the second mic's go on.
    rig.router.lufs.points[0].label = "Vox 0".into();
    rig.router.trim_layout();
    let track = [DEVICES, MONITORING, INPUT].map(|prop| format!("{TRACK} {prop}"));
    let mut asked = track.to_vec();
    asked.sort();
    assert_eq!(rig.asked_for(), asked);
}

#[tokio::test]
async fn a_walk_of_an_older_list_is_void() {
    let mut rig = rig();
    rig.heard(TRACK, "devices", devices(&["Trim IN 1"]));
    let older = rig.asked().await;
    rig.heard(TRACK, "devices", devices(&["Gate", "Trim IN 1"]));
    let newer = rig.asked().await;
    older.answer(utility(&format!("{TRACK} devices 1")).to_vec());
    rig.turn().await;
    assert_eq!(rig.item().trims, [], "its trim stood elsewhere");
    let path = format!("{TRACK} devices 2");
    newer.answer(utility(&path).to_vec());
    rig.turn().await;
    let gain = hub_key("band", &format!("{path} parameters 5"), "value", false);
    assert!(rig.keys().contains(&gain));
}

#[tokio::test]
async fn a_second_tick_of_one_second_does_nothing() {
    let mut rig = rig();
    rig.found(-40).await;
    rig.router.trim_tick(SUNDAY);
    rig.sing(0, 130, -293);
    let _ = rig.jobs.try_iter().count();
    // Long since the day was kept: the next second keeps it, not this one.
    rig.router.trim.kept_ms = 0;
    rig.router.trim_tick(SUNDAY + 999);
    assert_eq!(rig.jobs.try_iter().count(), 0);
    rig.router.trim_tick(SUNDAY + 1000);
    assert_eq!(rig.jobs.try_iter().count(), 2);
}

#[tokio::test]
async fn a_verdict_moves_against_what_the_same_mic_was_told_as() {
    let mut rig = duo().await;
    rig.router.trim_tell();
    let [mut first, mut second] = [0, 1].map(|i| rig.router.trim.told[i].clone());
    first.off = Some(4);
    second.off = None;
    let mut elsewhere = first.clone();
    elsewhere.instance = "mbc".into();
    elsewhere.off = Some(-2);
    let told = [second.clone(), elsewhere, first.clone()];
    assert!(!moved(&told, &first) && !moved(&told, &second));
    let mut now = first.clone();
    now.hint = Some(4);
    assert!(moved(&told, &now));
    // One not told before has moved once it says something.
    assert!(moved(&told[..1], &first) && !moved(&[], &second));
}
