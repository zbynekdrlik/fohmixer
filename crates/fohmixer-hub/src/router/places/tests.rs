//! The hold with the router and the marker keeper: the band connects again
//! with its two strips the other way round.

use std::sync::Arc;
use std::time::Duration;

use fohmixer_proto::client::ServerMsg;
use serde_json::{Value, json};
use tokio::sync::mpsc::UnboundedReceiver;

use super::super::reverb::tests::{answer, next_read, read_answered, settle, slot};
use super::super::tests::{attach, offline_router, records, set_msg};
use super::super::{Router, RouterMsg};
use super::{PLACES_MAX_MS, Places};
use crate::live::client::LiveEvent;
use crate::outbox::Outbox;

const KEY: &str = "band|live_set tracks 0 mixer_device volume|value|false";
const A: &str = r#""A" +G:FX:1"#;
const B: &str = r#""B" +G:FX:2"#;

type Rig = (
    Router,
    UnboundedReceiver<RouterMsg>,
    std::sync::mpsc::Receiver<Value>,
    Arc<Outbox>,
    tempfile::TempDir,
);

fn live(event: LiveEvent) -> RouterMsg {
    RouterMsg::Live {
        instance: "band".into(),
        event,
    }
}

fn connected() -> RouterMsg {
    live(LiveEvent::Connected(crate::live::ConnectInfo {
        instance: "band".into(),
        set_name: "set".into(),
        script_version: "0".into(),
        live_version: "12".into(),
    }))
}

/// The band's answers: two tracks, the first one's volume.
fn answered(router: &mut Router, volume: f64) {
    answer(router, |target, prop| match (target, prop) {
        (_, "tracks") => slot("live_1.tracks", json!([1, 2])),
        (_, "return_tracks") => slot("live_1.returns", json!([])),
        ("live_set tracks 0 mixer_device volume", "value") => slot("live_v.value", json!(volume)),
        _ => json!({"ok": true, "data": null}),
    });
    router.flush();
}

/// The band connected with strip A on track 0 and B on track 1, served, and
/// a page that follows track 0's volume.
async fn served() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let frame = json!({"schema": 2, "default_page": "p", "pages": [{"id": "p", "title": "P",
        "rows": [{"sections": [{"kind": "group", "id": "fx", "title": "FX", "tags": "FX"}]}]}]});
    std::fs::write(dir.path().join("layout.json"), frame.to_string()).unwrap();
    let store = Arc::new(crate::layout::store_in(
        dir.path(),
        std::path::Path::new("layout.json"),
        vec!["band".into()],
    ));
    assert_eq!(store.poll(), Some(1));
    let (router, mut own, events) = offline_router(dir.path());
    let mut router = router.with_layout(store);
    let page = attach(&mut router, 1);
    router.handle(connected());
    router.handle(RouterMsg::Sub {
        client: 1,
        instance: "band".into(),
        target: "live_set tracks 0 mixer_device volume".into(),
        prop: "value".into(),
        display: false,
    });
    answered(&mut router, 0.5);
    let (seq, _) = next_read(&mut own).await;
    read_answered(&mut router, &mut own, seq, 2, &[(0, A), (1, B)]).await;
    assert!(router.places.held("band"), "the layout is not out yet");
    settle(&mut router, &mut own).await;
    assert!(!router.places.held("band"));
    let _ = (page.take(), records(&events));
    (router, own, events, page, dir)
}

/// The page's messages about the band, as (online, layout), and the values
/// of its key.
fn told(page: &Outbox) -> (Vec<(bool, Option<u64>)>, Vec<Value>) {
    let (mut states, mut values) = (Vec::new(), Vec::new());
    for msg in page.take().unwrap_or_default() {
        match msg {
            ServerMsg::Instance { online, layout, .. } => states.push((online, layout)),
            ServerMsg::Values { items } => values.extend(
                items
                    .into_iter()
                    .filter(|i| i.sub == KEY)
                    .filter_map(|i| i.value),
            ),
            _ => {}
        }
    }
    (states, values)
}

