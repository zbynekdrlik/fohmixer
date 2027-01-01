//! Tests of the task of a mixer that is no Live, against one that the
//! shared crate serves: what the hub is told, and what comes of its writes.

use std::net::SocketAddr;
use std::time::Duration;

use axum::serve::ListenerExt;
use tokio::sync::mpsc::UnboundedReceiver;
use wstack_mixer::serve::{Desk, Job, Keys, No};
use wstack_mixer::{Can, Kind, Muting, Range, Reason, Strip, Value as Known, What};

use super::*;
use crate::live::LiveValue;
use crate::live::client::LiveError;

const KEY: &str = "a-key-of-the-tests-of-the-hub";
const VOX: &str = "live_set strips[name=strip:vox]";
/// A level the test's mixer refuses.
const TOO_MUCH: f64 = 5.0;

fn strip(id: &str, name: &str) -> Strip {
    Strip {
        id: id.into(),
        name: name.into(),
        channels: 1,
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

fn strips() -> Vec<Strip> {
    let stream = Strip {
        kind: Kind::Output,
        can: Can::default(),
        ..strip("stream", "Stream")
    };
    vec![strip("strip:vox", "Vox"), stream]
}

/// A mixer with these strips that does what it is asked for.
async fn desk() -> (Desk, SocketAddr) {
    let (desk, mut jobs) = Desk::new("Test mixer", "1.2.3");
    desk.list("evening", strips()).unwrap();
    tokio::spawn(async move {
        while let Some(job) = jobs.recv().await {
            let Job::Step(step) = job else { continue };
            let each = step.writes.iter().map(|write| match write.what {
                What::Fader(Level::Db(db)) if db == TOO_MUCH => Err(No {
                    code: Reason::Failed,
                    message: "too much".into(),
                }),
                ref what => Ok(what.clone()),
            });
            let each = each.collect();
            step.answered(each);
        }
    });
    let keys = Keys::new(KEY.into(), None).unwrap();
    let router = desk.router(keys, &["example.org"], axum::Router::new());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let listener = listener.tap_io(|stream| stream.set_nodelay(true).unwrap());
    let service = router.into_make_service_with_connect_info::<SocketAddr>();
    tokio::spawn(axum::serve(listener, service).into_future());
    (desk, address)
}

struct Hub {
    live: LiveHandle,
    told: UnboundedReceiver<LiveEvent>,
    task: JoinHandle<()>,
}

fn hub(address: SocketAddr) -> Hub {
    let (tx, told) = mpsc::unbounded_channel();
    let events: Events = Arc::new(move |name: &str, event| {
        assert_eq!(name, "mbc");
        let _ = tx.send(event);
    });
    let address = format!("http://{address}");
    let book = Arc::new(Book::default());
    let (live, task) = spawn("mbc", &address, KEY, book, events).unwrap();
    Hub { live, told, task }
}

impl Hub {
    async fn next(&mut self) -> LiveEvent {
        let next = tokio::time::timeout(Duration::from_secs(10), self.told.recv());
        next.await
            .expect("nothing is told")
            .expect("the task ended")
    }

    /// Online, and its strips told.
    async fn there(&mut self) -> Vec<Found> {
        assert!(matches!(self.next().await, LiveEvent::Connected(_)));
        match self.next().await {
            LiveEvent::Strips(strips) => strips,
            other => panic!("{other:?}"),
        }
    }

    async fn ask(&self, commands: Vec<Value>) -> Result<Vec<Value>, LiveError> {
        self.live.call(commands).await
    }

    async fn values(&mut self) -> Vec<LiveValue> {
        match self.next().await {
            LiveEvent::Values(values) => values,
            other => panic!("{other:?}"),
        }
    }

    async fn why(&self) -> String {
        loop {
            if let Some(why) = self.live.snapshot().last_error {
                return why;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
}

fn command(name: &str, target: &str, prop: &str) -> Value {
    json!({"target": target, "name": name, "args": {"prop": prop}})
}

fn set(target: &str, prop: &str, value: impl Into<Value>) -> Value {
    json!({"target": target, "name": "set_prop",
        "args": {"prop": prop, "value": value.into()}})
}

fn fader() -> String {
    format!("{VOX} mixer_device volume")
}

fn volume(db: f64) -> f64 {
    fohmixer_proto::volume::volume_at(db)
}

#[tokio::test]
async fn it_is_connected_once_it_is_ready_and_then_its_strips_are_told() {
    let (desk, address) = desk().await;
    desk.ready(Err("no sound card".into()));
    let mut hub = hub(address);
    while !hub.why().await.contains("no sound card") {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(!hub.live.snapshot().online);
    assert!(hub.told.try_recv().is_err());
    assert_eq!(hub.ask(Vec::new()).await, Err(LiveError::Offline));

    desk.ready(Ok(()));
    let info = ConnectInfo {
        instance: "mbc".into(),
        set_name: "evening".into(),
        script_version: "1.2.3".into(),
        live_version: "Test mixer".into(),
    };
    assert_eq!(hub.next().await, LiveEvent::Connected(info.clone()));
    let LiveEvent::Strips(strips) = hub.next().await else {
        panic!("its strips come next");
    };
    let names: Vec<_> = strips.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["\"Vox\" +G:MBC"]);
    let snapshot = hub.live.snapshot();
    assert!(snapshot.online);
    assert_eq!((snapshot.info, snapshot.last_error), (info, None));
    assert!(hub.live.linked());
}

#[tokio::test]
async fn each_command_of_a_request_gets_its_answer() {
    let (desk, address) = desk().await;
    desk.ready(Ok(()));
    let mut hub = hub(address);
    hub.there().await;
    let asked = vec![
        command("get_prop", VOX, "name"),
        set(&fader(), "value", volume(-6.0)),
        set(VOX, "mute", true),
        set(&fader(), "value", volume(TOO_MUCH)),
        command("get_prop", VOX, "solo"),
        command("fire", VOX, ""),
    ];
    let got = hub.ask(asked).await.unwrap();
    // Its name to a path is its id.
    assert_eq!(got[0], done(json!("strip:vox")));
    assert_eq!(got[1..3], [done(Value::Null), done(Value::Null)]);
    let why = got[3]["error"].as_str().unwrap();
    assert!(got[3]["ok"] == false && why.ends_with("too much"), "{why}");
    assert_eq!(got[4]["ok"], false);
    assert_eq!(
        got[5]["error"],
        format!("a mixer has no fire  of {VOX}").as_str()
    );
    let now = desk.state().at["strip:vox"].clone();
    assert_eq!(now.mute.unwrap().get(), Some(&true));
    let fader = now.fader.unwrap();
    let Some(Level::Db(db)) = fader.get() else {
        panic!("{fader:?}");
    };
    assert!((db + 6.0).abs() < 0.01, "{db}");
}

#[tokio::test]
async fn what_is_listened_to_is_told_when_it_changes() {
    let (desk, address) = desk().await;
    desk.now("strip:vox", |now| now.mute = Some(Known::is(false)));
    desk.ready(Ok(()));
    let mut hub = hub(address);
    hub.there().await;
    let listened = hub.ask(vec![command("add_listener", VOX, "mute")]).await;
    let key = listened.unwrap()[0]["data"]["key"].clone();
    hub.ask(vec![set(VOX, "mute", true)]).await.unwrap();
    let told = hub.values().await;
    assert_eq!(
        (json!(told[0].key), &told[0].value),
        (key.clone(), &json!(true))
    );
    let id = key.as_str().unwrap().strip_suffix(".mute").unwrap();
    let gone = json!({"target": {"$ref": id}, "name": "remove_listener", "args": {"prop": "mute"}});
    assert_eq!(hub.ask(vec![gone]).await, Ok(vec![done(Value::Null)]));
    hub.ask(vec![set(VOX, "mute", false)]).await.unwrap();
    // A request that nobody waits for is answered by an event.
    hub.live
        .send("s1".into(), vec![command("get_prop", VOX, "mute")]);
    let data = vec![done(json!(false))];
    let uuid = "s1".to_string();
    assert_eq!(hub.next().await, LiveEvent::Result { uuid, data });
}

#[tokio::test]
async fn a_mixer_that_goes_says_why_and_forgets_its_listeners() {
    let (desk, address) = desk().await;
    desk.ready(Ok(()));
    let mut hub = hub(address);
    hub.there().await;
    hub.ask(vec![command("add_listener", VOX, "mute")])
        .await
        .unwrap();
    desk.ready(Err("no sound card".into()));
    let LiveEvent::Closed { why } = hub.next().await else {
        panic!("the reason comes first");
    };
    assert!(why.contains("no sound card"), "{why}");
    assert_eq!(hub.next().await, LiveEvent::Disconnected);
    let snapshot = hub.live.snapshot();
    assert!(!snapshot.online);
    assert_eq!(
        (snapshot.last_error, snapshot.connect_failures),
        (Some(why), 1)
    );
    desk.ready(Ok(()));
    assert_eq!(hub.there().await.len(), 1);
    hub.ask(vec![set(VOX, "mute", true)]).await.unwrap();
    assert!(hub.told.try_recv().is_err());
}

#[tokio::test]
async fn another_list_of_strips_is_told() {
    let (desk, address) = desk().await;
    desk.ready(Ok(()));
    let mut hub = hub(address);
    let first = hub.there().await;
    desk.list("evening", vec![strip("strip:vox", "Lead")])
        .unwrap();
    let LiveEvent::Strips(strips) = hub.next().await else {
        panic!("the strips come again");
    };
    assert_ne!(strips, first);
    assert_eq!(strips[0].name, "\"Lead\" +G:MBC");
}

#[tokio::test]
async fn its_peaks_and_its_loudness_are_told() {
    let (desk, address) = desk().await;
    desk.ready(Ok(()));
    let mut hub = hub(address);
    hub.there().await;
    hub.ask(vec![command("add_listener", VOX, "output_meter_left")])
        .await
        .unwrap();
    let list = desk.state().mixer.set_up.version;
    let places = [
        Loudness {
            short: -23.04,
            voice: f32::NEG_INFINITY,
        },
        Loudness {
            short: f32::NAN,
            voice: -20.0,
        },
    ];
    let (mut level, mut loud) = (false, false);
    while !(level && loud) {
        desk.peaks(list, &[0.5, 0.0]);
        desk.loudness(list, &places);
        match tokio::time::timeout(Duration::from_millis(50), hub.told.recv()).await {
            Ok(Some(LiveEvent::Values(values))) => {
                level = values.iter().any(|v| v.value.as_f64() > Some(0.0));
            }
            Ok(Some(LiveEvent::Loudness(heard))) => {
                let vox = Heard {
                    target: VOX.to_string(),
                    short: -230,
                    voice: -700,
                    after: None,
                };
                assert_eq!(heard, [vox]);
                loud = true;
            }
            Ok(other) => panic!("{other:?}"),
            Err(_) => {}
        }
    }
}

#[tokio::test]
async fn its_task_ends_with_the_last_handle() {
    let (_desk, address) = desk().await;
    let Hub {
        live,
        told: _told,
        task,
    } = hub(address);
    drop(live);
    tokio::time::timeout(Duration::from_secs(10), task)
        .await
        .expect("it runs on")
        .unwrap();
}

#[tokio::test]
async fn an_address_that_is_none_is_refused() {
    let events: Events = Arc::new(|_: &str, _| {});
    let book = Arc::new(Book::default());
    assert!(spawn("mbc", "nowhere", KEY, book, events).is_err());
}

#[test]
fn a_places_loudness_is_its_strips_first_one() {
    let two = Strip {
        loudness: vec!["before".into(), "after".into()],
        ..strip("two", "Two")
    };
    let none = Strip {
        loudness: Vec::new(),
        ..strip("none", "None")
    };
    let place = |short, voice| Loudness { short, voice };
    let places = [
        place(-20.0, -21.56),
        place(-1.0, -1.0),
        place(-30.0, f32::NAN),
    ];
    let state = State {
        strips: vec![two, none, strip("last", "Last")],
        ..State::default()
    };
    let heard = heard(&state, &places);
    let of = |strip: &str, short, voice| Heard {
        target: format!("live_set strips[name={strip}]"),
        short,
        voice,
        after: Some(short),
    };
    assert_eq!(heard, [of("two", -200, -216), of("last", -300, -700)]);
}

#[test]
fn a_loudness_is_told_behind_the_fader_and_the_mute_too() {
    let at = |fader: Option<Level>, mute: Option<bool>| Now {
        fader: fader.map(Known::is),
        mute: mute.map(Known::is),
        ..Now::default()
    };
    let down = Some(Level::Db(-6.04));
    assert_eq!(after(-200, &at(down, Some(false))), Some(-260));
    assert_eq!(after(-200, &at(down, None)), Some(-260));
    assert_eq!(after(-200, &at(Some(Level::Down), Some(false))), Some(-700));
    assert_eq!(after(-200, &at(down, Some(true))), Some(-700));
    assert_eq!(after(-200, &at(None, Some(true))), Some(-700));
    // The sound as sent has neither.
    assert_eq!(after(-200, &at(None, None)), Some(-200));
    // What the mixer does not know is not guessed.
    let unknown = Now {
        fader: Some(Known::Unknown),
        ..Now::default()
    };
    assert_eq!(after(-200, &unknown), None);
    let unknown = Now {
        mute: Some(Known::Unknown),
        ..at(down, None)
    };
    assert_eq!(after(-200, &unknown), None);
}
