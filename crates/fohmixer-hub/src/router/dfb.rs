//! The router's half of dfb's modules on the microphones (#364, #372; the
//! words: `fohmixer_proto::dfb`). A module's key writes its `Amount` as any
//! control does; here is what goes with it. Without a strip with `dfb`
//! nothing runs.
//!
//! - Its own subscriber [`DFB_CLIENT`] (in the `Status` `own` lists) follows
//!   the module's `Amount`, `Microphone` and `Muted` and the track's `mute`.
//!   What failed is asked again after [`RETRY_MS`] (`tries.rs`) and stays
//!   followed after the last try: a module put in later heals the follow by
//!   itself (`live::subs`). An older module has no `Microphone`, and its
//!   file is `now.json`; a number in its tag (`+DFB:4`) wins over both.
//! - A CHANGE of `Amount`, whoever made it, switches every Gate of the
//!   track the other way: dfb must hear the microphone without one. The
//!   first value of a set is no change: how somebody left the Gates stays.
//!   A connection that only dropped is no new set: a change meanwhile, and
//!   Gates still owed, are made up for.
//! - The module's `Muted` is held at the track's mute, whoever changed
//!   either: a module nobody hears may sleep, one that came from a muted
//!   track wakes up. One whose strip is gone is woken.
//! - Once a second the modules' files are read, off the router's thread, and
//!   the pages are told all of them ([`ServerMsg::Dfb`]) at attach and at
//!   every change. A module nobody read yet is not told.
//! - `off` in the file of a module whose `Amount` is on is its own Bypass,
//!   once it lasts ([`OFF_READS`]): nothing holds the ringing then.
//! - At a mixer that is no Live (#385) a module works on while the mixer lets
//!   the sound past it: it is off whatever its file says, it is never told
//!   its mute, and [`AT_ONCE`] says nothing of the load there.
//! - A module that is a part of such a mixer writes no file (#393): what it
//!   does is a value of the mixer, followed beside its switch ([`Says`]). The
//!   mixer's word stands as it is, and goes with the connection.
//! - [`AT_ONCE`] modules may be on in one Live: a page's write that would
//!   switch on one more is refused, and the pages are told which module that
//!   is. What is switched on in Live itself stays on. A write that Live has
//!   not shown yet counts as well, for [`COMES_MS`].
//! - Every switch and every change of what a module does (not of how much
//!   it takes away) is one `dfb` record.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use fohmixer_proto::client::{ServerMsg, ValueItem, hub_key};
use fohmixer_proto::dfb::{
    AMOUNT, AT_ONCE, DEVICE, DOES, DfbDoes, DfbItem, DfbTrack, InMixer, MICROPHONE, MUTED,
    file_name, param_path, read,
};
use fohmixer_proto::layout::is_strip_path;
use fohmixer_proto::path::canonical_target;
use serde_json::{Value, json};

use super::lufs::mute_of;
use super::retries::{RETRY_MS, transient};
use super::tries::Tries;
use super::writes::SetMsg;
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
/// How long a write may take until Live says the new `Amount`: as long as a
/// request has.
const COMES_MS: f64 = 3000.0;
/// How many reads in a row may say `off` of a module that is on: one just
/// switched on is up to a second behind.
const OFF_READS: u32 = 3;

/// The modules' own messages.
#[derive(Debug)]
pub enum DfbMsg {
    /// The follow of this key failed and is asked for again.
    Again(String),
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
    /// The module's `Muted`.
    Sleeps,
    /// The track's mute.
    Mute,
    /// What a mixer says that it does.
    Does,
}

impl Part {
    const ALL: [Part; 5] = [
        Part::Amount,
        Part::Microphone,
        Part::Sleeps,
        Part::Mute,
        Part::Does,
    ];

    /// Whether it is followed for the module on `track`.
    fn is_of(self, track: &DfbTrack) -> bool {
        match self {
            Part::Amount => true,
            Part::Microphone => track.number.is_none(),
            Part::Sleeps | Part::Mute => !is_strip_path(&track.target),
            Part::Does => is_strip_path(&track.target),
        }
    }

