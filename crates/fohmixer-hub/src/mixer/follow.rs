//! Whether a mixer stands in the place of its instance's Live now, by the
//! mixer's own word (#390).
//!
//! An instance that has a port and a mixer (`config/standing.rs`) is driven
//! by one of the two at a time. The mixer knows which: its
//! `GET /api/status` has `on`, without a key. It is asked every [`EVERY`],
//! and when it says the other one than what stands there twice after each
//! other, [`changed`] says so, once.
//!
//! **Only `on` counts, and only a plain true or false.** No answer, an error
//! and a page of somebody else are no word: what was driven last stays, so a
//! mixer that is started again in a few seconds moves nothing, and neither
//! does one that is gone for good. A mixer that is on and does not play has
//! its strips on the surface all the same, which then says why it is silent.

use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::task::JoinSet;
use tokio::time::MissedTickBehavior;
use tracing::{error, info};

use crate::automation::{load, mixer_key, usable};
use crate::config::standing::{Followed, Standing, Stands};
use crate::events::EventLog;
use crate::http_client::{HttpClient, Reply};
use crate::secrets::SECRETS_DIR;

/// How often a mixer is asked, and how long it may take to answer.
pub const EVERY: Duration = Duration::from_secs(1);

/// The other one stands in an instance's place from now on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub instance: String,
    pub to: Stands,
    /// What the mixer answered, for the logs.
    pub answer: String,
}

impl Change {
    /// Takes it into `standing`: kept in the data folder for the next start
    /// of the program, and in both logs with what the mixer answered.
    pub fn take(&self, data: &Path, standing: &mut Standing) {
        let (instance, stands, answer) = (&self.instance, self.to, &self.answer);
        info!(%instance, ?stands, %answer, "the other one stands there from now on");
        standing.change(instance, stands);
        if let Err(why) = standing.write(data) {
            error!(%why, "the next start of the program does not know who stands there");
        }
        let fields = json!({"instance": instance, "stands": stands, "answer": answer});
        match EventLog::start(data.join("logs")) {
            Ok(events) => events.record("standing", fields),
            Err(why) => error!(%why, "the event log does not know who stands there"),
        }
    }
}

/// What is missing for the mixer of `instance`, said while the Live still
/// stands there: without its key the change would leave nobody to drive.
pub fn missing(data: &Path, instance: &str) -> Option<String> {
    let kind = mixer_key(instance);
    let (key, unread) = usable(&kind, load(&kind, &data.join(SECRETS_DIR)));
    let none = || format!("there is no key for it: `fohmixer-hub mixer set-key {instance}`");
    unread.or_else(|| key.is_none().then(none))
}

/// Whether a mixer that answers this is on; none when it does not say.
fn on_of(reply: &Reply) -> Option<bool> {
    let status: Value = reply.json().ok().filter(|_| reply.status == 200)?;
    status.get("on")?.as_bool()
}

/// What is heard of one mixer, answer by answer.
#[derive(Debug)]
struct Ear {
    stands: Stands,
    /// The word of its last answer, which may have had none; none before the
    /// first.
    last: Option<Option<bool>>,
}

impl Ear {
    fn new(stands: Stands) -> Self {
        Self { stands, last: None }
    }

    /// Takes an answer's word: who stands there from now on, when that is
    /// another one and the answer before said so too.
    fn hears(&mut self, on: Option<bool>) -> Option<Stands> {
        let twice = self.last == Some(on);
        self.last = Some(on);
        let to = Stands::by(on?);
        (twice && to != self.stands).then_some(to)
    }
}

/// What the log says of an answer after one that had `before`; none when it
/// is the same. The first is always told: an address with a mistake in it
/// never gives a word.
fn news(before: Option<Option<bool>>, on: Option<bool>) -> Option<&'static str> {
    if before == Some(on) {
        return None;
    }
    Some(match on {
        Some(true) => "the mixer says it is on",
        Some(false) => "the mixer says it is off",
        None => "the mixer does not say whether it is on: what was driven last stays",
    })
}

