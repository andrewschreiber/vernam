// SPDX-License-Identifier: AGPL-3.0-only
//! Camera-noise TRNG (SPEC-v0 section 4), over `camera-entropy`.
//!
//! Flow: [`Calibrator`] (bursts of frames at 3+ brightness levels) → [`EntropyCalibration`]
//! (store it with `to_bytes`) → [`EntropyCollector`] (feed frames, watch the report) →
//! `take_pad_source` → a transfer function or `VernamPad.create`.
//! Frames stay in memory; never write them to disk.

use std::sync::{Arc, Mutex};

use camera_entropy as ent;
use vernam_otp as otp;
use zeroize::Zeroizing;

use crate::error::EntropyError;
use crate::lock;
use crate::pad::{EntropyGrade, PadSource};

/// The 2x2 colour-filter layout, named by the top-left tile in raster order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum BayerPattern {
    Rggb,
    Bggr,
    Grbg,
    Gbrg,
}

impl From<BayerPattern> for ent::Cfa {
    fn from(p: BayerPattern) -> Self {
        match p {
            BayerPattern::Rggb => ent::Cfa::Rggb,
            BayerPattern::Bggr => ent::Cfa::Bggr,
            BayerPattern::Grbg => ent::Cfa::Grbg,
            BayerPattern::Gbrg => ent::Cfa::Gbrg,
        }
    }
}

impl From<ent::Cfa> for BayerPattern {
    fn from(c: ent::Cfa) -> Self {
        match c {
            ent::Cfa::Rggb => BayerPattern::Rggb,
            ent::Cfa::Bggr => BayerPattern::Bggr,
            ent::Cfa::Grbg => BayerPattern::Grbg,
            ent::Cfa::Gbrg => BayerPattern::Gbrg,
        }
    }
}

/// One colour plane. `Gr` is the green on red rows, `Gb` on blue rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ColorPlane {
    R,
    Gr,
    Gb,
    B,
}

impl From<ColorPlane> for ent::Plane {
    fn from(p: ColorPlane) -> Self {
        match p {
            ColorPlane::R => ent::Plane::R,
            ColorPlane::Gr => ent::Plane::Gr,
            ColorPlane::Gb => ent::Plane::Gb,
            ColorPlane::B => ent::Plane::B,
        }
    }
}

/// One raw Bayer frame as the camera delivers it.
///
/// `data` holds 16-bit samples, little-endian, rows `row_stride` bytes apart (Android
/// `Image.planes[0].rowStride`, iOS `CVPixelBufferGetBytesPerRowOfPlane`); `row_stride = 0`
/// means packed (`width * 2`). A byte array, not a list of numbers, so a 12 MP frame crosses
/// the FFI as one copy. Pass a crop to keep calibration memory small.
#[derive(uniffi::Record)]
pub struct CameraFrame {
    pub width: u32,
    pub height: u32,
    pub row_stride: u32,
    pub cfa: BayerPattern,
    /// One black level for all planes (Android: the maximum of the per-channel pattern).
    pub black_level: u16,
    pub white_level: u16,
    pub iso: u32,
    pub exposure_ns: u64,
    pub data: Vec<u8>,
}

