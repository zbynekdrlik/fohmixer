//! Which of the two stands in the place of an instance that has both (#390):
//! the Live at its `port`, or its `mixer`.
//!
//! ```toml
//! [[instances]]
//! name = "master"
//! port = 39102
//! mixer = "http://127.0.0.1:8500"
//! ```
//!
//! This is the only place that knows such an instance. [`Settings`] are the
//! file as it is written; [`Settings::settled`] makes the hub's [`Config`] of
//! them, in which every instance has one of the two, so nothing behind it
//! learns that an instance can change. What stands there is a [`Standing`],
//! kept in the data folder over the hub's own end; `mixer/follow.rs` hears at
//! the mixer when it is the other one.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use anyhow::{Context as _, bail};
use serde::{Deserialize, Serialize};

use super::{CONFIG_FILE, Config, InstanceCfg, mixer};
use crate::doc_store::json_or_empty;

/// Its file in the data folder: `{"master": "mixer"}`.
pub const FILE: &str = "standing.json";

/// Who stands in an instance's place.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stands {
    /// Also while nobody has said anything yet.
    #[default]
    Live,
    Mixer,
}

impl Stands {
    /// What a mixer's own word means, whether it is on.
    pub fn by(on: bool) -> Self {
        if on { Self::Mixer } else { Self::Live }
    }
}

/// Who stands in the place of each instance that has both, by its name.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Standing(BTreeMap<String, Stands>);

impl Standing {
    /// What the file in `data_dir` says; a Live everywhere without one, and
    /// with one that cannot be read, which the warning is about.
    pub fn read(data_dir: &Path) -> (Self, Option<String>) {
        match json_or_empty(&data_dir.join(FILE)) {
            Ok(standing) => (standing, None),
            Err(why) => {
                let warning = format!("{FILE} cannot be read, the Lives are taken: {why}");
                (Self::default(), Some(warning))
            }
        }
    }

    /// Writes the file, whole or not at all.
    pub fn write(&self, data_dir: &Path) -> io::Result<()> {
        let text = serde_json::to_string_pretty(self).map_err(io::Error::other)?;
        crate::atomic_write(&data_dir.join(FILE), &text)
    }

    pub fn of(&self, instance: &str) -> Stands {
        self.0.get(instance).copied().unwrap_or_default()
    }

    pub fn change(&mut self, instance: &str, to: Stands) {
        self.0.insert(instance.to_string(), to);
    }
}

/// An instance that has both, for whoever asks its mixer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Followed {
    pub instance: String,
    /// Its mixer's address, without a `/` at the end.
    pub mixer: String,
    /// Who stands there now.
    pub stands: Stands,
}

/// The mixer of an instance that has a port as well.
fn both(instance: &InstanceCfg) -> Option<&str> {
    instance.mixer.as_deref().filter(|_| instance.port != 0)
}

/// The settings as their file has them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings(Config);

