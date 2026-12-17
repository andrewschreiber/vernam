// SPDX-License-Identifier: AGPL-3.0-only
//! Optical pad transfer (SPEC-v0 5.13), over `vernam-optical`: screen to camera, for any pair
//! of phones, iPhone to iPhone included.
//!
//! The sender shows frames; the receiver's camera reads them. The receiver shows small ACK
//! frames that the sender's camera reads ([`OpticalSender::on_camera_frame`]), or sends the
//! same bytes over a local link ([`OpticalReceiver::control_message`] →
//! [`OpticalSender::on_link_message`]): an ACK holds frame indexes, never pad bytes. **Pad
//! bytes never go over a radio.**
//!
//! Each side ends with a [`PendingPad`] (from `finish`), compared by the SPEC-v0 5.8 verify
//! code on both screens before `confirm()`, as with the other transfer modes.
//!
//! The app's loop, per display refresh (15-30 Hz), on a background thread:
//!
//! * Sender: show `next_frame(side_px)`; pass each camera frame to `on_camera_frame` (and
//!   each link message to `on_link_message`); stop when `status().phase` is `Complete`,
//!   then `finish(vault)`.
//! * Receiver: pass each camera frame to `on_camera_frame`; show `control_frame(side_px)`
//!   (or send `control_message()` over the link); when `Complete`, `finish()`.
//!
//! Camera at fixed focus and exposure, the sender's screen at full brightness, both phones
//! in a closed opaque box (the research 19 doc lists what the apps must build).
//!
//! **Re-pairing** (SPEC-v0 5.14): with `PadSetup.existing_pad` on both sides, the session is
//! keyed with bytes of that pad as well and the new pad carries a one-time tag (see
//! `transfer.rs`). A receiver with a wrong or missing existing pad fails with `ExistingPad`
//! when the metadata arrives; the sender then stays in `Meta`, so give it a timeout.

use std::sync::{Arc, Mutex};

use rand_core::OsRng;
use vernam_optical as vo;
use vernam_otp as otp;
use zeroize::Zeroizing;

use crate::error::TransferError;
use crate::lock;
use crate::pad::{
    create_pad, create_pad_writer, holds_pad, unix_now, NewPad, PadSource, PendingPad, VerifyCode,
};
use crate::transfer::{confirm_repair, resolve_repair, sender_repair, IncomingPad, Meta, PadSetup};
use crate::vault::KeyVault;

/// The layout of a camera frame's bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum OpticalCameraFormat {
    /// Packed 8-bit RGB (`plane0`, `stride0` bytes per row).
    Rgb,
    /// Packed RGBA (Android `ARGB_8888` bitmaps are RGBA in memory).
    Rgba,
    /// Packed BGRA (iOS `kCVPixelFormatType_32BGRA`).
    Bgra,
    /// YUV 4:2:0 with separate U (`plane1`) and V (`plane2`) planes; `uv_pixel_stride` 1
    /// (I420) or 2 (Android `YUV_420_888` semi-planar).
    Yuv420Planar,
    /// Y in `plane0`, interleaved UV in `plane1` (iOS `420f` / `420v`).
    Nv12,
    /// Y in `plane0`, interleaved VU in `plane1`.
    Nv21,
}

/// One camera frame as the platform delivers it. The planes are copied in.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct OpticalCameraFrame {
    pub width: u32,
    pub height: u32,
    pub format: OpticalCameraFormat,
    /// Packed pixels, or the Y plane.
    pub plane0: Vec<u8>,
    /// Bytes per row of `plane0`.
    pub stride0: u32,
    /// U (`Yuv420Planar`) or interleaved chroma (`Nv12`, `Nv21`). Empty for packed formats.
    pub plane1: Vec<u8>,
    /// V (`Yuv420Planar` only). Empty otherwise.
    pub plane2: Vec<u8>,
    /// Bytes per row of the chroma planes.
    #[uniffi(default = 0)]
    pub uv_stride: u32,
    /// `Yuv420Planar` only: bytes between chroma samples (1 or 2).
    #[uniffi(default = 1)]
    pub uv_pixel_stride: u32,
    /// `true`: full-range YUV (iOS `420f`, Android camera output); `false`: video range.
    #[uniffi(default = true)]
    pub full_range: bool,
}

