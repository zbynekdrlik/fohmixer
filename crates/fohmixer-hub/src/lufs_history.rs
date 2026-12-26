//! The LUFS history's store (#219, the design on the ticket): the pure
//! recorder (`rules/lufs/history.rs`) behind a lock the router samples once
//! a second and the API reads, and its day files.
//!
//! - `<data>/lufs/lufs-YYYY-MM-DD.jsonl` (the UTC date of each minute), one
//!   minute line each, written by a thread of its own through the event
//!   log's machinery (`day_files.rs`): [`KEEP_DAYS`] days kept, a day file
//!   capped at [`DAY_CAP`] (past it nothing more that day, one warn
//!   `lufs_history` record).
//! - Producers never wait: the router puts each minute line into a queue of
//!   [`QUEUE`]; a full queue counts the line as dropped (`/api/status`
//!   `lufs.history.dropped`).
//! - A window ([`LufsHistory::history`]): the last hour from RAM, anything
//!   older read from the day files line by line (never a whole file in
//!   memory), bucketed to at most 900 values, each with the strip's fader
//!   beside it (#253) and its Live set's transport and song (#255).

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::day_files::UtcDate;
use fohmixer_proto::client::LufsHistoryStatus;
use fohmixer_proto::lufs::{HistoryDay, HistorySeries};
use serde_json::{Value, json};

use crate::day_files::{self, Appended, DayFiles, Limits, Sink};
use crate::events::EventLog;
use crate::rules::lufs::history::{
    HOLE, MINUTE_MS, MinuteLine, Point, Recorder, Sample, SetSample, SetSlots, WindowError,
    bucket_with, span_of, window,
};

/// The day files' folder in the data folder, and their stem.
pub const FOLDER: &str = "lufs";
pub const STEM: &str = "lufs";
/// Day files older than this many days are deleted: a recording of the
/// band's mix (#320), kept a year, shows its strips' loudness from them.
pub const KEEP_DAYS: i64 = 365;
/// The day files looked through for the days of a point: today's and those
/// of two weeks. Each is read whole, and nobody looks further back in the
/// graph.
pub const LISTED_DAYS: usize = 15;
/// A day file's size past which nothing more is written that day.
pub const DAY_CAP: u64 = 32 * 1024 * 1024;
/// Minute lines waiting for the writer before new ones are dropped.
pub const QUEUE: usize = 64;
/// The history's limits.
pub const LIMITS: Limits = Limits {
    keep_days: KEEP_DAYS,
    day_cap: DAY_CAP,
};

/// The history: cheap to clone, one per hub (the router samples it, the
/// API reads it).
#[derive(Debug, Clone)]
pub struct LufsHistory {
    recorder: Arc<Mutex<Recorder>>,
    tx: Option<SyncSender<MinuteLine>>,
    dropped: Arc<AtomicU64>,
    /// The day files' folder; none: RAM only.
    dir: Option<PathBuf>,
}

impl Default for LufsHistory {
    fn default() -> Self {
        Self::off()
    }
}

impl LufsHistory {
    /// A history that keeps the last hour in RAM and writes nothing.
    pub fn off() -> Self {
        Self {
            recorder: Arc::new(Mutex::new(Recorder::new())),
            tx: None,
            dropped: Arc::new(AtomicU64::new(0)),
            dir: None,
        }
    }

    /// The history of the data folder `data`, its writer a thread of its
    /// own that ends when the last handle is dropped.
    pub fn start(data: &Path, events: EventLog) -> std::io::Result<Self> {
        Self::start_with(data.join(FOLDER), LIMITS, events).map(|(history, _)| history)
    }

    /// [`LufsHistory::start`] in `dir` with other limits; the writer
    /// thread's handle.
    pub fn start_with(
        dir: PathBuf,
        limits: Limits,
        events: EventLog,
    ) -> std::io::Result<(Self, std::thread::JoinHandle<()>)> {
        let (history, rx) = Self::channel(Some(dir.clone()), QUEUE);
        let writer = std::thread::Builder::new()
            .name("lufs-history".into())
            .spawn(move || day_files::run(LufsWriter::new(dir, limits, events), &rx))?;
        Ok((history, writer))
    }

    /// A history reading `dir` whose lines go to the returned receiver, at
    /// most `capacity` waiting.
    pub fn channel(dir: Option<PathBuf>, capacity: usize) -> (Self, Receiver<MinuteLine>) {
        let (tx, rx) = sync_channel(capacity);
        let history = Self {
            recorder: Arc::new(Mutex::new(Recorder::new())),
            tx: Some(tx),
            dropped: Arc::new(AtomicU64::new(0)),
            dir,
        };
        (history, rx)
    }

