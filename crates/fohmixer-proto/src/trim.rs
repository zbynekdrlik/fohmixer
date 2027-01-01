//! The input trim (#319, the design on the ticket; the owner's approved
//! mockup `docs/mockups/trim-v1.html`): a mic's verdict against its target
//! loudness, the trim that decides it, and what the hub keeps of both.
//!
//! - **The trim** is a Live Utility (`class_name` [`TRIM_CLASS`]) named
//!   [`TRIM_NAME`]… on the mic's track, before its effects. Its parameter
//!   [`TRIM_PARAM`] times [`DB_PER_UNIT`] is its gain in dB, down to −18 dB
//!   (checked against the saved set on four values); below that Live's scale
//!   bends, so [`tenths_of`] stops there. A page offers whole dB from
//!   [`MIN_TENTHS`] to [`MAX_TENTHS`].
//! - **What a page is told** ([`TrimItem`], `ServerMsg::Trims`): the day's
//!   verdict so far, how far off, the hint, and each trim.
//! - **What is kept for good** ([`KeptLine`], `<data>/trim/`): one
//!   [`MicLine`] per UTC day and mic, and each [`TrimChange`].
//!
//! Every level and gain is in tenths of a dB (or LU).

use serde::{Deserialize, Serialize};

/// The trim device's name begins with this.
pub const TRIM_NAME: &str = "Trim IN";
/// Its class in the LOM (Live's Utility).
pub const TRIM_CLASS: &str = "StereoGain";
/// Its gain parameter's name in the LOM.
pub const TRIM_PARAM: &str = "Output";
/// Why a page's write has no result: Live did not answer in time and does
/// the write once it goes on.
pub const UNANSWERED: &str = "Live has not answered";
/// The gain in dB of the parameter's 1.0.
pub const DB_PER_UNIT: f64 = 35.0;
/// The lowest and the highest trim a page may write.
pub const MIN_TENTHS: i16 = -180;
pub const MAX_TENTHS: i16 = 240;
/// A page's step: 1 dB.
pub const STEP_TENTHS: i16 = 10;
/// From this many dB off the target a mic wants its trim turned.
pub const TURN_DB: i8 = 3;
/// The hint goes once the mic is fewer dB off than this.
pub const CALM_DB: i8 = 2;

/// The gain of a parameter `value` in tenths of a dB (never below
/// [`MIN_TENTHS`], where the scale ends).
pub fn tenths_of(value: f64) -> i16 {
    let tenths = (value * DB_PER_UNIT * 10.0).round();
    tenths.max(f64::from(MIN_TENTHS)) as i16
}

/// The parameter's value of a gain.
pub fn value_of(tenths: i16) -> f64 {
    f64::from(tenths) / 10.0 / DB_PER_UNIT
}

/// Whether a page may write `tenths`: a whole dB in the offered range.
pub fn offered(tenths: i16) -> bool {
    tenths % STEP_TENTHS == 0 && (MIN_TENTHS..=MAX_TENTHS).contains(&tenths)
}

/// A gain's text: one decimal, `+` above 0, a typographic minus under it.
pub fn text(tenths: i16) -> String {
    let sign = match tenths {
        t if t > 0 => "+",
        t if t < 0 => "\u{2212}",
        _ => "",
    };
    let abs = tenths.unsigned_abs();
    format!("{sign}{}.{}", abs / 10, abs % 10)
}

/// What a page wrote last and Live was not opened since: the set still has
/// to be saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unsaved {
    /// The last write (UTC ms).
    pub ms: i64,
    /// The value the set still has; none after a second write: the set may
    /// have been saved between them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old: Option<i16>,
}

/// One trim of a mic (a track with two of them has both, in their order).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrimDevice {
    pub name: String,
    /// Its gain; none until Live told it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenths: Option<i16>,
    /// The value a page wrote last, when the reopened set shows another.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub was: Option<i16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unsaved: Option<Unsaved>,
}

