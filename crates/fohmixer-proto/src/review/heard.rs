//! How loud a recording is played: its sound was taken before the fader and
//! the mute of the tapped track, so those, and those of every track behind
//! it on the way to the hall, are applied here, each as it stood at that
//! moment. The page's own player and the hall's file (#344) go by it.

use super::history::{History, Values};
use crate::volume::value2db;

/// The gain from each moment to the next.
#[derive(Debug, Clone, PartialEq)]
pub struct Heard(Vec<(u64, f64)>);

impl Heard {
    /// The way behind the tap as it stood, over 0 dB too (up to +6 dB a
    /// fader): the hall is given the song as loud as on the day.
    pub fn stood(history: &History) -> Self {
        let way = history.path.get(history.head.tap..).unwrap_or_default();
        let mut times: Vec<u64> = way.iter().flat_map(times_of).collect();
        times.push(0);
        times.sort_unstable();
        times.dedup();
        let passed = |t: u64| way.iter().map(|values| passes(values, t)).product::<f64>();
        Self(times.into_iter().map(|t| (t, passed(t))).collect())
    }

    /// The same, 0 to 1: a fader over 0 dB would clip in a player, so the
    /// whole song is played lower by its loudest moment over 0 dB: what was
    /// louder than what stays as it was.
    pub fn of(history: &History) -> Self {
        let Self(steps) = Self::stood(history);
        let loudest = steps.iter().map(|(_, gain)| *gain).fold(1.0, f64::max);
        Self(steps.into_iter().map(|(t, g)| (t, g / loudest)).collect())
    }

    pub fn at(&self, t: u64) -> f64 {
        let next = self.0.partition_point(|(from, _)| *from <= t);
        self.0[..next].last().map_or(1.0, |(_, gain)| *gain)
    }
}

fn times_of(values: &Values) -> Vec<u64> {
    let volumes = values.volume.steps().iter().map(|step| step.t);
    let mutes = values.mute.steps().iter().map(|step| step.t);
    volumes.chain(mutes).collect()
}

/// What a track lets through; one whose Live went away as it stood before.
fn passes(values: &Values, t: u64) -> f64 {
    if values.mute.held(t) == Some(true) {
        return 0.0;
    }
    values
        .volume
        .held(t)
        .map_or(1.0, |volume| 10_f64.powf(value2db(volume) / 20.0))
}

#[cfg(test)]
#[path = "heard/tests.rs"]
mod tests;
