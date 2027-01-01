//! The router's half of dfb's modules on the microphones (#364, #372; the
//! words: `fohmixer_proto::dfb`). A module's key writes its `Amount` as any
//! control does; here is what goes with it. Without a strip with `dfb`
//! nothing runs.
//!
//! - Its own subscriber [`DFB_CLIENT`] (in the `Status` `own` lists) follows
//!   the module's `Amount` and `Microphone` and the track's `mute`. What
//!   failed is due again after [`RETRY_MS`] (`tries.rs`): an older module
//!   has no `Microphone`, and its file is `now.json`.
//! - A CHANGE of `Amount`, whoever made it, switches every Gate of the
//!   track the other way: dfb must hear the microphone without one. The
//!   first value of a set is no change: how somebody left the Gates stays.
//! - The module's `Muted` follows the track's mute, from its first value on:
//!   a module nobody hears may sleep.
//! - Once a second the modules' files are read, off the router's thread, and
//!   the pages are told all of them ([`ServerMsg::Dfb`]) at attach and at
//!   every change. A module nobody read yet is not told.
//! - Every switch and every change of what a module does (not of how much
//!   it takes away) is one `dfb` record.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use fohmixer_proto::client::{ServerMsg, ValueItem, hub_key};
use fohmixer_proto::dfb::{
    AMOUNT, DfbDoes, DfbItem, DfbTrack, MICROPHONE, file_name, param_path, read,
};
use serde_json::{Value, json};

use super::lufs::mute_of;
use super::retries::RETRY_MS;
use super::tries::Tries;
use super::{Router, RouterMsg};
use crate::live::subs::{Cached, ClientId};
use crate::outbox::Outbox;

#[path = "dfb/owed.rs"]
mod owed;
#[path = "dfb/wire.rs"]
mod wire;

use owed::{Next, Owed};

/// The modules' own subscriber.
pub const DFB_CLIENT: ClientId = ClientId::MAX - 12;
/// How often their files are read.
pub const READ_MS: u64 = 1000;

/// The modules' own messages.
#[derive(Debug)]
pub enum DfbMsg {
    /// The follow `key` of `instance` failed and is due again.
    Again { instance: String, key: String },
    /// What the modules' files say.
    Read(Vec<(DfbTrack, DfbDoes)>),
    /// A write to Live ended.
    Did {
        track: DfbTrack,
        kind: Kind,
        did: bool,
        outcome: Result<usize, String>,
    },
    /// A write Live did not answer is due again.
    Due { track: DfbTrack, kind: Kind },
}

/// What the hub writes of a module's track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Its Gates.
    Gates,
    /// The module's `Muted`.
    Muted,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Gates => "gates",
            Kind::Muted => "muted",
        }
    }
}

/// What is followed of a module.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Amount,
    Microphone,
    Mute,
}

/// One module.
#[derive(Debug)]
struct Module {
    track: DfbTrack,
    /// Whether it is switched on; none until Live says.
    on: Option<bool>,
    muted: Option<bool>,
    /// Which file it writes.
    number: u32,
    gates: Owed,
    sleep: Owed,
    does: Option<DfbDoes>,
}

impl Module {
    fn of(track: DfbTrack) -> Self {
        Self {
            track,
            on: None,
            muted: None,
            number: 0,
            gates: Owed::default(),
            sleep: Owed::default(),
            does: None,
        }
    }

    fn owed(&mut self, kind: Kind) -> &mut Owed {
        match kind {
            Kind::Gates => &mut self.gates,
            Kind::Muted => &mut self.sleep,
        }
    }

    /// What is followed: target, property, part.
    fn wanted(&self) -> [(String, &'static str, Part); 3] {
        let track = &self.track.target;
        let param = |name| format!("{track} {}", param_path(name));
        [
            (param(AMOUNT), "value", Part::Amount),
            (param(MICROPHONE), "value", Part::Microphone),
            (track.clone(), "mute", Part::Mute),
        ]
    }

    /// Live said `value` of `part`; the write that begins by it.
    fn heard(&mut self, part: Part, value: &Value) -> Option<Kind> {
        match part {
            Part::Amount => {
                let on = is_on(value.as_f64()?);
                let before = self.on.replace(on)?;
                (before != on && self.gates.want(!on)).then_some(Kind::Gates)
            }
            Part::Microphone => {
                self.number = value.as_f64()?.round().max(0.0) as u32;
                None
            }
            Part::Mute => {
                let muted = mute_of(value)?;
                let before = self.muted.replace(muted);
                (before != Some(muted) && self.sleep.want(muted)).then_some(Kind::Muted)
            }
        }
    }

    /// Its Live set went.
    fn forget(&mut self) {
        self.on = None;
        self.muted = None;
        self.number = 0;
        self.gates.forget();
        self.sleep.forget();
    }
}

/// Whether an `Amount` is a module switched on.
fn is_on(amount: f64) -> bool {
    amount > 0.0
}

/// The router's modules.
#[derive(Debug, Default)]
pub(super) struct DfbIo {
    /// Where they write their files.
    folder: PathBuf,
    modules: Vec<Module>,
    /// Hub key → the module's track and what it follows of it.
    subs: BTreeMap<String, (DfbTrack, Part)>,
    tries: Tries,
    /// When the files were read last, and whether that read is out.
    read_ms: Option<u64>,
    reading: bool,
    told: Vec<DfbItem>,
}

impl DfbIo {
    fn module(&mut self, track: &DfbTrack) -> Option<&mut Module> {
        self.modules.iter_mut().find(|m| m.track == *track)
    }

