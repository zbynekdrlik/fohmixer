//! Remote access's live state (#17) for `/api/status`: how it stands with
//! the certificate of each public name (`https.rs`), whether the HTTPS port
//! is bound, and the tunnel's readiness.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use fohmixer_proto::client::{
    AbleSetStatus, CertStatus, HttpsStatus, RemoteStatus, SiteStatus, TunnelStatus,
};

use crate::config::Config;
use crate::https::Https;

#[derive(Debug, Default)]
struct Inner {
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
            serving: not_after.is_some_and(|end| end > now),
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

    /// Why the HTTPS port could not be bound (`None`: it is bound).
    pub fn set_bind_error(&self, why: Option<String>) {
        self.inner().bind_error = why;
    }

    /// How it stands with one name's certificate now.
    pub fn told(&self, name: wstack_https::Https) {
        self.inner().names.insert(name.name.clone(), name);
    }

    /// Whether `name` has a certificate that is still good at `now` (Unix
    /// seconds).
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
    pub fn snapshot(&self, config: &Config, https: Option<&Https>, now: i64) -> RemoteStatus {
        let inner = self.inner();
        RemoteStatus {
            name: config.tls.as_ref().map(|tls| tls.name.clone()),
            https: config.tls.as_ref().map(|tls| HttpsStatus {
                port: https.map_or(tls.port, |https| https.addr().port()),
                bound: https.is_some(),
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
        config.ableset.as_ref().map(|ableset| AbleSetStatus {
            name: ableset.name.clone(),
            upstream: ableset.upstream.clone(),
            // The hub knows its link and counts its tunnels
            // (`ableset::AbleSet::fill`).
            online: None,
            last_error: None,
            checked: None,
            cert: self.inner().cert(&ableset.name, now),
            sockets: 0,
        })
    }

    /// The `sites` part of `/api/status` at `now` (#317): one per `[sites]`
    /// name, in the table's order (`sockets` is the sites' own,
    /// `sites::Sites::fill`).
    pub fn sites(&self, config: &Config, now: i64) -> Vec<SiteStatus> {
        let inner = self.inner();
        let one = |(name, upstream): (&String, &String)| SiteStatus {
            name: name.clone(),
            upstream: upstream.clone(),
            cert: inner.cert(name, now),
            sockets: 0,
        };
        config.sites.iter().map(one).collect()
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
        assert_eq!(state.snapshot(&none, None, 0), RemoteStatus::default());
        let full = config(
            "[tls]\nname = \"foh.example.org\"\n[access]\nteam_domain = \"t.example.com\"\naud = [\"a\"]\n[tunnel]\n",
        );
        let checked = TunnelStatus {
            ready_connections: 3,
            error: None,
            checked: Some(5),
        };
        state.set_tunnel(checked.clone());
        state.set_bind_error(Some("in use".into()));
        let empty = state.snapshot(&full, None, 0);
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
        assert_eq!(state.snapshot(&none, None, 0).tunnel, None);
        let lan = config("[tls]\nname = \"foh.example.org\"\n");
        assert!(!state.snapshot(&lan, None, 0).access);
    }

    #[test]
    fn a_certificate_serves_until_its_end_and_an_error_stands_beside_it() {
        let state = RemoteState::default();
        let config = config("[tls]\nname = \"foh.example.org\"\n");
        let cert = |now: i64| state.snapshot(&config, None, now).https.unwrap().cert;
        state.told(told(NAME, None, Some("no token")));
        let missing = CertStatus {
            error: Some("no token".into()),
            ..CertStatus::default()
        };
        assert_eq!(cert(0), missing);
        assert!(!state.serves(NAME, 0));
        let end = 100 * DAY;
        state.told(told(NAME, Some(end), Some("the zone is not there")));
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
            "[tls]\nname = \"foh.example.org\"\n[ableset]\nname = \"ableset.example.org\"\n\
             [sites]\n\"b.example.org\" = \"http://127.0.0.1:8491\"\n\"a.example.org\" = \"http://127.0.0.1:8490\"\n",
        );
        for (name, days) in [
            (NAME, 10),
            ("ableset.example.org", 20),
            ("b.example.org", 30),
        ] {
            state.told(told(name, Some(days * DAY), None));
        }
        let https = state.snapshot(&all, None, 0).https.unwrap();
        assert_eq!(https.cert.days_left, Some(10));
        let ableset = state.ableset(&all, 0).unwrap();
        assert_eq!(ableset.name, "ableset.example.org");
        assert_eq!(ableset.cert.days_left, Some(20));
        let sites: Vec<_> = state
            .sites(&all, 0)
            .into_iter()
            .map(|site| (site.name, site.upstream, site.cert.days_left))
            .collect();
        let site =
            |name: &str, upstream: &str, days| (name.to_string(), upstream.to_string(), days);
        assert_eq!(
            sites,
            [
                site("a.example.org", "http://127.0.0.1:8490", None),
                site("b.example.org", "http://127.0.0.1:8491", Some(30))
            ]
        );
        assert!(!state.serves("a.example.org", 0));
        assert_eq!(state.ableset(&config(""), 0), None);
        assert!(state.sites(&config(""), 0).is_empty());
    }
}
