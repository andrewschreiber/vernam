// SPDX-License-Identifier: AGPL-3.0-only
//! The party-internal copy, receiver side (SPEC-v0 2.10, 5): this Desktop shows a QR code or
//! a 10-digit code, the user's phone sends its pad and state, both screens show a verify
//! code, and `PendingPad.confirm()` installs the pad.

use std::sync::Arc;

use napi::bindgen_prelude::*;
use napi::threadsafe_function::{ThreadsafeFunction, ThreadsafeFunctionCallMode};
use napi::Status;
use napi_derive::napi;
use vernam_ffi::transfer as ft;

use crate::pad::VernamPad;
use crate::vault::KeyVault;
use crate::{from_num, js_err, num, ok, xfer_err, Job};

/// `(done, total)` progress, called after each 1 MiB chunk (never waited for).
type Progress = ThreadsafeFunction<
    FnArgs<(f64, f64)>,
    Unknown<'static>,
    FnArgs<(f64, f64)>,
    Status,
    false,
    true,
>;

/// Where the pad goes and who it belongs to.
#[napi(object)]
pub struct PadSetup {
    /// An empty directory for the pad files (exclude it from backups).
    pub dir: String,
    /// This account's 33-byte serialized Signal ACI identity key (the phone's, too).
    pub my_identity: Buffer,
    /// The peer's 33-byte serialized identity key.
    pub peer_identity: Buffer,
}

impl PadSetup {
    fn ffi(&self) -> ft::PadSetup {
        ft::PadSetup {
            dir: self.dir.clone(),
            my_identity: self.my_identity.to_vec(),
            peer_identity: self.peer_identity.to_vec(),
            // Re-pairing with an existing copy (SPEC-v0 5.14) is not exposed to the Desktop yet.
            existing_pad: None,
        }
    }
}

/// Timeouts and limits; every field is optional.
#[napi(object)]
pub struct TransferOptions {
    pub connect_timeout_ms: Option<u32>,
    pub io_timeout_ms: Option<u32>,
    pub accept_timeout_ms: Option<u32>,
    /// The largest pad accepted (default 8 GiB, disk not RAM).
    pub max_pad_len: Option<f64>,
}

fn options(o: Option<TransferOptions>) -> Result<ft::TransferOptions> {
    let mut t = ft::TransferOptions::default();
    if let Some(o) = o {
        t.connect_timeout_ms = o.connect_timeout_ms.unwrap_or(t.connect_timeout_ms);
        t.io_timeout_ms = o.io_timeout_ms.unwrap_or(t.io_timeout_ms);
        t.accept_timeout_ms = o.accept_timeout_ms.unwrap_or(t.accept_timeout_ms);
        if let Some(m) = o.max_pad_len {
            t.max_pad_len = from_num(m, "maxPadLen")?;
        }
    }
    Ok(t)
}

/// Accepts every header (the size limit is `maxPadLen`) and reports progress to JS.
struct Observer(Option<Progress>);

impl ft::TransferObserver for Observer {
    fn on_header(&self, _pad: ft::IncomingPad) -> bool {
        true
    }
    fn on_progress(&self, done: u64, total: u64) -> bool {
        if let Some(p) = &self.0 {
            p.call(
                FnArgs::from((num(done), num(total))),
                ThreadsafeFunctionCallMode::NonBlocking,
            );
        }
        true
    }
}

/// The verify code both screens show (SPEC-v0 5.8): 4 words and 12 digits.
#[napi(object)]
pub struct VerifyCode {
    pub words: Vec<String>,
    pub digits: String,
}

/// A received pad, on disk but not yet trusted. Show `verify()` next to the phone's code;
/// `confirm()` only when both finished and the user says they match, else `discard()`.
#[napi]
pub struct PendingPad {
    inner: Arc<vernam_ffi::PendingPad>,
}

fn pending(p: Arc<vernam_ffi::PendingPad>) -> Result<PendingPad> {
    Ok(PendingPad { inner: p })
}

#[napi]
impl PendingPad {
    #[napi]
    pub fn verify(&self) -> VerifyCode {
        let v = self.inner.verify();
        VerifyCode {
            words: v.words,
            digits: v.digits,
        }
    }

    #[napi]
    pub fn total_len(&self) -> f64 {
        num(self.inner.total_len())
    }

    /// The codes match: the pad is ready.
    #[napi]
    pub fn confirm(&self) -> Result<VernamPad> {
        let p = self
            .inner
            .confirm()
            .map_err(|e| js_err(crate::pad_err(e)))?;
        Ok(VernamPad { inner: p })
    }

    /// The codes differ or the user cancelled: shred the pad.
    #[napi]
    pub fn discard(&self) -> AsyncTask<Job<(), ()>> {
        let p = self.inner.clone();
        Job::new(move || p.discard().map_err(crate::pad_err), ok)
    }
}

