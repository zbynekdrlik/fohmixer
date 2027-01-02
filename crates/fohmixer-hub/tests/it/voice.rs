//! The recording of the voices (#360), end to end: a page's tap, the hub, the
//! master Live with its two ways to the hall, a Listen device on the
//! preacher's helper track there and one on a singer's in the band Live, and
//! their files; and the same with a mixer in the master's place (#385).
#![cfg(unix)]

use std::path::Path;
use std::time::Duration;

use crate::support::{Client, Host, Locks, TestHub, free_port, http, repo, runtime, serial};
use fohmixer_desk::{Mixer, sings, strip};
use fohmixer_hub::automation::{AutomationToken, mixer_key, store};
use fohmixer_hub::config::{
    Config, HappeningCfg, HappeningStripCfg, InstanceCfg, MicCfg, SilenceCfg, VoiceCfg,
};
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
/// The microphones: their Lives and helper tracks.
const MICS: [(&str, &str); 2] = [("master", "Voice In"), ("band", "Vox 1 REC take")];

/// A hub over these, with its voices' microphones and the hall's mutes.
fn config(
    dir: &Path,
    instances: Vec<InstanceCfg>,
    locks: &Locks,
    (mics, silence): (Vec<MicCfg>, Vec<SilenceCfg>),
) -> Config {
    let mut config = Config::defaults(dir);
    config.instances = instances;
    config.layout_poll_ms = 100;
    config.lufs.port = free_port();
    config.claps.port = 0;
    config.claps.device_port = 0;
    config.listen.port = free_port();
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
        mics,
        folder: dir.join("voice"),
        min_free_gb: 0,
        events: lock.url.replace("/api/locks", "/api/events"),
        silence,
    });
    config.lock = Some(lock);
    config
}

async fn hub_over(dir: &Path, lives: [&mut Host; 2], locks: &Locks, port: u16) -> TestHub {
    let mics = MICS.map(|(instance, track)| MicCfg {
        instance: instance.into(),
        track: track.into(),
        strip: None,
    });
    let silence = vec![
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
    ];
    let instances = lives.iter().map(|live| live.cfg()).collect();
    let mut config = config(dir, instances, locks, (mics.into(), silence));
    config.listen.port = port;
    let hub = TestHub::start_config(config).await;
    for live in lives {
        assert!(live.listendev("listenload") >= 0);
    }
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

/// A file's rate, and its samples (1: full scale).
fn samples_of(file: &Path) -> (f64, Vec<f64>) {
    let file = std::fs::read(file).unwrap();
    let rate = u32::from_le_bytes(file[24..28].try_into().unwrap());
    let sample = |b: &[u8; 3]| f64::from(i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8);
    let samples = file[44..].as_chunks::<3>().0.iter().map(sample);
    let samples = samples.map(|sample| sample / 8_388_607.0).collect();
    (f64::from(rate), samples)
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
fn a_tap_records_the_microphones_of_both_lives_in_a_silent_hall() {
    let _serial = serial();
    runtime().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let locks = Locks::start();
        let port = free_port();
        let site = |name| repo().join("sim").join("fixtures").join(name);
        let mut master = Host::start_listen("master", &site("voice-site.json"), port);
        assert_eq!(master.listendev("listendev track 0 add rack off"), 1);
        assert_eq!(master.listendev("tone track 0 1000"), 1000);
        let mut band = Host::start_listen("band", &site("takes-site.json"), port);
        // Each test Live counts its devices from 1: the first one goes, so
        // that no two have the same number.
        assert_eq!(band.listendev("listendev track 0 add"), 1);
        assert_eq!(band.listendev("listendev track 0 remove"), 0);
        assert_eq!(band.listendev("listendev track 3 add rack off"), 1);
        assert_eq!(band.listendev("tone track 3 2000"), 2000);
        let hub = hub_over(dir.path(), [&mut master, &mut band], &locks, port).await;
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
        assert_eq!((status.mics, status.of), (2, 2));
        // A song starts in the band's Live: its main thread stands, and the
        // sound of that time comes afterwards.
        assert_eq!(band.listendev("listenstall track 3 500"), 500);
        tokio::time::sleep(Duration::from_millis(1_200)).await;
        let answer = tap(&hub, json!("stop")).await;
        assert_eq!(answer.state.phase, VoicePhase::Ending);
        let over = told(&mut page, |s| s.phase == VoicePhase::Off).await;
        assert_eq!(over.why, None);
        assert_eq!(mutes(&mut page).await, before);

        // Each file is its microphone's tone, at the device's rate, and of
        // the same length.
        let files = std::fs::read_dir(dir.path().join("voice")).unwrap();
        let mut files: Vec<_> = files.map(|file| file.unwrap().path()).collect();
        files.sort();
        assert_eq!(files.len(), 2, "{files:?}");
        let mut lengths = Vec::new();
        for (file, (end, hz, other)) in files
            .iter()
            .zip([("-1.wav", 1000.0, 2000.0), ("-2.wav", 2000.0, 1000.0)])
        {
            assert!(file.to_str().unwrap().ends_with(end), "{files:?}");
            let (rate, samples) = samples_of(file);
            assert_eq!(rate, 48_000.0);
            assert!(samples.len() > 48_000, "{}", samples.len());
            assert!(power(&samples, rate, hz) > 100.0 * power(&samples, rate, other));
            lengths.push(samples.len());
        }
        assert!(lengths[0].abs_diff(lengths[1]) < 4_800, "{lengths:?}");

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
        let hub = hub_over(dir.path(), [&mut master, &mut band], &locks, port).await;
        let mut page = hub.client().await;
        assert_eq!(told(&mut page, |_| true).await, VoiceState::default());
        assert_eq!(mutes(&mut page).await, before);
        assert!(!dir.path().join("voice.json").exists());
        drop(page);
        hub.stop().await;
        master.stop();
        band.stop();
    });
}

