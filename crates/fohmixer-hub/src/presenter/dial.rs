//! Where Presenter's name leads (#339). `[presenter] url` may hold a name of
//! the LAN's DNS; it is looked up at every connect, so a changed address is
//! followed without a restart, and only addresses of our own network
//! (`access::is_private_ip`) are ever dialled: Presenter has no login, and a
//! name that leads to the internet is an error, never a way out of the LAN.
//! An IP address in the url needs no lookup; the config judged it already.

use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::task::{Context, Poll};

use axum::http::uri::Authority;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::client::legacy::connect::dns::Name;
use tokio::net::TcpStream;
use tower::Service;

/// The addresses of `found` on our own network, in their order; an error
/// that names `host` when none is.
pub fn on_our_network(
    host: &str,
    found: impl IntoIterator<Item = SocketAddr>,
) -> io::Result<Vec<SocketAddr>> {
    let ours: Vec<SocketAddr> = found
        .into_iter()
        .filter(|address| crate::access::is_private_ip(address.ip()))
        .collect();
    if ours.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::AddrNotAvailable,
            format!("{host} leads to no address of this network"),
        ));
    }
    Ok(ours)
}

/// `host`'s addresses on our own network, asked now.
async fn lookup(host: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
    on_our_network(host, tokio::net::lookup_host((host, port)).await?)
}

/// A TCP connection to `authority` (port 80 without one).
pub async fn connect(authority: &Authority) -> io::Result<TcpStream> {
    let host = authority.host();
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    let found = lookup(bare, authority.port_u16().unwrap_or(80)).await?;
    TcpStream::connect(found.as_slice()).await
}

/// The lookup of the HTTP clients' connector.
#[derive(Debug, Clone, Copy)]
pub struct Lookup;

impl Service<Name> for Lookup {
    type Response = std::vec::IntoIter<SocketAddr>;
    type Error = io::Error;
    type Future = Pin<Box<dyn Future<Output = io::Result<Self::Response>> + Send>>;

    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, name: Name) -> Self::Future {
        Box::pin(async move { Ok(lookup(name.as_str(), 0).await?.into_iter()) })
    }
}

/// The connector of every HTTP client of Presenter.
pub fn connector() -> HttpConnector<Lookup> {
    let mut connector = HttpConnector::new_with_resolver(Lookup);
    connector.set_connect_timeout(Some(super::CONNECT_TIMEOUT));
    connector
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(addresses: &[&str]) -> Vec<SocketAddr> {
        addresses.iter().map(|a| a.parse().unwrap()).collect()
    }

    #[test]
    fn only_addresses_of_our_network_are_dialled_in_their_order() {
        let found = at(&[
            "8.8.8.8:80",
            "10.0.0.9:80",
            "[2001:db8::1]:80",
            "127.0.0.1:80",
        ]);
        assert_eq!(
            on_our_network("presenter.example.org", found).unwrap(),
            at(&["10.0.0.9:80", "127.0.0.1:80"])
        );
    }

    #[test]
    fn a_name_that_leads_out_of_our_network_is_an_error_that_names_it() {
        for found in [at(&["8.8.8.8:80"]), Vec::new()] {
            let error = on_our_network("presenter.example.org", found).unwrap_err();
            assert_eq!(
                error.to_string(),
                "presenter.example.org leads to no address of this network"
            );
        }
    }

    #[tokio::test]
    async fn a_name_and_an_address_both_reach_the_server() {
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = server.local_addr().unwrap().port();
        for host in ["localhost", "127.0.0.1"] {
            let authority: Authority = format!("{host}:{port}").parse().unwrap();
            let stream = connect(&authority).await.unwrap();
            assert_eq!(stream.peer_addr().unwrap(), server.local_addr().unwrap());
        }
    }

    #[tokio::test]
    async fn the_http_clients_lookup_keeps_to_our_network() {
        let found: Vec<SocketAddr> = Lookup
            .call("localhost".parse().unwrap())
            .await
            .unwrap()
            .collect();
        assert!(!found.is_empty());
        assert!(found.iter().all(|a| a.ip().is_loopback()), "{found:?}");
    }
}
