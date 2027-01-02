//! Listen (#210 phase 2; the owner's approved mockup
//! `docs/mockups/listen-v1.html`): a track's sound, before its fader, in the
//! browser. The channel detail's 🎧 key starts and stops it, a slim volume
//! beside the key while it listens, another channel picked in the detail is
//! followed, and the column foot says `listening <name>`. The hub's side is
//! `/ws/audio` (`fohmixer_proto::listen`, `.claude/rules/listen.md`): one
//! track at a time on a hub, the newest start wins (`taken`).
//!
//! When the page plays, connects and gives up is the shared crate's
//! (`wstack_listen::rules`, #325), as are the player and the volume's law.
//! Here, pure, is what a track adds: which one is wanted and the asks for its
//! name ([`Listen`], [`track_name`], [`name_of`]), what the hub's statuses mean
//! for it, and the foot's text ([`foot_text`]). `crate::listen` carries it out
//! (the socket, the player).

use fohmixer_proto::layout::{Anchor, Binding};
use fohmixer_proto::listen::{AudioClientMsg, AudioState};
use serde_json::Value;
use wstack_listen::rules::{self, Can, OPENING_MS, Phase, Player, SILENT_MS};

/// Why the hub ended it, as [`Phase::Ended`] has it.
const TAKEN: &str = "taken";
const REFUSED: &str = "refused";
/// Why there is no sound, as [`Phase::Silent`] has it.
const NO_SOURCE: &str = "no_source";

/// A track to listen to: its Live instance, its track's name in Live (the
/// hub picks the device on it by that name) and the label the page shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub instance: String,
    pub track: String,
    pub label: String,
}

impl Target {
    /// Whether the hub's status names this track.
    fn named(&self, instance: Option<&str>, track: Option<&str>) -> bool {
        instance == Some(self.instance.as_str()) && track == Some(self.track.as_str())
    }

    /// Whether it is the same track, however it is labelled.
    fn names(&self, other: &Self) -> bool {
        self.named(Some(&other.instance), Some(&other.track))
    }

    /// The start message of this track.
    pub fn start(&self) -> AudioClientMsg {
        AudioClientMsg::ListenStart {
            instance: self.instance.clone(),
            track: self.track.clone(),
        }
    }
}

/// Where the hub's track name comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrackName {
    /// The strip binds its track by that name.
    Known(String),
    /// The strip binds its track by its place (a Tuner marker strip, #68,
    /// the master): Live's `name` of this object is read first.
    Read(String),
    /// Nothing to listen to (the song, a control waiting for its Tuner).
    None,
}

/// The track name a strip's binding gives the hub, or where to read it.
pub fn track_name(binding: &Binding) -> TrackName {
    match &binding.anchor {
        Anchor::Track { name } | Anchor::Return { name } => TrackName::Known(name.clone()),
        // A mixer gives a strip's sound itself (#385).
        Anchor::Strip { id } => TrackName::Known(id.clone()),
        Anchor::TrackAt { index } => TrackName::Read(format!("live_set tracks {index}")),
        Anchor::ReturnAt { index } => TrackName::Read(format!("live_set return_tracks {index}")),
        Anchor::Master => TrackName::Read("live_set master_track".to_string()),
        Anchor::Song | Anchor::Ctrl { .. } => TrackName::None,
    }
}

/// The name a `get_prop name` read answered: its first slot's text, not
/// empty; none for a refusal, no answer or anything else.
pub fn name_of(outcome: &Result<Vec<Value>, String>) -> Option<String> {
    let slot = outcome.as_ref().ok()?.first()?;
    if slot.get("ok") != Some(&Value::Bool(true)) {
        return None;
    }
    let name = slot.get("data")?.as_str()?;
    (!name.is_empty()).then(|| name.to_string())
}

/// The key's `data-state`, and what the flight recorder calls it.
pub fn state_name(phase: &Phase) -> &'static str {
    match phase {
        Phase::Off => "off",
        Phase::Opening => "opening",
        Phase::Playing => "listening",
        Phase::Stopped => "stopped",
        Phase::Fault => "fault",
        Phase::Silent(_) => NO_SOURCE,
        Phase::Lost => "lost",
        Phase::Ended(why) if why == TAKEN => TAKEN,
        Phase::Ended(_) => REFUSED,
        Phase::TooOld | Phase::NotSecure | Phase::NotPlayable => "no_decoder",
        Phase::NoServer => "unavailable",
    }
}

/// What the glue does.
#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    /// What the shared rules say.
    Line(rules::Act),
    /// Send this on the open socket.
    Send(AudioClientMsg),
}

