//! A recording played in the hall (#344; the design comment on #344 of
//! 2026-12-28): the pure rule. The glue is `router/hall.rs`.
//!
//! The recording's file (`review/hall_file.rs`) is a clip in the first slot
//! of a track of its own in the master Live, from where it goes the band's
//! way to the PA. The rule never moves a fader and never opens a mute: what
//! it can ask for is [`Act`], and nothing else.
//!
//! - **One page holds it**: the last one that opened a recording. When that
//!   page is not heard for [`SILENT_MS`] while somebody looks at it, the
//!   sound ends. A closed socket alone ends nothing: the page may have
//!   another one by then, and takes its song up again with it
//!   ([`HallAsk::Back`]). A page that is left gives the hall back itself.
//! - **A hidden page's song plays on**, to its end: a browser lets such a
//!   page's timers run once a minute only, and a locked iPad's socket
//!   closes. One that stands is given back [`AWAY_MS`] after the page was
//!   hidden, or after it stopped if that was later; any other page ends it
//!   by opening one of its own.
//! - **Of two words of one page the later one counts**, whichever comes
//!   first ([`Word`]): a socket its page closed may still bring old ones, and
//!   a pause and an end come without one too. What asks for sound is void
//!   [`LATE_MS`] after its press.
//! - **It starts only** while the band's Live stands and the hall is quiet
//!   ([`Facts`]); not knowing is no. The quiet is asked at a start only, and
//!   not while our own sound is heard, nor [`OWN_MS`] after it: the hall is
//!   not quiet then by #334's rule, because of us.
//! - **It ends** when the band's Live starts or no longer says whether it
//!   plays, when the page gives it back or goes, when the master Live goes
//!   or does not do what was asked, and at the song's end.
//! - **Every end is a sweep** of the track: its clips stop, the one in the
//!   first slot is deleted, and the transport is stopped when our fire
//!   started it. The same sweep comes at each connection of the master
//!   Live, for a hub that went while it played, and again until it went
//!   through: nothing is loaded before the track is known to be clean.
//! - **A pause** stops the clip and leaves the transport; the way back, and
//!   a jump, is the clip's start moved and a new fire.
//!
//! Times are the hub's own clock in ms. An answer names the run (a file) or
//! the turn (a fire, a pause, a look) it is of; an older one is void.

use std::collections::{BTreeSet, VecDeque};
use std::path::PathBuf;

use fohmixer_proto::review::hall::{
    HallAsk, HallPhase, HallState, HallWhy, LATE_MS, page_of, reaches,
};

use crate::live::subs::ClientId;
use crate::review::hall_file::Ready;

/// A holding page silent this long is gone, as for the Stream Deck's keys.
pub const SILENT_MS: u64 = 2_000;
/// A hidden one's song may stand so long.
pub const AWAY_MS: u64 = 600_000;
/// So long after our own sound the hall may still not read as quiet: a
/// loudness is of the last 3 s, and #334's rule then waits 8 s for the end of
/// a pause.
pub const OWN_MS: u64 = 12_000;
/// How often the clip is looked at while it plays.
pub const LOOK_MS: u64 = 1_000;
/// The place is told again when Live's own is this far from it.
pub const DRIFT_MS: u64 = 200;
/// With no answer from Live the song counts as ended this long after its end.
pub const END_MS: u64 = 3_000;
/// The wait before a sweep that failed comes again.
pub const RETRY_MS: u64 = 500;
/// So many pages' last words are kept. One counts for a press at most
/// [`LATE_MS`] old.
const PAGES: usize = 64;

/// What is known of the hall at a start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Facts {
    pub now: u64,
    /// Whether the band's Live plays; none: not known.
    pub band: Option<bool>,
    /// Whether the hall is quiet by #334's rule, or why not.
    pub quiet: Result<(), HallWhy>,
}

/// What a sweep found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Found {
    /// A clip in the first slot; none: there is no such track.
    pub clip: Option<bool>,
    /// The master's transport ran.
    pub ran: bool,
}

/// What a look saw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Look {
    pub plays: bool,
    pub at_ms: u64,
}

/// What came of an act, or why it was not done: as the rule takes it, and
/// in words.
pub type Came<T> = Result<T, (HallWhy, String)>;

