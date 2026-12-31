//! The key REC VOICE (#360, the owner's yes of 2026-12-29), pure: a tap makes
//! the hall silent and records the preacher's and the singers' microphones,
//! the next one ends it. The hub does it all; the key says how it stands, for how long, and why
//! it did not start or did not last. `components/voice.rs` draws it.

use fohmixer_proto::voice::{VoicePhase, VoicePress, VoiceState, VoiceWhy};

use super::review::show::length;

/// The key's name, and what it says while it waits for the second tap.
pub const LABEL: &str = "REC VOICE";
pub const AGAIN: &str = "TAP AGAIN";

/// How long an answer to a tap is shown, and a second tap waited for.
pub const SAID_MS: f64 = 4000.0;
/// A second tap sooner than this is the same finger's double tap.
pub const DOUBLE_MS: f64 = 500.0;

/// The hub's refusal of a tap on this page, and when it came (page clock).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Said {
    pub why: VoiceWhy,
    pub at: f64,
}

/// Why, in the key's narrow line.
fn words(why: VoiceWhy) -> &'static str {
    match why {
        VoiceWhy::Sure => "hall goes silent",
        VoiceWhy::Event => "event is on",
        VoiceWhy::Unknown => "event not known",
        VoiceWhy::Live => "no word from Live",
        VoiceWhy::Sound => "no sound came",
        VoiceWhy::Gaps => "sound has gaps",
        VoiceWhy::Disk => "disk trouble",
        VoiceWhy::Opened => "hall was opened",
        VoiceWhy::Left => "hall still muted",
    }
}

/// The narrow line has room for `hall silent` behind a time below this.
const LONG_MS: u64 = 100 * 60 * 1000;

/// What stands behind the running time.
fn recorded(state: &VoiceState, ms: u64) -> String {
    let says = if state.mics < state.of {
        format!("{}/{} mics", state.mics, state.of)
    } else if ms < LONG_MS {
        "hall silent".to_string()
    } else {
        "silent".to_string()
    };
    format!("{} {says}", length(ms))
}

/// How the key looks.
#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    /// Its `data-state`.
    pub state: &'static str,
    pub label: &'static str,
    /// Its second line; empty: none.
    pub sub: String,
}

/// `state` came `ago` ms ago.
pub fn look(state: &VoiceState, ago: f64, said: Option<VoiceWhy>, connected: bool) -> Look {
    let look = |state, sub: &str| Look {
        state,
        label: LABEL,
        sub: sub.to_string(),
    };
    if !connected {
        return look("unknown", "");
    }
    match (state.phase, said, state.why) {
        (VoicePhase::Starting, ..) => look("on", "muting hall"),
        (VoicePhase::Recording, ..) => {
            let ms = state.for_ms + ago.max(0.0) as u64;
            look("on", &recorded(state, ms))
        }
        (VoicePhase::Ending, _, None) => look("on", "opening hall"),
        (VoicePhase::Ending, _, Some(_)) => look("on", words(VoiceWhy::Left)),
        (VoicePhase::Off, Some(VoiceWhy::Sure), _) => Look {
            label: AGAIN,
            ..look("sure", words(VoiceWhy::Sure))
        },
        (VoicePhase::Off, Some(why), _) => look("refused", words(why)),
        (VoicePhase::Off, None, Some(why)) => look("ended", words(why)),
        (VoicePhase::Off, None, None) => look("off", ""),
    }
}

/// Whether the key stands in the column by itself: while anything of it is
/// under way, and until somebody read why the last one ended.
pub fn stands(state: &VoiceState) -> bool {
    state.phase != VoicePhase::Off || state.why.is_some()
}

