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

use axum::http::uri::Authority;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::client::legacy::connect::dns::Name;
use tokio::net::TcpStream;
use tower::util::{ServiceFn, service_fn};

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

/// A TCP connection to `authority` (port 80 without one): to the first of
/// its addresses that answers, each with [`super::CONNECT_TIMEOUT`] of its
/// own, so a silent one (an old DNS record) never hides the next.
pub async fn connect(authority: &Authority) -> io::Result<TcpStream> {
    let host = authority.host();
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    first_open(&lookup(bare, authority.port_u16().unwrap_or(80)).await?).await
}

/// The first of `addresses` that answers, or why the last one did not.
async fn first_open(addresses: &[SocketAddr]) -> io::Result<TcpStream> {
    let mut why = io::Error::from(io::ErrorKind::AddrNotAvailable);
    for address in addresses {
        match tokio::time::timeout(super::CONNECT_TIMEOUT, TcpStream::connect(address)).await {
            Ok(Ok(stream)) => return Ok(stream),
            Ok(Err(e)) => why = e,
            Err(_) => why = io::ErrorKind::TimedOut.into(),
        }
    }
    Err(why)
}

/// The addresses of a name, as the HTTP clients' connector takes them.
type Found = Pin<Box<dyn Future<Output = io::Result<std::vec::IntoIter<SocketAddr>>> + Send>>;

/// The lookup of the HTTP clients' connector.
pub type Lookup = ServiceFn<fn(Name) -> Found>;

fn found(name: Name) -> Found {
    Box::pin(async move { Ok(lookup(name.as_str(), 0).await?.into_iter()) })
}

/// The connector of every HTTP client of Presenter.
pub fn connector() -> HttpConnector<Lookup> {
    let mut connector = HttpConnector::new_with_resolver(service_fn(found as fn(Name) -> Found));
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
        let found: Vec<SocketAddr> = found("localhost".parse().unwrap()).await.unwrap().collect();
        assert!(!found.is_empty());
        assert!(found.iter().all(|a| a.ip().is_loopback()), "{found:?}");
    }

    #[tokio::test]
    async fn an_address_that_does_not_answer_never_hides_the_next() {
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let open = server.local_addr().unwrap();
        // A port just given back: nothing listens there.
        let gone = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let closed = gone.local_addr().unwrap();
        drop(gone);
        let stream = first_open(&[closed, open]).await.unwrap();
        assert_eq!(stream.peer_addr().unwrap(), open);
        // Windows tries a closed port for 2 s, so the kind of error differs.
        assert!(first_open(&[closed]).await.is_err());
    }
}
