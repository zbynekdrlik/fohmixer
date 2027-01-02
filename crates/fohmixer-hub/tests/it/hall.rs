//! A recording played in the hall end to end (#344) on two SimLive hosts:
//! the band's, whose transport says whether it plays, and the master's, with
//! the track that plays it (`Hall Play`) and the PA it goes to, whose fader
//! and mute stay as they are whatever happens. And the same with a mixer
//! that is no Live in the master's place (#385), with a strip that plays it.
#![cfg(unix)]

use std::net::UdpSocket;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use fohmixer_desk::{Mixer, Played, plays, strip};
use fohmixer_hub::automation::{AutomationToken, mixer_key, store};
use fohmixer_hub::config::{
    Config, HappeningCfg, HappeningStripCfg, InstanceCfg, ReviewCfg, ReviewWayCfg,
};
use fohmixer_hub::review::keep;
use fohmixer_hub::review::opus_file::{OpusFile, SILENCE};
use fohmixer_proto::client::{ClientMsg, ServerMsg};
use fohmixer_proto::review::hall::{HUSH, HallAsk, HallPhase, HallState, HallWhy};
use fohmixer_proto::review::{REVIEW_INDEX, Recording, ReviewEnd, ReviewSong};
use fohmixer_proto::roles::Role;
use serde_json::{Value, json};
use wstack_mixer::PlayEnd;

use crate::support::{Client, Host, TestHub, http, repo, runtime, serial};

const SECS_5: Duration = Duration::from_secs(5);
const SONG: &str = "song-2026-12-27-091500123";
const SONG_MS: u64 = 60_000;
const SHORT: &str = "song-2026-12-27-091600123";
const SLOT: &str = "live_set tracks 2 clip_slots 0";
const CLIP: &str = "live_set tracks 2 clip_slots 0 clip";
const PA: &str = "live_set return_tracks 1";
const PA_FADER: &str = "live_set return_tracks 1 mixer_device volume";

/// Two recordings of silence, a minute and a second long.
fn recordings(folder: &Path) {
    std::fs::create_dir(folder).unwrap();
    let mut index = String::new();
    for (file, len_ms) in [(SONG, SONG_MS), (SHORT, 1_000)] {
        let sound = std::fs::File::create(keep::path_of(folder, file, keep::SOUND)).unwrap();
        let mut opus = OpusFile::new(sound, 7, 120, "test", "Song").unwrap();
        for _ in 0..len_ms / 20 {
            opus.push(SILENCE.to_vec()).unwrap();
        }
        opus.finish().unwrap();
        let head = json!({"v": 1, "hub": "2.10.0", "started_ms": 1_798_362_900_123_u64,
            "song": {"number": 1, "name": "Song", "start": 0.0},
            "mark": {"t": 0, "beat": 0.0, "tempo": 120.0, "playing": true},
            "path": [{"instance": "master", "track": "Band In", "volume": 0.85, "mute": false}],
            "tap": 0, "strips": []});
        let history = keep::path_of(folder, file, keep::HISTORY);
        std::fs::write(history, format!("{head}\n")).unwrap();
        let line = Recording {
            day: "2026-12-27".into(),
            file: file.into(),
            song: ReviewSong {
                number: 1,
                name: "Song".into(),
                start: 0.0,
            },
            started_ms: 1_798_362_900_123,
            len_ms,
            bytes: 1,
            gaps: None,
            ended: ReviewEnd::NextSong,
        };
        index.push_str(&serde_json::to_string(&line).unwrap());
        index.push('\n');
    }
    std::fs::write(folder.join(REVIEW_INDEX), index).unwrap();
}

/// The hand's strip with its loudness, and the PA's.
fn layout(dir: &Path) {
    let strip = |label: &str, kind: &str, name: &str, lufs: Value| {
        json!({"kind": "strip", "strip_kind": "standard", "label": label, "lufs": lufs,
            "binding": {"instance": "master", "anchor": {"kind": kind, "name": name}}})
    };
    let layout = json!({"schema": 2, "default_page": "p", "pages": [{"id": "p", "title": "P",
        "rows": [{"sections": [{"kind": "group", "id": "g", "title": "G", "controls": [
            strip("HAND", "track", "Hand", json!({})),
            strip("SPEAKERS", "return", "PA", Value::Null)]}]}]}]});
    std::fs::write(dir.join("layout.json"), layout.to_string()).unwrap();
}

