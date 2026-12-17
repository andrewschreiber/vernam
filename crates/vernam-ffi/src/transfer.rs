// SPDX-License-Identifier: AGPL-3.0-only
//! Pad transfer (SPEC-v0 section 5), over `vernam-transfer`.
//!
//! Both sides end with a [`PendingPad`]: the pad is written to the pad directory, and the
//! users compare the verify code on both screens before `confirm()`.
//!
//! * QR over TCP: the receiver binds a [`TransferListener`], makes a [`ReceiverPairing`]
//!   with hints `ip:port` and shows `qr_text()`; the sender scans it and calls
//!   [`send_pad_qr`]; the receiver calls `listener.receive_qr`.
//! * Code over TCP (no camera): one device shows [`generate_pairing_code`]; the sender types
//!   it and the receiver's address into [`send_pad_code`]; the receiver calls
//!   `listener.receive_code`. One attempt per code.
//! * Courier file: the sender scans the QR and calls [`write_courier`]; the receiver calls
//!   [`read_courier`] with the stored pairing. **Not for app UI** (SPEC-v0 5.10, 5.11): an app
//!   must not offer a courier file through a share sheet (AirDrop, iCloud, mail, messengers)
//!   or any network path. It stays in the core for a later local-drive mode.
//!
//! **Local links only** (SPEC-v0 5.11): pad material never crosses the internet. Hints, bind
//! addresses and TCP peers must be local ([`transfer_address_scope`]); a QR or a typed hint
//! that names any other address fails with `TransferError::NotLocal` before a connection.
//! A cable (USB-C Ethernet or USB tethering) is a local link (SPEC-v0 5.12): pass the wired
//! interface's index in `TransferOptions.link_local_scopes` for IPv6 link-local hints, and
//! read `PendingPad.route()` to label a transfer "wired".
//!
//! The pad metadata (pad id, creation time, grade, both identity keys) and the pad length
//! travel in the sealed META frame of the version-2 stream, never in clear (SPEC-v0 5.5);
//! the format is in the crate README, Spec notes.
//!
//! **Re-pairing** (SPEC-v0 5.14): when both devices already share a pad, set
//! `PadSetup.existing_pad` on **both** sides (and `existing_pad` on `send_device_*`). The
//! transfer then spends one control block of that pad (about 96 bytes): 32 bytes join the
//! session key, so a recording is safe without them, and a one-time Poly1305 tag
//! authenticates the new pad. A side without it fails with `TransferError::ExistingPad`.

use std::cell::RefCell;
use std::fmt;
use std::io::{BufReader, Read, Write};
use std::net::{IpAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use vernam_otp as otp;
use vernam_transfer as vt;
use zeroize::Zeroizing;

use crate::error::TransferError;
use crate::lock;
use crate::pad::{
    create_pad, create_pad_writer, grade_code, grade_from_code, holds_pad, unix_now, EntropyGrade,
    NewPad, PadSource, PendingPad, VerifyCode, VernamPad,
};
use crate::vault::KeyVault;

/// Progress of a transfer, called after each 1 MiB chunk. Return `false` to cancel.
#[uniffi::export(callback_interface)]
pub trait TransferProgress: Send + Sync {
    fn on_progress(&self, done: u64, total: u64) -> bool;
}

/// What a receiver learns about an incoming pad before its bytes arrive. The identity keys
/// already matched the `PadSetup`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct IncomingPad {
    pub total_len: u64,
    pub pad_id: Vec<u8>,
    /// The sender's creation time (Unix seconds).
    pub created: u64,
    pub entropy_grade: EntropyGrade,
}

/// A receiver's view of a transfer: the header first, then progress. The `*_observed`
/// receive calls take it.
#[uniffi::export(callback_interface)]
pub trait TransferObserver: Send + Sync {
    /// Called once, after the first chunk authenticated and before any pad byte is stored.
    /// Return `false` to refuse (for example too little free space); the call then fails
    /// with `Cancelled` and nothing stays on disk.
    fn on_header(&self, pad: IncomingPad) -> bool;
    /// Called after each 1 MiB chunk. Return `false` to cancel.
    fn on_progress(&self, done: u64, total: u64) -> bool;
}

/// The callbacks one receive uses (both callback styles map onto it).
struct Watch<'a> {
    header: &'a dyn Fn(IncomingPad) -> bool,
    progress: &'a dyn Fn(u64, u64) -> bool,
}

/// Where the new pad goes and who it is shared with.
#[derive(Clone, uniffi::Record)]
pub struct PadSetup {
    /// An empty directory for the pad files (exclude it from backups).
    pub dir: String,
    /// 33-byte serialized Signal ACI identity keys (`0x05 || key`).
    pub my_identity: Vec<u8>,
    pub peer_identity: Vec<u8>,
    /// Re-pairing (SPEC-v0 5.14): an open pad this device already shares with the other
    /// device, for the same two identity keys (a top-up with the same peer; on a new linked
    /// device, this account's pad it already holds). Pass it on **both** sides or on neither:
    /// one side alone fails with `ExistingPad`. `None` (a first meeting): unchanged. The
    /// transfer burns about 96 bytes of its control region on each side, whether it succeeds
    /// or fails. Not for the courier.
    #[uniffi(default = None)]
    pub existing_pad: Option<Arc<VernamPad>>,
}

