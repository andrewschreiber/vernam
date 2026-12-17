// SPDX-License-Identifier: AGPL-3.0-only
//! Pairing material: the QR payload (primary) and the 10-digit SPAKE2 code (no camera).

use std::fmt;

use base64::alphabet::URL_SAFE;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig};
use base64::engine::DecodePaddingMode;
use base64::Engine;
use rand_core::{OsRng, RngCore};
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::{Zeroize, Zeroizing};

use crate::error::{Error, Result};

/// QR text prefix (SPEC-v0 5).
pub const QR_PREFIX: &str = "vernam-xfer:2:";

/// Upper bound on the encoded hint list, to keep the QR scannable.
const MAX_HINTS_LEN: usize = 512;

const B64: GeneralPurpose = GeneralPurpose::new(
    &URL_SAFE,
    GeneralPurposeConfig::new()
        .with_encode_padding(false)
        .with_decode_padding_mode(DecodePaddingMode::Indifferent),
);

/// What the sender learns by scanning the receiver's QR code.
pub struct QrPayload {
    pub(crate) secret: Zeroizing<[u8; 32]>,
    pub(crate) receiver_pub: [u8; 32],
    hints: Vec<String>,
}

impl QrPayload {
    /// Parse `vernam-xfer:2:<base64url(secret || x25519_pub || hints)>`. A hint outside the
    /// local-only policy ([`crate::addr`]) fails the parse with [`Error::NotLocal`].
    pub fn parse(text: &str) -> Result<Self> {
        let body = text
            .trim()
            .strip_prefix(QR_PREFIX)
            .ok_or(Error::BadQr("missing vernam-xfer:2: prefix"))?;
        let raw = Zeroizing::new(
            B64.decode(body)
                .map_err(|_| Error::BadQr("not base64url"))?,
        );
        if raw.len() < 64 {
            return Err(Error::BadQr("payload shorter than 64 bytes"));
        }
        let mut secret = Zeroizing::new([0u8; 32]);
        secret.copy_from_slice(&raw[..32]);
        let mut receiver_pub = [0u8; 32];
        receiver_pub.copy_from_slice(&raw[32..64]);
        let hints = decode_hints(&raw[64..])?;
        Ok(QrPayload {
            secret,
            receiver_pub,
            hints,
        })
    }

    /// `ip:port` addresses where the receiver listens (may be empty, e.g. courier only). Every
    /// one is local ([`crate::addr`]).
    pub fn hints(&self) -> &[String] {
        &self.hints
    }
}

impl fmt::Debug for QrPayload {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("QrPayload")
            .field("secret", &"<redacted>")
            .field("hints", &self.hints)
            .finish()
    }
}

/// The receiver's side of QR pairing. Make a fresh one per transfer, show
/// [`qr_text`](Self::qr_text), and keep it until the TCP session or the courier file arrives.
///
/// Single use: a successful [`receive`](crate::receive) or [`courier::read`](crate::courier::read)
/// destroys the secrets in this value, and later use fails with [`Error::Spent`]. A failed
/// session leaves it usable, so a QR-mode receiver can accept again without a new QR code.
/// A copy kept with [`to_bytes`](Self::to_bytes) is not destroyed by this: delete it after
/// the first success.
pub struct ReceiverPairing {
    pub(crate) secret: Zeroizing<[u8; 32]>,
    pub(crate) x_secret: StaticSecret,
    hints: Vec<String>,
    spent: bool,
}

impl ReceiverPairing {
    /// New random pairing. `hints` are `ip:port` strings put in the QR code; each must be a
    /// local address ([`crate::addr`]), else [`Error::NotLocal`].
    pub fn new(hints: Vec<String>) -> Result<Self> {
        encode_hints(&hints)?;
        let mut secret = Zeroizing::new([0u8; 32]);
        OsRng.fill_bytes(&mut secret[..]);
        Ok(ReceiverPairing {
            secret,
            x_secret: StaticSecret::random_from_rng(OsRng),
            hints,
            spent: false,
        })
    }

