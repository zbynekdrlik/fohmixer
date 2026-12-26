//! A recording's history read back (#320): what stood at any moment of the
//! file. Every fader and mute is a [`Track`] of its steps; a value holds
//! from its step to the next one.

use std::collections::BTreeMap;

use serde::de::DeserializeOwned;
use serde_json::Value;

use super::{
    REVIEW_FORMAT, ReviewHead, ReviewLine, ReviewMark, ReviewPart, ReviewPlace, ReviewState,
    ReviewTrack,
};
use crate::layout::StripKind;

/// One value from `t` ms on; none: not known.
#[derive(Debug, Clone, PartialEq)]
pub struct Step<T> {
    pub t: u64,
    pub v: Option<T>,
    /// Who made it (`super::ReviewChange::by`); none: it stood so when the
    /// file, or the strips' list, began.
    pub by: Option<String>,
}

/// A value's steps, by their time.
#[derive(Debug, Clone, PartialEq)]
pub struct Track<T>(Vec<Step<T>>);

impl<T: Copy + PartialEq> Track<T> {
    fn from(t: u64, v: Option<T>) -> Self {
        Self(vec![Step { t, v, by: None }])
    }

    fn put(&mut self, t: u64, v: Option<T>, by: Option<String>) {
        if self.0.last().is_none_or(|last| last.v != v) {
            self.0.push(Step { t, v, by });
        }
    }

    pub fn steps(&self) -> &[Step<T>] {
        &self.0
    }

    /// The steps that made a value: none that only says it is not known (its
    /// Live went away), nor the one that tells the same value again after that.
    pub fn made(&self) -> impl Iterator<Item = &Step<T>> {
        let mut last = None;
        self.0.iter().filter(move |step| {
            let made = step.v.is_some() && step.v != last;
            last = step.v.or(last);
            made
        })
    }

    /// The step `t` stands in; none before the first.
    pub fn step(&self, t: u64) -> Option<&Step<T>> {
        let next = self.0.partition_point(|step| step.t <= t);
        self.0.get(next.checked_sub(1)?)
    }

    pub fn at(&self, t: u64) -> Option<T> {
        self.step(t)?.v
    }

    /// As [`Self::at`], over a time it was not known by the value before
    /// it: a Live whose connection broke kept its faders.
    pub fn held(&self, t: u64) -> Option<T> {
        let next = self.0.partition_point(|step| step.t <= t);
        self.0[..next].iter().rev().find_map(|step| step.v)
    }
}

/// A fader and its mute.
#[derive(Debug, Clone, PartialEq)]
pub struct Values {
    pub volume: Track<f64>,
    pub mute: Track<bool>,
}

impl Values {
    fn from(t: u64, state: &ReviewState) -> Self {
        Self {
            volume: Track::from(t, state.volume),
            mute: Track::from(t, state.mute),
        }
    }

    /// The whole state told again.
    fn stand(&mut self, t: u64, state: &ReviewState) {
        self.volume.put(t, state.volume, None);
        self.mute.put(t, state.mute, None);
    }

    fn change(&mut self, t: u64, part: ReviewPart, v: &Value, by: &str) {
        let by = Some(by.to_string());
        match part {
            ReviewPart::Volume => self.volume.put(t, v.as_f64(), by),
            ReviewPart::Mute => self.mute.put(t, v.as_bool(), by),
        }
    }
}

/// A strip over the whole file.
#[derive(Debug, Clone, PartialEq)]
pub struct Strip {
    pub instance: String,
    /// The label the page shows.
    pub label: String,
    /// Its track by name, the last one known.
    pub track: Option<String>,
    pub kind: StripKind,
    pub values: Values,
}

/// The whole history of a recording.
#[derive(Debug, Clone, PartialEq)]
pub struct History {
    pub head: ReviewHead,
    /// Every mark, the head's first: for [`super::position`].
    pub marks: Vec<ReviewMark>,
    /// The tracks of the mix's way, as `head.path` lists them.
    pub path: Vec<Values>,
    /// Every strip there was, in the order it first came.
    pub strips: Vec<Strip>,
    /// How loud the second that ends there was, dBFS.
    pub rms: Vec<(u64, f64)>,
    /// From when the sound was lost, and for how long, ms.
    pub holes: Vec<(u64, u64)>,
}

impl History {
    /// Reads a history's text; none when its first line is none of ours. A
    /// line that does not parse (cut off) is left out.
    pub fn read(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        let head: ReviewHead = parsed(lines.next()?)?;
        if head.v != REVIEW_FORMAT {
            return None;
        }
        let mut lines: Vec<ReviewLine> = lines.filter_map(parsed).collect();
        // The sound's lines are written behind the others.
        lines.sort_by_key(|line| line.t);
        let mut history = Self {
            marks: vec![head.mark.clone()],
            path: head
                .path
                .iter()
                .map(|way| Values::from(0, &way.state))
                .collect(),
            strips: Vec::new(),
            rms: Vec::new(),
            holes: Vec::new(),
            head,
        };
        let first = history.head.strips.clone();
        let mut list = history.renew(0, &first);
        for line in &lines {
            if let Some(strips) = &line.strips {
                list = history.renew(line.t, strips);
            }
            history.hear(line, &list);
        }
        Some(history)
    }

    /// The strips' list from `t` on: which strip each of its places is. One
    /// that is in it no more is not known from there.
    fn renew(&mut self, t: u64, list: &[ReviewTrack]) -> Vec<usize> {
        // Two strips may have one label: the first is the first again.
        let mut taken: BTreeMap<(&str, &str), usize> = BTreeMap::new();
        let mut places = Vec::with_capacity(list.len());
        for one in list {
            let nth = taken.entry((&one.instance, &one.label)).or_default();
            let known = self
                .strips
                .iter()
                .enumerate()
                .filter(|(_, s)| s.instance == one.instance && s.label == one.label)
                .map(|(at, _)| at)
                .nth(*nth);
            *nth += 1;
            let at = known.unwrap_or(self.strips.len());
            match self.strips.get_mut(at) {
                Some(strip) => {
                    strip.values.stand(t, &one.state);
                    if one.track.is_some() {
                        strip.track.clone_from(&one.track);
                    }
                }
                None => self.strips.push(Strip {
                    instance: one.instance.clone(),
                    label: one.label.clone(),
                    track: one.track.clone(),
                    kind: one.kind,
                    values: Values::from(t, &one.state),
                }),
            }
            places.push(at);
        }
        for (at, strip) in self.strips.iter_mut().enumerate() {
            if !places.contains(&at) {
                strip.values.stand(t, &ReviewState::default());
            }
        }
        places
    }

    fn hear(&mut self, line: &ReviewLine, list: &[usize]) {
        self.marks.extend(line.marks.iter().cloned());
        self.rms.extend(line.rms.map(|db| (line.t, db)));
        self.holes.extend(line.hole_ms.map(|ms| (line.t, ms)));
        for change in &line.c {
            let values = match change.at {
                ReviewPlace::Path(at) => self.path.get_mut(at),
                ReviewPlace::Strip(at) => list
                    .get(at)
                    .and_then(|at| self.strips.get_mut(*at))
                    .map(|strip| &mut strip.values),
            };
            if let Some(values) = values {
                values.change(line.t, change.p, &change.v, &change.by);
            }
        }
    }
}

fn parsed<T: DeserializeOwned>(line: &str) -> Option<T> {
    serde_json::from_str(line).ok()
}

#[cfg(test)]
#[path = "history/tests.rs"]
mod tests;
