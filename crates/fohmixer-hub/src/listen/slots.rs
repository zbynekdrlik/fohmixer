//! Who listens (#320): the pages (🎧) and the recording of the band's mix
//! (`review.rs`) each hold a [`Slot`] with a target, a turn and packets of
//! its own, so neither ends the other's. Inside the pages' slot the newest
//! start wins, as before; the recording's holds one lease.
//!
//! Either slot's choice selects a device: it is polled on and gets the frame
//! polls ([`State::chosen`]); with both on one device it streams and is
//! encoded once, and each slot gets the packet.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Instant;

use bytes::Bytes;
use fohmixer_proto::listen::ListenTargetStatus;

use super::{Choice, Heard, choose};

/// Who holds a target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    /// The pages' 🎧.
    Pages,
    /// The recording (#320).
    Review,
}

impl Slot {
    /// The other slot.
    pub fn other(self) -> Self {
        match self {
            Slot::Pages => Slot::Review,
            Slot::Review => Slot::Pages,
        }
    }
}

/// The track listened to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub instance: String,
    pub set: String,
    pub track: String,
    pub listeners: usize,
}

/// What a page's start does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Start {
    /// Nothing heard: the track becomes the target.
    New,
    /// The same track is heard: one more listener.
    Join,
    /// Another track is heard: the start takes the slot from it.
    Take,
}

/// A start of `instance`'s `set`'s `track` against the slot's target now.
pub fn start_of(target: Option<&Target>, instance: &str, set: &str, track: &str) -> Start {
    match target {
        None => Start::New,
        Some(t) if t.instance == instance && t.set == set && t.track == track => Start::Join,
        Some(_) => Start::Take,
    }
}

/// A frame's Opus packet, and how loud the frame was.
#[derive(Debug, Clone, PartialEq)]
pub struct Packet {
    pub bytes: Bytes,
    /// The mean square of the frame's samples before the encoder, both
    /// channels together (1: full scale).
    pub power: f32,
}

impl Packet {
    /// The packet `bytes` of `frame`.
    pub fn of(bytes: Vec<u8>, frame: &[f32]) -> Self {
        let sum: f32 = frame.iter().map(|s| s * s).sum();
        Self {
            bytes: Bytes::from(bytes),
            power: sum / frame.len().max(1) as f32,
        }
    }
}

/// Where the recording's packets go: a matrix's packets together, with when
/// their matrix came.
pub type Packets = Arc<dyn Fn(Instant, Vec<Packet>) + Send + Sync>;

/// A slot's target and its turn.
#[derive(Debug, Default)]
pub(super) struct Held {
    pub target: Option<Target>,
    pub turn: i32,
}

/// The devices heard and what each slot holds.
#[derive(Default)]
pub(super) struct State {
    pub devices: BTreeMap<i32, Heard>,
    pub pages: Held,
    pub review: Held,
    /// The recording's packets, while it holds its slot.
    pub review_to: Option<Packets>,
}

impl State {
    pub fn held(&self, slot: Slot) -> &Held {
        match slot {
            Slot::Pages => &self.pages,
            Slot::Review => &self.review,
        }
    }

    pub fn held_mut(&mut self, slot: Slot) -> &mut Held {
        match slot {
            Slot::Pages => &mut self.pages,
            Slot::Review => &mut self.review,
        }
    }

    /// Both slots' targets.
    pub fn targets_mut(&mut self) -> impl Iterator<Item = &mut Target> {
        self.pages
            .target
            .iter_mut()
            .chain(self.review.target.iter_mut())
    }

    /// The device of a slot's target at `now`; none without a target or
    /// without one device on it.
    pub fn device_of(&self, slot: Slot, now: Instant) -> Option<i32> {
        let target = self.held(slot).target.as_ref()?;
        match choose(&self.devices, &target.set, &target.track, now) {
            Choice::Device(id) => Some(id),
            Choice::NoDevice | Choice::TwoDevices => None,
        }
    }

    /// The devices either slot chose at `now`.
    pub fn chosen(&self, now: Instant) -> BTreeSet<i32> {
        [Slot::Pages, Slot::Review]
            .into_iter()
            .filter_map(|slot| self.device_of(slot, now))
            .collect()
    }

    /// A slot's target as `/api/status` shows it.
    pub fn target_status(&self, slot: Slot, now: Instant) -> Option<ListenTargetStatus> {
        self.held(slot).target.as_ref().map(|t| ListenTargetStatus {
            instance: t.instance.clone(),
            set: t.set.clone(),
            track: t.track.clone(),
            listeners: t.listeners,
            device: self.device_of(slot, now),
            problem: choose(&self.devices, &t.set, &t.track, now)
                .problem()
                .map(str::to_string),
        })
    }
}

#[cfg(test)]
mod tests;