    fn recorder(&self) -> MutexGuard<'_, Recorder> {
        self.recorder.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Samples every served point at the second of `ms` (the hub's UTC
    /// clock) when that second is not sampled yet; `items` (the points'
    /// readings and faders, `router/lufs.rs` `samples_of`) is asked only
    /// then. A minute that ended goes to the writer; never waits.
    pub fn sample(&self, ms: i64, items: impl FnOnce() -> Vec<Sample>) {
        self.sample_with(ms, || (items(), Vec::new()));
    }

    /// [`LufsHistory::sample`] with the points' Live sets (#255): `items`
    /// gives the points' samples and their sets' (`router/lufs.rs`).
    pub fn sample_with<'a>(
        &self,
        ms: i64,
        items: impl FnOnce() -> (Vec<Sample>, Vec<SetSample<'a>>),
    ) {
        let line = {
            let mut recorder = self.recorder();
            if !recorder.due(ms) {
                return;
            }
            let (points, sets) = items();
            recorder.sample_with(ms, &points, &sets)
        };
        if let Some(line) = line {
            self.send(line);
        }
    }

    /// Hands a minute line to the writer; a full queue counts it dropped.
    fn send(&self, line: MinuteLine) {
        let Some(tx) = &self.tx else {
            return;
        };
        if let Err(TrySendError::Full(_)) = tx.try_send(line) {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// `/api/status` `lufs.history`.
    pub fn status(&self) -> LufsHistoryStatus {
        LufsHistoryStatus {
            points: self.recorder().points(),
            dropped: self.dropped.load(Ordering::Relaxed),
        }
    }

    /// `GET /api/lufs/history`: the point's readings from `from` to `to`
    /// (UTC ms), bucketed. Reads files: call it off the async runtime.
    pub fn history(
        &self,
        instance: &str,
        target: &str,
        from: i64,
        to: i64,
    ) -> Result<HistorySeries, WindowError> {
        let (start, n) = window(from, to)?;
        // `window` checked that the end fits.
        let end = end_of(start, n);
        let point: Point = (instance.to_string(), target.to_string());
        let covers = self.recorder().covers_from();
        let mut slots = vec![HOLE; n];
        let mut faders = vec![HOLE; n];
        let mut set = SetSlots::holes(n);
        let files_end = files_until(covers, end);
        if let Some(dir) = &self.dir {
            let window = Window {
                slots: &mut slots,
                faders: &mut faders,
                set: &mut set,
            };
            read_window(dir, &point, (start, files_end), window);
        }
        if let Some(covers) = covers {
            let recorder = self.recorder();
            for (i, (slot, fader)) in slots.iter_mut().zip(faders.iter_mut()).enumerate() {
                let t = start + i as i64 * 1000;
                if t >= covers {
                    *slot = recorder.at(&point, t);
                    *fader = recorder.fader_at(&point, t);
                    (set.plays[i], set.songs[i]) = recorder.set_at(&point.0, t);
                }
            }
            // The hour's names (the newest) only for a window that reaches it.
            if end > covers {
                set.names.extend(recorder.set_names(&point.0));
            }
        }
        // A set never known in the window sends no transport or song at
        // all (the page reads none as unknown), not a null per bucket.
        if !set.known() {
            set = SetSlots::default();
        }
        Ok(bucket_with(start, &slots, &faders, &set))
    }

    /// The points' seconds from `from` to `to` (UTC ms), none of them
    /// bucketed (#320, a song's loudness): the day files are read once for
    /// all of them. Call it off the async runtime.
    pub fn seconds(
        &self,
        points: &[Point],
        from: i64,
        to: i64,
    ) -> Result<Vec<Seconds>, WindowError> {
        let (start, n) = window(from, to)?;
        let mut all = vec![
            Seconds {
                readings: vec![HOLE; n],
                faders: vec![HOLE; n],
            };
            points.len()
        ];
        let covers = self.recorder().covers_from();
        if let Some(dir) = &self.dir {
            let files = (start, files_until(covers, end_of(start, n)));
            each_minute(dir, files, |line| {
                for (point, seconds) in points.iter().zip(&mut all) {
                    seconds.take(&line, point, files);
                }
            });
        }
        if let Some(covers) = covers {
            let recorder = self.recorder();
            for (point, seconds) in points.iter().zip(&mut all) {
                seconds.take_newest(&recorder, point, start, covers);
            }
        }
        Ok(all)
    }

    /// `GET /api/lufs/days`: which of the newest [`LISTED_DAYS`] days hold
    /// the point, newest first; the minute not written yet counts for its
    /// day.
    pub fn days(&self, instance: &str, target: &str) -> Vec<HistoryDay> {
        let mut days: Vec<(UtcDate, HistoryDay)> = Vec::new();
        if let Some(dir) = &self.dir {
            let mut files = day_files_in(dir);
            files.sort_by_key(|(date, _)| std::cmp::Reverse(*date));
            for (date, path) in files.into_iter().take(LISTED_DAYS) {
                if let Some(day) = day_of(&path, instance, target) {
                    days.push((date, day));
                }
            }
        }
        let current = self.recorder().current();
        if let Some((m, span)) = current.and_then(|line| {
            let slots = line.slots(instance, target)?;
            Some((line.m, span_of(line.m, &slots)?))
        }) {
            add_span(&mut days, day_files::date_of(m), span);
        }
        days.sort_by_key(|(date, _)| std::cmp::Reverse(*date));
        days.into_iter().map(|(_, day)| day).collect()
    }
}

/// A point's readings and faders, a slot a second (`HOLE`: not known).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seconds {
    pub readings: Vec<i16>,
    pub faders: Vec<i16>,
}

impl Seconds {
    /// A minute of a day file, its seconds from `start` to `end`.
    fn take(&mut self, line: &MinuteLine, point: &Point, (start, end): (i64, i64)) {
        if let Some(values) = line.slots(&point.0, &point.1) {
            place(line.m, &values, start, end, &mut self.readings);
        }
        if let Some(values) = line.fader_slots(&point.0, &point.1) {
            place(line.m, &values, start, end, &mut self.faders);
        }
    }

    /// The hour in RAM, which answers from `covers` on.
    fn take_newest(&mut self, recorder: &Recorder, point: &Point, start: i64, covers: i64) {
        let slots = self.readings.iter_mut().zip(&mut self.faders);
        for (i, (reading, fader)) in slots.enumerate() {
            let t = start + i as i64 * 1000;
            if t >= covers {
                *reading = recorder.at(point, t);
                *fader = recorder.fader_at(point, t);
            }
        }
    }
}

/// Where the day files stop answering a window ending at `end`: the first
/// second the hour in RAM answers for, or the end when RAM holds nothing.
pub fn files_until(covers: Option<i64>, end: i64) -> i64 {
    covers.map_or(end, |c| c.min(end))
}

/// A day widened by the span `(first, last)` (the span alone when none).
pub fn widen(day: Option<HistoryDay>, span: (i64, i64)) -> HistoryDay {
    match day {
        Some(day) => HistoryDay {
            first_ms: day.first_ms.min(span.0),
            last_ms: day.last_ms.max(span.1),
        },
        None => HistoryDay {
            first_ms: span.0,
            last_ms: span.1,
        },
    }
}

/// Adds the span `(first, last)` to `date`'s day (a new day when none).
pub fn add_span(days: &mut Vec<(UtcDate, HistoryDay)>, date: UtcDate, span: (i64, i64)) {
    match days.iter_mut().find(|(d, _)| *d == date) {
        Some((_, day)) => *day = widen(Some(*day), span),
        None => days.push((date, widen(None, span))),
    }
}

/// The day files of `dir` with their dates (none when it cannot be read).
fn day_files_in(dir: &Path) -> Vec<(UtcDate, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            day_files::date_of_file(STEM, &name).map(|date| (date, entry.path()))
        })
        .collect()
}

