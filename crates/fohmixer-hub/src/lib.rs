//! fohmixer-hub: the hub on the Ableton PC (spec §2.4).
//!
//! It keeps one reconnecting client per Live instance's FohMixer script,
//! forwards client commands unchanged, deduplicates subscriptions (one Live
//! listener per key, the latest value cached and fanned out, coalesced per
//! client), resubscribes by the original path after every Live `connect`,
//! reports busy instances, serves and validates the layout (the last good
//! one stays), runs the one STAGE AUT rule and lets in who has a PIN
//! (`login.rs`). It also serves the embedded UI,
//! `/api/version` and `/api/client-error`, behind the security headers, and
//! stops gracefully (S0, trimmed from iemmixer's `iem-server` @ 22372bc).
//! The pages' diagnostic reports (#26, `client_report.rs`) go to the log
//! and `/api/status`.
//!
//! The clients' writes (#43, protocol 2): `set` / `ack` through one setter
//! per instance (`setter.rs`, latest-wins, one batch in flight), and every
//! hop of a move in the dated event log (`events.rs`, `<data>/logs/`).
//!
//! Remote access (#17): one public name for the LAN and the Cloudflare
//! tunnel. The HTTPS listener of that name (`https.rs`), whose Let's Encrypt
//! certificate the shared crate `wstack-https` keeps good (#321), the Access
//! check of every internet
//! request (`access.rs`), cloudflared's readiness (`tunnel.rs`), all in
//! `/api/status` (`remote.rs`). The plain-HTTP listener always stays: it is
//! the emergency path by IP and the tunnel's origin.
//!
//! AbleSet's own page (#90, `[ableset]`): requests for its name go, on both
//! listeners and before fohmixer's own layers, to AbleSet's web app on this
//! PC (`ableset.rs`), under fohmixer's access rules with an Access gate of
//! their own.
//!
//! The Stream Deck tab (#52, `[companion]`): one more Stream Deck on Bitfocus
//! Companion's Satellite API (`companion.rs`), its state in the router
//! (`deck.rs`, `router/deck.rs`), its link in `/api/status`. The stop
//! releases the held keys and waits (bounded) for the Companion task's
//! `REMOVE-DEVICE`.
//!
//! The Pro-Q 4 screen (#71 PR E, `[eq]`): a window worker (`plugwin.rs`:
//! the Windows backend on the PC, the simulated one elsewhere) opens,
//! captures and touches a plug-in's editor; the router holds who holds which
//! (`eq.rs`, `router/eq.rs`); the editors' last pictures are kept for
//! `GET /api/eq/picture`.

use std::collections::BTreeMap;
use std::future::Future;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use anyhow::Context as _;
use axum::Router;
use axum::http::{HeaderName, HeaderValue};
use fohmixer_proto::client::{HubStatus, InstanceStatus, LayoutStatus};
use hyper_util::rt::{TokioExecutor, TokioTimer};
use hyper_util::server::conn::auto;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use tower_http::set_header::SetResponseHeaderLayer;

pub mod ableset;
pub mod accept;
pub mod access;
pub mod automation;
pub mod claps_udp;
pub mod client_report;
pub mod clock;
pub mod colors;
pub mod companion;
pub mod config;
pub mod day_files;
pub mod deck;
pub mod doc_store;
pub mod eq;
pub mod events;
pub mod http_client;
pub mod https;
pub mod layout;
pub mod link;
pub mod listen;
pub mod live;
pub mod lock;
pub mod login;
pub mod lufs_history;
pub mod lufs_udp;
pub mod mixer;
pub mod mute_alarms;
pub mod mute_guards;
pub mod outbox;
pub mod peer_budget;
pub mod pepper;
pub mod plugwin;
pub mod poll_ports;
pub mod presenter;
pub mod provision;
pub mod ration;
pub mod remote;
pub mod review;
pub mod router;
pub mod routes;
pub mod rules;
pub mod scenes;
pub mod script_watch;
pub mod secrets;
pub mod sectors;
pub mod setter;
pub mod sites;
pub mod smixer;
pub mod stream_proof;
#[cfg(test)]
pub(crate) mod test_certs;
#[cfg(test)]
pub(crate) mod test_keys;
#[cfg(test)]
pub(crate) mod test_ports;
pub mod trims;
pub mod tunnel;
pub mod udp_table;
pub mod usage;
pub mod voice;
pub mod ws;

use access::AccessGate;
use companion::CompanionHandle;
use config::Config;
use events::EventLog;
use https::Https;
use layout::LayoutStore;
use live::client::{Events, LiveEvent, LiveHandle};
use login::HubLogin;
use remote::RemoteState;
use router::RouterMsg;

/// The HTTP port when neither `PORT` nor the config sets one.
pub const DEFAULT_PORT: u16 = config::DEFAULT_HTTP_PORT;

/// How long a stop waits for open requests before the server returns anyway.
pub const STOP_DRAIN: Duration = Duration::from_secs(5);

/// How long a client may take to send a request's head, on both listeners
/// (#90; before, a client that never finished one held its connection for
/// good). hyper counts it from when a connection waits for a head, so an
/// idle kept-alive connection also closes after it: 2 minutes is above
/// cloudflared's 90 s idle pool (the hub never closes a connection the
/// tunnel may still reuse, where a POST could fail) and far above any real
/// client's head (a phone's is a packet or two; its TLS handshake already
/// has axum-server's 10 s).
///
/// What it does not bound: a connection that never sends a byte (after
/// the TLS handshake on HTTPS), or only part of HTTP/2's 24-byte preface
/// (hyper-util's auto builder reads that far, untimed, to choose HTTP/1 or
/// HTTP/2), and an HTTP/2 connection (no head timer there). Never close
/// that gap with axum-server's `http1_only()`: it serves connections
/// without upgrades, which ends every WebSocket (the mixer's `/ws` and
/// AbleSet's tunnel).
pub const HEADER_READ: Duration = Duration::from_secs(120);

/// The HTTP/1 settings of both listeners: a request head within
/// `header_read`, on Tokio's timer (hyper runs no timeout without one).
pub fn http1_limits(builder: &mut auto::Builder<TokioExecutor>, header_read: Duration) {
    builder
        .http1()
        .timer(TokioTimer::new())
        .header_read_timeout(header_read);
}

/// How long the stop waits for the Companion task's `REMOVE-DEVICE` (#52; the
/// task bounds its own wait for Companion at 500 ms) before it ends the task.
pub const COMPANION_STOP_WAIT: Duration = Duration::from_secs(1);

/// The UI bundle (Trunk's `dist/`), embedded at build time. CI builds the
/// real bundle for the release binary; native lint and test jobs create a
/// placeholder `dist/index.html` first, because the folder must exist.
#[derive(rust_embed::Embed)]
#[folder = "../fohmixer-ui/dist/"]
pub struct Assets;

/// Writes `data` to `path` whole or not at all (#380): whoever reads it sees
/// the old one or the new one, also after a crash or a loss of power.
pub fn atomic_write(path: &std::path::Path, data: &str) -> std::io::Result<()> {
    wstack_keep::replace(path, data.as_bytes(), wstack_keep::For::Everybody)
}

/// The running hub: cheap to clone, shared by every request.
#[derive(Clone)]
pub struct Hub(Arc<HubInner>);

/// What a [`Hub`] holds.
pub struct HubInner {
    pub config: Config,
    /// Who may use the page (#321).
    pub login: Arc<HubLogin>,
    pub layout: Arc<LayoutStore>,
    /// The Access check of internet requests (`[access]`); none: they are
    /// refused.
    pub access: Option<Arc<AccessGate>>,
    /// The rations of its `access: DENY` lines (#90), shared by both
    /// listeners' routers.
    pub deny_lines: access::DenyLines,
    /// AbleSet's name behind the hub (#90, `[ableset]`).
    pub ableset: Option<Arc<ableset::AbleSet>>,
    /// The further names' web apps (#317, `[sites]`).
    pub sites: sites::Sites,
    /// Presenter's stage page behind the hub (#90, `[presenter]`).
    pub presenter: Option<Arc<presenter::Presenter>>,
    /// Where the router hands a page's stage switch (#90): taken by the
    /// served hub's switch task (`start_presenter`).
    presenter_switches: Mutex<Option<mpsc::UnboundedReceiver<presenter::link::SwitchRequest>>>,
    /// Remote access's live state for `/api/status`.
    pub remote: Arc<RemoteState>,
    /// The host names a request may name besides addresses (`check_host`).
    pub trusted_hosts: Vec<String>,
    /// The Content-Security-Policy sent with every page ([`page_policy`]).
    pub page_policy: String,
    /// Its revision ([`policy_rev`], #90): in the hello and in the served
    /// `index.html`, so an open page that loaded with another reloads.
    pub policy_rev: String,
    /// The HTTPS listener (`[tls]`), once `serve_until` made it.
    pub https: std::sync::OnceLock<Arc<Https>>,
    /// The pages' diagnostic reports (#26, `POST /api/client-report`).
    pub reports: client_report::Reports,
    /// The event log (#43, `<data>/logs/events-YYYY-MM-DD.jsonl`).
    pub events: EventLog,
    /// The Stream Deck's Companion task (#52, `[companion]`).
    pub(crate) companion: Option<CompanionHandle>,
    /// Its task, awaited after the stop so its `REMOVE-DEVICE` goes out.
    companion_task: Mutex<Option<JoinHandle<()>>>,
    /// The Pro-Q 4 editors' last pictures (#71 PR E, `GET /api/eq/picture`).
    pub pictures: Arc<eq::Pictures>,
    /// The Pro-Q 4 screen is on (`[eq] backend` is not `off`).
    pub eq: bool,
    /// The LUFS devices' listener's counts and state (#151).
    pub lufs: Arc<lufs_udp::Counters>,
    /// The LUFS history (#219, `<data>/lufs/`): the API reads it, the
    /// router samples it.
    pub lufs_history: lufs_history::LufsHistory,
    /// What is kept of the mics' input trims (#319).
    pub trims: trims::TrimStore,
    /// What the review's page leaves out (#344).
    pub review_view: Arc<review::view::ViewStore>,
    /// The per-control UI usage log (#291, `<data>/usage/`): the pages'
    /// uses, `POST /api/ui-usage`, and their summary.
    pub usage: usage::UsageLog,
    /// The instance link this hub serves (#184, `[link]`).
    pub link: Option<Arc<link::server::LinkState>>,
    /// Listen (#210, `[listen]`); none with `port = 0`.
    pub listen: Option<Arc<listen::Listen>>,
    /// The recording of the band's mix (#320, `[review]`) and its task, which ends
    /// after the router and closes the last file.
    pub review: Option<Arc<review::Review>>,
    /// How the hub follows the stream's source (#314).
    pub follow: smixer::follow::Follow,
    review_task: Mutex<Option<tokio::task::JoinHandle<()>>>,
    /// The automation token of `POST /api/scene` (#207); none: the hub
    /// takes no scene.
    pub automation: Option<automation::AutomationToken>,
    /// The stream proof's read-only token (#274): it opens `GET
    /// /api/mbc/stream-proof` only; none: that route takes the automation
    /// token alone.
    pub stream_proof_token: Option<automation::AutomationToken>,
    /// The token of `GET /api/happening` (#334), which opens that route
    /// only; none: nobody reads what goes on.
    pub happening_token: Option<automation::AutomationToken>,
    /// What goes on in the hall, as the router tells it (#334); none
    /// without `[happening]`.
    pub happening: Option<tokio::sync::watch::Receiver<fohmixer_proto::happening::Happening>>,
    /// Who works in the Ableton sets (#346); none without `[lock]`.
    pub lock: Option<Arc<lock::Lock>>,
    /// The recording of the voices (#360); none without `[voice]`.
    pub voice: Option<Arc<voice::Voice>>,
    /// The ration of its refusals.
    pub happening_refusals: Mutex<ration::Ration>,
    /// The ration of the scene requests' refusal lines and records.
    pub scene_refusals: Mutex<ration::Ration>,
    /// The MBC stream proofs (#267, `GET /api/mbc/stream-proof`): the last
    /// answer and the route's refusal ration.
    pub stream_proofs: stream_proof::StreamProofs,
    /// Its window worker, awaited after the stop so its windows are handed
    /// back and its contact ended before the process ends.
    plugwin: Option<plugwin::Plugwin>,
    live: BTreeMap<String, LiveHandle>,
    router: mpsc::UnboundedSender<RouterMsg>,
    next_client: AtomicU64,
    tasks: Mutex<Vec<JoinHandle<()>>>,
}

