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
use std::time::Instant;

use fohmixer_proto::listen::resample::decimation;
use tokio::sync::{mpsc, watch};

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
}

impl Taps {
    /// For these mixers; the other half goes to [`run`].
    pub fn new(instances: impl IntoIterator<Item = String>) -> (Arc<Self>, mpsc::Receiver<Came>) {
        let (sound, came) = mpsc::channel(WAITING);
        let taps = Self {
            instances: instances.into_iter().collect(),
            wanted: watch::Sender::default(),
            sound,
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

    /// A mixer's sound; false: the listening does not follow, and this piece
    /// is lost.
    pub fn give(&self, came: Came) -> bool {
        self.sound.try_send(came).is_ok()
    }
}

/// Hands on what the mixers give, until they are gone.
pub(super) async fn run(listen: Arc<Listen>, mut sound: mpsc::Receiver<Came>) {
    let mut ears = Ears::default();
    while let Some(came) = sound.recv().await {
        ears.hear(&listen, came);
    }
}

/// The stream of each slot that wants it encoded, and the turn it is of.
#[derive(Default)]
struct Ears(BTreeMap<Slot, (i32, Packer)>);

impl Ears {
    fn hear(&mut self, listen: &Listen, came: Came) {
        let slot = came.tapped.slot;
        // What was still on its way when the slot went on to another.
        let Some(turn) = listen.turn_of(&came.tapped) else {
            return;
        };
        if let Slot::Voice(mic) = slot {
            if let Some(to) = listen.voice_to(mic) {
                to(
                    came.at,
                    came.rate,
                    first_channel(came.channels, &came.samples),
                );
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
        let (of, packer) = self.0.entry(slot).or_default();
        if *of != turn {
            *of = turn;
            packer.afresh();
        }
        let packets = packer.pack(rate, came.channels, &came.samples, &listen.counters);
        listen.hand_out(packets, came.at, |other| other == slot);
    }
}

#[cfg(test)]
mod tests;
