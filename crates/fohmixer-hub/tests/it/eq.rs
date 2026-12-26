//! The Pro-Q 4 screen through the hub (#71 PR E, F28): a strip's Pro-Q 4
//! instances listed from SimLive (`Hand2 #`: one on the track, a renamed one
//! in a rack chain), an editor opened in Live (`is_editor_open`), its frames
//! as binary messages, the lock another client sees and is refused by (that
//! editor `locked`, any other `in use`: one on the PC's screen at a time), a
//! finger's contact on the simulated window backend (its record file
//! `eq-sim.jsonl`), the close through the guard (the inert spot tapped
//! before `is_editor_open = false`), a switch to another editor, a closed
//! socket's editor closed, a resting contact sent again and a silent page's
//! contact ended, and the stop handing the window back; PR G: an open with
//! a page's picture area resizes the editor to its aspect before it answers,
//! a changed area resizes it again, and the close puts the editor's own size
//! back before the guard's tap; PR I: one frame in flight per page, the next
//! one only after the page's ack (or the ack's wait, never a third), so a
//! pong never waits behind more than one frame, also on a link slower than
//! the frames (a throttled proxy, `support::throttle`); PR P2a: Pro-Q's own
//! undo read at the open and tapped for its page alone, a down on a picture
//! from before it dropped as stale.
#![cfg(unix)]

use std::path::Path;
use std::time::{Duration, Instant};

use crate::support::throttle::Throttle;
use crate::support::{Client, Host, Incoming, TestHub, runtime, serial};
use fohmixer_hub::config::{Config, EqBackend, EqCfg};
use fohmixer_proto::client::{ClientMsg, ServerMsg};
use fohmixer_proto::eq::{Area, EqItem, EqLock, EqState, Touch, frame_parts, reason};
use fohmixer_proto::layout::{Anchor, Binding};
use serde_json::{Value, json};

const WAIT: Duration = Duration::from_secs(5);
const ON_TRACK: &str = "live_set tracks 1 devices 0";
const IN_CHAIN: &str = "live_set tracks 1 devices 1 chains 0 devices 0";
/// The same devices once the track above Hand2 # is deleted.
const MOVED_ON_TRACK: &str = "live_set tracks 0 devices 0";
const MOVED_IN_CHAIN: &str = "live_set tracks 0 devices 1 chains 0 devices 0";

fn config(dir: &Path, host: &Host) -> Config {
    let mut config = Config::defaults(dir);
    config.instances = vec![host.cfg()];
    config.layout_poll_ms = 100;
    config.eq = Some(EqCfg {
        backend: Some(EqBackend::Sim),
        capture: None,
    });
    config
}

fn hand2() -> Binding {
    Binding {
        instance: "band".into(),
        anchor: Anchor::Track {
            name: "Hand2 #".into(),
        },
        path: None,
    }
}

/// A connected client once the band instance is online.
async fn client(hub: &TestHub) -> Client {
    let mut client = hub.client().await;
    client
        .instance_state("band", true, None, Duration::from_secs(10))
        .await;
    client
}

/// The client's next `eq_list` answer: its items and error.
async fn listed(client: &mut Client) -> (Vec<EqItem>, Option<String>) {
    client
        .wait(WAIT, |m| match m {
            ServerMsg::EqList { items, error, .. } => Some((items.clone(), error.clone())),
            _ => None,
        })
        .await
}

/// The client's next `eq` state: state, session, size, reason, since.
type State = (
    EqState,
    Option<u32>,
    Option<(u32, u32)>,
    Option<String>,
    Option<f64>,
);

async fn state(client: &mut Client, path: &str) -> State {
    let path = path.to_string();
    client
        .wait(WAIT, move |m| match m {
            ServerMsg::Eq {
                path: p,
                state,
                session,
                width,
                height,
                reason,
                since,
                ..
            } if *p == path => Some((*state, *session, width.zip(*height), reason.clone(), *since)),
            _ => None,
        })
        .await
}

/// The client's next `eq_locks`.
async fn locks(client: &mut Client) -> Vec<EqLock> {
    client
        .wait(WAIT, |m| match m {
            ServerMsg::EqLocks { items } => Some(items.clone()),
            _ => None,
        })
        .await
}

/// Opens `path` for `client`: its session.
async fn open(client: &mut Client, path: &str) -> u32 {
    client
        .send(&ClientMsg::EqOpen {
            instance: "band".into(),
            path: path.into(),
            area: None,
        })
        .await;
    let opening = state(client, path).await;
    assert_eq!(opening.0, EqState::Opening, "{opening:?}");
    let open = state(client, path).await;
    assert_eq!(open.0, EqState::Open, "{open:?}");
    assert_eq!(open.2, Some((1349, 809)));
    open.1.expect("a session")
}

/// Opens `path` for `client` and wants it refused after its opening (the
/// open sequence reads the device first): why.
async fn open_refused(client: &mut Client, path: &str) -> Option<String> {
    client
        .send(&ClientMsg::EqOpen {
            instance: "band".into(),
            path: path.into(),
            area: None,
        })
        .await;
    let opening = state(client, path).await;
    assert_eq!(opening.0, EqState::Opening, "{opening:?}");
    let refused = state(client, path).await;
    assert_eq!(
        (refused.0, refused.1, refused.2),
        (EqState::Closed, None, None),
        "{refused:?}"
    );
    refused.3
}

/// The page's input `n` of its open editor (PR J); a down on a picture
/// that shows every input before it.
async fn input(client: &mut Client, touch: Touch, x: f64, y: f64, n: u32) {
    let seen = (touch == Touch::Down).then_some(n.saturating_sub(1));
    client
        .send(&ClientMsg::EqInput {
            touch,
            x,
            y,
            n,
            seen,
        })
        .await;
}

