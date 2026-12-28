//! The page's flight recorder (#43, design note §5.2): a ring of what the
//! page itself saw, uploaded to the hub's event log as `trace` batches, so an
//! outage is recorded from the page's side too (the hub cannot log what never
//! reached it).
//!
//! Its events, each with `ev` and the page clock `t` (ms since the epoch, the
//! clock of `set` and `ping`): a [`touch`] (down, up, cancel; a toggle's
//! tap) with the control's keys, and for a finger on a fader or a pan where
//! its touch started and each frame's moves ([`moves`], PR D); a write's
//! turn to `unconfirmed` or `not_sent` ([`intent`], PR E: only the page
//! knows when it drew them); a per-second summary of the pongs' round trips
//! ([`rtt`]: the hub logs every ping, so a page event per pong only doubled
//! the volume, 204 812 of them at the service of 2026-10-04; one per 10 s
//! while the page is idle, #51); the socket's transitions ([`sock`]), a
//! frame longer than [`LONG_FRAME_MS`] (the page's main thread stalled,
//! [`Recorder::frame`]; an idle page's paced frame by what lies beyond its
//! pace, [`stall_ms`], marked `paced`), a visibility change
//! ([`Recorder::visibility`]), and the dropout watch's `dropout` and `reset`
//! (`behave::link`); the system's gestures ([`sys`], PR G: a context menu, a
//! selection, a drag, a pinch's start, a cancelled pointer, a capture lost
//! while the finger is down, and the visual viewport's zoom); a Stream Deck
//! press ([`deck`], #52, essential) and the tab's opening and closing
//! ([`deck_view`]); AbleSet's tab ([`ableset_view`], #90) and its steps
//! ([`ableset`]: the probe, the frame's load, a panel, the sign-in);
//! iemmixer's frame ([`iem`], #166: its mount, its load, its ✕); the
//! Pro-Q 4 screen's fingers ([`fingers`], #71 PR I,
//! essential: each one's down, up and cancel with its picture point and the
//! zoom, its moves summarized); the page's idle turns (`behave::idle`, #51,
//! essential: why it slept or woke, and how long it was idle). No `send` and
//! no `ack` (PR E): the hub's own `set`
//! record holds each write with the page's `t` and `seq`, and the hub
//! writes each ack; a frame's `mv` names its set. No page event has a field
//! named `ts`: the forensics timeline reads a record's hub `ts` as the first
//! `"ts":` of its line, and a `trace` line's `events` come before it.
//!
//! **Upload** ([`Recorder::upload`], from the link's 100 ms tick): one batch
//! of at most [`BATCH_BYTES`] with its envelope (one small WebSocket frame:
//! every set behind it waits for it) and at most [`RATE_BYTES_PER_S`] (each
//! batch waits for the previous one's bytes at that rate, a full one less
//! than a tick), only when
//!
//! - no set went onto the socket since the previous tick
//!   ([`Recorder::set_went`]): while a finger moves a fader the recorder
//!   waits, and its events go when the fingers rest;
//! - the socket holds at most [`BUFFERED_MAX`] unsent: a ping still leaving
//!   never holds it (at the service the iPad's WebKit reported a ping's bytes
//!   in `bufferedAmount` at every tick for minutes, and a gate on 0 sent
//!   nothing for up to 9 minutes), a backed-up socket does;
//! - something waits and it is due: a full batch (events that fill a
//!   message) as soon as the rate lets it, smaller amounts every
//!   [`UPLOAD_MS`] ([`IDLE_UPLOAD_MS`] while the page is idle, #51,
//!   [`Recorder::idle`]), and the first batch after a hello, a dropout or a
//!   reset ([`Recorder::soon`]) as soon as the rate lets it.
//!
//! Oldest first, so after a reconnect the backlog goes first. A batch stays
//! in the ring until the pong of a ping sent after it: the hub reads a
//! socket's messages in order, so that pong proves the batch reached the
//! event log ([`Recorder::proved`]). A socket lost first sends it again after
//! the next hello ([`Recorder::requeue`]); the log may then hold an exact
//! duplicate, which the forensics timeline drops. A reload loses what was not
//! proved (§5.2: the page keeps nothing in browser storage).
//!
//! **Bounds:** past [`BACKLOG_BYTES`] of unsent events (a 30 s drag of two
//! faders at 60 Hz fits, PR E) unsent events go by [`drop_rank`]: first the
//! round-trip summaries, long frames and any other kind, oldest first, then
//! the moves, oldest first; the essential ones ([`is_essential`]: touches,
//! dropouts, resets, socket transitions, visibility, the drop notes, the
//! intent changes, the system's gestures and zooms (PR G: rare, and what a
//! loupe or a drag lift leaves), and a touch's first [`moves::FIRST_MOVES`] frames,
//! [`Recorder::push_essential`]) never. Past the ring's hard bounds
//! ([`MAX_EVENTS`], [`MAX_BYTES`]) the oldest unsent event goes whatever it
//! is. The next batch says what went: one `overflow` event per kind, with
//! how many and the page time of the oldest and the newest (`from`, `to`),
//! so the forensics read that span as no data of that kind.
//!
//! Pure, tested natively: `diag.rs` keeps the page's one recorder, the store
//! (`store/live/link.rs`) uploads it.

