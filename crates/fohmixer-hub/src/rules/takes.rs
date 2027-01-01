//! The vocal takes in Session slots (#299; the design comment on #299 of
//! 2026-12-22): the pure rule. The glue is `router/takes.rs`.
//!
//! While Live plays a song, each helper track (the vocal track's input,
//! monitoring off, sends only) records into an empty Session slot, so no
//! take is written into the arrangement (dasio#22: such a take costs missed
//! audio blocks at the next start). A script places the takes afterwards.
//!
//! - **It records when** Live plays, the switch track is unmuted, the
//!   arrangement record button is off and the playhead is in a song of the
//!   song map ([`song_at`]: up to [`LEAD_BEATS`] before a song counts as
//!   that song, so a start a few beats early is one take). The state is
//!   judged at every input ([`Takes::judge`]), so an input that comes late
//!   (the switch, the song map) starts the takes as soon as it is there.
//! - **A jump** ([`jumped`]) ends the takes and starts new ones, inside a
//!   song too: a take lies in the arrangement as one straight piece. After
//!   a jump the rule waits until the playhead moved on ([`Takes::position`]):
//!   a player that jumps to the next song and stops there must not be
//!   started again by a fire (a slot fired while Live stands starts it).
//! - **A new fire replaces the old take**: Live plays one slot per track, so
//!   the old one ends at the same moment. Every other end stops the track's
//!   clips without quantization, else the take would play back at the next
//!   start; a read afterwards proves it ([`Takes::checked`]). The helper
//!   tracks are the rule's own: a clip that runs there with no take of the
//!   rule (from before a lost connection) is stopped too.
//! - **A take's start** is the song time minus the clip's
//!   `playing_position`, read [`MEASURES`] times: the median, and `unsure`
//!   in its name when the reads spread by more than [`SPREAD_MAX`].
//! - **A jump too small for that** (up to [`JUMP_BEATS`] forward,
//!   [`BACK_BEATS`] back) shows in the looks, and between two looks in the
//!   playhead heard against the tempo ([`song::Line`]). That is only a
//!   doubt, which the next look decides; a take that ends before it is
//!   `unsure` (in its name, and `sure` in the closing record).
//! - **A take that ends by itself** while the song goes on is said once,
//!   with what Live showed then ([`cause_of`]), and not started again.
//!
//! - **The helper tracks are armed only while the switch is on** (#347): the
//!   rule makes each one's arm the switch's when the switch changes and when
//!   its arm is first heard ([`Takes::arms`]), a take that runs first ends. A
//!   change by hand after that stays, and is said.
//! - **A helper track takes the microphone its vocal track has** (#374): one
//!   that differs is set to it as soon as no take runs on the helper
//!   ([`Takes::followed`]); a song that starts meanwhile waits for it. A
//!   running take keeps the microphone it began with.
//!
//! The rule arms, fires, stops, names and sets the helpers' inputs; it
//! creates and deletes nothing.

use std::collections::BTreeSet;

use fohmixer_proto::takes::{TakeTrack, TakesPhase, TakesStatus};
use serde_json::{Value, json};

#[path = "takes/song.rs"]
mod song;
#[path = "takes/take.rs"]
mod take;
#[path = "takes/track.rs"]
mod track;
#[path = "takes/watch.rs"]
mod watch;

pub use song::{
    BACK_BEATS, FASTEST, JUMP_BEATS, LATE, LEAD_BEATS, OFF_BEATS, Song, jumped, song_at, songs_of,
};
pub use take::{DRIFTS, MEASURES, SPREAD_MAX, Seen, cause_of, spread};
pub use track::{Checked, Input, Shot, find_track, same_input};

use song::Line;
use take::measure;
use track::{Followed, Helper, Ready};

/// Looks at a fired slot that hold no clip before it counts as not started.
pub const MISSES: u32 = 5;
/// The wait between two looks while a start is measured or in doubt, and
/// after.
pub const LOOK_MS: u64 = 100;
pub const WATCH_MS: u64 = 2000;
/// The wait after a stop before the tracks are read, and how often a track
/// that still holds a clip is stopped again.
pub const CHECK_MS: u64 = 200;
pub const STOPS: u32 = 3;
/// How many filled slots in a row a fire passes over.
pub const FIRES: u32 = 3;
/// How often in a row a helper's arm is asked for, and the wait between.
pub const ARMS: u32 = 3;
pub const ARM_MS: u64 = 1000;
/// How often in a row a helper's input is made the vocal track's.
pub const FOLLOWS: u32 = 2;
/// How long after a halt ([`Act::Halt`]) Live still plays by the fire's own
/// start (a stop heard ends it at once), and how long a start after a stop
/// waits for the answer of the fire before it: Live's longest answer.
pub const HALT_MS: f64 = 3000.0;