fn places(events: &std::sync::mpsc::Receiver<Value>) -> Vec<Value> {
    records(events)
        .into_iter()
        .filter(|r| r["ev"] == "places")
        .collect()
}

#[tokio::test]
async fn a_page_has_the_instance_back_with_the_layout_of_its_places() {
    let (mut router, mut own, events, page, _dir) = served().await;
    let before = router.layout_rev;
    router.handle(live(LiveEvent::Disconnected));
    assert_eq!(told(&page), (vec![(false, None)], vec![]));
    router.handle(connected());
    answered(&mut router, 0.7);
    // Track 0 is B now: nothing of it under A's number.
    assert_eq!(told(&page), (vec![(false, None)], vec![]));
    // A page that subscribes or opens meanwhile hears no value either.
    router.handle(RouterMsg::Sub {
        client: 1,
        instance: "band".into(),
        target: "live_set tracks 0 mixer_device volume".into(),
        prop: "value".into(),
        display: false,
    });
    assert!(page.take().unwrap().contains(&ServerMsg::Subbed {
        sub: KEY.into(),
        value: None,
        display: None,
        error: None,
    }));
    let late = attach(&mut router, 2);
    assert_eq!(told(&late), (vec![(false, None)], vec![]));

    let (seq, _) = next_read(&mut own).await;
    read_answered(&mut router, &mut own, seq, 2, &[(0, B), (1, A)]).await;
    assert_eq!(told(&page).0, vec![], "the layout waits its quiet time");
    settle(&mut router, &mut own).await;
    assert_eq!(router.layout_rev, before + 1);
    assert_eq!(
        told(&page),
        (vec![(true, Some(before + 1))], vec![json!(0.7)])
    );
    let written = places(&events);
    assert_eq!(written.len(), 1);
    assert_eq!(written[0]["instance"], "band");
    assert_eq!(written[0]["late"], false);
    assert!(written[0]["ms"].as_u64().unwrap() >= 250, "{written:?}");
    // From now on every value goes through.
    router.subs.on_values(
        "band",
        &[crate::live::LiveValue {
            key: "live_v.value".into(),
            value: json!(0.8),
            display: None,
            error: None,
        }],
    );
    router.flush();
    assert_eq!(told(&page).1, vec![json!(0.8)]);
}

#[tokio::test]
async fn the_same_set_is_back_with_the_keepers_read_and_no_new_layout() {
    let (mut router, mut own, _events, page, _dir) = served().await;
    let rev = router.layout_rev;
    router.handle(live(LiveEvent::Disconnected));
    router.handle(connected());
    answered(&mut router, 0.5);
    let _ = page.take();
    let (seq, _) = next_read(&mut own).await;
    read_answered(&mut router, &mut own, seq, 2, &[(0, A), (1, B)]).await;
    assert_eq!(told(&page), (vec![(true, Some(rev))], vec![json!(0.5)]));
    assert_eq!(router.layout_rev, rev);
}