/// An image to show: 8-bit RGBA, `width * 4` bytes per row, opaque. Draw it 1:1 or scaled
/// by an integer with nearest-neighbour filtering, on black, at full brightness.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct OpticalImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl std::fmt::Debug for OpticalImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "OpticalImage({}x{})", self.width, self.height)
    }
}

/// Where an optical session is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum OpticalPhase {
    /// Sender shows the pairing frame; receiver looks for it.
    Pairing,
    /// Sender shows the (sealed) pad metadata; receiver shows its hello frame.
    Meta,
    /// Data frames and acknowledgements.
    Streaming,
    /// The pad is complete on this side; waiting for the other side's hash.
    Ending,
    /// Both hashes matched: show the verify code, then `finish`.
    Complete,
    Failed,
}

impl From<vo::Phase> for OpticalPhase {
    fn from(p: vo::Phase) -> Self {
        match p {
            vo::Phase::Pairing => OpticalPhase::Pairing,
            vo::Phase::Meta => OpticalPhase::Meta,
            vo::Phase::Streaming => OpticalPhase::Streaming,
            vo::Phase::Ending => OpticalPhase::Ending,
            vo::Phase::Complete => OpticalPhase::Complete,
            vo::Phase::Failed => OpticalPhase::Failed,
        }
    }
}

/// Progress for the UI.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct OpticalStatus {
    pub phase: OpticalPhase,
    /// Pad length in frames.
    pub target_frames: u64,
    /// Pad bytes per frame.
    pub frame_bytes: u32,
    /// Sender: data frames shown. Receiver: distinct data frames decoded.
    pub frames_seen: u64,
    /// Frames in the pad so far (both sides agree on them).
    pub frames_confirmed: u64,
    /// Frames the receiver missed; both sides skipped them.
    pub frames_lost: u64,
    /// The verify code, once known on this side.
    pub verify: Option<VerifyCode>,
}

fn status_of(s: vo::Status) -> OpticalStatus {
    OpticalStatus {
        phase: s.phase.into(),
        target_frames: s.target_frames,
        frame_bytes: s.payload_len as u32,
        frames_seen: s.frames_seen,
        frames_confirmed: s.frames_confirmed,
        frames_lost: s.frames_lost,
        verify: s.verify.map(|v| VerifyCode {
            words: v.words.iter().map(|w| w.to_string()).collect(),
            digits: v.digits_grouped(),
        }),
    }
}

/// Pad bytes one data frame carries (8 530 with the standard geometry).
#[uniffi::export]
pub fn optical_frame_bytes() -> u32 {
    vo::payload_len(vo::Geometry::DATA) as u32
}

/// The smallest optical pad, in frames: 16 MiB (the pad layout needs every region to hold a
/// whole 64 KiB chunk, about 13 MiB; research 19 targets 16-256 MiB).
#[uniffi::export]
pub fn optical_min_frames() -> u64 {
    (16u64 << 20).div_ceil(u64::from(optical_frame_bytes()))
}

/// Bytes a `PadSource` should hold for a pad of `target_frames` frames: the pad plus a
/// quarter for frames the receiver misses (those bytes are shown once, then discarded).
#[uniffi::export]
pub fn optical_source_bytes(target_frames: u64) -> u64 {
    let pad = target_frames.saturating_mul(u64::from(optical_frame_bytes()));
    pad.saturating_add(pad / 4)
        .saturating_add(64 * u64::from(optical_frame_bytes()))
}

