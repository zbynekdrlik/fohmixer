//! What the engineer changed in a song against the automation (#344, the
//! owner's approved mockup `docs/mockups/review-tidy-v1.html`): one line a
//! fader, for somebody who leads the worship and mixes nothing. A line says
//! how far from its home the fader stood and when, not how often a hand
//! moved it.
//!
//! A fader's home is its 0 dB, or its `+HOME`. Only the time counts in which
//! the set played and the strip was open, and only a value the engineer set
//! ([`Stood`]). dB are tenths throughout (`fader_tenths`: −700 is −∞).

use std::cmp::Reverse;

use fohmixer_proto::lufs::{FADER_FLOOR_TENTHS, fader_tenths};
use fohmixer_proto::review::ReviewMark;
use fohmixer_proto::review::history::{History, Strip, Track};
use fohmixer_proto::review::reads::ReviewLook;

use super::by::By;
use super::show;

/// Nobody hears a smaller change of one track in a mix.
pub const CHANGED_TENTHS: i32 = 20;
/// A shorter one is a move on the way to another place.
const LASTS_MS: u64 = 5_000;
/// Two with less than this between them are one.
const JOINED_MS: u64 = 10_000;
/// How far a mute, or a fader all the way down, counts at the most.
const SHUT_TENTHS: i32 = 400;
/// The curve's points.
const POINTS: u64 = 200;

/// A fader the engineer had away from its home.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub label: String,
    /// `3 dB quieter`.
    pub what: String,
    /// `from 1:22 to 2:49, and once more`.
    pub when: String,
    /// Where each of its changes begins, ms; the one in words is `at`.
    pub starts: Vec<u64>,
    pub at: u64,
    /// How far from home it stood, dB tenths, at even times of the file.
    pub curve: Vec<i32>,
}

/// The curve's picture: [`CURVE`] wide and high, home in its middle.
pub const CURVE: (u32, u32) = (400, 24);
/// What a dB is on it; further than its edge stands at the edge.
const DB_HIGH: f64 = 2.1;

impl Line {
    /// The curve as an SVG `points` list, from edge to edge.
    pub fn points(&self) -> String {
        let (wide, high) = (f64::from(CURVE.0), f64::from(CURVE.1));
        let last = self.curve.len().saturating_sub(1).max(1) as f64;
        let points = self.curve.iter().enumerate().map(|(nth, far)| {
            let y = high / 2.0 - f64::from(*far) / 10.0 * DB_HIGH;
            let x = nth as f64 / last * wide;
            format!("{x:.0},{:.1}", y.clamp(1.0, high - 1.0))
        });
        points.collect::<Vec<_>>().join(" ")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Quieter,
    Louder,
    Muted,
}

/// A time in which the fader stood still.
struct Piece {
    from: u64,
    to: u64,
    far: i32,
    muted: bool,
}

impl Piece {
    fn ms(&self) -> u64 {
        self.to - self.from
    }

    fn side(&self) -> Option<Side> {
        match self.far {
            _ if self.muted => Some(Side::Muted),
            far if far <= -CHANGED_TENTHS => Some(Side::Quieter),
            far if far >= CHANGED_TENTHS => Some(Side::Louder),
            _ => None,
        }
    }
}

/// A change: pieces on one side of home, with little between them.
struct Stretch {
    side: Side,
    from: u64,
    to: u64,
    /// How long it is, what is between its pieces too.
    ms: u64,
    /// Its pieces' distances from home and how long each lasted.
    stood: Vec<(i32, u64)>,
}

impl Stretch {
    fn away_ms(&self) -> u64 {
        self.stood.iter().map(|(_, ms)| ms).sum()
    }

    /// Where it stood in the middle of its time.
    fn far(&self) -> i32 {
        let mut stood = self.stood.clone();
        stood.sort_unstable();
        let half = self.away_ms() / 2;
        let mut past = 0;
        stood
            .iter()
            .find(|(_, ms)| {
                past += ms;
                past > half
            })
            .map_or(0, |(far, _)| *far)
    }

