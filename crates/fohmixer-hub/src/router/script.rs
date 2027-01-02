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

/// The `smixer` record's fields (#314): the instance is smixer from now on
/// (`on`) or Live, on `port` (0: through a link).
pub(super) fn smixer_fields(instance: &str, on: bool, port: u16) -> Value {
    json!({"instance": instance, "on": on, "port": port})
}

/// The `mixer` record's fields (#385): why it does not play, none when it
/// plays or is away.
pub(super) fn mixer_fields(instance: &str, not_playing: Option<&str>) -> Value {
    json!({"instance": instance, "not_playing": not_playing})
}

/// Whether an instance is told and shown `script_missing`: only while it
/// is offline (the watch's verdict trails a connect by up to one look) and
/// never while it is smixer (#314, a switch likewise).
pub fn shown(online: bool, missing: bool, smixer: bool) -> bool {
    !online && missing && !smixer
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
    use fohmixer_proto::client::ServerMsg;

    use super::super::RouterMsg;
    use super::super::tests::{attach, offline_router, records, status};

    fn instance(script_missing: bool) -> ServerMsg {
        ServerMsg::Instance {
            name: "band".into(),
            online: false,
            busy: false,
            set_name: String::new(),
            linked: false,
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
    async fn a_switch_to_smixer_is_recorded_and_told() {
        // #314.
        let dir = tempfile::tempdir().unwrap();
        let (mut router, _rx, events) = offline_router(dir.path());
        let page = attach(&mut router, 1);
        let _ = page.take();
        let _ = records(&events);
        router.live["band"].set_smixer(true);
        assert!(router.handle(RouterMsg::Live {
            instance: "band".into(),
            event: crate::live::client::LiveEvent::Smixer {
                on: true,
                port: 39121,
            },
        }));
        assert_eq!(
            page.take().unwrap(),
            vec![ServerMsg::Instance {
                name: "band".into(),
                online: false,
                busy: false,
                set_name: String::new(),
                linked: false,
                script_missing: false,
                smixer: true,
                not_playing: None,
                layout: None,
            }]
        );
        let written = records(&events);
        assert_eq!(written.len(), 1);
        assert_eq!(written[0]["ev"], "smixer");
        assert_eq!(written[0]["instance"], "band");
        assert_eq!(written[0]["on"], true);
        assert_eq!(written[0]["port"], 39121);
        assert!(crate::events::is_warn(&written[0]));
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
            linked: false,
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
        assert!(super::shown(false, true, false));
        assert!(!super::shown(true, true, false));
        assert!(!super::shown(false, false, false));
        assert!(!super::shown(true, false, false));
        assert!(!super::shown(false, true, true), "smixer has none");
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
