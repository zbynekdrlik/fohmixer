use std::collections::BTreeMap as Map;
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::Receiver;

use fohmixer_proto::layout::strip_path;
use tokio::sync::mpsc::UnboundedReceiver;

use super::super::RouterIo;
use super::super::tests::{attach, records, set_msg};
use super::*;
use crate::live::client::{Asked, LiveEvent, Script, scripted};
use crate::rules::HubState;

const HAND: &str = "live_set tracks 0";
const SINGER: &str = "live_set tracks 4";

fn ok(data: Value) -> Value {
    json!({"ok": true, "data": data})
}

fn refusal(why: &str) -> Value {
    json!({"ok": false, "error": why})
}

fn track(target: &str) -> DfbTrack {
    DfbTrack {
        instance: "master".into(),
        target: target.into(),
        number: None,
    }
}

/// A module on a strip of a mixer, its number by its tag.
fn at_mixer(id: &str, number: Option<u32>) -> DfbTrack {
    DfbTrack {
        number,
        ..track(&strip_path(id))
    }
}

fn param(target: &str, name: &str) -> String {
    format!("{target} devices[name=dfb] parameters[name={name}]")
}

struct Rig {
    router: Router,
    own: UnboundedReceiver<RouterMsg>,
    records: Receiver<Value>,
    script: Script,
    dir: tempfile::TempDir,
}

/// A router with a module on a hand mic and on a singer's, its Live online
/// and answered by the test, the modules' files in the test's folder.
fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let (live, script) = scripted("master");
    let (tx, own) = tokio::sync::mpsc::unbounded_channel();
    let (events, records) = crate::events::EventLog::channel(1024);
    let mut router = Router::new(
        Map::from([("master".to_string(), live)]),
        HubState::default(),
        dir.path().to_path_buf(),
        RouterIo { tx, events },
    )
    .with_dfb(dir.path().to_path_buf());
    router.states.get_mut("master").expect("master").online = true;
    router.dfb_layout(vec![track(HAND), track(SINGER)]);
    Rig {
        router,
        own,
        records,
        script,
        dir,
    }
}

impl Rig {
    /// The next message of the modules' own, handed to the router. One that
    /// never comes ends the test instead of holding it.
    async fn turn(&mut self) {
        loop {
            let next = tokio::time::timeout(Duration::from_secs(20), self.own.recv());
            let msg = next.await.expect("a message in time").expect("a message");
            if let RouterMsg::Dfb(msg) = msg {
                return self.router.dfb_msg(msg);
            }
        }
    }

    async fn call(&mut self) -> Option<Asked> {
        for _ in 0..200 {
            if let Some(asked) = self.script.try_call() {
                return Some(asked);
            }
            tokio::task::yield_now().await;
        }
        None
    }

    async fn asked(&mut self) -> Asked {
        self.call().await.expect("a call")
    }

    fn delivered(&mut self, target: &str, prop: &str, said: Result<Value, &str>) {
        let with_text = target.ends_with("[name=Microphone]");
        self.router.dfb_delivery(vec![ValueItem {
            sub: hub_key("master", target, prop, with_text),
            value: said.clone().ok(),
            display: None,
            error: said.err().map(str::to_string),
        }]);
    }

    fn amount(&mut self, track: &str, value: f64) {
        self.delivered(&param(track, AMOUNT), "value", Ok(json!(value)));
    }

    fn mute(&mut self, track: &str, on: bool) {
        self.delivered(track, "mute", Ok(json!(on)));
    }

    /// What its mixer says of a module: nothing of a plug-in.
    fn does(&mut self, track: &DfbTrack, said: Value) {
        let target = format!("{} devices[name=dfb]", track.target);
        self.delivered(&target, "does", Ok(said));
    }

    /// The module's own `Muted`, as Live says it.
    fn sleeps(&mut self, track: &str, on: bool) {
        let value = f64::from(u8::from(on));
        self.delivered(&param(track, "Muted"), "value", Ok(json!(value)));
    }

    /// Live holds a plug-in's setting between 0 and 1, whatever it counts:
    /// the number is in its text alone (read on the hall's computer,
    /// 1.1.2027: number 1 of 16 is 0.0625 and "1").
    fn microphone(&mut self, track: &str, number: u8) {
        self.microphone_says(track, f64::from(number) / 16.0, &number.to_string());
    }

    fn microphone_says(&mut self, track: &str, value: f64, text: &str) {
        self.router.dfb_delivery(vec![ValueItem {
            sub: hub_key("master", &param(track, MICROPHONE), "value", true),
            value: Some(json!(value)),
            display: Some(text.to_string()),
            error: None,
        }]);
    }

    /// The connection drops and is there again.
    fn drops(&mut self) {
        self.router.states.get_mut("master").unwrap().online = false;
        self.router.dfb_offline("master");
        assert!(self.router.dfb.subs.is_empty());
        self.router.states.get_mut("master").unwrap().online = true;
        self.router.dfb_connected("master");
    }

    /// The write that is asked of the module's `Muted`, answered well.
    async fn told_muted(&mut self, track: &str) -> f64 {
        let asked = self.asked().await;
        let said = writes(&asked);
        assert_eq!(said.len(), 1);
        assert_eq!(said[0].0, json!(param(track, "Muted")));
        asked.answer(vec![ok(Value::Null)]);
        self.turn().await;
        said[0].1
    }

