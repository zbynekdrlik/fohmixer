//! Further names on the hub's HTTPS listener (#317, `[sites]`): each goes to
//! a web app on this PC, because the hub holds the PC's port 443 and the
//! church network reaches such an app only through it.
//!
//! - [`dispatch`] sends a request whose `Host` is a site's name to that
//!   site's [`router`], on both listeners; every other request goes on
//!   untouched to AbleSet's name and fohmixer's.
//! - The app decides who may use it: no login of the hub's. Only the local
//!   network is served (`access::middleware` without a gate): a request
//!   through a proxy or from a public address is refused, as the app's
//!   internet path is its own tunnel. The other guards are AbleSet's
//!   (`ableset::refusal`, another site's requests and WebSockets).
//! - `Host` and `Origin` go on as they came and the answers come back as
//!   they are, hop-by-hop headers aside; the hub's own login stays out of
//!   both (`login::is_cookie`). A WebSocket is a byte tunnel, as
//!   AbleSet's (`ableset::pipe`, its bounds included).
//! - Its certificate is its own (`tls::Slot::Site`); once it serves, the
//!   plain listener sends the name to HTTPS (`[tls] redirect_http`).
//! - An app that does not answer is told on its name only ([`Site::failed`]),
//!   with a `site_proxy` record at the outage's start and at its end; the
//!   tunnels are `site_ws` records. All are rationed per kind.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Body;
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{Method, StatusCode, header};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse, Redirect, Response};
use fohmixer_proto::client::SiteStatus;
use hyper::upgrade::OnUpgrade;
use hyper_util::rt::TokioIo;
use serde_json::json;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, watch};
use tower::ServiceExt as _;

use crate::ableset::proxy::{self, Failure, Proxy};
use crate::ableset::{
    self, EDGE_RECORDS, Ended, HALF_CLOSE_GRACE, MAX_REQUESTS, MAX_SOCKETS, Ws, clip,
};
use crate::access::{DenyLines, Guard};
use crate::config::Config;
use crate::events::EventLog;
use crate::ration::Ration;
use crate::ws::Opener;
use crate::{Hub, login, routes, tls::Slot};

/// At most this many `site_proxy` records (and warn lines) of one kind per
/// `ration::GAP`, an outage's start and end aside (`ableset::EDGE_RECORDS`): an app that is down is asked again by every open page.
pub const PROXY_RECORDS: u32 = 1;

/// Every `[sites]` name.
#[derive(Clone, Default)]
pub struct Sites(Vec<Arc<Site>>);

impl Sites {
    /// The sites of `config`, in the table's order (a site's place is its
    /// `Slot::Site`).
    pub fn new(config: &Config, events: &EventLog) -> Self {
        let site = |(name, upstream): (&String, &String)| {
            let proxy = Proxy::new(name, upstream, proxy::HEAD_TIMEOUT, proxy::MAX_BODY);
            Arc::new(Site::new(name, proxy, events.clone()))
        };
        Self(config.sites.iter().map(site).collect())
    }

    /// Whether there is none.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The hub's stop: every tunnel ends.
    pub fn stop(&self) {
        for site in &self.0 {
            site.stop.send_replace(true);
        }
    }

    /// Waits up to `bound` for every tunnel to end after [`Sites::stop`];
    /// whether they did.
    pub async fn closed(&self, bound: Duration) -> bool {
        let every = async {
            for site in &self.0 {
                let _ = site.sockets.acquire_many(MAX_SOCKETS as u32).await;
            }
        };
        tokio::time::timeout(bound, every).await.is_ok()
    }

    /// The open WebSockets in `/api/status` `sites` (`RemoteState::sites`,
    /// the same order).
    pub fn fill(&self, status: &mut [SiteStatus]) {
        for (site, status) in self.0.iter().zip(status) {
            status.sockets = MAX_SOCKETS - site.sockets.available_permits();
        }
    }

    /// Each name with its application, for [`dispatch`]; `redirect`: the
    /// plain-HTTP listener's hub.
    pub fn routers(&self, redirect: Option<&Hub>) -> Dispatch {
        let one = |(n, site): (usize, &Arc<Site>)| {
            let to_https = redirect.map(|hub| (hub.clone(), n));
            (site.name.clone(), router(Arc::clone(site), to_https))
        };
        Dispatch(self.0.iter().enumerate().map(one).collect())
    }
}

