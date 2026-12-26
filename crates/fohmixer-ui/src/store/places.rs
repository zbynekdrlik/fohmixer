//! An instance that is back while the page still shows a layout from before
//! (#329, pure): a layout names a strip by its track number, and after a
//! Live opened another set (or smixer took its place) those numbers may be
//! other strips'. The hub says with an online instance which layout its
//! places are in; until the page shows that one the instance stays offline
//! here, its values wait, and a write to it stays with the page. The page
//! has the layout a request later, so this takes some tens of ms.

use std::collections::BTreeMap;

use fohmixer_proto::client::{ClientMsg, ValueItem};

use super::InstanceView;

/// A layout that is not on screen this long after it was asked for (the
/// request failed or hangs) is asked for again while the hub is there:
/// writing by the old numbers would reach a neighbour, and never asking
/// again would lock the faders.
pub const LAYOUT_RETRY_MS: u64 = 2_000;

/// The instances the page has as offline (one that waits is among them):
/// when the layout on screen becomes another one, their open writes name
/// strips of the layout before.
pub fn offline(all: &BTreeMap<String, InstanceView>) -> Vec<String> {
    named(all, false)
}

/// The instances the page has as online.
pub fn online(all: &BTreeMap<String, InstanceView>) -> Vec<String> {
    named(all, true)
}

fn named(all: &BTreeMap<String, InstanceView>, online: bool) -> Vec<String> {
    all.iter()
        .filter(|(_, view)| view.online == online)
        .map(|(name, _)| name.clone())
        .collect()
}

/// An instance whose layout the page does not show yet.
#[derive(Debug, Clone, PartialEq)]
pub struct Waiting {
    pub name: String,
    pub view: InstanceView,
    /// The layout its places are in.
    rev: u64,
    /// What came for it meanwhile, each key's last.
    items: BTreeMap<String, ValueItem>,
}

impl Waiting {
    /// Its values, for the layout that is there now.
    pub fn into_items(self) -> impl Iterator<Item = ValueItem> {
        self.items.into_values()
    }
}

/// The instances that wait for their layout.
#[derive(Debug, Default)]
pub struct Places {
    waiting: Vec<Waiting>,
}

impl Places {
    /// `name`'s new state `view`: whether it waits. `missing` is the layout
    /// its places are in when it comes back online and the page still shows
    /// an older one; any other state is taken at once and ends the wait.
    pub fn waits(&mut self, name: &str, view: &InstanceView, missing: Option<u64>) -> bool {
        let before = self.waiting.iter().position(|w| w.name == name);
        let before = before.map(|at| self.waiting.remove(at));
        let Some(rev) = missing else {
            return false;
        };
        self.waiting.push(Waiting {
            name: name.to_string(),
            view: view.clone(),
            rev,
            items: before.map(|w| w.items).unwrap_or_default(),
        });
        true
    }

    /// Whether any instance waits.
    pub fn any(&self) -> bool {
        !self.waiting.is_empty()
    }

    /// A value for `instance`'s key: kept when it waits, else given back.
    pub fn keep(&mut self, instance: Option<&str>, item: ValueItem) -> Option<ValueItem> {
        let waiting = self
            .waiting
            .iter_mut()
            .find(|w| Some(w.name.as_str()) == instance);
        let Some(waiting) = waiting else {
            return Some(item);
        };
        waiting.items.insert(item.sub.clone(), item);
        None
    }

    /// Whether `msg` writes to an instance that waits: a write by the old
    /// numbers.
    pub fn holds(&self, msg: &ClientMsg) -> bool {
        let waits = |instance: &str| self.waiting.iter().any(|w| w.name == instance);
        match msg {
            ClientMsg::Set { instance, .. } => waits(instance),
            ClientMsg::Sets { sets } => sets.iter().any(|s| waits(&s.instance)),
            _ => false,
        }
    }

    /// Layout `rev` is on screen: the instances whose places it has.
    pub fn known(&mut self, rev: u64) -> Vec<Waiting> {
        let (known, waiting) = std::mem::take(&mut self.waiting)
            .into_iter()
            .partition(|w| w.rev <= rev);
        self.waiting = waiting;
        known
    }

    /// The socket closed: the hub says every instance's state again.
    pub fn closed(&mut self) {
        self.waiting.clear();
    }
}

#[cfg(test)]
mod tests;
