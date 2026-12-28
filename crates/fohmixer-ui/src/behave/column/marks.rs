//! The words of the marks (#348, the owner's approved
//! `docs/mockups/column-use-v1.html`): a row for each rule of the rail, its
//! name and what it does now, short enough for a column 118 px wide. A rule
//! that runs is calm text (`open`, `0 dB`, `C`); one the engineer took over
//! says `MAN` or `AUTO off`, one that waits or misses its tracks says that,
//! in the colour its button has for it. Read from what the button itself
//! shows ([`RailLook`]), so the two never disagree. Pure.

use fohmixer_proto::client::AutotuneState;

use crate::behave::autotune::{Shown, bad_count, has_problem, off_count, shown};
use crate::behave::rail::{Aut, RailLook, Rule};
use crate::store::Readiness;

/// The colour of a row's word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// Calm text: the rule at its work.
    Text,
    /// Dim: not known yet, or its Live is down.
    Dim,
    /// REVERB's lowered blue.
    Low,
    /// AUTOTUNE's lighter orange: some singers tune, some do not.
    Mixed,
    /// Yellow: a singer or the song map is not right.
    Warn,
    /// Red: the rule's tracks are not in the set.
    Broken,
}

impl Tone {
    /// Its `data-tone`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Dim => "dim",
            Self::Low => "low",
            Self::Mixed => "mixed",
            Self::Warn => "warn",
            Self::Broken => "broken",
        }
    }
}

/// A row of the marks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mark {
    /// What the rule does now.
    pub word: String,
    pub tone: Tone,
    /// Its light: the button's own.
    pub lit: bool,
}

/// The name of a rule in its row (its `data-rule` is `Rule::button`).
pub fn name(rule: Rule) -> &'static str {
    match rule {
        Rule::Stage => "STAGE",
        Rule::Reverb => "REVERB",
        Rule::Autotune => "TUNE",
    }
}

/// What a rule with its automatic mode off says.
const AUTO_OFF: &str = "AUTO off";

/// The row of `rule`, whose button shows `look` and is `ready`; `tune` is the
/// hub's word on AUTOTUNE.
pub fn mark(rule: Rule, ready: Readiness, look: &RailLook, tune: Option<&AutotuneState>) -> Mark {
    let (word, tone) = match ready {
        Readiness::Waiting => ("waiting".to_string(), Tone::Dim),
        Readiness::Unresolved => ("missing".to_string(), Tone::Broken),
        Readiness::Ready => match rule {
            Rule::Stage => (stage_word(look).to_string(), Tone::Text),
            Rule::Reverb => (reverb_word(look).to_string(), low_tone(look)),
            Rule::Autotune => (
                tune.map(tune_word).unwrap_or_default(),
                tune_tone(look, tune),
            ),
        },
    };
    Mark {
        word,
        tone,
        lit: ready == Readiness::Ready && look.lit,
    }
}

/// The stage mics: open or muted, by the rule or by hand.
fn stage_word(look: &RailLook) -> &'static str {
    match (look.aut, look.lit) {
        (Aut::Off, _) => AUTO_OFF,
        (Aut::Run, true) => "open",
        (Aut::Run, false) => "muted",
        (Aut::Held, true) => "MAN open",
        (Aut::Held, false) => "MAN mute",
    }
}

/// The reverbs: at the song level or 10 dB down, by the rule or by hand.
fn reverb_word(look: &RailLook) -> &'static str {
    match (look.aut, look.low) {
        (Aut::Off, false) => AUTO_OFF,
        (Aut::Run, false) => "0 dB",
        (Aut::Run, true) => "−10 dB",
        (Aut::Held, false) => "MAN 0 dB",
        (Aut::Off | Aut::Held, true) => "MAN −10",
    }
}

fn low_tone(look: &RailLook) -> Tone {
    if look.low { Tone::Low } else { Tone::Text }
}

/// AUTOTUNE: the key in force, and what keeps a singer from it.
fn tune_word(state: &AutotuneState) -> String {
    if !state.aut {
        return AUTO_OFF.to_string();
    }
    if state.song.is_none() {
        return "no song".to_string();
    }
    let Some(key) = &state.key else {
        return "no key".to_string();
    };
    let (bad, off) = (bad_count(state), off_count(state));
    if state.playing == Some(true) {
        if state.checking {
            return "checking".to_string();
        }
        if bad > 0 && shown(state) == Shown::Off {
            return "waiting".to_string();
        }
    }
    match (bad, off) {
        (0, 0) => key.clone(),
        (0, off) => format!("{key} · {off} off"),
        (bad, _) => format!("{key} · {bad} !"),
    }
}