    /// Answers the rounds that find a track's Gates: one on the track, one
    /// in its rack, a compressor beside them. The writes that come then.
    async fn gates_found(&mut self, target: &str) -> Asked {
        let device = |place: &str, class: &str, name: &str| {
            json!({"$ref": format!("{place}!"), "path": format!("{target} {place}"),
                "class": class, "name": name})
        };
        let asked = self.asked().await;
        assert_eq!(
            asked.commands,
            vec![json!({"target": target, "name": "get_prop", "args": {"prop": "devices"}})]
        );
        asked.answer(vec![ok(json!([
            device("devices 0", "PluginDevice", "dfb"),
            device("devices 1", "Device", "Noise"),
            device("devices 2", "RackDevice", "Voice"),
        ]))]);
        self.asked().await.answer(vec![
            ok(json!("Gate")),
            ok(json!([device("devices 2 chains 0", "Chain", "A")])),
        ]);
        self.asked().await.answer(vec![ok(json!([
            device("devices 2 chains 0 devices 0", "Device", "Gate"),
            device("devices 2 chains 0 devices 1", "Device", "Squash"),
        ]))]);
        self.asked()
            .await
            .answer(vec![ok(json!("Gate")), ok(json!("Compressor2"))]);
        let asked = self.asked().await;
        let of: Vec<_> = asked.commands.iter().map(|c| c["target"].clone()).collect();
        assert_eq!(
            of,
            vec![
                json!({"$ref": "devices 1!"}),
                json!({"$ref": "devices 2 chains 0 devices 0!"})
            ]
        );
        let parameters = |of: &str| {
            ok(json!([
                {"$ref": format!("{of} threshold"), "path": "p", "name": "Threshold"},
                {"$ref": format!("{of} on"), "path": "p", "name": "Device On"},
            ]))
        };
        asked.answer(vec![parameters("first"), parameters("second")]);
        self.asked().await
    }

    /// The same, and both switched.
    async fn gates_switched(&mut self, target: &str) {
        let asked = self.gates_found(target).await;
        asked.answer(vec![ok(Value::Null), ok(Value::Null)]);
        self.turn().await;
    }

    fn file(&self, name: &str, state: &str, takes: f64) {
        write(self.dir.path(), name, state, takes, 0);
    }

    /// The files read at `now`.
    async fn read(&mut self, now: u64) {
        self.router.dfb_tick(now);
        self.turn().await;
    }

    fn told(&self) -> Vec<(String, DfbDoes)> {
        let told = self.router.dfb.told.iter();
        told.map(|i| (i.target.clone(), i.does)).collect()
    }
}

fn write(folder: &Path, name: &str, state: &str, takes: f64, age_ms: i64) {
    let at = (crate::events::now_ms() - age_ms) as f64 / 1000.0;
    let said = json!({"at": at, "state": state, "takes_db": takes, "howls": 0, "fault": false});
    std::fs::write(folder.join(name), said.to_string()).unwrap();
}

/// What a page got of the modules, each time.
fn page_told(outbox: &Arc<Outbox>) -> Vec<Vec<DfbItem>> {
    let msgs = outbox.take().unwrap_or_default().into_iter();
    msgs.filter_map(|msg| match msg {
        ServerMsg::Dfb { items } => Some(items),
        _ => None,
    })
    .collect()
}

/// A write's reference and value.
fn writes(asked: &Asked) -> Vec<(Value, f64)> {
    let write = |c: &Value| {
        assert_eq!(c["name"], "set_prop");
        assert_eq!(c["args"]["prop"], "value");
        (c["target"].clone(), c["args"]["value"].as_f64().unwrap())
    };
    asked.commands.iter().map(write).collect()
}

fn by_ref(id: &str) -> Value {
    json!({"$ref": id, "class": "DeviceParameter"})
}

#[test]
fn the_modules_have_a_subscriber_of_their_own() {
    assert_eq!(DFB_CLIENT, ClientId::MAX - 12);
    assert!(super::super::OWN_CLIENTS.contains(&DFB_CLIENT));
    assert!(is_on(0.1) && is_on(1.0) && !is_on(0.0));
}

#[tokio::test]
async fn each_module_is_followed_by_its_names_while_its_set_is_there() {
    let mut rig = rig();
    let keys = |rig: &Rig| rig.router.dfb.subs.keys().cloned().collect::<Vec<_>>();
    let mut wanted = Vec::new();
    for target in [HAND, SINGER] {
        wanted.push(hub_key("master", &param(target, "Amount"), "value", false));
        wanted.push(hub_key(
            "master",
            &param(target, "Microphone"),
            "value",
            true,
        ));
        wanted.push(hub_key("master", &param(target, "Muted"), "value", false));
        wanted.push(hub_key("master", target, "mute", false));
    }
    wanted.sort();
    assert_eq!(keys(&rig), wanted);
    // A layout without the singer's.
    rig.router.dfb_layout(vec![track(HAND)]);
    assert_eq!(keys(&rig).len(), 4);
    rig.drops();
    assert_eq!(keys(&rig).len(), 4);
}

