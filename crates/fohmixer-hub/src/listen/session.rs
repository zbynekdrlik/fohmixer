//! `/ws/audio` (#210): a page listens to one track. The upgrade is of the
//! page's login (its cookie, #321; any role, which then reaches only its
//! own Live instances), and the socket ends with it; the Access check guards
//! the internet path as for every route. Text in: `AudioClientMsg` (`listen_start`, `listen_stop`);
//! text out: `AudioServerMsg::AudioStatus`; binary out: one Opus packet per
//! 20 ms frame.
//!
//! That no page hears it late or holds the track for good is the shared
//! crate's (#325, `wstack_listen::send`): a page that is behind goes on with
//! the newest packets, gets a ping and a word every second (an empty text when
//! there is nothing to say), and is gone after 30 s without an answer. This
//! session asks its [`Line`] beside what it does itself:
//!
//! - Nothing heard for [`NO_SOURCE`] while listening is told `no_source` and
//!   said again every second (and `listening` when packets come back).
//! - Another page starting another track takes the hub's one track: this page
//!   sees the turn change and is told `taken`; a packet of another turn than
//!   its own is not for it.
//! - A start switches its track's rack on first (#238), which can take Live's
//!   3 s for each call. The loop goes on meanwhile ([`Next::Racked`]): a page
//!   takes 3 s without a word for a dead connection.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::ws::{Message, WebSocketUpgrade};
use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use bytes::Bytes;
use fohmixer_proto::listen::{AudioClientMsg, AudioServerMsg, AudioState};
use fohmixer_proto::roles::Role;
use futures_util::{Sink, SinkExt, Stream, StreamExt};
use serde_json::json;
use tokio::sync::broadcast::{Receiver, error::RecvError};
use tokio::sync::{oneshot, watch};
use tokio::time::{Instant, sleep_until};
use wstack_listen::send::{Beat, Line, newest, within};

use super::rack::Outcome;
use super::{Lease, Listen};
use crate::Hub;
use crate::ws::{Opener, opener};

/// Silence that is told `no_source`.
pub const NO_SOURCE: Duration = Duration::from_secs(2);