use std::collections::{BTreeMap, VecDeque};

use fohmixer_proto::client::ClientMsg;
use serde_json::{Map, Value, json};
use wstack_listen::play::Stats;

use crate::behave::idle::IDLE_FRAME_MS;
use crate::behave::presenter::{MiniFit, RailRoom};

pub mod eq_lat;
pub mod fingers;
pub mod moves;
pub mod rtt;
pub mod sys;

use rtt::RttWindow;

/// The most events the ring keeps.
pub const MAX_EVENTS: usize = 20_000;
/// The most bytes of event JSON the ring keeps.
pub const MAX_BYTES: usize = 2 * 1024 * 1024;
/// Smaller amounts go at most this often (ms), unless a batch is due at once.
pub const UPLOAD_MS: f64 = 2000.0;
/// While the page is idle (#51) smaller amounts go at most this often (ms):
/// it then mostly holds a round-trip summary every 10 s.
pub const IDLE_UPLOAD_MS: f64 = 30_000.0;
/// A batch's message is at most this many bytes, its events joined plus
/// the `trace` envelope (at least one event, however large): one WebSocket
/// frame, and a set sent right after it waits for it, so it is small (about
/// one TCP segment). At [`RATE_BYTES_PER_S`] a full batch waits 97.7 ms, so
/// it goes at the next 100 ms tick with a margin for a coarse clock.
pub const BATCH_BYTES: usize = 1000;
/// The bytes of a `trace` message around its events ([`batch_text`]).
pub const ENVELOPE: usize = 28;
/// The recorder's upload never exceeds this many bytes a second (each batch
/// waits for the previous one's bytes at this rate): far below a slow
/// Wi-Fi link, and it sends nothing while a finger moves a fader.
pub const RATE_BYTES_PER_S: f64 = 10_240.0;
/// Past this many bytes of unsent events some go ([`drop_rank`]). No batch
/// goes while a finger moves a fader, so a drag waits here whole: a 30 s
/// drag of two faders at 60 Hz is ~610 KB of move records with real-length
/// keys (PR E; PR D's 48 KB lost the moves of any drag over ~4 s). Once the
/// fingers rest it drains at [`RATE_BYTES_PER_S`]: a short drag in its own
/// length plus up to [`UPLOAD_MS`] (the last, partial batch waits that; a
/// 2 s drag of one fader ~4.5 s), that 30 s drag in ~75 s, the full bound in
/// ~95 s.
pub const BACKLOG_BYTES: usize = 768 * 1024;
/// A socket that holds more unsent bytes than this is backed up: no batch
/// goes. A ping or two still leaving is less.
pub const BUFFERED_MAX: u32 = 1024;
/// A frame longer than this (ms) is recorded: the page's main thread
/// stalled.
pub const LONG_FRAME_MS: f64 = 50.0;

/// Whether a frame gap of `gap` ms is long.
pub fn is_long_frame(gap: f64) -> bool {
    gap > LONG_FRAME_MS
}

/// How long the page stalled in a frame gap of `gap` ms: all of it, or for
/// a `paced` frame (an idle page's, #51) what lies beyond the pace,
/// [`IDLE_FRAME_MS`].
pub fn stall_ms(gap: f64, paced: bool) -> f64 {
    if paced { gap - IDLE_FRAME_MS } else { gap }
}

/// How often smaller amounts go (ms): [`UPLOAD_MS`], or [`IDLE_UPLOAD_MS`]
/// while the page is idle.
pub fn upload_ms(idle: bool) -> f64 {
    if idle { IDLE_UPLOAD_MS } else { UPLOAD_MS }
}

/// Whether a socket holding `buffered` unsent bytes takes a batch.
pub fn takes_batch(buffered: u32) -> bool {
    buffered <= BUFFERED_MAX
}

