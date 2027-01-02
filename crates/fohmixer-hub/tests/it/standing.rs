//! A Live and a mixer in turn in one instance's place (#390), with the real
//! program and the tests' mixer: it goes there and back by the mixer's own
//! word, in the same process and on the same port; a page comes back with
//! its login; a recording of the voices gives the hall back; a mixer that is
//! silent moves nothing; and a stop ends the program at any moment.
#![cfg(unix)]

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use fohmixer_desk::{Mixer, sings, strip};
use fohmixer_hub::automation::{AutomationToken, mixer_key, store};
use fohmixer_hub::provision::store_pin;
use fohmixer_proto::client::{HubStatus, InstanceStatus};
use fohmixer_proto::voice::{VOICE, VoiceAnswer, VoicePhase};
use serde_json::{Value, json};
use tempfile::TempDir;

use crate::support::program::{
    LISTENING, Server, exit_within, request_stop, spawn_in, wait_until_it_serves,
};
use crate::support::{
    Client, Host, Locks, PIN, events_in, free_port, http, log_in, repo, runtime, serial,
};

const LIMIT: Duration = Duration::from_secs(15);
const KEY: &str = "the-key-of-the-mixer-of-this-test";
/// The hall's two ways: the Live's return, and the mixer's strips.
const PA: &str = "live_set return_tracks 1";
const STRIPS: [&str; 2] = ["strip:pa", "strip:ceiling"];
const STOPPED: &str = "fohmixer-hub stopped";
/// What the log has when the other one stands there.
const CHANGED: &str = "the other one stands there from now on";

/// At a port of its own, where it comes back.
fn a_mixer(port: u16) -> Mixer {
    let strips = vec![
        sings(strip("strip:hand", "Hand")),
        strip(STRIPS[0], "PA"),
        strip(STRIPS[1], "Ceiling"),
    ];
    let levels = [("strip:hand", 0.0), (STRIPS[0], 0.0), (STRIPS[1], 0.0)];
    let mixer = Mixer::start(&format!("127.0.0.1:{port}"), KEY, strips, &levels);
    mixer.sing();
    mixer
}

/// Whether the mixer's two ways to the hall are muted.
fn is_shut(mixer: &Mixer) -> [bool; 2] {
    let state = mixer.desk.state();
    STRIPS.map(|id| *state.at[id].mute.as_ref().unwrap().get().unwrap())
}

/// The program, once it serves. Its port is not one that the system gives to
/// another test while it lets go of it and takes it again.
fn program(dir: Arc<TempDir>, toml: &str, port: u16) -> Server {
    let mut server = spawn_in(dir, toml, &[("PORT", &port.to_string())]);
    server.port = port;
    wait_until_it_serves(&mut server);
    server
}

/// The program over a Live and a mixer for the instance `master`.
struct Rig {
    server: Server,
    toml: String,
    login: String,
    live: Host,
    _locks: Locks,
}

impl Rig {
    /// The mixer is off: the Live stands there, its microphone's Listen
    /// device and the hall's mutes in it.
    async fn start(mixer: &Mixer) -> Self {
        mixer.turn(false);
        let dir = Arc::new(tempfile::tempdir().unwrap());
        store_pin(dir.path(), PIN).unwrap();
        let key = AutomationToken::of(KEY).unwrap();
        store(&mixer_key("master"), dir.path(), &key).unwrap();
        let locks = Locks::start();
        let listen = free_port();
        let site = repo().join("sim/fixtures/voice-site.json");
        let mut live = Host::start_listen("master", &site, listen);
        assert_eq!(live.listendev("listendev track 0 add rack off"), 1);
        assert_eq!(live.listendev("tone track 0 1000"), 1000);
        let toml = format!(
            r#"[[instances]]
name = "master"
port = {live}
mixer = "http://{mixer}"

[lufs]
port = {lufs}

[listen]
port = {listen}

[claps]
port = 0
device_port = 0

[lock]
url = "{locks}"
who = "band/mixer"
sets = [{{ instance = "master", id = "master-live" }}]

[happening]
speech = [{{ instance = "master", label = "HAND" }}]
music = [{{ instance = "master", label = "BAND" }}]
songs = "master"

[voice]
instance = "master"
mics = [{{ instance = "master", track = "Voice In", strip = "strip:hand" }}]
folder = "{voice}"
min_free_gb = 0
events = "{events}"
silence = [
    {{ anchor = {{ kind = "return", name = "PA" }} }},
    {{ anchor = {{ kind = "track", name = "Ceiling" }}, path = "devices[name=Utility] parameters[name=Mute]" }},
    {{ anchor = {{ kind = "strip", id = "strip:pa" }} }},
    {{ anchor = {{ kind = "strip", id = "strip:ceiling" }} }},
]
"#,
            live = live.port,
            mixer = mixer.address,
            lufs = free_port(),
            locks = locks.url,
            voice = dir.path().join("voice").display(),
            events = locks.url.replace("/api/locks", "/api/events"),
        );
        let server = program(dir, &toml, free_port());
        assert!(live.listendev("listenload") >= 0);
        let login = log_in(addr_of(&server), PIN).await;
        Self {
            server,
            toml,
            login,
            live,
            _locks: locks,
        }
    }

