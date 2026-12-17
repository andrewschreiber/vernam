// SPDX-License-Identifier: AGPL-3.0-only
//! The two-way optical session (SPEC-v0 5.13).
//!
//! ```text
//! sender screen                         receiver screen (or local link)
//! PAIR   (clear, checksum)  ---------->
//!                           <---------  HELLO (y, tag: proves it saw PAIR)
//! META   (sealed)           ---------->
//!                           <---------  ACK   (sealed, meta ok)
//! DATA i (sealed, fresh pad bytes) --->
//! IDLE   (sealed, when the window is full)
//!                           <---------  ACK   (sealed: base, end, bitmap of received i)
//! END    (sealed: frame count, pad hash) ->
//!                           <---------  DONE  (sealed: the receiver's pad hash)
//! ```
//!
//! **Frame loss.** Data frames carry fresh random bytes and are never repeated. Each ACK
//! commits the receiver to an answer for every index in `[base, end)`: received or lost.
//! A frame that arrives after an ACK said "lost" is dropped, so every ACK the sender sees
//! agrees with every other one. The sender resolves indexes only from ACKs, in index order;
//! the pad on both sides is the first `target_frames` frames resolved as received, in index
//! order. Lost frames are discarded by both sides. ACKs hold indexes only, so they may travel
//! over a local radio link (Wi-Fi, Bluetooth); pad bytes never do.
//!
//! **Keys.** PAIR carries a 32-byte secret `S` and the sender's ephemeral X25519 key `e`;
//! HELLO carries the receiver's ephemeral key `y`. `okm = HKDF-SHA256(salt =
//! "vernam-optical-1", ikm = lp(S) || lp(X25519(e, y)), info = transcript)`, 96 bytes:
//! sender-to-receiver key, receiver-to-sender key, verify-code binding. Someone who never saw
//! the sender's screen lacks `S` and every pad byte. Someone who filmed both screens has `S`,
//! `e` and `y` (public keys only) and must break X25519.
//!
//! **Re-pairing** (SPEC-v0 5.14, [`Sender::with_repair`], [`Receiver::with_repair`]). When
//! both phones already hold a pad, META also carries a reference to 32 never-used bytes of it
//! and a key check. Every message after META is sealed under re-paired keys: the same HKDF with
//! `lp(pad_ikm)` appended and info = `SHA-256("vernam-optical-1/repair" || transcript || u16
//! len || reference)`. The receiver's first ACK under them proves it holds the bytes. END and
//! DONE carry `Poly1305(mac_key, pad hash || binding)` with a one-time MAC key slot of the
//! existing pad; both sides check it before `Complete`.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use hkdf::Hkdf;
use rand_core::{CryptoRng, RngCore};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use vernam_transfer::repair::{self as vrepair, RepairKey, RepairSecret, MAX_REFERENCE};
use vernam_transfer::VerifyCode;
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::Zeroizing;

use crate::layout::{Geometry, Layout};
use crate::render::{self, RgbImage, MARGIN_TILES};

/// Protocol version carried in every message.
pub const PROTOCOL_VERSION: u8 = 1;
/// Frames one ACK covers (a 64-byte bitmap). The sender never runs more than this many
/// frames ahead of its oldest unresolved frame.
pub const ACK_WINDOW: u64 = 512;
/// Largest metadata blob (it travels in one control frame).
pub const MAX_META: usize = 320;
/// The receiver leaves this many indexes below the newest data frame uncommitted, in case
/// a parallel decoder finishes them late.
const GRACE: u64 = 2;

const HDR: usize = 10; // kind, version, session id
const SEALED_HDR: usize = HDR + 8 + 2; // + seq, ciphertext length
const TAG: usize = 16;
const PAIR_LEN: usize = HDR + 2 + 1 + 8 + 4 + 32 + 32 + 8;
const HELLO_LEN: usize = HDR + 32 + TAG;
/// Bytes of a data frame message that are not pad: sealed header, watermark, tag.
pub(crate) const DATA_OVERHEAD: usize = SEALED_HDR + 8 + TAG;
const BITMAP: usize = (ACK_WINDOW / 8) as usize;
const DIR_S2R: u8 = 0;
const DIR_R2S: u8 = 1;

/// The first byte of every message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum FrameKind {
    Pair = b'P',
    Hello = b'H',
    Meta = b'M',
    Data = b'D',
    Idle = b'I',
    End = b'E',
    Ack = b'A',
    Done = b'F',
}