impl std::ops::Deref for Hub {
    type Target = HubInner;

    fn deref(&self) -> &HubInner {
        &self.0
    }
}

impl HubInner {
    /// Closes every client and ends the hub's tasks (idempotent). The
    /// router first releases the Stream Deck's held keys and tells the
    /// Companion task to stop (#52); [`HubInner::companion_stopped`] waits
    /// for it.
    pub fn stop(&self) {
        let _ = self.router.send(RouterMsg::Stop);
        // AbleSet's WebSocket tunnels (#90 B2): an upgraded connection is
        // no longer the listener's, so its drain never waits for one.
        if let Some(site) = &self.ableset {
            site.stop();
        }
        self.sites.stop();
        // Presenter's stage sockets (#90) likewise.
        if let Some(site) = &self.presenter {
            site.stop();
        }
        for task in self
            .tasks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .drain(..)
        {
            task.abort();
        }
    }

    /// The handle of an instance.
    pub fn live(&self, name: &str) -> Option<&LiveHandle> {
        self.live.get(name)
    }

    /// Whether every client message tells the router the page was heard:
    /// a silent page's Stream Deck keys are released (#52), its Pro-Q
    /// contact ends (#71 PR E) and what it plays in the hall too (#344).
    pub fn hears_clients(&self) -> bool {
        self.companion.is_some() || self.eq || self.config.hall()
    }

    /// Sends a message to the router.
    pub fn route(&self, msg: RouterMsg) {
        let _ = self.router.send(msg);
    }

    /// Sends a message to the router; false once the router has stopped
    /// (#246: a page's session then closes the page itself).
    pub fn try_route(&self, msg: RouterMsg) -> bool {
        self.router.send(msg).is_ok()
    }

    /// A new client connection id (1, 2, …; 0 is the router's own).
    pub fn next_client(&self) -> u64 {
        self.next_client.fetch_add(1, Ordering::Relaxed)
    }

    /// A task that ends with the hub.
    pub fn add_task(&self, task: JoinHandle<()>) {
        self.tasks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(task);
    }

    /// Waits up to [`COMPANION_STOP_WAIT`] for the Companion task to end
    /// after a stop (the router tells it to, after its releases), then ends
    /// it.
    pub async fn companion_stopped(&self) {
        let task = self
            .companion_task
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(mut task) = task
            && tokio::time::timeout(COMPANION_STOP_WAIT, &mut task)
                .await
                .is_err()
        {
            tracing::warn!(
                wait_ms = COMPANION_STOP_WAIT.as_millis() as u64,
                "the Companion task did not end within the stop's wait: ending it"
            );
            task.abort();
        }
    }

    /// Ends the recording of the voices and gives the hall back
    /// (#360, up to [`voice::STOP_WAIT`]): before [`HubInner::stop`], which
    /// ends the way to Live.
    pub async fn voice_stopped(&self) {
        if let Some(voice) = &self.voice {
            voice.stopped().await;
        }
    }

    /// Waits up to [`review::STOP_WAIT`] for the recording's last file to
    /// be closed after a stop (#320); one not closed by then is added to the
    /// index at the next start.
    pub async fn review_stopped(&self) {
        let task = self
            .review_task
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(task) = task
            && tokio::time::timeout(review::STOP_WAIT, task).await.is_err()
        {
            tracing::warn!(
                wait_ms = review::STOP_WAIT.as_millis() as u64,
                "the recording's last file was not closed within the stop's wait"
            );
        }
    }

    /// Waits up to [`ableset::CLOSED_WAIT`] for AbleSet's WebSocket tunnels
    /// to end after a stop (#90 review 3): their connections left the
    /// listeners at the upgrade, so neither drain waits for them, and the
    /// binary's runtime shutdown would cut a close (AbleSet's end without
    /// its FIN) and its record.
    pub async fn ableset_closed(&self) {
        if let Some(site) = &self.ableset
            && let Some(warning) = tunnels_warning(site.closed(ableset::CLOSED_WAIT).await)
        {
            tracing::warn!(
                wait_ms = ableset::CLOSED_WAIT.as_millis() as u64,
                "{warning}"
            );
        }
    }

    /// Waits up to [`ableset::CLOSED_WAIT`] for the `[sites]` names'
    /// WebSocket tunnels to end after a stop (#317), as AbleSet's.
    pub async fn sites_closed(&self) {
        if let Some(warning) = sites_warning(self.sites.closed(ableset::CLOSED_WAIT).await) {
            tracing::warn!("{warning}");
        }
    }

    /// Waits up to [`presenter::CLOSED_WAIT`] for Presenter's stage sockets
    /// to end after a stop (#90), as AbleSet's tunnels.
    pub async fn presenter_closed(&self) {
        if let Some(site) = &self.presenter
            && let Some(warning) = presenter_warning(site.closed(presenter::CLOSED_WAIT).await)
        {
            tracing::warn!(
                wait_ms = presenter::CLOSED_WAIT.as_millis() as u64,
                "{warning}"
            );
        }
    }

    /// Waits up to [`plugwin::STOP_WAIT`] for the Pro-Q 4 window worker to
    /// end after a stop (the router tells it to, at its end): its windows
    /// handed back (their z-order as it was), its contact ended.
    pub async fn plugwin_stopped(&self) {
        if let Some(plugwin) = &self.plugwin
            && let Some(warning) = plugwin_stop_warning(plugwin.stopped().await)
        {
            tracing::warn!(wait_ms = plugwin::STOP_WAIT.as_millis() as u64, "{warning}");
        }
    }

    /// `/api/markers/migration` (#68 PR C): the planned tracks as the marker
    /// keeper finds them; with `apply`, the ready ones' Tuners are renamed.
    pub async fn migration(
        &self,
        apply: bool,
    ) -> fohmixer_proto::markers::migrate::MigrationStatus {
        let (reply, answer) = oneshot::channel();
        self.route(RouterMsg::Migration { apply, reply });
        answer.await.unwrap_or_default()
    }

    /// `GET /api/songmap` (#140): `instance`'s newest song map, or why
    /// there is none (an unknown set, or none read yet; a router gone
    /// answers the latter).
    pub async fn songmap(
        &self,
        instance: &str,
    ) -> Result<fohmixer_proto::client::SongMapReport, router::SongMapMissing> {
        let (reply, answer) = oneshot::channel();
        self.route(RouterMsg::SongMap {
            instance: instance.to_string(),
            reply,
        });
        answer.await.unwrap_or(Err(router::SongMapMissing::NotRead))
    }

    /// The HTTPS listener's port once `name` has a certificate that is still
    /// good: where the plain listener sends that name's pages.
    pub fn https_port(&self, name: &str) -> Option<u16> {
        let https = self.https.get()?;
        let serves = self.remote.serves(name, events::now_secs() as i64);
        serves.then(|| https.addr().port())
    }

    /// `GET /api/status`.
    pub async fn status(&self) -> HubStatus {
        let now = events::now_secs() as i64;
        let https = self.https.get().map(Arc::as_ref);
        let (reply, answer) = oneshot::channel();
        self.route(RouterMsg::Status { reply });
        let router = answer.await.unwrap_or_default();
        let mut ableset = self.remote.ableset(&self.config, now);
        if let (Some(status), Some(site)) = (ableset.as_mut(), self.ableset.as_ref()) {
            site.fill(status);
        }
        let mut sites = self.remote.sites(&self.config, now);
        self.sites.fill(&mut sites);
        let instances = self
            .config
            .instances
            .iter()
            .map(|cfg| {
                let smixer = self.live.get(&cfg.name).is_some_and(LiveHandle::smixer);
                let snap = self
                    .live
                    .get(&cfg.name)
                    .map(LiveHandle::snapshot)
                    .unwrap_or_default();
                InstanceStatus {
                    name: cfg.name.clone(),
                    port: self.live.get(&cfg.name).map_or(cfg.port, LiveHandle::port),
                    online: snap.online,
                    busy: snap.busy,
                    set_name: snap.info.set_name,
                    live_version: snap.info.live_version,
                    script_version: snap.info.script_version,
                    main_tick_age_ms: snap.main_tick_age_ms,
                    subscriptions: router.subscriptions.get(&cfg.name).copied().unwrap_or(0),
                    listeners: router.listeners.get(&cfg.name).copied().unwrap_or(0),
                    connect_failures: snap.connect_failures,
                    last_error: snap.last_error,
                    unfolded: router.unfolded.get(&cfg.name).cloned().unwrap_or_default(),
                    playing: router.playing.get(&cfg.name).copied().flatten(),
                    script_missing: router::script_shown(
                        snap.online,
                        router.script_missing.contains(&cfg.name),
                        smixer,
                    ),
                    smixer,
                }
            })
            .collect();
        HubStatus {
            instances,
            layout: LayoutStatus {
                rev: self.layout.current().0,
                error: self.layout.error(),
                unresolved: router.unresolved,
                markers: self.layout.markers_status(),
            },
            stage_aut: router.stage_aut,
            reverb: router.reverb,
            fader_links: router.fader_links,
            autotune: router.autotune,
            songmap: router.songmap,
            lufs: fohmixer_proto::client::LufsStatus {
                listener: self.lufs.status(),
                devices: router.lufs.devices,
                strips: router.lufs.strips,
                history: router.lufs.history,
                trims: router.lufs.trims,
            },
            clients: router.clients,
            client_reports: self.reports.list(),
            remote: self.remote.snapshot(&self.config, https, now),
            companion: self.companion.as_ref().map(CompanionHandle::status),
            ableset,
            sites,
            presenter: self.presenter.as_ref().map(|site| site.status()),
            sectors: router.sectors,
            colors: router.colors,
            mute_alarms: router.mute_alarms,
            mute_guards: router.mute_guards,
            scenes: router.scenes,
            link: self.link.as_ref().map(|state| state.status()),
            listen: self
                .listen
                .as_ref()
                .map(|l| l.status(std::time::Instant::now()))
                .unwrap_or_default(),
            claps: router.claps,
            takes: router.takes,
            review: self.review.as_ref().map(|r| r.status()),
            follow: self.follow.status(),
            lock: self.lock.as_ref().map(|lock| lock.view()),
            hall: router.hall,
            voice: router.voice,
            silent_start: router.silent_start,
            happening: router.happening.map(|mut happening| {
                happening.token = self.happening_token.is_some();
                happening
            }),
            stream_proof: fohmixer_proto::client::StreamProofStatus {
                automation: self.automation.is_some(),
                read_only: self.stream_proof_token.is_some(),
            },
            login: self.login.status(),
        }
    }
}

