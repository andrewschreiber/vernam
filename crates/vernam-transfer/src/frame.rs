// SPDX-License-Identifier: AGPL-3.0-only
//! Wire format shared by TCP and the courier file.
//!
//! ```text
//! header  = "VXFR" | version u8 = 2 | mode u8 (1 QR/TCP, 2 code/TCP, 3 QR/courier) | eph_pub [32]
//! frame   = type u8 | ct_len u32 | ct [ct_len]          (ct includes the 16-byte tag)
//! s2r     = header, META(0), DATA(1) .. DATA(n), FINAL(n+1)   (index = position, nonce-bound)
//! META    = chunk_size u32 | total_len u64 | meta_len u16 | meta
//!           | ref_len u16 | [reference | key check [32]] | zero fill to a multiple of 128
//! FINAL   = total_len u64 || SHA-256(pad) [32] [|| re-pairing tag [16]]
//! ```
//! `ref_len` = 0 (or absent, when `meta` fills the block exactly): no re-pairing. A re-paired
//! stream (SPEC-v0 5.14) names the existing pad's bytes in `reference` and proves the
//! re-paired keys with `key check`; every frame after META uses those keys and FINAL carries
//! the one-time tag.
//! Every DATA frame carries exactly `min(CHUNK_SIZE, remaining)` pad bytes.
//!
//! Version 2 (2026-12-09, research 17 B3): the clear header holds only what key agreement
//! needs. The pad length and the metadata blob (identity keys, pad id, creation time, grade)
//! travel in the sealed META frame, zero-filled to a multiple of 128 bytes so a peer-pad
//! (`VMT1`) and a device-copy (`VMD1`) block have the same size. The pad length is still
//! visible to anyone who sees the whole stream (the number and size of the DATA frames).

use std::io::{Read, Write};

use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

use crate::error::{Error, Result};
use crate::keys::DirCipher;
use crate::repair::{self, MAX_REFERENCE};
use crate::{Progress, CHUNK_SIZE, MAX_META};

pub(crate) const MAGIC: &[u8; 4] = b"VXFR";
pub(crate) const VERSION: u8 = 2;
pub(crate) const MODE_QR: u8 = 1;
pub(crate) const MODE_CODE: u8 = 2;
/// Courier file (QR pairing, no return channel). Distinct from `MODE_QR` so a recorded TCP
/// stream is never read as a courier file, or the reverse.
pub(crate) const MODE_COURIER: u8 = 3;

pub(crate) const F_DATA: u8 = 1;
pub(crate) const F_FINAL: u8 = 2;
pub(crate) const F_READY: u8 = 3;
pub(crate) const F_CONFIRM: u8 = 4;
pub(crate) const F_META: u8 = 5;

const TAG: usize = 16;
/// The clear header: magic, version, mode, the sender's ephemeral key.
pub(crate) const HEADER_LEN: usize = 4 + 1 + 1 + 32;
/// Fixed part of the META plaintext: chunk size, pad length, metadata length.
const META_FIXED: usize = 4 + 8 + 2;
/// The META plaintext is zero-filled to a multiple of this.
const META_BLOCK: usize = 128;
/// The re-pairing block: `ref_len u16`, the reference and the key check.
const REPAIR_MAX: usize = 2 + MAX_REFERENCE + 32;
/// The largest META plaintext: the fixed part, 65535 bytes of metadata and a re-pairing
/// block, rounded up.
const META_MAX: usize = (META_FIXED + MAX_META + REPAIR_MAX).div_ceil(META_BLOCK) * META_BLOCK;
/// s2r index of the META frame; DATA starts at the next index.
const META_INDEX: u64 = 0;

/// The clear stream header (version 2): only what key agreement needs.
pub(crate) struct Header {
    pub mode: u8,
    pub eph_pub: [u8; 32],
    /// The exact bytes on the wire (hashed into the transcript).
    pub bytes: [u8; HEADER_LEN],
}

impl Header {
    pub fn new(mode: u8, eph_pub: [u8; 32]) -> Self {
        let mut bytes = [0u8; HEADER_LEN];
        bytes[..4].copy_from_slice(MAGIC);
        bytes[4] = VERSION;
        bytes[5] = mode;
        bytes[6..].copy_from_slice(&eph_pub);
        Header {
            mode,
            eph_pub,
            bytes,
        }
    }

