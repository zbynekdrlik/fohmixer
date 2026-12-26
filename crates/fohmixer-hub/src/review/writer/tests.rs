use super::*;
use fohmixer_proto::review::{REVIEW_INDEX, ReviewMark, ReviewSong};
use serde_json::Value;

use crate::review::keep::index;
use crate::review::opus_file::last_granule;

/// 2026-12-27 10:15:00.123 UTC.
const AT: u64 = 1_798_366_500_123;
const NAME: &str = "song-2026-12-27-101500123";

fn head() -> Box<ReviewHead> {
    Box::new(ReviewHead {
        v: 1,
        hub: "2.1.0".into(),
        started_ms: AT,
        song: ReviewSong {
            number: 12,
            name: "First Song".into(),
            start: 64.0,
        },
        mark: ReviewMark {
            t: 0,
            beat: Some(64.0),
            tempo: Some(120.0),
            playing: true,
            jump: false,
        },
        path: Vec::new(),
        tap: 0,
        strips: Vec::new(),
    })
}

struct Desk {
    dir: tempfile::TempDir,
    writer: Writer,
    shared: Arc<Shared>,
    records: Receiver<Value>,
    t0: Instant,
}

/// A writer on a folder of its own that keeps `keep_days` days and needs
/// `min_free` bytes.
fn desk(keep_days: i64, min_free: u64) -> Desk {
    let dir = tempfile::tempdir().unwrap();
    let shared = Arc::new(Shared::default());
    let (events, records) = EventLog::channel(64);
    let limits = Limits {
        keep_days,
        max_bytes: u64::MAX,
        min_free_bytes: min_free,
    };
    let writer = Writer::new(
        dir.path().join("review"),
        limits,
        120,
        Arc::clone(&shared),
        events,
    );
    Desk {
        dir,
        writer,
        shared,
        records,
        t0: Instant::now(),
    }
}

impl Desk {
    fn folder(&self) -> PathBuf {
        self.dir.path().join("review")
    }

    fn at(&self, ms: u64) -> Instant {
        self.t0 + Duration::from_millis(ms)
    }

    fn open(&mut self) {
        self.writer.look_if_due(self.t0);
        self.writer.take(Order::Open {
            name: NAME.into(),
            started: self.t0,
            head: head(),
        });
    }

    /// `count` packets that came `ms` after the start.
    fn sound(&mut self, ms: u64, count: usize, lost: u64) {
        let at = self.at(ms);
        self.writer.take(Order::Sound {
            at,
            packets: vec![Packet::of(vec![0xFC, 1, 2], &[0.5, -0.5]); count],
            lost,
        });
    }

    fn close(&mut self, ms: u64, ended: ReviewEnd) {
        let at = self.at(ms);
        self.writer.take(Order::Close { at, ended });
    }

    fn steps(&self) -> Vec<Value> {
        std::iter::from_fn(|| self.records.try_recv().ok()).collect()
    }
}

/// Every packet of a sound file after its two heads.
fn packets(path: &std::path::Path) -> Vec<Vec<u8>> {
    let mut reader = ogg::PacketReader::new(File::open(path).unwrap());
    std::iter::from_fn(|| reader.read_packet().unwrap())
        .skip(2)
        .map(|p| p.data)
        .collect()
}

