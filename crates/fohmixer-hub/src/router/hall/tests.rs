use std::collections::BTreeMap as Map;
use std::path::Path;
use std::time::Duration;

use fohmixer_proto::client::hub_key;
use fohmixer_proto::happening::Happening;
use fohmixer_proto::layout::Layout;
use fohmixer_proto::review::hall::HallPhase;
use tokio::sync::mpsc::UnboundedReceiver;

use super::super::tests::{attach, records};
use super::super::{RouterIo, layout_msg};
use super::*;
use crate::config::{HappeningCfg, ReviewWayCfg};
use crate::live::ConnectInfo;
use crate::live::client::{LiveEvent, Script, scripted};
use crate::review::hall_file::tests::{NAME, history, opus, record};
use crate::rules::HubState;

const PAGE: ClientId = 1;
const OTHER: ClientId = 2;

fn ok(data: Value) -> Value {
    json!({"ok": true, "data": data})
}

fn no(error: &str) -> Value {
    json!({"ok": false, "error": error})
}

fn cfg(folder: &Path, hall: Option<&str>) -> ReviewCfg {
    let way = |instance: &str, track: &str| ReviewWayCfg {
        instance: instance.into(),
        track: track.into(),
        strip: None,
    };
    ReviewCfg {
        instance: "master".into(),
        track: "Band In".into(),
        path: vec![way("master", "Band In"), way("master", "PA")],
        songs: "band".into(),
        folder: folder.to_path_buf(),
        keep_days: 365,
        max_gb: 60,
        min_free_gb: 0,
        services: Vec::new(),
        backing: None,
        hall: hall.map(str::to_string),
        hall_strip: None,
        unheard: Vec::new(),
    }
}

/// A router over the band's Live and the master's, both answered by the
/// test, with one recording of a second; the hall is quiet for 10 s.
struct Rig {
    router: Router,
    own: UnboundedReceiver<RouterMsg>,
    records: std::sync::mpsc::Receiver<Value>,
    _band: Script,
    master: Script,
    dir: tempfile::TempDir,
    /// The number of what the pages asked last.
    n: u64,
    _told: tokio::sync::watch::Receiver<Happening>,
    _heard: UnboundedReceiver<crate::review::Heard>,
}

fn rig_with(hall: Option<&str>) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("review");
    record(&folder, &opus(1_000), &history(&[]));
    let (band_live, _band) = scripted("band");
    let (master_live, master) = scripted("master");
    let (tx, own) = tokio::sync::mpsc::unbounded_channel();
    let (events, records) = crate::events::EventLog::channel(1024);
    let cfg = cfg(&folder, hall);
    let (to, _heard) = tokio::sync::mpsc::unbounded_channel();
    let (happening, _told) = tokio::sync::watch::channel(Happening::default());
    let quiet = HappeningCfg {
        speech: Vec::new(),
        music: Vec::new(),
        songs: "band".into(),
    };
    let mut router = Router::new(
        Map::from([
            ("band".to_string(), band_live),
            ("master".to_string(), master_live),
        ]),
        HubState::default(),
        dir.path().to_path_buf(),
        RouterIo { tx, events },
    )
    .with_review(cfg.clone(), to)
    .with_hall(&cfg, None)
    .with_happening(quiet, happening);
    router.happening_tick(0, 0);
    router.started -= Duration::from_secs(10);
    Rig {
        router,
        own,
        records,
        _band,
        master,
        dir,
        n: 0,
        _told,
        _heard,
    }
}

fn rig() -> Rig {
    rig_with(Some("Hall Play"))
}

fn connected() -> LiveEvent {
    LiveEvent::Connected(ConnectInfo::default())
}

fn track() -> Track {
    Track::named("Hall Play")
}

impl Rig {
    fn live(&mut self, instance: &str, event: LiveEvent) {
        self.router.handle(RouterMsg::Live {
            instance: instance.into(),
            event,
        });
    }

    /// Whether the band's Live plays, as its own value says it.
    fn band(&mut self, plays: bool) {
        let key = self.router.transport["band"].key.clone();
        self.router.on_transport(&key, &json!(plays));
    }

