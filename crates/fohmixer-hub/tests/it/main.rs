//! The hub's integration tests, one test binary (`it`, #137): every mutant
//! of the PR mutation gate rebuilds and links one test crate against the
//! mutated hub instead of one per file. A new test file goes in this folder
//! with a `mod` line here; nextest filters name its tests as
//! `binary_id(fohmixer-hub::it) & test(/^<mod>::/)` (`.config/nextest.toml`).
//! The fixtures stay in `tests/fixtures/` (read by path at run time).

mod support;

mod auth;
mod autotune;
mod autotune_keys;
mod autotune_safe;
mod autotune_switch;
mod claps;
mod colors;
mod companion_client;
mod config_cli;
mod deck;
mod eq;
mod eq_probe_cli;
mod fader_link;
mod fanout;
mod graceful_stop;
mod hall;
mod hall_page;
mod happening;
mod iem;
mod instance_link;
mod layout;
mod listen;
mod listen_wire;
mod live_client;
mod lock;
mod lufs;
mod lufs_history;
mod lufs_listener;
mod lufs_ports;
mod markers;
mod mixer;
mod mute_alarms;
mod mute_guards;
mod names;
mod pin_cli;
mod ping;
mod places;
mod presenter;
mod rec;
mod remote;
mod reverb;
mod review;
mod review_reads;
mod roles;
mod scenes;
mod sectors;
mod serve_until;
mod setter;
mod smixer;
mod songmap;
mod stage_aut;
mod stopping;
mod stream_proof;
mod takes;
mod token_cli;
mod trim;
mod unfold;
mod voice;
mod ws_log;
