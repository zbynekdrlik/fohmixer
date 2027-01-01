//! smixer in the place of the MBC Live (#314): smixer, the stream mixer on
//! the MBC PC, answers the hub as Live's FohMixer script does, on a port of
//! its own beside Live's. `<data>/smixer.json` ([`Switch`], a
//! [`DocStore`]) says which of the two the instance `mbc` is; the running
//! hub reads it every [`CHECK_EVERY`] and moves in place, so a switch needs
//! no restart and the config keeps Live's port (an install writes the
//! config again, never this file).
//!
//! `fohmixer-hub smixer on [port] | off` writes the file ([`run`]). Only a
//! hub that holds the MBC Live itself has the switch ([`switched`]): the
//! FOH hub's linked `mbc` hears it over the instance link. With `smixer
//! follow <url>` the hub writes it itself, after the stream's source
//! ([`follow`]).
//!
//! [`Target`] is where a local instance is now, a `watch` its three users
//! follow: the instance's client (`live::client`), the link server's own
//! connection to the same mixer (`link::server`), and through the client's
//! handle the script watch, the pages and `/api/status`.

use std::path::Path;
use std::time::Duration;

use fohmixer_proto::roles::MBC_INSTANCE;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use crate::config::{Config, InstanceCfg, url_allowed};
use crate::doc_store::{DocStore, Document, Polled};

pub mod follow;

/// The switch's file in the data folder.
pub const SMIXER_FILE: &str = "smixer.json";
/// The port smixer answers the hub on.
pub const SMIXER_PORT: u16 = 39121;
/// How often the running hub reads the file.
pub const CHECK_EVERY: Duration = Duration::from_millis(200);

fn default_port() -> u16 {
    SMIXER_PORT
}

/// Whether `mbc` is smixer, and its port.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Switch {
    pub on: bool,
    #[serde(default = "default_port")]
    pub port: u16,
    /// The address that says which mixer the stream takes ([`follow`]);
    /// none: the switch is moved by hand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow: Option<String>,
}

impl Document for Switch {
    const FILE: &'static str = SMIXER_FILE;

    fn empty() -> Self {
        Self {
            on: false,
            port: SMIXER_PORT,
            follow: None,
        }
    }

    fn problems(&self) -> Vec<String> {
        let mut problems = Vec::new();
        if self.port == 0 {
            problems.push("port 0".to_string());
        }
        if let Some(url) = self.follow.as_deref().filter(|url| !url_allowed(url)) {
            problems.push(format!("follow {url:?}: https, or http to this PC"));
        }
        problems
    }
}

/// Where a local instance is now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Target {
    pub port: u16,
    pub smixer: bool,
}

impl Target {
    /// Live's script on the config's port.
    pub fn live(cfg: &InstanceCfg) -> Self {
        Self {
            port: cfg.port,
            smixer: false,
        }
    }

    /// The instance of `cfg` with the switch as it stands.
    pub fn of(cfg: &InstanceCfg, switch: &Switch) -> Self {
        if switch.on {
            Self {
                port: switch.port,
                smixer: true,
            }
        } else {
            Self::live(cfg)
        }
    }
}

/// A target that never moves: Live's.
pub fn fixed(cfg: &InstanceCfg) -> watch::Receiver<Target> {
    watch::channel(Target::live(cfg)).1
}

/// Waits until the target moves; for ever once nothing can move it.
pub async fn moved(target: &mut watch::Receiver<Target>) {
    if target.changed().await.is_err() {
        std::future::pending::<()>().await;
    }
}

/// The instance the switch moves: `mbc`, held by this hub itself.
pub fn switched(instances: &[InstanceCfg]) -> Option<&InstanceCfg> {
    instances
        .iter()
        .find(|i| i.name == MBC_INSTANCE && i.is_local())
}

/// The running hub's side: the file and the target it moves.
pub struct Switcher {
    store: DocStore<Switch>,
    cfg: InstanceCfg,
    target: watch::Sender<Target>,
}

impl Switcher {
    /// The switch as the file says now (a missing or a bad file: Live, the
    /// bad one with a log line).
    pub fn open(data_dir: &Path, cfg: &InstanceCfg) -> Self {
        let store = DocStore::<Switch>::open(data_dir);
        if let Some(error) = store.error() {
            tracing::warn!(error, "{SMIXER_FILE} refused: the hub talks to Live");
        }
        let target = watch::channel(Target::of(cfg, store.doc())).0;
        Self {
            store,
            cfg: cfg.clone(),
            target,
        }
    }

    pub fn target(&self) -> watch::Receiver<Target> {
        self.target.subscribe()
    }