/// When the backlog's bound drops an event of kind `ev` (#43 PR E): none
/// for an essential one, what the forensics need of every touch and outage
/// (touches, dropouts, resets, socket transitions, visibility, the notes of
/// what went, a write's intent changes, PR G's system gestures and zooms,
/// #52's Stream Deck presses, #71's channel detail steps and the Pro-Q 4
/// screen's fingers and undos, #51's idle turns, #90's AbleSet tab, #166's
/// IEM frame, #90's PRESENTER tab, the
/// rail buttons' presses, #104/#130, and #212's column picks); rank 0, first, for the
/// round-trip summaries, long frames and any other kind; rank 1, last, for
/// the moves (the only per-frame data of a drag the hub cannot see). A
/// touch's first moves are pushed as essential ([`Recorder::push_essential`]).
pub fn drop_rank(ev: &str) -> Option<u8> {
    match ev {
        "touch" | "dropout" | "reset" | "sock" | "visibility" | "overflow" | "intent" | "sys"
        | "zoom" | "deck" | "detail" | "eq_touch" | "eq_mv" | "eq_lat" | "eq_view" | "eq_undo"
        | "idle" | "ableset_view" | "ableset" | "iem" | "presenter" | "rail" | "tab" | "listen" => {
            None
        }
        "mv" => Some(1),
        _ => Some(0),
    }
}

/// Whether an event of kind `ev` never goes for the backlog's bound
/// ([`drop_rank`]).
pub fn is_essential(ev: &str) -> bool {
    drop_rank(ev).is_none()
}

/// A touch's event: `what` (`down`, `up`, `cancel`; `tap` for a toggle,
/// which no up follows) on the control writing `keys`, by pointer `pointer`.
/// A fader's or pan's taken down is [`moves::touch_start`].
pub fn touch(t: f64, what: &str, keys: &[String], pointer: i32) -> Value {
    json!({"ev": "touch", "t": t, "what": what, "keys": keys, "pointer": pointer})
}

/// A write's turn to `state` (`unconfirmed`, `not_sent`) at `t` (#43 PR E,
/// `store::intent::Intents::changes`): its key and its latest sequence (the
/// hub's `set` record of it, if it got there).
pub fn intent(t: f64, key: &str, seq: u64, state: &str) -> Value {
    json!({"ev": "intent", "t": t, "key": key, "seq": seq, "state": state})
}

/// A Stream Deck key's press on the page (#52): `k` the key, `d` 1 down / 0
/// up, `h` the hold the page measured (an up; whole ms), `why` the up's cause
/// (`up`, `cancel`, `lost`, `hidden`, `tab`), `sent` whether the socket took
/// it, `q` its seq (when it went). Essential: what the forensics read of
/// every press and every red flash.
pub fn deck(
    t: f64,
    key: u32,
    down: bool,
    hold_ms: Option<f64>,
    why: Option<&str>,
    sent: bool,
    seq: Option<u64>,
) -> Value {
    let mut event = json!({"ev": "deck", "t": t, "k": key, "d": u8::from(down), "sent": sent});
    if let Some(hold) = hold_ms {
        event["h"] = json!(hold.round());
    }
    if let Some(why) = why {
        event["why"] = json!(why);
    }
    if let Some(seq) = seq {
        event["q"] = json!(seq);
    }
    event
}

/// A channel detail's step (#71): `what` — `press` (a finger down on a
/// strip's SEL, #151), `slid` (it slid off: no tap, nothing opens), `tap` (lifted
/// before the hold: the hint), `open` (`why`: `check`, the hold's check;
/// `lift`, a lift after the hold no check had seen) or `close` (`why`:
/// `exit`, `layout` — a new layout without its strip, or a placeholder
/// carried into it —, `conflict`); `keys` the strip's volume and mute write
/// keys (`binding::detail_keys`), `pointer` the finger's (none for a close
/// the page made). Essential: rare, and what a "the detail popped up"
/// report is read from.
pub fn detail(
    t: f64,
    what: &str,
    why: Option<&str>,
    keys: &[String],
    pointer: Option<i32>,
) -> Value {
    let mut event = json!({"ev": "detail", "t": t, "what": what, "keys": keys});
    if let Some(why) = why {
        event["why"] = json!(why);
    }
    if let Some(pointer) = pointer {
        event["pointer"] = json!(pointer);
    }
    event
}

/// A rail button's press step (#104, #130, D18): `what` `press`, `slid`,
/// `tap`, `hold`, `already` (what the hold meant was done elsewhere
/// meanwhile: nothing sent, #298), `cancel`, `lost`; `button` `stage` or `reverb`, or
/// `mute` for a guarded mute's hold (#162, with `refused` and `hint`);
/// `hold` is the act, at the hold's end (#298); the keys it writes (none for REVERB: the hub writes); the
/// pointer. Essential: rare, and what a "STAGE AUT switched by itself" or
/// "the mute switched by itself" report is read from.
pub fn rail(t: f64, what: &str, button: &str, keys: &[String], pointer: i32) -> Value {
    json!({"ev": "rail", "t": t, "what": what, "button": button, "keys": keys, "pointer": pointer})
}

