use std::collections::BTreeMap as Map;

use fohmixer_proto::client::{ValueItem, hub_key};
use fohmixer_proto::happening::Happening;
use fohmixer_proto::layout::{Anchor, LufsPoint, LufsSpec};
use fohmixer_proto::lock::SetLock;
use fohmixer_proto::lufs::wire::{DeviceKind, Reading};
use tokio::sync::mpsc::UnboundedReceiver;

use super::super::RouterIo;
use super::super::markers::TRACKS;
use super::super::tests::records;
use super::*;
use crate::config::{HappeningCfg, HappeningStripCfg, TakesCfg, TakesPair};
use crate::live::ConnectInfo;
use crate::live::client::{LiveEvent, Script, scripted};
use crate::rules::HubState;
use crate::rules::happening::PAUSE_MS;
use crate::rules::lufs::{Act, Answer, Fader, LufsStrip};
use crate::rules::silent_start::AGAIN_MS;

/// When the hall was judged first.
const FROM: u64 = 1_000;
/// From then on it is known that nothing is heard.
const QUIET: u64 = FROM + PAUSE_MS;

/// A router over the band's Live, answered by the test, that has judged the
/// hall for a while and heard nothing; the sets are free.
struct Rig {
    router: Router,
    own: UnboundedReceiver<RouterMsg>,
    records: std::sync::mpsc::Receiver<Value>,
    band: Script,
    _dir: tempfile::TempDir,
    _told: tokio::sync::watch::Receiver<Happening>,
}

impl Rig {
    fn new() -> Self {
        Self::judged_from(FROM)
    }

