//! The browser side of the store: the socket, the timers and the signals
//! that carry out the decisions of `Conn` (`conn.rs`), `net`, the intent
//! store (`intent.rs`), the dropout watch (`behave::link`), the flight
//! recorder (`diag::trace`) and the pure store types. Everything here is web
//! glue (web_sys, JS closures, Leptos signals and timers), driven by the E2E
//! suite in Chromium and WebKit. The writes' glue is `live/writes.rs`, the
//! link's (the dropout watch's tick, the counter, the recorder's uploads)
//! `live/link.rs`, the Pro-Q 4 screen's (#71 PR E: its messages and the
//! binary frames) `live/eq.rs`, the page's idle state's (#51: hidden or shown,
//! the `idle` message) `live/idle.rs`.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Duration;

use fohmixer_proto::claps::ClapsState;
use fohmixer_proto::client::{
    CLOSE_RELOAD, ClientMsg, DeckKey, LiveCommand, POLICY_META, ServerMsg, ValueItem,
};
use fohmixer_proto::eq::EqLock;
use fohmixer_proto::happening::HappeningKind;
use fohmixer_proto::layout::Layout;
use fohmixer_proto::lock::LockView;
use fohmixer_proto::review::hall::HallState;
use fohmixer_proto::trim::TrimDays;
use fohmixer_proto::voice::VoiceState;
use leptos::prelude::*;
use serde_json::{Value, json};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

use super::conn::{self, Conn, Tick};
use super::deck::{DeckInfo, DeckWaiting};
use super::eq::inputs::Inputs;
use super::eq::{EqListView, EqView};
use super::intent::Intents;
use super::places::{self, Places};
use super::{
    HubAutotune, HubColors, HubDfb, HubLufs, HubMuteAlarms, HubMuteGuards, HubRec, HubReverb,
    HubScenes, HubSectors, HubTrims, HubValues, InstanceView, ResultFn, SceneNews, Slot,
    next_range,
};
use crate::auth::Session;
use crate::behave::ableset::AbleSetInfo;
use crate::behave::idle::IdleWatch;
use crate::behave::iem::IemInfo;
use crate::behave::link::{Counter, DropoutWatch};
use crate::behave::live_down::{LiveWord, rejudges};
use crate::behave::presenter::PresenterInfo;
use crate::binding::SubSpec;
use crate::diag::trace::fingers::EqUndos;
use crate::diag::{self, trace};
use crate::dom;
use crate::net::{self, Decision, LayoutFetch};

mod claps;
mod colors;
mod deck;
mod eq;
mod hall;
mod idle;
mod link;
mod live_down;
mod lufs_history;
mod mute_alarms;
mod mute_guards;
mod presenter;
mod review;
mod scenes;
mod sectors;
mod trims;
mod writes;

pub use eq::FrameSink;

/// A parameter's range (`min`, `max`) as Live reports it.
type Range = ArcRwSignal<Option<(f64, f64)>>;

/// What hears why a control's write failed.
type FailFn = Box<dyn FnOnce(String)>;

/// The open socket and the handlers it calls (kept alive with it).
struct Socket {
    ws: web_sys::WebSocket,
    _on_message: Closure<dyn FnMut(web_sys::MessageEvent)>,
    _on_close: Closure<dyn FnMut(web_sys::CloseEvent)>,
}

impl Socket {
    /// Whether the socket takes messages (not connecting, not closing).
    fn open(&self) -> bool {
        self.ws.ready_state() == web_sys::WebSocket::OPEN
    }

    /// The bytes sent on the socket that have not left it yet.
    fn buffered(&self) -> u32 {
        self.ws.buffered_amount()
    }

    /// Detaches the handlers and closes the socket.
    fn close(self) {
        self.ws.set_onmessage(None);
        self.ws.set_onclose(None);
        let _ = self.ws.close();
    }
}

struct Inner {
    conn: Conn,
    /// The instances back before the page shows their layout (#329).
    places: Places,
    slots: HashMap<String, ArcRwSignal<Slot>>,
    ranges: HashMap<(String, String), Range>,
    socket: Option<Socket>,
    pending: HashMap<String, ResultFn>,
    /// The controls' writes waiting for their ack, with what hears each
    /// one's failure (#43).
    intents: Intents<FailFn>,
    /// The link's dropouts (#43).
    watch: DropoutWatch,
    /// The Stream Deck's presses waiting for their ack (#52).
    deck: DeckWaiting<FailFn>,
    /// The Stream Deck tab is open (#52): told again after each hello.
    deck_viewing: bool,
    /// Presenter's stage switches waiting for their answer (#90): the
    /// deck's waiting presses' kind, numbered on their own.
    presenter: DeckWaiting<FailFn>,
    /// Where the open Pro-Q 4 editor's frames go (#71 PR E): the screen's
    /// painter while it is mounted.
    eq_frames: Option<FrameSink>,
    /// The page's inputs of its open editor (#71 PR J): numbered, timed,
    /// and what the picture drawn last shows.
    eq_inputs: Inputs,
    /// The bar's undos waiting for the hub's answer (#71 PR P2b).
    eq_undos: EqUndos,
    /// The page's idle state (#51).
    idle: IdleWatch,
    /// The `visibilitychange` listener (#51), removed when the store stops.
    on_visibility: Option<Closure<dyn FnMut()>>,
    /// The window's capture-phase `pointerdown` listener (#51: a touch wakes
    /// the page), removed when the store stops.
    on_touch: Option<Closure<dyn FnMut()>>,
}

impl Inner {
    /// Every field spelled out (no struct-update base: see
    /// `.claude/rules/hub-rust.md`).
    fn new() -> Self {
        Self {
            conn: Conn::default(),
            places: Places::default(),
            slots: HashMap::new(),
            ranges: HashMap::new(),
            socket: None,
            pending: HashMap::new(),
            intents: Intents::default(),
            watch: DropoutWatch::default(),
            deck: DeckWaiting::default(),
            deck_viewing: false,
            presenter: DeckWaiting::default(),
            eq_frames: None,
            eq_inputs: Inputs::default(),
            eq_undos: EqUndos::default(),
            idle: IdleWatch::new(dom::epoch_now()),
            on_visibility: None,
            on_touch: None,
        }
    }

