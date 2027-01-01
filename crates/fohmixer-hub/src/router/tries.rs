//! Which reads and follows of the input trims (#319) and of dfb's modules
//! (#364) wait for another try: pure. Each key has its own count, so one mic
//! that cannot be read takes no try from another: a failed one waits
//! [`super::retries::RETRY_MS`], up to [`CONNECT_RETRIES`] times in a row,
//! then for the next connect or new layout. A read that went well begins
//! anew. A definite refusal counts the same: 24 small reads, while a mic
//! whose trim stayed unknown for one refused answer would say nothing all
//! evening.

use std::collections::BTreeMap;

use super::retries::CONNECT_RETRIES;

#[derive(Debug, Default)]
struct Try {
    /// How many times in a row it failed.
    failures: u32,
    waits: bool,
}

/// The keys that failed.
#[derive(Debug, Default)]
pub(super) struct Tries(BTreeMap<String, Try>);

impl Tries {
    /// `key` failed: it waits. Whether it is tried again by itself.
    pub fn failed(&mut self, key: &str) -> bool {
        let tried = self.0.entry(key.to_string()).or_default();
        tried.waits = true;
        tried.failures += 1;
        tried.failures <= CONNECT_RETRIES
    }

    /// Whether `key` waits: nothing asks for it meanwhile.
    pub fn waits(&self, key: &str) -> bool {
        self.0.get(key).is_some_and(|t| t.waits)
    }

    /// `key`'s wait is over.
    pub fn due(&mut self, key: &str) {
        if let Some(tried) = self.0.get_mut(key) {
            tried.waits = false;
        }
    }

    /// `key` was read.
    pub fn well(&mut self, key: &str) {
        self.0.remove(key);
    }

    /// Every key `of` takes begins anew.
    pub fn anew(&mut self, of: impl Fn(&str) -> bool) {
        self.0.retain(|key, _| !of(key));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_tried_24_times_in_a_row_on_its_own_count() {
        let mut tries = Tries::default();
        assert!(!tries.waits("a"));
        for n in 1..=24 {
            assert!(tries.failed("a"), "try {n}");
            assert!(tries.waits("a"));
            tries.due("a");
            assert!(!tries.waits("a"));
        }
        assert!(tries.failed("b"), "another key's own count");
        assert!(!tries.failed("a"), "the 25th");
        assert!(tries.waits("a"));
        // One that was read, and one begun anew, have all their tries.
        tries.well("a");
        assert!(!tries.waits("a"));
        assert!(tries.failed("a"));
        for _ in 0..24 {
            tries.failed("b");
        }
        tries.anew(|key| key == "b");
        assert!(tries.waits("a") && !tries.waits("b"));
        assert!(tries.failed("b"));
    }
}
