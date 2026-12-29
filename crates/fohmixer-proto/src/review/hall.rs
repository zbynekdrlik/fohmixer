//! A recording played in the hall (#344): the hub puts it into a slot of a
//! track in the master Live, from where it goes the band's way to the PA. The
//! page asks with [`HallAsk`] (`ClientMsg::Hall`), the hub tells every page
//! with [`HallState`] (`ServerMsg::Hall`), at attach and at every change.
//!
//! One page holds the hall: the last one that opened a recording. When it
//! goes while somebody looks at it, the sound ends; a hidden page's song
//! plays on, and the page takes it up again ([`HallAsk::Back`]).
//!
//! The page numbers its holds, no two of all pages alike ([`first_hold`]).
//! What makes silence reaches the hold it names and the page's ones before
//! it ([`reaches`]), and no other one, however late it comes. The page says
//! it without a socket too ([`HUSH`]): that of a page that slept is often
//! dead and still open.

use serde::{Deserialize, Serialize};

use crate::sectors::StripRef;

/// `POST` of a [`HallAsk::Pause`] or a [`HallAsk::Off`].
pub const HUSH: &str = "/api/review/hall/hush";

/// The bits of a hold's number that count the page's own ones.
const COUNT: u32 = 20;

/// The number that the holds of a page count on from. `page`: any number
/// that no other page has; its lowest 33 bits count.
pub fn first_hold(page: u64) -> u64 {
    // JSON's numbers are exact up to 53 bits in every reader.
    (page & ((1 << (53 - COUNT)) - 1)) << COUNT
}

/// Whether what a page says of `named` is of `hold` too: that one, or one
/// that the same page had before.
pub fn reaches(named: u64, hold: u64) -> bool {
    named >> COUNT == hold >> COUNT && hold <= named
}

/// What a page asks of the hall. Play and a place count only from the page
/// that holds it, a pause and an end from everywhere with the hold's number.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "ask")]
pub enum HallAsk {
    /// This recording from `at_ms` on; the page holds the hall from now on,
    /// whoever held it before. `play`: it sounds as soon as it is ready.
    Open {
        hold: u64,
        file: String,
        at_ms: u64,
        play: bool,
    },
    Play,
    Pause {
        hold: u64,
    },
    /// Go on from there.
    Place {
        at_ms: u64,
    },
    /// The page has a new socket: it goes on with this hold, if that is
    /// still there.
    Back {
        hold: u64,
    },
    /// The hall is given back.
    Off {
        hold: u64,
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
    /// The number its page gave it; none with [`HallPhase::Off`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold: Option<u64>,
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
            hold: 9,
            file: "song-2026-12-27-091500123".into(),
            at_ms: 4_200,
            play: true,
        };
        assert_eq!(
            ask(&open),
            json!({"ask": "open", "hold": 9, "file": "song-2026-12-27-091500123", "at_ms": 4200, "play": true})
        );
        assert_eq!(ask(&HallAsk::Play), json!({"ask": "play"}));
        assert_eq!(
            ask(&HallAsk::Place { at_ms: 7 }),
            json!({"ask": "place", "at_ms": 7})
        );
        for (of, name) in [
            (HallAsk::Pause { hold: 9 }, "pause"),
            (HallAsk::Off { hold: 9 }, "off"),
            (HallAsk::Back { hold: 9 }, "back"),
        ] {
            assert_eq!(ask(&of), json!({"ask": name, "hold": 9}));
        }
        assert_eq!(serde_json::from_value::<HallAsk>(ask(&open)).unwrap(), open);
    }

    #[test]
    fn a_page_reaches_its_own_holds_up_to_the_one_it_names() {
        let (page, other) = (first_hold(3), first_hold(4));
        assert_eq!(page, 3 << 20);
        for (named, hold, is) in [
            (page + 2, page + 2, true),
            (page + 2, page + 1, true),
            (page + 2, page + 3, false),
            (other + 2, page + 1, false),
            (page + 2, other + 1, false),
        ] {
            assert_eq!(reaches(named, hold), is, "{named} {hold}");
        }
        assert_eq!(first_hold(u64::MAX), (1 << 53) - (1 << 20));
        assert_eq!(first_hold(1 << 33), 0);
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
            hold: Some(9),
            file: Some("song-1".into()),
            at_ms: 61_500,
            mine: true,
            strip: Some(StripRef {
                instance: "master".into(),
                label: "PA".into(),
            }),
            why: Some(HallWhy::BandUnknown),
        };
        let told = json!({"phase": "playing", "hold": 9, "file": "song-1", "at_ms": 61500, "mine": true,
            "strip": {"instance": "master", "label": "PA"}, "why": "band_unknown"});
        assert_eq!(serde_json::to_value(&playing).unwrap(), told);
        assert_eq!(serde_json::from_value::<HallState>(told).unwrap(), playing);
    }
}