#[tokio::test]
async fn a_change_of_the_amount_switches_the_tracks_gates_the_other_way() {
    let mut rig = rig();
    // What the set opened with, and the same again, is no change.
    rig.amount(HAND, 0.0);
    rig.amount(HAND, 0.0);
    assert!(rig.call().await.is_none());
    rig.amount(HAND, 1.0);
    let asked = rig.gates_found(HAND).await;
    assert_eq!(
        writes(&asked),
        vec![(by_ref("first on"), 0.0), (by_ref("second on"), 0.0)]
    );
    asked.answer(vec![ok(Value::Null), ok(Value::Null)]);
    rig.turn().await;
    // Less of it is still on.
    rig.amount(HAND, 0.5);
    assert!(rig.call().await.is_none());
    rig.amount(HAND, 0.0);
    let asked = rig.gates_found(HAND).await;
    assert_eq!(writes(&asked)[1], (by_ref("second on"), 1.0));
    asked.answer(vec![ok(Value::Null), ok(Value::Null)]);
    rig.turn().await;
    let switched: Vec<_> = records(&rig.records)
        .into_iter()
        .filter(|r| r["ev"] == "dfb")
        .map(|r| {
            (
                r["what"].clone(),
                r["target"].clone(),
                r["on"].clone(),
                r["devices"].clone(),
            )
        })
        .collect();
    let gates = |on: bool| (json!("gates"), json!(HAND), json!(on), json!(2));
    assert_eq!(switched, vec![gates(false), gates(true)]);
}

#[tokio::test]
async fn a_switch_back_while_the_first_runs_goes_out_after_it() {
    let mut rig = rig();
    rig.amount(HAND, 0.0);
    rig.amount(HAND, 1.0);
    rig.amount(HAND, 0.0);
    let asked = rig.gates_found(HAND).await;
    assert_eq!(writes(&asked)[0].1, 0.0);
    asked.answer(vec![ok(Value::Null), ok(Value::Null)]);
    rig.turn().await;
    let asked = rig.gates_found(HAND).await;
    assert_eq!(writes(&asked)[0].1, 1.0);
}

#[tokio::test]
async fn a_set_opened_again_keeps_its_gates() {
    let mut rig = rig();
    rig.amount(HAND, 0.0);
    rig.router.handle(RouterMsg::Live {
        instance: "master".into(),
        event: LiveEvent::SetClosed,
    });
    rig.drops();
    rig.amount(HAND, 1.0);
    assert!(rig.call().await.is_none());
}

#[tokio::test]
async fn a_change_while_the_connection_was_down_is_made_up_for() {
    let mut rig = rig();
    rig.amount(HAND, 0.0);
    rig.drops();
    rig.amount(HAND, 0.0);
    assert!(rig.call().await.is_none());
    rig.drops();
    rig.amount(HAND, 1.0);
    assert_eq!(writes(&rig.gates_found(HAND).await)[0].1, 0.0);
}

#[tokio::test(start_paused = true)]
async fn gates_still_owed_when_the_connection_drops_are_switched_after_it() {
    let mut rig = rig();
    rig.amount(HAND, 0.0);
    rig.amount(HAND, 1.0);
    // Live does not answer, 24 times more.
    for n in 0..=24 {
        rig.asked()
            .await
            .answer(vec![refusal("no result within 3 s")]);
        rig.turn().await;
        if n < 24 {
            rig.turn().await;
        }
    }
    assert!(rig.call().await.is_none());
    rig.drops();
    let switching = rig.gates_found(HAND).await;
    assert_eq!(writes(&switching)[0].1, 0.0);
    // A change meanwhile waits for it.
    rig.amount(HAND, 0.0);
    assert!(rig.call().await.is_none());
}

#[tokio::test]
async fn what_the_module_said_before_the_connection_dropped_counts_no_more() {
    let mut rig = rig();
    rig.sleeps(HAND, false);
    rig.mute(HAND, false);
    rig.drops();
    // The mute comes first: whether the module sleeps is not known yet.
    rig.mute(HAND, true);
    assert!(rig.call().await.is_none());
    rig.sleeps(HAND, true);
    assert!(rig.call().await.is_none());
}

#[tokio::test]
async fn a_track_without_a_gate_is_left_alone() {
    let mut rig = rig();
    rig.amount(HAND, 0.0);
    rig.amount(HAND, 1.0);
    rig.asked().await.answer(vec![ok(json!([]))]);
    rig.turn().await;
    assert!(rig.call().await.is_none());
    let record = records(&rig.records).pop().unwrap();
    assert_eq!(
        (&record["devices"], &record["error"]),
        (&json!(0), &Value::Null)
    );
}

#[tokio::test]
async fn the_modules_muted_is_held_at_the_tracks_mute() {
    let mut rig = rig();
    // Not before both are known.
    rig.mute(SINGER, true);
    assert!(rig.call().await.is_none());
    rig.sleeps(SINGER, false);
    assert_eq!(rig.told_muted(SINGER).await, 1.0);
    rig.sleeps(SINGER, true);
    rig.mute(SINGER, true);
    assert!(rig.call().await.is_none());
    rig.mute(SINGER, false);
    assert_eq!(rig.told_muted(SINGER).await, 0.0);
    rig.sleeps(SINGER, false);
    assert!(rig.call().await.is_none());
    // A module copied here from a muted track wakes up.
    rig.sleeps(SINGER, true);
    assert_eq!(rig.told_muted(SINGER).await, 0.0);
}

