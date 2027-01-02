//! The hub's configuration: `<data>/fohmixer-hub.toml` (S3 design note §2).
//!
//! ```toml
//! http_port = 8480
//! layout = "layout.json"
//! allowed_hosts = ["foh.local"]
//! [[instances]]
//! name = "band"
//! port = 39101
//! [[instances]]
//! name = "master"
//! port = 39102
//!
//! # Remote access (#17), every table optional:
//! [tls]                  # the HTTPS listener for the one public name, with a
//!                        # Let's Encrypt certificate that the hub keeps good
//! name = "foh.example.org"
//! port = 443
//! redirect_http = true   # http://<name>:<http_port> -> https (never by IP, never a tunnel request)
//! [access]               # the Cloudflare Access app in front of the tunnel
//! team_domain = "team.cloudflareaccess.com"
//! aud = ["<the app's AUD tag>"]
//! [tunnel]               # cloudflared's readiness, reported in /api/status
//! ready_url = "http://127.0.0.1:20241/ready"
//!
//! # AbleSet's own page behind the hub (#90), optional: its name, served on
//! # the [tls] listener with a certificate of its own; one label beside or
//! # under the [tls] name (the same site). Requests for it go to AbleSet's web app
//! # on this PC, behind fohmixer's access rules (LAN open; the internet
//! # needs the AbleSet Access application's own assertion).
//! [ableset]
//! name = "ableset.example.org"
//! upstream = "http://127.0.0.1:80"   # the default: http://, a loopback address, a port
//! access_aud = ["<the AbleSet app's AUD tag>"]  # needs [access]; none: internet refused
//! title = "AbleSet"      # 1..=24 characters, the tab's title (the default)
//!
//! # iemmixer's own page (#166), optional: the IEM tab, a frame of this
//! # address beside the mixer. https://, a DNS name, an optional port and
//! # path, no credentials. No proxy and no name of the hub's: iemmixer serves
//! # the page and allows the frame itself (its own frame-ancestors); the hub
//! # tells the page the address and names its origin in the page's frame-src.
//! [iem]
//! url = "https://iem.example.org/"
//! title = "IEM MIXER"    # 1..=24 characters, the tab's title (the default)
//!
//! # The Stream Deck tab (#52), optional: Bitfocus Companion's Satellite API
//! [companion]
//! host = "companion.example.org"
//! port = 16622           # the default
//! columns = 8            # 1..=16
//! rows = 4               # 1..=8
//! bitmap_px = 144        # 32..=512, the keys' image size
//! title = "Stream Deck"  # 1..=24 characters, the tab's title
//!
//! # The instance link (#184), optional: the MBC hub serves its local
//! # instance on a given LAN address (never every address), and another
//! # hub reaches it as a linked instance (`link` instead of `port`):
//! [link]
//! listen = "10.0.0.5:39201"
//! instance = "mbc"
//! # [[instances]]
//! # name = "mbc"
//! # link = "ws://10.0.0.5:39201"
//!
//! # A mixer that is no Live (#379), in the place of a link: it speaks the
//! # shared crate `wstack-mixer`. Its key: `mixer set-key <name>`;
//! # where its strips stand: `mixer-strips.json` (`mixer/book.rs`).
//! # [[instances]]
//! # name = "mbc"
//! # mixer = "http://10.0.0.5:8490"
//!
//! # The Pro-Q 4 screen (#71 PR E), optional: which window backend shows the
//! # editors. "off" (the default on Windows: no Pro-Q screen, the detail
//! # says so), "windows" (Live's editor windows: written by hand on the PC
//! # only after `eq-probe` passed against Carla's bridge,
//! # `.claude/rules/plugin-window.md`) or "sim" (a synthetic picture: the
//! # default elsewhere, the tests and the E2E harness). `capture` (#215):
//! # how the Windows backend grabs an editor: "wgc" (the default: Windows
//! # Graphics Capture, a frame only when the editor changed), "wgc-display"
//! # (Windows Graphics Capture of the editor's monitor, cut to the editor at
//! # a grab: for an editor window Windows 10 makes no capture of) or "blt"
//! # (the old costly path: a BitBlt of the screen at every grab, kept so the
//! # PC can switch back without a rebuild).
//! [eq]
//! backend = "windows"
//! capture = "wgc"
//!
//! # The recording of the band's mix (#320), optional, needs [listen]:
//! # written by hand on the PC, nothing is recorded without it. A track is
//! # named as in Live, be it a track, a return track or the main track.
//! [review]
//! instance = "master"    # the Live set of the track recorded
//! track = "Band In"      # that track, with a FohMixer Listen device in it
//! path = [               # the mix's way to the hall, in its order, with
//!   { instance = "band", track = "To Hall" },    # the track recorded in
//!   { instance = "master", track = "Band In" },  # it; a song starts a
//!   { instance = "master", track = "PA" },       # file with none muted
//! ]
//! songs = "band"         # the Live set with the transport and the songs
//! folder = 'D:\review'   # a whole path, nothing else in it
//! keep_days = 365        # the defaults: the oldest day goes first,
//! max_gb = 60            # at either limit
//! min_free_gb = 20       # with less free on the disk nothing is recorded
//! services = ["sun 10:00", "thu 19:00"]  # the defaults, this machine's
//!                        # local time: what starts more than 5 minutes
//!                        # before one that day is the rehearsal's
//! backing = "BACKING"    # the backing tracks' strip by its label, with a
//!                        # LUFS device on its track; without it the review
//!                        # does not say how loud they were
//! hall = "Hall Play"     # a track of `instance` that plays a recording in
//!                        # the hall (#344): made by hand, it goes where the
//!                        # band comes in, and only the hub uses its first
//!                        # slot; without it the review has no PA key; needs
//!                        # [happening]
//! hall_strip = "strip:review"  # the same while a mixer that is no Live
//!                        # stands in the place of `instance` (#385): the id
//!                        # of its strip that a surface plays into
//!
//! # dfb's modules on the microphones (#364), optional: where they write what
//! # they do; without the table the folder their installer gives them
//! [dfb]
//! folder = 'C:\ProgramData\dfb'
//!
//! # What goes on in the hall (#334), optional, written by hand: it tells
//! # who mixes the stream whether somebody speaks or the band plays
//! # (`GET /api/happening`). Strips by their label, each with a LUFS device.
//! [happening]
//! speech = [{ instance = "mbc", label = "Hand1" }]
//! music = [{ instance = "band", label = "PA BAND" }]
//! songs = "band"         # the Live set with the transport and the songs
//!
//! # Who works in the Ableton sets (#346), optional: dcontroller's locks. The
//! # page gets its LOCK key; our own tools take the lock by this table too.
//! [lock]
//! url = "https://rig.example.org/api/locks"
//! who = "owner/repo"     # our tools' name there
//! sets = [{ instance = "band", id = "band-live" }]  # a set and its lock
//!
//! # The preacher's and the singers' microphones recorded raw while the hall
//! # is silent (#360), optional: the page gets its key REC VOICE. Needs [lock],
//! # [happening] and Listen.
//! [voice]
//! instance = "mbc"       # the Live with the ways to the loudspeakers
//! # The helper tracks with a Listen rack, one a microphone; their order here
//! # numbers the files.
//! mics = [
//!     { instance = "mbc", track = "VOICE IN" },
//!     { instance = "band", track = "Vox 1 REC take" },
//! ]
//! folder = "D:/voice"
//! min_free_gb = 40
//! events = "https://rig.example.org/api/events"  # the rig's plan of events
//! # Every loudspeaker's mute, the PA's first; a device's parameter with a path
//! # beside it, by its names (a place changes when a device goes in before it).
//! silence = [
//!     { anchor = { kind = "return", name = "PA" } },
//!     { anchor = { kind = "track", name = "Ceiling" }, path = "devices[name=Utility] parameters[name=Mute]" },
//!     # The same of a mixer that is no Live (#385), by its strips' ids: only
//!     # those of what stands in the instance's place count, so the file may
//!     # have both and a change there and back needs nothing here.
//!     { anchor = { kind = "strip", id = "strip:pa" } },
//! ]
//! ```
//!
//! Every key is optional; a missing file is the defaults. `allowed_hosts`
//! names the host names the clients may use besides an IP address and
//! `localhost` (a request for any other name is refused: DNS rebinding); the
//! `[tls]` name is allowed as well. Without `[access]` every request that
//! came through a proxy (the tunnel) or from a public address is refused.
//! The data folder
//! (`FOHMIXER_DATA`, default the working folder) also holds `secrets/`, the
//! layout, its backups and `hub-state.json`. A file that does not parse or
//! does not validate stops the start, naming the file.

use std::collections::BTreeMap;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, bail};
use fohmixer_proto::layout::Anchor;
use jiff::civil::Weekday;
use serde::Deserialize;

use crate::listen::slots::MICS;
pub use crate::plugwin::capture::Capture;
pub use crate::review::times::ServiceTime;

mod link;
pub use link::{LinkCfg, is_link_url, is_mixer_url};

/// The configuration file inside the data folder.
pub const CONFIG_FILE: &str = "fohmixer-hub.toml";
/// The HTTP port when the file does not set one.
pub const DEFAULT_HTTP_PORT: u16 = 8480;
/// The layout file when the file does not name one.
pub const DEFAULT_LAYOUT: &str = "layout.json";
/// How often the layout file is checked for changes.
pub const DEFAULT_LAYOUT_POLL_MS: u64 = 2000;
/// The fastest allowed layout poll.
pub const MIN_LAYOUT_POLL_MS: u64 = 50;

/// The HTTPS port when `[tls]` does not set one.
pub const DEFAULT_HTTPS_PORT: u16 = 443;
/// cloudflared's readiness endpoint (its `--metrics 127.0.0.1:20241`).
pub const DEFAULT_TUNNEL_READY_URL: &str = "http://127.0.0.1:20241/ready";
/// Companion's Satellite API port when `[companion]` does not set one.
pub const DEFAULT_COMPANION_PORT: u16 = 16622;
/// The Stream Deck's grid when `[companion]` does not set it: Companion's
/// standard page (a Stream Deck XL).
pub const DEFAULT_DECK_COLUMNS: u32 = 8;
pub const DEFAULT_DECK_ROWS: u32 = 4;
/// The size Companion draws each key's image at (px, square).
pub const DEFAULT_DECK_BITMAP_PX: u32 = 144;
/// The tab's title.
pub const DEFAULT_DECK_TITLE: &str = "Stream Deck";
/// AbleSet's web app on this PC when `[ableset]` names no `upstream` (#90).
pub const DEFAULT_ABLESET_UPSTREAM: &str = "http://127.0.0.1:80";
/// AbleSet's tab's title when `[ableset]` names none (#90 B3).
pub const DEFAULT_ABLESET_TITLE: &str = "AbleSet";
/// iemmixer's tab's title when `[iem]` names none (#166).
pub const DEFAULT_IEM_TITLE: &str = "IEM MIXER";

/// One Live instance: its name (the `instance` of every command and
/// binding) and its one way: the localhost port of its FohMixer script, the
/// instance link of another hub that holds it (`link`, #184;
/// [`link::is_link_url`]), or the address of a mixer that is no Live
/// (`mixer`, #379; [`link::is_mixer_url`]).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstanceCfg {
    pub name: String,
    #[serde(default)]
    pub port: u16,
    #[serde(default)]
    pub link: Option<String>,
    #[serde(default)]
    pub mixer: Option<String>,
}

impl InstanceCfg {
    /// Whether it is a Live on this PC: one this hub asks for its own things
    /// (its script, its sets' files), not one behind a link, no mixer.
    pub fn is_local(&self) -> bool {
        self.link.is_none() && self.mixer.is_none()
    }
}

fn default_http_port() -> u16 {
    DEFAULT_HTTP_PORT
}

fn default_instances() -> Vec<InstanceCfg> {
    vec![
        InstanceCfg {
            name: "band".to_string(),
            port: 39101,
            link: None,
            mixer: None,
        },
        InstanceCfg {
            name: "master".to_string(),
            port: 39102,
            link: None,
            mixer: None,
        },
    ]
}

fn default_layout() -> PathBuf {
    PathBuf::from(DEFAULT_LAYOUT)
}

fn default_layout_poll_ms() -> u64 {
    DEFAULT_LAYOUT_POLL_MS
}

fn default_https_port() -> u16 {
    DEFAULT_HTTPS_PORT
}

fn default_true() -> bool {
    true
}

fn default_tunnel_ready_url() -> String {
    DEFAULT_TUNNEL_READY_URL.to_string()
}

fn default_companion_port() -> u16 {
    DEFAULT_COMPANION_PORT
}

fn default_deck_columns() -> u32 {
    DEFAULT_DECK_COLUMNS
}

fn default_deck_rows() -> u32 {
    DEFAULT_DECK_ROWS
}

fn default_deck_bitmap_px() -> u32 {
    DEFAULT_DECK_BITMAP_PX
}

fn default_deck_title() -> String {
    DEFAULT_DECK_TITLE.to_string()
}

fn default_ableset_upstream() -> String {
    DEFAULT_ABLESET_UPSTREAM.to_string()
}

fn default_ableset_title() -> String {
    DEFAULT_ABLESET_TITLE.to_string()
}

fn default_iem_title() -> String {
    DEFAULT_IEM_TITLE.to_string()
}

/// `[tls]`: the HTTPS listener for the one public name (LAN by the router's
/// static DNS or the PC's hosts entry, the internet through the tunnel).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TlsCfg {
    pub name: String,
    #[serde(default = "default_https_port")]
    pub port: u16,
    #[serde(default = "default_true")]
    pub redirect_http: bool,
}

/// `[access]`: the Cloudflare Access application whose signed assertion an
/// internet request must carry. Its team domain and AUD tag are public IDs.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AccessCfg {
    pub team_domain: String,
    pub aud: Vec<String>,
    /// The signing keys; default `https://<team_domain>/cdn-cgi/access/certs`.
    #[serde(default)]
    pub jwks_url: Option<String>,
}

impl AccessCfg {
    /// The issuer every assertion must name.
    pub fn issuer(&self) -> String {
        format!("https://{}", self.team_domain)
    }

    /// Where the team's signing keys are fetched.
    pub fn jwks(&self) -> String {
        self.jwks_url
            .clone()
            .unwrap_or_else(|| format!("{}/cdn-cgi/access/certs", self.issuer()))
    }
}

/// `[tunnel]`: cloudflared's readiness endpoint.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TunnelCfg {
    #[serde(default = "default_tunnel_ready_url")]
    pub ready_url: String,
}

/// `[ableset]` (#90): AbleSet's own page behind the hub, at a name of its
/// own beside the `[tls]` name, proxied to AbleSet's web app at `upstream`
/// (on this PC). Internet requests need an assertion of the AbleSet Access
/// application (`access_aud`, with `[access]`'s team); none: refused. The
/// page's tab is titled `title` (B3). The name and the AUD are site data:
/// the installer writes them, never this repository.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AbleSetCfg {
    pub name: String,
    #[serde(default = "default_ableset_upstream")]
    pub upstream: String,
    #[serde(default)]
    pub access_aud: Vec<String>,
    #[serde(default = "default_ableset_title")]
    pub title: String,
}

/// `[iem]` (#166): iemmixer's own page as the IEM tab's frame. The hub only
/// tells the page of it: no proxy, nothing of iemmixer's answers changed
/// (iemmixer allows the frame itself), and the page policy names its origin
/// ([`IemCfg::origin`]) so fohmixer's own page may frame it. The tab is
/// titled `title`. The address is site data: the installer writes it, never
/// this repository.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IemCfg {
    pub url: String,
    #[serde(default = "default_iem_title")]
    pub title: String,
}

impl IemCfg {
    /// The page's origin (`https://`, its host, its port when it names
    /// one): what fohmixer's `frame-src` allows. None only for a `url`
    /// [`is_iem_url`] refuses.
    pub fn origin(&self) -> Option<String> {
        let uri = self.url.parse::<axum::http::Uri>().ok()?;
        Some(format!("https://{}", uri.authority()?))
    }
}