/// The QR pairing this Desktop shows (it holds the secret: never log it). Its methods are
/// async because a running receive holds it.
#[napi]
pub struct ReceiverPairing {
    inner: Arc<vernam_ffi::ReceiverPairing>,
}

#[napi]
impl ReceiverPairing {
    /// `hints`: `ip:port` literals of the listener (IPv6 as `[addr]:port`); may be empty for
    /// a courier-only pairing.
    #[napi(constructor)]
    pub fn new(hints: Vec<String>) -> Result<Self> {
        let inner = vernam_ffi::ReceiverPairing::new(hints).map_err(|e| js_err(xfer_err(e)))?;
        Ok(ReceiverPairing { inner })
    }

    /// Restores a pairing kept (in `safeStorage`) while a courier file travels.
    #[napi(factory)]
    pub fn from_bytes(bytes: Buffer) -> Result<Self> {
        let inner = vernam_ffi::ReceiverPairing::from_bytes(bytes.to_vec())
            .map_err(|e| js_err(xfer_err(e)))?;
        Ok(ReceiverPairing { inner })
    }

    /// The QR text: `vernam-xfer:1:...`.
    #[napi]
    pub fn qr_text(&self) -> AsyncTask<Job<String, String>> {
        let p = self.inner.clone();
        Job::new(move || p.qr_text().map_err(xfer_err), ok)
    }

    /// Secret material for protected storage; delete it after the first success.
    #[napi]
    pub fn to_bytes(&self) -> AsyncTask<Job<Vec<u8>, Buffer>> {
        let p = self.inner.clone();
        Job::new(move || p.to_bytes().map_err(xfer_err), |b| Ok(b.into()))
    }
}

/// A TCP listener for one incoming copy (LAN, or a USB link). Bind, show the port in the QR
/// hints or next to the code, then wait with `receiveDeviceQr` / `receiveDeviceCode`.
#[napi]
pub struct TransferListener {
    inner: Arc<vernam_ffi::TransferListener>,
}

type Pending = AsyncTask<Job<Arc<vernam_ffi::PendingPad>, PendingPad>>;

#[napi]
impl TransferListener {
    /// Binds `address`, for example `0.0.0.0:0` (any interface, a free port).
    #[napi(factory)]
    pub fn bind(address: String) -> Result<Self> {
        let inner = vernam_ffi::TransferListener::bind(address).map_err(|e| js_err(xfer_err(e)))?;
        Ok(TransferListener { inner })
    }

    #[napi]
    pub fn port(&self) -> Result<u32> {
        self.inner
            .port()
            .map(u32::from)
            .map_err(|e| js_err(xfer_err(e)))
    }

    /// Stops a waiting or running receive. Final: bind a new listener to try again.
    #[napi]
    pub fn cancel(&self) {
        self.inner.cancel();
    }

    /// Waits for this account's phone that scanned `pairing`'s QR code.
    #[napi]
    pub fn receive_device_qr(
        &self,
        pairing: &ReceiverPairing,
        setup: PadSetup,
        options_: Option<TransferOptions>,
        vault: &KeyVault,
        on_progress: Option<Progress>,
    ) -> Result<Pending> {
        let (l, pr, s, o, v) = (
            self.inner.clone(),
            pairing.inner.clone(),
            setup.ffi(),
            options(options_)?,
            vault.inner.clone(),
        );
        let obs = Observer(on_progress);
        Ok(Job::new(
            move || {
                l.receive_device_qr(pr, s, o, v, Box::new(obs))
                    .map_err(xfer_err)
            },
            pending,
        ))
    }

    /// Waits for this account's phone that typed `code` (shown here with this listener's
    /// address).
    #[napi]
    pub fn receive_device_code(
        &self,
        code: String,
        setup: PadSetup,
        options_: Option<TransferOptions>,
        vault: &KeyVault,
        on_progress: Option<Progress>,
    ) -> Result<Pending> {
        let (l, s, o, v) = (
            self.inner.clone(),
            setup.ffi(),
            options(options_)?,
            vault.inner.clone(),
        );
        let obs = Observer(on_progress);
        Ok(Job::new(
            move || {
                l.receive_device_code(code, s, o, v, Box::new(obs))
                    .map_err(xfer_err)
            },
            pending,
        ))
    }
}

/// Reads a device-copy courier file the phone wrote for `pairing`.
#[napi]
pub fn read_device_courier(
    path: String,
    pairing: &ReceiverPairing,
    setup: PadSetup,
    options_: Option<TransferOptions>,
    vault: &KeyVault,
    on_progress: Option<Progress>,
) -> Result<Pending> {
    let (pr, s, o, v) = (
        pairing.inner.clone(),
        setup.ffi(),
        options(options_)?,
        vault.inner.clone(),
    );
    let obs = Observer(on_progress);
    Ok(Job::new(
        move || vernam_ffi::read_device_courier(path, pr, s, o, v, Box::new(obs)).map_err(xfer_err),
        pending,
    ))
}
