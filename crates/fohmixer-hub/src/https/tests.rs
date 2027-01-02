use std::sync::atomic::{AtomicBool, Ordering};

use axum::extract::ConnectInfo;
use axum::routing::get;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

use super::*;
use crate::test_certs::{TestCa, connect, free, shown, until};

const NAME: &str = "foh.example.org";
const ABLESET: &str = "ableset.example.org";

/// A hub's configuration with a name of each kind.
fn config(dir: &Path) -> Config {
    let text = format!("[tls]\nname = \"{NAME}\"\n[ableset]\nname = \"{ABLESET}\"\n");
    Config::parse(&text, dir).unwrap()
}

/// A listener of `config`'s names on a port of its own.
fn listener(config: &Config, state: &Arc<RemoteState>, header_read: Duration) -> Https {
    Https::open(free(), config, state, Router::new(), header_read).unwrap()
}

#[test]
fn every_name_has_a_place_of_its_own_and_the_tls_one_is_the_first() {
    let dir = tempfile::tempdir().unwrap();
    let config = config(dir.path());
    let ca = TestCa::new();
    let names: Vec<String> = stores(&config).into_iter().map(|(name, _)| name).collect();
    assert_eq!(names, [NAME, ABLESET]);
    let tls = dir.path().join(TLS_DIR);
    for (name, folder) in [(NAME, tls.clone()), (ABLESET, tls.join(ABLESET))] {
        ca.keep(&config, name);
        assert!(folder.join("certificate.sealed").is_file(), "{name}");
    }
    assert!(stores(&Config::defaults(dir.path())).is_empty());
}

#[test]
fn the_token_is_kept_once_for_every_name_and_a_bad_one_not_at_all() {
    let dir = tempfile::tempdir().unwrap();
    let error = set_token(dir.path(), &b"not a token\n"[..]).unwrap_err();
    assert!(matches!(error, ProvisionError::Invalid(_)), "{error}");
    assert!(!dir.path().join(TLS_DIR).exists());
    let text = "z".repeat(40);
    set_token(dir.path(), format!("{text}\r\n").as_bytes()).unwrap();
    for (name, store) in stores(&config(dir.path())) {
        assert_eq!(store.token().unwrap().unwrap().secret(), text, "{name}");
    }
    let file = dir.path().join("a-file");
    std::fs::write(&file, "x").unwrap();
    let error = set_token(&file, text.as_bytes()).unwrap_err();
    assert!(matches!(error, ProvisionError::Io(_)), "{error}");
}

#[tokio::test]
async fn a_connection_gets_the_certificate_of_the_name_it_asks_for() {
    let dir = tempfile::tempdir().unwrap();
    let config = config(dir.path());
    let state = Arc::default();
    // Each of a CA of its own, so whoever connects sees whose it got.
    let (ours, ablesets) = (TestCa::new(), TestCa::new());
    ours.keep(&config, NAME);
    ablesets.keep(&config, ABLESET);
    let https = listener(&config, &state, crate::HEADER_READ);
    shown(&state, NAME).await;
    shown(&state, ABLESET).await;
    let at = https.addr();
    assert!(connect(at, NAME, &ours, true).await.is_ok());
    assert!(connect(at, ABLESET, &ablesets, true).await.is_ok());
    assert!(connect(at, ABLESET, &ours, true).await.is_err());
    // Whoever asks for no name gets the first one's.
    assert!(connect(at, NAME, &ours, false).await.is_ok());
    let now = crate::events::now_secs() as i64;
    assert!(state.serves(NAME, now) && state.serves(ABLESET, now));
    https.stop(Duration::from_millis(100));
    assert!(https.stopped(Duration::from_secs(5)).await);
}

#[tokio::test]
async fn a_name_without_a_certificate_gets_nobodys_and_holds_back_no_other() {
    let dir = tempfile::tempdir().unwrap();
    let config = config(dir.path());
    let state = Arc::default();
    let ours = TestCa::new();
    ours.keep(&config, NAME);
    let https = listener(&config, &state, crate::HEADER_READ);
    shown(&state, NAME).await;
    let at = https.addr();
    assert!(connect(at, NAME, &ours, true).await.is_ok());
    assert!(connect(at, ABLESET, &ours, true).await.is_err());
    let now = crate::events::now_secs() as i64;
    assert!(state.serves(NAME, now) && !state.serves(ABLESET, now));
    https.stop(Duration::from_millis(100));
    assert!(https.stopped(Duration::from_secs(5)).await);
}