    /// The next ping at `now` (page clock) and `epoch` (the clock it
    /// carries), told to the dropout watch: the watchdog's, and a wake's
    /// (#51).
    fn ping(&mut self, now: f64, epoch: f64) -> ClientMsg {
        let ping = self.conn.ping(now, epoch);
        if let ClientMsg::Ping { n, .. } = &ping {
            self.watch.ping(*n, epoch);
        }
        ping
    }
}

/// The surface's hub connection (a context; `Copy`).
#[derive(Clone, Copy)]
pub struct LiveStore {
    inner: StoredValue<Inner, LocalStorage>,
    /// The app's session: `Out` shows the login.
    pub(crate) session: RwSignal<Session>,
    /// The served layout.
    pub layout: RwSignal<Option<Arc<Layout>>>,
    /// Why there is no layout (the hub's words), while there is none.
    pub layout_note: RwSignal<Option<String>>,
    /// The instances, by name.
    pub instances: RwSignal<BTreeMap<String, InstanceView>>,
    /// Each Live's word (#178, `behave::live_down`): not running, no set or
    /// on; none for an instance while the page has no hub connection.
    pub live: RwSignal<BTreeMap<String, LiveWord>>,
    /// The hub values (STAGE AUT), as the hub last sent them: kept through
    /// an outage, stale until the next connection sends them (#104 M4).
    pub hub: RwSignal<HubValues>,
    /// REVERB (#130): the hub's last state, kept through a reconnect,
    /// stale until the hub's next (`HubReverb`).
    pub reverb: RwSignal<HubReverb>,
    /// AUTOTUNE (#104): the hub's last state, kept through a reconnect,
    /// stale until the hub's next (`HubAutotune`).
    pub autotune: RwSignal<HubAutotune>,
    /// The recording watch (#172): the hub's last state, kept through a
    /// reconnect, stale until the hub's next.
    pub rec: RwSignal<HubRec>,
    /// Claps from the surface (#220): the hub's last state and the page
    /// time (epoch ms) it came at; none before a hub told one.
    pub claps: RwSignal<Option<(ClapsState, f64)>>,
    /// The fader sectors (#148): the hub's last document,
    /// kept through a reconnect, stale until the hub's next (`HubSectors`).
    pub sectors: RwSignal<HubSectors>,
    /// The strips' colours (#164): the hub's last document, kept through a
    /// reconnect, stale until the hub's next (`HubColors`).
    pub colors: RwSignal<HubColors>,
    /// The faders marked for the mute alarm (#188): the hub's last
    /// document, kept through a reconnect, stale until the hub's next
    /// (`HubMuteAlarms`).
    pub mute_alarms: RwSignal<HubMuteAlarms>,
    /// The faders whose mute the tablet guards (#203): the hub's last
    /// document, kept through a reconnect, stale until the hub's next
    /// (`HubMuteGuards`).
    pub mute_guards: RwSignal<HubMuteGuards>,
    /// The scene rules (#207): none from a hub without an automation token
    /// (no SCENES section); kept through a reconnect, stale until the
    /// hub's next.
    pub scenes: RwSignal<HubScenes>,
    /// The last scene the hub told (#207): the column foot's line, the
    /// detail's marked row.
    pub scene: RwSignal<Option<SceneNews>>,
    /// What goes on in the hall and since when (the hub's UTC ms; #334,
    /// `ServerMsg::Happening`): the foot's second line. None: the hub does
    /// not say.
    pub happening: RwSignal<Option<(HappeningKind, i64)>>,
    /// Who works in the Ableton sets (#346, `ServerMsg::Lock`): the key
    /// LOCK. None: the hub keeps no locks.
    pub lock: RwSignal<Option<LockView>>,
    /// How the recording of the voices stands (#360,
    /// `ServerMsg::Voice`), and when that came (page clock): the key REC
    /// VOICE. None: the hub records none.
    pub voice: RwSignal<Option<(VoiceState, f64)>>,
    /// A recording in the hall, as the hub last said on this socket (#344):
    /// the foot's line and the review's PA key. None: it has not said, or
    /// the hub plays none there at all.
    pub hall: RwSignal<Option<HallState>>,
    /// How many scenes that moved a fader came while this page was open
    /// (#207): each one flashes the mixer's edge once.
    pub scene_flashes: RwSignal<u64>,
    /// The loudness points' readings (#151): forgotten at a close, every
    /// point sent again at the next attach.
    pub lufs: RwSignal<HubLufs>,
    /// The mics' trims and running verdicts (#319): forgotten at a close,
    /// the whole list sent again at the next attach.
    pub trims: RwSignal<HubTrims>,
    /// What dfb's modules do (#364): forgotten at a close, all of them sent
    /// again at the next attach.
    pub dfb: RwSignal<HubDfb>,
    /// The kept services and trim changes (#319) as last read: the next
    /// card shows them at once.
    pub trim_days: RwSignal<TrimDays>,
    /// The hub socket is up and said hello.
    pub connected: RwSignal<bool>,
    /// How many subscriptions the pages on screen hold.
    pub subscribed: RwSignal<usize>,
    /// The dropout counter on the surface (#43, §4.4).
    pub dropouts: RwSignal<Counter>,
    /// The page is idle (#51): `data-idle` on the surface, nothing visible.
    pub idle: RwSignal<bool>,
    /// The Stream Deck (#52): none from a hub without one (no tab).
    pub deck: RwSignal<Option<DeckInfo>>,
    /// Its keys as Companion drew them (only while this page views the tab).
    pub deck_keys: RwSignal<BTreeMap<u32, DeckKey>>,
    /// AbleSet's page behind the hub (#90): none from a hub without one (no
    /// tab); kept through a reconnect until the hub's next `ableset`.
    pub ableset: RwSignal<Option<AbleSetInfo>>,
    /// iemmixer's page (#166): none from a hub without one (no tab); kept
    /// through a reconnect until the hub's next `iem`.
    pub iem: RwSignal<Option<IemInfo>>,
    /// Presenter's stage (#90): none from a hub without `[presenter]` (no
    /// tab); kept through a reconnect until the hub's next `presenter`.
    pub presenter: RwSignal<Option<PresenterInfo>>,
    /// The latest list of a strip's Pro-Q 4 instances (#71 PR E).
    pub eq_list: RwSignal<Option<EqListView>>,
    /// The held Pro-Q 4 editors, as the hub last said.
    pub eq_locks: RwSignal<Vec<EqLock>>,
    /// This page's Pro-Q 4 editor.
    pub eq: RwSignal<Option<EqView>>,
    /// The hub's last answer to an undo of this page's open editor (#71 PR
    /// P2b): its number and result (none since the screen opened).
    pub eq_undone: RwSignal<Option<(u32, String)>>,
    /// The login's role as the hub's last hello named it (#184): none
    /// before a hello (and from an older hub).
    pub role: RwSignal<Option<fohmixer_proto::roles::Role>>,
    /// The hub keeps recordings this login may look over (#320): the REVIEW
    /// tab, kept through a reconnect until the hub's next hello.
    pub review: RwSignal<bool>,
}

