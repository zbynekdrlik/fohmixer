//! A peer's budget of UI uses (#291): at most [`USES_MAX`] uses per
//! [`USES_WINDOW`] for each peer, counted in uses, never in batches (a
//! batch carries up to 200 uses, so a budget of batches let one page write
//! about 1200 uses a second). A person taps a few times a second at most;
//! a page that sends more loops, and what passes its budget is refused and
//! counted (the summary's `over_budget`).

use std::collections::HashMap;
use std::net::IpAddr;
use std::time::{Duration, Instant};

use crate::client_report::MAX_PEERS;

/// The window of a peer's budget.
pub const USES_WINDOW: Duration = Duration::from_secs(60);
/// The uses a peer may send per [`USES_WINDOW`] (ten a second on average,
/// a tablet's tab and its Home Screen app behind one address included).
pub const USES_MAX: u32 = 600;

/// What a batch of uses got.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Grant {
    /// The batch's first uses that are kept (the rest is refused).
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

/// Whether `now` is past a window that started at `start`.
fn expired(start: Instant, now: Instant) -> bool {
    now.saturating_duration_since(start) >= USES_WINDOW
}

/// The peers' budgets of uses (clock injected).
#[derive(Debug, Default)]
pub struct UseBudget {
    windows: HashMap<IpAddr, Window>,
}

impl UseBudget {
    /// A batch of `uses` uses of peer `key` at `now`: how many of them fit
    /// the peer's window. A new peer first clears the windows that ended
    /// (and the oldest, when [`MAX_PEERS`] are live).
    pub fn admit(&mut self, key: IpAddr, now: Instant, uses: usize) -> Grant {
        if !self.windows.contains_key(&key) {
            self.make_room(now);
        }
        let window = self.windows.entry(key).or_insert(Window {
            start: now,
            used: 0,
            refused: false,
        });
        if expired(window.start, now) {
            window.start = now;
            window.used = 0;
            window.refused = false;
        }
        let room = USES_MAX.saturating_sub(window.used) as usize;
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
        self.windows.retain(|_, w| !expired(w.start, now));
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
    fn the_budget_is_600_uses_a_minute() {
        assert_eq!(USES_MAX, 600);
        assert_eq!(USES_WINDOW, Duration::from_secs(60));
    }

    #[test]
    fn a_peer_gets_600_uses_a_window_counted_in_uses() {
        let mut budget = UseBudget::default();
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
        let mut budget = UseBudget::default();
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
        let mut budget = UseBudget::default();
        let t0 = Instant::now();
        assert_eq!(budget.admit(peer(1), t0, 600).kept, 600);
        let just_before = t0 + USES_WINDOW - Duration::from_nanos(1);
        assert_eq!(budget.admit(peer(1), just_before, 1).kept, 0);
        assert_eq!(budget.admit(peer(1), t0 + USES_WINDOW, 1).kept, 1);
    }

    #[test]
    fn the_peers_tracked_are_bounded_and_ended_windows_go() {
        let mut budget = UseBudget::default();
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
