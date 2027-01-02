//! A recording played in the hall by a strip of the mixer (#385), as a track
//! of the master Live plays it (#344, `router/hall.rs`): the same file, the
//! same rule, and only the one who plays is another.
//!
//! - **A strip a surface plays into** is named in the hub's settings
//!   (`[review]` `hall_strip`) and made in the mixer's set-up. What the hub
//!   sends there is sound: it touches no fader and no mute.
//! - **The sound is the hub's own stream**, half a second ahead of what is
//!   heard: with the hub, its connection or the task here it ends, and a
//!   hub that starts finds nothing left playing.
//! - **One thing after the other**, so a stop never passes the start before
//!   it. A start ends what played before.
//! - **A mixer that is not online plays nothing**: its rule asks for nothing
//!   then, and the sound has a connection of its own, which may live on.
//! - **The mixer changes no rate**: its own may be twice that of the file
//!   ([`Doubler`]).

use std::path::PathBuf;
use std::pin::Pin;
use std::time::Duration;

use fohmixer_proto::listen::resample::{Doubler, HIGH_RATE};
use fohmixer_proto::listen::{CHANNELS, SAMPLE_RATE};
use fohmixer_proto::review::hall::HallWhy;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::{JoinHandle, spawn_blocking};
use tokio::time::Instant;
use tracing::{info, warn};
use wstack_mixer::follow::{NotDone, Playhead, Playing, Surface};
use wstack_mixer::{Play, PlayEnd, Reason};

use super::{WHO, why_away};
use crate::review::hall_file::Sound;
use crate::rules::hall::{Came, Found, Look};

/// How long the mixer has to say that it is quiet; then its connection is
/// closed, which makes it quiet too.
const PATIENCE: Duration = Duration::from_secs(1);

/// How often a strip is asked again whose last sound has not ended there yet.
const AGAIN: Duration = Duration::from_millis(20);

/// What comes of an act, later.
pub type Coming<T> = Pin<Box<dyn Future<Output = Came<T>> + Send>>;

type Tell<T> = oneshot::Sender<Came<T>>;

enum Job {
    Sweep(Tell<(Found, Option<String>)>),
    Load(PathBuf, Tell<()>),
    Fire(u64, Tell<()>),
    Pause(Tell<()>),
    Look(Tell<Look>),
}

/// The strip as the hall's rule has it. Each word is queued at once.
#[derive(Debug, Clone)]
pub struct Deck(mpsc::UnboundedSender<Job>);

impl Deck {
    fn ask<T: Send + 'static>(&self, job: impl FnOnce(Tell<T>) -> Job) -> Coming<T> {
        let (tell, told) = oneshot::channel();
        let _ = self.0.send(job(tell));
        let nobody = || Err((HallWhy::Master, "the mixer is not followed".to_string()));
        Box::pin(async move { told.await.unwrap_or_else(|_| nobody()) })
    }

    /// Ends all of it: what there was, and why the strip cannot play.
    pub fn sweep(&self) -> Coming<(Found, Option<String>)> {
        self.ask(Job::Sweep)
    }

    pub fn load(&self, path: PathBuf) -> Coming<()> {
        self.ask(|tell| Job::Load(path, tell))
    }

    /// Plays what was loaded from `at_ms` on.
    pub fn fire(&self, at_ms: u64) -> Coming<()> {
        self.ask(|tell| Job::Fire(at_ms, tell))
    }

    pub fn pause(&self) -> Coming<()> {
        self.ask(Job::Pause)
    }

    pub fn look(&self) -> Coming<Look> {
        self.ask(Job::Look)
    }
}

/// The other end of a [`Deck`]: the mixer's task has it.
pub struct Plays {
    strip: String,
    jobs: mpsc::UnboundedReceiver<Job>,
}

/// The strip with this id, and what plays into it.
pub fn deck(strip: &str) -> (Deck, Plays) {
    let (tx, jobs) = mpsc::unbounded_channel();
    let strip = strip.to_string();
    (Deck(tx), Plays { strip, jobs })
}

