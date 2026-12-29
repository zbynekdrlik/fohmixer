//! The hub connection's rules (S4 design note §4, §6): the reconnect
//! schedule (under 2 s, never giving up), the protocol handshake (iemmixer's
//! `handshake.rs` @ 22372bc: a bounded reload on a protocol mismatch, since
//! #26 on a hub of another build, and since #90 on a hub that sends its
//! pages another policy than this page's), the
//! WebSocket URL, and what an HTTP answer of the hub means. The browser
//! calls (`get_text`, `reload`, `last_reload`) are thin wrappers.

use fohmixer_proto::client::UI_PROTO;
use fohmixer_proto::layout::LayoutResponse;
use wasm_bindgen::JsCast;

/// The first reconnect waits this long, doubling up to `RECONNECT_MAX_MS`.
pub const RECONNECT_FIRST_MS: f64 = 500.0;
pub const RECONNECT_MAX_MS: f64 = 2000.0;
/// At most one handshake reload per this interval.
pub const RELOAD_GAP_MS: f64 = 60_000.0;
/// Where the last handshake reload time is kept (per browser).
const RELOAD_KEY: &str = "fohmixer_proto_reload_at";

/// The wait before reconnect attempt `attempt` (0 for the first).
pub fn reconnect_delay(attempt: u32) -> f64 {
    let doubled = RECONNECT_FIRST_MS * 2f64.powi(attempt.min(16) as i32);
    doubled.min(RECONNECT_MAX_MS)
}

/// The client WebSocket URL of a page served from `host` over `scheme`
/// (`http:`/`https:`); the browser sends the login's cookie with it.
pub fn ws_url(page_scheme: &str, host: &str) -> String {
    let scheme = if page_scheme == "https:" { "wss" } else { "ws" };
    format!("{scheme}://{host}/ws?proto={UI_PROTO}")
}

/// The audio socket's URL (#210, the hub's `/ws/audio`): the page's own
/// host and scheme, as the hub socket's.
pub fn audio_url(page_scheme: &str, host: &str) -> String {
    let scheme = if page_scheme == "https:" { "wss" } else { "ws" };
    format!("{scheme}://{host}/ws/audio")
}

/// What the page does about the handshake.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Keep,
    Reload,
}

/// Whether a reload is allowed at `now` after the last one at `last`.
fn may_reload(now: f64, last: Option<f64>) -> bool {
    last.is_none_or(|t| now - t >= RELOAD_GAP_MS || now < t)
}

/// Whether the hub now sends its pages another policy than the one this
/// page loaded with (#90): `hub`, the hello's `policy`; `page`, the revision
/// the hub wrote into this page's `index.html`
/// (`fohmixer_proto::client::POLICY_META`). Either one unknown (a hub or a
/// page of an older build, whose build differs anyway) is no change.
pub fn policy_changed(hub: Option<&str>, page: Option<&str>) -> bool {
    hub.zip(page).is_some_and(|(hub, page)| hub != page)
}

/// The decision on the hub's hello: reload (at most once a minute) when
/// the hub does not serve this page's protocol, runs another build than
/// the page's own (`server_build`, the hub's `fohmixer_proto::VERSION`), or
/// sends its pages another policy than the one this page loaded with
/// (`server_policy` against `page_policy`, [`policy_changed`]).
/// The build check (#26) brings an open page, a Home Screen app included,
/// onto the new bundle after every deploy: the hub restarts, the socket
/// reconnects, the hello names the new build. The policy check (#90) does
/// the same for a restart with the same build and another config (`[ableset]`
/// added: the page's old policy refused AbleSet's tab). `sw.js` is
/// network-only, so the reload fetches the new bundle and its policy.
pub fn on_hello(
    server_proto: u32,
    min_client_proto: u32,
    server_build: &str,
    server_policy: Option<&str>,
    page_policy: Option<&str>,
    now: f64,
    last: Option<f64>,
) -> Decision {
    let served = (min_client_proto..=server_proto).contains(&UI_PROTO);
    let current =
        server_build == fohmixer_proto::VERSION && !policy_changed(server_policy, page_policy);
    if (served && current) || !may_reload(now, last) {
        Decision::Keep
    } else {
        Decision::Reload
    }
}

