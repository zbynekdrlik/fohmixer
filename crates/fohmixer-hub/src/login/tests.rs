//! Tests of `login.rs` in front of the real router, and the test logins of
//! every other module ([`cookie`]).

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::mpsc::Receiver;
use std::time::Duration;

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::Method;
use http_body_util::BodyExt as _;
use wstack_login::{Host, Origin};

use super::*;
use crate::Hub;
use crate::ws::tests::logged;

/// The test PIN.
const PIN: &str = "2468";

const LAN: [u8; 4] = [10, 0, 0, 5];

/// The `Cookie` header of a login at `hub` (made once: each takes two hashes
/// of its PIN).
pub(crate) async fn cookie(hub: &Hub) -> String {
    static MADE: Mutex<Option<HashMap<PathBuf, String>>> = Mutex::new(None);
    let key = hub.config.data_dir.clone();
    let made = || MADE.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(cookie) = made().as_ref().and_then(|made| made.get(&key)) {
        return cookie.clone();
    }
    let cookie = cookie_of(hub, ENGINEER, PIN).await;
    made().get_or_insert_default().insert(key, cookie.clone());
    cookie
}

/// The `Cookie` header of a new login of `name`, whose PIN becomes `pin`.
async fn cookie_of(hub: &Hub, name: &str, pin: &str) -> String {
    let login = &hub.login.open.get().expect("an open login").login;
    login.pins().set(name, pin).unwrap();
    let from = Host::default().client(IpAddr::from(LAN), &HeaderMap::new());
    let entered = login.enter(from, &[name.into()], pin).await.unwrap();
    format!("{COOKIE}={}", entered.value)
}

/// The headers of a request with `cookie`.
fn with_cookie(cookie: &str) -> HeaderMap {
    let value = HeaderValue::from_str(cookie).unwrap();
    HeaderMap::from_iter([(header::COOKIE, value)])
}

/// A request to `hub` from the LAN: the status, the headers and the body.
async fn ask(
    hub: &Hub,
    method: Method,
    path: &str,
    headers: &[(&str, &str)],
    body: &Value,
) -> (StatusCode, HeaderMap, Value) {
    let mut request = Request::builder().method(method).uri(path);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    if !body.is_null() {
        request = request.header(header::CONTENT_TYPE, "application/json");
    }
    let peer = ConnectInfo(SocketAddr::from((LAN, 40000)));
    let router = crate::app_router(hub.clone()).layer(axum::Extension(peer));
    let request = request.body(Body::from(body.to_string())).unwrap();
    let (parts, body) = router.oneshot(request).await.unwrap().into_parts();
    let body = body.collect().await.unwrap().to_bytes();
    let body = serde_json::from_slice(&body).unwrap_or(Value::Null);
    (parts.status, parts.headers, body)
}

async fn enter(hub: &Hub, body: Value) -> (StatusCode, HeaderMap, Value) {
    ask(hub, Method::POST, LOGIN, &[], &body).await
}

/// Who the hub says is in with `cookie`.
async fn session(hub: &Hub, cookie: &str) -> Value {
    let (status, _, name) = ask(
        hub,
        Method::GET,
        SESSION,
        &[("cookie", cookie)],
        &json!(null),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    name
}

fn set(hub: &Hub) {
    crate::provision::store_pin(&hub.config.data_dir, PIN).unwrap();
}

#[tokio::test]
async fn the_pin_lets_in_until_the_logout() {
    let dir = tempfile::tempdir().unwrap();
    let hub = crate::test_hub(dir.path());
    // Set by the command line while the hub runs.
    set(&hub);
    let (status, _, _) = enter(&hub, json!({"pin": "0000"})).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, headers, name) = enter(&hub, json!({"pin": PIN})).await;
    assert_eq!((status, &name), (StatusCode::OK, &json!("engineer")));
    let set_cookie = headers[header::SET_COOKIE].to_str().unwrap();
    assert!(set_cookie.starts_with("fohmixer="), "{set_cookie}");
    assert!(set_cookie.contains("HttpOnly"), "{set_cookie}");
    let cookie = set_cookie.split(';').next().unwrap();
    assert_eq!(session(&hub, cookie).await, name);
    let headers = with_cookie(cookie);
    assert!(hub.login.require(&headers).is_ok());
    let (status, ..) = ask(
        &hub,
        Method::POST,
        LOGOUT,
        &[("cookie", cookie)],
        &json!(null),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(session(&hub, cookie).await, json!(null));
    assert!(hub.login.require(&headers).is_err());
    hub.stop();
}

#[tokio::test]
async fn a_login_of_another_name_and_another_sites_page_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let hub = crate::test_hub(dir.path());
    let guest = cookie_of(&hub, "guest", "9999").await;
    let engineer = cookie(&hub).await;
    let foreign = ("origin", "https://elsewhere.example.org");
    for (headers, status, code) in [
        (vec![("cookie", guest.as_str())], 401, "UNAUTHORIZED"),
        (vec![("cookie", &engineer), foreign], 403, "ORIGIN"),
        (vec![], 401, "UNAUTHORIZED"),
    ] {
        let (got, _, body) = ask(&hub, Method::GET, "/api/status", &headers, &json!(null)).await;
        assert_eq!((got.as_u16(), &body["code"]), (status, &json!(code)));
    }
    hub.stop();
}

