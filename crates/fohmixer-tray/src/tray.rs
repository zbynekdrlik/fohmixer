//! The Windows glue: the logger, the icon beside the clock by the shared part
//! (`wstack-tray`, #323) and the app window's Windows calls (#280). It carries
//! out the decisions of [`crate::args`], [`crate::links`], [`crate::view`] and
//! [`crate::front`] and decides nothing itself. Nothing here ends a process:
//! Quit and `--exit` end this tray only.

use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::process::{ExitCode, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, SW_MINIMIZE,
    SW_RESTORE, SetForegroundWindow, ShowWindow,
};
use windows::core::{BOOL, PWSTR};
use wstack_tray::{Ended, Line, Picture, Shown, Tray, ask, copy, open};

use crate::args::{self, Command};
use crate::front::{self, Step, Watch};
use crate::links::{Follow, Links};
use crate::view::{self, Do, HubState, Item, OpenStep, Told};

/// This tray's version (the workspace's).
const TRAY_VERSION: &str = fohmixer_proto::VERSION;

/// By this name a session has one tray, and `--exit` finds it: it stays the
/// same from version to version.
const NAME: &str = "fohmixer-tray";

/// What the log has when `RUST_LOG` says nothing.
const FILTERS: [&str; 2] = ["fohmixer_tray=debug", "wstack_tray=info"];

/// Runs the tray until the menu's Quit or a second start with `--exit`; with
/// `--exit` itself, ends the running tray of this session.
pub fn run() -> ExitCode {
    let command = match args::parse(std::env::args().skip(1)) {
        Ok(command) => command,
        Err(e) => {
            eprintln!("fohmixer-tray: {e} (usage: fohmixer-tray [--data <folder>] | --exit)");
            return ExitCode::from(2);
        }
    };
    let log_dir = crate::logs::log_dir(dirs::data_local_dir());
    let _flush = init_logging(&log_dir);
    std::panic::set_hook(Box::new(|info| {
        tracing::error!("PANIC: {info}");
    }));
    tracing::info!(
        version = %fohmixer_proto::full_version(),
        git_hash = fohmixer_proto::git_hash(),
        command = ?command,
        log_dir = %log_dir.display(),
        "fohmixer tray starting"
    );
    match command {
        Command::Run { data_dir } => show(args::data_dir(
            data_dir,
            std::env::var_os("FOHMIXER_DATA"),
            std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
        )),
        Command::Exit => end(),
    }
}

/// The file logger: `<log_dir>\fohmixer-tray.log.<date>`, daily, no colour
/// codes; `RUST_LOG` adds filters to [`FILTERS`]. The guard flushes it when
/// dropped.
fn init_logging(log_dir: &Path) -> tracing_appender::non_blocking::WorkerGuard {
    use tracing_subscriber::layer::SubscriberExt;
    use tracing_subscriber::util::SubscriberInitExt;

    if let Err(e) = std::fs::create_dir_all(log_dir) {
        eprintln!("fohmixer-tray: cannot create {}: {e}", log_dir.display());
    }
    let appender = tracing_appender::rolling::daily(log_dir, crate::logs::LOG_FILE);
    let (writer, guard) = tracing_appender::non_blocking(appender);
    let filter = FILTERS.iter().fold(
        tracing_subscriber::EnvFilter::from_default_env(),
        |filter, directive| filter.add_directive(directive.parse().expect("a valid directive")),
    );
    tracing_subscriber::registry()
        .with(filter)
        .with(
            tracing_subscriber::fmt::layer()
                .with_writer(writer)
                .with_ansi(false),
        )
        .init();
    guard
}

