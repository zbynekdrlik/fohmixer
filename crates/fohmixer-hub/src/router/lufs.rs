//! The router's LUFS (#151, spec §5.2): the glue of the pure rule
//! `rules/lufs.rs`. It
//!
//! - hands the listener's readings ([`RouterMsg::Lufs`]) and its tick
//!   ([`RouterMsg::LufsTick`], every [`LUFS_TICK`]) to the rule;
//! - reads each Live's set name and its master track's name at the connect
//!   (`get_prop name` of `live_set` and `live_set master_track`: the main
//!   session's ruling 2), with the connect-time retries (`retries.rs`);
//! - names each loudness point's track: a frame strip by its anchor's name,
//!   a marker strip from the marker keeper's track lists (the items' `name`),
//!   the master from the read ([`track_name`]); a list's value names them
//!   again;
//! - follows each point's fader (`mixer_device volume` `value`,
//!   `mixer_device panning` `value`, `mute`, and an input point's `arm`)
//!   with its own subscriber [`LEVELS_CLIENT`] (in the `Status` `own`
//!   lists), for the rule's post-fader reading, the armed tracks' levels and
//!   `no meter device`;
//! - puts the rule's levels of a point with a meter device on the strip's
//!   meter keys (`output_meter_left`, `_right`, `_level`) for every page
//!   subscribed to them, and drops Live's own values on those keys until the
//!   levels end ([`LufsIo::substituted`]; the flush and a `sub`'s answer ask
//!   it), then sends Live's current values again (§3.4, Task 13);
//! - runs the rule's confirming walks (`rules/lufs/confirm.rs`) through the
//!   instance's script, one task each ([`RouterMsg::LufsConfirmed`]);
//! - sends the points' items to every page (`Outbox::lufs`, paced with the
//!   meters) and at attach; records each `lufs` line with one log line;
//! - samples the history (#219) once a second: each point's reading and,
//!   since #253, its strip's fader from the volume this subscriber already
//!   follows ([`samples_of`]), so it is kept with no page open; since #255
//!   each point's Live set beside them ([`sets_of`]): its transport as the
//!   rules follow it and the song at its playhead on its song map (a set
//!   with AUTOTUNE targets: their playhead and the map read since the
//!   connect, as the key in force reads them).
//!
//! It never writes anything to Live.

use std::collections::BTreeMap;
use std::time::Duration;

use fohmixer_proto::client::{LufsItem, LufsStatus, METER_PROPS, ValueItem, hub_key};
use fohmixer_proto::layout::{Anchor, LufsPoint};
use fohmixer_proto::lufs::fader_tenths;
use fohmixer_proto::lufs::wire::Reading;
use fohmixer_proto::songmap::song_name_at;
use serde_json::{Value, json};
use tokio::sync::mpsc;

use super::markers::{RETURNS, TRACKS};
use super::retries::{CONNECT_RETRIES, RETRY_MS, transient};
use super::{Router, RouterMsg};
use crate::eq::walk::{answered, get};
use crate::live::client::LiveHandle;
use crate::live::subs::{Cached, ClientId};
use crate::lufs_history::LufsHistory;
use crate::mixer::Heard;
use crate::outbox::Outbox;
use crate::rules::lufs::confirm::{self, Confirm, Step};
use crate::rules::lufs::history::{Sample, SetSample};
use crate::rules::lufs::{Act, Answer, Fader, Key, Lufs, LufsStrip, meter_values};

/// The rule's own subscriber (the points' faders, pans, mutes and arms).
pub const LEVELS_CLIENT: ClientId = ClientId::MAX - 5;
/// The rule's tick.
pub const LUFS_TICK: Duration = Duration::from_millis(100);
/// A walk that ran out of reads.
pub const TOO_DEEP: &str = "the confirming walk ran out of reads";

/// The router's tick for LUFS: a [`RouterMsg::LufsTick`] every `period`;
/// it ends with the router's channel.
pub(crate) async fn lufs_ticks(router: mpsc::UnboundedSender<RouterMsg>, period: Duration) {
    let mut tick = tokio::time::interval_at(tokio::time::Instant::now() + period, period);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tick.tick().await;
        if router.send(RouterMsg::LufsTick).is_err() {
            return;
        }
    }
}

/// Which part of a point's fader a subscription follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Part {
    Volume,
    Mute,
    Pan,
    Arm,
}