    /// Where it is for the module on the track at `track`.
    fn place(self, track: &str) -> (String, &'static str) {
        let param = |name| (format!("{track} {}", param_path(name)), "value");
        match self {
            Part::Amount => param(AMOUNT),
            Part::Microphone => param(MICROPHONE),
            Part::Sleeps => param(MUTED),
            Part::Mute => (track.to_string(), "mute"),
            Part::Does => (format!("{track} devices[name={DEVICE}]"), DOES),
        }
    }

    /// Whether its text is asked for too: Live holds a plug-in's setting
    /// between 0 and 1, so the module's number is in the text alone.
    fn with_text(self) -> bool {
        self == Part::Microphone
    }
}

/// What Live says of a part: its value, and its text if that was asked for.
struct Heard {
    value: Value,
    text: Option<String>,
}

/// Who says what a module does.
#[derive(Debug, PartialEq)]
enum Says {
    /// The mixer, as soon as it is heard of: a plug-in may be there as well.
    Nobody,
    File,
    Mixer(InMixer),
}

/// One module.
#[derive(Debug)]
struct Module {
    track: DfbTrack,
    says: Says,
    /// Whether it is switched on; none until Live says.
    on: Option<bool>,
    /// The write that switches it on: its key, and when it was taken. None
    /// once Live said anything of it.
    asked: Option<(String, f64)>,
    /// The track's mute, and the module's `Muted`.
    muted: Option<bool>,
    sleeps: Option<bool>,
    /// Which file it writes; none until Live says.
    number: Option<u32>,
    gates: Owed,
    sleep: Owed,
    does: Option<DfbDoes>,
    /// Why its mixer lets the sound past it.
    why: Option<String>,
    /// How many reads in a row said `off` while it is on.
    off_reads: u32,
}

impl Module {
    fn of(track: DfbTrack) -> Self {
        Self {
            on: None,
            asked: None,
            muted: None,
            sleeps: None,
            number: track.number,
            says: if is_strip_path(&track.target) {
                Says::Nobody
            } else {
                Says::File
            },
            track,
            gates: Owed::default(),
            sleep: Owed::default(),
            does: None,
            why: None,
            off_reads: 0,
        }
    }

    fn owed(&mut self, kind: Kind) -> &mut Owed {
        match kind {
            Kind::Gates => &mut self.gates,
            Kind::Muted => &mut self.sleep,
        }
    }

    /// What Live said of `part`; the write that begins by it.
    fn heard(&mut self, part: Part, said: &Heard) -> Option<Kind> {
        let value = &said.value;
        match part {
            Part::Amount => {
                let on = is_on(value.as_f64()?);
                self.asked = None;
                let before = self.on.replace(on)?;
                (before != on && self.gates.want(!on)).then_some(Kind::Gates)
            }
            Part::Microphone => {
                self.number = Some(said.text.as_deref()?.trim().parse().ok()?);
                None
            }
            Part::Sleeps => {
                self.sleeps = Some(is_on(value.as_f64()?));
                self.sleep_due()
            }
            Part::Mute => {
                self.muted = Some(mute_of(value)?);
                self.sleep_due()
            }
            Part::Does => {
                let said: Option<InMixer> = serde_json::from_value(value.clone()).ok()?;
                self.says = said.map_or(Says::File, Says::Mixer);
                None
            }
        }
    }

    /// What its mixer says that it does, and why it lets the sound past it;
    /// none where that is not the mixer's to say.
    fn by_mixer(&self) -> Option<(Option<DfbDoes>, Option<String>)> {
        let Says::Mixer(said) = &self.says else {
            return None;
        };
        // On, and yet it says `off`: that is no module that works.
        let odd = |does: &DfbDoes| self.on == Some(true) && *does == DfbDoes::Off;
        let does = said.says().filter(|does| !odd(does));
        Some((does, said.passed_by.clone()))
    }

    /// What it does now, and why its mixer lets the sound past it; whether
    /// that is something else than before.
    fn began(&mut self, does: Option<DfbDoes>, why: Option<String>) -> bool {
        let told = std::mem::replace(&mut self.does, does);
        let other = std::mem::replace(&mut self.why, why) != self.why;
        does.is_some_and(|now| is_else(told, now) || other)
    }

