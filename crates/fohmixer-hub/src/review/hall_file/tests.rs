use std::io::Cursor;

use fohmixer_proto::listen::FRAME;
use fohmixer_proto::review::{REVIEW_INDEX, Recording, ReviewEnd, ReviewSong};
use fohmixer_proto::volume::volume_of;
use serde_json::{Value, json};

use super::*;
use crate::review::opus_file::{OpusFile, PRE_SKIP};

pub(crate) const NAME: &str = "song-2026-12-27-091500123";

/// How loud the tone is at a moment.
fn tone(moment: usize) -> f64 {
    0.25 * (std::f64::consts::TAU * 1_000.0 * moment as f64 / 48_000.0).sin()
}

/// An Ogg Opus file of `ms` of the tone.
pub(crate) fn opus(ms: usize) -> Vec<u8> {
    let mut encoder = wstack_listen::encode::Encoder::new().unwrap();
    let mut file = OpusFile::new(Vec::new(), 7, PRE_SKIP, "test", "Song").unwrap();
    for frame in 0..ms / 20 {
        let samples: Vec<f32> = (0..FRAME * CHANNELS)
            .map(|n| tone(frame * FRAME + n / CHANNELS) as f32)
            .collect();
        file.push(encoder.encode(&samples).unwrap()).unwrap();
    }
    file.finish().unwrap()
}

/// The history of a song whose tapped track is the last on its way.
pub(crate) fn history(lines: &[Value]) -> String {
    let head = json!({"v": 1, "hub": "2.10.0", "started_ms": 1_798_362_900_123_u64,
        "song": {"number": 12, "name": "First Song", "start": 64.0},
        "mark": {"t": 0, "beat": 64.0, "tempo": 120.0, "playing": true},
        "path": [{"instance": "master", "track": "Band In", "volume": 0.85, "mute": false}],
        "tap": 0, "strips": []});
    let lines: Vec<String> = [head]
        .iter()
        .chain(lines)
        .map(|l| format!("{l}\n"))
        .collect();
    lines.concat()
}

fn step(t: u64, part: &str, v: &Value) -> Value {
    json!({"t": t, "c": [{"path": 0, "p": part, "v": v, "by": "live"}]})
}

/// Puts one recording, [`NAME`], into the folder `recordings`.
pub(crate) fn record(recordings: &Path, sound: &[u8], history: &str) {
    fs::create_dir(recordings).unwrap();
    fs::write(keep::path_of(recordings, NAME, keep::SOUND), sound).unwrap();
    fs::write(keep::path_of(recordings, NAME, keep::HISTORY), history).unwrap();
    let line = Recording {
        day: "2026-12-27".into(),
        file: NAME.into(),
        song: ReviewSong {
            number: 12,
            name: "First Song".into(),
            start: 64.0,
        },
        started_ms: 1_798_362_900_123,
        len_ms: 1_000,
        bytes: 1,
        gaps: None,
        ended: ReviewEnd::NextSong,
    };
    let line = serde_json::to_string(&line).unwrap();
    fs::write(recordings.join(REVIEW_INDEX), format!("{line}\n")).unwrap();
}

/// Writes such a file with this sound.
pub(crate) fn write_wav(path: &Path, samples: &[f32]) {
    let bytes = u32::try_from(samples.len() * 4).unwrap();
    let sound = samples.iter().flat_map(|sample| sample.to_le_bytes());
    fs::write(path, [wav_head(bytes), sound.collect()].concat()).unwrap();
}

/// A folder with one recording, and a maker of the hall's files over it.
struct Rig {
    _dir: tempfile::TempDir,
    recordings: PathBuf,
    maker: Maker,
}

impl Rig {
    fn new(sound: &[u8], history: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let recordings = dir.path().join("review");
        record(&recordings, sound, history);
        let maker = Maker::new(recordings.clone());
        Self {
            _dir: dir,
            recordings,
            maker,
        }
    }

    fn make(&self, run: u64, now_ms: i64) -> anyhow::Result<Ready> {
        self.maker.want(run);
        self.maker.make(NAME, run, now_ms)
    }

    /// The names in the hall's folder.
    fn files(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(&self.maker.dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

/// The left and the right samples of a WAV file, its head checked.
fn read_wav(path: &Path) -> (Vec<f32>, Vec<f32>) {
    let bytes = fs::read(path).unwrap();
    let u32_at = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    let u16_at = |at: usize| u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap());
    assert_eq!(
        (&bytes[..4], &bytes[8..16]),
        (&b"RIFF"[..], &b"WAVEfmt "[..])
    );
    assert_eq!(u32_at(4) as usize, bytes.len() - 8);
    // IEEE float, stereo, 48 kHz, 8 bytes a moment, 32 bits.
    assert_eq!((u32_at(16), u16_at(20), u16_at(22)), (16, 3, 2));
    assert_eq!((u32_at(24), u32_at(28)), (48_000, 384_000));
    assert_eq!((u16_at(32), u16_at(34)), (8, 32));
    let sound = bytes.len() - 56;
    assert_eq!((&bytes[36..40], u32_at(40)), (&b"fact"[..], 4));
    assert_eq!(u32_at(44) as usize, sound / 8);
    assert_eq!((&bytes[48..52], u32_at(52) as usize), (&b"data"[..], sound));
    let (samples, _) = bytes[56..].as_chunks::<4>();
    let samples: Vec<f32> = samples.iter().map(|b| f32::from_le_bytes(*b)).collect();
    let side = |of: usize| samples.iter().skip(of).step_by(2).copied().collect();
    (side(0), side(1))
}

/// How loud `from` ms to `to` ms is against the tone.
fn level(samples: &[f32], from: usize, to: usize) -> f64 {
    let some = &samples[from * 48..to * 48];
    let power: f64 = some.iter().map(|s| f64::from(*s).powi(2)).sum();
    (power / some.len() as f64 * 2.0).sqrt() / 0.25
}

fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 0.02, "{a} is not {b}");
}

