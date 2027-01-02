//! The recording of the band's mix end to end (#320) on two SimLive hosts,
//! the band (the transport, the songs, two strips, the return that sends the
//! mix) and the master (the track that brings it in, with its `FohMixer
//! Listen` device in a rack that is off, and the PA's return): a song is one
//! Ogg file of that track's tone as long as the song was, with the faders'
//! history beside it and each change's author; a page listening to the same
//! track, taking the hub to another one and leaving puts no hole in it; a
//! stream that stands for a second is a second of silence, counted; the
//! band set's place is known at any moment of the file, over a jump, a stop
//! and another tempo; a mute anywhere on the way starts nothing; and a hub
//! started again in a song goes on in a new file.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::time::Duration;

use fohmixer_hub::config::{Config, ReviewCfg, ReviewWayCfg};
use fohmixer_proto::client::ClientMsg;
use fohmixer_proto::listen::SAMPLE_RATE;
use fohmixer_proto::review::{
    REVIEW_INDEX, Recording, ReviewChange, ReviewEnd, ReviewHead, ReviewLine, ReviewMark,
    ReviewPart, ReviewPlace, ReviewStatus, position,
};
use serde_json::{Value, json};

use crate::listen::{audio, decode, packets, power, rms, send, told};
use crate::support::{Client, Host, TestHub, free_port, repo, runtime, serial};

const SECS_10: Duration = Duration::from_secs(10);
/// The master's track that brings the band's mix in, and the return beside
/// it whose device the page takes; the last return of each set is on the
/// mix's way.
const IN: &str = "Hand1 #";
const HALL: &str = "B-Main repro #";
const HALL_PATH: &str = "live_set return_tracks 1";
const VOX: &str = "live_set tracks 1 mixer_device volume";

/// Two strips of the band and the stage mics' button with STAGE AUT.
fn frame(dir: &Path) {
    let binding =
        |name: &str| json!({"instance": "band", "anchor": {"kind": "track", "name": name}});
    let strip = |name: &str, label: &str| json!({"kind": "strip", "strip_kind": "standard", "label": label, "binding": binding(name)});
    let frame = json!({"schema": 2, "default_page": "p", "pages": [{"id": "p", "title": "P",
        "rail": [{"kind": "stage", "aut": true, "label": "STAGE", "binding": binding("Mics Stage #")}],
        "rows": [{"sections": [{"kind": "group", "id": "g", "title": "G", "controls": [
            strip("Hand2 #", "VOX"), strip("Mics Stage #", "STAGE")]}]}]}]});
    std::fs::write(dir.join("layout.json"), frame.to_string()).unwrap();
}

/// The two Lives, a hub over them that records the mix, and its folder.
struct Rig {
    band: Host,
    master: Host,
    hub: TestHub,
    dir: tempfile::TempDir,
    port: u16,
}

impl Rig {
    async fn start() -> Self {
        let dir = tempfile::tempdir().unwrap();
        frame(dir.path());
        let port = free_port();
        let mut band = Host::start("band");
        let site = repo().join("sim").join("fixtures").join("test-site.json");
        let mut master = Host::start_listen("master", &site, port);
        for (at, hz) in [("track 0", 1000), ("return 0", 3000)] {
            let line = format!("listendev {at} add rack off");
            assert_eq!(master.listendev(&line), 1);
            assert_eq!(master.listendev(&format!("tone {at} {hz}")), hz);
        }
        for cue in [
            "add 0 031 Morning Light {C 120}",
            "add 400 SONG END",
            "add 500 057 Quiet Hill {D 120}",
        ] {
            assert!(band.cue(cue) > 0, "{cue}");
        }
        let hub = hub_over(dir.path(), &band, &mut master, port).await;
        Self {
            band,
            master,
            hub,
            dir,
            port,
        }
    }

    fn files(&self) -> Files {
        Files(folder(self.dir.path()))
    }

    /// Starts the hub again over the same Lives.
    async fn restart(self) -> Self {
        let Self {
            band,
            mut master,
            hub,
            dir,
            port,
        } = self;
        hub.stop().await;
        let hub = hub_over(dir.path(), &band, &mut master, port).await;
        Self {
            band,
            master,
            hub,
            dir,
            port,
        }
    }

