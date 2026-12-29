//! `/ws?proto=2` — a client's WebSocket (S3 design note §3; the
//! session shape of iemmixer's `mixer_ws.rs` @ 22372bc).
//!
//! The first message is `hello`; a client without a protocol, or with one
//! this hub does not serve, is closed with code 4001 and reloads. Then:
//! commands go straight to their instance (in order) and their results
//! come back as `result`; `sub`/`unsub`/`set_hub` and the writes (`set`,
//! #43) go to the router; the Stream Deck's `deck_view` and `deck_press`
//! (#52) too, and so do the Pro-Q 4 screen's `eq_list`, `eq_open`,
//! `eq_input` and `eq_close` (#71 PR E); with `[companion]` or the Pro-Q
//! screen every message tells the router the page was heard (a holding
//! page silent for 2 s is released, a silent page's contact ends); `ping` is
//! answered `pong` with the hub's clock (the client's watchdog and round
//! trip). The socket's open and close and every ping are event-log records
//! (#43; a ping's carries the page's clock offset, `clock.rs`). A writer
//! task drains the client's outbox, so a slow client never holds up anyone
//! else; a client that takes longer than [`SEND_TIMEOUT`] to accept a
//! message is closed (it reconnects and resyncs). After each batch the
//! writer sends the client's newest Pro-Q 4 frame waiting, if any, as a
//! binary message (`fohmixer_proto::eq::frame`), one in flight at a time
//! (#71 PR I): the page's `eq_frame_ack` goes straight to its outbox
//! (`Outbox::frame_acked`), which lets the next frame go. The writer takes
//! the frame together with the batch's messages and writes it after them.
//! A page's `idle` (#51) goes straight to its outbox too
//! (`Outbox::pace_meters`): while it is idle its meters are paced, or
//! paused while it is hidden; each one is an event-log record and a line.
//!
//! A socket's connect and disconnect lines name who opened it (#9, an
//! [`Opener`]): the peer, the address Cloudflare forwarded (through the
//! tunnel the peer is cloudflared), `lan` / `internet` as the Access check
//! classifies the upgrade, and the host of the page's `Origin`. A tab that
//! is logged in reconnects without a login line, and a bundle from before
//! the client reports sends none, so for every socket that passes the
//! protocol check these two lines are the only trace sure to name its
//! client.
//!
//! Roles (#184): the socket's role is its login's (the cookie of the
//! upgrade, #321), and it is closed when that login is over
//! ([`LOGIN_OVER`]); every message it sends passes [`role::inbound`] first
//! and every message its writer writes passes [`role::outbound`], so an MBC
//! login neither reaches nor sees the FOH side.

pub mod role;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::{
    extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade},
    extract::{ConnectInfo, Query, State},
    http::{HeaderMap, header},
    response::{IntoResponse, Response},
};
use fohmixer_proto::client::{
    CLOSE_RELOAD, ClientMsg, LiveCommand, MIN_CLIENT_PROTO, Pace, ServerMsg, UI_PROTO, meter_pace,
    proto_ok,
};
use fohmixer_proto::roles::Role;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};

use crate::Hub;
use crate::access;
use crate::client_report;
use crate::clock::ClockSync;
use crate::live::subs::ClientId;
use crate::outbox::Outbox;
use crate::router::{HallMsg, RouterMsg, TrimMsg};

/// How long one message may take to reach a client.
pub const SEND_TIMEOUT: Duration = Duration::from_secs(5);

/// The query of `/ws`.
#[derive(Debug, serde::Deserialize)]
pub struct WsQuery {
    pub proto: Option<u32>,
}

/// Why a socket closed whose login is over.
pub const LOGIN_OVER: &str = "its login is over";

