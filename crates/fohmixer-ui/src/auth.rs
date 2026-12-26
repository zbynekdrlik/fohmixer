//! The login (S4 design note §6, spec X8; #321): a four-digit PIN gives a
//! cookie that no program of the page can read (`wstack_login::page`), so
//! there is no re-login during a service, and the page asks the hub who is
//! in. A login that is over sends the app back to its PIN (the store's
//! `logout`).

use std::time::Duration;

use fohmixer_proto::roles::Role;
use leptos::prelude::*;
use wstack_login::{Tried, page};

/// The PIN length (the hub accepts exactly four digits).
pub const PIN_LEN: usize = 4;

/// How soon a hub that did not say who is in is asked again.
const ASK_AGAIN: Duration = Duration::from_secs(1);

/// Where a page of before #321 kept its token (goes one release later).
const OLD_TOKEN: &str = "fohmixer_token";

/// Whether somebody is logged in on this device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Session {
    /// The hub is asked for the first time.
    Asked,
    /// It gave no answer and is asked again.
    Unanswered,
    Out,
    In(Role),
}

/// The session of what the hub answered: who is in, if anybody. A role this
/// page does not know opens nothing here.
pub fn session_of(who: Option<&str>) -> Session {
    who.and_then(Role::named).map_or(Session::Out, Session::In)
}

/// What a try at the login gave: the session, or the words of its refusal.
pub fn entered(tried: &Tried) -> Result<Session, String> {
    let why = match tried {
        Tried::In(name) => match session_of(Some(name)) {
            Session::Out => "This page is older than the hub, reload it",
            session => return Ok(session),
        },
        Tried::Wrong | Tried::Nobody => "Wrong PIN",
        Tried::NoPin => "No PIN is set on this PC yet",
        Tried::Wait(secs) => return Err(format!("Too many attempts, wait {secs} s")),
        Tried::NoServer => "The hub did not answer, or cannot log anybody in (see its log)",
    };
    Err(why.to_string())
}

/// Asks the hub who is in until it answers, and says so in `session`.
pub fn ask(session: RwSignal<Session>) {
    crate::dom::storage_remove(OLD_TOKEN);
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
        for role in Role::ALL {
            assert_eq!(session_of(Some(role.as_str())), Session::In(role));
        }
        assert_eq!(session_of(None), Session::Out);
        assert_eq!(session_of(Some("a role of a newer hub")), Session::Out);
    }

    #[test]
    fn the_login_page_words_each_refusal() {
        for (tried, says) in [
            (Tried::Wrong, "Wrong PIN"),
            (Tried::Nobody, "Wrong PIN"),
            (Tried::NoPin, "No PIN is set on this PC yet"),
            (Tried::Wait(7), "Too many attempts, wait 7 s"),
            (
                Tried::NoServer,
                "The hub did not answer, or cannot log anybody in (see its log)",
            ),
            (
                Tried::In("a role of a newer hub".into()),
                "This page is older than the hub, reload it",
            ),
        ] {
            assert_eq!(entered(&tried), Err(says.to_string()));
        }
        let review = Tried::In("review".into());
        assert_eq!(entered(&review), Ok(Session::In(Role::Review)));
    }
}
