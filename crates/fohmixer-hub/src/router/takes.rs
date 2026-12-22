//! The router's vocal takes (#299): the glue of `rules/takes.rs`. Without
//! `[takes]` there is no [`TakesIo`]: nothing is followed, read or sent.
//!
//! - The tracks are found by name in the marker keeper's track list, at
//!   every change of it. The rule's own subscriber [`TAKES_CLIENT`] (in the
//!   `Status` `own` lists) follows `live_set` `record_mode`,
//!   `current_song_time` and `tempo`, the switch track's `mute` and each
//!   helper track's `arm`; a failed one is made afresh with the
//!   connect-time retries. The transport is the rules' own (`on_transport`),
//!   the songs are the song map's ([`Router::takes_songs`]).
//! - What the rule asks for ([`Act`]) goes to Live as calls queued at once,
//!   so a stop never passes the fire before it; an answer comes back as a
//!   [`TakesMsg`]. The slots are fired and the tracks stopped with no
//!   quantization of their own (Live's global one is a setting anybody
//!   changes).
//! - The helper tracks' check reads both tracks' inputs, the slot that
//!   plays, and, when the rule asks ([`Takes::slots_due`]), every slot's
//!   `has_clip`, in calls of at most `TIME_CHUNK` commands.
//! - Every step is one `takes` record (warn class) and one log line.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use fohmixer_proto::client::{ValueItem, hub_key};
use fohmixer_proto::songmap::TIME_CHUNK;
use fohmixer_proto::takes::TakesStatus;
use serde_json::{Value, json};

use super::claps::{SONG_TIME, TEMPO};
use super::lufs::{item_name, mute_of, read_again};
use super::markers::TRACKS;
use super::retries::{CONNECT_RETRIES, RETRY_MS};
use super::songmap::objects;
use super::{Router, RouterMsg, transport_heard};
use crate::config::TakesCfg;
use crate::eq::walk::{answered, get, refused};
use crate::live::client::LiveHandle;
use crate::live::subs::{Cached, ClientId};
use crate::rules::takes::{
    Act, Checked, Seen, Shot, Takes, WATCH_MS, find_track, same_input, songs_of,
};

/// The rule's own subscriber.
pub const TAKES_CLIENT: ClientId = ClientId::MAX - 9;
const SONG: &str = "live_set";
/// How often a name Live did not take is written.
const NAME_TRIES: u32 = 3;

/// What one of the rule's subscriptions follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    RecordMode,
    Time,
    Tempo,
    Switch,
    Arm(usize),
}

/// The takes' own messages: a wait that ended, or Live's answer.
#[derive(Debug)]
pub enum TakesMsg {
    /// A failed subscription is due again.
    Follow,
    Fired {
        run: u64,
        shots: Vec<Shot>,
        ms: u64,
        outcome: Result<Vec<Value>, String>,
    },
    Look {
        run: u64,
    },
    Looked {
        run: u64,
        epoch: u64,
        shots: Vec<Shot>,
        outcome: Result<Vec<Value>, String>,
    },
    /// The check `no` is due (void when a newer one was asked).
    Check {
        no: u64,
    },
    Checked {
        no: u64,
        outcome: Result<Vec<Checked>, String>,
    },
    /// A name's answer; `tries` counts its writes.
    Named {
        target: String,
        name: String,
        tries: u32,
        outcome: Result<Vec<Value>, String>,
    },
    /// A failed name is due again.
    Name {
        target: String,
        name: String,
        tries: u32,
    },
    /// The answer of a command that gives nothing back (a stop).
    Done {
        what: &'static str,
        outcome: Result<Vec<Value>, String>,
    },
}

/// The LOM path of track `index`, and of a slot on it.
fn track_target(index: u32) -> String {
    format!("{SONG} {TRACKS} {index}")
}

fn slot_target(track: u32, slot: u32) -> String {
    format!("{} clip_slots {slot}", track_target(track))
}

/// Live's quantization "none" as a call's argument.
fn unquantized() -> Value {
    json!({"$enum": "Live.Song.Quantization.q_no_q"})
}

/// The fire of `shots`: whether Live plays first, then each slot's
/// `has_clip` and its fire.
fn fire_commands(shots: &[Shot]) -> Vec<Value> {
    let mut commands = vec![get(SONG, "is_playing")];
    for shot in shots {
        let slot = slot_target(shot.track, shot.slot);
        commands.push(get(&slot, "has_clip"));
        commands.push(json!({"target": slot, "name": "fire",
            "args": {"launch_quantization": unquantized(), "force_legato": false}}));
    }
    commands
}