/// Who opened a socket, as its connect and disconnect lines name it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opener {
    /// The peer's address: the client on the LAN, cloudflared on the PC
    /// through the tunnel.
    pub peer: String,
    /// The client Cloudflare names (`cf-connecting-ip`) for an internet
    /// upgrade, read by [`client_report::forwarded_client`] as for a report;
    /// `-` without one: a LAN or port-forwarded client is its own peer, and
    /// another proxy's headers are not read. The client's own text, so the
    /// line quotes it.
    pub forwarded: String,
    /// `lan` / `internet`: the Access check's class of the upgrade, named
    /// as a client report names it ([`client_report::source`]).
    pub source: &'static str,
    /// The host (`host[:port]`) of the page's `Origin`: the name or address
    /// the page was opened by; `-` without an `Origin` (not a browser). The
    /// client's own text, so the line quotes it.
    pub origin: String,
}

impl Opener {
    /// Whether the socket came over the LAN: its `source` is the LAN's
    /// (#90: AbleSet's page message names it, so a page on the LAN never
    /// shows AbleSet's internet sign-in).
    pub fn is_lan(&self) -> bool {
        self.source == client_report::source(access::Origin::Local)
    }
}

/// The [`Opener`] of an upgrade from `peer` with `headers`: the Access
/// check's own classification (no second classifier), the forwarded client
/// as a client report reads it, and the `Origin` host
/// [`client_report::clean`]ed like a report's field (control characters
/// out, [`client_report::WORD_MAX_CHARS`]).
pub fn opener(peer: SocketAddr, headers: &HeaderMap) -> Opener {
    let class = access::classify(Some(peer), headers);
    Opener {
        peer: peer.ip().to_string(),
        forwarded: client_report::forwarded_client(class, headers)
            .unwrap_or_else(|| "-".to_string()),
        source: client_report::source(class),
        origin: origin_host(headers),
    }
}

/// The host of the request's `Origin`; an `Origin` that is not
/// `http(s)://…` as it came (the Origin guard refuses such a visible-ASCII
/// one, but one with other bytes passes it); `-` without one.
fn origin_host(headers: &HeaderMap) -> String {
    let Some(value) = headers.get(header::ORIGIN) else {
        return "-".to_string();
    };
    let value = String::from_utf8_lossy(value.as_bytes());
    let host = access::origin_authority(&value).unwrap_or(&value);
    client_report::clean(host, client_report::WORD_MAX_CHARS)
}

/// A socket's connect or disconnect line (`what`), with its [`Opener`]. The
/// forwarded address and the page host are Debug-quoted, like a client
/// report's fields: spaces in them cannot add fields to the line. The
/// source (a `&str`) is quoted too, as a client report's is: one grep finds
/// both kinds of line. `client` is the socket number, as on every `ws` line.
fn log_socket(what: &str, client: ClientId, opener: &Opener) {
    tracing::info!(
        client,
        peer = %opener.peer,
        forwarded = ?opener.forwarded,
        source = opener.source,
        origin = ?opener.origin,
        "{what}"
    );
}

/// `GET /ws`: 401 without a login, else the upgrade. Both listeners
/// insert the peer (`ConnectInfo`), and the Access check refuses a request
/// without one before it gets here.
pub async fn ws_handler(
    ws: WebSocketUpgrade,
    State(hub): State<Hub>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Query(query): Query<WsQuery>,
) -> Response {
    let role = match hub.login.require(&headers) {
        Ok(role) => role,
        Err(refused) => return refused.into_response(),
    };
    let who = opener(peer, &headers);
    ws.on_upgrade(async move |socket| {
        let over = hub.login.over(&headers, role);
        session(socket, &hub, query.proto, who, role, over).await;
    })
}

fn text(msg: &ServerMsg) -> Message {
    Message::Text(serde_json::to_string(msg).unwrap_or_default().into())
}

async fn close_reload(mut socket: WebSocket) {
    let _ = socket
        .send(Message::Close(Some(CloseFrame {
            code: CLOSE_RELOAD,
            reason: "reload".into(),
        })))
        .await;
}

/// Closes a socket whose login is over and waits for the page's own close,
/// [`SEND_TIMEOUT`] at most: one that is cut off instead is an error on the
/// page's console.
pub(crate) async fn end(socket: &mut WebSocket) {
    let ended = async {
        if socket.send(Message::Close(None)).await.is_ok() {
            while let Some(Ok(_)) = socket.next().await {}
        }
    };
    let _ = tokio::time::timeout(SEND_TIMEOUT, ended).await;
}

