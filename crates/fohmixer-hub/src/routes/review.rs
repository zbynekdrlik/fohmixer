//! The recordings of the band's mix for the review's page (#320), to read
//! only, and the two things that page writes (#344): what it leaves out
//! ([`VIEW`]), and what makes silence in the hall ([`HUSH`], for a page
//! whose socket is dead); for the engineer's login; the addresses and the
//! answers are `fohmixer_proto::review::reads`. What is told is `review/read.rs`; every
//! file is read on the blocking pool, a recording's own two as they are
//! sent, never whole in memory, with byte ranges (`206`, `416`).
//!
//! A recording is found by its name in the index and nowhere else: a name
//! the hub would not make, a file being written and any path are 404. A hub
//! without `[review]` has no days.

use std::io;
use std::path::PathBuf;

use axum::extract::rejection::JsonRejection;
use axum::extract::{DefaultBodyLimit, Query, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use fohmixer_proto::layout::FaderLaw;
use fohmixer_proto::review::Recording;
use fohmixer_proto::review::hall::HallAsk;
use fohmixer_proto::review::reads::{ReviewDays, ReviewLook, ReviewLooks, ReviewSongs};
use fohmixer_proto::review::view::ReviewView;
use fohmixer_proto::sectors::StripRef;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use mime_guess::Mime;
use serde::Deserialize;
use tower::ServiceExt as _;
use tower_http::services::ServeFile;
use tower_http::set_header::SetResponseHeaderLayer;

use super::{Rejection, error_response};
use crate::Hub;
use crate::colors::ColorStore;
use crate::config::ReviewCfg;
use crate::day_files::parse_ymd;
use crate::review::keep;
use crate::review::read::{self, Take};
use crate::review::times::day_named;
use crate::router::{HallMsg, RULES_CLIENT, RouterMsg};

pub use fohmixer_proto::review::hall::HUSH;
pub use fohmixer_proto::review::reads::{DAYS, HISTORY, LOOKS, SONGS, SOUND};
pub use fohmixer_proto::review::view::VIEW;

/// The most a page's choice takes.
const VIEW_BYTES: usize = 65_536;

/// The reads. Nothing of them is kept by a browser: they are a login's.
pub fn routes() -> Router<Hub> {
    let no_store = HeaderValue::from_static("no-store");
    Router::new()
        .route(DAYS, get(get_days))
        .route(SONGS, get(get_songs))
        .route(HISTORY, get(get_history))
        .route(SOUND, get(get_sound))
        .route(LOOKS, get(get_looks))
        .route(
            VIEW,
            get(get_view)
                .put(put_view)
                .layer(DefaultBodyLimit::max(VIEW_BYTES)),
        )
        .route(HUSH, post(hall_hush))
        .layer(SetResponseHeaderLayer::overriding(
            header::CACHE_CONTROL,
            no_store,
        ))
}

#[derive(Debug, Deserialize)]
pub struct DayQuery {
    pub day: String,
}

#[derive(Debug, Deserialize)]
pub struct FileQuery {
    pub file: String,
}

/// Runs `work` on the blocking pool; what the disk refuses is a 500.
async fn off_runtime<T: Send + 'static>(
    work: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> Result<T, Rejection> {
    let done = tokio::task::spawn_blocking(work).await;
    done.map_err(io::Error::other).flatten().map_err(|error| {
        tracing::warn!(error = %error, "review: the recordings cannot be read");
        Rejection::from(error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "READ_FAILED",
            "the recordings could not be read",
        ))
    })
}

async fn get_days(
    State(hub): State<Hub>,
    headers: HeaderMap,
) -> Result<Json<ReviewDays>, Rejection> {
    hub.login.require(&headers)?;
    let Some(cfg) = hub.config.review.clone() else {
        return Ok(Json(ReviewDays::default()));
    };
    let hall = cfg.hall.is_some();
    let days = off_runtime(move || read::days(&cfg.folder, &TimeZone::system()));
    Ok(Json(ReviewDays {
        days: days.await?,
        hall,
    }))
}

