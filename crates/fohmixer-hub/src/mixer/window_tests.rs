use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use axum::extract::Path;
use axum::http::StatusCode;
use axum::routing::post;
use axum::{Json, Router};
use fohmixer_desk::{attend, strip};
use wstack_mixer::Strip;
use wstack_mixer::serve::Desk;

use super::*;
use crate::eq::open;
use crate::eq::walk::{Step, Walk};
use crate::listen::taps::Taps;
use crate::live::client::{Events, LiveEvent, LiveHandle};
use crate::mixer::table::Table;
use crate::mixer::{Has, spawn};

const KEY: &str = "a-key-of-the-tests-mixer-0123456789";
const VOX: &str = "live_set strips[name=strip:vox]";
/// The device whose window takes its time.
const SLOW: &str = "slow";
/// The one whose window does not open.
const BROKEN: &str = "broken";
/// The one whose window does not stay.
const GOES: &str = "goes";
/// The one that does not always answer.
const BUSY: &str = "busy";
/// The one whose window does not close when it is told to.
const HANGS: &str = "hangs";

fn device(id: &str, name: &str) -> Device {
    Device {
        id: id.into(),
        name: name.into(),
        ..Device::default()
    }
}

fn vox() -> Strip {
    Strip {
        devices: vec![
            device("trim", "Gain"),
            device("eq", "Pro-Q 4"),
            device(SLOW, "Pro-Q 4"),
            device(BROKEN, "Pro-Q 4"),
            device(GOES, "Pro-Q 4"),
        ],
        ..strip("strip:vox", "Vox")
    }
}

fn table(windows: bool) -> Table {
    let mut table = Table::with_windows(windows);
    table.see(Arc::new(State {
        strips: vec![strip("strip:first", "First"), vox()],
        ..State::default()
    }));
    table
}

/// What is found on the strip, as the page's list does it.
fn found(table: &mut Table) -> Vec<crate::eq::walk::Found> {
    let (mut walk, mut commands) = Walk::start(VOX);
    loop {
        match walk.answer(&Answers::of(table, &commands).slots) {
            Step::Read(next) => commands = next,
            Step::Done(found) => return found,
            Step::Failed(why) => panic!("{why}"),
        }
    }
}

#[test]
fn a_strips_pro_q_is_listed_and_read_before_it_opens_as_a_lives() {
    let mut table = table(true);
    let found = found(&mut table);
    let paths: Vec<&str> = found.iter().map(|found| &*found.path).collect();
    let at = |place: usize| format!("{VOX} devices {place}");
    assert_eq!(paths, [at(1), at(2), at(3), at(4)]);
    assert!(found.iter().all(|found| found.name == "Pro-Q 4"));

    let listed = crate::eq::Device {
        name: "Pro-Q 4".into(),
        id: found[1].id.clone(),
    };
    let slots = Answers::of(&mut table, &open::read(&at(2))).slots;
    let target = open::ready(&slots, &at(2), &listed).unwrap();
    let wanted = |value: Value| {
        let reference = target["$ref"].as_str().unwrap();
        Wanted::of(reference, EDITOR_OPEN, &value)
    };
    let which = Which {
        strip: "strip:vox".into(),
        device: SLOW.into(),
    };
    for opens in [true, false] {
        let which = which.clone();
        assert_eq!(wanted(json!(opens)), Some(Wanted { which, opens }));
    }
    assert_eq!(wanted(json!(1)), None);
    assert_eq!(Wanted::of(&which.reference(), NAME, &json!(true)), None);
    assert_eq!(Wanted::of("live_7", EDITOR_OPEN, &json!(true)), None);
}

#[test]
fn what_is_no_device_of_it_is_not_read() {
    let table = table(true);
    let read = |target: &str, prop: &str| read(table.state(), target, prop);
    assert_eq!(read(&format!("{VOX} devices 0"), NAME), Some(json!("Gain")));
    for (target, prop) in [
        (format!("{VOX} devices 5"), NAME),
        (format!("{VOX} devices 1"), "value"),
        (format!("{VOX} chains 1"), NAME),
        (format!("{VOX} devices"), NAME),
        ("live_set strips[name=strip:none] devices 0".into(), NAME),
        ("live_set tracks 1 devices 0".into(), NAME),
        (VOX.into(), NAME),
        ("nonsense [".into(), NAME),
    ] {
        assert_eq!(read(&target, prop), None, "{target}");
    }
}

