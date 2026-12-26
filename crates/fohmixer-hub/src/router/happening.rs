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
    Happening, HappeningBand, HappeningScene, HappeningSource, HappeningStatus,
};
use fohmixer_proto::layout::LufsPoint;
use fohmixer_proto::songmap::{SongMap, song_at};
use serde_json::json;
use tokio::sync::watch;

use super::Router;
use crate::config::{HappeningCfg, HappeningStripCfg};
use crate::outbox::Outbox;
use crate::rules::happening::{Rule, sounds};
use crate::rules::lufs::Fader;

/// How often readers are told although nothing is new.
pub const EVERY_MS: u64 = 1000;

/// What the router keeps for it.
pub(super) struct HappeningIo {
    cfg: HappeningCfg,
    to: watch::Sender<Happening>,
    rule: Rule,
    last: Happening,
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

/// The point of a configured strip.
fn point_of<'a>(strip: &HappeningStripCfg, points: &'a [LufsPoint]) -> Option<&'a LufsPoint> {
    points
        .iter()
        .find(|p| p.instance == strip.instance && p.label == strip.label)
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
        let item = point.and_then(|p| {
            let is = |i: &&LufsItem| i.instance == p.instance && i.target == p.target;
            items.iter().find(is)
        });
        let fader = point.and_then(|p| faders.get(&(p.instance.clone(), p.target.clone())));
        HappeningSource {
            instance: strip.instance.clone(),
            label: strip.label.clone(),
            open: fader.and_then(|f| f.mute).map(|mute| !mute),
            sounds: sounds(item.and_then(|i| i.tenths)),
        }
    };
    strips.iter().map(source).collect()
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
        let last = Happening {
            since_ms: crate::events::now_ms(),
            ..Happening::default()
        };
        self.happening = Some(HappeningIo {
            cfg,
            to,
            rule: Rule::default(),
            last,
        });
        self
    }

    /// The configured strips the served layout has no loudness of.
    fn happening_missing(&self) -> Vec<String> {
        let Some(io) = &self.happening else {
            return Vec::new();
        };
        let strips = io.cfg.speech.iter().chain(&io.cfg.music);
        strips
            .filter(|strip| point_of(strip, &self.lufs.points).is_none())
            .map(|strip| format!("{} {}", strip.instance, strip.label))
            .collect()
    }

    /// A new layout's points are known.
    pub(super) fn happening_layout(&self) {
        let missing = self.happening_missing();
        if !missing.is_empty() {
            tracing::warn!(?missing, "[happening] names strips without a loudness");
        }
    }

    /// A page attached.
    pub(super) fn happening_attach(&self, outbox: &Outbox) {
        if let Some(io) = &self.happening {
            outbox.reply(message(&io.last));
        }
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
        let band = self.happening_band(&io.cfg.songs);
        let scene = self.scenes.last.as_ref().map(|s| HappeningScene {
            name: s.name.clone(),
            since_ms: s.at_ms as i64,
        });
        let Some(io) = &mut self.happening else {
            return;
        };
        let any = |list: &[HappeningSource]| list.iter().any(|s| s.sounds);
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
                       "band": state.band, "scene": state.scene.as_ref().map(|s| &s.name)}),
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
            missing: self.happening_missing(),
            last: io.last.clone(),
        })
    }
}

#[cfg(test)]
#[path = "happening/tests.rs"]
mod tests;