    async fn review(&self, check: impl Fn(&ReviewStatus) -> bool) -> ReviewStatus {
        self.hub
            .status_until(SECS_10, |s| s.review.as_ref().is_some_and(&check))
            .await
            .review
            .unwrap()
    }

    /// Nothing is recorded, for `why`.
    async fn not_recording(&self, why: &str) {
        self.review(|r| !r.recording && r.why.as_deref() == Some(why))
            .await;
    }

    /// A file of `song` is being written with sound in it.
    async fn recording(&self, song: &str) -> ReviewStatus {
        self.review(|r| r.recording && r.song.as_deref() == Some(song) && r.seconds >= 1)
            .await
    }

    /// Everything stopped; the files stay as long as the folder is held.
    async fn stop(self) -> tempfile::TempDir {
        self.hub.stop().await;
        self.band.stop();
        self.master.stop();
        self.dir
    }
}

fn folder(dir: &Path) -> PathBuf {
    dir.join("review")
}

/// The recordings' folder.
struct Files(PathBuf);

impl Files {
    fn index(&self) -> Vec<Recording> {
        std::fs::read_to_string(self.0.join(REVIEW_INDEX))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    /// Every packet of a sound file, its two heads checked.
    fn sound(&self, file: &str) -> Vec<Vec<u8>> {
        let path = self.0.join(format!("{file}.opus"));
        let mut reader = ogg::PacketReader::new(std::fs::File::open(path).unwrap());
        let mut packets = Vec::new();
        while let Some(packet) = reader.read_packet().unwrap() {
            packets.push(packet.data);
        }
        assert!(packets[0].starts_with(b"OpusHead"));
        assert!(packets[1].starts_with(b"OpusTags"));
        packets.split_off(2)
    }

    /// The history of a file: its head and its lines.
    fn history(&self, file: &str) -> (ReviewHead, Vec<ReviewLine>) {
        let path = self.0.join(format!("{file}.jsonl"));
        let text = std::fs::read_to_string(path).unwrap();
        let mut lines = text.lines();
        let head = serde_json::from_str(lines.next().unwrap()).unwrap();
        (
            head,
            lines.map(|l| serde_json::from_str(l).unwrap()).collect(),
        )
    }
}

async fn hub_over(dir: &Path, band: &Host, master: &mut Host, port: u16) -> TestHub {
    let mut config = Config::defaults(dir);
    config.instances = vec![band.cfg(), master.cfg()];
    config.layout_poll_ms = 100;
    config.lufs.port = 0;
    config.claps.port = 0;
    config.claps.device_port = 0;
    config.listen.port = port;
    config.listen.sweep = None;
    let way = |instance: &str, track: &str| ReviewWayCfg {
        instance: instance.into(),
        track: track.into(),
        strip: None,
    };
    config.review = Some(ReviewCfg {
        instance: "master".into(),
        track: IN.into(),
        path: vec![way("band", HALL), way("master", IN), way("master", HALL)],
        songs: "band".into(),
        folder: folder(dir),
        keep_days: 365,
        max_gb: 60,
        min_free_gb: 0,
        services: Vec::new(),
        backing: None,
        hall: None,
        hall_strip: None,
        unheard: Vec::new(),
    });
    let hub = TestHub::start_config(config).await;
    assert!(master.listendev("listenload") >= 0);
    hub.status_until(SECS_10, |s| {
        s.layout.rev > 0 && s.instances.iter().all(|i| i.online)
    })
    .await;
    hub
}

/// The changes of `part` of a strip or a track of the way, in order.
fn changes(lines: &[ReviewLine], at: ReviewPlace, part: ReviewPart) -> Vec<&ReviewChange> {
    lines
        .iter()
        .flat_map(|l| &l.c)
        .filter(|c| c.at == at && c.p == part)
        .collect()
}

/// Every mark of a file, the head's first.
fn marks(head: &ReviewHead, lines: &[ReviewLine]) -> Vec<ReviewMark> {
    let lines = lines.iter().flat_map(|line| line.marks.clone());
    std::iter::once(head.mark.clone()).chain(lines).collect()
}

fn near(value: &Value, wanted: f64) -> bool {
    value.as_f64().is_some_and(|v| (v - wanted).abs() < 1e-3)
}

/// Where a file's holes are, for a failed check's words.
fn holes(files: &Files, recording: &Recording) -> Vec<(u64, u64)> {
    let (_, lines) = files.history(&recording.file);
    lines
        .iter()
        .filter_map(|l| l.hole_ms.map(|ms| (l.t, ms)))
        .collect()
}

/// Whether a file is as long as the time from its start to the next file's:
/// off by less than a hole, whole 20 ms packets.
fn whole(first: &Recording, next: &Recording) -> bool {
    let took = next.started_ms - first.started_ms;
    first.len_ms.abs_diff(took) <= 120
}

async fn stage_aut(client: &mut Client, on: bool) {
    client
        .send(&ClientMsg::SetHub {
            key: "stage_aut".into(),
            value: json!(on),
        })
        .await;
}

#[test]
fn a_song_is_a_file_of_the_mixs_tone_with_the_faders_and_who_moved_them() {
    let _serial = serial();
    runtime().block_on(async {
        let mut rig = Rig::start().await;
        let mut c = rig.hub.client().await;
        rig.not_recording("no song plays").await;
        assert_eq!(rig.master.listendev("listenrack track 0"), 0);
        let pages_track =
            |track: &str| json!({"type": "listen_start", "instance": "master", "track": track});

        assert!(rig.band.transport(true));
        let status = rig.recording("031 Morning Light").await;
        let first = status.file.unwrap();
        assert_eq!(rig.master.listendev("listenrack track 0"), 1);
        // A page's own listen shares the mix's device, takes another track
        // and leaves: the recording keeps its rack and its sound.
        let mut page = audio(&rig.hub).await;
        send(&mut page, pages_track(IN)).await;
        assert_eq!(told(&mut page).await["status"], "listening");
        packets(&mut page, 10).await;
        let (left, _) = decode(&packets(&mut page, 25).await);
        assert!(power(&left, 1000.0) > 1000.0 * power(&left, 3000.0));
        send(&mut page, pages_track("A-Reverb #")).await;
        assert_eq!(told(&mut page).await["status"], "listening");
        let (left, _) = decode(&packets(&mut page, 25).await[10..]);
        assert!(power(&left, 3000.0) > 1000.0 * power(&left, 1000.0));
        send(&mut page, json!({"type": "listen_stop"})).await;
        assert_eq!(told(&mut page).await["status"], "stopped");
        assert_eq!(rig.master.listendev("listenrack track 0"), 1);

        // A page's fader, STAGE AUT's mute, then Live's own move and a
        // page's mute of the PA, which ends nothing, and its end.
        c.write("band", VOX, "value", json!(0.6), 1, true).await;
        stage_aut(&mut c, true).await;
        tokio::time::sleep(Duration::from_millis(900)).await;
        assert!((rig.band.param(VOX, "value", 0.4) - 0.4).abs() < 1e-3);
        for (muted, seq) in [(true, 2), (false, 3)] {
            c.write("master", HALL_PATH, "mute", json!(muted), seq, true)
                .await;
            tokio::time::sleep(Duration::from_millis(600)).await;
        }

        // The next song ends the file and starts its own.
        rig.band.song_time(510.0);
        rig.recording("057 Quiet Hill").await;
        let files = rig.files();
        let records = rig.hub.events();
        let _dir = rig.stop().await;
        let index = files.index();
        assert_eq!(index.len(), 2, "{index:?}");
        let (one, two) = (&index[0], &index[1]);
        assert_eq!((&one.file, one.ended), (&first, ReviewEnd::NextSong));
        assert_eq!((one.song.number, two.song.number), (31, 57));
        assert_eq!(two.ended, ReviewEnd::HubStopped);
        assert!(whole(one, two), "{index:?}");
        for recording in &index {
            let gaps = recording.gaps.unwrap();
            let holes = holes(&files, recording);
            assert_eq!((holes, gaps.dropped), (vec![], 0), "{recording:?}");
        }
        // The first one's lead: its rack was switched on first.
        assert!(one.gaps.unwrap().lead_ms < 1_500, "{one:?}");
        assert!(two.gaps.unwrap().lead_ms < 200, "the listen went on");

        let sound = files.sound(&one.file);
        assert_eq!(sound.len() as u64 * 20, one.len_ms);
        let lead = usize::try_from(one.gaps.unwrap().lead_ms / 20).unwrap();
        let (left, right) = decode(&sound[lead + 10..]);
        let (l, r) = (rms(&left), rms(&right));
        assert!((l - 0.354).abs() < 0.05, "left rms {l}");
        assert!((r - 0.177).abs() < 0.03, "right rms {r}");
        assert!(power(&left, 1000.0) > 1000.0 * power(&left, 3000.0));

        let (head, lines) = files.history(&one.file);
        assert_eq!(
            (head.song.name.as_str(), head.started_ms),
            ("Morning Light", one.started_ms)
        );
        let way: Vec<_> = head
            .path
            .iter()
            .map(|w| (w.instance.as_str(), w.track.as_str(), w.state.mute))
            .collect();
        let open = Some(false);
        let wanted = [
            ("band", HALL, open),
            ("master", IN, open),
            ("master", HALL, open),
        ];
        assert_eq!((&way[..], head.tap), (&wanted[..], 1));
        assert!(near(&json!(head.path[1].state.volume), 0.85), "{head:?}");
        let strips: Vec<_> = head
            .strips
            .iter()
            .map(|s| (s.instance.as_str(), s.track.as_deref(), s.label.as_str()))
            .collect();
        assert_eq!(
            strips,
            [
                ("band", Some("Hand2 #"), "VOX"),
                ("band", Some("Mics Stage #"), "STAGE")
            ]
        );
        assert!(near(&json!(head.strips[0].state.volume), 0.8), "{head:?}");
        let volumes = changes(&lines, ReviewPlace::Strip(0), ReviewPart::Volume);
        assert_eq!(volumes.len(), 2, "{volumes:?}");
        assert!(near(&volumes[0].v, 0.6), "{volumes:?}");
        assert!(volumes[0].by.starts_with("page "), "{volumes:?}");
        assert!(near(&volumes[1].v, 0.4), "{volumes:?}");
        assert_eq!(volumes[1].by, "live", "{volumes:?}");
        let stage = changes(&lines, ReviewPlace::Strip(1), ReviewPart::Mute);
        assert_eq!(
            stage
                .iter()
                .map(|c| (&c.v, c.by.as_str()))
                .collect::<Vec<_>>(),
            [(&json!(true), "rule:stage_aut")]
        );
        let muted = changes(&lines, ReviewPlace::Path(2), ReviewPart::Mute);
        let values: Vec<_> = muted.iter().map(|c| c.v.clone()).collect();
        assert_eq!(values, [json!(true), json!(false)]);
        assert!(muted.iter().all(|c| c.by.starts_with("page ")), "{muted:?}");
        // How loud each second is: the tone's -11.1 dB from its start on.
        let loud: Vec<(u64, f64)> = lines
            .iter()
            .filter_map(|l| l.rms.map(|rms| (l.t, rms)))
            .collect();
        assert_eq!(loud.len() as u64, one.len_ms.div_ceil(1_000));
        assert_eq!(loud.last().unwrap().0, one.len_ms);
        assert_eq!((loud[0].0, loud[1].0), (1_000, 2_000));
        // The lead is in the first ones, the end's silence in the last.
        let whole = &loud[2..loud.len() - 2];
        assert!(!whole.is_empty(), "{loud:?}");
        assert!(
            whole.iter().all(|(_, rms)| (rms + 11.1).abs() < 0.3),
            "{loud:?}"
        );
        let (head, _) = files.history(&two.file);
        assert_eq!(head.path[2].state.mute, Some(false));
        assert!(near(&json!(head.strips[0].state.volume), 0.4), "{head:?}");
        assert_eq!(head.strips[1].state.mute, Some(true), "the whole state");
        assert!(head.mark.beat.is_some_and(|b| b >= 510.0), "{head:?}");

        let steps: Vec<&Value> = records
            .iter()
            .filter(|r| r["ev"] == "review")
            .map(|r| &r["step"])
            .collect();
        assert_eq!(steps, ["start", "end", "start"]);
    });
}

#[test]
fn a_stream_that_stands_for_a_second_is_a_second_of_silence_in_a_file_of_full_length() {
    let _serial = serial();
    runtime().block_on(async {
        let mut rig = Rig::start().await;
        rig.not_recording("no song plays").await;
        assert!(rig.band.transport(true));
        rig.recording("031 Morning Light").await;
        assert_eq!(rig.master.listendev("listenpause track 0 1000"), 1000);
        let status = rig.review(|r| r.gaps.holes == 1).await;
        let at = status.seconds;
        rig.review(|r| r.seconds > at).await;
        rig.band.song_time(510.0);
        rig.recording("057 Quiet Hill").await;
        let files = rig.files();
        let _dir = rig.stop().await;
        let index = files.index();
        let one = &index[0];
        assert!(whole(one, &index[1]), "{index:?}");
        let gaps = one.gaps.unwrap();
        // The history says where: nothing is heard over it.
        let holes = holes(&files, one);
        assert_eq!((gaps.holes, gaps.dropped), (1, 0), "{holes:?}");
        assert!((800..=1_300).contains(&gaps.hole_ms), "{gaps:?}");
        assert_eq!((holes.len(), holes[0].1), (1, gaps.hole_ms));
        let from = holes[0].0;
        assert!(from >= 1_000 && from + gaps.hole_ms < one.len_ms, "{from}");
        // The silence stands where the stream stood, the tone around it
        // (the last moments' sound may be on its way into the next file).
        let sound = files.sound(&one.file);
        assert_eq!(sound.len() as u64 * 20, one.len_ms);
        let lead = usize::try_from(gaps.lead_ms / 20).unwrap();
        let (left, _) = decode(&sound[lead..]);
        let ms = |ms: u64| usize::try_from(ms * u64::from(SAMPLE_RATE) / 1000).unwrap();
        let left = &left[..left.len() - ms(500)];
        let quiet: usize = left
            .chunks(ms(20))
            .filter(|frame| rms(frame) < 0.01)
            .count();
        assert!(
            (quiet as u64 * 20).abs_diff(gaps.hole_ms) <= 60,
            "{quiet} silent frames, {gaps:?}"
        );
        let end = &left[left.len() - ms(500)..];
        assert!((rms(end) - 0.354).abs() < 0.05, "it goes on");
        assert!(power(end, 1000.0) > 1000.0 * power(end, 3000.0));
    });
}

/// The band set's place as Live has it, and the UTC time it was read at.
async fn place(client: &mut Client) -> (f64, f64) {
    let before = utc_ms();
    let beat = client.get("band", "live_set", "current_song_time").await;
    (beat.as_f64().unwrap(), f64::midpoint(before, utc_ms()))
}

/// UTC now, ms.
fn utc_ms() -> f64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.unwrap().as_secs_f64() * 1000.0
}

