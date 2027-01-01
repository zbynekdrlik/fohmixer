//! smixer in the MBC Live's place, end to end (#314): the MBC hub with two
//! mixers beside each other (two SimLives of the MBC set: Live's script and
//! smixer, which answers like it), and the FOH hub on its link. The switch
//! is the command's own file; both hubs move in place and back, a fader
//! reaches only the mixer the hubs are on, and smixer being down is not a
//! Live that lost its script.
#![cfg(unix)]

use std::time::{Duration, Instant};

use crate::support::{Client, Host, TestHub, repo, runtime, serial};
use fohmixer_hub::config::{CONFIG_FILE, Config, InstanceCfg, LinkCfg};
use fohmixer_hub::link::LinkSecret;
use fohmixer_hub::smixer::{Ask, run};
use fohmixer_proto::client::{HubStatus, InstanceStatus};
use serde_json::json;

const LIMIT: Duration = Duration::from_secs(10);
const VOLUME: &str = "live_set tracks[name=Hand 1 mbc#] mixer_device volume";

fn mbc(status: &HubStatus) -> &InstanceStatus {
    status.instances.iter().find(|i| i.name == "mbc").unwrap()
}

fn host() -> Host {
    let site = repo().join("sim").join("fixtures").join("mbc-site.json");
    Host::start_site("mbc", &site, 0, 0.0)
}

/// The hub's `mbc` online as smixer (or Live), and how long that took.
async fn on(hub: &TestHub, smixer: bool, since: Instant) -> Duration {
    hub.status_until(LIMIT, |s| mbc(s).online && mbc(s).smixer == smixer)
        .await;
    since.elapsed()
}

async fn volume(client: &mut Client) -> serde_json::Value {
    client.get("mbc", VOLUME, "value").await
}

#[test]
fn both_hubs_move_to_smixer_and_back_in_place() {
    let _serial = serial();
    runtime().block_on(async {
        let (mbc_dir, foh_dir) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (live, smixer) = (host(), host());
        let band = Host::start("band");
        let secret = LinkSecret::from_bytes([1; 32]);
        for dir in [&mbc_dir, &foh_dir] {
            fohmixer_hub::link::store(dir.path(), &secret).unwrap();
        }
        // The command reads the hub's own config.
        let toml = format!("[[instances]]\nname = \"mbc\"\nport = {}\n", live.port);
        std::fs::write(mbc_dir.path().join(CONFIG_FILE), toml).unwrap();
        let mut config = Config::defaults(mbc_dir.path());
        config.instances = vec![live.cfg()];
        config.lufs.port = 0;
        config.listen.port = 0;
        config.link = Some(LinkCfg {
            listen: "127.0.0.1:0".parse().unwrap(),
            instance: "mbc".to_string(),
        });
        let mbc_hub = TestHub::start_config(config).await;
        let link = mbc_hub
            .status_until(LIMIT, |s| {
                s.link.as_ref().is_some_and(|l| !l.listen.ends_with(":0"))
            })
            .await
            .link
            .unwrap()
            .listen;
        let mut config = Config::defaults(foh_dir.path());
        config.instances = vec![
            band.cfg(),
            InstanceCfg {
                name: "mbc".to_string(),
                port: 0,
                link: Some(format!("ws://{link}")),
                mixer: None,
            },
        ];
        config.lufs.port = 0;
        config.listen.port = 0;
        let foh = TestHub::start_config(config).await;
        let start = Instant::now();
        on(&mbc_hub, false, start).await;
        on(&foh, false, start).await;
        assert_eq!(mbc(&mbc_hub.status().await).port, live.port);
        let mut page = mbc_hub.client().await;
        let mut far = foh.client().await;
        page.set("mbc", VOLUME, "value", json!(0.31)).await;
        let key = far.sub_key("mbc", VOLUME, "value", false).await;
        far.value_until(&key, LIMIT, |i| i.value == Some(json!(0.31)))
            .await;

        // To smixer, both hubs, no restart.
        let start = Instant::now();
        run(mbc_dir.path(), Ask::On(smixer.port)).unwrap();
        let near = on(&mbc_hub, true, start).await;
        let linked = on(&foh, true, start).await;
        println!("faders back after {near:?} on the MBC hub, {linked:?} on the FOH hub");
        assert!(near < Duration::from_secs(2), "{near:?}");
        assert!(linked < Duration::from_secs(3), "{linked:?}");
        assert_eq!(mbc(&mbc_hub.status().await).port, smixer.port);
        // Moved now: smixer only, on both pages; what the page watched
        // before follows the new mixer.
        page.set("mbc", VOLUME, "value", json!(0.62)).await;
        far.value_until(&key, LIMIT, |i| i.value == Some(json!(0.62)))
            .await;

        // smixer down: not a script missing, and both hubs still know that
        // it is smixer.
        let port = smixer.port;
        drop(smixer);
        for hub in [&mbc_hub, &foh] {
            let status = hub.status_until(LIMIT, |s| !mbc(s).online).await;
            assert!(mbc(&status).smixer);
            assert!(!mbc(&status).script_missing);
        }
        assert_eq!(mbc(&mbc_hub.status().await).port, port);

        // Back while smixer is down: Live as it was left, untouched.
        let start = Instant::now();
        run(mbc_dir.path(), Ask::Off).unwrap();
        on(&mbc_hub, false, start).await;
        on(&foh, false, start).await;
        assert_eq!(volume(&mut page).await, json!(0.31));
        far.value_until(&key, LIMIT, |i| i.value == Some(json!(0.31)))
            .await;
        let switches: Vec<bool> = mbc_hub
            .events()
            .iter()
            .filter(|e| e["ev"] == "smixer")
            .map(|e| e["on"].as_bool().unwrap())
            .collect();
        assert_eq!(switches, [true, false]);
        foh.stop().await;
        mbc_hub.stop().await;
    });
}

