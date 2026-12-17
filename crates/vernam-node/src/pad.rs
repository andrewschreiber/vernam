// SPDX-License-Identifier: AGPL-3.0-only
//! Pads (SPEC-v0 section 2, linked devices 2.10) over `vernam_ffi::VernamPad`.

use std::sync::Arc;

use napi::bindgen_prelude::*;
use napi::threadsafe_function::{ThreadsafeFunction, ThreadsafeFunctionCallMode};
use napi::Status;
use napi_derive::napi;
use vernam_ffi::pad as fp;
use vernam_ffi::PadError;

use crate::vault::KeyVault;
use crate::{from_num, js_err, num, ok, pad_err, Job};

type Tsfn<A, R> = ThreadsafeFunction<A, R, A, Status, false, true>;

fn grade_name(g: fp::EntropyGrade) -> String {
    format!("{g:?}")
}

fn grade_from(s: &str) -> Result<fp::EntropyGrade> {
    Ok(match s {
        "PhysicalTrng" => fp::EntropyGrade::PhysicalTrng,
        "TrngXorCsprng" => fp::EntropyGrade::TrngXorCsprng,
        "CsprngOnly" => fp::EntropyGrade::CsprngOnly,
        _ => {
            return Err(js_err(
                "grade must be PhysicalTrng, TrngXorCsprng or CsprngOnly".into(),
            ))
        }
    })
}

fn region_from(s: &str) -> Result<fp::RegionId> {
    use fp::RegionId as R;
    Ok(match s {
        "TextIr" => R::TextIr,
        "TextRi" => R::TextRi,
        "BulkIr" => R::BulkIr,
        "BulkRi" => R::BulkRi,
        "ControlIr" => R::ControlIr,
        "ControlRi" => R::ControlRi,
        "Reserve" => R::Reserve,
        _ => return Err(js_err(format!("unknown region {s}"))),
    })
}

fn region_name(r: fp::RegionId) -> String {
    format!("{r:?}")
}

/// The bytes a new pad is made from (single use, zeroized when used).
#[napi]
pub struct PadSource {
    pub(crate) inner: Arc<fp::PadSource>,
}

#[napi]
impl PadSource {
    /// Bytes from an external source; the caller vouches for `grade`.
    #[napi(factory)]
    pub fn from_bytes(data: Buffer, grade: String) -> Result<Self> {
        Ok(PadSource {
            inner: fp::PadSource::from_bytes(data.to_vec(), grade_from(&grade)?),
        })
    }

    /// `len` bytes from the OS CSPRNG (grade `CsprngOnly`: never called a one-time pad).
    #[napi(factory)]
    pub fn csprng(len: f64) -> Result<Self> {
        let len = from_num(len, "len")?;
        Ok(PadSource {
            inner: fp::PadSource::csprng(len).map_err(|e| js_err(pad_err(e)))?,
        })
    }
}

#[napi(object)]
pub struct PadInfo {
    pub pad_id: Buffer,
    pub pad_tag: Buffer,
    /// `I` or `R`.
    pub role: String,
    pub entropy_grade: String,
    pub total_len: f64,
    pub state_version: f64,
    pub rollback_detected: bool,
    pub retired: bool,
    pub pending_controls: u32,
    pub slab_count: u32,
    /// 0 = the primary (the phone); a linked device's number otherwise.
    pub device: u32,
}

/// A control message (SPEC-v0 2.8, 2.10). `type` names it; only its own fields are set.
#[napi(object)]
pub struct Control {
    /// `Ack`, `Gift`, `Epoch`, `Low`, `Retire`, `Split`, `Revoke`, `Release`, `SubEpoch`.
    pub r#type: String,
    pub region: Option<u32>,
    pub highest_offset: Option<f64>,
    pub epoch: Option<u32>,
    pub slab_index: Option<u32>,
    pub new_owner: Option<String>,
    pub new_epoch: Option<u32>,
    pub new_cursor: Option<f64>,
    pub new_counter: Option<f64>,
    pub remaining: Option<f64>,
    pub device: Option<u32>,
    pub a: Option<f64>,
    pub b: Option<f64>,
    pub c0: Option<f64>,
    pub c1: Option<f64>,
    pub final_cursor: Option<f64>,
    pub final_counter: Option<f64>,
    pub reclaim: Option<bool>,
    pub cursors: Option<Vec<f64>>,
    pub counters: Option<Vec<f64>>,
}

