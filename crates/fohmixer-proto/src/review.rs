//! The recording of the band's mix with its faders (#320): the words of its
//! files, which the hub writes (`review.rs` of the hub) and a page reads,
//! and `/api/status` `review`.
//!
//! A song is two files of one name in the recording's folder, `<name>.opus`
//! (the sound of one track, before its own fader and mute, Ogg Opus) and
//! `<name>.jsonl` (the faders' history): its first line is a [`ReviewHead`],
//! every other line a [`ReviewLine`]. Where the set stood at any moment of
//! the file is [`position`] of the [`ReviewMark`]s. `recordings.jsonl` holds a
//! [`Recording`] a line, written when a file ends; a file the hub is writing
//! is not in it yet. Times are ms since the file's start ([`ReviewLine::t`])
//! or UTC ms (`started_ms`), places are beats of the arrangement.
//!
//! A hub that went down in the middle leaves a last line cut off: a reader
//! drops a line that does not parse. [`history::History`] is that reader,
//! [`heard`] how loud its sound was in the hall; [`reads`] is what the hub
//! tells the review's page, [`view`] what that page leaves out, [`hall`] the
//! words of playing one in the hall.

use serde::{Deserialize, Serialize};

use crate::layout::StripKind;

pub mod hall;
pub mod heard;
pub mod history;
pub mod reads;
pub mod view;

/// The version of the files' words.
pub const REVIEW_FORMAT: u32 = 1;
/// The index of the recordings.
pub const REVIEW_INDEX: &str = "recordings.jsonl";
/// Who made a change that is none of the hub's own writes: Live's
/// automation, or the mouse.
pub const BY_LIVE: &str = "live";
/// The least [`ReviewLine::rms`]: silence.
pub const REVIEW_SILENT_DB: f64 = -100.0;

/// A song of the song map: its number and title, and where it starts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewSong {
    pub number: u16,
    pub name: String,
    pub start: f64,
}

impl ReviewSong {
    /// Whether `other` is this song (the map read again may place it
    /// elsewhere).
    pub fn same(&self, other: &Self) -> bool {
        self.number == other.number && self.name == other.name
    }

    /// `012 Title`.
    pub fn title(&self) -> String {
        format!("{:03} {}", self.number, self.name)
            .trim_end()
            .to_string()
    }
}

/// A track's fader (Live's own value, 0 to 1) and mute; none: not known.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ReviewState {
    pub volume: Option<f64>,
    pub mute: Option<bool>,
}

/// A strip of the layout: its track by name (none while it is not known),
/// the label the page shows, its kind and its state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewTrack {
    pub instance: String,
    pub track: Option<String>,
    pub label: String,
    pub kind: StripKind,
    #[serde(flatten)]
    pub state: ReviewState,
}

/// A track on the mix's way to the hall, by its name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewWay {
    pub instance: String,
    pub track: String,
    #[serde(flatten)]
    pub state: ReviewState,
}

/// Where the songs' Live set stood at one moment of the file: written at
/// least once a second while it plays, and at every jump, start, stop and
/// change of the tempo. [`position`] reads them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewMark {
    /// Since the file's start, ms.
    pub t: u64,
    /// The arrangement's place, beats; none: not known from here on.
    pub beat: Option<f64>,
    /// bpm; none: not known.
    pub tempo: Option<f64>,
    pub playing: bool,
    /// It did not get here by playing on from the mark before: a jump, a
    /// loop, or the place was not known.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub jump: bool,
}

/// The arrangement's place at `t` ms of a file, from its marks in their
/// order (the head's first): the straight line to the next mark, and before
/// a jump, or after the last one, on at the mark's tempo. None before the
/// first mark and while the place was not known.
pub fn position(marks: &[ReviewMark], t: u64) -> Option<f64> {
    let next = marks.partition_point(|mark| mark.t <= t);
    let mark = marks.get(next.checked_sub(1)?)?;
    let from = mark.beat?;
    if !mark.playing {
        return Some(from);
    }
    let since = (t - mark.t) as f64;
    let to = marks.get(next).filter(|to| !to.jump);
    match to.and_then(|to| Some((to.t, to.beat?))) {
        Some((end, to)) => Some(from + (to - from) * since / (end - mark.t) as f64),
        None => Some(from + since * mark.tempo? / 60_000.0),
    }
}