/// The view of `f` the decoder reads, or an error for inconsistent sizes.
fn camera_image(f: &OpticalCameraFrame) -> Result<vo::CameraImage<'_>, TransferError> {
    fn packed(f: &OpticalCameraFrame, format: vo::PixelFormat) -> vo::CameraImage<'_> {
        vo::CameraImage::Packed(vo::PackedImage {
            width: f.width,
            height: f.height,
            stride: f.stride0 as usize,
            format,
            data: &f.plane0,
        })
    }
    fn yuv<'a>(
        f: &'a OpticalCameraFrame,
        u: &'a [u8],
        v: &'a [u8],
        ps: usize,
    ) -> vo::CameraImage<'a> {
        vo::CameraImage::Yuv420(vo::Yuv420Image {
            width: f.width,
            height: f.height,
            y: &f.plane0,
            y_stride: f.stride0 as usize,
            u,
            v,
            uv_stride: f.uv_stride as usize,
            uv_pixel_stride: ps,
            full_range: f.full_range,
        })
    }
    let tail = f.plane1.get(1..).unwrap_or(&[]);
    let img = match f.format {
        OpticalCameraFormat::Rgb => packed(f, vo::PixelFormat::Rgb),
        OpticalCameraFormat::Rgba => packed(f, vo::PixelFormat::Rgba),
        OpticalCameraFormat::Bgra => packed(f, vo::PixelFormat::Bgra),
        OpticalCameraFormat::Yuv420Planar => {
            yuv(f, &f.plane1, &f.plane2, f.uv_pixel_stride as usize)
        }
        OpticalCameraFormat::Nv12 => yuv(f, &f.plane1, tail, 2),
        OpticalCameraFormat::Nv21 => yuv(f, tail, &f.plane1, 2),
    };
    if img.is_valid() {
        Ok(img)
    } else {
        Err(TransferError::Protocol {
            reason: "the camera frame's sizes do not match its buffers".into(),
        })
    }
}

fn rgba(img: vo::RgbImage) -> OpticalImage {
    let mut out = Vec::with_capacity(img.data.len() / 3 * 4);
    for px in img.data.chunks_exact(3) {
        out.extend_from_slice(&[px[0], px[1], px[2], 255]);
    }
    OpticalImage {
        width: img.width,
        height: img.height,
        rgba: out,
    }
}

/// `Ok(false)` for a message to ignore (noise, another session, a forgery); `Err` for one
/// that failed the session.
fn accepted(r: Result<(), vo::Error>) -> Result<bool, TransferError> {
    match r {
        Ok(()) => Ok(true),
        Err(vo::Error::Malformed | vo::Error::OtherSession | vo::Error::Auth) => Ok(false),
        Err(vo::Error::WeakKey) => Err(TransferError::WeakKey),
        Err(vo::Error::Mismatch) => Err(TransferError::Mismatch {
            reason: "the two optical pads differ".into(),
        }),
        Err(vo::Error::ExistingPad(reason)) => Err(TransferError::ExistingPad { reason }),
        Err(e @ (vo::Error::Protocol(_) | vo::Error::Failed)) => Err(TransferError::Protocol {
            reason: e.to_string(),
        }),
        Err(e @ (vo::Error::Config(_) | vo::Error::Payload(_))) => Err(TransferError::Internal {
            reason: e.to_string(),
        }),
    }
}

fn internal(e: &str) -> TransferError {
    TransferError::Internal { reason: e.into() }
}

/// What one camera frame decoded to (diagnostics: signal quality while aiming).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct OpticalDecoded {
    /// Tiles per side of the frame (120 data, 32 control).
    pub grid: u16,
    /// Bytes the error correction repaired.
    pub corrected: u32,
    pub message: Vec<u8>,
}

