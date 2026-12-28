//! Which strips the review's page leaves out (#344): one choice for every
//! recording and every device, kept by the hub. [`VIEW`] answers a
//! [`ReviewView`] and takes one (`PUT`), for the engineer's login.
//!
//! What is hidden is kept, not what is shown: a strip that comes to the
//! surface later is on the page by itself.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::sectors::StripRef;

pub const VIEW: &str = "/api/review/view";

/// More than any surface has.
const MAX_HIDDEN: usize = 500;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewView {
    pub hidden: BTreeSet<StripRef>,
}

impl ReviewView {
    pub fn hides(&self, strip: &StripRef) -> bool {
        self.hidden.contains(strip)
    }

    /// The same with `strip` hidden, or shown again.
    #[must_use]
    pub fn with(&self, strip: &StripRef, hidden: bool) -> Self {
        let mut next = self.clone();
        if hidden {
            next.hidden.insert(strip.clone());
        } else {
            next.hidden.remove(strip);
        }
        next
    }

    /// What is wrong with it; empty: nothing.
    pub fn problems(&self) -> Vec<String> {
        let blank =
            |strip: &StripRef| strip.instance.trim().is_empty() || strip.label.trim().is_empty();
        let mut found = Vec::new();
        if self.hidden.iter().any(blank) {
            found.push("a hidden strip needs its Live set and its label".to_string());
        }
        if self.hidden.len() > MAX_HIDDEN {
            found.push(format!("more than {MAX_HIDDEN} hidden strips"));
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strip(label: &str) -> StripRef {
        StripRef {
            instance: "band".into(),
            label: label.into(),
        }
    }

    #[test]
    fn a_strip_is_hidden_and_shown_again() {
        let keys = strip("KEYS");
        let hidden = ReviewView::default().with(&keys, true);
        assert!(hidden.hides(&keys));
        assert!(!hidden.hides(&strip("BASS")));
        let other = StripRef {
            instance: "master".into(),
            ..keys.clone()
        };
        assert!(!hidden.hides(&other), "of another Live set");
        assert_eq!(hidden.with(&keys, true), hidden);
        assert_eq!(hidden.with(&keys, false), ReviewView::default());
        let text = serde_json::to_string(&hidden).unwrap();
        assert_eq!(text, r#"{"hidden":[{"instance":"band","label":"KEYS"}]}"#);
        assert_eq!(serde_json::from_str::<ReviewView>(&text).unwrap(), hidden);
    }

    #[test]
    fn a_nameless_strip_and_too_many_of_them_are_refused() {
        let some = |n: usize| ReviewView {
            hidden: (0..n).map(|at| strip(&format!("VOX {at}"))).collect(),
        };
        assert_eq!(some(MAX_HIDDEN).problems(), Vec::<String>::new());
        assert_eq!(some(MAX_HIDDEN + 1).problems().len(), 1);
        assert_eq!(some(2).with(&strip(" "), true).problems().len(), 1);
        let of_none = StripRef {
            instance: String::new(),
            label: "VOX".into(),
        };
        assert_eq!(some(2).with(&of_none, true).problems().len(), 1);
    }
}