/// The sites' names and applications, the state of [`dispatch`].
#[derive(Clone)]
pub struct Dispatch(Arc<[(String, Router)]>);

/// The outermost layer: a request for a site's name goes to its
/// application, any other one on.
pub async fn dispatch(State(to): State<Dispatch>, request: Request, next: Next) -> Response {
    let host = routes::request_host(&request);
    let site =
        to.0.iter()
            .find(|(name, _)| ableset::for_ableset(host, name));
    match site.map(|(_, router)| router.clone()) {
        Some(router) => {
            let Ok(response) = router.oneshot(request).await;
            response
        }
        None => next.run(request).await,
    }
}

/// One name and the app behind it.
pub struct Site {
    name: String,
    proxy: Proxy,
    events: EventLog,
    /// The rations of its `access: DENY` lines, shared by both listeners.
    deny_lines: DenyLines,
    /// The requests with the app now, each until its answer's body ends.
    slots: Arc<Semaphore>,
    /// The WebSocket tunnels, each until its close record.
    sockets: Arc<Semaphore>,
    /// The last tunnel's number.
    tunnels: AtomicU64,
    stop: watch::Sender<bool>,
    /// The app did not answer the last request.
    failing: AtomicBool,
    rations: Mutex<HashMap<&'static str, Ration>>,
}

impl Site {
    fn new(name: &str, proxy: Proxy, events: EventLog) -> Self {
        Self {
            name: name.to_string(),
            proxy,
            events,
            deny_lines: DenyLines::default(),
            slots: Arc::new(Semaphore::new(MAX_REQUESTS)),
            sockets: Arc::new(Semaphore::new(MAX_SOCKETS)),
            tunnels: AtomicU64::new(0),
            stop: watch::Sender::new(false),
            failing: AtomicBool::new(false),
            rations: Mutex::default(),
        }
    }

    /// Whether a record of `kind` is due, at most `per_gap` per gap: the
    /// count left out before it.
    fn due(&self, kind: &'static str, per_gap: u32) -> Option<u64> {
        let mut rations = self.rations.lock().unwrap_or_else(PoisonError::into_inner);
        let ration = rations.entry(kind).or_default();
        ration.take(Instant::now(), per_gap)
    }

    /// The app answered: an outage, if any, is over.
    fn reached(&self, status: StatusCode) {
        if self.failing.swap(false, Ordering::Relaxed)
            && let Some(skipped) = self.due("up", EDGE_RECORDS)
        {
            tracing::info!(site = %self.name, skipped, "site: the app answers again");
            let fields = json!({
                "site": self.name, "status": status.as_u16(),
                "why": "the app answers again", "skipped": skipped
            });
            self.events.record("site_proxy", fields);
        }
    }

    /// The hub's own answer to a request that did not reach the app, and its
    /// record: under `error` (a warn-class record) at an outage's start, else
    /// under `why`.
    fn failed(&self, ask: &Ask, failure: &Failure) -> Response {
        // One late answer is no outage: the app may answer all else.
        let down = matches!(failure, Failure::Down(_));
        let starts = down && !self.failing.swap(true, Ordering::Relaxed);
        let answer = self.refused(ask.dest.as_deref(), failure);
        let kind = if starts { "start" } else { failure.kind() };
        let per_gap = if starts { EDGE_RECORDS } else { PROXY_RECORDS };
        let Some(skipped) = self.due(kind, per_gap) else {
            return answer;
        };
        let (method, path) = (clip(ask.method.as_str()), clip(&ask.path));
        let (status, why) = (answer.status().as_u16(), failure.why());
        tracing::warn!(site = %self.name, method = %method, path = ?path, status, skipped, "site: {why}");
        let mut fields = json!({
            "site": self.name, "method": method, "path": path,
            "status": status, "skipped": skipped
        });
        fields[if starts { "error" } else { "why" }] = json!(why);
        self.events.record("site_proxy", fields);
        answer
    }

