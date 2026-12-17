// SPDX-License-Identifier: AGPL-3.0-only
//! Pads: open, create, encrypt and decrypt (SPEC-v0 section 2), over `vernam-otp`.

use std::path::Path;
use std::sync::{Arc, Mutex};

use vernam_otp as otp;
use zeroize::Zeroizing;

use crate::error::PadError;
use crate::file::{OpenedFile, SealedFile};
use crate::lock;
use crate::vault::{bridge, KeyVault};

/// The party role (SPEC-v0 2.1): `I` holds the smaller identity key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Role {
    I,
    R,
}

impl From<otp::Role> for Role {
    fn from(r: otp::Role) -> Self {
        match r {
            otp::Role::I => Role::I,
            otp::Role::R => Role::R,
        }
    }
}

impl From<Role> for otp::Role {
    fn from(r: Role) -> Self {
        match r {
            Role::I => otp::Role::I,
            Role::R => otp::Role::R,
        }
    }
}

/// Source quality of pad bytes (the `VPAD1` `entropy_grade`). `CsprngOnly` must never be
/// labelled a one-time pad in the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum EntropyGrade {
    PhysicalTrng,
    TrngXorCsprng,
    CsprngOnly,
}

impl From<otp::EntropyGrade> for EntropyGrade {
    fn from(g: otp::EntropyGrade) -> Self {
        match g {
            otp::EntropyGrade::PhysicalTrng => EntropyGrade::PhysicalTrng,
            otp::EntropyGrade::TrngXorCsprng => EntropyGrade::TrngXorCsprng,
            otp::EntropyGrade::CsprngOnly => EntropyGrade::CsprngOnly,
        }
    }
}

impl From<EntropyGrade> for otp::EntropyGrade {
    fn from(g: EntropyGrade) -> Self {
        match g {
            EntropyGrade::PhysicalTrng => otp::EntropyGrade::PhysicalTrng,
            EntropyGrade::TrngXorCsprng => otp::EntropyGrade::TrngXorCsprng,
            EntropyGrade::CsprngOnly => otp::EntropyGrade::CsprngOnly,
        }
    }
}

pub(crate) fn grade_code(g: otp::EntropyGrade) -> u8 {
    g as u8
}

pub(crate) fn grade_from_code(c: u8) -> Option<otp::EntropyGrade> {
    Some(match c {
        0 => otp::EntropyGrade::PhysicalTrng,
        1 => otp::EntropyGrade::TrngXorCsprng,
        2 => otp::EntropyGrade::CsprngOnly,
        _ => return None,
    })
}

/// Pad regions (SPEC-v0 2.1). `Reserve` holds the 1 MiB slabs that can be gifted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum RegionId {
    TextIr,
    TextRi,
    BulkIr,
    BulkRi,
    ControlIr,
    ControlRi,
    Reserve,
}

impl RegionId {
    pub(crate) fn code(self) -> u8 {
        match self {
            RegionId::TextIr => otp::REGION_T_IR,
            RegionId::TextRi => otp::REGION_T_RI,
            RegionId::BulkIr => otp::REGION_B_IR,
            RegionId::BulkRi => otp::REGION_B_RI,
            RegionId::ControlIr => otp::REGION_C_IR,
            RegionId::ControlRi => otp::REGION_C_RI,
            RegionId::Reserve => otp::REGION_RES,
        }
    }

    fn from_code(c: u8) -> Option<Self> {
        Some(match c {
            otp::REGION_T_IR => RegionId::TextIr,
            otp::REGION_T_RI => RegionId::TextRi,
            otp::REGION_B_IR => RegionId::BulkIr,
            otp::REGION_B_RI => RegionId::BulkRi,
            otp::REGION_C_IR => RegionId::ControlIr,
            otp::REGION_C_RI => RegionId::ControlRi,
            otp::REGION_RES => RegionId::Reserve,
            _ => return None,
        })
    }
}

/// How to protect one attachment (SPEC-v0 2.9). The UI labels each item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AttachmentMode {
    PadProtected,
    SignalOnly,
}

/// A control message (SPEC-v0 2.8). Region fields are the wire ids (1..=7).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ControlMessage {
    Ack {
        region: u8,
        highest_offset: u64,
        epoch: u32,
    },
    Gift {
        slab_index: u32,
        new_owner: Role,
    },
    Epoch {
        region: u8,
        new_epoch: u32,
        new_cursor: u64,
        new_counter: u64,
    },
    Low {
        region: u8,
        remaining: u64,
    },
    Retire,
    /// SPEC-v0 2.10: the primary assigns keystream `[a, b)` and MAC counters `(c0, c1]` of
    /// `region` to linked device `device`.
    Split {
        region: u8,
        device: u32,
        a: u64,
        b: u64,
        c0: u64,
        c1: u64,
    },
    /// The primary revoked the entry of `region` starting at `a`.
    Revoke {
        region: u8,
        a: u64,
        final_cursor: u64,
        final_counter: u64,
        reclaim: bool,
    },
    /// A linked device stopped sending; cursors and counters of its `T`, `B`, `C` entries.
    Release {
        cursors: Vec<u64>,
        counters: Vec<u64>,
    },
    /// `Epoch` for one entry of a split region.
    SubEpoch {
        region: u8,
        a: u64,
        new_epoch: u32,
        new_cursor: u64,
        new_counter: u64,
    },
}

