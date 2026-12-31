//! fohmixer UI: the engineer's touch surface (spec §2.5), a Leptos CSR app
//! the hub serves (Trunk builds it to WASM).
//!
//! - `behave`: the TouchOSC-parity behaviour as pure state machines;
//! - `binding`, `arrange`, `flow`, `net`: the pure rules of the
//!   subscriptions, where the controls go (the control column, #63) and the
//!   hub connection;
//! - `store`: the hub connection and Live's state (`LiveStore`);
//! - `components`, `pages`: the view; `raf`: the shared animation loop;
//!   `dom`, `auth`: browser helpers; `listen`: a track's sound in the
//!   browser (#210, its glue);
//! - `diag`: the page's diagnostic reports to the hub (#26);
//! - `usage`: every control's use, sent to the hub (#291).

pub mod app;
pub mod arrange;
pub mod auth;
pub mod behave;
pub mod binding;
pub mod components;
pub mod diag;
pub mod dom;
pub mod flow;
pub mod hall;
pub mod lifecycle;
pub mod listen;
pub mod manual;
pub mod net;
pub mod pages;
pub mod raf;
pub mod store;
pub mod usage;

use wasm_bindgen::prelude::*;

/// WASM entry point.
#[wasm_bindgen(start)]
pub fn main() {
    // Panic hook with the reload overlay and the server report, before the
    // mount so a panic during mount is captured.
    lifecycle::install_panic_hook();

    // The tones and letters all our programs share (#352), before anything
    // is drawn: the login, the surface and the review alike.
    wstack_look::page::look();

    leptos::mount::mount_to_body(app::App);

    // Remove the pre-WASM loading shell now that Leptos has mounted.
    if let Some(shell) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.get_element_by_id("app-shell"))
    {
        shell.remove();
    }

    // The page reports itself to the hub (#26): the load now, then its
    // socket, visibility, service worker, wake lock and errors.
    diag::install();

    // Every control's use goes to the hub (#291).
    usage::install();

    // A recording that this tab left playing in the hall ends (#344).
    pages::review::hall::settle();
}