    /// `3 dB quieter`, of a fader whose home is `home`.
    fn what(&self, home: i32) -> String {
        let far = self.far();
        let word = match self.side {
            Side::Muted => return "muted".to_string(),
            _ if far + home <= i32::from(FADER_FLOOR_TENTHS) => {
                return "all the way down".to_string();
            }
            Side::Quieter => "quieter",
            Side::Louder => "louder",
        };
        format!("{} dB {word}", (f64::from(far) / 10.0).round().abs())
    }

    /// How much of a change it is, to tell the greater of two.
    fn weight(&self) -> u64 {
        let far = self.far().abs().min(SHUT_TENTHS);
        u64::from(far.unsigned_abs()) * self.away_ms()
    }
}

/// The lines of the strips `heard`, the most changed first.
pub fn lines(
    history: &History,
    looks: &[Option<&ReviewLook>],
    heard: &[usize],
    len_ms: u64,
) -> Vec<Line> {
    let song = playing(&history.marks, len_ms);
    let mut all: Vec<(u64, Line)> = heard
        .iter()
        .filter_map(|at| Some((history.strips.get(*at)?, looks.get(*at)?)))
        .filter_map(|(strip, look)| line(&Stood::of(strip, *look), &song, len_ms))
        .collect();
    all.sort_by_key(|(weight, _)| Reverse(*weight));
    all.into_iter().map(|(_, line)| line).collect()
}

/// The fader's line and how much of a change it tells; none: it stood where
/// the automation has it.
fn line(stood: &Stood, song: &[(u64, u64)], len_ms: u64) -> Option<(u64, Line)> {
    let pieces = stood.pieces(song);
    let open: u64 = pieces.iter().map(Piece::ms).sum();
    let mut all = stretches(&pieces);
    all.sort_by_key(|one| Reverse(one.weight()));
    let first = all.first()?;
    let when = if first.ms * 10 >= open * 9 {
        "the whole song".to_string()
    } else {
        let more = all[1..].iter().filter(|one| one.side == first.side).count();
        let more = match more {
            0 => String::new(),
            1 => ", and once more".to_string(),
            more => format!(", and {more} times more"),
        };
        let (from, to) = (show::length(first.from), show::length(first.to));
        format!("from {from} to {to}{more}")
    };
    let mut starts: Vec<u64> = all.iter().map(|one| one.from).collect();
    starts.sort_unstable();
    let line = Line {
        label: stood.strip.label.clone(),
        what: first.what(stood.home),
        when,
        starts,
        at: first.from,
        curve: (0..POINTS)
            .map(|nth| (2 * nth + 1) * len_ms / (2 * POINTS))
            .map(|t| stood.at(t).map_or(0, |(far, _)| far))
            .collect(),
    };
    Some((all.iter().map(Stretch::weight).sum(), line))
}

/// Who set a value, from when on; none: it stood so when the song began.
type Set<'a> = Vec<(u64, Option<&'a str>)>;

fn set_by<T: Copy + PartialEq>(track: &Track<T>) -> Set<'_> {
    track
        .made()
        .map(|step| (step.t, step.by.as_deref()))
        .collect()
}

/// The word of who set what stands at `t`; none: nothing stands yet.
fn setter<'a>(set: &Set<'a>, t: u64) -> Option<Option<&'a str>> {
    let next = set.partition_point(|(from, _)| *from <= t);
    Some(set.get(next.checked_sub(1)?)?.1)
}

fn hand(word: Option<&str>) -> bool {
    word.and_then(By::of) == Some(By::Hand)
}

/// A strip against its home, as the engineer had it.
struct Stood<'a> {
    strip: &'a Strip,
    home: i32,
    volumes: Set<'a>,
    mutes: Set<'a>,
    /// Whether what stood when the song began is the engineer's: nobody but a
    /// hand moved it since, and it is none of REVERB's, which its rule keeps
    /// down between the songs.
    from_before: bool,
}

