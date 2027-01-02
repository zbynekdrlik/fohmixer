//! The key `REC VOICE` (#360, the owner's yes of 2026-12-29, and of
//! 2026-12-31 for the singers): the preacher's handheld and the singers'
//! microphones recorded as they come, 96 kHz and untouched, each in a file of
//! its own, while the hall is silent.
//!
//! A helper track in a Live (`[voice]` `mics`) takes a microphone's input,
//! sends nothing, and carries a `Listen` rack that is on only while it is
//! recorded (`listen/rack.rs`). Nothing is armed and no transport is touched.
//! One task ([`run`]) does one recording after another, in this order:
//!
//! 1. It does not start while the disk is too full, nor when nobody can say
//!    whether an event of the rig's plan runs ([`plan`]). While one runs it
//!    never closes the PA: it starts only when somebody has muted the PA
//!    already (a rehearsal in the singers' ears). In such an event, when
//!    something sounds in the hall or when a person works in the sets, the
//!    tap must come twice ([`VoicePress::Start`] `sure`).
//! 2. The mutes that make the hall silent (`[voice]` `silence`) are read;
//!    those that were open are kept on the disk ([`Kept`]), then muted, and
//!    read back. Only then are the microphones listened to. The files begin
//!    together, once all came; those that did not within [`FIRST`] are left
//!    out, and the pages are told how many are heard.
//! 3. It ends at a tap, when no microphone heard a voice for [`QUIET`], after
//!    [`LONGEST`], when an event begins and the PA was open before (the plan
//!    is asked on, every [`PLAN`]), when the hub stops, when the sound of all
//!    or Live goes, and when somebody opens the hall. A tap or the hub's stop
//!    ends a start that is still under way too.
//! 4. The files are closed first, so nothing of an open hall is in them; then
//!    the kept mutes are opened again, each for itself, but for those that
//!    somebody opened meanwhile. Live is asked until it did it, also after a
//!    new start of the hub; after [`mutes::LEFT_MS`] the hall stays as it is.
//!
//! Every page is told the state (`router/voice.rs`); every step is one
//! `voice` record.

pub mod mutes;
pub mod plan;
pub mod wav;
pub mod writer;

use std::future::Future;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use anyhow::Context;
use fohmixer_proto::happening::HappeningKind;
use fohmixer_proto::lock::{LockState, LockView};
use fohmixer_proto::voice::{VoiceAnswer, VoicePhase, VoicePress, VoiceState, VoiceWhy};
use futures_util::future::{join_all, select_all};
use serde_json::json;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::config::VoiceCfg;
use crate::events::{EventLog, now_ms};
use crate::listen::rack::{Lom, Outcome};
use crate::listen::{Lease, Listen, SetNames};
use crate::router::RouterMsg;
use mutes::{Kept, Mute, Seen};
use writer::{Begin, Done, Writing};

/// The longest recording: a wav file of it is below its 4 GB.
pub const LONGEST: Duration = Duration::from_secs(4 * 3600);
/// Nobody spoke or sang for so long: somebody forgot it.
pub const QUIET: Duration = Duration::from_secs(20 * 60);
/// A microphone's rack is on and its first sound there within this, or it is
/// left out.
pub const FIRST: Duration = Duration::from_secs(5);
/// Sound that stopped, or a Live that does not answer, for so long ends it.
pub const GONE: Duration = Duration::from_secs(5);
/// How often the mutes are looked at while it records.
pub const LOOK: Duration = Duration::from_secs(1);
/// How often the plan of events is asked while it records.
pub const PLAN: Duration = Duration::from_secs(30);
/// With so much of the sound missing the pages are told (the log has every
/// millisecond).
pub const GAPS_MS: i64 = 200;
/// How often Live is asked to open the hall again.
pub const AGAIN: Duration = Duration::from_secs(2);
/// How long a file may take to be closed.
const CLOSED: Duration = Duration::from_secs(2);
/// How long the hub's stop waits for the hall.
pub const STOP_WAIT: Duration = Duration::from_secs(4);
/// The file in the data folder that keeps the mutes ([`Kept`]).
const KEPT: &str = "voice.json";