/// What the glue does for the rule.
#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    /// Fire these slots, in one batch ([`Takes::fired`]).
    Fire { run: u64, shots: Vec<Shot> },
    /// End these tracks' clips, without quantization.
    Stop { tracks: Vec<u32> },
    /// Look at the run's slots after `after_ms` ([`Takes::looks`],
    /// [`Takes::looked`]).
    Look { run: u64, after_ms: u64 },
    /// Read the helper tracks after `after_ms` ([`Takes::checked`]).
    Check { after_ms: u64 },
    /// Arm these helpers (their place in the list, their track's index), or
    /// disarm them ([`Takes::armed`]).
    Arm { on: bool, tracks: Vec<(usize, u32)> },
    /// Give these helpers (their place in the list) their vocal track's
    /// input ([`Takes::followed`]).
    Follow { helpers: Vec<usize> },
    /// Name the clip in the slot.
    Name { track: u32, slot: u32, name: String },
    /// Stop Live: a fire started it.
    Halt,
    /// Record this (`warn`: a loss).
    Log { fields: Value, warn: bool },
}

fn log(fields: Value) -> Act {
    Act::Log {
        fields,
        warn: false,
    }
}

fn warn(fields: Value) -> Act {
    Act::Log { fields, warn: true }
}

/// One song's takes.
#[derive(Debug, Clone, PartialEq)]
struct Run {
    no: u64,
    song: Song,
    /// The playhead heard when they were fired.
    from: f64,
    /// The last place heard before the first jump in it.
    jump: Option<f64>,
    /// The playhead against the tempo, until that jump.
    line: Line,
    /// It may have jumped by less than a jump's size: only a look at this
    /// place or later that finds a take on its line proves it did not.
    doubt: Option<f64>,
}

/// The rule.
#[derive(Debug, Clone, PartialEq)]
pub struct Takes {
    playing: Option<bool>,
    /// The switch track's `mute`, or why it is not known.
    switch: Option<Result<bool, String>>,
    record_mode: Option<bool>,
    tempo: Option<f64>,
    songs: Option<Vec<Song>>,
    /// The playhead heard and when (hub ms).
    heard: Option<(f64, f64)>,
    /// The latest time an input told.
    now: f64,
    /// A jump was heard: the takes are started again once the playhead
    /// moved on (`settling`).
    jump: bool,
    settling: bool,
    /// When a fire was found to have started Live.
    halted: Option<f64>,
    /// The fire whose answer has not come yet, and when it went.
    asked: Option<(u64, f64)>,
    helpers: Vec<Helper>,
    /// The track list's version: a look asked before it changed is void.
    epoch: u64,
    run: Option<Run>,
    runs: u64,
    /// Why nothing records, as last recorded since the start.
    told: Option<String>,
}

impl Takes {
    /// The rule for these pairs (the vocal track's name, its helper's).
    pub fn new(pairs: &[(String, String)]) -> Self {
        Self {
            helpers: pairs
                .iter()
                .map(|(vocal, helper)| Helper {
                    name: helper.clone(),
                    vocal: vocal.clone(),
                    track: Err("the track list is not read yet".to_string()),
                    arm: None,
                    owed: true,
                    asked: None,
                    fails: 0,
                    input: None,
                    following: false,
                    refused: 0,
                    empty: None,
                    due: true,
                    take: None,
                    lost: None,
                    stops: 0,
                })
                .collect(),
            playing: None,
            switch: None,
            record_mode: None,
            tempo: None,
            songs: None,
            heard: None,
            now: 0.0,
            jump: false,
            settling: false,
            halted: None,
            asked: None,
            epoch: 0,
            run: None,
            runs: 0,
            told: None,
        }
    }

    /// Whose slots the next check reads too (in the helpers' order).
    pub fn slots_due(&self) -> Vec<bool> {
        let due = |h: &Helper| h.due && h.track.is_ok();
        self.helpers.iter().map(due).collect()
    }

    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    /// The helper tracks' indexes (`helpers`, in order) and the switch
    /// track's problem, if any, by a new track list. A track that moved
    /// loses its `arm` (its listener is made afresh); the tracks are read
    /// again only when one of them changed, their slots only when one is
    /// new: a read costs Live work, and it comes in the middle of a song
    /// when the list changes there.
    pub fn set_tracks(
        &mut self,
        helpers: Vec<Result<u32, String>>,
        switch: Result<(), String>,
    ) -> Vec<Act> {
        if let Err(why) = switch {
            self.switch = Some(Err(why));
        }
        let mut gone = Vec::new();
        let mut changed = false;
        for (helper, track) in self.helpers.iter_mut().zip(helpers) {
            if helper.track == track {
                continue;
            }
            changed = true;
            self.epoch += 1;
            if helper.track.is_err() {
                // New to the list: nothing known of it holds.
                helper.input = None;
                helper.empty = None;
                helper.due = true;
            }
            helper.arm = None;
            helper.owed = true;
            helper.asked = None;
            helper.fails = 0;
            if track.is_err() && helper.take.take().is_some() {
                gone.push(helper.name.clone());
                helper.lost = Some("the track went from the list".to_string());
            }
            helper.track = track;
        }
        let mut acts = Vec::new();
        if !gone.is_empty() {
            acts.push(warn(json!({"step": "gone", "tracks": gone})));
        }
        if changed {
            acts.push(Act::Check { after_ms: 0 });
        }
        acts.extend(self.judge());
        acts
    }

