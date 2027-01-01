//! The router's half of what goes on in the hall (#334; the rule:
//! `rules/happening.rs`, the way out: `routes/happening.rs`). Without
//! `[happening]` nothing runs.
//!
//! It asks Live for nothing: the loudness of the configured strips and
//! whether they are open are the LUFS rule's, the playhead and the song
//! AUTOTUNE's, the scene the scenes'. Every LUFS tick judges once; readers
//! get what is new at once and the whole state again every [`EVERY_MS`], so
//! one that hears nothing knows that the hub is gone. The engineer's pages
//! are told the kind alone, at attach and when it changes.

use std::collections::BTreeMap;

use fohmixer_proto::client::{LufsItem, ServerMsg};
use fohmixer_proto::happening::{
    Happening, HappeningBand, HappeningKind, HappeningScene, HappeningSource, HappeningStatus,
};
use fohmixer_proto::layout::{LufsPoint, LufsSpec};
use fohmixer_proto::review::hall::HallWhy;
use fohmixer_proto::songmap::{SongMap, song_at};
use serde_json::json;
use tokio::sync::watch;

use super::Router;
use crate::config::{HappeningCfg, HappeningStripCfg};
use crate::outbox::Outbox;
use crate::rules::happening::{PAUSE_MS, Rule, sounds};
use crate::rules::lufs::{Fader, reading_of};

/// How often readers are told although nothing is new.
pub const EVERY_MS: u64 = 1000;

/// What the router keeps for it.
pub(super) struct HappeningIo {
    cfg: HappeningCfg,
    to: watch::Sender<Happening>,
    rule: Rule,
    /// When it was judged first (the ticks' clock).
    from: Option<u64>,
    /// Whether the loudness of every music strip is known.
    read: bool,
    /// When a strip of the songs' Live was heard last.
    heard: Option<u64>,
    last: Happening,
}

#[cfg(test)]
impl HappeningIo {
    pub(super) fn music_of(&mut self, strips: Vec<HappeningStripCfg>) {
        self.cfg.music = strips;
    }
}

/// The state of a hub that starts at `utc`: nothing was heard yet.
fn beginning(utc: i64) -> Happening {
    Happening {
        kind: HappeningKind::default(),
        since_ms: utc,
        at_ms: utc,
        speech: Vec::new(),
        music: Vec::new(),
        band: HappeningBand::default(),
        scene: None,
    }
}

/// Whether readers are told `now` after `old`.
fn is_due(now: &Happening, old: &Happening) -> bool {
    now.is_news(old) || now.at_ms.abs_diff(old.at_ms) >= EVERY_MS
}

/// The state as the engineer's pages get it.
fn message(state: &Happening) -> ServerMsg {
    ServerMsg::Happening {
        kind: state.kind,
        since_ms: state.since_ms,
    }
}

/// Whether the hall is quiet with `kind`, judged for `judged` ms (none: not
/// yet); not a pause's length after the hub's start: somebody may just pause.
fn quiet(kind: HappeningKind, judged: Option<u64>) -> Result<(), HallWhy> {
    match kind {
        HappeningKind::Speech => Err(HallWhy::Speech),
        HappeningKind::Music => Err(HallWhy::Music),
        HappeningKind::None if judged.is_some_and(|ms| ms >= PAUSE_MS) => Ok(()),
        HappeningKind::None => Err(HallWhy::Unheard),
    }
}

/// The point of a configured strip.
fn point_of<'a>(strip: &HappeningStripCfg, points: &'a [LufsPoint]) -> Option<&'a LufsPoint> {
    points
        .iter()
        .find(|p| p.instance == strip.instance && p.label == strip.label)
}

/// The configured strips the served layout has no loudness point for.
fn missing_of(cfg: &HappeningCfg, points: &[LufsPoint]) -> Vec<String> {
    let strips = cfg.speech.iter().chain(&cfg.music);
    strips
        .filter(|strip| point_of(strip, points).is_none())
        .map(|strip| format!("{} {}", strip.instance, strip.label))
        .collect()
}

