use std::pin::Pin;
use std::task::{Context, Poll};

use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use super::*;
use crate::events::EventLog;
use crate::listen::rack::{self, Lom};

#[test]
fn silence_is_told_once_after_two_seconds() {
    let t0 = Instant::now();
    let ms = Duration::from_millis;
    assert!(!silent(t0, t0 + ms(1999), false));
    assert!(silent(t0, t0 + ms(2000), false));
    assert!(!silent(t0, t0 + ms(5000), true));
    assert!(!silent(t0 + ms(10), t0, false), "a clock that went back");
    assert_eq!((MAX_BEHIND, NO_SOURCE_MS, PING_MS), (4, 2000, 1000));
}

#[test]
fn a_status_names_its_track() {
    let Message::Text(text) = status(AudioState::Taken, Some(("band", "Vox 1"))) else {
        panic!("text");
    };
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        v,
        json!({"type": "audio_status", "status": "taken", "instance": "band", "track": "Vox 1"})
    );
    let Message::Text(text) = status(AudioState::Stopped, None) else {
        panic!("text");
    };
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["instance"], serde_json::Value::Null);
}

#[tokio::test(start_paused = true)]
async fn a_write_the_page_never_takes_ends_after_five_seconds() {
    let t0 = tokio::time::Instant::now();
    let stuck = bounded(std::future::pending::<Result<(), ()>>()).await;
    assert_eq!(stuck, Err(TOO_SLOW));
    assert_eq!(t0.elapsed(), SEND_TIMEOUT);
    assert_eq!(SEND_TIMEOUT, Duration::from_secs(5));
    assert_eq!(bounded(async { Err::<(), _>(()) }).await, Err(WRITE_FAILED));
    assert_eq!(bounded(async { Ok::<(), ()>(()) }).await, Ok(()));
}

#[test]
fn a_start_with_no_rack_is_told_no_source_at_once() {
    let missing = Outcome::Missing("no Listen rack".into());
    assert_eq!(told_of(Some(&missing)), AudioState::NoSource);
    assert_eq!(told_of(Some(&Outcome::Done)), AudioState::Listening);
    let failed = Outcome::Failed("offline".into());
    assert_eq!(told_of(Some(&failed)), AudioState::Listening);
    assert_eq!(told_of(None), AudioState::Listening);
}

#[test]
fn a_name_is_not_empty_and_at_most_256_characters() {
    let at = "ž".repeat(MAX_NAME);
    assert!(names_ok("band", &at));
    assert!(!names_ok("band", &format!("{at}x")));
    assert!(!names_ok("", "Vox 1"));
    assert!(!names_ok("band", ""));
    assert!(!names_ok(&format!("{at}x"), "Vox 1"));
    assert_eq!(MAX_NAME, 256);
}

#[tokio::test]
async fn a_slow_socket_skips_to_the_newest_packet() {
    let (tx, mut rx) = broadcast::channel(64);
    for k in 0..10u8 {
        tx.send((3, Bytes::from(vec![k]))).unwrap();
    }
    // Ten waiting: the first that leaves at most four behind it.
    assert_eq!(next_packet(&mut rx, 3).await.unwrap()[0], 5);
    assert_eq!(next_packet(&mut rx, 3).await.unwrap()[0], 6);
    for k in 7..10u8 {
        assert_eq!(next_packet(&mut rx, 3).await.unwrap()[0], k);
    }
}

#[tokio::test]
async fn a_page_hears_only_its_own_turns_packets() {
    let (tx, mut rx) = broadcast::channel(64);
    tx.send((2, Bytes::from_static(b"old"))).unwrap();
    tx.send((3, Bytes::from_static(b"new"))).unwrap();
    assert_eq!(
        next_packet(&mut rx, 3).await.unwrap(),
        Bytes::from_static(b"new")
    );
    assert!(passes(3, 3, MAX_BEHIND));
    assert!(!passes(3, 3, MAX_BEHIND + 1));
    assert!(!passes(2, 3, 0));
    assert!(!passes(4, 3, 0));
}

/// The hub's end of a page's socket, without a network: the clock is paused.
struct Wire {
    from: UnboundedReceiver<Message>,
    to: UnboundedSender<Message>,
}

impl Stream for Wire {
    type Item = Result<Message, ()>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.from.poll_recv(cx).map(|message| message.map(Ok))
    }
}

impl Sink<Message> for Wire {
    type Error = ();

