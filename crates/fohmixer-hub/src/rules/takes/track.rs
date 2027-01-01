//! The helper tracks: found by name, their input compared with the vocal
//! track's, their slots and what runs on them (#299).

use std::collections::BTreeSet;

use super::FOLLOWS;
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

/// What a helper track's inputs say against its vocal track's: each the
/// routing's type and channel as Live shows them.
pub fn same_input(helper: (&str, &str), vocal: (&str, &str)) -> Result<(), String> {
    if helper == vocal {
        return Ok(());
    }
    Err(format!(
        "its input {} {} is not the vocal track's {} {}",
        helper.0, helper.1, vocal.0, vocal.1
    ))
}

/// A slot to fire or fired: the helper (its place in the list), its track's
/// index and the slot's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shot {
    pub helper: usize,
    pub track: u32,
    pub slot: u32,
}

/// A helper track's input against its vocal track's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    Same,
    /// It is another one: it is to follow (#374).
    Other(String),
    /// It cannot be compared, or did not follow.
    Failed(String),
}

/// What a follow's answer says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Followed {
    /// The vocal track's input changed again meanwhile.
    Old,
    Same,
    /// Refused or not answered: Live may have done it all the same, so the
    /// track is read again.
    Again,
    Refused,
}

/// What a read of one helper track gave.
#[derive(Debug, Clone, PartialEq)]
pub struct Checked {
    pub input: Input,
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
    /// Its input against the vocal track's; none until read, and while it
    /// follows.
    pub(super) input: Option<Input>,
    /// Whether the answer of a follow still counts: not after another change
    /// of the vocal track's input. And how often in a row it was refused.
    pub(super) following: bool,
    pub(super) refused: u32,
    /// Its empty slots; none until read.
    pub(super) empty: Option<BTreeSet<u32>>,
    /// Whether the next check reads its slots.
    pub(super) due: bool,
    pub(super) take: Option<Take>,
    /// Why this run's take ended early or never started.
    pub(super) lost: Option<String>,
    /// Stops asked since its last take; 0: none owed.
    pub(super) stops: u32,
}

impl Helper {
    /// `on`: whether the takes are switched on; only then its arm counts.
    pub(super) fn ready(&self, on: bool) -> Ready {
        if let Err(why) = &self.track {
            return Ready::No(why.clone());
        }
        match (&self.arm, &self.input) {
            (None, _) | (_, None | Some(Input::Other(_))) => Ready::Unknown,
            (Some(Err(why)), _) | (_, Some(Input::Failed(why))) => Ready::No(why.clone()),
            (Some(Ok(false)), _) if on && self.asked == Some(true) => Ready::Unknown,
            (Some(Ok(false)), _) if on => Ready::No("not armed".to_string()),
            _ => match &self.empty {
                None => Ready::Unknown,
                Some(empty) if empty.is_empty() => Ready::No("no empty slot".to_string()),
                Some(_) => Ready::Yes,
            },
        }
    }

    /// Why it cannot record, where that is known.
    pub(super) fn problem(&self, on: bool) -> Option<String> {
        match self.ready(on) {
            Ready::No(why) => Some(why),
            Ready::Yes | Ready::Unknown => None,
        }
    }

    /// Whether its input is to be made the vocal track's now: not while a
    /// take runs on it, or may still.
    pub(super) fn follows(&mut self) -> bool {
        let other = matches!(self.input, Some(Input::Other(_)));
        let due = other && self.take.is_none() && self.stops == 0;
        if due {
            self.input = None;
            self.following = true;
        }
        due
    }

    /// The answer of its follow.
    pub(super) fn followed(&mut self, answer: &Result<(), String>) -> Followed {
        if !std::mem::take(&mut self.following) {
            return Followed::Old;
        }
        let Err(why) = answer else {
            self.refused = 0;
            self.input = Some(Input::Same);
            return Followed::Same;
        };
        self.refused += 1;
        if self.refused < FOLLOWS {
            return Followed::Again;
        }
        self.refused = 0;
        self.input = Some(Input::Failed(why.clone()));
        Followed::Refused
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