impl From<otp::ControlMessage> for ControlMessage {
    fn from(m: otp::ControlMessage) -> Self {
        use otp::ControlMessage as C;
        match m {
            C::Ack {
                region,
                highest_offset,
                epoch,
            } => ControlMessage::Ack {
                region,
                highest_offset,
                epoch,
            },
            C::Gift {
                slab_index,
                new_owner,
            } => ControlMessage::Gift {
                slab_index,
                new_owner: new_owner.into(),
            },
            C::Epoch {
                region,
                new_epoch,
                new_cursor,
                new_counter,
            } => ControlMessage::Epoch {
                region,
                new_epoch,
                new_cursor,
                new_counter,
            },
            C::Low { region, remaining } => ControlMessage::Low { region, remaining },
            C::Retire => ControlMessage::Retire,
            C::Split {
                region,
                device,
                a,
                b,
                c0,
                c1,
            } => ControlMessage::Split {
                region,
                device,
                a,
                b,
                c0,
                c1,
            },
            C::Revoke {
                region,
                a,
                final_cursor,
                final_counter,
                reclaim,
            } => ControlMessage::Revoke {
                region,
                a,
                final_cursor,
                final_counter,
                reclaim,
            },
            C::Release { cursors, counters } => ControlMessage::Release {
                cursors: cursors.to_vec(),
                counters: counters.to_vec(),
            },
            C::SubEpoch {
                region,
                a,
                new_epoch,
                new_cursor,
                new_counter,
            } => ControlMessage::SubEpoch {
                region,
                a,
                new_epoch,
                new_cursor,
                new_counter,
            },
        }
    }
}

/// `Received` is non-exhaustive: a kind this build does not know is a `Format` error.
/// From a `keep` callback it fails the call before the pad range is consumed.
fn decrypted(r: otp::Received) -> Result<DecryptedMessage, otp::Error> {
    Ok(match r {
        otp::Received::Text { text } => DecryptedMessage::Text {
            text: String::from_utf8(text)
                .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()),
        },
        otp::Received::Attachment { data } => DecryptedMessage::Attachment { data },
        otp::Received::Control {
            message,
            rollback_detected,
        } => DecryptedMessage::Control {
            message: message.into(),
            rollback_detected,
        },
        _ => {
            return Err(otp::Error::Format(
                "a message kind this build does not know".into(),
            ))
        }
    })
}

/// Stores an opened message before its pad range is consumed ([`VernamPad::decrypt_kept`]).
#[uniffi::export(callback_interface)]
pub trait DecryptKeeper: Send + Sync {
    /// Store `message` durably; `false` if it could not be stored.
    fn keep(&self, message: DecryptedMessage) -> bool;
}

/// Records an opened file before its pad range is consumed ([`VernamPad::decrypt_file_kept`]).
#[uniffi::export(callback_interface)]
pub trait FileKeeper: Send + Sync {
    /// The file is complete and durable at the output path. Record `file` (its content type
    /// and name exist nowhere else) and return `true`; `false` if it could not be recorded.
    fn keep(&self, file: OpenedFile) -> bool;
}

/// A decrypted envelope and who sent it (SPEC-v0 2.10).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct OpenedMessage {
    pub message: DecryptedMessage,
    /// Another device of this user's own account sent it (a Signal sent transcript).
    pub own_party: bool,
    /// The sending device: 0 = that party's primary.
    pub sender_device: u32,
}

fn opened(o: otp::Opened) -> Result<OpenedMessage, otp::Error> {
    Ok(OpenedMessage {
        message: decrypted(o.received)?,
        own_party: o.own_party,
        sender_device: o.device,
    })
}

/// The sender of an envelope (SPEC-v0 2.10).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EnvelopeSender {
    /// Another device of this user's own account.
    pub own_party: bool,
    /// 0 = that party's primary.
    pub device: u32,
}

/// One entry of a split region (SPEC-v0 2.10).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Assignment {
    pub region: RegionId,
    /// The region belongs to this user's party (else to the peer).
    pub own_party: bool,
    pub device: u32,
    pub ks_start: u64,
    pub ks_end: u64,
    /// MAC counters `(ctr_lo, ctr_hi]`.
    pub ctr_lo: u64,
    pub ctr_hi: u64,
    pub revoked: bool,
    /// Keystream this device can still send from it (0 unless it is this device's own).
    pub remaining: u64,
}

