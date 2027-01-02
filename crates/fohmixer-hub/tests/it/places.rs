//! A Live that opened another set comes back with its tracks in another
//! order (#329): until the pages have the layout with its track numbers,
//! none of its values reaches a page under a neighbour's number and no
//! page's write reaches a neighbour.
#![cfg(unix)]

use std::path::Path;
use std::time::{Duration, Instant};

use crate::support::{Client, Host, TestHub, runtime, serial};
use fohmixer_proto::client::{ClientMsg, HubStatus, ServerMsg};
use serde_json::{Value, json};

const LIMIT: Duration = Duration::from_secs(10);
const FIRST: &str = "live_set tracks 0 mixer_device volume";
const SECOND: &str = "live_set tracks 1 mixer_device volume";
/// The two sets' volumes of `Hand 1 mbc#` and `Hand 2 mbc#`.
const HAND_1: f64 = 0.31;
const HAND_2: f64 = 0.62;

/// A Live on `port` (0: the OS picks) with a set of two tracks, in this
/// order or the other way round.
fn site(dir: &Path, swapped: bool, port: u16) -> Host {
    let track = |name: &str, volume: f64, marker: &str| {
        json!({"name": format!("{name} mbc#"), "volume": volume,
            "devices": [{"template": "plain", "class_name": "Tuner",
                "name": format!("\"{name}\" {marker}")}]})
    };
    let mut tracks = vec![
        track("Hand 1", HAND_1, "+G:MBC:1"),
        track("Hand 2", HAND_2, "+G:MBC:2"),
    ];
    if swapped {
        tracks.reverse();
    }
    let set = json!({"name": "MBC", "live_version": [12, 2, 5], "tracks": tracks,
        "returns": [], "master": {"name": "Main"}});
    let file = dir.join(if swapped { "swapped.json" } else { "set.json" });
    std::fs::write(&file, set.to_string()).unwrap();
    Host::start_site("mbc", &file, port, 0.0)
}

/// One page with one group of the MBC tag.
fn frame() -> Value {
    json!({
        "schema": 2,
        "default_page": "p",
        "pages": [{"id": "p", "title": "P", "rows": [{"sections": [
            {"kind": "group", "id": "mbc", "title": "MBC", "tags": "MBC"}
        ]}]}]
    })
}

/// The hub on the first set, its markers served.
struct Rig {
    hub: TestHub,
    live: Option<Host>,
    dir: tempfile::TempDir,
}

impl Rig {
    /// The Live closed, and open again with the other set where the hub
    /// looks for it.
    fn another_set(&mut self) {
        let port = self.live.take().expect("its Live").port;
        self.live = Some(site(self.dir.path(), true, port));
    }
}

async fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let live = site(dir.path(), false, 0);
    std::fs::write(
        dir.path().join("layout.json"),
        serde_json::to_vec(&frame()).unwrap(),
    )
    .unwrap();
    let hub = TestHub::start(vec![live.cfg()], dir.path()).await;
    hub.status_until(LIMIT, |s: &HubStatus| {
        s.instances[0].online && s.layout.markers.found > 0
    })
    .await;
    Rig {
        hub,
        live: Some(live),
        dir,
    }
}

async fn volume(client: &mut Client, target: &str) -> Value {
    client.get("mbc", target, "value").await
}

