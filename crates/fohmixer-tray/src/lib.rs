//! The fohmixer tray on the Ableton PC (#39) and the MBC PC (#280): an icon
//! with the hub's state in the text over it, and a menu with the hub's
//! version, **Open fohmixer** (the hub's local URL in the default browser),
//! **Tag manual**, **Copy URL** (the public URL, while remote access is set
//! up) and **Quit** (the tray only, never the hub).
//!
//! With `[tray] app` in the hub's config (#280, the MBC PC: a Brave app
//! window on the local hub) Open never opens a browser tab: it brings the
//! open app window (the page's title, in the app's program) to the front, or
//! starts the command; on a hub that serves the MBC Live alone the line says
//! **Open MBC mixer**.
//!
//! The icon itself is the shared part `wstack-tray` (#323): one icon in a
//! session, its menu, its place beside the clock after an update, the
//! clipboard, the browser and the question to the hub. Ours is what it says
//! and does: the hub's links from its config (`<data>\fohmixer-hub.toml`,
//! [`links`], read only), the picture and the words ([`view`]), the arguments
//! ([`args`]) and the app window ([`front`]), decided here as plain functions
//! and tested on every platform. The glue (`tray.rs`, Windows only) carries
//! them out and decides nothing. The tray asks the hub its public
//! `GET /api/version`; the instances and the layout need a login, so they
//! stay on the surface.
//!
//! The installer runs it at the band user's logon (`\fohmixer\fohmixer-tray`)
//! and ends it before an update with a second start `fohmixer-tray.exe
//! --exit` (`\fohmixer\fohmixer-tray-stop`), which reaches the tray of its own
//! session only (spec I7: nothing is ended by force). The log is
//! `%LOCALAPPDATA%\fohmixer\logs\fohmixer-tray.log.<date>` ([`logs`]).

pub mod args;
pub mod front;
pub mod links;
pub mod logs;
pub mod view;

#[cfg(windows)]
mod tray;

#[cfg(windows)]
pub use tray::run;