/// What the glue is asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Act {
    /// Make the file of this recording.
    Make {
        run: u64,
        file: String,
    },
    /// No file is wanted any more.
    Forget,
    /// Stop the track's clips and delete the one in its first slot.
    Sweep,
    /// Stop the master's transport.
    Halt,
    /// Put the file into the first slot.
    Load {
        run: u64,
        path: PathBuf,
    },
    /// Play it from there.
    Fire {
        turn: u64,
        at_ms: u64,
    },
    /// Stop the track's clips.
    Pause {
        turn: u64,
    },
    Look {
        turn: u64,
    },
    /// Every page is told the state, this one why it changed.
    Tell(Option<(ClientId, HallWhy)>),
    /// This page alone is told why nothing changed.
    Refuse(ClientId, HallWhy),
}

/// How far the held recording is.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Stage {
    /// Its file is being made.
    Making,
    /// The file waits for a clean track.
    Made(Ready),
    /// The rest is with Live: the length of the song, ms.
    Loading(u64),
    Paused(u64),
    /// Fired, not answered yet.
    Fired(u64),
    Playing {
        len: u64,
        /// When it stood at the held place.
        since: u64,
        /// When it is looked at next, and whether Live was asked already.
        look: u64,
        asked: bool,
    },
}

impl Stage {
    /// Whether Live has the clip, or may have it.
    fn in_live(&self) -> bool {
        !matches!(self, Self::Making | Self::Made(_))
    }

    fn sounds(&self) -> bool {
        matches!(self, Self::Fired(_) | Self::Playing { .. })
    }
}

#[derive(Debug, Clone)]
struct Hold {
    page: ClientId,
    /// When the page was heard last.
    heard: u64,
    /// Since when nobody looks at the page; none: somebody does.
    away: Option<u64>,
    /// When it sounded last, or was opened.
    sounded: u64,
    /// The number of the ask that opened it, and the hub's own.
    number: u64,
    run: u64,
    file: String,
    /// It sounds as soon as it is ready.
    play: bool,
    /// The place: while it plays, where it stood at `Stage::Playing::since`.
    at_ms: u64,
    stage: Stage,
}

impl Hold {
    /// Where the song would be at `now` had it no end.
    fn runs_to(&self, now: u64) -> u64 {
        match self.stage {
            Stage::Playing { since, .. } => self.at_ms + now.saturating_sub(since),
            _ => self.at_ms,
        }
    }

    fn len(&self) -> Option<u64> {
        match self.stage {
            Stage::Making | Stage::Made(_) => None,
            Stage::Loading(len) | Stage::Paused(len) | Stage::Fired(len) => Some(len),
            Stage::Playing { len, .. } => Some(len),
        }
    }

    /// Where the song is at `now`.
    fn place(&self, now: u64) -> u64 {
        self.runs_to(now).min(self.len().unwrap_or(u64::MAX))
    }

    fn phase(&self) -> HallPhase {
        match self.stage {
            Stage::Making | Stage::Made(_) | Stage::Loading(_) => HallPhase::Loading,
            Stage::Paused(_) => HallPhase::Paused,
            Stage::Fired(_) | Stage::Playing { .. } => HallPhase::Playing,
        }
    }
}

/// What a page asked last, by its own numbers.
#[derive(Debug, Clone, Copy)]
struct Word {
    page: u64,
    last: u64,
    /// The last song it opened, or gave up: one up to here is not opened.
    song: u64,
}

/// Whether the track is known to be clean.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sweep {
    /// A sweep is due from this time on.
    Due(u64),
    Asked,
    Clean,
}

/// Who started the master's transport, as far as this hub knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Started {
    /// Nothing yet: a clip on the track is from a hub before, and its fire
    /// started it.
    Unknown,
    /// Not we: nothing was fired since the last sweep.
    NotUs,
    /// We fired; whether it ran before our first fire, once Live said so.
    Fired(Option<bool>),
}

/// The rule's state.
#[derive(Debug)]
pub struct Hall {
    hold: Option<Hold>,
    /// The pages that say they are hidden.
    hidden: BTreeSet<ClientId>,
    /// Of the pages that asked for something, the newest at the end.
    words: VecDeque<Word>,
    runs: u64,
    turn: u64,
    /// The master Live is connected.
    online: bool,
    sweep: Sweep,
    started: Started,
    /// Until then the hall may hear us.
    ours_until: u64,
}