    fn ask(&mut self, client: ClientId, ask: HallAsk) {
        self.router
            .handle(RouterMsg::Hall(HallMsg::Ask { client, ask }));
    }

    /// Its number: every page's own, higher than all before.
    fn number(&mut self, client: ClientId) -> u64 {
        self.n += 1;
        (client << 20) + self.n
    }

    fn pause(&mut self, client: ClientId) {
        let n = self.number(client);
        self.ask(client, HallAsk::Pause { n });
    }

    fn open(&mut self, client: ClientId, at_ms: u64) {
        let open = HallAsk::Open {
            n: self.number(client),
            asked_ms: i64::MAX,
            file: NAME.into(),
            at_ms,
            play: true,
        };
        self.ask(client, open);
    }

    /// The hall's next own message, handed to the router; one that never
    /// comes fails the test.
    async fn turn(&mut self) {
        loop {
            let next = tokio::time::timeout(Duration::from_secs(10), self.own.recv());
            let msg = next.await.expect("a message in time").expect("a message");
            if let RouterMsg::Hall(_) = msg {
                self.router.handle(msg);
                return;
            }
        }
    }

    /// The master Live's next call of the hall is `commands`; answered with
    /// `slots`, and the answer taken.
    async fn answers(&mut self, commands: &[Value], slots: Vec<Value>) {
        self.next(commands).answer(slots);
        self.turn().await;
    }

    fn next(&mut self, commands: &[Value]) -> crate::live::client::Asked {
        loop {
            let asked = self.master.try_call().expect("a call");
            // The other rules' reads at a connection are not of the hall.
            if asked.commands == commands {
                return asked;
            }
            let text = json!(asked.commands).to_string();
            assert!(!text.contains("Hall Play"), "{text}");
        }
    }

    /// No call of the hall waits.
    fn no_call(&mut self) {
        while let Some(asked) = self.master.try_call() {
            let text = json!(asked.commands).to_string();
            assert!(!text.contains("Hall Play"), "{text}");
            assert!(!text.contains("stop_playing"), "{text}");
        }
    }

    /// Both Lives connected, the band stands, the track is clean.
    async fn ready() -> Self {
        let mut rig = rig();
        rig.live("band", connected());
        rig.live("master", connected());
        rig.band(false);
        let stands = vec![ok(json!(false)), ok(json!(false)), ok(json!(null)), no("e")];
        rig.answers(&track().sweep(), stands).await;
        rig
    }

    /// The page's song from half a second on is loaded and fired.
    async fn playing() -> (Self, Arc<Outbox>, Arc<Outbox>) {
        let mut rig = Self::ready().await;
        let (page, other) = (
            attach(&mut rig.router, PAGE),
            attach(&mut rig.router, OTHER),
        );
        rig.open(PAGE, 500);
        rig.turn().await;
        let path = rig.file().expect("a file");
        rig.answers(&track().load(&path), loaded()).await;
        rig.answers(&track().fire(500), fired(false)).await;
        (rig, page, other)
    }

    /// The hall's one file.
    fn file(&self) -> Option<std::path::PathBuf> {
        let mut files = std::fs::read_dir(self.dir.path().join("review/hall")).ok()?;
        files.next().map(|entry| entry.unwrap().path())
    }

    fn steps(&self) -> Vec<Value> {
        let records = records(&self.records).into_iter();
        records.filter(|r| r["ev"] == "hall").collect()
    }

    fn step(&self, step: &str) -> Vec<Value> {
        let steps = self.steps().into_iter();
        steps.filter(|r| r["step"] == step).collect()
    }
}

fn loaded() -> Vec<Value> {
    let null = || ok(json!(null));
    let off = || ok(json!(false));
    vec![null(), null(), null(), off(), off(), ok(json!(0.997))]
}

fn fired(ran: bool) -> Vec<Value> {
    vec![ok(json!(ran)), ok(json!(null)), ok(json!(null))]
}

