//! The client protocol, hub ⇄ UI (S3 design note §3): JSON text frames on
//! `/ws?proto=2`, plus the JSON bodies of the hub's API.
//!
//! The hub never reinterprets Live's values: a `cmd` is the FohMixer script's
//! own envelope (S2 design note §3.10) with the instance added, and values
//! and display strings are Live's, as the script reported them.
//!
//! Protocol 2 (#43, `docs/superpowers/specs/2026-10-03-robust-link-design.md`
//! §2): a control's write is a `set` with the page's sequence number and
//! clock, answered by a coalesced `ack`; `ping` / `pong` carry the times of
//! the exchange; `link` reports Live's main-thread health. `cmd` stays for
//! reads and multi-command batches.
//!
//! The Pro-Q 4 screen (#71 PR E, F28): `eq_list`, `eq_open`, `eq_area`
//! (PR G), `eq_input`, `eq_close`, `eq_frame_ack` (PR I), `eq_undo` (PR
//! P2a) and `eq`, `eq_list`, `eq_locks`, `eq_undo` (their pieces and the
//! binary frames the hub sends an open editor's holder: [`crate::eq`]).

use std::time::Duration;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::colors::{ColorKey, ColorsDoc};
use crate::eq::{Area, EqItem, EqLock, EqState, Part, Touch};
use crate::layout::{Binding, LinkId};
use crate::lufs::{LufsProblem, LufsState};
use crate::mute_alarms::MuteAlarmsDoc;
use crate::mute_guards::MuteGuardsDoc;
use crate::path::canonical_target;
use crate::review::hall::{HallAsk, HallState};
use crate::scenes::{SceneRule, ScenesDoc};
use crate::sectors::{Sectors, SectorsDoc, StripRef};
use crate::songmap::{Counts, Key, ProblemKind, SectionsState, Span};
use crate::takes::TakesWatch;
use crate::trim::TrimItem;

/// The client protocol this build speaks.
pub const UI_PROTO: u32 = 2;
/// The oldest client protocol this build serves (a page of protocol 1
/// reloads through the handshake).
pub const MIN_CLIENT_PROTO: u32 = 2;
/// WebSocket close code telling a client with another protocol to reload.
pub const CLOSE_RELOAD: u16 = 4001;
/// The `name` of the `<meta>` in which the hub's `index.html` carries the
/// revision of the page policy it was served with (#90): the page compares
/// it with the hello's `policy`.
pub const POLICY_META: &str = "fohmixer-policy";
/// The hub value of the STAGE AUT flag (spec §2.4, F15).
pub const HUB_STAGE_AUT: &str = "stage_aut";
/// The hub value of REVERB AUT (#130, D18, F30; the hub's rule, kept in
/// `hub-state.json`): a bool.
pub const HUB_REVERB_AUT: &str = "reverb_aut";
/// The hub value a REVERB tap asks for (#130, D18): the
/// reverb faders lowered (`true`) or at the song level, as the button
/// shows `!low`, so two pages' simultaneous taps agree.
pub const HUB_REVERB_LOW: &str = "reverb_low";
/// The hub value of AUTOTUNE AUT (#104, D19; the hub's rule, kept in
/// `hub-state.json`): a bool.
pub const HUB_AUTOTUNE_AUT: &str = "autotune_aut";
/// The hub value an AUTOTUNE tap asked for (#104). Since #140 PR 3b the hub
/// refuses it (a tap opens the singers' panel, PR 3c): an older page's tap
/// gets a refusal.
pub const HUB_AUTOTUNE: &str = "autotune";
/// The hub value of one singer's manual off (#140 PR 3b, spec §2.2):
/// `{"id": "<singer>", "off": bool}`, kept in `hub-state.json`.
pub const HUB_AUTOTUNE_SINGER: &str = "autotune_singer";
/// The hub value of a fader link's switch (#130, D18): this prefix, the
/// leader's Live set, `|`, its id (`fader_link|band|REV`; a bool).
pub const FADER_LINK_PREFIX: &str = "fader_link|";

/// The hub key of `link`'s switch.
pub fn fader_link_key(link: &LinkId) -> String {
    format!("{FADER_LINK_PREFIX}{}|{}", link.instance, link.id)
}

/// The link a hub key names; none for any other key.
pub fn fader_link_of(key: &str) -> Option<LinkId> {
    let (instance, id) = key.strip_prefix(FADER_LINK_PREFIX)?.rsplit_once('|')?;
    (!instance.is_empty() && !id.is_empty()).then(|| LinkId {
        instance: instance.to_string(),
        id: id.to_string(),
    })
}

/// Whether a client speaking `proto` is served.
pub fn proto_ok(proto: u32) -> bool {
    (MIN_CLIENT_PROTO..=UI_PROTO).contains(&proto)
}

/// A field that is present, even as `null` (`Some(Value::Null)`); a missing
/// field is `None` through `#[serde(default)]`.
fn present<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(deserializer).map(Some)
}

/// One command of the script's envelope: a target, an operation name and
/// its arguments, forwarded unchanged.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveCommand {
    /// A LOM path (string) or `{"$ref": id}`.
    pub target: Value,
    pub name: String,
    #[serde(default)]
    pub args: Value,
}

