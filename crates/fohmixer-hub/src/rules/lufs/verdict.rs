//! The input trim's verdict (#319, the design on the ticket): pure. A mic's
//! loudness over the running UTC day against its target, from the readings
//! its strip shows.
//!
//! - **The seconds that count** ([`counts`], [`passes`]): the set's
//!   transport plays, the reading is above [`LOUD_TENTHS`] and the track
//!   passes its input. A song played back with its old takes is no service.
//! - **The loudness** is the one gate rule of the history's graph
//!   (`fohmixer_proto::lufs::gated`), kept as counts by value
//!   (`gated_counts`): a whole day in a few hundred numbers.
//! - **The verdict** ([`MicDay::verdict`]): none before [`VERDICT_SECS`];
//!   whole dB missing to the target, moved only once it is more than
//!   0.75 dB from the one shown ([`moved`]); the hint comes from
//!   `trim::TURN_DB` off and goes under `trim::CALM_DB` ([`hinted`]).
//! - **A turned trim or another microphone** (#374) begins a new part
//!   ([`RunPart`]): the verdict starts anew, the day's line keeps every part
//!   of at least [`PART_SECS`].
//! - **The day's line** ([`Judge::lines`]) stands from [`VERDICT_SECS`] in
//!   the day on; its verdict is its newest part's that has one.

use std::collections::BTreeMap;

use fohmixer_proto::lufs::gated_counts;
use fohmixer_proto::trim::{CALM_DB, MicLine, Part, SongLevel, TURN_DB};
use serde::{Deserialize, Serialize};

/// A reading counts above this (tenths of a LUFS): below it nobody sings.
pub const LOUD_TENTHS: i16 = -400;
/// The counted seconds a verdict takes.
pub const VERDICT_SECS: u32 = 120;
/// A part or a song with fewer counted seconds is not kept.
pub const PART_SECS: u32 = 10;
/// Twice the tenths of a dB a shown verdict may be off (0.75 dB).
const TWICE_MARGIN: i32 = 15;

/// `current_monitoring_state` as Live numbers it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Monitoring {
    In,
    Auto,
    Off,
}

impl Monitoring {
    /// Live's number (0 In, 1 Auto, 2 Off); none for another.
    pub fn of(state: i64) -> Option<Self> {
        match state {
            0 => Some(Self::In),
            1 => Some(Self::Auto),
            2 => Some(Self::Off),
            _ => None,
        }
    }
}

/// Whether a track passes its input to the mix: not muted, and monitored
/// In, or Auto and armed. What is not known does not pass.
pub fn passes(monitoring: Option<Monitoring>, arm: Option<bool>, mute: Option<bool>) -> bool {
    let input = match monitoring {
        Some(Monitoring::In) => true,
        Some(Monitoring::Auto) => arm == Some(true),
        Some(Monitoring::Off) | None => false,
    };
    input && mute == Some(false)
}

/// The reading of a second that counts; none for one that does not.
pub fn counts(plays: Option<bool>, passes: bool, reading: Option<i16>) -> Option<i16> {
    reading.filter(|t| plays == Some(true) && passes && *t > LOUD_TENTHS)
}

/// Tenths of a dB as whole dB (a half away from zero).
pub fn whole_db(tenths: i32) -> i8 {
    (f64::from(tenths) / 10.0).round() as i8
}

/// The verdict shown next when `missing` tenths of a dB are missing to the
/// target: the one `shown` while it is within 0.75 dB of them.
pub fn moved(shown: Option<i8>, missing: i32) -> i8 {
    match shown {
        Some(shown) if 2 * (missing - 10 * i32::from(shown)).abs() <= TWICE_MARGIN => shown,
        _ => whole_db(missing),
    }
}

/// Whether `off` is worth a turn (the hint), when it was (`on`) or not.
pub fn hinted(on: bool, off: i8) -> bool {
    let from = if on { CALM_DB } else { TURN_DB };
    off.unsigned_abs() >= from.unsigned_abs()
}

/// Counted readings by value.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tally(BTreeMap<i16, u32>);

impl Tally {
    pub fn add(&mut self, reading: i16) {
        *self.0.entry(reading).or_insert(0) += 1;
    }