impl fmt::Debug for PadSetup {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PadSetup")
            .field("dir", &self.dir)
            .field("existing_pad", &self.existing_pad.is_some())
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TransferOptions {
    #[uniffi(default = 3000)]
    pub connect_timeout_ms: u32,
    /// Read and write timeout on the TCP stream.
    #[uniffi(default = 30000)]
    pub io_timeout_ms: u32,
    /// How long a receiver waits for the sender to connect.
    #[uniffi(default = 300000)]
    pub accept_timeout_ms: u32,
    /// The largest pad a receiver accepts (default 8 GiB). The receiver streams the pad into
    /// its pad directory one chunk at a time, so this bounds disk use, not memory.
    #[uniffi(default = 8589934592)]
    pub max_pad_len: u64,
    /// Sender: interface indexes (Android `NetworkInterface.getIndex()`, iOS
    /// `if_nametoindex`) to try for an IPv6 link-local hint (`fe80::/10`), which carries no
    /// scope. Pass the wired interface for a cable transfer. Empty: such hints are skipped.
    #[uniffi(default = [])]
    pub link_local_scopes: Vec<u32>,
}

impl Default for TransferOptions {
    fn default() -> Self {
        TransferOptions {
            connect_timeout_ms: 3000,
            io_timeout_ms: 30000,
            accept_timeout_ms: 300_000,
            max_pad_len: 8 << 30,
            link_local_scopes: Vec::new(),
        }
    }
}

fn connect(hints: &[String], options: &TransferOptions) -> vt::Result<TcpStream> {
    vt::tcp::connect_hints_scoped(
        hints,
        &options.link_local_scopes,
        ms(options.connect_timeout_ms),
        ms(options.io_timeout_ms),
    )
}

// ---- local-only address policy (SPEC-v0 5.11) -------------------------------------------

/// What an address can reach. Only `Loopback`, `Private`, `LinkLocal` and `UniqueLocal` may
/// carry a transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AddressScope {
    /// `127/8`, `::1` (tests, `adb forward`, `usbmuxd`). Allowed.
    Loopback,
    /// RFC 1918, incl. the iOS hotspot `172.20.10.0/28` and USB tethering. Allowed.
    Private,
    /// `169.254/16`, `fe80::/10`: one link, typically a cable. Allowed.
    LinkLocal,
    /// IPv6 `fc00::/7` (the Tailscale prefix excluded). Allowed.
    UniqueLocal,
    /// Carrier-grade NAT `100.64/10` and the Tailscale IPv6 prefix. Refused.
    Overlay,
    /// Globally routable. Refused.
    Public,
    /// Multicast or broadcast. Refused.
    Multicast,
    /// `0.0.0.0` or `::`. Refused.
    Unspecified,
    /// Documentation, benchmarking and other reserved ranges. Refused.
    Reserved,
}

impl From<vt::AddressScope> for AddressScope {
    fn from(s: vt::AddressScope) -> Self {
        use vt::AddressScope as S;
        match s {
            S::Loopback => AddressScope::Loopback,
            S::Private => AddressScope::Private,
            S::LinkLocal => AddressScope::LinkLocal,
            S::UniqueLocal => AddressScope::UniqueLocal,
            S::Overlay => AddressScope::Overlay,
            S::Public => AddressScope::Public,
            S::Multicast => AddressScope::Multicast,
            S::Unspecified => AddressScope::Unspecified,
            S::Reserved => AddressScope::Reserved,
        }
    }
}

/// An IP literal as an app writes it: `[` `]` and a `%zone` suffix are dropped.
fn parse_ip(ip: &str) -> Option<IpAddr> {
    let s = ip.trim();
    let s = s
        .strip_prefix('[')
        .and_then(|r| r.strip_suffix(']'))
        .unwrap_or(s);
    let s = s.split('%').next().unwrap_or(s);
    s.parse().ok()
}

/// The scope of an IP literal (`192.168.1.2`, `fe80::1%en0`, `[fd00::1]`), or `None` if it is
/// not one. Use it to pick which interface addresses go into the QR hints.
#[uniffi::export]
pub fn transfer_address_scope(ip: String) -> Option<AddressScope> {
    parse_ip(&ip).map(|a| vt::classify(a).into())
}

/// `true` when a transfer may use this IP literal (a local scope); `false` for any other
/// address or text. Hints with such an address are refused by the core anyway.
#[uniffi::export]
pub fn transfer_address_allowed(ip: String) -> bool {
    parse_ip(&ip).is_some_and(vt::is_local_addr)
}

/// The TCP connection a transfer used, for the "wired" label (SPEC-v0 5.12).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TransferRoute {
    /// This device's IP on the connection. Match it to an interface: "wired" only when that
    /// interface is a wired (Ethernet adapter) or USB one.
    pub local_address: String,
    /// The peer's IP.
    pub peer_address: String,
    /// The peer address's scope. `LinkLocal` is typical of a cable, but not proof of one.
    pub scope: AddressScope,
}

fn route_of(s: &TcpStream) -> Option<TransferRoute> {
    let local = s.local_addr().ok()?.ip();
    let peer = s.peer_addr().ok()?.ip();
    Some(TransferRoute {
        local_address: local.to_string(),
        peer_address: peer.to_string(),
        scope: vt::classify(peer).into(),
    })
}

fn ms(v: u32) -> Duration {
    Duration::from_millis(u64::from(v.max(1)))
}

// ---- metadata ----------------------------------------------------------------------

const META_MAGIC: &[u8; 4] = b"VMT1";
const META_LEN: usize = 4 + 16 + 8 + 1 + 4 + 33 + 33;

/// The `VMT1` pad metadata (SPEC-v0 5.6); the optical transfer carries the same block.
pub(crate) struct Meta {
    pub(crate) pad_id: [u8; 16],
    pub(crate) created: u64,
    pub(crate) grade: otp::EntropyGrade,
    pub(crate) sender: Vec<u8>,
    pub(crate) receiver: Vec<u8>,
}

impl Meta {
    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(META_LEN);
        b.extend_from_slice(META_MAGIC);
        b.extend_from_slice(&self.pad_id);
        b.extend_from_slice(&self.created.to_le_bytes());
        b.push(grade_code(self.grade));
        b.extend_from_slice(&otp::DEFAULT_CHUNK_SIZE.to_le_bytes());
        b.extend_from_slice(&self.sender);
        b.extend_from_slice(&self.receiver);
        b
    }

    pub(crate) fn decode(b: &[u8]) -> Result<Meta, TransferError> {
        let bad = |r: &str| TransferError::BadMeta { reason: r.into() };
        if b.len() != META_LEN || &b[..4] != META_MAGIC {
            return Err(bad("not a VMT1 metadata block"));
        }
        let chunk = u32::from_le_bytes(b[29..33].try_into().unwrap());
        if chunk != otp::DEFAULT_CHUNK_SIZE {
            return Err(bad("unsupported chunk size"));
        }
        Ok(Meta {
            pad_id: b[4..20].try_into().unwrap(),
            created: u64::from_le_bytes(b[20..28].try_into().unwrap()),
            grade: grade_from_code(b[28]).ok_or_else(|| bad("unknown entropy grade"))?,
            sender: b[33..66].to_vec(),
            receiver: b[66..99].to_vec(),
        })
    }
}

fn verify_code(t: &vt::Transferred) -> VerifyCode {
    VerifyCode {
        words: t.verify.words.iter().map(|w| w.to_string()).collect(),
        digits: t.verify.digits_grouped(),
    }
}

// ---- re-pairing with an existing pad (SPEC-v0 5.14) ------------------------------------

fn existing_err(e: otp::Error) -> TransferError {
    TransferError::ExistingPad {
        reason: e.to_string(),
    }
}

/// The existing pad must be the pad of these two identity keys (same role).
fn check_existing(p: &otp::Pad, my: &[u8], peer: &[u8]) -> Result<(), TransferError> {
    if otp::role_from_identities(my, peer)? != p.role() {
        return Err(TransferError::ExistingPad {
            reason: "the existing pad belongs to other identity keys".into(),
        });
    }
    Ok(())
}

