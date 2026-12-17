// SPDX-License-Identifier: AGPL-3.0-only
//! The hosted-push consent text: one source (`deploy/hosted/CONSENT.md`), embedded in the
//! core. The pinned hash makes every change to the text a deliberate edit of this test too.
//! Retired 2026-12-11: Vernam runs no hosted MollySocket, and neither app shows the text.

use vernam_push::{hosted_consent_sha256, HOSTED_CONSENT};

const PINNED_SHA256: &str = "8d2bce9789d5b7813bf398360cdf6db441b1a59ee8fe74568d256efb2bd30e31";

#[test]
fn the_core_holds_consent_md_byte_for_byte() {
    let file = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../deploy/hosted/CONSENT.md"
    ))
    .unwrap();
    assert_eq!(HOSTED_CONSENT, file);
    assert_eq!(
        hosted_consent_sha256(),
        PINNED_SHA256,
        "CONSENT.md changed: update PINNED_SHA256"
    );
}

#[test]
fn the_text_keeps_the_shape_both_apps_parse() {
    let lines: Vec<&str> = HOSTED_CONSENT.lines().collect();
    let start = lines
        .iter()
        .position(|l| l.trim() == "---")
        .expect("a --- line");
    let shown = &lines[start + 1..];
    assert!(shown.iter().any(|l| l.trim() == "## Turn on hosted push?"));
    let buttons = shown
        .iter()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap()
        .trim();
    assert_eq!(
        buttons,
        "[ Use my own server ]   [ No push ]   [ I understand, turn on hosted push ]"
    );
    assert!(shown
        .iter()
        .any(|l| l.starts_with("- **Delete your Signal account.**")));
}

#[test]
fn the_shown_text_is_the_same_on_both_platforms() {
    let shown = HOSTED_CONSENT.split_once("\n---\n").unwrap().1;
    // "iPhone" appears once, naming Apple as the iPhone's push service next to Google.
    assert_eq!(shown.matches("iPhone").count(), 1);
    assert!(shown.contains("Apple on an iPhone,\nGoogle on an Android phone."));
    assert!(shown.contains("To wake your phone when a message arrives"));
}
