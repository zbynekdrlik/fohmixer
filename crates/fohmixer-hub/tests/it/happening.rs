//! What goes on in the hall, told to another program (#334): `GET
//! /api/happening` of a hub whose Live has two loudness devices, a speaking
//! microphone's and the band's.
#![cfg(unix)]

use std::net::{SocketAddr, UdpSocket};
use std::path::Path;
use std::time::Duration;

use crate::support::{Client, Host, TestHub, repo, runtime, send, serial};
use fohmixer_hub::automation::{self, AutomationToken};
use fohmixer_hub::config::{Config, HappeningCfg, HappeningStripCfg};
use fohmixer_proto::client::ServerMsg;
use fohmixer_proto::happening::{Happening, HappeningKind};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const SECS_5: Duration = Duration::from_secs(5);
/// Invented tokens.
const TOKEN: &str = "test-happening-token-0123456789abcdef";
const SCENES_TOKEN: &str = "test-scenes-token-0123456789abcdef";
const PATH: &str = "/api/happening";

fn with_token(dir: &Path) {
    let token = AutomationToken::of(TOKEN).unwrap();
    automation::store(&automation::HAPPENING, dir, &token).unwrap();
}

fn happening() -> HappeningCfg {
    let strip = |label: &str| HappeningStripCfg {
        instance: "band".into(),
        label: label.into(),
    };
    HappeningCfg {
        speech: vec![strip("Talk")],
        music: vec![strip("Band"), strip("Gone")],
        songs: "band".into(),
    }
}

/// One request's answer as it comes.
struct Reader {
    stream: TcpStream,
    text: String,
}

impl Reader {
    async fn get(addr: SocketAddr, headers: &[(&str, &str)]) -> Self {
        let mut stream = TcpStream::connect(addr).await.unwrap();
        let mut request = format!("GET {PATH} HTTP/1.1\r\nHost: {addr}\r\n");
        for (name, value) in headers {
            request.push_str(&format!("{name}: {value}\r\n"));
        }
        request.push_str("\r\n");
        stream.write_all(request.as_bytes()).await.unwrap();
        let text = String::new();
        Self { stream, text }
    }

    /// Reads on; false: the answer has ended.
    async fn more(&mut self) -> bool {
        let mut bytes = [0u8; 4096];
        let read = tokio::time::timeout(Duration::from_secs(10), self.stream.read(&mut bytes));
        let n = read.await.expect("something within 10 s").unwrap_or(0);
        self.text.push_str(&String::from_utf8_lossy(&bytes[..n]));
        n > 0
    }

    /// The status code and what the answer says so far.
    async fn code(&mut self) -> (u16, &str) {
        while !self.text.contains("\r\n\r\n") {
            assert!(self.more().await, "an answer: {}", self.text);
        }
        let code = self.text.split_whitespace().nth(1).unwrap();
        (code.parse().unwrap(), &self.text)
    }

    /// The next state told (the head has a `data:` of its own, in the page
    /// policy).
    async fn state(&mut self) -> Option<Happening> {
        self.code().await;
        let head = self.text.find("\r\n\r\n").unwrap();
        loop {
            let body = &self.text[head..];
            if let Some(at) = body.find("data: ")
                && let Some(end) = body[at..].find('\n')
            {
                let state = serde_json::from_str(&body[at + 6..at + end]).unwrap();
                self.text.replace_range(head + 4..head + at + end, "");
                return Some(state);
            }
            if !self.more().await {
                return None;
            }
        }
    }

