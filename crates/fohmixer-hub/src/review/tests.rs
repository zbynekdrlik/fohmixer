use super::*;
use std::sync::mpsc::Receiver;

use fohmixer_proto::layout::StripKind;
use fohmixer_proto::review::{BY_LIVE, ReviewLine, ReviewPart, ReviewPlace, ReviewState};
use serde_json::Value;

use crate::config::ReviewWayCfg;
use crate::listen::{Packet, no_sets};

/// 2026-12-27 10:15:00.123 UTC.
const AT: u64 = 1_798_366_500_123;

struct Rig {
    recorder: Recorder,
    queue: Arc<Queue>,
    orders: Receiver<Order>,
    queued: Arc<std::sync::atomic::AtomicUsize>,
    review: Arc<Review>,
    listen: Arc<Listen>,
    records: Receiver<Value>,
}

fn way(instance: &str, track: &str) -> ReviewWayCfg {
    ReviewWayCfg {
        instance: instance.into(),
        track: track.into(),
        strip: None,
    }
}

/// A recorder whose orders the test reads, on a disk that takes files.
fn rig() -> Rig {
    let (events, records) = EventLog::channel(256);
    let listen = Listen::new(events.clone(), no_sets());
    let review = Arc::new(Review::default());
    review.disk.get().read = true;
    let (queue, orders, queued) = writer::queue();
    let cfg = ReviewCfg {
        instance: "master".into(),
        track: "Band In".into(),
        path: vec![way("master", "Band In"), way("master", "PA")],
        songs: "band".into(),
        folder: std::env::temp_dir().join("review"),
        keep_days: 365,
        max_gb: 60,
        min_free_gb: 20,
        services: Vec::new(),
        backing: None,
        hall: None,
        hall_strip: None,
        unheard: Vec::new(),
    };
    let recorder = Recorder::new(
        cfg,
        Arc::clone(&listen),
        no_sets(),
        events,
        Arc::clone(&queue),
        Arc::clone(&review),
    );
    let mut rig = Rig {
        recorder,
        queue,
        orders,
        queued,
        review,
        listen,
        records,
    };
    rig.recorder.hear(Heard::Strips(vec![ReviewTrack {
        instance: "band".into(),
        track: Some("Vox 1".into()),
        label: "Vox 1".into(),
        kind: StripKind::Standard,
        state: ReviewState::default(),
    }]));
    rig.recorder.faders.hear(mute(0, false));
    rig
}

fn song(number: u16) -> ReviewSong {
    ReviewSong {
        number,
        name: format!("Song {number}"),
        start: 0.0,
    }
}

/// The mute of a track on the way.
fn mute(at: usize, muted: bool) -> ReviewChange {
    ReviewChange {
        at: ReviewPlace::Path(at),
        p: ReviewPart::Mute,
        v: json!(muted),
        by: BY_LIVE.into(),
    }
}

fn pa_mute(muted: bool) -> ReviewChange {
    mute(1, muted)
}

fn volume(v: f64) -> ReviewChange {
    ReviewChange {
        at: ReviewPlace::Strip(0),
        p: ReviewPart::Volume,
        v: json!(v),
        by: "page 1".into(),
    }
}

impl Rig {
    /// The tick `ms` after the recorder's start.
    fn tick(&mut self, ms: u64, playing: Option<u16>, changes: Vec<ReviewChange>) {
        self.tick_with(ms, playing, vec![], changes);
    }

    /// The same with marks: when, and at which beat.
    fn tick_with(
        &mut self,
        ms: u64,
        playing: Option<u16>,
        marks: Vec<(u64, f64)>,
        changes: Vec<ReviewChange>,
    ) {
        let mark = |ms, beat| Mark {
            at: self.recorder.begun + Duration::from_millis(ms),
            place: Some((beat, 120.0)),
            playing: true,
            jump: false,
        };
        let tick = Tick {
            at: self.recorder.begun + Duration::from_millis(ms),
            utc_ms: AT + ms,
            song: playing.map(song),
            mark: mark(ms, ms as f64 / 500.0),
            marks: marks.into_iter().map(|(ms, beat)| mark(ms, beat)).collect(),
            changes,
        };
        self.recorder.hear(Heard::Tick(tick));
    }