    /// `true` after a successful receive.
    pub fn is_spent(&self) -> bool {
        self.spent
    }

    pub(crate) fn check_live(&self) -> Result<()> {
        if self.spent {
            Err(Error::Spent)
        } else {
            Ok(())
        }
    }

    /// Destroy the secrets (the old X25519 secret is zeroized on drop).
    pub(crate) fn burn(&mut self) {
        self.secret.zeroize();
        self.x_secret = StaticSecret::random_from_rng(OsRng);
        self.spent = true;
    }

    pub fn public_key(&self) -> [u8; 32] {
        PublicKey::from(&self.x_secret).to_bytes()
    }

    pub fn hints(&self) -> &[String] {
        &self.hints
    }

    /// The text to encode in the QR code. It contains the secret: show it, never log it.
    pub fn qr_text(&self) -> String {
        let raw = self.raw();
        let mut s = String::from(QR_PREFIX);
        s.push_str(&B64.encode(&raw[..]));
        s
    }

    /// Serialize for storage while waiting for a courier file. This is secret material:
    /// anyone who holds it and a copy of the courier file can decrypt the pad, so keep it
    /// in the app's protected storage and delete it after one success or when the user
    /// gives up. Format: `secret[32] || x25519_secret[32] || hints`. Fails once spent.
    pub fn to_bytes(&self) -> Result<Zeroizing<Vec<u8>>> {
        self.check_live()?;
        let mut out = Zeroizing::new(Vec::with_capacity(64 + MAX_HINTS_LEN));
        out.extend_from_slice(&self.secret[..]);
        out.extend_from_slice(&Zeroizing::new(self.x_secret.to_bytes())[..]);
        out.extend_from_slice(&encode_hints(&self.hints).unwrap_or_default());
        Ok(out)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < 64 {
            return Err(Error::BadQr("stored pairing shorter than 64 bytes"));
        }
        let mut secret = Zeroizing::new([0u8; 32]);
        secret.copy_from_slice(&bytes[..32]);
        let mut xs = Zeroizing::new([0u8; 32]);
        xs.copy_from_slice(&bytes[32..64]);
        let hints = decode_hints(&bytes[64..])?;
        Ok(ReceiverPairing {
            secret,
            x_secret: StaticSecret::from(*xs),
            hints,
            spent: false,
        })
    }

    fn raw(&self) -> Zeroizing<Vec<u8>> {
        let mut raw = Zeroizing::new(Vec::with_capacity(64 + MAX_HINTS_LEN));
        raw.extend_from_slice(&self.secret[..]);
        raw.extend_from_slice(&self.public_key());
        raw.extend_from_slice(&encode_hints(&self.hints).unwrap_or_default());
        raw
    }
}

impl fmt::Debug for ReceiverPairing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReceiverPairing")
            .field("secret", &"<redacted>")
            .field("hints", &self.hints)
            .finish()
    }
}

/// Hints are UTF-8 `ip:port` entries joined by `,` (IPv6 as `[addr]:port`), plus at most
/// one Wi-Fi hint in practice ([`wifi_hint`]; base64url has no `,`).
fn encode_hints(hints: &[String]) -> Result<Vec<u8>> {
    for h in hints {
        check_hint(h)?;
    }
    let joined = hints.join(",");
    if joined.len() > MAX_HINTS_LEN {
        return Err(Error::BadQr("hint list too long"));
    }
    Ok(joined.into_bytes())
}

fn decode_hints(raw: &[u8]) -> Result<Vec<String>> {
    if raw.len() > MAX_HINTS_LEN {
        return Err(Error::BadQr("hint list too long"));
    }
    let s = std::str::from_utf8(raw).map_err(|_| Error::BadQr("hints are not UTF-8"))?;
    let hints: Vec<String> = s
        .split(',')
        .filter(|h| !h.is_empty())
        .map(str::to_owned)
        .collect();
    for h in &hints {
        check_hint(h)?;
    }
    Ok(hints)
}

