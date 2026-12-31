//! HALL, how loud it is where the tablet lies (#366): what the page makes of
//! the tablet's own microphone. The curve of the ear (A) as the browser's
//! filters take it, the level out of what they give, the words of the key and
//! what the recorder keeps: numbers only, never sound. `crate::hall` carries
//! it out, `components/hall.rs` draws the key. Pure.

use std::f64::consts::PI;

use fohmixer_proto::roles::MBC_INSTANCE;
use serde_json::{Value, json};

pub const LABEL: &str = "HALL";

/// The samples the browser keeps for a read (the most an analyser holds):
/// 0.68 s at 48 kHz, more than [`READ_MS`], so every sample is heard.
pub const KEPT: u32 = 32_768;

/// How often they are read.
pub const READ_MS: u32 = 500;

/// The key shows the mean of the last ten seconds.
const SHOWN_S: f64 = 10.0;

/// So many reads one after the other with nothing new (two seconds): the
/// browser's audio stands, and what was heard before is no level any more.
/// Fewer are only two reads that came close together.
const STANDS: u32 = 4;

/// The corner frequencies of the A curve (IEC 61672-1), Hz.
const CORNERS: [f64; 4] = [20.598_997, 107.652_65, 737.862_23, 12_194.217];

/// A filter of the second order as `IIRFilterNode` takes it: `b` its
/// feedforward, `a` its feedback, `a[0]` 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Part {
    pub b: [f64; 3],
    pub a: [f64; 3],
}

/// The part with its two poles at `low` and `high` Hz, by the bilinear
/// transform at `rate`: what is over them goes through, or what is under.
/// Its gain is whatever comes of it: [`a_curve`] sets the three parts' at once.
fn part(low: f64, high: f64, over: bool, rate: f64) -> Part {
    let k = 2.0 * rate;
    let (p, q) = (2.0 * PI * low, 2.0 * PI * high);
    let whole = (k + p) * (k + q);
    let middle = if over { -2.0 } else { 2.0 };
    Part {
        b: [1.0, middle, 1.0],
        a: [
            1.0,
            ((k + p) * (q - k) + (k + q) * (p - k)) / whole,
            (k - p) * (k - q) / whole,
        ],
    }
}

/// How much `part` lets through at `hz`.
fn through(part: &Part, hz: f64, rate: f64) -> f64 {
    let turn = 2.0 * PI * hz / rate;
    let size = |c: &[f64; 3]| {
        let re = c[0] + c[1] * turn.cos() + c[2] * (2.0 * turn).cos();
        let im = c[1] * turn.sin() + c[2] * (2.0 * turn).sin();
        re.hypot(im)
    };
    size(&part.b) / size(&part.a)
}

/// The A curve at `rate`, three filters one after the other: 0 dB at 1 kHz.
pub fn a_curve(rate: f64) -> [Part; 3] {
    let [lowest, low, high, highest] = CORNERS;
    let mut parts = [
        part(lowest, lowest, true, rate),
        part(low, high, true, rate),
        part(highest, highest, false, rate),
    ];
    let at_1k: f64 = parts.iter().map(|p| through(p, 1000.0, rate)).product();
    for b in &mut parts[2].b {
        *b /= at_1k;
    }
    parts
}

/// How many of the kept samples are new, when the browser's audio clock went
/// from `before` to `now` seconds: none while its audio stands (a hidden
/// page), so an old piece is never measured twice.
fn fresh(before: f64, now: f64, rate: f64) -> usize {
    ((now - before) * rate).round().clamp(0.0, f64::from(KEPT)) as usize
}

/// The mean power of `samples`; none of nothing.
fn power(samples: &[f32]) -> Option<f64> {
    let sum: f64 = samples.iter().map(|s| f64::from(*s).powi(2)).sum();
    (!samples.is_empty()).then(|| sum / samples.len() as f64)
}

