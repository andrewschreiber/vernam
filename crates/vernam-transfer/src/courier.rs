// SPDX-License-Identifier: AGPL-3.0-only
//! Courier file `*.vpadx`: the sender-to-receiver stream of a QR session, written to a file.
//! There is no return channel, so there is no READY / CONFIRM; the receiver needs the
//! [`ReceiverPairing`] whose QR the sender scanned. The file is ciphertext only.
//!
//! **Not for app UI** (SPEC-v0 5.10, 5.11, decided 2026-12-09): pad material never crosses
//! the internet, and a share sheet (AirDrop, iCloud, mail, messengers) can send the file over
//! it. Apps must not offer a courier file through a share sheet or any network path. The code
//! stays here for a later local-drive mode (a USB drive carried by hand).
//!
//! Its header says mode 3, so a recorded TCP session is never accepted as a courier file.
//! A courier file cannot get a fresh key from the receiver, so two limits remain: the same
//! file decrypts again under any copy of the pairing ([`ReceiverPairing::to_bytes`]), and
//! whoever later gets that stored pairing and the file can read the pad. [`read`] spends the
//! in-memory pairing on success; the app must delete any stored copy at the same time and
//! should refuse a `pad_id` it already holds.

use std::io::{Read, Write};

use crate::error::{Error, Result};
use crate::frame::{check_stream, recv_meta, recv_pad, send_meta, send_pad, Header, MODE_COURIER};
use crate::pairing::{QrPayload, ReceiverPairing};
use crate::session::{receiver_courier_keys, sender_keys, LazySink, StreamHeader, Transferred};
use crate::Progress;

/// File extension for courier files.
pub const EXTENSION: &str = "vpadx";

/// Write a courier stream for the receiver that showed `qr`.
pub fn write(
    out: &mut dyn Write,
    qr: &QrPayload,
    pad: &mut dyn Read,
    total_len: u64,
    meta: &[u8],
    progress: Progress<'_>,
) -> Result<Transferred> {
    check_stream(total_len, meta)?;
    let (header, keys) = sender_keys(&qr.secret, &qr.receiver_pub, &[], MODE_COURIER)?;
    out.write_all(&header.bytes)?;
    send_meta(out, &keys.s2r, total_len, meta, None)?;
    let hash = send_pad(out, &keys.s2r, pad, total_len, None, progress)?;
    Ok(Transferred::new(total_len, hash, meta.to_vec(), &keys))
}

/// Decrypt a courier stream into `sink`. On `Err`, discard what reached `sink`.
/// Bytes after the final frame are rejected. `pairing` is spent on `Ok` only.
pub fn read(
    input: &mut dyn Read,
    pairing: &mut ReceiverPairing,
    sink: &mut dyn Write,
    progress: Progress<'_>,
) -> Result<Transferred> {
    read_streaming(input, pairing, |_| Ok(sink), progress).map(|(t, _)| t)
}

/// [`read`], with the sink made by `on_header` once the META frame and the first DATA frame
/// authenticated (see [`crate::receive_streaming`]).
pub fn read_streaming<W: Write>(
    input: &mut dyn Read,
    pairing: &mut ReceiverPairing,
    on_header: impl FnOnce(&StreamHeader) -> Result<W>,
    progress: Progress<'_>,
) -> Result<(Transferred, W)> {
    let header = Header::read(input)?;
    let keys = receiver_courier_keys(pairing, &header)?;
    let m = recv_meta(input, &keys.s2r)?;
    if m.repair.is_some() {
        // A courier file has no return channel for the re-pairing proof (SPEC-v0 5.14).
        return Err(Error::ExistingPad("a courier file cannot be re-paired"));
    }
    let total_len = m.total_len;
    let info = StreamHeader {
        total_len,
        meta: m.meta,
    };
    let mut sink = LazySink::new(info.clone(), on_header);
    let got = recv_pad(input, &keys.s2r, total_len, &mut sink, None, progress);
    let hash = sink.result(got)?;
    let sink = sink.into_sink()?;
    let mut extra = [0u8; 1];
    loop {
        match input.read(&mut extra) {
            Ok(0) => break,
            Ok(_) => return Err(Error::Protocol("data after the final frame")),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        }
    }
    pairing.burn();
    Ok((Transferred::new(total_len, hash, info.meta, &keys), sink))
}
