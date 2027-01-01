//! The helper tracks: found by name, their input, their slots and what runs on
//! them (#299).

use std::collections::BTreeSet;
use std::fmt;

use super::take::Take;

/// The index of the one track of `names` that is called `name`.
pub fn find_track(names: &[Option<String>], name: &str) -> Result<u32, String> {
    let mut found = (0_u32..)
        .zip(names)
        .filter(|(_, n)| n.as_deref() == Some(name))
        .map(|(index, _)| index);
    match (found.next(), found.next()) {
        (Some(index), None) => Ok(index),
        (Some(_), Some(_)) => Err(format!("two tracks are named {name:?}")),
        (None, _) => Err(format!("no track is named {name:?}")),
    }
}

/// A track's input as Live shows it: the names in its two boxes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mic {
    pub from: String,
    pub channel: String,
}

impl fmt::Display for Mic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.from, self.channel)
    }
}

/// A slot to fire or fired: the helper (its place in the list), its track's
/// index and the slot's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shot {
    pub helper: usize,
    pub track: u32,
    pub slot: u32,
}

/// What a read of one helper track gave.
#[derive(Debug, Clone, PartialEq)]
pub struct Checked {
    /// Its input, and its vocal track's.
    pub mic: Result<Mic, String>,
    pub vocal: Result<Mic, String>,
    /// Live's `playing_slot_index`: a slot, or below 0 for none.
    pub playing: Option<i64>,
    /// Its empty slots, when the read asked for them.
    pub empty: Option<BTreeSet<u32>>,
}

/// Whether a helper track can record now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Ready {
    Yes,
    /// Its arm, its input or its slots are not known yet.
    Unknown,
    No(String),
}

/// One helper track.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Helper {
    pub(super) name: String,
    pub(super) vocal: String,
    /// Its index in the track list, or why it has none.
    pub(super) track: Result<u32, String>,
    /// Its `arm`; none until heard.
    pub(super) arm: Option<Result<bool, String>>,
    /// Whether its arm is still to be made the switch's (#347).
    pub(super) owed: bool,
    /// The arm asked of Live whose answer has not come, and how often in a
    /// row it failed.
    pub(super) asked: Option<bool>,
    pub(super) fails: u32,
    /// Its input, and its vocal track's; none until read.
    pub(super) mic: Option<Result<Mic, String>>,
    pub(super) vocal_mic: Option<Result<Mic, String>>,
    /// The vocal track's `mute`.
    pub(super) muted: bool,
    /// Its empty slots; none until read.
    pub(super) empty: Option<BTreeSet<u32>>,
    /// Whether the next check reads its slots.
    pub(super) due: bool,
    pub(super) take: Option<Take>,
    /// Why this run's take ended early or did not begin.
    pub(super) lost: Option<String>,
    /// Stops asked since its last take; 0: none owed.
    pub(super) stops: u32,
}

impl Helper {
    /// Whether it can record, its input aside; `on`: whether the takes are
    /// switched on, only then its arm counts.
    pub(super) fn ready(&self, on: bool) -> Ready {
        match &self.arm {
            None => Ready::Unknown,
            Some(Err(why)) => Ready::No(why.clone()),
            Some(Ok(false)) if on && self.asked == Some(true) => Ready::Unknown,
            Some(Ok(false)) if on => Ready::No("not armed".to_string()),
            _ => match &self.empty {
                None => Ready::Unknown,
                Some(empty) if empty.is_empty() => Ready::No("no empty slot".to_string()),
                Some(_) => Ready::Yes,
            },
        }
    }

    /// The arm Live is still to be asked for so that it is `on`; none when
    /// it is that already, is not known, or a take is not over yet: a track
    /// disarmed in a take would end it.
    pub(super) fn arm_due(&mut self, on: bool) -> Option<u32> {
        let (true, Ok(track), Some(Ok(armed))) = (self.owed, &self.track, &self.arm) else {
            return None;
        };
        if !on && (self.take.is_some() || self.stops > 0) {
            return None;
        }
        self.owed = false;
        if self.asked.unwrap_or(*armed) == on {
            return None;
        }
        self.asked = Some(on);
        Some(*track)
    }

    /// Its next empty slot, taken for a fire.
    pub(super) fn shot(&mut self, helper: usize, fires: u32) -> Option<Shot> {
        let track = *self.track.as_ref().ok()?;
        let slot = self.empty.as_mut()?.pop_first()?;
        self.take = Some(Take::new(slot, fires));
        self.lost = None;
        self.stops = 0;
        Some(Shot {
            helper,
            track,
            slot,
        })
    }
}