/// Asks the mixer of `of` every `every` until the other one stands there.
async fn follow(client: HttpClient, of: Followed, every: Duration) -> Change {
    let url = format!("{}/api/status", of.mixer);
    let mut ear = Ear::new(of.stands);
    let mut turns = tokio::time::interval(every);
    turns.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        turns.tick().await;
        let (on, answer) = match client.get(&url).await {
            Ok(reply) => (on_of(&reply), reply.snippet()),
            Err(why) => (None, format!("{why:#}")),
        };
        if let Some(news) = news(ear.last, on) {
            info!(instance = %of.instance, stands = ?of.stands, %answer, "{news}");
        }
        if let Some(to) = ear.hears(on) {
            let instance = of.instance;
            return Change {
                instance,
                to,
                answer,
            };
        }
    }
}

/// Waits until one of `followed` has the other one in its place; for good
/// when there is none to ask.
pub async fn changed(client: &HttpClient, followed: Vec<Followed>, every: Duration) -> Change {
    let mut asked = JoinSet::new();
    for of in followed {
        asked.spawn(follow(client.clone(), of, every));
    }
    while let Some(change) = asked.join_next().await {
        match change {
            Ok(change) => return change,
            Err(why) => error!(%why, "a mixer is asked no more whether it is on"),
        }
    }
    std::future::pending().await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automation::{AutomationToken, store};

    use std::sync::{Arc, Mutex};

    use axum::Router;
    use axum::http::StatusCode;
    use axum::routing::get;

    fn reply(status: u16, body: &str) -> Reply {
        Reply {
            status,
            body: body.to_string().into(),
        }
    }

    #[test]
    fn only_a_plain_true_or_false_is_a_word() {
        let whole = r#"{"version":"0.3.7","on":true,"plays":true,"because":null}"#;
        for (status, body, word) in [
            (200, whole, Some(true)),
            (200, r#"{"on": false, "plays": true}"#, Some(false)),
            (200, r#"{"on": true, "plays": false}"#, Some(true)),
            (200, r#"{"on": "true"}"#, None),
            (200, r#"{"on": 1}"#, None),
            (200, r#"{"on": null}"#, None),
            (200, r#"{"plays": true}"#, None),
            (200, r#"[true]"#, None),
            (200, "<!doctype html>", None),
            (200, "", None),
            (404, whole, None),
            (500, whole, None),
            (204, whole, None),
        ] {
            assert_eq!(on_of(&reply(status, body)), word, "{status} {body}");
        }
    }

    /// What is heard of a mixer, in a row, while `stands` there.
    fn heard(stands: Stands, words: &[Option<bool>]) -> Vec<Option<Stands>> {
        let mut ear = Ear::new(stands);
        words.iter().map(|on| ear.hears(*on)).collect()
    }

    #[test]
    fn two_answers_after_each_other_make_the_change() {
        let (on, off) = (Some(true), Some(false));
        let (live, mixer) = (Some(Stands::Live), Some(Stands::Mixer));
        assert_eq!(heard(Stands::Live, &[on, on]), [None, mixer]);
        assert_eq!(heard(Stands::Mixer, &[off, off]), [None, live]);
        // The one that stands there already says nothing new.
        assert_eq!(heard(Stands::Live, &[off, off, off]), [None; 3]);
        assert_eq!(heard(Stands::Mixer, &[on, on, on]), [None; 3]);
        // One word is none, nor are two with another between them.
        assert_eq!(heard(Stands::Mixer, &[off, on, off, on]), [None; 4]);
        assert_eq!(
            heard(Stands::Mixer, &[on, off, None, off, off]),
            [None, None, None, None, live]
        );
    }

    #[test]
    fn no_answer_moves_nothing() {
        for stands in [Stands::Live, Stands::Mixer] {
            assert_eq!(heard(stands, &[None; 5]), [None; 5]);
        }
    }

    #[test]
    fn the_log_has_each_word_once() {
        let (on, off) = (Some(true), Some(false));
        let words = [
            (on, "the mixer says it is on"),
            (off, "the mixer says it is off"),
            (
                None,
                "the mixer does not say whether it is on: what was driven last stays",
            ),
        ];
        for (now, says) in words {
            assert_eq!(news(None, now), Some(says), "the first");
            for (before, _) in words {
                let told = (before != now).then_some(says);
                assert_eq!(news(Some(before), now), told, "{before:?} {now:?}");
            }
        }
    }

    /// A mixer that gives `answers` one after the other, and the last one
    /// from then on; how many were asked for.
    async fn mixer(answers: Vec<&'static str>) -> (Followed, Arc<Mutex<usize>>) {
        let asked = Arc::new(Mutex::new(0));
        let count = Arc::clone(&asked);
        let status = move || {
            let mut asked = count.lock().unwrap();
            let answer = answers[(*asked).min(answers.len() - 1)];
            *asked += 1;
            async move { (StatusCode::OK, answer) }
        };
        let app = Router::new().route("/api/status", get(status));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let of = Followed {
            instance: format!("at {}", at.port()),
            mixer: format!("http://{at}"),
            stands: Stands::Live,
        };
        (of, asked)
    }

    const SOON: Duration = Duration::from_millis(20);
    const ON: &str = r#"{"on":true}"#;

    #[tokio::test]
    async fn one_of_several_mixers_says_that_it_is_on() {
        let client = HttpClient::new().unwrap().with_timeout(EVERY);
        let (still, _) = mixer(vec![r#"{"on":false}"#]).await;
        let (of, asked) = mixer(vec!["", ON, "", ON, ON]).await;
        // Nobody is at the third one.
        let gone = Followed {
            instance: "gone".into(),
            mixer: "http://127.0.0.1:1".into(),
            stands: Stands::Live,
        };
        let instance = of.instance.clone();
        let change = changed(&client, vec![still, gone, of], SOON);
        let change = tokio::time::timeout(Duration::from_secs(5), change).await;
        let answer = ON.to_string();
        let to = Stands::Mixer;
        assert_eq!(
            change.unwrap(),
            Change {
                instance,
                to,
                answer
            }
        );
        assert_eq!(*asked.lock().unwrap(), 5);
    }

    #[tokio::test]
    async fn without_a_mixer_to_ask_nothing_changes() {
        let client = HttpClient::new().unwrap();
        let waits = changed(&client, Vec::new(), SOON);
        assert!(tokio::time::timeout(SOON * 5, waits).await.is_err());
    }

    #[test]
    fn a_mixer_without_its_key_is_missing_something() {
        let dir = tempfile::tempdir().unwrap();
        let why = missing(dir.path(), "master").unwrap();
        assert!(
            why.ends_with("`fohmixer-hub mixer set-key master`"),
            "{why}"
        );
        // Built at run time (never a secret-shaped literal).
        let key = AutomationToken::of(&"k".repeat(40)).unwrap();
        store(&mixer_key("master"), dir.path(), &key).unwrap();
        assert_eq!(missing(dir.path(), "master"), None);
        assert!(missing(dir.path(), "mbc").is_some());
    }

    #[test]
    fn a_change_is_kept_and_told() {
        let dir = tempfile::tempdir().unwrap();
        let mut standing = Standing::default();
        let change = Change {
            instance: "master".into(),
            to: Stands::Mixer,
            answer: ON.into(),
        };
        change.take(dir.path(), &mut standing);
        assert_eq!(standing.of("master"), Stands::Mixer);
        assert_eq!(Standing::read(dir.path()), (standing, None));
        let wanted = json!({"instance": "master", "stands": "mixer", "answer": ON});
        let logs = dir.path().join("logs");
        let told = || {
            let files = std::fs::read_dir(&logs).ok()?;
            let text = files.flatten().map(|f| std::fs::read_to_string(f.path()));
            let text = text.collect::<Result<String, _>>().ok()?;
            let mut record: Value = serde_json::from_str(text.lines().next()?).ok()?;
            record.as_object_mut()?.remove("ts")?;
            (record.as_object_mut()?.remove("ev")? == "standing").then_some(record)
        };
        // A thread of its own writes it.
        for _ in 0..200 {
            if told().is_some() {
                break;
            }
            std::thread::sleep(SOON);
        }
        assert_eq!(told(), Some(wanted));
    }
}