#[test]
fn the_band_sets_place_is_known_at_any_moment_of_the_file() {
    let _serial = serial();
    runtime().block_on(async {
        let mut rig = Rig::start().await;
        let mut c = rig.hub.client().await;
        rig.not_recording("no song plays").await;
        assert!(rig.band.transport(true));
        rig.recording("031 Morning Light").await;
        // Read from Live itself: on the way, after a jump, at another tempo,
        // standing, and playing on.
        let wait = || tokio::time::sleep(Duration::from_millis(700));
        let mut truth = vec![place(&mut c).await];
        wait().await;
        truth.push(place(&mut c).await);
        assert_eq!(rig.band.song_time(200.0), 200.0);
        wait().await;
        truth.push(place(&mut c).await);
        c.set("band", "live_set", "tempo", json!(60.0)).await;
        wait().await;
        truth.push(place(&mut c).await);
        assert!(!rig.band.transport(false));
        wait().await;
        let standing = place(&mut c).await;
        truth.push(standing);
        assert!(rig.band.transport(true));
        wait().await;
        truth.push(place(&mut c).await);
        rig.band.song_time(510.0);
        rig.recording("057 Quiet Hill").await;

        let files = rig.files();
        let _dir = rig.stop().await;
        let index = files.index();
        let (head, lines) = files.history(&index[0].file);
        assert_eq!((head.song.number, head.song.start), (31, 0.0));
        let marks = marks(&head, &lines);
        for (beat, utc) in truth {
            let t = (utc - head.started_ms as f64) as u64;
            let told = position(&marks, t).unwrap();
            // Within a tenth of a second at 120 bpm, on a loaded machine.
            assert!((told - beat).abs() < 0.2, "at {t}: {told}, Live {beat}");
        }
        // A second at most between two marks while it plays; one jump, one
        // stop, one start, two tempos.
        for pair in marks.windows(2) {
            let apart = pair[1].t - pair[0].t;
            assert!(!pair[0].playing || apart <= 1_200, "{pair:?}");
        }
        let count = |f: &dyn Fn(&[ReviewMark]) -> bool| marks.windows(2).filter(|w| f(w)).count();
        assert_eq!(count(&|w| w[1].jump && w[1].beat < Some(500.0)), 1);
        assert_eq!(count(&|w| w[0].playing && !w[1].playing), 1);
        assert_eq!(count(&|w| !w[0].playing && w[1].playing), 1);
        assert_eq!(count(&|w| w[0].tempo != w[1].tempo), 1);
    });
}

