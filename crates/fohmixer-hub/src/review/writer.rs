//! The recording's own thread (#320): everything that touches its disk. The
//! packets, the history's lines and the files' starts and ends come through
//! one queue ([`Queue`]), in their order; the audio path and the hub's tasks
//! only put things in it and never wait. A full queue takes no packet: the
//! lost ones are counted and stand as silence in the file, since a file's
//! time is wall time (`place.rs`).

use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use fohmixer_proto::review::{Recording, ReviewEnd, ReviewGaps, ReviewHead, ReviewLine};
use serde_json::json;

use super::keep::{HISTORY, SOUND, append, path_of, remove, sweep};
use super::opus_file::{OpusFile, SILENCE};
use super::place::{FRAME_MS, Judge, Put, missing};
use super::wave::Wave;
use crate::day_files::{UtcDate, date_of, today, ymd};
use crate::events::EventLog;
use crate::listen::Packet;

/// The packets (and history lines) the queue takes: 30 s of sound.
pub const QUEUE: usize = 1500;
/// How often the disk's free space is read.
pub const LOOK: Duration = Duration::from_secs(10);
/// How long after a failed write the disk is taken for broken.
pub const AGAIN: Duration = Duration::from_secs(60);

/// What the thread does.
pub enum Order {
    /// A file starts.
    Open {
        name: String,
        started: Instant,
        head: Box<ReviewHead>,
    },
    /// The packets of a matrix that came at `at`; `lost`: packets the full queue
    /// did not take before them.
    Sound {
        at: Instant,
        packets: Vec<Packet>,
        lost: u64,
    },
    /// A line of the history.
    Line(String),
    /// The file ends.
    Close { at: Instant, ended: ReviewEnd },
    /// The file goes: no sound ever came.
    Discard,
    /// The thread ends (a file still open goes on in the next start's
    /// index as [`ReviewEnd::CutOff`]: the task closes it first).
    Stop,
}

/// Whether `more` fit in a queue holding `queued`.
pub fn fits(queued: usize, more: usize) -> bool {
    queued + more <= QUEUE
}

/// The way in: bounded for what comes all the time, open for the starts and
/// ends (a file never misses its end).
pub struct Queue {
    tx: Sender<Order>,
    queued: Arc<AtomicUsize>,
    lost: AtomicU64,
    /// The matrices that came: the task sees by it whether sound comes.
    heard: AtomicU64,
}

impl Queue {
    /// A matrix's packets; lost when the queue is full.
    pub fn sound(&self, at: Instant, packets: Vec<Packet>) {
        self.heard.fetch_add(1, Ordering::Relaxed);
        let count = packets.len();
        if !fits(self.queued.load(Ordering::Relaxed), count) {
            self.lost.fetch_add(count as u64, Ordering::Relaxed);
            return;
        }
        self.queued.fetch_add(count, Ordering::Relaxed);
        let lost = self.lost.swap(0, Ordering::Relaxed);
        self.order(Order::Sound { at, packets, lost });
    }

    /// A line of the history; false: the queue is full, it is not taken.
    pub fn line(&self, line: String) -> bool {
        if !fits(self.queued.load(Ordering::Relaxed), 1) {
            return false;
        }
        self.queued.fetch_add(1, Ordering::Relaxed);
        self.order(Order::Line(line));
        true
    }

    /// A start, an end: always taken.
    pub fn order(&self, order: Order) {
        // The thread ends only at a Stop.
        let _ = self.tx.send(order);
    }

    /// How many matrices came so far.
    pub fn heard(&self) -> u64 {
        self.heard.load(Ordering::Relaxed)
    }
}

/// A queue and its other end, with the count it holds.
pub fn queue() -> (Arc<Queue>, Receiver<Order>, Arc<AtomicUsize>) {
    let (tx, rx) = channel();
    let queued = Arc::new(AtomicUsize::new(0));
    let queue = Arc::new(Queue {
        tx,
        queued: Arc::clone(&queued),
        lost: AtomicU64::new(0),
        heard: AtomicU64::new(0),
    });
    (queue, rx, queued)
}

/// The file being written, as `/api/status` shows it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Writing {
    pub file: String,
    pub song: String,
    pub len_ms: u64,
    pub gaps: ReviewGaps,
}

/// What the thread knows of the disk, for the status and the rule.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Disk {
    /// The disk was read at least once.
    pub read: bool,
    pub files: u64,
    pub used_bytes: u64,
    pub free_bytes: Option<u64>,
    /// Why nothing can be recorded.
    pub problem: Option<String>,
    /// How many writes failed: each ended the file it was for.
    pub failures: u64,
    pub writing: Option<Writing>,
}