/// `--exit`: ends the tray of this session and waits until its icon is gone.
fn end() -> ExitCode {
    match wstack_tray::end(NAME) {
        Ok(true) => tracing::info!("--exit: the running tray ended its icon"),
        Ok(false) => tracing::info!("--exit: no tray was running; nothing to end"),
        Err(e) => {
            tracing::error!(error = %e, "--exit: the running tray did not end");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

/// Shows the icon with the state of the hub whose data folder this is, until
/// somebody ends it.
fn show(data_dir: PathBuf) -> ExitCode {
    let mut hub = Hub::new(data_dir);
    let links = Arc::clone(&hub.links);
    let mut started = None;
    let ended = Tray::new(NAME, hub.shown()).click(Do::Open).run(
        move || hub.look(),
        move |what| {
            let links = lock(&links).clone();
            does(what, &links, &mut started)
        },
    );
    match ended {
        Ok(Ended::ByHand) => {}
        Ok(Ended::ByProgram) => {
            tracing::info!("another program asks this tray to exit (--exit, or a polite close)");
        }
        Ok(Ended::ThereIsOne) => {
            tracing::info!("a second start ignored: this session's tray runs already");
            return ExitCode::SUCCESS;
        }
        Err(e) => {
            tracing::error!(error = %e, "the tray exits: there can be no icon");
            return ExitCode::FAILURE;
        }
    }
    tracing::info!("the tray exits");
    ExitCode::SUCCESS
}

/// The hub as the tray knows it.
struct Hub {
    follow: Follow,
    /// Those of `follow`, for what a click opens.
    links: Arc<Mutex<Links>>,
    state: HubState,
    told: Told,
    /// The icon is there, and so is the watch of the app window.
    is_shown: bool,
}

impl Hub {
    /// With its links, and not asked yet.
    fn new(data_dir: PathBuf) -> Self {
        tracing::info!(data_dir = %data_dir.display(), "the hub's data folder");
        let mut hub = Self {
            follow: Follow::new(data_dir),
            links: Arc::new(Mutex::new(Links::defaults())),
            state: HubState::Unknown,
            told: Told::default(),
            is_shown: false,
        };
        hub.read_links();
        hub
    }

    /// Reads the hub's config again (one log line per change).
    fn read_links(&mut self) {
        match self.follow.read() {
            None => return,
            Some(Ok(links)) => tracing::info!(
                open = %links.open,
                version_url = %links.version,
                public = ?links.public,
                app = ?links.app,
                mbc_only = links.mbc_only,
                "the hub's links"
            ),
            Some(Err(e)) => tracing::error!(
                error = %e,
                "the hub's config did not load: the links stay as they were"
            ),
        }
        *lock(&self.links) = self.follow.links();
    }

    /// How the hub is now: its links and its answer (one log line per change).
    /// It is asked for the first time once this tray has the icon.
    fn look(&mut self) -> Shown<Do> {
        self.read_links();
        let links = self.follow.links();
        if !self.is_shown {
            self.is_shown = true;
            if let Some(command) = links.app {
                spawn_front(command);
            }
        }
        let state = match ask(&links.version) {
            Ok(info) => HubState::Up(info),
            Err(e) => HubState::Down(e.to_string()),
        };
        if self.told.is_news(&state) {
            log_state(&state);
        }
        self.state = state;
        self.shown()
    }

    fn shown(&self) -> Shown<Do> {
        let line = |item| match item {
            Item::Text(text) => Line::Text(text),
            Item::Gap => Line::Gap,
            Item::Does(text, what) => Line::Does(text, what),
        };
        let menu = view::menu(&self.state, &self.follow.links());
        Shown {
            picture: Picture::draw(view::SIDE, view::pixel),
            over: view::over(&self.state, TRAY_VERSION),
            menu: menu.into_iter().map(line).collect(),
        }
    }
}

fn lock(links: &Mutex<Links>) -> MutexGuard<'_, Links> {
    links.lock().unwrap_or_else(PoisonError::into_inner)
}

fn log_state(state: &HubState) {
    match state {
        HubState::Unknown => {}
        HubState::Up(info) => tracing::info!(
            version = %info.version,
            git_hash = %info.git_hash,
            branch = %info.branch,
            "the hub answers"
        ),
        HubState::Down(why) => tracing::warn!(%why, "the hub does not answer"),
    }
}

/// Does what somebody chose. `started` is when the tray last started the app
/// window.
fn does(what: Do, links: &Links, started: &mut Option<Instant>) -> ControlFlow<()> {
    match what {
        Do::Open => open_app(links, started),
        Do::Manual => open(&links.manual),
        Do::Copy(url) => copy(&url),
        Do::End => {
            tracing::info!("Quit chosen in the tray menu: the hub keeps running");
            return ControlFlow::Break(());
        }
    }
    ControlFlow::Continue(())
}

/// The Open line and the left click (#280): with `[tray] app`, the app window
/// brought to the front when it is open, else the command started (once per
/// [`view::START_GAP_MS`] while its window does not show); without it, the
/// hub's local URL in the default browser.
fn open_app(links: &Links, started: &mut Option<Instant>) {
    let Some(command) = &links.app else {
        open(&links.open);
        return;
    };
    let label = view::open_label(links.mbc_only);
    let window = app_window(&command[0], view::app_page(command));
    let since = started.map(|t| u64::try_from(t.elapsed().as_millis()).unwrap_or(u64::MAX));
    match (view::open_step(window.is_some(), since), window) {
        (OpenStep::Focus, Some(window)) => {
            focus(window, label);
        }
        (OpenStep::Wait, _) => tracing::info!(
            since_start_ms = since,
            "{label}: the app window started moments ago does not show yet; nothing started again"
        ),
        _ => {
            // Only a start that ran holds the next ones back (a wrong
            // program says its error at every click).
            if start(command, label) {
                *started = Some(Instant::now());
            }
        }
    }
}

/// The first visible top-level window that is the app window
/// ([`view::is_app_window`]: the page's title, or the one an app window of
/// `page` shows without it, in a process of `program`).
fn app_window(program: &str, page: Option<&str>) -> Option<HWND> {
    let is_it =
        |&window: &HWND| view::is_app_window(&title_of(window), &image_of(window), program, page);
    visible_windows()?.into_iter().find(is_it)
}

/// The visible top-level windows; none when they cannot be listed.
fn visible_windows() -> Option<Vec<HWND>> {
    let mut list: Vec<HWND> = Vec::new();
    // SAFETY: `collect` writes only into `list`, which outlives the call.
    if let Err(e) =
        unsafe { EnumWindows(Some(collect), LPARAM(&mut list as *mut Vec<HWND> as isize)) }
    {
        tracing::warn!(error = %e, "EnumWindows failed: no window seen");
        return None;
    }
    // SAFETY: a plain query of a handle EnumWindows gave.
    list.retain(|&window| unsafe { IsWindowVisible(window) }.as_bool());
    Some(list)
}

/// Keeps the app window in front at logon (#280, [`front::Watch`]): a
/// thread that looks at the windows each second and, once the MBC Live's set
/// has loaded and settled, brings the app window forward; when Windows
/// refuses (no recent input in this process), it minimizes the loaded Live
/// window instead, so the app window under it shows.
fn spawn_front(command: Vec<String>) {
    let spawned = thread::Builder::new()
        .name("app-front".into())
        .spawn(move || {
            let started = Instant::now();
            let mut watch = Watch::default();
            loop {
                let elapsed = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
                // A failed listing is no look: it must not read as "Live not
                // loaded" (a tray restarted under a running Live would then
                // take the foreground).
                let Some(windows) = visible_windows() else {
                    thread::sleep(Duration::from_millis(front::EVERY_MS));
                    continue;
                };
                let lives: Vec<HWND> = windows
                    .into_iter()
                    .filter(|&w| front::is_loaded_live(&title_of(w), &image_of(w)))
                    .collect();
                match watch.step(elapsed, !lives.is_empty()) {
                    Step::Keep => thread::sleep(Duration::from_millis(front::EVERY_MS)),
                    Step::Stop => {
                        tracing::info!(
                            elapsed_ms = elapsed,
                            "front: the logon watch ends; the windows left as they are"
                        );
                        return;
                    }
                    Step::Front => {
                        bring_front(&command, &lives);
                        return;
                    }
                }
            }
        });
    if let Err(e) = spawned {
        tracing::error!(error = %e, "front: the logon watch could not start");
    }
}

/// The app window forward after Live's load; Live's windows minimized when
/// Windows refuses the foreground.
fn bring_front(command: &[String], lives: &[HWND]) {
    let Some(window) = app_window(&command[0], view::app_page(command)) else {
        tracing::warn!("front: Live's set loaded, but no app window is open; nothing done");
        return;
    };
    if focus(window, "front") {
        return;
    }
    let mut minimized = 0;
    for &live in lives {
        // SAFETY: plain calls on a window handle (a closed one only fails).
        // ShowWindow's result is the earlier visibility, so the outcome is
        // read back with IsIconic.
        let _ = unsafe { ShowWindow(live, SW_MINIMIZE) };
        if unsafe { IsIconic(live) }.as_bool() {
            minimized += 1;
        }
    }
    if minimized == lives.len() {
        tracing::info!(
            lives = lives.len(),
            "front: Live minimized so the app window shows"
        );
    } else {
        tracing::warn!(
            lives = lives.len(),
            minimized,
            "front: Windows did not minimize every Live window"
        );
    }
}

/// EnumWindows' callback (the hub's `plugwin/win.rs` `collect`, mirrored).
unsafe extern "system" fn collect(window: HWND, data: LPARAM) -> BOOL {
    // SAFETY: `data` is the `Vec<HWND>` `visible_windows` lent for the call.
    let list = unsafe { &mut *(data.0 as *mut Vec<HWND>) };
    list.push(window);
    BOOL(1)
}

fn title_of(window: HWND) -> String {
    let mut text = [0_u16; 256];
    // SAFETY: the buffer is ours; the call writes at most its length.
    let length = unsafe { GetWindowTextW(window, &mut text) };
    String::from_utf16_lossy(&text[..usize::try_from(length).unwrap_or(0)])
}

/// The full path of the window's process image, `""` when it cannot be read
/// (which matches no program).
fn image_of(window: HWND) -> String {
    let mut pid = 0_u32;
    // SAFETY: `pid` outlives the call.
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    // SAFETY: a query-only handle, closed below.
    let Ok(process) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) })
    else {
        return String::new();
    };
    let mut path = [0_u16; 1024];
    let mut size = u32::try_from(path.len()).unwrap_or(0);
    // SAFETY: the buffer and its size are ours; the call writes at most `size`.
    let read = unsafe {
        QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut size,
        )
    };
    // SAFETY: the handle OpenProcess gave, closed once.
    let _ = unsafe { CloseHandle(process) };
    match read {
        Ok(()) => String::from_utf16_lossy(&path[..usize::try_from(size).unwrap_or(0)]),
        Err(_) => String::new(),
    }
}

