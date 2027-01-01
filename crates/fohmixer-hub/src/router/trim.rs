//! The router's input trims (#319, the design on the ticket): the glue of
//! `rules/lufs/verdict.rs` (a mic's verdict over the day) and
//! `rules/lufs/known.rs` (each trim's value). A mic is a strip's input
//! point (`LufsPoint::mic`).
//!
//! - Its own subscriber [`TRIM_CLIENT`] (in the `Status` `own` lists)
//!   follows each mic track's `devices`, `current_monitoring_state`, input
//!   channel (its microphone, #374; never written) and mute (its device
//!   reads the microphone of a muted track too, which can be the one
//!   another singer has). The devices named `Trim IN…` are read once per list ([`trim_walk`]: `class_name` and
//!   `parameters`); a Utility's `Output` is then followed. A set that goes
//!   takes all of it along; it is found anew at the next connect. What
//!   failed is due again after [`RETRY_MS`] (`trim/tries.rs`).
//! - A followed value sits on an index path, which can come to name another
//!   object when a list changes; so while a mic's list or its walk is out
//!   ([`MicIo::settled`]), and from a change of the set's tracks until the
//!   layout follows it, nothing heard counts and nothing is written.
//! - Once a second ([`Router::trim_tick`], on the LUFS tick) each mic's
//!   reading as its strip shows it goes to the verdict when the second
//!   counts; what Live said of the trims is taken ([`Router::trim_take`]).
//! - **The one write**: a page's `set_trim`, checked, then the value set
//!   and read back in one call, through the parameter's own reference and
//!   never its path; the page hears `result` once Live says the
//!   value, else `error`. The verdict starts anew with it. A Live that does
//!   not answer in time does the write once it goes on: the value is on its
//!   way (`TrimIo::late`) and is the page's when Live says it.
//! - The pages get the whole list (`Trims`) at attach and at a second whose
//!   list differs from the last told. The kept lines go to the store at a
//!   change and every [`KEEP_MS`] while somebody sings.
//! - Every change and every moved verdict is one `trim` record.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use fohmixer_proto::client::{LufsItem, ServerMsg, ValueItem, hub_key};
use fohmixer_proto::layout::LufsPoint;
use fohmixer_proto::trim::{
    ChangeBy, TrimChange, TrimDevice, TrimItem, card_channel, offered, sum_of, tenths_of,
};
use serde_json::{Value, json};

use super::retries::{Due, RETRY_MS};
use super::{Router, RouterMsg, transport_heard};
use crate::day_files;
use crate::eq::walk::DEVICES;
use crate::live::subs::{Cached, ClientId};
use crate::outbox::Outbox;
use crate::rules::lufs::known::{Known, KnownTrims, TrimId};
use crate::rules::lufs::verdict::{Judge, Mic, Monitoring, counts, passes};
use crate::trims::{Job, KNOWN, TODAY, TrimStore};

#[path = "trim/tries.rs"]
mod tries;
#[path = "trim/wire.rs"]
mod wire;

use tries::Tries;
pub use wire::Found;
use wire::{Failed, db, monitoring_of, named, trim_walk, write_answer, write_commands};

/// The trims' own subscriber.
pub const TRIM_CLIENT: ClientId = ClientId::MAX - 10;
/// A trim turned in Live counts once it rested this long.
pub const REST_MS: i64 = 2000;
/// How often the running day is kept while it changes.
pub const KEEP_MS: i64 = 30_000;
const MONITORING: &str = "current_monitoring_state";
const INPUT: &str = "input_routing_channel";
const MUTE: &str = "mute";

/// The trims' own messages.
#[derive(Debug)]
pub enum TrimMsg {
    /// The followed value `key` of `instance`, or the walk of a device list
    /// it is, failed and is due again.
    Again { instance: String, key: String },
    /// The walk `walk` of a mic's trims ended.
    Found {
        walk: u64,
        outcome: Result<Vec<Found>, String>,
    },
    /// A page's `set_trim`.
    Set {
        client: ClientId,
        id: String,
        instance: String,
        target: String,
        device: String,
        tenths: i16,
    },
    /// Live's answer to a write.
    Written {
        write: Write,
        outcome: Result<i16, Failed>,
    },
}

