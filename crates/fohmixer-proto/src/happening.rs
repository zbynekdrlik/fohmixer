//! What goes on in the hall (#334), as the hub gives it to other programs:
//! `GET /api/happening` sends one [`Happening`] as JSON at every change and
//! once a second.

use serde::{Deserialize, Serialize};

/// Somebody speaks, the band plays, or neither: also a video, a countdown,
/// applause, and a hub that has just started.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HappeningKind {
    Speech,
    Music,
    #[default]
    None,
}

/// A strip it is judged by.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HappeningSource {
    pub instance: String,
    pub label: String,
    /// Not muted; none: not known (its mixer is offline).
    pub open: Option<bool>,
    /// Heard after its fader and mute.
    pub sounds: bool,
}

/// Where the band's Live set stands. It may run on with the band silent.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HappeningBand {
    pub plays: Option<bool>,
    /// The number of the song at the playhead; none outside every song.
    pub song: Option<u16>,
    /// The playhead's place in the song, in beats.
    pub beat: Option<f64>,
}

/// The service's scene as its button was pressed; it says nothing of what
/// is heard.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HappeningScene {
    pub name: String,
    /// When it came (UTC ms).
    pub since_ms: i64,
}

/// The state, and what it was judged by.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Happening {
    pub kind: HappeningKind,
    /// Since when (UTC ms).
    pub since_ms: i64,
    /// When this was said (UTC ms).
    pub at_ms: i64,
    /// The speaking microphones.
    pub speech: Vec<HappeningSource>,
    /// The band's sums.
    pub music: Vec<HappeningSource>,
    pub band: HappeningBand,
    /// None: no scene came since the hub's start.
    pub scene: Option<HappeningScene>,
}

/// `/api/status` `happening`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HappeningStatus {
    /// The hub has the token that opens `GET /api/happening`.
    pub token: bool,
    /// How many read it now.
    pub readers: u64,
    /// The configured strips the served layout has no loudness point for.
    pub missing: Vec<String>,
    pub last: Happening,
}

impl Happening {
    /// Whether `self` tells more than `old` did: anything but the time and
    /// the playhead's place, which always move.
    pub fn is_news(&self, old: &Happening) -> bool {
        let still = |h: &Happening| Happening {
            at_ms: 0,
            band: HappeningBand {
                beat: None,
                ..h.band.clone()
            },
            ..h.clone()
        };
        still(self) != still(old)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one() -> Happening {
        Happening {
            kind: HappeningKind::Speech,
            since_ms: 1000,
            at_ms: 2000,
            speech: vec![HappeningSource {
                instance: "mbc".into(),
                label: "Hand1".into(),
                open: Some(true),
                sounds: true,
            }],
            music: Vec::new(),
            band: HappeningBand {
                plays: Some(true),
                song: Some(7),
                beat: Some(12.5),
            },
            scene: Some(HappeningScene {
                name: "chvaly".into(),
                since_ms: 500,
            }),
        }
    }

    #[test]
    fn its_json_is_what_readers_were_told() {
        assert_eq!(
            serde_json::to_value(one()).unwrap(),
            serde_json::json!({
                "kind": "speech", "since_ms": 1000, "at_ms": 2000,
                "speech": [{"instance": "mbc", "label": "Hand1", "open": true, "sounds": true}],
                "music": [],
                "band": {"plays": true, "song": 7, "beat": 12.5},
                "scene": {"name": "chvaly", "since_ms": 500},
            })
        );
        let start = serde_json::to_value(Happening::default()).unwrap();
        assert_eq!(start["kind"], "none");
        assert_eq!(start["scene"], serde_json::Value::Null);
        assert_eq!(serde_json::to_value(HappeningKind::Music).unwrap(), "music");
    }

    #[test]
    fn the_time_and_the_place_alone_are_no_news() {
        let old = one();
        let mut later = one();
        later.at_ms = 3000;
        later.band.beat = Some(14.0);
        assert!(!later.is_news(&old));
        let mut song = one();
        song.band.song = Some(8);
        assert!(song.is_news(&old));
        let mut mute = one();
        mute.speech[0].open = Some(false);
        assert!(mute.is_news(&old));
        let mut kind = one();
        kind.kind = HappeningKind::Music;
        assert!(kind.is_news(&old));
    }
}
