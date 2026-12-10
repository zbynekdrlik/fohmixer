//! The per-control UI usage log (#291, the fleet rule of airuleset#1450):
//! every control a page uses, kept 400 days, and its summary.
//!
//! - `POST /api/ui-usage` (`routes/usage.rs`) hands a page's batch here:
//!   [`lines_of`] keeps at most [`MAX_USES`] uses, each field cleaned and
//!   cut as a client report's (`client_report::clean`), stamped with the
//!   hub's clock minus the use's age ([`stamp`]), so a page's clock never
//!   matters.
//! - `<data>/usage/usage-YYYY-MM-DD.jsonl` (the UTC date of each use: a
//!   day is a UTC day everywhere here, the files', the window's and the
//!   summary's `days`; decided on #291 to keep the day files' machinery,
//!   whose files are UTC, so a use between midnight Bratislava time and
//!   midnight UTC counts on the previous day), one
//!   [`UsageLine`] each, written by a thread of its own through the event
//!   log's machinery (`day_files.rs`): [`KEEP_DAYS`] days kept, a day file
//!   capped at [`DAY_CAP`] (past it nothing more that day, one warn line).
//!   Producers never wait: a full queue counts the use as dropped (the
//!   summary's `dropped`).
//! - `GET /api/ui-usage/summary` (`routes/usage.rs`) reads the day files of
//!   its window line by line ([`UsageLog::summary`], never a whole file in
//!   memory) into a [`Tally`]: per control its count, distinct days, first
//!   and last use, uses while the band Live set played and per action.
//!   Automation's uses (`navigator.webdriver`: Playwright) are kept marked
//!   (`auto`) and counted only when asked.
//! - Only a logged-in page sends (`POST /api/ui-usage` takes any login's
//!   token: the login page's uses wait in the page until it has one), and
//!   a peer may send [`USES_MAX`] uses per [`USES_WINDOW`] (the shared
//!   `peer_budget::PeerBudget`, counted in uses; a batch with no use costs
//!   one): a looping page cannot fill the files; what passes it is counted
//!   (`over_budget`), and only a batch within the budget has its report of
//!   the page's losses counted.
//! - A page reports with each batch the sends that failed and the uses it
//!   dropped since its last batch the hub took ([`UsageLog::reported`]):
//!   the summary's `page_failed` and `page_dropped`, since the hub started.
//! - A summary holds at most [`MAX_CONTROLS`] controls; the uses of any
//!   more are counted in its `overflow`.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use fohmixer_proto::usage::{
    Action, ControlUsage, FIELD_MAX_CHARS, MAX_AGE_MS, MAX_DAYS, MAX_USES, REPORT_MAX, UsageBatch,
    UsageSummary, Use,
};
use serde::{Deserialize, Serialize};

use crate::client_report::clean;
use crate::day_files::{self, Appended, DayFiles, Limits, Sink, UtcDate};
use crate::peer_budget::{Grant, PeerBudget};

/// The day files' folder in the data folder, and their stem.
pub const FOLDER: &str = "usage";
pub const STEM: &str = "usage";
/// Day files older than this many days are deleted (the fleet rule's 400).
pub const KEEP_DAYS: i64 = 400;
/// A day file's size past which nothing more is written that day (a use
/// is about 120 bytes: well over 100 000 uses a day).
pub const DAY_CAP: u64 = 16 * 1024 * 1024;
/// Uses waiting for the writer before new ones are dropped.
pub const QUEUE: usize = 4096;
/// The usage log's limits.
pub const LIMITS: Limits = Limits {
    keep_days: KEEP_DAYS,
    day_cap: DAY_CAP,
};
/// The window of a peer's budget of uses.
pub const USES_WINDOW: Duration = Duration::from_secs(60);
/// The uses a peer may send per [`USES_WINDOW`] (ten a second on average,
/// a tablet's tab and its Home Screen app behind one address included).
pub const USES_MAX: u32 = 600;
/// The most controls (distinct page, control and label) a summary counts.
pub const MAX_CONTROLS: usize = 10_000;
/// A day in ms.
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// One use as the day files keep it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageLine {
    /// When (hub UTC ms).
    pub ts: i64,
    pub page: String,
    pub control: String,
    pub label: Option<String>,
    pub action: Action,
    /// The band Live set played (as the page knew it).
    pub live: Option<bool>,
    /// The page ran under automation.
    pub auto: bool,
}