    pub fn read(r: &mut dyn Read) -> Result<Self> {
        let mut bytes = [0u8; HEADER_LEN];
        r.read_exact(&mut bytes)?;
        if &bytes[..4] != MAGIC {
            return Err(Error::Protocol("not a vernam-xfer stream"));
        }
        if bytes[4] != VERSION {
            return Err(Error::Protocol("unsupported stream version"));
        }
        let mode = bytes[5];
        if !matches!(mode, MODE_QR | MODE_CODE | MODE_COURIER) {
            return Err(Error::Protocol("unknown pairing mode"));
        }
        let mut eph_pub = [0u8; 32];
        eph_pub.copy_from_slice(&bytes[6..]);
        Ok(Header {
            mode,
            eph_pub,
            bytes,
        })
    }
}

/// Refuse what a sender may not send, before anything goes on the wire.
pub(crate) fn check_stream(total_len: u64, meta: &[u8]) -> Result<()> {
    if meta.len() > MAX_META {
        return Err(Error::Protocol("metadata larger than 65535 bytes"));
    }
    if total_len == 0 {
        return Err(Error::Protocol("empty pad"));
    }
    Ok(())
}

/// What META says about re-pairing (SPEC-v0 5.14): the reference to the existing pad's
/// bytes and the re-paired keys' check value.
pub(crate) struct RepairField {
    pub reference: Vec<u8>,
    pub check: [u8; 32],
}

/// Seal and send the META frame (s2r index 0): the pad length, the metadata blob and the
/// re-pairing block, if any.
pub(crate) fn send_meta(
    w: &mut dyn Write,
    c: &DirCipher,
    total_len: u64,
    meta: &[u8],
    repair: Option<&RepairField>,
) -> Result<()> {
    check_stream(total_len, meta)?;
    let rlen = repair.map_or(0, |r| r.reference.len() + 32);
    let padded = (META_FIXED + meta.len() + 2 + rlen).div_ceil(META_BLOCK) * META_BLOCK;
    let mut buf = Zeroizing::new(Vec::with_capacity(padded + TAG));
    buf.extend_from_slice(&(CHUNK_SIZE as u32).to_le_bytes());
    buf.extend_from_slice(&total_len.to_le_bytes());
    buf.extend_from_slice(&(meta.len() as u16).to_le_bytes());
    buf.extend_from_slice(meta);
    match repair {
        Some(r) => {
            if r.reference.is_empty() || r.reference.len() > MAX_REFERENCE {
                return Err(Error::ExistingPad("the reference must be 1-64 bytes"));
            }
            buf.extend_from_slice(&(r.reference.len() as u16).to_le_bytes());
            buf.extend_from_slice(&r.reference);
            buf.extend_from_slice(&r.check);
        }
        None => buf.extend_from_slice(&0u16.to_le_bytes()),
    }
    buf.resize(padded, 0);
    c.seal(META_INDEX, F_META, &mut buf);
    write_frame(w, F_META, &buf)
}

/// What the META frame carried.
pub(crate) struct MetaFrame {
    pub total_len: u64,
    pub meta: Vec<u8>,
    pub repair: Option<RepairField>,
}