async fn session(
    mut socket: WebSocket,
    hub: &Hub,
    proto: Option<u32>,
    who: Opener,
    role: Role,
    over: impl Future<Output = ()>,
) {
    let Some(proto) = proto else {
        tracing::info!("WebSocket without a protocol: asking the client to reload");
        close_reload(socket).await;
        return;
    };
    let hello = ServerMsg::Hello {
        proto: UI_PROTO,
        build: fohmixer_proto::VERSION.to_string(),
        min_client_proto: MIN_CLIENT_PROTO,
        // #90: a page that loaded with another policy reloads.
        policy: Some(hub.policy_rev.clone()),
        role: Some(role),
        // #320: its REVIEW tab, where there is something to look over.
        review: role == Role::Engineer && hub.config.review.is_some(),
    };
    if socket.send(text(&hello)).await.is_err() {
        return;
    }
    if !proto_ok(proto) {
        tracing::info!(proto, "WebSocket protocol out of range: the client reloads");
        close_reload(socket).await;
        return;
    }
    let client = hub.next_client();
    let outbox = Arc::new(Outbox::new());
    let attached = hub.try_route(RouterMsg::Attach {
        client,
        outbox: Arc::clone(&outbox),
        peer: who.peer.clone(),
        lan: who.is_lan(),
        role,
    });
    if !attached {
        // The router stopped between this page's hello and its attach
        // (#246): it closes only the pages it was told of, so this one
        // closes itself (its writer sends the close).
        tracing::info!(
            client,
            "the hub is stopping: closing a page it never attached"
        );
        outbox.close();
    }
    log_socket("client connected", client, &who);
    hub.events
        .record("sock", sock_fields("open", client, &who, None));
    let (mut sink, mut stream) = socket.split();
    let mut writer = {
        let outbox = Arc::clone(&outbox);
        tokio::spawn(async move {
            while let Some(batch) = outbox.next_batch().await {
                // The messages, then the frame taken with them (PR I).
                // The role's view of each (#184): an MBC login is sent
                // nothing of the FOH side.
                // A Pro-Q 4 frame reaches only an open editor's holder,
                // and an MBC login opens none: kept from it all the same.
                let frame = batch
                    .frame
                    .filter(|_| role == Role::Engineer)
                    .map(Message::Binary);
                let messages = batch
                    .messages
                    .into_iter()
                    .filter_map(|m| role::outbound(role, m));
                for message in messages.map(|m| text(&m)).chain(frame) {
                    if let Err(why) = deliver(&mut sink, message, client).await {
                        outbox.close();
                        return why;
                    }
                }
            }
            let _ = sink.close().await;
            "the hub closed it (a stop, or the client stopped reading)"
        })
    };
    let mut conn = Conn {
        client,
        outbox: Arc::clone(&outbox),
        who: who.clone(),
        clock: ClockSync::default(),
        offset: None,
        last_step_warn: None,
        role,
        refusals: crate::ration::Ration::default(),
    };
    let mut over = std::pin::pin!(over);
    let reason = loop {
        tokio::select! {
            () = &mut over => break LOGIN_OVER,
            msg = stream.next() => match msg {
                Some(Ok(Message::Text(t))) => handle_text(hub, &mut conn, t.as_str()),
                Some(Ok(Message::Close(_))) => break "the client closed it",
                Some(Err(_)) => break "a read from the client failed",
                None => break "the connection ended",
                Some(Ok(_)) => {}
            },
            ended = &mut writer => break ended.unwrap_or("the writer ended"),
        }
    };
    outbox.close();
    if reason == LOGIN_OVER {
        hub.route(RouterMsg::Hall(HallMsg::Barred { client }));
    }
    hub.route(RouterMsg::Detach { client });
    log_socket("client disconnected", client, &who);
    hub.events
        .record("sock", sock_fields("close", client, &who, Some(reason)));
    if reason == LOGIN_OVER {
        // As [`end`] does; the writer, whose outbox is closed, sends the close.
        let ended = async {
            let _ = (&mut writer).await;
            while let Some(Ok(_)) = stream.next().await {}
        };
        let _ = tokio::time::timeout(SEND_TIMEOUT, ended).await;
    }
    writer.abort();
}