/// The whole state at the file's start.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewHead {
    /// [`REVIEW_FORMAT`].
    pub v: u32,
    /// The hub's version.
    pub hub: String,
    pub started_ms: u64,
    pub song: ReviewSong,
    /// Where the songs' set stood, at 0 ms.
    pub mark: ReviewMark,
    /// The mix's way to the hall, in its order: only with none of them muted
    /// it is heard there.
    pub path: Vec<ReviewWay>,
    /// The track of `path` the sound is taken on, before that track's own
    /// fader and mute: this one's and all behind it come after the sound.
    pub tap: usize,
    pub strips: Vec<ReviewTrack>,
}

/// Which value of a strip changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewPart {
    Volume,
    Mute,
}

/// Whose value it is: a track of the way or a strip, by its place in the
/// head's list (the strips' last list, [`ReviewLine::strips`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewPlace {
    Path(usize),
    Strip(usize),
}

/// One value that changed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewChange {
    #[serde(flatten)]
    pub at: ReviewPlace,
    pub p: ReviewPart,
    /// A volume's number, a mute's bool; null: no longer known.
    pub v: serde_json::Value,
    /// [`BY_LIVE`], `page <client>`, or the rule of the hub that wrote it
    /// (`rule:reverb`, `rule:scenes`, `rule:stage_aut`).
    pub by: String,
}

/// What a tick found new.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewLine {
    /// Since the file's start, ms.
    pub t: u64,
    /// Where the songs' set stood since the line before.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub marks: Vec<ReviewMark>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub c: Vec<ReviewChange>,
    /// The layout changed: every strip anew, with its whole state; the
    /// lines from here on name their strips by this list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strips: Option<Vec<ReviewTrack>>,
    /// How loud the sound is over the second that ends at `t` (the file's
    /// last one may be shorter): the RMS of both channels, dBFS, at least
    /// [`REVIEW_SILENT_DB`]. A line of its own; it may stand after lines of
    /// a later `t`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rms: Option<f64>,
    /// The sound from `t` on was lost for this long: silence stands there.
    /// A line of its own, as `rms`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hole_ms: Option<u64>,
}

impl ReviewLine {
    /// A line at `t` that says nothing yet.
    pub fn at(t: u64) -> Self {
        Self {
            t,
            marks: Vec::new(),
            c: Vec::new(),
            strips: None,
            rms: None,
            hole_ms: None,
        }
    }
}

/// How a file ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewEnd {
    /// The next song started.
    NextSong,
    /// No song played for 5 minutes.
    NoSong,
    /// It was 3 hours long.
    Full,
    /// The hub stopped.
    HubStopped,
    /// The hub went down in the middle or the disk did not take the rest:
    /// found at the hub's next start, or once the disk works again.
    CutOff,
}

/// What is missing in a file's sound: silence stands there.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewGaps {
    /// Before the first sound came, ms.
    pub lead_ms: u64,
    /// The holes of 100 ms or more filled with silence, and their length; at
    /// the file's end only one of a second or more, less may only be late.
    pub holes: u64,
    pub hole_ms: u64,
    /// The packets a full queue lost (a hole each time), or left out since
    /// the file was ahead of the clock.
    pub dropped: u64,
}

/// A file of `recordings.jsonl`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Recording {
    /// The UTC day it started, `YYYY-MM-DD`.
    pub day: String,
    /// The two files' name without its ending.
    pub file: String,
    pub song: ReviewSong,
    pub started_ms: u64,
    pub len_ms: u64,
    /// Both files together.
    pub bytes: u64,
    /// What is missing in the sound; none for a file whose hub went down
    /// ([`ReviewEnd::CutOff`]): nobody counted it.
    #[serde(flatten)]
    pub gaps: Option<ReviewGaps>,
    pub ended: ReviewEnd,
}