    fn dir(&self) -> &TempDir {
        &self.server.dir
    }

    async fn instances(&self) -> Vec<InstanceStatus> {
        let (addr, login) = (addr_of(&self.server), Some(&self.login[..]));
        let (code, body) = http(addr, "GET", "/api/status", login, None).await;
        assert_eq!(code, 200, "{body}");
        let status: HubStatus = serde_json::from_value(body).unwrap();
        status.instances
    }

    /// How the master is, the settings' first.
    async fn status(&self) -> InstanceStatus {
        self.instances().await.into_iter().next().unwrap()
    }

    /// Writes `more` after the settings, as a person does in an editor.
    fn settings_with(&self, more: &str) {
        let text = format!("{}{more}", self.toml);
        std::fs::write(self.dir().path().join("fohmixer-hub.toml"), text).unwrap();
    }

    /// Waits until the program serves for the `count`th time, with the mixer
    /// in the instance's place or the Live, and that one is there.
    async fn round(&self, count: usize, is_mixer: bool) -> Client {
        self.says(LISTENING, count).await;
        let end = Instant::now() + LIMIT;
        loop {
            let status = self.status().await;
            assert_eq!(status.smixer, is_mixer, "{status:?}");
            if status.online {
                break;
            }
            assert!(Instant::now() < end, "{status:?}");
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        let url = format!("ws://{}/ws?proto=2", addr_of(&self.server));
        Client::connect(&url, &self.login).await
    }

    /// Waits until the log has `what` in `count` whole lines.
    async fn says(&self, what: &str, count: usize) {
        let end = Instant::now() + LIMIT;
        loop {
            if said(&self.server, what) >= count {
                return;
            }
            let log = self.server.day_files();
            assert!(Instant::now() < end, "not {count} times {what:?}: {log}");
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }

    /// Shuts the hall and records the microphone.
    async fn record(&self) {
        let (addr, login) = (addr_of(&self.server), Some(&self.login[..]));
        let press = json!({"start": {"sure": true}});
        let (code, answer) = http(addr, "PUT", VOICE, login, Some(&press)).await;
        assert_eq!(code, 200, "{answer}");
        let answer: VoiceAnswer = serde_json::from_value(answer).unwrap();
        assert_eq!(answer.state.phase, VoicePhase::Recording, "{answer:?}");
    }

    /// What was recorded, and what is being recorded.
    fn files(&self) -> Vec<PathBuf> {
        let folder = std::fs::read_dir(self.dir().path().join("voice")).unwrap();
        folder.map(|file| file.unwrap().path()).collect()
    }

    /// Who stood there from when on, as the event log has it.
    fn changes(&self) -> Vec<(Value, bool)> {
        let events = events_in(self.dir().path()).into_iter();
        let changes = events.filter(|e| e["ev"] == "standing");
        let on = |e: &Value| {
            let answer: Value = serde_json::from_str(e["answer"].as_str().unwrap()).unwrap();
            answer["on"].as_bool().unwrap()
        };
        changes.map(|e| (e["stands"].clone(), on(&e))).collect()
    }

    /// Asks the program to end, which it does as ever.
    fn ends(&mut self) {
        let before = said(&self.server, STOPPED);
        let sent = request_stop(&self.server, "TERM");
        let status = exit_within(&mut self.server, sent, Duration::from_secs(12));
        assert_eq!(status.code(), Some(0), "{}", self.server.log());
        assert_eq!(said(&self.server, STOPPED), before + 1);
    }

    /// Whether mutes are kept that are still to be given back, the Live's
    /// and the mixer's.
    fn holds(&self) -> [bool; 2] {
        ["voice.json", "voice-mixer.json"].map(|file| self.dir().path().join(file).exists())
    }

    /// Who stands there, for the next start.
    fn kept(&self) -> Value {
        let text = std::fs::read(self.dir().path().join("standing.json")).unwrap();
        serde_json::from_slice(&text).unwrap()
    }
}

/// How many whole lines of the log have `what`.
fn said(server: &Server, what: &str) -> usize {
    let log = server.day_files();
    let lines = log.split_inclusive('\n').filter(|l| l.ends_with('\n'));
    lines.filter(|l| l.contains(what)).count()
}

fn addr_of(server: &Server) -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], server.port))
}

