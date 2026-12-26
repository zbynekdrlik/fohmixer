//! A per-peer budget (#26, #291): at most `max` units per `window` for
//! each peer, a request weighing what it carries. The client reports
//! weigh one a report (`client_report::Budget`), the UI usage log one a
//! use (`usage::USES_MAX`): a batch of 200 uses is 200, never 1, so a page
//! cannot write about 1200 uses a second through a budget of batches.
//! What passes the budget is refused and its caller counts it; the first
//! refusal of a window is told apart, so it is logged once.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv6Addr};
use std::time::{Duration, Instant};

/// Peers whose budget is tracked at once (a memory bound under a flood).
pub const MAX_PEERS: usize = 256;

/// The budget key of a peer address: IPv4 as is, IPv6 reduced to its /64 (a
/// single device usually holds a whole /64).
pub fn client_key(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(v6) => {
            let s = v6.segments();
            IpAddr::V6(Ipv6Addr::new(s[0], s[1], s[2], s[3], 0, 0, 0, 0))
        }
        v4 => v4,
    }
}

/// What a request got.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Grant {
    /// The request's first units that are kept (the rest is refused).
    pub kept: usize,
    /// The first refusal in this peer's window (logged once).
    pub first_over: bool,
}

/// One peer's current window.
#[derive(Debug, Clone, Copy)]
struct Window {
    start: Instant,
    used: u32,
    /// A use was refused in this window.
    refused: bool,
}

/// The peers' budgets (clock injected).
#[derive(Debug)]
pub struct PeerBudget {
    /// The units a peer may send per window.
    max: u32,
    window: Duration,
    windows: HashMap<IpAddr, Window>,
}

impl PeerBudget {
    /// A budget of `max` units per `window` for each peer.
    pub fn new(max: u32, window: Duration) -> Self {
        Self {
            max,
            window,
            windows: HashMap::new(),
        }
    }

    /// A request of `uses` units of peer `key` at `now`: how many of them
    /// fit the peer's window. A new peer first clears the windows that
    /// ended (and the oldest, when [`MAX_PEERS`] are live).
    pub fn admit(&mut self, key: IpAddr, now: Instant, uses: usize) -> Grant {
        if !self.windows.contains_key(&key) {
            self.make_room(now);
        }
        let length = self.window;
        let window = self.windows.entry(key).or_insert(Window {
            start: now,
            used: 0,
            refused: false,
        });
        if now.saturating_duration_since(window.start) >= length {
            window.start = now;
            window.used = 0;
            window.refused = false;
        }
        let room = self.max.saturating_sub(window.used) as usize;
        let kept = uses.min(room);
        // Never past the bound: a refused use takes no room.
        window.used = window.used.saturating_add(kept as u32);
        let over = kept < uses;
        let first_over = over && !window.refused;
        window.refused |= over;
        Grant { kept, first_over }
    }

    /// Room for one more peer: the windows that ended go, and the oldest
    /// one when [`MAX_PEERS`] are still live.
    fn make_room(&mut self, now: Instant) {
        let length = self.window;
        self.windows
            .retain(|_, w| now.saturating_duration_since(w.start) < length);
        if self.windows.len() < MAX_PEERS {
            return;
        }
        if let Some(oldest) = self
            .windows
            .iter()
            .min_by_key(|(_, w)| w.start)
            .map(|(key, _)| *key)
        {
            self.windows.remove(&oldest);
        }
    }