#[test]
fn a_song_is_two_files_and_a_line_in_the_index() {
    let mut desk = desk(365, 0);
    desk.open();
    let writing = desk.shared.get().writing.clone().unwrap();
    assert_eq!(
        (writing.file.as_str(), writing.song.as_str()),
        (NAME, "012 First Song")
    );
    // The first sound after 60 ms, then a hole of a second, with 3 lost.
    desk.sound(80, 1, 0);
    desk.sound(100, 1, 0);
    desk.writer.take(Order::Line("{\"t\":200}".into()));
    desk.sound(1_120, 1, 3);
    let writing = desk.shared.get().writing.clone().unwrap();
    let mut gaps = ReviewGaps {
        lead_ms: 60,
        holes: 0,
        hole_ms: 0,
        dropped: 3,
    };
    // The last one waits: is its sound late or lost?
    assert_eq!((writing.len_ms, writing.gaps), (120, gaps));
    desk.close(1_130, ReviewEnd::NextSong);
    (gaps.holes, gaps.hole_ms) = (1, 1_000);
    assert_eq!(desk.shared.get().writing, None);

    let sound = path_of(&desk.folder(), NAME, SOUND);
    let packets = packets(&sound);
    assert_eq!(packets.len(), 56);
    let silent = |p: &Vec<u8>| p == &SILENCE;
    assert!(packets[..3].iter().all(silent));
    assert!(packets[3..5].iter().all(|p| !silent(p)));
    assert!(packets[5..55].iter().all(silent));
    assert!(!silent(&packets[55]));
    let history = std::fs::read_to_string(path_of(&desk.folder(), NAME, HISTORY)).unwrap();
    let lines: Vec<&str> = history.lines().collect();
    assert_eq!(
        serde_json::from_str::<ReviewHead>(lines[0]).unwrap(),
        *head()
    );
    // The hole where it stands, and how loud each second is: two packets
    // of -6 dB in the first, one in the last six.
    assert_eq!(
        lines[1..],
        [
            r#"{"t":200}"#,
            r#"{"t":100,"hole_ms":1000}"#,
            r#"{"t":1000,"rms":-20.0}"#,
            r#"{"t":1120,"rms":-13.8}"#,
        ]
    );

    let bytes = std::fs::metadata(&sound).unwrap().len() + history.len() as u64;
    assert_eq!(
        index(&desk.folder()).unwrap(),
        [Recording {
            day: "2026-12-27".into(),
            file: NAME.into(),
            song: head().song,
            started_ms: AT,
            len_ms: 1_120,
            bytes,
            gaps: Some(gaps),
            ended: ReviewEnd::NextSong,
        }]
    );
    let disk = desk.shared.get().clone();
    assert_eq!((disk.files, disk.used_bytes), (1, bytes));
    let steps = desk.steps();
    assert_eq!(steps[0]["step"], "start");
    assert_eq!(steps[0]["song"], "012 First Song");
    let end = &steps[1];
    assert_eq!(
        (&end["step"], &end["ended"], &end["holes"], &end["dropped"]),
        (&json!("end"), &json!("next_song"), &json!(1), &json!(3))
    );
    assert_eq!(steps.len(), 2);
}

#[test]
fn a_file_whose_sound_ended_before_it_is_silent_to_its_end() {
    let mut desk = desk(365, 0);
    desk.open();
    desk.sound(20, 1, 0);
    desk.close(1_020, ReviewEnd::NoSong);
    let one = &index(&desk.folder()).unwrap()[0];
    let gaps = one.gaps.unwrap();
    assert_eq!(
        (one.len_ms, gaps.lead_ms, gaps.holes, gaps.hole_ms),
        (1_020, 0, 1, 1_000)
    );
}

#[test]
fn sound_still_on_its_way_at_a_files_end_is_no_hole() {
    let mut desk = desk(365, 0);
    desk.open();
    desk.sound(20, 1, 0);
    desk.close(1_000, ReviewEnd::NextSong);
    let one = &index(&desk.folder()).unwrap()[0];
    assert_eq!((one.len_ms, one.gaps), (1_000, Some(ReviewGaps::default())));
    let history = std::fs::read_to_string(path_of(&desk.folder(), NAME, HISTORY)).unwrap();
    assert!(!history.contains("hole_ms"), "{history}");
}

#[test]
fn a_file_without_any_sound_is_all_lead() {
    let mut desk = desk(365, 0);
    desk.open();
    desk.close(400, ReviewEnd::HubStopped);
    let one = &index(&desk.folder()).unwrap()[0];
    let gaps = one.gaps.unwrap();
    assert_eq!((one.len_ms, gaps.lead_ms, gaps.holes), (400, 400, 0));
}

#[test]
fn packets_ahead_of_the_clock_are_left_out_and_counted() {
    let mut desk = desk(365, 0);
    desk.open();
    // What the device had caught before the start is no loss.
    desk.sound(20, 11, 0);
    desk.sound(1_020, 50, 0);
    let writing = desk.shared.get().writing.clone().unwrap();
    assert_eq!(
        (writing.len_ms, writing.gaps),
        (1_020, ReviewGaps::default())
    );
    desk.sound(1_040, 6, 0);
    let writing = desk.shared.get().writing.clone().unwrap();
    assert_eq!((writing.len_ms, writing.gaps.dropped), (1_040, 5));
}