/// Hands each minute line of a day file to `each`, one at a time (none
/// when it cannot be opened; a read error ends the file). A line that is
/// no UTF-8 or does not parse (a torn write) is skipped, never the rest of
/// the file, and the file's skipped lines are noted once (#219); gives
/// how many were skipped.
fn each_line(path: &Path, mut each: impl FnMut(MinuteLine)) -> usize {
    let Ok(file) = std::fs::File::open(path) else {
        return 0;
    };
    let mut bad = 0;
    for bytes in BufReader::new(file).split(b'\n').map_while(Result::ok) {
        match std::str::from_utf8(&bytes).ok().and_then(MinuteLine::parse) {
            Some(line) => each(line),
            None => bad += 1,
        }
    }
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
    if let Some(note) = bad_lines_note(name.as_deref().unwrap_or_default(), bad) {
        tracing::warn!("{note}");
    }
    bad
}

/// The hub log's note on the lines of a day file `file` that were skipped
/// (none when none was).
pub fn bad_lines_note(file: &str, bad: usize) -> Option<String> {
    let lines = if bad == 1 { "line" } else { "lines" };
    (bad > 0).then(|| format!("LUFS history: skipped {bad} unreadable {lines} in {file}"))
}

/// The point's day in a day file: its first and last second heard.
fn day_of(path: &Path, instance: &str, target: &str) -> Option<HistoryDay> {
    let mut day = None;
    each_line(path, |line| {
        if let Some(span) = line
            .slots(instance, target)
            .and_then(|slots| span_of(line.m, &slots))
        {
            day = Some(widen(day, span));
        }
    });
    day
}