/// What a tap `at` does; none: nothing (the same finger's double tap, or the
/// hall is being given back anyway).
pub fn press(state: &VoiceState, said: Option<Said>, at: f64) -> Option<VoicePress> {
    match (state.phase, said) {
        (VoicePhase::Starting | VoicePhase::Recording, _) => Some(VoicePress::Stop),
        (VoicePhase::Ending, _) => None,
        (VoicePhase::Off, Some(said)) if said.why == VoiceWhy::Sure => {
            (at - said.at >= DOUBLE_MS).then_some(VoicePress::Start { sure: true })
        }
        // What the last one left to say is read first.
        (VoicePhase::Off, None) if state.why.is_some() => Some(VoicePress::Stop),
        (VoicePhase::Off, _) => Some(VoicePress::Start { sure: false }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(phase: VoicePhase, for_ms: u64, why: Option<VoiceWhy>) -> VoiceState {
        VoiceState {
            phase,
            for_ms,
            why,
            ..VoiceState::default()
        }
    }

    #[test]
    fn the_key_says_how_the_recording_stands() {
        use VoicePhase::{Ending, Off, Recording, Starting};
        for (phase, why, said, shown) in [
            (Off, None, None, ("off", LABEL, "")),
            (Starting, None, None, ("on", LABEL, "muting hall")),
            (Recording, None, None, ("on", LABEL, "2:14 hall silent")),
            (Ending, None, None, ("on", LABEL, "opening hall")),
            (
                Ending,
                Some(VoiceWhy::Live),
                None,
                ("on", LABEL, "hall still muted"),
            ),
            (
                Off,
                Some(VoiceWhy::Opened),
                None,
                ("ended", LABEL, "hall was opened"),
            ),
            (
                Off,
                Some(VoiceWhy::Left),
                None,
                ("ended", LABEL, "hall still muted"),
            ),
            (
                Off,
                None,
                Some(VoiceWhy::Event),
                ("refused", LABEL, "event is on"),
            ),
            (
                Off,
                None,
                Some(VoiceWhy::Sure),
                ("sure", AGAIN, "hall goes silent"),
            ),
        ] {
            let look = look(&state(phase, 131_900, why), 2_100.0, said, true);
            assert_eq!((look.state, look.label, &look.sub[..]), shown);
        }
        let on = state(Recording, 0, None);
        assert_eq!(look(&on, 0.0, None, false).state, "unknown");
        assert_eq!(look(&on, -5.0, None, true).sub, "0:00 hall silent");
    }

    #[test]
    fn it_says_when_a_microphone_is_missing_and_has_room_for_hours() {
        let on = |mics, for_ms| VoiceState {
            mics,
            of: 6,
            ..state(VoicePhase::Recording, for_ms, None)
        };
        for (mics, ms, says) in [
            (6, 5_999_999, "99:59 hall silent"),
            (6, 6_000_000, "100:00 silent"),
            (5, 6_000_000, "100:00 5/6 mics"),
            (0, 4_000, "0:04 0/6 mics"),
        ] {
            assert_eq!(look(&on(mics, ms), 0.0, None, true).sub, says);
            assert!(says.len() <= 17);
        }
    }

    #[test]
    fn every_reason_fits_the_narrow_line() {
        use VoiceWhy::{Disk, Event, Gaps, Left, Live, Opened, Sound, Sure, Unknown};
        let all = [Sure, Event, Unknown, Live, Sound, Gaps, Disk, Opened, Left].map(words);
        for (at, one) in all.iter().enumerate() {
            assert!((1..=17).contains(&one.len()), "{one}");
            assert!(!all[..at].contains(one), "{one}");
        }
    }

    #[test]
    fn it_stands_in_the_column_until_all_is_over_and_read() {
        assert!(!stands(&VoiceState::default()));
        assert!(stands(&state(VoicePhase::Off, 0, Some(VoiceWhy::Sound))));
        for phase in [
            VoicePhase::Starting,
            VoicePhase::Recording,
            VoicePhase::Ending,
        ] {
            assert!(stands(&state(phase, 0, None)));
        }
    }

    #[test]
    fn a_tap_starts_ends_or_reads() {
        let start = |sure| Some(VoicePress::Start { sure });
        let off = VoiceState::default();
        let said = |why| Some(Said { why, at: 1_000.0 });
        assert_eq!(press(&off, None, 1_000.0), start(false));
        assert_eq!(press(&off, said(VoiceWhy::Sure), 1_499.0), None);
        assert_eq!(press(&off, said(VoiceWhy::Sure), 1_500.0), start(true));
        assert_eq!(press(&off, said(VoiceWhy::Event), 1_001.0), start(false));
        let ended = state(VoicePhase::Off, 0, Some(VoiceWhy::Sound));
        assert_eq!(press(&ended, None, 0.0), Some(VoicePress::Stop));
        assert_eq!(press(&ended, said(VoiceWhy::Sure), 2_000.0), start(true));
        for (phase, does) in [
            (VoicePhase::Starting, Some(VoicePress::Stop)),
            (VoicePhase::Recording, Some(VoicePress::Stop)),
            (VoicePhase::Ending, None),
        ] {
            assert_eq!(press(&state(phase, 0, None), None, 0.0), does);
        }
    }
}
