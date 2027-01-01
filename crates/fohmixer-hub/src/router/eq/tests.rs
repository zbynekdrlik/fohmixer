use std::collections::BTreeMap;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use bytes::Bytes;
use fohmixer_proto::eq::Touch;
use fohmixer_proto::layout::Anchor;
use tokio::sync::mpsc;

use super::*;
use crate::config::InstanceCfg;
use crate::events::EventLog;
use crate::live::client::LiveEvent;
use crate::outbox::Outbox;
use crate::plugwin::sim::{REFUSED, Sim, SimHandle};
use crate::router::RouterIo;

const PATH: &str = "live_set tracks 1 devices 0";

fn key() -> EditorKey {
    EditorKey::new("band", PATH)
}

/// The `$ref` of the device at `key()`.
const REF: &str = "live_1";

/// `key()` as a list found it, with its device.
fn found_key() -> (EditorKey, Device) {
    let device = Device {
        name: "Pro-Q 4".to_string(),
        id: REF.to_string(),
    };
    (key(), device)
}

/// A Pro-Q 4 a walk found at `path`, in `place`, its `$ref` `id`.
fn found_at(path: &str, place: &str, id: &str) -> Found {
    Found {
        path: path.into(),
        place: place.into(),
        name: "Pro-Q 4".into(),
        id: id.into(),
    }
}

/// The `band` instance on a port nothing listens on: every call answers
/// "instance offline".
fn offline_live() -> LiveHandle {
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = free.local_addr().unwrap().port();
    drop(free);
    let (live, _task) = LiveHandle::spawn(
        &InstanceCfg {
            name: "band".into(),
            port,
            link: None,
            mixer: None,
        },
        Arc::new(|_: &str, _: LiveEvent| {}),
    );
    live
}

/// A page's finger on its editor (PR J: numbered, its down on a picture
/// that shows every input before it).
fn finger(touch: Touch, x: f64, y: f64) -> Input {
    Input {
        touch,
        x,
        y,
        n: 1,
        seen: (touch == Touch::Down).then_some(0),
    }
}

/// The header of a whole picture of `session` (PR L).
fn whole_head(session: u32) -> fohmixer_proto::eq::FrameHead {
    fohmixer_proto::eq::FrameHead {
        session,
        seq: 0,
        shown: 0,
        x: 0,
        y: 0,
        width: 1349,
        height: 809,
    }
}

/// The window worker on a sim.
fn sim_plugwin() -> (Plugwin, SimHandle) {
    let (sim, handle) = Sim::new(None);
    let plugwin = Plugwin::spawn(Box::new(sim), Arc::new(|_: PlugwinEvent| {})).unwrap();
    (plugwin, handle)
}

struct Rig {
    router: Router,
    rx: mpsc::UnboundedReceiver<RouterMsg>,
    records: Receiver<Value>,
    sim: SimHandle,
    plugwin: Plugwin,
}

/// A router over an offline `band` with the Pro-Q screen on a sim.
fn rig(dir: &std::path::Path) -> Rig {
    let (tx, rx) = mpsc::unbounded_channel();
    let (events, records) = EventLog::channel(1024);
    let (plugwin, sim) = sim_plugwin();
    let router = Router::new(
        BTreeMap::from([("band".to_string(), offline_live())]),
        crate::rules::HubState::default(),
        dir.to_path_buf(),
        RouterIo { tx, events },
    )
    .with_eq(plugwin.clone(), Arc::new(Pictures::default()));
    Rig {
        router,
        rx,
        records,
        sim,
        plugwin,
    }
}

fn attach(router: &mut Router, client: ClientId) -> Arc<Outbox> {
    let outbox = Arc::new(Outbox::new());
    router.handle(RouterMsg::Attach {
        client,
        outbox: Arc::clone(&outbox),
        peer: format!("10.0.0.{client}"),
        lan: true,
        role: fohmixer_proto::roles::Role::Engineer,
    });
    outbox
}

/// The `eq*` messages waiting in an outbox.
fn eq_msgs(outbox: &Outbox) -> Vec<ServerMsg> {
    outbox
        .take()
        .unwrap()
        .into_iter()
        .filter(|m| {
            matches!(
                m,
                ServerMsg::Eq { .. } | ServerMsg::EqList { .. } | ServerMsg::EqLocks { .. }
            )
        })
        .collect()
}

/// The `eq` records waiting: their `what`s.
fn whats(records: &Receiver<Value>) -> Vec<String> {
    records
        .try_iter()
        .filter(|r| r["ev"] == "eq")
        .map(|r| r["what"].as_str().unwrap().to_string())
        .collect()
}

/// The router's next own message `want` takes (bounded).
async fn next_of(
    rx: &mut mpsc::UnboundedReceiver<RouterMsg>,
    want: impl Fn(&RouterMsg) -> bool,
) -> RouterMsg {
    loop {
        let msg = tokio::time::timeout(Duration::from_secs(5), rx.recv())
            .await
            .expect("a message")
            .expect("the channel is open");
        if want(&msg) {
            return msg;
        }
    }
}

