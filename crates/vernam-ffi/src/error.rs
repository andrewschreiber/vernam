// SPDX-License-Identifier: AGPL-3.0-only
//! Typed errors, one enum per domain. Kotlin sees them as sealed exception classes, Swift as
//! `Error` enums. Fields are named `reason`, not `message`, so they do not clash with
//! `Throwable.message` in Kotlin.

use std::fmt;

/// An error from the platform keystore callback ([`crate::KeyVault`]).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum VaultError {
    /// The keystore refused or failed the operation.
    Failed { reason: String },
}

impl fmt::Display for VaultError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VaultError::Failed { reason } => write!(f, "key vault: {reason}"),
        }
    }
}

impl std::error::Error for VaultError {}

/// An exception thrown by a foreign `KeyVault` implementation that is not a `VaultError`.
impl From<uniffi::UnexpectedUniFFICallbackError> for VaultError {
    fn from(e: uniffi::UnexpectedUniFFICallbackError) -> Self {
        VaultError::Failed { reason: e.reason }
    }
}

/// Errors from the pad engine (`vernam-otp`, SPEC-v0 section 2).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum PadError {
    /// A storage operation failed.
    Io { reason: String },
    /// A byte string (header, envelope, state, control body, pad id) is malformed.
    Format { reason: String },
    /// The key vault failed or no longer holds a needed key.
    Vault { reason: String },
    /// The pad state file is missing.
    NoState,
    /// Both identity keys are equal.
    SameIdentity,
    /// The region (and every fallback slab) is spent.
    PadExhausted,
    /// The content does not fit the largest bucket of its kind.
    MessageTooLarge,
    /// The envelope belongs to another pad.
    UnknownPad,
    /// The envelope names a region the peer does not own.
    NotPeerRegion,
    /// The envelope's epoch is older than recorded.
    StaleEpoch,
    /// The envelope's range overlaps consumed pad (a replay or a duplicate).
    Replay,
    /// The envelope's range lies outside its region.
    OutOfRange,
    /// The one-time MAC failed. `burned`: this was the 16th failure; the range is destroyed
    /// (show an alert).
    AuthFailed { failures: u32, burned: bool },
    /// The pad bytes for this range were shredded.
    ChunkShredded,
    /// A stored pad chunk failed its at-rest check.
    Corrupt { reason: String },
    /// The pad is retired.
    Retired,
    /// A GIFT names a slab the giver has no authority over, or a linked-device call is not
    /// allowed here (only the primary assigns, exports and revokes; only a linked device
    /// releases; one export per device number).
    NotAuthorized,
    /// The envelope comes from a linked device the primary revoked (SPEC-v0 2.10).
    Revoked,
    /// Authentic, consumed, but unusable content (never succeeds on retry).
    Dropped { reason: String },
    /// The object was destroyed, confirmed or discarded, or its source was already used.
    Closed,
    /// A previous call panicked; reopen the pad.
    Internal { reason: String },
    /// The pad directory is already open in another handle, in this process or another one
    /// (an app and its extension, for example). Nothing was changed: retry later, after the
    /// other handle is closed.
    PadBusy,
}

impl fmt::Display for PadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PadError::AuthFailed { failures, burned } => {
                write!(
                    f,
                    "pad MAC check failed ({failures} failures, burned: {burned})"
                )
            }
            PadError::Io { reason }
            | PadError::Format { reason }
            | PadError::Vault { reason }
            | PadError::Corrupt { reason }
            | PadError::Dropped { reason }
            | PadError::Internal { reason } => write!(f, "{self:?}: {reason}"),
            other => write!(f, "{other:?}"),
        }
    }
}

impl std::error::Error for PadError {}

