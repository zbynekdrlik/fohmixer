//! The key `REC VOICE` (#360): the preacher's handheld and the singers'
//! microphones recorded as they come while the hall is silent. The hub does it all
//! (`voice.rs` there), tells every page how it stands
//! ([`crate::client::ServerMsg::Voice`]) and answers a page's tap.

use serde::{Deserialize, Serialize};

/// `PUT` a [`VoicePress`]; the answer is a [`VoiceAnswer`].
pub const VOICE: &str = "/api/voice";

/// A page's tap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoicePress {
    /// Record. `sure`: although something sounds in the hall, or a person
    /// works in the sets.
    Start { sure: bool },
    /// The end of it; what the last one left to say is read.
    Stop,
}

/// How far it is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoicePhase {
    #[default]
    Off,
    /// The hall is being made silent.
    Starting,
    Recording,
    /// The hall is being given back; as long as Live does not take it.
    Ending,
}

/// Why it did not start, or why it ended before its time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoiceWhy {
    /// Something sounds in the hall, or a person works in the sets: the tap
    /// must come again.
    Sure,
    /// An event of the rig's plan, and the PA is open.
    Event,
    /// Nobody can say whether there is an event.
    Unknown,
    /// Live does not answer, or did not do what was asked.
    Live,
    /// No sound came, or it stopped.
    Sound,
    /// It is recorded, but not without a gap.
    Gaps,
    /// The disk is full, or did not take it.
    Disk,
    /// Somebody opened the hall.
    Opened,
    /// The hub was away for so long that the hall was left as it is.
    Left,
}

/// How it stands, as every page is told.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceState {
    pub phase: VoicePhase,
    /// How long it had been recording as this was said.
    #[serde(default)]
    pub for_ms: u64,
    /// While it records: the microphones that are heard, of those that
    /// should be.
    #[serde(default)]
    pub mics: u8,
    #[serde(default)]
    pub of: u8,
    /// With [`VoicePhase::Off`]: why the last one ended before its time,
    /// until somebody taps. With [`VoicePhase::Ending`]: why it takes so long.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<VoiceWhy>,
}

/// The answer to a tap.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceAnswer {
    pub state: VoiceState,
    /// Why nothing began; for this page alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<VoiceWhy>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_words_on_the_wire() {
        for (press, told) in [
            (
                VoicePress::Start { sure: true },
                json!({"start": {"sure": true}}),
            ),
            (VoicePress::Stop, json!("stop")),
        ] {
            assert_eq!(serde_json::to_value(press).unwrap(), told);
            assert_eq!(serde_json::from_value::<VoicePress>(told).unwrap(), press);
        }
        let answer = VoiceAnswer {
            state: VoiceState::default(),
            refused: Some(VoiceWhy::Sure),
        };
        let told =
            json!({"state": {"phase": "off", "for_ms": 0, "mics": 0, "of": 0}, "refused": "sure"});
        assert_eq!(serde_json::to_value(&answer).unwrap(), told);
        assert_eq!(serde_json::from_value::<VoiceAnswer>(told).unwrap(), answer);
        let state = VoiceState {
            phase: VoicePhase::Ending,
            for_ms: 5,
            mics: 4,
            of: 6,
            why: Some(VoiceWhy::Live),
        };
        let told = json!({"phase": "ending", "for_ms": 5, "mics": 4, "of": 6, "why": "live"});
        assert_eq!(serde_json::to_value(&state).unwrap(), told);
        assert_eq!(serde_json::from_value::<VoiceState>(told).unwrap(), state);
    }
}