/// The subscriptions a point's track needs (target, prop, part): the
/// volume, the pan and the mute of every point, the arm of an input point
/// (Live meters an armed track's input, §3.4).
pub(super) fn follows(target: &str, input: bool) -> Vec<(String, &'static str, Part)> {
    let mut out = vec![
        (
            format!("{target} mixer_device volume"),
            "value",
            Part::Volume,
        ),
        (format!("{target} mixer_device panning"), "value", Part::Pan),
        (target.to_string(), "mute", Part::Mute),
    ];
    if input {
        out.push((target.to_string(), "arm", Part::Arm));
    }
    out
}

/// A part's new state in `fader` from a value (none: not known).
pub(super) fn heard(fader: &mut Fader, part: Part, value: Option<&Value>) {
    match part {
        Part::Volume => fader.volume = value.and_then(Value::as_f64),
        Part::Pan => fader.pan = value.and_then(Value::as_f64),
        Part::Mute => fader.mute = value.and_then(mute_of),
        Part::Arm => fader.arm = value.and_then(mute_of),
    }
}

/// The hub keys of a point's meter keys a page may subscribe (with and
/// without a display string) and the levels' value of each: Live's own
/// values on them are dropped while the levels hold.
pub(super) fn meter_keys(instance: &str, target: &str, levels: (f64, f64)) -> Vec<(String, f64)> {
    meter_values(levels, &METER_PROPS)
        .into_iter()
        .flat_map(|(prop, value)| {
            [false, true].map(|display| (hub_key(instance, target, &prop, display), value))
        })
        .collect()
}

/// Whether a meter key's item replaces what a paced page holds for it
/// (`Outbox::replace_value`) instead of the louder being kept: the levels'
/// start (`levels` and the key not substituted yet) and their end (no
/// `levels`); the levels' own changes keep the louder.
pub(super) fn replaces(levels: bool, substituted: bool) -> bool {
    !(levels && substituted)
}

/// One subscription a point's fader needs.
struct Follow {
    instance: String,
    point: String,
    part: Part,
    target: String,
    prop: &'static str,
}

/// The name of item `index` of a list value as the script encodes it.
pub(super) fn item_name(list: &Value, index: u32) -> Option<String> {
    let index = usize::try_from(index).ok()?;
    list.as_array()?
        .get(index)?
        .get("name")?
        .as_str()
        .map(str::to_string)
}

/// A point's track name as the hub knows it: a frame strip's anchor's
/// name, a marker strip's item of the instance's list (`lists`, by hub
/// key: the marker keeper's), the master's name as read (`masters`); none
/// when unknown.
pub(super) fn track_name(
    lists: &BTreeMap<String, Value>,
    masters: &BTreeMap<String, String>,
    instance: &str,
    anchor: &Anchor,
) -> Option<String> {
    let list = |prop: &str, index: u32| {
        lists
            .get(&hub_key(instance, "live_set", prop, false))
            .and_then(|list| item_name(list, index))
    };
    match anchor {
        Anchor::Track { name } | Anchor::Return { name } => Some(name.clone()),
        Anchor::TrackAt { index } => list(TRACKS, *index),
        Anchor::ReturnAt { index } => list(RETURNS, *index),
        Anchor::Master => masters.get(instance).cloned(),
        Anchor::Strip { .. } | Anchor::Song | Anchor::Ctrl { .. } => None,
    }
}

/// A mute value as Live answers it (a bool; a number counts by not 0).
pub(super) fn mute_of(value: &Value) -> Option<bool> {
    value.as_bool().or_else(|| value.as_f64().map(|v| v != 0.0))
}

/// The names read's answer: the set's name and the master track's, or why
/// not.
pub(super) fn names_of(slots: &[Value]) -> Result<(String, String), String> {
    let name = |i: usize| {
        slots
            .get(i)
            .and_then(answered)
            .and_then(Value::as_str)
            .map(str::to_string)
    };
    match (name(0), name(1)) {
        (Some(set), Some(master)) => Ok((set, master)),
        _ => Err(format!(
            "the set's name did not read: {}",
            Value::from(slots.to_vec())
        )),
    }
}

/// The history's samples of the points' items (#253): each reading with
/// its strip's fader as heard (`faders`, by instance and target; its
/// volume in dB tenths, none while unknown).
pub(super) fn samples_of(
    items: Vec<LufsItem>,
    faders: &BTreeMap<(String, String), Fader>,
) -> Vec<Sample> {
    items
        .into_iter()
        .map(|item| {
            let point = (item.instance, item.target);
            let fader = faders.get(&point).and_then(|f| fader_tenths(f.volume));
            Sample {
                point,
                tenths: item.tenths,
                fader,
            }
        })
        .collect()
}