impl Disk {
    /// Why no recording may start now.
    pub fn shut(&self) -> Option<&str> {
        match &self.problem {
            Some(problem) => Some(problem),
            None if self.read => None,
            None => Some("the recordings' disk is not read yet"),
        }
    }
}

/// [`Disk`], shared.
#[derive(Default)]
pub struct Shared(Mutex<Disk>);

impl Shared {
    pub fn get(&self) -> MutexGuard<'_, Disk> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// How much is kept, and when the disk is too full.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub keep_days: i64,
    pub max_bytes: u64,
    pub min_free_bytes: u64,
}

/// Why a disk with `free` bytes takes no recording.
pub fn too_full(free: u64, min_free: u64) -> Option<String> {
    (free < min_free).then(|| {
        format!(
            "less than {} GB free on the recordings' disk",
            min_free / GB
        )
    })
}

/// A gigabyte, as disks count.
pub const GB: u64 = 1_000_000_000;

/// The open file.
struct Open {
    name: String,
    day: UtcDate,
    started: Instant,
    head: Box<ReviewHead>,
    sound: OpusFile<BufWriter<File>>,
    history: File,
    judge: Judge,
    /// Packets that wait for their place.
    kept: Vec<Packet>,
    wave: Wave,
    gaps: ReviewGaps,
}

/// The thread's state.
pub struct Writer {
    dir: PathBuf,
    limits: Limits,
    pre_skip: u16,
    shared: Arc<Shared>,
    events: EventLog,
    open: Option<Open>,
    looked: Option<Instant>,
    failed: Option<Instant>,
    swept: Option<UtcDate>,
}

impl Writer {
    pub fn new(
        dir: PathBuf,
        limits: Limits,
        pre_skip: u16,
        shared: Arc<Shared>,
        events: EventLog,
    ) -> Self {
        Self {
            dir,
            limits,
            pre_skip,
            shared,
            events,
            open: None,
            looked: None,
            failed: None,
            swept: None,
        }
    }

