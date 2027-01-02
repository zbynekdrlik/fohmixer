//! `fohmixer-hub`: the hub (the Ableton PC, CI E2E).
//!
//!   fohmixer-hub                        serve on 0.0.0.0:$PORT (default: the config's, 8480)
//!   fohmixer-hub pin set-engineer       read a PIN from stdin, store its hash as the engineer PIN
//!   fohmixer-hub cloudflare set-token   read a Cloudflare API token from stdin, store it sealed
//!                                       (its records at Cloudflare prove the names, #17)
//!   fohmixer-hub automation set-token   read the automation token of POST /api/scene (#207)
//!                                       from stdin, store it sealed (#184): exit 0, 2 for a bad one
//!   fohmixer-hub happening set-token    the same for the read-only token of GET
//!                                       /api/happening only (#334), a file of its own
//!   fohmixer-hub mixer set-key <instance>
//!                                       the same for the key that the mixer in this instance's
//!                                       place takes (#379)
//!   fohmixer-hub config check <file>    check <file> as the hub's config (the installer, before
//!                                       it stops the hub): exit 0, or 2 with why
//!   fohmixer-hub layout check <layout> <config>
//!                                       check <layout> as the layout the hub configured by <config>
//!                                       would serve (the installer, #21): exit 0, or 2 with why
//!   fohmixer-hub markers plan <layout>  print, per strip's track of <layout> bound by name, the
//!                                       Tuner marker the migration gives it (#68; track names:
//!                                       the output stays on the PC); exit 1 with each problem
//!                                       that stops the migration on stderr
//!   fohmixer-hub markers frame <layout> <out>
//!                                       write <layout> converted to tags groups to <out>, a new
//!                                       file: exit 0, or 2 with why
//!   fohmixer-hub eq-probe --pid <pid> [--frames <n>] [--capture wgc|wgc-display|blt] [--capture-only]
//!                         [--size <w>x<h>] [--min-probe]
//!                         [--band <x,y>] [--to <x,y>] [--inert <x,y>] [--out <folder>]
//!                         [--close] [--sim]
//!                                       drive the plug-in window backend against a window of
//!                                       process <pid> (#71: Carla's bridge with Pro-Q 4, never
//!                                       Live): Pro-Q's minimum size, a resize, capture, a band
//!                                       made and dragged, its text field opened, the editor's
//!                                       own size back, the close guard, the release; one
//!                                       name=value line per finding; exit 0, 1 when a step
//!                                       failed, 2 for bad arguments (`plugwin::probe`)
//!
//! `pin` and `cloudflare` run as the hub's user: what they store is sealed
//! (DPAPI) for that account.
//! The data folder is `$FOHMIXER_DATA` (default: the working folder): the
//! config `fohmixer-hub.toml`, `secrets/`, the layout, its backups and
//! `hub-state.json`. The log is `logs/fohmixer-hub.<day>.log` in it (#380;
//! the day is that of UTC, 30 are kept): `RUST_LOG` when set (e.g.
//! `fohmixer_hub=debug`), else `fohmixer_hub::DEFAULT_LOG_FILTER`. SIGTERM or
//! SIGINT (Windows: Ctrl-Break or Ctrl-C) stop it gracefully: open requests get up to 5 s, then it exits 0. Nothing is
//! force-killed (spec I7).
//!
//! An instance with a port and a mixer changes between the two while the
//! program runs (#390): the serving ends as at a stop and begins again in
//! the same process, on the same port, with the other one in that place.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use anyhow::Context as _;
use fohmixer_hub::automation::{mixer_key, names_a_key};
use fohmixer_hub::config::Config;
use fohmixer_hub::config::standing::{Settings, Standing, Stands};
use fohmixer_hub::http_client::HttpClient;
use fohmixer_hub::mixer::follow;
use fohmixer_hub::provision::{self, ProvisionError};
use tokio::sync::{oneshot, watch};

const USAGE: &str = "usage: fohmixer-hub [pin set-engineer | cloudflare set-token | automation set-token | happening set-token | mixer set-key <instance> | trim-day <day> <from> <to> | config check <file> | layout check <layout> <config> | markers plan <layout> | markers frame <layout> <out> | eq-probe --pid <pid> ...]   (the PIN or the token is read from stdin)";

