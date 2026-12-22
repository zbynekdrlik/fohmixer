//! The helper tracks: found by name, their input compared with the vocal
//! track's, their slots and what runs on them (#299).

use std::collections::BTreeSet;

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

/// What a read of one helper track gave.
#[derive(Debug, Clone, PartialEq)]
pub struct Checked {
    pub input: Result<(), String>,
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
    /// Whether its input is the vocal track's; none until read.
    pub(super) input: Option<Result<(), String>>,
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
    pub(super) fn ready(&self) -> Ready {
        if let Err(why) = &self.track {
            return Ready::No(why.clone());
        }
        match (&self.arm, &self.input) {
            (None, _) | (_, None) => Ready::Unknown,
            (Some(Err(why)), _) | (_, Some(Err(why))) => Ready::No(why.clone()),
            (Some(Ok(false)), _) => Ready::No("not armed".to_string()),
            _ => match &self.empty {
                None => Ready::Unknown,
                Some(empty) if empty.is_empty() => Ready::No("no empty slot".to_string()),
                Some(_) => Ready::Yes,
            },
        }
    }

    /// Why it cannot record, where that is known.
    pub(super) fn problem(&self) -> Option<String> {
        match self.ready() {
            Ready::No(why) => Some(why),
            Ready::Yes | Ready::Unknown => None,
        }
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
