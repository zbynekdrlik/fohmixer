//! The recording's file (#360): one channel of plain 24 bit numbers at the
//! device's own rate, as [`super::writer`] writes it. While it is written its
//! name ends in [`OPEN`] and its head says no length; one that a hub before
//! left so is mended at the next start ([`mend`]).

use std::fs::{File, OpenOptions};
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// The end of a file's name while it is written.
pub const OPEN: &str = ".wav.part";
/// Its end when it is whole.
pub const WHOLE: &str = ".wav";
/// The head's bytes, and a sample's.
const HEAD: u32 = 44;
const SAMPLE: u32 = 3;
/// The largest number of 24 bits.
const MOST: f32 = 8_388_607.0;
/// Where the head says the rate.
const RATE_AT: usize = 24;

/// The head of a file of `bytes` of sound.
fn head(rate: u32, bytes: u32) -> Vec<u8> {
    let number = |n: u32| n.to_le_bytes();
    [
        b"RIFF".as_slice(),
        &number(bytes.saturating_add(HEAD - 8)),
        b"WAVEfmt ",
        &number(16),
        // Plain numbers, one channel.
        &[1, 0, 1, 0],
        &number(rate),
        &number(rate.saturating_mul(SAMPLE)),
        &[SAMPLE as u8, 0, 24, 0],
        b"data",
        &number(bytes),
    ]
    .concat()
}

/// A sample as the file has it.
fn number_of(sample: f32) -> [u8; 3] {
    let [a, b, c, _] = ((sample.clamp(-1.0, 1.0) * MOST).round() as i32).to_le_bytes();
    [a, b, c]
}

/// The bytes of sound a head can speak of, of the `found` ones: whole samples.
fn whole(found: u64) -> u32 {
    let most = u32::MAX - HEAD;
    let bytes = u32::try_from(found).unwrap_or(most).min(most);
    bytes / SAMPLE * SAMPLE
}

/// A file while it is written.
pub struct Wav {
    out: BufWriter<File>,
    path: PathBuf,
    rate: u32,
    samples: u64,
}

impl Wav {
    /// A new file `name` in `dir`.
    pub fn new(dir: &Path, name: &str, rate: u32) -> io::Result<Self> {
        let path = dir.join(format!("{name}{OPEN}"));
        let mut out = BufWriter::new(File::create_new(&path)?);
        out.write_all(&head(rate, 0))?;
        Ok(Self {
            out,
            path,
            rate,
            samples: 0,
        })
    }

    pub fn put(&mut self, samples: &[f32]) -> io::Result<()> {
        for sample in samples {
            self.out.write_all(&number_of(*sample))?;
        }
        self.samples += samples.len() as u64;
        Ok(())
    }

    /// How long it is.
    pub fn ms(&self) -> u64 {
        self.samples * 1000 / u64::from(self.rate.max(1))
    }

    /// Its head says how long it is, and its name that it is whole. On a
    /// full disk too, with what the disk took.
    pub fn finish(mut self) -> io::Result<PathBuf> {
        let took = self.out.flush();
        drop(self.out);
        let path = close(&self.path, self.rate)?;
        took.map(|()| path)
    }
}

/// The file at `path` made whole: its new path.
fn close(path: &Path, rate: u32) -> io::Result<PathBuf> {
    let mut file = OpenOptions::new().write(true).open(path)?;
    let bytes = file.metadata()?.len().saturating_sub(u64::from(HEAD));
    file.seek(SeekFrom::Start(0))?;
    file.write_all(&head(rate, whole(bytes)))?;
    file.sync_all()?;
    drop(file);
    // `.wav.part` without its last part.
    let to = path.with_extension("");
    std::fs::rename(path, &to)?;
    Ok(to)
}

/// Makes the files whole that a hub before left open; how many. One that
/// another program holds is left for the next start.
pub fn mend(dir: &Path) -> io::Result<usize> {
    let mut mended = 0;
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if !path.to_string_lossy().ends_with(OPEN) {
            continue;
        }
        match rate_of(&path).and_then(|rate| close(&path, rate)) {
            Ok(_) => mended += 1,
            Err(error) => {
                tracing::warn!(%error, file = %path.display(), "voice: a file stays open");
            }
        }
    }
    Ok(mended)
}

