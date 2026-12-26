//! What a volume fader's position means (spec F8): Live's volume on one of
//! two laws, and the home its double tap glides to. How a fader goes under a
//! finger, its fine first steps, its double tap and its glide are the shared
//! `wstack_look::finger` (#324); its steps are measured in dB, on the
//! [`VolumeLaw::scale`] of the law.
//!
//! The laws are ported from the TouchOSC `fader_script.lua` 2.5.4
//! (`abl-touchosc`), and the reference traces in the tests were produced by
//! running that script's own `applyFirstMovementScaling` under Lua 5.4: they
//! hold the shared fader to the feel of the one it came from.

use fohmixer_proto::layout::FaderLaw;
use fohmixer_proto::volume::{TOP_DB, volume_of};
use wstack_look::Scale;

// Live's volume law in dB, shared with the hub (#130, `fohmixer_proto::volume`).
pub use fohmixer_proto::volume::{UNITY, audio_for_db_change, value2db};

/// The Live volume a strip's fader calls home (#225): where its unity mark
/// sits and its double tap glides. The strip's home level (its Tuner's
/// `+HOME:<dB>`) on the strips' law, else 0 dB.
pub fn home_volume(home_db: Option<f64>) -> f64 {
    home_db.map_or(UNITY, volume_of)
}

/// TouchOSC's position ↔ Live volume exponent: `v = p^0.515` (−6 dB at
/// half travel).
pub const EXPONENT: f64 = 0.515;

/// The Live volume of fader position `p` on TouchOSC's law (clamped to
/// 0..1; the power keeps 0 and 1 where they are).
pub fn to_live(p: f64) -> f64 {
    p.clamp(0.0, 1.0).powf(EXPONENT)
}

/// The fader position of Live volume `v` on TouchOSC's law (clamped to
/// 0..1).
pub fn to_pos(v: f64) -> f64 {
    v.clamp(0.0, 1.0).powf(1.0 / EXPONENT)
}

/// How a volume fader's position maps to Live's volume (#63; the layout's
/// `config.fader_law`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum VolumeLaw {
    /// Live's own: the position is Live's volume value, as Live's mixer
    /// draws its fader (0 dB at 0.85, −20 dB at 0.36, −40 dB at 0.16: close
    /// to a console fader). No conversion between the fader and Live.
    #[default]
    Live,
    /// TouchOSC's: `v = p^0.515` (0 dB at 0.7294, −40 dB at 0.024).
    TouchOsc,
}

impl VolumeLaw {
    /// The Live volume of position `p` (clamped to 0..1).
    pub fn to_live(self, p: f64) -> f64 {
        match self {
            Self::Live => p.clamp(0.0, 1.0),
            Self::TouchOsc => to_live(p),
        }
    }

    /// The position of Live volume `v` (clamped to 0..1).
    pub fn to_pos(self, v: f64) -> f64 {
        match self {
            Self::Live => v.clamp(0.0, 1.0),
            Self::TouchOsc => to_pos(v),
        }
    }

    /// The dB a fader on this law shares its way out to: its fine first
    /// steps are 0.1 dB. The lowest is −∞, as Live's volume 0 is.
    pub fn scale(self) -> Scale {
        let ends = (f64::NEG_INFINITY, TOP_DB);
        match self {
            Self::Live => Scale::own(ends, volume_of, value2db),
            Self::TouchOsc => {
                Scale::own(ends, |db| to_pos(volume_of(db)), |p| value2db(to_live(p)))
            }
        }
    }

    /// This law's position of position `p` on TouchOSC's scale (the meter's
    /// calibration places Live's levels there).
    pub fn from_touchosc(self, p: f64) -> f64 {
        self.to_pos(to_live(p))
    }
}

impl From<FaderLaw> for VolumeLaw {
    fn from(law: FaderLaw) -> Self {
        match law {
            FaderLaw::Live => Self::Live,
            FaderLaw::Touchosc => Self::TouchOsc,
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod home_tests;