/// A pick in the column (#212: so the column's use can be counted from the
/// hub's event log).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TabStep<'a> {
    /// A mixer page's tab (FOH), by its page id; `same` when it changed
    /// nothing (`behave::column::page_pick_same`).
    Page { id: &'a str, same: bool },
    /// A layout's tab in the LAYOUTS block: its sector, id and title,
    /// whether ARRANGE was on, and `same` when its sector showed it already
    /// (`behave::column::layout_pick_same`).
    Layout {
        sector: &'a str,
        id: &'a str,
        title: &'a str,
        arranging: bool,
        same: bool,
    },
    /// The ⇄ key (ARRANGE): what its press did
    /// (`behave::arrange_drag::tap_act`).
    Arrange { act: &'a str },
    /// What is open over the column now (#348, `behave::column::Opened`):
    /// `nothing`, the `rules` or `more`, and `why` it changed: `tap` (its
    /// own key), `down` (a touch beside the rules), `done` (a key behind
    /// MORE, a page) or `idle` (its time without a touch; `up`, `moved` or
    /// `hidden` when a lift, a key that came or went, or the page going out
    /// of sight found that time over before the timer did).
    Fold { opened: &'a str, why: &'a str },
}

/// A column pick's event at `t` (#212). Essential: a few an hour, and a
/// dropped one would undercount what it exists to count.
pub fn tab(t: f64, step: TabStep<'_>) -> Value {
    match step {
        TabStep::Page { id, same } => {
            json!({"ev": "tab", "t": t, "what": "page", "id": id, "same": same})
        }
        TabStep::Layout {
            sector,
            id,
            title,
            arranging,
            same,
        } => json!({"ev": "tab", "t": t, "what": "layout", "sector": sector, "id": id,
                    "title": title, "arrange": arranging, "same": same}),
        TabStep::Arrange { act } => json!({"ev": "tab", "t": t, "what": "arrange", "act": act}),
        TabStep::Fold { opened, why } => {
            json!({"ev": "tab", "t": t, "what": "fold", "opened": opened, "why": why})
        }
    }
}

/// A step of Listen (#210 phase 2): `what` `tap` (the 🎧 key), `follow`
/// (another channel picked while listening), `answer` (its track's name),
/// `open`, `close` (the audio socket), `status` (the hub's word) or `sound`
/// (the player goes on or not); `phase` the page's phase after it
/// (`behave::listen::state_name`); the instance and track asked for.
/// Essential: rare, and what a "the sound stopped" report is read from.
pub fn listen(t: f64, what: &str, phase: &str, track: Option<(&str, &str)>) -> Value {
    let mut event = json!({"ev": "listen", "t": t, "what": what, "phase": phase});
    if let Some((instance, track)) = track {
        event["instance"] = json!(instance);
        event["track"] = json!(track);
    }
    event
}

/// How the playing goes (#325), every 10 s and at its end: the packets that
/// came and were played, how often it was interrupted, and in ms what it wants
/// ready, has ready, and since when no packet came.
pub fn listen_stats(t: f64, phase: &str, track: Option<(&str, &str)>, stats: &Stats) -> Value {
    let mut event = listen(t, "stats", phase, track);
    event["packets"] = json!(stats.packets);
    event["played"] = json!(stats.played);
    event["dropouts"] = json!(stats.dropouts);
    event["store"] = json!(stats.store.round());
    event["ahead"] = json!(stats.ahead.round());
    if let Some(since) = stats.since {
        event["since"] = json!(since.round());
    }
    if let Some(error) = &stats.error {
        event["error"] = json!(error);
    }
    event
}

/// The Stream Deck tab opened (`on`) or closed (#52).
pub fn deck_view(t: f64, on: bool) -> Value {
    json!({"ev": "deck_view", "t": t, "on": on})
}

/// A step of iemmixer's frame (#166).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum IemStep {
    /// Mounted: the tab's first open, or the first after the ✕.
    Open,
    /// Its page's first load, `ms` after the mount.
    Load { ms: f64 },
    /// Ended by the ✕.
    Close,
}

/// iemmixer's frame's step at `t` (#166): `what`, the load's time in whole
/// ms. Hiding it behind another tab is no step: the tab's press says so.
pub fn iem(t: f64, step: IemStep) -> Value {
    match step {
        IemStep::Open => json!({"ev": "iem", "t": t, "what": "open"}),
        IemStep::Load { ms } => json!({"ev": "iem", "t": t, "what": "load", "ms": ms.round()}),
        IemStep::Close => json!({"ev": "iem", "t": t, "what": "close"}),
    }
}