impl LiveStore {
    /// A store of the app's `session`.
    pub fn new(session: RwSignal<Session>) -> Self {
        Self {
            inner: StoredValue::new_local(Inner::new()),
            session,
            layout: RwSignal::new(None),
            layout_note: RwSignal::new(None),
            instances: RwSignal::new(BTreeMap::new()),
            live: RwSignal::new(BTreeMap::new()),
            hub: RwSignal::new(HubValues::default()),
            reverb: RwSignal::new(HubReverb::default()),
            autotune: RwSignal::new(HubAutotune::default()),
            rec: RwSignal::new(HubRec::default()),
            claps: RwSignal::new(None),
            sectors: RwSignal::new(HubSectors::default()),
            colors: RwSignal::new(HubColors::default()),
            mute_alarms: RwSignal::new(HubMuteAlarms::default()),
            mute_guards: RwSignal::new(HubMuteGuards::default()),
            scenes: RwSignal::new(HubScenes::default()),
            scene: RwSignal::new(None),
            happening: RwSignal::new(None),
            lock: RwSignal::new(None),
            voice: RwSignal::new(None),
            hall: RwSignal::new(None),
            scene_flashes: RwSignal::new(0),
            lufs: RwSignal::new(HubLufs::default()),
            trims: RwSignal::new(HubTrims::default()),
            dfb: RwSignal::new(HubDfb::default()),
            trim_days: RwSignal::new(TrimDays::default()),
            connected: RwSignal::new(false),
            subscribed: RwSignal::new(0),
            dropouts: RwSignal::new(Counter::default()),
            idle: RwSignal::new(false),
            deck: RwSignal::new(None),
            deck_keys: RwSignal::new(BTreeMap::new()),
            ableset: RwSignal::new(None),
            iem: RwSignal::new(None),
            presenter: RwSignal::new(None),
            eq_list: RwSignal::new(None),
            eq_locks: RwSignal::new(Vec::new()),
            eq: RwSignal::new(None),
            eq_undone: RwSignal::new(None),
            role: RwSignal::new(None),
            review: RwSignal::new(false),
        }
    }

    /// Connects: fetches the layout (checking the login), then opens the
    /// socket; starts the dropout watch's own tick (`tick_link`), which runs
    /// until the store stops, and listens for the page hidden or shown and
    /// for its touches (#51, `listen_idle`).
    pub fn start(self) {
        self.listen_idle();
        self.connect();
        self.tick_link();
    }

    /// Ends the store (the surface unmounts): closes the socket, stops
    /// reconnecting, stops listening for the page hidden or shown and for
    /// its touches, and leaves no idle pace behind (#51, `end_idle`). The
    /// page may go on without a reload (#320): what it keeps for itself is
    /// left as after a close, for the next store.
    pub fn stop(self) {
        self.unlisten_idle();
        self.end_idle();
        let socket = self
            .inner
            .try_update_value(|i| {
                i.conn.stop();
                i.pending.clear();
                i.socket.take()
            })
            .flatten();
        if let Some(socket) = socket {
            socket.close();
        }
        let _ = diag::with_trace(trace::Recorder::requeue);
        diag::left();
        crate::usage::note_live(None);
    }

    fn stopped(self) -> bool {
        self.inner
            .try_with_value(|i| i.conn.stopped())
            .unwrap_or(true)
    }

    /// The login is over (logged out elsewhere, its PIN set again): back to
    /// the login page (once).
    fn logout(self) {
        dom::log("nobody is logged in here: back to the login");
        self.end_session();
    }

    /// LOG OUT (#184): the hub ends the login, then back to the login page.
    /// False when it did not: the device is still logged in and stays.
    pub async fn log_out(self) -> bool {
        let out = wstack_login::page::leave().await;
        dom::log(&format!("LOG OUT: {out}"));
        if out {
            self.end_session();
        }
        out
    }

    fn end_session(self) {
        self.stop();
        let _ = self.session.try_set(Session::Out);
    }

    fn connect(self) {
        leptos::task::spawn_local(async move {
            let answer = net::fetch_layout().await;
            if self.stopped() {
                return;
            }
            match answer {
                LayoutFetch::Layout(served) => {
                    self.show_layout(served.rev, served.layout);
                    self.open_socket();
                }
                LayoutFetch::Unauthorized => self.logout(),
                LayoutFetch::NoLayout(why) => {
                    dom::log(&format!("the hub serves no layout: {why}"));
                    let _ = self.layout_note.try_set(Some(why));
                    self.open_socket();
                }
                LayoutFetch::Failed(why) => {
                    dom::log(&format!("the hub did not answer: {why}"));
                    diag::record(&trace::sock(
                        dom::epoch_now(),
                        "fail",
                        None,
                        None,
                        Some(&why),
                    ));
                    self.retry();
                }
            }
        });
    }

    /// Tries to connect again after the reconnect delay.
    fn retry(self) {
        let Some(wait) = self.inner.try_update_value(|i| i.conn.retry_delay()) else {
            return;
        };
        set_timeout(
            move || {
                if !self.stopped() {
                    self.connect();
                }
            },
            Duration::from_millis(wait as u64),
        );
    }