    /// Reads the file once more and moves the target when it says another.
    pub fn check(&mut self) {
        match self.store.poll() {
            None => {}
            Some(Polled::Taken) => {
                let next = Target::of(&self.cfg, self.store.doc());
                let moved = self.target.send_if_modified(|now| {
                    let moves = *now != next;
                    *now = next;
                    moves
                });
                if moved {
                    tracing::warn!(
                        instance = %self.cfg.name,
                        smixer = next.smixer,
                        port = next.port,
                        "the instance's mixer switched"
                    );
                }
            }
            Some(other) => tracing::warn!(?other, "{SMIXER_FILE}: the mixer stays as it is"),
        }
    }

    /// [`Switcher::check`] every `period`, until the hub ends the task.
    pub async fn run(mut self, period: Duration) {
        let mut tick = tokio::time::interval(period);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            self.check();
        }
    }
}

/// What the `smixer` command was asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    /// Say which mixer it is.
    Show,
    On(u16),
    Off,
    /// Follow the stream's source by this address, or no more.
    Follow(Option<String>),
}

/// The command's words after `smixer`.
pub fn ask(words: &[&str]) -> Result<Ask, String> {
    match words {
        [] => Ok(Ask::Show),
        ["off"] => Ok(Ask::Off),
        ["on"] => Ok(Ask::On(SMIXER_PORT)),
        ["on", port] => match port.parse::<u16>() {
            Ok(port) if port != 0 => Ok(Ask::On(port)),
            _ => Err(format!("port {port:?} refused")),
        },
        ["follow", "off"] => Ok(Ask::Follow(None)),
        ["follow", url] => Ok(Ask::Follow(Some((*url).to_string()))),
        _ => Err("smixer [on [port] | off | follow <url> | follow off]".to_string()),
    }
}

