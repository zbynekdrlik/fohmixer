//! An instance's one way (#379): the port of a Live's script on this PC, or
//! the address of a mixer that is no Live and speaks the shared crate
//! `wstack-mixer`.
//!
//! ```toml
//! [[instances]]
//! name = "mbc"
//! mixer = "http://10.0.0.5:8490"
//! ```
//!
//! A hub no longer reaches an instance over another hub: its words in a
//! settings file are refused by name ([`refuse_a_link`]).

use std::collections::{BTreeSet, HashSet};

use anyhow::bail;

use super::InstanceCfg;
use crate::automation::names_a_key;

/// What a settings file says in the place of another hub's words.
const INSTEAD: &str = "write mixer = \"http://<host>:<port>\", where the mixer itself is";

/// Refuses the words of the way over another hub (#379), which an older
/// settings file may still hold: `[link]`, and an instance's `link`.
pub(super) fn refuse_a_link(file: &toml::Table) -> anyhow::Result<()> {
    if file.contains_key("link") {
        bail!(
            "[link]: this hub serves no other hub any more: take the table out, and in the other hub's [[instances]] {INSTEAD}"
        );
    }
    let instances = file.get("instances").and_then(toml::Value::as_array);
    for instance in instances.into_iter().flatten() {
        if instance.get("link").is_some() {
            let name = instance.get("name").and_then(toml::Value::as_str);
            bail!(
                "instance {:?}: link leads to another hub, and none serves an instance any more: {INSTEAD}",
                name.unwrap_or_default()
            );
        }
    }
    Ok(())
}

/// Whether `url` may be a mixer's address (#379): `http://` and
/// [`is_place`]. The mixer stands on the same network; no way to it goes
/// over the internet.
fn is_mixer_url(url: &str) -> bool {
    url.strip_prefix("http://").is_some_and(is_place)
}

/// A host name or an IPv4 address, an explicit port (not 0), at most a `/`
/// after it, no credentials, no query or fragment.
fn is_place(rest: &str) -> bool {
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    if rest.contains(['@', '/', '?', '#', '[']) {
        return false;
    }
    let Some((host, port)) = rest.rsplit_once(':') else {
        return false;
    };
    let host_ok = !host.is_empty()
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.');
    host_ok && port.parse::<u16>().is_ok_and(|p| p != 0)
}

/// One instance's one way: a port of a local script or a mixer.
pub(super) fn validate_instance(instance: &InstanceCfg) -> anyhow::Result<()> {
    let name = instance.name.as_str();
    let Some(url) = instance.mixer.as_deref() else {
        if instance.port == 0 {
            bail!("instance {name:?}: a port or a mixer");
        }
        return Ok(());
    };
    if instance.port != 0 {
        bail!("instance {name:?}: a port or a mixer, not both");
    }
    if !is_mixer_url(url) {
        bail!("instance {name:?}: mixer {url:?} is http://<host>:<port> with nothing after it");
    }
    if !names_a_key(name) {
        bail!("instance {name:?}: a mixer's name has letters, digits, - and _ only");
    }
    Ok(())
}

/// No two instances share a mixer.
pub(super) fn validate_mixers(instances: &[InstanceCfg]) -> anyhow::Result<()> {
    let mut places = HashSet::new();
    for instance in instances {
        // `http://h:1` and `http://h:1/` are one mixer.
        if let Some(url) = &instance.mixer
            && !places.insert(url.strip_suffix('/').unwrap_or(url))
        {
            bail!(
                "instance {:?}: {url:?} is another instance's",
                instance.name
            );
        }
    }
    Ok(())
}

