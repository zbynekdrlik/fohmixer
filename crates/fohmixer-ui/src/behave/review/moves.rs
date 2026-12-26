//! The fader moves of a song: a page's or a rule's whole gesture, from its
//! first value to its last. Live's automation moves the strips and is no
//! gesture. dB are tenths throughout (`fader_tenths`: −700 is −∞).

use fohmixer_proto::lufs::fader_tenths;
use fohmixer_proto::review::history::{History, Step};

/// A smaller gesture is not listed.
const LISTED_TENTHS: i32 = 5;
/// A hand that rests this long and goes on makes a second move.
const REST_MS: u64 = 2_000;

/// Who moved a fader, when it was not Live's own automation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum By {
    /// The engineer, on a tablet.
    Hand,
    /// A rule of the hub: REVERB, the scenes, STAGE AUT.
    Rule,
}

impl By {
    /// From the history's word (`fohmixer_proto::review::ReviewChange::by`).
    pub fn of(word: &str) -> Option<Self> {
        if word.starts_with("page ") {
            Some(Self::Hand)
        } else if word.starts_with("rule:") {
            Some(Self::Rule)
        } else {
            None
        }
    }

    pub fn text(self) -> &'static str {
        match self {
            Self::Hand => "HAND",
            Self::Rule => "RULE",
        }
    }
}

/// A gesture on one strip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Move {
    /// When it began, ms.
    pub t: u64,
    /// The strip's place in `History::strips`, and its label.
    pub strip: usize,
    pub label: String,
    pub from: i16,
    pub to: i16,
    pub by: By,
}

/// A gesture while its steps are read.
struct Open {
    word: String,
    by: By,
    t: u64,
    last: u64,
    from: Option<f64>,
    to: Option<f64>,
}

/// Every listed move, in its time.
pub fn moves(history: &History) -> Vec<Move> {
    let mut all: Vec<Move> = history
        .strips
        .iter()
        .enumerate()
        .flat_map(|(at, strip)| {
            gestures(strip.values.volume.made())
                .into_iter()
                .filter_map(move |open| listed(&open, at, &strip.label))
        })
        .collect();
    all.sort_by_key(|one| one.t);
    all
}

fn gestures<'a>(steps: impl Iterator<Item = &'a Step<f64>>) -> Vec<Open> {
    let mut all: Vec<Open> = Vec::new();
    let mut open = false;
    let mut before = None;
    for step in steps {
        let word = step.by.as_deref().unwrap_or_default();
        match (By::of(word), all.last_mut()) {
            (Some(_), Some(last)) if open && last.word == word && step.t - last.last <= REST_MS => {
                last.last = step.t;
                last.to = step.v;
            }
            (Some(by), _) => {
                all.push(Open {
                    word: word.to_string(),
                    by,
                    t: step.t,
                    last: step.t,
                    from: before,
                    to: step.v,
                });
                open = true;
            }
            (None, _) => open = false,
        }
        before = step.v;
    }
    all
}

fn listed(open: &Open, strip: usize, label: &str) -> Option<Move> {
    let (from, to) = (fader_tenths(open.from)?, fader_tenths(open.to)?);
    let far = (i32::from(to) - i32::from(from)).abs() >= LISTED_TENTHS;
    far.then(|| Move {
        t: open.t,
        strip,
        label: label.to_string(),
        from,
        to,
        by: open.by,
    })
}

/// The move that began last at `t`: the one the list lights.
pub fn current(moves: &[Move], t: u64) -> Option<usize> {
    moves.partition_point(|one| one.t <= t).checked_sub(1)
}

/// Who set every strip's fader, from when on.
#[derive(Debug, Clone, PartialEq)]
pub struct Setters(Vec<Vec<(u64, Option<By>)>>);

impl Setters {
    pub fn of(history: &History) -> Self {
        let strips = history.strips.iter().map(|strip| {
            let made = strip.values.volume.made();
            made.map(|step| (step.t, step.by.as_deref().and_then(By::of)))
                .collect()
        });
        Self(strips.collect())
    }

    /// Who set the strip's fader as it stands at `t`; none: Live, or it stood
    /// so when the song began.
    pub fn at(&self, strip: usize, t: u64) -> Option<By> {
        let set = self.0.get(strip)?;
        let next = set.partition_point(|(from, _)| *from <= t);
        set[..next].last()?.1
    }
}

#[cfg(test)]
mod tests {
    use fohmixer_proto::volume::volume_of;
    use serde_json::json;

    use super::*;
    use crate::behave::review::fixture::{history, volume};

    /// `(t, label, from, to, by)` of the listed moves of these changes.
    fn told(
        strips: &[(&str, f64)],
        lines: &[serde_json::Value],
    ) -> Vec<(u64, String, i16, i16, By)> {
        moves(&history(strips, lines))
            .into_iter()
            .map(|m| (m.t, m.label, m.from, m.to, m.by))
            .collect()
    }

    fn at(db: f64) -> f64 {
        volume_of(db)
    }