impl Hub {
    /// Starts the hub of `config` (inside a tokio runtime): opens the login
    /// (`login.rs`: one that cannot be opened does not stop the hub), starts
    /// one client per instance, the router and the layout check. A corrupt
    /// secret is an error, never replaced.
    pub fn start(config: Config) -> anyhow::Result<Self> {
        std::fs::create_dir_all(&config.data_dir)
            .with_context(|| format!("creating the data folder {}", config.data_dir.display()))?;
        let events =
            EventLog::start(config.data_dir.join("logs")).context("starting the event log")?;
        let login = HubLogin::open(&config.data_dir, &events);
        let lufs_history = lufs_history::LufsHistory::start(&config.data_dir, events.clone())
            .context("starting the LUFS history")?;
        let review_view = Arc::new(review::view::ViewStore::open(&config.data_dir));
        let trims =
            trims::TrimStore::start(&config.data_dir).context("starting the trims' store")?;
        let usage =
            usage::UsageLog::start(&config.data_dir).context("starting the UI usage log")?;
        let (router_tx, router_rx) = mpsc::unbounded_channel();
        let mut tasks = vec![tokio::spawn(Arc::clone(&login).keep_opening())];
        let remote = Arc::new(RemoteState::default());
        let access = access_gate(config.access.as_ref(), &mut tasks)?;
        // AbleSet's name (#90): its own gate, the AbleSet application's
        // audience, so neither application's assertion opens the other.
        let ableset_gate = access_gate(ableset::access_cfg(&config).as_ref(), &mut tasks)?;
        let ableset = config
            .ableset
            .as_ref()
            .zip(config.tls.as_ref())
            .map(|(cfg, tls)| {
                Arc::new(ableset::AbleSet::new(
                    cfg,
                    tls,
                    ableset_gate,
                    events.clone(),
                ))
            });
        let sites = sites::Sites::new(&config, &events);
        // Presenter's stage page (#90): its proxy and the link's state.
        let presenter = config
            .presenter
            .as_ref()
            .map(|cfg| Arc::new(presenter::Presenter::new(cfg.base(), events.clone())));
        if let Some(cfg) = &config.tunnel {
            tasks.push(tunnel::spawn(
                remote_http()?,
                cfg.ready_url.clone(),
                Arc::clone(&remote),
            ));
        }
        // The router's beat (PR #146 review I1): the writers ping the
        // scripts only while the router's loop turns.
        let beat = live::client::Beat::router();
        // The LUFS listener's counts (#151): a linked instance's datagrams
        // (#184) are counted there too.
        let lufs = Arc::new(lufs_udp::Counters::default());
        // The instance link's secret (#184): a linked instance signs its
        // link tokens with it, `[link]` checks them.
        let linked = config.linked_instances();
        let link_secret = if linked.is_empty() && config.link.is_none() {
            None
        } else {
            // A secret that cannot be read never stops the hub: band and
            // master run on, the link is refused or fails with its reason.
            let (secret, warning) =
                link::usable(link::load(&config.data_dir.join(secrets::SECRETS_DIR)));
            if let Some(warning) = warning {
                tracing::warn!("{warning}");
            }
            secret
        };
        // smixer in the MBC Live's place (#314): where `mbc` is, for its
        // client and the instance link.
        let follow = smixer::follow::Follow::default();
        let switcher = smixer::switched(&config.instances)
            .map(|cfg| smixer::Switcher::open(&config.data_dir, cfg));
        let target_of = |cfg: &config::InstanceCfg| match &switcher {
            Some(switcher) if smixer::switched(&config.instances) == Some(cfg) => switcher.target(),
            _ => smixer::fixed(cfg),
        };
        // The mixers that are no Live (#379): their keys and where their
        // strips stand.
        let secrets_dir = config.data_dir.join(secrets::SECRETS_DIR);
        let read_token = |kind: &automation::Kind| {
            let (token, warning) = automation::usable(kind, automation::load(kind, &secrets_dir));
            if let Some(warning) = warning {
                tracing::warn!("{warning}");
            }
            token
        };
        let has_mixer = config.instances.iter().any(|i| i.mixer.is_some());
        let (book, warning) = if has_mixer {
            mixer::book::Book::read(&config.data_dir)
        } else {
            Default::default()
        };
        if let Some(warning) = warning {
            tracing::warn!("{warning}");
        }
        let book = Arc::new(book);
        // What is listened to at the mixers (#385).
        let mixers = config.instances.iter().filter(|i| i.mixer.is_some());
        let (taps, came) = listen::taps::Taps::new(mixers.map(|i| i.name.clone()));
        // The strip of one that plays a recording in the hall (#385).
        let hall = config.review.as_ref();
        let hall = hall.and_then(|review| Some((&review.instance, review.hall_strip.as_ref()?)));
        let mut deck = None;
        let mut live = BTreeMap::new();
        for instance in &config.instances {
            if let Some(address) = &instance.mixer {
                let events = live_events(router_tx.clone(), None);
                let key = read_token(&automation::mixer_key(&instance.name));
                let key = key.as_ref().map(automation::AutomationToken::text);
                let windows = config::is_here(address).then(remote_http).transpose()?;
                let strip = hall.filter(|(of, _)| **of == instance.name);
                let (own, plays) = strip.map(|(_, id)| mixer::play::deck(id)).unzip();
                deck = deck.or(own);
                let has = mixer::Has {
                    book: Arc::clone(&book),
                    taps: Arc::clone(&taps),
                    windows: windows.map(|http| mixer::window::Windows::new(http, address)),
                    plays,
                };
                let (handle, task) = mixer::start(&instance.name, address, key, has, events);
                live.insert(instance.name.clone(), handle);
                tasks.extend(task);
                continue;
            }
            let linked_lufs = instance.link.is_some().then(|| {
                Arc::new(lufs_udp::LinkedLufs::new(
                    Arc::clone(&lufs),
                    events.clone(),
                    router_tx.clone(),
                ))
            });
            let events = live_events(router_tx.clone(), linked_lufs);
            let (handle, task) = LiveHandle::spawn_dialing(
                instance,
                target_of(instance),
                link_secret.clone(),
                events,
                beat.clone(),
            );
            live.insert(instance.name.clone(), handle);
            tasks.push(task);
        }
        // The Stream Deck (#52): its Companion task and the router's tick.
        let companion = config.companion.as_ref().map(|cfg| {
            let tx = router_tx.clone();
            let events: companion::Events = Arc::new(move |event: companion::CompanionEvent| {
                let _ = tx.send(RouterMsg::Deck { event });
            });
            CompanionHandle::spawn(cfg, events)
        });
        // The Pro-Q 4 screen (#71 PR E): the window worker, its events to
        // the router.
        let plugwin = match plugwin_backend(&config)? {
            Some(backend) => {
                let tx = router_tx.clone();
                let events: plugwin::Events = Arc::new(move |event: plugwin::PlugwinEvent| {
                    let _ = tx.send(RouterMsg::EqWorker { event });
                });
                Some(
                    plugwin::Plugwin::spawn(backend, events)
                        .context("starting the plug-in window worker")?,
                )
            }
            None => None,
        };
        if config.companion.is_some() || plugwin.is_some() || config.hall() {
            tasks.push(tokio::spawn(deck_ticks(router_tx.clone(), deck::TICK)));
        }
        let names: Vec<String> = config.instances.iter().map(|i| i.name.clone()).collect();
        let layout = Arc::new(
            layout::store_in(&config.data_dir, &config.layout, names).with_linked(linked.clone()),
        );
        let hub_state = rules::HubState::load(&config.data_dir);
        let policy = page_policy(&config);
        let revision = policy_rev(&policy);
        tracing::info!(
            instances = config.instances.len(),
            layout = %config.layout_path().display(),
            stage_aut = hub_state.stage_aut,
            public_name = config.tls.as_ref().map(|t| t.name.as_str()).unwrap_or("-"),
            ableset = config.ableset.as_ref().map(|a| a.name.as_str()).unwrap_or("-"),
            sites = config.sites.len(),
            iem = config.iem.as_ref().map(|i| i.url.as_str()).unwrap_or("-"),
            presenter = config.presenter.as_ref().map(|p| p.base()).unwrap_or("-"),
            access = config.access.is_some(),
            companion = config.companion.is_some(),
            eq = ?config.eq_backend(),
            engage_delay_ms = config.autotune.engage_delay_ms,
            policy = %revision,
            "hub started"
        );
        // The automation token (#207) and the read-only tokens of the stream
        // proof (#274) and of what goes on (#334): read at the start; a
        // token that cannot be read never stops the hub, it runs without it.
        let automation = read_token(&automation::AUTOMATION);
        let read_only = |kind: &automation::Kind| {
            let (token, same) =
                automation::read_only_apart(kind, automation.as_ref(), read_token(kind));
            if let Some(same) = same {
                tracing::warn!("{same}");
            }
            token
        };
        let stream_proof_token = read_only(&automation::STREAM_PROOF);
        let happening_token = read_only(&automation::HAPPENING);
        let mut router = router::Router::new(
            live.clone(),
            hub_state,
            config.data_dir.clone(),
            router::RouterIo {
                tx: router_tx.clone(),
                events: events.clone(),
            },
        );
        if let (Some(cfg), Some((handle, _))) = (&config.companion, &companion) {
            router = router.with_deck(cfg.clone(), handle.clone());
        }
        let pictures = Arc::new(eq::Pictures::default());
        let eq = plugwin.is_some();
        if let Some(plugwin) = plugwin.clone() {
            router = router.with_eq(plugwin, Arc::clone(&pictures));
        }
        // The Tuner markers (#68) go to the layout store.
        router = router
            .with_layout(Arc::clone(&layout))
            .with_lufs_history(lufs_history.clone())
            .with_trims(trims.clone())
            .with_dfb(config.dfb.folder.clone())
            .with_beat(beat)
            .with_engage_delay(config.autotune.engage_delay_ms)
            .with_scenes(automation.is_some())
            .with_claps(router::ClapsSetup {
                notes: config.claps.notes.clone(),
                device_port: config.claps.device_port,
            })
            .with_takes(config.takes.clone());
        tasks.push(tokio::spawn(router::beat_ticks(
            router_tx.clone(),
            Duration::from_millis(live::client::ROUTER_BEAT_MS),
        )));
        // AbleSet's page (#90 B3): every page is told of it.
        if let (Some(cfg), Some(tls)) = (&config.ableset, &config.tls) {
            router = router.with_ableset(ableset::link::Page::of(cfg, tls));
        }
        // iemmixer's page (#166): every page is told of it.
        if let Some(cfg) = &config.iem {
            router = router.with_iem(cfg);
        }
        // Presenter's stage (#90): every page is told of it; its switches
        // wait for the served hub's switch task.
        let mut presenter_switches = None;
        if presenter.is_some() {
            let (tx, rx) = mpsc::unbounded_channel();
            router = router.with_presenter(tx);
            presenter_switches = Some(rx);
        }
        // The recording of the band's mix (#320): the router tells it the faders and
        // the song; it starts with Listen.
        let mut review_heard = None;
        if let Some(cfg) = &config.review {
            let (tx, rx) = mpsc::unbounded_channel();
            router = router.with_review(cfg.clone(), tx).with_hall(cfg, deck);
            review_heard = Some((cfg.clone(), rx));
        }
        // What goes on in the hall (#334), for whoever reads it.
        let mut happening = None;
        if let Some(cfg) = &config.happening {
            let (tx, rx) = tokio::sync::watch::channel(Default::default());
            router = router.with_happening(cfg.clone(), tx);
            happening = Some(rx);
        }
        // Who works in the Ableton sets (#346): read for as long as the hub
        // runs, told to every page.
        let mut lock = None;
        if let Some(cfg) = &config.lock {
            let http = remote_http()?.with_timeout(lock::LIMIT);
            let locks = lock::Lock::new(cfg, http, events.clone(), router_tx.clone());
            router = router.with_lock();
            tasks.push(tokio::spawn(Arc::clone(&locks).watch(lock::EVERY)));
            lock = Some(locks);
        }
        if config.voice.is_some() {
            router = router.with_voice();
        }
        tokio::spawn(router.run(router_rx));
        // The instance link (#184, `[link]`): its LUFS tap and its server,
        // which binds its LAN address again until it can (the address may
        // come up after the hub); the hub runs meanwhile.
        let link_tap = config.link.as_ref().map(|_| link::server::tap());
        let link = match (&config.link, &link_tap) {
            (Some(cfg), Some(tap)) => {
                let target = config
                    .instances
                    .iter()
                    .find(|i| i.name == cfg.instance)
                    .map(&target_of)
                    .context("[link] instance is none of the hub's")?;
                let (state, task) =
                    link::server::spawn(cfg, target, link_secret.clone(), tap, events.clone());
                tasks.push(task);
                Some(state)
            }
            _ => None,
        };
        // The LUFS devices' listener (#151): 127.0.0.1 only; a port taken
        // is recorded and shown, and the hub runs on without it.
        // The devices' poll ports (#264): one table for every kind (they
        // draw from one range), so a shared port is found across them.
        let poll_ports = Arc::new(poll_ports::PortTable::default());
        if config.lufs.port != 0
            && let Ok((_, task)) = lufs_udp::spawn_with(
                config.lufs.port,
                router_tx.clone(),
                Arc::clone(&lufs),
                events.clone(),
                link_tap,
                config.lufs.sweep.clone(),
                Arc::clone(&poll_ports),
            )
        {
            tasks.push(task);
        }
        // Listen (#210): 127.0.0.1 only; a port taken is recorded and
        // shown, and the hub runs on without it.
        let sets_of = live.clone();
        let sets: listen::SetNames =
            Arc::new(move |instance: &str| set_name_of(&sets_of, instance));
        // The rack switches (#238) and the hall's mutes (#360) go through
        // each Live's own handle, as the hub's other LOM writes.
        let lom_of = live.clone();
        let lom: listen::rack::Lom = Arc::new(move |instance: &str, commands| {
            let call = lom_of.get(instance).map(|live| live.call(commands));
            Box::pin(async move {
                match call {
                    Some(call) => call.await.map_err(|e| e.to_string()),
                    None => Err(listen::rack::UNKNOWN_INSTANCE.to_string()),
                }
            })
        });
        let listen = (config.listen.port != 0).then(|| {
            let (sets, lom) = (Arc::clone(&sets), Arc::clone(&lom));
            let (listen, listen_tasks) = listen::spawn_with(
                &config.listen,
                events.clone(),
                sets,
                lom,
                poll_ports,
                (taps, came),
            );
            tasks.extend(listen_tasks);
            listen
        });
        // The recording of the voices (#360): it asks who has the
        // sets, and whether the hall is quiet.
        let mut voice = None;
        if let (Some(cfg), Some(listen), Some(lock), Some(hall)) =
            (&config.voice, &listen, &lock, &happening)
        {
            let (lock, hall) = (Arc::clone(lock), hall.clone());
            let http = remote_http()?.with_timeout(lock::LIMIT);
            let rig = voice::Rig {
                plan: voice::plan::asked(http, cfg.events.clone()),
                plan_every: voice::PLAN,
                lom,
                listen: Arc::clone(listen),
                sets: Arc::clone(&sets),
                lock: Box::new(move || lock.view()),
                hall: Box::new(move || hall.borrow().kind),
                events: events.clone(),
                router: router_tx.clone(),
            };
            voice = Some(voice::spawn(cfg.clone(), &config.data_dir, rig)?);
        }
        // The recording of the band's mix (#320): its thread, its task and the
        // router's tick for it.
        let mut review = None;
        let mut review_task = None;
        if let (Some((cfg, heard)), Some(listen)) = (review_heard, &listen) {
            let (state, task) =
                review::spawn(cfg, Arc::clone(listen), sets, events.clone(), heard)?;
            tasks.push(tokio::spawn(router::review_ticks(
                router_tx.clone(),
                review::TICK,
            )));
            review = Some(state);
            review_task = Some(task);
        }
        // Claps from the surface (#220): the device's hello on 127.0.0.1
        // (a port taken is recorded and the hub runs on), and the tick that
        // sends it its words again.
        if config.claps.port != 0
            && let Ok((_, task)) = claps_udp::spawn(config.claps.port, router_tx.clone())
        {
            tasks.push(task);
        }
        if config.claps.device_port != 0 {
            tasks.push(tokio::spawn(claps_udp::ticks(router_tx.clone())));
        }
        if lufs_ticks_due(config.lufs.port, &linked) {
            tasks.push(tokio::spawn(router::lufs_ticks(
                router_tx.clone(),
                router::LUFS_TICK,
            )));
        }
        if let Some(switcher) = switcher {
            tasks.push(tokio::spawn(switcher.run(smixer::CHECK_EVERY)));
            tasks.push(tokio::spawn(smixer::follow::watch(
                config.data_dir.clone(),
                remote_http()?.with_timeout(smixer::follow::LIMIT),
                follow.clone(),
                events.clone(),
                smixer::follow::EVERY,
            )));
        }
        // `script missing` (#184 PR D): Live running without its script.
        tasks.push(tokio::spawn(script_watch::watch(
            live.values().cloned().collect(),
            router_tx.clone(),
            script_watch::live_running,
            script_watch::CHECK_EVERY,
        )));
        // The layout file is read before the hub serves: a request right
        // after the start finds it (a 503 `NO_LAYOUT` until the poll task's
        // first tick ran, on a loaded box), and the router gets it first.
        layout_check(&layout, &router_tx);
        tasks.push(tokio::spawn(poll_layout(
            Arc::clone(&layout),
            router_tx.clone(),
            Duration::from_millis(config.layout_poll_ms),
        )));
        let trusted_hosts = config.trusted_hosts();
        let (companion, companion_task) = companion.unzip();
        Ok(Self(Arc::new(HubInner {
            config,
            login,
            layout,
            access,
            page_policy: policy,
            policy_rev: revision,
            deny_lines: access::DenyLines::default(),
            ableset,
            sites,
            presenter,
            presenter_switches: Mutex::new(presenter_switches),
            remote,
            trusted_hosts,
            https: std::sync::OnceLock::new(),
            reports: client_report::Reports::default(),
            events,
            lufs_history,
            trims,
            review_view,
            usage,
            companion,
            companion_task: Mutex::new(companion_task),
            pictures,
            eq,
            lufs,
            link,
            listen,
            review,
            follow,
            review_task: Mutex::new(review_task),
            plugwin,
            live,
            router: router_tx,
            automation,
            stream_proof_token,
            happening_token,
            happening,
            lock,
            voice,
            happening_refusals: Mutex::new(ration::Ration::default()),
            scene_refusals: Mutex::new(ration::Ration::default()),
            stream_proofs: stream_proof::StreamProofs::default(),
            next_client: AtomicU64::new(1),
            tasks: Mutex::new(tasks),
        })))
    }
}

