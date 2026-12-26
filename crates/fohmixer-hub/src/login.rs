//! The login (#321): the shared crate `wstack-login` with one name for each
//! role (`fohmixer_proto::roles::Role`). The PIN alone says who somebody is,
//! so no two roles have the same one (`provision.rs`); the browser then keeps
//! a cookie, and the hub the PINs' hashes and the logins, in `<data>/login/`.
//!
//! - [`HubLogin::open`] never stops the hub: a login that cannot be opened is
//!   shut and says why ([`HubLogin::status`], every 401, the log). The hub
//!   tries it again by itself ([`HubLogin::keep_opening`]); meanwhile nobody
//!   is told that he is out, so an open page waits and is in again after it.
//! - A request, and the WebSocket it opens, is of the role of its cookie
//!   ([`HubLogin::require`], [`HubLogin::over`]).
//! - Every login, refusal and logout is a `login` record of the event log,
//!   the refusals rationed ([`REFUSALS`]).
//! - A page of another program behind the hub (`ableset.rs`, `presenter.rs`,
//!   `sites.rs`) is on the hub's name or beside it, so the browser may send
//!   the cookie along with its requests too: such a program neither gets it
//!   ([`is_cookie`]) nor sets one of its name ([`keep_out`]).

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::Response;
use axum::routing::any;
use fohmixer_proto::client::LoginStatus;
use fohmixer_proto::roles::Role;
use serde_json::{Value, json};
use tower::ServiceExt as _;
use wstack_login::{Door, Event, LOGIN, LOGOUT, Login, Refusal, SESSION, What};

use crate::access;
use crate::client_report::{self, TEXT_MAX_CHARS, clean};
use crate::events::EventLog;
use crate::ration::Ration;
use crate::routes::{Rejection, error_response};

/// The login's cookie (over HTTPS `__Host-` before it).
pub const COOKIE: &str = "fohmixer";

/// Its folder in the data folder.
pub const LOGIN_DIR: &str = "login";

/// The PINs' hashes in it, by the roles' names.
pub const PINS_FILE: &str = "pins.json";

/// At most this many refusals in a [`crate::ration::GAP`] are recorded.
pub const REFUSALS: u32 = 8;

/// How often a shut login is tried again.
const AGAIN: Duration = Duration::from_secs(2);

/// How often a socket's login is looked at.
const LOOK: Duration = Duration::from_secs(1);

/// What is wrong while the engineer has no PIN.
const NO_ENGINEER: &str =
    "no engineer PIN is set: set one on the PC with `fohmixer-hub pin set-engineer`";

/// The login once it is open.
struct Open {
    login: Arc<Login>,
    door: Door,
    /// The door's own addresses.
    routes: Router,
}

/// Who may use the page.
pub struct HubLogin {
    data_dir: PathBuf,
    events: EventLog,
    open: OnceLock<Open>,
    /// Why it is not open.
    shut: Mutex<Why>,
}

#[derive(Default)]
struct Why {
    /// To whoever asks; it names no file.
    told: String,
    /// As the log has it.
    logged: String,
}

impl HubLogin {
    /// The login of `data_dir`, open when it can be.
    pub fn open(data_dir: &Path, events: &EventLog) -> Arc<Self> {
        let login = Self {
            data_dir: data_dir.to_path_buf(),
            events: events.clone(),
            open: OnceLock::new(),
            shut: Mutex::default(),
        };
        login.try_open();
        Arc::new(login)
    }

    /// Tries to open it. Each error is one line of the log, however often it
    /// comes, and so is the end of it.
    fn try_open(&self) {
        match open(&self.data_dir, &self.events) {
            Ok(open) => {
                drop(self.open.set(open));
                tracing::info!("the login is open");
                if let Some(error) = self.status().error {
                    tracing::warn!("nobody can log in as the engineer: {error}");
                }
            }
            Err((what, error)) => {
                let line = format!("nobody can log in, {what}: {error}");
                let mut shut = self.shut();
                if shut.logged != line {
                    tracing::error!("{line}");
                    shut.told = format!("{what} ({}), the hub's log says more", error.kind());
                    shut.logged = line;
                }
            }
        }
    }

