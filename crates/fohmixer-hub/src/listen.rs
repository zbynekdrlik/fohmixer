//! Listen (#210): a track's sound, before its fader, to the pages as Opus.
//!
//! The `FohMixer Listen` devices hold no clock (#264): the hub polls each
//! one it heard every 250 ms on the port it names (`listen/poll.rs`,
//! [`Listen::polls`]: the poll says whether it is the one on the track a
//! page listens to; a port of its own per device, since one UDP select
//! port reached only one device on the PC, #210), each answers with its
//! announce (`listen/udp.rs`), and the hub's frame polls
//! ([`Listen::frame_ports`], every 20 ms) have that device stream its
//! samples over TCP (`listen/stream.rs`: Jitter chunks, 20 ms frames, Opus)
//! and every listening socket (`listen/session.rs`, `/ws/audio`) gets the
//! packets from one `broadcast` channel. One track at a time for the pages,
//! the newest start wins (the main session's ruling on #210's review: a page
//! left open must never hold it): a start of another track takes it, a
//! `taken` record, and the pages listening to the old one are told `taken`
//! through the turn ([`Listen::turns`]) and stop; every packet carries the
//! turn it was sent in, so a page never hears another track's. Listeners
//! of the same track share it, and the last one leaving ends the stream.
//!
//! The recording of the band's mix (#320, `review.rs`) holds a slot of its
//! own beside the pages' (`listen/slots.rs`): its track, its turn, its packets
//! ([`Listen::start_review`]). A page's start, take or stop never touches it,
//! and it never takes the pages' track.
//!
//! A device is picked by its track's and Live set's NAMES (its announce's
//! parents), never by the instance: the set's name is read again at every
//! decision ([`SetNames`]), so a set loaded while a page listens follows;
//! a track renamed meanwhile is no longer found (accepted on the review).
//!
//! The lease also switches the track's `Listen` rack (#238, `listen/rack.rs`):
//! on at a new target (a take's new rack first), off when the last page of
//! the track leaves or a take moves the pages' track away, unless the other
//! slot holds the same rack ([`rack::kept_on`]), so an idle device costs
//! Live's audio thread nothing.
//!
//! A port two devices drew (#264, the design comment 7228766032: on the
//! FOH PC only the first binder hears it) is found in the hub's one
//! `poll_ports::PortTable` (shared with the LUFS devices' listener: the
//! kinds share the range) at [`Listen::heard`]; where a Listen device
//! hears, the next poll round sends the port one `/fohmixer/listen/move`
//! ([`Listen::take_moves`], at most once a port every `MOVE_EVERY_MS`);
//! a port moved for a Listen device is polled on for that window, so the
//! device that stays is learned again; `listen` records `shared_port`
//! (warn) and `moved`.
//!
//! This file is the shared state; its decisions are small pure functions
//! ([`choose`], [`start_of`], [`rack::start_switches`],
//! [`rack::leave_switch`], [`rack::kept_on`]) with their own tests.

pub mod poll;
pub mod rack;
pub mod session;
pub mod slots;
pub mod stream;
pub mod taps;
pub mod udp;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use bytes::Bytes;
use fohmixer_proto::listen::wire::{Announce, FORGET_MS};
use fohmixer_proto::listen::{ListenDeviceStatus, ListenStatus};
use serde_json::{Value, json};
use tokio::sync::{broadcast, mpsc, oneshot, watch};

pub use slots::{Packet, Packets, Raw, Slot, Start, Target, start_of};

use crate::events::EventLog;
use crate::poll_ports::{PortKey, PortTable};
use slots::State;

/// The packets the channel keeps for a slow socket (1.28 s).
pub const PACKETS: usize = 64;
/// The most devices kept at once (both Lives' listenable tracks fit many
/// times; a flood of ids is counted, never kept).
pub const MAX_DEVICES: usize = 256;

/// Whether a device's announce is kept: one already known always, a new one
/// while fewer than [`MAX_DEVICES`] are.
pub fn keeps(known: bool, devices: usize) -> bool {
    known || devices < MAX_DEVICES
}

