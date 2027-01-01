//! What the hub still owes a module's track in Live (#364): pure. One write
//! of a kind is on its way at a time, so an older one never lands on a newer
//! one; what is wanted meanwhile goes out after it.

use super::super::retries::{CONNECT_RETRIES, transient};

/// What comes after a write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Next {
    /// Nothing more is wanted.
    Rest,
    /// Something else is wanted by now: at once.
    Again,
    /// Live did not answer: the same after a while.
    Later,
}

/// One kind of write.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct Owed {
    wanted: Option<bool>,
    /// A write is on its way, or waits for its time.
    runs: bool,
    failures: u32,
}

impl Owed {
    /// `value` is wanted. Whether a write begins now.
    pub fn want(&mut self, value: bool) -> bool {
        self.wanted = Some(value);
        self.failures = 0;
        !std::mem::replace(&mut self.runs, true)
    }

    pub fn wanted(&self) -> Option<bool> {
        self.wanted
    }

    /// The Live set went, and with it what was wanted there.
    pub fn forget(&mut self) {
        self.wanted = None;
    }

    /// The write of `did` ended, with its error.
    pub fn ended(&mut self, did: bool, error: Option<&str>) -> Next {
        let next = match (self.wanted, error) {
            (None, _) => Next::Rest,
            (Some(wanted), _) if wanted != did => Next::Again,
            (Some(_), Some(why)) if transient(why) => {
                self.failures += 1;
                if self.failures <= CONNECT_RETRIES {
                    Next::Later
                } else {
                    Next::Rest
                }
            }
            (Some(_), _) => Next::Rest,
        };
        if next == Next::Rest {
            self.wanted = None;
            self.runs = false;
        }
        next
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LATE: &str = "no result within 3 s";

    #[test]
    fn one_write_runs_and_the_newest_wish_goes_out_after_it() {
        let mut owed = Owed::default();
        assert!(owed.want(true));
        assert!(!owed.want(false));
        assert_eq!(owed.wanted(), Some(false));
        assert_eq!(owed.ended(true, None), Next::Again);
        assert!(!owed.want(false));
        assert_eq!(owed.ended(false, None), Next::Rest);
        assert_eq!(owed.wanted(), None);
        assert!(owed.want(false));
    }

    #[test]
    fn what_live_did_not_answer_is_tried_24_times_and_a_refusal_never() {
        let mut owed = Owed::default();
        owed.want(true);
        for n in 1..=24 {
            assert_eq!(owed.ended(true, Some(LATE)), Next::Later, "{n}");
            assert_eq!(owed.wanted(), Some(true));
        }
        assert_eq!(owed.ended(true, Some(LATE)), Next::Rest);
        // A new wish counts anew.
        assert!(owed.want(true));
        assert_eq!(owed.ended(true, Some(LATE)), Next::Later);
        assert_eq!(owed.ended(true, Some("refused: no")), Next::Rest);
    }

    #[test]
    fn a_set_that_went_wants_nothing() {
        let mut owed = Owed::default();
        owed.want(true);
        owed.forget();
        // The write on its way still runs.
        assert!(!owed.want(true));
        owed.forget();
        assert_eq!(owed.ended(true, Some(LATE)), Next::Rest);
        assert!(owed.want(true));
    }
}
