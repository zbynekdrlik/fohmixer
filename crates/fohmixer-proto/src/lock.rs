//! Who works in the Ableton sets now (#346). dcontroller keeps one lock a
//! set (its `docs/work-locks.md`); the hub reads them, tells every page
//! ([`crate::client::ServerMsg::Lock`]) and carries a page's held key there.

use serde::{Deserialize, Serialize};

/// `PUT` a [`LockPress`]: the sound engineer takes the sets or gives them
/// back; the answer is the [`LockView`] after it.
pub const LOCK: &str = "/api/lock";

/// Who has a set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LockState {
    Free,
    Person,
    Program,
    Event,
}

/// One set's lock. The times are unix seconds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetLock {
    /// dcontroller's id of the lock.
    pub id: String,
    pub state: LockState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub who: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<u64>,
    /// None: no end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<u64>,
}

/// The sets' locks as the hub last read them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockView {
    /// Every configured set; none while nobody knows, which is never "free".
    pub sets: Vec<SetLock>,
    /// Why nobody knows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// A person's hold as a page shows it: what the held key gives back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeenHold {
    pub id: String,
    pub since: u64,
}

/// A page's held key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LockPress {
    /// Every set for the sound engineer.
    Take,
    /// These holds back, and no other: a page that is behind ends nobody
    /// else's.
    Give(Vec<SeenHold>),
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_words_on_the_wire() {
        let view = LockView {
            sets: vec![
                SetLock {
                    id: "band-live".into(),
                    state: LockState::Person,
                    who: Some("sound engineer".into()),
                    since: Some(5),
                    until: None,
                },
                SetLock {
                    id: "master-live".into(),
                    state: LockState::Free,
                    who: None,
                    since: None,
                    until: None,
                },
            ],
            error: None,
        };
        let told = json!({"sets": [
            {"id": "band-live", "state": "person", "who": "sound engineer", "since": 5},
            {"id": "master-live", "state": "free"},
        ]});
        assert_eq!(serde_json::to_value(&view).unwrap(), told);
        assert_eq!(serde_json::from_value::<LockView>(told).unwrap(), view);
        let hold = SeenHold {
            id: "band-live".into(),
            since: 5,
        };
        for (press, told) in [
            (LockPress::Take, json!("take")),
            (
                LockPress::Give(vec![hold]),
                json!({"give": [{"id": "band-live", "since": 5}]}),
            ),
        ] {
            assert_eq!(serde_json::to_value(&press).unwrap(), told);
            assert_eq!(serde_json::from_value::<LockPress>(told).unwrap(), press);
        }
    }
}