/// The simulated backend's records so far.
fn sim_records(dir: &Path) -> Vec<Value> {
    std::fs::read_to_string(dir.join("eq-sim.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

/// A record as op, phase and point.
fn op(record: &Value) -> (String, String, i64, i64) {
    (
        record["op"].as_str().unwrap_or("").to_string(),
        record["phase"].as_str().unwrap_or("").to_string(),
        record["x"].as_i64().unwrap_or(-1),
        record["y"].as_i64().unwrap_or(-1),
    )
}

fn step(o: &str, phase: &str, x: i64, y: i64) -> (String, String, i64, i64) {
    (o.to_string(), phase.to_string(), x, y)
}

/// Whether `want` appears in `got` in its order (other records between).
fn in_order<T: PartialEq>(got: &[T], want: &[T]) -> bool {
    let mut rest = got.iter();
    want.iter().all(|w| rest.any(|g| g == w))
}

/// Waits (bounded) for the sim's records to hold `want` in order.
async fn sim_until(
    dir: &Path,
    want: &[(String, String, i64, i64)],
) -> Vec<(String, String, i64, i64)> {
    let deadline = Instant::now() + WAIT;
    loop {
        let got: Vec<_> = sim_records(dir).iter().map(op).collect();
        if in_order(&got, want) {
            return got;
        }
        assert!(Instant::now() < deadline, "never {want:?}: {got:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Waits (bounded) for Live's `is_editor_open` of `path` to be `open`.
async fn editor_open(client: &mut Client, path: &str, open: bool) {
    let deadline = Instant::now() + WAIT;
    loop {
        if client.get("band", path, "is_editor_open").await == json!(open) {
            return;
        }
        assert!(Instant::now() < deadline, "{path} never open={open}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// The `what`s of `eq` records.
fn eq_whats(records: &[Value]) -> Vec<String> {
    records
        .iter()
        .filter(|r| r["ev"] == "eq")
        .map(|r| r["what"].as_str().unwrap_or("").to_string())
        .collect()
}

#[test]
fn a_strips_pro_q_opens_sends_frames_takes_a_finger_and_closes_through_the_guard() {
    let _serial = serial();
    runtime().block_on(async {
        let host = Host::start("band");
        let dir = tempfile::tempdir().unwrap();
        let hub = TestHub::start_config(config(dir.path(), &host)).await;
        let mut a = client(&hub).await;
        assert!(locks(&mut a).await.is_empty(), "none held at the attach");
        a.send(&ClientMsg::EqList { binding: hand2() }).await;
        let item = |path: &str, place: &str, name: &str, picture: bool| EqItem {
            path: path.into(),
            place: place.into(),
            name: name.into(),
            picture,
        };
        assert_eq!(
            listed(&mut a).await,
            (
                vec![
                    item(ON_TRACK, "on track", "Pro-Q 4", false),
                    item(IN_CHAIN, "Vocal FX › Main", "De-ess", false),
                ],
                None
            )
        );
        let session = open(&mut a, ON_TRACK).await;
        assert_eq!(session, 1);
        editor_open(&mut a, ON_TRACK, true).await;
        let frame = a.frame(WAIT).await.expect("a frame");
        let (head, jpeg) = frame_parts(&frame).unwrap();
        assert_eq!(head.session, session);
        assert_eq!(jpeg[..2], [0xFF_u8, 0xD8]);
        // Another client sees the lock and is refused.
        let mut b = client(&hub).await;
        let held = locks(&mut b).await;
        assert_eq!(held.len(), 1);
        assert_eq!(
            (
                held[0].instance.as_str(),
                held[0].path.as_str(),
                held[0].mine
            ),
            ("band", ON_TRACK, false)
        );
        b.send(&ClientMsg::EqOpen {
            instance: "band".into(),
            path: ON_TRACK.into(),
            area: None,
        })
        .await;
        let refused = state(&mut b, ON_TRACK).await;
        assert_eq!(
            refused,
            (
                EqState::Closed,
                None,
                None,
                Some("locked".into()),
                Some(held[0].since)
            )
        );
        // Any other one too: one Pro-Q 4 on the PC's screen at a time.
        b.send(&ClientMsg::EqList { binding: hand2() }).await;
        listed(&mut b).await;
        b.send(&ClientMsg::EqOpen {
            instance: "band".into(),
            path: IN_CHAIN.into(),
            area: None,
        })
        .await;
        let refused = state(&mut b, IN_CHAIN).await;
        assert_eq!(
            refused,
            (
                EqState::Closed,
                None,
                None,
                Some(reason::IN_USE.into()),
                Some(held[0].since)
            )
        );
        editor_open(&mut b, IN_CHAIN, false).await;
        // A finger on the picture, in its pixels.
        input(&mut a, Touch::Down, 10.4, 20.6, 1).await;
        input(&mut a, Touch::Move, 30.0, 40.0, 2).await;
        input(&mut a, Touch::Up, 30.0, 40.0, 3).await;
        sim_until(
            dir.path(),
            &[
                step("take", "", -1, -1),
                step("touch", "down", 10, 21),
                step("touch", "update", 30, 40),
                step("touch", "up", 30, 40),
            ],
        )
        .await;
        // Leaving the screen closes it: the guard's tap first, then Live.
        b.clear();
        a.send(&ClientMsg::EqClose).await;
        let closed = state(&mut a, ON_TRACK).await;
        assert_eq!(closed.0, EqState::Closed);
        assert_eq!(closed.3.as_deref(), Some("exit"));
        assert!(locks(&mut b).await.is_empty());
        editor_open(&mut a, ON_TRACK, false).await;
        sim_until(
            dir.path(),
            &[
                step("touch", "up", 30, 40),
                step("touch", "down", 546, 15),
                step("touch", "up", 546, 15),
                step("release", "", -1, -1),
            ],
        )
        .await;
        // Its last picture is kept for the card.
        let (code, _) = hub
            .get("/api/eq/picture?instance=band&path=live_set%20tracks%201%20devices%200")
            .await;
        assert_eq!(code, 200);
        a.send(&ClientMsg::EqList { binding: hand2() }).await;
        let (items, _) = listed(&mut a).await;
        assert_eq!(
            items.iter().map(|i| i.picture).collect::<Vec<_>>(),
            [true, false]
        );
        let want: Vec<String> = [
            "take", "open", "opened", "refused", "refused", "touch", "touch", "close", "closed",
        ]
        .map(String::from)
        .to_vec();
        hub.events_until(WAIT, |records| in_order(&eq_whats(records), &want))
            .await;
        hub.stop().await;
        host.stop();
    });
}

#[test]
fn only_a_listed_pro_q_opens_and_a_missing_track_says_why() {
    let _serial = serial();
    runtime().block_on(async {
        let host = Host::start("band");
        let dir = tempfile::tempdir().unwrap();
        let hub = TestHub::start_config(config(dir.path(), &host)).await;
        let mut a = client(&hub).await;
        a.send(&ClientMsg::EqOpen {
            instance: "band".into(),
            path: ON_TRACK.into(),
            area: None,
        })
        .await;
        let refused = state(&mut a, ON_TRACK).await;
        assert_eq!(refused.0, EqState::Closed);
        assert_eq!(refused.3.as_deref(), Some("unknown"));
        let mut missing = hand2();
        missing.anchor = Anchor::Track {
            name: "Nobody #".into(),
        };
        a.send(&ClientMsg::EqList { binding: missing }).await;
        let (items, error) = listed(&mut a).await;
        assert!(items.is_empty());
        let error = error.expect("why");
        assert!(error.starts_with("not found"), "{error}");
        // A track without plug-ins lists none.
        let mut plain = hand2();
        plain.anchor = Anchor::Track {
            name: "Hand1 #".into(),
        };
        a.send(&ClientMsg::EqList { binding: plain }).await;
        assert_eq!(listed(&mut a).await, (Vec::new(), None));
        assert!(sim_records(dir.path()).is_empty(), "no window touched");
        hub.stop().await;
        host.stop();
    });
}

#[test]
fn an_editor_already_open_in_live_is_refused_and_left_open() {
    let _serial = serial();
    runtime().block_on(async {
        let host = Host::start("band");
        let dir = tempfile::tempdir().unwrap();
        let hub = TestHub::start_config(config(dir.path(), &host)).await;
        let mut a = client(&hub).await;
        a.send(&ClientMsg::EqList { binding: hand2() }).await;
        listed(&mut a).await;
        // Opened on the PC (a failed guard and a hub's restart leave one
        // open too): the hub has no window of it, so it never takes it and
        // never closes it (a close without its window skips the guard).
        a.set("band", ON_TRACK, "is_editor_open", json!(true)).await;
        assert_eq!(
            open_refused(&mut a, ON_TRACK).await.as_deref(),
            Some(reason::OPEN_ON_PC)
        );
        editor_open(&mut a, ON_TRACK, true).await;
        assert!(
            sim_records(dir.path()).is_empty(),
            "no window taken: {:?}",
            sim_records(dir.path())
        );
        // Closed on the PC, it opens again.
        a.set("band", ON_TRACK, "is_editor_open", json!(false))
            .await;
        open(&mut a, ON_TRACK).await;
        editor_open(&mut a, ON_TRACK, true).await;
        hub.stop().await;
        host.stop();
    });
}

#[test]
fn a_device_renamed_or_moved_since_its_list_is_refused() {
    let _serial = serial();
    runtime().block_on(async {
        let mut host = Host::start("band");
        let dir = tempfile::tempdir().unwrap();
        let hub = TestHub::start_config(config(dir.path(), &host)).await;
        let mut a = client(&hub).await;
        a.send(&ClientMsg::EqList { binding: hand2() }).await;
        listed(&mut a).await;
        // Renamed in Live since the list: not the device the page listed.
        a.set("band", IN_CHAIN, "name", json!("Air EQ")).await;
        assert_eq!(
            open_refused(&mut a, IN_CHAIN).await.as_deref(),
            Some(reason::MOVED)
        );
        // The track above deleted: the listed path names no device now.
        assert!(host.delete_track(0) > 0, "Hand1 # deleted");
        assert_eq!(
            open_refused(&mut a, ON_TRACK).await.as_deref(),
            Some(reason::MOVED)
        );
        // Live is left alone: neither editor opened, no window taken.
        editor_open(&mut a, MOVED_ON_TRACK, false).await;
        editor_open(&mut a, MOVED_IN_CHAIN, false).await;
        assert!(
            sim_records(dir.path()).is_empty(),
            "no window taken: {:?}",
            sim_records(dir.path())
        );
        hub.stop().await;
        host.stop();
    });
}

#[test]
fn another_pro_q_closes_the_first_and_a_closed_socket_closes_its_own() {
    let _serial = serial();
    runtime().block_on(async {
        let host = Host::start("band");
        let dir = tempfile::tempdir().unwrap();
        let hub = TestHub::start_config(config(dir.path(), &host)).await;
        let mut a = client(&hub).await;
        let mut watcher = client(&hub).await;
        a.send(&ClientMsg::EqList { binding: hand2() }).await;
        listed(&mut a).await;
        assert_eq!(open(&mut a, ON_TRACK).await, 1);
        // The other one: the first closes (switch), then the second opens.
        a.send(&ClientMsg::EqOpen {
            instance: "band".into(),
            path: IN_CHAIN.into(),
            area: None,
        })
        .await;
        let first = state(&mut a, ON_TRACK).await;
        assert_eq!(
            (first.0, first.3.as_deref()),
            (EqState::Closed, Some("switch"))
        );
        let opening = state(&mut a, IN_CHAIN).await;
        assert_eq!(opening.0, EqState::Opening);
        let second = state(&mut a, IN_CHAIN).await;
        assert_eq!((second.0, second.1), (EqState::Open, Some(2)));
        editor_open(&mut watcher, ON_TRACK, false).await;
        editor_open(&mut watcher, IN_CHAIN, true).await;
        // Its page goes away: the hub closes it.
        a.close().await;
        editor_open(&mut watcher, IN_CHAIN, false).await;
        // The watcher's locks: none at its attach, then held, then none.
        let mut seen = false;
        for _ in 0..10 {
            let held = locks(&mut watcher).await;
            if held.is_empty() && seen {
                break;
            }
            seen |= !held.is_empty();
        }
        assert!(seen);
        let closed = |records: &[Value]| -> Vec<Value> {
            records
                .iter()
                .filter(|r| r["ev"] == "eq" && r["what"] == "closed")
                .cloned()
                .collect()
        };
        let records = hub
            .events_until(WAIT, |records| closed(records).len() == 2)
            .await;
        let closed = closed(&records);
        assert_eq!(closed[0]["why"], "switch");
        assert_eq!(closed[1]["why"], "detach");
        hub.stop().await;
        host.stop();
    });
}

/// Opens Hand2 #'s Pro-Q 4 on the track, deletes the track above it (the
/// held path now names Hand3 #'s first device: none), then leaves the
/// screen; with `several`, the rack's Pro-Q 4 has its editor open in Live
/// too (opened there by hand). Live's two editors afterwards (on the track,
/// in the chain, at their new paths) and the hub's `eq` records.
async fn close_after_a_move(several: bool) -> (Value, Value, Vec<Value>) {
    let mut host = Host::start("band");
    let dir = tempfile::tempdir().unwrap();
    let hub = TestHub::start_config(config(dir.path(), &host)).await;
    let mut a = client(&hub).await;
    a.send(&ClientMsg::EqList { binding: hand2() }).await;
    listed(&mut a).await;
    open(&mut a, ON_TRACK).await;
    if several {
        a.set("band", IN_CHAIN, "is_editor_open", json!(true)).await;
    }
    assert!(host.delete_track(0) > 0, "Hand1 # deleted");
    a.send(&ClientMsg::EqClose).await;
    // The closed state comes once the whole close sequence ran.
    let closed = state(&mut a, ON_TRACK).await;
    assert_eq!(
        (closed.0, closed.3.as_deref()),
        (EqState::Closed, Some("exit"))
    );
    let records = hub
        .events_until(WAIT, |records| {
            eq_whats(records).contains(&"closed".to_string())
        })
        .await;
    let on_track = a.get("band", MOVED_ON_TRACK, "is_editor_open").await;
    let in_chain = a.get("band", MOVED_IN_CHAIN, "is_editor_open").await;
    hub.stop().await;
    host.stop();
    let eq = records.into_iter().filter(|r| r["ev"] == "eq").collect();
    (on_track, in_chain, eq)
}

/// The `eq` record of `what`, if any.
fn eq_record<'a>(records: &'a [Value], what: &str) -> Option<&'a Value> {
    records.iter().find(|r| r["what"] == what)
}

#[test]
fn a_moved_editor_is_closed_where_it_moved() {
    let _serial = serial();
    runtime().block_on(async {
        let (on_track, in_chain, records) = close_after_a_move(false).await;
        assert_eq!((on_track, in_chain), (json!(false), json!(false)));
        assert!(eq_record(&records, "problem").is_none(), "{records:?}");
    });
}

#[test]
fn a_moved_editor_is_closed_and_another_open_one_left_alone() {
    let _serial = serial();
    runtime().block_on(async {
        // The held path names no device; the editor is the same object
        // where it moved, and the one opened by hand is not the hub's.
        let (on_track, in_chain, records) = close_after_a_move(true).await;
        assert_eq!((on_track, in_chain), (json!(false), json!(true)));
        assert!(eq_record(&records, "problem").is_none(), "{records:?}");
    });
}

/// The `eq` records once a close ended (its `closed` record logged).
async fn closed_records(hub: &TestHub) -> Vec<Value> {
    let records = hub
        .events_until(WAIT, |records| {
            eq_whats(records).contains(&"closed".to_string())
        })
        .await;
    records.into_iter().filter(|r| r["ev"] == "eq").collect()
}

#[test]
fn a_deleted_editors_close_leaves_live_alone_and_tells_its_holder_nothing_is_open() {
    let _serial = serial();
    runtime().block_on(async {
        let mut host = Host::start("band");
        let dir = tempfile::tempdir().unwrap();
        let hub = TestHub::start_config(config(dir.path(), &host)).await;
        let mut a = client(&hub).await;
        a.send(&ClientMsg::EqList { binding: hand2() }).await;
        listed(&mut a).await;
        open(&mut a, ON_TRACK).await;
        // Its own track deleted: Live closed its editor with it, and the
        // script answers the ref's turn-off `StaleRef`. Nothing of the
        // hub's is open in Live, so Live is left alone and the page hears
        // its own close (never "left open": nothing is there to close).
        assert!(host.delete_track(1) > 0, "Hand2 # deleted");
        a.send(&ClientMsg::EqClose).await;
        let closed = state(&mut a, ON_TRACK).await;
        assert_eq!(
            (closed.0, closed.3.as_deref()),
            (EqState::Closed, Some(reason::EXIT))
        );
        let eq = closed_records(&hub).await;
        assert!(eq_record(&eq, "problem").is_none(), "{eq:?}");
        let none_open = eq_record(&eq, "none_open").expect("a none_open record");
        let why = none_open["why"].as_str().unwrap_or("");
        assert!(why.starts_with("the editor's device was deleted"), "{why}");
        hub.stop().await;
        host.stop();
    });
}

/// A set whose second and third tracks hold a Pro-Q 4 each (two engineers'
/// editors on neighbouring tracks), its first track none.
fn neighbours(dir: &Path) -> std::path::PathBuf {
    let pro_q = json!({"template": "plugin", "name": "Pro-Q 4", "product": "Pro-Q 4"});
    let set = json!({"name": "Neighbours", "tracks": [
        {"name": "Lead #"},
        {"name": "Kick #", "devices": [pro_q.clone()]},
        {"name": "Snare #", "devices": [pro_q]},
    ]});
    let site = dir.join("neighbours.json");
    std::fs::write(&site, set.to_string()).unwrap();
    site
}

/// The band's track `name` as a strip binds it.
fn track(name: &str) -> Binding {
    Binding {
        instance: "band".into(),
        anchor: Anchor::Track { name: name.into() },
        path: None,
    }
}

#[test]
fn a_close_turns_off_its_own_moved_editor_never_the_one_now_at_its_path() {
    let _serial = serial();
    runtime().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let mut host = Host::start_site("band", &neighbours(dir.path()), 0, 0.0);
        let hub = TestHub::start_config(config(dir.path(), &host)).await;
        let (kick, snare) = ("live_set tracks 1 devices 0", "live_set tracks 2 devices 0");
        // B holds the Kick's editor; the Snare's is open on the PC by hand.
        let mut b = client(&hub).await;
        b.send(&ClientMsg::EqList {
            binding: track("Kick #"),
        })
        .await;
        assert_eq!(listed(&mut b).await.0.len(), 1);
        open(&mut b, kick).await;
        b.set("band", snare, "is_editor_open", json!(true)).await;
        // The first track deleted: B's held path names the Snare's editor
        // now.
        assert!(host.delete_track(0) > 0, "Lead # deleted");
        b.send(&ClientMsg::EqClose).await;
        let closed = state(&mut b, kick).await;
        assert_eq!(
            (closed.0, closed.3.as_deref()),
            (EqState::Closed, Some(reason::EXIT))
        );
        // B's own editor (the Kick's, track 0 now) is off; the Snare's
        // stays open.
        assert_eq!(
            b.get("band", "live_set tracks 0 devices 0", "is_editor_open")
                .await,
            json!(false),
            "B's editor"
        );
        assert_eq!(
            b.get("band", "live_set tracks 1 devices 0", "is_editor_open")
                .await,
            json!(true),
            "the Snare's editor"
        );
        let eq = closed_records(&hub).await;
        assert!(eq_record(&eq, "problem").is_none(), "{eq:?}");
        hub.stop().await;
        host.stop();
    });
}

#[test]
fn a_deleted_editors_close_never_turns_off_the_editor_now_at_its_path() {
    let _serial = serial();
    runtime().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let mut host = Host::start_site("band", &neighbours(dir.path()), 0, 0.0);
        let hub = TestHub::start_config(config(dir.path(), &host)).await;
        let (kick, snare) = ("live_set tracks 1 devices 0", "live_set tracks 2 devices 0");
        let mut a = client(&hub).await;
        a.send(&ClientMsg::EqList {
            binding: track("Kick #"),
        })
        .await;
        assert_eq!(listed(&mut a).await.0.len(), 1);
        open(&mut a, kick).await;
        // The Snare's editor opened on the PC by hand.
        a.set("band", snare, "is_editor_open", json!(true)).await;
        // The Kick's track deleted with A's editor (Live closed it): A's
        // held path names the Snare's open editor now. Its ref answers
        // `StaleRef`, and the close never looks at the held path (its
        // device would close without its guard).
        assert!(host.delete_track(1) > 0, "Kick # deleted");
        a.send(&ClientMsg::EqClose).await;
        let closed = state(&mut a, kick).await;
        assert_eq!(
            (closed.0, closed.3.as_deref()),
            (EqState::Closed, Some(reason::EXIT))
        );
        assert_eq!(
            a.get("band", kick, "is_editor_open").await,
            json!(true),
            "the Snare's editor, at the held path now, stays open"
        );
        let eq = closed_records(&hub).await;
        assert!(eq_record(&eq, "problem").is_none(), "{eq:?}");
        assert!(eq_record(&eq, "none_open").is_some(), "{eq:?}");
        hub.stop().await;
        host.stop();
    });
}

#[test]
fn a_path_whose_device_changed_shows_no_picture_of_the_device_before() {
    let _serial = serial();
    runtime().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let mut host = Host::start_site("band", &neighbours(dir.path()), 0, 0.0);
        let hub = TestHub::start_config(config(dir.path(), &host)).await;
        let kick = "live_set tracks 1 devices 0";
        let picture = "/api/eq/picture?instance=band&path=live_set%20tracks%201%20devices%200";
        let mut a = client(&hub).await;
        a.send(&ClientMsg::EqList {
            binding: track("Kick #"),
        })
        .await;
        assert_eq!(listed(&mut a).await.0.len(), 1);
        let session = open(&mut a, kick).await;
        let frame = a.frame(WAIT).await.expect("a frame");
        assert_eq!(frame_parts(&frame).unwrap().0.session, session);
        a.send(&ClientMsg::EqClose).await;
        assert_eq!(state(&mut a, kick).await.0, EqState::Closed);
        assert_eq!(hub.get(picture).await.0, 200, "the Kick's last picture");
        // The first track deleted: both Pro-Q 4s keep their default name,
        // and the Kick's path names the Snare's device now. Its list must
        // not show the Kick's picture on the Snare's card.
        assert!(host.delete_track(0) > 0, "Lead # deleted");
        a.send(&ClientMsg::EqList {
            binding: track("Snare #"),
        })
        .await;
        let (items, error) = listed(&mut a).await;
        assert_eq!(error, None);
        let seen: Vec<(&str, &str, bool)> = items
            .iter()
            .map(|i| (i.path.as_str(), i.name.as_str(), i.picture))
            .collect();
        assert_eq!(seen, [(kick, "Pro-Q 4", false)]);
        assert_eq!(hub.get(picture).await.0, 404, "no Kick's picture there");
        hub.stop().await;
        host.stop();
    });
}

#[test]
fn a_resting_finger_goes_again_until_its_page_falls_silent() {
    let _serial = serial();
    runtime().block_on(async {
        let host = Host::start("band");
        let dir = tempfile::tempdir().unwrap();
        let hub = TestHub::start_config(config(dir.path(), &host)).await;
        let mut a = client(&hub).await;
        a.send(&ClientMsg::EqList { binding: hand2() }).await;
        listed(&mut a).await;
        open(&mut a, ON_TRACK).await;
        input(&mut a, Touch::Down, 100.0, 100.0, 1).await;
        // The page pings (heard) for 2.4 s: the contact rests, sent again.
        let started = Instant::now();
        let mut last_ping = Instant::now();
        for n in 1..=8 {
            a.send(&ClientMsg::Ping {
                n,
                t: 1_000.0,
                rtt: None,
                rtt_n: None,
            })
            .await;
            last_ping = Instant::now();
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
        let records = sim_records(dir.path());
        let ops: Vec<_> = records.iter().map(op).collect();
        let resends = ops
            .iter()
            .filter(|o| **o == step("touch", "update", 100, 100))
            .count();
        // Windows ends an injected contact that gets no frame for 100 ms:
        // the window worker injects a resting one again every 50 ms.
        assert!(resends >= 30, "{ops:?}");
        assert!(!ops.iter().any(|o| o.1 == "cancel"), "{ops:?}");
        let times: Vec<f64> = records
            .iter()
            .filter(|r| r["op"] == "touch")
            .map(|r| r["t"].as_f64().expect("a touch's time"))
            .collect();
        // Wall-clock times of a whole hub: a loaded runner (two host tests
        // at once, the coverage build, the encoder's JPEGs) may hold the
        // worker up once. The strict 100 ms bound is the explicit-clock
        // unit tests' (`plugwin::tests`).
        let gaps: Vec<f64> = times.windows(2).map(|pair| pair[1] - pair[0]).collect();
        let late = gaps.iter().filter(|gap| **gap >= 100.0).count();
        let largest = gaps.iter().copied().fold(0.0, f64::max);
        assert!(
            late <= 1 && largest < 150.0,
            "{late} gaps of 100 ms or more, the largest {largest} ms: {gaps:?}"
        );
        // Silent for 2 s: the contact ends where it rested.
        let ops = sim_until(dir.path(), &[step("touch", "cancel", 100, 100)]).await;
        assert!(
            last_ping.elapsed() >= Duration::from_millis(2000),
            "{:?} after the start: {ops:?}",
            started.elapsed()
        );
        hub.events_until(WAIT, |records| {
            eq_whats(records).contains(&"silent".to_string())
        })
        .await;
        // The stop hands the window back (the editor stays open in Live).
        hub.stop().await;
        sim_until(dir.path(), &[step("release", "", -1, -1)]).await;
        host.stop();
    });
}

/// Opens `path` for `client` with a page's picture `area` (PR G): its
/// session and the picture's size.
async fn open_with(client: &mut Client, path: &str, area: Area) -> (u32, (u32, u32)) {
    client
        .send(&ClientMsg::EqOpen {
            instance: "band".into(),
            path: path.into(),
            area: Some(area),
        })
        .await;
    let opening = state(client, path).await;
    assert_eq!(opening.0, EqState::Opening, "{opening:?}");
    let open = state(client, path).await;
    assert_eq!(open.0, EqState::Open, "{open:?}");
    (open.1.expect("a session"), open.2.expect("a size"))
}

/// The sim's records as op and the size asked or the point.
fn sized_ops(dir: &Path) -> Vec<(String, String, i64, i64)> {
    sim_records(dir)
        .iter()
        .map(|r| {
            let (o, phase, x, y) = op(r);
            let w = r["w"].as_i64().unwrap_or(x);
            let h = r["h"].as_i64().unwrap_or(y);
            (o, phase, w, h)
        })
        .collect()
}

#[test]
fn an_open_with_an_upright_area_gets_its_aspect_and_its_close_puts_its_size_back_first() {
    let _serial = serial();
    runtime().block_on(async {
        let host = Host::start("band");
        let dir = tempfile::tempdir().unwrap();
        let hub = TestHub::start_config(config(dir.path(), &host)).await;
        let mut a = client(&hub).await;
        a.send(&ClientMsg::EqList { binding: hand2() }).await;
        listed(&mut a).await;
        // An upright phone's area (CSS px): the editor gets its aspect at
        // Pro-Q's pixel count, within the room, before the open answers.
        let area = Area { w: 390.0, h: 796.0 };
        let (session, size) = open_with(&mut a, ON_TRACK, area).await;
        assert_eq!(size, (667, 1361));
        let aspect = f64::from(size.0) / f64::from(size.1);
        assert!((aspect - area.w / area.h).abs() < 0.002, "{aspect}");
        // Its frames are the new picture.
        let frame = a.frame(WAIT).await.expect("a frame");
        assert_eq!(frame_parts(&frame).unwrap().0.session, session);
        // A finger past the old height lands.
        input(&mut a, Touch::Down, 300.0, 1200.0, 1).await;
        input(&mut a, Touch::Up, 300.0, 1200.0, 2).await;
        // The phone turned: a new area, resized again.
        a.send(&ClientMsg::EqArea { w: 844.0, h: 346.0 }).await;
        let resized = |records: &[Value]| {
            records
                .iter()
                .filter(|r| r["ev"] == "eq" && r["what"] == "resize")
                .count()
        };
        hub.events_until(WAIT, |records| resized(records) == 2)
            .await;
        // Leaving: the editor's own size first, then the guard's tap.
        a.send(&ClientMsg::EqClose).await;
        let closed = state(&mut a, ON_TRACK).await;
        assert_eq!(
            (closed.0, closed.3.as_deref()),
            (EqState::Closed, Some("exit"))
        );
        editor_open(&mut a, ON_TRACK, false).await;
        let ops = sized_ops(dir.path());
        let want = [
            step("take", "", -1, -1),
            // Press-and-hold off once taken, on again after the guard's
            // tap (#71 PR O).
            step("press_and_hold", "", -1, -1),
            step("resize", "", 667, 1361),
            step("touch", "down", 300, 1200),
            step("touch", "up", 300, 1200),
            step("resize", "", 1632, 669),
            step("resize", "", 1349, 809),
            step("resize", "", 1349, 809),
            step("touch", "down", 546, 15),
            step("touch", "up", 546, 15),
            step("press_and_hold", "", -1, -1),
            step("release", "", -1, -1),
        ];
        let rest: Vec<_> = ops.into_iter().filter(|o| o.1 != "update").collect();
        assert_eq!(rest, want);
        // The records: the open's resize before its `opened`, the turn's
        // after.
        let want: Vec<String> = [
            "take", "open", "resize", "opened", "touch", "touch", "resize", "close", "closed",
        ]
        .map(String::from)
        .to_vec();
        let records = hub
            .events_until(WAIT, |records| in_order(&eq_whats(records), &want))
            .await;
        let resizes: Vec<(Value, Value, Value)> = records
            .iter()
            .filter(|r| r["ev"] == "eq" && r["what"] == "resize")
            .map(|r| (r["w"].clone(), r["h"].clone(), r["ok"].clone()))
            .collect();
        assert_eq!(
            resizes,
            [
                (json!(667), json!(1361), json!(true)),
                (json!(1632), json!(669), json!(true)),
            ]
        );
        hub.stop().await;
        host.stop();
    });
}

/// What a page saw on its socket, in order (#71 PR I): a ping it sent, a
/// frame of a session, a pong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Seen {
    Ping(u32),
    Frame(u32),
    Pong(u32),
}

/// How often the watching page pings (its watchdog's rate while visible).
const PING_EVERY: Duration = Duration::from_millis(100);

/// The page's ack of the frame `seq` of `session` (#71 PR I), as the page
/// writes it.
async fn ack(client: &mut Client, session: u32, seq: u32) {
    client
        .send_text(&json!({"type": "eq_frame_ack", "session": session, "seq": seq}).to_string())
        .await;
}

/// Reads `client` for `span`: a ping every [`PING_EVERY`] (numbered on from
/// `pings`), each frame acked at once when `acks`; what it saw, each with its
/// time since the start.
async fn watch(
    client: &mut Client,
    span: Duration,
    acks: bool,
    pings: &mut u32,
) -> Vec<(Duration, Seen)> {
    client.clear();
    let started = Instant::now();
    let end = started + span;
    let mut next_ping = started;
    let mut seen = Vec::new();
    while Instant::now() < end {
        if Instant::now() >= next_ping {
            *pings += 1;
            client
                .send(&ClientMsg::Ping {
                    n: *pings,
                    t: 1_000.0,
                    rtt: None,
                    rtt_n: None,
                })
                .await;
            seen.push((started.elapsed(), Seen::Ping(*pings)));
            next_ping += PING_EVERY;
        }
        let left = next_ping.min(end).saturating_duration_since(Instant::now());
        match client.next_any(left).await {
            Some(Incoming::Binary(bytes)) => {
                let (head, _) = frame_parts(&bytes).expect("a frame's header");
                seen.push((started.elapsed(), Seen::Frame(head.session)));
                if acks {
                    ack(client, head.session, head.seq).await;
                }
            }
            Some(Incoming::Text(ServerMsg::Pong { n, .. })) => {
                seen.push((started.elapsed(), Seen::Pong(n)));
            }
            Some(Incoming::Text(_)) | None => {}
        }
    }
    seen
}

/// The times the frames of `session` came at, and how many others came.
fn frame_times(seen: &[(Duration, Seen)], session: u32) -> (Vec<Duration>, usize) {
    let mine = seen
        .iter()
        .filter(|(_, s)| *s == Seen::Frame(session))
        .map(|(at, _)| *at)
        .collect();
    let others = seen
        .iter()
        .filter(|(_, s)| matches!(s, Seen::Frame(of) if *of != session))
        .count();
    (mine, others)
}

/// The gaps between consecutive times.
fn gaps(times: &[Duration]) -> Vec<Duration> {
    times.windows(2).map(|pair| pair[1] - pair[0]).collect()
}

/// Every pong in the order of its ping, and at most one frame between its
/// ping going and it coming back (a pong of a ping sent before `seen` began
/// is checked for its order only).
fn pongs_kept_up(seen: &[(Duration, Seen)]) {
    let mut last = 0;
    let mut pongs = 0;
    for (at, (_, s)) in seen.iter().enumerate() {
        let Seen::Pong(n) = *s else {
            continue;
        };
        assert!(n > last, "pong {n} after pong {last}: {seen:?}");
        last = n;
        pongs += 1;
        let Some(sent) = seen.iter().position(|(_, s)| *s == Seen::Ping(n)) else {
            continue;
        };
        let frames = seen[sent..at]
            .iter()
            .filter(|(_, s)| matches!(s, Seen::Frame(_)))
            .count();
        assert!(frames <= 1, "{frames} frames before pong {n}: {seen:?}");
    }
    assert!(pongs >= 10, "the pongs came: {seen:?}");
}

#[test]
fn a_frame_waits_for_the_pages_ack_of_the_one_before_or_a_second_and_pongs_never_wait_behind_more_than_one()
 {
    let _serial = serial();
    runtime().block_on(async {
        let host = Host::start("band");
        let dir = tempfile::tempdir().unwrap();
        let hub = TestHub::start_config(config(dir.path(), &host)).await;
        let mut a = client(&hub).await;
        a.send(&ClientMsg::EqList { binding: hand2() }).await;
        listed(&mut a).await;
        let session = open(&mut a, ON_TRACK).await;
        let mut pings = 0;
        // The page acks each frame: they keep coming (the sim's picture
        // changes four times a second), none held back by an ack's wait.
        // A finger rests on the editor meanwhile: an editor with no input
        // for 2 s rests at one grab a second (#215), which would hold the
        // frames' pace, not the acks.
        input(&mut a, Touch::Down, 100.0, 100.0, 1).await;
        let acked = watch(&mut a, Duration::from_secs(3), true, &mut pings).await;
        input(&mut a, Touch::Up, 100.0, 100.0, 2).await;
        let (times, others) = frame_times(&acked, session);
        assert_eq!(others, 0, "{acked:?}");
        assert!(times.len() >= 6, "frames while acked: {acked:?}");
        assert!(
            gaps(&times)
                .iter()
                .all(|gap| *gap < Duration::from_millis(900)),
            "no ack's wait ran out: {:?}",
            gaps(&times)
        );
        pongs_kept_up(&acked);
        // The page stops acking: one frame, then a second once the ack's
        // wait (1 s) ran out, never a third (the PR I review: one a second
        // went into a stalled link).
        let silent = watch(&mut a, Duration::from_millis(3500), false, &mut pings).await;
        let (times, others) = frame_times(&silent, session);
        assert_eq!(others, 0, "{silent:?}");
        assert!(
            (1..=2).contains(&times.len()),
            "two frames at most without acks: {silent:?}"
        );
        assert!(
            gaps(&times)
                .iter()
                .all(|gap| *gap >= Duration::from_millis(900)),
            "each after the ack's wait: {:?}",
            gaps(&times)
        );
        pongs_kept_up(&silent);
        a.send(&ClientMsg::EqClose).await;
        let closed = state(&mut a, ON_TRACK).await;
        assert_eq!(closed.0, EqState::Closed);
        editor_open(&mut a, ON_TRACK, false).await;
        hub.stop().await;
        host.stop();
    });
}

#[test]
fn on_a_link_slower_than_the_frames_a_pong_waits_behind_one_frame_at_most() {
    // The PR I review: on loopback no frame ever queues, so the test above
    // holds with or without the flow control. Here the page's link carries
    // two frames a second while the sim's picture changes four times a
    // second: without the flow control the hub would write every frame and
    // the pongs would queue behind a growing backlog of them.
    let _serial = serial();
    runtime().block_on(async {
        let host = Host::start("band");
        let dir = tempfile::tempdir().unwrap();
        let hub = TestHub::start_config(config(dir.path(), &host)).await;
        let link = Throttle::start(hub.addr).await;
        let mut a = Client::connect(&link.ws_url(), &hub.login).await;
        a.instance_state("band", true, None, Duration::from_secs(10))
            .await;
        a.send(&ClientMsg::EqList { binding: hand2() }).await;
        listed(&mut a).await;
        let session = open(&mut a, ON_TRACK).await;
        // One frame's size sets the link's rate.
        let frame = a.frame(WAIT).await.expect("a frame");
        let (head, _) = frame_parts(&frame).unwrap();
        ack(&mut a, head.session, head.seq).await;
        link.rate(2 * frame.len() as u64);
        let mut pings = 0;
        // A finger rests on the editor: it never rests at one grab a
        // second (#215), so the picture outruns the link throughout.
        input(&mut a, Touch::Down, 100.0, 100.0, 1).await;
        let seen = watch(&mut a, Duration::from_secs(4), true, &mut pings).await;
        input(&mut a, Touch::Up, 100.0, 100.0, 2).await;
        let (times, others) = frame_times(&seen, session);
        assert_eq!(others, 0, "{seen:?}");
        assert!(
            times.len() >= 4,
            "the frames went on at the link's pace: {seen:?}"
        );
        pongs_kept_up(&seen);
        link.rate(0);
        a.send(&ClientMsg::EqClose).await;
        let closed = state(&mut a, ON_TRACK).await;
        assert_eq!(closed.0, EqState::Closed);
        hub.stop().await;
        host.stop();
    });
}

/// The client's next `eq_undo` answer (#71 PR P2a): its session, input
/// number and result.
async fn undone(client: &mut Client) -> (u32, u32, String) {
    client
        .wait(WAIT, |m| match m {
            ServerMsg::EqUndo { session, n, result } => Some((*session, *n, result.clone())),
            _ => None,
        })
        .await
}

/// The `eq` records of `what`.
fn eq_records_of<'a>(records: &'a [Value], what: &str) -> Vec<&'a Value> {
    records
        .iter()
        .filter(|r| r["ev"] == "eq" && r["what"] == what)
        .collect()
}