/// Converts and validates a frame. The input bytes are zeroized.
pub(crate) fn raw_frame(f: CameraFrame) -> Result<ent::RawFrame, EntropyError> {
    let data = Zeroizing::new(f.data);
    let bad = |r: &str| EntropyError::Frame { reason: r.into() };
    let (w, h) = (f.width as usize, f.height as usize);
    let row = w.checked_mul(2).ok_or_else(|| bad("width too large"))?;
    let stride = if f.row_stride == 0 {
        row
    } else {
        f.row_stride as usize
    };
    if stride < row {
        return Err(bad("row_stride is smaller than width * 2"));
    }
    if h == 0 || w == 0 {
        return Err(bad("empty frame"));
    }
    // The last row may omit its padding (Android does this).
    let need = stride
        .checked_mul(h - 1)
        .and_then(|n| n.checked_add(row))
        .ok_or_else(|| bad("frame too large"))?;
    if data.len() < need {
        return Err(bad(
            "data is shorter than row_stride * (height - 1) + width * 2",
        ));
    }
    let mut samples = Vec::with_capacity(w * h);
    for y in 0..h {
        let r = &data[y * stride..y * stride + row];
        samples.extend(r.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)));
    }
    ent::RawFrame::new(
        f.width,
        f.height,
        f.cfa.into(),
        f.black_level,
        f.white_level,
        f.iso,
        f.exposure_ns,
        samples,
    )
    .map_err(|e| EntropyError::Frame {
        reason: e.to_string(),
    })
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CalibrationConfig {
    /// A device label stored in the calibration.
    pub device: String,
    /// Planes allowed to be clean (iPhone: `[R]`). Empty = test all four.
    pub only_planes: Vec<ColorPlane>,
    /// An external SP 800-90B min-entropy figure (bits per symbol) that caps the model.
    pub assessed_bound: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CalibrationSummary {
    pub device: String,
    pub width: u32,
    pub height: u32,
    pub cfa: BayerPattern,
    pub iso: u32,
    pub exposure_ns: u64,
    /// Clean flag per Bayer phase `(0,0) (0,1) (1,0) (1,1)`.
    pub clean_phases: Vec<bool>,
    pub gain_step: f64,
    pub ptc_slope: f64,
    pub ptc_intercept: f64,
    pub read_noise_e: f64,
    pub signal_min: f64,
    pub signal_max: f64,
    /// The per-symbol min-entropy bound (bits).
    pub h_bound: f64,
    pub masked_pixels: u64,
}

/// Collects calibration bursts one frame at a time.
#[derive(uniffi::Object)]
pub struct Calibrator {
    config: CalibrationConfig,
    levels: Mutex<Vec<Vec<ent::RawFrame>>>,
}

#[uniffi::export]
impl Calibrator {
    #[uniffi::constructor]
    pub fn new(config: CalibrationConfig) -> Arc<Self> {
        Arc::new(Calibrator {
            config,
            levels: Mutex::new(Vec::new()),
        })
    }

    /// Adds a frame to brightness level `level` (0, 1, 2...; a new level is the next index).
    /// Each level needs at least 4 frames at one constant brightness.
    pub fn add_frame(&self, level: u32, frame: CameraFrame) -> Result<(), EntropyError> {
        let f = raw_frame(frame)?;
        let mut levels = lock(&self.levels)?;
        let i = level as usize;
        if i > levels.len() {
            return Err(EntropyError::Calibration {
                reason: "levels must be added in order".into(),
            });
        }
        if i == levels.len() {
            levels.push(Vec::new());
        }
        levels[i].push(f);
        Ok(())
    }

    /// Runs the calibration and frees the frames (also on failure).
    pub fn finish(&self) -> Result<Arc<EntropyCalibration>, EntropyError> {
        let levels = std::mem::take(&mut *lock(&self.levels)?);
        let cfg = ent::CalConfig {
            device: self.config.device.clone(),
            only_planes: if self.config.only_planes.is_empty() {
                None
            } else {
                Some(self.config.only_planes.iter().map(|&p| p.into()).collect())
            },
            assessed_bound: self.config.assessed_bound,
            ..Default::default()
        };
        let cal = ent::calibrate(&levels, &cfg).map_err(|e| EntropyError::Calibration {
            reason: e.to_string(),
        })?;
        Ok(Arc::new(EntropyCalibration { cal }))
    }
}

/// A device calibration, valid for its geometry and capture settings only.
#[derive(uniffi::Object)]
pub struct EntropyCalibration {
    cal: ent::Calibration,
}

#[uniffi::export]
impl EntropyCalibration {
    /// Loads a stored calibration (`VCAL2`). A calibration stored by an older build (`VCAL1`)
    /// returns `StaleCalibration`: calibrate again.
    #[uniffi::constructor]
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Arc<Self>, EntropyError> {
        let cal = ent::Calibration::from_bytes(&bytes).map_err(|e| match e {
            ent::CalError::Stale { found, current } => {
                EntropyError::StaleCalibration { found, current }
            }
            e => EntropyError::Calibration {
                reason: e.to_string(),
            },
        })?;
        Ok(Arc::new(EntropyCalibration { cal }))
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        self.cal.to_bytes()
    }

    pub fn summary(&self) -> CalibrationSummary {
        let c = &self.cal;
        CalibrationSummary {
            device: c.device.clone(),
            width: c.width,
            height: c.height,
            cfa: c.cfa.into(),
            iso: c.iso,
            exposure_ns: c.exposure_ns,
            clean_phases: c.clean.to_vec(),
            gain_step: c.gain_step,
            ptc_slope: c.ptc_slope,
            ptc_intercept: c.ptc_intercept,
            read_noise_e: c.read_noise_e,
            signal_min: c.signal_min,
            signal_max: c.signal_max,
            h_bound: c.h_bound,
            masked_pixels: c.mask.count() as u64,
        }
    }
}

/// The claim for one output block: `n` input bits with `k` bits of min-entropy gave `m`
/// output bits within `2^-eps_log2` of uniform, for all but a `2^-delta_log2` share of
/// extractor seeds. The seed is fixed and public, named by `seed_id` (SPEC-v0 §4).
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct BlockClaim {
    pub block: u64,
    pub n: u64,
    pub k: f64,
    pub m: u64,
    pub eps_log2: u32,
    pub delta_log2: u32,
    pub seed_id: String,
}

/// Why blocks were dropped.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct BlockDrops {
    /// A full block that failed its own health tests (90B alarms included) or had too little
    /// entropy.
    pub failed: u64,
    /// Blocks that passed but were undone because a later block of the same frame pair failed.
    pub rolled_back: u64,
    /// Partial blocks discarded by a frame-level failure or a rollback.
    pub partial: u64,
    /// Blocks whose extraction failed. Always 0 since the extractor seed became fixed
    /// (2026-12-08: no OS seed read can fail); kept so the four counts keep their meaning.
    pub extract: u64,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct EntropyReport {
    pub frames: u64,
    pub pairs: u64,
    pub blocks_passed: u64,
    pub blocks_dropped: u64,
    /// Why blocks were dropped; the four counts sum to `blocks_dropped`.
    pub drops: BlockDrops,
    /// Health failures this session (each dropped its block). SP 800-90B alarms, soft
    /// photon-transfer / Fano failures and soft frame-reuse failures among them cost grade 0
    /// only when their count is far above its false-alarm bound; any other failure costs
    /// grade 0. Gate on `grade`, not on this count.
    pub failures: u64,
    /// Blocks with an SP 800-90B (repetition count or adaptive proportion) alarm.
    pub alarms_90b: u64,
    /// Upper bound on the alarms an ideal source would raise over the blocks tested. Grade 0
    /// is refused only when `alarms_90b` is far above it (Chernoff bound, `2^-40`).
    pub alarms_90b_expected: f64,
    /// Blocks dropped for a photon-transfer slope or Fano factor outside its tolerance but
    /// short of the gross range (soft failures).
    pub model_alarms: u64,
    /// Upper bound on the `model_alarms` a source that follows the calibration would give.
    /// Grade 0 is refused only when `model_alarms` is far above it (Chernoff bound, `2^-40`).
    pub model_alarms_expected: f64,
    /// Frame pairs dropped for a soft frame-reuse correlation.
    pub reuse_alarms: u64,
    /// Upper bound on the `reuse_alarms` of independent frames (same rule as above).
    pub reuse_alarms_expected: f64,
    pub last_block: Option<BlockClaim>,
    pub min_k: f64,
    pub min_m: u64,
    pub total_k: f64,
    pub total_m: u64,
    pub eps_log2: u32,
    /// `log2` of the union bound over all output blocks.
    pub union_eps_log2: f64,
    /// `eps_log2` and `union_eps_log2` hold for all but a `2^-delta_log2` share of extractor
    /// seeds, with this session's blocks taken as one source. Across `S` sessions the chance
    /// that the seed is bad for some session is at most `S * 2^-delta_log2`.
    pub delta_log2: u32,
    /// The fixed public extractor seed the claims were made under ("v1").
    pub seed_id: String,
    pub bytes_out: u64,
    pub bytes_available: u64,
    /// `PhysicalTrng` once bytes exist, no hard health test failed, the session never halted,
    /// and the 90B, model and reuse alarm counts are consistent with their bounds; otherwise
    /// `None`.
    pub grade: Option<EntropyGrade>,
    pub halted: bool,
}

/// The kind of a health-test failure; `HealthEvent.detail` has the numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum HealthKind {
    SettingsMismatch,
    DuplicateFrame,
    Clipping,
    SceneChange,
    RepetitionCount,
    AdaptiveProportion,
    PtcSlope,
    Fano,
    BinFano,
    Untested,
    SignalTooLow,
    Comb,
    InsufficientEntropy,
    Halted,
    /// A frame whose digest is in the device's frame ledger: fed before, in this session or an
    /// earlier one (SPEC-v0 4 "Frame ledger"). Hard.
    Replayed,
}