impl<'a> Stood<'a> {
    fn of(strip: &'a Strip, look: Option<&ReviewLook>) -> Self {
        let home_db = look.and_then(|look| look.home_db).unwrap_or(0.0);
        let volumes = set_by(&strip.values.volume);
        let reverb = look.is_some_and(|look| look.reverb);
        Self {
            strip,
            home: (home_db * 10.0).round() as i32,
            from_before: !reverb && volumes.iter().all(|(_, by)| by.is_none() || hand(*by)),
            volumes,
            mutes: set_by(&strip.values.mute),
        }
    }

    /// How far from home it is at `t` and whether a hand muted it: 0 where
    /// the value is the automation's or a rule's; none while it is not open,
    /// and that by nobody's hand.
    fn at(&self, t: u64) -> Option<(i32, bool)> {
        let values = &self.strip.values;
        if values.mute.held(t) == Some(true) {
            return hand(setter(&self.mutes, t)?).then_some((-SHUT_TENTHS, true));
        }
        let level = fader_tenths(values.volume.held(t))?;
        let engineers = match setter(&self.volumes, t)? {
            None => self.from_before,
            by => hand(by),
        };
        let far = i32::from(level) - self.home;
        Some((if engineers { far } else { 0 }, false))
    }

    /// Its pieces in the parts of `song`.
    fn pieces(&self, song: &[(u64, u64)]) -> Vec<Piece> {
        let values = &self.strip.values;
        let mut turns: Vec<u64> = values.volume.steps().iter().map(|step| step.t).collect();
        turns.extend(values.mute.steps().iter().map(|step| step.t));
        turns.sort_unstable();
        turns.dedup();
        let mut pieces = Vec::new();
        for (from, to) in song {
            let mut edges = vec![*from];
            edges.extend(turns.iter().filter(|t| (from..to).contains(t)));
            edges.push(*to);
            edges.dedup();
            for edge in edges.windows(2) {
                let [from, to] = [edge[0], edge[1]];
                if let Some((far, muted)) = self.at(from) {
                    pieces.push(Piece {
                        from,
                        to,
                        far,
                        muted,
                    });
                }
            }
        }
        pieces
    }
}

fn stretches(pieces: &[Piece]) -> Vec<Stretch> {
    let mut all: Vec<Stretch> = Vec::new();
    for side in [Side::Quieter, Side::Louder, Side::Muted] {
        let mut open: Option<Stretch> = None;
        let mut between = 0;
        for piece in pieces {
            if piece.side() != Some(side) {
                between += piece.ms();
                continue;
            }
            let stood = (piece.far, piece.ms());
            match &mut open {
                Some(one) if between <= JOINED_MS => {
                    one.to = piece.to;
                    one.ms += between + piece.ms();
                    one.stood.push(stood);
                }
                _ => all.extend(open.replace(Stretch {
                    side,
                    from: piece.from,
                    to: piece.to,
                    ms: piece.ms(),
                    stood: vec![stood],
                })),
            }
            between = 0;
        }
        all.extend(open);
    }
    all.retain(|one| one.away_ms() >= LASTS_MS);
    all
}

/// The parts of the file in which the set played; the whole of it when
/// nothing is known of that.
fn playing(marks: &[ReviewMark], len_ms: u64) -> Vec<(u64, u64)> {
    // A mark comes every second: they are few parts, not thousands.
    let parts: Vec<&[ReviewMark]> = marks
        .chunk_by(|one, next| one.playing == next.playing)
        .collect();
    let ends = parts.iter().skip(1).map(|part| part[0].t).chain([len_ms]);
    let played: Vec<(u64, u64)> = parts
        .iter()
        .zip(ends)
        .filter(|(part, end)| part[0].playing && part[0].t < *end)
        .map(|(part, end)| (part[0].t, end))
        .collect();
    if played.is_empty() {
        vec![(0, len_ms)]
    } else {
        played
    }
}

#[cfg(test)]
mod tests {
    use fohmixer_proto::volume::volume_of;
    use serde_json::{Value, json};

