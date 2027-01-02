use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use fohmixer_proto::layout::Anchor;
use fohmixer_proto::listen::wire::{Announce, parents_in};
use fohmixer_proto::lock::SetLock;
use serde_json::Value;

use super::plan::Plan;
use super::*;
use crate::config::{MicCfg, SilenceCfg};
use crate::listen::rack;

const HALL: &str = "live_set return_tracks[name=PA]";
const CEILING: &str = "live_set tracks[name=Ceiling]";
const LIMIT: Duration = Duration::from_secs(10);
/// The microphones: each one's Live, its set, its track and its device.
const MICS: [(&str, &str, &str, i32); 2] = [
    ("master", "Master", "Voice In", 5),
    ("band", "Band", "Vox 1 REC take", 6),
];
const NO_EVENT: Plan = Plan {
    stop: false,
    next_in: None,
};

/// A master Live that has the values it was given.
#[derive(Default)]
struct Live {
    values: Mutex<BTreeMap<(String, String), Value>>,
    /// It does not answer.
    down: AtomicBool,
    /// It takes no mute.
    stuck: AtomicBool,
    /// Its ceiling's track is not there.
    renamed: AtomicBool,
}

impl Live {
    fn set(&self, target: &str, prop: &str, value: Value) {
        let mut values = self.values.lock().unwrap();
        values.insert((target.into(), prop.into()), value);
    }

    fn is_muted(&self) -> [bool; 2] {
        let values = self.values.lock().unwrap();
        [HALL, CEILING].map(|track| values[&(track.into(), "mute".into())] == true)
    }

    fn slot(&self, command: &Value) -> Value {
        let word = |value: &Value| value.as_str().unwrap().to_string();
        let args = &command["args"];
        let key = (word(&command["target"]), word(&args["prop"]));
        if key.0 == CEILING && self.renamed.load(Ordering::Relaxed) {
            return json!({"ok": false, "error": "not there"});
        }
        let mut values = self.values.lock().unwrap();
        if command["name"] == "set_prop" {
            if !self.stuck.load(Ordering::Relaxed) {
                values.insert(key, args["value"].clone());
            }
            return json!({"ok": true, "data": null});
        }
        match values.get(&key) {
            Some(value) => json!({"ok": true, "data": value}),
            None => json!({"ok": false, "error": "not there"}),
        }
    }
}

/// A microphone's device as the test has it.
struct Device {
    /// Its `Listen` rack is on.
    rack: AtomicBool,
    /// It streams while its rack is on and it is listened to.
    sound: AtomicBool,
    rate: AtomicU32,
    /// Its Live takes no switch of a rack.
    hangs: AtomicBool,
}

impl Device {
    fn new() -> Self {
        Self {
            rack: AtomicBool::new(false),
            sound: AtomicBool::new(true),
            rate: AtomicU32::new(96_000),
            hangs: AtomicBool::new(false),
        }
    }
}

type Devices = Arc<[Device; 2]>;

/// The Lives' answers to the racks' switches, each after a moment.
fn rack_lom(devices: &Devices) -> Lom {
    let devices = Arc::clone(devices);
    Arc::new(move |instance: &str, commands: Vec<Value>| {
        let at = MICS.iter().position(|mic| mic.0 == instance).unwrap();
        let devices = Arc::clone(&devices);
        Box::pin(async move {
            let device = &devices[at];
            tokio::time::sleep(Duration::from_millis(20)).await;
            if device.hangs.load(Ordering::Relaxed) {
                tokio::time::sleep(Duration::from_secs(3)).await;
                return Err("no answer".to_string());
            }
            if commands[0]["name"] == "set_prop" {
                let on = commands[0]["args"]["value"] == 1.0;
                device.rack.store(on, Ordering::Relaxed);
                return Ok(vec![json!({"ok": true, "data": null})]);
            }
            let rack = json!([{"class": "RackDevice", "name": "Listen",
                "path": "live_set tracks 0 devices 0"}]);
            let none = json!({"ok": true, "data": []});
            let main = json!({"ok": true, "data": "Main"});
            Ok(vec![
                json!({"ok": true, "data": rack}),
                none.clone(),
                main,
                none,
            ])
        })
    })
}

/// The task over a fake Live, with devices that stream while they are
/// listened to.
struct Rig {
    live: Arc<Live>,
    lock: Arc<Mutex<LockView>>,
    plan: Arc<Mutex<Result<Plan, String>>>,
    hall: Arc<Mutex<HappeningKind>>,
    devices: Devices,
    told: mpsc::UnboundedReceiver<RouterMsg>,
    records: std::sync::mpsc::Receiver<Value>,
    dir: tempfile::TempDir,
    voice: Arc<Voice>,
    tasks: [JoinHandle<()>; 2],
}

impl Drop for Rig {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

fn locks(state: LockState) -> LockView {
    LockView {
        sets: vec![SetLock {
            id: "master-live".into(),
            state,
            who: None,
            since: None,
            until: None,
        }],
        error: None,
    }
}

fn cfg(dir: &std::path::Path) -> VoiceCfg {
    let mute = |anchor| SilenceCfg { anchor, path: None };
    VoiceCfg {
        instance: "master".into(),
        mics: MICS
            .map(|(instance, _, track, _)| MicCfg {
                instance: instance.into(),
                track: track.into(),
                strip: None,
            })
            .into(),
        folder: dir.join("voice"),
        min_free_gb: 0,
        events: String::new(),
        silence: vec![
            mute(Anchor::Return { name: "PA".into() }),
            mute(Anchor::Track {
                name: "Ceiling".into(),
            }),
        ],
    }
}

fn announced((_, set, track, device): (&str, &str, &str, i32)) -> Announce {
    Announce {
        device,
        version: "v1.50.0".into(),
        parents: parents_in(Some(("Listen", "Listen")), track, set),
        sample_rate: 96_000,
        sending: false,
        port: 40_000 + u16::try_from(device).unwrap(),
    }
}

impl Rig {
    /// With the hall open and silent.
    fn new() -> Self {
        Self::over(tempfile::tempdir().unwrap(), Arc::default(), |_| {})
    }

