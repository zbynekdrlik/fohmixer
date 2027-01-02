//! A microphone's own thread (#360): it alone touches the disk. The sound
//! comes through a bounded queue that never holds up the audio's reader; a
//! full one drops what came, counted. The files of all microphones begin at
//! the same moment ([`Begin`]), and each is whole when its way in is gone
//! ([`Raw`] dropped).

use std::collections::VecDeque;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, sync_channel};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use tokio::sync::oneshot;

use super::wav::Wav;
use crate::listen::Raw;

/// The matrices the queue takes: about 10 s of sound.
const QUEUE: usize = 512;
/// The way in is gone a moment after the last matrix; from here on, sound is
/// missing at the end.
const TAIL_MS: i64 = 500;
/// How long a file's first matrices wait for those behind them: a Live whose
/// main thread stood as the files began has sent all it held back by then.
const SETTLE: Duration = Duration::from_secs(1);

/// From here on a sample is a voice's or an instrument's, not the room's
/// (-45 dB full scale; the hall in silence stood below -54 dB, somebody who
/// spoke at -16 to -24 dB, on 2026-12-31).
const VOICE: f32 = 0.0056;

/// The moment the files begin with, once all microphones came: what came
/// before is heard and not written.
pub type Begin = Arc<OnceLock<Instant>>;

/// One matrix's first channel.
struct Sound {
    at: Instant,
    rate: u32,
    /// How many of the samples, its first ones, are silence in the place of
    /// sound that did not come.
    hole: usize,
    samples: Vec<f32>,
}

/// A whole file.
#[derive(Debug, Clone, PartialEq)]
pub struct Done {
    pub file: String,
    pub ms: u64,
    pub rate: u32,
    /// The loudest sample (1: full scale).
    pub peak: f32,
    /// The matrices a full queue dropped.
    pub lost: u64,
    /// How much less sound came than time passed since the files' beginning.
    /// A hole that whoever gave the sound knew of is silence in the file.
    pub missing_ms: i64,
}

/// A recording under way.
pub struct Writing {
    /// The matrices that came, and those of them with a voice.
    heard: Arc<AtomicU64>,
    voiced: Arc<AtomicU64>,
    over: oneshot::Receiver<io::Result<Option<Done>>>,
    ended: Option<io::Result<Option<Done>>>,
}

impl Writing {
    pub fn heard(&self) -> u64 {
        self.heard.load(Ordering::Relaxed)
    }

    pub fn voiced(&self) -> u64 {
        self.voiced.load(Ordering::Relaxed)
    }

    /// Waits until the thread is over; with the way in still there, because
    /// it failed.
    pub async fn ends(&mut self) {
        if self.ended.is_none() {
            let gone = |_| Err(io::Error::other("the writing thread is gone"));
            self.ended = Some((&mut self.over).await.unwrap_or_else(gone));
        }
    }

    /// The whole file; none: no sound ever came.
    pub async fn file(mut self) -> io::Result<Option<Done>> {
        self.ends().await;
        self.ended.unwrap_or(Ok(None))
    }
}

/// The thread of a file `name` in `dir` that begins with `begin`, and the
/// way in.
pub fn spawn(dir: PathBuf, name: String, begin: Begin) -> io::Result<(Raw, Writing)> {
    let (to, from) = sync_channel(QUEUE);
    let (done, over) = oneshot::channel();
    let heard = Arc::new(AtomicU64::new(0));
    let lost = Arc::new(AtomicU64::new(0));
    let voiced = Arc::new(AtomicU64::new(0));
    let (came, dropped) = (Arc::clone(&heard), Arc::clone(&lost));
    let spoke = Arc::clone(&voiced);
    let begun = Arc::clone(&begin);
    let raw: Raw = Arc::new(move |at, rate, hole, samples| {
        came.fetch_add(1, Ordering::Relaxed);
        if samples.iter().any(|sample| sample.abs() >= VOICE) {
            spoke.fetch_add(1, Ordering::Relaxed);
        }
        if begun.get().is_none() {
            return;
        }
        let sound = Sound {
            at,
            rate,
            hole,
            samples: [vec![0.0; hole], samples].concat(),
        };
        if to.try_send(sound).is_err() {
            dropped.fetch_add(1, Ordering::Relaxed);
        }
    });
    std::thread::Builder::new()
        .name("voice".to_string())
        .spawn(move || {
            // Nobody waits for it any more: the hub stopped.
            let _ = done.send(write(&dir, name, &from, &begin, &lost));
        })?;
    let writing = Writing {
        heard,
        voiced,
        over,
        ended: None,
    };
    Ok((raw, writing))
}