#[test]
fn a_hub_started_on_smixer_never_dials_live() {
    let _serial = serial();
    runtime().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let (live, smixer) = (host(), host());
        let toml = format!("[[instances]]\nname = \"mbc\"\nport = {}\n", live.port);
        std::fs::write(dir.path().join(CONFIG_FILE), toml).unwrap();
        run(dir.path(), Ask::On(smixer.port)).unwrap();
        let hub = TestHub::start(vec![live.cfg()], dir.path()).await;
        on(&hub, true, Instant::now()).await;
        assert_eq!(mbc(&hub.status().await).port, smixer.port);
        hub.stop().await;
    });
}

#[test]
fn the_hub_goes_with_the_stream_by_itself() {
    use axum::routing::get;
    use std::sync::{Arc, Mutex};

    let _serial = serial();
    runtime().block_on(async {
        // dcontroller's last scene, as its answer has it.
        let scene = Arc::new(Mutex::new("stream mix mbc"));
        let says = Arc::clone(&scene);
        let answer = move || {
            let name = *says.lock().unwrap();
            async move { json!({"name": name, "at": 1, "warnings": []}).to_string() }
        };
        let app = axum::Router::new().route("/last", get(answer));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/last", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let dir = tempfile::tempdir().unwrap();
        let (live, smixer) = (host(), host());
        let toml = format!("[[instances]]\nname = \"mbc\"\nport = {}\n", live.port);
        std::fs::write(dir.path().join(CONFIG_FILE), toml).unwrap();
        let hub = TestHub::start(vec![live.cfg()], dir.path()).await;
        on(&hub, false, Instant::now()).await;
        assert_eq!(hub.status().await.follow, None);
        // smixer's port of this test, then the following: no restart.
        run(dir.path(), Ask::On(smixer.port)).unwrap();
        on(&hub, true, Instant::now()).await;
        run(dir.path(), Ask::Follow(Some(url.clone()))).unwrap();
        for (name, smixer) in [
            ("stream mix mbc", false),
            ("stream mix smixer", true),
            ("stream mix mbc", false),
        ] {
            *scene.lock().unwrap() = name;
            let took = on(&hub, smixer, Instant::now()).await;
            assert!(took < Duration::from_secs(4), "{name}: {took:?}");
        }
        let follow = hub.status().await.follow.unwrap();
        assert_eq!((follow.url, follow.error), (url, None));
        assert_eq!(follow.scene.as_deref(), Some("stream mix mbc"));
        let moved: Vec<String> = hub
            .events()
            .iter()
            .filter(|e| e["ev"] == "follow" && e["what"] == "moved")
            .map(|e| e["scene"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(
            moved,
            ["stream mix mbc", "stream mix smixer", "stream mix mbc"]
        );
        hub.stop().await;
    });
}