impl Default for Hall {
    fn default() -> Self {
        Self {
            hold: None,
            hidden: BTreeSet::new(),
            words: VecDeque::new(),
            runs: 0,
            turn: 0,
            online: false,
            sweep: Sweep::Due(0),
            started: Started::Unknown,
            ours_until: 0,
        }
    }
}

/// Whether what was pressed then was on its way for too long.
fn is_late(asked_ms: i64, facts: &Facts) -> bool {
    (facts.now as i64).saturating_sub(asked_ms) > LATE_MS
}

impl Hall {
    /// The state at `now` as `page` is told it.
    pub fn state(&self, page: ClientId, now: u64) -> HallState {
        let Some(hold) = &self.hold else {
            return HallState {
                now_ms: now,
                ..HallState::default()
            };
        };
        HallState {
            phase: hold.phase(),
            now_ms: now,
            hold: Some(hold.number),
            file: Some(hold.file.clone()),
            at_ms: hold.place(now),
            mine: hold.page == page,
            strip: None,
            why: None,
        }
    }

    /// Why what was asked for then may not sound now, if so.
    fn may(&self, asked_ms: i64, facts: &Facts) -> Result<(), HallWhy> {
        if is_late(asked_ms, facts) {
            return Err(HallWhy::Late);
        }
        self.gate(facts)
    }

    /// The same for a song. One that only stands may be of any time, as a
    /// page asks for it once it hears the hub again; it takes the hall from
    /// nobody then.
    fn may_open(&self, n: u64, play: bool, asked_ms: i64, facts: &Facts) -> Result<(), HallWhy> {
        let others = |hold: &Hold| page_of(hold.number) != page_of(n);
        if !play && is_late(asked_ms, facts) {
            return match self.hold.as_ref().is_some_and(others) {
                true => Err(HallWhy::Taken),
                false => self.gate(facts),
            };
        }
        self.may(asked_ms, facts)
    }

    /// Why nothing may sound now, if so.
    fn gate(&self, facts: &Facts) -> Result<(), HallWhy> {
        match facts.band {
            Some(true) => return Err(HallWhy::Band),
            None => return Err(HallWhy::BandUnknown),
            Some(false) => {}
        }
        if !self.online {
            return Err(HallWhy::Master);
        }
        let sounds = self.hold.as_ref().is_some_and(|hold| hold.stage.sounds());
        if sounds || facts.now < self.ours_until {
            return Ok(());
        }
        facts.quiet
    }

    /// The master Live connected: whatever a hub before left there ends.
    pub fn connected(&mut self) -> Vec<Act> {
        self.online = true;
        self.sweep = Sweep::Asked;
        vec![Act::Sweep]
    }

    /// The master Live went away.
    pub fn offline(&mut self, now: u64) -> Vec<Act> {
        self.online = false;
        self.release(Some(HallWhy::Master), now)
    }

    /// Whether the band's Live plays (none: it does not say).
    pub fn band(&mut self, plays: Option<bool>, now: u64) -> Vec<Act> {
        match plays {
            Some(false) => Vec::new(),
            Some(true) => self.release(Some(HallWhy::Band), now),
            None => self.release(Some(HallWhy::BandUnknown), now),
        }
    }

    /// `page` was heard.
    pub fn heard(&mut self, page: ClientId, now: u64) {
        if let Some(hold) = self.held_by(page) {
            hold.heard = now;
        }
    }

    /// `page` says whether it is hidden.
    pub fn seen(&mut self, page: ClientId, hidden: bool, now: u64) {
        if hidden {
            self.hidden.insert(page);
        } else {
            self.hidden.remove(&page);
        }
        if let Some(hold) = self.held_by(page) {
            hold.heard = now;
            hold.away = hidden.then(|| hold.away.unwrap_or(now));
        }
    }

    /// `page` closed its socket: what it holds waits for its next one, as
    /// long as for its next word.
    pub fn gone(&mut self, page: ClientId) {
        self.hidden.remove(&page);
    }

    /// `page` may ask for nothing any more: its login is over.
    pub fn barred(&mut self, page: ClientId, now: u64) -> Vec<Act> {
        match self.held_by(page) {
            Some(_) => self.release(None, now),
            None => Vec::new(),
        }
    }

    fn held_by(&mut self, page: ClientId) -> Option<&mut Hold> {
        self.hold.as_mut().filter(|hold| hold.page == page)
    }

    /// The hold that a page's ask `n` is of.
    fn named(&mut self, n: u64) -> Option<&mut Hold> {
        self.hold.as_mut().filter(|hold| reaches(n, hold.number))
    }

