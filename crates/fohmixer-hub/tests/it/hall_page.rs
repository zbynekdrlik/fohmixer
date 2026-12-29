//! The hall's rule and the REVIEW page's key together (#344): the real
//! [`Hall`] and the real [`Pa`], with a master Live, sockets and requests
//! made here. A network that stalls and drops, pages that hide, sleep and
//! are left, a hub that starts again and a band that starts to play come at
//! random, every run from its own seed; what has to hold whatever comes is
//! checked all the time ([`World::checks`]) and once everything is well
//! again ([`World::settled`]).

use std::collections::VecDeque;
use std::path::PathBuf;

use fohmixer_hub::review::hall_file::Ready;
use fohmixer_hub::rules::hall::{Act, Facts, Found, Hall, Look};
use fohmixer_proto::review::ReviewSong;
use fohmixer_proto::review::hall::{
    HallAsk, HallPhase, HallState, HallWhy, LATE_MS, first_number, page_of, reaches,
};
use fohmixer_proto::review::reads::{DayPart, ReviewTake};
use fohmixer_ui::behave::review::hall::Pa;

const STEP: u64 = 20;
/// No song ends within one run.
const LEN: u64 = 1_000_000;
/// A page replaces a socket that says nothing for so long.
const SILENCE: u64 = 3_000;
/// The glue's wait before a request comes again (`pages/review/hall.rs`).
const AGAIN: u64 = 3_000;
/// Nothing passes for so long at most, and for a page that sleeps, or on a
/// socket that its page has closed.
const STALL: u64 = 10_000;
const LONG: u64 = 80_000;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn upto(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    /// Once in `n` times.
    fn one_in(&mut self, n: u64) -> bool {
        self.upto(n) == 0
    }

    fn lag(&mut self) -> u64 {
        5 + self.upto(60)
    }
}

enum Up {
    Hidden(bool),
    Heard,
    Ask(HallAsk),
}

struct Socket {
    client: u64,
    up: VecDeque<(u64, Up)>,
    down: VecDeque<(u64, HallState)>,
    /// Nothing passes any more, whether its page knows it or not.
    dead: bool,
    /// The page closed it.
    left: bool,
    /// What its page said last comes from then on.
    late: u64,
}

/// One request for silence, again and again until it is answered.
struct Post {
    /// Of this page, also once that one is left.
    of: u64,
    ask: HallAsk,
    at: u64,
    /// It went once, in the press itself.
    sent: bool,
    answered: Option<u64>,
}

/// A song somebody picked, whose day and faders are still read.
struct Load {
    song: u64,
    play: bool,
    picked: u64,
    due: u64,
}

struct Page {
    pa: Pa,
    of: u64,
    socket: Option<Socket>,
    connects: u64,
    heard: u64,
    said: u64,
    hidden: bool,
    asleep: bool,
    posts: Vec<Post>,
    /// Nothing passes until then.
    stall: u64,
    /// When it last asked for sound, and for the hall at all.
    wanted: u64,
    pressed: u64,
    load: Option<Load>,
    /// It runs again, and is told only then that it is seen.
    wakes: Option<u64>,
    /// Its user's last press was for silence.
    stopped: bool,
    /// Since when it is awake with a network that works.
    well: u64,
    /// Since when it wants silence, and when the hub was last told so.
    quiet: u64,
    told: u64,
    /// What the tab keeps for the page after this one.
    kept: Option<u64>,
}

impl Page {
    fn new(of: u64, now: u64) -> Self {
        Self {
            pa: Pa::new(first_number(of)),
            of,
            socket: None,
            connects: 0,
            heard: now,
            said: 0,
            hidden: false,
            asleep: false,
            posts: Vec::new(),
            stall: 0,
            wanted: 0,
            pressed: 0,
            load: None,
            wakes: None,
            stopped: false,
            well: now,
            quiet: now,
            told: 0,
            kept: None,
        }
    }