    /// Shows a served layout. Only a different layout replaces the one on
    /// screen (`conn::replaces`): the controls under the engineer's fingers
    /// survive a reconnect (I4).
    fn show_layout(self, rev: u64, layout: Layout) {
        let first = self.inner.try_update_value(|i| {
            let first = !i.conn.placed();
            i.conn.showing(rev);
            first
        });
        if self.layout_note.try_with_untracked(Option::is_some) == Some(true) {
            let _ = self.layout_note.try_set(None);
        }
        let current = self.layout.try_get_untracked().flatten();
        let moved = conn::replaces(current.as_deref(), &layout);
        let named = |which: fn(&BTreeMap<String, InstanceView>) -> Vec<String>| {
            self.instances.try_with_untracked(which).unwrap_or_default()
        };
        if moved {
            // A write from before to an instance that is not back yet
            // carries a number that may be a neighbour's now (#329).
            for name in named(places::offline) {
                self.forget_writes(&name);
            }
            let _ = self.layout.try_set(Some(Arc::new(layout)));
        }
        self.send(&ClientMsg::Shows { rev });
        if first == Some(true) {
            // What an instance that is back already kept for want of a
            // layout.
            for name in named(places::online) {
                self.resend(&name);
            }
        }
        self.places_known(rev);
    }

    /// Layout `rev` is on screen: the instances that waited for it are back
    /// (#329), with what came for them meanwhile.
    fn places_known(self, rev: u64) {
        let known = self
            .inner
            .try_update_value(|i| i.places.known(rev))
            .unwrap_or_default();
        for back in known {
            self.take_instance(back.name.clone(), back.view.clone());
            for item in back.into_items() {
                self.apply(&item.sub, item.value, item.display, item.error);
            }
        }
    }

    fn open_socket(self) {
        let Some(window) = web_sys::window() else {
            return;
        };
        let location = window.location();
        let url = net::ws_url(
            &location.protocol().unwrap_or_default(),
            &location.host().unwrap_or_default(),
        );
        let ws = match web_sys::WebSocket::new(&url) {
            Ok(ws) => ws,
            Err(e) => {
                dom::error(&format!("cannot open the hub socket: {e:?}"));
                self.retry();
                return;
            }
        };
        // A Pro-Q 4 editor's frames come as binary messages (#71 PR E): an
        // ArrayBuffer, whose header the page reads at once.
        ws.set_binary_type(web_sys::BinaryType::Arraybuffer);
        let on_message = Closure::wrap(Box::new(move |event: web_sys::MessageEvent| {
            let data = event.data();
            match data.as_string() {
                Some(text) => self.on_text(&text),
                None => self.on_binary(&data),
            }
        }) as Box<dyn FnMut(web_sys::MessageEvent)>);
        let on_close = Closure::wrap(Box::new(move |event: web_sys::CloseEvent| {
            self.on_close(Some(event.code()));
        }) as Box<dyn FnMut(web_sys::CloseEvent)>);
        ws.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
        ws.set_onclose(Some(on_close.as_ref().unchecked_ref()));
        let socket = Socket {
            ws,
            _on_message: on_message,
            _on_close: on_close,
        };
        let now = dom::now();
        let Some((number, old)) = self
            .inner
            .try_update_value(|i| (i.conn.opened(now), i.socket.replace(socket)))
        else {
            return;
        };
        if let Some(old) = old {
            old.close();
        }
        diag::record(&trace::sock(
            dom::epoch_now(),
            "open",
            Some(number),
            None,
            None,
        ));
        self.watch(number);
    }

    /// The watchdog of socket `number` (`Conn::tick`): every `PING_MS`
    /// until that socket is gone. It tells the dropout watch of each ping.
    fn watch(self, number: u64) {
        set_timeout(
            move || {
                let Some((tick, ping, limit)) = self.inner.try_update_value(|i| {
                    let open = i.socket.as_ref().is_some_and(Socket::open);
                    let (now, epoch) = (dom::now(), dom::epoch_now());
                    i.conn.set_hidden(dom::hidden());
                    let tick = i.conn.tick(number, now, open);
                    let ping = (tick == Tick::Ping).then(|| i.ping(now, epoch));
                    (tick, ping, i.conn.limit())
                }) else {
                    return;
                };
                match tick {
                    Tick::Done => return,
                    Tick::Wait => {}
                    Tick::Ping => {
                        if let Some(ping) = &ping {
                            self.send(ping);
                        }
                    }
                    Tick::NoHello => {
                        let now = dom::wall_now();
                        if net::on_missing_hello(now, net::last_reload()) == Decision::Reload {
                            net::reload(now, "no hello from the hub");
                        } else {
                            self.drop_socket("no hello from the hub");
                        }
                        return;
                    }
                    Tick::Silent => {
                        let why = format!("the hub has been silent for {:.0} s", limit / 1000.0);
                        self.drop_socket(&why);
                        return;
                    }
                }
                self.watch(number);
            },
            Duration::from_millis(conn::PING_MS),
        );
    }

    /// Drops a socket that went silent (half-open): as if it had closed.
    fn drop_socket(self, why: &str) {
        dom::log(&format!("dropping the hub socket: {why}"));
        diag::record(&trace::sock(
            dom::epoch_now(),
            "drop",
            None,
            None,
            Some(why),
        ));
        let socket = self.inner.try_update_value(|i| i.socket.take()).flatten();
        if let Some(socket) = socket {
            socket.close();
        }
        self.on_close(None);
    }

