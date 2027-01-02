//! A Live that is down, said in words (#178, the owner's approved mockup
//! `docs/mockups/live-down-v2.html`): each Live instance is `not running`
//! (the hub reports it offline), `no script` (#184 PR D: offline while
//! Live runs on the hub's PC, the hub's `script_missing`), has `no set`
//! (it answers, but no binding
//! of it the page holds resolves: a Live open with no set or still loading
//! one) or is `on`. A Live that has no set is not a fault of one binding,
//! so its bindings are not drawn red (I5 stays for a single bad binding
//! while that Live's set is loaded): they wait, dimmed, and the strips and
//! the column's foot say why, the strips also what to do. Nothing covers
//! any page.

use std::collections::BTreeMap;

use crate::store::{InstanceView, SlotClass};

/// What the page says about one Live instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveWord {
    /// The hub reports the instance offline: Live is not running (or its
    /// FohMixer script is not loaded).
    NotRunning,
    /// The hub reports the instance offline while Live runs on its PC for
    /// a minute (#184 PR D, spec §6.5: `script missing`, a Live update
    /// replaced the script's folder). Drawn as `NotRunning` (`off`).
    ScriptMissing,
    /// A mixer in the Live's place is there and does not play (#385): it
    /// says why itself. Drawn as `NotRunning` (`off`).
    NotPlaying,
    /// Live answers, but no binding of it the page holds resolves.
    NoSet,
    /// Live answers and its set is there.
    On,
}

impl LiveWord {
    /// The strip's and the foot line's `data-live`.
    pub fn name(self) -> &'static str {
        match self {
            Self::NotRunning | Self::ScriptMissing | Self::NotPlaying => "off",
            Self::NoSet => "noset",
            Self::On => "on",
        }
    }

    /// The foot line's word after the instance's name.
    pub fn word(self) -> &'static str {
        match self {
            Self::NotRunning => "not running",
            Self::ScriptMissing => "no script",
            Self::NotPlaying => "not playing",
            Self::NoSet => "no set",
            Self::On => "on",
        }
    }

    /// What to do about it, dim in a down strip's fader area (#178, the
    /// main session's ruling: the column's foot keeps its height, so the
    /// hint lives on the strips; none while on). A Live that is not
    /// running is started on the PC it runs on: the MBC Live (instance
    /// `mbc`, the name its installer gives it) on the MBC PC, every other
    /// Live on the FOH PC (#184). With a mixer in the Live's place
    /// (`smixer` of its `view`) nothing says to start Live: smixer in the
    /// MBC Live's (#314), master-mixer in the master Live's (#385); one that
    /// does not play says why itself.
    pub fn hint<'a>(self, instance: &str, view: &'a InstanceView) -> Option<&'a str> {
        let mbc = instance == MBC_INSTANCE;
        match self {
            Self::NotPlaying => view.not_playing.as_deref(),
            Self::NotRunning if view.smixer && mbc => Some(SMIXER_NOT_RUNNING_HINT),
            Self::NotRunning if view.smixer => Some(MASTER_MIXER_NOT_RUNNING_HINT),
            Self::NoSet if view.smixer && mbc => Some(SMIXER_NO_TRACKS_HINT),
            Self::NoSet if view.smixer => Some(MASTER_MIXER_NO_TRACKS_HINT),
            Self::NotRunning if mbc => Some(MBC_NOT_RUNNING_HINT),
            Self::NotRunning => Some(NOT_RUNNING_HINT),
            Self::ScriptMissing => Some(SCRIPT_MISSING_HINT),
            Self::NoSet => Some(NO_SET_HINT),
            Self::On => None,
        }
    }

    /// Whether this Live's bindings that do not resolve are quiet (waiting,
    /// dimmed) rather than red: I5's red is for a single bad binding while
    /// the Live's set is loaded, never for a Live that is down (#178: a hub
    /// started while the Lives were down drew the `+CTRL` rail buttons and
    /// TechAlert's frame red).
    pub fn quiets(self) -> bool {
        self != Self::On
    }

    /// The word a strip of this Live shows under its name (none while on).
    pub fn strip_word(self) -> Option<&'static str> {
        match self {
            Self::NotRunning => Some("NOT RUNNING"),
            Self::ScriptMissing => Some("NO SCRIPT"),
            Self::NotPlaying => Some("NOT PLAYING"),
            Self::NoSet => Some("NO SET"),
            Self::On => None,
        }
    }
}