/// Client → hub.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMsg {
    /// A command batch for one instance; answered by `result` with the same id.
    Cmd {
        id: String,
        instance: String,
        commands: Vec<LiveCommand>,
    },
    /// Subscribe to a property; answered by `subbed`. Deduplicated in the hub.
    Sub {
        instance: String,
        target: String,
        prop: String,
        #[serde(default)]
        display: bool,
    },
    /// End a subscription (the `sub` key from `subbed`).
    Unsub { sub: String },
    /// Set a hub value: `stage_aut`; since #130 a fader link's switch
    /// (`fader_link|<instance>|<id>`, [`fader_link_key`]) and REVERB's
    /// `reverb_aut` and `reverb_low`; since #104 AUTOTUNE's `autotune_aut`
    /// and `autotune`.
    SetHub { key: String, value: Value },
    /// A control's write (#43): the latest value the engineer set on one
    /// property, answered by an `ack` item of its key. `seq` is the page's,
    /// strictly increasing over all its sets; `t` is the page's clock
    /// (`performance.timeOrigin + performance.now()`, ms); `final` marks a
    /// release, a toggle or a tap.
    Set {
        instance: String,
        target: String,
        prop: String,
        value: Value,
        seq: u64,
        t: f64,
        #[serde(rename = "final")]
        is_final: bool,
    },
    /// Writes Live applies together (#127, a linked mute's tracks): each
    /// item a `set` of its own key, `seq` and `ack`. The hub takes them all
    /// before it writes a batch, so one instance's go to Live in one batch;
    /// at most [`MAX_SETS`] of them (the items after those are acked
    /// failed).
    Sets { sets: Vec<SetItem> },
    /// A liveness probe, answered by `pong` (the client's watchdog: a
    /// socket that stays silent is half-open and is replaced): its number,
    /// the page's clock, and the round trip (ms) of the latest pong on this
    /// socket with the number of the ping it measured (`rtt_n`), so the hub
    /// pairs it with that ping's own time and arrival; none before the
    /// socket's first pong.
    Ping {
        n: u32,
        t: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rtt: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rtt_n: Option<u32>,
    },
    /// The page's own events for the hub's event log (#43), as it recorded
    /// them (PR A: each finished dropout, `{"ev": "dropout", "t", "ms",
    /// "socket_lost", "rtts"}`).
    Trace { events: Vec<Value> },
    /// The page opened (`on`) or closed the Stream Deck tab (#52): only a
    /// client viewing it gets the keys' images (`deck_keys`).
    DeckView { on: bool },
    /// Layout `rev` is on the page's screen (#329); 0 after a hello, until it
    /// has the hub's. A write names a track by its number in that layout, so
    /// the hub refuses one that was sent before the page showed the layout an
    /// instance came back with. A client that never says it is not checked.
    Shows { rev: u64 },
    /// The page went idle (`on`) or woke (#51): while idle the hub sends
    /// this client's meter values at most once per `meter_ms`, the louder
    /// value of each meter kept; `meter_ms` 0 pauses them until the page
    /// wakes (a hidden page: a locked iPad). Absent: the default period.
    /// [`meter_pace`] reads it. Every other message goes at once.
    Idle {
        on: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meter_ms: Option<u32>,
    },
    /// A Stream Deck key's press (#52): `down` at the touch, up at the
    /// release. `seq` is the page's own counter of presses (not `set`'s);
    /// `t` the page's clock as for `set`; an up carries the hold the page
    /// measured and why it came (`up`, `cancel`, `lost`, `hidden`, `tab`).
    /// Answered by `deck_ack`; never queued, never resent.
    DeckPress {
        key: u32,
        down: bool,
        seq: u64,
        t: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hold_ms: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        why: Option<String>,
    },
    /// A Presenter stage layout's switch (#90, the stage tab): the page's
    /// held key on `code` (an item of the `presenter` message's `layouts`)
    /// lifted once full. `seq` is the page's own counter of switches.
    /// Answered by `presenter_ack`; never queued, never resent (a stage
    /// display must not switch late).
    PresenterSwitch { code: String, seq: u64 },
    /// The Pro-Q 4 instances of a strip's track (#71 PR E): `binding` is the
    /// strip's (its track by name or by index); answered by `eq_list`. Read
    /// when asked (a detail opening), never followed.
    EqList { binding: Binding },
    /// Opens the editor of the Pro-Q 4 at `path` (an `eq_list` item's) on
    /// `instance` for this client, closing the one it holds first; answered
    /// by `eq` (`opening`, then `open` or `closed` with why: another client
    /// holds it, `locked`). `area` (PR G): the page's picture area, whose
    /// aspect the hub gives the editor before it answers `open`; none keeps
    /// the editor's own size.
    EqOpen {
        instance: String,
        path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        area: Option<Area>,
    },
    /// The page's picture area changed while it holds an open editor (PR G:
    /// a phone turned, a window resized; the page waits for it to settle):
    /// the hub gives the editor that aspect. Its frames then carry the new
    /// picture.
    EqArea { w: f64, h: f64 },
    /// A finger on this client's open editor: `x`, `y` in the picture's
    /// pixels (the hub clamps them to the picture). `n` (PR J): the page's
    /// number of this input in its open session, from 1, every phase; the
    /// frames say the last one they show. `seen`, on a down: the `shown` of
    /// the picture the finger landed on (the hub drops a down whose picture
    /// did not show the page's earlier inputs).
    EqInput {
        touch: Touch,
        x: f64,
        y: f64,
        n: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seen: Option<u32>,
    },
    /// The part of the picture the page shows at 2× and more, with a margin
    /// (PR L): the hub sends only that part of its frames of that size.
    /// None: the whole picture.
    EqView {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        part: Option<Part>,
    },
    /// This client leaves its editor: the hub closes it (the close guard
    /// first) and releases the lock.
    EqClose,
    /// The page got the binary frame `seq` of its open editor's `session`
    /// (PR I): it acks every frame of that session up to `seq`. The hub
    /// sends that page's next frame only after this ack, or once its wait
    /// for it ran out (one frame in flight per page, two after a lost ack,
    /// so its pongs, acks and values never wait behind a backlog of
    /// pictures).
    EqFrameAck { session: u32, seq: u32 },
    /// Pro-Q 4's own undo of this client's open editor (PR P2a): the hub
    /// reads the ↶ in a fresh picture and taps it when it reads lit (one
    /// change undone); answered by `eq_undo`, to this client only. `n`: the
    /// page's next input number of its open session (`eq_input`'s
    /// sequence), so a picture's `shown` covers the undo and a down on a
    /// picture from before it is refused as stale.
    EqUndo { n: u32 },
    /// A tick of a fader's layout in its channel detail (#148): `on` puts
    /// the strip into the layout's first empty slot, else at its end; off
    /// leaves its slot empty. Answered by `result`
    /// with `id` when the hub takes it, `error` with `id` and the refusal's
    /// words (`fohmixer_proto::sectors::Refusal::text`) when it does not.
    SectorTick {
        id: String,
        layout: String,
        strip: StripRef,
        on: bool,
    },
    /// ARRANGE's save (#148): every sector's layouts as the page edited
    /// them (their slots, renamed, added and removed layouts) at the
    /// document's revision `rev`, one change
    /// (`fohmixer_proto::sectors::edit`). Answered as
    /// [`ClientMsg::SectorTick`].
    SectorEdit {
        id: String,
        sectors: Sectors,
        rev: u64,
    },
    /// A strip's colour chosen in its channel detail (#164): `color` a
    /// palette key, none for NONE. Answered as [`ClientMsg::SectorTick`]
    /// (`result`, or `error` with `not in the pool` for a colour of a
    /// fader the served layout does not carry). Nothing reaches Live.
    SetColor {
        id: String,
        strip: StripRef,
        color: Option<ColorKey>,
    },
    /// A strip's MUTE ALARM switched in its channel detail (#188): `on`
    /// marks the fader, so it blinks red while muted. Answered as
    /// [`ClientMsg::SetColor`] (`result`, or `error` with `not in the pool`
    /// for a mark of a fader the served layout does not carry; off is
    /// always taken). Nothing reaches Live.
    SetMuteAlarm {
        id: String,
        strip: StripRef,
        on: bool,
    },
    /// A strip's MUTE GUARD switched in its channel detail (#203): `on`
    /// makes the fader's mute act only by a hold. Answered as
    /// [`ClientMsg::SetMuteAlarm`]. Nothing reaches Live.
    SetMuteGuard {
        id: String,
        strip: StripRef,
        on: bool,
    },
    /// A strip's rule for one scene set in its channel detail's SCENES
    /// (#207): none (or a rule that moves nothing) removes it. Answered as
    /// [`ClientMsg::SetColor`] (`result`, or `error` with `not in the
    /// pool`, `unknown scene` or `invalid rule`; a removal is always
    /// taken). Nothing reaches Live until a scene comes.
    SetSceneRule {
        id: String,
        strip: StripRef,
        scene: String,
        rule: Option<SceneRule>,
    },
    /// A tap of the Claps strip's TAP (#220), at page time `t` (ms): the
    /// hub snaps it to the nearest whole beat of Live's bar.
    ClapTap { t: f64 },
    /// A beat dot of the Claps strip switched (#220): `beat` 0 to 3.
    ClapBeat { beat: u8, on: bool },
    /// TAP held 1 s (#220): nothing claps, the pattern clears.
    ClapStop,
    /// A mic's trim changed through the warning (#319): the point's
    /// `device` (its name) to `tenths` of a dB. Answered with `result` once
    /// Live reads it back, else `error` with why.
    SetTrim {
        id: String,
        instance: String,
        target: String,
        device: String,
        tenths: i16,
    },
    /// The review's PA key (#344): a recording played in the hall. Answered
    /// with [`ServerMsg::Hall`]; a hub without `[review]` `hall` ignores it.
    Hall(HallAsk),
}

/// One write's outcome (#43, an `ack` item): Live ran it (`value`: what
/// Live reported, when the result has one), Live refused it (`error`), or
/// another client's newer set replaced it before it was written
/// (`superseded`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AckItem {
    /// The write's key ([`set_key`]).
    pub key: String,
    /// The page's sequence number of the `set` it answers.
    pub seq: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub superseded: bool,
}

impl AckItem {
    /// Live ran set `seq` of `key`; `value` is what its result reported.
    pub fn applied(key: &str, seq: u64, value: Option<Value>) -> Self {
        Self {
            key: key.to_string(),
            seq,
            value,
            error: None,
            superseded: false,
        }
    }

    /// Set `seq` of `key` failed: Live refused it, it timed out, or the
    /// instance is offline.
    pub fn failed(key: &str, seq: u64, error: &str) -> Self {
        Self {
            key: key.to_string(),
            seq,
            value: None,
            error: Some(error.to_string()),
            superseded: false,
        }
    }

    /// Set `seq` of `key` was replaced by another client's newer set before
    /// it was written.
    pub fn superseded(key: &str, seq: u64) -> Self {
        Self {
            key: key.to_string(),
            seq,
            value: None,
            error: None,
            superseded: true,
        }
    }
}

/// The state of one subscription: Live's value (and display string), or why
/// it has none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ValueItem {
    pub sub: String,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    pub value: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl ValueItem {
    /// Live's value (and display string) for `sub`.
    pub fn value(sub: &str, value: Value, display: Option<String>) -> Self {
        Self {
            sub: sub.to_string(),
            value: Some(value),
            display,
            error: None,
        }
    }

    /// `sub` has no value: its binding does not resolve, or the object went.
    pub fn error(sub: &str, error: &str) -> Self {
        Self {
            sub: sub.to_string(),
            value: None,
            display: None,
            error: Some(error.to_string()),
        }
    }
}

/// One Stream Deck key as Companion drew it (#52): its image (a `data:`
/// URL), its colour (`#rrggbb`) and whether Companion shows it pressed. A
/// key Companion has not drawn yet has neither image nor colour.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeckKey {
    pub key: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub img: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    pub pressed: bool,
}

