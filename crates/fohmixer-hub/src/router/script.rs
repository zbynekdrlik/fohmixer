//! The router's part of `script missing` (#184 PR D, spec §6.5): the
//! script watch's verdict on a local instance (`crate::script_watch`) is
//! kept, told to every page with the instance's state
//! (`ServerMsg::Instance.script_missing`), shown in `/api/status` and
//! recorded once per change (`script`, warn class) with one log line. Also
//! a mixer's own word that it does not play (#385), kept, recorded and told
//! the same way.

use serde_json::{Value, json};

use super::Router;
use crate::script_watch::change_line;

/// The `script` record's fields.
pub(super) fn script_fields(instance: &str, missing: bool) -> Value {
    json!({"instance": instance, "missing": missing})
}

/// The `mixer` record's fields (#385): why it does not play, none when it
/// plays or is away.
pub(super) fn mixer_fields(instance: &str, not_playing: Option<&str>) -> Value {
    json!({"instance": instance, "not_playing": not_playing})
}

/// Whether an instance is told and shown `script_missing`: only while it
/// is offline (the watch's verdict trails a connect by up to one look).
pub fn shown(online: bool, missing: bool) -> bool {
    !online && missing
}

impl Router {
    /// The watch says `instance`'s script is (no longer) missing: kept,
    /// recorded and told only when it changes the kept verdict, and only
    /// for an instance of this hub.
    pub(super) fn script_verdict(&mut self, instance: &str, missing: bool) {
        if !self.live.contains_key(instance) {
            return;
        }
        let changed = if missing {
            self.script_missing.insert(instance.to_string())
        } else {
            self.script_missing.remove(instance)
        };
        if !changed {
            return;
        }
        self.io
            .events
            .record("script", script_fields(instance, missing));
        tracing::warn!(instance, missing, "{}", change_line(missing));
        self.broadcast_instance(instance);
    }

