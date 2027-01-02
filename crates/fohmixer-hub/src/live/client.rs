//! One reconnecting client per Live instance (spec §2.4): a task that holds
//! the WebSocket to the FohMixer script on `127.0.0.1:<port>`, or (#184) to
//! the instance link of the hub that holds a linked instance: its `link`
//! URL with a fresh link token per attempt ([`instance_request`]). The
//! link relays a script connection of its own, so everything below holds
//! for both; the link also carries the MBC hub's LUFS datagrams
//! ([`LiveEvent::Lufs`]).
//!
//! - It reconnects with a backoff of 250 ms doubling to 2 s, and never gives
//!   up. A connection is a session only once the script's `connect` names
//!   this instance: a port that answers as another instance (a swapped
//!   `Config.py`) is refused, never used. Until then — offline, connecting,
//!   waiting for `connect` — a request is refused at once (never queued):
//!   its reply is dropped, which the caller reads as [`LiveError::Offline`].
//! - Failed attempts are counted and the last reason kept for
//!   `/api/status`; the first failure of an outage is a warning, the retries
//!   are debug lines.
//! - Frames go out in the order requests arrive, written by a task of their
//!   own: a write that waits (the script reads slowly) never stops the
//!   session from reading the script's frames and stamping its heartbeats
//!   (#9: a heartbeat read late made the instance busy while Live was
//!   fine). Each result is matched by its uuid: a caller's own request
//!   ([`LiveHandle::call`]) gets it back directly, anything else (the
//!   subscription table's requests) goes to the event sink in frame order,
//!   with the value pushes.
//! - The writer task also pings the script every [`KEEPALIVE_MS`] (#140 PR
//!   3a): a script holding the hub's DRY writes counts a hub it heard
//!   nothing from for 1.5 s as gone and falls back to DRY. It pings only
//!   while the router's [`Beat`] is fresh (PR #146 review I1): a router that
//!   hung or panicked stops the pings, and so the fallback. The worst case
//!   from the router's last turn: its beat stays fresh [`BEAT_FRESH_MS`]
//!   (600 ms), so the last ping goes at most 600 ms after it, and the
//!   script falls back 1500 ms after the last ping it heard (plus one Live
//!   tick): about 0.6 + 1.5 = 2.1 s. A process that ended closes its
//!   sockets: the fallback is at once.
//! - Busy: Live's main-thread tick older than 150 ms, or no heartbeat for
//!   300 ms (checked every 50 ms), reported on change with its reason; a
//!   heartbeat after an overdue gap is logged with where it was held.
//!   While busy the state is reported again every 250 ms with the age of
//!   Live's last main-thread tick (#43: the clients' `link`).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use fohmixer_proto::markers::Found;
use futures_util::{Sink, SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

use super::{
    Backoff, ConnectInfo, Frame, LiveValue, busy_reason, late_heartbeat, link_due, parse_frame,
    tick_age_now, wall_ms,
};
use crate::config::InstanceCfg;
use crate::link::{LinkSecret, link_token};
use crate::mixer::Heard;
use crate::smixer::{self, Target};

/// How long a caller waits for a result.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(3);
/// How long a connection attempt may take (TCP and the handshake).
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
/// How often the heartbeat's age is checked for "busy".
pub const BUSY_CHECK: Duration = Duration::from_millis(50);
/// How often the writer pings the script with nothing else to send, in ms
/// (#140 PR 3a): the script counts a hub silent for 1.5 s as gone
/// (`Config.HUB_SILENCE_MS`), three pings missed.
pub const KEEPALIVE_MS: u64 = 500;
/// How often a beat message reaches the router, in ms (PR #146 review I1):
/// its loop stamps the [`Beat`] at every message it handles.
pub const ROUTER_BEAT_MS: u64 = 200;
/// How long a router's [`Beat`] stays fresh after its last stamp, in ms:
/// three beats missed.
pub const BEAT_FRESH_MS: u64 = 600;

/// Whether a beat stamped at `last_ms` is fresh at `now_ms` (the same
/// clock; a stamp after the reading is fresh).
pub fn beat_fresh(now_ms: u64, last_ms: u64) -> bool {
    now_ms.saturating_sub(last_ms) < BEAT_FRESH_MS
}

/// The router's heartbeat (PR #146 review I1): the router stamps it as its
/// loop turns, and the Live clients' writers ping the scripts only while it
/// is fresh, so the pings say the router decides, not only that the
/// process lives. A steady beat (no router drives the client: the tools,
/// the tests) never ages. Its clock is tokio's (paused in the tests).
#[derive(Debug, Clone)]
pub struct Beat {
    start: tokio::time::Instant,
    /// The last stamp, in ms since `start`; none: steady.
    last: Option<Arc<AtomicU64>>,
}

impl Beat {
    /// A beat for a router to stamp, fresh from now.
    pub fn router() -> Self {
        Self {
            start: tokio::time::Instant::now(),
            last: Some(Arc::new(AtomicU64::new(0))),
        }
    }

    /// A beat that never ages.
    pub fn steady() -> Self {
        Self {
            start: tokio::time::Instant::now(),
            last: None,
        }
    }

    /// The router's loop turned now.
    pub fn stamp(&self) {
        if let Some(last) = &self.last {
            last.store(self.elapsed_ms(), Ordering::Relaxed);
        }
    }

    /// Whether the router turned within [`BEAT_FRESH_MS`].
    pub fn fresh(&self) -> bool {
        self.last
            .as_ref()
            .is_none_or(|last| beat_fresh(self.elapsed_ms(), last.load(Ordering::Relaxed)))
    }

    fn elapsed_ms(&self) -> u64 {
        u64::try_from(self.start.elapsed().as_millis()).unwrap_or(u64::MAX)
    }
}

/// What an instance's task reports, in the order the script sent it.
#[derive(Debug, Clone, PartialEq)]
pub enum LiveEvent {
    Connected(ConnectInfo),
    Disconnected,
    /// Live's main-thread health: on every busy change (`changed`, with its
    /// `reason`) and every `LINK_EVERY` while busy. `tick_age_ms` is the age
    /// of Live's last main-thread tick as the hub knows it.
    Busy {
        busy: bool,
        changed: bool,
        tick_age_ms: f64,
        reason: Option<String>,
    },
    /// The result of a request sent with [`LiveHandle::send`].
    Result {
        uuid: String,
        data: Vec<Value>,
    },
    Values(Vec<LiveValue>),
    /// The script closed the connection with a reason (PR #146 review M5;
    /// `close_words`: e.g. `1001 silent`, a script 1.13.0+ that heard
    /// nothing from the hub for 1.5 s), just before [`LiveEvent::Disconnected`].
    Closed {
        why: String,
    },
    /// The script said its set goes: another one is loaded, or Live closes
    /// (#319); just before [`LiveEvent::Disconnected`]. A connection that
    /// only dropped has none.
    SetClosed,
    /// The script owes a silent start (#373), or owes none any more; told at
    /// each change, none owed at a connect.
    StartOwed(bool),
    /// Another mixer from now on (#314): smixer, or Live (`port`: a local
    /// instance's, 0 for a linked one). Told before the next connection.
    Smixer {
        on: bool,
        port: u16,
    },
    /// A mixer that is no Live is there and does not play, and why, in its
    /// own words (#385); none: it plays, or it is away.
    NotPlaying(Option<String>),
    /// A LUFS device's datagram the instance link passed on (#184): for the
    /// hub's LUFS parser, as if its own listener had read it.
    Lufs {
        osc: Vec<u8>,
    },
    /// The strips of a mixer that is no Live, with their markers (#379):
    /// after its connect, and when its list or a name in it changes.
    Strips(Vec<Found>),
    /// How loud the strips of such a mixer are, a few times a second.
    Loudness(Vec<Heard>),
}

/// Where the events go: called with the instance name, from its task.
pub type Events = Arc<dyn Fn(&str, LiveEvent) + Send + Sync>;

/// Why a request got no result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LiveError {
    /// Not connected (or the connection ended before the result).
    Offline,
    /// No result within [`REQUEST_TIMEOUT`].
    Timeout,
    /// The script refused the whole request.
    Refused(String),
}

