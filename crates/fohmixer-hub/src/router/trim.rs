//! The router's input trims (#319, the design on the ticket): the glue of
//! `rules/lufs/verdict.rs` (a mic's verdict over the day) and
//! `rules/lufs/known.rs` (each trim's value). A mic is a strip's input
//! point (`LufsPoint::mic`).
//!
//! - Its own subscriber [`TRIM_CLIENT`] (in the `Status` `own` lists)
//!   follows each mic track's `devices` and `current_monitoring_state`. The
//!   devices named `Trim IN…` are read once per list ([`trim_walk`]:
//!   `class_name` and `parameters`); a Utility's `Output` is then followed.
//!   A set that goes takes all of it along; it is found anew at the next
//!   connect, a failed read or subscription again after [`RETRY_MS`].
//! - Once a second ([`Router::trim_tick`], on the LUFS tick) each mic's
//!   reading as its strip shows it goes to the verdict when the second
//!   counts; a trim turned in Live is taken once it rests [`REST_MS`].
//! - **The one write**: a page's `set_trim`, checked, then the value set
//!   and read back in one call; the page hears `result` once Live says the
//!   value, else `error`. The verdict starts anew with it.
//! - The pages get the whole list (`Trims`) at attach and at a second whose
//!   list differs from the last told. The kept lines go to the store at a
//!   change and every [`KEEP_MS`] while somebody sings.
//! - Every change and every moved verdict is one `trim` record.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use fohmixer_proto::client::{LufsItem, ServerMsg, ValueItem, hub_key};
use fohmixer_proto::layout::LufsPoint;
use fohmixer_proto::trim::{
    ChangeBy, TrimChange, TrimDevice, TrimItem, offered, sum_of, tenths_of,
};
use serde_json::{Value, json};

use super::lufs::read_again;
use super::retries::{CONNECT_RETRIES, RETRY_MS};
use super::{Router, RouterMsg, transport_heard};
use crate::day_files;
use crate::eq::walk::DEVICES;
use crate::live::subs::{Cached, ClientId};
use crate::outbox::Outbox;
use crate::rules::lufs::known::{KnownTrims, TrimId};
use crate::rules::lufs::verdict::{Judge, Mic, Monitoring, counts, passes};
use crate::trims::{Job, KNOWN, TODAY, TrimStore};

#[path = "trim/wire.rs"]
mod wire;

pub use wire::Found;
use wire::{db, monitoring_of, named, trim_walk, write_answer, write_commands};

/// The trims' own subscriber.
pub const TRIM_CLIENT: ClientId = ClientId::MAX - 10;
/// A trim turned in Live counts once it rested this long.
pub const REST_MS: i64 = 2000;
/// How often the running day is kept while it changes.
pub const KEEP_MS: i64 = 30_000;
const MONITORING: &str = "current_monitoring_state";

/// The trims' own messages.
#[derive(Debug)]
pub enum TrimMsg {
    /// A failed subscription or read is due again.
    Again,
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
        outcome: Result<i16, String>,
    },
}

/// A write on its way: who asked, and which trim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Write {
    client: ClientId,
    id: String,
    instance: String,
    label: String,
    device: String,
}