/// How many of the `len` samples of a matrix that came `at` are from before
/// `begin`: its last one sounded as it came.
fn before(begin: Instant, at: Instant, rate: u32, len: usize) -> usize {
    let after = at.saturating_duration_since(begin).as_secs_f64() * f64::from(rate);
    len.saturating_sub(after.round() as usize)
}

/// Takes from a file's `first` matrices what sounded before `begin`, and says
/// how much is missing after it, ms. A matrix comes late but never early, and
/// one that Live held back is followed at once by more (#360): so the one
/// that leaves the least time for the sound up to its end says where it lies.
fn cut(begin: Instant, first: &mut VecDeque<Sound>) -> i64 {
    let (mut len, mut early, mut missing) = (0, 0, i64::MAX);
    for sound in &*first {
        len += sound.samples.len();
        early = early.max(before(begin, sound.at, sound.rate, len));
        let came_ms = sound.at.saturating_duration_since(begin).as_millis();
        let has_ms = len as u128 * 1000 / u128::from(sound.rate.max(1));
        let none_ms = came_ms.saturating_sub(has_ms);
        missing = missing.min(i64::try_from(none_ms).unwrap_or(i64::MAX));
    }
    for sound in &mut *first {
        let cut = early.min(sound.samples.len());
        sound.samples.drain(..cut);
        early -= cut;
    }
    first.retain(|sound| !sound.samples.is_empty());
    missing
}

/// Waits for the first sound from after `begin` and keeps what came until
/// then: its rate. None: the way in is gone.
fn opens(from: &Receiver<Sound>, begin: &Begin, first: &mut VecDeque<Sound>) -> Option<u32> {
    loop {
        let sound = from.recv().ok()?;
        let (at, rate, len) = (sound.at, sound.rate, sound.samples.len());
        first.push_back(sound);
        let begin = begin.get();
        if begin.is_none_or(|begin| before(*begin, at, rate, len) < len) {
            return Some(rate);
        }
    }
}

/// Waits until the `first` matrices [`SETTLE`], counted from the one that
/// opened the file (Live may have stood until it came), and cuts them
/// ([`cut`]).
fn settle(from: &Receiver<Sound>, begin: Instant, first: &mut VecDeque<Sound>) -> i64 {
    let opened = first.back().map_or(begin, |sound| sound.at);
    let early = |sound: &Sound| sound.at.saturating_duration_since(opened) < SETTLE;
    while first.back().is_some_and(early) {
        let Ok(sound) = from.recv() else {
            break;
        };
        first.push_back(sound);
    }
    cut(begin, first)
}

/// Writes what comes until the way in is gone. What a trouble ends is a whole
/// file too, as far as it came. `lost`: the matrices that did not get here.
fn write(
    dir: &std::path::Path,
    name: String,
    from: &Receiver<Sound>,
    begin: &Begin,
    lost: &AtomicU64,
) -> io::Result<Option<Done>> {
    let mut first = VecDeque::new();
    let Some(rate) = opens(from, begin, &mut first) else {
        return Ok(None);
    };
    // At once: a disk that does not take it is told now.
    let mut wav = Wav::new(dir, &name, rate)?;
    let head_ms = begin
        .get()
        .map_or(0, |begin| settle(from, *begin, &mut first));
    let mut late: Option<Late> = None;
    let mut peak = 0.0_f32;
    let mut holes = 0;
    let mut trouble = None;
    for sound in first.into_iter().chain(from.iter()) {
        // The interface's rate was changed: the file cannot say so.
        let put = if rate == sound.rate {
            wav.put(&sound.samples)
        } else {
            let changed = "the sound's rate changed";
            Err(io::Error::new(io::ErrorKind::InvalidData, changed))
        };
        if let Err(error) = put {
            trouble = Some(error);
            break;
        }
        holes += sound.hole;
        peak = sound.samples.iter().fold(peak, |peak, s| peak.max(s.abs()));
        late.get_or_insert_with(|| Late::new(sound.at))
            .hear(sound.at, wav.ms());
    }
    let ms = wav.ms();
    let missing_ms = late
        .map_or(0, |late| late.missing(Instant::now(), ms))
        .saturating_add(head_ms)
        .saturating_add(ms_of(holes, rate));
    let whole = wav.finish();
    if let Some(error) = trouble {
        return Err(error);
    }
    whole?;
    Ok(Some(Done {
        file: format!("{name}{}", super::wav::WHOLE),
        ms,
        rate,
        peak,
        lost: lost.load(Ordering::Relaxed),
        missing_ms,
    }))
}

