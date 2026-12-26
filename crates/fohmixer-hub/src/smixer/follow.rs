//! The hub follows the stream's source (#314). dcontroller moves the stream
//! between smixer and Live, by itself too when smixer drops out, so a switch
//! by hand would come too late: the pages would move a mixer nobody hears.
//!
//! While the switch's file names an address (`smixer follow <url>`), the hub
//! reads it [`EVERY`] second: dcontroller's answer has the last scene's
//! `name`. [`wanted`] says which mixer that is; any other scene, or no
//! answer, leaves the switch as it is. The file is written only when it says
//! the other mixer, and from there on it is a switch like any other.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use fohmixer_proto::client::FollowStatus;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{SMIXER_FILE, Switch};
use crate::doc_store::DocStore;
use crate::events::EventLog;
use crate::http_client::HttpClient;

/// How often the address is read.
pub const EVERY: Duration = Duration::from_secs(1);
/// How long an answer may take.
pub const LIMIT: Duration = Duration::from_secs(2);
/// Failed looks in a row until it is said that the hub does not follow: one
/// alone is nobody's news.
pub const LOST_AFTER: u32 = 3;

/// The scene that takes the stream from smixer, and the one from Live.
pub const SMIXER_SCENE: &str = "stream mix smixer";
pub const LIVE_SCENE: &str = "stream mix mbc";

/// Whether `scene` takes the stream from smixer; none when it says nothing
/// of the stream.
pub fn wanted(scene: &str) -> Option<bool> {
    match scene {
        SMIXER_SCENE => Some(true),
        LIVE_SCENE => Some(false),
        _ => None,
    }
}

/// What the hub reads of dcontroller's answer.
#[derive(Deserialize)]
struct Last {
    name: String,
}

/// What a look changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Note {
    /// The hub follows the stream no more, and why.
    Lost(String),
    /// It follows again, after so many failed looks.
    Back(u32),
}

/// How the following goes, for `/api/status`.
#[derive(Debug, Default)]
struct Looks {
    url: Option<String>,
    scene: Option<String>,
    failures: u32,
    error: Option<String>,
}

impl Looks {
    /// A look at `url`: its scene, or why there is none. What it changed.
    fn looked(&mut self, url: &str, look: Result<&str, &str>) -> Option<Note> {
        if self.url.as_deref() != Some(url) {
            *self = Self::default();
            self.url = Some(url.to_string());
        }
        match look {
            Ok(scene) => {
                self.scene = Some(scene.to_string());
                self.error = None;
                let failed = std::mem::take(&mut self.failures);
                (failed >= LOST_AFTER).then_some(Note::Back(failed))
            }
            Err(why) => {
                self.failures = self.failures.saturating_add(1);
                self.error = Some(why.to_string());
                (self.failures == LOST_AFTER).then(|| Note::Lost(why.to_string()))
            }
        }
    }
}

/// How the following goes, shared with the status.
#[derive(Debug, Clone, Default)]
pub struct Follow(Arc<Mutex<Looks>>);

impl Follow {
    fn looks(&self) -> MutexGuard<'_, Looks> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `/api/status` `follow`; none while the hub follows nobody.
    pub fn status(&self) -> Option<FollowStatus> {
        let looks = self.looks();
        looks.url.as_ref().map(|url| FollowStatus {
            url: url.clone(),
            scene: looks.scene.clone(),
            error: looks.error.clone(),
        })
    }
}

/// The last scene's name at `url`, or why there is none.
async fn scene(http: &HttpClient, url: &str) -> Result<String, String> {
    let answer = http.get(url).await.map_err(|e| format!("{e:#}"))?;
    if answer.status != 200 {
        return Err(format!("{url} answers {}", answer.status));
    }
    let last: Last = answer.json().map_err(|e| format!("{url}: {e:#}"))?;
    Ok(last.name)
}

/// The address the file of `dir` names now.
fn followed(dir: &Path) -> Option<String> {
    DocStore::<Switch>::open(dir).doc().follow.clone()
}

/// Puts the switch where `scene` wants it, when the file still names `url`
/// and says the other mixer; whether it was moved. The file is read again
/// for it: a command may have written it during the look.
fn turn(dir: &Path, url: &str, scene: &str) -> std::io::Result<bool> {
    let mut store = DocStore::<Switch>::open(dir);
    let mut next = store.doc().clone();
    match wanted(scene) {
        Some(on) if on != next.on && next.follow.as_deref() == Some(url) => next.on = on,
        _ => return Ok(false),
    }
    store.commit(next)?;
    Ok(true)
}

/// One look at `url`: its scene, and the switch put where it wants it.
async fn look(dir: &Path, http: &HttpClient, url: &str) -> Result<(String, bool), String> {
    let scene = scene(http, url).await?;
    let moved = turn(dir, url, &scene).map_err(|e| format!("{SMIXER_FILE}: {e}"))?;
    Ok((scene, moved))
}

/// The `follow` record of a switch, a loss or its end.
fn moved_fields(scene: &str) -> Value {
    json!({"what": "moved", "scene": scene})
}

fn note_fields(note: &Note) -> Value {
    match note {
        Note::Lost(why) => json!({"what": "lost", "error": why}),
        Note::Back(failed) => json!({"what": "back", "failed": failed}),
    }
}

/// Follows the address in `dir`'s file every `every`, while it names one.
pub async fn watch(
    dir: PathBuf,
    http: HttpClient,
    follow: Follow,
    events: EventLog,
    every: Duration,
) {
    let mut tick = tokio::time::interval(every);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tick.tick().await;
        let Some(url) = followed(&dir) else {
            *follow.looks() = Looks::default();
            continue;
        };
        let start = Instant::now();
        let look = look(&dir, &http, &url).await;
        if let Ok((scene, true)) = &look {
            tracing::warn!(
                scene,
                ms = start.elapsed().as_millis() as u64,
                "the stream's source moved: the hub goes with it"
            );
            events.record("follow", moved_fields(scene));
        }
        let look = look.as_ref();
        let look = look
            .map(|(scene, _)| scene.as_str())
            .map_err(String::as_str);
        let Some(note) = follow.looks().looked(&url, look) else {
            continue;
        };
        match &note {
            Note::Lost(why) => {
                tracing::warn!(why, "the hub does not follow the stream's source");
            }
            Note::Back(failed) => {
                tracing::info!(failed, "the hub follows the stream's source again");
            }
        }
        events.record("follow", note_fields(&note));
    }
}

#[cfg(test)]
mod tests;
