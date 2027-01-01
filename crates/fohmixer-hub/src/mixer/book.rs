//! Where a mixer's strips stand on the surface (#379). A Live's tracks say
//! it in their Tuners' names; a mixer that is no Live knows only its strips,
//! so the hub keeps the same tags by the strip's id, which stays when the
//! strip is renamed or moved.
//!
//! The file `mixer-strips.json` in the data folder has for each instance its
//! strips' tags: `{"mbc": {"strip:vox": "+G:VOX:1 +PIN"}}`. The strip's own
//! name is its label; tags that begin with a label (`"Lead" +G:VOX:1`) have
//! their own. A strip that is not in the file and has a fader stands in a
//! group named as the instance, so a new strip is seen at once.

use std::collections::BTreeMap;

use fohmixer_proto::markers::{Found, TrackKind};
use serde::{Deserialize, Serialize};
use wstack_mixer::{State, Strip};

use crate::doc_store::Document;

/// The tags of every mixer's strips, by instance and id.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Book(BTreeMap<String, BTreeMap<String, String>>);

impl Document for Book {
    const FILE: &'static str = "mixer-strips.json";

    fn empty() -> Self {
        Self::default()
    }

    /// A tag that is none is a problem of its strip, as in a Tuner's name.
    fn problems(&self) -> Vec<String> {
        Vec::new()
    }
}

impl Book {
    /// The marker of a strip; none for one that stands nowhere.
    fn marker(&self, instance: &str, strip: &Strip) -> Option<String> {
        let tags = self
            .0
            .get(instance)
            .and_then(|strips| strips.get(&strip.id));
        let default = || {
            let group = instance.to_ascii_uppercase();
            strip.can.fader.map(|_| format!("+G:{group}"))
        };
        let tags = tags.cloned().or_else(default)?;
        if tags.trim_start().starts_with('"') {
            return Some(tags);
        }
        let name = match strip.name.trim() {
            "" => &strip.id,
            name => name,
        };
        Some(format!("\"{}\" {tags}", name.replace('"', "'")))
    }

    /// The strips of a mixer that stand on the surface, as the marker keeper
    /// finds a Live's tracks.
    pub fn found(&self, instance: &str, state: &State) -> Vec<Found> {
        let strips = state.strips.iter().zip(0..);
        let found = strips.filter_map(|(strip, index)| {
            Some(Found {
                instance: instance.to_string(),
                kind: TrackKind::Track,
                index,
                name: self.marker(instance, strip)?,
                tuners: 1,
                strip: Some(strip.id.clone()),
            })
        });
        found.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wstack_mixer::{Can, Range};

    fn strip(id: &str, name: &str, fader: bool) -> Strip {
        Strip {
            id: id.into(),
            name: name.into(),
            can: Can {
                fader: fader.then_some(Range::new(-70.0, 6.0)),
                ..Can::default()
            },
            ..Strip::default()
        }
    }

    #[test]
    fn a_strip_stands_where_the_file_says_under_its_own_name() {
        let book: Book = crate::doc_store::parse(
            br#"{"mbc": {"strip:vox": "+G:VOX:1 +PIN", "stream": "+CTRL:stream",
                         "strip:bass": " \"Low\" +G:BAND"},
                 "other": {"strip:new": "+G:ELSEWHERE"}}"#,
        )
        .unwrap();
        let state = State {
            strips: vec![
                strip("strip:vox", " Vox 1 ", true),
                strip("strip:bass", "Bass", true),
                strip("strip:new", "New \"one\"", true),
                strip("strip:bare", " ", true),
                strip("sum", "Sum", false),
                strip("stream", "Stream", false),
            ],
            ..State::default()
        };
        let found = book.found("mbc", &state);
        let said: Vec<_> = found
            .iter()
            .map(|f| (f.index, f.strip.as_deref().unwrap(), f.name.as_str()))
            .collect();
        assert_eq!(
            said,
            [
                (0, "strip:vox", r#""Vox 1" +G:VOX:1 +PIN"#),
                (1, "strip:bass", r#" "Low" +G:BAND"#),
                (2, "strip:new", r#""New 'one'" +G:MBC"#),
                (3, "strip:bare", r#""strip:bare" +G:MBC"#),
                (5, "stream", r#""Stream" +CTRL:stream"#),
            ]
        );
        assert!(found.iter().all(|f| f.instance == "mbc" && f.tuners == 1));
        assert!(found.iter().all(|f| f.kind == TrackKind::Track));
    }

    #[test]
    fn without_a_file_every_strip_with_a_fader_is_seen() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::doc_store::DocStore::<Book>::open(dir.path());
        assert!(store.missing());
        let strips = vec![strip("a", "A", true), strip("b", "B", false)];
        let found = store.doc().found(
            "two",
            &State {
                strips,
                ..State::default()
            },
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, r#""A" +G:TWO"#);
    }
}
