//! `GET /api/happening` (#334): what goes on in the hall, for the program
//! that mixes the stream: server-sent events, each one
//! `fohmixer_proto::happening::Happening` as JSON; the state as it is at
//! once, then every change and the state again each second
//! (`router/happening.rs`). A reader that hears nothing for five seconds
//! takes it as neither. The hub's stop ends every stream.
//!
//! On the LAN only, with its own token (`fohmixer-hub happening set-token`)
//! as `Authorization: Bearer <token>`, by the automation gate's checks in
//! their order; a hub without `[happening]` answers 503 `NO_HAPPENING`
//! after them. Every refusal is one `happening` record with `refused` and
//! one warn line, at most [`REFUSED_LINES`] per `ration::GAP`.

use std::net::SocketAddr;

use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event, Sse};
use axum::response::{IntoResponse, Response};
use fohmixer_proto::happening::Happening;
use futures_util::Stream;
use tokio::sync::watch;

use super::automation_gate::{self, Gate, Refusal};
use crate::Hub;
use crate::access;
use crate::automation::HAPPENING;
use crate::routes::{bearer, error_response};

/// The route's path.
pub const PATH: &str = "/api/happening";
/// The most refusal records and lines per `ration::GAP`.
pub const REFUSED_LINES: u32 = 8;

/// The warn line of a refusal (`skipped`: the refusals left out before it).
fn refused_line(refused: Gate, peer: &str, skipped: u64) -> String {
    format!(
        "a reader of what goes on is refused ({}) from {peer}; {skipped} left out before",
        refused.word()
    )
}

/// The states as they come, the present one first; it ends with the router.
fn told(mut from: watch::Receiver<Happening>) -> impl Stream<Item = Result<Event, axum::Error>> {
    from.mark_changed();
    futures_util::stream::unfold(from, |mut from| async move {
        from.changed().await.ok()?;
        let event = Event::default().json_data(&*from.borrow_and_update());
        Some((event, from))
    })
}

/// `GET /api/happening`.
pub async fn get_happening(
    State(hub): State<Hub>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Response {
    let origin = access::classify(Some(peer), &headers);
    let source = crate::client_report::source(origin);
    let peer_ip = peer.ip().to_string();
    let token = hub.happening_token.as_ref();
    let ok = token.is_some_and(|t| t.accepts(bearer(&headers)));
    if let Err(refused) = automation_gate::gate(origin, token.is_some(), ok) {
        automation_gate::note(
            &hub.happening_refusals,
            REFUSED_LINES,
            &hub.events,
            Refusal {
                ev: "happening",
                word: refused.word(),
                source,
                peer: &peer_ip,
                line: |skipped| refused_line(refused, &peer_ip, skipped),
            },
        );
        return refused.response(&HAPPENING);
    }
    let Some(from) = &hub.happening else {
        return error_response(
            StatusCode::SERVICE_UNAVAILABLE,
            "NO_HAPPENING",
            "This hub does not know what goes on: fohmixer-hub.toml has no [happening]",
        );
    };
    tracing::info!(peer = %peer_ip, source, "a reader of what goes on");
    Sse::new(told(from.clone())).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_line_names_why_and_the_peer() {
        assert_eq!(
            refused_line(Gate::Token, "10.0.0.5", 2),
            "a reader of what goes on is refused (token) from 10.0.0.5; 2 left out before"
        );
        assert_eq!(REFUSED_LINES, 8);
        assert_eq!(PATH, "/api/happening");
    }
}
