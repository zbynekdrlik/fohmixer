//! The review page's words, its wave, its days and its bar.

use fohmixer_proto::review::history::History;
use fohmixer_proto::review::position;
use fohmixer_proto::review::reads::{DayPart, ReviewTake};

use crate::behave::lufs_history::{SECOND_MS, day_name, day_of, hh_mm, hh_mm_ss};
use fohmixer_proto::review::heard::Heard;

/// The wave's bars.
pub const BARS: usize = 150;
/// A bar this far under the song's loudest is the lowest there is.
const RELIEF_DB: f64 = 40.0;
/// How high that one is: a song is no gap.
const LOWEST: f64 = 0.03;
/// The bands' songs count in four (`+CLAPS` too); the history keeps no time
/// signature.
const BEATS_A_BAR: f64 = 4.0;

/// A length or a place in a song: `3:37`.
pub fn length(ms: u64) -> String {
    let s = ms / 1000;
    format!("{}:{:02}", s / 60, s % 60)
}

/// A time of day from its seconds: `10:01`.
pub fn hour(clock_s: u32) -> String {
    hh_mm(i64::from(clock_s) * SECOND_MS, 0)
}

/// The time of day at `t` of a song that started at `clock_s`: `10:06:18`.
pub fn wall(clock_s: u32, t: u64) -> String {
    hh_mm_ss(i64::from(clock_s) * SECOND_MS, t.cast_signed())
}

/// A day, `2026-12-20`, as people say it: `SUN 20.12`.
pub fn day(day: &str) -> String {
    let mut parts = day.splitn(3, '-').map(str::parse::<i64>);
    let mut next = || parts.next()?.ok();
    match (next(), next(), next()) {
        (Some(year), Some(month), Some(date)) => day_name(day_of(year, month, date)),
        _ => day.to_string(),
    }
}

/// The weekday alone: `SUN`.
pub fn weekday(date: &str) -> String {
    let day = day(date);
    day.split(' ').next().unwrap_or_default().to_string()
}

/// A part of the day's list, and when it began.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub part: &'static str,
    pub from: String,
    /// Its songs' places in the day's list.
    pub songs: Vec<usize>,
    /// It is one line until somebody opens it: the rehearsal of a day that
    /// has a service.
    pub folds: bool,
}

impl Block {
    /// The words of a part that folds: `REHEARSAL · 3 SONGS`.
    pub fn line(&self) -> String {
        let songs = if self.songs.len() == 1 {
            "SONG"
        } else {
            "SONGS"
        };
        format!("{} · {} {songs}", self.part, self.songs.len())
    }

    /// Whether its songs are away: as somebody left it (`open`), else unless
    /// the song at `picked` in the day's list is one of them.
    pub fn folded(&self, open: Option<bool>, picked: Option<usize>) -> bool {
        let holds = || picked.is_some_and(|picked| self.songs.contains(&picked));
        self.folds && !open.unwrap_or_else(holds)
    }
}

/// The day's list in its parts.
pub fn blocks(songs: &[ReviewTake]) -> Vec<Block> {
    let mut first = 0;
    let service = songs.iter().any(|song| song.part == DayPart::Service);
    songs
        .chunk_by(|one, next| one.part == next.part)
        .map(|part| {
            let from = first;
            first += part.len();
            Block {
                part: match part[0].part {
                    DayPart::Rehearsal => "REHEARSAL",
                    DayPart::Service => "SERVICE",
                    DayPart::Day => "SONGS",
                },
                from: hour(part[0].clock_s),
                songs: (from..first).collect(),
                folds: service && part[0].part == DayPart::Rehearsal,
            }
        })
        .collect()
}

/// The song a day opens with: the first of the service, else the first.
pub fn first_song(songs: &[ReviewTake]) -> Option<&ReviewTake> {
    songs
        .iter()
        .find(|song| song.part == DayPart::Service)
        .or_else(|| songs.first())
}

/// The day a page opens: the newest, unless one is open already.
pub fn first_day(days: &[String], open: Option<&str>) -> Option<String> {
    days.first().filter(|_| open.is_none()).cloned()
}

/// The day before (`older`) or after `day` in the list, the newest first.
pub fn next_day<'a>(days: &'a [String], day: &str, older: bool) -> Option<&'a str> {
    let at = days.iter().position(|one| one == day)?;
    let next = if older { at + 1 } else { at.checked_sub(1)? };
    days.get(next).map(String::as_str)
}

/// The song's bar at `t`, as Live counts it from the song's locator; none
/// where the set did not stand in the song, or nobody knows where it stood.
pub fn bar(history: &History, t: u64) -> Option<u32> {
    let beats = position(&history.marks, t)? - history.head.song.start;
    // A locator can stand a hair behind the place it was read at.
    let bars = ((beats + 1e-6) / BEATS_A_BAR).floor();
    (bars >= 0.0).then_some(bars as u32 + 1)
}

