use super::*;
use fohmixer_proto::listen::wire::parents_in;

pub(super) fn announce(device: i32, track: &str, set: &str) -> Announce {
    Announce {
        device,
        version: "v1.50.0".into(),
        parents: parents_in(Some(("Listen", "Listen")), track, set),
        sample_rate: 48_000,
        sending: false,
        port: port_of(device),
    }
}

/// A device's poll port in the tests: 40000 + its id.
pub(super) fn port_of(device: i32) -> u16 {
    40_000 + u16::try_from(device).unwrap()
}

fn heard(list: &[(i32, &str, Instant)]) -> BTreeMap<i32, Heard> {
    list.iter()
        .map(|&(device, track, at)| {
            (
                device,
                Heard {
                    announce: announce(device, track, "FOH Band"),
                    at,
                },
            )
        })
        .collect()
}

pub(super) fn listen() -> (Arc<Listen>, std::sync::mpsc::Receiver<Value>) {
    let (events, records) = EventLog::channel(64);
    (Listen::new(events, no_sets()), records)
}

/// A Live that answers no call (no rack is switched in these tests).
fn no_lom() -> rack::Lom {
    Arc::new(|_: &str, _| Box::pin(async { Err("offline".to_string()) }))
}

#[test]
fn a_device_is_fresh_for_three_seconds() {
    let t0 = Instant::now();
    let ms = Duration::from_millis;
    assert!(fresh(t0, t0));
    assert!(fresh(t0, t0 + ms(2999)));
    assert!(!fresh(t0, t0 + ms(3000)));
    assert!(fresh(t0 + ms(5), t0), "a clock that went back");
}

#[test]
fn the_one_fresh_device_on_the_track_is_chosen() {
    let t0 = Instant::now();
    let later = t0 + Duration::from_millis(3500);
    let devices = heard(&[(1, "Vox 1", t0), (2, "Vox 2", later), (3, "Vox 2", t0)]);
    assert_eq!(
        choose(&devices, "FOH Band", "Vox 2", later),
        Choice::Device(2),
        "device 3 is stale"
    );
    assert_eq!(
        choose(&devices, "FOH Band", "Vox 2", t0),
        Choice::TwoDevices
    );
    assert_eq!(
        choose(&devices, "FOH Band", "Vox 1", later),
        Choice::NoDevice
    );
    assert_eq!(choose(&devices, "Other", "Vox 1", t0), Choice::NoDevice);
    assert_eq!(Choice::Device(1).problem(), None);
    assert_eq!(Choice::NoDevice.problem(), Some("no device"));
    assert_eq!(Choice::TwoDevices.problem(), Some("two devices"));
}

#[test]
fn a_start_is_new_a_join_or_a_take() {
    let target = Target {
        instance: "band".into(),
        set: "FOH Band".into(),
        track: "Vox 1".into(),
        listeners: 1,
    };
    assert_eq!(start_of(None, "band", "FOH Band", "Vox 1"), Start::New);
    assert_eq!(
        start_of(Some(&target), "band", "FOH Band", "Vox 1"),
        Start::Join
    );
    assert_eq!(
        start_of(Some(&target), "band", "FOH Band", "Vox 2"),
        Start::Take
    );
    assert_eq!(
        start_of(Some(&target), "master", "FOH Band", "Vox 1"),
        Start::Take
    );
    assert_eq!(
        start_of(Some(&target), "band", "Other", "Vox 1"),
        Start::Take
    );
}