impl Plays {
    /// Does what the deck is asked for, until nobody has it.
    pub(super) async fn attend(mut self, surface: Surface) {
        let mut player = Player {
            surface,
            strip: self.strip,
            file: None,
            on: None,
        };
        let mut seen = player.surface.seen();
        loop {
            tokio::select! {
                job = self.jobs.recv() => match job {
                    Some(job) => player.does(job).await,
                    None => return,
                },
                // The player has a surface, so this has no end.
                Ok(()) = seen.changed() => {
                    let away = why_away(&seen.borrow_and_update()).is_some();
                    if away {
                        player.stop().await;
                    }
                }
            }
        }
    }
}

/// What plays now, or has ended by itself.
struct On {
    /// The mixer's samples in a millisecond.
    a_ms: u64,
    head: watch::Receiver<Playhead>,
    /// Dropped it ends too.
    quit: oneshot::Sender<()>,
    task: JoinHandle<()>,
}

struct Player {
    surface: Surface,
    strip: String,
    file: Option<PathBuf>,
    on: Option<On>,
}

/// A failure of the recording's file.
fn no_file(why: &dyn std::fmt::Display) -> (HallWhy, String) {
    (HallWhy::File, format!("the hall's file: {why}"))
}

/// The file from `at_ms` on.
async fn opened(path: PathBuf, at_ms: u64) -> Came<Sound> {
    let sound = spawn_blocking(move || Sound::open(&path, at_ms)).await;
    let sound = sound.map_err(|e| no_file(&e))?;
    sound.map_err(|e| no_file(&e))
}

impl Player {
    /// Who asked may be gone: then nobody hears the answer.
    async fn does(&mut self, job: Job) {
        match job {
            Job::Sweep(tell) => drop(tell.send(self.sweep().await)),
            Job::Load(path, tell) => drop(tell.send(self.load(path).await)),
            Job::Fire(at_ms, tell) => drop(tell.send(self.fire(at_ms).await)),
            Job::Pause(tell) => {
                self.stop().await;
                let _ = tell.send(Ok(()));
            }
            Job::Look(tell) => drop(tell.send(Ok(self.look()))),
        }
    }

    /// The word a play begins with, for the mixer as it is now.
    fn play(&self) -> Came<Play> {
        let seen = self.surface.seen();
        let seen = seen.borrow();
        if let Some(why) = why_away(&seen) {
            return Err((HallWhy::Master, why));
        }
        let refused = |why: &str| {
            let why = format!("the strip {:?} of the mixer {why}", self.strip);
            (HallWhy::Refused, why)
        };
        let state = seen.state.as_deref();
        let strip = state.and_then(|state| state.strips.iter().find(|s| s.id == self.strip));
        let (state, strip) = state.zip(strip).ok_or_else(|| refused("is not there"))?;
        let takes = strip.can.play.as_ref();
        let takes = takes.ok_or_else(|| refused("is none to play into"))?;
        let rate = [SAMPLE_RATE, HIGH_RATE]
            .into_iter()
            .find(|rate| takes.rates.contains(rate))
            .filter(|_| usize::from(takes.channels) == CHANNELS);
        Ok(Play {
            set_up: state.mixer.set_up.version,
            strip: self.strip.clone(),
            by: WHO.into(),
            rate: rate.ok_or_else(|| refused("takes sound of another kind"))?,
            channels: takes.channels,
        })
    }

    async fn sweep(&mut self) -> Came<(Found, Option<String>)> {
        self.stop().await;
        let had = self.file.take().is_some();
        let (clip, why) = match self.play() {
            Ok(_) => (Some(had), None),
            Err((HallWhy::Refused, why)) => (None, Some(why)),
            Err(away) => return Err(away),
        };
        // A mixer has no transport that could run on.
        Ok((Found { clip, ran: false }, why))
    }

    async fn load(&mut self, path: PathBuf) -> Came<()> {
        self.play()?;
        opened(path.clone(), 0).await?;
        self.file = Some(path);
        Ok(())
    }

