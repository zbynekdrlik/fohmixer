//! A recording as the master Live plays it in the hall (#344): decoded from
//! its Ogg Opus file into one of 32-bit float (48 kHz, stereo) that Live
//! takes into a slot, as loud as it was in the hall that day
//! ([`Heard::stood`]: a fader may have stood over 0 dB, so 16 bits would
//! clip). A song of five minutes is some 115 MB.
//!
//! One file at a time, in a folder of its own among the recordings (the
//! master Live may run as another account, to which the hub's own data is
//! shut; whoever plays the hall can read the recordings): the ones before it go
//! with the analysis Live wrote beside them (`<name>.wav.asd`) before the
//! next one is made, and at the hub's start. Each has a name of its own:
//! Live may still hold the last one open.
//!
//! Reads and writes files: call it off the async runtime.

use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

use anyhow::{Context as _, bail, ensure};
use fohmixer_proto::listen::{CHANNELS, SAMPLE_RATE};
use fohmixer_proto::review::heard::Heard;
use fohmixer_proto::review::history::History;
use ogg::{OggReadError, Packet, PacketReader};
use opus::{Channels, Decoder};

use super::keep;
use super::read;
use super::writer::GB;

/// The folder in the recordings' own.
pub const FOLDER: &str = "hall";
const STEM: &str = "hall-";
const SOUND: &str = ".wav";
/// What Live writes beside a sound it opened: its name with this behind it.
const ANALYSIS: &str = ".asd";
/// The bytes of a moment: two samples of 32 bits.
const MOMENT: u64 = 4 * CHANNELS as u64;
const MOMENTS_A_MS: u64 = SAMPLE_RATE as u64 / 1000;
/// The most moments an Opus packet holds: 120 ms.
const PACKET: usize = 5_760;
/// How much stays free on the disk beside the file.
const SPARE: u64 = 2 * GB;
/// How fast the gain follows, as the page's own (`setTargetAtTime`, 15 ms):
/// what is left of the way after each moment.
const FOLLOW_S: f64 = 0.015;
/// The head before the sound.
const HEAD: u64 = 56;
/// The most bytes of sound in a WAV file: its own 32 bits count the head too.
const MOST: u64 = u32::MAX as u64 - HEAD;

/// A file ready for Live.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ready {
    pub path: PathBuf,
    pub len_ms: u64,
}

/// A file of ours read for a mixer's strip that plays it (#385).
pub struct Sound(File);

impl Sound {
    /// From `at_ms` on.
    pub fn open(path: &Path, at_ms: u64) -> io::Result<Self> {
        let mut file = File::open(path)?;
        file.seek(SeekFrom::Start(HEAD + at_ms * MOMENTS_A_MS * MOMENT))?;
        Ok(Self(file))
    }

    /// Its next 100 ms; nothing behind its end.
    pub fn piece(&mut self) -> io::Result<Vec<f32>> {
        let mut bytes = Vec::new();
        let most = 100 * MOMENTS_A_MS * MOMENT;
        (&mut self.0).take(most).read_to_end(&mut bytes)?;
        let (samples, _) = bytes.as_chunks();
        Ok(samples.iter().copied().map(f32::from_le_bytes).collect())
    }
}

/// Makes the hall's files, one at a time.
#[derive(Debug)]
pub struct Maker {
    /// The recordings' folder, and the files' own in it.
    recordings: PathBuf,
    dir: PathBuf,
    /// The run whose file is wanted; another one's work stops.
    wanted: AtomicU64,
    one: Mutex<()>,
}

impl Maker {
    /// `recordings` is a whole path (`ReviewCfg::folder`): Live needs one.
    pub fn new(recordings: PathBuf) -> Self {
        Self {
            dir: recordings.join(FOLDER),
            recordings,
            wanted: AtomicU64::new(0),
            one: Mutex::new(()),
        }
    }

    /// Only this run's file is wanted from now on.
    pub fn want(&self, run: u64) {
        self.wanted.store(run, Ordering::Relaxed);
    }

    fn is_wanted(&self, run: u64) -> bool {
        self.wanted.load(Ordering::Relaxed) == run
    }