/// Yellow with the button's `!` corner, else mixed while it is, else calm.
fn tune_tone(look: &RailLook, state: Option<&AutotuneState>) -> Tone {
    if has_problem(state) {
        Tone::Warn
    } else if look.mixed {
        Tone::Mixed
    } else {
        Tone::Text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::behave::autotune::autotune_look;
    use crate::behave::rail::{Fill, stage_look};
    use fohmixer_proto::client::{SingerState, TrackState};

    fn look(lit: bool, aut: Aut, low: bool) -> RailLook {
        RailLook {
            lit,
            aut,
            sub: None,
            low,
            mixed: false,
        }
    }

    fn row(rule: Rule, look: &RailLook) -> (String, Tone, bool) {
        let mark = mark(rule, Readiness::Ready, look, None);
        (mark.word, mark.tone, mark.lit)
    }

    #[test]
    fn stage_says_open_or_muted_and_who_did_it() {
        for (aut, lit, word) in [
            (Aut::Run, true, "open"),
            (Aut::Run, false, "muted"),
            (Aut::Held, true, "MAN open"),
            (Aut::Held, false, "MAN mute"),
            (Aut::Off, true, "AUTO off"),
            (Aut::Off, false, "AUTO off"),
        ] {
            let look = look(lit, aut, false);
            assert_eq!(row(Rule::Stage, &look), (word.to_string(), Tone::Text, lit));
        }
        // As its button: the mics open while Live plays are a tap's.
        let button = stage_look(Some(true), Some(true), Some(false), Fill::None, false);
        assert_eq!(row(Rule::Stage, &button).0, "MAN open");
    }

    #[test]
    fn reverb_says_its_level_in_the_lowered_blue_while_low() {
        for (aut, low, word, tone) in [
            (Aut::Run, false, "0 dB", Tone::Text),
            (Aut::Run, true, "−10 dB", Tone::Low),
            (Aut::Held, false, "MAN 0 dB", Tone::Text),
            (Aut::Held, true, "MAN −10", Tone::Low),
            (Aut::Off, false, "AUTO off", Tone::Text),
            (Aut::Off, true, "MAN −10", Tone::Low),
        ] {
            let look = look(!low, aut, low);
            assert_eq!(row(Rule::Reverb, &look), (word.to_string(), tone, !low));
        }
    }

    #[test]
    fn a_rule_that_is_not_ready_says_why_and_is_dark() {
        for rule in [Rule::Stage, Rule::Reverb, Rule::Autotune] {
            let look = look(true, Aut::Run, false);
            assert_eq!(
                mark(rule, Readiness::Waiting, &look, None),
                Mark {
                    word: "waiting".to_string(),
                    tone: Tone::Dim,
                    lit: false
                }
            );
            assert_eq!(
                mark(rule, Readiness::Unresolved, &look, None),
                Mark {
                    word: "missing".to_string(),
                    tone: Tone::Broken,
                    lit: false
                }
            );
        }
    }

    fn singer(track: TrackState, off: bool, key_ok: bool) -> SingerState {
        SingerState {
            id: "s1".to_string(),
            label: "S1".to_string(),
            stream: track,
            pa: track,
            off,
            key_ok,
            confirmed: key_ok,
            waiting: false,
            why: None,
        }
    }

    fn tuning(singers: Vec<SingerState>) -> AutotuneState {
        AutotuneState {
            aut: true,
            playing: Some(true),
            targets: Vec::new(),
            song: Some(31),
            key: Some("F".to_string()),
            checking: false,
            singers,
            map_problems: 0,
            map_changes: 0,
            map_keyed: 0,
            bar: None,
            change: None,
            map_texts: Vec::new(),
        }
    }

    fn tune_row(state: &AutotuneState) -> (String, Tone, bool) {
        let look = autotune_look(Some(state), Fill::None);
        let mark = mark(Rule::Autotune, Readiness::Ready, &look, Some(state));
        (mark.word, mark.tone, mark.lit)
    }

    #[test]
    fn tune_says_the_key_in_force() {
        let on = || singer(TrackState::Tune, false, true);
        let mut state = tuning(vec![on(), on()]);
        assert_eq!(tune_row(&state), ("F".to_string(), Tone::Text, true));
        // Stopped: the key still, the singers dry.
        state.playing = Some(false);
        state.singers = vec![singer(TrackState::Dry, false, true)];
        assert_eq!(tune_row(&state), ("F".to_string(), Tone::Text, false));
        state.key = None;
        assert_eq!(tune_row(&state).0, "no key");
        state.song = None;
        assert_eq!(tune_row(&state).0, "no song");
        state.aut = false;
        assert_eq!(tune_row(&state).0, "AUTO off");
    }

    #[test]
    fn tune_says_who_does_not_tune() {
        let on = || singer(TrackState::Tune, false, true);
        let off = singer(TrackState::Dry, true, true);
        let bad = singer(TrackState::Dry, false, false);
        let state = tuning(vec![on(), off.clone()]);
        assert_eq!(
            tune_row(&state),
            ("F · 1 off".to_string(), Tone::Mixed, false)
        );
        let state = tuning(vec![on(), off, bad.clone()]);
        assert_eq!(tune_row(&state), ("F · 1 !".to_string(), Tone::Warn, false));
        // Every singer off by hand: nobody waits.
        let state = tuning(vec![singer(TrackState::Dry, true, true)]);
        assert_eq!(tune_row(&state).0, "F · 1 off");
        // None tunes, and one is not right: it waits for its key.
        let mut state = tuning(vec![bad.clone()]);
        assert_eq!(tune_row(&state).0, "waiting");
        // While Live stands nobody tunes: the key, and the one not right.
        state.playing = Some(false);
        assert_eq!(tune_row(&state).0, "F · 1 !");
        let mut state = tuning(vec![on()]);
        state.checking = true;
        assert_eq!(tune_row(&state).0, "checking");
        state.playing = Some(false);
        assert_eq!(tune_row(&state).0, "F");
    }

    #[test]
    fn a_problem_of_the_song_map_is_yellow() {
        let mut state = tuning(vec![singer(TrackState::Tune, false, true)]);
        state.map_problems = 1;
        assert_eq!(tune_row(&state), ("F".to_string(), Tone::Warn, true));
    }

    #[test]
    fn names_and_tones_have_their_words() {
        assert_eq!(
            [Rule::Stage, Rule::Reverb, Rule::Autotune].map(name),
            ["STAGE", "REVERB", "TUNE"]
        );
        assert_eq!(
            [
                Tone::Text,
                Tone::Dim,
                Tone::Low,
                Tone::Mixed,
                Tone::Warn,
                Tone::Broken
            ]
            .map(Tone::name),
            ["text", "dim", "low", "mixed", "warn", "broken"]
        );
    }
}
