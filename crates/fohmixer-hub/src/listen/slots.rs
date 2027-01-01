//! Who listens (#320): the pages (🎧), the recording of the band's mix
//! (`review.rs`) and that of each microphone (`voice.rs`, #360) each hold a
//! [`Slot`] with a target and a turn of its own, so none ends
//! another's. Inside the pages' slot the newest start wins, as before; a
//! recording's holds one lease.
//!
//! Every slot's choice selects a device: it is polled on and gets the frame
//! polls ([`State::chosen`]); with two on one device it streams once. The
//! pages and the review get its Opus packets, encoded once; the voice gets
//! the samples as they came ([`Raw`]).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Instant;

use bytes::Bytes;
use fohmixer_proto::listen::ListenTargetStatus;

use super::taps::{Tapped, Taps};
use super::{Choice, Heard, choose};

/// Who holds a target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Slot {
    /// The pages' 🎧.
    Pages,
    /// The recording (#320).
    Review,
    /// The microphone of that number (#360), below [`MICS`].
    Voice(usize),
}

/// The most microphones recorded at once.
pub const MICS: usize = 8;

impl Slot {
    fn all() -> impl Iterator<Item = Slot> {
        [Slot::Pages, Slot::Review]
            .into_iter()
            .chain((0..MICS).map(Slot::Voice))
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

/// Where a microphone's sound goes: when a matrix came, its device's rate,
/// how many samples are known to be missing before it, and its first channel.
pub type Raw = Arc<dyn Fn(Instant, u32, usize, Vec<f32>) + Send + Sync>;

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
    pub voice: [Held; MICS],
    /// The recording's packets, while it holds its slot.
    pub review_to: Option<Packets>,
    /// Each microphone's sound, while it holds its slot.
    pub voice_to: [Option<Raw>; MICS],
}

impl State {
    pub fn held(&self, slot: Slot) -> &Held {
        match slot {
            Slot::Pages => &self.pages,
            Slot::Review => &self.review,
            Slot::Voice(mic) => &self.voice[mic],
        }
    }

    pub fn held_mut(&mut self, slot: Slot) -> &mut Held {
        match slot {
            Slot::Pages => &mut self.pages,
            Slot::Review => &mut self.review,
            Slot::Voice(mic) => &mut self.voice[mic],
        }
    }

    /// The other slots' targets.
    pub fn others(&self, slot: Slot) -> impl Iterator<Item = &Target> {
        let others = Slot::all().filter(move |other| *other != slot);
        others.filter_map(|other| self.held(other).target.as_ref())
    }

    /// The slots that listen to a strip of one of these mixers (#385).
    pub fn tapped(&self, taps: &Taps) -> Vec<Tapped> {
        let of = |slot| {
            let target = self.held(slot).target.as_ref();
            let target = target.filter(|target| taps.has(&target.instance))?;
            Some(Tapped {
                slot,
                instance: target.instance.clone(),
                strip: target.track.clone(),
            })
        };
        Slot::all().filter_map(of).collect()
    }

    /// Every slot's target.
    pub fn targets_mut(&mut self) -> impl Iterator<Item = &mut Target> {
        [&mut self.pages, &mut self.review]
            .into_iter()
            .chain(&mut self.voice)
            .filter_map(|held| held.target.as_mut())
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

    /// The devices the slots chose at `now`.
    pub fn chosen(&self, now: Instant) -> BTreeSet<i32> {
        Slot::all()
            .filter_map(|slot| self.device_of(slot, now))
            .collect()
    }

    /// A slot's target as `/api/status` shows it.
    /// A strip of a mixer needs no device.
    pub fn target_status(
        &self,
        slot: Slot,
        taps: &Taps,
        now: Instant,
    ) -> Option<ListenTargetStatus> {
        self.held(slot).target.as_ref().map(|t| ListenTargetStatus {
            instance: t.instance.clone(),
            set: t.set.clone(),
            track: t.track.clone(),
            listeners: t.listeners,
            device: self.device_of(slot, now),
            problem: (!taps.has(&t.instance))
                .then(|| choose(&self.devices, &t.set, &t.track, now).problem())
                .flatten()
                .map(str::to_string),
        })
    }
}

#[cfg(test)]
mod tests;