/// A step of Presenter's stage tab (#90).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PresenterStep<'a> {
    /// The tab opened.
    Open,
    /// The tab closed (another tab, or the page's own).
    Close,
    /// The preview's frame mounted (the tab's open, or Presenter back).
    Frame,
    /// The frame's page loaded, `ms` after its mount.
    Load { ms: f64 },
    /// The offline panel shows: Presenter can't be reached.
    Down,
    /// A switch's answer was a failure, and why.
    Failed { code: &'a str, why: &'a str },
    /// The column's miniature (1.37.0) mounted its frame.
    MiniFrame,
    /// The miniature's frame loaded, `ms` after its mount.
    MiniLoad { ms: f64 },
    /// A tap on the miniature opened the tab.
    MiniTap,
    /// The miniature's decision changed (1.38.2): the viewport (`vw`, `vh`),
    /// the rail as measured (none before its first measure) and the
    /// decision (the picture's size, or why it hides).
    MiniFit {
        vw: f64,
        vh: f64,
        rail: Option<RailRoom>,
        fit: MiniFit,
    },
}

/// A length for the recorder: to 0.1 px.
fn tenth(px: f64) -> f64 {
    (px * 10.0).round() / 10.0
}

/// Presenter's stage tab's step at `t` (#90): `what`, the load's time in
/// whole ms, a failed switch's layout and words. A key's press is the
/// `rail` step of its `button` `presenter`.
pub fn presenter(t: f64, step: PresenterStep<'_>) -> Value {
    match step {
        PresenterStep::Open => json!({"ev": "presenter", "t": t, "what": "open"}),
        PresenterStep::Close => json!({"ev": "presenter", "t": t, "what": "close"}),
        PresenterStep::Frame => json!({"ev": "presenter", "t": t, "what": "frame"}),
        PresenterStep::Load { ms } => {
            json!({"ev": "presenter", "t": t, "what": "load", "ms": ms.round()})
        }
        PresenterStep::Down => json!({"ev": "presenter", "t": t, "what": "down"}),
        PresenterStep::Failed { code, why } => {
            json!({"ev": "presenter", "t": t, "what": "failed", "code": code, "why": why})
        }
        PresenterStep::MiniFrame => json!({"ev": "presenter", "t": t, "what": "mini_frame"}),
        PresenterStep::MiniLoad { ms } => {
            json!({"ev": "presenter", "t": t, "what": "mini_load", "ms": ms.round()})
        }
        PresenterStep::MiniTap => json!({"ev": "presenter", "t": t, "what": "mini_tap"}),
        PresenterStep::MiniFit { vw, vh, rail, fit } => {
            let mut e = json!({
                "ev": "presenter", "t": t, "what": "mini_fit", "vw": tenth(vw), "vh": tenth(vh),
            });
            if let Some(rail) = rail {
                e["rail_w"] = json!(tenth(rail.width));
                e["room"] = json!(tenth(rail.room));
            }
            match fit {
                MiniFit::Shown { width, height } => {
                    e["w"] = json!(tenth(width));
                    e["h"] = json!(tenth(height));
                }
                MiniFit::Hidden(why) => e["hide"] = json!(why.name()),
            }
            e
        }
    }
}

/// AbleSet's tab opened (`on`) or closed (#90).
pub fn ableset_view(t: f64, on: bool) -> Value {
    json!({"ev": "ableset_view", "t": t, "on": on})
}

/// A step of AbleSet's tab (#90).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AbleSetStep {
    /// The probe's answer: loaded or not, and how long it took (ms).
    Probe { ok: bool, ms: f64 },
    /// The frame loaded, this long after it was mounted (ms).
    Load { ms: f64 },
    /// A panel shown instead of the frame (`down`, `signin`, `elsewhere`,
    /// `checking`).
    Panel(&'static str),
    /// The sign-in pressed: the page leaves for Access's sign-in.
    SignIn,
}

/// AbleSet's tab's step at `t` (#90): `what` and its facts, the times in
/// whole ms.
pub fn ableset(t: f64, step: AbleSetStep) -> Value {
    match step {
        AbleSetStep::Probe { ok, ms } => {
            json!({"ev": "ableset", "t": t, "what": "probe", "ok": ok, "ms": ms.round()})
        }
        AbleSetStep::Load { ms } => {
            json!({"ev": "ableset", "t": t, "what": "load", "ms": ms.round()})
        }
        AbleSetStep::Panel(panel) => {
            json!({"ev": "ableset", "t": t, "what": "panel", "panel": panel})
        }
        AbleSetStep::SignIn => json!({"ev": "ableset", "t": t, "what": "signin"}),
    }
}

