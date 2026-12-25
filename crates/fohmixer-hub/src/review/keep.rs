//! What is kept of the recordings (#320): the folder's files, which days go
//! (by age, then by size, the oldest first), and the index
//! (`recordings.jsonl`). Only files the hub names itself ([`name_of`]) are
//! seen here: anything else in the folder is never read or deleted.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use fohmixer_proto::review::{REVIEW_INDEX, Recording, ReviewEnd, ReviewHead};
use time::OffsetDateTime;

use super::opus_file::{last_granule, len_ms};
use crate::day_files::{UtcDate, expired, last_byte, needs_newline, parse_ymd, ymd};

/// The files' names begin with it.
pub const STEM: &str = "song";
/// The sound's and the history's endings.
pub const SOUND: &str = "opus";
pub const HISTORY: &str = "jsonl";
/// How much of a cut off file's end is read for its last page: a few
/// seconds of sound.
const TAIL: u64 = 256 * 1024;

/// The name of the files started at `started_ms` (UTC):
/// `song-2026-12-27-101500123`.
pub fn name_of(started_ms: u64) -> String {
    let at = OffsetDateTime::from_unix_timestamp_nanos(i128::from(started_ms) * 1_000_000)
        .unwrap_or(OffsetDateTime::UNIX_EPOCH);
    format!(
        "{STEM}-{}-{:02}{:02}{:02}{:03}",
        ymd(at.date()),
        at.hour(),
        at.minute(),
        at.second(),
        at.millisecond()
    )
}

/// The day in a name of [`name_of`]; none for any other name.
pub fn day_of(name: &str) -> Option<UtcDate> {
    let (day, time) = name
        .strip_prefix(STEM)?
        .strip_prefix('-')?
        .split_at_checked(10)?;
    let time = time.strip_prefix('-')?;
    let ours = time.len() == 9 && time.bytes().all(|b| b.is_ascii_digit());
    parse_ymd(day).filter(|_| ours)
}

/// A recording's two files: their day and size together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stored {
    pub day: UtcDate,
    pub bytes: u64,
}

/// The days whose recordings go on `today`: those over `keep_days` old, and
/// from the newest day back every one past `max_bytes`; never today's.
pub fn gone(
    stored: impl IntoIterator<Item = Stored>,
    today: UtcDate,
    keep_days: i64,
    max_bytes: u64,
) -> BTreeSet<UtcDate> {
    let mut days: BTreeMap<UtcDate, u64> = BTreeMap::new();
    for one in stored {
        *days.entry(one.day).or_insert(0) += one.bytes;
    }
    let mut used = 0;
    days.into_iter()
        .rev()
        .filter(|(day, bytes)| {
            used += bytes;
            *day < today && (used > max_bytes || expired(*day, today, keep_days))
        })
        .map(|(day, _)| day)
        .collect()
}

/// The recordings in `dir`, by name.
pub fn stored(dir: &Path) -> io::Result<BTreeMap<String, Stored>> {
    let mut found: BTreeMap<String, Stored> = BTreeMap::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let file = entry.file_name();
        let Some((name, SOUND | HISTORY)) = file.to_str().and_then(|f| f.rsplit_once('.')) else {
            continue;
        };
        let Some(day) = day_of(name) else {
            continue;
        };
        let bytes = entry.metadata()?.len();
        found
            .entry(name.to_string())
            .or_insert(Stored { day, bytes: 0 })
            .bytes += bytes;
    }
    Ok(found)
}

/// One of a recording's files.
pub fn path_of(dir: &Path, name: &str, ending: &str) -> PathBuf {
    dir.join(format!("{name}.{ending}"))
}

/// Deletes a recording's files; whether none is there any more. One that
/// cannot be deleted (a player or a backup holds it) stops nothing: the next
/// sweep tries again.
pub fn remove(dir: &Path, name: &str) -> bool {
    let mut gone = true;
    for ending in [SOUND, HISTORY] {
        match std::fs::remove_file(path_of(dir, name, ending)) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => {
                tracing::warn!(file = %name, ending, error = %e, "review: a recording's file cannot be deleted");
                gone = false;
            }
        }
    }
    gone
}

