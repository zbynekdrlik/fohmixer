//! The per-control UI usage log (#291, the fleet rule of airuleset#1450):
//! what the page sends (`POST /api/ui-usage`, [`UsageBatch`]) and what the
//! hub answers (`GET /api/ui-usage/summary`, [`UsageSummary`]).
//!
//! The page records every control generically (`fohmixer-ui` `usage.rs`):
//! the control's own `data-testid` is its id, so no control carries code of
//! its own. A control without an id is sent as [`MISSING`] followed by its
//! tag, which the summary shows as it is.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// The page's uses go here.
pub const USAGE_PATH: &str = "/api/ui-usage";
/// The read endpoint.
pub const SUMMARY_PATH: &str = "/api/ui-usage/summary";
/// The most uses one batch carries (the page sends at most this many; the
/// hub keeps no more of one).
pub const MAX_USES: usize = 200;
/// The longest age of a use the hub believes, in ms: an older one is
/// stamped this old (a page that held its uses while hidden).
pub const MAX_AGE_MS: i64 = 10 * 60 * 1000;
/// The longest page, control or label kept, in characters.
pub const FIELD_MAX_CHARS: usize = 64;
/// The days a summary covers at most (the hub keeps 400 days of uses).
pub const MAX_DAYS: u32 = 400;
/// The prefix of a control id that the page did not find: `?` and the
/// element's tag (`?button`).
pub const MISSING: &str = "?";

/// What a use was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    /// A finger, pen or mouse went down on the control.
    Press,
    /// An input or a select changed its value.
    Change,
    /// A form was submitted.
    Submit,
}

impl Action {
    /// Its word in the files and the summary.
    pub fn name(self) -> &'static str {
        match self {
            Action::Press => "press",
            Action::Change => "change",
            Action::Submit => "submit",
        }
    }
}

/// One use of a control, as the page sends it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Use {
    /// The page: its path, and `#<surface page id>` when the control lies
    /// on a page of the surface.
    pub page: String,
    /// The control's id: its `data-testid`, or [`MISSING`] and its tag.
    pub control: String,
    /// Which one of the controls of that id: the strip's label (the
    /// nearest `data-label`, else `data-track`); none outside a strip.
    #[serde(default)]
    pub label: Option<String>,
    /// What was done.
    pub action: Action,
    /// How long before the send it happened, in ms (the hub stamps it with
    /// its own clock, so the page's clock does not matter).
    #[serde(default)]
    pub age_ms: f64,
    /// Whether the band Live set played at the time, as the page knew it
    /// (`ServerMsg::Rec`); none when it did not know.
    #[serde(default)]
    pub live: Option<bool>,
}

/// A page's batch of uses.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UsageBatch {
    /// The page runs under automation (`navigator.webdriver`: Playwright,
    /// a test): kept, marked, and left out of the summary unless asked.
    pub automation: bool,
    pub uses: Vec<Use>,
    /// The page's sends that failed (no answer, or not a 2xx) since its
    /// last batch the hub took: their uses were put back and come again.
    pub failed: u64,
    /// The uses the page dropped since its last batch the hub took (more
    /// than it holds waited).
    pub dropped: u64,
}

/// The most a batch's `failed` or `dropped` counts in the hub's totals (a
/// page holds at most a thousand uses; a larger number is no page's).
pub const REPORT_MAX: u64 = 1_000_000;

/// One control's usage over the summary's days.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ControlUsage {
    pub page: String,
    pub control: String,
    pub label: Option<String>,
    /// Its uses.
    pub count: u64,
    /// The distinct UTC days it was used on (a day is a UTC day, as the
    /// day files are: a use between midnight Europe/Bratislava time and
    /// midnight UTC counts on the previous day).
    pub days: u32,
    /// Its first and last use (hub UTC ms).
    pub first_ms: i64,
    pub last_ms: i64,
    /// Its uses while the band Live set played (the live window): the
    /// transport of the FOH hub's band set as the page last heard it
    /// (`ServerMsg::Rec`'s `playing`); a page that never heard it (the MBC
    /// pages, a page offline) says nothing, so its uses are never live.
    pub live: u64,
    /// Its uses per [`Action::name`].
    pub actions: BTreeMap<String, u64>,
}

