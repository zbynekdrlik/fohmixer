//! Where the songs' Live set stood (#320), as marks in the faders' history:
//! from any moment of a recording [`fohmixer_proto::review::position`] says
//! the place in the arrangement.
//!
//! Live tells the place many times a second while it plays; a mark is made
//! of it once a second ([`EVERY`]) and at every start, stop, change of the
//! tempo and jump, at the moment the router heard it. A jump is a place that
//! is not where the set would be had it played on: farther off than
//! [`JUMP_MS`], since a push held up on its way comes late too.

use std::time::{Duration, Instant};

use fohmixer_proto::review::ReviewMark;

use super::faders::{beat_of, round};

/// How often a playing set's place is marked: with the next push that is
/// once a second at least.
pub const EVERY: Duration = Duration::from_millis(900);
/// How often a changing tempo is marked (an automated one moves on and on).
pub const TEMPO_EVERY: Duration = Duration::from_millis(200);
/// How far off the place is a jump, in ms at the tempo.
pub const JUMP_MS: f64 = 250.0;
/// A standing set's place moved from here on, beats.
const MOVED: f64 = 0.001;

/// What Live tells of its set; none: not known.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Place {
    pub beat: Option<f64>,
    pub tempo: Option<f64>,
    pub playing: Option<bool>,
}

/// A mark on the hub's clock.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mark {
    pub at: Instant,
    /// The place and the tempo; none: not known.
    pub place: Option<(f64, f64)>,
    pub playing: bool,
    pub jump: bool,
}

/// The beats of `ms` at `tempo`.
fn beats(ms: f64, tempo: f64) -> f64 {
    ms * tempo / 60_000.0
}

impl Mark {
    fn unknown(at: Instant) -> Self {
        Self {
            at,
            place: None,
            playing: false,
            jump: true,
        }
    }

    /// The set at `at`, had it gone on as it did here; none while this is
    /// not known.
    fn at(&self, at: Instant) -> Option<f64> {
        let (beat, tempo) = self.place?;
        let ms = at.saturating_duration_since(self.at).as_secs_f64() * 1000.0;
        Some(beat + if self.playing { beats(ms, tempo) } else { 0.0 })
    }

    /// The mark in a file that started at `started`.
    pub fn told(&self, started: Instant) -> ReviewMark {
        let ms = self.at.saturating_duration_since(started).as_millis();
        ReviewMark {
            t: u64::try_from(ms).unwrap_or(u64::MAX),
            beat: self.place.map(|(beat, _)| beat_of(beat)),
            tempo: self.place.map(|(_, tempo)| round(tempo, 3)),
            playing: self.playing,
            jump: self.jump,
        }
    }
}

/// Whether `here` is worth a mark after `last`, and whether the set jumped;
/// `fresh`: the place came just now.
fn due(last: Option<&Mark>, here: &Mark, fresh: bool) -> Option<bool> {
    let (beat, tempo) = here.place?;
    let Some((last, on)) = last.and_then(|last| Some((last, last.at(here.at)?))) else {
        return Some(true);
    };
    let off = (beat - on).abs();
    let jump = off > beats(JUMP_MS, tempo);
    let since = here.at.saturating_duration_since(last.at);
    let turned = last.place.is_some_and(|(_, was)| was != tempo);
    let moved = if here.playing {
        fresh && since >= EVERY
    } else {
        off >= MOVED
    };
    (jump || moved || here.playing != last.playing || turned && since >= TEMPO_EVERY)
        .then_some(jump)
}

/// The marks of a set, made as Live tells its place.
#[derive(Debug, Default)]
pub struct Marks {
    /// The set as last heard.
    here: Option<Mark>,
    last: Option<Mark>,
    new: Vec<Mark>,
}

