//! What the review's page reads of the recordings (#320), over HTTP: a hub
//! with a folder of recordings the hub's own writer made, the layout, the
//! loudness, the mics' verdicts and the colours of that day.

use std::net::SocketAddr;
use std::path::Path;

use crate::support::{TestHub, http};
use fohmixer_hub::config::{Config, ReviewCfg, ReviewWayCfg, ServiceTime};
use fohmixer_hub::day_files::{date_of, file_name};
use fohmixer_hub::review::keep::{self, name_of};
use fohmixer_hub::review::opus_file::{OpusFile, SILENCE};
use fohmixer_hub::rules::lufs::history::{MinuteLine, PointMinute, encode};
use fohmixer_proto::client::ServerMsg;
use fohmixer_proto::layout::FaderLaw;
use fohmixer_proto::review::reads::{DayPart, ReviewDays, ReviewLooks, ReviewSongs};
use fohmixer_proto::review::view::VIEW;
use fohmixer_proto::review::{REVIEW_INDEX, Recording, ReviewEnd, ReviewSong};
use fohmixer_proto::roles::Role;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;

const DAY: i64 = 86_400_000;
const MINUTE: i64 = 60_000;

/// Yesterday's noon, UTC: the same day in every zone a test runs in, and
/// inside what the loudness is kept for.
fn noon() -> i64 {
    let now = fohmixer_hub::events::now_ms();
    now - now.rem_euclid(DAY) - DAY / 2
}

fn folder(dir: &Path) -> std::path::PathBuf {
    dir.join("review")
}

/// A recording of silence as the hub writes one: its three files' lines.
fn record(dir: &Path, at: i64, number: u16, secs: u64) -> Recording {
    let started_ms = at.unsigned_abs();
    let file = name_of(started_ms);
    let sound = keep::path_of(&folder(dir), &file, keep::SOUND);
    let out = std::fs::File::create(&sound).unwrap();
    let mut opus = OpusFile::new(out, 7, 312, "test", "Song").unwrap();
    for _ in 0..secs * 50 {
        opus.push(SILENCE.to_vec()).unwrap();
    }
    opus.finish().unwrap();
    let history = keep::path_of(&folder(dir), &file, keep::HISTORY);
    std::fs::write(history, format!("{{\"v\":1,\"of\":{number}}}\n")).unwrap();
    Recording {
        day: fohmixer_hub::day_files::ymd(date_of(at)),
        file,
        song: ReviewSong {
            number,
            name: "Song".into(),
            start: 0.0,
        },
        started_ms,
        len_ms: secs * 1000,
        bytes: std::fs::metadata(sound).unwrap().len(),
        gaps: None,
        ended: ReviewEnd::NextSong,
    }
}

async fn hub(dir: &Path, review: bool) -> TestHub {
    let strip = |name: &str, lufs: Value| {
        json!({"kind": "strip", "strip_kind": "standard", "lufs": lufs,
            "binding": {"instance": "band", "anchor": {"kind": "track", "name": name}}})
    };
    let layout = json!({"schema": 2, "config": {"fader_law": "touchosc"}, "default_page": "p", "pages": [{"id": "p", "title": "P",
    "rows": [{"sections": [{"kind": "group", "id": "g", "title": "G", "color": "#1E3A1E",
        "controls": [strip("VOX #", json!({"target": -20})), strip("BACKING #", json!({}))]
    }]}]}]});
    std::fs::write(dir.join("layout.json"), layout.to_string()).unwrap();
    let mut config = Config::defaults(dir);
    config.instances = vec![fohmixer_hub::config::InstanceCfg {
        name: "band".into(),
        port: crate::support::free_port(),
        link: None,
        mixer: None,
    }];
    config.lufs.port = 0;
    config.claps.port = 0;
    config.claps.device_port = 0;
    config.listen.port = 0;
    let day = jiff_weekday(noon());
    config.review = review.then(|| ReviewCfg {
        instance: "band".into(),
        track: "Band In".into(),
        path: vec![ReviewWayCfg {
            instance: "band".into(),
            track: "Band In".into(),
            strip: None,
        }],
        songs: "band".into(),
        folder: folder(dir),
        keep_days: 365,
        max_gb: 60,
        min_free_gb: 0,
        services: vec![ServiceTime::try_from(format!("{day} 00:00")).unwrap()],
        backing: Some("BACKING".into()),
        hall: None,
        hall_strip: None,
        unheard: vec!["AIR".into()],
    });
    let hub = TestHub::start_config(config).await;
    hub.status_until(std::time::Duration::from_secs(5), |s| s.layout.rev > 0)
        .await;
    hub
}

