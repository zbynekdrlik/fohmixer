//! When the band's mix is recorded (#320, ROZHODNUTÉ of 25.12.2026): a file
//! a song.
//!
//! It starts while the transport plays inside a song and the mix reaches
//! the hall (every mute on its way known and off). Once it runs a mute there
//! is only a value of its history. The file goes on after its song, over the
//! word between two songs, until the next one starts or for [`GAP_MS`]; after
//! [`FULL_MS`] it ends in any case. The song that plays then gets the next
//! file when one may start, or once it may.

use fohmixer_proto::review::{ReviewEnd, ReviewSong};

/// How long a file goes on with no song playing.
pub const GAP_MS: u64 = 5 * 60_000;
/// The longest file.
pub const FULL_MS: u64 = 3 * 3_600_000;

/// A file being written.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub song: ReviewSong,
    pub started_ms: u64,
    /// When its song (or the transport in it) was last heard.
    pub played_ms: u64,
}

/// What a tick does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Stay,
    /// A file starts.
    Start,
    /// The file ends, the song that plays gets the next one.
    Next(ReviewEnd),
    /// The file ends.
    End(ReviewEnd),
}

/// The step at `now_ms`: `song` plays (none: the transport stands, or
/// plays outside every song), and a file may start (`open`: the mix
/// reaches the hall, the disk has room).
pub fn step(run: Option<&Run>, song: Option<&ReviewSong>, open: bool, now_ms: u64) -> Step {
    let Some(run) = run else {
        return if song.is_some() && open {
            Step::Start
        } else {
            Step::Stay
        };
    };
    let full = now_ms.saturating_sub(run.started_ms) >= FULL_MS;
    let next = if open { Step::Next } else { Step::End };
    match song {
        Some(song) if !song.same(&run.song) => next(ReviewEnd::NextSong),
        Some(_) if full => next(ReviewEnd::Full),
        None if full => Step::End(ReviewEnd::Full),
        None if now_ms.saturating_sub(run.played_ms) >= GAP_MS => Step::End(ReviewEnd::NoSong),
        _ => Step::Stay,
    }
}

/// Why nothing is recorded, in the order it is told.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Gate<'a> {
    /// The disk takes no recording: why.
    pub disk: Option<&'a str>,
    /// The mix does not reach the hall: why.
    pub way: Option<&'a str>,
    /// The last try found no sound: why, until it is tried again.
    pub pause: Option<&'a str>,
}

impl Gate<'_> {
    /// Why no file may start; none: one may.
    pub fn shut(&self) -> Option<String> {
        self.disk.or(self.way).or(self.pause).map(str::to_string)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(number: u16) -> ReviewSong {
        ReviewSong {
            number,
            name: format!("Song {number}"),
            start: f64::from(number) * 100.0,
        }
    }

    fn run(started_ms: u64, played_ms: u64) -> Run {
        Run {
            song: song(1),
            started_ms,
            played_ms,
        }
    }

    #[test]
    fn a_file_starts_only_in_a_song_with_the_gate_open() {
        assert_eq!(step(None, Some(&song(1)), true, 0), Step::Start);
        assert_eq!(step(None, Some(&song(1)), false, 0), Step::Stay);
        assert_eq!(step(None, None, true, 0), Step::Stay);
    }

    #[test]
    fn a_running_file_does_not_mind_the_gate_and_ends_at_the_next_song() {
        let run = run(0, 1_000);
        assert_eq!(step(Some(&run), Some(&song(1)), false, 1_000), Step::Stay);
        assert_eq!(
            step(Some(&run), Some(&song(2)), true, 1_000),
            Step::Next(ReviewEnd::NextSong)
        );
        // The next song's file is a new start: it minds the gate.
        assert_eq!(
            step(Some(&run), Some(&song(2)), false, 1_000),
            Step::End(ReviewEnd::NextSong)
        );
        assert_eq!(
            step(Some(&run), Some(&song(1)), false, FULL_MS),
            Step::End(ReviewEnd::Full)
        );
    }

    #[test]
    fn a_file_goes_on_five_minutes_after_its_song() {
        let run = run(0, 60_000);
        assert_eq!(
            step(Some(&run), None, true, 60_000 + GAP_MS - 1),
            Step::Stay
        );
        assert_eq!(
            step(Some(&run), None, true, 60_000 + GAP_MS),
            Step::End(ReviewEnd::NoSong)
        );
        assert_eq!((GAP_MS, FULL_MS), (300_000, 10_800_000));
    }

    #[test]
    fn a_file_is_full_after_three_hours_and_its_song_goes_on_in_the_next() {
        let last = 10 + FULL_MS;
        let run = run(10, last - 1);
        assert_eq!(step(Some(&run), Some(&song(1)), true, last - 1), Step::Stay);
        assert_eq!(
            step(Some(&run), Some(&song(1)), true, last),
            Step::Next(ReviewEnd::Full)
        );
        assert_eq!(step(Some(&run), None, true, last - 1), Step::Stay);
        assert_eq!(
            step(Some(&run), None, true, last),
            Step::End(ReviewEnd::Full)
        );
        assert_eq!(
            step(Some(&run), Some(&song(2)), true, last),
            Step::Next(ReviewEnd::NextSong)
        );
    }

    #[test]
    fn the_gate_tells_the_disk_first_then_the_way_then_the_pause() {
        let gate = |disk, way, pause| Gate { disk, way, pause }.shut();
        assert_eq!(gate(None, None, None), None);
        let all = gate(Some("full"), Some("muted"), Some("no sound"));
        assert_eq!(all.as_deref(), Some("full"));
        let two = gate(None, Some("muted"), Some("no sound"));
        assert_eq!(two.as_deref(), Some("muted"));
        assert_eq!(
            gate(None, None, Some("no sound")).as_deref(),
            Some("no sound")
        );
    }
}
