// SPDX-License-Identifier: AGPL-3.0-only
//! Interactive session over any `Read + Write` pipe (TCP in practice).
//!
//! ```text
//! code mode:       S->R "VXFP" | 2 | spake_msg_A [33]
//!                  R->S "VXFP" | 2 | spake_msg_B [33] | receiver_x25519_pub [32]
//!                  S->R header (mode 2)
//! QR mode:         S->R header (mode 1)
//!                  R->S "VXFE" | 2 | receiver_session_x25519_pub [32]
//! both modes:
//!                  R->S READY   (r2s index 0, empty)     key confirmation before anything secret
//!                  S->R META(0) DATA.. FINAL             (s2r, see frame.rs)
//!                  R->S CONFIRM (r2s index 1, SHA-256(pad))
//! re-paired (SPEC-v0 5.14), after META, under the re-paired keys:
//!                  R->S READY   (r2s index 0, empty)     proves the receiver holds the pad bytes
//!                  S->R DATA.. FINAL(+ tag)
//!                  R->S CONFIRM (r2s index 1, SHA-256(pad) || tag)
//! ```
//!
//! The sender sends META (pad length, metadata) only after READY proved the receiver's key,
//! and, when re-pairing, no pad byte before the second READY proved the re-paired keys.

use std::io::{Read, Write};

use rand_core::OsRng;
use spake2::{Ed25519Group, Identity, Password, Spake2};
use subtle::ConstantTimeEq;
use x25519_dalek::{EphemeralSecret, PublicKey, StaticSecret};
use zeroize::Zeroizing;

use crate::error::{Error, Result};
use crate::frame::{
    check_stream, recv_control, recv_meta, recv_pad, send_control, send_meta, send_pad, Header,
    RepairField, F_CONFIRM, F_READY, MODE_CODE, MODE_COURIER, MODE_QR, VERSION,
};
use crate::keys::{check_contributory, derive, pub_key, transcript_hash, SessionKeys};
use crate::pairing::{normalize_code, QrPayload, ReceiverPairing};
use crate::repair::{self, RepairKey, Resolver};
use crate::verify::{verify_code, VerifyCode};
use crate::Progress;

const PAKE_MAGIC: &[u8; 4] = b"VXFP";
const EPH_MAGIC: &[u8; 4] = b"VXFE";
const SPAKE_MSG: usize = 33;
const ID_A: &[u8] = b"vernam-xfer-2/sender";
const ID_B: &[u8] = b"vernam-xfer-2/receiver";