    use super::*;
    use crate::behave::review::fixture::{history, volume};

    const LEN: u64 = 200_000;

    /// The lines of these strips in a song of 200 s, in words.
    fn told(strips: &[(&str, f64)], changes: &[Value]) -> Vec<String> {
        let history = history(strips, changes);
        let heard: Vec<usize> = (0..strips.len()).collect();
        said(&lines(&history, &vec![None; strips.len()], &heard, LEN))
    }

    fn said(lines: &[Line]) -> Vec<String> {
        let one = |line: &Line| format!("{} {} {}", line.label, line.what, line.when);
        lines.iter().map(one).collect()
    }

    /// A hand's step of the first strip.
    fn hand(t: u64, db: f64) -> Value {
        volume(t, 0, volume_of(db), "page 1")
    }

    fn mute(t: u64, on: bool, by: &str) -> Value {
        json!({"t": t, "c": [{"strip": 0, "p": "mute", "v": on, "by": by}]})
    }

    const VOX: [(&str, f64); 1] = [("VOX", 0.85)];

    #[test]
    fn a_change_says_how_far_and_when() {
        let quieter = [hand(82_000, -3.4), hand(169_000, 0.0)];
        assert_eq!(told(&VOX, &quieter), ["VOX 3 dB quieter from 1:22 to 2:49"]);
        let louder = [hand(178_000, 3.0), hand(196_000, 0.0)];
        assert_eq!(told(&VOX, &louder), ["VOX 3 dB louder from 2:58 to 3:16"]);
        assert_eq!(told(&VOX, &[]), Vec::<String>::new());
    }

    #[test]
    fn two_db_for_five_seconds_are_a_change_and_less_is_none() {
        let of = |db: f64, ms: u64| told(&VOX, &[hand(50_000, db), hand(50_000 + ms, 0.0)]).len();
        assert_eq!((of(-2.0, 5_000), of(2.0, 5_000)), (1, 1));
        assert_eq!((of(-1.9, 60_000), of(1.9, 60_000)), (0, 0));
        assert_eq!(of(-8.0, 4_999), 0);
    }

    #[test]
    fn nine_tenths_of_the_song_are_the_whole_song() {
        let from = |t: u64| told(&VOX, &[hand(t, -4.0)]);
        assert_eq!(from(20_000), ["VOX 4 dB quieter the whole song"]);
        assert_eq!(from(20_001), ["VOX 4 dB quieter from 0:20 to 3:20"]);
        // It stood so when the song began.
        let before = [("BACKING", volume_of(-3.6))];
        assert_eq!(told(&before, &[]), ["BACKING 4 dB quieter the whole song"]);
    }

    #[test]
    fn it_stood_where_it_was_the_middle_of_its_time() {
        // Ten seconds on the way down, then where it stayed.
        let way = [hand(50_000, -2.5), hand(60_000, -6.0), hand(100_000, 0.0)];
        assert_eq!(told(&VOX, &way), ["VOX 6 dB quieter from 0:50 to 1:40"]);
        let half = [hand(50_000, -3.0), hand(60_000, -6.0), hand(70_000, 0.0)];
        assert_eq!(told(&VOX, &half), ["VOX 3 dB quieter from 0:50 to 1:10"]);
    }

    #[test]
    fn a_short_way_back_does_not_end_a_change() {
        let back = |ms: u64| {
            let changes = [
                hand(40_000, -4.0),
                hand(80_000, 0.0),
                hand(80_000 + ms, -4.0),
                hand(100_000, 0.0),
            ];
            told(&VOX, &changes)
        };
        assert_eq!(back(10_000), ["VOX 4 dB quieter from 0:40 to 1:40"]);
        let two = ["VOX 4 dB quieter from 0:40 to 1:20, and once more"];
        assert_eq!(back(10_001), two);
        // The other side of home is another change, and is not one more.
        let sides = [
            hand(40_000, -4.0),
            hand(80_000, 4.0),
            hand(90_000, 0.0),
            hand(120_000, -4.0),
            hand(130_000, 0.0),
            hand(150_000, -4.0),
            hand(160_000, 0.0),
        ];
        assert_eq!(
            told(&VOX, &sides),
            ["VOX 4 dB quieter from 0:40 to 1:20, and 2 times more"]
        );
        let starts = &lines(&history(&VOX, &sides), &[None], &[0], LEN)[0];
        assert_eq!(starts.starts, [40_000, 80_000, 120_000, 150_000]);
        assert_eq!(starts.at, 40_000);
    }

