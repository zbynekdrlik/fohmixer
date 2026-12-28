//! What the review's page leaves out (#344), kept in the data folder:
//! `review-view.json`, by the store the strips' colours use
//! ([`crate::doc_store`]). It is no recording, so it does not lie in their
//! folder. A hand edit is taken with the next read.

use std::io;
use std::path::Path;
use std::sync::{Mutex, PoisonError};

use fohmixer_proto::review::view::ReviewView;

use crate::doc_store::{DocStore, Document, Polled};

pub const VIEW_FILE: &str = "review-view.json";

impl Document for ReviewView {
    const FILE: &'static str = VIEW_FILE;

    fn empty() -> Self {
        Self::default()
    }

    fn problems(&self) -> Vec<String> {
        ReviewView::problems(self)
    }
}

/// The one choice of all pages. It reads and writes a small file: call it
/// on the blocking pool.
#[derive(Debug)]
pub struct ViewStore(Mutex<DocStore<ReviewView>>);

impl ViewStore {
    pub fn open(data_dir: &Path) -> Self {
        let store = DocStore::open(data_dir);
        if let Some(why) = store.error() {
            tracing::warn!(
                file = VIEW_FILE,
                why,
                "review: the page's choice cannot be read"
            );
        }
        Self(Mutex::new(store))
    }

    pub fn get(&self) -> ReviewView {
        let mut store = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(Polled::Refused(why) | Polled::Unreadable(why) | Polled::Unwritable(why)) =
            store.poll()
        {
            tracing::warn!(
                file = VIEW_FILE,
                why,
                "review: the page's choice stays as it was"
            );
        }
        store.doc().clone()
    }

    /// Keeps `next`; on a failed write the choice stays as it was.
    pub fn put(&self, next: ReviewView) -> io::Result<()> {
        let mut store = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        store.commit(next)
    }
}

#[cfg(test)]
mod tests {
    use fohmixer_proto::sectors::StripRef;

    use super::*;

    fn hidden(label: &str) -> ReviewView {
        let strip = StripRef {
            instance: "band".into(),
            label: label.into(),
        };
        ReviewView::default().with(&strip, true)
    }

    #[test]
    fn the_choice_outlives_the_hub_and_a_hand_edit_is_taken() {
        let dir = tempfile::tempdir().unwrap();
        let store = ViewStore::open(dir.path());
        assert_eq!(store.get(), ReviewView::default());
        store.put(hidden("KEYS")).unwrap();
        assert_eq!(store.get(), hidden("KEYS"));
        assert_eq!(ViewStore::open(dir.path()).get(), hidden("KEYS"));

        let file = dir.path().join(VIEW_FILE);
        let by_hand = serde_json::to_string(&hidden("CLAPS")).unwrap();
        std::fs::write(&file, by_hand).unwrap();
        assert_eq!(store.get(), hidden("CLAPS"));
        std::fs::write(&file, "{").unwrap();
        assert_eq!(store.get(), hidden("CLAPS"), "the last good one");
        // One that names no strip is none of ours either.
        std::fs::write(&file, serde_json::to_string(&hidden(" ")).unwrap()).unwrap();
        assert_eq!(store.get(), hidden("CLAPS"), "the last good one");
        assert_eq!(ViewStore::open(dir.path()).get(), ReviewView::default());
    }

    #[test]
    fn a_disk_that_refuses_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let store = ViewStore::open(&dir.path().join("gone"));
        assert!(store.put(hidden("KEYS")).is_err());
        assert_eq!(store.get(), ReviewView::default());
    }
}