/// How the sender authenticates the receiver.
#[derive(Debug, Clone, Copy)]
pub enum SenderAuth<'a> {
    /// The scanned QR payload.
    Qr(&'a QrPayload),
    /// The 10-digit code (SPAKE2).
    Code(&'a str),
}

/// How the receiver authenticates the sender.
#[derive(Debug)]
pub enum ReceiverAuth<'a> {
    /// The pairing whose QR code the sender scanned. Spent on success, kept on `Err`.
    Qr(&'a mut ReceiverPairing),
    /// The 10-digit code (SPAKE2).
    Code(&'a str),
}

/// Result of a completed transfer.
///
/// Both screens show `verify` for a human compare. Install the pad only when **both**
/// devices finished with `Ok` and show the same code. Any `Err` on either side means both
/// discard: the receiver can finish while the sender never sees CONFIRM (a link that drops
/// at the very end), and a sender failure can mean someone else reached the receiver first.
#[derive(Debug, Clone)]
pub struct Transferred {
    pub total_len: u64,
    pub pad_hash: [u8; 32],
    /// The sender's metadata blob (authenticated).
    pub meta: Vec<u8>,
    /// Derived from the pad hash and this session's keys: a relayed or substituted session
    /// shows different codes on the two screens.
    pub verify: VerifyCode,
}

impl Transferred {
    pub(crate) fn new(
        total_len: u64,
        pad_hash: [u8; 32],
        meta: Vec<u8>,
        keys: &SessionKeys,
    ) -> Self {
        Transferred {
            total_len,
            pad_hash,
            meta,
            verify: verify_code(&pad_hash, &keys.binding),
        }
    }
}

/// Send `total_len` bytes read from `pad`. `meta` (at most 64 KiB) travels sealed in the
/// META frame, for example the pad id and entropy grade. Neither META nor any pad byte is
/// sent before the receiver has proven its key (READY). `Ok` means the receiver confirmed
/// the pad hash; see [`Transferred`] for when to install.
pub fn send<S: Read + Write>(
    conn: &mut S,
    auth: SenderAuth<'_>,
    pad: &mut dyn Read,
    total_len: u64,
    meta: &[u8],
    progress: Progress<'_>,
) -> Result<Transferred> {
    send_with(conn, auth, pad, total_len, meta, None, progress)
}

/// [`send`], re-paired with an existing pad when `repair` is set (SPEC-v0 5.14): its bytes
/// join the session key, and the receiver must prove it derived the same keys before any pad
/// byte leaves; FINAL carries the one-time tag and `Ok` needs the receiver's matching tag.
/// The caller burns the bytes before the call, whatever the result. `repair` is taken by
/// value: one key, one transfer.
pub fn send_with<S: Read + Write>(
    conn: &mut S,
    auth: SenderAuth<'_>,
    pad: &mut dyn Read,
    total_len: u64,
    meta: &[u8],
    repair: Option<RepairKey>,
    progress: Progress<'_>,
) -> Result<Transferred> {
    check_stream(total_len, meta)?;
    if let Some(r) = &repair {
        if r.reference.is_empty() || r.reference.len() > repair::MAX_REFERENCE {
            return Err(Error::ExistingPad("the reference must be 1-64 bytes"));
        }
    }
    let keys = match auth {
        SenderAuth::Qr(q) => {
            // The receiver adds a fresh X25519 key per session: a recorded session cannot be
            // replayed to the same pairing, and a later leak of the pairing does not open it.
            let eph = StaticSecret::random_from_rng(OsRng);
            let header = Header::new(MODE_QR, PublicKey::from(&eph).to_bytes());
            conn.write_all(&header.bytes)?;
            conn.flush()?;
            let mut hello = [0u8; 5 + 32];
            conn.read_exact(&mut hello)?;
            check_magic(EPH_MAGIC, &hello, "expected the receiver's session key")?;
            let mut y_pub = [0u8; 32];
            y_pub.copy_from_slice(&hello[5..]);
            let dh_static = eph.diffie_hellman(&pub_key(&q.receiver_pub));
            let dh_session = eph.diffie_hellman(&pub_key(&y_pub));
            check_contributory(&dh_static)?;
            check_contributory(&dh_session)?;
            derive(
                &q.secret,
                &[&dh_static, &dh_session],
                transcript_hash(&q.receiver_pub, &y_pub, &header.bytes),
            )
        }
        SenderAuth::Code(code) => {
            let code = normalize_code(code)?;
            let (state, msg_a) = Spake2::<Ed25519Group>::start_a(
                &Password::new(code.as_bytes()),
                &Identity::new(ID_A),
                &Identity::new(ID_B),
            );
            let mut hello = Vec::with_capacity(5 + SPAKE_MSG);
            hello.extend_from_slice(PAKE_MAGIC);
            hello.push(VERSION);
            hello.extend_from_slice(&msg_a);
            conn.write_all(&hello)?;
            conn.flush()?;
            let mut reply = [0u8; 5 + SPAKE_MSG + 32];
            conn.read_exact(&mut reply)?;
            check_magic(
                PAKE_MAGIC,
                &reply,
                "expected a SPAKE2 message (is the peer in QR mode?)",
            )?;
            let msg_b = &reply[5..5 + SPAKE_MSG];
            let mut recv_pub = [0u8; 32];
            recv_pub.copy_from_slice(&reply[5 + SPAKE_MSG..]);
            let key = spake_key(state.finish(msg_b))?;
            let pake = [&msg_a[..], msg_b].concat();
            let (header, keys) = sender_keys(&key, &recv_pub, &pake, MODE_CODE)?;
            conn.write_all(&header.bytes)?;
            conn.flush()?;
            keys
        }
    };
    recv_control(conn, &keys.r2s, 0, F_READY, 0)?;
    let Some(r) = repair else {
        send_meta(conn, &keys.s2r, total_len, meta, None)?;
        let hash = send_pad(conn, &keys.s2r, pad, total_len, None, progress)?;
        let echoed = recv_control(conn, &keys.r2s, 1, F_CONFIRM, 32)?;
        if !bool::from(hash.ct_eq(&echoed[..])) {
            return Err(Error::Mismatch("receiver reports a different pad hash"));
        }
        return Ok(Transferred::new(total_len, hash, meta.to_vec(), &keys));
    };
    let keys2 = keys.repaired(&r.secret.ikm, &r.reference);
    let field = RepairField {
        reference: r.reference.clone(),
        check: keys2.check,
    };
    send_meta(conn, &keys.s2r, total_len, meta, Some(&field))?;
    recv_control(conn, &keys2.r2s, 0, F_READY, 0).map_err(|e| match e {
        Error::Auth => Error::ExistingPad("the receiver does not hold the same pad bytes"),
        other => other,
    })?;
    let mac = (&*r.secret.mac_key, &keys2.binding);
    let hash = send_pad(conn, &keys2.s2r, pad, total_len, Some(mac), progress)?;
    let echoed = recv_control(conn, &keys2.r2s, 1, F_CONFIRM, 48)?;
    if !bool::from(hash.ct_eq(&echoed[..32])) {
        return Err(Error::Mismatch("receiver reports a different pad hash"));
    }
    if !repair::tag_ok(mac.0, &hash, mac.1, &echoed[32..]) {
        return Err(Error::ExistingPad("the receiver's tag does not verify"));
    }
    Ok(Transferred::new(total_len, hash, meta.to_vec(), &keys2))
}

/// Receive a pad into `sink`. On `Err`, discard what reached `sink`. `Ok` means the stream
/// was complete and CONFIRM was handed to the transport; the sender may still miss it, so
/// see [`Transferred`] for when to install. A QR pairing is spent on `Ok` only.
pub fn receive<S: Read + Write>(
    conn: &mut S,
    auth: ReceiverAuth<'_>,
    sink: &mut dyn Write,
    progress: Progress<'_>,
) -> Result<Transferred> {
    receive_streaming(conn, auth, |_| Ok(sink), progress).map(|(t, _)| t)
}

/// [`receive`], with the sink made by `on_header` once the header is known: the receiver
/// learns the pad length and metadata before any pad byte, so it can refuse the pad or
/// stream it straight into a pad store (for example `vernam_otp::Pad::create_writer`).
///
/// `on_header` runs once, after the META frame and the first DATA frame authenticated, so the
/// length and metadata are the paired sender's.
/// An `Err` from it ends the receive with that error (no CONFIRM is sent). On `Ok` the
/// sink is returned with the result; on any `Err` it is dropped, so a sink that cleans up
/// on drop (a `PadWriter`) needs no extra step.
pub fn receive_streaming<S: Read + Write, W: Write>(
    conn: &mut S,
    auth: ReceiverAuth<'_>,
    on_header: impl FnOnce(&StreamHeader) -> Result<W>,
    progress: Progress<'_>,
) -> Result<(Transferred, W)> {
    receive_streaming_with(conn, auth, on_header, None, progress)
}

/// [`receive_streaming`], re-paired with an existing pad when `resolver` is set (SPEC-v0
/// 5.14). Then the sender **must** name bytes of that pad in META (a stream without them
/// fails, so a man in the middle cannot strip the re-pairing), `resolver` turns the reference
/// into the bytes (and burns them), the key check must match, and FINAL's one-time tag must
/// verify before `Ok`. Without a resolver, a stream that names an existing pad fails. Every
/// such failure is [`Error::ExistingPad`] and happens before `Ok`, so nothing is installed.
pub fn receive_streaming_with<S: Read + Write, W: Write>(
    conn: &mut S,
    auth: ReceiverAuth<'_>,
    on_header: impl FnOnce(&StreamHeader) -> Result<W>,
    resolver: Option<Resolver<'_>>,
    progress: Progress<'_>,
) -> Result<(Transferred, W)> {
    let (keys, pairing) = match auth {
        ReceiverAuth::Qr(p) => {
            p.check_live()?;
            let header = Header::read(conn)?;
            if header.mode != MODE_QR {
                return Err(Error::Protocol("sender did not use QR pairing over TCP"));
            }
            let y = EphemeralSecret::random_from_rng(OsRng);
            let y_pub = PublicKey::from(&y).to_bytes();
            let eph = pub_key(&header.eph_pub);
            let dh_static = p.x_secret.diffie_hellman(&eph);
            let dh_session = y.diffie_hellman(&eph);
            check_contributory(&dh_static)?;
            check_contributory(&dh_session)?;
            let keys = derive(
                &p.secret,
                &[&dh_static, &dh_session],
                transcript_hash(&p.public_key(), &y_pub, &header.bytes),
            );
            let mut hello = Vec::with_capacity(5 + 32);
            hello.extend_from_slice(EPH_MAGIC);
            hello.push(VERSION);
            hello.extend_from_slice(&y_pub);
            conn.write_all(&hello)?;
            (keys, Some(p))
        }
        ReceiverAuth::Code(code) => {
            let code = normalize_code(code)?;
            let mut hello = [0u8; 5 + SPAKE_MSG];
            conn.read_exact(&mut hello)?;
            check_magic(
                PAKE_MAGIC,
                &hello,
                "expected a SPAKE2 message (is the peer in QR mode?)",
            )?;
            let msg_a = &hello[5..];
            let (state, msg_b) = Spake2::<Ed25519Group>::start_b(
                &Password::new(code.as_bytes()),
                &Identity::new(ID_A),
                &Identity::new(ID_B),
            );
            let x = EphemeralSecret::random_from_rng(OsRng);
            let x_pub = PublicKey::from(&x).to_bytes();
            let mut reply = Vec::with_capacity(5 + SPAKE_MSG + 32);
            reply.extend_from_slice(PAKE_MAGIC);
            reply.push(VERSION);
            reply.extend_from_slice(&msg_b);
            reply.extend_from_slice(&x_pub);
            conn.write_all(&reply)?;
            conn.flush()?;
            let key = spake_key(state.finish(msg_a))?;
            let header = Header::read(conn)?;
            if header.mode != MODE_CODE {
                return Err(Error::Protocol("sender did not use code pairing"));
            }
            let dh = x.diffie_hellman(&pub_key(&header.eph_pub));
            check_contributory(&dh)?;
            let pake = [msg_a, &msg_b[..]].concat();
            let keys = derive(&key, &[&dh], transcript_hash(&x_pub, &pake, &header.bytes));
            (keys, None)
        }
    };
    send_control(conn, &keys.r2s, 0, F_READY, &[])?;
    let m = recv_meta(conn, &keys.s2r)?;
    let total_len = m.total_len;
    let (keys, secret) = match (m.repair, resolver) {
        (None, None) => (keys, None),
        (Some(_), None) => {
            return Err(Error::ExistingPad(
                "the sender keys this transfer with an existing pad this device was not given",
            ))
        }
        (None, Some(_)) => {
            return Err(Error::ExistingPad(
                "the sender did not key this transfer with the existing pad",
            ))
        }
        (Some(field), Some(resolve)) => {
            let secret = resolve(&m.meta, &field.reference)?;
            let keys2 = keys.repaired(&secret.ikm, &field.reference);
            if !bool::from(keys2.check.ct_eq(&field.check)) {
                return Err(Error::ExistingPad(
                    "the existing pad's bytes differ on the two devices",
                ));
            }
            send_control(conn, &keys2.r2s, 0, F_READY, &[])?;
            (keys2, Some(secret))
        }
    };
    let info = StreamHeader {
        total_len,
        meta: m.meta,
    };
    let mac = secret.as_ref().map(|s| (&*s.mac_key, &keys.binding));
    let mut sink = LazySink::new(info.clone(), on_header);
    let got = recv_pad(conn, &keys.s2r, total_len, &mut sink, mac, progress);
    let hash = sink.result(got)?;
    let sink = sink.into_sink()?;
    let mut confirm = hash.to_vec();
    if let Some((key, binding)) = mac {
        confirm.extend_from_slice(&repair::tag(key, &hash, binding));
    }
    send_control(conn, &keys.r2s, 1, F_CONFIRM, &confirm)?;
    if let Some(p) = pairing {
        p.burn();
    }
    Ok((Transferred::new(total_len, hash, info.meta, &keys), sink))
}

/// What a receiver learns from the sealed META frame ([`receive_streaming`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamHeader {
    /// Pad bytes that follow (at least 1).
    pub total_len: u64,
    /// The sender's metadata blob.
    pub meta: Vec<u8>,
}

/// A sink made on the first write, which `recv_pad` issues only after the first DATA frame
/// opened.
pub(crate) struct LazySink<W, F> {
    info: StreamHeader,
    make: Option<F>,
    sink: Option<W>,
    refused: Option<Error>,
}

impl<W: Write, F: FnOnce(&StreamHeader) -> Result<W>> LazySink<W, F> {
    pub(crate) fn new(info: StreamHeader, make: F) -> Self {
        LazySink {
            info,
            make: Some(make),
            sink: None,
            refused: None,
        }
    }

    /// The callback's own error wins over the I/O error it caused.
    pub(crate) fn result<T>(&mut self, r: Result<T>) -> Result<T> {
        match (r, self.refused.take()) {
            (Err(_), Some(e)) => Err(e),
            (r, _) => r,
        }
    }

    pub(crate) fn into_sink(self) -> Result<W> {
        self.sink
            .ok_or(Error::Protocol("stream carried no pad bytes"))
    }
}

impl<W: Write, F: FnOnce(&StreamHeader) -> Result<W>> Write for LazySink<W, F> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.sink.is_none() {
            let make = self
                .make
                .take()
                .ok_or_else(|| std::io::Error::other("the pad was refused"))?;
            match make(&self.info) {
                Ok(w) => self.sink = Some(w),
                Err(e) => {
                    self.refused = Some(e);
                    return Err(std::io::Error::other("the pad was refused"));
                }
            }
        }
        self.sink.as_mut().expect("sink made above").write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self.sink.as_mut() {
            Some(s) => s.flush(),
            None => Ok(()),
        }
    }
}