/// `[presenter]` (#90, the stage tab): Presenter's server on the LAN,
/// `http://<address or name>[:port]` ([`is_presenter_url`]). The hub follows its
/// stage layout, switches it for a page's held key and passes its stage
/// page's own paths on fohmixer's origin (`presenter.rs`). The address is
/// site data: the installer writes it (`-PresenterUrl`), never this
/// repository.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PresenterCfg {
    pub url: String,
}

impl PresenterCfg {
    /// The server's base (`http://<address>[:port]`, a trailing `/` cut):
    /// what the hub's requests to Presenter start with.
    pub fn base(&self) -> &str {
        self.url.strip_suffix('/').unwrap_or(&self.url)
    }
}

/// `[companion]` (#52): the Stream Deck tab. The hub registers with
/// Bitfocus Companion's Satellite API at `host:port` as one Stream Deck of
/// `columns` x `rows` keys whose images Companion draws `bitmap_px` square;
/// the page's tab is titled `title`. The host is site data: the installer
/// writes it (`-CompanionHost`), never this repository.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanionCfg {
    pub host: String,
    #[serde(default = "default_companion_port")]
    pub port: u16,
    #[serde(default = "default_deck_columns")]
    pub columns: u32,
    #[serde(default = "default_deck_rows")]
    pub rows: u32,
    #[serde(default = "default_deck_bitmap_px")]
    pub bitmap_px: u32,
    #[serde(default = "default_deck_title")]
    pub title: String,
}

impl CompanionCfg {
    /// The surface's keys: `columns` x `rows` (Companion's `KEYS_TOTAL`).
    pub fn keys(&self) -> u32 {
        self.columns * self.rows
    }
}

/// `[eq]`'s window backend (#71 PR E).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EqBackend {
    /// Live's editor windows on the PC (Windows only).
    Windows,
    /// A synthetic picture (`plugwin::sim`).
    Sim,
    /// No Pro-Q screen.
    Off,
}

/// `[lufs]` (#151, spec §4.4): the UDP port on 127.0.0.1 where the LUFS
/// and meter devices send their readings (fixed in the devices' patches:
/// another port means the devices rebuilt with `build_amxd.py --port`);
/// `0` turns the listener off.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LufsCfg {
    #[serde(default = "default_lufs_port")]
    pub port: u16,
    /// The ports the start's sweep sends the meter's poll to (#264,
    /// `lufs_udp::sweep`): the devices' whole range, no config key; only a
    /// test narrows it or turns it off (`None`): a sweep reaches every
    /// socket in its range, other tests' too.
    #[serde(skip, default = "default_sweep")]
    pub sweep: Option<std::ops::Range<u16>>,
}

fn default_lufs_port() -> u16 {
    fohmixer_proto::lufs::wire::DEFAULT_PORT
}

/// The ports a device draws its poll port from (the patches' `random
/// POLL_PORT_SPAN` + `POLL_PORT_MIN`, `scripts/lufs_pull_check.py` keeps them
/// equal).
fn default_sweep() -> Option<std::ops::Range<u16>> {
    use fohmixer_proto::lufs::wire::{POLL_PORT_MIN, POLL_PORT_SPAN};
    Some(POLL_PORT_MIN..POLL_PORT_MIN + POLL_PORT_SPAN)
}

impl Default for LufsCfg {
    fn default() -> Self {
        Self {
            port: default_lufs_port(),
            sweep: default_sweep(),
        }
    }
}

/// `[listen]` (#210): the port on 127.0.0.1 where the Listen devices send
/// their announces (UDP) and their audio (TCP), fixed in the device's patch
/// (another means the device rebuilt with `build_amxd.py --port`); `port =
/// 0` turns Listen off. The hub polls each device on the port it names
/// (#264, `listen/poll.rs`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(from = "ListenToml")]
pub struct ListenCfg {
    pub port: u16,
    /// The ports the start's sweep sends `/fohmixer/listen/poll 0` to
    /// (#264, `listen::poll::sweep`): the devices' whole range, the LUFS
    /// listener's ([`LufsCfg::sweep`]); no config key, only a test narrows
    /// it or turns it off (`None`): a sweep reaches every socket in its
    /// range, other tests' too.
    pub sweep: Option<std::ops::Range<u16>>,
}

/// `[listen]` as written: `select_port`, the UDP select port of the
/// releases before the devices asked over HTTP (#210: one port reached only
/// one device), is read and ignored, so an installed config still loads.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListenToml {
    #[serde(default = "default_listen_port")]
    port: u16,
    #[serde(default, rename = "select_port")]
    _select_port: Option<serde::de::IgnoredAny>,
}

impl From<ListenToml> for ListenCfg {
    fn from(toml: ListenToml) -> Self {
        Self {
            port: toml.port,
            sweep: default_sweep(),
        }
    }
}

fn default_listen_port() -> u16 {
    fohmixer_proto::listen::DEFAULT_PORT
}

impl Default for ListenCfg {
    fn default() -> Self {
        Self {
            port: default_listen_port(),
            sweep: default_sweep(),
        }
    }
}

/// `[takes]` (#299): the vocal takes in Session slots. Written by hand on
/// the PC (it holds the site's track names; the installer keeps it). Every
/// key is required; without the table there is no rule at all.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TakesCfg {
    /// The Live instance the tracks are in.
    pub instance: String,
    /// The name of the MIDI track whose mute is the switch (unmuted: record).
    pub switch: String,
    pub pairs: Vec<TakesPair>,
}

/// One vocal track and the helper track that records it, by their names.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TakesPair {
    pub vocal: String,
    pub helper: String,
}

impl TakesCfg {
    fn validate(&self, instances: &[InstanceCfg]) -> anyhow::Result<()> {
        if !instances.iter().any(|i| i.name == self.instance) {
            bail!(
                "[takes] instance {:?} is none of the instances",
                self.instance
            );
        }
        if self.switch.trim().is_empty() {
            bail!("[takes] switch: a track's name is needed");
        }
        if self.pairs.is_empty() {
            bail!("[takes] pairs: at least one {{ vocal, helper }} is needed");
        }
        let mut names = HashSet::from([self.switch.as_str()]);
        for pair in &self.pairs {
            if pair.vocal.trim().is_empty() || pair.helper.trim().is_empty() {
                bail!("[takes] pairs: a vocal and a helper name a track each");
            }
            // One track records one vocal, and never a vocal track itself.
            for name in [&pair.vocal, &pair.helper] {
                if !names.insert(name) {
                    bail!("[takes] the track {name:?} is named twice");
                }
            }
        }
        Ok(())
    }
}

/// `[review]` (#320): the recording of the band's mix with its faders.
/// Written by hand on the PC (it holds the site's track names and folder;
/// the installer keeps it); without the table nothing is recorded.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewCfg {
    /// The Live instance of the track recorded.
    pub instance: String,
    /// That track by its name (a track, a return track or the main track):
    /// its `FohMixer Listen` device is recorded, before its own fader and
    /// mute.
    pub track: String,
    /// The mix's way to the hall, in its order, the track recorded in it: a
    /// song starts a file only with none of them muted; their faders and
    /// mutes are kept beside it.
    pub path: Vec<ReviewWayCfg>,
    /// The Live instance whose transport and song map say when a song plays.
    pub songs: String,
    /// The recordings' folder, a whole path; nothing else belongs in it.
    pub folder: PathBuf,
    /// How long a recording is kept.
    #[serde(default = "default_review_days")]
    pub keep_days: u32,
    /// The most all of them take (GB = 10^9 bytes); the oldest day goes
    /// first.
    #[serde(default = "default_review_gb")]
    pub max_gb: u32,
    /// With less than this free on the disk nothing is recorded.
    #[serde(default = "default_review_free_gb")]
    pub min_free_gb: u32,
    /// When a service starts, `"sun 10:00"`, in this machine's local time:
    /// the review's page tells the rehearsal's songs from the service's by
    /// it. None at all: a day is one block.
    #[serde(default = "default_review_services")]
    pub services: Vec<ServiceTime>,
    /// The strip of the backing tracks, by the label it shows, with a LUFS
    /// device on its track (`+LUFS`): the review's page says how loud they
    /// were before their fader. None: it says nothing of them.
    #[serde(default)]
    pub backing: Option<String>,
    /// The track of `instance` that plays a recording in the hall (#344),
    /// by its name: silent when idle, sent where the band comes in, its
    /// first slot the hub's own. None: the review's page has no PA key.
    #[serde(default)]
    pub hall: Option<String>,
    /// The same at a mixer that stands in the place of `instance` (#385):
    /// the id of its strip that a surface plays into.
    #[serde(default)]
    pub hall_strip: Option<String>,
    /// The strips of the songs' Live set that never reach the hall (the
    /// stream's own reverb), by their labels: the review's page has none of
    /// them, for nobody hears them on a recording (#344).
    #[serde(default)]
    pub unheard: Vec<String>,
}

/// A track of `[review]` `path`: its Live instance and its name.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewWayCfg {
    pub instance: String,
    pub track: String,
    /// The same at a mixer that stands in the instance's place (#385): its
    /// strip's id. Not read while a Live stands there.
    #[serde(default)]
    pub strip: Option<String>,
}

/// `[happening]` (#334): what tells whether somebody speaks or the band
/// plays.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HappeningCfg {
    /// The speaking microphones.
    pub speech: Vec<HappeningStripCfg>,
    /// The band's sums.
    pub music: Vec<HappeningStripCfg>,
    /// The Live set with the transport and the songs.
    pub songs: String,
}

/// A strip of `[happening]`: its Live instance and its label.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HappeningStripCfg {
    pub instance: String,
    pub label: String,
}

/// `[lock]` (#346): the locks of the Ableton sets, which dcontroller keeps.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LockCfg {
    /// Its address, up to `/api/locks`.
    pub url: String,
    /// The name our tools take a lock with (`tools/live-lock` reads it): the
    /// hub presses only for a person.
    pub who: String,
    pub sets: Vec<LockSetCfg>,
}

/// A set of `[lock]`: its Live instance and dcontroller's id of its lock.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LockSetCfg {
    pub instance: String,
    pub id: String,
}

impl LockCfg {
    fn validate(&self, instances: &[InstanceCfg]) -> anyhow::Result<()> {
        if !url_allowed(&self.url) {
            bail!("[lock] url {:?}: an https URL", self.url);
        }
        if self.who.is_empty() || self.sets.is_empty() {
            bail!("[lock] needs who and at least one of sets");
        }
        let mut seen = HashSet::new();
        for set in &self.sets {
            if !instances.iter().any(|i| i.name == set.instance) {
                bail!("[lock] {:?} is none of the instances", set.instance);
            }
            if set.id.is_empty() || !seen.insert(&set.id) || !seen.insert(&set.instance) {
                bail!("[lock] {:?}: one id for each set", set.id);
            }
        }
        Ok(())
    }
}

/// `[voice]` (#360): the preacher's and the singers' microphones recorded raw
/// while the hall is silent (`voice.rs`), by the page's key `REC VOICE`.
/// Written by hand.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VoiceCfg {
    /// The Live with the mutes of `silence`.
    pub instance: String,
    /// The microphones; their files are numbered in this order.
    pub mics: Vec<MicCfg>,
    /// The recordings' folder, a whole path. The hub deletes nothing in it.
    pub folder: PathBuf,
    /// With less than this free on the disk nothing is recorded.
    #[serde(default = "default_voice_free_gb")]
    pub min_free_gb: u32,
    /// dcontroller's plan of events, asked at every start.
    pub events: String,
    /// What makes the hall silent, every loudspeaker of it; the PA's mute is
    /// the first.
    pub silence: Vec<SilenceCfg>,
}

/// A microphone of `[voice]` `mics`: its helper track by its name, with the
/// microphone's own input, sent nowhere, and a `Listen` rack.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MicCfg {
    pub instance: String,
    pub track: String,
    /// The same microphone at a mixer that stands in the instance's place
    /// (#385): its strip's id. Not read while a Live stands there.
    #[serde(default)]
    pub strip: Option<String>,
}

impl MicCfg {
    /// What is listened to for it: the mixer's strip, else the Live's track.
    pub fn heard(&self) -> &str {
        self.strip.as_deref().unwrap_or(&self.track)
    }
}

/// The strip `strip` of `[table]` for what `track` names, when a mixer
/// stands in the place of `instance` (#385): none while a Live does. A mixer
/// has no such track: without the strip's id it is an error.
fn strip_at(
    instances: &[InstanceCfg],
    table: &str,
    (instance, track, strip): (&str, &str, &Option<String>),
) -> anyhow::Result<Option<String>> {
    let mixer = |i: &InstanceCfg| i.name == instance && i.mixer.is_some();
    if !instances.iter().any(mixer) {
        return Ok(None);
    }
    match strip {
        Some(id) if !id.trim().is_empty() => Ok(Some(id.clone())),
        _ => bail!("[{table}] {track:?}: {instance:?} is a mixer, its strip's id is needed"),
    }
}

/// A mute of `[voice]` `silence`: that of a track, a return or a strip of a
/// mixer that is no Live, or the parameter at `path` on it (1: muted, 0:
/// open).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SilenceCfg {
    pub anchor: Anchor,
    #[serde(default)]
    pub path: Option<String>,
}

/// More than the longest recording of all microphones takes.
fn default_voice_free_gb() -> u32 {
    40
}

impl VoiceCfg {
    /// The table for what stands in its instances' places (#385): of a
    /// mixer the strips, of a Live the tracks.
    pub fn at(&self, instances: &[InstanceCfg]) -> anyhow::Result<Self> {
        let mic = |mic: &MicCfg| {
            let strip = strip_at(instances, "voice", (&mic.instance, &mic.track, &mic.strip))?;
            Ok(MicCfg {
                strip,
                ..mic.clone()
            })
        };
        Ok(Self {
            mics: self.mics.iter().map(mic).collect::<anyhow::Result<_>>()?,
            silence: self.silence_at(instances),
            ..self.clone()
        })
    }

    /// Whether a mixer stands in the place of its instance's Live.
    fn has_mixer(&self, instances: &[InstanceCfg]) -> bool {
        instances
            .iter()
            .any(|i| i.name == self.instance && i.mixer.is_some())
    }

    /// The mutes of what stands in its instance's place (#385): a mixer's
    /// strips, or a Live's tracks.
    fn silence_at(&self, instances: &[InstanceCfg]) -> Vec<SilenceCfg> {
        let mixer = self.has_mixer(instances);
        let fits = |of: &&SilenceCfg| matches!(of.anchor, Anchor::Strip { .. }) == mixer;
        self.silence.iter().filter(fits).cloned().collect()
    }

    fn validate(&self, instances: &[InstanceCfg], listen: &ListenCfg) -> anyhow::Result<()> {
        let live = self.mics.iter().map(|mic| &mic.instance);
        for name in live.chain([&self.instance]) {
            if !instances.iter().any(|i| i.name == *name) {
                bail!("[voice] {name:?} is none of the instances");
            }
        }
        if !(1..=MICS).contains(&self.mics.len()) {
            bail!("[voice] mics: one to {MICS} microphones");
        }
        for (at, mic) in self.mics.iter().enumerate() {
            if mic.track.trim().is_empty() {
                bail!("[voice] mics: a track's name is needed");
            }
            if self.mics[..at].contains(mic) {
                bail!("[voice] mics: {:?} is there twice", mic.track);
            }
        }
        if !self.folder.is_absolute() {
            bail!(
                "[voice] folder {}: a whole path is needed",
                self.folder.display()
            );
        }
        if !url_allowed(&self.events) {
            bail!("[voice] events {:?}: an https URL", self.events);
        }
        crate::voice::mutes::mutes_of(&self.silence).context("[voice] silence")?;
        let (here, all) = (self.silence_at(instances).len(), self.silence.len());
        if here == 0 {
            bail!(
                "[voice] silence: at least one mute of {:?} is needed",
                self.instance
            );
        }
        // A way of the hall that only the Live's half names would stay open.
        if self.has_mixer(instances) && here < all - here {
            bail!(
                "[voice] silence: {here} mute of the mixer {:?}, {} of the Live",
                self.instance,
                all - here
            );
        }
        if listen.port == 0 {
            bail!("[voice] needs Listen: [listen] port is 0");
        }
        Ok(())
    }
}