/// Decodes one camera frame of either standard geometry, or `None`. For an aiming
/// indicator; the session objects below decode on their own.
#[uniffi::export]
pub fn optical_decode(frame: OpticalCameraFrame) -> Result<Option<OpticalDecoded>, TransferError> {
    let img = camera_image(&frame)?;
    let dec = vo::Decoder::new(&[vo::Geometry::DATA, vo::Geometry::CONTROL]);
    Ok(dec.decode(&img).map(|d| OpticalDecoded {
        grid: d.geometry.grid,
        corrected: d.corrected as u32,
        message: d.message,
    }))
}

// ---- sender ------------------------------------------------------------------------

struct SenderState {
    session: vo::Sender,
    decoder: vo::Decoder,
    source: Zeroizing<Vec<u8>>,
    used: usize,
    grade: otp::EntropyGrade,
    pad: Zeroizing<Vec<u8>>,
    meta: Meta,
    setup: PadSetup,
    finished: bool,
}

/// The sending phone. Made from a [`PadSource`] at least
/// [`optical_source_bytes`]`(target_frames)` long; every frame shows fresh bytes from it.
#[derive(uniffi::Object)]
pub struct OpticalSender {
    inner: Mutex<SenderState>,
}

#[uniffi::export]
impl OpticalSender {
    /// A sender for a pad of `target_frames * optical_frame_bytes()` bytes
    /// (`target_frames >= optical_min_frames()`). Takes the bytes out of `source`; they are
    /// not given back (shown frames are spent).
    #[uniffi::constructor]
    pub fn new(
        source: Arc<PadSource>,
        setup: PadSetup,
        target_frames: u64,
    ) -> Result<Arc<Self>, TransferError> {
        otp::role_from_identities(&setup.my_identity, &setup.peer_identity)?;
        if holds_pad(&setup.dir) {
            return Err(TransferError::Pad {
                error: "the directory already holds a pad".into(),
            });
        }
        let (bytes, grade) = source.take().ok_or(TransferError::Source {
            reason: "the pad source is spent".into(),
        })?;
        let need = target_frames.saturating_mul(u64::from(optical_frame_bytes()));
        if target_frames < optical_min_frames() || target_frames > u64::from(u32::MAX) {
            source.restore(bytes, grade);
            return Err(TransferError::Source {
                reason: format!(
                    "an optical pad needs at least {} frames",
                    optical_min_frames()
                ),
            });
        }
        if (bytes.len() as u64) < need {
            source.restore(bytes, grade);
            return Err(TransferError::Source {
                reason: format!(
                    "an optical pad of {target_frames} frames needs at least {need} source bytes"
                ),
            });
        }
        let mut pad_id = [0u8; 16];
        if let Err(e) = getrandom::fill(&mut pad_id) {
            source.restore(bytes, grade);
            return Err(internal(&e.to_string()));
        }
        let meta = Meta {
            pad_id,
            created: unix_now(),
            grade,
            sender: setup.my_identity.clone(),
            receiver: setup.peer_identity.clone(),
        };
        let cfg = vo::SenderConfig {
            data: vo::Geometry::DATA,
            target_frames,
            meta: meta.encode(),
        };
        // Re-pairing: the existing pad's bytes are burned here, whatever happens next.
        let repair = match sender_repair(&setup) {
            Ok(r) => r,
            Err(e) => {
                source.restore(bytes, grade);
                return Err(e);
            }
        };
        let made = match repair {
            Some(key) => vo::Sender::with_repair(cfg, key, &mut OsRng),
            None => vo::Sender::new(cfg, &mut OsRng),
        };
        let session = match made {
            Ok(s) => s,
            Err(e) => {
                source.restore(bytes, grade);
                return Err(internal(&e.to_string()));
            }
        };
        Ok(Arc::new(OpticalSender {
            inner: Mutex::new(SenderState {
                decoder: vo::Decoder::new(&session.expects()),
                session,
                source: bytes,
                used: 0,
                grade,
                pad: Zeroizing::new(Vec::new()),
                meta,
                setup,
                finished: false,
            }),
        }))
    }