#[test]
fn the_hall_gets_the_recordings_sound_at_its_time() {
    let rig = Rig::new(&opus(1_000), &history(&[]));
    let ready = rig.make(1, 1_700_000_000_000).unwrap();
    // The encoder's delay is left out: 120 moments of its last packet.
    assert_eq!(ready.len_ms, 997);
    assert!(ready.path.is_absolute());
    assert_eq!(ready.path.parent().unwrap().file_name().unwrap(), "hall");
    assert_eq!(rig.files(), ["hall-1700000000000.wav"]);
    let (left, right) = read_wav(&ready.path);
    assert_eq!(left.len(), 48_000 - 120);
    // Opus says the two sides nearly alike.
    let apart = left.iter().zip(&right).map(|(l, r)| (l - r).abs());
    assert!(apart.fold(0.0, f32::max) < 0.01);
    close(level(&left, 100, 900), 1.0);
    // Not shifted: the same tone at the same moment.
    let off = |n: usize| (f64::from(left[n]) - tone(n)).abs();
    let worst = (24_000..28_800).map(off).fold(0.0, f64::max);
    assert!(worst < 0.03, "{worst}");
}

#[test]
fn each_moment_is_as_loud_as_it_was_in_the_hall() {
    let lines = [
        step(200, "volume", &json!(volume_of(-12.0))),
        step(400, "volume", &json!(volume_of(6.0))),
        step(600, "mute", &json!(true)),
        step(800, "mute", &json!(false)),
    ];
    let rig = Rig::new(&opus(1_000), &history(&lines));
    let (left, _) = read_wav(&rig.make(1, 1).unwrap().path);
    close(level(&left, 100, 200), 1.0);
    // It follows within some 100 ms.
    close(level(&left, 300, 400), 0.2512);
    close(level(&left, 500, 600), 1.9953);
    assert!(level(&left, 750, 800) < 1e-3);
    close(level(&left, 900, 980), 1.9953);
    // 15 ms after a step, 1/e of it is left.
    let gain = Heard::stood(&History::read(&history(&lines[2..3])).unwrap());
    let mut gain = Gain::new(&gain);
    let at: Vec<f64> = (0..48 * 700).map(|n| gain.at(n)).collect();
    assert_eq!(at[48 * 600 - 1], 1.0);
    assert!(at[48 * 600] < 1.0);
    let falls = |pair: &[f64]| pair[0] > pair[1] && pair[1] > 0.0;
    assert!(at[48 * 600 - 1..48 * 615].windows(2).all(falls));
    let fifteen = at[48 * 615 - 1];
    assert!((fifteen - (-1.0_f64).exp()).abs() < 1e-6, "{fifteen}");
}

#[test]
fn a_song_that_begins_muted_begins_silent() {
    let muted = history(&[]).replacen("\"mute\":false", "\"mute\":true", 1);
    let rig = Rig::new(&opus(100), &muted);
    let (left, _) = read_wav(&rig.make(1, 1).unwrap().path);
    assert!(left.iter().all(|s| *s == 0.0));
}

#[test]
fn a_file_cut_off_by_a_crash_plays_to_its_last_whole_page() {
    let whole = opus(2_500);
    for lost in [1, 60, 5_000] {
        let rig = Rig::new(&whole[..whole.len() - lost], &history(&[]));
        assert_eq!(rig.make(1, 1).unwrap().len_ms, 1_997, "{lost} bytes lost");
    }
}

/// A file on a disk that fails once `left` bytes were read.
struct Worn {
    file: Cursor<Vec<u8>>,
    left: usize,
}

impl Read for Worn {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.left == 0 {
            return Err(io::Error::other("the disk"));
        }
        let most = buf.len().min(self.left);
        let read = self.file.read(&mut buf[..most])?;
        self.left -= read;
        Ok(read)
    }
}

impl Seek for Worn {
    fn seek(&mut self, to: io::SeekFrom) -> io::Result<u64> {
        self.file.seek(to)
    }
}

#[test]
fn a_disk_that_fails_in_the_middle_is_no_end_of_the_song() {
    let sound = opus(2_500);
    let left = sound.len() / 2;
    let file = Cursor::new(sound);
    let heard = Heard::stood(&History::read(&history(&[])).unwrap());
    let mut wav = Wav::new(Cursor::new(Vec::new()), u64::MAX).unwrap();
    let error = decode(Worn { file, left }, &heard, &mut wav, || true).unwrap_err();
    assert_eq!(error.to_string(), "its sound is broken");
}

