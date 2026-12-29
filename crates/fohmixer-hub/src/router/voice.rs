//! The router's half of the preacher's recording (#360, `crate::voice`):
//! every page is told how it stands, at attach and at each change, only with
//! `[voice]` (a page without it has no key `REC VOICE`).

use fohmixer_proto::client::ServerMsg;
use fohmixer_proto::voice::VoiceState;
use tokio::time::Instant;

use super::Router;
use crate::outbox::Outbox;
use crate::voice::Now;

impl Router {
    /// The router of a hub with `[voice]`.
    #[must_use]
    pub fn with_voice(mut self) -> Self {
        self.voice = Some(Now::default());
        self
    }

    /// How it stands now; none without `[voice]`.
    pub(super) fn voice_status(&self) -> Option<VoiceState> {
        self.voice.map(|now| now.state(Instant::now()))
    }

    pub(super) fn voice_attach(&self, outbox: &Outbox) {
        if let Some(state) = self.voice_status() {
            outbox.reply(ServerMsg::Voice(state));
        }
    }

    pub(super) fn voice_told(&mut self, now: Now) {
        self.voice = Some(now);
        for outbox in self.clients.values() {
            self.voice_attach(outbox);
        }
    }
}
