use super::*;
use crate::test_certs::{TestCa, connect, shown};

const NAME: &str = "foh.example.org";
const ABLESET: &str = "ableset.example.org";

/// A hub's configuration with a name of each kind.
fn config(dir: &Path) -> Config {
    let text = format!("[tls]\nname = \"{NAME}\"\n[ableset]\nname = \"{ABLESET}\"\n");
    Config::parse(&text, dir).unwrap()
}

/// A listener of `config`'s names on a port of its own.
fn listener(config: &Config, state: &Arc<RemoteState>, header_read: Duration) -> Https {
    let socket = Https::listen("127.0.0.1:0".parse().unwrap()).unwrap();
    let certificates = certificates(config, state);
    Https::serve(socket, Router::new(), certificates, header_read).unwrap()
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
    let https = listener(&config(dir.path()), &Arc::default(), crate::HEADER_READ);
    // A client that connects and never finishes its handshake holds the
    // server in its drain (once the server has accepted it).
    let _client = tokio::net::TcpStream::connect(https.addr()).await.unwrap();
    for _ in 0..500 {
        if https.handle.connection_count() > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(https.handle.connection_count(), 1);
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