/// A fire's answers: whether Live played, and each slot's `has_clip` or why
/// it was not fired.
fn fire_answers(shots: usize, slots: &[Value]) -> (Option<bool>, Vec<Result<bool, String>>) {
    let played = slots.first().and_then(answered).and_then(mute_of);
    let rest = slots.get(1..).unwrap_or_default();
    let each = rest
        .chunks(2)
        .map(|two| {
            if let Some(why) = two.iter().find_map(|slot| refused(Some(slot))) {
                return Err(why);
            }
            Ok(answered(&two[0]).and_then(mute_of) == Some(true))
        })
        .chain(std::iter::repeat_with(|| Err("no answer".to_string())))
        .take(shots)
        .collect();
    (played, each)
}

/// The end of a track's clips, without quantization.
fn stop_command(track: u32) -> Value {
    json!({"target": track_target(track), "name": "stop_all_clips", "args": [false]})
}

/// The props a look reads of each slot's clip, the song time beside its
/// position: a take's start is their difference, so both belong into one of
/// Live's ticks.
const CLIP_PROPS: [&str; 3] = ["playing_position", "is_recording", "is_playing"];

fn look_commands(shots: &[Shot]) -> Vec<Value> {
    let mut commands = vec![get(SONG, "is_playing"), get(SONG, "back_to_arranger")];
    for shot in shots {
        let clip = format!("{} clip", slot_target(shot.track, shot.slot));
        commands.push(get(SONG, SONG_TIME));
        commands.extend(CLIP_PROPS.iter().map(|prop| get(&clip, prop)));
    }
    commands
}

/// A look's answers: whether Live played, its Back to Arrangement, each
/// slot's.
fn look_answers(slots: &[Value]) -> (Option<bool>, Option<bool>, Vec<Seen>) {
    let flag = |slot: Option<&Value>| slot.and_then(answered).and_then(mute_of);
    let number = |slot: Option<&Value>| slot.and_then(answered).and_then(Value::as_f64);
    let seen = slots
        .get(2..)
        .unwrap_or_default()
        .chunks(1 + CLIP_PROPS.len())
        .map(|of| Seen {
            time: number(of.first()),
            position: number(of.get(1)),
            recording: flag(of.get(2)),
            playing: flag(of.get(3)),
        })
        .collect();
    (flag(slots.first()), flag(slots.get(1)), seen)
}

/// The tracks a check reads: a helper's index (none: not in the set) and
/// its vocal track's, or why it has none.
type Pair = (Option<u32>, Result<u32, String>);

/// The reads of a track's input: its type's and its channel's name.
fn input_reads(track: u32) -> [Value; 2] {
    let track = track_target(track);
    ["input_routing_type", "input_routing_channel"]
        .map(|box_| get(&format!("{track} {box_}"), "display_name"))
}

/// A track's input by its two reads.
fn input_of(slots: &[Value]) -> Result<(&str, &str), String> {
    let text = |i: usize| {
        slots
            .get(i)
            .and_then(answered)
            .and_then(Value::as_str)
            .ok_or_else(|| {
                format!(
                    "its input did not read: {}",
                    refused(slots.get(i)).unwrap_or_else(|| "no name".to_string())
                )
            })
    };
    Ok((text(0)?, text(1)?))
}

/// A check's first call of one pair: the helper's input, the vocal's, the
/// slot that plays and (`slots`) the slots' list.
fn pair_reads(helper: u32, vocal: u32, slots: bool) -> Vec<Value> {
    let mut reads = Vec::from(input_reads(helper));
    reads.extend(input_reads(vocal));
    reads.push(get(&track_target(helper), "playing_slot_index"));
    if slots {
        reads.push(get(&track_target(helper), "clip_slots"));
    }
    reads
}

/// The slots of a track whose `has_clip` read false.
fn empty_of(slots: &[Value]) -> BTreeSet<u32> {
    (0_u32..)
        .zip(slots)
        .filter(|(_, slot)| answered(slot).and_then(mute_of) == Some(false))
        .map(|(index, _)| index)
        .collect()
}