    /// Its `Muted` is held at the track's mute, by what it will be once the
    /// write on its way is there.
    fn sleep_due(&mut self) -> Option<Kind> {
        let (muted, sleeps) = (self.muted?, self.sleeps?);
        let will = self.sleep.wanted().unwrap_or(sleeps);
        (will != muted && self.sleep.want(muted)).then_some(Kind::Muted)
    }

    /// Live does not give `part`.
    fn refused(&mut self, part: Part, error: &str) {
        if transient(error) {
            return;
        }
        match part {
            Part::Microphone => self.number = Some(0),
            // No module is there, and its file says as much.
            Part::Does => self.says = Says::File,
            Part::Amount | Part::Sleeps | Part::Mute => {}
        }
    }

    /// The connection to its Live dropped: what may have changed meanwhile
    /// is asked again. Whether it was on stays: the set may be the same.
    fn lost(&mut self) {
        self.muted = None;
        self.sleeps = None;
        self.sleep.forget();
        self.asked = None;
        if matches!(self.says, Says::Mixer(_)) {
            self.says = Says::Nobody;
            self.began(None, None);
        }
    }

    /// Its Live set went.
    fn forget(&mut self) {
        self.lost();
        self.on = None;
        self.number = self.track.number;
        self.gates.forget();
        self.began(None, None);
        self.off_reads = 0;
    }

    /// What a read of its file means, with what Live says of it.
    fn by_file(&mut self, does: DfbDoes) -> DfbDoes {
        let does = match does {
            DfbDoes::Fails => DfbDoes::Fails,
            _ if self.on == Some(false) => DfbDoes::Off,
            does => does,
        };
        let odd = self.on == Some(true) && does == DfbDoes::Off;
        self.off_reads = if odd {
            self.off_reads.saturating_add(1)
        } else {
            0
        };
        if self.off_reads > OFF_READS {
            DfbDoes::Bypassed
        } else {
            does
        }
    }
}

/// Whether an `Amount` is a module switched on, and a `Muted` one asleep.
fn is_on(value: f64) -> bool {
    value > 0.0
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

    fn of(&mut self, instance: &str) -> impl Iterator<Item = &mut Module> {
        let modules = self.modules.iter_mut();
        modules.filter(move |m| m.track.instance == instance)
    }

    /// Whether `module` is off and has to stay so, with those that are `on`.
    fn is_full(&self, module: &Module, on: impl Fn(&Module) -> bool) -> bool {
        let other = |m: &&Module| {
            m.track.instance == module.track.instance && m.track != module.track && on(m)
        };
        module.on != Some(true)
            && !is_strip_path(&module.track.target)
            && self.modules.iter().filter(other).count() >= AT_ONCE
    }

    /// The module whose `Amount` is at `target`.
    fn of_amount(&self, instance: &str, target: &str) -> Option<usize> {
        let track = target.strip_suffix(&param_path(AMOUNT))?.trim_end();
        let track = canonical_target(track);
        let of = |m: &Module| m.track.instance == instance && m.track.target == track;
        self.modules.iter().position(of)
    }

    fn items(&self) -> Vec<DfbItem> {
        let item = |m: &Module| {
            Some(DfbItem {
                instance: m.track.instance.clone(),
                target: m.track.target.clone(),
                does: m.does?,
                full: self.is_full(m, |m| m.on == Some(true)),
            })
        };
        self.modules.iter().filter_map(item).collect()
    }
}

/// Whether the files are due at `now`.
fn is_due(now: u64, last: Option<u64>) -> bool {
    last.is_none_or(|last| now.saturating_sub(last) >= READ_MS)
}