/// Hub → client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMsg {
    /// The first message of every connection.
    Hello {
        proto: u32,
        build: String,
        min_client_proto: u32,
        /// The revision of the page policy (Content-Security-Policy) the hub
        /// sends with its pages now (#90): a page that loaded with another
        /// reloads. None from a hub before it; a page before it ignores it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        policy: Option<String>,
        /// The role of the socket's login (#184): the page shows `logged
        /// in: MBC`. None from a hub before it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        role: Option<crate::roles::Role>,
        /// The hub keeps recordings of the band's mix (`[review]`) and this
        /// login may look them over (#320): the page shows its REVIEW tab.
        /// False from a hub before it; a page before it ignores it.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        review: bool,
    },
    /// The script's result slots for a `cmd`, in command order.
    Result { id: String, data: Vec<Value> },
    /// A subscription's hub key, with its value when the hub has one.
    Subbed {
        sub: String,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "present"
        )]
        value: Option<Value>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        display: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// The latest value of each changed subscription (coalesced per client).
    Values { items: Vec<ValueItem> },
    /// An instance's connection state, sent on change.
    Instance {
        name: String,
        online: bool,
        busy: bool,
        set_name: String,
        /// Another hub holds this Live, reached through its instance link
        /// (#184): the FOH page's foot leaves it out (spec C8, mockup v3);
        /// absent (false) from an older hub.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        linked: bool,
        /// Live runs on the hub's PC, but its FohMixer script has not
        /// answered for [`SCRIPT_MISSING_AFTER_S`] (#184, spec §6.5: a Live
        /// update replaced the folder it was copied into); absent (false)
        /// from an older hub and while the instance is online.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        script_missing: bool,
        /// The instance is smixer, not Live (#314): a page never says to
        /// start Live for it; absent (false) from an older hub.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        smixer: bool,
        /// A mixer that is no Live is there and does not play: why not, in
        /// its own words (#385); absent while it plays or is away, for a
        /// Live and from an older hub.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        not_playing: Option<String>,
        /// The layout revision whose strips stand where this instance has
        /// them (#329): a page shows the instance online only once it shows
        /// that revision; absent while it is offline, without a layout and
        /// from an older hub.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        layout: Option<u64>,
    },
    /// A hub value (STAGE AUT).
    Hub { key: String, value: Value },
    /// The layout changed: GET `/api/layout` for revision `rev`.
    Layout { rev: u64 },
    /// The outcome of this client's writes (#43), coalesced per client: per
    /// key the item of the highest `seq`.
    Ack { items: Vec<AckItem> },
    /// The answer to `ping`: its number and page time echoed, and the hub's
    /// clock when it answered (`h`, UTC ms).
    Pong { n: u32, t: f64, h: f64 },
    /// Live's main-thread health on an instance (#43): on every busy change
    /// and at most 4 times a second while busy. `tick_age_ms` is the age of
    /// Live's last main-thread tick as the hub knows it.
    Link {
        instance: String,
        tick_age_ms: f64,
        busy: bool,
    },
    /// A request the hub could not serve (`id` of the `cmd`, if any).
    Error {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        message: String,
    },
    /// The Stream Deck (#52): sent on attach and whenever Companion's link
    /// goes up or down, only by a hub with a `[companion]` table (a page
    /// without it shows no tab).
    Deck {
        online: bool,
        columns: u32,
        rows: u32,
        title: String,
    },
    /// Keys' new states (#52), coalesced per key, only to a client viewing
    /// the tab.
    DeckKeys { items: Vec<DeckKey> },
    /// The answer to a `deck_press` (#52): Companion's OK (`rtt_ms`: its
    /// round trip from the hub) or why it was not done (`offline`, Companion's
    /// own error); a press the hub took without forwarding it (the key already
    /// held, or an up from a page that does not hold it) is `ok` at once.
    DeckAck {
        seq: u64,
        ok: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rtt_ms: Option<f64>,
    },
    /// The answer to `eq_list` (#71 PR E): the strip's binding as asked, the
    /// Pro-Q 4 instances found on its track (on it and in its racks' chains),
    /// or why none could be read (`error`: the instance offline, the track
    /// not found, the screen off).
    EqList {
        binding: Binding,
        items: Vec<EqItem>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// Every held editor, to every client, at once on each change (a held
    /// one shows locked on every other device).
    EqLocks { items: Vec<EqLock> },
    /// This client's editor: `opening`; `open` with the picture's `session`
    /// (its binary frames carry it) and size; `closed` with `reason` (and,
    /// when another client holds it, `since`: the hub's UTC ms).
    Eq {
        instance: String,
        path: String,
        state: EqState,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        width: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        height: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        since: Option<f64>,
    },
    /// The answer to this client's `eq_undo` (PR P2a): its editor's
    /// `session` (0: it holds none), the undo's input number `n`, and
    /// `result`: `done` (Pro-Q's ↶ read lit and was tapped), `nothing` (it
    /// read grey: nothing to undo, no tap; [`crate::eq::UNDO_NOTHING`]), or
    /// why not (no tap; a [`crate::eq::reason`] such as `UNDO_BUSY`,
    /// `UNDO_SOON`, `UNDO_MISSING`).
    EqUndo {
        session: u32,
        n: u32,
        result: String,
    },
    /// AbleSet's own page behind the hub (#90 B3): sent on attach and on
    /// every change of the hub's link to AbleSet, only by a hub with
    /// `[ableset]` (a page without it shows no AbleSet tab). `name` is
    /// AbleSet's name, `parent` the `[tls]` name (the page frames AbleSet
    /// only when it was opened by that name), `online` the link (`null`:
    /// not known yet, before the hub's first read decides; #90 B3 review
    /// 4), `lan_port` AbleSet's own port on the PC (the emergency link).
    /// `lan` is this page's own: its socket came over the LAN (the Access
    /// check's class, as its socket lines name it), so a failed probe is
    /// no sign-in there (#90 PR C review M2); an older hub names none,
    /// which reads as the tunnel's, as before.
    Ableset {
        title: String,
        name: String,
        parent: String,
        online: Option<bool>,
        lan_port: u16,
        #[serde(default)]
        lan: bool,
    },
    /// iemmixer's own page (#166): sent on attach, only by a hub with
    /// `[iem]` (a page without it shows no IEM tab). `url` is the page's
    /// address, framed directly (no proxy: iemmixer itself allows the
    /// frame), `title` the tab's title.
    Iem { url: String, title: String },
    /// Presenter's stage display (#90, the stage tab): sent on attach and
    /// at every change, only by a hub with `[presenter]` (a page without it
    /// shows no PRESENTER tab). `online` is the hub's link to Presenter
    /// (`null`: not known yet), `layouts` Presenter's stage layouts in its
    /// order (`GET /stage-displays`), `current` the one on stage now (none
    /// while not known). Kept as the hub last read them while Presenter is
    /// down.
    Presenter {
        online: Option<bool>,
        layouts: Vec<StageLayout>,
        current: Option<String>,
    },
    /// The answer to `presenter_switch` (#90): the switch's `seq` and
    /// `code`, done (Presenter answered with the layout on stage) or why
    /// not (`error`: Presenter down, a code it does not list, its refusal).
    PresenterAck {
        seq: u64,
        code: String,
        ok: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// REVERB (#130, D18): REVERB AUT, whether the reverb faders are
    /// lowered and why, the followed transport, the stop's wait, and each
    /// fader's return level and hand; at attach and on every change.
    Reverb(ReverbState),
    /// AUTOTUNE (#104, D19): AUTOTUNE AUT, the first target's Live set's
    /// transport and each target's state; at attach and on every change.
    Autotune(AutotuneState),
    /// The recording watch (#172): the `band` Live's transport, its record
    /// button and its armable tracks; at attach and on every change.
    Rec(RecState),
    /// Claps from the surface (#220): the Claps strip's phase, its
    /// pattern and Live's playhead; at attach and on every change (none
    /// a hub always tells it; a layout without a `+CLAPS` strip
    /// shows no TAP).
    Claps(crate::claps::ClapsState),
    /// The loudness points' readings (#151, spec §5.3): each changed
    /// strip's latest, paced with the meters (#51).
    Lufs { items: Vec<LufsItem> },
    /// The mics' input trims and the day's verdicts (#319), all of them; at
    /// attach and on every change.
    Trims { items: Vec<TrimItem> },
    /// The fader sectors' document (#148), at attach and after every
    /// change. (An older hub also sent `undo`, which a page ignores.)
    Sectors { doc: SectorsDoc },
    /// The strips' colours (#164), at attach and after every change.
    Colors { doc: ColorsDoc },
    /// The faders marked for the mute alarm (#188), at attach and after
    /// every change.
    MuteAlarms { doc: MuteAlarmsDoc },
    /// The faders whose mute the tablet guards by a hold (#203), at attach
    /// and after every change.
    MuteGuards { doc: MuteGuardsDoc },
    /// The scene rules (#207), at attach and after every change; sent only
    /// by a hub with an automation token (a page shows SCENES only then).
    Scenes { doc: ScenesDoc },
    /// A scene came (#207, `POST /api/scene`): its name, when (the hub's
    /// UTC ms), how many faders it moved, and whether it came just now
    /// (`live`; the last one told at attach is not: no flash for it).
    Scene {
        name: String,
        at_ms: f64,
        moved: u32,
        #[serde(default)]
        live: bool,
    },
    /// What goes on in the hall and since when (the hub's UTC ms), as the
    /// hub tells the program that mixes the stream (#334), at attach and at
    /// every change; sent only by a hub with `[happening]`.
    Happening {
        kind: crate::happening::HappeningKind,
        since_ms: i64,
    },
    /// Who works in the Ableton sets (#346), at attach and at every change;
    /// sent only by a hub with `[lock]` (a page without it has no LOCK key).
    Lock(crate::lock::LockView),
    /// A recording played in the hall (#344), at attach and at every change;
    /// sent only by a hub with `[review]` `hall`.
    Hall(HallState),
    /// How the recording of the voices stands (#360), at attach
    /// and at every change; sent only by a hub with `[voice]` (a page
    /// without it has no key `REC VOICE`).
    Voice(crate::voice::VoiceState),
    /// What dfb's modules do (#364), all of them, at attach and at every
    /// change; a hub without one on a track tells none.
    Dfb { items: Vec<crate::dfb::DfbItem> },
    /// A message of a newer hub that this page does not know (#90 B3): any
    /// other `type` reads as this, and the page ignores it, so a new
    /// message never breaks an older page.
    #[serde(other)]
    Unknown,
}

/// One of Presenter's stage layouts (#90, `GET /stage-displays`): its code,
/// the name the operator sees and Presenter's own description.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageLayout {
    pub code: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
}