fn control(m: fp::ControlMessage) -> Control {
    use fp::ControlMessage as C;
    let mut c = Control {
        r#type: String::new(),
        region: None,
        highest_offset: None,
        epoch: None,
        slab_index: None,
        new_owner: None,
        new_epoch: None,
        new_cursor: None,
        new_counter: None,
        remaining: None,
        device: None,
        a: None,
        b: None,
        c0: None,
        c1: None,
        final_cursor: None,
        final_counter: None,
        reclaim: None,
        cursors: None,
        counters: None,
    };
    let r = |v: u8| Some(u32::from(v));
    match m {
        C::Ack {
            region,
            highest_offset,
            epoch,
        } => {
            (c.r#type, c.region, c.highest_offset, c.epoch) = (
                "Ack".into(),
                r(region),
                Some(num(highest_offset)),
                Some(epoch),
            )
        }
        C::Gift {
            slab_index,
            new_owner,
        } => {
            (c.r#type, c.slab_index, c.new_owner) = (
                "Gift".into(),
                Some(slab_index),
                Some(format!("{new_owner:?}")),
            )
        }
        C::Epoch {
            region,
            new_epoch,
            new_cursor,
            new_counter,
        } => {
            (c.r#type, c.region, c.new_epoch) = ("Epoch".into(), r(region), Some(new_epoch));
            (c.new_cursor, c.new_counter) = (Some(num(new_cursor)), Some(num(new_counter)));
        }
        C::Low { region, remaining } => {
            (c.r#type, c.region, c.remaining) = ("Low".into(), r(region), Some(num(remaining)))
        }
        C::Retire => c.r#type = "Retire".into(),
        C::Split {
            region,
            device,
            a,
            b,
            c0,
            c1,
        } => {
            (c.r#type, c.region, c.device) = ("Split".into(), r(region), Some(device));
            (c.a, c.b, c.c0, c.c1) = (Some(num(a)), Some(num(b)), Some(num(c0)), Some(num(c1)));
        }
        C::Revoke {
            region,
            a,
            final_cursor,
            final_counter,
            reclaim,
        } => {
            (c.r#type, c.region, c.a, c.reclaim) =
                ("Revoke".into(), r(region), Some(num(a)), Some(reclaim));
            (c.final_cursor, c.final_counter) = (Some(num(final_cursor)), Some(num(final_counter)));
        }
        C::Release { cursors, counters } => {
            c.r#type = "Release".into();
            c.cursors = Some(cursors.into_iter().map(num).collect());
            c.counters = Some(counters.into_iter().map(num).collect());
        }
        C::SubEpoch {
            region,
            a,
            new_epoch,
            new_cursor,
            new_counter,
        } => {
            (c.r#type, c.region, c.a, c.new_epoch) =
                ("SubEpoch".into(), r(region), Some(num(a)), Some(new_epoch));
            (c.new_cursor, c.new_counter) = (Some(num(new_cursor)), Some(num(new_counter)));
        }
    }
    c
}

/// A decrypted envelope. `kind` is `text`, `attachment` or `control`.
#[napi(object)]
pub struct Opened {
    pub kind: String,
    pub text: Option<String>,
    pub data: Option<Buffer>,
    pub control: Option<Control>,
    /// The control showed that our state was rolled back: send `takePendingControls()` now.
    pub rollback_detected: Option<bool>,
    /// Another device of this user's own account sent it (a Signal sent transcript).
    pub own_party: bool,
    /// The sending device: 0 = that party's primary.
    pub sender_device: u32,
}

fn opened_msg(m: fp::DecryptedMessage, own_party: bool, sender_device: u32) -> Opened {
    let mut o = Opened {
        kind: String::new(),
        text: None,
        data: None,
        control: None,
        rollback_detected: None,
        own_party,
        sender_device,
    };
    match m {
        fp::DecryptedMessage::Text { text } => (o.kind, o.text) = ("text".into(), Some(text)),
        fp::DecryptedMessage::Attachment { data } => {
            (o.kind, o.data) = ("attachment".into(), Some(data.into()))
        }
        fp::DecryptedMessage::Control {
            message,
            rollback_detected,
        } => {
            (o.kind, o.control, o.rollback_detected) = (
                "control".into(),
                Some(control(message)),
                Some(rollback_detected),
            )
        }
    }
    o
}

fn opened(o: fp::OpenedMessage) -> Result<Opened> {
    Ok(opened_msg(o.message, o.own_party, o.sender_device))
}

#[napi(object)]
pub struct SealedFile {
    pub envelope_len: f64,
    pub entropy_grade: String,
    /// Send the output as a Signal attachment with these fields.
    pub carrier: crate::CarrierAttachment,
}

#[napi(object)]
pub struct OpenedFile {
    /// The sender's content type and file name (may be empty; the name is not a safe path).
    pub content_type: String,
    pub file_name: String,
    pub len: f64,
    pub entropy_grade: String,
    pub own_party: bool,
    pub sender_device: u32,
}

fn opened_file(f: vernam_ffi::file::OpenedFile) -> OpenedFile {
    OpenedFile {
        content_type: f.content_type,
        file_name: f.file_name,
        len: num(f.len),
        entropy_grade: grade_name(f.entropy_grade),
        own_party: f.own_party,
        sender_device: f.sender_device,
    }
}

#[napi(object)]
pub struct RegionBudget {
    pub region: String,
    /// This device sends from it (its own entries on a split region).
    pub mine: bool,
    pub len: f64,
    pub remaining: f64,
    pub messages_left: f64,
}

#[napi(object)]
pub struct PadBudget {
    pub regions: Vec<RegionBudget>,
    pub owned_slabs: u32,
    pub slab_bytes_remaining: f64,
    pub text_messages_left: f64,
    pub bulk_bytes_remaining: f64,
}

#[napi(object)]
pub struct Assignment {
    pub region: String,
    pub own_party: bool,
    pub device: u32,
    pub ks_start: f64,
    pub ks_end: f64,
    pub ctr_lo: f64,
    pub ctr_hi: f64,
    pub revoked: bool,
    pub remaining: f64,
}

#[napi(object)]
pub struct LinkedDevice {
    pub device: u32,
    pub exported: bool,
    pub revoked: bool,
}

#[napi(object)]
pub struct DeviceInfo {
    pub device: u32,
    pub assignments: Vec<Assignment>,
    pub linked: Vec<LinkedDevice>,
}

fn buffers(v: Vec<Vec<u8>>) -> Result<Vec<Buffer>> {
    Ok(v.into_iter().map(Buffer::from).collect())
}

fn buffer(v: Vec<u8>) -> Result<Buffer> {
    Ok(v.into())
}

/// `keep` for a decrypt: a JS function `(opened) => boolean`, run before the pad range is
/// consumed (store the plaintext there).
struct Keeper(Tsfn<Opened, bool>);

impl Keeper {
    fn keep(&self, o: Opened) -> bool {
        let (tx, rx) = std::sync::mpsc::channel();
        let s =
            self.0
                .call_with_return_value(o, ThreadsafeFunctionCallMode::Blocking, move |r, _| {
                    let _ = tx.send(r.unwrap_or(false));
                    Ok(())
                });
        s == Status::Ok && rx.recv().unwrap_or(false)
    }
}

struct MsgKeeper {
    k: Keeper,
    own: bool,
    device: u32,
}

impl fp::DecryptKeeper for MsgKeeper {
    fn keep(&self, message: fp::DecryptedMessage) -> bool {
        self.k.keep(opened_msg(message, self.own, self.device))
    }
}

/// The file keeper: the opened file is complete and durable at the output path.
struct FileKeep(Option<Tsfn<OpenedFile, bool>>);

impl fp::FileKeeper for FileKeep {
    fn keep(&self, file: vernam_ffi::file::OpenedFile) -> bool {
        let Some(f) = &self.0 else { return true };
        let (tx, rx) = std::sync::mpsc::channel();
        let s = f.call_with_return_value(
            opened_file(file),
            ThreadsafeFunctionCallMode::Blocking,
            move |r, _| {
                let _ = tx.send(r.unwrap_or(false));
                Ok(())
            },
        );
        s == Status::Ok && rx.recv().unwrap_or(false)
    }
}

/// One open pad. Every method returns a `Promise` (it may wait for the pad's lock or the
/// key vault).
#[napi]
pub struct VernamPad {
    pub(crate) inner: Arc<fp::VernamPad>,
}

impl VernamPad {
    fn job<T: Send + 'static, J: ToNapiValue + TypeName>(
        &self,
        f: impl FnOnce(&fp::VernamPad) -> std::result::Result<T, PadError> + Send + 'static,
        conv: fn(T) -> Result<J>,
    ) -> AsyncTask<Job<T, J>> {
        let p = self.inner.clone();
        Job::new(move || f(&p).map_err(pad_err), conv)
    }
}

fn wrap(p: Arc<fp::VernamPad>) -> Result<VernamPad> {
    Ok(VernamPad { inner: p })
}

#[napi]
impl VernamPad {
    /// Opens the pad stored in `dir` (exclude `dir` from backups).
    #[napi]
    pub fn open(dir: String, vault: &KeyVault) -> AsyncTask<Job<Arc<fp::VernamPad>, VernamPad>> {
        let v = vault.inner.clone();
        Job::new(move || fp::VernamPad::open(dir, v).map_err(pad_err), wrap)
    }

    /// Creates a pad in `dir` from `source` (consumed). For tests and tools: a Desktop gets
    /// its pad from its phone (`TransferListener.receiveDeviceQr` and friends).
    #[napi]
    pub fn create(
        dir: String,
        pad_id: Buffer,
        source: &PadSource,
        my_identity: Buffer,
        peer_identity: Buffer,
        vault: &KeyVault,
    ) -> AsyncTask<Job<Arc<fp::VernamPad>, VernamPad>> {
        let (s, v) = (source.inner.clone(), vault.inner.clone());
        let (id, me, peer) = (
            pad_id.to_vec(),
            my_identity.to_vec(),
            peer_identity.to_vec(),
        );
        Job::new(
            move || fp::VernamPad::create(dir, id, s, me, peer, v).map_err(pad_err),
            wrap,
        )
    }

    #[napi]
    pub fn info(&self) -> AsyncTask<Job<fp::PadInfo, PadInfo>> {
        self.job(
            |p| p.info(),
            |i| {
                Ok(PadInfo {
                    pad_id: i.pad_id.into(),
                    pad_tag: i.pad_tag.into(),
                    role: format!("{:?}", i.role),
                    entropy_grade: grade_name(i.entropy_grade),
                    total_len: num(i.total_len),
                    state_version: num(i.state_version),
                    rollback_detected: i.rollback_detected,
                    retired: i.retired,
                    pending_controls: i.pending_controls,
                    slab_count: i.slab_count,
                    device: i.device,
                })
            },
        )
    }

    /// Seals text in a `T_*` envelope; send it in `DataMessage` field 22094 (SPEC-v0 3).
    #[napi]
    pub fn encrypt_text(&self, text: String) -> AsyncTask<Job<Vec<u8>, Buffer>> {
        self.job(move |p| p.encrypt_text(text), buffer)
    }

    /// Opens an envelope. `fromOwnDevice`: Signal delivered it from this user's own account
    /// (a sent transcript of the phone or another linked device), not from the peer. `keep`
    /// (optional, synchronous) gets the message before the pad range is consumed: store it
    /// and return `true`; `false` leaves the pad unchanged and rejects with `PadError::Io`.
    #[napi]
    pub fn decrypt(
        &self,
        envelope: Buffer,
        from_own_device: Option<bool>,
        keep: Option<Tsfn<Opened, bool>>,
    ) -> Result<AsyncTask<Job<fp::OpenedMessage, Opened>>> {
        let (env, own) = (envelope.to_vec(), from_own_device.unwrap_or(false));
        let p = self.inner.clone();
        let Some(keep) = keep else {
            return Ok(Job::new(
                move || p.decrypt_from(env, own).map_err(pad_err),
                opened,
            ));
        };
        Ok(Job::new(
            move || {
                // Who sent it, so the keeper sees the origin; the open checks it again.
                let s = p.envelope_sender(env.clone(), own).map_err(pad_err)?;
                let k = MsgKeeper {
                    k: Keeper(keep),
                    own: s.own_party,
                    device: s.device,
                };
                p.decrypt_from_kept(env, own, Box::new(k)).map_err(pad_err)
            },
            opened,
        ))
    }

    /// Seals the file at `inputPath` (at most 16 MiB) as one pad-protected `B_*` envelope at
    /// `outputPath`. Send the output with `carrier`'s content type and file name.
    #[napi]
    pub fn encrypt_file(
        &self,
        input_path: String,
        output_path: String,
        content_type: String,
        file_name: String,
    ) -> AsyncTask<Job<vernam_ffi::file::SealedFile, SealedFile>> {
        self.job(
            move |p| p.encrypt_file(input_path, output_path, content_type, file_name),
            |s| {
                Ok(SealedFile {
                    envelope_len: num(s.envelope_len),
                    entropy_grade: grade_name(s.entropy_grade),
                    carrier: crate::CarrierAttachment {
                        content_type: s.carrier.content_type,
                        file_name: s.carrier.file_name,
                    },
                })
            },
        )
    }

    /// Opens a carrier attachment file into `outputPath` (plaintext: app-private, delete
    /// after use). `keep` (optional, synchronous) runs once the output is durable and before
    /// the pad range is consumed.
    #[napi]
    pub fn decrypt_file(
        &self,
        input_path: String,
        output_path: String,
        from_own_device: Option<bool>,
        keep: Option<Tsfn<OpenedFile, bool>>,
    ) -> AsyncTask<Job<vernam_ffi::file::OpenedFile, OpenedFile>> {
        let own = from_own_device.unwrap_or(false);
        let k = FileKeep(keep);
        self.job(
            move |p| p.decrypt_file_from_kept(input_path, output_path, own, Box::new(k)),
            |f| Ok(opened_file(f)),
        )
    }

    /// `ACK` for one peer region (`TextRi`, ...); see `encryptAcks` for every peer lane.
    #[napi]
    pub fn encrypt_ack(&self, region: String) -> Result<AsyncTask<Job<Vec<u8>, Buffer>>> {
        let r = region_from(&region)?;
        Ok(self.job(move |p| p.encrypt_ack(r), buffer))
    }

    /// One `ACK` per peer lane received from (send on launch).
    #[napi]
    pub fn encrypt_acks(&self) -> AsyncTask<Job<Vec<Vec<u8>>, Vec<Buffer>>> {
        self.job(|p| p.encrypt_acks(), buffers)
    }

    /// Queued control envelopes (`EPOCH`, `SPLIT`, `REVOKE`, ...). Send them all.
    #[napi]
    pub fn take_pending_controls(&self) -> AsyncTask<Job<Vec<Vec<u8>>, Vec<Buffer>>> {
        self.job(|p| p.take_pending_controls(), buffers)
    }

    /// Queued controls plus a due `LOW` per region. Call after each send and receive.
    #[napi]
    pub fn take_due_controls(&self) -> AsyncTask<Job<Vec<Vec<u8>>, Vec<Buffer>>> {
        self.job(|p| p.take_due_controls(), buffers)
    }

    #[napi]
    pub fn controls_pending(&self) -> AsyncTask<Job<bool, bool>> {
        self.job(|p| p.controls_pending(), ok)
    }

    /// `PadProtected` or `SignalOnly` for an attachment of `len` bytes.
    #[napi]
    pub fn recommend_attachment_mode(
        &self,
        len: f64,
    ) -> Result<AsyncTask<Job<fp::AttachmentMode, String>>> {
        let len = from_num(len, "len")?;
        Ok(self.job(
            move |p| p.recommend_attachment_mode(len),
            |m| Ok(format!("{m:?}")),
        ))
    }

    #[napi]
    pub fn budget(&self) -> AsyncTask<Job<fp::PadBudget, PadBudget>> {
        self.job(
            |p| p.budget(),
            |b| {
                Ok(PadBudget {
                    regions: b
                        .regions
                        .into_iter()
                        .map(|r| RegionBudget {
                            region: region_name(r.region),
                            mine: r.mine,
                            len: num(r.len),
                            remaining: num(r.remaining),
                            messages_left: num(r.messages_left),
                        })
                        .collect(),
                    owned_slabs: b.owned_slabs,
                    slab_bytes_remaining: num(b.slab_bytes_remaining),
                    text_messages_left: num(b.text_messages_left),
                    bulk_bytes_remaining: num(b.bulk_bytes_remaining),
                })
            },
        )
    }

    /// This copy's device number and both parties' split tables (SPEC-v0 2.10).
    #[napi]
    pub fn device_info(&self) -> AsyncTask<Job<fp::DeviceInfo, DeviceInfo>> {
        self.job(
            |p| p.device_info(),
            |d| {
                Ok(DeviceInfo {
                    device: d.device,
                    assignments: d
                        .assignments
                        .into_iter()
                        .map(|a| Assignment {
                            region: region_name(a.region),
                            own_party: a.own_party,
                            device: a.device,
                            ks_start: num(a.ks_start),
                            ks_end: num(a.ks_end),
                            ctr_lo: num(a.ctr_lo),
                            ctr_hi: num(a.ctr_hi),
                            revoked: a.revoked,
                            remaining: num(a.remaining),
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
            },
        )
    }

    /// Linked device (Desktop) on unlink: stops sending for good and returns the `RELEASE`
    /// envelope; send it so it reaches the user's own devices, then `shred()`.
    #[napi]
    pub fn release(&self) -> AsyncTask<Job<Vec<u8>, Buffer>> {
        self.job(|p| p.release(), buffer)
    }

    /// Sends `RETIRE` and stops sending. Call `shred()` after it is delivered.
    #[napi]
    pub fn retire(&self) -> AsyncTask<Job<Vec<u8>, Buffer>> {
        self.job(|p| p.retire(), buffer)
    }

    /// Deletes the pad files and destroys their wrap keys. The object is closed.
    #[napi]
    pub fn shred(&self) -> AsyncTask<Job<(), ()>> {
        self.job(|p| p.shred(), ok)
    }
}