    /// What the page of `n` asked before.
    fn word(&mut self, n: u64) -> &mut Word {
        let page = page_of(n);
        let at = self.words.iter().position(|word| word.page == page);
        let at = at.unwrap_or_else(|| {
            if self.words.len() == PAGES {
                self.words.pop_front();
            }
            self.words.push_back(Word {
                page,
                last: 0,
                song: 0,
            });
            self.words.len() - 1
        });
        &mut self.words[at]
    }

    /// Whether that page asked for nothing after `n` that came here already.
    fn is_last(&mut self, n: u64) -> bool {
        let word = self.word(n);
        word.last = word.last.max(n);
        word.last == n
    }

    /// Whether the song `n` is to be opened: none after it was, and its page
    /// did not give it up.
    fn is_new(&mut self, n: u64) -> bool {
        let word = self.word(n);
        let new = n > word.song;
        word.song = word.song.max(n);
        new
    }

    /// What `page` asks for.
    pub fn ask(&mut self, page: ClientId, ask: HallAsk, facts: &Facts) -> Vec<Act> {
        match ask {
            HallAsk::Open {
                n,
                file,
                at_ms,
                play,
                asked_ms,
            } => {
                // What it asked since is a pause then.
                let play = self.is_last(n) && play;
                if !self.is_new(n) {
                    return Vec::new();
                }
                let may = self.may_open(n, play, asked_ms, facts);
                self.open(page, n, (file, at_ms, play), may, facts.now)
            }
            HallAsk::Play { n, asked_ms } if self.is_last(n) => self.play(page, asked_ms, facts),
            HallAsk::Pause { n } if self.is_last(n) => self.pause(n, facts.now),
            HallAsk::Play { .. } | HallAsk::Pause { .. } => Vec::new(),
            HallAsk::Place { at_ms } => self.place(page, at_ms),
            HallAsk::Back { hold } => self.back(page, hold, facts.now),
            HallAsk::Off { n } => {
                self.is_last(n);
                self.is_new(n);
                match self.named(n) {
                    Some(_) => self.release(None, facts.now),
                    // Its page waits for the word that it is over.
                    None => vec![Act::Tell(None)],
                }
            }
        }
    }

    fn open(
        &mut self,
        page: ClientId,
        number: u64,
        (file, at_ms, play): (String, u64, bool),
        may: Result<(), HallWhy>,
        now: u64,
    ) -> Vec<Act> {
        if let Err(why) = may {
            // A page that holds another song shows this one already.
            return match self.held_by(page) {
                Some(_) => self.release(Some(why), now),
                None => vec![Act::Refuse(page, why)],
            };
        }
        let (before, mut acts) = self.take(now);
        self.runs += 1;
        self.hold = Some(Hold {
            page,
            heard: now,
            away: self.hidden.contains(&page).then_some(now),
            sounded: now,
            number,
            run: self.runs,
            file: file.clone(),
            play,
            at_ms,
            stage: Stage::Making,
        });
        acts.push(Act::Make {
            run: self.runs,
            file,
        });
        let other = before.filter(|before| *before != page);
        acts.push(Act::Tell(other.map(|other| (other, HallWhy::Taken))));
        acts
    }

    /// `page` had that hold with a socket before this one.
    fn back(&mut self, page: ClientId, number: u64, now: u64) -> Vec<Act> {
        let hidden = self.hidden.contains(&page);
        match &mut self.hold {
            // A later socket of it was here already.
            Some(hold) if hold.number == number && page < hold.page => Vec::new(),
            Some(hold) if hold.number == number => {
                hold.page = page;
                hold.away = hidden.then(|| hold.away.unwrap_or(now));
                hold.heard = now;
                vec![Act::Tell(None)]
            }
            Some(_) => vec![Act::Refuse(page, HallWhy::Taken)],
            None => vec![Act::Refuse(page, HallWhy::Gone)],
        }
    }

    fn play(&mut self, page: ClientId, asked_ms: i64, facts: &Facts) -> Vec<Act> {
        let may = self.may(asked_ms, facts);
        let Some(hold) = self.held_by(page) else {
            return Vec::new();
        };
        hold.play |= may != Err(HallWhy::Late);
        match (&hold.stage, may) {
            (Stage::Paused(_), Ok(())) => self.fire(),
            (Stage::Paused(_), Err(why)) => vec![Act::Refuse(page, why)],
            _ => Vec::new(),
        }
    }