impl HappeningCfg {
    fn validate(&self, instances: &[InstanceCfg], lufs: &LufsCfg) -> anyhow::Result<()> {
        if lufs.port == 0 {
            bail!("[happening] needs the loudness devices: [lufs] port is 0");
        }
        for (key, list) in [("speech", &self.speech), ("music", &self.music)] {
            if list.is_empty() {
                bail!("[happening] {key}: at least one strip is needed");
            }
        }
        let strips = self.speech.iter().chain(&self.music);
        let named = strips.map(|strip| &strip.instance).chain([&self.songs]);
        for name in named {
            if !instances.iter().any(|i| i.name == *name) {
                bail!("[happening] {name:?} is none of the instances");
            }
        }
        Ok(())
    }
}

fn default_review_days() -> u32 {
    365
}

fn default_review_gb() -> u32 {
    60
}

fn default_review_free_gb() -> u32 {
    20
}

/// The Sunday service and the Thursday one.
fn default_review_services() -> Vec<ServiceTime> {
    vec![
        ServiceTime::new(Weekday::Sunday, 10, 0),
        ServiceTime::new(Weekday::Thursday, 19, 0),
    ]
}

impl ReviewCfg {
    /// The table for what stands in its instances' places (#385): of a
    /// mixer the strips, of a Live the tracks.
    pub fn at(&self, instances: &[InstanceCfg]) -> anyhow::Result<Self> {
        let way = |way: &ReviewWayCfg| {
            let strip = strip_at(instances, "review", (&way.instance, &way.track, &way.strip))?;
            Ok(ReviewWayCfg {
                strip,
                ..way.clone()
            })
        };
        let path: Vec<_> = self.path.iter().map(way).collect::<anyhow::Result<_>>()?;
        let mixer = |i: &InstanceCfg| i.name == self.instance && i.mixer.is_some();
        let mixer = instances.iter().any(mixer);
        let without = self.hall.is_some() && self.hall_strip.is_none();
        if mixer && without {
            tracing::warn!(
                instance = %self.instance,
                "[review] hall is a Live's track, and a mixer stands there: no PA key without hall_strip"
            );
        }
        Ok(Self {
            path,
            hall: self.hall.clone().filter(|_| !mixer),
            hall_strip: self.hall_strip.clone().filter(|_| mixer),
            ..self.clone()
        })
    }

    /// What is listened to: the mixer's strip, else the Live's track.
    pub fn heard(&self) -> &str {
        let way = self.tap().and_then(|at| self.path[at].strip.as_deref());
        way.unwrap_or(&self.track)
    }

    /// The place in `path` of the track recorded; none: it is not in it.
    pub fn tap(&self) -> Option<usize> {
        self.path
            .iter()
            .position(|way| way.instance == self.instance && way.track == self.track)
    }

    /// What is kept, as the writer takes it.
    pub fn limits(&self) -> crate::review::writer::Limits {
        use crate::review::writer::{GB, Limits};
        Limits {
            keep_days: i64::from(self.keep_days),
            max_bytes: u64::from(self.max_gb) * GB,
            min_free_bytes: u64::from(self.min_free_gb) * GB,
        }
    }

    /// The hall's track, and the strip of a mixer in its place; `happening`:
    /// the hub knows whether the hall is quiet.
    fn validate_hall(&self, happening: bool) -> anyhow::Result<()> {
        type Named = fn(&ReviewWayCfg) -> Option<&String>;
        let track: Named = |way| Some(&way.track);
        let strip: Named = |way| way.strip.as_ref();
        for (key, hall, what, named) in [
            ("hall", &self.hall, "a track's name", track),
            ("hall_strip", &self.hall_strip, "a strip's id", strip),
        ] {
            let Some(hall) = hall else { continue };
            if hall.trim().is_empty() {
                bail!("[review] {key}: {what} is needed");
            }
            // The track's clips are stopped and deleted; the mix's own strip
            // is none to play into.
            let in_way =
                |way: &ReviewWayCfg| way.instance == self.instance && named(way) == Some(hall);
            if self.path.iter().any(in_way) {
                bail!("[review] {key}: {hall:?} is on the mix's own way, it needs one of its own");
            }
            // Playing it starts its set's transport, and the band's ends it.
            if self.instance == self.songs {
                bail!("[review] {key}: the songs' Live set cannot play it");
            }
            if !happening {
                bail!("[review] {key} needs [happening], which tells whether the hall is quiet");
            }
        }
        Ok(())
    }

    fn validate(&self, instances: &[InstanceCfg], listen: &ListenCfg) -> anyhow::Result<()> {
        let ways = self.path.iter().map(|way| ("path instance", &way.instance));
        let named = [("instance", &self.instance), ("songs", &self.songs)];
        for (key, name) in named.into_iter().chain(ways) {
            if !instances.iter().any(|i| i.name == *name) {
                bail!("[review] {key} {name:?} is none of the instances");
            }
        }
        if self.track.trim().is_empty() {
            bail!("[review] track: a track's name is needed");
        }
        if self.tap().is_none() {
            bail!("[review] path: the track recorded must be in it");
        }
        for (at, way) in self.path.iter().enumerate() {
            if self.path[..at].contains(way) {
                bail!("[review] path: {:?} is in it twice", way.track);
            }
        }
        if !self.folder.is_absolute() {
            bail!(
                "[review] folder {}: a whole path is needed",
                self.folder.display()
            );
        }
        if self.backing.as_ref().is_some_and(|b| b.trim().is_empty()) {
            bail!("[review] backing: a strip's label is needed");
        }
        if self.keep_days == 0 || self.max_gb == 0 {
            bail!("[review] keep_days and max_gb: at least 1");
        }
        if listen.port == 0 {
            bail!("[review] needs Listen: [listen] port is 0");
        }
        Ok(())
    }
}

/// `[dfb]` (#364): the folder dfb's modules write into what they do.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DfbCfg {
    pub folder: PathBuf,
}

impl Default for DfbCfg {
    fn default() -> Self {
        Self {
            folder: PathBuf::from(r"C:\ProgramData\dfb"),
        }
    }
}

/// `[claps]` (#220): the port on 127.0.0.1 where the `FohMixer Claps`
/// device's hello comes (`port`), the one the device takes the hub's words
/// on (`device_port`; both fixed in the device's patch: another means the
/// device rebuilt with `build_amxd.py --port`/`--device-port`; 0 turns
/// either off), and the pitches a clap plays (`notes`, 1 to
/// `fohmixer_proto::claps::MAX_NOTES` MIDI notes, each under 128; the
/// Claps track's instrument chooses its sound by the note). Written by hand
/// on the PC; the installer keeps the table as it is.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClapsCfg {
    #[serde(default = "default_claps_port")]
    pub port: u16,
    #[serde(default = "default_claps_device_port")]
    pub device_port: u16,
    #[serde(default = "default_claps_notes")]
    pub notes: Vec<u8>,
}

fn default_claps_port() -> u16 {
    fohmixer_proto::claps::HUB_PORT
}

fn default_claps_device_port() -> u16 {
    fohmixer_proto::claps::DEVICE_PORT
}

fn default_claps_notes() -> Vec<u8> {
    vec![fohmixer_proto::claps::DEFAULT_NOTE]
}

impl Default for ClapsCfg {
    fn default() -> Self {
        Self {
            port: default_claps_port(),
            device_port: default_claps_device_port(),
            notes: default_claps_notes(),
        }
    }
}

impl ClapsCfg {
    /// The table's own rules: 1 to `MAX_NOTES` pitches, each under 128;
    /// two ports that differ (unless off).
    fn validate(&self) -> anyhow::Result<()> {
        let most = fohmixer_proto::claps::MAX_NOTES;
        if self.notes.is_empty() || self.notes.len() > most {
            bail!(
                "[claps] notes: 1 to {most} pitches, has {}",
                self.notes.len()
            );
        }
        if let Some(bad) = self.notes.iter().find(|n| **n > 127) {
            bail!("[claps] notes: {bad} is no MIDI note (0 to 127)");
        }
        if self.port != 0 && self.port == self.device_port {
            bail!(
                "[claps] port and device_port must differ, both are {}",
                self.port
            );
        }
        Ok(())
    }
}

/// The longest wait `[autotune] engage_delay_ms` takes (#190): 5 s.
pub const MAX_ENGAGE_DELAY_MS: u64 = 5000;

/// `[autotune]` (#190): how long a play start's selector-on writes wait
/// (`engage_delay_ms`, 0 to [`MAX_ENGAGE_DELAY_MS`]; 0, the default, writes
/// them at once as before). A test of band Live's stalls at a play start:
/// the play start and the hub's switch-on apart.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AutotuneCfg {
    #[serde(default)]
    pub engage_delay_ms: u64,
}

/// `[tray]` (#280): the command the tray's Open runs when no app window is
/// open (`app`: the program, then its arguments; the MBC install writes a
/// Brave app window on the local hub). The hub runs nothing of it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrayCfg {
    pub app: Vec<String>,
}

impl TrayCfg {
    /// A program and no empty word (`fohmixer_proto::tray::app_problem`, the
    /// tray's check too).
    fn validate(&self) -> anyhow::Result<()> {
        match fohmixer_proto::tray::app_problem(&self.app) {
            Some(problem) => bail!("{problem}"),
            None => Ok(()),
        }
    }
}

/// `[eq]` (#71 PR E): the Pro-Q 4 screen's backend, and how the Windows
/// backend grabs an editor (#215).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EqCfg {
    #[serde(default)]
    pub backend: Option<EqBackend>,
    #[serde(default)]
    pub capture: Option<Capture>,
}

/// The backend when `[eq]` names none: never Live's windows. On Windows
/// the screen is off until the PC's `fohmixer-hub.toml` says `backend =
/// "windows"` (written by hand once `eq-probe` passed against Carla's
/// bridge: nothing touches a plug-in's window in a running Live before);
/// elsewhere the simulated one (the tests, the E2E harness).
pub fn default_eq_backend() -> EqBackend {
    if cfg!(windows) {
        EqBackend::Off
    } else {
        EqBackend::Sim
    }
}

/// Whether `name` is a DNS name with at least two labels (a public name,
/// never an IP address): labels of letters, digits and inner hyphens, 1–63
/// characters, the last one with a letter.
pub fn is_dns_name(name: &str) -> bool {
    let labels: Vec<&str> = name.split('.').collect();
    let label_ok = |label: &&str| {
        (1..=63).contains(&label.len())
            && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
            && !label.starts_with('-')
            && !label.ends_with('-')
    };
    labels.len() >= 2
        && name.len() <= 253
        && labels.iter().all(label_ok)
        && labels
            .last()
            .is_some_and(|tld| tld.chars().any(|c| c.is_ascii_alphabetic()))
}

/// Whether `name` is the same site as the `[tls]` name `tls` (#90): one
/// label under `tls`'s parent when that parent has two labels or more (a
/// sibling: `ableset.example.org` beside `foh.example.org`), or one label
/// under `tls` itself (a child). DNS names compare without case.
pub fn same_site_name(tls: &str, name: &str) -> bool {
    let Some((_, parent)) = name.split_once('.') else {
        return false;
    };
    let sibling = tls
        .split_once('.')
        .is_some_and(|(_, up)| up.contains('.') && up.eq_ignore_ascii_case(parent));
    sibling || parent.eq_ignore_ascii_case(tls)
}

/// Whether `value` is an Access application's AUD tag: letters, digits, `-`
/// and `_` (Cloudflare's are 64 hex digits), never empty.
pub fn is_aud(value: &str) -> bool {
    !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Whether a URL may be fetched by the hub: `https://…`, or `http://` to a
/// loopback address (test doubles, cloudflared's readiness), never plain
/// http across a network.
pub fn url_allowed(url: &str) -> bool {
    let Ok(uri) = url.parse::<axum::http::Uri>() else {
        return false;
    };
    match uri.scheme_str() {
        Some("https") => true,
        Some("http") => is_here(url),
        _ => false,
    }
}

/// Whether the host of a URL is this computer: `localhost` or a loopback
/// address.
pub fn is_here(url: &str) -> bool {
    let uri = url.parse::<axum::http::Uri>().ok();
    let host = uri.as_ref().and_then(|uri| uri.host()).unwrap_or("");
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    host.eq_ignore_ascii_case("localhost")
        || bare
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// Whether `url` is AbleSet's web app on this PC (#90): `http://`, a
/// loopback address (`127.0.0.1`, `[::1]`, `localhost`) and an optional
/// port, nothing after it. Loopback only: the hub never becomes a proxy into
/// the LAN.
pub fn is_upstream(url: &str) -> bool {
    let Some(Ok(authority)) = url
        .strip_prefix("http://")
        .filter(|rest| !rest.contains('@'))
        .map(str::parse::<axum::http::uri::Authority>)
    else {
        return false;
    };
    // The authority parses whole (no path, query or fragment).
    port_ok(&authority) && url_allowed(url)
}

/// The port of an address [`is_upstream`] accepts: 80 without one.
fn upstream_port(url: &str) -> u16 {
    let uri = url.parse::<axum::http::Uri>().ok();
    uri.and_then(|uri| uri.port_u16()).unwrap_or(80)
}

/// Whether only `:<port>`, a port in 1..=65535, or nothing follows
/// `authority`'s host (an authority without credentials).
fn port_ok(authority: &axum::http::uri::Authority) -> bool {
    let port = &authority.as_str()[authority.host().len()..];
    port.is_empty()
        || port
            .strip_prefix(':')
            .and_then(|p| p.parse::<u16>().ok())
            .is_some_and(|p| p != 0)
}

/// Whether `url` may be iemmixer's page (#166): `https://`, a DNS name, an
/// optional port and path, no credentials. The microphone needs a secure
/// context, and the name goes into the page policy's `frame-src`.
pub fn is_iem_url(url: &str) -> bool {
    let Ok(uri) = url.parse::<axum::http::Uri>() else {
        return false;
    };
    uri.scheme_str() == Some("https")
        && uri.authority().is_some_and(|authority| {
            !authority.as_str().contains('@') && is_dns_name(authority.host()) && port_ok(authority)
        })
}

/// Whether `url` may be Presenter's server (#90): `http://`, a loopback or
/// private address (`access::is_private_ip`), `localhost` or a DNS name
/// (#339: where it leads is judged at each connect, `presenter::dial`), an
/// optional port and at most a `/` after it; no credentials. Presenter has
/// no TLS and no login, so the hub talks to it on the LAN only, and only to
/// its server, never a path of its choosing.
pub fn is_presenter_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("http://") else {
        return false;
    };
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    let Ok(authority) = rest.parse::<axum::http::uri::Authority>() else {
        return false;
    };
    let host = authority.host();
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    let local = host.eq_ignore_ascii_case("localhost")
        || is_dns_name(host)
        || bare
            .parse::<std::net::IpAddr>()
            .is_ok_and(crate::access::is_private_ip);
    !rest.contains('@') && local && port_ok(&authority)
}

/// The hub's configuration.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default = "default_http_port")]
    pub http_port: u16,
    #[serde(default = "default_instances")]
    pub instances: Vec<InstanceCfg>,
    /// The layout file, relative to the data folder.
    #[serde(default = "default_layout")]
    pub layout: PathBuf,
    #[serde(default = "default_layout_poll_ms")]
    pub layout_poll_ms: u64,
    /// Host names the clients may use, besides IP addresses and `localhost`.
    #[serde(default)]
    pub allowed_hosts: Vec<String>,
    #[serde(default)]
    pub tls: Option<TlsCfg>,
    #[serde(default)]
    pub access: Option<AccessCfg>,
    #[serde(default)]
    pub tunnel: Option<TunnelCfg>,
    /// AbleSet's page (#90); none: the hub knows of no AbleSet.
    #[serde(default)]
    pub ableset: Option<AbleSetCfg>,
    /// Further names on the HTTPS listener, each with the web app on this PC
    /// it goes to (#317, `sites.rs`): `"mixer.example.org" =
    /// "http://127.0.0.1:8490"`. Empty: none.
    #[serde(default)]
    pub sites: BTreeMap<String, String>,
    /// iemmixer's page (#166); none: no IEM tab.
    #[serde(default)]
    pub iem: Option<IemCfg>,
    /// Presenter's stage tab (#90); none: no PRESENTER tab.
    #[serde(default)]
    pub presenter: Option<PresenterCfg>,
    /// The Stream Deck tab (#52); none: no tab.
    #[serde(default)]
    pub companion: Option<CompanionCfg>,
    /// The Pro-Q 4 screen (#71 PR E); none: the platform's backend.
    #[serde(default)]
    pub eq: Option<EqCfg>,
    /// The LUFS devices' listener (#151); the default port without the
    /// table.
    #[serde(default)]
    pub lufs: LufsCfg,
    /// Listen (#210); the default ports without the table.
    #[serde(default)]
    pub listen: ListenCfg,
    /// Claps from the surface (#220); the defaults without the table.
    #[serde(default)]
    pub claps: ClapsCfg,
    /// dfb's modules on the microphones (#364); where they are installed to
    /// write without the table.
    #[serde(default)]
    pub dfb: DfbCfg,
    /// The vocal takes in Session slots (#299); none: no rule.
    #[serde(default)]
    pub takes: Option<TakesCfg>,
    /// The recording of the band's mix (#320); none: nothing is recorded.
    #[serde(default)]
    pub review: Option<ReviewCfg>,
    /// What goes on in the hall (#334); none: nobody is told.
    #[serde(default)]
    pub happening: Option<HappeningCfg>,
    /// The locks of the Ableton sets (#346).
    #[serde(default)]
    pub lock: Option<LockCfg>,
    /// The recording of the voices (#360); none: no key for it.
    #[serde(default)]
    pub voice: Option<VoiceCfg>,
    /// AUTOTUNE's wait at a play start (#190); none without the table.
    #[serde(default)]
    pub autotune: AutotuneCfg,
    /// The instance link this hub serves (#184, `[link]`); none: no link.
    #[serde(default)]
    pub link: Option<LinkCfg>,
    /// The tray's app window (#280, `[tray]`); read by the tray only, checked
    /// here. None: the tray opens the default browser.
    #[serde(default)]
    pub tray: Option<TrayCfg>,
    /// The data folder (where the file was read from).
    #[serde(skip)]
    pub data_dir: PathBuf,
}