/// IP literals only: a host name would need a blocking DNS lookup with no timeout, and a
/// hotspot or USB link usually has no resolver. The one other form is a Wi-Fi hint
/// ([`wifi_hint`]), which the TCP client skips.
///
/// Every address must be local (SPEC-v0 5.11, [`crate::addr`]). An IPv6 hint carries no scope
/// id: the receiver's interface index means nothing on the sender, which picks its own
/// interface for a link-local hint ([`crate::tcp::connect_hints_scoped`]).
fn check_hint(h: &str) -> Result<()> {
    if h.starts_with(WIFI_HINT_PREFIX) {
        return parse_wifi_hint(h)
            .map(|_| ())
            .ok_or(Error::BadQr("bad wifi hint"));
    }
    let addr = h
        .parse::<std::net::SocketAddr>()
        .map_err(|_| Error::BadQr("hint is not ip:port"))?;
    if let std::net::SocketAddr::V6(a) = addr {
        if a.scope_id() != 0 {
            return Err(Error::BadQr("an IPv6 hint carries no scope id"));
        }
    }
    if !crate::addr::is_local_addr(addr.ip()) {
        return Err(Error::NotLocal(addr.ip()));
    }
    Ok(())
}

/// Prefix of a Wi-Fi hint: `wifi:<base64url(ssid)>:<base64url(passphrase)>`.
pub const WIFI_HINT_PREFIX: &str = "wifi:";

/// A hint that names the receiver's own Wi-Fi network (an Android LocalOnlyHotspot), so the
/// sender can join it before it connects to the `ip:port` hints. The passphrase is as secret
/// as the QR code that carries it. SSID 1-32 bytes, passphrase 0 or 8-63 bytes (WPA2/WPA3).
pub fn wifi_hint(ssid: &str, passphrase: &str) -> Result<String> {
    if ssid.is_empty() || ssid.len() > 32 {
        return Err(Error::BadQr("ssid must be 1-32 bytes"));
    }
    if !passphrase.is_empty() && !(8..=63).contains(&passphrase.len()) {
        return Err(Error::BadQr("passphrase must be 8-63 bytes"));
    }
    Ok(format!(
        "{WIFI_HINT_PREFIX}{}:{}",
        B64.encode(ssid.as_bytes()),
        B64.encode(passphrase.as_bytes())
    ))
}

/// Parse a hint made by [`wifi_hint`]: `(ssid, passphrase)`, or `None` for any other hint.
pub fn parse_wifi_hint(hint: &str) -> Option<(String, Zeroizing<String>)> {
    let rest = hint.strip_prefix(WIFI_HINT_PREFIX)?;
    let (s, p) = rest.split_once(':')?;
    let ssid = String::from_utf8(B64.decode(s).ok()?).ok()?;
    let pass = Zeroizing::new(String::from_utf8(B64.decode(p).ok()?).ok()?);
    let ok_len =
        !ssid.is_empty() && ssid.len() <= 32 && (pass.is_empty() || (8..=63).contains(&pass.len()));
    ok_len.then_some((ssid, pass))
}

/// A fresh 10-digit pairing code, uniform over 0..10^10, shown as `12345 67890`.
/// Use each code for one attempt only: after a failure, make a new one.
pub fn generate_code() -> String {
    const N: u64 = 10_000_000_000;
    let limit = u64::MAX - (u64::MAX % N);
    let v = loop {
        let x = OsRng.next_u64();
        if x < limit {
            break x % N;
        }
    };
    let s = format!("{v:010}");
    format!("{} {}", &s[..5], &s[5..])
}