    fn items(&self) -> Vec<DfbItem> {
        let item = |m: &Module| {
            Some(DfbItem {
                instance: m.track.instance.clone(),
                target: m.track.target.clone(),
                does: m.does?,
            })
        };
        self.modules.iter().filter_map(item).collect()
    }
}

/// Whether the files are due at `now`.
fn is_due(now: u64, last: Option<u64>) -> bool {
    last.is_none_or(|last| now.saturating_sub(last) >= READ_MS)
}

/// Whether a module began to do something else than `told`: how much it
/// takes away is nothing else.
fn is_else(told: Option<DfbDoes>, now: DfbDoes) -> bool {
    told.map(|does| std::mem::discriminant(&does)) != Some(std::mem::discriminant(&now))
}

impl Router {
    /// Where dfb's modules write their files.
    pub fn with_dfb(mut self, folder: PathBuf) -> Self {
        self.dfb.folder = folder;
        self
    }

    /// A new layout's modules: one that stays on its track keeps what is
    /// known of it.
    pub(super) fn dfb_layout(&mut self, tracks: Vec<DfbTrack>) {
        let mut before = std::mem::take(&mut self.dfb.modules);
        for track in tracks {
            let at = before.iter().position(|m| m.track == track);
            let module = at.map_or_else(|| Module::of(track), |at| before.swap_remove(at));
            self.dfb.modules.push(module);
        }
        self.dfb.tries.anew(|_| true);
        self.dfb_follow();
        self.dfb_tell();
    }

    pub(super) fn dfb_connected(&mut self, instance: &str) {
        let of = format!("{instance}|");
        self.dfb.tries.anew(|key| key.starts_with(&of));
        self.dfb_follow();
    }

    /// `instance` went: what it said is void.
    pub(super) fn dfb_offline(&mut self, instance: &str) {
        let modules = self.dfb.modules.iter_mut();
        modules
            .filter(|m| m.track.instance == instance)
            .for_each(Module::forget);
        self.dfb_follow();
    }

    /// Makes the subscriptions what the connected sets' modules want.
    fn dfb_follow(&mut self) {
        let mut wanted = BTreeMap::new();
        for module in &self.dfb.modules {
            let instance = &module.track.instance;
            if !self.states.get(instance).is_some_and(|s| s.online) {
                continue;
            }
            for (target, prop, part) in module.wanted() {
                let key = hub_key(instance, &target, prop, false);
                wanted.insert(key, (module.track.clone(), part, target, prop));
            }
        }
        let gone = |key: &&String| !wanted.contains_key(*key);
        let gone: Vec<String> = self.dfb.subs.keys().filter(gone).cloned().collect();
        for key in gone {
            self.dfb_unfollow(&key);
        }
        for (key, (track, part, target, prop)) in wanted {
            if self.dfb.subs.contains_key(&key) || self.dfb.tries.waits(&key) {
                continue;
            }
            let reply = self
                .subs
                .subscribe(DFB_CLIENT, &track.instance, &target, prop, false);
            let (key, cached) = match reply {
                Ok(reply) => (reply.key, reply.cached),
                Err((key, error)) => (key, Some(Cached::Error(error))),
            };
            self.dfb.subs.insert(key.clone(), (track, part));
            match cached {
                Some(Cached::Value { value, .. }) => self.dfb_value(&key, Ok(value)),
                Some(Cached::Error(error)) => self.dfb_value(&key, Err(error)),
                None => {}
            }
        }
    }

    fn dfb_unfollow(&mut self, key: &str) {
        self.dfb.subs.remove(key);
        self.subs.unsubscribe(DFB_CLIENT, key);
    }

    /// The deliveries of one flush of the modules' subscriptions.
    pub(super) fn dfb_delivery(&mut self, items: Vec<ValueItem>) {
        for item in items {
            match (item.value, item.error) {
                (_, Some(error)) => self.dfb_value(&item.sub, Err(error)),
                (Some(value), None) => self.dfb_value(&item.sub, Ok(value)),
                (None, None) => {}
            }
        }
    }

    fn dfb_value(&mut self, key: &str, said: Result<Value, String>) {
        let Some((track, part)) = self.dfb.subs.get(key).cloned() else {
            return;
        };
        match said {
            Ok(value) => {
                self.dfb.tries.well(key);
                let begins = self.dfb.module(&track).and_then(|m| m.heard(part, &value));
                if let Some(kind) = begins {
                    self.dfb_write(track, kind);
                }
            }
            Err(error) => {
                self.dfb_unfollow(key);
                let again = self.dfb.tries.failed(key);
                tracing::debug!(key = %key, error = %error, again, "dfb: cannot follow a value");
                if again {
                    self.dfb_later(DfbMsg::Again {
                        instance: track.instance,
                        key: key.to_string(),
                    });
                }
            }
        }
    }

