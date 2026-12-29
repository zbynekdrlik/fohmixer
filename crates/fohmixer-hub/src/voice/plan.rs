//! The rig's plan of events (#360), as a recording needs it: dcontroller's
//! `GET /api/events` (its `docs/rig-service-contract.md`), asked at every
//! start and on while it records. The locks of the Ableton sets (`lock.rs`) do not say it: a
//! person's hold comes before an event's there, so while the engineer has
//! the sets a running service would not be seen.

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use serde::Deserialize;
use tokio::time::Instant;

use crate::http_client::{HttpClient, Reply};

/// The plan now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Plan {
    /// An event runs, its preparation included, or a production still does.
    pub stop: bool,
    /// The next event begins after this.
    pub next_in: Option<Duration>,
}

impl Plan {
    /// When an event begins, told `now`: one that runs has.
    pub fn begins(self, now: Instant) -> Option<Instant> {
        let after = if self.stop {
            Some(Duration::ZERO)
        } else {
            self.next_in
        };
        after.map(|after| now + after)
    }
}

/// Asks for the plan.
pub type Ask =
    Box<dyn Fn() -> Pin<Box<dyn Future<Output = Result<Plan, String>> + Send>> + Send + Sync>;

/// Asks `url` for it.
pub fn asked(http: HttpClient, url: String) -> Ask {
    Box::new(move || {
        let (http, url) = (http.clone(), url.clone());
        Box::pin(async move {
            let answer = http.get(&url).await.map_err(|e| format!("{e:#}"))?;
            plan_of(&answer)
        })
    })
}

/// What is read of the answer.
#[derive(Deserialize)]
struct Told {
    now: i64,
    stop: bool,
    /// The key is needed: an answer without it does not say "none".
    #[serde(deserialize_with = "Option::deserialize")]
    next: Option<Next>,
    /// Entries of the plan it could not read: an event may be missing.
    #[serde(default)]
    unread: usize,
}

#[derive(Deserialize)]
struct Next {
    start: i64,
}

fn plan_of(answer: &Reply) -> Result<Plan, String> {
    if answer.status != 200 {
        return Err(format!("HTTP {}: {}", answer.status, answer.snippet()));
    }
    let told: Told = answer.json().map_err(|e| format!("{e:#}"))?;
    if told.unread > 0 {
        return Err(format!("{} entries of the plan do not read", told.unread));
    }
    let after = |next: Next| u64::try_from(next.start - told.now).unwrap_or(0);
    Ok(Plan {
        stop: told.stop,
        next_in: told.next.map(|next| Duration::from_secs(after(next))),
    })
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn told(status: u16, answer: &Value) -> Result<Plan, String> {
        plan_of(&Reply {
            status,
            body: answer.to_string().into(),
        })
    }

    #[test]
    fn the_plan_says_whether_an_event_runs_and_when_the_next_begins() {
        let answer = |stop: bool, next: Value| json!({"now": 1000, "stop": stop, "running": null, "next": next, "plan": []});
        let plan = |stop, next: Option<u64>| {
            Ok(Plan {
                stop,
                next_in: next.map(Duration::from_secs),
            })
        };
        let next = |start: i64| json!({"day": "2026-12-31", "start": start, "end": 9000});
        assert_eq!(told(200, &answer(false, Value::Null)), plan(false, None));
        assert_eq!(told(200, &answer(true, next(1600))), plan(true, Some(600)));
        // It began between the two clocks.
        assert_eq!(told(200, &answer(false, next(999))), plan(false, Some(0)));
    }

    #[test]
    fn an_event_that_runs_has_begun() {
        let now = Instant::now();
        let plan = |stop, next_in| Plan { stop, next_in };
        let later = Duration::from_secs(600);
        assert_eq!(plan(false, None).begins(now), None);
        assert_eq!(plan(false, Some(later)).begins(now), Some(now + later));
        assert_eq!(plan(true, Some(later)).begins(now), Some(now));
    }

    #[test]
    fn an_answer_that_does_not_say_it_is_none() {
        let whole = json!({"now": 1000, "stop": false, "next": null, "unread": 0});
        assert!(told(200, &whole).is_ok());
        let without = |key: &str| {
            let mut answer = whole.clone();
            answer.as_object_mut().unwrap().remove(key);
            told(200, &answer).unwrap_err()
        };
        assert!(without("next").contains("next"));
        assert!(without("stop").contains("stop"));
        let mut unread = whole.clone();
        unread["unread"] = json!(1);
        assert!(told(200, &unread).unwrap_err().contains("1 entries"));
        assert!(told(503, &whole).unwrap_err().contains("HTTP 503"));
    }

    #[tokio::test]
    async fn nobody_there_is_an_error() {
        let ask = asked(HttpClient::new().unwrap(), "http://127.0.0.1:9/".into());
        assert!(ask().await.is_err());
    }
}