/// How it stands, for a page that comes later too.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Now {
    pub phase: VoicePhase,
    /// Since when it records.
    pub since: Option<Instant>,
    /// The microphones heard, of those that should be.
    pub mics: (u8, u8),
    pub why: Option<VoiceWhy>,
}

impl Now {
    pub fn state(&self, now: Instant) -> VoiceState {
        let recorded = self.since.map(|since| now.saturating_duration_since(since));
        VoiceState {
            phase: self.phase,
            for_ms: recorded.map_or(0, |time| u64::try_from(time.as_millis()).unwrap_or(0)),
            mics: self.mics.0,
            of: self.mics.1,
            why: self.why,
        }
    }
}

/// What it asks of the hub around it.
pub struct Rig {
    pub lom: Lom,
    pub listen: Arc<Listen>,
    pub sets: SetNames,
    /// The plan of events, asked at every start and then every
    /// `plan_every` ([`PLAN`]).
    pub plan: plan::Ask,
    pub plan_every: Duration,
    /// Who has the Ableton sets.
    pub lock: Box<dyn Fn() -> LockView + Send + Sync>,
    /// What is heard in the hall.
    pub hall: Box<dyn Fn() -> HappeningKind + Send + Sync>,
    pub events: EventLog,
    pub router: mpsc::UnboundedSender<RouterMsg>,
}

/// A page's tap, and where its answer goes.
struct Tap {
    press: VoicePress,
    answer: oneshot::Sender<VoiceAnswer>,
}

/// The way in to the task.
pub struct Voice {
    taps: mpsc::UnboundedSender<Tap>,
    stop: Mutex<Option<(oneshot::Sender<()>, JoinHandle<()>)>>,
}

impl Voice {
    /// A page's tap; none: the hub stops.
    pub async fn press(&self, press: VoicePress) -> Option<VoiceAnswer> {
        let (answer, told) = oneshot::channel();
        self.taps.send(Tap { press, answer }).ok()?;
        told.await.ok()
    }

    /// Ends what is recorded and gives the hall back, for up to
    /// [`STOP_WAIT`]; what is not given back by then is at the next start.
    pub async fn stopped(&self) {
        let task = self
            .stop
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let Some((stop, mut task)) = task else {
            return;
        };
        // A task that is over needs no word.
        let _ = stop.send(());
        if tokio::time::timeout(STOP_WAIT, &mut task).await.is_err() {
            tracing::warn!("voice: the hall was not given back within the stop's wait");
            task.abort();
        }
    }
}

/// Starts the task (inside a tokio runtime). A folder that is not there is
/// told and no more: the mixer runs without it, and what a hub before muted
/// is given back.
pub fn spawn(cfg: VoiceCfg, data: &std::path::Path, rig: Rig) -> anyhow::Result<Arc<Voice>> {
    let mutes = mutes::mutes_of(&cfg.silence).context("[voice] silence")?;
    let mended = std::fs::create_dir_all(&cfg.folder).and_then(|()| wav::mend(&cfg.folder));
    match mended {
        Ok(mended) => {
            tracing::info!(folder = %cfg.folder.display(), mics = cfg.mics.len(), mended, "voice: ready to record");
        }
        Err(error) => {
            tracing::error!(%error, folder = %cfg.folder.display(), "voice: no folder to record in");
        }
    }
    let (taps, tapped) = mpsc::unbounded_channel();
    let (stop, stopped) = oneshot::channel();
    let keeper = Keeper {
        kept: data.join(KEPT),
        cfg,
        mutes,
        rig: Arc::new(rig),
        now: Now::default(),
    };
    let input = Input {
        taps: tapped,
        stop: stopped,
        stopped: false,
    };
    let task = tokio::spawn(run(keeper, input));
    Ok(Arc::new(Voice {
        taps,
        stop: Mutex::new(Some((stop, task))),
    }))
}

/// What comes to the task.
struct Input {
    taps: mpsc::UnboundedReceiver<Tap>,
    stop: oneshot::Receiver<()>,
    stopped: bool,
}

