//! The recording of the band's mix with its faders (#320, ROZHODNUTÉ of
//! 25.12.2026; `[review]`, off without it): the mix as it went to the hall,
//! a file a song, and beside each the history of every strip's fader and
//! mute and of the band set's place, so the worship leader can hear and see
//! a service again.
//!
//! - The router (`router/review.rs`) follows the faders, the transport and
//!   the song for itself and tells them here every [`TICK`] ([`Heard`]);
//!   what it hears of the place becomes marks (`marks.rs`).
//! - One task ([`Recorder`]) decides (`rule.rs`: when a file starts, goes on
//!   and ends), holds the recording's own Listen slot
//!   ([`Listen::start_review`]) and makes the history's lines (`faders.rs`).
//! - The sound comes from the hub's Listen as Opus packets and goes straight
//!   into the queue of the writer's thread (`writer.rs`), which alone
//!   touches the disk: nothing in the audio path or in a hub task waits for
//!   it. A file's time is wall time (`place.rs`), its sound Ogg Opus
//!   (`opus_file.rs`), its loudness a value a second (`wave.rs`); what is
//!   kept: `keep.rs`.
//! - What a page is told of it is `read.rs`, by the clock on the wall
//!   (`times.rs`); its addresses are `routes/review.rs`.
//!
//! The files' words are `fohmixer_proto::review`. `/api/status` `review`
//! says whether it records or why not; the event log's `review` records tell
//! each start, end, refusal and trouble with the disk.

pub mod faders;
pub mod keep;
pub mod marks;
pub mod opus_file;
pub mod place;
pub mod read;
pub mod rule;
pub mod times;
pub mod wave;
pub mod writer;

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::Context as _;
use fohmixer_proto::review::{
    REVIEW_FORMAT, ReviewChange, ReviewEnd, ReviewHead, ReviewSong, ReviewStatus, ReviewTrack,
};
use serde_json::json;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::config::ReviewCfg;
use crate::events::EventLog;
use crate::listen::encoder::Encoder;
use crate::listen::{Lease, Listen, SetNames};
use faders::Faders;
use marks::Mark;
use rule::{Gate, Run, Step, step};
use writer::{Order, Queue, Shared, Writer};

/// How often the router tells what is new: the history's step.
pub const TICK: Duration = Duration::from_millis(200);
/// A file whose sound does not come within this is none.
pub const TRIAL_MS: u64 = 5_000;
/// How long after such a try the next one waits.
pub const AGAIN_MS: u64 = 60_000;
/// How often a file whose sound went asks Listen for it anew (its rack
/// switched on again: the set may have been loaded meanwhile).
pub const RELISTEN_MS: u64 = 30_000;
/// How long the hub's stop waits for the last file's end.
pub const STOP_WAIT: Duration = Duration::from_secs(3);

/// What the router tells.
#[derive(Debug)]
pub enum Heard {
    /// The layout's strips, their values to come with the next tick.
    Strips(Vec<ReviewTrack>),
    Tick(Tick),
}

/// The Live sets now, and what changed since the tick before.
#[derive(Debug, Clone)]
pub struct Tick {
    pub at: Instant,
    /// Hub UTC, ms.
    pub utc_ms: u64,
    /// The song the transport plays in; none while it stands or plays
    /// outside every song.
    pub song: Option<ReviewSong>,
    /// Where the songs' set stands now.
    pub mark: Mark,
    /// Its marks since the tick before.
    pub marks: Vec<Mark>,
    pub changes: Vec<ReviewChange>,
}

/// What `/api/status` reads.
#[derive(Default)]
pub struct Review {
    disk: Arc<Shared>,
    why: Mutex<Option<String>>,
}

impl Review {
    fn why(&self, why: Option<String>) {
        *self.why.lock().unwrap_or_else(PoisonError::into_inner) = why;
    }