/// Sender: reserves and burns one control block of `p` (durable before any byte is read).
pub(crate) fn take_repair(
    p: &mut otp::Pad,
    my: &[u8],
    peer: &[u8],
) -> Result<vt::RepairKey, TransferError> {
    check_existing(p, my, peer)?;
    let b = p.reserve_repair_bytes().map_err(existing_err)?;
    Ok(vt::RepairKey {
        reference: b.reference.to_vec(),
        secret: vt::RepairSecret {
            ikm: b.ikm,
            mac_key: b.mac_key,
        },
    })
}

/// Sender: the re-pairing key from `setup.existing_pad`, if set.
pub(crate) fn sender_repair(setup: &PadSetup) -> Result<Option<vt::RepairKey>, TransferError> {
    setup
        .existing_pad
        .as_ref()
        .map(|ep| ep.with_pad(|p| take_repair(p, &setup.my_identity, &setup.peer_identity)))
        .transpose()
}

/// Receiver: the bytes `reference` names in `ep`, burned durably before they are read.
/// `from_own`: the sender is this account's primary (a device copy), not the peer.
pub(crate) fn resolve_repair(
    ep: &VernamPad,
    my: &[u8],
    peer: &[u8],
    reference: &[u8],
    from_own: bool,
) -> Result<vt::RepairSecret, TransferError> {
    ep.with_pad(|p| {
        check_existing(p, my, peer)?;
        let b = p
            .accept_repair_bytes(reference, from_own)
            .map_err(existing_err)?;
        Ok(vt::RepairSecret {
            ikm: b.ikm,
            mac_key: b.mac_key,
        })
    })
}

/// Receiver, after the transfer proved that the sender holds the bytes `reference` names
/// (the key check matched and the one-time tag verified): the existing pad's lane rises as
/// for an accepted envelope (SPEC-v0 5.14). Best effort: on an error the lane stays where
/// it was, which is safe (the bytes are consumed either way), so the transfer still counts.
pub(crate) fn confirm_repair(ep: &VernamPad, reference: &[u8], from_own: bool) {
    let _ = ep.with_pad(|p| {
        p.confirm_repair_bytes(reference, from_own)
            .map_err(crate::error::PadError::from)
    });
}

fn no_courier_repair(setup: &PadSetup) -> Result<(), TransferError> {
    if setup.existing_pad.is_some() {
        return Err(TransferError::ExistingPad {
            reason: "a courier file cannot be re-paired".into(),
        });
    }
    Ok(())
}

// ---- sender ---------------------------------------------------------------------------

/// Counts the pad bytes the transfer actually read.
struct Counting<'a> {
    inner: &'a [u8],
    read: u64,
}

impl Read for Counting<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.read += n as u64;
        Ok(n)
    }
}

/// Creates the local pad, then runs `go` (the transfer). On failure the local pad is shredded,
/// and the source is given back only if the transfer read no pad byte (it failed before the
/// receiver proved its key), so a retry never sends the same bytes into a second session.
fn send_common(
    source: &PadSource,
    setup: &PadSetup,
    vault: Arc<dyn KeyVault>,
    route: Option<TransferRoute>,
    go: impl FnOnce(&mut Counting<'_>, &[u8]) -> vt::Result<vt::Transferred>,
) -> Result<Arc<PendingPad>, TransferError> {
    let (bytes, grade) = source.take().ok_or(TransferError::Source {
        reason: "the pad source is spent".into(),
    })?;
    let mut pad_id = [0u8; 16];
    if let Err(e) = getrandom::fill(&mut pad_id) {
        source.restore(bytes, grade);
        return Err(TransferError::Internal {
            reason: e.to_string(),
        });
    }
    let meta = Meta {
        pad_id,
        created: unix_now(),
        grade,
        sender: setup.my_identity.clone(),
        receiver: setup.peer_identity.clone(),
    };
    let new = NewPad {
        dir: &setup.dir,
        pad_id,
        created: meta.created,
        grade,
        my_identity: &setup.my_identity,
        peer_identity: &setup.peer_identity,
    };
    let pad = match create_pad(new, &bytes, vault) {
        Ok(p) => p,
        Err(e) => {
            source.restore(bytes, grade);
            return Err(e.into());
        }
    };
    let mut reader = Counting {
        inner: &bytes,
        read: 0,
    };
    let res = go(&mut reader, &meta.encode());
    let read = reader.read;
    match res {
        Ok(t) => Ok(PendingPad::new(pad, verify_code(&t), route)),
        Err(e) => {
            let _ = pad.destroy();
            if read == 0 {
                source.restore(bytes, grade);
            }
            Err(e.into())
        }
    }
}

/// Sends a pad to the receiver whose QR code was scanned (TCP to its hints).
/// `source` is consumed on success (and kept if the transfer failed before any pad byte left).
#[uniffi::export]
pub fn send_pad_qr(
    qr_text: String,
    source: Arc<PadSource>,
    setup: PadSetup,
    options: TransferOptions,
    vault: Arc<dyn KeyVault>,
    progress: Box<dyn TransferProgress>,
) -> Result<Arc<PendingPad>, TransferError> {
    let qr = vt::QrPayload::parse(&qr_text)?;
    let mut conn = connect(qr.hints(), &options)?;
    let repair = sender_repair(&setup)?;
    send_common(&source, &setup, vault, route_of(&conn), |reader, meta| {
        let len = reader.inner.len() as u64;
        vt::send_with(
            &mut conn,
            vt::SenderAuth::Qr(&qr),
            reader,
            len,
            meta,
            repair,
            &mut |d, t| progress.on_progress(d, t),
        )
    })
}

/// Sends a pad with a 10-digit code (SPAKE2) to a receiver at one of `hints` (`ip:port`).
/// Every hint must be a local address (else `NotLocal`, before any connection).
#[uniffi::export]
pub fn send_pad_code(
    code: String,
    hints: Vec<String>,
    source: Arc<PadSource>,
    setup: PadSetup,
    options: TransferOptions,
    vault: Arc<dyn KeyVault>,
    progress: Box<dyn TransferProgress>,
) -> Result<Arc<PendingPad>, TransferError> {
    vt::normalize_code(&code)?;
    let mut conn = connect(&hints, &options)?;
    let repair = sender_repair(&setup)?;
    send_common(&source, &setup, vault, route_of(&conn), |reader, meta| {
        let len = reader.inner.len() as u64;
        vt::send_with(
            &mut conn,
            vt::SenderAuth::Code(&code),
            reader,
            len,
            meta,
            repair,
            &mut |d, t| progress.on_progress(d, t),
        )
    })
}

/// Writes a courier file (`*.vpadx`, ciphertext only) for the receiver whose QR was scanned.
/// The file is written through `<path>.part` and renamed when complete.
///
/// **Not for app UI** (SPEC-v0 5.10, 5.11): never offer the file through a share sheet or any
/// network path. Kept in the core for a later local-drive mode.
#[uniffi::export]
pub fn write_courier(
    path: String,
    qr_text: String,
    source: Arc<PadSource>,
    setup: PadSetup,
    vault: Arc<dyn KeyVault>,
    progress: Box<dyn TransferProgress>,
) -> Result<Arc<PendingPad>, TransferError> {
    let qr = vt::QrPayload::parse(&qr_text)?;
    no_courier_repair(&setup)?;
    send_common(&source, &setup, vault, None, |reader, meta| {
        let len = reader.inner.len() as u64;
        vt::write_atomically(Path::new(&path), |f| {
            vt::courier::write(f, &qr, reader, len, meta, &mut |d, t| {
                progress.on_progress(d, t)
            })
        })
    })
}

/// The receiver's own Wi-Fi network (an Android LocalOnlyHotspot), carried in the QR hints.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct WifiHint {
    pub ssid: String,
    pub passphrase: String,
}

