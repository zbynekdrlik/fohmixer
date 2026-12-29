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
//!   waits. A song that is still there is the page's again.
//! - **Everything the page asks has a number**, higher than all before it and
//!   no other page's, and a song in the hall that of its ask: the hub's word
//!   is about it or about something else, and the hub knows the page's last
//!   word, however late each of them comes.
//! - **Nothing begins to sound late.** What was not asked for within
//!   [`NO_HUB_MS`] of its press, or was picked while no hub was heard, is
//!   made ready in the hall and stands. A play and a jump with no hub are
//!   refused. What is on its way for longer the hub refuses: a press goes
//!   with its time on the hub's clock.
//! - **What makes silence is never lost.** The key's end and a pause are kept
//!   for the hub until it says that they are done; the glue tells it without
//!   the socket too ([`Pa::hush`]).

use fohmixer_proto::review::hall::{HallAsk, HallPhase, HallState, HallWhy, reaches};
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

/// The open song with the key on; times are the page's clock, ms.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Stage {
    Off,
    /// The hub does not say yet that it has it.
    Asks,
    /// It has it, and said so then.
    Held(HallPhase, f64),
}

/// The page's socket.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Link {
    /// No hub is heard with it.
    Away,
    /// The hub is asked for the song of before the loss, or the sleep.
    Back,
    Here,
}

/// What the page says under its player.
#[derive(Debug, Clone, PartialEq)]
struct Said {
    words: String,
    /// It is a refusal, said since then; none: an end, said until the next
    /// press.
    refused: Option<f64>,
}

/// The key.
#[derive(Debug, Clone, PartialEq)]
pub struct Pa {
    stage: Stage,
    link: Link,
    /// The number of what the page asked last, and of the ask for the open
    /// song; that one is 0 as long as the hub was not asked for it.
    count: u64,
    hold: u64,
    /// The hub's clock is ahead of the page's by so much at least.
    ahead: f64,
    /// The hub was asked for a song: it may have one of this page's.
    there: bool,
    /// When the open song was picked, or the key pressed.
    picked: f64,
    /// The hub is waited for since then.
    since: f64,
    /// The recording, its length, and the place asked for or told last.
    file: String,
    len_ms: u64,
    at_ms: u64,
    /// The song plays, or will as soon as it can.
    plays: bool,
    /// The number of a pause here: only a play here makes it sound again.
    stands: Option<u64>,
    /// The key is off, by the ask of this number, and the hub does not say
    /// so yet.
    leaves: Option<u64>,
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
        HallWhy::Late => "the press came too late",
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
    /// The key of a page whose asks are numbered from `first` on
    /// ([`fohmixer_proto::review::hall::first_number`]).
    pub fn new(first: u64) -> Self {
        Self {
            stage: Stage::Off,
            link: Link::Away,
            count: first,
            hold: 0,
            ahead: f64::NEG_INFINITY,
            there: false,
            picked: 0.0,
            since: 0.0,
            file: String::new(),
            len_ms: 0,
            at_ms: 0,
            plays: false,
            stands: None,
            leaves: None,
            said: None,
            over: None,
        }
    }

    fn clear(&mut self) {
        *self = Self::new(self.count);
    }

    fn next(&mut self) -> u64 {
        self.count += 1;
        self.count
    }

    /// The page's time `at` on the hub's clock.
    fn hubs(&self, at: f64) -> i64 {
        (at + self.ahead) as i64
    }

    /// The key is on: the page's own player is silent.
    pub fn on(&self) -> bool {
        self.holds() && self.leaves.is_none()
    }

    /// The page needs its socket: the key is on, or the hub does not say
    /// yet that it is off.
    pub fn holds(&self) -> bool {
        self.stage != Stage::Off
    }

    pub fn plays(&self) -> bool {
        self.plays
    }

    /// What has to be silent there, and the hub does not say that it is. It
    /// may be told so any number of times, however late.
    pub fn hush(&self) -> Option<HallAsk> {
        if let Some(n) = self.leaves {
            return Some(HallAsk::Off { n });
        }
        let n = self.stands?;
        let silent = matches!(self.stage, Stage::Held(HallPhase::Paused, _));
        (!silent).then_some(HallAsk::Pause { n })
    }

    /// Whether `ask`, which was to be heard once, is still to be: a pause
    /// until a play, an end for ever, as it is of the songs before it only.
    pub fn wants(&self, ask: &HallAsk) -> bool {
        matches!(ask, HallAsk::Off { .. }) || self.hush().as_ref() == Some(ask)
    }

    /// The hub may have a song of this page, and this page may go without a
    /// word that is heard: what ends it then, as [`HallAsk::Off`]'s number. A
    /// page that the hub knows to be in use it misses by itself; what that
    /// one kept, a tab made as its copy would send.
    pub fn kept(&self, hidden: bool) -> Option<u64> {
        let goes = hidden || self.leaves.is_some() || self.link != Link::Here;
        (goes && self.there && self.holds()).then_some(self.count)
    }