fn ms_of(samples: usize, rate: u32) -> i64 {
    let ms = samples as u128 * 1000 / u128::from(rate.max(1));
    i64::try_from(ms).unwrap_or(i64::MAX)
}

/// How late the file is behind the clock. A single matrix may be late
/// because the machine was busy; the least late of a second never is, unless
/// sound is missing.
struct Late {
    from: Instant,
    second: u64,
    least: i64,
    /// The least of the first whole second, and of the last one.
    first: Option<i64>,
    last: i64,
}

impl Late {
    fn new(from: Instant) -> Self {
        Self {
            from,
            second: 0,
            least: i64::MAX,
            first: None,
            last: 0,
        }
    }

    /// The file is `ms` long with the matrix that came `at`.
    fn hear(&mut self, at: Instant, ms: u64) {
        let now = at.saturating_duration_since(self.from).as_millis();
        let second = u64::try_from(now).unwrap_or(u64::MAX) / 1000;
        if second != self.second {
            self.last = self.least;
            self.first.get_or_insert(self.least);
            self.second = second;
            self.least = i64::MAX;
        }
        self.least = self.least.min(self.late(at, ms));
    }

    /// The way in was gone `at`, with a file of `ms`.
    fn missing(&self, at: Instant, ms: u64) -> i64 {
        let Some(first) = self.first else {
            return 0;
        };
        let holes = self.last - first;
        let end = self.late(at, ms) - first;
        if end - holes > TAIL_MS { end } else { holes }
    }