#[test]
fn listeners_share_a_track_and_the_last_one_ends_it() {
    let (listen, records) = listen();
    let t0 = Instant::now();
    listen.heard(announce(5, "Vox 1", "FOH Band"), t0);
    listen.heard(announce(6, "Vox 2", "FOH Band"), t0);
    assert!(!listen.accepts(5, t0), "nobody listens");
    assert_eq!(
        listen.polls(t0),
        vec![(port_of(5), false), (port_of(6), false)]
    );
    assert_eq!(
        listen.frame_ports(t0),
        BTreeSet::new(),
        "no frames while nobody listens"
    );
    let a = listen.start("band", "FOH Band", "Vox 1", 1, "10.0.0.5");
    let b = listen.start("band", "FOH Band", "Vox 1", 2, "10.0.0.6");
    assert_eq!((a.turn(), b.turn()), (1, 1), "a join keeps the turn");
    assert!(listen.accepts(5, t0));
    assert!(!listen.accepts(6, t0));
    let status = listen.status(t0);
    let target = status.target.unwrap();
    assert_eq!((target.listeners, target.device), (2, Some(5)));
    // #264: each device is told in its own poll; frames go to the one.
    assert_eq!(
        listen.polls(t0),
        vec![(port_of(5), true), (port_of(6), false)]
    );
    assert_eq!(listen.frame_ports(t0), BTreeSet::from([port_of(5)]));
    drop(a);
    assert!(listen.accepts(5, t0), "one listener left");
    drop(b);
    assert!(!listen.accepts(5, t0));
    assert_eq!(listen.status(t0).target, None);
    assert_eq!(listen.polls(t0)[0], (port_of(5), false), "the end stops it");
    assert_eq!(listen.frame_ports(t0), BTreeSet::new());
    let start = records.try_recv().unwrap();
    assert_eq!(start["what"], "start");
    assert_eq!(start["track"], "Vox 1");
    assert_eq!(start["turn"], 1);
    assert_eq!(records.try_recv().unwrap()["what"], "stop");
    assert!(records.try_recv().is_err(), "a join records nothing");
    // The next track is the next turn.
    let c = listen.start("band", "FOH Band", "Vox 2", 3, "10.0.0.7");
    assert_eq!(c.turn(), 2);
    assert_eq!(listen.frame_ports(t0), BTreeSet::from([port_of(6)]));
    let d = listen.start("band", "FOH Band", "Vox 3", 4, "10.0.0.8");
    assert_eq!(d.turn(), 3);
    assert_eq!(
        listen.frame_ports(t0),
        BTreeSet::new(),
        "no device on Vox 3"
    );
    assert!(listen.polls(t0).iter().all(|(_, on)| !on));
    assert_eq!(
        listen.status(t0).target.unwrap().problem.as_deref(),
        Some("no device")
    );
}

#[test]
fn a_port_two_devices_name_is_counted_and_never_told_off_over_the_target() {
    // The review of #264's Listen step: two devices that drew one poll port
    // (Max cannot report a failed bind) would hear the target's on and the
    // other's off on one socket; the port gets the on alone, and the status
    // counts it.
    let (listen, _records) = listen();
    let t0 = Instant::now();
    let shared = Announce {
        port: port_of(5),
        ..announce(6, "Vox 2", "FOH Band")
    };
    listen.heard(announce(5, "Vox 1", "FOH Band"), t0);
    listen.heard(shared, t0);
    listen.heard(announce(7, "Vox 3", "FOH Band"), t0);
    assert_eq!(listen.status(t0).shared_ports, 1);
    assert_eq!(
        listen.polls(t0),
        vec![(port_of(5), false), (port_of(7), false)],
        "one poll a port"
    );
    let _lease = listen.start("band", "FOH Band", "Vox 1", 1, "10.0.0.5");
    assert_eq!(
        listen.polls(t0),
        vec![(port_of(5), true), (port_of(7), false)]
    );
    let later = t0 + Duration::from_millis(3000);
    listen.heard(announce(7, "Vox 3", "FOH Band"), later);
    assert_eq!(listen.status(later).shared_ports, 0, "the stale ones go");
}

