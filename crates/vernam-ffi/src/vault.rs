// SPDX-License-Identifier: AGPL-3.0-only
//! The platform keystore callback (SPEC-v0 2.3), implemented in Kotlin over Android Keystore
//! and in Swift over the Keychain.

use std::sync::Arc;

use crate::error::VaultError;

/// A fresh wrap key returned by [`KeyVault::new_wrap_key`].
#[derive(uniffi::Record)]
pub struct WrapKey {
    /// The keystore id under which the key is stored.
    pub id: String,
    /// 32 random bytes.
    pub key: Vec<u8>,
}

/// Platform keystore, implemented by the app.
///
/// Every state write uses a fresh wrap key; the old key is destroyed after the new state is
/// on disk. Deleting a pad's history rests on `destroy` being irreversible.
/// * Android: Android Keystore, rollback-resistant where the device has it,
///   `setUnlockedDeviceRequired(true)`; `read_counter` from KeyMint rollback resistance.
/// * iOS: Keychain, `kSecAttrAccessibleWhenUnlockedThisDeviceOnly`, deleted with
///   `SecItemDelete`; no rollback-resistant counter, so `read_counter` returns `nil`.
///
/// Calls arrive on the thread that called into the library.
#[uniffi::export(with_foreign)]
pub trait KeyVault: Send + Sync {
    /// Makes a random 32-byte key, stores it under a new id and returns both.
    fn new_wrap_key(&self) -> Result<WrapKey, VaultError>;
    /// The key stored under `id`, or `None` when it is gone.
    fn load(&self, id: String) -> Result<Option<Vec<u8>>, VaultError>;
    /// Irreversibly destroys the key. An unknown id is not an error.
    fn destroy(&self, id: String) -> Result<(), VaultError>;
    /// The rollback-resistant counter of pad `pad_id` (16 bytes), or `None` when the
    /// platform has no such counter. A missing entry for a known platform counter is 0.
    fn read_counter(&self, pad_id: Vec<u8>) -> Result<Option<u64>, VaultError>;
    /// Raises the counter of `pad_id` to `value`, never lowers it. A no-op without counters.
    fn advance_counter(&self, pad_id: Vec<u8>, value: u64) -> Result<(), VaultError>;
}

/// Adapts the foreign vault to `vernam_otp::KeyVault`.
pub(crate) struct VaultBridge(pub(crate) Arc<dyn KeyVault>);

fn otp_err(e: VaultError) -> vernam_otp::VaultError {
    vernam_otp::VaultError(e.to_string())
}

impl vernam_otp::KeyVault for VaultBridge {
    fn new_wrap_key(&self) -> Result<vernam_otp::WrapKey, vernam_otp::VaultError> {
        let WrapKey { id, key } = self.0.new_wrap_key().map_err(otp_err)?;
        // Move (not copy) the bytes into the zeroize-on-drop type first, then check them.
        let wk = vernam_otp::WrapKey { id, key };
        if wk.key.len() != 32 || wk.id.is_empty() {
            return Err(vernam_otp::VaultError(
                "vault returned a key that is not 32 bytes, or an empty id".into(),
            ));
        }
        Ok(wk)
    }

    fn load(&self, id: &str) -> Result<Option<Vec<u8>>, vernam_otp::VaultError> {
        self.0.load(id.to_owned()).map_err(otp_err)
    }

    fn destroy(&self, id: &str) -> Result<(), vernam_otp::VaultError> {
        self.0.destroy(id.to_owned()).map_err(otp_err)
    }

    fn read_counter(&self, pad_id: &[u8; 16]) -> Result<Option<u64>, vernam_otp::VaultError> {
        self.0.read_counter(pad_id.to_vec()).map_err(otp_err)
    }

    fn advance_counter(&self, pad_id: &[u8; 16], value: u64) -> Result<(), vernam_otp::VaultError> {
        self.0
            .advance_counter(pad_id.to_vec(), value)
            .map_err(otp_err)
    }
}

pub(crate) fn bridge(v: Arc<dyn KeyVault>) -> Arc<dyn vernam_otp::KeyVault> {
    Arc::new(VaultBridge(v))
}
