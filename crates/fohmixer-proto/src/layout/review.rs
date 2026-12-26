//! The strips the recording of the band's mix follows (#320): every track a strip
//! of the layout shows, each once.

use std::collections::BTreeSet;

use super::{Anchor, Binding, Control, Layout, Strip, StripKind, strip_label};

/// A strip's track: its instance, its anchor (the hub names the track from
/// it), its canonical target, the strip's label and kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewStrip {
    pub instance: String,
    pub anchor: Anchor,
    pub target: String,
    pub label: String,
    pub kind: StripKind,
}

impl Layout {
    /// The strips' tracks in document order; one shown in several views by
    /// its first strip. A strip whose binding names no track (its marker is
    /// not found) is left out.
    pub fn review_strips(&self) -> Vec<ReviewStrip> {
        self.strips_by_track()
            .into_iter()
            .map(|(track, _)| track)
            .collect()
    }

    /// The same with the strip that shows each.
    pub fn strips_by_track(&self) -> Vec<(ReviewStrip, &Strip)> {
        let mut seen = BTreeSet::new();
        self.controls()
            .into_iter()
            .filter_map(|c| match c {
                Control::Strip(strip) => Some(strip),
                _ => None,
            })
            .filter_map(|strip| {
                let track = Binding {
                    instance: strip.binding.instance.clone(),
                    anchor: strip.binding.anchor.clone(),
                    path: None,
                };
                let target = crate::path::canonical_target(&track.target().ok()?);
                let label = match (&strip.label, &track.anchor) {
                    (Some(label), _) => label.clone(),
                    (None, Anchor::Track { name } | Anchor::Return { name }) => strip_label(name),
                    (None, _) => target.clone(),
                };
                let track = ReviewStrip {
                    instance: track.instance,
                    anchor: track.anchor,
                    target,
                    label,
                    kind: strip.strip_kind,
                };
                Some((track, &**strip))
            })
            .filter(|(s, _)| seen.insert((s.instance.clone(), s.target.clone())))
            .collect()
    }
}