    /// The page after this one in the same tab, whichever of the program's
    /// it is: `settle` of the glue. The requests of one that is only left
    /// inside the program go on.
    fn next(&mut self, of: u64, reloads: bool, now: u64) -> Self {
        let mut next = Self::new(of, now);
        next.stall = self.stall;
        next.kept = self.kept;
        if !reloads {
            next.posts = std::mem::take(&mut self.posts);
            return next;
        }
        next.posts.extend(self.kept.map(|n| Post {
            of: page_of(n),
            ask: HallAsk::Off { n },
            at: now + 500,
            sent: false,
            answered: None,
        }));
        next
    }

    fn seen(&mut self, now: u64, lag: u64) {
        self.wakes = None;
        self.hidden = false;
        if let Some(socket) = &mut self.socket {
            socket.up.push_back((now + lag, Up::Hidden(false)));
        }
        self.change(now, lag, Pa::seen);
    }

    /// `Hall::change` of the page's glue.
    fn change(&mut self, now: u64, lag: u64, make: impl FnOnce(&mut Pa, f64) -> Option<HallAsk>) {
        let before = self.pa.clone();
        let ask = make(&mut self.pa, now as f64);
        if let (Some(ask), Some(socket)) = (ask, &mut self.socket) {
            socket.up.push_back((now + lag, Up::Ask(ask)));
        }
        if before.kept(true).is_some() || self.pa.kept(true).is_some() {
            self.kept = self.pa.kept(self.hidden);
        }
        if let Some(ask) = self.pa.hush()
            && before.hush().as_ref() != Some(&ask)
        {
            self.posts.push(Post {
                of: self.of,
                ask,
                at: now,
                sent: false,
                answered: None,
            });
        }
        if self.pa.plays() && !before.plays() {
            self.wanted = now;
        }
        if before.plays() && !self.pa.plays() {
            self.quiet = now;
        }
    }
}

struct World {
    seed: u64,
    rng: Rng,
    now: u64,
    hall: Hall,
    /// The hub's starts so far: what Live answers to one before is nobody's.
    /// Its clock counts from the last one.
    hub: u64,
    born: u64,
    /// What Live has to do, in order.
    live: VecDeque<(u64, u64, Act)>,
    /// The files that are being made.
    files: Vec<(u64, u64, u64)>,
    clip: bool,
    /// Where the clip was fired from, and when.
    sounds: Option<(u64, u64)>,
    band: bool,
    clients: u64,
    pages: Vec<Page>,
    /// Sockets no page looks at any more.
    old: Vec<Socket>,
    /// Requests on their way: when they come, and of which page.
    posts: Vec<(u64, u64, HallAsk)>,
    log: VecDeque<String>,
}

fn take(n: u64) -> ReviewTake {
    ReviewTake {
        file: format!("song-{n}"),
        song: ReviewSong {
            number: 1,
            name: "First Song".into(),
            start: 0.0,
        },
        part: DayPart::Service,
        clock_s: 36_000,
        len_ms: LEN,
        gaps: None,
        backing: None,
    }
}

impl World {
    fn new(seed: u64) -> Self {
        let rng = Rng(seed);
        let pages = (0..2).map(|n| Page::new(100 * seed + n, 0)).collect();
        let mut world = Self {
            seed,
            rng,
            now: 0,
            hall: Hall::default(),
            hub: 0,
            born: 0,
            live: VecDeque::new(),
            files: Vec::new(),
            clip: false,
            sounds: None,
            band: false,
            clients: 0,
            pages,
            old: Vec::new(),
            posts: Vec::new(),
            log: VecDeque::new(),
        };
        let acts = world.hall.connected();
        world.act(acts);
        world
    }

    fn note(&mut self, text: String) {
        if self.log.len() == 60 {
            self.log.pop_front();
        }
        self.log.push_back(format!("{:>7} {text}", self.now));
    }

    fn fail(&self, why: &str) -> ! {
        for line in &self.log {
            eprintln!("{line}");
        }
        panic!("seed {} at {}: {why}", self.seed, self.now);
    }

    fn clock(&self) -> u64 {
        self.now - self.born
    }