impl Marks {
    /// The set at `now`; `fresh`: its place came just now, else it is an
    /// earlier one and the set went on from there.
    pub fn hear(&mut self, now: Instant, place: Place, fresh: bool) {
        let (Some(beat), Some(tempo), Some(playing)) = (place.beat, place.tempo, place.playing)
        else {
            self.here = None;
            if self.last.is_some_and(|last| last.place.is_some()) {
                self.make(Mark::unknown(now));
            }
            return;
        };
        let on = self.here.filter(|_| !fresh).and_then(|here| here.at(now));
        let here = Mark {
            at: now,
            place: Some((on.unwrap_or(beat), tempo)),
            playing,
            jump: false,
        };
        self.here = Some(here);
        if let Some(jump) = due(self.last.as_ref(), &here, fresh) {
            self.make(Mark { jump, ..here });
        }
    }

    fn make(&mut self, mark: Mark) {
        self.last = Some(mark);
        self.new.push(mark);
    }

    /// The marks made since the last time.
    pub fn take(&mut self) -> Vec<Mark> {
        std::mem::take(&mut self.new)
    }

    /// The set at `now`, as it was heard last.
    pub fn now(&self, now: Instant) -> Mark {
        let Some(here) = self.here else {
            return Mark {
                jump: false,
                ..Mark::unknown(now)
            };
        };
        let tempo = here.place.map(|(_, tempo)| tempo);
        Mark {
            at: now,
            place: here.at(now).zip(tempo),
            ..here
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fohmixer_proto::review::position;

    /// 120 bpm: two beats a second.
    fn at(beat: f64, playing: bool) -> Place {
        Place {
            beat: Some(beat),
            tempo: Some(120.0),
            playing: Some(playing),
        }
    }

    fn slower(beat: f64, tempo: f64) -> Place {
        Place {
            tempo: Some(tempo),
            ..at(beat, true)
        }
    }

    struct Rig {
        t0: Instant,
        marks: Marks,
        told: Vec<ReviewMark>,
    }

    impl Rig {
        /// A set that plays at 10 beats, its first mark made at 0 ms.
        fn new() -> Self {
            let mut rig = Self {
                t0: Instant::now(),
                marks: Marks::default(),
                told: Vec::new(),
            };
            assert_eq!(rig.hear(0, at(10.0, true)), [(0, Some(10.0), true)]);
            rig
        }

        fn time(&self, ms: u64) -> Instant {
            self.t0 + Duration::from_millis(ms)
        }

        /// The marks a fresh place at `ms` makes: when, where and whether by
        /// a jump.
        fn hear(&mut self, ms: u64, place: Place) -> Vec<(u64, Option<f64>, bool)> {
            self.marks.hear(self.time(ms), place, true);
            self.made()
        }

        /// The same with no fresh place.
        fn look(&mut self, ms: u64, place: Place) -> Vec<(u64, Option<f64>, bool)> {
            self.marks.hear(self.time(ms), place, false);
            self.made()
        }

        fn made(&mut self) -> Vec<(u64, Option<f64>, bool)> {
            let new = self.marks.take();
            let told: Vec<ReviewMark> = new.iter().map(|m| m.told(self.t0)).collect();
            self.told.extend(told.clone());
            told.into_iter().map(|m| (m.t, m.beat, m.jump)).collect()
        }
    }

    #[test]
    fn the_waits_and_the_jumps_edge() {
        assert_eq!(EVERY, Duration::from_millis(900));
        assert_eq!(TEMPO_EVERY, Duration::from_millis(200));
        assert_eq!(JUMP_MS, 250.0);
    }

    #[test]
    fn a_playing_set_is_marked_once_a_second_by_what_comes_fresh() {
        let mut rig = Rig::new();
        assert_eq!(rig.hear(30, at(10.06, true)), []);
        assert_eq!(rig.hear(899, at(11.798, true)), []);
        assert_eq!(rig.look(1_000, at(11.798, true)), [], "nothing new came");
        assert_eq!(
            rig.hear(1_010, at(12.02, true)),
            [(1_010, Some(12.02), false)]
        );
        let edge = rig.hear(1_910, at(13.82, true));
        assert_eq!(edge, [(1_910, Some(13.82), false)]);
    }

    #[test]
    fn a_place_off_its_line_by_over_a_quarter_second_is_a_jump() {
        // 100 ms on the place is 10.2 beats; 250 ms are half a beat.
        for (beat, jump) in [(10.7, false), (9.7, false), (10.71, true), (9.69, true)] {
            let mut rig = Rig::new();
            let made = rig.hear(100, at(beat, true));
            let wanted: &[_] = if jump {
                &[(100, Some(beat), true)]
            } else {
                &[]
            };
            assert_eq!(made, wanted, "{beat}");
        }
    }

    #[test]
    fn a_start_and_a_stop_are_marked_where_the_set_was_then() {
        let mut rig = Rig::new();
        rig.hear(60, at(10.12, true));
        // The stop comes with no place of its own: 40 ms after the last.
        assert_eq!(rig.look(100, at(10.12, false)), [(100, Some(10.2), false)]);
        assert_eq!(rig.look(5_000, at(10.12, false)), []);
        // Moved by hand while it stands: a little, then far.
        assert_eq!(
            rig.hear(5_100, at(10.3, false)),
            [(5_100, Some(10.3), false)]
        );
        assert_eq!(rig.hear(5_200, at(10.3004, false)), []);
        assert_eq!(
            rig.hear(5_300, at(64.0, false)),
            [(5_300, Some(64.0), true)]
        );
        assert_eq!(
            rig.look(9_000, at(64.0, true)),
            [(9_000, Some(64.0), false)]
        );
        assert_eq!(rig.look(9_500, at(64.0, true)), []);
        let there = |t| position(&rig.told, t);
        assert_eq!((there(50), there(3_000)), (Some(10.1), Some(10.2)));
        assert_eq!((there(8_000), there(9_250)), (Some(64.0), Some(64.5)));
    }

    #[test]
    fn a_tempo_is_marked_as_it_changes_but_not_every_push_of_a_moving_one() {
        let mut rig = Rig::new();
        rig.hear(490, at(10.98, true));
        // It went on at the old tempo until the new one came.
        let made = rig.look(500, slower(10.98, 60.0));
        assert_eq!(made, [(500, Some(11.0), false)]);
        assert_eq!(rig.told[1].tempo, Some(60.0));
        assert_eq!(rig.hear(699, slower(11.199, 70.0)), []);
        assert_eq!(
            rig.hear(700, slower(11.2, 70.0)),
            [(700, Some(11.2), false)]
        );
        assert_eq!(rig.hear(900, slower(11.433, 70.0)), [], "it stays");
        assert_eq!(position(&rig.told, 250), Some(10.5));
        assert_eq!(position(&rig.told, 600), Some(11.1));
    }

    #[test]
    fn a_set_that_goes_is_marked_once_and_back_it_is_a_jump() {
        let mut rig = Rig::new();
        let gone = Place {
            tempo: None,
            ..at(10.0, true)
        };
        assert_eq!(rig.look(100, gone), [(100, None, true)]);
        assert_eq!(rig.look(300, Place::default()), []);
        assert_eq!(rig.marks.now(rig.time(400)).place, None);
        assert_eq!(rig.hear(500, at(11.0, true)), [(500, Some(11.0), true)]);
        assert_eq!(position(&rig.told, 99), Some(10.198));
        assert_eq!(position(&rig.told, 499), None);
        // One never known says nothing at all.
        let mut marks = Marks::default();
        marks.hear(rig.t0, Place::default(), false);
        assert_eq!(marks.take(), []);
    }

    #[test]
    fn a_files_first_mark_is_the_set_at_its_start() {
        let mut rig = Rig::new();
        rig.hear(60, at(10.12, true));
        let first = rig.marks.now(rig.time(160));
        let wanted = ReviewMark {
            t: 0,
            beat: Some(10.32),
            tempo: Some(120.0),
            playing: true,
            jump: false,
        };
        assert_eq!(first.told(rig.time(160)), wanted);
        assert_eq!(first.told(rig.t0).t, 160);
        let none = Marks::default().now(rig.t0).told(rig.t0);
        assert_eq!((none.beat, none.playing, none.jump), (None, false, false));
    }
}
