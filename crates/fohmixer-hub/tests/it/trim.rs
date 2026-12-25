//! The input trims end to end (#319): SimLive holds a mic's `Trim IN`
//! Utility and its LUFS device; the hub reads the trim, judges what is sung
//! against the target, writes a page's value and keeps the day.
#![cfg(unix)]

use std::net::UdpSocket;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::support::{Client, Host, TestHub, free_port, http, repo, runtime, serial};
use fohmixer_hub::config::Config;
use fohmixer_hub::day_files;
use fohmixer_hub::rules::lufs::verdict::{Judge, Mic};
use fohmixer_proto::client::{ClientMsg, ServerMsg};
use fohmixer_proto::roles::Role;
use fohmixer_proto::trim::{ChangeBy, KeptLine, MicLine, TrimDays, TrimItem, value_of};
use serde_json::{Value, json};

const SECS_5: Duration = Duration::from_secs(5);
const TRACK: &str = "live_set tracks 1";
/// The trim's `Output` in the fixture below: the track's third device.
const OUTPUT: &str = "live_set tracks 1 devices 2 parameters 1";

fn udp_port() -> u16 {
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    socket.local_addr().unwrap().port()
}

/// The test site with a trim of −4 dB on its second track, armed.
fn site(dir: &Path) -> PathBuf {
    let path = repo().join("sim").join("fixtures").join("test-site.json");
    let mut spec: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let track = &mut spec["tracks"][1];
    track["arm"] = json!(true);
    track["devices"].as_array_mut().unwrap().push(json!({
        "template": "plain", "name": "Trim IN 1", "class_name": "StereoGain",
        "parameters": [
            {"name": "Output", "value": value_of(-40), "min": -1.0, "max": 1.0}
        ]
    }));
    let path = dir.join("site.json");
    std::fs::write(&path, spec.to_string()).unwrap();
    path
}

/// The day so far, as a hub that ran before left it: 118 counted seconds,
/// so a verdict comes within a few more.
fn sung_before(dir: &Path) {
    let now = fohmixer_hub::events::now_ms();
    let mut judge = Judge::default();
    judge.begin(&day_files::ymd(day_files::date_of(now)));
    let mic = Mic {
        instance: "band",
        target: TRACK,
        label: "Vox 1",
        goal: -25,
    };
    judge.trim(&mic, Some(-40));
    for s in 0..118 {
        judge.second(&mic, now - 200_000 + s * 1000, -293, None);
    }
    let folder = dir.join("trim");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("today.json"),
        serde_json::to_string(&judge).unwrap(),
    )
    .unwrap();
}

async fn hub(dir: &Path, host: &Host, port: u16) -> TestHub {
    let frame = json!({"schema": 2, "default_page": "p", "pages": [{"id": "p", "title": "P",
        "rows": [{"sections": [{"kind": "group", "id": "lufs", "title": "LUFS", "tags": "LUFS"}]}]}]});
    std::fs::write(dir.join("layout.json"), frame.to_string()).unwrap();
    let mut config = Config::defaults(dir);
    config.instances = vec![host.cfg()];
    config.layout_poll_ms = 100;
    config.lufs.port = port;
    config.lufs.sweep = None;
    let hub = TestHub::start_config(config).await;
    hub.status_until(SECS_5, |s| s.instances.iter().all(|i| i.online))
        .await;
    hub
}

/// Waits for a list whose mic `pred` takes.
async fn mic(client: &mut Client, pred: impl Fn(&TrimItem) -> bool) -> TrimItem {
    client
        .wait(Duration::from_secs(12), |m| match m {
            ServerMsg::Trims { items } => items.iter().find(|i| pred(i)).cloned(),
            _ => None,
        })
        .await
}

/// The mic's one trim: its value and what it was.
fn trim_of(item: &TrimItem) -> Option<(i16, Option<i16>)> {
    let trim = item.trims.first()?;
    Some((trim.tenths?, trim.was))
}

