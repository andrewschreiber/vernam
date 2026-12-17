// SPDX-License-Identifier: AGPL-3.0-only
//! Pad-protected files (SPEC-v0 2.9) and their Signal carrier (SPEC-v0 3): one `B_*`
//! envelope per file, sent as an `application/vnd.vernam.otp` attachment named `vernam.bin`.
//!
//! The envelope content is `"VFM1" || ct_len u8 || content_type || name_len u8 ||
//! file_name || file bytes` (README Spec note 14): the carrier attachment hides the real
//! type and name from Signal, so they travel inside the pad encryption. Files are read and
//! written one 64 KiB unit at a time; v0 caps a pad-protected file at 16 MiB.

use std::fs::{File, OpenOptions};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use vernam_otp as otp;

use crate::error::PadError;
use crate::pad::{AttachmentMode, EntropyGrade};

/// `contentType` of the carrier attachment.
pub const CARRIER_CONTENT_TYPE: &str = "application/vnd.vernam.otp";
/// `fileName` of the carrier attachment.
pub const CARRIER_FILE_NAME: &str = "vernam.bin";
/// The largest pad-protected file in v0 (SPEC-v0 2.9: Signal-only above 16 MiB).
pub const MAX_PAD_FILE: u64 = otp::SIGNAL_ONLY_ABOVE;

const MAGIC: &[u8; 4] = b"VFM1";

/// The Signal attachment fields for a carrier attachment (SPEC-v0 3). Set only these and
/// the fetch fields (CDN pointer, key, digest, size); no blurHash, size, caption or flags.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CarrierAttachment {
    pub content_type: String,
    pub file_name: String,
}

/// The carrier attachment's content type and file name. A received attachment with this
/// content type goes to `VernamPad.decrypt_file`.
#[uniffi::export]
pub fn carrier_attachment() -> CarrierAttachment {
    CarrierAttachment {
        content_type: CARRIER_CONTENT_TYPE.into(),
        file_name: CARRIER_FILE_NAME.into(),
    }
}

/// The result of `VernamPad.encrypt_file`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SealedFile {
    /// Bytes written to the output (the envelope).
    pub envelope_len: u64,
    /// The label for the item: always `PadProtected` here.
    pub protection: AttachmentMode,
    /// The pad's grade. `CsprngOnly` must never be called a one-time pad.
    pub entropy_grade: EntropyGrade,
    /// How to send the output.
    pub carrier: CarrierAttachment,
}

/// The result of `VernamPad.decrypt_file`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct OpenedFile {
    /// The sender's content type (may be empty).
    pub content_type: String,
    /// The sender's file name (may be empty). Not a safe path.
    pub file_name: String,
    /// Bytes written to the output.
    pub len: u64,
    /// The label for the item: always `PadProtected` here.
    pub protection: AttachmentMode,
    pub entropy_grade: EntropyGrade,
    /// Another device of this user's own account sent it (SPEC-v0 2.10).
    pub own_party: bool,
    /// The sending device: 0 = that party's primary.
    pub sender_device: u32,
}

fn io(e: std::io::Error) -> PadError {
    PadError::Io {
        reason: e.to_string(),
    }
}

fn file_meta(content_type: &str, file_name: &str) -> Result<Vec<u8>, PadError> {
    if content_type.len() > 255 || file_name.len() > 255 {
        return Err(PadError::Format {
            reason: "content type and file name are at most 255 bytes each".into(),
        });
    }
    let mut m = Vec::with_capacity(6 + content_type.len() + file_name.len());
    m.extend_from_slice(MAGIC);
    m.push(content_type.len() as u8);
    m.extend_from_slice(content_type.as_bytes());
    m.push(file_name.len() as u8);
    m.extend_from_slice(file_name.as_bytes());
    Ok(m)
}

fn part_path(path: &str) -> PathBuf {
    let mut p = Path::new(path).as_os_str().to_owned();
    p.push(".part");
    PathBuf::from(p)
}

/// Runs `f` on `<path>.part`; on success fsync and rename it to `path`, else delete it.
fn via_part<T>(
    path: &str,
    f: impl FnOnce(&mut BufWriter<File>) -> Result<T, PadError>,
) -> Result<T, PadError> {
    let part = part_path(path);
    let _ = std::fs::remove_file(&part);
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&part)
        .map_err(io)?;
    let mut w = BufWriter::new(file);
    let res = f(&mut w).and_then(|v| {
        let file = w.into_inner().map_err(|e| io(e.into_error()))?;
        file.sync_all().map_err(io)?;
        drop(file);
        std::fs::rename(&part, path).map_err(io)?;
        if let Some(dir) = Path::new(path).parent() {
            if let Ok(d) = File::open(if dir.as_os_str().is_empty() {
                Path::new(".")
            } else {
                dir
            }) {
                let _ = d.sync_all();
            }
        }
        Ok(v)
    });
    if res.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    res
}

pub(crate) fn encrypt_file(
    pad: &mut otp::Pad,
    input_path: &str,
    output_path: &str,
    content_type: &str,
    file_name: &str,
) -> Result<SealedFile, PadError> {
    let meta = file_meta(content_type, file_name)?;
    let file = File::open(input_path).map_err(io)?;
    let len = file.metadata().map_err(io)?.len();
    if len > MAX_PAD_FILE {
        return Err(PadError::MessageTooLarge);
    }
    let total = meta.len() as u64 + len;
    let mut src = (&meta[..]).chain(BufReader::new(file).take(len));
    let envelope_len = via_part(output_path, |out| {
        Ok(pad.encrypt_attachment_stream(&mut src, total, out)?)
    })?;
    Ok(SealedFile {
        envelope_len,
        protection: AttachmentMode::PadProtected,
        entropy_grade: pad.entropy_grade().into(),
        carrier: carrier_attachment(),
    })
}