impl std::fmt::Display for LiveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Offline => write!(f, "instance offline"),
            Self::Timeout => write!(f, "no result within {} s", REQUEST_TIMEOUT.as_secs()),
            Self::Refused(message) => write!(f, "refused: {message}"),
        }
    }
}

type Reply = oneshot::Sender<Result<Vec<Value>, LiveError>>;

/// A request for the script. Dropping it unanswered (offline, or the
/// connection ends) tells its caller [`LiveError::Offline`].
pub(crate) struct Request {
    uuid: String,
    pub(crate) commands: Vec<Value>,
    reply: Option<Reply>,
}

impl Request {
    /// Its caller waited for the answer and gave up: to them it is not done.
    pub(crate) fn given_up(&self) -> bool {
        self.reply.as_ref().is_some_and(Reply::is_closed)
    }

    /// Gives its caller the result; the event to tell when nobody waits
    /// for it.
    pub(crate) fn answer(self, data: Vec<Value>) -> Option<LiveEvent> {
        let uuid = self.uuid;
        match self.reply {
            Some(reply) => {
                let _ = reply.send(Ok(data));
                None
            }
            None => Some(LiveEvent::Result { uuid, data }),
        }
    }
}

/// The instance as the hub last saw it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Snapshot {
    pub online: bool,
    pub busy: bool,
    pub info: ConnectInfo,
    pub main_tick_age_ms: Option<f64>,
    /// Failed connection attempts since the last session.
    pub connect_failures: u64,
    /// Why the last attempt failed, until a session starts.
    pub last_error: Option<String>,
}

/// The handle of one instance's task.
#[derive(Clone)]
pub struct LiveHandle {
    name: String,
    /// Where a local instance is now (#314).
    target: watch::Receiver<Target>,
    /// Whether the mixer is smixer (#314), as [`LiveEvent::Smixer`] told.
    smixer: Arc<AtomicBool>,
    /// Reached through another hub's instance link (#184), or no Live.
    linked: bool,
    /// A mixer that is no Live (#379).
    mixer: bool,
    tx: mpsc::UnboundedSender<Request>,
    snapshot: Arc<Mutex<Snapshot>>,
    requests: Arc<AtomicU64>,
}

fn lock(m: &Mutex<Snapshot>) -> std::sync::MutexGuard<'_, Snapshot> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl LiveHandle {
    /// Starts the task of `cfg`; its events go to `events`. The task ends
    /// when every handle is dropped (or the returned task is aborted). Its
    /// writer pings whatever any router does ([`Beat::steady`]).
    pub fn spawn(cfg: &InstanceCfg, events: Events) -> (Self, JoinHandle<()>) {
        Self::spawn_with(cfg, events, Beat::steady())
    }

    /// [`LiveHandle::spawn`] whose writer pings only while `beat` is fresh
    /// (the hub's: its router's).
    pub fn spawn_with(cfg: &InstanceCfg, events: Events, beat: Beat) -> (Self, JoinHandle<()>) {
        Self::spawn_dialing(cfg, smixer::fixed(cfg), None, events, beat)
    }

    /// [`LiveHandle::spawn_with`] for an instance that may be linked
    /// (#184): `secret` signs its link tokens (none: a linked instance's
    /// every attempt fails with the reason). A local instance is dialled
    /// where `target` says and follows it (#314).
    pub fn spawn_dialing(
        cfg: &InstanceCfg,
        target: watch::Receiver<Target>,
        secret: Option<LinkSecret>,
        events: Events,
        beat: Beat,
    ) -> (Self, JoinHandle<()>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let snapshot = Arc::new(Mutex::new(Snapshot::default()));
        let smixer = Arc::new(AtomicBool::new(false));
        let handle = Self {
            name: cfg.name.clone(),
            target: target.clone(),
            smixer: Arc::clone(&smixer),
            linked: cfg.link.is_some(),
            mixer: false,
            tx,
            snapshot: Arc::clone(&snapshot),
            requests: Arc::new(AtomicU64::new(0)),
        };
        let task = tokio::spawn(run(
            cfg.clone(),
            target,
            secret,
            rx,
            events,
            Shared { snapshot, smixer },
            beat,
        ));
        (handle, task)
    }

    /// The handle of a mixer that is no Live (#379): its own task takes the
    /// requests and says how it is.
    pub(crate) fn without_script(name: &str) -> (Self, mpsc::UnboundedReceiver<Request>, Shared) {
        let (tx, rx) = mpsc::unbounded_channel();
        let shared = Shared {
            snapshot: Arc::new(Mutex::new(Snapshot::default())),
            // While it is away a page says to start smixer, not Live.
            smixer: Arc::new(AtomicBool::new(true)),
        };
        let handle = Self {
            name: name.to_string(),
            target: smixer::fixed(&InstanceCfg {
                name: name.to_string(),
                port: 0,
                link: None,
                mixer: None,
            }),
            smixer: Arc::clone(&shared.smixer),
            linked: true,
            mixer: true,
            tx,
            snapshot: Arc::clone(&shared.snapshot),
            requests: Arc::new(AtomicU64::new(0)),
        };
        (handle, rx, shared)
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// The local port its mixer is on now (a linked one's: 0).
    pub fn port(&self) -> u16 {
        self.target.borrow().port
    }

    /// Whether the mixer is smixer, not Live (#314).
    pub fn smixer(&self) -> bool {
        self.smixer.load(Ordering::SeqCst)
    }

    /// Whether this hub has no script of its own there: another hub holds
    /// the Live (its instance link, #184), or it is a mixer that is no Live.
    pub fn linked(&self) -> bool {
        self.linked
    }

    /// Whether it is a mixer that is no Live (#379): it has strips and no
    /// tracks, devices or transport.
    pub fn is_mixer(&self) -> bool {
        self.mixer
    }

    /// The current state.
    pub fn snapshot(&self) -> Snapshot {
        lock(&self.snapshot).clone()
    }

    /// Sends a request whose result comes back as [`LiveEvent::Result`].
    pub fn send(&self, uuid: String, commands: Vec<Value>) {
        let _ = self.tx.send(Request {
            uuid,
            commands,
            reply: None,
        });
    }

    /// Queues a request now (so requests keep their order) and waits up to
    /// [`REQUEST_TIMEOUT`] for its result slots.
    pub fn call(
        &self,
        commands: Vec<Value>,
    ) -> impl std::future::Future<Output = Result<Vec<Value>, LiveError>> + Send + 'static {
        let n = self.requests.fetch_add(1, Ordering::Relaxed);
        let (reply, result) = oneshot::channel();
        let queued = self
            .tx
            .send(Request {
                uuid: format!("c{n}"),
                commands,
                reply: Some(reply),
            })
            .is_ok();
        async move {
            if !queued {
                return Err(LiveError::Offline);
            }
            match tokio::time::timeout(REQUEST_TIMEOUT, result).await {
                Ok(Ok(result)) => result,
                Ok(Err(_)) => Err(LiveError::Offline),
                Err(_) => Err(LiveError::Timeout),
            }
        }
    }
}

