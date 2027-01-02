//! A mixer that is no Live as one of the hub's instances (#379), by the
//! shared words of `wstack-mixer`: it has a list of strips with ids, says
//! their state by itself and takes writes in dB.
//!
//! [`spawn`] gives the same handle a Live's task has and its events go the
//! same way, so the subscription table, the setter and the pages know
//! nothing of it. Two events are its own: [`LiveEvent::Strips`], the
//! markers of its strips, which a Live's Tuners have and here the hub keeps
//! ([`book`]), and [`LiveEvent::Loudness`], its strips' loudness, which a
//! Live's devices send in datagrams.
//!
//! - **It is online** once its state is there and it says it is ready; until
//!   then and after a loss the reason stands in the handle's snapshot.
//! - **A write** goes out after the one before it was answered, so a fader
//!   ends where the last one put it. One that the mixer may have taken and
//!   did not answer fails with that reason; the state says what came of it.
//! - **Its peaks count for a second** ([`QUIET`]): with none after them, or
//!   with their connection gone, its meters fall, and never stand still as
//!   if that were the sound now.
//! - **The window of a plug-in** (#385) is opened and closed beside the
//!   writes ([`window`]).
//! - **The sound of a strip** (#385) is asked for as long as somebody listens
//!   to it ([`sound`]).
//! - **A recording is played in the hall** (#385) by a strip of its own
//!   ([`play`]).
//! - **Whether it stands there at all** it says itself, for an instance that
//!   has a Live too (#390, [`follow`]).

pub mod book;
pub mod follow;
pub mod play;
pub mod sound;
pub mod table;
pub mod window;
pub mod words;

use std::sync::Arc;

use fohmixer_proto::layout::strip_path;
use fohmixer_proto::lufs::SILENT_TENTHS;
use fohmixer_proto::markers::Found;
use serde_json::{Value, json};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tokio::time::{Duration, Instant};
use tracing::{info, warn};
use wstack_mixer::follow::{BadAddress, Live, Seen, Surface};
use wstack_mixer::{Frame, Level, Loudness, Now, Rule, State, Wish, Wishes, Write};

use crate::listen::taps::{Tapped, Taps};
use crate::live::ConnectInfo;
use crate::live::client::{Events, LiveEvent, LiveHandle, Request, Shared};
use crate::rules::lufs::post_fader;
use book::Book;
use play::Plays;
use sound::Sounds;
use table::Table;
use window::{Ask, Wanted, Windows};
use words::Word;

/// What the mixer's log calls the hub.
const WHO: &str = "fohmixer";

/// How long its peaks count; it gives about 30 in a second.
const QUIET: Duration = Duration::from_secs(1);

/// A strip's loudness, in tenths of a LUFS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heard {
    /// The strip's path, as a loudness point's target has it.
    pub target: String,
    /// The last three seconds before its fader, as the mixer measures them.
    pub short: i16,
    /// The voice in them, which skips pauses.
    pub voice: i16,
    /// The same three seconds behind its fader and mute; a strip without
    /// them as it is, none while the mixer does not know one.
    pub after: Option<i16>,
}

/// What a mixer that gives no reason is said to say.
const NO_REASON: &str = "it does not say why";

/// Why a mixer whose state is `seen` is not online; none when it is.
pub fn why_away(seen: &Seen) -> Option<String> {
    if let Some(why) = &seen.away {
        return Some(why.clone());
    }
    match &seen.state {
        None => Some("its state did not come yet".to_string()),
        Some(_) => why_not_playing(seen).map(|why| format!("it is not ready: {why}")),
    }
}

/// Why the mixer that is there does not play, in its own words; none when
/// it does, and while nothing is heard of it.
pub fn why_not_playing(seen: &Seen) -> Option<String> {
    let mixer = match (&seen.away, &seen.state) {
        (None, Some(state)) if !state.mixer.ready => &state.mixer,
        _ => return None,
    };
    Some(mixer.because.as_deref().unwrap_or(NO_REASON).to_string())
}