pub(crate) fn decrypt_file(
    pad: &mut otp::Pad,
    input_path: &str,
    output_path: &str,
) -> Result<OpenedFile, PadError> {
    let res = decrypt_file_kept(pad, input_path, output_path, false, &|_| true);
    if res.is_err() {
        // The plain call keeps its contract: no output on any error.
        let _ = std::fs::remove_file(output_path);
    }
    res
}

/// Opens the envelope into `<output_path>.part`; once the content is complete, fsyncs it,
/// renames it to `output_path` and calls `keep`, all before the pad range is consumed.
pub(crate) fn decrypt_file_kept(
    pad: &mut otp::Pad,
    input_path: &str,
    output_path: &str,
    from_own_device: bool,
    keep: &dyn Fn(&OpenedFile) -> bool,
) -> Result<OpenedFile, PadError> {
    let mut input = BufReader::new(File::open(input_path).map_err(io)?);
    let grade: EntropyGrade = pad.entropy_grade().into();
    // Who sent it, before anything is written (the same checks run again on open).
    let mut head = [0u8; 33];
    input.read_exact(&mut head).map_err(|_| PadError::Format {
        reason: "envelope: too short".into(),
    })?;
    let (own_party, sender_device) = pad.envelope_sender(&head, from_own_device)?;
    let part = part_path(output_path);
    let _ = std::fs::remove_file(&part);
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&part)
        .map_err(io)?;
    let mut w = BufWriter::new(file);
    let mut framed = Framed {
        out: &mut w,
        head: Vec::new(),
        meta: None,
        bad: None,
        written: 0,
    };
    let mut opened: Option<OpenedFile> = None;
    let res = pad.decrypt_attachment_stream_from(&mut input, &mut framed, from_own_device, |f| {
        let Some((content_type, file_name)) = f.meta.clone() else {
            // A bad file header: nothing to keep; the envelope is consumed (`Dropped` below).
            return Ok(());
        };
        if f.bad.is_some() {
            return Ok(());
        }
        f.out.flush()?;
        f.out.get_ref().sync_all()?;
        std::fs::rename(&part, output_path)?;
        sync_parent(output_path);
        let file = OpenedFile {
            content_type,
            file_name,
            len: f.written,
            protection: AttachmentMode::PadProtected,
            entropy_grade: grade,
            own_party,
            sender_device,
        };
        if !keep(&file) {
            let _ = std::fs::remove_file(output_path);
            return Err(otp::Error::Io(
                "the app did not keep the opened file".into(),
            ));
        }
        opened = Some(file);
        Ok(())
    });
    let bad = framed.bad;
    drop(w);
    let _ = std::fs::remove_file(&part);
    res?;
    // The envelope is consumed now: a bad file header can never succeed on retry.
    let dropped = |reason: &str| PadError::Dropped {
        reason: reason.into(),
    };
    if let Some(why) = bad {
        return Err(dropped(why));
    }
    opened.ok_or_else(|| dropped("the file header is cut short"))
}

fn sync_parent(path: &str) {
    if let Some(dir) = Path::new(path).parent() {
        let dir = if dir.as_os_str().is_empty() {
            Path::new(".")
        } else {
            dir
        };
        if let Ok(d) = File::open(dir) {
            let _ = d.sync_all();
        }
    }
}

/// Strips the `VFM1` header from the opened content and writes the rest. A malformed
/// header is recorded (the content is then swallowed), not returned as an I/O error: the
/// envelope is authentic and must still be consumed.
struct Framed<'a, W: Write> {
    out: &'a mut W,
    head: Vec<u8>,
    meta: Option<(String, String)>,
    bad: Option<&'static str>,
    written: u64,
}

/// `(content_type, file_name)` and the header length.
type ParsedHead = ((String, String), usize);

impl<W: Write> Framed<'_, W> {
    /// Parses `head` once it is complete; `Ok(None)` while more bytes are needed.
    fn parse(&self) -> Result<Option<ParsedHead>, &'static str> {
        let h = &self.head;
        if h.len() < 5 {
            return Ok(None);
        }
        if &h[..4] != MAGIC {
            return Err("not a Vernam file (no VFM1 header)");
        }
        let ct_end = 5 + h[4] as usize;
        if h.len() < ct_end + 1 {
            return Ok(None);
        }
        let name_end = ct_end + 1 + h[ct_end] as usize;
        if h.len() < name_end {
            return Ok(None);
        }
        let text = |b: &[u8]| String::from_utf8(b.to_vec()).map_err(|_| "file header is not UTF-8");
        Ok(Some((
            (text(&h[5..ct_end])?, text(&h[ct_end + 1..name_end])?),
            name_end,
        )))
    }
}

impl<W: Write> Write for Framed<'_, W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.bad.is_some() {
            return Ok(buf.len());
        }
        if self.meta.is_some() {
            self.out.write_all(buf)?;
            self.written += buf.len() as u64;
            return Ok(buf.len());
        }
        self.head.extend_from_slice(buf);
        match self.parse() {
            Ok(None) => {}
            Ok(Some((meta, end))) => {
                let rest = self.head.split_off(end);
                self.meta = Some(meta);
                self.out.write_all(&rest)?;
                self.written += rest.len() as u64;
                self.head.clear();
            }
            Err(why) => {
                self.bad = Some(why);
                self.head.clear();
            }
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.out.flush()
    }
}