    #[test]
    fn a_hands_whole_gesture_is_one_move() {
        let vox = [("VOX 1", 0.85), ("VOX 2", 0.85)];
        let lines = [
            volume(1_000, 1, at(-1.0), "page 3"),
            volume(1_200, 1, at(-5.0), "page 3"),
            volume(3_200, 1, at(-8.0), "page 3"),
            // A rest: another one.
            volume(5_201, 1, at(-3.0), "page 3"),
            volume(5_400, 0, at(2.0), "page 4"),
        ];
        assert_eq!(
            told(&vox, &lines),
            [
                (1_000, "VOX 2".to_string(), 0, -80, By::Hand),
                (5_201, "VOX 2".to_string(), -80, -30, By::Hand),
                (5_400, "VOX 1".to_string(), 0, 20, By::Hand),
            ]
        );
    }

    #[test]
    fn another_hand_a_rule_and_live_end_a_gesture() {
        let lines = [
            volume(1_000, 0, at(-2.0), "page 3"),
            volume(1_200, 0, at(-4.0), "page 4"),
            volume(1_400, 0, at(-10.0), "live"),
            volume(1_600, 0, at(-6.0), "page 4"),
            volume(1_800, 0, 0.0, "rule:reverb"),
        ];
        assert_eq!(
            told(&[("REVERB", 0.85)], &lines),
            [
                (1_000, "REVERB".to_string(), 0, -20, By::Hand),
                (1_200, "REVERB".to_string(), -20, -40, By::Hand),
                (1_600, "REVERB".to_string(), -100, -60, By::Hand),
                (1_800, "REVERB".to_string(), -60, -700, By::Rule),
            ]
        );
    }

    #[test]
    fn half_a_db_is_listed_and_less_is_not() {
        // 0.0125 of Live's volume is half a dB there.
        let one = |v: f64| told(&[("VOX", 0.85)], &[volume(1_000, 0, v, "page 1")]).len();
        assert_eq!(one(0.8625), 1);
        assert_eq!(one(0.8375), 1);
        assert_eq!(one(0.86), 0);
        assert_eq!(one(0.84), 0);
        let low = [volume(1_000, 0, at(-8.3), "page 1")];
        assert_eq!(told(&[("VOX", at(-8.0))], &low), []);
        // There and back.
        let back = [
            volume(1_000, 0, at(-8.0), "page 1"),
            volume(2_000, 0, 0.85, "page 1"),
        ];
        assert_eq!(told(&[("VOX", 0.85)], &back), []);
    }

    /// A strip whose Live is away from `t` on.
    fn gone(t: u64) -> serde_json::Value {
        json!({"t": t, "c": [{"strip": 0, "p": "volume", "v": null, "by": "live"}]})
    }

    #[test]
    fn a_live_that_went_away_and_came_back_moved_nothing() {
        let lines = [
            volume(1_000, 0, at(-4.0), "page 1"),
            gone(1_100),
            volume(1_900, 0, at(-4.0), "live"),
            volume(2_000, 0, at(-8.0), "page 1"),
            gone(5_000),
            volume(9_000, 0, at(-8.0), "live"),
        ];
        let vox = [("VOX", 0.85)];
        assert_eq!(
            told(&vox, &lines),
            [(1_000, "VOX".to_string(), 0, -80, By::Hand)]
        );
        let setters = Setters::of(&history(&vox, &lines));
        let by = [999, 1_000, 6_000, 9_000].map(|t| setters.at(0, t));
        let hand = Some(By::Hand);
        assert_eq!(by, [None, hand, hand, hand]);
        // It came back somewhere else: nobody knows who moved it.
        let mut moved = lines.to_vec();
        moved.push(gone(10_000));
        moved.push(volume(12_000, 0, at(-2.0), "live"));
        let setters = Setters::of(&history(&vox, &moved));
        assert_eq!([11_999, 12_000].map(|t| setters.at(0, t)), [hand, None]);
    }

    #[test]
    fn a_move_from_a_value_nobody_knew_is_not_listed() {
        let late = json!({"t": 500, "strips": [{"instance": "band", "track": "LATE",
            "label": "LATE", "kind": "standard", "volume": null, "mute": null}]});
        let lines = [late, volume(1_000, 0, at(-8.0), "page 1")];
        assert_eq!(told(&[("VOX", 0.85)], &lines), []);
    }

    #[test]
    fn the_last_move_begun_is_the_current_one() {
        let lines = [
            volume(1_000, 0, at(-8.0), "page 1"),
            volume(9_000, 0, at(-2.0), "page 1"),
        ];
        let moves = moves(&history(&[("VOX", 0.85)], &lines));
        let at = [999, 1_000, 8_999, 9_000].map(|t| current(&moves, t));
        assert_eq!(at, [None, Some(0), Some(0), Some(1)]);
    }

    #[test]
    fn a_fader_is_the_last_ones_who_moved_it() {
        let lines = [
            volume(1_000, 0, at(-8.0), "page 1"),
            volume(2_000, 0, at(-2.0), "live"),
            volume(3_000, 0, at(-4.0), "rule:scenes"),
        ];
        let setters = Setters::of(&history(&[("VOX", 0.85)], &lines));
        let at = [0, 1_000, 1_999, 2_000, 3_000].map(|t| setters.at(0, t));
        assert_eq!(
            at,
            [None, Some(By::Hand), Some(By::Hand), None, Some(By::Rule)]
        );
        assert_eq!(setters.at(1, 0), None);
        assert_eq!((By::Hand.text(), By::Rule.text()), ("HAND", "RULE"));
        assert_eq!(By::of("page"), None);
    }
}
