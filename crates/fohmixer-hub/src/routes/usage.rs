//! The UI usage log's API (#291, the fleet rule of airuleset#1450):
//!
//! - `POST /api/ui-usage`: a page's batch of control uses
//!   (`fohmixer_proto::usage::UsageBatch`), with any login's token (#291's
//!   review: open, any device on the LAN could fill the files and pollute
//!   the summary; the login page's uses wait in the page until its login
//!   and go with its token, so no open route is needed); 401 without one.
//!   Its body capped at 64 KiB; a peer's uses on their budget
//!   (`usage::USES_MAX`, counted in uses); the answer is 204 also over the
//!   budget and for a body that does not read, counted `unreadable` (the
//!   page puts a batch back only when its send failed: a 204 is taken).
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
use crate::routes::{Rejection, error_response};
use crate::usage::{days_of, lines_of, report_of, wants_automation};

/// The query of `GET /api/ui-usage/summary`.
#[derive(Debug, Deserialize)]
pub struct SummaryQuery {
    pub days: Option<u32>,
    pub automation: Option<String>,
}

/// `POST /api/ui-usage`: keeps a logged-in page's uses.
pub async fn post_usage(
    State(hub): State<Hub>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    body: Result<Json<UsageBatch>, JsonRejection>,
) -> Result<StatusCode, Rejection> {
    hub.login.require(&headers)?;
    // A body that does not read is answered 204 too (nothing in it can be
    // sent again); its words go to the log, quoted.
    let batch = match body {
        Ok(Json(batch)) => batch,
        Err(rejection) => {
            tracing::warn!(
                target: "fohmixer_hub::usage",
                peer = %peer.ip(),
                why = ?crate::client_report::clean(&rejection.body_text(), 300),
                "ui usage: a batch that does not read was dropped",
            );
            hub.usage.unreadable();
            return Ok(StatusCode::NO_CONTENT);
        }
    };
    let report = report_of(&batch);
    let (sent, automation) = (batch.uses.len(), batch.automation);
    let key = crate::peer_budget::client_key(peer.ip());
    let lines = hub.usage.admit(
        key,
        Instant::now(),
        lines_of(batch, crate::events::now_ms()),
        report,
    );
    tracing::debug!(
        target: "fohmixer_hub::usage",
        peer = %peer.ip(),
        sent,
        kept = lines.len(),
        automation,
        "ui usage",
    );
    hub.usage.record(lines);
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /api/ui-usage/summary`.
pub async fn get_summary(
    State(hub): State<Hub>,
    headers: HeaderMap,
    Query(query): Query<SummaryQuery>,
) -> Result<Json<UsageSummary>, Rejection> {
    hub.login.require(&headers)?;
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