/// A hub that was installed before #379 may still have the PIN and the
/// logins of the mixing computer's operator.
#[tokio::test]
async fn the_pin_of_an_older_hubs_second_login_lets_nobody_in() {
    let dir = tempfile::tempdir().unwrap();
    let hub = crate::test_hub(dir.path());
    let mbc = cookie_of(&hub, "mbc", "1357").await;
    assert!(hub.login.status().error.unwrap().contains("no engineer"));
    let engineer = cookie(&hub).await;
    let (status, ..) = enter(&hub, json!({"pin": "1357"})).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    // A browser with both, one of plain HTTP and one of HTTPS.
    let headers = with_cookie(&format!("{mbc}; __Host-{engineer}"));
    assert!(hub.login.require(&headers).is_ok());
    set(&hub);
    let over = tokio::time::timeout(Duration::from_secs(10), hub.login.over(&headers));
    over.await.expect("the engineer's login is over");
    assert!(hub.login.require(&headers).is_err(), "mbc's is not");
    hub.stop();
}

/// The `login` records written so far.
fn logins(records: &Receiver<Value>) -> Vec<Value> {
    let ours = records.try_iter().filter(|record| record["ev"] == "login");
    ours.collect()
}

#[tokio::test]
async fn every_login_refusal_and_logout_is_recorded_without_what_was_typed() {
    let dir = tempfile::tempdir().unwrap();
    crate::provision::store_pin(dir.path(), PIN).unwrap();
    let (events, records) = EventLog::channel(64);
    let login = HubLogin::open(dir.path(), &events);
    let peer = ConnectInfo(SocketAddr::from((LAN, 40000)));
    let router = routes::<()>(login).layer(axum::Extension(peer));
    let send = async |path: &str, headers: &[(&str, &str)], body: Value| {
        let mut request = Request::post(path).header(header::CONTENT_TYPE, "application/json");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let request = request.body(Body::from(body.to_string())).unwrap();
        router.clone().oneshot(request).await.unwrap()
    };
    let device = ("user-agent", "Mozilla/5.0 (iPad)");
    let typed = json!({"who": "4711", "pin": "1111"});
    send(LOGIN, &[device], typed).await;
    let entered = send(LOGIN, &[device], json!({"pin": "2468"})).await;
    let cookie = entered.headers()[header::SET_COOKIE].to_str().unwrap();
    let cookie = cookie.split(';').next().unwrap();
    // Through the tunnel: the whole address, as Cloudflare names it.
    let tunnel = ("cf-connecting-ip", "2001:db8::7");
    send(LOGOUT, &[("cookie", cookie), tunnel], json!(null)).await;
    let mut rows = logins(&records);
    for row in &mut rows {
        assert!(row.as_object_mut().unwrap().remove("ts").is_some());
    }
    let lan = json!({"ev": "login", "what": "refused", "why": "wrong PIN",
        "peer": "10.0.0.5", "source": "lan", "device": "Mozilla/5.0 (iPad)", "skipped": 0});
    assert_eq!(rows[0], lan);
    let entered = json!({"ev": "login", "what": "in", "why": null,
        "peer": "10.0.0.5", "source": "lan", "device": "Mozilla/5.0 (iPad)", "skipped": null});
    assert_eq!(rows[1], entered);
    assert_eq!(rows[2]["what"], "out");
    assert_eq!(rows[2]["source"], "internet");
    assert_eq!(rows.len(), 3);
    let all = json!(rows).to_string();
    assert!(
        !all.contains("4711") && !all.contains("1111") && !all.contains(cookie),
        "{all}"
    );

    // Who has no login to end is no record, and refusals are rationed.
    send(LOGOUT, &[], json!(null)).await;
    for _ in 0..2 * REFUSALS {
        send(LOGIN, &[], json!({"pin": "1111"})).await;
    }
    let rows = logins(&records);
    // One of this window's was used above.
    assert_eq!(rows.len(), REFUSALS as usize - 1, "{rows:?}");
    assert!(rows.iter().all(|row| row["what"] == "refused"));
}