    fn poll_ready(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Result<(), ()>> {
        Poll::Ready(Ok(()))
    }

    fn start_send(self: Pin<&mut Self>, message: Message) -> Result<(), ()> {
        self.to.send(message).map_err(|_| ())
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Result<(), ()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_close(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Result<(), ()>> {
        Poll::Ready(Ok(()))
    }
}

/// What a page's program sees of a message; it is not told of a ping.
#[derive(Debug, Clone, PartialEq)]
enum Heard {
    /// The hub is there, and nothing more.
    There,
    /// A status, and of which track.
    Told(String, Option<String>),
    Packet(Vec<u8>),
}

struct Page {
    to: UnboundedSender<Message>,
    from: UnboundedReceiver<Message>,
    opened: Instant,
}

impl Page {
    fn open(listen: &Arc<Listen>) -> Self {
        let (to, from_page) = unbounded_channel();
        let (to_page, from) = unbounded_channel();
        let listen = Arc::clone(listen);
        tokio::spawn(async move {
            let mut wire = Wire {
                from: from_page,
                to: to_page,
            };
            let who = opener(([127, 0, 0, 1], 5000).into(), &HeaderMap::new());
            session(&mut wire, listen, Role::Engineer, 7, &who).await;
        });
        Self {
            to,
            from,
            opened: Instant::now(),
        }
    }

    fn says(&self, message: serde_json::Value) {
        let text = message.to_string();
        self.to.send(Message::Text(text.into())).unwrap();
    }

    fn starts(&self, track: &str) {
        self.says(json!({"type": "listen_start", "instance": "band", "track": track}));
    }

    /// What comes in the next `ms`, each with its time since the page opened in ms. A browser
    /// `answers` every ping by itself.
    async fn hears(&mut self, ms: u64, answers: bool) -> Vec<(u128, Heard)> {
        let until = Instant::now() + Duration::from_millis(ms);
        let mut all = Vec::new();
        while let Ok(Some(message)) = tokio::time::timeout_at(until, self.from.recv()).await {
            let heard = match message {
                Message::Ping(number) => {
                    if answers {
                        let _ = self.to.send(Message::Pong(number));
                    }
                    continue;
                }
                Message::Binary(packet) => Heard::Packet(packet.to_vec()),
                Message::Text(text) if text.is_empty() => Heard::There,
                Message::Text(text) => {
                    let told: serde_json::Value = serde_json::from_str(&text).unwrap();
                    let of = |key: &str| told[key].as_str().map(str::to_string);
                    Heard::Told(of("status").unwrap(), of("track"))
                }
                other => panic!("{other:?}"),
            };
            all.push((self.opened.elapsed().as_millis(), heard));
        }
        all
    }
}

fn told(status: &str, track: &str) -> Heard {
    Heard::Told(status.into(), Some(track.into()))
}

/// Without what only says that the hub is there.
fn news(all: Vec<(u128, Heard)>) -> Vec<(u128, Heard)> {
    all.into_iter()
        .filter(|(_, heard)| *heard != Heard::There)
        .collect()
}

/// A hub whose Live needs `call` for an answer, and has no rack to switch.
fn hub(call: Duration) -> Arc<Listen> {
    let (events, _records) = EventLog::channel(64);
    let (racks, jobs) = unbounded_channel();
    let lom: Lom = Arc::new(move |_: &str, _| {
        Box::pin(async move {
            tokio::time::sleep(call).await;
            Err("no answer".to_string())
        })
    });
    tokio::spawn(rack::run(jobs, lom, events.clone()));
    let set = |instance: &str| (instance == "band").then(|| "FOH Band".to_string());
    Listen::with_racks(events, Arc::new(set), Some(racks))
}

fn listeners(listen: &Listen) -> usize {
    let target = listen.status(std::time::Instant::now()).target;
    target.map_or(0, |t| t.listeners)
}

/// A packet of the turn the pages are in now.
fn plays(listen: &Listen, packet: u8) {
    let turn = *listen.turns.borrow();
    listen.packets.send((turn, vec![packet].into())).unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_page_that_never_answers_a_ping_frees_the_track() {
    let listen = hub(Duration::ZERO);
    let mut page = Page::open(&listen);
    page.starts("Vox 1");
    page.hears(60_000, true).await;
    assert_eq!(listeners(&listen), 1, "it answers");
    page.hears(25_000, false).await;
    assert_eq!(listeners(&listen), 1, "it may be asleep");
    page.hears(10_000, false).await;
    assert_eq!(listeners(&listen), 0, "it is gone");
    assert!(page.from.is_closed());
}

#[tokio::test(start_paused = true)]
async fn a_rack_that_takes_3_s_leaves_no_page_without_a_word() {
    let listen = hub(Duration::from_secs(3));
    let mut page = Page::open(&listen);
    page.starts("Vox 1");
    let all = page.hears(4_000, true).await;
    assert_eq!(news(all.clone()), [(3_000, told("listening", "Vox 1"))]);
    let mut before = 0;
    for (at, heard) in all {
        // A page takes a silence of 3 s for a dead connection.
        assert!(at - before <= 1_000, "{} ms, then {heard:?}", at - before);
        before = at;
    }
}

#[tokio::test(start_paused = true)]
async fn a_page_is_heard_while_its_rack_is_switched() {
    let listen = hub(Duration::from_secs(3));
    let mut page = Page::open(&listen);
    page.starts("Vox 1");
    page.hears(500, true).await;
    page.starts("Vox 2");
    page.hears(500, true).await;
    page.says(json!({"type": "listen_stop"}));
    let all = page.hears(9_000, true).await;
    let stopped = Heard::Told("stopped".into(), None);
    assert_eq!(news(all), [(1_000, stopped)], "and nothing of the racks");
    assert_eq!(listeners(&listen), 0);
}

#[tokio::test(start_paused = true)]
async fn why_there_is_no_sound_is_said_every_second_until_there_is_some() {
    let listen = hub(Duration::ZERO);
    let mut page = Page::open(&listen);
    page.starts("Vox 1");
    let all = news(page.hears(5_600, true).await);
    assert_eq!(all[0], (0, told("listening", "Vox 1")));
    assert_eq!(all[1], (2_000, told("no_source", "Vox 1")));
    let times: Vec<_> = all[2..].iter().map(|(at, _)| *at).collect();
    assert_eq!(times, [2_500, 3_500, 4_500, 5_500]);
    assert!(
        all[2..]
            .iter()
            .all(|(_, h)| *h == told("no_source", "Vox 1"))
    );

    plays(&listen, 1);
    let all = page.hears(1_500, true).await;
    let heard: Vec<_> = all.into_iter().map(|(_, heard)| heard).collect();
    let listening = told("listening", "Vox 1");
    assert_eq!(heard, [listening, Heard::Packet(vec![1]), Heard::There]);
    // Silent again: 2 s after the packet.
    let all = news(page.hears(1_000, true).await);
    assert_eq!(all[0], (7_600, told("no_source", "Vox 1")));
    // A stop ends it.
    page.says(json!({"type": "listen_stop"}));
    let all = news(page.hears(3_000, true).await);
    assert_eq!(all.len(), 1, "{all:?}");
}

#[tokio::test(start_paused = true)]
async fn a_page_hears_only_the_packets_of_its_own_turn() {
    let listen = hub(Duration::ZERO);
    let mut page = Page::open(&listen);
    page.starts("Vox 1");
    page.hears(100, true).await;
    let turn = *listen.turns.borrow();
    for of in [turn - 1, turn, turn + 1] {
        let packet = vec![u8::try_from(of).unwrap()].into();
        listen.packets.send((of, packet)).unwrap();
    }
    let all = news(page.hears(300, true).await);
    assert_eq!(all, [(100, Heard::Packet(vec![1]))]);
}

#[tokio::test(start_paused = true)]
async fn a_page_that_is_slow_goes_on_with_the_newest_packets() {
    let listen = hub(Duration::ZERO);
    let mut page = Page::open(&listen);
    page.starts("Vox 1");
    page.hears(100, true).await;
    (0..10).for_each(|n| plays(&listen, n));
    let all = news(page.hears(300, true).await);
    let packets: Vec<_> = (5..10).map(|n| (100, Heard::Packet(vec![n]))).collect();
    assert_eq!(all, packets);
}

#[tokio::test(start_paused = true)]
async fn a_page_behind_a_slow_tunnel_gets_nothing_until_it_has_caught_up() {
    let listen = hub(Duration::ZERO);
    let mut page = Page::open(&listen);
    page.starts("Vox 1");
    page.hears(100, true).await;
    let mut heard = Vec::new();
    for answers in [false, true] {
        // Fifty a second, 10 s long.
        let mut packets = 0;
        for n in 0..500 {
            plays(&listen, (n % 100) as u8);
            let all = news(page.hears(20, answers).await);
            assert!(all.iter().all(|(_, h)| *h != told("no_source", "Vox 1")));
            let is_packet = |(_, h): &&(u128, Heard)| matches!(h, Heard::Packet(_));
            packets += all.iter().filter(is_packet).count();
        }
        heard.push(packets);
    }
    // The pings before are answered with the next one that is.
    assert!((200..300).contains(&heard[0]), "{heard:?}");
    assert!((350..500).contains(&heard[1]), "{heard:?}");
}