    fn over(dir: tempfile::TempDir, live: Arc<Live>, change: impl Fn(&mut VoiceCfg)) -> Self {
        if live.values.lock().unwrap().is_empty() {
            for track in [HALL, CEILING] {
                live.set(track, "mute", json!(false));
                live.set(track, "output_meter_level", json!(0.0));
            }
        }
        let (events, records) = EventLog::channel(256);
        let (racks, jobs) = mpsc::unbounded_channel();
        let no_sets = crate::listen::no_sets();
        let listen = Listen::with_racks(events.clone(), no_sets, Some(racks));
        let devices: Devices = Arc::new([Device::new(), Device::new()]);
        let switching = tokio::spawn(rack::run(jobs, rack_lom(&devices), events.clone()));
        let streaming = tokio::spawn({
            let (listen, devices) = (Arc::clone(&listen), Arc::clone(&devices));
            async move {
                // As a sound card: what a busy machine kept back comes after.
                let (from, mut sent) = (std::time::Instant::now(), 0);
                loop {
                    let now = std::time::Instant::now();
                    let due = now.duration_since(from).as_millis() / 10;
                    let blocks = sent..due;
                    sent = due;
                    for (mic, device) in MICS.into_iter().zip(devices.iter()) {
                        listen.heard(announced(mic), now);
                        let is = |flag: &AtomicBool| flag.load(Ordering::Relaxed);
                        if let Some(raw) = listen.wants(mic.3, now).0
                            && is(&device.rack)
                            && is(&device.sound)
                        {
                            let rate = device.rate.load(Ordering::Relaxed);
                            for _ in blocks.clone() {
                                raw(now, rate, 0, vec![0.25; rate as usize / 100]);
                            }
                        }
                    }
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            }
        });
        let lock = Arc::new(Mutex::new(locks(LockState::Free)));
        let plan = Arc::new(Mutex::new(Ok(NO_EVENT)));
        let hall = Arc::new(Mutex::new(HappeningKind::None));
        let (router, told) = mpsc::unbounded_channel();
        let rig = super::Rig {
            lom: {
                let live = Arc::clone(&live);
                Arc::new(move |instance: &str, commands: Vec<Value>| {
                    assert_eq!(instance, "master");
                    let answer = if live.down.load(Ordering::Relaxed) {
                        Err("instance offline".to_string())
                    } else {
                        Ok(commands.iter().map(|command| live.slot(command)).collect())
                    };
                    Box::pin(async { answer })
                })
            },
            listen,
            sets: Arc::new(|instance: &str| {
                let mic = MICS.iter().find(|mic| mic.0 == instance);
                mic.map(|mic| mic.1.to_string())
            }),
            plan: {
                let plan = Arc::clone(&plan);
                Box::new(move || {
                    let plan = plan.lock().unwrap().clone();
                    Box::pin(async { plan })
                })
            },
            plan_every: Duration::from_millis(200),
            lock: {
                let lock = Arc::clone(&lock);
                Box::new(move || lock.lock().unwrap().clone())
            },
            hall: {
                let hall = Arc::clone(&hall);
                Box::new(move || *hall.lock().unwrap())
            },
            events,
            router,
        };
        let mut cfg = cfg(dir.path());
        change(&mut cfg);
        let voice = spawn(cfg, dir.path(), rig).unwrap();
        Self {
            live,
            lock,
            plan,
            hall,
            devices,
            told,
            records,
            dir,
            voice,
            tasks: [switching, streaming],
        }
    }

    async fn press(&self, press: VoicePress) -> VoiceAnswer {
        let answer = tokio::time::timeout(LIMIT, self.voice.press(press));
        answer.await.expect("an answer").expect("the task runs")
    }

    /// A start that nothing stands against, and a first moment of sound.
    async fn start(&self) {
        let answer = self.press(VoicePress::Start { sure: false }).await;
        assert_eq!(
            (answer.state.phase, answer.refused),
            (VoicePhase::Recording, None)
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    async fn refused(&self, sure: bool) -> Option<VoiceWhy> {
        let answer = self.press(VoicePress::Start { sure }).await;
        assert_ne!(answer.state.phase, VoicePhase::Recording);
        answer.refused
    }

    /// The states the pages are told, up to `phase`.
    async fn told_until(&mut self, phase: VoicePhase) -> Vec<(VoicePhase, Option<VoiceWhy>)> {
        let mut all = Vec::new();
        loop {
            let next = tokio::time::timeout(LIMIT, self.told.recv()).await;
            let Ok(Some(RouterMsg::Voice { now })) = next else {
                panic!("nothing more is told after {all:?}");
            };
            all.push((now.phase, now.why));
            if now.phase == phase {
                return all;
            }
        }
    }

    /// The device of the microphone `mic` streams or not.
    fn streams(&self, mic: usize, does: bool) {
        self.devices[mic].sound.store(does, Ordering::Relaxed);
    }

    /// Which devices' racks are on.
    fn racks(&self) -> [bool; 2] {
        [0, 1].map(|mic| self.devices[mic].rack.load(Ordering::Relaxed))
    }

    /// Since when the hub holds the mutes, by its file.
    fn kept_at(&self) -> i64 {
        Kept::read(&self.dir.path().join(KEPT)).unwrap().at_ms
    }

    /// Waits until the pages are told that so many microphones are heard.
    async fn told_mics(&mut self, mics: (u8, u8)) {
        loop {
            let next = tokio::time::timeout(LIMIT, self.told.recv()).await;
            let Ok(Some(RouterMsg::Voice { now })) = next else {
                panic!("{mics:?} is not told");
            };
            assert_ne!(now.phase, VoicePhase::Off, "{now:?}");
            if (now.phase, now.mics) == (VoicePhase::Recording, mics) {
                return;
            }
        }
    }

    /// The `voice` records so far, without their times.
    fn steps(&self) -> Vec<Value> {
        let records = self.records.try_iter().filter(|r| r["ev"] == "voice");
        records.collect()
    }

    fn files(&self) -> Vec<String> {
        let files = std::fs::read_dir(self.dir.path().join("voice")).unwrap();
        let name = |file: std::io::Result<std::fs::DirEntry>| file.unwrap().file_name();
        let names = files.map(|file| name(file).into_string().unwrap());
        let mut names: Vec<_> = names.collect();
        names.sort();
        names
    }

    fn kept(&self) -> bool {
        self.dir.path().join(KEPT).exists()
    }
}

fn names(steps: &[Value]) -> Vec<&str> {
    steps
        .iter()
        .map(|step| step["step"].as_str().unwrap())
        .collect()
}

#[tokio::test]
async fn a_tap_silences_the_hall_and_records_until_the_next_one() {
    use VoicePhase::{Ending, Off, Recording, Starting};
    let mut rig = Rig::new();
    // The ceiling was muted by somebody before.
    rig.live.set(CEILING, "mute", json!(true));
    rig.start().await;
    assert_eq!(rig.live.is_muted(), [true, true]);
    assert_eq!(rig.racks(), [true, true]);
    assert!(
        rig.kept(),
        "a hub that goes now gives it back at its next start"
    );
    assert_eq!(
        rig.told_until(Recording).await,
        [(Starting, None), (Recording, None)]
    );
    tokio::time::sleep(Duration::from_millis(300)).await;
    // Another tablet's tap finds it under way.
    let answer = rig.press(VoicePress::Start { sure: true }).await;
    assert_eq!((answer.state.phase, answer.refused), (Recording, None));
    assert!((300..5_000).contains(&answer.state.for_ms), "{answer:?}");
    assert_eq!((answer.state.mics, answer.state.of), (2, 2));

    let answer = rig.press(VoicePress::Stop).await;
    assert_eq!((answer.state.phase, answer.refused), (Ending, None));
    assert_eq!((answer.state.mics, answer.state.of), (0, 0));
    let told = rig.told_until(Off).await;
    assert_eq!(told.last(), Some(&(Off, None)));
    assert_eq!(rig.live.is_muted(), [false, true], "only what was open");
    assert!(!rig.kept());
    let steps = rig.steps();
    let wanted = ["silent", "start", "end", "end", "given back"];
    assert_eq!(names(&steps), wanted);
    assert_eq!(steps[1]["mics"], json!([1, 2]));
    // A file a microphone, numbered, of the same length.
    let files = rig.files();
    let (one, two) = (&files[0], &files[1]);
    assert_eq!(files.len(), 2, "{files:?}");
    assert_eq!(one.strip_suffix("-1.wav"), two.strip_suffix("-2.wav"));
    let ms = |end: &Value| end["ms"].as_i64().unwrap();
    for (end, (mic, file)) in steps[2..4].iter().zip([(1, one), (2, two)]) {
        assert_eq!(
            (&end["end"], &end["why"], &end["rate"], &end["lost"]),
            (&json!("tapped"), &Value::Null, &json!(96_000), &json!(0))
        );
        assert_eq!((&end["mic"], &end["file"]), (&json!(mic), &json!(file)));
        assert_eq!(end["peak_db"], json!(-12.0));
        assert!(ms(end) >= 100, "{end}");
    }
    assert!((ms(&steps[2]) - ms(&steps[3])).abs() <= 20, "{steps:?}");
    assert_eq!(steps[4]["opened"], 1);

    // The next one is another file.
    let again = rig.press(VoicePress::Stop).await;
    assert_eq!((again.state.phase, again.state.for_ms), (Off, 0));
}

#[tokio::test]
async fn it_does_not_start_in_an_event_and_asks_when_somebody_is_there() {
    let rig = Rig::new();
    let says = |view: LockView| *rig.lock.lock().unwrap() = view;
    says(LockView {
        sets: Vec::new(),
        error: Some("no answer".into()),
    });
    assert_eq!(rig.refused(true).await, Some(VoiceWhy::Unknown));
    says(locks(LockState::Event));
    assert_eq!(rig.refused(true).await, Some(VoiceWhy::Event));
    // The engineer has the set: only the plan says that a service runs.
    says(locks(LockState::Person));
    let plans = |plan| *rig.plan.lock().unwrap() = plan;
    plans(Ok(Plan {
        stop: true,
        ..NO_EVENT
    }));
    assert_eq!(rig.refused(true).await, Some(VoiceWhy::Event));
    plans(Err("no answer".into()));
    assert_eq!(rig.refused(true).await, Some(VoiceWhy::Unknown));
    plans(Ok(NO_EVENT));
    assert_eq!(rig.refused(false).await, Some(VoiceWhy::Sure));
    // A program there is no person.
    says(locks(LockState::Program));
    for kind in [HappeningKind::Speech, HappeningKind::Music] {
        *rig.hall.lock().unwrap() = kind;
        assert_eq!(rig.refused(false).await, Some(VoiceWhy::Sure));
    }
    *rig.hall.lock().unwrap() = HappeningKind::None;
    rig.live.set(HALL, "output_meter_level", json!(0.8));
    assert_eq!(rig.refused(false).await, Some(VoiceWhy::Sure));
    assert_eq!(rig.live.is_muted(), [false, false]);
    assert!(!rig.kept());
    assert_eq!(names(&rig.steps()), ["refused"; 8]);

    says(locks(LockState::Person));
    *rig.hall.lock().unwrap() = HappeningKind::Speech;
    let answer = rig.press(VoicePress::Start { sure: true }).await;
    assert_eq!(answer.state.phase, VoicePhase::Recording);
    rig.voice.stopped().await;
}

#[tokio::test]
async fn a_full_disk_or_a_live_that_is_away_starts_nothing() {
    let rig = Rig::over(tempfile::tempdir().unwrap(), Arc::default(), |cfg| {
        cfg.min_free_gb = 1_000_000;
    });
    assert_eq!(rig.refused(true).await, Some(VoiceWhy::Disk));
    let rig = Rig::new();
    rig.live.down.store(true, Ordering::Relaxed);
    assert_eq!(rig.refused(true).await, Some(VoiceWhy::Live));
    assert!(!rig.kept());
}

#[tokio::test(start_paused = true)]
async fn a_start_that_fails_half_way_gives_the_hall_back() {
    // No sound comes.
    let mut rig = Rig::new();
    rig.streams(0, false);
    rig.streams(1, false);
    let from = Instant::now();
    assert_eq!(rig.refused(false).await, Some(VoiceWhy::Sound));
    assert!(from.elapsed() >= FIRST);
    rig.told_until(VoicePhase::Off).await;
    assert_eq!(rig.live.is_muted(), [false, false]);
    assert_eq!(names(&rig.steps()), ["silent", "refused", "given back"]);
    assert_eq!((rig.files().len(), rig.kept()), (0, false));

    // A tap ends a start as well, and so does the hub's stop.
    for stops in [false, true] {
        let mut rig = Rig::new();
        rig.streams(1, false);
        let voice = Arc::clone(&rig.voice);
        let first =
            tokio::spawn(async move { voice.press(VoicePress::Start { sure: false }).await });
        rig.told_until(VoicePhase::Starting).await;
        let from = Instant::now();
        if stops {
            rig.voice.stopped().await;
        } else {
            let other = rig.press(VoicePress::Start { sure: true }).await;
            assert_eq!(other.state.phase, VoicePhase::Starting);
            rig.press(VoicePress::Stop).await;
        }
        let first = first.await.unwrap().unwrap();
        assert_eq!(
            (first.state.phase, first.refused),
            (VoicePhase::Ending, None)
        );
        let off = rig.told_until(VoicePhase::Off).await;
        assert_eq!(off.last(), Some(&(VoicePhase::Off, None)));
        assert!(from.elapsed() < FIRST);
        assert_eq!(rig.live.is_muted(), [false, false]);
        assert!(!rig.kept());
        if stops {
            assert_eq!(rig.racks(), [false, false]);
        }
    }

    // Live takes no mute: nothing is recorded in an open hall.
    let mut rig = Rig::new();
    rig.live.stuck.store(true, Ordering::Relaxed);
    assert_eq!(rig.refused(false).await, Some(VoiceWhy::Live));
    rig.told_until(VoicePhase::Off).await;
    assert_eq!(names(&rig.steps()), ["refused", "given back"]);
    assert!(!rig.kept());
}

#[tokio::test]
async fn somebody_who_opens_the_hall_ends_it_and_keeps_their_word() {
    let mut rig = Rig::new();
    rig.start().await;
    rig.live.set(HALL, "mute", json!(false));
    let told = rig.told_until(VoicePhase::Off).await;
    assert_eq!(
        told.last(),
        Some(&(VoicePhase::Off, Some(VoiceWhy::Opened)))
    );
    assert_eq!(rig.live.is_muted(), [false, false]);
    let steps = rig.steps();
    let wanted = ["silent", "start", "end", "end", "given back"];
    assert_eq!(names(&steps), wanted);
    assert_eq!(
        (&steps[2]["end"], &steps[2]["why"]),
        (&json!("broken"), &json!("opened"))
    );
    assert_eq!(steps[4]["opened"], 1, "the other one");
    // A page that comes later is told why, until somebody taps.
    let answer = rig.press(VoicePress::Stop).await;
    assert_eq!(answer.state, VoiceState::default());
    assert_eq!(
        rig.told_until(VoicePhase::Off).await,
        [(VoicePhase::Off, None)]
    );
}

#[tokio::test]
async fn live_is_asked_until_the_hall_is_open_again() {
    let mut rig = Rig::new();
    rig.start().await;
    rig.told_until(VoicePhase::Recording).await;
    rig.live.down.store(true, Ordering::Relaxed);
    rig.press(VoicePress::Stop).await;
    let ending = (VoicePhase::Ending, None);
    assert_eq!(rig.told_until(VoicePhase::Ending).await, [ending]);
    assert_eq!(rig.told_until(VoicePhase::Ending).await, [ending]);
    let late = (VoicePhase::Ending, Some(VoiceWhy::Live));
    assert_eq!(rig.told_until(VoicePhase::Ending).await, [late]);
    // A tap is answered meanwhile.
    let answer = rig.press(VoicePress::Start { sure: true }).await;
    assert_eq!((answer.state.phase, answer.state.why), late);
    assert!(rig.kept());
    // It tries again and again, and says so once.
    tokio::time::sleep(AGAIN * 2 + AGAIN / 2).await;
    rig.live.down.store(false, Ordering::Relaxed);
    assert_eq!(
        rig.told_until(VoicePhase::Off).await,
        [(VoicePhase::Off, None)]
    );
    assert_eq!(rig.live.is_muted(), [false, false]);
    let steps = rig.steps();
    let wanted = [
        "silent",
        "start",
        "end",
        "end",
        "not given back",
        "given back",
    ];
    assert_eq!(names(&steps), wanted);
}

#[tokio::test]
async fn each_mute_is_given_back_for_itself_and_once() {
    let mut rig = Rig::new();
    rig.start().await;
    // The ceiling's track has another name now.
    rig.live.renamed.store(true, Ordering::Relaxed);
    rig.press(VoicePress::Stop).await;
    let late = (VoicePhase::Ending, Some(VoiceWhy::Live));
    while rig.told_until(VoicePhase::Ending).await.last() != Some(&late) {}
    assert_eq!(rig.live.is_muted(), [false, true]);
    let kept = Kept::read(&rig.dir.path().join(KEPT)).unwrap();
    assert_eq!(
        kept.open.len(),
        1,
        "a hub that goes now leaves the PA alone"
    );
    // Whoever mutes the PA after that means it.
    rig.live.set(HALL, "mute", json!(true));
    rig.live.renamed.store(false, Ordering::Relaxed);
    rig.told_until(VoicePhase::Off).await;
    assert_eq!(rig.live.is_muted(), [true, false]);
    let steps = rig.steps();
    let last = steps.last().unwrap();
    assert_eq!((&last["opened"], &last["of"]), (&json!(2), &json!(2)));
}

#[tokio::test]
async fn an_event_put_into_the_plan_meanwhile_ends_it() {
    let mut rig = Rig::new();
    rig.start().await;
    let plans = |plan| *rig.plan.lock().unwrap() = plan;
    // An answer that does not come changes nothing.
    plans(Err("no answer".into()));
    tokio::time::sleep(Duration::from_millis(500)).await;
    let answer = rig.press(VoicePress::Start { sure: true }).await;
    assert_eq!(answer.state.phase, VoicePhase::Recording);
    let plans = |plan| *rig.plan.lock().unwrap() = plan;
    plans(Ok(Plan {
        stop: true,
        ..NO_EVENT
    }));
    let told = rig.told_until(VoicePhase::Off).await;
    assert_eq!(told.last(), Some(&(VoicePhase::Off, Some(VoiceWhy::Event))));
}

#[tokio::test]
async fn a_folder_that_is_not_there_stops_only_the_recording() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("voice"), "a file").unwrap();
    let kept = Kept {
        at_ms: now_ms(),
        open: mutes::mutes_of(&cfg(dir.path()).silence).unwrap(),
    };
    kept.write(&dir.path().join(KEPT)).unwrap();
    let live = Arc::<Live>::default();
    for track in [HALL, CEILING] {
        live.set(track, "mute", json!(true));
        live.set(track, "output_meter_level", json!(0.0));
    }
    let mut rig = Rig::over(dir, live, |_| {});
    rig.told_until(VoicePhase::Off).await;
    assert_eq!(rig.live.is_muted(), [false, false]);
    assert_eq!(rig.refused(true).await, Some(VoiceWhy::Disk));
}

/// A hub over a Live whose mutes are open, and a mute of a mixer's strip
/// kept `before_ms` ago, once it has looked at it.
async fn with_a_mixers_mute(before_ms: i64) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let pa = SilenceCfg {
        anchor: Anchor::Strip { id: "pa".into() },
        path: None,
    };
    let kept = Kept {
        at_ms: now_ms() - before_ms,
        open: mutes::mutes_of(&[pa]).unwrap(),
    };
    kept.write(&dir.path().join(KEPT)).unwrap();
    let live = Arc::<Live>::default();
    for track in [HALL, CEILING] {
        live.set(track, "mute", json!(false));
        live.set(track, "output_meter_level", json!(0.0));
    }
    let mut rig = Rig::over(dir, live, |_| {});
    let told = tokio::time::timeout(LIMIT, rig.told_until(VoicePhase::Off)).await;
    assert_eq!(told.unwrap().last(), Some(&(VoicePhase::Off, None)));
    rig
}

#[tokio::test]
async fn the_mutes_of_a_mixer_that_is_not_there_wait_for_it() {
    // #385: the Live is back in its place, and has no such strips. #390: the
    // mixer may be back too, and its strips are as they were.
    let rig = with_a_mixers_mute(1_000).await;
    assert!(rig.dir.path().join(KEPT).exists());
    rig.start().await;
}

#[tokio::test]
async fn old_mutes_of_a_mixer_that_is_not_there_wait_no_more() {
    let rig = with_a_mixers_mute(mutes::LEFT_MS + 1_000).await;
    assert!(!rig.dir.path().join(KEPT).exists());
    rig.start().await;
}

#[tokio::test]
async fn a_recording_with_a_gap_says_so() {
    let mut rig = Rig::new();
    rig.start().await;
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    rig.streams(1, false);
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    rig.press(VoicePress::Stop).await;
    let told = rig.told_until(VoicePhase::Off).await;
    assert_eq!(told.last(), Some(&(VoicePhase::Off, Some(VoiceWhy::Gaps))));
    let steps = rig.steps();
    let missing = |end: &Value| end["missing_ms"].as_i64().unwrap();
    assert!(missing(&steps[2]) <= GAPS_MS, "{steps:?}");
    assert!(missing(&steps[3]) >= 1_000, "{steps:?}");
}

#[tokio::test]
async fn a_microphone_that_does_not_come_is_left_out_and_told() {
    let mut rig = Rig::new();
    rig.streams(0, false);
    let from = Instant::now();
    rig.start().await;
    assert!(from.elapsed() >= FIRST);
    rig.told_mics((1, 2)).await;
    rig.press(VoicePress::Stop).await;
    let told = rig.told_until(VoicePhase::Off).await;
    assert_eq!(told.last(), Some(&(VoicePhase::Off, None)));
    let steps = rig.steps();
    assert_eq!(names(&steps), ["silent", "start", "end", "given back"]);
    assert_eq!(
        (&steps[1]["mics"], &steps[1]["of"]),
        (&json!([2]), &json!(2))
    );
    let files = rig.files();
    assert_eq!(files.len(), 1, "{files:?}");
    assert!(files[0].ends_with("-2.wav"), "{files:?}");
}

#[tokio::test]
async fn the_files_begin_together_when_the_last_microphone_comes() {
    let rig = Rig::new();
    rig.streams(1, false);
    let voice = Arc::clone(&rig.voice);
    let start = tokio::spawn(async move { voice.press(VoicePress::Start { sure: false }).await });
    tokio::time::sleep(Duration::from_millis(700)).await;
    rig.streams(1, true);
    let answer = start.await.unwrap().unwrap();
    assert_eq!((answer.state.mics, answer.state.of), (2, 2));
    tokio::time::sleep(Duration::from_millis(300)).await;
    rig.voice.stopped().await;
    let steps = rig.steps();
    let ms = |step: &Value| step["ms"].as_i64().unwrap();
    assert!(ms(&steps[2]) >= 100, "{steps:?}");
    assert!((ms(&steps[2]) - ms(&steps[3])).abs() <= 50, "{steps:?}");
}

#[tokio::test]
async fn a_live_that_does_not_answer_holds_up_no_other_microphone() {
    let mut rig = Rig::new();
    rig.devices[1].hangs.store(true, Ordering::Relaxed);
    let from = Instant::now();
    rig.start().await;
    assert!(from.elapsed() < FIRST + LOOK);
    rig.told_mics((1, 2)).await;
    rig.devices[1].hangs.store(false, Ordering::Relaxed);
    rig.voice.stopped().await;
    assert_eq!(rig.racks(), [false, false]);
}

#[tokio::test]
async fn an_interface_at_another_rate_ends_only_its_own_file() {
    let mut rig = Rig::new();
    rig.start().await;
    rig.told_mics((2, 2)).await;
    rig.devices[0].rate.store(48_000, Ordering::Relaxed);
    rig.told_mics((1, 2)).await;
    rig.press(VoicePress::Stop).await;
    let told = rig.told_until(VoicePhase::Off).await;
    assert_eq!(told.last(), Some(&(VoicePhase::Off, Some(VoiceWhy::Gaps))));
    let steps = rig.steps();
    let wanted = ["silent", "start", "heard", "end", "end", "given back"];
    assert_eq!(names(&steps), wanted);
    assert_eq!(steps[3]["error"], "the sound's rate changed");
    assert!(steps[4]["file"].is_string(), "{steps:?}");
    assert_eq!(rig.files().len(), 2, "both as far as they came");

    // Of all of them: nothing is recorded any more.
    let mut rig = Rig::new();
    rig.start().await;
    for device in rig.devices.iter() {
        device.rate.store(48_000, Ordering::Relaxed);
    }
    let from = Instant::now();
    let told = rig.told_until(VoicePhase::Off).await;
    assert_eq!(told.last(), Some(&(VoicePhase::Off, Some(VoiceWhy::Disk))));
    assert!(from.elapsed() < GONE);
}

#[tokio::test]
async fn a_file_the_disk_lost_is_told_and_the_other_is_whole() {
    let mut rig = Rig::new();
    rig.start().await;
    rig.told_mics((2, 2)).await;
    let first = rig.files()[0].clone();
    std::fs::remove_file(rig.dir.path().join("voice").join(first)).unwrap();
    rig.press(VoicePress::Stop).await;
    let told = rig.told_until(VoicePhase::Off).await;
    assert_eq!(told.last(), Some(&(VoicePhase::Off, Some(VoiceWhy::Disk))));
    let steps = rig.steps();
    let wanted = ["silent", "start", "end", "end", "given back"];
    assert_eq!(names(&steps), wanted);
    assert!(steps[2]["error"].is_string(), "{steps:?}");
    assert!(steps[3]["file"].is_string(), "{steps:?}");
    assert_eq!(rig.files().len(), 1);
}

/// Without it a hub that went after a long recording would leave the hall
/// muted.
#[tokio::test]
async fn the_kept_mutes_say_that_the_hub_still_holds_them() {
    let rig = Rig::new();
    rig.start().await;
    let first = rig.kept_at();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(rig.kept_at() > first + 100);
    rig.voice.stopped().await;
    assert!(!rig.kept());
}

#[tokio::test]
async fn a_microphone_that_goes_away_does_not_end_the_others() {
    let mut rig = Rig::new();
    rig.start().await;
    rig.told_mics((2, 2)).await;
    rig.streams(0, false);
    rig.told_mics((1, 2)).await;
    rig.streams(0, true);
    rig.told_mics((2, 2)).await;
    rig.press(VoicePress::Stop).await;
    // Of the one file a piece is missing.
    let told = rig.told_until(VoicePhase::Off).await;
    assert_eq!(told.last(), Some(&(VoicePhase::Off, Some(VoiceWhy::Gaps))));
    let steps = rig.steps();
    let wanted = [
        "silent",
        "start",
        "heard",
        "heard",
        "end",
        "end",
        "given back",
    ];
    assert_eq!(names(&steps), wanted);
    assert_eq!((&steps[2]["mics"], &steps[2]["of"]), (&json!(1), &json!(2)));
}

/// A rehearsal in the singers' ears, in the plan's time of an event.
#[tokio::test]
async fn in_an_event_it_records_only_behind_a_pa_that_somebody_muted() {
    let mut rig = Rig::new();
    let running = Plan {
        stop: true,
        ..NO_EVENT
    };
    *rig.plan.lock().unwrap() = Ok(running);
    *rig.lock.lock().unwrap() = locks(LockState::Event);
    // The ceiling's mute is not the PA's.
    rig.live.set(CEILING, "mute", json!(true));
    assert_eq!(rig.refused(true).await, Some(VoiceWhy::Event));
    rig.live.set(CEILING, "mute", json!(false));
    rig.live.set(HALL, "mute", json!(true));
    assert_eq!(rig.refused(false).await, Some(VoiceWhy::Sure));
    assert_eq!(rig.live.is_muted(), [true, false]);
    let answer = rig.press(VoicePress::Start { sure: true }).await;
    assert_eq!(answer.state.phase, VoicePhase::Recording);
    // Neither the locks nor the plan end it, asked again and again.
    tokio::time::sleep(LOOK * 2 + LOOK / 2).await;
    let answer = rig.press(VoicePress::Start { sure: true }).await;
    assert_eq!(answer.state.phase, VoicePhase::Recording);
    assert_eq!(rig.live.is_muted(), [true, true]);
    // The engineer opens the PA.
    rig.live.set(HALL, "mute", json!(false));
    let told = rig.told_until(VoicePhase::Off).await;
    let opened = (VoicePhase::Off, Some(VoiceWhy::Opened));
    assert_eq!(told.last(), Some(&opened));
    assert_eq!(rig.live.is_muted(), [false, false]);
}

#[tokio::test]
async fn a_hub_that_stops_gives_the_hall_back_and_closes_the_file() {
    let rig = Rig::new();
    rig.start().await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    rig.voice.stopped().await;
    assert_eq!(rig.live.is_muted(), [false, false]);
    assert!(!rig.kept());
    let steps = rig.steps();
    assert_eq!(rig.racks(), [false, false], "none costs Live's audio");
    assert_eq!(steps[2]["end"], "hub stopped");
    let files = [&steps[2]["file"], &steps[3]["file"]];
    assert_eq!(rig.files(), files.map(|file| file.as_str().unwrap()));
    assert!(rig.voice.press(VoicePress::Stop).await.is_none());
    rig.voice.stopped().await;
}

#[tokio::test]
async fn the_next_hub_gives_back_what_a_dead_one_left() {
    let rig = Rig::new();
    rig.start().await;
    // Live is away as the hub stops.
    rig.live.down.store(true, Ordering::Relaxed);
    rig.voice.stopped().await;
    assert!(rig.kept());
    assert_eq!(rig.live.is_muted(), [true, true]);

    let kept = std::fs::read_to_string(rig.dir.path().join(KEPT)).unwrap();
    let mut kept: Kept = serde_json::from_str(&kept).unwrap();
    for (age, muted, why) in [
        (0, false, None),
        (mutes::LEFT_MS + 60_000, true, Some(VoiceWhy::Left)),
    ] {
        let dir = tempfile::tempdir().unwrap();
        kept.at_ms = now_ms() - age;
        kept.write(&dir.path().join(KEPT)).unwrap();
        let live = Arc::<Live>::default();
        for track in [HALL, CEILING] {
            live.set(track, "mute", json!(true));
            live.set(track, "output_meter_level", json!(0.0));
        }
        let mut next = Rig::over(dir, live, |_| {});
        let told = next.told_until(VoicePhase::Off).await;
        assert_eq!(told.last(), Some(&(VoicePhase::Off, why)));
        assert_eq!(next.live.is_muted(), [muted; 2]);
        assert!(!next.kept());
        assert_eq!(names(&next.steps())[0], "found");
    }
}

/// Two microphones of which so many matrices came, the last with a voice.
fn came(one: u64, two: u64) -> Heard {
    Heard {
        mics: vec![Some(one), Some(two)],
        voiced: one + two,
    }
}

/// The state after `ms` of a recording in which nothing went wrong.
fn looked(ms: u64) -> (Watch, Instant) {
    let since = Instant::now();
    let mut watch = Watch::new(since, None, 2);
    let now = since + Duration::from_millis(ms);
    assert_eq!(watch.look(now, &came(1, 1), false, Some(true)), None);
    (watch, now)
}

#[test]
fn a_recording_ends_after_four_hours() {
    let (mut watch, now) = looked(4 * 3_600_000 - 1_000);
    let end = watch.look(now + LOOK, &came(2, 2), false, Some(true));
    assert_eq!(end, Some(End::Longest));
    // Its file is below what a wav can be.
    assert!(LONGEST.as_secs() * 96_000 * 3 < u64::from(u32::MAX));
}

#[test]
fn it_ends_when_nobody_was_heard_for_twenty_minutes() {
    let (mut watch, now) = looked(60_000);
    let quiet = |matrices| Heard {
        mics: vec![Some(matrices); 2],
        voiced: 2,
    };
    let over = now + Duration::from_mins(20);
    let before = over - LOOK;
    assert_eq!(watch.look(before, &quiet(2), false, Some(true)), None);
    let end = watch.look(over, &quiet(3), false, Some(true));
    assert_eq!(end, Some(End::Quiet));
    // One word in one of them, and it goes on.
    let word = Heard {
        voiced: 3,
        ..quiet(4)
    };
    assert_eq!(watch.look(over, &word, false, Some(true)), None);
}

#[test]
fn it_ends_when_an_event_begins_or_the_hall_is_opened() {
    let (mut watch, now) = looked(1_000);
    let end = watch.look(now, &came(2, 2), true, Some(true));
    assert_eq!(end, Some(End::Broken(VoiceWhy::Event)));
    let end = watch.look(now, &came(3, 3), false, Some(false));
    assert_eq!(end, Some(End::Broken(VoiceWhy::Opened)));
    // The plan said when, whoever has the sets by then.
    watch.event = Some(now + LOOK);
    assert_eq!(watch.look(now, &came(4, 4), false, Some(true)), None);
    let end = watch.look(now + LOOK, &came(5, 5), false, Some(true));
    assert_eq!(end, Some(End::Broken(VoiceWhy::Event)));
}

#[tokio::test]
async fn a_recording_is_over_when_the_next_event_begins() {
    let mut rig = Rig::new();
    *rig.plan.lock().unwrap() = Ok(Plan {
        next_in: Some(Duration::from_millis(1_500)),
        ..NO_EVENT
    });
    let from = Instant::now();
    rig.start().await;
    // What it said last counts on when it does not answer any more.
    *rig.plan.lock().unwrap() = Err("no answer".into());
    let told = rig.told_until(VoicePhase::Off).await;
    assert_eq!(told.last(), Some(&(VoicePhase::Off, Some(VoiceWhy::Event))));
    assert!(from.elapsed() >= Duration::from_millis(1_500));
    assert_eq!(rig.live.is_muted(), [false, false]);
}

#[test]
fn sound_or_a_live_that_is_gone_for_five_seconds_ends_it() {
    let ms = Duration::from_millis;
    let hall = Some(true);
    let (mut watch, now) = looked(1_000);
    assert_eq!(watch.look(now + ms(4_999), &came(1, 1), false, hall), None);
    assert_eq!(watch.heard(now + ms(4_999)), 2);
    let end = watch.look(now + ms(5_000), &came(1, 1), false, hall);
    assert_eq!(end, Some(End::Broken(VoiceWhy::Sound)));

    // One of the two is enough.
    let (mut watch, now) = looked(1_000);
    assert_eq!(watch.look(now + ms(5_000), &came(1, 2), false, hall), None);
    assert_eq!(watch.heard(now + ms(5_000)), 1);
    // Nothing is written any more of the other one, whatever comes.
    let over = Heard {
        mics: vec![Some(3), None],
        voiced: 9,
    };
    assert_eq!(watch.look(now + ms(6_000), &over, false, hall), None);
    assert_eq!(watch.heard(now + ms(6_000)), 1);
    let end = watch.look(now + ms(11_000), &over, false, hall);
    assert_eq!(end, Some(End::Broken(VoiceWhy::Sound)));

    let (mut watch, now) = looked(1_000);
    assert_eq!(watch.look(now + ms(4_999), &came(2, 2), false, None), None);
    let end = watch.look(now + ms(5_000), &came(3, 3), false, None);
    assert_eq!(end, Some(End::Broken(VoiceWhy::Live)));
}

#[test]
fn no_file_is_told_before_why_it_ended() {
    let opened = End::Broken(VoiceWhy::Opened);
    let (disk, gaps) = (Some(VoiceWhy::Disk), Some(VoiceWhy::Gaps));
    assert_eq!(trouble(opened, disk), disk);
    assert_eq!(trouble(opened, gaps), Some(VoiceWhy::Opened));
    assert_eq!(trouble(opened, None), Some(VoiceWhy::Opened));
    assert_eq!(trouble(End::Tapped, gaps), gaps);
    assert_eq!(trouble(End::Longest, None), None);
    // Of many files the worst.
    assert_eq!(worst(&[None, gaps, disk]), disk);
    assert_eq!(worst(&[None, gaps]), gaps);
    assert_eq!(worst(&[None, None]), None);
    // One without a sound beside whole ones is a gap.
    let sound = Some(VoiceWhy::Sound);
    assert_eq!(worst(&[None, sound]), gaps);
    assert_eq!(worst(&[sound, sound]), sound);
    assert_eq!(worst(&[sound, disk]), disk);
}

#[test]
fn a_block_that_was_lost_or_a_fifth_of_a_second_is_a_gap() {
    let done = |lost, missing_ms| Done {
        file: "voice-1.wav".into(),
        ms: 1_000,
        rate: 96_000,
        peak: 0.5,
        lost,
        missing_ms,
    };
    assert!(!has_gaps(&done(0, GAPS_MS)));
    assert!(has_gaps(&done(0, GAPS_MS + 1)));
    assert!(has_gaps(&done(1, 0)));
}

#[test]
fn a_file_is_named_by_its_day_and_time() {
    let name = name_of(1_798_456_860_000);
    let digits =
        |part: &str, count| part.len() == count && part.bytes().all(|b| b.is_ascii_digit());
    let parts: Vec<&str> = name.split('-').collect();
    let [stem, year, month, day, time] = parts[..] else {
        panic!("{name}");
    };
    assert_eq!((stem, year, month), ("voice", "2026", "12"));
    assert!(digits(day, 2) && digits(time, 6), "{name}");
}