/// Writes one message to a client within [`SEND_TIMEOUT`]; why it could
/// not.
async fn deliver(
    sink: &mut futures_util::stream::SplitSink<WebSocket, Message>,
    message: Message,
    client: ClientId,
) -> Result<(), &'static str> {
    match tokio::time::timeout(SEND_TIMEOUT, sink.send(message)).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(_)) => Err("a write to the client failed"),
        Err(_) => {
            tracing::warn!(
                client,
                "a client took over 5 s to take a message: closing it"
            );
            Err("the client took over 5 s to take a message")
        }
    }
}

/// The event-log fields of a socket's open or close (`what`), with why it
/// closed.
pub fn sock_fields(what: &str, client: ClientId, who: &Opener, reason: Option<&str>) -> Value {
    json!({
        "what": what,
        "client": client,
        "peer": who.peer,
        "forwarded": who.forwarded,
        "source": who.source,
        "origin": who.origin,
        "reason": reason,
    })
}

/// One socket as its messages see it: its client, outbox and opener, and
/// the page's clock against the hub's.
struct Conn {
    client: ClientId,
    outbox: Arc<Outbox>,
    who: Opener,
    clock: ClockSync,
    /// The page clock's offset (hub − page, ms) as of the last ping.
    offset: Option<f64>,
    /// The hub time (UTC ms) of the last clock-step warn line (#54).
    last_step_warn: Option<f64>,
    /// The socket's role (#184).
    role: Role,
    /// The ration of its `role refused` lines.
    refusals: crate::ration::Ration,
}

/// The least time between two clock-step warn lines of one client (#54).
const STEP_WARN_GAP_MS: f64 = 10_000.0;

/// Whether a clock-step warn line is due at hub time `now` (ms), the last
/// one having been logged at `last`: the first one, one a full
/// [`STEP_WARN_GAP_MS`] later, or any after the hub's own clock stepped
/// back (a negative gap).
fn step_warn_due(last: Option<f64>, now: f64) -> bool {
    last.is_none_or(|at| {
        let gap = now - at;
        !(0.0..STEP_WARN_GAP_MS).contains(&gap)
    })
}

/// A ping (`n`, page time `t`, the latest round trip `rtt` and the ping
/// `rtt_n` it measured) that reached the hub at `arrival` (hub UTC ms): its
/// `pong`, and its event-log fields with the page clock's offset (kept for
/// the socket's sets).
fn pong(
    conn: &mut Conn,
    (n, t): (u32, f64),
    rtt: Option<f64>,
    rtt_n: Option<u32>,
    arrival: f64,
) -> (ServerMsg, Value) {
    conn.offset = conn.clock.on_ping(n, arrival, t, rtt_n.zip(rtt));
    let mut fields = json!({
        "client": conn.client,
        "peer": conn.who.peer,
        "n": n,
        "t": t,
        "hub_ms": arrival,
        "rtt": rtt,
        "rtt_n": rtt_n,
        "offset_ms": conn.offset,
    });
    // A clock step (#52): the page's or the hub's clock jumped, and the
    // offset starts over from this exchange. Once per step, on the ping
    // record too (the delays of the sets and presses around it change).
    if let Some(step_ms) = conn.clock.take_step() {
        if step_warn_due(conn.last_step_warn, arrival) {
            conn.last_step_warn = Some(arrival);
            tracing::warn!(
                client = conn.client,
                step_ms,
                offset_ms = ?conn.offset,
                "a page's clock stepped against the hub's: its offset starts over"
            );
        }
        fields["clock_step_ms"] = json!(step_ms);
    }
    (ServerMsg::Pong { n, t, h: arrival }, fields)
}

