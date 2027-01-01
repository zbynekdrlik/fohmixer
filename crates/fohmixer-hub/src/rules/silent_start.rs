//! When the silent start that a Live owes is made (#373). Pure: the router
//! tells it what the script says and what goes on.
//!
//! The band's Live loses what its silent start prepared (#304) when a track
//! gets another input, and the next song begins with a hole. The script owes
//! a start then. It costs missed blocks itself, and for about three seconds
//! nobody is served, so it is asked for only while Live stands, nothing of it
//! is heard in the hall, no voices are recorded (#360), and nobody, person or
//! program, works in the sets (#346).
//!
//! The playhead goes back to where it stood. At the set's beginning lies the
//! clip that switches the takes off (#355), so they are switched on again.

/// A start that did not come about (somebody pressed play) is asked for again
/// no sooner than this; twice as long after each more, so that one Live never
/// makes does not hold the faders again and again.
pub const AGAIN_MS: u64 = 30_000;
/// How often that doubles.
const DOUBLES: u32 = 3;
/// So long after it was asked for, a takes' switch that goes off is the
/// start's doing. It takes about three seconds, and Live can stand still in
/// it again: 4.85 s for each input somebody changes.
pub const TAKES_MS: u64 = 30_000;
/// So long once it was made: the place goes back then, and two inputs more
/// can hold Live.
pub const MADE_MS: u64 = 12_000;
/// The switch not on so long after it was written is written again.
pub const SWITCH_MS: u64 = 2_000;

/// What an owed start waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wait {
    /// Nobody knows who holds the sets' lock.
    Lock,
    /// A person holds it.
    Person,
    /// A program does: it plays, measures or writes there.
    Program,
    /// The voices are recorded.
    Voice,
    /// Live plays, or nobody knows whether it does.
    Plays,
    /// It is heard in the hall.
    Sounds,
}

/// What goes on now.
#[derive(Debug, Clone, Copy)]
pub struct Seen {
    /// What the sets' lock says against it.
    pub held: Option<Wait>,
    pub voice: bool,
    pub plays: Option<bool>,
    pub sounds: bool,
    /// Whether the takes are switched on, where that is known.
    pub takes: Option<bool>,
}

/// What a tick does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// It waits for this now.
    Waits(Wait),
    /// The script is asked for it.
    Ask,
    /// It switched the takes off: on again.
    TakesOn,
}

#[derive(Debug, Default)]
pub struct Rule {
    owed: bool,
    waits: Option<Wait>,
    asked: Option<u64>,
    /// How often it was asked for since one was made.
    asks: u32,
    /// It was made since the last tick.
    made: bool,
    takes: Option<Takes>,
}

/// The takes were on as the start was asked for.
#[derive(Debug, Clone, Copy)]
struct Takes {
    /// When that counts no more.
    until: u64,
    /// When they were switched on again.
    written: Option<u64>,
}

impl Wait {
    /// Its name in the event log and in `/api/status`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Lock => "lock",
            Self::Person => "person",
            Self::Program => "program",
            Self::Voice => "voice",
            Self::Plays => "plays",
            Self::Sounds => "sounds",
        }
    }
}

impl Rule {
    /// What the start that is owed waits for (none: it was just asked for);
    /// none at all while none is owed.
    pub fn owed(&self) -> Option<Option<Wait>> {
        self.owed.then_some(self.waits)
    }

    /// The script owes a start, or owes none any more; whether that is new.
    pub fn owes(&mut self, owed: bool) -> bool {
        let new = owed != self.owed;
        if new {
            self.owed = owed;
            self.waits = None;
            self.asks = 0;
            self.made = !owed;
        }
        new
    }

    /// The script said no to the last one asked for: nothing was played, so
    /// the pause grows no longer, and a takes' switch that goes off is
    /// somebody's.
    pub fn refused(&mut self) {
        self.asks = self.asks.saturating_sub(1);
        self.takes = None;
    }

    /// Whether it was asked for so lately that it is not again at `now`.
    fn rests(&self, now: u64) -> bool {
        let pause = AGAIN_MS << self.asks.saturating_sub(1).min(DOUBLES);
        self.asked.is_some_and(|at| now - at < pause)
    }