impl From<vernam_otp::Error> for PadError {
    fn from(e: vernam_otp::Error) -> Self {
        use vernam_otp::Error as E;
        match e {
            E::Io(reason) => PadError::Io { reason },
            E::Format(reason) => PadError::Format { reason },
            E::Vault(reason) => PadError::Vault { reason },
            E::NoState => PadError::NoState,
            E::SameIdentity => PadError::SameIdentity,
            E::PadExhausted => PadError::PadExhausted,
            E::MessageTooLarge => PadError::MessageTooLarge,
            E::UnknownPad => PadError::UnknownPad,
            E::NotPeerRegion => PadError::NotPeerRegion,
            E::StaleEpoch => PadError::StaleEpoch,
            E::Replay => PadError::Replay,
            E::OutOfRange => PadError::OutOfRange,
            E::AuthFailed { failures, burned } => PadError::AuthFailed { failures, burned },
            E::ChunkShredded => PadError::ChunkShredded,
            E::Corrupt(reason) => PadError::Corrupt { reason },
            E::Retired => PadError::Retired,
            E::NotAuthorized => PadError::NotAuthorized,
            E::Revoked => PadError::Revoked,
            E::Dropped(reason) => PadError::Dropped { reason },
            E::PadBusy => PadError::PadBusy,
            // `vernam_otp::Error` is non-exhaustive: a newer variant keeps its text.
            other => PadError::Internal {
                reason: other.to_string(),
            },
        }
    }
}

impl From<&'static str> for PadError {
    fn from(reason: &'static str) -> Self {
        PadError::Internal {
            reason: reason.into(),
        }
    }
}

/// Errors from the camera TRNG (`camera-entropy`, SPEC-v0 section 4).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum EntropyError {
    /// The frame is malformed (size, stride, odd dimensions).
    Frame { reason: String },
    /// Calibration failed (no clean plane, too few frames, inconsistent settings...).
    Calibration { reason: String },
    /// The stored calibration was made by an older estimator (format `found`, this build needs
    /// `current`). Its numbers no longer match the live checks: run calibration again and
    /// store the new one. (`VCAL1` stored the comb step from raw codes, 1 on the iPhone 13 mini.)
    StaleCalibration { found: u32, current: u32 },
    /// The generator configuration or calibration is unusable.
    Config { reason: String },
    /// Too many consecutive health failures; fix the capture, then `reset_halt()`.
    Halted,
    /// The OS random source failed while mixing a grade 1 pad (`take_pad_source`). The
    /// extractor's seed is fixed and public, so `feed` never returns this.
    Seed,
    /// Fewer pad bytes are ready than asked for.
    NotEnoughBytes { available: u64, needed: u64 },
    /// The session is not grade 0 (a hard health test failed, it halted, or one of the counted
    /// exceptions (90B alarms, soft noise-model or frame-reuse failures) is above its bound).
    /// Take it mixed with the CSPRNG (grade 1) or start a new collector.
    NotGradeZero,
    /// The collector was already used up, or a previous call panicked.
    Internal { reason: String },
    /// The collector holds `cap` unread pad bytes or nearly: one more pair might not fit.
    /// Pull bytes, then feed again. The frame was not used; no pad byte is lost.
    BufferFull { available: u64, cap: u64 },
    /// The frame ledger (`ledger_path`) could not be opened, is in use by another collector,
    /// is not a ledger, is full, or a write or sync failed. After a failed write the collector
    /// makes no more bytes: close it and open a new one (that cuts a torn record). "In use":
    /// the old collector still holds the file lock until it is freed. Close it explicitly
    /// before opening a new one on the same path: Kotlin `close()` (or `use { }`); Swift
    /// releases it with its last reference. A Kotlin collector left to the garbage collector
    /// keeps the lock for an unknown time.
    Ledger { reason: String },
}

impl fmt::Display for EntropyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for EntropyError {}

impl From<&'static str> for EntropyError {
    fn from(reason: &'static str) -> Self {
        EntropyError::Internal {
            reason: reason.into(),
        }
    }
}