    /// Deletes every file of ours; one that Live still holds stays for the
    /// next time.
    pub fn clear(&self) {
        let _one = self.one.lock().unwrap_or_else(PoisonError::into_inner);
        self.clean();
    }

    fn clean(&self) {
        // Before the first file there is no folder.
        if !self.dir.exists() {
            return;
        }
        let files = match ours(&self.dir) {
            Ok(files) => files,
            Err(error) => {
                tracing::warn!(error = %error, "the hall's folder cannot be read");
                return;
            }
        };
        for path in files {
            if let Err(error) = fs::remove_file(&path) {
                tracing::warn!(error = %error, file = %path.display(), "a file of the hall stays, it cannot be deleted");
            }
        }
    }

    /// The file of `recording`, made at `now_ms` for `run`.
    pub fn make(&self, recording: &str, run: u64, now_ms: i64) -> anyhow::Result<Ready> {
        let _one = self.one.lock().unwrap_or_else(PoisonError::into_inner);
        self.clean();
        let (index, sound) = read::find(&self.recordings, recording, keep::SOUND)
            .context("the recordings' index")?
            .with_context(|| format!("no recording {recording:?}"))?;
        let history = keep::path_of(&self.recordings, recording, keep::HISTORY);
        let history = fs::read_to_string(history).context("its history")?;
        let history = History::read(&history).context("its history is none of ours")?;
        fs::create_dir_all(&self.dir).context("the hall's folder")?;
        let free = fs4::available_space(&self.dir).context("the disk's free space")?;
        ensure!(fits(free, index.len_ms), "only {free} bytes are free");
        let path = self.dir.join(format!("{STEM}{now_ms}{SOUND}"));
        let made = self.write(&sound, &path, &Heard::stood(&history), run);
        if made.is_err() {
            let _ = fs::remove_file(&path);
        }
        Ok(Ready {
            len_ms: made?,
            path,
        })
    }

    fn write(&self, from: &Path, to: &Path, heard: &Heard, run: u64) -> anyhow::Result<u64> {
        let sound = File::open(from).context("its sound")?;
        let file = File::create(to).context("the hall's file")?;
        let mut wav = Wav::new(BufWriter::new(file), MOST)?;
        decode(BufReader::new(sound), heard, &mut wav, || {
            self.is_wanted(run)
        })?;
        let moments = wav.moments;
        wav.finish()?;
        Ok(moments / MOMENTS_A_MS)
    }
}

/// Whether a song of `len_ms` has room in `free` bytes.
fn fits(free: u64, len_ms: u64) -> bool {
    free >= len_ms * MOMENTS_A_MS * MOMENT + SPARE
}

/// Whether a file's name is one of ours, or of Live's analysis of one.
fn is_ours(name: &str) -> bool {
    let name = name.strip_suffix(ANALYSIS).unwrap_or(name);
    let number = name
        .strip_prefix(STEM)
        .and_then(|rest| rest.strip_suffix(SOUND));
    number.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

fn ours(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_name().to_str().is_some_and(is_ours) {
            files.push(entry.path());
        }
    }
    Ok(files)
}

/// The next packet; none at the end, one a crash cut off among them.
fn next<R: Read + Seek>(ogg: &mut PacketReader<R>) -> anyhow::Result<Option<Packet>> {
    match ogg.read_packet() {
        Ok(packet) => Ok(packet),
        Err(OggReadError::ReadError(error)) if error.kind() == io::ErrorKind::UnexpectedEof => {
            Ok(None)
        }
        Err(error) => Err(error).context("its sound is broken"),
    }
}

/// How many moments a player leaves out, by the `OpusHead` packet.
fn pre_skip(head: &[u8]) -> Option<usize> {
    let rest = head.strip_prefix(b"OpusHead")?;
    let skip = rest.get(2..4)?;
    Some(usize::from(u16::from_le_bytes([skip[0], skip[1]])))
}