    #[test]
    fn the_most_changed_fader_is_first() {
        let strips = [
            ("SHORT", 0.85),
            ("FAR", volume_of(-8.0)),
            ("LONG", volume_of(-2.0)),
            ("DOWN", 0.0),
            ("NEAR", volume_of(-1.0)),
        ];
        let lines = told(&strips, &[hand(100_000, -9.0), hand(110_000, 0.0)]);
        assert_eq!(
            lines,
            [
                "DOWN all the way down the whole song",
                "FAR 8 dB quieter the whole song",
                "LONG 2 dB quieter the whole song",
                "SHORT 9 dB quieter from 1:40 to 1:50",
            ]
        );
    }

    #[test]
    fn how_far_counts_as_much_as_how_long() {
        // 9 dB for half the song are more than 2 dB for all of it.
        let strips = [("HALF", 0.85), ("WHOLE", volume_of(-2.0))];
        let lines = told(&strips, &[hand(50_000, -9.0), hand(150_000, 0.0)]);
        assert_eq!(
            lines,
            [
                "HALF 9 dB quieter from 0:50 to 2:30",
                "WHOLE 2 dB quieter the whole song",
            ]
        );
    }

    #[test]
    fn a_mute_draws_the_curve_at_its_foot() {
        let history = history(&VOX, &[mute(100_000, true, "page 1")]);
        let line = &lines(&history, &[None], &[0], LEN)[0];
        let points = line.points();
        assert!(
            points.starts_with("0,12.0 ") && points.ends_with(" 400,23.0"),
            "{points}"
        );
    }

    #[test]
    fn a_hands_mute_is_told_and_the_automations_is_not() {
        let by = |by: &str| told(&VOX, &[mute(30_000, true, by), mute(60_000, false, by)]);
        assert_eq!(by("page 1"), ["VOX muted from 0:30 to 1:00"]);
        assert!(by("live").is_empty() && by("rule:stage_aut").is_empty());
        // A strip is no quieter while it is muted.
        let down = [
            mute(30_000, true, "live"),
            hand(31_000, -8.0),
            hand(59_000, 0.0),
            mute(60_000, false, "live"),
        ];
        assert!(told(&VOX, &down).is_empty());
        // And that time is not the song's either: heard for 30 s as it was
        // and for 50 s quieter, or only quieter.
        let open = [mute(30_000, true, "live"), hand(31_000, -8.0)];
        let open = [&open[..], &[mute(150_000, false, "live")]].concat();
        assert_eq!(told(&VOX, &open), ["VOX 8 dB quieter from 2:30 to 3:20"]);
        let mut whole = open;
        whole[0] = mute(0, true, "live");
        assert_eq!(told(&VOX, &whole), ["VOX 8 dB quieter the whole song"]);
    }

    #[test]
    fn what_the_automation_or_a_rule_set_is_not_the_engineers() {
        let at = |by: &str| told(&VOX, &[volume(1_000, 0, volume_of(-8.0), by)]);
        assert_eq!(at("page 1"), ["VOX 8 dB quieter the whole song"]);
        assert!(at("live").is_empty() && at("rule:scenes").is_empty());
        // What stood before is nobody's once the automation moves the fader.
        let before = [("VOX", volume_of(-8.0))];
        assert!(told(&before, &[volume(150_000, 0, volume_of(-9.0), "live")]).is_empty());
        // The automation takes a fader back.
        let taken = [
            hand(40_000, -8.0),
            volume(70_000, 0, volume_of(-5.0), "live"),
        ];
        assert_eq!(told(&VOX, &taken), ["VOX 8 dB quieter from 0:40 to 1:10"]);
        // A Live that was away for a while set nothing.
        let gone =
            json!({"t": 100_000, "c": [{"strip": 0, "p": "volume", "v": null, "by": "live"}]});
        let away = [gone, volume(120_000, 0, volume_of(-8.0), "live")];
        assert_eq!(told(&before, &away), ["VOX 8 dB quieter the whole song"]);
    }