/// The sequence number of a `set`, a `sets`' first write's; none for
/// another message.
pub fn seq_of(msg: &ClientMsg) -> Option<u64> {
    match msg {
        ClientMsg::Set { seq, .. } => Some(*seq),
        // Writes Live applies together (#127, #130): the first one's.
        ClientMsg::Sets { sets } => sets.first().map(|s| s.seq),
        _ => None,
    }
}

/// A socket transition at `t`: `what` (`open`, `hello`, `close`, `drop`,
/// `fail`), the socket's number, the close code, why.
pub fn sock(
    t: f64,
    what: &str,
    socket: Option<u64>,
    code: Option<u16>,
    reason: Option<&str>,
) -> Value {
    let mut event = json!({"ev": "sock", "t": t, "what": what});
    if let Some(socket) = socket {
        event["socket"] = json!(socket);
    }
    if let Some(code) = code {
        event["code"] = json!(code);
    }
    if let Some(reason) = reason {
        event["reason"] = json!(reason);
    }
    event
}

/// A `trace` message of `events` (each one event's JSON).
pub fn batch_text(events: &[&str]) -> String {
    format!(r#"{{"type":"trace","events":[{}]}}"#, events.join(","))
}

/// One event in the ring: its JSON, its kind, when the backlog's bound
/// drops it ([`drop_rank`]; none: never) and its page time.
#[derive(Debug, Clone, PartialEq)]
struct Entry {
    text: String,
    kind: String,
    rank: Option<u8>,
    t: Option<f64>,
}

/// What went of one kind since the last batch: how many, and the page time
/// of the oldest and the newest (none when none had a time).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Dropped {
    n: u64,
    from: Option<f64>,
    to: Option<f64>,
}

impl Dropped {
    /// One more went, at page time `t`.
    fn add(&mut self, t: Option<f64>) {
        self.n += 1;
        if let Some(t) = t {
            self.from = Some(self.from.map_or(t, |from| from.min(t)));
            self.to = Some(self.to.map_or(t, |to| to.max(t)));
        }
    }

    /// The `overflow` event of what went of `kind`, said at `t`.
    fn note(&self, t: f64, kind: &str) -> Value {
        let mut kinds = Map::new();
        kinds.insert(kind.to_string(), json!(self.n));
        let mut note = json!({"ev": "overflow", "t": t, "n": self.n, "kinds": kinds});
        if let (Some(from), Some(to)) = (self.from, self.to) {
            note["from"] = json!(from);
            note["to"] = json!(to);
        }
        note
    }
}

/// The page's flight recorder.
#[derive(Debug, Default)]
pub struct Recorder {
    /// The events not proved logged yet, oldest first.
    events: VecDeque<Entry>,
    /// The size of their JSON.
    bytes: usize,
    /// The size of the unsent ones' JSON (after the first `sent`).
    unsent: usize,
    /// How many of the unsent ones the backlog's bound may drop (it has
    /// nothing to drop without one).
    optional: usize,
    /// The first `sent` events went in batches not proved yet.
    sent: usize,
    /// Those batches, oldest first: the ping whose pong proves each, and its
    /// number of events.
    flights: VecDeque<(u32, usize)>,
    /// Unsent events dropped since the last batch, per kind.
    overflow: BTreeMap<String, Dropped>,
    /// When the last batch went (page ms); none yet.
    uploaded: Option<f64>,
    /// The rate cap: no batch before this (page ms).
    paced_until: Option<f64>,
    /// A batch goes as soon as the rate lets it (a hello, a dropout, a reset).
    soon: bool,
    /// A set went onto the socket since the last tick.
    set_went: bool,
    /// The next frame's gap follows a visibility change (the time the page
    /// was hidden) or an idle turn (#51: a wake's first frame comes up to a
    /// pace after a paced one): not a stall.
    skip_gap: bool,
    /// The page is idle (#51).
    idle: bool,
    /// The pongs of the current summary.
    rtt: RttWindow,
}

impl Recorder {
    /// Records `event`, dropped by the bound as its kind says
    /// ([`drop_rank`]).
    pub fn push(&mut self, event: &Value) {
        let rank = drop_rank(event["ev"].as_str().unwrap_or_default());
        self.add(event, rank);
    }

    /// Records `event` as essential whatever its kind (a touch's first
    /// moves).
    pub fn push_essential(&mut self, event: &Value) {
        self.add(event, None);
    }

