//! The recordings by the clock on the wall (#320): the files are named and
//! kept by UTC, but a service, its rehearsal and the day they belong to are
//! local time. The zone is this machine's (`TimeZone::system`); every
//! function takes it, so a test can be anywhere.

use fohmixer_proto::review::reads::DayPart;
use jiff::civil::{Date, Time, Weekday};
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan as _, Zoned};
use serde::Deserialize;

/// A song that starts at most this long before the service is the service's
/// already.
const EARLY_MIN: i64 = 5;

/// The days as `[review] services` names them.
const DAYS: [(&str, Weekday); 7] = [
    ("mon", Weekday::Monday),
    ("tue", Weekday::Tuesday),
    ("wed", Weekday::Wednesday),
    ("thu", Weekday::Thursday),
    ("fri", Weekday::Friday),
    ("sat", Weekday::Saturday),
    ("sun", Weekday::Sunday),
];

/// When a service starts, every week: `sun 10:00`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct ServiceTime {
    pub day: Weekday,
    pub at: Time,
}

impl ServiceTime {
    pub const fn new(day: Weekday, hour: i8, minute: i8) -> Self {
        Self {
            day,
            at: Time::constant(hour, minute, 0, 0),
        }
    }

    fn read(text: &str) -> Option<Self> {
        let (day, at) = text.split_once(' ')?;
        let (_, day) = DAYS.into_iter().find(|(name, _)| *name == day)?;
        let (hour, minute) = at.split_once(':')?;
        let digits = |text: &str| {
            let two = text.len() == 2 && text.bytes().all(|b| b.is_ascii_digit());
            two.then(|| text.parse::<i8>().ok()).flatten()
        };
        let at = Time::new(digits(hour)?, digits(minute)?, 0, 0).ok()?;
        Some(Self { day, at })
    }
}

impl TryFrom<String> for ServiceTime {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        Self::read(&text)
            .ok_or_else(|| format!("{text:?}: a service time is a day and a time, \"sun 10:00\""))
    }
}

/// `utc_ms` on the wall's clock; none past what a calendar holds.
pub fn local(utc_ms: u64, zone: &TimeZone) -> Option<Zoned> {
    let at = Timestamp::from_millisecond(i64::try_from(utc_ms).ok()?).ok()?;
    Some(at.to_zoned(zone.clone()))
}

/// Seconds since midnight, as the clock on the wall shows them.
pub fn clock_s(at: &Zoned) -> u32 {
    let hms = [at.hour(), at.minute(), at.second()];
    hms.into_iter()
        .fold(0, |s, part| s * 60 + u32::from(part.unsigned_abs()))
}

/// A day as the reads name it; none for anything else.
pub fn day_named(text: &str) -> Option<Date> {
    let day: Date = text.parse().ok()?;
    (day.to_string() == text).then_some(day)
}

