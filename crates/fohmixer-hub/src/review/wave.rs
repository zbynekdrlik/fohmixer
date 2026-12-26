//! How loud a recording is, a value a second (#320), for a picture of the
//! song: from each frame's power before the encoder
//! ([`crate::listen::Packet`]), so nobody has to decode the file for it.

use fohmixer_proto::review::REVIEW_SILENT_DB;

use super::place::FRAME_MS;

/// `v` to `places` decimals: Live's 32-bit numbers without their tail.
pub(super) fn round(v: f64, places: i32) -> f64 {
    let unit = 10f64.powi(places);
    (v * unit).round() / unit
}

/// The packets a value is made of: a second's.
const PACKETS: u64 = 1_000 / FRAME_MS;

/// The second being filled.
#[derive(Debug, Default)]
pub struct Wave {
    packets: u64,
    power: f64,
}

impl Wave {
    /// A packet more, its frame's mean square; the RMS (dBFS) of the second
    /// it completes.
    pub fn push(&mut self, power: f32) -> Option<f64> {
        self.packets += 1;
        self.power += f64::from(power);
        (self.packets == PACKETS).then(|| self.take())
    }

    /// The RMS of a last, shorter second.
    pub fn rest(&mut self) -> Option<f64> {
        (self.packets > 0).then(|| self.take())
    }

    fn take(&mut self) -> f64 {
        let one = std::mem::take(self);
        let db = 10.0 * (one.power / one.packets as f64).log10();
        round(db.max(REVIEW_SILENT_DB), 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_is_one_value_and_the_rest_another() {
        let mut wave = Wave::default();
        // A sine at half of full scale: -9.03 dB.
        for _ in 0..49 {
            assert_eq!(wave.push(0.125), None);
        }
        assert_eq!(wave.push(0.125), Some(-9.0));
        assert_eq!(wave.rest(), None);
        // Half of the time silent: 3 dB less.
        wave.push(0.125);
        wave.push(0.0);
        assert_eq!(wave.rest(), Some(-12.0));
        assert_eq!(wave.rest(), None);
    }

    #[test]
    fn silence_has_a_floor() {
        let mut wave = Wave::default();
        wave.push(0.0);
        assert_eq!(wave.rest(), Some(-100.0));
        wave.push(1e-11);
        assert_eq!(wave.rest(), Some(-100.0));
    }
}