/// `BAR 46`.
pub fn bar_text(bar: Option<u32>) -> String {
    bar.map_or_else(|| "BAR —".to_string(), |bar| format!("BAR {bar}"))
}

/// What is missing in the song's sound, in words; none: nothing is.
pub fn missing(take: &ReviewTake) -> Option<String> {
    let gaps = take.gaps.filter(|gaps| gaps.holes > 0)?;
    let long = gaps.hole_ms as f64 / 1000.0;
    Some(format!("{long:.1} s of sound missing"))
}

/// The wave: each bar's height, 0 to 1, of what was heard in the hall, the
/// song's loudest bar the highest.
pub fn wave(history: &History, heard: &Heard, len_ms: u64) -> Vec<f64> {
    let levels: Vec<f64> = (0..BARS as u64)
        .map(|bar| {
            let (from, to) = (len_ms * bar / BARS as u64, len_ms * (bar + 1) / BARS as u64);
            history
                .rms
                .iter()
                .filter(|(end, _)| *end > from && end.saturating_sub(1000) < to)
                .map(|(end, db)| db + 20.0 * heard.at(end.saturating_sub(500)).log10())
                .fold(f64::NEG_INFINITY, f64::max)
        })
        .collect();
    let loudest = levels.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    levels
        .into_iter()
        .map(|db| (1.0 + (db - loudest) / RELIEF_DB).max(LOWEST))
        .collect()
}

/// Whether the player sounds: one whose file failed still says that it is not
/// paused.
pub fn plays(paused: bool, failed: bool) -> bool {
    !(paused || failed)
}

/// Where a player that does not know its file yet is taken to once it does, to
/// begin at `at` seconds: nowhere for the file's beginning, where it begins by
/// itself. Taken there while it starts, WebKit's player stays at 0:00 for good
/// now and then (2 of 303 starts; none of 506 that were taken nowhere).
pub fn begin(at: f64) -> Option<f64> {
    (at > 0.0).then_some(at)
}

/// What the page says of a sound that does not play: `unknown`, the browser
/// does not know such a file (`MEDIA_ERR_SRC_NOT_SUPPORTED` without a word
/// for it in `canPlayType`).
pub fn silent(unknown: bool) -> &'static str {
    if unknown {
        "This browser cannot play the recording: an iPhone or iPad needs version 18.4 or later"
    } else {
        "The recording does not play: check the connection, then press play again"
    }
}

/// How far `t` is in the song, 0 to 1.
pub fn along(t: u64, len_ms: u64) -> f64 {
    (t as f64 / len_ms.max(1) as f64).min(1.0)
}

/// The style of what stands `along` the wave.
pub fn left(along: f64) -> String {
    format!("left:{:.3}%", along * 100.0)
}

/// The bars that are played at `t`.
pub fn played(t: u64, len_ms: u64) -> usize {
    (along(t, len_ms) * BARS as f64) as usize
}

/// Where in the song a finger on the wave points: `x` from the wave's left
/// edge, `width` the wave's.
pub fn seek(x: f64, width: f64, len_ms: u64) -> u64 {
    ((x / width.max(1.0)).clamp(0.0, 1.0) * len_ms as f64) as u64
}

/// Where a tap at `x`, `y` fell on what has these `edges` (left, right, top,
/// bottom): how far from its left edge, and how wide it is. None: beside it,
/// or the tap is a key's (`clicks` is 0), which has no place.
pub fn tapped(edges: [f64; 4], (x, y): (f64, f64), clicks: i32) -> Option<(f64, f64)> {
    let [left, right, top, bottom] = edges;
    let inside = (left..=right).contains(&x) && (top..=bottom).contains(&y);
    (inside && clicks > 0).then_some((x - left, right - left))
}

#[cfg(test)]
mod tests {
    use fohmixer_proto::review::reads::DayPart::{Day, Rehearsal, Service};
    use fohmixer_proto::review::{ReviewGaps, ReviewSong};
    use fohmixer_proto::volume::volume_of;
    use serde_json::{Value, json};

    use super::*;
    use crate::behave::review::fixture;

    #[test]
    fn times_read_as_on_a_clock() {
        let lengths = [0, 9_999, 60_000, 217_400, 3_725_000].map(length);
        assert_eq!(lengths, ["0:00", "0:09", "1:00", "3:37", "62:05"]);
        assert_eq!([32_160, 36_119, 0].map(hour), ["08:56", "10:01", "00:00"]);
        assert_eq!(wall(36_273, 104_999), "10:06:17");
        assert_eq!(wall(36_273, 105_000), "10:06:18");
        assert_eq!(wall(86_399, 1_000), "00:00:00");
    }

