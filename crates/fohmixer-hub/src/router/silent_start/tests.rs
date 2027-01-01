use std::collections::BTreeMap as Map;

use fohmixer_proto::happening::Happening;
use fohmixer_proto::lock::{LockView, SetLock};
use tokio::sync::mpsc::UnboundedReceiver;

use super::super::RouterIo;
use super::super::tests::records;
use super::*;
use crate::config::HappeningCfg;
use crate::live::ConnectInfo;
use crate::live::client::{LiveEvent, Script, scripted};
use crate::rules::HubState;
use crate::rules::happening::PAUSE_MS;

/// A router over the band's Live, answered by the test, that has judged the
/// hall since 0 and heard nothing.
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
        .with_lock();
        router.happening_tick(0, 0);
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

    fn person(&mut self, state: LockState) {
        let sets = vec![SetLock {
            id: "band-live".into(),
            state,
            who: None,
            since: None,
            until: None,
        }];
        self.router.lock_told(LockView { sets, error: None });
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
    let mut now = 2 * PAUSE_MS;
    rig.router.silent_start_tick(now);
    assert_eq!(rig.steps(), [], "none is owed");
    assert!(rig.band.try_call().is_none());

    rig.live(LiveEvent::StartOwed(true));
    assert_eq!(rig.steps(), [step("owed", Value::Null)]);
    rig.person(LockState::Person);
    rig.plays(true);
    rig.router.happening_band_heard(now);
    rig.router.silent_start_tick(now);
    assert_eq!(rig.steps(), [step("waits", json!("person"))]);
    let status = rig.router.silent_start_status().unwrap();
    assert_eq!(status.instance, "band");
    assert_eq!(status.waits.as_deref(), Some("person"));
    rig.person(LockState::Event);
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
    rig.router.silent_start_tick(PAUSE_MS);
    let why = "not now: Live is not calm yet";
    assert!(rig.answered(json!({"ok": false, "error": why})).await);
    assert_eq!(
        rig.steps(),
        [step("owed", Value::Null), step("refused", json!(why))]
    );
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
    rig.router.silent_start_tick(PAUSE_MS - 1);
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
    rig.router.silent_start_tick(PAUSE_MS);
    assert!(rig.band.try_call().is_none());
    assert_eq!(rig.steps(), [step("owed", Value::Null)]);
    // Its next script owes one anew.
    rig.live(LiveEvent::StartOwed(true));
    assert_eq!(rig.steps(), [step("owed", Value::Null)]);
}