/// The event sink of one Live instance's task: everything to the router,
/// but a linked instance's LUFS datagrams (#184), which go through the
/// hub's LUFS parser and a bound of their own (`linked`) as the listener's
/// do; without `linked` (a local instance) they are dropped.
pub fn live_events(
    tx: mpsc::UnboundedSender<RouterMsg>,
    linked: Option<Arc<lufs_udp::LinkedLufs>>,
) -> Events {
    Arc::new(move |name: &str, event: LiveEvent| match event {
        LiveEvent::Lufs { osc } => {
            if let Some(linked) = &linked {
                linked.take(&osc, std::time::Instant::now());
            }
        }
        event => {
            let _ = tx.send(RouterMsg::Live {
                instance: name.to_string(),
                event,
            });
        }
    })
}

/// The Live set's name of `instance` in `live` as its script told it; none
/// while unknown or empty (Listen's [`listen::SetNames`]).
pub fn set_name_of(live: &BTreeMap<String, LiveHandle>, instance: &str) -> Option<String> {
    live.get(instance)
        .map(|live| live.snapshot().info.set_name)
        .filter(|name| !name.is_empty())
}

/// Whether the LUFS rule's tick runs: a listener of its own, or a linked
/// instance whose readings come over its link (#184).
pub fn lufs_ticks_due(port: u16, linked: &std::collections::BTreeSet<String>) -> bool {
    port != 0 || !linked.is_empty()
}

/// The window backend of `[eq]` (#71 PR E): none when it is `off`; the
/// simulated one records into the data folder (`eq-sim.jsonl`, the E2E
/// harness's `/sim/eq`) and keeps Pro-Q's undo history from the start (PR
/// P2a: its pictures show a grey ↶, which a band or a drag lights, so a
/// page's undo reads and taps it as on the PC).
fn plugwin_backend(config: &Config) -> anyhow::Result<Option<Box<dyn plugwin::Backend>>> {
    match config.eq_backend() {
        config::EqBackend::Off => Ok(None),
        config::EqBackend::Sim => {
            let file = config.data_dir.join(plugwin::sim::RECORD_FILE);
            let (sim, handle) = plugwin::sim::Sim::new(Some(file));
            handle.undo_history(0);
            Ok(Some(Box::new(sim)))
        }
        config::EqBackend::Windows => windows_backend(config.eq_capture()).map(Some),
    }
}

#[cfg(windows)]
use crate::plugwin::win::hub_backend as windows_backend;

#[cfg(not(windows))]
fn windows_backend(_capture: config::Capture) -> anyhow::Result<Box<dyn plugwin::Backend>> {
    anyhow::bail!("[eq] backend \"windows\" runs on Windows only")
}

/// The Access gate of `cfg` with its key refresher among `tasks`; none
/// without a config (internet requests are then refused).
fn access_gate(
    cfg: Option<&config::AccessCfg>,
    tasks: &mut Vec<JoinHandle<()>>,
) -> anyhow::Result<Option<Arc<AccessGate>>> {
    let Some(cfg) = cfg else {
        return Ok(None);
    };
    let gate = AccessGate::new(cfg, remote_http()?);
    tasks.push(gate.spawn_refresher());
    Ok(Some(gate))
}