/// Tenths of a LUFS; none for what the mixer does not know.
fn tenths(lufs: f32) -> Option<i16> {
    let silent = f64::from(SILENT_TENTHS);
    let tenths = (f64::from(lufs) * 10.0).round().clamp(silent, 1000.0);
    (!lufs.is_nan()).then_some(tenths as i16)
}

/// `short` behind the strip's fader and mute, as they are `now`.
fn after(short: i16, now: &Now) -> Option<i16> {
    let muted = match &now.mute {
        None => false,
        Some(mute) => *mute.get()?,
    };
    if muted {
        return Some(SILENT_TENTHS);
    }
    match &now.fader {
        None => Some(short),
        Some(fader) => Some(match fader.get()? {
            Level::Db(db) => post_fader(short, *db),
            Level::Down => SILENT_TENTHS,
        }),
    }
}

/// The loudness at each strip's first place; the strips and the places are
/// in the same order.
pub fn heard(state: &State, places: &[Loudness]) -> Vec<Heard> {
    let mut places = places.iter();
    let mut heard = Vec::new();
    for strip in &state.strips {
        let own: Vec<&Loudness> = places.by_ref().take(strip.loudness.len()).collect();
        let Some(first) = own.first() else { continue };
        if let Some(short) = tenths(first.short) {
            let now = state.at.get(&strip.id);
            heard.push(Heard {
                target: strip_path(&strip.id),
                short,
                voice: tenths(first.voice).unwrap_or(SILENT_TENTHS),
                after: now.map_or(Some(short), |now| after(short, now)),
            });
        }
    }
    heard
}

/// A request's answers: of a write the place of its answer among the
/// writes, until the mixer has said what came of it.
#[derive(Debug, PartialEq)]
pub struct Answers {
    slots: Vec<Value>,
    /// The writes, and the slot each one's answer stands in.
    pub writes: Vec<Write>,
    at: Vec<usize>,
    /// The window of a plug-in it wants open or closed: a request of its
    /// own, and its slot is the one in `at`.
    window: Option<Wanted>,
    /// What is read behind a write, and its slot: a Live does one after the
    /// other, so it is what the write has made of it.
    behind: Vec<(usize, Word)>,
}

fn done(data: Value) -> Value {
    json!({"ok": true, "data": data})
}

fn refused(why: &str) -> Value {
    json!({"ok": false, "error": why})
}

fn read(table: &Table, word: &Word) -> Value {
    match table.read(word) {
        Ok(told) => done(told.value),
        Err(why) => refused(&why),
    }
}

impl Answers {
    /// What `table` says to a request's commands.
    pub fn of(table: &mut Table, commands: &[Value]) -> Self {
        let mut out = Self {
            slots: Vec::new(),
            writes: Vec::new(),
            at: Vec::new(),
            window: None,
            behind: Vec::new(),
        };
        for command in commands {
            let slot = match answer(table, command) {
                Ok(Said::Data(data)) => done(data),
                Ok(Said::Read(word)) if out.writes.is_empty() => read(table, &word),
                Ok(Said::Read(word)) => {
                    out.behind.push((out.slots.len(), word));
                    Value::Null
                }
                Ok(Said::Write(writes)) => {
                    out.at.extend(writes.iter().map(|_| out.slots.len()));
                    out.writes.extend(writes);
                    done(Value::Null)
                }
                Ok(Said::Window(wanted)) => {
                    out.at.push(out.slots.len());
                    out.window = Some(wanted);
                    done(Value::Null)
                }
                Err(why) => refused(&why),
            };
            out.slots.push(slot);
        }
        out
    }

    /// All of them, once the mixer said what came of the writes: those it
    /// left out by their place among the writes, or why none was done.
    /// `table` has what it says from then on; none: it is away.
    fn ended(
        mut self,
        came: Result<Vec<(usize, String)>, String>,
        table: Option<&Table>,
    ) -> Vec<Value> {
        let none = |why: String| (0..self.at.len()).map(|w| (w, why.clone())).collect();
        for (write, why) in came.unwrap_or_else(none) {
            if let Some(slot) = self.at.get(write).and_then(|at| self.slots.get_mut(*at)) {
                *slot = refused(&why);
            }
        }
        let away = || refused("the mixer is not connected any more");
        for (slot, word) in &self.behind {
            self.slots[*slot] = table.map_or_else(away, |table| read(table, word));
        }
        self.slots
    }
}