/// The names of the instances that are no Live.
pub(super) fn mixers(instances: &[InstanceCfg]) -> BTreeSet<String> {
    instances
        .iter()
        .filter(|i| !i.is_local())
        .map(|i| i.name.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::super::Config;
    use super::*;

    fn parse(text: &str) -> anyhow::Result<Config> {
        Config::parse(text, &PathBuf::from("/data"))
    }

    fn refused(text: &str) -> String {
        format!("{:#}", parse(text).unwrap_err())
    }

    /// An instance `mbc` whose mixer is at `url`, with `more` lines.
    fn mixer(url: &str, more: &str) -> String {
        format!("[[instances]]\nname = \"mbc\"\nmixer = \"{url}\"\n{more}")
    }

    #[test]
    fn a_mixer_is_an_instance_of_its_own_kind() {
        let text = format!(
            "[[instances]]\nname = \"band\"\nport = 39101\n{}",
            mixer("http://10.0.0.5:8490", "")
        );
        let config = parse(&text).unwrap();
        let mbc = &config.instances[1];
        assert_eq!(
            (mbc.port, mbc.mixer.as_deref()),
            (0, Some("http://10.0.0.5:8490"))
        );
        assert!(!mbc.is_local() && config.instances[0].is_local());
        assert_eq!(
            config.mixers(),
            BTreeSet::from(["mbc".to_string()]),
            "its strips are no conflict to a Live's"
        );
    }

    #[test]
    fn a_mixer_beside_a_port_or_at_a_wrong_address_is_refused() {
        for (text, why) in [
            (
                "[[instances]]\nname = \"mbc\"\n".to_string(),
                "instance \"mbc\": a port or a mixer",
            ),
            (
                mixer("http://10.0.0.5:8490", "port = 39103\n"),
                "instance \"mbc\": a port or a mixer, not both",
            ),
            (mixer("https://10.0.0.5:8490", ""), "http://<host>:<port>"),
            (mixer("http://10.0.0.5", ""), "http://<host>:<port>"),
            (
                mixer("http://10.0.0.5:8490/api", ""),
                "http://<host>:<port>",
            ),
            (
                mixer(
                    "http://10.0.0.5:8490",
                    "[[instances]]\nname = \"b\"\nmixer = \"http://10.0.0.5:8490/\"\n",
                ),
                "is another instance's",
            ),
            (
                "[[instances]]\nname = \"the hall\"\nmixer = \"http://10.0.0.5:8490\"\n"
                    .to_string(),
                "letters, digits, - and _ only",
            ),
        ] {
            let said = refused(&text);
            assert!(said.contains(why), "{said}");
        }
    }

    #[test]
    fn two_mixers_at_two_places_stand_beside_each_other() {
        let more = "[[instances]]\nname = \"b\"\nmixer = \"http://10.0.0.6:8490\"\n";
        let config = parse(&mixer("http://10.0.0.5:8490", more)).unwrap();
        assert_eq!(config.mixers().len(), 2);
    }

    #[test]
    fn a_link_table_is_refused_by_name_with_what_to_write_instead() {
        let said = refused(
            "[[instances]]\nname = \"mbc\"\nport = 39103\n\
             [link]\nlisten = \"10.0.0.5:39201\"\ninstance = \"mbc\"\n",
        );
        assert!(said.starts_with("[link]: "), "{said}");
        assert!(said.contains("take the table out"), "{said}");
        assert!(said.contains("mixer = \"http://<host>:<port>\""), "{said}");
    }

    #[test]
    fn an_instances_link_is_refused_by_name_with_what_to_write_instead() {
        let said = refused(
            "[[instances]]\nname = \"band\"\nport = 39101\n\
             [[instances]]\nname = \"mbc\"\nlink = \"ws://10.0.0.5:39201\"\n",
        );
        assert!(said.starts_with("instance \"mbc\": link leads"), "{said}");
        assert!(said.contains("mixer = \"http://<host>:<port>\""), "{said}");
    }

    #[test]
    fn a_mixers_url_is_http_with_a_port_and_nothing_else() {
        for (url, ok) in [
            ("http://10.0.0.5:8490", true),
            ("http://10.0.0.5:8490/", true),
            ("http://mixer.lan:8490", true),
            ("http://127.0.0.1:1", true),
            ("https://10.0.0.5:8490", false),
            ("ws://10.0.0.5:8490", false),
            ("http://10.0.0.5", false),
            ("http://10.0.0.5:", false),
            ("http://10.0.0.5:0", false),
            ("http://10.0.0.5:65536", false),
            ("http://10.0.0.5:8490/x", false),
            ("http://user@10.0.0.5:8490", false),
            ("http://10.0.0.5:8490?q", false),
            ("http://10.0.0.5:8490#f", false),
            ("http://[::1]:8490", false),
            ("http://:8490", false),
            ("http://bad host:8490", false),
            ("http://a_b:8490", false),
            ("", false),
        ] {
            assert_eq!(is_mixer_url(url), ok, "{url}");
        }
    }
}
