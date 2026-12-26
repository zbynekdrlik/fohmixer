//! The login (#321, the shared crate `wstack-login`): a cookie of the
//! browser's, under one of two names.
//!
//! A page of another program behind the hub (`ableset.rs`, `presenter.rs`,
//! `sites.rs`) is on the hub's name or beside it, so the browser may send the
//! cookie along with its requests too: such a program neither gets it
//! ([`is_cookie`]) nor sets one of its name ([`keep_out`]).

use axum::http::{HeaderMap, HeaderValue, header};

/// The login's cookie (over HTTPS `__Host-` before it).
pub const COOKIE: &str = "fohmixer";

/// Whether `pair` (`name=value`, as in a `Cookie` or a `Set-Cookie` header)
/// is one of the login's cookies, or one a browser would send as such: a
/// cookie without a name is sent as its bare value.
pub fn is_cookie(pair: &str) -> bool {
    let pair = pair.trim();
    let pair = pair.strip_prefix('=').unwrap_or(pair);
    let name = pair.split('=').next().unwrap_or("").trim();
    let of = |cookie: &str| name.eq_ignore_ascii_case(cookie);
    of(COOKIE) || of(&format!("__Host-{COOKIE}"))
}

/// Takes every `Set-Cookie` of the login's out of another program's answer.
pub fn keep_out(headers: &mut HeaderMap) {
    let is_ours = |set: &HeaderValue| is_cookie(&String::from_utf8_lossy(set.as_bytes()));
    let all: Vec<_> = headers
        .get_all(header::SET_COOKIE)
        .iter()
        .cloned()
        .collect();
    if all.iter().any(is_ours) {
        headers.remove(header::SET_COOKIE);
        for set in all.into_iter().filter(|set| !is_ours(set)) {
            headers.append(header::SET_COOKIE, set);
        }
    }
}