#[test]
fn a_tap_at_a_mixer_shuts_its_strips_and_gives_them_back() {
    let _serial = serial();
    runtime().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let locks = Locks::start();
        let key = "the-key-of-the-mixer-of-this-test";
        let hall = ["strip:pa", "strip:ceiling"];
        let strips = vec![
            sings(strip("strip:hand", "Hand")),
            strip(hall[0], "PA"),
            strip(hall[1], "Ceiling"),
        ];
        let levels = [("strip:hand", 0.0), (hall[0], 0.0), (hall[1], 0.0)];
        let mixer = Mixer::start("127.0.0.1:0", key, strips, &levels);
        mixer.sing();
        let is_muted = || {
            let state = mixer.desk.state();
            hall.map(|id| *state.at[id].mute.as_ref().unwrap().get().unwrap())
        };
        store(
            &mixer_key("master"),
            dir.path(),
            &AutomationToken::of(key).unwrap(),
        )
        .unwrap();
        let master = InstanceCfg {
            name: "master".into(),
            port: 0,
            link: None,
            mixer: Some(format!("http://{}", mixer.address)),
        };
        let mic = MicCfg {
            instance: "master".into(),
            track: "Voice In".into(),
            strip: Some("strip:hand".into()),
        };
        let silence = hall.map(|id| SilenceCfg {
            anchor: Anchor::Strip { id: id.into() },
            path: None,
        });
        let config = config(
            dir.path(),
            vec![master],
            &locks,
            (vec![mic], silence.into()),
        );
        let hub = TestHub::start_config(config).await;
        hub.status_until(SECS_10, |s| s.instances.iter().all(|i| i.online))
            .await;
        let mut page = hub.client().await;
        assert_eq!(told(&mut page, |_| true).await, VoiceState::default());

        // It gives no peaks: nobody knows that the hall is silent.
        let answer = tap(&hub, json!({"start": {"sure": false}})).await;
        assert_eq!(answer.refused, Some(VoiceWhy::Sure));
        assert_eq!(is_muted(), [false, false]);
        let answer = tap(&hub, json!({"start": {"sure": true}})).await;
        assert_eq!(answer.refused, None);
        assert_eq!(answer.state.phase, VoicePhase::Recording);
        assert_eq!(is_muted(), [true, true]);
        tokio::time::sleep(Duration::from_millis(1_200)).await;
        tap(&hub, json!("stop")).await;
        let over = told(&mut page, |s| s.phase == VoicePhase::Off).await;
        assert_eq!(over.why, None);
        assert_eq!(is_muted(), [false, false]);
        assert!(!dir.path().join("voice.json").exists());

        let mut files = std::fs::read_dir(dir.path().join("voice")).unwrap();
        let (rate, samples) = samples_of(&files.next().unwrap().unwrap().path());
        assert_eq!(rate, 48_000.0);
        assert!(samples.len() > 48_000, "{}", samples.len());
        assert!(power(&samples, rate, 1000.0) > 100.0 * power(&samples, rate, 2000.0));
        assert!(files.next().is_none());
        drop(page);
        hub.stop().await;
        mixer.stop();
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
