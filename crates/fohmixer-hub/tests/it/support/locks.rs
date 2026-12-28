//! A server that keeps the Ableton sets' locks by dcontroller's contract
//! (`tools/live-lock/locks_server.py`, #346): the one our tools are tested
//! against.

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};

use fohmixer_hub::config::{LockCfg, LockSetCfg};
use serde_json::{Value, json};

use super::repo;

pub struct Locks {
    child: Child,
    /// Up to `/api/locks`.
    pub url: String,
}

impl Locks {
    pub fn start() -> Self {
        Self::start_at(0)
    }

    /// On `port` (0: the OS picks).
    pub fn start_at(port: u16) -> Self {
        let python = std::env::var("FOHMIXER_PYTHON").unwrap_or_else(|_| "python3".to_string());
        let mut child = Command::new(python)
            .arg(repo().join("tools/live-lock/locks_server.py"))
            .args(["--port", &port.to_string()])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("spawn python3 locks_server.py");
        let mut ready = String::new();
        let mut lines = BufReader::new(child.stdout.take().unwrap());
        lines.read_line(&mut ready).unwrap();
        let url = ready.trim().strip_prefix("READY ").expect("READY");
        Self {
            url: url.to_string(),
            child,
        }
    }

    pub fn port(&self) -> u16 {
        let port = self.url.split(['/', ':']).nth(4);
        port.and_then(|port| port.parse().ok()).expect("a port")
    }

    /// `[lock]` with it: the band's set, and the master's when `both`.
    pub fn cfg(&self, both: bool) -> LockCfg {
        let set = |instance: &str| LockSetCfg {
            instance: instance.into(),
            id: format!("{instance}-live"),
        };
        let mut sets = vec![set("band")];
        sets.extend(both.then(|| set("master")));
        LockCfg {
            url: self.url.clone(),
            who: "band/mixer".into(),
            sets,
        }
    }

    /// Posts `ask` as another program would; its answer.
    pub async fn post(&self, what: &str, ask: Value) -> Value {
        let http = fohmixer_hub::http_client::HttpClient::new().unwrap();
        let url = format!("{}/{what}", self.url);
        let answer = http.post_json(&url, &ask).await.unwrap();
        answer.json().unwrap_or_else(|_| json!(answer.snippet()))
    }

    /// Ends it: nobody answers there.
    pub fn stop(mut self) {
        drop(self.child.stdin.take());
        assert!(self.child.wait().unwrap().success());
    }
}

impl Drop for Locks {
    fn drop(&mut self) {
        // Its stdin ends, and with it the server.
        drop(self.child.stdin.take());
        let _ = self.child.wait();
    }
}