    /// The mixer `instance` is there and does not play (`why`), or plays
    /// again or is away (#385).
    pub(super) fn mixer_plays(&mut self, instance: &str, why: Option<String>) {
        self.io
            .events
            .record("mixer", mixer_fields(instance, why.as_deref()));
        match why {
            Some(why) => self.not_playing.insert(instance.to_string(), why),
            None => self.not_playing.remove(instance),
        };
        self.broadcast_instance(instance);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use fohmixer_proto::client::ServerMsg;
    use tokio::sync::mpsc;

    use super::super::tests::{attach, offline_router, records, status};
    use super::super::{Router, RouterIo, RouterMsg};
    use crate::events::EventLog;
    use crate::live::client::LiveHandle;
    use crate::rules::HubState;

    fn instance(script_missing: bool) -> ServerMsg {
        ServerMsg::Instance {
            name: "band".into(),
            online: false,
            busy: false,
            set_name: String::new(),
            script_missing,
            smixer: false,
            not_playing: None,
            layout: None,
        }
    }

    fn verdict(instance: &str, missing: bool) -> RouterMsg {
        RouterMsg::ScriptMissing {
            instance: instance.into(),
            missing,
        }
    }

    #[tokio::test]
    async fn a_missing_script_is_told_recorded_and_shown_once_per_change() {
        let dir = tempfile::tempdir().unwrap();
        let (mut router, _rx, events) = offline_router(dir.path());
        let page = attach(&mut router, 1);
        let _ = page.take();
        let _ = records(&events);
        assert!(router.handle(verdict("band", true)));
        assert_eq!(page.take().unwrap(), vec![instance(true)]);
        let written = records(&events);
        assert_eq!(written.len(), 1);
        assert_eq!(written[0]["ev"], "script");
        assert_eq!(written[0]["instance"], "band");
        assert_eq!(written[0]["missing"], true);
        assert!(crate::events::is_warn(&written[0]));
        assert!(status(&mut router).script_missing.contains("band"));
        // A page attached now hears it too.
        let late = attach(&mut router, 2);
        assert!(late.take().unwrap().contains(&instance(true)));
        // The same verdict again: nothing.
        assert!(router.handle(verdict("band", true)));
        assert_eq!(page.take().unwrap_or_default(), Vec::<ServerMsg>::new());
        assert!(records(&events).is_empty());
        // Back: told and recorded, gone from the status.
        assert!(router.handle(verdict("band", false)));
        assert_eq!(page.take().unwrap(), vec![instance(false)]);
        let written = records(&events);
        assert_eq!(written.len(), 1);
        assert_eq!(written[0]["missing"], false);
        assert!(status(&mut router).script_missing.is_empty());
        assert!(router.handle(verdict("band", false)));
        assert_eq!(page.take().unwrap_or_default(), Vec::<ServerMsg>::new());
        assert!(records(&events).is_empty());
    }

    #[tokio::test]
    async fn a_page_is_told_that_a_mixer_is_no_live() {
        // #379: it says to start Live only for a Live (`instance` above).
        let dir = tempfile::tempdir().unwrap();
        let (mixer, _requests, _shared) = LiveHandle::without_script("mbc");
        let (tx, _rx) = mpsc::unbounded_channel();
        let (events, _records) = EventLog::channel(16);
        let mut router = Router::new(
            BTreeMap::from([("mbc".to_string(), mixer)]),
            HubState::default(),
            dir.path().to_path_buf(),
            RouterIo { tx, events },
        );
        let told = attach(&mut router, 1).take().unwrap();
        let told = told.iter().find_map(|msg| match msg {
            ServerMsg::Instance { name, smixer, .. } => Some((name.as_str(), *smixer)),
            _ => None,
        });
        assert_eq!(told, Some(("mbc", true)));
    }

    #[tokio::test]
    async fn a_mixer_that_does_not_play_is_told_with_its_own_reason() {
        // #385.
        let dir = tempfile::tempdir().unwrap();
        let (mut router, _rx, events) = offline_router(dir.path());
        let page = attach(&mut router, 1);
        let _ = page.take();
        let _ = records(&events);
        let why = || Some("no sound card".to_string());
        let told = |not_playing| ServerMsg::Instance {
            name: "band".into(),
            online: false,
            busy: false,
            set_name: String::new(),
            script_missing: false,
            smixer: false,
            not_playing,
            layout: None,
        };
        for because in [why(), None] {
            assert!(router.handle(RouterMsg::Live {
                instance: "band".into(),
                event: crate::live::client::LiveEvent::NotPlaying(because.clone()),
            }));
            assert_eq!(page.take().unwrap(), vec![told(because.clone())]);
            // A page attached now hears it too.
            let late = attach(&mut router, 2);
            assert!(late.take().unwrap().contains(&told(because.clone())));
            let written = records(&events);
            let mixer: Vec<_> = written.iter().filter(|r| r["ev"] == "mixer").collect();
            assert_eq!(mixer.len(), 1);
            assert_eq!(mixer[0]["instance"], "band");
            assert_eq!(mixer[0]["not_playing"], serde_json::json!(because));
        }
    }

    #[test]
    fn script_missing_is_shown_only_while_offline() {
        assert!(super::shown(false, true));
        assert!(!super::shown(true, true));
        assert!(!super::shown(false, false));
        assert!(!super::shown(true, false));
    }

    #[tokio::test]
    async fn an_instance_the_hub_does_not_hold_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let (mut router, _rx, events) = offline_router(dir.path());
        let page = attach(&mut router, 1);
        let _ = page.take();
        let _ = records(&events);
        assert!(router.handle(verdict("mbc", true)));
        assert_eq!(page.take().unwrap_or_default(), Vec::<ServerMsg>::new());
        assert!(records(&events).is_empty());
        assert!(status(&mut router).script_missing.is_empty());
    }
}