    /// The next frame to show, at most `side_px` pixels square (pass the screen's width).
    /// Fails with `Source` when the source is used up before the pad is complete.
    pub fn next_frame(&self, side_px: u32) -> Result<OpticalImage, TransferError> {
        let mut g = lock(&self.inner).map_err(internal)?;
        let st = &mut *g;
        let payload = if st.session.needs_payload() {
            let n = st.session.payload_len();
            if st.source.len() - st.used < n {
                return Err(TransferError::Source {
                    reason: "the pad source is used up: too many frames were missed".into(),
                });
            }
            st.used += n;
            Some(&st.source[st.used - n..st.used])
        } else {
            None
        };
        let img = st
            .session
            .next_frame(payload, side_px)
            .map_err(|e| internal(&e.to_string()))?;
        Ok(rgba(img))
    }

    /// A camera frame from the sender's camera (the receiver's screen). `true` when it held
    /// a message of this session.
    pub fn on_camera_frame(&self, frame: OpticalCameraFrame) -> Result<bool, TransferError> {
        let img = camera_image(&frame)?;
        let mut g = lock(&self.inner).map_err(internal)?;
        let Some(d) = g.decoder.decode(&img) else {
            return Ok(false);
        };
        Self::feed(&mut g, &d.message)
    }

    /// A control message the receiver sent over the local link
    /// ([`OpticalReceiver::control_message`]).
    pub fn on_link_message(&self, message: Vec<u8>) -> Result<bool, TransferError> {
        let mut g = lock(&self.inner).map_err(internal)?;
        Self::feed(&mut g, &message)
    }

    pub fn status(&self) -> Result<OpticalStatus, TransferError> {
        let g = lock(&self.inner).map_err(internal)?;
        Ok(status_of(g.session.status()))
    }

    /// After `Complete`: writes the pad into `setup.dir` and returns it for the verify-code
    /// compare. Once only.
    pub fn finish(&self, vault: Arc<dyn KeyVault>) -> Result<Arc<PendingPad>, TransferError> {
        let mut g = lock(&self.inner).map_err(internal)?;
        let st = &mut *g;
        if st.finished || st.session.status().phase != vo::Phase::Complete {
            return Err(TransferError::Protocol {
                reason: "the optical session is not complete".into(),
            });
        }
        st.finished = true;
        let verify = status_of(st.session.status())
            .verify
            .ok_or_else(|| internal("no verify code"))?;
        let new = NewPad {
            dir: &st.setup.dir,
            pad_id: st.meta.pad_id,
            created: st.meta.created,
            grade: st.grade,
            my_identity: &st.setup.my_identity,
            peer_identity: &st.setup.peer_identity,
        };
        let pad = create_pad(new, &st.pad, vault)?;
        st.pad = Zeroizing::new(Vec::new());
        st.source = Zeroizing::new(Vec::new());
        Ok(PendingPad::new(pad, verify, None))
    }
}

impl OpticalSender {
    fn feed(st: &mut SenderState, message: &[u8]) -> Result<bool, TransferError> {
        let res = accepted(st.session.on_message(message));
        for f in st.session.take_confirmed() {
            st.pad.extend_from_slice(&f);
        }
        if res.is_err() {
            st.pad = Zeroizing::new(Vec::new());
        }
        res
    }
}

// ---- receiver ----------------------------------------------------------------------

struct ReceiverState {
    session: vo::Receiver,
    /// The re-pairing resolver's refusal, with its detail (the session keeps only text).
    refused: Arc<Mutex<Option<TransferError>>>,
    /// The reference the resolver accepted, confirmed in `finish` (SPEC-v0 5.14).
    accepted: Arc<Mutex<Option<Vec<u8>>>>,
    decoder: vo::Decoder,
    expects: Vec<vo::Geometry>,
    setup: PadSetup,
    max_pad_len: u64,
    vault: Arc<dyn KeyVault>,
    writer: Option<otp::PadWriter>,
    incoming: Option<IncomingPad>,
    finished: bool,
}