/// The history's Live sets of the served points (#255, `instances`: each
/// point's): each once, in the points' order, with its transport and song
/// as `set_of` knows them, borrowed (a second allocates no name).
pub(super) fn sets_of<'a>(
    instances: impl Iterator<Item = &'a str>,
    set_of: impl Fn(&'a str) -> (Option<bool>, Option<(u16, &'a str)>),
) -> Vec<SetSample<'a>> {
    let mut sets: Vec<SetSample<'a>> = Vec::new();
    for instance in instances {
        if sets.iter().any(|s| s.instance == instance) {
            continue;
        }
        let (playing, song) = set_of(instance);
        sets.push(SetSample {
            instance,
            playing,
            song,
        });
    }
    sets
}

/// Whether a failed names read is tried again: Live did not answer or was
/// offline, and fewer than [`CONNECT_RETRIES`] failed in a row.
pub(super) fn read_again(why: &str, failures: u32) -> bool {
    transient(why) && failures <= CONNECT_RETRIES
}

/// The router's LUFS.
#[derive(Debug, Default)]
pub(super) struct LufsIo {
    pub rule: Lufs,
    /// The served layout's points.
    pub points: Vec<LufsPoint>,
    /// The points' fader subscriptions: hub key → point and part.
    pub watched: BTreeMap<String, (String, String, Part)>,
    /// The meter keys that carry a point's levels now (hub key → value):
    /// Live's own values on them are dropped.
    pub substituted: BTreeMap<String, f64>,
    /// The points' faders as heard.
    pub faders: BTreeMap<(String, String), Fader>,
    /// Each instance's master track's name, as read.
    pub masters: BTreeMap<String, String>,
    /// The names reads' counter, each instance's newest and its failures.
    pub reads: u64,
    pub reading: BTreeMap<String, u64>,
    pub failures: BTreeMap<String, u32>,
    /// Each instance's reads still on their way (the names, the confirming
    /// walks): a disconnect aborts them, so none asks the next connection
    /// (a set loaded meanwhile) anything (the song map's review M4).
    pub tasks: BTreeMap<String, Vec<tokio::task::AbortHandle>>,
    /// The points' history (#219): sampled at the tick, once a second.
    pub history: LufsHistory,
}

impl LufsIo {
    /// Keeps a read's task of `instance` (the finished ones let go).
    fn keep(&mut self, instance: &str, task: tokio::task::AbortHandle) {
        let tasks = self.tasks.entry(instance.to_string()).or_default();
        tasks.retain(|t| !t.is_finished());
        tasks.push(task);
    }

    /// Aborts every read of `instance` still on its way.
    fn abort(&mut self, instance: &str) {
        for task in self.tasks.remove(instance).unwrap_or_default() {
            task.abort();
        }
    }
}

/// A confirming walk of `track` in one Live (bounded by its reads).
async fn confirm_walk(live: LiveHandle, key: &Key, track: &str) -> Answer {
    let (mut walk, mut commands) = Confirm::start(key.kind, &key.parents, track);
    for _ in 0..confirm::MAX_READS {
        let slots = match live.call(commands).await {
            Ok(slots) => slots,
            Err(e) => return Answer::Failed(e.to_string()),
        };
        match walk.answer(&slots) {
            Step::Read(next) => commands = next,
            Step::Done(answer) => return answer,
        }
    }
    Answer::Failed(TOO_DEEP.to_string())
}

impl Router {
    pub(super) fn lufs_now(&self) -> u64 {
        self.now_ms() as u64
    }

    /// The points with their tracks named as the hub knows them now.
    fn lufs_strips(&self) -> Vec<LufsStrip> {
        self.lufs
            .points
            .iter()
            .map(|p| LufsStrip {
                instance: p.instance.clone(),
                target: p.target.clone(),
                track: track_name(
                    &self.reverb.lists,
                    &self.lufs.masters,
                    &p.instance,
                    &p.anchor,
                ),
                spec: p.spec,
                label: p.label.clone(),
                mic: p.mic,
                told: self.live.get(&p.instance).is_some_and(LiveHandle::is_mixer),
            })
            .collect()
    }

