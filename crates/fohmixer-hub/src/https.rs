//! The HTTPS listener of the hub's public names (#17): the `[tls]` name and
//! AbleSet's (#90), each with a certificate of its own that the shared crate
//! `wstack-https` keeps good (#321: Let's Encrypt, by a DNS record at
//! Cloudflare) and that a connection gets by the name it asks for. A name
//! without a certificate holds back no other.
//!
//! It is opened at the start next to the plain-HTTP listener, on the port of
//! `[tls]`, and stopped with it (graceful, open requests get the same
//! drain). Other programs of the computer have their pages on the same port,
//! each under its own name and with its own certificate (#392): whoever of
//! them has the port passes the others' visitors on
//! (`wstack_https::Shared`, which also tries again for as long as it takes).
//! A port that somebody has who does not share it costs HTTPS only.

use std::io::{self, BufRead};
use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use axum::Router;
use axum_server::Handle;
use axum_server::tls_rustls::{RustlsAcceptor, RustlsConfig};
use tokio::task::JoinHandle;
use wstack_https::{ByName, Shared, Store, Token};

use crate::accept::{Door, Guest};
use crate::config::Config;
use crate::provision::ProvisionError;
use crate::remote::RemoteState;

/// The folder of the certificates in the data folder: the `[tls]` name's
/// and the Cloudflare token in it, AbleSet's name's in a folder of its own
/// there.
pub const TLS_DIR: &str = "tls";

/// Why there is no new certificate without a token.
pub const NO_TOKEN: &str = "no Cloudflare API token: run `fohmixer-hub cloudflare set-token` as the hub's \
     user (a token with Zone > DNS > Edit on the name's zone)";

/// The names of `config` on the listener, the `[tls]` one first, each with
/// the place of its certificate.
pub fn stores(config: &Config) -> Vec<(String, Store)> {
    let Some(tls) = &config.tls else {
        return Vec::new();
    };
    let first = Store::new(&config.data_dir.join(TLS_DIR));
    let ableset = config.ableset.as_ref();
    let ableset = ableset.map(|a| (a.name.clone(), first.also(&a.name)));
    std::iter::once((tls.name.clone(), first))
        .chain(ableset)
        .collect()
}

/// `cloudflare set-token`: keeps the Cloudflare API token of `input`'s first
/// line, sealed, in `data_dir`. A running hub that had none uses it within
/// minutes; one whose last attempts failed waits up to 6 h, or for a restart.
pub fn set_token(data_dir: &Path, input: impl BufRead) -> Result<(), ProvisionError> {
    let token = Token::read(input).map_err(ProvisionError::Invalid)?;
    let store = Store::new(&data_dir.join(TLS_DIR));
    store
        .keep_token(&token)
        .map_err(|why| ProvisionError::Io(io::Error::other(why)))
}

/// The certificates of `config`'s names, kept good for as long as they are
/// held; `state` is told of each one.
pub fn certificates(config: &Config, state: &Arc<RemoteState>) -> ByName {
    let keep = |(name, store)| {
        let state = Arc::clone(state);
        let tell = move |https| state.told(https);
        wstack_https::keep(name, "fohmixer", NO_TOKEN.to_string(), store, tell)
    };
    ByName(stores(config).into_iter().map(keep).collect())
}

/// The listener, serving until it is stopped.
pub struct Https {
    addr: SocketAddr,
    handle: Handle<Guest>,
    task: Mutex<Option<JoinHandle<io::Result<()>>>>,
}

impl Https {
    /// Opens the port of `addr` for the names of `config` and serves `app`
    /// there, each name with its certificate; `state` is told of the port
    /// and of each certificate. A request's head gets `header_read`. Inside
    /// a tokio runtime.
    pub fn open(
        addr: SocketAddr,
        config: &Config,
        state: &Arc<RemoteState>,
        app: Router,
        header_read: Duration,
    ) -> io::Result<Self> {
        let certificates = Arc::new(certificates(config, state));
        let tls = wstack_https::config(certificates).map_err(io::Error::other)?;
        let acceptor = RustlsAcceptor::new(RustlsConfig::from_config(Arc::new(tls)));
        let names = stores(config).into_iter().map(|(name, _)| name).collect();
        let state = Arc::clone(state);
        let tell = move |why: Option<String>| {
            let why = why.map(|why| format!("HTTPS at {addr}: {why}"));
            if state.set_port(why.clone())
                && let Some(why) = why
            {
                tracing::error!("{why}: plain HTTP serves, and the port is tried again");
            }
        };
        let door = Door::new(addr, Shared::open(addr, names, |_, _| true, tell));
        let handle = Handle::new();
        let server = crate::accept::at_door(door, header_read)
            .acceptor(acceptor)
            .handle(handle.clone())
            .serve(app.into_make_service_with_connect_info::<SocketAddr>());
        Ok(Self {
            addr,
            handle,
            task: Mutex::new(Some(tokio::spawn(server))),
        })
    }

    /// The address it has, or tries to have.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// The stop: the port is given back at once, open requests get `drain`.
    pub fn stop(&self, drain: Duration) {
        self.handle.graceful_shutdown(Some(drain));
    }

    /// Waits up to `bound` for the server to end after [`Https::stop`];
    /// whether it ended. A wait that timed out can be repeated.
    pub async fn stopped(&self, bound: Duration) -> bool {
        let Some(mut task) = self.task().take() else {
            return true;
        };
        match tokio::time::timeout(bound, &mut task).await {
            Ok(Ok(Ok(()))) => true,
            Ok(Ok(Err(e))) => {
                tracing::error!(error = %e, "the HTTPS server failed");
                true
            }
            Ok(Err(e)) => {
                tracing::error!(error = %e, "the HTTPS server task failed");
                true
            }
            Err(_) => {
                *self.task() = Some(task);
                false
            }
        }
    }

    fn task(&self) -> std::sync::MutexGuard<'_, Option<JoinHandle<io::Result<()>>>> {
        self.task.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
#[path = "https/tests.rs"]
mod tests;
