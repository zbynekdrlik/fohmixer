//! smixer in the MBC Live's place, end to end (#314): the hub with two
//! mixers beside each other (two SimLives of the MBC set: Live's script and
//! smixer, which answers like it). The switch is the command's own file.
#![cfg(unix)]

use std::time::{Duration, Instant};

use crate::support::{Host, TestHub, repo, runtime, serial};
use fohmixer_hub::config::CONFIG_FILE;
use fohmixer_hub::smixer::{Ask, run};
use fohmixer_proto::client::{HubStatus, InstanceStatus};
use serde_json::json;

const LIMIT: Duration = Duration::from_secs(10);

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