/// A window's seconds being filled: the point's readings and faders, its
/// Live set's transport and song (#255).
struct Window<'a> {
    slots: &'a mut [i16],
    faders: &'a mut [i16],
    set: &'a mut SetSlots,
}

/// Fills the window's slots (one a second from `start`) from the day files
/// of `dir` for the seconds before `end`; a minute without the fader or the
/// set (an older hub's line) leaves those slots holes; a later minute's
/// song names win.
fn read_window(dir: &Path, point: &Point, (start, end): (i64, i64), window: Window<'_>) {
    let Window { slots, faders, set } = window;
    each_minute(dir, (start, end), |line| {
        if let Some(values) = line.slots(&point.0, &point.1) {
            place(line.m, &values, start, end, slots);
        }
        if let Some(values) = line.fader_slots(&point.0, &point.1) {
            place(line.m, &values, start, end, faders);
        }
        if let Some((plays, songs, names)) = line.set_slots(&point.0) {
            place(line.m, &plays, start, end, &mut set.plays);
            place(line.m, &songs, start, end, &mut set.songs);
            set.names
                .extend(names.iter().map(|(n, name)| (*n, name.clone())));
        }
    });
}

/// Where a window of `n` seconds from `start` ends.
pub fn end_of(start: i64, n: usize) -> i64 {
    start + n as i64 * 1000
}

/// Whether the minute at `m` has a second from `start` to `end`: the others
/// need no decoding.
pub fn touches(m: i64, (start, end): (i64, i64)) -> bool {
    m + MINUTE_MS > start && m < end
}

/// Hands each minute of the day files of `dir` that has a second from
/// `start` to `end` to `each`.
fn each_minute(dir: &Path, (start, end): (i64, i64), mut each: impl FnMut(MinuteLine)) {
    if end <= start {
        return;
    }
    let first = day_files::date_of(start);
    let last = day_files::date_of(end);
    let days = day_files::days_between(first, last);
    for k in 0..=days {
        let Some(date) = first.checked_add(time::Duration::days(k)) else {
            continue;
        };
        let path = dir.join(day_files::file_name(STEM, date));
        each_line(&path, |line| {
            if touches(line.m, (start, end)) {
                each(line);
            }
        });
    }
}

/// Puts a minute's values starting at `m` into `slots` (one a second from
/// `start`), the seconds from `start` to `end` only.
pub fn place(m: i64, values: &[i16], start: i64, end: i64, slots: &mut [i16]) {
    for (i, value) in values.iter().enumerate() {
        let t = m + i as i64 * 1000;
        if t < start || t >= end {
            continue;
        }
        if let Some(slot) = slots.get_mut(((t - start) / 1000) as usize) {
            *slot = *value;
        }
    }
}

/// The `lufs_history` record of a minute line's write: one when the line
/// took its day file past the cap (warn class), none otherwise.
pub fn cap_record(appended: Appended, date: UtcDate, cap: u64) -> Option<Value> {
    (appended == Appended::CapReached).then(|| {
        json!({
            "what": "cap",
            "date": day_files::ymd(date),
            "cap_bytes": cap,
        })
    })
}

/// The writer: the history's day files.
struct LufsWriter {
    files: DayFiles,
    events: EventLog,
}

impl LufsWriter {
    fn new(dir: PathBuf, limits: Limits, events: EventLog) -> Self {
        Self {
            files: DayFiles::new(dir, STEM, "LUFS history", limits),
            events,
        }
    }
}

impl Sink<MinuteLine> for LufsWriter {
    fn take(&mut self, line: MinuteLine) {
        let text = format!("{}\n", line.text());
        let appended = self.files.append(line.m, &text, None, false);
        let date = day_files::date_of(line.m);
        if let Some(record) = cap_record(appended, date, self.files.limits().day_cap) {
            tracing::warn!(date = %date, "LUFS history: the day file reached its cap; nothing more is kept that day");
            self.events.record("lufs_history", record);
        }
    }

    fn flush(&mut self) {
        self.files.flush();
    }

    fn sweep(&mut self, today: UtcDate) {
        self.files.sweep(today);
    }
}

#[cfg(test)]
#[path = "lufs_history/tests.rs"]
mod tests;