/// Waits (bounded) for the sim's records to satisfy `check`.
async fn sim_until(sim: &SimHandle, what: &str, check: impl Fn(&[Value]) -> bool) {
    for _ in 0..300 {
        if check(&sim.records()) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the sim never recorded {what}: {:?}", sim.records());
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

#[test]
fn a_minutes_rate_is_one_record() {
    let rate = Rate {
        grabs: 1500,
        sent: 1200,
        failed: 2,
        grab_ms: 4.5,
        encode_ms: 9.25,
        bytes: 61_000.0,
        width: 1349,
        height: 809,
        gap_ms: 61.5,
    };
    // PR I: its holder's frames on the link.
    let trips = Trips {
        n: 4,
        total_ms: 130.0,
        max_ms: 61.0,
        waited_out: 3,
    };
    assert_eq!(
        rate_fields(7, &rate, Some(&trips)),
        json!({"what": "rate", "session": 7, "grabs": 1500, "sent": 1200, "failed": 2,
               "grab_ms": 4.5, "encode_ms": 9.25, "bytes": 61_000.0,
               "width": 1349, "height": 809, "gap_ms": 61.5,
               "frame_trips": 4, "frame_rtt_ms": 32.5, "frame_rtt_max_ms": 61.0,
               "ack_waits": 3})
    );
    // No holder known (the editor closed: its close recorded the trips).
    assert_eq!(
        rate_fields(7, &rate, None),
        json!({"what": "rate", "session": 7, "grabs": 1500, "sent": 1200, "failed": 2,
               "grab_ms": 4.5, "encode_ms": 9.25, "bytes": 61_000.0,
               "width": 1349, "height": 809, "gap_ms": 61.5})
    );
    // The close's record of the trips (the PR I review).
    assert_eq!(
        frames_fields(&key(), 3, Some(7), &trips),
        Some(
            json!({"what": "frames", "instance": "band", "path": key().path,
                    "client": 3, "session": 7, "why": null,
                    "frame_trips": 4, "frame_rtt_ms": 32.5, "frame_rtt_max_ms": 61.0,
                    "ack_waits": 3})
        )
    );
    assert_eq!(frames_fields(&key(), 3, Some(7), &Trips::default()), None);
    assert_eq!(EDITOR_OPEN, "is_editor_open");
}

/// A minute's capture counts of an editor.
fn a_rate() -> Rate {
    Rate {
        grabs: 10,
        sent: 8,
        failed: 0,
        grab_ms: 3.0,
        encode_ms: 5.0,
        bytes: 30_000.0,
        width: 1349,
        height: 809,
        gap_ms: 0.0,
    }
}

/// The `rate` records waiting.
fn rates(records: &Receiver<Value>) -> Vec<Value> {
    records
        .try_iter()
        .filter(|r| r["ev"] == "eq" && r["what"] == "rate")
        .collect()
}

#[tokio::test]
async fn a_minutes_rate_takes_its_holders_frame_round_trips_since_the_last_one() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    let outbox = attach(&mut rig.router, 1);
    // Client 1 holds `key()` open as session 1 (its acts not carried out:
    // no capture, the test's frames alone reach the outbox).
    let io = rig.router.eq.as_mut().unwrap();
    io.state.listed("band", "live_set tracks 1", [found_key()]);
    let _ = io.state.open(1, &key(), 0.0);
    let _ = io.state.opened(&key(), 1, Ok((1349, 809)));
    // Its page acks a frame 30 ms after it went (#71 PR I); the next one's
    // ack never comes, so a third goes once the wait ran out.
    let t = Instant::now();
    outbox.eq_frame(whole_head(1), Bytes::from_static(b"one"));
    assert!(outbox.take_frame(t).is_some());
    outbox.frame_acked(1, 1, t + Duration::from_millis(30));
    outbox.eq_frame(whole_head(1), Bytes::from_static(b"two"));
    assert!(outbox.take_frame(t + Duration::from_millis(40)).is_some());
    outbox.eq_frame(whole_head(1), Bytes::from_static(b"three"));
    assert_eq!(outbox.take_frame(t + Duration::from_millis(1039)), None);
    assert!(outbox.take_frame(t + Duration::from_millis(1040)).is_some());
    let _ = rig.records.try_iter().count();
    rig.router.eq_worker(PlugwinEvent::Rate {
        session: 1,
        rate: a_rate(),
    });
    let got = rates(&rig.records);
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(
        (
            got[0]["session"].clone(),
            got[0]["frame_trips"].clone(),
            got[0]["frame_rtt_ms"].clone(),
            got[0]["frame_rtt_max_ms"].clone(),
            got[0]["ack_waits"].clone()
        ),
        (json!(1), json!(1), json!(30.0), json!(30.0), json!(1))
    );
    // Taken: the next minute starts from none.
    assert_eq!(outbox.take_trips(), Trips::default());
    // A session no client holds counts none.
    rig.router.eq_worker(PlugwinEvent::Rate {
        session: 9,
        rate: a_rate(),
    });
    let got = rates(&rig.records);
    assert_eq!(
        (got[0]["frame_trips"].clone(), got[0]["ack_waits"].clone()),
        (Value::Null, Value::Null)
    );
}

#[tokio::test]
async fn a_closed_editor_records_its_frames_round_trips_since_the_last_minute() {
    // The PR I review: a session's frames after its last `rate` were lost
    // at its close.
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    let outbox = attach(&mut rig.router, 1);
    outbox.take();
    let t = Instant::now();
    outbox.eq_frame(whole_head(1), Bytes::from_static(b"one"));
    assert!(outbox.take_frame(t).is_some());
    outbox.frame_acked(1, 1, t + Duration::from_millis(25));
    let _ = rig.records.try_iter().count();
    let closed = ServerMsg::Eq {
        instance: "band".into(),
        path: key().path,
        state: EqState::Closed,
        session: Some(1),
        width: None,
        height: None,
        reason: Some(reason::EXIT.into()),
        since: None,
    };
    rig.router.eq_act(Act::Tell {
        client: 1,
        msg: closed.clone(),
    });
    let frames: Vec<Value> = rig
        .records
        .try_iter()
        .filter(|r| r["ev"] == "eq" && r["what"] == "frames")
        .collect();
    assert_eq!(frames.len(), 1, "{frames:?}");
    assert_eq!(
        (
            frames[0]["session"].clone(),
            frames[0]["client"].clone(),
            frames[0]["frame_trips"].clone(),
            frames[0]["frame_rtt_ms"].clone(),
            frames[0]["ack_waits"].clone()
        ),
        (json!(1), json!(1), json!(1), json!(25.0), json!(0))
    );
    // The page hears the close.
    assert_eq!(eq_msgs(&outbox), vec![closed.clone()]);
    // Nothing measured since: no record.
    rig.router.eq_act(Act::Tell {
        client: 1,
        msg: closed,
    });
    assert_eq!(whats(&rig.records), Vec::<String>::new());
}

#[test]
fn an_opens_calls_without_an_answer_read_as_the_protocols_reasons() {
    assert_eq!(live_reason(&LiveError::Offline), reason::OFFLINE);
    assert_eq!(live_reason(&LiveError::Timeout), reason::NO_ANSWER);
    assert_eq!(
        live_reason(&LiveError::Refused("busy".into())),
        "refused: busy"
    );
    assert_eq!(
        open_failure(&Err(LiveError::Timeout)),
        Some(reason::NO_ANSWER.to_string())
    );
    assert_eq!(
        open_failure(&Ok(vec![json!({"ok": true, "data": null})])),
        None
    );
    let refused = json!({"ok": false, "error": "live error: x", "errorType": "OpError"});
    assert_eq!(
        open_failure(&Ok(vec![refused.clone()])),
        Some(json!([refused]).to_string())
    );
    assert_eq!(UNKNOWN_INSTANCE, reason::UNKNOWN_INSTANCE);
    assert_eq!(TOO_DEEP, reason::TOO_DEEP);
}

#[tokio::test]
async fn a_new_client_hears_the_locks_and_an_unlisted_open_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let Rig {
        mut router,
        records,
        ..
    } = rig(dir.path());
    let outbox = attach(&mut router, 1);
    assert_eq!(
        eq_msgs(&outbox),
        vec![ServerMsg::EqLocks { items: Vec::new() }]
    );
    router.handle(RouterMsg::EqOpen {
        client: 1,
        instance: "band".into(),
        path: PATH.into(),
        area: None,
    });
    assert_eq!(
        eq_msgs(&outbox),
        vec![crate::eq::closed_msg(&key(), reason::UNKNOWN, None)]
    );
    assert_eq!(whats(&records), vec!["refused"]);
}

