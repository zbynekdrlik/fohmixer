//! A mixer that is no Live beside the Lives (#379), whole: the shared crate
//! serves one, the hub follows it as the instance `mbc`, and a page has its
//! strips, moves them, hears their loudness, and has them back after the
//! mixer was away.
#![cfg(unix)]

use std::cell::RefCell;
use std::net::SocketAddr;
use std::path::Path;
use std::time::Duration;

use fohmixer_desk::{Mixer, carries, output, strip, with_own_dfb};
use fohmixer_hub::automation::{AutomationToken, mixer_key, store};
use fohmixer_hub::config::InstanceCfg;
use fohmixer_proto::client::{LufsItem, ServerMsg};
use fohmixer_proto::dfb::{DfbDoes, DfbItem};
use fohmixer_proto::volume::{value2db, volume_at};
use serde_json::{Value, json};
use wstack_mixer::{DeviceState, Level, Value as Known};

use crate::scenes::{scene, with_token};
use crate::support::{Client, TestHub, runtime, serial};

const LIMIT: Duration = Duration::from_secs(10);
const KEY: &str = "the-key-of-the-mixer-of-this-test";
const VOX: &str = "live_set strips[name=strip:vox]";
const DRUMS: &str = "live_set strips[name=strip:drums]";

/// The mixer with two strips, or the same two the other way round, and the
/// sound as sent.
fn a_mixer(at: &str, swapped: bool) -> Mixer {
    let mut strips = vec![strip("strip:vox", "Vox"), strip("strip:drums", "Drums")];
    if swapped {
        strips.reverse();
    }
    strips.push(output("stream", "Stream"));
    let levels = [("strip:vox", -10.0), ("strip:drums", -20.0)];
    Mixer::start(at, KEY, strips, &levels)
}

fn fader(mixer: &Mixer, id: &str) -> Level {
    let state = mixer.desk.state();
    *state.at[id].fader.as_ref().unwrap().get().unwrap()
}

/// A page, and the loudness of the mixer's stream in the column.
fn frame() -> Value {
    json!({
        "schema": 2,
        "default_page": "p",
        "global": [{"kind": "lufs_readout", "label": "STREAM LUFS", "target": -14,
            "binding": {"instance": "mbc", "anchor": {"kind": "ctrl", "id": "stream"}}}],
        "pages": [{"id": "p", "title": "P", "rows": [{"sections": [
            {"kind": "group", "id": "mbc", "title": "MBC", "tags": "MBC"}
        ]}]}]
    })
}

fn files(dir: &Path, key: Option<&str>) {
    let json = serde_json::to_vec(&frame()).unwrap();
    std::fs::write(dir.join("layout.json"), json).unwrap();
    let book = json!({"mbc": {"strip:vox": "+G:MBC:1 +LUFS",
        "strip:drums": "+G:MBC:2",
        "stream": "+CTRL:stream"}});
    std::fs::write(dir.join("mixer-strips.json"), book.to_string()).unwrap();
    if let Some(key) = key {
        let key = AutomationToken::of(key).unwrap();
        store(&mixer_key("mbc"), dir, &key).unwrap();
    }
}

async fn hub(dir: &Path, address: SocketAddr) -> TestHub {
    let mixer = InstanceCfg {
        name: "mbc".into(),
        port: 0,
        mixer: Some(format!("http://{address}")),
    };
    TestHub::start(vec![mixer], dir).await
}

/// What a page that subscribes `target` now is told first.
async fn shown(page: &mut Client, target: &str, prop: &str) -> Value {
    match page.sub("mbc", target, prop, false).await {
        ServerMsg::Subbed {
            value: Some(value), ..
        } => value,
        ServerMsg::Subbed { sub, .. } => {
            let item = page.value_of(&sub, LIMIT).await;
            item.value.expect("a value")
        }
        other => panic!("not subbed: {other:?}"),
    }
}

/// The level of a fader as a page shows it, in whole tenths of a dB.
async fn level(page: &mut Client, strip: &str) -> i64 {
    let fader = format!("{strip} mixer_device volume");
    let value = shown(page, &fader, "value").await.as_f64().unwrap();
    (value2db(value) * 10.0).round() as i64
}