/// A write on its way: who asked, which trim, and its value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Write {
    client: ClientId,
    id: String,
    instance: String,
    label: String,
    device: String,
    tenths: i16,
}

/// A trim: its Live set, its mic's label and its device.
type TrimKey = (String, String, String);

fn key_of(id: &TrimId<'_>) -> TrimKey {
    (id.instance.into(), id.label.into(), id.device.into())
}

/// What a subscription follows of the mic (its place in the layout's list).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Devices,
    Monitoring,
    Input,
    Mute,
    /// The gain of its trim with this place.
    Gain(usize),
}

/// One trim as followed.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Followed {
    found: Found,
    /// The value Live said last, and when; none until it does.
    heard: Option<(i16, i64)>,
    /// A page's write is on its way.
    writing: bool,
}

/// One mic.
#[derive(Debug)]
struct MicIo {
    point: LufsPoint,
    goal: i8,
    monitoring: Option<Monitoring>,
    /// Its microphone.
    input: Option<String>,
    mute: Option<bool>,
    /// The devices as last listed.
    list: Option<Value>,
    /// The walk of that list failed: it is listed and walked again.
    stale: bool,
    trims: Vec<Followed>,
    /// The walk of the list on its way.
    walk: Option<u64>,
}

impl MicIo {
    fn of(point: LufsPoint) -> Option<Self> {
        Some(Self {
            goal: point.spec.target.filter(|_| point.mic)?,
            point,
            monitoring: None,
            input: None,
            mute: None,
            list: None,
            stale: false,
            trims: Vec::new(),
            walk: None,
        })
    }

    /// Whether its trims are those of its track's devices as they are now
    /// (its track itself: [`Router::trim_settled`]).
    fn settled(&self) -> bool {
        !self.stale && self.walk.is_none()
    }

    /// The hub key of its device list.
    fn list_key(&self) -> String {
        hub_key(&self.point.instance, &self.point.target, DEVICES, false)
    }

    fn mic(&self) -> Mic<'_> {
        Mic {
            instance: &self.point.instance,
            target: &self.point.target,
            label: &self.point.label,
            goal: self.goal,
        }
    }

    fn id<'a>(&'a self, device: &'a str) -> TrimId<'a> {
        TrimId {
            instance: &self.point.instance,
            label: &self.point.label,
            device,
        }
    }

    /// What it follows now: target, prop, part.
    fn wanted(&self) -> Vec<(String, &'static str, Part)> {
        let track = &self.point.target;
        let mut wanted = vec![
            (track.clone(), DEVICES, Part::Devices),
            (track.clone(), MONITORING, Part::Monitoring),
            (track.clone(), INPUT, Part::Input),
            (track.clone(), MUTE, Part::Mute),
        ];
        for (i, trim) in self.trims.iter().enumerate() {
            wanted.push((trim.found.path.clone(), "value", Part::Gain(i)));
        }
        wanted
    }

    /// Everything Live said is void.
    fn forget(&mut self) {
        self.monitoring = None;
        self.input = None;
        self.mute = None;
        self.list = None;
        self.stale = false;
        self.trims.clear();
        self.walk = None;
    }
}

/// The router's trims.
#[derive(Debug, Default)]
pub(super) struct TrimIo {
    mics: Vec<MicIo>,
    /// Hub key → the mic (instance and target) and what it follows of it.
    subs: BTreeMap<String, ((String, String), Part)>,
    judge: Judge,
    known: KnownTrims,
    store: TrimStore,
    /// The trims heard since their set connected: their first value is what
    /// the set opened with, a later one is not.
    opened: BTreeSet<TrimKey>,
    /// The writes Live did not answer, with their values.
    late: BTreeMap<TrimKey, i16>,
    walks: u64,
    tries: Tries,
    /// The second last judged, and when the day was last kept.
    second: i64,
    kept_ms: i64,
    /// Something was counted since.
    unkept: bool,
    told: Vec<TrimItem>,
}