    /// A new layout's points: their faders followed, the rule told.
    pub(super) fn lufs_layout(&mut self, points: Vec<LufsPoint>) {
        self.lufs.points = points;
        let mut wanted: BTreeMap<String, Follow> = BTreeMap::new();
        for p in &self.lufs.points {
            for (target, prop, part) in follows(&p.target, p.spec.target.is_some()) {
                let key = hub_key(&p.instance, &target, prop, false);
                wanted.insert(
                    key,
                    Follow {
                        instance: p.instance.clone(),
                        point: p.target.clone(),
                        part,
                        target,
                        prop,
                    },
                );
            }
        }
        let gone: Vec<String> = self
            .lufs
            .watched
            .keys()
            .filter(|k| !wanted.contains_key(*k))
            .cloned()
            .collect();
        for key in gone {
            self.lufs.watched.remove(&key);
            self.subs.unsubscribe(LEVELS_CLIENT, &key);
        }
        for (key, follow) in wanted {
            if self.lufs.watched.contains_key(&key) {
                continue;
            }
            match self.subs.subscribe(
                LEVELS_CLIENT,
                &follow.instance,
                &follow.target,
                follow.prop,
                false,
            ) {
                Ok(reply) => {
                    self.lufs
                        .watched
                        .insert(reply.key, (follow.instance, follow.point, follow.part));
                }
                Err((_, error)) => {
                    tracing::warn!(instance = %follow.instance, target = %follow.target, error = %error, "lufs: cannot follow a loudness point's fader");
                }
            }
        }
        let now = self.lufs_now();
        let strips = self.lufs_strips();
        let acts = self.lufs.rule.set_strips(strips, true, now);
        self.lufs_apply(acts);
        // The faders the table already holds (a page follows them too).
        let held: Vec<(String, Value)> = self
            .lufs
            .watched
            .keys()
            .filter_map(|key| match self.subs.cached(key) {
                Some(Cached::Value { value, .. }) => Some((key.clone(), value.clone())),
                _ => None,
            })
            .collect();
        for (key, value) in held {
            self.lufs_value(&key, Some(value));
        }
    }

    /// A track list's value: the points' tracks named again (only a change
    /// tells the rule).
    pub(super) fn lufs_lists(&mut self) {
        let strips = self.lufs_strips();
        if strips == self.lufs.rule.strips() {
            return;
        }
        self.lufs.rule.tracks_changed();
        let now = self.lufs_now();
        let acts = self.lufs.rule.set_strips(strips, false, now);
        self.lufs_apply(acts);
    }

    /// A value of a point's fader subscription.
    pub(super) fn lufs_value(&mut self, sub: &str, value: Option<Value>) {
        let Some((instance, point, part)) = self.lufs.watched.get(sub).cloned() else {
            return;
        };
        let fader = self
            .lufs
            .faders
            .entry((instance.clone(), point.clone()))
            .or_default();
        heard(fader, part, value.as_ref());
        let fader = *fader;
        let now = self.lufs_now();
        let acts = self.lufs.rule.fader(&instance, &point, fader, now);
        self.lufs_apply(acts);
    }

    /// One reading the listener took.
    pub(super) fn lufs_reading(&mut self, reading: &Reading) {
        let now = self.lufs_now();
        let acts = self.lufs.rule.reading(reading, now);
        self.lufs_apply(acts);
    }

    /// What a mixer that is no Live measured (#379).
    pub(super) fn lufs_told(&mut self, instance: &str, heard: Vec<Heard>) {
        let now = self.lufs_now();
        let acts = self.lufs.rule.told(instance, heard, now);
        self.lufs_apply(acts);
    }

    /// The rule's tick; then the history's sample of the points' readings
    /// and faders at the hub clock's whole second (#219: every tenth tick).
    pub(super) fn lufs_tick(&mut self) {
        let now = self.lufs_now();
        let acts = self.lufs.rule.tick(now);
        self.lufs_apply(acts);
        let this = &*self;
        this.lufs.history.sample_with(crate::events::now_ms(), || {
            let points = samples_of(this.lufs.rule.items(), &this.lufs.faders);
            let instances = this.lufs.points.iter().map(|p| p.instance.as_str());
            let sets = sets_of(instances, |instance| this.history_set(instance));
            (points, sets)
        });
        // The mics' verdicts over the same second (#319).
        self.trim_tick(crate::events::now_ms());
        self.happening_tick(now, crate::events::now_ms());
        self.silent_start_tick(now);
        self.dfb_tick(now);
    }

