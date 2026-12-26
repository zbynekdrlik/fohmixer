//! The HTTPS listener of the hub's public names (#17): the `[tls]` name,
//! AbleSet's (#90) and each `[sites]` one (#317), each with a certificate of
//! its own that the shared crate `wstack-https` keeps good (#321: Let's
//! Encrypt, by a DNS record at Cloudflare) and that a connection gets by the
//! name it asks for. A name without a certificate holds back no other.
//!
//! It is bound at the start next to the plain-HTTP listener, on the port of
//! `[tls]` (a taken one costs HTTPS only: `lib.rs` `start_https` tries it
//! again), and stopped with it (graceful, open requests get the same drain).

use std::io::{self, BufRead};
use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use axum::Router;
use axum_server::Handle;
use axum_server::tls_rustls::{RustlsAcceptor, RustlsConfig};
use tokio::task::JoinHandle;
use wstack_https::{ByName, Store, Token};

use crate::accept::Peer;
use crate::config::Config;
use crate::provision::ProvisionError;
use crate::remote::RemoteState;

/// The folder of the certificates in the data folder: the `[tls]` name's
/// and the Cloudflare token in it, each further name's in a folder of its
/// own there.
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
    let further = config.ableset.iter().map(|ableset| &ableset.name);
    let mut stores: Vec<_> = further
        .chain(config.sites.keys())
        .map(|name| (name.clone(), first.also(name)))
        .collect();
    stores.insert(0, (tls.name.clone(), first));
    stores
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
    handle: Handle<Peer>,
    task: Mutex<Option<JoinHandle<io::Result<()>>>>,
}

impl Https {
    /// Binds `addr` (port 0: any): the socket for [`Https::serve`].
    pub fn listen(addr: SocketAddr) -> io::Result<std::net::TcpListener> {
        let listener = std::net::TcpListener::bind(addr)?;
        listener.set_nonblocking(true)?;
        Ok(listener)
    }

    /// Serves `app` on the bound `listener` with `certificates`; a request's
    /// head gets `header_read`. Inside a tokio runtime.
    pub fn serve(
        listener: std::net::TcpListener,
        app: Router,
        certificates: ByName,
        header_read: Duration,
    ) -> io::Result<Self> {
        let config = wstack_https::config(Arc::new(certificates)).map_err(io::Error::other)?;
        let acceptor = RustlsAcceptor::new(RustlsConfig::from_config(Arc::new(config)));
        let addr = listener.local_addr()?;
        let listener = tokio::net::TcpListener::from_std(listener)?;
        let handle = Handle::new();
        let server = crate::accept::server(listener, header_read)
            .acceptor(acceptor)
            .handle(handle.clone())
            .serve(app.into_make_service_with_connect_info::<SocketAddr>());
        Ok(Self {
            addr,
            handle,
            task: Mutex::new(Some(tokio::spawn(server))),
        })
    }

    /// The bound address.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// The stop: the socket closes at once, open requests get `drain`.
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
