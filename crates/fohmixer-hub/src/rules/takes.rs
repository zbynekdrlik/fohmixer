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
//!   start; a read afterwards proves it ([`Takes::checked`]).
//! - **A take's start** is the song time minus the clip's
//!   `playing_position`, read [`MEASURES`] times: the median, and `unsure`
//!   in its name when the reads spread by more than [`SPREAD_MAX`].
//! - **A take that ends by itself** while the song goes on is said once,
//!   with what Live showed then ([`cause_of`]), and not started again.
//!
//! The rule fires, stops and names; it creates and deletes nothing.

use std::collections::BTreeSet;

use fohmixer_proto::songmap::SongMap;
use fohmixer_proto::takes::{TakeTrack, TakesPhase, TakesStatus, take_name};
use serde_json::{Value, json};

use super::claps::median;

/// A playhead at most this far before a song's start is in that song.
pub const LEAD_BEATS: f64 = 8.0;
/// A playhead this far past where the tempo puts it jumped forward: well
/// above what a late tick of Live or a slow turn of the hub makes.
pub const JUMP_BEATS: f64 = 2.0;
/// A playhead this far back jumped back.
pub const BACK_BEATS: f64 = 0.25;
/// Live's fastest tempo, taken while the tempo is not known.
pub const FASTEST: f64 = 999.0;
/// How many reads give a take's start.
pub const MEASURES: usize = 5;
/// The reads of one take's start lie closer than this (beats; measured
/// 2.5e-7), or the start is not sure.
pub const SPREAD_MAX: f64 = 1e-4;
/// Looks at a fired slot that hold no clip before it counts as not started.
pub const MISSES: u32 = 5;
/// The wait between two looks while a start is measured, and after.
pub const LOOK_MS: u64 = 100;
pub const WATCH_MS: u64 = 2000;
/// The wait after a stop before the tracks are read, and how often a track
/// that still holds a clip is stopped again.
pub const CHECK_MS: u64 = 200;
pub const STOPS: u32 = 3;
/// How many filled slots in a row a fire passes over.
pub const FIRES: u32 = 3;
/// How long after a halt ([`Act::Halt`]) a start of Live is the fire's own.
pub const HALT_MS: f64 = 1000.0;

/// A song of the song map: its number and name, its first beat, its end.
#[derive(Debug, Clone, PartialEq)]
pub struct Song {
    pub name: String,
    pub start: f64,
    pub end: f64,
}

impl Song {
    /// Whether a run of this song's takes goes on at `pos`.
    fn holds(&self, pos: f64) -> bool {
        pos >= self.start - LEAD_BEATS && pos < self.end
    }
}

/// The map's songs. One that never ended (a missing `SONG END`) lasts until
/// the next one starts.
pub fn songs_of(map: &SongMap) -> Vec<Song> {
    let next = |after: f64| {
        map.spans
            .iter()
            .map(|s| s.start)
            .filter(|start| *start > after)
            .fold(f64::INFINITY, f64::min)
    };
    map.spans
        .iter()
        .map(|span| Song {
            name: format!("{:03} {}", span.number, span.name)
                .trim_end()
                .to_string(),
            start: span.start,
            end: span.end.unwrap_or_else(|| next(span.start)),
        })
        .collect()
}

/// The song at `pos`: the one that starts within [`LEAD_BEATS`], else the
/// one around it.
pub fn song_at(songs: &[Song], pos: f64) -> Option<&Song> {
    songs
        .iter()
        .filter(|s| s.start > pos && s.start - pos <= LEAD_BEATS)
        .min_by(|a, b| a.start.total_cmp(&b.start))
        .or_else(|| songs.iter().find(|s| s.start <= pos && pos < s.end))
}

/// Whether the playhead jumped from `was` to `pos` in `ms` at `tempo`.
pub fn jumped(was: f64, pos: f64, ms: f64, tempo: Option<f64>) -> bool {
    let on = ms.max(0.0) * tempo.unwrap_or(FASTEST) / 60_000.0;
    pos < was - BACK_BEATS || pos > was + on + JUMP_BEATS
}

/// The distance between the smallest and the largest of `values`.
pub fn spread(values: &[f64]) -> f64 {
    let least = values.iter().copied().fold(f64::INFINITY, f64::min);
    let most = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    (most - least).max(0.0)
}