    pub fn secs(&self) -> u32 {
        self.0.values().sum()
    }

    /// The gated loudness; none of nothing.
    pub fn level(&self) -> Option<i16> {
        gated_counts(&self.0)
    }
}

/// A song's seconds in a part.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct RunSong {
    n: u16,
    name: String,
    tally: Tally,
}

/// The seconds sung under one trim into one microphone, while the day runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct RunPart {
    trim: Option<i16>,
    #[serde(default)]
    input: Option<String>,
    first: i64,
    last: i64,
    tally: Tally,
    /// The verdict shown, and whether the hint shows with it.
    off: Option<i8>,
    hint: bool,
    songs: Vec<RunSong>,
}

impl RunPart {
    fn new(trim: Option<i16>, input: Option<String>, ms: i64) -> Self {
        Self {
            trim,
            input,
            first: ms,
            last: ms,
            tally: Tally::default(),
            off: None,
            hint: false,
            songs: Vec::new(),
        }
    }

    fn add(&mut self, goal: i8, ms: i64, reading: i16, song: Option<(u16, &str)>) {
        self.last = ms;
        self.tally.add(reading);
        if let Some((n, name)) = song {
            match self.songs.iter_mut().find(|s| s.n == n) {
                Some(song) => song.tally.add(reading),
                None => {
                    let mut tally = Tally::default();
                    tally.add(reading);
                    self.songs.push(RunSong {
                        n,
                        name: name.to_string(),
                        tally,
                    });
                }
            }
        }
        if self.tally.secs() >= VERDICT_SECS
            && let Some(level) = self.tally.level()
        {
            let off = moved(self.off, missing(goal, level));
            self.hint = hinted(self.hint, off);
            self.off = Some(off);
        }
    }

    /// The part as the day's line keeps it: the verdict is its level's own,
    /// not the number that stood still beside it while it ran.
    fn kept(&self, goal: i8) -> Option<Part> {
        let level = self.tally.level()?;
        Some(Part {
            first: self.first,
            last: self.last,
            secs: self.tally.secs(),
            level,
            off: self.off.map(|_| whole_db(missing(goal, level))),
            trim: self.trim,
            input: self.input.clone(),
            songs: self
                .songs
                .iter()
                .filter(|s| s.tally.secs() >= PART_SECS)
                .filter_map(|s| {
                    Some(SongLevel {
                        n: s.n,
                        name: s.name.clone(),
                        secs: s.tally.secs(),
                        level: s.tally.level()?,
                    })
                })
                .collect(),
        })
    }
}

/// The tenths of a dB missing from `level` to the target `goal` (whole).
pub fn missing(goal: i8, level: i16) -> i32 {
    10 * i32::from(goal) - i32::from(level)
}

/// Which mic a second is of. A day is kept by the label: an index target
/// moves when a track is added before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mic<'a> {
    pub instance: &'a str,
    pub target: &'a str,
    pub label: &'a str,
    pub goal: i8,
}

/// A mic's verdict for its page.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Verdict {
    pub level: Option<i16>,
    pub off: Option<i8>,
    pub hint: Option<i8>,
    /// The seconds counted under the trim as it is now.
    pub secs: u32,
    /// The day's first counted second.
    pub first: Option<i64>,
}

/// One mic's running day.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct MicDay {
    instance: String,
    target: String,
    label: String,
    goal: i8,
    trim: Option<i16>,
    #[serde(default)]
    input: Option<String>,
    parts: Vec<RunPart>,
}

impl MicDay {
    /// The part the trim and the microphone as they are now belong to.
    fn current(&self) -> Option<&RunPart> {
        self.parts
            .last()
            .filter(|p| p.trim.is_none() || p.trim == self.trim)
            .filter(|p| p.input.is_none() || p.input == self.input)
    }

    /// The part a second at `ms` goes to: the running one, or a new one
    /// after one of them changed (a part too short to be kept is let go).
    fn part_at(&mut self, ms: i64) -> &mut RunPart {
        if self.current().is_none()
            && self
                .parts
                .last()
                .is_some_and(|p| p.tally.secs() < PART_SECS)
        {
            self.parts.pop();
        }
        if self.current().is_none() {
            self.parts
                .push(RunPart::new(self.trim, self.input.clone(), ms));
        }
        let part = self.parts.last_mut().expect("pushed above");
        part.trim = part.trim.or(self.trim);
        part.input = part.input.take().or(self.input.clone());
        part
    }

