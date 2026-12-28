//! `PUT /api/lock` (#346): the sound engineer's held key, who then has the
//! Ableton sets for themselves or gives them back (`crate::lock`), for the
//! engineer's login.

use axum::Json;
use axum::extract::State;
use axum::extract::rejection::JsonRejection;
use axum::http::{HeaderMap, StatusCode};
use fohmixer_proto::lock::{LockPress, LockView};

use super::{Rejection, error_response};
use crate::Hub;
use crate::lock::NotDone;

pub use fohmixer_proto::lock::LOCK;

pub async fn put_lock(
    State(hub): State<Hub>,
    headers: HeaderMap,
    body: Result<Json<LockPress>, JsonRejection>,
) -> Result<Json<LockView>, Rejection> {
    hub.login.require(&headers)?;
    let refused =
        |status, code: &str, why: &str| Rejection::from(error_response(status, code, why));
    let Some(lock) = &hub.lock else {
        return Err(refused(
            StatusCode::SERVICE_UNAVAILABLE,
            "NO_LOCK",
            "fohmixer-hub.toml has no [lock]",
        ));
    };
    let bad = |why: &str| refused(StatusCode::BAD_REQUEST, "BAD_PRESS", why);
    let Json(press) = body.map_err(|why| bad(&why.body_text()))?;
    lock.press(&press).await.map(Json).map_err(|why| match why {
        NotDone::Wrong(why) => bad(&why),
        NotDone::Refused(why) => refused(StatusCode::BAD_GATEWAY, "LOCK_REFUSED", &why),
    })
}