/// `power` in dB of the microphone's full scale; none in digital silence.
fn db(power: f64) -> Option<f64> {
    Some(10.0 * power.log10()).filter(|db| db.is_finite())
}

/// A read: its power and how long it was, seconds.
type Read = (f64, f64);

/// The mean of `reads`, dB, each counted by its length.
fn mean(reads: &[Read]) -> Option<f64> {
    let (energy, long) = reads
        .iter()
        .fold((0.0, 0.0), |(e, l), (power, s)| (e + power * s, l + s));
    db(energy / long)
}

/// What came of the microphone.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Level {
    /// The last [`SHOWN_S`] for the key.
    shown: Vec<Read>,
    /// Since the last [`Level::told`].
    untold: Vec<Read>,
    /// The reads with nothing new since the last that had some.
    empty: u32,
}

/// Ten seconds of it for the recorder, dB.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Told {
    pub mean: f64,
    /// The loudest read (half a second).
    pub most: f64,
}

impl Level {
    /// Takes what is new in `kept`, the browser's last samples, when its audio
    /// clock went from `before` to `now` seconds.
    pub fn read(&mut self, kept: &[f32], before: f64, now: f64, rate: f64) {
        let new = &kept[kept.len().saturating_sub(fresh(before, now, rate))..];
        if let Some(power) = power(new) {
            self.empty = 0;
            self.heard(power, new.len() as f64 / rate);
        } else {
            self.empty += 1;
            if self.empty == STANDS {
                *self = Self::default();
            }
        }
    }

    /// A read of `seconds` with the mean power `power`.
    fn heard(&mut self, power: f64, seconds: f64) {
        self.shown.push((power, seconds));
        // A read goes once those after it are ten seconds by themselves.
        let mut after = length(&self.shown);
        self.shown.retain(|(_, long)| {
            after -= long;
            after < SHOWN_S
        });
        self.untold.push((power, seconds));
    }

    /// The mean of the last ten seconds, dB.
    pub fn mean(&self) -> Option<f64> {
        mean(&self.shown)
    }

    /// What the recorder has not got yet, once it is ten seconds.
    pub fn told(&mut self) -> Option<Told> {
        if length(&self.untold) < SHOWN_S {
            return None;
        }
        let reads = std::mem::take(&mut self.untold);
        let most = reads.iter().map(|(power, _)| *power).fold(0.0, f64::max);
        Some(Told {
            mean: mean(&reads)?,
            most: db(most)?,
        })
    }
}

/// How long `reads` are together, seconds.
fn length(reads: &[Read]) -> f64 {
    reads.iter().map(|(_, seconds)| seconds).sum()
}

/// How the microphone stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mic {
    #[default]
    Off,
    Starting,
    On,
    /// Another one has it (a call, another page, iemmixer's talkback).
    Taken,
    /// Nobody allowed it.
    Blocked,
    /// The page did not come by https: the browser gives it no microphone.
    Insecure,
    /// It did not come on for another reason.
    Failed,
}

impl Mic {
    /// The key's `data-state`, and the recorder's word.
    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Starting => "starting",
            Self::On => "on",
            Self::Taken => "taken",
            Self::Blocked => "blocked",
            Self::Insecure => "insecure",
            Self::Failed => "failed",
        }
    }

    /// Whether a tap switches it off; else it switches it on, and takes back
    /// a microphone that another one took.
    pub fn is_on(self) -> bool {
        matches!(self, Self::Starting | Self::On)
    }

    /// Where it goes when a read finds it `taken` by another one, or not.
    pub fn found(self, taken: bool) -> Option<Self> {
        match (self, taken) {
            (Self::Taken, false) => Some(Self::On),
            (Self::On, true) => Some(Self::Taken),
            _ => None,
        }
    }
}

/// Whether a page is the hall's, by the `lives` its hub told it of: the MBC
/// operator's page has the stream's alone, and stands in another room.
pub fn in_hall<'a>(mut lives: impl Iterator<Item = &'a str>) -> bool {
    lives.any(|live| live != MBC_INSTANCE)
}