/// The rate in the head of the file at `path`; one without a whole head has
/// no sound either.
fn rate_of(path: &Path) -> io::Result<u32> {
    let mut start = [0; RATE_AT + 4];
    let mut file = File::open(path)?;
    if file.metadata()?.len() < u64::from(HEAD) {
        return Err(io::Error::other("no whole head"));
    }
    file.read_exact(&mut start)?;
    let [.., a, b, c, d] = start;
    Ok(u32::from_le_bytes([a, b, c, d]))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 24 bit number at `at` of a file.
    fn sample(file: &[u8], at: usize) -> i32 {
        let b = &file[HEAD as usize + at * 3..][..3];
        i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8
    }

    fn word(file: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(file[at..at + 4].try_into().unwrap())
    }

    #[test]
    fn a_file_holds_the_samples_as_they_came() {
        let dir = tempfile::tempdir().unwrap();
        let mut wav = Wav::new(dir.path(), "voice-1", 96_000).unwrap();
        wav.put(&[0.0, 0.5, -0.5]).unwrap();
        wav.put(&[1.0, -1.0, 7.0, f32::NAN]).unwrap();
        assert_eq!(wav.ms(), 0);
        assert!(dir.path().join("voice-1.wav.part").exists());
        let path = wav.finish().unwrap();
        assert_eq!(path, dir.path().join("voice-1.wav"));
        assert!(!dir.path().join("voice-1.wav.part").exists());
        let file = std::fs::read(path).unwrap();
        assert_eq!(file.len(), 44 + 21);
        assert_eq!((&file[..4], &file[8..16]), (&b"RIFF"[..], &b"WAVEfmt "[..]));
        assert_eq!((word(&file, 4), word(&file, 40)), (36 + 21, 21));
        // One channel at 96 kHz, 288 000 bytes a second, 3 a sample, 24 bits.
        assert_eq!(&file[20..24], &[1, 0, 1, 0]);
        assert_eq!((word(&file, 24), word(&file, 28)), (96_000, 288_000));
        assert_eq!(&file[32..40], &[3, 0, 24, 0, b'd', b'a', b't', b'a']);
        let samples: Vec<i32> = (0..7).map(|at| sample(&file, at)).collect();
        let half = 4_194_304;
        let most = 8_388_607;
        assert_eq!(samples, [0, half, -half, most, -most, most, 0]);
    }

    #[test]
    fn a_files_length_is_its_samples_at_its_rate() {
        let dir = tempfile::tempdir().unwrap();
        let mut wav = Wav::new(dir.path(), "voice-1", 96_000).unwrap();
        wav.put(&vec![0.0; 144_000]).unwrap();
        assert_eq!(wav.ms(), 1_500);
        // A name is given once.
        assert!(Wav::new(dir.path(), "voice-1", 96_000).is_err());
    }

    #[test]
    fn a_file_left_open_is_made_whole_at_the_next_start() {
        let dir = tempfile::tempdir().unwrap();
        let mut wav = Wav::new(dir.path(), "voice-1", 96_000).unwrap();
        wav.put(&[0.5, -0.5]).unwrap();
        wav.out.flush().unwrap();
        drop(wav);
        let open = dir.path().join("voice-1.wav.part");
        // Cut off in the middle of a sample.
        let mut left = std::fs::read(&open).unwrap();
        left.push(9);
        std::fs::write(&open, &left).unwrap();
        std::fs::write(dir.path().join("voice-0.wav"), "whole").unwrap();
        std::fs::write(dir.path().join("short.wav.part"), "no head").unwrap();
        // A whole head is a file without sound, a byte less is none.
        let head = HEAD as usize;
        std::fs::write(dir.path().join("bare.wav.part"), &left[..head]).unwrap();
        std::fs::write(dir.path().join("cut.wav.part"), &left[..head - 1]).unwrap();
        // It cannot be opened: the others are mended all the same.
        std::fs::create_dir(dir.path().join("a.wav.part")).unwrap();
        assert_eq!(mend(dir.path()).unwrap(), 2);
        let bare = std::fs::read(dir.path().join("bare.wav")).unwrap();
        assert_eq!((bare.len(), word(&bare, 40)), (head, 0));
        assert!(dir.path().join("cut.wav.part").exists());
        let file = std::fs::read(dir.path().join("voice-1.wav")).unwrap();
        assert_eq!((word(&file, 4), word(&file, 40)), (36 + 6, 6));
        assert_eq!(word(&file, 24), 96_000);
        assert_eq!(sample(&file, 1), -4_194_304);
        assert!(!open.exists());
        assert_eq!(
            std::fs::read(dir.path().join("voice-0.wav")).unwrap(),
            b"whole"
        );
        assert_eq!(mend(dir.path()).unwrap(), 0);
        assert!(mend(&dir.path().join("none")).is_err());
    }

    #[test]
    fn a_head_never_says_more_than_it_can() {
        assert_eq!(whole(10), 9);
        assert_eq!(whole(u64::from(u32::MAX) + 5), (u32::MAX - 44) / 3 * 3);
        assert_eq!(word(&head(48_000, u32::MAX), 4), u32::MAX);
    }
}