    /// The socket closed (`code`) or was dropped (`None`).
    fn on_close(self, code: Option<u16>) {
        let now = dom::epoch_now();
        let Some((closed, pending)) = self.inner.try_update_value(|i| {
            i.socket = None;
            // A socket that said hello: a dropout until the next hello.
            i.watch.lost(now);
            i.places.closed();
            (i.conn.closed(), std::mem::take(&mut i.pending))
        }) else {
            return;
        };
        // The flight recorder's batches not proved go again after the next
        // hello (#43).
        diag::record(&trace::sock(now, "close", None, code, None));
        let _ = diag::with_trace(trace::Recorder::requeue);
        self.show_counter();
        if !closed.reconnect {
            // No hub any more: no word of any Live (#178).
            let _ = self.live.try_set(BTreeMap::new());
            return;
        }
        dom::log(&format!(
            "the hub socket closed (code {code:?}): reconnecting"
        ));
        if closed.lost {
            diag::disconnected();
        }
        // The usage log's live window is unknown until the next `rec` (#291).
        crate::usage::note_live(None);
        let _ = self.connected.try_set(false);
        let _ = self.hub.try_update(HubValues::closed);
        let _ = self.reverb.try_update(HubReverb::closed);
        let _ = self.autotune.try_update(HubAutotune::closed);
        let _ = self.rec.try_update(HubRec::closed);
        let _ = self.sectors.try_update(HubSectors::closed);
        let _ = self.colors.try_update(HubColors::closed);
        let _ = self.mute_alarms.try_update(HubMuteAlarms::closed);
        let _ = self.mute_guards.try_update(HubMuteGuards::closed);
        let _ = self.scenes.try_update(HubScenes::closed);
        let _ = self.lufs.try_update(HubLufs::closed);
        let _ = self.trims.try_update(HubTrims::closed);
        let _ = self.dfb.try_update(HubDfb::closed);
        let _ = self.hall.try_set(None);
        let _ = self.instances.try_update(|all| {
            for view in all.values_mut() {
                view.online = false;
                view.busy = false;
            }
        });
        self.deck_closed();
        self.presenter_closed();
        self.eq_socket_closed();
        // The controls keep Live's last values, stale, and take touches (L2).
        self.mark_stale();
        // No hub, no news of Live: no word (#178).
        self.judge_all();
        for done in pending.into_values() {
            done(Err(super::CONNECTION_CLOSED.to_string()));
        }
        if code == Some(CLOSE_RELOAD) {
            let now = dom::wall_now();
            if net::on_missing_hello(now, net::last_reload()) == Decision::Reload {
                net::reload(now, "the hub asked for a reload");
                return;
            }
        }
        self.retry();
    }

    /// Something came from the hub: the socket and the link live. Returns
    /// the page clock it came at (a pong's round trip is measured to it).
    fn heard(self) -> f64 {
        let (now, epoch) = (dom::now(), dom::epoch_now());
        let _ = self.inner.try_update_value(|i| {
            i.conn.heard(now);
            i.watch.heard(epoch);
        });
        self.collect_dropouts();
        self.show_counter();
        epoch
    }

    /// A binary message (a Pro-Q 4 frame, #71 PR E).
    fn on_binary(self, data: &wasm_bindgen::JsValue) {
        let _ = self.heard();
        self.on_frame(data);
    }

