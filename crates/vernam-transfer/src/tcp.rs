// SPDX-License-Identifier: AGPL-3.0-only
//! TCP helpers (blocking std sockets, simple to drive from a background thread over FFI).
//! Works over a LAN, an Android LocalOnlyHotspot, a cable (USB-C Ethernet adapters or USB
//! tethering, SPEC-v0 5.12), or a `usbmuxd` / `adb forward` tunnel: every byte on the wire is
//! already authenticated ciphertext.
//!
//! **Local links only** (SPEC-v0 5.11, [`crate::addr`]): [`connect_hints`] refuses a hint
//! list with any non-local address before it connects anywhere, and [`accept_one`] drops a
//! connection from a non-local peer and keeps listening.
//!
//! IPv6 link-local hints (`fe80::/10`) need an interface scope on the sender. A hint carries
//! none (the receiver's interface index means nothing on the sender), so
//! [`connect_hints_scoped`] tries each scope id the app passes (the indexes of its wired or
//! Wi-Fi interfaces). [`connect_hints`] passes none and so skips such hints. A cable link
//! usually also has an IPv4 link-local address (`169.254/16`), which needs no scope.
//!
//! The two helpers are a pair: [`accept_one`] writes a 5-byte banner `"VXFB" | 2`, and
//! [`connect_hints`] moves on to the next hint unless it reads that banner within the I/O
//! timeout. Both set read and write timeouts, so a stalled peer ends in `Error::Io` (timed
//! out) instead of a thread blocked forever.
//!
//! Retry policy for a receiver whose session fails:
//! * QR mode: discard the sink and call [`accept_one`] again with the same pairing. Anyone
//!   on the LAN can connect first and send garbage; that costs nothing but a retry, and a
//!   recorded session cannot be replayed (the receiver adds a fresh key per session).
//! * Code mode: every connection that reaches SPAKE2 is one guess at the code. Show a new
//!   code after any failure.

use std::io::{Read, Write};
use std::net::{SocketAddr, SocketAddrV6, TcpListener, TcpStream};
use std::time::Duration;

use crate::addr::is_local_addr;
use crate::error::{Error, Result};

const BANNER: &[u8; 5] = b"VXFB\x02";

/// [`connect_hints_scoped`] with no link-local scopes: IPv6 link-local hints are skipped.
pub fn connect_hints(
    hints: &[String],
    connect_timeout: Duration,
    io_timeout: Duration,
) -> Result<TcpStream> {
    connect_hints_scoped(hints, &[], connect_timeout, io_timeout)
}

/// Connect to the first hint (`ip:port`, in order) that accepts within `connect_timeout` and
/// sends the receiver banner within `io_timeout`. The returned stream keeps `io_timeout` as
/// its read and write timeout.
///
/// Fails with [`Error::NotLocal`] before any connection if a hint is not a local address
/// (SPEC-v0 5.11). Entries that are not `ip:port` (a Wi-Fi hint) are skipped. An IPv6
/// link-local hint is tried once per id in `link_local_scopes`, or with its own scope id if
/// it has one (a typed hint); with neither it is skipped.
pub fn connect_hints_scoped(
    hints: &[String],
    link_local_scopes: &[u32],
    connect_timeout: Duration,
    io_timeout: Duration,
) -> Result<TcpStream> {
    // Hints are IP literals (checked when the QR is parsed): no DNS lookup here.
    let addrs: Vec<SocketAddr> = hints
        .iter()
        .filter_map(|h| h.parse::<SocketAddr>().ok())
        .collect();
    if let Some(bad) = addrs.iter().find(|a| !is_local_addr(a.ip())) {
        return Err(Error::NotLocal(bad.ip()));
    }
    for addr in addrs {
        for target in targets(addr, link_local_scopes) {
            if let Some(s) = try_connect(&target, connect_timeout, io_timeout) {
                return Ok(s);
            }
        }
    }
    Err(Error::NoRoute)
}

/// The concrete addresses to try for one hint (several scopes for an IPv6 link-local one).
fn targets(addr: SocketAddr, scopes: &[u32]) -> Vec<SocketAddr> {
    match addr {
        SocketAddr::V6(a) if a.ip().segments()[0] & 0xffc0 == 0xfe80 => {
            if a.scope_id() != 0 {
                vec![addr]
            } else {
                scopes
                    .iter()
                    .map(|&id| SocketAddr::V6(SocketAddrV6::new(*a.ip(), a.port(), 0, id)))
                    .collect()
            }
        }
        _ => vec![addr],
    }
}

fn try_connect(addr: &SocketAddr, connect_timeout: Duration, io: Duration) -> Option<TcpStream> {
    let mut s = TcpStream::connect_timeout(addr, connect_timeout).ok()?;
    set_timeouts(&s, io).ok()?;
    let mut banner = [0u8; 5];
    (s.read_exact(&mut banner).is_ok() && &banner == BANNER).then_some(s)
}

/// Accept one connection from a local peer (SPEC-v0 5.11), set its read and write timeouts
/// and send the banner. A connection from a non-local address is closed at once, with no
/// banner, and the call keeps listening (on a non-blocking listener the next `accept` then
/// returns `WouldBlock` as an `Err`, and the caller polls again). See the module notes for
/// what to do when the session on the returned stream fails.
pub fn accept_one(listener: &TcpListener, io_timeout: Duration) -> Result<TcpStream> {
    loop {
        let (mut s, peer) = listener.accept()?;
        if !is_local_addr(peer.ip()) {
            drop(s);
            continue;
        }
        set_timeouts(&s, io_timeout)?;
        s.write_all(BANNER)?;
        s.flush()?;
        return Ok(s);
    }
}

fn set_timeouts(s: &TcpStream, t: Duration) -> Result<()> {
    s.set_read_timeout(Some(t))?;
    s.set_write_timeout(Some(t))?;
    s.set_nodelay(true)?;
    Ok(())
}
