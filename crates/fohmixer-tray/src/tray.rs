//! The Windows glue: the logger and the icon beside the clock by the shared
//! part (`wstack-tray`, #323). It carries out the decisions of
//! [`crate::args`], [`crate::links`] and [`crate::view`] and decides nothing
//! itself. Nothing here ends a process: Quit and `--exit` end this tray only.

use std::ops::ControlFlow;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use wstack_tray::{Ended, Line, Picture, Shown, Tray, ask, copy, open};

use crate::args::{self, Command};
use crate::links::{Follow, Links};
use crate::view::{self, Do, HubState, Item, Told};

/// This tray's version (the workspace's).
const TRAY_VERSION: &str = fohmixer_proto::VERSION;

/// By this name a session has one tray, and `--exit` finds it: it stays the
/// same from version to version.
const NAME: &str = "fohmixer-tray";

/// What the log has when `RUST_LOG` says nothing.
const FILTER: &str = "fohmixer_tray=debug,wstack_tray=info,wstack_log=info";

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
    let version = fohmixer_proto::full_version();
    let begin = |folder| wstack_log::start(NAME, &version, folder, FILTER);
    // A tray that cannot write there runs all the same.
    let _log = begin(Some(log_dir.as_path())).or_else(|_| begin(None));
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
    let ended = Tray::new(NAME, hub.shown()).click(Do::Open).run(
        move || hub.look(),
        move |what| {
            let links = lock(&links).clone();
            does(what, &links)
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
            tracing::error!(error = %e, "the tray exits by an error");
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
        let state = match ask(&self.follow.links().version) {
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

/// Does what somebody chose.
fn does(what: Do, links: &Links) -> ControlFlow<()> {
    match what {
        Do::Open => open(&links.open),
        Do::Copy(url) => copy(&url),
        Do::End => {
            tracing::info!("Quit chosen in the tray menu: the hub keeps running");
            return ControlFlow::Break(());
        }
    }
    ControlFlow::Continue(())
}