#[tokio::test]
async fn a_list_answers_what_it_could_not_read() {
    let dir = tempfile::tempdir().unwrap();
    let Rig {
        mut router, mut rx, ..
    } = rig(dir.path());
    let outbox = attach(&mut router, 1);
    outbox.take();
    // The instance is offline: the walk's first read fails.
    router.handle(RouterMsg::EqList {
        client: 1,
        binding: hand2(),
    });
    let listed = next_of(&mut rx, |m| matches!(m, RouterMsg::EqListed { .. })).await;
    router.handle(listed);
    let error = |binding: Binding, why: &str| ServerMsg::EqList {
        binding,
        items: Vec::new(),
        error: Some(why.to_string()),
    };
    assert_eq!(eq_msgs(&outbox), vec![error(hand2(), "instance offline")]);
    // An instance the hub does not know, and a path that does not parse.
    let mut elsewhere = hand2();
    elsewhere.instance = "drums".into();
    router.handle(RouterMsg::EqList {
        client: 1,
        binding: elsewhere.clone(),
    });
    let mut bad = hand2();
    bad.path = Some("devices[".into());
    let why = bad.target().expect_err("a bad path").to_string();
    router.handle(RouterMsg::EqList {
        client: 1,
        binding: bad.clone(),
    });
    assert_eq!(
        eq_msgs(&outbox),
        vec![error(elsewhere, UNKNOWN_INSTANCE), error(bad, &why)]
    );
}

#[tokio::test]
async fn a_listed_editor_is_known_and_says_whether_a_picture_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let Rig {
        mut router,
        records,
        ..
    } = rig(dir.path());
    let outbox = attach(&mut router, 1);
    outbox.take();
    let inner = "live_set tracks 1 devices 1 chains 0 devices 0";
    let listed = || RouterMsg::EqListed {
        client: 1,
        binding: hand2(),
        outcome: Ok(vec![
            found_at(PATH, "on track", REF),
            found_at(inner, "Vocal FX › Main", "live_2"),
        ]),
    };
    let item = |path: &str, place: &str, picture: bool| EqItem {
        path: path.into(),
        place: place.into(),
        name: "Pro-Q 4".into(),
        picture,
    };
    let list = |inner_picture: bool| ServerMsg::EqList {
        binding: hand2(),
        items: vec![
            item(PATH, "on track", false),
            item(inner, "Vocal FX › Main", inner_picture),
        ],
        error: None,
    };
    router.handle(listed());
    assert_eq!(eq_msgs(&outbox), vec![list(false)]);
    // The chain's editor showed its picture since: the next list says so.
    router.eq.as_ref().unwrap().pictures.put(
        &EditorKey::new("band", inner),
        "live_2",
        Bytes::from_static(b"jpeg"),
    );
    router.handle(listed());
    assert_eq!(eq_msgs(&outbox), vec![list(true)]);
    // Both may be opened now (here the open fails: the instance is offline).
    router.handle(RouterMsg::EqOpen {
        client: 1,
        instance: "band".into(),
        path: inner.into(),
        area: None,
    });
    let opening = eq_msgs(&outbox);
    assert_eq!(
        opening[0],
        crate::eq::opening_msg(&EditorKey::new("band", inner))
    );
    assert!(matches!(opening[1], ServerMsg::EqLocks { .. }));
    assert_eq!(whats(&records), vec!["take", "open"]);
}

/// The `band` instance connected (again).
fn connected() -> RouterMsg {
    RouterMsg::Live {
        instance: "band".into(),
        event: LiveEvent::Connected(crate::live::ConnectInfo {
            instance: "band".into(),
            set_name: "set".into(),
            script_version: "0".into(),
            live_version: "12".into(),
        }),
    }
}

#[tokio::test]
async fn an_open_after_its_instance_connected_again_is_refused_until_listed() {
    let dir = tempfile::tempdir().unwrap();
    let Rig {
        mut router,
        records,
        ..
    } = rig(dir.path());
    let outbox = attach(&mut router, 1);
    router.handle(RouterMsg::EqListed {
        client: 1,
        binding: hand2(),
        outcome: Ok(vec![found_at(PATH, "on track", REF)]),
    });
    // The instance connects again: another set may be loaded, so the path
    // listed before may name another device.
    router.handle(connected());
    outbox.take();
    let _ = records.try_iter().count();
    router.handle(RouterMsg::EqOpen {
        client: 1,
        instance: "band".into(),
        path: PATH.into(),
        area: None,
    });
    assert_eq!(
        eq_msgs(&outbox),
        vec![crate::eq::closed_msg(&key(), reason::UNKNOWN, None)]
    );
    assert_eq!(whats(&records), vec!["refused"]);
}

#[tokio::test]
async fn a_new_list_and_a_connect_drop_the_pictures_whose_path_names_another_device() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    let _outbox = attach(&mut rig.router, 1);
    let pictures = Arc::clone(&rig.router.eq.as_ref().unwrap().pictures);
    let inner = EditorKey::new("band", "live_set tracks 1 devices 1 chains 0 devices 0");
    let drums = EditorKey::new("drums", PATH);
    let mut drums_strip = hand2();
    drums_strip.instance = "drums".into();
    let list = |binding: Binding, found: Vec<Found>| RouterMsg::EqListed {
        client: 1,
        binding,
        outcome: Ok(found),
    };
    rig.router.handle(list(
        hand2(),
        vec![
            found_at(PATH, "on track", REF),
            found_at(&inner.path, "Vocal FX › Main", "live_2"),
        ],
    ));
    rig.router.handle(list(
        drums_strip,
        vec![found_at(PATH, "on track", "live_9")],
    ));
    for (k, id) in [
        (key(), REF),
        (inner.clone(), "live_2"),
        (drums.clone(), "live_9"),
    ] {
        pictures.put(&k, id, Bytes::from_static(b"jpeg"));
    }
    assert_eq!(
        [&key(), &inner, &drums].map(|k| pictures.has(k)),
        [true, true, true]
    );
    // The track lists again without the chain's Pro-Q 4: its card's
    // picture goes; the other stays.
    rig.router
        .handle(list(hand2(), vec![found_at(PATH, "on track", REF)]));
    assert_eq!(
        [&key(), &inner, &drums].map(|k| pictures.has(k)),
        [true, false, true]
    );
    // Another Pro-Q 4 of the same name at the path now (two default-named
    // ones changed places): the device before's picture goes.
    rig.router
        .handle(list(hand2(), vec![found_at(PATH, "on track", "live_3")]));
    assert!(!pictures.has(&key()), "another device's picture");
    pictures.put(&key(), "live_3", Bytes::from_static(b"jpeg"));
    assert!(pictures.has(&key()));
    // The band instance connects again: its pictures and refs go.
    let refs = &mut rig.router.eq.as_mut().unwrap().refs;
    refs.insert(1, ("band".to_string(), json!({"$ref": "a"})));
    refs.insert(2, ("drums".to_string(), json!({"$ref": "b"})));
    rig.router.handle(connected());
    assert_eq!([&key(), &drums].map(|k| pictures.has(k)), [false, true]);
    let kept: Vec<u32> = rig
        .router
        .eq
        .as_ref()
        .unwrap()
        .refs
        .keys()
        .copied()
        .collect();
    assert_eq!(kept, [2]);
}