/// A Wi-Fi hint for [`ReceiverPairing::new`]'s `hints`, next to the `ip:port` hints. The TCP
/// client skips it; the sender's app reads it with [`qr_wifi_hint`] and joins that network
/// first. SSID 1-32 bytes, passphrase empty or 8-63 bytes.
#[uniffi::export]
pub fn wifi_hint(ssid: String, passphrase: String) -> Result<String, TransferError> {
    Ok(vt::wifi_hint(&ssid, &passphrase)?)
}

/// The first Wi-Fi hint in a scanned QR text, if any. Fails on a QR text that does not parse.
#[uniffi::export]
pub fn qr_wifi_hint(qr_text: String) -> Result<Option<WifiHint>, TransferError> {
    let qr = vt::QrPayload::parse(&qr_text)?;
    Ok(qr.hints().iter().find_map(|h| {
        vt::parse_wifi_hint(h).map(|(ssid, pass)| WifiHint {
            ssid,
            passphrase: pass.to_string(),
        })
    }))
}

/// The sending side of a code-mode transfer shows this code: `12345 67890`.
#[uniffi::export]
pub fn generate_pairing_code() -> String {
    vt::generate_code()
}

// ---- receiver -------------------------------------------------------------------------

/// The receiver's sink, made from the sealed metadata once it authenticated.
type OnHeader<'a, S> = Box<dyn FnOnce(&vt::StreamHeader) -> vt::Result<S> + 'a>;

/// What a receive makes: a pad from the peer (`VMT1`), or a linked-device copy of this
/// user's own pad (`VMD1`, SPEC-v0 2.10).
#[derive(Clone, Copy)]
enum Purpose {
    Pad,
    Device,
}

/// Checks the sealed metadata's identities against `setup` (the sinks check them again).
fn check_meta_identities(
    purpose: Purpose,
    setup: &PadSetup,
    meta: &[u8],
) -> Result<(), TransferError> {
    let ok = match purpose {
        Purpose::Pad => {
            let m = Meta::decode(meta)?;
            m.sender == setup.peer_identity && m.receiver == setup.my_identity
        }
        Purpose::Device => {
            let m = DevMeta::decode(meta)?;
            m.party == setup.my_identity && m.peer == setup.peer_identity
        }
    };
    if ok {
        Ok(())
    } else {
        Err(TransferError::IdentityMismatch)
    }
}

/// Runs `go` (the transfer) and streams the pad straight into the pad directory: `make`
/// checks the header against `setup`, asks the app, and starts the sink; each authenticated
/// chunk is sealed into `VPAD1` as it arrives, so memory use is about two chunks whatever
/// the pad size. `finish` writes the pad state only after the final frame proved the stream
/// complete; on any error the files are removed. With `setup.existing_pad`, `go` gets a
/// re-pairing resolver (SPEC-v0 5.14) that checks the identities, then burns the bytes.
#[allow(clippy::too_many_arguments)]
fn receive_common<S: Write>(
    setup: &PadSetup,
    purpose: Purpose,
    route: Option<TransferRoute>,
    cancelled: Option<&AtomicBool>,
    progress: &dyn Fn(u64, u64) -> bool,
    make: impl FnOnce(&vt::StreamHeader) -> Result<S, TransferError>,
    finish: impl FnOnce(S) -> Result<otp::Pad, TransferError>,
    go: impl FnOnce(
        OnHeader<'_, S>,
        Option<vt::Resolver<'_>>,
        vt::Progress<'_>,
    ) -> vt::Result<(vt::Transferred, S)>,
) -> Result<Arc<PendingPad>, TransferError> {
    // Refuse a bad local setup before talking to anyone.
    otp::role_from_identities(&setup.my_identity, &setup.peer_identity)?;
    if holds_pad(&setup.dir) {
        return Err(TransferError::Pad {
            error: "the directory already holds a pad".into(),
        });
    }
    if let Some(ep) = &setup.existing_pad {
        ep.with_pad(|p| check_existing(p, &setup.my_identity, &setup.peer_identity))?;
    }
    // The first callback error, kept with its detail (the stream only sees a short error).
    let refused: RefCell<Option<TransferError>> = RefCell::new(None);
    // The reference the resolver accepted, confirmed only after the transfer succeeds.
    let accepted: RefCell<Option<Vec<u8>>> = RefCell::new(None);
    let from_own = matches!(purpose, Purpose::Device);
    let res = {
        let (refused, accepted) = (&refused, &accepted);
        let on: OnHeader<'_, S> = Box::new(move |h: &vt::StreamHeader| {
            make(h).map_err(|e| {
                refused.borrow_mut().get_or_insert(e);
                vt::Error::Cancelled
            })
        });
        let resolver = setup.existing_pad.as_ref().map(|ep| {
            Box::new(move |meta: &[u8], reference: &[u8]| {
                check_meta_identities(purpose, setup, meta)
                    .and_then(|()| {
                        resolve_repair(
                            ep,
                            &setup.my_identity,
                            &setup.peer_identity,
                            reference,
                            from_own,
                        )
                    })
                    .inspect(|_| *accepted.borrow_mut() = Some(reference.to_vec()))
                    .map_err(|e| {
                        refused.borrow_mut().get_or_insert(e);
                        vt::Error::ExistingPad("the existing pad refused the reference")
                    })
            }) as vt::Resolver<'_>
        });
        go(on, resolver, &mut |done, total| {
            !cancelled.is_some_and(|c| c.load(Ordering::SeqCst)) && progress(done, total)
        })
    };
    match res {
        Ok((t, sink)) => {
            if let (Some(ep), Some(r)) = (&setup.existing_pad, accepted.take()) {
                confirm_repair(ep, &r, from_own);
            }
            let pad = finish(sink)?;
            Ok(PendingPad::new(pad, verify_code(&t), route))
        }
        Err(e) => Err(refused.take().unwrap_or_else(|| e.into())),
    }
}