    /// A Live set's second for the history (#255): its transport as last
    /// heard and its song at the playhead.
    fn history_set(&self, instance: &str) -> (Option<bool>, Option<(u16, &str)>) {
        (self.transport_now(instance), self.history_song(instance))
    }

    /// The song at a Live set's playhead with its name (#255): AUTOTUNE's
    /// playhead of the set on the map read since its connect (PR 2a review
    /// M1: one from before may be another set's); none without either, or
    /// out of every song.
    pub(super) fn history_song(&self, instance: &str) -> Option<(u16, &str)> {
        if !self.autotune.current_maps.contains(instance) {
            return None;
        }
        let time = self.autotune.positions.get(instance)?.time?;
        let map = &self.songmap.maps.get(instance)?.map;
        song_name_at(map, time)
    }

    /// The hub's LUFS history (#219): the router samples it.
    pub fn with_lufs_history(mut self, history: LufsHistory) -> Self {
        self.lufs.history = history;
        self
    }

    /// A walk's answer.
    pub(super) fn lufs_confirmed(&mut self, key: &Key, instance: &str, ask: u64, answer: Answer) {
        if let Answer::Failed(why) = &answer {
            tracing::warn!(instance = %instance, device = key.device, error = %why, "lufs: a confirming walk failed (asked again later)");
        }
        let now = self.lufs_now();
        let acts = self.lufs.rule.answered(key, instance, ask, answer, now);
        self.lufs_apply(acts);
    }

    /// An instance connected: the rule told, its names read.
    pub(super) fn lufs_connected(&mut self, instance: &str) {
        let now = self.lufs_now();
        let acts = self.lufs.rule.connected(instance, now);
        self.lufs_apply(acts);
        self.lufs.failures.insert(instance.to_string(), 0);
        self.lufs_read_names(instance);
    }

    /// Reads the set's and the master track's names of `instance`.
    fn lufs_read_names(&mut self, instance: &str) {
        let Some(live) = self.live.get(instance).cloned() else {
            return;
        };
        self.lufs.reads += 1;
        let read = self.lufs.reads;
        self.lufs.reading.insert(instance.to_string(), read);
        let tx = self.io.tx.clone();
        let owner = instance.to_string();
        let instance = instance.to_string();
        let task = tokio::spawn(async move {
            let commands = vec![
                get("live_set", "name"),
                get("live_set master_track", "name"),
            ];
            let outcome = match live.call(commands).await {
                Ok(slots) => names_of(&slots),
                Err(e) => Err(e.to_string()),
            };
            let _ = tx.send(RouterMsg::LufsNamed {
                instance,
                read,
                outcome,
            });
        });
        self.lufs.keep(&owner, task.abort_handle());
    }