pub async fn ws_audio(
    ws: WebSocketUpgrade,
    State(hub): State<Hub>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Response {
    let role = match hub.login.require(&headers) {
        Ok(role) => role,
        Err(refused) => return refused.into_response(),
    };
    let Some(listen) = hub.listen.clone() else {
        return crate::routes::error_response(
            StatusCode::SERVICE_UNAVAILABLE,
            "LISTEN_OFF",
            "Listen is off on this hub ([listen] port = 0)",
        );
    };
    let who = opener(peer, &headers);
    ws.on_upgrade(async move |mut socket| {
        let client = hub.next_client();
        tracing::info!(client, peer = %who.peer, source = who.source, "listen: a page's audio socket opened");
        tokio::select! {
            () = session(&mut socket, listen, role, client, &who) => {}
            () = hub.login.over(&headers, role) => crate::ws::end(&mut socket).await,
        }
        tracing::info!(peer = %who.peer, "listen: a page's audio socket closed");
    })
}

/// The text of a status.
pub fn status(state: AudioState, target: Option<(&str, &str)>) -> String {
    let msg = AudioServerMsg::AudioStatus {
        status: state,
        instance: target.map(|(i, _)| i.to_string()),
        track: target.map(|(_, t)| t.to_string()),
    };
    serde_json::to_string(&msg).unwrap_or_default()
}

/// Tells the page this now, and why there is no sound every second from now on.
fn tell(line: &mut Line, state: AudioState, instance: &str, track: &str) -> Message {
    let text = status(state, Some((instance, track)));
    line.silent((state == AudioState::NoSource).then(|| text.clone()));
    Message::Text(text.into())
}

/// A socket's listening: its lease, its packets, the turn and the track.
struct Listening {
    lease: Lease,
    rx: Receiver<(i32, Bytes)>,
    instance: String,
    track: String,
    /// The switch of the track's rack, until it is answered.
    racked: Option<oneshot::Receiver<Outcome>>,
    /// The last packet, or the start.
    last: Instant,
    is_silent: bool,
}

/// What comes next of a page's listening.
enum Next {
    /// The rack has answered; nothing when its answer was lost.
    Racked(Option<Outcome>),
    Packet(Result<(i32, Bytes), RecvError>),
    /// Nothing was heard for [`NO_SOURCE`].
    Silence,
}

impl Listening {
    /// It loses nothing when it is dropped in between.
    async fn next(&mut self) -> Next {
        if let Some(racked) = self.racked.as_mut() {
            let outcome = racked.await.ok();
            self.racked = None;
            return Next::Racked(outcome);
        }
        tokio::select! {
            // After a write that waited long both are there: it was no silence.
            biased;
            packet = newest(&mut self.rx) => Next::Packet(packet),
            () = sleep_until(self.last + NO_SOURCE), if !self.is_silent => Next::Silence,
        }
    }

    /// The start is done, and what the page is told.
    fn started(&mut self, line: &mut Line, racked: Option<&Outcome>) -> Message {
        // The silence counts from here: the device only comes up now.
        self.last = Instant::now();
        self.is(line, told_of(racked))
    }

    fn is(&mut self, line: &mut Line, state: AudioState) -> Message {
        self.is_silent = state == AudioState::NoSource;
        tell(line, state, &self.instance, &self.track)
    }
}

/// The longest instance or track name a page may ask for (a Live track's
/// name is far shorter; the records and lines carry it).
pub const MAX_NAME: usize = 256;

/// Whether a page's instance and track names are within [`MAX_NAME`]
/// characters and not empty.
pub fn names_ok(instance: &str, track: &str) -> bool {
    [instance, track]
        .iter()
        .all(|name| !name.is_empty() && name.chars().count() <= MAX_NAME)
}

/// What a page whose start switched its track's rack (`racked`: the
/// outcome, none when nothing was switched or its answer was lost) is told:
/// `no_source` at once when the track has no `Listen` rack to switch on
/// (#238; the page keeps the track, and a device that comes is heard), else
/// `listening` (a write Live failed is the rack task's warn record only).
pub fn told_of(racked: Option<&Outcome>) -> AudioState {
    match racked {
        Some(Outcome::Missing(_)) => AudioState::NoSource,
        _ => AudioState::Listening,
    }
}

/// What a page's start gets: listening, or the state it is told.
fn start(
    listen: &Arc<Listen>,
    role: Role,
    who: (u64, &str),
    instance: &str,
    track: &str,
) -> Result<Listening, AudioState> {
    if !names_ok(instance, track) || !role.reaches(instance) {
        return Err(AudioState::Refused);
    }
    let set = listen.set_name(instance).ok_or(AudioState::NoSource)?;
    let rx = listen.subscribe();
    let mut lease = listen.start(instance, &set, track, who.0, who.1);
    Ok(Listening {
        racked: lease.take_rack(),
        lease,
        rx,
        instance: instance.to_string(),
        track: track.to_string(),
        last: Instant::now(),
        is_silent: false,
    })
}

/// The page at `socket`, number `client`, until it is gone.
async fn session<S, E>(socket: &mut S, listen: Arc<Listen>, role: Role, client: u64, who: &Opener)
where
    S: Stream<Item = Result<Message, E>> + Sink<Message, Error = E> + Unpin,
{
    let mut line = Line::new();
    let mut listening: Option<Listening> = None;
    // The turn now: a turn not this page's own means its track was taken.
    let mut turns: watch::Receiver<i32> = listen.turns();
    loop {
        let has = listening.is_some();
        let out = tokio::select! {
            message = socket.next() => {
                let text = match message {
                    Some(Ok(Message::Text(text))) => text,
                    Some(Ok(Message::Pong(number))) => {
                        line.pong(&number);
                        continue;
                    }
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                    Some(Ok(_)) => {
                        line.heard();
                        continue;
                    }
                };
                line.heard();
                // A new start or a stop first lets go of the old track.
                match serde_json::from_str::<AudioClientMsg>(&text) {
                    Ok(AudioClientMsg::ListenStart { instance, track }) => {
                        listening = None;
                        line.silent(None);
                        match start(&listen, role, (client, &who.peer), &instance, &track) {
                            Ok(l) => {
                                listen.events.record("listen", json!({"what": "page", "on": true,
                                    "instance": instance, "track": track, "peer": who.peer}));
                                let l = listening.insert(l);
                                if l.racked.is_some() {
                                    continue;
                                }
                                l.started(&mut line, None)
                            }
                            Err(state) => tell(&mut line, state, &instance, &track),
                        }
                    }
                    Ok(AudioClientMsg::ListenStop) => {
                        line.silent(None);
                        if listening.take().is_some() {
                            listen.events.record("listen", json!({"what": "page", "on": false, "peer": who.peer}));
                        }
                        Message::Text(status(AudioState::Stopped, None).into())
                    }
                    Err(_) => Message::Text(status(AudioState::Refused, None).into()),
                }
            }
            taken = turns.changed(), if has => {
                let turn = taken.ok().map(|()| *turns.borrow_and_update());
                // The newest start took the track: this page stops.
                match listening.take_if(|l| turn != Some(l.lease.turn())) {
                    Some(mut l) => l.is(&mut line, AudioState::Taken),
                    None => continue,
                }
            }
            next = async {
                match listening.as_mut() {
                    Some(l) => l.next().await,
                    None => std::future::pending().await,
                }
            } => {
                let Some(l) = listening.as_mut() else { continue };
                match next {
                    Next::Racked(outcome) => l.started(&mut line, outcome.as_ref()),
                    Next::Silence => l.is(&mut line, AudioState::NoSource),
                    Next::Packet(Ok((turn, packet))) => {
                        if turn != l.lease.turn() {
                            continue;
                        }
                        l.last = Instant::now();
                        if l.is_silent {
                            let again = l.is(&mut line, AudioState::Listening);
                            if !within(socket.send(again)).await {
                                break;
                            }
                        }
                        if !line.takes() {
                            continue;
                        }
                        Message::Binary(packet)
                    }
                    Next::Packet(Err(RecvError::Lagged(_))) => continue,
                    Next::Packet(Err(RecvError::Closed)) => break,
                }
            }
            beat = line.beat() => match beat {
                Beat::Ping(number) => Message::Ping(number.into()),
                Beat::Say(why) => Message::Text(why.into()),
                Beat::Gone => break,
            },
        };
        if !within(socket.send(out)).await {
            break;
        }
    }
}

#[cfg(test)]
mod tests;