/// The decision of a page without a socket (the review, #320) on the build
/// the hub says it runs: another one's page is loaded, at most once a minute
/// and never while this one `plays`.
pub fn on_build(server_build: &str, plays: bool, now: f64, last: Option<f64>) -> Decision {
    if server_build == fohmixer_proto::VERSION || plays || !may_reload(now, last) {
        Decision::Keep
    } else {
        Decision::Reload
    }
}

/// The decision when the hub never said hello, or closed the socket with
/// the reload code.
pub fn on_missing_hello(now: f64, last: Option<f64>) -> Decision {
    if may_reload(now, last) {
        Decision::Reload
    } else {
        Decision::Keep
    }
}

/// What `GET /api/layout` answered.
#[derive(Debug, Clone, PartialEq)]
pub enum LayoutFetch {
    /// The served layout.
    Layout(Box<LayoutResponse>),
    /// Nobody is logged in here (any more): back to the login.
    Unauthorized,
    /// The hub serves no layout yet (it says why).
    NoLayout(String),
    /// Anything else: try again later.
    Failed(String),
}

/// Classifies an answer of `GET /api/layout`.
pub fn layout_fetch(status: u16, body: &str) -> LayoutFetch {
    match status {
        200 => match serde_json::from_str::<LayoutResponse>(body) {
            Ok(layout) => LayoutFetch::Layout(Box::new(layout)),
            Err(e) => LayoutFetch::Failed(format!("unreadable layout: {e}")),
        },
        401 => LayoutFetch::Unauthorized,
        503 => LayoutFetch::NoLayout(api_message(body)),
        other => LayoutFetch::Failed(format!("HTTP {other}: {}", api_message(body))),
    }
}

/// The `message` of an API error body, or the body itself.
pub fn api_message(body: &str) -> String {
    serde_json::from_str::<fohmixer_proto::client::ApiError>(body)
        .map_or_else(|_| body.trim().to_string(), |e| e.message)
}

/// `GET /api/layout`, once the hub has said that somebody is still in: a
/// refused request would be an error on the console.
pub async fn fetch_layout() -> LayoutFetch {
    match wstack_login::page::who().await {
        Ok(Some(_)) => {}
        Ok(None) => return LayoutFetch::Unauthorized,
        Err(e) => return LayoutFetch::Failed(e.to_string()),
    }
    match get_text("/api/layout").await {
        Ok((status, body)) => layout_fetch(status, &body),
        Err(why) => LayoutFetch::Failed(why),
    }
}

/// The hub's answer to a GET (the browser sends the login's cookie with
/// it), or the error of a request that never got one.
async fn get(url: &str) -> Result<web_sys::Response, String> {
    let window = web_sys::window().ok_or("no window")?;
    wasm_bindgen_futures::JsFuture::from(window.fetch_with_str(url))
        .await
        .and_then(JsCast::dyn_into)
        .map_err(|e| format!("{e:?}"))
}

/// A GET of the hub: `(status, body)`, or the error of a request that never
/// got an answer.
pub async fn get_text(url: &str) -> Result<(u16, String), String> {
    text_of(&get(url).await?).await
}

/// An answer's `(status, body)`.
async fn text_of(response: &web_sys::Response) -> Result<(u16, String), String> {
    let status = response.status();
    let text = response.text().map_err(|e| format!("{e:?}"))?;
    let text = wasm_bindgen_futures::JsFuture::from(text)
        .await
        .map_err(|e| format!("{e:?}"))?;
    Ok((status, text.as_string().unwrap_or_default()))
}