/// `/api/status` `review`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ReviewStatus {
    pub recording: bool,
    /// Why nothing is recorded now.
    #[serde(default)]
    pub why: Option<String>,
    /// The file being written, its song and its length.
    #[serde(default)]
    pub file: Option<String>,
    #[serde(default)]
    pub song: Option<String>,
    #[serde(default)]
    pub seconds: u64,
    /// What is missing in it so far.
    #[serde(default)]
    pub gaps: ReviewGaps,
    /// The recordings kept, and their size.
    #[serde(default)]
    pub files: u64,
    #[serde(default)]
    pub used_bytes: u64,
    /// The disk's free space; none before it was read.
    #[serde(default)]
    pub free_bytes: Option<u64>,
    /// Why the disk does not take it.
    #[serde(default)]
    pub error: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn song(number: u16, name: &str, start: f64) -> ReviewSong {
        ReviewSong {
            number,
            name: name.into(),
            start,
        }
    }

    /// Playing at 120 bpm: two beats a second.
    fn mark(t: u64, beat: f64) -> ReviewMark {
        ReviewMark {
            t,
            beat: Some(beat),
            tempo: Some(120.0),
            playing: true,
            jump: false,
        }
    }

    #[test]
    fn the_place_between_two_marks_is_on_the_line_between_them() {
        // The second one a little late: the tempo went down on the way.
        let marks = [mark(100, 10.0), mark(1_100, 11.0), mark(2_100, 13.0)];
        assert_eq!(position(&marks, 99), None, "before the first");
        assert_eq!(position(&marks, 100), Some(10.0));
        assert_eq!(position(&marks, 600), Some(10.5));
        assert_eq!(position(&marks, 1_100), Some(11.0));
        assert_eq!(position(&marks, 1_600), Some(12.0));
        // After the last one on at its tempo.
        assert_eq!(position(&marks, 2_600), Some(14.0));
        assert_eq!(position(&[], 0), None);
    }

    #[test]
    fn no_line_goes_across_a_jump() {
        let jump = ReviewMark {
            jump: true,
            ..mark(1_000, 200.0)
        };
        let marks = [mark(0, 10.0), jump];
        assert_eq!(position(&marks, 999), Some(10.0 + 1.998));
        assert_eq!(position(&marks, 1_000), Some(200.0));
        assert_eq!(position(&marks, 1_500), Some(201.0));
    }

    #[test]
    fn a_set_that_stands_stays_and_one_not_known_has_no_place() {
        let stop = ReviewMark {
            playing: false,
            ..mark(1_000, 12.0)
        };
        let gone = ReviewMark {
            t: 5_000,
            beat: None,
            tempo: None,
            playing: false,
            jump: true,
        };
        let back = ReviewMark {
            jump: true,
            ..mark(6_000, 40.0)
        };
        let marks = [mark(0, 10.0), stop, mark(3_000, 12.0), gone, back];
        assert_eq!(position(&marks, 500), Some(11.0), "played on to the stop");
        assert_eq!(position(&marks, 2_999), Some(12.0));
        assert_eq!(position(&marks, 4_000), Some(14.0));
        assert_eq!(position(&marks, 5_500), None);
        assert_eq!(position(&marks, 6_500), Some(41.0));
        // Of two at one time the last one counts.
        let marks = [mark(0, 10.0), mark(0, 20.0), mark(1_000, 22.0)];
        assert_eq!(position(&marks, 500), Some(21.0));
        // Without a tempo nothing says how it played on.
        let lone = ReviewMark {
            tempo: None,
            ..mark(0, 10.0)
        };
        assert_eq!(position(&[lone], 500), None);
    }

    #[test]
    fn a_song_is_the_same_by_number_and_name_wherever_it_starts() {
        let one = song(12, "First Song", 64.0);
        assert!(one.same(&song(12, "First Song", 96.0)));
        assert!(!one.same(&song(13, "First Song", 64.0)));
        assert!(!one.same(&song(12, "Second Song", 64.0)));
        assert_eq!(one.title(), "012 First Song");
        assert_eq!(song(7, "", 0.0).title(), "007");
    }

    #[test]
    fn the_files_words_stay_as_they_are() {
        let head = ReviewHead {
            v: REVIEW_FORMAT,
            hub: "2.1.0".into(),
            started_ms: 1_000,
            song: song(12, "First Song", 64.0),
            mark: mark(0, 65.5),
            path: vec![ReviewWay {
                instance: "master".into(),
                track: "Band In".into(),
                state: ReviewState {
                    volume: Some(0.85),
                    mute: Some(false),
                },
            }],
            tap: 0,
            strips: vec![ReviewTrack {
                instance: "band".into(),
                track: Some("Vox 1".into()),
                label: "VOX".into(),
                kind: StripKind::Standard,
                state: ReviewState::default(),
            }],
        };
        let text = json!({
            "v": 1,
            "hub": "2.1.0",
            "started_ms": 1000,
            "song": {"number": 12, "name": "First Song", "start": 64.0},
            "mark": {"t": 0, "beat": 65.5, "tempo": 120.0, "playing": true},
            "path": [{"instance": "master", "track": "Band In", "volume": 0.85, "mute": false}],
            "tap": 0,
            "strips": [{"instance": "band", "track": "Vox 1", "label": "VOX",
                        "kind": "standard", "volume": null, "mute": null}],
        });
        assert_eq!(serde_json::to_value(&head).unwrap(), text);
        assert_eq!(serde_json::from_value::<ReviewHead>(text).unwrap(), head);
        let line = ReviewLine {
            t: 400,
            marks: Vec::new(),
            c: vec![
                ReviewChange {
                    at: ReviewPlace::Strip(0),
                    p: ReviewPart::Volume,
                    v: json!(0.5),
                    by: "page 3".into(),
                },
                ReviewChange {
                    at: ReviewPlace::Path(1),
                    p: ReviewPart::Mute,
                    v: json!(true),
                    by: BY_LIVE.into(),
                },
            ],
            ..ReviewLine::at(0)
        };
        let text = json!({"t": 400, "c": [
            {"strip": 0, "p": "volume", "v": 0.5, "by": "page 3"},
            {"path": 1, "p": "mute", "v": true, "by": "live"},
        ]});
        assert_eq!(serde_json::to_value(&line).unwrap(), text);
        assert_eq!(serde_json::from_value::<ReviewLine>(text).unwrap(), line);
        let line = ReviewLine {
            t: 1000,
            marks: vec![
                mark(980, 67.46),
                ReviewMark {
                    t: 990,
                    beat: None,
                    tempo: None,
                    playing: false,
                    jump: true,
                },
            ],
            ..ReviewLine::at(0)
        };
        let text = json!({"t": 1000, "marks": [
            {"t": 980, "beat": 67.46, "tempo": 120.0, "playing": true},
            {"t": 990, "beat": null, "tempo": null, "playing": false, "jump": true},
        ]});
        assert_eq!(serde_json::to_value(&line).unwrap(), text);
        assert_eq!(serde_json::from_value::<ReviewLine>(text).unwrap(), line);
        let line = ReviewLine {
            t: 2000,
            rms: Some(-18.3),
            hole_ms: Some(1000),
            ..ReviewLine::at(0)
        };
        assert_eq!(
            serde_json::to_value(&line).unwrap(),
            json!({"t": 2000, "rms": -18.3, "hole_ms": 1000})
        );
        assert_eq!(REVIEW_SILENT_DB, -100.0, "silence in every file kept");
        assert_eq!(
            serde_json::to_value(ReviewEnd::NextSong).unwrap(),
            json!("next_song")
        );
    }

    #[test]
    fn a_recording_nobody_counted_has_no_gaps() {
        let mut one = Recording {
            day: "2026-12-27".into(),
            file: "song-2026-12-27-101500123".into(),
            song: song(12, "First Song", 64.0),
            started_ms: 1_000,
            len_ms: 2_000,
            bytes: 32_000,
            gaps: Some(ReviewGaps {
                lead_ms: 300,
                holes: 1,
                hole_ms: 1_000,
                dropped: 0,
            }),
            ended: ReviewEnd::NoSong,
        };
        let text = json!({
            "day": "2026-12-27",
            "file": "song-2026-12-27-101500123",
            "song": {"number": 12, "name": "First Song", "start": 64.0},
            "started_ms": 1000, "len_ms": 2000, "bytes": 32000,
            "lead_ms": 300, "holes": 1, "hole_ms": 1000, "dropped": 0,
            "ended": "no_song",
        });
        assert_eq!(serde_json::to_value(&one).unwrap(), text);
        assert_eq!(serde_json::from_value::<Recording>(text).unwrap(), one);
        one.gaps = None;
        one.ended = ReviewEnd::CutOff;
        let text = serde_json::to_value(&one).unwrap();
        assert!(text.get("holes").is_none(), "{text}");
        assert_eq!(serde_json::from_value::<Recording>(text).unwrap(), one);
    }

    #[test]
    fn a_status_without_the_later_words_reads() {
        let status: ReviewStatus = serde_json::from_value(json!({"recording": false})).unwrap();
        assert_eq!(status, ReviewStatus::default());
    }
}