    /// Carries the orders out until [`Order::Stop`].
    pub fn run(mut self, rx: &Receiver<Order>, queued: &AtomicUsize) {
        loop {
            self.look_if_due(Instant::now());
            let order = match rx.recv_timeout(LOOK) {
                Ok(order) => order,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            let taken = match &order {
                Order::Sound { packets, .. } => packets.len(),
                Order::Line(_) => 1,
                Order::Stop => return,
                _ => 0,
            };
            self.take(order);
            queued.fetch_sub(taken, Ordering::Relaxed);
        }
    }

    /// One order; a failed write ends the file.
    fn take(&mut self, order: Order) {
        let done = match order {
            // The close queued just before it failed: the task hears of it
            // with its next tick and starts another once the disk works.
            Order::Open { .. } if self.failed.is_some() => Ok(()),
            Order::Open {
                name,
                started,
                head,
            } => self.open(name, started, head),
            Order::Sound { at, packets, lost } => self.sound(at, packets, lost),
            Order::Line(line) => self.line(line),
            Order::Close { at, ended } => self.close(at, ended),
            Order::Discard => {
                self.discard();
                Ok(())
            }
            Order::Stop => Ok(()),
        };
        if let Err(e) = done {
            self.fail(&e);
        }
    }

    fn open(&mut self, name: String, started: Instant, head: Box<ReviewHead>) -> io::Result<()> {
        let mut history = File::create_new(path_of(&self.dir, &name, HISTORY))?;
        let sound = File::create_new(path_of(&self.dir, &name, SOUND))?;
        let mut line = serde_json::to_vec(&head)?;
        line.push(b'\n');
        history.write_all(&line)?;
        let song = head.song.title();
        // One stream a file: its serial says nothing.
        let sound = OpusFile::new(
            BufWriter::new(sound),
            1,
            self.pre_skip,
            &format!("fohmixer {}", head.hub),
            &song,
        )?;
        tracing::info!(file = %name, song = %song, "review: a recording started");
        self.events.record(
            "review",
            json!({"step": "start", "file": name, "song": song}),
        );
        self.shared.get().writing = Some(Writing {
            file: name.clone(),
            song,
            len_ms: 0,
            gaps: ReviewGaps::default(),
        });
        self.open = Some(Open {
            day: date_of(i64::try_from(head.started_ms).unwrap_or(0)),
            name,
            started,
            head,
            sound,
            history,
            judge: Judge::default(),
            kept: Vec::new(),
            wave: Wave::default(),
            gaps: ReviewGaps::default(),
        });
        Ok(())
    }

    fn sound(&mut self, at: Instant, packets: Vec<Packet>, lost: u64) -> io::Result<()> {
        let Some(open) = &mut self.open else {
            return Ok(());
        };
        open.gaps.dropped += lost;
        open.put(at, packets)?;
        self.tell();
        Ok(())
    }

    fn line(&mut self, mut line: String) -> io::Result<()> {
        let Some(open) = &mut self.open else {
            return Ok(());
        };
        line.push('\n');
        open.history.write_all(line.as_bytes())
    }

    /// The open file's state for `/api/status`.
    fn tell(&self) {
        let Some(open) = &self.open else {
            return;
        };
        if let Some(writing) = &mut self.shared.get().writing {
            writing.len_ms = open.packets() * FRAME_MS;
            writing.gaps = open.gaps;
        }
    }

    fn close(&mut self, at: Instant, ended: ReviewEnd) -> io::Result<()> {
        let Some(mut open) = self.open.take() else {
            return Ok(());
        };
        self.shared.get().writing = None;
        open.fill(at)?;
        let len_ms = open.sound.written() * FRAME_MS;
        open.sound
            .finish()?
            .into_inner()
            .map_err(io::IntoInnerError::into_error)?;
        let len = |ending| std::fs::metadata(path_of(&self.dir, &open.name, ending));
        let recording = Recording {
            day: ymd(open.day),
            bytes: len(SOUND)?.len() + len(HISTORY)?.len(),
            file: open.name,
            song: open.head.song.clone(),
            started_ms: open.head.started_ms,
            len_ms,
            gaps: Some(open.gaps),
            ended,
        };
        append(&self.dir, &recording)?;
        let gaps = open.gaps;
        tracing::info!(file = %recording.file, len_ms, bytes = recording.bytes, holes = gaps.holes, hole_ms = gaps.hole_ms, dropped = gaps.dropped, ended = ?ended, "review: a recording ended");
        self.events.record(
            "review",
            json!({"step": "end", "file": recording.file, "song": recording.song.title(),
                   "len_ms": len_ms, "bytes": recording.bytes, "lead_ms": gaps.lead_ms,
                   "holes": gaps.holes, "hole_ms": gaps.hole_ms, "dropped": gaps.dropped,
                   "ended": ended}),
        );
        self.sweep(false)
    }

    fn discard(&mut self) {
        self.shared.get().writing = None;
        // Closed before it is deleted.
        if let Some(name) = self.open.take().map(|open| open.name) {
            self.events
                .record("review", json!({"step": "discard", "file": name}));
            remove(&self.dir, &name);
        }
    }

    /// A write failed: the file ends where it is (the index gets it once
    /// the disk works again), and nothing is recorded for [`AGAIN`].
    fn fail(&mut self, e: &io::Error) {
        let file = self.open.take().map(|open| open.name);
        self.failed = Some(Instant::now());
        // The task sees all of it at once, or nothing yet.
        let mut disk = self.shared.get();
        disk.writing = None;
        disk.failures += 1;
        self.problem(disk, Some(format!("the recordings' disk: {e}")), file);
    }

    /// The disk's problem now; a change is one record.
    fn problem(
        &self,
        mut disk: MutexGuard<'_, Disk>,
        problem: Option<String>,
        file: Option<String>,
    ) {
        if disk.problem == problem {
            return;
        }
        match &problem {
            Some(problem) => {
                tracing::warn!(problem = %problem, file = ?file, "review: the recordings' disk does not take them");
            }
            None => tracing::info!("review: the recordings' disk takes them again"),
        }
        self.events.record(
            "review",
            json!({"step": "disk", "problem": problem, "file": file, "free_bytes": disk.free_bytes}),
        );
        disk.problem = problem;
    }

    fn look_if_due(&mut self, now: Instant) {
        if self.looked.is_some_and(|at| now.duration_since(at) < LOOK) {
            return;
        }
        // A file cut off by a hub that went down or by the disk gets its
        // line in the index now (none is open then).
        let cut_off = self.looked.is_none() || self.failed.is_some();
        self.looked = Some(now);
        if self
            .failed
            .is_some_and(|at| now.saturating_duration_since(at) < AGAIN)
        {
            return;
        }
        if let Err(e) = self.look(cut_off) {
            self.fail(&e);
        }
    }

    /// Reads the free space, and brings the folder in order at the start,
    /// after a failure (`cut_off`) and on every new day.
    fn look(&mut self, cut_off: bool) -> io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        if cut_off || self.swept != Some(today()) {
            self.sweep(cut_off)?;
        }
        let free = fs4::available_space(&self.dir)?;
        self.failed = None;
        let mut disk = self.shared.get();
        disk.free_bytes = Some(free);
        disk.read = true;
        self.problem(disk, too_full(free, self.limits.min_free_bytes), None);
        Ok(())
    }

