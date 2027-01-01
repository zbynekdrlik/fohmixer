//! What is listened to at a mixer that is no Live (#385). It has no Listen
//! device in a strip's chain: it gives a strip's sound itself, to whoever
//! asks for it on the connection the hub follows it by (`mixer/sound.rs`).
//!
//! [`Taps`] stands between the two. The slots that listen to a strip of a
//! mixer are told to the mixers' tasks ([`Taps::wanted`]), and what comes of
//! it goes the other way ([`Taps::give`]) to a task of its own here ([`run`]):
//! the encoder's work never holds a mixer's task up. From there on a strip's
//! sound goes the way a device's does, to the pages and the recordings.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use fohmixer_proto::listen::resample::decimation;
use tokio::sync::{mpsc, watch};
use tracing::warn;

use super::stream::{Packer, first_channel};
use super::{Listen, Slot};

/// The sounds that may wait for the encoder: about half a second of all
/// microphones at once.
const WAITING: usize = 512;

/// A slot that listens to a strip of a mixer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tapped {
    pub slot: Slot,
    pub instance: String,
    /// The strip's id.
    pub strip: String,
}

/// What a mixer gave for one.
#[derive(Debug, Clone, PartialEq)]
pub struct Came {
    pub tapped: Tapped,
    pub at: Instant,
    pub rate: u32,
    /// The mixer's number of its first moment.
    pub first: u64,
    pub channels: usize,
    /// The channels of a moment beside each other.
    pub samples: Vec<f32>,
}

/// Between the listening and the mixers.
pub struct Taps {
    /// The instances that are mixers.
    instances: BTreeSet<String>,
    wanted: watch::Sender<Vec<Tapped>>,
    sound: mpsc::Sender<Came>,
    /// The sounds the listening did not follow.
    lost: AtomicU64,
}

impl Taps {
    /// For these mixers; the other half goes to [`run`].
    pub fn new(instances: impl IntoIterator<Item = String>) -> (Arc<Self>, mpsc::Receiver<Came>) {
        let (sound, came) = mpsc::channel(WAITING);
        let taps = Self {
            instances: instances.into_iter().collect(),
            wanted: watch::Sender::default(),
            sound,
            lost: AtomicU64::new(0),
        };
        (Arc::new(taps), came)
    }

    /// Without a mixer.
    pub fn none() -> Arc<Self> {
        Self::new([]).0
    }

    /// Whether there is no mixer at all.
    pub fn is_empty(&self) -> bool {
        self.instances.is_empty()
    }

    /// Whether this instance is a mixer.
    pub fn has(&self, instance: &str) -> bool {
        self.instances.contains(instance)
    }

    /// Who listens to what from now on.
    pub(super) fn want(&self, all: Vec<Tapped>) {
        self.wanted.send_if_modified(|before| {
            let is_other = *before != all;
            *before = all;
            is_other
        });
    }

    /// Who listens to what, at all mixers.
    pub fn wanted(&self) -> watch::Receiver<Vec<Tapped>> {
        self.wanted.subscribe()
    }

    /// A mixer's sound; it is lost when the listening does not follow.
    pub fn give(&self, came: Came) {
        if let Err(error) = self.sound.try_send(came) {
            self.lost.fetch_add(1, Relaxed);
            let lost = self.lost();
            if lost.is_power_of_two() {
                let instance = error.into_inner().tapped.instance;
                warn!(%instance, lost, "the listening does not follow the mixer's sound");
            }
        }
    }

    /// How many were lost.
    fn lost(&self) -> u64 {
        self.lost.load(Relaxed)
    }
}

/// Hands on what the mixers give, until they are gone.
pub(super) async fn run(listen: Arc<Listen>, mut sound: mpsc::Receiver<Came>) {
    let mut ears = Ears::default();
    while let Some(came) = sound.recv().await {
        ears.hear(&listen, came);
    }
}

/// A hole this much longer than the time it took is none: the mixer was
/// started again, and counts from its own beginning.
const SLACK: Duration = Duration::from_secs(1);
/// The longest hole that is known as one.
const HOLE: Duration = Duration::from_secs(60);

/// Where a microphone's sound has come to.
struct End {
    turn: i32,
    /// The mixer's number of the moment that comes next.
    next: u64,
    at: Instant,
}

impl End {
    /// How many samples are missing between it and `came`. What the numbers
    /// do not say the clock does (`voice/writer.rs`).
    fn hole(&self, came: &Came) -> usize {
        let missing = came.first.saturating_sub(self.next);
        let time = came.at.saturating_duration_since(self.at) + SLACK;
        let most = time.min(HOLE).as_millis() * u128::from(came.rate) / 1000;
        let is_one = u128::from(missing) <= most;
        usize::try_from(missing)
            .ok()
            .filter(|_| is_one)
            .unwrap_or(0)
    }
}

/// The stream of each slot that wants it encoded, with the turn it is of, and
/// how far each microphone's sound is.
#[derive(Default)]
struct Ears {
    encoded: BTreeMap<Slot, (i32, Packer)>,
    mics: BTreeMap<usize, End>,
}

impl Ears {
    fn hear(&mut self, listen: &Listen, came: Came) {
        let slot = came.tapped.slot;
        // What was still on its way when the slot went on to another.
        let Some(turn) = listen.turn_of(&came.tapped) else {
            return;
        };
        if let Slot::Voice(mic) = slot {
            if let Some(to) = listen.voice_to(mic) {
                let samples = first_channel(came.channels, &came.samples);
                let before = self.mics.get(&mic).filter(|end| end.turn == turn);
                let hole = before.map_or(0, |end| end.hole(&came));
                let end = End {
                    turn,
                    next: came.first + samples.len() as u64,
                    at: came.at,
                };
                self.mics.insert(mic, end);
                to(came.at, came.rate, hole, samples);
            }
            return;
        }
        let Some(rate) = i32::try_from(came.rate)
            .ok()
            .filter(|rate| decimation(*rate).is_some())
        else {
            listen.counters.refuse("sample_rate");
            return;
        };
        let (of, packer) = self.encoded.entry(slot).or_default();
        if *of != turn {
            *of = turn;
            packer.afresh();
        }
        let packets = packer.pack(rate, came.channels, &came.samples, &listen.counters);
        listen.hand_out(packets, came.at, |state, other| {
            other == slot && state.held(slot).turn == turn
        });
    }
}

#[cfg(test)]
mod tests;