/// The most writes one [`ClientMsg::Sets`] carries (#127 review M3): far
/// above any real link; the hub acks the items after them failed.
pub const MAX_SETS: usize = 32;

/// One write of a [`ClientMsg::Sets`] (#127): a `set`'s fields.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetItem {
    pub instance: String,
    pub target: String,
    pub prop: String,
    pub value: Value,
    pub seq: u64,
    pub t: f64,
    #[serde(rename = "final")]
    pub is_final: bool,
}

/// Why the reverb faders are lowered (#130, D18): a tap of REVERB, or
/// REVERB AUT at a stop of Live.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Low {
    Tap,
    Stop,
}

/// The Live set the recording watch follows (#172, the owner's decision:
/// recording happens there only).
pub const REC_INSTANCE: &str = "band";

/// What the recording watch says of a Live set (#172).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecWatch {
    /// Stopped with the record button off, or playing with neither armed
    /// tracks nor the record button: nothing to record, nothing missing.
    /// With the takes (#299): their switch is off.
    Off,
    /// Stopped with the record button on: the owner reads the button here.
    /// With the takes: they start with the next song.
    Ready,
    /// Playing, the record button on, a track armed; or the takes record.
    Recording,
    /// Playing with armed tracks, the record button off; or a song goes on
    /// and a take is missing.
    NotRec,
    /// Playing with the record button on, nothing armed.
    NoArm,
}

impl RecWatch {
    /// What `playing`, the record button and `armed` tracks make.
    pub fn of(playing: bool, record_mode: bool, armed: usize) -> Self {
        match (playing, record_mode, armed > 0) {
            (false, true, _) => Self::Ready,
            (true, true, true) => Self::Recording,
            (true, false, true) => Self::NotRec,
            (true, true, false) => Self::NoArm,
            (_, false, _) => Self::Off,
        }
    }

    /// Its name in the event log and the page's `data-state`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Ready => "ready",
            Self::Recording => "recording",
            Self::NotRec => "not_rec",
            Self::NoArm => "no_arm",
        }
    }
}

/// One armable track in [`RecState`] (#172): its index in `live_set tracks`,
/// its name and its `arm`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecTrack {
    pub index: u32,
    pub name: String,
    pub arm: bool,
}

/// The recording watch's state, told to every page (#172,
/// [`ServerMsg::Rec`]): `None` while not heard. Only tracks whose
/// `can_be_armed` read true and whose `arm` was heard are listed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecState {
    pub playing: Option<bool>,
    pub record_mode: Option<bool>,
    pub tracks: Vec<RecTrack>,
    /// The vocal takes in Session slots (#299); none: the hub has no
    /// `[takes]` for this Live.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub takes: Option<TakesWatch>,
}

impl RecState {
    /// How many tracks are armed.
    pub fn armed(&self) -> usize {
        self.tracks.iter().filter(|t| t.arm).count()
    }

    /// What the watch says now: the takes' word while arrangement record is
    /// off and their switch is known, else arrangement record's.
    pub fn watch(&self) -> RecWatch {
        match self.takes.filter(|_| self.record_mode != Some(true)) {
            None | Some(TakesWatch::Unknown) => self.arrangement(),
            Some(TakesWatch::Off) => RecWatch::Off,
            Some(TakesWatch::Ready) => RecWatch::Ready,
            Some(TakesWatch::Recording) => RecWatch::Recording,
            Some(TakesWatch::NotRec) => RecWatch::NotRec,
        }
    }

    /// What the armed tracks and the record button make, the takes left out.
    pub fn arrangement(&self) -> RecWatch {
        RecWatch::of(
            self.playing == Some(true),
            self.record_mode == Some(true),
            self.armed(),
        )
    }
}

/// One reverb fader in [`ReverbState`] (#130, D18).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReverbFader {
    /// Its volume's write key ([`set_key`]): a page's `set` of it is the
    /// engineer's hand.
    pub key: String,
    /// Its strip's label (the rule knows a fader by it across layouts).
    pub label: String,
    /// The level it returns to, while the rule holds it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub back: Option<f64>,
    /// The engineer moved it while the rule held it: let go (`MAN`) until
    /// the next stop.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hand: bool,
}

/// REVERB's state, told to every page (#130, D18, [`ServerMsg::Reverb`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReverbState {
    /// REVERB AUT is on.
    pub aut: bool,
    /// The reverb faders are lowered, and why; none at the song level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub low: Option<Low>,
    /// The followed transport (the first reverb fader's Live); none before
    /// it is heard.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playing: Option<bool>,
    /// A stop's 2 s wait runs.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub waiting: bool,
    /// The reverb faders, in Live's order.
    pub faders: Vec<ReverbFader>,
}

/// REVERB in `GET /api/status` (#130, D18): REVERB AUT, why the faders
/// are lowered (none at the song level), how many there are, the rule's
/// writes and the faders the hand took.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReverbStatus {
    pub aut: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub low: Option<Low>,
    pub faders: usize,
    pub writes: u64,
    pub hands: u64,
}

/// Where one AUTOTUNE target stands (#104): its rack's first macro at its
/// on value (`on`), at any other (`off`), not found yet or no value heard
/// yet (`waiting`), or no rack to switch (`missing`: none, two, or one
/// without a first macro).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetState {
    On,
    Off,
    Waiting,
    Missing,
}

/// One AUTOTUNE target in [`AutotuneState`] (#104): its label and state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutotuneTargetState {
    pub label: String,
    pub state: TargetState,
}

/// AUTOTUNE's state, told to every page (#104, D19,
/// [`ServerMsg::Autotune`]); since #140 PR 3b (spec §9) the first target's
/// Live set's song and key in force, whether a key is still being checked,
/// the singers, the song map's counts and Live's bar. Every new field is
/// absent at its default (an older hub's message reads as before).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutotuneState {
    /// AUTOTUNE AUT is on.
    pub aut: bool,
    /// The first target's Live set's transport; none before it is heard.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playing: Option<bool>,
    /// The targets, in Live's order.
    pub targets: Vec<AutotuneTargetState>,
    /// The song the playhead is in (none: out of every song).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub song: Option<u16>,
    /// The key in force (`F#m`; none outside a song or in a keyless one).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// AUT on, Live playing in a keyed song, and some target's key not
    /// confirmed yet (the surface says `checking`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub checking: bool,
    /// Each singer, in Live's order of their first track.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub singers: Vec<SingerState>,
    /// The song map's problems, key changes and keyed songs.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub map_problems: usize,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub map_changes: usize,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub map_keyed: usize,
    /// The key Live's bar showed at its last read-back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bar: Option<String>,
    /// The song in force's next key change after the playhead, with its key
    /// clip's name (#140 PR 3c, PR #150 review K1: the panel's head reads
    /// `F → G at Key {G}`); none outside a song or after its last change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<ComingChange>,
    /// The song map's first problems in words (at most
    /// [`MAP_TEXTS`], PR #150 review K2, M3: the panel's foot names them).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub map_texts: Vec<String>,
}

/// How many of the song map's problems the pages are told in words.
pub const MAP_TEXTS: usize = 3;

/// A song's coming key change (#140 PR 3c): the key and its clip's name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComingChange {
    pub key: String,
    pub clip: String,
}

/// Whether a count is 0 (left out of a message).
fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// One of a singer's tracks on the surface (#140 PR 3b): its selector on
/// the autotune chain (`tune`) or DRY (`dry`), or the singer has no such
/// track (`none`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackState {
    Tune,
    Dry,
    None,
}

