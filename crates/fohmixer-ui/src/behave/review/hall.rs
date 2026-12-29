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
//!
//! A song of a hidden page plays on (`rules/hall.rs` of the hub), and a page
//! that sleeps loses its socket, sometimes without knowing it for a while.
//! So:
//!
//! - **With a lost one the key stays on** until the hub is heard again and
//!   says what became of the song; after [`NO_HUB_MS`] the page says that it
//!   waits. A song that is still there is the page's again by its number
//!   ([`HallState::run`]).
//! - **Only what makes silence is kept** for a hub that is not heard: a
//!   pause, and the key. A play and a jump are refused: they would come at
//!   some later moment by themselves.
//! - **The key's end is over when the hub says so**: until then the page
//!   keeps its socket, with the key off already.

use fohmixer_proto::review::hall::{HallAsk, HallPhase, HallState, HallWhy};
use fohmixer_proto::review::reads::ReviewTake;

/// A press the hub has not answered for so long has no hub, ms.
pub const NO_HUB_MS: f64 = 5_000.0;
/// How long a refusal is shown, ms: what was in the way may be gone.
pub const REFUSED_MS: f64 = 10_000.0;
const HERE: &str = "Band mix to the PA";
const SOON: &str = "Loading for the hall";
const THERE: &str = "In the hall now, not here";
/// The PA is muted. What is fed before that mute sounds all the same, so it
/// does not say that nothing is heard.
const MUTED: &str = "PA is muted";
const AGAIN: &str = "Waiting for the hub";
const NO_HUB: &str = "Not in the hall: the hub does not answer";
const LOST_HUB: &str = "The hub does not answer: the song may still play in the hall";
const OVER: &str = "It does not play in the hall any more";

/// How far the page's press is with the hub; times are the page's clock, ms.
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
    /// The socket went while the hub had the song: what it said last, and
    /// when.
    Lost(HallPhase, f64, Wait),
}

/// The wait for a hub that had the song.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Wait {
    /// It counts from then, ms.
    since: f64,
    /// The hub is heard again, and was asked for the song or told of its
    /// end.
    heard: bool,
}

impl Wait {
    fn since(since: f64) -> Self {
        let heard = false;
        Self { since, heard }
    }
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
    /// The hub's number of the song that is, or was last, this page's there.
    run: Option<u64>,
    /// When the hub was asked for the open song; none once it has it.
    opened: Option<f64>,
    /// The key is off, and the hub does not say so yet.
    leaves: bool,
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
    /// The key is on: the page's own player is silent.
    pub fn on(&self) -> bool {
        self.holds() && !self.leaves
    }

    /// The page needs its socket: the key is on, or the hub does not know
    /// yet that it is off.
    pub fn holds(&self) -> bool {
        self.stage != Stage::Off
    }

    pub fn plays(&self) -> bool {
        self.plays
    }

    /// The number of the song that is, or was, this page's there.
    pub fn run(&self) -> Option<u64> {
        self.run
    }