    fn pause(&mut self, number: u64, now: u64) -> Vec<Act> {
        let turn = self.turn + 1;
        let Some(hold) = self.named(number) else {
            return Vec::new();
        };
        hold.play = false;
        if !hold.stage.sounds() {
            return Vec::new();
        }
        let len = hold.len().unwrap_or_default();
        hold.at_ms = hold.place(now);
        hold.stage = Stage::Paused(len);
        self.turn = turn;
        self.ours_until = now + OWN_MS;
        vec![Act::Pause { turn }, Act::Tell(None)]
    }

    fn place(&mut self, page: ClientId, at_ms: u64) -> Vec<Act> {
        let Some(hold) = self.held_by(page) else {
            return Vec::new();
        };
        hold.at_ms = at_ms;
        if hold.stage.sounds() {
            return self.fire();
        }
        vec![Act::Tell(None)]
    }

    /// The loaded clip plays from the held place. Its last moment at most:
    /// Live takes no start at a clip's end.
    fn fire(&mut self) -> Vec<Act> {
        let Some((hold, len)) = self
            .hold
            .as_mut()
            .and_then(|hold| hold.len().map(|len| (hold, len)))
        else {
            return Vec::new();
        };
        self.turn += 1;
        if !matches!(self.started, Started::Fired(_)) {
            self.started = Started::Fired(None);
        }
        hold.at_ms = hold.at_ms.min(len.saturating_sub(1));
        hold.stage = Stage::Fired(len);
        let fire = Act::Fire {
            turn: self.turn,
            at_ms: hold.at_ms,
        };
        vec![fire, Act::Tell(None)]
    }

    /// Nobody holds the hall any more; who did, and what ends it.
    fn take(&mut self, now: u64) -> (Option<ClientId>, Vec<Act>) {
        let Some(hold) = self.hold.take() else {
            return (None, Vec::new());
        };
        self.turn += 1;
        if hold.stage.sounds() {
            self.ours_until = now + OWN_MS;
        }
        let mut acts = vec![Act::Forget];
        // With Live gone the next connection sweeps.
        if hold.stage.in_live() && self.online {
            self.sweep = Sweep::Asked;
            acts.push(Act::Sweep);
        }
        (Some(hold.page), acts)
    }

    /// The sound ends and the hall is given back.
    fn release(&mut self, why: Option<HallWhy>, now: u64) -> Vec<Act> {
        let (page, mut acts) = self.take(now);
        if let Some(page) = page {
            acts.push(Act::Tell(why.map(|why| (page, why))));
        }
        acts
    }

    /// The file of `run`.
    pub fn made(&mut self, run: u64, file: Result<Ready, HallWhy>, now: u64) -> Vec<Act> {
        let Some(hold) = self.hold.as_mut().filter(|hold| hold.run == run) else {
            return Vec::new();
        };
        match file {
            Ok(ready) => {
                hold.stage = Stage::Made(ready);
                self.load()
            }
            Err(why) => self.release(Some(why), now),
        }
    }

    /// A file that waits goes to Live once the track is clean.
    fn load(&mut self) -> Vec<Act> {
        let clean = self.sweep == Sweep::Clean;
        let Some(hold) = self.hold.as_mut().filter(|_| clean) else {
            return Vec::new();
        };
        let Stage::Made(ready) = &hold.stage else {
            return Vec::new();
        };
        let load = Act::Load {
            run: hold.run,
            path: ready.path.clone(),
        };
        hold.stage = Stage::Loading(ready.len_ms);
        vec![load]
    }

    /// A sweep's answer; none: it did not go through.
    pub fn swept(&mut self, found: Option<Found>, now: u64) -> Vec<Act> {
        let Some(found) = found else {
            self.sweep = Sweep::Due(now + RETRY_MS);
            let waits = matches!(&self.hold, Some(hold) if hold.stage != Stage::Making);
            return if waits {
                self.release(Some(HallWhy::Master), now)
            } else {
                Vec::new()
            };
        };
        self.sweep = Sweep::Clean;
        let ours = match std::mem::replace(&mut self.started, Started::NotUs) {
            Started::NotUs => false,
            // Its track has another name by now, so nothing else reaches it.
            Started::Fired(_) if found.clip.is_none() => true,
            Started::Fired(Some(ran)) => !ran,
            Started::Unknown | Started::Fired(None) => found.clip == Some(true),
        };
        let mut acts = Vec::new();
        if found.ran && ours {
            acts.push(Act::Halt);
        }
        acts.extend(self.load());
        acts
    }