/// The app window to the front, restored first when minimized (a maximized
/// window keeps its size); whether Windows brought it forward.
fn focus(window: HWND, label: &str) -> bool {
    // SAFETY: a plain query of a window handle (a closed one reads false).
    let minimized = unsafe { IsIconic(window) }.as_bool();
    if minimized {
        // SAFETY: a plain call on a window handle (a closed one only fails).
        let _ = unsafe { ShowWindow(window, SW_RESTORE) };
    }
    // SAFETY: as above. The tray takes the foreground right of the click or
    // the menu choice the user just made.
    let front = unsafe { SetForegroundWindow(window) }.as_bool();
    if front {
        tracing::info!(
            minimized,
            "{label}: the open app window brought to the front"
        );
    } else {
        tracing::warn!(
            minimized,
            "{label}: the app window is open, Windows did not bring it to the front"
        );
    }
    front
}

/// Starts the app command (no shell; the program, then its arguments);
/// whether it started.
fn start(command: &[String], label: &str) -> bool {
    let spawned = std::process::Command::new(&command[0])
        .args(&command[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    match spawned {
        Ok(child) => {
            tracing::info!(
                ?command,
                pid = child.id(),
                "{label}: no app window open, the app started"
            );
            true
        }
        Err(e) => {
            tracing::error!(?command, error = %e, "{label}: the app did not start");
            false
        }
    }
}