/// Errors from pad transfer (`vernam-transfer`, SPEC-v0 section 5). On any error, both
/// devices discard: nothing was installed.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum TransferError {
    Io {
        reason: String,
    },
    /// The QR text or a stored pairing is malformed.
    BadQr {
        reason: String,
    },
    /// The pairing code is not 10 digits.
    BadCode,
    /// The peer broke the wire format.
    Protocol {
        reason: String,
    },
    /// Wrong QR secret, wrong code, or tampering.
    Auth,
    /// The stream ended early.
    Truncated,
    /// Length or hash mismatch.
    Mismatch {
        reason: String,
    },
    /// The progress callback returned false, or `cancel()` was called.
    Cancelled,
    /// The peer sent a low-order X25519 key.
    WeakKey,
    /// No hint address answered as a Vernam receiver.
    NoRoute,
    /// The pairing already completed a transfer; make a new one.
    Spent,
    /// An address outside the local-only policy (SPEC-v0 5.11): a QR or typed hint, or a bind
    /// address, that could reach the internet. Pads move only over a local link.
    NotLocal {
        address: String,
    },
    /// No sender connected before the accept timeout.
    TimedOut,
    /// The sender offered a pad larger than `max_pad_len`.
    PadTooLarge {
        total_len: u64,
        max: u64,
    },
    /// The authenticated metadata is malformed.
    BadMeta {
        reason: String,
    },
    /// The sender's metadata names other identity keys than this device expects: the wrong
    /// peer, or a wrong local setup. Installing it could give both sides the same role.
    IdentityMismatch,
    /// Creating the local pad failed.
    Pad {
        error: String,
    },
    /// The pad source is spent or unusable.
    Source {
        reason: String,
    },
    /// Re-pairing with the existing pad (SPEC-v0 5.14) failed: one side passed no existing
    /// pad (or a different one), its bytes differ or were already used, the existing pad has
    /// no control block left, or the one-time tag on the new pad did not verify. Nothing was
    /// installed; the existing pad's bytes for this attempt are burned on each side that
    /// reached them.
    ExistingPad {
        reason: String,
    },
    Internal {
        reason: String,
    },
}

impl fmt::Display for TransferError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for TransferError {}

impl From<vernam_transfer::Error> for TransferError {
    fn from(e: vernam_transfer::Error) -> Self {
        use vernam_transfer::Error as E;
        match e {
            E::Io(e) => TransferError::Io {
                reason: e.to_string(),
            },
            E::BadQr(r) => TransferError::BadQr { reason: r.into() },
            E::BadCode => TransferError::BadCode,
            E::Protocol(r) => TransferError::Protocol { reason: r.into() },
            E::Auth => TransferError::Auth,
            E::Truncated => TransferError::Truncated,
            E::Mismatch(r) => TransferError::Mismatch { reason: r.into() },
            E::Cancelled => TransferError::Cancelled,
            E::WeakKey => TransferError::WeakKey,
            E::NoRoute => TransferError::NoRoute,
            E::Spent => TransferError::Spent,
            E::NotLocal(ip) => TransferError::NotLocal {
                address: ip.to_string(),
            },
            e @ E::ExistingPad(_) => TransferError::ExistingPad {
                reason: e.to_string(),
            },
            other => TransferError::Internal {
                reason: other.to_string(),
            },
        }
    }
}

impl From<PadError> for TransferError {
    fn from(e: PadError) -> Self {
        TransferError::Pad {
            error: e.to_string(),
        }
    }
}

impl From<vernam_otp::Error> for TransferError {
    fn from(e: vernam_otp::Error) -> Self {
        PadError::from(e).into()
    }
}

impl From<std::io::Error> for TransferError {
    fn from(e: std::io::Error) -> Self {
        TransferError::Io {
            reason: e.to_string(),
        }
    }
}

impl From<&'static str> for TransferError {
    fn from(reason: &'static str) -> Self {
        TransferError::Internal {
            reason: reason.into(),
        }
    }
}