#[test]
fn a_record_names_why_somebody_was_refused() {
    fn why(what: What<'_>) -> Value {
        let (address, origin) = (IpAddr::from([203, 0, 113, 8]), Origin::Direct);
        let headers = &HeaderMap::new();
        let event = Event {
            what,
            address,
            origin,
            headers,
        };
        record(&event, Some(3))
    }
    let who = Some("4711");
    let unknown = why(What::Unknown { who });
    assert_eq!(unknown["why"], "unknown name");
    assert_eq!(
        (&unknown["skipped"], &unknown["device"]),
        (&json!(3), &json!(null))
    );
    assert_eq!(unknown["source"], "internet", "a public address");
    let wait = Refusal::Wait(Duration::from_secs(4));
    for (refusal, text) in [
        (Refusal::Wrong, "wrong PIN"),
        (Refusal::NoPin, "no PIN is set"),
        (wait, "too many tries"),
        (Refusal::Fault, "a fault of the hub"),
    ] {
        let why = why(What::Refused { who, why: &refusal });
        assert_eq!(why["why"], text);
        assert!(!why.to_string().contains("4711"));
    }
}

#[tokio::test]
async fn while_nobody_can_log_in_the_hub_runs_and_says_why() {
    let dir = tempfile::tempdir().unwrap();
    crate::pepper::load_or_create(dir.path()).unwrap();
    let pins = dir.path().join(LOGIN_DIR).join(PINS_FILE);
    std::fs::create_dir(pins.parent().unwrap()).unwrap();
    std::fs::write(&pins, "{").unwrap();
    let hub = crate::test_hub(dir.path());
    let why = "the PINs cannot be read (invalid data), the hub's log says more";
    let shut = LoginStatus {
        error: Some(why.into()),
    };
    assert_eq!(hub.login.status(), shut);
    let (status, _, body) = enter(&hub, json!({"pin": "2468"})).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body, json!({"code": "LOGIN_SHUT", "message": why}));
    // Nor is a page told that nobody is in: it waits, and asks again.
    let (status, _, body) = ask(&hub, Method::GET, SESSION, &[], &json!(null)).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body["message"], why);
    // Nobody is in, so the status can only refuse; it says why too.
    let (status, _, body) = ask(&hub, Method::GET, "/api/status", &[], &json!(null)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body, json!({"code": "UNAUTHORIZED", "message": why}));
    // No login, so whatever waits for its end has nothing to wait for.
    hub.login.over(&HeaderMap::new()).await;

    // Once the file is away it opens by itself, and has no PIN.
    std::fs::rename(&pins, dir.path().join("aside")).unwrap();
    let opened = async {
        while hub.login.status() == shut {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    let opened = tokio::time::timeout(Duration::from_secs(20), opened);
    opened.await.expect("it opens by itself");
    assert_eq!(session(&hub, "fohmixer=x").await, json!(null));
    let (status, ..) = enter(&hub, json!({"pin": "2468"})).await;
    assert_eq!(status, StatusCode::CONFLICT, "no PIN is set");
    let error = hub.login.status().error.unwrap();
    assert!(error.contains("fohmixer-hub pin set-engineer"), "{error}");
    set(&hub);
    assert_eq!(hub.login.status(), LoginStatus { error: None });
    let (status, ..) = enter(&hub, json!({"pin": "2468"})).await;
    assert_eq!(status, StatusCode::OK);
    // A 401 with nothing wrong asks for the PIN.
    let (_, _, body) = ask(&hub, Method::GET, "/api/status", &[], &json!(null)).await;
    assert_eq!(body["message"], "Log in with the PIN");

    // PINs that somebody spoiled while it runs.
    std::fs::write(dir.path().join(LOGIN_DIR).join(PINS_FILE), "{").unwrap();
    let error = hub.login.status().error.unwrap();
    assert_eq!(error, "the PINs cannot be read (invalid data)");
    hub.stop();
}

#[test]
fn the_log_says_each_reason_once_and_when_it_is_over() {
    let dir = tempfile::tempdir().unwrap();
    let pepper = dir
        .path()
        .join(crate::secrets::SECRETS_DIR)
        .join(crate::pepper::PEPPER_FILE);
    let login = dir.path().join(LOGIN_DIR);
    std::fs::create_dir(pepper.parent().unwrap()).unwrap();
    std::fs::create_dir(&login).unwrap();
    std::fs::write(&pepper, "too short").unwrap();
    let hash = r#"{"engineer": "$argon2id$v=19$m=19456,t=2,p=1$c2FsdHNhbHQ$aGFzaGhhc2hoYXNo"}"#;
    std::fs::write(login.join(PINS_FILE), hash).unwrap();
    let (events, _records) = EventLog::channel(8);
    let mut opened = None;
    let first = logged(|| opened = Some(HubLogin::open(dir.path(), &events)));
    let hub = opened.unwrap();
    assert!(first.contains("does not hold a 32-byte pepper"), "{first}");
    assert_eq!(logged(|| hub.try_open()), "", "the same again");
    // Of the same kind for whoever asks, and another one for the log: it
    // names the way out.
    let told = hub.status();
    std::fs::remove_file(&pepper).unwrap();
    let second = logged(|| hub.try_open());
    assert!(second.contains("start over"), "{second}");
    assert_eq!(hub.status(), told);
    std::fs::rename(login.join(PINS_FILE), login.join("aside")).unwrap();
    let over = logged(|| hub.try_open());
    assert!(over.contains("the login is open"), "{over}");
    assert!(over.contains("pin set-engineer"), "{over}");
}

#[tokio::test]
async fn a_socket_waits_for_the_end_of_its_login() {
    let dir = tempfile::tempdir().unwrap();
    let hub = crate::test_hub(dir.path());
    let headers = with_cookie(&cookie(&hub).await);
    let over = || hub.login.over(&headers);
    let soon = tokio::time::timeout(Duration::from_millis(50), over());
    assert!(soon.await.is_err(), "it is in");
    set(&hub);
    let over = tokio::time::timeout(Duration::from_secs(10), over());
    over.await.expect("the same PIN set again ends its logins");
    hub.stop();
}

#[tokio::test]
async fn after_three_mistakes_the_right_pin_has_to_wait_too() {
    let dir = tempfile::tempdir().unwrap();
    let hub = crate::test_hub(dir.path());
    set(&hub);
    for _ in 0..3 {
        let (status, ..) = enter(&hub, json!({"pin": "0000"})).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    let (status, headers, _) = enter(&hub, json!({"pin": "2468"})).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    let wait = headers[header::RETRY_AFTER].to_str().unwrap();
    assert!(wait.parse::<u32>().unwrap() > 0, "{wait}");
    assert!(headers.get(header::SET_COOKIE).is_none());
    hub.stop();
}

#[test]
fn a_cookie_of_the_logins_is_told_by_its_name() {
    for ours in [
        "fohmixer=x",
        " Fohmixer = x",
        "__Host-fohmixer=",
        "__host-FOHMIXER=x; Path=/",
        "fohmixer",
        "=fohmixer=x",
    ] {
        assert!(is_cookie(ours), "{ours}");
    }
    for other in ["fohmixer_theme=x", "x=fohmixer", "Host-fohmixer=x", "", "="] {
        assert!(!is_cookie(other), "{other}");
    }
}