/// `GET /api/ui-usage/summary`: every control used in the window, the most
/// used first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageSummary {
    /// The window (hub UTC ms): from the start of its first day to now.
    pub from_ms: i64,
    pub to_ms: i64,
    /// The days it covers.
    pub days: u32,
    /// Automation's uses are counted (`automation=1`).
    pub automation: bool,
    pub controls: Vec<ControlUsage>,
    /// Uses the hub could not hand its writer since it started (a full
    /// queue).
    pub dropped: u64,
    /// Lines of the day files that did not read (a torn write).
    pub skipped_lines: u64,
    /// Uses in the window not counted because the summary already held
    /// its most controls (`MAX_CONTROLS` distinct page, control and label).
    pub overflow: u64,
    /// Uses the hub refused since it started: over a peer's budget.
    pub over_budget: u64,
    /// Since the hub started: the failed sends and the dropped uses the
    /// pages reported with their batches (each counted at most
    /// [`REPORT_MAX`] a batch).
    pub page_failed: u64,
    pub page_dropped: u64,
    /// Batches whose body did not read (over 64 KiB, not JSON), since the
    /// hub started: their uses are lost (the page cuts a batch's fields and
    /// size, so it sends none).
    pub unreadable: u64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_batch_reads_as_the_page_sends_it() {
        let batch: UsageBatch = serde_json::from_value(json!({
            "automation": true,
            "uses": [
                {"page": "/#drums", "control": "mute", "label": "Vox 1", "action": "press", "age_ms": 12.5, "live": true},
                {"page": "/login", "control": "pin-key", "action": "change"}
            ]
        }))
        .unwrap();
        assert!(batch.automation);
        assert_eq!(batch.uses.len(), 2);
        assert_eq!(batch.uses[0].label.as_deref(), Some("Vox 1"));
        assert_eq!(batch.uses[0].action, Action::Press);
        assert_eq!(batch.uses[0].live, Some(true));
        assert_eq!(batch.uses[1].label, None);
        assert_eq!(batch.uses[1].age_ms, 0.0);
        assert_eq!(batch.uses[1].live, None);
        // An empty body is an empty batch of a person's page.
        let empty: UsageBatch = serde_json::from_value(json!({})).unwrap();
        assert_eq!(empty, UsageBatch::default());
        assert_eq!((empty.failed, empty.dropped), (0, 0));
        let reported: UsageBatch =
            serde_json::from_value(json!({"uses": [], "failed": 3, "dropped": 7})).unwrap();
        assert_eq!((reported.failed, reported.dropped), (3, 7));
    }

    #[test]
    fn an_unknown_action_does_not_read() {
        let bad = serde_json::from_value::<Use>(json!({
            "page": "/", "control": "mute", "action": "hover"
        }));
        assert!(bad.is_err());
    }

    #[test]
    fn each_action_has_its_word() {
        for action in [Action::Press, Action::Change, Action::Submit] {
            assert_eq!(json!(action), json!(action.name()));
        }
        assert_eq!(Action::Press.name(), "press");
        assert_eq!(Action::Change.name(), "change");
        assert_eq!(Action::Submit.name(), "submit");
    }

    #[test]
    fn the_limits_are_the_designs() {
        assert_eq!(MAX_USES, 200);
        assert_eq!(MAX_AGE_MS, 600_000);
        assert_eq!(FIELD_MAX_CHARS, 64);
        assert_eq!(MAX_DAYS, 400);
        assert_eq!(REPORT_MAX, 1_000_000);
        assert_eq!(USAGE_PATH, "/api/ui-usage");
        assert_eq!(SUMMARY_PATH, "/api/ui-usage/summary");
    }
}
