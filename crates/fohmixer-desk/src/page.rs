//! What a person does at the mixer's own page, for a test to do: read how its
//! strips stand, move one, and switch its sound off and on. And the windows of
//! its plug-ins, as master-mixer opens them: no window comes, a test reads
//! which one is open.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use wstack_mixer::serve::Desk;
use wstack_mixer::{Device, Level, Value};

/// How a strip stands, or what of it to change.
#[derive(Serialize, Deserialize)]
struct Stands {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fader: Option<Level>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mute: Option<bool>,
    /// Its devices that are on or off, by their names.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    devices: BTreeMap<String, bool>,
}

/// `GET /strips`, and `POST /strips/<id>` with `{"fader": -12.0}`,
/// `{"mute": true}` or `{"devices": {"Gate": false}}`; `POST /plays` with `{"because": "no sound card"}`, or
/// with null: it plays again. `POST /api/window/open`, `keep` and `close`
/// with the [`Which`], and `GET /window`: the one that is open, or null.
pub(crate) fn router(desk: Desk) -> Router {
    let windows = Router::new()
        .route("/api/window/{what}", post(window))
        .route("/window", get(opened))
        .with_state(Opened::default());
    Router::new()
        .route("/strips", get(strips))
        .route("/strips/{id}", post(change))
        .route("/plays", post(plays))
        .with_state(desk)
        .merge(windows)
}

/// A plug-in of a strip.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Which {
    strip: String,
    device: String,
}

/// The one whose window is open.
type Opened = Arc<Mutex<Option<Which>>>;

async fn opened(State(opened): State<Opened>) -> Json<Option<Which>> {
    Json(
        opened
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone(),
    )
}

async fn window(
    State(opened): State<Opened>,
    Path(what): Path<String>,
    Json(which): Json<Which>,
) -> StatusCode {
    let mut opened = opened.lock().unwrap_or_else(PoisonError::into_inner);
    let is_open = opened.as_ref() == Some(&which);
    match &*what {
        "open" => *opened = Some(which),
        "keep" if !is_open => return StatusCode::GONE,
        "close" if is_open => *opened = None,
        "keep" | "close" => {}
        _ => return StatusCode::NOT_FOUND,
    }
    StatusCode::OK
}

/// Why it does not play; none: it plays.
#[derive(Deserialize)]
struct Plays {
    because: Option<String>,
}

async fn plays(State(desk): State<Desk>, Json(plays): Json<Plays>) -> StatusCode {
    desk.ready(plays.because.map_or(Ok(()), Err));
    StatusCode::NO_CONTENT
}

async fn strips(State(desk): State<Desk>) -> Json<BTreeMap<String, Stands>> {
    let state = desk.state();
    let each = state.strips.iter().filter_map(|strip| {
        let now = state.at.get(&strip.id)?;
        let on = |device: &Device| {
            let on = now.devices.get(&device.id)?.on.get()?;
            Some((device.name.clone(), *on))
        };
        let stands = Stands {
            fader: now.fader.as_ref().and_then(Value::get).copied(),
            mute: now.mute.as_ref().and_then(Value::get).copied(),
            devices: strip.devices.iter().filter_map(on).collect(),
        };
        Some((strip.id.clone(), stands))
    });
    Json(each.collect())
}

async fn change(
    State(desk): State<Desk>,
    Path(id): Path<String>,
    Json(to): Json<Stands>,
) -> StatusCode {
    let state = desk.state();
    let strip = state.strips.iter().find(|strip| strip.id == id);
    let devices: Vec<Device> = strip.map_or_else(Vec::new, |strip| strip.devices.clone());
    let there = desk.now(&id, |now| {
        for device in &devices {
            if let Some(on) = to.devices.get(&device.name)
                && let Some(now) = now.devices.get_mut(&device.id)
            {
                now.on = Value::by(*on, "page");
            }
        }
        if let Some(fader) = to.fader {
            now.fader = Some(Value::by(fader, "page"));
        }
        if let Some(mute) = to.mute {
            now.mute = Some(Value::by(mute, "page"));
        }
    });
    if there {
        StatusCode::NO_CONTENT
    } else {
        StatusCode::NOT_FOUND
    }
}
