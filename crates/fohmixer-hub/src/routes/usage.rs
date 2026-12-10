//! The UI usage log's API (#291, the fleet rule of airuleset#1450):
//!
//! - `POST /api/ui-usage`: a page's batch of control uses
//!   (`fohmixer_proto::usage::UsageBatch`). Open like `/api/client-report`
//!   (the login page's keys are controls too; on the internet path the
//!   Access check guards every route anyway), its body capped at 64 KiB, a
//!   peer's batches on the client reports' budget; the answer is 204 also
//!   over the budget and for a body that does not read (a 4xx would be a
//!   console error on the page).
//! - `GET /api/ui-usage/summary?days=&automation=`: the engineer's login
//!   (`routes/role.rs`); `UsageSummary` of the last `days` days (1 to 400,
//!   default 400; 400 `BAD_DAYS` otherwise), automation's uses only with
//!   `automation=1`. Reads the day files on the blocking pool.

use std::net::SocketAddr;
use std::time::Instant;

use axum::{
    Json,
    extract::{ConnectInfo, Query, State, rejection::JsonRejection},
    http::{HeaderMap, StatusCode},
};
use fohmixer_proto::usage::{UsageBatch, UsageSummary};
use serde::Deserialize;

use crate::Hub;
use crate::auth::{Rejection, error_response};
use crate::client_report::{Admit, RATE_MAX, RATE_WINDOW};
use crate::usage::{days_of, lines_of, wants_automation};

/// The query of `GET /api/ui-usage/summary`.
#[derive(Debug, Deserialize)]
pub struct SummaryQuery {
    pub days: Option<u32>,
    pub automation: Option<String>,
}

/// `POST /api/ui-usage`: keeps a page's uses.
pub async fn post_usage(
    State(hub): State<Hub>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    body: Result<Json<UsageBatch>, JsonRejection>,
) -> StatusCode {
    let key = crate::login_guard::client_key(peer.ip());
    match hub.usage.admit(key, Instant::now()) {
        Admit::Keep => {
            // A body that does not read is answered 204 too (the page does
            // nothing with the answer); its words go to the log, quoted.
            let batch = match body {
                Ok(Json(batch)) => batch,
                Err(rejection) => {
                    tracing::warn!(
                        target: "fohmixer_hub::usage",
                        peer = %peer.ip(),
                        why = ?crate::client_report::clean(&rejection.body_text(), 300),
                        "ui usage: a batch that does not read was dropped",
                    );
                    return StatusCode::NO_CONTENT;
                }
            };
            let (sent, automation) = (batch.uses.len(), batch.automation);
            let lines = lines_of(batch, crate::events::now_ms());
            tracing::debug!(
                target: "fohmixer_hub::usage",
                peer = %peer.ip(),
                sent,
                kept = lines.len(),
                automation,
                "ui usage",
            );
            hub.usage.record(lines);
        }
        Admit::DropFirst => tracing::warn!(
            target: "fohmixer_hub::usage",
            peer = %peer.ip(),
            max = RATE_MAX,
            window_s = RATE_WINDOW.as_secs(),
            "ui usage batches over the budget: dropped until the window ends",
        ),
        Admit::Drop => {}
    }
    StatusCode::NO_CONTENT
}

/// `GET /api/ui-usage/summary`.
pub async fn get_summary(
    State(hub): State<Hub>,
    headers: HeaderMap,
    Query(query): Query<SummaryQuery>,
) -> Result<Json<UsageSummary>, Rejection> {
    hub.auth.require(&headers)?;
    let Some(days) = days_of(query.days) else {
        return Err(Rejection::from(error_response(
            StatusCode::BAD_REQUEST,
            "BAD_DAYS",
            "days is 1 to 400",
        )));
    };
    let automation = wants_automation(query.automation.as_deref());
    let usage = hub.usage.clone();
    let now = crate::events::now_ms();
    let summary = tokio::task::spawn_blocking(move || usage.summary(days, automation, now))
        .await
        .map_err(|_| {
            Rejection::from(error_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                "READ_FAILED",
                "the UI usage could not be read",
            ))
        })?;
    Ok(Json(summary))
}

#[cfg(test)]
#[path = "usage/tests.rs"]
mod tests;
