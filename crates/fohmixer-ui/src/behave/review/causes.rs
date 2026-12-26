//! The three cards under the strips: what may have made the mix what it was.
//! A card without its data says so instead of a number.

use fohmixer_proto::lufs::{FADER_FLOOR_TENTHS, fader_tenths, median};
use fohmixer_proto::review::ReviewMark;
use fohmixer_proto::review::history::{History, Strip};
use fohmixer_proto::review::reads::{ReviewLook, ReviewMic, ReviewSongs, ReviewTake};
use fohmixer_proto::trim::TURN_DB;

use super::moves::By;

/// A fader this far from its home is away from it.
const AWAY_TENTHS: i32 = 5;

/// One thing that was off: `VOX 2 5 dB LOW`, the number in bold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Off {
    pub before: String,
    pub bold: String,
    pub after: &'static str,
}

/// A card's words: what was off, then the calm lines.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Card {
    pub off: Vec<Off>,
    pub calm: Vec<String>,
}

fn says(line: &str) -> Card {
    Card {
        off: Vec::new(),
        calm: vec![line.to_string()],
    }
}

/// The mics' level at the input against their target, that day.
pub fn mics(mics: &[ReviewMic]) -> Card {
    if mics.is_empty() {
        return says("no mic was measured that day");
    }
    let mut card = Card::default();
    let (mut fits, mut quiet) = (Vec::new(), Vec::new());
    for mic in mics {
        let word = match mic.off {
            Some(off) if off >= TURN_DB => "LOW",
            Some(off) if off <= -TURN_DB => "HIGH",
            Some(_) => {
                fits.push(mic.label.as_str());
                continue;
            }
            None => {
                quiet.push(mic.label.as_str());
                continue;
            }
        };
        card.off.push(Off {
            before: mic.label.clone(),
            bold: format!("{} dB {word}", mic.off.unwrap_or_default().unsigned_abs()),
            after: "",
        });
    }
    if !fits.is_empty() {
        card.calm.push(format!("{} on target", fits.join(", ")));
    }
    if !quiet.is_empty() {
        card.calm
            .push(format!("{} hardly sung into", quiet.join(", ")));
    }
    card
}

/// The backing tracks of `take` against the day's other songs, before their
/// fader.
pub fn backing(day: &ReviewSongs, take: &ReviewTake) -> Card {
    let Some(own) = take.backing else {
        let kept = day.songs.iter().any(|song| song.backing.is_some());
        return says(if kept {
            "not heard in this song"
        } else {
            "no loudness of them is known that day"
        });
    };
    let others: Vec<i16> = day
        .songs
        .iter()
        .filter(|other| !other.song.same(&take.song))
        .filter_map(|other| other.backing)
        .collect();
    let Some(usual) = median(&others) else {
        return says("no other song that day to compare them with");
    };
    let louder = (f64::from(own) - f64::from(usual)) / 10.0;
    let before_the_fader = "before the fader".to_string();
    let word = match louder.round() {
        0.0 => {
            let same = "as loud as in the other songs".to_string();
            return Card {
                off: Vec::new(),
                calm: vec![same, before_the_fader],
            };
        }
        more if more.is_sign_positive() => "LOUDER",
        _ => "QUIETER",
    };
    Card {
        off: vec![Off {
            before: String::new(),
            bold: format!("{} dB {word}", louder.round().abs()),
            after: "than in the other songs",
        }],
        calm: vec![before_the_fader],
    }
}

/// The faders the engineer had away from their home (0 dB, or their
/// `+HOME`) for most of the song, the furthest first.
pub fn faders(history: &History, looks: &[Option<&ReviewLook>], len_ms: u64) -> Card {
    let song = playing(&history.marks, len_ms);
    let mut away: Vec<(&str, i16, i32)> = history
        .strips
        .iter()
        .zip(looks)
        .filter(|(strip, look)| is_engineers(strip, look.is_some_and(|look| look.reverb)))
        .filter_map(|(strip, look)| {
            let home_db = look.and_then(|look| look.home_db).unwrap_or(0.0);
            let home = (home_db * 10.0).round() as i32;
            let level = stood_at(strip, &song, home)?;
            let far = (i32::from(level) - home).abs();
            Some((strip.label.as_str(), level, far))
        })
        .collect();
    away.sort_by_key(|(_, _, far)| -far);
    let homes = looks.iter().flatten().filter_map(|look| look.home_db);
    let stand = match homes.map(f64::abs).fold(0.0, f64::max) {
        0.0 => "at 0: the automation alone",
        _ => "at home: the automation alone",
    };
    if away.is_empty() {
        return says(&format!("all {stand}"));
    }
    Card {
        off: away
            .into_iter()
            .map(|(label, level, _)| Off {
                before: label.to_string(),
                bold: whole_db(level),
                after: "",
            })
            .collect(),
        calm: vec![format!("the rest {stand}")],
    }
}