    fn judged_from(from: u64) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let (live, band) = scripted("band");
        let (tx, own) = tokio::sync::mpsc::unbounded_channel();
        let (events, records) = crate::events::EventLog::channel(64);
        let (to, _told) = tokio::sync::watch::channel(Happening::default());
        let cfg = HappeningCfg {
            speech: Vec::new(),
            music: Vec::new(),
            songs: "band".into(),
        };
        let mut router = Router::new(
            Map::from([("band".to_string(), live)]),
            HubState::default(),
            dir.path().to_path_buf(),
            RouterIo { tx, events },
        )
        .with_happening(cfg, to)
        .with_takes(Some(TakesCfg {
            instance: "band".into(),
            switch: "TAKES #".into(),
            pairs: vec![TakesPair {
                vocal: "Vox 1".into(),
                helper: "Vox 1 REC take".into(),
            }],
        }))
        .with_lock();
        router.happening_tick(from, 0);
        let mut rig = Self {
            router,
            own,
            records,
            band,
            _dir: dir,
            _told,
        };
        rig.live(LiveEvent::Connected(ConnectInfo::default()));
        rig.plays(false);
        rig.held_by(LockState::Free);
        while rig.band.try_call().is_some() {}
        rig.steps();
        rig
    }

    fn live(&mut self, event: LiveEvent) {
        self.router.handle(RouterMsg::Live {
            instance: "band".into(),
            event,
        });
    }

    fn plays(&mut self, plays: bool) {
        let key = self.router.transport["band"].key.clone();
        self.router.on_transport(&key, &json!(plays));
    }

    fn held_by(&mut self, state: LockState) {
        let sets = vec![SetLock {
            id: "band-live".into(),
            state,
            who: None,
            since: None,
            until: None,
        }];
        self.router.lock_told(LockView { sets, error: None });
    }

    /// The takes' switch track found and heard.
    fn takes(&mut self, on: bool) {
        let names = ["Vox 1", "TAKES #", "Vox 1 REC take"].map(|n| json!({"name": n}));
        let list = hub_key("band", "live_set", TRACKS, false);
        self.router.reverb.lists.insert(list, json!(names));
        self.router.takes_connected("band");
        self.router.takes_lists();
        self.router.takes_delivery(vec![ValueItem {
            sub: hub_key("band", "live_set tracks 1", "mute", false),
            value: Some(json!(!on)),
            display: None,
            error: None,
        }]);
        // What the takes read then is not looked at here.
        while self.band.try_call().is_some() {}
    }

    /// The one strip of `instance`, no music strip, says `tenths` at `now`,
    /// and the hall is judged.
    fn strip_says(&mut self, instance: &str, tenths: i16, now: u64) {
        let target = "live_set tracks 7".to_string();
        let spec = LufsSpec { target: None };
        let lufs = &mut self.router.lufs;
        lufs.points = vec![LufsPoint {
            instance: instance.into(),
            anchor: Anchor::TrackAt { index: 7 },
            target: target.clone(),
            spec,
            label: "Vox 1".into(),
            mic: false,
        }];
        let strip = LufsStrip {
            instance: instance.into(),
            target,
            track: Some("Vox 1".into()),
            spec,
            label: "Vox 1".into(),
            mic: false,
            told: false,
        };
        let reading = Reading {
            kind: DeviceKind::Lufs,
            device: 1,
            version: String::new(),
            parents: ["Vox 1", "Set", "-", "-"].map(str::to_string),
            first: tenths,
            second: tenths,
            port: None,
        };
        lufs.rule.connected(instance, now);
        lufs.rule.named(instance, "Set", now);
        lufs.rule.set_strips(vec![strip], true, now);
        let fader = Fader {
            volume: Some(0.85),
            mute: Some(false),
            pan: None,
            arm: None,
        };
        lufs.rule.fader(instance, "live_set tracks 7", fader, now);
        let asks = lufs.rule.reading(&reading, now);
        let Some(Act::Confirm { key, ask, .. }) = asks.last() else {
            panic!("{asks:?}");
        };
        lufs.rule.answered(key, instance, *ask, Answer::Ours, now);
        lufs.rule.reading(&reading, now);
        assert_eq!(lufs.rule.items()[0].tenths, Some(tenths));
        self.router.happening_tick(now, 0);
    }

    /// The commands of the next call to Live, if there is one.
    async fn commands(&mut self) -> Vec<Value> {
        for _ in 0..100 {
            if let Some(call) = self.band.try_call() {
                return call.commands;
            }
            tokio::task::yield_now().await;
        }
        Vec::new()
    }

    /// Whether Live is asked for a start; its other calls are passed over.
    async fn asked(&mut self) -> bool {
        loop {
            match self.commands().await.first() {
                Some(command) if command["name"] == "silent_start" => return true,
                Some(_) => {}
                None => return false,
            }
        }
    }

    /// What the log says of it since the last look.
    fn steps(&self) -> Vec<(String, Value)> {
        records(&self.records)
            .into_iter()
            .filter(|record| record["ev"] == "silent_start")
            .map(|record| {
                assert_eq!(record["instance"], "band");
                (
                    record["step"].as_str().unwrap().to_string(),
                    record["why"].clone(),
                )
            })
            .collect()
    }

    /// The script's answer to the call that waits, if there is one.
    async fn answered(&mut self, slot: Value) -> bool {
        let Some(call) = self.band.try_call() else {
            return false;
        };
        assert_eq!(
            call.commands,
            [json!({"target": "live_set", "name": "silent_start", "args": {}})]
        );
        call.answer(vec![slot]);
        loop {
            let msg = self.own.recv().await.unwrap();
            if matches!(msg, RouterMsg::SilentStart { .. }) {
                self.router.handle(msg);
                return true;
            }
        }
    }
}

fn step(step: &str, why: Value) -> (String, Value) {
    (step.to_string(), why)
}

