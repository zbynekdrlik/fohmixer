//! What the hub knows of each input trim (#319): pure, kept in
//! `<data>/trim/known.json`. A value written through the LOM does not mark
//! the set as changed, so a set opened again can bring an older trim back;
//! the last value known tells.
//!
//! - [`KnownTrims::closed`]: the script said the set goes (another one is
//!   loaded, or Live closes); a connection that only dropped says nothing.
//! - [`KnownTrims::opened`]: the first value of a connection. Another one
//!   than known is the set's change, and the value it had stands as `was`
//!   until somebody sets the trim.
//! - [`KnownTrims::turned`]: turned in Live by hand; Live itself knows that
//!   the set has to be saved.
//! - [`KnownTrims::written`]: written by a page; the set has to be saved
//!   (`unsaved`) until it was opened again. Writing the value it has takes
//!   it as it is: `was` goes. Which value the set holds is known after the
//!   first write only: nothing tells the hub of a save between two.

use fohmixer_proto::trim::{ChangeBy, TrimChange, Unsaved};
use serde::{Deserialize, Serialize};

/// One trim: the mic's Live set and label, and its device's name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrimId<'a> {
    pub instance: &'a str,
    pub label: &'a str,
    pub device: &'a str,
}

/// What is known of one trim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Known {
    pub instance: String,
    pub label: String,
    pub device: String,
    pub tenths: i16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub was: Option<i16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unsaved: Option<Unsaved>,
    /// The last change (UTC ms).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed: Option<i64>,
    /// Its set was closed since the last value heard.
    #[serde(default)]
    pub closed: bool,
}

impl Known {
    fn is(&self, id: &TrimId<'_>) -> bool {
        self.instance == id.instance && self.label == id.label && self.device == id.device
    }

    /// The change to `now` at `ms`, none when it has that value; the value
    /// is taken.
    fn change(&mut self, now: i16, ms: i64, by: ChangeBy) -> Option<TrimChange> {
        let old = std::mem::replace(&mut self.tenths, now);
        if old == now {
            return None;
        }
        self.changed = Some(ms);
        Some(TrimChange {
            ms,
            instance: self.instance.clone(),
            label: self.label.clone(),
            device: self.device.clone(),
            old,
            new: now,
            by,
        })
    }
}

/// Every trim known.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct KnownTrims(Vec<Known>);

impl KnownTrims {
    pub fn get(&self, id: &TrimId<'_>) -> Option<&Known> {
        self.0.iter().find(|k| k.is(id))
    }

    /// The trim's entry; a new one has the value `now`.
    fn entry(&mut self, id: &TrimId<'_>, now: i16) -> &mut Known {
        let at = self.0.iter().position(|k| k.is(id)).unwrap_or_else(|| {
            self.0.push(Known {
                instance: id.instance.to_string(),
                label: id.label.to_string(),
                device: id.device.to_string(),
                tenths: now,
                was: None,
                unsaved: None,
                changed: None,
                closed: false,
            });
            self.0.len() - 1
        });
        &mut self.0[at]
    }

    /// The Live set of `instance` goes. Whether a trim of it is known.
    pub fn closed(&mut self, instance: &str) -> bool {
        let mut any = false;
        for known in self.0.iter_mut().filter(|k| k.instance == instance) {
            known.closed = true;
            any = true;
        }
        any
    }

    /// The first value of a connection.
    pub fn opened(&mut self, id: &TrimId<'_>, now: i16, ms: i64) -> Option<TrimChange> {
        let known = self.entry(id, now);
        let again = std::mem::take(&mut known.closed);
        let change = known.change(now, ms, ChangeBy::Set);
        if again || change.is_some() {
            known.unsaved = None;
        }
        if let Some(change) = &change {
            known.was = known.was.or(Some(change.old)).filter(|was| *was != now);
        }
        change
    }

    /// Turned by hand in Live.
    pub fn turned(&mut self, id: &TrimId<'_>, now: i16, ms: i64) -> Option<TrimChange> {
        let known = self.entry(id, now);
        let change = known.change(now, ms, ChangeBy::Live)?;
        known.was = None;
        known.unsaved = None;
        Some(change)
    }

    /// Written by a page.
    pub fn written(&mut self, id: &TrimId<'_>, now: i16, ms: i64) -> Option<TrimChange> {
        let known = self.entry(id, now);
        known.was = None;
        let change = known.change(now, ms, ChangeBy::Page)?;
        let old = known.unsaved.is_none().then_some(change.old);
        known.unsaved = Some(Unsaved { ms, old });
        Some(change)
    }
}

#[cfg(test)]
#[path = "known_tests.rs"]
mod tests;