/// One singer in [`AutotuneState`] (#140 PR 3b, spec §2.2, §9): its id
/// (`layout::singer_of`; empty for a target that names no singer, which
/// has no manual off: PR #147 review N6), its label, its stream and PA
/// tracks, whether it is off by hand, whether its tracks' keys and targets
/// are fine, and why not (`stream Key reads G, wrote F`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SingerState {
    pub id: String,
    pub label: String,
    pub stream: TrackState,
    pub pa: TrackState,
    pub off: bool,
    pub key_ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// Every one of its tracks with a key device holds the key in force,
    /// written and read back (PR #150 review M4: the panel's `✓` means
    /// that, never a key still on its way).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub confirmed: bool,
    /// Its `why` is the hub's own wait (its set's fall back to DRY not
    /// kept, Live's track list, a rack not found again: PR #150 re-review
    /// m1), never its key's or its target's: the panel shows its key as it
    /// stands and no "rewrite at the next change".
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub waiting: bool,
}

/// Why a target's selector is where the hub's rule put it (#140 PR 3b,
/// spec §7's names): AUT off (`aut`), its set held while its markers
/// settle (`held`), its rack not confirmed by a walk since a hold or a
/// track-list change while its set is not held (`unconfirmed`, PR #147
/// re-review R6), Live stopped (`stop`), out of every song (`span`), a
/// keyless song (`no_key`), its singer off by hand (`singer_off`), a
/// target problem (`problem`), another writer moved it (`another_writer`),
/// the script's fall back to DRY not armed (`unarmed`), its key not
/// confirmed for the key in force (`mismatch`), or on (`play`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SwitchWhy {
    Aut,
    Held,
    Unconfirmed,
    Stop,
    Span,
    NoKey,
    SingerOff,
    Problem,
    AnotherWriter,
    Unarmed,
    Mismatch,
    Play,
}

/// A target's decision (#140 PR 3b): its autotune chain selected (`on`) or
/// DRY, and why.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decision {
    pub on: bool,
    pub why: SwitchWhy,
}

/// Where a target's key stands (#140 PR 2b; spec §5): nothing written yet
/// (`no_key`), a write on its way and not read back yet (`writing`), the
/// read-back showed the key written (`confirmed`) or another key or none
/// (`mismatch`), Live refused the write or the read (`refused`: a Max map
/// holds the parameter), or its values changed since the hub confirmed
/// its key (`another_writer`: shown, never fought).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyState {
    NoKey,
    Writing,
    Confirmed,
    Mismatch,
    Refused,
    AnotherWriter,
}

/// One AUTOTUNE target's key device in `GET /api/status` (#140 PR 2): which
/// device holds its Key and Scale (`auto_tune`, `gridder`) and its path,
/// their values as last heard (both), the key they show (`F#m`; none for a
/// scale step other than Major or Minor), or why it has none (`problem`);
/// since PR 2b the key the hub last wrote there (`want`) and where it
/// stands (`state`). `state` judges `want`, the key LAST WRITTEN there,
/// not the key in force: while a write is held, or a target found waits
/// for its values, it still names the old key (or `no_key`). A reader that
/// asks whether a target holds the key in force compares `want` with the
/// set's `keys[].key` too (PR #144 review M2). For `gridder` the values and
/// `shows` are Live's side
/// of AudioGridder's slots only, never the remote plug-in: the spike read a
/// slot on C while its remote Auto-Tune was on Bb (spec §5), so `confirmed`
/// there means the write went through and Live's slot reads the key back.
/// Every field is absent in an older hub's answer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct KeyTargetStatus {
    #[serde(default)]
    pub device: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub values: Option<[f64; 2]>,
    #[serde(default)]
    pub shows: Option<String>,
    #[serde(default)]
    pub problem: Option<String>,
    #[serde(default)]
    pub want: Option<String>,
    #[serde(default)]
    pub state: Option<KeyState>,
}

/// One AUTOTUNE target in `GET /api/status` (#104): its Live set, track
/// (LOM target) and label, its on value, its state, the path of the macro
/// the hub found, or why it found none, and its key device once its rack
/// was found (#140 PR 2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AutotuneTargetStatus {
    pub instance: String,
    pub track: String,
    pub label: String,
    pub on: u8,
    pub state: TargetState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<KeyTargetStatus>,
    /// The hub's last decision for its selector (#140 PR 3b; none before
    /// its rack is found).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision: Option<Decision>,
    /// Whether a write of its selector is on its way, unanswered (#140: a
    /// stop's spread DRY still to come counts).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub writing: bool,
}

/// A Live set's key in force in `GET /api/status` (#140 PR 2): the song
/// the playhead is in (none outside every song) and its key (`F#m`; none
/// in a keyless song), and the position it was judged at: the playhead
/// (beats), the transport and the tempo as last heard; since PR 2b the key
/// Live's bar showed at its last read-back (`bar`; none before one, or for
/// a scale other than Major or Minor).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct KeyInForce {
    #[serde(default)]
    pub instance: String,
    #[serde(default)]
    pub song: Option<u16>,
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub time: Option<f64>,
    #[serde(default)]
    pub playing: Option<bool>,
    #[serde(default)]
    pub tempo: Option<f64>,
    #[serde(default)]
    pub bar: Option<String>,
}

/// AUTOTUNE in `GET /api/status` (#104, D19): AUTOTUNE AUT, the rule's
/// writes, the taps, each target, each Live set's key in force (#140 PR 2)
/// and each Live set's registration of its DRY writes with its script
/// (#140 PR 3a); none in an older hub's answer. Since #140 PR 3b `writes`
/// counts the selector batches the rule sent, `taps` is always 0 (a tap is
/// refused; kept for an older reader) and `singers_off` names the singers
/// off by hand, sorted. `engage_delay_ms` (#190) is the hub's `[autotune]`
/// setting: how long a play start's selector-on writes wait (0: none).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AutotuneStatus {
    pub aut: bool,
    pub writes: u64,
    #[serde(default)]
    pub taps: u64,
    pub targets: Vec<AutotuneTargetStatus>,
    #[serde(default)]
    pub keys: Vec<KeyInForce>,
    #[serde(default)]
    pub safe: Vec<SafeStatus>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub singers_off: Vec<String>,
    #[serde(default)]
    pub engage_delay_ms: u64,
}

/// Where a Live set's registration of its DRY writes stands (#140 PR 3a,
/// PR #146 review I2): on its way to the script (`sent`), kept by it
/// (`kept`: the script makes them when the hub is gone), or failed
/// (`failed`: what the script holds is not known).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SafeState {
    Sent,
    Kept,
    Failed,
}

/// One Live set's registration of its DRY writes in `GET /api/status`
/// (#140 PR 3a): where it stands, how many selectors it names, and why it
/// failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SafeStatus {
    pub instance: String,
    pub state: SafeState,
    pub targets: usize,
    pub problem: Option<String>,
}

/// One Live set's song map in `GET /api/status` (#140): its counts, which
/// Sections track it read, when it was read (hub UTC ms), whether it is
/// stale (the set went offline since, or its last read failed: the next
/// read replaces it) and whether the set's reads gave up (PR #145 review
/// M7: their retries spent, it waits for the next trigger; false in an
/// older hub's answer).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SongMapStatus {
    pub instance: String,
    pub songs: usize,
    pub keyed: usize,
    pub changes: usize,
    pub problems: usize,
    pub sections: SectionsState,
    pub at_ms: u64,
    pub stale: bool,
    #[serde(default)]
    pub gave_up: bool,
}

/// One problem of a song map in `GET /api/songmap` (#140): what, which
/// song, where (beats), and in words (English).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProblemReport {
    pub kind: ProblemKind,
    pub song: Option<u16>,
    pub time: Option<f64>,
    pub text: String,
}

/// A key in `GET /api/songmap` (#140): its root (C = 0 … B = 11), whether
/// it is minor, and its name in Auto-Tune's spelling (`F#m`, review M7: the
/// report is compared with verification 2 by hand; empty in an older hub's
/// answer).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyReport {
    pub root: u8,
    pub minor: bool,
    #[serde(default)]
    pub name: String,
}

impl From<Key> for KeyReport {
    fn from(key: Key) -> Self {
        Self {
            root: key.root,
            minor: key.minor,
            name: key.name(),
        }
    }
}

/// A key change in `GET /api/songmap` (#140): from `time` (beats), this key.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChangeReport {
    pub time: f64,
    pub key: KeyReport,
}

/// A song's span in `GET /api/songmap` (#140): its number, its start and
/// end in beats (no end: not ended), its key (none: no autotune in the
/// span) and its key changes in time order, each key with its name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpanReport {
    pub number: u16,
    pub start: f64,
    pub end: Option<f64>,
    pub key: Option<KeyReport>,
    pub changes: Vec<ChangeReport>,
}