/// A handle with no task and no socket behind it, for the router's unit
/// tests (#140 PR 2b): every request comes to the test's [`Script`], which
/// sees each call's commands and answers it itself.
#[cfg(test)]
pub(crate) fn scripted(name: &str) -> (LiveHandle, Script) {
    let (mut handle, rx, _) = LiveHandle::without_script(name);
    (handle.linked, handle.mixer) = (false, false);
    handle.set_smixer(false);
    (handle, Script { rx })
}

#[cfg(test)]
impl LiveHandle {
    /// Sets a [`scripted`] handle's state online or offline.
    pub(crate) fn set_online(&self, online: bool) {
        lock(&self.snapshot).online = online;
    }

    /// Says its mixer is smixer (#314), or Live.
    pub(crate) fn set_smixer(&self, on: bool) {
        self.smixer.store(on, Ordering::SeqCst);
    }
}

/// The test's side of a [`scripted`] handle.
#[cfg(test)]
pub(crate) struct Script {
    rx: mpsc::UnboundedReceiver<Request>,
}

/// One call a [`scripted`] handle got: its commands, answered by the test.
#[cfg(test)]
pub(crate) struct Asked {
    pub commands: Vec<Value>,
    reply: Reply,
}

#[cfg(test)]
impl Script {
    /// The next call waiting, if any (a subscription table's `send`, which
    /// waits for no answer, is passed over).
    pub(crate) fn try_call(&mut self) -> Option<Asked> {
        while let Ok(request) = self.rx.try_recv() {
            if let Some(reply) = request.reply {
                return Some(Asked {
                    commands: request.commands,
                    reply,
                });
            }
        }
        None
    }
}

