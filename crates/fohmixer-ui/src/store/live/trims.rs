//! The input trims' read and write (#319): `GET /api/trim/days` with the
//! page's token into `LiveStore.trim_days`, and `set_trim`, sent with an id
//! as the sectors' requests are, so the hub's `result` or `error` reaches
//! its `done`. The hub writes Live and reads the value back before it
//! answers; the new value itself comes with its next `trims`.

use fohmixer_proto::client::ClientMsg;
use leptos::prelude::*;

use super::{LiveStore, ResultFn};
use crate::behave::trim::{DAYS_URL, days_answer};
use crate::{dom, net};

impl LiveStore {
    /// Reads the kept services and changes; an answer that cannot be read
    /// is logged and leaves the last ones.
    pub fn read_trim_days(self) {
        leptos::task::spawn_local(async move {
            let answer = net::fetch_text("GET", DAYS_URL, Some(&self.token()), None).await;
            match answer.and_then(|(status, body)| days_answer(status, &body)) {
                Ok(days) => {
                    dom::log(&format!(
                        "trim days: {} services, {} changes",
                        days.lines.len(),
                        days.changes.len()
                    ));
                    let _ = self.trim_days.try_set(days);
                }
                Err(why) => dom::log(&format!("trim days not read: {why}")),
            }
        });
    }

    /// Writes the trim `device` of a mic. Whether the socket took it.
    pub fn set_trim(
        self,
        (instance, target): (String, String),
        device: String,
        tenths: i16,
        done: ResultFn,
    ) -> bool {
        dom::log(&format!(
            "set trim: {instance} {target} {device} to {tenths} tenths"
        ));
        self.sector_request(
            |id| ClientMsg::SetTrim {
                id,
                instance,
                target,
                device,
                tenths,
            },
            Some(done),
        )
    }
}