impl From<&Span> for SpanReport {
    fn from(span: &Span) -> Self {
        Self {
            number: span.number,
            start: span.start,
            end: span.end,
            key: span.key.map(KeyReport::from),
            changes: span
                .changes
                .iter()
                .map(|change| ChangeReport {
                    time: change.time,
                    key: KeyReport::from(change.key),
                })
                .collect(),
        }
    }
}

/// `GET /api/songmap?instance=<name>` (#140): a Live set's newest song map,
/// its read's number and time (hub UTC ms), whether it is stale, which
/// Sections track it read, its counts, every span and every problem.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SongMapReport {
    pub instance: String,
    pub read_no: u64,
    pub at_ms: u64,
    pub stale: bool,
    pub sections: SectionsState,
    pub counts: Counts,
    pub spans: Vec<SpanReport>,
    pub problems: Vec<ProblemReport>,
}

/// A fader link's switch in `GET /api/status` (#130).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FaderLinkStatus {
    pub instance: String,
    pub id: String,
    pub on: bool,
}

impl SetItem {
    /// The write a `set` message carries; none for any other message.
    pub fn of(msg: ClientMsg) -> Option<Self> {
        match msg {
            ClientMsg::Set {
                instance,
                target,
                prop,
                value,
                seq,
                t,
                is_final,
            } => Some(Self {
                instance,
                target,
                prop,
                value,
                seq,
                t,
                is_final,
            }),
            _ => None,
        }
    }
}

/// The hub key of a subscription: `instance|target|prop|display`, with the
/// target in canonical form (whitespace between steps collapsed; names are
/// kept as they are).
pub fn hub_key(instance: &str, target: &str, prop: &str, display: bool) -> String {
    format!("{}|{display}", set_key(instance, target, prop))
}

/// The key of a write (#43, `set` / `ack`): `instance|target|prop`, the hub
/// key without `display`, the target in canonical form.
pub fn set_key(instance: &str, target: &str, prop: &str) -> String {
    format!("{instance}|{}|{prop}", canonical_target(target))
}

/// The write key ([`set_key`]) of a hub key ([`hub_key`]): the hub key
/// without its `display` field (#43: a page closes a write by its
/// subscription's value).
pub fn write_key_of(hub_key: &str) -> &str {
    hub_key
        .rsplit_once('|')
        .map_or(hub_key, |(key, _display)| key)
}

/// The Live properties of a track's meters (spec X2): the one list the page
/// subscribes from and the hub paces (#51).
pub const METER_PROPS: [&str; 3] = [
    "output_meter_level",
    "output_meter_left",
    "output_meter_right",
];

/// Whether a hub key ([`hub_key`]) is a meter's (#51): its property, the
/// second field from the right (`instance|target|prop|display`), is one of
/// [`METER_PROPS`], so a `|` inside a track name in the target cannot fool
/// it.
pub fn is_meter_key(hub_key: &str) -> bool {
    hub_key
        .rsplit('|')
        .nth(1)
        .is_some_and(|prop| METER_PROPS.contains(&prop))
}

/// An idle page's meter period when its `idle` names none (#51), ms.
pub const IDLE_METER_MS: u32 = 250;
/// The shortest meter period an idle page gets, ms.
pub const IDLE_METER_MIN_MS: u32 = 100;
/// The longest meter period an idle page gets, ms.
pub const IDLE_METER_MAX_MS: u32 = 2000;

/// How the hub sends one client's meter values (#51).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Pace {
    /// As Live flushes them: an active page.
    #[default]
    Full,
    /// At most once per period, the louder value of each meter kept: an
    /// idle page.
    Every(Duration),
    /// None until the page wakes: a hidden page (a locked iPad).
    Paused,
}

/// The meter pace of an `idle` message (#51): awake (`on` false) is full
/// rate; `meter_ms` 0 pauses; any other period is clamped to
/// [`IDLE_METER_MIN_MS`]..=[`IDLE_METER_MAX_MS`], [`IDLE_METER_MS`] when
/// absent.
pub fn meter_pace(on: bool, meter_ms: Option<u32>) -> Pace {
    match (on, meter_ms) {
        (false, _) => Pace::Full,
        (true, Some(0)) => Pace::Paused,
        (true, ms) => Pace::Every(Duration::from_millis(u64::from(
            ms.unwrap_or(IDLE_METER_MS)
                .clamp(IDLE_METER_MIN_MS, IDLE_METER_MAX_MS),
        ))),
    }
}

/// The body of an API error.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiError {
    pub code: String,
    pub message: String,
}

impl ApiError {
    pub fn new(code: &str, message: &str) -> Self {
        Self {
            code: code.to_string(),
            message: message.to_string(),
        }
    }
}

/// One Live instance in `GET /api/status`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InstanceStatus {
    pub name: String,
    pub port: u16,
    pub online: bool,
    pub busy: bool,
    pub set_name: String,
    pub live_version: String,
    pub script_version: String,
    /// The last heartbeat's age of Live's main-thread tick.
    pub main_tick_age_ms: Option<f64>,
    /// Client subscriptions (hub keys) on this instance: the pages' (the
    /// hub's own keepers' and rules' left out).
    pub subscriptions: usize,
    /// Live listeners the hub holds on this instance for its clients
    /// (subscriptions and the name guards of name bindings, deduplicated;
    /// the hub's own keepers' left out, #58 and #68).
    pub listeners: usize,
    /// Failed connection attempts since the last connection (0 while
    /// connected).
    pub connect_failures: u64,
    /// Why the last attempt failed (nothing listens, a timeout, the port
    /// answers as another instance), until a connection succeeds.
    pub last_error: Option<String>,
    /// The groups the hub keeps unfolded (#58): those a strip's track sits
    /// in, up the chain, as Live last said; Live meters no track inside a
    /// folded group.
    #[serde(default)]
    pub unfolded: Vec<String>,
    /// The instance's transport (#130, D18), as the hub last heard
    /// `is_playing`; none before it heard one (and in an older hub's
    /// answer).
    #[serde(default)]
    pub playing: Option<bool>,
    /// Live runs on the hub's PC without its FohMixer script answering
    /// (#184, `script missing`); absent (false) in an older hub's answer.
    #[serde(default)]
    pub script_missing: bool,
    /// The instance is smixer, not Live (#314); absent (false) in an older
    /// hub's answer.
    #[serde(default)]
    pub smixer: bool,
}

/// How long a local instance stays offline while Live runs before the hub
/// says its script is missing (#184, spec §6.5): 60 s.
pub const SCRIPT_MISSING_AFTER_S: u64 = 60;

/// A layout binding that does not resolve on its instance (spec §2.5 D4,
/// I5): its LOM target and the script's answer (a missing or an ambiguous
/// name).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unresolved {
    pub instance: String,
    pub target: String,
    pub error: String,
}

/// The layout in `GET /api/status`: the served revision (0: none), why the
/// file on disk is not served, if it is not, and the bindings that did not
/// resolve at the last check of each connected instance (a check runs when
/// a layout is accepted and when an instance connects).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayoutStatus {
    pub rev: u64,
    pub error: Option<String>,
    pub unresolved: Vec<Unresolved>,
    /// The Tuner markers (#68); absent in an older hub's answer.
    #[serde(default)]
    pub markers: MarkersStatus,
}

/// The Tuner markers in `GET /api/status` (#68, I9): how many the hub
/// found, and every marker problem (also a marker with no group, which
/// shows on no page).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MarkersStatus {
    pub found: usize,
    pub problems: Vec<crate::markers::MarkerReport>,
    /// Every fader link the composition made, with its partner count
    /// (#130); absent in an older hub's answer.
    #[serde(default)]
    pub links: Vec<crate::markers::LinkReport>,
    /// Every `+CTRL` id the frame names, with its Tuner count (#104);
    /// absent in an older hub's answer.
    #[serde(default)]
    pub ctrls: Vec<crate::markers::CtrlReport>,
}

/// STAGE AUT in `GET /api/status`: the flag and the mute writes it made.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageAutStatus {
    pub on: bool,
    pub writes: u64,
}

/// The HTTPS listener of the public name in `GET /api/status` (#17).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HttpsStatus {
    /// The bound port (the configured one while it is not bound).
    pub port: u16,
    /// Whether the port is bound; when not, why (it is tried again).
    #[serde(default)]
    pub bound: bool,
    #[serde(default)]
    pub bind_error: Option<String>,
    /// The certificate of the `[tls]` name, beside the port.
    #[serde(flatten)]
    pub cert: CertStatus,
}

/// One name's certificate in `GET /api/status` (#90): the `[tls]` name's,
/// AbleSet's and each `[sites]` name's.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CertStatus {
    /// Whether the HTTPS listener has one that is still good.
    pub serving: bool,
    /// Its end (Unix seconds), and the whole days until then.
    pub not_after: Option<i64>,
    pub days_left: Option<i64>,
    /// Why there is none, or no newer one.
    pub error: Option<String>,
}

