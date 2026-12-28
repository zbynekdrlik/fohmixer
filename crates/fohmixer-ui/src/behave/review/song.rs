//! A song as the page has it open: everything it shows, made once from the
//! hub's answers; what a moment looks like is read from it.

use fohmixer_proto::client::LufsItem;
use fohmixer_proto::colors::ColorsDoc;
use fohmixer_proto::layout::Strip;
use fohmixer_proto::review::history::History;
use fohmixer_proto::review::reads::{ReviewLook, ReviewLooks, ReviewSongs, ReviewTake};

use super::by::Setters;
use super::changed::{self, Line};
use super::{causes, show, strips, view};
use crate::behave::fader::VolumeLaw;
use crate::behave::lufs::point_key;
use fohmixer_proto::review::heard::Heard;

/// An open song.
#[derive(Debug, Clone, PartialEq)]
pub struct Song {
    pub take: ReviewTake,
    pub history: History,
    pub heard: Heard,
    pub setters: Setters,
    /// The strips as `history.strips` lists them, their colours and their
    /// faders' law.
    pub strips: Vec<Strip>,
    /// Which of them can be heard on the recording: the page has no other.
    pub offered: Vec<usize>,
    pub colors: ColorsDoc,
    pub law: VolumeLaw,
    pub wave: Vec<f64>,
    /// What the engineer changed, and where each of it begins.
    pub changed: Vec<Line>,
    pub marks: Vec<u64>,
    /// The sentences under it.
    pub said: Vec<String>,
    /// Each strip's loudness; none: it has none to show.
    lufs: Vec<Option<ReviewLook>>,
}

impl Song {
    pub fn of(day: &ReviewSongs, take: &ReviewTake, history: History, looks: &ReviewLooks) -> Self {
        let found = strips::looks_of(&history, looks);
        let heard = Heard::of(&history);
        let shown = strips::strips(&history, &found);
        let offered = view::heard(&history, looks);
        let changed = changed::lines(&history, &found, &offered, take.len_ms);
        let mut marks: Vec<u64> = changed
            .iter()
            .flat_map(|line| line.starts.clone())
            .collect();
        marks.sort_unstable();
        marks.dedup();
        let labels: Vec<&str> = offered
            .iter()
            .map(|at| history.strips[*at].label.as_str())
            .collect();
        let all = if changed.is_empty() {
            "Nothing: the automation alone."
        } else {
            "All other faders stayed where the automation has them."
        };
        Self {
            said: [
                Some(all.to_string()),
                causes::mics(&day.mics, &labels),
                causes::backing(day, take),
            ]
            .into_iter()
            .flatten()
            .collect(),
            setters: Setters::of(&history),
            colors: strips::colors(&shown, &found),
            law: looks.law.into(),
            wave: show::wave(&history, &heard, take.len_ms),
            lufs: found
                .into_iter()
                .map(|look| look.filter(|look| look.lufs.is_some()).cloned())
                .collect(),
            strips: shown,
            offered,
            changed,
            marks,
            take: take.clone(),
            history,
            heard,
        }
    }

    /// Every strip's loudness at `t`, as the hub tells it.
    pub fn readings(&self, t: u64) -> Vec<LufsItem> {
        let started_ms = self.history.head.started_ms;
        self.strips
            .iter()
            .zip(&self.lufs)
            .filter_map(|(strip, look)| {
                let (instance, target) = point_key(strip)?;
                Some(LufsItem {
                    instance,
                    target,
                    tenths: strips::reading(look.as_ref()?, started_ms, t),
                    voice: None,
                    problem: None,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use fohmixer_proto::layout::{FaderLaw, LufsSpec};
    use fohmixer_proto::review::reads::{DayPart, ReviewMic};
    use fohmixer_proto::volume::volume_of;

    use super::*;
    use crate::behave::review::by::By;
    use crate::behave::review::fixture::{history, volume};

    #[test]
    fn a_song_holds_what_its_page_shows() {
        let history = history(
            &[("VOX", 0.85), ("PAD", 0.85)],
            &[volume(1_000, 1, volume_of(-8.0), "page 1")],
        );
        let take = ReviewTake {
            file: "song-1".into(),
            song: history.head.song.clone(),
            part: DayPart::Service,
            clock_s: 36_000,
            len_ms: 60_000,
            gaps: None,
            backing: None,
        };
        let day = ReviewSongs {
            day: "2026-12-20".into(),
            songs: vec![take.clone()],
            mics: vec![ReviewMic {
                label: "VOX".into(),
                off: Some(4),
            }],
        };
        let look = |label: &str, lufs: Option<LufsSpec>| ReviewLook {
            instance: "band".into(),
            label: label.into(),
            color: None,
            home_db: None,
            reverb: false,
            lufs,
            readings: vec![Some(-260), Some(-255)],
        };
        let looks = ReviewLooks {
            law: FaderLaw::Touchosc,
            songs: "band".into(),
            unheard: Vec::new(),
            strips: vec![
                look("VOX", Some(LufsSpec { target: Some(-25) })),
                look("PAD", None),
            ],
        };
        let song = Song::of(&day, &take, history, &looks);
        assert_eq!((song.strips.len(), &song.offered[..]), (2, &[0, 1][..]));
        let lines: Vec<_> = song
            .changed
            .iter()
            .map(|l| (&l.label[..], &l.what[..]))
            .collect();
        assert_eq!(lines, [("PAD", "8 dB quieter")]);
        assert_eq!(song.marks, [1_000]);
        assert_eq!(song.setters.at(1, 1_000), Some(By::Hand));
        assert_eq!(song.law, VolumeLaw::TouchOsc);
        assert_eq!(song.wave.len(), show::BARS);
        assert_eq!(
            song.said,
            [
                "All other faders stayed where the automation has them.",
                "The microphone of VOX came in 4 dB too quiet that day.",
            ]
        );
        // The file began 0.4 s into its second.
        let told: Vec<_> = song.readings(599).iter().map(|i| i.tenths).collect();
        assert_eq!(told, [Some(-260)], "PAD is no point");
        let next = song.readings(600);
        assert_eq!((next[0].tenths, next[0].voice), (Some(-255), None));
        assert_eq!(
            Some((next[0].instance.clone(), next[0].target.clone())),
            point_key(&song.strips[0])
        );
    }
    #[test]
    fn a_strip_nobody_hears_is_neither_offered_nor_judged() {
        let history = history(&[("VOX", 0.85), ("AIR", volume_of(-8.0))], &[]);
        let take = ReviewTake {
            file: "song-1".into(),
            song: history.head.song.clone(),
            part: DayPart::Service,
            clock_s: 36_000,
            len_ms: 60_000,
            gaps: None,
            backing: None,
        };
        let day = ReviewSongs {
            day: "2026-12-20".into(),
            songs: vec![take.clone()],
            mics: Vec::new(),
        };
        let looks = ReviewLooks {
            songs: "band".into(),
            unheard: vec!["AIR".into()],
            ..ReviewLooks::default()
        };
        let song = Song::of(&day, &take, history, &looks);
        assert_eq!((&song.offered[..], song.changed.len()), (&[0][..], 0));
        assert_eq!(song.said, ["Nothing: the automation alone."]);
    }
}