impl FrameKind {
    /// The kind of a decoded message, if it is one of this protocol's.
    pub fn of(message: &[u8]) -> Option<FrameKind> {
        if message.len() < HDR || message[1] != PROTOCOL_VERSION {
            return None;
        }
        Some(match message[0] {
            b'P' => FrameKind::Pair,
            b'H' => FrameKind::Hello,
            b'M' => FrameKind::Meta,
            b'D' => FrameKind::Data,
            b'I' => FrameKind::Idle,
            b'E' => FrameKind::End,
            b'A' => FrameKind::Ack,
            b'F' => FrameKind::Done,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Not a well-formed message of this protocol (or a bad checksum).
    Malformed,
    /// A valid message from another session (a stale screen): ignore it.
    OtherSession,
    /// A sealed message failed authentication.
    Auth,
    /// The X25519 exchange was not contributory.
    WeakKey,
    /// A bad argument (geometry, target, metadata size).
    Config(&'static str),
    /// A payload was missing, unexpected or of the wrong length.
    Payload(&'static str),
    /// The peer broke the protocol; the session failed.
    Protocol(&'static str),
    /// The two pads differ (hash mismatch); the session failed.
    Mismatch,
    /// Re-pairing with the existing pad failed (SPEC-v0 5.14): one side has none, the bytes
    /// differ or were used, or the one-time tag does not verify. The session failed.
    ExistingPad(String),
    /// The session already failed.
    Failed,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Malformed => write!(f, "not a message of this protocol"),
            Error::OtherSession => write!(f, "a message from another session"),
            Error::Auth => write!(f, "authentication failed"),
            Error::WeakKey => write!(f, "weak key exchange"),
            Error::Config(r) => write!(f, "bad configuration: {r}"),
            Error::Payload(r) => write!(f, "payload: {r}"),
            Error::Protocol(r) => write!(f, "protocol violation: {r}"),
            Error::Mismatch => write!(f, "the pads differ"),
            Error::ExistingPad(r) => write!(f, "re-pairing with the existing pad failed: {r}"),
            Error::Failed => write!(f, "the session failed"),
        }
    }
}

impl std::error::Error for Error {}

/// Where a session is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Sender shows PAIR, waits for HELLO. Receiver waits for PAIR.
    Pairing,
    /// Sender shows META, waits for an ACK. Receiver shows HELLO, waits for META.
    Meta,
    /// Data frames and ACKs.
    Streaming,
    /// The pad is complete on this side; sender shows END and waits for DONE; receiver
    /// waits for END.
    Ending,
    /// Both hashes matched. Compare the verify code on both screens before using the pad.
    Complete,
    Failed,
}

/// A snapshot for the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub phase: Phase,
    pub target_frames: u64,
    /// Pad bytes per data frame.
    pub payload_len: usize,
    /// Sender: data frames shown. Receiver: data frames decoded (distinct).
    pub frames_seen: u64,
    /// Frames in the pad so far.
    pub frames_confirmed: u64,
    /// Frames resolved as lost (skipped by both sides).
    pub frames_lost: u64,
    /// Set in `Complete` (and on the sender in `Ending`).
    pub verify: Option<VerifyCode>,
}

/// What the sender sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SenderConfig {
    /// Geometry of data frames (the receiver learns it from PAIR).
    pub data: Geometry,
    /// Pad length in frames; the pad is `target_frames * payload_len` bytes.
    pub target_frames: u64,
    /// Opaque metadata delivered (sealed) before any pad byte, at most [`MAX_META`] bytes.
    pub meta: Vec<u8>,
}

/// Pad bytes per data frame of `g`.
pub fn payload_len(g: Geometry) -> usize {
    Layout::new(g).message_len() - DATA_OVERHEAD
}

// ---- keys and sealing ----------------------------------------------------------------

struct Keys {
    s2r: XChaCha20Poly1305,
    r2s: XChaCha20Poly1305,
    binding: [u8; 32],
    /// `okm[96..128]`, sent in a re-paired META (SPEC-v0 5.14).
    check: [u8; 32],
    transcript: [u8; 32],
    ikm: Zeroizing<Vec<u8>>,
}

fn transcript(pair: &[u8], y_pub: &[u8; 32]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"vernam-optical-1/transcript");
    h.update(pair);
    h.update(y_pub);
    h.finalize().into()
}

fn push_lp(ikm: &mut Vec<u8>, part: &[u8]) {
    ikm.extend_from_slice(&(part.len() as u16).to_le_bytes());
    ikm.extend_from_slice(part);
}

fn derive(secret: &[u8; 32], dh: &[u8; 32], transcript: [u8; 32]) -> Keys {
    let mut ikm = Zeroizing::new(Vec::with_capacity(102));
    for part in [&secret[..], &dh[..]] {
        push_lp(&mut ikm, part);
    }
    expand(ikm, transcript)
}

/// `okm[0..32]` s2r key, `[32..64]` r2s key, `[64..96]` binding, `[96..128]` key check.
fn expand(ikm: Zeroizing<Vec<u8>>, transcript: [u8; 32]) -> Keys {
    let hk = Hkdf::<Sha256>::new(Some(b"vernam-optical-1"), &ikm[..]);
    let mut okm = Zeroizing::new([0u8; 128]);
    hk.expand(&transcript, &mut okm[..])
        .expect("128 bytes is a valid HKDF-SHA256 length");
    let mut binding = [0u8; 32];
    binding.copy_from_slice(&okm[64..96]);
    let mut check = [0u8; 32];
    check.copy_from_slice(&okm[96..]);
    Keys {
        s2r: XChaCha20Poly1305::new_from_slice(&okm[..32]).expect("32-byte key"),
        r2s: XChaCha20Poly1305::new_from_slice(&okm[32..64]).expect("32-byte key"),
        binding,
        check,
        transcript,
        ikm,
    }
}

/// Nonce = direction || kind || seq (u64 LE) || zero fill. Each (direction, kind, seq)
/// seals one plaintext only; a repeat of the same message reuses the same nonce with the
/// same plaintext, which reveals nothing.
fn nonce(dir: u8, kind: FrameKind, seq: u64) -> XNonce {
    let mut n = [0u8; 24];
    n[0] = dir;
    n[1] = kind as u8;
    n[2..10].copy_from_slice(&seq.to_le_bytes());
    n.into()
}

fn header(kind: FrameKind, session: &[u8; 8]) -> Vec<u8> {
    let mut h = Vec::with_capacity(SEALED_HDR);
    h.push(kind as u8);
    h.push(PROTOCOL_VERSION);
    h.extend_from_slice(session);
    h
}

impl Keys {
    /// The re-paired keys (SPEC-v0 5.14): `lp(pad_ikm)` joins the HKDF input, and the info is
    /// bound to the transcript and the reference.
    fn repaired(&self, pad_ikm: &[u8; 32], reference: &[u8]) -> Keys {
        let mut ikm = Zeroizing::new(Vec::with_capacity(self.ikm.len() + 34));
        ikm.extend_from_slice(&self.ikm);
        push_lp(&mut ikm, pad_ikm);
        let t = Sha256::new_with_prefix(b"vernam-optical-1/repair")
            .chain_update(self.transcript)
            .chain_update((reference.len() as u16).to_le_bytes())
            .chain_update(reference)
            .finalize();
        expand(ikm, t.into())
    }