/// A linked device the primary assigned.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LinkedDevice {
    pub device: u32,
    /// Its copy left the primary: revoke it on unlink.
    pub exported: bool,
    pub revoked: bool,
}

/// This copy's place among the party's devices (SPEC-v0 2.10).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DeviceInfo {
    /// 0 = the primary (the copy made with the peer); linked devices 1, 2, ...
    pub device: u32,
    pub assignments: Vec<Assignment>,
    /// The linked devices this primary assigned (empty on a linked device).
    pub linked: Vec<LinkedDevice>,
}

/// What a successful decrypt yields.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum DecryptedMessage {
    /// Text; invalid UTF-8 from a peer is replaced with U+FFFD.
    Text {
        text: String,
    },
    Attachment {
        data: Vec<u8>,
    },
    /// The control message was applied. `rollback_detected`: cursors were skipped; send the
    /// envelopes from `take_pending_controls()` now.
    Control {
        message: ControlMessage,
        rollback_detected: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PadInfo {
    pub pad_id: Vec<u8>,
    /// First 8 bytes of SHA-256("vernam-pad-id" || pad_id): routes envelopes to pads.
    pub pad_tag: Vec<u8>,
    pub role: Role,
    pub entropy_grade: EntropyGrade,
    pub total_len: u64,
    pub state_version: u64,
    /// A rolled-back state was found on open; send `take_pending_controls()`.
    pub rollback_detected: bool,
    pub retired: bool,
    pub pending_controls: u32,
    pub slab_count: u32,
    /// 0 = the primary; a linked device's number otherwise (SPEC-v0 2.10).
    pub device: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RegionBudget {
    pub region: RegionId,
    /// True for regions this party sends from.
    pub mine: bool,
    pub len: u64,
    pub remaining: u64,
    /// Smallest-bucket messages left (estimate).
    pub messages_left: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PadBudget {
    pub regions: Vec<RegionBudget>,
    pub owned_slabs: u32,
    pub slab_bytes_remaining: u64,
    /// Smallest-bucket (256-byte) text messages left for this party, own slabs included.
    pub text_messages_left: u64,
    pub bulk_bytes_remaining: u64,
}

/// The automatic `LOW` view of one of my regions (vernam-otp README, Spec note 28).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LowStatus {
    pub region: RegionId,
    /// Keystream bytes left (owned slabs included for text and control).
    pub remaining: u64,
    /// Keystream capacity of the region.
    pub capacity: u64,
    /// Smallest-bucket messages left (estimate).
    pub messages_left: u64,
    /// Under 10 % of capacity, or (text) under 1000 messages.
    pub low: bool,
    /// Send a `LOW` for this region now (`take_due_controls` does it).
    pub due: bool,
}

pub(crate) fn pad_id_array(v: &[u8]) -> Result<[u8; 16], PadError> {
    v.try_into().map_err(|_| PadError::Format {
        reason: "pad id must be 16 bytes".into(),
    })
}

// ---- PadSource ----------------------------------------------------------------

struct SourceBytes {
    bytes: Zeroizing<Vec<u8>>,
    grade: otp::EntropyGrade,
}

/// The bytes a new pad is made from, held in memory (zeroized when used or dropped).
/// Single use: creating a pad or sending it consumes the source.
#[derive(uniffi::Object)]
pub struct PadSource {
    inner: Mutex<Option<SourceBytes>>,
}

impl PadSource {
    pub(crate) fn new(bytes: Zeroizing<Vec<u8>>, grade: otp::EntropyGrade) -> Self {
        PadSource {
            inner: Mutex::new(Some(SourceBytes { bytes, grade })),
        }
    }

    /// Takes the bytes out; `None` once spent.
    pub(crate) fn take(&self) -> Option<(Zeroizing<Vec<u8>>, otp::EntropyGrade)> {
        let mut g = self.inner.lock().ok()?;
        g.take().map(|s| (s.bytes, s.grade))
    }

    /// Puts unused bytes back (a transfer that failed before sending any pad byte).
    pub(crate) fn restore(&self, bytes: Zeroizing<Vec<u8>>, grade: otp::EntropyGrade) {
        if let Ok(mut g) = self.inner.lock() {
            *g = Some(SourceBytes { bytes, grade });
        }
    }
}

#[uniffi::export]
impl PadSource {
    /// Bytes from an external source. The caller vouches for `grade`: claim `PhysicalTrng`
    /// only for an assessed physical TRNG.
    #[uniffi::constructor]
    pub fn from_bytes(data: Vec<u8>, grade: EntropyGrade) -> Arc<Self> {
        Arc::new(PadSource::new(Zeroizing::new(data), grade.into()))
    }

    /// `len` bytes from the OS CSPRNG (grade `CsprngOnly`: never called a one-time pad).
    /// For development and for users without a usable camera.
    #[uniffi::constructor]
    pub fn csprng(len: u64) -> Result<Arc<Self>, PadError> {
        let len = usize::try_from(len).map_err(|_| PadError::Format {
            reason: "length too large".into(),
        })?;
        let mut bytes = Zeroizing::new(vec![0u8; len]);
        getrandom::fill(&mut bytes).map_err(|e| PadError::Io {
            reason: e.to_string(),
        })?;
        Ok(Arc::new(PadSource::new(
            bytes,
            otp::EntropyGrade::CsprngOnly,
        )))
    }

    /// Length in bytes; 0 once spent.
    pub fn byte_len(&self) -> u64 {
        self.inner
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(|s| s.bytes.len() as u64))
            .unwrap_or(0)
    }

    pub fn is_spent(&self) -> bool {
        self.inner.lock().map(|g| g.is_none()).unwrap_or(true)
    }

    /// The grade the pad will carry; `None` once spent.
    pub fn grade(&self) -> Option<EntropyGrade> {
        self.inner
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(|s| s.grade.into()))
    }
}