#[tokio::test]
async fn an_open_of_an_offline_instance_fails_and_frees_the_editor() {
    let dir = tempfile::tempdir().unwrap();
    let Rig {
        mut router,
        mut rx,
        records,
        ..
    } = rig(dir.path());
    let outbox = attach(&mut router, 1);
    let other = attach(&mut router, 2);
    router
        .eq
        .as_mut()
        .unwrap()
        .state
        .listed("band", "live_set tracks 1", [found_key()]);
    router.handle(RouterMsg::EqOpen {
        client: 1,
        instance: "band".into(),
        path: PATH.into(),
        area: None,
    });
    outbox.take();
    other.take();
    let opened = next_of(&mut rx, |m| matches!(m, RouterMsg::EqOpened { .. })).await;
    let RouterMsg::EqOpened { ref outcome, .. } = opened else {
        unreachable!()
    };
    assert_eq!(outcome, &Err("instance offline".to_string()));
    router.handle(opened);
    assert_eq!(
        eq_msgs(&outbox),
        vec![
            crate::eq::closed_msg(&key(), "instance offline", None),
            ServerMsg::EqLocks { items: Vec::new() },
        ]
    );
    assert_eq!(
        eq_msgs(&other),
        vec![ServerMsg::EqLocks { items: Vec::new() }]
    );
    assert_eq!(whats(&records), vec!["take", "open", "failed"]);
}

/// Client 1 holds `key()` open as session 1, its window taken by the
/// worker, its device's ref (`REF`) the one the list named (the router's
/// state driven directly: the instance is offline).
async fn held_open(rig: &mut Rig) -> Arc<Outbox> {
    let outbox = attach(&mut rig.router, 1);
    assert_eq!(rig.plugwin.take(1, Vec::new()).await, Ok((1349, 809)));
    let io = rig.router.eq.as_mut().unwrap();
    io.state.listed("band", "live_set tracks 1", [found_key()]);
    io.pictures.named(io.state.named());
    io.state.open(1, &key(), 0.0);
    let reference = json!({"$ref": REF, "class": "PluginDevice"});
    io.refs.insert(1, ("band".to_string(), reference));
    let acts = io.state.opened(&key(), 1, Ok((1349, 809)));
    rig.router.eq_acts(acts);
    let _ = rig.records.try_iter().count();
    outbox.take();
    outbox
}

/// Takes the frame that may go and acks it as the page does (#71 PR I);
/// whether one went.
fn take_and_ack(outbox: &Outbox) -> bool {
    let Some(frame) = outbox.take_frame(Instant::now()) else {
        return false;
    };
    let (head, _) = fohmixer_proto::eq::frame_parts(&frame).expect("a frame's header");
    outbox.frame_acked(head.session, head.seq, Instant::now());
    true
}

#[tokio::test]
async fn an_open_editors_frames_reach_its_holder_and_its_picture_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    let outbox = held_open(&mut rig).await;
    let mut frame = None;
    for _ in 0..300 {
        frame = outbox.take_frame(Instant::now());
        if frame.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let frame = frame.expect("a frame");
    let (head, jpeg) = fohmixer_proto::eq::frame_parts(&frame).unwrap();
    assert_eq!(
        head,
        fohmixer_proto::eq::FrameHead {
            seq: 1,
            ..whole_head(1)
        }
    );
    assert_eq!(jpeg[..2], [0xFF_u8, 0xD8]);
    let pictures = &rig.router.eq.as_ref().unwrap().pictures;
    assert!(pictures.has(&key()));
}

