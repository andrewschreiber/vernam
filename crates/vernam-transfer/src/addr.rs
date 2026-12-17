// SPDX-License-Identifier: AGPL-3.0-only
//! Local-only address policy (SPEC-v0 5.11): pad material never crosses the internet.
//!
//! A transfer may use only an address that cannot be routed beyond the local link or the local
//! network: RFC 1918 private IPv4 (the iOS Personal Hotspot `172.20.10.0/28` and the Android
//! hotspot `192.168.x.x` included), IPv4 link-local `169.254.0.0/16`, IPv6 link-local
//! `fe80::/10`, IPv6 unique local `fc00::/7`, and loopback (tests, and `adb forward` /
//! `usbmuxd` tunnels, which end on the loopback interface).
//!
//! Everything else is refused: public addresses, carrier-grade NAT `100.64.0.0/10` (carriers and
//! Tailscale use it, so it can reach across the internet), the Tailscale IPv6 range
//! `fd7a:115c:a1e0::/48` (a ULA prefix that is an internet overlay), multicast, unspecified,
//! documentation and other reserved ranges. An IPv4-mapped IPv6 address (`::ffff:a.b.c.d`) is
//! judged by its IPv4 address.
//!
//! This check is necessary, not sufficient. A VPN can also use a private range (many use
//! `10.x`), and any local host can relay a connection from the internet. The apps must also
//! advertise and listen only on Wi-Fi, hotspot and wired interfaces, never on a VPN (`tun`,
//! `utun`, `ipsec`) or cellular interface.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// What an address can reach. Only [`is_local`](Self::is_local) scopes may carry a transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AddressScope {
    /// `127.0.0.0/8`, `::1`: this device (tests, `adb forward`, `usbmuxd`). Allowed.
    Loopback,
    /// RFC 1918 `10/8`, `172.16/12`, `192.168/16` (LAN, hotspot, USB tethering). Allowed.
    Private,
    /// `169.254/16`, `fe80::/10`: one link, typically a cable with no DHCP server. Allowed.
    LinkLocal,
    /// IPv6 unique local `fc00::/7` (Tailscale's prefix excluded). Allowed.
    UniqueLocal,
    /// Carrier-grade NAT `100.64/10` and the Tailscale IPv6 prefix. Refused.
    Overlay,
    /// Globally routable. Refused.
    Public,
    /// Multicast or broadcast. Refused.
    Multicast,
    /// `0.0.0.0` or `::`. Refused.
    Unspecified,
    /// Documentation, benchmarking, `0/8`, `240/4`, deprecated IPv6 forms. Refused.
    Reserved,
}

impl AddressScope {
    /// `true` for the scopes a transfer may use: loopback, private, link-local, unique local.
    pub fn is_local(self) -> bool {
        matches!(
            self,
            AddressScope::Loopback
                | AddressScope::Private
                | AddressScope::LinkLocal
                | AddressScope::UniqueLocal
        )
    }
}

/// The scope of `ip` (pure; no lookup).
pub fn classify(ip: IpAddr) -> AddressScope {
    match ip {
        IpAddr::V4(v4) => classify_v4(v4),
        IpAddr::V6(v6) => classify_v6(v6),
    }
}

/// `true` when a transfer may use `ip` ([`classify`] gives a local scope).
pub fn is_local_addr(ip: IpAddr) -> bool {
    classify(ip).is_local()
}

fn classify_v4(ip: Ipv4Addr) -> AddressScope {
    let o = ip.octets();
    match o {
        [0, 0, 0, 0] => AddressScope::Unspecified,
        [127, ..] => AddressScope::Loopback,
        [10, ..] => AddressScope::Private,
        [172, b, ..] if (16..=31).contains(&b) => AddressScope::Private,
        [192, 168, ..] => AddressScope::Private,
        [169, 254, ..] => AddressScope::LinkLocal,
        [100, b, ..] if (64..=127).contains(&b) => AddressScope::Overlay,
        [255, 255, 255, 255] => AddressScope::Multicast,
        [a, ..] if (224..=239).contains(&a) => AddressScope::Multicast,
        [0, ..] => AddressScope::Reserved,
        [a, ..] if a >= 240 => AddressScope::Reserved,
        [192, 0, 0, _] | [192, 0, 2, _] | [198, 51, 100, _] | [203, 0, 113, _] => {
            AddressScope::Reserved
        }
        [198, 18 | 19, ..] => AddressScope::Reserved,
        _ => AddressScope::Public,
    }
}