#[tokio::test]
async fn the_stop_waits_for_an_open_connection_up_to_its_drain() {
    let dir = tempfile::tempdir().unwrap();
    let config = config(dir.path());
    let (state, ca) = (Arc::default(), TestCa::new());
    ca.keep(&config, NAME);
    // A request that is never answered holds the server in its drain.
    let came = Arc::new(AtomicBool::new(false));
    let asked = Arc::clone(&came);
    let page = get(|| async move {
        asked.store(true, Ordering::Relaxed);
        std::future::pending::<()>().await;
    });
    let app = Router::new().route("/", page);
    let https = Https::open(free(), &config, &state, app, crate::HEADER_READ).unwrap();
    shown(&state, NAME).await;
    let mut client = connect(https.addr(), NAME, &ca, true).await.unwrap();
    let request = format!("GET / HTTP/1.1\r\nHost: {NAME}\r\n\r\n");
    client.write_all(request.as_bytes()).await.unwrap();
    until("the request", || came.load(Ordering::Relaxed)).await;
    https.stop(Duration::from_millis(1500));
    assert!(
        !https.stopped(Duration::from_millis(100)).await,
        "still draining"
    );
    // The wait can be repeated: the server ends with its drain.
    assert!(https.stopped(Duration::from_secs(5)).await);
    assert!(https.stopped(Duration::from_millis(1)).await, "ended");
}

#[tokio::test]
async fn the_listener_bounds_a_request_head_itself() {
    // #90 follow-up 5: the listener applies the bound it was given.
    let dir = tempfile::tempdir().unwrap();
    let config = config(dir.path());
    let state = Arc::default();
    let ca = TestCa::new();
    ca.keep(&config, NAME);
    let bound = Duration::from_millis(300);
    let https = listener(&config, &state, bound);
    shown(&state, NAME).await;
    let page = connect(https.addr(), NAME, &ca, true).await.unwrap();
    crate::closes_half_a_head(page, bound).await;
    https.stop(Duration::from_millis(10));
    assert!(https.stopped(Duration::from_secs(5)).await);
}

/// What `/` says under `name` at `at`, and the address it was asked from;
/// none: nobody gets in there with a certificate of `ca`.
async fn page(at: SocketAddr, name: &str, ca: &TestCa) -> Option<(String, SocketAddr)> {
    let mut stream = connect(at, name, ca, true).await.ok()?;
    let from = stream.get_ref().0.local_addr().unwrap();
    let ask = format!("GET / HTTP/1.1\r\nhost: {name}\r\nconnection: close\r\n\r\n");
    stream.write_all(ask.as_bytes()).await.ok()?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.ok()?;
    let (_, body) = answer.split_once("\r\n\r\n")?;
    Some((body.to_string(), from))
}

/// [`page`], once somebody gets in.
async fn opens(at: SocketAddr, name: &str, ca: &TestCa) -> (String, SocketAddr) {
    for _ in 0..1000 {
        if let Some(page) = page(at, name, ca).await {
            return page;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("{name} does not open");
}

/// #392: master-mixer's page and the hub's are on one computer, and both
/// open at port 443.
#[tokio::test]
async fn another_programs_page_opens_at_the_same_port_and_either_may_end() {
    const MIXER: &str = "mixer.example.org";
    let at = free();
    let (here, there) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (config, state) = (config(here.path()), Arc::default());
    let (ours, theirs) = (TestCa::new(), TestCa::new());
    ours.keep(&config, NAME);
    let asked = |ConnectInfo(from): ConnectInfo<SocketAddr>| async move { from.to_string() };
    let hub = || {
        let app = Router::new().route("/", get(asked));
        Https::open(at, &config, &state, app, crate::HEADER_READ).unwrap()
    };
    let first = hub();
    opens(at, NAME, &ours).await;
    assert!(state.is_open());

    // The other program, as it is written there.
    let store = Store::new(there.path());
    theirs.keep_in(&store, MIXER);
    let site = wstack_https::Site {
        name: MIXER.into(),
        address: at,
        app: "a-mixer".into(),
        no_token: String::new(),
    };
    let web = Router::new().route("/", get(async || "the mixer"));
    let mixer = tokio::spawn(async move { wstack_https::serve(site, store, web, |_| {}).await });
    assert_eq!(opens(at, MIXER, &theirs).await.0, "the mixer");
    let (said, from) = opens(at, NAME, &ours).await;
    assert_eq!(said, from.to_string());
    // Neither shows the other's certificate.
    assert!(page(at, MIXER, &ours).await.is_none());

    // The hub ends, as for an update: the mixer has the port then.
    first.stop(Duration::from_millis(10));
    assert!(first.stopped(Duration::from_secs(5)).await);
    assert_eq!(opens(at, MIXER, &theirs).await.0, "the mixer");

    // The next hub gets its visitors from the mixer, with their own address.
    state.set_port(Some("not yet".into()));
    let second = hub();
    let (said, from) = opens(at, NAME, &ours).await;
    assert_eq!(said, from.to_string());
    assert!(state.is_open());
    assert_eq!(opens(at, MIXER, &theirs).await.0, "the mixer");

    // And the mixer ends: the hub has the port again.
    mixer.abort();
    until("the mixer's end", || mixer.is_finished()).await;
    opens(at, NAME, &ours).await;
    assert!(page(at, MIXER, &theirs).await.is_none());
    second.stop(Duration::from_millis(10));
    assert!(second.stopped(Duration::from_secs(5)).await);
}
