// SPDX-License-Identifier: AGPL-3.0-only
//! The key vault as a JS object (SPEC-v0 2.3). Desktop backs it with Electron `safeStorage`.
//!
//! ```js
//! new KeyVault({
//!   newWrapKey: () => ({ id, key }),     // key: a 32-byte Buffer from a CSPRNG, stored under id
//!   load: (id) => key | null,
//!   destroy: (id) => {},                 // irreversible; an unknown id is not an error
//!   readCounter: (padId) => n | null,    // null: no rollback-resistant counter
//!   advanceCounter: (padId, n) => {},    // never lowers it
//! })
//! ```
//! The functions are called without `this` (use arrow functions or bound methods) on the JS
//! main thread, while a worker thread waits for their result. They must be synchronous; a
//! throw becomes a `VaultError`.

use std::sync::{mpsc, Arc};

use napi::bindgen_prelude::*;
use napi::threadsafe_function::{ThreadsafeFunction, ThreadsafeFunctionCallMode};
use napi::Status;
use napi_derive::napi;
use vernam_ffi::vault::WrapKey;
use vernam_ffi::VaultError;

type StdResult<T, E> = std::result::Result<T, E>;

/// A JS callback reachable from any thread: no `this`, no error-first argument, and weak, so
/// it never keeps the process alive.
type Tsfn<A, R> = ThreadsafeFunction<A, R, A, Status, false, true>;

#[napi(object, object_to_js = false)]
pub struct JsWrapKey {
    pub id: String,
    pub key: Buffer,
}

struct Callbacks {
    new_wrap_key: Tsfn<(), JsWrapKey>,
    load: Tsfn<String, Option<Buffer>>,
    destroy: Tsfn<String, Unknown<'static>>,
    read_counter: Tsfn<Buffer, Option<f64>>,
    advance_counter: Tsfn<FnArgs<(Buffer, f64)>, Unknown<'static>>,
}

/// Calls `f` on the main thread and waits for `conv` of its result.
fn call<A: 'static + JsValuesTupleIntoVec, R: 'static + FromNapiValue, T: Send + 'static>(
    f: &Tsfn<A, R>,
    name: &str,
    arg: A,
    conv: impl FnOnce(R) -> StdResult<T, String> + 'static,
) -> StdResult<T, VaultError> {
    let failed = |reason: String| VaultError::Failed {
        reason: format!("{name}: {reason}"),
    };
    let (tx, rx) = mpsc::channel();
    let status = f.call_with_return_value(
        arg,
        ThreadsafeFunctionCallMode::Blocking,
        move |ret, _env| {
            let _ = tx.send(ret.map_err(|e| e.reason.clone()).and_then(conv));
            Ok(())
        },
    );
    if status != Status::Ok {
        return Err(failed(format!(
            "the JS callback could not be queued ({status})"
        )));
    }
    rx.recv()
        .map_err(|_| failed("the JS environment is shutting down".into()))?
        .map_err(failed)
}

impl vernam_ffi::KeyVault for Callbacks {
    fn new_wrap_key(&self) -> StdResult<WrapKey, VaultError> {
        call(&self.new_wrap_key, "newWrapKey", (), |k: JsWrapKey| {
            Ok(WrapKey {
                id: k.id,
                key: k.key.to_vec(),
            })
        })
    }

    fn load(&self, id: String) -> StdResult<Option<Vec<u8>>, VaultError> {
        call(&self.load, "load", id, |k: Option<Buffer>| {
            Ok(k.map(|b| b.to_vec()))
        })
    }

    fn destroy(&self, id: String) -> StdResult<(), VaultError> {
        call(&self.destroy, "destroy", id, |_| Ok(()))
    }

    fn read_counter(&self, pad_id: Vec<u8>) -> StdResult<Option<u64>, VaultError> {
        call(
            &self.read_counter,
            "readCounter",
            Buffer::from(pad_id),
            |v: Option<f64>| match v {
                None => Ok(None),
                Some(n) if n.is_finite() && n >= 0.0 && n.fract() == 0.0 => Ok(Some(n as u64)),
                Some(_) => Err("must return a non-negative integer or null".into()),
            },
        )
    }

    fn advance_counter(&self, pad_id: Vec<u8>, value: u64) -> StdResult<(), VaultError> {
        let args = FnArgs::from((Buffer::from(pad_id), value as f64));
        call(&self.advance_counter, "advanceCounter", args, |_| Ok(()))
    }
}

/// The platform key vault, implemented in JS (see the module notes).
#[napi]
pub struct KeyVault {
    pub(crate) inner: Arc<dyn vernam_ffi::KeyVault>,
}

#[napi]
impl KeyVault {
    #[napi(constructor)]
    pub fn new(callbacks: Object) -> Result<Self> {
        let cb = Callbacks {
            new_wrap_key: callbacks.get_named_property("newWrapKey")?,
            load: callbacks.get_named_property("load")?,
            destroy: callbacks.get_named_property("destroy")?,
            read_counter: callbacks.get_named_property("readCounter")?,
            advance_counter: callbacks.get_named_property("advanceCounter")?,
        };
        Ok(KeyVault {
            inner: Arc::new(cb),
        })
    }
}
