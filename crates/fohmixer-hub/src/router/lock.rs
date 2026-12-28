//! The router's half of the Ableton sets' lock (#346, `crate::lock`): every
//! page is told who has them, at attach and at each change, only with
//! `[lock]` (a page without it has no LOCK key).

use fohmixer_proto::client::ServerMsg;
use fohmixer_proto::lock::LockView;

use super::Router;
use crate::outbox::Outbox;

impl Router {
    /// The router of a hub with `[lock]`: nobody knows yet.
    #[must_use]
    pub fn with_lock(mut self) -> Self {
        self.lock = Some(crate::lock::unknown());
        self
    }

    pub(super) fn lock_attach(&self, outbox: &Outbox) {
        if let Some(view) = &self.lock {
            outbox.reply(ServerMsg::Lock(view.clone()));
        }
    }

    pub(super) fn lock_told(&mut self, view: LockView) {
        for outbox in self.clients.values() {
            outbox.reply(ServerMsg::Lock(view.clone()));
        }
        self.lock = Some(view);
    }
}
