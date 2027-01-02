//! The login (S4 design note §6, spec X8; #321): a four-digit PIN gives a
//! cookie that no program of the page can read (`wstack_login::page`), so
//! there is no re-login during a service, and the page asks the hub who is
//! in. A login that is over sends the app back to its PIN (the store's
//! `logout`).

use std::time::Duration;

use fohmixer_proto::client::ENGINEER;
use leptos::prelude::*;
use wstack_login::{Tried, page};

/// The PIN length (the hub accepts exactly four digits).
pub const PIN_LEN: usize = 4;

/// How soon a hub that did not say who is in is asked again.
const ASK_AGAIN: Duration = Duration::from_secs(1);

/// Whether somebody is logged in on this device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Session {
    /// The hub is asked for the first time.
    Asked,
    /// It gave no answer and is asked again.
    Unanswered,
    Out,
    In,
}

/// The session of what the hub answered: who is in, if anybody. A login
/// this page does not know opens nothing here.
pub fn session_of(who: Option<&str>) -> Session {
    if who == Some(ENGINEER) {
        Session::In
    } else {
        Session::Out
    }
}

/// What a try at the login gave: the session, or what the login page says and
/// for how many seconds its keys rest.
pub fn entered(tried: &Tried) -> Result<Session, (String, u64)> {
    match tried {
        Tried::In(name) => match session_of(Some(name)) {
            Session::Out => Err(("This page is older than the hub, reload it".into(), 0)),
            session => Ok(session),
        },
        refused => Err(refused.refused().unwrap_or_default()),
    }
}

/// Asks the hub who is in until it answers, and says so in `session`.
pub fn ask(session: RwSignal<Session>) {
    leptos::task::spawn_local(async move {
        match page::who().await {
            Ok(who) => {
                let _ = session.try_set(session_of(who.as_deref()));
            }
            Err(e) => {
                crate::dom::log(&format!("the hub does not say who is in: {e}"));
                let _ = session.try_set(Session::Unanswered);
                set_timeout(move || ask(session), ASK_AGAIN);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn somebody_is_in_or_nobody_is() {
        assert_eq!(session_of(Some("engineer")), Session::In);
        assert_eq!(session_of(None), Session::Out);
        for other in ["a login of a newer hub", "mbc"] {
            assert_eq!(session_of(Some(other)), Session::Out, "{other}");
        }
    }

    #[test]
    fn a_try_opens_a_page_or_says_why_not() {
        let engineer = Tried::In("engineer".into());
        assert_eq!(entered(&engineer), Ok(Session::In));
        let newer = Tried::In("a login of a newer hub".into());
        let old = "This page is older than the hub, reload it";
        assert_eq!(entered(&newer), Err((old.into(), 0)));
        // The words of the others are the shared login's, the wait too.
        for tried in [Tried::Wrong, Tried::Nobody, Tried::NoPin, Tried::NoServer] {
            assert_eq!(entered(&tried).unwrap_err().1, 0);
        }
        assert_eq!(entered(&Tried::Wait(7)).unwrap_err().1, 7);
    }
}