/// A strip's reading as the hall hears it, after its fader and mute: a point
/// with a target shows the one before them.
fn heard(spec: LufsSpec, shown: i16, fader: Option<&Fader>) -> Option<i16> {
    if spec.target.is_none() {
        return Some(shown);
    }
    reading_of(LufsSpec { target: None }, shown, *fader?)
}

/// What the hall hears of `point`'s strip now.
fn reading_at(
    point: &LufsPoint,
    items: &[LufsItem],
    faders: &BTreeMap<(String, String), Fader>,
) -> Option<i16> {
    let fader = faders.get(&(point.instance.clone(), point.target.clone()));
    let is = |i: &&LufsItem| i.instance == point.instance && i.target == point.target;
    heard(point.spec, items.iter().find(is)?.tenths?, fader)
}

/// Whether the hall hears any strip of the Live `instance` now: a singer who
/// speaks between the songs does so through the band's.
fn live_sounds(
    instance: &str,
    points: &[LufsPoint],
    items: &[LufsItem],
    faders: &BTreeMap<(String, String), Fader>,
) -> bool {
    points
        .iter()
        .filter(|p| p.instance == instance)
        .any(|p| sounds(reading_at(p, items, faders)))
}

/// The configured `strips` as they sound now.
fn sources_of(
    strips: &[HappeningStripCfg],
    points: &[LufsPoint],
    items: &[LufsItem],
    faders: &BTreeMap<(String, String), Fader>,
) -> Vec<HappeningSource> {
    let source = |strip: &HappeningStripCfg| {
        let point = point_of(strip, points);
        let fader = point.and_then(|p| faders.get(&(p.instance.clone(), p.target.clone())));
        let reading = point.and_then(|p| reading_at(p, items, faders));
        HappeningSource {
            instance: strip.instance.clone(),
            label: strip.label.clone(),
            open: fader.and_then(|f| f.mute).map(|mute| !mute),
            sounds: sounds(reading),
        }
    };
    strips.iter().map(source).collect()
}

/// Whether every strip's device says how loud it is, also how silent.
fn are_read(strips: &[HappeningStripCfg], points: &[LufsPoint], items: &[LufsItem]) -> bool {
    strips.iter().all(|strip| {
        let point = point_of(strip, points);
        let item = point.and_then(|p| {
            let is = |i: &&LufsItem| i.instance == p.instance && i.target == p.target;
            items.iter().find(is)
        });
        item.is_some_and(|item| item.tenths.is_some())
    })
}

/// The song at `beat` of the arrangement and the place in it.
fn place_in(map: &SongMap, beat: f64) -> Option<(u16, f64)> {
    let song = song_at(map, beat)?;
    let start = |span: &&fohmixer_proto::songmap::Span| span.number == song && span.start <= beat;
    let span = map.spans.iter().rev().find(start)?;
    Some((song, beat - span.start))
}

impl Router {
    /// The hub says what goes on (`[happening]`).
    pub fn with_happening(mut self, cfg: HappeningCfg, to: watch::Sender<Happening>) -> Self {
        let last = beginning(crate::events::now_ms());
        to.send_replace(last.clone());
        self.happening = Some(HappeningIo {
            cfg,
            to,
            rule: Rule::default(),
            from: None,
            read: false,
            heard: None,
            last,
        });
        self
    }

    /// A page attached.
    pub(super) fn happening_attach(&self, outbox: &Outbox) {
        if let Some(io) = &self.happening {
            outbox.reply(message(&io.last));
        }
    }

    /// Whether the hall is quiet, or why not (#344).
    pub(super) fn happening_quiet(&self) -> Result<(), HallWhy> {
        let io = self.happening.as_ref().ok_or(HallWhy::Unheard)?;
        let now = self.lufs_now();
        quiet(io.last.kind, io.from.map(|from| now.saturating_sub(from)))
    }

    /// The Live whose songs are followed; none without `[happening]`.
    pub(super) fn happening_songs(&self) -> Option<&str> {
        self.happening.as_ref().map(|io| io.cfg.songs.as_str())
    }