/// The sink of a peer pad: checks `VMT1` against `setup`, then a `PadWriter`.
fn pad_sink<'a>(
    setup: &'a PadSetup,
    options: &TransferOptions,
    vault: Arc<dyn KeyVault>,
    header: &'a dyn Fn(IncomingPad) -> bool,
) -> impl FnOnce(&vt::StreamHeader) -> Result<otp::PadWriter, TransferError> + 'a {
    let max = options.max_pad_len;
    move |h: &vt::StreamHeader| {
        if h.total_len > max {
            return Err(TransferError::PadTooLarge {
                total_len: h.total_len,
                max,
            });
        }
        let meta = Meta::decode(&h.meta)?;
        if meta.sender != setup.peer_identity || meta.receiver != setup.my_identity {
            return Err(TransferError::IdentityMismatch);
        }
        let info = IncomingPad {
            total_len: h.total_len,
            pad_id: meta.pad_id.to_vec(),
            created: meta.created,
            entropy_grade: meta.grade.into(),
        };
        if !header(info) {
            return Err(TransferError::Cancelled);
        }
        let new = NewPad {
            dir: &setup.dir,
            pad_id: meta.pad_id,
            created: meta.created,
            grade: meta.grade,
            my_identity: &setup.my_identity,
            peer_identity: &setup.peer_identity,
        };
        Ok(create_pad_writer(new, h.total_len, vault)?)
    }
}

/// The sink of a device copy: checks `VMD1` against `setup` (same account, same peer),
/// then the pad bytes go to a `PadWriter` and the rest is the snapshot.
fn device_sink<'a>(
    setup: &'a PadSetup,
    options: &TransferOptions,
    vault: Arc<dyn KeyVault>,
    header: &'a dyn Fn(IncomingPad) -> bool,
) -> impl FnOnce(&vt::StreamHeader) -> Result<DeviceSink, TransferError> + 'a {
    let max = options.max_pad_len;
    move |h: &vt::StreamHeader| {
        let meta = DevMeta::decode(&h.meta)?;
        if meta.party != setup.my_identity || meta.peer != setup.peer_identity {
            return Err(TransferError::IdentityMismatch);
        }
        if meta.pad_len > max {
            return Err(TransferError::PadTooLarge {
                total_len: meta.pad_len,
                max,
            });
        }
        if h.total_len < meta.pad_len || h.total_len - meta.pad_len > MAX_SNAPSHOT {
            return Err(TransferError::BadMeta {
                reason: "the device snapshot length is out of range".into(),
            });
        }
        let info = IncomingPad {
            total_len: meta.pad_len,
            pad_id: meta.pad_id.to_vec(),
            created: meta.created,
            entropy_grade: meta.grade.into(),
        };
        if !header(info) {
            return Err(TransferError::Cancelled);
        }
        let new = NewPad {
            dir: &setup.dir,
            pad_id: meta.pad_id,
            created: meta.created,
            grade: meta.grade,
            my_identity: &setup.my_identity,
            peer_identity: &setup.peer_identity,
        };
        Ok(DeviceSink {
            writer: create_pad_writer(new, meta.pad_len, vault)?,
            pad_left: meta.pad_len,
            snapshot: Zeroizing::new(Vec::new()),
            snapshot_len: h.total_len - meta.pad_len,
        })
    }
}

fn finish_pad(w: otp::PadWriter) -> Result<otp::Pad, TransferError> {
    Ok(w.finish()?)
}

fn finish_device(s: DeviceSink) -> Result<otp::Pad, TransferError> {
    Ok(s.writer.finish_device(&s.snapshot)?)
}

/// The receiver's QR pairing: a fresh secret and X25519 key. Spent by the first successful
/// receive; a failed session leaves it usable for a retry. Its methods wait while a
/// transfer on it is running (not while the listener waits for a connection).
#[derive(uniffi::Object)]
pub struct ReceiverPairing {
    inner: Mutex<vt::ReceiverPairing>,
}

#[uniffi::export]
impl ReceiverPairing {
    /// `hints`: `ip:port` literals of the listener (IPv6 as `[addr]:port`, no `%zone`), and
    /// optionally one [`wifi_hint`]; may be empty. Each address must be local
    /// ([`transfer_address_allowed`]), else `NotLocal`. Advertise only Wi-Fi, hotspot and
    /// wired interfaces, never a VPN or cellular one (SPEC-v0 5.11).
    #[uniffi::constructor]
    pub fn new(hints: Vec<String>) -> Result<Arc<Self>, TransferError> {
        Ok(Arc::new(ReceiverPairing {
            inner: Mutex::new(vt::ReceiverPairing::new(hints)?),
        }))
    }

    /// Restores a pairing kept while a courier file travels.
    #[uniffi::constructor]
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Arc<Self>, TransferError> {
        let bytes = Zeroizing::new(bytes);
        Ok(Arc::new(ReceiverPairing {
            inner: Mutex::new(vt::ReceiverPairing::from_bytes(&bytes)?),
        }))
    }

    /// The QR code text. It holds the secret: show it, never log it.
    pub fn qr_text(&self) -> Result<String, TransferError> {
        Ok(lock(&self.inner)?.qr_text())
    }

    /// Secret material for protected storage (Keychain / Keystore-wrapped). Delete the
    /// stored copy after the first success or when the user gives up.
    pub fn to_bytes(&self) -> Result<Vec<u8>, TransferError> {
        Ok(lock(&self.inner)?.to_bytes()?.to_vec())
    }

    pub fn is_spent(&self) -> Result<bool, TransferError> {
        Ok(lock(&self.inner)?.is_spent())
    }

    pub fn hints(&self) -> Result<Vec<String>, TransferError> {
        Ok(lock(&self.inner)?.hints().to_vec())
    }
}

/// A TCP listener for one incoming transfer at a time (LAN, hotspot, a cable, or an
/// `adb forward` / `usbmuxd` tunnel). Every byte on the wire is authenticated ciphertext.
/// Only local peers are accepted (SPEC-v0 5.11); others are closed at once.
#[derive(uniffi::Object)]
pub struct TransferListener {
    listener: TcpListener,
    cancelled: AtomicBool,
}