/// A health-test failure (each one dropped the block or frame it touched).
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct HealthEvent {
    pub kind: HealthKind,
    pub frame: Option<u64>,
    pub block: Option<u64>,
    /// The event in full, for logs and support (no pad bytes in it).
    pub detail: String,
}

fn health_event(e: ent::HealthEvent) -> HealthEvent {
    use ent::HealthEvent as H;
    let (kind, frame, block) = match &e {
        H::SettingsMismatch { frame, .. } => (HealthKind::SettingsMismatch, Some(*frame), None),
        H::DuplicateFrame {
            frame,
            kind: ent::DuplicateKind::Replayed,
        } => (HealthKind::Replayed, Some(*frame), None),
        H::DuplicateFrame { frame, .. } => (HealthKind::DuplicateFrame, Some(*frame), None),
        H::Clipping { frame, .. } => (HealthKind::Clipping, Some(*frame), None),
        H::SceneChange { frame, .. } => (HealthKind::SceneChange, Some(*frame), None),
        H::RepetitionCount { block, .. } => (HealthKind::RepetitionCount, None, Some(*block)),
        H::AdaptiveProportion { block, .. } => (HealthKind::AdaptiveProportion, None, Some(*block)),
        H::PtcSlope { block, .. } => (HealthKind::PtcSlope, None, Some(*block)),
        H::Fano { block, .. } => (HealthKind::Fano, None, Some(*block)),
        H::BinFano { block, .. } => (HealthKind::BinFano, None, Some(*block)),
        H::Untested { block, .. } => (HealthKind::Untested, None, Some(*block)),
        H::SignalTooLow { block, .. } => (HealthKind::SignalTooLow, None, Some(*block)),
        H::Comb { frame, .. } => (HealthKind::Comb, Some(*frame), None),
        H::InsufficientEntropy { block, .. } => {
            (HealthKind::InsufficientEntropy, None, Some(*block))
        }
        H::Halted { .. } => (HealthKind::Halted, None, None),
    };
    HealthEvent {
        kind,
        frame,
        block,
        detail: format!("{e:?}"),
    }
}

