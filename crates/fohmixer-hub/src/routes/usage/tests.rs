//! Tests of `routes/usage.rs` in front of the real router: the open post,
//! the engineer's summary, automation left out unless asked, the days, the
//! body limit, a body that does not read and the budget.

use std::net::SocketAddr;
use std::time::Duration;

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode, header};
use fohmixer_proto::roles::Role;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::Hub;

const LAN_PEER: ([u8; 4], u16) = ([10, 0, 0, 5], 40000);

fn lan(router: axum::Router) -> axum::Router {
    router.layer(axum::Extension(ConnectInfo(SocketAddr::from(LAN_PEER))))
}

async fn post(hub: &Hub, body: String) -> StatusCode {
    lan(crate::app_router(hub.clone()))
        .oneshot(
            Request::post("/api/ui-usage")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap()
        .status()
}

/// `GET <path>` with a token of `role` (none: no token): the status and
/// the body as JSON (null when it is none).
async fn get(hub: &Hub, path: &str, role: Option<Role>) -> (StatusCode, Value) {
    let mut request = Request::get(path);
    if let Some(role) = role {
        let token = hub.auth.issue(role).unwrap();
        request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let response = lan(crate::app_router(hub.clone()))
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

/// The summary at `path` once it counts `n` controls (the writer thread
/// may still be writing).
async fn summary_with(hub: &Hub, path: &str, n: usize) -> Value {
    let mut last = Value::Null;
    for _ in 0..200 {
        let (status, body) = get(hub, path, Some(Role::Engineer)).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        if body["controls"].as_array().map(Vec::len) == Some(n) {
            return body;
        }
        last = body;
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the summary never counted {n} controls: {last}");
}

fn batch(automation: bool, control: &str) -> String {
    json!({
        "automation": automation,
        "uses": [
            {"page": "/#drums", "control": control, "label": "Vox 1", "action": "press", "age_ms": 5, "live": true},
            {"page": "/#drums", "control": control, "label": "Vox 1", "action": "change"}
        ]
    })
    .to_string()
}

#[tokio::test]
async fn a_persons_uses_need_no_token_and_the_summary_counts_them() {
    let dir = tempfile::tempdir().unwrap();
    let hub = crate::test_hub(dir.path());
    assert_eq!(
        post(&hub, batch(false, "mute")).await,
        StatusCode::NO_CONTENT
    );
    let summary = summary_with(&hub, "/api/ui-usage/summary", 1).await;
    let mute = &summary["controls"][0];
    assert_eq!(mute["page"], "/#drums");
    assert_eq!(mute["control"], "mute");
    assert_eq!(mute["label"], "Vox 1");
    assert_eq!(mute["count"], 2);
    assert_eq!(mute["days"], 1);
    assert_eq!(mute["live"], 1);
    assert_eq!(mute["actions"], json!({"change": 1, "press": 1}));
    let now = crate::events::now_ms();
    let last = mute["last_ms"].as_i64().unwrap();
    assert!(last <= now && now - last < 60_000, "{last} {now}");
    assert_eq!(summary["days"], 400);
    assert_eq!(summary["automation"], false);
    assert_eq!(summary["dropped"], 0);
    assert!(dir.path().join("usage").is_dir());
    hub.stop();
}

#[tokio::test]
async fn automations_uses_are_kept_but_counted_only_when_asked() {
    let dir = tempfile::tempdir().unwrap();
    let hub = crate::test_hub(dir.path());
    assert_eq!(
        post(&hub, batch(true, "solo")).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        post(&hub, batch(false, "mute")).await,
        StatusCode::NO_CONTENT
    );
    let all = summary_with(&hub, "/api/ui-usage/summary?automation=1&days=2", 2).await;
    assert_eq!(all["automation"], true);
    assert_eq!(all["days"], 2);
    let people = summary_with(&hub, "/api/ui-usage/summary?days=2", 1).await;
    assert_eq!(people["controls"][0]["control"], "mute");
    hub.stop();
}

#[tokio::test]
async fn the_summary_is_the_engineers_and_asks_for_one_to_400_days() {
    let dir = tempfile::tempdir().unwrap();
    let hub = crate::test_hub(dir.path());
    let path = "/api/ui-usage/summary";
    assert_eq!(get(&hub, path, None).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(
        get(&hub, path, Some(Role::Mbc)).await.0,
        StatusCode::FORBIDDEN
    );
    for days in ["0", "401"] {
        let (status, body) = get(&hub, &format!("{path}?days={days}"), Some(Role::Engineer)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{days}");
        assert_eq!(body["code"], "BAD_DAYS", "{body}");
    }
    let (status, body) = get(&hub, &format!("{path}?days=1"), Some(Role::Engineer)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["controls"], json!([]));
    hub.stop();
}

#[tokio::test]
async fn a_batch_over_64_kib_or_one_that_does_not_read_is_answered_204_and_kept_nowhere() {
    let dir = tempfile::tempdir().unwrap();
    let hub = crate::test_hub(dir.path());
    // A batch of one use padded to exactly `len` bytes.
    let padded = |control: &str, len: usize| {
        let body = |pad: &str| {
            json!({
                "uses": [{"page": "/", "control": control, "action": "press"}],
                "pad": pad,
            })
            .to_string()
        };
        let fill = "x".repeat(len - body("").len());
        body(&fill)
    };
    assert_eq!(padded("fits", 65_536).len(), 65_536);
    assert_eq!(
        post(&hub, padded("fits", 65_536)).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        post(&hub, padded("over", 65_537)).await,
        StatusCode::NO_CONTENT
    );
    let unknown = json!({"uses": [{"page": "/", "control": "hover", "action": "hover"}]});
    assert_eq!(
        post(&hub, unknown.to_string()).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(post(&hub, "not json".into()).await, StatusCode::NO_CONTENT);
    // Then a marker batch: once it is counted, every batch before it was
    // handled (one peer's requests, in order).
    assert_eq!(
        post(&hub, batch(false, "marker")).await,
        StatusCode::NO_CONTENT
    );
    let summary = summary_with(&hub, "/api/ui-usage/summary", 2).await;
    let controls: Vec<&str> = summary["controls"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["control"].as_str().unwrap())
        .collect();
    assert_eq!(controls, vec!["marker", "fits"]);
    hub.stop();
}

#[tokio::test]
async fn a_looping_page_is_answered_204_and_kept_within_its_budget() {
    let dir = tempfile::tempdir().unwrap();
    let hub = crate::test_hub(dir.path());
    let max = crate::client_report::RATE_MAX as usize;
    for i in 0..max + 5 {
        assert_eq!(
            post(&hub, batch(false, &format!("c{i}"))).await,
            StatusCode::NO_CONTENT
        );
    }
    let summary = summary_with(&hub, "/api/ui-usage/summary", max).await;
    assert!(
        summary["controls"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["count"] == 2)
    );
    hub.stop();
}
