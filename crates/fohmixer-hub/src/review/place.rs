//! File time is wall time (#320): where a matrix's packets go in the file.
//!
//! A matrix is judged as a whole: a late frame poll puts more frames in one
//! ([`crate::listen::poll`]), so a packet's own lateness says nothing. The
//! file's end with the matrix is held against when the matrix came. One that
//! is a hole ([`HOLE_MS`]) late may have lost sound before it, or it only
//! stood in the way (the hub or Live's main thread was busy) and the ones
//! behind it are on time again: no sound comes too early, so a matrix is as
//! late as the least late of it and those behind it. A late one waits for
//! them up to [`SETTLE_MS`], then silence goes in for what is missing. The
//! file's first one always waits: the file's start is its exact place. At
//! the file's end nothing comes behind: only what is [`SETTLE_MS`] late is a
//! hole there, less may still be on its way (it goes into the next file).
//! From [`AHEAD_MS`] ahead (a sound card's clock faster than the PC's)
//! packets are left out.

use std::collections::VecDeque;

/// A packet's length, ms.
pub const FRAME_MS: u64 = 20;
/// A hole from this length on is filled and counted.
pub const HOLE_MS: i64 = 100;
/// A file this far ahead of the clock leaves packets out.
pub const AHEAD_MS: i64 = 100;
/// How long a late matrix waits for the ones behind it.
pub const SETTLE_MS: u64 = 1_000;

/// The next `packets` that wait go into the file: `silence` before them,
/// `skip` of them left out (the oldest).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Put {
    pub silence: u64,
    pub skip: u64,
    pub packets: u64,
}

/// How late a file of `packets` is at `at_ms`; negative: ahead.
fn lateness(packets: u64, at_ms: u64) -> i64 {
    millis(at_ms).saturating_sub(millis(packets.saturating_mul(FRAME_MS)))
}

fn millis(v: u64) -> i64 {
    i64::try_from(v).unwrap_or(i64::MAX)
}

/// The whole packets in `ms`; none in a negative time.
fn frames(ms: i64) -> u64 {
    u64::try_from(ms).unwrap_or(0) / FRAME_MS
}

/// The silent packets a file of `packets` that ends at `at_ms` needs at its
/// end, and whether they are a hole.
pub fn missing(packets: u64, at_ms: u64) -> (u64, bool) {
    let late = lateness(packets, at_ms);
    let silent = if late < HOLE_MS { 0 } else { frames(late) };
    (silent, late >= millis(SETTLE_MS))
}

/// A matrix that waits.
#[derive(Debug, Clone, Copy)]
struct Kept {
    at_ms: u64,
    packets: u64,
    /// How late the least late of it and those behind it is, ms.
    late: i64,
}

/// Judges a file's matrices in the order they come.
#[derive(Debug, Default)]
pub struct Judge {
    kept: VecDeque<Kept>,
    /// The file's first matrix has its place.
    begun: bool,
}

impl Judge {
    /// A matrix of `packets` that came `at_ms` after the file's start to a
    /// file of `before` packets, those that wait included: what goes into
    /// the file now.
    pub fn matrix(&mut self, before: u64, packets: u64, at_ms: u64) -> Vec<Put> {
        let late = lateness(before + packets, at_ms);
        for kept in &mut self.kept {
            kept.late = kept.late.min(late);
        }
        self.kept.push_back(Kept {
            at_ms,
            packets,
            late,
        });
        self.puts(HOLE_MS, |kept| {
            at_ms.saturating_sub(kept.at_ms) >= SETTLE_MS
        })
    }

    /// The file ends: all that waits goes into it.
    pub fn rest(&mut self) -> Vec<Put> {
        self.puts(millis(SETTLE_MS), |_| true)
    }