impl Input {
    /// The next tap; none: the hub stops.
    async fn next(&mut self) -> Option<Tap> {
        if self.stopped {
            return None;
        }
        tokio::select! {
            biased;
            _ = &mut self.stop => {
                self.stopped = true;
                None
            }
            tap = self.taps.recv() => tap,
        }
    }
}

/// Why nothing began (none: a tap or the hub's stop ended it), and what was
/// muted by then.
struct Failed {
    why: Option<VoiceWhy>,
    kept: Option<Kept>,
}

impl From<VoiceWhy> for Failed {
    fn from(why: VoiceWhy) -> Self {
        Self {
            why: Some(why),
            kept: None,
        }
    }
}

/// A microphone that is recorded.
struct Mic {
    /// Its number, from 1.
    number: usize,
    lease: Lease,
    writing: Writing,
    /// Its thread ended before the recording did.
    over: bool,
}

/// A recording under way.
struct Take {
    mics: Vec<Mic>,
    kept: Kept,
    /// The PA was open: an event of the plan ends it.
    closed_pa: bool,
    since: Instant,
    /// When the next event begins, as far as the plan said.
    event: Option<Instant>,
}

/// Why it ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    Tapped,
    Quiet,
    Longest,
    Stopped,
    Broken(VoiceWhy),
}

impl End {
    fn name(self) -> &'static str {
        match self {
            End::Tapped => "tapped",
            End::Quiet => "quiet",
            End::Longest => "longest",
            End::Stopped => "hub stopped",
            End::Broken(_) => "broken",
        }
    }

    fn why(self) -> Option<VoiceWhy> {
        match self {
            End::Broken(why) => Some(why),
            End::Tapped | End::Quiet | End::Longest | End::Stopped => None,
        }
    }
}

/// Whether a recording under way goes on, looked at every [`LOOK`].
struct Watch {
    since: Instant,
    /// The next event begins.
    event: Option<Instant>,
    /// Of each microphone the matrices that had come, and when a new one
    /// last came; none: nothing is written of it any more.
    mics: Vec<(u64, Option<Instant>)>,
    /// The same of all matrices with a voice.
    voice: (u64, Instant),
    /// When Live last said that the hall is silent.
    live: Instant,
}

/// What a look at a recording found.
struct Heard {
    /// Of each microphone the matrices that came; none: nothing is written
    /// of it any more.
    mics: Vec<Option<u64>>,
    /// The matrices with a voice.
    voiced: u64,
}

impl Heard {
    fn of(mics: &[Mic]) -> Self {
        let came = |mic: &Mic| (!mic.over).then(|| mic.writing.heard());
        Self {
            mics: mics.iter().map(came).collect(),
            voiced: mics.iter().map(|mic| mic.writing.voiced()).sum(),
        }
    }
}

impl Watch {
    fn new(since: Instant, event: Option<Instant>, mics: usize) -> Self {
        Self {
            since,
            event,
            mics: vec![(0, Some(since)); mics],
            voice: (0, since),
            live: since,
        }
    }

    /// How many microphones are heard at `now`.
    fn heard(&self, now: Instant) -> usize {
        let there = |last: Instant| now.saturating_duration_since(last) < GONE;
        let heard = self.mics.iter().filter(|mic| mic.1.is_some_and(there));
        heard.count()
    }

    /// `event`: the locks say that one runs, and it ends this one; `silent`:
    /// whether the hall is, none when Live did not say.
    fn look(
        &mut self,
        now: Instant,
        heard: &Heard,
        event: bool,
        silent: Option<bool>,
    ) -> Option<End> {
        for (last, count) in self.mics.iter_mut().zip(&heard.mics) {
            match count {
                None => last.1 = None,
                Some(count) if *count != last.0 => *last = (*count, Some(now)),
                Some(_) => {}
            }
        }
        if heard.voiced != self.voice.0 {
            self.voice = (heard.voiced, now);
        }
        if silent.is_some() {
            self.live = now;
        }
        let gone = |last| now.saturating_duration_since(last) >= GONE;
        if event || self.event.is_some_and(|begins| now >= begins) {
            Some(End::Broken(VoiceWhy::Event))
        } else if silent == Some(false) {
            Some(End::Broken(VoiceWhy::Opened))
        } else if gone(self.live) {
            Some(End::Broken(VoiceWhy::Live))
        } else if self.heard(now) == 0 {
            Some(End::Broken(VoiceWhy::Sound))
        } else if now.saturating_duration_since(self.voice.1) >= QUIET {
            Some(End::Quiet)
        } else {
            (now.saturating_duration_since(self.since) >= LONGEST).then_some(End::Longest)
        }
    }
}