/// Waits until the page was told each of these loudnesses, together or one
/// after the other.
async fn loudness(page: &mut Client, wanted: &[(&str, Option<i16>)]) {
    let left = RefCell::new(wanted.to_vec());
    page.wait(LIMIT, |m| {
        if let ServerMsg::Lufs { items } = m {
            left.borrow_mut().retain(|(target, tenths)| {
                let told = |i: &LufsItem| i.target == *target && i.tenths == *tenths;
                !items.iter().any(|i| told(i) && i.problem.is_none())
            });
        }
        left.borrow().is_empty().then_some(())
    })
    .await;
}

/// Waits until the mixer's own view has the two strips, in the order of
/// their places (a change of the markers is served after a quiet time).
async fn on_the_surface(hub: &TestHub) {
    let end = tokio::time::Instant::now() + LIMIT;
    loop {
        let layout = hub.get("/api/layout").await.1;
        let pages = layout["layout"]["pages"].as_array().unwrap();
        let view = pages.iter().find(|page| page["id"] == "view-MBC");
        let controls = view.map(|view| &view["rows"][0]["sections"][0]["controls"]);
        let of = |c: &Value| c["binding"]["anchor"]["id"].as_str().map(str::to_string);
        let strips: Vec<String> = match controls.and_then(Value::as_array) {
            Some(controls) => controls.iter().filter_map(of).collect(),
            None => Vec::new(),
        };
        if strips == ["strip:vox", "strip:drums"] {
            return;
        }
        assert!(tokio::time::Instant::now() < end, "{layout}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[test]
fn a_page_has_a_mixers_strips_moves_them_and_hears_them() {
    let _serial = serial();
    runtime().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        files(dir.path(), Some(KEY));
        let mixer = a_mixer("127.0.0.1:0", false);
        let hub = hub(dir.path(), mixer.address).await;
        let mut page = hub.client().await;
        page.instance_state("mbc", true, None, LIMIT).await;
        on_the_surface(&hub).await;
        assert_eq!(level(&mut page, VOX).await, -100);
        assert_eq!(level(&mut page, DRUMS).await, -200);

        let volume = format!("{VOX} mixer_device volume");
        let key = format!("mbc|{volume}|value");
        let to = json!(volume_at(-3.0));
        page.write("mbc", &volume, "value", to, 1, true).await;
        let ack = page.ack_of(&key, 1, LIMIT).await;
        assert_eq!(ack.error, None);
        assert_eq!(fader(&mixer, "strip:vox"), Level::Db(-3.0));
        assert_eq!(fader(&mixer, "strip:drums"), Level::Db(-20.0));
        page.set("mbc", DRUMS, "mute", json!(true)).await;
        let mute = mixer.desk.state().at["strip:drums"].mute.clone();
        assert_eq!(mute.unwrap().get(), Some(&true));

        // Behind the fader for the strip, as it is for the sound as sent.
        let stream = "live_set strips[name=stream]";
        page.clear();
        let told = [(VOX, Some(-230)), (stream, Some(-140))];
        let each = [-20.0, -30.0, -14.0];
        mixer.loud_until(&each, loudness(&mut page, &told)).await;
        // And nothing once the mixer measures no more.
        loudness(&mut page, &[(VOX, None), (stream, None)]).await;
        hub.stop().await;
        mixer.stop();
    });
}

#[test]
fn a_scene_moves_a_mixers_strip_by_its_label() {
    let _serial = serial();
    runtime().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        files(dir.path(), Some(KEY));
        let strips = dir.path().join("mixer-strips.json");
        let book = json!({"mbc": {"strip:vox": "\"Hand1\" +G:MBC:1", "strip:drums": "+G:MBC:2"}});
        std::fs::write(strips, book.to_string()).unwrap();
        with_token(dir.path());
        let rules = json!({"known": ["talk"], "rules": {"mbc": {
            "Hand1": {"talk": {"db": -20.0, "mute": "unmute", "time_ms": 300}},
            "Drums": {"talk": {"mute": "mute", "time_ms": 0}}}}});
        std::fs::write(dir.path().join("scenes.json"), rules.to_string()).unwrap();
        let mixer = a_mixer("127.0.0.1:0", false);
        mixer
            .desk
            .now("strip:vox", |now| now.mute = Some(Known::is(true)));
        let hub = hub(dir.path(), mixer.address).await;
        hub.status_until(LIMIT, |s| s.instances[0].online && s.scenes.on)
            .await;
        on_the_surface(&hub).await;
        let end = tokio::time::Instant::now() + LIMIT;
        // Until the rule has heard both strips' values.
        while scene(hub.addr, "talk").await.1["moved"] != 2 {
            assert!(
                tokio::time::Instant::now() < end,
                "the scene moves no strip"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let there = || {
            let state = mixer.desk.state();
            let muted = |id: &str| *state.at[id].mute.as_ref().unwrap().get().unwrap();
            let Level::Db(db) = fader(&mixer, "strip:vox") else {
                return false;
            };
            (db + 20.0).abs() < 0.05 && !muted("strip:vox") && muted("strip:drums")
        };
        while !there() {
            assert!(tokio::time::Instant::now() < end, "the scene is not done");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        hub.stop().await;
        mixer.stop();
    });
}

/// Waits until the four devices of the strip are on or off as `wanted`.
async fn until(mixer: &Mixer, wanted: [bool; 4]) {
    let on = || {
        let state = mixer.desk.state();
        let now = &state.at["strip:vox"].devices;
        ["d1", "d2", "d3", "d4"].map(|id| *now[id].on.get().unwrap())
    };
    let end = tokio::time::Instant::now() + LIMIT;
    while on() != wanted {
        assert!(tokio::time::Instant::now() < end, "{:?}", on());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[test]
fn dfbs_module_is_switched_at_a_mixer_and_the_gates_the_other_way() {
    let _serial = serial();
    runtime().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        files(dir.path(), Some(KEY));
        let strips = dir.path().join("mixer-strips.json");
        let book = json!({"mbc": {"strip:vox": "\"Hand1\" +G:MBC:1 +DFB:4"}});
        std::fs::write(strips, book.to_string()).unwrap();
        let devices = ["Gate", "dfb", "Compressor", "Gate"];
        let vox = carries(strip("strip:vox", "Vox"), &devices);
        // A port the OS gives to nobody else while this mixer is away.
        let at = format!("127.0.0.1:{}", crate::support::free_port());
        let start = || Mixer::start(&at, KEY, vec![vox.clone()], &[("strip:vox", 0.0)]);
        let mixer = start();
        let first = hub(dir.path(), mixer.address).await;
        let mut page = first.client().await;
        page.instance_state("mbc", true, None, LIMIT).await;
        let amount = format!("{VOX} devices[name=dfb] parameters[name=Amount]");
        assert_eq!(shown(&mut page, &amount, "value").await, json!(1.0));
        let gate = format!("{VOX} devices[name=Gate] parameters[name=Device On]");
        assert_eq!(shown(&mut page, &gate, "value").await, json!(1.0));
        // The Gates follow the module, and nothing else on the strip does.
        const OFF: [bool; 4] = [true, false, true, true];
        const ON: [bool; 4] = [false, true, true, false];
        for (to, wanted) in [(0.0, OFF), (1.0, ON), (0.0, OFF)] {
            page.set("mbc", &amount, "value", json!(to)).await;
            until(&mixer, wanted).await;
        }

        // A mixer that was away: what was switched there meanwhile too.
        mixer.stop();
        page.instance_state("mbc", false, None, LIMIT).await;
        let mixer = start();
        page.clear();
        page.instance_state("mbc", true, None, LIMIT).await;
        until(&mixer, ON).await;
        page.set("mbc", &amount, "value", json!(0.0)).await;
        until(&mixer, OFF).await;

        // The next hub knows the strips from the one before.
        first.stop().await;
        let second = hub(dir.path(), mixer.address).await;
        let mut page = second.client().await;
        page.instance_state("mbc", true, None, LIMIT).await;
        assert_eq!(shown(&mut page, &amount, "value").await, json!(0.0));
        page.set("mbc", &amount, "value", json!(1.0)).await;
        until(&mixer, ON).await;
        second.stop().await;
        mixer.stop();
    });
}

/// Waits until the page is told anew that the strip's module does this.
async fn told(page: &mut Client, wanted: DfbDoes) {
    page.wait(LIMIT, |msg| match msg {
        ServerMsg::Dfb { items } => {
            let is = |item: &DfbItem| item.target == VOX && item.does == wanted;
            items.iter().any(is).then_some(())
        }
        _ => None,
    })
    .await;
    page.clear();
}

/// #393: a mixer that is updated has dfb itself, where a plug-in was before.
#[test]
fn what_dfb_does_is_told_by_its_file_or_by_the_mixer_that_has_it_itself() {
    let _serial = serial();
    runtime().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        files(dir.path(), Some(KEY));
        let strips = dir.path().join("mixer-strips.json");
        let book = json!({"mbc": {"strip:vox": "\"Hand1\" +G:MBC:1 +DFB:4"}});
        std::fs::write(strips, book.to_string()).unwrap();
        let at = format!("127.0.0.1:{}", crate::support::free_port());
        let start = |vox| Mixer::start(&at, KEY, vec![vox], &[("strip:vox", 0.0)]);
        let plug_in = carries(strip("strip:vox", "Vox"), &["dfb", "Gate"]);
        let mixer = start(plug_in.clone());
        let hub = hub(dir.path(), mixer.address).await;
        let mut page = hub.client().await;
        // No plug-in has written its file here.
        told(&mut page, DfbDoes::Fails).await;
        mixer.stop();

        let mixer = start(with_own_dfb(plug_in));
        let does = |state: DeviceState, does: Option<&str>, takes: f64| {
            mixer.desk.now("strip:vox", |now| {
                let dfb = now.devices.get_mut("d1").unwrap();
                dfb.state = state.clone();
                dfb.does = does.map(str::to_string);
                dfb.values.insert("takes_db".into(), Known::is(takes));
            })
        };
        assert!(does(DeviceState::Runs, Some("waits"), 0.0));
        told(&mut page, DfbDoes::Waits).await;
        assert!(does(DeviceState::Runs, Some("knows"), 3.2));
        told(&mut page, DfbDoes::Knows { tenths: 32 }).await;
        let why = DeviceState::PassedBy("it takes too long".into());
        assert!(does(why, None, 0.0));
        told(&mut page, DfbDoes::Fails).await;
        hub.stop().await;
        mixer.stop();
    });
}

