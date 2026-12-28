//! The hall's commands to the master Live and what their answers say
//! (#344), pure. No command here names a mixer: the PA's fader and its mute
//! are the engineer's.

use std::path::Path;

use fohmixer_proto::layout::{Anchor, Binding};
use serde_json::{Value, json};

use super::super::lufs::mute_of;
use super::super::takes::unquantized;
use crate::eq::walk::{answered, get, refused};
use crate::rules::hall::{Found, Look};

const SONG: &str = "live_set";

/// The hall's track, its first slot and that slot's clip.
#[derive(Debug)]
pub(super) struct Track {
    track: String,
    slot: String,
    clip: String,
}

fn flag(slot: Option<&Value>) -> Option<bool> {
    slot.and_then(answered).and_then(mute_of)
}

fn number(slot: Option<&Value>) -> Option<f64> {
    slot.and_then(answered).and_then(Value::as_f64)
}

/// Why any of a call's `count` answers is none.
fn all(slots: &[Value], count: usize) -> Result<(), String> {
    let mut slots = (0..count).map(|n| slots.get(n));
    slots.find_map(refused).map_or(Ok(()), Err)
}

fn set(target: &str, prop: &str, value: &Value) -> Value {
    json!({"target": target, "name": "set_prop", "args": {"prop": prop, "value": value}})
}

/// The end of the master's transport.
pub(super) fn halt() -> Value {
    json!({"target": SONG, "name": "stop_playing", "args": []})
}

impl Track {
    /// The track of this name, wherever it stands in the set.
    pub(super) fn named(name: &str) -> Self {
        let binding = Binding {
            instance: String::new(),
            anchor: Anchor::Track { name: name.into() },
            path: None,
        };
        // A track's name always makes a path.
        let track = binding.target().unwrap_or_default();
        let slot = format!("{track} clip_slots 0");
        let clip = format!("{slot} clip");
        Self { track, slot, clip }
    }

    /// The end of the track's clips, without a quantization.
    fn stop(&self) -> Value {
        json!({"target": self.track, "name": "stop_all_clips", "args": [false]})
    }

    /// What is there, then the end of it.
    pub(super) fn sweep(&self) -> Vec<Value> {
        vec![
            get(SONG, "is_playing"),
            get(&self.slot, "has_clip"),
            self.stop(),
            json!({"target": self.slot, "name": "delete_clip", "args": []}),
        ]
    }

    /// The file into the slot. Live warps and loops a short sound by its own
    /// settings: both off, and read back.
    pub(super) fn load(&self, path: &Path) -> Vec<Value> {
        vec![
            json!({"target": self.slot, "name": "create_audio_clip",
                "args": [path.to_string_lossy()]}),
            set(&self.clip, "looping", &json!(false)),
            set(&self.clip, "warping", &json!(false)),
            get(&self.clip, "looping"),
            get(&self.clip, "warping"),
            get(&self.clip, "loop_end"),
        ]
    }

    /// The clip from `at_ms` on.
    pub(super) fn fire(&self, at_ms: u64) -> Vec<Value> {
        vec![
            get(SONG, "is_playing"),
            set(&self.clip, "loop_start", &json!(at_ms as f64 / 1000.0)),
            json!({"target": self.slot, "name": "fire",
                "args": {"launch_quantization": unquantized(), "force_legato": false}}),
        ]
    }

    pub(super) fn pause(&self) -> Vec<Value> {
        vec![self.stop()]
    }

    pub(super) fn look(&self) -> Vec<Value> {
        vec![
            get(SONG, "is_playing"),
            get(&self.clip, "is_playing"),
            get(&self.clip, "playing_position"),
        ]
    }
}

/// What a sweep found. A clip that is still there is a failure; an empty
/// slot, or no such track, has nothing to delete.
pub(super) fn sweep_answer(slots: &[Value]) -> Result<Found, String> {
    let clip = flag(slots.get(1));
    if clip == Some(true) {
        all(slots, 4)?;
    }
    Ok(Found {
        clip,
        ran: flag(slots.first()) == Some(true),
    })
}

/// Where the loaded clip ends (seconds), if Live took it as it must be.
pub(super) fn load_answer(slots: &[Value]) -> Result<Option<f64>, String> {
    all(slots, 6)?;
    for (at, what) in [(3, "loops"), (4, "is warped")] {
        if flag(slots.get(at)) != Some(false) {
            return Err(format!("the clip {what}"));
        }
    }
    Ok(number(slots.get(5)))
}

/// Whether the transport ran before the fire.
pub(super) fn fire_answer(slots: &[Value]) -> Result<bool, String> {
    all(slots, 3)?;
    flag(slots.first()).ok_or_else(|| "whether Live plays is not known".to_string())
}

pub(super) fn pause_answer(slots: &[Value]) -> Result<(), String> {
    all(slots, 1)
}

/// What a look saw; a clip that is not there does not play.
pub(super) fn look_answer(slots: &[Value]) -> Result<Look, String> {
    let ran = flag(slots.first()).ok_or_else(|| "whether Live plays is not known".to_string())?;
    let at = number(slots.get(2)).unwrap_or_default();
    Ok(Look {
        plays: ran && flag(slots.get(1)) == Some(true),
        at_ms: (at * 1000.0).round() as u64,
    })
}

#[cfg(test)]
#[path = "wire/tests.rs"]
mod tests;