/// Sends `body`, a JSON text, with a PUT: `(status, body)` as [`get_text`].
pub async fn put_json(url: &str, body: &str) -> Result<(u16, String), String> {
    let said = |e: wasm_bindgen::JsValue| format!("{e:?}");
    let init = web_sys::RequestInit::new();
    init.set_method("PUT");
    init.set_body(&wasm_bindgen::JsValue::from_str(body));
    let headers = web_sys::Headers::new().map_err(said)?;
    headers
        .set("content-type", "application/json")
        .map_err(said)?;
    init.set_headers(&headers);
    let request = web_sys::Request::new_with_str_and_init(url, &init).map_err(said)?;
    let window = web_sys::window().ok_or("no window")?;
    let response = wasm_bindgen_futures::JsFuture::from(window.fetch_with_request(&request))
        .await
        .and_then(JsCast::dyn_into)
        .map_err(said)?;
    text_of(&response).await
}

/// Whether the hub took what it was told, or refused it for good. It did not
/// while it is broken, and a login that is over may be there again.
fn answers(status: u16) -> bool {
    status < 500 && status != 401
}

/// POSTs `body`, a JSON text, right now: `keepalive`, so it arrives also
/// from a page that is being left or reloaded. Await what it gives, or a
/// failed request is an unhandled rejection: whether the hub [`answers`].
pub fn tell(url: &str, body: &str) -> impl Future<Output = bool> + use<> {
    let answer = posted(url, body).map(wasm_bindgen_futures::JsFuture::from);
    async move {
        let Some(answer) = answer else { return false };
        let response = answer.await.ok();
        let response = response.and_then(|response| response.dyn_into::<web_sys::Response>().ok());
        response.is_some_and(|response| answers(response.status()))
    }
}

fn posted(url: &str, body: &str) -> Option<js_sys::Promise> {
    let window = web_sys::window()?;
    let init = web_sys::RequestInit::new();
    init.set_method("POST");
    init.set_body(&wasm_bindgen::JsValue::from_str(body));
    // web-sys 0.3.91's RequestInit has no keepalive setter.
    let _ = js_sys::Reflect::set(&init, &"keepalive".into(), &true.into());
    let headers = web_sys::Headers::new().ok()?;
    let _ = headers.set("content-type", "application/json");
    init.set_headers(&headers);
    let request = web_sys::Request::new_with_str_and_init(url, &init).ok()?;
    Some(window.fetch_with_request(&request))
}

/// A GET of a binary answer (a Pro-Q 4 card's last picture, #71 PR E): its
/// status and, for a 200, its body as a blob; the error of a request that
/// never got an answer.
pub async fn get_blob(url: &str) -> Result<(u16, Option<web_sys::Blob>), String> {
    let response = get(url).await?;
    let status = response.status();
    if status != 200 {
        return Ok((status, None));
    }
    let blob = response.blob().map_err(|e| format!("{e:?}"))?;
    let blob = wasm_bindgen_futures::JsFuture::from(blob)
        .await
        .map_err(|e| format!("{e:?}"))?;
    Ok((status, blob.dyn_into().ok()))
}

/// The last handshake reload time (local storage; wall clock ms,
/// `dom::wall_now`, so it compares across page loads).
pub fn last_reload() -> Option<f64> {
    crate::dom::storage_get(RELOAD_KEY)?.parse().ok()
}