#[test]
fn one_poll_a_port_is_on_when_any_device_there_is() {
    assert_eq!(
        one_poll_a_port([
            (40_002, false),
            (40_001, true),
            (40_002, true),
            (40_001, false)
        ]),
        vec![(40_001, true), (40_002, true)]
    );
    assert_eq!(
        one_poll_a_port([(40_003, false), (40_003, false)]),
        vec![(40_003, false)]
    );
    assert_eq!(
        shared_ports([40_001, 40_002, 40_001, 40_003, 40_003, 40_003]),
        2
    );
    assert_eq!(shared_ports([40_001, 40_002]), 0);
}

#[test]
fn a_stale_device_is_forgotten_at_the_next_announce() {
    let (listen, _records) = listen();
    let t0 = Instant::now();
    listen.heard(announce(1, "Vox 1", "FOH Band"), t0);
    let later = t0 + Duration::from_millis(3000);
    assert!(listen.status(later).devices.is_empty(), "not shown");
    assert_eq!(
        listen.polls(later),
        vec![],
        "#264: a stale device is not polled"
    );
    let just = t0 + Duration::from_millis(2999);
    assert_eq!(listen.polls(just), vec![(port_of(1), false)]);
    listen.heard(announce(2, "Vox 2", "FOH Band"), later);
    assert_eq!(listen.status(later).devices[0].port, port_of(2));
    let status = listen.status(later);
    assert_eq!(status.devices.len(), 1);
    assert_eq!(status.devices[0].device, 2);
    assert_eq!(status.devices[0].age_ms, 0);
    assert_eq!(status.devices[0].set, "FOH Band");
    assert_eq!(status.devices[0].sample_rate, 48_000);
}

#[tokio::test]
async fn packets_reach_every_subscriber_and_are_counted() {
    let (listen, _records) = listen();
    let now = Instant::now();
    listen.heard(announce(5, "Vox 1", "FOH Band"), now);
    let _lease = listen.start("band", "FOH Band", "Vox 1", 1, "10.0.0.5");
    let mut rx = listen.subscribe();
    listen.send_packets(5, vec![Packet::of(b"op".to_vec(), &[])], now);
    // Bounded: a packet that never comes fails here, never hangs the suite.
    assert_eq!(
        rx.try_recv()
            .expect("the packet is in the channel at once")
            .1,
        Bytes::from_static(b"op")
    );
    assert_eq!(listen.status(Instant::now()).packets, 1);
    listen.counters.refuse("x");
    listen.counters.refuse("x");
    assert_eq!(listen.status(Instant::now()).refused.get("x"), Some(&2));
    assert_eq!(PACKETS, 64);
}

/// A TCP listener on a free port and a UDP socket held on its number
/// (#256): a pick whose UDP number is taken. Windows keeps blocks of numbers
/// from one protocol only (10013, its per-protocol excluded ranges; CI of
/// a59888e5) and hands out port 0 in sequence, so 64 picks in a row can all
/// lie in one such block (CI of v1.66.1, #304): a refused number is left with
/// a stride wider than a block.
fn pick_with_its_udp_number_taken() -> (std::net::TcpListener, std::net::UdpSocket) {
    const FIRST: u16 = 49_152;
    const COUNT: u16 = 16_384;
    const STRIDE: u16 = 1_021;
    let mut port = 0;
    for _ in 0..64 {
        if let Ok(tcp) = std::net::TcpListener::bind(("127.0.0.1", port)) {
            port = tcp.local_addr().unwrap().port();
            if let Ok(udp) = std::net::UdpSocket::bind(("127.0.0.1", port)) {
                return (tcp, udp);
            }
        }
        port = FIRST + (port.max(FIRST) - FIRST + STRIDE) % COUNT;
    }
    panic!("no free TCP port whose UDP number could be held");
}