    fn add(&mut self, event: &Value, rank: Option<u8>) {
        let text = event.to_string();
        self.make_room(text.len());
        self.bytes += text.len();
        self.unsent += text.len();
        self.optional += usize::from(rank.is_some());
        self.events.push_back(Entry {
            kind: event["ev"].as_str().unwrap_or_default().to_string(),
            text,
            rank,
            t: event["t"].as_f64(),
        });
        self.bound_backlog();
    }

    /// Whether `len` more bytes overfill the ring.
    fn full(&self, len: usize) -> bool {
        self.events.len() >= MAX_EVENTS || self.bytes + len > MAX_BYTES
    }

    /// The ring's hard bounds: drops the oldest unsent events, whatever they
    /// are, until `len` more bytes fit (a batch on its way stays: it is at
    /// most a batch or two over the bound).
    fn make_room(&mut self, len: usize) {
        for _ in 0..self.events.len() {
            if !self.full(len) {
                return;
            }
            let Some(gone) = self.events.remove(self.sent) else {
                return;
            };
            self.forget(&gone);
        }
    }

    /// An unsent event went: its bytes leave, its kind and time are noted.
    fn forget(&mut self, gone: &Entry) {
        self.bytes -= gone.text.len();
        self.unsent -= gone.text.len();
        self.optional -= usize::from(gone.rank.is_some());
        self.overflow
            .entry(gone.kind.clone())
            .or_default()
            .add(gone.t);
    }

    /// Past [`BACKLOG_BYTES`] of unsent events, unsent ones go until the
    /// backlog is within it again: the oldest of rank 0, then the oldest of
    /// rank 1 ([`drop_rank`]); an essential one never.
    fn bound_backlog(&mut self) {
        for rank in [0, 1] {
            let excess = self.unsent.saturating_sub(BACKLOG_BYTES);
            if excess == 0 {
                return;
            }
            // Nothing to drop: every unsent event is essential.
            if self.optional == 0 {
                return;
            }
            self.drop_oldest(rank, excess);
        }
    }

    /// The oldest unsent events of `rank` go until `excess` bytes went (or
    /// none of that rank is left). One by one from the front of the unsent
    /// events, where they sit: no pass that moves the whole ring (it holds
    /// thousands of moves during a long drag, and this runs on every push
    /// over the bound).
    fn drop_oldest(&mut self, rank: u8, mut excess: usize) {
        let mut from = self.sent;
        while excess > 0 {
            let Some(at) = (from..self.events.len()).find(|&i| self.events[i].rank == Some(rank))
            else {
                return;
            };
            let Some(gone) = self.events.remove(at) else {
                return;
            };
            excess = excess.saturating_sub(gone.text.len());
            self.forget(&gone);
            from = at;
        }
    }

    /// A batch goes as soon as the rate lets it (after a hello, a dropout, a
    /// reset).
    pub fn soon(&mut self) {
        self.soon = true;
    }

    /// A set went onto the socket: no batch goes at the next tick (it would
    /// wait in front of the next frame's set).
    pub fn set_went(&mut self) {
        self.set_went = true;
    }

    /// The pong of a ping came at `t`, `rtt` ms after the ping: into the
    /// second's summary (the one it closes goes into the ring).
    pub fn pong(&mut self, t: f64, rtt: f64) {
        if let Some(summary) = self.rtt.add(t, rtt) {
            self.push(&summary);
        }
    }

    /// Whether something waits: unsent events, or a note of what went.
    fn waiting(&self) -> bool {
        self.events.len() > self.sent || !self.overflow.is_empty()
    }

    /// Whether a batch is due at `now`: the rate lets it, and it goes at
    /// once ([`Recorder::soon`]), a full batch waits, or [`upload_ms`]
    /// passed since the last one.
    fn due(&self, now: f64) -> bool {
        let paced = self.paced_until.is_none_or(|at| now >= at);
        // The unsent events fill a message: their JSON, the commas between
        // them and the envelope.
        let commas = (self.events.len() - self.sent).saturating_sub(1);
        let full = self.unsent + commas + ENVELOPE >= BATCH_BYTES;
        let every = upload_ms(self.idle);
        let time = self.soon || full || self.uploaded.is_none_or(|at| now - at >= every);
        paced && time
    }

    /// How many unsent events the next batch takes: as many as fit
    /// [`BATCH_BYTES`] joined by commas inside the envelope, at least one.
    fn batch_count(&self) -> usize {
        let mut size = ENVELOPE;
        let mut count = 0;
        for event in self.events.iter().skip(self.sent) {
            let joined = size + event.text.len() + usize::from(count > 0);
            if count > 0 && joined > BATCH_BYTES {
                break;
            }
            size = joined;
            count += 1;
        }
        count
    }

