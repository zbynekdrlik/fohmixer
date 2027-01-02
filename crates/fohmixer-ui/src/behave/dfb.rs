//! The key of dfb's module on a microphone's strip, right above SEL (#364,
//! #372; the owner's approved mockup `docs/mockups/dfb-key-v2.html`), and
//! the same switch in the channel's page (`dfb-key-v1.html`).
//!
//! Whether the module is on is Live's own `Amount`, so a hold answers at
//! once and a switch made in Live shows too; what it does meanwhile is the
//! hub's word, at most a second old.

use fohmixer_proto::dfb::{AT_ONCE, DfbDoes, DfbItem};

use crate::store::Slot;

/// What the key shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DfbLook {
    /// Live or the hub has not told yet.
    Unknown,
    Waits,
    Looks,
    /// What it takes away now, in tenths of a dB.
    Knows(u16),
    Off,
    /// Off, and as many others are on in its Live as may be.
    Full,
    /// On, and bypassed by its own switch in Live.
    Bypassed,
    Fails,
}

/// The two keys in the channel's page, in their order: OFF, then ON.
pub const KEYS: [bool; 2] = [false, true];

/// A key's word there.
pub fn word(on: bool) -> &'static str {
    if on { "ON" } else { "OFF" }
}

/// Whether the module is on, by its `Amount`; none until Live told it.
pub fn is_on(amount: Option<f64>) -> Option<bool> {
    amount.map(|a| a > 0.0)
}

/// The `Amount` that switches the module.
pub fn amount(on: bool) -> f64 {
    if on { 1.0 } else { 0.0 }
}

/// What a hold of the key switches the module to; none when it cannot: not
/// known yet, or one more may not be on.
pub fn wanted(on: Option<bool>, look: DfbLook) -> Option<bool> {
    on.filter(|_| look != DfbLook::Full).map(|on| !on)
}

/// What the key shows by the module's `Amount` and the hub's word. A module
/// just switched on still says `off` for up to a second: it waits.
pub fn look(slot: &Slot, item: Option<&DfbItem>) -> DfbLook {
    if matches!(slot, Slot::Error(_)) {
        return DfbLook::Fails;
    }
    match (is_on(slot.number()), item.map(|item| item.does)) {
        (Some(false), _) if item.is_some_and(|item| item.full) => DfbLook::Full,
        (Some(false), _) => DfbLook::Off,
        (None, _) | (_, None) => DfbLook::Unknown,
        (_, Some(DfbDoes::Waits | DfbDoes::Off)) => DfbLook::Waits,
        (_, Some(DfbDoes::Looks)) => DfbLook::Looks,
        (_, Some(DfbDoes::Knows { tenths })) => DfbLook::Knows(tenths),
        (_, Some(DfbDoes::Bypassed)) => DfbLook::Bypassed,
        (_, Some(DfbDoes::Fails)) => DfbLook::Fails,
    }
}

/// What it takes away, as the readouts write it: `−3.2`, and `0.0` while it
/// takes nothing.
fn taken(tenths: u16) -> String {
    let sign = if tenths == 0 { "" } else { "−" };
    format!("{sign}{}.{}", tenths / 10, tenths % 10)
}