    /// The hall as the page of `client` is told it.
    fn state(&self, client: u64) -> HallState {
        self.hall.state(client, self.clock())
    }

    fn facts(&self) -> Facts {
        Facts {
            now: self.clock(),
            band: Some(self.band),
            quiet: Ok(()),
        }
    }

    /// The hub's glue.
    fn act(&mut self, acts: Vec<Act>) {
        for act in acts {
            match act {
                Act::Make { run, .. } => {
                    let done = self.now + 50 + self.rng.upto(800);
                    self.files.push((done, self.hub, run));
                }
                Act::Forget => {}
                Act::Tell(why) => self.tell(why, None),
                Act::Refuse(to, why) => self.tell(Some((to, why)), Some(to)),
                act => {
                    if let Act::Fire { .. } = act {
                        self.fires();
                    }
                    let last = self.live.back().map_or(0, |(at, ..)| *at);
                    let at = last.max(self.now + self.rng.lag());
                    self.live.push_back((at, self.hub, act));
                }
            }
        }
    }

    fn tell(&mut self, why: Option<(u64, HallWhy)>, only: Option<u64>) {
        for n in 0..self.pages.len() {
            let lag = self.rng.lag();
            let Some(socket) = &mut self.pages[n].socket else {
                continue;
            };
            if only.is_some_and(|only| only != socket.client) {
                continue;
            }
            let mut state = self.hall.state(socket.client, self.now - self.born);
            state.why = why
                .filter(|(to, _)| *to == socket.client)
                .map(|(_, why)| why);
            socket.down.push_back((self.now + lag, state));
        }
    }

    /// What Live and the disk are done with.
    fn work(&mut self) {
        let done: Vec<_> = self
            .files
            .extract_if(.., |(at, ..)| *at <= self.now)
            .collect();
        for (_, hub, run) in done {
            let ready = Ready {
                path: PathBuf::from("/data/hall/hall-1.wav"),
                len_ms: LEN,
            };
            if hub == self.hub {
                let acts = self.hall.made(run, Ok(ready), self.clock());
                self.act(acts);
            }
        }
        while self.live.front().is_some_and(|(at, ..)| *at <= self.now) {
            let Some((_, hub, act)) = self.live.pop_front() else {
                return;
            };
            let (now, facts, ran) = (self.now, self.facts(), self.sounds.is_some());
            let clock = facts.now;
            let place = self.sounds.map(|(at, since)| at + now - since);
            let ours = hub == self.hub;
            let acts = match act {
                Act::Sweep => {
                    let clip = Some(std::mem::take(&mut self.clip));
                    self.sounds = None;
                    ours.then(|| self.hall.swept(Some(Found { clip, ran }), clock))
                }
                Act::Load { run, .. } => {
                    self.clip = true;
                    ours.then(|| self.hall.loaded(run, Ok(()), &facts))
                }
                Act::Fire { turn, at_ms } => {
                    self.note(format!("live fires from {at_ms}"));
                    if !self.clip {
                        self.fail("fired with no clip");
                    }
                    self.sounds = Some((at_ms, now));
                    ours.then(|| self.hall.fired(turn, Ok(ran), clock))
                }
                Act::Pause { turn } => {
                    self.sounds = None;
                    ours.then(|| self.hall.paused(turn, Ok(()), clock))
                }
                Act::Look { turn } => {
                    let look = Look {
                        plays: ran,
                        at_ms: place.unwrap_or_default(),
                    };
                    ours.then(|| self.hall.looked(turn, Some(look), clock))
                }
                _ => None,
            };
            self.act(acts.unwrap_or_default());
        }
    }

    /// Nothing begins to sound that nobody asked for just now.
    fn fires(&self) {
        let hold = self.state(0).hold;
        let owns = |page: &&Page| hold.is_some_and(|hold| page.owns(hold));
        // On its way at most, and the file.
        let late = LATE_MS as u64 + 1_500;
        if let Some(page) = self.pages.iter().find(owns)
            && self.sounds.is_none()
            && self.now - page.wanted > late
        {
            self.fail(&format!("page {} did not ask for this sound now", page.of));
        }
    }