#[test]
fn a_discarded_file_leaves_nothing() {
    let mut desk = desk(365, 0);
    desk.open();
    desk.steps();
    desk.writer.take(Order::Discard);
    assert_eq!(std::fs::read_dir(desk.folder()).unwrap().count(), 0);
    assert_eq!(desk.shared.get().writing, None);
    let step = desk.steps().remove(0);
    assert_eq!(
        (&step["step"], &step["file"]),
        (&json!("discard"), &json!(NAME))
    );
    // What still comes for it goes nowhere.
    desk.sound(20, 1, 0);
    desk.writer.take(Order::Line("x".into()));
    desk.close(20, ReviewEnd::NoSong);
    desk.writer.take(Order::Discard);
    assert_eq!(std::fs::read_dir(desk.folder()).unwrap().count(), 0);
    assert_eq!(desk.shared.get().failures, 0);
}

#[test]
fn a_hub_that_went_down_leaves_a_file_the_next_start_lists() {
    let mut desk = desk(365, 0);
    desk.open();
    desk.sound(1_100, 55, 0);
    desk.sound(2_100, 50, 0);
    let limits = desk.writer.limits;
    drop(desk.writer.open.take());
    let bytes = std::fs::read(path_of(&desk.folder(), NAME, SOUND)).unwrap();
    assert_eq!(
        last_granule(&bytes),
        Some(100 * 960),
        "two seconds are there"
    );
    let (events, _records) = EventLog::channel(8);
    let mut next = Writer::new(desk.folder(), limits, 120, Arc::clone(&desk.shared), events);
    next.look_if_due(Instant::now());
    let one = &index(&desk.folder()).unwrap()[0];
    assert_eq!(
        (one.file.as_str(), one.len_ms, one.ended),
        (NAME, 1_997, ReviewEnd::CutOff)
    );
}

#[test]
fn a_disk_with_too_little_room_is_one_record_until_it_has_room_again() {
    let mut desk = desk(365, u64::MAX);
    assert_eq!(
        desk.shared.get().shut(),
        Some("the recordings' disk is not read yet")
    );
    desk.writer.look_if_due(desk.t0);
    let problem = too_full(0, u64::MAX).unwrap();
    assert_eq!(desk.shared.get().shut(), Some(problem.as_str()));
    assert!(desk.shared.get().free_bytes.unwrap() > 0);
    desk.writer.look_if_due(desk.at(10_000));
    assert_eq!(desk.steps().len(), 1);
    // Read only every ten seconds.
    desk.writer.limits.min_free_bytes = 0;
    desk.writer.look_if_due(desk.at(19_999));
    assert!(desk.shared.get().shut().is_some());
    desk.writer.look_if_due(desk.at(20_000));
    assert_eq!(desk.shared.get().shut(), None);
    let steps = desk.steps();
    assert_eq!(
        (&steps[0]["step"], &steps[0]["problem"]),
        (&json!("disk"), &Value::Null)
    );
    assert_eq!(
        (LOOK, AGAIN),
        (Duration::from_secs(10), Duration::from_secs(60))
    );
}

#[test]
fn what_is_too_old_goes_on_a_new_day() {
    let mut desk = desk(30, 0);
    desk.writer.look_if_due(desk.t0);
    let old = path_of(&desk.folder(), "song-2020-01-01-000000000", SOUND);
    std::fs::write(&old, b"x").unwrap();
    desk.writer.look_if_due(desk.at(10_000));
    assert!(old.exists(), "the folder was read today");
    desk.writer.swept = Some(date_of(0));
    desk.writer.look_if_due(desk.at(20_000));
    assert!(!old.exists());
}

#[test]
fn a_disk_is_too_full_under_its_limit_only() {
    assert_eq!(too_full(20 * GB, 20 * GB), None);
    assert_eq!(
        too_full(20 * GB - 1, 20 * GB).as_deref(),
        Some("less than 20 GB free on the recordings' disk")
    );
    assert_eq!(GB, 1_000_000_000);
}

#[test]
fn a_close_that_fails_opens_no_next_file_until_the_disk_works() {
    let mut desk = desk(365, 0);
    desk.open();
    desk.sound(1_100, 55, 0);
    desk.sound(2_100, 50, 0);
    // The index cannot be written.
    let index_file = desk.folder().join(REVIEW_INDEX);
    std::fs::create_dir(&index_file).unwrap();
    desk.close(2_100, ReviewEnd::NextSong);
    let next = "song-2026-12-27-101502223";
    let open = |desk: &mut Desk| {
        desk.writer.take(Order::Open {
            name: next.into(),
            started: desk.t0,
            head: head(),
        });
    };
    open(&mut desk);
    assert!(desk.writer.open.is_none());
    assert!(!path_of(&desk.folder(), next, SOUND).exists());
    assert_eq!(desk.shared.get().failures, 1, "the close's only");
    assert!(desk.shared.get().shut().is_some());
    // Repaired: the file that was closed is in the index, the next opens.
    std::fs::remove_dir(&index_file).unwrap();
    desk.writer.looked = Some(desk.t0);
    let failed = desk.writer.failed.unwrap();
    desk.writer.look_if_due(failed + AGAIN);
    let one = &index(&desk.folder()).unwrap()[0];
    assert_eq!((one.file.as_str(), one.ended), (NAME, ReviewEnd::CutOff));
    assert_eq!(desk.shared.get().shut(), None);
    open(&mut desk);
    assert!(desk.writer.open.is_some());
}

