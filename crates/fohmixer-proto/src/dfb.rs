//! dfb's module on a microphone's track (#364, #372): what its key says.
//!
//! The module is a plug-in in Live, found by its name [`DEVICE`] on the
//! track a Tuner's `+DFB` marks. It is switched by its `Amount`
//! ([`amount_path`]), never by Live's device switch: a device that is off
//! hears nothing of the PA meanwhile. What it does it writes into a small
//! file once a second ([`file_name`]), which the hub reads ([`read`]) and
//! tells the pages ([`DfbItem`]).
//!
//! Where the module is a part of a mixer that is no Live (#393), it writes
//! no file: the mixer says what it does ([`InMixer`]).

use serde::{Deserialize, Serialize};

use crate::layout::{Binding, Control, Layout, Strip};
use crate::path::canonical_target;

/// The module's device name in Live.
pub const DEVICE: &str = "dfb";
/// How much it takes away: 1 is on, 0 is off.
pub const AMOUNT: &str = "Amount";
/// Which file it writes.
pub const MICROPHONE: &str = "Microphone";
/// The device the hub switches the other way, and Live's own switch of one.
pub const GATE: &str = "Gate";
pub const DEVICE_ON: &str = "Device On";
/// What a module that is a part of a mixer says: the property of its device,
/// and the value there with the dB it takes away. A plug-in has no such
/// value.
pub const DOES: &str = "does";
pub const TAKES_DB: &str = "takes_db";
/// Nothing of its channel is heard: it may sleep.
pub const MUTED: &str = "Muted";
/// How many modules may be on in one Live: each costs about 7 % of it while a
/// voice goes through it. Two had peaks of up to 85 % of Live, three of 92 %,
/// and four of over 100 %, a gap in the sound (the hall's computer, 1. and
/// 2.1.2027, #372).
pub const AT_ONCE: usize = 3;
/// A file older than this is of a module that does not run.
pub const STALE_MS: i64 = 3000;
/// The most it is told to take away, in tenths of a dB.
const TAKES_MAX: f64 = 999.0;

/// What a module does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum DfbDoes {
    /// The PA is silent, or the microphone is off.
    Waits,
    /// The PA plays and the hall is not known yet.
    Looks,
    /// It works and takes away this much now, in tenths of a dB.
    Knows { tenths: u16 },
    /// It is switched off.
    Off,
    /// It is on, and its own Bypass in Live lets everything through: the
    /// hub's word, by its `Amount` and a file that says `off`.
    Bypassed,
    /// It says a fault, or nothing at all.
    Fails,
}

/// One module as the pages are told of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DfbItem {
    pub instance: String,
    /// Its track, as its strip names it.
    pub target: String,
    #[serde(flatten)]
    pub does: DfbDoes,
    /// It is off and has to stay so: [`AT_ONCE`] others are on in its Live.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub full: bool,
}

/// A track with a module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DfbTrack {
    pub instance: String,
    pub target: String,
    /// The number of its file, when its tag says it: nobody asks the module.
    pub number: Option<u32>,
}

/// The module's file, as it writes it.
#[derive(Debug, Deserialize)]
struct Said {
    /// Seconds since 1970.
    at: f64,
    state: SaidState,
    #[serde(default)]
    takes_db: f64,
    #[serde(default)]
    fault: bool,
}

/// A module's word for what it does.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum SaidState {
    Waits,
    Looks,
    Knows,
    Off,
}

impl SaidState {
    /// What it means, for a module that takes this much away.
    fn does(self, takes_db: f64) -> DfbDoes {
        match self {
            SaidState::Waits => DfbDoes::Waits,
            SaidState::Looks => DfbDoes::Looks,
            SaidState::Off => DfbDoes::Off,
            SaidState::Knows => DfbDoes::Knows {
                tenths: (takes_db.abs() * 10.0).round().min(TAKES_MAX) as u16,
            },
        }
    }
}

/// What a mixer says of a module that is a part of it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct InMixer {
    /// What it does while it runs, in the words of a module's file.
    pub does: Option<String>,
    /// What it takes away, in dB.
    pub takes_db: Option<f64>,
    /// Why the sound goes past it.
    pub passed_by: Option<String>,
}

impl InMixer {
    /// What its key says; none while nothing is known of it, and for a word
    /// of a newer mixer: that never stands for a module that works.
    pub fn says(&self) -> Option<DfbDoes> {
        if self.passed_by.is_some() {
            return Some(DfbDoes::Fails);
        }
        let word = serde_json::from_value(self.does.clone()?.into()).ok()?;
        match word {
            SaidState::Knows => Some(SaidState::Knows.does(self.takes_db?)),
            word => Some(word.does(0.0)),
        }
    }
}

/// The file of the module whose `Microphone` is `number`.
pub fn file_name(number: u32) -> String {
    match number {
        0 => "now.json".to_string(),
        n => format!("now-{n}.json"),
    }
}

/// What a module's file says at `now_ms`; no file is no `text`.
pub fn read(text: Option<&str>, now_ms: i64) -> DfbDoes {
    let said = text.and_then(|t| serde_json::from_str::<Said>(t).ok());
    let Some(said) = said else {
        return DfbDoes::Fails;
    };
    let age = now_ms - (said.at * 1000.0).round() as i64;
    if said.fault || age.abs() > STALE_MS {
        return DfbDoes::Fails;
    }
    said.state.does(said.takes_db)
}

/// The path of a module's parameter from its track.
pub fn param_path(name: &str) -> String {
    format!("devices[name={DEVICE}] parameters[name={name}]")
}

impl Strip {
    /// What its key switches; none without a module.
    pub fn dfb_amount(&self) -> Option<Binding> {
        self.dfb.then(|| Binding {
            path: Some(param_path(AMOUNT)),
            ..self.binding.clone()
        })
    }
}

impl Layout {
    /// The tracks with a module, each once (a strip shows in several views).
    pub fn dfb_tracks(&self) -> Vec<DfbTrack> {
        let mut tracks: Vec<DfbTrack> = Vec::new();
        for control in self.controls() {
            let Control::Strip(strip) = control else {
                continue;
            };
            let Some(target) = strip.dfb.then(|| strip.binding.target().ok()).flatten() else {
                continue;
            };
            let track = DfbTrack {
                instance: strip.binding.instance.clone(),
                target: canonical_target(&target),
                number: strip.dfb_number,
            };
            if !tracks.contains(&track) {
                tracks.push(track);
            }
        }
        tracks
    }
}

#[cfg(test)]
#[path = "dfb/tests.rs"]
mod tests;