/// Why the microphone measures no more, the recorder's word: its track
/// `ended`, it is `muted`, or its echo correction is no longer as it was at the
/// start (`echo`: then and now). iOS has one microphone unit for the whole
/// page, and iemmixer's talkback switches it to a voice's processing without
/// a word to the others.
pub fn gone(ended: bool, muted: bool, echo: (Option<bool>, Option<bool>)) -> Option<&'static str> {
    if ended {
        Some("ended")
    } else if muted {
        Some("muted")
    } else {
        (echo.0 != echo.1).then_some("processed")
    }
}

/// Why the browser gave no microphone, by its error's name.
pub fn refused(error: &str) -> Mic {
    match error {
        "NotAllowedError" => Mic::Blocked,
        "SecurityError" => Mic::Insecure,
        _ => Mic::Failed,
    }
}

/// The key's second line: the level while it measures, else a word.
pub fn says(mic: Mic, mean: Option<f64>) -> String {
    match (mic, mean) {
        (Mic::On, Some(db)) => level_text(db),
        (Mic::On | Mic::Starting, _) => "starting".to_string(),
        (Mic::Off, _) => "off".to_string(),
        (Mic::Taken, _) => "mic taken".to_string(),
        (Mic::Blocked, _) => "mic blocked".to_string(),
        (Mic::Insecure, _) => "needs https".to_string(),
        (Mic::Failed, _) => "no mic".to_string(),
    }
}

/// `db` in whole dB.
fn level_text(db: f64) -> String {
    let whole = db.round();
    let sign = if whole < 0.0 { "−" } else { "" };
    format!("{sign}{:.0} dB", whole.abs())
}

/// The recorder's event that the microphone went to `mic` at `t`; `why` the
/// browser's own words when it refused, `did` what it says it does to the
/// sound (its corrections and rate).
pub fn went(t: f64, mic: Mic, why: Option<&str>, did: &Value) -> Value {
    json!({"ev": "hall", "t": t, "mic": mic.name(), "why": why, "did": did})
}