    async fn fire(&mut self, at_ms: u64) -> Came<()> {
        self.stop().await;
        let play = self.play()?;
        let path = self.file.as_ref().ok_or_else(|| no_file(&"none"))?;
        let sound = opened(path.clone(), at_ms).await?;
        let a_ms = u64::from(play.rate) / 1000;
        let doubler = (play.rate == HIGH_RATE).then(Doubler::new);
        let playing = self.begun(play, at_ms * a_ms).await;
        let playing = playing.map_err(|why| {
            let whose = match why {
                NotDone::Refused(_) => HallWhy::Refused,
                NotDone::Away(_) | NotDone::NobodyKnows => HallWhy::Master,
            };
            (whose, why.to_string())
        })?;
        info!(strip = %self.strip, at_ms, "the mixer plays a recording");
        let (quit, quits) = oneshot::channel();
        self.on = Some(On {
            a_ms,
            head: playing.head(),
            quit,
            task: tokio::spawn(run(playing, sound, doubler, quits)),
        });
        Ok(())
    }

    /// Begins `play`. What played before may not have ended at the mixer yet:
    /// one that was stopped in its last half second ends with its connection,
    /// which the mixer may see after this.
    async fn begun(&self, play: Play, from: u64) -> Result<Playing, NotDone> {
        let until = Instant::now() + PATIENCE;
        loop {
            match self.surface.play(play.clone(), from).await {
                Err(NotDone::Refused(why))
                    if why.code == Reason::Busy && Instant::now() < until =>
                {
                    tokio::time::sleep(AGAIN).await;
                }
                came => return came,
            }
        }
    }

    /// Quiet now.
    async fn stop(&mut self) {
        let Some(On { quit, mut task, .. }) = self.on.take() else {
            return;
        };
        // Who has ended by itself does not hear it.
        let _ = quit.send(());
        if tokio::time::timeout(PATIENCE, &mut task).await.is_err() {
            warn!(strip = %self.strip, "the mixer did not say that it is quiet");
            task.abort();
        }
    }

    /// What has ended, or never began, does not play.
    fn look(&self) -> Look {
        let Some(on) = &self.on else {
            return Look {
                plays: false,
                at_ms: 0,
            };
        };
        let head = on.head.borrow();
        Look {
            plays: head.end.is_none(),
            at_ms: head.heard / on.a_ms,
        }
    }
}

/// Plays all of `sound`, or until `quit`.
async fn run(
    mut playing: Playing,
    sound: Sound,
    doubler: Option<Doubler>,
    mut quit: oneshot::Receiver<()>,
) {
    let sent = tokio::select! {
        sent = send(&mut playing, sound, doubler) => sent,
        _ = &mut quit => {
            playing.stop().await;
            return;
        }
    };
    let end = match sent {
        Ok(()) => tokio::select! {
            end = playing.finish() => end,
            // With it the sound is dropped.
            _ = &mut quit => return,
        },
        Err(end) => end,
    };
    if end == PlayEnd::Finished {
        info!("the recording was played to its end");
    } else {
        warn!(?end, "the mixer plays the recording no more");
    }
}

/// Sends the sound as the mixer takes it.
async fn send(
    playing: &mut Playing,
    mut sound: Sound,
    mut doubler: Option<Doubler>,
) -> Result<(), PlayEnd> {
    loop {
        // Off the runtime: the disk may be busy with a recording.
        let read = spawn_blocking(move || {
            let piece = sound.piece();
            (sound, piece)
        });
        let failed = |why: &dyn std::fmt::Display| PlayEnd::Failed(no_file(why).1);
        let (back, piece) = read.await.map_err(|e| failed(&e))?;
        let piece = piece.map_err(|e| failed(&e))?;
        sound = back;
        if piece.is_empty() {
            return Ok(());
        }
        let piece = match &mut doubler {
            Some(doubler) => doubler.push(&piece),
            None => piece,
        };
        playing.send(&piece).await?;
    }
}

#[cfg(test)]
#[path = "play_tests.rs"]
mod tests;