// ---- creating a pad --------------------------------------------------------------

pub(crate) struct NewPad<'a> {
    pub dir: &'a str,
    pub pad_id: [u8; 16],
    pub created: u64,
    pub grade: otp::EntropyGrade,
    pub my_identity: &'a [u8],
    pub peer_identity: &'a [u8],
}

/// Writes a new pad into `dir` from bytes in memory (the sender's `PadSource`).
pub(crate) fn create_pad(
    p: NewPad<'_>,
    bytes: &[u8],
    vault: Arc<dyn KeyVault>,
) -> Result<otp::Pad, PadError> {
    let mut w = create_pad_writer(p, bytes.len() as u64, vault)?;
    w.write_pad(bytes)?;
    Ok(w.finish()?)
}

/// True when `dir` already holds a pad (or the remains of one).
pub(crate) fn holds_pad(dir: &str) -> bool {
    let d = Path::new(dir);
    ["pad.vpad", "state.vst", "pad.vpad.tmp"]
        .iter()
        .any(|f| d.join(f).exists())
}

/// Starts a new pad in `dir` whose `total_len` bytes are pushed later (a transfer receiver
/// streams into it). Refuses a directory that already holds a pad (an overwrite would
/// replace a live pad's file under its keys). Dropping the writer, or a failed `finish`,
/// removes the files.
pub(crate) fn create_pad_writer(
    p: NewPad<'_>,
    total_len: u64,
    vault: Arc<dyn KeyVault>,
) -> Result<otp::PadWriter, PadError> {
    if holds_pad(p.dir) {
        return Err(PadError::Format {
            reason: "the directory already holds a pad".into(),
        });
    }
    let store = otp::FilePadStore::new(p.dir)?;
    let params = otp::CreateParams {
        pad_id: p.pad_id,
        created: p.created,
        total_len,
        chunk_size: otp::DEFAULT_CHUNK_SIZE,
        entropy_grade: p.grade,
        my_identity: p.my_identity.to_vec(),
        peer_identity: p.peer_identity.to_vec(),
    };
    Ok(otp::Pad::create_writer(
        params,
        Box::new(store),
        bridge(vault),
    )?)
}

pub(crate) fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// `pad_tag` of an envelope (its first 9 bytes hold it), to find the pad it belongs to.
#[uniffi::export]
pub fn envelope_pad_tag(envelope: Vec<u8>) -> Option<Vec<u8>> {
    otp::peek_pad_tag(&envelope).map(|t| t.to_vec())
}

/// `pad_tag` for a 16-byte pad id.
#[uniffi::export]
pub fn pad_tag_for(pad_id: Vec<u8>) -> Result<Vec<u8>, PadError> {
    Ok(otp::pad_tag(&pad_id_array(&pad_id)?).to_vec())
}

// ---- VernamPad -------------------------------------------------------------------

/// One open pad. Thread-safe: calls are serialized.
#[derive(uniffi::Object)]
pub struct VernamPad {
    inner: Mutex<Option<otp::Pad>>,
}

impl VernamPad {
    pub(crate) fn wrap(pad: otp::Pad) -> Arc<Self> {
        Arc::new(VernamPad {
            inner: Mutex::new(Some(pad)),
        })
    }

    fn with<T>(
        &self,
        f: impl FnOnce(&mut otp::Pad) -> Result<T, otp::Error>,
    ) -> Result<T, PadError> {
        let mut g = lock(&self.inner)?;
        let pad = g.as_mut().ok_or(PadError::Closed)?;
        f(pad).map_err(Into::into)
    }