/// One call, its failure in words.
async fn call(live: &LiveHandle, commands: Vec<Value>) -> Result<Vec<Value>, String> {
    live.call(commands).await.map_err(|e| e.to_string())
}

/// Reads one helper track against its vocal track.
async fn read_pair(live: &LiveHandle, pair: Pair, slots: bool) -> Result<Checked, String> {
    let (Some(helper), vocal) = pair else {
        // Its missing track is the rule's to say.
        return Ok(Checked {
            input: Ok(()),
            playing: None,
            empty: None,
        });
    };
    let reads = pair_reads(helper, *vocal.as_ref().unwrap_or(&helper), slots);
    let first = call(live, reads).await?;
    let input = vocal.and_then(|_| {
        same_input(
            input_of(first.get(..2).unwrap_or_default())?,
            input_of(first.get(2..4).unwrap_or_default())
                .map_err(|why| format!("the vocal track: {why}"))?,
        )
    });
    let mut empty = None;
    if slots {
        let list = first
            .get(5)
            .and_then(answered)
            .ok_or_else(|| format!("no slots: {}", refused(first.get(5)).unwrap_or_default()))?;
        let reads: Vec<Value> = (0_u32..)
            .zip(objects(list))
            .map(|(slot, _)| get(&slot_target(helper, slot), "has_clip"))
            .collect();
        let mut answers = Vec::new();
        for chunk in reads.chunks(TIME_CHUNK) {
            answers.extend(call(live, chunk.to_vec()).await?);
        }
        empty = Some(empty_of(&answers));
    }
    Ok(Checked {
        input,
        playing: first.get(4).and_then(answered).and_then(Value::as_i64),
        empty,
    })
}

/// A record's step in its log line's words.
fn step_words(fields: &Value) -> &'static str {
    match fields.get("step").and_then(Value::as_str) {
        Some("switch") => "takes: the switch track",
        Some("tracks") => "takes: the tracks found",
        Some("checked") => "takes: the helper tracks read",
        Some("idle") => "takes: nothing records",
        Some("fire") => "takes: a song's takes fired",
        Some("fired") => "takes: Live answered the fire",
        Some("filled") => "takes: a slot held a clip, the next one fired",
        Some("refused") => "takes: a take could not start",
        Some("halt") => "takes: a fire started Live, Live is stopped",
        Some("jump") => "takes: the playhead jumped",
        Some("measured") => "takes: a take's start measured",
        Some("drifted") => "takes: a take left its line",
        Some("early_end") => "takes: a take ended while its song goes on",
        Some("ended") => "takes: the takes ended",
        Some("gone") => "takes: a recording helper track went",
        Some("plays_back") => "takes: a take would play at the next start",
        Some("failed") => "takes: a command failed",
        _ => "takes",
    }
}

/// The router's takes.
#[derive(Debug)]
pub(super) struct TakesIo {
    cfg: TakesCfg,
    rule: Takes,
    /// The rule's subscriptions: hub key → what it follows.
    subs: BTreeMap<String, Part>,
    /// Failed subscriptions in a row.
    failures: u32,
    /// The track list, the switch track in it and each pair's tracks.
    list: Option<Value>,
    switch: Option<u32>,
    helpers: Vec<Option<u32>>,
    vocals: Vec<Result<u32, String>>,
    /// The checks' counter (only the newest counts) and its failures in a
    /// row.
    checks: u64,
    check_failures: u32,
    /// The fires sent: a check whose slots were read before one is old.
    fires: u64,
    checked_from: u64,
}

impl TakesIo {
    fn new(cfg: TakesCfg) -> Self {
        let pairs: Vec<(String, String)> = cfg
            .pairs
            .iter()
            .map(|p| (p.vocal.clone(), p.helper.clone()))
            .collect();
        Self {
            rule: Takes::new(&pairs),
            cfg,
            subs: BTreeMap::new(),
            failures: 0,
            list: None,
            switch: None,
            helpers: Vec::new(),
            vocals: Vec::new(),
            checks: 0,
            check_failures: 0,
            fires: 0,
            checked_from: 0,
        }
    }

