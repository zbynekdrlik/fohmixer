//! When the silent start that a Live owes is made (#373). Pure: the router
//! tells it what the script says and what goes on.
//!
//! The band's Live loses what its silent start prepared (#304) when a track
//! gets another input, and the next song begins with a hole. The script owes
//! a start then. It costs missed blocks itself, and for about three seconds
//! nobody is served, so it is asked for only while Live stands, nothing of it
//! is heard in the hall, and no person works in the sets (#346).

/// A start that did not come about (somebody pressed play) is asked for again
/// no sooner than this.
pub const AGAIN_MS: u64 = 30_000;

/// What an owed start waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wait {
    /// A person holds the sets' lock.
    Person,
    /// Live plays, or nobody knows whether it does.
    Plays,
    /// It is heard in the hall.
    Sounds,
}

/// What goes on now.
#[derive(Debug, Clone, Copy)]
pub struct Seen {
    pub person: bool,
    pub plays: Option<bool>,
    pub sounds: bool,
}

/// What a tick does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// It waits for this now.
    Waits(Wait),
    /// The script is asked for it.
    Ask,
}

#[derive(Debug, Default)]
pub struct Rule {
    owed: bool,
    waits: Option<Wait>,
    asked: Option<u64>,
}

impl Wait {
    /// Its name in the event log and in `/api/status`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Person => "person",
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
        }
        new
    }

    /// One tick at `now` (ms).
    pub fn step(&mut self, seen: Seen, now: u64) -> Option<Step> {
        if !self.owed || self.asked.is_some_and(|at| now - at < AGAIN_MS) {
            return None;
        }
        let waits = if seen.person {
            Some(Wait::Person)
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
                Some(Step::Ask)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLEAR: Seen = Seen {
        person: false,
        plays: Some(false),
        sounds: false,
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
    fn it_waits_for_the_person_the_song_and_the_hall() {
        let mut rule = owing();
        let mut seen = Seen {
            person: true,
            plays: Some(true),
            sounds: true,
        };
        assert_eq!(rule.step(seen, 1_000), Some(Step::Waits(Wait::Person)));
        assert_eq!(rule.step(seen, 1_200), None, "said once");
        seen.person = false;
        assert_eq!(rule.step(seen, 1_400), Some(Step::Waits(Wait::Plays)));
        seen.plays = None;
        assert_eq!(rule.step(seen, 1_600), None, "not known is not stopped");
        seen.plays = Some(false);
        assert_eq!(rule.step(seen, 1_800), Some(Step::Waits(Wait::Sounds)));
        seen.sounds = false;
        assert_eq!(rule.step(seen, 2_000), Some(Step::Ask));
    }

    #[test]
    fn one_that_did_not_come_about_is_asked_for_again_later() {
        let mut rule = owing();
        assert_eq!(rule.step(CLEAR, 1_000), Some(Step::Ask));
        assert_eq!(rule.step(CLEAR, 1_000 + AGAIN_MS - 1), None);
        assert_eq!(rule.step(CLEAR, 1_000 + AGAIN_MS), Some(Step::Ask));
        // Made, and lost anew at once.
        rule.owes(false);
        rule.owes(true);
        assert_eq!(rule.step(CLEAR, 1_001 + AGAIN_MS), None);
        assert_eq!(rule.step(CLEAR, 1_000 + 2 * AGAIN_MS), Some(Step::Ask));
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