    /// Runs `f` on the open pad (the device-copy sender holds it for the transfer).
    pub(crate) fn with_pad<T, E: From<PadError>>(
        &self,
        f: impl FnOnce(&mut otp::Pad) -> Result<T, E>,
    ) -> Result<T, E> {
        let mut g = lock(&self.inner).map_err(|e| E::from(PadError::from(e)))?;
        let pad = g.as_mut().ok_or(E::from(PadError::Closed))?;
        f(pad)
    }
}

#[uniffi::export]
impl VernamPad {
    /// Opens the pad stored in `dir` (exclude `dir` from backups).
    #[uniffi::constructor]
    pub fn open(dir: String, vault: Arc<dyn KeyVault>) -> Result<Arc<Self>, PadError> {
        if !Path::new(&dir).is_dir() {
            return Err(PadError::NoState);
        }
        let store = otp::FilePadStore::new(&dir)?;
        Ok(Self::wrap(otp::Pad::open(Box::new(store), bridge(vault))?))
    }

    /// Creates a pad in `dir` from `source` (consumed). Both parties must use the same
    /// `pad_id` (16 bytes) and the same bytes. Identity keys are the 33-byte serialized
    /// Signal ACI keys (`0x05 || key`). The transfer functions call this for you.
    #[uniffi::constructor]
    pub fn create(
        dir: String,
        pad_id: Vec<u8>,
        source: Arc<PadSource>,
        my_identity: Vec<u8>,
        peer_identity: Vec<u8>,
        vault: Arc<dyn KeyVault>,
    ) -> Result<Arc<Self>, PadError> {
        let pad_id = pad_id_array(&pad_id)?;
        let (bytes, grade) = source.take().ok_or(PadError::Closed)?;
        let p = NewPad {
            dir: &dir,
            pad_id,
            created: unix_now(),
            grade,
            my_identity: &my_identity,
            peer_identity: &peer_identity,
        };
        Ok(Self::wrap(create_pad(p, &bytes, vault)?))
    }

    pub fn info(&self) -> Result<PadInfo, PadError> {
        self.with(|p| {
            Ok(PadInfo {
                pad_id: p.pad_id().to_vec(),
                pad_tag: p.pad_tag().to_vec(),
                role: p.role().into(),
                entropy_grade: p.entropy_grade().into(),
                total_len: p.total_len(),
                state_version: p.state_version(),
                rollback_detected: p.rollback_detected(),
                retired: p.is_retired(),
                pending_controls: p.pending_control_count() as u32,
                slab_count: p.slab_count(),
                device: p.device(),
            })
        })
    }

    /// Seals text in a `T_*` envelope (SPEC-v0 2.6). The pad range is reserved durably
    /// before the call returns: a lost envelope is lost pad, never reused pad.
    pub fn encrypt_text(&self, text: String) -> Result<Vec<u8>, PadError> {
        let text = Zeroizing::new(text.into_bytes());
        self.with(|p| p.encrypt_text(&text))
    }

    /// Seals a whole file in one `B_*` envelope (pad-protected mode, SPEC-v0 2.9).
    pub fn encrypt_attachment(&self, data: Vec<u8>) -> Result<Vec<u8>, PadError> {
        let data = Zeroizing::new(data);
        self.with(|p| p.encrypt_attachment(&data))
    }

    /// Signal-only above 16 MiB or when the bulk region lacks room.
    pub fn recommend_attachment_mode(&self, len: u64) -> Result<AttachmentMode, PadError> {
        self.with(|p| {
            Ok(match p.recommend_attachment_mode(len) {
                otp::AttachmentMode::PadProtected => AttachmentMode::PadProtected,
                otp::AttachmentMode::SignalOnly => AttachmentMode::SignalOnly,
            })
        })
    }

    /// Opens an envelope (SPEC-v0 2.7). `Replay` for a duplicate; `AuthFailed` counts the
    /// failure; `Dropped` consumed an authentic but unusable envelope.
    pub fn decrypt(&self, envelope: Vec<u8>) -> Result<DecryptedMessage, PadError> {
        self.with(|p| decrypted(p.decrypt(&envelope)?))
    }

    /// [`decrypt`](Self::decrypt), crash-safe: `keeper.keep` gets the opened message before
    /// the pad range is marked consumed. Store the plaintext durably there and return `true`.
    /// `false` leaves the pad state unchanged and fails the call with `Io` (try again later).
    /// A kill after `keep` and before the state write leaves the range unconsumed: the next
    /// call opens the same envelope and calls `keep` again (make it idempotent).
    pub fn decrypt_kept(
        &self,
        envelope: Vec<u8>,
        keeper: Box<dyn DecryptKeeper>,
    ) -> Result<DecryptedMessage, PadError> {
        self.with(|p| {
            let received = p.decrypt_then(&envelope, |r| {
                if keeper.keep(decrypted(r.clone())?) {
                    Ok(())
                } else {
                    Err(otp::Error::Io(
                        "the app did not keep the opened message".into(),
                    ))
                }
            })?;
            decrypted(received)
        })
    }

