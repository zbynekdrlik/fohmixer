//! Which strips the review's page has (#344): those that can be heard on the
//! recording, without the ones somebody hid.

use fohmixer_proto::review::history::{History, Strip};
use fohmixer_proto::review::reads::ReviewLooks;
use fohmixer_proto::review::view::ReviewView;
use fohmixer_proto::sectors::StripRef;

pub fn strip_ref(strip: &Strip) -> StripRef {
    StripRef {
        instance: strip.instance.clone(),
        label: strip.label.clone(),
    }
}

/// The places in `history.strips` of what can be heard on the recording: the
/// songs' own strips, but for the ones that never reach the hall
/// (`looks.unheard`), and those whose track the mix goes through.
pub fn heard(history: &History, looks: &ReviewLooks) -> Vec<usize> {
    let on_the_way = |strip: &Strip| {
        let mut ways = history
            .head
            .path
            .iter()
            .map(|way| (&way.instance, &way.track));
        ways.any(|(instance, track)| {
            *instance == strip.instance && Some(track) == strip.track.as_ref()
        })
    };
    let own =
        |strip: &Strip| strip.instance == looks.songs && !looks.unheard.contains(&strip.label);
    (0..)
        .zip(&history.strips)
        .filter(|(_, strip)| own(strip) || on_the_way(strip))
        .map(|(at, _)| at)
        .collect()
}

/// The choice while somebody makes it, and the one that is kept.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choice {
    kept: ReviewView,
    /// None: nobody chooses now.
    draft: Option<ReviewView>,
    /// What went wrong with the last DONE.
    refused: bool,
}

impl Choice {
    /// What the page leaves out now.
    pub fn view(&self) -> &ReviewView {
        self.draft.as_ref().unwrap_or(&self.kept)
    }

    pub fn choosing(&self) -> bool {
        self.draft.is_some()
    }

    pub fn refused(&self) -> bool {
        self.refused
    }

    /// The hub told its choice: what somebody chooses here now stays.
    pub fn told(&mut self, kept: ReviewView) {
        self.kept = kept;
    }

    pub fn open(&mut self) {
        self.refused = false;
        self.draft = Some(self.kept.clone());
    }

    /// A strip hidden, or shown again, while somebody chooses.
    pub fn put(&mut self, strip: &StripRef, hidden: bool) {
        if let Some(draft) = &self.draft {
            self.draft = Some(draft.with(strip, hidden));
        }
    }

    /// DONE: what to send to the hub; nothing changed ends the choosing.
    pub fn done(&mut self) -> Option<ReviewView> {
        self.refused = false;
        if self.draft.as_ref() == Some(&self.kept) {
            self.draft = None;
        }
        self.draft.clone()
    }

    /// The hub's answer to `sent`; refused, the choosing goes on. What was
    /// hidden or shown while it was on its way is still to be sent.
    pub fn answered(&mut self, sent: ReviewView, kept: bool) {
        self.refused = !kept;
        if kept {
            if self.draft.as_ref() == Some(&sent) {
                self.draft = None;
            }
            self.kept = sent;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::behave::review::fixture::history;

    fn strip(label: &str) -> StripRef {
        StripRef {
            instance: "band".into(),
            label: label.into(),
        }
    }

    #[test]
    fn only_what_the_recording_has_can_be_heard() {
        let mut history = history(
            &[
                ("VOX", 0.85),
                ("AIR", 0.85),
                ("Band In", 0.85),
                ("PA", 0.85),
                ("HAND 1", 0.85),
                ("BASS", 0.85),
            ],
            &[],
        );
        for at in 2..5 {
            history.strips[at].instance = "master".into();
        }
        let looks = ReviewLooks {
            songs: "band".into(),
            unheard: vec!["AIR".into()],
            ..ReviewLooks::default()
        };
        assert_eq!(heard(&history, &looks), [0, 2, 3, 5]);
        // One of the way by its track, not by its label, and in its own set.
        history.strips[4].track = Some("PA".into());
        history.strips[3].track = None;
        history.strips[2].instance = "mbc".into();
        assert_eq!(heard(&history, &looks), [0, 4, 5]);
    }

    #[test]
    fn a_choice_is_made_sent_and_kept() {
        let keys = strip("KEYS");
        let mut choice = Choice::default();
        // Nobody chooses: a key does nothing.
        choice.put(&keys, true);
        assert!(!choice.choosing() && !choice.view().hides(&keys));
        choice.open();
        choice.put(&keys, true);
        assert!(choice.choosing() && choice.view().hides(&keys));
        let sent = choice.done().unwrap();
        assert!(choice.choosing(), "until the hub has it");
        choice.answered(sent.clone(), true);
        assert!(!choice.choosing() && choice.view().hides(&keys));
        // Nothing changed: nothing to send.
        choice.open();
        assert_eq!(choice.done(), None);
        assert!(!choice.choosing());
        // And shown again.
        choice.open();
        choice.put(&keys, false);
        assert_eq!(choice.done(), Some(ReviewView::default()));
    }

    #[test]
    fn what_another_page_chose_is_shown() {
        let keys = strip("KEYS");
        let mut choice = Choice::default();
        choice.told(ReviewView::default().with(&keys, true));
        assert!(choice.view().hides(&keys) && !choice.choosing());
    }

    #[test]
    fn a_choice_the_hub_did_not_take_can_be_sent_again() {
        let mut choice = Choice::default();
        choice.open();
        choice.put(&strip("KEYS"), true);
        let sent = choice.done().unwrap();
        choice.answered(sent.clone(), false);
        assert!(choice.refused() && choice.choosing());
        assert_eq!(choice.view(), &sent);
        assert_eq!(choice.done(), Some(sent));
        assert!(!choice.refused());
    }

    #[test]
    fn what_changes_meanwhile_is_not_lost() {
        let (keys, bass) = (strip("KEYS"), strip("BASS"));
        let mut choice = Choice::default();
        choice.open();
        choice.put(&keys, true);
        // Another page's choice does not touch the one made here.
        choice.told(ReviewView::default().with(&bass, true));
        assert!(choice.view().hides(&keys) && !choice.view().hides(&bass));
        let sent = choice.done().unwrap();
        choice.put(&bass, true);
        choice.answered(sent, true);
        assert!(choice.choosing(), "BASS is still to be sent");
        assert!(choice.view().hides(&bass));
        let both = ReviewView::default().with(&keys, true).with(&bass, true);
        assert_eq!(choice.done(), Some(both));
    }
}