/// Whether a mic says something else than it was told as: a moved verdict
/// or hint.
fn moved(told: &[TrimItem], now: &TrimItem) -> bool {
    let before = told
        .iter()
        .find(|t| t.instance == now.instance && t.label == now.label);
    before.map_or((None, None), |t| (t.off, t.hint)) != (now.off, now.hint)
}

impl Router {
    /// What the hub kept of the trims, and where it goes on keeping.
    pub fn with_trims(mut self, store: TrimStore) -> Self {
        self.trim.judge = store.today();
        self.trim.known = store.known();
        self.trim.store = store;
        self
    }

    /// A new layout's mics: a mic that stays on its track keeps what it
    /// heard; the others' tracks are followed anew.
    pub(super) fn trim_layout(&mut self) {
        let points = self.lufs.points.clone();
        let mut before = std::mem::take(&mut self.trim.mics);
        for mut mic in points.into_iter().filter_map(MicIo::of) {
            let twice = self.trim.mics.iter().any(|m| {
                m.point.instance == mic.point.instance && m.point.label == mic.point.label
            });
            if twice {
                tracing::warn!(instance = %mic.point.instance, label = %mic.point.label, "input trims: two mics have one name; only the first is judged");
                continue;
            }
            if let Some(at) = before.iter().position(|m| {
                m.point.instance == mic.point.instance
                    && m.point.target == mic.point.target
                    && m.point.label == mic.point.label
            }) {
                let old = before.swap_remove(at);
                mic.monitoring = old.monitoring;
                mic.input = old.input;
                mic.mute = old.mute;
                mic.list = old.list;
                mic.stale = old.stale;
                mic.trims = old.trims;
                mic.walk = old.walk;
            }
            self.trim.mics.push(mic);
        }
        for old in before {
            let of = (old.point.instance, old.point.target);
            self.trim_unfollow_where(|mic, _| *mic == of);
        }
        self.trim.tries.anew(|_| true);
        // A list whose walk failed is listed again, a given-up one too.
        let stale: Vec<String> = self
            .trim
            .mics
            .iter()
            .filter(|m| m.stale)
            .map(MicIo::list_key)
            .collect();
        for key in stale {
            self.trim_unfollow(&key);
        }
        self.trim_follow();
        self.trim_tell();
    }

    pub(super) fn trim_connected(&mut self, instance: &str) {
        let of = format!("{instance}|");
        self.trim.tries.anew(|key| key.starts_with(&of));
        self.trim_follow();
    }

    /// The script of `instance` said its set goes.
    pub(super) fn trim_set_closed(&mut self, instance: &str) {
        if self.trim.known.closed(instance) {
            self.trim_keep_known();
        }
    }

    /// `instance` went: what it said is void.
    pub(super) fn trim_offline(&mut self, instance: &str) {
        self.trim.opened.retain(|(of, ..)| of != instance);
        for mic in &mut self.trim.mics {
            if mic.point.instance == instance {
                mic.forget();
            }
        }
        self.trim_unfollow_where(|(of, _), _| of == instance);
        self.trim_tell();
    }

    /// Ends every follow whose mic (Live set and target) and part `of`
    /// takes.
    fn trim_unfollow_where(&mut self, of: impl Fn(&(String, String), Part) -> bool) {
        let gone: Vec<String> = self
            .trim
            .subs
            .iter()
            .filter(|(_, (mic, part))| of(mic, *part))
            .map(|(key, _)| key.clone())
            .collect();
        for key in gone {
            self.trim_unfollow(&key);
        }
    }

    fn trim_unfollow(&mut self, key: &str) {
        self.trim.subs.remove(key);
        self.subs.unsubscribe(TRIM_CLIENT, key);
    }