    /// The matrices that go in now; `hole`: from how late on one misses
    /// sound before it, `settled`: one waited long enough.
    fn puts(&mut self, hole: i64, settled: impl Fn(&Kept) -> bool) -> Vec<Put> {
        let mut puts = Vec::new();
        while let Some(first) = self.kept.front().copied() {
            let on_time = self.begun && first.late < hole;
            if !on_time && !settled(&first) {
                break;
            }
            self.kept.pop_front();
            let near = on_time && first.late > -AHEAD_MS;
            let late = if near { 0 } else { first.late };
            let put = Put {
                silence: frames(late),
                skip: frames(late.saturating_neg()).min(first.packets),
                packets: first.packets,
            };
            let moved = millis(put.silence * FRAME_MS) - millis(put.skip * FRAME_MS);
            for kept in &mut self.kept {
                kept.late -= moved;
            }
            self.begun = true;
            puts.push(put);
        }
        puts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(silence: u64, skip: u64, packets: u64) -> Put {
        Put {
            silence,
            skip,
            packets,
        }
    }

    /// A file that began on time.
    fn begun() -> Judge {
        Judge {
            begun: true,
            ..Judge::default()
        }
    }

    #[test]
    fn the_constants() {
        assert_eq!((FRAME_MS, HOLE_MS, AHEAD_MS), (20, 100, 100));
        assert_eq!(SETTLE_MS, 1_000);
    }

    #[test]
    fn a_matrix_on_time_goes_in_at_once() {
        // 51 packets are 1020 ms.
        assert_eq!(begun().matrix(50, 1, 1_020), [put(0, 0, 1)]);
        assert_eq!(begun().matrix(50, 1, 1_119), [put(0, 0, 1)]);
        assert_eq!(begun().matrix(50, 1, 1_120), []);
        // A late one that holds all its frames is on time as a whole.
        assert_eq!(begun().matrix(50, 25, 1_500), [put(0, 0, 25)]);
    }

    #[test]
    fn a_file_ahead_of_the_clock_leaves_the_oldest_out() {
        assert_eq!(begun().matrix(40, 11, 921), [put(0, 0, 11)]);
        assert_eq!(begun().matrix(40, 11, 920), [put(0, 5, 11)]);
        assert_eq!(begun().matrix(40, 11, 901), [put(0, 5, 11)]);
        assert_eq!(begun().matrix(40, 11, 900), [put(0, 6, 11)]);
        assert_eq!(begun().matrix(50, 1, 900), [put(0, 1, 1)], "all of it");
    }

    #[test]
    fn a_matrix_that_was_only_held_up_is_no_hole() {
        // Matrices of a frame stood for 200 ms and come in one go.
        let mut judge = begun();
        for before in 50..=55 {
            assert_eq!(judge.matrix(before, 1, 1_220), [], "{before}");
        }
        // The seventh is 80 ms late: so were they all.
        assert_eq!(judge.matrix(56, 1, 1_220), [put(0, 0, 1); 7]);
        assert_eq!(judge.matrix(57, 1, 1_220), [put(0, 0, 1)]);
    }

    #[test]
    fn what_the_least_late_one_behind_a_hole_misses_is_the_hole() {
        let mut judge = begun();
        // A second is lost; the first one after it is held up by 60 ms.
        assert_eq!(judge.matrix(50, 1, 2_080), []);
        assert_eq!(judge.matrix(51, 3, 2_090), []);
        assert_eq!(judge.matrix(54, 1, 2_130), []);
        assert_eq!(judge.matrix(55, 47, 3_079), []);
        assert_eq!(
            judge.matrix(102, 1, 3_080),
            [
                put(50, 0, 1),
                put(0, 0, 3),
                put(0, 0, 1),
                put(0, 0, 47),
                put(0, 0, 1)
            ]
        );
        assert_eq!(judge.matrix(153, 1, 3_100), [put(0, 0, 1)]);
    }

    #[test]
    fn a_files_first_matrix_waits_and_gets_its_exact_place() {
        let mut judge = Judge::default();
        assert_eq!(judge.matrix(0, 1, 100), []);
        assert_eq!(judge.matrix(1, 1, 105), [], "65 ms late");
        assert_eq!(judge.matrix(2, 1, 140), []);
        assert_eq!(judge.matrix(3, 46, 1_099), []);
        assert_eq!(
            judge.matrix(49, 1, 1_100),
            [
                put(3, 0, 1),
                put(0, 0, 1),
                put(0, 0, 1),
                put(0, 0, 46),
                put(0, 0, 1)
            ]
        );
    }

    #[test]
    fn a_hole_soon_after_the_start_stands_where_it_was() {
        let mut judge = Judge::default();
        assert_eq!(judge.matrix(0, 1, 80), []);
        assert_eq!(judge.matrix(1, 1, 100), []);
        // A second is lost before the third.
        assert_eq!(
            judge.matrix(2, 1, 1_120),
            [put(3, 0, 1), put(0, 0, 1)],
            "the third is 1000 ms late now and waits"
        );
        assert_eq!(judge.rest(), [put(50, 0, 1)]);
        assert_eq!(judge.rest(), []);
    }

    #[test]
    fn what_is_less_than_a_second_late_at_the_end_is_no_hole() {
        let mut judge = begun();
        assert_eq!(judge.matrix(50, 1, 2_019), []);
        assert_eq!(judge.rest(), [put(0, 0, 1)]);
        assert_eq!(judge.matrix(50, 1, 2_020), []);
        assert_eq!(judge.rest(), [put(50, 0, 1)]);
    }

    #[test]
    fn what_came_before_the_files_start_is_left_out() {
        let mut judge = Judge::default();
        assert_eq!(judge.matrix(0, 8, 20), [], "140 ms ahead");
        assert_eq!(judge.matrix(8, 1, 80), []);
        // The one behind it is no longer ahead then.
        assert_eq!(judge.rest(), [put(0, 7, 8), put(0, 0, 1)]);
        assert_eq!(judge.matrix(2, 1, 60), [put(0, 0, 1)], "it began");
    }

    #[test]
    fn a_files_end_is_filled_from_a_holes_length_on() {
        assert_eq!(missing(50, 1_099), (0, false));
        assert_eq!(missing(50, 1_100), (5, false));
        assert_eq!(missing(50, 1_139), (6, false));
        assert_eq!(missing(50, 900), (0, false));
        assert_eq!(missing(50, 1_999), (49, false));
        assert_eq!(missing(50, 2_000), (50, true), "a stream that stopped");
    }
}