/// The live generator: feed frames in capture order, read the report, take pad bytes.
#[derive(uniffi::Object)]
pub struct EntropyCollector {
    gen: Mutex<ent::Generator>,
}

#[uniffi::export]
impl EntropyCollector {
    /// `eps_log2` is 64 (default per SPEC-v0 4) or 128. `ledger_path` is the device's frame
    /// ledger, created if missing: keep it in app storage for the life of the install, the same
    /// path every session, outside any backup that can be restored older (SPEC-v0 4 "Frame
    /// ledger"). A frame fed in an earlier session fails hard. One collector holds the ledger
    /// at a time: before a new collector opens the same path, close it explicitly first: in Kotlin `close()` it (or use `use { }`), in Swift
    /// release its last reference. A garbage-collected or still-referenced collector keeps the
    /// lock, and the new one fails with `Ledger`.
    /// `max_buffered_bytes` caps the pad bytes held unread (`None`: 64 MiB); a full buffer
    /// makes `feed` return `BufferFull`.
    #[uniffi::constructor]
    pub fn new(
        calibration: Arc<EntropyCalibration>,
        eps_log2: u32,
        ledger_path: String,
        max_buffered_bytes: Option<u64>,
    ) -> Result<Arc<Self>, EntropyError> {
        let max_buffered_bytes = match max_buffered_bytes {
            None => ent::generator::DEFAULT_MAX_BUFFERED_BYTES,
            Some(n) => usize::try_from(n).map_err(|_| EntropyError::Config {
                reason: "max_buffered_bytes does not fit in memory".into(),
            })?,
        };
        let cfg = ent::Config {
            eps_log2,
            max_buffered_bytes,
            ..Default::default()
        };
        let ledger = crate::ledger::FileLedger::open(std::path::Path::new(&ledger_path))?;
        let gen = ent::Generator::with_ledger(calibration.cal.clone(), cfg, Box::new(ledger))
            .map_err(|e| EntropyError::Config {
                reason: e.to_string(),
            })?;
        Ok(Arc::new(EntropyCollector {
            gen: Mutex::new(gen),
        }))
    }

    /// Feeds the next frame; returns the number of new pad bytes. A health failure is not
    /// an error: it shows in `drain_events()` and `report()`. `BufferFull`: pull bytes, then
    /// feed again (the frame was not used; no pad byte is lost).
    pub fn feed(&self, frame: CameraFrame) -> Result<u64, EntropyError> {
        let f = raw_frame(frame)?;
        lock(&self.gen)?
            .feed(f)
            .map(|n| n as u64)
            .map_err(|e| match e {
                ent::FeedError::Halted => EntropyError::Halted,
                ent::FeedError::BufferFull { available, cap } => EntropyError::BufferFull {
                    available: available as u64,
                    cap: cap as u64,
                },
                ent::FeedError::Ledger(e) => EntropyError::Ledger { reason: e.0 },
            })
    }