impl UsageLine {
    /// Its line in a day file (no `\n`).
    pub fn text(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// A day file's line; none when it does not read.
    pub fn parse(text: &str) -> Option<Self> {
        serde_json::from_str(text).ok()
    }
}

/// When a use `age_ms` old at `now_ms` happened: its age taken as 0 to
/// [`MAX_AGE_MS`] (a negative or not finite one as 0).
pub fn stamp(now_ms: i64, age_ms: f64) -> i64 {
    let age = if age_ms.is_finite() {
        age_ms.clamp(0.0, MAX_AGE_MS as f64) as i64
    } else {
        0
    };
    now_ms - age
}

/// A field fit for the files: cleaned and cut to [`FIELD_MAX_CHARS`].
fn field(value: &str) -> String {
    clean(value.trim(), FIELD_MAX_CHARS)
}

/// The line of a use at `now_ms`; none without a page or a control id.
pub fn line_of(used: Use, automation: bool, now_ms: i64) -> Option<UsageLine> {
    let page = field(&used.page);
    let control = field(&used.control);
    if page.is_empty() || control.is_empty() {
        return None;
    }
    let label = used
        .label
        .map(|label| field(&label))
        .filter(|label| !label.is_empty());
    Some(UsageLine {
        ts: stamp(now_ms, used.age_ms),
        page,
        control,
        label,
        action: used.action,
        live: used.live,
        auto: automation,
    })
}

/// The lines of a batch at `now_ms`: its first [`MAX_USES`] uses, each one
/// [`line_of`] keeps.
pub fn lines_of(batch: UsageBatch, now_ms: i64) -> Vec<UsageLine> {
    let automation = batch.automation;
    batch
        .uses
        .into_iter()
        .take(MAX_USES)
        .filter_map(|used| line_of(used, automation, now_ms))
        .collect()
}

/// The days a summary asks for: none is every kept day ([`MAX_DAYS`]),
/// else 1 to [`MAX_DAYS`]; anything else is refused.
pub fn days_of(asked: Option<u32>) -> Option<u32> {
    match asked {
        None => Some(MAX_DAYS),
        Some(days) if (1..=MAX_DAYS).contains(&days) => Some(days),
        Some(_) => None,
    }
}

/// Whether a summary counts automation's uses: `automation=1` or `true`.
pub fn wants_automation(asked: Option<&str>) -> bool {
    matches!(asked, Some("1" | "true"))
}

/// The window of `days` days ending at `now_ms`: from the start (UTC
/// midnight) of the first UTC day (today counts as one) to `now_ms`.
pub fn window(days: u32, now_ms: i64) -> (i64, i64) {
    let today = now_ms.div_euclid(DAY_MS) * DAY_MS;
    (today - (i64::from(days) - 1) * DAY_MS, now_ms)
}

/// What a control's uses add up to.
#[derive(Debug)]
struct Acc {
    count: u64,
    days: BTreeSet<UtcDate>,
    first: i64,
    last: i64,
    live: u64,
    actions: BTreeMap<String, u64>,
}

/// A summary being added up: per (page, control, label).
#[derive(Debug, Default)]
pub struct Tally {
    from: i64,
    to: i64,
    automation: bool,
    controls: BTreeMap<(String, String, Option<String>), Acc>,
    overflow: u64,
}

impl Tally {
    /// A tally of the uses from `from` to `to` (hub UTC ms, both
    /// included), automation's too when `automation`.
    pub fn new(from: i64, to: i64, automation: bool) -> Self {
        Self {
            from,
            to,
            automation,
            controls: BTreeMap::new(),
            overflow: 0,
        }
    }

    /// Counts `line` when it lies in the window and is not automation's
    /// (unless asked); a use of a control past [`MAX_CONTROLS`] counts in
    /// [`Tally::overflow`] only.
    pub fn add(&mut self, line: &UsageLine) {
        if line.ts < self.from || line.ts > self.to || (line.auto && !self.automation) {
            return;
        }
        let key = (line.page.clone(), line.control.clone(), line.label.clone());
        if self.controls.len() >= MAX_CONTROLS && !self.controls.contains_key(&key) {
            self.overflow += 1;
            return;
        }
        let acc = self.controls.entry(key).or_insert_with(|| Acc {
            count: 0,
            days: BTreeSet::new(),
            first: line.ts,
            last: line.ts,
            live: 0,
            actions: BTreeMap::new(),
        });
        acc.count += 1;
        acc.days.insert(day_files::date_of(line.ts));
        acc.first = acc.first.min(line.ts);
        acc.last = acc.last.max(line.ts);
        if line.live == Some(true) {
            acc.live += 1;
        }
        *acc.actions
            .entry(line.action.name().to_string())
            .or_insert(0) += 1;
    }

    /// The uses not counted: their control came past [`MAX_CONTROLS`].
    pub fn overflow(&self) -> u64 {
        self.overflow
    }