impl TransferListener {
    fn accept(&self, options: &TransferOptions) -> Result<TcpStream, TransferError> {
        self.listener.set_nonblocking(true)?;
        let deadline = Instant::now() + ms(options.accept_timeout_ms);
        loop {
            if self.cancelled.load(Ordering::SeqCst) {
                return Err(TransferError::Cancelled);
            }
            match vt::tcp::accept_one(&self.listener, ms(options.io_timeout_ms)) {
                Ok(s) => {
                    // BSD sockets (iOS, macOS) inherit O_NONBLOCK from the listener.
                    s.set_nonblocking(false)?;
                    return Ok(s);
                }
                // WouldBlock: nobody yet. Any other error is one bad connection; keep waiting.
                Err(_) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(50))
                }
                Err(_) => return Err(TransferError::TimedOut),
            }
        }
    }
}

#[uniffi::export]
impl TransferListener {
    /// Binds `address` (an IP literal and a port), for example `0.0.0.0:0` (any interface, a
    /// free port) or a wired interface's `169.254.x.y:0`. A specific address must be local
    /// (else `NotLocal`). Whatever the bind, a connection from a non-local peer is dropped.
    #[uniffi::constructor]
    pub fn bind(address: String) -> Result<Arc<Self>, TransferError> {
        let addr: std::net::SocketAddr = address.parse().map_err(|_| TransferError::Io {
            reason: "the bind address is not ip:port".into(),
        })?;
        if !addr.ip().is_unspecified() && !vt::is_local_addr(addr.ip()) {
            return Err(vt::Error::NotLocal(addr.ip()).into());
        }
        let listener = TcpListener::bind(addr)?;
        Ok(Arc::new(TransferListener {
            listener,
            cancelled: AtomicBool::new(false),
        }))
    }

    /// The bound port, for the `ip:port` hints.
    pub fn port(&self) -> Result<u16, TransferError> {
        Ok(self.listener.local_addr()?.port())
    }

    /// Stops a waiting or running receive (at the next chunk or poll). Final: make a new
    /// listener to receive again.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    /// Waits for the sender that scanned `pairing`'s QR code and receives the pad. On an
    /// error, call again with the same pairing to retry (unless `Spent`).
    pub fn receive_qr(
        &self,
        pairing: Arc<ReceiverPairing>,
        setup: PadSetup,
        options: TransferOptions,
        vault: Arc<dyn KeyVault>,
        progress: Box<dyn TransferProgress>,
    ) -> Result<Arc<PendingPad>, TransferError> {
        let watch = Watch {
            header: &|_| true,
            progress: &|d, t| progress.on_progress(d, t),
        };
        self.qr(pairing, setup, options, vault, watch, Purpose::Pad)
    }

    /// [`Self::receive_qr`] with a [`TransferObserver`]: the app sees the pad's size, id and
    /// grade before any byte is stored, and can refuse it.
    pub fn receive_qr_observed(
        &self,
        pairing: Arc<ReceiverPairing>,
        setup: PadSetup,
        options: TransferOptions,
        vault: Arc<dyn KeyVault>,
        observer: Box<dyn TransferObserver>,
    ) -> Result<Arc<PendingPad>, TransferError> {
        let watch = Watch {
            header: &|p| observer.on_header(p),
            progress: &|d, t| observer.on_progress(d, t),
        };
        self.qr(pairing, setup, options, vault, watch, Purpose::Pad)
    }

    /// Waits for a sender with the 10-digit `code` (SPAKE2). After any failure, show a new
    /// code: every connection is one guess.
    pub fn receive_code(
        &self,
        code: String,
        setup: PadSetup,
        options: TransferOptions,
        vault: Arc<dyn KeyVault>,
        progress: Box<dyn TransferProgress>,
    ) -> Result<Arc<PendingPad>, TransferError> {
        let watch = Watch {
            header: &|_| true,
            progress: &|d, t| progress.on_progress(d, t),
        };
        self.code(code, setup, options, vault, watch, Purpose::Pad)
    }

    /// New linked device (SPEC-v0 2.10): waits for this account's primary that scanned
    /// `pairing`'s QR code and receives its copy of the pad. `setup.my_identity` is this
    /// account's identity key, `setup.peer_identity` the peer's. Confirm after the verify
    /// codes match, as for any transfer.
    pub fn receive_device_qr(
        &self,
        pairing: Arc<ReceiverPairing>,
        setup: PadSetup,
        options: TransferOptions,
        vault: Arc<dyn KeyVault>,
        observer: Box<dyn TransferObserver>,
    ) -> Result<Arc<PendingPad>, TransferError> {
        let watch = Watch {
            header: &|p| observer.on_header(p),
            progress: &|d, t| observer.on_progress(d, t),
        };
        self.qr(pairing, setup, options, vault, watch, Purpose::Device)
    }

    /// New linked device: waits for the primary that typed this device's 10-digit `code`.
    pub fn receive_device_code(
        &self,
        code: String,
        setup: PadSetup,
        options: TransferOptions,
        vault: Arc<dyn KeyVault>,
        observer: Box<dyn TransferObserver>,
    ) -> Result<Arc<PendingPad>, TransferError> {
        let watch = Watch {
            header: &|p| observer.on_header(p),
            progress: &|d, t| observer.on_progress(d, t),
        };
        self.code(code, setup, options, vault, watch, Purpose::Device)
    }

    /// [`Self::receive_code`] with a [`TransferObserver`].
    pub fn receive_code_observed(
        &self,
        code: String,
        setup: PadSetup,
        options: TransferOptions,
        vault: Arc<dyn KeyVault>,
        observer: Box<dyn TransferObserver>,
    ) -> Result<Arc<PendingPad>, TransferError> {
        let watch = Watch {
            header: &|p| observer.on_header(p),
            progress: &|d, t| observer.on_progress(d, t),
        };
        self.code(code, setup, options, vault, watch, Purpose::Pad)
    }
}

impl TransferListener {
    fn qr(
        &self,
        pairing: Arc<ReceiverPairing>,
        setup: PadSetup,
        options: TransferOptions,
        vault: Arc<dyn KeyVault>,
        watch: Watch<'_>,
        purpose: Purpose,
    ) -> Result<Arc<PendingPad>, TransferError> {
        if lock(&pairing.inner)?.is_spent() {
            return Err(TransferError::Spent);
        }
        // Not locked while waiting, so the UI can still read `qr_text()`.
        let mut conn = self.accept(&options)?;
        let route = route_of(&conn);
        let mut pairing = lock(&pairing.inner)?;
        let c = Some(&self.cancelled);
        match purpose {
            Purpose::Pad => receive_common(
                &setup,
                purpose,
                route,
                c,
                watch.progress,
                pad_sink(&setup, &options, vault, watch.header),
                finish_pad,
                |make, resolver, p| {
                    vt::receive_streaming_with(
                        &mut conn,
                        vt::ReceiverAuth::Qr(&mut pairing),
                        make,
                        resolver,
                        p,
                    )
                },
            ),
            Purpose::Device => receive_common(
                &setup,
                purpose,
                route,
                c,
                watch.progress,
                device_sink(&setup, &options, vault, watch.header),
                finish_device,
                |make, resolver, p| {
                    vt::receive_streaming_with(
                        &mut conn,
                        vt::ReceiverAuth::Qr(&mut pairing),
                        make,
                        resolver,
                        p,
                    )
                },
            ),
        }
    }