    /// A helper's `arm` heard, or why it cannot be.
    pub fn set_arm(&mut self, helper: usize, arm: Result<bool, String>) -> Vec<Act> {
        if let Some(helper) = self.helpers.get_mut(helper) {
            helper.arm = Some(arm);
        }
        let mut acts = self.arms();
        acts.extend(self.judge());
        acts
    }

    /// Whether the takes are switched on.
    fn on(&self) -> bool {
        self.switch == Some(Ok(false))
    }

    /// The helpers whose arm is still to be made the switch's, and can be
    /// now. Nothing while the switch is not known.
    fn arms(&mut self) -> Vec<Act> {
        let Some(Ok(muted)) = self.switch else {
            return Vec::new();
        };
        let on = !muted;
        let tracks: Vec<(usize, u32)> = self
            .helpers
            .iter_mut()
            .enumerate()
            .filter_map(|(i, helper)| Some((i, helper.arm_due(on)?)))
            .collect();
        if tracks.is_empty() {
            return Vec::new();
        }
        let names: Vec<&str> = tracks
            .iter()
            .map(|(i, _)| self.helpers[*i].name.as_str())
            .collect();
        let told = log(json!({"step": "arm", "on": on, "tracks": names}));
        vec![Act::Arm { on, tracks }, told]
    }

    /// The answer of an [`Act::Arm`] asked at `epoch`: for each of its
    /// `tracks` the arm read back, or why it was refused. One that is not
    /// `on` is asked for again a while later, [`ARMS`] times in a row.
    pub fn armed(
        &mut self,
        on: bool,
        epoch: u64,
        tracks: &[(usize, u32)],
        answers: &[Result<bool, String>],
    ) -> Vec<Act> {
        if epoch != self.epoch {
            // The tracks moved: their arms are heard and asked for afresh.
            return Vec::new();
        }
        let mut failed = Vec::new();
        let mut again = false;
        for ((i, _), answer) in tracks.iter().zip(answers) {
            let Some(helper) = self.helpers.get_mut(*i) else {
                continue;
            };
            let why = match answer {
                Ok(arm) if *arm == on => {
                    helper.arm = Some(Ok(on));
                    helper.fails = 0;
                    None
                }
                Ok(_) => Some("Live left it as it was".to_string()),
                Err(why) => Some(why.clone()),
            };
            if helper.asked != Some(on) {
                // The switch changed meanwhile: the later answer counts.
                continue;
            }
            helper.asked = None;
            if let Some(why) = why {
                helper.fails += 1;
                helper.owed = helper.fails < ARMS;
                again |= helper.owed;
                failed.push(json!({"track": helper.name, "why": why}));
            }
        }
        let mut acts = Vec::new();
        if !failed.is_empty() {
            acts.push(warn(
                json!({"step": "arm_refused", "on": on, "tracks": failed, "again": again}),
            ));
        }
        if again {
            acts.push(Act::Check { after_ms: ARM_MS });
        }
        acts.extend(self.judge());
        acts
    }

    /// The switch track's `mute` heard, or why it cannot be. Switched on, the
    /// helper tracks are read again, slots too: what is wrong with them is
    /// known before the first song.
    pub fn set_switch(&mut self, muted: Result<bool, String>) -> Vec<Act> {
        let muted = Some(muted);
        if self.switch == muted {
            return Vec::new();
        }
        let on = muted == Some(Ok(false));
        let known = matches!(muted, Some(Ok(_)));
        let error = muted.as_ref().and_then(|m| m.as_ref().err()).cloned();
        self.switch = muted;
        let mut acts = vec![Act::Log {
            warn: error.is_some(),
            fields: json!({"step": "switch", "on": on, "error": error}),
        }];
        for helper in &mut self.helpers {
            helper.due |= on;
            // A switch that is not heard any more changes no arm.
            helper.owed |= known;
            helper.fails = 0;
        }
        acts.extend(self.arms());
        if on {
            acts.push(Act::Check { after_ms: 0 });
        }
        acts.extend(self.judge());
        acts
    }

    /// A vocal track's input was heard: another one is compared before the
    /// next take begins, also one that begins without a stop.
    pub fn vocal_input(&mut self, helper: usize) -> Vec<Act> {
        if let Some(helper) = self.helpers.get_mut(helper) {
            helper.input = None;
            helper.following = false;
            helper.refused = 0;
        }
        vec![Act::Check { after_ms: 0 }]
    }

