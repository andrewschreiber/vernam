// SPDX-License-Identifier: AGPL-3.0-only
//! vernam-node: the Vernam core for the Desktop fork, as a Node-API addon (napi-rs 3).
//!
//! It wraps `vernam-ffi` (the same surface the Android and iOS forks use) for Electron's main
//! process. Load it with `index.js`, which picks `vernam_node.<platform>-<arch>.node`.
//!
//! **Threading.** Every call that can touch the key vault or a pad's lock returns a
//! `Promise` and runs on the libuv thread pool. The vault callbacks then run on the JS main
//! thread while the worker waits for their result, so the main thread must stay free: never
//! block it waiting for one of these promises (no `Atomics.wait`, no sync IPC loops).
//! The vault callbacks must be synchronous (Electron `safeStorage` is).
//!
//! **Errors.** A rejected promise or a thrown error carries a message that starts with the
//! typed error, for example `PadError::Revoked` or `TransferError::IdentityMismatch`, then
//! its fields.
//!
//! Nothing here has had a cryptographer's review.

mod pad;
mod transfer;
mod vault;

use napi::bindgen_prelude::*;
use napi::{Env, Task};
use napi_derive::napi;

pub use pad::{PadSource, VernamPad};
pub use transfer::{read_device_courier, PendingPad, ReceiverPairing, TransferListener};
pub use vault::KeyVault;

/// A blocking job for the libuv pool: `work` runs off the main thread, `conv` turns its
/// result into a JS value on the main thread.
pub struct Job<T: Send + 'static, J> {
    work: Option<Box<dyn FnOnce() -> std::result::Result<T, String> + Send>>,
    conv: fn(T) -> Result<J>,
}

impl<T: Send + 'static, J> Job<T, J> {
    pub fn new(
        work: impl FnOnce() -> std::result::Result<T, String> + Send + 'static,
        conv: fn(T) -> Result<J>,
    ) -> AsyncTask<Job<T, J>>
    where
        J: ToNapiValue + TypeName,
    {
        AsyncTask::new(Job {
            work: Some(Box::new(work)),
            conv,
        })
    }
}

impl<T: Send + 'static, J: ToNapiValue + TypeName> Task for Job<T, J> {
    type Output = T;
    type JsValue = J;

    fn compute(&mut self) -> Result<T> {
        let work = self
            .work
            .take()
            .ok_or_else(|| Error::from_reason("the job already ran"))?;
        work().map_err(Error::from_reason)
    }

    fn resolve(&mut self, _env: Env, out: T) -> Result<J> {
        (self.conv)(out)
    }
}

/// The message of a typed error: `PadError::Revoked`, `TransferError::Io { reason: ".." }`.
pub(crate) fn pad_err(e: vernam_ffi::PadError) -> String {
    format!("PadError::{e:?}")
}

pub(crate) fn xfer_err(e: vernam_ffi::TransferError) -> String {
    format!("TransferError::{e:?}")
}

pub(crate) fn js_err(msg: String) -> Error {
    Error::from_reason(msg)
}

/// A JS number for a byte count or offset (exact below 2^53, far above any pad).
pub(crate) fn num(v: u64) -> f64 {
    v as f64
}

/// A byte count or offset from JS: a non-negative integer.
pub(crate) fn from_num(v: f64, what: &str) -> Result<u64> {
    if v.is_finite() && v >= 0.0 && v.fract() == 0.0 && v <= 9_007_199_254_740_991.0 {
        Ok(v as u64)
    } else {
        Err(Error::from_reason(format!(
            "{what} must be a non-negative integer"
        )))
    }
}

pub(crate) fn ok<T>(v: T) -> Result<T> {
    Ok(v)
}

/// `pad_tag` of an envelope (its first 9 bytes hold it), to find the pad it belongs to.
#[napi]
pub fn envelope_pad_tag(envelope: Buffer) -> Option<Buffer> {
    vernam_ffi::envelope_pad_tag(envelope.to_vec()).map(Buffer::from)
}

/// `pad_tag` for a 16-byte pad id.
#[napi]
pub fn pad_tag_for(pad_id: Buffer) -> Result<Buffer> {
    vernam_ffi::pad_tag_for(pad_id.to_vec())
        .map(Buffer::from)
        .map_err(|e| js_err(pad_err(e)))
}

/// The Signal attachment fields of a pad-protected file (SPEC-v0 3).
#[napi(object)]
pub struct CarrierAttachment {
    pub content_type: String,
    pub file_name: String,
}

/// A 10-digit pairing code for code mode (`12345 67890`): this device shows it and receives.
#[napi]
pub fn generate_pairing_code() -> String {
    vernam_ffi::generate_pairing_code()
}