/// #256: a free TCP number is not a free UDP number (Windows hands out
/// both from one sequence), so a port 0 pair takes another TCP pick when
/// its number's UDP socket cannot be bound.
#[test]
fn a_port_0_pair_takes_another_pick_when_its_udp_number_is_taken() {
    let (first, _held) = pick_with_its_udp_number_taken();
    let taken = first.local_addr().unwrap().port();
    let mut first = Some(first);
    let mut picks = 0;
    let (tcp, udp) = bind_with(0, || {
        picks += 1;
        Ok(first.take().unwrap_or_else(|| {
            let (tcp, _freed) = pick_with_its_udp_number_taken();
            tcp
        }))
    })
    .expect("the second pick is a free pair");
    let port = tcp.local_addr().unwrap().port();
    assert_ne!(port, taken);
    assert_eq!(udp.local_addr().unwrap().port(), port);
    assert_eq!(picks, 2);
}

/// #256: a fixed port is tried once, as before; its error is the answer.
#[test]
fn a_fixed_port_whose_udp_number_is_taken_is_one_pick_and_its_error() {
    let (first, _held) = pick_with_its_udp_number_taken();
    let taken = first.local_addr().unwrap().port();
    let mut first = Some(first);
    let mut picks = 0;
    let result = bind_with(taken, || {
        picks += 1;
        first
            .take()
            .map_or_else(|| std::net::TcpListener::bind(("127.0.0.1", taken)), Ok)
    });
    assert!(result.is_err());
    assert_eq!(picks, 1);
}

/// #256: a port 0 pair gives up after [`PAIR_TRIES`] picks, with the last
/// error.
#[test]
fn a_port_0_pair_gives_up_after_its_tries() {
    let mut pairs: Vec<_> = (0..PAIR_TRIES + 1)
        .map(|_| pick_with_its_udp_number_taken())
        .collect();
    let mut held = Vec::new();
    let mut picks = 0;
    let result = bind_with(0, || {
        picks += 1;
        let (tcp, udp) = pairs.pop().expect("a pick for every try");
        held.push(udp);
        Ok(tcp)
    });
    assert!(result.is_err());
    assert_eq!(picks, PAIR_TRIES);
    assert_eq!(PAIR_TRIES, 16);
}

#[tokio::test]
async fn a_port_taken_is_recorded_and_shown() {
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = taken.local_addr().unwrap().port();
    let (events, records) = EventLog::channel(16);
    let cfg = |port| crate::config::ListenCfg { port, sweep: None };
    let (listen, tasks) = spawn(&cfg(port), events, no_sets(), no_lom());
    assert!(tasks.is_empty());
    let status = listen.status(Instant::now());
    assert_eq!(status.addr, None);
    assert!(status.error.is_some());
    let record = records.try_recv().unwrap();
    assert_eq!(record["what"], "listening");
    assert!(record["error"].is_string());
    let (events, records) = EventLog::channel(16);
    // A number free for both protocols: 16 picks of Windows in a row can lie
    // in a block it keeps from UDP.
    let free = pick_with_its_udp_number_taken()
        .0
        .local_addr()
        .unwrap()
        .port();
    let (listen, tasks) = spawn(&cfg(free), events, no_sets(), no_lom());
    assert_eq!(
        tasks.len(),
        4,
        "the stream, the announces, the polls (#264) and the racks"
    );
    let addr = listen.status(Instant::now()).addr.unwrap();
    assert_eq!(addr, format!("127.0.0.1:{free}"));
    assert_eq!(records.try_recv().unwrap()["addr"], addr.as_str());
    for task in tasks {
        task.abort();
    }
}

#[test]
fn at_most_256_devices_are_kept() {
    assert_eq!(MAX_DEVICES, 256);
    assert!(keeps(false, 255));
    assert!(!keeps(false, 256));
    assert!(keeps(true, 256), "a known device always");
    let (listen, _records) = listen();
    let t0 = Instant::now();
    for device in 1..=257 {
        listen.heard(announce(device, "Vox 1", "FOH Band"), t0);
    }
    let status = listen.status(t0);
    assert_eq!(status.devices.len(), 256);
    assert_eq!(status.refused.get("devices"), Some(&1));
    listen.heard(announce(5, "Vox 2", "FOH Band"), t0);
    assert_eq!(listen.status(t0).refused.get("devices"), Some(&1));
}