    /// Every control counted, the most used first (then by page, control
    /// and label).
    pub fn controls(self) -> Vec<ControlUsage> {
        let mut controls: Vec<ControlUsage> = self
            .controls
            .into_iter()
            .map(|((page, control, label), acc)| ControlUsage {
                page,
                control,
                label,
                count: acc.count,
                days: acc.days.len() as u32,
                first_ms: acc.first,
                last_ms: acc.last,
                live: acc.live,
                actions: acc.actions,
            })
            .collect();
        // Stable: equal counts keep the map's key order.
        controls.sort_by_key(|c| std::cmp::Reverse(c.count));
        controls
    }
}

/// The hub log's note on a day file reaching its cap (none otherwise).
pub fn cap_note(appended: Appended, date: UtcDate) -> Option<String> {
    (appended == Appended::CapReached).then(|| {
        format!(
            "UI usage: the day file of {} reached its cap; nothing more is kept that day",
            day_files::ymd(date)
        )
    })
}

/// The hub log's note when a full queue first drops a use (none for a
/// later drop: the summary counts them).
pub fn drop_note(dropped_before: u64) -> Option<&'static str> {
    (dropped_before == 0).then_some("UI usage: the writer's queue is full; uses are dropped")
}

/// The hub log's note when a peer's uses first pass its budget in a
/// window (none for a later refusal in it: the summary counts them).
pub fn over_note(grant: Grant) -> Option<&'static str> {
    grant
        .first_over
        .then_some("UI usage: a peer's uses are over its budget; refused until its window ends")
}

/// A batch's report of the page's own losses, each cut to [`REPORT_MAX`].
pub fn report_of(batch: &UsageBatch) -> (u64, u64) {
    (batch.failed.min(REPORT_MAX), batch.dropped.min(REPORT_MAX))
}

/// The hub log's note on a page's losses (none when it lost nothing).
pub fn report_note(failed: u64, dropped: u64) -> Option<String> {
    (failed > 0 || dropped > 0).then(|| {
        format!("UI usage: a page reports {failed} failed sends and {dropped} dropped uses")
    })
}

/// What the hub counted since it started, besides the files.
#[derive(Debug, Default)]
struct Counts {
    /// Uses its full queue could not hand the writer.
    dropped: AtomicU64,
    /// Uses refused over a peer's budget.
    over_budget: AtomicU64,
    /// The pages' reports: failed sends, dropped uses.
    page_failed: AtomicU64,
    page_dropped: AtomicU64,
    /// Batches whose body did not read.
    unreadable: AtomicU64,
}

/// A fresh budget of [`USES_MAX`] uses per [`USES_WINDOW`] for each peer.
fn uses_budget() -> Arc<Mutex<PeerBudget>> {
    Arc::new(Mutex::new(PeerBudget::new(USES_MAX, USES_WINDOW)))
}

/// The usage log: cheap to clone, one per hub.
#[derive(Debug, Clone)]
pub struct UsageLog {
    tx: Option<SyncSender<UsageLine>>,
    counts: Arc<Counts>,
    /// The day files' folder; none: nothing is kept.
    dir: Option<PathBuf>,
    budget: Arc<Mutex<PeerBudget>>,
}

impl Default for UsageLog {
    fn default() -> Self {
        Self::off()
    }
}

impl UsageLog {
    /// A log that keeps nothing.
    pub fn off() -> Self {
        Self {
            tx: None,
            counts: Arc::default(),
            dir: None,
            budget: uses_budget(),
        }
    }

    /// The log of the data folder `data`, its writer a thread of its own
    /// that ends when the last handle is dropped.
    pub fn start(data: &Path) -> std::io::Result<Self> {
        Self::start_with(data.join(FOLDER), LIMITS).map(|(log, _)| log)
    }

    /// [`UsageLog::start`] in `dir` with other limits; the writer thread's
    /// handle.
    pub fn start_with(
        dir: PathBuf,
        limits: Limits,
    ) -> std::io::Result<(Self, std::thread::JoinHandle<()>)> {
        let (log, rx) = Self::channel(Some(dir.clone()), QUEUE);
        let writer = std::thread::Builder::new()
            .name("ui-usage".into())
            .spawn(move || day_files::run(UsageWriter::new(dir, limits), &rx))?;
        Ok((log, writer))
    }

    /// A log reading `dir` whose lines go to the returned receiver, at most
    /// `capacity` waiting.
    pub fn channel(dir: Option<PathBuf>, capacity: usize) -> (Self, Receiver<UsageLine>) {
        let (tx, rx) = sync_channel(capacity);
        let log = Self {
            tx: Some(tx),
            counts: Arc::default(),
            dir,
            budget: uses_budget(),
        };
        (log, rx)
    }