#[test]
fn pro_qs_own_undo_is_read_at_the_open_and_tapped_for_its_page_alone() {
    // #71 PR P2a: the hub's sim keeps Pro-Q's undo history from the start.
    let _serial = serial();
    runtime().block_on(async {
        let host = Host::start("band");
        let dir = tempfile::tempdir().unwrap();
        let hub = TestHub::start_config(config(dir.path(), &host)).await;
        let mut a = client(&hub).await;
        let mut b = client(&hub).await;
        a.send(&ClientMsg::EqList { binding: hand2() }).await;
        listed(&mut a).await;
        // A page with no editor: refused, nothing reaches the window.
        b.send(&ClientMsg::EqUndo { n: 1 }).await;
        assert_eq!(undone(&mut b).await, (0, 1, reason::NO_EDITOR.to_string()));
        let session = open(&mut a, ON_TRACK).await;
        // The ↶ read once the editor is open (never tapped): grey, nothing
        // to undo in a fresh Pro-Q.
        let records = hub
            .events_until(WAIT, |records| {
                !eq_records_of(records, "undo_read").is_empty()
            })
            .await;
        let read = eq_records_of(&records, "undo_read");
        assert_eq!(
            (
                read[0]["session"].clone(),
                read[0]["state"].clone(),
                read[0]["w"].clone(),
                read[0]["h"].clone()
            ),
            (json!(session), json!("grey"), json!(1349), json!(809))
        );
        a.send(&ClientMsg::EqUndo { n: 1 }).await;
        assert_eq!(undone(&mut a).await, (session, 1, "nothing".to_string()));
        assert!(
            sim_records(dir.path()).iter().all(|r| r["op"] != "touch"),
            "no tap"
        );
        // A drag is a change in Pro-Q: its ↶ lights, and the undo taps it.
        input(&mut a, Touch::Down, 400.0, 300.0, 2).await;
        input(&mut a, Touch::Move, 440.0, 300.0, 3).await;
        input(&mut a, Touch::Up, 440.0, 300.0, 4).await;
        sim_until(
            dir.path(),
            &[
                step("touch", "down", 400, 300),
                step("touch", "up", 440, 300),
            ],
        )
        .await;
        a.send(&ClientMsg::EqUndo { n: 5 }).await;
        assert_eq!(undone(&mut a).await, (session, 5, "done".to_string()));
        sim_until(
            dir.path(),
            &[
                step("touch", "up", 440, 300),
                step("touch", "down", 570, 18),
                step("touch", "up", 570, 18),
                step("undo", "", -1, -1),
            ],
        )
        .await;
        let undo = sim_records(dir.path())
            .into_iter()
            .find(|r| r["op"] == "undo")
            .expect("Pro-Q's undo");
        assert_eq!(undo["left"], 0, "the drag undone");
        // The other page heard nothing of it.
        assert_eq!(
            b.gets(Duration::from_millis(200), |m| {
                matches!(m, ServerMsg::EqUndo { .. }).then_some(())
            })
            .await,
            None
        );
        // A down on a picture from before the undo (it shows input 4, not
        // the undo's 5) is stale: it never reaches the editor.
        a.send(&ClientMsg::EqInput {
            touch: Touch::Down,
            x: 100.0,
            y: 100.0,
            n: 6,
            seen: Some(4),
        })
        .await;
        let records = hub
            .events_until(WAIT, |records| !eq_records_of(records, "stale").is_empty())
            .await;
        let stale = eq_records_of(&records, "stale");
        assert_eq!(
            (stale[0]["n"].clone(), stale[0]["seen"].clone()),
            (json!(6), json!(4))
        );
        assert!(
            sim_records(dir.path())
                .iter()
                .all(|r| !(r["op"] == "touch" && r["x"] == 100)),
            "never on the editor"
        );
        // The records: each undo's result, the tap's point and the
        // picture's size; one read of the ↶, at the open.
        let undos: Vec<(Value, Value, Value, Value, Value, Value)> =
            eq_records_of(&records, "undo")
                .iter()
                .map(|r| {
                    (
                        r["session"].clone(),
                        r["n"].clone(),
                        r["result"].clone(),
                        r["x"].clone(),
                        r["y"].clone(),
                        r["w"].clone(),
                    )
                })
                .collect();
        assert_eq!(
            undos,
            [
                (
                    json!(0),
                    json!(1),
                    json!(reason::NO_EDITOR),
                    Value::Null,
                    Value::Null,
                    Value::Null
                ),
                (
                    json!(session),
                    json!(1),
                    json!("nothing"),
                    Value::Null,
                    Value::Null,
                    json!(1349)
                ),
                (
                    json!(session),
                    json!(5),
                    json!("done"),
                    json!(570),
                    json!(18),
                    json!(1349)
                ),
            ]
        );
        assert_eq!(eq_records_of(&records, "undo_read").len(), 1);
        hub.stop().await;
        host.stop();
    });
}