struct Keeper {
    cfg: VoiceCfg,
    mutes: Vec<Mute>,
    kept: PathBuf,
    rig: Arc<Rig>,
    now: Now,
}

async fn run(mut me: Keeper, mut input: Input) {
    if let Some(kept) = Kept::read(&me.kept) {
        me.record_step(
            "found",
            json!({"open": kept.open.len(), "at_ms": kept.at_ms}),
        );
        if kept.is_here(&me.mutes) {
            me.give_back(kept, None, &mut input).await;
        } else {
            tracing::warn!(
                "voice: the kept mutes are of a mixer or a Live that is not there any more; they stay as they are"
            );
            me.record_step("not here", json!({"open": kept.open.len()}));
            // It may be there again soon (#390): its hub finds them then.
            if kept.is_old(now_ms()) {
                Kept::forget(&me.kept);
            }
            me.tell(VoicePhase::Off, None);
        }
    }
    while let Some(tap) = input.next().await {
        let VoicePress::Start { sure } = tap.press else {
            // What the last one left to say is read.
            me.tell(VoicePhase::Off, None);
            me.answer(tap, None);
            continue;
        };
        match me.start(sure, &mut input).await {
            Ok(take) => {
                me.now.since = Some(take.since);
                me.now.mics = me.count(take.mics.len());
                me.tell(VoicePhase::Recording, None);
                me.answer(tap, None);
                me.record(take, &mut input).await;
            }
            Err(failed) => {
                me.record_step("refused", json!({"why": failed.why, "sure": sure}));
                match failed.kept {
                    Some(kept) => {
                        me.tell(VoicePhase::Ending, None);
                        me.answer(tap, failed.why);
                        me.give_back(kept, None, &mut input).await;
                    }
                    None => me.answer(tap, failed.why),
                }
            }
        }
    }
    // The hub's way to Live ends next: a rack left on would cost Live's
    // audio until the next recording.
    me.rig.listen.racks_switched().await;
}

fn has(lock: &LockView, state: LockState) -> bool {
    lock.sets.iter().any(|set| set.state == state)
}

/// An event of the rig's plan runs.
fn has_event(lock: &LockView) -> bool {
    has(lock, LockState::Event)
}

/// What a person, an event (`stop`: the plan says that one runs) or the sound
/// in the hall says against a start; `pa`: how the PA is.
fn against(
    lock: &LockView,
    stop: bool,
    hall: HappeningKind,
    pa: Option<&Seen>,
    sure: bool,
) -> Option<VoiceWhy> {
    if lock.sets.is_empty() {
        return Some(VoiceWhy::Unknown);
    }
    let event = stop || has_event(lock);
    if event && !pa.is_some_and(|pa| pa.muted) {
        return Some(VoiceWhy::Event);
    }
    let busy = event || hall != HappeningKind::None || has(lock, LockState::Person);
    (busy && !sure).then_some(VoiceWhy::Sure)
}

/// What the pages are told of a recording that ended by `end`, with `file`
/// the trouble of its file: one that is not there counts more than why it
/// ended.
fn trouble(end: End, file: Option<VoiceWhy>) -> Option<VoiceWhy> {
    if file == Some(VoiceWhy::Disk) {
        return file;
    }
    end.why().or(file)
}