#[tokio::test]
async fn a_mute_taken_back_while_the_module_is_told_is_told_after_it() {
    let mut rig = rig();
    rig.sleeps(HAND, false);
    rig.mute(HAND, true);
    let asked = rig.asked().await;
    assert_eq!(writes(&asked)[0].1, 1.0);
    // Its `Muted` is not heard yet: it will be 1, so 0 is owed.
    rig.mute(HAND, false);
    asked.answer(vec![ok(Value::Null)]);
    rig.turn().await;
    assert_eq!(rig.told_muted(HAND).await, 0.0);
}

#[tokio::test]
async fn a_sleeping_module_whose_strip_goes_is_woken() {
    let mut rig = rig();
    for target in [HAND, SINGER] {
        rig.mute(target, true);
        rig.sleeps(target, true);
    }
    rig.router.dfb_layout(vec![track(HAND)]);
    assert_eq!(rig.told_muted(SINGER).await, 0.0);
    assert!(rig.call().await.is_none());
}

#[tokio::test(start_paused = true)]
async fn a_module_that_cannot_be_told_is_told_again_when_live_was_silent() {
    let mut rig = rig();
    rig.sleeps(HAND, false);
    rig.mute(HAND, true);
    rig.asked().await.answer(vec![refusal("refused")]);
    rig.turn().await;
    rig.sleeps(SINGER, false);
    rig.mute(SINGER, true);
    rig.asked()
        .await
        .answer(vec![refusal("no result within 3 s")]);
    rig.turn().await;
    // Due after the wait.
    rig.turn().await;
    assert_eq!(rig.told_muted(SINGER).await, 1.0);
}

#[tokio::test(start_paused = true)]
async fn a_value_that_cannot_be_followed_is_asked_again_and_stays_followed() {
    let mut rig = rig();
    let amount = param(HAND, AMOUNT);
    let key = hub_key("master", &amount, "value", false);
    for n in 1..=24 {
        // Refused twice in one wait, it is still one wait.
        rig.delivered(&amount, "value", Err("not found"));
        rig.delivered(&amount, "value", Err("not found"));
        assert!(rig.router.dfb.tries.waits(&key), "{n}");
        assert!(rig.router.dfb.subs.contains_key(&key));
        rig.turn().await;
        assert!(!rig.router.dfb.tries.waits(&key), "{n}");
        assert!(rig.own.try_recv().is_err(), "{n}");
    }
    rig.delivered(&amount, "value", Err("not found"));
    tokio::time::sleep(Duration::from_secs(60)).await;
    assert!(rig.own.try_recv().is_err());
    // A module put in an hour later: its switch moves the Gates again.
    rig.amount(HAND, 0.0);
    rig.amount(HAND, 1.0);
    assert_eq!(writes(&rig.gates_found(HAND).await)[0].1, 0.0);
}

#[tokio::test(start_paused = true)]
async fn a_wait_of_a_follow_that_ended_asks_for_nothing() {
    let mut rig = rig();
    let amount = param(SINGER, AMOUNT);
    rig.delivered(&amount, "value", Err("not found"));
    rig.router.dfb_layout(vec![track(HAND)]);
    rig.turn().await;
    assert_eq!(rig.router.dfb.subs.len(), 4);
}

#[tokio::test]
async fn no_file_is_read_until_the_modules_number_is_known() {
    let mut rig = rig();
    rig.file("now.json", "waits", 0.0);
    // Live did not answer: nothing is known.
    rig.delivered(
        &param(HAND, MICROPHONE),
        "value",
        Err("no result within 3 s"),
    );
    rig.read(1000).await;
    assert_eq!(rig.told(), Vec::new());
    // An older module has none: its file is the one without a number.
    rig.delivered(&param(SINGER, MICROPHONE), "value", Err("not found"));
    rig.read(2000).await;
    assert_eq!(rig.told(), vec![(SINGER.to_string(), DfbDoes::Waits)]);
    // Its set closes while its file is read.
    rig.router.dfb_tick(3000);
    rig.router.dfb_set_closed("master");
    assert_eq!(rig.told(), Vec::new());
    rig.turn().await;
    assert_eq!(rig.told(), Vec::new());
}

#[tokio::test]
async fn a_modules_number_is_the_text_of_its_setting() {
    let mut rig = rig();
    rig.file("now.json", "looks", 0.0);
    rig.file("now-1.json", "waits", 0.0);
    rig.file("now-16.json", "off", 0.0);
    let hand = |does| vec![(HAND.to_string(), does)];
    for (at, number, does) in [
        (1000, 1, DfbDoes::Waits),
        (2000, 16, DfbDoes::Off),
        (3000, 0, DfbDoes::Looks),
    ] {
        rig.microphone(HAND, number);
        rig.read(at).await;
        assert_eq!(rig.told(), hand(does), "{number}");
    }
    // A text that is no number names no file: what it said stays.
    rig.microphone(HAND, 1);
    rig.microphone_says(HAND, 0.0625, "one");
    rig.read(4000).await;
    assert_eq!(rig.told(), hand(DfbDoes::Waits));
}

