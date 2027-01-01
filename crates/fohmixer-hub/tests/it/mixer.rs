//! A mixer that is no Live beside the Lives (#379), whole: the shared crate
//! serves one, the hub follows it as the instance `mbc`, and a page has its
//! strips, moves them, hears their loudness, and has them back after the
//! mixer was away.
#![cfg(unix)]

use std::cell::RefCell;
use std::net::SocketAddr;
use std::path::Path;
use std::time::Duration;

use axum::serve::ListenerExt;
use fohmixer_hub::automation::{AutomationToken, MIXER, store};
use fohmixer_hub::config::InstanceCfg;
use fohmixer_proto::client::{LufsItem, ServerMsg};
use fohmixer_proto::volume::{value2db, volume_at};
use serde_json::{Value, json};
use tokio::runtime::Runtime;
use wstack_mixer::serve::{Desk, Job, Keys};
use wstack_mixer::{Can, Kind, Level, Loudness, Muting, Range, Strip, Value as Known};

use crate::support::{Client, TestHub, runtime, serial};

const LIMIT: Duration = Duration::from_secs(10);
const KEY: &str = "the-key-of-the-mixer-of-this-test";
const VOX: &str = "live_set strips[name=strip:vox]";
const DRUMS: &str = "live_set strips[name=strip:drums]";

fn strip(id: &str, name: &str) -> Strip {
    Strip {
        id: id.into(),
        name: name.into(),
        channels: 2,
        can: Can {
            fader: Some(Range::new(-60.0, 6.0)),
            mute: Some(Muting {}),
            trim: None,
            pan: None,
        },
        loudness: vec!["before".into()],
        ..Strip::default()
    }
}

/// Two strips, or the same two the other way round, and the sound as sent.
fn strips(swapped: bool) -> Vec<Strip> {
    let mut two = vec![strip("strip:vox", "Vox"), strip("strip:drums", "Drums")];
    if swapped {
        two.reverse();
    }
    two.push(Strip {
        kind: Kind::Output,
        can: Can::default(),
        ..strip("stream", "Stream")
    });
    two
}

/// A mixer that does what it is asked for, in a runtime of its own: with it
/// its connections end too, as with a program that ends.
struct Mixer {
    desk: Desk,
    address: SocketAddr,
    runs: Runtime,
}

impl Mixer {
    fn start(at: &str, swapped: bool) -> Self {
        let (desk, mut jobs) = Desk::new("Test mixer", "1.2.3");
        desk.list("evening", strips(swapped)).unwrap();
        for (id, db) in [("strip:vox", -10.0), ("strip:drums", -20.0)] {
            desk.now(id, |now| {
                now.fader = Some(Known::is(Level::Db(db)));
                now.mute = Some(Known::is(false));
            });
        }
        desk.ready(Ok(()));
        let runs = Runtime::new().unwrap();
        runs.spawn(async move {
            while let Some(job) = jobs.recv().await {
                if let Job::Step(step) = job {
                    step.done();
                }
            }
        });
        let keys = Keys::new(KEY.into(), None).unwrap();
        let router = desk.router(keys, &["example.org"], axum::Router::new());
        let listener = std::net::TcpListener::bind(at).unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        runs.spawn(async move {
            let listener = tokio::net::TcpListener::from_std(listener).unwrap();
            let listener = listener.tap_io(|stream| stream.set_nodelay(true).unwrap());
            let service = router.into_make_service_with_connect_info::<SocketAddr>();
            axum::serve(listener, service).await.unwrap();
        });
        Self {
            desk,
            address,
            runs,
        }
    }

    fn stop(self) {
        self.runs.shutdown_background();
    }

    fn fader(&self, id: &str) -> Level {
        let state = self.desk.state();
        *state.at[id].fader.as_ref().unwrap().get().unwrap()
    }

    /// Gives the loudness of its three places until `done`.
    async fn loud_until<T>(&self, done: impl Future<Output = T>) -> T {
        let places = [-20.0, -30.0, -14.0].map(|short| Loudness {
            short,
            voice: -19.0,
        });
        let mut done = std::pin::pin!(done);
        loop {
            let list = self.desk.state().mixer.set_up.version;
            self.desk.loudness(list, &places[..]);
            tokio::select! {
                done = &mut done => return done,
                () = tokio::time::sleep(Duration::from_millis(50)) => {}
            }
        }
    }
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
        store(MIXER, dir, &key).unwrap();
    }
}

async fn hub(dir: &Path, address: SocketAddr) -> TestHub {
    let mixer = InstanceCfg {
        name: "mbc".into(),
        port: 0,
        link: None,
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
        let mixer = Mixer::start("127.0.0.1:0", false);
        let hub = hub(dir.path(), mixer.address).await;
        let mut page = hub.client().await;
        page.instance_state("mbc", true, None, LIMIT).await;
        on_the_surface(&hub).await;
        assert_eq!(level(&mut page, VOX).await, -100);
        assert_eq!(level(&mut page, DRUMS).await, -200);

        let fader = format!("{VOX} mixer_device volume");
        let key = format!("mbc|{fader}|value");
        let to = json!(volume_at(-3.0));
        page.write("mbc", &fader, "value", to, 1, true).await;
        let ack = page.ack_of(&key, 1, LIMIT).await;
        assert_eq!(ack.error, None);
        assert_eq!(mixer.fader("strip:vox"), Level::Db(-3.0));
        assert_eq!(mixer.fader("strip:drums"), Level::Db(-20.0));
        page.set("mbc", DRUMS, "mute", json!(true)).await;
        let mute = mixer.desk.state().at["strip:drums"].mute.clone();
        assert_eq!(mute.unwrap().get(), Some(&true));

        // Behind the fader for the strip, as it is for the sound as sent.
        let stream = "live_set strips[name=stream]";
        page.clear();
        let told = [(VOX, Some(-230)), (stream, Some(-140))];
        mixer.loud_until(loudness(&mut page, &told)).await;
        // And nothing once the mixer measures no more.
        loudness(&mut page, &[(VOX, None), (stream, None)]).await;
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
        let mixer = Mixer::start("127.0.0.1:0", false);
        let hub = hub(dir.path(), mixer.address).await;
        let mut page = hub.client().await;
        page.instance_state("mbc", true, None, LIMIT).await;
        for strip in [VOX, DRUMS] {
            level(&mut page, strip).await;
        }
        page.clear();
        let at = mixer.address.to_string();
        mixer.stop();
        page.instance_state("mbc", false, None, LIMIT).await;
        let status = hub.status().await;
        assert!(!status.instances[0].online, "{status:?}");

        // Its strips stand the other way round now; each keeps its level.
        let mixer = Mixer::start(&at, true);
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
        let mixer = Mixer::start("127.0.0.1:0", false);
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