/// Whether where this fader stood is the engineer's doing: a hand moved it in
/// the song, or nothing did and it is none of REVERB's.
fn is_engineers(strip: &Strip, reverb: bool) -> bool {
    let moved: Vec<Option<By>> = strip
        .values
        .volume
        .made()
        .filter_map(|step| step.by.as_deref())
        .map(By::of)
        .collect();
    moved.contains(&Some(By::Hand)) || (moved.is_empty() && !reverb)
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

/// Where a fader stood away from `home` for more than half of the time it
/// was open in `song`; none when it did not.
fn stood_at(strip: &Strip, song: &[(u64, u64)], home: i32) -> Option<i16> {
    let volume = &strip.values.volume;
    let mute = &strip.values.mute;
    let mut turns: Vec<u64> = volume.steps().iter().map(|step| step.t).collect();
    turns.extend(mute.steps().iter().map(|step| step.t));
    turns.extend(song.iter().map(|(from, _)| *from));
    turns.sort_unstable();
    turns.dedup();
    let mut open = 0;
    let mut away: Vec<(i16, u64)> = Vec::new();
    for (from, to) in song {
        let inside: Vec<u64> = turns
            .iter()
            .copied()
            .filter(|t| (*from..*to).contains(t))
            .collect();
        for (at, t) in inside.iter().enumerate() {
            let lasts = inside.get(at + 1).unwrap_or(to) - t;
            if mute.held(*t) == Some(true) {
                continue;
            }
            let Some(level) = fader_tenths(volume.held(*t)) else {
                continue;
            };
            open += lasts;
            if (i32::from(level) - home).abs() >= AWAY_TENTHS {
                away.push((level, lasts));
            }
        }
    }
    let total: u64 = away.iter().map(|(_, lasts)| lasts).sum();
    if total * 2 <= open {
        return None;
    }
    away.sort_unstable();
    let mut passed = 0;
    away.into_iter().find_map(|(level, lasts)| {
        passed += lasts;
        (passed * 2 >= total).then_some(level)
    })
}

/// `−8 dB`, `+3 dB`, `0 dB`, `−∞`.
fn whole_db(tenths: i16) -> String {
    if tenths <= FADER_FLOOR_TENTHS {
        return "−∞".to_string();
    }
    let db = (f64::from(tenths) / 10.0).round() as i32;
    let sign = match db.signum() {
        0 => "",
        1 => "+",
        _ => "−",
    };
    format!("{sign}{} dB", db.abs())
}

#[cfg(test)]
mod tests {
    use fohmixer_proto::review::ReviewSong;
    use fohmixer_proto::review::reads::DayPart;
    use fohmixer_proto::volume::volume_of;
    use serde_json::{Value, json};

    use super::*;
    use crate::behave::review::fixture::{history, volume};

    fn off(card: &Card) -> Vec<String> {
        card.off
            .iter()
            .map(|one| {
                format!("{} {} {}", one.before, one.bold, one.after)
                    .trim()
                    .to_string()
            })
            .collect()
    }

    fn mic(label: &str, off: Option<i8>) -> ReviewMic {
        ReviewMic {
            label: label.into(),
            off,
        }
    }

    #[test]
    fn a_mic_three_db_from_its_target_is_named() {
        let day = [
            mic("VOX 1", Some(2)),
            mic("VOX 2", Some(3)),
            mic("VOX 3", Some(-2)),
            mic("VOX 4", Some(-3)),
            mic("VOX 5", None),
        ];
        let card = mics(&day);
        assert_eq!(off(&card), ["VOX 2 3 dB LOW", "VOX 4 3 dB HIGH"]);
        assert_eq!(
            card.calm,
            ["VOX 1, VOX 3 on target", "VOX 5 hardly sung into"]
        );
        let low = mics(&[mic("VOX 1", Some(9))]);
        assert_eq!(
            (off(&low), low.calm),
            (vec!["VOX 1 9 dB LOW".into()], vec![])
        );
        assert_eq!(mics(&[]).calm, ["no mic was measured that day"]);
    }

    fn take(name: &str, backing: Option<i16>) -> ReviewTake {
        ReviewTake {
            file: name.into(),
            song: ReviewSong {
                number: 1,
                name: name.into(),
                start: 0.0,
            },
            part: DayPart::Service,
            clock_s: 0,
            len_ms: 1,
            gaps: None,
            backing,
        }
    }

    fn day(songs: &[(&str, Option<i16>)]) -> ReviewSongs {
        ReviewSongs {
            day: "2026-12-20".into(),
            songs: songs.iter().map(|(name, b)| take(name, *b)).collect(),
            mics: Vec::new(),
        }
    }

    #[test]
    fn the_backing_tracks_are_told_against_the_middle_of_the_other_songs() {
        let of = |own: Option<i16>, others: &[(&str, Option<i16>)]| {
            let mut all = vec![("Own", own)];
            all.extend(others);
            let day = day(&all);
            backing(&day, &day.songs[0])
        };
        // The song's own rehearsal is no other song.
        let others = [
            ("Own", Some(0)),
            ("A", Some(-190)),
            ("B", Some(-200)),
            ("C", Some(-300)),
        ];
        let louder = of(Some(-180), &others);
        assert_eq!(off(&louder), ["2 dB LOUDER than in the other songs"]);
        assert_eq!(louder.calm, ["before the fader"]);
        let quieter = of(Some(-215), &others);
        assert_eq!(off(&quieter), ["2 dB QUIETER than in the other songs"]);
        let same = ["as loud as in the other songs", "before the fader"];
        assert_eq!(of(Some(-196), &others).calm, same);
        assert_eq!(of(Some(-204), &others).calm, same);
        assert_eq!(
            off(&of(Some(-195), &others)),
            ["1 dB LOUDER than in the other songs"]
        );
    }

    #[test]
    fn backing_tracks_nobody_can_compare_say_why() {
        let silent = day(&[("Own", None), ("A", Some(-190))]);
        assert_eq!(
            backing(&silent, &silent.songs[0]).calm,
            ["not heard in this song"]
        );
        let unknown = day(&[("Own", None), ("A", None)]);
        assert_eq!(
            backing(&unknown, &unknown.songs[0]).calm,
            ["no loudness of them is known that day"]
        );
        let alone = day(&[("Own", Some(-190)), ("Own", Some(-200)), ("A", None)]);
        assert_eq!(
            backing(&alone, &alone.songs[0]).calm,
            ["no other song that day to compare them with"]
        );
    }

    /// The faders' card of these strips, the file 100 s long.
    fn stood(strips: &[(&str, f64)], lines: &[Value]) -> Card {
        let looks = vec![None; strips.len()];
        faders(&history(strips, lines), &looks, 100_000)
    }

    const NONE: [&str; 1] = ["all at 0: the automation alone"];

    #[test]
    fn a_fader_away_from_0_db_for_most_of_the_song_is_named_the_furthest_first() {
        let card = stood(
            &[
                ("VOX 1", 0.85),
                ("VOX 2", volume_of(-8.0)),
                ("BACKING", volume_of(3.0)),
                ("PAD", 0.0),
                ("NEAR", volume_of(-0.4)),
            ],
            &[],
        );
        assert_eq!(off(&card), ["PAD −∞", "VOX 2 −8 dB", "BACKING +3 dB"]);
        assert_eq!(card.calm, ["the rest at 0: the automation alone"]);
        assert_eq!(stood(&[("VOX 1", 0.85)], &[]).calm, NONE);
        // Half a dB is away.
        assert_eq!(off(&stood(&[("VOX", 0.8375)], &[])), ["VOX −1 dB"]);
    }

    #[test]
    fn most_of_the_song_is_more_than_half_of_it() {
        let down = |t: u64| {
            let line = volume(t, 0, volume_of(-8.0), "page 1");
            off(&stood(&[("VOX", 0.85)], &[line]))
        };
        assert!(down(50_000).is_empty());
        assert_eq!(down(49_999), ["VOX −8 dB"]);
        // It says where it stood longest, not where it ended.
        let lines = [
            volume(10_000, 0, volume_of(-4.0), "page 1"),
            volume(80_000, 0, volume_of(-12.0), "page 1"),
        ];
        assert_eq!(off(&stood(&[("VOX", 0.85)], &lines)), ["VOX −4 dB"]);
    }

    #[test]
    fn only_the_open_time_while_the_set_plays_counts() {
        let mute = |t: u64, on: bool| json!({"t": t, "c": [{"strip": 0, "p": "mute", "v": on, "by": "live"}]});
        // Muted while it was down.
        let muted = [
            volume(10_000, 0, volume_of(-8.0), "page 1"),
            mute(12_000, true),
        ];
        assert!(off(&stood(&[("VOX", 0.85)], &muted)).is_empty());
        // Down only after the set stopped.
        let stop = json!({"t": 20_000, "marks": [{"t": 20_000, "beat": 104.0, "tempo": 120.0,
            "playing": false}]});
        let after = [stop, volume(20_001, 0, volume_of(-8.0), "page 1")];
        assert!(off(&stood(&[("VOX", 0.85)], &after)).is_empty());
        // Down while it stood still, and up when it went on.
        let mark = |t: u64, playing: bool| {
            json!({"t": t, "marks": [{"t": t, "beat": 64.0,
            "tempo": 120.0, "playing": playing}]})
        };
        let pause = [
            mark(5_000, true),
            mark(10_000, false),
            mark(11_000, false),
            volume(11_500, 0, volume_of(-8.0), "page 1"),
            volume(79_000, 0, 0.85, "page 1"),
            mark(80_000, true),
        ];
        assert!(off(&stood(&[("VOX", 0.85)], &pause)).is_empty());
        let mut never = history(&[("VOX", volume_of(-8.0))], &[]);
        for mark in &mut never.marks {
            mark.playing = false;
        }
        let card = faders(&never, &[None], 100_000);
        assert_eq!(off(&card), ["VOX −8 dB"], "nothing known: the whole file");
        // It began to play as the file ended.
        never.marks.push(ReviewMark {
            t: 100_000,
            beat: Some(64.0),
            tempo: Some(120.0),
            playing: true,
            jump: false,
        });
        assert_eq!(off(&faders(&never, &[None], 100_000)), ["VOX −8 dB"]);
    }

    #[test]
    fn what_the_automation_or_a_rule_moved_is_not_the_engineers() {
        let at = |by: &str| {
            let line = volume(1_000, 0, volume_of(-8.0), by);
            off(&stood(&[("VOX", 0.85)], &[line]))
        };
        assert!(at("live").is_empty());
        // A Live that was away for a while moved nothing.
        let gone =
            json!({"t": 40_000, "c": [{"strip": 0, "p": "volume", "v": null, "by": "live"}]});
        let away = [gone, volume(42_000, 0, volume_of(-8.0), "live")];
        let stands = stood(&[("VOX", volume_of(-8.0))], &away);
        assert_eq!(off(&stands), ["VOX −8 dB"]);
        assert!(at("rule:reverb").is_empty());
        assert_eq!(at("page 1"), ["VOX −8 dB"]);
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
        let stands = |look: &ReviewLook, db: f64, lines: &[Value]| {
            let history = history(&[("X", volume_of(db))], lines);
            faders(&history, &[Some(look)], 100_000)
        };
        let one = |look: &ReviewLook, lines: &[Value]| off(&stands(look, -6.0, lines));
        assert!(one(&look(Some(-6.0), false), &[]).is_empty());
        assert_eq!(one(&look(Some(-3.0), false), &[]), ["X −6 dB"]);
        assert!(one(&look(None, true), &[]).is_empty());
        let hand = [volume(1_000, 0, volume_of(-9.0), "page 1")];
        assert_eq!(one(&look(None, true), &hand), ["X −9 dB"]);
        // In words that are true of them.
        let home = look(Some(-6.0), false);
        let calm = ["all at home: the automation alone"];
        assert_eq!(stands(&home, -6.0, &[]).calm, calm);
        let away = stands(&home, 0.0, &[]);
        assert_eq!(off(&away), ["X 0 dB"]);
        assert_eq!(away.calm, ["the rest at home: the automation alone"]);
        assert_eq!(off(&stands(&home, -0.4, &[])), ["X 0 dB"]);
        assert_eq!(stands(&look(Some(0.0), false), 0.0, &[]).calm, NONE);
        // The furthest from its own home first.
        let two = history(&[("X", volume_of(-8.0)), ("Y", volume_of(-5.0))], &[]);
        let card = faders(&two, &[Some(&home), None], 100_000);
        assert_eq!(off(&card), ["Y −5 dB", "X −8 dB"]);
    }
}