#[tokio::test]
async fn a_module_that_is_on_and_stays_off_in_its_file_is_bypassed() {
    let mut rig = rig();
    rig.microphone(HAND, 1);
    rig.file("now-1.json", "off", 0.0);
    let hand = |does| vec![(HAND.to_string(), does)];
    for n in 1..=4 {
        rig.read(n * 1000).await;
        assert_eq!(rig.told(), hand(DfbDoes::Off), "switched off, {n}");
    }
    rig.amount(HAND, 1.0);
    for n in 5..=7 {
        rig.read(n * 1000).await;
        assert_eq!(rig.told(), hand(DfbDoes::Off), "just switched on, {n}");
    }
    rig.read(8000).await;
    assert_eq!(rig.told(), hand(DfbDoes::Bypassed));
    rig.file("now-1.json", "waits", 0.0);
    rig.read(9000).await;
    assert_eq!(rig.told(), hand(DfbDoes::Waits));
    rig.file("now-1.json", "off", 0.0);
    rig.read(10_000).await;
    assert_eq!(rig.told(), hand(DfbDoes::Off), "counted anew");
}

#[tokio::test]
async fn the_pages_are_told_what_each_modules_own_file_says() {
    let mut rig = rig();
    let page = attach(&mut rig.router, 1);
    assert_eq!(page_told(&page), Vec::<Vec<DfbItem>>::new());
    rig.microphone(SINGER, 5);
    rig.microphone(HAND, 0);
    rig.file("now.json", "waits", 0.0);
    rig.file("now-5.json", "knows", 3.2);
    rig.read(1000).await;
    let first = vec![
        (HAND.to_string(), DfbDoes::Waits),
        (SINGER.to_string(), DfbDoes::Knows { tenths: 32 }),
    ];
    assert_eq!(rig.told(), first);
    assert_eq!(page_told(&page).len(), 1);
    // Not before a second is over, and nothing new is not told.
    rig.router.dfb_tick(1999);
    assert!(!rig.router.dfb.reading);
    rig.read(2000).await;
    assert_eq!(page_told(&page).len(), 0);
    // A page that comes later gets them at once.
    let later = attach(&mut rig.router, 2);
    assert_eq!(page_told(&later)[0].len(), 2);
    // More taken away is told, and is no record.
    rig.file("now-5.json", "knows", 4.0);
    rig.read(3000).await;
    assert_eq!(page_told(&page)[0][1].does, DfbDoes::Knows { tenths: 40 });
    rig.file("now-5.json", "looks", 0.0);
    std::fs::remove_file(rig.dir.path().join("now.json")).unwrap();
    rig.read(4000).await;
    let last = vec![
        (HAND.to_string(), DfbDoes::Fails),
        (SINGER.to_string(), DfbDoes::Looks),
    ];
    assert_eq!(rig.told(), last);
    let does: Vec<_> = records(&rig.records)
        .into_iter()
        .filter(|r| r["what"] == "does")
        .map(|r| (r["target"].clone(), r["state"].clone()))
        .collect();
    let said = |target: &str, state: &str| (json!(target), json!(state));
    assert_eq!(
        does,
        vec![
            said(HAND, "waits"),
            said(SINGER, "knows"),
            said(HAND, "fails"),
            said(SINGER, "looks")
        ]
    );
    // A layout without modules tells the pages that there is none left.
    rig.router.dfb_layout(Vec::new());
    assert_eq!(page_told(&page).pop(), Some(Vec::new()));
}

#[tokio::test]
async fn one_read_runs_at_a_time_and_none_without_a_module() {
    let mut rig = rig();
    rig.router.dfb_tick(0);
    assert!(rig.router.dfb.reading);
    rig.router.dfb_tick(5000);
    assert_eq!(rig.router.dfb.read_ms, Some(0));
    rig.turn().await;
    rig.router.dfb_tick(5000);
    assert_eq!(rig.router.dfb.read_ms, Some(5000));
    rig.turn().await;
    rig.router.dfb_layout(Vec::new());
    rig.router.dfb_tick(9000);
    assert!(!rig.router.dfb.reading);
}

/// What came of a page's `seq`-th write: why it was refused, or that Live was
/// asked.
async fn page_sets(
    rig: &mut Rig,
    page: &Outbox,
    seq: u64,
    wanted: (&str, f64),
) -> Result<(), String> {
    page_asks(rig, page, seq, wanted, ok(Value::Null)).await
}

/// The same, and what Live says to it.
async fn page_asks(
    rig: &mut Rig,
    page: &Outbox,
    seq: u64,
    (target, value): (&str, f64),
    says: Value,
) -> Result<(), String> {
    let mut msg = set_msg(1, "master", seq, value);
    if let RouterMsg::Set { target: t, .. } = &mut msg {
        *t = param(target, AMOUNT);
    }
    rig.router.handle(msg);
    let acks = page.take().unwrap_or_default().into_iter();
    let why = acks
        .filter_map(|msg| match msg {
            ServerMsg::Ack { items } => items.into_iter().find_map(|ack| ack.error),
            _ => None,
        })
        .next();
    if let Some(why) = why {
        assert!(rig.call().await.is_none(), "nothing reaches Live");
        return Err(why);
    }
    let asked = rig.asked().await;
    assert_eq!(writes(&asked), vec![(json!(param(target, AMOUNT)), value)]);
    asked.answer(vec![says]);
    loop {
        let next = tokio::time::timeout(Duration::from_secs(20), rig.own.recv());
        let msg = next.await.expect("an answer in time").expect("one");
        let applied = matches!(msg, RouterMsg::Applied { .. });
        rig.router.handle(msg);
        if applied {
            break;
        }
    }
    page.take();
    Ok(())
}