fn classify_v6(ip: Ipv6Addr) -> AddressScope {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return classify_v4(v4);
    }
    let s = ip.segments();
    let site_local = s[0] & 0xffc0 == 0xfec0; // deprecated
    let documentation = s[0] == 0x2001 && s[1] == 0x0db8;
    let v4_compatible = s[..6] == [0; 6]; // deprecated `::a.b.c.d`
    if ip.is_unspecified() {
        AddressScope::Unspecified
    } else if ip.is_loopback() {
        AddressScope::Loopback
    } else if s[0] & 0xff00 == 0xff00 {
        AddressScope::Multicast
    } else if s[0] & 0xffc0 == 0xfe80 {
        AddressScope::LinkLocal
    } else if s[0] == 0xfd7a && s[1] == 0x115c && s[2] == 0xa1e0 {
        AddressScope::Overlay
    } else if s[0] & 0xfe00 == 0xfc00 {
        AddressScope::UniqueLocal
    } else if site_local || documentation || v4_compatible {
        AddressScope::Reserved
    } else {
        AddressScope::Public
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(s: &str) -> AddressScope {
        classify(s.parse().unwrap())
    }

    #[test]
    fn local_ranges_are_allowed() {
        for (ip, want) in [
            ("127.0.0.1", AddressScope::Loopback),
            ("::1", AddressScope::Loopback),
            ("10.0.0.5", AddressScope::Private),
            ("172.16.0.1", AddressScope::Private),
            ("172.31.255.254", AddressScope::Private),
            ("172.20.10.1", AddressScope::Private), // iOS Personal Hotspot
            ("192.168.49.1", AddressScope::Private), // Android hotspot
            ("169.254.12.34", AddressScope::LinkLocal),
            ("fe80::1", AddressScope::LinkLocal),
            ("febf::1", AddressScope::LinkLocal),
            ("fd12:3456::1", AddressScope::UniqueLocal),
            ("fc00::1", AddressScope::UniqueLocal),
            ("::ffff:192.168.1.2", AddressScope::Private),
        ] {
            assert_eq!(c(ip), want, "{ip}");
            assert!(want.is_local(), "{ip}");
        }
    }

    #[test]
    fn internet_reachable_ranges_are_refused() {
        for (ip, want) in [
            ("8.8.8.8", AddressScope::Public),
            ("172.32.0.1", AddressScope::Public),
            ("172.15.255.255", AddressScope::Public),
            ("100.64.0.1", AddressScope::Overlay),
            ("100.101.102.103", AddressScope::Overlay), // Tailscale IPv4
            ("100.127.255.255", AddressScope::Overlay),
            ("100.128.0.1", AddressScope::Public),
            ("fd7a:115c:a1e0::1", AddressScope::Overlay), // Tailscale IPv6
            ("2606:4700::1111", AddressScope::Public),
            ("2002:c000:204::1", AddressScope::Public), // 6to4
            ("64:ff9b::808:808", AddressScope::Public), // NAT64
            ("::ffff:8.8.8.8", AddressScope::Public),
            ("::ffff:100.64.0.1", AddressScope::Overlay),
            ("224.0.0.251", AddressScope::Multicast),
            ("255.255.255.255", AddressScope::Multicast),
            ("ff02::1", AddressScope::Multicast),
            ("0.0.0.0", AddressScope::Unspecified),
            ("::", AddressScope::Unspecified),
            ("192.0.2.1", AddressScope::Reserved),
            ("198.18.0.1", AddressScope::Reserved),
            ("240.0.0.1", AddressScope::Reserved),
            ("0.1.2.3", AddressScope::Reserved),
            ("2001:db8::1", AddressScope::Reserved),
            ("fec0::1", AddressScope::Reserved),
            ("::1.2.3.4", AddressScope::Reserved),
        ] {
            assert_eq!(c(ip), want, "{ip}");
            assert!(!want.is_local(), "{ip}");
        }
    }
}