impl Config {
    /// The defaults, in `data_dir`.
    pub fn defaults(data_dir: &Path) -> Self {
        Self {
            http_port: DEFAULT_HTTP_PORT,
            instances: default_instances(),
            layout: default_layout(),
            layout_poll_ms: DEFAULT_LAYOUT_POLL_MS,
            allowed_hosts: Vec::new(),
            tls: None,
            access: None,
            tunnel: None,
            ableset: None,
            sites: BTreeMap::new(),
            iem: None,
            presenter: None,
            companion: None,
            eq: None,
            lufs: LufsCfg::default(),
            listen: ListenCfg::default(),
            claps: ClapsCfg::default(),
            dfb: DfbCfg::default(),
            takes: None,
            review: None,
            happening: None,
            lock: None,
            voice: None,
            autotune: AutotuneCfg::default(),
            link: None,
            tray: None,
            data_dir: data_dir.to_path_buf(),
        }
    }

    /// `<data_dir>/fohmixer-hub.toml`, or the defaults when it does not
    /// exist.
    pub fn load(data_dir: &Path) -> anyhow::Result<Self> {
        let path = data_dir.join(CONFIG_FILE);
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                Self::parse(&text, data_dir).with_context(|| format!("config {}", path.display()))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                tracing::info!(path = %path.display(), "no config file: the defaults");
                Ok(Self::defaults(data_dir))
            }
            Err(e) => Err(e).with_context(|| format!("reading config {}", path.display())),
        }
    }

    /// `fohmixer-hub config check <file>` (the installer runs it before it
    /// stops the running hub): `file` read and validated as the config, its
    /// folder as the data folder. The error names the file and the problem.
    pub fn check_file(file: &Path) -> anyhow::Result<()> {
        let text = std::fs::read_to_string(file)
            .with_context(|| format!("reading config {}", file.display()))?;
        let dir = file.parent().unwrap_or(Path::new("."));
        Self::parse(&text, dir).with_context(|| format!("config {}", file.display()))?;
        Ok(())
    }

    /// Parses and validates a config text for `data_dir`.
    pub fn parse(text: &str, data_dir: &Path) -> anyhow::Result<Self> {
        let mut config: Self = toml::from_str(text)?;
        config.data_dir = data_dir.to_path_buf();
        config.validate()?;
        // From here on the recordings' tables say what stands in their
        // instances' places (#385), a Live or a mixer.
        if let Some(review) = &config.review {
            config.review = Some(review.at(&config.instances)?);
        }
        if let Some(voice) = &config.voice {
            config.voice = Some(voice.at(&config.instances)?);
        }
        Ok(config)
    }

    fn validate(&self) -> anyhow::Result<()> {
        let mut names = HashSet::new();
        let mut ports = HashSet::new();
        for instance in &self.instances {
            let name = instance.name.as_str();
            if name.is_empty() || name.contains('|') || name.trim() != name {
                bail!("instance name {name:?}: not empty, no `|`, no outer spaces");
            }
            if !names.insert(name) {
                bail!("instance {name:?} is listed twice");
            }
            link::validate_instance(instance)?;
            if !instance.is_local() {
                continue;
            }
            if !ports.insert(instance.port) {
                bail!(
                    "instance {name:?}: port {} is another instance's",
                    instance.port
                );
            }
        }
        for host in &self.allowed_hosts {
            if host.is_empty() || host.contains(|c: char| c == ':' || c.is_whitespace()) {
                bail!("allowed host {host:?}: a name without a port or spaces");
            }
        }
        if self.layout_poll_ms < MIN_LAYOUT_POLL_MS {
            bail!(
                "layout_poll_ms {} is below {MIN_LAYOUT_POLL_MS}",
                self.layout_poll_ms
            );
        }
        link::validate_links(&self.instances)?;
        if let Some(cfg) = &self.link {
            link::validate_listen(cfg, &self.instances)?;
        }
        self.validate_companion()?;
        if let Some(tray) = &self.tray {
            tray.validate()?;
        }
        self.claps.validate()?;
        if let Some(takes) = &self.takes {
            takes.validate(&self.instances)?;
        }
        if let Some(review) = &self.review {
            review.validate(&self.instances, &self.listen)?;
            review.validate_hall(self.happening.is_some())?;
        }
        if let Some(happening) = &self.happening {
            happening.validate(&self.instances, &self.lufs)?;
        }
        if let Some(lock) = &self.lock {
            lock.validate(&self.instances)?;
        }
        if let Some(voice) = &self.voice {
            voice.validate(&self.instances, &self.listen)?;
            if self.lock.is_none() {
                bail!("[voice] needs [lock], which tells who works in the sets");
            }
            if self.happening.is_none() {
                bail!("[voice] needs [happening], which tells whether the hall is quiet");
            }
        }
        if self.autotune.engage_delay_ms > MAX_ENGAGE_DELAY_MS {
            bail!(
                "[autotune] engage_delay_ms {} is above {MAX_ENGAGE_DELAY_MS}",
                self.autotune.engage_delay_ms
            );
        }
        if self.eq_backend() == EqBackend::Windows && !cfg!(windows) {
            bail!("[eq] backend \"windows\" runs on Windows only");
        }
        self.validate_remote()
    }

    /// Whether a recording can be played in the hall (#344).
    pub fn hall(&self) -> bool {
        let review = self.review.as_ref();
        review.is_some_and(|r| r.hall.is_some() || r.hall_strip.is_some())
    }

    /// The Pro-Q 4 screen's backend (#71 PR E): `[eq]`'s, else the
    /// platform's.
    pub fn eq_backend(&self) -> EqBackend {
        self.eq
            .as_ref()
            .and_then(|eq| eq.backend)
            .unwrap_or_else(default_eq_backend)
    }

    /// How the Windows backend grabs an editor (#215): `[eq]`'s, else
    /// Windows Graphics Capture.
    pub fn eq_capture(&self) -> Capture {
        self.eq
            .as_ref()
            .and_then(|eq| eq.capture)
            .unwrap_or_default()
    }

    /// `[companion]` (#52): a host without spaces or quotes, a port, the
    /// grid's and the image's bounds, a title of 1..=24 characters.
    fn validate_companion(&self) -> anyhow::Result<()> {
        let Some(deck) = &self.companion else {
            return Ok(());
        };
        if deck.host.is_empty() || deck.host.contains(|c: char| c.is_whitespace() || c == '"') {
            bail!(
                "[companion] host {:?}: a name or address without spaces",
                deck.host
            );
        }
        if deck.port == 0 {
            bail!("[companion] port 0");
        }
        if !(1..=16).contains(&deck.columns) {
            bail!("[companion] columns {}: 1..=16", deck.columns);
        }
        if !(1..=8).contains(&deck.rows) {
            bail!("[companion] rows {}: 1..=8", deck.rows);
        }
        if !(32..=512).contains(&deck.bitmap_px) {
            bail!("[companion] bitmap_px {}: 32..=512", deck.bitmap_px);
        }
        if !(1..=24).contains(&deck.title.chars().count()) {
            bail!("[companion] title {:?}: 1..=24 characters", deck.title);
        }
        Ok(())
    }

    /// The remote-access tables (#17).
    fn validate_remote(&self) -> anyhow::Result<()> {
        if let Some(tls) = &self.tls {
            if !is_dns_name(&tls.name) {
                bail!("[tls] name {:?}: a DNS name like foh.example.org", tls.name);
            }
            if tls.port == self.http_port {
                bail!("[tls] port {} is the HTTP port", tls.port);
            }
        }
        if let Some(access) = &self.access {
            if !is_dns_name(&access.team_domain) {
                bail!(
                    "[access] team_domain {:?}: a name like team.cloudflareaccess.com",
                    access.team_domain
                );
            }
            if access.aud.is_empty() || access.aud.iter().any(|a| !is_aud(a)) {
                bail!(
                    "[access] aud {:?}: the Access application's AUD tag(s), letters, digits, - and _",
                    access.aud
                );
            }
            if !url_allowed(&access.jwks()) {
                bail!("[access] jwks_url {:?}: an https URL", access.jwks());
            }
        }
        if let Some(tunnel) = &self.tunnel
            && !url_allowed(&tunnel.ready_url)
        {
            bail!(
                "[tunnel] ready_url {:?}: cloudflared's local readiness URL",
                tunnel.ready_url
            );
        }
        if let Some(ableset) = &self.ableset {
            let name = &ableset.name;
            let Some(tls) = &self.tls else {
                bail!("[ableset] needs [tls]: its name is served on that listener");
            };
            if !is_dns_name(name) {
                bail!("[ableset] name {name:?}: a DNS name like ableset.example.org");
            }
            if name.eq_ignore_ascii_case(&tls.name) {
                bail!("[ableset] name {name:?} is the [tls] name");
            }
            if self
                .allowed_hosts
                .iter()
                .any(|h| h.eq_ignore_ascii_case(name))
            {
                bail!("[ableset] name {name:?} is in allowed_hosts: fohmixer never answers for it");
            }
            if !same_site_name(&tls.name, name) {
                bail!(
                    "[ableset] name {name:?}: one label beside or under the [tls] name {:?} (the same site)",
                    tls.name
                );
            }
            if !is_upstream(&ableset.upstream) {
                bail!(
                    "[ableset] upstream {:?}: http:// and a loopback address with an optional port, like {DEFAULT_ABLESET_UPSTREAM}",
                    ableset.upstream
                );
            }
            self.validate_ableset_aud(&ableset.access_aud)?;
            if !(1..=24).contains(&ableset.title.chars().count()) {
                bail!("[ableset] title {:?}: 1..=24 characters", ableset.title);
            }
        }
        self.validate_sites()?;
        if let Some(iem) = &self.iem {
            if !is_iem_url(&iem.url) {
                bail!(
                    "[iem] url {:?}: https://, a DNS name and no credentials, like https://iem.example.org/",
                    iem.url
                );
            }
            if !(1..=24).contains(&iem.title.chars().count()) {
                bail!("[iem] title {:?}: 1..=24 characters", iem.title);
            }
        }
        if let Some(presenter) = &self.presenter
            && !is_presenter_url(&presenter.url)
        {
            bail!(
                "[presenter] url {:?}: http://, a LAN address or name with an optional port and nothing after it, like http://presenter.example.org:8080",
                presenter.url
            );
        }
        Ok(())
    }

    /// `[sites]` (#317): each name one of its own beside or under the `[tls]`
    /// name, each address a web app on this PC and never the hub itself (a
    /// request would go round for good).
    fn validate_sites(&self) -> anyhow::Result<()> {
        let mut seen = Vec::new();
        for (name, upstream) in &self.sites {
            let Some(tls) = &self.tls else {
                bail!("[sites] needs [tls]: its names are served on that listener");
            };
            if !is_dns_name(name) {
                bail!("[sites] {name:?}: a DNS name like mixer.example.org");
            }
            let lower = name.to_ascii_lowercase();
            let ableset = self.ableset.iter().map(|a| &a.name);
            let mut taken = self.trusted_hosts();
            taken.extend(ableset.cloned());
            if seen.contains(&lower) || taken.iter().any(|t| t.eq_ignore_ascii_case(name)) {
                bail!("[sites] {name:?} is already a name of this hub");
            }
            if !same_site_name(&tls.name, name) {
                bail!(
                    "[sites] {name:?}: one label beside or under the [tls] name {:?} (the same site)",
                    tls.name
                );
            }
            if !is_upstream(upstream) {
                bail!(
                    "[sites] {name:?} = {upstream:?}: http:// and a loopback address with an optional port, like http://127.0.0.1:8490"
                );
            }
            if [self.http_port, tls.port].contains(&upstream_port(upstream)) {
                bail!("[sites] {name:?} = {upstream:?} is this hub itself");
            }
            seen.push(lower);
        }
        Ok(())
    }

    /// `[ableset] access_aud` (#90): the AbleSet Access application's own
    /// AUD tags, with `[access]` (its team and keys); never one of
    /// fohmixer's, so neither application's assertion opens the other.
    fn validate_ableset_aud(&self, aud: &[String]) -> anyhow::Result<()> {
        if aud.is_empty() {
            return Ok(());
        }
        let Some(access) = &self.access else {
            bail!("[ableset] access_aud needs [access]: its team and keys come from there");
        };
        if aud.iter().any(|a| !is_aud(a)) {
            bail!(
                "[ableset] access_aud {aud:?}: the AbleSet Access application's AUD tag(s), letters, digits, - and _"
            );
        }
        if let Some(shared) = aud.iter().find(|a| access.aud.contains(a)) {
            bail!(
                "[ableset] access_aud {shared:?} is fohmixer's own [access] aud: AbleSet needs an Access application of its own"
            );
        }
        Ok(())
    }

    /// The host names a request may name besides IP addresses and
    /// `localhost`: `allowed_hosts` and the `[tls]` name.
    pub fn trusted_hosts(&self) -> Vec<String> {
        let mut hosts = self.allowed_hosts.clone();
        hosts.extend(self.tls.iter().map(|tls| tls.name.clone()));
        hosts
    }

    /// The layout file's path.
    pub fn layout_path(&self) -> PathBuf {
        self.data_dir.join(&self.layout)
    }

    /// Whether `name` is a configured instance.
    pub fn has_instance(&self, name: &str) -> bool {
        self.instances.iter().any(|i| i.name == name)
    }

    /// The instances reached through another hub's link (#184): each is a
    /// label domain of its own (`fohmixer_proto::markers::compose`).
    pub fn linked_instances(&self) -> std::collections::BTreeSet<String> {
        link::linked(&self.instances)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> PathBuf {
        PathBuf::from("/data")
    }

    #[test]
    fn an_empty_file_is_the_defaults() {
        let config = Config::parse("", &data()).unwrap();
        assert_eq!(config, Config::defaults(&data()));
        assert_eq!(config.http_port, 8480);
        assert_eq!(
            config.instances,
            vec![
                InstanceCfg {
                    name: "band".into(),
                    port: 39101,
                    link: None,
                    mixer: None,
                },
                InstanceCfg {
                    name: "master".into(),
                    port: 39102,
                    link: None,
                    mixer: None,
                }
            ]
        );
        assert_eq!(config.layout_path(), PathBuf::from("/data/layout.json"));
        assert_eq!(config.layout_poll_ms, 2000);
    }

    #[test]
    fn every_key_is_read() {
        let config = Config::parse(
            "http_port = 9000\nlayout = \"surface.json\"\nlayout_poll_ms = 100\n\
             allowed_hosts = [\"foh.local\"]\n\
             [[instances]]\nname = \"band\"\nport = 40001\n",
            &data(),
        )
        .unwrap();
        assert_eq!(config.http_port, 9000);
        assert_eq!(config.layout_path(), PathBuf::from("/data/surface.json"));
        assert_eq!(config.layout_poll_ms, 100);
        assert_eq!(config.allowed_hosts, vec!["foh.local".to_string()]);
        assert_eq!(config.instances.len(), 1);
        assert!(config.has_instance("band"));
        assert!(!config.has_instance("master"));
        let none = Config::parse("instances = []\n", &data()).unwrap();
        assert!(none.instances.is_empty());
    }

    #[test]
    fn bad_configs_are_refused() {
        for (text, message) in [
            (
                "[[instances]]\nname = \"a\"\nport = 1\n[[instances]]\nname = \"a\"\nport = 2\n",
                "listed twice",
            ),
            ("[[instances]]\nname = \"\"\nport = 1\n", "not empty"),
            ("[[instances]]\nname = \"a|b\"\nport = 1\n", "not empty"),
            ("[[instances]]\nname = \" a\"\nport = 1\n", "not empty"),
            (
                "[[instances]]\nname = \"a\"\nport = 0\n",
                "a port, a link or a mixer",
            ),
            (
                "[[instances]]\nname = \"a\"\nport = 1\n[[instances]]\nname = \"b\"\nport = 1\n",
                "port 1 is another instance's",
            ),
            ("allowed_hosts = [\"\"]\n", "without a port"),
            ("allowed_hosts = [\"foh:8480\"]\n", "without a port"),
            ("allowed_hosts = [\"foh local\"]\n", "without a port"),
            ("layout_poll_ms = 49\n", "below 50"),
            ("http_port = \"x\"\n", "invalid type"),
            ("colour = 1\n", "unknown field"),
        ] {
            let error = format!("{:#}", Config::parse(text, &data()).unwrap_err());
            assert!(error.contains(message), "{text}: {error}");
        }
        assert!(Config::parse("layout_poll_ms = 50\n", &data()).is_ok());
        assert!(
            Config::parse(
                "[[instances]]\nname = \"a\"\nport = 1\n[[instances]]\nname = \"b\"\nport = 2\n",
                &data()
            )
            .is_ok()
        );
    }

    const REMOTE: &str = "[tls]\nname = \"foh.example.org\"\n\
        [access]\nteam_domain = \"team.cloudflareaccess.com\"\naud = [\"aud-1\", \"aud-2\"]\n\
        [tunnel]\n";

    #[test]
    fn the_remote_tables_are_read_with_their_defaults() {
        let config = Config::parse(REMOTE, &data()).unwrap();
        assert_eq!(
            config.tls,
            Some(TlsCfg {
                name: "foh.example.org".into(),
                port: 443,
                redirect_http: true
            })
        );
        let access = config.access.clone().unwrap();
        assert_eq!(access.aud, vec!["aud-1".to_string(), "aud-2".to_string()]);
        assert_eq!(access.issuer(), "https://team.cloudflareaccess.com");
        assert_eq!(
            access.jwks(),
            "https://team.cloudflareaccess.com/cdn-cgi/access/certs"
        );
        assert_eq!(
            config.tunnel.as_ref().unwrap().ready_url,
            "http://127.0.0.1:20241/ready"
        );
        assert_eq!(
            config.trusted_hosts(),
            vec!["foh.example.org".to_string()],
            "the public name is a trusted host"
        );
        let explicit = Config::parse(
            "allowed_hosts = [\"foh.local\"]\n[tls]\nname = \"foh.example.org\"\nport = 8443\n\
             redirect_http = false\n\
             [access]\nteam_domain = \"t.example.com\"\naud = [\"a\"]\n\
             jwks_url = \"http://127.0.0.1:9/certs\"\n[tunnel]\nready_url = \"http://127.0.0.1:1/ready\"\n",
            &data(),
        )
        .unwrap();
        let tls = explicit.tls.clone().unwrap();
        assert_eq!((tls.port, tls.redirect_http), (8443, false));
        assert_eq!(
            explicit.access.as_ref().unwrap().jwks(),
            "http://127.0.0.1:9/certs"
        );
        assert_eq!(
            explicit.trusted_hosts(),
            vec!["foh.local".to_string(), "foh.example.org".to_string()]
        );
        let none = Config::parse("", &data()).unwrap();
        assert!(none.trusted_hosts().is_empty());
        assert_eq!((none.tls, none.access, none.tunnel), (None, None, None));
    }

    #[test]
    fn bad_remote_tables_are_refused() {
        for (text, message) in [
            ("[tls]\nname = \"foh\"\n", "a DNS name"),
            ("[tls]\nname = \"10.0.0.5\"\n", "a DNS name"),
            (
                "[tls]\nname = \"foh.example.org\"\nport = 8480\n",
                "is the HTTP port",
            ),
            (
                "[tls]\nname = \"foh.example.org\"\ncolour = 1\n",
                "unknown field",
            ),
            (
                "[access]\nteam_domain = \"team\"\naud = [\"a\"]\n",
                "team.cloudflareaccess.com",
            ),
            (
                "[access]\nteam_domain = \"t.example.com\"\naud = []\n",
                "AUD tag",
            ),
            (
                "[access]\nteam_domain = \"t.example.com\"\naud = [\" \"]\n",
                "AUD tag",
            ),
            (
                "[access]\nteam_domain = \"t.example.com\"\naud = [\"a\", \"b.c\"]\n",
                "AUD tag",
            ),
            (
                "[access]\nteam_domain = \"t.example.com\"\naud = [\"a\"]\njwks_url = \"http://keys.example.com/\"\n",
                "jwks_url",
            ),
            (
                "[tunnel]\nready_url = \"http://10.0.0.5:20241/ready\"\n",
                "readiness URL",
            ),
        ] {
            let error = format!("{:#}", Config::parse(text, &data()).unwrap_err());
            assert!(error.contains(message), "{text}: {error}");
        }
    }

    #[test]
    fn a_sites_name_goes_to_an_app_on_this_pc_and_is_one_of_its_own() {
        let tls = "http_port = 8480\n[tls]\nname = \"foh.example.org\"\nport = 8443\n";
        let ableset = "[ableset]\nname = \"ableset.example.org\"\n";
        let table = |rows: &str| format!("{tls}{ableset}[sites]\n{rows}\n");
        let row = "\"mixer.example.org\" = \"http://127.0.0.1:8490\"";
        let config = Config::parse(&table(row), &data()).unwrap();
        let sites: Vec<_> = config.sites.iter().collect();
        let (name, upstream) = ("mixer.example.org", "http://127.0.0.1:8490");
        assert_eq!(sites, [(&name.to_string(), &upstream.to_string())]);
        assert_eq!(config.trusted_hosts(), ["foh.example.org"]);
        assert!(Config::parse(tls, &data()).unwrap().sites.is_empty());
        let to = |name: &str, upstream: &str| format!("\"{name}\" = \"{upstream}\"");
        assert!(Config::parse(&table(&to(name, "http://127.0.0.1")), &data()).is_ok());
        let taken = "is already a name of this hub";
        for (text, message) in [
            (format!("[sites]\n{row}\n"), "[sites] needs [tls]"),
            (table(&to("mixer", upstream)), "a DNS name like"),
            (table(&to("FOH.example.org", upstream)), taken),
            (table(&to("AbleSet.example.org", upstream)), taken),
            (
                table(&format!("{row}\n{}", to("Mixer.example.org", upstream))),
                taken,
            ),
            (
                format!("allowed_hosts = [\"mixer.example.org\"]\n{}", table(row)),
                taken,
            ),
            (table(&to("mixer.example.net", upstream)), "(the same site)"),
            (
                table(&to(name, "http://10.0.0.7:8490")),
                "a loopback address",
            ),
            (
                table(&to(name, "http://127.0.0.1:8480")),
                "is this hub itself",
            ),
            (
                table(&to(name, "http://127.0.0.1:8443")),
                "is this hub itself",
            ),
            (
                table(&to(name, "http://127.0.0.1")).replace("8480", "80"),
                "is this hub itself",
            ),
        ] {
            let error = format!("{:#}", Config::parse(&text, &data()).unwrap_err());
            assert!(error.contains(message), "{text}: {error}");
        }
    }

    #[test]
    fn the_ableset_name_is_read_and_refused_unless_it_is_the_same_site() {
        let tls = "[tls]\nname = \"foh.example.org\"\n";
        let table = |name: &str| format!("{tls}[ableset]\nname = \"{name}\"\n");
        let config = Config::parse(&table("ableset.example.org"), &data()).unwrap();
        assert_eq!(
            config.ableset,
            Some(AbleSetCfg {
                name: "ableset.example.org".into(),
                upstream: "http://127.0.0.1:80".into(),
                access_aud: Vec::new(),
                title: "AbleSet".into(),
            })
        );
        assert_eq!(
            config.trusted_hosts(),
            vec!["foh.example.org".to_string()],
            "fohmixer's own routes never answer for it"
        );
        assert_eq!(Config::parse(tls, &data()).unwrap().ableset, None);
        for ok in ["ableset.foh.example.org", "AbleSet.Example.ORG"] {
            assert!(Config::parse(&table(ok), &data()).is_ok(), "{ok}");
        }
        for (text, message) in [
            (
                "[ableset]\nname = \"ableset.example.org\"\n".to_string(),
                "[ableset] needs [tls]",
            ),
            (table("ableset"), "a DNS name like ableset.example.org"),
            (table("FOH.example.org"), "is the [tls] name"),
            (
                format!(
                    "allowed_hosts = [\"AbleSet.example.org\"]\n{}",
                    table("ableset.example.org")
                ),
                "is in allowed_hosts",
            ),
            (table("ableset.example.net"), "(the same site)"),
            (table("a.ableset.foh.example.org"), "(the same site)"),
            (table("example.org"), "(the same site)"),
            (
                format!("{}colour = 1\n", table("a.example.org")),
                "unknown field",
            ),
        ] {
            let error = format!("{:#}", Config::parse(&text, &data()).unwrap_err());
            assert!(error.contains(message), "{text}: {error}");
        }
    }

    #[test]
    fn ablesets_upstream_and_audience_are_read_and_checked() {
        let table = |rest: &str| {
            format!(
                "[tls]\nname = \"foh.example.org\"\n\
                 [access]\nteam_domain = \"team.cloudflareaccess.com\"\naud = [\"aud-foh\"]\n\
                 [ableset]\nname = \"ableset.example.org\"\n{rest}"
            )
        };
        let text = table("upstream = \"http://[::1]:3000\"\naccess_aud = [\"aud-ableset\"]\n");
        let ableset = Config::parse(&text, &data()).unwrap().ableset.unwrap();
        assert_eq!(ableset.upstream, "http://[::1]:3000");
        assert_eq!(ableset.access_aud, vec!["aud-ableset".to_string()]);
        for (rest, message) in [
            (
                "upstream = \"http://10.0.0.5:80\"\n",
                "upstream \"http://10.0.0.5:80\"",
            ),
            ("access_aud = [\"aud foh\"]\n", "AUD tag(s)"),
            (
                "access_aud = [\"aud-foh\"]\n",
                "is fohmixer's own [access] aud",
            ),
        ] {
            let error = format!("{:#}", Config::parse(&table(rest), &data()).unwrap_err());
            assert!(error.contains(message), "{rest}: {error}");
        }
        // The audience needs [access]; without one the LAN alone is served.
        let no_access = "[tls]\nname = \"foh.example.org\"\n\
            [ableset]\nname = \"ableset.example.org\"\n";
        assert!(Config::parse(no_access, &data()).is_ok());
        let error = Config::parse(&format!("{no_access}access_aud = [\"aud-a\"]\n"), &data());
        let error = format!("{:#}", error.unwrap_err());
        assert!(error.contains("access_aud needs [access]"), "{error}");
    }

    #[test]
    fn ablesets_title_is_read_with_its_default_and_is_1_to_24_characters() {
        let title = |rest: &str| {
            let text = format!(
                "[tls]\nname = \"foh.example.org\"\n\
                 [ableset]\nname = \"ableset.example.org\"\n{rest}"
            );
            Config::parse(&text, &data()).map(|config| config.ableset.unwrap().title)
        };
        assert_eq!(title("").unwrap(), "AbleSet");
        assert_eq!(title("title = \"Setlist\"\n").unwrap(), "Setlist");
        // Characters, not bytes: Ž is two.
        let longest = "Ž".repeat(24);
        assert_eq!(title(&format!("title = \"{longest}\"\n")).unwrap(), longest);
        for rest in [
            "title = \"\"\n".to_string(),
            format!("title = \"{}\"\n", "a".repeat(25)),
        ] {
            let error = format!("{:#}", title(&rest).unwrap_err());
            assert!(
                error.contains("[ableset] title") && error.contains("1..=24 characters"),
                "{rest}: {error}"
            );
        }
    }

    #[test]
    fn presenters_server_is_read_and_needs_its_url() {
        let table = "[presenter]\nurl = \"http://10.0.0.9:8080\"\n";
        let presenter = Config::parse(table, &data()).unwrap().presenter;
        assert_eq!(
            presenter,
            Some(PresenterCfg {
                url: "http://10.0.0.9:8080".into(),
            })
        );
        assert_eq!(presenter.unwrap().base(), "http://10.0.0.9:8080");
        let slash = PresenterCfg {
            url: "http://10.0.0.9:8080/".into(),
        };
        assert_eq!(slash.base(), "http://10.0.0.9:8080");
        assert_eq!(Config::parse("", &data()).unwrap().presenter, None);
        let error = Config::parse("[presenter]\n", &data()).unwrap_err();
        assert!(format!("{error:#}").contains("url"), "{error:#}");
        let error = Config::parse(&format!("{table}title = \"x\"\n"), &data()).unwrap_err();
        assert!(format!("{error:#}").contains("title"), "{error:#}");
        let error = Config::parse("[presenter]\nurl = \"https://10.0.0.9/\"\n", &data());
        let error = format!("{:#}", error.unwrap_err());
        assert!(
            error.contains("[presenter] url") && error.contains("http://"),
            "{error}"
        );
    }

    #[test]
    fn presenters_url_is_plain_http_to_a_lan_address_or_a_name_and_nothing_after_it() {
        for url in [
            "http://10.0.0.9",
            "http://10.0.0.9/",
            "http://10.0.0.9:8080",
            "http://10.0.0.9:8080/",
            "http://192.168.1.20:65535",
            "http://172.16.0.1:80",
            "http://127.0.0.1:8080",
            "http://localhost:8080",
            "http://LOCALHOST:8080",
            "http://[::1]:8080",
            "http://[fd00::9]:8080/",
            "http://100.64.0.1:8080",
            // A name of the LAN's DNS (#339): where it leads is judged at each
            // connect (`presenter::dial`).
            "http://presenter.example.org",
            "http://presenter.example.org:8080/",
        ] {
            assert!(is_presenter_url(url), "{url}");
        }
        for url in [
            "https://10.0.0.9:8080",
            "ftp://10.0.0.9",
            "10.0.0.9:8080",
            "http://8.8.8.8:8080",
            "http://192.0.2.7:8080",
            "https://presenter.example.org",
            "http://presenter.example.org/stage",
            "http://user@presenter.example.org",
            "http://presenter..example.org",
            "http://-presenter.example.org",
            "http://user@10.0.0.9:8080",
            "http://user:pw@10.0.0.9:8080",
            "http://10.0.0.9:0",
            "http://10.0.0.9:65536",
            "http://10.0.0.9:",
            "http://10.0.0.9:8080/stage",
            "http://10.0.0.9:8080//",
            "http://10.0.0.9:8080/?a=1",
            "http://10.0.0.9:8080?a=1",
            "http://",
            "",
        ] {
            assert!(!is_presenter_url(url), "{url}");
        }
    }

    #[test]
    fn iemmixers_page_is_read_with_its_default_title_and_needs_no_tls() {
        // #166: no name of the hub's and no proxy, so no [tls] either.
        let table = "[iem]\nurl = \"https://iem.example.org/\"\n";
        assert_eq!(
            Config::parse(table, &data()).unwrap().iem,
            Some(IemCfg {
                url: "https://iem.example.org/".into(),
                title: "IEM MIXER".into(),
            })
        );
        assert_eq!(Config::parse("", &data()).unwrap().iem, None);
        let error = Config::parse("[iem]\ntitle = \"IEM\"\n", &data()).unwrap_err();
        assert!(format!("{error:#}").contains("url"), "{error:#}");
        let error = Config::parse(&format!("{table}proxy = true\n"), &data()).unwrap_err();
        assert!(format!("{error:#}").contains("proxy"), "{error:#}");
    }

    #[test]
    fn iemmixers_title_is_1_to_24_characters() {
        let title = |rest: &str| {
            let text = format!("[iem]\nurl = \"https://iem.example.org/\"\n{rest}");
            Config::parse(&text, &data()).map(|config| config.iem.unwrap().title)
        };
        assert_eq!(title("title = \"IEM\"\n").unwrap(), "IEM");
        // Characters, not bytes: Ž is two.
        let longest = "Ž".repeat(24);
        assert_eq!(title(&format!("title = \"{longest}\"\n")).unwrap(), longest);
        for rest in [
            "title = \"\"\n".to_string(),
            format!("title = \"{}\"\n", "a".repeat(25)),
        ] {
            let error = format!("{:#}", title(&rest).unwrap_err());
            assert!(
                error.contains("[iem] title") && error.contains("1..=24 characters"),
                "{rest}: {error}"
            );
        }
    }

    #[test]
    fn iemmixers_url_is_https_a_dns_name_and_no_credentials() {
        for url in [
            "https://iem.example.org",
            "https://iem.example.org/",
            "https://iem.example.org:8443/",
            "https://iem.example.org:65535/mix",
            "https://iem.example.org/mix?page=engineer",
            "https://IEM.Example.ORG/",
        ] {
            assert!(is_iem_url(url), "{url}");
        }
        for url in [
            "http://iem.example.org/",
            "ftp://iem.example.org/",
            "//iem.example.org/",
            "iem.example.org",
            "https://user@iem.example.org/",
            "https://user:secret@iem.example.org/",
            "https://iem/",
            "https://192.0.2.7/",
            "https://[::1]/",
            "https://iem.example.org:0/",
            "https://iem.example.org:65536/",
            "https://iem.example.org:/",
            "https://iem.example.org/a b",
            "https://",
            "",
        ] {
            assert!(!is_iem_url(url), "{url}");
        }
        let error = Config::parse("[iem]\nurl = \"http://iem.example.org/\"\n", &data());
        let error = format!("{:#}", error.unwrap_err());
        assert!(
            error.contains("[iem] url") && error.contains("https://"),
            "{error}"
        );
    }

    #[test]
    fn iemmixers_origin_is_its_scheme_host_and_port_without_the_path() {
        let origin = |url: &str| {
            IemCfg {
                url: url.into(),
                title: DEFAULT_IEM_TITLE.into(),
            }
            .origin()
        };
        assert_eq!(
            origin("https://iem.example.org/mix?a=1").as_deref(),
            Some("https://iem.example.org")
        );
        assert_eq!(
            origin("https://iem.example.org:8443/").as_deref(),
            Some("https://iem.example.org:8443")
        );
        assert_eq!(origin("not a url"), None);
        assert_eq!(origin("/a-path-only"), None);
    }

    #[test]
    fn ablesets_upstream_is_http_on_loopback_with_nothing_after_the_port() {
        for url in [
            "http://127.0.0.1:80",
            "http://127.0.0.1",
            "http://localhost:3000",
            "http://[::1]:65535",
        ] {
            assert!(is_upstream(url), "{url}");
        }
        for url in [
            "https://127.0.0.1:80",
            "http://192.168.1.5:80",
            "http://ableset.example.org",
            "http://127.0.0.1:80/",
            "http://127.0.0.1/app",
            "http://127.0.0.1?x=1",
            "http://127.0.0.1#x",
            "http://user@127.0.0.1",
            "http://127.0.0.1:0",
            "http://127.0.0.1:65536",
            "http://127.0.0.1:",
            "http://",
            "127.0.0.1:80",
        ] {
            assert!(!is_upstream(url), "{url}");
        }
    }

    #[test]
    fn the_same_site_is_one_label_beside_or_under_the_tls_name() {
        for (tls, name) in [
            ("foh.example.org", "ableset.example.org"),
            ("foh.example.org", "ableset.foh.example.org"),
            ("FOH.example.org", "ableset.EXAMPLE.org"),
            ("example.org", "ableset.example.org"),
        ] {
            assert!(same_site_name(tls, name), "{tls} {name}");
        }
        for (tls, name) in [
            // A sibling under a top-level domain is another site.
            ("example.org", "ableset.org"),
            ("foh.example.org", "ableset.example.net"),
            ("foh.example.org", "a.b.example.org"),
            ("foh.example.org", "a.ableset.foh.example.org"),
            ("foh.example.org", "example.org"),
            ("foh.example.org", "org"),
        ] {
            assert!(!same_site_name(tls, name), "{tls} {name}");
        }
    }

    #[test]
    fn a_dns_name_has_two_labels_and_no_address() {
        for name in [
            "foh.example.org",
            "FOH.Example.org",
            "a-b.example.org",
            "x.co",
            "e2e.cloudflareaccess.test",
            &format!("{}.org", "a".repeat(63)),
        ] {
            assert!(is_dns_name(name), "{name}");
        }
        for name in [
            "",
            "foh",
            "foh.",
            ".foh.org",
            "foh..org",
            "-foh.org",
            "foh-.org",
            "foh.org-",
            "f_h.org",
            "foh.example.org:443",
            "10.0.0.5",
            "foh.123",
            &format!("{}.org", "a".repeat(64)),
        ] {
            assert!(!is_dns_name(name), "{name}");
        }
        // 253 characters is the longest name.
        let long = |last: usize| {
            format!(
                "{}.{}.{}.{}.org",
                "a".repeat(63),
                "b".repeat(63),
                "c".repeat(63),
                "d".repeat(last)
            )
        };
        assert_eq!(long(57).len(), 253);
        assert!(is_dns_name(&long(57)));
        assert!(!is_dns_name(&long(58)));
    }

    #[test]
    fn a_fetched_url_is_https_or_http_on_loopback() {
        for url in [
            "https://team.cloudflareaccess.com/cdn-cgi/access/certs",
            "http://127.0.0.1:20241/ready",
            "http://localhost:9/x",
            "http://[::1]:9/x",
            "http://127.1.2.3/",
        ] {
            assert!(url_allowed(url), "{url}");
        }
        for url in [
            "http://10.0.0.5:20241/ready",
            "http://example.org/",
            "ftp://127.0.0.1/",
            "/relative",
            "not a url",
            "",
        ] {
            assert!(!url_allowed(url), "{url}");
        }
    }

    #[test]
    fn load_reads_the_file_or_takes_the_defaults() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            Config::load(dir.path()).unwrap(),
            Config::defaults(dir.path())
        );
        std::fs::write(dir.path().join(CONFIG_FILE), "http_port = 8500\n").unwrap();
        let config = Config::load(dir.path()).unwrap();
        assert_eq!(config.http_port, 8500);
        assert_eq!(config.data_dir, dir.path());
        std::fs::write(dir.path().join(CONFIG_FILE), "http_port = 70000\n").unwrap();
        let error = format!("{:#}", Config::load(dir.path()).unwrap_err());
        assert!(error.starts_with("config "), "{error}");
        assert!(error.contains(CONFIG_FILE), "{error}");
    }

    #[test]
    fn an_aud_tag_is_letters_digits_hyphens_and_underscores() {
        for good in ["a", "aud-1", "A_b-9", &"f".repeat(64)] {
            assert!(is_aud(good), "{good}");
        }
        for bad in [
            "",
            " ",
            "aud 1",
            "aud.1",
            "aud\"1",
            "aud\n",
            "aud/1",
            "aud\u{e9}",
        ] {
            assert!(!is_aud(bad), "{bad:?}");
        }
    }

    #[test]
    fn a_config_file_is_checked_as_the_hub_reads_it() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("new.toml");
        assert!(
            format!("{:#}", Config::check_file(&file).unwrap_err()).starts_with("reading config ")
        );
        std::fs::write(&file, "http_port = 8500\n").unwrap();
        Config::check_file(&file).unwrap();
        std::fs::write(
            &file,
            "http_port = 8480\n[tls]\nname = \"foh.example.org\"\nport = 8480\n",
        )
        .unwrap();
        let error = format!("{:#}", Config::check_file(&file).unwrap_err());
        assert!(error.starts_with("config "), "{error}");
        assert!(error.contains("new.toml"), "{error}");
        assert!(
            error.ends_with("[tls] port 8480 is the HTTP port"),
            "{error}"
        );
    }

    #[test]
    fn an_unreadable_config_is_an_error_not_the_defaults() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(CONFIG_FILE)).unwrap();
        let error = format!("{:#}", Config::load(dir.path()).unwrap_err());
        assert!(error.starts_with("reading config "), "{error}");
    }

    #[test]
    fn the_companion_table_is_read_with_its_defaults() {
        let config = Config::parse("[companion]\nhost = \"10.0.0.7\"\n", &data()).unwrap();
        let deck = config.companion.unwrap();
        assert_eq!(
            deck,
            CompanionCfg {
                host: "10.0.0.7".into(),
                port: 16622,
                columns: 8,
                rows: 4,
                bitmap_px: 144,
                title: "Stream Deck".into(),
            }
        );
        assert_eq!(deck.keys(), 32);
        let full = Config::parse(
            "[companion]\nhost = \"companion.example.org\"\nport = 16700\ncolumns = 5\nrows = 3\n\
             bitmap_px = 72\ntitle = \"Deck\"\n",
            &data(),
        )
        .unwrap()
        .companion
        .unwrap();
        assert_eq!(
            (
                full.host.as_str(),
                full.port,
                full.columns,
                full.rows,
                full.bitmap_px,
                full.title.as_str()
            ),
            ("companion.example.org", 16700, 5, 3, 72, "Deck")
        );
        assert_eq!(full.keys(), 15);
        assert_eq!(Config::parse("", &data()).unwrap().companion, None);
    }

    #[test]
    fn a_bad_companion_table_is_refused_at_its_bounds() {
        let table = |extra: &str| format!("[companion]\nhost = \"10.0.0.7\"\n{extra}");
        for (text, message) in [
            (
                "[companion]\nport = 1\n".to_string(),
                "missing field `host`",
            ),
            (
                "[companion]\nhost = \"\"\n".to_string(),
                "[companion] host \"\"",
            ),
            (
                "[companion]\nhost = \"a b\"\n".to_string(),
                "[companion] host \"a b\"",
            ),
            (
                "[companion]\nhost = \"a\\\"b\"\n".to_string(),
                "[companion] host \"a\\\"b\"",
            ),
            (table("port = 0\n"), "[companion] port 0"),
            (table("columns = 0\n"), "[companion] columns 0: 1..=16"),
            (table("columns = 17\n"), "[companion] columns 17: 1..=16"),
            (table("rows = 0\n"), "[companion] rows 0: 1..=8"),
            (table("rows = 9\n"), "[companion] rows 9: 1..=8"),
            (
                table("bitmap_px = 31\n"),
                "[companion] bitmap_px 31: 32..=512",
            ),
            (
                table("bitmap_px = 513\n"),
                "[companion] bitmap_px 513: 32..=512",
            ),
            (
                table("title = \"\"\n"),
                "[companion] title \"\": 1..=24 characters",
            ),
            (
                table("title = \"Stream Deck of the FOH 12\"\n"),
                "1..=24 characters",
            ),
            (table("colour = 1\n"), "unknown field"),
        ] {
            let error = format!("{:#}", Config::parse(&text, &data()).unwrap_err());
            assert!(error.contains(message), "{text}: {error}");
        }
        for ok in [
            "columns = 1\nrows = 1\nbitmap_px = 32\n",
            "columns = 16\nrows = 8\nbitmap_px = 512\n",
            // 24 characters, one of them not ASCII: characters, not bytes.
            "title = \"Stream Deck of the FOH Ž\"\n",
        ] {
            assert!(Config::parse(&table(ok), &data()).is_ok(), "{ok}");
        }
    }

    #[test]
    fn lufs_port_defaults_to_39110() {
        assert_eq!(Config::parse("", &data()).unwrap().lufs.port, 39110);
        assert_eq!(Config::parse("[lufs]\n", &data()).unwrap().lufs.port, 39110);
        assert_eq!(
            Config::defaults(&data()).lufs,
            LufsCfg {
                port: 39110,
                sweep: Some(40_000..50_000)
            }
        );
        assert_eq!(
            Config::parse("[lufs]\nport = 39120\n", &data())
                .unwrap()
                .lufs,
            LufsCfg {
                port: 39120,
                sweep: Some(40_000..50_000)
            }
        );
    }

    #[test]
    fn the_start_sweep_covers_the_devices_poll_ports_and_is_no_config_key() {
        // #264, the DECIDED of 26.11: every hub sweeps the ports a device
        // draws its poll port from (the patches' `random 10000` + `40000`);
        // only a test narrows it or turns it off (a sweep reaches every
        // socket in its range, other tests' too).
        let range = fohmixer_proto::lufs::wire::POLL_PORT_MIN
            ..fohmixer_proto::lufs::wire::POLL_PORT_MIN
                + fohmixer_proto::lufs::wire::POLL_PORT_SPAN;
        assert_eq!(range, 40_000..50_000);
        assert_eq!(default_sweep(), Some(range.clone()));
        assert_eq!(
            Config::parse("[lufs]\n", &data()).unwrap().lufs.sweep,
            Some(range)
        );
        let refused = Config::parse("[lufs]\nsweep = false\n", &data()).unwrap_err();
        assert!(refused.to_string().contains("sweep"), "{refused}");
    }

    #[test]
    fn listen_port_defaults_to_39111_and_an_old_select_port_is_ignored() {
        let defaults = ListenCfg {
            port: 39111,
            sweep: default_sweep(),
        };
        assert_eq!(Config::parse("", &data()).unwrap().listen, defaults);
        assert_eq!(
            Config::parse("[listen]\n", &data()).unwrap().listen,
            defaults
        );
        assert_eq!(Config::defaults(&data()).listen, defaults);
        assert_eq!(
            Config::parse("[listen]\nport = 0\n", &data())
                .unwrap()
                .listen,
            ListenCfg {
                port: 0,
                sweep: default_sweep(),
            }
        );
        // A config installed before the devices asked over HTTP (#210).
        assert_eq!(
            Config::parse("[listen]\nport = 39120\nselect_port = 39112\n", &data())
                .unwrap()
                .listen,
            ListenCfg {
                port: 39120,
                sweep: default_sweep(),
            }
        );
        assert!(Config::parse("[listen]\nhost = \"0.0.0.0\"\n", &data()).is_err());
        // #264: the start sweep's range is no config key (the devices'
        // whole range, as the LUFS listener's; only a test narrows it).
        assert!(Config::parse("[listen]\nsweep = false\n", &data()).is_err());
    }

    #[test]
    fn dfbs_folder_is_its_installers_unless_the_table_names_another() {
        let installers = Path::new(r"C:\ProgramData\dfb");
        assert_eq!(Config::defaults(&data()).dfb.folder, installers);
        assert_eq!(Config::parse("", &data()).unwrap().dfb.folder, installers);
        let other = Config::parse("[dfb]\nfolder = '/tmp/dfb'\n", &data()).unwrap();
        assert_eq!(other.dfb.folder, Path::new("/tmp/dfb"));
        for bad in ["[dfb]\n", "[dfb]\nfolder = 'a'\nport = 1\n"] {
            assert!(Config::parse(bad, &data()).is_err(), "{bad}");
        }
    }

    #[test]
    fn claps_default_to_its_ports_and_one_pitch() {
        let defaults = ClapsCfg {
            port: 39113,
            device_port: 39114,
            notes: vec![50],
        };
        assert_eq!(Config::parse("", &data()).unwrap().claps, defaults);
        assert_eq!(Config::parse("[claps]\n", &data()).unwrap().claps, defaults);
        assert_eq!(Config::defaults(&data()).claps, defaults);
        assert_eq!(
            Config::parse(
                "[claps]\nport = 0\ndevice_port = 40000\nnotes = [52, 57]\n",
                &data()
            )
            .unwrap()
            .claps,
            ClapsCfg {
                port: 0,
                device_port: 40000,
                notes: vec![52, 57],
            }
        );
        assert!(Config::parse("[claps]\nport = 0\ndevice_port = 0\n", &data()).is_ok());
        // As many pitches as there may be, up to the highest one.
        let most = "[claps]\nnotes = [1, 2, 3, 4, 5, 6, 7, 127]\n";
        assert_eq!(
            Config::parse(most, &data()).unwrap().claps.notes,
            [1, 2, 3, 4, 5, 6, 7, 127]
        );
    }

    #[test]
    fn claps_refuses_bad_pitches_equal_ports_and_unknown_keys() {
        for (text, says) in [
            ("[claps]\nnotes = []\n", "1 to 8 pitches, has 0"),
            (
                "[claps]\nnotes = [1, 2, 3, 4, 5, 6, 7, 8, 9]\n",
                "1 to 8 pitches, has 9",
            ),
            ("[claps]\nnotes = [128]\n", "128 is no MIDI note"),
            (
                "[claps]\nport = 40000\ndevice_port = 40000\n",
                "must differ, both are 40000",
            ),
        ] {
            let error = format!("{:#}", Config::parse(text, &data()).unwrap_err());
            assert!(error.contains(says), "{text}: {error}");
        }
        assert!(Config::parse("[claps]\nnotes = [300]\n", &data()).is_err());
        assert!(Config::parse("[claps]\nhost = \"0.0.0.0\"\n", &data()).is_err());
    }

    /// A `[takes]` table with `rest` after its instance.
    fn takes_text(rest: &str) -> String {
        format!("[takes]\ninstance = \"band\"\n{rest}\n")
    }

    #[test]
    fn takes_name_their_tracks_and_without_the_table_there_are_none() {
        assert_eq!(Config::parse("", &data()).unwrap().takes, None);
        assert_eq!(Config::defaults(&data()).takes, None);
        let text = takes_text(
            r#"switch = "TAKES #"
pairs = [
  { vocal = "Vox 1", helper = "Vox 1 REC take" },
  { vocal = "Vox 2", helper = "Vox 2 REC take" },
]"#,
        );
        let pair = |n: u32| TakesPair {
            vocal: format!("Vox {n}"),
            helper: format!("Vox {n} REC take"),
        };
        assert_eq!(
            Config::parse(&text, &data()).unwrap().takes,
            Some(TakesCfg {
                instance: "band".into(),
                switch: "TAKES #".into(),
                pairs: vec![pair(1), pair(2)],
            })
        );
    }

    #[test]
    fn takes_refuses_a_missing_an_unknown_and_a_wrong_key_by_name() {
        let one = r#"pairs = [{ vocal = "Vox 1", helper = "Vox 1 REC take" }]"#;
        for (rest, says) in [
            (one.to_string(), "missing field `switch`"),
            (r#"switch = "S""#.to_string(), "missing field `pairs`"),
            (
                "switch = \"S\"\npairs = [{ vocal = \"Vox 1\" }]".to_string(),
                "missing field `helper`",
            ),
            (
                format!("switch = \"S\"\nlead = 4\n{one}"),
                "unknown field `lead`",
            ),
            (
                "switch = \"S\"\npairs = [{ vocal = \"A\", helper = \"B\", slot = 1 }]".to_string(),
                "unknown field `slot`",
            ),
            (format!("switch = \" \"\n{one}"), "[takes] switch"),
            (
                "switch = \"S\"\npairs = []".to_string(),
                "[takes] pairs: at least one",
            ),
            (
                "switch = \"S\"\npairs = [{ vocal = \"A\", helper = \"\" }]".to_string(),
                "name a track each",
            ),
            (
                "switch = \"S\"\npairs = [{ vocal = \"\", helper = \"A\" }]".to_string(),
                "name a track each",
            ),
            (
                "switch = \"S\"\npairs = [{ vocal = \"A\", helper = \"A\" }]".to_string(),
                "[takes] the track \"A\" is named twice",
            ),
            (
                "switch = \"B\"\npairs = [{ vocal = \"A\", helper = \"B\" }]".to_string(),
                "[takes] the track \"B\" is named twice",
            ),
        ] {
            let error = format!(
                "{:#}",
                Config::parse(&takes_text(&rest), &data()).unwrap_err()
            );
            assert!(error.contains(says), "{rest}: {error}");
        }
        let other = takes_text(&format!("switch = \"S\"\n{one}")).replace("band", "stage");
        let error = format!("{:#}", Config::parse(&other, &data()).unwrap_err());
        assert!(error.contains("[takes] instance \"stage\""), "{error}");
        let none = format!("[takes]\nswitch = \"S\"\n{one}\n");
        let error = format!("{:#}", Config::parse(&none, &data()).unwrap_err());
        assert!(error.contains("missing field `instance`"), "{error}");
    }

    /// A `[review]` table with `rest` after its needed keys, its folder in
    /// the test's data folder (a whole path on every system).
    fn review_text(rest: &str) -> String {
        let folder = std::env::temp_dir().join("review");
        format!(
            r#"[review]
instance = "master"
track = "Band In"
path = [
  {{ instance = "band", track = "To Hall" }},
  {{ instance = "master", track = "Band In" }},
]
songs = "band"
folder = '{}'
{rest}
"#,
            folder.display()
        )
    }

    #[test]
    fn a_review_names_its_track_and_songs_and_has_the_decided_limits() {
        assert_eq!(Config::parse("", &data()).unwrap().review, None);
        assert_eq!(Config::defaults(&data()).review, None);
        let review = |rest: &str| Config::parse(&review_text(rest), &data()).unwrap().review;
        let way = |instance: &str, track: &str| ReviewWayCfg {
            instance: instance.into(),
            track: track.into(),
            strip: None,
        };
        let plain = ReviewCfg {
            instance: "master".into(),
            track: "Band In".into(),
            path: vec![way("band", "To Hall"), way("master", "Band In")],
            songs: "band".into(),
            folder: std::env::temp_dir().join("review"),
            keep_days: 365,
            max_gb: 60,
            min_free_gb: 20,
            services: vec![
                ServiceTime::new(Weekday::Sunday, 10, 0),
                ServiceTime::new(Weekday::Thursday, 19, 0),
            ],
            backing: None,
            hall: None,
            hall_strip: None,
            unheard: Vec::new(),
        };
        assert_eq!(review(""), Some(plain.clone()));
        assert_eq!(plain.tap(), Some(1));
        let limits = plain.limits();
        assert_eq!(
            (limits.keep_days, limits.max_bytes, limits.min_free_bytes),
            (365, 60_000_000_000, 20_000_000_000)
        );
        let other = review("keep_days = 30\nmax_gb = 5\nmin_free_gb = 0").unwrap();
        assert_eq!(
            (other.keep_days, other.max_gb, other.min_free_gb),
            (30, 5, 0)
        );
        let named = "services = [\"sat 18:30\"]\nbacking = \"BACKING\"\nunheard = [\"AIR\"]";
        let named = review(named).unwrap();
        let saturday = ServiceTime::new(Weekday::Saturday, 18, 30);
        assert_eq!(named.services, [saturday]);
        assert_eq!(named.backing.as_deref(), Some("BACKING"));
        assert_eq!(named.unheard, ["AIR"]);
        assert_eq!(review("services = []").unwrap().services, []);
    }

    #[test]
    fn a_review_refuses_a_missing_an_unknown_and_a_wrong_key_by_name() {
        let whole = review_text("");
        for (text, says) in [
            (
                whole.replace("track = \"Band In\"\npath", "path"),
                "missing field `track`",
            ),
            (whole.replace("path = [", "way = ["), "unknown field `way`"),
            (
                whole.replace(", track = \"To Hall\"", ""),
                "missing field `track`",
            ),
            (
                whole.replace("track = \"To Hall\"", "track = \"To Hall\", kind = 1"),
                "unknown field `kind`",
            ),
            (
                whole.replace("songs = \"band\"\n", ""),
                "missing field `songs`",
            ),
            (review_text("bitrate = 1"), "unknown field `bitrate`"),
            (whole.replace("\"Band In\"", "\" \""), "[review] track"),
            (
                whole.replace("\"master\"", "\"stage\""),
                "[review] instance \"stage\"",
            ),
            (
                whole.replace("songs = \"band\"", "songs = \"stage\""),
                "[review] songs \"stage\"",
            ),
            (
                whole.replace("{ instance = \"band\"", "{ instance = \"stage\""),
                "[review] path instance \"stage\"",
            ),
            (
                whole.replace("track = \"Band In\" }", "track = \"PA\" }"),
                "[review] path: the track recorded",
            ),
            (
                whole.replace(
                    "{ instance = \"band\", track = \"To Hall\" }",
                    "{ instance = \"master\", track = \"Band In\" }",
                ),
                "[review] path: \"Band In\" is in it twice",
            ),
            (
                whole
                    .lines()
                    .map(|line| match line.starts_with("folder") {
                        true => "folder = \"rec\"\n".to_string(),
                        false => format!("{line}\n"),
                    })
                    .collect(),
                "[review] folder rec: a whole path",
            ),
            (
                review_text("keep_days = 0"),
                "[review] keep_days and max_gb",
            ),
            (review_text("max_gb = 0"), "[review] keep_days and max_gb"),
            (review_text("backing = \" \""), "[review] backing"),
            (review_text("services = [\"sun\"]"), "a service time is"),
            (review_text("services = \"sun 10:00\""), "invalid type"),
            (review_text("[listen]\nport = 0"), "[review] needs Listen"),
        ] {
            let error = format!("{:#}", Config::parse(&text, &data()).unwrap_err());
            assert!(error.contains(says), "{text}: {error}");
        }
    }

    const LOCK: &str = r#"[lock]
url = "https://rig.example.org/api/locks"
who = "band/mixer"
sets = [{ instance = "band", id = "band-live" }, { instance = "master", id = "master-live" }]
"#;

    #[test]
    fn the_sets_locks_by_their_instance() {
        let lock = Config::parse(LOCK, &data()).unwrap().lock.unwrap();
        assert_eq!(lock.url, "https://rig.example.org/api/locks");
        assert_eq!(lock.who, "band/mixer");
        let sets: Vec<(&str, &str)> = lock
            .sets
            .iter()
            .map(|set| (set.instance.as_str(), set.id.as_str()))
            .collect();
        assert_eq!(sets, [("band", "band-live"), ("master", "master-live")]);
        assert_eq!(Config::parse("", &data()).unwrap().lock, None);
        for (was, new, says) in [
            ("https://", "http://", "[lock] url"),
            ("band/mixer", "", "[lock] needs who"),
            ("\"band\"", "\"x\"", "[lock] \"x\" is none"),
            ("\"master\"", "\"band\"", "one id for each set"),
            ("master-live", "band-live", "one id for each set"),
            ("master-live", "", "one id for each set"),
            ("who =", "name =", "unknown field `name`"),
            (
                "sets = [{ instance = \"band\", id = \"band-live\" }, { instance = \"master\", id = \"master-live\" }]",
                "sets = []",
                "at least one of sets",
            ),
        ] {
            let error = Config::parse(&LOCK.replace(was, new), &data()).unwrap_err();
            let error = format!("{error:#}");
            assert!(error.contains(says), "{new}: {error}");
        }
    }

    /// `[happening]` (#334) on the default instances.
    const HAPPENING: &str = r#"[happening]
speech = [{ instance = "master", label = "Hand1" }]
music = [{ instance = "band", label = "PA BAND" }]
songs = "band"
"#;

    const VOICE: &str = r#"[voice]
instance = "master"
mics = [{ instance = "master", track = "Voice In" }, { instance = "band", track = "Vox 1 REC take" }]
folder = "/data/voice"
events = "https://rig.example.org/api/events"
silence = [
    { anchor = { kind = "return", name = "PA" } },
    { anchor = { kind = "track", name = "Ceiling" }, path = "devices[name=Utility] parameters[name=Mute]" },
]
"#;

    #[test]
    fn the_voices_and_the_halls_mutes() {
        let whole = format!("{VOICE}{LOCK}{HAPPENING}");
        let voice = Config::parse(&whole, &data()).unwrap().voice.unwrap();
        assert_eq!(voice.instance, "master");
        let mics = voice
            .mics
            .iter()
            .map(|mic| (&mic.instance[..], &mic.track[..]));
        let named = [("master", "Voice In"), ("band", "Vox 1 REC take")];
        assert_eq!(mics.collect::<Vec<_>>(), named);
        assert_eq!(voice.folder, PathBuf::from("/data/voice"));
        assert_eq!(voice.min_free_gb, 40);
        let ceiling = SilenceCfg {
            anchor: Anchor::Track {
                name: "Ceiling".into(),
            },
            path: Some("devices[name=Utility] parameters[name=Mute]".into()),
        };
        assert_eq!(voice.silence.len(), 2);
        assert_eq!(voice.silence[1], ceiling);
        assert_eq!(voice.silence[0].path, None);
        assert_eq!(Config::parse(LOCK, &data()).unwrap().voice, None);

        let with = |was: &str, new: &str| whole.replacen(was, new, 1);
        let mutes = &VOICE[VOICE.find("silence").unwrap()..];
        let mics = &VOICE[VOICE.find("mics").unwrap()..VOICE.find("folder").unwrap()];
        let many = |count| {
            let mic = |n| format!("{{ instance = \"band\", track = \"Vox {n}\" }}");
            let all: Vec<_> = (0..count).map(mic).collect();
            with(mics, &format!("mics = [{}]\n", all.join(", ")))
        };
        let most = Config::parse(&many(MICS), &data()).unwrap().voice.unwrap();
        assert_eq!(most.mics.len(), MICS);
        for (text, says) in [
            (with("\"master\"", "\"x\""), "[voice] \"x\" is none"),
            (with("\"band\"", "\"y\""), "[voice] \"y\" is none"),
            (many(0), "[voice] mics: one to 8"),
            (many(MICS + 1), "[voice] mics: one to 8"),
            (with("Voice In", " "), "[voice] mics: a track's name"),
            (
                with(
                    "{ instance = \"band\", track = \"Vox 1 REC take\" }",
                    "{ instance = \"master\", track = \"Voice In\" }",
                ),
                "[voice] mics: \"Voice In\" is there twice",
            ),
            (
                with("/data/voice", "voice"),
                "[voice] folder voice: a whole path",
            ),
            (
                with(mutes, "silence = []\n"),
                "[voice] silence: at least one mute of \"master\"",
            ),
            (
                with("devices[name=Utility]", "devices -1"),
                "[voice] silence: ",
            ),
            (
                with("https://rig.example.org/api/events", "events"),
                "[voice] events",
            ),
            (with("folder =", "dir ="), "unknown field `dir`"),
            (format!("{VOICE}{HAPPENING}"), "[voice] needs [lock]"),
            (format!("{VOICE}{LOCK}"), "[voice] needs [happening]"),
            (
                format!("{whole}[listen]\nport = 0\n"),
                "[voice] needs Listen",
            ),
        ] {
            let error = format!("{:#}", Config::parse(&text, &data()).unwrap_err());
            assert!(error.contains(says), "{text}: {error}");
        }
    }

    #[test]
    fn the_halls_mutes_are_those_of_what_stands_in_its_place() {
        // #385: both in one file, so a change of the mixer needs none here.
        let strip = |id: &str| format!("{{ anchor = {{ kind = \"strip\", id = {id:?} }} }}");
        let strips = format!("{}, {}", strip("strip:pa"), strip("strip:ceiling"));
        let lives = &VOICE[VOICE.find("silence = [").unwrap() + 11..VOICE.len() - 2];
        let text = |mutes: &str, instance: &str| {
            let band = "[[instances]]\nname = \"band\"\nport = 39101\n";
            let strip = "track = \"Voice In\", strip = \"strip:hand\"";
            let voice = VOICE
                .replace(lives, mutes)
                .replace("track = \"Voice In\"", strip);
            format!("{band}[[instances]]\nname = \"master\"\n{instance}\n{voice}{LOCK}{HAPPENING}")
        };
        let both = format!("{lives}    {strips},\n");
        let (live, mixer) = ("port = 39102", "mixer = \"http://127.0.0.1:8500\"");
        let at = |mutes: &str, instance: &str| {
            let config = Config::parse(&text(mutes, instance), &data())?;
            anyhow::Ok(config.voice.unwrap().silence)
        };
        let tracks = at(&both, live).unwrap();
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks, at(lives, live).unwrap());
        let mute = |id: &str| SilenceCfg {
            anchor: Anchor::Strip { id: id.into() },
            path: None,
        };
        let named = [mute("strip:pa"), mute("strip:ceiling")];
        assert_eq!(at(&both, mixer).unwrap(), named);
        assert_eq!(at(&strips, mixer).unwrap(), named);
        // One way of the hall would stay open.
        let half = format!("{lives}    {},\n", strip("strip:pa"));
        assert_eq!(at(&half, live).unwrap(), tracks);
        // One of each is a whole hall too.
        let first = lives.split_inclusive("},\n").next().unwrap();
        let single = format!("{first}    {},\n", strip("strip:pa"));
        assert_eq!(at(&single, mixer).unwrap(), named[..1]);
        let at_least = "at least one mute of \"master\"";
        let fewer = "1 mute of the mixer \"master\", 2 of the Live";
        for (mutes, instance, says) in [
            (lives, mixer, at_least),
            (&strips, live, at_least),
            (&half, mixer, fewer),
        ] {
            let error = at(mutes, instance).unwrap_err().to_string();
            assert!(error.contains(says), "{error}");
        }
    }

    #[test]
    fn a_recorded_track_is_a_strip_while_a_mixer_stands_in_its_place() {
        // #385: the tables hold both names, so a change of the mixer needs
        // none here.
        let lives = "[[instances]]\nname = \"band\"\nport = 39101\n";
        let master = |way: &str| format!("{lives}[[instances]]\nname = \"master\"\n{way}\n");
        let live = master("port = 39102");
        let mixer = master("mixer = \"http://127.0.0.1:8500\"");
        let strip = |text: &str, track: &str, id: &str| {
            let track = format!("track = {track:?} }}");
            let with = track.replace(" }", &format!(", strip = {id:?} }}"));
            assert!(text.contains(&track), "{text}");
            text.replace(&track, &with)
        };
        let parse = |text: String| Config::parse(&text, &data());

        let review = format!("{}{HAPPENING}", review_text("hall = \"Hall Play\""));
        let both = strip(&review, "Band In", "strip:band");
        let at = |text: &str| parse(text.to_string()).unwrap().review.unwrap();
        let (on, off) = (at(&format!("{mixer}{both}")), at(&format!("{live}{both}")));
        assert_eq!(on.heard(), "strip:band");
        assert_eq!(on.path[0].strip, None, "the band's Live stays a Live");
        assert_eq!(on.path[1].strip.as_deref(), Some("strip:band"));
        assert_eq!(on.path[1].track, "Band In", "the files keep its name");
        assert_eq!(on.hall, None, "no track of a Live plays there");
        assert_eq!(on.hall_strip, None, "and it has no strip that does");
        assert_eq!(off.heard(), "Band In");
        assert_eq!(off.path[1].strip, None);
        assert_eq!(off.hall.as_deref(), Some("Hall Play"));
        assert_eq!(off, at(&format!("{live}{review}")));

        // The strip that plays a recording in the hall.
        let plays = |id: &str| {
            let hall = format!("hall = \"Hall Play\"\nhall_strip = {id:?}");
            let text = format!("{}{HAPPENING}", review_text(&hall));
            strip(&text, "Band In", "strip:band")
        };
        let on = parse(format!("{mixer}{}", plays("strip:review"))).unwrap();
        assert!(on.hall());
        let on = on.review.unwrap();
        assert_eq!(on.hall_strip.as_deref(), Some("strip:review"));
        assert_eq!(on.hall, None);
        assert_eq!(off, at(&format!("{live}{}", plays("strip:review"))));
        let strip_alone = plays("strip:review").replace("hall = \"Hall Play\"\n", "");
        assert!(parse(format!("{mixer}{strip_alone}")).unwrap().hall());
        assert!(!parse(format!("{live}{strip_alone}")).unwrap().hall());
        let quiet = strip_alone.replace(HAPPENING, "");
        for (text, says) in [
            (plays(" "), "[review] hall_strip: a strip's id is needed"),
            (plays("strip:band"), "is on the mix's own way"),
            (quiet, "[review] hall_strip needs [happening]"),
        ] {
            let error = format!("{:#}", parse(format!("{mixer}{text}")).unwrap_err());
            assert!(error.contains(says), "{error}");
        }

        let mute = "{ anchor = { kind = \"strip\", id = \"strip:pa\" } },\n";
        let mutes = format!("{mute}{mute}]");
        let voice = format!("{VOICE}{LOCK}{HAPPENING}").replace("\n]", &format!("\n{mutes}"));
        let both = strip(&voice, "Voice In", "strip:hand");
        let heard = |text: String| {
            let voice = parse(text).unwrap().voice.unwrap();
            voice
                .mics
                .iter()
                .map(|mic| mic.heard().to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            heard(format!("{mixer}{both}")),
            ["strip:hand", "Vox 1 REC take"]
        );
        assert_eq!(
            heard(format!("{live}{both}")),
            ["Voice In", "Vox 1 REC take"]
        );

        let empty = strip(&voice, "Voice In", " ");
        for (table, text) in [("review", &review), ("voice", &voice), ("voice", &empty)] {
            let error = parse(format!("{mixer}{text}")).unwrap_err().to_string();
            let why = "\"master\" is a mixer, its strip's id is needed";
            assert!(
                error.starts_with(&format!("[{table}] ")) && error.ends_with(why),
                "{error}"
            );
        }
    }

    #[test]
    fn a_recording_is_played_in_the_hall_from_a_track_of_its_own() {
        let parse = |text: String| Config::parse(&text, &data());
        let hall = |name: &str| format!("{}{HAPPENING}", review_text(&format!("hall = {name:?}")));
        let config = parse(hall("Hall Play")).unwrap();
        assert!(config.hall());
        let review = config.review.unwrap();
        assert_eq!(review.hall.as_deref(), Some("Hall Play"));
        assert!(!parse(review_text("")).unwrap().hall());
        assert!(!Config::defaults(&data()).hall());
        // A track of the band's Live may have the same name.
        assert!(parse(hall("To Hall")).unwrap().hall());
        let one_live =
            hall("Hall Play").replace("songs = \"band\"\nfolder", "songs = \"master\"\nfolder");
        for (text, says) in [
            (hall(" "), "[review] hall: a track's name"),
            (hall("Band In"), "is on the mix's own way"),
            (one_live, "the songs' Live set cannot play it"),
            (review_text("hall = \"Hall Play\""), "needs [happening]"),
        ] {
            let error = format!("{:#}", parse(text).unwrap_err());
            assert!(error.contains(says), "{error}");
        }
    }

    #[test]
    fn what_goes_on_is_told_from_the_strips_named() {
        let config = Config::parse(HAPPENING, &data()).unwrap();
        let strip = |instance: &str, label: &str| HappeningStripCfg {
            instance: instance.into(),
            label: label.into(),
        };
        assert_eq!(
            config.happening,
            Some(HappeningCfg {
                speech: vec![strip("master", "Hand1")],
                music: vec![strip("band", "PA BAND")],
                songs: "band".into(),
            })
        );
        assert_eq!(Config::parse("", &data()).unwrap().happening, None);
    }

    #[test]
    fn what_goes_on_refuses_a_missing_an_unknown_and_a_wrong_key_by_name() {
        let strip =
            |set: &str, label: &str| format!("{{ instance = \"{set}\", label = \"{label}\" }}");
        let (hand, band) = (strip("master", "Hand1"), strip("band", "PA BAND"));
        for (was, new, says) in [
            (hand.as_str(), String::new(), "[happening] speech: at least"),
            (&band, String::new(), "[happening] music: at least"),
            (&hand, strip("x", "Hand1"), "[happening] \"x\" is none"),
            (&band, strip("y", "PA BAND"), "[happening] \"y\" is none"),
            (
                "songs = \"band\"",
                "songs = \"z\"".into(),
                "[happening] \"z\" is none",
            ),
            ("songs = \"band\"", String::new(), "missing field `songs`"),
            (
                ", label = \"Hand1\"",
                String::new(),
                "missing field `label`",
            ),
            (
                "label = \"Hand1\"",
                "track = \"Hand1\"".into(),
                "unknown field `track`",
            ),
            ("songs", "quiet = 3\nsongs".into(), "unknown field `quiet`"),
            (
                "[happening]",
                "[lufs]\nport = 0\n[happening]".into(),
                "[happening] needs the loudness devices",
            ),
        ] {
            let text = HAPPENING.replace(was, &new);
            let error = format!("{:#}", Config::parse(&text, &data()).unwrap_err());
            assert!(error.contains(says), "{text}: {error}");
        }
    }

    #[test]
    fn lufs_port_zero_is_off() {
        assert_eq!(
            Config::parse("[lufs]\nport = 0\n", &data())
                .unwrap()
                .lufs
                .port,
            0
        );
        let refused = format!(
            "{:#}",
            Config::parse("[lufs]\nhost = \"0.0.0.0\"\n", &data()).unwrap_err()
        );
        assert!(refused.contains("unknown field"), "{refused}");
    }

    #[test]
    fn autotune_engage_delay_defaults_to_0_and_takes_0_to_5000() {
        // #190: none, an empty table or 0 is today's behaviour.
        let delay = |text: &str| {
            Config::parse(text, &data())
                .unwrap()
                .autotune
                .engage_delay_ms
        };
        assert_eq!(delay(""), 0);
        assert_eq!(delay("[autotune]\n"), 0);
        assert_eq!(
            Config::defaults(&data()).autotune,
            AutotuneCfg { engage_delay_ms: 0 }
        );
        assert_eq!(delay("[autotune]\nengage_delay_ms = 1000\n"), 1000);
        assert_eq!(delay("[autotune]\nengage_delay_ms = 5000\n"), 5000);
        assert_eq!(MAX_ENGAGE_DELAY_MS, 5000);
        let refused = |text: &str| format!("{:#}", Config::parse(text, &data()).unwrap_err());
        assert!(
            refused("[autotune]\nengage_delay_ms = 5001\n")
                .contains("[autotune] engage_delay_ms 5001 is above 5000"),
        );
        assert!(refused("[autotune]\nengage_delay_ms = -1\n").contains("engage_delay_ms"));
        assert!(refused("[autotune]\ndelay = 1000\n").contains("unknown field"));
        assert!(refused("engage_delay_ms = 1000\n").contains("unknown field"));
    }

    /// `[tray] app` (#280): the tray's app window command, accepted and
    /// checked here (the tray reads it); a program and no empty word.
    #[test]
    fn the_tray_table_takes_an_app_command() {
        let text = "[tray]\napp = ['C:\\Brave\\brave.exe', '--profile-directory=Profile 1', \
            '--app=http://localhost:8480/']\n";
        assert!(Config::parse(text, &data()).is_ok());
        assert!(Config::parse("[tray]\napp = ['brave.exe']\n", &data()).is_ok());
        let refused = |text: &str| format!("{:#}", Config::parse(text, &data()).unwrap_err());
        assert!(refused("[tray]\napp = []\n").contains("[tray] app names no program"));
        assert!(refused("[tray]\napp = ['']\n").contains("[tray] app holds an empty word"));
        assert!(
            refused("[tray]\napp = ['a.exe', '']\n").contains("[tray] app holds an empty word")
        );
        assert!(refused("[tray]\n").contains("missing field `app`"));
        assert!(refused("[tray]\napp = ['a.exe']\nlabel = 'x'\n").contains("unknown field"));
    }

    /// The scene read from Companion is gone (#207: Companion pushes the
    /// scene to `POST /api/scene`): its old `[scenes]` table is refused.
    #[test]
    fn the_old_scenes_table_is_refused() {
        let refused = format!(
            "{:#}",
            Config::parse("[scenes]\ncompanion_variable = \"scena\"\n", &data()).unwrap_err()
        );
        assert!(refused.contains("unknown field `scenes`"), "{refused}");
    }

    /// A config's `[eq]` backend.
    fn eq_backend_of(text: &str) -> EqBackend {
        Config::parse(text, &data()).unwrap().eq_backend()
    }

    /// Why a config is refused.
    fn eq_refused(text: &str) -> String {
        format!("{:#}", Config::parse(text, &data()).unwrap_err())
    }

    #[test]
    fn eq_backend_is_the_tables_or_the_platforms() {
        assert_eq!(eq_backend_of("[eq]\nbackend = \"sim\"\n"), EqBackend::Sim);
        assert_eq!(eq_backend_of("[eq]\nbackend = \"off\"\n"), EqBackend::Off);
        assert_eq!(eq_backend_of(""), default_eq_backend());
        assert_eq!(eq_backend_of("[eq]\n"), default_eq_backend());
        assert!(eq_refused("[eq]\nbackend = \"mac\"\n").contains("unknown variant"));
        assert!(eq_refused("[eq]\nscreen = 1\n").contains("unknown field"));
    }

    #[test]
    fn eq_capture_is_the_tables_or_windows_graphics_capture() {
        let capture = |text: &str| Config::parse(text, &data()).unwrap().eq_capture();
        assert_eq!(capture(""), Capture::Wgc);
        assert_eq!(capture("[eq]\n"), Capture::Wgc);
        assert_eq!(capture("[eq]\ncapture = \"wgc\"\n"), Capture::Wgc);
        assert_eq!(capture("[eq]\ncapture = \"blt\"\n"), Capture::Blt);
        assert_eq!(
            capture("[eq]\ncapture = \"wgc-display\"\n"),
            Capture::WgcDisplay
        );
        assert!(eq_refused("[eq]\ncapture = \"wgc_display\"\n").contains("unknown variant"));
        assert_eq!(
            capture("[eq]\nbackend = \"sim\"\ncapture = \"blt\"\n"),
            Capture::Blt
        );
        assert!(eq_refused("[eq]\ncapture = \"gdi\"\n").contains("unknown variant"));
    }

    // Live's windows are never the default: on Windows the screen is off
    // until the PC's config names them (the `windows` CI job runs this one).
    #[cfg(windows)]
    #[test]
    fn eq_backend_defaults_to_off_on_windows_and_takes_windows_when_named() {
        assert_eq!(default_eq_backend(), EqBackend::Off);
        assert_eq!(eq_backend_of(""), EqBackend::Off);
        assert_eq!(
            eq_backend_of("[eq]\nbackend = \"windows\"\n"),
            EqBackend::Windows
        );
    }

    // Off Windows the default is the simulated backend, and `windows` is
    // refused.
    #[cfg(not(windows))]
    #[test]
    fn eq_backend_defaults_to_sim_off_windows_and_refuses_windows() {
        assert_eq!(default_eq_backend(), EqBackend::Sim);
        assert_eq!(eq_backend_of(""), EqBackend::Sim);
        assert_eq!(
            eq_refused("[eq]\nbackend = \"windows\"\n"),
            "[eq] backend \"windows\" runs on Windows only"
        );
    }
}
