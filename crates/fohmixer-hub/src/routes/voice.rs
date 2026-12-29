//! `PUT /api/voice` (#360): the tap on the page's key `REC VOICE`
//! (`crate::voice`), for the engineer's login.

use axum::Json;
use axum::extract::State;
use axum::extract::rejection::JsonRejection;
use axum::http::{HeaderMap, StatusCode};
use fohmixer_proto::voice::{VoiceAnswer, VoicePress};

use super::{Rejection, error_response};
use crate::Hub;

pub use fohmixer_proto::voice::VOICE;

pub async fn put_voice(
    State(hub): State<Hub>,
    headers: HeaderMap,
    body: Result<Json<VoicePress>, JsonRejection>,
) -> Result<Json<VoiceAnswer>, Rejection> {
    hub.login.require(&headers)?;
    let refused =
        |status, code: &str, why: &str| Rejection::from(error_response(status, code, why));
    let gone = |code, why| refused(StatusCode::SERVICE_UNAVAILABLE, code, why);
    let Some(voice) = &hub.voice else {
        return Err(gone("NO_VOICE", "fohmixer-hub.toml has no [voice]"));
    };
    let Json(press) =
        body.map_err(|why| refused(StatusCode::BAD_REQUEST, "BAD_PRESS", &why.body_text()))?;
    let answer = voice.press(press).await;
    answer
        .map(Json)
        .ok_or_else(|| gone("STOPPING", "the hub stops"))
}
