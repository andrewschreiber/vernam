// SPDX-License-Identifier: AGPL-3.0-only
//! Human compare string shown on both screens after a transfer (SPEC-v0 5).

use std::fmt;
use std::sync::OnceLock;

use sha2::{Digest, Sha256};

/// The BIP-39 English list (2048 words, SHA-256 of the file
/// `2f5eed53a4727b4bf8880d8f3f199efc90e58503646d9ff8eff3a2ed3b24dbda`).
const WORDLIST_TXT: &str = include_str!("wordlist.txt");

pub fn wordlist() -> &'static [&'static str] {
    static LIST: OnceLock<Vec<&'static str>> = OnceLock::new();
    LIST.get_or_init(|| WORDLIST_TXT.lines().collect())
}

/// The first 48 bits of `SHA-256("vernam-verify" || pad_hash || binding)`, read big-endian,
/// shown two ways. `binding` is a per-session value from the key schedule: a relay that runs
/// one session with each device makes the two screens differ even if it forwards the pad.
#[derive(Clone, PartialEq, Eq)]
pub struct VerifyCode {
    /// The 48-bit value.
    pub value: u64,
    /// The top 44 bits as 4 words of 11 bits each.
    pub words: [&'static str; 4],
    /// `value mod 10^12`, zero-padded to 12 digits.
    pub digits: String,
}

impl VerifyCode {
    /// Digits grouped for reading aloud: `1234 5678 9012`.
    pub fn digits_grouped(&self) -> String {
        format!(
            "{} {} {}",
            &self.digits[..4],
            &self.digits[4..8],
            &self.digits[8..]
        )
    }

    pub fn words_joined(&self) -> String {
        self.words.join(" ")
    }
}

impl fmt::Debug for VerifyCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "VerifyCode({} / {})",
            self.words_joined(),
            self.digits_grouped()
        )
    }
}

/// The verify code for a pad hash and a session binding (SPEC-v0 5.8). Other transfer
/// modes (`vernam-optical`) use it so every mode shows the same kind of code.
pub fn verify_code(pad_hash: &[u8; 32], binding: &[u8; 32]) -> VerifyCode {
    let mut h = Sha256::new();
    h.update(b"vernam-verify");
    h.update(pad_hash);
    h.update(binding);
    let d = h.finalize();
    let mut be = [0u8; 8];
    be[2..].copy_from_slice(&d[..6]);
    let value = u64::from_be_bytes(be);
    let list = wordlist();
    let words = [0, 1, 2, 3].map(|i| list[((value >> (37 - 11 * i)) & 0x7ff) as usize]);
    VerifyCode {
        value,
        words,
        digits: format!("{:012}", value % 1_000_000_000_000),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wordlist_is_bip39() {
        let digest = Sha256::digest(WORDLIST_TXT.as_bytes());
        let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(
            hex,
            "2f5eed53a4727b4bf8880d8f3f199efc90e58503646d9ff8eff3a2ed3b24dbda"
        );
        assert_eq!(wordlist().len(), 2048);
    }

    /// Known answer computed outside Rust (node crypto) for pad_hash = SHA-256("abc"),
    /// binding = SHA-256("def").
    #[test]
    fn verify_code_known_answer() {
        let pad_hash: [u8; 32] = Sha256::digest(b"abc").into();
        let binding: [u8; 32] = Sha256::digest(b"def").into();
        let v = verify_code(&pad_hash, &binding);
        assert_eq!(v.value, KAT_VALUE);
        assert_eq!(v.words, KAT_WORDS);
        assert_eq!(v.digits, KAT_DIGITS);
    }

    const KAT_VALUE: u64 = 249_755_624_809_345;
    const KAT_WORDS: [&str; 4] = ["tobacco", "current", "spread", "either"];
    const KAT_DIGITS: &str = "755624809345";
}
