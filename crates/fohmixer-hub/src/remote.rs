//! Remote access's live state (#17) for `/api/status`: how it stands with
//! the certificate of each public name (`https.rs`), whether the HTTPS port
//! is bound, and the tunnel's readiness.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use fohmixer_proto::client::{AbleSetStatus, CertStatus, HttpsStatus, RemoteStatus, TunnelStatus};

use crate::config::Config;

#[derive(Debug, Default)]
struct Inner {
    /// Whether visitors get in at the HTTPS port; why not, once that is
    /// known.
    port_open: bool,
    bind_error: Option<String>,
    /// How it stands with each name's certificate, as last told.
    names: BTreeMap<String, wstack_https::Https>,
    tunnel: Option<TunnelStatus>,
}

impl Inner {
    /// The certificate of `name` at `now` (Unix seconds).
    fn cert(&self, name: &str, now: i64) -> CertStatus {
        let Some(told) = self.names.get(name) else {
            return CertStatus::default();
        };
        let not_after = told.until.map(|until| until.cast_signed());
        CertStatus {
            serving: self.port_open && not_after.is_some_and(|end| end > now),
            not_after,
            days_left: not_after.map(|end| (end - now).div_euclid(86_400)),
            error: told.error.clone(),
        }
    }
}

/// The state the listener, the certificates' keepers and the tunnel check
/// write.
#[derive(Debug, Default)]
pub struct RemoteState(Mutex<Inner>);

impl RemoteState {
    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Why nobody gets in at the HTTPS port (`None`: they do); whether that
    /// is news.
    pub fn set_port(&self, why: Option<String>) -> bool {
        let mut inner = self.inner();
        let now = (why.is_none(), why);
        let before = (inner.port_open, inner.bind_error.take());
        let is_new = before != now;
        (inner.port_open, inner.bind_error) = now;
        is_new
    }

    /// Whether visitors get in at the HTTPS port.
    pub fn is_open(&self) -> bool {
        self.inner().port_open
    }

    /// How it stands with one name's certificate now.
    pub fn told(&self, name: wstack_https::Https) {
        self.inner().names.insert(name.name.clone(), name);
    }

    /// Whether the page `name` opens at `now` (Unix seconds): visitors get in
    /// at the port, and its certificate is still good.
    pub fn serves(&self, name: &str, now: i64) -> bool {
        self.inner().cert(name, now).serving
    }

    /// The tunnel's latest check.
    pub fn set_tunnel(&self, status: TunnelStatus) {
        self.inner().tunnel = Some(status);
    }

    /// The tunnel's latest check, if any.
    pub fn tunnel(&self) -> Option<TunnelStatus> {
        self.inner().tunnel.clone()
    }

    /// The `remote` part of `/api/status` at `now`.
    pub fn snapshot(&self, config: &Config, now: i64) -> RemoteStatus {
        let inner = self.inner();
        RemoteStatus {
            name: config.tls.as_ref().map(|tls| tls.name.clone()),
            https: config.tls.as_ref().map(|tls| HttpsStatus {
                port: tls.port,
                bound: inner.port_open,
                bind_error: inner.bind_error.clone(),
                cert: inner.cert(&tls.name, now),
            }),
            access: config.access.is_some(),
            tunnel: config.tunnel.as_ref().and(inner.tunnel.clone()),
        }
    }

