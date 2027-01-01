use std::sync::Mutex;

use super::super::tests::{announce, job, listen, port_of, queued, racked};
use super::super::{Listen, rack};
use super::*;

/// What the recording got: when, and each packet.
type Got = Arc<Mutex<Vec<(Instant, Vec<Packet>)>>>;

fn sink() -> (Packets, Got) {
    let got = Got::default();
    let to = Arc::clone(&got);
    (
        Arc::new(move |at, packets| to.lock().unwrap().push((at, packets))),
        got,
    )
}

fn packet(text: &str) -> Packet {
    Packet::of(text.as_bytes().to_vec(), &[0.5, -0.5])
}

fn bytes(text: &'static str) -> Bytes {
    Bytes::from_static(text.as_bytes())
}

/// The pages' packets waiting: the turn and the bytes.
fn paged(rx: &mut tokio::sync::broadcast::Receiver<(i32, Bytes)>) -> Vec<(i32, Bytes)> {
    std::iter::from_fn(|| rx.try_recv().ok()).collect()
}

fn vox_and_band(listen: &Listen, now: Instant) {
    listen.heard(announce(5, "Vox 1", "FOH Band"), now);
    listen.heard(announce(6, "Band In", "FOH Master"), now);
}

#[test]
fn a_packets_power_is_its_frames_mean_square() {
    let packet = Packet::of(vec![1, 2], &[0.5, -0.5, 1.0, 0.0]);
    assert_eq!((&packet.bytes[..], packet.power), (&[1, 2][..], 0.375));
    assert_eq!(Packet::of(vec![], &[]).power, 0.0);
}

#[test]
fn each_slot_has_its_own_device_and_its_own_packets() {
    let (listen, _records) = listen();
    let now = Instant::now();
    vox_and_band(&listen, now);
    let (to, got) = sink();
    let recording = listen.start_review("master", "FOH Master", "Band In", to);
    assert!(listen.accepts(6, now) && !listen.accepts(5, now));
    let page = listen.start("band", "FOH Band", "Vox 1", 1, "10.0.0.5");
    assert!(listen.accepts(6, now) && listen.accepts(5, now));
    assert_eq!(
        listen.polls(now),
        vec![(port_of(5), true), (port_of(6), true)]
    );
    assert_eq!(
        listen.frame_ports(now),
        BTreeSet::from([port_of(5), port_of(6)])
    );
    let mut rx = listen.subscribe();
    listen.send_packets(5, vec![packet("vox")], now);
    listen.send_packets(6, vec![packet("in 1"), packet("in 2")], now);
    assert_eq!(paged(&mut rx), vec![(page.turn(), bytes("vox"))]);
    assert_eq!(
        *got.lock().unwrap(),
        vec![(now, vec![packet("in 1"), packet("in 2")])]
    );
    assert_eq!(listen.status(now).packets, 3, "each packet once");
    let status = listen.status(now);
    assert_eq!(status.target.unwrap().device, Some(5));
    let review = status.review.unwrap();
    assert_eq!(
        (review.track.as_str(), review.device, review.listeners),
        ("Band In", Some(6), 1)
    );
    // The recording's end leaves the page alone, and the other way round.
    drop(recording);
    assert!(listen.accepts(5, now) && !listen.accepts(6, now));
    listen.send_packets(6, vec![packet("late")], now);
    assert_eq!(got.lock().unwrap().len(), 1, "nothing after its end");
    assert_eq!(listen.status(now).review, None);
    drop(page);
    assert_eq!(listen.status(now).target, None);
}

#[test]
fn both_slots_on_one_device_get_each_packet_once() {
    let (listen, _records) = listen();
    let now = Instant::now();
    vox_and_band(&listen, now);
    let (to, got) = sink();
    let _recording = listen.start_review("master", "FOH Master", "Band In", to);
    let _page = listen.start("master", "FOH Master", "Band In", 1, "10.0.0.5");
    assert_eq!(listen.frame_ports(now), BTreeSet::from([port_of(6)]));
    let mut rx = listen.subscribe();
    listen.send_packets(6, vec![packet("one")], now);
    assert_eq!(paged(&mut rx), vec![(1, bytes("one"))]);
    assert_eq!(got.lock().unwrap().len(), 1);
    assert_eq!(listen.status(now).packets, 1);
}

#[test]
fn a_pages_take_never_moves_the_recording_or_its_turn() {
    let (listen, records) = listen();
    let now = Instant::now();
    vox_and_band(&listen, now);
    listen.heard(announce(7, "Vox 2", "FOH Band"), now);
    let mut turns = listen.turns();
    let (to, got) = sink();
    let recording = listen.start_review("master", "FOH Master", "Band In", to);
    assert!(
        !turns.has_changed().unwrap(),
        "the pages' turn is theirs alone"
    );
    let first = listen.start("band", "FOH Band", "Vox 1", 1, "10.0.0.5");
    let second = listen.start("band", "FOH Band", "Vox 2", 2, "10.0.0.6");
    assert_eq!(*turns.borrow_and_update(), 2);
    assert_eq!((recording.turn(), second.turn()), (1, 2));
    assert!(listen.accepts(6, now) && listen.accepts(7, now) && !listen.accepts(5, now));
    drop(first);
    drop(second);
    assert!(listen.accepts(6, now), "the recording listens on");
    listen.send_packets(6, vec![packet("on")], now);
    assert_eq!(got.lock().unwrap().len(), 1, "and gets its packets");
    let told: Vec<(String, bool)> = std::iter::from_fn(|| records.try_recv().ok())
        .map(|r| {
            (
                r["what"].as_str().unwrap().to_string(),
                r["slot"] == "review",
            )
        })
        .collect();
    let of = |what: &str, review: bool| (what.to_string(), review);
    assert_eq!(
        told,
        vec![
            of("start", true),
            of("start", false),
            of("taken", false),
            of("start", false),
            of("stop", false),
        ]
    );
}