/// Which part of its day a song that started at `at` belongs to.
pub fn part_of(at: &Zoned, services: &[ServiceTime]) -> DayPart {
    let day = at.date();
    let mut part = DayPart::Day;
    for service in services.iter().filter(|s| s.day == day.weekday()) {
        let begins = day
            .to_datetime(service.at)
            .to_zoned(at.time_zone().clone())
            .and_then(|begins| begins.checked_sub(EARLY_MIN.minutes()));
        let Ok(begins) = begins else {
            continue;
        };
        if *at >= begins {
            return DayPart::Service;
        }
        part = DayPart::Rehearsal;
    }
    part
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zone() -> TimeZone {
        TimeZone::get("Europe/Bratislava").unwrap()
    }

    fn at(utc: &str) -> Zoned {
        let at: Timestamp = utc.parse().unwrap();
        local(u64::try_from(at.as_millisecond()).unwrap(), &zone()).unwrap()
    }

    fn sundays_and_thursdays() -> [ServiceTime; 2] {
        [
            ServiceTime::new(Weekday::Sunday, 10, 0),
            ServiceTime::new(Weekday::Thursday, 19, 0),
        ]
    }

    #[test]
    fn a_service_time_is_a_day_and_a_time() {
        let read = |text: &str| ServiceTime::try_from(text.to_string());
        assert_eq!(
            read("sun 10:00"),
            Ok(ServiceTime::new(Weekday::Sunday, 10, 0))
        );
        assert_eq!(
            read("wed 07:35"),
            Ok(ServiceTime::new(Weekday::Wednesday, 7, 35))
        );
        for (name, day) in DAYS {
            assert_eq!(read(&format!("{name} 23:59")).unwrap().day, day);
        }
        for bad in [
            "",
            "sun",
            "10:00",
            "sunday 10:00",
            "Sun 10:00",
            "sun 10",
            "sun 9:00",
            "sun 24:00",
            "sun 10:60",
            "sun 10:000",
            "sun +9:00",
            "sun  10:00",
        ] {
            let why = read(bad).unwrap_err();
            assert!(why.contains("a service time is"), "{bad:?}: {why}");
        }
    }

    #[test]
    fn a_song_five_minutes_before_the_service_is_the_services_and_one_before_that_is_not() {
        let part = |utc: &str| part_of(&at(utc), &sundays_and_thursdays());
        // Sunday 20.12.2026, winter time: 10:00 is 09:00 UTC.
        assert_eq!(part("2026-12-20T08:54:59.999Z"), DayPart::Rehearsal);
        assert_eq!(part("2026-12-20T08:55:00Z"), DayPart::Service);
        assert_eq!(part("2026-12-20T11:00:00Z"), DayPart::Service);
        // Thursday 24.12.2026: 19:00 is 18:00 UTC.
        assert_eq!(part("2026-12-24T17:54:59Z"), DayPart::Rehearsal);
        assert_eq!(part("2026-12-24T17:55:00Z"), DayPart::Service);
        // Any other day is one block.
        assert_eq!(part("2026-12-22T09:00:00Z"), DayPart::Day);
        assert_eq!(part_of(&at("2026-12-20T09:00:00Z"), &[]), DayPart::Day);
    }

    #[test]
    fn the_clocks_change_moves_the_service_with_the_wall() {
        let part = |utc: &str| part_of(&at(utc), &sundays_and_thursdays());
        // The Sunday the summer time begins, and the one it ends.
        assert_eq!(part("2026-03-22T08:54:59Z"), DayPart::Rehearsal);
        assert_eq!(part("2026-03-22T08:55:00Z"), DayPart::Service);
        assert_eq!(part("2026-03-29T07:54:59Z"), DayPart::Rehearsal);
        assert_eq!(part("2026-03-29T07:55:00Z"), DayPart::Service);
        assert_eq!(part("2026-10-25T08:54:59Z"), DayPart::Rehearsal);
        assert_eq!(part("2026-10-25T08:55:00Z"), DayPart::Service);
    }

    #[test]
    fn between_two_services_of_a_day_is_the_first_ones() {
        let two = [
            ServiceTime::new(Weekday::Sunday, 17, 0),
            ServiceTime::new(Weekday::Sunday, 10, 0),
        ];
        let part = |utc: &str| part_of(&at(utc), &two);
        assert_eq!(part("2026-12-20T08:00:00Z"), DayPart::Rehearsal);
        assert_eq!(part("2026-12-20T13:00:00Z"), DayPart::Service);
        assert_eq!(part("2026-12-20T17:00:00Z"), DayPart::Service);
    }

    #[test]
    fn the_wall_has_its_own_day_and_time() {
        let late = at("2026-07-04T22:30:05Z");
        assert_eq!(late.date().to_string(), "2026-07-05");
        assert_eq!(clock_s(&late), 30 * 60 + 5);
        assert_eq!(
            clock_s(&at("2026-12-20T09:06:18Z")),
            10 * 3600 + 6 * 60 + 18
        );
        assert!(local(u64::MAX, &zone()).is_none());
    }

    #[test]
    fn a_day_is_named_one_way_only() {
        assert_eq!(day_named("2026-12-20").unwrap().to_string(), "2026-12-20");
        for bad in [
            "",
            "20261220",
            "2026-12-32",
            "2026-12-20T00:00",
            "../2026-12-20",
        ] {
            assert_eq!(day_named(bad), None, "{bad}");
        }
    }
}