#[test]
fn the_hub_goes_to_the_mixer_and_back_and_each_has_its_hall_again() {
    let _serial = serial();
    runtime().block_on(async {
        let mixer = a_mixer(free_port());
        let mut rig = Rig::start(&mixer).await;
        let mut page = rig.round(1, false).await;
        assert_eq!(page.get("master", PA, "mute").await, json!(false));
        rig.record().await;
        assert_eq!(page.get("master", PA, "mute").await, json!(true));

        // There: the mixer's strips, for the same login at the same port.
        // Settings that somebody is writing in just now are none.
        rig.settings_with("[lufs");
        mixer.turn(true);
        rig.round(2, true).await;
        assert_eq!(rig.kept(), json!({"master": "mixer"}));
        rig.says("the settings stay as they were", 1).await;
        assert_eq!(rig.holds(), [false; 2], "the Live has its hall again");
        assert_eq!(is_shut(&mixer), [false, false]);
        rig.record().await;
        assert_eq!(is_shut(&mixer), [true, true]);

        // And back: what was shut is open in both. The settings written
        // meanwhile count.
        rig.settings_with("\n[[instances]]\nname = \"mbc\"\nmixer = \"http://127.0.0.1:1\"\n");
        mixer.turn(false);
        let mut page = rig.round(3, false).await;
        assert_eq!(rig.kept(), json!({"master": "live"}));
        assert_eq!(is_shut(&mixer), [false, false]);
        assert_eq!(page.get("master", PA, "mute").await, json!(false));
        assert_eq!(rig.holds(), [false; 2]);
        assert_eq!(rig.instances().await.len(), 2);

        // The Live's sound comes again: its port is the hub's as before.
        rig.record().await;
        assert_eq!(page.get("master", PA, "mute").await, json!(true));
        // One that ends before its first sound has no file.
        let end = Instant::now() + LIMIT;
        while rig.files().len() < 3 {
            assert!(Instant::now() < end, "{:?}", rig.files());
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        rig.ends();
        let files = rig.files();
        assert_eq!(files.len(), 3, "{files:?}");
        assert!(files.iter().all(|file| file.extension().unwrap() == "wav"));
        let (mixers, lives) = ((json!("mixer"), true), (json!("live"), false));
        assert_eq!(rig.changes(), [mixers, lives]);
        rig.live.stop();
        mixer.stop();
    });
}

#[test]
fn a_mixer_that_goes_with_its_hall_shut_has_it_again_when_it_is_back() {
    // It plays no more when it is switched off, and takes no word of a hub
    // then: the mutes of its strips wait for it.
    let _serial = serial();
    runtime().block_on(async {
        let mixer = a_mixer(free_port());
        let mut rig = Rig::start(&mixer).await;
        mixer.turn(true);
        rig.round(2, true).await;
        rig.record().await;
        mixer.desk.ready(Err("it is off".into()));
        mixer.turn(false);
        rig.round(3, false).await;
        assert_eq!(is_shut(&mixer), [true, true]);
        assert_eq!(rig.holds(), [false, true]);
        // Nor does a recording with the Live meanwhile lose them.
        rig.record().await;
        assert_eq!(rig.holds(), [true, true]);
        mixer.desk.ready(Ok(()));
        mixer.turn(true);
        rig.round(4, true).await;
        let end = Instant::now() + LIMIT;
        while is_shut(&mixer) != [false, false] {
            assert!(Instant::now() < end, "{}", rig.server.log());
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        rig.ends();
        rig.live.stop();
        mixer.stop();
    });
}

#[test]
fn a_silent_mixer_moves_nothing_and_a_stop_comes_through_a_change() {
    let _serial = serial();
    runtime().block_on(async {
        let mixer = a_mixer(free_port());
        let mut rig = Rig::start(&mixer).await;
        mixer.turn(true);
        rig.round(2, true).await;
        // It is gone: what was driven last stays, and says why it is away.
        let at = mixer.address.port();
        mixer.stop();
        rig.says("does not say whether it is on", 1).await;
        tokio::time::sleep(Duration::from_millis(2_500)).await;
        let status = rig.status().await;
        assert_eq!((status.smixer, status.online), (true, false), "{status:?}");
        rig.ends();
        assert_eq!(rig.kept(), json!({"master": "mixer"}));

        // So does a program that starts while it is silent.
        let dir = Arc::clone(&rig.server.dir);
        rig.server = program(dir, &rig.toml, rig.server.port);
        assert!(rig.status().await.smixer);

        // A stop while the one goes and the other comes ends the program.
        let mixer = a_mixer(at);
        rig.round(3, true).await;
        mixer.turn(false);
        rig.says(CHANGED, 2).await;
        rig.ends();
        assert_eq!(rig.kept(), json!({"master": "live"}));
        rig.live.stop();
        mixer.stop();
    });
}

#[test]
fn what_a_mixer_needs_is_told_while_the_live_is_there() {
    // Nobody is at either address, and the key is not there.
    let _serial = serial();
    let ports = [(); 3].map(|()| free_port());
    let toml = format!(
        "[[instances]]\nname = \"master\"\nport = {}\nmixer = \"http://127.0.0.1:{}\"\n[lufs]\nport = 0\n[listen]\nport = 0\n[claps]\nport = 0\n",
        ports[0], ports[1]
    );
    let dir = Arc::new(tempfile::tempdir().unwrap());
    let mut server = program(dir, &toml, ports[2]);
    let end = Instant::now() + LIMIT;
    for what in ["mixer set-key master", "does not say whether it is on"] {
        while said(&server, what) == 0 {
            assert!(Instant::now() < end, "{what:?}: {}", server.day_files());
            std::thread::sleep(Duration::from_millis(25));
        }
    }
    let sent = request_stop(&server, "TERM");
    let status = exit_within(&mut server, sent, Duration::from_secs(12));
    assert_eq!(status.code(), Some(0), "{}", server.log());
}