/// The day of the week as `[review] services` writes it, from the UTC day.
fn jiff_weekday(ms: i64) -> &'static str {
    // 1.1.1970 was a Thursday.
    const DAYS: [&str; 7] = ["thu", "fri", "sat", "sun", "mon", "tue", "wed"];
    DAYS[(ms.div_euclid(DAY)).rem_euclid(7) as usize]
}

/// `GET path` with a `Range` header: the code, the head and the bytes.
async fn range(addr: SocketAddr, login: &str, path: &str, range: &str) -> (u16, String, Vec<u8>) {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    let request = format!(
        "GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nCookie: {login}\r\n{range}\r\n"
    );
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut bytes = Vec::new();
    stream.read_to_end(&mut bytes).await.unwrap();
    let end = bytes.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head = String::from_utf8(bytes[..end].to_vec()).unwrap();
    let code = head.split(' ').nth(1).unwrap().parse().unwrap();
    (code, head.to_lowercase(), bytes[end + 4..].to_vec())
}

#[tokio::test]
async fn the_engineers_login_reads_the_day_its_songs_and_a_recording() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(folder(dir.path())).unwrap();
    let at = noon();
    let first = record(dir.path(), at, 1, 60);
    let second = record(dir.path(), at + 5 * MINUTE, 2, 30);
    let short = record(dir.path(), at + 9 * MINUTE, 3, 19);
    for recording in [&first, &second, &short] {
        keep::append(&folder(dir.path()), recording).unwrap();
    }
    // The one being written has its files, and no line in the index.
    let now = record(dir.path(), at + 12 * MINUTE, 4, 25);
    // Its loudness: a minute of the first song, both strips.
    let point = |name: &str, reading: i16, fader: i16| PointMinute {
        instance: "band".into(),
        target: format!("live_set tracks[name={name}]"),
        values: encode(&[reading; 60]),
        faders: Some(encode(&[fader; 60])),
    };
    let minute = MinuteLine {
        m: at,
        points: vec![point("VOX #", -250, 0), point("BACKING #", -200, -30)],
        sets: Vec::new(),
    };
    let lufs = dir.path().join("lufs");
    std::fs::create_dir_all(&lufs).unwrap();
    std::fs::write(
        lufs.join(file_name("lufs", date_of(at))),
        minute.text() + "\n",
    )
    .unwrap();
    let trim = json!({"kind": "mic", "day": first.day, "instance": "band", "target": "t",
        "label": "VOX", "goal": -20, "first": 1, "last": 2, "secs": 600, "level": -250, "off": 5,
        "trim": null, "parts": []});
    let trims = dir.path().join("trim");
    std::fs::create_dir_all(&trims).unwrap();
    std::fs::write(
        trims.join(file_name("trim", date_of(at))),
        format!("{trim}\n"),
    )
    .unwrap();
    std::fs::write(
        dir.path().join("colors.json"),
        json!({"colors": {"band": {"VOX": "teal"}}}).to_string(),
    )
    .unwrap();

    let hub = hub(dir.path(), true).await;
    let login = hub.login_as(Role::Engineer).await;
    let get = |path: String| {
        let (addr, login) = (hub.addr, login.clone());
        async move { http(addr, "GET", &path, Some(&login), None).await }
    };
    let (code, body) = get("/api/review/days".into()).await;
    assert_eq!(code, 200, "{body}");
    let days: ReviewDays = serde_json::from_value(body).unwrap();
    assert_eq!(days.days, std::slice::from_ref(&first.day));

    let (code, body) = get(format!("/api/review/songs?day={}", first.day)).await;
    assert_eq!(code, 200, "{body}");
    let songs: ReviewSongs = serde_json::from_value(body).unwrap();
    let files: Vec<&str> = songs.songs.iter().map(|s| s.file.as_str()).collect();
    assert_eq!(files, [first.file.as_str(), second.file.as_str()]);
    assert!(songs.songs.iter().all(|s| s.part == DayPart::Service));
    assert_eq!(songs.songs[1].clock_s, songs.songs[0].clock_s + 300);
    // Before the fader; nothing is known of the second song.
    assert_eq!(songs.songs[0].backing, Some(-170));
    assert_eq!(songs.songs[1].backing, None);
    let mics: Vec<_> = songs
        .mics
        .iter()
        .map(|m| (m.label.as_str(), m.off))
        .collect();
    assert_eq!(mics, [("VOX", Some(5))]);
    let (code, _) = get("/api/review/songs?day=yesterday".into()).await;
    assert_eq!(code, 400);

    let (code, body) = get(format!("/api/review/history?file={}", first.file)).await;
    assert_eq!((code, body), (200, json!({"v": 1, "of": 1})));

    let (code, body) = get(format!("/api/review/looks?file={}", first.file)).await;
    assert_eq!(code, 200, "{body}");
    let looks: ReviewLooks = serde_json::from_value(body).unwrap();
    let [vox, backing] = &looks.strips[..] else {
        panic!("two strips: {looks:?}");
    };
    assert_eq!(
        (vox.label.as_str(), vox.color.map(|c| c.as_str())),
        ("VOX", Some("teal"))
    );
    assert_eq!((vox.home_db, vox.lufs.unwrap().target), (None, Some(-20)));
    assert_eq!(vox.readings, [Some(-250); 60]);
    assert_eq!((backing.color, backing.readings[0]), (None, Some(-200)));
    assert_eq!(looks.law, FaderLaw::Touchosc);
    // Which strips can be heard on it at all.
    assert_eq!(
        (looks.songs.as_str(), &looks.unheard[..]),
        ("band", &["AIR".to_string()][..])
    );

    // The sound, whole and in parts, as a player asks for it.
    let sound =
        std::fs::read(keep::path_of(&folder(dir.path()), &first.file, keep::SOUND)).unwrap();
    let path = format!("/api/review/sound?file={}", first.file);
    let ask = |header: &'static str| range(hub.addr, &login, &path, header);
    let (code, head, body) = ask("").await;
    assert_eq!((code, body.len()), (200, sound.len()));
    assert_eq!(body, sound);
    for part in [
        "content-type: audio/ogg",
        "accept-ranges: bytes",
        "cache-control: no-store",
    ] {
        assert!(head.contains(part), "{part} in {head}");
    }
    let (code, head, body) = ask("Range: bytes=100-199\r\n").await;
    assert_eq!((code, &body[..]), (206, &sound[100..200]));
    let whole = sound.len();
    assert!(
        head.contains(&format!("content-range: bytes 100-199/{whole}")),
        "{head}"
    );
    let (code, _, body) = ask("Range: bytes=-10\r\n").await;
    assert_eq!((code, &body[..]), (206, &sound[whole - 10..]));
    let (code, head, _) = ask("Range: bytes=9999999-\r\n").await;
    assert_eq!(code, 416);
    assert!(
        head.contains(&format!("content-range: bytes */{whole}")),
        "{head}"
    );

    // Only the index's own names open a file.
    std::fs::write(dir.path().join("review").join("notes.opus"), "x").unwrap();
    for name in [
        now.file.as_str(),
        "notes",
        REVIEW_INDEX,
        "..%2Flayout",
        "..%2f..%2fetc%2fpasswd",
        "%00",
        "",
    ] {
        for read in ["history", "sound", "looks"] {
            let (code, body) = get(format!("/api/review/{read}?file={name}")).await;
            assert_eq!(
                (code, &body["code"]),
                (404, &json!("NO_RECORDING")),
                "{read} {name}"
            );
        }
    }
    let (code, _) = http(hub.addr, "GET", &path, None, None).await;
    assert_eq!(code, 401, "without a login");
    let mbc = hub.login_as(Role::Mbc).await;
    let (code, body) = http(hub.addr, "GET", &path, Some(&mbc), None).await;
    assert_eq!((code, &body["code"]), (403, &json!("ROLE")));
    let (code, _) = http(hub.addr, "POST", "/api/review/days", Some(&login), None).await;
    assert_eq!(code, 405, "nothing is written");
    hub.stop().await;
}