#[tokio::test]
async fn the_newest_start_takes_the_track_and_the_old_leases_leave_nothing() {
    let (listen, records) = listen();
    let t0 = Instant::now();
    listen.heard(announce(5, "Vox 1", "FOH Band"), t0);
    listen.heard(announce(6, "Vox 2", "FOH Band"), t0);
    let mut turns = listen.turns();
    let a = listen.start("band", "FOH Band", "Vox 1", 1, "10.0.0.5");
    let b = listen.start("band", "FOH Band", "Vox 1", 2, "10.0.0.6");
    assert_eq!(*turns.borrow_and_update(), 1);
    let c = listen.start("band", "FOH Band", "Vox 2", 3, "10.0.0.7");
    assert_eq!(c.turn(), 2);
    assert!(turns.has_changed().unwrap());
    assert_eq!(
        *turns.borrow_and_update(),
        2,
        "the old pages see a new turn"
    );
    assert!(listen.accepts(6, t0) && !listen.accepts(5, t0));
    // A packet carries the turn it was sent in.
    let mut rx = listen.subscribe();
    listen.send_packets(6, vec![Packet::of(b"x".to_vec(), &[])], t0);
    assert_eq!(rx.try_recv().unwrap().0, 2);
    // The taken pages leaving changes nothing.
    drop(a);
    drop(b);
    let target = listen.status(t0).target.unwrap();
    assert_eq!((target.track.as_str(), target.listeners), ("Vox 2", 1));
    drop(c);
    assert_eq!(listen.status(t0).target, None);
    let all: Vec<Value> = records.try_iter().collect();
    let mut taken: Vec<Value> = all
        .iter()
        .filter(|r| r["what"] == "taken")
        .cloned()
        .collect();
    assert_eq!(taken.len(), 1);
    let record = taken[0].as_object_mut().unwrap();
    assert_eq!(record.remove("ev"), Some(serde_json::json!("listen")));
    assert!(record.remove("ts").is_some());
    assert_eq!(
        taken[0],
        serde_json::json!({"what": "taken",
            "from": {"instance": "band", "set": "FOH Band", "track": "Vox 1", "listeners": 2},
            "to": {"instance": "band", "set": "FOH Band", "track": "Vox 2", "listeners": 1},
            "client": 3, "peer": "10.0.0.7"})
    );
    let whats: Vec<&str> = all.iter().filter_map(|r| r["what"].as_str()).collect();
    assert_eq!(whats, ["start", "taken", "start", "stop"]);
}

#[test]
fn a_set_loaded_while_listening_is_followed() {
    let (events, _records) = EventLog::channel(16);
    let set = Arc::new(Mutex::new(Some("FOH Band".to_string())));
    let read = Arc::clone(&set);
    let sets: SetNames = Arc::new(move |instance: &str| {
        assert_eq!(instance, "band");
        read.lock().unwrap().clone()
    });
    let listen = Listen::new(events, sets);
    let t0 = Instant::now();
    listen.heard(announce(5, "Vox 1", "FOH Band"), t0);
    listen.heard(announce(9, "Vox 1", "Other Set"), t0);
    let _lease = listen.start("band", "FOH Band", "Vox 1", 1, "10.0.0.5");
    assert!(listen.accepts(5, t0));
    assert_eq!(listen.frame_ports(t0), BTreeSet::from([port_of(5)]));
    *set.lock().unwrap() = Some("Other Set".to_string());
    assert!(listen.accepts(9, t0) && !listen.accepts(5, t0));
    assert_eq!(listen.frame_ports(t0), BTreeSet::from([port_of(9)]));
    assert_eq!(
        listen.polls(t0),
        vec![(port_of(5), false), (port_of(9), true)]
    );
    assert_eq!(listen.status(t0).target.unwrap().set, "Other Set");
    // An instance whose set is unknown for a moment keeps the last one.
    *set.lock().unwrap() = None;
    assert!(listen.accepts(9, t0));
}

