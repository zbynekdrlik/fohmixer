//! The recording of the preacher's voice (#360), end to end: a page's tap,
//! the hub, the master Live with its two ways to the hall and the Listen
//! device on the microphone's helper track, and the file.
#![cfg(unix)]

use std::path::Path;
use std::time::Duration;

use crate::support::{Client, Host, Locks, TestHub, free_port, http, repo, runtime, serial};
use fohmixer_hub::config::{Config, HappeningCfg, HappeningStripCfg, SilenceCfg, VoiceCfg};
use fohmixer_proto::client::ServerMsg;
use fohmixer_proto::layout::Anchor;
use fohmixer_proto::lock::LOCK;
use fohmixer_proto::roles::Role;
use fohmixer_proto::voice::{VOICE, VoiceAnswer, VoicePhase, VoiceState, VoiceWhy};
use serde_json::{Value, json};

const SECS_10: Duration = Duration::from_secs(10);
/// The two ways to the hall: a return's own mute, and a device's switch.
const HALL: &str = "live_set return_tracks 1";
const CEILING: &str = "live_set tracks 1 devices 0 parameters 1";

async fn hub_over(dir: &Path, master: &mut Host, locks: &Locks, port: u16) -> TestHub {
    let mut config = Config::defaults(dir);
    config.instances = vec![master.cfg()];
    config.layout_poll_ms = 100;
    config.lufs.port = free_port();
    config.claps.port = 0;
    config.claps.device_port = 0;
    config.listen.port = port;
    config.listen.sweep = None;
    let mut lock = locks.cfg(true);
    lock.sets.retain(|set| set.instance == "master");
    config.happening = Some(HappeningCfg {
        speech: vec![HappeningStripCfg {
            instance: "master".into(),
            label: "HAND".into(),
        }],
        music: vec![HappeningStripCfg {
            instance: "master".into(),
            label: "BAND".into(),
        }],
        songs: "master".into(),
    });
    config.voice = Some(VoiceCfg {
        instance: "master".into(),
        track: "Voice In".into(),
        folder: dir.join("voice"),
        min_free_gb: 0,
        events: lock.url.replace("/api/locks", "/api/events"),
        silence: vec![
            SilenceCfg {
                anchor: Anchor::Return { name: "PA".into() },
                path: None,
            },
            SilenceCfg {
                anchor: Anchor::Track {
                    name: "Ceiling".into(),
                },
                path: Some("devices[name=Utility] parameters[name=Mute]".into()),
            },
        ],
    });
    config.lock = Some(lock);
    let hub = TestHub::start_config(config).await;
    assert!(master.listendev("listenload") >= 0);
    hub.status_until(SECS_10, |s| s.instances.iter().all(|i| i.online))
        .await;
    hub
}

async fn told(page: &mut Client, is: impl Fn(&VoiceState) -> bool) -> VoiceState {
    page.wait(SECS_10, |msg| match msg {
        ServerMsg::Voice(state) if is(state) => Some(state.clone()),
        _ => None,
    })
    .await
}

async fn tap(hub: &TestHub, press: Value) -> VoiceAnswer {
    let (code, answer) = http(hub.addr, "PUT", VOICE, Some(&hub.login), Some(&press)).await;
    assert_eq!(code, 200, "{answer}");
    serde_json::from_value(answer).unwrap()
}

async fn mutes(page: &mut Client) -> (Value, Value) {
    (
        page.get("master", HALL, "mute").await,
        page.get("master", CEILING, "value").await,
    )
}

/// The first channel's level at `hz` against the one at `other`.
fn power(samples: &[f64], rate: f64, hz: f64) -> f64 {
    let turn = std::f64::consts::TAU * hz / rate;
    let (mut re, mut im) = (0.0, 0.0);
    for (at, sample) in samples.iter().enumerate() {
        let angle = turn * at as f64;
        re += sample * angle.cos();
        im += sample * angle.sin();
    }
    (re * re + im * im).sqrt() / samples.len() as f64
}