    /// The next batch at `now` (a `trace` message), when one goes: the
    /// socket said hello (`ready`), no set went since the last tick, the
    /// socket holds at most [`BUFFERED_MAX`] unsent (`buffered`), something
    /// waits and it is due ([`Recorder::due`]). `proof` is the number of the
    /// next ping, whose pong proves the batch was logged. Each tick calls it
    /// once: it closes a second of round trips that is over, and forgets the
    /// sets of the tick. What went is said first, one `overflow` event per
    /// kind with its span.
    pub fn upload(&mut self, now: f64, ready: bool, buffered: u32, proof: u32) -> Option<String> {
        if let Some(summary) = self.rtt.close(now) {
            self.push(&summary);
        }
        let quiet = !std::mem::take(&mut self.set_went);
        if !(ready && quiet && takes_batch(buffered) && self.waiting() && self.due(now)) {
            return None;
        }
        let dropped = std::mem::take(&mut self.overflow);
        for (at, (kind, gone)) in dropped.iter().enumerate() {
            let text = gone.note(now, kind).to_string();
            self.bytes += text.len();
            self.unsent += text.len();
            self.events.insert(
                self.sent + at,
                Entry {
                    text,
                    kind: "overflow".to_string(),
                    rank: None,
                    t: Some(now),
                },
            );
        }
        let count = self.batch_count();
        let batch: Vec<&Entry> = self.events.iter().skip(self.sent).take(count).collect();
        let size: usize = batch.iter().map(|e| e.text.len()).sum();
        let optional = batch.iter().filter(|e| e.rank.is_some()).count();
        let events: Vec<&str> = batch.iter().map(|e| e.text.as_str()).collect();
        let text = batch_text(&events);
        self.sent += count;
        self.unsent -= size;
        self.optional -= optional;
        self.flights.push_back((proof, count));
        self.uploaded = Some(now);
        self.paced_until = Some(now + text.len() as f64 * 1000.0 / RATE_BYTES_PER_S);
        self.soon = false;
        Some(text)
    }

    /// The pong of ping `n` came: every batch sent before a ping up to `n`
    /// reached the event log, and its events leave the ring.
    pub fn proved(&mut self, n: u32) {
        for _ in 0..self.flights.len() {
            let Some(&(proof, count)) = self.flights.front() else {
                return;
            };
            if proof > n {
                return;
            }
            self.flights.pop_front();
            for gone in self.events.drain(..count) {
                self.bytes -= gone.text.len();
            }
            self.sent -= count;
        }
    }

    /// The socket closed, or a batch could not be sent: the batches not
    /// proved go again, first, as soon as a socket takes them.
    pub fn requeue(&mut self) {
        let unproved = self.events.iter().take(self.sent);
        self.unsent += unproved.clone().map(|e| e.text.len()).sum::<usize>();
        self.optional += unproved.filter(|e| e.rank.is_some()).count();
        self.sent = 0;
        self.flights.clear();
        self.soon = true;
        self.bound_backlog();
    }

    /// A frame `gap` ms after the one before, at page time `t`: recorded
    /// when the page stalled long in it ([`stall_ms`]: for a `paced` one,
    /// an idle page's, beyond the pace; its `ms` is the stall, and `paced`
    /// says so), unless it is the first after a visibility change or an
    /// idle turn.
    pub fn frame(&mut self, t: f64, gap: f64, paced: bool) {
        if std::mem::take(&mut self.skip_gap) {
            return;
        }
        let stall = stall_ms(gap, paced);
        if !is_long_frame(stall) {
            return;
        }
        let mut event = json!({"ev": "frame", "t": t, "ms": stall});
        if paced {
            event["paced"] = json!(true);
        }
        self.push(&event);
    }

    /// The page went idle (`on`) or woke (#51): smaller amounts go every
    /// [`IDLE_UPLOAD_MS`] while idle, a round-trip summary covers
    /// [`rtt::IDLE_RTT_WINDOW_MS`], and the next frame's gap is no stall.
    pub fn idle(&mut self, on: bool) {
        self.idle = on;
        self.rtt.set_idle(on);
        self.skip_gap = true;
    }

    /// The page was hidden or shown at `t`.
    pub fn visibility(&mut self, t: f64, hidden: bool) {
        self.skip_gap = true;
        self.push(&json!({"ev": "visibility", "t": t, "hidden": hidden}));
    }

    /// How many events the ring holds (proved ones leave it).
    pub fn len(&self) -> usize {
        self.events.len()
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// The bytes of unsent event JSON (the backlog).
    pub fn backlog(&self) -> usize {
        self.unsent
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod backlog_tests;