/// The kept days once `pred` takes them (the store's thread writes them).
async fn days(hub: &TestHub, pred: impl Fn(&TrimDays) -> bool) -> TrimDays {
    let until = tokio::time::Instant::now() + SECS_5;
    loop {
        let (code, body) = hub.get("/api/trim/days").await;
        assert_eq!(code, 200, "{body}");
        let days: TrimDays = serde_json::from_value(body).unwrap();
        if pred(&days) {
            return days;
        }
        assert!(tokio::time::Instant::now() < until, "{days:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[test]
fn a_mic_is_judged_its_trim_is_written_and_a_reopened_set_says_what_it_was() {
    let _serial = serial();
    runtime().block_on(async {
        let port = udp_port();
        let live_port = free_port();
        let dir = tempfile::tempdir().unwrap();
        sung_before(dir.path());
        let site = site(dir.path());
        let mut host = Host::start_lufs_at("band", &site, port, live_port);
        let marker = r#""Vox 1" +G:LUFS +LUFS:-25"#;
        assert_eq!(host.tuner("track", 1, "set", marker), 1);
        let hub = hub(dir.path(), &host, port).await;
        let mut client = hub.client().await;
        let read = mic(&mut client, |i| trim_of(i).is_some()).await;
        assert_eq!(
            (read.target.as_str(), read.label.as_str()),
            (TRACK, "Vox 1")
        );
        assert_eq!(trim_of(&read), Some((-40, None)));
        assert_eq!((read.goal, read.off, read.minutes), (-25, None, 1));

        // Sung at −29.3 while the set stands: no second counts.
        assert_eq!(host.maxdev("maxdev lufs track 1 add rack"), 1);
        assert_eq!(host.maxdev("lufs track 1 -293 -293"), 1);
        tokio::time::sleep(Duration::from_millis(2500)).await;
        assert_eq!(hub.status().await.lufs.trims[0].off, None);
        // It plays: the verdict and the hint come.
        assert!(host.transport(true));
        let judged = mic(&mut client, |i| i.off.is_some()).await;
        assert_eq!(
            (judged.level, judged.off, judged.hint),
            (Some(-293), Some(4), Some(4))
        );

        // A page writes the trim.
        client
            .send(&ClientMsg::SetTrim {
                id: "t1".into(),
                instance: "band".into(),
                target: TRACK.into(),
                device: "Trim IN 1".into(),
                tenths: 0,
            })
            .await;
        let written = mic(&mut client, |i| trim_of(i) == Some((0, None))).await;
        assert_eq!((written.off, written.hint), (None, None), "judged anew");
        assert_eq!(written.trims[0].unsaved.and_then(|u| u.old), Some(-40));
        client
            .wait(SECS_5, |m| match m {
                ServerMsg::Result { id, data } if id == "t1" => Some(data.clone()),
                _ => None,
            })
            .await;
        assert_eq!(host.sets("value", OUTPUT), 1);
        let kept = days(&hub, |d| !d.changes.is_empty() && !d.lines.is_empty()).await;
        assert_eq!(kept.lines.len(), 1);
        let line: &MicLine = &kept.lines[0];
        assert_eq!(
            (line.label.as_str(), line.off, line.trim),
            ("Vox 1", Some(4), Some(-40))
        );
        let change = &kept.changes[0];
        assert_eq!(
            (change.old, change.new, change.by),
            (-40, 0, ChangeBy::Page)
        );

        // The set was not saved: opened again it has the old trim.
        client.clear();
        host.stop();
        mic(&mut client, |i| i.trims.is_empty()).await;
        let mut host = Host::start_lufs_at("band", &site, port, live_port);
        assert_eq!(host.tuner("track", 1, "set", marker), 1);
        let opened = mic(&mut client, |i| trim_of(i).is_some()).await;
        assert_eq!(trim_of(&opened), Some((-40, Some(0))));

        // Turned by hand in Live: taken once it rests, and nothing is asked.
        let hand = host.param(OUTPUT, "value", value_of(15));
        assert!((hand - value_of(15)).abs() < 1e-6);
        mic(&mut client, |i| trim_of(i) == Some((15, None))).await;
        let by = |d: &TrimDays| -> Vec<_> { d.changes.iter().map(|c| c.by).collect() };
        let kept = days(&hub, |d| d.changes.len() == 3).await;
        assert_eq!(by(&kept), [ChangeBy::Page, ChangeBy::Set, ChangeBy::Live]);
        hub.stop().await;
        host.stop();
    });
}

/// A kept line of `instance`.
fn line(instance: &str, day: &str) -> String {
    let line = KeptLine::Mic(MicLine {
        day: day.into(),
        instance: instance.into(),
        target: TRACK.into(),
        label: "Vox 1".into(),
        goal: -25,
        first: 0,
        last: 1000,
        secs: 600,
        level: Some(-293),
        off: Some(4),
        trim: Some(-40),
        parts: Vec::new(),
    });
    serde_json::to_string(&line).unwrap() + "\n"
}

#[tokio::test]
async fn the_kept_days_are_never_deleted_and_an_mbc_login_reaches_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("trim");
    std::fs::create_dir(&folder).unwrap();
    for day in ["2025-03-02", "2026-12-13", "2026-12-20"] {
        let text = line("band", day) + &line("mbc", day);
        std::fs::write(folder.join(format!("trim-{day}.jsonl")), text).unwrap();
    }
    let hub = TestHub::start(Vec::new(), dir.path()).await;
    let read = |body: Value| -> Vec<(String, String)> {
        let days: TrimDays = serde_json::from_value(body).unwrap();
        days.lines
            .into_iter()
            .map(|l| (l.instance, l.day))
            .collect()
    };
    let (code, body) = hub.get("/api/trim/days").await;
    assert_eq!(code, 200, "{body}");
    assert_eq!(read(body).len(), 6);
    let secret = std::fs::read_to_string(hub.dir.join("secrets").join("jwt_secret")).unwrap();
    let mbc =
        fohmixer_hub::auth::issue_token(secret.trim(), fohmixer_hub::auth::now_secs(), Role::Mbc)
            .unwrap();
    let path = "/api/trim/days?days=2";
    let (code, body) = http(hub.addr, "GET", path, Some(&mbc), None).await;
    assert_eq!(code, 200, "{body}");
    let own = ["2026-12-20", "2026-12-13"].map(|d| ("mbc".to_string(), d.to_string()));
    assert_eq!(read(body), own);
    let (code, _) = http(hub.addr, "GET", path, None, None).await;
    assert_eq!(code, 401);
    hub.stop().await;
}

#[test]
fn the_past_day_command_writes_a_day_once() {
    let dir = tempfile::tempdir().unwrap();
    let run = |words: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_fohmixer-hub"))
            .env("FOHMIXER_DATA", dir.path())
            .args(words)
            .output()
            .unwrap()
    };
    let bad = run(&["trim-day", "2026-12-20"]);
    assert_eq!(bad.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&bad.stderr).contains("usage: fohmixer-hub trim-day"));
    let words = ["trim-day", "2026-12-20", "09:00", "10:00"];
    let none = run(&words);
    assert_eq!(none.status.code(), Some(1));
    let said = String::from_utf8_lossy(&none.stderr).to_string();
    assert!(said.contains("lufs-2026-12-20.jsonl"), "{said}");
    // Three minutes of singing from 09:00 UTC.
    use fohmixer_hub::rules::lufs::history::{MinuteLine, PointMinute, SetMinute, encode};
    let nine: i64 = 1_797_757_200_000;
    let minutes: String = (0..3)
        .map(|m| {
            MinuteLine {
                m: nine + m * 60_000,
                points: vec![PointMinute {
                    instance: "band".into(),
                    target: TRACK.into(),
                    values: encode(&[-293; 60]),
                    faders: None,
                }],
                sets: vec![SetMinute {
                    instance: "band".into(),
                    plays: encode(&[1; 60]),
                    songs: encode(&[7; 60]),
                    names: Default::default(),
                }],
            }
            .text()
                + "\n"
        })
        .collect();
    let state = json!({"ev": "lufs", "ts": nine, "what": "state", "instance": "band",
        "target": TRACK, "label": "Vox 1", "state": "in"});
    for (folder, name, text) in [
        ("lufs", "lufs-2026-12-20.jsonl", minutes),
        ("logs", "events-2026-12-20.jsonl", state.to_string()),
    ] {
        std::fs::create_dir(dir.path().join(folder)).unwrap();
        std::fs::write(dir.path().join(folder).join(name), text).unwrap();
    }
    let done = run(&words);
    assert_eq!(done.status.code(), Some(0), "{done:?}");
    assert_eq!(
        String::from_utf8_lossy(&done.stdout),
        "Vox 1: \u{2212}29.3 LUFS, +4 dB to the target -25, 180 s\n"
    );
    let file = dir.path().join("trim").join("trim-2026-12-20.jsonl");
    let kept = std::fs::read_to_string(&file).unwrap();
    assert_eq!(
        run(&words).status.code(),
        Some(1),
        "refused the second time"
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), kept);
}