#[tokio::test]
async fn a_fourth_module_is_not_switched_on_in_one_live() {
    let mut rig = rig();
    let all: Vec<String> = (0..4).map(|n| format!("live_set tracks {n}")).collect();
    let mut tracks: Vec<DfbTrack> = all.iter().map(|target| track(target)).collect();
    tracks.push(DfbTrack {
        instance: "band".into(),
        ..track(HAND)
    });
    rig.router.dfb_layout(tracks);
    let page = attach(&mut rig.router, 1);
    for (n, target) in all.iter().enumerate() {
        rig.microphone(target, n as u8);
        rig.file(&file_name(n as u32), "waits", 0.0);
        rig.amount(target, f64::from(u8::from(n < 2)));
    }
    rig.read(1000).await;
    let full = |rig: &Rig| -> Vec<bool> { rig.router.dfb.told.iter().map(|i| i.full).collect() };
    assert_eq!(full(&rig), [false; 4], "two are on");
    page.take();
    assert_eq!(page_sets(&mut rig, &page, 1, (&all[2], 1.0)).await, Ok(()));
    // Three are on: the fourth's page is told at once, not at the next read.
    rig.amount(&all[2], 1.0);
    rig.gates_switched(&all[2]).await;
    assert_eq!(full(&rig), [false, false, false, true]);
    assert!(page_told(&page).pop().unwrap()[3].full);
    let why = page_sets(&mut rig, &page, 2, (&all[3], 1.0))
        .await
        .unwrap_err();
    assert_eq!(
        why,
        "3 modules are on already: switch another one off first"
    );
    // What is on is still moved, the fourth can be told off, and another
    // Live has its own three.
    assert_eq!(page_sets(&mut rig, &page, 3, (&all[2], 0.5)).await, Ok(()));
    assert_eq!(page_sets(&mut rig, &page, 4, (&all[3], 0.0)).await, Ok(()));
    let amount = param(HAND, AMOUNT);
    assert_eq!(rig.router.dfb_refuses("band", &amount, &json!(1.0)), None);
    // A fader of that track is no switch of its module.
    let fader = format!("{} mixer_device volume", all[3]);
    assert_eq!(rig.router.dfb_refuses("master", &fader, &json!(1.0)), None);
    // By another name of the same place too.
    let odd = format!("live_set  tracks 3 {}", param_path(AMOUNT));
    assert!(
        rig.router
            .dfb_refuses("master", &odd, &json!(1.0))
            .is_some()
    );
    // One goes off: the fourth may come.
    rig.amount(&all[0], 0.0);
    assert_eq!(full(&rig), [false; 4]);
    rig.gates_switched(&all[0]).await;
    assert_eq!(page_sets(&mut rig, &page, 5, (&all[3], 1.0)).await, Ok(()));
}

#[tokio::test]
async fn two_modules_at_once_do_not_make_four() {
    let mut rig = rig();
    let all: Vec<String> = (0..4).map(|n| format!("live_set tracks {n}")).collect();
    rig.router
        .dfb_layout(all.iter().map(|target| track(target)).collect());
    let page = attach(&mut rig.router, 1);
    for (n, target) in all.iter().enumerate() {
        rig.amount(target, f64::from(u8::from(n < 2)));
    }
    // Live took the third, and has not said so yet.
    assert_eq!(page_sets(&mut rig, &page, 1, (&all[2], 1.0)).await, Ok(()));
    assert!(page_sets(&mut rig, &page, 2, (&all[3], 1.0)).await.is_err());
    // Its own next write is no other module's.
    assert_eq!(page_sets(&mut rig, &page, 3, (&all[2], 1.0)).await, Ok(()));
    // Off again before Live said anything.
    assert_eq!(page_sets(&mut rig, &page, 4, (&all[2], 0.0)).await, Ok(()));
    assert_eq!(page_sets(&mut rig, &page, 5, (&all[3], 1.0)).await, Ok(()));
    // What Live says counts from then on.
    rig.amount(&all[3], 0.0);
    assert_eq!(page_sets(&mut rig, &page, 6, (&all[2], 1.0)).await, Ok(()));
    // One that Live refuses does not count.
    rig.amount(&all[2], 0.0);
    let no = refusal("no such device");
    let fourth = (all[3].as_str(), 1.0);
    assert_eq!(page_asks(&mut rig, &page, 7, fourth, no).await, Ok(()));
    assert_eq!(page_sets(&mut rig, &page, 8, (&all[2], 1.0)).await, Ok(()));
}

#[test]
fn a_write_that_live_never_shows_is_forgotten() {
    assert!(!is_coming(None, 0.0));
    assert!(is_coming(Some(500.0), 499.0 + COMES_MS));
    assert!(!is_coming(Some(500.0), 500.0 + COMES_MS));
}