    /// What is to be followed now: the set's values, and the tracks found.
    fn wanted(&self) -> Vec<(String, &'static str, Part)> {
        let mut wanted = vec![
            (SONG.to_string(), "record_mode", Part::RecordMode),
            (SONG.to_string(), SONG_TIME, Part::Time),
            (SONG.to_string(), TEMPO, Part::Tempo),
        ];
        if let Some(track) = self.switch {
            wanted.push((track_target(track), "mute", Part::Switch));
        }
        for (i, track) in self.helpers.iter().enumerate() {
            if let Some(track) = track {
                wanted.push((track_target(*track), "arm", Part::Arm(i)));
            }
        }
        wanted
    }

    /// The new list's tracks; why there is no switch track, if so.
    fn find(&mut self) -> Result<(), String> {
        let list = self.list.clone().unwrap_or_default();
        let count = list.as_array().map_or(0, Vec::len);
        let names: Vec<Option<String>> = (0_u32..)
            .take(count)
            .map(|index| item_name(&list, index))
            .collect();
        let switch = find_track(&names, &self.cfg.switch);
        self.switch = switch.as_ref().ok().copied();
        self.vocals = self
            .cfg
            .pairs
            .iter()
            .map(|p| find_track(&names, &p.vocal))
            .collect();
        self.helpers = self
            .cfg
            .pairs
            .iter()
            .map(|p| find_track(&names, &p.helper).ok())
            .collect();
        switch.map(|_| ())
    }
}

/// The record of the tracks found: a warning when one is missing.
fn tracks_log(switch: Option<u32>, helpers: &[Option<u32>], vocals: &[Result<u32, String>]) -> Act {
    let vocals: Vec<Option<u32>> = vocals.iter().map(|v| v.as_ref().ok().copied()).collect();
    Act::Log {
        warn: switch.is_none() || helpers.contains(&None) || vocals.contains(&None),
        fields: json!({"step": "tracks", "switch": switch, "helpers": helpers, "vocals": vocals}),
    }
}

/// Now, in the hub's ms.
fn now_ms() -> f64 {
    crate::live::wall_ms().unwrap_or(0.0)
}

impl Router {
    /// `[takes]`'s rule; nothing at all without the table.
    pub fn with_takes(mut self, cfg: Option<TakesCfg>) -> Self {
        self.takes = cfg.map(TakesIo::new);
        self
    }

    pub(super) fn takes_status(&self) -> Option<TakesStatus> {
        let io = self.takes.as_ref()?;
        Some(io.rule.status(&io.cfg.instance))
    }

    /// The takes, when they are `instance`'s.
    fn takes_of(&mut self, instance: &str) -> Option<&mut TakesIo> {
        self.takes.as_mut().filter(|io| io.cfg.instance == instance)
    }

    /// One `takes` record and its log line.
    fn takes_record(&self, fields: Value, warn: bool) {
        if warn {
            tracing::warn!(fields = %fields, "{}", step_words(&fields));
        } else {
            tracing::info!(fields = %fields, "{}", step_words(&fields));
        }
        self.io.events.record("takes", fields);
    }

    /// `instance` connected: the set's values are followed.
    pub(super) fn takes_connected(&mut self, instance: &str) {
        if let Some(io) = self.takes_of(instance) {
            io.failures = 0;
            self.takes_follow();
        }
    }

    /// `instance` went: nothing is known until its next lists, and an
    /// answer on its way is void.
    pub(super) fn takes_offline(&mut self, instance: &str) {
        let Some(io) = self.takes_of(instance) else {
            return;
        };
        io.list = None;
        io.switch = None;
        io.helpers.clear();
        io.vocals.clear();
        io.checks += 1;
        let acts = io.rule.offline();
        for key in std::mem::take(&mut io.subs).into_keys() {
            self.subs.unsubscribe(TAKES_CLIENT, &key);
        }
        self.takes_do(acts);
    }

    /// The marker keeper's lists changed: the tracks are found again.
    pub(super) fn takes_lists(&mut self) {
        let Some(io) = &mut self.takes else { return };
        let key = hub_key(&io.cfg.instance, SONG, TRACKS, false);
        let Some(list) = self.reverb.lists.get(&key) else {
            return;
        };
        let online = self
            .states
            .get(&io.cfg.instance)
            .is_some_and(|state| state.online);
        if !online || io.list.as_ref() == Some(list) {
            return;
        }
        io.list = Some(list.clone());
        let before = (io.switch, io.helpers.clone(), io.vocals.clone());
        let switch = io.find();
        let found: Vec<Result<u32, String>> = io
            .helpers
            .iter()
            .zip(&io.cfg.pairs)
            .map(|(track, pair)| {
                track.ok_or_else(|| format!("the set has not one track {:?}", pair.helper))
            })
            .collect();
        let mut acts = Vec::new();
        if before != (io.switch, io.helpers.clone(), io.vocals.clone()) {
            acts.push(tracks_log(io.switch, &io.helpers, &io.vocals));
        }
        let check = Act::Check { after_ms: 0 };
        let asked = io.rule.set_tracks(found, switch);
        if before.2 != io.vocals && !asked.contains(&check) {
            // Another vocal track: its input is compared anew.
            acts.push(check);
        }
        acts.extend(asked);
        self.takes_follow();
        self.takes_do(acts);
    }