/// What a page was told of the hall since the last look.
fn told(outbox: &Outbox) -> Vec<HallState> {
    let messages = outbox.take().unwrap().into_iter();
    messages
        .filter_map(|msg| match msg {
            ServerMsg::Hall(state) => Some(state),
            _ => None,
        })
        .collect()
}

fn why(outbox: &Outbox) -> Option<HallWhy> {
    told(outbox).last().expect("told").why
}

#[tokio::test]
async fn without_a_hall_nothing_is_told_and_nothing_asked() {
    let mut rig = rig_with(None);
    rig.live("master", connected());
    let page = attach(&mut rig.router, PAGE);
    rig.open(PAGE, 0);
    rig.router.handle(RouterMsg::Tick);
    assert_eq!(told(&page), []);
    assert_eq!(rig.router.hall_status(), None);
    rig.no_call();
}

/// The master Live may run as an account that the hub's own data is shut to;
/// the recordings' folder is open to both.
#[tokio::test]
async fn the_master_live_gets_the_file_from_the_recordings_folder() {
    let mut rig = Rig::ready().await;
    let _page = attach(&mut rig.router, PAGE);
    rig.open(PAGE, 0);
    rig.turn().await;
    let folder = rig.dir.path().join("review").join("hall");
    let mut files = std::fs::read_dir(&folder).expect("the hall's folder beside the recordings");
    let path = files.next().expect("a file").unwrap().path();
    rig.next(&track().load(&path));
    assert!(!rig.dir.path().join("hall").exists(), "in the hub's data");
}

#[tokio::test]
async fn a_hub_that_starts_ends_what_the_one_before_left_playing() {
    let dir = tempfile::tempdir().unwrap();
    let left = dir.path().join("hall");
    std::fs::create_dir(&left).unwrap();
    std::fs::write(left.join("hall-1.wav"), "x").unwrap();
    let router = super::super::tests::offline_router(dir.path()).0;
    let cfg = cfg(dir.path(), Some("Hall Play"));
    router.with_hall(&cfg, None);
    assert_eq!(std::fs::read_dir(&left).unwrap().count(), 0, "its file");

    let mut rig = rig();
    rig.live("band", connected());
    rig.no_call();
    rig.live("master", connected());
    let yes = || ok(json!(true));
    let nothing = || ok(json!(null));
    let played = vec![yes(), yes(), nothing(), nothing()];
    rig.answers(&track().sweep(), played).await;
    rig.answers(&[wire::halt()], vec![nothing()]).await;
    let steps = rig.steps();
    assert_eq!(steps.len(), 2, "{steps:?}");
    assert_eq!(
        (&steps[0]["step"], &steps[0]["clip"], &steps[0]["ran"]),
        (&json!("swept"), &json!(true), &json!(true))
    );
    assert_eq!(steps[1]["step"], "halted");
}

