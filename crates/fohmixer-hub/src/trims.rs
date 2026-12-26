//! What the hub keeps of the mics' input trims (#319), in `<data>/trim/`:
//!
//! - `trim-YYYY-MM-DD.jsonl` (the UTC day): one `trim::KeptLine` a line, a
//!   mic's day and each change of a trim. **Never deleted**: the long
//!   history behind the second-by-second files' 14 days. A mic's line is
//!   put in anew while its day runs ([`merged`]), so the whole file is
//!   written again (a few kB), atomically; a line this hub does not know
//!   stays as it is.
//! - `today.json`: the running day's counts (`rules/lufs/verdict.rs`
//!   `Judge`), so a restarted hub goes on with the day.
//! - `known.json`: each trim's value as last known
//!   (`rules/lufs/known.rs`), so a set opened again with an older one shows.
//!
//! One thread writes, in the order asked; the router never waits. A full
//! queue or a failed write is a warn line. A read of the days waits for the
//! writes asked before it, so a page that was just told of a change finds
//! it there.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::time::Duration;

use fohmixer_proto::trim::{KeptLine, MicLine, TrimChange, TrimDays};
use serde::de::DeserializeOwned;

use crate::day_files::{self, UtcDate};
use crate::rules::lufs::known::KnownTrims;
use crate::rules::lufs::verdict::Judge;
use crate::secrets::stored;

pub mod day;

/// The folder in the data folder, and the day files' stem.
pub const FOLDER: &str = "trim";
pub const STEM: &str = "trim";
pub const TODAY: &str = "today.json";
pub const KNOWN: &str = "known.json";
/// Writes waiting for the thread.
const QUEUE: usize = 256;
/// How long a read waits for the writes before it: a few small files take
/// milliseconds; past this it reads what is there.
const WRITTEN_WAIT: Duration = Duration::from_secs(5);

/// One write.
#[derive(Debug)]
pub enum Job {
    /// The mics' lines of a day.
    Lines { day: UtcDate, lines: Vec<MicLine> },
    /// A change, into the file of its day.
    Change(TrimChange),
    /// A file of the folder, whole.
    File { name: &'static str, text: String },
    /// No write: says when every one before it is done.
    Done(SyncSender<()>),
}

/// The store's handle: cheap to clone; the thread ends with the last one.
#[derive(Debug, Clone, Default)]
pub struct TrimStore {
    dir: Option<PathBuf>,
    tx: Option<SyncSender<Job>>,
}

impl TrimStore {
    /// The store of the data folder `data` and its writer thread.
    pub fn start(data: &Path) -> std::io::Result<Self> {
        let (store, rx) = Self::channel(data);
        let dir = data.join(FOLDER);
        std::thread::Builder::new()
            .name("trim-store".into())
            .spawn(move || run(&dir, &rx))?;
        Ok(store)
    }

    /// A store whose writes go to the returned receiver.
    pub fn channel(data: &Path) -> (Self, Receiver<Job>) {
        let (tx, rx) = sync_channel(QUEUE);
        let store = Self {
            dir: Some(data.join(FOLDER)),
            tx: Some(tx),
        };
        (store, rx)
    }

    /// Hands a write to the thread.
    pub fn write(&self, job: Job) {
        if let Some(tx) = &self.tx
            && let Err(error) = tx.try_send(job)
        {
            tracing::warn!(error = %error, "input trims: a write is lost");
        }
    }

    /// The running day's counts as last kept.
    pub fn today(&self) -> Judge {
        self.read(TODAY)
    }

    /// The trims' values as last known.
    pub fn known(&self) -> KnownTrims {
        self.read(KNOWN)
    }

    /// A file of the folder; the default when there is none, and with a
    /// warn line when it does not read.
    fn read<T: DeserializeOwned + Default>(&self, name: &str) -> T {
        let Some(dir) = &self.dir else {
            return T::default();
        };
        let text = match stored(&dir.join(name)) {
            Ok(Some(text)) => text,
            Ok(None) => return T::default(),
            Err(error) => {
                tracing::warn!(file = name, error = %error, "input trims: a file cannot be read");
                return T::default();
            }
        };
        serde_json::from_slice(&text).unwrap_or_else(|error| {
            tracing::warn!(file = name, error = %error, "input trims: a file does not parse, begun anew");
            T::default()
        })
    }

    /// Waits until every write handed over before is done.
    fn written(&self) {
        let (done, wait) = sync_channel(1);
        if let Some(tx) = &self.tx
            && tx.send(Job::Done(done)).is_ok()
            && wait.recv_timeout(WRITTEN_WAIT).is_err()
        {
            tracing::warn!("input trims: read before the last writes");
        }
    }

