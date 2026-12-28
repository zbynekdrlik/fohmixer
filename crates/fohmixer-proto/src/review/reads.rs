//! What the review's page reads of the recordings (#320): the addresses of
//! the hub's reads (GET only, for the review's and the engineer's login) and
//! their answers. A recording is named by its files' name
//! ([`super::Recording::file`]); every day and time here is local, in the
//! hub's own zone, so the page knows no zone.
//!
//! - [`DAYS`] answers [`ReviewDays`].
//! - [`SONGS`] with `day=YYYY-MM-DD` answers [`ReviewSongs`].
//! - [`HISTORY`] with `file=` is the recording's history as it lies on the
//!   disk, read by [`super::history::History`].
//! - [`SOUND`] with `file=` is its Ogg Opus file, with byte ranges.
//! - [`LOOKS`] with `file=` answers [`ReviewLooks`].

use serde::{Deserialize, Serialize};

use super::{ReviewGaps, ReviewSong};
use crate::colors::ColorKey;
use crate::layout::{FaderLaw, LufsSpec};

pub const DAYS: &str = "/api/review/days";
pub const SONGS: &str = "/api/review/songs";
pub const HISTORY: &str = "/api/review/history";
pub const SOUND: &str = "/api/review/sound";
pub const LOOKS: &str = "/api/review/looks";

/// A song with less sound than this is kept, but not in the list: a false
/// start.
pub const LISTED_MS: u64 = 20_000;

/// The days that have a song in the list, the newest first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewDays {
    pub days: Vec<String>,
    /// The hub can play a recording in the hall (#344, `[review]` `hall`):
    /// the page has its PA key.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hall: bool,
}

/// Which part of its day a song belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DayPart {
    Rehearsal,
    Service,
    /// The day has no service time: one block.
    Day,
}

/// A song of a day's list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewTake {
    pub file: String,
    pub song: ReviewSong,
    pub part: DayPart,
    /// When it started, seconds since midnight.
    pub clock_s: u32,
    pub len_ms: u64,
    /// What is missing in its sound; none: nobody counted it.
    pub gaps: Option<ReviewGaps>,
    /// How loud the backing tracks were before their fader, tenths of LUFS;
    /// none: nothing known, or the song has none.
    pub backing: Option<i16>,
}

/// A mic's verdict of the day (#319).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewMic {
    pub label: String,
    /// How many dB its level was under the target (over it: negative); none:
    /// not enough was sung to say.
    pub off: Option<i8>,
}

/// A day's songs in their order, and what is known of the whole day.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewSongs {
    pub day: String,
    pub songs: Vec<ReviewTake>,
    /// Empty: no mic was judged that day.
    pub mics: Vec<ReviewMic>,
}

/// How a strip looks on the surface today, which its history does not say,
/// and its loudness while the song played.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewLook {
    pub instance: String,
    pub label: String,
    pub color: Option<ColorKey>,
    /// Its fader's home (`+HOME`), dB.
    pub home_db: Option<f64>,
    /// Its fader is one of REVERB's (`+REVERB`): the rule moves it.
    pub reverb: bool,
    pub lufs: Option<LufsSpec>,
    /// A reading for every second of the clock from the one the file started
    /// in, tenths of LUFS; none: not known. Empty: nothing is kept.
    pub readings: Vec<Option<i16>>,
}

/// The strips of the layout the hub serves now, and its faders' law.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ReviewLooks {
    pub law: FaderLaw,
    /// The songs' Live set: its strips are heard on a recording, but for
    /// those labelled in `unheard` (`[review]`).
    pub songs: String,
    pub unheard: Vec<String>,
    pub strips: Vec<ReviewLook>,
}
