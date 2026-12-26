//! The recordings as the review's page is told of them (#320): from the
//! index alone, so a file being written and one a page made up are not
//! there. Reads files: call it off the async runtime.

use std::io;
use std::path::{Path, PathBuf};

use fohmixer_proto::layout::LufsPoint;
use fohmixer_proto::lufs::gated;
use fohmixer_proto::review::reads::{
    LISTED_MS, ReviewDays, ReviewLook, ReviewLooks, ReviewMic, ReviewSongs, ReviewTake,
};
use fohmixer_proto::review::{Recording, ReviewGaps};
use fohmixer_proto::trim::MicLine;
use jiff::Zoned;
use jiff::civil::Date;
use jiff::tz::TimeZone;

use super::keep;
use super::times::{ServiceTime, clock_s, local, part_of};
use crate::lufs_history::Seconds;
use crate::rules::lufs::history::{heard, sounds};

/// The least sound of the backing tracks that says how loud they were: less
/// is a count-in, or a tail of the song before.
const BACKING_SECS: usize = 10;

/// A recording and when it started, on the clock on the wall.
#[derive(Debug, Clone, PartialEq)]
pub struct Take {
    pub at: Zoned,
    pub recording: Recording,
}

/// How long a recording sounds: its length without the silence that stands
/// for lost sound.
fn sound_ms(recording: &Recording) -> u64 {
    let ReviewGaps {
        lead_ms, hole_ms, ..
    } = recording.gaps.unwrap_or_default();
    recording.len_ms.saturating_sub(lead_ms + hole_ms)
}

/// The recordings of the page's list, in their order.
fn listed(dir: &Path, zone: &TimeZone) -> io::Result<Vec<Take>> {
    let mut takes: Vec<Take> = keep::index(dir)?
        .into_iter()
        .filter(|r| keep::day_of(&r.file).is_some() && sound_ms(r) >= LISTED_MS)
        .filter_map(|recording| {
            let at = local(recording.started_ms, zone)?;
            Some(Take { at, recording })
        })
        .collect();
    takes.sort_by_key(|take| take.recording.started_ms);
    Ok(takes)
}

/// The days with a song, the newest first.
pub fn days(dir: &Path, zone: &TimeZone) -> io::Result<ReviewDays> {
    let mut days: Vec<Date> = listed(dir, zone)?
        .iter()
        .map(|take| take.at.date())
        .collect();
    days.sort_unstable();
    days.dedup();
    Ok(ReviewDays {
        days: days.iter().rev().map(Date::to_string).collect(),
    })
}

/// The songs of `day`.
pub fn of_day(dir: &Path, zone: &TimeZone, day: Date) -> io::Result<Vec<Take>> {
    let mut takes = listed(dir, zone)?;
    takes.retain(|take| take.at.date() == day);
    Ok(takes)
}

/// The recording of this name and one of its files; none for a name that is
/// not ours, or that the index does not hold.
pub fn find(dir: &Path, name: &str, ending: &str) -> io::Result<Option<(Recording, PathBuf)>> {
    if keep::day_of(name).is_none() {
        return Ok(None);
    }
    let found = keep::index(dir)?.into_iter().find(|r| r.file == name);
    Ok(found.map(|recording| (recording, keep::path_of(dir, name, ending))))
}

/// How loud the track of a loudness point was over these seconds before its
/// own fader, tenths of LUFS: an output point is read after the fader, an
/// input point has none in it. None: it hardly sounded, or nothing is known.
fn before_fader(readings: &[i16], faders: &[i16], after: bool) -> Option<i16> {
    let levels: Vec<i16> = readings
        .iter()
        .zip(faders)
        .filter(|(reading, _)| sounds(**reading))
        .filter_map(|(reading, fader)| {
            if !after {
                return Some(*reading);
            }
            sounds(*fader).then(|| reading.saturating_sub(*fader))
        })
        .collect();
    (levels.len() >= BACKING_SECS).then(|| gated(&levels))?
}

/// The day's window that holds every one of `takes`, UTC ms; none without
/// one.
pub fn window(takes: &[Take]) -> Option<(i64, i64)> {
    let from = takes.iter().map(|take| take.recording.started_ms).min()?;
    let to = takes.iter().map(|take| ended_ms(&take.recording)).max()?;
    Some((i64::try_from(from).ok()?, i64::try_from(to).ok()?))
}

fn ended_ms(recording: &Recording) -> u64 {
    recording.started_ms.saturating_add(recording.len_ms)
}

/// How loud the backing tracks were in each of `takes`, from the seconds of
/// their point over [`window`].
pub fn backing(takes: &[Take], point: &LufsPoint, seconds: &Seconds) -> Vec<Option<i16>> {
    let first = window(takes).map_or(0, |(from, _)| from.unsigned_abs() / 1000);
    let place = |ms: u64| usize::try_from((ms / 1000).saturating_sub(first)).unwrap_or(usize::MAX);
    takes
        .iter()
        .map(|take| {
            let r = &take.recording;
            let range = place(r.started_ms)..place(ended_ms(r));
            before_fader(
                seconds.readings.get(range.clone())?,
                seconds.faders.get(range)?,
                point.spec.target.is_none(),
            )
        })
        .collect()
}

/// A day's list: `backing` a level a take, `mics` the day's verdicts.
pub fn songs(
    day: Date,
    takes: Vec<Take>,
    services: &[ServiceTime],
    backing: Vec<Option<i16>>,
    mics: Vec<MicLine>,
) -> ReviewSongs {
    let mut backing = backing.into_iter();
    ReviewSongs {
        day: day.to_string(),
        songs: takes
            .into_iter()
            .map(|Take { at, recording }| ReviewTake {
                file: recording.file,
                song: recording.song,
                part: part_of(&at, services),
                clock_s: clock_s(&at),
                len_ms: recording.len_ms,
                gaps: recording.gaps,
                backing: backing.next().flatten(),
            })
            .collect(),
        mics: mics
            .into_iter()
            .map(|mic| ReviewMic {
                label: mic.label,
                off: mic.off,
            })
            .collect(),
    }
}

/// The strips' looks with their loudness: `seconds` one for each look that
/// has a loudness point, in their order.
pub fn looks(strips: Vec<ReviewLook>, seconds: Vec<Seconds>) -> ReviewLooks {
    let mut seconds = seconds.into_iter();
    let strips = strips
        .into_iter()
        .map(|mut look| {
            let known = look.lufs.and_then(|_| seconds.next());
            let readings = known.map(|s| s.readings).unwrap_or_default();
            if readings.iter().any(|r| heard(*r)) {
                look.readings = readings
                    .into_iter()
                    .map(|r| heard(r).then_some(r))
                    .collect();
            }
            look
        })
        .collect();
    ReviewLooks { strips }
}

#[cfg(test)]
#[path = "read/tests.rs"]
mod tests;