/// Strip spaces and dashes; the result must be exactly 10 ASCII digits.
pub fn normalize_code(code: &str) -> Result<Zeroizing<String>> {
    let s: Zeroizing<String> =
        Zeroizing::new(code.chars().filter(|c| !matches!(c, ' ' | '-')).collect());
    if s.len() == 10 && s.bytes().all(|b| b.is_ascii_digit()) {
        Ok(s)
    } else {
        Err(Error::BadCode)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qr_round_trip_and_rejects() {
        let p = ReceiverPairing::new(vec!["192.168.49.1:47100".into(), "[fe80::1]:47100".into()])
            .unwrap();
        let qr = QrPayload::parse(&p.qr_text()).unwrap();
        assert_eq!(&qr.secret[..], &p.secret[..]);
        assert_eq!(qr.receiver_pub, p.public_key());
        assert_eq!(qr.hints(), p.hints());

        let back = ReceiverPairing::from_bytes(&p.to_bytes().unwrap()).unwrap();
        assert_eq!(back.qr_text(), p.qr_text());

        assert!(QrPayload::parse("vernam-xfer:1:AAAA").is_err());
        assert!(QrPayload::parse(&format!("{QR_PREFIX}{}", B64.encode([0u8; 63]))).is_err());
        assert!(ReceiverPairing::new(vec!["no-port".into()]).is_err());
        assert!(ReceiverPairing::new(vec!["phone.local:47100".into()]).is_err());
    }

    /// SPEC-v0 5.11: a QR (or a stored pairing) that points outside the local network is
    /// refused, so no app can be steered into an internet transfer by a crafted QR code.
    #[test]
    fn non_local_hints_are_refused() {
        for bad in [
            "8.8.8.8:47100",
            "100.101.102.103:47100",
            "[2606:4700::1111]:47100",
            "[fd7a:115c:a1e0::1]:47100",
            "[::ffff:8.8.8.8]:47100",
            "0.0.0.0:47100",
        ] {
            assert!(
                matches!(
                    ReceiverPairing::new(vec![bad.into()]),
                    Err(Error::NotLocal(_))
                ),
                "{bad}"
            );
            // A crafted QR with the same hint (bypassing ReceiverPairing::new).
            let mut raw = vec![7u8; 64];
            raw.extend_from_slice(format!("192.168.1.2:1,{bad}").as_bytes());
            let text = format!("{QR_PREFIX}{}", B64.encode(&raw));
            assert!(
                matches!(QrPayload::parse(&text), Err(Error::NotLocal(_))),
                "{bad}"
            );
            assert!(ReceiverPairing::from_bytes(&raw).is_err(), "{bad}");
        }
        assert!(matches!(
            ReceiverPairing::new(vec!["[fe80::1%3]:47100".into()]),
            Err(Error::BadQr(_))
        ));
        for good in [
            "172.20.10.1:47100",
            "169.254.3.4:47100",
            "[fe80::1]:47100",
            "[fd00::2]:47100",
        ] {
            ReceiverPairing::new(vec![good.into()]).unwrap();
        }
    }

    #[test]
    fn wifi_hint_round_trip() {
        let w = wifi_hint("DIRECT-ab Vernam", "pass:word,1").unwrap();
        let p = ReceiverPairing::new(vec![w.clone(), "192.168.49.1:47100".into()]).unwrap();
        let qr = QrPayload::parse(&p.qr_text()).unwrap();
        assert_eq!(qr.hints()[0], w);
        let (ssid, pass) = parse_wifi_hint(&qr.hints()[0]).unwrap();
        assert_eq!(
            (ssid.as_str(), pass.as_str()),
            ("DIRECT-ab Vernam", "pass:word,1")
        );
        assert!(parse_wifi_hint("192.168.49.1:47100").is_none());
        assert!(wifi_hint("", "12345678").is_err());
        assert!(wifi_hint("x", "short").is_err());
        assert!(ReceiverPairing::new(vec!["wifi:!!:".into()]).is_err());
    }

    #[test]
    fn codes() {
        let c = generate_code();
        assert_eq!(normalize_code(&c).unwrap().len(), 10);
        assert_eq!(&*normalize_code("012-345 6789").unwrap(), "0123456789");
        assert!(normalize_code("123456789").is_err());
        assert!(normalize_code("12345678ab").is_err());
    }
}