impl Settings {
    /// `<data_dir>/fohmixer-hub.toml`, or the defaults when it does not
    /// exist.
    pub fn load(data_dir: &Path) -> anyhow::Result<Self> {
        let path = data_dir.join(CONFIG_FILE);
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                Self::parse(&text, data_dir).with_context(|| format!("config {}", path.display()))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                tracing::info!(path = %path.display(), "no config file: the defaults");
                Ok(Self(Config::defaults(data_dir)))
            }
            Err(e) => Err(e).with_context(|| format!("reading config {}", path.display())),
        }
    }

    /// Parses a config text for `data_dir`, and validates it for whoever may
    /// stand in an instance's place, so that what is missing for one of them
    /// is found here and not at the change.
    pub fn parse(text: &str, data_dir: &Path) -> anyhow::Result<Self> {
        mixer::refuse_a_link(&toml::from_str(text)?)?;
        let mut config: Config = toml::from_str(text)?;
        config.data_dir = data_dir.to_path_buf();
        let settings = Self(config);
        settings.settled(&Standing::default())?;
        // Each table asks for what it needs one instance at a time, so all
        // Lives and all mixers are every mix of them.
        let followed = settings.followed(&Standing::default());
        if !followed.is_empty() {
            let names: Vec<String> = followed.into_iter().map(|of| of.instance).collect();
            let mixers = names.iter().map(|name| (name.clone(), Stands::Mixer));
            settings
                .settled(&Standing(mixers.collect()))
                .with_context(|| format!("with the mixer in the place of {names:?}"))?;
            settings.a_hall_for_both(&names)?;
        }
        Ok(settings)
    }

    /// Refuses a hall that a recording is played in only while one of the two
    /// stands there: the page's key would be gone after a change, and nobody
    /// would know why.
    fn a_hall_for_both(&self, followed: &[String]) -> anyhow::Result<()> {
        let Some(review) = &self.0.review else {
            return Ok(());
        };
        if followed.contains(&review.instance)
            && review.hall.is_some() != review.hall_strip.is_some()
        {
            bail!(
                "[review] {:?} has a port and a mixer: hall and hall_strip are both needed, or none",
                review.instance
            );
        }
        Ok(())
    }

    /// The HTTP port of the file.
    pub fn http_port(&self) -> u16 {
        self.0.http_port
    }

    /// The hub's config while these stand in the instances' places.
    pub fn settled(&self, standing: &Standing) -> anyhow::Result<Config> {
        let mut config = self.0.clone();
        for instance in &mut config.instances {
            if both(instance).is_some() {
                match standing.of(&instance.name) {
                    Stands::Live => instance.mixer = None,
                    Stands::Mixer => instance.port = 0,
                }
            }
        }
        config.checked()
    }

    /// The instances that have both. One with a port alone or a mixer alone
    /// is none of them: nothing changes there.
    pub fn followed(&self, standing: &Standing) -> Vec<Followed> {
        let of = |instance: &InstanceCfg| {
            Some(Followed {
                instance: instance.name.clone(),
                mixer: both(instance)?.trim_end_matches('/').to_string(),
                stands: standing.of(&instance.name),
            })
        };
        self.0.instances.iter().filter_map(of).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIVE: &str = "[[instances]]\nname = \"band\"\nport = 39101\n";
    /// The master with a Live and a mixer, and what else is in its table.
    const BOTH: &str =
        "[[instances]]\nname = \"master\"\nport = 39102\nmixer = \"http://10.0.0.5:8500/\"\n";

    fn settings(text: &str) -> anyhow::Result<Settings> {
        Settings::parse(text, Path::new("/data"))
    }

    fn refused(text: &str) -> String {
        format!("{:#}", settings(text).unwrap_err())
    }

    fn standing(stands: Stands) -> Standing {
        let mut standing = Standing::default();
        standing.change("master", stands);
        standing
    }

    #[test]
    fn the_port_is_the_files() {
        assert_eq!(settings("http_port = 8500\n").unwrap().http_port(), 8500);
    }

    /// The ways of the two instances, as the hub goes by them.
    fn ways(settings: &Settings, standing: &Standing) -> Vec<(u16, Option<String>)> {
        let config = settings.settled(standing).unwrap();
        config
            .instances
            .into_iter()
            .map(|i| (i.port, i.mixer))
            .collect()
    }

    #[test]
    fn one_of_the_two_stands_there_and_a_live_while_nobody_said_who() {
        let settings = settings(&format!("{LIVE}{BOTH}")).unwrap();
        let live = vec![(39101, None), (39102, None)];
        let mixer = vec![(39101, None), (0, Some("http://10.0.0.5:8500/".into()))];
        assert_eq!(ways(&settings, &Standing::default()), live);
        assert_eq!(ways(&settings, &standing(Stands::Live)), live);
        assert_eq!(ways(&settings, &standing(Stands::Mixer)), mixer);
        assert!(
            settings
                .settled(&standing(Stands::Mixer))
                .unwrap()
                .mixers()
                .contains("master")
        );
    }

    #[test]
    fn only_an_instance_that_has_both_is_followed() {
        let alone = "[[instances]]\nname = \"mbc\"\nmixer = \"http://10.0.0.6:8490\"\n";
        let settings = settings(&format!("{LIVE}{BOTH}{alone}")).unwrap();
        let mut said = standing(Stands::Mixer);
        said.change("band", Stands::Mixer);
        said.change("mbc", Stands::Live);
        let followed = |stands| {
            vec![Followed {
                instance: "master".into(),
                mixer: "http://10.0.0.5:8500".into(),
                stands,
            }]
        };
        assert_eq!(settings.followed(&said), followed(Stands::Mixer));
        assert_eq!(
            settings.followed(&Standing::default()),
            followed(Stands::Live)
        );
        // What the file says of the others moves nothing.
        let ways = ways(&settings, &said);
        assert_eq!(ways[0], (39101, None));
        assert_eq!(ways[2], (0, Some("http://10.0.0.6:8490".into())));
    }

    /// The band's mix recorded in the master, with what plays one in the
    /// hall: `way` is what its track's line has more.
    fn review(way: &str, hall: &str) -> String {
        format!(
            r#"{LIVE}{BOTH}[review]
instance = "master"
track = "Band In"
songs = "band"
path = [{{ instance = "master", track = "Band In"{way} }}]
folder = '{}'
{hall}
[happening]
speech = [{{ instance = "master", label = "Hand1" }}]
music = [{{ instance = "band", label = "PA BAND" }}]
songs = "band"
"#,
            std::env::temp_dir().join("review").display()
        )
    }

    #[test]
    fn what_either_of_the_two_needs_is_asked_for_at_once() {
        const MIXER: &str = "with the mixer in the place of [\"master\"]: ";
        // The mixer's address is looked at while the Live stands there, and
        // the port is not the mixer's.
        let wrong = BOTH.replace("http://10.0.0.5", "https://10.0.0.5");
        let why = refused(&wrong);
        assert!(why.starts_with(MIXER), "{why}");
        assert!(why.ends_with("with nothing after it"), "{why}");
        let taken = refused(&format!("{LIVE}{}", BOTH.replace("39102", "39101")));
        assert!(!taken.starts_with(MIXER), "{taken}");

        // A recorded track needs the mixer's strip, and a hall to play it in
        // needs both or none.
        let strip = ", strip = \"strip:band\"";
        let why = refused(&review("", ""));
        assert!(why.starts_with(MIXER), "{why}");
        assert!(why.ends_with("its strip's id is needed"), "{why}");
        settings(&review(strip, "")).unwrap();
        let (track, plays) = ("hall = \"Hall\"\n", "hall_strip = \"strip:review\"\n");
        settings(&review(strip, &format!("{track}{plays}"))).unwrap();
        for half in [track, plays] {
            let why = refused(&review(strip, half));
            assert!(why.contains("hall and hall_strip are both needed"), "{why}");
            // One of the two alone asks for no more than it has itself.
            let live = "mixer = \"http://10.0.0.5:8500/\"\n";
            settings(&review(strip, half).replace(live, "")).unwrap();
        }
    }

    #[test]
    fn the_file_says_who_stands_there_over_an_end_of_the_program() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Standing::read(dir.path()), (Standing::default(), None));
        let mut said = standing(Stands::Mixer);
        said.change("mbc", Stands::Live);
        said.write(dir.path()).unwrap();
        let file = dir.path().join(FILE);
        let text = std::fs::read_to_string(&file).unwrap();
        let json: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(json, serde_json::json!({"master": "mixer", "mbc": "live"}));
        assert_eq!(Standing::read(dir.path()), (said, None));
        // One that somebody broke is no reason not to start.
        std::fs::write(&file, "{\"master\": \"desk\"}").unwrap();
        let (read, warning) = Standing::read(dir.path());
        assert_eq!(read, Standing::default());
        let warning = warning.unwrap();
        assert!(
            warning.starts_with("standing.json cannot be read, the Lives are taken: "),
            "{warning}"
        );
    }

    #[test]
    fn a_mixer_that_is_on_stands_there() {
        assert_eq!(Stands::by(true), Stands::Mixer);
        assert_eq!(Stands::by(false), Stands::Live);
    }
}