    pub fn status(&self) -> ReviewStatus {
        let why = self
            .why
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let disk = self.disk.get().clone();
        let writing = disk.writing;
        ReviewStatus {
            recording: writing.is_some(),
            why,
            file: writing.as_ref().map(|w| w.file.clone()),
            song: writing.as_ref().map(|w| w.song.clone()),
            seconds: writing.as_ref().map_or(0, |w| w.len_ms / 1000),
            gaps: writing.map(|w| w.gaps).unwrap_or_default(),
            files: disk.files,
            used_bytes: disk.used_bytes,
            free_bytes: disk.free_bytes,
            error: disk.problem,
        }
    }
}

/// Whether a file that never had sound is given up at `now_ms`.
pub fn soundless(trial: bool, started_ms: u64, now_ms: u64) -> bool {
    trial && now_ms.saturating_sub(started_ms) >= TRIAL_MS
}

/// Whether the sound, last heard at `sound_ms`, is asked for anew, last
/// done at `asked_ms`.
pub fn relisten(sound_ms: u64, asked_ms: u64, now_ms: u64) -> bool {
    now_ms.saturating_sub(sound_ms) >= TRIAL_MS && now_ms.saturating_sub(asked_ms) >= RELISTEN_MS
}

/// The file being written, as the task sees it.
struct Now {
    run: Run,
    started: Instant,
    /// The writes that had failed before it.
    failures: u64,
}

/// The recording's task.
pub struct Recorder {
    cfg: ReviewCfg,
    listen: Arc<Listen>,
    sets: SetNames,
    events: EventLog,
    queue: Arc<Queue>,
    review: Arc<Review>,
    faders: Faders,
    /// The marks no line of the file told yet.
    marks: Vec<Mark>,
    begun: Instant,
    now: Option<Now>,
    lease: Option<Lease>,
    /// No sound came yet since the listen began: a file of it is none.
    trial: bool,
    /// The matrices heard, when the last came and when it was last asked
    /// for.
    sound: (u64, u64, u64),
    /// Until when no file starts, and why.
    pause: Option<(u64, String)>,
    /// The refusal last told: the song and why.
    refused: Option<(ReviewSong, String)>,
}

impl Recorder {
    pub fn new(
        cfg: ReviewCfg,
        listen: Arc<Listen>,
        sets: SetNames,
        events: EventLog,
        queue: Arc<Queue>,
        review: Arc<Review>,
    ) -> Self {
        let faders = Faders::new(&cfg.path);
        Self {
            cfg,
            listen,
            sets,
            events,
            queue,
            review,
            faders,
            marks: Vec::new(),
            begun: Instant::now(),
            now: None,
            lease: None,
            trial: false,
            sound: (0, 0, 0),
            pause: None,
            refused: None,
        }
    }

    pub fn hear(&mut self, heard: Heard) {
        match heard {
            Heard::Strips(strips) => self.faders.renew(strips),
            Heard::Tick(tick) => self.tick(tick),
        }
    }

    fn ms(&self, at: Instant) -> u64 {
        u64::try_from(at.saturating_duration_since(self.begun).as_millis()).unwrap_or(u64::MAX)
    }

    fn tick(&mut self, mut tick: Tick) {
        for change in std::mem::take(&mut tick.changes) {
            self.faders.hear(change);
        }
        self.marks.append(&mut tick.marks);
        let now_ms = self.ms(tick.at);
        self.hear_sound(now_ms);
        let (failures, disk) = {
            let disk = self.review.disk.get();
            (disk.failures, disk.shut().map(str::to_string))
        };
        if self.now.as_ref().is_some_and(|n| n.failures != failures) {
            // The writer ended the file (its record says why).
            self.forget();
        }
        if self
            .pause
            .as_ref()
            .is_some_and(|(until, _)| now_ms >= *until)
        {
            self.pause = None;
        }
        let way = self.faders.stopped();
        let shut = Gate {
            disk: disk.as_deref(),
            way: way.as_deref(),
            pause: self.pause.as_ref().map(|(_, why)| why.as_str()),
        }
        .shut();
        let run = self.now.as_ref().map(|n| &n.run);
        match step(run, tick.song.as_ref(), shut.is_none(), now_ms) {
            Step::Stay => {}
            Step::Start => self.start(&tick, now_ms, failures),
            Step::Next(ended) => {
                self.write(&tick, now_ms);
                self.end(ended, tick.at);
                self.start(&tick, now_ms, failures);
            }
            Step::End(ended) => {
                self.write(&tick, now_ms);
                self.end(ended, tick.at);
            }
        }
        if self.now.is_none() {
            // Between two files the listen goes on; without a next one not.
            self.lease = None;
            self.marks.clear();
        }
        self.listen_on(now_ms);
        self.write(&tick, now_ms);
        self.tell(&tick, shut);
    }