    /// The `lines` of a batch of peer `key` at `now` within the peer's
    /// budget (the first ones; a batch with no line costs one use), the
    /// rest refused and counted; the batch's `report` of the page's losses
    /// is counted only when the budget took the batch.
    pub fn admit(
        &self,
        key: IpAddr,
        now: Instant,
        mut lines: Vec<UsageLine>,
        report: (u64, u64),
    ) -> Vec<UsageLine> {
        let grant = {
            let mut budget = self.budget.lock().unwrap_or_else(PoisonError::into_inner);
            budget.admit(key, now, lines.len().max(1))
        };
        let refused = lines.len().saturating_sub(grant.kept);
        self.counts
            .over_budget
            .fetch_add(refused as u64, Ordering::Relaxed);
        if let Some(note) = over_note(grant) {
            tracing::warn!(peer = %key, refused, "{note}");
        }
        if grant.kept > 0 {
            self.reported(report);
        }
        lines.truncate(grant.kept);
        lines
    }

    /// Counts a page's report of its own losses (failed sends, dropped
    /// uses; [`report_of`]).
    fn reported(&self, (failed, dropped): (u64, u64)) {
        self.counts.page_failed.fetch_add(failed, Ordering::Relaxed);
        self.counts
            .page_dropped
            .fetch_add(dropped, Ordering::Relaxed);
        if let Some(note) = report_note(failed, dropped) {
            tracing::warn!("{note}");
        }
    }

    /// Counts a batch whose body did not read (over 64 KiB, not JSON).
    pub fn unreadable(&self) {
        self.counts.unreadable.fetch_add(1, Ordering::Relaxed);
    }

    /// Hands `lines` to the writer; a full queue counts each line it
    /// cannot take as dropped. Never waits.
    pub fn record(&self, lines: Vec<UsageLine>) {
        let Some(tx) = &self.tx else {
            return;
        };
        for line in lines {
            if let Err(TrySendError::Full(_)) = tx.try_send(line) {
                let before = self.counts.dropped.fetch_add(1, Ordering::Relaxed);
                if let Some(note) = drop_note(before) {
                    tracing::warn!("{note}");
                }
            }
        }
    }

    /// The uses dropped since the start.
    pub fn dropped(&self) -> u64 {
        self.counts.dropped.load(Ordering::Relaxed)
    }

    /// The summary of the last `days` days at `now_ms`. Reads files: call
    /// it off the async runtime.
    pub fn summary(&self, days: u32, automation: bool, now_ms: i64) -> UsageSummary {
        let (from, to) = window(days, now_ms);
        let mut tally = Tally::new(from, to, automation);
        let mut skipped = 0;
        if let Some(dir) = &self.dir {
            let first = day_files::date_of(from);
            for k in 0..i64::from(days) {
                let Some(date) = first.checked_add(time::Duration::days(k)) else {
                    continue;
                };
                let path = dir.join(day_files::file_name(STEM, date));
                skipped += each_line(&path, |line| tally.add(&line));
            }
        }
        let overflow = tally.overflow();
        UsageSummary {
            from_ms: from,
            to_ms: to,
            days,
            automation,
            controls: tally.controls(),
            dropped: self.dropped(),
            skipped_lines: skipped,
            overflow,
            over_budget: self.counts.over_budget.load(Ordering::Relaxed),
            page_failed: self.counts.page_failed.load(Ordering::Relaxed),
            page_dropped: self.counts.page_dropped.load(Ordering::Relaxed),
            unreadable: self.counts.unreadable.load(Ordering::Relaxed),
        }
    }
}

/// Hands each line of a day file to `each`, one at a time (none when it
/// cannot be opened; a read error ends the file); a line that is no UTF-8
/// or does not read (a torn write) is skipped and counted.
fn each_line(path: &Path, mut each: impl FnMut(UsageLine)) -> u64 {
    let Ok(file) = std::fs::File::open(path) else {
        return 0;
    };
    let mut bad = 0;
    for bytes in BufReader::new(file).split(b'\n').map_while(Result::ok) {
        match std::str::from_utf8(&bytes).ok().and_then(UsageLine::parse) {
            Some(line) => each(line),
            None => bad += 1,
        }
    }
    bad
}

/// The writer: the usage log's day files.
struct UsageWriter {
    files: DayFiles,
}

impl UsageWriter {
    fn new(dir: PathBuf, limits: Limits) -> Self {
        Self {
            files: DayFiles::new(dir, STEM, "UI usage", limits),
        }
    }
}

impl Sink<UsageLine> for UsageWriter {
    fn take(&mut self, line: UsageLine) {
        let text = format!("{}\n", line.text());
        let appended = self.files.append(line.ts, &text, None, false);
        if let Some(note) = cap_note(appended, day_files::date_of(line.ts)) {
            tracing::warn!("{note}");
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
#[path = "usage/tests.rs"]
mod tests;