/// Receive and open the META frame.
pub(crate) fn recv_meta(r: &mut dyn Read, c: &DirCipher) -> Result<MetaFrame> {
    let mut buf = Zeroizing::new(Vec::new());
    if read_frame(r, META_MAX, &mut buf)? != F_META {
        return Err(Error::Protocol("expected the metadata frame"));
    }
    c.open(META_INDEX, F_META, &mut buf)?;
    if buf.len() < META_FIXED || buf.len() % META_BLOCK != 0 {
        return Err(Error::Protocol("metadata frame has the wrong length"));
    }
    let chunk = u32::from_le_bytes(buf[..4].try_into().expect("4 bytes"));
    if chunk as usize != CHUNK_SIZE {
        return Err(Error::Protocol("chunk size is not 1 MiB"));
    }
    let total_len = u64::from_le_bytes(buf[4..12].try_into().expect("8 bytes"));
    if total_len == 0 {
        return Err(Error::Protocol("empty pad"));
    }
    let meta_len = u16::from_le_bytes(buf[12..14].try_into().expect("2 bytes")) as usize;
    let meta_end = META_FIXED + meta_len;
    if meta_end > buf.len() {
        return Err(Error::Protocol("metadata frame has bad padding"));
    }
    let meta = buf[META_FIXED..meta_end].to_vec();
    // The re-pairing block; absent when the metadata filled the last block exactly.
    let (repair, end) = if buf.len() - meta_end < 2 {
        (None, meta_end)
    } else {
        let rlen = u16::from_le_bytes([buf[meta_end], buf[meta_end + 1]]) as usize;
        let at = meta_end + 2;
        if rlen == 0 {
            (None, at)
        } else if rlen > MAX_REFERENCE || at + rlen + 32 > buf.len() {
            return Err(Error::Protocol("metadata frame has a bad re-pairing block"));
        } else {
            let mut check = [0u8; 32];
            check.copy_from_slice(&buf[at + rlen..at + rlen + 32]);
            let field = RepairField {
                reference: buf[at..at + rlen].to_vec(),
                check,
            };
            (Some(field), at + rlen + 32)
        }
    };
    if buf.len() - end >= META_BLOCK || buf[end..].iter().any(|&b| b != 0) {
        return Err(Error::Protocol("metadata frame has bad padding"));
    }
    Ok(MetaFrame {
        total_len,
        meta,
        repair,
    })
}

/// The re-pairing tag's key and message part: `(mac_key, binding)` (SPEC-v0 5.14).
pub(crate) type TagKey<'a> = Option<(&'a [u8; 32], &'a [u8; 32])>;

/// FINAL's plaintext length: 40, plus 16 with a re-pairing tag.
fn final_len(tag: TagKey<'_>) -> usize {
    40 + if tag.is_some() { 16 } else { 0 }
}

pub(crate) fn write_frame(w: &mut dyn Write, ftype: u8, ct: &[u8]) -> Result<()> {
    let mut h = [0u8; 5];
    h[0] = ftype;
    h[1..].copy_from_slice(&(ct.len() as u32).to_le_bytes());
    w.write_all(&h)?;
    w.write_all(ct)?;
    Ok(())
}

/// Read one frame into `buf` (cleared first). EOF anywhere, including before the type byte,
/// is [`Error::Truncated`]: a stream may only end after its final frame.
pub(crate) fn read_frame(r: &mut dyn Read, max_pt: usize, buf: &mut Vec<u8>) -> Result<u8> {
    let mut h = [0u8; 5];
    r.read_exact(&mut h)?;
    let len = u32::from_le_bytes(h[1..].try_into().expect("4 bytes")) as usize;
    if !(TAG..=max_pt + TAG).contains(&len) {
        return Err(Error::Protocol("frame length out of range"));
    }
    buf.clear();
    buf.resize(len, 0);
    r.read_exact(buf)?;
    Ok(h[0])
}

/// Seal and send a small control frame (READY / CONFIRM) in the given direction.
pub(crate) fn send_control(
    w: &mut dyn Write,
    c: &DirCipher,
    index: u64,
    ftype: u8,
    pt: &[u8],
) -> Result<()> {
    let mut buf = Vec::with_capacity(pt.len() + TAG);
    buf.extend_from_slice(pt);
    c.seal(index, ftype, &mut buf);
    write_frame(w, ftype, &buf)?;
    w.flush()?;
    Ok(())
}

pub(crate) fn recv_control(
    r: &mut dyn Read,
    c: &DirCipher,
    index: u64,
    ftype: u8,
    pt_len: usize,
) -> Result<Vec<u8>> {
    let mut buf = Vec::new();
    let got = read_frame(r, pt_len, &mut buf)?;
    if got != ftype {
        return Err(Error::Protocol("unexpected control frame"));
    }
    c.open(index, ftype, &mut buf)?;
    if buf.len() != pt_len {
        return Err(Error::Protocol("control frame has the wrong length"));
    }
    Ok(buf)
}

