//! The PA key (#344; the owner's approved mockup
//! `docs/mockups/review-pa-v1.html`): the recording plays in the hall
//! instead of here, for as long as the hub says so. The hub decides whether
//! it may; this is what the page makes of a press, of the hub's words and
//! of their absence.
//!
//! The key is on from its press on. The page then opens the mixer's socket,
//! hears what is in the hall now, and asks for its song. It goes off with a
//! line that says why when the hub refuses, when it ends the sound, and
//! when it is not heard any more; never on again by itself.

use fohmixer_proto::review::hall::{HallAsk, HallPhase, HallState, HallWhy};
use fohmixer_proto::review::reads::ReviewTake;

/// A press the hub has not answered for so long has no hub, ms.
pub const NO_HUB_MS: f64 = 5_000.0;
/// How long a refusal is shown, ms: what was in the way may be gone.
pub const REFUSED_MS: f64 = 10_000.0;
const HERE: &str = "Band mix to the PA";
const SOON: &str = "Loading for the hall";
const THERE: &str = "In the hall now, not here";
const NO_HUB: &str = "Not in the hall: the hub does not answer";
const LOST_HUB: &str = "Stopped in the hall: the hub does not answer";

/// How far the page's press is; times are the page's clock, ms.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum Stage {
    #[default]
    Off,
    /// Pressed then: the hub is not heard yet.
    Waits(f64),
    /// The hub was asked for the song then, and did not answer yet.
    Asked(f64),
    /// The hub plays it for this page; when it said so last.
    Held(HallPhase, f64),
}

/// What the page says under its player.
#[derive(Debug, Clone, PartialEq)]
struct Said {
    words: String,
    /// It is a refusal, said since then; none: an end, said until the next
    /// press.
    refused: Option<f64>,
}

/// The PA key.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Pa {
    stage: Stage,
    /// The recording, its length, and the place asked for or told last.
    file: String,
    len_ms: u64,
    at_ms: u64,
    /// The song plays, or will as soon as it can.
    plays: bool,
    said: Option<Said>,
    /// The song came to its end in the hall: its length.
    over: Option<u64>,
}

/// Whether `ms` or more passed from `since` to `now`.
fn passed(since: f64, now: f64, ms: f64) -> bool {
    now - since >= ms
}

/// What is in the way, as the end of a sentence.
fn reason(why: HallWhy) -> &'static str {
    match why {
        HallWhy::Band => "the band plays",
        HallWhy::BandUnknown => "the band's Live is not heard",
        HallWhy::Speech => "somebody speaks",
        HallWhy::Music => "music plays",
        HallWhy::Unheard => "it is not known yet whether it is quiet there",
        HallWhy::Master => "the master Live does not answer",
        HallWhy::File => "this recording cannot be read",
        HallWhy::Refused => "the master Live does not take the song",
        HallWhy::Taken => "another page plays there",
        HallWhy::Gone => "the hub did not hear this page",
    }
}

fn refusal(why: HallWhy) -> String {
    let head = match why {
        HallWhy::Band | HallWhy::Speech | HallWhy::Music => "The hall is in use",
        _ => "Not in the hall",
    };
    format!("{head}: {}", reason(why))
}

fn ending(why: HallWhy) -> String {
    format!("Stopped in the hall: {}", reason(why))
}

impl Pa {
    /// The key is on: the page keeps its socket, and its own player silent.
    pub fn on(&self) -> bool {
        self.stage != Stage::Off
    }

    pub fn plays(&self) -> bool {
        self.plays
    }