    /// Live took the file of `run`, or why it did not.
    pub fn loaded(&mut self, run: u64, done: Result<(), HallWhy>, facts: &Facts) -> Vec<Act> {
        let Some(hold) = self.hold.as_mut().filter(|hold| hold.run == run) else {
            return Vec::new();
        };
        let Stage::Loading(len) = hold.stage else {
            return Vec::new();
        };
        if let Err(why) = done {
            return self.release(Some(why), facts.now);
        }
        hold.stage = Stage::Paused(len);
        hold.at_ms = hold.at_ms.min(len);
        if !hold.play {
            return vec![Act::Tell(None)];
        }
        // Making it took a while: the hall may be in use by now.
        match self.gate(facts) {
            Ok(()) => self.fire(),
            Err(why) => self.release(Some(why), facts.now),
        }
    }

    /// The answer to the fire `turn`: whether the transport ran before it.
    pub fn fired(&mut self, turn: u64, ran: Result<bool, HallWhy>, now: u64) -> Vec<Act> {
        // The first one's answer, also after the end: the next ones find it
        // running by us.
        if let (Ok(ran), Started::Fired(before @ None)) = (&ran, &mut self.started) {
            *before = Some(*ran);
        }
        let Some(hold) = self.hold.as_mut().filter(|_| turn == self.turn) else {
            return Vec::new();
        };
        let Stage::Fired(len) = hold.stage else {
            return Vec::new();
        };
        if let Err(why) = ran {
            return self.release(Some(why), now);
        }
        hold.stage = Stage::Playing {
            len,
            since: now,
            look: now + LOOK_MS,
            asked: false,
        };
        vec![Act::Tell(None)]
    }

    /// The answer to the pause `turn`: one that did not go through leaves
    /// the sound on, so all of it ends.
    pub fn paused(&mut self, turn: u64, done: Result<(), HallWhy>, now: u64) -> Vec<Act> {
        match done {
            Err(why) if turn == self.turn => self.release(Some(why), now),
            _ => Vec::new(),
        }
    }

    /// The answer to the look `turn`; none: Live did not say.
    pub fn looked(&mut self, turn: u64, seen: Option<Look>, now: u64) -> Vec<Act> {
        let Some(hold) = self.hold.as_mut().filter(|_| turn == self.turn) else {
            return Vec::new();
        };
        let place = hold.place(now);
        let Stage::Playing {
            since, look, asked, ..
        } = &mut hold.stage
        else {
            return Vec::new();
        };
        *asked = false;
        *look = now + LOOK_MS;
        match seen {
            None => Vec::new(),
            Some(seen) if !seen.plays => self.release(None, now),
            Some(seen) if place.abs_diff(seen.at_ms) >= DRIFT_MS => {
                *since = now;
                hold.at_ms = seen.at_ms;
                vec![Act::Tell(None)]
            }
            Some(_) => Vec::new(),
        }
    }

    /// The hub's beat: a silent page, a sweep that is due, a look.
    pub fn tick(&mut self, now: u64) -> Vec<Act> {
        let mut acts = Vec::new();
        if self.online && matches!(self.sweep, Sweep::Due(at) if at <= now) {
            self.sweep = Sweep::Asked;
            acts.push(Act::Sweep);
        }
        let turn = self.turn;
        let Some(hold) = &mut self.hold else {
            return acts;
        };
        if hold.stage.sounds() {
            hold.sounded = now;
        }
        let gone = match hold.away {
            Some(away) => now.saturating_sub(away.max(hold.sounded)) >= AWAY_MS,
            None => now.saturating_sub(hold.heard) >= SILENT_MS,
        };
        if gone {
            acts.extend(self.release(Some(HallWhy::Gone), now));
            return acts;
        }
        let to = hold.runs_to(now);
        if let Stage::Playing {
            len, look, asked, ..
        } = &mut hold.stage
        {
            if to >= *len + END_MS {
                acts.extend(self.release(None, now));
            } else if !*asked && (now >= *look || to >= *len) {
                *asked = true;
                acts.push(Act::Look { turn });
            }
        }
        acts
    }
}

#[cfg(test)]
#[path = "hall/tests.rs"]
mod tests;
