// SPDX-License-Identifier: AGPL-3.0-only
//! vernam-ffi: the one native library the Vernam forks load (UniFFI 0.31, proc-macro style).
//!
//! * Pads ([`pad`]): [`VernamPad`] (open, encrypt, decrypt, controls, budget),
//!   [`PadSource`] (the bytes a new pad is made from) and [`PendingPad`] (a transferred pad
//!   waiting for the human verify-code compare).
//! * Entropy ([`entropy`]): [`Calibrator`] → [`EntropyCalibration`] → [`EntropyCollector`]
//!   (feed camera frames, read the report, take a [`PadSource`]).
//! * Transfer ([`transfer`]): [`ReceiverPairing`] (QR), [`generate_pairing_code`] (SPAKE2),
//!   [`TransferListener`] (receive over TCP), [`send_pad_qr`] / [`send_pad_code`]. Local
//!   links only (SPEC-v0 5.11): [`transfer::transfer_address_scope`] /
//!   [`transfer::transfer_address_allowed`], `PendingPad.route()` for the "wired" label.
//!   [`write_courier`] / [`read_courier`] stay in the core but are not for app UI.
//! * Optical transfer ([`optical`], SPEC-v0 5.13): [`OpticalSender`] / [`OpticalReceiver`]
//!   drive the screen-to-camera session; camera frames in ([`optical::OpticalCameraFrame`], RGB(A),
//!   BGRA or YUV 4:2:0), frames to show out ([`optical::OpticalImage`], RGBA). The ACKs may
//!   instead travel over a local link; pad bytes never do.
//! * Linked devices (SPEC-v0 2.10): `VernamPad.add_device` / `revoke_device` / `release` /
//!   `decrypt_from`, and the party-internal copy [`send_device_qr`] / [`send_device_code`] /
//!   [`write_device_courier`] → `TransferListener.receive_device_qr` / `receive_device_code` /
//!   [`read_device_courier`].
//! * Push ([`push`], SPEC-v0 6, research 15): [`push::PushMachine`] (the push state machine
//!   both apps share), the gateway and MollySocket request builders and parsers, and
//!   [`push::hosted_consent_text`]. No I/O: the app sends each request.
//! * Platform callbacks ([`vault`], [`transfer::TransferProgress`]): the app implements
//!   [`KeyVault`] over Android Keystore or the iOS Keychain.
//!
//! Every call blocks. Call from a background thread, never the UI thread.
//! Nothing here has had a cryptographer's review.

#![deny(unsafe_code)]

uniffi::setup_scaffolding!();

pub mod entropy;
pub mod error;
pub mod file;
mod ledger;
pub mod optical;
pub mod pad;
pub mod push;
pub mod transfer;
pub mod vault;

pub use entropy::{Calibrator, EntropyCalibration, EntropyCollector};
pub use error::{EntropyError, PadError, TransferError, VaultError};
pub use file::carrier_attachment;
pub use optical::{OpticalReceiver, OpticalSender};
pub use pad::{envelope_pad_tag, pad_tag_for, PadSource, PendingPad, VernamPad};
pub use transfer::{
    generate_pairing_code, read_courier, read_courier_observed, read_device_courier,
    send_device_code, send_device_qr, send_pad_code, send_pad_qr, write_courier,
    write_device_courier, ReceiverPairing, TransferListener,
};
pub use vault::KeyVault;

/// Locks a mutex; a poisoned lock (a panic mid-call) is refused, because the guarded pad or
/// generator may be half-updated.
pub(crate) fn lock<T>(
    m: &std::sync::Mutex<T>,
) -> Result<std::sync::MutexGuard<'_, T>, &'static str> {
    m.lock()
        .map_err(|_| "a previous call panicked; reopen the object")
}