    /// Whether the band, or a voice in its Live, is heard in the hall at
    /// `now`, or was within a pause's length; also as long as that is not
    /// known (#373): right after the hub's start, and while a music strip has
    /// no loudness.
    pub(super) fn happening_live_sounds(&self, now: u64) -> bool {
        self.happening.as_ref().is_none_or(|io| {
            let past = |at: u64| now.saturating_sub(at) >= PAUSE_MS;
            let quiet = io.from.is_some_and(past) && io.heard.is_none_or(past);
            !quiet || !io.read || io.rule.plays(now)
        })
    }

    /// The band sounds in the hall at `now`.
    #[cfg(test)]
    pub(super) fn happening_band_heard(&mut self, now: u64) {
        let io = self.happening.as_mut().unwrap();
        io.rule.step(false, true, now);
    }

    /// The band's set as AUTOTUNE follows it.
    fn happening_band(&self, songs: &str) -> HappeningBand {
        let time = self.autotune.positions.get(songs).and_then(|p| p.time);
        let current = self.autotune.current_maps.contains(songs);
        let map = self.songmap.maps.get(songs).filter(|_| current);
        let place = map.zip(time).and_then(|(m, t)| place_in(&m.map, t));
        HappeningBand {
            plays: self.transport_now(songs),
            song: place.map(|(song, _)| song),
            beat: place.map(|(_, beat)| beat),
        }
    }

    /// Judges once, at the hub clock's `now` (ms), and tells the readers;
    /// `utc` is the time of day.
    pub(super) fn happening_tick(&mut self, now: u64, utc: i64) {
        let Some(io) = &self.happening else {
            return;
        };
        let items = self.lufs.rule.items();
        let (points, faders) = (&self.lufs.points, &self.lufs.faders);
        let speech = sources_of(&io.cfg.speech, points, &items, faders);
        let music = sources_of(&io.cfg.music, points, &items, faders);
        let read = are_read(&io.cfg.music, points, &items);
        let voices = live_sounds(&io.cfg.songs, points, &items, faders);
        let band = self.happening_band(&io.cfg.songs);
        let scene = self.scenes.last.as_ref().map(|s| HappeningScene {
            name: s.name.clone(),
            since_ms: s.at_ms as i64,
        });
        let Some(io) = &mut self.happening else {
            return;
        };
        let any = |list: &[HappeningSource]| list.iter().any(|s| s.sounds);
        io.from.get_or_insert(now);
        io.read = read;
        if voices {
            io.heard = Some(now);
        }
        let kind = io.rule.step(any(&speech), any(&music), now);
        let was = (io.last.kind, io.last.since_ms);
        let state = Happening {
            kind,
            since_ms: if kind == was.0 { was.1 } else { utc },
            at_ms: utc,
            speech,
            music,
            band,
            scene,
        };
        if !is_due(&state, &io.last) {
            return;
        }
        if kind != was.0 {
            self.io.events.record(
                "happening",
                json!({"kind": kind, "was": was.0, "was_ms": utc - was.1,
                       "band": state.band, "scene": state.scene.as_ref().map(|s| &s.name),
                       "missing": missing_of(&io.cfg, &self.lufs.points)}),
            );
            tracing::info!(?kind, was = ?was.0, "what goes on in the hall");
            for outbox in self.clients.values() {
                outbox.reply(message(&state));
            }
        }
        io.last = state.clone();
        io.to.send_replace(state);
    }

    /// `/api/status` `happening` (the token is the hub's to say).
    pub(super) fn happening_status(&self) -> Option<HappeningStatus> {
        let io = self.happening.as_ref()?;
        Some(HappeningStatus {
            token: false,
            // The hub itself holds one, for the readers to come.
            readers: (io.to.receiver_count() as u64).saturating_sub(1),
            missing: missing_of(&io.cfg, &self.lufs.points),
            last: io.last.clone(),
        })
    }
}

#[cfg(test)]
#[path = "happening/tests.rs"]
mod tests;