/// Sender side with a single DH: fresh ephemeral X25519 key, header, session keys.
/// Used by code mode (receiver key = its per-session SPAKE2-bound key) and the courier file.
pub(crate) fn sender_keys(
    secret: &[u8; 32],
    recv_pub: &[u8; 32],
    pake: &[u8],
    mode: u8,
) -> Result<(Header, SessionKeys)> {
    let eph = EphemeralSecret::random_from_rng(OsRng);
    let header = Header::new(mode, PublicKey::from(&eph).to_bytes());
    let dh = eph.diffie_hellman(&pub_key(recv_pub));
    check_contributory(&dh)?;
    let keys = derive(
        secret,
        &[&dh],
        transcript_hash(recv_pub, pake, &header.bytes),
    );
    Ok((header, keys))
}

/// Receiver side of a courier file, once the header is read.
pub(crate) fn receiver_courier_keys(p: &ReceiverPairing, header: &Header) -> Result<SessionKeys> {
    p.check_live()?;
    if header.mode != MODE_COURIER {
        return Err(Error::Protocol("not a courier stream"));
    }
    let dh = p.x_secret.diffie_hellman(&pub_key(&header.eph_pub));
    check_contributory(&dh)?;
    Ok(derive(
        &p.secret,
        &[&dh],
        transcript_hash(&p.public_key(), &[], &header.bytes),
    ))
}

fn check_magic(magic: &[u8; 4], b: &[u8], why: &'static str) -> Result<()> {
    if &b[..4] != magic || b[4] != VERSION {
        return Err(Error::Protocol(why));
    }
    Ok(())
}

fn spake_key(r: std::result::Result<Vec<u8>, spake2::Error>) -> Result<Zeroizing<[u8; 32]>> {
    let v = Zeroizing::new(r.map_err(|_| Error::Protocol("bad SPAKE2 message"))?);
    let mut k = Zeroizing::new([0u8; 32]);
    if v.len() != 32 {
        return Err(Error::Protocol("unexpected SPAKE2 key length"));
    }
    k.copy_from_slice(&v);
    Ok(k)
}