/// The two Lives and a hub that can play in the hall.
struct Rig {
    band: Host,
    master: Host,
    hub: TestHub,
    dir: tempfile::TempDir,
    lufs: u16,
}

async fn hub_over(dir: &Path, band: &Host, master: &Host, lufs: u16) -> TestHub {
    let config = config_over(dir, vec![band.cfg(), master.cfg()], lufs);
    start(config).await
}

fn config_over(dir: &Path, instances: Vec<InstanceCfg>, lufs: u16) -> Config {
    let mut config = Config::defaults(dir);
    config.instances = instances;
    config.layout_poll_ms = 100;
    config.companion = None;
    config.lufs.port = lufs;
    config.lufs.sweep = None;
    config.claps.port = 0;
    config.claps.device_port = 0;
    config.listen.port = 0;
    let way = |track: &str| ReviewWayCfg {
        instance: "master".into(),
        track: track.into(),
        strip: None,
    };
    config.review = Some(ReviewCfg {
        instance: "master".into(),
        track: "Band In".into(),
        path: vec![way("Band In"), way("PA")],
        songs: "band".into(),
        folder: dir.join("review"),
        keep_days: 365,
        max_gb: 60,
        min_free_gb: 0,
        services: Vec::new(),
        backing: None,
        hall: Some("Hall Play".into()),
        hall_strip: None,
        unheard: Vec::new(),
    });
    config.happening = Some(HappeningCfg {
        speech: vec![HappeningStripCfg {
            instance: "master".into(),
            label: "HAND".into(),
        }],
        music: Vec::new(),
        songs: "band".into(),
    });
    config
}

/// The hub, with its layout served and both sets there.
async fn start(config: Config) -> TestHub {
    let hub = TestHub::start_config(config).await;
    hub.status_until(SECS_5, |s| {
        s.layout.rev > 0 && s.instances.iter().all(|i| i.online)
    })
    .await;
    hub
}

impl Rig {
    async fn start() -> Self {
        let dir = tempfile::tempdir().unwrap();
        recordings(&dir.path().join("review"));
        layout(dir.path());
        let lufs = {
            let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
            socket.local_addr().unwrap().port()
        };
        let site = repo().join("sim").join("fixtures").join("hall-site.json");
        let band = Host::start("band");
        let mut master = Host::start_lufs("master", &site, lufs);
        let device = master.maxdev("maxdev lufs track 0 add rack");
        assert_eq!(device, 1);
        master.maxdev("lufs track 0 -700 -700");
        let hub = hub_over(dir.path(), &band, &master, lufs).await;
        Self {
            band,
            master,
            hub,
            dir,
            lufs,
        }
    }

    /// The hub went and another one starts over the same Lives.
    async fn restart(self) -> Self {
        self.hub.stop().await;
        let hub = hub_over(self.dir.path(), &self.band, &self.master, self.lufs).await;
        Self { hub, ..self }
    }

    async fn stop(self) {
        self.hub.stop().await;
        self.band.stop();
        self.master.stop();
    }