    /// Tries a shut login again until it is open.
    pub async fn keep_opening(self: Arc<Self>) {
        while self.open.get().is_none() {
            tokio::time::sleep(AGAIN).await;
            let login = Arc::clone(&self);
            // It reads and writes files.
            let _ = tokio::task::spawn_blocking(move || login.try_open()).await;
        }
    }

    fn shut(&self) -> MutexGuard<'_, Why> {
        self.shut.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `/api/status` `login`: whose PINs are set, and why nobody can log in
    /// as the engineer when nobody can. It names no file: whoever is not in
    /// is told the same.
    pub fn status(&self) -> LoginStatus {
        let Some(open) = self.open.get() else {
            let error = Some(self.shut().told.clone());
            return LoginStatus {
                pins: Vec::new(),
                error,
            };
        };
        match open.login.pins().names() {
            Ok(pins) => {
                let is_set = pins.iter().any(|name| name == Role::Engineer.as_str());
                LoginStatus {
                    pins,
                    error: (!is_set).then(|| NO_ENGINEER.to_string()),
                }
            }
            Err(error) => LoginStatus {
                pins: Vec::new(),
                error: Some(format!("the PINs cannot be read ({})", error.kind())),
            },
        }
    }

    /// The role of a request, or of the WebSocket it opens: its cookie's.
    ///
    /// # Errors
    ///
    /// What to answer: 403 to another site's page, else 401.
    fn who(&self, headers: &HeaderMap) -> Result<Role, StatusCode> {
        let open = self.open.get().ok_or(StatusCode::UNAUTHORIZED)?;
        let name = open.door.who(headers)?;
        Role::named(&name).ok_or(StatusCode::UNAUTHORIZED)
    }

    /// The role of a request that is in.
    pub fn role(&self, headers: &HeaderMap) -> Option<Role> {
        self.who(headers).ok()
    }

    /// The role of a request that has to be in.
    ///
    /// # Errors
    ///
    /// The answer to one that is not.
    pub fn require(&self, headers: &HeaderMap) -> Result<Role, Rejection> {
        self.who(headers).map_err(|status| {
            Rejection::from(if status == StatusCode::FORBIDDEN {
                error_response(status, "ORIGIN", "This page is not the hub's")
            } else {
                let fault = self.status().error;
                let message = fault.as_deref().unwrap_or("Log in with the PIN");
                error_response(status, "UNAUTHORIZED", message)
            })
        })
    }

    /// Waits until the login that made the request `role`'s is over.
    ///
    /// `Door::over` would wait for the last login of the browser. It can have
    /// two, one from plain HTTP and one from HTTPS, of different roles, and
    /// what was opened as the one must not go on with the other.
    pub async fn over(&self, headers: &HeaderMap, role: Role) {
        while self.role(headers) == Some(role) {
            tokio::time::sleep(LOOK).await;
        }
    }
}

