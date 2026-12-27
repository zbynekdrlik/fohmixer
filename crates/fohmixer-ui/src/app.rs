//! The root component: the PIN login until somebody is in, then the mixer
//! surface (S4 design note §6) or, in its place, the review of the
//! recordings (#320): the surface's REVIEW tab leads there, the page's MIXER
//! key back. A login that is over brings the PIN back once, with no reload.

use std::time::Duration;

use fohmixer_proto::roles::Role;
use leptos::prelude::*;

use crate::auth::{self, Session};
use crate::behave::hold::OPEN_GUARD_MS;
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

/// The two pages of a login, one in the other's place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Mixer,
    Review,
}

impl Place {
    /// The page of the address the browser came to.
    fn of(address: &str) -> Place {
        if address.trim_end_matches('/') == REVIEW {
            Place::Review
        } else {
            Place::Mixer
        }
    }
}

/// The guards of the turns, one after the other: each takes the touches for
/// a moment, and only the last one's end gives them back.
#[derive(Debug, Default)]
struct Guards {
    last: u32,
    /// The mixer has still to show its faders after a turn.
    due: bool,
}

impl Guards {
    /// A guard begins: its number.
    fn begin(&mut self) -> u32 {
        self.last = self.last.wrapping_add(1);
        self.last
    }

    /// The page turned: its guard's number.
    fn turned(&mut self) -> u32 {
        self.due = true;
        self.begin()
    }

    /// The mixer shows its faders: a guard's number the first time after a
    /// turn, none for a new layout's.
    fn shown(&mut self) -> Option<u32> {
        std::mem::take(&mut self.due).then(|| self.begin())
    }

    /// Whether the touches come back as guard `n` is over.
    fn over(&self, n: u32) -> bool {
        self.last == n
    }
}

/// The turn from one page to the other, with no reload: the surface leaves
/// as at a logout. It makes no entry in the browser's history: on an iPad a
/// swipe from the screen's edge, where faders lie, goes back.
#[derive(Clone, Copy)]
pub struct Turn {
    place: RwSignal<Place>,
    guard: RwSignal<bool>,
    guards: StoredValue<Guards>,
}

impl Turn {
    fn new(place: Place) -> Turn {
        Turn {
            place: RwSignal::new(place),
            guard: RwSignal::new(false),
            guards: StoredValue::new(Guards::default()),
        }
    }

    /// Shows `place`, which takes no touch for a moment (`data-guard`,
    /// `style.css`): a second tap at MIXER's spot would land on a strip.
    pub fn to(self, place: Place) {
        self.hold(self.guards.try_update_value(Guards::turned));
        let _ = self.place.try_set(place);
    }

    /// The mixer shows its faders now, which wait for the hub: after a turn
    /// the moment without a touch counts from here again.
    pub fn shown(self) {
        self.hold(self.guards.try_update_value(Guards::shown).flatten());
    }

    /// Guard `n` begins, if there is one.
    fn hold(self, n: Option<u32>) {
        let Some(n) = n else {
            return;
        };
        let _ = self.guard.try_set(true);
        let over = move || {
            if self.guards.try_with_value(|g| g.over(n)) == Some(true) {
                let _ = self.guard.try_set(false);
            }
        };
        set_timeout(over, Duration::from_millis(OPEN_GUARD_MS as u64));
    }
}

/// Whether `role` sees the review at `place`: the MBC operator never.
fn reviews(role: Role, place: Place) -> bool {
    role == Role::Engineer && place == Place::Review
}

/// The address the page shows: the surface at `/`, the login at `/login`,
/// the review at its own, and as it is until the hub has said who is in.
pub fn page_path(session: Session, place: Place) -> Option<&'static str> {
    match session {
        Session::Asked | Session::Unanswered => None,
        Session::Out => Some("/login"),
        Session::In(role) if reviews(role, place) => Some(REVIEW),
        Session::In(_) => Some("/"),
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
    let turn = Turn::new(Place::of(&path_now()));
    let Turn { place, guard, .. } = turn;
    provide_context(turn);
    auth::ask(session);
    Effect::new(move |_| {
        let session = session.get();
        crate::usage::note_login(matches!(session, Session::In(_)));
        if let Some(path) = page_path(session, place.get()) {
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
        Session::In(role) if reviews(role, place.get()) => {
            view! { <Review session=session /> }.into_any()
        }
        Session::In(_) => view! { <Surface session=session /> }.into_any(),
    };
    // No `<main>`: the login page is one itself.
    view! {
        <div class="app" data-testid="app" data-guard=move || guard.get().to_string()>
            {page}
        </div>
    }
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
    fn the_touches_come_back_after_the_last_guard_of_a_turn() {
        let mut guards = Guards::default();
        assert_eq!(guards.shown(), None, "the mixer after the login");
        let turn = guards.turned();
        assert!(guards.over(turn));
        let faders = guards.shown().expect("its faders came");
        assert!(!guards.over(turn), "the turn's own end is too early now");
        assert!(guards.over(faders));
        assert_eq!(guards.shown(), None, "a new layout");
        let next = guards.turned();
        assert!(!guards.over(faders) && guards.over(next));
        assert!(guards.shown().is_some());
    }

    #[test]
    fn the_login_lives_at_its_own_address() {
        for place in [Place::Mixer, Place::Review] {
            assert_eq!(page_path(Session::Out, place), Some("/login"));
            assert_eq!(page_path(Session::Asked, place), None);
            assert_eq!(page_path(Session::Unanswered, place), None);
        }
    }

    #[test]
    fn each_login_lands_on_its_page() {
        let lands = |role: Role| {
            ["/", "/login", "/review", "/review/", "/reviews"]
                .map(|opened| page_path(Session::In(role), Place::of(opened)).unwrap())
        };
        assert_eq!(lands(Role::Engineer), ["/", "/", "/review", "/review", "/"]);
        assert_eq!(lands(Role::Mbc), ["/"; 5]);
    }
}