impl DfbLook {
    /// The `data-state` of the key and of the part in the channel's page.
    pub fn name(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Waits => "waits",
            Self::Looks => "looks",
            Self::Knows(_) => "knows",
            Self::Off | Self::Full => "off",
            Self::Bypassed | Self::Fails => "fails",
        }
    }

    /// The key's small word under DFB.
    pub fn short(self) -> String {
        match self {
            Self::Unknown => "—".into(),
            Self::Waits => "WAIT".into(),
            Self::Looks => "LEARN".into(),
            Self::Knows(tenths) => taken(tenths),
            Self::Off => "OFF".into(),
            Self::Full => format!("MAX {AT_ONCE}"),
            Self::Bypassed | Self::Fails => "FAIL".into(),
        }
    }

    /// The same in the channel's page, beside its title.
    pub fn long(self) -> String {
        match self {
            Self::Unknown => "—".into(),
            Self::Waits => "WAITS".into(),
            Self::Looks => "LEARNING".into(),
            Self::Knows(tenths) => format!("WORKS · {} dB", taken(tenths)),
            Self::Off | Self::Full => "OFF".into(),
            Self::Bypassed => "BYPASSED".into(),
            Self::Fails => "NOT RUNNING".into(),
        }
    }

    /// One line under its two keys.
    pub fn note(self) -> &'static str {
        match self {
            Self::Unknown => "Nothing heard of the module yet.",
            Self::Waits => "The PA is silent or the microphone is off.",
            Self::Looks => "The PA plays, the hall is not known yet.",
            Self::Knows(_) => "Holds the ringing of this microphone.",
            Self::Off => "Switched off.",
            Self::Full => "No more may be on at a time. Switch another one off first.",
            Self::Bypassed => "ON, but Bypass is on in its window in Live.",
            Self::Fails => "ON, but the module does not answer.",
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn at(amount: f64) -> Slot {
        Slot::Value {
            value: json!(amount),
            display: None,
            at: 0.0,
        }
    }

    fn says(does: DfbDoes) -> DfbItem {
        DfbItem {
            instance: "master".into(),
            target: "live_set tracks 0".into(),
            does,
            full: false,
        }
    }

    fn shown(slot: &Slot, does: Option<DfbDoes>) -> DfbLook {
        look(slot, does.map(says).as_ref())
    }

    #[test]
    fn a_module_that_may_not_come_on_says_so_and_cannot_be_held_on() {
        let full = DfbItem {
            full: true,
            ..says(DfbDoes::Off)
        };
        assert_eq!(look(&at(0.0), Some(&full)), DfbLook::Full);
        // One that is on stays so, whatever the hub said a moment ago.
        assert_eq!(look(&at(1.0), Some(&full)), DfbLook::Waits);
        assert_eq!(wanted(Some(false), DfbLook::Full), None);
        assert_eq!(wanted(Some(false), DfbLook::Off), Some(true));
        assert_eq!(wanted(Some(true), DfbLook::Waits), Some(false));
        assert_eq!(wanted(None, DfbLook::Unknown), None);
    }

    #[test]
    fn the_amount_switches_the_module() {
        assert_eq!(is_on(None), None);
        assert_eq!(is_on(Some(0.0)), Some(false));
        assert_eq!(is_on(Some(0.01)), Some(true));
        assert_eq!(is_on(Some(1.0)), Some(true));
        assert_eq!((amount(true), amount(false)), (1.0, 0.0));
        assert_eq!(KEYS.map(word), ["OFF", "ON"]);
    }

    #[test]
    fn a_module_switched_off_says_so_whatever_its_file_says() {
        let words = [
            None,
            Some(DfbDoes::Waits),
            Some(DfbDoes::Knows { tenths: 32 }),
            Some(DfbDoes::Fails),
        ];
        for does in words {
            assert_eq!(shown(&at(0.0), does), DfbLook::Off, "{does:?}");
        }
    }

    #[test]
    fn a_module_that_is_on_says_what_it_does() {
        let on = at(1.0);
        assert_eq!(shown(&on, Some(DfbDoes::Waits)), DfbLook::Waits);
        assert_eq!(shown(&on, Some(DfbDoes::Looks)), DfbLook::Looks);
        let knows = DfbDoes::Knows { tenths: 32 };
        assert_eq!(shown(&on, Some(knows)), DfbLook::Knows(32));
        assert_eq!(shown(&on, Some(DfbDoes::Fails)), DfbLook::Fails);
        assert_eq!(shown(&on, Some(DfbDoes::Bypassed)), DfbLook::Bypassed);
        // Just switched on, its file is a second behind.
        assert_eq!(shown(&on, Some(DfbDoes::Off)), DfbLook::Waits);
        assert_eq!(shown(&on, None), DfbLook::Unknown);
    }

    #[test]
    fn nothing_told_is_unknown_and_no_module_fails() {
        let waits = Some(DfbDoes::Waits);
        assert_eq!(shown(&Slot::Pending, waits), DfbLook::Unknown);
        assert_eq!(shown(&Slot::Pending, None), DfbLook::Unknown);
        let missing = Slot::Error("no device".into());
        assert_eq!(shown(&missing, waits), DfbLook::Fails);
        assert_eq!(shown(&missing, None), DfbLook::Fails);
    }

    #[test]
    fn each_look_has_its_words() {
        let all = [
            (DfbLook::Unknown, "unknown", "—", "—"),
            (DfbLook::Waits, "waits", "WAIT", "WAITS"),
            (DfbLook::Looks, "looks", "LEARN", "LEARNING"),
            (DfbLook::Knows(32), "knows", "−3.2", "WORKS · −3.2 dB"),
            (DfbLook::Off, "off", "OFF", "OFF"),
            (DfbLook::Full, "off", "MAX 3", "OFF"),
            (DfbLook::Bypassed, "fails", "FAIL", "BYPASSED"),
            (DfbLook::Fails, "fails", "FAIL", "NOT RUNNING"),
        ];
        for (look, name, short, long) in all {
            assert_eq!(look.name(), name);
            assert_eq!(look.short(), short);
            assert_eq!(look.long(), long);
        }
        let notes: std::collections::BTreeSet<&str> = all.iter().map(|(l, ..)| l.note()).collect();
        assert_eq!(notes.len(), all.len());
        assert!(!notes.contains(""));
    }

    #[test]
    fn what_it_takes_away_keeps_one_decimal() {
        assert_eq!(DfbLook::Knows(0).short(), "0.0");
        assert_eq!(DfbLook::Knows(4).short(), "−0.4");
        assert_eq!(DfbLook::Knows(127).short(), "−12.7");
    }
}
