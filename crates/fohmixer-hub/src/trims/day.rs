//! `fohmixer-hub trim-day` (#319): a past day's kept lines built once from
//! its second-by-second readings (`<data>/lufs/lufs-YYYY-MM-DD.jsonl`), so
//! the long history has the services from before the hub kept it.
//!
//! - Those files do not say whether a track passed its input, so the
//!   window given decides which seconds are the service (its set's
//!   transport and the level count as ever, `rules/lufs/verdict.rs`).
//! - They name a mic by its track's place only: its label comes from the
//!   same day's event log (the `lufs` `state` records, kept 60 days). A
//!   point whose state is `plain` has no target and is no mic.
//! - The trim of that day is unknown and stays so.
//! - A day that has lines already is refused: nothing is written over.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, bail, ensure};
use fohmixer_proto::trim::{KeptLine, MicLine, text};
use serde_json::Value;

use super::{FOLDER, day_path, kept_lines, put};
use crate::day_files::{self, UtcDate};
use crate::rules::lufs::history::{HOLE, MINUTE_MS, MinuteLine, SetSlots, playing_of, song_number};
use crate::rules::lufs::verdict::{Judge, Mic, counts};

pub const USAGE: &str = "trim-day <YYYY-MM-DD> <HH:MM> <HH:MM> [--target <LUFS>] [--readings <folder>]   (the times in UTC)";
/// The mics' agreed target.
const GOAL: i8 = -25;
const DAY_MS: i64 = 86_400_000;

/// What the command asks: the day, the service's window (UTC ms, its end
/// left out), the target and another folder of the readings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    pub day: UtcDate,
    pub from: i64,
    pub to: i64,
    pub goal: i8,
    pub readings: Option<PathBuf>,
}

/// `HH:MM` as ms of the day (24:00 is its end).
fn time_of_day(text: &str) -> Option<i64> {
    let (h, m) = text.split_once(':')?;
    let digits = |t: &str| t.len() == 2 && t.bytes().all(|b| b.is_ascii_digit());
    if !digits(h) || !digits(m) {
        return None;
    }
    let (h, m): (i64, i64) = (h.parse().ok()?, m.parse().ok()?);
    let ms = (h * 60 + m) * MINUTE_MS;
    (m < 60 && ms <= DAY_MS).then_some(ms)
}

/// The command's words.
pub fn ask(words: &[&str]) -> Result<Ask, String> {
    let usage = || format!("usage: fohmixer-hub {USAGE}");
    let [day, from, to, options @ ..] = words else {
        return Err(usage());
    };
    let day = day_files::parse_ymd(day).ok_or_else(|| format!("no day: {day:?}"))?;
    let start = day
        .midnight()
        .assume_utc()
        .unix_timestamp()
        .saturating_mul(1000);
    let at = |text: &str| {
        time_of_day(text)
            .map(|ms| start + ms)
            .ok_or_else(|| format!("no time: {text:?}"))
    };
    let mut ask = Ask {
        day,
        from: at(from)?,
        to: at(to)?,
        goal: GOAL,
        readings: None,
    };
    if ask.to <= ask.from {
        return Err("the window ends before it starts".to_string());
    }
    for option in options.chunks(2) {
        match option {
            ["--target", lufs] => {
                ask.goal = lufs
                    .parse()
                    .map_err(|_| format!("no whole LUFS: {lufs:?}"))?;
            }
            ["--readings", folder] => ask.readings = Some(PathBuf::from(folder)),
            _ => return Err(usage()),
        }
    }
    Ok(ask)
}