    fn aad(&self, head: &[u8]) -> Vec<u8> {
        let mut a = self.transcript.to_vec();
        a.extend_from_slice(head);
        a
    }

    /// `kind | version | session | seq | ct_len | XChaCha20-Poly1305(plaintext)`.
    fn seal(&self, dir: u8, kind: FrameKind, session: &[u8; 8], seq: u64, plain: &[u8]) -> Vec<u8> {
        let mut msg = header(kind, session);
        msg.extend_from_slice(&seq.to_le_bytes());
        msg.extend_from_slice(&((plain.len() + TAG) as u16).to_le_bytes());
        let aead = if dir == DIR_S2R { &self.s2r } else { &self.r2s };
        let ct = aead
            .encrypt(
                &nonce(dir, kind, seq),
                Payload {
                    msg: plain,
                    aad: &self.aad(&msg),
                },
            )
            .expect("XChaCha20-Poly1305 encryption cannot fail");
        msg.extend_from_slice(&ct);
        msg
    }

    /// Opens a sealed message of the given direction: `(kind, seq, plaintext)`.
    fn open(
        &self,
        dir: u8,
        session: &[u8; 8],
        msg: &[u8],
    ) -> Result<(FrameKind, u64, Zeroizing<Vec<u8>>), Error> {
        let kind = FrameKind::of(msg).ok_or(Error::Malformed)?;
        if msg.len() < SEALED_HDR {
            return Err(Error::Malformed);
        }
        if msg[2..10] != session[..] {
            return Err(Error::OtherSession);
        }
        let seq = u64::from_le_bytes(msg[10..18].try_into().expect("8 bytes"));
        let len = usize::from(u16::from_le_bytes([msg[18], msg[19]]));
        if len < TAG || msg.len() < SEALED_HDR + len {
            return Err(Error::Malformed);
        }
        let aead = if dir == DIR_S2R { &self.s2r } else { &self.r2s };
        let plain = aead
            .decrypt(
                &nonce(dir, kind, seq),
                Payload {
                    msg: &msg[SEALED_HDR..SEALED_HDR + len],
                    aad: &self.aad(&msg[..SEALED_HDR]),
                },
            )
            .map_err(|_| Error::Auth)?;
        Ok((kind, seq, Zeroizing::new(plain)))
    }
}

fn verify_code(hash: &[u8; 32], keys: &Keys) -> VerifyCode {
    vernam_transfer::verify_code(hash, &keys.binding)
}

/// The META plaintext: `meta_len u16 || meta [|| ref_len u16 || reference || check [32]]`.
fn meta_plain(meta: &[u8], repair: Option<(&[u8], &[u8; 32])>) -> Vec<u8> {
    let mut plain = (meta.len() as u16).to_le_bytes().to_vec();
    plain.extend_from_slice(meta);
    if let Some((reference, check)) = repair {
        plain.extend_from_slice(&(reference.len() as u16).to_le_bytes());
        plain.extend_from_slice(reference);
        plain.extend_from_slice(check);
    }
    plain
}

/// The largest sealed plaintext of a control frame.
fn control_capacity() -> usize {
    Layout::new(Geometry::CONTROL).message_len() - SEALED_HDR - TAG
}

/// What a META plaintext carried: `(meta, re-pairing (reference, check))`.
type ParsedMeta<'a> = (&'a [u8], Option<(&'a [u8], [u8; 32])>);

fn parse_meta(p: &[u8]) -> Result<ParsedMeta<'_>, Error> {
    if p.len() < 2 {
        return Err(Error::Malformed);
    }
    let end = 2 + usize::from(u16::from_le_bytes([p[0], p[1]]));
    if p.len() < end {
        return Err(Error::Malformed);
    }
    if p.len() == end {
        return Ok((&p[2..end], None));
    }
    if p.len() < end + 2 {
        return Err(Error::Malformed);
    }
    let rlen = usize::from(u16::from_le_bytes([p[end], p[end + 1]]));
    if rlen == 0 || rlen > MAX_REFERENCE || p.len() != end + 2 + rlen + 32 {
        return Err(Error::Malformed);
    }
    let reference = &p[end + 2..end + 2 + rlen];
    let check: [u8; 32] = p[end + 2 + rlen..].try_into().expect("32 bytes");
    Ok((&p[2..end], Some((reference, check))))
}

fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().expect("8 bytes"))
}

fn pair_checksum(body: &[u8]) -> [u8; 8] {
    let d = Sha256::new_with_prefix(b"vernam-optical-1/pair")
        .chain_update(body)
        .finalize();
    d[..8].try_into().expect("8 bytes")
}

/// Draws `message` with tiles as large as fit in a `side_px` square.
fn draw(layout: &Layout, message: &[u8], side_px: u32) -> RgbImage {
    let tiles = u32::from(layout.geometry.grid) + 2 * u32::from(MARGIN_TILES);
    render::render(
        layout,
        &layout.encode_symbols(message),
        (side_px / tiles).max(2),
    )
}

// ---- sender --------------------------------------------------------------------------