    /// The answer of an [`Act::Follow`] asked at `epoch`: for each of its
    /// `helpers` whether its input is the vocal track's now, or why not.
    pub fn followed(
        &mut self,
        epoch: u64,
        helpers: &[usize],
        answers: &[Result<(), String>],
    ) -> Vec<Act> {
        if epoch != self.epoch {
            // The tracks moved: they are read again.
            return Vec::new();
        }
        let mut done = Vec::new();
        let mut refused = Vec::new();
        let mut again = false;
        for (i, answer) in helpers.iter().zip(answers) {
            let Some(helper) = self.helpers.get_mut(*i) else {
                continue;
            };
            match helper.followed(answer) {
                Followed::Old => continue,
                Followed::Same => done.push(helper.name.clone()),
                Followed::Again => again = true,
                Followed::Refused => {}
            }
            if let Err(why) = answer {
                refused.push(json!({"track": helper.name, "why": why}));
            }
        }
        if done.is_empty() && refused.is_empty() {
            return Vec::new();
        }
        let mut acts = vec![Act::Log {
            warn: !refused.is_empty(),
            fields: json!({"step": "followed", "tracks": done, "refused": refused,
                "again": again}),
        }];
        if again {
            acts.push(Act::Check { after_ms: CHECK_MS });
        }
        acts.extend(self.judge());
        acts
    }

    pub fn set_record_mode(&mut self, on: Option<bool>) -> Vec<Act> {
        self.record_mode = on;
        self.judge()
    }

    pub fn set_tempo(&mut self, tempo: Option<f64>) {
        self.tempo = tempo;
    }

    /// The song map read. A running song keeps the bounds it began with.
    pub fn set_songs(&mut self, songs: Vec<Song>) -> Vec<Act> {
        self.songs = Some(songs);
        self.judge()
    }

    /// Live went: nothing is known, the takes it held are its own.
    pub fn offline(&mut self) -> Vec<Act> {
        let pairs: Vec<(String, String)> = self
            .helpers
            .iter()
            .map(|h| (h.vocal.clone(), h.name.clone()))
            .collect();
        let (runs, epoch) = (self.runs, self.epoch + 1);
        let lost = self.run.take().map(|run| {
            warn(json!({"step": "ended", "why": "Live went offline", "song": run.song.name}))
        });
        *self = Self::new(&pairs);
        self.runs = runs;
        self.epoch = epoch;
        lost.into_iter().collect()
    }

    /// The transport heard at `ms` (none: its listener failed).
    pub fn transport(&mut self, playing: Option<bool>, ms: f64) -> Vec<Act> {
        self.playing = playing;
        self.now = ms;
        self.jump = false;
        self.settling = false;
        self.told = None;
        if playing == Some(true) {
            self.heard = self.heard.map(|(pos, _)| (pos, ms));
            return self.judge();
        }
        self.halted = None;
        let mut acts = self.end(if playing.is_some() {
            "stop"
        } else {
            "the transport is not known"
        });
        // The slots known ran out: some may be empty again.
        for helper in &mut self.helpers {
            helper.due |= helper.empty.as_ref().is_some_and(BTreeSet::is_empty);
        }
        // Also with no take: an input changed between two songs is known
        // before the next one.
        acts.push(Act::Check { after_ms: CHECK_MS });
        acts
    }

    /// The playhead heard at `pos` (none: its listener failed).
    pub fn position(&mut self, pos: Option<f64>, ms: f64) -> Vec<Act> {
        self.now = ms;
        let before = self.heard;
        self.heard = pos.map(|pos| (pos, ms));
        let (Some(pos), Some(true)) = (pos, self.playing) else {
            return Vec::new();
        };
        if let Some((was, at)) = before {
            if jumped(was, pos, ms - at, self.tempo) {
                self.jump = true;
                self.settling = true;
                self.told = None;
                if let Some(run) = &mut self.run {
                    run.jump.get_or_insert(was);
                    for take in self.helpers.iter_mut().filter_map(|h| h.take.as_mut()) {
                        take.jumped();
                    }
                }
                return vec![log(json!({"step": "jump", "from": was, "to": pos}))];
            }
            if pos > was {
                self.settling = false;
            }
            let mut acts = self.small_jump(was, pos, ms - at);
            acts.extend(self.judge());
            return acts;
        }
        self.judge()
    }

    /// The playhead went from `was` to `pos` in `ms`: a doubt about the
    /// running takes when that may hold a jump too small for [`jumped`].
    fn small_jump(&mut self, was: f64, pos: f64, ms: f64) -> Vec<Act> {
        let (Some(run), Some(tempo)) = (&mut self.run, self.tempo) else {
            return Vec::new();
        };
        if run.jump.is_some() {
            return Vec::new();
        }
        let due = ms.max(0.0) * tempo / 60_000.0;
        let Some(off) = run.line.step(pos - was, due) else {
            return Vec::new();
        };
        // A look read before the jump may still be on its way: it saw a
        // place before the jump, not much past `was`.
        let known = run.doubt.replace(was.max(pos) + BACK_BEATS);
        if known.is_some() {
            return Vec::new();
        }
        vec![log(json!({"step": "doubt", "pos": pos, "off": off}))]
    }

