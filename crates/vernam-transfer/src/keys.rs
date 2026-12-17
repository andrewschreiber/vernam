// SPDX-License-Identifier: AGPL-3.0-only
//! Session keys: transcript hash, HKDF, per-direction XChaCha20-Poly1305.

use chacha20poly1305::aead::{AeadInPlace, KeyInit};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use hkdf::Hkdf;
use sha2::{Digest, Sha256};
use x25519_dalek::{PublicKey, SharedSecret};
use zeroize::Zeroizing;

use crate::error::{Error, Result};

pub(crate) const DIR_S2R: u8 = 0;
pub(crate) const DIR_R2S: u8 = 1;

/// `SHA-256("vernam-xfer-2/transcript" || receiver_pub || u16 len || extra || header)`.
/// `extra` = the SPAKE2 messages (code mode), the receiver's session key (QR over TCP), or
/// empty (courier). The clear header carries the version, the mode and the sender's
/// ephemeral key (38 bytes); the pad length and metadata are in the sealed META frame.
pub(crate) fn transcript_hash(receiver_pub: &[u8; 32], pake: &[u8], header: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"vernam-xfer-2/transcript");
    h.update(receiver_pub);
    h.update((pake.len() as u16).to_le_bytes());
    h.update(pake);
    h.update(header);
    h.finalize().into()
}

pub(crate) fn check_contributory(ss: &SharedSecret) -> Result<()> {
    if ss.was_contributory() {
        Ok(())
    } else {
        Err(Error::WeakKey)
    }
}

pub(crate) fn pub_key(bytes: &[u8; 32]) -> PublicKey {
    PublicKey::from(*bytes)
}

/// One direction of the session: its own key, its own nonce space.
pub(crate) struct DirCipher {
    aead: XChaCha20Poly1305,
    dir: u8,
    transcript: [u8; 32],
}

pub(crate) struct SessionKeys {
    pub s2r: DirCipher,
    pub r2s: DirCipher,
    /// Session value folded into the human verify code, so two sessions spliced by a relay
    /// show different codes even when they carry the same pad.
    pub binding: [u8; 32],
    /// `okm[96..128]`: a key-check value. Only a re-paired session's (SPEC-v0 5.14) is sent,
    /// so the receiver can tell a wrong existing pad from tampering.
    pub check: [u8; 32],
    /// The length-prefixed HKDF input, kept for [`SessionKeys::repaired`].
    ikm: Zeroizing<Vec<u8>>,
    transcript: [u8; 32],
}

/// `HKDF-SHA256(ikm = lp(secret) || lp(dh_1) || .. || lp(dh_n), salt = "vernam-xfer-2",
/// info = transcript_hash)`, `lp(x) = u16 LE len(x) || x`, expanded to 128 bytes: `[0..32]`
/// the sender-to-receiver key, `[32..64]` the receiver-to-sender key, `[64..96]` the
/// verify-code binding, `[96..128]` the key check. The length prefixes (version 2, research
/// 17 B14) make the split of the input unambiguous whatever part sizes a later version adds.
pub(crate) fn derive(
    secret: &[u8; 32],
    dhs: &[&SharedSecret],
    transcript: [u8; 32],
) -> SessionKeys {
    let mut ikm = Zeroizing::new(Vec::with_capacity(34 * (2 + dhs.len())));
    let parts = std::iter::once(&secret[..]).chain(dhs.iter().map(|dh| &dh.as_bytes()[..]));
    for part in parts {
        push_lp(&mut ikm, part);
    }
    expand(ikm, transcript)
}

fn push_lp(ikm: &mut Vec<u8>, part: &[u8]) {
    ikm.extend_from_slice(&(part.len() as u16).to_le_bytes());
    ikm.extend_from_slice(part);
}

fn expand(ikm: Zeroizing<Vec<u8>>, transcript: [u8; 32]) -> SessionKeys {
    let hk = Hkdf::<Sha256>::new(Some(b"vernam-xfer-2"), &ikm[..]);
    let mut okm = Zeroizing::new([0u8; 128]);
    hk.expand(&transcript, &mut okm[..])
        .expect("128 bytes is a valid HKDF-SHA256 length");
    let mut binding = [0u8; 32];
    binding.copy_from_slice(&okm[64..96]);
    let mut check = [0u8; 32];
    check.copy_from_slice(&okm[96..]);
    let mk = |k: &[u8], dir| DirCipher {
        aead: XChaCha20Poly1305::new_from_slice(k).expect("32-byte key"),
        dir,
        transcript,
    };
    SessionKeys {
        s2r: mk(&okm[..32], DIR_S2R),
        r2s: mk(&okm[32..64], DIR_R2S),
        binding,
        check,
        ikm,
        transcript,
    }
}

impl SessionKeys {
    /// The re-paired session keys (SPEC-v0 5.14): the same HKDF with `lp(pad_ikm)` (32
    /// never-used bytes of the existing pad) appended to the input, and info =
    /// `SHA-256("vernam-xfer-2/repair" || transcript_hash || u16 len || reference)`. Every
    /// frame after META uses them.
    pub(crate) fn repaired(&self, pad_ikm: &[u8; 32], reference: &[u8]) -> SessionKeys {
        let mut ikm = Zeroizing::new(Vec::with_capacity(self.ikm.len() + 34));
        ikm.extend_from_slice(&self.ikm);
        push_lp(&mut ikm, pad_ikm);
        let mut h = Sha256::new();
        h.update(b"vernam-xfer-2/repair");
        h.update(self.transcript);
        h.update((reference.len() as u16).to_le_bytes());
        h.update(reference);
        expand(ikm, h.finalize().into())
    }
}

impl DirCipher {
    /// Nonce = direction byte || chunk index (u64 LE) || zero fill to 24 bytes.
    fn nonce(&self, index: u64) -> XNonce {
        let mut n = [0u8; 24];
        n[0] = self.dir;
        n[1..9].copy_from_slice(&index.to_le_bytes());
        n.into()
    }

    /// AAD = transcript (header) hash || frame type.
    fn aad(&self, ftype: u8) -> [u8; 33] {
        let mut a = [0u8; 33];
        a[..32].copy_from_slice(&self.transcript);
        a[32] = ftype;
        a
    }

    /// Encrypt `buf` in place and append the 16-byte tag. `buf` must have 16 bytes of spare
    /// capacity, so the plaintext is never copied into a new allocation.
    pub fn seal(&self, index: u64, ftype: u8, buf: &mut Vec<u8>) {
        debug_assert!(buf.capacity() - buf.len() >= 16);
        self.aead
            .encrypt_in_place(&self.nonce(index), &self.aad(ftype), buf)
            .expect("encryption with spare capacity cannot fail");
    }

    pub fn open(&self, index: u64, ftype: u8, buf: &mut Vec<u8>) -> Result<()> {
        self.aead
            .decrypt_in_place(&self.nonce(index), &self.aad(ftype), buf)
            .map_err(|_| Error::Auth)
    }
}