/// The sending side. Call [`next_message`](Self::next_message) (or
/// [`next_frame`](Self::next_frame)) once per display slot and feed every control message
/// from the receiver (decoded from the camera or read from the local link) to
/// [`on_message`](Self::on_message). Drain confirmed pad frames with
/// [`take_confirmed`](Self::take_confirmed).
pub struct Sender {
    cfg: SenderConfig,
    data: Layout,
    control: Layout,
    payload_len: usize,
    session: [u8; 8],
    secret: Zeroizing<[u8; 32]>,
    eph: StaticSecret,
    pair: Vec<u8>,
    keys: Option<Keys>,
    /// Re-paired: the keys META is sealed under (`keys` then holds the re-paired ones).
    meta_keys: Option<Keys>,
    repair: Option<RepairKey>,
    phase: Phase,
    next_index: u64,
    /// Data frames shown and not yet resolved, in index order (`watermark` is the first).
    pending: VecDeque<(u64, Zeroizing<Vec<u8>>)>,
    confirmed: u64,
    lost: u64,
    out: VecDeque<Zeroizing<Vec<u8>>>,
    hasher: Sha256,
    pad_hash: Option<[u8; 32]>,
    verify: Option<VerifyCode>,
}

impl Sender {
    pub fn new<R: RngCore + CryptoRng>(cfg: SenderConfig, rng: &mut R) -> Result<Sender, Error> {
        if !cfg.data.is_valid() || cfg.data.grid < 64 {
            return Err(Error::Config("data geometry"));
        }
        if cfg.target_frames == 0 || cfg.target_frames > u64::from(u32::MAX) {
            return Err(Error::Config("target_frames must be 1..=2^32-1"));
        }
        if cfg.meta.len() > MAX_META {
            return Err(Error::Config("metadata too long"));
        }
        let data = Layout::new(cfg.data);
        let payload_len = data.message_len() - DATA_OVERHEAD;
        let mut session = [0u8; 8];
        rng.fill_bytes(&mut session);
        let mut secret = Zeroizing::new([0u8; 32]);
        rng.fill_bytes(&mut secret[..]);
        let eph = StaticSecret::random_from_rng(&mut *rng);
        let mut pair = header(FrameKind::Pair, &session);
        pair.extend_from_slice(&cfg.data.grid.to_le_bytes());
        pair.push(cfg.data.parity);
        pair.extend_from_slice(&cfg.target_frames.to_le_bytes());
        pair.extend_from_slice(&(payload_len as u32).to_le_bytes());
        pair.extend_from_slice(&secret[..]);
        pair.extend_from_slice(PublicKey::from(&eph).as_bytes());
        let sum = pair_checksum(&pair);
        pair.extend_from_slice(&sum);
        debug_assert_eq!(pair.len(), PAIR_LEN);
        Ok(Sender {
            cfg,
            data,
            control: Layout::new(Geometry::CONTROL),
            payload_len,
            session,
            secret,
            eph,
            pair,
            keys: None,
            meta_keys: None,
            repair: None,
            phase: Phase::Pairing,
            next_index: 0,
            pending: VecDeque::new(),
            confirmed: 0,
            lost: 0,
            out: VecDeque::new(),
            hasher: Sha256::new(),
            pad_hash: None,
            verify: None,
        })
    }

    /// A sender that re-pairs with an existing pad (SPEC-v0 5.14): `repair` holds 32
    /// never-used bytes of it (already burned by the caller), a one-time MAC key and their
    /// reference. The metadata must leave room for the reference in the META frame.
    pub fn with_repair<R: RngCore + CryptoRng>(
        cfg: SenderConfig,
        repair: RepairKey,
        rng: &mut R,
    ) -> Result<Sender, Error> {
        if repair.reference.is_empty() || repair.reference.len() > MAX_REFERENCE {
            return Err(Error::Config("the re-pairing reference must be 1-64 bytes"));
        }
        if meta_plain(&cfg.meta, Some((&repair.reference, &[0; 32]))).len() > control_capacity() {
            return Err(Error::Config(
                "metadata too long for a re-paired META frame",
            ));
        }
        let mut s = Sender::new(cfg, rng)?;
        s.repair = Some(repair);
        Ok(s)
    }

    /// Pad bytes per data frame.
    pub fn payload_len(&self) -> usize {
        self.payload_len
    }

    /// The oldest data frame index not yet resolved by an ACK.
    fn watermark(&self) -> u64 {
        self.pending.front().map_or(self.next_index, |p| p.0)
    }

    /// `true` when the next message is a data frame and needs `payload_len` fresh random
    /// bytes. The sender keeps a few frames beyond the target in flight to cover losses.
    pub fn needs_payload(&self) -> bool {
        let slack = 8u64;
        self.phase == Phase::Streaming
            && self.confirmed + (self.pending.len() as u64) < self.cfg.target_frames + slack
            && self.next_index < self.watermark() + ACK_WINDOW
    }

    /// The next message to show and its geometry. `payload` must be `Some` (of
    /// `payload_len` fresh random bytes) exactly when [`needs_payload`](Self::needs_payload).
    pub fn next_message(&mut self, payload: Option<&[u8]>) -> Result<(Geometry, Vec<u8>), Error> {
        if payload.is_some() != self.needs_payload() {
            return Err(Error::Payload(if payload.is_some() {
                "not needed now"
            } else {
                "needed now"
            }));
        }
        let ctl = Geometry::CONTROL;
        let keys = match (&self.keys, self.phase) {
            (_, Phase::Failed) => return Err(Error::Failed),
            (_, Phase::Pairing) | (None, _) => return Ok((ctl, self.pair.clone())),
            (Some(k), _) => k,
        };
        Ok(match self.phase {
            Phase::Meta => {
                let repair = self
                    .repair
                    .as_ref()
                    .map(|r| (&r.reference[..], &keys.check));
                let plain = meta_plain(&self.cfg.meta, repair);
                let mk = self.meta_keys.as_ref().unwrap_or(keys);
                (
                    ctl,
                    mk.seal(DIR_S2R, FrameKind::Meta, &self.session, 0, &plain),
                )
            }
            Phase::Streaming => match payload {
                Some(p) => {
                    if p.len() != self.payload_len {
                        return Err(Error::Payload("wrong length"));
                    }
                    let index = self.next_index;
                    let mut plain = Zeroizing::new(self.watermark().to_le_bytes().to_vec());
                    plain.extend_from_slice(p);
                    let msg = keys.seal(DIR_S2R, FrameKind::Data, &self.session, index, &plain);
                    self.pending.push_back((index, Zeroizing::new(p.to_vec())));
                    self.next_index += 1;
                    (self.cfg.data, msg)
                }
                None => {
                    // Seq = watermark: each distinct IDLE plaintext gets its own nonce.
                    let wm = self.watermark();
                    let mut plain = wm.to_le_bytes().to_vec();
                    plain.extend_from_slice(&self.next_index.to_le_bytes());
                    (
                        ctl,
                        keys.seal(DIR_S2R, FrameKind::Idle, &self.session, wm, &plain),
                    )
                }
            },
            _ => {
                let hash = self.pad_hash.unwrap_or_default();
                let mut plain = self.next_index.to_le_bytes().to_vec();
                plain.extend_from_slice(&self.cfg.target_frames.to_le_bytes());
                plain.extend_from_slice(&hash);
                if let Some(r) = &self.repair {
                    plain.extend_from_slice(&vrepair::tag(&r.secret.mac_key, &hash, &keys.binding));
                }
                (
                    ctl,
                    keys.seal(DIR_S2R, FrameKind::End, &self.session, 0, &plain),
                )
            }
        })
    }