#[tokio::test]
async fn a_write_meanwhile_is_refused_and_never_kept() {
    let (mut router, mut own, events, page, _dir) = served().await;
    router.handle(live(LiveEvent::Disconnected));
    router.handle(connected());
    let _ = (page.take(), records(&events));
    let refused = |page: &Outbox, seq: u64| {
        let acks: Vec<_> = page
            .take()
            .unwrap()
            .into_iter()
            .filter_map(|m| match m {
                ServerMsg::Ack { items } => Some(items),
                _ => None,
            })
            .flatten()
            .collect();
        assert_eq!(acks.len(), 1, "{acks:?}");
        assert_eq!(acks[0].seq, seq);
        let why = "band is back, its tracks are being read";
        assert_eq!(acks[0].error.as_deref(), Some(why));
    };
    router.handle(set_msg(1, "band", 1, 0.9));
    refused(&page, 1);
    router.handle(RouterMsg::Sets {
        client: 1,
        sets: vec![fohmixer_proto::client::SetItem {
            instance: "band".into(),
            target: "live_set tracks 0 mixer_device volume".into(),
            prop: "value".into(),
            value: json!(0.9),
            seq: 2,
            t: 1_000.0,
            is_final: true,
        }],
        hub_ms: 1_001.0,
        offset_ms: None,
    });
    refused(&page, 2);
    let written: Vec<Value> = records(&events);
    let evs = |ev: &str| written.iter().filter(|r| r["ev"] == ev).count();
    assert_eq!((evs("set"), evs("ack"), evs("batch")), (2, 2, 0));

    answered(&mut router, 0.5);
    let (seq, _) = next_read(&mut own).await;
    read_answered(&mut router, &mut own, seq, 2, &[(0, A), (1, B)]).await;
    let batches = |rx| records(rx).iter().filter(|r| r["ev"] == "batch").count();
    assert_eq!(batches(&events), 0, "a refused write is gone");
    router.handle(set_msg(1, "band", 3, 0.9));
    assert_eq!(batches(&events), 1, "a write after it is taken");
}

#[tokio::test(start_paused = true)]
async fn a_read_that_never_comes_ends_after_five_seconds() {
    assert_eq!(PLACES_MAX_MS, 5_000);
    let (mut router, mut own, events, page, _dir) = served().await;
    let rev = router.layout_rev;
    router.handle(live(LiveEvent::Disconnected));
    router.handle(connected());
    answered(&mut router, 0.7);
    let _ = page.take();
    let started = tokio::time::Instant::now();
    // The first connect's hold ended long ago: its end changes nothing.
    let mut ends = 0;
    while router.places.held("band") {
        let msg = tokio::time::timeout(Duration::from_secs(20), own.recv())
            .await
            .expect("the hold ends")
            .expect("the channel is open");
        if matches!(msg, RouterMsg::PlacesLate { .. }) {
            ends += 1;
            router.handle(msg);
        }
    }
    assert_eq!(ends, 2);
    assert_eq!(started.elapsed().as_millis() / 100, 50);
    assert_eq!(told(&page), (vec![(true, Some(rev))], vec![json!(0.7)]));
    assert_eq!(places(&events)[0]["late"], true);
}

#[tokio::test]
async fn an_instance_that_goes_away_again_ends_its_hold_silently() {
    let (mut router, _own, events, page, _dir) = served().await;
    router.handle(live(LiveEvent::Disconnected));
    router.handle(connected());
    assert!(router.places.held("band"));
    let _ = page.take();
    router.handle(live(LiveEvent::Disconnected));
    assert!(!router.places.held("band"));
    assert_eq!(told(&page), (vec![(false, None)], vec![]));
    assert_eq!(places(&events), Vec::<Value>::new());
}

#[tokio::test]
async fn without_a_layout_no_page_waits() {
    let dir = tempfile::tempdir().unwrap();
    let (mut router, _own, _events) = offline_router(dir.path());
    let page = attach(&mut router, 1);
    let _ = page.take();
    router.handle(connected());
    assert_eq!(told(&page).0, vec![(true, None)]);
}

#[tokio::test]
async fn a_page_that_shows_the_layout_from_before_writes_nothing() {
    let (mut router, mut own, events, page, _dir) = served().await;
    let rev = router.layout_rev;
    router.handle(RouterMsg::Shows { client: 1, rev });
    router.handle(live(LiveEvent::Disconnected));
    router.handle(connected());
    answered(&mut router, 0.7);
    let (seq, _) = next_read(&mut own).await;
    read_answered(&mut router, &mut own, seq, 2, &[(0, B), (1, A)]).await;
    settle(&mut router, &mut own).await;
    let _ = (page.take(), records(&events));
    // On its way when the page heard of the new places.
    router.handle(set_msg(1, "band", 1, 0.9));
    let batches = |rx| records(rx).iter().filter(|r| r["ev"] == "batch").count();
    assert_eq!(batches(&events), 0);
    router.handle(RouterMsg::Shows {
        client: 1,
        rev: rev + 1,
    });
    router.handle(set_msg(1, "band", 2, 0.9));
    assert_eq!(batches(&events), 1);
}

