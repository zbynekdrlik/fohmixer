//! What goes on in the hall (#334): somebody speaks, the band plays, or
//! neither, for whoever mixes the stream. Pure: the router tells it at each
//! tick whether a speaking microphone and whether the band sounds.
//!
//! It goes by what sounds and never by Live's transport: on 13.12.2026 the
//! band's set ran on inside one song through the whole sermon. The rule was
//! made on that service and the one of 20.12. (the design on #334); its
//! tests play both again.

use fohmixer_proto::happening::HappeningKind;

/// A microphone or the band sounds from this loudness on (tenths of LUFS,
/// after fader and mute). Anything from -40 to -55 LUFS tells the two
/// services apart as well.
pub const SOUNDS_FROM: i16 = -450;
/// So long somebody speaks while the band sounds before it counts, and so
/// long they may pause then: a singer's few words change nothing.
pub const OVER_BAND_MS: u64 = 3000;
/// So long a pause lasts before nothing goes on.
pub const PAUSE_MS: u64 = 8000;

/// Whether a reading (none: no device, or its mixer is offline) sounds.
pub fn sounds(tenths: Option<i16>) -> bool {
    tenths.is_some_and(|t| t >= SOUNDS_FROM)
}

/// The rule's state; times are the hub's own clock in ms.
#[derive(Debug, Default)]
pub struct Rule {
    kind: HappeningKind,
    /// Since when somebody speaks without a pause.
    speaks_since: Option<u64>,
    /// When a speaking microphone sounded last.
    spoke: Option<u64>,
    /// When the band sounded last.
    played: Option<u64>,
}

impl Rule {
    /// Whether the band sounds at `now`, or did within a pause's length.
    pub fn plays(&self, now: u64) -> bool {
        self.played.is_some_and(|at| now - at < PAUSE_MS)
    }

    /// The state at `now`: whether a speaking microphone sounds (`speech`)
    /// and whether the band does (`music`).
    pub fn step(&mut self, speech: bool, music: bool, now: u64) -> HappeningKind {
        let within = |at: Option<u64>, ms: u64| at.is_some_and(|at| now - at < ms);
        if speech {
            self.speaks_since = self.speaks_since.or(Some(now));
            self.spoke = Some(now);
        } else {
            self.speaks_since = None;
        }
        if music {
            self.played = Some(now);
        }
        let plays = self.plays(now);
        let speaks = if self.kind == HappeningKind::Speech {
            within(self.spoke, if music { OVER_BAND_MS } else { PAUSE_MS })
        } else {
            speech && !(plays && within(self.speaks_since, OVER_BAND_MS))
        };
        self.kind = match (speaks, plays) {
            (true, _) => HappeningKind::Speech,
            (false, true) => HappeningKind::Music,
            (false, false) => HappeningKind::None,
        };
        self.kind
    }
}

#[cfg(test)]
#[path = "happening/tests.rs"]
mod tests;
