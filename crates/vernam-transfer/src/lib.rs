// SPDX-License-Identifier: AGPL-3.0-only
//! vernam-transfer: move a pad from one device to another (SPEC-v0 section 5).
//!
//! * Pairing: the receiver shows a QR code ([`ReceiverPairing`] / [`QrPayload`]), or both
//!   devices share a 10-digit code run through SPAKE2 over Ed25519 ([`generate_code`]).
//! * Session keys: X25519 + HKDF-SHA256 over a transcript hash, one key per direction.
//! * Stream: 1 MiB chunks sealed with XChaCha20-Poly1305 (nonce = direction || chunk index),
//!   then a final frame with the total length and `SHA-256(pad)`. A stream that is cut,
//!   reordered, replayed into another session or edited is rejected.
//! * Transports: any `Read + Write` byte pipe ([`send`] / [`receive`], usually a
//!   `TcpStream`, see [`tcp`]) and the courier file `*.vpadx` ([`courier`]).
//! * **Re-pairing** (SPEC-v0 5.14): when both devices already hold a pad, [`send_with`] /
//!   [`receive_streaming_with`] mix 32 never-used bytes of it into the session key and
//!   authenticate the new pad with a one-time Poly1305 tag ([`repair`]).
//! * **Local links only** (SPEC-v0 5.11): pad material never crosses the internet. QR hints,
//!   typed hints and TCP peers must be local addresses ([`addr`]); a cable is a local link.
//!
//! The pad is streamed: memory use is about two chunks, whatever the pad size.
//!
//! **A receiver must discard everything it wrote to the sink when a call returns `Err`.**
//! Pad bytes reach the sink before the final frame proves the stream complete.
//!
//! **Never sink pad plaintext into a file.** SPEC-v0 2.2 keeps pad bytes at rest only as
//! VPAD1 chunks, and deletion relies on key destruction, not on overwriting flash. Use
//! [`receive_streaming`] / [`courier::read_streaming`]: the header callback learns the
//! length and metadata first and returns the pad importer as the sink. [`write_atomically`] is
//! for ciphertext: the courier file a sender writes.
//!
//! **Install a pad only when both devices finished with `Ok` and show the same verify
//! code** (see [`Transferred`]).

mod error;
mod frame;
mod keys;
mod pairing;
mod session;
mod verify;

pub mod addr;
pub mod courier;
pub mod repair;
pub mod tcp;

pub use addr::{classify, is_local_addr, AddressScope};
pub use error::{Error, Result};
pub use pairing::{
    generate_code, normalize_code, parse_wifi_hint, wifi_hint, QrPayload, ReceiverPairing,
    QR_PREFIX, WIFI_HINT_PREFIX,
};
pub use repair::{RepairKey, RepairSecret, Resolver};
pub use session::{
    receive, receive_streaming, receive_streaming_with, send, send_with, ReceiverAuth, SenderAuth,
    StreamHeader, Transferred,
};
pub use verify::{verify_code, wordlist, VerifyCode};

/// Data chunk size on the wire (SPEC-v0 5: 1 MiB chunks).
pub const CHUNK_SIZE: usize = 1 << 20;

/// Largest metadata blob carried in the header.
pub const MAX_META: usize = u16::MAX as usize;

/// Progress callback: `(bytes_done, total_bytes) -> keep_going`. Return `false` to cancel;
/// the call then fails with [`Error::Cancelled`].
pub type Progress<'a> = &'a mut dyn FnMut(u64, u64) -> bool;

/// Write a file through `<path>.part`: fsync, rename and fsync the directory on `Ok`;
/// delete the part file on `Err`. A part file left by a killed process is replaced.
///
/// For ciphertext such as a courier `.vpadx` file. Do not use it for pad plaintext (see the
/// crate notes): a flash file cannot be reliably erased, and a kill mid-transfer leaves the
/// part file behind until the next call.
pub fn write_atomically<T>(
    path: &std::path::Path,
    f: impl FnOnce(&mut std::fs::File) -> Result<T>,
) -> Result<T> {
    let mut part = path.as_os_str().to_owned();
    part.push(".part");
    let part = std::path::PathBuf::from(part);
    match std::fs::remove_file(&part) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&part)?;
    let res = f(&mut file).and_then(|v| {
        file.sync_all()?;
        Ok(v)
    });
    drop(file);
    let res = res.and_then(|v| {
        std::fs::rename(&part, path)?;
        sync_parent(path)?;
        Ok(v)
    });
    if res.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    res
}

/// Make the rename durable: fsync the directory that holds `path` (no-op off Unix).
fn sync_parent(path: &std::path::Path) -> Result<()> {
    #[cfg(unix)]
    {
        let dir = match path.parent() {
            Some(d) if !d.as_os_str().is_empty() => d,
            _ => std::path::Path::new("."),
        };
        std::fs::File::open(dir)?.sync_all()?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}