    /// Where the song sounds, or will soon; `muted`: the PA is.
    pub fn sounds(&self, muted: bool) -> &'static str {
        match self.stage {
            _ if !self.on() => HERE,
            Stage::Off | Stage::Waits(_) | Stage::Asked(_) => SOON,
            Stage::Held(HallPhase::Loading, _) => SOON,
            Stage::Held(..) if muted => MUTED,
            Stage::Held(..) => THERE,
            Stage::Lost(..) => AGAIN,
        }
    }

    /// The song is in the hall and the PA is `muted`: the page says how it
    /// opens.
    pub fn shut(&self, muted: bool) -> bool {
        self.sounds(muted) == MUTED
    }

    /// The hub that has the song is not heard.
    pub fn waits(&self) -> bool {
        self.sounds(false) == AGAIN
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
        if !self.on() {
            return None;
        }
        let gone = match self.stage {
            Stage::Held(HallPhase::Playing, since) | Stage::Lost(HallPhase::Playing, since, _) => {
                (now - since).max(0.0) as u64
            }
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
    pub fn press(
        &mut self,
        song: &ReviewTake,
        at_ms: u64,
        plays: bool,
        now: f64,
    ) -> Option<HallAsk> {
        self.file = song.file.clone();
        self.len_ms = song.len_ms;
        self.at_ms = at_ms;
        self.plays = plays;
        self.said = None;
        self.over = None;
        self.leaves = false;
        if self.heard() {
            return Some(self.asks(now));
        }
        match self.stage {
            Stage::Off => self.stage = Stage::Waits(now),
            Stage::Lost(..) => {
                self.stage = Stage::Lost(HallPhase::Loading, now, Wait::since(now));
                self.opened = Some(now);
            }
            Stage::Waits(_) | Stage::Asked(_) | Stage::Held(..) => {}
        }
        None
    }

    /// The key is given back: what to tell the hub. One that is not heard is
    /// told once it is.
    pub fn release(&mut self) -> Option<HallAsk> {
        if let Stage::Off | Stage::Waits(_) = self.stage {
            *self = Self::default();
            return None;
        }
        self.leaves = true;
        self.plays = false;
        self.said = None;
        let run = self.run;
        self.heard().then_some(HallAsk::Off { run })
    }

    /// Another song is open on the page: what to ask for. Nothing while the
    /// key is off, or the hub is not heard.
    pub fn open(&mut self, song: &ReviewTake, play: bool, now: f64) -> Option<HallAsk> {
        if self.on() {
            return self.press(song, 0, play, now);
        }
        if !self.leaves {
            self.said = None;
        }
        None
    }

    /// The hub is asked for the song.
    fn asks(&mut self, now: f64) -> HallAsk {
        self.stage = Stage::Asked(now);
        self.opened = Some(now);
        HallAsk::Open {
            file: self.file.clone(),
            at_ms: self.at_ms,
            play: self.plays,
        }
    }

    /// Play or pause.
    pub fn toggle(&mut self) -> Option<HallAsk> {
        if !self.on() || (self.lost_now() && !self.plays) {
            return None;
        }
        self.plays = !self.plays;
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
        if self.lost_now() {
            return None;
        }
        self.at_ms = t;
        if let Stage::Held(_, since) | Stage::Lost(_, since, _) = &mut self.stage {
            *since = now;
        }
        self.heard().then_some(HallAsk::Place { at_ms: t })
    }

    /// The hub that had the song is not heard.
    fn lost_now(&self) -> bool {
        matches!(self.stage, Stage::Lost(_, _, Wait { heard: false, .. }))
    }

    /// The hub was asked for the song with the socket of now: it hears what
    /// changes.
    fn heard(&self) -> bool {
        !matches!(self.stage, Stage::Off | Stage::Waits(_)) && !self.lost_now()
    }

    /// The hub's word: what to ask for now.
    pub fn told(&mut self, state: &HallState, now: f64) -> Option<HallAsk> {
        if self.leaves {
            return self.leaving(state, now);
        }
        match self.stage {
            Stage::Off => {}
            // The first word: the hub is there.
            Stage::Waits(_) => return Some(self.asks(now)),
            Stage::Lost(..) if self.lost_now() => return self.again(state, now),
            // The hub's last word of the song before it.
            Stage::Asked(_) if state.mine && state.run == self.run => {}
            _ if state.mine => return self.held(state, now),
            Stage::Asked(_) => {
                if let Some(why) = state.why {
                    self.ends(refusal(why), Some(now));
                }
            }
            Stage::Held(..) => match state.why {
                Some(why) => self.ends(ending(why), None),
                None => self.is_over(),
            },
            Stage::Lost(..) => match state.why {
                Some(HallWhy::Gone) => self.is_gone(now),
                Some(why) => self.ends(ending(why), None),
                None => {}
            },
        }
        None
    }

    /// Whether the hub has this page's song: by its number, or by its name
    /// while the hub did not say the number.
    fn ours(&self, state: &HallState) -> bool {
        let named = self.opened.is_some() && self.here(state);
        state.run.is_some() && (state.run == self.run || named)
    }

    /// Whether the hub has the open song's recording.
    fn here(&self, state: &HallState) -> bool {
        state.file.as_ref() == Some(&self.file)
    }

    /// The first word after a lost socket. What was asked for a moment ago
    /// may not have been heard, so it is asked for again.
    fn again(&mut self, state: &HallState, now: f64) -> Option<HallAsk> {
        let ours = state.run.filter(|_| self.ours(state));
        let fresh = |opened| !passed(opened, now, NO_HUB_MS);
        if self.opened.is_some_and(fresh) || (ours.is_some() && !self.here(state)) {
            return Some(self.asks(now));
        }
        let Some(run) = ours else {
            self.is_gone(now);
            return None;
        };
        self.run = ours;
        self.hears(now);
        Some(HallAsk::Back { run })
    }

    /// The hub is heard again, and asked something.
    fn hears(&mut self, now: f64) {
        if let Stage::Lost(_, _, wait) = &mut self.stage {
            let (since, heard) = (now, true);
            *wait = Wait { since, heard };
        }
    }

    /// The key is off; the hub is told once it is heard.
    fn leaving(&mut self, state: &HallState, now: f64) -> Option<HallAsk> {
        if !self.ours(state) {
            let said = self.said.take().filter(|said| said.refused.is_some());
            *self = Self {
                said,
                ..Self::default()
            };
            return None;
        }
        let tells = self.lost_now();
        self.hears(now);
        tells.then_some(HallAsk::Off { run: state.run })
    }

    /// It came to its end there.
    fn is_over(&mut self) {
        let over = Some(self.len_ms);
        *self = Self {
            over,
            ..Self::default()
        };
    }

    /// The hub that is heard again does not have the song: it came to its
    /// end meanwhile, something ended it, or it never came there.
    fn is_gone(&mut self, now: f64) {
        if self.opened.is_some() {
            self.ends(refusal(HallWhy::Gone), Some(now));
        } else if self.place(now) == Some(self.len_ms) {
            self.is_over();
        } else {
            self.ends(OVER.to_string(), None);
        }
    }

    /// The song is the hall's, for this page. A pause pressed while no hub
    /// was heard counts now.
    fn held(&mut self, state: &HallState, now: f64) -> Option<HallAsk> {
        let stands = matches!(self.stage, Stage::Lost(..)) && !self.plays;
        self.stage = Stage::Held(state.phase, now);
        self.run = state.run;
        self.opened = None;
        self.at_ms = state.at_ms;
        match state.phase {
            HallPhase::Playing => self.plays = !stands,
            HallPhase::Paused => self.plays = false,
            HallPhase::Loading | HallPhase::Off => {}
        }
        // With one, a play was refused and the song stays loaded.
        self.said = state.why.map(|why| Said {
            words: refusal(why),
            refused: Some(now),
        });
        (stands && state.phase != HallPhase::Paused).then_some(HallAsk::Pause)
    }

    /// The socket closed. What became of the song the next one tells.
    pub fn lost(&mut self, now: f64) {
        self.stage = match self.stage {
            Stage::Asked(_) => Stage::Lost(HallPhase::Loading, now, Wait::since(now)),
            Stage::Held(phase, said) => Stage::Lost(phase, said, Wait::since(now)),
            Stage::Lost(phase, said, wait) => Stage::Lost(phase, said, Wait::since(wait.since)),
            Stage::Off | Stage::Waits(_) => return,
        };
    }

    /// Somebody looks at the page again: a hub that could not be heard while
    /// it slept has its time from now on.
    pub fn seen(&mut self, now: f64) {
        if let Stage::Asked(since) | Stage::Lost(_, _, Wait { since, .. }) = &mut self.stage {
            *since = now;
        }
    }

    /// Something is over at `now`: a wait for the hub, or a refusal that was
    /// shown long enough.
    pub fn due(&self, now: f64) -> bool {
        self.unanswered(now) || self.shown(now)
    }

    fn unanswered(&self, now: f64) -> bool {
        match self.stage {
            Stage::Waits(since) | Stage::Asked(since) if !self.leaves => {
                passed(since, now, NO_HUB_MS)
            }
            // It is said once.
            Stage::Lost(_, _, Wait { since, .. }) if self.said.is_none() => {
                passed(since, now, NO_HUB_MS)
            }
            _ => false,
        }
    }

    fn shown(&self, now: f64) -> bool {
        let since = self.said.as_ref().and_then(|said| said.refused);
        since.is_some_and(|since| passed(since, now, REFUSED_MS))
    }

    /// What is due at `now`, and what to tell the hub of it.
    pub fn tick(&mut self, now: f64) -> Option<HallAsk> {
        if self.shown(now) {
            self.said = None;
            return None;
        }
        if !self.unanswered(now) {
            return None;
        }
        if let Stage::Lost(..) = self.stage {
            self.say(LOST_HUB.to_string(), None);
            return None;
        }
        // Asked, it may play all the same.
        let ask = self.release();
        self.say(NO_HUB.to_string(), Some(now));
        ask
    }

    fn say(&mut self, words: String, refused: Option<f64>) {
        self.said = Some(Said { words, refused });
    }

    fn ends(&mut self, words: String, refused: Option<f64>) {
        *self = Self::default();
        self.say(words, refused);
    }
}

#[cfg(test)]
#[path = "hall/tests.rs"]
mod tests;
