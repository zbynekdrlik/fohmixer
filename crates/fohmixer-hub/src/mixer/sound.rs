//! The sound of a mixer's strips (#385), for whoever listens to them
//! (`listen/taps.rs`): what is asked of the mixer, and whose what comes is.
//! Pure.
//!
//! - **A page and the band's recording** hear a strip where its loudness is
//!   measured first, before its fader: the place of the number beside it.
//! - **A microphone's recording** hears it where the sound comes in, the
//!   first of the places a strip can be heard at: no plug-in is before it.
//!
//! A strip that is not there, or has no such place, gives nothing, and the
//! one who listens says so after its own time, as with a track without a
//! Listen device.

use std::collections::BTreeMap;
use std::time::Instant;

use wstack_mixer::{Given, Sound, State, Strip, Use, Wish};

use crate::listen::Slot;
use crate::listen::taps::{Came, Tapped};

/// The place at which `slot` hears a strip.
fn place(strip: &Strip, slot: Slot) -> Option<&str> {
    let mut places = strip.sound.iter().map(|place| place.id.as_str());
    match slot {
        Slot::Voice(_) => places.next(),
        Slot::Pages | Slot::Review => {
            let first = strip.loudness.first()?;
            places.find(|id| id == first)
        }
    }
}

/// What counts when the hub does not follow.
fn to(slot: Slot) -> Use {
    match slot {
        Slot::Pages => Use::Listening,
        Slot::Review | Slot::Voice(_) => Use::Recording,
    }
}

/// What is asked for at a mixer, and what it gave for it.
#[derive(Debug, Default)]
pub struct Sounds {
    asked: Vec<(Wish, Tapped)>,
    /// Which wish a sound's number is, on this connection.
    given: BTreeMap<u16, Wish>,
}

impl Sounds {
    /// What to wish for so that each of `tapped` hears its strip.
    pub fn want(&mut self, state: &State, tapped: Vec<Tapped>) -> Vec<Wish> {
        let wish = |tapped: Tapped| {
            let strip = state.strips.iter().find(|s| s.id == tapped.strip)?;
            let wish = Wish {
                strip: strip.id.clone(),
                place: place(strip, tapped.slot)?.to_string(),
                to: to(tapped.slot),
            };
            Some((wish, tapped))
        };
        self.asked = tapped.into_iter().filter_map(wish).collect();
        let mut wishes: Vec<Wish> = self.asked.iter().map(|(wish, _)| wish.clone()).collect();
        wishes.sort();
        wishes.dedup();
        wishes
    }

    /// What came of the wishes, and what of them failed, with the reason.
    pub fn given(&mut self, given: Given) -> Vec<(String, String)> {
        self.given.clear();
        let mut failed = Vec::new();
        for wanted in given.sound {
            if let Some(why) = wanted.failed {
                failed.push((wanted.wish.strip.clone(), why.message));
            }
            if let Some(number) = wanted.number {
                self.given.insert(number, wanted.wish);
            }
        }
        failed
    }

    /// The connection is gone, and the numbers with it.
    pub fn lost(&mut self) {
        self.given.clear();
    }

    /// Whose the sound is that came at `at`.
    pub fn came(&self, sound: &Sound, at: Instant) -> Vec<Came> {
        let Some(wish) = self.given.get(&sound.number) else {
            return Vec::new();
        };
        let of = self.asked.iter().filter(|(asked, _)| asked == wish);
        of.map(|(_, tapped)| Came {
            tapped: tapped.clone(),
            at,
            rate: sound.rate,
            first: sound.first,
            channels: usize::from(sound.channels),
            samples: sound.samples.clone(),
        })
        .collect()
    }
}

#[cfg(test)]
#[path = "sound_tests.rs"]
mod tests;