    fn on_text(self, text: &str) {
        let epoch = self.heard();
        let msg = match serde_json::from_str::<ServerMsg>(text) {
            Ok(msg) => msg,
            Err(e) => {
                dom::error(&format!("unreadable hub message: {e}"));
                return;
            }
        };
        match msg {
            ServerMsg::Hello {
                proto,
                build,
                min_client_proto,
                policy,
                role,
                review,
            } => {
                if self.review.try_get_untracked() != Some(review) {
                    let _ = self.review.try_set(review);
                }
                self.on_hello(proto, &build, min_client_proto, policy.as_deref(), role);
            }
            ServerMsg::Subbed {
                sub,
                value,
                display,
                error,
            } => {
                let item = ValueItem {
                    sub,
                    value,
                    display,
                    error,
                };
                if let Some(item) = self.placed(item)
                    && !self.apply(&item.sub, item.value, item.display, item.error)
                {
                    dom::log(&format!(
                        "a value for {}, no page wants it: dropped",
                        item.sub
                    ));
                }
            }
            ServerMsg::Values { items } => {
                // One line per message: leaving a page with meters drops
                // every meter value still on its way.
                let mut dropped = 0usize;
                let mut first = None;
                for item in items.into_iter().filter_map(|i| self.placed(i)) {
                    if !self.apply(&item.sub, item.value, item.display, item.error) {
                        dropped += 1;
                        first.get_or_insert(item.sub);
                    }
                }
                if let Some(first) = first {
                    dom::log(&format!(
                        "{dropped} values for keys no page wants dropped, e.g. {first}"
                    ));
                }
            }
            ServerMsg::Instance {
                name,
                online,
                busy,
                set_name,
                linked,
                script_missing,
                smixer,
                not_playing,
                layout,
            } => self.on_instance(
                name,
                layout,
                InstanceView {
                    online,
                    busy,
                    set_name,
                    linked,
                    script_missing,
                    smixer,
                    not_playing,
                },
            ),
            ServerMsg::Hub { key, value } => {
                let _ = self.hub.try_update(|hub| hub.put(key, value));
            }
            // REVERB (#130): the rail button and the faders' marks read it.
            ServerMsg::Reverb(state) => {
                let _ = self.reverb.try_update(|reverb| reverb.put(state));
            }
            // AUTOTUNE (#104): the rail button reads it.
            ServerMsg::Autotune(state) => {
                let _ = self.autotune.try_update(|autotune| autotune.put(state));
            }
            // The recording watch (#172): the ARM keys and the foot read it.
            ServerMsg::Rec(state) => {
                // The usage log's live window (#291).
                crate::usage::note_live(state.playing);
                let _ = self.rec.try_update(|rec| rec.put(state));
            }
            // Claps from the surface (#220): the Claps strip reads it.
            ServerMsg::Claps(state) => {
                let _ = self.claps.try_set(Some((state, epoch)));
            }
            ServerMsg::Layout { rev } => self.on_layout(rev),
            ServerMsg::Result { id, data } => self.finish(&id, Ok(data)),
            ServerMsg::Error {
                id: Some(id),
                message,
            } => self.finish(&id, Err(message)),
            ServerMsg::Error { id: None, message } => {
                dom::log(&format!("the hub refused a request: {message}"));
            }
            ServerMsg::Pong { n, t, .. } => {
                let rtt = self.inner.try_update_value(|i| {
                    let rtt = i.conn.pong(n, t, epoch);
                    i.watch.pong(n, rtt);
                    rtt
                });
                // One summary a second of the round trips (#43 PR D).
                if let Some(rtt) = rtt {
                    let _ = diag::with_trace(|r| r.pong(epoch, rtt));
                }
                // Everything sent before ping n reached the hub's event log.
                let _ = diag::with_trace(|r| r.proved(n));
            }
            ServerMsg::Ack { items } => self.on_ack(&items),
            // Live's health: the hub logs it (`link` records); the counter
            // measures the link only (§4.4), so a Live-side delay is not
            // counted.
            ServerMsg::Deck {
                online,
                columns,
                rows,
                title,
            } => self.on_deck(DeckInfo {
                online,
                columns,
                rows,
                title,
            }),
            ServerMsg::DeckKeys { items } => self.on_deck_keys(items),
            ServerMsg::DeckAck { seq, ok, error, .. } => self.on_deck_ack(seq, ok, error),
            ServerMsg::EqList {
                binding,
                items,
                error,
            } => self.on_eq_list(binding, items, error),
            ServerMsg::EqLocks { items } => self.on_eq_locks(items),
            ServerMsg::Eq {
                instance,
                path,
                state,
                session,
                width,
                height,
                reason,
                since,
            } => self.on_eq(EqView {
                instance,
                path,
                state,
                session,
                size: width.zip(height),
                reason,
                since,
            }),
            ServerMsg::Link { .. } => {}
            // The loudness points' readings (#151): each strip reads its own.
            ServerMsg::Lufs { items } => {
                let _ = self.lufs.try_update(|lufs| lufs.put(items));
            }
            // The mics' trims and running verdicts (#319).
            ServerMsg::Trims { items } => {
                if self.trims.try_update(|trims| trims.put(items)) == Some(true) {
                    self.read_trim_days();
                }
            }
            // What dfb's modules do (#364): each strip reads its own.
            ServerMsg::Dfb { items } => {
                let _ = self.dfb.try_update(|dfb| dfb.put(items));
            }
            // Pro-Q 4's own undo (#71 PR P2a): the answer to the bar's
            // ↶ UNDO (PR P2b).
            ServerMsg::EqUndo { session, n, result } => self.on_eq_undo(session, n, result),
            // AbleSet's page behind the hub (#90): its tab.
            ServerMsg::Ableset {
                title,
                name,
                parent,
                online,
                lan_port,
                lan,
            } => {
                let _ = self.ableset.try_set(Some(AbleSetInfo {
                    title,
                    name,
                    parent,
                    online,
                    lan_port,
                    lan,
                }));
            }
            // iemmixer's page (#166): its tab. A mounted frame reads it no
            // more: this news never reloads it.
            ServerMsg::Iem { url, title } => {
                let _ = self.iem.try_set(Some(IemInfo { title, url }));
            }
            // Presenter's stage (#90): its tab and its keys.
            ServerMsg::Presenter {
                online,
                layouts,
                current,
            } => self.on_presenter(online, layouts, current),
            ServerMsg::PresenterAck {
                seq,
                code,
                ok,
                error,
            } => self.on_presenter_ack(seq, &code, ok, error),
            // The fader sectors (#148): the sectors page, the LAYOUTS block,
            // and the detail's ticks read them.
            ServerMsg::Sectors { doc } => {
                let _ = self.sectors.try_update(|sectors| sectors.put(doc));
            }
            // The strips' colours (#164): every strip's edge, the detail's
            // chip and its COLOR read them.
            ServerMsg::Colors { doc } => {
                let _ = self.colors.try_update(|colors| colors.put(doc));
            }
            // The mute alarm's marks (#188): every strip's alarm and the
            // detail's MUTE ALARM read them.
            ServerMsg::MuteAlarms { doc } => {
                let _ = self.mute_alarms.try_update(|alarms| alarms.put(doc));
            }
            // The mute guard's marks (#203): every strip's mute and the
            // detail's MUTE GUARD read them.
            ServerMsg::MuteGuards { doc } => {
                let _ = self.mute_guards.try_update(|guards| guards.put(doc));
            }
            // The scene rules (#207): the detail's SCENES reads them.
            ServerMsg::Scenes { doc } => self.on_scenes(doc),
            // A scene (#207): the foot's line, and a flash of the edge when
            // it came just now and moved a fader.
            ServerMsg::Scene {
                name,
                at_ms,
                moved,
                live,
            } => self.on_scene(name, at_ms, moved, live),
            // What goes on in the hall (#334): the foot's line.
            ServerMsg::Happening { kind, since_ms } => {
                let _ = self.happening.try_set(Some((kind, since_ms)));
            }
            // Who works in the Ableton sets (#346): the key LOCK.
            ServerMsg::Lock(view) => {
                let _ = self.lock.try_set(Some(view));
            }
            // The recording of the voices (#360): REC VOICE.
            ServerMsg::Voice(state) => self.voice_told(state),
            // A recording in the hall (#344): the review's PA key and the
            // foot's line.
            ServerMsg::Hall(state) => {
                let _ = self.hall.try_set(Some(state));
            }
            // A newer hub's message (#90 B3): ignored, never an error.
            ServerMsg::Unknown => dom::log("a hub message this page does not know: ignored"),
        }
    }

    /// How the recording of the voices stands (#360), as the hub
    /// says it now.
    pub fn voice_told(self, state: VoiceState) {
        let _ = self.voice.try_set(Some((state, dom::now())));
    }

    fn on_hello(
        self,
        proto: u32,
        build: &str,
        min_client_proto: u32,
        policy: Option<&str>,
        role: Option<fohmixer_proto::roles::Role>,
    ) {
        let now = dom::wall_now();
        // The page policy this page loaded with (#90): the hub wrote its
        // revision into the page.
        let loaded = dom::meta_content(POLICY_META);
        if net::on_hello(
            proto,
            min_client_proto,
            build,
            policy,
            loaded.as_deref(),
            now,
            net::last_reload(),
        ) == Decision::Reload
        {
            let page = fohmixer_proto::VERSION;
            let (policy, loaded) = (policy.unwrap_or("-"), loaded.as_deref().unwrap_or("-"));
            net::reload(
                now,
                &format!(
                    "hub {build} (this page {page}) serves UI protocol {min_client_proto}..={proto}, page policy {policy} (this page {loaded})"
                ),
            );
            return;
        }
        if self.role.try_get_untracked() != Some(role) {
            let _ = self.role.try_set(role);
        }
        let epoch = dom::epoch_now();
        let Some(hello) = self.inner.try_update_value(|i| {
            i.watch.hello(epoch);
            i.conn.hello(dom::now())
        }) else {
            return;
        };
        dom::log(&format!("connected to hub {build}"));
        // The last scene comes again with the attach (#207): a hub that
        // restarted has none, so the foot's line goes.
        let _ = self.scene.try_set(None);
        // So does what goes on (#334).
        let _ = self.happening.try_set(None);
        // And the key LOCK, when the hub keeps no locks any more (#346).
        let _ = self.lock.try_set(None);
        // And REC VOICE, when it records no voice any more (#360).
        let _ = self.voice.try_set(None);
        let _ = self.connected.try_set(true);
        diag::connected();
        self.forget_unwanted();
        // The flight recorder's backlog goes at the next tick, oldest first,
        // after the subscriptions and the writes this hello sets off (#43,
        // §5.2).
        diag::record(&trace::sock(epoch, "hello", None, None, None));
        let _ = diag::with_trace(trace::Recorder::soon);
        self.collect_dropouts();
        self.show_counter();
        self.send(&ClientMsg::Shows { rev: 0 });
        for spec in &hello.specs {
            self.send_sub(spec);
        }
        self.deck_hello();
        self.idle_hello();
    }

