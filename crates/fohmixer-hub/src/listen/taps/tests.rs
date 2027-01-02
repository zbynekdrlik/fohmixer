use super::*;
use crate::events::EventLog;
use crate::listen::{Packet, no_sets, rack};
use fohmixer_proto::listen::{CHANNELS, FRAME};
use std::sync::Mutex;

const MIXER: &str = "master";

fn listen() -> (Arc<Listen>, Arc<Taps>, mpsc::UnboundedReceiver<rack::Job>) {
    let (events, _) = EventLog::channel(64);
    let (taps, _) = Taps::new([MIXER.to_string()]);
    let (racks, jobs) = mpsc::unbounded_channel();
    let ports = Arc::default();
    let listen = Listen::with_table(events, no_sets(), Some(racks), ports, Arc::clone(&taps));
    (listen, taps, jobs)
}

fn tapped(slot: Slot, strip: &str) -> Tapped {
    Tapped {
        slot,
        instance: MIXER.into(),
        strip: strip.into(),
    }
}

/// A whole frame for the encoder, at 48 kHz.
fn frame(slot: Slot, strip: &str) -> Came {
    Came {
        tapped: tapped(slot, strip),
        at: Instant::now(),
        rate: 48_000,
        first: 0,
        channels: 2,
        samples: vec![0.25; FRAME * CHANNELS],
    }
}

#[test]
fn a_strip_of_a_mixer_is_told_to_it_and_a_track_is_not() {
    let (listen, taps, mut jobs) = listen();
    let wanted = taps.wanted();
    let now = || wanted.borrow().clone();
    let page = listen.start(MIXER, "evening", "cg", 1, "a page");
    assert_eq!(now(), [tapped(Slot::Pages, "cg")]);
    let raw: crate::listen::Raw = Arc::new(|_, _, _, _| {});
    let mic = listen.start_voice(2, MIXER, "evening", "vox", raw);
    assert_eq!(
        now(),
        [tapped(Slot::Pages, "cg"), tapped(Slot::Voice(2), "vox")]
    );
    // A mixer has no rack to switch on.
    assert!(jobs.try_recv().is_err());
    let track = listen.start("band", "FOH", "cg", 2, "another page");
    assert_eq!(now(), [tapped(Slot::Voice(2), "vox")]);
    assert!(jobs.try_recv().is_ok());
    drop((page, mic));
    assert_eq!(now(), []);
    drop(track);
}

#[test]
fn a_page_on_a_strip_waits_for_no_rack() {
    let (listen, _, mut jobs) = listen();
    let mut track = listen.start("band", "FOH", "vox", 1, "a page");
    assert!(track.take_rack().is_some());
    let mut strip = listen.start(MIXER, "evening", "cg", 2, "another page");
    // The track's rack goes off, and that is nothing to the strip's page.
    assert!(strip.take_rack().is_none());
    let mut switched = Vec::new();
    while let Ok(job) = jobs.try_recv() {
        let rack::Job::Switch(switch, told) = job else {
            continue;
        };
        switched.push((switch.track, switch.on, told.is_some()));
    }
    assert_eq!(
        switched,
        [("vox".into(), true, true), ("vox".into(), false, false)]
    );
    let mut again = listen.start("band", "FOH", "vox", 1, "a page");
    assert!(again.take_rack().is_some());
    drop((track, strip));
}

#[test]
fn its_sound_reaches_the_pages_as_packets_of_their_turn() {
    let (listen, _, _jobs) = listen();
    let mut packets = listen.subscribe();
    let mut ears = Ears::default();
    let lease = listen.start(MIXER, "evening", "cg", 1, "a page");
    ears.hear(&listen, frame(Slot::Pages, "cg"));
    let (turn, _) = packets.try_recv().unwrap();
    assert_eq!(turn, lease.turn());
    // Half a frame waits, and is not heard under another strip's turn.
    let mut half = frame(Slot::Pages, "cg");
    half.samples.truncate(FRAME);
    ears.hear(&listen, half.clone());
    assert!(packets.try_recv().is_err());
    let other = listen.start(MIXER, "evening", "vox", 1, "a page");
    half.tapped.strip = "vox".into();
    ears.hear(&listen, half.clone());
    assert!(packets.try_recv().is_err());
    ears.hear(&listen, half);
    let (turn, _) = packets.try_recv().unwrap();
    assert_eq!(turn, other.turn());
    // What was on its way of the strip before.
    ears.hear(&listen, frame(Slot::Pages, "cg"));
    assert!(packets.try_recv().is_err());
    drop((lease, other));
    ears.hear(&listen, frame(Slot::Pages, "vox"));
    assert!(packets.try_recv().is_err());
}