#[test]
fn a_tap_records_the_microphone_in_a_silent_hall() {
    let _serial = serial();
    runtime().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let locks = Locks::start();
        let port = free_port();
        let site = repo().join("sim").join("fixtures").join("voice-site.json");
        let mut master = Host::start_listen("master", &site, port);
        assert_eq!(master.listendev("listendev track 0 add rack off"), 1);
        assert_eq!(master.listendev("tone track 0 1000"), 1000);
        let hub = hub_over(dir.path(), &mut master, &locks, port).await;
        let mut page = hub.client().await;
        assert_eq!(told(&mut page, |_| true).await, VoiceState::default());
        let before = mutes(&mut page).await;
        assert_eq!(before, (json!(false), json!(0.0)));

        let answer = tap(&hub, json!({"start": {"sure": true}})).await;
        assert_eq!(answer.refused, None);
        assert_eq!(answer.state.phase, VoicePhase::Recording);
        told(&mut page, |s| s.phase == VoicePhase::Starting).await;
        told(&mut page, |s| s.phase == VoicePhase::Recording).await;
        assert_eq!(mutes(&mut page).await, (json!(true), json!(1.0)));
        let status = hub.status().await.voice.unwrap();
        assert_eq!(status.phase, VoicePhase::Recording);
        tokio::time::sleep(Duration::from_millis(700)).await;
        let answer = tap(&hub, json!("stop")).await;
        assert_eq!(answer.state.phase, VoicePhase::Ending);
        let over = told(&mut page, |s| s.phase == VoicePhase::Off).await;
        assert_eq!(over.why, None);
        assert_eq!(mutes(&mut page).await, before);

        // The file is the microphone's tone, at the device's rate.
        let files: Vec<_> = std::fs::read_dir(dir.path().join("voice"))
            .unwrap()
            .map(|file| file.unwrap().path())
            .collect();
        assert_eq!(files.len(), 1, "{files:?}");
        assert_eq!(files[0].extension().unwrap(), "wav");
        let file = std::fs::read(&files[0]).unwrap();
        let rate = u32::from_le_bytes(file[24..28].try_into().unwrap());
        assert_eq!(rate, 48_000);
        let samples: Vec<f64> = file[44..]
            .as_chunks::<3>()
            .0
            .iter()
            .map(|b| f64::from(i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) / 8_388_607.0)
            .collect();
        assert!(samples.len() > 24_000, "{}", samples.len());
        let rate = f64::from(rate);
        assert!(power(&samples, rate, 1000.0) > 100.0 * power(&samples, rate, 3000.0));

        // The engineer works in the set: the tap must come twice.
        let take = json!("take");
        let (code, _) = http(hub.addr, "PUT", LOCK, Some(&hub.login), Some(&take)).await;
        assert_eq!(code, 200);
        let answer = tap(&hub, json!({"start": {"sure": false}})).await;
        assert_eq!(answer.refused, Some(VoiceWhy::Sure));
        assert_eq!(answer.state, VoiceState::default());
        assert_eq!(mutes(&mut page).await, before);

        // A hub that stops in the middle of it gives the hall back.
        let answer = tap(&hub, json!({"start": {"sure": true}})).await;
        assert_eq!(answer.state.phase, VoicePhase::Recording);
        assert_eq!(mutes(&mut page).await, (json!(true), json!(1.0)));
        drop(page);
        hub.stop().await;
        let hub = hub_over(dir.path(), &mut master, &locks, port).await;
        let mut page = hub.client().await;
        assert_eq!(told(&mut page, |_| true).await, VoiceState::default());
        assert_eq!(mutes(&mut page).await, before);
        assert!(!dir.path().join("voice.json").exists());
        drop(page);
        hub.stop().await;
        master.stop();
    });
}

#[test]
fn only_the_engineers_login_records_and_only_where_it_is_set_up() {
    runtime().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config::defaults(dir.path());
        config.lufs.port = 0;
        config.listen.port = 0;
        let hub = TestHub::start_config(config).await;
        let press = json!("stop");
        let (code, _) = http(hub.addr, "PUT", VOICE, None, Some(&press)).await;
        assert_eq!(code, 401);
        let mbc = hub.login_as(Role::Mbc).await;
        let (code, _) = http(hub.addr, "PUT", VOICE, Some(&mbc), Some(&press)).await;
        assert_eq!(code, 403);
        let (code, answer) = http(hub.addr, "PUT", VOICE, Some(&hub.login), Some(&press)).await;
        assert_eq!((code, &answer["code"]), (503, &json!("NO_VOICE")));
        hub.stop().await;
    });
}