    /// A page's word comes to the hub.
    fn heard(&mut self, client: u64, of: Option<u64>, up: Up) {
        let ask = match up {
            Up::Heard => return self.hall.heard(client, self.clock()),
            Up::Hidden(hidden) => return self.hall.seen(client, hidden, self.clock()),
            Up::Ask(ask) => ask,
        };
        self.note(format!("hub hears of {of:?} by {client}: {ask:?}"));
        let before = self.state(client);
        let opens = matches!(ask, HallAsk::Open { .. });
        let number = match ask {
            HallAsk::Open { n, .. } => Some(n),
            _ => None,
        };
        let facts = self.facts();
        let acts = self.hall.ask(client, ask, &facts);
        let after = self.state(client);
        let others = match (before.hold, of) {
            (Some(hold), Some(of)) => !reaches(first_number(of) + (1 << 20) - 1, hold),
            _ => false,
        };
        if others && !opens && before != after {
            self.fail("a page changed what another one holds");
        }
        let taker = self
            .pages
            .iter()
            .find(|page| number.is_some_and(|n| page.owns(n)));
        if let (Some(page), Some(held)) = (taker, before.hold)
            && !page.owns(held)
            && after.hold != before.hold
            && self.now - page.pressed > LATE_MS as u64 + 1_500
        {
            self.fail(&format!("page {} took the hall with no press now", page.of));
        }
        self.act(acts);
    }

    fn hub_starts_again(&mut self) {
        self.note("the hub starts again".into());
        self.hub += 1;
        self.born = self.now;
        self.hall = Hall::default();
        for page in &mut self.pages {
            if let Some(socket) = &mut page.socket {
                socket.dead = true;
            }
        }
        self.old.clear();
        let acts = self.hall.connected();
        self.act(acts);
    }

    /// Everything that is on its way.
    fn network(&mut self) {
        let now = self.now;
        for n in 0..self.pages.len() {
            let page = &mut self.pages[n];
            let of = page.of;
            if page.stall > now {
                continue;
            }
            let Some(socket) = &mut page.socket else {
                continue;
            };
            if socket.dead {
                continue;
            }
            let client = socket.client;
            let mut ups = Vec::new();
            while socket.up.front().is_some_and(|(at, _)| *at <= now) {
                ups.extend(socket.up.pop_front());
            }
            let mut downs = Vec::new();
            while !page.asleep && socket.down.front().is_some_and(|(at, _)| *at <= now) {
                downs.extend(socket.down.pop_front());
            }
            if !page.asleep {
                page.heard = now;
            }
            for (_, up) in ups {
                self.heard(client, Some(of), up);
            }
            for (_, state) in downs {
                self.told(n, &state);
            }
        }
        // A closed socket's last words still come.
        for mut socket in std::mem::take(&mut self.old) {
            let passes = !socket.dead && socket.late <= now;
            while passes && socket.up.front().is_some_and(|(at, _)| *at <= now) {
                if let Some((_, up)) = socket.up.pop_front() {
                    self.heard(socket.client, None, up);
                }
            }
            if socket.dead || (socket.left && socket.up.is_empty()) {
                self.hall.gone(socket.client);
            } else {
                self.old.push(socket);
            }
        }
        let come: Vec<_> = self.posts.extract_if(.., |(at, ..)| *at <= now).collect();
        for (_, of, ask) in come {
            self.heard(0, Some(of), Up::Ask(ask));
        }
    }

    fn told(&mut self, n: usize, state: &HallState) {
        let (now, lag) = (self.now, self.rng.lag());
        let of = self.pages[n].of;
        self.note(format!(
            "page {of} is told {:?} {:?} mine {} {:?}",
            state.phase, state.hold, state.mine, state.why
        ));
        let wanted = self.pages[n].wanted;
        self.pages[n].change(now, lag, |pa, clock| pa.told(state, clock));
        self.pages[n].wanted = wanted;
        if self.pages[n].stopped && self.pages[n].pa.plays() {
            self.fail("a song that was stopped plays again by itself");
        }
    }