#[tokio::test]
async fn a_module_with_another_number_in_its_tag_is_still_followed() {
    let mut rig = rig();
    rig.router.dfb_layout(vec![DfbTrack {
        number: Some(4),
        ..track(HAND)
    }]);
    rig.file("now-4.json", "knows", 3.2);
    rig.amount(HAND, 0.0);
    rig.read(1000).await;
    assert_eq!(rig.told(), [(HAND.to_string(), DfbDoes::Off)]);
}

#[tokio::test]
async fn at_a_mixer_the_number_is_the_tags_and_the_module_is_not_told_its_mute() {
    let mut rig = rig();
    let strip = at_mixer("strip:hand-4", Some(4));
    let other = at_mixer("strip:hand-3", None);
    rig.router.dfb_layout(vec![strip.clone(), other.clone()]);
    let keys: Vec<_> = rig.router.dfb.subs.keys().cloned().collect();
    let amount = |track: &DfbTrack| param(&track.target, AMOUNT);
    let does = |track: &DfbTrack| format!("{} devices[name=dfb]", track.target);
    let asks = [
        hub_key("master", &amount(&other), "value", false),
        hub_key("master", &param(&other.target, MICROPHONE), "value", true),
        hub_key("master", &does(&other), "does", false),
        hub_key("master", &amount(&strip), "value", false),
        hub_key("master", &does(&strip), "does", false),
    ];
    assert_eq!(keys, asks);
    rig.does(&strip, Value::Null);
    // Its file goes on saying what it would do while it is off.
    rig.file("now-4.json", "knows", 3.2);
    let said = |does| vec![(strip.target.clone(), does)];
    rig.read(1000).await;
    assert_eq!(rig.told(), said(DfbDoes::Knows { tenths: 32 }));
    rig.amount(&strip.target, 0.0);
    rig.read(2000).await;
    assert_eq!(rig.told(), said(DfbDoes::Off));
    // One that does not run says so, on or off.
    write(rig.dir.path(), "now-4.json", "knows", 3.2, 4000);
    rig.read(3000).await;
    assert_eq!(rig.told(), said(DfbDoes::Fails));
    // The number is the tag's in the next set-up too.
    rig.router.dfb_set_closed("master");
    rig.file("now-4.json", "looks", 0.0);
    rig.read(4000).await;
    assert_eq!(rig.told(), said(DfbDoes::Looks));
    // Another number in the tag is another file.
    rig.file("now-7.json", "waits", 0.0);
    let strip = at_mixer("strip:hand-4", Some(7));
    rig.router.dfb_layout(vec![strip.clone()]);
    rig.does(&strip, Value::Null);
    rig.read(5000).await;
    assert_eq!(rig.told(), said(DfbDoes::Waits));
}

#[tokio::test]
async fn at_a_mixer_all_gates_of_a_strip_are_switched_by_one_word() {
    let mut rig = rig();
    let strip = at_mixer("strip:hand-4", Some(4));
    rig.router.dfb_layout(vec![strip.clone()]);
    rig.amount(&strip.target, 0.0);
    rig.amount(&strip.target, 1.0);
    let asked = rig.asked().await;
    let gates = format!(
        "{} devices[name=Gate] parameters[name=Device On]",
        strip.target
    );
    assert_eq!(
        asked.commands,
        vec![
            json!({"target": strip.target, "name": "get_prop", "args": {"prop": "devices"}}),
            json!({"target": gates, "name": "set_prop", "args": {"prop": "value", "value": 0.0}}),
        ]
    );
    let devices = ["dfb", "Gate", "Gate", "EQ", "Compressor"].map(|name| json!({"name": name}));
    asked.answer(vec![ok(json!(devices)), ok(Value::Null)]);
    rig.turn().await;
    let record = records(&rig.records).pop().unwrap();
    let told = (&record["what"], &record["on"], &record["devices"]);
    assert_eq!(told, (&json!("gates"), &json!(false), &json!(2)));
    // One that the mixer refuses is told, and not tried again.
    rig.amount(&strip.target, 0.0);
    let why = "the card is gone";
    let asked = rig.asked().await;
    asked.answer(vec![ok(json!([{"name": "Gate"}])), refusal(why)]);
    rig.turn().await;
    assert_eq!(records(&rig.records).pop().unwrap()["error"], json!(why));
    assert!(rig.call().await.is_none());
}

#[tokio::test]
async fn at_a_mixer_any_number_of_modules_may_be_on() {
    let mut rig = rig();
    let strips: Vec<DfbTrack> = (1..=4)
        .map(|n| at_mixer(&format!("strip:hand-{n}"), Some(n)))
        .collect();
    rig.router.dfb_layout(strips.clone());
    for (n, strip) in strips.iter().enumerate() {
        rig.amount(&strip.target, f64::from(u8::from(n < 3)));
    }
    let last = param(&strips[3].target, AMOUNT);
    assert_eq!(rig.router.dfb_refuses("master", &last, &json!(1.0)), None);
}

fn in_mixer(does: &str, takes_db: f64) -> Value {
    json!({"does": does, "takes_db": takes_db, "passed_by": null})
}