#[test]
fn a_rate_the_encoder_does_not_take_is_refused() {
    let (listen, _, _jobs) = listen();
    let mut packets = listen.subscribe();
    let lease = listen.start(MIXER, "evening", "cg", 1, "a page");
    let odd = Came {
        rate: 44_100,
        ..frame(Slot::Pages, "cg")
    };
    Ears::default().hear(&listen, odd);
    assert!(packets.try_recv().is_err());
    let refused = listen.status(Instant::now()).refused;
    assert_eq!(refused.get("sample_rate"), Some(&1));
    drop(lease);
}

#[test]
fn a_recording_gets_its_packets_and_a_microphone_its_first_channel() {
    let (listen, _, _jobs) = listen();
    let mut pages = listen.subscribe();
    let mut ears = Ears::default();
    let got = Arc::new(Mutex::new(Vec::new()));
    let to = Arc::clone(&got);
    let band = listen.start_review(
        MIXER,
        "evening",
        "band",
        Arc::new(move |_, packets: Vec<Packet>| to.lock().unwrap().extend(packets)),
    );
    let raw = Arc::new(Mutex::new(Vec::new()));
    let to = Arc::clone(&raw);
    let mic = listen.start_voice(
        1,
        MIXER,
        "evening",
        "vox",
        Arc::new(move |at, rate, _, samples| to.lock().unwrap().push((at, rate, samples))),
    );
    ears.hear(&listen, frame(Slot::Review, "band"));
    let packets = std::mem::take(&mut *got.lock().unwrap());
    assert_eq!(packets.len(), 1);
    assert!((packets[0].power - 0.0625).abs() < 1e-6);
    assert!(pages.try_recv().is_err());
    let sound = Came {
        rate: 44_100,
        samples: vec![0.1, 0.9, 0.2, 0.8],
        ..frame(Slot::Voice(1), "vox")
    };
    let at = sound.at;
    ears.hear(&listen, sound);
    assert_eq!(*raw.lock().unwrap(), [(at, 44_100, vec![0.1, 0.2])]);
    assert!(got.lock().unwrap().is_empty());
    drop((band, mic));
}

#[test]
fn a_hole_in_a_microphones_sound_is_known_by_its_numbers() {
    let (listen, _, _jobs) = listen();
    let mut ears = Ears::default();
    let holes = Arc::new(Mutex::new(Vec::new()));
    let listens = || {
        let to = Arc::clone(&holes);
        let raw: crate::listen::Raw = Arc::new(move |_, _, hole, _| to.lock().unwrap().push(hole));
        listen.start_voice(1, MIXER, "evening", "vox", raw)
    };
    let from = Instant::now();
    let after = |ms, first| Came {
        at: from + Duration::from_millis(ms),
        rate: 1_000,
        first,
        samples: vec![0.5; 20],
        ..frame(Slot::Voice(1), "vox")
    };
    let mut hear = |ms, first| {
        ears.hear(&listen, after(ms, first));
        holes.lock().unwrap().pop().unwrap()
    };
    let mic = listens();
    // It begins where it begins, ten moments a piece.
    assert_eq!(hear(0, 5_000), 0);
    assert_eq!(hear(10, 5_010), 0);
    assert_eq!(hear(50, 5_050), 30);
    assert_eq!(hear(60, 5_060), 0);
    // Pieces that were held back come together, later than they sounded.
    assert_eq!(hear(60, 6_070), 1_000);
    // More than there was time for: it is another count.
    assert_eq!(hear(70, 7_091), 0);
    assert_eq!(hear(80, 3), 0);
    assert_eq!(hear(90, 13), 0);
    // A minute is the most.
    assert_eq!(hear(60_090, 60_023), 60_000);
    assert_eq!(hear(130_090, 120_034), 0);
    drop(mic);
    // Another recording is another beginning.
    let mic = listens();
    assert_eq!(hear(130_100, 120_144), 0);
    drop(mic);
}

#[tokio::test]
async fn what_the_listening_does_not_follow_is_counted() {
    let (taps, came) = Taps::new([MIXER.to_string()]);
    for _ in 0..WAITING {
        taps.give(frame(Slot::Pages, "cg"));
    }
    assert_eq!(taps.lost(), 0);
    taps.give(frame(Slot::Pages, "cg"));
    assert_eq!(taps.lost(), 1);
    drop(came);
    taps.give(frame(Slot::Pages, "cg"));
    assert_eq!(taps.lost(), 2);
}