/// One mic as the pages are told of it: its point (instance and track
/// target), its label, its target loudness and the running day's verdict.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrimItem {
    pub instance: String,
    pub target: String,
    pub label: String,
    /// The target in whole LUFS.
    pub goal: i8,
    /// The day's loudness so far; none before enough was sung.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<i16>,
    /// The whole dB missing to the target (`+`: too low).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub off: Option<i8>,
    /// Whether that is worth a turn of the trim: `off` while it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<i8>,
    /// The whole minutes sung under the trim as it is now.
    #[serde(default)]
    pub minutes: u32,
    /// The day's first counted second (UTC ms).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first: Option<i64>,
    #[serde(default)]
    pub trims: Vec<TrimDevice>,
    /// Its trims' last change (UTC ms): kept days read before it do not
    /// know it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed: Option<i64>,
    /// The microphone its track has now ([`card_channel`]); none until Live
    /// told it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<String>,
}

impl TrimItem {
    /// The gain of all its trims together; none while one is unknown or it
    /// has none.
    pub fn sum(&self) -> Option<i16> {
        sum_of(self.trims.iter().map(|t| t.tenths))
    }
}

/// The gain of several trims in a row; none while one is unknown, or of
/// none at all.
pub fn sum_of(trims: impl Iterator<Item = Option<i16>>) -> Option<i16> {
    let all: Vec<i16> = trims.collect::<Option<_>>()?;
    all.into_iter().reduce(i16::saturating_add)
}

/// A song's loudness in a mic's line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SongLevel {
    pub n: u16,
    #[serde(default)]
    pub name: String,
    pub secs: u32,
    pub level: i16,
}

/// The microphone a track has, by the name of its input channel: the sound
/// card's number Live begins it with (`6` of `6 Hand mic`), so a channel that
/// is only renamed stays the same one.
pub fn card_channel(name: &str) -> Option<String> {
    name.split_whitespace().next().map(str::to_string)
}

/// The seconds of a day sung under one trim, into one microphone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    pub first: i64,
    pub last: i64,
    pub secs: u32,
    pub level: i16,
    /// None for too few seconds for a verdict.
    #[serde(default)]
    pub off: Option<i8>,
    /// All the mic's trims together; none when it was not known.
    #[serde(default)]
    pub trim: Option<i16>,
    /// The microphone it was sung into ([`card_channel`]); none when it was
    /// not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<String>,
    #[serde(default)]
    pub songs: Vec<SongLevel>,
}

/// A mic's day as it is kept: the verdict (its last part's that has one),
/// the trim and the microphone it was sung with, and every part.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MicLine {
    /// The UTC day, `YYYY-MM-DD`.
    pub day: String,
    pub instance: String,
    pub target: String,
    pub label: String,
    pub goal: i8,
    pub first: i64,
    pub last: i64,
    pub secs: u32,
    #[serde(default)]
    pub level: Option<i16>,
    #[serde(default)]
    pub off: Option<i8>,
    #[serde(default)]
    pub trim: Option<i16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<String>,
    #[serde(default)]
    pub parts: Vec<Part>,
}

/// Who changed a trim.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeBy {
    /// A page, through the warning.
    Page,
    /// Somebody in Live.
    Live,
    /// The set, when it was opened again.
    Set,
}

/// One change of a trim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrimChange {
    pub ms: i64,
    pub instance: String,
    pub label: String,
    pub device: String,
    pub old: i16,
    pub new: i16,
    pub by: ChangeBy,
}

/// A line of the kept day files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum KeptLine {
    Mic(MicLine),
    Change(TrimChange),
}