/// AbleSet's own page behind the hub (#90) in `GET /api/status`: its name
/// (`[ableset]`), the hub's link to AbleSet's web app, that name's own
/// certificate and its taken WebSocket slots.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AbleSetStatus {
    pub name: String,
    /// AbleSet's web app on this PC (`[ableset] upstream`).
    #[serde(default)]
    pub upstream: String,
    /// The link (B3, the hub reads AbleSet's index every 5 s): up (down
    /// only after two failed reads in a row; none: not known yet), why the
    /// last read failed (none after a good one), and when it was last read
    /// (Unix seconds). The link's fields are absent in an older hub's
    /// answer.
    #[serde(default)]
    pub online: Option<bool>,
    #[serde(default)]
    pub last_error: Option<String>,
    #[serde(default)]
    pub checked: Option<i64>,
    pub cert: CertStatus,
    /// The taken WebSocket slots of AbleSet's tunnels (B2): the open
    /// tunnels, the upgrades still waiting for AbleSet's 101 or for their
    /// two ends, and an upgrade's non-101 answer still streaming; absent in
    /// an older hub's answer.
    #[serde(default)]
    pub sockets: usize,
}

/// A `[sites]` name (#317) in `GET /api/status`: a web app on the hub's PC
/// served under a name of its own, its certificate and its open WebSockets.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiteStatus {
    pub name: String,
    /// The app's address on this PC.
    pub upstream: String,
    pub cert: CertStatus,
    pub sockets: usize,
}

/// cloudflared's readiness in `GET /api/status` (#17).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TunnelStatus {
    /// Ready connections to Cloudflare's edge (0: the tunnel is down).
    pub ready_connections: u32,
    /// Why the last check failed, when it did.
    pub error: Option<String>,
    /// When it was last checked (Unix seconds; none yet: `None`).
    pub checked: Option<i64>,
}

/// Remote access in `GET /api/status` (#17): the public name, its HTTPS
/// listener, whether internet requests are let in (with an Access JWT) and
/// the tunnel.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteStatus {
    /// The `[tls]` name.
    pub name: Option<String>,
    pub https: Option<HttpsStatus>,
    /// `[access]` is configured: internet requests with a valid Access JWT
    /// are served; without it every internet request is refused.
    pub access: bool,
    pub tunnel: Option<TunnelStatus>,
}

/// The longest `error` a page's report carries, in characters (#43): the
/// error's own text (the page cuts it to 300 characters) and the first
/// lines of the thrown value's stack (4096 bytes at most). The page cuts the
/// whole `error` to it and the hub keeps that much; a report stays well
/// under the route's 10 KiB body limit.
pub const REPORT_ERROR_MAX_CHARS: usize = 4500;

/// What a page reports about itself (#26, `POST /api/client-report`): the
/// event and the page's state, every field optional text. The hub keeps
/// these fields only (serde drops any other), each cut short and stripped of
/// control characters.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReportFields {
    /// What happened: `load`, `connected`, `disconnected`, `reconnect`,
    /// `visibility`, `sw`, `wake-lock`, `error` or `perf`.
    pub kind: Option<String>,
    /// `standalone` (a Home Screen app) or `browser` (a browser tab).
    pub display: Option<String>,
    /// The browser's user agent.
    pub ua: Option<String>,
    /// The page's build (its bundle's `VERSION`).
    pub build: Option<String>,
    /// The host the page was loaded from (`location.host`).
    pub host: Option<String>,
    /// The screen: `<width>x<height>@<device pixel ratio>`.
    pub screen: Option<String>,
    /// The service worker (`data-sw`); none off the https origin.
    pub sw: Option<String>,
    /// The Screen Wake Lock (`data-wake-lock`); none off the https origin.
    pub wake_lock: Option<String>,
    /// `visible` or `hidden`.
    pub visibility: Option<String>,
    /// The hub socket's reconnects since the page loaded.
    pub reconnects: Option<String>,
    /// The error's text (an `error` report).
    pub error: Option<String>,
    /// A `perf` report (#5, K4): frames per second over the page's last
    /// 10 s of frames, one decimal (`59.9`); none before the first window.
    pub fps: Option<String>,
    /// A `perf` report: the longest gap between two frames in that window,
    /// whole ms.
    pub long_frame_ms: Option<String>,
    /// A `perf` report: the most pointers down at once since the page's
    /// previous `perf` report.
    pub touches_max: Option<String>,
    /// A `perf` report: the latest pointer's type (`touch`, `mouse`,
    /// `pen`).
    pub pointer: Option<String>,
}

/// A page's report as the hub keeps it (`GET /api/status`
/// `client_reports`, #26).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientReport {
    /// When the hub got it (Unix seconds).
    pub at: u64,
    /// The address it came from (through the tunnel: cloudflared's).
    pub peer: String,
    /// Through the tunnel: the client's address as Cloudflare names it
    /// (`cf-connecting-ip`); none on the LAN (the peer is the client).
    #[serde(default)]
    pub client: Option<String>,
    /// `lan` or `internet`, as the Access check classifies the request.
    pub source: String,
    #[serde(flatten)]
    pub fields: ReportFields,
}

/// The Stream Deck's Companion link in `GET /api/status` (#52), from the
/// Companion task's snapshot: online, why the last attempt failed (until a
/// session starts), the failed attempts since the last session, Companion's
/// and its Satellite API's versions, and how many keys Companion drew this
/// session.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompanionStatus {
    pub online: bool,
    pub last_error: Option<String>,
    pub connect_failures: u64,
    pub companion_version: Option<String>,
    pub api_version: Option<String>,
    pub keys: u32,
}

/// `GET /api/status`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HubStatus {
    pub instances: Vec<InstanceStatus>,
    pub layout: LayoutStatus,
    pub stage_aut: StageAutStatus,
    /// Connected client WebSockets.
    pub clients: usize,
    /// Remote access (#17); absent in an older hub's answer.
    #[serde(default)]
    pub remote: RemoteStatus,
    /// The pages' latest reports, oldest first (#26); absent in an older
    /// hub's answer.
    #[serde(default)]
    pub client_reports: Vec<ClientReport>,
    /// The Stream Deck's Companion link (#52); none without `[companion]`
    /// (and in an older hub's answer).
    #[serde(default)]
    pub companion: Option<CompanionStatus>,
    /// AbleSet's page (#90); none without `[ableset]` (and in an older
    /// hub's answer).
    #[serde(default)]
    pub ableset: Option<AbleSetStatus>,
    /// The `[sites]` names (#317); empty in an older hub's answer.
    #[serde(default)]
    pub sites: Vec<SiteStatus>,
    /// Presenter's stage display (#90); none without `[presenter]` (and in
    /// an older hub's answer).
    #[serde(default)]
    pub presenter: Option<PresenterStatus>,
    /// REVERB (#130, D18); the defaults in an older hub's answer.
    #[serde(default)]
    pub reverb: ReverbStatus,
    /// The strip leaders' fader link switches (#130); none in an older
    /// hub's answer.
    #[serde(default)]
    pub fader_links: Vec<FaderLinkStatus>,
    /// AUTOTUNE (#104, D19); the defaults in an older hub's answer.
    #[serde(default)]
    pub autotune: AutotuneStatus,
    /// Each Live set's song map, once read (#140); none in an older hub's
    /// answer.
    #[serde(default)]
    pub songmap: Vec<SongMapStatus>,
    /// The LUFS devices and points (#151); the defaults in an older hub's
    /// answer.
    #[serde(default)]
    pub lufs: LufsStatus,
    /// The fader sectors (#148); the defaults in an older hub's answer.
    #[serde(default)]
    pub sectors: SectorsStatus,
    /// The strips' colours (#164); the defaults in an older hub's answer.
    #[serde(default)]
    pub colors: ColorsStatus,
    /// The faders marked for the mute alarm (#188); the defaults in an
    /// older hub's answer.
    #[serde(default)]
    pub mute_alarms: MuteAlarmsStatus,
    /// The faders whose mute the tablet guards (#203); the defaults in an
    /// older hub's answer.
    #[serde(default)]
    pub mute_guards: MuteGuardsStatus,
    /// The scene automation (#207); the defaults in an older hub's answer.
    #[serde(default)]
    pub scenes: ScenesStatus,
    /// The instance link this hub serves (#184, `[link]`); none without it
    /// (and in an older hub's answer).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<LinkStatus>,
    /// Listen (#210): the devices heard, the track listened to, the counts;
    /// the defaults in an older hub's answer.
    #[serde(default)]
    pub listen: crate::listen::ListenStatus,
    /// Claps from the surface (#220): the Claps track, the phase, what the
    /// device is told and was heard; the defaults in an older hub's answer.
    #[serde(default)]
    pub claps: crate::claps::ClapsStatus,
    /// The vocal takes in Session slots (#299); none without `[takes]`
    /// (and in an older hub's answer).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub takes: Option<crate::takes::TakesStatus>,
    /// The recording of the band's mix (#320); none without `[review]` (and in an
    /// older hub's answer).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<crate::review::ReviewStatus>,
    /// The stream's source the hub follows (#314); none when it follows
    /// nobody (and in an older hub's answer).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow: Option<FollowStatus>,
    /// What goes on in the hall, as last told (#334); none without
    /// `[happening]` (and in an older hub's answer).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub happening: Option<crate::happening::HappeningStatus>,
    /// Who works in the Ableton sets, as last read (#346); none without
    /// `[lock]` (and in an older hub's answer).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lock: Option<crate::lock::LockView>,
    /// The recording played in the hall (#344), as a page is told that does
    /// not hold it; none without `[review]` `hall` (and in an older hub's
    /// answer).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hall: Option<HallState>,
    /// The recording of the voices (#360); none without `[voice]`
    /// (and in an older hub's answer).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<crate::voice::VoiceState>,
    /// The silent start a Live owes (#373); none while none is owed (and in
    /// an older hub's answer).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub silent_start: Option<SilentStartStatus>,
    /// Which tokens `GET /api/mbc/stream-proof` takes are set (#274); the
    /// defaults in an older hub's answer.
    #[serde(default)]
    pub stream_proof: StreamProofStatus,
    /// Who can log in (#321); the defaults in an older hub's answer.
    #[serde(default)]
    pub login: LoginStatus,
}

