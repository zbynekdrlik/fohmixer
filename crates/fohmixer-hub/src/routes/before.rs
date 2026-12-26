//! The pages of a hub before #321 that were open while this one took its
//! place. They keep a token, which is nothing here, and would stand at the
//! login of before, whose PIN goes to an address that is gone; on an iPad's
//! Home Screen there is no way to reload them. So they are led to their own
//! reload, onto this hub's page: it comes when their socket is closed with
//! `CLOSE_RELOAD`, and they open one once they have a token and an answer
//! about the layout. Nobody is let in here, and nothing is told.
//!
//! This module goes with the release after the one that brought it.

use axum::Json;
use axum::extract::ws::WebSocketUpgrade;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use serde_json::{Value, json};

use super::error_response;

/// What the login of before gives now: shaped as its tokens were, and
/// nothing.
const NO_TOKEN: &str = "a.new.version";

/// Whether `token` is shaped as a token of before (a JWT), unlike the
/// automation's.
fn is_old(token: &str) -> bool {
    token.split('.').count() == 3
}

/// `POST /api/auth`, the login of before: a token that opens nothing.
pub async fn auth() -> Json<Value> {
    Json(json!({"token": NO_TOKEN, "expires_in": 0}))
}

/// The answer to such a page's `GET /api/layout`, which sends its token in a
/// header, as no page does any more: there is no layout, on to the socket.
pub fn layout(headers: &HeaderMap) -> Option<Response> {
    let status = StatusCode::SERVICE_UNAVAILABLE;
    let old = super::bearer(headers).filter(|token| is_old(token));
    old.map(|_| error_response(status, "NO_LAYOUT", "A new version, the page reloads"))
}

/// Whether a socket is such a page's, which has its token in the address.
pub fn is_socket(token: Option<&str>) -> bool {
    token.is_some_and(is_old)
}

/// The answer to it.
pub fn socket(ws: WebSocketUpgrade) -> Response {
    ws.on_upgrade(crate::ws::close_reload)
}