    /// The answer of [`Site::failed`]: for a page (`Sec-Fetch-Dest` `document`
    /// or `iframe`) whose app is down one that tries again in 5 s, else JSON.
    fn refused(&self, dest: Option<&str>, failure: &Failure) -> Response {
        let status = status_of(failure);
        if failure.is_ableset() && matches!(dest, Some("document" | "iframe")) {
            let headers = [
                (header::CONTENT_TYPE, "text/html; charset=utf-8"),
                (header::CACHE_CONTROL, "no-store"),
                (
                    header::CONTENT_SECURITY_POLICY,
                    "default-src 'none'; style-src 'unsafe-inline'",
                ),
            ];
            return (status, headers, down_page(&self.name)).into_response();
        }
        let code = format!("SITE_{}", failure.kind().to_ascii_uppercase());
        let text = format!("{}: {}", self.name, failure.why());
        let answer = crate::routes::error_response(status, &code, &text);
        match failure {
            Failure::Method(_) => {
                let allow = "GET, HEAD, POST, PUT, PATCH, DELETE, OPTIONS";
                ([(header::ALLOW, allow)], answer).into_response()
            }
            _ => answer,
        }
    }

    /// Tunnel `n` opened or closed: its `site_ws` record.
    fn ws_note(&self, n: u64, opener: &Opener, ws: &Ws<'_>) {
        let Some(skipped) = self.due(ws.kind(), ableset::WS_RECORDS) else {
            return;
        };
        let mut fields = ableset::ws_fields(n, opener, ws, skipped);
        fields["site"] = json!(self.name);
        tracing::info!(site = %self.name, client = n, skipped, "site: WebSocket {}", ws.kind());
        self.events.record("site_ws", fields);
    }

    /// A tunnel's life: both upgrades within the head bound, then its bytes
    /// until an end closes or the hub stops, then its record; the slot last.
    async fn carry(
        self: Arc<Self>,
        n: u64,
        opener: Opener,
        page: OnUpgrade,
        app: OnUpgrade,
        slot: OwnedSemaphorePermit,
    ) {
        let _slot = slot;
        let started = Instant::now();
        let mut stop = self.stop.subscribe();
        let bound = self.proxy.head_timeout();
        let ended = match ableset::upgraded(page, app, bound, &mut stop).await {
            Ok((page, app)) => {
                let (page, app) = (TokioIo::new(page), TokioIo::new(app));
                ableset::pipe(&self.name, page, app, &mut stop, HALF_CLOSE_GRACE).await
            }
            Err(why) => Ended {
                up: 0,
                down: 0,
                why,
            },
        };
        let ms = started.elapsed().as_millis() as u64;
        self.ws_note(n, &opener, &Ws::Close { ms, ended: &ended });
    }
}

/// The status of a request that did not reach the app (pure).
pub fn status_of(failure: &Failure) -> StatusCode {
    match failure {
        Failure::Method(_) => StatusCode::METHOD_NOT_ALLOWED,
        Failure::Target(_) | Failure::UpgradeBody(_) | Failure::BrokenBody(_) => {
            StatusCode::BAD_REQUEST
        }
        Failure::CrossSite(_) => StatusCode::FORBIDDEN,
        Failure::Closed(_) | Failure::Down(_) => StatusCode::BAD_GATEWAY,
        Failure::Busy(_) => StatusCode::SERVICE_UNAVAILABLE,
        Failure::TooLarge(_) => StatusCode::PAYLOAD_TOO_LARGE,
        Failure::Timeout(_) => StatusCode::GATEWAY_TIMEOUT,
    }
}

/// The page of a name whose app does not answer (`name`: a DNS name, so
/// nothing to escape).
pub fn down_page(name: &str) -> String {
    format!(
        "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width\">\
         <meta http-equiv=\"refresh\" content=\"5\"><title>{name}</title>\
         <style>body{{font:18px sans-serif;margin:2em}}</style>\
         <p>{name} is not answering on its computer. Retrying in 5 s.</p></html>"
    )
}

/// What a record and the answer need of a request.
struct Ask {
    method: Method,
    path: String,
    dest: Option<String>,
}

impl Ask {
    fn of(request: &Request) -> Self {
        let dest = request.headers().get("sec-fetch-dest");
        Self {
            method: request.method().clone(),
            path: request.uri().path().to_string(),
            dest: dest.and_then(|v| v.to_str().ok()).map(str::to_string),
        }
    }
}