fn data_dir() -> PathBuf {
    PathBuf::from(std::env::var("FOHMIXER_DATA").unwrap_or_else(|_| ".".to_string()))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        [] => match run() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                // stderr too: who starts it by hand does not look in the log.
                eprintln!("fohmixer-hub: {e:#}");
                ExitCode::FAILURE
            }
        },
        ["pin", "set-engineer"] => pin_command(),
        ["cloudflare", "set-token"] => token_command(),
        ["automation", "set-token"] => automation_command(&fohmixer_hub::automation::AUTOMATION),
        ["happening", "set-token"] => automation_command(&fohmixer_hub::automation::HAPPENING),
        ["mixer", "set-key", instance] if names_a_key(instance) => {
            automation_command(&mixer_key(instance))
        }
        ["trim-day", rest @ ..] => trim_day_command(rest),
        ["config", "check", file] => config_command(file),
        ["layout", "check", layout, config] => layout_command(layout, config),
        ["markers", "plan", layout] => plan_command(layout),
        ["markers", "frame", layout, out] => frame_command(layout, out),
        ["eq-probe", rest @ ..] => probe_command(rest),
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

/// `pin set-engineer`: exit 0 when stored, 2 for a bad PIN, 1 on an error.
fn pin_command() -> ExitCode {
    let stdin = std::io::stdin();
    match provision::run(&data_dir(), stdin.lock()) {
        Ok(()) => {
            eprintln!("fohmixer-hub: stored the engineer PIN hash");
            ExitCode::SUCCESS
        }
        Err(e @ ProvisionError::Invalid(_)) => {
            eprintln!("fohmixer-hub: {e}");
            ExitCode::from(2)
        }
        Err(e) => {
            eprintln!("fohmixer-hub: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `cloudflare set-token`: exit 0 when stored, 2 for a bad token, 1 on an
/// error. The token is never printed.
fn token_command() -> ExitCode {
    let stdin = std::io::stdin();
    match fohmixer_hub::https::set_token(&data_dir(), stdin.lock()) {
        Ok(()) => {
            eprintln!("fohmixer-hub: stored the Cloudflare API token (sealed)");
            ExitCode::SUCCESS
        }
        Err(e @ ProvisionError::Invalid(_)) => {
            eprintln!("fohmixer-hub: {e}");
            ExitCode::from(2)
        }
        Err(e) => {
            eprintln!("fohmixer-hub: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `trim-day <day> <from> <to>` (#319): a past day's kept input levels
/// built from its second-by-second readings. Exit 0 with a line per mic on
/// stdout, 2 for bad words, 1 when nothing was written.
fn trim_day_command(words: &[&str]) -> ExitCode {
    let ask = match fohmixer_hub::trims::day::ask(words) {
        Ok(ask) => ask,
        Err(why) => {
            eprintln!("fohmixer-hub: {why}");
            return ExitCode::from(2);
        }
    };
    match fohmixer_hub::trims::day::run(&data_dir(), &ask) {
        Ok(lines) => {
            println!("{lines}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("fohmixer-hub: {e:#}");
            ExitCode::FAILURE
        }
    }
}

/// `automation set-token` (#207), `happening set-token` (#334) and
/// `mixer set-key` (#379): exit 0 when stored, 2 for a bad token, 1 on an
/// error. The token is never printed; the hub reads it at its start.
fn automation_command(kind: &fohmixer_hub::automation::Kind) -> ExitCode {
    let stdin = std::io::stdin();
    match fohmixer_hub::automation::run(kind, &data_dir(), stdin.lock()) {
        Ok(()) => {
            eprintln!(
                "fohmixer-hub: stored {} (sealed); restart the hub to take it",
                kind.what
            );
            ExitCode::SUCCESS
        }
        Err(e @ ProvisionError::Invalid(_)) => {
            eprintln!("fohmixer-hub: {e}");
            ExitCode::from(2)
        }
        Err(e) => {
            eprintln!("fohmixer-hub: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `config check <file>`: exit 0 when the hub would start with `file` as its
/// config, 2 (and why on stderr) when it would refuse it.
fn config_command(file: &str) -> ExitCode {
    match Config::check_file(std::path::Path::new(file)) {
        Ok(()) => {
            eprintln!("fohmixer-hub: config {file}: OK");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("fohmixer-hub: {e:#}");
            ExitCode::from(2)
        }
    }
}

/// `layout check <layout> <config>`: exit 0 when the hub configured by
/// `config` would serve `layout`, 2 (and why on stderr) when it would not.
fn layout_command(layout: &str, config: &str) -> ExitCode {
    let (layout_path, config_path) = (std::path::Path::new(layout), std::path::Path::new(config));
    match fohmixer_hub::layout::check_files(layout_path, config_path) {
        Ok(()) => {
            eprintln!("fohmixer-hub: layout {layout}: OK");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("fohmixer-hub: {e:#}");
            ExitCode::from(2)
        }
    }
}

/// `markers plan <layout>`: the planned markers on stdout, a line each, and
/// what stops the migration on stderr; exit 0, 1 when something stops it,
/// or 2 (and why on stderr) for a layout that cannot be read.
fn plan_command(layout: &str) -> ExitCode {
    match fohmixer_hub::layout::plan_lines(std::path::Path::new(layout)) {
        Ok((lines, problems)) => {
            for line in &lines {
                println!("{line}");
            }
            eprintln!("fohmixer-hub: {} tracks planned", lines.len());
            for problem in &problems {
                eprintln!("fohmixer-hub: problem: {problem}");
            }
            if problems.is_empty() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(e) => {
            eprintln!("fohmixer-hub: {e:#}");
            ExitCode::from(2)
        }
    }
}

/// `markers frame <layout> <out>`: exit 0 when the converted frame is
/// written to the new file `out`, 2 (and why on stderr) otherwise.
fn frame_command(layout: &str, out: &str) -> ExitCode {
    let (layout_path, out_path) = (std::path::Path::new(layout), std::path::Path::new(out));
    match fohmixer_hub::layout::migrate_file(layout_path, out_path) {
        Ok(planned) => {
            eprintln!("fohmixer-hub: wrote {out}: {planned} tracks come from markers");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("fohmixer-hub: {e:#}");
            ExitCode::from(2)
        }
    }
}

/// `eq-probe …`: exit 0 when every step ran, 1 when one failed (why on
/// stderr), 2 for bad arguments or no backend here.
fn probe_command(args: &[&str]) -> ExitCode {
    use fohmixer_hub::plugwin::probe;
    let parsed = match probe::parse(args) {
        Ok(parsed) => parsed,
        Err(why) => {
            eprintln!("fohmixer-hub: eq-probe: {why}\n{}", probe::USAGE);
            return ExitCode::from(2);
        }
    };
    let mut backend = match probe::backend(&parsed) {
        Ok(backend) => backend,
        Err(why) => {
            eprintln!("fohmixer-hub: eq-probe: {why}");
            return ExitCode::from(2);
        }
    };
    // #215: the backend's own lines (a capture's failed start, its
    // warnings) on stderr, so a probe on the PC shows them.
    let version = fohmixer_proto::full_version();
    let _log = match wstack_log::start("eq-probe", &version, None, "fohmixer_hub=info") {
        Ok(log) => log,
        Err(why) => {
            eprintln!("fohmixer-hub: eq-probe: {why}");
            return ExitCode::from(2);
        }
    };
    // #215: a step that never returns (a WGC probe of Notepad on the PC ran
    // past 120 s) ends the probe, named, never a silent hang.
    let bound = probe::deadline(&parsed);
    let steps = probe::Steps::default();
    let watched = steps.clone();
    std::thread::spawn(move || {
        std::thread::sleep(bound);
        eprintln!(
            "fohmixer-hub: eq-probe: {}",
            probe::stuck_text(watched.now(), bound)
        );
        std::process::exit(1);
    });
    if let Err(why) = backend.start() {
        eprintln!("fohmixer-hub: eq-probe: {why}");
        return ExitCode::FAILURE;
    }
    let stdout = std::io::stdout();
    match probe::run_with(backend.as_mut(), &parsed, &mut stdout.lock(), steps) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("fohmixer-hub: eq-probe: {why}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> anyhow::Result<()> {
    let data = data_dir();
    let _log = fohmixer_hub::begin_log(&data).context("beginning the log")?;
    let ended = serve(&data);
    if let Err(why) = &ended {
        tracing::error!("the hub ends: {why:#}");
    }
    ended
}

/// How long the port that the round before had is tried again.
const BIND_WITHIN: Duration = Duration::from_secs(30);

/// The hub, until it is asked to stop: round after round, each with who
/// stands in its instances' places from then on (#390). A program without an
/// instance that has a port and a mixer has one round.
fn serve(data: &Path) -> anyhow::Result<()> {
    // Of a runtime of its own, and before the first bind: a stop is heard as
    // long as the program runs, between two rounds too.
    let program = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .context("creating the program's runtime")?;
    let stop = program
        .block_on(async { stop_asked() })
        .context("registering the stop signals")?;
    let mut settings = Settings::load(data)?;
    let port_env = std::env::var("PORT").ok();
    let port = fohmixer_hub::port_from(port_env.as_deref(), settings.http_port())?;
    tracing::info!(port, from_env = port_env.is_some(), data = %data.display(), "HTTP port resolved");
    let (mut standing, unread) = Standing::read(data);
    if let Some(warning) = unread {
        tracing::warn!("{warning}");
    }
    let mut addr = SocketAddr::from(([0, 0, 0, 0], port));
    let mut within = Duration::ZERO;
    while let Some(next) = round(data, &settings, standing, addr, within, stop.clone())? {
        (addr, standing) = next;
        within = BIND_WITHIN;
        // A file that somebody is writing in just now does not end the program.
        match Settings::load(data) {
            Ok(read) => settings = read,
            Err(why) => tracing::error!("the settings stay as they were: {why:#}"),
        }
    }
    tracing::info!("fohmixer-hub stopped");
    Ok(())
}

/// Serves with who stands there now, on `addr`, which a round before may
/// have had `within` a moment ago. Where the next round serves and who
/// stands there then; none: the program was asked to stop.
///
/// It has a runtime of its own: with it every task of this round ends, and
/// with them their sockets, before the next one opens its own. What keeps
/// any hub from starting (no thread, no event log) ends the program here
/// too, and the PC's launcher starts it again.
fn round(
    data: &Path,
    settings: &Settings,
    mut standing: Standing,
    addr: SocketAddr,
    within: Duration,
    stop: watch::Receiver<bool>,
) -> anyhow::Result<Option<(SocketAddr, Standing)>> {
    let config = settings.settled(&standing)?;
    let followed = settings.followed(&standing);
    for of in &followed {
        tracing::info!(instance = %of.instance, stands = ?of.stands, mixer = %of.mixer,
            "a Live and a mixer stand there in turn");
        if of.stands == Stands::Live
            && let Some(why) = follow::missing(data, &of.instance)
        {
            tracing::warn!(instance = %of.instance, "the mixer cannot be driven when it comes: {why}");
        }
    }
    let data = data.to_path_buf();
    let runtime = tokio::runtime::Runtime::new().context("creating the tokio runtime")?;
    let served = runtime.block_on(async {
        let listener = tokio::select! {
            biased;
            () = asked(stop.clone()) => return Ok(None),
            listener = fohmixer_hub::bind_http(addr, within) => listener?,
        };
        let client = HttpClient::new()?.with_timeout(follow::EVERY);
        let (ready, bound) = oneshot::channel();
        let (tell, next) = oneshot::channel();
        let until = async move {
            tokio::select! {
                biased;
                () = asked(stop) => {}
                change = follow::changed(&client, followed, follow::EVERY) => {
                    change.take(&data, &mut standing);
                    let _ = tell.send(standing);
                }
            }
        };
        fohmixer_hub::serve_on(listener, config, ready, until).await?;
        anyhow::Ok(bound.await.ok().zip(next.await.ok()))
    });
    runtime.shutdown_timeout(Duration::from_secs(1));
    served
}

/// Ends once the program was asked to stop.
async fn asked(mut stop: watch::Receiver<bool>) {
    // An error is the end of who listens to the signals: no stop would come.
    let _ = stop.wait_for(|asked| *asked).await;
}

/// Listens to the stop signals from now on: true once one came.
fn stop_asked() -> std::io::Result<watch::Receiver<bool>> {
    let signal = shutdown_signal()?;
    let (ask, asked) = watch::channel(false);
    tokio::spawn(async move {
        signal.await;
        ask.send_replace(true);
    });
    Ok(asked)
}

/// The graceful stop request: SIGTERM or SIGINT. The handlers are installed
/// at the call, so a stop that arrives before the server listens is not lost;
/// the future resolves on the first one.
#[cfg(unix)]
fn shutdown_signal() -> std::io::Result<impl std::future::Future<Output = ()> + Send + 'static> {
    use tokio::signal::unix::{SignalKind, signal};
    let mut term = signal(SignalKind::terminate())?;
    let mut int = signal(SignalKind::interrupt())?;
    Ok(async move {
        tokio::select! {
            _ = term.recv() => tracing::info!("SIGTERM: stopping"),
            _ = int.recv() => tracing::info!("SIGINT: stopping"),
        }
    })
}

/// The graceful stop request: Ctrl-Break (a stop request delivered to the
/// hub's own console) or Ctrl-C, installed at the call.
#[cfg(windows)]
fn shutdown_signal() -> std::io::Result<impl std::future::Future<Output = ()> + Send + 'static> {
    use tokio::signal::windows::{ctrl_break, ctrl_c};
    let mut brk = ctrl_break()?;
    let mut c = ctrl_c()?;
    Ok(async move {
        tokio::select! {
            _ = brk.recv() => tracing::info!("Ctrl-Break: stopping"),
            _ = c.recv() => tracing::info!("Ctrl-C: stopping"),
        }
    })
}