    pub fn available(&self) -> Result<u64, EntropyError> {
        Ok(lock(&self.gen)?.available() as u64)
    }

    pub fn report(&self) -> Result<EntropyReport, EntropyError> {
        let r = lock(&self.gen)?.report();
        Ok(EntropyReport {
            frames: r.frames,
            pairs: r.pairs,
            blocks_passed: r.blocks_passed,
            blocks_dropped: r.blocks_dropped,
            drops: BlockDrops {
                failed: r.drops.failed,
                rolled_back: r.drops.rolled_back,
                partial: r.drops.partial,
                extract: r.drops.extract,
            },
            failures: r.failures,
            alarms_90b: r.alarms_90b,
            alarms_90b_expected: r.alarms_90b_expected,
            model_alarms: r.model_alarms,
            model_alarms_expected: r.model_alarms_expected,
            reuse_alarms: r.reuse_alarms,
            reuse_alarms_expected: r.reuse_alarms_expected,
            last_block: r.last.map(|c| BlockClaim {
                block: c.block,
                n: c.n as u64,
                k: c.k,
                m: c.m as u64,
                eps_log2: c.eps_log2,
                delta_log2: c.delta_log2,
                seed_id: c.seed_id.into(),
            }),
            min_k: r.min_k,
            min_m: r.min_m as u64,
            total_k: r.total_k,
            total_m: r.total_m,
            eps_log2: r.eps_log2,
            union_eps_log2: r.union_eps_log2,
            delta_log2: r.delta_log2,
            seed_id: r.seed_id.into(),
            bytes_out: r.bytes_out,
            bytes_available: r.bytes_available as u64,
            grade: r.grade.map(|g| match g {
                ent::Grade::Trng => EntropyGrade::PhysicalTrng,
            }),
            halted: r.halted,
        })
    }

    /// Health events since the last call.
    pub fn drain_events(&self) -> Result<Vec<HealthEvent>, EntropyError> {
        Ok(lock(&self.gen)?
            .drain_events()
            .into_iter()
            .map(health_event)
            .collect())
    }

    /// Clears a halt after the capture was fixed. The session stays below grade 0.
    pub fn reset_halt(&self) -> Result<(), EntropyError> {
        lock(&self.gen)?.reset_halt();
        Ok(())
    }

    /// Moves up to `max` ready bytes out (for an external consumer). Pad bytes in a
    /// Kotlin or Swift array cannot be reliably wiped; prefer `take_pad_source`.
    pub fn pull_bytes(&self, max: u64) -> Result<Vec<u8>, EntropyError> {
        let mut g = lock(&self.gen)?;
        let n = (max.min(g.available() as u64)) as usize;
        let mut buf = vec![0u8; n];
        let got = g
            .read(&mut buf)
            .map_err(|e| EntropyError::Ledger { reason: e.0 })?;
        buf.truncate(got);
        Ok(buf)
    }

    /// Moves exactly `len` ready bytes into a [`PadSource`], without leaving Rust memory.
    /// Without `mix_with_csprng` the pad is grade 0 and this fails with `NotGradeZero` unless
    /// `report().grade` is `PhysicalTrng`. With it, the bytes are XORed with OS CSPRNG output
    /// and the pad is grade 1 (`TrngXorCsprng`).
    pub fn take_pad_source(
        &self,
        len: u64,
        mix_with_csprng: bool,
    ) -> Result<Arc<PadSource>, EntropyError> {
        let mut g = lock(&self.gen)?;
        let available = g.available() as u64;
        if available < len {
            return Err(EntropyError::NotEnoughBytes {
                available,
                needed: len,
            });
        }
        let grade_zero = g.report().grade == Some(ent::Grade::Trng);
        if !mix_with_csprng && !grade_zero {
            return Err(EntropyError::NotGradeZero);
        }
        let mut bytes = Zeroizing::new(vec![0u8; len as usize]);
        g.read(&mut bytes)
            .map_err(|e| EntropyError::Ledger { reason: e.0 })?;
        drop(g);
        let grade = if mix_with_csprng {
            let mut mask = Zeroizing::new(vec![0u8; 1 << 16]);
            for chunk in bytes.chunks_mut(1 << 16) {
                getrandom::fill(&mut mask[..chunk.len()]).map_err(|_| EntropyError::Seed)?;
                chunk.iter_mut().zip(mask.iter()).for_each(|(b, m)| *b ^= m);
            }
            otp::EntropyGrade::TrngXorCsprng
        } else {
            otp::EntropyGrade::PhysicalTrng
        };
        Ok(Arc::new(PadSource::new(bytes, grade)))
    }
}
