//! The faders' history of a recording (#320): the fader and the mute of
//! every strip and of every track on the mix's way to the hall as last
//! heard, and what changed since the last line.

use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant};

use fohmixer_proto::review::{
    BY_LIVE, ReviewChange, ReviewLine, ReviewMark, ReviewPart, ReviewPlace, ReviewState,
    ReviewTrack, ReviewWay,
};
use serde_json::{Value, json};

use crate::config::ReviewWayCfg;

/// A value that comes this soon after the hub wrote its key is the hub's.
pub const OURS: Duration = Duration::from_millis(500);

/// Who of the hub wrote a key last, as long as it counts.
#[derive(Debug, Default)]
pub struct Authors(HashMap<String, (Instant, String)>);

impl Authors {
    /// `by` wrote `key` at `now`.
    pub fn wrote(&mut self, key: String, by: String, now: Instant) {
        self.0.retain(|_, (at, _)| counts(*at, now));
        self.0.insert(key, (now, by));
    }

    /// Whose a value of `key` that comes at `now` is.
    pub fn of(&self, key: &str, now: Instant) -> &str {
        match self.0.get(key) {
            Some((at, by)) if counts(*at, now) => by,
            _ => BY_LIVE,
        }
    }
}

/// Whether a write at `at` still counts at `now`.
fn counts(at: Instant, now: Instant) -> bool {
    now.saturating_duration_since(at) <= OURS
}

/// `v` to `places` decimals: Live's 32-bit numbers without their tail.
pub(super) fn round(v: f64, places: i32) -> f64 {
    let unit = 10f64.powi(places);
    (v * unit).round() / unit
}

/// A place in beats as the files write it.
pub fn beat_of(beat: f64) -> f64 {
    round(beat, 3)
}

/// Every fader and mute as last heard.
#[derive(Debug)]
pub struct Faders {
    path: Vec<ReviewWay>,
    strips: Vec<ReviewTrack>,
    /// What no line told yet: the last value a key, and who made it.
    changed: BTreeMap<(ReviewPlace, ReviewPart), (Value, String)>,
    /// The strips are other ones than the last line told.
    renewed: bool,
}

impl Faders {
    /// `path`: the mix's way to the hall.
    pub fn new(path: &[ReviewWayCfg]) -> Self {
        Self {
            path: path
                .iter()
                .map(|way| ReviewWay {
                    instance: way.instance.clone(),
                    track: way.track.clone(),
                    state: ReviewState::default(),
                })
                .collect(),
            strips: Vec::new(),
            changed: BTreeMap::new(),
            renewed: false,
        }
    }

    /// Other strips: their values come again.
    pub fn renew(&mut self, strips: Vec<ReviewTrack>) {
        self.strips = strips;
        self.renewed = true;
        self.changed
            .retain(|(at, _), _| matches!(at, ReviewPlace::Path(_)));
    }

    /// Why the mix does not reach the hall: the first track of its way that
    /// is muted, or whose mute is not known. None: it does.
    pub fn stopped(&self) -> Option<String> {
        self.path.iter().find_map(|way| match way.state.mute {
            Some(false) => None,
            Some(true) => Some(format!("{} is muted", way.track)),
            None => Some(format!("the mute of {} is not known", way.track)),
        })
    }

    /// A value heard; one that is new waits for the next line.
    pub fn hear(&mut self, change: ReviewChange) {
        let state = match change.at {
            ReviewPlace::Path(at) => self.path.get_mut(at).map(|way| &mut way.state),
            ReviewPlace::Strip(at) => self.strips.get_mut(at).map(|strip| &mut strip.state),
        };
        let Some(state) = state else {
            return;
        };
        let value = match change.p {
            ReviewPart::Volume => {
                let volume = change.v.as_f64().map(|v| round(v, 5));
                if std::mem::replace(&mut state.volume, volume) == volume {
                    return;
                }
                json!(volume)
            }
            ReviewPart::Mute => {
                let mute = change.v.as_bool();
                if std::mem::replace(&mut state.mute, mute) == mute {
                    return;
                }
                json!(mute)
            }
        };
        self.changed
            .insert((change.at, change.p), (value, change.by));
    }