/// What a page that subscribes `target` now is told first.
async fn shown(page: &mut Client, target: &str) -> Value {
    match page.sub("mbc", target, "value", false).await {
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

/// The served layout's revision.
async fn rev(hub: &TestHub) -> u64 {
    hub.get("/api/layout").await.1["rev"].as_u64().unwrap()
}

#[test]
fn a_page_never_sees_a_neighbour_when_the_track_order_changes() {
    let _serial = serial();
    runtime().block_on(async {
        let mut rig = rig().await;
        let mut page = rig.hub.client().await;
        page.instance_state("mbc", true, None, LIMIT).await;
        assert_eq!(shown(&mut page, FIRST).await, json!(HAND_1));
        let key = format!("mbc|{FIRST}|value|false");
        let old = rev(&rig.hub).await;

        rig.another_set();
        page.instance_state("mbc", false, None, LIMIT).await;
        // What came before the offline is the first set's own.
        page.clear();
        // In arrival order: the new layout is out before the instance is
        // online again, and until then no value goes under the old numbers.
        let mut newest = old;
        let deadline = Instant::now() + LIMIT;
        loop {
            assert!(Instant::now() < deadline, "never online again");
            match page.next_message(LIMIT).await.expect("a message") {
                ServerMsg::Values { items } => assert!(
                    items.iter().all(|i| i.sub != key),
                    "a neighbour's value: {items:?}"
                ),
                ServerMsg::Layout { rev } => newest = rev,
                ServerMsg::Instance {
                    online: true,
                    layout,
                    ..
                } => {
                    let layout = layout.expect("the layout its places are in");
                    assert!(layout > old, "{layout} is the layout from before");
                    newest = newest.max(layout);
                    break;
                }
                _ => {}
            }
        }
        assert_eq!(rev(&rig.hub).await, newest);
        // The page's strips of that layout, each with its own value.
        page.clear();
        assert_eq!(shown(&mut page, FIRST).await, json!(HAND_2));
        assert_eq!(shown(&mut page, SECOND).await, json!(HAND_1));
        rig.hub.stop().await;
    });
}

#[test]
fn a_page_never_writes_a_neighbour_when_the_track_order_changes() {
    let _serial = serial();
    runtime().block_on(async {
        let mut rig = rig().await;
        let mut page = rig.hub.client().await;
        page.instance_state("mbc", true, None, LIMIT).await;
        let key = format!("mbc|{FIRST}|value");
        page.send(&ClientMsg::Shows {
            rev: rev(&rig.hub).await,
        })
        .await;
        page.write("mbc", FIRST, "value", json!(0.4), 1, true).await;
        assert_eq!(page.ack_of(&key, 1, LIMIT).await.error, None);
        page.clear();

        // A finger that moves on `Hand 1` through the whole change, until
        // the page hears of it: its last writes cross the news on the way.
        rig.another_set();
        page.instance_state("mbc", false, None, LIMIT).await;
        let (mut seq, mut refused) = (1, 0);
        let deadline = Instant::now() + LIMIT;
        'finger: loop {
            assert!(Instant::now() < deadline, "never online again");
            seq += 1;
            page.write("mbc", FIRST, "value", json!(0.9), seq, false)
                .await;
            while let Some(msg) = page.next_message(Duration::from_millis(20)).await {
                match msg {
                    ServerMsg::Ack { items } => {
                        for item in items.iter().filter(|i| i.key == key) {
                            assert!(item.error.is_some(), "taken: {item:?}");
                            refused += 1;
                        }
                    }
                    ServerMsg::Instance { online: true, .. } => break 'finger,
                    _ => {}
                }
            }
        }
        assert!(refused > 0, "no write met the change");
        page.write("mbc", FIRST, "value", json!(0.9), seq + 1, true)
            .await;
        let late = page.ack_of(&key, seq + 1, LIMIT).await;
        assert!(late.error.is_some(), "taken: {late:?}");
        assert_eq!(volume(&mut page, FIRST).await, json!(HAND_2));
        assert_eq!(volume(&mut page, SECOND).await, json!(HAND_1));
        // The first write after it reaches the strip as ever.
        page.clear();
        page.send(&ClientMsg::Shows {
            rev: rev(&rig.hub).await,
        })
        .await;
        page.write("mbc", SECOND, "value", json!(0.5), seq + 2, true)
            .await;
        let key = format!("mbc|{SECOND}|value");
        assert_eq!(page.ack_of(&key, seq + 2, LIMIT).await.error, None);
        assert_eq!(volume(&mut page, SECOND).await, json!(0.5));
        rig.hub.stop().await;
    });
}