    /// The next state `pred` takes.
    async fn until(&mut self, what: &str, pred: impl Fn(&Happening) -> bool) -> Happening {
        let wait = async {
            loop {
                let state = self.state().await.expect("the stream goes on");
                if pred(&state) {
                    return state;
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(15), wait)
            .await
            .unwrap_or_else(|_| panic!("never told: {what}"))
    }
}

/// What an engineer's page is told next: the kind and since when.
async fn page_told(page: &mut Client) -> (HappeningKind, i64) {
    page.wait(SECS_5, |msg| match msg {
        ServerMsg::Happening { kind, since_ms } => Some((*kind, *since_ms)),
        _ => None,
    })
    .await
}

fn bearer() -> String {
    format!("Bearer {TOKEN}")
}

#[test]
fn a_reader_is_told_who_is_heard_until_the_hub_stops() {
    let _serial = serial();
    runtime().block_on(async {
        let port = {
            let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
            socket.local_addr().unwrap().port()
        };
        let site = repo().join("sim").join("fixtures").join("test-site.json");
        let mut host = Host::start_lufs("band", &site, port);
        let dir = tempfile::tempdir().unwrap();
        with_token(dir.path());
        let frame = json!({"schema": 2, "default_page": "p", "pages": [{"id": "p", "title": "P",
            "rows": [{"sections": [
                {"kind": "group", "id": "lufs", "title": "LUFS", "tags": "LUFS"}]}]}]});
        std::fs::write(dir.path().join("layout.json"), frame.to_string()).unwrap();
        let mut config = Config::defaults(dir.path());
        config.instances = vec![host.cfg()];
        config.layout_poll_ms = 100;
        config.lufs.port = port;
        config.lufs.sweep = None;
        config.happening = Some(happening());
        let hub = TestHub::start_config(config).await;
        hub.status_until(SECS_5, |s| s.instances[0].online).await;
        host.tuner("track", 1, "set", r#""Talk" +G:LUFS +LUFS"#);
        host.tuner("track", 2, "set", r#""Band" +G:LUFS +LUFS"#);
        hub.status_until(SECS_5, |s| s.lufs.strips.len() == 2).await;
        for track in [1, 2] {
            assert_eq!(
                host.maxdev(&format!("maxdev lufs track {track} add rack")),
                1
            );
            host.maxdev(&format!("lufs track {track} -700 -700"));
        }
        let auth = bearer();
        let mut reader = Reader::get(hub.addr, &[("Authorization", &auth)]).await;
        let (code, head) = reader.code().await;
        assert_eq!(code, 200);
        assert!(head.contains("text/event-stream"), "{head}");
        // The present state comes at once, and again although nothing is new.
        let first = reader.state().await.unwrap();
        assert_eq!(first.kind, HappeningKind::None);
        assert!(first.since_ms > 0 && first.at_ms >= first.since_ms);
        let again = reader
            .until("the same again", |s| s.at_ms >= first.at_ms + 1000)
            .await;
        assert_eq!(
            (again.kind, again.since_ms),
            (HappeningKind::None, first.since_ms)
        );

        host.maxdev("lufs track 1 -300 -300");
        let talk = reader
            .until("speech", |s| s.kind == HappeningKind::Speech)
            .await;
        let source = &talk.speech[0];
        assert_eq!((source.label.as_str(), source.sounds), ("Talk", true));
        assert_eq!(source.open, Some(true));
        assert!(talk.since_ms > first.since_ms);
        assert!(!talk.music[0].sounds && talk.music[1].open.is_none());
        // A page that comes now is told the same.
        let mut page = hub.client().await;
        let speech = (HappeningKind::Speech, talk.since_ms);
        assert_eq!(page_told(&mut page).await, speech);
        // The band's transport is told, and decides nothing.
        assert_eq!(talk.band.plays, Some(false));
        assert!(host.transport(true));
        let plays = reader
            .until("the transport", |s| s.band.plays == Some(true))
            .await;
        assert_eq!((plays.kind, plays.since_ms), speech);

        // The band plays and the speaker has ended: 3 s after the last word.
        host.maxdev("lufs track 2 -250 -250");
        host.maxdev("lufs track 1 -700 -700");
        let song = reader
            .until("music", |s| s.kind == HappeningKind::Music)
            .await;
        assert!(song.music[0].sounds && !song.speech[0].sounds);
        assert!(song.since_ms - talk.since_ms >= 3000, "{song:?} {talk:?}");
        let music = (HappeningKind::Music, song.since_ms);
        assert_eq!(page_told(&mut page).await, music);
        page.close().await;

        let status = hub.status_until(SECS_5, |s| s.happening.is_some()).await;
        let told = status.happening.unwrap();
        assert_eq!((told.token, told.readers), (true, 1));
        assert_eq!(told.missing, ["band Gone"]);
        assert_eq!(told.last.kind, HappeningKind::Music);
        let changes = hub
            .events_until(SECS_5, |r| {
                r.iter().filter(|e| e["ev"] == "happening").count() == 2
            })
            .await;
        let kinds: Vec<_> = changes.iter().filter(|e| e["ev"] == "happening").collect();
        assert_eq!(
            (&kinds[0]["kind"], &kinds[0]["was"]),
            (&json!("speech"), &json!("none"))
        );
        assert_eq!(
            (&kinds[1]["kind"], &kinds[1]["was"]),
            (&json!("music"), &json!("speech"))
        );
        assert_eq!(kinds[1]["missing"], json!(["band Gone"]));

        // An open stream does not hold the hub's stop up.
        let stopped = std::time::Instant::now();
        hub.stop().await;
        assert!(
            stopped.elapsed() < Duration::from_secs(4),
            "{:?}",
            stopped.elapsed()
        );
        while reader.state().await.is_some() {}
        host.stop();
    });
}

#[test]
fn only_its_own_token_on_the_lan_opens_it() {
    let _serial = serial();
    runtime().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let hub = TestHub::start(Vec::new(), dir.path()).await;
        let auth = bearer();
        let mut none_set = Reader::get(hub.addr, &[("Authorization", &auth)]).await;
        let (code, text) = none_set.code().await;
        assert_eq!(code, 503);
        assert!(text.contains("NO_AUTOMATION"), "{text}");
        hub.stop().await;

        let dir = tempfile::tempdir().unwrap();
        with_token(dir.path());
        let scenes = AutomationToken::of(SCENES_TOKEN).unwrap();
        automation::store(&automation::AUTOMATION, dir.path(), &scenes).unwrap();
        let hub = TestHub::start(Vec::new(), dir.path()).await;
        let scenes = format!("Bearer {SCENES_TOKEN}");
        let login = format!("Bearer {}", hub.login.trim_start_matches("fohmixer="));
        let proxy = ("cf-connecting-ip", "203.0.113.9");
        for (headers, want, word) in [
            (vec![], 401, "UNAUTHORIZED"),
            (vec![("Authorization", login.as_str())], 401, "UNAUTHORIZED"),
            // The scenes' token reads nothing here.
            (
                vec![("Authorization", scenes.as_str())],
                401,
                "UNAUTHORIZED",
            ),
            // Shut before the token is asked (here by the Access check; the
            // gate's own `LAN_ONLY` is in its unit tests).
            (vec![("Authorization", auth.as_str()), proxy], 403, ""),
            // The hub has no [happening].
            (vec![("Authorization", auth.as_str())], 503, "NO_HAPPENING"),
        ] {
            let mut reader = Reader::get(hub.addr, &headers).await;
            let (code, text) = reader.code().await;
            assert_eq!(code, want, "{text}");
            assert!(text.contains(word), "{text}");
        }
        // And this one writes no scene.
        let body = r#"{"name":"test"}"#;
        let write = format!(
            "POST /api/scene HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nAuthorization: {auth}\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            hub.addr,
            body.len()
        );
        assert_eq!(send(hub.addr, &write).await.0, 401);
        hub.stop().await;
    });
}