enum Said {
    Data(Value),
    Read(Word),
    /// One command may need several, or none.
    Write(Vec<Write>),
    Window(Wanted),
}

/// What a command of the hub gets at a mixer.
fn answer(table: &mut Table, command: &Value) -> Result<Said, String> {
    let name = command.get("name").and_then(Value::as_str).unwrap_or("");
    let prop = command["args"]["prop"].as_str().unwrap_or("");
    let object = command["target"]["$ref"].as_str().unwrap_or("");
    if name == "remove_listener" {
        table.unlisten(&format!("{object}.{prop}"));
        return Ok(Said::Data(Value::Null));
    }
    if table.has_windows()
        && let Some(wanted) = Wanted::of_command(command)
    {
        return Ok(Said::Window(wanted));
    }
    let target = command["target"].as_str().unwrap_or("");
    let not_here = || format!("a mixer has no {name} {prop} of {target}");
    if name == "get_prop"
        && let Some(data) = window::read(table.state(), target, prop)
    {
        return Ok(Said::Data(data));
    }
    let word = Word::parse(target, prop).ok_or_else(not_here)?;
    match name {
        "add_listener" => table.listen(word).map(Said::Data),
        "get_prop" => Ok(Said::Read(word)),
        "set_prop" => table
            .write(&word, &command["args"]["value"])
            .map(Said::Write),
        _ => Err(not_here()),
    }
}

/// A request's writes on their way to the mixer.
struct Going {
    request: Request,
    answers: Answers,
    /// The version of the list they were made for.
    list: u64,
}

/// What the mixer said to a request's writes.
struct Written {
    request: Request,
    answers: Answers,
    /// What it left out, or why it did none.
    came: Result<Vec<(usize, String)>, String>,
}

/// What a mixer's task has of the hub: where its strips stand, who listens
/// to them, the way to its plug-ins' windows (none: it is on another
/// computer), and what plays in the hall (none: no strip of it does).
pub struct Has {
    pub book: Arc<Book>,
    pub taps: Arc<Taps>,
    pub windows: Option<Windows>,
    pub plays: Option<Plays>,
}

/// Starts to follow the mixer at `address`, as the instance `name`. The task
/// ends when every handle is dropped.
///
/// # Errors
///
/// The address or the key cannot be one.
pub fn spawn(
    name: &str,
    address: &str,
    key: &str,
    has: Has,
    events: Events,
) -> Result<(LiveHandle, JoinHandle<()>), BadAddress> {
    let (surface, live) = Surface::open(address, key, WHO)?;
    let (handle, requests, shared) = LiveHandle::without_script(name);
    let (going, writes) = mpsc::unbounded_channel();
    let (to, written) = mpsc::unbounded_channel();
    tokio::spawn(write(surface.clone(), writes, to.clone()));
    let Has {
        book,
        taps,
        windows,
        plays,
    } = has;
    if let Some(plays) = plays {
        tokio::spawn(plays.attend(surface.clone()));
    }
    let table = Table::with_windows(windows.is_some());
    let windows = windows.map(|windows| {
        let (asks, asked) = mpsc::unbounded_channel();
        tokio::spawn(windows.attend(asked, to));
        asks
    });
    let seen = surface.seen();
    let wish = Box::new(move |sound| {
        surface.wish(Wishes {
            peaks: true,
            loudness: true,
            sound,
        });
    });
    let follower = Follower {
        wish,
        taps,
        tapped: Vec::new(),
        sounds: Sounds::default(),
        name: name.to_string(),
        events,
        shared,
        book,
        table,
        windows,
        found: None,
        not_playing: None,
        peaks_until: None,
        going,
    };
    let task = tokio::spawn(follower.run(seen, live, requests, written));
    Ok((handle, task))
}