/// A device that matches a listened track, or why none does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Device(i32),
    NoDevice,
    TwoDevices,
}

impl Choice {
    /// The status's words for no device.
    pub fn problem(self) -> Option<&'static str> {
        match self {
            Choice::Device(_) => None,
            Choice::NoDevice => Some("no device"),
            Choice::TwoDevices => Some("two devices"),
        }
    }
}

/// A device heard: its last announce and when.
#[derive(Debug, Clone)]
pub struct Heard {
    pub announce: Announce,
    pub at: Instant,
}

/// Whether a device heard at `at` still counts at `now`.
pub fn fresh(at: Instant, now: Instant) -> bool {
    now.saturating_duration_since(at) < Duration::from_millis(FORGET_MS)
}

/// The one fresh device on `track` of the Live set `set`.
pub fn choose(devices: &BTreeMap<i32, Heard>, set: &str, track: &str, now: Instant) -> Choice {
    let mut found = devices
        .values()
        .filter(|h| fresh(h.at, now) && h.announce.track_and_set() == Some((track, set)));
    match (found.next(), found.next()) {
        (Some(one), None) => Choice::Device(one.announce.device),
        (None, _) => Choice::NoDevice,
        (Some(_), Some(_)) => Choice::TwoDevices,
    }
}

/// The polls of `polls` (each device's port and select), one a port, on
/// when any device of the port is on; in port order.
pub fn one_poll_a_port(polls: impl IntoIterator<Item = (u16, bool)>) -> Vec<(u16, bool)> {
    let mut ports: BTreeMap<u16, bool> = BTreeMap::new();
    for (port, on) in polls {
        let told = ports.entry(port).or_insert(false);
        if on {
            *told = true;
        }
    }
    ports.into_iter().collect()
}

/// How many ports of `ports` (each fresh device's) two or more devices
/// name (#264): a device there hears the polls of another.
pub fn shared_ports(ports: impl IntoIterator<Item = u16>) -> u64 {
    let mut counts: BTreeMap<u16, u64> = BTreeMap::new();
    for port in ports {
        *counts.entry(port).or_insert(0) += 1;
    }
    let shared = counts.values().filter(|n| **n > 1).count();
    u64::try_from(shared).unwrap_or(u64::MAX)
}

/// The Live set's name of an instance as its script told it now; none while
/// it is unknown (the hub's is `crate::set_name_of`).
pub type SetNames = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// A [`SetNames`] that knows no set: the target keeps the name it started
/// with (the tests' and a hub without Live instances).
pub fn no_sets() -> SetNames {
    Arc::new(|_| None)
}

/// A device's fields in a record: its id, track and set (empty when it is
/// no longer kept).
fn device_fields(devices: &BTreeMap<i32, Heard>, device: i32) -> Value {
    let (track, set) = devices
        .get(&device)
        .and_then(|h| h.announce.track_and_set())
        .unwrap_or(("", ""));
    json!({"kind": "listen", "device": device, "track": track, "set": set})
}

/// A table key's fields: a Listen device's with its track and set, a LUFS
/// or meter key's own.
fn key_fields(devices: &BTreeMap<i32, Heard>, key: &PortKey) -> Value {
    match key {
        PortKey::Listen(device) => device_fields(devices, *device),
        PortKey::Lufs(_) => key.fields(),
    }
}

/// The `listen` record of a shared port's move (#264), before its send:
/// the device moved (it answers there) and the one that stays (a Listen,
/// LUFS or meter device). Warn class.
pub fn shared_fields(
    devices: &BTreeMap<i32, Heard>,
    share: &crate::poll_ports::Shared<PortKey>,
) -> Value {
    json!({
        "what": "shared_port",
        "port": share.port,
        "moved": key_fields(devices, &share.hearing),
        "stays": key_fields(devices, &share.deaf),
        "move": share.hearing.move_address(),
        "warn": true,
    })
}

