//! One take: its start by the looks at it, its name, and what ended it
//! (#299).

use fohmixer_proto::takes::take_name;
use serde_json::json;

use super::{Act, BACK_BEATS, JUMP_BEATS, Shot, Song, warn};
use crate::rules::claps::median;

/// How many reads give a take's start.
pub const MEASURES: usize = 5;
/// The reads of one take's start lie closer than this (beats; measured
/// 2.5e-7), or the start is not sure.
pub const SPREAD_MAX: f64 = 1e-4;
/// How many looks in a row off a take's line make its start unsure.
pub const DRIFTS: u32 = 2;

/// The distance between the smallest and the largest of `values`.
pub fn spread(values: &[f64]) -> f64 {
    let least = values.iter().copied().fold(f64::INFINITY, f64::min);
    let most = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    (most - least).max(0.0)
}

/// What one look saw of a fired slot (each none: Live gave no answer, as for
/// a slot that holds no clip yet; `time` too when the song went on between
/// the reads around `position`: they are of different ticks).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Seen {
    pub time: Option<f64>,
    pub position: Option<f64>,
    pub recording: Option<bool>,
    pub playing: Option<bool>,
}

/// What Live's state says ended a take: the words of the record.
pub fn cause_of(armed: bool, back_to_arranger: Option<bool>, playing: bool) -> &'static str {
    if !armed {
        "the track is not armed any more"
    } else if back_to_arranger == Some(false) {
        "Back to Arrangement: every Session clip ended"
    } else if playing {
        "the recording ended and the clip plays (its slot fired again, or Session Record)"
    } else {
        "the track's clips were stopped"
    }
}

/// A fired slot.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Take {
    pub(super) slot: u32,
    /// The start by each look, [`MEASURES`] at most.
    pub(super) starts: Vec<f64>,
    /// Looks without a clip.
    pub(super) misses: u32,
    /// Filled slots passed over before this one.
    pub(super) fires: u32,
    /// Whether it was seen recording, and its length then (beats).
    pub(super) recording: bool,
    pub(super) beats: f64,
    pub(super) named: bool,
    /// Looks in a row off the line it was measured on; at [`DRIFTS`] its
    /// start is not sure any more.
    pub(super) off: u32,
    /// How far off the last look was (beats; above 0: the song went ahead).
    pub(super) shift: f64,
}

impl Take {
    pub(super) fn new(slot: u32, fires: u32) -> Self {
        Self {
            slot,
            starts: Vec::new(),
            misses: 0,
            fires,
            recording: false,
            beats: 0.0,
            named: false,
            off: 0,
            shift: 0.0,
        }
    }

    pub(super) fn start(&self) -> Option<f64> {
        median(&self.starts)
    }

    pub(super) fn sure(&self) -> bool {
        self.starts.len() == MEASURES && spread(&self.starts) <= SPREAD_MAX && self.off < DRIFTS
    }

    /// Where the look `seen` found it on the line it was measured on.
    pub(super) fn on_line(&self, seen: &Seen) -> Option<f64> {
        seen.position?;
        seen.time.filter(|_| self.sure() && self.off == 0)
    }

    /// Whether its next look is due soon: its start is not measured yet, or
    /// what may have moved it is not decided (`doubt`: the playhead's).
    pub(super) fn waits(&self, doubt: bool) -> bool {
        self.starts.len() < MEASURES || self.sure() && (doubt || self.off > 0)
    }

    /// The playhead jumped, and the jump is heard: a look off the line by
    /// more than a small jump came from it.
    pub(super) fn jumped(&mut self) {
        let small = (-BACK_BEATS..=JUMP_BEATS).contains(&self.shift);
        if self.off < DRIFTS && !small {
            self.off = 0;
        }
    }

    /// It is over. With a `doubt` about the playhead, or a last look off its
    /// line, its end may lie elsewhere: it is not sure then. Whether its
    /// name is to be written.
    pub(super) fn over(&mut self, doubt: bool) -> bool {
        let was = self.sure();
        if doubt || self.off > 0 {
            self.off = DRIFTS;
        }
        !self.named || was != self.sure()
    }

    pub(super) fn name(&self, song: &str) -> String {
        take_name(song, self.start(), self.sure())
    }
}

/// A look saw the take record: its start measured until [`MEASURES`] looks
/// did (then named), and watched after that. Once the playhead `jumped` the
/// rest of it lies elsewhere, and its start is not to be read any more.
pub(super) fn measure(
    take: &mut Take,
    seen: &Seen,
    helper: &str,
    shot: &Shot,
    song: &Song,
    from: f64,
    jumped: bool,
) -> Vec<Act> {
    take.recording = true;
    take.misses = 0;
    let (Some(time), Some(position)) = (seen.time, seen.position) else {
        return Vec::new();
    };
    take.beats = position;
    if jumped {
        return Vec::new();
    }
    let start = time - position;
    if take.starts.len() < MEASURES {
        take.starts.push(start);
        if take.starts.len() < MEASURES {
            return Vec::new();
        }
        take.named = true;
        let start = take.start().unwrap_or(start);
        return vec![
            Act::Name {
                track: shot.track,
                slot: shot.slot,
                name: take.name(&song.name),
            },
            Act::Log {
                fields: json!({"step": "measured", "track": helper, "slot": shot.slot,
                    "song": song.name, "start": start, "spread": spread(&take.starts),
                    "sure": take.sure(), "after_play": start - from,
                    "into_song": start - song.start}),
                warn: !take.sure(),
            },
        ];
    }
    if take.off >= DRIFTS {
        return Vec::new();
    }
    take.shift = start - take.start().unwrap_or(start);
    let off = take.shift.abs();
    take.off = if off > SPREAD_MAX { take.off + 1 } else { 0 };
    if take.off < DRIFTS {
        return Vec::new();
    }
    // A jump too small for `jumped`: the rest of the take lies elsewhere.
    // (One look off is a jump whose position is still on its way.)
    vec![
        Act::Name {
            track: shot.track,
            slot: shot.slot,
            name: take.name(&song.name),
        },
        warn(
            json!({"step": "drifted", "track": helper, "slot": shot.slot,
            "song": song.name, "beats": position, "off": off}),
        ),
    ]
}