#[tokio::test]
async fn a_song_is_played_and_every_page_is_told() {
    let (mut rig, page, other) = Rig::playing().await;
    let mine = told(&page);
    let phases: Vec<HallPhase> = mine.iter().map(|s| s.phase).collect();
    use HallPhase::{Loading, Off, Playing};
    assert_eq!(phases, [Off, Loading, Playing, Playing]);
    let last = mine.last().unwrap();
    assert_eq!((last.mine, last.file.as_deref()), (true, Some(NAME)));
    assert!((500..900).contains(&last.at_ms), "{last:?}");
    let others = told(&other);
    let theirs = others.last().unwrap();
    assert_eq!((theirs.phase, theirs.mine), (Playing, false));
    assert_eq!(others.len(), 4);
    let status = rig.router.hall_status().unwrap();
    assert_eq!((status.phase, status.mine), (Playing, false));
    let steps: Vec<Value> = rig.steps();
    let names: Vec<&str> = steps.iter().map(|s| s["step"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        ["swept", "ask", "make", "made", "loaded", "fire", "fired"]
    );
    assert_eq!(steps[1]["ask"]["file"], NAME);
    assert_eq!(steps[3]["len_ms"], 997);
    assert_eq!(steps[4]["end_s"], 0.997);
    assert_eq!(steps[5]["at_ms"], 500);
    assert_eq!(steps[6]["ran"], false);
    // A page that comes now sees it too.
    let late = attach(&mut rig.router, 3);
    assert_eq!(told(&late)[0].phase, Playing);

    // It is looked at a second later: it does not play any more.
    rig.router.started -= Duration::from_millis(1_100);
    rig.router.handle(RouterMsg::Heard { client: PAGE });
    rig.router.handle(RouterMsg::Tick);
    let over = vec![ok(json!(true)), ok(json!(false)), ok(json!(0.997))];
    rig.answers(&track().look(), over).await;
    let last = told(&page);
    assert_eq!((last[0].phase, last[0].why), (Off, None), "the song's end");
    let swept = vec![
        ok(json!(true)),
        ok(json!(true)),
        ok(json!(null)),
        ok(json!(null)),
    ];
    rig.answers(&track().sweep(), swept).await;
    // Our fire had started the master's transport.
    rig.answers(&[wire::halt()], vec![no("e")]).await;
    assert_eq!(rig.step("halted")[0]["error"], "e");
}

#[tokio::test]
async fn a_pause_and_a_jump_are_lives_own() {
    let (mut rig, page, _other) = Rig::playing().await;
    told(&page);
    rig.pause(PAGE);
    rig.answers(&track().pause(), vec![ok(json!(null))]).await;
    assert_eq!(told(&page).last().unwrap().phase, HallPhase::Paused);
    assert_eq!(rig.step("paused").len(), 1);
    rig.ask(PAGE, HallAsk::Place { at_ms: 200 });
    rig.no_call();
    let n = rig.number(PAGE);
    rig.ask(
        PAGE,
        HallAsk::Play {
            n,
            asked_ms: i64::MAX,
        },
    );
    rig.answers(&track().fire(200), fired(true)).await;
    assert_eq!(told(&page).last().unwrap().phase, HallPhase::Playing);
    // A pause that Live refuses ends all of it.
    rig.pause(PAGE);
    rig.answers(&track().pause(), vec![no("e")]).await;
    assert_eq!(why(&page), Some(HallWhy::Refused));
}

#[tokio::test]
async fn a_page_that_says_it_is_there_keeps_the_hall() {
    let (mut rig, page, _other) = Rig::playing().await;
    rig.pause(PAGE);
    rig.answers(&track().pause(), vec![ok(json!(null))]).await;
    told(&page);
    for _ in 0..3 {
        rig.router.started -= Duration::from_millis(1_500);
        rig.router.handle(RouterMsg::Heard { client: PAGE });
        rig.router.handle(RouterMsg::Tick);
    }
    assert_eq!(told(&page), []);
    rig.router.started -= Duration::from_millis(2_100);
    rig.router.handle(RouterMsg::Tick);
    assert_eq!(told(&page)[0].phase, HallPhase::Off);
}

#[tokio::test]
async fn who_may_not_start_is_told_why_and_nobody_else() {
    let mut rig = rig();
    let (page, other) = (
        attach(&mut rig.router, PAGE),
        attach(&mut rig.router, OTHER),
    );
    rig.open(PAGE, 0);
    assert_eq!(why(&page), Some(HallWhy::BandUnknown));
    rig.band(false);
    rig.open(PAGE, 0);
    assert_eq!(why(&page), Some(HallWhy::Master));
    rig.live("master", connected());
    rig.band(true);
    rig.open(PAGE, 0);
    assert_eq!(why(&page), Some(HallWhy::Band));
    rig.band(false);
    // The hub judges the hall for less than a pause's length.
    rig.router.started += Duration::from_millis(2_100);
    rig.open(PAGE, 0);
    assert_eq!(why(&page), Some(HallWhy::Unheard));
    let refused = rig.step("refused");
    let whys: Vec<&str> = refused.iter().map(|r| r["why"].as_str().unwrap()).collect();
    assert_eq!(whys, ["band_unknown", "master", "band", "unheard"]);
    assert!(refused.iter().all(|r| r["client"] == PAGE));
    assert_eq!(told(&other).len(), 1, "its first word only");
}

#[tokio::test]
async fn each_end_stops_the_sound_and_tells_its_page_why() {
    // How it ends, and what the page is told.
    type End = fn(&mut Rig);
    let ends: [(End, HallWhy); 5] = [
        (|rig| rig.band(true), HallWhy::Band),
        (
            |rig| {
                let key = rig.router.transport["band"].key.clone();
                rig.router.transport_failed(&key, "gone");
            },
            HallWhy::BandUnknown,
        ),
        (
            |rig| rig.live("band", LiveEvent::Disconnected),
            HallWhy::BandUnknown,
        ),
        (
            |rig| {
                rig.router.started -= Duration::from_secs(2);
                rig.router.handle(RouterMsg::Tick);
            },
            HallWhy::Gone,
        ),
        (|rig| rig.open(OTHER, 0), HallWhy::Taken),
    ];
    for (end, wanted) in ends {
        let (mut rig, page, other) = Rig::playing().await;
        told(&page);
        told(&other);
        end(&mut rig);
        assert_eq!(why(&page), Some(wanted));
        assert_eq!(told(&other).last().unwrap().why, None, "{wanted:?}");
        rig.next(&track().sweep());
        if wanted != HallWhy::Taken {
            let ended = rig.step("ended");
            assert_eq!(ended[0]["client"], PAGE);
            assert_eq!(rig.router.hall_status().unwrap().phase, HallPhase::Off);
        }
    }
}

#[tokio::test]
async fn a_page_that_stays_away_leaves_a_silent_hall() {
    let (mut rig, _page, other) = Rig::playing().await;
    rig.router.handle(RouterMsg::Detach { client: OTHER });
    rig.no_call();
    let other_again = attach(&mut rig.router, OTHER);
    assert_eq!(told(&other).len(), 4, "a page that went is told no more");
    assert_eq!(told(&other_again)[0].hold, Some((PAGE << 20) + 1));
    rig.router.handle(RouterMsg::Detach { client: PAGE });
    rig.no_call();
    rig.router.started -= Duration::from_secs(2);
    rig.router.handle(RouterMsg::Tick);
    rig.next(&track().sweep());
    assert_eq!(told(&other_again)[0].phase, HallPhase::Off);
    assert_eq!(rig.step("ended")[0]["why"], "gone");
}

#[tokio::test]
async fn what_a_page_said_of_itself_goes_with_its_socket() {
    let mut rig = Rig::ready().await;
    attach(&mut rig.router, PAGE);
    let hidden = HallMsg::Seen {
        client: PAGE,
        hidden: true,
    };
    rig.router.handle(RouterMsg::Hall(hidden));
    rig.router.handle(RouterMsg::Detach { client: PAGE });
    // The next one of that number is looked at, and has to be heard.
    let page = attach(&mut rig.router, PAGE);
    rig.open(PAGE, 500);
    assert_eq!(told(&page).last().unwrap().phase, HallPhase::Loading);
    rig.router.started -= Duration::from_secs(2);
    rig.router.handle(RouterMsg::Tick);
    assert_eq!(told(&page)[0].phase, HallPhase::Off);
}

#[tokio::test]
async fn a_master_that_goes_is_swept_when_it_is_back() {
    let (mut rig, page, _other) = Rig::playing().await;
    told(&page);
    rig.live("master", LiveEvent::Disconnected);
    assert_eq!(why(&page), Some(HallWhy::Master));
    rig.no_call();
    rig.live("master", connected());
    rig.next(&track().sweep());
}

#[tokio::test]
async fn what_live_or_the_disk_refuses_ends_it_with_its_reason() {
    // No recording of that name.
    let mut rig = Rig::ready().await;
    let page = attach(&mut rig.router, PAGE);
    let none = HallAsk::Open {
        n: rig.number(PAGE),
        asked_ms: i64::MAX,
        file: "song-2026-12-27-090000000".into(),
        at_ms: 0,
        play: true,
    };
    rig.ask(PAGE, none);
    rig.turn().await;
    assert_eq!(why(&page), Some(HallWhy::File));
    let error = rig.step("made")[0]["error"].as_str().unwrap().to_string();
    assert!(error.contains("no recording"), "{error}");
    // Live takes the file and warps it all the same.
    rig.open(PAGE, 0);
    rig.turn().await;
    let path = rig.file().unwrap();
    let mut warped = loaded();
    warped[4] = ok(json!(true));
    rig.answers(&track().load(&path), warped).await;
    assert_eq!(why(&page), Some(HallWhy::Refused));
    assert_eq!(rig.step("loaded")[0]["error"], "the clip is warped");
    // A call that does not go through at all: Live is gone.
    let clean = vec![ok(json!(false)), ok(json!(false)), ok(json!(null)), no("e")];
    rig.answers(&track().sweep(), clean).await;
    rig.open(PAGE, 0);
    rig.turn().await;
    let path = rig.file().unwrap();
    drop(rig.next(&track().load(&path)));
    rig.turn().await;
    assert_eq!(why(&page), Some(HallWhy::Master));
}

#[tokio::test]
async fn a_look_that_fails_is_said_and_ends_nothing() {
    let (mut rig, page, _other) = Rig::playing().await;
    told(&page);
    rig.steps();
    rig.router.started -= Duration::from_millis(1_100);
    rig.router.handle(RouterMsg::Heard { client: PAGE });
    rig.router.handle(RouterMsg::Tick);
    rig.answers(&track().look(), vec![no("busy")]).await;
    assert_eq!(told(&page), []);
    let steps = rig.steps();
    assert_eq!(steps.len(), 1);
    assert_eq!(steps[0]["error"], "whether Live plays is not known");
}

#[tokio::test]
async fn a_track_that_is_not_there_is_said_at_the_connection() {
    let mut rig = rig();
    rig.live("master", connected());
    let missing = vec![ok(json!(false)), no("no track"), no("n"), no("n")];
    rig.answers(&track().sweep(), missing).await;
    assert_eq!(rig.step("swept")[0]["error"], "no track");
}

#[tokio::test]
async fn the_pas_strip_is_the_last_track_of_the_way_as_the_layout_shows_it() {
    let mut rig = Rig::ready().await;
    let page = attach(&mut rig.router, PAGE);
    assert_eq!(told(&page)[0].strip, None);
    let list = |names: &[&str]| -> Value { names.iter().map(|n| json!({"name": n})).collect() };
    let lists = [
        ("tracks", list(&["Band In", "Hall Play"])),
        ("return_tracks", list(&["Verb", "PA"])),
    ];
    for (prop, names) in lists {
        let key = hub_key("master", "live_set", prop, false);
        rig.router.reverb.lists.insert(key, names);
    }
    rig.router.review_lists();
    let strip = |label: &str, kind: &str, name: &str| {
        json!({"kind": "strip", "strip_kind": "standard", "label": label, "binding":
            {"instance": "master", "anchor": {"kind": kind, "name": name}}})
    };
    let layout: Layout = serde_json::from_value(json!({"schema": 2, "default_page": "p",
        "pages": [{"id": "p", "title": "P", "rail": [], "rows": [{"sections": [
            {"kind": "group", "id": "g", "title": "G", "controls": [
                strip("BAND", "track", "Band In"), strip("SPEAKERS", "return", "PA")]}]}]}]}))
    .unwrap();
    rig.router.handle(layout_msg(1, Some(&layout), None));
    let states = told(&page);
    assert_eq!(states.len(), 1, "told once");
    assert_eq!(
        states[0].strip,
        Some(StripRef {
            instance: "master".into(),
            label: "SPEAKERS".into()
        })
    );
    rig.router.handle(layout_msg(2, Some(&layout), None));
    assert_eq!(told(&page), [], "the same one is not told again");
    assert_eq!(rig.router.hall_status().unwrap().strip, states[0].strip);
    rig.router.handle(layout_msg(3, None, None));
    assert_eq!(told(&page)[0].strip, None);
}