    fn dfb_later(&self, msg: DfbMsg) {
        let tx = self.io.tx.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(RETRY_MS)).await;
            let _ = tx.send(RouterMsg::Dfb(msg));
        });
    }

    /// Writes what is wanted of `kind`.
    fn dfb_write(&mut self, track: DfbTrack, kind: Kind) {
        let live = self.live.get(&track.instance).cloned();
        let wanted = self.dfb.module(&track).map(|m| m.owed(kind));
        let (Some(live), Some(owed)) = (live, wanted) else {
            return;
        };
        let Some(value) = owed.wanted() else {
            owed.ended(false, None);
            return;
        };
        let tx = self.io.tx.clone();
        tokio::spawn(async move {
            let target = track.target.clone();
            let outcome = match kind {
                Kind::Gates => wire::switch_gates(live, target, value).await,
                Kind::Muted => wire::tell_muted(live, target, value).await,
            };
            let _ = tx.send(RouterMsg::Dfb(DfbMsg::Did {
                track,
                kind,
                did: value,
                outcome,
            }));
        });
    }

    fn dfb_did(&mut self, track: DfbTrack, kind: Kind, did: bool, outcome: Result<usize, String>) {
        let fields = json!({"what": kind.name(), "instance": track.instance,
            "target": track.target, "on": did, "devices": outcome.as_ref().ok(),
            "error": outcome.as_ref().err()});
        tracing::info!(record = %fields, "dfb: a module's track was switched");
        self.io.events.record("dfb", fields);
        let Some(module) = self.dfb.module(&track) else {
            return;
        };
        let error = outcome.as_ref().err().map(String::as_str);
        match module.owed(kind).ended(did, error) {
            Next::Rest => {}
            Next::Again => self.dfb_write(track, kind),
            Next::Later => self.dfb_later(DfbMsg::Due { track, kind }),
        }
    }

    /// The modules' files are read once a second.
    pub(super) fn dfb_tick(&mut self, now: u64) {
        let dfb = &mut self.dfb;
        if dfb.modules.is_empty() || dfb.reading || !is_due(now, dfb.read_ms) {
            return;
        }
        dfb.read_ms = Some(now);
        dfb.reading = true;
        let files: Vec<_> = dfb
            .modules
            .iter()
            .map(|m| (m.track.clone(), dfb.folder.join(file_name(m.number))))
            .collect();
        let tx = self.io.tx.clone();
        tokio::task::spawn_blocking(move || {
            let read = files
                .into_iter()
                .map(|(track, file)| {
                    let text = std::fs::read_to_string(file).ok();
                    (track, read(text.as_deref(), crate::events::now_ms()))
                })
                .collect();
            let _ = tx.send(RouterMsg::Dfb(DfbMsg::Read(read)));
        });
    }

    fn dfb_read(&mut self, read: Vec<(DfbTrack, DfbDoes)>) {
        self.dfb.reading = false;
        for (track, does) in read {
            let Some(module) = self.dfb.module(&track) else {
                continue;
            };
            let told = module.does.replace(does);
            if is_else(told, does) {
                let mut fields = json!(DfbItem {
                    instance: track.instance,
                    target: track.target,
                    does,
                });
                fields["what"] = json!("does");
                tracing::info!(record = %fields, "dfb: what a module does");
                self.io.events.record("dfb", fields);
            }
        }
        self.dfb_tell();
    }

    /// Tells every page the modules when they differ from what was told.
    fn dfb_tell(&mut self) {
        let items = self.dfb.items();
        if items == self.dfb.told {
            return;
        }
        self.dfb.told = items;
        for outbox in self.clients.values() {
            self.dfb_send(outbox);
        }
    }

    fn dfb_send(&self, outbox: &Outbox) {
        outbox.reply(ServerMsg::Dfb {
            items: self.dfb.told.clone(),
        });
    }

    pub(super) fn dfb_attach(&self, outbox: &Outbox) {
        if !self.dfb.told.is_empty() {
            self.dfb_send(outbox);
        }
    }

    /// One of the modules' own messages.
    pub(super) fn dfb_msg(&mut self, msg: DfbMsg) {
        match msg {
            DfbMsg::Again { instance, key } => {
                self.dfb.tries.due(&key);
                if self.states.get(&instance).is_some_and(|s| s.online) {
                    self.dfb_follow();
                }
            }
            DfbMsg::Read(read) => self.dfb_read(read),
            DfbMsg::Did {
                track,
                kind,
                did,
                outcome,
            } => self.dfb_did(track, kind, did, outcome),
            DfbMsg::Due { track, kind } => self.dfb_write(track, kind),
        }
    }
}

#[cfg(test)]
#[path = "dfb/tests.rs"]
mod tests;