    /// [`decrypt`](Self::decrypt) with the envelope's origin (SPEC-v0 2.10).
    /// `from_own_device`: it came from this user's own account (a Signal sent transcript of
    /// another linked device), not from the peer. Pass what Signal authenticated; the pad
    /// alone cannot tell the parties apart. Returns who sent it.
    pub fn decrypt_from(
        &self,
        envelope: Vec<u8>,
        from_own_device: bool,
    ) -> Result<OpenedMessage, PadError> {
        self.with(|p| opened(p.decrypt_from(&envelope, from_own_device, |_| Ok(()))?))
    }

    /// [`decrypt_from`](Self::decrypt_from), crash-safe as [`decrypt_kept`](Self::decrypt_kept).
    pub fn decrypt_from_kept(
        &self,
        envelope: Vec<u8>,
        from_own_device: bool,
        keeper: Box<dyn DecryptKeeper>,
    ) -> Result<OpenedMessage, PadError> {
        self.with(|p| {
            let o = p.decrypt_from(&envelope, from_own_device, |r| {
                if keeper.keep(decrypted(r.clone())?) {
                    Ok(())
                } else {
                    Err(otp::Error::Io(
                        "the app did not keep the opened message".into(),
                    ))
                }
            })?;
            opened(o)
        })
    }

    /// Who sent an envelope, without opening it or changing state (the checks of
    /// [`decrypt_from`](Self::decrypt_from) before the MAC). Takes the envelope or at least
    /// its first 33 bytes.
    pub fn envelope_sender(
        &self,
        envelope: Vec<u8>,
        from_own_device: bool,
    ) -> Result<EnvelopeSender, PadError> {
        self.with(|p| {
            let (own_party, device) = p.envelope_sender(&envelope, from_own_device)?;
            Ok(EnvelopeSender { own_party, device })
        })
    }

    /// One `ACK` per peer lane received from (each unsplit region, each entry of a split
    /// region, each peer slab). Use it for the launch `ACK`s once a peer has linked devices.
    pub fn encrypt_acks(&self) -> Result<Vec<Vec<u8>>, PadError> {
        self.with(|p| p.encrypt_acks())
    }

    /// This copy's device number, both parties' split tables and (primary) linked devices.
    pub fn device_info(&self) -> Result<DeviceInfo, PadError> {
        self.with(|p| {
            let d = p.device_info();
            Ok(DeviceInfo {
                device: d.device,
                assignments: d
                    .assignments
                    .into_iter()
                    .filter_map(|a| {
                        Some(Assignment {
                            region: RegionId::from_code(a.region)?,
                            own_party: a.own_party,
                            device: a.device,
                            ks_start: a.ks_start,
                            ks_end: a.ks_end,
                            ctr_lo: a.ctr_lo,
                            ctr_hi: a.ctr_hi,
                            revoked: a.revoked,
                            remaining: a.remaining,
                        })
                    })
                    .collect(),
                linked: d
                    .linked
                    .into_iter()
                    .map(|l| LinkedDevice {
                        device: l.device,
                        exported: l.exported,
                        revoked: l.revoked,
                    })
                    .collect(),
            })
        })
    }

    /// Primary only: assigns a new linked device `share_percent` % (1..=90) of the remaining
    /// text, bulk and control pad (`SPLIT`, queued: send `take_pending_controls()`). Then
    /// make its copy with `send_device_qr` / `send_device_code` / `write_device_courier`.
    /// Returns the device number.
    pub fn add_device(&self, share_percent: u8) -> Result<u32, PadError> {
        self.with(|p| p.add_device(share_percent))
    }

    /// Primary only: unlinks device `device`. Returns the `REVOKE` envelopes (and anything
    /// else queued) to send. A device whose copy left this phone keeps only what this phone
    /// has seen from it; its other in-flight messages are lost, never reused.
    pub fn revoke_device(&self, device: u32) -> Result<Vec<Vec<u8>>, PadError> {
        self.with(|p| p.revoke_device(device))
    }

    /// Linked device only: stops sending for good and returns a `RELEASE` envelope. Send it
    /// so that it reaches the user's own devices; the primary gives the unused rest back to
    /// itself. Shred this pad after it is sent.
    pub fn release(&self) -> Result<Vec<u8>, PadError> {
        self.with(|p| p.release())
    }