    /// The master's track holds no clip and its transport stands.
    async fn silent(&self, page: &mut Client) {
        let deadline = std::time::Instant::now() + SECS_5;
        loop {
            let clip = page.get("master", SLOT, "has_clip").await;
            let plays = page.get("master", "live_set", "is_playing").await;
            if (&clip, &plays) == (&json!(false), &json!(false)) {
                return;
            }
            assert!(std::time::Instant::now() < deadline, "{clip} {plays}");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

async fn ask(page: &mut Client, ask: HallAsk) {
    page.send(&ClientMsg::Hall(ask)).await;
}

/// The next number: higher than all before.
fn n() -> u64 {
    static ASKS: AtomicU64 = AtomicU64::new(1 << 40);
    ASKS.fetch_add(1, Ordering::Relaxed)
}

fn open(file: &str, at_ms: u64) -> HallAsk {
    HallAsk::Open {
        n: n(),
        asked_ms: i64::MAX,
        file: file.into(),
        at_ms,
        play: true,
    }
}

/// The next state the page is told that `check` takes; the ones before it
/// are passed over.
async fn told(page: &mut Client, check: impl Fn(&HallState) -> bool) -> HallState {
    let deadline = tokio::time::Instant::now() + SECS_5;
    loop {
        let state = page
            .wait(SECS_5, |msg| match msg {
                ServerMsg::Hall(state) => Some(state.clone()),
                _ => None,
            })
            .await;
        if check(&state) {
            return state;
        }
        assert!(tokio::time::Instant::now() < deadline, "{state:?}");
    }
}

/// It sounds, since Live answered the fire.
async fn sounds(page: &mut Client) -> HallState {
    told(page, |s| s.phase == HallPhase::Playing).await;
    told(page, |s| s.phase == HallPhase::Playing).await
}

async fn refused(page: &mut Client, wanted: HallWhy) {
    ask(page, open(SONG, 0)).await;
    let state = told(page, |s| s.why.is_some()).await;
    assert_eq!((state.why, state.phase), (Some(wanted), HallPhase::Off));
}

#[test]
fn a_song_plays_from_its_place_until_something_ends_it() {
    let _serial = serial();
    runtime().block_on(async {
        let mut rig = Rig::start().await;
        let mut page = rig.hub.client().await;
        let first = told(&mut page, |s| s.strip.is_some()).await;
        assert_eq!((first.phase, first.mine), (HallPhase::Off, false));
        let strip = first.strip.unwrap();
        assert_eq!(
            (strip.instance.as_str(), strip.label.as_str()),
            ("master", "SPEAKERS")
        );
        // Whether somebody only pauses is known after 8 s.
        refused(&mut page, HallWhy::Unheard).await;
        tokio::time::sleep(Duration::from_millis(8_300)).await;

        ask(&mut page, open(SONG, 30_000)).await;
        let state = told(&mut page, |s| s.phase == HallPhase::Loading).await;
        assert_eq!((state.mine, state.file.as_deref()), (true, Some(SONG)));
        let state = sounds(&mut page).await;
        assert!((30_000..30_500).contains(&state.at_ms), "{state:?}");
        assert_eq!(page.get("master", CLIP, "is_playing").await, true);
        let place = page.get("master", CLIP, "playing_position").await;
        let place = place.as_f64().unwrap();
        assert!((30.0..31.0).contains(&place), "{place}");
        let status = rig.hub.status().await.hall.unwrap();
        assert_eq!(status.phase, HallPhase::Playing);

        // A jump, a pause, and on from there.
        ask(&mut page, HallAsk::Place { at_ms: 50_000 }).await;
        let state = sounds(&mut page).await;
        assert!((50_000..50_500).contains(&state.at_ms), "{state:?}");
        ask(&mut page, HallAsk::Pause { n: n() }).await;
        told(&mut page, |s| s.phase == HallPhase::Paused).await;
        assert_eq!(page.get("master", CLIP, "is_playing").await, false);
        assert_eq!(
            page.get("master", "live_set", "is_playing").await,
            true,
            "a pause leaves the transport"
        );
        let now = state.now_ms as i64;
        let play = |asked_ms| HallAsk::Play { n: n(), asked_ms };
        ask(&mut page, play(now)).await;
        sounds(&mut page).await;

        // Another page takes it over.
        let mut other = rig.hub.client().await;
        let state = told(&mut other, |_| true).await;
        assert_eq!((state.phase, state.mine), (HallPhase::Playing, false));
        ask(&mut other, open(SONG, 1_000)).await;
        let state = told(&mut page, |s| s.why.is_some()).await;
        assert_eq!((state.why, state.mine), (Some(HallWhy::Taken), false));
        assert!(sounds(&mut other).await.mine);

        // The band starts.
        assert!(rig.band.transport(true));
        let state = told(&mut other, |s| s.phase == HallPhase::Off).await;
        assert_eq!(state.why, Some(HallWhy::Band));
        rig.silent(&mut page).await;
        refused(&mut other, HallWhy::Band).await;
        assert!(!rig.band.transport(false));

        // Its page closes the socket and has no other one: our own sound was
        // just heard, so it may start again at once.
        tokio::time::sleep(Duration::from_millis(300)).await;
        ask(&mut other, open(SONG, 0)).await;
        sounds(&mut other).await;
        other.close().await;
        told(&mut page, |s| s.phase == HallPhase::Off).await;
        rig.silent(&mut page).await;

        // A page that says nothing for two seconds is gone too.
        let mut third = rig.hub.client().await;
        ask(&mut third, open(SONG, 0)).await;
        sounds(&mut third).await;
        let state = told(&mut third, |s| s.phase == HallPhase::Off).await;
        assert_eq!(state.why, Some(HallWhy::Gone));
        rig.silent(&mut page).await;

        // The song's end gives the hall back.
        ask(&mut page, open(SHORT, 0)).await;
        sounds(&mut page).await;
        let state = told(&mut page, |s| s.phase == HallPhase::Off).await;
        assert_eq!(state.why, None);
        rig.silent(&mut page).await;

        // The engineer's fader and mute are where they were.
        let fader = page.get("master", PA_FADER, "value").await;
        assert!((fader.as_f64().unwrap() - 0.5).abs() < 1e-6, "{fader}");
        assert_eq!(page.get("master", PA, "mute").await, true);
        rig.stop().await;
    });
}

/// The page says that it is hidden, or seen again (#51).
async fn hidden(page: &mut Client, on: bool) {
    let meter_ms = on.then_some(0);
    page.send(&ClientMsg::Idle { on, meter_ms }).await;
}

#[test]
fn a_song_whose_page_is_hidden_plays_on() {
    let _serial = serial();
    runtime().block_on(async {
        let rig = Rig::start().await;
        let mut page = rig.hub.client().await;
        tokio::time::sleep(Duration::from_millis(8_300)).await;
        ask(&mut page, open(SONG, 10_000)).await;
        sounds(&mut page).await;

        // A browser lets a hidden page's timers run once a minute only.
        hidden(&mut page, true).await;
        tokio::time::sleep(Duration::from_millis(3_000)).await;
        let status = rig.hub.status().await.hall.unwrap();
        assert_eq!(status.phase, HallPhase::Playing);

        // A locked iPad loses its socket too.
        page.close().await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        let status = rig.hub.status().await.hall.unwrap();
        assert_eq!(status.phase, HallPhase::Playing);
        assert!((13_000..20_000).contains(&status.at_ms), "{status:?}");

        // It is back with another socket.
        let mut again = rig.hub.client().await;
        let state = told(&mut again, |_| true).await;
        assert_eq!((state.phase, state.mine), (HallPhase::Playing, false));
        let hold = state.hold.unwrap();
        ask(&mut again, HallAsk::Back { hold }).await;
        let state = told(&mut again, |s| s.mine).await;
        assert_eq!((state.phase, state.hold), (HallPhase::Playing, Some(hold)));

        // What makes silence comes with a request too, for a dead socket.
        let login = rig.hub.login_as(Role::Engineer).await;
        let post = async |login: Option<&str>, body: Value| {
            let (code, _) = http(rig.hub.addr, "POST", HUSH, login, Some(&body)).await;
            code
        };
        let say = |ask: &str, n: u64| json!({"ask": ask, "n": n});
        assert_eq!(post(None, say("off", hold)).await, 401);
        let play = json!({"ask": "play", "n": hold + 1, "asked_ms": 0});
        for wrong in [json!({"n": hold}), play] {
            assert_eq!(post(Some(&login), wrong).await, 400);
        }
        // Of another song it ends nothing.
        assert_eq!(post(Some(&login), say("off", hold + (1 << 20))).await, 204);
        tokio::time::sleep(Duration::from_millis(300)).await;
        let status = rig.hub.status().await.hall.unwrap();
        assert_eq!(status.phase, HallPhase::Playing);
        hidden(&mut again, true).await;
        assert_eq!(post(Some(&login), say("pause", n())).await, 204);
        told(&mut again, |s| s.phase == HallPhase::Paused).await;
        assert_eq!(post(Some(&login), say("off", n())).await, 204);
        rig.silent(&mut again).await;

        // A page whose login ends has the hall no more, seen or not.
        let ended = rig.hub.login_as(Role::Engineer).await;
        let mut guest = Client::connect(&rig.hub.ws_url(), &ended).await;
        ask(&mut guest, open(SONG, 0)).await;
        sounds(&mut guest).await;
        hidden(&mut guest, true).await;
        let out = http(rig.hub.addr, "POST", "/api/logout", Some(&ended), None).await;
        assert!((200..400).contains(&out.0), "{}", out.0);
        rig.silent(&mut again).await;
        rig.stop().await;
    });
}

#[test]
fn a_hall_in_use_starts_nothing() {
    let _serial = serial();
    runtime().block_on(async {
        let mut rig = Rig::start().await;
        let mut page = rig.hub.client().await;
        rig.master.maxdev("lufs track 0 -300 -300");
        page.wait(SECS_5, |msg| match msg {
            ServerMsg::Happening { kind, .. } => {
                (*kind == fohmixer_proto::happening::HappeningKind::Speech).then_some(())
            }
            _ => None,
        })
        .await;
        refused(&mut page, HallWhy::Speech).await;
        assert!(rig.band.transport(true));
        tokio::time::sleep(Duration::from_millis(300)).await;
        refused(&mut page, HallWhy::Band).await;
        rig.band.stop();
        rig.hub
            .status_until(SECS_5, |s| !s.instances[0].online)
            .await;
        refused(&mut page, HallWhy::BandUnknown).await;
        assert_eq!(page.get("master", SLOT, "has_clip").await, false);
        // An operator of another Live has no hall to play in.
        let mut mbc = rig.hub.client_as(Role::Mbc).await;
        ask(&mut mbc, open(SONG, 0)).await;
        mbc.wait(SECS_5, |msg| {
            matches!(msg, ServerMsg::Error { .. }).then_some(())
        })
        .await;
        let login = rig.hub.login_as(Role::Engineer).await;
        let (code, days) = http(rig.hub.addr, "GET", "/api/review/days", Some(&login), None).await;
        assert_eq!((code, &days["hall"]), (200, &json!(true)));
        rig.hub.stop().await;
        rig.master.stop();
    });
}

#[test]
fn a_new_hub_ends_what_the_one_before_left_playing() {
    let _serial = serial();
    runtime().block_on(async {
        let rig = Rig::start().await;
        let mut page = rig.hub.client().await;
        // As a hub left it: a clip in the slot, fired, the transport on.
        let hall = rig.dir.path().join("review").join("hall");
        std::fs::create_dir_all(&hall).unwrap();
        let sound = hall.join("hall-1.wav");
        std::fs::write(&sound, wav()).unwrap();
        let sound = sound.to_str().unwrap();
        let made = page
            .cmd(
                "master",
                vec![
                    json!({"target": SLOT, "name": "create_audio_clip", "args": [sound]}),
                    json!({"target": SLOT, "name": "fire", "args": []}),
                ],
            )
            .await
            .unwrap();
        assert!(made.iter().all(|slot| slot["ok"] == true), "{made:?}");
        assert_eq!(page.get("master", "live_set", "is_playing").await, true);
        let rig = rig.restart().await;
        let mut page = rig.hub.client().await;
        rig.silent(&mut page).await;
        assert_eq!(std::fs::read_dir(&hall).unwrap().count(), 0, "its file");
        rig.stop().await;
    });
}

/// A WAV file of half a minute of silence, 8 bit mono at 1 kHz.
fn wav() -> Vec<u8> {
    let sound = 30_000_u32;
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + sound).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16_u32.to_le_bytes());
    wav.extend([1, 0, 1, 0]);
    wav.extend(1_000_u32.to_le_bytes());
    wav.extend(1_000_u32.to_le_bytes());
    wav.extend([1, 0, 8, 0]);
    wav.extend(b"data");
    wav.extend(sound.to_le_bytes());
    wav.resize(44 + sound as usize, 128);
    wav
}

const KEY: &str = "the-key-of-the-mixer-of-this-test";

/// What was played into the mixer's strip last, as soon as it is as `so`.
async fn played(mixer: &Mixer, so: impl Fn(&Played) -> bool) -> Played {
    let deadline = std::time::Instant::now() + SECS_5;
    loop {
        let last = mixer.played().pop();
        if let Some(last) = last.filter(&so) {
            return last;
        }
        assert!(std::time::Instant::now() < deadline, "never so");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[test]
fn a_mixer_in_the_masters_place_plays_a_song_by_the_same_rule() {
    let _serial = serial();
    runtime().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        recordings(&dir.path().join("review"));
        let at = |label: &str, id: &str, lufs: Value| {
            json!({"kind": "strip", "strip_kind": "standard", "label": label, "lufs": lufs,
                "binding": {"instance": "master", "anchor": {"kind": "strip", "id": id}}})
        };
        let layout = json!({"schema": 2, "default_page": "p", "pages": [{"id": "p", "title": "P",
            "rows": [{"sections": [{"kind": "group", "id": "g", "title": "G", "controls": [
                at("HAND", "strip:hand", json!({})),
                at("SPEAKERS", "strip:pa", Value::Null)]}]}]}]});
        std::fs::write(dir.path().join("layout.json"), layout.to_string()).unwrap();
        let key = AutomationToken::of(KEY).unwrap();
        store(&mixer_key("master"), dir.path(), &key).unwrap();

        let mut band = Host::start("band");
        let strips = vec![
            strip("strip:hand", "Hand"),
            strip("strip:pa", "PA"),
            plays(strip("strip:review", "Review"), 96_000),
        ];
        let levels = [
            ("strip:hand", -10.0),
            ("strip:pa", -12.0),
            ("strip:review", 0.0),
        ];
        let mixer = Mixer::start("127.0.0.1:0", KEY, strips, &levels);
        let master = InstanceCfg {
            name: "master".into(),
            port: 0,
            link: None,
            mixer: Some(format!("http://{}", mixer.address)),
        };
        let mut config = config_over(dir.path(), vec![band.cfg(), master], 0);
        let review = config.review.as_mut().unwrap();
        review.hall = None;
        review.hall_strip = Some("strip:review".into());
        for (way, id) in review.path.iter_mut().zip(["strip:band", "strip:pa"]) {
            way.strip = Some(id.into());
        }
        let hub = start(config).await;
        let mut page = hub.client().await;
        let first = told(&mut page, |s| s.strip.is_some()).await;
        assert_eq!(first.strip.unwrap().label, "SPEAKERS");
        // The review's page shows its PA key.
        let login = hub.login_as(Role::Engineer).await;
        let (code, days) = http(hub.addr, "GET", "/api/review/days", Some(&login), None).await;
        assert_eq!((code, &days["hall"]), (200, &json!(true)));
        refused(&mut page, HallWhy::Unheard).await;
        let quiet = tokio::time::sleep(Duration::from_millis(8_300));
        mixer.loud_until(&[-70.0; 3], quiet).await;

        // From a place, to another one, and a pause.
        ask(&mut page, open(SONG, 30_000)).await;
        let state = sounds(&mut page).await;
        assert!((30_000..30_500).contains(&state.at_ms), "{state:?}");
        let song = played(&mixer, |song| !song.heard.is_empty()).await;
        assert_eq!(
            (&*song.strip, song.first),
            ("strip:review", Some(30_000 * 96))
        );
        ask(&mut page, HallAsk::Place { at_ms: 50_000 }).await;
        let state = sounds(&mut page).await;
        assert!((50_000..50_500).contains(&state.at_ms), "{state:?}");
        played(&mixer, |song| song.first == Some(50_000 * 96)).await;
        ask(&mut page, HallAsk::Pause { n: n() }).await;
        told(&mut page, |s| s.phase == HallPhase::Paused).await;
        played(&mixer, |song| song.end == Some(PlayEnd::Stopped)).await;

        // To its end.
        ask(&mut page, open(SHORT, 200)).await;
        sounds(&mut page).await;
        let state = told(&mut page, |s| s.phase == HallPhase::Off).await;
        assert_eq!(state.why, None);
        let song = played(&mixer, |song| song.end == Some(PlayEnd::Finished)).await;
        let ms = song.heard.len() / 2 / 96;
        assert!((750..=800).contains(&ms), "{ms} ms of 800");

        // The band ends it, and so does the mixer that goes.
        ask(&mut page, open(SONG, 0)).await;
        sounds(&mut page).await;
        assert!(band.transport(true));
        let state = told(&mut page, |s| s.phase == HallPhase::Off).await;
        assert_eq!(state.why, Some(HallWhy::Band));
        played(&mixer, |song| song.end == Some(PlayEnd::Stopped)).await;
        assert!(!band.transport(false));
        tokio::time::sleep(Duration::from_millis(300)).await;
        ask(&mut page, open(SONG, 0)).await;
        sounds(&mut page).await;
        let pa = mixer.desk.state().at["strip:pa"].clone();
        assert_eq!(
            pa.fader.unwrap().get(),
            Some(&wstack_mixer::Level::Db(-12.0))
        );
        mixer.stop();
        let state = told(&mut page, |s| s.phase == HallPhase::Off).await;
        assert_eq!(state.why, Some(HallWhy::Master));
        hub.stop().await;
        band.stop();
    });
}