    /// Where the song sounds, or will soon.
    pub fn sounds(&self) -> &'static str {
        match self.stage {
            Stage::Off => HERE,
            Stage::Waits(_) | Stage::Asked(_) | Stage::Held(HallPhase::Loading, _) => SOON,
            Stage::Held(..) => THERE,
        }
    }

    /// The line under the player.
    pub fn said(&self) -> Option<&str> {
        self.said.as_ref().map(|said| said.words.as_str())
    }

    /// The hall was refused just now: the key stands dimmed.
    pub fn refused(&self) -> bool {
        let refused = |said: &Said| said.refused.is_some();
        !self.on() && self.said.as_ref().is_some_and(refused)
    }

    /// Where the song is at `now`; none while the key is off.
    pub fn place(&self, now: f64) -> Option<u64> {
        let gone = match self.stage {
            Stage::Off => return None,
            Stage::Held(HallPhase::Playing, since) => (now - since).max(0.0) as u64,
            _ => 0,
        };
        Some((self.at_ms + gone).min(self.len_ms))
    }

    /// Where the page's own player goes on: the key was on `before` and is
    /// off now. At the song's end, it stands where it ends here too.
    pub fn left(&self, before: &Self, now: f64) -> Option<u64> {
        if self.on() {
            return None;
        }
        let place = before.place(now)?;
        Some(self.over.unwrap_or(place))
    }

    /// The key is pressed while it is off: `song` goes to the hall from
    /// `at_ms` on, playing if it `plays` here.
    pub fn press(&mut self, song: &ReviewTake, at_ms: u64, plays: bool, now: f64) {
        self.stage = Stage::Waits(now);
        self.takes(song, at_ms, plays);
    }

    fn takes(&mut self, song: &ReviewTake, at_ms: u64, plays: bool) {
        self.file = song.file.clone();
        self.len_ms = song.len_ms;
        self.at_ms = at_ms;
        self.plays = plays;
        self.said = None;
        self.over = None;
    }

    /// The key is given back: what to tell the hub.
    pub fn release(&mut self) -> HallAsk {
        *self = Self::default();
        HallAsk::Off
    }

    /// Another song is open on the page: what to ask for. Nothing while the
    /// key is off, or the hub is not heard yet.
    pub fn open(&mut self, song: &ReviewTake, play: bool, now: f64) -> Option<HallAsk> {
        match self.stage {
            Stage::Off => {
                self.said = None;
                None
            }
            Stage::Waits(_) => {
                self.takes(song, 0, play);
                None
            }
            Stage::Asked(_) | Stage::Held(..) => {
                self.takes(song, 0, play);
                Some(self.asks(now))
            }
        }
    }

    /// The hub is asked for the song.
    fn asks(&mut self, now: f64) -> HallAsk {
        self.stage = Stage::Asked(now);
        HallAsk::Open {
            file: self.file.clone(),
            at_ms: self.at_ms,
            play: self.plays,
        }
    }

    /// Play or pause.
    pub fn toggle(&mut self) -> Option<HallAsk> {
        self.plays = !self.plays && self.on();
        let ask = if self.plays {
            HallAsk::Play
        } else {
            HallAsk::Pause
        };
        self.heard().then_some(ask)
    }

    /// The page's song goes: silence.
    pub fn pause(&mut self) -> Option<HallAsk> {
        if self.plays { self.toggle() } else { None }
    }

    /// A jump to `t` at `now`: it stands there until the hub says more.
    pub fn seek(&mut self, t: u64, now: f64) -> Option<HallAsk> {
        self.at_ms = t;
        if let Stage::Held(_, since) = &mut self.stage {
            *since = now;
        }
        self.heard().then_some(HallAsk::Place { at_ms: t })
    }

    /// The hub was asked for the song: from now on it hears what changes.
    fn heard(&self) -> bool {
        matches!(self.stage, Stage::Asked(_) | Stage::Held(..))
    }

    /// The hub's word: what to ask for now.
    pub fn told(&mut self, state: &HallState, now: f64) -> Option<HallAsk> {
        match self.stage {
            Stage::Off => {}
            // The first word: the hub is there.
            Stage::Waits(_) => return Some(self.asks(now)),
            Stage::Asked(_) if !state.mine => {
                if let Some(why) = state.why {
                    self.ends(refusal(why), Some(now));
                }
            }
            Stage::Held(..) if !state.mine => match state.why {
                Some(why) => self.ends(ending(why), None),
                None => {
                    let len_ms = self.len_ms;
                    *self = Self::default();
                    self.over = Some(len_ms);
                }
            },
            // The hub's last word of the song before it.
            Stage::Asked(_) if state.file.as_ref() != Some(&self.file) => {}
            Stage::Asked(_) | Stage::Held(..) => self.held(state, now),
        }
        None
    }

    /// The song is the hall's, for this page.
    fn held(&mut self, state: &HallState, now: f64) {
        self.stage = Stage::Held(state.phase, now);
        self.at_ms = state.at_ms;
        match state.phase {
            HallPhase::Playing => self.plays = true,
            HallPhase::Paused => self.plays = false,
            HallPhase::Loading | HallPhase::Off => {}
        }
        // With one, a play was refused and the song stays loaded.
        self.said = state.why.map(|why| Said {
            words: refusal(why),
            refused: Some(now),
        });
    }

    /// The socket closed: the hub ends the sound then.
    pub fn lost(&mut self) {
        if self.heard() {
            self.ends(LOST_HUB.to_string(), None);
        }
    }

    /// Something is over at `now`: a press the hub did not answer, or a
    /// refusal that was shown long enough.
    pub fn due(&self, now: f64) -> bool {
        self.unanswered(now) || self.shown(now)
    }

    fn unanswered(&self, now: f64) -> bool {
        match self.stage {
            Stage::Waits(since) | Stage::Asked(since) => passed(since, now, NO_HUB_MS),
            Stage::Off | Stage::Held(..) => false,
        }
    }

    fn shown(&self, now: f64) -> bool {
        let since = self.said.as_ref().and_then(|said| said.refused);
        since.is_some_and(|since| passed(since, now, REFUSED_MS))
    }

    /// What is due at `now`.
    pub fn tick(&mut self, now: f64) {
        if self.unanswered(now) {
            self.ends(NO_HUB.to_string(), Some(now));
        } else if self.shown(now) {
            self.said = None;
        }
    }

    fn ends(&mut self, words: String, refused: Option<f64>) {
        *self = Self::default();
        self.said = Some(Said { words, refused });
    }
}

#[cfg(test)]
#[path = "hall/tests.rs"]
mod tests;
