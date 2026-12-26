//! The login end to end (S3 plan, Task 6; #321): the API and the WebSocket
//! need one, `POST /api/login` with a role's PIN gives it as a cookie, and
//! a socket ends with its login. No Live host: this runs on Windows too.

use std::time::{Duration, Instant};

use fohmixer_proto::client::{CLOSE_RELOAD, ServerMsg};
use fohmixer_proto::roles::Role;
use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::json;
use tokio_tungstenite::tungstenite::Message;

use crate::support::{
    Client, Socket, TestHub, exchange, http, log_in, pin, runtime, serial, upgrade,
};

/// How long a socket may outlive its login: the hub looks once a second.
const SOON: Duration = Duration::from_secs(5);

/// The hub closes both by itself, as the protocol has it and not cut off: that
/// is an error on the page's console.
async fn closed_soon(sockets: [Socket; 2]) {
    let start = Instant::now();
    for mut socket in sockets {
        let closed = async {
            let mut last = None;
            while let Some(message) = socket.next().await {
                last = Some(message.expect("the socket is not cut off"));
            }
            last
        };
        let left = SOON.saturating_sub(start.elapsed());
        let last = tokio::time::timeout(left, closed)
            .await
            .expect("it closes by itself");
        assert!(matches!(last, Some(Message::Close(_))), "{last:?}");
    }
}

#[test]
fn the_api_needs_a_login_and_a_pin_gives_one() {
    let _serial = serial();
    runtime().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let hub = TestHub::start(vec![], dir.path()).await;
        for path in ["/api/status", "/api/layout"] {
            let (code, body) = http(hub.addr, "GET", path, None, None).await;
            assert_eq!(code, 401, "{path}: {body}");
        }
        let (code, _) = http(hub.addr, "GET", "/api/version", None, None).await;
        assert_eq!(code, 200, "the version stays public");
        let post = async |body| {
            http(hub.addr, "POST", "/api/login", None, Some(&body))
                .await
                .0
        };
        assert_eq!(post(json!({"pin": "9753"})).await, 401);
        assert_eq!(post(json!({"nope": 1})).await, 422, "a body without a PIN");
        let login = log_in(hub.addr, pin(Role::Engineer)).await;
        let client = Client::connect(&hub.ws_url(), &login).await;
        assert!(matches!(
            client.hello,
            ServerMsg::Hello {
                role: Some(Role::Engineer),
                ..
            }
        ));
        let (code, body) = http(hub.addr, "GET", "/api/status", Some(&login), None).await;
        assert_eq!(code, 200);
        assert_eq!(body["login"], json!({"pins": ["engineer"], "error": null}));
        // The MBC operator's PIN, set while the hub runs, is let in at once.
        let mbc = hub.client_as(Role::Mbc).await;
        assert!(matches!(
            mbc.hello,
            ServerMsg::Hello {
                role: Some(Role::Mbc),
                ..
            }
        ));
        hub.stop().await;

        // A login outlives the hub (a deploy).
        let hub = TestHub::start(vec![], dir.path()).await;
        let (code, _) = http(hub.addr, "GET", "/api/status", Some(&login), None).await;
        assert_eq!(code, 200);
        hub.stop().await;
    });
}

#[test]
fn both_sockets_close_when_their_login_is_over() {
    let _serial = serial();
    runtime().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let mut config = fohmixer_hub::config::Config::defaults(dir.path());
        config.lufs.port = 0;
        config.claps.port = 0;
        config.claps.device_port = 0;
        config.listen.port = crate::support::free_port();
        let hub = TestHub::start_config(config).await;
        let ended = hub.login_as(Role::Engineer).await;
        let kept = hub.client().await;
        let page = Client::connect(&hub.ws_url(), &ended).await;
        let audio = upgrade(&format!("ws://{}/ws/audio", hub.addr), &ended);
        let (audio, _) = tokio_tungstenite::connect_async(audio).await.unwrap();
        // Logged out in another tab, which has the same cookie.
        let (code, head, _) = exchange(hub.addr, "POST", "/api/logout", Some(&ended), None).await;
        assert_eq!(code, 204, "{head}");
        closed_soon([page.into_socket(), audio]).await;
        let closed = |records: &[serde_json::Value]| {
            let ours = |r: &&serde_json::Value| r["ev"] == "sock" && r["what"] == "close";
            records
                .iter()
                .filter(ours)
                .any(|r| r["reason"] == "its login is over")
        };
        hub.events_until(SOON, closed).await;
        // Another login of the same role stays.
        assert_eq!(hub.status().await.clients, 1);
        drop(kept);
        hub.stop().await;
    });
}