#[test]
fn the_file_before_goes_and_nothing_that_is_not_ours() {
    let rig = Rig::new(&opus(100), &history(&[]));
    rig.maker.clear();
    let first = rig.make(1, 5).unwrap();
    let others = [
        "hall-5.wav.bak",
        "hall-.wav",
        "hall-5a.wav",
        "hall.wav",
        "song.wav.asd",
    ];
    for name in others.iter().chain(&["hall-5.wav.asd"]) {
        fs::write(rig.maker.dir.join(name), "x").unwrap();
    }
    let second = rig.make(2, 6).unwrap();
    assert!(!first.path.exists());
    let mut left: Vec<&str> = others.to_vec();
    left.push("hall-6.wav");
    left.sort_unstable();
    assert_eq!(rig.files(), left);
    fs::write(second.path.with_extension("wav.asd"), "x").unwrap();
    rig.maker.clear();
    left.retain(|name| *name != "hall-6.wav");
    assert_eq!(rig.files(), left);
}

#[test]
fn a_run_no_longer_wanted_leaves_no_file() {
    let rig = Rig::new(&opus(100), &history(&[]));
    rig.maker.want(2);
    let error = rig.maker.make(NAME, 1, 5).unwrap_err();
    assert_eq!(error.to_string(), "it is no longer wanted");
    assert!(rig.files().is_empty());
}

#[test]
fn what_cannot_be_made_is_said_and_leaves_no_file() {
    let rig = Rig::new(b"no sound at all", &history(&[]));
    rig.maker.want(1);
    let why = |name: &str| format!("{:#}", rig.maker.make(name, 1, 5).unwrap_err());
    assert!(
        why(NAME).starts_with("its sound is broken"),
        "{}",
        why(NAME)
    );
    assert!(rig.files().is_empty());
    for other in ["song-2026-12-27-091500124", "../review/song", "hall-5"] {
        assert_eq!(why(other), format!("no recording {other:?}"));
    }
    let sound = keep::path_of(&rig.recordings, NAME, keep::SOUND);
    let mut out = ogg::PacketWriter::new(Vec::new());
    out.write_packet(b"OggS".to_vec(), 7, ogg::PacketWriteEndInfo::EndStream, 0)
        .unwrap();
    fs::write(&sound, out.into_inner()).unwrap();
    assert_eq!(why(NAME), "no Opus sound");
    fs::remove_file(&sound).unwrap();
    assert!(why(NAME).starts_with("its sound: "));
    let history = keep::path_of(&rig.recordings, NAME, keep::HISTORY);
    fs::write(&history, "{}").unwrap();
    assert_eq!(why(NAME), "its history is none of ours");
    fs::remove_file(&history).unwrap();
    assert!(why(NAME).starts_with("its history: "));
}

#[test]
fn a_song_needs_its_room_and_two_gb_beside_it() {
    // Five minutes: 384 bytes a ms.
    let needed = 300_000 * 384 + 2_000_000_000;
    assert!(fits(needed, 300_000));
    assert!(!fits(needed - 1, 300_000));
}

#[test]
fn a_sound_longer_than_a_wav_file_can_say_is_refused() {
    // The largest whole file its 32 bits can say, less its 56 bytes of head.
    assert_eq!(MOST, 4_294_967_239);
    let mut wav = Wav::new(Cursor::new(Vec::new()), 8).unwrap();
    wav.sample(0.5).unwrap();
    wav.sample(-0.5).unwrap();
    let error = wav.sample(0.5).unwrap_err();
    assert_eq!(error.to_string(), "too long for a WAV file");
}

#[test]
fn the_pre_skip_is_the_heads_own() {
    assert_eq!(pre_skip(b"OpusHead\x01\x02\x38\x01"), Some(312));
    assert_eq!(pre_skip(b"OpusHead\x01\x02\x38"), None);
    assert_eq!(pre_skip(b"OpusTags\x01\x02\x38\x01"), None);
}

#[test]
fn a_file_is_read_back_from_a_place_in_pieces_of_a_tenth_of_a_second() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("hall-1.wav");
    let samples: Vec<f32> = (0..150 * 48 * CHANNELS).map(|n| n as f32).collect();
    write_wav(&path, &samples);
    let pieces = |at_ms: u64| {
        let mut sound = Sound::open(&path, at_ms).unwrap();
        let mut pieces = Vec::new();
        loop {
            let piece = sound.piece().unwrap();
            if piece.is_empty() {
                return pieces;
            }
            pieces.push(piece);
        }
    };
    let whole = pieces(0);
    assert_eq!(
        whole.iter().map(Vec::len).collect::<Vec<_>>(),
        [9_600, 4_800]
    );
    assert!(whole.concat() == samples);
    assert!(pieces(20).concat() == samples[20 * 48 * CHANNELS..]);
    assert!(pieces(1_000).is_empty(), "behind its end");
    assert!(Sound::open(&dir.path().join("none.wav"), 0).is_err());
}