async fn get_songs(
    State(hub): State<Hub>,
    headers: HeaderMap,
    Query(query): Query<DayQuery>,
) -> Result<Json<ReviewSongs>, Rejection> {
    hub.login.require(&headers)?;
    let day = day_named(&query.day).ok_or_else(|| {
        let why = "a day is written YYYY-MM-DD";
        Rejection::from(error_response(StatusCode::BAD_REQUEST, "BAD_DAY", why))
    })?;
    let Some(cfg) = hub.config.review.clone() else {
        let none = read::songs(day, Vec::new(), &[], Vec::new(), Vec::new());
        return Ok(Json(none));
    };
    let songs = off_runtime(move || songs_of(&hub, &cfg, day));
    Ok(Json(songs.await?))
}

fn songs_of(hub: &Hub, cfg: &ReviewCfg, day: Date) -> io::Result<ReviewSongs> {
    let takes = read::of_day(&cfg.folder, &TimeZone::system(), day)?;
    // The mics are kept by the UTC day, as the recordings.
    let mut utc: Vec<&str> = takes.iter().map(|t| t.recording.day.as_str()).collect();
    utc.dedup();
    let mics = utc
        .into_iter()
        .filter_map(parse_ymd)
        .flat_map(|day| hub.trims.of_day(day))
        .collect();
    let backing = backing_of(hub, cfg, &takes).unwrap_or_default();
    Ok(read::songs(day, takes, &cfg.services, backing, mics))
}

/// How loud the backing tracks were in each of `takes`; none when nothing
/// says which strip they are, or nothing is known of it.
fn backing_of(hub: &Hub, cfg: &ReviewCfg, takes: &[Take]) -> Option<Vec<Option<i16>>> {
    let label = cfg.backing.as_deref()?;
    let (from, to) = read::window(takes)?;
    let points = hub.layout.current().1?.lufs_points();
    let Some(point) = points.into_iter().find(|point| point.label == label) else {
        tracing::warn!(
            label,
            "review: no strip of [review] backing with a LUFS device"
        );
        return None;
    };
    let of = [(point.instance.clone(), point.target.clone())];
    let seconds = hub.lufs_history.seconds(&of, from, to).ok()?;
    Some(read::backing(takes, &point, seconds.first()?))
}

/// The recording a page names, and one of its files.
async fn found(
    hub: &Hub,
    file: String,
    ending: &'static str,
) -> Result<(Recording, PathBuf), Rejection> {
    let found = match hub.config.review.clone() {
        Some(cfg) => off_runtime(move || read::find(&cfg.folder, &file, ending)).await?,
        None => None,
    };
    found.ok_or_else(|| {
        let why = "no recording of that name";
        Rejection::from(error_response(StatusCode::NOT_FOUND, "NO_RECORDING", why))
    })
}

/// A file as it lies on the disk, or the part of it the request asks for.
async fn send(path: PathBuf, mime: &str, request: Request) -> Response {
    let mime: Mime = mime
        .parse()
        .unwrap_or(mime_guess::mime::APPLICATION_OCTET_STREAM);
    let Ok(answer) = ServeFile::new_with_mime(path, &mime).oneshot(request).await;
    answer.into_response()
}

async fn get_history(
    State(hub): State<Hub>,
    headers: HeaderMap,
    Query(query): Query<FileQuery>,
    request: Request,
) -> Result<Response, Rejection> {
    let role = hub.login.require(&headers)?;
    let (recording, path) = found(&hub, query.file, keep::HISTORY).await?;
    tracing::info!(role = role.as_str(), file = %recording.file, "review: a recording opened");
    Ok(send(path, "application/x-ndjson", request).await)
}

async fn get_sound(
    State(hub): State<Hub>,
    headers: HeaderMap,
    Query(query): Query<FileQuery>,
    request: Request,
) -> Result<Response, Rejection> {
    hub.login.require(&headers)?;
    let (_, path) = found(&hub, query.file, keep::SOUND).await?;
    Ok(send(path, "audio/ogg", request).await)
}