    /// An instance's new state from the hub, its places in layout `layout`:
    /// one that is back waits until the page shows that layout (#329).
    fn on_instance(self, name: String, layout: Option<u64>, view: InstanceView) {
        let old = self
            .instances
            .try_with_untracked(|all| all.get(&name).cloned())
            .flatten();
        let back = conn::back_online(old.as_ref(), &view);
        let waits = self.inner.try_update_value(|i| {
            let missing = layout.filter(|rev| back && i.conn.behind(*rev));
            i.places.waits(&name, &view, missing)
        });
        if waits != Some(true) {
            self.take_instance(name, view);
        }
    }

    /// A value from the hub, none when its instance waits for its layout.
    fn placed(self, item: ValueItem) -> Option<ValueItem> {
        if self.inner.try_with_value(|i| i.places.any()) != Some(true) {
            return Some(item);
        }
        let instance = self.instance_of(&item.sub);
        self.inner
            .try_update_value(|i| i.places.keep(instance.as_deref(), item))
            .flatten()
    }

    /// An instance's new state: its slots wait while it is offline; its
    /// parameter ranges are read again when it is back, idle again or on
    /// another set.
    fn take_instance(self, name: String, view: InstanceView) {
        let old = self
            .instances
            .try_with_untracked(|all| all.get(&name).cloned())
            .flatten();
        let change = conn::instance_change(old.as_ref(), &view);
        let back = conn::back_online(old.as_ref(), &view);
        if conn::other_mixer(old.as_ref(), &view) {
            self.keep_back(&name);
        }
        if change.pending {
            self.mark_pending(Some(name.as_str()));
        }
        let _ = self.instances.try_update(|all| {
            all.insert(name.clone(), view);
        });
        if change.ranges {
            self.fetch_ranges(Some(name.as_str()));
        }
        if back {
            self.resend(&name);
        }
        self.judge(&name);
    }

    fn on_layout(self, rev: u64) {
        if let Some(socket) = self.inner.try_with_value(|i| i.conn.socket()) {
            self.read_layout(socket, rev);
        }
    }

    /// Reads layout `rev`, heard of on socket `socket`, until the screen
    /// shows it (or a newer one) or that socket is gone.
    fn read_layout(self, socket: u64, rev: u64) {
        if self.inner.try_with_value(|i| i.conn.lacks(socket, rev)) != Some(true) {
            return;
        }
        set_timeout(
            move || self.read_layout(socket, rev),
            Duration::from_millis(places::LAYOUT_RETRY_MS),
        );
        leptos::task::spawn_local(async move {
            match net::fetch_layout().await {
                LayoutFetch::Layout(served) => {
                    let takes = |i: &Inner| i.conn.takes(socket, served.rev);
                    if self.inner.try_with_value(takes) == Some(true) {
                        dom::log(&format!("layout revision {}", served.rev));
                        self.show_layout(served.rev, served.layout);
                    }
                }
                LayoutFetch::Unauthorized => self.logout(),
                LayoutFetch::NoLayout(why) | LayoutFetch::Failed(why) => {
                    dom::log(&format!("cannot load layout revision {rev}: {why}"));
                }
            }
        });
    }

    /// A subscription's new state from the hub; false when no page wants its
    /// key: the hub sent it before it read the page's unsub, and nothing
    /// keeps that slot current any more, so it is not kept (#43, I8).
    fn apply(
        self,
        key: &str,
        value: Option<Value>,
        display: Option<String>,
        error: Option<String>,
    ) -> bool {
        if !self
            .inner
            .try_with_value(|i| i.conn.wants(key))
            .unwrap_or(false)
        {
            return false;
        }
        let Some(slot) = Slot::from_item(value, display, error, dom::now()) else {
            return true;
        };
        if let Some(value) = slot.value() {
            self.live_value(key, value);
        }
        let signal = self
            .inner
            .try_with_value(|i| i.slots.get(key).cloned())
            .flatten();
        let Some(signal) = signal else {
            return true;
        };
        // An error of a Live with no set or not running arrives quiet (#178), and a slot
        // that changes class may judge its Live again; a value of an
        // unchanged class (a meter's) asks nothing of either.
        let before = signal.try_with_untracked(Slot::class);
        let after = slot.class();
        if !slot.is_error() && before == Some(after) {
            let _ = signal.try_set(slot);
            return true;
        }
        let instance = self.instance_of(key);
        let word = instance.as_deref().and_then(|i| self.word_of(i));
        let _ = signal.try_set(slot.quieted(word.is_some_and(LiveWord::quiets)));
        if rejudges(word, before, after)
            && let Some(instance) = instance
        {
            self.judge(&instance);
        }
        true
    }

    /// Every wanted slot (of one instance) back to `Pending` (I8).
    fn mark_pending(self, instance: Option<&str>) {
        for signal in self.slots_of(instance) {
            let _ = signal.try_set(Slot::Pending);
        }
    }

