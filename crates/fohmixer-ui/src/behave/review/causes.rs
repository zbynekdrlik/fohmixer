//! What else made the mix what it was, in at most two sentences under the
//! engineer's changes (#344): microphones that came in off their target that
//! day and backing tracks unlike those of the day's other songs. What was as
//! it should be, or was not measured, is no news and says nothing.

use fohmixer_proto::lufs::median;
use fohmixer_proto::review::reads::{ReviewMic, ReviewSongs, ReviewTake};
use fohmixer_proto::trim::TURN_DB;

use super::changed::CHANGED_TENTHS;

/// The microphones off their target that day, of those labelled in `heard`.
pub fn mics(mics: &[ReviewMic], heard: &[&str]) -> Option<String> {
    let off = |word: &str, side: i8| {
        let off: Vec<(&str, i8)> = mics
            .iter()
            .filter(|mic| heard.contains(&mic.label.as_str()))
            .filter_map(|mic| Some((mic.label.as_str(), mic.off?.saturating_mul(side))))
            .filter(|(_, off)| *off >= TURN_DB)
            .collect();
        let least = off.iter().map(|(_, off)| *off).min()?;
        let most = off.iter().map(|(_, off)| *off).max()?;
        let dbs = if least == most {
            most.to_string()
        } else {
            format!("{least} to {most}")
        };
        let labels: Vec<&str> = off.iter().map(|(label, _)| *label).collect();
        Some((and(&labels), labels.len(), format!("{dbs} dB too {word}")))
    };
    let (quiet, loud) = (off("quiet", 1), off("loud", -1));
    let (first, second) = match (quiet, loud) {
        (Some(quiet), loud) => (quiet, loud),
        (None, loud) => (loud?, None),
    };
    let (labels, count, how) = first;
    let what = if count == 1 {
        "The microphone"
    } else {
        "Microphones"
    };
    let second = second.map_or_else(String::new, |(labels, _, how)| format!(", {labels} {how}"));
    Some(format!(
        "{what} of {labels} came in {how} that day{second}."
    ))
}

/// `VOX 1, VOX 2 and VOX 3`.
fn and(labels: &[&str]) -> String {
    match labels {
        [all @ .., last] if !all.is_empty() => format!("{} and {last}", all.join(", ")),
        _ => labels.concat(),
    }
}

/// The backing tracks of `take` against the day's other songs, before their
/// fader.
pub fn backing(day: &ReviewSongs, take: &ReviewTake) -> Option<String> {
    let others: Vec<i16> = day
        .songs
        .iter()
        .filter(|other| !other.song.same(&take.song))
        .filter_map(|other| other.backing)
        .collect();
    let more = i32::from(take.backing?) - i32::from(median(&others)?);
    if more.abs() < CHANGED_TENTHS {
        return None;
    }
    let db = (f64::from(more) / 10.0).round().abs();
    let word = if more.is_positive() {
        "louder"
    } else {
        "quieter"
    };
    Some(format!(
        "The backing tracks came in {db} dB {word} than in the other songs."
    ))
}

#[cfg(test)]
mod tests {
    use fohmixer_proto::review::ReviewSong;
    use fohmixer_proto::review::reads::DayPart;

    use super::*;

    fn mic(label: &str, off: Option<i8>) -> ReviewMic {
        ReviewMic {
            label: label.into(),
            off,
        }
    }

    #[test]
    fn microphones_three_db_from_their_target_are_named() {
        let heard = ["VOX 1", "VOX 2", "VOX 3", "VOX 4", "VOX 5"];
        let of = |offs: [Option<i8>; 5]| {
            let day: Vec<ReviewMic> = heard.iter().zip(offs).map(|(l, off)| mic(l, off)).collect();
            mics(&day, &heard)
        };
        let calm = [Some(2), Some(-2), Some(0), None, Some(1)];
        assert_eq!(of(calm), None);
        let one = "The microphone of VOX 2 came in 3 dB too quiet that day.";
        assert_eq!(of([Some(2), Some(3), None, None, None]).unwrap(), one);
        let two = "Microphones of VOX 1 and VOX 3 came in 4 dB too quiet that day.";
        assert_eq!(of([Some(4), None, Some(4), None, None]).unwrap(), two);
        let both = "Microphones of VOX 1, VOX 2 and VOX 3 came in 3 to 9 dB too quiet that day, \
                    VOX 4 and VOX 5 3 to 5 dB too loud.";
        let offs = [Some(3), Some(9), Some(4), Some(-3), Some(-5)];
        assert_eq!(of(offs).unwrap(), both);
        let loud = "The microphone of VOX 5 came in 6 dB too loud that day.";
        assert_eq!(of([None, None, None, None, Some(-6)]).unwrap(), loud);
        // A mic nobody hears on the recording.
        assert_eq!(mics(&[mic("HAND", Some(9))], &heard), None);
        assert_eq!(mics(&[], &heard), None);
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
        let louder = "The backing tracks came in 3 dB louder than in the other songs.";
        assert_eq!(of(Some(-175), &others).as_deref(), Some(louder));
        let quieter = "The backing tracks came in 2 dB quieter than in the other songs.";
        assert_eq!(of(Some(-220), &others).as_deref(), Some(quieter));
        assert_eq!(of(Some(-219), &others), None);
        assert_eq!(of(Some(-181), &others), None);
        // Nobody can compare them.
        assert_eq!(of(None, &others), None);
        assert_eq!(of(Some(-190), &[("A", None), ("Own", Some(0))]), None);
    }
}
