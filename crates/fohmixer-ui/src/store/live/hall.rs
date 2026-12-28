//! A recording played in the hall (#344): the hub's word on it, which the
//! review's page and the mixer's foot read, and what the review's page asks
//! for. It holds for the socket it came on: the next hello tells it again.

use fohmixer_proto::client::ClientMsg;
use fohmixer_proto::review::hall::{HallAsk, HallState};
use leptos::prelude::*;

use super::LiveStore;

impl LiveStore {
    /// Asks for the hall, or for something else in it.
    pub fn ask_hall(self, ask: HallAsk) {
        self.send(&ClientMsg::Hall(ask));
    }

    /// The hub plays a recording in the hall for this page. It must hear the
    /// page all the time then, so the page never goes idle for no touch.
    pub(super) fn holds_hall(self) -> bool {
        let mine = |hall: &Option<HallState>| hall.as_ref().is_some_and(|hall| hall.mine);
        self.hall.try_with_untracked(mine).unwrap_or(false)
    }
}