    /// The requests of one page: the first in the press itself, also when it
    /// sleeps right after, the next ones while it is awake.
    fn requests(&mut self, n: usize, late: bool, lag: u64) {
        let now = self.now;
        let page = &mut self.pages[n];
        let (stall, asleep) = (page.stall, page.asleep);
        let mut kept = page.kept;
        page.posts.retain(|post| {
            let answered = !asleep && post.answered.is_some_and(|at| at <= now);
            if answered && kept.is_some_and(|n| post.ask == HallAsk::Off { n }) {
                kept = None;
            }
            !answered && (!post.sent || page.pa.wants(&post.ask))
        });
        page.kept = kept;
        let due = |post: &&mut Post| post.at <= now && !(asleep && post.sent);
        for post in page.posts.iter_mut().filter(due) {
            post.at = now + AGAIN;
            post.sent = true;
            if stall <= now {
                self.posts.push((now + lag, post.of, post.ask.clone()));
                post.answered = Some(now + 2 * lag);
                if post.of == page.of {
                    page.told = now;
                }
            } else if late {
                // It hangs, and comes all the same; its answer does not.
                self.posts.push((stall + lag, post.of, post.ask.clone()));
            }
        }
    }

    /// The glue of one page, but for its user.
    fn page(&mut self, n: usize) {
        let (now, lag) = (self.now, self.rng.lag());
        let late = self.rng.one_in(4);
        self.requests(n, late, lag);
        let page = &mut self.pages[n];
        if page.asleep {
            page.well = now + STEP;
            return;
        }
        if page.wakes.is_some_and(|at| at <= now) {
            page.seen(now, lag);
        }
        let read = |load: &mut Load| load.due <= now && page.stall <= now;
        if let Some(load) = page.load.take_if(read) {
            let song = take(load.song);
            page.change(now, lag, |pa, clock| {
                pa.open(&song, load.play, load.picked as f64, clock)
            });
            if page.pa.plays() {
                page.wanted = load.picked;
            }
        }
        if page.stall > now {
            page.well = page.stall;
        }
        // The socket stands for as long as the key needs it.
        if !page.pa.holds() {
            if let Some(mut socket) = page.socket.take() {
                socket.left = true;
                self.old.push(socket);
            }
            page.connects = 0;
        } else if page.socket.is_none() && page.connects <= now && page.stall <= now {
            self.clients += 1;
            let mut socket = Socket {
                client: self.clients,
                up: VecDeque::from([(now + lag, Up::Hidden(page.hidden))]),
                down: VecDeque::new(),
                dead: false,
                left: false,
                late: 0,
            };
            let first = self.hall.state(self.clients, now - self.born);
            socket.down.push_back((now + lag, first));
            page.heard = now;
            page.socket = Some(socket);
        } else if page.socket.is_some() && now - page.heard >= SILENCE {
            let old = page.socket.take();
            page.connects = now + 300;
            page.change(now, lag, |pa, clock| {
                pa.lost(clock);
                None
            });
            // It may still bring what the page said into it, for as long as
            // the net tries.
            let stall = page.stall;
            let (dead, more) = (self.rng.one_in(3), self.rng.upto(3));
            let more = [0, STALL, LONG][more as usize];
            let more = if more > 0 { self.rng.upto(more) } else { 0 };
            self.old.extend(old.map(|socket| Socket {
                dead: socket.dead || dead,
                left: true,
                late: stall.max(now) + more,
                ..socket
            }));
        }
        let page = &mut self.pages[n];
        let pings = if page.hidden { 1_000 } else { 100 };
        if let Some(socket) = &mut page.socket
            && now - page.said >= pings
        {
            page.said = now;
            socket.up.push_back((now + lag, Up::Heard));
        }
        if !page.hidden && page.pa.due(now as f64) {
            page.change(now, lag, Pa::tick);
        }
    }