/// The instance `name` with its mixer at `address`. Without a `key`, or with
/// an address that cannot be one, it stays offline and says why: the hub and
/// its other instances run on.
pub fn start(
    name: &str,
    address: &str,
    key: Option<&str>,
    has: Has,
    events: Events,
) -> (LiveHandle, Option<JoinHandle<()>>) {
    let why = match key {
        None => format!("this hub has no key for it: `fohmixer-hub mixer set-key {name}`"),
        Some(key) => match spawn(name, address, key, has, events) {
            Ok((handle, task)) => return (handle, Some(task)),
            Err(why) => why.to_string(),
        },
    };
    warn!(instance = %name, %why, "the mixer is not followed");
    let (handle, _, shared) = LiveHandle::without_script(name);
    shared.failed(&why);
    (handle, None)
}

/// Gives the writes to the mixer, one request after the other, and back what
/// came of them.
async fn write(
    surface: Surface,
    mut writes: mpsc::UnboundedReceiver<Going>,
    to: mpsc::UnboundedSender<Written>,
) {
    while let Some(going) = writes.recv().await {
        let Going {
            request,
            answers,
            list,
        } = going;
        if request.given_up() {
            continue;
        }
        let all = answers.writes.clone();
        let came = match surface.set(list, WHO, Rule::Each, all).await {
            Ok(left) => Ok(left.into_iter().map(|r| (r.write, r.message)).collect()),
            Err(why) => Err(why.to_string()),
        };
        let _ = to.send(Written {
            request,
            answers,
            came,
        });
    }
}

/// The task of one mixer.
struct Follower {
    /// Asks the mixer for its levels and these sounds from now on.
    wish: Box<dyn Fn(Vec<Wish>) + Send>,
    taps: Arc<Taps>,
    /// Who listens to its strips now.
    tapped: Vec<Tapped>,
    sounds: Sounds,
    name: String,
    events: Events,
    shared: Shared,
    book: Arc<Book>,
    table: Table,
    /// The strips' markers as told last; none while it is not online.
    found: Option<Vec<Found>>,
    /// Why it does not play, as told last.
    not_playing: Option<String>,
    /// Until when the peaks heard last count; none: none do.
    peaks_until: Option<Instant>,
    going: mpsc::UnboundedSender<Going>,
    windows: Option<mpsc::UnboundedSender<Ask>>,
}