    /// Makes the subscriptions what the connected sets' mics want.
    fn trim_follow(&mut self) {
        let mut wanted = BTreeMap::new();
        for mic in &self.trim.mics {
            let point = &mic.point;
            if !self.states.get(&point.instance).is_some_and(|s| s.online) {
                continue;
            }
            for (target, prop, part) in mic.wanted() {
                let key = hub_key(&point.instance, &target, prop, false);
                let of = (point.instance.clone(), point.target.clone());
                wanted.insert(key, (of, part, target, prop));
            }
        }
        let gone: Vec<String> = self
            .trim
            .subs
            .keys()
            .filter(|key| !wanted.contains_key(*key))
            .cloned()
            .collect();
        for key in gone {
            self.trim_unfollow(&key);
        }
        let mut heard = Vec::new();
        for (key, (of, part, target, prop)) in wanted {
            if self.trim.subs.contains_key(&key) || self.trim.tries.waits(&key) {
                continue;
            }
            match self
                .subs
                .subscribe(TRIM_CLIENT, &of.0, &target, prop, false)
            {
                Ok(reply) => {
                    self.trim.subs.insert(reply.key.clone(), (of, part));
                    match reply.cached {
                        Some(Cached::Value { value, .. }) => heard.push((reply.key, Ok(value))),
                        Some(Cached::Error(error)) => heard.push((reply.key, Err(error))),
                        None => {}
                    }
                }
                Err((key, error)) => {
                    tracing::warn!(key = %key, error = %error, "input trims: cannot follow a value");
                    self.trim_failed(&of.0, &key);
                }
            }
        }
        for (key, value) in heard {
            self.trim_value(&key, value);
        }
    }

    /// `key` of `instance` failed: it is due again after a while, within
    /// the connect-time bound. Whether it is.
    fn trim_failed(&mut self, instance: &str, key: &str) -> bool {
        let again = self.trim.tries.failed(key);
        if again {
            self.trim_later(instance.to_string(), key.to_string());
        } else {
            tracing::warn!(key = %key, "input trims: cannot be read until the next connect");
        }
        again
    }