/// Writes the whole sound to `wav`, each moment as loud as `heard` says;
/// `wanted` is asked at every packet.
fn decode<R: Read + Seek, W: Write + Seek>(
    from: R,
    heard: &Heard,
    wav: &mut Wav<W>,
    wanted: impl Fn() -> bool,
) -> anyhow::Result<()> {
    let mut ogg = PacketReader::new(from);
    let head = next(&mut ogg)?.context("no sound in it")?;
    let mut skip = pre_skip(&head.data).context("no Opus sound")?;
    // The tags.
    next(&mut ogg)?;
    let mut decoder = Decoder::new(SAMPLE_RATE, Channels::Stereo)?;
    let mut pcm = vec![0.0_f32; PACKET * CHANNELS];
    let mut gain = Gain::new(heard);
    while let Some(packet) = next(&mut ogg)? {
        if !wanted() {
            bail!("it is no longer wanted");
        }
        let moments = decoder.decode_float(&packet.data, &mut pcm, false)?;
        let left_out = skip.min(moments);
        skip -= left_out;
        let (sound, _) = pcm[left_out * CHANNELS..moments * CHANNELS].as_chunks::<CHANNELS>();
        for moment in sound {
            let gain = gain.at(wav.moments);
            for sample in moment {
                wav.sample((f64::from(*sample) * gain) as f32)?;
            }
            wav.moments += 1;
        }
    }
    Ok(())
}

/// The gain over the song, following each step without a click.
struct Gain<'a> {
    heard: &'a Heard,
    /// What is left of the way to it after a moment.
    left: f64,
    to: f64,
    now: f64,
}

impl<'a> Gain<'a> {
    fn new(heard: &'a Heard) -> Self {
        let first = heard.at(0);
        Self {
            heard,
            left: (-1.0 / (FOLLOW_S * f64::from(SAMPLE_RATE))).exp(),
            to: first,
            now: first,
        }
    }

    /// At this moment, the one after the last asked.
    fn at(&mut self, moment: u64) -> f64 {
        if moment.is_multiple_of(MOMENTS_A_MS) {
            self.to = self.heard.at(moment / MOMENTS_A_MS);
        }
        self.now = self.to + (self.now - self.to) * self.left;
        self.now
    }
}

/// A WAV file of 32-bit float while it is written.
struct Wav<W: Write + Seek> {
    out: W,
    moments: u64,
    /// The bytes of sound, and the most a WAV file's own 32 bits can say.
    bytes: u64,
    most: u64,
}

impl<W: Write + Seek> Wav<W> {
    fn new(mut out: W, most: u64) -> io::Result<Self> {
        out.write_all(&wav_head(0))?;
        Ok(Self {
            out,
            moments: 0,
            bytes: 0,
            most,
        })
    }

    fn sample(&mut self, sample: f32) -> anyhow::Result<()> {
        self.bytes += 4;
        ensure!(self.bytes <= self.most, "too long for a WAV file");
        self.out.write_all(&sample.to_le_bytes())?;
        Ok(())
    }

    /// Its head says now how long it is.
    fn finish(mut self) -> anyhow::Result<W> {
        let bytes = u32::try_from(self.bytes).context("too long for a WAV file")?;
        self.out.seek(SeekFrom::Start(0))?;
        self.out.write_all(&wav_head(bytes))?;
        self.out.flush()?;
        Ok(self.out)
    }
}

/// The head of a WAV file with `bytes` of sound: `fmt ` (IEEE float) and
/// `fact`, the moments, which every format but plain integers needs.
fn wav_head(bytes: u32) -> Vec<u8> {
    let number = |n: u64| u32::try_from(n).unwrap_or(u32::MAX).to_le_bytes();
    let second = u64::from(SAMPLE_RATE) * MOMENT;
    [
        b"RIFF".as_slice(),
        &number(u64::from(bytes) + HEAD - 8),
        b"WAVEfmt ",
        &number(16),
        &[3, 0, CHANNELS as u8, 0],
        &number(u64::from(SAMPLE_RATE)),
        &number(second),
        &[MOMENT as u8, 0, 32, 0],
        b"fact",
        &number(4),
        &number(u64::from(bytes) / MOMENT),
        b"data",
        &number(u64::from(bytes)),
    ]
    .concat()
}

#[cfg(test)]
#[path = "hall_file/tests.rs"]
pub(crate) mod tests;
