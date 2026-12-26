//! The following against a dcontroller of the test's own.

use axum::Router;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use axum::routing::get;

use super::super::{Ask, SMIXER_PORT, run};
use super::*;
use crate::config::CONFIG_FILE;

/// What the made-up dcontroller answers: a body, a status alone, or never.
#[derive(Clone)]
enum Says {
    Body(String),
    Status(u16),
    Nothing,
}

type Desk = Arc<Mutex<Says>>;

fn last(name: &str) -> Says {
    Says::Body(json!({"name": name, "at": 1, "gone": false, "differs": []}).to_string())
}

async fn answer(State(desk): State<Desk>) -> Response {
    let says = desk.lock().unwrap().clone();
    match says {
        Says::Body(body) => body.into_response(),
        Says::Status(code) => StatusCode::from_u16(code).unwrap().into_response(),
        Says::Nothing => std::future::pending().await,
    }
}

async fn desk(says: Says) -> (Desk, String) {
    let desk = Arc::new(Mutex::new(says));
    let app = Router::new()
        .route("/api/scenes/last", get(answer))
        .with_state(Arc::clone(&desk));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (desk, format!("http://{addr}/api/scenes/last"))
}

fn data() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let toml = "[[instances]]\nname = \"mbc\"\nport = 39103\n";
    std::fs::write(dir.path().join(CONFIG_FILE), toml).unwrap();
    dir
}

fn follows(dir: &Path, url: &str) {
    run(dir, Ask::Follow(Some(url.to_string()))).unwrap();
}

fn is_on(dir: &Path) -> bool {
    DocStore::<Switch>::open(dir).doc().on
}

fn http() -> HttpClient {
    HttpClient::new()
        .unwrap()
        .with_timeout(Duration::from_millis(300))
}

#[test]
fn two_scenes_name_a_mixer_and_no_other_one() {
    assert_eq!(wanted("stream mix smixer"), Some(true));
    assert_eq!(wanted("stream mix mbc"), Some(false));
    for other in ["", "before smixer play", "Stream mix smixer", "stream mix"] {
        assert_eq!(wanted(other), None, "{other:?}");
    }
    assert_eq!(
        (EVERY, LIMIT),
        (Duration::from_secs(1), Duration::from_secs(2))
    );
}

#[tokio::test]
async fn a_look_puts_the_switch_where_the_stream_comes_from() {
    let dir = data();
    let (says, url) = desk(last("stream mix smixer")).await;
    follows(dir.path(), &url);
    let look = async || look(dir.path(), &http(), &url).await;
    let scene = |name: &str, moved| Ok((name.to_string(), moved));
    assert_eq!(look().await, scene("stream mix smixer", true));
    assert!(is_on(dir.path()));
    assert_eq!(look().await, scene("stream mix smixer", false));
    // Another scene says nothing of the stream.
    *says.lock().unwrap() = last("before smixer play");
    assert_eq!(look().await, scene("before smixer play", false));
    assert!(is_on(dir.path()));
    *says.lock().unwrap() = last("stream mix mbc");
    assert_eq!(look().await, scene("stream mix mbc", true));
    assert!(!is_on(dir.path()));
    assert_eq!(followed(dir.path()).as_deref(), Some(url.as_str()));
}