#[test]
fn a_page_behind_the_layout_an_instance_came_back_with_is_refused() {
    let mut places = Places::default();
    places.shows(1, 3);
    assert!(!places.refuses(1, "band"), "never held");
    places.came_back("band", 4);
    assert!(places.refuses(1, "band"));
    assert!(!places.refuses(1, "mbc"));
    assert!(!places.refuses(2, "band"), "it never said");
    places.shows(1, 4);
    assert!(!places.refuses(1, "band"));
    places.shows(1, 5);
    assert!(!places.refuses(1, "band"));
    places.hold("band", std::time::Instant::now());
    assert!(places.refuses(1, "band") && places.refuses(2, "band"));
    places.end("band");
    places.shows(1, 0);
    assert!(places.refuses(1, "band"));
    places.left(1);
    assert!(!places.refuses(1, "band"), "its connection ended");
}

#[test]
fn a_hold_is_known_by_its_number() {
    let mut places = Places::default();
    let now = std::time::Instant::now();
    let first = places.hold("band", now);
    let second = places.hold("band", now);
    assert!(!places.runs("band", first), "a newer connect's runs");
    assert!(places.runs("band", second));
    assert!(!places.runs("mbc", second));
    assert!(places.held("band") && !places.held("mbc"));
    assert_eq!(places.end("band"), Some(now));
    assert_eq!(places.end("band"), None);
    assert!(!places.runs("band", second));
}

#[tokio::test(start_paused = true)]
async fn a_live_that_is_still_loading_keeps_the_pages_waiting() {
    let (mut router, mut own, events, page, _dir) = served().await;
    let rev = router.layout_rev;
    router.handle(live(LiveEvent::Disconnected));
    router.handle(connected());
    answered(&mut router, 0.7);
    router.states.get_mut("band").unwrap().busy = true;
    let _ = page.take();
    let started = tokio::time::Instant::now();
    let mut ends = 0;
    while router.places.held("band") {
        let msg = tokio::time::timeout(Duration::from_secs(20), own.recv())
            .await
            .expect("the hold is looked at again")
            .expect("the channel is open");
        if !matches!(msg, RouterMsg::PlacesLate { .. }) {
            continue;
        }
        router.handle(msg);
        ends += 1;
        // The first look is the first connect's, long over.
        if ends == 2 {
            assert!(router.places.held("band"), "busy: it goes on");
            router.states.get_mut("band").unwrap().busy = false;
        }
    }
    assert_eq!(ends, 3);
    assert_eq!(started.elapsed().as_millis() / 100, 100);
    assert_eq!(told(&page), (vec![(true, Some(rev))], vec![json!(0.7)]));
    assert_eq!(places(&events)[0]["late"], true);
}

#[tokio::test]
async fn a_write_while_the_instance_is_away_never_waits_for_it() {
    // The live client connects a moment before the router hears of it: a
    // write taken then would reach another set's track.
    let (mut router, _own, events, page, _dir) = served().await;
    router.handle(live(LiveEvent::Disconnected));
    let _ = (page.take(), records(&events));
    router.handle(set_msg(1, "band", 1, 0.9));
    router.handle(connected());
    let written = records(&events);
    assert!(written.iter().all(|r| r["ev"] != "batch"), "{written:?}");
    let set = written.iter().find(|r| r["ev"] == "set").unwrap();
    assert_eq!(set["refused"], "instance offline");
    assert_eq!(set["unknown"], false);
    let acks: Vec<_> = page
        .take()
        .unwrap()
        .into_iter()
        .filter_map(|m| match m {
            ServerMsg::Ack { items } => Some(items),
            _ => None,
        })
        .flatten()
        .map(|a| (a.seq, a.error))
        .collect();
    assert_eq!(acks, [(1, Some("instance offline".to_string()))]);
}
