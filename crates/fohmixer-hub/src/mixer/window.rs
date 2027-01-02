//! The windows of a mixer's plug-ins (#385), for the page that shows a Pro-Q 4
//! and works it: opened and closed by the mixer, on the hub's own computer.
//!
//! - **In a Live's words:** a strip's `devices` have a path, a name and a
//!   `$ref` here as a track's have, and `is_editor_open` set on one is the
//!   mixer's `/api/window/open` or `/close`. So the router opens and closes
//!   one as it does a Live's.
//! - **Only a mixer on this computer:** another one's windows are on another
//!   screen. The devices of such a one have a name alone.
//! - **`is_editor_open` is always read as false:** to open one that is open
//!   already is no mistake there, and a close goes by the `$ref`, which
//!   never changes.
//! - **In a task of its own** ([`Windows`]): opening takes seconds, and a
//!   fader does not wait for it. What takes longer than [`PATIENCE`] is
//!   answered as done; the window worker looks for the window after that.
//! - **The mixer closes a window that nobody keeps** within 10 s, so the task
//!   says [`KEEP`] by [`KEEP`] that it is still wanted. One that opened when
//!   whoever asked had given up is closed again.
//! - **Nothing else closes one here**, also not a connection that dropped:
//!   the router guards a window before it closes it (`router/eq.rs`), and
//!   somebody may have a hand in it. So a close goes through while the mixer
//!   is away too.

use std::time::{Duration, Instant};

use fohmixer_proto::layout::strip_path;
use fohmixer_proto::path::LomPath;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio::time::MissedTickBehavior;
use tracing::{info, warn};
use wstack_mixer::{Device, State};

use super::{Answers, Written};
use crate::eq::close::EDITOR_OPEN;
use crate::eq::open::NAME;
use crate::eq::walk::{DISPLAY_NAME, PLUGIN};
use crate::http_client::HttpClient;
use crate::live::client::Request;

/// How long an opening may take until it is answered: under the time that a
/// request of the hub has.
pub const PATIENCE: Duration = Duration::from_millis(2500);
/// How often a window that is open is said to be wanted.
pub const KEEP: Duration = Duration::from_secs(3);
/// How long the mixer leaves one open that it heard nothing of.
pub const LASTS: Duration = Duration::from_secs(10);

/// A device, as the mixer's own words name one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Which {
    strip: String,
    device: String,
}

impl Which {
    /// The `$ref` a Live's script would give it.
    fn reference(&self) -> String {
        json!([self.strip, self.device]).to_string()
    }

    fn of_reference(reference: &str) -> Option<Self> {
        let (strip, device) = serde_json::from_str(reference).ok()?;
        Some(Self { strip, device })
    }
}

/// A strip's devices as a Live's script lists a track's.
pub fn list(strip: &str, devices: &[Device]) -> Value {
    let each = devices.iter().enumerate().map(|(place, device)| {
        let which = Which {
            strip: strip.to_string(),
            device: device.id.clone(),
        };
        json!({
            "$ref": which.reference(),
            "path": format!("{} devices {place}", strip_path(strip)),
            "class": PLUGIN,
            "name": device.name,
        })
    });
    each.collect()
}

/// What a device at a path says of itself; none when this is no such question.
pub fn read(state: &State, target: &str, prop: &str) -> Option<Value> {
    let path = LomPath::parse(target).ok()?;
    let [strip, device] = path.steps.as_slice() else {
        return None;
    };
    if (&*strip.attr, &*device.attr) != ("strips", "devices") {
        return None;
    }
    let strip = state
        .strips
        .iter()
        .find(|s| strip.name.as_ref() == Some(&s.id));
    let place = usize::try_from(device.index?).ok()?;
    let device = strip?.devices.get(place)?;
    match prop {
        NAME | DISPLAY_NAME => Some(json!(device.name)),
        EDITOR_OPEN => Some(json!(false)),
        _ => None,
    }
}

/// A window wanted open, or closed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wanted {
    which: Which,
    pub opens: bool,
}

impl Wanted {
    /// What a command of the hub wants, as [`Self::of`].
    pub fn of_command(command: &Value) -> Option<Self> {
        let args = command.get("args")?;
        let reference = command.get("target")?.get("$ref")?.as_str()?;
        let is_set = command.get("name")? == "set_prop";
        let wanted = Self::of(reference, args.get("prop")?.as_str()?, args.get("value")?);
        wanted.filter(|_| is_set)
    }

    /// What a `set_prop` of `prop` on a device's `$ref` wants; none when it is
    /// another.
    pub fn of(reference: &str, prop: &str, value: &Value) -> Option<Self> {
        let which = Which::of_reference(reference).filter(|_| prop == EDITOR_OPEN)?;
        let opens = value.as_bool()?;
        Some(Self { which, opens })
    }
}