async fn get_looks(
    State(hub): State<Hub>,
    headers: HeaderMap,
    Query(query): Query<FileQuery>,
) -> Result<Json<ReviewLooks>, Rejection> {
    hub.login.require(&headers)?;
    let (recording, _) = found(&hub, query.file, keep::HISTORY).await?;
    let looks = off_runtime(move || Ok(looks_of(&hub, &recording)));
    Ok(Json(looks.await?))
}

async fn get_view(
    State(hub): State<Hub>,
    headers: HeaderMap,
) -> Result<Json<ReviewView>, Rejection> {
    hub.login.require(&headers)?;
    let store = hub.review_view.clone();
    Ok(Json(off_runtime(move || Ok(store.get())).await?))
}

async fn put_view(
    State(hub): State<Hub>,
    headers: HeaderMap,
    body: Result<Json<ReviewView>, JsonRejection>,
) -> Result<StatusCode, Rejection> {
    hub.login.require(&headers)?;
    let refused =
        |why: &str| Rejection::from(error_response(StatusCode::BAD_REQUEST, "BAD_VIEW", why));
    let Json(view) = body.map_err(|why| refused(&why.body_text()))?;
    if let Some(why) = view.problems().first() {
        return Err(refused(why));
    }
    let hidden = view.hidden.len();
    let store = hub.review_view.clone();
    let done = tokio::task::spawn_blocking(move || store.put(view)).await;
    done.map_err(io::Error::other).flatten().map_err(|error| {
        tracing::warn!(error = %error, "review: the page's choice cannot be kept");
        Rejection::from(error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "WRITE_FAILED",
            "the choice could not be kept",
        ))
    })?;
    tracing::info!(hidden, "review: the page's strips chosen");
    Ok(StatusCode::NO_CONTENT)
}

/// The hub stops that hold, or has another one by now: 204 for both.
async fn hall_hush(
    State(hub): State<Hub>,
    headers: HeaderMap,
    body: Result<Json<HallAsk>, JsonRejection>,
) -> Result<StatusCode, Rejection> {
    hub.login.require(&headers)?;
    let bad = |why: &str| Rejection::from(error_response(StatusCode::BAD_REQUEST, "BAD_ASK", why));
    let Json(ask) = body.map_err(|why| bad(&why.body_text()))?;
    if !matches!(ask, HallAsk::Pause { .. } | HallAsk::Off { .. }) {
        return Err(bad("Only a pause or the end is asked for here"));
    }
    hub.route(RouterMsg::Hall(HallMsg::Ask {
        client: RULES_CLIENT,
        ask,
    }));
    Ok(StatusCode::NO_CONTENT)
}

fn looks_of(hub: &Hub, recording: &Recording) -> ReviewLooks {
    let cfg = hub.config.review.as_ref();
    let songs = cfg.map(|cfg| cfg.songs.clone()).unwrap_or_default();
    let unheard = cfg.map(|cfg| cfg.unheard.clone()).unwrap_or_default();
    let Some(layout) = hub.layout.current().1 else {
        return ReviewLooks {
            law: FaderLaw::default(),
            songs,
            unheard,
            strips: Vec::new(),
        };
    };
    let colors = ColorStore::open(&hub.config.data_dir).doc().clone();
    let strips = layout.strips_by_track();
    let points: Vec<_> = strips
        .iter()
        .filter(|(_, strip)| strip.lufs.is_some())
        .map(|(track, _)| (track.instance.clone(), track.target.clone()))
        .collect();
    let looks = strips
        .into_iter()
        .map(|(track, strip)| {
            let color = colors.of(&StripRef {
                instance: track.instance.clone(),
                label: track.label.clone(),
            });
            ReviewLook {
                instance: track.instance,
                label: track.label,
                color,
                home_db: strip.home_db,
                reverb: strip.reverb,
                lufs: strip.lufs,
                readings: Vec::new(),
            }
        })
        .collect();
    let from = i64::try_from(recording.started_ms).unwrap_or(i64::MAX);
    let to = from.saturating_add_unsigned(recording.len_ms);
    let seconds = hub.lufs_history.seconds(&points, from, to);
    ReviewLooks {
        law: layout.config.fader_law.unwrap_or_default(),
        songs,
        unheard,
        strips: read::looks(looks, seconds.unwrap_or_default()),
    }
}