/// The index of the one track of `names` that is called `name`.
pub fn find_track(names: &[Option<String>], name: &str) -> Result<u32, String> {
    let mut found = (0_u32..)
        .zip(names)
        .filter(|(_, n)| n.as_deref() == Some(name))
        .map(|(index, _)| index);
    match (found.next(), found.next()) {
        (Some(index), None) => Ok(index),
        (Some(_), Some(_)) => Err(format!("two tracks are named {name:?}")),
        (None, _) => Err(format!("no track is named {name:?}")),
    }
}

/// What a helper track's inputs say against its vocal track's: each the
/// routing's type and channel as Live shows them.
pub fn same_input(helper: (&str, &str), vocal: (&str, &str)) -> Result<(), String> {
    if helper == vocal {
        return Ok(());
    }
    Err(format!(
        "its input {} {} is not the vocal track's {} {}",
        helper.0, helper.1, vocal.0, vocal.1
    ))
}

/// What one look saw of a fired slot (each none: Live gave no answer, as for
/// a slot that holds no clip yet).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Seen {
    pub time: Option<f64>,
    pub position: Option<f64>,
    pub recording: Option<bool>,
    pub playing: Option<bool>,
}

/// What Live's state says ended a take: the words of the record.
pub fn cause_of(armed: bool, back_to_arranger: Option<bool>, playing: bool) -> &'static str {
    if !armed {
        "the track is not armed any more"
    } else if back_to_arranger == Some(false) {
        "Back to Arrangement: every Session clip ended"
    } else if playing {
        "the recording ended and the clip plays (its slot fired again, or Session Record)"
    } else {
        "the track's clips were stopped"
    }
}

/// A slot to fire or fired: the helper (its place in the list), its track's
/// index and the slot's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shot {
    pub helper: usize,
    pub track: u32,
    pub slot: u32,
}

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

/// A fired slot.
#[derive(Debug, Clone, PartialEq)]
struct Take {
    slot: u32,
    /// The start by each look, [`MEASURES`] at most.
    starts: Vec<f64>,
    /// Looks without a clip.
    misses: u32,
    /// Filled slots passed over before this one.
    fires: u32,
    /// Whether it was seen recording, and its length then (beats).
    recording: bool,
    beats: f64,
    named: bool,
    /// Whether its start left the line it was measured on.
    drifted: bool,
}

impl Take {
    fn new(slot: u32, fires: u32) -> Self {
        Self {
            slot,
            starts: Vec::new(),
            misses: 0,
            fires,
            recording: false,
            beats: 0.0,
            named: false,
            drifted: false,
        }
    }

    fn start(&self) -> Option<f64> {
        median(&self.starts)
    }

    fn sure(&self) -> bool {
        self.starts.len() == MEASURES && spread(&self.starts) <= SPREAD_MAX && !self.drifted
    }

    fn name(&self, song: &str) -> String {
        take_name(song, self.start(), self.sure())
    }
}

/// Whether a helper track can record now.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Ready {
    Yes,
    /// Its arm or its input is not known yet.
    Unknown,
    No(String),
}

/// One helper track.
#[derive(Debug, Clone, PartialEq)]
struct Helper {
    name: String,
    vocal: String,
    /// Its index in the track list, or why it has none.
    track: Result<u32, String>,
    /// Its `arm`; none until heard.
    arm: Option<Result<bool, String>>,
    /// Whether its input is the vocal track's; none until read.
    input: Option<Result<(), String>>,
    empty: BTreeSet<u32>,
    take: Option<Take>,
    /// Why this run's take ended early or never started.
    lost: Option<String>,
    /// Stops asked since its last take; 0: none owed.
    stops: u32,
}

impl Helper {
    fn ready(&self) -> Ready {
        if let Err(why) = &self.track {
            return Ready::No(why.clone());
        }
        match (&self.arm, &self.input) {
            (None, _) | (_, None) => Ready::Unknown,
            (Some(Err(why)), _) | (_, Some(Err(why))) => Ready::No(why.clone()),
            (Some(Ok(false)), _) => Ready::No("not armed".to_string()),
            _ if self.empty.is_empty() => Ready::No("no empty slot".to_string()),
            _ => Ready::Yes,
        }
    }

    /// Why it cannot record, where that is known.
    fn problem(&self) -> Option<String> {
        match self.ready() {
            Ready::No(why) => Some(why),
            Ready::Yes | Ready::Unknown => None,
        }
    }

    /// Its next empty slot, taken for a fire.
    fn shot(&mut self, helper: usize, fires: u32) -> Option<Shot> {
        let track = *self.track.as_ref().ok()?;
        let slot = self.empty.pop_first()?;
        self.take = Some(Take::new(slot, fires));
        self.lost = None;
        self.stops = 0;
        Some(Shot {
            helper,
            track,
            slot,
        })
    }
}

