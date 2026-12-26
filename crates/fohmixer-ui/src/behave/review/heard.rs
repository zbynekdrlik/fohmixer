//! How loud a recording is played: its sound was taken before the fader and
//! the mute of the tapped track, so those, and those of every track behind
//! it on the way to the hall, are applied here, each as it stood at that
//! moment.

use fohmixer_proto::review::history::{History, Values};
use fohmixer_proto::volume::value2db;

/// The gain from each moment to the next, 0 to 1.
#[derive(Debug, Clone, PartialEq)]
pub struct Heard(Vec<(u64, f64)>);

impl Heard {
    /// The way behind the tap. A fader over 0 dB would clip in the player, so
    /// the whole song is played lower by its loudest moment over 0 dB: what
    /// was louder than what stays as it was.
    pub fn of(history: &History) -> Self {
        let way = history.path.get(history.head.tap..).unwrap_or_default();
        let mut times: Vec<u64> = way.iter().flat_map(times_of).collect();
        times.push(0);
        times.sort_unstable();
        times.dedup();
        let passed = |t: u64| way.iter().map(|values| passes(values, t)).product::<f64>();
        let steps: Vec<(u64, f64)> = times.into_iter().map(|t| (t, passed(t))).collect();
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
mod tests {
    use fohmixer_proto::volume::volume_of;
    use serde_json::json;

    use super::*;
    use crate::behave::review::fixture::{history, way};

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-3, "{a} is not {b}");
    }

    #[test]
    fn the_faders_behind_the_tap_are_heard_and_the_one_before_it_is_not() {
        let heard = Heard::of(&history(
            &[],
            &[
                // Before the tap: in the sound already.
                way(1_000, 0, "volume", &json!(volume_of(-20.0))),
                way(2_000, 1, "volume", &json!(volume_of(-6.0))),
                way(3_000, 2, "volume", &json!(volume_of(-14.0))),
            ],
        ));
        close(heard.at(0), 1.0);
        close(heard.at(1_999), 1.0);
        close(heard.at(2_000), 0.5012);
        close(heard.at(2_999), 0.5012);
        // Both together: -20 dB.
        close(heard.at(3_000), 0.1);
        close(heard.at(900_000), 0.1);
    }

    #[test]
    fn a_mute_behind_the_tap_is_silence_until_it_opens() {
        let heard = Heard::of(&history(
            &[],
            &[
                way(1_000, 0, "mute", &json!(true)),
                way(2_000, 2, "mute", &json!(true)),
                way(3_000, 2, "mute", &json!(false)),
            ],
        ));
        let at: Vec<f64> = [0, 1_000, 2_000, 2_999, 3_000]
            .map(|t| heard.at(t))
            .to_vec();
        assert_eq!(at, [1.0, 1.0, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn a_fader_all_the_way_down_is_silence() {
        let heard = Heard::of(&history(&[], &[way(5, 1, "volume", &json!(0.0))]));
        assert_eq!((heard.at(4), heard.at(5)), (1.0, 0.0));
    }

    #[test]
    fn a_song_over_0_db_is_played_lower_as_a_whole() {
        let louder = json!(volume_of(3.0));
        let heard = Heard::of(&history(&[], &[way(1_000, 2, "volume", &louder)]));
        close(heard.at(0), 0.7079);
        close(heard.at(1_000), 1.0);
    }

    #[test]
    fn a_live_that_went_away_kept_its_faders() {
        let null = json!(null);
        let heard = Heard::of(&history(
            &[],
            &[
                way(1_000, 1, "volume", &json!(volume_of(-20.0))),
                way(2_000, 1, "volume", &null),
                way(3_000, 2, "mute", &json!(true)),
                way(4_000, 2, "mute", &null),
            ],
        ));
        close(heard.at(2_000), 0.1);
        assert_eq!(heard.at(4_000), 0.0);
    }

    #[test]
    fn nothing_known_of_the_way_is_as_recorded() {
        let mut history = history(&[], &[]);
        history.head.tap = 3;
        assert_eq!(Heard::of(&history).at(7), 1.0);
        assert_eq!(Heard(Vec::new()).at(7), 1.0);
    }
}