    /// The song map of `instance` was read.
    pub(super) fn takes_songs(&mut self, instance: &str) {
        let songs = self
            .songmap
            .maps
            .get(instance)
            .map(|read| songs_of(&read.map));
        if let (Some(io), Some(songs)) = (self.takes_of(instance), songs) {
            let acts = io.rule.set_songs(songs);
            self.takes_do(acts);
        }
    }

    /// A transport change of `instance` (none: its listener failed).
    pub(super) fn takes_transport(&mut self, instance: &str, playing: Option<bool>) {
        if let Some(io) = self.takes_of(instance) {
            let acts = io.rule.transport(playing, now_ms());
            self.takes_do(acts);
        }
    }

    /// Makes the subscriptions what is wanted: one whose path names another
    /// track now is made afresh (an index path is bound to its object when
    /// it resolves).
    fn takes_follow(&mut self) {
        let Some(io) = &mut self.takes else { return };
        let instance = io.cfg.instance.clone();
        let wanted = io.wanted();
        let gone: Vec<String> = io
            .subs
            .iter()
            .filter(|(key, part)| {
                !wanted
                    .iter()
                    .any(|(t, p, of)| of == *part && hub_key(&instance, t, p, false) == **key)
            })
            .map(|(key, _)| key.clone())
            .collect();
        for key in gone {
            io.subs.remove(&key);
            self.subs.unsubscribe(TAKES_CLIENT, &key);
        }
        let mut heard = Vec::new();
        let mut failed = false;
        for (target, prop, part) in wanted {
            if io.subs.values().any(|p| *p == part) {
                continue;
            }
            match self
                .subs
                .subscribe(TAKES_CLIENT, &instance, &target, prop, false)
            {
                Ok(reply) => {
                    io.subs.insert(reply.key.clone(), part);
                    match reply.cached {
                        Some(Cached::Value { value, .. }) => heard.push((part, Ok(value))),
                        Some(Cached::Error(error)) => heard.push((part, Err(error))),
                        None => {}
                    }
                }
                Err((key, error)) => {
                    failed = true;
                    tracing::warn!(key = %key, error = %error, "takes: cannot follow a value");
                }
            }
        }
        for (part, value) in heard {
            self.takes_part(part, value);
        }
        if failed {
            self.takes_follow_again();
        }
    }

    /// A subscription failed: made afresh after a while, within the
    /// connect-time bound.
    fn takes_follow_again(&mut self) {
        let Some(io) = &mut self.takes else { return };
        io.failures += 1;
        if io.failures <= CONNECT_RETRIES {
            self.takes_later(RETRY_MS, TakesMsg::Follow);
        } else {
            tracing::warn!("takes: a value cannot be followed until the next connect");
        }
    }

    /// The deliveries of one flush.
    pub(super) fn takes_delivery(&mut self, items: Vec<ValueItem>) {
        for item in items {
            let part = self
                .takes
                .as_ref()
                .and_then(|io| io.subs.get(&item.sub).copied());
            let (Some(part), Some(heard)) = (part, transport_heard(item.value, item.error)) else {
                continue;
            };
            if let Err(error) = &heard {
                tracing::warn!(key = %item.sub, error = %error, "takes: a followed value failed");
                self.subs.unsubscribe(TAKES_CLIENT, &item.sub);
                if let Some(io) = &mut self.takes {
                    io.subs.remove(&item.sub);
                }
                self.takes_follow_again();
            }
            self.takes_part(part, heard);
        }
    }

