//! Tests of the task of a mixer that is no Live, against one that the
//! shared crate serves: what the hub is told, and what comes of its writes.

use std::net::SocketAddr;
use std::time::Duration;

use fohmixer_desk::serve::{Desk, Job, No};
use fohmixer_desk::{attend, output, strip};
use fohmixer_proto::layout::Anchor;
use tokio::sync::mpsc::UnboundedReceiver;
use wstack_mixer::{Reason, Strip, Value as Known, What};

use super::*;
use crate::config::SilenceCfg;
use crate::live::LiveValue;
use crate::live::client::LiveError;
use crate::voice::mutes::{Seen as Shut, is_set, look, mutes_of, seen, set as mute_all};

const KEY: &str = "a-key-of-the-tests-of-the-hub";
const VOX: &str = "live_set strips[name=strip:vox]";
/// A level the test's mixer refuses.
const TOO_MUCH: f64 = 5.0;
/// A level it never says a word about.
const NO_WORD: f64 = 4.0;
/// A level it takes its time for.
const SLOW: f64 = 3.0;

fn strips() -> Vec<Strip> {
    vec![strip("strip:vox", "Vox"), output("stream", "Stream")]
}

/// A mixer with these strips that does what it is asked for.
async fn desk() -> (Desk, SocketAddr) {
    let (desk, mut jobs) = Desk::new("Test mixer", "1.2.3");
    desk.list("evening", strips()).unwrap();
    tokio::spawn(async move {
        let mut held = Vec::new();
        while let Some(job) = jobs.recv().await {
            let Job::Step(step) = job else { continue };
            let asks = |level: f64| {
                let is = |w: &Write| matches!(w.what, What::Fader(Level::Db(db)) if db == level);
                step.writes.iter().any(is)
            };
            if asks(NO_WORD) {
                held.push(step);
                continue;
            }
            if asks(SLOW) {
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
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
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(attend(desk.clone(), KEY, axum::Router::new(), listener));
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
    let (taps, _) = Taps::new(["mbc".to_string()]);
    let has = Has {
        book: Arc::default(),
        taps,
        windows: None,
        plays: None,
    };
    let (live, task) = spawn("mbc", &address, KEY, has, events).unwrap();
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

    /// A mixer that did not answer ends the connection, and it comes again.
    async fn back(&mut self) {
        assert!(matches!(self.next().await, LiveEvent::Closed { .. }));
        assert_eq!(self.next().await, LiveEvent::Disconnected);
        self.there().await;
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

    /// Nothing else was told until now: what the task is asked for next, and
    /// nobody waits for, is the next it tells.
    async fn nothing_but_an_answer(&mut self) {
        self.live.send("last".into(), Vec::new());
        let uuid = "last".to_string();
        let data = Vec::new();
        assert_eq!(self.next().await, LiveEvent::Result { uuid, data });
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
    let silent = LiveEvent::NotPlaying(Some("no sound card".into()));
    assert_eq!(hub.next().await, silent);
    assert!(hub.told.try_recv().is_err());
    assert_eq!(hub.ask(Vec::new()).await, Err(LiveError::Offline));

    desk.ready(Ok(()));
    let info = ConnectInfo {
        instance: "mbc".into(),
        set_name: "evening".into(),
        script_version: "1.2.3".into(),
        live_version: "Test mixer".into(),
    };
    assert_eq!(hub.next().await, LiveEvent::NotPlaying(None));
    assert_eq!(hub.next().await, LiveEvent::Connected(info.clone()));
    let LiveEvent::Strips(strips) = hub.next().await else {
        panic!("its strips come next");
    };
    let names: Vec<_> = strips.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["\"Vox\" +G:MBC"]);
    let snapshot = hub.live.snapshot();
    assert!(snapshot.online);
    assert_eq!((snapshot.info, snapshot.last_error), (info, None));
    assert!(hub.live.linked() && hub.live.is_mixer() && hub.live.smixer());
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

/// The strip as the hall's way, which `REC VOICE` shuts (#360).
fn hall() -> [SilenceCfg; 1] {
    let id = "strip:vox".to_string();
    let anchor = Anchor::Strip { id };
    [SilenceCfg { anchor, path: None }]
}

#[tokio::test]
async fn what_is_read_behind_a_write_is_what_the_write_did() {
    let (desk, address) = desk().await;
    desk.now("strip:vox", |now| now.mute = Some(Known::is(false)));
    desk.ready(Ok(()));
    let mut hub = hub(address);
    hub.there().await;
    let hall = mutes_of(&hall()).unwrap();
    for muted in [true, false, true] {
        let slots = hub.ask(mute_all(&hall, muted)).await.unwrap();
        assert_eq!(is_set(&slots, 1, muted), [Ok(())]);
        // And so it is for the next who asks.
        let slots = hub.ask(vec![command("get_prop", VOX, "mute")]).await;
        assert_eq!(slots, Ok(vec![done(json!(muted))]));
    }
    // Read before the write it is what it was.
    let both = vec![command("get_prop", VOX, "mute"), set(VOX, "mute", false)];
    let slots = hub.ask(both).await.unwrap();
    assert_eq!(slots, [done(json!(true)), done(Value::Null)]);
    // A mixer that went meanwhile says nothing of it.
    let asked = vec![
        set(&fader(), "value", volume(NO_WORD)),
        command("get_prop", VOX, "mute"),
    ];
    let slots = hub.ask(asked).await.unwrap();
    assert_eq!(
        (&slots[0]["ok"], &slots[1]["ok"]),
        (&json!(false), &json!(false))
    );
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
    let silent = LiveEvent::NotPlaying(Some("no sound card".into()));
    assert_eq!(hub.next().await, silent);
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
    assert_eq!(hub.next().await, LiveEvent::NotPlaying(None));
    assert_eq!(hub.there().await.len(), 1);
    hub.ask(vec![set(VOX, "mute", true)]).await.unwrap();
    hub.nothing_but_an_answer().await;
}

#[tokio::test]
async fn a_write_without_an_answer_is_not_done_and_the_next_one_goes_on() {
    let (desk, address) = desk().await;
    desk.ready(Ok(()));
    let mut hub = hub(address);
    hub.there().await;
    let asked = vec![
        command("get_prop", VOX, "name"),
        set(&fader(), "value", volume(NO_WORD)),
        set(VOX, "mute", true),
    ];
    let got = hub.ask(asked).await.unwrap();
    assert_eq!(got[0], done(json!("strip:vox")));
    for slot in &got[1..] {
        assert_eq!(slot["ok"], false);
        assert!(!slot["error"].as_str().unwrap().is_empty());
    }
    hub.back().await;
    let next = hub.ask(vec![set(&fader(), "value", volume(-6.0))]).await;
    assert_eq!(next, Ok(vec![done(Value::Null)]));
}

#[tokio::test]
async fn a_write_made_for_another_list_of_strips_is_not_done() {
    let (desk, address) = desk().await;
    desk.now("strip:vox", |now| now.mute = Some(Known::is(false)));
    desk.ready(Ok(()));
    let mut hub = hub(address);
    hub.there().await;
    // The first holds the second back until the strips are others.
    let (_, second, ()) = tokio::join!(
        hub.ask(vec![set(&fader(), "value", volume(NO_WORD))]),
        hub.ask(vec![set(VOX, "mute", true)]),
        async {
            tokio::time::sleep(Duration::from_millis(200)).await;
            desk.list("evening", vec![strip("strip:vox", "Lead")])
                .unwrap();
        }
    );
    assert_eq!(second.unwrap()[0]["ok"], false);
    let now = desk.state().at["strip:vox"].clone();
    assert_eq!(now.mute.unwrap().get(), Some(&false));
}

#[tokio::test]
async fn a_write_whose_caller_gave_up_is_not_sent() {
    let (desk, address) = desk().await;
    desk.now("strip:vox", |now| now.mute = Some(Known::is(false)));
    desk.ready(Ok(()));
    let mut hub = hub(address);
    hub.there().await;
    let first = hub.ask(vec![set(&fader(), "value", volume(SLOW))]);
    let gave_up = async {
        let muted = hub.ask(vec![set(VOX, "mute", true)]);
        let waited = tokio::time::timeout(Duration::from_millis(100), muted).await;
        assert!(waited.is_err(), "the first holds it back");
    };
    let (first, ()) = tokio::join!(first, gave_up);
    first.unwrap();
    hub.ask(vec![set(&fader(), "value", volume(-6.0))])
        .await
        .unwrap();
    let now = desk.state().at["strip:vox"].clone();
    assert_eq!(now.mute.unwrap().get(), Some(&false));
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
    let end = tokio::time::Instant::now() + Duration::from_secs(10);
    while !(level && loud) {
        assert!(tokio::time::Instant::now() < end, "{level} {loud}");
        assert!(desk.peaks(list, &[0.5, 0.0, 0.0, 0.0]));
        assert!(desk.loudness(list, &places));
        match tokio::time::timeout(Duration::from_millis(50), hub.told.recv()).await {
            Ok(Some(LiveEvent::Values(values))) => {
                level |= values.iter().any(|v| v.value.as_f64() > Some(0.0));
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

/// The task fed by hand: what the crate saw, and what only counts while it
/// is new.
fn fed() -> (Hub, watch::Sender<Seen>, mpsc::Sender<Live>) {
    let (taps, _) = Taps::new(["mbc".to_string()]);
    let (hub, see, frames, _) = fed_for(taps);
    (hub, see, frames)
}

type Fed = (
    Hub,
    watch::Sender<Seen>,
    mpsc::Sender<Live>,
    UnboundedReceiver<Vec<Wish>>,
);

/// The same for those who listen by `taps`, and what sound it asks for.
fn fed_for(taps: Arc<Taps>) -> Fed {
    let (wishes, wished) = mpsc::unbounded_channel();
    let (tx, told) = mpsc::unbounded_channel();
    let (live, requests, shared) = LiveHandle::without_script("mbc");
    let (going, _) = mpsc::unbounded_channel();
    let follower = Follower {
        wish: Box::new(move |wanted| {
            let _ = wishes.send(wanted);
        }),
        taps,
        tapped: Vec::new(),
        sounds: Sounds::default(),
        name: "mbc".into(),
        events: Arc::new(move |_: &str, event| {
            let _ = tx.send(event);
        }),
        shared,
        book: Arc::new(Book::default()),
        table: Table::default(),
        found: None,
        not_playing: None,
        peaks_until: None,
        going,
        windows: None,
    };
    let mut state = State {
        strips: strips(),
        ..State::default()
    };
    state.mixer.ready = true;
    state.mixer.set_up.version = 7;
    let (see, seen) = watch::channel(Seen {
        state: Some(Arc::new(state)),
        away: None,
    });
    let (frames, heard) = mpsc::channel(8);
    let (_, written) = mpsc::unbounded_channel();
    let task = tokio::spawn(follower.run(seen, heard, requests, written));
    (Hub { live, told, task }, see, frames, wished)
}

fn peaks(db: f32) -> Live {
    Live::Frame(Frame::Peaks {
        set_up: 7,
        peaks: vec![db, db, db, db],
    })
}

/// Its meter on the left, told next.
async fn level(hub: &mut Hub) -> f64 {
    let values = hub.values().await;
    assert_eq!(values.len(), 1);
    values[0].value.as_f64().unwrap()
}

#[tokio::test(start_paused = true)]
async fn its_meters_fall_when_no_peaks_come_or_their_connection_is_gone() {
    let (mut hub, _see, frames) = fed();
    hub.there().await;
    hub.ask(vec![command("add_listener", VOX, "output_meter_left")])
        .await
        .unwrap();
    frames.send(peaks(-6.0)).await.unwrap();
    assert!(level(&mut hub).await > 0.0);
    let heard = Instant::now();
    // The same again is no news, and it counts from then on.
    tokio::time::sleep(Duration::from_millis(600)).await;
    frames.send(peaks(-6.0)).await.unwrap();
    assert_eq!(level(&mut hub).await, 0.0);
    assert_eq!(heard.elapsed().as_millis() / 10, 160);

    frames.send(peaks(-6.0)).await.unwrap();
    assert!(level(&mut hub).await > 0.0);
    let heard = Instant::now();
    frames.send(Live::Lost).await.unwrap();
    assert_eq!(level(&mut hub).await, 0.0);
    assert!(heard.elapsed() < QUIET);
}

#[tokio::test]
async fn nobody_can_say_that_a_strip_whose_peaks_are_not_heard_is_silent() {
    let (mut hub, see, frames) = fed();
    see.send_modify(|now| {
        let mut state = State::clone(now.state.as_ref().unwrap());
        let open = wstack_mixer::Now {
            mute: Some(Known::is(false)),
            ..Default::default()
        };
        state.at.insert("strip:vox".into(), open);
        now.state = Some(Arc::new(state));
    });
    hub.there().await;
    let hall = mutes_of(&hall()).unwrap();
    let sounds = async |hub: &Hub| {
        let slots = hub.ask(look(&hall)).await.unwrap();
        seen(&slots, 1)[0].clone().unwrap()
    };
    let is = |sounds| Shut {
        muted: false,
        sounds,
    };
    assert_eq!(sounds(&hub).await, is(true));
    hub.ask(vec![command("add_listener", VOX, "output_meter_level")])
        .await
        .unwrap();
    frames.send(peaks(-90.0)).await.unwrap();
    while sounds(&hub).await != is(false) {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    frames.send(Live::Lost).await.unwrap();
    while sounds(&hub).await != is(true) {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    // The page's meter is down all the same.
    drop((see, frames));
}

#[tokio::test]
async fn a_loudness_of_another_list_of_strips_is_not_told() {
    let (mut hub, _see, frames) = fed();
    hub.there().await;
    let of = |set_up| {
        let short = -20.0;
        let places = vec![
            Loudness {
                short,
                voice: short
            };
            2
        ];
        Live::Frame(Frame::Loudness { set_up, places })
    };
    frames.send(of(6)).await.unwrap();
    frames.send(peaks(-6.0)).await.unwrap();
    hub.ask(Vec::new()).await.unwrap();
    frames.send(of(7)).await.unwrap();
    let LiveEvent::Loudness(heard) = hub.next().await else {
        panic!("the loudness of this list");
    };
    assert_eq!(heard.len(), 2);
    hub.nothing_but_an_answer().await;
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
    let has = Has {
        book: Arc::default(),
        taps: Taps::none(),
        windows: None,
        plays: None,
    };
    assert!(spawn("mbc", "nowhere", KEY, has, events).is_err());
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
