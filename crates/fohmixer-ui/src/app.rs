//! The root component: the PIN login until somebody is in, then the page
//! that login opens: the mixer surface (S4 design note §6) or the review of
//! the recordings (#320). A login that is over brings the PIN back once,
//! with no reload.

use fohmixer_proto::roles::Role;
use leptos::prelude::*;

use crate::auth::{self, Session};
use crate::pages::login::Login;
use crate::pages::review::Review;
use crate::pages::surface::Surface;

/// The version label the app shows: `v` + the workspace version, the same
/// string the hub reports at `/api/version` (the E2E version test compares
/// them).
pub fn version_text() -> String {
    fohmixer_proto::version_label()
}

/// The address of the review of the recordings (#320).
const REVIEW: &str = "/review";

/// Whether `role` sees the review: its own login nothing else, whatever
/// address it opened; the engineer where they `opened` its address; the MBC
/// operator never.
fn reviews(role: Role, opened: &str) -> bool {
    match role {
        Role::Review => true,
        Role::Engineer => opened.trim_end_matches('/') == REVIEW,
        Role::Mbc => false,
    }
}

/// The address the page shows: the surface at `/`, the login at `/login`,
/// the review at its own, and as it is until the hub has said who is in.
/// `opened`: the address the browser came to.
pub fn page_path(session: Session, opened: &str) -> Option<&'static str> {
    match session {
        Session::Asked | Session::Unanswered => None,
        Session::Out => Some("/login"),
        Session::In(role) if reviews(role, opened) => Some(REVIEW),
        Session::In(_) => Some("/"),
    }
}

/// Whether the usage log takes the uses of `session` (#291): not a review
/// login's, whose only routes are the recordings'.
fn logs_uses(session: Session) -> bool {
    match session {
        Session::In(role) => role != Role::Review,
        Session::Asked | Session::Unanswered | Session::Out => false,
    }
}

/// The path in the address bar.
fn path_now() -> String {
    web_sys::window()
        .and_then(|window| window.location().pathname().ok())
        .unwrap_or_default()
}

/// Puts `path` in the address bar (no navigation, no reload).
fn show_path(path: &str) {
    let Some(window) = web_sys::window() else {
        return;
    };
    if path_now() != path
        && let Ok(history) = window.history()
    {
        let _ = history.replace_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(path));
    }
}

/// The app.
#[component]
pub fn App() -> impl IntoView {
    let session = RwSignal::new(Session::Asked);
    // Kept through the login, whose own address takes its place in the bar.
    let opened = StoredValue::new(path_now());
    auth::ask(session);
    Effect::new(move |_| {
        let session = session.get();
        crate::usage::note_login(logs_uses(session));
        if let Some(path) = opened.with_value(|opened| page_path(session, opened)) {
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
        Session::In(role) if opened.with_value(|opened| reviews(role, opened)) => {
            view! { <Review session=session role=role /> }.into_any()
        }
        Session::In(_) => view! { <Surface session=session /> }.into_any(),
    };
    // No `<main>`: the login page is one itself.
    view! { <div class="app" data-testid="app">{page}</div> }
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
        for opened in ["/", "/login", "/review"] {
            assert_eq!(page_path(Session::Out, opened), Some("/login"));
            assert_eq!(page_path(Session::Asked, opened), None);
            assert_eq!(page_path(Session::Unanswered, opened), None);
        }
    }

    #[test]
    fn each_login_lands_on_its_page() {
        let lands = |role: Role| {
            ["/", "/login", "/review", "/review/", "/reviews"]
                .map(|opened| page_path(Session::In(role), opened).unwrap())
        };
        assert_eq!(lands(Role::Review), ["/review"; 5]);
        assert_eq!(lands(Role::Engineer), ["/", "/", "/review", "/review", "/"]);
        assert_eq!(lands(Role::Mbc), ["/"; 5]);
    }

    #[test]
    fn a_review_login_has_no_usage_log() {
        assert!(logs_uses(Session::In(Role::Engineer)));
        assert!(logs_uses(Session::In(Role::Mbc)));
        let none = [
            Session::In(Role::Review),
            Session::Out,
            Session::Asked,
            Session::Unanswered,
        ];
        assert!(!none.into_iter().any(logs_uses));
    }
}