    /// The hub that may have the song is not heard, or did not give it back
    /// yet.
    pub fn waits(&self) -> bool {
        self.on() && self.there && self.link != Link::Here
    }

    /// Where the song sounds, or will soon; `muted`: the PA is.
    pub fn sounds(&self, muted: bool) -> &'static str {
        match self.stage {
            _ if !self.on() => HERE,
            _ if self.waits() => AGAIN,
            Stage::Off | Stage::Asks | Stage::Held(HallPhase::Loading, _) => SOON,
            Stage::Held(..) if muted => MUTED,
            Stage::Held(..) => THERE,
        }
    }

    /// The song is in the hall and the PA is `muted`: the page says how it
    /// opens.
    pub fn shut(&self, muted: bool) -> bool {
        self.sounds(muted) == MUTED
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
            Stage::Held(HallPhase::Playing, said) => (now - said).max(0.0) as u64,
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
        self.picked = now;
        self.takes(song, at_ms, plays, now)
    }

    /// Another song, `picked` then, is open on the page: what to ask for.
    /// Nothing while the key is off.
    pub fn open(
        &mut self,
        song: &ReviewTake,
        play: bool,
        picked: f64,
        now: f64,
    ) -> Option<HallAsk> {
        if self.on() {
            self.picked = picked;
            return self.takes(song, 0, play, now);
        }
        if self.leaves.is_none() {
            self.said = None;
        }
        None
    }

    fn takes(&mut self, song: &ReviewTake, at_ms: u64, play: bool, now: f64) -> Option<HallAsk> {
        *self = Self {
            stage: Stage::Asks,
            link: self.link,
            ahead: self.ahead,
            there: self.there,
            picked: self.picked,
            since: now,
            file: song.file.clone(),
            len_ms: song.len_ms,
            at_ms,
            plays: play && !self.lost_now(),
            stands: self.stands,
            ..Self::new(self.count)
        };
        // After a sleep the hub's next word tells its clock first.
        (self.link == Link::Here).then(|| self.asks(now))
    }

    /// The hub is asked for the song. One picked too long ago stands.
    fn asks(&mut self, now: f64) -> HallAsk {
        self.link = Link::Here;
        self.there = true;
        self.since = now;
        self.said = None;
        self.plays &= !passed(self.picked, now, NO_HUB_MS);
        // It is asked for as it stands, and ends the one before.
        self.stands = None;
        self.hold = self.next();
        HallAsk::Open {
            n: self.hold,
            file: self.file.clone(),
            at_ms: self.at_ms,
            play: self.plays,
            asked_ms: self.hubs(self.picked),
        }
    }

    /// The key is given back: what to tell the hub. One that is not heard is
    /// told once it is.
    pub fn release(&mut self, now: f64) -> Option<HallAsk> {
        if !self.holds() {
            return None;
        }
        if !self.there {
            self.clear();
            return None;
        }
        let n = self.next();
        self.leaves = Some(n);
        self.plays = false;
        self.stands = None;
        self.said = None;
        self.since = now;
        (self.link != Link::Away).then_some(HallAsk::Off { n })
    }

    /// The hub that may have the song is not heard.
    fn lost_now(&self) -> bool {
        self.there && self.link == Link::Away
    }

    /// Play or pause.
    pub fn toggle(&mut self, now: f64) -> Option<HallAsk> {
        if !self.on() || (self.waits() && !self.plays) {
            return None;
        }
        self.plays = !self.plays;
        self.stands = None;
        if !self.there {
            // It is how the song will begin.
            self.picked = now;
            return None;
        }
        let n = self.next();
        let ask = if self.plays {
            let asked_ms = self.hubs(now);
            HallAsk::Play { n, asked_ms }
        } else {
            self.stands = Some(n);
            HallAsk::Pause { n }
        };
        (self.link != Link::Away).then_some(ask)
    }

    /// The page's song goes: silence. The page may not have heard yet that it
    /// plays.
    pub fn pause(&mut self, now: f64) -> Option<HallAsk> {
        self.plays = self.on();
        self.toggle(now)
    }

    /// A jump to `t` at `now`: it stands there until the hub says more.
    pub fn seek(&mut self, t: u64, now: f64) -> Option<HallAsk> {
        if self.lost_now() {
            return None;
        }
        self.at_ms = t;
        if let Stage::Held(_, said) = &mut self.stage {
            *said = now;
        }
        (self.link != Link::Away).then_some(HallAsk::Place { at_ms: t })
    }

    /// The hub's word: what to ask for now.
    pub fn told(&mut self, state: &HallState, now: f64) -> Option<HallAsk> {
        if self.holds() {
            // The word that was the shortest on its way is the nearest.
            self.ahead = self.ahead.max(state.now_ms as f64 - now);
        }
        let ours = state.hold == Some(self.hold);
        if let Some(n) = self.leaves {
            return self.leaving(n, state);
        }
        match (self.stage, self.link) {
            (Stage::Off, _) => {}
            (_, Link::Away) if ours => {
                self.link = Link::Back;
                self.since = now;
                return Some(HallAsk::Back { hold: self.hold });
            }
            (Stage::Asks, Link::Away) => return Some(self.asks(now)),
            (Stage::Asks, _) if self.hold == 0 => return Some(self.asks(now)),
            (Stage::Held(..), Link::Away) => self.is_gone(now),
            _ if ours && state.mine => return self.held(state, now),
            // The hub's last word of the song before it.
            _ if state.mine => {}
            (Stage::Asks, _) => {
                let why = state.why?;
                self.ends(refusal(why), Some(now));
                // It may be why the song before it ended, and not heard yet.
                return Some(HallAsk::Off { n: self.count });
            }
            (Stage::Held(..), Link::Here) => match state.why {
                Some(why) => self.ends(ending(why), None),
                None => self.is_over(),
            },
            (Stage::Held(..), Link::Back) => match state.why? {
                HallWhy::Gone => self.is_gone(now),
                why => self.ends(ending(why), None),
            },
        }
        None
    }

    /// The key is off; the hub is told once it is heard.
    fn leaving(&mut self, n: u64, state: &HallState) -> Option<HallAsk> {
        if !state.hold.is_some_and(|hold| reaches(n, hold)) {
            let said = self.said.take().filter(|said| said.refused.is_some());
            self.clear();
            self.said = said;
            return None;
        }
        let tells = self.link == Link::Away;
        self.link = Link::Here;
        tells.then_some(HallAsk::Off { n })
    }

    /// It came to its end there.
    fn is_over(&mut self) {
        let over = Some(self.len_ms);
        self.clear();
        self.over = over;
    }

    /// The hub that is heard again does not have the song: it came to its
    /// end meanwhile, or something ended it.
    fn is_gone(&mut self, now: f64) {
        if self.place(now) == Some(self.len_ms) {
            self.is_over();
        } else {
            self.ends(OVER.to_string(), None);
        }
    }

    /// The song is the hall's, for this page. A pause pressed while no hub
    /// was heard is told now.
    fn held(&mut self, state: &HallState, now: f64) -> Option<HallAsk> {
        let back = std::mem::replace(&mut self.link, Link::Here) == Link::Back;
        self.stage = Stage::Held(state.phase, now);
        self.at_ms = state.at_ms;
        match state.phase {
            HallPhase::Playing => self.plays = self.stands.is_none(),
            HallPhase::Paused => self.plays = false,
            HallPhase::Loading | HallPhase::Off => {}
        }
        // With one, a play was refused and the song stays loaded.
        self.said = state.why.map(|why| Said {
            words: refusal(why),
            refused: Some(now),
        });
        self.hush().filter(|_| back)
    }

    /// The socket closed. What became of the song the next one tells.
    pub fn lost(&mut self, now: f64) {
        if self.link == Link::Here {
            self.since = now;
        }
        self.link = Link::Away;
        // The next one may be of a hub that started again.
        self.ahead = f64::NEG_INFINITY;
    }

    /// Somebody looks at the page again: a hub that could not be heard while
    /// it slept has its time from now on. Its socket may be dead and still
    /// open, so it asks where its song is.
    pub fn seen(&mut self, now: f64) -> Option<HallAsk> {
        self.since = now;
        if !self.on() || self.link == Link::Away {
            return None;
        }
        self.link = Link::Back;
        Some(HallAsk::Back { hold: self.hold })
    }

    /// Something is over at `now`: a wait for the hub, or a refusal that was
    /// shown long enough.
    pub fn due(&self, now: f64) -> bool {
        self.unanswered(now) || self.shown(now)
    }

    fn unanswered(&self, now: f64) -> bool {
        let waits = match self.stage {
            Stage::Off => false,
            Stage::Asks => true,
            Stage::Held(..) => self.leaves.is_some() || self.link != Link::Here,
        };
        // It is said once.
        waits && self.said.is_none() && passed(self.since, now, NO_HUB_MS)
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
        if self.leaves.is_some() || self.waits() {
            self.say(LOST_HUB.to_string(), None);
            return None;
        }
        // Asked, it may play all the same.
        let ask = self.release(now);
        self.say(NO_HUB.to_string(), Some(now));
        ask
    }

    fn say(&mut self, words: String, refused: Option<f64>) {
        self.said = Some(Said { words, refused });
    }

    fn ends(&mut self, words: String, refused: Option<f64>) {
        self.clear();
        self.say(words, refused);
    }
}

#[cfg(test)]
#[path = "hall/tests.rs"]
mod tests;