#[tokio::test]
async fn a_start_that_is_owed_waits_until_nobody_hears_the_band() {
    let mut rig = Rig::new();
    let mut now = QUIET + PAUSE_MS;
    rig.router.silent_start_tick(now);
    assert_eq!(rig.steps(), [], "none is owed");
    assert!(rig.band.try_call().is_none());

    rig.live(LiveEvent::StartOwed(true));
    assert_eq!(rig.steps(), [step("owed", Value::Null)]);
    rig.held_by(LockState::Person);
    rig.plays(true);
    rig.router.happening_band_heard(now);
    rig.router.silent_start_tick(now);
    assert_eq!(rig.steps(), [step("waits", json!("person"))]);
    let status = rig.router.silent_start_status().unwrap();
    assert_eq!(status.instance, "band");
    assert_eq!(status.waits.as_deref(), Some("person"));
    rig.held_by(LockState::Event);
    rig.router.silent_start_tick(now);
    assert_eq!(rig.steps(), [step("waits", json!("plays"))]);
    rig.plays(false);
    now += PAUSE_MS - 1;
    rig.router.silent_start_tick(now);
    assert_eq!(rig.steps(), [step("waits", json!("sounds"))]);
    assert!(rig.band.try_call().is_none());

    now += 1;
    rig.router.silent_start_tick(now);
    let why = json!({"ok": true, "data": "Live stood still for 4.8 s"});
    assert!(rig.answered(why).await);
    assert_eq!(
        rig.steps(),
        [step("asked", json!("Live stood still for 4.8 s"))]
    );
    assert_eq!(rig.router.silent_start_status().unwrap().waits, None);
    rig.live(LiveEvent::StartOwed(false));
    assert_eq!(rig.steps(), [step("made", Value::Null)]);
    assert_eq!(rig.router.silent_start_status(), None);
}

#[tokio::test]
async fn a_refused_one_says_why() {
    let mut rig = Rig::new();
    rig.live(LiveEvent::StartOwed(true));
    rig.router.silent_start_tick(QUIET);
    let why = "not now: Live is not calm yet";
    assert!(rig.answered(json!({"ok": false, "error": why})).await);
    assert_eq!(
        rig.steps(),
        [step("owed", Value::Null), step("refused", json!(why))]
    );
    // It costs no longer pause each time; no answer at all does.
    let mut now = QUIET;
    for (pauses, spoke) in [(1, true), (1, true), (1, false), (1, false), (2, false)] {
        now += pauses * AGAIN_MS;
        rig.router.silent_start_tick(now - 1);
        assert!(!rig.asked().await, "{pauses} {spoke}");
        rig.router.silent_start_tick(now);
        assert!(rig.asked().await, "{pauses} {spoke}");
        let refusal = vec![json!({"ok": false, "error": why})];
        let answer = spoke.then_some(refusal).ok_or(LiveError::Offline);
        rig.router.silent_start_answer("band", answer);
    }
    assert_eq!(
        answer_of(Err(LiveError::Offline)),
        Err(json!("instance offline"))
    );
    assert_eq!(answer_of(Ok(Vec::new())), Err(Value::Null));
}

#[tokio::test]
async fn nothing_is_known_of_the_hall_right_after_the_hubs_start() {
    let mut rig = Rig::new();
    rig.live(LiveEvent::StartOwed(true));
    rig.router.silent_start_tick(QUIET - 1);
    assert_eq!(
        rig.steps(),
        [step("owed", Value::Null), step("waits", json!("sounds"))]
    );
}

#[tokio::test]
async fn a_live_that_went_owes_nothing_and_another_one_is_not_asked() {
    let mut rig = Rig::new();
    rig.live(LiveEvent::StartOwed(true));
    rig.live(LiveEvent::Disconnected);
    rig.router.handle(RouterMsg::Live {
        instance: "master".into(),
        event: LiveEvent::StartOwed(true),
    });
    rig.router.silent_start_tick(QUIET);
    assert!(rig.band.try_call().is_none());
    assert_eq!(rig.steps(), [step("owed", Value::Null)]);
    // Its next script owes one anew.
    rig.live(LiveEvent::StartOwed(true));
    assert_eq!(rig.steps(), [step("owed", Value::Null)]);
}