    /// A matrix's packet of the mix.
    fn sound(&self) {
        self.queue
            .sound(Instant::now(), vec![Packet::of(vec![1], &[0.5])]);
    }

    /// The head of the file that just started.
    fn head(&self) -> ReviewHead {
        let heads = self.orders.try_iter().filter_map(|order| match order {
            Order::Open { head, .. } => Some(*head),
            _ => None,
        });
        heads.last().unwrap()
    }

    /// What the thread was told since the last look, in words; the history's
    /// lines as they are.
    fn orders(&self) -> Vec<String> {
        self.orders
            .try_iter()
            .filter_map(|order| match order {
                Order::Open { name, head, .. } => {
                    Some(format!("open {name} {}", head.song.title()))
                }
                Order::Sound { .. } => None,
                Order::Line(line) => Some(line),
                Order::Close { ended, .. } => Some(format!("close {ended:?}")),
                Order::Discard => Some("discard".into()),
                Order::Stop => Some("stop".into()),
            })
            .collect()
    }

    fn lines(&self) -> Vec<ReviewLine> {
        self.orders()
            .iter()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn steps(&self) -> Vec<(Value, Value)> {
        self.records
            .try_iter()
            .filter(|r| r["ev"] == "review")
            .map(|r| (r["step"].clone(), r["why"].clone()))
            .collect()
    }

    fn why(&self) -> Option<String> {
        self.review.status().why
    }

    /// Whether the recording holds its Listen slot.
    fn listens(&self) -> bool {
        self.listen.status(Instant::now()).review.is_some()
    }
}

#[test]
fn a_song_with_the_way_open_is_one_file_that_the_next_song_ends() {
    let mut rig = rig();
    rig.tick(0, Some(1), vec![]);
    assert_eq!(rig.why().as_deref(), Some("the mute of PA is not known"));
    rig.tick(200, None, vec![pa_mute(false), volume(0.5)]);
    assert_eq!(rig.why().as_deref(), Some("no song plays"));
    assert_eq!((rig.orders(), rig.listens()), (vec![], false));

    rig.tick(400, Some(1), vec![]);
    assert_eq!(rig.orders(), ["open song-2026-12-27-101500523 001 Song 1"]);
    assert!(rig.listens());
    assert_eq!(rig.why(), None);
    rig.sound();
    // A mute on the way is only a value of the running file.
    rig.tick(600, Some(1), vec![pa_mute(true)]);
    let lines = rig.lines();
    assert_eq!((lines.len(), lines[0].t), (1, 200));
    assert_eq!(lines[0].c, [pa_mute(true)]);
    // The word after the song, then the next one: with the listen kept.
    rig.tick(800, None, vec![pa_mute(false)]);
    assert_eq!(rig.lines()[0].c, [pa_mute(false)]);
    rig.tick(1_000, Some(2), vec![]);
    assert_eq!(
        rig.orders(),
        [
            "close NextSong",
            "open song-2026-12-27-101501123 002 Song 2"
        ]
    );
    // It never waits for its first sound: the listen went on.
    rig.tick(1_000 + TRIAL_MS, Some(2), vec![]);
    assert_eq!(rig.orders(), Vec::<String>::new());
    assert!(rig.listens());
}

#[test]
fn a_file_ends_five_minutes_after_the_last_song() {
    let mut rig = rig();
    rig.tick(0, Some(1), vec![pa_mute(false)]);
    rig.sound();
    rig.tick(200, Some(1), vec![]);
    rig.orders();
    rig.tick(199 + rule::GAP_MS, None, vec![]);
    assert_eq!(rig.orders(), Vec::<String>::new());
    rig.tick(200 + rule::GAP_MS, None, vec![]);
    assert_eq!(rig.orders(), ["close NoSong"]);
    assert!(!rig.listens());
}

#[test]
fn a_mute_on_the_way_starts_nothing_and_is_told_once_a_song() {
    let mut rig = rig();
    rig.tick(0, Some(1), vec![pa_mute(true)]);
    rig.tick(200, Some(1), vec![]);
    rig.tick(400, None, vec![]);
    rig.tick(600, Some(1), vec![]);
    rig.tick(800, Some(2), vec![]);
    assert_eq!((rig.orders(), rig.listens()), (vec![], false));
    assert_eq!(rig.why().as_deref(), Some("PA is muted"));
    let muted = (json!("refused"), json!("PA is muted"));
    assert_eq!(rig.steps(), [muted.clone(), muted]);
    // Told again after a recording between.
    rig.tick(1_000, Some(2), vec![pa_mute(false)]);
    assert_eq!(rig.orders().len(), 1);
    assert_eq!(rig.steps(), []);
}

#[test]
fn the_next_songs_file_waits_until_the_way_is_open() {
    let mut rig = rig();
    rig.tick(0, Some(1), vec![pa_mute(false)]);
    rig.sound();
    rig.tick(200, Some(1), vec![pa_mute(true)]);
    rig.orders();
    rig.tick(400, Some(2), vec![]);
    assert_eq!(rig.orders(), ["close NextSong"]);
    assert_eq!(
        (rig.why().as_deref(), rig.listens()),
        (Some("PA is muted"), false)
    );
    assert_eq!(rig.steps(), [(json!("refused"), json!("PA is muted"))]);
    rig.tick(600, Some(2), vec![pa_mute(false)]);
    assert_eq!(rig.orders(), ["open song-2026-12-27-101500723 002 Song 2"]);
    assert!(rig.listens());
}

#[test]
fn a_file_no_sound_came_for_is_none_when_it_ends_too() {
    let mut rig = rig();
    rig.tick(0, Some(1), vec![pa_mute(false)]);
    rig.orders();
    // The next song goes on waiting for the first sound.
    rig.tick(1_000, Some(2), vec![]);
    let orders = rig.orders();
    assert_eq!((orders.len(), orders[0].as_str()), (2, "discard"));
    rig.tick(1_000 + TRIAL_MS, Some(2), vec![]);
    assert_eq!(
        (rig.orders(), rig.listens()),
        (vec!["discard".into()], false)
    );
    // The hub stops: the same, but not once sound came.
    let last = 1_000 + TRIAL_MS + AGAIN_MS;
    rig.tick(last, Some(2), vec![]);
    rig.recorder.stop();
    assert_eq!(rig.orders()[1..], ["discard", "stop"]);
    rig.tick(last + 200, Some(2), vec![]);
    rig.sound();
    rig.recorder.stop();
    assert_eq!(rig.orders()[1..], ["close HubStopped", "stop"]);
}

#[test]
fn a_full_disk_starts_nothing_and_lets_the_running_file_end() {
    let mut rig = rig();
    rig.tick(0, Some(1), vec![pa_mute(false)]);
    rig.sound();
    rig.orders();
    rig.review.disk.get().problem = Some("full".into());
    rig.tick(200, Some(1), vec![]);
    assert_eq!(rig.orders(), Vec::<String>::new());
    rig.tick(400, Some(2), vec![]);
    assert_eq!(rig.orders(), ["close NextSong"]);
    assert_eq!((rig.why().as_deref(), rig.listens()), (Some("full"), false));
    assert_eq!(rig.steps(), [(json!("refused"), json!("full"))]);
}

#[test]
fn a_failed_write_ends_the_run_and_the_song_goes_on_in_a_new_file() {
    let mut rig = rig();
    rig.tick(0, Some(1), vec![pa_mute(false)]);
    rig.sound();
    rig.orders();
    {
        let mut disk = rig.review.disk.get();
        disk.failures = 1;
        disk.problem = Some("broken".into());
    }
    rig.tick(200, Some(1), vec![]);
    // The writer ended it: no close is told.
    assert_eq!((rig.orders(), rig.listens()), (vec![], false));
    assert_eq!(rig.why().as_deref(), Some("broken"));
    rig.review.disk.get().problem = None;
    rig.tick(400, Some(1), vec![]);
    assert_eq!(rig.orders().len(), 1);
    rig.tick(600, Some(1), vec![]);
    assert!(rig.listens(), "the same count is no new failure");
}

#[test]
fn a_file_without_a_sound_goes_and_is_tried_again_after_a_minute() {
    let mut rig = rig();
    rig.tick(1_000, Some(1), vec![pa_mute(false)]);
    rig.orders();
    rig.tick(1_000 + TRIAL_MS - 1, Some(1), vec![]);
    assert_eq!(rig.orders(), Vec::<String>::new());
    let gone = 1_000 + TRIAL_MS;
    rig.tick(gone, Some(1), vec![]);
    assert_eq!(
        (rig.orders(), rig.listens()),
        (vec!["discard".into()], false)
    );
    let why = "no sound of Band In: no device";
    assert_eq!(rig.why().as_deref(), Some(why));
    assert_eq!(rig.steps(), [(json!("refused"), json!(why))]);
    rig.tick(gone + AGAIN_MS - 1, Some(1), vec![]);
    assert_eq!(rig.orders(), Vec::<String>::new());
    rig.tick(gone + AGAIN_MS, Some(1), vec![]);
    assert_eq!(rig.orders().len(), 1);
    assert_eq!(rig.why(), None);
}

#[test]
fn a_sound_that_goes_is_asked_for_anew_and_the_file_goes_on() {
    let mut rig = rig();
    rig.tick(0, Some(1), vec![pa_mute(false)]);
    rig.sound();
    rig.tick(200, Some(1), vec![]);
    rig.orders();
    let turn = |rig: &Rig| rig.recorder.lease.as_ref().map(Lease::turn);
    let first = turn(&rig);
    rig.tick(RELISTEN_MS - 1, Some(1), vec![]);
    assert_eq!(turn(&rig), first);
    rig.tick(RELISTEN_MS, Some(1), vec![]);
    assert_ne!(turn(&rig), first);
    let steps: Vec<Value> = rig.records.try_iter().collect();
    let anew = steps.iter().find(|r| r["step"] == "relisten").unwrap();
    assert_eq!(anew["silent_ms"], RELISTEN_MS - 200);
    // Not again at once, and the file is never given up.
    let second = turn(&rig);
    rig.tick(2 * RELISTEN_MS - 1, Some(1), vec![]);
    assert_eq!(turn(&rig), second);
    rig.tick(2 * RELISTEN_MS, Some(1), vec![]);
    assert_ne!(turn(&rig), second);
    assert_eq!(rig.orders(), Vec::<String>::new());
}

#[test]
fn a_line_a_full_queue_refused_comes_with_the_next_one() {
    let mut rig = rig();
    rig.tick(0, Some(1), vec![pa_mute(false)]);
    rig.orders();
    rig.queued
        .store(writer::QUEUE, std::sync::atomic::Ordering::Relaxed);
    rig.tick_with(1_000, Some(1), vec![(900, 1.8)], vec![volume(0.5)]);
    assert_eq!(rig.orders(), Vec::<String>::new());
    rig.queued.store(0, std::sync::atomic::Ordering::Relaxed);
    rig.tick(1_200, Some(1), vec![]);
    let lines = rig.lines();
    assert_eq!((lines.len(), lines[0].t), (1, 1_200));
    assert_eq!(lines[0].c, [volume(0.5)]);
    let mark = &lines[0].marks[0];
    assert_eq!(
        (mark.t, mark.beat, mark.tempo),
        (900, Some(1.8), Some(120.0))
    );
    rig.tick(1_400, Some(1), vec![]);
    assert!(rig.lines().is_empty(), "told once");
}

#[test]
fn a_file_begins_with_the_way_and_the_place_and_ends_with_what_came_before_it() {
    let mut rig = rig();
    rig.tick_with(200, None, vec![(100, 0.2)], vec![pa_mute(false)]);
    rig.tick_with(400, Some(1), vec![(300, 0.6)], vec![volume(0.5)]);
    let head = rig.head();
    let way: Vec<_> = head.path.iter().map(|w| w.track.as_str()).collect();
    assert_eq!((way, head.tap), (vec!["Band In", "PA"], 0));
    assert_eq!(head.path[1].state.mute, Some(false));
    assert_eq!(head.strips[0].state.volume, Some(0.5));
    assert_eq!((head.mark.t, head.mark.beat), (0, Some(0.8)));
    // The marks before it are not its own; the ones just before the next
    // song are, and a change too.
    rig.sound();
    rig.tick(600, Some(1), vec![]);
    assert!(rig.lines().is_empty());
    rig.tick_with(800, Some(2), vec![(700, 200.0)], vec![volume(0.6)]);
    let orders = rig.orders();
    let line: ReviewLine = serde_json::from_str(&orders[0]).unwrap();
    assert_eq!((line.t, line.marks[0].t), (400, 300));
    assert_eq!(line.c, [volume(0.6)]);
    assert_eq!(orders[1], "close NextSong");
    assert_eq!(orders.len(), 3);
}

#[test]
fn the_hubs_stop_closes_the_file() {
    let mut rig = rig();
    rig.tick(0, Some(1), vec![pa_mute(false)]);
    rig.sound();
    rig.orders();
    rig.recorder.stop();
    assert_eq!(rig.orders(), ["close HubStopped", "stop"]);
    assert!(!rig.listens());
}

#[test]
fn the_status_is_the_files_and_the_disks() {
    let review = Review::default();
    let status = review.status();
    assert_eq!(
        (status.recording, status.seconds, status.file),
        (false, 0, None)
    );
    {
        let mut disk = review.disk.get();
        disk.writing = Some(writer::Writing {
            file: "song-1".into(),
            song: "001 Song 1".into(),
            len_ms: 61_999,
            gaps: fohmixer_proto::review::ReviewGaps {
                holes: 2,
                ..Default::default()
            },
        });
        disk.files = 3;
        disk.used_bytes = 4;
        disk.free_bytes = Some(5);
        disk.problem = Some("full".into());
    }
    let status = review.status();
    assert_eq!(
        (status.recording, status.seconds, status.gaps.holes),
        (true, 61, 2)
    );
    assert_eq!(status.file.as_deref(), Some("song-1"));
    assert_eq!(status.song.as_deref(), Some("001 Song 1"));
    assert_eq!(
        (status.files, status.used_bytes, status.free_bytes),
        (3, 4, Some(5))
    );
    assert_eq!(status.error.as_deref(), Some("full"));
}

#[test]
fn the_edges_of_the_waits() {
    assert!(!soundless(false, 0, 99_999));
    assert!(!soundless(true, 100, 100 + TRIAL_MS - 1));
    assert!(soundless(true, 100, 100 + TRIAL_MS));
    assert!(!relisten(0, 0, RELISTEN_MS - 1) && relisten(0, 0, RELISTEN_MS));
    assert!(!relisten(RELISTEN_MS - TRIAL_MS + 1, 0, RELISTEN_MS));
    assert!(relisten(RELISTEN_MS - TRIAL_MS, 0, RELISTEN_MS));
    assert!(!relisten(0, 1, RELISTEN_MS));
    assert_eq!(TICK, Duration::from_millis(200));
    assert_eq!((TRIAL_MS, AGAIN_MS), (5_000, 60_000));
    assert_eq!((RELISTEN_MS, STOP_WAIT), (30_000, Duration::from_secs(3)));
}
