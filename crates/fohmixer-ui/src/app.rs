//! The root component: the PIN login until somebody is in, then the mixer
//! surface (S4 design note §6). A login that is over brings the PIN back
//! once, with no reload.

use leptos::prelude::*;

use crate::auth::{self, Session};
use crate::pages::login::Login;
use crate::pages::surface::Surface;

/// The version label the app shows: `v` + the workspace version, the same
/// string the hub reports at `/api/version` (the E2E version test compares
/// them).
pub fn version_text() -> String {
    fohmixer_proto::version_label()
}

/// The address the page shows: the surface at `/`, the login at `/login`,
/// and as it is until the hub has said who is in.
pub fn page_path(session: Session) -> Option<&'static str> {
    match session {
        Session::Asked | Session::Unanswered => None,
        Session::Out => Some("/login"),
        Session::In => Some("/"),
    }
}

/// Puts `path` in the address bar (no navigation, no reload).
fn show_path(path: &str) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let current = window.location().pathname().unwrap_or_default();
    if current != path
        && let Ok(history) = window.history()
    {
        let _ = history.replace_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(path));
    }
}

/// The app.
#[component]
pub fn App() -> impl IntoView {
    let session = RwSignal::new(Session::Asked);
    auth::ask(session);
    Effect::new(move |_| {
        let session = session.get();
        crate::usage::note_login(session == Session::In);
        if let Some(path) = page_path(session) {
            show_path(path);
        }
    });
    let page = move || match session.get() {
        Session::Asked => ().into_any(),
        Session::Unanswered => {
            let waiting = "Waiting for the hub (if it takes long, its log says why)";
            view! { <p class="unanswered" data-testid="unanswered">{waiting}</p> }.into_any()
        }
        Session::Out => view! { <Login session=session /> }.into_any(),
        Session::In => view! { <Surface session=session /> }.into_any(),
    };
    view! { <main class="app" data-testid="app">{page}</main> }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_text_is_the_shared_version_label() {
        assert_eq!(version_text(), fohmixer_proto::version_label());
        assert_eq!(version_text(), format!("v{}", fohmixer_proto::VERSION));
    }

    #[test]
    fn the_login_lives_at_its_own_address() {
        assert_eq!(page_path(Session::Out), Some("/login"));
        assert_eq!(page_path(Session::In), Some("/"));
        assert_eq!(page_path(Session::Asked), None);
        assert_eq!(page_path(Session::Unanswered), None);
    }
}