/// Whether what was `asked` may still come.
fn is_coming(asked: Option<f64>, now: f64) -> bool {
    asked.is_some_and(|asked| now - asked < COMES_MS)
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
        // Nobody would wake it any more.
        for gone in before.into_iter().filter(|m| m.sleeps == Some(true)) {
            self.dfb_send_write(gone.track, Kind::Muted, false);
        }
        self.dfb.tries.anew(|_| true);
        self.dfb_follow();
        self.dfb_tell();
    }

    pub(super) fn dfb_connected(&mut self, instance: &str) {
        let of = format!("{instance}|");
        self.dfb.tries.anew(|key| key.starts_with(&of));
        let modules = self.dfb.modules.iter_mut();
        let owed: Vec<DfbTrack> = modules
            .filter_map(|m| {
                let due = m.track.instance == instance && m.gates.resume();
                due.then(|| m.track.clone())
            })
            .collect();
        for track in owed {
            self.dfb_write(track, Kind::Gates);
        }
        self.dfb_follow();
    }

    /// The set of `instance` goes: the next one is another.
    pub(super) fn dfb_set_closed(&mut self, instance: &str) {
        self.dfb.of(instance).for_each(Module::forget);
        self.dfb_tell();
    }

    /// The connection to `instance` ended.
    pub(super) fn dfb_offline(&mut self, instance: &str) {
        self.dfb.of(instance).for_each(Module::lost);
        self.dfb_follow();
        self.dfb_tell();
    }

    /// Makes the subscriptions what the connected sets' modules want.
    fn dfb_follow(&mut self) {
        let mut wanted = BTreeMap::new();
        for module in &self.dfb.modules {
            let track = &module.track;
            if !self.dfb_online(&track.instance) {
                continue;
            }
            for part in Part::ALL.into_iter().filter(|part| part.is_of(track)) {
                let (target, prop) = part.place(&track.target);
                let key = hub_key(&track.instance, &target, prop, part.with_text());
                wanted.insert(key, (track.clone(), part));
            }
        }
        let gone = |key: &&String| !wanted.contains_key(*key);
        let gone: Vec<String> = self.dfb.subs.keys().filter(gone).cloned().collect();
        for key in gone {
            self.dfb.subs.remove(&key);
            self.subs.unsubscribe(DFB_CLIENT, &key);
        }
        for (key, (track, part)) in wanted {
            // The same key is of another module once its tag has another
            // number: what is known comes again for that one.
            let of = self.dfb.subs.get(&key).map(|(track, _)| track);
            if of != Some(&track) {
                self.dfb_subscribe(track, part);
            }
        }
    }

    fn dfb_online(&self, instance: &str) -> bool {
        self.states.get(instance).is_some_and(|s| s.online)
    }

    /// Follows `part`; one followed in vain is asked for again by it.
    fn dfb_subscribe(&mut self, track: DfbTrack, part: Part) {
        let (target, prop) = part.place(&track.target);
        let reply =
            self.subs
                .subscribe(DFB_CLIENT, &track.instance, &target, prop, part.with_text());
        let (key, cached) = match reply {
            Ok(reply) => (reply.key, reply.cached),
            Err((key, error)) => (key, Some(Cached::Error(error))),
        };
        self.dfb.subs.insert(key.clone(), (track, part));
        match cached {
            Some(Cached::Value { value, display }) => {
                let text = display;
                self.dfb_value(&key, Ok(Heard { value, text }));
            }
            Some(Cached::Error(error)) => self.dfb_value(&key, Err(error)),
            None => {}
        }
    }

    /// The deliveries of one flush of the modules' subscriptions.
    pub(super) fn dfb_delivery(&mut self, items: Vec<ValueItem>) {
        for item in items {
            match (item.value, item.error) {
                (_, Some(error)) => self.dfb_value(&item.sub, Err(error)),
                (Some(value), None) => {
                    let text = item.display;
                    self.dfb_value(&item.sub, Ok(Heard { value, text }));
                }
                (None, None) => {}
            }
        }
    }

    fn dfb_value(&mut self, key: &str, said: Result<Heard, String>) {
        let Some((track, part)) = self.dfb.subs.get(key).cloned() else {
            return;
        };
        match said {
            Ok(said) => {
                self.dfb.tries.well(key);
                let begins = self.dfb.module(&track).and_then(|m| m.heard(part, &said));
                let by_mixer = self.dfb.module(&track).and_then(|m| m.by_mixer());
                if let Some((does, why)) = by_mixer {
                    self.dfb_does(&track, does, why);
                }
                if let Some(kind) = begins {
                    self.dfb_write(track, kind);
                }
                self.dfb_tell();
            }
            Err(error) => {
                if let Some(module) = self.dfb.module(&track) {
                    module.refused(part, &error);
                }
                // One wait at a time, however often it is refused meanwhile.
                if self.dfb.tries.waits(key) {
                    return;
                }
                let again = self.dfb.tries.failed(key);
                tracing::debug!(key = %key, error = %error, again, "dfb: cannot follow a value");
                if again {
                    self.dfb_later(DfbMsg::Again(key.to_string()));
                }
            }
        }
    }

    /// Why a page's write goes no further: it would switch on one module
    /// more than may be on in its Live.
    pub(super) fn dfb_refuses(
        &self,
        instance: &str,
        target: &str,
        value: &Value,
    ) -> Option<String> {
        value.as_f64().filter(|amount| is_on(*amount))?;
        let module = &self.dfb.modules[self.dfb.of_amount(instance, target)?];
        let now = self.now_ms();
        let on = |m: &Module| {
            let asked = m.asked.as_ref().map(|(_, at)| *at);
            m.on == Some(true) || is_coming(asked, now)
        };
        let why = || format!("{AT_ONCE} modules are on already: switch another one off first");
        self.dfb.is_full(module, on).then(why)
    }

    /// A write that goes to Live by `key`, whoever made it.
    pub(super) fn dfb_asked(&mut self, key: &str, set: &SetMsg) {
        if let Some(at) = self.dfb.of_amount(&set.instance, &set.target) {
            let now = self.now_ms();
            let on = set.value.as_f64().is_some_and(is_on);
            self.dfb.modules[at].asked = on.then(|| (key.to_string(), now));
        }
    }

    /// Live did not take the write by `key`.
    pub(super) fn dfb_not_taken(&mut self, key: &str) {
        for module in &mut self.dfb.modules {
            module.asked.take_if(|(asked, _)| asked == key);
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
        let Some(owed) = self.dfb.module(&track).map(|m| m.owed(kind)) else {
            return;
        };
        match owed.wanted() {
            Some(value) => self.dfb_send_write(track, kind, value),
            None => {
                owed.ended(false, None);
            }
        }
    }

    fn dfb_send_write(&self, track: DfbTrack, kind: Kind, value: bool) {
        let Some(live) = self.live.get(&track.instance).cloned() else {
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
        let file = |m: &Module| Some((m.track.clone(), dfb.folder.join(file_name(m.number?))));
        let modules = dfb.modules.iter().filter(|m| m.says == Says::File);
        let files: Vec<_> = modules.filter_map(file).collect();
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
            // Its set went while the file was read, or its mixer says it now.
            let known = |m: &&mut Module| m.number.is_some() && m.says == Says::File;
            let Some(module) = self.dfb.module(&track).filter(known) else {
                continue;
            };
            let does = module.by_file(does);
            self.dfb_does(&track, Some(does), None);
        }
        self.dfb_tell();
    }

    /// A module does this now, or nothing is known of it; `why` its mixer
    /// lets the sound past it.
    fn dfb_does(&mut self, track: &DfbTrack, does: Option<DfbDoes>, why: Option<String>) {
        let Some(module) = self.dfb.module(track) else {
            return;
        };
        let is_new = module.began(does, why.clone());
        let Some(does) = does.filter(|_| is_new) else {
            return;
        };
        let mut fields = json!(DfbItem {
            instance: track.instance.clone(),
            target: track.target.clone(),
            does,
            full: false,
        });
        fields["what"] = json!("does");
        if let Some(why) = why {
            fields["why"] = json!(why);
        }
        tracing::info!(record = %fields, "dfb: what a module does");
        self.io.events.record("dfb", fields);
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
            DfbMsg::Again(key) => {
                let waited = self.dfb.tries.waits(&key);
                self.dfb.tries.due(&key);
                if let Some((track, part)) = self.dfb.subs.get(&key).filter(|_| waited).cloned() {
                    self.dfb_subscribe(track, part);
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