/// The HTTP client of the remote-access tasks, on rustls with ring.
fn remote_http() -> anyhow::Result<http_client::HttpClient> {
    // The crypto provider for a client that takes the process default (the
    // platform verifier's); ignored when already set.
    let _ = rustls::crypto::ring::default_provider().install_default();
    http_client::HttpClient::new()
}

/// Reads the layout file once: a new layout goes to the router. `false`
/// when the router is gone.
fn layout_check(layout: &LayoutStore, router: &mpsc::UnboundedSender<RouterMsg>) -> bool {
    let Some(rev) = layout.poll() else {
        return true;
    };
    let (served, stage_ctrl) = layout.served();
    router
        .send(router::layout_msg(rev, served.as_deref(), stage_ctrl))
        .is_ok()
}

/// Checks the layout file every `period`; a new layout goes to the router,
/// and the router reads `sectors.json` (#148), `colors.json` (#164) and
/// `mute_alarms.json` (#188) and `mute_guards.json` (#203) again.
async fn poll_layout(
    layout: Arc<LayoutStore>,
    router: mpsc::UnboundedSender<RouterMsg>,
    period: Duration,
) {
    let mut tick = tokio::time::interval(period);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tick.tick().await;
        if !layout_check(&layout, &router) {
            return;
        }
        // The fader sectors' file rides the same tick (#148).
        if router.send(RouterMsg::SectorsPoll).is_err() {
            return;
        }
        // So does the strips' colours' file (#164).
        if router.send(RouterMsg::ColorsPoll).is_err() {
            return;
        }
        // And the mute alarm's marks' file (#188).
        if router.send(RouterMsg::MuteAlarmsPoll).is_err() {
            return;
        }
        // And the mute guard's (#203).
        if router.send(RouterMsg::MuteGuardsPoll).is_err() {
            return;
        }
        // And the scene rules' (#207).
        if router.send(RouterMsg::ScenesPoll).is_err() {
            return;
        }
    }
}

/// The Stream Deck's clock (#52): a tick to the router every `period`.
async fn deck_ticks(router: mpsc::UnboundedSender<RouterMsg>, period: Duration) {
    let mut tick = tokio::time::interval(period);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tick.tick().await;
        if router.send(RouterMsg::Tick).is_err() {
            return;
        }
    }
}

/// Half a request head sent on `stream`, which must then close after about
/// `bound` (a listener's head bound, #90 follow-up 5), within 5 s (tests).
#[cfg(test)]
pub(crate) async fn closes_half_a_head<S>(mut stream: S, bound: Duration)
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    stream
        .write_all(b"GET / HTTP/1.1\r\nHost: x\r\n")
        .await
        .unwrap();
    stream.flush().await.unwrap();
    let started = std::time::Instant::now();
    let mut rest = Vec::new();
    // A TLS peer may end without close_notify: any end is the close.
    let closed = tokio::time::timeout(Duration::from_secs(5), stream.read_to_end(&mut rest));
    assert!(closed.await.is_ok(), "the connection stayed open");
    let after = started.elapsed();
    assert!(
        after >= bound * 2 / 3,
        "closed after {after:?}, before the bound"
    );
}

/// A hub on `dir` with no instances (tests).
#[cfg(test)]
pub(crate) fn test_hub(dir: &std::path::Path) -> Hub {
    let mut config = Config::defaults(dir);
    config.instances.clear();
    Hub::start(config).expect("a test hub")
}

/// The Content-Security-Policy the hub of `config` sends with its pages:
/// [`page_csp`] of `[ableset]`'s name and the `[tls]` port (#90) and
/// `[iem]`'s origin (#166).
pub fn page_policy(config: &Config) -> String {
    let framed = config.ableset.as_ref().zip(config.tls.as_ref());
    let iem = config.iem.as_ref().and_then(config::IemCfg::origin);
    page_csp(
        framed.map(|(a, tls)| (a.name.as_str(), tls.port)),
        iem.as_deref(),
        config.presenter.is_some(),
    )
}

/// The revision of a page policy (#90): its FNV-1a hash in 16 hex digits
/// (as a key image's identity, `deck::img_hash`). A page keeps the one it
/// loaded with (the hub writes it into the `index.html` it serves,
/// `routes::with_policy`) and reloads when a hello names another: a restart
/// with `[ableset]` or `[iem]` added or removed changes it, one with the same
/// policy never does.
pub fn policy_rev(policy: &str) -> String {
    deck::img_hash(policy)
}

/// fohmixer's own Content-Security-Policy: WASM + inline scripts (Trunk's
/// loader) and inline styles (Leptos); connections to this server only (the
/// client WebSocket is same-origin, which 'self' covers); images may also be
/// the page's own blobs (a Pro-Q 4 card's last picture, which only the
/// engineer's login is given, #71). With `[ableset]` (#90; `framed`: its name and the `[tls]`
/// port) AbleSet's origins may be framed and probed as an image. With
/// `[iem]` (#166; `iem`: its page's origin) that origin may be framed: it is
/// fohmixer's own page saying what it frames, nothing of iemmixer's answers.
/// With `[presenter]` (#90) the page may frame its own origin (`'self'`):
/// Presenter's stage page on the hub's own paths (`presenter.rs`).
pub fn page_csp(framed: Option<(&str, u16)>, iem: Option<&str>, presenter: bool) -> String {
    let ableset = framed.map(|(name, port)| ableset::https_origins(name, port));
    let img = ableset
        .as_ref()
        .map(|origins| format!(" {origins}"))
        .unwrap_or_default();
    let own = presenter.then_some("'self'");
    let frames: Vec<&str> = own
        .into_iter()
        .chain(ableset.as_deref())
        .chain(iem)
        .collect();
    let frame = if frames.is_empty() {
        String::new()
    } else {
        format!("; frame-src {}", frames.join(" "))
    };
    format!(
        "default-src 'self'; script-src 'self' 'unsafe-inline' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; connect-src 'self'; img-src 'self' data: blob:{img}; font-src 'self'{frame}"
    )
}

/// The HTTP application: API and static routes behind the security headers,
/// the host check (DNS rebinding), the redirect to HTTPS (`redirect`, the
/// plain-HTTP listener only) and the Access check (`access.rs`), in that
/// order, in front of every route. No CORS layer: the UI is always loaded
/// from this server, so its requests are same-origin; a foreign page gets
/// no `Access-Control-Allow-Origin` and cannot read API responses. With
/// `[ableset]` (#90) a request for AbleSet's name goes to its own router
/// before any of that (`ableset::dispatch`), and one for a `[sites]` name
/// (#317) to its app before that (`sites::dispatch`).
fn router(hub: Hub, redirect: bool) -> Router {
    let x_frame_options = SetResponseHeaderLayer::overriding(
        HeaderName::from_static("x-frame-options"),
        HeaderValue::from_static("DENY"),
    );
    let x_content_type_options = SetResponseHeaderLayer::overriding(
        HeaderName::from_static("x-content-type-options"),
        HeaderValue::from_static("nosniff"),
    );
    let referrer_policy = SetResponseHeaderLayer::overriding(
        HeaderName::from_static("referrer-policy"),
        HeaderValue::from_static("strict-origin-when-cross-origin"),
    );
    let csp = SetResponseHeaderLayer::overriding(
        HeaderName::from_static("content-security-policy"),
        HeaderValue::from_str(&hub.page_policy).expect("a policy of DNS names is a header value"),
    );

    let check_host = axum::middleware::from_fn_with_state(hub.clone(), routes::check_host);
    let guard = access::Guard {
        gate: hub.access.clone(),
        lines: hub.deny_lines.clone(),
    };
    let access = axum::middleware::from_fn_with_state(guard, access::middleware);
    let mut app = Router::new()
        .merge(routes::api_routes(hub.clone()))
        .merge(routes::static_routes())
        .layer(access);
    if redirect {
        app = app.layer(axum::middleware::from_fn_with_state(
            hub.clone(),
            routes::https_redirect,
        ));
    }
    let app = app
        .layer(check_host)
        .layer(x_frame_options)
        .layer(x_content_type_options)
        .layer(referrer_policy)
        .layer(csp)
        .with_state(hub.clone());
    // Presenter's stage page (#90): its paths go to its own router (its
    // host check, redirect and Access check, its framing) before any of
    // fohmixer's own layers.
    let app = match hub.presenter.clone() {
        Some(site) => {
            let to = presenter::Dispatch {
                router: presenter::router(site, hub.clone(), redirect),
            };
            app.layer(axum::middleware::from_fn_with_state(
                to,
                presenter::dispatch,
            ))
        }
        None => app,
    };
    let app = match hub.ableset.clone() {
        Some(site) => {
            let redirect = if redirect { Some(hub.clone()) } else { None };
            let to = ableset::Dispatch {
                name: site.name.clone(),
                router: ableset::router(site, redirect),
            };
            app.layer(axum::middleware::from_fn_with_state(to, ableset::dispatch))
        }
        None => app,
    };
    if hub.sites.is_empty() {
        return app;
    }
    let to = hub.sites.routers(redirect.then_some(&hub));
    app.layer(axum::middleware::from_fn_with_state(to, sites::dispatch))
}

/// The plain-HTTP listener's application: [`router`] with the redirect of
/// the public name to HTTPS (`[tls] redirect_http`).
pub fn app_router(hub: Hub) -> Router {
    router(hub, true)
}

/// The HTTPS listener's application: [`router`] without the redirect.
pub fn https_router(hub: Hub) -> Router {
    router(hub, false)
}

/// What the log has when `RUST_LOG` is not set (or cannot be read): the hub's lines and those of the shared parts it runs on, that a
/// person looks for after a service: who logged in, the certificate, the
/// way to a mixer, and what a page listens to with.
pub const DEFAULT_LOG_FILTER: &str = "wstack_log=info,wstack_listen=info,wstack_login=info,wstack_https=info,wstack_mixer=info,fohmixer_hub=info";

/// Begins the hub's log (#380): `<data>/logs/fohmixer-hub.<day>.log`, 30 days
/// of them, and a panic is in it too. A hub that cannot write there runs all
/// the same, and its log goes to the standard error.
///
/// # Errors
///
/// It cannot go there either.
pub fn begin_log(data: &std::path::Path) -> std::io::Result<wstack_log::Log> {
    let version = fohmixer_proto::full_version();
    let begin = |folder| wstack_log::start("fohmixer-hub", &version, folder, DEFAULT_LOG_FILTER);
    let folder = data.join("logs");
    begin(Some(folder.as_path())).or_else(|why| {
        let log = begin(None)?;
        tracing::error!(%why, "the log goes to the standard error");
        Ok(log)
    })
}

/// The HTTP port from the `PORT` environment value: `default` (the
/// config's) when it is not set, an error when it is not a port number.
pub fn port_from(value: Option<&str>, default: u16) -> anyhow::Result<u16> {
    match value {
        None => Ok(default),
        Some(text) => text
            .parse()
            .with_context(|| format!("PORT={text} is not a port number")),
    }
}