    /// `GET /api/trim/days`: the newest `days` days with a mic's line, and
    /// the changes since. Waits and reads files: call it off the async
    /// runtime.
    pub fn days(&self, days: usize) -> TrimDays {
        self.written();
        self.dir
            .as_deref()
            .map_or_else(TrimDays::default, |dir| read_days(dir, days))
    }

    /// The mics' lines of one day, none for a day without any (#320). Waits
    /// and reads a file: call it off the async runtime.
    pub fn of_day(&self, day: UtcDate) -> Vec<MicLine> {
        self.written();
        let path = self.dir.as_deref().map(|dir| day_path(dir, day));
        path.filter(|path| path.exists())
            .map(|path| lines_in(&path))
            .unwrap_or_default()
            .into_iter()
            .filter_map(|line| match line {
                KeptLine::Mic(line) => Some(line),
                KeptLine::Change(_) => None,
            })
            .collect()
    }
}

/// The day's file in `dir`.
pub fn day_path(dir: &Path, day: UtcDate) -> PathBuf {
    dir.join(day_files::file_name(STEM, day))
}

/// The lines of a day file that parse.
pub fn kept_lines(text: &str) -> Vec<KeptLine> {
    text.lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

/// A line as the files hold it.
fn text_of(line: &KeptLine) -> String {
    serde_json::to_string(line).expect("a kept line serializes")
}

/// A day file's text with `lines` put in: a mic's line takes the place of
/// its older one, everything else stays.
pub fn merged(text: &str, lines: Vec<KeptLine>) -> String {
    let newer = |old: &MicLine| {
        lines.iter().any(|line| {
            matches!(line, KeptLine::Mic(new)
                if new.instance == old.instance && new.label == old.label)
        })
    };
    let mut out: Vec<String> = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .filter(|line| match serde_json::from_str(line) {
            Ok(KeptLine::Mic(old)) => !newer(&old),
            _ => true,
        })
        .map(str::to_string)
        .collect();
    out.extend(lines.iter().map(text_of));
    out.iter().map(|line| format!("{line}\n")).collect()
}

/// Puts `lines` into the day's file in `dir`.
pub fn put(dir: &Path, day: UtcDate, lines: Vec<KeptLine>) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let path = day_path(dir, day);
    let text = kept_text(&path)?;
    crate::atomic_write(&path, &merged(&text, lines))
}

/// A day's file as it is kept, empty before there is one; one that cannot be
/// read is an error, so nobody writes over it.
fn kept_text(path: &Path) -> std::io::Result<String> {
    String::from_utf8(stored(path)?.unwrap_or_default())
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))
}

fn carry_out(dir: &Path, job: Job) -> std::io::Result<()> {
    match job {
        Job::Lines { day, lines } => put(dir, day, lines.into_iter().map(KeptLine::Mic).collect()),
        Job::Change(change) => put(
            dir,
            day_files::date_of(change.ms),
            vec![KeptLine::Change(change)],
        ),
        Job::File { name, text } => {
            std::fs::create_dir_all(dir)?;
            crate::atomic_write(&dir.join(name), &text)
        }
        Job::Done(done) => {
            let _ = done.send(());
            Ok(())
        }
    }
}

/// The writer thread: every write in its order until no handle is left.
fn run(dir: &Path, rx: &Receiver<Job>) {
    for job in rx {
        if let Err(error) = carry_out(dir, job) {
            tracing::warn!(dir = %dir.display(), error = %error, "input trims: cannot write");
        }
    }
}

/// The day files of `dir`, newest first.
fn day_files_in(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<(UtcDate, PathBuf)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            Some((day_files::date_of_file(STEM, &name)?, entry.path()))
        })
        .collect();
    files.sort_by_key(|(date, _)| std::cmp::Reverse(*date));
    files.into_iter().map(|(_, path)| path).collect()
}

/// A day file's lines; none, with a warn line, when it cannot be read.
fn lines_in(path: &Path) -> Vec<KeptLine> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|error| {
        tracing::warn!(file = %path.display(), error = %error, "input trims: a day cannot be read");
        String::new()
    });
    kept_lines(&text)
}

/// The newest `days` days of `dir` with a mic's line, and the changes since
/// the oldest of them.
pub fn read_days(dir: &Path, days: usize) -> TrimDays {
    let mut out = TrimDays::default();
    let mut left = days;
    for path in day_files_in(dir) {
        if left == 0 {
            break;
        }
        let before = out.lines.len();
        for line in lines_in(&path) {
            match line {
                KeptLine::Mic(line) => out.lines.push(line),
                KeptLine::Change(change) => out.changes.push(change),
            }
        }
        if out.lines.len() > before {
            left -= 1;
        }
    }
    out.changes.sort_by_key(|change| change.ms);
    out
}

#[cfg(test)]
#[path = "trims/tests.rs"]
mod tests;