    /// The wanted slots (of one instance).
    fn slots_of(self, instance: Option<&str>) -> Vec<ArcRwSignal<Slot>> {
        self.inner
            .try_with_value(|i| {
                i.conn
                    .keys_of(instance)
                    .iter()
                    .filter_map(|k| i.slots.get(k).cloned())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Every wanted slot keeps its value, marked stale (#43, §4.2): the hub
    /// connection was lost, not Live.
    fn mark_stale(self) {
        let signals: Vec<ArcRwSignal<Slot>> = self
            .inner
            .try_with_value(|i| {
                i.conn
                    .keys_of(None)
                    .iter()
                    .filter_map(|k| i.slots.get(k).cloned())
                    .collect()
            })
            .unwrap_or_default();
        for signal in signals {
            let _ = signal.try_update(|slot| {
                *slot = std::mem::replace(slot, Slot::Pending).into_stale();
            });
        }
    }

    fn send(self, msg: &ClientMsg) -> bool {
        let Ok(text) = serde_json::to_string(msg) else {
            return false;
        };
        self.send_text(&text)
    }

    /// Sends a message's text, only on a socket that said hello and is open:
    /// one the hub is closing would log "already in CLOSING or CLOSED state".
    fn send_text(self, text: &str) -> bool {
        self.inner
            .try_with_value(|i| match &i.socket {
                Some(socket) if i.conn.ready() && socket.open() => {
                    socket.ws.send_with_str(text).is_ok()
                }
                _ => false,
            })
            .unwrap_or(false)
    }

    fn send_sub(self, spec: &SubSpec) {
        self.send(&ClientMsg::Sub {
            instance: spec.instance.clone(),
            target: spec.target.clone(),
            prop: spec.prop.clone(),
            display: spec.display,
        });
    }

    /// The slot of a subscription (created `Pending`); the signal lives as
    /// long as the caller's owner, the slot as long as the store.
    pub fn slot(self, spec: &SubSpec) -> RwSignal<Slot> {
        RwSignal::from(self.slot_signal(&spec.key()))
    }

    fn slot_signal(self, key: &str) -> ArcRwSignal<Slot> {
        self.inner
            .try_update_value(|i| {
                i.slots
                    .entry(key.to_string())
                    .or_insert_with(|| ArcRwSignal::new(Slot::Pending))
                    .clone()
            })
            .unwrap_or_else(|| ArcRwSignal::new(Slot::Pending))
    }

    /// Subscribes the pages on screen: the difference to the last set.
    pub fn set_wanted(self, specs: Vec<SubSpec>) {
        let Some((change, ready, count)) = self.inner.try_update_value(|i| {
            let (change, ready) = i.conn.want(specs);
            (change, ready, i.conn.wanted_len())
        }) else {
            return;
        };
        let _ = self.subscribed.try_set(count);
        for key in &change.removed {
            if ready {
                self.send(&ClientMsg::Unsub { sub: key.clone() });
            }
        }
        // Slot::rewanted: Pending while the hub is connected, a known value
        // kept stale during an outage (#43, L2).
        for spec in &change.added {
            let _ = self
                .slot_signal(&spec.key())
                .try_update(|slot| *slot = std::mem::replace(slot, Slot::Pending).rewanted(ready));
            if ready {
                self.send_sub(spec);
            }
        }
        for key in &change.removed {
            let _ = self
                .slot_signal(key)
                .try_update(|slot| *slot = std::mem::replace(slot, Slot::Pending).rewanted(ready));
        }
        // Another page's bindings: each Live judged on them (#178).
        self.judge_all();
    }

    /// The hub is connected again: a slot no page wants now (left during the
    /// outage, kept stale then) has nothing to keep it current, so it waits
    /// for a fresh value when it is wanted again (`Conn::wants`, #43).
    fn forget_unwanted(self) {
        let signals: Vec<ArcRwSignal<Slot>> = self
            .inner
            .try_with_value(|i| {
                i.slots
                    .iter()
                    .filter(|(key, _)| !i.conn.wants(key))
                    .map(|(_, slot)| slot.clone())
                    .collect()
            })
            .unwrap_or_default();
        for signal in signals {
            let _ = signal.try_set(Slot::Pending);
        }
    }

    /// Sends a command batch; `done` gets the result slots (or why none).
    pub fn cmd(self, instance: &str, commands: Vec<LiveCommand>, done: Option<ResultFn>) {
        let Some(id) = self.inner.try_update_value(|i| i.conn.next_id()) else {
            return;
        };
        let sent = self.send(&ClientMsg::Cmd {
            id: id.clone(),
            instance: instance.to_string(),
            commands,
        });
        match (sent, done) {
            (true, Some(done)) => {
                let _ = self.inner.try_update_value(|i| i.pending.insert(id, done));
            }
            (false, Some(done)) => done(Err(super::NOT_CONNECTED.to_string())),
            (_, None) => {}
        }
    }

    fn finish(self, id: &str, outcome: Result<Vec<Value>, String>) {
        let done = self
            .inner
            .try_update_value(|i| i.pending.remove(id))
            .flatten();
        if let Some(done) = done {
            done(outcome);
        }
    }

    /// Sets a hub value (STAGE AUT).
    pub fn set_hub(self, key: &str, value: Value) {
        self.send(&ClientMsg::SetHub {
            key: key.to_string(),
            value,
        });
    }

    /// A parameter's range (`min`, `max`), read from Live when first asked,
    /// and when its instance comes back or loads another set.
    pub fn range(self, instance: &str, target: &str) -> RwSignal<Option<(f64, f64)>> {
        let key = (instance.to_string(), target.to_string());
        let Some((signal, fresh)) = self.inner.try_update_value(|i| {
            let fresh = !i.ranges.contains_key(&key);
            let signal = i
                .ranges
                .entry(key)
                .or_insert_with(|| ArcRwSignal::new(None))
                .clone();
            (signal, fresh)
        }) else {
            return RwSignal::new(None);
        };
        if fresh {
            self.fetch_range(instance, target, signal.clone());
        }
        RwSignal::from(signal)
    }

    /// Reads every known range again (of one instance, or all).
    fn fetch_ranges(self, instance: Option<&str>) {
        let all: Vec<((String, String), Range)> = self
            .inner
            .try_with_value(|i| {
                i.ranges
                    .iter()
                    .filter(|((name, _), _)| instance.is_none_or(|n| name == n))
                    .map(|(k, s)| (k.clone(), s.clone()))
                    .collect()
            })
            .unwrap_or_default();
        for ((instance, target), signal) in all {
            self.fetch_range(&instance, &target, signal);
        }
    }

    fn fetch_range(self, instance: &str, target: &str, signal: Range) {
        let get = |prop: &str| LiveCommand {
            target: Value::String(target.to_string()),
            name: "get_prop".to_string(),
            args: json!({ "prop": prop }),
        };
        self.cmd(
            instance,
            vec![get("min"), get("max")],
            Some(Box::new(move |outcome: Result<Vec<Value>, String>| {
                let _ = signal.try_update(|range| *range = next_range(*range, &outcome));
            })),
        );
    }
}