    /// The `ableset` part of `/api/status` at `now` (#90): none without
    /// `[ableset]`.
    pub fn ableset(&self, config: &Config, now: i64) -> Option<AbleSetStatus> {
        let inner = self.inner();
        let ableset = config.ableset.as_ref()?;
        let cert = inner.cert(&ableset.name, now);
        Some(AbleSetStatus {
            name: ableset.name.clone(),
            upstream: ableset.upstream.clone(),
            // The hub knows its link and counts its tunnels
            // (`ableset::AbleSet::fill`).
            online: None,
            last_error: None,
            checked: None,
            // It has no word of its own for the port.
            cert: CertStatus {
                error: inner.bind_error.clone().or(cert.error),
                ..cert
            },
            sockets: 0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 86_400;
    const NAME: &str = "foh.example.org";

    fn config(remote: &str) -> Config {
        Config::parse(remote, std::path::Path::new("/data")).unwrap()
    }

    /// `name` has a certificate until `until`, or why it has no newer one.
    fn told(name: &str, until: Option<i64>, error: Option<&str>) -> wstack_https::Https {
        wstack_https::Https {
            name: name.into(),
            until: until.map(i64::cast_unsigned),
            error: error.map(str::to_string),
        }
    }

    #[test]
    fn the_snapshot_reports_what_is_configured_and_what_happened() {
        let state = RemoteState::default();
        let none = config("");
        assert_eq!(state.snapshot(&none, 0), RemoteStatus::default());
        let full = config(
            "[tls]\nname = \"foh.example.org\"\n[access]\nteam_domain = \"t.example.com\"\naud = [\"a\"]\n[tunnel]\n",
        );
        let checked = TunnelStatus {
            ready_connections: 3,
            error: None,
            checked: Some(5),
        };
        state.set_tunnel(checked.clone());
        assert!(!state.is_open());
        assert!(state.set_port(Some("in use".into())));
        assert!(!state.set_port(Some("in use".into())), "no news");
        let empty = state.snapshot(&full, 0);
        assert_eq!(empty.name.as_deref(), Some(NAME));
        assert!(empty.access);
        assert_eq!(empty.tunnel, Some(checked));
        let unbound = HttpsStatus {
            port: 443,
            bound: false,
            bind_error: Some("in use".into()),
            cert: CertStatus::default(),
        };
        assert_eq!(empty.https, Some(unbound));
        // A tunnel check without [tunnel] is not reported.
        assert_eq!(state.snapshot(&none, 0).tunnel, None);
        let lan = config("[tls]\nname = \"foh.example.org\"\n");
        assert!(!state.snapshot(&lan, 0).access);
    }

    #[test]
    fn a_certificate_serves_until_its_end_and_an_error_stands_beside_it() {
        let state = RemoteState::default();
        let config = config("[tls]\nname = \"foh.example.org\"\n");
        let cert = |now: i64| state.snapshot(&config, now).https.unwrap().cert;
        state.told(told(NAME, None, Some("no token")));
        let missing = CertStatus {
            error: Some("no token".into()),
            ..CertStatus::default()
        };
        assert_eq!(cert(0), missing);
        assert!(!state.serves(NAME, 0));
        let end = 100 * DAY;
        state.told(told(NAME, Some(end), Some("the zone is not there")));
        assert!(!state.serves(NAME, 0), "nobody gets in at the port yet");
        state.set_port(None);
        let kept = CertStatus {
            serving: true,
            not_after: Some(end),
            days_left: Some(60),
            error: Some("the zone is not there".into()),
        };
        assert_eq!(cert(40 * DAY), kept);
        // Whole days, and none left on the last one.
        assert_eq!(cert(40 * DAY + 1).days_left, Some(59));
        assert_eq!(cert(end - 1).days_left, Some(0));
        assert!(state.serves(NAME, end - 1));
        // One that has ended is no reason to send anybody to HTTPS.
        assert!(!state.serves(NAME, end) && !cert(end).serving);
        assert_eq!(cert(end + 1).days_left, Some(-1));
        assert_eq!(cert(end + 1).not_after, Some(end));
    }

    #[test]
    fn each_names_certificate_is_its_own() {
        let state = RemoteState::default();
        let all = config(
            "[tls]\nname = \"foh.example.org\"\n[ableset]\nname = \"ableset.example.org\"\n",
        );
        for (name, days) in [(NAME, 10), ("ableset.example.org", 20)] {
            state.told(told(name, Some(days * DAY), None));
        }
        let https = state.snapshot(&all, 0).https.unwrap();
        assert_eq!(https.cert.days_left, Some(10));
        let ableset = state.ableset(&all, 0).unwrap();
        assert_eq!(ableset.name, "ableset.example.org");
        assert_eq!(ableset.cert.days_left, Some(20));
        assert!(!ableset.cert.serving && !https.cert.serving);
        // Where the port is the reason, AbleSet's name says it too.
        state.set_port(Some("in use".into()));
        let cert = || state.ableset(&all, 0).unwrap().cert;
        assert_eq!(cert().error.as_deref(), Some("in use"));
        state.set_port(None);
        assert!(cert().serving);
        assert_eq!(cert().error, None);
        assert_eq!(state.ableset(&config(""), 0), None);
    }
}
