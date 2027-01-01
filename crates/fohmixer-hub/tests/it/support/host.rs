//! `sim/host.py` processes (Unix: stopped with `kill -s TERM`).

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use fohmixer_hub::config::InstanceCfg;

use super::repo;

/// A `sim/host.py` process.
pub struct Host {
    child: Child,
    stdin: ChildStdin,
    lines: mpsc::Receiver<String>,
    pub port: u16,
    pub instance: String,
    logs: tempfile::TempDir,
}

impl Host {
    /// A host of `instance` on a port of its own.
    pub fn start(instance: &str) -> Self {
        Self::start_with(instance, 0, 0.0)
    }

    /// A host on `port` (0: the OS picks), its meters moving `meters_hz`
    /// times a second (0: still).
    pub fn start_with(instance: &str, port: u16, meters_hz: f64) -> Self {
        let site = repo().join("sim").join("fixtures").join("test-site.json");
        Self::start_site(instance, &site, port, meters_hz)
    }

    /// A host of the set `site` (a SimLive site fixture), otherwise as
    /// [`Host::start_with`].
    pub fn start_site(instance: &str, site: &Path, port: u16, meters_hz: f64) -> Self {
        Self::start_args(instance, site, port, meters_hz, &[])
    }

    /// A host of `site` whose Max devices send to the hub's LUFS port
    /// `lufs_port` on 127.0.0.1 (#151, `--lufs-port`).
    pub fn start_lufs(instance: &str, site: &Path, lufs_port: u16) -> Self {
        Self::start_lufs_at(instance, site, lufs_port, 0)
    }

    /// [`Host::start_lufs`] on `port`: a set opened again where the hub
    /// looks for it (#319).
    pub fn start_lufs_at(instance: &str, site: &Path, lufs_port: u16, port: u16) -> Self {
        Self::start_args(
            instance,
            site,
            port,
            0.0,
            &["--lufs-port".to_string(), lufs_port.to_string()],
        )
    }

    /// [`Host::start_lufs`] with its meters moving `meters_hz` times a
    /// second (#151 Task 13: Live's own values beside a meter device's).
    pub fn start_lufs_meters(instance: &str, site: &Path, lufs_port: u16, meters_hz: f64) -> Self {
        Self::start_args(
            instance,
            site,
            0,
            meters_hz,
            &["--lufs-port".to_string(), lufs_port.to_string()],
        )
    }

    /// A host of `site` whose Listen devices (#210) announce and stream to
    /// the hub's `listen_port`; each answers the hub's polls on a port of
    /// its own (#264).
    pub fn start_listen(instance: &str, site: &Path, listen_port: u16) -> Self {
        Self::start_args(
            instance,
            site,
            0,
            0.0,
            &["--listen-port".to_string(), listen_port.to_string()],
        )
    }

