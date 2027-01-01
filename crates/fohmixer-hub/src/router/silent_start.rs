//! The router's half of the silent start that the band's Live owes (#373;
//! the rule: `rules/silent_start.rs`, the start itself: the FohMixer
//! script's `first_start.py`).
//!
//! The Live is the one whose songs `[happening]` follows: that table also
//! says what of it the hall hears, and without it none is asked for. Each
//! step is a `silent_start` record of the event log.

use fohmixer_proto::client::SilentStartStatus;
use fohmixer_proto::lock::LockState;
use serde_json::{Value, json};

use super::{Router, RouterMsg};
use crate::live::client::LiveError;
use crate::rules::silent_start::{Seen, Step};

/// The command, and the slot's `data`: why the start is owed.
fn command() -> Value {
    json!({"target": "live_set", "name": "silent_start", "args": {}})
}

/// What the script said to the command: why the start is owed, or why it
/// cannot be now.
fn answer_of(answer: Result<Vec<Value>, LiveError>) -> Result<Value, Value> {
    let slots = answer.map_err(|e| json!(e.to_string()))?;
    match slots.first() {
        Some(slot) if slot["ok"] == json!(true) => Ok(slot["data"].clone()),
        slot => Err(slot.map_or(Value::Null, |slot| slot["error"].clone())),
    }
}

impl Router {
    fn silent_start_record(&self, instance: &str, step: &str, why: &Value) {
        tracing::info!(instance, step, %why, "silent start");
        self.io.events.record(
            "silent_start",
            json!({"instance": instance, "step": step, "why": why}),
        );
    }

    pub(super) fn silent_start_status(&self) -> Option<SilentStartStatus> {
        let waits = self.silent_start.owed()?;
        Some(SilentStartStatus {
            instance: self.happening_songs()?.to_string(),
            waits: waits.map(|wait| wait.name().to_string()),
        })
    }

    /// `instance`'s script says whether it owes a start.
    pub(super) fn silent_start_owed(&mut self, instance: &str, owed: bool) {
        if self.happening_songs() == Some(instance) && self.silent_start.owes(owed) {
            let step = if owed { "owed" } else { "made" };
            self.silent_start_record(instance, step, &Value::Null);
        }
    }

    /// `instance` went: the next script says anew what it owes.
    pub(super) fn silent_start_offline(&mut self, instance: &str) {
        if self.happening_songs() == Some(instance) {
            self.silent_start.owes(false);
        }
    }

    /// One tick at the hub clock's `now` (ms), after the hall's.
    pub(super) fn silent_start_tick(&mut self, now: u64) {
        let Some(instance) = self.happening_songs().map(str::to_string) else {
            return;
        };
        let person = |view: &fohmixer_proto::lock::LockView| {
            view.sets.iter().any(|set| set.state == LockState::Person)
        };
        let seen = Seen {
            person: self.lock.as_ref().is_some_and(person),
            plays: self.transport_now(&instance),
            sounds: self.happening_band_sounds(now),
        };
        match self.silent_start.step(seen, now) {
            None => {}
            Some(Step::Waits(wait)) => {
                self.silent_start_record(&instance, "waits", &json!(wait.name()));
            }
            Some(Step::Ask) => {
                let Some(live) = self.live.get(&instance) else {
                    return;
                };
                let answer = live.call(vec![command()]);
                let tx = self.io.tx.clone();
                tokio::spawn(async move {
                    let answer = answer.await;
                    let _ = tx.send(RouterMsg::SilentStart { instance, answer });
                });
            }
        }
    }

    /// The script's answer to the command.
    pub(super) fn silent_start_answer(
        &self,
        instance: &str,
        answer: Result<Vec<Value>, LiveError>,
    ) {
        match answer_of(answer) {
            Ok(why) => self.silent_start_record(instance, "asked", &why),
            Err(why) => self.silent_start_record(instance, "refused", &why),
        }
    }
}

#[cfg(test)]
#[path = "silent_start/tests.rs"]
mod tests;
