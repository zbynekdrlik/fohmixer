//! A store of a recording (#320): the review's strips read it as they read
//! Live's, and it is never started, so it has no socket and nothing a strip
//! could do reaches Live.

use fohmixer_proto::client::LufsItem;
use fohmixer_proto::colors::ColorsDoc;
use leptos::prelude::*;

use super::LiveStore;
use crate::binding::SubSpec;
use crate::store::Slot;

impl LiveStore {
    /// What stood in `spec` at the moment shown.
    pub fn stood(self, spec: &SubSpec, slot: Slot) {
        let _ = self.slot_signal(&spec.key()).try_set(slot);
    }

    /// The strips' colours.
    pub fn painted(self, doc: ColorsDoc) {
        let _ = self.colors.try_update(|colors| colors.put(doc));
    }

    /// How loud the strips were at the moment shown.
    pub fn sounded(self, items: Vec<LufsItem>) {
        let _ = self.lufs.try_update(|lufs| lufs.put(items));
    }
}