    /// The whole state, for a file's first line.
    pub fn state(&self) -> (Vec<ReviewWay>, Vec<ReviewTrack>) {
        (self.path.clone(), self.strips.clone())
    }

    /// The line at `t` ms with what is new, `marks` too; none when nothing
    /// is.
    pub fn line(&self, t: u64, marks: Vec<ReviewMark>) -> Option<ReviewLine> {
        if self.changed.is_empty() && !self.renewed && marks.is_empty() {
            return None;
        }
        let c = self
            .changed
            .iter()
            // The strips told anew carry their values themselves.
            .filter(|((at, _), _)| matches!(at, ReviewPlace::Path(_)) || !self.renewed)
            .map(|((at, p), (v, by))| ReviewChange {
                at: *at,
                p: *p,
                v: v.clone(),
                by: by.clone(),
            })
            .collect();
        Some(ReviewLine {
            t,
            marks,
            c,
            strips: self.renewed.then(|| self.strips.clone()),
            rms: None,
            hole_ms: None,
        })
    }

    /// The file has it all: its last line, or its whole state.
    pub fn told(&mut self) {
        self.changed.clear();
        self.renewed = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ReviewPlace::{Path, Strip};
    use fohmixer_proto::layout::StripKind;

    fn strip(track: &str) -> ReviewTrack {
        ReviewTrack {
            instance: "band".into(),
            track: Some(track.into()),
            label: track.into(),
            kind: StripKind::Standard,
            state: ReviewState::default(),
        }
    }

    fn change(at: ReviewPlace, p: ReviewPart, v: Value, by: &str) -> ReviewChange {
        ReviewChange {
            at,
            p,
            v,
            by: by.into(),
        }
    }

    fn faders() -> Faders {
        let way = |instance: &str, track: &str| ReviewWayCfg {
            instance: instance.into(),
            track: track.into(),
        };
        let mut faders = Faders::new(&[way("band", "To Hall"), way("master", "Band In")]);
        faders.renew(vec![strip("Vox 1"), strip("Vox 2")]);
        faders.told();
        faders
    }

    #[test]
    fn a_value_is_the_hubs_for_500_ms_after_its_write() {
        let t0 = Instant::now();
        let mut authors = Authors::default();
        assert_eq!(authors.of("k", t0), "live");
        authors.wrote("k".into(), "page 3".into(), t0);
        assert_eq!(authors.of("k", t0 + Duration::from_millis(500)), "page 3");
        assert_eq!(authors.of("k", t0 + Duration::from_millis(501)), "live");
        assert_eq!(authors.of("other", t0), "live");
        authors.wrote("k".into(), "REVERB".into(), t0 + Duration::from_millis(100));
        assert_eq!(
            authors.of("k", t0 + Duration::from_millis(600)),
            "REVERB",
            "the last one that wrote it"
        );
        // Only the writes that still count are kept.
        authors.wrote("l".into(), "page 3".into(), t0 + Duration::from_millis(600));
        assert_eq!(authors.0.len(), 2);
        authors.wrote("m".into(), "page 3".into(), t0 + Duration::from_millis(601));
        assert_eq!(authors.0.len(), 2);
    }

    #[test]
    fn a_line_holds_the_last_value_of_each_key_that_changed() {
        let mut faders = faders();
        assert_eq!(faders.line(200, vec![]), None, "nothing changed");
        faders.hear(change(Strip(1), ReviewPart::Volume, json!(0.5), "live"));
        faders.hear(change(
            Strip(1),
            ReviewPart::Volume,
            json!(0.600000024),
            "page 3",
        ));
        faders.hear(change(Path(1), ReviewPart::Mute, json!(true), "live"));
        faders.hear(change(Strip(2), ReviewPart::Mute, json!(true), "live"));
        faders.hear(change(Path(2), ReviewPart::Mute, json!(true), "live"));
        let mark = ReviewMark {
            t: 150,
            beat: Some(65.25),
            tempo: Some(120.0),
            playing: true,
            jump: false,
        };
        assert_eq!(
            faders.line(200, vec![mark.clone()]),
            Some(ReviewLine {
                t: 200,
                marks: vec![mark.clone()],
                c: vec![
                    change(Path(1), ReviewPart::Mute, json!(true), "live"),
                    change(Strip(1), ReviewPart::Volume, json!(0.6), "page 3"),
                ],
                ..ReviewLine::at(0)
            }),
            "a strip that is not there says nothing"
        );
        assert!(faders.line(400, vec![]).is_some(), "kept until it is told");
        faders.told();
        assert_eq!(faders.line(600, vec![]), None);
        assert!(faders.line(800, vec![mark]).is_some(), "a mark alone");
        let (path, strips) = faders.state();
        assert_eq!(path[1].state.mute, Some(true));
        assert_eq!(strips[1].state.volume, Some(0.6));
        assert_eq!(strips[0].state, ReviewState::default());
    }

    #[test]
    fn the_mix_is_heard_with_no_mute_on_its_way() {
        let mut faders = faders();
        let mute = |at, on| change(Path(at), ReviewPart::Mute, json!(on), "live");
        assert_eq!(
            faders.stopped().as_deref(),
            Some("the mute of To Hall is not known")
        );
        faders.hear(mute(0, false));
        faders.hear(mute(1, true));
        assert_eq!(faders.stopped().as_deref(), Some("Band In is muted"));
        faders.hear(mute(1, false));
        assert_eq!(faders.stopped(), None);
        faders.hear(change(Path(0), ReviewPart::Mute, Value::Null, "live"));
        assert!(faders.stopped().is_some());
    }

    #[test]
    fn a_value_heard_again_is_no_change_and_one_lost_is() {
        let mut faders = faders();
        faders.hear(change(Strip(0), ReviewPart::Volume, json!(0.5), "live"));
        faders.hear(change(Strip(0), ReviewPart::Mute, json!(false), "live"));
        faders.told();
        faders.hear(change(
            Strip(0),
            ReviewPart::Volume,
            json!(0.500001),
            "live",
        ));
        faders.hear(change(Strip(0), ReviewPart::Mute, json!(false), "live"));
        assert_eq!(faders.line(200, vec![]), None);
        faders.hear(change(Strip(0), ReviewPart::Volume, Value::Null, "live"));
        faders.hear(change(Strip(0), ReviewPart::Mute, Value::Null, "live"));
        assert_eq!(
            faders.line(200, vec![]).unwrap().c,
            vec![
                change(Strip(0), ReviewPart::Volume, Value::Null, "live"),
                change(Strip(0), ReviewPart::Mute, Value::Null, "live"),
            ]
        );
    }

    #[test]
    fn other_strips_are_told_with_their_whole_state() {
        let mut faders = faders();
        faders.hear(change(Strip(0), ReviewPart::Volume, json!(0.5), "live"));
        faders.hear(change(Path(1), ReviewPart::Volume, json!(0.8), "page 3"));
        faders.renew(vec![strip("Keys")]);
        faders.hear(change(Strip(0), ReviewPart::Mute, json!(true), "live"));
        let line = faders.line(200, vec![]).unwrap();
        assert_eq!(
            line.c,
            vec![change(Path(1), ReviewPart::Volume, json!(0.8), "page 3")]
        );
        let strips = line.strips.unwrap();
        assert_eq!(strips.len(), 1);
        assert_eq!(strips[0].track.as_deref(), Some("Keys"));
        assert_eq!(
            strips[0].state,
            ReviewState {
                volume: None,
                mute: Some(true)
            }
        );
        faders.told();
        faders.hear(change(Strip(0), ReviewPart::Mute, json!(false), "live"));
        assert_eq!(faders.line(400, vec![]).unwrap().strips, None);
    }

    #[test]
    fn a_place_is_written_to_a_thousandth_of_a_beat() {
        assert_eq!(beat_of(65.123_456), 65.123);
        assert_eq!(round(0.850_000_023_841_857_9, 5), 0.85);
    }
}