    /// [`next_message`](Self::next_message) drawn as an image at most `side_px` square.
    pub fn next_frame(&mut self, payload: Option<&[u8]>, side_px: u32) -> Result<RgbImage, Error> {
        let (g, msg) = self.next_message(payload)?;
        let layout = if g == self.cfg.data {
            &self.data
        } else {
            &self.control
        };
        Ok(draw(layout, &msg, side_px))
    }

    /// A message from the receiver (HELLO, ACK, DONE). `Err(OtherSession)` and
    /// `Err(Malformed)` mean "ignore it"; `Mismatch` and `Protocol` fail the session.
    pub fn on_message(&mut self, msg: &[u8]) -> Result<(), Error> {
        if self.phase == Phase::Failed {
            return Err(Error::Failed);
        }
        let kind = FrameKind::of(msg).ok_or(Error::Malformed)?;
        if msg[2..HDR] != self.session[..] {
            return Err(Error::OtherSession);
        }
        match kind {
            FrameKind::Hello => self.on_hello(msg),
            FrameKind::Ack | FrameKind::Done => {
                let keys = self
                    .keys
                    .as_ref()
                    .ok_or(Error::Protocol("sealed message before HELLO"))?;
                let (kind, _, plain) = keys.open(DIR_R2S, &self.session, msg)?;
                if kind == FrameKind::Ack {
                    self.on_ack(&plain)
                } else {
                    self.on_done(&plain)
                }
            }
            _ => Err(Error::Malformed),
        }
    }

    fn on_hello(&mut self, msg: &[u8]) -> Result<(), Error> {
        if self.phase != Phase::Pairing {
            return Ok(()); // a repeat
        }
        if msg.len() < HELLO_LEN {
            return Err(Error::Malformed);
        }
        let y: [u8; 32] = msg[HDR..HDR + 32].try_into().expect("32 bytes");
        let dh = self.eph.diffie_hellman(&PublicKey::from(y));
        if !dh.was_contributory() {
            return Err(Error::WeakKey);
        }
        let keys = derive(&self.secret, dh.as_bytes(), transcript(&self.pair, &y));
        keys.r2s
            .decrypt(
                &nonce(DIR_R2S, FrameKind::Hello, 0),
                Payload {
                    msg: &msg[HDR + 32..HELLO_LEN],
                    aad: &keys.aad(&msg[..HDR + 32]),
                },
            )
            .map_err(|_| Error::Auth)?;
        match &self.repair {
            Some(r) => {
                self.keys = Some(keys.repaired(&r.secret.ikm, &r.reference));
                self.meta_keys = Some(keys);
            }
            None => self.keys = Some(keys),
        }
        self.phase = Phase::Meta;
        Ok(())
    }

    fn on_ack(&mut self, p: &[u8]) -> Result<(), Error> {
        if p.len() != 1 + 8 + 8 + BITMAP {
            return Err(Error::Malformed);
        }
        let meta_ok = p[0] & 1 == 1;
        let (base, end) = (u64_at(p, 1), u64_at(p, 9));
        let bitmap = &p[17..];
        if self.phase == Phase::Meta {
            if !meta_ok {
                return Ok(());
            }
            self.phase = Phase::Streaming;
        }
        if self.phase != Phase::Streaming {
            return Ok(());
        }
        if end < base || end - base > ACK_WINDOW || end > self.next_index {
            return self.fail(Error::Protocol("ACK range"));
        }
        if base > self.watermark() {
            return self.fail(Error::Protocol("ACK skips unresolved frames"));
        }
        while let Some((index, _)) = self.pending.front() {
            let index = *index;
            if index >= end {
                break;
            }
            let (_, payload) = self.pending.pop_front().expect("front exists");
            let bit = (index - base) as usize;
            if bitmap[bit / 8] >> (bit % 8) & 1 == 1 {
                self.confirm(payload);
            } else {
                self.lost += 1;
            }
        }
        if self.confirmed == self.cfg.target_frames {
            self.pending.clear(); // surplus frames: dropped by both sides
            let hash: [u8; 32] = std::mem::take(&mut self.hasher).finalize().into();
            self.pad_hash = Some(hash);
            self.verify = self.keys.as_ref().map(|k| verify_code(&hash, k));
            self.phase = Phase::Ending;
        }
        Ok(())
    }

    fn confirm(&mut self, payload: Zeroizing<Vec<u8>>) {
        if self.confirmed < self.cfg.target_frames {
            self.hasher.update(&payload[..]);
            self.out.push_back(payload);
            self.confirmed += 1;
        }
    }