/// The index (a line that is torn or does not parse is left out).
pub fn index(dir: &Path) -> io::Result<Vec<Recording>> {
    match std::fs::read(dir.join(REVIEW_INDEX)) {
        Ok(bytes) => Ok(bytes
            .split(|b| *b == b'\n')
            .filter_map(|line| serde_json::from_slice(line).ok())
            .collect()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

/// One line more in the index, on a line of its own after a torn one.
pub fn append(dir: &Path, recording: &Recording) -> io::Result<()> {
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .append(true)
        .open(dir.join(REVIEW_INDEX))?;
    let size = file.metadata()?.len();
    let mut line = Vec::new();
    if needs_newline(last_byte(&mut file, size)?) {
        line.push(b'\n');
    }
    line.extend(serde_json::to_vec(recording)?);
    line.push(b'\n');
    file.write_all(&line)
}

/// Writes the whole index.
pub fn write_index(dir: &Path, recordings: &[Recording]) -> io::Result<()> {
    let mut text = String::new();
    for recording in recordings {
        text += &serde_json::to_string(recording)?;
        text.push('\n');
    }
    crate::atomic_write(&dir.join(REVIEW_INDEX), &text)
}

/// A file no index names: the hub went down while it wrote it. Its song and
/// start from its history's first line, its length from its last whole page;
/// none when either cannot be read.
pub fn recovered(dir: &Path, name: &str, stored: Stored, pre_skip: u16) -> Option<Recording> {
    let history = std::fs::File::open(path_of(dir, name, HISTORY)).ok()?;
    let mut line = Vec::new();
    BufReader::new(history).read_until(b'\n', &mut line).ok()?;
    let head: ReviewHead = serde_json::from_slice(&line).ok()?;
    let granule = last_granule(&tail(&path_of(dir, name, SOUND)).ok()?)?;
    Some(Recording {
        day: ymd(stored.day),
        file: name.to_string(),
        song: head.song,
        started_ms: head.started_ms,
        len_ms: len_ms(granule, pre_skip),
        bytes: stored.bytes,
        gaps: None,
        ended: ReviewEnd::CutOff,
    })
}

/// The end of a file, at most [`TAIL`] bytes.
fn tail(path: &Path) -> io::Result<Vec<u8>> {
    let mut file = std::fs::File::open(path)?;
    let len = file.metadata()?.len();
    file.seek(SeekFrom::Start(len.saturating_sub(TAIL)))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Brings the folder in order: the days past their age or the size go, the
/// index names what is there, and at the hub's start (`pre_skip`: no file is
/// being written) a file a crash left out of it is added. How many
/// recordings stay, and their bytes.
pub fn sweep(
    dir: &Path,
    today: UtcDate,
    (keep_days, max_bytes): (i64, u64),
    pre_skip: Option<u16>,
) -> io::Result<(u64, u64)> {
    let mut kept = stored(dir)?;
    let old = gone(kept.values().copied(), today, keep_days, max_bytes);
    kept.retain(|name, s| {
        let goes = old.contains(&s.day) && remove(dir, name);
        if goes {
            tracing::info!(file = %name, "review: an old recording deleted");
        }
        !goes
    });
    let before = index(dir)?;
    let mut now: Vec<Recording> = before
        .iter()
        .filter(|r| kept.contains_key(&r.file))
        .cloned()
        .collect();
    if let Some(pre_skip) = pre_skip {
        let known: BTreeSet<&str> = before.iter().map(|r| r.file.as_str()).collect();
        for (name, one) in kept
            .iter()
            .filter(|(name, _)| !known.contains(name.as_str()))
        {
            match recovered(dir, name, *one, pre_skip) {
                Some(recording) => now.push(recording),
                None => {
                    tracing::warn!(file = %name, "review: a recording the hub left cannot be read; not in the index");
                }
            }
        }
        now.sort_by_key(|r| r.started_ms);
    }
    if now != before {
        write_index(dir, &now)?;
    }
    let bytes = kept.values().map(|s| s.bytes).sum();
    Ok((u64::try_from(kept.len()).unwrap_or(u64::MAX), bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::review::opus_file::OpusFile;
    use fohmixer_proto::review::{ReviewMark, ReviewSong};

    fn day(text: &str) -> UtcDate {
        parse_ymd(text).unwrap()
    }

    fn of(text: &str, bytes: u64) -> Stored {
        Stored {
            day: day(text),
            bytes,
        }
    }

    fn days(list: &[&str]) -> BTreeSet<UtcDate> {
        list.iter().map(|d| day(d)).collect()
    }

    #[test]
    fn a_name_is_its_start_and_reads_back_as_its_day() {
        // 2026-12-27 10:15:00.123 UTC.
        let name = name_of(1_798_366_500_123);
        assert_eq!(name, "song-2026-12-27-101500123");
        assert_eq!(day_of(&name), Some(day("2026-12-27")));
        for other in [
            "song-2026-12-27",
            "song-2026-12-27-10150012",
            "song-2026-12-27-1015001234",
            "song-2026-12-27-10150012x",
            "song-2026-13-27-101500123",
            "pa_2026-12-27-101500123",
            "my-2026-12-27-101500123",
            "song-2026-12-27x101500123",
            "song-",
        ] {
            assert_eq!(day_of(other), None, "{other}");
        }
    }

    #[test]
    fn a_day_past_its_age_goes() {
        let all = [
            of("2025-12-26", 1),
            of("2025-12-27", 1),
            of("2026-12-27", 1),
        ];
        assert_eq!(
            gone(all, day("2026-12-27"), 365, 100),
            days(&["2025-12-26"])
        );
    }

    #[test]
    fn the_oldest_days_past_the_size_go_and_never_todays() {
        let all = [
            of("2026-12-20", 10),
            of("2026-12-24", 10),
            of("2026-12-26", 6),
            of("2026-12-26", 4),
            of("2026-12-27", 10),
        ];
        let today = day("2026-12-27");
        assert_eq!(gone(all, today, 365, 40), days(&[]));
        assert_eq!(gone(all, today, 365, 39), days(&["2026-12-20"]));
        assert_eq!(
            gone(all, today, 365, 29),
            days(&["2026-12-20", "2026-12-24"])
        );
        assert_eq!(
            gone(all, today, 365, 0),
            days(&["2026-12-20", "2026-12-24", "2026-12-26"])
        );
    }

    fn write(dir: &Path, started_ms: u64, seconds: u64) -> String {
        let name = name_of(started_ms);
        let mut sound = OpusFile::new(
            std::fs::File::create(path_of(dir, &name, SOUND)).unwrap(),
            1,
            0,
            "v",
            "t",
        )
        .unwrap();
        for _ in 0..seconds * 50 {
            sound.push(vec![0xFC; 100]).unwrap();
        }
        sound.finish().unwrap();
        let head = ReviewHead {
            v: 1,
            hub: "1".into(),
            started_ms,
            song: song(),
            mark: ReviewMark {
                t: 0,
                beat: None,
                tempo: None,
                playing: false,
                jump: false,
            },
            path: Vec::new(),
            tap: 0,
            strips: Vec::new(),
        };
        let line = serde_json::to_string(&head).unwrap();
        std::fs::write(path_of(dir, &name, HISTORY), format!("{line}\n{{\"t\":2")).unwrap();
        name
    }

    fn song() -> ReviewSong {
        ReviewSong {
            number: 12,
            name: "First Song".into(),
            start: 64.0,
        }
    }

    const DAY_MS: u64 = 86_400_000;
    const NOON: u64 = 1_798_372_800_000;

    #[test]
    fn a_sweep_deletes_the_old_days_and_the_index_names_what_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        let (old, new) = (write(dir, NOON - 3 * DAY_MS, 1), write(dir, NOON, 2));
        std::fs::write(dir.join("notes.jsonl"), "mine").unwrap();
        std::fs::write(dir.join("song-2020-01-01-000000000.txt"), "mine").unwrap();
        let today = day("2026-12-27");
        // The start: a crash left both out of the index.
        let (files, bytes) = sweep(dir, today, (365, u64::MAX), Some(0)).unwrap();
        assert_eq!(files, 2);
        let size = |name: &str| {
            let len = |ending| std::fs::metadata(path_of(dir, name, ending)).unwrap().len();
            len(SOUND) + len(HISTORY)
        };
        assert_eq!(bytes, size(&old) + size(&new));
        let listed = index(dir).unwrap();
        assert_eq!(
            listed.iter().map(|r| r.file.clone()).collect::<Vec<_>>(),
            [old.clone(), new.clone()]
        );
        let one = &listed[1];
        assert_eq!(
            (one.day.as_str(), one.len_ms, one.bytes, one.gaps, one.ended),
            ("2026-12-27", 2000, size(&new), None, ReviewEnd::CutOff)
        );
        assert_eq!((one.started_ms, one.song.clone()), (NOON, song()));
        // The old day goes with its line; what is not ours stays.
        assert_eq!(
            sweep(dir, today, (2, u64::MAX), None).unwrap(),
            (1, size(&new))
        );
        assert!(!path_of(dir, &old, SOUND).exists());
        assert!(!path_of(dir, &old, HISTORY).exists());
        assert_eq!(index(dir).unwrap().len(), 1);
        assert_eq!(index(dir).unwrap()[0].file, new);
        assert!(dir.join("notes.jsonl").exists());
        assert!(dir.join("song-2020-01-01-000000000.txt").exists());
    }

    #[test]
    fn while_the_hub_runs_a_file_it_writes_is_no_crashs() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), NOON, 1);
        let today = day("2026-12-27");
        assert_eq!(
            sweep(dir.path(), today, (365, u64::MAX), None).unwrap().0,
            1
        );
        assert_eq!(index(dir.path()).unwrap(), []);
    }

    #[test]
    fn a_recording_without_a_first_line_is_left_out_of_the_index() {
        let dir = tempfile::tempdir().unwrap();
        let name = write(dir.path(), NOON, 1);
        std::fs::write(path_of(dir.path(), &name, HISTORY), "").unwrap();
        let today = day("2026-12-27");
        assert_eq!(
            sweep(dir.path(), today, (365, u64::MAX), Some(0))
                .unwrap()
                .0,
            1
        );
        assert_eq!(index(dir.path()).unwrap(), []);
        assert!(!dir.path().join(REVIEW_INDEX).exists(), "nothing to say");
    }

    #[test]
    fn a_file_that_cannot_be_deleted_stops_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        let names = [NOON - 4 * DAY_MS, NOON - 3 * DAY_MS, NOON].map(|at| write(dir, at, 1));
        // A folder in a sound file's place: no file to delete.
        std::fs::remove_file(path_of(dir, &names[0], SOUND)).unwrap();
        std::fs::create_dir(path_of(dir, &names[0], SOUND)).unwrap();
        let today = day("2026-12-27");
        assert_eq!(sweep(dir, today, (2, u64::MAX), None).unwrap().0, 2);
        assert!(
            !path_of(dir, &names[1], SOUND).exists(),
            "the next one goes"
        );
        assert!(path_of(dir, &names[2], SOUND).exists());
        assert!(!remove(dir, &names[0]), "still there");
        assert!(remove(dir, "song-2020-01-01-000000000"), "none there");
    }

    #[test]
    fn an_index_that_cannot_be_read_is_an_error_and_none_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(index(dir.path()).unwrap(), []);
        std::fs::create_dir(dir.path().join(REVIEW_INDEX)).unwrap();
        assert!(index(dir.path()).is_err());
    }

    #[test]
    fn a_torn_line_costs_only_itself() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        let name = write(dir, NOON, 1);
        let history = path_of(dir, &name, HISTORY);
        let mut bytes = std::fs::read(&history).unwrap();
        // Cut inside a letter of two bytes, as a crash may leave it.
        bytes.extend("\n{\"t\":4,\"c\":\"\u{e1}".as_bytes());
        bytes.pop();
        std::fs::write(&history, &bytes).unwrap();
        let today = day("2026-12-27");
        sweep(dir, today, (365, u64::MAX), Some(0)).unwrap();
        let one = index(dir).unwrap();
        assert_eq!((one.len(), one[0].file.as_str()), (1, name.as_str()));
        let path = dir.join(REVIEW_INDEX);
        let whole = std::fs::read(&path).unwrap();
        std::fs::write(&path, [&whole, "{\"day\":\"\u{e1}".as_bytes()].concat()).unwrap();
        let torn = std::fs::read(&path).unwrap();
        std::fs::write(&path, &torn[..torn.len() - 1]).unwrap();
        assert_eq!(index(dir).unwrap(), one);
        append(dir, &one[0]).unwrap();
        append(dir, &one[0]).unwrap();
        assert_eq!(
            index(dir).unwrap(),
            [one.clone(), one.clone(), one].concat()
        );
        let lines = std::fs::read(&path).unwrap();
        assert_eq!(lines.split(|b| *b == b'\n').count(), 5, "no empty line");
    }

    #[test]
    fn the_tail_of_a_long_file_is_its_end() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x");
        let mut bytes = vec![0u8; usize::try_from(TAIL).unwrap()];
        bytes.extend([1, 2, 3]);
        std::fs::write(&path, &bytes).unwrap();
        assert_eq!(tail(&path).unwrap(), bytes[3..]);
        std::fs::write(&path, [1, 2, 3]).unwrap();
        assert_eq!(tail(&path).unwrap(), [1, 2, 3]);
        assert_eq!(TAIL, 262_144);
    }
}
