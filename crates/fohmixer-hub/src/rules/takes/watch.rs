//! The rule in one word for the recording watch and the page's REC key
//! (#172, #299; `RecState::watch` decides when it counts). It only reads
//! the rule's state: nothing here changes what is recorded.

use fohmixer_proto::takes::TakesWatch;

use super::{Run, Takes, song_at};

/// How far past its fire (beats) a take may still be unseen before the song
/// counts as not recorded: seconds, where Live needs a tenth of one.
pub const UNSEEN_BEATS: f64 = 8.0;

impl Takes {
    /// What the takes do now. A take somebody else ended, or one that never
    /// began, leaves its song [`TakesWatch::NotRec`] to its end: the rule
    /// does not start it again.
    pub fn watch(&self) -> TakesWatch {
        // Not a run whose takes all went (its song only runs out), nor one
        // arrangement record ends.
        let runs = self.helpers.iter().any(|h| h.take.is_some());
        let run = self
            .run
            .as_ref()
            .filter(|_| runs && self.record_mode != Some(true));
        if let Some(run) = run {
            return self.running(run);
        }
        match self.switch {
            None | Some(Err(_)) => TakesWatch::Unknown,
            Some(Ok(true)) => TakesWatch::Off,
            Some(Ok(false)) if self.missed() => TakesWatch::NotRec,
            Some(Ok(false)) => TakesWatch::Ready,
        }
    }

    /// A song's takes: one that is missing counts before the others.
    fn running(&self, run: &Run) -> TakesWatch {
        let mut seen = true;
        for pair in 0..self.helpers.len() {
            let take = |helper: usize| self.helpers[helper].take.as_ref();
            match run.recorder(pair).and_then(take) {
                None => return TakesWatch::NotRec,
                Some(take) => seen &= take.recording,
            }
        }
        let late = |(pos, _): (f64, f64)| pos - run.from >= UNSEEN_BEATS;
        if seen {
            TakesWatch::Recording
        } else if !self.settling && self.heard.is_some_and(late) {
            TakesWatch::NotRec
        } else {
            TakesWatch::Ready
        }
    }

    /// Whether Live plays with the switch on and no takes run where they
    /// should: in a song, or where nobody can say (the song map or the
    /// playhead is not known). Not while the rule waits for the playhead to
    /// move on after a jump, or for Live to stop after a halt.
    fn missed(&self) -> bool {
        let waits = self.record_mode == Some(true) || self.settling || self.halting();
        let in_song = match (&self.songs, self.heard) {
            (Some(songs), Some((pos, _))) => song_at(songs, pos).is_some(),
            _ => true,
        };
        self.playing == Some(true) && !waits && in_song
    }
}

#[cfg(test)]
#[path = "watch_tests.rs"]
mod tests;