/// `/api/status` `silent_start` (#373).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SilentStartStatus {
    pub instance: String,
    /// What it waits for (`lock`, `person`, `program`, `voice`, `plays` or
    /// `sounds`); none when it was just asked for.
    pub waits: Option<String>,
}

/// `/api/status` `follow` (#314).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FollowStatus {
    /// The address that names the last scene.
    pub url: String,
    /// The last scene it named.
    pub scene: Option<String>,
    /// Why the last look brought none.
    pub error: Option<String>,
}

/// `/api/status` `login` (#321).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoginStatus {
    /// The roles with a PIN, by name.
    pub pins: Vec<String>,
    /// Why nobody can log in as the engineer, when nobody can.
    pub error: Option<String>,
}

/// `/api/status` `stream_proof` (#274): whether the automation token (#207)
/// and the stream proof's read-only token are set, never a value.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamProofStatus {
    pub automation: bool,
    pub read_only: bool,
}

/// `/api/status` `link` (#184): the instance link a hub serves: where it
/// listens, which local instance it relays, the open link's peer and since
/// when (Unix ms), how many links it took and refused, and the last
/// refusal's words with its peer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkStatus {
    pub listen: String,
    pub instance: String,
    #[serde(default)]
    pub peer: Option<String>,
    #[serde(default)]
    pub connected_since_ms: Option<u64>,
    #[serde(default)]
    pub links: u64,
    #[serde(default)]
    pub refusals: u64,
    #[serde(default)]
    pub last_refusal: Option<String>,
    /// LUFS datagrams the link dropped because it lagged behind.
    #[serde(default)]
    pub lufs_dropped: u64,
    /// Why the listener is not bound yet (it is tried again every 2 s).
    #[serde(default)]
    pub error: Option<String>,
}

/// `/api/status` `presenter` (#90): Presenter's address (`[presenter]
/// url`), the hub's link to it (none: not known yet), why it last failed,
/// how many stage layouts it lists and the one on stage, and the open
/// tunnels of its stage pages' sockets.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresenterStatus {
    pub url: String,
    pub online: Option<bool>,
    #[serde(default)]
    pub last_error: Option<String>,
    #[serde(default)]
    pub layouts: usize,
    #[serde(default)]
    pub current: Option<String>,
    #[serde(default)]
    pub sockets: usize,
}

/// `/api/status` `colors` (#164): how many faders have a colour, how many
/// of those no pool fader carries (`unknown`: a track renamed in Live), and
/// why the file on disk is not served (`error`: the last good document
/// stays).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColorsStatus {
    pub strips: usize,
    pub unknown: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// `/api/status` `mute_alarms` (#188): how many faders are marked, how
/// many of those no pool fader carries (`unknown`: a track renamed in
/// Live), and why the file on disk is not served (`error`: the last good
/// document stays).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MarksStatus {
    pub strips: usize,
    pub unknown: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// `/api/status` `mute_alarms` (#188).
pub type MuteAlarmsStatus = MarksStatus;

/// `/api/status` `mute_guards` (#203): the same shape, for the faders the
/// tablet guards.
pub type MuteGuardsStatus = MarksStatus;

/// `/api/status` `scenes` (#207): whether the hub takes scenes (an
/// automation token is set), how many faders have a rule, how many of
/// those no pool fader carries, why the file is not served, the scene
/// names heard, the last scene, and the glides running now.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScenesStatus {
    pub on: bool,
    pub strips: usize,
    pub unknown: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub known: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<String>,
    pub glides: usize,
    /// Every glide step written since the start.
    pub writes: u64,
}

/// `/api/status` `sectors` (#148): the served document's revision, its
/// layouts, its distinct faders and the refs no pool fader carries
/// (`unknown`: a track renamed in Live), and why the file on disk is not
/// served (`error`: the last good document stays). An older hub's `undo`
/// field is ignored.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SectorsStatus {
    pub rev: u64,
    pub layouts: usize,
    pub strips: usize,
    pub unknown: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// One loudness point's reading (#151, spec §5.3): the strip by its
/// instance and binding target (canonical, the key a page holds its strip
/// by), the reading in tenths (an input point's `S`, pre-fader, as trueLevel; an output
/// point's `S` plus its fader's dB, silence when muted), none when there is
/// none (no device, stale, offline), and the strip's problem.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LufsItem {
    pub instance: String,
    pub target: String,
    pub tenths: Option<i16>,
    /// An input point's `V`, the reading that skips pauses, in tenths: the
    /// spring's (mockup v13). None on an output point.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<i16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<LufsProblem>,
}

/// `/api/status` `lufs` (#151, spec §5.3).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LufsStatus {
    #[serde(default)]
    pub listener: LufsListenerStatus,
    #[serde(default)]
    pub devices: Vec<LufsDeviceStatus>,
    #[serde(default)]
    pub strips: Vec<LufsStripStatus>,
    /// The LUFS history (#219).
    #[serde(default)]
    pub history: LufsHistoryStatus,
    /// The mics' input trims as the pages are told (#319).
    #[serde(default)]
    pub trims: Vec<TrimItem>,
}

/// `/api/status` `lufs.history` (#219): the points the last hour holds in
/// RAM, the minute lines a full queue dropped and the lines its day cap
/// left out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LufsHistoryStatus {
    #[serde(default)]
    pub points: usize,
    #[serde(default)]
    pub dropped: u64,
}

/// The UDP listener: its address (none: off or not bound), its bind error,
/// the datagrams taken, refused (by reason), dropped by a key's bound
/// and refused for a full key table, and its polls (#264).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LufsListenerStatus {
    #[serde(default)]
    pub addr: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub taken: u64,
    #[serde(default)]
    pub refused: std::collections::BTreeMap<String, u64>,
    #[serde(default)]
    pub dropped: u64,
    #[serde(default)]
    pub full: u64,
    /// The polls sent to the devices (#264: each a datagram to a polled
    /// device's port) and the ones the socket refused.
    #[serde(default)]
    pub polled: u64,
    #[serde(default)]
    pub poll_failed: u64,
    /// The ports polled now (one per polled device).
    #[serde(default)]
    pub polling: u64,
    /// The address the polls go out from (#264; none: not bound).
    #[serde(default)]
    pub poll_from: Option<String>,
    /// The start's sweep (#264): the meter's poll sent once to every port
    /// of the devices' range, and the sends the socket refused.
    #[serde(default)]
    pub swept: u64,
    #[serde(default)]
    pub sweep_failed: u64,
}

/// One device the hub hears (a key): its kind (`lufs`, `meter`), Max id,
/// version and parents, where it stands (`asking`, `matched`, `unmatched`,
/// `two`), the instance it matched, the age of its last datagram and its
/// last values (tenths).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LufsDeviceStatus {
    pub kind: String,
    pub device: i32,
    pub version: String,
    pub parents: Vec<String>,
    pub state: String,
    #[serde(default)]
    pub instance: Option<String>,
    pub age_ms: u64,
    pub first: i16,
    pub second: i16,
}

/// One loudness point: its strip (instance, target, label), the track name
/// the hub knows it by, how it shows now, its reading and its problem.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LufsStripStatus {
    pub instance: String,
    pub target: String,
    pub label: String,
    #[serde(default)]
    pub track: Option<String>,
    pub state: LufsState,
    #[serde(default)]
    pub tenths: Option<i16>,
    #[serde(default)]
    pub problem: Option<LufsProblem>,
}

#[cfg(test)]
mod tests;
