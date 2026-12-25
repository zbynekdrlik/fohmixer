//! When a trim is turned (#319, the owner's ruling of 2026-12-25): on a
//! Thursday, before the rehearsal at 17:00, so that there is time to tune
//! what follows it. In the tablet's local time.

use crate::behave::lufs_history::{DAY_MS, MINUTE_MS, day_label, local_day};

/// The rehearsal's hour, local time.
const REHEARSAL: i64 = 17 * 60;
/// Thursday, days from Sunday.
const THURSDAY: i64 = 4;

const DAYS: [&str; 7] = [
    "SUNDAY",
    "MONDAY",
    "TUESDAY",
    "WEDNESDAY",
    "THURSDAY",
    "FRIDAY",
    "SATURDAY",
];

/// A moment of the tablet's local time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Moment {
    /// Days since 1970-01-01.
    day: i64,
    /// Minutes since midnight.
    minute: i64,
}

impl Moment {
    /// The UTC time `t` on a clock `offset` ms ahead of UTC.
    pub fn at(t: i64, offset: i64) -> Self {
        Self {
            day: local_day(t, offset),
            minute: (t + offset).rem_euclid(DAY_MS) / MINUTE_MS,
        }
    }

    /// Days since Sunday (1970-01-01 was a Thursday).
    fn weekday(self) -> i64 {
        (self.day + THURSDAY).rem_euclid(7)
    }

    /// Whether the rehearsal's Thursday is today and still ahead.
    pub fn right(self) -> bool {
        self.weekday() == THURSDAY && self.minute < REHEARSAL
    }

    /// The next Thursday whose rehearsal is still ahead.
    fn next(self) -> i64 {
        let ahead = (THURSDAY - self.weekday()).rem_euclid(7);
        match ahead {
            0 if !self.right() => self.day + 7,
            _ => self.day + ahead,
        }
    }
}

/// What the warning says against the day: none at the right time.
pub fn wrong_time(now: Moment) -> Option<String> {
    match (now.right(), now.weekday()) {
        (true, _) => None,
        (false, THURSDAY) => Some("THE REHEARSAL HAS BEGUN.".to_string()),
        (false, day) => Some(format!("TODAY IS {}.", DAYS[day as usize])),
    }
}

/// `ALL MICS`' foot: `NEXT CHANCE: THU 31.12, BEFORE THE REHEARSAL AT 17:00`.
pub fn next_chance(now: Moment) -> String {
    format!(
        "NEXT CHANCE: {}, BEFORE THE REHEARSAL AT 17:00",
        day_label(now.next(), now.day)
    )
}