/// The receiving phone: its camera reads the sender's screen; its screen (or the local
/// link) carries the acknowledgements back.
#[derive(uniffi::Object)]
pub struct OpticalReceiver {
    inner: Mutex<ReceiverState>,
}

#[uniffi::export]
impl OpticalReceiver {
    /// A receiver that writes the pad into `setup.dir` (an empty directory) as frames are
    /// confirmed. Refuses a pad longer than `max_pad_len` bytes.
    #[uniffi::constructor]
    pub fn new(
        setup: PadSetup,
        max_pad_len: u64,
        vault: Arc<dyn KeyVault>,
    ) -> Result<Arc<Self>, TransferError> {
        otp::role_from_identities(&setup.my_identity, &setup.peer_identity)?;
        if holds_pad(&setup.dir) {
            return Err(TransferError::Pad {
                error: "the directory already holds a pad".into(),
            });
        }
        let refused = Arc::new(Mutex::new(None));
        let accepted = Arc::new(Mutex::new(None));
        let session = match setup.existing_pad.clone() {
            None => vo::Receiver::new(&mut OsRng),
            Some(ep) => {
                let (my, peer) = (setup.my_identity.clone(), setup.peer_identity.clone());
                let slot = refused.clone();
                let got = accepted.clone();
                let resolver: vo::Resolver = Box::new(move |raw: &[u8], reference: &[u8]| {
                    let res = Meta::decode(raw).and_then(|meta| {
                        if meta.sender != peer || meta.receiver != my {
                            return Err(TransferError::IdentityMismatch);
                        }
                        resolve_repair(&ep, &my, &peer, reference, false)
                    });
                    if res.is_ok() {
                        if let Ok(mut g) = got.lock() {
                            *g = Some(reference.to_vec());
                        }
                    }
                    res.map_err(|e| {
                        let text = e.to_string();
                        if let Ok(mut g) = slot.lock() {
                            g.get_or_insert(e);
                        }
                        text
                    })
                });
                vo::Receiver::with_repair(&mut OsRng, resolver)
            }
        };
        let expects = session.expects();
        Ok(Arc::new(OpticalReceiver {
            inner: Mutex::new(ReceiverState {
                decoder: vo::Decoder::new(&expects),
                expects,
                session,
                refused,
                accepted,
                setup,
                max_pad_len,
                vault,
                writer: None,
                incoming: None,
                finished: false,
            }),
        }))
    }

    /// A camera frame (the sender's screen). `true` when it held a message of this
    /// session. An `Err` fails the transfer (wrong peer, pad too large, mismatch).
    pub fn on_camera_frame(&self, frame: OpticalCameraFrame) -> Result<bool, TransferError> {
        let img = camera_image(&frame)?;
        let mut g = lock(&self.inner).map_err(internal)?;
        let st = &mut *g;
        let Some(d) = st.decoder.decode(&img) else {
            return Ok(false);
        };
        let res = accepted(st.session.on_message(&d.message)).map_err(|e| match e {
            TransferError::ExistingPad { .. } => st
                .refused
                .lock()
                .ok()
                .and_then(|mut g| g.take())
                .unwrap_or(e),
            e => e,
        });
        if st.session.expects() != st.expects {
            st.expects = st.session.expects();
            st.decoder = vo::Decoder::new(&st.expects);
        }
        let res = res.and_then(|ok| Self::store(st).map(|()| ok));
        if res.is_err() {
            st.writer = None; // dropping the writer removes its files
        }
        res
    }