/// The event-log fields of a page's `trace` (#43): its events as sent.
pub fn trace_fields(client: ClientId, peer: &str, events: &[Value]) -> Value {
    json!({"client": client, "peer": peer, "events": events})
}

/// The meter period of a pace (#51), ms: none at full rate, 0 paused.
fn pace_ms(pace: Pace) -> Option<u64> {
    match pace {
        Pace::Full => None,
        Pace::Every(period) => Some(u64::try_from(period.as_millis()).unwrap_or(u64::MAX)),
        Pace::Paused => Some(0),
    }
}

/// The event-log fields of a page's `idle` (#51): whether it went idle, and
/// the meter period the hub keeps for it ([`pace_ms`], after the clamp).
pub fn idle_fields(client: ClientId, peer: &str, on: bool, pace: Pace) -> Value {
    json!({"client": client, "peer": peer, "on": on, "meter_ms": pace_ms(pace)})
}

/// The line of a page's `idle` (#51).
fn idle_line(pace: Pace) -> String {
    match pace {
        Pace::Full => "a page woke".to_string(),
        Pace::Every(period) => format!(
            "a page went idle: its meters at most every {} ms",
            period.as_millis()
        ),
        Pace::Paused => "a page went idle: its meters paused".to_string(),
    }
}

/// Logs a page's `idle` (#51), with its socket number.
fn log_idle(client: ClientId, pace: Pace) {
    tracing::info!(client, "{}", idle_line(pace));
}