    /// `ACK` for a peer region (not `Reserve`; use `encrypt_slab_ack`).
    pub fn encrypt_ack(&self, region: RegionId) -> Result<Vec<u8>, PadError> {
        self.with(|p| p.encrypt_ack(region.code()))
    }

    /// `ACK` for one peer-owned `RES` slab.
    pub fn encrypt_slab_ack(&self, slab_index: u32) -> Result<Vec<u8>, PadError> {
        self.with(|p| p.encrypt_slab_ack(slab_index))
    }

    /// `LOW` for one of my regions (asks the peer for a gift).
    pub fn encrypt_low(&self, region: RegionId) -> Result<Vec<u8>, PadError> {
        self.with(|p| p.encrypt_low(region.code()))
    }

    /// Gifts a `RES` slab; returns every queued control envelope to send, in order.
    pub fn gift_slab(&self, slab_index: u32, new_owner: Role) -> Result<Vec<Vec<u8>>, PadError> {
        self.with(|p| p.gift_slab(slab_index, new_owner.into()))
    }

    /// Queued control envelopes (`EPOCH` after a rollback, unsent `GIFT`s). Send them all.
    pub fn take_pending_controls(&self) -> Result<Vec<Vec<u8>>, PadError> {
        self.with(|p| p.take_pending_controls())
    }

    /// Sends `RETIRE` and stops sending. Call `shred()` after it is delivered.
    pub fn retire(&self) -> Result<Vec<u8>, PadError> {
        self.with(|p| p.retire())
    }

    /// Shreds the pad: deletes its files and destroys its wrap keys. The object is closed.
    /// Named `shred`, not `destroy`: UniFFI's Kotlin objects already have `destroy()` (Disposable),
    /// and the generated class did not compile with both.
    pub fn shred(&self) -> Result<(), PadError> {
        let pad = lock(&self.inner)?.take().ok_or(PadError::Closed)?;
        pad.destroy().map_err(Into::into)
    }

    /// Seals the file at `input_path` (at most 16 MiB) as one pad-protected `B_*` envelope
    /// written to `output_path` (through `<output_path>.part`). The envelope carries
    /// `content_type` and `file_name` (each at most 255 bytes of UTF-8) inside the
    /// encryption. Send the output as a Signal attachment with [`carrier_attachment`]'s
    /// content type and file name. Reads one 64 KiB unit at a time.
    pub fn encrypt_file(
        &self,
        input_path: String,
        output_path: String,
        content_type: String,
        file_name: String,
    ) -> Result<SealedFile, PadError> {
        let mut g = lock(&self.inner)?;
        let pad = g.as_mut().ok_or(PadError::Closed)?;
        crate::file::encrypt_file(pad, &input_path, &output_path, &content_type, &file_name)
    }

    /// Opens a carrier attachment (a `B_*` envelope file at `input_path`) into
    /// `output_path` (through `<output_path>.part`, removed on any error). Returns the
    /// file's own content type and name. Never use `file_name` as a path without cleaning
    /// it. The output is plaintext: put it in app-private storage and delete it after use.
    pub fn decrypt_file(
        &self,
        input_path: String,
        output_path: String,
    ) -> Result<OpenedFile, PadError> {
        let mut g = lock(&self.inner)?;
        let pad = g.as_mut().ok_or(PadError::Closed)?;
        crate::file::decrypt_file(pad, &input_path, &output_path)
    }

    /// [`decrypt_file`](Self::decrypt_file), crash-safe: the output is fsynced and renamed
    /// into place, then `keeper.keep` is called, and only then is the pad range marked
    /// consumed. `false` from `keep` removes the output, leaves the pad state unchanged and
    /// fails the call with `Io`. Once `keep` returned `true` the output belongs to the app:
    /// it stays even if the state write then fails. A kill after `keep` and before the state
    /// write leaves the range unconsumed: the next call opens the envelope again.
    pub fn decrypt_file_kept(
        &self,
        input_path: String,
        output_path: String,
        keeper: Box<dyn FileKeeper>,
    ) -> Result<OpenedFile, PadError> {
        let mut g = lock(&self.inner)?;
        let pad = g.as_mut().ok_or(PadError::Closed)?;
        crate::file::decrypt_file_kept(pad, &input_path, &output_path, false, &|f| {
            keeper.keep(f.clone())
        })
    }

    /// [`decrypt_file_kept`](Self::decrypt_file_kept) with the envelope's origin (see
    /// [`decrypt_from`](Self::decrypt_from)); `OpenedFile` names the sender.
    pub fn decrypt_file_from_kept(
        &self,
        input_path: String,
        output_path: String,
        from_own_device: bool,
        keeper: Box<dyn FileKeeper>,
    ) -> Result<OpenedFile, PadError> {
        let mut g = lock(&self.inner)?;
        let pad = g.as_mut().ok_or(PadError::Closed)?;
        crate::file::decrypt_file_kept(pad, &input_path, &output_path, from_own_device, &|f| {
            keeper.keep(f.clone())
        })
    }

