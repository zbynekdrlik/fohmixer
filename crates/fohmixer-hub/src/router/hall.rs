//! The router's half of a recording played in the hall (#344): the glue of
//! `rules/hall.rs`. Without `[review]` `hall` there is no [`HallIo`]:
//! nothing is asked of the master Live and no page is told of a hall. At a
//! mixer in the master Live's place (#385) a strip of its own plays it
//! (`hall_strip`); all below but the track is the same then
//! (`hall/player.rs`).
//!
//! - The hall's track (`[review]` `hall`, in the Live of `[review]`
//!   `instance`) is addressed by its name, which Live's own script finds at
//!   every command and refuses when two tracks have it. Every command names
//!   that track, its first slot or that slot's clip, or stops the
//!   transport (`hall/wire.rs`): nothing here can reach a fader or a mute.
//! - What the rule asks for goes to Live as one call each, queued at once,
//!   so a stop never passes the fire before it; what came of it comes back
//!   as a [`HallMsg`].
//! - The file is made on the blocking pool (`review/hall_file.rs`).
//! - The band's transport is the rules' own ([`Router::transport_now`]),
//!   what goes on in the hall #334's ([`Router::happening_quiet`]), the
//!   strip of the PA the served layout's (`review.rs`).
//! - Every page is told the state at attach and at every change; every step
//!   is one `hall` record (warn class) and one log line.

use std::sync::Arc;

use fohmixer_proto::client::ServerMsg;
use fohmixer_proto::review::hall::{HallAsk, HallState, HallWhy};
use fohmixer_proto::sectors::StripRef;
use serde_json::{Value, json};

use super::{Router, RouterMsg};
use crate::config::ReviewCfg;
use crate::live::client::LiveHandle;
use crate::live::subs::ClientId;
use crate::mixer::play::{Coming, Deck};
use crate::outbox::Outbox;
use crate::review::hall_file::{Maker, Ready};
use crate::rules::hall::{Act, Came, Facts, Found, Hall, Look};

#[path = "hall/player.rs"]
mod player;
#[path = "hall/wire.rs"]
mod wire;

use player::Player;
use wire::Track;

/// The hall's own messages: what a page asks, and what came of the acts at
/// the one who plays and on the disk.
#[derive(Debug)]
pub enum HallMsg {
    /// `client` 0: a page without a socket.
    Ask {
        client: ClientId,
        ask: HallAsk,
    },
    /// A page says whether it is hidden (its `idle`, #51).
    Seen {
        client: ClientId,
        hidden: bool,
    },
    /// A page's login is over.
    Barred {
        client: ClientId,
    },
    Made {
        run: u64,
        file: Result<Ready, String>,
    },
    /// With why nothing can play there, when it is so.
    Swept(Came<(Found, Option<String>)>),
    /// Where it ends (seconds), when that was said.
    Loaded {
        run: u64,
        came: Came<Option<f64>>,
    },
    /// Whether the transport ran before.
    Fired {
        turn: u64,
        came: Came<bool>,
    },
    Paused {
        turn: u64,
        came: Came<()>,
    },
    Looked {
        turn: u64,
        came: Came<Look>,
    },
    /// The transport was stopped.
    Halted(Came<()>),
}

/// The router's hall.
pub(super) struct HallIo {
    /// The instance that plays, its track or strip, and the band's Live.
    instance: String,
    player: Player,
    songs: String,
    maker: Arc<Maker>,
    rule: Hall,
    /// The strip of the PA as last told.
    strip: Option<StripRef>,
}

impl HallIo {
    fn new(cfg: &ReviewCfg, player: Player, maker: Maker) -> Self {
        Self {
            instance: cfg.instance.clone(),
            player,
            songs: cfg.songs.clone(),
            maker: Arc::new(maker),
            rule: Hall::default(),
            strip: None,
        }
    }

    fn state(&self, client: ClientId, now: u64) -> HallState {
        let mut state = self.rule.state(client, now);
        state.strip = self.strip.clone();
        state
    }
}

impl Router {
    /// The hall of `[review]` `hall`, or of the mixer's strip behind `deck`;
    /// nothing at all without them. What a hub before left in the hall's
    /// folder goes now.
    pub fn with_hall(mut self, cfg: &ReviewCfg, deck: Option<Deck>) -> Self {
        let track = cfg.hall.as_deref().map(|name| {
            let live = self.live.get(&cfg.instance).cloned();
            // The settings name an instance of ours.
            let live = live.unwrap_or_else(|| LiveHandle::without_script(&cfg.instance).0);
            Player::Track(live, Track::named(name))
        });
        if let Some(player) = deck.map(Player::Strip).or(track) {
            let maker = Maker::new(cfg.folder.clone());
            maker.clear();
            self.hall = Some(HallIo::new(cfg, player, maker));
        }
        self
    }