    fn sweep(&mut self, cut_off: bool) -> io::Result<()> {
        let day = today();
        let keep = (self.limits.keep_days, self.limits.max_bytes);
        let (files, used) = sweep(&self.dir, day, keep, cut_off.then_some(self.pre_skip))?;
        self.swept = Some(day);
        let mut disk = self.shared.get();
        disk.files = files;
        disk.used_bytes = used;
        Ok(())
    }
}

impl Open {
    /// How long the file is with what waits, in packets.
    fn packets(&self) -> u64 {
        self.sound.written() + self.kept.len() as u64
    }

    fn ms(&self, at: Instant) -> u64 {
        u64::try_from(at.saturating_duration_since(self.started).as_millis()).unwrap_or(u64::MAX)
    }

    /// A matrix's packets that came at `at`: they wait, or go into the file
    /// with those that did.
    fn put(&mut self, at: Instant, packets: Vec<Packet>) -> io::Result<()> {
        let count = packets.len() as u64;
        let puts = self.judge.matrix(self.packets(), count, self.ms(at));
        self.kept.extend(packets);
        self.write(&puts)
    }

    /// The file ends at `at`: what waits goes in, and silence for what is
    /// missing after it, a hole when the stream ended before the file.
    fn fill(&mut self, at: Instant) -> io::Result<()> {
        let puts = self.judge.rest();
        self.write(&puts)?;
        let (packets, hole) = missing(self.packets(), self.ms(at));
        if hole || self.sound.written() == 0 {
            self.silence(packets)?;
        } else {
            self.still(packets)?;
        }
        let rms = self.wave.rest();
        self.loud(rms)
    }

    /// Puts what waits where it belongs. What came before the file's start
    /// is no loss.
    fn write(&mut self, puts: &[Put]) -> io::Result<()> {
        for put in puts {
            self.silence(put.silence)?;
            if self.sound.written() > 0 {
                self.gaps.dropped += put.skip;
            }
            let packets = self.kept.drain(..put.packets as usize);
            let packets: Vec<Packet> = packets.skip(put.skip as usize).collect();
            for packet in packets {
                self.push(&packet.bytes, packet.power)?;
            }
        }
        Ok(())
    }

    /// A hole's silent packets; before the first sound they are the lead.
    fn silence(&mut self, packets: u64) -> io::Result<()> {
        if packets == 0 {
            return Ok(());
        }
        let ms = packets * FRAME_MS;
        if self.sound.written() > 0 {
            self.gaps.holes += 1;
            self.gaps.hole_ms += ms;
            let mut line = ReviewLine::at(self.sound.written() * FRAME_MS);
            line.hole_ms = Some(ms);
            self.note(&line)?;
        } else {
            self.gaps.lead_ms += ms;
        }
        self.still(packets)
    }

    fn still(&mut self, packets: u64) -> io::Result<()> {
        for _ in 0..packets {
            self.push(&SILENCE, 0.0)?;
        }
        Ok(())
    }

    /// A packet into the file, its power into the second it is of.
    fn push(&mut self, bytes: &[u8], power: f32) -> io::Result<()> {
        self.sound.push(bytes.to_vec())?;
        let rms = self.wave.push(power);
        self.loud(rms)
    }

    /// The loudness of the second that ends here.
    fn loud(&mut self, rms: Option<f64>) -> io::Result<()> {
        if rms.is_none() {
            return Ok(());
        }
        let mut line = ReviewLine::at(self.sound.written() * FRAME_MS);
        line.rms = rms;
        self.note(&line)
    }

    /// The thread's own line in the history.
    fn note(&mut self, line: &ReviewLine) -> io::Result<()> {
        let mut text = serde_json::to_vec(line)?;
        text.push(b'\n');
        self.history.write_all(&text)
    }
}

/// Starts the thread; the receiver ends when it is over.
pub fn spawn(
    writer: Writer,
    rx: Receiver<Order>,
    queued: Arc<AtomicUsize>,
) -> io::Result<tokio::sync::oneshot::Receiver<()>> {
    let (done, over) = tokio::sync::oneshot::channel::<()>();
    std::thread::Builder::new()
        .name("review".into())
        .spawn(move || {
            writer.run(&rx, &queued);
            drop(done);
        })?;
    Ok(over)
}

#[cfg(test)]
mod tests;