#[test]
fn a_mute_on_the_way_starts_nothing_and_a_hub_started_in_a_song_goes_on_in_a_new_file() {
    let _serial = serial();
    runtime().block_on(async {
        let mut rig = Rig::start().await;
        let mut c = rig.hub.client().await;
        // The band set's own return, then the PA's: either one is enough.
        c.set("band", HALL_PATH, "mute", json!(true)).await;
        let why = format!("{HALL} is muted");
        rig.not_recording(&why).await;
        c.set("master", HALL_PATH, "mute", json!(true)).await;
        c.set("band", HALL_PATH, "mute", json!(false)).await;
        rig.not_recording(&why).await;
        assert!(rig.band.transport(true));
        let records = rig
            .hub
            .events_until(SECS_10, |r| r.iter().any(|e| e["ev"] == "review"))
            .await;
        let refused: Vec<&Value> = records.iter().filter(|r| r["ev"] == "review").collect();
        assert_eq!(refused.len(), 1);
        assert_eq!(
            (&refused[0]["step"], &refused[0]["song"], &refused[0]["why"]),
            (&json!("refused"), &json!("031 Morning Light"), &json!(why))
        );
        tokio::time::sleep(Duration::from_millis(600)).await;
        assert_eq!(rig.master.listendev("listenrack track 0"), 0);
        assert_eq!(rig.master.listendev("streamed track 0"), 0);
        // The PA opens in the middle of the song: it is recorded from there.
        c.set("master", HALL_PATH, "mute", json!(false)).await;
        rig.recording("031 Morning Light").await;

        let mut rig = rig.restart().await;
        rig.recording("031 Morning Light").await;
        assert!(!rig.band.transport(false));
        rig.review(|r| r.recording).await;
        let files = rig.files();
        let _dir = rig.stop().await;
        let index = files.index();
        let ends: Vec<_> = index.iter().map(|r| (r.song.number, r.ended)).collect();
        let stopped = (31, ReviewEnd::HubStopped);
        assert_eq!(ends, [stopped, stopped], "{index:?}");
        let places: Vec<f64> = index
            .iter()
            .map(|r| files.history(&r.file).0.mark.beat.unwrap())
            .collect();
        assert!(0.0 < places[0] && places[0] < places[1], "{places:?}");
    });
}