    fn code(
        &self,
        code: String,
        setup: PadSetup,
        options: TransferOptions,
        vault: Arc<dyn KeyVault>,
        watch: Watch<'_>,
        purpose: Purpose,
    ) -> Result<Arc<PendingPad>, TransferError> {
        vt::normalize_code(&code)?;
        let mut conn = self.accept(&options)?;
        let route = route_of(&conn);
        let c = Some(&self.cancelled);
        match purpose {
            Purpose::Pad => receive_common(
                &setup,
                purpose,
                route,
                c,
                watch.progress,
                pad_sink(&setup, &options, vault, watch.header),
                finish_pad,
                |make, resolver, p| {
                    vt::receive_streaming_with(
                        &mut conn,
                        vt::ReceiverAuth::Code(&code),
                        make,
                        resolver,
                        p,
                    )
                },
            ),
            Purpose::Device => receive_common(
                &setup,
                purpose,
                route,
                c,
                watch.progress,
                device_sink(&setup, &options, vault, watch.header),
                finish_device,
                |make, resolver, p| {
                    vt::receive_streaming_with(
                        &mut conn,
                        vt::ReceiverAuth::Code(&code),
                        make,
                        resolver,
                        p,
                    )
                },
            ),
        }
    }
}

/// Reads a courier file for `pairing` (spent on success). **Not for app UI** (see
/// [`write_courier`]).
#[uniffi::export]
pub fn read_courier(
    path: String,
    pairing: Arc<ReceiverPairing>,
    setup: PadSetup,
    options: TransferOptions,
    vault: Arc<dyn KeyVault>,
    progress: Box<dyn TransferProgress>,
) -> Result<Arc<PendingPad>, TransferError> {
    let watch = Watch {
        header: &|_| true,
        progress: &|d, t| progress.on_progress(d, t),
    };
    courier(path, pairing, setup, options, vault, watch, Purpose::Pad)
}

/// [`read_courier`] with a [`TransferObserver`].
#[uniffi::export]
pub fn read_courier_observed(
    path: String,
    pairing: Arc<ReceiverPairing>,
    setup: PadSetup,
    options: TransferOptions,
    vault: Arc<dyn KeyVault>,
    observer: Box<dyn TransferObserver>,
) -> Result<Arc<PendingPad>, TransferError> {
    let watch = Watch {
        header: &|p| observer.on_header(p),
        progress: &|d, t| observer.on_progress(d, t),
    };
    courier(path, pairing, setup, options, vault, watch, Purpose::Pad)
}

#[allow(clippy::too_many_arguments)]
fn courier(
    path: String,
    pairing: Arc<ReceiverPairing>,
    setup: PadSetup,
    options: TransferOptions,
    vault: Arc<dyn KeyVault>,
    watch: Watch<'_>,
    purpose: Purpose,
) -> Result<Arc<PendingPad>, TransferError> {
    no_courier_repair(&setup)?;
    let mut pairing = lock(&pairing.inner)?;
    let mut input = BufReader::new(std::fs::File::open(&path)?);
    match purpose {
        Purpose::Pad => receive_common(
            &setup,
            purpose,
            None,
            None,
            watch.progress,
            pad_sink(&setup, &options, vault, watch.header),
            finish_pad,
            |make, _, p| vt::courier::read_streaming(&mut input, &mut pairing, make, p),
        ),
        Purpose::Device => receive_common(
            &setup,
            purpose,
            None,
            None,
            watch.progress,
            device_sink(&setup, &options, vault, watch.header),
            finish_device,
            |make, _, p| vt::courier::read_streaming(&mut input, &mut pairing, make, p),
        ),
    }
}

// ---- party-internal copy (SPEC-v0 2.10) -----------------------------------------------

const DEV_MAGIC: &[u8; 4] = b"VMD1";
const DEV_META_LEN: usize = 4 + 16 + 8 + 1 + 4 + 33 + 33 + 8 + 4;
/// The largest device snapshot a receiver accepts.
const MAX_SNAPSHOT: u64 = 64 << 20;

/// `VMD1` metadata (SPEC-v0 5.6): one party's own pad, copied to its new linked device.
struct DevMeta {
    pad_id: [u8; 16],
    created: u64,
    grade: otp::EntropyGrade,
    party: Vec<u8>,
    peer: Vec<u8>,
    pad_len: u64,
    device: u32,
}

impl DevMeta {
    fn encode(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(DEV_META_LEN);
        b.extend_from_slice(DEV_MAGIC);
        b.extend_from_slice(&self.pad_id);
        b.extend_from_slice(&self.created.to_le_bytes());
        b.push(grade_code(self.grade));
        b.extend_from_slice(&otp::DEFAULT_CHUNK_SIZE.to_le_bytes());
        b.extend_from_slice(&self.party);
        b.extend_from_slice(&self.peer);
        b.extend_from_slice(&self.pad_len.to_le_bytes());
        b.extend_from_slice(&self.device.to_le_bytes());
        b
    }

    fn decode(b: &[u8]) -> Result<DevMeta, TransferError> {
        let bad = |r: &str| TransferError::BadMeta { reason: r.into() };
        if b.len() != DEV_META_LEN || &b[..4] != DEV_MAGIC {
            return Err(bad("not a VMD1 device-copy metadata block"));
        }
        if u32::from_le_bytes(b[29..33].try_into().unwrap()) != otp::DEFAULT_CHUNK_SIZE {
            return Err(bad("unsupported chunk size"));
        }
        Ok(DevMeta {
            pad_id: b[4..20].try_into().unwrap(),
            created: u64::from_le_bytes(b[20..28].try_into().unwrap()),
            grade: grade_from_code(b[28]).ok_or_else(|| bad("unknown entropy grade"))?,
            party: b[33..66].to_vec(),
            peer: b[66..99].to_vec(),
            pad_len: u64::from_le_bytes(b[99..107].try_into().unwrap()),
            device: u32::from_le_bytes(b[107..111].try_into().unwrap()),
        })
    }
}

