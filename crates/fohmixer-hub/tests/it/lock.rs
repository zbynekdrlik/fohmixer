//! Who works in the Ableton sets (#346), end to end: the hub between a page
//! and a server that keeps the locks by dcontroller's contract.
#![cfg(unix)]

use std::time::Duration;

use crate::support::{Client, Locks, TestHub, http, runtime};
use fohmixer_hub::config::Config;
use fohmixer_proto::client::ServerMsg;
use fohmixer_proto::lock::{LOCK, LockState, LockView};
use fohmixer_proto::roles::Role;
use serde_json::{Value, json};

const LIMIT: Duration = Duration::from_secs(20);

async fn hub(dir: &std::path::Path, locks: &Locks) -> TestHub {
    let mut config = Config::defaults(dir);
    config.lufs.port = 0;
    config.listen.port = 0;
    config.lock = Some(locks.cfg(true));
    TestHub::start_config(config).await
}

/// The next state `page` is told that `is` takes.
async fn told(page: &mut Client, is: impl Fn(&LockView) -> bool) -> LockView {
    page.wait(LIMIT, |msg| match msg {
        ServerMsg::Lock(view) if is(view) => Some(view.clone()),
        _ => None,
    })
    .await
}

fn states(view: &LockView) -> Vec<LockState> {
    view.sets.iter().map(|set| set.state).collect()
}

async fn press(hub: &TestHub, press: Value) -> (u16, Value) {
    http(hub.addr, "PUT", LOCK, Some(&hub.login), Some(&press)).await
}

#[test]
fn the_engineers_key_takes_both_sets_and_gives_them_back() {
    use LockState::{Free, Person, Program};
    runtime().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let locks = Locks::start();
        let hub = hub(dir.path(), &locks).await;
        let mut page = hub.client().await;
        told(&mut page, |view| states(view) == [Free, Free]).await;

        // A program works in the band's set, and the pages are told.
        let take = json!({"locks": ["band-live"], "who": "band/driver",
            "reason": "a driver", "minutes": 5});
        let lease = locks.post("take", take).await["lease"].clone();
        let view = told(&mut page, |view| states(view) == [Program, Free]).await;
        assert_eq!(view.sets[0].who.as_deref(), Some("band/driver"));
        assert!(view.sets[0].until.is_some());

        // The press is stronger, its answer the new state.
        let (code, answer) = press(&hub, json!("take")).await;
        assert_eq!(code, 200, "{answer}");
        let taken: LockView = serde_json::from_value(answer).unwrap();
        assert_eq!(states(&taken), [Person, Person]);
        assert_eq!(taken.sets[0].who.as_deref(), Some("sound engineer"));
        assert_eq!(told(&mut page, |view| *view == taken).await, taken);
        // A page that comes now is told at once, and so is the status.
        let mut late = hub.client().await;
        assert_eq!(told(&mut late, |_| true).await, taken);
        assert_eq!(hub.status().await.lock, Some(taken.clone()));

        // A page that is behind ends nobody else's hold: words, no change.
        let hold = |nth: usize, past: u64| {
            let set = &taken.sets[nth];
            json!({"id": set.id, "since": set.since.unwrap() - past})
        };
        let (code, answer) = press(&hub, json!({"give": [hold(0, 1), hold(1, 0)]})).await;
        assert_eq!((code, &answer["code"]), (502, &json!("LOCK_REFUSED")));
        let why = answer["message"].as_str().unwrap();
        assert!(why.contains("another hold by now"), "{why}");
        assert_eq!(hub.status().await.lock, Some(taken.clone()));

        // Given back, it is the program's again: that one had not done it.
        let give = json!({"give": [hold(0, 0), hold(1, 0)]});
        let (code, answer) = press(&hub, give.clone()).await;
        assert_eq!(code, 200, "{answer}");
        told(&mut page, |view| states(view) == [Program, Free]).await;
        locks.post("give", json!({"lease": lease})).await;
        told(&mut page, |view| states(view) == [Free, Free]).await;

        let events = hub.events();
        let presses: Vec<&Value> = events
            .iter()
            .filter(|e| e["ev"] == "lock" && e["what"] == "press")
            .collect();
        assert_eq!(presses.len(), 3, "{presses:?}");
        assert_eq!(presses[0]["press"], json!("take"));
        assert!(presses[1]["error"].is_string());
        assert_eq!(
            (&presses[2]["press"], &presses[2]["error"]),
            (&give, &Value::Null)
        );
        hub.stop().await;
    });
}

#[test]
fn without_an_answer_nobody_knows_and_it_comes_back_by_itself() {
    runtime().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let locks = Locks::start();
        let port = locks.port();
        let hub = hub(dir.path(), &locks).await;
        let mut page = hub.client().await;
        told(&mut page, |view| view.error.is_none()).await;
        locks.stop();
        let view = told(&mut page, |view| view.error.is_some()).await;
        assert_eq!(view.sets, [], "never free");
        let (code, answer) = press(&hub, json!("take")).await;
        assert_eq!((code, &answer["code"]), (502, &json!("LOCK_REFUSED")));
        let _locks = Locks::start_at(port);
        told(&mut page, |view| view.error.is_none()).await;
        hub.stop().await;
    });
}

#[test]
fn a_press_is_the_engineers_and_needs_a_lock() {
    runtime().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let locks = Locks::start();
        let with = hub(dir.path(), &locks).await;
        let take = json!("take");
        let (code, _) = http(with.addr, "PUT", LOCK, None, Some(&take)).await;
        assert_eq!(code, 401);
        let mbc = with.login_as(Role::Mbc).await;
        let (code, _) = http(with.addr, "PUT", LOCK, Some(&mbc), Some(&take)).await;
        assert_eq!(code, 403);
        for wrong in [
            json!("dance"),
            json!({"give": []}),
            json!({"give": [{"id": "x", "since": 1}]}),
        ] {
            let (code, answer) = press(&with, wrong).await;
            assert_eq!(
                (code, &answer["code"]),
                (400, &json!("BAD_PRESS")),
                "{answer}"
            );
        }
        with.stop().await;

        let other = tempfile::tempdir().unwrap();
        let mut config = Config::defaults(other.path());
        config.lufs.port = 0;
        config.listen.port = 0;
        let without = TestHub::start_config(config).await;
        let (code, answer) = press(&without, take).await;
        assert_eq!((code, &answer["code"]), (503, &json!("NO_LOCK")));
        assert_eq!(without.status().await.lock, None);
        without.stop().await;
    });
}