    /// The names read's answer (void unless the instance's newest).
    pub(super) fn lufs_named(
        &mut self,
        instance: &str,
        read: u64,
        outcome: Result<(String, String), String>,
    ) {
        if self.lufs.reading.get(instance) != Some(&read) {
            return;
        }
        match outcome {
            Ok((set, master)) => {
                tracing::info!(instance = %instance, "lufs: the set's name is read");
                self.lufs.masters.insert(instance.to_string(), master);
                let now = self.lufs_now();
                let acts = self.lufs.rule.named(instance, &set, now);
                self.lufs_apply(acts);
                self.lufs_lists();
                // The recording may name the main track (#320).
                self.review_lists();
            }
            Err(why) => {
                let failures = self.lufs.failures.entry(instance.to_string()).or_insert(0);
                *failures += 1;
                if !read_again(&why, *failures) {
                    tracing::warn!(instance = %instance, error = %why, "lufs: the set's name could not be read; no LUFS device matches in it until it reconnects");
                    return;
                }
                let tx = self.io.tx.clone();
                let instance = instance.to_string();
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(RETRY_MS)).await;
                    let _ = tx.send(RouterMsg::LufsNamesRetry { instance, read });
                });
            }
        }
    }

    /// A failed names read is due again (void once another read started).
    pub(super) fn lufs_names_retry(&mut self, instance: &str, read: u64) {
        let online = self.states.get(instance).is_some_and(|s| s.online);
        if online && self.lufs.reading.get(instance) == Some(&read) {
            self.lufs_read_names(instance);
        }
    }

    /// An instance went offline: its matches and names dropped.
    pub(super) fn lufs_offline(&mut self, instance: &str) {
        self.lufs.abort(instance);
        self.lufs.reading.remove(instance);
        self.lufs.masters.remove(instance);
        self.lufs.faders.retain(|(i, _), _| i != instance);
        let now = self.lufs_now();
        let acts = self.lufs.rule.offline(instance, now);
        self.lufs_apply(acts);
    }

    /// A page's attach: every point's current item.
    pub(super) fn lufs_attach(&self, outbox: &Outbox) {
        let items = self.lufs.rule.items();
        if !items.is_empty() {
            outbox.lufs(items);
        }
    }

    /// `/api/status` `lufs`'s router part (the listener's is the hub's).
    pub(super) fn lufs_status(&self) -> LufsStatus {
        LufsStatus {
            listener: Default::default(),
            devices: self.lufs.rule.device_status(self.lufs_now()),
            strips: self.lufs.rule.strip_status(),
            history: self.lufs.history.status(),
            trims: self.trim_status(),
        }
    }

    /// Carries out the rule's acts.
    pub(super) fn lufs_apply(&mut self, acts: Vec<Act>) {
        let mut items = Vec::new();
        for act in acts {
            match act {
                Act::Confirm {
                    key,
                    instance,
                    track,
                    ask,
                } => self.lufs_confirm(key, instance, track, ask),
                Act::Send(item) => items.push(item),
                Act::Levels {
                    instance,
                    target,
                    levels,
                } => self.lufs_levels(&instance, &target, Some(levels)),
                Act::LevelsGone { instance, target } => {
                    self.lufs_levels(&instance, &target, None);
                }
                Act::ReadNames { instance } => {
                    tracing::info!(instance = %instance, "lufs: a device matches no point; the set's names are read again");
                    self.lufs_read_names(&instance);
                }
                Act::Log(line) => {
                    if line.warn {
                        tracing::warn!(record = %line.fields, "lufs: {}", line.text);
                    } else {
                        tracing::info!(record = %line.fields, "lufs: {}", line.text);
                    }
                    self.io.events.record("lufs", line.fields);
                }
            }
        }
        if !items.is_empty() {
            for outbox in self.clients.values() {
                outbox.lufs(items.clone());
            }
        }
    }

    /// Whether Live's own value of the hub key `sub` is dropped: the key
    /// carries a point's levels now.
    pub(super) fn lufs_substituted(&self, sub: &str) -> Option<f64> {
        self.lufs.substituted.get(sub).copied()
    }

    /// A point's levels on its meter keys (none: back to Live's values,
    /// Live's current ones sent at once), to every page subscribed.
    fn lufs_levels(&mut self, instance: &str, target: &str, levels: Option<(f64, f64)>) {
        let keys = meter_keys(instance, target, levels.unwrap_or((0.0, 0.0)));
        for (key, value) in keys {
            // A start or an end of the levels replaces what a paced page
            // holds for the key; the levels' own changes keep the louder.
            let edge = replaces(levels.is_some(), self.lufs.substituted.contains_key(&key));
            let item = match levels {
                Some(_) => {
                    self.lufs.substituted.insert(key.clone(), value);
                    ValueItem::value(&key, json!(value), None)
                }
                None => {
                    self.lufs.substituted.remove(&key);
                    match self.subs.cached(&key) {
                        Some(cached) => cached.item(&key),
                        None => continue,
                    }
                }
            };
            if !self.page_gets(&key) {
                continue;
            }
            for client in self.subs.clients_of(&key) {
                if let Some(outbox) = self.clients.get(&client) {
                    if edge {
                        outbox.replace_value(item.clone());
                    } else {
                        outbox.value(item.clone());
                    }
                }
            }
        }
    }

    /// Starts a confirming walk; its answer comes back as
    /// [`RouterMsg::LufsConfirmed`].
    fn lufs_confirm(&mut self, key: Key, instance: String, track: String, ask: u64) {
        let Some(live) = self.live.get(&instance).cloned() else {
            let now = self.lufs_now();
            let answer = Answer::Failed(format!("unknown instance {instance:?}"));
            let acts = self.lufs.rule.answered(&key, &instance, ask, answer, now);
            self.lufs_apply(acts);
            return;
        };
        let tx = self.io.tx.clone();
        let owner = instance.clone();
        let task = tokio::spawn(async move {
            let answer = confirm_walk(live, &key, &track).await;
            let _ = tx.send(RouterMsg::LufsConfirmed {
                key,
                instance,
                ask,
                answer,
            });
        });
        self.lufs.keep(&owner, task.abort_handle());
    }
}

#[cfg(test)]
#[path = "lufs/tests.rs"]
mod tests;