/// What of the files' troubles the pages are told: the disk's before any
/// other; that no sound came only when none has a file.
fn worst(files: &[Option<VoiceWhy>]) -> Option<VoiceWhy> {
    let sound = Some(VoiceWhy::Sound);
    if files.contains(&Some(VoiceWhy::Disk)) {
        Some(VoiceWhy::Disk)
    } else if files.iter().all(|why| *why == sound) {
        sound
    } else {
        let any = files.iter().any(Option::is_some);
        any.then_some(VoiceWhy::Gaps)
    }
}

/// Waits until one more thread of `mics`, not all of them over, is over:
/// which one.
async fn one_ends(mics: &mut [Mic]) -> usize {
    let going = mics.iter_mut().enumerate().filter(|(_, mic)| !mic.over);
    let ends = going.map(|(at, mic)| {
        Box::pin(async move {
            mic.writing.ends().await;
            at
        })
    });
    select_all(ends).await.0
}

/// Whether so much sound is missing that the pages are told.
fn has_gaps(done: &Done) -> bool {
    done.lost != 0 || done.missing_ms > GAPS_MS
}

/// The name of a recording's files, in this machine's local time; each has
/// its microphone's number behind it.
fn name_of(utc_ms: i64) -> String {
    let at = jiff::Timestamp::from_millisecond(utc_ms).unwrap_or_default();
    let at = at.to_zoned(jiff::tz::TimeZone::system());
    format!("voice-{}", at.strftime("%Y-%m-%d-%H%M%S"))
}

impl Keeper {
    fn record_step(&self, step: &str, mut fields: serde_json::Value) {
        fields["step"] = json!(step);
        tracing::info!(fields = %fields, "voice");
        self.rig.events.record("voice", fields);
    }

    fn tell(&mut self, phase: VoicePhase, why: Option<VoiceWhy>) {
        if phase != VoicePhase::Recording {
            self.now.mics = (0, 0);
        }
        if phase == VoicePhase::Off {
            self.now.since = None;
        }
        self.now = Now {
            phase,
            why,
            ..self.now
        };
        // A router that is gone is a hub that stops.
        let _ = self.rig.router.send(RouterMsg::Voice { now: self.now });
    }

    /// `heard` microphones of all.
    fn count(&self, heard: usize) -> (u8, u8) {
        let count = |mics: usize| u8::try_from(mics).unwrap_or(u8::MAX);
        (count(heard), count(self.cfg.mics.len()))
    }

    fn answer(&self, tap: Tap, refused: Option<VoiceWhy>) {
        let state = self.now.state(Instant::now());
        // The page went meanwhile.
        let _ = tap.answer.send(VoiceAnswer { state, refused });
    }

    async fn ask(
        &self,
        commands: Vec<serde_json::Value>,
    ) -> Result<Vec<serde_json::Value>, String> {
        (self.rig.lom)(&self.cfg.instance, commands).await
    }

    /// How each of `mutes` is.
    async fn look(&self, mutes: &[Mute]) -> Result<Vec<Result<Seen, String>>, String> {
        if mutes.is_empty() {
            return Ok(Vec::new());
        }
        let slots = self.ask(mutes::look(mutes)).await?;
        Ok(mutes::seen(&slots, mutes.len()))
    }

    /// Whether each of `mutes` took it.
    async fn set(&self, mutes: &[Mute], muted: bool) -> Result<Vec<Result<(), String>>, String> {
        if mutes.is_empty() {
            return Ok(Vec::new());
        }
        let slots = self.ask(mutes::set(mutes, muted)).await?;
        Ok(mutes::is_set(&slots, mutes.len(), muted))
    }

    /// Whether the disk takes a whole recording.
    fn has_room(&self) -> bool {
        let need = u64::from(self.cfg.min_free_gb) * crate::review::writer::GB;
        let folder = &self.cfg.folder;
        std::fs::create_dir_all(folder)
            .and_then(|()| fs4::available_space(folder))
            .is_ok_and(|free| free >= need)
    }