/// A Listen whose rack switches come to the test's queue (#238).
pub(super) fn racked() -> (Arc<Listen>, tokio::sync::mpsc::UnboundedReceiver<rack::Job>) {
    let (events, _records) = EventLog::channel(64);
    let (racks, jobs) = tokio::sync::mpsc::unbounded_channel();
    (Listen::with_racks(events, no_sets(), Some(racks)), jobs)
}

/// The switches queued so far, `(track, on, waited for)`.
pub(super) fn queued(
    jobs: &mut tokio::sync::mpsc::UnboundedReceiver<rack::Job>,
) -> Vec<(String, bool, bool)> {
    std::iter::from_fn(|| jobs.try_recv().ok())
        .filter_map(|job| match job {
            rack::Job::Switch(switch, done) => Some((switch.track, switch.on, done.is_some())),
            rack::Job::Reached(_) => None,
        })
        .collect()
}

pub(super) fn job(track: &str, on: bool, waited: bool) -> (String, bool, bool) {
    (track.to_string(), on, waited)
}

#[tokio::test]
async fn whoever_waits_for_the_racks_hears_after_the_switches_before() {
    let (listen, mut jobs) = racked();
    drop(listen.start("band", "FOH Band", "Vox 1", 1, "10.0.0.5"));
    let mut waits = std::pin::pin!(listen.racks_switched());
    let now = Duration::from_millis(20);
    assert!(tokio::time::timeout(now, &mut waits).await.is_err());
    let mut before = 0;
    while let Ok(job) = jobs.try_recv() {
        match job {
            rack::Job::Switch(..) => before += 1,
            rack::Job::Reached(told) => told.send(()).unwrap(),
        }
    }
    assert_eq!(before, 2, "on and off");
    waits.await;
    // A queue that is gone, or none, holds nobody.
    drop(jobs);
    listen.racks_switched().await;
    let (events, _records) = EventLog::channel(4);
    Listen::new(events, no_sets()).racks_switched().await;
}

#[test]
fn the_lease_switches_its_tracks_rack_on_at_the_start_and_off_when_the_last_leaves() {
    let (listen, mut jobs) = racked();
    let mut a = listen.start("band", "FOH Band", "Vox 1", 1, "10.0.0.5");
    assert_eq!(queued(&mut jobs), vec![job("Vox 1", true, true)]);
    assert!(
        a.take_rack().is_some(),
        "the start's page waits for its rack"
    );
    assert!(a.take_rack().is_none(), "taken once");
    let mut b = listen.start("band", "FOH Band", "Vox 1", 2, "10.0.0.6");
    assert!(queued(&mut jobs).is_empty(), "a join switches nothing");
    assert!(b.take_rack().is_none());
    drop(a);
    assert!(queued(&mut jobs).is_empty(), "b still listens");
    drop(b);
    assert_eq!(queued(&mut jobs), vec![job("Vox 1", false, false)]);
}

#[test]
fn a_take_switches_the_new_rack_on_then_the_old_one_off_and_the_old_lease_nothing() {
    let (listen, mut jobs) = racked();
    let a = listen.start("band", "FOH Band", "Vox 1", 1, "10.0.0.5");
    let c = listen.start("band", "FOH Band", "Vox 2", 3, "10.0.0.7");
    assert_eq!(
        queued(&mut jobs),
        vec![
            job("Vox 1", true, true),
            job("Vox 2", true, true),
            job("Vox 1", false, false)
        ]
    );
    drop(a);
    assert!(queued(&mut jobs).is_empty(), "a lease of an older turn");
    drop(c);
    assert_eq!(queued(&mut jobs), vec![job("Vox 2", false, false)]);
}

#[test]
fn a_listen_with_no_rack_queue_switches_nothing() {
    let (listen, _records) = listen();
    let mut a = listen.start("band", "FOH Band", "Vox 1", 1, "10.0.0.5");
    assert!(a.take_rack().is_none());
}