    /// The hall's clock.
    fn hall_now(&self) -> u64 {
        self.now_ms() as u64
    }

    /// What is known of the hall now.
    fn hall_facts(&self, songs: &str) -> Facts {
        let now = self.hall_now();
        Facts {
            now,
            band: self.transport_now(songs),
            quiet: self.happening_quiet(),
        }
    }

    /// `/api/status` `hall`: as a page is told that does not hold it.
    pub(super) fn hall_status(&self) -> Option<HallState> {
        let io = self.hall.as_ref()?;
        Some(io.state(super::RULES_CLIENT, self.hall_now()))
    }

    pub(super) fn hall_attach(&self, client: ClientId, outbox: &Outbox) {
        if let Some(io) = &self.hall {
            outbox.reply(ServerMsg::Hall(io.state(client, self.hall_now())));
        }
    }

    /// One `hall` record and its log line; `step` names it.
    fn hall_record(&self, step: &str, mut fields: Value) {
        fields["step"] = json!(step);
        if fields.get("error").is_some() {
            tracing::warn!(fields = %fields, "hall: a step failed");
        } else {
            tracing::info!(fields = %fields, "hall");
        }
        self.io.events.record("hall", fields);
    }

    /// Asks the rule and does what it wants.
    fn hall_with(&mut self, ask: impl FnOnce(&mut Hall, &Facts) -> Vec<Act>) {
        let Some(io) = &self.hall else { return };
        let facts = self.hall_facts(&io.songs);
        let Some(io) = &mut self.hall else { return };
        let acts = ask(&mut io.rule, &facts);
        for act in acts {
            self.hall_do(act);
        }
    }

    pub(super) fn hall_connected(&mut self, instance: &str) {
        if self.hall.as_ref().is_some_and(|io| io.instance == instance) {
            self.hall_with(|rule, _| rule.connected());
        }
    }

    pub(super) fn hall_offline(&mut self, instance: &str) {
        if self.hall.as_ref().is_some_and(|io| io.instance == instance) {
            self.hall_with(|rule, facts| rule.offline(facts.now));
        }
        self.hall_transport(instance, None);
    }

    /// A transport change of `instance` (none: not known any more).
    pub(super) fn hall_transport(&mut self, instance: &str, playing: Option<bool>) {
        if self.hall.as_ref().is_some_and(|io| io.songs == instance) {
            self.hall_with(|rule, facts| rule.band(playing, facts.now));
        }
    }

    pub(super) fn hall_heard(&mut self, client: ClientId) {
        self.hall_with(|rule, facts| {
            rule.heard(client, facts.now);
            Vec::new()
        });
    }

    pub(super) fn hall_gone(&mut self, client: ClientId) {
        if let Some(io) = &mut self.hall {
            io.rule.gone(client);
        }
    }

    pub(super) fn hall_tick(&mut self) {
        self.hall_with(|rule, facts| rule.tick(facts.now));
    }

    /// The layout or the sets' lists changed: the PA's strip may be another.
    pub(super) fn hall_strip(&mut self) {
        let strip = self.review_pa();
        if let Some(io) = &mut self.hall
            && io.strip != strip
        {
            io.strip = strip;
            self.hall_do(Act::Tell(None));
        }
    }