/// What a subscription follows of the mic (its place in the layout's list).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Devices,
    Monitoring,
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
    /// The devices as last listed; none asks for the list again.
    list: Option<Value>,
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
            list: None,
            trims: Vec::new(),
            walk: None,
        })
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
        ];
        for (i, trim) in self.trims.iter().enumerate() {
            wanted.push((trim.found.path.clone(), "value", Part::Gain(i)));
        }
        wanted
    }

    /// Everything Live said is void.
    fn forget(&mut self) {
        self.monitoring = None;
        self.list = None;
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
    /// The sets this hub saw go.
    gone: BTreeSet<String>,
    walks: u64,
    /// Failed reads and subscriptions in a row.
    failures: u32,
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

    /// A new layout's mics: a mic that stays keeps what it heard.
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
                m.point.instance == mic.point.instance && m.point.target == mic.point.target
            }) {
                let old = before.swap_remove(at);
                mic.monitoring = old.monitoring;
                mic.list = old.list;
                mic.trims = old.trims;
                mic.walk = old.walk;
            }
            self.trim.mics.push(mic);
        }
        self.trim_follow();
        self.trim_tell();
    }

    pub(super) fn trim_connected(&mut self) {
        self.trim.failures = 0;
        self.trim_follow();
    }

    /// `instance` went: what it said is void.
    pub(super) fn trim_offline(&mut self, instance: &str) {
        self.trim.gone.insert(instance.to_string());
        for mic in &mut self.trim.mics {
            if mic.point.instance == instance {
                mic.forget();
            }
        }
        let gone: Vec<String> = self
            .trim
            .subs
            .iter()
            .filter(|(_, ((of, _), _))| of == instance)
            .map(|(key, _)| key.clone())
            .collect();
        for key in gone {
            self.trim_unfollow(&key);
        }
        self.trim_tell();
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
            if self.trim.subs.contains_key(&key) {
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
                    self.trim_again();
                }
            }
        }
        for (key, value) in heard {
            self.trim_value(&key, value);
        }
    }

    /// What failed is due again after a while, within the connect-time
    /// bound.
    fn trim_again(&mut self) {
        self.trim.failures += 1;
        if self.trim.failures > CONNECT_RETRIES {
            tracing::warn!("input trims: a value cannot be read until the next connect");
            return;
        }
        let tx = self.io.tx.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(RETRY_MS)).await;
            let _ = tx.send(RouterMsg::Trim(TrimMsg::Again));
        });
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
                self.trim_again();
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
            Part::Monitoring => self.trim.mics[at].monitoring = monitoring_of(&value),
            Part::Devices => self.trim_devices(at, value),
            Part::Gain(place) => {
                let Some(gain) = value.as_f64().map(tenths_of) else {
                    return;
                };
                self.trim_gain(at, place, gain);
            }
        }
    }

    /// A mic's devices listed: its trims are found anew (an index path is
    /// bound to its object when it is followed, so all are followed anew).
    fn trim_devices(&mut self, at: usize, list: Value) {
        let mic = &mut self.trim.mics[at];
        if mic.list.as_ref() == Some(&list) {
            return;
        }
        let named = named(&list);
        mic.list = Some(list);
        self.trim.failures = 0;
        self.trim.walks += 1;
        let walk = self.trim.walks;
        mic.walk = Some(walk);
        let Some(live) = self.live.get(&mic.point.instance).cloned() else {
            return;
        };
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
                mic.trims = found
                    .into_iter()
                    .map(|found| Followed {
                        found,
                        heard: None,
                        writing: false,
                    })
                    .collect();
                let gains: Vec<String> = self
                    .trim
                    .subs
                    .iter()
                    .filter(|(_, (mic, part))| *mic == of && matches!(part, Part::Gain(_)))
                    .map(|(key, _)| key.clone())
                    .collect();
                for key in gains {
                    self.trim_unfollow(&key);
                }
                self.trim_follow();
                self.trim_tell();
            }
            Err(why) => {
                tracing::warn!(label = %label, error = %why, "input trims: a mic's trims could not be read");
                // The next follow asks for the list again.
                mic.list = None;
                let key = hub_key(&mic.point.instance, &mic.point.target, DEVICES, false);
                self.trim_unfollow(&key);
                if read_again(&why, self.trim.failures + 1) {
                    self.trim_again();
                }
            }
        }
    }

    /// A trim's gain as Live says it: the first one after it was found is
    /// what the set opened with.
    fn trim_gain(&mut self, at: usize, place: usize, gain: i16) {
        let ms = crate::events::now_ms();
        let trim = &mut self.trim;
        let mic = &mut trim.mics[at];
        let Some(followed) = mic.trims.get_mut(place) else {
            return;
        };
        let first = followed.heard.replace((gain, ms)).is_none();
        if !first {
            return;
        }
        let name = followed.found.name.clone();
        let again = trim.gone.contains(&mic.point.instance);
        let before = trim.known.clone();
        let change = trim.known.opened(&mic.id(&name), gain, again, ms);
        if trim.known != before {
            self.trim_keep_known();
        }
        if let Some(change) = change {
            self.trim_changed(change);
        }
        self.trim_tell();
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
        self.trim_rested(ms);
        let day = day_files::ymd(day_files::date_of(ms));
        let due = ms - self.trim.kept_ms >= KEEP_MS || self.trim.judge.day() != day;
        if self.trim.unkept && due {
            self.trim_keep(ms);
        }
        let readings = self.lufs.rule.items();
        self.trim_judge(ms, &day, &readings);
        self.trim_tell();
    }

    /// The trims turned in Live that rest now.
    fn trim_rested(&mut self, ms: i64) {
        let trim = &mut self.trim;
        let mut changes = Vec::new();
        for mic in &trim.mics {
            for followed in mic.trims.iter().filter(|f| !f.writing) {
                if let Some((gain, at)) = followed.heard
                    && ms - at >= REST_MS
                {
                    let id = mic.id(&followed.found.name);
                    changes.extend(trim.known.turned(&id, gain, ms));
                }
            }
        }
        if changes.is_empty() {
            return;
        }
        self.trim_keep_known();
        for change in changes {
            self.trim_changed(change);
        }
    }

    /// Tells the verdict's rule every mic's trim as known now.
    fn trim_sums(&self, judge: &mut Judge) {
        for io in &self.trim.mics {
            let sum = sum_of(self.trim_devices_of(io).iter().map(|d| d.tenths));
            judge.trim(&io.mic(), sum);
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
            if let Some(reading) = counts(plays, passes(io.monitoring, arm), reading) {
                judge.second(&mic, ms, reading, self.history_song(mic.instance));
                counted = true;
            }
        }
        self.trim.judge = judge;
        self.trim.unkept |= counted;
    }

    /// A mic's trims as the pages are told of them.
    fn trim_devices_of(&self, mic: &MicIo) -> Vec<TrimDevice> {
        mic.trims
            .iter()
            .map(|followed| {
                let name = &followed.found.name;
                let known = self.trim.known.get(&mic.id(name));
                let known = known.filter(|_| followed.heard.is_some());
                TrimDevice {
                    name: name.clone(),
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
                }
            })
            .collect()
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
            TrimMsg::Again => self.trim_follow(),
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
        let mic = self
            .trim
            .mics
            .iter_mut()
            .find(|m| m.point.instance == instance && m.point.target == target)
            .ok_or("unknown mic")?;
        let label = mic.point.label.clone();
        let followed = mic
            .trims
            .iter_mut()
            .find(|t| t.found.name == device)
            .ok_or("unknown trim")?;
        if followed.heard.is_none() {
            return Err("the trim is not known yet".to_string());
        }
        if followed.writing {
            return Err("another change is on its way".to_string());
        }
        let live = self.live.get(instance).ok_or("unknown instance")?;
        followed.writing = true;
        let answer = live.call(write_commands(&followed.found.path, tenths));
        let write = Write {
            client,
            id: id.to_string(),
            instance: instance.to_string(),
            label,
            device: device.to_string(),
        };
        let tx = self.io.tx.clone();
        tokio::spawn(async move {
            let outcome = match answer.await {
                Ok(slots) => write_answer(tenths, &slots),
                Err(e) => Err(e.to_string()),
            };
            let _ = tx.send(RouterMsg::Trim(TrimMsg::Written { write, outcome }));
        });
        Ok(())
    }

    /// Live's answer to a write: the value taken, the asker told.
    fn trim_written(&mut self, write: Write, outcome: Result<i16, String>) {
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
        match outcome {
            Ok(gain) => {
                let id = TrimId {
                    instance: &write.instance,
                    label: &write.label,
                    device: &write.device,
                };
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
                tracing::warn!(write = ?write, error = %why, "input trims: a write failed");
                self.trim_answer(write.client, write.id, Err(why));
            }
        }
    }
}

#[cfg(test)]
#[path = "trim/tests.rs"]
mod tests;