    fn start(&mut self, tick: &Tick, now_ms: u64, failures: u64) {
        let Some(song) = tick.song.clone() else {
            return;
        };
        let (path, strips) = self.faders.state();
        self.faders.told();
        // What came before the file's start is not in it.
        self.marks.clear();
        self.queue.order(Order::Open {
            name: keep::name_of(tick.utc_ms),
            started: tick.at,
            head: Box::new(ReviewHead {
                v: REVIEW_FORMAT,
                hub: env!("CARGO_PKG_VERSION").to_string(),
                started_ms: tick.utc_ms,
                song: song.clone(),
                mark: tick.mark.told(tick.at),
                path,
                // The config has it in the path (`ReviewCfg::validate`).
                tap: self.cfg.tap().unwrap_or(0),
                strips,
            }),
        });
        if self.lease.is_none() {
            self.listen(now_ms);
            self.trial = true;
        }
        self.refused = None;
        self.now = Some(Now {
            run: Run {
                song,
                started_ms: now_ms,
                played_ms: now_ms,
            },
            started: tick.at,
            failures,
        });
    }

    /// Takes the recording's Listen slot (again).
    fn listen(&mut self, now_ms: u64) {
        // The old one first: its rack goes off before the new one's on.
        self.lease = None;
        let queue = Arc::clone(&self.queue);
        let set = (self.sets)(&self.cfg.instance).unwrap_or_default();
        self.lease = Some(self.listen.start_review(
            &self.cfg.instance,
            &set,
            &self.cfg.track,
            Arc::new(move |at, packets| queue.sound(at, packets)),
        ));
        self.sound = (self.queue.heard(), now_ms, now_ms);
    }

    /// The file ends; one no sound ever came for is none.
    fn end(&mut self, ended: ReviewEnd, at: Instant) {
        if self.now.take().is_none() {
            return;
        }
        self.queue.order(if self.trial {
            Order::Discard
        } else {
            Order::Close { at, ended }
        });
    }

    /// The file is gone, the listen with it.
    fn forget(&mut self) {
        self.now = None;
        self.lease = None;
    }

    /// Whether sound came since the last look.
    fn hear_sound(&mut self, now_ms: u64) {
        let heard = self.queue.heard();
        if heard != self.sound.0 {
            self.sound = (heard, now_ms, self.sound.2);
            self.trial = false;
        }
    }

    /// Whether the file's sound comes: one without any is given up, one
    /// whose sound went asks for it anew.
    fn listen_on(&mut self, now_ms: u64) {
        let Some(now) = &self.now else {
            return;
        };
        if soundless(self.trial, now.run.started_ms, now_ms) {
            let why = self.soundless_why();
            tracing::warn!(why = %why, "review: the mix's sound does not come: no recording");
            self.queue.order(Order::Discard);
            self.forget();
            self.pause = Some((now_ms + AGAIN_MS, why));
        } else if relisten(self.sound.1, self.sound.2, now_ms) {
            let silent_ms = now_ms - self.sound.1;
            tracing::warn!(
                silent_ms,
                "review: the mix's sound is gone; asking for it anew"
            );
            self.events.record(
                "review",
                json!({"step": "relisten", "silent_ms": silent_ms}),
            );
            let since = self.sound.1;
            self.listen(now_ms);
            self.sound.1 = since;
        }
    }

