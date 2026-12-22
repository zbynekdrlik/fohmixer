//! A UDP port for a fake device in a test, outside the devices' own range.

use fohmixer_proto::lufs::wire::{POLL_PORT_MIN, POLL_PORT_SPAN};
use std::net::UdpSocket;
use std::sync::atomic::{AtomicU32, Ordering};

/// The first port tried, and how many follow it: all below the devices'
/// range and below the ports the system gives out (from 32768 on Linux,
/// from 49152 on Windows).
const FIRST: u32 = 10_000;
const COUNT: u32 = 20_000;
/// Each process starts elsewhere, so parallel ones seldom meet.
const STEP: u32 = 61;

static NEXT: AtomicU32 = AtomicU32::new(0);

/// A socket on 127.0.0.1 outside the devices' range: a start sweep of
/// another test (or process) polls every port of that range (#264). The
/// system is never asked for "any" port: Windows gives them out in a row
/// from 49152, so many tries in a row can all lie in the range.
pub(crate) fn outside_socket() -> UdpSocket {
    let start = std::process::id() % COUNT * STEP;
    (0..COUNT)
        .find_map(|_| {
            let step = NEXT.fetch_add(1, Ordering::Relaxed);
            let port = FIRST + (start + step) % COUNT;
            UdpSocket::bind(("127.0.0.1", u16::try_from(port).unwrap())).ok()
        })
        .expect("a free port outside the devices' range")
}

#[test]
fn many_sockets_in_a_row_all_lie_outside_the_devices_range() {
    let range = POLL_PORT_MIN..POLL_PORT_MIN + POLL_PORT_SPAN;
    let held: Vec<UdpSocket> = (0..200).map(|_| outside_socket()).collect();
    for socket in &held {
        let port = socket.local_addr().unwrap().port();
        assert!(!range.contains(&port), "{port}");
        assert!(port < 32_768, "{port} is one the system gives out");
    }
}