#[tokio::test]
async fn a_module_that_is_a_part_of_its_mixer_does_what_the_mixer_says() {
    let mut rig = rig();
    let strip = at_mixer("strip:hand-4", Some(4));
    rig.router.dfb_layout(vec![strip.clone()]);
    // A file that a plug-in left there counts for nothing, and neither
    // before the mixer is heard.
    rig.file("now-4.json", "looks", 0.0);
    rig.read(1000).await;
    assert_eq!(rig.told(), []);
    let page = attach(&mut rig.router, 1);
    page.take();
    let said = |does| vec![(strip.target.clone(), does)];
    rig.does(&strip, in_mixer("waits", 0.0));
    assert_eq!(rig.told(), said(DfbDoes::Waits));
    assert_eq!(page_told(&page).len(), 1, "the pages hear it at once");
    rig.read(2000).await;
    assert_eq!(rig.told(), said(DfbDoes::Waits));
    rig.does(&strip, in_mixer("knows", 3.2));
    rig.does(&strip, in_mixer("knows", 4.1));
    assert_eq!(rig.told(), said(DfbDoes::Knows { tenths: 41 }));
    rig.does(&strip, in_mixer("off", 0.0));
    assert_eq!(rig.told(), said(DfbDoes::Off));
    // One that is on and says `off` is none that works or waits.
    rig.amount(&strip.target, 1.0);
    assert_eq!(rig.told(), []);
    rig.amount(&strip.target, 0.0);
    assert_eq!(rig.told(), said(DfbDoes::Off));
    // While it starts nothing is known of it.
    let starts = json!({"does": null, "takes_db": null, "passed_by": null});
    rig.does(&strip, starts);
    assert_eq!(rig.told(), []);
    let record = |r: Value| (r["what"] == json!("does")).then(|| r["state"].clone());
    let states: Vec<Value> = records(&rig.records)
        .into_iter()
        .filter_map(record)
        .collect();
    let words = ["waits", "knows", "off", "off"].map(|word| json!(word));
    assert_eq!(states, words);
}

#[tokio::test]
async fn a_file_that_was_read_meanwhile_does_not_take_the_mixers_word() {
    let mut rig = rig();
    let strip = at_mixer("strip:hand-4", Some(4));
    rig.router.dfb_layout(vec![strip.clone()]);
    rig.does(&strip, Value::Null);
    rig.router.dfb_tick(1000);
    rig.does(&strip, in_mixer("waits", 0.0));
    rig.turn().await;
    assert_eq!(rig.told(), [(strip.target.clone(), DfbDoes::Waits)]);
}

#[tokio::test]
async fn why_a_mixer_passes_a_module_by_is_in_the_record() {
    let mut rig = rig();
    let strip = at_mixer("strip:hand-4", None);
    rig.router.dfb_layout(vec![strip.clone()]);
    let passed = |why: &str| json!({"does": null, "takes_db": null, "passed_by": why});
    for why in ["it takes too long", "it takes too long", "it stopped"] {
        rig.does(&strip, passed(why));
        assert_eq!(rig.told(), [(strip.target.clone(), DfbDoes::Fails)]);
    }
    rig.does(&strip, in_mixer("waits", 0.0));
    let told = |r: &Value| (r["state"].clone(), r["why"].clone());
    let told: Vec<_> = records(&rig.records).iter().map(told).collect();
    let fails = |why: &str| (json!("fails"), json!(why));
    let asked = [
        fails("it takes too long"),
        fails("it stopped"),
        (json!("waits"), Value::Null),
    ];
    assert_eq!(told, asked);
}

#[tokio::test]
async fn an_updated_mixer_has_the_module_itself_and_the_one_before_a_plug_in() {
    let mut rig = rig();
    let strip = at_mixer("strip:hand-4", Some(4));
    rig.router.dfb_layout(vec![strip.clone()]);
    let said = |does| vec![(strip.target.clone(), does)];
    let again = |rig: &mut Rig| {
        for online in [false, true] {
            rig.router.states.get_mut("master").unwrap().online = online;
            if online {
                rig.router.dfb_connected("master");
            } else {
                rig.router.dfb_offline("master");
            }
        }
    };
    rig.file("now-4.json", "looks", 0.0);
    rig.does(&strip, Value::Null);
    rig.read(1000).await;
    assert_eq!(rig.told(), said(DfbDoes::Looks));
    again(&mut rig);
    rig.does(&strip, in_mixer("knows", 3.2));
    assert_eq!(rig.told(), said(DfbDoes::Knows { tenths: 32 }));
    // The mixer's word goes with the connection.
    again(&mut rig);
    assert_eq!(rig.told(), []);
    rig.read(2000).await;
    assert_eq!(rig.told(), []);
    rig.does(&strip, Value::Null);
    rig.file("now-4.json", "waits", 0.0);
    rig.read(3000).await;
    assert_eq!(rig.told(), said(DfbDoes::Waits));
    // Where no module is, as its tag says there is one, no file is either.
    rig.does(&strip, in_mixer("waits", 0.0));
    std::fs::remove_file(rig.dir.path().join("now-4.json")).unwrap();
    let target = format!("{} devices[name=dfb]", strip.target);
    rig.delivered(&target, "does", Err("the strip has no device \"dfb\""));
    rig.read(4000).await;
    assert_eq!(rig.told(), said(DfbDoes::Fails));
}