    /// Whether the takes, switched `on` or not at `now`, are off by the start.
    /// Once they are on again, a person who switches them off means it.
    fn takes_lost(&mut self, on: Option<bool>, now: u64) -> bool {
        if std::mem::take(&mut self.made)
            && let Some(takes) = &mut self.takes
        {
            takes.until = takes.until.min(now + MADE_MS);
        }
        let Some(takes) = self.takes.filter(|takes| now < takes.until) else {
            return false;
        };
        if on == Some(true) && takes.written.is_some() {
            self.takes = None;
        }
        let under_way = takes.written.is_some_and(|at| now - at < SWITCH_MS);
        let lost = on == Some(false) && !under_way;
        if lost {
            let written = Some(now);
            self.takes = Some(Takes { written, ..takes });
        }
        lost
    }

    /// One tick at `now` (ms).
    pub fn step(&mut self, seen: Seen, now: u64) -> Option<Step> {
        if self.takes_lost(seen.takes, now) {
            return Some(Step::TakesOn);
        }
        if !self.owed || self.rests(now) {
            return None;
        }
        let waits = if seen.held.is_some() {
            seen.held
        } else if seen.voice {
            Some(Wait::Voice)
        } else if seen.plays != Some(false) {
            Some(Wait::Plays)
        } else if seen.sounds {
            Some(Wait::Sounds)
        } else {
            None
        };
        let new = waits != self.waits;
        self.waits = waits;
        match waits {
            Some(wait) => new.then_some(Step::Waits(wait)),
            None => {
                self.asked = Some(now);
                self.asks += 1;
                self.takes = (seen.takes == Some(true)).then_some(Takes {
                    until: now + TAKES_MS,
                    written: None,
                });
                Some(Step::Ask)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLEAR: Seen = Seen {
        held: None,
        voice: false,
        plays: Some(false),
        sounds: false,
        takes: None,
    };

    fn owing() -> Rule {
        let mut rule = Rule::default();
        assert!(rule.owes(true));
        rule
    }

    #[test]
    fn nothing_is_asked_for_that_is_not_owed() {
        let mut rule = Rule::default();
        assert!(!rule.owes(false));
        assert_eq!(rule.step(CLEAR, 1_000), None);
        let mut rule = owing();
        assert!(!rule.owes(true), "told again");
        assert!(rule.owes(false));
        assert_eq!(rule.step(CLEAR, 1_000), None);
    }

    #[test]
    fn it_waits_for_the_lock_the_voices_the_song_and_the_hall() {
        let mut rule = owing();
        let mut seen = Seen {
            held: Some(Wait::Person),
            voice: true,
            plays: Some(true),
            sounds: true,
            takes: None,
        };
        assert_eq!(rule.step(seen, 1_000), Some(Step::Waits(Wait::Person)));
        assert_eq!(rule.step(seen, 1_200), None, "said once");
        seen.held = None;
        assert_eq!(rule.step(seen, 1_300), Some(Step::Waits(Wait::Voice)));
        seen.voice = false;
        assert_eq!(rule.step(seen, 1_400), Some(Step::Waits(Wait::Plays)));
        seen.plays = None;
        assert_eq!(rule.step(seen, 1_600), None, "not known is not stopped");
        seen.plays = Some(false);
        assert_eq!(rule.step(seen, 1_800), Some(Step::Waits(Wait::Sounds)));
        seen.sounds = false;
        assert_eq!(rule.step(seen, 2_000), Some(Step::Ask));
    }

    #[test]
    fn one_that_did_not_come_about_is_asked_for_again_later_and_later() {
        let mut rule = owing();
        let mut now = 1_000;
        assert_eq!(rule.step(CLEAR, now), Some(Step::Ask));
        for pause in [30_000, 60_000, 120_000, 240_000, 240_000] {
            assert_eq!(rule.step(CLEAR, now + pause - 1), None);
            now += pause;
            assert_eq!(rule.step(CLEAR, now), Some(Step::Ask));
        }
        // Made, and lost anew at once.
        rule.owes(false);
        rule.owes(true);
        assert_eq!(rule.step(CLEAR, now + AGAIN_MS - 1), None);
        assert_eq!(rule.step(CLEAR, now + AGAIN_MS), Some(Step::Ask));
    }

    #[test]
    fn the_takes_it_switched_off_go_on_again() {
        let with = |takes| Seen { takes, ..CLEAR };
        let asked = |takes| {
            let mut rule = owing();
            assert_eq!(rule.step(with(takes), 1_000), Some(Step::Ask));
            rule
        };
        // Off after the start has been made, as the place is back.
        let mut rule = asked(Some(true));
        assert_eq!(rule.step(with(Some(true)), 2_000), None);
        rule.owes(false);
        assert_eq!(rule.step(with(None), 4_000), None);
        // Live stood still in it once more: later than the three seconds.
        assert_eq!(rule.step(with(Some(false)), 9_000), Some(Step::TakesOn));
        // Not heard on yet: once more, and not at each tick.
        let again = 9_000 + SWITCH_MS;
        assert_eq!(rule.step(with(Some(false)), again - 1), None);
        assert_eq!(rule.step(with(Some(false)), again), Some(Step::TakesOn));
        assert_eq!(rule.step(with(None), again + SWITCH_MS), None, "not known");
        // On: a person who switches them off now means it.
        assert_eq!(rule.step(with(Some(true)), again + 100), None);
        let off = again + 2 * SWITCH_MS;
        assert_eq!(rule.step(with(Some(false)), off), None);
        let last = 1_000 + TAKES_MS - 1;
        let mut rule = asked(Some(true));
        assert_eq!(rule.step(with(Some(false)), last), Some(Step::TakesOn));
        // Later it was a person; before it they were off, or nobody knew.
        let mut rule = asked(Some(true));
        rule.owes(false);
        assert_eq!(rule.step(with(Some(false)), last + 1), None);
        for takes in [Some(false), None] {
            assert_eq!(asked(takes).step(with(Some(false)), last), None);
        }
        // Once it was made, sooner; never later than without that.
        let made = |at: u64, off: u64| {
            let mut rule = asked(Some(true));
            rule.owes(false);
            assert_eq!(rule.step(with(Some(true)), at), None);
            rule.step(with(Some(false)), off)
        };
        assert_eq!(made(4_000, 4_000 + MADE_MS - 1), Some(Step::TakesOn));
        assert_eq!(made(4_000, 4_000 + MADE_MS), None);
        assert_eq!(made(25_000, last), Some(Step::TakesOn));
        assert_eq!(made(25_000, last + 1), None);
    }

    #[test]
    fn a_refused_one_costs_no_longer_pause_and_switched_nothing_off() {
        let on = Seen {
            takes: Some(true),
            ..CLEAR
        };
        let off = Seen {
            takes: Some(false),
            ..CLEAR
        };
        let mut rule = owing();
        let mut now = 1_000;
        for _ in 0..4 {
            assert_eq!(rule.step(on, now), Some(Step::Ask));
            rule.refused();
            assert_eq!(rule.step(off, now + 1_000), None, "a person did that");
            assert_eq!(rule.step(on, now + AGAIN_MS - 1), None);
            now += AGAIN_MS;
        }
        // The next that is made and lost counts as the first.
        assert_eq!(rule.step(on, now), Some(Step::Ask));
        assert_eq!(rule.step(on, now + AGAIN_MS), Some(Step::Ask));
        assert_eq!(rule.step(on, now + 3 * AGAIN_MS - 1), None);
    }

    #[test]
    fn what_it_waits_for_is_said_anew_for_the_next_one() {
        let mut rule = owing();
        let seen = Seen {
            sounds: true,
            ..CLEAR
        };
        assert_eq!(rule.step(seen, 1_000), Some(Step::Waits(Wait::Sounds)));
        rule.owes(false);
        rule.owes(true);
        assert_eq!(rule.step(seen, 1_200), Some(Step::Waits(Wait::Sounds)));
    }
}