    fn verdict(&self) -> Verdict {
        let part = self.current();
        let off = part.and_then(|p| p.off);
        Verdict {
            level: off.and(part.and_then(|p| p.tally.level())),
            off,
            hint: off.filter(|_| part.is_some_and(|p| p.hint)),
            secs: part.map_or(0, |p| p.tally.secs()),
            first: self.parts.first().map(|p| p.first),
        }
    }

    fn line(&self, day: &str) -> Option<MicLine> {
        let parts: Vec<Part> = self
            .parts
            .iter()
            .filter_map(|p| p.kept(self.goal))
            .collect();
        let secs: u32 = parts.iter().map(|p| p.secs).sum();
        if secs < VERDICT_SECS {
            return None;
        }
        let said = parts.iter().rev().find(|p| p.off.is_some());
        Some(MicLine {
            day: day.to_string(),
            instance: self.instance.clone(),
            target: self.target.clone(),
            label: self.label.clone(),
            goal: self.goal,
            first: parts.first()?.first,
            last: parts.last()?.last,
            secs,
            level: said.map(|p| p.level),
            off: said.and_then(|p| p.off),
            trim: said.and_then(|p| p.trim),
            input: said.and_then(|p| p.input.clone()),
            parts,
        })
    }
}

/// Every mic's running UTC day; what `<data>/trim/today.json` holds, so a
/// restarted hub goes on with it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Judge {
    day: String,
    mics: Vec<MicDay>,
}

impl Judge {
    /// The day the seconds belong to from now on: a new one starts empty.
    pub fn begin(&mut self, day: &str) {
        if self.day != day {
            self.day = day.to_string();
            self.mics.clear();
        }
    }

    pub fn day(&self) -> &str {
        &self.day
    }

    fn mic(&mut self, mic: &Mic<'_>) -> &mut MicDay {
        let at = self
            .mics
            .iter()
            .position(|m| m.instance == mic.instance && m.label == mic.label);
        let at = at.unwrap_or_else(|| {
            self.mics.push(MicDay {
                instance: mic.instance.to_string(),
                target: String::new(),
                label: mic.label.to_string(),
                goal: mic.goal,
                trim: None,
                input: None,
                parts: Vec::new(),
            });
            self.mics.len() - 1
        });
        let day = &mut self.mics[at];
        if day.target != mic.target {
            day.target = mic.target.to_string();
        }
        day.goal = mic.goal;
        day
    }

    /// The gain of `mic`'s trims as known now (one not known changes
    /// nothing: the last one known stands).
    pub fn trim(&mut self, mic: &Mic<'_>, trim: Option<i16>) {
        let day = self.mic(mic);
        day.trim = trim.or(day.trim);
    }

    /// The microphone of `mic`'s track as known now (one not known changes
    /// nothing either).
    pub fn input(&mut self, mic: &Mic<'_>, input: Option<&str>) {
        let day = self.mic(mic);
        if input.is_some() && day.input.as_deref() != input {
            day.input = input.map(str::to_string);
        }
    }

    /// One counted second ([`counts`]) of `mic` at `ms`.
    pub fn second(&mut self, mic: &Mic<'_>, ms: i64, reading: i16, song: Option<(u16, &str)>) {
        let goal = mic.goal;
        self.mic(mic).part_at(ms).add(goal, ms, reading, song);
    }

    /// The mic's verdict now.
    pub fn verdict(&self, instance: &str, label: &str) -> Verdict {
        self.mics
            .iter()
            .find(|m| m.instance == instance && m.label == label)
            .map(MicDay::verdict)
            .unwrap_or_default()
    }

    /// The day's lines: each mic's with enough counted seconds.
    pub fn lines(&self) -> Vec<MicLine> {
        self.mics.iter().filter_map(|m| m.line(&self.day)).collect()
    }
}

#[cfg(test)]
#[path = "verdict_tests.rs"]
mod tests;
