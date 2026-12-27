use super::*;
use HappeningKind::{Music, None as Neither, Speech};

/// The kinds one after the other and the second each began, of `(speech,
/// music)` told every 100 ms for so many seconds each.
fn told(parts: &[(bool, bool, u64)]) -> Vec<(HappeningKind, f64)> {
    let mut rule = Rule::default();
    let mut told = vec![(Neither, 0.0)];
    let mut now = 0;
    for &(speech, music, seconds) in parts {
        for _ in 0..seconds * 10 {
            let kind = rule.step(speech, music, now);
            if told.last().is_some_and(|(last, _)| *last != kind) {
                told.push((kind, now as f64 / 1000.0));
            }
            now += 100;
        }
    }
    told
}

/// A service as the loudness history kept it: `s` somebody speaks, `m` the
/// band sounds, `-` neither, each with its seconds.
fn service(text: &str) -> Vec<(bool, bool, u64)> {
    text.split_whitespace()
        .map(|part| {
            let digits = part.trim_start_matches(['s', 'm', '-']);
            let what = &part[..part.len() - digits.len()];
            (
                what.contains('s'),
                what.contains('m'),
                digits.parse().unwrap(),
            )
        })
        .collect()
}

/// 13.12.2026, 10:00 to 12:20.
const SERVICE_13: &str = "m1 -1 m708 -1 m345 -14 s298 -10 s9 -3 s598 -2 s61 -1 s17 -1 s95 -1 s189 \
    -1 s351 -40 s700 -1 s51 -2 s624 -3 s744 -1 s27 -2 s126 -4 s84 -1 s299 -2 s219 -1 s38 -5 s169 \
    -2 s29 -2 s102 -1 s2 -4 s711 -1 s219 -6 s16 -1 s34 -1 s2 -9 s78 -4 s233 -3 s651 -6 s9 -2 s82 \
    -2 s95 -3 s14 -226";
/// 20.12.2026, 10:00 to 12:00.
const SERVICE_20: &str = "-4 m66 -4 m198 -6 m475 -2 m255 -2 m182 sm1 s956 -4 s3 -1 s141 -1 s192 \
    -1 s242 -1 s321 -3 s94 -2 s10 -1 s958 -3 s138 -2 s738 -1 s4 -1 s53 -1 s52 -1 s449 -1 s299 -2 \
    s51 -3 s4 -2 s339 -3 s500 -1 s12 -1 s13 -1 s119 -1 s15 -6 s115 -2 s10 -131";

#[test]
fn a_service_is_music_and_then_speech() {
    let kinds: Vec<_> = told(&service(SERVICE_20)).into_iter().collect();
    assert_eq!(kinds.len(), 4, "{kinds:?}");
    assert_eq!(kinds[1], (Music, 4.0));
    // Three seconds into the sermon, which began as the band ended.
    assert_eq!(kinds[2], (Speech, 1197.0));
    assert_eq!(kinds[3].0, Neither);
}

#[test]
fn only_long_pauses_of_a_sermon_are_told() {
    let kinds = told(&service(SERVICE_13));
    let speeches = kinds.iter().filter(|(kind, _)| *kind == Speech).count();
    let musics = kinds.iter().filter(|(kind, _)| *kind == Music).count();
    // The 14 s before the first word and the pauses of 10, 40 and 9 s, each
    // told once it is 8 s long, and the end.
    assert_eq!((musics, speeches, kinds.len()), (1, 4, 11), "{kinds:?}");
}

#[test]
fn a_sound_counts_from_its_limit_on() {
    assert!(sounds(Some(-450)));
    assert!(!sounds(Some(-451)));
    assert!(!sounds(None));
    assert_eq!((SOUNDS_FROM, OVER_BAND_MS, PAUSE_MS), (-450, 3000, 8000));
}

#[test]
fn nothing_goes_on_until_something_sounds() {
    assert_eq!(told(&[(false, false, 30)]), [(Neither, 0.0)]);
    assert_eq!(told(&[(true, false, 1)]), [(Neither, 0.0), (Speech, 0.0)]);
    assert_eq!(told(&[(false, true, 1)]), [(Neither, 0.0), (Music, 0.0)]);
}

#[test]
fn a_pause_ends_what_goes_on_after_8_seconds() {
    assert_eq!(
        told(&[(true, false, 2), (false, false, 7), (true, false, 1)]),
        [(Neither, 0.0), (Speech, 0.0)]
    );
    assert_eq!(
        told(&[(true, false, 2), (false, false, 30)]),
        // The last sound was at 1.9 s.
        [(Neither, 0.0), (Speech, 0.0), (Neither, 9.9)]
    );
    assert_eq!(
        told(&[(false, true, 2), (false, false, 30)]),
        [(Neither, 0.0), (Music, 0.0), (Neither, 9.9)]
    );
}

#[test]
fn speaking_over_the_band_counts_after_3_seconds() {
    let words = [(false, true, 10), (true, true, 3), (false, true, 10)];
    assert_eq!(told(&words), [(Neither, 0.0), (Music, 0.0)]);
    assert_eq!(
        told(&[(false, true, 10), (true, true, 10), (false, true, 10)]),
        [(Neither, 0.0), (Music, 0.0), (Speech, 13.0), (Music, 22.9)]
    );
}

#[test]
fn a_breath_starts_the_3_seconds_again() {
    let words = [
        (false, true, 10),
        (true, true, 2),
        (false, true, 1),
        (true, true, 2),
        (false, true, 10),
    ];
    assert_eq!(told(&words), [(Neither, 0.0), (Music, 0.0)]);
}

#[test]
fn somebody_who_speaks_as_the_band_ends_is_told_after_3_seconds() {
    assert_eq!(
        told(&[(false, true, 10), (true, false, 5)]),
        [(Neither, 0.0), (Music, 0.0), (Speech, 13.0)]
    );
    // Once the band is long gone it is told at once.
    assert_eq!(
        told(&[(false, true, 10), (false, false, 20), (true, false, 5)]),
        [
            (Neither, 0.0),
            (Music, 0.0),
            (Neither, 17.9),
            (Speech, 30.0)
        ]
    );
}

#[test]
fn a_song_that_begins_takes_over_from_a_speaker_who_ended() {
    assert_eq!(
        told(&[(true, false, 10), (false, true, 10)]),
        // 3 s after the last word, at 9.9 s.
        [(Neither, 0.0), (Speech, 0.0), (Music, 12.9)]
    );
}