    async fn start(&mut self, sure: bool, input: &mut Input) -> Result<Take, Failed> {
        if !self.has_room() {
            return Err(VoiceWhy::Disk.into());
        }
        let plan = (self.rig.plan)().await.map_err(|error| {
            tracing::warn!(error, "voice: nobody says whether an event runs");
            VoiceWhy::Unknown
        })?;
        let event = plan.begins(Instant::now());
        let live = |error: String| {
            tracing::warn!(error, "voice: Live did not do it");
            VoiceWhy::Live
        };
        let seen = self.look(&self.mutes).await.map_err(live)?;
        let seen = seen.into_iter().collect::<Result<Vec<_>, _>>();
        let seen = seen.map_err(live)?;
        let (lock, hall, pa) = ((self.rig.lock)(), (self.rig.hall)(), seen.first());
        if let Some(why) = against(&lock, plan.stop, hall, pa, sure) {
            return Err(why.into());
        }
        if !sure && seen.iter().any(|seen| seen.sounds) {
            return Err(VoiceWhy::Sure.into());
        }
        self.tell(VoicePhase::Starting, None);
        let kept = Kept::of(&self.mutes, &seen, now_ms());
        let closed_pa = seen.first().is_some_and(|pa| !pa.muted);
        match self.begin_or_end(&kept, input).await {
            Ok(mics) => Ok(Take {
                mics,
                kept,
                closed_pa,
                since: Instant::now(),
                event,
            }),
            Err(why) => Err(Failed {
                why,
                kept: Some(kept),
            }),
        }
    }

    /// [`Keeper::begin`], unless a tap or the hub's stop ends it before.
    async fn begin_or_end(
        &self,
        kept: &Kept,
        input: &mut Input,
    ) -> Result<Vec<Mic>, Option<VoiceWhy>> {
        let mut begin = std::pin::pin!(self.begin(kept));
        loop {
            tokio::select! {
                biased;
                began = &mut begin => return began.map_err(Some),
                tap = input.next() => {
                    let Some(tap) = tap else {
                        return Err(None);
                    };
                    let ends = tap.press == VoicePress::Stop;
                    self.answer(tap, None);
                    if ends {
                        return Err(None);
                    }
                }
            }
        }
    }