    #[test]
    fn a_strips_home_is_its_0_db_and_a_reverb_that_stands_is_the_rules() {
        let look = |home_db: Option<f64>, reverb: bool| ReviewLook {
            instance: "band".into(),
            label: "X".into(),
            color: None,
            home_db,
            reverb,
            lufs: None,
            readings: Vec::new(),
        };
        let of = |look: &ReviewLook, db: f64, changes: &[Value]| {
            let history = history(&[("X", volume_of(db))], changes);
            said(&lines(&history, &[Some(look)], &[0], LEN))
        };
        let home = look(Some(-6.0), false);
        assert!(of(&home, -6.0, &[]).is_empty());
        assert_eq!(of(&home, 0.0, &[]), ["X 6 dB louder the whole song"]);
        assert_eq!(of(&home, -80.0, &[]), ["X all the way down the whole song"]);
        let reverb = look(None, true);
        assert!(of(&reverb, -6.0, &[]).is_empty());
        let moved = of(&reverb, -6.0, &[hand(100_000, -4.0)]);
        assert_eq!(moved, ["X 4 dB quieter from 1:40 to 3:20"]);
    }

    #[test]
    fn only_the_time_the_set_plays_counts() {
        let mark = |t: u64, playing: bool| {
            json!({"t": t, "marks": [{"t": t, "beat": 64.0,
            "tempo": 120.0, "playing": playing}]})
        };
        // Down while it stood still.
        let pause = [
            mark(50_000, false),
            hand(51_000, -8.0),
            hand(99_000, 0.0),
            mark(100_000, true),
        ];
        assert!(told(&VOX, &pause).is_empty());
        // A pause is nothing between two times of one change.
        let over = [hand(20_000, -8.0), mark(50_000, false), mark(100_000, true)];
        let whole = [&over[..], &[hand(110_000, 0.0)]].concat();
        assert_eq!(told(&VOX, &whole), ["VOX 8 dB quieter from 0:20 to 1:50"]);
        // It began to play as the file ended, or never: the whole file.
        for last in [LEN, LEN + 1_000] {
            let mut never = history(&[("VOX", volume_of(-8.0))], &[mark(last, true)]);
            never.marks[0].playing = false;
            let lines = lines(&never, &[None], &[0], LEN);
            assert_eq!(said(&lines), ["VOX 8 dB quieter the whole song"]);
        }
    }

    #[test]
    fn only_what_is_heard_is_told_and_its_curve_goes_with_it() {
        let two = [("VOX 1", volume_of(-3.0)), ("VOX 2", 0.85)];
        // The curve's 101st second is asked in its middle.
        let changes = [volume(100_400, 1, volume_of(4.0), "page 1")];
        let lines = lines(&history(&two, &changes), &[None, None], &[1], LEN);
        assert_eq!(said(&lines), ["VOX 2 4 dB louder from 1:40 to 3:20"]);
        let curve = &lines[0].curve;
        assert_eq!(curve.len(), 200);
        assert_eq!(
            (curve[0], curve[99], curve[100], curve[199]),
            (0, 0, 40, 40)
        );
        let points = lines[0].points();
        assert!(
            points.starts_with("0,12.0 ") && points.ends_with(" 400,3.6"),
            "{points}"
        );
        // Further than the picture's edge.
        let far = told(&[("VOX", 0.0)], &[]);
        assert_eq!(far, ["VOX all the way down the whole song"]);
    }
}