    /// The control frame to show now (hello, acknowledgement, done), at most `side_px`
    /// square, or `None` before pairing. Each call commits an acknowledgement: show every
    /// frame it returns.
    pub fn control_frame(&self, side_px: u32) -> Result<Option<OpticalImage>, TransferError> {
        let mut g = lock(&self.inner).map_err(internal)?;
        let img = g.session.control_frame(side_px);
        Self::store(&mut g)?;
        Ok(img.map(rgba))
    }

    /// The same control message as bytes, to send over a local link instead of the screen
    /// (it holds frame indexes, never pad bytes). Each call commits an acknowledgement.
    pub fn control_message(&self) -> Result<Option<Vec<u8>>, TransferError> {
        let mut g = lock(&self.inner).map_err(internal)?;
        let msg = g.session.control_message();
        Self::store(&mut g)?;
        Ok(msg)
    }

    /// The incoming pad, once its sealed metadata arrived (identities already matched).
    pub fn incoming(&self) -> Result<Option<IncomingPad>, TransferError> {
        Ok(lock(&self.inner).map_err(internal)?.incoming.clone())
    }

    pub fn status(&self) -> Result<OpticalStatus, TransferError> {
        let g = lock(&self.inner).map_err(internal)?;
        Ok(status_of(g.session.status()))
    }

    /// After `Complete`: closes the pad file and returns the pad for the verify-code
    /// compare. Once only.
    pub fn finish(&self) -> Result<Arc<PendingPad>, TransferError> {
        let mut g = lock(&self.inner).map_err(internal)?;
        let st = &mut *g;
        if st.finished || st.session.status().phase != vo::Phase::Complete {
            return Err(TransferError::Protocol {
                reason: "the optical session is not complete".into(),
            });
        }
        st.finished = true;
        // Complete means the key check matched and the one-time tag verified: the sender
        // holds the existing pad, so its lane may rise now.
        let reference = st.accepted.lock().ok().and_then(|mut g| g.take());
        if let (Some(ep), Some(r)) = (&st.setup.existing_pad, reference) {
            confirm_repair(ep, &r, false);
        }
        let verify = status_of(st.session.status())
            .verify
            .ok_or_else(|| internal("no verify code"))?;
        let writer = st.writer.take().ok_or_else(|| internal("no pad writer"))?;
        let pad = writer.finish().map_err(crate::error::PadError::from)?;
        Ok(PendingPad::new(pad, verify, None))
    }
}

impl OpticalReceiver {
    /// Checks the metadata once it arrives and starts the pad writer, then writes every
    /// confirmed frame.
    fn store(st: &mut ReceiverState) -> Result<(), TransferError> {
        if st.writer.is_none() {
            if let Some(raw) = st.session.meta() {
                let meta = Meta::decode(raw)?;
                if meta.sender != st.setup.peer_identity || meta.receiver != st.setup.my_identity {
                    return Err(TransferError::IdentityMismatch);
                }
                let s = st.session.status();
                let total = s.target_frames.saturating_mul(s.payload_len as u64);
                if total > st.max_pad_len {
                    return Err(TransferError::PadTooLarge {
                        total_len: total,
                        max: st.max_pad_len,
                    });
                }
                let new = NewPad {
                    dir: &st.setup.dir,
                    pad_id: meta.pad_id,
                    created: meta.created,
                    grade: meta.grade,
                    my_identity: &st.setup.my_identity,
                    peer_identity: &st.setup.peer_identity,
                };
                st.writer = Some(create_pad_writer(new, total, st.vault.clone())?);
                st.incoming = Some(IncomingPad {
                    total_len: total,
                    pad_id: meta.pad_id.to_vec(),
                    created: meta.created,
                    entropy_grade: meta.grade.into(),
                });
            }
        }
        let frames = st.session.take_confirmed();
        if let Some(w) = st.writer.as_mut() {
            for f in frames {
                w.write_pad(&f).map_err(crate::error::PadError::from)?;
            }
        } else if !frames.is_empty() {
            return Err(internal("pad frames before the metadata"));
        }
        Ok(())
    }
}