/// Stream `total_len` bytes of `pad` as DATA frames (from s2r index 1, after META), then
/// FINAL (with the re-pairing tag when `tag` is set). Returns `SHA-256(pad)`.
pub(crate) fn send_pad(
    w: &mut dyn Write,
    c: &DirCipher,
    pad: &mut dyn Read,
    total_len: u64,
    tag: TagKey<'_>,
    progress: Progress<'_>,
) -> Result<[u8; 32]> {
    let mut hasher = Sha256::new();
    let mut buf = Zeroizing::new(Vec::with_capacity(CHUNK_SIZE + TAG));
    let mut done = 0u64;
    let mut index = META_INDEX + 1;
    while done < total_len {
        let n = (total_len - done).min(CHUNK_SIZE as u64) as usize;
        buf.clear();
        buf.resize(n, 0);
        read_pad(pad, &mut buf)?;
        hasher.update(&buf[..]);
        c.seal(index, F_DATA, &mut buf);
        write_frame(w, F_DATA, &buf)?;
        done += n as u64;
        index += 1;
        if !progress(done, total_len) {
            return Err(Error::Cancelled);
        }
    }
    let hash = finish_hash(hasher);
    let mut fin = Vec::with_capacity(final_len(tag) + TAG);
    fin.extend_from_slice(&total_len.to_le_bytes());
    fin.extend_from_slice(&hash);
    if let Some((key, binding)) = tag {
        fin.extend_from_slice(&repair::tag(key, &hash, binding));
    }
    c.seal(index, F_FINAL, &mut fin);
    write_frame(w, F_FINAL, &fin)?;
    w.flush()?;
    Ok(hash)
}

/// Finalize, then overwrite the block buffer: `Sha256` (sha2 0.10) has no zeroize support and
/// would otherwise drop up to 63 trailing pad bytes into freed memory. `finalize_reset`
/// leaves the buffer position at 0, so the 63 zero bytes land over the old tail.
fn finish_hash(mut hasher: Sha256) -> [u8; 32] {
    let hash: [u8; 32] = hasher.finalize_reset().into();
    hasher.update([0u8; 63]);
    std::hint::black_box(&hasher);
    hash
}

fn read_pad(pad: &mut dyn Read, buf: &mut [u8]) -> Result<()> {
    pad.read_exact(buf).map_err(|e| match e.kind() {
        std::io::ErrorKind::UnexpectedEof => Error::Mismatch("pad source shorter than declared"),
        _ => Error::Io(e),
    })
}

/// Receive DATA frames until FINAL, writing plaintext to `sink`. Returns `SHA-256(pad)` once
/// the final frame has proven the length, the hash and (with `tag`) the re-pairing tag.
pub(crate) fn recv_pad(
    r: &mut dyn Read,
    c: &DirCipher,
    total_len: u64,
    sink: &mut dyn Write,
    tag: TagKey<'_>,
    progress: Progress<'_>,
) -> Result<[u8; 32]> {
    let mut hasher = Sha256::new();
    let mut buf = Zeroizing::new(Vec::with_capacity(CHUNK_SIZE + TAG));
    let mut done = 0u64;
    let mut index = META_INDEX + 1;
    loop {
        let expect = (total_len - done).min(CHUNK_SIZE as u64) as usize;
        let ftype = read_frame(r, CHUNK_SIZE, &mut buf)?;
        match ftype {
            F_DATA if expect > 0 => {
                if buf.len() != expect + TAG {
                    return Err(Error::Protocol("data frame has the wrong length"));
                }
                c.open(index, F_DATA, &mut buf)?;
                hasher.update(&buf[..]);
                sink.write_all(&buf)?;
                done += expect as u64;
                index += 1;
                if !progress(done, total_len) {
                    return Err(Error::Cancelled);
                }
            }
            F_FINAL if expect == 0 => {
                if buf.len() != final_len(tag) + TAG {
                    return Err(Error::Protocol("final frame has the wrong length"));
                }
                c.open(index, F_FINAL, &mut buf)?;
                let claimed_len = u64::from_le_bytes(buf[..8].try_into().expect("8 bytes"));
                let ours = finish_hash(hasher);
                if claimed_len != total_len {
                    return Err(Error::Mismatch("final length differs from the header"));
                }
                if !bool::from(ours.ct_eq(&buf[8..40])) {
                    return Err(Error::Mismatch("pad hash differs"));
                }
                if let Some((key, binding)) = tag {
                    if !repair::tag_ok(key, &ours, binding, &buf[40..56]) {
                        return Err(Error::ExistingPad("the new pad's tag does not verify"));
                    }
                }
                sink.flush()?;
                return Ok(ours);
            }
            F_DATA | F_FINAL => return Err(Error::Protocol("frame out of order")),
            _ => return Err(Error::Protocol("unexpected frame type")),
        }
    }
}