    fn late(&self, at: Instant, ms: u64) -> i64 {
        let number = |n: u128| i64::try_from(n).unwrap_or(i64::MAX);
        let since = at.saturating_duration_since(self.from).as_millis();
        number(since) - number(u128::from(ms))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn at(from: Instant, ms: u64) -> Instant {
        from + Duration::from_millis(ms)
    }

    /// Files that begin with `from`.
    fn begun(from: Instant) -> Begin {
        Arc::new(OnceLock::from(from))
    }

    #[tokio::test]
    async fn a_file_is_what_came_and_whole_once_the_way_in_is_gone() {
        let dir = tempfile::tempdir().unwrap();
        let from = Instant::now();
        let (raw, writing) = spawn(dir.path().into(), "voice-1".into(), begun(from)).unwrap();
        raw(at(from, 10), 96_000, 0, vec![0.25; 960]);
        raw(at(from, 20), 96_000, 0, vec![-0.75; 960]);
        assert_eq!(writing.heard(), 2);
        drop(raw);
        let done = writing.file().await.unwrap().unwrap();
        assert_eq!(
            done,
            Done {
                file: "voice-1.wav".into(),
                ms: 20,
                rate: 96_000,
                peak: 0.75,
                lost: 0,
                missing_ms: 0,
            }
        );
        let file = std::fs::read(dir.path().join("voice-1.wav")).unwrap();
        assert_eq!(file.len(), 44 + 1920 * 3);
    }

    #[test]
    fn a_file_says_how_many_matrices_were_lost() {
        let dir = tempfile::tempdir().unwrap();
        let (to, from) = sync_channel(1);
        let (at, rate, samples) = (Instant::now(), 96_000, vec![0.0; 960]);
        to.send(Sound {
            at,
            rate,
            hole: 0,
            samples,
        })
        .unwrap();
        drop(to);
        let (begin, lost) = (Begin::default(), AtomicU64::new(3));
        let done = write(dir.path(), "voice-1".into(), &from, &begin, &lost);
        assert_eq!(done.unwrap().unwrap().lost, 3);
    }

    #[tokio::test]
    async fn without_a_sound_there_is_no_file() {
        let dir = tempfile::tempdir().unwrap();
        let begin = Begin::default();
        let way = spawn(dir.path().into(), "voice-1".into(), Arc::clone(&begin));
        let (raw, writing) = way.unwrap();
        // Heard before the files begin.
        raw(Instant::now(), 96_000, 0, vec![0.25; 960]);
        assert_eq!(writing.heard(), 1);
        drop(raw);
        assert_eq!(writing.file().await.unwrap(), None);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[tokio::test]
    async fn a_sound_from_before_the_beginning_opens_no_file() {
        let dir = tempfile::tempdir().unwrap();
        let from = Instant::now();
        let (raw, writing) = spawn(dir.path().into(), "voice-1".into(), begun(from)).unwrap();
        // Its last sample sounded as the files began.
        raw(from, 96_000, 0, vec![0.25; 960]);
        drop(raw);
        assert_eq!(writing.file().await.unwrap(), None);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn the_first_second_is_waited_for_and_no_longer() {
        let begin = Instant::now();
        let sound = |ms: u64| Sound {
            at: at(begin, ms),
            rate: 96_000,
            hole: 0,
            samples: vec![0.25; 960],
        };
        let (to, from) = sync_channel(3);
        for ms in [1_009, 1_010, 1_020] {
            to.send(sound(ms)).unwrap();
        }
        let mut first = VecDeque::from([sound(10)]);
        settle(&from, begin, &mut first);
        assert_eq!(first.len(), 3);
        assert_eq!(from.iter().next().unwrap().at, at(begin, 1_020));
    }

    #[test]
    fn a_stand_of_more_than_a_second_at_the_beginning_is_waited_out() {
        let begin = Instant::now();
        let sound = |ms: u64, samples: usize| Sound {
            at: at(begin, ms),
            rate: 96_000,
            hole: 0,
            samples: vec![0.25; samples],
        };
        // Live stood from 100 ms before the beginning to 1.2 s after it: its
        // sound comes at once, half a second in the first matrix.
        let (to, from) = sync_channel(4);
        for (ms, samples) in [
            (1_200, 48_000),
            (1_201, 28_800),
            (2_199, 95_808),
            (2_200, 96),
        ] {
            to.send(sound(ms, samples)).unwrap();
        }
        drop(to);
        let mut first = VecDeque::from([sound(1_200, 48_000)]);
        assert_eq!(settle(&from, begin, &mut first), 0);
        let has: usize = first.iter().map(|sound| sound.samples.len()).sum();
        assert_eq!(has, 2_200 * 96);
    }

    #[tokio::test]
    async fn the_files_of_two_microphones_begin_at_the_same_moment() {
        let dir = tempfile::tempdir().unwrap();
        let from = Instant::now();
        // The matrices of one come 4 ms after the other's; the first of both
        // was on its way as the files began, one came a moment too early.
        for (name, first) in [("voice-1", 3), ("voice-2", 7)] {
            let (raw, writing) = spawn(dir.path().into(), name.into(), begun(from)).unwrap();
            raw(from, 96_000, 0, vec![0.9; 960]);
            raw(at(from, first), 96_000, 0, vec![0.25; 960]);
            // Late, and together with the next one.
            raw(at(from, first + 20), 96_000, 0, vec![0.5; 960]);
            raw(at(from, first + 20), 96_000, 0, vec![0.5; 960]);
            drop(raw);
            let done = writing.file().await.unwrap().unwrap();
            assert_eq!((done.ms, done.peak), (first + 20, 0.5), "{name}");
        }
    }

    #[tokio::test]
    async fn a_hole_is_silence_in_the_file_and_told() {
        let dir = tempfile::tempdir().unwrap();
        let from = Instant::now();
        let (raw, writing) = spawn(dir.path().into(), "voice-1".into(), begun(from)).unwrap();
        let piece = |n: u64, hole| raw(at(from, n * 10), 96_000, hole, vec![0.25; 960]);
        for n in 1..=100 {
            piece(n, 0);
        }
        // 300 ms did not come.
        piece(131, 300 * 96);
        for n in 132..=250 {
            piece(n, 0);
        }
        drop(raw);
        let done = writing.file().await.unwrap().unwrap();
        assert_eq!((done.ms, done.peak, done.missing_ms), (2_500, 0.25, 300));
        let file = std::fs::read(dir.path().join("voice-1.wav")).unwrap();
        let sample = |ms: usize| &file[44 + ms * 96 * 3..][..3];
        assert_eq!((sample(1_000), sample(1_299)), (&[0; 3][..], &[0; 3][..]));
        assert_ne!(sample(999), [0; 3]);
        assert_ne!(sample(1_300), [0; 3]);
    }

    #[tokio::test]
    async fn a_live_that_stands_at_the_beginning_does_not_move_it() {
        let dir = tempfile::tempdir().unwrap();
        let from = Instant::now();
        let (raw, writing) = spawn(dir.path().into(), "voice-1".into(), begun(from)).unwrap();
        // Live's main thread stood from 100 ms before the beginning to 50 ms
        // after it: its sound comes at once, in two matrices.
        raw(at(from, 50), 96_000, 0, vec![0.9; 60 * 96]);
        let second = [vec![0.9; 40 * 96], vec![0.5; 50 * 96]].concat();
        raw(at(from, 50), 96_000, 0, second);
        // Until after the first second, as the rest of a recording.
        for n in 6..=120 {
            raw(at(from, n * 10), 96_000, 0, vec![0.25; 960]);
        }
        drop(raw);
        let done = writing.file().await.unwrap().unwrap();
        assert_eq!((done.ms, done.peak, done.missing_ms), (1_200, 0.5, 0));
    }

    #[tokio::test]
    async fn a_file_that_begins_late_says_how_much() {
        let dir = tempfile::tempdir().unwrap();
        let from = Instant::now();
        let (raw, writing) = spawn(dir.path().into(), "voice-1".into(), begun(from)).unwrap();
        raw(at(from, 810), 96_000, 0, vec![0.25; 960]);
        raw(at(from, 820), 96_000, 0, vec![0.25; 960]);
        drop(raw);
        let done = writing.file().await.unwrap().unwrap();
        assert_eq!((done.ms, done.missing_ms), (20, 800));
    }

    #[test]
    fn what_sounded_before_the_beginning_is_cut() {
        let begin = Instant::now();
        for (ms, cut) in [(0, 960), (4, 576), (10, 0), (500, 0)] {
            assert_eq!(before(begin, at(begin, ms), 96_000, 960), cut, "{ms}");
        }
    }

    #[tokio::test]
    async fn a_voice_is_told_from_the_room() {
        let dir = tempfile::tempdir().unwrap();
        let way = spawn(dir.path().into(), "voice-1".into(), Begin::default());
        let (raw, writing) = way.unwrap();
        for (samples, voiced) in [
            (vec![0.0, 0.0055, -0.0055], 0),
            (vec![0.0, 0.0056], 1),
            (vec![-0.3, 0.0], 2),
        ] {
            raw(Instant::now(), 96_000, 0, samples);
            assert_eq!(writing.voiced(), voiced);
        }
        assert_eq!(writing.heard(), 3);
    }

    #[tokio::test]
    async fn a_disk_or_a_rate_that_fails_ends_it() {
        let dir = tempfile::tempdir().unwrap();
        let from = Instant::now();
        let later = at(from, 1_000);
        let way = spawn(dir.path().join("none"), "voice-1".into(), begun(from));
        let (raw, mut writing) = way.unwrap();
        raw(later, 96_000, 0, vec![0.0]);
        // Told while sound may still come, and once more afterwards.
        writing.ends().await;
        writing.ends().await;
        assert!(writing.file().await.is_err());
        drop(raw);

        let (raw, writing) = spawn(dir.path().into(), "voice-2".into(), begun(from)).unwrap();
        raw(later, 96_000, 0, vec![0.0]);
        raw(later, 48_000, 0, vec![0.0]);
        drop(raw);
        assert!(writing.file().await.is_err());
        let file = std::fs::read(dir.path().join("voice-2.wav")).unwrap();
        assert_eq!(file.len(), 44 + 3, "whole up to there");
    }

    #[test]
    fn a_busy_moment_is_no_missing_sound() {
        let from = Instant::now();
        let mut late = Late::new(from);
        // 20 ms matrices, on time but for one stretch of 300 ms.
        for n in 0..250_u64 {
            let came = if (60..75).contains(&n) { 75 } else { n + 1 };
            late.hear(at(from, came * 20), (n + 1) * 20);
        }
        assert_eq!(late.missing(at(from, 5_000), 5_000), 0);
    }

    #[test]
    fn a_busy_moment_at_the_end_is_none_either() {
        let from = Instant::now();
        let mut late = Late::new(from);
        // 20 ms matrices, on time but for the last ten.
        for n in 0..175_u64 {
            let came = if n < 165 { n + 1 } else { 180 };
            late.hear(at(from, came * 20), (n + 1) * 20);
        }
        assert_eq!(late.missing(at(from, 3_600), 3_500), 0);
    }

    #[test]
    fn missing_sound_is_the_time_no_sound_came_for() {
        let from = Instant::now();
        let mut late = Late::new(from);
        for n in 0..250_u64 {
            // From the 100th on, 60 ms of sound are not there.
            let hole = if n < 100 { 0 } else { 60 };
            late.hear(at(from, (n + 1) * 20 + hole + 7), (n + 1) * 20);
        }
        assert_eq!(late.missing(at(from, 5_067), 5_000), 60);
        // The way in is gone up to half a second after the last sound.
        assert_eq!(late.missing(at(from, 5_567), 5_000), 60);
        assert_eq!(late.missing(at(from, 5_568), 5_000), 561);
        let mut short = Late::new(from);
        short.hear(at(from, 500), 20);
        assert_eq!(short.missing(at(from, 900), 20), 0);
    }
}