    /// Peers tracked.
    pub fn peers(&self) -> usize {
        self.windows.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    fn peer(n: u8) -> IpAddr {
        IpAddr::V4(Ipv4Addr::new(10, 0, 0, n))
    }

    #[test]
    fn ipv6_clients_share_a_budget_per_64_prefix() {
        let a: IpAddr = "2001:db8:1:2:aaaa::1".parse().unwrap();
        let b: IpAddr = "2001:db8:1:2:bbbb:cccc:dddd:eeee".parse().unwrap();
        let other: IpAddr = "2001:db8:1:3::1".parse().unwrap();
        assert_eq!(client_key(a), client_key(b), "one /64 is one client");
        assert_ne!(client_key(a), client_key(other));
        assert_eq!(client_key(a), "2001:db8:1:2::".parse::<IpAddr>().unwrap());
        let mapped: IpAddr = "::ffff:10.0.0.5".parse().unwrap();
        assert_eq!(client_key(mapped), peer(5), "a mapped IPv4 is the IPv4");
        assert_eq!(client_key(peer(5)), peer(5), "IPv4 keys are unchanged");
    }

    const USES_MAX: u32 = 600;
    const USES_WINDOW: Duration = Duration::from_secs(60);

    fn uses() -> PeerBudget {
        PeerBudget::new(USES_MAX, USES_WINDOW)
    }

    #[test]
    fn the_peers_are_bounded_at_256() {
        assert_eq!(MAX_PEERS, 256);
    }

    #[test]
    fn a_peer_gets_600_uses_a_window_counted_in_uses() {
        let mut budget = uses();
        let t0 = Instant::now();
        let a = peer(1);
        // Three batches of 200 fill the window exactly.
        for _ in 0..3 {
            assert_eq!(
                budget.admit(a, t0, 200),
                Grant {
                    kept: 200,
                    first_over: false
                }
            );
        }
        // The next is refused whole, logged once.
        assert_eq!(
            budget.admit(a, t0, 1),
            Grant {
                kept: 0,
                first_over: true
            }
        );
        assert_eq!(
            budget.admit(a, t0 + Duration::from_secs(59), 5),
            Grant {
                kept: 0,
                first_over: false
            }
        );
        // Another peer has its own budget.
        assert_eq!(budget.admit(peer(2), t0, 600).kept, 600);
        // The window over, the peer starts again.
        assert_eq!(
            budget.admit(a, t0 + USES_WINDOW, 200),
            Grant {
                kept: 200,
                first_over: false
            }
        );
    }

    #[test]
    fn a_batch_past_the_room_keeps_its_first_uses() {
        let mut budget = uses();
        let t0 = Instant::now();
        assert_eq!(budget.admit(peer(1), t0, 550).kept, 550);
        assert_eq!(
            budget.admit(peer(1), t0, 200),
            Grant {
                kept: 50,
                first_over: true
            }
        );
        // Full now: a refusal again is not the first.
        assert_eq!(
            budget.admit(peer(1), t0, 3),
            Grant {
                kept: 0,
                first_over: false
            }
        );
        // An empty batch takes nothing and is no refusal.
        assert_eq!(
            budget.admit(peer(3), t0, 0),
            Grant {
                kept: 0,
                first_over: false
            }
        );
    }

    #[test]
    fn a_window_ends_exactly_at_its_length() {
        let mut budget = uses();
        let t0 = Instant::now();
        assert_eq!(budget.admit(peer(1), t0, 600).kept, 600);
        let just_before = t0 + USES_WINDOW - Duration::from_nanos(1);
        assert_eq!(budget.admit(peer(1), just_before, 1).kept, 0);
        assert_eq!(budget.admit(peer(1), t0 + USES_WINDOW, 1).kept, 1);
    }

    #[test]
    fn the_peers_tracked_are_bounded_and_ended_windows_go() {
        let mut budget = uses();
        let t0 = Instant::now();
        for i in 0..MAX_PEERS {
            let key = IpAddr::V4(Ipv4Addr::from(i as u32 + 1));
            budget.admit(key, t0 + Duration::from_millis(i as u64), 1);
        }
        assert_eq!(budget.peers(), MAX_PEERS);
        // One more live peer drops the oldest.
        let late = t0 + Duration::from_secs(1);
        budget.admit(peer(200), late, 1);
        assert_eq!(budget.peers(), MAX_PEERS);
        // The oldest (key 1) was dropped: it starts a fresh window.
        assert_eq!(
            budget
                .admit(IpAddr::V4(Ipv4Addr::from(1u32)), late, 600)
                .kept,
            600
        );
        // Once every window ended, a new peer clears them.
        budget.admit(peer(201), t0 + USES_WINDOW * 3, 1);
        assert_eq!(budget.peers(), 1);
    }
}