    /// Why no sound came.
    fn soundless_why(&self) -> String {
        let problem = self
            .listen
            .status(Instant::now())
            .review
            .and_then(|r| r.problem)
            .unwrap_or_else(|| "its device sends nothing".to_string());
        format!("no sound of {}: {problem}", self.cfg.track)
    }

    /// The history's line of this tick.
    fn write(&mut self, tick: &Tick, now_ms: u64) {
        let Some(now) = &mut self.now else {
            return;
        };
        if tick.song.is_some() {
            now.run.played_ms = now_ms;
        }
        let t = u64::try_from(tick.at.saturating_duration_since(now.started).as_millis())
            .unwrap_or(u64::MAX);
        let marks = self.marks.iter().map(|mark| mark.told(now.started));
        let Some(line) = self.faders.line(t, marks.collect()) else {
            return;
        };
        let taken = serde_json::to_string(&line).is_ok_and(|line| self.queue.line(line));
        // A full queue takes nothing: what is new waits for the next line.
        if taken {
            self.faders.told();
            self.marks.clear();
        }
    }

    /// Why nothing is recorded, for the status; a song it leaves out is one
    /// record a reason.
    fn tell(&mut self, tick: &Tick, shut: Option<String>) {
        if self.now.is_some() {
            self.review.why(None);
            return;
        }
        let shut = self.pause.as_ref().map(|(_, why)| why.clone()).or(shut);
        let why = shut.unwrap_or_else(|| "no song plays".to_string());
        self.review.why(Some(why.clone()));
        let Some(song) = &tick.song else {
            return;
        };
        if self
            .refused
            .as_ref()
            .is_some_and(|(s, w)| s.same(song) && *w == why)
        {
            return;
        }
        tracing::info!(song = %song.title(), why = %why, "review: a song is not recorded");
        self.events.record(
            "review",
            json!({"step": "refused", "song": song.title(), "why": why}),
        );
        self.refused = Some((song.clone(), why));
    }

    /// The hub stops: the file ends.
    fn stop(&mut self) {
        let now = Instant::now();
        self.hear_sound(self.ms(now));
        self.end(ReviewEnd::HubStopped, now);
        self.lease = None;
        self.queue.order(Order::Stop);
    }
}

/// Starts the recording (inside a tokio runtime): the writer's thread and
/// the task, which ends once the router did and the last file is closed.
pub fn spawn(
    cfg: ReviewCfg,
    listen: Arc<Listen>,
    sets: SetNames,
    events: EventLog,
    heard: mpsc::UnboundedReceiver<Heard>,
) -> anyhow::Result<(Arc<Review>, JoinHandle<()>)> {
    let pre_skip = Encoder::new()
        .and_then(|mut encoder| encoder.lookahead())
        .context("reading the Opus encoder's lookahead")?;
    let review = Arc::new(Review::default());
    let (queue, orders, queued) = writer::queue();
    let writer = Writer::new(
        cfg.folder.clone(),
        cfg.limits(),
        pre_skip,
        Arc::clone(&review.disk),
        events.clone(),
    );
    let over = writer::spawn(writer, orders, queued).context("starting the recording's thread")?;
    tracing::info!(folder = %cfg.folder.display(), instance = %cfg.instance, track = %cfg.track, "review: the band's mix is recorded while a song plays");
    let recorder = Recorder::new(cfg, listen, sets, events, queue, Arc::clone(&review));
    Ok((review, tokio::spawn(run(recorder, heard, over))))
}

async fn run(
    mut recorder: Recorder,
    mut heard: mpsc::UnboundedReceiver<Heard>,
    over: oneshot::Receiver<()>,
) {
    while let Some(heard) = heard.recv().await {
        recorder.hear(heard);
    }
    recorder.stop();
    // It ends by the thread's end: nothing is ever sent.
    let _ = over.await;
}

#[cfg(test)]
mod tests;