    fn start_args(
        instance: &str,
        site: &Path,
        port: u16,
        meters_hz: f64,
        extra: &[String],
    ) -> Self {
        let python = std::env::var("FOHMIXER_PYTHON").unwrap_or_else(|_| "python3".to_string());
        let logs = tempfile::tempdir().unwrap();
        let root = repo();
        let mut child = Command::new(python)
            .arg(root.join("sim").join("host.py"))
            .args(["--port", &port.to_string(), "--instance", instance])
            .arg("--site")
            .arg(site)
            .args(["--meters-hz", &meters_hz.to_string()])
            .arg("--log-dir")
            .arg(logs.path())
            .args(extra)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("spawn python3 sim/host.py");
        let stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let (tx, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let ready = lines
            .recv_timeout(Duration::from_secs(15))
            .expect("the host prints READY");
        let port = ready
            .strip_prefix("READY ")
            .and_then(|p| p.trim().parse().ok())
            .unwrap_or_else(|| panic!("not a READY line: {ready}"));
        Self {
            child,
            stdin,
            lines,
            port,
            instance: instance.to_string(),
            logs,
        }
    }

    /// The script's own log so far (`fohmixer-<instance>.log` in the
    /// host's log folder: its WARNING lines; empty before the first).
    pub fn log_text(&self) -> String {
        let path = self
            .logs
            .path()
            .join(format!("fohmixer-{}.log", self.instance));
        std::fs::read_to_string(path).unwrap_or_default()
    }

    /// The hub's config entry of this host.
    pub fn cfg(&self) -> InstanceCfg {
        InstanceCfg {
            name: self.instance.clone(),
            port: self.port,
            link: None,
            mixer: None,
        }
    }

    fn line(&mut self, line: &str) {
        writeln!(self.stdin, "{line}").unwrap();
        self.stdin.flush().unwrap();
    }

    /// Blocks the host's Live main thread for `ms`.
    pub fn stall(&mut self, ms: u64) {
        self.line(&format!("stall {ms}"));
    }

    fn answer(&mut self, line: &str) -> String {
        self.line(line);
        self.lines
            .recv_timeout(Duration::from_secs(5))
            .expect("the host answers")
    }

    /// Renames every track named `old` (Live's listeners fire); the count.
    pub fn rename(&mut self, old: &str, new: &str) -> usize {
        let answer = self.answer(&format!("rename \"{old}\" \"{new}\""));
        answer
            .strip_prefix("RENAMED ")
            .and_then(|n| n.parse().ok())
            .unwrap_or_else(|| panic!("not a RENAMED line: {answer}"))
    }

    /// Sets (`set`), adds (`add`) or removes (`remove`) a Tuner marker on the
    /// track (`kind` `track` or `return`) at `index` (#68); the Tuners it
    /// then holds (-1: no such track).
    pub fn tuner(&mut self, kind: &str, index: u32, action: &str, name: &str) -> i64 {
        let quoted = name.replace('\'', "'\"'\"'");
        let line = if action == "remove" {
            format!("tuner {kind} {index} remove")
        } else {
            format!("tuner {kind} {index} {action} '{quoted}'")
        };
        let answer = self.answer(&line);
        answer
            .strip_prefix("TUNER ")
            .and_then(|n| n.parse().ok())
            .unwrap_or_else(|| panic!("not a TUNER line: {answer}"))
    }

    /// Pins the meters of every track and return named `name` at `level`
    /// (0..1; Live's meter listeners fire once); how many it found.
    pub fn meter(&mut self, name: &str, level: f64) -> usize {
        let answer = self.answer(&format!("meter \"{name}\" {level}"));
        answer
            .strip_prefix("METER ")
            .and_then(|n| n.parse().ok())
            .unwrap_or_else(|| panic!("not a METER line: {answer}"))
    }

    /// Deletes the track at `index` as a user in Live would; the tracks left
    /// (-1: no such track).
    pub fn delete_track(&mut self, index: u32) -> i64 {
        let answer = self.answer(&format!("delete-track {index}"));
        answer
            .strip_prefix("DELETED ")
            .and_then(|n| n.parse().ok())
            .unwrap_or_else(|| panic!("not a DELETED line: {answer}"))
    }

    /// A locator line (#140), as a user in Live would: `add <time>
    /// <name…>`, `rename <index> <name…>`, `time <index> <time>` or `remove
    /// <index>`; the locators then (-1: a bad line or no such locator).
    pub fn cue(&mut self, args: &str) -> i64 {
        let answer = self.answer(&format!("cue {args}"));
        answer
            .strip_prefix("CUE ")
            .and_then(|n| n.parse().ok())
            .unwrap_or_else(|| panic!("not a CUE line: {answer}"))
    }

    /// An arrangement clip line (#140) of a track: `add <track> <start>
    /// <end> <name…>`, `rename <track> <clip> <name…>` or `remove <track>
    /// <clip>`; the track's clips then (-1: a bad line, no such track or
    /// clip).
    pub fn clip(&mut self, args: &str) -> i64 {
        let answer = self.answer(&format!("clip {args}"));
        answer
            .strip_prefix("CLIP ")
            .and_then(|n| n.parse().ok())
            .unwrap_or_else(|| panic!("not a CLIP line: {answer}"))
    }

    /// Sets SimLive's time signature as a user would (#220); the numerator
    /// then (-1: a bad line).
    pub fn signature(&mut self, numerator: u32, denominator: u32) -> i64 {
        let answer = self.answer(&format!("song signature {numerator} {denominator}"));
        answer
            .strip_prefix("SONG ")
            .and_then(|n| n.parse().ok())
            .unwrap_or_else(|| panic!("not a SONG line: {answer}"))
    }

    /// Starts (`true`) or stops SimLive's transport as a user would (#299),
    /// also while the drain is held; whether it plays then.
    pub fn transport(&mut self, play: bool) -> bool {
        self.answer(if play { "song play" } else { "song stop" }) == "SONG 1"
    }

    /// Jumps SimLive's playhead to `beats` as a user would (#140); the
    /// time then (-1: a bad line).
    pub fn song_time(&mut self, beats: f64) -> f64 {
        let answer = self.answer(&format!("song time {beats}"));
        answer
            .strip_prefix("SONG ")
            .and_then(|t| t.parse().ok())
            .unwrap_or_else(|| panic!("not a SONG line: {answer}"))
    }

    /// Writes the parameter at `path` (`verb` `value`) as another writer
    /// would, or holds (0) or frees (1) it as a Max map does (`enabled`,
    /// #140); the answer's number (-1: no parameter there, or refused).
    pub fn param(&mut self, path: &str, verb: &str, value: f64) -> f64 {
        let answer = self.answer(&format!("param {path} {verb} {value}"));
        answer
            .strip_prefix("PARAM ")
            .and_then(|n| n.parse().ok())
            .unwrap_or_else(|| panic!("not a PARAM line: {answer}"))
    }

    /// The sets of `prop` through Live's setter on the object at `path` since
    /// the host started, refused ones too (#140; -1: none there).
    pub fn sets(&mut self, prop: &str, path: &str) -> i64 {
        let answer = self.answer(&format!("sets {prop} {path}"));
        answer
            .strip_prefix("SETS ")
            .and_then(|n| n.parse().ok())
            .unwrap_or_else(|| panic!("not a SETS line: {answer}"))
    }

    /// A Max device line (#151): `maxdev …`, `lufs …`, `level …` or
    /// `flood …`; the answer's number (-1: a bad line, no such track or
    /// device).
    pub fn maxdev(&mut self, line: &str) -> i64 {
        let answer = self.answer(line);
        let word = line.split_whitespace().next().unwrap_or("").to_uppercase();
        answer
            .strip_prefix(&format!("{word} "))
            .and_then(|n| n.parse().ok())
            .unwrap_or_else(|| panic!("not a {word} line: {answer}"))
    }

    /// A Listen device line (#210): `listendev …`, `tone …`, `streamed …`
    /// or `listenrack …`; the answer's number (-1: a bad line, no such
    /// track or device).
    pub fn listendev(&mut self, line: &str) -> i64 {
        self.maxdev(line)
    }

    /// The Live listeners on `prop` of the object at `path` (-1: none there).
    pub fn listeners(&mut self, prop: &str, path: &str) -> i64 {
        let answer = self.answer(&format!("listeners {prop} {path}"));
        answer
            .strip_prefix("LISTENERS ")
            .and_then(|n| n.parse().ok())
            .unwrap_or_else(|| panic!("not a LISTENERS line: {answer}"))
    }

    /// A `drain` line (#243): `hold`, `resume`, `step` or `ticks <n>` (the
    /// script's command drain held, stepped one command, resumed; timer
    /// ticks waited for); the answer after `DRAIN `.
    pub fn drain(&mut self, args: &str) -> String {
        let answer = self.answer(&format!("drain {args}"));
        answer
            .strip_prefix("DRAIN ")
            .map(str::to_string)
            .unwrap_or_else(|| panic!("not a DRAIN line: {answer}"))
    }

    /// Asks the host to stop (SIGTERM) and waits for it (bounded).
    pub fn stop(mut self) -> ExitStatus {
        self.request_stop()
    }

    fn request_stop(&mut self) -> ExitStatus {
        if let Ok(Some(status)) = self.child.try_wait() {
            return status;
        }
        let sent = Command::new("kill")
            .args(["-s", "TERM", &self.child.id().to_string()])
            .status()
            .expect("run kill");
        assert!(sent.success(), "SIGTERM not sent");
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status;
            }
            assert!(
                Instant::now() < deadline,
                "the host did not stop within 10 s"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        if let Ok(None) = self.child.try_wait() {
            let _ = Command::new("kill")
                .args(["-s", "TERM", &self.child.id().to_string()])
                .status();
            let deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < deadline {
                if let Ok(Some(_)) = self.child.try_wait() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }
}