    #[test]
    fn a_day_is_named_by_its_weekday() {
        for (date, says) in [
            ("2026-12-20", "SUN 20.12"),
            ("2026-12-24", "THU 24.12"),
            ("2027-01-01", "FRI 1.1"),
            ("2027-02-28", "SUN 28.2"),
            ("2027-03-01", "MON 1.3"),
            ("2028-02-29", "TUE 29.2"),
            ("2028-03-01", "WED 1.3"),
            ("2000-02-29", "TUE 29.2"),
            ("2100-03-01", "MON 1.3"),
            ("2026-07-04", "SAT 4.7"),
            ("yesterday", "yesterday"),
            ("2026-12-x", "2026-12-x"),
        ] {
            assert_eq!(day(date), says, "{date}");
        }
        assert_eq!(weekday("2026-12-24"), "THU");
        assert_eq!(weekday("yesterday"), "yesterday");
    }

    fn take(part: DayPart, clock_s: u32) -> ReviewTake {
        ReviewTake {
            file: format!("song-{clock_s}"),
            song: ReviewSong {
                number: 1,
                name: "First Song".into(),
                start: 0.0,
            },
            part,
            clock_s,
            len_ms: 60_000,
            gaps: None,
            backing: None,
        }
    }

    #[test]
    fn a_day_is_told_in_its_parts() {
        let day = [
            take(Rehearsal, 32_160),
            take(Rehearsal, 32_400),
            take(Service, 36_060),
        ];
        let block = |part, from: &str, songs: &[usize]| Block {
            part,
            from: from.into(),
            songs: songs.to_vec(),
            folds: part == "REHEARSAL",
        };
        assert_eq!(
            blocks(&day),
            [
                block("REHEARSAL", "08:56", &[0, 1]),
                block("SERVICE", "10:01", &[2]),
            ]
        );
        assert_eq!(blocks(&[take(Day, 0)]), [block("SONGS", "00:00", &[0])]);
        assert_eq!(blocks(&[]), []);
        // Before the service there is nothing else to show.
        assert!(!blocks(&day[..2])[0].folds);
        assert_eq!(first_song(&day).unwrap().clock_s, 36_060);
        assert_eq!(first_song(&day[..2]).unwrap().clock_s, 32_160);
        assert_eq!(first_song(&[]), None);
    }

    #[test]
    fn the_rehearsal_is_one_line_until_somebody_opens_it() {
        let day = [
            take(Rehearsal, 32_160),
            take(Rehearsal, 32_400),
            take(Service, 36_060),
        ];
        let [rehearsal, service] = &blocks(&day)[..] else {
            panic!("two parts");
        };
        assert_eq!(rehearsal.line(), "REHEARSAL · 2 SONGS");
        assert_eq!(blocks(&day[1..])[0].line(), "REHEARSAL · 1 SONG");
        assert!(rehearsal.folded(None, None) && rehearsal.folded(None, Some(2)));
        // Its own song is open: that one is seen.
        assert!(!rehearsal.folded(None, Some(1)));
        // Somebody's own choice counts more.
        assert!(!rehearsal.folded(Some(true), Some(2)));
        assert!(rehearsal.folded(Some(false), Some(1)));
        assert!(!service.folded(None, None) && !service.folded(Some(false), None));
    }

    #[test]
    fn the_days_go_back_and_forth_and_end() {
        let days = ["2026-12-20", "2026-12-17", "2026-12-13"].map(String::from);
        let next = |day: &str, older: bool| next_day(&days, day, older);
        assert_eq!(next("2026-12-20", true), Some("2026-12-17"));
        assert_eq!(next("2026-12-17", false), Some("2026-12-20"));
        assert_eq!(next("2026-12-20", false), None);
        assert_eq!(next("2026-12-13", true), None);
        assert_eq!(next("2026-12-14", true), None);
        assert_eq!(first_day(&days, None).as_deref(), Some("2026-12-20"));
        assert_eq!(first_day(&days, Some("2026-12-17")), None);
        assert_eq!(first_day(&[], None), None);
    }

    #[test]
    fn the_bar_counts_from_the_songs_locator() {
        // 120 bpm from the song's first beat: a bar every two seconds.
        let song = fixture::history(&[], &[]);
        let at = [0, 1_999, 2_000, 90_000].map(|t| bar(&song, t));
        assert_eq!(at, [Some(1), Some(1), Some(2), Some(46)]);
        let mut before = song.clone();
        before.head.song.start = 66.0;
        assert_eq!([999, 1_000].map(|t| bar(&before, t)), [None, Some(1)]);
        let mut hair = song.clone();
        hair.head.song.start = 64.000_000_5;
        assert_eq!(bar(&hair, 0), Some(1));
        let mut lost = song;
        lost.marks[0].beat = None;
        assert_eq!(bar(&lost, 0), None);
        assert_eq!(bar_text(Some(46)), "BAR 46");
        assert_eq!(bar_text(None), "BAR —");
    }