    /// The song whose takes are due at `pos`, or why none.
    fn song_due(&self, pos: f64) -> Result<&Song, String> {
        match &self.switch {
            None => return Err("the switch track's mute is not known yet".into()),
            Some(Err(why)) => return Err(format!("the switch track: {why}")),
            Some(Ok(true)) => return Err("the switch track is muted".into()),
            Some(Ok(false)) => {}
        }
        match self.record_mode {
            None => return Err("the record button is not known yet".into()),
            Some(true) => return Err("arrangement record is on".into()),
            Some(false) => {}
        }
        let songs = self
            .songs
            .as_ref()
            .ok_or("the song map is not read yet".to_string())?;
        song_at(songs, pos).ok_or("no song at the playhead".to_string())
    }

    /// The song to record at `pos`, or why none (none known yet: the words
    /// say what is waited for).
    fn wanted(&self, pos: f64) -> Result<Song, String> {
        let song = self.song_due(pos)?;
        let ready: Vec<Ready> = self.helpers.iter().map(|h| h.ready(true)).collect();
        if ready.contains(&Ready::Unknown) {
            return Err("the helper tracks are not read yet".into());
        }
        if !ready.contains(&Ready::Yes) {
            return Err(format!("no helper track can record: {}", self.words()));
        }
        Ok(song.clone())
    }

    /// Every helper track's problem in words.
    fn words(&self) -> String {
        let on = self.on();
        let words: Vec<String> = self
            .helpers
            .iter()
            .filter_map(|h| Some(format!("{}: {}", h.name, h.problem(on)?)))
            .collect();
        words.join("; ")
    }

    /// Whether Live still plays by a fire that came after its stop.
    fn halting(&self) -> bool {
        self.halted.is_some_and(|at| self.now - at < HALT_MS)
    }

    /// Whether a stop ended the last fire's run before its answer: Live may
    /// play only because that fire came after the stop.
    fn overtaken(&self) -> bool {
        let asked = self.asked.is_some_and(|(_, at)| self.now - at < HALT_MS);
        asked && self.run.is_none()
    }

    /// The answer of `run`'s fire came, or none will.
    fn answered(&mut self, run: u64) {
        self.asked = self.asked.filter(|(no, _)| *no != run);
    }

    /// Whether a helper's input may be changed now: while Live stands, or
    /// for a song whose takes wait for it. A change costs Live work, and with
    /// takes running it would gain nothing before the next song.
    fn may_follow(&self) -> bool {
        match (self.playing, self.heard) {
            (Some(false), _) => true,
            (Some(true), Some((pos, _))) => self.run.is_none() && self.song_due(pos).is_ok(),
            _ => false,
        }
    }

    /// What the state asks for now: the takes ([`Takes::decide`]), and the
    /// input of a helper that is not the vocal track's.
    fn judge(&mut self) -> Vec<Act> {
        let mut acts = self.decide();
        if !self.may_follow() {
            return acts;
        }
        let due = |(i, helper): (usize, &mut Helper)| helper.follows().then_some(i);
        let helpers: Vec<usize> = self
            .helpers
            .iter_mut()
            .enumerate()
            .filter_map(due)
            .collect();
        if !helpers.is_empty() {
            acts.push(Act::Follow { helpers });
        }
        acts
    }

    /// Takes of the song at the playhead started, the running ones ended, or
    /// nothing.
    fn decide(&mut self) -> Vec<Act> {
        let waits = self.settling || self.halting() || self.overtaken();
        let (Some(true), Some((pos, _)), false) = (self.playing, self.heard, waits) else {
            return Vec::new();
        };
        let jump = std::mem::take(&mut self.jump);
        if let Some(run) = &self.run {
            if self.record_mode == Some(true) {
                return self.end("arrangement record is on");
            }
            if !jump && run.song.holds(pos) {
                return Vec::new();
            }
        }
        let why = if jump { "jump" } else { "the song's end" };
        match self.wanted(pos) {
            Ok(song) => self.fire(song, pos, why),
            Err(not) => {
                let mut acts = self.end(why);
                if self.told.as_ref() != Some(&not) {
                    acts.push(log(json!({"step": "idle", "pos": pos, "why": not})));
                    self.told = Some(not);
                }
                acts
            }
        }
    }