#[tokio::test]
async fn a_hub_that_records_nothing_has_no_days() {
    let dir = tempfile::tempdir().unwrap();
    let hub = hub(dir.path(), false).await;
    assert_eq!(
        hub.get("/api/review/days").await,
        (200, json!({"days": []}))
    );
    let (code, body) = hub.get("/api/review/songs?day=2026-12-20").await;
    let none = json!({"day": "2026-12-20", "songs": [], "mics": []});
    assert_eq!((code, body), (200, none));
    let file = name_of(noon().unsigned_abs());
    let (code, _) = hub.get(&format!("/api/review/sound?file={file}")).await;
    assert_eq!(code, 404);
    hub.stop().await;
}

#[tokio::test]
async fn what_the_page_leaves_out_is_one_choice_and_outlives_the_hub() {
    let dir = tempfile::tempdir().unwrap();
    let first = hub(dir.path(), true).await;
    let login = first.login_as(Role::Engineer).await;
    let ask = |method: &'static str, login: Option<String>, body: Option<Value>| {
        let addr = first.addr;
        async move { http(addr, method, VIEW, login.as_deref(), body.as_ref()).await }
    };
    let choice = json!({"hidden": [{"instance": "band", "label": "KEYS"}]});
    let engineer = || Some(login.clone());
    let none = json!({"hidden": []});
    assert_eq!(ask("GET", engineer(), None).await, (200, none.clone()));
    let (code, _) = ask("PUT", engineer(), Some(choice.clone())).await;
    assert_eq!(code, 204);
    assert_eq!(ask("GET", engineer(), None).await, (200, choice.clone()));

    // What is no choice changes nothing.
    let nameless = json!({"hidden": [{"instance": "band", "label": " "}]});
    for wrong in [json!({"hidden": 1}), json!({"shown": []}), nameless] {
        let (code, body) = ask("PUT", engineer(), Some(wrong)).await;
        assert_eq!((code, &body["code"]), (400, &json!("BAD_VIEW")), "{body}");
    }
    let (code, _) = ask("PUT", None, Some(none.clone())).await;
    assert_eq!(code, 401, "without a login");
    let mbc = first.login_as(Role::Mbc).await;
    let (code, body) = ask("PUT", Some(mbc), Some(none)).await;
    assert_eq!((code, &body["code"]), (403, &json!("ROLE")));
    first.stop().await;

    let again = hub(dir.path(), true).await;
    assert_eq!(again.get(VIEW).await, (200, choice));
    again.stop().await;
}

/// Whether a page of `role` is told that there are recordings to look over.
async fn told(hub: &TestHub, role: Role) -> bool {
    match hub.client_as(role).await.hello {
        ServerMsg::Hello { review, .. } => review,
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn the_engineers_page_hears_that_the_hub_keeps_recordings() {
    let dir = tempfile::tempdir().unwrap();
    let recording = hub(dir.path(), true).await;
    assert!(told(&recording, Role::Engineer).await);
    assert!(!told(&recording, Role::Mbc).await, "it may not read them");
    recording.stop().await;
    let dir = tempfile::tempdir().unwrap();
    let without = hub(dir.path(), false).await;
    assert!(!told(&without, Role::Engineer).await);
    without.stop().await;
}