    #[test]
    fn a_hole_is_told_and_a_late_start_is_not() {
        let with = |holes: u64, hole_ms: u64| {
            let mut one = take(Service, 0);
            one.gaps = Some(ReviewGaps {
                lead_ms: 900,
                holes,
                hole_ms,
                dropped: 0,
            });
            missing(&one)
        };
        assert_eq!(with(0, 0), None);
        assert_eq!(with(2, 1_340).as_deref(), Some("1.3 s of sound missing"));
        assert_eq!(missing(&take(Service, 0)), None);
    }

    fn rms(levels: &[(u64, f64)]) -> Vec<Value> {
        levels
            .iter()
            .map(|(t, db)| json!({"t": t, "rms": db}))
            .collect()
    }

    #[test]
    fn the_wave_is_as_high_as_the_song_was_loud_there() {
        // 150 s: a bar a second.
        let mut lines = rms(&[
            (1_000, -30.0),
            (2_000, -20.0),
            (3_000, -100.0),
            (4_000, -20.0),
            (5_000, -20.0),
        ]);
        // The hall heard the fifth second 10 dB lower.
        lines.push(fixture::way(4_000, 2, "volume", &json!(volume_of(-10.0))));
        let song = fixture::history(&[], &lines);
        let bars = wave(&song, &Heard::of(&song), 150_000);
        assert_eq!(bars.len(), BARS);
        let near = |at: usize, height: f64| {
            assert!((bars[at] - height).abs() < 0.001, "{at}: {}", bars[at]);
        };
        near(0, 0.75);
        near(1, 1.0);
        near(2, LOWEST);
        near(3, 1.0);
        near(4, 0.75);
        near(5, LOWEST);
        assert_eq!(
            wave(&fixture::history(&[], &[]), &Heard::of(&song), 9),
            [LOWEST; BARS]
        );
    }

    #[test]
    fn a_short_songs_seconds_are_wider_than_a_bar() {
        // 15 s: ten bars a second.
        let lines = rms(&[(1_000, -20.0), (2_000, -40.0), (3_000, -20.0)]);
        let song = fixture::history(&[], &lines);
        let bars = wave(&song, &Heard::of(&song), 15_000);
        let highs: Vec<usize> = (0..BARS).filter(|at| bars[*at] == 1.0).collect();
        assert_eq!(highs, (0..10).chain(20..30).collect::<Vec<_>>());
    }

    #[test]
    fn a_file_begins_at_its_beginning_by_itself() {
        assert_eq!(
            [0.0, 0.25, 105.5].map(begin),
            [None, Some(0.25), Some(105.5)]
        );
    }

    #[test]
    fn a_sound_that_does_not_play_says_what_to_do() {
        assert!(silent(true).contains("18.4 or later"));
        assert!(silent(false).contains("press play again"));
        let plays = [(false, false), (true, false), (false, true)].map(|(p, f)| plays(p, f));
        assert_eq!(plays, [true, false, false]);
    }

    #[test]
    fn a_tap_has_a_place_only_on_the_way_itself() {
        let way = [100.0, 300.0, 40.0, 60.0];
        let tap = |x, y| tapped(way, (x, y), 1);
        assert_eq!(tap(150.0, 50.0), Some((50.0, 200.0)));
        assert_eq!(tap(100.0, 40.0), Some((0.0, 200.0)));
        assert_eq!(tap(300.0, 60.0), Some((200.0, 200.0)));
        for (x, y) in [(99.0, 50.0), (301.0, 50.0), (150.0, 39.0), (150.0, 61.0)] {
            assert_eq!(tap(x, y), None, "{x} {y}");
        }
        assert_eq!(tapped(way, (150.0, 50.0), 0), None, "a key's");
        assert_eq!(tapped(way, (150.0, 50.0), 2), Some((50.0, 200.0)));
    }

    #[test]
    fn the_played_part_and_the_finger_agree() {
        assert_eq!(along(30_000, 60_000), 0.5);
        assert_eq!((along(70_000, 60_000), along(0, 0)), (1.0, 0.0));
        assert_eq!(left(0.123_456), "left:12.346%");
        assert_eq!(played(0, 60_000), 0);
        assert_eq!(played(30_000, 60_000), 75);
        assert_eq!(played(60_000, 60_000), 150);
        assert_eq!(seek(446.0, 892.0, 60_000), 30_000);
        assert_eq!(seek(-3.0, 892.0, 60_000), 0);
        assert_eq!(seek(900.0, 892.0, 60_000), 60_000);
        assert_eq!(seek(1.0, 0.0, 60_000), 60_000);
    }
}