/// The recorder's event of ten seconds.
pub fn told(t: f64, told: Told) -> Value {
    let tenth = |db: f64| (db * 10.0).round() / 10.0;
    json!({"ev": "hall", "t": t, "db": tenth(told.mean), "most": tenth(told.most)})
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The three parts together at `hz`, dB.
    fn curve(hz: f64, rate: f64) -> f64 {
        let parts = a_curve(rate);
        20.0 * parts
            .iter()
            .map(|p| through(p, hz, rate))
            .product::<f64>()
            .log10()
    }

    fn near(a: f64, b: f64, by: f64) -> bool {
        (a - b).abs() <= by
    }

    #[test]
    fn the_curve_is_the_standards() {
        // IEC 61672-1, table 3.
        for rate in [44_100.0, 48_000.0] {
            for (hz, db) in [
                (31.5, -39.4),
                (63.0, -26.2),
                (125.0, -16.1),
                (250.0, -8.6),
                (500.0, -3.2),
                (1000.0, 0.0),
                (2000.0, 1.2),
                (4000.0, 1.0),
            ] {
                let got = curve(hz, rate);
                assert!(near(got, db, 0.2), "{hz} Hz at {rate}: {got}");
            }
        }
    }

    #[test]
    fn the_filters_run_as_the_curve_says() {
        // The browser's own sum, over a second of a tone.
        let rate = 48_000.0;
        for (hz, db) in [(100.0, -19.1), (1000.0, 0.0), (4000.0, 1.0)] {
            let mut wave: Vec<f64> = (0..48_000)
                .map(|i| (2.0 * PI * hz * f64::from(i) / rate).sin())
                .collect();
            for Part { b, a } in a_curve(rate) {
                let (mut x, mut y) = ([0.0; 2], [0.0; 2]);
                for s in &mut wave {
                    let out = b[0] * *s + b[1] * x[0] + b[2] * x[1] - a[1] * y[0] - a[2] * y[1];
                    x = [*s, x[0]];
                    y = [out, y[0]];
                    *s = out;
                }
            }
            let tail: Vec<f32> = wave[24_000..].iter().map(|s| *s as f32).collect();
            // A sine's power is half its peak's: -3 dB.
            let got = 10.0 * power(&tail).unwrap().log10() + 3.01;
            assert!(near(got, db, 0.1), "{hz} Hz: {got}");
        }
    }

    #[test]
    fn only_new_samples_are_read() {
        assert_eq!(fresh(2.0, 2.5, 48_000.0), 24_000);
        assert_eq!(fresh(2.0, 2.0, 48_000.0), 0);
        assert_eq!(fresh(2.0, 1.0, 48_000.0), 0);
        assert_eq!(fresh(2.0, 60.0, 48_000.0), 32_768);
        // Two reads lie nearer than the browser forgets.
        assert!(f64::from(READ_MS) / 1000.0 * 48_000.0 < f64::from(KEPT));
    }

    #[test]
    fn a_read_takes_the_new_end_of_the_kept() {
        let mut level = Level::default();
        let kept = [1.0, 1.0, 0.5, -0.5];
        level.read(&kept, 7.0, 7.0, 4.0);
        assert!(level.untold.is_empty());
        level.read(&kept, 7.0, 7.5, 4.0);
        assert_eq!(level.untold, [(0.25, 0.5)]);
        // More than is kept: all of it, for as long as it is.
        level.read(&kept, 7.5, 9.5, 4.0);
        assert_eq!(level.untold[1], (0.625, 1.0));
    }

    #[test]
    fn a_level_goes_when_the_browsers_audio_stands() {
        let mut level = Level::default();
        let kept = [0.1; 4];
        level.read(&kept, 0.0, 0.5, 4.0);
        let heard = level.mean();
        assert!(heard.is_some());
        // Three reads with nothing new, then sound: all is kept.
        for _ in 0..3 {
            level.read(&kept, 0.5, 0.5, 4.0);
            assert_eq!(level.mean(), heard);
        }
        level.read(&kept, 0.5, 1.0, 4.0);
        assert_eq!(level.shown.len(), 2);
        for _ in 0..3 {
            level.read(&kept, 1.0, 1.0, 4.0);
            assert_eq!(level.shown.len(), 2);
        }
        level.read(&kept, 1.0, 1.0, 4.0);
        assert_eq!(level, Level::default());
    }

    #[test]
    fn the_mbc_operators_page_is_not_in_the_hall() {
        assert!(!in_hall([].into_iter()));
        assert!(!in_hall(["mbc"].into_iter()));
        assert!(in_hall(["band"].into_iter()));
        assert!(in_hall(["band", "master", "mbc"].into_iter()));
    }

    #[test]
    fn a_microphone_is_gone_in_three_ways() {
        let plain = (Some(false), Some(false));
        assert_eq!(gone(false, false, plain), None);
        assert_eq!(gone(true, true, plain), Some("ended"));
        assert_eq!(gone(false, true, plain), Some("muted"));
        let turned = (Some(false), Some(true));
        assert_eq!(gone(false, false, turned), Some("processed"));
        // A browser that never obeyed is measured as it is.
        assert_eq!(gone(false, false, (Some(true), Some(true))), None);
        assert_eq!(gone(false, false, (None, None)), None);
    }

    #[test]
    fn a_microphone_that_goes_and_comes_back_is_told_once() {
        assert_eq!(Mic::On.found(true), Some(Mic::Taken));
        assert_eq!(Mic::Taken.found(true), None);
        assert_eq!(Mic::Taken.found(false), Some(Mic::On));
        assert_eq!(Mic::On.found(false), None);
        assert_eq!(Mic::Off.found(true), None);
    }

    #[test]
    fn a_power_is_the_mean_square() {
        assert_eq!(power(&[]), None);
        assert_eq!(power(&[0.5, -0.5]), Some(0.25));
        assert_eq!(power(&[1.0, 0.0]), Some(0.5));
        assert_eq!(db(0.0), None);
        assert_eq!(db(0.01), Some(-20.0));
    }

    #[test]
    fn the_key_shows_the_last_ten_seconds() {
        let mut level = Level::default();
        assert_eq!(level.mean(), None);
        for _ in 0..20 {
            level.heard(0.01, 0.5);
        }
        assert!(near(level.mean().unwrap(), -20.0, 1e-9));
        // Half of them ten times louder: the mean of the powers.
        for _ in 0..10 {
            level.heard(0.1, 0.5);
        }
        assert!(near(level.mean().unwrap(), 10.0 * 0.055_f64.log10(), 1e-9));
        for _ in 0..10 {
            level.heard(0.1, 0.5);
        }
        assert!(near(level.mean().unwrap(), -10.0, 1e-9));
        assert_eq!(level.shown.len(), 20);
    }

    #[test]
    fn a_longer_read_counts_for_longer() {
        let mut level = Level::default();
        level.heard(0.1, 0.25);
        level.heard(0.01, 0.75);
        assert!(near(level.mean().unwrap(), 10.0 * 0.0325_f64.log10(), 1e-9));
    }

    #[test]
    fn the_recorder_gets_ten_seconds_at_a_time() {
        let mut level = Level::default();
        for _ in 0..19 {
            level.heard(0.01, 0.5);
            assert_eq!(level.told(), None);
        }
        level.heard(0.1, 0.5);
        let ten = level.told().unwrap();
        assert!(near(ten.mean, 10.0 * 0.0145_f64.log10(), 1e-9));
        assert!(near(ten.most, -10.0, 1e-9));
        assert_eq!(level.told(), None);
        assert_eq!(
            told(5.0, ten),
            json!({"ev": "hall", "t": 5.0, "db": -18.4, "most": -10.0})
        );
        // Digital silence is no level; it is told as nothing.
        for _ in 0..20 {
            level.heard(0.0, 0.5);
        }
        assert_eq!(level.told(), None);
        assert!(level.untold.is_empty());
    }

    #[test]
    fn the_key_says_a_level_or_why_there_is_none() {
        assert_eq!(says(Mic::On, Some(-37.6)), "\u{2212}38 dB");
        assert_eq!(says(Mic::On, Some(-0.4)), "0 dB");
        assert_eq!(says(Mic::On, Some(84.5)), "85 dB");
        assert_eq!(says(Mic::On, None), "starting");
        for (mic, name, on, word) in [
            (Mic::Off, "off", false, "off"),
            (Mic::Starting, "starting", true, "starting"),
            (Mic::Taken, "taken", false, "mic taken"),
            (Mic::Blocked, "blocked", false, "mic blocked"),
            (Mic::Insecure, "insecure", false, "needs https"),
            (Mic::Failed, "failed", false, "no mic"),
        ] {
            assert_eq!(
                (mic.name(), mic.is_on(), says(mic, Some(-20.0))),
                (name, on, word.to_string())
            );
        }
        assert_eq!((Mic::On.name(), Mic::On.is_on()), ("on", true));
    }

    #[test]
    fn a_refusal_says_whose_it_is() {
        assert_eq!(refused("NotAllowedError"), Mic::Blocked);
        assert_eq!(refused("SecurityError"), Mic::Insecure);
        assert_eq!(refused("NotFoundError"), Mic::Failed);
        assert_eq!(
            went(7.0, Mic::Blocked, Some("denied"), &Value::Null),
            json!({"ev": "hall", "t": 7.0, "mic": "blocked", "why": "denied", "did": null})
        );
    }
}