#[test]
fn nothing_opens_at_a_mixer_on_another_computer() {
    let mut table = table(false);
    assert_eq!(found(&mut table), []);
    let reference = Which {
        strip: "strip:vox".into(),
        device: "eq".into(),
    };
    let target = json!({"$ref": reference.reference(), "class": PLUGIN});
    let open =
        json!({"target": target, "name": "set_prop", "args": {"prop": EDITOR_OPEN, "value": true}});
    let answers = Answers::of(&mut table, &[open]);
    assert_eq!(answers.window, None);
    assert_eq!(answers.slots[0]["ok"], false);
}

type Said = Arc<Mutex<Vec<(String, String)>>>;

/// The routes of a mixer's windows, and what was said to them: the route and
/// the device.
fn routes() -> (Router, Said) {
    let said = Said::default();
    let seen = Arc::clone(&said);
    let answer = move |Path(what): Path<String>, Json(which): Json<Which>| {
        seen.lock()
            .unwrap()
            .push((what.clone(), which.device.clone()));
        async move {
            assert_eq!(which.strip, "strip:vox");
            match (&*what, &*which.device) {
                ("open", SLOW) => tokio::time::sleep(Duration::from_millis(900)).await,
                ("open", BROKEN) => {
                    return (
                        StatusCode::SERVICE_UNAVAILABLE,
                        "the plug-ins are not loaded",
                    );
                }
                ("close", HANGS) => return (StatusCode::INTERNAL_SERVER_ERROR, "it hangs"),
                ("keep", BUSY) => return (StatusCode::INTERNAL_SERVER_ERROR, "not now"),
                ("keep", GOES) => return (StatusCode::GONE, "its window is not open any more"),
                _ => {}
            }
            (StatusCode::OK, "{\"handle\":1,\"process\":2}")
        }
    };
    (
        Router::new().route("/api/window/{what}", post(answer)),
        said,
    )
}

struct Hub {
    desk: Desk,
    live: LiveHandle,
    said: Said,
}

impl Hub {
    /// Asks for a window as the page's router does: none, or why not.
    async fn set(&self, device: &str, opens: bool) -> Option<String> {
        let which = Which {
            strip: "strip:vox".into(),
            device: device.into(),
        };
        let slots = self
            .live
            .call(vec![json!({
                "target": {"$ref": which.reference(), "class": PLUGIN},
                "name": "set_prop",
                "args": {"prop": EDITOR_OPEN, "value": opens},
            })])
            .await
            .unwrap();
        let why = slots[0]["error"].as_str().map(str::to_string);
        assert_eq!(slots[0]["ok"], why.is_none());
        why
    }

    fn count(&self, what: &str, device: &str) -> usize {
        let said = self.said.lock().unwrap();
        said.iter()
            .filter(|said| (&*said.0, &*said.1) == (what, device))
            .count()
    }

