//! The hub's own program as a process (Unix: stopped with `kill -s TERM`),
//! for the tests of its stop and of its rounds (#390).

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tempfile::TempDir;

/// One `GET /api/version` on its own connection; the status line.
pub fn version_status(port: u16) -> Option<String> {
    status_line(port, "/api/version")
}

/// One `GET <path>` on its own connection; the status line.
pub fn status_line(port: u16, path: &str) -> Option<String> {
    let mut s = TcpStream::connect(("127.0.0.1", port)).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    let request = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
    s.write_all(request.as_bytes()).ok()?;
    let mut text = String::new();
    s.read_to_string(&mut text).ok()?;
    text.lines().next().map(str::to_string)
}

/// The program, asked to stop when a test ends.
pub struct Server {
    pub child: Child,
    /// Where it serves, once [`wait_until_it_serves`] knows it.
    pub port: u16,
    pub dir: Arc<TempDir>,
}

impl Server {
    /// Everything the hub said: on its output, and in its log.
    pub fn log(&self) -> String {
        self.output() + &self.day_files()
    }

    /// Its stdout and stderr.
    pub fn output(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("hub.log")).unwrap_or_default()
    }

    /// Its log, a file for each day (#380).
    pub fn day_files(&self) -> String {
        crate::support::hub_log(self.dir.path())
    }
}

impl Drop for Server {
    /// A failed test still asks its hub to stop (without waiting).
    fn drop(&mut self) {
        if let Ok(None) = self.child.try_wait() {
            let _ = signal(self.child.id(), "TERM");
        }
    }
}

/// What the hub logs each time it begins to serve.
pub const LISTENING: &str = "HTTP server listening";

/// The port the hub reports in its [`LISTENING`] line
/// (`addr=0.0.0.0:<port>`), once it has logged it.
fn listening_port(log: &str) -> Option<u16> {
    // Whole lines only: the hub may be half-way through writing the last one.
    let line = log
        .split_inclusive('\n')
        .filter(|l| l.ends_with('\n'))
        .find(|l| l.contains(LISTENING))?;
    let addr = line
        .split_whitespace()
        .find_map(|w| w.strip_prefix("addr="))?;
    addr.parse::<SocketAddr>().ok().map(|a| a.port())
}

pub fn wait_until_it_serves(server: &mut Server) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if server.port == 0
            && let Some(port) = listening_port(&server.log())
        {
            server.port = port;
        }
        if server.port != 0 && version_status(server.port).as_deref() == Some("HTTP/1.1 200 OK") {
            return;
        }
        if let Some(status) = server.child.try_wait().unwrap() {
            panic!("the hub ended at start ({status}): {}", server.log());
        }
        assert!(
            Instant::now() < deadline,
            "the hub never answered: {}",
            server.log()
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The hub binary with `PORT=0`, `dir` its data folder with `toml` as its
/// config file, no inherited `RUST_LOG` and the environment `envs` on top,
/// its output in the server's log; not waited for.
pub fn spawn_in(dir: Arc<TempDir>, toml: &str, envs: &[(&str, &str)]) -> Server {
    std::fs::write(dir.path().join("fohmixer-hub.toml"), toml).unwrap();
    let log = std::fs::File::create(dir.path().join("hub.log")).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_fohmixer-hub"));
    command
        .env("PORT", "0")
        .env("FOHMIXER_DATA", dir.path())
        .env("NO_COLOR", "1")
        .env_remove("RUST_LOG");
    for (name, value) in envs {
        command.env(name, value);
    }
    let child = command
        .stdin(Stdio::null())
        .stdout(Stdio::from(log.try_clone().unwrap()))
        .stderr(Stdio::from(log))
        .spawn()
        .expect("spawn fohmixer-hub");
    Server {
        child,
        port: 0,
        dir,
    }
}

/// Sends the signal `name` (TERM or INT) to `pid`: a request to stop, never
/// a force-end.
pub fn signal(pid: u32, name: &str) -> std::io::Result<ExitStatus> {
    Command::new("kill")
        .args(["-s", name, &pid.to_string()])
        .status()
}

pub fn request_stop(server: &Server, name: &str) -> Instant {
    let sent = signal(server.child.id(), name).expect("run kill");
    assert!(sent.success(), "signal {name} not sent");
    Instant::now()
}

/// The exit status within `limit` of `since`, or a panic with the log.
pub fn exit_within(server: &mut Server, since: Instant, limit: Duration) -> ExitStatus {
    loop {
        if let Some(status) = server.child.try_wait().unwrap() {
            return status;
        }
        assert!(
            since.elapsed() < limit,
            "still running {limit:?} after the stop request: {}",
            server.log()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}