    /// The automatic `LOW` view of each of my regions (text, bulk, control).
    pub fn low_status(&self) -> Result<Vec<LowStatus>, PadError> {
        self.with(|p| {
            Ok(p.low_status()
                .into_iter()
                .filter_map(|s| {
                    Some(LowStatus {
                        region: RegionId::from_code(s.region)?,
                        remaining: s.remaining,
                        capacity: s.capacity,
                        messages_left: s.messages_left,
                        low: s.low,
                        due: s.due,
                    })
                })
                .collect())
        })
    }

    /// True when control envelopes are due: queued ones (`EPOCH`, `GIFT`) or a `LOW`.
    /// Cheap; call it after each send and receive and on launch.
    pub fn controls_pending(&self) -> Result<bool, PadError> {
        self.with(|p| Ok(p.controls_pending()))
    }

    /// Every control envelope to send now, in order: the queued ones, then a `LOW` for each
    /// region where one is due. Send each as an inline Vernam message.
    pub fn take_due_controls(&self) -> Result<Vec<Vec<u8>>, PadError> {
        self.with(|p| p.take_due_controls())
    }

    pub fn budget(&self) -> Result<PadBudget, PadError> {
        self.with(|p| {
            let b = p.budget();
            Ok(PadBudget {
                regions: b
                    .regions
                    .into_iter()
                    .filter_map(|r| {
                        Some(RegionBudget {
                            region: RegionId::from_code(r.region)?,
                            mine: r.mine,
                            len: r.len,
                            remaining: r.remaining,
                            messages_left: r.messages_left,
                        })
                    })
                    .collect(),
                owned_slabs: b.owned_slabs,
                slab_bytes_remaining: b.slab_bytes_remaining,
                text_messages_left: b.text_messages_left,
                bulk_bytes_remaining: b.bulk_bytes_remaining,
            })
        })
    }
}

// ---- PendingPad ------------------------------------------------------------------

/// The verify code both screens show after a transfer (SPEC-v0 5).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct VerifyCode {
    /// Four BIP-39 words.
    pub words: Vec<String>,
    /// The same 48-bit value as 12 digits in groups (`1234 5678 9012`).
    pub digits: String,
}

/// A transferred pad, on disk but not yet trusted. Show `verify()` on both screens; call
/// `confirm()` only when both devices finished without error and the users say the codes
/// match, else `discard()`.
///
/// The files are in the pad directory already. After a crash before `confirm()`, the app
/// must treat a directory it never confirmed as unconfirmed (open it and `shred()`).
#[derive(uniffi::Object)]
pub struct PendingPad {
    inner: Mutex<Option<otp::Pad>>,
    verify: VerifyCode,
    pad_id: [u8; 16],
    total_len: u64,
    grade: otp::EntropyGrade,
    route: Option<crate::transfer::TransferRoute>,
}

impl PendingPad {
    pub(crate) fn new(
        pad: otp::Pad,
        verify: VerifyCode,
        route: Option<crate::transfer::TransferRoute>,
    ) -> Arc<Self> {
        Arc::new(PendingPad {
            pad_id: pad.pad_id(),
            total_len: pad.total_len(),
            grade: pad.entropy_grade(),
            inner: Mutex::new(Some(pad)),
            verify,
            route,
        })
    }
}

#[uniffi::export]
impl PendingPad {
    pub fn verify(&self) -> VerifyCode {
        self.verify.clone()
    }

    pub fn pad_id(&self) -> Vec<u8> {
        self.pad_id.to_vec()
    }

    pub fn total_len(&self) -> u64 {
        self.total_len
    }

    pub fn entropy_grade(&self) -> EntropyGrade {
        self.grade.into()
    }

    /// The TCP connection the pad came over (`None` for a courier file). The app labels a
    /// transfer "wired" only when `local_address` belongs to a wired or USB interface
    /// (SPEC-v0 5.12); the scope alone does not prove a cable.
    pub fn route(&self) -> Option<crate::transfer::TransferRoute> {
        self.route.clone()
    }

    /// The users compared the codes and they match: the pad is ready to use.
    pub fn confirm(&self) -> Result<Arc<VernamPad>, PadError> {
        let pad = lock(&self.inner)?.take().ok_or(PadError::Closed)?;
        Ok(VernamPad::wrap(pad))
    }

    /// The codes differ, the peer failed, or the user cancelled: shred the pad.
    pub fn discard(&self) -> Result<(), PadError> {
        let pad = lock(&self.inner)?.take().ok_or(PadError::Closed)?;
        pad.destroy().map_err(Into::into)
    }
}
