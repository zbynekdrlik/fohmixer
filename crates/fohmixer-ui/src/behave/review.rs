//! The review's page (#320, the owner's approved mockup
//! `docs/mockups/service-review-v2.html`; #344: `review-tidy-v1.html`), decided: what the worship leader
//! sees and hears at any moment of a recording, all of it from the
//! recording's own history (`fohmixer_proto::review::history::History`) and
//! one time, the player's.
//!
//! - `heard`: how loud the recording is played, so it sounds as in the hall.
//! - `view`: the strips the page has: heard on the recording, and not hidden.
//! - `by`: who set a fader last.
//! - `changed`: what the engineer had away from the automation, a line a
//!   fader.
//! - `causes`: what else made the sound: the mics, the backing tracks.
//! - `strips`: the app's own strips made from the history, and their values.
//! - `show`: the words, the wave, the days and the bar.
//! - `song`: an open song, all of the above made once.
//! - `scrub`: the finger on the wave.
//! - `asks`: the page's questions to the hub and its answers.

pub mod asks;
pub mod by;
pub mod causes;
pub mod changed;
pub mod heard;
pub mod scrub;
pub mod show;
pub mod song;
pub mod strips;
pub mod view;

#[cfg(test)]
pub(crate) mod fixture {
    //! A history as the hub writes one, from its changes.

    use fohmixer_proto::review::history::History;
    use serde_json::{Value, json};

    /// Playing at 120 bpm from beat 64, the first beat of its song; `path`
    /// from the band's return over the tapped track to the PA, `strips` with
    /// their first volume.
    pub fn history(strips: &[(&str, f64)], lines: &[Value]) -> History {
        let strip = |(label, volume): &(&str, f64)| {
            json!({"instance": "band", "track": label, "label": label, "kind": "standard",
                "volume": volume, "mute": false})
        };
        let way = |instance: &str, track: &str| json!({"instance": instance, "track": track, "volume": 0.85, "mute": false});
        let head = json!({"v": 1, "hub": "2.2.0", "started_ms": 1_797_753_600_400_u64,
            "song": {"number": 12, "name": "First Song", "start": 64.0},
            "mark": {"t": 0, "beat": 64.0, "tempo": 120.0, "playing": true},
            "path": [way("band", "To Hall"), way("master", "Band In"), way("master", "PA")],
            "tap": 1,
            "strips": strips.iter().map(strip).collect::<Vec<_>>()});
        let lines: Vec<String> = lines.iter().map(Value::to_string).collect();
        History::read(&format!("{head}\n{}", lines.join("\n"))).unwrap()
    }

    /// A line of one volume's change.
    pub fn volume(t: u64, strip: usize, v: f64, by: &str) -> Value {
        json!({"t": t, "c": [{"strip": strip, "p": "volume", "v": v, "by": by}]})
    }

    /// A line of one change on the mix's way.
    pub fn way(t: u64, path: usize, part: &str, v: &Value) -> Value {
        json!({"t": t, "c": [{"path": path, "p": part, "v": v, "by": "live"}]})
    }
}