    fn trim_later(&self, instance: String, key: String) {
        let tx = self.io.tx.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(RETRY_MS)).await;
            let _ = tx.send(RouterMsg::Trim(TrimMsg::Again { instance, key }));
        });
    }

    /// `key` is due again; while its Live is busy it waits on, uncounted.
    fn trim_due(&mut self, instance: String, key: String) {
        if self.retry_due(&instance) == Due::Wait {
            self.trim_later(instance, key);
            return;
        }
        self.trim.tries.due(&key);
        self.trim_follow();
    }

    /// The deliveries of one flush.
    pub(super) fn trim_delivery(&mut self, items: Vec<ValueItem>) {
        for item in items {
            if let Some(heard) = transport_heard(item.value, item.error) {
                self.trim_value(&item.sub, heard);
            }
        }
    }

    /// One followed value heard, or why it cannot be.
    fn trim_value(&mut self, key: &str, heard: Result<Value, String>) {
        let Some(((instance, target), part)) = self.trim.subs.get(key).cloned() else {
            return;
        };
        let value = match heard {
            Ok(value) => value,
            Err(error) => {
                tracing::warn!(key = %key, error = %error, "input trims: a followed value failed");
                self.trim_unfollow(key);
                self.trim_failed(&instance, key);
                return;
            }
        };
        let Some(at) = self
            .trim
            .mics
            .iter()
            .position(|m| m.point.instance == instance && m.point.target == target)
        else {
            return;
        };
        match part {
            Part::Monitoring => {
                self.trim.tries.well(key);
                self.trim.mics[at].monitoring = monitoring_of(&value);
            }
            Part::Input => {
                self.trim.tries.well(key);
                self.trim.mics[at].input = value.as_str().and_then(card_channel);
            }
            Part::Mute => {
                self.trim.tries.well(key);
                self.trim.mics[at].mute = value.as_bool();
            }
            Part::Devices => self.trim_devices(at, value),
            Part::Gain(place) => {
                self.trim.tries.well(key);
                let Some(gain) = value.as_f64().map(tenths_of) else {
                    return;
                };
                self.trim_gain(at, place, gain);
            }
        }
    }

    /// A mic's devices listed: its trims are found anew (an index path is
    /// bound to its object when it is followed, so all are followed anew).
    /// The same list again is walked only after its walk failed.
    fn trim_devices(&mut self, at: usize, list: Value) {
        let mic = &mut self.trim.mics[at];
        let same = mic.list.as_ref() == Some(&list);
        if same && !mic.stale {
            return;
        }
        let Some(live) = self.live.get(&mic.point.instance).cloned() else {
            return;
        };
        if !same {
            self.trim.tries.well(&mic.list_key());
        }
        let named = named(&list);
        mic.list = Some(list);
        mic.stale = false;
        self.trim.walks += 1;
        let walk = self.trim.walks;
        mic.walk = Some(walk);
        let tx = self.io.tx.clone();
        tokio::spawn(async move {
            let outcome = trim_walk(live, named).await;
            let _ = tx.send(RouterMsg::Trim(TrimMsg::Found { walk, outcome }));
        });
    }

    /// A walk's answer: void when the list changed since or the set went.
    fn trim_found(&mut self, walk: u64, outcome: Result<Vec<Found>, String>) {
        let Some(mic) = self.trim.mics.iter_mut().find(|m| m.walk == Some(walk)) else {
            return;
        };
        mic.walk = None;
        let label = mic.point.label.clone();
        match outcome {
            Ok(found) => {
                tracing::info!(label = %label, trims = found.len(), "input trims: a mic's trims are found");
                let of = (mic.point.instance.clone(), mic.point.target.clone());
                self.trim.tries.well(&mic.list_key());
                mic.trims = found
                    .into_iter()
                    .map(|found| Followed {
                        found,
                        heard: None,
                        writing: false,
                    })
                    .collect();
                self.trim_unfollow_where(|mic, part| *mic == of && matches!(part, Part::Gain(_)));
                self.trim_follow();
                self.trim_tell();
            }
            Err(why) => {
                tracing::warn!(label = %label, error = %why, "input trims: a mic's trims could not be read");
                mic.stale = true;
                let (instance, key) = (mic.point.instance.clone(), mic.list_key());
                // The next follow lists them again; given up, the list stays
                // followed: another one is walked.
                if self.trim_failed(&instance, &key) {
                    self.trim_unfollow(&key);
                }
            }
        }
    }

    /// A trim's gain as Live says it: the first one since it was found is
    /// taken at once, the others with the next second.
    fn trim_gain(&mut self, at: usize, place: usize, gain: i16) {
        let ms = crate::events::now_ms();
        let Some(followed) = self.trim.mics[at].trims.get_mut(place) else {
            return;
        };
        if followed.heard.replace((gain, ms)).is_none() {
            self.trim_take(ms);
            self.trim_tell();
        }
    }

    /// Whether `mic`'s trims are its own as they are now: its track's
    /// devices are read, and its track is where the layout has it (as REVERB
    /// asks before it writes a strip).
    fn trim_settled(&self, mic: &MicIo) -> bool {
        mic.settled() && self.reverb_settled(&mic.point.instance)
    }

    /// The trims' values go to the store.
    fn trim_keep_known(&self) {
        self.trim_file(KNOWN, &self.trim.known);
    }

    fn trim_file<T: serde::Serialize>(&self, name: &'static str, what: &T) {
        match serde_json::to_string(what) {
            Ok(text) => self.trim.store.write(Job::File { name, text }),
            Err(error) => {
                tracing::warn!(file = name, error = %error, "input trims: cannot be kept");
            }
        }
    }

    /// A trim changed: its record, its kept line, and the day kept with
    /// the part that ended.
    fn trim_changed(&mut self, change: TrimChange) {
        let by = match change.by {
            ChangeBy::Page => "page",
            ChangeBy::Live => "live",
            ChangeBy::Set => "set",
        };
        let fields = json!({"what": "changed", "instance": change.instance,
            "label": change.label, "device": change.device, "by": by,
            "old_db": db(change.old), "new_db": db(change.new)});
        tracing::info!(record = %fields, "input trims: a trim changed");
        self.io.events.record("trim", fields);
        self.trim.store.write(Job::Change(change));
        self.trim_keep(crate::events::now_ms());
    }

    /// Keeps the running day.
    fn trim_keep(&mut self, ms: i64) {
        self.trim.kept_ms = ms;
        self.trim.unkept = false;
        let Some(day) = day_files::parse_ymd(self.trim.judge.day()) else {
            return;
        };
        let lines = self.trim.judge.lines();
        if !lines.is_empty() {
            self.trim.store.write(Job::Lines { day, lines });
        }
        self.trim_file(TODAY, &self.trim.judge);
    }

    /// The LUFS tick: once a second the trims at rest are taken and each
    /// mic's second is judged; then the pages are told.
    pub(super) fn trim_tick(&mut self, ms: i64) {
        let second = ms.div_euclid(1000);
        if second == self.trim.second || self.trim.mics.is_empty() {
            return;
        }
        self.trim.second = second;
        self.trim_take(ms);
        let day = day_files::ymd(day_files::date_of(ms));
        let due = ms - self.trim.kept_ms >= KEEP_MS || self.trim.judge.day() != day;
        if self.trim.unkept && due {
            self.trim_keep(ms);
        }
        let readings = self.lufs.rule.items();
        self.trim_judge(ms, &day, &readings);
        self.trim_tell();
    }

    /// Takes what Live said of the trims by now: the value of a write it had
    /// not answered is the page's; the first one since the set connected is
    /// what the set opened with; any other was turned in Live, once it rests
    /// [`REST_MS`]. A set that closed meanwhile was saved or left, so its
    /// first value is the set's in any case.
    fn trim_take(&mut self, ms: i64) {
        let settled: Vec<bool> = self
            .trim
            .mics
            .iter()
            .map(|mic| self.trim_settled(mic))
            .collect();
        let trim = &mut self.trim;
        let before = trim.known.clone();
        let mut changes = Vec::new();
        for (mic, _) in trim
            .mics
            .iter()
            .zip(settled)
            .filter(|(_, settled)| *settled)
        {
            for followed in mic.trims.iter().filter(|f| !f.writing) {
                let Some((gain, at)) = followed.heard else {
                    continue;
                };
                let id = mic.id(&followed.found.name);
                let key = key_of(&id);
                let closed = trim.known.get(&id).is_some_and(|k| k.closed);
                let ours = trim.late.get(&key) == Some(&gain) && !closed;
                let first = trim.opened.insert(key.clone());
                if ours || first {
                    trim.late.remove(&key);
                }
                changes.extend(match (ours, first) {
                    (true, _) => trim.known.written(&id, gain, ms),
                    (false, true) => trim.known.opened(&id, gain, ms),
                    (false, false) if ms - at >= REST_MS => trim.known.turned(&id, gain, ms),
                    (false, false) => None,
                });
            }
        }
        if trim.known != before {
            self.trim_keep_known();
        }
        for change in changes {
            self.trim_changed(change);
        }
    }

    /// Tells the verdict's rule every mic's trim and microphone as known now.
    fn trim_sums(&self, judge: &mut Judge) {
        for io in &self.trim.mics {
            let sum = sum_of(self.trim_devices_of(io).iter().map(|d| d.tenths));
            judge.trim(&io.mic(), sum);
            judge.input(&io.mic(), io.input.as_deref());
        }
    }

    /// Each mic's second of `day` from the strips' `readings`.
    fn trim_judge(&mut self, ms: i64, day: &str, readings: &[LufsItem]) {
        let mut judge = std::mem::take(&mut self.trim.judge);
        judge.begin(day);
        self.trim_sums(&mut judge);
        let mut counted = false;
        for io in &self.trim.mics {
            let mic = io.mic();
            let point = (io.point.instance.clone(), io.point.target.clone());
            let arm = self.lufs.faders.get(&point).and_then(|f| f.arm);
            let reading = readings
                .iter()
                .find(|r| r.instance == point.0 && r.target == point.1)
                .and_then(|r| r.tenths);
            let plays = self.transport_now(mic.instance);
            if let Some(reading) = counts(plays, passes(io.monitoring, arm, io.mute), reading) {
                judge.second(&mic, ms, reading, self.history_song(mic.instance));
                counted = true;
            }
        }
        self.trim.judge = judge;
        self.trim.unkept |= counted;
    }

    /// What is known of `mic`'s trim: nothing until Live said its value and
    /// that was taken ([`Router::trim_take`]); before, the value known can be
    /// that of the set before.
    fn trim_known(&self, mic: &MicIo, followed: &Followed) -> Option<&Known> {
        followed.heard?;
        let id = mic.id(&followed.found.name);
        let known = self.trim.known.get(&id)?;
        self.trim.opened.contains(&key_of(&id)).then_some(known)
    }

    /// A mic's trims as the pages are told of them.
    fn trim_devices_of(&self, mic: &MicIo) -> Vec<TrimDevice> {
        mic.trims
            .iter()
            .map(|followed| {
                let known = self.trim_known(mic, followed);
                TrimDevice {
                    name: followed.found.name.clone(),
                    tenths: known.map(|k| k.tenths),
                    was: known.and_then(|k| k.was),
                    unsaved: known.and_then(|k| k.unsaved),
                }
            })
            .collect()
    }

    /// The mics as the pages are told of them now.
    fn trim_items(&self) -> Vec<TrimItem> {
        self.trim
            .mics
            .iter()
            .map(|mic| {
                let point = &mic.point;
                let verdict = self.trim.judge.verdict(&point.instance, &point.label);
                TrimItem {
                    instance: point.instance.clone(),
                    target: point.target.clone(),
                    label: point.label.clone(),
                    goal: mic.goal,
                    level: verdict.level,
                    off: verdict.off,
                    hint: verdict.hint,
                    minutes: verdict.secs / 60,
                    first: verdict.first,
                    trims: self.trim_devices_of(mic),
                    changed: self.trim_changed_at(mic),
                    input: mic.input.clone(),
                }
            })
            .collect()
    }

    /// When a trim of `mic` changed last.
    fn trim_changed_at(&self, mic: &MicIo) -> Option<i64> {
        let known = |t: &Followed| self.trim.known.get(&mic.id(&t.found.name))?.changed;
        mic.trims.iter().filter_map(known).max()
    }

    /// Tells every page the list when it differs from the one last told;
    /// a moved verdict is a record.
    fn trim_tell(&mut self) {
        let items = self.trim_items();
        if items == self.trim.told {
            return;
        }
        for item in items.iter().filter(|item| moved(&self.trim.told, item)) {
            let fields = json!({"what": "verdict", "instance": item.instance,
                "label": item.label, "level_lufs": item.level.map(db), "off_db": item.off,
                "hint": item.hint.is_some(), "minutes": item.minutes});
            tracing::info!(record = %fields, "input trims: a mic's verdict moved");
            self.io.events.record("trim", fields);
        }
        self.trim.told = items;
        for outbox in self.clients.values() {
            self.trim_send(outbox);
        }
    }

    /// The list to one page.
    fn trim_send(&self, outbox: &Outbox) {
        outbox.reply(ServerMsg::Trims {
            items: self.trim.told.clone(),
        });
    }

    /// A page's attach: the list, when there is a mic at all.
    pub(super) fn trim_attach(&self, outbox: &Outbox) {
        if !self.trim.told.is_empty() {
            self.trim_send(outbox);
        }
    }

    /// `/api/status` `lufs.trims`.
    pub(super) fn trim_status(&self) -> Vec<TrimItem> {
        self.trim_items()
    }

    /// One of the trims' own messages.
    pub(super) fn trim_msg(&mut self, msg: TrimMsg) {
        match msg {
            TrimMsg::Again { instance, key } => self.trim_due(instance, key),
            TrimMsg::Found { walk, outcome } => self.trim_found(walk, outcome),
            TrimMsg::Set {
                client,
                id,
                instance,
                target,
                device,
                tenths,
            } => {
                if let Err(why) =
                    self.trim_write(client, &id, (&instance, &target, &device), tenths)
                {
                    tracing::warn!(client, instance = %instance, target = %target, device = %device, tenths, error = %why, "input trims: a page's change is refused");
                    self.trim_answer(client, id, Err(why));
                }
            }
            TrimMsg::Written { write, outcome } => self.trim_written(write, outcome),
        }
    }

    fn trim_answer(&self, client: ClientId, id: String, outcome: Result<i16, String>) {
        let Some(outbox) = self.clients.get(&client) else {
            return;
        };
        outbox.reply(match outcome {
            Ok(tenths) => ServerMsg::Result {
                id,
                data: vec![json!(tenths)],
            },
            Err(message) => ServerMsg::Error {
                id: Some(id),
                message,
            },
        });
    }

    /// Writes a page's value; why it is refused before anything reaches
    /// Live.
    fn trim_write(
        &mut self,
        client: ClientId,
        id: &str,
        (instance, target, device): (&str, &str, &str),
        tenths: i16,
    ) -> Result<(), String> {
        if !offered(tenths) {
            return Err(format!("no trim to offer: {} dB", db(tenths)));
        }
        let at = self
            .trim
            .mics
            .iter()
            .position(|m| m.point.instance == instance && m.point.target == target)
            .ok_or("unknown mic")?;
        // The page's track number may be a neighbour's too (#329).
        if !self.trim_settled(&self.trim.mics[at]) || self.places.refuses(client, instance) {
            return Err("the track or its devices changed and are being read".to_string());
        }
        if self.retry_due(instance) == Due::Wait {
            return Err("Live is busy".to_string());
        }
        let mic = &self.trim.mics[at];
        let label = mic.point.label.clone();
        let place = mic
            .trims
            .iter()
            .position(|t| t.found.name == device)
            .ok_or("unknown trim")?;
        if self.trim_known(mic, &mic.trims[place]).is_none() {
            return Err("the trim is not known yet".to_string());
        }
        let followed = &mut self.trim.mics[at].trims[place];
        if followed.writing {
            return Err("another change is on its way".to_string());
        }
        let live = self.live.get(instance).ok_or("unknown instance")?;
        followed.writing = true;
        let answer = live.call(write_commands(&followed.found.id, tenths));
        let write = Write {
            client,
            id: id.to_string(),
            instance: instance.to_string(),
            label,
            device: device.to_string(),
            tenths,
        };
        let tx = self.io.tx.clone();
        tokio::spawn(async move {
            let outcome = write_answer(tenths, answer.await);
            let _ = tx.send(RouterMsg::Trim(TrimMsg::Written { write, outcome }));
        });
        Ok(())
    }

    /// Live's answer to a write: the value taken, the asker told. Without
    /// one the value can have come or come yet, and the asker is told so.
    fn trim_written(&mut self, write: Write, outcome: Result<i16, Failed>) {
        let ms = crate::events::now_ms();
        let followed = self
            .trim
            .mics
            .iter_mut()
            .find(|m| m.point.instance == write.instance && m.point.label == write.label)
            .and_then(|m| m.trims.iter_mut().find(|t| t.found.name == write.device));
        if let Some(followed) = followed {
            followed.writing = false;
            if let Ok(gain) = &outcome {
                followed.heard = Some((*gain, ms));
            }
        }
        let id = TrimId {
            instance: &write.instance,
            label: &write.label,
            device: &write.device,
        };
        match outcome {
            Ok(gain) => {
                self.trim.late.remove(&key_of(&id));
                let change = self.trim.known.written(&id, gain, ms);
                self.trim_keep_known();
                if let Some(change) = change {
                    self.trim_changed(change);
                }
                // The verdict starts anew at once, not at the next second.
                let mut judge = std::mem::take(&mut self.trim.judge);
                self.trim_sums(&mut judge);
                self.trim.judge = judge;
                self.trim_tell();
                self.trim_answer(write.client, write.id, Ok(gain));
            }
            Err(why) => {
                tracing::warn!(write = ?write, error = ?why, "input trims: a write failed");
                let mut told = Err(why.told());
                if matches!(why, Failed::Unanswered(_)) {
                    self.trim.late.insert(key_of(&id), write.tenths);
                    // Live can have said the value without the answer.
                    self.trim_take(ms);
                    self.trim_tell();
                    let has = self.trim.known.get(&id).map(|k| k.tenths);
                    if has == Some(write.tenths) {
                        told = Ok(write.tenths);
                    }
                }
                self.trim_answer(write.client, write.id, told);
            }
        }
    }
}

#[cfg(test)]
#[path = "trim/tests.rs"]
mod tests;