/// Records the reload time (`now`, wall clock ms) and reloads the page.
pub fn reload(now: f64, why: &str) {
    crate::dom::log(&format!("protocol handshake: {why}; reloading"));
    crate::dom::storage_set(RELOAD_KEY, &now.to_string());
    if let Some(window) = web_sys::window() {
        let _ = window.location().reload();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_broken_hub_and_one_that_knows_nobody_did_not_answer() {
        for (status, is) in [
            (204, true),
            (400, true),
            (401, false),
            (403, true),
            (499, true),
            (500, false),
            (502, false),
        ] {
            assert_eq!(answers(status), is, "{status}");
        }
    }

    #[test]
    fn reconnects_start_at_half_a_second_and_stay_under_two() {
        assert_eq!(reconnect_delay(0), 500.0);
        assert_eq!(reconnect_delay(1), 1000.0);
        assert_eq!(reconnect_delay(2), 2000.0);
        assert_eq!(reconnect_delay(3), 2000.0);
        assert_eq!(reconnect_delay(u32::MAX), 2000.0);
    }

    #[test]
    fn the_sockets_are_on_the_pages_own_host() {
        let host = "10.0.0.5:8480";
        assert_eq!(audio_url("http:", host), "ws://10.0.0.5:8480/ws/audio");
        assert_eq!(audio_url("https:", "foh.local"), "wss://foh.local/ws/audio");
        assert_eq!(ws_url("http:", host), "ws://10.0.0.5:8480/ws?proto=2");
        assert_eq!(ws_url("https:", "foh.local"), "wss://foh.local/ws?proto=2");
    }

    /// This page's own build, as the hub names its build in the hello.
    const SAME: &str = fohmixer_proto::VERSION;
    /// The page policy this page loaded with, and the hub's the same (#90).
    const P: Option<&str> = Some("0123456789abcdef");

    #[test]
    fn a_served_protocol_keeps_the_page() {
        // This page speaks protocol 2 (#43).
        assert_eq!(on_hello(2, 2, SAME, P, P, 0.0, None), Decision::Keep);
        assert_eq!(on_hello(3, 2, SAME, P, P, 0.0, None), Decision::Keep);
        assert_eq!(on_hello(2, 1, SAME, P, P, 0.0, None), Decision::Keep);
        // The hub no longer serves this page, or is older than it.
        assert_eq!(on_hello(4, 3, SAME, P, P, 1e6, None), Decision::Reload);
        assert_eq!(on_hello(1, 1, SAME, P, P, 1e6, None), Decision::Reload);
        assert_eq!(on_hello(0, 0, SAME, P, P, 1e6, None), Decision::Reload);
    }

    #[test]
    fn a_hub_of_another_build_reloads_the_page_onto_its_bundle() {
        // #26: a deploy with the same protocol still brings an open page
        // (a Home Screen app) onto the new bundle by itself.
        let t = 1_000_000.0;
        assert_eq!(on_hello(2, 2, SAME, P, P, t, None), Decision::Keep);
        assert_eq!(
            on_hello(2, 2, "0.0.0-other", P, P, t, None),
            Decision::Reload
        );
        assert_eq!(on_hello(2, 2, "", P, P, t, None), Decision::Reload);
        // The build is compared whole, not by prefix.
        let longer = format!("{SAME}.1");
        assert_eq!(on_hello(2, 2, &longer, P, P, t, None), Decision::Reload);
        // Still at most once a minute: a page that just reloaded keeps
        // itself (the hub may serve an older bundle than it names).
        let other = "0.0.0-other";
        assert_eq!(
            on_hello(2, 2, other, P, P, t, Some(t - 59_999.0)),
            Decision::Keep
        );
        assert_eq!(
            on_hello(2, 2, other, P, P, t, Some(t - 60_000.0)),
            Decision::Reload
        );
    }

    #[test]
    fn a_page_without_a_socket_follows_the_hubs_build_too() {
        let t = 1_000_000.0;
        let other = |plays: bool, last: Option<f64>| on_build("0.0.0-other", plays, t, last);
        assert_eq!(on_build(SAME, false, t, None), Decision::Keep);
        assert_eq!(other(false, None), Decision::Reload);
        assert_eq!(other(true, None), Decision::Keep);
        assert_eq!(other(false, Some(t - 59_999.0)), Decision::Keep);
        assert_eq!(other(false, Some(t - 60_000.0)), Decision::Reload);
    }

    #[test]
    fn a_hub_that_sends_another_page_policy_reloads_the_page() {
        // #90: a hub restarted with [ableset] added, the same build: the
        // page's policy refused AbleSet's tab until it reloaded.
        let t = 1_000_000.0;
        let other = Some("fedcba9876543210");
        assert_eq!(on_hello(2, 2, SAME, other, P, t, None), Decision::Reload);
        assert_eq!(on_hello(2, 2, SAME, P, other, t, None), Decision::Reload);
        // The same policy (a plain restart): nothing.
        assert_eq!(on_hello(2, 2, SAME, P, P, t, None), Decision::Keep);
        // Either one unknown (a hub or a page of an older build) is no change.
        assert_eq!(on_hello(2, 2, SAME, None, P, t, None), Decision::Keep);
        assert_eq!(on_hello(2, 2, SAME, P, None, t, None), Decision::Keep);
        assert_eq!(on_hello(2, 2, SAME, None, None, t, None), Decision::Keep);
        // Another build still reloads with the same policy, or none known.
        assert_eq!(
            on_hello(2, 2, "0.0.0-other", P, P, t, None),
            Decision::Reload
        );
        assert_eq!(
            on_hello(2, 2, "0.0.0-other", None, None, t, None),
            Decision::Reload
        );
        // At most once a minute, as for a build.
        assert_eq!(
            on_hello(2, 2, SAME, other, P, t, Some(t - 59_999.0)),
            Decision::Keep
        );
        assert_eq!(
            on_hello(2, 2, SAME, other, P, t, Some(t - 60_000.0)),
            Decision::Reload
        );
    }

    #[test]
    fn a_policy_changed_only_when_both_are_known_and_differ() {
        assert!(policy_changed(Some("a"), Some("b")));
        assert!(!policy_changed(Some("a"), Some("a")));
        assert!(!policy_changed(None, Some("a")));
        assert!(!policy_changed(Some("a"), None));
        assert!(!policy_changed(None, None));
        // Compared whole, not by prefix.
        assert!(policy_changed(Some("ab"), Some("a")));
    }

    #[test]
    fn reloads_are_at_most_one_per_minute() {
        let t = 1_000_000.0;
        assert_eq!(
            on_hello(4, 3, SAME, P, P, t, Some(t - 59_999.0)),
            Decision::Keep
        );
        assert_eq!(
            on_hello(4, 3, SAME, P, P, t, Some(t - 60_000.0)),
            Decision::Reload
        );
        assert_eq!(on_missing_hello(t, Some(t - 1_000.0)), Decision::Keep);
        assert_eq!(
            on_missing_hello(t, Some(t - RELOAD_GAP_MS)),
            Decision::Reload
        );
        assert_eq!(on_missing_hello(t, None), Decision::Reload);
        assert_eq!(
            on_missing_hello(t, Some(t)),
            Decision::Keep,
            "not twice at once"
        );
        // A clock that went backwards does not block reloads for ever.
        assert_eq!(on_missing_hello(t, Some(t + 5_000.0)), Decision::Reload);
    }

    #[test]
    fn layout_answers_are_classified() {
        let body = json!({"rev": 3, "layout": {
            "schema": 2, "default_page": "p",
            "pages": [{"id": "p", "title": "P"}]}})
        .to_string();
        let LayoutFetch::Layout(layout) = layout_fetch(200, &body) else {
            panic!("a layout")
        };
        assert_eq!(layout.rev, 3);
        assert_eq!(layout.layout.pages[0].id, "p");
        assert!(
            matches!(layout_fetch(200, "{"), LayoutFetch::Failed(e) if e.starts_with("unreadable layout: "))
        );
        assert_eq!(layout_fetch(401, ""), LayoutFetch::Unauthorized);
        assert_eq!(
            layout_fetch(
                503,
                r#"{"code":"NO_LAYOUT","message":"layout.json: schema 3"}"#
            ),
            LayoutFetch::NoLayout("layout.json: schema 3".into())
        );
        assert_eq!(
            layout_fetch(500, " oops \n"),
            LayoutFetch::Failed("HTTP 500: oops".into())
        );
        assert_eq!(
            layout_fetch(421, r#"{"code":"UNKNOWN_HOST","message":"no"}"#),
            LayoutFetch::Failed("HTTP 421: no".into())
        );
    }
}
