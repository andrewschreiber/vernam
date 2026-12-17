// SPDX-License-Identifier: AGPL-3.0-only
//! The hosted-push consent text (SPEC-v0 section 6). The one source is
//! `deploy/hosted/CONSENT.md`; this crate embeds it at build time.
//!
//! Retired 2026-12-11: Vernam runs no hosted MollySocket (Andrew), and neither app shows this
//! text. It stays until the hosted parts of this crate and `vernam-ffi` are removed.
//!
//! The apps show the part after the first `---` line, word for word. `## ` is a heading, `- ` a
//! bullet, `**x**` bold, `` `x` `` monospace. The last line, `[ A ]   [ B ]   [ C ]`, gives
//! the three buttons in this order: use my own server, no push, accept.

use sha2::{Digest, Sha256};

/// `deploy/hosted/CONSENT.md`, byte for byte.
pub const HOSTED_CONSENT: &str = include_str!("../../../deploy/hosted/CONSENT.md");

/// Lowercase hex SHA-256 of [`HOSTED_CONSENT`]. An app that still bundles a copy compares
/// against it; a stored consent can record which text was accepted.
pub fn hosted_consent_sha256() -> String {
    Sha256::digest(HOSTED_CONSENT.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