#[test]
fn a_mixer_that_was_away_comes_back_by_itself_and_its_strips_keep_their_own() {
    let _serial = serial();
    runtime().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        files(dir.path(), Some(KEY));
        // A port the OS gives to nobody else while this mixer is away.
        let at = format!("127.0.0.1:{}", crate::support::free_port());
        let mixer = a_mixer(&at, false);
        let hub = hub(dir.path(), mixer.address).await;
        let mut page = hub.client().await;
        page.instance_state("mbc", true, None, LIMIT).await;
        for strip in [VOX, DRUMS] {
            level(&mut page, strip).await;
        }
        page.clear();
        mixer.stop();
        page.instance_state("mbc", false, None, LIMIT).await;
        let status = hub.status().await;
        let mbc = &status.instances[0];
        assert!(!mbc.online && mbc.smixer, "{status:?}");

        // Its strips stand the other way round now; each keeps its level.
        let mixer = a_mixer(&at, true);
        page.clear();
        page.instance_state("mbc", true, None, LIMIT).await;
        assert_eq!(level(&mut page, VOX).await, -100);
        assert_eq!(level(&mut page, DRUMS).await, -200);
        on_the_surface(&hub).await;
        hub.stop().await;
        mixer.stop();
    });
}

#[test]
fn without_its_key_it_stays_offline_and_says_why() {
    let _serial = serial();
    runtime().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        files(dir.path(), None);
        let mixer = a_mixer("127.0.0.1:0", false);
        let hub = hub(dir.path(), mixer.address).await;
        let status = hub
            .status_until(LIMIT, |s| s.instances[0].last_error.is_some())
            .await;
        let why = status.instances[0].last_error.clone().unwrap();
        assert!(!status.instances[0].online && why.contains("key"), "{why}");
        hub.stop().await;
        mixer.stop();
    });
}