/// A site's application: the proxy behind the local network's check, and
/// with `to_https` (the plain listener's hub and the site's place) the
/// redirect.
fn router(site: Arc<Site>, to_https: Option<(Hub, usize)>) -> Router {
    let guard = Guard {
        gate: None,
        lines: site.deny_lines.clone(),
    };
    let app = Router::new()
        .fallback(forward)
        .layer(from_fn_with_state(guard, crate::access::middleware));
    let app = match to_https {
        Some((hub, n)) => {
            let state = (hub, n, site.name.clone());
            app.layer(from_fn_with_state(state, https_redirect))
        }
        None => app,
    };
    app.with_state(site)
}

/// The plain listener's redirect of a site's name to HTTPS, once its
/// certificate serves.
async fn https_redirect(
    State((hub, n, name)): State<(Hub, usize, String)>,
    request: Request,
    next: Next,
) -> Response {
    let on = hub.config.tls.as_ref().is_some_and(|tls| tls.redirect_http);
    let https = hub.https.get().filter(|h| on && h.serves(Slot::Site(n)));
    let port = https.map(|https| https.addr().port());
    let (host, proxied, path) = routes::redirect_inputs(&request);
    match routes::redirect_to(host, proxied, &name, port, path) {
        Some(location) => Redirect::temporary(&location).into_response(),
        None => next.run(request).await,
    }
}

/// A request on to the app, and its answer without the login's cookie.
async fn forward(State(site): State<Arc<Site>>, request: Request) -> Response {
    let mut answer = pass(site, request).await;
    login::keep_out(answer.headers_mut());
    answer
}

/// A request on to the app, holding a slot until its answer's body ends.
async fn pass(site: Arc<Site>, request: Request) -> Response {
    let ask = Ask::of(&request);
    let (method, headers) = (request.method(), request.headers());
    if let Some(failure) = ableset::refusal(method, request.uri(), headers) {
        return site.failed(&ask, &failure);
    }
    if ableset::is_upgrade(method, request.version(), headers) {
        return tunnel(site, request, &ask).await;
    }
    let Ok(slot) = Arc::clone(&site.slots).try_acquire_owned() else {
        let busy = Failure::Busy("too many requests at once".to_string());
        return site.failed(&ask, &busy);
    };
    match site.proxy.send(request).await {
        Ok(answer) => {
            site.reached(answer.status());
            answer.map(|body| ableset::held(body, slot))
        }
        Err(failure) => site.failed(&ask, &failure),
    }
}

/// A WebSocket upgrade on to the app: its 101 back to the page and the two
/// connections one byte tunnel; any other answer as it came.
async fn tunnel(site: Arc<Site>, mut request: Request, ask: &Ask) -> Response {
    if let Some(failure) = ableset::upgrade_body(request.headers()) {
        return site.failed(ask, &failure);
    }
    let Ok(slot) = Arc::clone(&site.sockets).try_acquire_owned() else {
        let busy = Failure::Busy("too many WebSockets at once".to_string());
        return site.failed(ask, &busy);
    };
    // The local network's check refused a request without its peer.
    let peer = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map_or_else(|| SocketAddr::from(([0, 0, 0, 0], 0)), |info| info.0);
    let opener = crate::ws::opener(peer, request.headers());
    let page = hyper::upgrade::on(&mut request);
    match site.proxy.open(request).await {
        Ok(mut answer) if answer.status() == StatusCode::SWITCHING_PROTOCOLS => {
            site.reached(answer.status());
            let app = hyper::upgrade::on(&mut answer);
            let n = site.tunnels.fetch_add(1, Ordering::Relaxed) + 1;
            site.ws_note(n, &opener, &Ws::Open);
            tokio::spawn(Arc::clone(&site).carry(n, opener, page, app, slot));
            let (mut parts, _) = answer.into_parts();
            ableset::strip_hop_by_hop(&mut parts.headers);
            ableset::upgrade_headers(&mut parts.headers);
            Response::from_parts(parts, Body::empty())
        }
        Ok(answer) => {
            site.reached(answer.status());
            proxy::answer(answer).map(|body| ableset::held(body, slot))
        }
        Err(failure) => site.failed(ask, &failure),
    }
}

#[cfg(test)]
#[path = "sites/tests.rs"]
mod tests;