    /// Starts `song`'s takes: every helper track that can record gets its
    /// next empty slot fired; the takes that ran are closed (the fire ends
    /// them; a track that gets none is stopped).
    fn fire(&mut self, song: Song, pos: f64, why: &str) -> Vec<Act> {
        let problems: Vec<Option<String>> = self.helpers.iter().map(|h| h.problem(true)).collect();
        let mut stops = Vec::new();
        for (helper, problem) in self.helpers.iter_mut().zip(&problems) {
            if problem.is_some()
                && helper.take.is_some()
                && let Ok(track) = helper.track
            {
                stops.push(track);
                helper.stops = 1;
            }
        }
        let closed = self.close(why);
        let mut shots = Vec::new();
        for (i, (helper, problem)) in self.helpers.iter_mut().zip(&problems).enumerate() {
            helper.lost.clone_from(problem);
            if problem.is_none() {
                shots.extend(helper.shot(i, 0));
            }
        }
        self.runs += 1;
        let run = self.runs;
        let refused = self.words_of(&problems);
        let mut acts = vec![Act::Fire {
            run,
            shots: shots.clone(),
        }];
        if !stops.is_empty() {
            acts.push(Act::Stop { tracks: stops });
            acts.push(Act::Check { after_ms: CHECK_MS });
        }
        acts.extend(closed);
        let fields = json!({"step": "fire", "run": run, "song": song.name, "pos": pos,
            "song_start": song.start, "slots": self.slots_of(&shots), "refused": refused});
        acts.push(Act::Log {
            fields,
            warn: !refused.is_empty(),
        });
        self.told = None;
        self.asked = Some((run, self.now));
        self.run = Some(Run {
            no: run,
            song,
            from: pos,
            jump: None,
            line: Line::default(),
            doubt: None,
        });
        acts
    }

    fn words_of(&self, problems: &[Option<String>]) -> Vec<Value> {
        self.helpers
            .iter()
            .zip(problems)
            .filter_map(|(h, why)| why.as_ref().map(|why| json!({"track": h.name, "why": why})))
            .collect()
    }

    fn slots_of(&self, shots: &[Shot]) -> Vec<Value> {
        shots
            .iter()
            .map(|s| json!({"track": self.helpers[s.helper].name, "slot": s.slot}))
            .collect()
    }

    /// Ends the run: its tracks' clips stopped, its takes closed. Nothing
    /// without a run.
    fn end(&mut self, why: &str) -> Vec<Act> {
        if self.run.is_none() {
            return Vec::new();
        }
        let mut tracks = Vec::new();
        for helper in &mut self.helpers {
            if helper.take.is_some()
                && let Ok(track) = helper.track
            {
                tracks.push(track);
                helper.stops = 1;
            }
        }
        let mut acts = Vec::new();
        if !tracks.is_empty() {
            acts.push(Act::Stop { tracks });
            acts.push(Act::Check { after_ms: CHECK_MS });
        }
        acts.extend(self.close(why));
        self.run = None;
        acts
    }

    /// The run's takes are over: the ones without a name get theirs, and one
    /// record says how each went. Nothing without a run.
    fn close(&mut self, why: &str) -> Vec<Act> {
        let Some(run) = &self.run else {
            return Vec::new();
        };
        let (song, jump, doubt) = (run.song.name.clone(), run.jump, run.doubt.is_some());
        let mut acts = Vec::new();
        let mut takes = Vec::new();
        for helper in &mut self.helpers {
            let Some(mut take) = helper.take.take() else {
                continue;
            };
            let renamed = take.over(doubt);
            let name = take.name(&song);
            takes.push(
                json!({"track": helper.name, "slot": take.slot, "name": name,
                "beats": take.beats, "recorded": take.recording, "sure": take.sure()}),
            );
            if let (true, Ok(track)) = (renamed, &helper.track) {
                acts.push(Act::Name {
                    track: *track,
                    slot: take.slot,
                    name,
                });
            }
        }
        acts.push(log(
            json!({"step": "ended", "why": why, "song": song, "jump": jump, "takes": takes}),
        ));
        acts
    }

    /// A fire's answer at hub time `now`: whether Live played at every shot
    /// (`played`), and for each shot whether its slot held a clip already,
    /// or why Live refused it. `ms`: how long the answer took.
    pub fn fired(
        &mut self,
        run: u64,
        shots: &[Shot],
        played: Option<bool>,
        answers: &[Result<bool, String>],
        ms: u64,
        now: f64,
    ) -> Vec<Act> {
        self.now = now;
        self.answered(run);
        let mut acts = Vec::new();
        if played == Some(false) {
            // Live stopped before the fire came: the fire started it again.
            acts.push(Act::Halt);
            acts.push(warn(
                json!({"step": "halt", "run": run, "why": "a fire came after the stop and started Live"}),
            ));
            self.halted = Some(now);
            if self.run.as_ref().is_some_and(|r| r.no == run) {
                acts.extend(self.end("stop"));
            }
            return acts;
        }
        if self.run.as_ref().is_none_or(|r| r.no != run) {
            return acts;
        }
        let mut again = Vec::new();
        let mut stops = Vec::new();
        let mut failed = Vec::new();
        for (shot, answer) in shots.iter().zip(answers) {
            let helper = &mut self.helpers[shot.helper];
            let Some(fires) = helper
                .take
                .as_ref()
                .filter(|t| t.slot == shot.slot)
                .map(|t| t.fires + 1)
            else {
                continue;
            };
            let why = match answer {
                Ok(false) => continue,
                Ok(true) if fires < FIRES => {
                    if let Some(shot) = helper.shot(shot.helper, fires) {
                        again.push(shot);
                        continue;
                    }
                    "the slot held a clip and no other is empty".to_string()
                }
                Ok(true) => "its slots held clips".to_string(),
                Err(why) => why.clone(),
            };
            helper.take = None;
            helper.stops = 1;
            stops.push(shot.track);
            failed.push(json!({"track": helper.name, "slot": shot.slot, "why": why}));
            helper.lost = Some(why);
        }
        let refired = !again.is_empty();
        if refired {
            for shot in &again {
                self.helpers[shot.helper].due = true;
            }
            let slots = self.slots_of(&again);
            self.asked = Some((run, now));
            acts.push(Act::Fire { run, shots: again });
            acts.push(warn(json!({"step": "filled", "run": run, "slots": slots})));
        }
        if !failed.is_empty() {
            acts.push(Act::Stop { tracks: stops });
            acts.push(Act::Check { after_ms: CHECK_MS });
            acts.push(warn(
                json!({"step": "refused", "run": run, "tracks": failed}),
            ));
        }
        acts.push(log(json!({"step": "fired", "run": run, "ms": ms})));
        // A fire of other slots has an answer of its own to come.
        if !refired {
            acts.push(Act::Look {
                run,
                after_ms: LOOK_MS,
            });
        }
        acts
    }