/// Waits until `at`, without one for ever.
async fn until(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

impl Follower {
    async fn run(
        mut self,
        mut seen: watch::Receiver<Seen>,
        mut live: mpsc::Receiver<Live>,
        mut requests: mpsc::UnboundedReceiver<Request>,
        mut written: mpsc::UnboundedReceiver<Written>,
    ) {
        seen.mark_changed();
        let mut wanted = self.taps.wanted();
        wanted.mark_changed();
        loop {
            tokio::select! {
                // The sender is this task's own too.
                Ok(()) = wanted.changed() => {
                    let all = wanted.borrow_and_update().clone();
                    self.listened(all);
                }
                changed = seen.changed() => {
                    if changed.is_err() {
                        return;
                    }
                    let now = seen.borrow_and_update().clone();
                    self.see(now);
                }
                frame = live.recv() => match frame {
                    Some(Live::Frame(frame)) => self.hear(frame),
                    Some(Live::Given(given)) => {
                        for (strip, why) in self.sounds.given(given) {
                            warn!(instance = %self.name, %strip, %why, "the mixer gives no sound of a strip");
                        }
                    }
                    Some(Live::Lost) => {
                        self.sounds.lost();
                        self.quiet();
                    }
                    None => return,
                },
                () = until(self.peaks_until) => self.quiet(),
                // The crate shows the state a write made before it answers
                // the write: whoever hears the answer finds it here.
                Some(written) = written.recv() => {
                    if seen.has_changed().unwrap_or(false) {
                        let now = seen.borrow_and_update().clone();
                        self.see(now);
                    }
                    self.written(written);
                }
                request = requests.recv() => match request {
                    Some(request) => self.ask(request),
                    None => return,
                },
            }
        }
    }

    fn tell(&self, event: LiveEvent) {
        (self.events)(&self.name, event);
    }

    /// The mixer's state changed, or the way to it.
    fn see(&mut self, seen: Seen) {
        let away = why_away(&seen);
        let silent = why_not_playing(&seen);
        if self.not_playing != silent {
            self.not_playing.clone_from(&silent);
            self.tell(LiveEvent::NotPlaying(silent));
        }
        if let (None, Some(state)) = (&away, seen.state) {
            self.online(state);
        } else {
            self.offline(away.unwrap_or_default());
        }
    }

    fn online(&mut self, state: Arc<State>) {
        let now = self.book.found(&self.name, &state);
        let mixer = &state.mixer;
        let info = ConnectInfo {
            instance: self.name.clone(),
            set_name: mixer.set_up.name.clone(),
            script_version: mixer.version.clone(),
            live_version: mixer.name.clone(),
        };
        self.table.see(state);
        self.want();
        if self.found.is_none() {
            info!(instance = %self.name, mixer = %info.live_version,
                  version = %info.script_version, "the mixer is connected");
            self.shared.connected(&info);
            self.tell(LiveEvent::Connected(info));
        }
        if self.found.as_ref() != Some(&now) {
            self.found = Some(now.clone());
            self.tell(LiveEvent::Strips(now));
        }
        self.news();
    }

    fn offline(&mut self, why: String) {
        if self.shared.failed(&why) {
            warn!(instance = %self.name, %why, "the mixer is not connected");
        }
        if self.found.take().is_some() {
            self.table.forget();
            self.tell(LiveEvent::Closed { why });
            self.tell(LiveEvent::Disconnected);
        }
    }

    fn news(&mut self) {
        let news = self.table.news();
        if !news.is_empty() {
            self.tell(LiveEvent::Values(news));
        }
    }

    /// Who listens to what, at all mixers.
    fn listened(&mut self, all: Vec<Tapped>) {
        let own = |tapped: &Tapped| tapped.instance == self.name;
        self.tapped = all.into_iter().filter(own).collect();
        self.want();
    }

    /// Asks for all that is wanted now; the same again changes nothing.
    fn want(&mut self) {
        (self.wish)(self.sounds.want(self.table.state(), self.tapped.clone()));
    }

    /// Nothing is known of its peaks now.
    fn quiet(&mut self) {
        self.peaks_until = None;
        self.table.hear(0, Vec::new());
        self.news();
    }

    fn hear(&mut self, frame: Frame) {
        if self.found.is_none() {
            return;
        }
        match frame {
            Frame::Peaks { set_up, peaks } => {
                self.peaks_until = Some(Instant::now() + QUIET);
                self.table.hear(set_up, peaks);
                self.news();
            }
            Frame::Loudness { set_up, places } => {
                let state = self.table.state();
                if state.mixer.set_up.version == set_up {
                    let heard = heard(state, &places);
                    self.tell(LiveEvent::Loudness(heard));
                }
            }
            Frame::Sound(sound) => {
                let now = std::time::Instant::now();
                for came in self.sounds.came(&sound, now) {
                    self.taps.give(came);
                }
            }
        }
    }

    /// A request of the hub. One that comes while the mixer is away is
    /// dropped: its caller reads that as offline. But a window is closed by a
    /// way of its own, which may be there still.
    fn ask(&mut self, request: Request) {
        let closes = |command| Wanted::of_command(command).is_some_and(|wanted| !wanted.opens);
        if self.found.is_none() && !request.commands.iter().any(closes) {
            return;
        }
        let mut answers = Answers::of(&mut self.table, &request.commands);
        if let (Some(wanted), Some(windows)) = (answers.window.take(), &self.windows) {
            let _ = windows.send(Ask {
                request,
                answers,
                wanted,
            });
        } else if answers.writes.is_empty() {
            self.reply(request, answers.slots);
        } else {
            let list = self.table.state().mixer.set_up.version;
            let _ = self.going.send(Going {
                request,
                answers,
                list,
            });
        }
    }

    /// Answers a request whose writes came to an end.
    fn written(&self, written: Written) {
        let Written {
            request,
            answers,
            came,
        } = written;
        let table = self.found.is_some().then_some(&self.table);
        self.reply(request, answers.ended(came, table));
    }

    fn reply(&self, request: Request, slots: Vec<Value>) {
        if let Some(event) = request.answer(slots) {
            self.tell(event);
        }
    }
}

#[cfg(test)]
#[path = "mixer/tests.rs"]
mod tests;
