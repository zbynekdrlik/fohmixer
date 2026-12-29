//! A recording played in the hall (#344): the hub puts it into a slot of a
//! track in the master Live, from where it goes the band's way to the PA. The
//! page asks with [`HallAsk`] (`ClientMsg::Hall`), the hub tells every page
//! with [`HallState`] (`ServerMsg::Hall`), at attach and at every change.
//!
//! One page holds the hall: the last one that opened a recording. When it
//! goes while somebody looks at it, the sound ends; a hidden page's song
//! plays on, and the page takes it up again ([`HallAsk::Back`]). A page that
//! is left tells the hub so without a socket too ([`OFF`]).

use serde::{Deserialize, Serialize};

use crate::sectors::StripRef;

/// `POST` of a [`HallEnd`]: the hall is given back.
pub const OFF: &str = "/api/review/hall/off";

/// The hold that ends ([`HallState::run`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HallEnd {
    pub run: u64,
}

/// What a page asks of the hall. Play, pause and a place count only from the
/// page that holds it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "ask")]
pub enum HallAsk {
    /// This recording from `at_ms` on; the page holds the hall from now on,
    /// whoever held it before. `play`: it sounds as soon as it is ready.
    Open {
        file: String,
        at_ms: u64,
        play: bool,
    },
    Play,
    Pause,
    /// Go on from there.
    Place {
        at_ms: u64,
    },
    /// The page has a new socket and held the hall before
    /// ([`HallState::run`]): it holds it again, if nobody else does.
    Back {
        run: u64,
    },
    /// The hall is given back by the page that holds it, or that did with a
    /// socket before: then `run` says what it held.
    Off {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        run: Option<u64>,
    },
}

/// Whether a recording sounds in the hall.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HallPhase {
    /// No page holds the hall.
    #[default]
    Off,
    /// The recording is being made ready.
    Loading,
    Playing,
    Paused,
}

/// Why the hall was refused, or why its sound ended before the song's end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HallWhy {
    /// The band's Live plays.
    Band,
    /// The band's Live does not say whether it plays.
    BandUnknown,
    /// Somebody speaks.
    Speech,
    /// The band is heard.
    Music,
    /// Nobody can say yet whether the hall is quiet.
    Unheard,
    /// The master Live does not answer.
    Master,
    /// The recording could not be made ready.
    File,
    /// The master Live did not take the recording: its track is not there,
    /// or it did something else than asked.
    Refused,
    /// Another page took the hall.
    Taken,
    /// The hub heard nothing of this page any more.
    Gone,
}

/// Where the hall stands, told to one page.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HallState {
    pub phase: HallPhase,
    /// Every opened recording has another one, also after the hub's restart;
    /// none with [`HallPhase::Off`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<u64>,
    /// The recording; none with [`HallPhase::Off`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// Its place when this was said; it goes on from there while it plays.
    #[serde(default)]
    pub at_ms: u64,
    /// This page holds it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mine: bool,
    /// The strip of the PA it is played through; none: the surface has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strip: Option<StripRef>,
    /// Told once, to the page it is about: why it was refused, or why it no
    /// longer holds the hall.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<HallWhy>,
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn ask(ask: &HallAsk) -> Value {
        serde_json::to_value(ask).unwrap()
    }

    #[test]
    fn what_a_page_asks_reads_back() {
        let open = HallAsk::Open {
            file: "song-2026-12-27-091500123".into(),
            at_ms: 4_200,
            play: true,
        };
        assert_eq!(
            ask(&open),
            json!({"ask": "open", "file": "song-2026-12-27-091500123", "at_ms": 4200, "play": true})
        );
        assert_eq!(ask(&HallAsk::Play), json!({"ask": "play"}));
        assert_eq!(ask(&HallAsk::Pause), json!({"ask": "pause"}));
        assert_eq!(
            ask(&HallAsk::Place { at_ms: 7 }),
            json!({"ask": "place", "at_ms": 7})
        );
        assert_eq!(ask(&HallAsk::Off { run: None }), json!({"ask": "off"}));
        let off = HallAsk::Off { run: Some(9) };
        assert_eq!(ask(&off), json!({"ask": "off", "run": 9}));
        assert_eq!(
            ask(&HallAsk::Back { run: 9 }),
            json!({"ask": "back", "run": 9})
        );
        assert_eq!(
            serde_json::to_value(HallEnd { run: 9 }).unwrap(),
            json!({"run": 9})
        );
        assert_eq!(serde_json::from_value::<HallAsk>(ask(&open)).unwrap(), open);
    }

    #[test]
    fn the_state_says_only_what_there_is_to_say() {
        let off = HallState::default();
        assert_eq!(
            serde_json::to_value(&off).unwrap(),
            json!({"phase": "off", "at_ms": 0})
        );
        assert_eq!(
            serde_json::from_value::<HallState>(json!({"phase": "off"})).unwrap(),
            off
        );
        let playing = HallState {
            phase: HallPhase::Playing,
            run: Some(9),
            file: Some("song-1".into()),
            at_ms: 61_500,
            mine: true,
            strip: Some(StripRef {
                instance: "master".into(),
                label: "PA".into(),
            }),
            why: Some(HallWhy::BandUnknown),
        };
        let told = json!({"phase": "playing", "run": 9, "file": "song-1", "at_ms": 61500, "mine": true,
            "strip": {"instance": "master", "label": "PA"}, "why": "band_unknown"});
        assert_eq!(serde_json::to_value(&playing).unwrap(), told);
        assert_eq!(serde_json::from_value::<HallState>(told).unwrap(), playing);
    }
}
