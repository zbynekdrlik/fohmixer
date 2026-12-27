//! The PIN login (S4 design note §6): the page all our programs share
//! (`wstack_look::page::PinPage`, #321), with a keypad for a finger. Four
//! digits submit at once, and the device stays logged in (spec X8).

use leptos::prelude::*;
use wstack_look::Key;
use wstack_look::page::PinPage;

use crate::app::version_text;
use crate::auth::{PIN_LEN, Session, entered};

/// What the usage log calls a key of the login: every one alike, or it would
/// hold the PIN.
fn mark(_: Key) -> (&'static str, String) {
    ("data-testid", "pin-key".into())
}

/// The login page; a successful login sets `session`.
#[component]
pub fn Login(session: RwSignal<Session>) -> impl IntoView {
    let enter = move |pin: String| async move {
        match entered(&wstack_login::page::enter(None, &pin).await) {
            Ok(now) => {
                let _ = session.try_set(now);
                None
            }
            Err(refused) => Some(refused),
        }
    };
    view! { <PinPage name="fohmixer" version=version_text() digits=PIN_LEN enter mark /> }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keys_do_not_say_which_they_are() {
        let keys = [Key::Digit('1'), Key::Digit('8'), Key::Clear, Key::Back];
        for key in keys {
            assert_eq!(mark(key), ("data-testid", "pin-key".to_string()));
        }
    }
}