/// Why the login is shut: what could not be done, and its error.
type Shut = (&'static str, io::Error);

fn open(data_dir: &Path, events: &EventLog) -> Result<Open, Shut> {
    let because = |what| move |error| (what, error);
    let folder = data_dir.join(LOGIN_DIR);
    crate::carry::pins(data_dir, &folder)
        .map_err(because("the PINs of the hub before cannot be taken over"))?;
    let pepper = crate::pepper::load_or_create(data_dir)
        .map_err(because("the PINs' secret is not there"))?;
    let login = Login::open(&folder, Some(pepper)).map_err(because("the PINs cannot be read"))?;
    let login = Arc::new(login);
    let names = |_: Option<&str>| Role::ALL.map(|role| role.as_str().to_string()).to_vec();
    let (events, refusals) = (events.clone(), Mutex::<Ration>::default());
    let door = Door::new(Arc::clone(&login), COOKIE, names).telling(move |event| {
        let skipped =
            matches!(event.what, What::Refused { .. } | What::Unknown { .. }).then(|| {
                let mut refusals = refusals.lock().unwrap_or_else(PoisonError::into_inner);
                refusals.take(Instant::now(), REFUSALS)
            });
        if skipped != Some(None) {
            events.record("login", record(&event, skipped.flatten()));
        }
    });
    let routes = door.routes();
    Ok(Open {
        login,
        door,
        routes,
    })
}

/// The event-log fields of what the door did (`skipped`: the refusals left
/// out before this one). What somebody typed is not among them: a PIN may
/// stand there.
pub fn record(event: &Event<'_>, skipped: Option<u64>) -> Value {
    let (what, role, why) = match event.what {
        What::In { name, .. } => ("in", Some(name), None),
        What::Out(name) => ("out", Some(name), None),
        What::Refused { why, .. } => ("refused", None, Some(reason(why))),
        What::Unknown { .. } => ("refused", None, Some("unknown name")),
    };
    let class = access::classify(Some((event.address, 0).into()), event.headers);
    let device = event.headers.get(header::USER_AGENT);
    let device = device.map(|d| clean(&String::from_utf8_lossy(d.as_bytes()), TEXT_MAX_CHARS));
    json!({
        "what": what, "role": role, "why": why, "peer": event.address.to_string(),
        "source": client_report::source(class), "device": device, "skipped": skipped,
    })
}

fn reason(why: &Refusal) -> &'static str {
    match why {
        Refusal::Wrong => "wrong PIN",
        Refusal::NoPin => "no PIN is set",
        Refusal::Wait(_) => "too many tries",
        Refusal::Fault => "a fault of the hub",
    }
}

/// The login's addresses. While it is shut they say why, also to a page that
/// asks who is in: `null` would send one with a good cookie to the PIN.
pub fn routes<S: Clone + Send + Sync + 'static>(login: Arc<HubLogin>) -> Router<S> {
    let own = any(answer)
        // A PIN and a name; a literal for cargo-mutants.
        .layer(DefaultBodyLimit::max(1_024))
        .with_state(login);
    Router::new()
        .route(LOGIN, own.clone())
        .route(LOGOUT, own.clone())
        .route(SESSION, own)
}

async fn answer(State(login): State<Arc<HubLogin>>, request: Request) -> Response {
    let Some(open) = login.open.get() else {
        let why = login.shut().told.clone();
        return error_response(StatusCode::SERVICE_UNAVAILABLE, "LOGIN_SHUT", &why);
    };
    let Ok(answer) = open.routes.clone().oneshot(request).await;
    answer
}

/// Whether `pair` (`name=value`, as in a `Cookie` or a `Set-Cookie` header)
/// is one of the login's cookies, or one a browser would send as such: a
/// cookie without a name is sent as its bare value.
pub fn is_cookie(pair: &str) -> bool {
    let pair = pair.trim();
    let pair = pair.strip_prefix('=').unwrap_or(pair);
    let name = pair.split('=').next().unwrap_or("").trim();
    let of = |cookie: &str| name.eq_ignore_ascii_case(cookie);
    of(COOKIE) || of(&format!("__Host-{COOKIE}"))
}

/// Takes every `Set-Cookie` of the login's out of another program's answer.
pub fn keep_out(headers: &mut HeaderMap) {
    let is_ours = |set: &HeaderValue| is_cookie(&String::from_utf8_lossy(set.as_bytes()));
    let all: Vec<_> = headers
        .get_all(header::SET_COOKIE)
        .iter()
        .cloned()
        .collect();
    if all.iter().any(is_ours) {
        headers.remove(header::SET_COOKIE);
        for set in all.into_iter().filter(|set| !is_ours(set)) {
            headers.append(header::SET_COOKIE, set);
        }
    }
}

#[cfg(test)]
#[path = "login/tests.rs"]
pub(crate) mod tests;
