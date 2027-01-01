//! Who works in the Ableton sets now (#346), between dcontroller, which
//! keeps a lock for each set (`[lock]`; the contract is its
//! `docs/work-locks.md`), and the pages.
//!
//! The hub reads the locks every [`EVERY`] and tells the router each change;
//! the sound engineer's held key (`PUT /api/lock`) goes to dcontroller as
//! the press of a person, and what it answers is the new state. One exchange
//! at a time, so that a look begun before a press never tells an older state
//! after it. No answer, or one that does not read, is told as such: nobody
//! knows then, and that is never "free".
//!
//! The hub's own writes to Live ask for no lock: they are the hands of
//! whoever works on the surface. The tools take it themselves
//! (`tools/live-lock`).

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use fohmixer_proto::lock::{LockPress, LockState, LockView, SetLock};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::config::LockCfg;
use crate::events::EventLog;
use crate::http_client::{HttpClient, Reply};
use crate::router::RouterMsg;

/// How often the locks are read.
pub const EVERY: Duration = Duration::from_secs(2);
/// How long an answer may take.
pub const LIMIT: Duration = Duration::from_secs(4);
/// Who the key takes the sets for, and where it was pressed.
const WHO: &str = "sound engineer";
const BY: &str = "fohmixer tablet";

/// What the hub reads of dcontroller's answer.
#[derive(Deserialize)]
struct Told {
    locks: Vec<ToldLock>,
}

#[derive(Deserialize)]
struct ToldLock {
    id: String,
    state: LockState,
    holder: Option<Holder>,
}

#[derive(Deserialize)]
struct Holder {
    who: String,
    /// None for an event that runs on past its planned end.
    since: Option<u64>,
    until: Option<u64>,
}

/// The locks `ids` in dcontroller's `answer`, in their order.
fn view_of(ids: &[String], answer: &Reply) -> Result<LockView, String> {
    if answer.status != 200 {
        return Err(format!("HTTP {}: {}", answer.status, answer.snippet()));
    }
    let told: Told = answer.json().map_err(|e| format!("{e:#}"))?;
    let set = |id: &String| {
        let lock = told.locks.iter().find(|lock| lock.id == *id);
        let lock = lock.ok_or_else(|| format!("there is no lock {id:?}"))?;
        let holder = lock.holder.as_ref();
        if holder.is_none() && lock.state != LockState::Free {
            return Err(format!("{id:?} is held by nobody"));
        }
        Ok(SetLock {
            id: id.clone(),
            state: lock.state,
            who: holder.map(|h| h.who.clone()),
            since: holder.and_then(|h| h.since),
            until: holder.and_then(|h| h.until),
        })
    };
    Ok(LockView {
        sets: ids.iter().map(set).collect::<Result<_, String>>()?,
        error: None,
    })
}

/// The presses of a person that `press` means, one a lock.
fn asks_of(ids: &[String], press: &LockPress) -> Result<Vec<Value>, String> {
    let take = |id: &String| json!({"lock": id, "held": true, "who": WHO, "by": BY});
    let LockPress::Give(holds) = press else {
        return Ok(ids.iter().map(take).collect());
    };
    if holds.is_empty() {
        return Err("nothing to give back".to_string());
    }
    let give = |id: &String, since: u64| json!({"lock": id, "held": false, "who": WHO, "by": BY, "since": since});
    let give = |hold: &fohmixer_proto::lock::SeenHold| {
        let known = ids.contains(&hold.id);
        let known = known.then(|| give(&hold.id, hold.since));
        known.ok_or_else(|| format!("there is no lock {:?}", crate::ration::clip(&hold.id)))
    };
    holds.iter().map(give).collect()
}

/// Why a press was not done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotDone {
    /// The page asked for nothing that can be done.
    Wrong(String),
    /// dcontroller refused it, or did not answer.
    Refused(String),
}

/// The locks of `[lock]`.
pub struct Lock {
    url: String,
    ids: Vec<String>,
    http: HttpClient,
    events: EventLog,
    router: mpsc::UnboundedSender<RouterMsg>,
    /// One exchange at a time.
    turn: tokio::sync::Mutex<()>,
    last: Mutex<LockView>,
}

/// Before the first look.
pub fn unknown() -> LockView {
    LockView {
        sets: Vec::new(),
        error: Some("not read yet".to_string()),
    }
}

impl Lock {
    pub fn new(
        cfg: &LockCfg,
        http: HttpClient,
        events: EventLog,
        router: mpsc::UnboundedSender<RouterMsg>,
    ) -> Arc<Self> {
        Arc::new(Self {
            url: cfg.url.trim_end_matches('/').to_string(),
            ids: cfg.sets.iter().map(|set| set.id.clone()).collect(),
            http,
            events,
            router,
            turn: tokio::sync::Mutex::new(()),
            last: Mutex::new(unknown()),
        })
    }

    /// The locks as last read.
    pub fn view(&self) -> LockView {
        self.last
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Keeps what was read; a change goes to the pages and into the log.
    fn told(&self, view: LockView) {
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        if *last == view {
            return;
        }
        match &view.error {
            Some(why) => tracing::warn!(why, "nobody knows who works in the Ableton sets"),
            None => tracing::info!(sets = ?view.sets, "who works in the Ableton sets"),
        }
        self.events
            .record("lock", json!({"what": "state", "view": view}));
        *last = view.clone();
        // A router that is gone is a hub that stops.
        let _ = self.router.send(RouterMsg::Lock { view });
    }

    /// What `answer` says, kept.
    fn heard(&self, answer: anyhow::Result<Reply>) -> Result<LockView, String> {
        let view = answer.map_err(|e| format!("{e:#}"));
        let view = view.and_then(|answer| view_of(&self.ids, &answer));
        self.told(match &view {
            Ok(view) => view.clone(),
            Err(why) => LockView {
                sets: Vec::new(),
                error: Some(why.clone()),
            },
        });
        view
    }

    /// One look.
    async fn look(&self) {
        let _turn = self.turn.lock().await;
        // Its error is told by `heard`.
        let _ = self.heard(self.http.get(&self.url).await);
    }

    /// A page's held key: the locks after it. A press that is refused ends
    /// it, and the locks are read as they stand.
    pub async fn press(&self, press: &LockPress) -> Result<LockView, NotDone> {
        let asks = asks_of(&self.ids, press).map_err(NotDone::Wrong)?;
        let _turn = self.turn.lock().await;
        let url = format!("{}/person", self.url);
        let mut done = Ok(self.view());
        for ask in &asks {
            let answer = self.http.post_json(&url, ask).await;
            let answer = answer.map_err(|e| format!("{e:#}"));
            let stands = answer.and_then(|answer| view_of(&self.ids, &answer));
            if let Err(why) = stands {
                done = Err(why);
                break;
            }
            done = stands;
        }
        match &done {
            Ok(view) => self.told(view.clone()),
            Err(_) => {
                let _ = self.heard(self.http.get(&self.url).await);
            }
        }
        let error = done.as_ref().err();
        match error {
            Some(why) => tracing::warn!(?press, why, "the engineer's lock was not pressed"),
            None => tracing::info!(?press, "the engineer's lock pressed"),
        }
        self.events.record(
            "lock",
            json!({"what": "press", "press": press, "error": error}),
        );
        done.map_err(NotDone::Refused)
    }

    /// Reads the locks every `every`, for as long as the hub runs.
    pub async fn watch(self: Arc<Self>, every: Duration) {
        let mut tick = tokio::time::interval(every);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            self.look().await;
        }
    }
}

#[cfg(test)]
mod tests;