/// `GET /api/trim/days`: the mics' lines of the newest days that have some,
/// newest first, and every trim change since the oldest of them, oldest
/// first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrimDays {
    #[serde(default)]
    pub lines: Vec<MicLine>,
    #[serde(default)]
    pub changes: Vec<TrimChange>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_microphone_is_told_by_the_sound_cards_number_alone() {
        assert_eq!(card_channel("6 Hand mic").as_deref(), Some("6"));
        assert_eq!(card_channel("6 Renamed").as_deref(), Some("6"));
        assert_eq!(card_channel("17").as_deref(), Some("17"));
        assert_eq!(card_channel(""), None);
    }

    #[test]
    fn the_scale_is_the_one_checked_on_the_saved_set() {
        // Four values read from the set and what Live shows for them.
        for (value, tenths) in [
            (0.0, 0),
            (-0.114_285_71, -40),
            (0.2, 70),
            (-0.514_285_7, -180),
        ] {
            assert_eq!(tenths_of(value), tenths, "{value}");
            assert!((value_of(tenths) - value).abs() < 1e-6, "{tenths}");
        }
        assert_eq!(tenths_of(1.0), 350);
        assert_eq!(tenths_of(-0.6), -180, "the scale ends at -18 dB");
        for tenths in (MIN_TENTHS..=MAX_TENTHS).step_by(10) {
            assert_eq!(tenths_of(value_of(tenths)), tenths);
        }
    }

    #[test]
    fn a_page_writes_whole_db_from_minus_18_to_plus_24() {
        assert!(offered(-180) && offered(240) && offered(0) && offered(-40));
        assert!(!offered(-190) && !offered(250), "out of range");
        assert!(!offered(-45) && !offered(1), "no whole dB");
    }

    #[test]
    fn a_gain_reads_with_its_sign_and_one_decimal() {
        assert_eq!(text(-40), "\u{2212}4.0");
        assert_eq!(text(0), "0.0");
        assert_eq!(text(85), "+8.5");
        assert_eq!(text(-3), "\u{2212}0.3");
    }

    #[test]
    fn a_mics_trims_add_up_and_one_unknown_makes_the_sum_unknown() {
        assert_eq!(sum_of([].into_iter()), None);
        assert_eq!(sum_of([Some(-40)].into_iter()), Some(-40));
        assert_eq!(sum_of([Some(-40), Some(15)].into_iter()), Some(-25));
        assert_eq!(sum_of([Some(-40), None].into_iter()), None);
        let trim = |tenths| TrimDevice {
            name: "Trim IN".into(),
            tenths,
            was: None,
            unsaved: None,
        };
        let mut item = TrimItem::default();
        assert_eq!(item.sum(), None);
        item.trims = vec![trim(Some(10)), trim(Some(20))];
        assert_eq!(item.sum(), Some(30));
    }

    #[test]
    fn a_kept_line_reads_back_and_an_unknown_trim_is_written_as_none() {
        let line = KeptLine::Mic(MicLine {
            day: "2026-12-20".into(),
            instance: "band".into(),
            target: "live_set tracks 3".into(),
            label: "Vox 1".into(),
            goal: -25,
            first: 1000,
            last: 9000,
            secs: 300,
            level: Some(-293),
            off: Some(4),
            trim: None,
            input: Some("6".into()),
            parts: Vec::new(),
        });
        let text = serde_json::to_string(&line).unwrap();
        assert!(
            text.starts_with(r#"{"kind":"mic","day":"2026-12-20""#),
            "{text}"
        );
        assert!(text.contains(r#""trim":null"#), "{text}");
        assert_eq!(serde_json::from_str::<KeptLine>(&text).unwrap(), line);
        let change = KeptLine::Change(TrimChange {
            ms: 5,
            instance: "band".into(),
            label: "Vox 1".into(),
            device: "Trim IN 1".into(),
            old: -40,
            new: 0,
            by: ChangeBy::Page,
        });
        let text = serde_json::to_string(&change).unwrap();
        assert!(text.contains(r#""kind":"change""#) && text.contains(r#""by":"page""#));
        assert_eq!(serde_json::from_str::<KeptLine>(&text).unwrap(), change);
    }
}
