// SPDX-License-Identifier: AGPL-3.0-only
//! Re-pairing with an existing pad (SPEC-v0 5.14).
//!
//! When both devices already hold a pad (a top-up between the same two parties, or a
//! party-internal copy to a linked device that holds the pad), the transfer is keyed with
//! pad bytes as well:
//!
//! * **Confidentiality.** 32 never-used bytes of the existing pad join the HKDF input
//!   (`lp(pad_ikm)`, after the v2 parts). A recorder then needs those bytes too: 256-bit
//!   symmetric, quantum-safe, whatever happens to X25519 or SPAKE2.
//! * **Authentication.** `tag = Poly1305(mac_key, SHA-256(new pad) || binding)` with a fresh
//!   32-byte one-time key from a MAC key slot of the existing pad. The receiver checks the
//!   sender's tag (on FINAL) in constant time before the pad may be installed. The tag is a
//!   one-time Wegman-Carter MAC, so forging it for a given 64-byte message is
//!   information-theoretically hard; but it covers `SHA-256(new pad)`, so the integrity of
//!   the new pad rests on SHA-256 second-preimage resistance. The receiver echoes the tag
//!   in CONFIRM and the sender compares it: that is a reflection of the same tag, not an
//!   independent proof. What proves the receiver to the sender is the re-paired AEAD
//!   (READY and CONFIRM open only under keys that include the pad bytes). The human verify
//!   compare stays as a second check.
//!
//! This crate does not know pads. The sender passes a [`RepairKey`] (the bytes and a
//! reference to them, from `vernam_otp::Pad::reserve_repair_bytes`); the receiver passes a
//! [`Resolver`] that turns the reference from the sealed META frame into the same bytes
//! (`vernam_otp::Pad::accept_repair_bytes`), burning them before it returns.

use poly1305::universal_hash::KeyInit;
use poly1305::Poly1305;
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

use crate::error::Result;

/// Largest reference carried in the META frame.
pub const MAX_REFERENCE: usize = 64;

/// The sender's re-pairing input.
pub struct RepairKey {
    /// Where the bytes lie in the existing pad (opaque here, at most [`MAX_REFERENCE`]
    /// bytes). Sealed in the META frame. Must not be empty.
    pub reference: Vec<u8>,
    pub secret: RepairSecret,
}

/// The pad bytes themselves.
pub struct RepairSecret {
    /// 32 never-used keystream bytes for the HKDF input.
    pub ikm: Zeroizing<[u8; 32]>,
    /// A one-time Poly1305 key `r || s`.
    pub mac_key: Zeroizing<[u8; 32]>,
}

impl std::fmt::Debug for RepairKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "RepairKey({} reference bytes)", self.reference.len())
    }
}

impl std::fmt::Debug for RepairSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RepairSecret(..)")
    }
}

/// The receiver's lookup: `(meta, reference) -> bytes`. `meta` is the sender's sealed
/// metadata blob, so the resolver can check the identities before it burns anything. It
/// runs once, after META and before any pad byte; an `Err` ends the transfer with it.
pub type Resolver<'a> = Box<dyn FnOnce(&[u8], &[u8]) -> Result<RepairSecret> + 'a>;

/// `Poly1305(mac_key, pad_hash || binding)` (SPEC-v0 5.14).
pub fn tag(mac_key: &[u8; 32], pad_hash: &[u8; 32], binding: &[u8; 32]) -> [u8; 16] {
    let mut msg = [0u8; 64];
    msg[..32].copy_from_slice(pad_hash);
    msg[32..].copy_from_slice(binding);
    Poly1305::new(mac_key.into()).compute_unpadded(&msg).into()
}

/// Constant-time check of [`tag`].
pub fn tag_ok(mac_key: &[u8; 32], pad_hash: &[u8; 32], binding: &[u8; 32], got: &[u8]) -> bool {
    got.len() == 16 && bool::from(tag(mac_key, pad_hash, binding).ct_eq(got))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tag is RFC 8439 Poly1305 over the 64-byte message (section 2.5.2 key).
    #[test]
    fn tag_is_poly1305_over_hash_and_binding() {
        let key = [7u8; 32];
        let (h, b) = ([1u8; 32], [2u8; 32]);
        let t = tag(&key, &h, &b);
        assert!(tag_ok(&key, &h, &b, &t));
        assert!(!tag_ok(&key, &b, &h, &t));
        assert!(!tag_ok(&[8u8; 32], &h, &b, &t));
        assert!(!tag_ok(&key, &h, &b, &t[..15]));
        let mut msg = [1u8; 64];
        msg[32..].fill(2);
        let direct: [u8; 16] = Poly1305::new((&key).into()).compute_unpadded(&msg).into();
        assert_eq!(t, direct);
    }
}
