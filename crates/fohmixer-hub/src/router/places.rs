//! An instance is online for the pages only once its strips' places are
//! known (#329). A served layout names a strip by its track number. After a
//! connect those numbers may be other strips': smixer took Live's place, or
//! Live opened another set. The marker keeper reads where the strips are and
//! the layout follows, about a second later; until then the pages are told
//! that the instance is offline, get none of its values, and their writes to
//! it are refused, and after it until the page says it shows that layout
//! (`shows`): a write on its way crosses the news. The hub's own clients
//! (the rules, the keepers, the recordings) know the state from the keeper
//! itself and are not touched.
//!
//! The hold ends with the read (REVERB's track-list window closes at the
//! same two places) or, when no read comes, after [`PLACES_MAX_MS`]: a read
//! that fails must never lock the faders. A Live that is busy then (it is
//! still loading its set) takes no write anyway and the keeper waits for
//! it, so the hold goes on for as long again.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use fohmixer_proto::client::ValueItem;
use serde_json::{Value, json};

use super::retries::Due;
use super::{Router, RouterMsg};
use crate::live::subs::ClientId;

/// The longest a connect holds the pages back. The read and the layout's
/// quiet time took 0.9 s on the MBC computer (26.12.2026).
pub const PLACES_MAX_MS: u64 = 5_000;

/// The instances whose places are not known since their connect.
#[derive(Debug, Default)]
pub(super) struct Places {
    /// The hold's number and its start, by instance.
    open: BTreeMap<String, (u64, Instant)>,
    /// The last hold's number.
    last: u64,
    /// The layout each instance came back with, from its last hold's end.
    back_with: BTreeMap<String, u64>,
    /// The layout each page has on screen, as it said.
    shown: BTreeMap<ClientId, u64>,
}

impl Places {
    /// `instance` connected: its hold's number.
    fn hold(&mut self, instance: &str, now: Instant) -> u64 {
        self.last += 1;
        self.open.insert(instance.to_string(), (self.last, now));
        self.last
    }

    /// The hold of `instance` ends: when it began, none without one.
    pub(super) fn end(&mut self, instance: &str) -> Option<Instant> {
        self.open.remove(instance).map(|(_, since)| since)
    }

    /// Whether hold `number` of `instance` is still the one that runs.
    fn runs(&self, instance: &str, number: u64) -> bool {
        self.open.get(instance).is_some_and(|(n, _)| *n == number)
    }

    /// `instance` is back for the pages, its places in layout `rev`.
    pub(super) fn came_back(&mut self, instance: &str, rev: u64) {
        self.back_with.insert(instance.to_string(), rev);
    }

    /// `client` has layout `rev` on screen.
    pub(super) fn shows(&mut self, client: ClientId, rev: u64) {
        self.shown.insert(client, rev);
    }

    /// `client`'s connection ended.
    pub(super) fn left(&mut self, client: ClientId) {
        self.shown.remove(&client);
    }

    /// Whether a write of `client` to `instance` may name another strip: the
    /// places are being read, or the page still shows a layout from before
    /// the one the instance came back with (its write and the news crossed
    /// on the way). A client that never said what it shows is taken at its
    /// word.
    pub(super) fn refuses(&self, client: ClientId, instance: &str) -> bool {
        let behind = match (self.shown.get(&client), self.back_with.get(instance)) {
            (Some(shown), Some(back_with)) => shown < back_with,
            _ => false,
        };
        self.held(instance) || behind
    }

    /// Whether the pages wait for `instance`'s places.
    pub(super) fn held(&self, instance: &str) -> bool {
        self.open.contains_key(instance)
    }
}

/// The instance of a hub key (`instance|target|prop|display`).
fn instance_of(key: &str) -> &str {
    key.split('|').next().unwrap_or(key)
}

/// The `places` record's fields: the hold ended after `ms`; `late`: without
/// a read.
fn places_fields(instance: &str, ms: u128, late: bool) -> Value {
    json!({"instance": instance, "ms": ms as u64, "late": late})
}

/// Why a page's write to `instance` is refused meanwhile.
pub(super) fn held_message(instance: &str) -> String {
    format!("{instance} is back, its tracks are being read")
}

impl Router {
    /// `instance` connected: the pages wait until its strips' places are
    /// known. Without a layout no strip has one: the keeper follows no
    /// instance then, and one it does not follow is settled.
    pub(super) fn places_connected(&mut self, instance: &str) {
        if self.reverb_settled(instance) {
            return;
        }
        let number = self.places.hold(instance, Instant::now());
        self.places_wait(instance, number);
    }

    /// Hold `number` of `instance` is looked at again after
    /// [`PLACES_MAX_MS`].
    fn places_wait(&self, instance: &str, number: u64) {
        let tx = self.io.tx.clone();
        let instance = instance.to_string();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(PLACES_MAX_MS)).await;
            let _ = tx.send(RouterMsg::PlacesLate { instance, number });
        });
    }

    /// The keeper knows `instance`'s places, and the layout with them is
    /// served: the pages get it back.
    pub(super) fn places_known(&mut self, instance: &str) {
        self.places_end(instance, false);
    }

    /// Hold `number` of `instance` ran out.
    pub(super) fn places_late(&mut self, instance: &str, number: u64) {
        if !self.places.runs(instance, number) {
            return;
        }
        if self.retry_due(instance) == Due::Wait {
            self.places_wait(instance, number);
            return;
        }
        tracing::warn!(
            instance,
            "its tracks were not read in time: the pages get it back with the layout as it is"
        );
        self.places_end(instance, true);
    }

    fn places_end(&mut self, instance: &str, late: bool) {
        let Some(since) = self.places.end(instance) else {
            return;
        };
        let ms = since.elapsed().as_millis();
        self.places.came_back(instance, self.layout_rev);
        self.io
            .events
            .record("places", places_fields(instance, ms, late));
        self.broadcast_instance(instance);
        // What came meanwhile: each page's subscriptions, from the cache.
        for (client, item) in self.subs.cached_items(instance) {
            let Some(outbox) = self.clients.get(&client) else {
                continue;
            };
            // A meter key that carries a point's levels (#151 §3.4) never
            // gets Live's own value.
            outbox.value(match self.lufs_substituted(&item.sub) {
                Some(level) => ValueItem::value(&item.sub, json!(level), None),
                None => item,
            });
        }
    }

    /// Whether a value under hub key `key` may go to a page now.
    pub(super) fn page_gets(&self, key: &str) -> bool {
        !self.places.held(instance_of(key))
    }
}

#[cfg(test)]
#[path = "places/tests.rs"]
mod tests;