/// Whether a binding's target tells whether the set is there: only a
/// name the set gave (`tracks[name=Vox 1]`) does. An empty Live has the
/// song itself, the master track and the default template's tracks and
/// returns, so a binding by index resolves there too, as do the song's own
/// properties (the transport).
pub fn judges_set(target: &str) -> bool {
    target.contains("[name=")
}

/// What the page's wanted slots of one instance hold: any with Live's
/// value (fresh or stale), any whose binding does not resolve, any still
/// waiting for the hub's first answer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Seen {
    pub resolved: bool,
    pub unresolved: bool,
    pub waiting: bool,
}

impl Seen {
    /// The slots' classes seen together.
    pub fn of(classes: impl IntoIterator<Item = SlotClass>) -> Self {
        let mut seen = Self::default();
        for class in classes {
            match class {
                SlotClass::Resolved => seen.resolved = true,
                SlotClass::Unresolved => seen.unresolved = true,
                SlotClass::Waiting => seen.waiting = true,
            }
        }
        seen
    }

    /// No set: something does not resolve, nothing does, and nothing still
    /// waits (at a page's first load the first answer can be a single bad
    /// binding's error while the set's values are still on their way).
    fn no_set(self) -> bool {
        self.unresolved && !self.resolved && !self.waiting
    }
}

/// Whether a slot of a Live that turned from `before` to `after` can change
/// that Live's `word`: only a change of class can, and a value can only end
/// a missing set (a Live whose set is there stays so), so the values of a
/// page's first load judge nothing.
pub fn rejudges(word: Option<LiveWord>, before: Option<SlotClass>, after: SlotClass) -> bool {
    before != Some(after) && (after != SlotClass::Resolved || word == Some(LiveWord::NoSet))
}

/// One instance's word: none while the page has no hub connection (the
/// close marks every instance offline, which is no news of Live; the
/// dropout counter says the link is down) or before the hub reported the
/// instance (`view` none). An offline instance whose script the hub says is
/// missing (#184 PR D) is `ScriptMissing`, a mixer that is there and says
/// why it does not play (#385) is `NotPlaying`.
pub fn live_word(connected: bool, view: Option<&InstanceView>, seen: Seen) -> Option<LiveWord> {
    if !connected {
        return None;
    }
    let view = view?;
    Some(match view.online {
        false if view.not_playing.is_some() => LiveWord::NotPlaying,
        false if view.script_missing => LiveWord::ScriptMissing,
        false => LiveWord::NotRunning,
        true if seen.no_set() => LiveWord::NoSet,
        true => LiveWord::On,
    })
}

/// The hint while a Live of the FOH PC is not running (the mockup's words).
pub const NOT_RUNNING_HINT: &str = "Start Live on the FOH PC. The faders come back by themselves.";

/// The MBC Live's instance name (fixed by its installer, `FohmixerMbc.ps1`).
pub const MBC_INSTANCE: &str = "mbc";

/// The hint while the MBC Live is not running: it runs on the MBC PC (#184).
pub const MBC_NOT_RUNNING_HINT: &str =
    "Start Live on the MBC PC. The faders come back by themselves.";

/// The hint while smixer, in the MBC Live's place, does not answer (#314).
pub const SMIXER_NOT_RUNNING_HINT: &str =
    "Start smixer on the MBC PC. The faders come back by themselves.";

/// The hint while smixer answers without the page's tracks (#314).
pub const SMIXER_NO_TRACKS_HINT: &str = "smixer has none of these tracks.";

/// The hint while master-mixer, in the master Live's place, does not answer
/// (#385).
pub const MASTER_MIXER_NOT_RUNNING_HINT: &str =
    "Start master-mixer on the FOH PC. The faders come back by themselves.";

/// The hint while master-mixer answers without the page's strips (#385).
pub const MASTER_MIXER_NO_TRACKS_HINT: &str = "master-mixer has none of these strips.";

/// The hint while Live runs without its FohMixer script (#184 PR D).
pub const SCRIPT_MISSING_HINT: &str =
    "Live runs without the FohMixer script. Run the install again.";

/// The hint while a Live answers with no set.
pub const NO_SET_HINT: &str = "Open the set in Live.";