/// The `listen` record of a device that names a new poll port (#264).
pub fn moved_fields(devices: &BTreeMap<i32, Heard>, device: i32, from: u16, to: u16) -> Value {
    let mut fields = device_fields(devices, device);
    fields["what"] = json!("moved");
    fields["from"] = json!(from);
    fields["to"] = json!(to);
    fields
}

/// The counts `/api/status` shows.
#[derive(Debug, Default)]
pub struct Counters {
    pub frames: AtomicU64,
    pub packets: AtomicU64,
    pub connections: AtomicUsize,
    /// The polls (#264): sent, frame polls sent, refused by the socket.
    polls: AtomicU64,
    frame_polls: AtomicU64,
    poll_failed: AtomicU64,
    /// The start sweep's polls: sent, refused.
    swept: AtomicU64,
    sweep_failed: AtomicU64,
    refused: Mutex<BTreeMap<String, u64>>,
    bound: Mutex<(Option<String>, Option<String>)>,
    poll_from: Mutex<Option<String>>,
}

impl Counters {
    /// A round's polls: `sent` went, `failed` the socket refused.
    pub fn polled(&self, sent: u64, failed: u64) {
        self.polls.fetch_add(sent, Ordering::Relaxed);
        self.poll_failed.fetch_add(failed, Ordering::Relaxed);
    }

    /// A frame round's polls.
    pub fn frame_polled(&self, sent: u64, failed: u64) {
        self.frame_polls.fetch_add(sent, Ordering::Relaxed);
        self.poll_failed.fetch_add(failed, Ordering::Relaxed);
    }

    /// The start sweep's polls.
    pub fn swept(&self, sent: u64, failed: u64) {
        self.swept.fetch_add(sent, Ordering::Relaxed);
        self.sweep_failed.fetch_add(failed, Ordering::Relaxed);
    }

    /// The address the polls go out from.
    pub fn set_poll_from(&self, addr: Option<String>) {
        *self
            .poll_from
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = addr;
    }

    /// One thing refused for `reason`.
    pub fn refuse(&self, reason: &str) {
        let mut refused = self.refused.lock().unwrap_or_else(PoisonError::into_inner);
        *refused.entry(reason.to_string()).or_insert(0) += 1;
    }

    /// The address bound, or why not.
    pub fn set_bound(&self, addr: Option<String>, error: Option<String>) {
        *self.bound.lock().unwrap_or_else(PoisonError::into_inner) = (addr, error);
    }