    pub(super) fn hall_msg(&mut self, msg: HallMsg) {
        match msg {
            HallMsg::Ask { client, ask } => {
                self.hall_record("ask", json!({"client": client, "ask": &ask}));
                self.hall_with(|rule, facts| rule.ask(client, ask, facts));
            }
            HallMsg::Seen { client, hidden } => self.hall_with(|rule, facts| {
                rule.seen(client, hidden, facts.now);
                Vec::new()
            }),
            HallMsg::Barred { client } => {
                self.hall_with(|rule, facts| rule.barred(client, facts.now));
            }
            HallMsg::Made { run, file } => {
                match &file {
                    Ok(ready) => {
                        self.hall_record("made", json!({"run": run, "len_ms": ready.len_ms}));
                    }
                    Err(error) => self.hall_record("made", json!({"run": run, "error": error})),
                }
                let file = file.map_err(|_| HallWhy::File);
                self.hall_with(|rule, facts| rule.made(run, file, facts.now));
            }
            HallMsg::Swept(came) => {
                let found = self.hall_read("swept", came, |(found, none)| {
                    let mut fields = json!({"clip": found.clip, "ran": found.ran});
                    if let Some(error) = none {
                        fields["error"] = json!(error);
                    }
                    fields
                });
                let found = found.ok().map(|(found, _)| found);
                self.hall_with(|rule, facts| rule.swept(found, facts.now));
            }
            HallMsg::Loaded { run, came } => {
                let done = self.hall_read("loaded", came, |end| json!({"run": run, "end_s": end}));
                self.hall_with(|rule, facts| rule.loaded(run, done.map(|_| ()), facts));
            }
            HallMsg::Fired { turn, came } => {
                let ran = self.hall_read("fired", came, |ran| json!({"turn": turn, "ran": ran}));
                self.hall_with(|rule, facts| rule.fired(turn, ran, facts.now));
            }
            HallMsg::Paused { turn, came } => {
                let done = self.hall_read("paused", came, |()| json!({"turn": turn}));
                self.hall_with(|rule, facts| rule.paused(turn, done, facts.now));
            }
            HallMsg::Looked { turn, came } => {
                // Every second: only what did not go through is told.
                let seen: Option<Look> = match came {
                    Ok(seen) => Some(seen),
                    Err((_, error)) => {
                        self.hall_record("looked", json!({"turn": turn, "error": error}));
                        None
                    }
                };
                self.hall_with(|rule, facts| rule.looked(turn, seen, facts.now));
            }
            HallMsg::Halted(came) => {
                let _ = self.hall_read("halted", came, |()| json!({}));
            }
        }
    }

    /// Records what came of an act; what the rule takes of it.
    fn hall_read<T>(
        &self,
        step: &str,
        came: Came<T>,
        fields: impl FnOnce(&T) -> Value,
    ) -> Result<T, HallWhy> {
        match &came {
            Ok(done) => self.hall_record(step, fields(done)),
            Err((_, error)) => self.hall_record(step, json!({"error": error})),
        }
        came.map_err(|(why, _)| why)
    }

    /// `msg` makes the message of what comes of an act.
    fn hall_comes<T: 'static>(
        &self,
        coming: Coming<T>,
        msg: impl FnOnce(Came<T>) -> HallMsg + Send + 'static,
    ) {
        let tx = self.io.tx.clone();
        tokio::spawn(async move {
            let _ = tx.send(RouterMsg::Hall(msg(coming.await)));
        });
    }

    fn hall_do(&self, act: Act) {
        let Some(io) = &self.hall else { return };
        match act {
            Act::Make { run, file } => {
                self.hall_record("make", json!({"run": run, "file": file}));
                io.maker.want(run);
                let (maker, tx) = (Arc::clone(&io.maker), self.io.tx.clone());
                let at = crate::events::now_ms();
                tokio::task::spawn_blocking(move || {
                    let file = maker.make(&file, run, at).map_err(|e| format!("{e:#}"));
                    let _ = tx.send(RouterMsg::Hall(HallMsg::Made { run, file }));
                });
            }
            Act::Forget => io.maker.want(0),
            Act::Sweep => self.hall_comes(io.player.sweep(), HallMsg::Swept),
            Act::Halt => self.hall_comes(io.player.halt(), HallMsg::Halted),
            Act::Load { run, path } => {
                let loaded = move |came| HallMsg::Loaded { run, came };
                self.hall_comes(io.player.load(&path), loaded);
            }
            Act::Fire { turn, at_ms } => {
                self.hall_record("fire", json!({"turn": turn, "at_ms": at_ms}));
                let fired = move |came| HallMsg::Fired { turn, came };
                self.hall_comes(io.player.fire(at_ms), fired);
            }
            Act::Pause { turn } => {
                let paused = move |came| HallMsg::Paused { turn, came };
                self.hall_comes(io.player.pause(), paused);
            }
            Act::Look { turn } => {
                let looked = move |came| HallMsg::Looked { turn, came };
                self.hall_comes(io.player.look(), looked);
            }
            Act::Tell(why) => {
                let now = self.hall_now();
                if let Some((client, why)) = why {
                    self.hall_record("ended", json!({"client": client, "why": why}));
                }
                for (client, outbox) in &self.clients {
                    let mut state = io.state(*client, now);
                    state.why = why.filter(|(to, _)| to == client).map(|(_, why)| why);
                    outbox.reply(ServerMsg::Hall(state));
                }
            }
            Act::Refuse(client, why) => {
                self.hall_record("refused", json!({"client": client, "why": why}));
                if let Some(outbox) = self.clients.get(&client) {
                    let mut state = io.state(client, self.hall_now());
                    state.why = Some(why);
                    outbox.reply(ServerMsg::Hall(state));
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "hall/tests.rs"]
mod tests;