fn handle_text(hub: &Hub, conn: &mut Conn, text: &str) {
    let client = conn.client;
    let outbox = Arc::clone(&conn.outbox);
    let outbox = &outbox;
    // A holding page's silence releases its Stream Deck keys (#52) and ends
    // its Pro-Q contact (#71 PR E): every message it sends counts.
    if hub.hears_clients() {
        hub.route(RouterMsg::Heard { client });
    }
    let msg = serde_json::from_str::<ClientMsg>(text);
    if let Ok(msg) = &msg
        && let Err(word) = role::inbound(conn.role, msg)
    {
        refuse_role(conn, msg, word);
        return;
    }
    match msg {
        Ok(ClientMsg::Cmd {
            id,
            instance,
            commands,
        }) => pass_through(hub, outbox, id, &instance, commands),
        Ok(ClientMsg::Sub {
            instance,
            target,
            prop,
            display,
        }) => hub.route(RouterMsg::Sub {
            client,
            instance,
            target,
            prop,
            display,
        }),
        Ok(ClientMsg::Unsub { sub }) => hub.route(RouterMsg::Unsub { client, sub }),
        Ok(ClientMsg::SetHub { key, value }) => hub.route(RouterMsg::SetHub { client, key, value }),
        Ok(ClientMsg::Set {
            instance,
            target,
            prop,
            value,
            seq,
            t,
            is_final,
        }) => hub.route(RouterMsg::Set {
            client,
            instance,
            target,
            prop,
            value,
            seq,
            t,
            is_final,
            hub_ms: crate::live::wall_ms().unwrap_or(0.0),
            offset_ms: conn.offset,
        }),
        // A linked mute's writes (#127): the router takes them all before
        // it writes, so Live gets them in one batch.
        Ok(ClientMsg::Sets { sets }) => hub.route(RouterMsg::Sets {
            client,
            sets,
            hub_ms: crate::live::wall_ms().unwrap_or(0.0),
            offset_ms: conn.offset,
        }),
        Ok(ClientMsg::Trace { events }) => hub
            .events
            .record("trace", trace_fields(client, &conn.who.peer, &events)),
        Ok(ClientMsg::Shows { rev }) => hub.route(RouterMsg::Shows { client, rev }),
        Ok(ClientMsg::DeckView { on }) => hub.route(RouterMsg::DeckView { client, on }),
        Ok(ClientMsg::DeckPress {
            key,
            down,
            seq,
            t,
            hold_ms,
            why,
        }) => hub.route(RouterMsg::DeckPress {
            client,
            key,
            down,
            seq,
            t,
            hold_ms,
            why,
            hub_ms: crate::live::wall_ms().unwrap_or(0.0),
            offset_ms: conn.offset,
        }),
        // Presenter's stage tab (#90): a held layout key.
        Ok(ClientMsg::PresenterSwitch { code, seq }) => {
            hub.route(RouterMsg::PresenterSwitch { client, code, seq });
        }
        Ok(ClientMsg::EqList { binding }) => hub.route(RouterMsg::EqList { client, binding }),
        Ok(ClientMsg::EqOpen {
            instance,
            path,
            area,
        }) => hub.route(RouterMsg::EqOpen {
            client,
            instance,
            path,
            area,
        }),
        Ok(ClientMsg::EqArea { w, h }) => hub.route(RouterMsg::EqArea {
            client,
            area: fohmixer_proto::eq::Area { w, h },
        }),
        Ok(ClientMsg::EqInput {
            touch,
            x,
            y,
            n,
            seen,
        }) => hub.route(RouterMsg::EqInput {
            client,
            input: crate::eq::Input {
                touch,
                x,
                y,
                n,
                seen,
            },
        }),
        Ok(ClientMsg::EqView { part }) => hub.route(RouterMsg::EqView { client, part }),
        Ok(ClientMsg::EqClose) => hub.route(RouterMsg::EqClose { client }),
        Ok(ClientMsg::EqUndo { n }) => hub.route(RouterMsg::EqUndo { client, n }),
        // The fader sectors (#148): the router answers each with `result`
        // or `error` by its id.
        Ok(ClientMsg::SectorTick {
            id,
            layout,
            strip,
            on,
        }) => hub.route(RouterMsg::SectorTick {
            client,
            id,
            layout,
            strip,
            on,
        }),
        Ok(ClientMsg::SectorEdit { id, sectors, rev }) => hub.route(RouterMsg::SectorEdit {
            client,
            id,
            sectors,
            rev,
        }),
        // The strips' colours (#164): answered as the sectors' are.
        Ok(ClientMsg::SetColor { id, strip, color }) => hub.route(RouterMsg::SetColor {
            client,
            id,
            strip,
            color,
        }),
        // The mute alarm (#188): answered as the colours are.
        Ok(ClientMsg::SetMuteAlarm { id, strip, on }) => hub.route(RouterMsg::SetMuteAlarm {
            client,
            id,
            strip,
            on,
        }),
        // The mute guard (#203): answered as the mute alarm is.
        Ok(ClientMsg::SetMuteGuard { id, strip, on }) => hub.route(RouterMsg::SetMuteGuard {
            client,
            id,
            strip,
            on,
        }),
        // The scene rules (#207): answered as the colours are.
        Ok(ClientMsg::SetSceneRule {
            id,
            strip,
            scene,
            rule,
        }) => hub.route(RouterMsg::SetSceneRule {
            client,
            id,
            strip,
            scene,
            rule,
        }),
        // A mic's input trim through its warning (#319): answered once Live
        // reads it back.
        Ok(ClientMsg::SetTrim {
            id,
            instance,
            target,
            device,
            tenths,
        }) => hub.route(RouterMsg::Trim(TrimMsg::Set {
            client,
            id,
            instance,
            target,
            device,
            tenths,
        })),
        // A recording played in the hall (#344).
        Ok(ClientMsg::Hall(ask)) => hub.route(RouterMsg::Hall(HallMsg::Ask { client, ask })),
        // Claps from the surface (#220): a tap carries its page time, which
        // the router maps to the hub's clock by the socket's offset.
        Ok(ClientMsg::ClapTap { t }) => hub.route(RouterMsg::ClapTap {
            client,
            t,
            hub_ms: crate::live::wall_ms().unwrap_or(0.0),
            offset_ms: conn.offset,
        }),
        Ok(ClientMsg::ClapBeat { beat, on }) => {
            hub.route(RouterMsg::ClapBeat { client, beat, on });
        }
        Ok(ClientMsg::ClapStop) => hub.route(RouterMsg::ClapStop { client }),
        // Straight to the outbox (PR I): the writer's next frame may go.
        Ok(ClientMsg::EqFrameAck { session, seq }) => {
            outbox.frame_acked(session, seq, std::time::Instant::now());
        }
        // Straight to the outbox too (#51): its meters paced, paused, or
        // back at full rate (the held ones at once). The page sends it on a
        // change only.
        Ok(ClientMsg::Idle { on, meter_ms }) => {
            let pace = meter_pace(on, meter_ms);
            outbox.pace_meters(pace, std::time::Instant::now());
            hub.events
                .record("idle", idle_fields(client, &conn.who.peer, on, pace));
            log_idle(client, pace);
            // A hidden page asks for no meters at all (#344).
            let hidden = on && meter_ms == Some(0);
            hub.route(RouterMsg::Hall(HallMsg::Seen { client, hidden }));
        }
        // Through the outbox like every answer: a pong proves the writer
        // still reaches the client.
        Ok(ClientMsg::Ping { n, t, rtt, rtt_n }) => {
            let arrival = crate::live::wall_ms().unwrap_or(0.0);
            let (answer, fields) = pong(conn, (n, t), rtt, rtt_n, arrival);
            outbox.reply(answer);
            hub.events.record("ping", fields);
        }
        Err(e) => {
            tracing::warn!(client, error = %e, "unreadable client message");
            outbox.reply(ServerMsg::Error {
                id: None,
                message: format!("unreadable message: {e}"),
            });
        }
    }
}