/// The `smixer` command on `data_dir`: writes the switch (or only reads it)
/// and says what holds. Refused on a hub that does not hold `mbc` itself; a
/// switch by hand also while the hub follows the stream, which would put it
/// back within a second.
pub fn run(data_dir: &Path, ask: Ask) -> anyhow::Result<String> {
    let config = Config::load(data_dir)?;
    let cfg = switched(&config.instances)
        .ok_or_else(|| anyhow::anyhow!("this hub holds no MBC mixer of its own"))?;
    let mut store = DocStore::<Switch>::open(data_dir);
    let mut next = store.doc().clone();
    match ask {
        Ask::Show | Ask::Follow(_) => {
            if let Some(error) = store.error() {
                anyhow::bail!("{SMIXER_FILE} refused: {error}");
            }
        }
        Ask::On(_) | Ask::Off => anyhow::ensure!(
            next.follow.is_none(),
            "the hub follows the stream's source: `smixer follow off` first"
        ),
    }
    match ask {
        Ask::Show => {}
        Ask::On(port) => {
            anyhow::ensure!(port != cfg.port, "port {port} is Live's own");
            next.on = true;
            next.port = port;
            store.commit(next)?;
        }
        Ask::Off => store.commit(Switch::empty())?,
        Ask::Follow(follow) => {
            next.follow = follow;
            anyhow::ensure!(next.problems().is_empty(), next.problems().join("; "));
            store.commit(next)?;
        }
    }
    let now = Target::of(cfg, store.doc());
    let mixer = if now.smixer { "smixer" } else { "Live" };
    let follows = match &store.doc().follow {
        Some(url) => format!(", follows {url}"),
        None => String::new(),
    };
    Ok(format!(
        "{MBC_INSTANCE} is {mixer}, port {}{follows}",
        now.port
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mbc() -> InstanceCfg {
        InstanceCfg {
            name: "mbc".into(),
            port: 39103,
            link: None,
            mixer: None,
        }
    }

    const LIVE: Target = Target {
        port: 39103,
        smixer: false,
    };
    const SMIXER: Target = Target {
        port: 39121,
        smixer: true,
    };

    fn data(instances: &str) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(crate::config::CONFIG_FILE), instances).unwrap();
        dir
    }

    fn mbc_data() -> tempfile::TempDir {
        data("[[instances]]\nname = \"mbc\"\nport = 39103\n")
    }

    #[test]
    fn the_words_of_the_command() {
        assert_eq!(ask(&[]), Ok(Ask::Show));
        assert_eq!(ask(&["on"]), Ok(Ask::On(39121)));
        assert_eq!(ask(&["on", "4000"]), Ok(Ask::On(4000)));
        assert_eq!(ask(&["off"]), Ok(Ask::Off));
        assert_eq!(ask(&["follow", "off"]), Ok(Ask::Follow(None)));
        assert_eq!(
            ask(&["follow", "https://x"]),
            Ok(Ask::Follow(Some("https://x".into())))
        );
        for bad in [
            &["on", "0"][..],
            &["on", "70000"],
            &["on", "x"],
            &["off", "1"],
            &["live"],
            &["follow"],
        ] {
            assert!(ask(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn the_command_writes_what_the_hub_takes() {
        let dir = mbc_data();
        let mut hub = Switcher::open(dir.path(), &mbc());
        let target = hub.target();
        assert_eq!(*target.borrow(), LIVE);
        assert_eq!(
            run(dir.path(), Ask::Show).unwrap(),
            "mbc is Live, port 39103"
        );
        assert!(
            !dir.path().join(SMIXER_FILE).exists(),
            "asking writes nothing"
        );
        assert_eq!(
            run(dir.path(), Ask::On(SMIXER_PORT)).unwrap(),
            "mbc is smixer, port 39121"
        );
        hub.check();
        assert_eq!(*target.borrow(), SMIXER);
        assert_eq!(
            run(dir.path(), Ask::Show).unwrap(),
            "mbc is smixer, port 39121"
        );
        // A hub that starts now is on smixer from its first connection.
        assert_eq!(
            *Switcher::open(dir.path(), &mbc()).target().borrow(),
            SMIXER
        );
        assert_eq!(
            run(dir.path(), Ask::Off).unwrap(),
            "mbc is Live, port 39103"
        );
        hub.check();
        assert_eq!(*target.borrow(), LIVE);
    }

    #[test]
    fn the_same_mixer_again_moves_nothing() {
        let dir = mbc_data();
        let mut hub = Switcher::open(dir.path(), &mbc());
        let mut target = hub.target();
        target.mark_unchanged();
        run(dir.path(), Ask::Off).unwrap();
        hub.check();
        assert!(!target.has_changed().unwrap(), "Live stays Live");
        run(dir.path(), Ask::On(SMIXER_PORT)).unwrap();
        hub.check();
        assert!(target.has_changed().unwrap());
        target.mark_unchanged();
        hub.check();
        assert!(!target.has_changed().unwrap());
    }

    #[test]
    fn a_file_without_a_port_means_smixers_own() {
        let dir = mbc_data();
        std::fs::write(dir.path().join(SMIXER_FILE), r#"{"on": true}"#).unwrap();
        let said = run(dir.path(), Ask::Show).unwrap();
        assert_eq!(said, "mbc is smixer, port 39121");
    }

    #[test]
    fn a_bad_file_leaves_the_mixer_as_it_is() {
        let dir = mbc_data();
        let mut hub = Switcher::open(dir.path(), &mbc());
        let target = hub.target();
        run(dir.path(), Ask::On(SMIXER_PORT)).unwrap();
        hub.check();
        for bad in [
            "{",
            r#"{"on": true, "port": 0}"#,
            r#"{"on": false, "x": 1}"#,
            r#"{"on": false, "follow": "http://10.0.0.9/x"}"#,
        ] {
            std::fs::write(dir.path().join(SMIXER_FILE), bad).unwrap();
            hub.check();
            assert_eq!(*target.borrow(), SMIXER, "{bad}");
            assert!(run(dir.path(), Ask::Show).is_err(), "{bad}");
            assert!(run(dir.path(), Ask::Follow(None)).is_err(), "{bad}");
        }
        // The command mends it.
        run(dir.path(), Ask::Off).unwrap();
        hub.check();
        assert_eq!(*target.borrow(), LIVE);
    }

    #[test]
    fn only_a_hub_with_its_own_mbc_has_the_switch() {
        let foh = data(
            "[[instances]]\nname = \"band\"\nport = 39101\n\n\
             [[instances]]\nname = \"mbc\"\nlink = \"ws://10.0.0.5:39201\"\n",
        );
        let error = run(foh.path(), Ask::On(SMIXER_PORT)).unwrap_err();
        assert_eq!(error.to_string(), "this hub holds no MBC mixer of its own");
        assert!(!foh.path().join(SMIXER_FILE).exists());
        let dir = mbc_data();
        assert!(run(dir.path(), Ask::On(39103)).is_err(), "Live's own port");
        assert!(!dir.path().join(SMIXER_FILE).exists());
    }

    #[tokio::test(start_paused = true)]
    async fn the_running_switch_reads_the_file_by_itself() {
        let dir = mbc_data();
        let hub = Switcher::open(dir.path(), &mbc());
        let mut target = hub.target();
        let task = tokio::spawn(hub.run(CHECK_EVERY));
        run(dir.path(), Ask::On(SMIXER_PORT)).unwrap();
        tokio::time::timeout(CHECK_EVERY * 3, moved(&mut target))
            .await
            .expect("taken within the period");
        assert_eq!(*target.borrow(), SMIXER);
        task.abort();
    }

    #[tokio::test(start_paused = true)]
    async fn a_fixed_target_never_moves() {
        let mut target = fixed(&mbc());
        assert_eq!(*target.borrow(), LIVE);
        assert!(
            tokio::time::timeout(Duration::from_secs(60), moved(&mut target))
                .await
                .is_err()
        );
    }
}