    fn on_done(&mut self, p: &[u8]) -> Result<(), Error> {
        let tagged = self.repair.is_some();
        if p.len() != if tagged { 48 } else { 32 } {
            return Err(Error::Malformed);
        }
        match (self.phase, self.pad_hash) {
            (Phase::Ending, Some(h)) if bool::from(h.ct_eq(&p[..32])) => {
                let tag_ok = match (&self.repair, &self.keys) {
                    (Some(r), Some(k)) => {
                        vrepair::tag_ok(&r.secret.mac_key, &h, &k.binding, &p[32..])
                    }
                    _ => true,
                };
                if !tag_ok {
                    return self.fail(Error::ExistingPad(
                        "the receiver's tag does not verify".into(),
                    ));
                }
                self.phase = Phase::Complete;
                Ok(())
            }
            (Phase::Ending, Some(_)) => self.fail(Error::Mismatch),
            (Phase::Complete, _) => Ok(()),
            _ => self.fail(Error::Protocol("DONE before the pad is complete")),
        }
    }

    fn fail(&mut self, e: Error) -> Result<(), Error> {
        self.phase = Phase::Failed;
        self.pending.clear();
        self.out.clear();
        Err(e)
    }

    /// Confirmed pad frames since the last call, in pad order. Write them to the pad as they
    /// come; discard the whole pad unless the session ends `Complete` and the verify codes
    /// match.
    pub fn take_confirmed(&mut self) -> Vec<Zeroizing<Vec<u8>>> {
        self.out.drain(..).collect()
    }

    pub fn status(&self) -> Status {
        Status {
            phase: self.phase,
            target_frames: self.cfg.target_frames,
            payload_len: self.payload_len,
            frames_seen: self.next_index,
            frames_confirmed: self.confirmed,
            frames_lost: self.lost,
            verify: self.verify.clone(),
        }
    }

    /// `SHA-256` of the pad, once complete on this side.
    pub fn pad_hash(&self) -> Option<[u8; 32]> {
        self.pad_hash
    }

    pub fn meta(&self) -> &[u8] {
        &self.cfg.meta
    }

    /// The geometries the sender's camera must decode (the receiver's control frames).
    pub fn expects(&self) -> Vec<Geometry> {
        vec![Geometry::CONTROL]
    }
}

// ---- receiver ------------------------------------------------------------------------

/// What PAIR told the receiver.
struct Paired {
    session: [u8; 8],
    data: Geometry,
    target: u64,
    payload_len: usize,
    keys: Keys,
    hello: Vec<u8>,
}

/// The receiving side. Feed every decoded frame to [`on_message`](Self::on_message); show
/// (or send over the local link) [`control_message`](Self::control_message) once per display
/// slot. Each call to `control_message` commits the ACK it returns.
/// The receiver's existing-pad lookup (SPEC-v0 5.14): `(meta, reference) -> bytes`, run
/// once when META arrives; it checks the metadata and burns the bytes before it returns.
pub type Resolver = Box<dyn FnOnce(&[u8], &[u8]) -> Result<RepairSecret, String> + Send>;

pub struct Receiver {
    y: StaticSecret,
    paired: Option<Paired>,
    resolver: Option<Resolver>,
    /// Re-paired: the one-time MAC key for the END / DONE tag.
    mac_key: Option<Zeroizing<[u8; 32]>>,
    phase: Phase,
    meta: Option<Vec<u8>>,
    /// The newest watermark the sender reported: every index below it is resolved there.
    sender_watermark: u64,
    /// Indexes below this may be committed by the next ACK.
    commit_limit: u64,
    /// Every index below this has a committed answer.
    committed: u64,
    /// Received, not yet committed.
    held: BTreeMap<u64, Zeroizing<Vec<u8>>>,
    /// Committed as received, at or above `sender_watermark` (for the ACK bitmap).
    received: BTreeSet<u64>,
    seen: u64,
    lost: u64,
    ack_seq: u64,
    pad_frames: u64,
    out: VecDeque<Zeroizing<Vec<u8>>>,
    hasher: Sha256,
    pad_hash: Option<[u8; 32]>,
    verify: Option<VerifyCode>,
}

impl Receiver {
    pub fn new<R: RngCore + CryptoRng>(rng: &mut R) -> Receiver {
        Receiver {
            y: StaticSecret::random_from_rng(rng),
            paired: None,
            resolver: None,
            mac_key: None,
            phase: Phase::Pairing,
            meta: None,
            sender_watermark: 0,
            commit_limit: 0,
            committed: 0,
            held: BTreeMap::new(),
            received: BTreeSet::new(),
            seen: 0,
            lost: 0,
            ack_seq: 0,
            pad_frames: 0,
            out: VecDeque::new(),
            hasher: Sha256::new(),
            pad_hash: None,
            verify: None,
        }
    }

    /// A receiver that holds an existing pad with the sender (SPEC-v0 5.14). The sender must
    /// re-pair: a META without a reference fails the session, as does a wrong key check or a
    /// bad tag on END.
    pub fn with_repair<R: RngCore + CryptoRng>(rng: &mut R, resolver: Resolver) -> Receiver {
        let mut r = Receiver::new(rng);
        r.resolver = Some(resolver);
        r
    }

    /// The geometries to decode camera frames with: control frames, and data frames once
    /// paired.
    pub fn expects(&self) -> Vec<Geometry> {
        match &self.paired {
            Some(p) => vec![p.data, Geometry::CONTROL],
            None => vec![Geometry::CONTROL],
        }
    }