/// A browser can have two logins, that of HTTPS and a plain one, and they may
/// be of two roles.
#[test]
fn both_sockets_close_with_the_login_they_were_opened_with() {
    let _serial = serial();
    runtime().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let mut config = fohmixer_hub::config::Config::defaults(dir.path());
        config.lufs.port = 0;
        config.claps.port = 0;
        config.claps.device_port = 0;
        config.listen.port = crate::support::free_port();
        let hub = TestHub::start_config(config).await;
        let mbc = hub.login_as(Role::Mbc).await;
        let engineer = format!("__Host-{}", hub.login_as(Role::Engineer).await);
        let both = format!("{mbc}; {engineer}");
        let page = Client::connect(&hub.ws_url(), &both).await;
        assert!(matches!(
            page.hello,
            ServerMsg::Hello {
                role: Some(Role::Engineer),
                ..
            }
        ));
        let audio = upgrade(&format!("ws://{}/ws/audio", hub.addr), &both);
        let (audio, _) = tokio_tungstenite::connect_async(audio).await.unwrap();
        let (code, head, _) =
            exchange(hub.addr, "POST", "/api/logout", Some(&engineer), None).await;
        assert_eq!(code, 204, "{head}");
        closed_soon([page.into_socket(), audio]).await;
        // The browser is still in, as the MBC operator.
        let still = Client::connect(&hub.ws_url(), &both).await;
        assert!(matches!(
            still.hello,
            ServerMsg::Hello {
                role: Some(Role::Mbc),
                ..
            }
        ));
        drop(still);
        hub.stop().await;
    });
}

#[test]
fn a_page_slower_than_the_end_of_its_login_is_not_cut_off() {
    let _serial = serial();
    runtime().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let hub = TestHub::start(vec![], dir.path()).await;
        let ended = hub.login_as(Role::Engineer).await;
        let mut page = Client::connect(&hub.ws_url(), &ended).await.into_socket();
        let (code, head, _) = exchange(hub.addr, "POST", "/api/logout", Some(&ended), None).await;
        assert_eq!(code, 204, "{head}");
        let over = |records: &[serde_json::Value]| {
            records
                .iter()
                .any(|r| r["ev"] == "sock" && r["reason"] == "its login is over")
        };
        hub.events_until(SOON, over).await;
        // The hub has let go of the page, which still says something and only
        // then reads. A connection that is gone by now answers with a reset.
        for _ in 0..3 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            page.send(Message::text("late"))
                .await
                .expect("the hub still listens");
        }
        let closed = async {
            let mut last = None;
            while let Some(message) = page.next().await {
                last = Some(message.expect("the socket is not cut off"));
            }
            last
        };
        let last = tokio::time::timeout(SOON, closed)
            .await
            .expect("it closes by itself");
        assert!(matches!(last, Some(Message::Close(_))), "{last:?}");
        hub.stop().await;
    });
}

#[test]
fn a_page_of_the_hub_before_is_led_to_its_reload() {
    let _serial = serial();
    runtime().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let hub = TestHub::start(vec![], dir.path()).await;
        // At its login: a token, which it then keeps.
        let body = json!({"pin": "2468"});
        let (code, body) = http(hub.addr, "POST", "/api/auth", None, Some(&body)).await;
        assert_eq!((code, body["expires_in"].as_u64()), (200, Some(0)));
        let given = body["token"].as_str().unwrap().to_string();
        for token in [given.as_str(), "header.claims.signature"] {
            // On to the layout with it, where 401 would mean the login again.
            let get = |token: &str| {
                format!(
                    "GET /api/layout HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\
                     Authorization: Bearer {token}\r\n\r\n",
                    hub.addr
                )
            };
            let (code, _, body) = crate::support::send(hub.addr, &get(token)).await;
            assert_eq!((code, &body["code"]), (503, &json!("NO_LAYOUT")));
            let (code, ..) = crate::support::send(hub.addr, &get("no-such-token")).await;
            assert_eq!(code, 401);
            // And to its socket, whose close reloads it.
            let url = format!("ws://{}/ws?token={token}&proto=2", hub.addr);
            let (mut ws, _) = tokio_tungstenite::connect_async(url).await.unwrap();
            match ws.next().await {
                Some(Ok(Message::Close(Some(frame)))) => {
                    assert_eq!(u16::from(frame.code), CLOSE_RELOAD);
                }
                other => panic!("{other:?}"),
            }
            let status = http(hub.addr, "GET", "/api/status", None, None).await;
            assert_eq!(status.0, 401, "it is not in");
        }
        hub.stop().await;
    });
}