/// Serve the hub of `config` on `addr` until `stop` resolves (graceful stop,
/// as in iemmixer): `ready` gets the bound address once the listener is up
/// and the hub started; at the stop the clients' WebSockets close, the
/// listener closes at once (the port is free), idle connections close, open
/// requests get up to [`STOP_DRAIN`] to finish, the Stream Deck's Companion
/// task gets up to [`COMPANION_STOP_WAIT`] to remove the device (#52), the
/// Pro-Q 4 window worker up to [`plugwin::STOP_WAIT`] to hand its windows
/// back (#71), AbleSet's WebSocket tunnels up to [`ableset::CLOSED_WAIT`]
/// to close and record it (#90), and it returns `Ok`.
///
/// With `[tls]` the HTTPS listener binds `addr`'s IP on its port next to
/// it, shows the certificate it keeps or gets the first one (`https.rs`), and
/// stops with the HTTP listener. A port it cannot bind
/// never stops plain HTTP (the emergency path): the error is in
/// `/api/status` and the bind is tried again every [`HTTPS_BIND_RETRY`].
pub async fn serve_until<F>(
    addr: SocketAddr,
    config: Config,
    ready: oneshot::Sender<SocketAddr>,
    stop: F,
) -> anyhow::Result<()>
where
    F: Future<Output = ()> + Send + 'static,
{
    serve_bounded(addr, config, ready, stop, HEADER_READ).await
}

/// [`serve_until`] with `header_read` as its listener's request-head bound
/// (#90 follow-up 5: a test proves the listener applies it itself).
pub(crate) async fn serve_bounded<F>(
    addr: SocketAddr,
    config: Config,
    ready: oneshot::Sender<SocketAddr>,
    stop: F,
    header_read: Duration,
) -> anyhow::Result<()>
where
    F: Future<Output = ()> + Send + 'static,
{
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .with_context(|| format!("binding {addr}"))?;
    let local = listener.local_addr().context("reading the bound address")?;
    let https_at = config
        .tls
        .as_ref()
        .map(|tls| SocketAddr::new(addr.ip(), tls.port));
    let hub = Hub::start(config).context("starting the hub")?;
    if let Some(at) = https_at {
        start_https(&hub, at, HTTPS_BIND_RETRY);
    }
    start_link(&hub, ableset::link::PERIOD);
    start_presenter(&hub);
    tracing::info!(
        addr = %local,
        version = %fohmixer_proto::full_version(),
        git_hash = fohmixer_proto::git_hash(),
        branch = fohmixer_proto::git_branch(),
        "HTTP server listening"
    );
    // Signal readiness AFTER a successful bind. Nobody waiting is fine (the
    // binary does not wait).
    if ready.send(local).is_err() {
        tracing::debug!("nobody waits for the ready signal");
    }

    // axum-server, as the HTTPS listener: its HTTP/1 settings can be set
    // (`http1_limits`; `axum::serve` takes none) and its failed accepts are
    // logged (`accept::Logged`). The stop closes the clients and the
    // listener; open requests get STOP_DRAIN.
    let handle: axum_server::Handle<accept::Peer> = axum_server::Handle::new();
    let server = accept::server(listener, header_read).handle(handle.clone());
    let serve =
        server.serve(app_router(hub.clone()).into_make_service_with_connect_info::<SocketAddr>());
    tokio::pin!(serve);
    let ended = tokio::select! {
        result = &mut serve => Some(result),
        () = stop => {
            tracing::info!(
                drain_s = STOP_DRAIN.as_secs(),
                "stop requested: the clients close, the listener closes, open requests get the drain"
            );
            hub.voice_stopped().await;
            hub.stop();
            if let Some(https) = hub.https.get() {
                https.stop(STOP_DRAIN);
            }
            handle.graceful_shutdown(None);
            tokio::time::timeout(STOP_DRAIN, &mut serve).await.ok()
        }
    };
    match ended {
        Some(result) => result.context("serving HTTP")?,
        None => tracing::warn!(
            drain_s = STOP_DRAIN.as_secs(),
            "HTTP requests still open after the drain: stopping without them"
        ),
    }
    hub.voice_stopped().await;
    hub.stop();
    tracing::info!("HTTP server stopped");
    hub.companion_stopped().await;
    hub.review_stopped().await;
    hub.plugwin_stopped().await;
    hub.ableset_closed().await;
    hub.sites_closed().await;
    hub.presenter_closed().await;
    if let Some(https) = hub.https.get() {
        // It took the stop with the HTTP server and ends its connections
        // STOP_DRAIN after it; this bound is only the backstop.
        https.stop(STOP_DRAIN);
        if let Some(warning) = https_drain_warning(https.stopped(STOP_DRAIN).await) {
            tracing::warn!("{warning}");
        }
    }
    Ok(())
}

/// The warning when the window worker had not ended within the stop's wait
/// (`ended`: whether it had).
fn plugwin_stop_warning(ended: bool) -> Option<&'static str> {
    (!ended).then_some("the plug-in window worker did not end within the stop's wait")
}

/// The warning when AbleSet's tunnels had not all ended within the stop's
/// wait (`ended`: whether they had).
fn tunnels_warning(ended: bool) -> Option<&'static str> {
    (!ended).then_some("AbleSet's WebSocket tunnels did not all end within the stop's wait")
}

/// The warning when the `[sites]` names' tunnels had not all ended within
/// the stop's wait (`ended`: whether they had).
fn sites_warning(ended: bool) -> Option<&'static str> {
    (!ended).then_some("the sites' WebSocket tunnels did not all end within the stop's wait")
}

/// The warning when Presenter's stage sockets had not all ended within the
/// stop's wait (`ended`: whether they had).
fn presenter_warning(ended: bool) -> Option<&'static str> {
    (!ended).then_some("Presenter's stage sockets did not all end within the stop's wait")
}

/// Presenter's link (#90): with `[presenter]`, the served hub follows
/// Presenter (`presenter::link::follow`) and carries the pages' switches
/// (`presenter::link::switches`), both through the router. A hub only built
/// (`Hub::start`, the router tests) never talks to Presenter by itself.
fn start_presenter(hub: &Hub) {
    let Some(site) = &hub.presenter else {
        return;
    };
    let api = presenter::link::Api::new(&site.base);
    let router = hub.router.clone();
    let follow = presenter::link::follow(Arc::clone(site), api.clone(), move |event| {
        let _ = router.send(RouterMsg::PresenterLink { event });
    });
    hub.add_task(tokio::spawn(follow));
    let requests = hub
        .presenter_switches
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take();
    if let Some(requests) = requests {
        let router = hub.router.clone();
        let switches = presenter::link::switches(api, requests, move |(request, result, ms)| {
            let _ = router.send(RouterMsg::PresenterSwitched {
                client: request.client,
                seq: request.seq,
                code: request.code,
                from: request.from,
                result,
                ms,
            });
        });
        hub.add_task(tokio::spawn(switches));
    }
}

/// The warning when the HTTPS listener had not ended within the backstop
/// after the stop (`ended`: whether it had).
fn https_drain_warning(ended: bool) -> Option<&'static str> {
    (!ended).then_some("HTTPS requests still open after the drain: stopping without them")
}

/// AbleSet's link (#90 B3): with `[ableset]`, the served hub reads AbleSet's
/// index every `period` (`ableset::link::watch`), each change going to every
/// page through the router. It starts with the listeners, as the
/// certificates do: a hub only built (`Hub::start`, the router tests) never
/// reads AbleSet by itself.
fn start_link(hub: &Hub, period: Duration) {
    let (Some(site), Some(cfg)) = (&hub.ableset, &hub.config.ableset) else {
        return;
    };
    let router = hub.router.clone();
    let watch = ableset::link::watch(
        Arc::clone(site),
        ableset::link::client(period),
        format!("{}/", cfg.upstream),
        period,
        move |online| {
            let _ = router.send(RouterMsg::AbleSetLink { online });
        },
    );
    hub.add_task(tokio::spawn(watch));
}

/// How often an HTTPS port that could not be bound is tried again.
pub const HTTPS_BIND_RETRY: Duration = Duration::from_secs(60);

/// The HTTPS listener on `at`: bound now when the port is free, else the bind
/// error is recorded for `/api/status` and the bind is tried again every
/// `retry` in the background, until it works or the hub stops.
fn start_https(hub: &Hub, at: SocketAddr, retry: Duration) {
    if let Err(why) = bind_https(hub, at) {
        tracing::error!(
            "{why}: plain HTTP serves; the bind is tried again every {} s",
            retry.as_secs()
        );
        hub.remote.set_bind_error(Some(why));
        let hub_again = hub.clone();
        hub.add_task(tokio::spawn(async move {
            loop {
                tokio::time::sleep(retry).await;
                match bind_https(&hub_again, at) {
                    Ok(()) => return,
                    Err(why) => hub_again.remote.set_bind_error(Some(why)),
                }
            }
        }));
    }
}

