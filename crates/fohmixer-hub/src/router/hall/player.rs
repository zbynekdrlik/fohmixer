//! Who plays a recording in the hall: a track of the master Live (#344,
//! `wire.rs`), or a strip of the mixer in its place (#385, `mixer/play.rs`).
//! Each word goes out at once; what came of it is the same of both.

use std::path::Path;

use serde_json::Value;

use super::wire::{self, Track};
use crate::eq::walk::refused;
use crate::live::client::{LiveError, LiveHandle};
use crate::mixer::play::{Coming, Deck};
use crate::rules::hall::{Found, Look};
use fohmixer_proto::review::hall::HallWhy;

pub(super) enum Player {
    Track(LiveHandle, Track),
    Strip(Deck),
}

/// Why a call that did not go through ends the sound.
fn why_of(error: &LiveError) -> HallWhy {
    match error {
        LiveError::Offline | LiveError::Timeout => HallWhy::Master,
        LiveError::Refused(_) => HallWhy::Refused,
    }
}

/// Queues `commands` now; `read` is what the rule takes of the answers.
fn call<T: 'static>(
    live: &LiveHandle,
    commands: Vec<Value>,
    read: impl FnOnce(&[Value]) -> Result<T, String> + Send + 'static,
) -> Coming<T> {
    let answer = live.call(commands);
    Box::pin(async move {
        let slots = answer.await;
        let slots = slots.map_err(|error| (why_of(&error), error.to_string()))?;
        read(&slots).map_err(|why| (HallWhy::Refused, why))
    })
}

/// It has nothing to do for it.
fn nothing<T: Send + 'static>(done: T) -> Coming<T> {
    Box::pin(std::future::ready(Ok(done)))
}

impl Player {
    /// What was there, all of it ended; and why it cannot play, which is so
    /// before a page asks.
    pub(super) fn sweep(&self) -> Coming<(Found, Option<String>)> {
        match self {
            Self::Track(live, track) => call(live, track.sweep(), |slots| {
                Ok((wire::sweep_answer(slots)?, refused(slots.get(1))))
            }),
            Self::Strip(deck) => deck.sweep(),
        }
    }

    /// The end of the transport that a play started; a mixer has none.
    pub(super) fn halt(&self) -> Coming<()> {
        match self {
            Self::Track(live, _) => call(live, vec![wire::halt()], wire::pause_answer),
            Self::Strip(_) => nothing(()),
        }
    }

    /// Where the loaded file ends (seconds), when it says so.
    pub(super) fn load(&self, path: &Path) -> Coming<Option<f64>> {
        match self {
            Self::Track(live, track) => call(live, track.load(path), wire::load_answer),
            Self::Strip(deck) => {
                let loaded = deck.load(path.to_path_buf());
                Box::pin(async move { loaded.await.map(|()| None) })
            }
        }
    }

    /// Whether the transport ran before.
    pub(super) fn fire(&self, at_ms: u64) -> Coming<bool> {
        match self {
            Self::Track(live, track) => call(live, track.fire(at_ms), wire::fire_answer),
            Self::Strip(deck) => {
                let fired = deck.fire(at_ms);
                Box::pin(async move { fired.await.map(|()| false) })
            }
        }
    }

    pub(super) fn pause(&self) -> Coming<()> {
        match self {
            Self::Track(live, track) => call(live, track.pause(), wire::pause_answer),
            Self::Strip(deck) => deck.pause(),
        }
    }

    pub(super) fn look(&self) -> Coming<Look> {
        match self {
            Self::Track(live, track) => call(live, track.look(), wire::look_answer),
            Self::Strip(deck) => deck.look(),
        }
    }
}