/// A device copy's sink: `pad_left` more pad bytes into the writer, then the snapshot.
struct DeviceSink {
    writer: otp::PadWriter,
    pad_left: u64,
    snapshot: Zeroizing<Vec<u8>>,
    snapshot_len: u64,
}

impl Write for DeviceSink {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let n = (self.pad_left.min(buf.len() as u64)) as usize;
        if n > 0 {
            self.writer
                .write_pad(&buf[..n])
                .map_err(std::io::Error::other)?;
            self.pad_left -= n as u64;
        }
        let rest = &buf[n..];
        if self.snapshot.len() as u64 + rest.len() as u64 > self.snapshot_len {
            return Err(std::io::Error::other(
                "more device snapshot bytes than declared",
            ));
        }
        self.snapshot.extend_from_slice(rest);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Exports linked device `device`'s copy of `pad` and runs `go` (the transfer) over it.
/// The export is marked durably first, once per device number: after any failure, revoke
/// the number (`revoke_device`) and assign a new one (`add_device`). With `existing`, the
/// transfer is re-paired (SPEC-v0 5.14) with bytes of that pad (it may be `pad` itself).
fn send_device_common(
    pad: &Arc<VernamPad>,
    existing: Option<&Arc<VernamPad>>,
    device: u32,
    my_identity: &[u8],
    peer_identity: &[u8],
    go: impl FnOnce(&mut dyn Read, u64, &[u8], Option<vt::RepairKey>) -> vt::Result<vt::Transferred>,
) -> Result<VerifyCode, TransferError> {
    pad.with_pad(|p| {
        if otp::role_from_identities(my_identity, peer_identity)? != p.role() {
            return Err(TransferError::IdentityMismatch);
        }
        let repair = match existing {
            None => None,
            Some(ep) if Arc::ptr_eq(ep, pad) => Some(take_repair(p, my_identity, peer_identity)?),
            Some(ep) => Some(ep.with_pad(|q| take_repair(q, my_identity, peer_identity))?),
        };
        let meta = DevMeta {
            pad_id: p.pad_id(),
            created: p.created(),
            grade: p.entropy_grade(),
            party: my_identity.to_vec(),
            peer: peer_identity.to_vec(),
            pad_len: p.total_len(),
            device,
        }
        .encode();
        let mut copy = p.copy_for_device(device)?;
        let len = copy.len();
        let t = go(&mut copy, len, &meta, repair)?;
        Ok(verify_code(&t))
    })
}

/// Primary: sends linked device `device`'s copy (from `pad.add_device`) to the new device
/// whose QR code was scanned. `my_identity` / `peer_identity` are this pad's two 33-byte
/// Signal ACI keys. Both screens then show the verify code; the new device confirms.
/// `existing_pad` (SPEC-v0 5.14): a pad of this account the new device already holds (often
/// `pad` itself); the new device must pass its copy as `PadSetup.existing_pad`.
#[allow(clippy::too_many_arguments)]
#[uniffi::export(default(existing_pad = None))]
pub fn send_device_qr(
    qr_text: String,
    pad: Arc<VernamPad>,
    device: u32,
    my_identity: Vec<u8>,
    peer_identity: Vec<u8>,
    options: TransferOptions,
    progress: Box<dyn TransferProgress>,
    existing_pad: Option<Arc<VernamPad>>,
) -> Result<VerifyCode, TransferError> {
    let qr = vt::QrPayload::parse(&qr_text)?;
    let mut conn = connect(qr.hints(), &options)?;
    send_device_common(
        &pad,
        existing_pad.as_ref(),
        device,
        &my_identity,
        &peer_identity,
        |r, len, meta, repair| {
            vt::send_with(
                &mut conn,
                vt::SenderAuth::Qr(&qr),
                r,
                len,
                meta,
                repair,
                &mut |d, t| progress.on_progress(d, t),
            )
        },
    )
}

/// Primary: sends linked device `device`'s copy with the 10-digit code the new device shows,
/// to one of its `hints` (`ip:port`). `existing_pad`: as for [`send_device_qr`].
#[allow(clippy::too_many_arguments)]
#[uniffi::export(default(existing_pad = None))]
pub fn send_device_code(
    code: String,
    hints: Vec<String>,
    pad: Arc<VernamPad>,
    device: u32,
    my_identity: Vec<u8>,
    peer_identity: Vec<u8>,
    options: TransferOptions,
    progress: Box<dyn TransferProgress>,
    existing_pad: Option<Arc<VernamPad>>,
) -> Result<VerifyCode, TransferError> {
    vt::normalize_code(&code)?;
    let mut conn = connect(&hints, &options)?;
    send_device_common(
        &pad,
        existing_pad.as_ref(),
        device,
        &my_identity,
        &peer_identity,
        |r, len, meta, repair| {
            vt::send_with(
                &mut conn,
                vt::SenderAuth::Code(&code),
                r,
                len,
                meta,
                repair,
                &mut |d, t| progress.on_progress(d, t),
            )
        },
    )
}

/// Primary: writes linked device `device`'s copy as a courier file (ciphertext only) for
/// the new device whose QR was scanned. **Not for app UI** (see [`write_courier`]).
#[uniffi::export]
pub fn write_device_courier(
    path: String,
    qr_text: String,
    pad: Arc<VernamPad>,
    device: u32,
    my_identity: Vec<u8>,
    peer_identity: Vec<u8>,
    progress: Box<dyn TransferProgress>,
) -> Result<VerifyCode, TransferError> {
    let qr = vt::QrPayload::parse(&qr_text)?;
    send_device_common(
        &pad,
        None,
        device,
        &my_identity,
        &peer_identity,
        |r, len, meta, _| {
            vt::write_atomically(Path::new(&path), |f| {
                vt::courier::write(f, &qr, r, len, meta, &mut |d, t| progress.on_progress(d, t))
            })
        },
    )
}

/// New linked device: reads a device-copy courier file for `pairing`. `setup` holds this
/// account's identity key and the peer's (the same pair the primary uses). **Not for app UI**
/// (see [`write_courier`]).
#[uniffi::export]
pub fn read_device_courier(
    path: String,
    pairing: Arc<ReceiverPairing>,
    setup: PadSetup,
    options: TransferOptions,
    vault: Arc<dyn KeyVault>,
    observer: Box<dyn TransferObserver>,
) -> Result<Arc<PendingPad>, TransferError> {
    let watch = Watch {
        header: &|p| observer.on_header(p),
        progress: &|d, t| observer.on_progress(d, t),
    };
    courier(path, pairing, setup, options, vault, watch, Purpose::Device)
}
