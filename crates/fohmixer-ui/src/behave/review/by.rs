//! Who set a fader: the engineer's hand or a rule of the tablet. Live's
//! automation, and what stood so when the song began, is nobody's.

use fohmixer_proto::review::history::History;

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

    fn at(db: f64) -> f64 {
        volume_of(db)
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