#[tokio::test]
async fn an_editors_frames_keep_no_picture_once_its_path_names_another_device() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    let outbox = held_open(&mut rig).await;
    let pictures = Arc::clone(&rig.router.eq.as_ref().unwrap().pictures);
    for _ in 0..300 {
        if pictures.has(&key()) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(pictures.has(&key()), "its picture");
    // The track lists the path for another device now (the editor's own
    // device moved away while it stays captured): its picture goes, and
    // the editor's next frames keep none there.
    rig.router.handle(RouterMsg::EqListed {
        client: 1,
        binding: hand2(),
        outcome: Ok(vec![found_at(PATH, "on track", "live_3")]),
    });
    assert!(!pictures.has(&key()));
    // The page acks each frame it gets (#71 PR I: the next one goes then).
    take_and_ack(&outbox);
    let mut frames = 0;
    for _ in 0..300 {
        if take_and_ack(&outbox) {
            frames += 1;
            if frames == 2 {
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(frames, 2, "the editor's frames go on to its holder");
    assert!(!pictures.has(&key()), "no picture of the device before");
}

#[tokio::test]
async fn a_dropped_socket_records_its_editors_frame_round_trips() {
    // The PR I re-review: a dropped socket took its outbox, and the round
    // trips of its last minute, with it.
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    let outbox = held_open(&mut rig).await;
    let mut acked = false;
    for _ in 0..300 {
        if take_and_ack(&outbox) {
            acked = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(acked, "a frame went and its page acked it");
    let _ = rig.records.try_iter().count();
    rig.router.handle(RouterMsg::Detach { client: 1 });
    let frames: Vec<Value> = rig
        .records
        .try_iter()
        .filter(|r| r["ev"] == "eq" && r["what"] == "frames")
        .collect();
    assert_eq!(frames.len(), 1, "{frames:?}");
    assert_eq!(
        (
            frames[0]["session"].clone(),
            frames[0]["client"].clone(),
            frames[0]["frame_trips"].clone()
        ),
        (json!(1), json!(1), json!(1))
    );
}

#[tokio::test]
async fn a_view_brings_the_part_in_sight_in_later_frames() {
    // PR L: the page's eq_view reaches the window worker through the
    // router, and the frames carry the part at its corner.
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    let outbox = held_open(&mut rig).await;
    let part = fohmixer_proto::eq::Part {
        crop: fohmixer_proto::eq::Crop {
            x: 96,
            y: 48,
            w: 320,
            h: 160,
        },
        picture: (1349, 809),
    };
    rig.router.handle(RouterMsg::EqView {
        client: 1,
        part: Some(part),
    });
    assert_eq!(whats(&rig.records), vec!["view"]);
    let mut corner = (0, 0);
    for _ in 0..300 {
        if let Some(frame) = outbox.take_frame(Instant::now()) {
            let (head, _) = fohmixer_proto::eq::frame_parts(&frame).expect("a frame's header");
            outbox.frame_acked(head.session, head.seq, Instant::now());
            corner = (head.x, head.y);
            if corner == (96, 48) {
                assert_eq!((head.width, head.height), (1349, 809), "the whole size");
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(corner, (96, 48), "a later frame is the part");
}

#[tokio::test]
async fn a_numbered_input_is_shown_by_a_later_frame() {
    // PR J: the router hands every input of an open editor to the window
    // worker, whose pictures then say they show it.
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    let outbox = held_open(&mut rig).await;
    rig.router.handle(RouterMsg::EqInput {
        client: 1,
        input: finger(Touch::Down, 10.0, 20.0),
    });
    rig.router.handle(RouterMsg::EqInput {
        client: 1,
        input: Input {
            touch: Touch::Up,
            x: 10.0,
            y: 20.0,
            n: 2,
            seen: None,
        },
    });
    let mut shown = 0;
    for _ in 0..300 {
        if let Some(frame) = outbox.take_frame(Instant::now()) {
            let (head, _) = fohmixer_proto::eq::frame_parts(&frame).expect("a frame's header");
            outbox.frame_acked(head.session, head.seq, Instant::now());
            shown = head.shown;
            if shown == 2 {
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(shown, 2, "a later frame shows the page's input 2");
}

#[tokio::test]
async fn a_finger_reaches_the_window_and_a_resting_one_goes_again() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    let _outbox = held_open(&mut rig).await;
    rig.router.handle(RouterMsg::EqInput {
        client: 1,
        input: finger(Touch::Down, 10.4, 20.6),
    });
    sim_until(&rig.sim, "the down", |r| {
        r.iter()
            .any(|r| r["phase"] == "down" && r["x"] == 10 && r["y"] == 21)
    })
    .await;
    assert_eq!(whats(&rig.records), vec!["touch"]);
    tokio::time::sleep(Duration::from_millis(120)).await;
    rig.router.handle(RouterMsg::Heard { client: 1 });
    rig.router.handle(RouterMsg::Tick);
    sim_until(&rig.sim, "the resend", |r| {
        r.iter()
            .any(|r| r["phase"] == "update" && r["x"] == 10 && r["y"] == 21)
    })
    .await;
    rig.router.handle(RouterMsg::EqInput {
        client: 1,
        input: finger(Touch::Up, 10.0, 21.0),
    });
    sim_until(&rig.sim, "the up", |r| r.iter().any(|r| r["phase"] == "up")).await;
}

#[tokio::test]
async fn a_closed_socket_closes_its_editor_through_the_guard() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    let _outbox = held_open(&mut rig).await;
    rig.router.handle(RouterMsg::EqInput {
        client: 1,
        input: finger(Touch::Down, 5.0, 5.0),
    });
    rig.router.handle(RouterMsg::Detach { client: 1 });
    let closed = next_of(&mut rig.rx, |m| matches!(m, RouterMsg::EqClosed { .. })).await;
    let RouterMsg::EqClosed { ref outcome, .. } = closed else {
        unreachable!()
    };
    // The guard tapped; the ref's turn-off got no answer (the instance is
    // offline), so Live is left alone (the editor may still be open).
    assert_eq!(
        outcome,
        &Shut::LeftOpen(close::ref_failed("instance offline"))
    );
    rig.router.handle(closed);
    let phases: Vec<(String, i64, i64)> = rig
        .sim
        .records()
        .iter()
        .filter(|r| r["op"] == "touch")
        // The window worker's keep-alive re-sends the resting point (50 ms).
        .filter(|r| r["phase"] != "update")
        .map(|r| {
            (
                r["phase"].as_str().unwrap().to_string(),
                r["x"].as_i64().unwrap(),
                r["y"].as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        phases,
        [
            ("down".to_string(), 5, 5),
            ("up".to_string(), 5, 5),
            ("down".to_string(), 546, 15),
            ("up".to_string(), 546, 15),
        ]
    );
    assert_eq!(
        rig.sim.records().last().unwrap()["op"],
        "release",
        "released after the guard"
    );
    assert_eq!(
        whats(&rig.records),
        vec!["touch", "close", "problem", "closed"]
    );
}

#[tokio::test]
async fn a_closes_holder_hears_left_open_only_while_the_editor_may_be_open_in_live() {
    // Nothing of the hub's open in Live any more (its device deleted, or no
    // open Pro-Q 4 found after a move): the holder hears its own close. Its
    // editor maybe still open: the holder hears so.
    for (outcome, told, what) in [
        (Shut::NoneOpen("gone".into()), reason::EXIT, "none_open"),
        (Shut::LeftOpen("busy".into()), reason::LEFT_OPEN, "problem"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut rig = rig(dir.path());
        let outbox = held_open(&mut rig).await;
        rig.router.handle(RouterMsg::EqClose { client: 1 });
        let _ = rig.records.try_iter().count();
        outbox.take();
        let why = outcome.note().map(|(_, why)| why.to_string());
        rig.router.handle(RouterMsg::EqClosed {
            key: key(),
            session: 1,
            outcome,
        });
        assert_eq!(
            eq_msgs(&outbox),
            vec![
                crate::eq::closed_msg(&key(), told, None),
                ServerMsg::EqLocks { items: Vec::new() },
            ],
            "{what}"
        );
        let records: Vec<Value> = rig.records.try_iter().filter(|r| r["ev"] == "eq").collect();
        let whats: Vec<&str> = records
            .iter()
            .map(|r| r["what"].as_str().unwrap_or(""))
            .collect();
        assert_eq!(whats, [what, "closed"]);
        assert_eq!(records[0]["why"].as_str(), why.as_deref());
        assert_eq!(records[1]["why"], reason::EXIT, "the close's own why");
    }
}

#[tokio::test]
async fn the_close_sequence_leaves_an_editor_open_when_its_guard_fails() {
    let (plugwin, sim) = sim_plugwin();
    let live = offline_live();
    let (events, _records) = EventLog::channel(64);
    // No instance: the guard taps, and nothing can close it.
    plugwin.take(1, Vec::new()).await.unwrap();
    assert_eq!(
        close_editor(None, plugwin.clone(), key(), 1, None, events.clone()).await,
        Shut::LeftOpen(UNKNOWN_INSTANCE.to_string())
    );
    // The guard cannot tap: the editor stays open (not even asked). The
    // first editor's window stays (no Live closed it): the take's diff
    // starts from it.
    let before = plugwin.list().await.unwrap();
    plugwin.take(2, before).await.unwrap();
    sim.refuse(true);
    assert_eq!(
        close_editor(
            Some(live.clone()),
            plugwin.clone(),
            key(),
            2,
            None,
            events.clone()
        )
        .await,
        Shut::LeftOpen(format!(
            "the guard failed, the editor stays open: {REFUSED}"
        ))
    );
    let released = sim
        .records()
        .iter()
        .filter(|r| r["op"] == "release")
        .count();
    assert_eq!(released, 2, "both windows handed back");
    assert_eq!(sim.windows().len(), 2, "both editors still open in Live");
    // Opens: no instance, no listed name, an offline instance (its read).
    let name = || {
        Some(Device {
            name: "Pro-Q 4".to_string(),
            id: "live_1".to_string(),
        })
    };
    assert_eq!(
        open_editor(
            None,
            plugwin.clone(),
            key(),
            name(),
            3,
            None,
            events.clone()
        )
        .await,
        Err(UNKNOWN_INSTANCE.to_string())
    );
    assert_eq!(
        open_editor(
            Some(live.clone()),
            plugwin.clone(),
            key(),
            None,
            3,
            None,
            events.clone()
        )
        .await,
        Err(reason::UNKNOWN.to_string())
    );
    assert_eq!(
        open_editor(
            Some(live.clone()),
            plugwin.clone(),
            key(),
            name(),
            3,
            None,
            events.clone()
        )
        .await,
        Err("instance offline".to_string())
    );
    assert_eq!(
        set_editor(&live, PATH, true).await,
        Err("instance offline".to_string())
    );
    assert_eq!(
        walk(live, PATH.into()).await,
        Err("instance offline".to_string())
    );
}

#[tokio::test]
async fn a_close_whose_ref_gets_no_answer_leaves_live_alone_without_a_path_check() {
    let (plugwin, _sim) = sim_plugwin();
    let (events, _records) = EventLog::channel(64);
    plugwin.take(1, Vec::new()).await.unwrap();
    // The ref's turn-off gets no answer (here the instance is offline; a
    // timeout or a refusal alike): the ref may still be good, and the set
    // may even land later, so the held path is not checked (that check
    // takes any open Pro-Q 4 there, another engineer's after a move) and
    // Live is left alone.
    let reference = Some(json!({"$ref": "live_1", "class": "PluginDevice"}));
    assert_eq!(
        close_editor(Some(offline_live()), plugwin, key(), 1, reference, events).await,
        Shut::LeftOpen(
            "the editor could not be turned off through its ref, Live is left alone: \
             instance offline"
                .to_string()
        )
    );
}

#[tokio::test]
async fn an_opened_editors_ref_is_kept_for_its_close_only() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    let _outbox = attach(&mut rig.router, 1);
    let io = rig.router.eq.as_mut().unwrap();
    io.state.listed("band", "live_set tracks 1", [found_key()]);
    io.state.open(1, &key(), 0.0);
    let reference = json!({"$ref": "live_1", "class": "PluginDevice"});
    // An answer of another session keeps none.
    rig.router.handle(RouterMsg::EqOpened {
        key: key(),
        session: 9,
        outcome: Ok((1349, 809)),
        reference: Some(reference.clone()),
        connection: 0,
        resized: None,
    });
    assert!(rig.router.eq.as_ref().unwrap().refs.is_empty());
    rig.router.handle(RouterMsg::EqOpened {
        key: key(),
        session: 1,
        outcome: Ok((1349, 809)),
        reference: Some(reference.clone()),
        connection: 0,
        resized: None,
    });
    assert_eq!(
        rig.router.eq.as_ref().unwrap().refs.get(&1),
        Some(&("band".to_string(), reference))
    );
    // Its close's end forgets it.
    rig.router.handle(RouterMsg::EqClosed {
        key: key(),
        session: 1,
        outcome: Shut::Off,
    });
    assert!(rig.router.eq.as_ref().unwrap().refs.is_empty());
}

#[tokio::test]
async fn an_open_answered_after_its_instance_connected_again_keeps_no_ref() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    let _outbox = attach(&mut rig.router, 1);
    let io = rig.router.eq.as_mut().unwrap();
    io.state.listed("band", "live_set tracks 1", [found_key()]);
    let connection = io.state.connection("band");
    io.state.open(1, &key(), 0.0);
    // The instance connects again while the open runs: the ref it read
    // names an object of the old connection's registry.
    rig.router.handle(connected());
    let reference = json!({"$ref": "live_1", "class": "PluginDevice"});
    rig.router.handle(RouterMsg::EqOpened {
        key: key(),
        session: 1,
        outcome: Ok((1349, 809)),
        reference: Some(reference.clone()),
        connection,
        resized: None,
    });
    assert!(rig.router.eq.as_ref().unwrap().refs.is_empty());
    // The same answer from the connection now keeps it.
    let now = rig.router.eq.as_ref().unwrap().state.connection("band");
    assert_eq!(now, connection + 1);
    rig.router.handle(RouterMsg::EqOpened {
        key: key(),
        session: 1,
        outcome: Ok((1349, 809)),
        reference: Some(reference.clone()),
        connection: now,
        resized: None,
    });
    assert_eq!(
        rig.router.eq.as_ref().unwrap().refs.get(&1),
        Some(&("band".to_string(), reference))
    );
}

#[tokio::test]
async fn the_workers_events_free_a_lost_editor_and_are_recorded() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    let outbox = held_open(&mut rig).await;
    rig.router.eq_worker(PlugwinEvent::Lost { session: 9 });
    assert!(eq_msgs(&outbox).is_empty(), "not a session given out");
    rig.router.eq_worker(PlugwinEvent::ContactEnded {
        session: 1,
        contact: 1,
        why: REFUSED.into(),
    });
    rig.router.eq_worker(PlugwinEvent::Rate {
        session: 1,
        rate: Rate::default(),
    });
    rig.router.eq_worker(PlugwinEvent::Lost { session: 1 });
    assert_eq!(
        eq_msgs(&outbox),
        vec![
            crate::eq::closed_msg(&key(), reason::GONE, None),
            ServerMsg::EqLocks { items: Vec::new() },
        ]
    );
    assert_eq!(whats(&rig.records), vec!["contact_ended", "rate", "lost"]);
}

#[tokio::test]
async fn the_stop_hands_the_windows_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    let _outbox = held_open(&mut rig).await;
    rig.router.eq_stop();
    sim_until(&rig.sim, "the release", |r| {
        r.iter().any(|r| r["op"] == "release")
    })
    .await;
    assert_eq!(
        rig.plugwin.list().await,
        Err(crate::plugwin::STOPPED.into())
    );
}

#[tokio::test]
async fn a_hub_without_the_screen_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let (tx, _rx) = mpsc::unbounded_channel();
    let mut router = Router::new(
        BTreeMap::new(),
        crate::rules::HubState::default(),
        dir.path().to_path_buf(),
        RouterIo {
            tx,
            events: EventLog::off(),
        },
    );
    let outbox = attach(&mut router, 1);
    assert!(eq_msgs(&outbox).is_empty(), "no locks");
    router.handle(RouterMsg::EqList {
        client: 1,
        binding: hand2(),
    });
    router.handle(RouterMsg::EqOpen {
        client: 1,
        instance: "band".into(),
        path: PATH.into(),
        area: None,
    });
    router.handle(RouterMsg::EqInput {
        client: 1,
        input: finger(Touch::Down, 1.0, 1.0),
    });
    router.handle(RouterMsg::EqClose { client: 1 });
    router.handle(RouterMsg::Tick);
    router.handle(RouterMsg::EqWorker {
        event: PlugwinEvent::Lost { session: 1 },
    });
    router.handle(RouterMsg::EqClosed {
        key: key(),
        session: 1,
        outcome: Shut::Off,
    });
    router.handle(RouterMsg::EqOpened {
        key: key(),
        session: 1,
        outcome: Ok((1, 1)),
        reference: Some(json!({"$ref": "live_1"})),
        connection: 0,
        resized: None,
    });
    router.handle(RouterMsg::EqListed {
        client: 1,
        binding: hand2(),
        outcome: Ok(Vec::new()),
    });
    // PR G: an area, a resize's answer and a size are nothing here either.
    router.handle(RouterMsg::EqArea {
        client: 1,
        area: UPRIGHT,
    });
    router.handle(RouterMsg::EqResized {
        key: key(),
        session: 1,
        resized: Some(LANDED),
    });
    router.handle(RouterMsg::EqWorker {
        event: PlugwinEvent::Sized {
            session: 1,
            width: 800,
            height: 600,
        },
    });
    assert_eq!(
        eq_msgs(&outbox),
        vec![
            ServerMsg::EqList {
                binding: hand2(),
                items: Vec::new(),
                error: Some(reason::OFF.to_string()),
            },
            crate::eq::closed_msg(&key(), reason::OFF, None),
        ]
    );
    // PR P2a: an undo is refused `off`, and a read of the worker's is
    // nothing here.
    router.handle(RouterMsg::EqUndo { client: 1, n: 1 });
    router.handle(RouterMsg::EqWorker {
        event: PlugwinEvent::UndoRead {
            session: 1,
            read: Undo::Grey,
            width: 1349,
            height: 809,
        },
    });
    assert_eq!(
        undo_msgs(&outbox),
        [ServerMsg::EqUndo {
            session: 0,
            n: 1,
            result: reason::OFF.to_string()
        }]
    );
    router.eq_stop();
}

/// An upright phone's picture area (PR G): 667 × 1361 in the sim's room.
const UPRIGHT: Area = Area { w: 392.0, h: 800.0 };

/// A resize to [`UPRIGHT`] that landed.
const LANDED: Resized = Resized {
    asked: (667, 1361),
    client: (667, 1361),
    ok: true,
    ms: 12.5,
    reverted: false,
};

/// The `eq` records waiting.
fn eq_records(records: &Receiver<Value>) -> Vec<Value> {
    records.try_iter().filter(|r| r["ev"] == "eq").collect()
}

/// A record's fields as the router gave them: without the event log's
/// stamp (`ev`, `ts`).
fn unstamped(record: &Value) -> Value {
    let mut fields = record.clone();
    if let Some(fields) = fields.as_object_mut() {
        fields.remove("ev");
        fields.remove("ts");
    }
    fields
}

/// The sim's records but a resting finger's resends: op, then the point
/// or the size asked.
fn sim_steps(sim: &SimHandle) -> Vec<(String, i64, i64)> {
    sim.records()
        .iter()
        .filter(|r| r["phase"] != "update")
        .map(|r| {
            let at = |a: &str, b: &str| r[a].as_i64().or(r[b].as_i64()).unwrap_or(-1);
            let op = match r["phase"].as_str() {
                Some(phase) => format!("{} {phase}", r["op"].as_str().unwrap()),
                None => r["op"].as_str().unwrap().to_string(),
            };
            (op, at("x", "w"), at("y", "h"))
        })
        .collect()
}

#[test]
fn a_resize_and_a_new_size_are_eq_records() {
    let resized = Resized {
        asked: (1652, 661),
        client: (1349, 809),
        ok: false,
        ms: 1000.0,
        reverted: true,
    };
    assert_eq!(
        resize_fields(&key(), 3, &resized),
        json!({"what": "resize", "instance": "band", "path": PATH, "client": null,
               "session": 3, "why": null, "w": 1652, "h": 661, "client_w": 1349,
               "client_h": 809, "ok": false, "ms": 1000.0, "reverted": true})
    );
    let landed = resize_fields(&key(), 3, &LANDED);
    assert_eq!(landed["reverted"], false);
    assert_eq!(
        sized_fields(&key(), 4, (800, 600)),
        json!({"what": "sized", "instance": "band", "path": PATH, "client": null,
               "session": 4, "why": null, "w": 800, "h": 600})
    );
}

#[tokio::test]
async fn an_open_answer_with_its_resize_records_it_before_the_opened() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    let outbox = attach(&mut rig.router, 1);
    let io = rig.router.eq.as_mut().unwrap();
    io.state.listed("band", "live_set tracks 1", [found_key()]);
    io.state.open(1, &key(), 0.0);
    let _ = rig.records.try_iter().count();
    outbox.take();
    rig.router.handle(RouterMsg::EqOpened {
        key: key(),
        session: 1,
        outcome: Ok((667, 1361)),
        reference: None,
        connection: 0,
        resized: Some(LANDED),
    });
    let records = eq_records(&rig.records);
    let whats: Vec<&str> = records
        .iter()
        .map(|r| r["what"].as_str().unwrap())
        .collect();
    assert_eq!(whats, ["resize", "opened"]);
    assert_eq!(unstamped(&records[0]), resize_fields(&key(), 1, &LANDED));
    // The page hears the resized picture's size.
    assert_eq!(
        eq_msgs(&outbox)[0],
        crate::eq::open_msg(&key(), 1, 667, 1361)
    );
}

#[tokio::test]
async fn a_changed_area_resizes_the_open_editor_and_its_close_puts_its_size_back_first() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    let _outbox = held_open(&mut rig).await;
    // Another client's area resizes nothing.
    rig.router.handle(RouterMsg::EqArea {
        client: 2,
        area: UPRIGHT,
    });
    rig.router.handle(RouterMsg::EqArea {
        client: 1,
        area: UPRIGHT,
    });
    let msg = next_of(&mut rig.rx, |m| matches!(m, RouterMsg::EqResized { .. })).await;
    let RouterMsg::EqResized {
        session, resized, ..
    } = &msg
    else {
        unreachable!()
    };
    assert_eq!(*session, 1);
    let resized = resized.expect("a resize");
    assert_eq!(
        (resized.asked, resized.client, resized.ok),
        ((667, 1361), (667, 1361), true)
    );
    rig.router.handle(msg);
    let records = eq_records(&rig.records);
    assert_eq!(records.len(), 1, "{records:?}");
    assert_eq!(records[0]["what"], "resize");
    assert_eq!(
        (records[0]["w"].clone(), records[0]["h"].clone()),
        (json!(667), json!(1361))
    );
    // Its points are of the new size: one below its old height lands.
    for touch in [Touch::Down, Touch::Up] {
        rig.router.handle(RouterMsg::EqInput {
            client: 1,
            input: finger(touch, 700.0, 1300.0),
        });
    }
    sim_until(&rig.sim, "the up", |r| r.iter().any(|r| r["phase"] == "up")).await;
    // The close: the editor's own size back (a pixel aside first, then
    // where it goes), then the guard's tap.
    rig.router.handle(RouterMsg::EqClose { client: 1 });
    let closed = next_of(&mut rig.rx, |m| matches!(m, RouterMsg::EqClosed { .. })).await;
    rig.router.handle(closed);
    let step = |op: &str, a: i64, b: i64| (op.to_string(), a, b);
    assert_eq!(
        sim_steps(&rig.sim),
        [
            step("take", -1, -1),
            // Press-and-hold off for the editor (#71 PR O).
            step("press_and_hold", -1, -1),
            step("resize", 667, 1361),
            step("touch down", 666, 1300),
            step("touch up", 666, 1300),
            step("resize", 1349, 809),
            step("resize", 1349, 809),
            step("touch down", 546, 15),
            step("touch up", 546, 15),
            // On again, then the window back.
            step("press_and_hold", -1, -1),
            step("release", -1, -1),
        ]
    );
}

#[tokio::test]
async fn a_new_area_and_a_close_reach_the_worker_in_the_routers_order() {
    // The review of PR #74 (I2): a page's new area and its close handled in
    // one go (a phone turned as the engineer left) were sent to the worker
    // by two tasks, in no set order, and a resize after the guard's tap
    // reached the window. Both go as the router handles them: the resize,
    // then the guard (the editor's own size back, its tap). This runtime
    // polls its tasks in spawn order, so the old two tasks passed here too:
    // the worker-thread test `plugwin::tests::the_handles_commands_reach_the_
    // worker_in_call_order_whatever_is_awaited_first` is the one that fails
    // on them (#74 review, round 2).
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    let _outbox = held_open(&mut rig).await;
    rig.router.handle(RouterMsg::EqArea {
        client: 1,
        area: UPRIGHT,
    });
    rig.router.handle(RouterMsg::EqClose { client: 1 });
    let closed = next_of(&mut rig.rx, |m| matches!(m, RouterMsg::EqClosed { .. })).await;
    rig.router.handle(closed);
    let step = |op: &str, a: i64, b: i64| (op.to_string(), a, b);
    assert_eq!(
        sim_steps(&rig.sim),
        [
            step("take", -1, -1),
            step("press_and_hold", -1, -1),
            step("resize", 667, 1361),
            step("resize", 1349, 809),
            step("resize", 1349, 809),
            step("touch down", 546, 15),
            step("touch up", 546, 15),
            // On again, then the window back.
            step("press_and_hold", -1, -1),
            step("release", -1, -1),
        ]
    );
}

#[tokio::test]
async fn a_picture_grabbed_at_another_size_is_recorded_and_clamps_the_points() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    let _outbox = held_open(&mut rig).await;
    rig.router.eq_worker(PlugwinEvent::Sized {
        session: 9,
        width: 800,
        height: 600,
    });
    assert!(
        eq_records(&rig.records).is_empty(),
        "not a session given out"
    );
    rig.router.eq_worker(PlugwinEvent::Sized {
        session: 1,
        width: 800,
        height: 600,
    });
    let sized: Vec<Value> = eq_records(&rig.records).iter().map(unstamped).collect();
    assert_eq!(sized, [sized_fields(&key(), 1, (800, 600))]);
    rig.router.handle(RouterMsg::EqInput {
        client: 1,
        input: finger(Touch::Down, 900.0, 700.0),
    });
    sim_until(&rig.sim, "the down", |r| {
        r.iter()
            .any(|r| r["phase"] == "down" && r["x"] == 799 && r["y"] == 599)
    })
    .await;
}

#[tokio::test]
async fn a_resize_answer_of_no_resize_records_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    let _outbox = held_open(&mut rig).await;
    rig.router.handle(RouterMsg::EqResized {
        key: key(),
        session: 1,
        resized: None,
    });
    assert!(eq_records(&rig.records).is_empty());
    // A page's area with no shape: the worker asks nothing, and says so.
    rig.router.handle(RouterMsg::EqArea {
        client: 1,
        area: Area { w: 0.0, h: 800.0 },
    });
    let msg = next_of(&mut rig.rx, |m| matches!(m, RouterMsg::EqResized { .. })).await;
    assert!(matches!(msg, RouterMsg::EqResized { resized: None, .. }));
    assert!(rig.sim.records().iter().all(|r| r["op"] != "resize"));
}

/// The `eq_undo` answers waiting in an outbox (#71 PR P2a).
fn undo_msgs(outbox: &Outbox) -> Vec<ServerMsg> {
    outbox
        .take()
        .unwrap()
        .into_iter()
        .filter(|m| matches!(m, ServerMsg::EqUndo { .. }))
        .collect()
}

#[test]
fn a_read_of_pro_qs_undo_is_an_eq_record() {
    // #71 PR P2a: the session as the worker's own `rate` record names it.
    assert_eq!(
        undo_read_fields(4, Undo::Lit(570, 18), (1349, 809)),
        json!({"what": "undo_read", "session": 4, "state": "lit", "x": 570,
               "w": 1349, "h": 809})
    );
    assert_eq!(
        undo_read_fields(5, Undo::Grey, (760, 1271)),
        json!({"what": "undo_read", "session": 5, "state": "grey", "x": null,
               "w": 760, "h": 1271})
    );
    assert_eq!(
        undo_read_fields(6, Undo::Missing, (667, 1361)),
        json!({"what": "undo_read", "session": 6, "state": "missing", "x": null,
               "w": 667, "h": 1361})
    );
}

#[tokio::test]
async fn the_workers_read_of_the_undo_is_recorded() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    let _outbox = held_open(&mut rig).await;
    rig.router.eq_worker(PlugwinEvent::UndoRead {
        session: 1,
        read: Undo::Lit(570, 18),
        width: 1349,
        height: 809,
    });
    let records: Vec<Value> = eq_records(&rig.records).iter().map(unstamped).collect();
    assert_eq!(
        records,
        [undo_read_fields(1, Undo::Lit(570, 18), (1349, 809))]
    );
    assert!(
        rig.sim.records().iter().all(|r| r["op"] != "touch"),
        "never tapped"
    );
}

#[tokio::test]
async fn an_undo_goes_to_the_worker_for_an_open_editor_only_and_answers_its_page_alone() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path());
    let outbox = held_open(&mut rig).await;
    let other = attach(&mut rig.router, 2);
    other.take();
    rig.sim.undo_history(1);
    // A page with no editor: refused at once, nothing reaches the worker.
    rig.router.handle(RouterMsg::EqUndo { client: 2, n: 1 });
    assert_eq!(
        undo_msgs(&other),
        [ServerMsg::EqUndo {
            session: 0,
            n: 1,
            result: reason::NO_EDITOR.to_string()
        }]
    );
    let refused: Vec<Value> = eq_records(&rig.records).iter().map(unstamped).collect();
    assert_eq!(
        refused,
        [Undid::refused(2, None, 0, 1, reason::NO_EDITOR).fields()]
    );
    assert!(rig.sim.records().iter().all(|r| r["op"] != "touch"));
    // The open editor's: the worker reads the ↶ lit and taps it.
    rig.router.handle(RouterMsg::EqUndo { client: 1, n: 3 });
    let msg = next_of(&mut rig.rx, |m| matches!(m, RouterMsg::EqUndone { .. })).await;
    rig.router.handle(msg);
    assert_eq!(
        undo_msgs(&outbox),
        [ServerMsg::EqUndo {
            session: 1,
            n: 3,
            result: "done".to_string()
        }]
    );
    assert!(undo_msgs(&other).is_empty(), "its page alone");
    let records: Vec<Value> = eq_records(&rig.records).iter().map(unstamped).collect();
    assert_eq!(
        records,
        [
            json!({"what": "undo", "instance": "band", "path": PATH, "client": 1,
                "session": 1, "why": null, "n": 3, "result": "done",
                "x": 570, "y": 18, "w": 1349, "h": 809})
        ]
    );
    let taps: Vec<(String, i64, i64)> = sim_steps(&rig.sim)
        .into_iter()
        .filter(|(op, ..)| op.starts_with("touch") || op == "undo")
        .collect();
    let step = |op: &str, a: i64, b: i64| (op.to_string(), a, b);
    assert_eq!(
        taps,
        [
            step("touch down", 570, 18),
            step("touch up", 570, 18),
            step("undo", -1, -1),
        ]
    );
    assert_eq!(rig.sim.undo_left(), Some(0));
    // A down on a picture from before the undo (`seen` older than its
    // number) is dropped as stale: nothing reaches the editor.
    rig.router.handle(RouterMsg::EqInput {
        client: 1,
        input: Input {
            touch: Touch::Down,
            x: 10.0,
            y: 20.0,
            n: 4,
            seen: Some(2),
        },
    });
    assert_eq!(whats(&rig.records), vec!["stale"]);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(
        rig.sim
            .records()
            .iter()
            .all(|r| !(r["op"] == "touch" && r["x"] == 10)),
        "{:?}",
        rig.sim.records()
    );
}