    /// A fire got no answer: the looks show whether it came through.
    pub fn fire_failed(&mut self, run: u64, why: &str) -> Vec<Act> {
        self.answered(run);
        if self.run.as_ref().is_none_or(|r| r.no != run) {
            return Vec::new();
        }
        vec![
            warn(json!({"step": "refused", "run": run, "why": why})),
            Act::Look {
                run,
                after_ms: LOOK_MS,
            },
        ]
    }

    /// The slots a look of `run` reads.
    pub fn looks(&self, run: u64) -> Vec<Shot> {
        if self.run.as_ref().is_none_or(|r| r.no != run) {
            return Vec::new();
        }
        self.helpers
            .iter()
            .enumerate()
            .filter_map(|(i, helper)| {
                Some(Shot {
                    helper: i,
                    track: *helper.track.as_ref().ok()?,
                    slot: helper.take.as_ref()?.slot,
                })
            })
            .collect()
    }

    /// A look's answer: each shot's, whether Live played, and its Back to
    /// Arrangement. A look at a stopped Live says nothing: its stop is on
    /// its way.
    pub fn looked(
        &mut self,
        run: u64,
        epoch: u64,
        shots: &[Shot],
        played: Option<bool>,
        back_to_arranger: Option<bool>,
        seen: &[Seen],
    ) -> Vec<Act> {
        let Some((song, from, jump, doubt)) = self
            .run
            .as_ref()
            .filter(|r| r.no == run)
            .map(|r| (r.song.clone(), r.from, r.jump, r.doubt.is_some()))
        else {
            return Vec::new();
        };
        let mut acts = Vec::new();
        let mut stops = Vec::new();
        // The latest place where a take was seen on its line.
        let mut proof = None;
        if epoch == self.epoch && played == Some(true) {
            for (shot, seen) in shots.iter().zip(seen) {
                let helper = &mut self.helpers[shot.helper];
                let Some(take) = helper.take.as_mut().filter(|t| t.slot == shot.slot) else {
                    continue;
                };
                let lost = match seen.recording {
                    Some(true) => {
                        let jumped = jump.is_some();
                        acts.extend(measure(take, seen, &helper.name, shot, &song, from, jumped));
                        // After a heard jump the song time is of elsewhere.
                        if !jumped {
                            proof = take.on_line(seen).or(proof);
                        }
                        continue;
                    }
                    Some(false) => {
                        let armed = helper.arm != Some(Ok(false));
                        cause_of(armed, back_to_arranger, seen.playing == Some(true))
                    }
                    None => {
                        take.misses += 1;
                        if take.misses < MISSES {
                            continue;
                        }
                        if take.recording {
                            "its clip went"
                        } else {
                            "the slot never began to record"
                        }
                    }
                };
                let renamed = take.over(doubt);
                acts.push(warn(
                    json!({"step": "early_end", "run": run, "track": helper.name,
                    "slot": shot.slot, "song": song.name, "why": lost, "beats": take.beats,
                    "jump": jump, "sure": take.sure(),
                    "at": seen.time.or(self.heard.map(|h| h.0)),
                    "back_to_arranger": back_to_arranger, "plays": seen.playing}),
                ));
                // An empty slot has no clip to name.
                if renamed && seen.recording.is_some() {
                    acts.push(Act::Name {
                        track: shot.track,
                        slot: shot.slot,
                        name: take.name(&song.name),
                    });
                }
                helper.lost = Some(lost.to_string());
                helper.take = None;
                helper.stops = 1;
                stops.push(shot.track);
            }
        }
        if !stops.is_empty() {
            acts.insert(0, Act::Stop { tracks: stops });
            acts.push(Act::Check { after_ms: CHECK_MS });
        }
        if let (Some(at), Some(run)) = (proof, &mut self.run) {
            if run.doubt.is_some_and(|from| at >= from) {
                run.doubt = None;
            }
            run.line.proved();
        }
        let doubt = self.run.as_ref().is_some_and(|run| run.doubt.is_some());
        let mut takes = self
            .helpers
            .iter()
            .filter_map(|h| h.take.as_ref())
            .peekable();
        if takes.peek().is_some() {
            let soon = takes.any(|t| t.waits(doubt));
            acts.push(Act::Look {
                run,
                after_ms: if soon { LOOK_MS } else { WATCH_MS },
            });
        }
        acts
    }