#[test]
fn a_failed_write_ends_the_file_and_shuts_the_disk_for_a_minute() {
    let mut desk = desk(365, 0);
    desk.open();
    desk.sound(1_100, 55, 0);
    desk.sound(2_100, 50, 0);
    desk.steps();
    // The same name again: the disk refuses it.
    desk.writer.take(Order::Open {
        name: NAME.into(),
        started: desk.t0,
        head: head(),
    });
    let disk = desk.shared.get().clone();
    assert_eq!((disk.failures, disk.writing.clone()), (1, None));
    assert!(disk.shut().unwrap().starts_with("the recordings' disk: "));
    assert!(desk.writer.open.is_none());
    assert_eq!(desk.steps()[0]["file"], NAME);
    let failed = desk.writer.failed.unwrap();
    desk.writer
        .look_if_due(failed + Duration::from_millis(59_999));
    assert!(desk.shared.get().shut().is_some());
    assert_eq!(index(&desk.folder()).unwrap(), []);
    desk.writer.looked = Some(desk.t0);
    desk.writer.look_if_due(failed + AGAIN);
    assert_eq!(desk.shared.get().shut(), None);
    // The file it cut off has its line now.
    let one = &index(&desk.folder()).unwrap()[0];
    assert_eq!((one.file.as_str(), one.ended), (NAME, ReviewEnd::CutOff));
}

#[test]
fn the_queue_takes_30_s_of_sound_and_counts_what_it_loses() {
    assert!(fits(1_499, 1) && !fits(1_499, 2) && fits(0, 1_500) && !fits(1_500, 1));
    assert_eq!(QUEUE, 1_500);
    let (queue, rx, queued) = queue();
    let now = Instant::now();
    let some = |n| vec![Packet::of(vec![1], &[]); n];
    queue.sound(now, some(1_499));
    assert!(queue.line("one".into()));
    assert!(!queue.line("full".into()));
    queue.sound(now, some(2));
    queue.sound(now, some(1));
    queue.order(Order::Discard);
    assert_eq!(queue.heard(), 3, "lost ones came too");
    assert!(matches!(rx.recv().unwrap(), Order::Sound { lost: 0, .. }));
    queued.fetch_sub(1_499, Ordering::Relaxed);
    queue.sound(now, some(1));
    assert!(matches!(rx.recv().unwrap(), Order::Line(line) if line == "one"));
    assert!(matches!(rx.recv().unwrap(), Order::Discard));
    let Order::Sound { packets, lost, .. } = rx.recv().unwrap() else {
        panic!("the sound after the loss");
    };
    assert_eq!((packets.len(), lost), (1, 3));
    queue.sound(now, some(1));
    assert!(
        matches!(rx.recv().unwrap(), Order::Sound { lost: 0, .. }),
        "told once"
    );
}

#[tokio::test]
async fn the_thread_carries_the_orders_out_and_ends_at_the_stop() {
    let desk = desk(365, 0);
    let folder = desk.folder();
    let shared = Arc::clone(&desk.shared);
    let (queue, rx, queued) = queue();
    let over = spawn(desk.writer, rx, Arc::clone(&queued)).unwrap();
    queue.order(Order::Open {
        name: NAME.into(),
        started: desk.t0,
        head: head(),
    });
    queue.sound(
        desk.t0 + Duration::from_millis(20),
        vec![Packet::of(vec![1], &[])],
    );
    assert!(queue.line("{}".into()));
    queue.order(Order::Close {
        at: desk.t0 + Duration::from_millis(20),
        ended: ReviewEnd::HubStopped,
    });
    queue.order(Order::Stop);
    let over = tokio::time::timeout(Duration::from_secs(10), over).await;
    assert!(over.expect("the thread ends").is_err(), "it sends nothing");
    assert_eq!(queued.load(Ordering::Relaxed), 0);
    assert_eq!(index(&folder).unwrap()[0].ended, ReviewEnd::HubStopped);
    assert!(shared.get().read);
}