    /// What happens to a page, or somebody does with it.
    fn happens(&mut self, n: usize) {
        let (now, lag) = (self.now, self.rng.lag());
        let of = self.pages[n].of;
        let what = self.rng.upto(24);
        let some = self.rng.upto(9);
        let plays = self.rng.upto(4) > 0;
        let page = &mut self.pages[n];
        if page.hidden && what < 15 {
            // Nobody looks at it, for a quarter of a minute or so.
            if some == 0 {
                self.shows(n);
            }
            return;
        }
        let song = take(some);
        // While a song is read the page has none of its keys.
        if page.load.is_some() && matches!(what, 0..=7 | 11..=12) {
            return;
        }
        let done = match what {
            0..=3 if page.pa.on() => {
                page.change(now, lag, Pa::release);
                "key off"
            }
            0..=3 => {
                page.change(now, lag, |pa, clock| {
                    pa.press(&song, 1_000 * some, plays, clock)
                });
                "key on"
            }
            4..=7 if page.pa.on() => {
                page.change(now, lag, Pa::toggle);
                "play or pause"
            }
            8..=10 if page.pa.on() => {
                // Its day is read for a while first.
                page.load = Some(Load {
                    song: some,
                    play: plays,
                    picked: now,
                    due: now + 900 * some,
                });
                page.change(now, lag, Pa::pause);
                "another song"
            }
            11..=12 if page.pa.on() => {
                page.change(now, lag, |pa, clock| pa.seek(2_000 * some, clock));
                if page.pa.plays() {
                    page.wanted = now;
                }
                "a jump"
            }
            13..=14 => {
                // Its page is left inside the program, loaded again, or gone
                // without a word, as one that the iPad ended in its sleep.
                let (reloads, crashes) = (some > 2, some > 6);
                if !crashes {
                    page.change(now, lag, Pa::release);
                }
                let late = self.rng.one_in(4);
                self.requests(n, late, lag);
                let next_of = of + 50 + self.rng.upto(1 << 20);
                let page = &mut self.pages[n];
                let old = page.socket.take();
                let late = page.stall;
                *page = page.next(next_of, reloads, now);
                self.old.extend(old.map(|socket| Socket {
                    left: true,
                    late,
                    ..socket
                }));
                self.note(format!(
                    "page {of} is left for {next_of}, reloads {reloads}, crashes {crashes}"
                ));
                return;
            }
            15..=17 if page.stall <= now => {
                page.stall = now + 200 + (STALL - 200) * some / 8;
                "nothing passes"
            }
            18..=19 => {
                if let Some(socket) = &mut page.socket {
                    socket.dead = true;
                }
                "its socket dies"
            }
            20..=22 if !page.hidden => {
                page.hidden = true;
                page.change(now, lag, |_, _| None);
                page.asleep = plays;
                if let Some(socket) = &mut page.socket {
                    socket.up.push_back((now + lag, Up::Hidden(true)));
                    // What it said last comes yet, or not.
                    socket.dead |= page.asleep && some < 3;
                }
                if page.asleep && some > 5 {
                    // Its last words are on their way for long.
                    page.stall = page.stall.max(now + LONG * (some - 5) / 3);
                }
                if page.asleep { "sleeps" } else { "is hidden" }
            }
            _ => return,
        };
        if what < 11 {
            page.pressed = now;
            page.stopped = !page.pa.plays() && !page.load.as_ref().is_some_and(|load| load.play);
        }
        self.note(format!("page {of}: {done}"));
    }

    fn shows(&mut self, n: usize) {
        let (now, lag) = (self.now, self.rng.lag());
        let page = &mut self.pages[n];
        page.stall = page.stall.min(now + STALL);
        if !page.hidden {
            return;
        }
        let of = page.of;
        // A page that slept has its socket's silence from now on.
        page.heard = now;
        page.asleep = false;
        if self.rng.one_in(2) {
            page.wakes = Some(now + self.rng.upto(300));
            self.note(format!("page {of} runs again"));
            return;
        }
        page.seen(now, lag);
        self.note(format!("page {of} is shown"));
    }

    fn step(&mut self) {
        self.now += STEP;
        self.work();
        self.network();
        for n in 0..self.pages.len() {
            self.page(n);
        }
        if self.now.is_multiple_of(100) {
            let acts = self.hall.tick(self.clock());
            self.act(acts);
        }
        self.checks();
    }