/// One song's takes.
#[derive(Debug, Clone, PartialEq)]
struct Run {
    no: u64,
    song: Song,
    /// The playhead heard when they were fired.
    from: f64,
}

/// What a read of one helper track gave.
#[derive(Debug, Clone, PartialEq)]
pub struct Checked {
    pub input: Result<(), String>,
    /// Live's `playing_slot_index`: a slot, or below 0 for none.
    pub playing: Option<i64>,
    /// Its empty slots, when the read asked for them.
    pub empty: Option<BTreeSet<u32>>,
}

/// The rule.
#[derive(Debug, Clone, Default, PartialEq)]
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
    helpers: Vec<Helper>,
    /// The track list's version: a look asked before it changed is void.
    epoch: u64,
    /// Whether the next check reads the slots.
    slots_due: bool,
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
                    input: None,
                    empty: BTreeSet::new(),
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
            epoch: 0,
            slots_due: true,
            run: None,
            runs: 0,
            told: None,
        }
    }

    /// Whether the next check reads the slots too.
    pub fn slots_due(&self) -> bool {
        self.slots_due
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
            self.slots_due |= helper.track.is_err();
            helper.arm = None;
            if track.is_err() && helper.take.take().is_some() {
                gone.push(helper.name.clone());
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
        self.judge()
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
        self.switch = muted;
        let mut acts = vec![log(json!({"step": "switch", "on": on}))];
        if on {
            self.slots_due = true;
            acts.push(Act::Check { after_ms: 0 });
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
        self.slots_due |= self.helpers.iter().any(|h| h.empty.is_empty());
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
                return vec![log(json!({"step": "jump", "from": was, "to": pos}))];
            }
            if pos > was {
                self.settling = false;
            }
        }
        self.judge()
    }

    /// The song to record at `pos`, or why none (none known yet: the words
    /// say what is waited for).
    fn wanted(&self, pos: f64) -> Result<Song, String> {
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
        let song = song_at(songs, pos).ok_or("no song at the playhead".to_string())?;
        let ready: Vec<Ready> = self.helpers.iter().map(Helper::ready).collect();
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
        let words: Vec<String> = self
            .helpers
            .iter()
            .filter_map(|h| Some(format!("{}: {}", h.name, h.problem()?)))
            .collect();
        words.join("; ")
    }

    /// What the state asks for now: takes of the song at the playhead
    /// started, the running ones ended, or nothing.
    fn judge(&mut self) -> Vec<Act> {
        let ours = self.halted.is_some_and(|at| self.now - at < HALT_MS);
        let (Some(true), Some((pos, _)), false) = (self.playing, self.heard, self.settling || ours)
        else {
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
        let problems: Vec<Option<String>> = self.helpers.iter().map(Helper::problem).collect();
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
        self.run = Some(Run {
            no: run,
            song,
            from: pos,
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
        let Some(song) = self.run.as_ref().map(|run| run.song.name.clone()) else {
            return Vec::new();
        };
        let mut acts = Vec::new();
        let mut takes = Vec::new();
        for helper in &mut self.helpers {
            let Some(take) = helper.take.take() else {
                continue;
            };
            let name = take.name(&song);
            takes.push(
                json!({"track": helper.name, "slot": take.slot, "name": name,
                "beats": take.beats, "recorded": take.recording}),
            );
            if let (false, Ok(track)) = (take.named, &helper.track) {
                acts.push(Act::Name {
                    track: *track,
                    slot: take.slot,
                    name,
                });
            }
        }
        acts.push(log(
            json!({"step": "ended", "why": why, "song": song, "takes": takes}),
        ));
        acts
    }

    /// A fire's answer: whether Live played when it came (`played`), and for
    /// each shot whether its slot held a clip already, or why Live refused
    /// it. `ms`: how long the answer took.
    pub fn fired(
        &mut self,
        run: u64,
        shots: &[Shot],
        played: Option<bool>,
        answers: &[Result<bool, String>],
        ms: u64,
    ) -> Vec<Act> {
        let mut acts = Vec::new();
        if played == Some(false) {
            // Live stopped before the fire came: the fire started it again.
            acts.push(Act::Halt);
            acts.push(warn(
                json!({"step": "halt", "run": run, "why": "a fire came after the stop and started Live"}),
            ));
            self.halted = Some(self.now);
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
            self.slots_due = true;
            let slots = self.slots_of(&again);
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
        let Some((song, from)) = self
            .run
            .as_ref()
            .filter(|r| r.no == run)
            .map(|r| (r.song.clone(), r.from))
        else {
            return Vec::new();
        };
        let mut acts = Vec::new();
        let mut stops = Vec::new();
        if epoch == self.epoch && played == Some(true) {
            for (shot, seen) in shots.iter().zip(seen) {
                let helper = &mut self.helpers[shot.helper];
                let Some(take) = helper.take.as_mut().filter(|t| t.slot == shot.slot) else {
                    continue;
                };
                let lost = match seen.recording {
                    Some(true) => {
                        acts.extend(measure(take, seen, &helper.name, shot, &song, from));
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
                acts.push(warn(
                    json!({"step": "early_end", "run": run, "track": helper.name,
                    "slot": shot.slot, "song": song.name, "why": lost, "beats": take.beats,
                    "at": seen.time.or(self.heard.map(|h| h.0)),
                    "back_to_arranger": back_to_arranger, "plays": seen.playing}),
                ));
                // An empty slot has no clip to name.
                if !take.named && seen.recording.is_some() {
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
        let mut takes = self
            .helpers
            .iter()
            .filter_map(|h| h.take.as_ref())
            .peekable();
        if takes.peek().is_some() {
            let measured = takes.all(|t| t.starts.len() == MEASURES);
            acts.push(Act::Look {
                run,
                after_ms: if measured { WATCH_MS } else { LOOK_MS },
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
                    helper.input = Some(Err(format!("not read: {why}")));
                }
                let mut acts = vec![warn(json!({"step": "checked", "error": why}))];
                acts.extend(self.judge());
                return acts;
            }
        };
        let mut stops = Vec::new();
        let mut kept = Vec::new();
        for (helper, read) in self.helpers.iter_mut().zip(read) {
            helper.input = Some(read.input);
            if let Some(empty) = read.empty {
                helper.empty = empty;
                if let Some(take) = &helper.take {
                    helper.empty.remove(&take.slot);
                }
                self.slots_due = false;
            }
            let holds = read.playing.is_some_and(|slot| slot >= 0);
            let Ok(track) = helper.track else { continue };
            if helper.stops == 0 || helper.take.is_some() {
                continue;
            }
            if !holds {
                helper.stops = 0;
            } else if helper.stops < STOPS {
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
        if !kept.is_empty() {
            acts.push(warn(json!({"step": "plays_back", "tracks": kept,
                "why": "the track still holds its clip after every stop: it would play at the next start"})));
        }
        let free: Vec<usize> = self.helpers.iter().map(|h| h.empty.len()).collect();
        let problems = self.words();
        acts.push(Act::Log {
            warn: !problems.is_empty() && self.switch == Some(Ok(false)),
            fields: json!({"step": "checked", "empty": free, "problems": problems}),
        });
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
                        (None, None) => h.problem(),
                    },
                })
                .collect(),
        }
    }
}

/// A look saw the take record: its start measured until [`MEASURES`] looks
/// did (then named), and watched after that.
fn measure(
    take: &mut Take,
    seen: &Seen,
    helper: &str,
    shot: &Shot,
    song: &Song,
    from: f64,
) -> Vec<Act> {
    let (Some(time), Some(position)) = (seen.time, seen.position) else {
        return Vec::new();
    };
    take.recording = true;
    take.misses = 0;
    take.beats = position;
    let start = time - position;
    if take.starts.len() < MEASURES {
        take.starts.push(start);
        if take.starts.len() < MEASURES {
            return Vec::new();
        }
        take.named = true;
        let start = take.start().unwrap_or(start);
        return vec![
            Act::Name {
                track: shot.track,
                slot: shot.slot,
                name: take.name(&song.name),
            },
            Act::Log {
                fields: json!({"step": "measured", "track": helper, "slot": shot.slot,
                    "song": song.name, "start": start, "spread": spread(&take.starts),
                    "sure": take.sure(), "after_play": start - from,
                    "into_song": start - song.start}),
                warn: !take.sure(),
            },
        ];
    }
    let off = (start - take.start().unwrap_or(start)).abs();
    if take.drifted || off <= SPREAD_MAX {
        return Vec::new();
    }
    // A jump too small for `jumped`: the rest of the take lies elsewhere.
    take.drifted = true;
    vec![
        Act::Name {
            track: shot.track,
            slot: shot.slot,
            name: take.name(&song.name),
        },
        warn(
            json!({"step": "drifted", "track": helper, "slot": shot.slot,
            "song": song.name, "beats": position, "off": off}),
        ),
    ]
}

#[cfg(test)]
#[path = "takes/tests.rs"]
mod tests;