/// A request that wants one.
pub(super) struct Ask {
    pub request: Request,
    pub answers: Answers,
    pub wanted: Wanted,
}

/// Why the mixer did not do what it was told.
struct NotDone {
    /// It has no such window open.
    is_gone: bool,
    why: String,
}

/// The mixer's windows, as its routes open, keep and close them.
pub struct Windows {
    http: HttpClient,
    address: String,
    /// [`PATIENCE`], [`KEEP`] and [`LASTS`].
    times: (Duration, Duration, Duration),
    /// The one that is open and kept, and when the mixer last heard of it:
    /// it has one at a time.
    open: Option<(Which, Instant)>,
}

impl Windows {
    /// Those of the mixer at `address`, on this computer.
    pub fn new(http: HttpClient, address: &str) -> Self {
        Self {
            http,
            address: address.trim_end_matches('/').to_string(),
            times: (PATIENCE, KEEP, LASTS),
            open: None,
        }
    }

    async fn say(&self, what: &str, which: &Which) -> Result<(), NotDone> {
        let url = format!("{}/api/window/{what}", self.address);
        let reply = self.http.post_json(&url, &json!(which)).await;
        let reply = reply.map_err(|e| NotDone {
            is_gone: false,
            why: format!("{e:#}"),
        })?;
        (reply.status == 200).then_some(()).ok_or_else(|| {
            let said = reply.snippet();
            NotDone {
                is_gone: matches!(reply.status, 404 | 410),
                why: format!("the mixer does not {what} the window: {said}"),
            }
        })
    }

    /// Says that the one that is open is still wanted, until the mixer says
    /// that it is not open, or did not hear it for so long that it is not.
    async fn keep(&mut self) {
        let Some((which, heard)) = self.open.take() else {
            return;
        };
        let heard = match self.say("keep", &which).await {
            Ok(()) => Instant::now(),
            Err(NotDone { is_gone, why }) => {
                let is_late = heard.elapsed().checked_sub(self.times.2).is_some();
                let is_gone = is_gone || is_late;
                warn!(?which, is_gone, %why, "a plug-in's window at the mixer is not kept");
                if is_gone {
                    return;
                }
                heard
            }
        };
        self.open = Some((which, heard));
    }

    /// Closes one that nobody can see. One that does not close is not kept,
    /// and the mixer closes it by itself.
    async fn shut(&self, which: &Which) {
        let came = self.say("close", which).await;
        let why = came.err().map(|not| not.why);
        info!(
            ?which,
            ?why,
            "a plug-in's window that nobody has is closed at the mixer"
        );
    }

    /// Opens or closes one: `soon` gets what came of it, or that it goes on
    /// when it takes long, and says whether anybody still waited for that.
    async fn ask(
        &mut self,
        Wanted { which, opens }: Wanted,
        soon: impl FnOnce(Result<(), String>) -> bool,
    ) {
        let (came, waited) = {
            let said = self.say(if opens { "open" } else { "close" }, &which);
            let came = async { said.await.map_err(|not| not.why) };
            tokio::pin!(came);
            match tokio::time::timeout(self.times.0, &mut came).await {
                Ok(came) => (came.clone(), soon(came)),
                Err(_) => {
                    let waited = soon(Ok(()));
                    (came.await, waited)
                }
            }
        };
        if let Err(why) = &came {
            warn!(?which, opens, %why, "a plug-in's window at the mixer");
        }
        if opens && came.is_ok() {
            // The mixer has one window: the one before is closed.
            self.open = waited.then(|| (which.clone(), Instant::now()));
            if !waited {
                self.shut(&which).await;
            }
        } else if !opens && self.open.as_ref().is_some_and(|(open, _)| *open == which) {
            // Also one that did not close: the mixer does it when nobody
            // keeps it.
            self.open = None;
        }
    }

    /// Opens and closes what is asked for, one after the other, and keeps
    /// what is open. Ends with the hub's task of this mixer.
    pub(super) async fn attend(
        mut self,
        mut asks: mpsc::UnboundedReceiver<Ask>,
        to: mpsc::UnboundedSender<Written>,
    ) {
        let mut every = tokio::time::interval(self.times.1);
        every.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            let ask = tokio::select! {
                ask = asks.recv() => ask,
                _ = every.tick() => {
                    self.keep().await;
                    continue;
                }
            };
            let Some(Ask {
                request,
                answers,
                wanted,
            }) = ask
            else {
                return;
            };
            // Whoever wanted one and does not wait any more sees none.
            if wanted.opens && request.given_up() {
                continue;
            }
            let soon = |came: Result<(), String>| {
                let waited = !request.given_up();
                let came = came.map(|()| Vec::new());
                let _ = to.send(Written {
                    request,
                    answers,
                    came,
                });
                waited
            };
            self.ask(wanted, soon).await;
        }
    }
}

#[cfg(test)]
#[path = "window_tests.rs"]
mod tests;