    /// The helper tracks read (in their order), or why not.
    pub fn checked(&mut self, answer: Result<Vec<Checked>, String>) -> Vec<Act> {
        let read = match answer {
            Ok(read) => read,
            Err(why) => {
                for helper in &mut self.helpers {
                    helper.input = Some(Input::Failed(format!("not read: {why}")));
                }
                let mut acts = vec![warn(json!({"step": "checked", "error": why}))];
                acts.extend(self.judge());
                return acts;
            }
        };
        let mut stops = Vec::new();
        let mut kept = Vec::new();
        // Clips on a helper track that no take of this run explains: one the
        // hub fired before it lost the connection. It would play back at the
        // next start, or record on without an end.
        let mut left = Vec::new();
        // Another microphone than the vocal track's: set to it, or, with a
        // take running (`waits`), after that.
        let mut others = Vec::new();
        for (helper, read) in self.helpers.iter_mut().zip(read) {
            if let Input::Other(why) = &read.input {
                let waits = helper.take.is_some();
                others.push(json!({"track": helper.name, "why": why, "waits": waits}));
            }
            helper.input = Some(read.input);
            if let Some(empty) = read.empty {
                let ours = helper.take.as_ref().map(|take| take.slot);
                helper.empty = Some(empty.into_iter().filter(|s| Some(*s) != ours).collect());
                helper.due = false;
            }
            let Ok(track) = helper.track else { continue };
            if helper.take.is_some() {
                continue;
            }
            if helper.stops == 0 && read.playing.is_some_and(|slot| slot >= 0) {
                left.push(json!({"track": helper.name, "slot": read.playing}));
            } else if helper.stops == 0 || read.playing.is_some_and(|slot| slot < 0) {
                helper.stops = 0;
                continue;
            }
            // It holds a clip, or its stop is not proved.
            if helper.stops < STOPS {
                helper.stops += 1;
                stops.push(track);
            } else {
                helper.stops = 0;
                kept.push(helper.name.clone());
            }
        }
        let mut acts = Vec::new();
        if !stops.is_empty() {
            acts.push(Act::Stop { tracks: stops });
            acts.push(Act::Check { after_ms: CHECK_MS });
        }
        if !others.is_empty() {
            acts.push(log(json!({"step": "input", "tracks": others})));
        }
        if !left.is_empty() {
            acts.push(warn(json!({"step": "left", "tracks": left,
                "why": "a clip runs that this hub did not start: stopped"})));
        }
        if !kept.is_empty() {
            acts.push(warn(json!({"step": "plays_back", "tracks": kept,
                "why": "no stop is proved to have ended the track's clip: it can play at the next start"})));
        }
        let free: Vec<Option<usize>> = self
            .helpers
            .iter()
            .map(|h| h.empty.as_ref().map(BTreeSet::len))
            .collect();
        let problems = self.words();
        acts.push(Act::Log {
            warn: !problems.is_empty() && self.on(),
            fields: json!({"step": "checked", "empty": free, "problems": problems}),
        });
        acts.extend(self.arms());
        acts.extend(self.judge());
        acts
    }

    /// The takes in `/api/status`.
    pub fn status(&self, instance: &str) -> TakesStatus {
        TakesStatus {
            instance: instance.to_string(),
            phase: if self.run.is_some() {
                TakesPhase::Recording
            } else {
                TakesPhase::Idle
            },
            song: self.run.as_ref().map(|run| run.song.name.clone()),
            why: self.told.clone(),
            tracks: self
                .helpers
                .iter()
                .map(|h| TakeTrack {
                    helper: h.name.clone(),
                    vocal: h.vocal.clone(),
                    slot: h.take.as_ref().map(|t| t.slot),
                    recording: h.take.as_ref().is_some_and(|t| t.recording),
                    problem: match (&h.take, &self.run) {
                        (Some(_), _) => None,
                        (None, Some(_)) => h.lost.clone(),
                        (None, None) => h.problem(self.on()),
                    },
                })
                .collect(),
        }
    }
}

#[cfg(test)]
#[path = "takes/take_tests.rs"]
mod take_tests;
#[cfg(test)]
#[path = "takes/tests.rs"]
mod tests;