    async fn until(&self, what: &str, device: &str, times: usize) {
        let began = Instant::now();
        while self.count(what, device) < times {
            assert!(began.elapsed().as_secs() < 10, "{what} {device}");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// Whether it is kept from now on.
    async fn keeps(&self, device: &str) -> bool {
        // One may be on its way.
        tokio::time::sleep(Duration::from_millis(100)).await;
        let before = self.count("keep", device);
        tokio::time::sleep(Duration::from_millis(400)).await;
        self.count("keep", device) > before
    }
}

async fn hub() -> Hub {
    let (desk, _jobs) = Desk::new("Test mixer", "1.2.3");
    desk.list("evening", vec![vox()]).unwrap();
    desk.ready(Ok(()));
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address: SocketAddr = listener.local_addr().unwrap();
    let (routes, said) = routes();
    tokio::spawn(attend(desk.clone(), KEY, routes, listener));
    let address = format!("http://{address}/");
    let _ = rustls::crypto::ring::default_provider().install_default();
    let windows = Windows {
        times: (
            Duration::from_millis(300),
            Duration::from_millis(50),
            Duration::from_millis(600),
        ),
        ..Windows::new(HttpClient::new().unwrap(), &address)
    };
    let (told, mut tells) = mpsc::unbounded_channel();
    let events: Events = Arc::new(move |_: &str, event| {
        let _ = told.send(event);
    });
    let has = Has {
        book: Arc::default(),
        taps: Taps::none(),
        windows: Some(windows),
        plays: None,
    };
    let (live, _) = spawn("mbc", address.trim_end_matches('/'), KEY, has, events).unwrap();
    while !matches!(tells.recv().await, Some(LiveEvent::Strips(_))) {}
    Hub { desk, live, said }
}

#[tokio::test]
async fn a_window_is_kept_from_its_open_to_its_close() {
    let hub = hub().await;
    assert_eq!(hub.set("eq", true).await, None);
    assert_eq!(hub.count("open", "eq"), 1);
    hub.until("keep", "eq", 3).await;
    // Another one's close is not its.
    assert_eq!(hub.set(GOES, false).await, None);
    assert!(hub.keeps("eq").await);
    assert_eq!(hub.set("eq", false).await, None);
    assert_eq!(hub.count("close", "eq"), 1);
    assert!(!hub.keeps("eq").await);
}

#[tokio::test]
async fn one_that_does_not_open_says_why_and_is_not_kept() {
    let hub = hub().await;
    let why = hub.set(BROKEN, true).await.unwrap();
    assert!(why.contains("the plug-ins are not loaded"), "{why}");
    assert!(!hub.keeps(BROKEN).await);
}

#[tokio::test]
async fn an_opening_that_takes_long_is_answered_before_its_end_and_then_kept() {
    let hub = hub().await;
    let began = Instant::now();
    assert_eq!(hub.set(SLOW, true).await, None);
    let took = began.elapsed().as_millis();
    assert!((300..900).contains(&took), "{took}");
    assert_eq!(hub.count("keep", SLOW), 0);
    hub.until("keep", SLOW, 2).await;
}

#[tokio::test]
async fn one_that_does_not_close_is_left_to_the_mixer() {
    let hub = hub().await;
    assert_eq!(hub.set(HANGS, true).await, None);
    hub.until("keep", HANGS, 1).await;
    let why = hub.set(HANGS, false).await.unwrap();
    assert!(why.contains("does not close the window: it hangs"), "{why}");
    assert!(!hub.keeps(HANGS).await);
}

#[tokio::test]
async fn one_that_the_mixer_closed_is_not_kept_any_more() {
    let hub = hub().await;
    assert_eq!(hub.set(GOES, true).await, None);
    hub.until("keep", GOES, 1).await;
    assert!(!hub.keeps(GOES).await);
    assert_eq!(hub.count("keep", GOES), 1);
}

#[tokio::test]
async fn one_keep_that_fails_is_not_the_last_until_the_mixer_has_closed_it() {
    let hub = hub().await;
    let began = Instant::now();
    assert_eq!(hub.set(BUSY, true).await, None);
    hub.until("keep", BUSY, 3).await;
    while hub.keeps(BUSY).await {
        assert!(began.elapsed().as_secs() < 10);
    }
    assert!(began.elapsed().as_millis() > 600);
}

#[tokio::test]
async fn a_window_that_opens_when_nobody_waits_any_more_is_closed() {
    let hub = hub().await;
    let wait = Duration::from_millis(100);
    let gone = tokio::time::timeout(wait, hub.set(SLOW, true)).await;
    assert!(gone.is_err());
    hub.until("close", SLOW, 1).await;
    assert!(!hub.keeps(SLOW).await);
    assert_eq!(hub.count("keep", SLOW), 0);
}

#[tokio::test]
async fn a_window_stays_while_the_mixer_is_away_and_can_be_closed() {
    let hub = hub().await;
    assert_eq!(hub.set("eq", true).await, None);
    hub.desk.ready(Err("the card is gone".into()));
    let began = Instant::now();
    while hub.live.snapshot().online {
        assert!(began.elapsed().as_secs() < 10);
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(hub.keeps("eq").await);
    assert_eq!(hub.count("close", "eq"), 0, "somebody may work in it");
    assert_eq!(hub.set("eq", false).await, None);
    assert_eq!(hub.count("close", "eq"), 1);
    assert!(!hub.keeps("eq").await);
    // None opens then.
    let which = json!({"$ref": "[\"strip:vox\",\"eq\"]"});
    let open = json!({"target": which, "name": "set_prop",
        "args": {"prop": EDITOR_OPEN, "value": true}});
    let came = hub.live.call(vec![open]).await;
    assert_eq!(came, Err(crate::live::client::LiveError::Offline));
    assert_eq!(hub.count("open", "eq"), 1);
}