    /// A page that can reach the hub has the silence it wants soon.
    fn checks(&self) {
        let hub = self.state(0);
        let plays = hub.hold.filter(|_| hub.phase == HallPhase::Playing);
        for page in &self.pages {
            let well = self.now.saturating_sub(page.well.max(page.quiet));
            let sounds = plays.is_some_and(|hold| page.owns(hold));
            if sounds && !page.pa.plays() && well > AGAIN + 1_000 {
                self.fail(&format!("page {} is not silent in the hall", page.of));
            }
            // Told so, the hub does it whether the page is awake or not.
            let told = page.told >= page.quiet && self.now > page.told + 1_000;
            if sounds && !page.pa.plays() && told {
                self.fail(&format!("page {} told the hub, and it plays on", page.of));
            }
        }
        // And one that is gone is silent once the next one can say so.
        let well = self.pages.iter().map(|page| page.well).max();
        let well = self.now.saturating_sub(well.unwrap_or_default());
        if plays.is_some_and(|hold| !self.pages.iter().any(|page| page.owns(hold)))
            && well > AGAIN + 1_500
        {
            self.fail("a page that is gone plays on");
        }
    }

    /// Nothing happens for a while and all is well: the pages and the hall
    /// say the same.
    fn settled(&self) {
        let hub = self.state(0);
        if hub.hold.is_none() && (self.sounds.is_some() || self.clip) {
            self.fail("nobody holds the hall and it is not clean");
        }
        if let Some(hold) = hub.hold
            && !self.pages.iter().any(|page| page.owns(hold))
        {
            self.fail("a page that is gone holds the hall");
        }
        for page in &self.pages {
            let holds = hub.hold.is_some_and(|hold| page.owns(hold));
            let pa = &page.pa;
            if pa.on() != holds || pa.holds() != holds || pa.waits() || pa.hush().is_some() {
                self.fail(&format!("{pa:?} and the hub has {hub:?}"));
            }
            if holds
                && (pa.plays(), pa.plays())
                    != (hub.phase == HallPhase::Playing, self.sounds.is_some())
            {
                self.fail(&format!("{pa:?} plays unlike {hub:?}, {:?}", self.sounds));
            }
            let place = pa.place(self.now as f64);
            if let (true, Some(place), Some((at, since))) = (holds, place, self.sounds) {
                let live = at + self.now - since;
                // A word that came late is behind by its stall at most.
                if place.abs_diff(live) > SILENCE + 400 {
                    self.fail(&format!("at {place} on the page and {live} in the hall"));
                }
            }
        }
    }

    fn run(&mut self) -> u32 {
        let mut played = 0;
        for _ in 0..4 {
            // Something every second or so, for a minute.
            for _ in 0..3_000 {
                self.step();
                for n in 0..self.pages.len() {
                    if self.rng.one_in(60) {
                        self.happens(n);
                    }
                }
                if self.rng.one_in(1_500) {
                    self.hub_starts_again();
                }
                if self.rng.one_in(1_500) {
                    self.note("the band starts".into());
                    self.band = true;
                    let acts = self.hall.band(Some(true), self.clock());
                    self.act(acts);
                } else if self.rng.one_in(100) {
                    self.band = false;
                }
            }
            // And a while of nothing.
            self.note("all is well".into());
            for n in 0..self.pages.len() {
                self.shows(n);
            }
            for _ in 0..1_200 {
                self.step();
            }
            self.settled();
            played += u32::from(self.sounds.is_some());
        }
        played
    }
}

impl Page {
    fn owns(&self, hold: u64) -> bool {
        reaches(first_number(self.of) + (1 << 20) - 1, hold)
    }
}

#[test]
fn a_page_and_the_hall_never_part_whatever_the_network_does() {
    let played: u32 = (0..2_000).map(|seed| World::new(seed).run()).sum();
    // The runs are of something.
    assert!(played > 500, "{played}");
}