#[cfg(test)]
impl Asked {
    /// Live's answer: its slots.
    pub(crate) fn answer(self, slots: Vec<Value>) {
        let _ = self.reply.send(Ok(slots));
    }
}

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// Writes the session's requests to the script, in order, and a ping every
/// [`KEEPALIVE_MS`] (the first one that long after the start) while the
/// router's `beat` is fresh, until a write fails or the session drops its
/// sender. The pings go from here, never from the session's `select!`
/// loop, which never awaits a write (#9).
pub(crate) async fn write_requests<S>(
    mut sink: S,
    mut texts: mpsc::UnboundedReceiver<String>,
    beat: Beat,
) where
    S: Sink<Message> + Unpin,
{
    let every = Duration::from_millis(KEEPALIVE_MS);
    let mut keepalive = tokio::time::interval_at(tokio::time::Instant::now() + every, every);
    keepalive.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        let message = tokio::select! {
            text = texts.recv() => match text {
                Some(text) => Message::Text(text.into()),
                None => return,
            },
            _ = keepalive.tick() => {
                // A router that no longer turns gets no pings sent for it.
                if !beat.fresh() {
                    continue;
                }
                Message::Ping(Default::default())
            }
        };
        if sink.send(message).await.is_err() {
            return;
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum End {
    /// A session ended: reconnect.
    Lost,
    /// The connection never became a session: it closed before the script's
    /// `connect`, or the port answers as another instance.
    Failed(String),
    /// The instance is another mixer now (#314): dial it at once.
    Moved,
    /// Every handle is gone: the task ends.
    Stop,
}

/// Waits for `work` while refusing every request (no session); `None` when
/// every handle is gone.
async fn refusing<T>(
    rx: &mut mpsc::UnboundedReceiver<Request>,
    work: impl std::future::Future<Output = T>,
) -> Option<T> {
    tokio::pin!(work);
    loop {
        tokio::select! {
            out = &mut work => return Some(out),
            request = rx.recv() => {
                // None: every handle is gone. A request is refused: dropping
                // it tells its caller "offline".
                request?;
            }
        }
    }
}

/// What a script's close frame says (PR #146 review M5): its code and its
/// reason (`1001 silent`), its code alone without a reason; none for a
/// close without a body.
pub(crate) fn close_words(frame: Option<&CloseFrame>) -> Option<String> {
    frame.map(|frame| {
        let code = u16::from(frame.code);
        match frame.reason.as_str() {
            "" => code.to_string(),
            reason => format!("{code} {reason}"),
        }
    })
}

/// The words of a linked instance's attempt with no link secret.
pub const NO_LINK_SECRET: &str = "no link secret: run fohmixer-hub link set-secret";

/// The request one connection attempt of `cfg` makes at the Unix time
/// `now` (pure): a local instance's `ws://127.0.0.1:<port>` with no header;
/// a linked one's `link` with `Authorization: Bearer <a new link token>`;
/// a linked one with no `secret` is an error, a failed attempt like any
/// other.
pub fn instance_request(
    cfg: &InstanceCfg,
    secret: Option<&LinkSecret>,
    now: u64,
) -> Result<tokio_tungstenite::tungstenite::handshake::client::Request, String> {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
    let Some(link) = &cfg.link else {
        return format!("ws://127.0.0.1:{}", cfg.port)
            .into_client_request()
            .map_err(|e| e.to_string());
    };
    let secret = secret.ok_or_else(|| NO_LINK_SECRET.to_string())?;
    let mut request = link
        .as_str()
        .into_client_request()
        .map_err(|e| e.to_string())?;
    let bearer = format!("Bearer {}", link_token(secret, now));
    let value = bearer
        .parse()
        .map_err(|_| "a link token that is no header".to_string())?;
    request.headers_mut().insert("authorization", value);
    Ok(request)
}

/// Where an instance's script is, for the log lines: its port, or its link.
pub fn place(cfg: &InstanceCfg) -> String {
    match &cfg.link {
        Some(link) => format!("link {link}"),
        None => format!("port {}", cfg.port),
    }
}

/// Whether a failed attempt is the first of an outage (a warning; the
/// retries are debug lines).
pub(crate) fn first_of_outage(failures: u64) -> bool {
    failures == 1
}

/// What a handle reads of its task.
pub(crate) struct Shared {
    snapshot: Arc<Mutex<Snapshot>>,
    smixer: Arc<AtomicBool>,
}

impl Shared {
    /// A mixer that is no Live is there.
    pub(crate) fn connected(&self, info: &ConnectInfo) {
        *lock(&self.snapshot) = Snapshot {
            online: true,
            info: info.clone(),
            ..Snapshot::default()
        };
    }

    /// It is not there, for this reason; whether that is news.
    pub(crate) fn failed(&self, why: &str) -> bool {
        let mut snap = lock(&self.snapshot);
        let news = snap.last_error.as_deref() != Some(why);
        snap.online = false;
        snap.connect_failures += u64::from(news);
        snap.last_error = Some(why.to_string());
        news
    }
}

/// Keeps which mixer it is and tells it, only when it changes.
fn tell_smixer(name: &str, smixer: &AtomicBool, events: &Events, on: bool, port: u16) {
    if smixer.swap(on, Ordering::SeqCst) != on {
        events(name, LiveEvent::Smixer { on, port });
    }
}

async fn run(
    mut cfg: InstanceCfg,
    mut target: watch::Receiver<Target>,
    secret: Option<LinkSecret>,
    mut rx: mpsc::UnboundedReceiver<Request>,
    events: Events,
    shared: Shared,
    beat: Beat,
) {
    let Shared { snapshot, smixer } = shared;
    let mut backoff = Backoff::default();
    let mut failures: u64 = 0;
    loop {
        if cfg.link.is_none() {
            let now = *target.borrow_and_update();
            cfg.port = now.port;
            tell_smixer(&cfg.name, &smixer, &events, now.smixer, now.port);
        }
        let place = place(&cfg);
        let attempt = match instance_request(&cfg, secret.as_ref(), crate::events::now_secs()) {
            Ok(request) => {
                let connect = tokio::time::timeout(
                    CONNECT_TIMEOUT,
                    tokio_tungstenite::connect_async(request),
                );
                // None: the mixer moved meanwhile.
                let connect = async {
                    tokio::select! {
                        attempt = connect => Some(attempt),
                        () = smixer::moved(&mut target) => None,
                    }
                };
                let Some(attempt) = refusing(&mut rx, connect).await else {
                    return;
                };
                let Some(attempt) = attempt else {
                    fresh(&snapshot, &mut backoff, &mut failures);
                    continue;
                };
                attempt.map(|r| r.map_err(|e| e.to_string()))
            }
            Err(why) => Ok(Err(why)),
        };
        let failure = match attempt {
            Ok(Ok((socket, _))) => {
                tracing::debug!(instance = %cfg.name, at = %place, "WebSocket open: waiting for the script's connect");
                let session = Session {
                    name: &cfg.name,
                    place: &place,
                    events: &events,
                    snapshot: &snapshot,
                    smixer: &smixer,
                    linked: cfg.link.is_some(),
                    beat: &beat,
                };
                match session.run(socket, &mut rx, &mut target).await {
                    End::Stop => return,
                    End::Moved => {
                        fresh(&snapshot, &mut backoff, &mut failures);
                        continue;
                    }
                    End::Lost => {
                        backoff.reset();
                        failures = 0;
                        None
                    }
                    End::Failed(why) => Some(why),
                }
            }
            Ok(Err(error)) => Some(error),
            Err(_) => Some("connection attempt timed out".to_string()),
        };
        if let Some(why) = failure {
            failures += 1;
            {
                let mut snap = lock(&snapshot);
                snap.connect_failures = failures;
                snap.last_error = Some(why.clone());
            }
            if first_of_outage(failures) {
                tracing::warn!(instance = %cfg.name, at = %place, error = %why, "no usable FohMixer script: retrying every 2 s at most");
            } else {
                tracing::debug!(instance = %cfg.name, at = %place, failures, error = %why, "still no usable FohMixer script");
            }
        }
        let wait = tokio::time::sleep(backoff.next_delay());
        // True: the mixer moved meanwhile.
        let wait = async {
            tokio::select! {
                () = wait => false,
                () = smixer::moved(&mut target) => true,
            }
        };
        match refusing(&mut rx, wait).await {
            None => return,
            Some(true) => fresh(&snapshot, &mut backoff, &mut failures),
            Some(false) => {}
        }
    }
}

/// Another mixer (#314): the last one's failures say nothing of it.
fn fresh(snapshot: &Mutex<Snapshot>, backoff: &mut Backoff, failures: &mut u64) {
    backoff.reset();
    *failures = 0;
    let mut snap = lock(snapshot);
    snap.connect_failures = 0;
    snap.last_error = None;
}

/// One connection's state.
struct Session<'a> {
    name: &'a str,
    /// Its port or its link, for the words of a refusal.
    place: &'a str,
    events: &'a Events,
    snapshot: &'a Mutex<Snapshot>,
    smixer: &'a AtomicBool,
    /// Reached through a link, which says its mixer itself (#314).
    linked: bool,
    beat: &'a Beat,
}

/// The busy state of one connection.
struct Health {
    connected: bool,
    /// The link said which mixer it leads to (#314).
    told: bool,
    /// The script owes a silent start (#373).
    start_owed: bool,
    busy: bool,
    age_ms: f64,
    last_heartbeat: Instant,
    /// When the state last went to the router.
    last_link: Instant,
}

impl Session<'_> {
    fn emit(&self, event: LiveEvent) {
        (self.events)(self.name, event);
    }

    /// Reports a busy change, with its reason (`late`: what the heartbeat
    /// that ended a stall says), and the state every `LINK_EVERY` while
    /// busy.
    fn check_busy(&self, health: &mut Health, late: Option<&str>) {
        let since = health.last_heartbeat.elapsed();
        let reason = busy_reason(health.age_ms, since);
        let busy = reason.is_some();
        let changed = busy != health.busy;
        let why = reason
            .or_else(|| late.map(str::to_string))
            .unwrap_or_else(|| "heartbeats in time, Live's main thread ticking".to_string());
        if changed {
            health.busy = busy;
            lock(self.snapshot).busy = busy;
            tracing::info!(
                instance = self.name,
                busy,
                main_tick_age_ms = health.age_ms,
                reason = why.as_str(),
                "Live busy changed"
            );
        }
        if link_due(changed, busy, health.last_link.elapsed()) {
            health.last_link = Instant::now();
            self.emit(LiveEvent::Busy {
                busy,
                changed,
                tick_age_ms: tick_age_now(health.age_ms, since),
                reason: changed.then_some(why),
            });
        }
    }

    async fn run(
        &self,
        socket: Socket,
        rx: &mut mpsc::UnboundedReceiver<Request>,
        target: &mut watch::Receiver<Target>,
    ) -> End {
        let (sink, mut stream) = socket.split();
        // Requests go out through their own task, so this loop never waits
        // for a write and keeps reading the script's frames.
        let (out, texts) = mpsc::unbounded_channel::<String>();
        let mut writer = tokio::spawn(write_requests(sink, texts, self.beat.clone()));
        let mut pending: HashMap<String, Reply> = HashMap::new();
        let mut health = Health {
            connected: false,
            told: false,
            start_owed: false,
            busy: false,
            age_ms: 0.0,
            last_heartbeat: Instant::now(),
            last_link: Instant::now(),
        };
        // What the script's close frame said, if it said anything.
        let mut closed: Option<String> = None;
        let mut tick = tokio::time::interval(BUSY_CHECK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let end = loop {
            tokio::select! {
                frame = stream.next() => {
                    let text = match frame {
                        Some(Ok(Message::Text(text))) => text,
                        Some(Ok(Message::Close(frame))) => {
                            closed = close_words(frame.as_ref());
                            break End::Lost;
                        }
                        Some(Err(_)) | None => break End::Lost,
                        Some(Ok(_)) => continue,
                    };
                    match parse_frame(text.as_str()) {
                        Ok(Frame::Disconnect) => {
                            tracing::info!(instance = self.name, "the script said disconnect (a set load or Live closing)");
                            self.emit(LiveEvent::SetClosed);
                            break End::Lost;
                        }
                        Ok(Frame::Connect(info)) if info.instance != self.name => {
                            // A swapped port: commands and STAGE AUT writes
                            // would go to the wrong Live.
                            break End::Failed(format!(
                                "{} answers as instance {:?}, not {:?}",
                                self.place, info.instance, self.name
                            ));
                        }
                        Ok(frame) => self.on_frame(frame, &mut health, &mut pending),
                        Err(error) => {
                            tracing::warn!(instance = self.name, error, "unreadable frame from the script");
                        }
                    }
                }
                request = rx.recv() => {
                    let Some(request) = request else { break End::Stop };
                    if !health.connected {
                        // No session yet (no `connect`): refused, as offline.
                        continue;
                    }
                    let text = json!({"uuid": request.uuid, "commands": request.commands}).to_string();
                    if out.send(text).is_err() {
                        // The writer ended: dropped with the request, its
                        // caller reads "offline".
                        break End::Lost;
                    }
                    if let Some(reply) = request.reply {
                        pending.insert(request.uuid, reply);
                    }
                }
                // A write failed: the connection is gone.
                _ = &mut writer => break End::Lost,
                () = smixer::moved(target) => break End::Moved,
                _ = tick.tick() => {
                    if health.connected {
                        self.check_busy(&mut health, None);
                    }
                }
            }
        };
        writer.abort();
        if !health.connected {
            return match end {
                End::Lost => {
                    End::Failed("the connection closed before the script's connect".into())
                }
                other => other,
            };
        }
        *lock(self.snapshot) = Snapshot::default();
        tracing::info!(
            instance = self.name,
            close = ?closed.as_deref().unwrap_or("-"),
            "disconnected from the FohMixer script"
        );
        if let Some(why) = closed {
            self.emit(LiveEvent::Closed { why });
        }
        self.emit(LiveEvent::Disconnected);
        end
    }

    fn on_frame(&self, frame: Frame, health: &mut Health, pending: &mut HashMap<String, Reply>) {
        match frame {
            Frame::Connect(info) => {
                tracing::info!(
                    instance = self.name,
                    set_name = %info.set_name,
                    live_version = %info.live_version,
                    script_version = %info.script_version,
                    "script connected"
                );
                // A link of an older hub says nothing: it leads to Live.
                if self.linked && !health.told {
                    tell_smixer(self.name, self.smixer, self.events, false, 0);
                }
                health.connected = true;
                health.busy = false;
                health.last_heartbeat = Instant::now();
                // Every field spelled out: no struct-update base (its
                // "delete field" mutants escape the recheck's --re filter).
                *lock(self.snapshot) = Snapshot {
                    online: true,
                    busy: false,
                    info: info.clone(),
                    main_tick_age_ms: None,
                    connect_failures: 0,
                    last_error: None,
                };
                self.emit(LiveEvent::Connected(info));
            }
            Frame::Heartbeat {
                main_tick_age_ms,
                gap_ms,
                sent_ms,
                start_owed,
            } => {
                // A heartbeat can come before the connect from a script
                // older than the main-tick transport: it listed a new
                // connection for heartbeats before its sender thread had
                // sent the queued connect, and Live runs it until Live
                // restarts (#5; the current script sends connect first).
                // It is recorded, and busy is checked only once connected.
                let late =
                    late_heartbeat(health.last_heartbeat.elapsed(), gap_ms, sent_ms, wall_ms());
                if let Some(note) = &late {
                    tracing::warn!(instance = self.name, main_tick_age_ms, "{note}");
                }
                health.age_ms = main_tick_age_ms;
                health.last_heartbeat = Instant::now();
                lock(self.snapshot).main_tick_age_ms = Some(main_tick_age_ms);
                if health.connected {
                    self.check_busy(health, late.as_deref());
                    if start_owed != health.start_owed {
                        health.start_owed = start_owed;
                        self.emit(LiveEvent::StartOwed(start_owed));
                    }
                }
            }
            Frame::Result { uuid, data } => match pending.remove(&uuid) {
                Some(reply) => {
                    let _ = reply.send(Ok(data));
                }
                None => self.emit(LiveEvent::Result { uuid, data }),
            },
            Frame::Values(items) => self.emit(LiveEvent::Values(items)),
            Frame::Smixer(on) if self.linked => {
                health.told = true;
                tell_smixer(self.name, self.smixer, self.events, on, 0);
            }
            // Only a link says it: a script's own word moves nothing.
            Frame::Smixer(_) => {}
            Frame::Lufs(osc) => self.emit(LiveEvent::Lufs { osc }),
            Frame::Error { uuid, message } => {
                tracing::warn!(instance = self.name, uuid = ?uuid, message, "the script refused a request");
                let Some(uuid) = uuid else { return };
                match pending.remove(&uuid) {
                    Some(reply) => {
                        let _ = reply.send(Err(LiveError::Refused(message)));
                    }
                    None => self.emit(LiveEvent::Result {
                        uuid,
                        data: Vec::new(),
                    }),
                }
            }
            Frame::Disconnect => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn linked(link: Option<&str>, port: u16) -> InstanceCfg {
        InstanceCfg {
            name: "mbc".into(),
            port,
            link: link.map(str::to_string),
            mixer: None,
        }
    }

    #[test]
    fn a_local_instance_dials_loopback_without_a_header() {
        let request = instance_request(&linked(None, 39103), None, 1_000).unwrap();
        assert_eq!(request.uri().to_string(), "ws://127.0.0.1:39103/");
        assert!(request.headers().get("authorization").is_none());
        assert_eq!(place(&linked(None, 39103)), "port 39103");
    }

    #[test]
    fn a_linked_instance_dials_its_link_with_a_fresh_token() {
        let secret = LinkSecret::from_bytes([8; 32]);
        let cfg = linked(Some("ws://10.0.0.5:39201"), 0);
        let request = instance_request(&cfg, Some(&secret), 1_000).unwrap();
        assert_eq!(request.uri().to_string(), "ws://10.0.0.5:39201/");
        let header = request
            .headers()
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        assert_eq!(
            crate::link::link_claims_ok(header.as_deref(), &secret, 1_060),
            Ok(()),
            "a hub token of the secret, valid 60 s"
        );
        assert_eq!(
            crate::link::link_claims_ok(header.as_deref(), &secret, 1_061),
            Err(crate::link::LinkRefusal::Expired)
        );
        let later = instance_request(&cfg, Some(&secret), 2_000).unwrap();
        assert_ne!(
            later.headers().get("authorization"),
            request.headers().get("authorization"),
            "a new token per attempt"
        );
        assert_eq!(place(&cfg), "link ws://10.0.0.5:39201");
    }

    #[test]
    fn a_linked_instance_without_a_secret_fails_with_a_reason() {
        let cfg = linked(Some("ws://10.0.0.5:39201"), 0);
        assert_eq!(
            instance_request(&cfg, None, 1_000).err().as_deref(),
            Some(NO_LINK_SECRET)
        );
    }

    #[tokio::test]
    async fn a_linked_instance_without_a_secret_counts_its_failed_attempts() {
        let events: Events = Arc::new(|_: &str, _: LiveEvent| {});
        let (handle, task) = LiveHandle::spawn_dialing(
            &linked(Some("ws://127.0.0.1:9"), 0),
            smixer::fixed(&linked(Some("ws://127.0.0.1:9"), 0)),
            None,
            events,
            Beat::steady(),
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let snap = handle.snapshot();
            if snap.connect_failures >= 1 {
                assert_eq!(snap.last_error.as_deref(), Some(NO_LINK_SECRET));
                assert!(!snap.online);
                break;
            }
            assert!(Instant::now() < deadline, "{snap:?}");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        task.abort();
    }

    #[test]
    fn only_the_first_failure_of_an_outage_warns() {
        assert!(first_of_outage(1));
        assert!(!first_of_outage(0));
        assert!(!first_of_outage(2));
    }

    #[tokio::test]
    async fn a_request_while_connecting_is_refused_at_once() {
        // A port that accepts TCP but never answers the WebSocket handshake:
        // the task waits CONNECT_TIMEOUT for it.
        let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = silent.local_addr().unwrap().port();
        let events: Events = Arc::new(|_: &str, _: LiveEvent| {});
        let (handle, _task) = LiveHandle::spawn(
            &InstanceCfg {
                name: "band".into(),
                port,
                link: None,
                mixer: None,
            },
            events,
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
        let started = Instant::now();
        let refused = handle
            .call(vec![
                json!({"target": "live_set", "name": "get_prop", "args": {"prop": "tempo"}}),
            ])
            .await;
        assert_eq!(refused, Err(LiveError::Offline));
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "refused at once, not queued for the next session: {:?}",
            started.elapsed()
        );
        // The attempt times out and is counted with its reason.
        let deadline = Instant::now() + CONNECT_TIMEOUT + Duration::from_secs(2);
        while handle.snapshot().connect_failures == 0 {
            assert!(Instant::now() < deadline, "{:?}", handle.snapshot());
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(
            handle.snapshot().last_error.as_deref(),
            Some("connection attempt timed out")
        );
        drop(silent);
    }

    /// What a writer sent, and when (on tokio's clock, since `start`).
    type Sent = Arc<Mutex<Vec<(Duration, Message)>>>;

    /// A sink that keeps every message with its time in `sent` (taken by
    /// value: the sink borrows nothing, so a task can own it).
    fn recording(
        start: tokio::time::Instant,
        sent: Sent,
    ) -> std::pin::Pin<Box<impl Sink<Message, Error = std::convert::Infallible>>> {
        Box::pin(futures_util::sink::unfold(
            (),
            move |(), message: Message| {
                let sent = Arc::clone(&sent);
                async move {
                    sent.lock().unwrap().push((start.elapsed(), message));
                    Ok::<(), std::convert::Infallible>(())
                }
            },
        ))
    }

    #[tokio::test(start_paused = true)]
    async fn the_writer_pings_every_500_ms() {
        // #140 PR 3a: the script counts a hub silent for 1.5 s as gone.
        assert_eq!(KEEPALIVE_MS, 500);
        let start = tokio::time::Instant::now();
        let sent: Sent = Arc::default();
        let (out, texts) = mpsc::unbounded_channel::<String>();
        let writer = tokio::spawn(write_requests(
            recording(start, Arc::clone(&sent)),
            texts,
            Beat::steady(),
        ));
        tokio::time::sleep(Duration::from_millis(1250)).await;
        let pings = |sent: &Sent| -> Vec<Duration> {
            sent.lock()
                .unwrap()
                .iter()
                .filter(|(_, m)| matches!(m, Message::Ping(_)))
                .map(|(at, _)| *at)
                .collect()
        };
        assert_eq!(
            pings(&sent),
            vec![Duration::from_millis(500), Duration::from_millis(1000)],
            "a ping at 500 and 1000 ms with no request queued"
        );
        // A request goes out as text at once, and the pings go on.
        out.send("{\"uuid\": \"u1\"}".to_string()).unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
        let texts: Vec<(Duration, String)> = sent
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(at, m)| match m {
                Message::Text(t) => Some((*at, t.as_str().to_string())),
                _ => None,
            })
            .collect();
        assert_eq!(
            texts,
            vec![(
                Duration::from_millis(1250),
                "{\"uuid\": \"u1\"}".to_string()
            )]
        );
        assert_eq!(
            pings(&sent),
            vec![
                Duration::from_millis(500),
                Duration::from_millis(1000),
                Duration::from_millis(1500)
            ]
        );
        // The session's sender gone, the writer ends.
        drop(out);
        tokio::time::timeout(Duration::from_secs(1), writer)
            .await
            .expect("the writer ends with its sender")
            .unwrap();
    }

    #[test]
    fn a_routers_beat_is_fresh_for_600_ms() {
        // PR #146 review I1: the router stamps it every 200 ms at least.
        assert_eq!((ROUTER_BEAT_MS, BEAT_FRESH_MS), (200, 600));
        assert!(beat_fresh(0, 0));
        assert!(beat_fresh(599, 0));
        assert!(!beat_fresh(600, 0), "600 ms old");
        assert!(!beat_fresh(5000, 1000));
        assert!(beat_fresh(1000, 1000));
        assert!(beat_fresh(10, 20), "a stamp after the reading");
    }

    #[tokio::test(start_paused = true)]
    async fn a_routers_beat_ages_unless_stamped_and_a_steady_one_never() {
        let beat = Beat::router();
        assert!(beat.fresh(), "fresh from its start");
        tokio::time::sleep(Duration::from_millis(599)).await;
        assert!(beat.fresh());
        tokio::time::sleep(Duration::from_millis(1)).await;
        assert!(!beat.fresh(), "600 ms without a stamp");
        beat.stamp();
        assert!(beat.fresh());
        let copy = beat.clone();
        tokio::time::sleep(Duration::from_millis(700)).await;
        assert!(!copy.fresh());
        copy.stamp();
        assert!(beat.fresh(), "a copy shares the stamp");
        let steady = Beat::steady();
        tokio::time::sleep(Duration::from_secs(10)).await;
        assert!(steady.fresh(), "a beat no router drives never ages");
    }

    #[tokio::test(start_paused = true)]
    async fn the_writer_pings_only_while_the_routers_beat_is_fresh() {
        // PR #146 review I1: a router that hung or panicked stamps no more,
        // so its writers stop pinging and the script falls back to DRY.
        let start = tokio::time::Instant::now();
        let beat = Beat::router();
        let sent: Sent = Arc::default();
        let (_out, texts) = mpsc::unbounded_channel::<String>();
        let writer = tokio::spawn(write_requests(
            recording(start, Arc::clone(&sent)),
            texts,
            beat.clone(),
        ));
        let pings = |sent: &Sent| -> Vec<Duration> {
            sent.lock()
                .unwrap()
                .iter()
                .filter(|(_, m)| matches!(m, Message::Ping(_)))
                .map(|(at, _)| *at)
                .collect()
        };
        tokio::time::sleep(Duration::from_millis(1100)).await;
        assert_eq!(
            pings(&sent),
            vec![Duration::from_millis(500)],
            "none at 1000 ms: the beat is 1000 ms old"
        );
        beat.stamp();
        tokio::time::sleep(Duration::from_millis(1000)).await;
        assert_eq!(
            pings(&sent),
            vec![Duration::from_millis(500), Duration::from_millis(1500)],
            "again while fresh, none at 2000 ms"
        );
        writer.abort();
    }

    #[tokio::test(start_paused = true)]
    async fn the_writer_ends_when_a_ping_cannot_be_written() {
        let failing = Box::pin(futures_util::sink::unfold(
            (),
            |(), _message: Message| async move { Err::<(), &str>("the socket is gone") },
        ));
        let (_out, texts) = mpsc::unbounded_channel::<String>();
        let writer = tokio::spawn(write_requests(failing, texts, Beat::steady()));
        tokio::time::timeout(Duration::from_secs(2), writer)
            .await
            .expect("the writer ends at its first failed write")
            .unwrap();
    }

    #[test]
    fn a_close_frame_is_told_by_its_code_and_reason() {
        use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
        let frame = |code: u16, reason: &str| CloseFrame {
            code: CloseCode::from(code),
            reason: reason.to_string().into(),
        };
        assert_eq!(
            close_words(Some(&frame(1001, "silent"))).as_deref(),
            Some("1001 silent")
        );
        assert_eq!(close_words(Some(&frame(1000, ""))).as_deref(), Some("1000"));
        assert_eq!(close_words(None), None);
    }

    #[test]
    fn errors_read_well() {
        assert_eq!(LiveError::Offline.to_string(), "instance offline");
        assert_eq!(LiveError::Timeout.to_string(), "no result within 3 s");
        assert_eq!(LiveError::Refused("bad".into()).to_string(), "refused: bad");
    }

    #[tokio::test]
    async fn a_request_while_offline_is_refused_at_once() {
        // A port nothing listens on: the task stays offline.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let seen = Arc::new(Mutex::new(Vec::<LiveEvent>::new()));
        let sink = Arc::clone(&seen);
        let events: Events = Arc::new(move |_: &str, e: LiveEvent| {
            sink.lock().unwrap().push(e);
        });
        let (handle, task) = LiveHandle::spawn(
            &InstanceCfg {
                name: "band".into(),
                port,
                link: None,
                mixer: None,
            },
            events,
        );
        assert_eq!(handle.name(), "band");
        assert_eq!(handle.port(), port);
        let started = Instant::now();
        assert_eq!(
            handle
                .call(vec![
                    json!({"target": "live_set", "name": "get_prop", "args": {"prop": "tempo"}})
                ])
                .await,
            Err(LiveError::Offline)
        );
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "refused at once"
        );
        assert!(!handle.snapshot().online);
        // Every refused attempt is counted, with its reason (250 ms, 500 ms…
        // apart: a few within a second).
        let deadline = Instant::now() + Duration::from_secs(3);
        while handle.snapshot().connect_failures < 2 {
            assert!(Instant::now() < deadline, "{:?}", handle.snapshot());
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let snap = handle.snapshot();
        assert!((2..=10).contains(&snap.connect_failures), "{snap:?}");
        assert!(snap.last_error.is_some(), "{snap:?}");
        assert!(
            seen.lock().unwrap().is_empty(),
            "never connected: no events"
        );
        // Dropping every handle ends the task.
        drop(handle);
        tokio::time::timeout(Duration::from_secs(5), task)
            .await
            .expect("the task ends without handles")
            .unwrap();
    }

    // #314: smixer in Live's place.

    fn told() -> (Events, mpsc::UnboundedReceiver<LiveEvent>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let events: Events = Arc::new(move |_: &str, event: LiveEvent| {
            let _ = tx.send(event);
        });
        (events, rx)
    }

    fn dial(cfg: &InstanceCfg, target: watch::Receiver<Target>, events: Events) -> LiveHandle {
        let secret = LinkSecret::from_bytes([1; 32]);
        LiveHandle::spawn_dialing(cfg, target, Some(secret), events, Beat::steady()).0
    }

    /// One WebSocket connection on `listener`, `frames` sent on it.
    async fn talk(listener: &tokio::net::TcpListener, frames: &[&str]) -> impl Sized + use<> {
        let (stream, _) = listener.accept().await.unwrap();
        let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
        for frame in frames {
            ws.send(Message::Text((*frame).to_string().into()))
                .await
                .unwrap();
        }
        ws
    }

    const HELLO: &str = r#"{"event":"connect","data":{"instance":"mbc"}}"#;

    async fn next(rx: &mut mpsc::UnboundedReceiver<LiveEvent>) -> LiveEvent {
        tokio::time::timeout(Duration::from_secs(5), rx.recv())
            .await
            .expect("an event")
            .unwrap()
    }

    #[tokio::test]
    async fn a_switch_does_not_wait_for_the_old_mixers_attempt_or_retry() {
        let hangs = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let other = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = |l: &tokio::net::TcpListener| l.local_addr().unwrap().port();
        let dead = {
            let gone = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            port(&gone)
        };
        let cfg = linked(None, port(&hangs));
        let (switch, target) = watch::channel(Target::live(&cfg));
        let (events, mut heard) = told();
        let handle = dial(&cfg, target, events);
        // It takes the connection and never answers: an attempt of 3 s.
        let _open = hangs.accept().await.unwrap();
        let to = |port, smixer| Target { port, smixer };
        switch.send(to(port(&other), true)).unwrap();
        let soon = Duration::from_secs(1);
        let taken = tokio::time::timeout(soon, other.accept()).await;
        assert!(taken.is_ok(), "the attempt in flight was given up");
        assert_eq!(
            next(&mut heard).await,
            LiveEvent::Smixer {
                on: true,
                port: port(&other)
            }
        );
        assert!(handle.smixer());
        assert_eq!(handle.port(), port(&other));
        // Nothing listens: the retries come to wait 2 s.
        switch.send(to(dead, true)).unwrap();
        let retried = async {
            while handle.snapshot().connect_failures < 4 {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(10), retried)
            .await
            .expect("four attempts");
        switch.send(to(port(&other), false)).unwrap();
        let taken = tokio::time::timeout(soon, other.accept()).await;
        assert!(taken.is_ok(), "the wait was given up");
        // smixer moved to another port of its own: no news. Live is.
        assert_eq!(
            next(&mut heard).await,
            LiveEvent::Smixer {
                on: false,
                port: port(&other)
            }
        );
    }

    #[test]
    fn another_mixer_starts_with_no_failures() {
        let snapshot = Mutex::new(Snapshot {
            connect_failures: 7,
            last_error: Some("refused".into()),
            ..Snapshot::default()
        });
        let mut backoff = Backoff::default();
        let first = backoff.next_delay();
        backoff.next_delay();
        let mut failures = 7;
        fresh(&snapshot, &mut backoff, &mut failures);
        assert_eq!(failures, 0);
        assert_eq!(backoff.next_delay(), first);
        assert_eq!(*lock(&snapshot), Snapshot::default());
    }

    #[tokio::test]
    async fn a_link_says_its_mixer_and_a_link_that_says_nothing_is_live() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let cfg = linked(Some(&format!("ws://{}", listener.local_addr().unwrap())), 0);
        let (events, mut heard) = told();
        let handle = dial(&cfg, smixer::fixed(&cfg), events);
        let link = talk(&listener, &[r#"{"event":"smixer","on":true}"#, HELLO]).await;
        assert_eq!(
            next(&mut heard).await,
            LiveEvent::Smixer { on: true, port: 0 }
        );
        assert!(matches!(next(&mut heard).await, LiveEvent::Connected(_)));
        assert!(handle.smixer());
        drop(link);
        assert_eq!(next(&mut heard).await, LiveEvent::Disconnected);
        assert!(handle.smixer(), "still smixer while it is down");
        let _link = talk(&listener, &[HELLO]).await;
        assert_eq!(
            next(&mut heard).await,
            LiveEvent::Smixer { on: false, port: 0 }
        );
        assert!(matches!(next(&mut heard).await, LiveEvent::Connected(_)));
        assert!(!handle.smixer());
    }

    #[tokio::test]
    async fn a_local_mixers_own_word_moves_nothing() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let cfg = linked(None, listener.local_addr().unwrap().port());
        let on = Target {
            smixer: true,
            ..Target::live(&cfg)
        };
        let (_switch, target) = watch::channel(on);
        let (events, mut heard) = told();
        let handle = dial(&cfg, target, events);
        let word = r#"{"event":"smixer","on":false}"#;
        let _ws = talk(&listener, &[word, HELLO]).await;
        assert!(matches!(
            next(&mut heard).await,
            LiveEvent::Smixer { on: true, .. }
        ));
        assert!(matches!(next(&mut heard).await, LiveEvent::Connected(_)));
        assert!(handle.smixer());
    }
}