    /// A decoded frame message from the sender. `Err(OtherSession)`, `Err(Malformed)` and
    /// `Err(Auth)` mean "ignore it"; `Mismatch` and `Protocol` fail the session.
    pub fn on_message(&mut self, msg: &[u8]) -> Result<(), Error> {
        if self.phase == Phase::Failed {
            return Err(Error::Failed);
        }
        let kind = FrameKind::of(msg).ok_or(Error::Malformed)?;
        let Some(p) = &self.paired else {
            return if kind == FrameKind::Pair {
                self.on_pair(msg)
            } else {
                Err(Error::OtherSession)
            };
        };
        if msg[2..HDR] != p.session[..] {
            return Err(Error::OtherSession);
        }
        if kind == FrameKind::Pair {
            return Ok(()); // a repeat
        }
        let (kind, seq, plain) = p.keys.open(DIR_S2R, &p.session, msg)?;
        match kind {
            FrameKind::Meta => self.on_meta(&plain),
            FrameKind::Data => self.on_data(seq, plain),
            FrameKind::Idle => self.on_idle(&plain),
            FrameKind::End => self.on_end(&plain),
            _ => Err(Error::Malformed),
        }
    }

    fn on_pair(&mut self, msg: &[u8]) -> Result<(), Error> {
        if msg.len() < PAIR_LEN
            || pair_checksum(&msg[..PAIR_LEN - 8])[..] != msg[PAIR_LEN - 8..PAIR_LEN]
        {
            return Err(Error::Malformed);
        }
        let pair = &msg[..PAIR_LEN];
        let session: [u8; 8] = pair[2..10].try_into().expect("8 bytes");
        let data = Geometry {
            grid: u16::from_le_bytes([pair[10], pair[11]]),
            parity: pair[12],
        };
        let target = u64_at(pair, 13);
        let payload_len = u32::from_le_bytes(pair[21..25].try_into().expect("4 bytes")) as usize;
        if !data.is_valid() || data.grid < 64 || target == 0 || target > u64::from(u32::MAX) {
            return Err(Error::Protocol("PAIR parameters"));
        }
        if payload_len != Layout::new(data).message_len() - DATA_OVERHEAD {
            return Err(Error::Protocol("PAIR payload length"));
        }
        let secret: [u8; 32] = pair[25..57].try_into().expect("32 bytes");
        let secret = Zeroizing::new(secret);
        let e: [u8; 32] = pair[57..89].try_into().expect("32 bytes");
        let dh = self.y.diffie_hellman(&PublicKey::from(e));
        if !dh.was_contributory() {
            return Err(Error::WeakKey);
        }
        let y_pub = PublicKey::from(&self.y).to_bytes();
        let keys = derive(&secret, dh.as_bytes(), transcript(pair, &y_pub));
        let mut hello = header(FrameKind::Hello, &session);
        hello.extend_from_slice(&y_pub);
        let tag = keys
            .r2s
            .encrypt(
                &nonce(DIR_R2S, FrameKind::Hello, 0),
                Payload {
                    msg: &[],
                    aad: &keys.aad(&hello),
                },
            )
            .expect("XChaCha20-Poly1305 encryption cannot fail");
        hello.extend_from_slice(&tag);
        self.paired = Some(Paired {
            session,
            data,
            target,
            payload_len,
            keys,
            hello,
        });
        self.phase = Phase::Meta;
        Ok(())
    }

    fn on_meta(&mut self, p: &[u8]) -> Result<(), Error> {
        let (meta, repair) = parse_meta(p)?;
        if self.phase != Phase::Meta {
            return Ok(());
        }
        match (repair, self.resolver.take()) {
            (None, None) => {}
            (Some(_), None) => {
                return self.fail(Error::ExistingPad(
                    "the sender keys this transfer with an existing pad this device was not given"
                        .into(),
                ))
            }
            (None, Some(_)) => {
                return self.fail(Error::ExistingPad(
                    "the sender did not key this transfer with the existing pad".into(),
                ))
            }
            (Some((reference, check)), Some(resolve)) => {
                let secret = match resolve(meta, reference) {
                    Ok(s) => s,
                    Err(e) => return self.fail(Error::ExistingPad(e)),
                };
                let Some(paired) = self.paired.as_mut() else {
                    return Err(Error::Malformed);
                };
                let keys = paired.keys.repaired(&secret.ikm, reference);
                if !bool::from(keys.check.ct_eq(&check)) {
                    return self.fail(Error::ExistingPad(
                        "the existing pad's bytes differ on the two devices".into(),
                    ));
                }
                paired.keys = keys;
                self.mac_key = Some(secret.mac_key);
            }
        }
        self.meta = Some(meta.to_vec());
        self.phase = Phase::Streaming;
        Ok(())
    }

    fn note_watermark(&mut self, wm: u64) -> Result<(), Error> {
        if wm > self.committed {
            return self.fail(Error::Protocol("watermark beyond the committed frames"));
        }
        if wm > self.sender_watermark {
            self.sender_watermark = wm;
            self.received = self.received.split_off(&wm);
        }
        Ok(())
    }

    fn on_data(&mut self, index: u64, plain: Zeroizing<Vec<u8>>) -> Result<(), Error> {
        let Some(p) = &self.paired else {
            return Err(Error::Malformed);
        };
        if plain.len() != 8 + p.payload_len {
            return Err(Error::Malformed);
        }
        if !matches!(self.phase, Phase::Streaming | Phase::Ending) {
            return Ok(());
        }
        self.note_watermark(u64_at(&plain, 0))?;
        if index < self.committed
            || self.held.contains_key(&index)
            || index >= self.sender_watermark + ACK_WINDOW
        {
            return Ok(()); // a repeat, a frame already declared lost, or out of the window
        }
        self.held.insert(index, Zeroizing::new(plain[8..].to_vec()));
        self.seen += 1;
        self.commit_limit = self.commit_limit.max((index + 1).saturating_sub(GRACE));
        Ok(())
    }