/// Binds the HTTPS listener on `at` and serves the hub's names on it. Their
/// certificates are kept good only from then on: without the port they help
/// nobody.
fn bind_https(hub: &Hub, at: SocketAddr) -> Result<(), String> {
    let listener = Https::listen(at).map_err(|e| format!("binding HTTPS {at}: {e}"))?;
    let certificates = https::certificates(&hub.config, &hub.remote);
    let app = https_router(hub.clone());
    let https = Https::serve(listener, app, certificates, HEADER_READ)
        .map_err(|e| format!("the HTTPS listener: {e}"))?;
    tracing::info!(addr = %https.addr(), "HTTPS listener bound");
    let _ = hub.https.set(Arc::new(https));
    hub.remote.set_bind_error(None);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lufs_datagram() -> Vec<u8> {
        use fohmixer_proto::lufs::wire::{DeviceKind, Reading, encode};
        encode(&Reading {
            kind: DeviceKind::Lufs,
            device: 7,
            version: "v1.42.0".to_string(),
            parents: ["Ambience", "MBC", "-", "-"].map(str::to_string),
            first: -230,
            second: -230,
            port: None,
        })
    }

    #[test]
    fn a_lufs_event_reaches_the_router_as_a_reading() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let counters = Arc::new(lufs_udp::Counters::default());
        let (events_log, _records) = EventLog::channel(8);
        let linked = Arc::new(lufs_udp::LinkedLufs::new(
            Arc::clone(&counters),
            events_log,
            tx.clone(),
        ));
        let events = live_events(tx.clone(), Some(linked));
        events(
            "mbc",
            LiveEvent::Lufs {
                osc: lufs_datagram(),
            },
        );
        match rx.try_recv() {
            Ok(RouterMsg::Lufs { reading }) => {
                assert_eq!(reading.device, 7);
                assert_eq!(reading.parents[0], "Ambience");
            }
            _ => panic!("no reading"),
        }
        assert_eq!(counters.status().taken, 1, "counted as the listener's");
        events("mbc", LiveEvent::Disconnected);
        assert!(matches!(
            rx.try_recv(),
            Ok(RouterMsg::Live { instance, event: LiveEvent::Disconnected }) if instance == "mbc"
        ));
        // A local instance has no link: a LUFS frame from it goes nowhere.
        let local = live_events(tx, None);
        local(
            "band",
            LiveEvent::Lufs {
                osc: lufs_datagram(),
            },
        );
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn the_lufs_tick_runs_for_a_listener_or_a_linked_instance() {
        let none = std::collections::BTreeSet::new();
        let mbc = std::collections::BTreeSet::from(["mbc".to_string()]);
        assert!(lufs_ticks_due(39110, &none));
        assert!(lufs_ticks_due(0, &mbc));
        assert!(lufs_ticks_due(39110, &mbc));
        assert!(!lufs_ticks_due(0, &none));
    }

    #[test]
    fn the_port_defaults_to_the_configured_one() {
        assert_eq!(port_from(None, 8480).unwrap(), 8480);
        assert_eq!(port_from(None, 9100).unwrap(), 9100);
        assert_eq!(DEFAULT_PORT, 8480);
    }

    #[test]
    fn the_port_comes_from_the_environment_value() {
        assert_eq!(port_from(Some("9000"), 8480).unwrap(), 9000);
        assert_eq!(port_from(Some("0"), 8480).unwrap(), 0);
    }

    #[test]
    fn a_bad_port_is_an_error_naming_it() {
        for bad in ["", "http", "65536", "-1"] {
            let error = port_from(Some(bad), 8480).unwrap_err();
            assert_eq!(
                error.to_string(),
                format!("PORT={bad} is not a port number")
            );
        }
    }

    #[test]
    fn atomic_write_replaces_the_whole_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        atomic_write(&path, "first").unwrap();
        atomic_write(&path, "second").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "second");
        let names = std::fs::read_dir(dir.path()).unwrap().count();
        assert_eq!(names, 1, "nothing is left beside it");
    }

    #[tokio::test]
    async fn a_taken_https_port_is_bound_again_once_it_is_free() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config::defaults(dir.path());
        config.instances.clear();
        config.tls = Some(config::TlsCfg {
            name: "foh.example.org".into(),
            port: 0,
            redirect_http: true,
        });
        let hub = Hub::start(config.clone()).unwrap();
        let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = taken.local_addr().unwrap();
        start_https(&hub, at, Duration::from_millis(50));
        assert!(hub.https.get().is_none());
        let status = hub.remote.snapshot(&config, None, 0).https.unwrap();
        let why = status.bind_error.unwrap();
        assert!(why.starts_with(&format!("binding HTTPS {at}: ")), "{why}");
        assert!(!status.bound);
        drop(taken);
        for _ in 0..200 {
            if hub.https.get().is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        let https = hub.https.get().expect("bound once the port is free");
        assert_eq!(https.addr(), at);
        let status = hub.remote.snapshot(&config, Some(https), 0).https.unwrap();
        assert_eq!((status.bound, status.bind_error), (true, None));
        hub.stop();
    }

    #[tokio::test]
    async fn the_listener_keeps_a_certificate_for_each_name_and_the_status_says_how_it_stands() {
        let dir = tempfile::tempdir().unwrap();
        let text = "http_port = 1\n[tls]\nname = \"foh.example.org\"\nport = 2\n\
                    [ableset]\nname = \"ableset.example.org\"\n[sites]\n\
                    \"mixer.example.org\" = \"http://127.0.0.1:8490\"\n";
        let mut config = Config::parse(text, dir.path()).unwrap();
        config.instances.clear();
        // Without a token nobody is asked for anything, and each name says so.
        let end = test_certs::TestCa::new().keep(&config, "ableset.example.org") as i64;
        let hub = Hub::start(config).unwrap();
        start_https(&hub, "127.0.0.1:0".parse().unwrap(), HTTPS_BIND_RETRY);
        let status = || async {
            let status = hub.status().await;
            let (tls, ableset) = (status.remote.https.unwrap(), status.ableset.unwrap());
            assert!(tls.bound);
            [tls.cert, ableset.cert, status.sites[0].cert.clone()]
        };
        let expected =
            |cert: &fohmixer_proto::client::CertStatus| (cert.serving, cert.error.clone());
        let no_token = (false, Some(https::NO_TOKEN.to_string()));
        let wanted = [no_token.clone(), (true, None), no_token];
        for _ in 0..200 {
            if status().await.each_ref().map(expected) == wanted {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        let told = status().await;
        assert_eq!(told.each_ref().map(expected), wanted);
        assert_eq!((told[0].not_after, told[1].not_after), (None, Some(end)));
        // Only the name whose certificate is there is worth sending anybody to.
        let port = hub.https.get().map(|https| https.addr().port());
        assert!(port.is_some());
        let names = [
            "foh.example.org",
            "ableset.example.org",
            "mixer.example.org",
        ];
        assert_eq!(names.map(|name| hub.https_port(name)), [None, port, None]);
        hub.stop();
    }

    #[test]
    fn the_page_may_frame_ablesets_origins_only_with_ableset() {
        let today = "default-src 'self'; script-src 'self' 'unsafe-inline' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; connect-src 'self'; img-src 'self' data: blob:; font-src 'self'";
        assert_eq!(page_csp(None, None, false), today);
        assert_eq!(
            page_csp(Some(("ableset.example.org", 8443)), None, false),
            "default-src 'self'; script-src 'self' 'unsafe-inline' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; connect-src 'self'; \
             img-src 'self' data: blob: https://ableset.example.org https://ableset.example.org:8443; font-src 'self'; \
             frame-src https://ableset.example.org https://ableset.example.org:8443"
        );
    }

    #[test]
    fn the_page_may_frame_iemmixers_origin_only_with_iem_and_probes_nothing_there() {
        // #166: without it `default-src 'self'` refuses the frame. It is no
        // image source: the IEM tab probes nothing.
        assert_eq!(
            page_csp(None, Some("https://iem.example.org:8443"), false),
            "default-src 'self'; script-src 'self' 'unsafe-inline' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; connect-src 'self'; \
             img-src 'self' data: blob:; font-src 'self'; frame-src https://iem.example.org:8443"
        );
        assert_eq!(
            page_csp(
                Some(("ableset.example.org", 443)),
                Some("https://iem.example.org"),
                false
            ),
            "default-src 'self'; script-src 'self' 'unsafe-inline' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; connect-src 'self'; \
             img-src 'self' data: blob: https://ableset.example.org; font-src 'self'; \
             frame-src https://ableset.example.org https://iem.example.org"
        );
        let data = std::path::Path::new("data");
        let config = |text: &str| Config::parse(text, data).unwrap();
        let with = "[iem]\nurl = \"https://iem.example.org:8443/mix\"\n";
        let policy = page_policy(&config(with));
        assert_eq!(
            policy,
            page_csp(None, Some("https://iem.example.org:8443"), false)
        );
        // A page open across a restart that adds it reloads for the frame.
        assert_ne!(policy_rev(&policy), policy_rev(&page_policy(&config(""))));
    }

    #[test]
    fn the_page_may_frame_its_own_origin_only_with_presenter() {
        // #90: Presenter's stage page is on the hub's own paths, so the
        // frame is 'self', first, beside the other frames.
        assert_eq!(
            page_csp(None, None, true),
            "default-src 'self'; script-src 'self' 'unsafe-inline' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; connect-src 'self'; \
             img-src 'self' data: blob:; font-src 'self'; frame-src 'self'"
        );
        assert_eq!(
            page_csp(None, Some("https://iem.example.org"), true),
            "default-src 'self'; script-src 'self' 'unsafe-inline' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; connect-src 'self'; \
             img-src 'self' data: blob:; font-src 'self'; frame-src 'self' https://iem.example.org"
        );
        let data = std::path::Path::new("data");
        let config = |text: &str| Config::parse(text, data).unwrap();
        let with = "[presenter]\nurl = \"http://10.0.0.9:8080\"\n";
        let policy = page_policy(&config(with));
        assert_eq!(policy, page_csp(None, None, true));
        // A page open across a restart that adds it reloads for the frame.
        assert_ne!(policy_rev(&policy), policy_rev(&page_policy(&config(""))));
    }

    #[test]
    fn the_page_policys_revision_changes_with_ableset_and_only_with_the_policy() {
        // #90: a page reloads when the hello names another revision than
        // the one it loaded with, and only then.
        let data = std::path::Path::new("data");
        let config = |text: &str| Config::parse(text, data).unwrap();
        let tls = "[tls]\nname = \"foh.example.org\"\nport = 8443\n";
        let ableset = |port: u16, title: &str| {
            format!(
                "[tls]\nname = \"foh.example.org\"\nport = {port}\n\
                 [ableset]\nname = \"ableset.example.org\"\ntitle = \"{title}\"\n"
            )
        };
        let with = ableset(8443, "AbleSet");
        // The policy is the page's CSP of the config.
        assert_eq!(page_policy(&config(tls)), page_csp(None, None, false));
        assert_eq!(page_policy(&config("")), page_csp(None, None, false));
        assert_eq!(
            page_policy(&config(&with)),
            page_csp(Some(("ableset.example.org", 8443)), None, false)
        );
        let rev = |text: &str| policy_rev(&page_policy(&config(text)));
        // The same config: the same revision, so a plain restart reloads nothing.
        assert_eq!(rev(tls), rev(tls));
        assert_eq!(rev(&with), rev(&with));
        // [ableset] added or removed: another one.
        assert_ne!(rev(tls), rev(&with));
        // So is another [tls] port under [ableset] (AbleSet's origins name it).
        assert_ne!(rev(&ableset(9443, "AbleSet")), rev(&with));
        // A change outside the policy is none.
        assert_eq!(rev(&ableset(8443, "Show")), rev(&with));
        assert_eq!(rev(""), rev(tls));
        // FNV-1a in 16 hex digits.
        assert_eq!(policy_rev(""), "cbf29ce484222325");
        assert_eq!(policy_rev("a"), "af63dc4c8601ec8c");
        assert_eq!(rev(tls).len(), 16);
    }

    #[test]
    fn only_an_https_listener_still_draining_is_warned_about() {
        assert_eq!(https_drain_warning(true), None);
        assert!(https_drain_warning(false).unwrap().contains("still open"));
    }

    #[test]
    fn only_ablesets_tunnels_still_open_are_warned_about() {
        assert_eq!(tunnels_warning(true), None);
        assert!(tunnels_warning(false).unwrap().contains("did not all end"));
        assert_eq!(sites_warning(true), None);
        assert!(sites_warning(false).unwrap().contains("did not all end"));
        assert_eq!(presenter_warning(true), None);
        assert!(
            presenter_warning(false)
                .unwrap()
                .contains("did not all end")
        );
    }

    #[test]
    fn only_a_window_worker_still_running_is_warned_about() {
        assert_eq!(plugwin_stop_warning(true), None);
        assert!(plugwin_stop_warning(false).unwrap().contains("did not end"));
    }

    #[tokio::test]
    async fn serve_until_bounds_a_request_head_on_its_own_listener() {
        // #90 follow-up 5: the listener serve_until makes applies the bound
        // itself (serve_until passes HEADER_READ to serve_bounded).
        assert_eq!(HEADER_READ, Duration::from_secs(120));
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config::defaults(dir.path());
        config.instances.clear();
        let (ready, at) = oneshot::channel();
        let (stop, stopped) = oneshot::channel::<()>();
        let bound = Duration::from_millis(300);
        let addr = "127.0.0.1:0".parse().unwrap();
        let stop_on = async move {
            let _ = stopped.await;
        };
        let served = tokio::spawn(serve_bounded(addr, config, ready, stop_on, bound));
        let at = at.await.unwrap();
        let page = tokio::net::TcpStream::connect(at).await.unwrap();
        closes_half_a_head(page, bound).await;
        stop.send(()).unwrap();
        served.await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn a_task_added_to_the_hub_ends_with_it() {
        let dir = tempfile::tempdir().unwrap();
        let hub = test_hub(dir.path());
        let (held, ended) = oneshot::channel::<()>();
        hub.add_task(tokio::spawn(async move {
            let _held = held;
            std::future::pending::<()>().await;
        }));
        hub.stop();
        // The task was aborted: it dropped its sender.
        tokio::time::timeout(Duration::from_secs(5), ended)
            .await
            .expect("the hub's stop ends its tasks")
            .unwrap_err();
    }

    #[tokio::test]
    async fn a_hub_hands_out_client_ids_and_stops_twice_quietly() {
        let dir = tempfile::tempdir().unwrap();
        let hub = test_hub(dir.path());
        assert_eq!(hub.next_client(), 1);
        assert_eq!(hub.next_client(), 2);
        assert!(hub.live("band").is_none());
        let status = hub.status().await;
        assert!(status.instances.is_empty());
        hub.stop();
        hub.stop();
        // After the stop the router is gone: the status still answers.
        let status = hub.status().await;
        assert_eq!(status.clients, 0);
    }

    #[tokio::test]
    async fn the_status_shows_the_routers_script_missing_of_an_offline_instance() {
        // #184 PR D: `/api/status` `instances[].script_missing` is the
        // router's verdict while the instance is offline.
        let dir = tempfile::tempdir().unwrap();
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = free.local_addr().unwrap().port();
        drop(free);
        let mut config = Config::defaults(dir.path());
        config.instances = vec![config::InstanceCfg {
            name: "mbc".into(),
            port,
            link: None,
            mixer: None,
        }];
        let hub = Hub::start(config).expect("a test hub");
        assert!(!hub.status().await.instances[0].script_missing);
        hub.route(RouterMsg::ScriptMissing {
            instance: "mbc".into(),
            missing: true,
        });
        let status = hub.status().await;
        assert_eq!(status.instances[0].name, "mbc");
        assert!(!status.instances[0].online);
        assert!(status.instances[0].script_missing);
        hub.stop();
    }

    #[tokio::test]
    async fn a_hub_that_can_play_in_the_hall_hears_its_clients_and_says_so() {
        for hall in [None, Some("Hall Play".to_string())] {
            let on = hall.is_some();
            let dir = tempfile::tempdir().unwrap();
            let mut config = Config::defaults(dir.path());
            config.instances.clear();
            config.companion = None;
            config.eq = Some(config::EqCfg {
                backend: Some(config::EqBackend::Off),
                capture: None,
            });
            config.review = Some(config::ReviewCfg {
                instance: "master".into(),
                track: "Band In".into(),
                path: Vec::new(),
                songs: "band".into(),
                folder: dir.path().join("review"),
                keep_days: 365,
                max_gb: 60,
                min_free_gb: 0,
                services: Vec::new(),
                backing: None,
                hall,
                hall_strip: None,
                unheard: Vec::new(),
            });
            let hub = Hub::start(config).unwrap();
            assert_eq!(hub.hears_clients(), on);
            assert_eq!(hub.status().await.hall.is_some(), on);
            hub.stop();
        }
    }

    #[tokio::test]
    async fn a_hub_hears_its_clients_only_for_the_stream_deck_or_the_eq_screen() {
        for (backend, on) in [
            (config::EqBackend::Off, false),
            (config::EqBackend::Sim, true),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let mut config = Config::defaults(dir.path());
            config.instances.clear();
            config.companion = None;
            config.eq = Some(config::EqCfg {
                backend: Some(backend),
                capture: None,
            });
            let hub = Hub::start(config).unwrap();
            assert_eq!((hub.eq, hub.hears_clients()), (on, on), "{backend:?}");
            hub.stop();
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn the_windows_window_backend_is_refused_off_windows() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config::defaults(dir.path());
        config.eq = Some(config::EqCfg {
            backend: Some(config::EqBackend::Windows),
            capture: None,
        });
        let refused = plugwin_backend(&config)
            .err()
            .expect("the Windows backend off Windows");
        assert!(
            refused.to_string().contains("runs on Windows only"),
            "{refused}"
        );
    }

    #[tokio::test]
    async fn a_started_hub_serves_its_layout_file_before_any_task_ran() {
        // The layout file is read in `Hub::start`, never only at the poll
        // task's first tick: `serve_bounded` reports ready and answers
        // requests right after the start, and a request before that tick
        // was a 503 `NO_LAYOUT` (two `markers::` host tests failed so on a
        // loaded box, their first `/api/layout` read). This test's runtime
        // has one thread and nothing here yields, so no spawned task has
        // run when the store is read.
        let dir = tempfile::tempdir().unwrap();
        let frame = serde_json::json!({
            "schema": 2,
            "default_page": "p",
            "pages": [{"id": "p", "title": "P", "rows": [{"sections": [
                {"kind": "group", "id": "vocals", "title": "VOCALS", "tags": "VOCALS"}
            ]}]}]
        });
        std::fs::write(dir.path().join("layout.json"), frame.to_string()).unwrap();
        let mut config = Config::defaults(dir.path());
        config.instances.clear();
        let hub = Hub::start(config).unwrap();
        let (rev, served) = hub.layout.current();
        assert_eq!(rev, 1);
        assert!(served.is_some(), "{:?}", hub.layout.error());
        hub.stop();
    }

    #[tokio::test]
    async fn the_stop_waits_for_the_window_worker_to_end() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config::defaults(dir.path());
        config.instances.clear();
        config.eq = Some(config::EqCfg {
            backend: Some(config::EqBackend::Sim),
            capture: None,
        });
        let hub = Hub::start(config).unwrap();
        let plugwin = hub
            .plugwin
            .clone()
            .expect("a hub with the screen has its worker");
        assert_eq!(plugwin.list().await, Ok(Vec::new()), "serving");
        hub.stop();
        hub.plugwin_stopped().await;
        // Its thread ended: nothing serves its channel any more.
        assert_eq!(plugwin.list().await, Err(plugwin::STOPPED.to_string()));
        assert!(plugwin.stopped().await);
        // A hub without the screen has nothing to wait for.
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config::defaults(dir.path());
        config.instances.clear();
        config.eq = Some(config::EqCfg {
            backend: Some(config::EqBackend::Off),
            capture: None,
        });
        let hub = Hub::start(config).unwrap();
        assert!(hub.plugwin.is_none());
        hub.stop();
        hub.plugwin_stopped().await;
    }

    #[tokio::test]
    async fn the_stop_waits_for_the_recordings_last_file() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config::defaults(dir.path());
        config.instances.clear();
        let hub = Hub::start(config).unwrap();
        let closed = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let done = Arc::clone(&closed);
        *hub.review_task.lock().unwrap() = Some(tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(200)).await;
            done.store(true, std::sync::atomic::Ordering::Relaxed);
        }));
        hub.stop();
        hub.review_stopped().await;
        assert!(closed.load(std::sync::atomic::Ordering::Relaxed));
        // A hub without the recording has nothing to wait for.
        hub.review_stopped().await;
    }

    #[tokio::test]
    async fn the_stop_waits_for_the_recording_of_the_voice() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config::defaults(dir.path());
        config.instances.clear();
        config.happening = Some(config::HappeningCfg {
            speech: Vec::new(),
            music: Vec::new(),
            songs: "band".into(),
        });
        config.lock = Some(config::LockCfg {
            url: "https://127.0.0.1:1".into(),
            who: "test".into(),
            sets: Vec::new(),
        });
        config.voice = Some(config::VoiceCfg {
            instance: "master".into(),
            mics: vec![config::MicCfg {
                instance: "master".into(),
                track: "Voice In".into(),
                strip: None,
            }],
            folder: dir.path().join("voice"),
            min_free_gb: 0,
            events: "https://127.0.0.1:1".into(),
            silence: vec![config::SilenceCfg {
                anchor: fohmixer_proto::layout::Anchor::Return { name: "PA".into() },
                path: None,
            }],
        });
        let hub = Hub::start(config).unwrap();
        let voice = hub.voice.clone().expect("a hub with [voice] has the task");
        let press = fohmixer_proto::voice::VoicePress::Stop;
        assert!(voice.press(press).await.is_some(), "the task runs");
        hub.voice_stopped().await;
        assert_eq!(voice.press(press).await, None, "it is over");
        hub.stop();
        // Asked once more there is nothing to wait for.
        hub.voice_stopped().await;
    }

    #[tokio::test]
    async fn the_stop_waits_for_the_companion_task_to_remove_its_device() {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config::defaults(dir.path());
        config.instances.clear();
        config.companion = Some(config::CompanionCfg {
            host: "127.0.0.1".into(),
            port,
            columns: 8,
            rows: 4,
            bitmap_px: 72,
            title: "Stream Deck".into(),
        });
        let hub = Hub::start(config).unwrap();
        let (socket, _) = listener.accept().await.unwrap();
        let (read, mut write) = socket.into_split();
        write
            .write_all(b"BEGIN CompanionVersion=\"5.0.7+fake\" ApiVersion=\"1.12.0\" \n")
            .await
            .unwrap();
        let mut lines = BufReader::new(read).lines();
        let add = lines.next_line().await.unwrap().unwrap();
        assert!(
            add.starts_with("ADD-DEVICE DEVICEID=\"fohmixer-1\""),
            "{add}"
        );
        write
            .write_all(b"ADD-DEVICE OK DEVICEID=\"fohmixer-1\" \n")
            .await
            .unwrap();
        let handle = hub
            .companion
            .clone()
            .expect("a hub with [companion] has the task");
        for _ in 0..300 {
            if handle.snapshot().online {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(handle.snapshot().online);
        // This Companion never answers REMOVE-DEVICE and keeps its socket
        // open: the task ends at the stop's bound, and the stop waits for it.
        let stopping = std::time::Instant::now();
        hub.stop();
        hub.companion_stopped().await;
        let waited = stopping.elapsed();
        assert!(
            waited >= companion::STOP_BOUND,
            "the stop did not wait for the Companion task: {waited:?}"
        );
        // Its REMOVE-DEVICE went out before the wait ended: read at once.
        let removed = tokio::time::timeout(Duration::from_millis(50), async {
            loop {
                match lines.next_line().await {
                    Ok(Some(line)) if line.starts_with("REMOVE-DEVICE") => return line,
                    Ok(Some(_)) => {}
                    other => panic!("the connection ended without REMOVE-DEVICE: {other:?}"),
                }
            }
        })
        .await
        .expect("REMOVE-DEVICE within 50 ms of the stop's wait");
        assert_eq!(removed, "REMOVE-DEVICE DEVICEID=\"fohmixer-1\"");
        // It was the last line: the connection ends after it.
        assert_eq!(lines.next_line().await.ok().flatten(), None);
    }

    #[tokio::test]
    async fn a_hub_on_an_unusable_data_folder_does_not_start() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a-file");
        std::fs::write(&file, b"x").unwrap();
        let mut config = Config::defaults(&file);
        config.instances.clear();
        let error = Hub::start(config).err().expect("a file is no data folder");
        assert!(
            format!("{error:#}").starts_with("creating the data folder"),
            "{error:#}"
        );
    }
}
