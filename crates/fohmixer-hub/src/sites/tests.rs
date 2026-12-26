//! Tests of the `[sites]` names (#317) against a fake app, through both
//! listeners' applications.

use std::path::Path;
use std::sync::mpsc::Receiver;

use axum::extract::ws::WebSocketUpgrade;
use axum::http::HeaderMap;
use axum::routing::{any, get};
use serde_json::Value;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;

use super::*;
use crate::ableset::tests::{
    ends, get_from, headers, listen, plain, refused, request, round_trip, socket, text_of,
};
use crate::tls::test_certs::TestCa;

const TLS_NAME: &str = "foh.example.org";
const NAME: &str = "mixer.example.org";
const LAN: &str = "10.0.0.5";
/// Where nothing listens.
const CLOSED: &str = "http://127.0.0.1:1";

/// An app: `/seen` says its `Host`, `Origin` and cookie, `/own` answers with
/// headers of its own, `/ws` is an echo that first says its `Host` and
/// `Origin`, `/hold` never ends its answer, anything else `app <path>`.
async fn app() -> String {
    let seen = |headers: HeaderMap| async move { seen_by(&headers) };
    let own = || async {
        let own = [
            ("x-frame-options", "DENY"),
            ("content-security-policy", "default-src 'self'"),
            ("set-cookie", "s=1; Path=/"),
            ("location", "http://mixer.example.org/next"),
            ("set-cookie", "fohmixer=x; Domain=example.org"),
            ("set-cookie", "__Host-fohmixer=x; Secure; Path=/"),
        ];
        (axum::response::AppendHeaders(own), "own")
    };
    let ws = |headers: HeaderMap, ws: WebSocketUpgrade| async move {
        use axum::extract::ws::Message as M;
        let hello = seen_by(&headers);
        ws.protocols(["x-test"])
            .on_upgrade(|mut socket| async move {
                let _ = socket.send(M::Text(hello.into())).await;
                while let Some(Ok(message)) = socket.recv().await {
                    if socket.send(message).await.is_err() {
                        break;
                    }
                }
            })
    };
    let hold = || async {
        let never = futures_util::stream::pending::<Result<String, std::io::Error>>();
        Body::from_stream(never)
    };
    let app = Router::new()
        .route("/seen", any(seen))
        .route("/own", get(own))
        .route("/ws", get(ws))
        .route("/hold", get(hold))
        .route("/no", get(|| async { (StatusCode::NOT_FOUND, "no such") }))
        .fallback(|uri: axum::http::Uri| async move { format!("app {uri}") });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

fn seen_by(headers: &HeaderMap) -> String {
    let one = |name: &str| headers.get(name).map_or("-", |v| v.to_str().unwrap());
    format!("{} {} {}", one("host"), one("origin"), one("cookie"))
}

fn hub_with(dir: &Path, upstream: &str) -> Hub {
    let text = format!(
        "[tls]\nname = \"{TLS_NAME}\"\nport = 8443\n[ableset]\nname = \"ableset.example.org\"\n\
         upstream = \"{CLOSED}\"\n[sites]\n\"{NAME}\" = \"{upstream}\"\n\"notes.example.org\" = \"{CLOSED}\"\n"
    );
    let mut config = Config::parse(&text, dir).unwrap();
    config.instances.clear();
    Hub::start(config).unwrap()
}

/// One site at `upstream`, and its records.
fn site_at(upstream: &str) -> (Arc<Site>, Receiver<Value>) {
    let (events, records) = EventLog::channel(64);
    let proxy = Proxy::new(NAME, upstream, Duration::from_millis(300), 16);
    (Arc::new(Site::new(NAME, proxy, events)), records)
}

async fn ask(site: &Arc<Site>, path: &str, pairs: &[(&str, &str)]) -> Response {
    let request = get_from(NAME, path, LAN, pairs);
    router(Arc::clone(site), None)
        .oneshot(request)
        .await
        .unwrap()
}

#[tokio::test]
async fn a_sites_name_reaches_its_app_on_both_listeners_and_every_other_name_what_it_did() {
    let dir = tempfile::tempdir().unwrap();
    let hub = hub_with(dir.path(), &app().await);
    let host = "Mixer.example.org:8443";
    let pairs = [
        ("origin", "https://mixer.example.org:8443"),
        ("cookie", "fohmixer=login; pin=1; __Host-fohmixer=login"),
    ];
    let post = || request(Method::POST, host, "/seen", LAN, &pairs, Body::empty());
    let same = "Mixer.example.org:8443 https://mixer.example.org:8443 pin=1";
    assert_eq!(text_of(plain(&hub, post()).await).await, same);
    let https = crate::https_router(hub.clone());
    assert_eq!(text_of(https.oneshot(post()).await.unwrap()).await, same);
    // Its answers as they are: no header of the hub's, none taken out but a
    // cookie with a name of the hub's login (#321).
    let own = plain(&hub, get_from(NAME, "/own", LAN, &[])).await;
    let want = headers(&[
        ("x-frame-options", "DENY"),
        ("content-security-policy", "default-src 'self'"),
        ("set-cookie", "s=1; Path=/"),
        ("location", "http://mixer.example.org/next"),
    ]);
    for (name, value) in &want {
        assert_eq!(
            own.headers().get_all(name).iter().collect::<Vec<_>>(),
            [value]
        );
    }
    assert!(own.headers().get("referrer-policy").is_none());
    // The paths of fohmixer's own API are the app's here.
    let api = plain(&hub, get_from(NAME, "/api/version?x=1", LAN, &[])).await;
    assert_eq!(text_of(api).await, "app /api/version?x=1");
    // The other names keep theirs: fohmixer's answers, AbleSet's is down.
    let foh = plain(&hub, get_from(TLS_NAME, "/api/version", LAN, &[])).await;
    assert_eq!(foh.status(), StatusCode::OK);
    assert!(text_of(foh).await.contains("version"));
    let ableset = plain(&hub, get_from("ableset.example.org", "/", LAN, &[])).await;
    assert!(text_of(ableset).await.contains("ABLESET_DOWN"));
    let unknown = plain(&hub, get_from("other.example.org", "/seen", LAN, &[])).await;
    assert_eq!(unknown.status(), StatusCode::MISDIRECTED_REQUEST);
    hub.stop();
}

#[tokio::test]
async fn only_the_local_network_reaches_a_site() {
    let dir = tempfile::tempdir().unwrap();
    let hub = hub_with(dir.path(), &app().await);
    let tunnel = [("cf-connecting-ip", "203.0.113.7")];
    for (from, pairs) in [("127.0.0.1", &tunnel[..]), ("203.0.113.7", &[])] {
        let answer = plain(&hub, get_from(NAME, "/", from, pairs)).await;
        assert_eq!(answer.status(), StatusCode::FORBIDDEN, "{from}");
    }
    hub.stop();
}

#[tokio::test]
async fn the_plain_listener_sends_a_site_to_https_once_its_own_certificate_serves() {
    let dir = tempfile::tempdir().unwrap();
    let hub = hub_with(dir.path(), &app().await);
    let at = "127.0.0.1:0".parse().unwrap();
    let https = Arc::new(crate::https::Https::bind(at, Router::new()).unwrap());
    let _ = hub.https.set(Arc::clone(&https));
    let ca = TestCa::new();
    let now = crate::events::now_secs() as i64;
    let serve = |slot: Slot, name: &str| {
        let (chain, key) = ca.leaf(&[name], now - 3600, now + 86_400);
        let pem = crate::tls::checked(chain, key, name).unwrap();
        https.set_cert(slot, name, &pem).unwrap();
    };
    let ask = || async { plain(&hub, get_from(NAME, "/x?y=1", LAN, &[])).await };
    serve(Slot::Primary, TLS_NAME);
    serve(Slot::Site(1), "notes.example.org");
    assert_eq!(text_of(ask().await).await, "app /x?y=1");
    serve(Slot::Site(0), NAME);
    let moved = ask().await;
    assert_eq!(moved.status(), StatusCode::TEMPORARY_REDIRECT);
    let to = format!("https://{NAME}:{}/x?y=1", https.addr().port());
    assert_eq!(moved.headers()[header::LOCATION], to.as_str());
    let over_https = crate::https_router(hub.clone())
        .oneshot(get_from(NAME, "/x?y=1", LAN, &[]))
        .await;
    assert_eq!(text_of(over_https.unwrap()).await, "app /x?y=1");
    hub.stop();
}

#[tokio::test]
async fn a_sites_websocket_is_a_tunnel_with_its_host_and_origin_until_an_end_or_the_stop() {
    let dir = tempfile::tempdir().unwrap();
    let hub = hub_with(dir.path(), &app().await);
    let addr = listen(crate::app_router(hub.clone())).await;
    let host = format!("{NAME}:{}", addr.port());
    let url = format!("ws://{host}/ws");
    let origin = format!("http://{host}");
    let lan = || async move { TcpStream::connect(addr).await.unwrap() };
    let open = async |pairs: &[(&str, &str)]| socket(lan().await, &url, pairs).await;
    let sockets = || async { hub.status().await.sites[0].sockets };
    let none_left = || async {
        for _ in 0..200 {
            if sockets().await == 0 {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        false
    };
    let (mut ws, _) = open(&[("origin", &origin)]).await.unwrap();
    let ping = Message::text("ping");
    let hello = round_trip(&mut ws, ping.clone()).await;
    assert_eq!(hello, Message::text(format!("{host} {origin} -")));
    assert_eq!(round_trip(&mut ws, Message::text("two")).await, ping);
    assert_eq!(sockets().await, 1);
    ws.close(None).await.unwrap();
    drop(ws);
    assert!(none_left().await, "the page's close gave the slot back");
    // Another site's page never opens one.
    let foreign = [("origin", "https://evil.example.net")];
    assert_eq!(refused(open(&foreign).await), 403);
    let (mut ws, _) = open(&[]).await.unwrap();
    hub.stop();
    assert!(ends(&mut ws).await, "the stop closed the tunnel");
    assert!(hub.sites.closed(Duration::from_secs(5)).await);
}

#[tokio::test]
async fn an_open_tunnel_holds_the_stops_wait() {
    let (site, _records) = site_at(CLOSED);
    let sites = Sites(vec![Arc::clone(&site)]);
    assert!(!sites.is_empty() && Sites::default().is_empty());
    let slot = Arc::clone(&site.sockets).try_acquire_owned().unwrap();
    let wait = Duration::from_millis(50);
    assert!(!sites.closed(wait).await);
    drop(slot);
    assert!(sites.closed(wait).await);
}

#[tokio::test]
async fn an_app_that_does_not_answer_is_told_on_its_name_and_recorded_once() {
    let (site, records) = site_at(CLOSED);
    let page = ask(&site, "/", &[("sec-fetch-dest", "document")]).await;
    assert_eq!(page.status(), StatusCode::BAD_GATEWAY);
    assert_eq!(page.headers()["cache-control"], "no-store");
    let page = text_of(page).await;
    assert!(
        page.contains("mixer.example.org is not answering"),
        "{page}"
    );
    assert!(page.contains("http-equiv=\"refresh\" content=\"5\""));
    for _ in 0..3 {
        let json = ask(&site, "/a", &[]).await;
        assert_eq!(json.status(), StatusCode::BAD_GATEWAY);
        let json: Value = serde_json::from_str(&text_of(json).await).unwrap();
        assert_eq!(json["code"], "SITE_DOWN");
    }
    site.reached(StatusCode::OK);
    site.reached(StatusCode::OK);
    let rows: Vec<Value> = records.try_iter().collect();
    // The start (warn class), one more of the outage, its end.
    assert_eq!(rows.len(), 3, "{rows:?}");
    let error = rows[0]["error"].as_str().unwrap();
    assert!(
        error.starts_with("mixer.example.org does not answer: "),
        "{error}"
    );
    assert_eq!(
        (&rows[0]["site"], &rows[0]["status"]),
        (&json!(NAME), &json!(502))
    );
    assert!(rows[1].get("error").is_none() && rows[1].get("why").is_some());
    assert_eq!(rows[2]["why"], "the app answers again");
}

#[tokio::test]
async fn a_late_app_is_504_and_a_page_is_told_so_too() {
    let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (site, _records) = site_at(&format!("http://{}", silent.local_addr().unwrap()));
    let late = ask(&site, "/", &[("sec-fetch-dest", "iframe")]).await;
    assert!(!site.failing.load(Ordering::Relaxed), "no outage");
    assert_eq!(late.status(), StatusCode::GATEWAY_TIMEOUT);
    assert!(text_of(late).await.contains("is not answering"));
}

#[test]
fn an_outage_right_after_another_is_a_warn_class_record_too() {
    let (site, records) = site_at(CLOSED);
    let one = Ask {
        method: Method::GET,
        path: "/".into(),
        dest: None,
    };
    for _ in 0..2 {
        site.failed(&one, &Failure::Down("refused".into()));
        site.reached(StatusCode::OK);
    }
    let rows: Vec<Value> = records.try_iter().collect();
    let warn: Vec<bool> = rows.iter().map(crate::events::is_warn).collect();
    assert_eq!(warn, [true, false, true, false]);
}

#[tokio::test]
async fn an_upgrade_the_app_does_not_switch_is_answered_as_it_came() {
    let (site, _records) = site_at(&app().await);
    let upgrade = [("connection", "upgrade"), ("upgrade", "websocket")];
    let answer = ask(&site, "/no", &upgrade).await;
    assert_eq!(answer.status(), StatusCode::NOT_FOUND);
    assert!(answer.headers().get("upgrade").is_none());
    assert_eq!(text_of(answer).await, "no such");
}

#[tokio::test]
async fn a_full_site_is_503_until_an_answer_ends() {
    let (site, records) = site_at(&app().await);
    let mut held = Vec::new();
    for _ in 0..MAX_REQUESTS {
        held.push(ask(&site, "/hold", &[]).await);
    }
    assert_eq!(
        ask(&site, "/x", &[]).await.status(),
        StatusCode::SERVICE_UNAVAILABLE
    );
    held.pop();
    assert_eq!(text_of(ask(&site, "/x", &[]).await).await, "app /x");
    // A full hub is no outage of the app's.
    let rows: Vec<Value> = records.try_iter().collect();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["why"], "too many requests at once");
}

#[tokio::test]
async fn a_refused_request_never_reaches_the_app() {
    let (site, _records) = site_at(CLOSED);
    let through = |request| router(Arc::clone(&site), None).oneshot(request);
    let trace = request(Method::TRACE, NAME, "/", LAN, &[], Body::empty());
    let trace = through(trace).await.unwrap();
    assert_eq!(trace.status(), StatusCode::METHOD_NOT_ALLOWED);
    assert!(
        trace.headers()[header::ALLOW]
            .to_str()
            .unwrap()
            .contains("PATCH")
    );
    let upgrade = [
        ("connection", "upgrade"),
        ("upgrade", "websocket"),
        ("content-length", "3"),
    ];
    let body = ask(&site, "/ws", &upgrade).await;
    assert_eq!(body.status(), StatusCode::BAD_REQUEST);
    let all = Arc::clone(&site.sockets)
        .try_acquire_many_owned(MAX_SOCKETS as u32)
        .unwrap();
    assert_eq!(
        ask(&site, "/ws", &upgrade[..2]).await.status(),
        StatusCode::SERVICE_UNAVAILABLE
    );
    drop(all);
    let big = request(
        Method::POST,
        NAME,
        "/",
        LAN,
        &[("content-length", "17")],
        Body::empty(),
    );
    assert_eq!(
        through(big).await.unwrap().status(),
        StatusCode::PAYLOAD_TOO_LARGE
    );
}

#[test]
fn every_failure_has_its_status() {
    let why = String::new;
    for (failure, status) in [
        (Failure::Method(why()), 405),
        (Failure::Target(why()), 400),
        (Failure::CrossSite(why()), 403),
        (Failure::UpgradeBody(why()), 400),
        (Failure::BrokenBody(why()), 400),
        (Failure::Closed(why()), 502),
        (Failure::Busy(why()), 503),
        (Failure::TooLarge(why()), 413),
        (Failure::Down(why()), 502),
        (Failure::Timeout(why()), 504),
    ] {
        assert_eq!(status_of(&failure).as_u16(), status, "{failure:?}");
    }
}