#[tokio::test]
async fn an_answer_that_names_no_scene_moves_nothing() {
    let dir = data();
    let (says, url) = desk(last("stream mix smixer")).await;
    follows(dir.path(), &url);
    look(dir.path(), &http(), &url).await.unwrap();
    for (bad, why) in [
        (Says::Status(503), "answers 503".to_string()),
        (Says::Body("{}".into()), "not the expected JSON".into()),
        (
            Says::Body(r#"{"name":null}"#.into()),
            "expected JSON".into(),
        ),
        (Says::Nothing, "no answer within 300 ms".into()),
    ] {
        *says.lock().unwrap() = bad;
        let error = look(dir.path(), &http(), &url).await.unwrap_err();
        assert!(error.starts_with(&url) && error.contains(&why), "{error}");
        assert!(is_on(dir.path()));
    }
}

#[test]
fn a_command_during_a_look_is_not_undone() {
    let dir = data();
    follows(dir.path(), "http://127.0.0.1:1/a");
    assert!(turn(dir.path(), "http://127.0.0.1:1/a", SMIXER_SCENE).unwrap());
    follows(dir.path(), "http://127.0.0.1:1/b");
    assert!(!turn(dir.path(), "http://127.0.0.1:1/a", LIVE_SCENE).unwrap());
    run(dir.path(), Ask::Follow(None)).unwrap();
    assert!(!turn(dir.path(), "http://127.0.0.1:1/b", LIVE_SCENE).unwrap());
    assert!(is_on(dir.path()));
}

#[test]
fn a_loss_is_told_once_after_three_looks_and_so_is_its_end() {
    let mut looks = Looks::default();
    assert_eq!(looks.looked("a", Ok("s")), None);
    assert_eq!(looks.looked("a", Err("x")), None);
    assert_eq!(looks.looked("a", Err("x")), None);
    assert_eq!(looks.looked("a", Ok("s")), None, "nobody's news");
    let lost: Vec<_> = (0..5).map(|_| looks.looked("a", Err("y"))).collect();
    let told = Some(Note::Lost("y".to_string()));
    assert_eq!(lost, [None, None, told, None, None]);
    assert_eq!(looks.scene.as_deref(), Some("s"), "the last one known");
    assert_eq!(looks.error.as_deref(), Some("y"));
    assert_eq!(looks.looked("a", Ok("t")), Some(Note::Back(5)));
    assert_eq!((looks.error.as_deref(), looks.failures), (None, 0));
    // Another address starts over.
    for _ in 0..4 {
        looks.looked("a", Err("y"));
    }
    assert_eq!(looks.looked("b", Err("z")), None);
    assert_eq!((looks.failures, looks.scene.as_deref()), (1, None));
}

/// Until `is` holds of the status; a bounded wait on the real clock.
async fn until(follow: &Follow, is: impl Fn(Option<FollowStatus>) -> bool) {
    for _ in 0..500 {
        if is(follow.status()) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("{:?}", follow.status());
}

#[tokio::test]
async fn the_hub_follows_while_its_file_names_an_address() {
    let dir = data();
    let (says, url) = desk(last("stream mix smixer")).await;
    let follow = Follow::default();
    let events = EventLog::start(dir.path().join("logs")).unwrap();
    let task = tokio::spawn(watch(
        dir.path().to_path_buf(),
        http(),
        follow.clone(),
        events,
        Duration::from_millis(20),
    ));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(follow.status(), None, "it names none yet");
    follows(dir.path(), &url);
    let good = |scene: &'static str| {
        let url = url.clone();
        move |s: Option<FollowStatus>| {
            s.is_some_and(|s| {
                s.url == url && s.scene.as_deref() == Some(scene) && s.error.is_none()
            })
        }
    };
    until(&follow, good(SMIXER_SCENE)).await;
    assert!(is_on(dir.path()));
    *says.lock().unwrap() = Says::Status(500);
    until(&follow, |s| s.is_some_and(|s| s.error.is_some())).await;
    assert!(is_on(dir.path()), "no answer: it stays");
    *says.lock().unwrap() = last(LIVE_SCENE);
    until(&follow, good(LIVE_SCENE)).await;
    assert!(!is_on(dir.path()));
    run(dir.path(), Ask::Follow(None)).unwrap();
    until(&follow, |s| s.is_none()).await;
    *says.lock().unwrap() = last(SMIXER_SCENE);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!is_on(dir.path()));
    task.abort();
}

#[test]
fn a_hand_switch_waits_until_the_hub_follows_no_more() {
    let dir = data();
    let url = "https://desk.example.org/last";
    let said = run(dir.path(), Ask::Follow(Some(url.into()))).unwrap();
    assert_eq!(said, format!("mbc is Live, port 39103, follows {url}"));
    assert_eq!(run(dir.path(), Ask::Show).unwrap(), said);
    for hand in [Ask::On(SMIXER_PORT), Ask::Off] {
        let error = run(dir.path(), hand).unwrap_err().to_string();
        assert!(error.contains("`smixer follow off` first"), "{error}");
    }
    let error = run(dir.path(), Ask::Follow(Some("http://10.0.0.9/x".into())));
    let error = error.unwrap_err().to_string();
    assert!(error.contains("https, or http to this PC"), "{error}");
    assert_eq!(run(dir.path(), Ask::Show).unwrap(), said, "nothing written");
    // The mixer stays as it was when the hub stops following.
    assert!(turn(dir.path(), url, SMIXER_SCENE).unwrap());
    let said = run(dir.path(), Ask::Follow(None)).unwrap();
    assert_eq!(said, "mbc is smixer, port 39121");
    assert_eq!(
        run(dir.path(), Ask::Off).unwrap(),
        "mbc is Live, port 39103"
    );
}

#[test]
fn the_records_of_the_following() {
    assert_eq!(moved_fields("s"), json!({"what": "moved", "scene": "s"}));
    let lost = note_fields(&Note::Lost("why".into()));
    assert_eq!(lost, json!({"what": "lost", "error": "why"}));
    let back = note_fields(&Note::Back(4));
    assert_eq!(back, json!({"what": "back", "failed": 4}));
}
