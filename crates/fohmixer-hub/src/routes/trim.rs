//! `GET /api/trim/days?days=<n>` (#319): the mics' kept lines of the newest
//! `n` days that have some ([`DAYS`] without it, at most [`MOST_DAYS`]) and
//! the trims' changes since (`TrimDays`). Read only; the files are read on
//! the blocking pool.

use axum::{
    Json,
    extract::{Query, State},
};
use fohmixer_proto::trim::TrimDays;
use serde::Deserialize;

use super::lufs::read_failed;
use crate::Hub;
use crate::routes::Rejection;

/// The days without the parameter, and the most asked for (a year of three
/// services a week).
pub const DAYS: usize = 12;
pub const MOST_DAYS: usize = 160;

#[derive(Debug, Deserialize)]
pub struct DaysQuery {
    pub days: Option<usize>,
}

pub async fn get_days(
    State(hub): State<Hub>,
    Query(query): Query<DaysQuery>,
) -> Result<Json<TrimDays>, Rejection> {
    let days = query.days.unwrap_or(DAYS).min(MOST_DAYS);
    let trims = hub.trims.clone();
    let kept = tokio::task::spawn_blocking(move || trims.days(days));
    kept.await.map(Json).map_err(|_| read_failed())
}