#[test]
fn a_rack_both_slots_hold_goes_off_with_the_last_of_them() {
    let (listen, mut jobs) = racked();
    let (to, _got) = sink();
    let recording = listen.start_review("band", "FOH Band", "Vox 1", Arc::clone(&to));
    assert_eq!(queued(&mut jobs), vec![job("Vox 1", true, true)]);
    let page = listen.start("band", "FOH Band", "Vox 1", 1, "10.0.0.5");
    assert_eq!(
        queued(&mut jobs),
        vec![job("Vox 1", true, true)],
        "written again: it heals a set loaded meanwhile"
    );
    drop(page);
    assert!(queued(&mut jobs).is_empty(), "the recording still listens");
    // A take away from the shared track leaves its rack on too.
    let page = listen.start("band", "FOH Band", "Vox 1", 1, "10.0.0.5");
    let taken = listen.start("band", "FOH Band", "Vox 2", 2, "10.0.0.6");
    assert_eq!(
        queued(&mut jobs),
        vec![job("Vox 1", true, true), job("Vox 2", true, true)]
    );
    drop(page);
    drop(recording);
    assert_eq!(queued(&mut jobs), vec![job("Vox 1", false, false)]);
    drop(taken);
    assert_eq!(queued(&mut jobs), vec![job("Vox 2", false, false)]);
    // The recording first off: the page keeps the rack.
    let recording = listen.start_review("band", "FOH Band", "Vox 1", to);
    let page = listen.start("band", "FOH Band", "Vox 1", 1, "10.0.0.5");
    queued(&mut jobs);
    drop(recording);
    assert!(queued(&mut jobs).is_empty(), "the page still listens");
    drop(page);
    assert_eq!(queued(&mut jobs), vec![job("Vox 1", false, false)]);
}

#[test]
fn only_an_off_of_the_other_slots_own_rack_is_kept_back() {
    let switch = |instance: &str, track: &str, on: bool| rack::Switch {
        instance: instance.into(),
        track: track.into(),
        on,
    };
    let held = Target {
        instance: "master".into(),
        set: "FOH Master".into(),
        track: "Band In".into(),
        listeners: 1,
    };
    let all = vec![
        switch("master", "Band In", true),
        switch("master", "Band In", false),
        switch("band", "Band In", false),
        switch("master", "Vox 1", false),
    ];
    assert_eq!(rack::kept_on(all.clone(), None), all);
    assert_eq!(
        rack::kept_on(all, Some(&held)),
        vec![
            switch("master", "Band In", true),
            switch("band", "Band In", false),
            switch("master", "Vox 1", false),
        ]
    );
}

#[test]
fn a_track_two_devices_share_selects_neither() {
    let (listen, _records) = listen();
    let now = Instant::now();
    vox_and_band(&listen, now);
    listen.heard(announce(9, "Band In", "FOH Master"), now);
    let (to, got) = sink();
    let _recording = listen.start_review("master", "FOH Master", "Band In", to);
    assert!(listen.frame_ports(now).is_empty());
    listen.send_packets(6, vec![packet("x")], now);
    assert!(got.lock().unwrap().is_empty());
    let review = listen.status(now).review.unwrap();
    assert_eq!(
        (review.device, review.problem.as_deref()),
        (None, Some("two devices"))
    );
}

#[test]
fn the_voice_gets_the_samples_of_its_own_track_and_no_packets() {
    let (listen, mut jobs) = racked();
    let now = Instant::now();
    vox_and_band(&listen, now);
    let has = |device: i32| {
        let (raw, packets) = listen.wants(device, now);
        (raw.is_some(), packets)
    };
    assert_eq!(has(5), (false, false));
    let heard = Arc::new(Mutex::new(Vec::new()));
    let to = Arc::clone(&heard);
    let raw: Raw = Arc::new(move |_, rate, _, samples| to.lock().unwrap().push((rate, samples)));
    let voice = listen.start_voice(1, "band", "FOH Band", "Vox 1", raw);
    assert_eq!(queued(&mut jobs), vec![job("Vox 1", true, true)]);
    assert!(listen.accepts(5, now), "its device streams");
    assert_eq!((has(5), has(6)), ((true, false), (false, false)));
    let (raw, _) = listen.wants(5, now);
    raw.unwrap()(now, 96_000, 0, vec![0.5]);
    assert_eq!(*heard.lock().unwrap(), [(96_000, vec![0.5])]);

    // A page and the band's recording on their own tracks, then on its own.
    let page = listen.start("band", "FOH Band", "Vox 1", 1, "10.0.0.5");
    assert_eq!(has(5), (true, true));
    let review = listen.start_review("master", "FOH Master", "Band In", sink().0);
    assert_eq!((has(5), has(6)), ((true, true), (false, true)));
    queued(&mut jobs);
    drop(voice);
    assert_eq!(has(5), (false, true));
    assert!(queued(&mut jobs).is_empty(), "the page still listens");
    drop(page);
    assert_eq!(queued(&mut jobs), vec![job("Vox 1", false, false)]);
    drop(review);
    assert_eq!((has(5), has(6)), ((false, false), (false, false)));
}
