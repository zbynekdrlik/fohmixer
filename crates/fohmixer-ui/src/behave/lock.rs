//! The key LOCK (#346; the owner's approved `docs/mockups/lock-v1.html`),
//! pure: one key for the Ableton sets, held for a second. While a person
//! works in one of them no program of ours does; the key says who works
//! there and since or until when, and its hold takes the sets for the sound
//! engineer or gives back what a person holds. In an event no program may
//! work there either, and the key is lit by its border (#371, the owner's
//! approved `docs/mockups/lock-v2.html`). `components/lock.rs` draws it.

use fohmixer_proto::lock::{LockPress, LockState, LockView, SeenHold, SetLock};

/// The key's name.
pub const LABEL: &str = "LOCK";

/// The `data-state` while a person holds the sets.
pub const HELD: &str = "mine";
/// The second line while no program or person works in the sets.
const FREE: &str = "Ableton free";
/// The second line while nobody knows: never "free".
const UNKNOWN: &str = "not known";

/// The key: its `data-state` and its second line, whose times `clock` says.
pub fn look(
    view: &LockView,
    connected: bool,
    clock: impl Fn(u64) -> String,
) -> (&'static str, String) {
    let Some(set) = strongest(view).filter(|_| connected) else {
        return ("unknown", UNKNOWN.into());
    };
    let until = |who: &str| match set.until {
        Some(until) => format!("{who} · to {}", clock(until)),
        None => who.to_string(),
    };
    match set.state {
        LockState::Free => ("free", FREE.into()),
        LockState::Person => {
            let who = person(set.who.as_deref().unwrap_or_default());
            let since = set.since.map(|since| format!(" · {}", clock(since)));
            (HELD, format!("{who}{}", since.unwrap_or_default()))
        }
        LockState::Program => {
            let who = set.who.as_deref().unwrap_or("program");
            let name = who.rsplit('/').next().unwrap_or(who);
            ("other", until(name))
        }
        LockState::Event => ("event", until("event")),
    }
}

/// The set whose lock the key shows: a person's before an event's before a
/// program's, the first of equal ones.
fn strongest(view: &LockView) -> Option<&SetLock> {
    let rank = |set: &&SetLock| match set.state {
        LockState::Person => 0,
        LockState::Event => 1,
        LockState::Program => 2,
        LockState::Free => 3,
    };
    view.sets.iter().min_by_key(rank)
}

/// A person as the key's narrow line says them.
fn person(who: &str) -> &str {
    match who {
        "sound engineer" => "engineer",
        "" => "a person",
        who => who,
    }
}

/// What a hold begun now does: gives back every hold of a person as the page
/// shows it, else takes the sets. None: nobody knows who works there.
pub fn press(view: &LockView, connected: bool) -> Option<LockPress> {
    if !connected || view.sets.is_empty() {
        return None;
    }
    let held: Vec<SeenHold> = view
        .sets
        .iter()
        .filter(|set| set.state == LockState::Person)
        .filter_map(|set| {
            let since = set.since?;
            let id = set.id.clone();
            Some(SeenHold { id, since })
        })
        .collect();
    Some(if held.is_empty() {
        LockPress::Take
    } else {
        LockPress::Give(held)
    })
}

/// Whether the sets are by now as `press` would make them (another tablet
/// was first): then the hold does nothing.
pub fn already(view: &LockView, press: &LockPress) -> bool {
    let person = |set: &SetLock| set.state == LockState::Person;
    match press {
        LockPress::Take => !view.sets.is_empty() && view.sets.iter().all(person),
        LockPress::Give(_) => !view.sets.iter().any(person),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(id: &str, state: LockState) -> SetLock {
        let (who, since, until) = match state {
            LockState::Free => (None, None, None),
            LockState::Person => (Some("sound engineer"), Some(1221), None),
            LockState::Program => (Some("band/dasio"), Some(1330), Some(1400)),
            LockState::Event => (Some("service"), Some(1700), Some(2200)),
        };
        SetLock {
            id: id.into(),
            state,
            who: who.map(str::to_string),
            since,
            until,
        }
    }

    fn view(band: LockState, master: LockState) -> LockView {
        LockView {
            sets: vec![set("band-live", band), set("master-live", master)],
            error: None,
        }
    }

    /// 1221 → `12:21`.
    fn clock(at: u64) -> String {
        format!("{}:{:02}", at / 100, at % 100)
    }

    fn says(view: &LockView) -> (&'static str, String) {
        look(view, true, clock)
    }

    #[test]
    fn the_key_says_who_works_in_the_sets() {
        use LockState::{Event, Free, Person, Program};
        for (band, master, state, text) in [
            (Free, Free, "free", "Ableton free"),
            (Person, Person, "mine", "engineer · 12:21"),
            (Program, Free, "other", "dasio · to 14:00"),
            (Free, Program, "other", "dasio · to 14:00"),
            (Event, Event, "event", "event · to 22:00"),
            (Program, Event, "event", "event · to 22:00"),
            (Event, Person, "mine", "engineer · 12:21"),
        ] {
            let shown = says(&view(band, master));
            assert_eq!(shown, (state, text.to_string()), "{band:?} {master:?}");
        }
        // Another person by their own name, and holds with less said.
        let mut other = view(Person, Free);
        other.sets[0].who = Some("worship leader".into());
        other.sets[0].since = None;
        assert_eq!(says(&other).1, "worship leader");
        other.sets[0].who = None;
        assert_eq!(says(&other).1, "a person");
        let mut program = view(Program, Free);
        program.sets[0].until = None;
        assert_eq!(says(&program).1, "dasio");
        program.sets[0].who = None;
        assert_eq!(says(&program).1, "program");
    }

    #[test]
    fn what_nobody_knows_is_never_free_and_takes_no_press() {
        let nobody = LockView {
            sets: Vec::new(),
            error: Some("no answer".into()),
        };
        let unknown = ("unknown", "not known".to_string());
        assert_eq!(says(&nobody), unknown);
        assert_eq!(press(&nobody, true), None);
        let free = view(LockState::Free, LockState::Free);
        assert_eq!(look(&free, false, clock), unknown);
        assert_eq!(press(&free, false), None);
    }

    #[test]
    fn a_hold_takes_both_sets_or_gives_back_what_the_page_shows() {
        use LockState::{Event, Free, Person, Program};
        for others in [view(Free, Free), view(Program, Free), view(Event, Event)] {
            assert_eq!(press(&others, true), Some(LockPress::Take));
        }
        let hold = |id: &str| SeenHold {
            id: id.into(),
            since: 1221,
        };
        let both = LockPress::Give(vec![hold("band-live"), hold("master-live")]);
        assert_eq!(press(&view(Person, Person), true), Some(both.clone()));
        let band = LockPress::Give(vec![hold("band-live")]);
        assert_eq!(press(&view(Person, Program), true), Some(band));

        // Another tablet was first: nothing is left to do.
        assert!(already(&view(Person, Person), &LockPress::Take));
        assert!(!already(&view(Person, Free), &LockPress::Take));
        assert!(!already(&LockView::default(), &LockPress::Take));
        assert!(already(&view(Free, Program), &both));
        assert!(!already(&view(Free, Person), &both));
    }
}
