//! Where a mixer's strips stand on the surface (#379). A Live's tracks say
//! it in their Tuners' names; a mixer that is no Live knows only its strips,
//! so the hub keeps the same tags by the strip's id, which stays when the
//! strip is moved.
//!
//! The file `mixer-strips.json` in the data folder has for each instance its
//! strips' tags: `{"mbc": {"strip:vox": "\"Vox 1\" +G:VOX:1 +PIN"}}`. They
//! begin with the strip's label, as a Tuner's do: what the surface keeps of a
//! strip (its layouts, colour, mute alarm, scenes) goes by the label, so with
//! one of its own it stays when the strip is renamed at the mixer. Without
//! one its name there is its label. A strip that is not in the file and has a
//! fader stands in a group named as the instance, so a new strip is seen at
//! once.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::Path;

use fohmixer_proto::markers::{Found, TrackKind};
use serde::Deserialize;
use wstack_mixer::{State, Strip};

use crate::doc_store::json_of;

/// The tags of every mixer's strips, by instance and id.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(transparent)]
pub struct Book(BTreeMap<String, BTreeMap<String, String>>);

/// Its file in the data folder.
pub const FILE: &str = "mixer-strips.json";

impl Book {
    /// The book of `data_dir` as its file says now, and a warning when there
    /// is one that cannot be read: every strip stands in the default group
    /// then.
    pub fn read(data_dir: &Path) -> (Self, Option<String>) {
        let read = match std::fs::read(data_dir.join(FILE)) {
            Ok(text) => json_of(&text),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.to_string()),
        };
        match read {
            Ok(book) => (book, None),
            Err(why) => {
                let warning =
                    format!("{FILE} cannot be read, the mixers' strips have no tags: {why}");
                (Self::default(), Some(warning))
            }
        }
    }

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
        let book: Book = json_of(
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
    fn a_label_of_its_own_stays_when_the_mixer_renames_the_strip() {
        let book: Book = json_of(br#"{"mbc": {"a": "\"Vox 1\" +G:VOX", "b": "+G:VOX"}}"#).unwrap();
        let names = |a: &str, b: &str| -> Vec<String> {
            let strips = vec![strip("a", a, true), strip("b", b, true)];
            let state = State {
                strips,
                ..State::default()
            };
            let found = book.found("mbc", &state);
            found.into_iter().map(|f| f.name).collect()
        };
        assert_eq!(
            names("Vox 1", "Vox 2"),
            [r#""Vox 1" +G:VOX"#, r#""Vox 2" +G:VOX"#]
        );
        assert_eq!(
            names("Lead", "Alto"),
            [r#""Vox 1" +G:VOX"#, r#""Alto" +G:VOX"#]
        );
    }

    #[test]
    fn a_file_that_cannot_be_read_says_why() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(FILE);
        std::fs::write(&file, r#"{"mbc": {"a": "+G:VOX"}}"#).unwrap();
        let (book, warning) = Book::read(dir.path());
        assert_eq!(warning, None);
        assert_ne!(book, Book::default());
        // A comma is missing.
        std::fs::write(&file, r#"{"mbc": {"a": "+G:VOX" "b": "+G:VOX"}}"#).unwrap();
        let (book, warning) = Book::read(dir.path());
        assert_eq!(book, Book::default());
        let warning = warning.unwrap();
        assert!(
            warning.starts_with("mixer-strips.json cannot be read"),
            "{warning}"
        );
        assert!(warning.contains("line 1 column"), "{warning}");
        // No file at all, but a folder of its name.
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        let (book, warning) = Book::read(dir.path());
        assert_eq!(book, Book::default());
        assert!(warning.is_some());
    }

    #[test]
    fn without_a_file_every_strip_with_a_fader_is_seen() {
        let dir = tempfile::tempdir().unwrap();
        let (book, warning) = Book::read(dir.path());
        assert_eq!(warning, None);
        let strips = vec![strip("a", "A", true), strip("b", "B", false)];
        let found = book.found(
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