    fn refused(&self) -> BTreeMap<String, u64> {
        self.refused
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn bound(&self) -> (Option<String>, Option<String>) {
        self.bound
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// The `listen` record of a start that took the track from `from`'s
/// listeners, by the page `client` at `peer`.
pub fn taken_fields(from: &Target, to: &Target, client: u64, peer: &str) -> Value {
    let side = |t: &Target| json!({"instance": t.instance, "set": t.set, "track": t.track, "listeners": t.listeners});
    json!({"what": "taken", "from": side(from), "to": side(to), "client": client, "peer": peer})
}

/// The `listen` record of a target's start or end; the recording's says so
/// (`slot`, #320).
pub fn target_fields(what: &str, slot: Slot, target: &Target, turn: i32) -> Value {
    let mut fields = json!({
        "what": what,
        "instance": target.instance,
        "set": target.set,
        "track": target.track,
        "turn": turn,
    });
    match slot {
        Slot::Pages => {}
        Slot::Review => fields["slot"] = json!("review"),
        Slot::Voice(mic) => {
            fields["slot"] = json!("voice");
            fields["mic"] = json!(mic + 1);
        }
    }
    fields
}

/// Listen's shared state: the devices heard, each slot's target, the pages'
/// packets' channel and the counts.
pub struct Listen {
    state: Mutex<State>,
    pub counters: Counters,
    /// The pages' packets, each with the turn it was sent in.
    packets: broadcast::Sender<(i32, Bytes)>,
    /// The pages' turn now: a page whose turn is no longer it was taken.
    turns: watch::Sender<i32>,
    pub events: EventLog,
    sets: SetNames,
    /// The rack switches' queue (#238); none: nothing is switched (a hub
    /// whose Listen port could not be bound, the unit tests).
    racks: Option<rack::Racks>,
    /// The hub's one table of the devices' poll ports (#264).
    ports: Arc<PortTable>,
    /// What is listened to at a mixer that is no Live (#385).
    taps: Arc<taps::Taps>,
}

/// One socket's (or the recording's) hold on its slot's target of its turn:
/// dropped, it leaves (a lease of an older turn, its track taken, leaves
/// nothing).
pub struct Lease {
    listen: Arc<Listen>,
    slot: Slot,
    turn: i32,
    /// The outcome of the rack's switch-on this start made, while unread.
    rack: Option<oneshot::Receiver<rack::Outcome>>,
}

impl Lease {
    /// The turn it holds.
    pub fn turn(&self) -> i32 {
        self.turn
    }

    /// The outcome of the track's rack switched on by this start, to await;
    /// none when the start switched nothing (one more listener) or nothing
    /// is switched on this hub.
    pub fn take_rack(&mut self) -> Option<oneshot::Receiver<rack::Outcome>> {
        self.rack.take()
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        self.listen.leave(self.slot, self.turn);
    }
}

impl Listen {
    pub fn new(events: EventLog, sets: SetNames) -> Arc<Self> {
        Self::with_racks(events, sets, None)
    }

    /// Listen whose leases switch the tracks' racks through `racks`.
    pub fn with_racks(events: EventLog, sets: SetNames, racks: Option<rack::Racks>) -> Arc<Self> {
        Self::with_table(events, sets, racks, Arc::default(), taps::Taps::none())
    }

    /// Listen on the hub's one port table (#264: shared with the LUFS
    /// devices' listener).
    pub fn with_table(
        events: EventLog,
        sets: SetNames,
        racks: Option<rack::Racks>,
        ports: Arc<PortTable>,
        taps: Arc<taps::Taps>,
    ) -> Arc<Self> {
        let (packets, _) = broadcast::channel(PACKETS);
        Arc::new(Self {
            state: Mutex::new(State::default()),
            counters: Counters::default(),
            packets,
            turns: watch::Sender::new(0),
            events,
            sets,
            racks,
            ports,
            taps,
        })
    }

    /// Queues `switches` in their order (under the state's lock, so the
    /// queue holds them in the leases' order); with `wait`, the first one's
    /// outcome comes to the receiver. A mixer has no racks: whoever goes on
    /// to a strip of one waits for none.
    fn switch(
        &self,
        mut switches: Vec<rack::Switch>,
        wait: bool,
    ) -> Option<oneshot::Receiver<rack::Outcome>> {
        let racks = self.racks.as_ref()?;
        let has_rack = |switch: &rack::Switch| !self.taps.has(&switch.instance);
        let wait = wait && switches.first().is_some_and(has_rack);
        switches.retain(has_rack);
        let mut first = None;
        for (i, switch) in switches.into_iter().enumerate() {
            let done = (wait && i == 0).then(|| {
                let (done, outcome) = oneshot::channel();
                first = Some(outcome);
                done
            });
            // The queue's task ends only with the hub.
            let _ = racks.send(rack::Job::Switch(switch, done));
        }
        first
    }

    /// Waits until the racks are switched as the leases before it asked.
    pub async fn racks_switched(&self) {
        let Some(racks) = &self.racks else {
            return;
        };
        let (told, reached) = oneshot::channel();
        // A queue that is gone has nothing left to switch.
        if racks.send(rack::Job::Reached(told)).is_ok() {
            let _ = reached.await;
        }
    }

    /// The Live set's name of `instance` now ([`SetNames`]).
    pub fn set_name(&self, instance: &str) -> Option<String> {
        (self.sets)(instance)
    }

    /// The state, each target's set name read again ([`SetNames`]; kept
    /// while the instance's set is unknown).
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        for t in state.targets_mut() {
            if let Some(set) = (self.sets)(&t.instance) {
                t.set = set;
            }
        }
        state
    }

    /// A page (`client` at `peer`) starts listening to `track` of
    /// `instance` (its Live set `set`): one more listener of the same
    /// track, or the track from now on, taken from its listeners.
    pub fn start(
        self: &Arc<Self>,
        instance: &str,
        set: &str,
        track: &str,
        client: u64,
        peer: &str,
    ) -> Lease {
        let mut state = self.state();
        self.start_in(&mut state, Slot::Pages, (instance, set, track), |from, to| {
            tracing::info!(from = ?from.track, to = ?to.track, listeners = from.listeners, client, peer = ?peer, "listen: a start took the track");
            self.events
                .record("listen", taken_fields(from, to, client, peer));
        })
    }

    /// The recording starts listening to `track` of `instance` (#320): its
    /// packets go to `to`, whatever the pages listen to.
    pub fn start_review(
        self: &Arc<Self>,
        instance: &str,
        set: &str,
        track: &str,
        to: Packets,
    ) -> Lease {
        let mut state = self.state();
        state.review_to = Some(to);
        self.start_in(&mut state, Slot::Review, (instance, set, track), |_, _| {})
    }

    /// The recording of the voices starts listening to `track` of `instance`
    /// for the microphone `mic`, below [`slots::MICS`] (#360): its samples go
    /// to `to` as they come.
    pub fn start_voice(
        self: &Arc<Self>,
        mic: usize,
        instance: &str,
        set: &str,
        track: &str,
        to: Raw,
    ) -> Lease {
        let mut state = self.state();
        state.voice_to[mic] = Some(to);
        self.start_in(
            &mut state,
            Slot::Voice(mic),
            (instance, set, track),
            |_, _| {},
        )
    }

    /// A start in `slot`; `taken` hears the target it took the slot from.
    fn start_in(
        self: &Arc<Self>,
        state: &mut State,
        slot: Slot,
        (instance, set, track): (&str, &str, &str),
        taken: impl FnOnce(&Target, &Target),
    ) -> Lease {
        let to = Target {
            instance: instance.to_string(),
            set: set.to_string(),
            track: track.to_string(),
            listeners: 1,
        };
        let from = state.held(slot).target.as_ref();
        let start = start_of(from, instance, set, track);
        let switches = rack::start_switches(start, from, &to);
        let rack = self.switch(rack::kept_on(switches, state.others(slot)), true);
        let held = state.held_mut(slot);
        match start {
            Start::Join => {
                if let Some(t) = held.target.as_mut() {
                    t.listeners += 1;
                }
            }
            start => {
                held.turn = held.turn.wrapping_add(1);
                if let (Start::Take, Some(from)) = (start, held.target.take()) {
                    taken(&from, &to);
                }
                tracing::info!(slot = ?slot, instance = ?instance, set = ?set, track = ?track, turn = held.turn, "listen: started");
                self.events
                    .record("listen", target_fields("start", slot, &to, held.turn));
                held.target = Some(to);
                if slot == Slot::Pages {
                    self.turns.send_replace(held.turn);
                }
            }
        }
        let turn = held.turn;
        self.taps.want(state.tapped(&self.taps));
        Lease {
            listen: Arc::clone(self),
            slot,
            turn,
            rack,
        }
    }

    /// The pages' turn now, to watch: a page holding an older one was taken.
    pub fn turns(&self) -> watch::Receiver<i32> {
        self.turns.subscribe()
    }

    fn leave(&self, slot: Slot, turn: i32) {
        let mut state = self.state();
        let held = state.held_mut(slot);
        if held.turn != turn {
            return;
        }
        let Some(target) = held.target.as_mut() else {
            return;
        };
        target.listeners = target.listeners.saturating_sub(1);
        if target.listeners > 0 {
            return;
        }
        if let Some(target) = held.target.take() {
            let off = rack::leave_switch(&target).into_iter().collect();
            self.switch(rack::kept_on(off, state.others(slot)), false);
            tracing::info!(slot = ?slot, instance = ?target.instance, track = ?target.track, turn, "listen: stopped");
            self.events
                .record("listen", target_fields("stop", slot, &target, turn));
        }
        match slot {
            Slot::Pages => {}
            Slot::Review => state.review_to = None,
            Slot::Voice(mic) => state.voice_to[mic] = None,
        }
        self.taps.want(state.tapped(&self.taps));
    }

    /// The turn in which its slot listens to this strip; none when it does
    /// not any more.
    fn turn_of(&self, tapped: &taps::Tapped) -> Option<i32> {
        let state = self.state();
        let held = state.held(tapped.slot);
        let target = held.target.as_ref()?;
        let is_it = target.instance == tapped.instance && target.track == tapped.strip;
        is_it.then_some(held.turn)
    }

    /// Where the sound of this microphone goes (#360).
    fn voice_to(&self, mic: usize) -> Option<Raw> {
        self.state().voice_to[mic].clone()
    }

    /// An announce heard at `now`; devices unheard for [`FORGET_MS`] go,
    /// and a new one past [`MAX_DEVICES`] is counted (`devices`), not kept.
    pub fn heard(&self, announce: Announce, now: Instant) {
        let mut state = self.state();
        state.devices.retain(|_, h| fresh(h.at, now));
        let known = state.devices.contains_key(&announce.device);
        if !keeps(known, state.devices.len()) {
            self.counters.refuse("devices");
            return;
        }
        let (device, port) = (announce.device, announce.port);
        state.devices.insert(device, Heard { announce, at: now });
        if let Some(from) = self.ports.heard(PortKey::Listen(device), port, now) {
            tracing::info!(
                device,
                from,
                to = port,
                "listen: a device names a new poll port"
            );
            let fields = moved_fields(&state.devices, device, from, port);
            self.events.record("listen", fields);
        }
    }

    /// The shared ports where a Listen device hears, to move now (#264),
    /// each with its record's fields.
    pub fn take_moves(&self) -> Vec<(u16, Value)> {
        let state = self.state();
        self.ports
            .take(|key| !key.is_lufs())
            .iter()
            .map(|share| (share.port, shared_fields(&state.devices, share)))
            .collect()
    }

    /// Whether `device`'s stream is one listened to at `now`, by the pages
    /// or by a recording.
    pub fn accepts(&self, device: i32, now: Instant) -> bool {
        self.state().chosen(now).contains(&device)
    }

    /// The polls due at `now` (#264): each fresh device's port once, in
    /// port order, with its select ([`Listen::accepts`]: on for each
    /// slot's one device only). A port two devices name (they drew one,
    /// and Max cannot report a failed bind) gets one poll, on when either
    /// is chosen ([`one_poll_a_port`]).
    pub fn polls(&self, now: Instant) -> Vec<(u16, bool)> {
        let state = self.state();
        let chosen = state.chosen(now);
        // A port moved within its window is polled on, off (#264): the
        // device that stays there hears once the other left.
        let moved = self.ports.due(now, |key| !key.is_lufs());
        one_poll_a_port(
            state
                .devices
                .values()
                .filter(|h| fresh(h.at, now))
                .map(|h| (h.announce.port, chosen.contains(&h.announce.device)))
                .chain(moved.into_iter().map(|port| (port, false))),
        )
    }

    /// The ports of the devices selected at `now`, which the frame polls
    /// drive (#264; the pages' and the recording's, #320), each once; none
    /// while nobody listens or no one device is found.
    pub fn frame_ports(&self, now: Instant) -> BTreeSet<u16> {
        let state = self.state();
        state
            .chosen(now)
            .iter()
            .filter_map(|id| state.devices.get(id))
            .map(|h| h.announce.port)
            .collect()
    }

    /// Where the samples of `device` go at `now` as they come (#360), and
    /// whether anybody wants its packets.
    pub fn wants(&self, device: i32, now: Instant) -> (Option<Raw>, bool) {
        let state = self.state();
        let chose = |slot| state.device_of(slot, now) == Some(device);
        let mic = (0..slots::MICS).find(|mic| chose(Slot::Voice(*mic)));
        (
            mic.and_then(|mic| state.voice_to[mic].clone()),
            chose(Slot::Pages) || chose(Slot::Review),
        )
    }

    /// The packets of a matrix of `device` that came at `now`, to each slot that
    /// chose it: to every listening socket with the turn they are sent in,
    /// and to the recording together.
    pub fn send_packets(&self, device: i32, packets: Vec<Packet>, now: Instant) {
        self.hand_out(packets, now, |state, slot| {
            state.device_of(slot, now) == Some(device)
        });
    }

    /// The packets of sound that came at `now`, to the pages and the
    /// recording where the slot is `to`. That and the turn are of one moment:
    /// what was taken meanwhile gets nothing of the track before.
    fn hand_out(&self, packets: Vec<Packet>, now: Instant, to: impl Fn(&State, Slot) -> bool) {
        let count = u64::try_from(packets.len()).unwrap_or(u64::MAX);
        self.counters.packets.fetch_add(count, Ordering::Relaxed);
        let (turn, review) = {
            let state = self.state();
            (
                to(&state, Slot::Pages).then_some(state.pages.turn),
                state.review_to.clone().filter(|_| to(&state, Slot::Review)),
            )
        };
        if let Some(turn) = turn {
            for packet in &packets {
                // No socket listening: nobody keeps it.
                let _ = self.packets.send((turn, packet.bytes.clone()));
            }
        }
        if let Some(to) = review {
            to(now, packets);
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<(i32, Bytes)> {
        self.packets.subscribe()
    }

    /// `/api/status` `listen` at `now`.
    pub fn status(&self, now: Instant) -> ListenStatus {
        let state = self.state();
        let devices = state
            .devices
            .values()
            .filter(|h| fresh(h.at, now))
            .map(|h| {
                let (track, set) = h.announce.track_and_set().unwrap_or(("", ""));
                ListenDeviceStatus {
                    device: h.announce.device,
                    version: h.announce.version.clone(),
                    track: track.to_string(),
                    set: set.to_string(),
                    sample_rate: h.announce.sample_rate,
                    sending: h.announce.sending,
                    port: h.announce.port,
                    age_ms: u64::try_from(now.saturating_duration_since(h.at).as_millis())
                        .unwrap_or(u64::MAX),
                }
            })
            .collect();
        let (addr, error) = self.counters.bound();
        ListenStatus {
            addr,
            error,
            devices,
            target: state.target_status(Slot::Pages, &self.taps, now),
            review: state.target_status(Slot::Review, &self.taps, now),
            connections: self.counters.connections.load(Ordering::Relaxed),
            frames: self.counters.frames.load(Ordering::Relaxed),
            packets: self.counters.packets.load(Ordering::Relaxed),
            polls: self.counters.polls.load(Ordering::Relaxed),
            frame_polls: self.counters.frame_polls.load(Ordering::Relaxed),
            poll_failed: self.counters.poll_failed.load(Ordering::Relaxed),
            swept: self.counters.swept.load(Ordering::Relaxed),
            sweep_failed: self.counters.sweep_failed.load(Ordering::Relaxed),
            poll_from: self
                .counters
                .poll_from
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone(),
            shared_ports: shared_ports(
                state
                    .devices
                    .values()
                    .filter(|h| fresh(h.at, now))
                    .map(|h| h.announce.port),
            ),
            refused: self.counters.refused(),
        }
    }
}

/// Binds `127.0.0.1:<port>` for both: TCP first (a port 0 picks a free
/// one), then UDP on the same number.
pub fn bind(port: u16) -> std::io::Result<(std::net::TcpListener, std::net::UdpSocket)> {
    bind_with(port, || std::net::TcpListener::bind(udp::bind_addr(port)))
}

/// The picks a port 0 pair takes before it gives up (#256).
pub const PAIR_TRIES: usize = 16;

/// [`bind`] with the TCP listener from `next_tcp` (#256): a fixed port is
/// one pick; a port 0 takes up to [`PAIR_TRIES`] picks, since a free TCP
/// number is not a free UDP number (Windows hands out both from one
/// sequence, and its excluded ranges differ per protocol), and keeps the
/// first whose UDP socket binds; else the last error.
pub fn bind_with(
    port: u16,
    mut next_tcp: impl FnMut() -> std::io::Result<std::net::TcpListener>,
) -> std::io::Result<(std::net::TcpListener, std::net::UdpSocket)> {
    let tries = if port == 0 { PAIR_TRIES } else { 1 };
    let mut last = None;
    for pick in 1..=tries {
        let tcp = next_tcp()?;
        let bound = tcp.local_addr()?.port();
        match std::net::UdpSocket::bind(udp::bind_addr(bound)) {
            Ok(udp) => return Ok((tcp, udp)),
            Err(e) => {
                tracing::debug!(port = bound, pick, error = %e, "listen: the UDP number of this TCP port cannot be bound");
                last = Some(e);
            }
        }
    }
    Err(last.unwrap_or_else(|| std::io::Error::other("listen: no port pair tried")))
}

/// Starts Listen (inside a tokio runtime): its state and tasks, the rack
/// switches' (through `lom`, #238) and the polls' (#264, with the start
/// sweep over `cfg.sweep`) among them. A port that cannot be bound is one
/// `listen` record with its error and an error line, shown in
/// `/api/status`; the hub runs on, every page told `no_source`, and no rack
/// is switched.
pub fn spawn(
    cfg: &crate::config::ListenCfg,
    events: EventLog,
    sets: SetNames,
    lom: rack::Lom,
) -> (Arc<Listen>, Vec<tokio::task::JoinHandle<()>>) {
    spawn_with(cfg, events, sets, lom, Arc::default(), taps::Taps::new([]))
}

/// [`spawn`] on the hub's one port table (#264: shared with the LUFS
/// devices' listener), with what is listened to at the mixers that are no
/// Live (#385): that needs no port, so it goes also where none could be bound.
pub fn spawn_with(
    cfg: &crate::config::ListenCfg,
    events: EventLog,
    sets: SetNames,
    lom: rack::Lom,
    ports: Arc<PortTable>,
    (taps, came): (Arc<taps::Taps>, mpsc::Receiver<taps::Came>),
) -> (Arc<Listen>, Vec<tokio::task::JoinHandle<()>>) {
    let port = cfg.port;
    let wanted = udp::bind_addr(port).to_string();
    // Every socket before any task: a failed bind leaves no task behind.
    let bound = bind(port).and_then(|(tcp, socket)| Ok((tcp, socket, poll::socket()?)));
    let started = bound.and_then(|(tcp, socket, poller)| {
        let addr = tcp.local_addr()?.to_string();
        let (racks, jobs) = mpsc::unbounded_channel();
        let listen = Listen::with_table(
            events.clone(),
            Arc::clone(&sets),
            Some(racks),
            Arc::clone(&ports),
            Arc::clone(&taps),
        );
        let tasks = vec![
            stream::spawn(tcp, Arc::clone(&listen))?,
            udp::spawn(socket, Arc::clone(&listen))?,
            poll::spawn(poller, Arc::clone(&listen), cfg.sweep.clone()),
            tokio::spawn(rack::run(jobs, lom, events.clone())),
        ];
        Ok((listen, addr, tasks))
    });
    let (listen, mut tasks) = match started {
        Ok((listen, addr, tasks)) => {
            tracing::info!(addr = %addr, "listen: listening for the Listen devices");
            events.record("listen", udp::listen_fields(&addr, None));
            listen.counters.set_bound(Some(addr), None);
            (listen, tasks)
        }
        Err(e) => {
            let error = e.to_string();
            tracing::error!(addr = %wanted, error = %error, "listen: cannot listen for the Listen devices; the hub runs on without Listen");
            events.record("listen", udp::listen_fields(&wanted, Some(&error)));
            let listen = Listen::with_table(events, sets, None, ports, taps);
            listen.counters.set_bound(None, Some(error));
            (listen, Vec::new())
        }
    };
    if !listen.taps.is_empty() {
        tasks.push(tokio::spawn(taps::run(Arc::clone(&listen), came)));
    }
    (listen, tasks)
}

#[cfg(test)]
mod tests;