    fn on_idle(&mut self, p: &[u8]) -> Result<(), Error> {
        if p.len() != 16 {
            return Err(Error::Malformed);
        }
        if !matches!(self.phase, Phase::Streaming | Phase::Ending) {
            return Ok(());
        }
        self.note_watermark(u64_at(p, 0))?;
        // Every frame below `sent` was shown before this IDLE.
        self.commit_limit = self.commit_limit.max(u64_at(p, 8));
        Ok(())
    }

    fn on_end(&mut self, p: &[u8]) -> Result<(), Error> {
        if p.len() != if self.mac_key.is_some() { 64 } else { 48 } {
            return Err(Error::Malformed);
        }
        if self.phase == Phase::Complete {
            return Ok(());
        }
        let target = self.paired.as_ref().map_or(0, |p| p.target);
        if u64_at(p, 8) != target {
            return self.fail(Error::Protocol("END frame count"));
        }
        match self.pad_hash {
            None => self.fail(Error::Protocol("END before the pad is complete here")),
            Some(h) if bool::from(h.ct_eq(&p[16..48])) => {
                let tag_ok = match (&self.mac_key, &self.paired) {
                    (Some(key), Some(paired)) => {
                        vrepair::tag_ok(key, &h, &paired.keys.binding, &p[48..])
                    }
                    _ => true,
                };
                if !tag_ok {
                    return self.fail(Error::ExistingPad(
                        "the new pad's tag does not verify".into(),
                    ));
                }
                self.phase = Phase::Complete;
                Ok(())
            }
            Some(_) => self.fail(Error::Mismatch),
        }
    }

    /// Commits answers for every index below the commit limit (within the window).
    fn commit(&mut self) {
        let end = (self.sender_watermark + ACK_WINDOW)
            .min(self.commit_limit)
            .max(self.committed);
        for index in self.committed..end {
            match self.held.remove(&index) {
                Some(payload) => {
                    self.received.insert(index);
                    self.append(payload);
                }
                None => self.lost += 1,
            }
        }
        self.committed = end;
    }

    fn append(&mut self, payload: Zeroizing<Vec<u8>>) {
        let Some(p) = &self.paired else { return };
        if self.pad_frames >= p.target {
            return; // surplus beyond the target: dropped by both sides
        }
        self.hasher.update(&payload[..]);
        self.out.push_back(payload);
        self.pad_frames += 1;
        if self.pad_frames == p.target {
            let hash: [u8; 32] = std::mem::take(&mut self.hasher).finalize().into();
            self.pad_hash = Some(hash);
            self.verify = Some(verify_code(&hash, &p.keys));
            if self.phase == Phase::Streaming {
                self.phase = Phase::Ending;
            }
        }
    }

    /// The control message to show now (HELLO, ACK or DONE), or `None` before PAIR and after
    /// a failure. An ACK commits the receiver to its answers: call this only for a message
    /// that will be shown or sent.
    pub fn control_message(&mut self) -> Option<Vec<u8>> {
        match self.phase {
            Phase::Pairing | Phase::Failed => None,
            Phase::Meta => self.paired.as_ref().map(|p| p.hello.clone()),
            Phase::Streaming | Phase::Ending => {
                self.commit();
                let p = self.paired.as_ref()?;
                let base = self.sender_watermark;
                let mut plain = vec![u8::from(self.meta.is_some())];
                plain.extend_from_slice(&base.to_le_bytes());
                plain.extend_from_slice(&self.committed.to_le_bytes());
                let mut bitmap = [0u8; BITMAP];
                for &i in self.received.range(base..self.committed) {
                    let bit = (i - base) as usize;
                    bitmap[bit / 8] |= 1 << (bit % 8);
                }
                plain.extend_from_slice(&bitmap);
                let seq = self.ack_seq;
                self.ack_seq += 1;
                Some(
                    p.keys
                        .seal(DIR_R2S, FrameKind::Ack, &p.session, seq, &plain),
                )
            }
            Phase::Complete => {
                let p = self.paired.as_ref()?;
                let hash = self.pad_hash?;
                let mut plain = hash.to_vec();
                if let Some(key) = &self.mac_key {
                    plain.extend_from_slice(&vrepair::tag(key, &hash, &p.keys.binding));
                }
                Some(p.keys.seal(DIR_R2S, FrameKind::Done, &p.session, 0, &plain))
            }
        }
    }

    /// [`control_message`](Self::control_message) drawn as an image at most `side_px` square.
    pub fn control_frame(&mut self, side_px: u32) -> Option<RgbImage> {
        let msg = self.control_message()?;
        Some(draw(&Layout::new(Geometry::CONTROL), &msg, side_px))
    }

    fn fail(&mut self, e: Error) -> Result<(), Error> {
        self.phase = Phase::Failed;
        self.held.clear();
        self.out.clear();
        Err(e)
    }

    /// Pad frames since the last call, in pad order. Write them to the pad as they come;
    /// discard the whole pad unless the session ends `Complete` and the verify codes match.
    pub fn take_confirmed(&mut self) -> Vec<Zeroizing<Vec<u8>>> {
        self.out.drain(..).collect()
    }

    /// The sender's metadata, once META arrived (before any pad byte).
    pub fn meta(&self) -> Option<&[u8]> {
        self.meta.as_deref()
    }

    pub fn status(&self) -> Status {
        let (target, payload_len) = self
            .paired
            .as_ref()
            .map_or((0, 0), |p| (p.target, p.payload_len));
        Status {
            phase: self.phase,
            target_frames: target,
            payload_len,
            frames_seen: self.seen,
            frames_confirmed: self.pad_frames,
            frames_lost: self.lost,
            verify: if self.phase == Phase::Complete {
                self.verify.clone()
            } else {
                None
            },
        }
    }

    pub fn pad_hash(&self) -> Option<[u8; 32]> {
        self.pad_hash
    }
}
