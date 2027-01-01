//! The API routes by role (#184, spec §6.4): one table decides every route
//! ([`route_role`], [`API_PATHS`]), [`role_gate`] enforces it on every
//! matched API route (a route with no decision is refused to everyone), and
//! [`status_for`] is the status an MBC login is served. What a role opens is
//! named role by role ([`opens`]): one that is added opens nothing.

use std::net::SocketAddr;

use axum::{
    extract::{ConnectInfo, MatchedPath, Request, State},
    http::StatusCode,
    middleware::Next,
    response::Response,
};
use fohmixer_proto::client::{HubStatus, LayoutStatus};
use fohmixer_proto::roles::Role;

use wstack_login::{LOGIN, LOGOUT, SESSION};

use crate::Hub;
use crate::routes::{error_response, happening, lock, review, voice};

/// Who may call an API route (#184).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouteAccess {
    /// No login: the version, the pages' reports, the login itself.
    Open,
    /// A login that mixes, the engineer's or the MBC operator's; the handler
    /// serves a role its own view.
    Mixer,
    /// The engineer's login only: an MBC login gets 403 `ROLE`.
    EngineerOnly,
    /// No login: the handler checks the automation token itself (#207,
    /// `POST /api/scene`; #267, `GET /api/mbc/stream-proof`; #334, `GET
    /// /api/happening`).
    Automation,
}

/// Every path [`api_routes`] registers, each with its decision in
/// [`route_role`] (a test holds the two together).
pub const API_PATHS: &[&str] = &[
    "/api/version",
    "/api/client-error",
    "/api/client-report",
    LOGIN,
    LOGOUT,
    SESSION,
    "/api/layout",
    "/api/status",
    "/api/markers/migration",
    "/api/eq/picture",
    "/api/songmap",
    "/api/lufs/history",
    "/api/lufs/days",
    "/api/trim/days",
    "/api/scene",
    "/api/mbc/stream-proof",
    happening::PATH,
    "/api/ui-usage",
    "/api/ui-usage/summary",
    review::DAYS,
    review::SONGS,
    review::HISTORY,
    review::SOUND,
    review::LOOKS,
    review::VIEW,
    review::HUSH,
    lock::LOCK,
    voice::VOICE,
    "/ws",
    "/ws/audio",
];

/// The role decision of an API route (none: a route with no decision,
/// which [`role_gate`] refuses to everyone).
pub fn route_role(path: &str) -> Option<RouteAccess> {
    match path {
        "/api/version" | "/api/client-error" | "/api/client-report" => Some(RouteAccess::Open),
        LOGIN | LOGOUT | SESSION => Some(RouteAccess::Open),
        // The LUFS history (#219) and the input trims' days (#319): the
        // handler serves a role its own Live set's. The pages' uses (#291): a
        // logged-in page's only.
        "/api/layout" | "/api/status" | "/api/lufs/history" | "/api/lufs/days"
        | "/api/trim/days" | "/ws" | "/ws/audio" | "/api/ui-usage" => Some(RouteAccess::Mixer),
        // The UI usage's summary (#291): every page's uses.
        "/api/markers/migration" | "/api/eq/picture" | "/api/songmap" | "/api/ui-usage/summary" => {
            Some(RouteAccess::EngineerOnly)
        }
        // The recordings of the band's mix (#320), and what their page
        // writes (#344).
        review::DAYS
        | review::SONGS
        | review::HISTORY
        | review::SOUND
        | review::LOOKS
        | review::VIEW
        | review::HUSH => Some(RouteAccess::EngineerOnly),
        // The sound engineer's hold of the Ableton sets (#346).
        lock::LOCK => Some(RouteAccess::EngineerOnly),
        // The recording of the voices (#360).
        voice::VOICE => Some(RouteAccess::EngineerOnly),
        "/api/scene" | "/api/mbc/stream-proof" | happening::PATH => Some(RouteAccess::Automation),
        _ => None,
    }
}

/// Whether a request of `role` (none: no login, which the handler answers
/// 401) is refused before its handler.
pub fn refused(access: Option<RouteAccess>, role: Option<Role>) -> bool {
    match (access, role) {
        (None, _) => true,
        (Some(_), None) => false,
        (Some(access), Some(role)) => !opens(role, access),
    }
}

/// Whether the login of `role` opens a route of `access`.
fn opens(role: Role, access: RouteAccess) -> bool {
    match role {
        Role::Engineer => true,
        Role::Mbc => matches!(
            access,
            RouteAccess::Open | RouteAccess::Mixer | RouteAccess::Automation
        ),
    }
}

/// The 403 of a refused route.
pub fn role_forbidden() -> Response {
    error_response(StatusCode::FORBIDDEN, "ROLE", "Not allowed for this login")
}

/// The role check of every matched API route ([`route_role`]).
pub async fn role_gate(
    State(hub): State<Hub>,
    path: MatchedPath,
    request: Request,
    next: Next,
) -> Response {
    let access = route_role(path.as_str());
    let role = hub.login.role(request.headers());
    if !refused(access, role) {
        return next.run(request).await;
    }
    let peer = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ConnectInfo(addr)| addr.ip().to_string())
        .unwrap_or_else(|| "-".to_string());
    match access {
        None => tracing::error!(
            path = path.as_str(),
            "an API route without a role decision refused"
        ),
        Some(_) => tracing::info!(
            role = role.map_or("-", Role::as_str),
            path = path.as_str(),
            peer = %peer,
            "role refused"
        ),
    }
    role_forbidden()
}

/// The status `role` is served: the engineer the whole one; an MBC login
/// its own Live set only, the layout's revision and that set's unresolved
/// bindings, and nothing of the FOH side (every other field empty).
pub fn status_for(role: Role, status: HubStatus) -> HubStatus {
    match role {
        Role::Engineer => status,
        Role::Mbc => HubStatus {
            instances: status
                .instances
                .into_iter()
                .filter(|i| role.reaches(&i.name))
                .collect(),
            layout: LayoutStatus {
                rev: status.layout.rev,
                error: None,
                unresolved: status
                    .layout
                    .unresolved
                    .into_iter()
                    .filter(|u| role.reaches(&u.instance))
                    .collect(),
                markers: Default::default(),
            },
            hall: None,
            stage_aut: Default::default(),
            clients: 0,
            remote: Default::default(),
            client_reports: Vec::new(),
            companion: None,
            ableset: None,
            sites: Vec::new(),
            presenter: None,
            reverb: Default::default(),
            fader_links: Vec::new(),
            autotune: Default::default(),
            songmap: Vec::new(),
            lufs: Default::default(),
            sectors: Default::default(),
            colors: Default::default(),
            mute_alarms: Default::default(),
            mute_guards: Default::default(),
            scenes: fohmixer_proto::client::ScenesStatus {
                on: status.scenes.on,
                strips: 0,
                unknown: 0,
                error: None,
                known: 0,
                last: None,
                glides: 0,
                writes: 0,
            },
            link: None,
            listen: Default::default(),
            claps: Default::default(),
            takes: None,
            review: None,
            happening: None,
            lock: None,
            voice: None,
            follow: None,
            silent_start: None,
            // Whether a token is set, never a value: the MBC sees it too.
            stream_proof: status.stream_proof,
            login: Default::default(),
        },
    }
}

#[cfg(test)]
mod tests;