    /// The hall silent, and the first sound of the microphones there.
    async fn begin(&self, kept: &Kept) -> Result<Vec<Mic>, VoiceWhy> {
        kept.write(&self.kept).map_err(|error| {
            tracing::error!(%error, "voice: the mutes cannot be kept");
            VoiceWhy::Disk
        })?;
        // Those that were muted before stay so, and are looked at like the
        // others.
        let muted = self.set(&kept.open, true).await;
        let muted = muted.and_then(|each| each.into_iter().collect::<Result<(), _>>());
        muted.map_err(|error| {
            tracing::warn!(error, "voice: the hall was not made silent");
            VoiceWhy::Live
        })?;
        self.record_step("silent", json!({"open": kept.open.len()}));
        let begin = Begin::default();
        let mut mics = Vec::new();
        for (at, cfg) in self.cfg.mics.iter().enumerate() {
            let number = at + 1;
            let name = format!("{}-{number}", name_of(kept.at_ms));
            let way = writer::spawn(self.cfg.folder.clone(), name, Arc::clone(&begin));
            let (raw, writing) = way.map_err(|error| {
                tracing::error!(%error, "voice: no thread to write with");
                VoiceWhy::Disk
            })?;
            let set = (self.rig.sets)(&cfg.instance).unwrap_or_default();
            let listen = &self.rig.listen;
            let lease = listen.start_voice(at, &cfg.instance, &set, cfg.heard(), raw);
            mics.push(Mic {
                number,
                lease,
                writing,
                over: false,
            });
        }
        let came = |mut mic: Mic| async move {
            if let Some(switched) = mic.lease.take_rack()
                && let Ok(outcome) = switched.await
                && outcome != Outcome::Done
            {
                return None;
            }
            while mic.writing.heard() == 0 {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            Some(mic)
        };
        let all = mics.into_iter().map(|mic| within(FIRST, came(mic)));
        let there = join_all(all).await.into_iter().flatten().flatten();
        let there: Vec<_> = there.collect();
        if there.is_empty() {
            return Err(VoiceWhy::Sound);
        }
        begin.get_or_init(std::time::Instant::now);
        Ok(there)
    }

    /// Records until its end, then gives the hall back.
    async fn record(&mut self, mut take: Take, input: &mut Input) {
        let heard: Vec<_> = take.mics.iter().map(|mic| mic.number).collect();
        self.record_step("start", json!({"mics": heard, "of": self.cfg.mics.len()}));
        let (end, tap) = self.until_its_end(&mut take, input).await;
        // The sound ends with the lease, and the file with the sound.
        let closing = take.mics.into_iter().map(|mic| (mic.number, mic.writing));
        let closing: Vec<_> = closing.collect();
        self.tell(VoicePhase::Ending, None);
        if let Some(tap) = tap {
            self.answer(tap, None);
        }
        // Together: a disk that hangs holds up the hall once, not once a file.
        let closed = closing
            .into_iter()
            .map(|(number, writing)| async move { (number, within(CLOSED, writing.file()).await) });
        let files: Vec<_> = join_all(closed)
            .await
            .into_iter()
            .map(|(number, file)| self.closed(number, file, end))
            .collect();
        self.give_back(take.kept, trouble(end, worst(&files)), input)
            .await;
    }

    /// The hub still holds the mutes: a hub that starts after this one went
    /// counts from now.
    fn keep_on(&self, kept: &mut Kept) {
        kept.at_ms = now_ms();
        if let Err(error) = kept.write(&self.kept) {
            tracing::warn!(%error, "voice: the kept mutes are not written");
        }
    }

    async fn until_its_end(&mut self, take: &mut Take, input: &mut Input) -> (End, Option<Tap>) {
        let mut tick = tokio::time::interval(LOOK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let bound = take.closed_pa;
        let event = take.event.filter(|_| bound);
        let mut watch = Watch::new(take.since, event, take.mics.len());
        let rig = Arc::clone(&self.rig);
        let later = || async {
            tokio::time::sleep(rig.plan_every).await;
            (rig.plan)().await
        };
        let mut plan = std::pin::pin!(later());
        loop {
            tokio::select! {
                biased;
                tap = input.next() => match tap {
                    None => return (End::Stopped, None),
                    Some(tap) if tap.press == VoicePress::Stop => return (End::Tapped, Some(tap)),
                    // Another tablet was first.
                    Some(tap) => self.answer(tap, None),
                },
                at = one_ends(&mut take.mics) => {
                    take.mics[at].over = true;
                    tracing::warn!(mic = take.mics[at].number, "voice: a microphone's file ended");
                    if take.mics.iter().all(|mic| mic.over) {
                        return (End::Broken(VoiceWhy::Disk), None);
                    }
                }
                told = &mut plan => {
                    plan.set(later());
                    self.keep_on(&mut take.kept);
                    match told {
                        Ok(plan) => watch.event = plan.begins(Instant::now()).filter(|_| bound),
                        // What it said last counts on.
                        Err(error) => tracing::warn!(error, "voice: the plan of events does not answer"),
                    }
                }
                _ = tick.tick() => {
                    let silent = match self.look(&self.mutes).await {
                        Ok(seen) => mutes::is_silent(&seen),
                        Err(error) => {
                            tracing::warn!(error, "voice: a look at the mutes failed");
                            None
                        }
                    };
                    let event = bound && has_event(&(self.rig.lock)());
                    let now = Instant::now();
                    if let Some(end) = watch.look(now, &Heard::of(&take.mics), event, silent) {
                        return (end, None);
                    }
                    let mics = self.count(watch.heard(now));
                    if mics != self.now.mics {
                        self.record_step("heard", json!({"mics": mics.0, "of": mics.1}));
                        self.now.mics = mics;
                        self.tell(VoicePhase::Recording, None);
                    }
                }
            }
        }
    }

    /// The file's own end; why it is not whole, or not without a gap.
    fn closed(
        &self,
        mic: usize,
        file: Option<std::io::Result<Option<Done>>>,
        end: End,
    ) -> Option<VoiceWhy> {
        let (why, error) = match file {
            Some(Ok(Some(done))) => {
                self.record_step("end", fields_of(mic, &done, end));
                return has_gaps(&done).then_some(VoiceWhy::Gaps);
            }
            Some(Ok(None)) => (VoiceWhy::Sound, "no sound came".to_string()),
            // The interface's rate: whole as far as it came.
            Some(Err(error)) if error.kind() == std::io::ErrorKind::InvalidData => {
                (VoiceWhy::Gaps, error.to_string())
            }
            Some(Err(error)) => (VoiceWhy::Disk, error.to_string()),
            None => (VoiceWhy::Disk, "the disk does not take it".to_string()),
        };
        tracing::error!(error, mic, "voice: no whole file");
        self.record_step(
            "end",
            json!({"mic": mic, "end": end.name(), "error": error}),
        );
        Some(why)
    }

    /// Opens again what was open, as long as Live takes; `why`: the
    /// recording's trouble, told when the hall is given back.
    async fn give_back(&mut self, mut kept: Kept, why: Option<VoiceWhy>, input: &mut Input) {
        self.tell(VoicePhase::Ending, None);
        let of = kept.open.len();
        let mut opened = 0;
        let mut tries = 0_u32;
        let why = loop {
            if kept.is_old(now_ms()) {
                tracing::warn!("voice: too late to open the hall again; it stays as it is");
                self.record_step("left", json!({"open": kept.open.len()}));
                break Some(VoiceWhy::Left);
            }
            let (did, trouble) = self.open_again(&mut kept).await;
            opened += did;
            match trouble {
                None => {
                    self.record_step("given back", json!({"opened": opened, "of": of}));
                    break why;
                }
                Some(error) => {
                    tries += 1;
                    tracing::warn!(error, tries, "voice: the hall is not given back yet");
                    if tries == 1 {
                        self.record_step("not given back", json!({"error": error}));
                        self.tell(VoicePhase::Ending, Some(VoiceWhy::Live));
                    }
                }
            }
            let again = tokio::time::sleep(AGAIN);
            tokio::pin!(again);
            loop {
                tokio::select! {
                    () = &mut again => break,
                    tap = input.next() => match tap {
                        // The next start of the hub goes on with it.
                        None => return,
                        Some(tap) => self.answer(tap, None),
                    },
                }
            }
        };
        Kept::forget(&self.kept);
        self.tell(VoicePhase::Off, why);
    }

    /// Opens what is still muted: how many it did, and what went wrong. What
    /// is open by then is kept no more, here and on the disk.
    async fn open_again(&self, kept: &mut Kept) -> (usize, Option<String>) {
        let seen = match self.look(&kept.open).await {
            Ok(seen) => seen,
            Err(error) => return (0, Some(error)),
        };
        let (still, mut left) = kept.still(&seen);
        let did = match self.set(&still, false).await {
            Ok(did) => did,
            Err(error) => vec![Err(error); still.len()],
        };
        let opened = did.iter().filter(|did| did.is_ok()).count();
        let not = still.into_iter().zip(&did).filter(|(_, did)| did.is_err());
        left.extend(not.map(|(mute, _)| mute));
        let looks = seen.into_iter().filter_map(Result::err);
        let trouble = looks.chain(did.into_iter().filter_map(Result::err)).next();
        if left != kept.open {
            kept.open = left;
            if let Err(error) = kept.write(&self.kept) {
                tracing::warn!(%error, "voice: the kept mutes are not written");
            }
        }
        (opened, trouble)
    }
}

fn fields_of(mic: usize, done: &Done, end: End) -> serde_json::Value {
    json!({
        "mic": mic,
        "end": end.name(),
        "why": end.why(),
        "file": done.file,
        "ms": done.ms,
        "rate": done.rate,
        "peak_db": (f64::from(done.peak.max(1e-6)).log10() * 200.0).round() / 10.0,
        "lost": done.lost,
        "missing_ms": done.missing_ms,
    })
}

/// What `what` gives within `limit`.
async fn within<T>(limit: Duration, what: impl Future<Output = T>) -> Option<T> {
    tokio::time::timeout(limit, what).await.ok()
}

#[cfg(test)]
mod tests;