/// The page's listening: the track wanted, the ask waiting for a track's
/// name, and the shared rules for the connection.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Listen {
    line: rules::Listen,
    /// The socket is open.
    is_open: bool,
    want: Option<Target>,
    /// The hub has said how it stands with the track wanted; what comes
    /// before is still the one before it.
    is_answered: bool,
    /// The newest ask; an answer to an older one is stale.
    asked: u64,
    /// The label of the channel whose track is asked for.
    pending: Option<String>,
    /// The last track's label: the foot names a track taken or refused.
    last: Option<String>,
    /// The last turn whose socket was opened again, or was not to be.
    settled: u32,
}

impl Listen {
    pub fn phase(&self) -> &Phase {
        self.line.phase()
    }

    /// The track wanted.
    pub fn want(&self) -> Option<&Target> {
        self.want.as_ref()
    }

    /// Whether the key is lit.
    pub fn is_on(&self) -> bool {
        self.line.is_on()
    }

    /// The label the foot names: the track asked for, else the wanted
    /// one's, else the last one's.
    pub fn label(&self) -> Option<&str> {
        self.pending
            .as_deref()
            .or(self.want.as_ref().map(|t| t.label.as_str()))
            .or(self.last.as_deref())
    }

    /// A new ask: every older answer is stale from now on.
    fn ask(&mut self, label: String) -> u64 {
        self.asked += 1;
        self.pending = Some(label);
        self.asked
    }

    /// The 🎧 key's tap on the detail of the channel shown as `label`; `can`
    /// the browser play it at all? Lit, it stops; else the player starts and
    /// the socket opens at once, and the channel's track is asked for (its
    /// number: answer it with [`Listen::answer`]).
    pub fn tap(&mut self, label: String, can: Can) -> (Vec<Act>, Option<u64>) {
        if self.is_on() {
            return (self.stop(), None);
        }
        let acts = acts_of(self.line.press(can));
        if !self.is_on() {
            self.last = Some(label);
            return (acts, None);
        }
        (acts, Some(self.ask(label)))
    }

    fn stop(&mut self) -> Vec<Act> {
        // It is lit, and a browser that could play it still can.
        let acts = self.line.press(Can::Play);
        self.over(acts)
    }

    /// The detail shows the channel labelled `label` now: while listening
    /// (or a start waits) its track is asked for, to be followed (the
    /// mockup: picking another channel keeps listening); none: nothing to
    /// follow.
    pub fn follow(&mut self, label: String) -> Option<u64> {
        self.is_on().then(|| self.ask(label))
    }

    /// The answer to ask `n`: the channel's track (none: its name is not
    /// known, nothing to listen to there). A stale answer does nothing.
    pub fn answer(&mut self, n: u64, target: Option<Target>) -> Vec<Act> {
        if n != self.asked {
            return Vec::new();
        }
        let Some(label) = self.pending.take() else {
            return Vec::new();
        };
        match (target, self.want.as_mut()) {
            // Nothing there: what it hears goes on.
            (None, Some(_)) => Vec::new(),
            (None, None) => {
                self.pending = Some(label);
                self.stop()
            }
            (Some(target), Some(want)) if want.names(&target) => {
                want.label = target.label;
                Vec::new()
            }
            (Some(target), _) => {
                self.want = Some(target);
                self.start()
            }
        }
    }

    /// Asks the hub for the track wanted, on the socket that is open.
    fn start(&mut self) -> Vec<Act> {
        self.is_answered = false;
        let Some(want) = self.want.as_ref().filter(|_| self.is_open) else {
            return Vec::new();
        };
        let start = want.start();
        self.starts();
        vec![Act::Send(start)]
    }

    /// It opens until its own sound is there; nothing is to be done for that.
    fn starts(&mut self) {
        let _ = self.line.packet(Player::Starts);
    }

    /// The audio socket opened: the wanted track is asked for, once its name
    /// is known.
    pub fn opened(&mut self) -> Vec<Act> {
        // Stopped meanwhile: this socket is closed already.
        self.is_open = self.is_on();
        self.start()
    }

    /// The audio socket closed, or was as good as closed ([`patience`]).
    pub fn closed(&mut self) -> Vec<Act> {
        self.is_open = false;
        let acts = self.line.closed();
        self.over(acts)
    }

    /// Whether the socket waited for in `turn` is still wanted.
    pub fn is_due(&self, turn: u32) -> bool {
        self.line.is_due(turn)
    }

    /// The hub has said whether somebody is logged in still (`is_in`), or it
    /// was not waited for any longer: whether the socket of `turn` is opened
    /// now. What comes first settles it.
    pub fn opens_again(&mut self, turn: u32, is_in: bool) -> bool {
        if turn <= self.settled {
            return false;
        }
        self.settled = turn;
        is_in && self.is_due(turn)
    }

    /// The hub said something, be it only that it is there: nothing is to be
    /// done for that.
    pub fn heard(&mut self) -> Vec<Act> {
        self.line.opened();
        Vec::new()
    }

