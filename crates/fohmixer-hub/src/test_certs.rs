//! Certificates for tests: a CA of their own, what the hub keeps of one it
//! signs, and a client that trusts it alone.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use rcgen::{BasicConstraints, CertificateParams, DnType, IsCa, Issuer, KeyPair, KeyUsagePurpose};
use rustls::pki_types::pem::PemObject as _;
use rustls::pki_types::{CertificateDer, ServerName};
use tokio::net::TcpStream;
use tokio_rustls::client::TlsStream;

use crate::config::Config;
use crate::https::Https;
use crate::remote::RemoteState;

pub const DAY: u64 = 86_400;

/// A test CA.
pub struct TestCa {
    pub pem: String,
    issuer: Issuer<'static, KeyPair>,
}

impl TestCa {
    #[allow(clippy::new_without_default)] // test support: a new CA each time
    pub fn new() -> Self {
        let mut params = CertificateParams::new(Vec::<String>::new()).unwrap();
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        params
            .distinguished_name
            .push(DnType::CommonName, "fohmixer test CA");
        params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        let key = KeyPair::generate().unwrap();
        let cert = params.self_signed(&key).unwrap();
        Self {
            pem: cert.pem(),
            issuer: Issuer::new(params, key),
        }
    }

    /// A certificate for `name` that is good until `until` (Unix seconds):
    /// its PEM and its key's.
    pub fn leaf(&self, name: &str, until: u64) -> (String, String) {
        let at = |secs: u64| time::OffsetDateTime::from_unix_timestamp(secs as i64).unwrap();
        let mut params = CertificateParams::new(vec![name.to_string()]).unwrap();
        params.not_before = at(until - 100 * DAY);
        params.not_after = at(until);
        let key = KeyPair::generate().unwrap();
        let cert = params.signed_by(&key, &self.issuer).unwrap();
        (cert.pem(), key.serialize_pem())
    }

    /// Puts a certificate for `name` where the hub of `config` keeps it, good
    /// for so long that no new one is asked for; its end.
    pub fn keep(&self, config: &Config, name: &str) -> u64 {
        let until = crate::events::now_secs() + 60 * DAY;
        let (cert, key) = self.leaf(name, until);
        let certificate = wstack_https::Certificate::read(cert + &key, name).unwrap();
        let stores = crate::https::stores(config);
        let (_, store) = stores.iter().find(|(its, _)| its == name).unwrap();
        store.keep_certificate(&certificate).unwrap();
        until
    }
}

/// Waits until `state` was told that `name` has a certificate.
pub async fn shown(state: &RemoteState, name: &str) {
    for _ in 0..500 {
        if state.serves(name, 0) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("no certificate for {name}");
}

/// A TLS connection to `addr` that trusts only the CA `ca` and wants a
/// certificate for `name`, asking for it (SNI) when `sni`.
pub async fn connect(
    addr: SocketAddr,
    name: &str,
    ca: &TestCa,
    sni: bool,
) -> std::io::Result<TlsStream<TcpStream>> {
    let mut roots = rustls::RootCertStore::empty();
    let root = CertificateDer::from_pem_slice(ca.pem.as_bytes()).unwrap();
    roots.add(root).unwrap();
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    config.enable_sni = sni;
    let tcp = TcpStream::connect(addr).await?;
    let server = ServerName::try_from(name.to_string()).unwrap();
    tokio_rustls::TlsConnector::from(Arc::new(config))
        .connect(server, tcp)
        .await
}

/// What the state is told of a certificate for `name` that is good.
pub fn good(name: &str) -> wstack_https::Https {
    wstack_https::Https {
        name: name.into(),
        until: Some(crate::events::now_secs() + DAY),
        error: None,
    }
}

/// An HTTPS listener for `hub` that keeps no certificate, so its state is
/// what a test tells it ([`good`]); its port.
pub fn bare(hub: &crate::Hub) -> u16 {
    let socket = Https::listen("127.0.0.1:0".parse().unwrap()).unwrap();
    let none = wstack_https::ByName(Vec::new());
    let https = Https::serve(socket, axum::Router::new(), none, crate::HEADER_READ).unwrap();
    let port = https.addr().port();
    assert!(hub.https.set(Arc::new(https)).is_ok(), "one listener");
    port
}