/// The fields of a `role refused` line: the role, the message's type and
/// the Live set it named (none for one that names none).
pub fn refused_fields(role: Role, msg: &ClientMsg) -> (String, Option<String>) {
    let kind = serde_json::to_value(msg)
        .ok()
        .and_then(|v| v.get("type").and_then(Value::as_str).map(str::to_string))
        .unwrap_or_default();
    let instance = match msg {
        ClientMsg::Cmd { instance, .. }
        | ClientMsg::Sub { instance, .. }
        | ClientMsg::Set { instance, .. } => Some(instance.clone()),
        _ => None,
    };
    (format!("{} {kind}", role.as_str()), instance)
}

/// Answers a message the socket's role may not send: the `error` with the
/// message's id, and one info line, rationed per socket.
fn refuse_role(conn: &mut Conn, msg: &ClientMsg, word: &'static str) {
    conn.outbox.reply(role::refusal(msg, word));
    if let Some(skipped) = conn
        .refusals
        .take(std::time::Instant::now(), role::REFUSED_LINES)
    {
        let (what, instance) = refused_fields(conn.role, msg);
        tracing::info!(
            client = conn.client,
            peer = %conn.who.peer,
            what = %what,
            instance = ?instance,
            skipped,
            "role refused"
        );
    }
}

/// Forwards a command batch unchanged (spec §2.4 pass-through); listeners
/// are the router's (`sub`/`unsub`), so those two operations are refused.
fn pass_through(
    hub: &Hub,
    outbox: &Arc<Outbox>,
    id: String,
    instance: &str,
    commands: Vec<LiveCommand>,
) {
    let refuse = |message: String| {
        outbox.reply(ServerMsg::Error {
            id: Some(id.clone()),
            message,
        });
    };
    let Some(live) = hub.live(instance) else {
        refuse(format!("unknown instance {instance:?}"));
        return;
    };
    if let Some(listener) = commands
        .iter()
        .find(|c| c.name == "add_listener" || c.name == "remove_listener")
    {
        refuse(format!("{} goes through sub/unsub", listener.name));
        return;
    }
    let commands: Vec<Value> = commands
        .iter()
        .map(|c| serde_json::to_value(c).unwrap_or(Value::Null))
        .collect();
    let result = live.call(commands);
    let outbox = Arc::clone(outbox);
    tokio::spawn(async move {
        match result.await {
            Ok(data) => outbox.reply(ServerMsg::Result { id, data }),
            Err(e) => outbox.reply(ServerMsg::Error {
                id: Some(id),
                message: e.to_string(),
            }),
        }
    });
}

#[cfg(test)]
#[path = "ws/tests.rs"]
pub(crate) mod tests;