/// The Lives the column's foot names (#184, spec C8, mockup v3): every
/// Live this hub holds, and a mixer in the place of one of them (#385);
/// another hub's (`linked`, the FOH hub's `mbc`), and smixer in its place,
/// only when the hub holds none itself (an MBC login on the FOH hub). A
/// linked Live that is down says so on its own strips.
pub fn foot_lives(instances: &BTreeMap<String, InstanceView>) -> Vec<String> {
    let here =
        |name: &str, view: &InstanceView| !view.linked || (view.smixer && name != MBC_INSTANCE);
    let own: Vec<String> = instances
        .iter()
        .filter(|(name, view)| here(name, view))
        .map(|(name, _)| name.clone())
        .collect();
    if own.is_empty() {
        instances.keys().cloned().collect()
    } else {
        own
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(linked: bool) -> InstanceView {
        InstanceView {
            online: true,
            busy: false,
            set_name: String::new(),
            linked,
            script_missing: false,
            smixer: false,
            not_playing: None,
        }
    }

    /// As the hub reports an instance, its script missing or not.
    fn reported(online: bool, script_missing: bool) -> InstanceView {
        InstanceView {
            online,
            script_missing,
            ..InstanceView::default()
        }
    }

    fn on(script_missing: bool) -> InstanceView {
        reported(true, script_missing)
    }

    fn off(script_missing: bool) -> InstanceView {
        reported(false, script_missing)
    }

    fn live() -> InstanceView {
        InstanceView::default()
    }

    /// A mixer that is no Live in its place.
    fn mixer() -> InstanceView {
        InstanceView {
            smixer: true,
            ..InstanceView::default()
        }
    }

    /// One that is there and does not play.
    fn silent() -> InstanceView {
        InstanceView {
            not_playing: Some("no sound card".to_string()),
            ..mixer()
        }
    }

    #[test]
    fn the_foot_names_this_hubs_lives_and_a_linked_one_only_alone() {
        let all: BTreeMap<String, InstanceView> = [
            ("band".to_string(), view(false)),
            ("master".to_string(), view(false)),
            ("mbc".to_string(), view(true)),
        ]
        .into();
        assert_eq!(foot_lives(&all), ["band", "master"]);
        let alone: BTreeMap<String, InstanceView> = [("mbc".to_string(), view(true))].into();
        assert_eq!(foot_lives(&alone), ["mbc"]);
        let local: BTreeMap<String, InstanceView> = [("mbc".to_string(), view(false))].into();
        assert_eq!(foot_lives(&local), ["mbc"]);
        assert!(foot_lives(&BTreeMap::new()).is_empty());
        // #385: a mixer in the master Live's place is this hall's own, smixer
        // in the MBC Live's is not.
        let linked = |view: InstanceView| InstanceView {
            linked: true,
            ..view
        };
        let mixers: BTreeMap<String, InstanceView> = [
            ("band".to_string(), live()),
            ("master".to_string(), linked(mixer())),
            ("mbc".to_string(), linked(mixer())),
        ]
        .into();
        assert_eq!(foot_lives(&mixers), ["band", "master"]);
    }

    const NONE: Seen = Seen {
        resolved: false,
        unresolved: false,
        waiting: false,
    };
    const ERRORS: Seen = Seen {
        resolved: false,
        unresolved: true,
        waiting: false,
    };
    const VALUES: Seen = Seen {
        resolved: true,
        unresolved: false,
        waiting: false,
    };
    const BOTH: Seen = Seen {
        resolved: true,
        unresolved: true,
        waiting: false,
    };
    const ERRORS_WAITING: Seen = Seen {
        resolved: false,
        unresolved: true,
        waiting: true,
    };

    #[test]
    fn no_hub_connection_or_no_report_says_nothing() {
        for seen in [NONE, ERRORS, VALUES, BOTH] {
            for online in [None, Some(false), Some(true)] {
                assert_eq!(
                    live_word(
                        false,
                        online.map(|online| reported(online, false)).as_ref(),
                        seen
                    ),
                    None
                );
            }
            assert_eq!(live_word(true, None, seen), None);
        }
    }

    #[test]
    fn an_offline_live_is_not_running_whatever_its_slots() {
        for seen in [NONE, ERRORS, VALUES, BOTH] {
            assert_eq!(
                live_word(true, Some(&off(false)), seen),
                Some(LiveWord::NotRunning)
            );
        }
    }

    #[test]
    fn an_offline_live_whose_script_is_missing_says_so_and_only_offline() {
        for seen in [NONE, ERRORS, VALUES, BOTH] {
            assert_eq!(
                live_word(true, Some(&off(true)), seen),
                Some(LiveWord::ScriptMissing)
            );
            // Online: the hub's word is stale, Live answers.
            assert_eq!(live_word(true, Some(&on(true)), VALUES), Some(LiveWord::On));
            // No hub connection or no report: nothing.
            assert_eq!(live_word(false, Some(&off(true)), seen), None);
            assert_eq!(live_word(true, None, seen), None);
        }
        assert_eq!(
            live_word(true, Some(&on(true)), ERRORS),
            Some(LiveWord::NoSet)
        );
    }

    #[test]
    fn an_online_live_has_no_set_only_while_nothing_resolves_and_something_does_not() {
        assert_eq!(
            live_word(true, Some(&on(false)), ERRORS),
            Some(LiveWord::NoSet)
        );
        // One binding resolved: the set is there; an error is a single bad
        // binding (I5, red).
        assert_eq!(live_word(true, Some(&on(false)), BOTH), Some(LiveWord::On));
        assert_eq!(
            live_word(true, Some(&on(false)), VALUES),
            Some(LiveWord::On)
        );
        // Everything still waits for Live: no news yet.
        assert_eq!(live_word(true, Some(&on(false)), NONE), Some(LiveWord::On));
        // A first error while others still wait: no verdict yet.
        assert_eq!(
            live_word(true, Some(&on(false)), ERRORS_WAITING),
            Some(LiveWord::On)
        );
    }

    #[test]
    fn the_slots_classes_seen_together() {
        use SlotClass::*;
        assert_eq!(Seen::of([]), NONE);
        assert_eq!(Seen::of([Unresolved, Unresolved]), ERRORS);
        assert_eq!(Seen::of([Resolved]), VALUES);
        assert_eq!(Seen::of([Unresolved, Resolved]), BOTH);
        assert_eq!(Seen::of([Waiting, Unresolved]), ERRORS_WAITING);
    }

    #[test]
    fn only_a_class_change_judges_and_a_value_only_ends_a_missing_set() {
        use LiveWord::*;
        use SlotClass::*;
        // No change of class: nothing to judge.
        assert!(!rejudges(Some(NoSet), Some(Unresolved), Unresolved));
        assert!(!rejudges(Some(On), Some(Resolved), Resolved));
        // A value: only for a Live with no set.
        assert!(rejudges(Some(NoSet), Some(Unresolved), Resolved));
        assert!(rejudges(Some(NoSet), Some(Waiting), Resolved));
        assert!(rejudges(Some(NoSet), None, Resolved));
        assert!(!rejudges(Some(On), Some(Waiting), Resolved));
        assert!(!rejudges(Some(NotRunning), Some(Waiting), Resolved));
        assert!(!rejudges(None, Some(Waiting), Resolved));
        // An error or a slot that waits again: always judged.
        assert!(rejudges(Some(On), Some(Waiting), Unresolved));
        assert!(rejudges(Some(On), Some(Resolved), Unresolved));
        assert!(rejudges(None, Some(Resolved), Waiting));
    }

    #[test]
    fn only_a_name_the_set_gave_tells_whether_a_set_is_there() {
        assert!(judges_set(
            "live_set tracks[name=Vox 1] mixer_device volume"
        ));
        assert!(judges_set("live_set return_tracks[name=A-Reverb #]"));
        assert!(judges_set(
            "live_set tracks[name=Drums #] devices[name=EQ] parameters 1"
        ));
        assert!(!judges_set("live_set tracks 3 devices 0"));
        assert!(!judges_set("live_set return_tracks 0"));
        assert!(!judges_set("live_set"));
        assert!(!judges_set("live_set master_track mixer_device volume"));
    }

    #[test]
    fn the_words_and_names() {
        assert_eq!(LiveWord::NotRunning.name(), "off");
        assert_eq!(LiveWord::ScriptMissing.name(), "off");
        assert_eq!(LiveWord::ScriptMissing.word(), "no script");
        assert_eq!(LiveWord::ScriptMissing.strip_word(), Some("NO SCRIPT"));
        assert_eq!(LiveWord::NoSet.name(), "noset");
        assert_eq!(LiveWord::On.name(), "on");
        assert_eq!(LiveWord::NotRunning.word(), "not running");
        assert_eq!(LiveWord::NoSet.word(), "no set");
        assert_eq!(LiveWord::On.word(), "on");
        assert_eq!(LiveWord::NotRunning.strip_word(), Some("NOT RUNNING"));
        assert_eq!(LiveWord::NoSet.strip_word(), Some("NO SET"));
        assert_eq!(LiveWord::On.strip_word(), None);
    }

    #[test]
    fn a_down_strip_says_what_to_do() {
        assert_eq!(
            LiveWord::NotRunning.hint("band", &live()),
            Some(NOT_RUNNING_HINT)
        );
        assert_eq!(
            LiveWord::ScriptMissing.hint("band", &live()),
            Some(SCRIPT_MISSING_HINT)
        );
        assert_eq!(
            SCRIPT_MISSING_HINT,
            "Live runs without the FohMixer script. Run the install again."
        );
        assert_eq!(LiveWord::NoSet.hint("band", &live()), Some(NO_SET_HINT));
        assert_eq!(LiveWord::On.hint("band", &live()), None);
        assert_eq!(
            NOT_RUNNING_HINT,
            "Start Live on the FOH PC. The faders come back by themselves."
        );
        assert_eq!(NO_SET_HINT, "Open the set in Live.");
    }

    #[test]
    fn a_not_running_live_is_started_on_the_pc_it_runs_on() {
        // #184: the MBC Live runs on the MBC PC; its down strips said FOH.
        assert_eq!(MBC_INSTANCE, "mbc");
        assert_eq!(
            MBC_NOT_RUNNING_HINT,
            "Start Live on the MBC PC. The faders come back by themselves."
        );
        assert_eq!(
            LiveWord::NotRunning.hint("mbc", &live()),
            Some(MBC_NOT_RUNNING_HINT)
        );
        assert_eq!(
            LiveWord::NotRunning.hint("band", &live()),
            Some(NOT_RUNNING_HINT)
        );
        assert_eq!(
            LiveWord::NotRunning.hint("master", &live()),
            Some(NOT_RUNNING_HINT)
        );
        // Only the not-running hint names a PC: the others are the same
        // for the MBC Live.
        assert_eq!(
            LiveWord::ScriptMissing.hint("mbc", &live()),
            Some(SCRIPT_MISSING_HINT)
        );
        assert_eq!(LiveWord::NoSet.hint("mbc", &live()), Some(NO_SET_HINT));
        assert_eq!(LiveWord::On.hint("mbc", &live()), None);
    }

    #[test]
    fn with_smixer_in_its_place_nothing_says_to_start_live() {
        // #314.
        assert_eq!(
            LiveWord::NotRunning.hint("mbc", &mixer()),
            Some("Start smixer on the MBC PC. The faders come back by themselves.")
        );
        assert_eq!(
            LiveWord::NoSet.hint("mbc", &mixer()),
            Some("smixer has none of these tracks.")
        );
        assert_eq!(LiveWord::On.hint("mbc", &mixer()), None);
    }

    #[test]
    fn a_mixer_that_is_there_and_does_not_play_says_why_itself() {
        // #385.
        for seen in [NONE, ERRORS, VALUES, BOTH] {
            let word = live_word(true, Some(&silent()), seen);
            assert_eq!(word, Some(LiveWord::NotPlaying));
        }
        assert_eq!(live_word(false, Some(&silent()), NONE), None);
        let plays = InstanceView {
            online: true,
            ..silent()
        };
        assert_eq!(live_word(true, Some(&plays), VALUES), Some(LiveWord::On));
        let word = LiveWord::NotPlaying;
        assert_eq!(word.hint("master", &silent()), Some("no sound card"));
        assert_eq!((word.name(), word.word()), ("off", "not playing"));
        assert_eq!(word.strip_word(), Some("NOT PLAYING"));
        assert!(word.quiets());
    }

    #[test]
    fn a_mixer_in_the_masters_place_is_started_on_the_foh_pc() {
        // #385.
        assert_eq!(
            LiveWord::NotRunning.hint("master", &mixer()),
            Some("Start master-mixer on the FOH PC. The faders come back by themselves.")
        );
        assert_eq!(
            LiveWord::NoSet.hint("master", &mixer()),
            Some("master-mixer has none of these strips.")
        );
        assert_eq!(LiveWord::On.hint("master", &mixer()), None);
    }

    #[test]
    fn a_down_live_is_never_red_only_a_live_that_is_on_is() {
        // #178: a hub started while the Lives were down drew the `+CTRL`
        // rail buttons and TechAlert's frame red.
        assert!(LiveWord::NotRunning.quiets());
        assert!(LiveWord::ScriptMissing.quiets());
        assert!(LiveWord::NoSet.quiets());
        assert!(!LiveWord::On.quiets());
    }
}