/// The day's mics by instance and track place, from the text of its event
/// log: each input point's label, the last one said. A readout has a target
/// too but is no mic; a record from before 2.2.0 does not tell them apart
/// (the set of the one readout there is never played then).
pub fn labels(events: &str) -> BTreeMap<(String, String), String> {
    let mut labels = BTreeMap::new();
    for line in events.lines().filter(|l| l.contains(r#""state""#)) {
        let Ok(record) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let word = |key: &str| record.get(key).and_then(Value::as_str);
        if word("ev") != Some("lufs") || word("what") != Some("state") {
            continue;
        }
        let readout = record.get("mic") == Some(&Value::Bool(false));
        if readout || !matches!(word("state"), Some("in" | "off")) {
            continue;
        }
        if let (Some(instance), Some(target), Some(label)) =
            (word("instance"), word("target"), word("label"))
        {
            labels.insert(
                (instance.to_string(), target.to_string()),
                label.to_string(),
            );
        }
    }
    labels
}

/// The day's kept lines from the text of its second-by-second file.
pub fn lines(
    ask: &Ask,
    readings: &str,
    labels: &BTreeMap<(String, String), String>,
) -> Vec<MicLine> {
    let mut judge = Judge::default();
    judge.begin(&day_files::ymd(ask.day));
    for minute in readings.lines().filter_map(MinuteLine::parse) {
        for point in &minute.points {
            let place = (point.instance.clone(), point.target.clone());
            let Some(label) = labels.get(&place) else {
                continue;
            };
            let mic = Mic {
                instance: &point.instance,
                target: &point.target,
                label,
                goal: ask.goal,
            };
            let Some(slots) = minute.slots(&point.instance, &point.target) else {
                continue;
            };
            let set = set_of(&minute, &point.instance);
            for (i, slot) in (0_i64..).zip(&slots) {
                let ms = minute.m + i * 1000;
                if ms < ask.from || ms >= ask.to {
                    continue;
                }
                let at = |slots: &[i16]| slots.get(i as usize).copied().unwrap_or(HOLE);
                let reading = Some(*slot).filter(|s| *s != HOLE);
                let Some(reading) = counts(playing_of(at(&set.plays)), true, reading) else {
                    continue;
                };
                let song = song_number(at(&set.songs)).map(|n| {
                    let name = set.names.get(&n).map_or("", String::as_str);
                    (n, name)
                });
                judge.second(&mic, ms, reading, song);
            }
        }
    }
    judge.lines()
}

/// The minute of a point's Live set; empty for a line that has none.
fn set_of(minute: &MinuteLine, instance: &str) -> SetSlots {
    minute
        .set_slots(instance)
        .map(|(plays, songs, names)| SetSlots {
            plays,
            songs,
            names: names.clone(),
        })
        .unwrap_or_default()
}

/// What a line says on the terminal.
fn told(line: &MicLine) -> String {
    let level = line.level.map_or("-".to_string(), text);
    let off = line.off.map_or("no verdict".to_string(), |off| {
        format!("{off:+} dB to the target {}", line.goal)
    });
    format!("{}: {level} LUFS, {off}, {} s", line.label, line.secs)
}

/// Builds the day and writes its file; what was written, a mic a line.
pub fn run(data: &Path, ask: &Ask) -> anyhow::Result<String> {
    let dir = data.join(FOLDER);
    let day = day_files::ymd(ask.day);
    let kept = match std::fs::read_to_string(day_path(&dir, ask.day)) {
        Ok(text) => kept_lines(&text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(error).context("the day's kept file cannot be read"),
    };
    ensure!(
        !kept.iter().any(|line| matches!(line, KeptLine::Mic(_))),
        "{day} has its lines already; nothing is written"
    );
    let read = |path: PathBuf| {
        std::fs::read_to_string(&path).with_context(|| format!("cannot read {}", path.display()))
    };
    let folder = ask
        .readings
        .clone()
        .unwrap_or_else(|| data.join(crate::lufs_history::FOLDER));
    let readings = read(folder.join(day_files::file_name(crate::lufs_history::STEM, ask.day)))?;
    let events = read(data.join("logs").join(crate::events::file_name(ask.day)))?;
    let labels = labels(&events);
    if labels.is_empty() {
        bail!("the event log of {day} names no mic");
    }
    let lines = lines(ask, &readings, &labels);
    if lines.is_empty() {
        bail!("no mic was sung long enough in that window of {day}");
    }
    let said: Vec<String> = lines.iter().map(told).collect();
    put(
        &dir,
        ask.day,
        lines.into_iter().map(KeptLine::Mic).collect(),
    )?;
    Ok(said.join("\n"))
}

#[cfg(test)]
#[path = "day_tests.rs"]
mod tests;