    /// One value heard, or why it cannot be.
    fn takes_part(&mut self, part: Part, heard: Result<Value, String>) {
        let Some(io) = &mut self.takes else { return };
        let number = || heard.as_ref().ok().and_then(Value::as_f64);
        let flag = || {
            heard
                .clone()
                .and_then(|v| mute_of(&v).ok_or_else(|| format!("no switch value: {v}")))
        };
        let acts = match part {
            Part::RecordMode => io.rule.set_record_mode(flag().ok()),
            Part::Time => io.rule.position(number(), now_ms()),
            Part::Tempo => {
                io.rule.set_tempo(number());
                Vec::new()
            }
            Part::Switch => io.rule.set_switch(flag()),
            Part::Arm(helper) => io.rule.set_arm(helper, flag()),
        };
        self.takes_do(acts);
    }

    /// Hands `msg` to the router after `ms`.
    fn takes_later(&self, ms: u64, msg: TakesMsg) {
        let tx = self.io.tx.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(ms)).await;
            let _ = tx.send(RouterMsg::Takes(msg));
        });
    }

    /// Queues `commands` now; `msg` makes the answer's message.
    fn takes_call(
        &self,
        commands: Vec<Value>,
        msg: impl FnOnce(u64, Result<Vec<Value>, String>) -> TakesMsg + Send + 'static,
    ) {
        let live = self
            .takes
            .as_ref()
            .and_then(|io| self.live.get(&io.cfg.instance));
        let Some(live) = live else { return };
        let started = Instant::now();
        let answer = live.call(commands);
        let tx = self.io.tx.clone();
        tokio::spawn(async move {
            let outcome = answer.await.map_err(|e| e.to_string());
            let ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
            let _ = tx.send(RouterMsg::Takes(msg(ms, outcome)));
        });
    }

    /// Does what the rule asks, in its order.
    fn takes_do(&mut self, acts: Vec<Act>) {
        for act in acts {
            match act {
                Act::Fire { run, shots } => {
                    if let Some(io) = &mut self.takes {
                        io.fires += 1;
                    }
                    self.takes_call(fire_commands(&shots), move |ms, outcome| TakesMsg::Fired {
                        run,
                        shots,
                        ms,
                        outcome,
                    });
                }
                Act::Stop { tracks } => {
                    let commands = tracks.into_iter().map(stop_command).collect();
                    self.takes_call(commands, |_, outcome| TakesMsg::Done {
                        what: "stop_all_clips",
                        outcome,
                    });
                }
                Act::Halt => {
                    let stop = json!({"target": SONG, "name": "stop_playing", "args": []});
                    self.takes_call(vec![stop], |_, outcome| TakesMsg::Done {
                        what: "stop_playing",
                        outcome,
                    });
                }
                Act::Look { run, after_ms } => self.takes_later(after_ms, TakesMsg::Look { run }),
                Act::Check { after_ms } => {
                    if let Some(io) = &mut self.takes {
                        io.check_failures = 0;
                    }
                    self.takes_check_later(after_ms);
                }
                Act::Name { track, slot, name } => {
                    let target = format!("{} clip", slot_target(track, slot));
                    self.takes_name(target, name, 1);
                }
                Act::Log { fields, warn } => self.takes_record(fields, warn),
            }
        }
    }

    fn takes_name(&self, target: String, name: String, tries: u32) {
        let command = json!({"target": target, "name": "set_prop",
            "args": {"prop": "name", "value": name}});
        self.takes_call(vec![command], move |_, outcome| TakesMsg::Named {
            target,
            name,
            tries,
            outcome,
        });
    }

    /// Another check is due: one on its way is void.
    fn takes_check_later(&mut self, after_ms: u64) {
        let Some(io) = &mut self.takes else { return };
        io.checks += 1;
        let no = io.checks;
        self.takes_later(after_ms, TakesMsg::Check { no });
    }

    /// Reads the helper tracks (the check `no`).
    fn takes_check(&mut self, no: u64) {
        let Some(io) = &mut self.takes else { return };
        let Some(live) = self.live.get(&io.cfg.instance).cloned() else {
            return;
        };
        io.checked_from = io.fires;
        let pairs: Vec<Pair> = io
            .helpers
            .iter()
            .copied()
            .zip(io.vocals.iter().cloned())
            .collect();
        let slots = io.rule.slots_due();
        let tx = self.io.tx.clone();
        tokio::spawn(async move {
            let mut read = Vec::new();
            let mut failed = None;
            for pair in pairs {
                match read_pair(&live, pair, slots).await {
                    Ok(checked) => read.push(checked),
                    Err(why) => {
                        failed = Some(why);
                        break;
                    }
                }
            }
            let outcome = failed.map_or(Ok(read), Err);
            let _ = tx.send(RouterMsg::Takes(TakesMsg::Checked { no, outcome }));
        });
    }

    /// A check's answer: tried again while Live only does not answer yet
    /// (it loads its set), else the rule's.
    fn takes_checked(&mut self, no: u64, mut outcome: Result<Vec<Checked>, String>) {
        let Some(io) = &mut self.takes else { return };
        if io.checks != no {
            return;
        }
        if let Err(why) = &outcome {
            io.check_failures += 1;
            if read_again(why, io.check_failures) {
                tracing::warn!(error = %why, "takes: the helper tracks did not read, trying again");
                self.takes_check_later(RETRY_MS);
                return;
            }
        }
        if let Ok(read) = &mut outcome
            && io.checked_from != io.fires
        {
            // A slot fired meanwhile may have read empty.
            for checked in read {
                checked.empty = None;
            }
        }
        let acts = io.rule.checked(outcome);
        self.takes_do(acts);
    }

    /// A look is due: the run's slots are read, if it still runs.
    fn takes_look(&mut self, run: u64) {
        let Some(io) = &self.takes else { return };
        let shots = io.rule.looks(run);
        if shots.is_empty() {
            return;
        }
        let epoch = io.rule.epoch();
        self.takes_call(look_commands(&shots), move |_, outcome| TakesMsg::Looked {
            run,
            epoch,
            shots,
            outcome,
        });
    }

    /// One of the takes' own messages.
    pub(super) fn takes_msg(&mut self, msg: TakesMsg) {
        let Some(io) = &mut self.takes else { return };
        let acts = match msg {
            TakesMsg::Follow => {
                if self
                    .states
                    .get(&io.cfg.instance)
                    .is_some_and(|state| state.online)
                {
                    self.takes_follow();
                }
                return;
            }
            TakesMsg::Fired {
                run,
                shots,
                ms,
                outcome,
            } => match outcome {
                Ok(slots) => {
                    let (played, answers) = fire_answers(shots.len(), &slots);
                    io.rule.fired(run, &shots, played, &answers, ms)
                }
                Err(why) => io.rule.fire_failed(run, &why),
            },
            TakesMsg::Look { run } => return self.takes_look(run),
            TakesMsg::Looked {
                run,
                epoch,
                shots,
                outcome,
            } => match outcome {
                Ok(slots) => {
                    let (played, back, seen) = look_answers(&slots);
                    io.rule.looked(run, epoch, &shots, played, back, &seen)
                }
                Err(why) => vec![
                    failed("look", &why),
                    Act::Look {
                        run,
                        after_ms: WATCH_MS,
                    },
                ],
            },
            TakesMsg::Check { no } => {
                if io.checks == no {
                    self.takes_check(no);
                }
                return;
            }
            TakesMsg::Checked { no, outcome } => return self.takes_checked(no, outcome),
            TakesMsg::Named {
                target,
                name,
                tries,
                outcome,
            } => {
                let Some(why) = why_not(&outcome) else { return };
                if tries < NAME_TRIES {
                    self.takes_later(
                        RETRY_MS,
                        TakesMsg::Name {
                            target,
                            name,
                            tries: tries + 1,
                        },
                    );
                }
                vec![failed(&format!("name {tries}/{NAME_TRIES}"), &why)]
            }
            TakesMsg::Name {
                target,
                name,
                tries,
            } => return self.takes_name(target, name, tries),
            TakesMsg::Done { what, outcome } => why_not(&outcome)
                .map(|why| failed(what, &why))
                .into_iter()
                .collect(),
        };
        self.takes_do(acts);
    }
}

/// Why a call, or one of its commands, failed.
fn why_not(outcome: &Result<Vec<Value>, String>) -> Option<String> {
    match outcome {
        Ok(slots) => slots.iter().find_map(|slot| refused(Some(slot))),
        Err(why) => Some(why.clone()),
    }
}

fn failed(what: &str, why: &str) -> Act {
    Act::Log {
        fields: json!({"step": "failed", "what": what, "error": why}),
        warn: true,
    }
}

#[cfg(test)]
#[path = "takes/tests.rs"]
mod tests;