#[tokio::test]
async fn it_waits_while_somebody_works_in_the_sets_or_nobody_knows() {
    let mut rig = Rig::new();
    rig.live(LiveEvent::StartOwed(true));
    rig.router.lock_told(crate::lock::unknown());
    rig.router.silent_start_tick(QUIET);
    rig.held_by(LockState::Program);
    rig.router.silent_start_tick(QUIET);
    rig.held_by(LockState::Free);
    let mut voice = crate::voice::Now {
        phase: VoicePhase::Ending,
        since: None,
        mics: (0, 0),
        why: None,
    };
    rig.router.voice_told(voice);
    rig.router.silent_start_tick(QUIET);
    assert_eq!(
        rig.steps(),
        [
            step("owed", Value::Null),
            step("waits", json!("lock")),
            step("waits", json!("program")),
            step("waits", json!("voice")),
        ]
    );
    assert!(rig.band.try_call().is_none());
    voice.phase = VoicePhase::Off;
    rig.router.voice_told(voice);
    rig.router.silent_start_tick(QUIET);
    assert!(rig.answered(json!({"ok": true, "data": "why"})).await);
}

#[test]
fn without_a_lock_nobody_holds_the_sets() {
    assert_eq!(held(None), None);
}

#[tokio::test]
async fn a_band_whose_loudness_nobody_knows_counts_as_heard() {
    let mut rig = Rig::new();
    let io = rig.router.happening.as_mut().unwrap();
    io.music_of(vec![HappeningStripCfg {
        instance: "band".into(),
        label: "gone".into(),
    }]);
    rig.router.happening_tick(QUIET, 0);
    rig.live(LiveEvent::StartOwed(true));
    rig.router.silent_start_tick(QUIET);
    assert_eq!(
        rig.steps(),
        [step("owed", Value::Null), step("waits", json!("sounds"))]
    );
}

#[tokio::test]
async fn a_singer_who_speaks_through_that_live_holds_it_back() {
    let mut rig = Rig::new();
    rig.strip_says("band", -300, QUIET);
    rig.live(LiveEvent::StartOwed(true));
    rig.router.silent_start_tick(QUIET + PAUSE_MS - 1);
    assert_eq!(
        rig.steps(),
        [step("owed", Value::Null), step("waits", json!("sounds"))]
    );
    rig.router.silent_start_tick(QUIET + PAUSE_MS);
    assert!(rig.answered(json!({"ok": true, "data": "why"})).await);
    // Through another Live they do not.
    let mut rig = Rig::new();
    rig.strip_says("mbc", -300, QUIET);
    rig.live(LiveEvent::StartOwed(true));
    rig.router.silent_start_tick(QUIET);
    assert!(rig.answered(json!({"ok": true, "data": "why"})).await);
}

#[tokio::test]
async fn the_takes_that_it_switched_off_go_on_again() {
    let mut rig = Rig::new();
    rig.takes(true);
    rig.live(LiveEvent::StartOwed(true));
    rig.router.silent_start_tick(QUIET);
    while !rig.commands().await.is_empty() {}
    // The playhead is back at the set's beginning.
    rig.live(LiveEvent::StartOwed(false));
    rig.takes(false);
    rig.router.silent_start_tick(QUIET + 3_000);
    assert_eq!(
        rig.commands().await,
        [json!({"target": "live_set tracks 1", "name": "set_prop",
            "args": {"prop": "mute", "value": false}})]
    );
    let told: Vec<_> = rig.steps().into_iter().map(|(step, _)| step).collect();
    assert_eq!(told, ["owed", "made", "takes_on"]);
    // Of another Live than the one that starts they are not asked.
    assert_eq!(rig.router.takes_switch("master"), None);
}

#[tokio::test]
async fn the_hubs_own_tick_makes_it() {
    // By the hub's clock, which has just begun.
    let mut rig = Rig::judged_from(0);
    rig.live(LiveEvent::StartOwed(true));
    rig.held_by(LockState::Person);
    rig.router.handle(RouterMsg::LufsTick);
    assert_eq!(
        rig.steps(),
        [step("owed", Value::Null), step("waits", json!("person"))]
    );
}