    /// A packet came, and so it stands with the player: one that never could
    /// play what comes ends it (#361).
    pub fn packet(&mut self, player: Player) -> Vec<Act> {
        self.line.opened();
        if !self.is_answered {
            return Vec::new();
        }
        let acts = self.line.packet(player);
        self.over(acts)
    }

    /// The hub's `audio_status`. A status of another track (one asked
    /// before a follow) changes nothing.
    pub fn status(
        &mut self,
        state: AudioState,
        instance: Option<&str>,
        track: Option<&str>,
    ) -> Vec<Act> {
        self.line.opened();
        let Some(want) = self.want.as_ref() else {
            return Vec::new();
        };
        let is_ours = want.named(instance, track);
        let ended = match state {
            AudioState::Listening if is_ours => {
                self.is_answered = true;
                self.starts();
                return Vec::new();
            }
            AudioState::NoSource if is_ours => {
                self.is_answered = true;
                self.line.told(NO_SOURCE.to_string());
                return Vec::new();
            }
            AudioState::Taken if is_ours => TAKEN,
            // A refusal of the wanted track, or of a message the hub could
            // not read (none named); never a late one of a track asked
            // before a follow.
            AudioState::Refused if is_ours || instance.is_none() => REFUSED,
            _ => return Vec::new(),
        };
        let acts = self.line.ended(ended.to_string());
        self.over(acts)
    }

    /// Whether the hub only says again, as it does every second, that there is
    /// no sound: nothing for the flight recorder.
    pub fn knows(&self, state: AudioState) -> bool {
        state == AudioState::NoSource && matches!(self.phase(), Phase::Silent(_))
    }

    /// When it has ended nothing is wanted any more, and an ask still waiting
    /// is void too.
    fn over(&mut self, acts: Vec<rules::Act>) -> Vec<Act> {
        if !self.is_on() {
            self.is_open = false;
            let asked = self.pending.take();
            self.last = self
                .want
                .take()
                .map(|t| t.label)
                .or(asked)
                .or(self.last.take());
        }
        acts_of(acts)
    }
}

fn acts_of(acts: Vec<rules::Act>) -> Vec<Act> {
    acts.into_iter().map(Act::Line).collect()
}

/// In how many ms to look again whether a socket still speaks, when it
/// `has_spoken` or not and has been silent for `silent` ms; none when it is as
/// good as closed. A browser is not always told that a connection is dead; the
/// hub says at least every second that it is there. Its first word may come at
/// any time, and from then on [`SILENT_MS`] count: never a longer wait.
pub fn patience(has_spoken: bool, silent: f64) -> Option<u32> {
    let most = if has_spoken { SILENT_MS } else { OPENING_MS };
    let left = f64::from(most) - silent.max(0.0);
    (left > 0.0).then_some((left.ceil() as u32).min(SILENT_MS))
}

/// The column foot's line: what the page listens to, or why it does not hear
/// it; none while off.
pub fn foot_text(phase: &Phase, label: Option<&str>) -> Option<String> {
    let label = label.unwrap_or("");
    let why = match phase {
        Phase::Off => return None,
        Phase::Opening | Phase::Playing => return Some(format!("listening {label}")),
        Phase::TooOld => return Some("no audio decoder in this browser".to_string()),
        Phase::NotSecure => return Some("no sound on a page without https".to_string()),
        Phase::Stopped => "touch the screen to hear it",
        Phase::Fault | Phase::NotPlayable => "this browser cannot play it",
        Phase::Silent(_) => "no source",
        Phase::Lost => "reconnecting",
        Phase::Ended(why) if why == TAKEN => "taken by another page",
        Phase::Ended(_) => "refused",
        Phase::NoServer => "the hub's Listen does not answer",
    };
    Some(format!("{label}: {why}"))
}

/// Whether the key's lift is a tap: the lift of the finger that went down
/// on it (a finger slid onto the key from elsewhere is none), `inside` the
/// key (a touch stays captured by its down's target, so a finger that slid
/// off and lifted elsewhere still lifts on the key: no tap).
pub fn lift_taps(down: Option<i32>, up: i32, inside: bool) -> bool {
    inside && down == Some(up)
}

/// Whether the point (`x`, `y`) lies in the box from (`left`, `top`) to
/// (`right`, `bottom`), its edges included.
pub fn inside_box(x: f64, y: f64, (left, top, right, bottom): (f64, f64, f64, f64)) -> bool {
    (left..=right).contains(&x) && (top..=bottom).contains(&y)
}

/// The volume's place under a finger at `x` on a slider from `left`,
/// `width` wide.
pub fn volume_at(x: f64, left: f64, width: f64) -> f64 {
    if width <= 0.0 {
        return 0.0;
    }
    ((x - left) / width).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests;
