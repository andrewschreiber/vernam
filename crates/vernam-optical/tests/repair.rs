// SPDX-License-Identifier: AGPL-3.0-only
//! Re-pairing with an existing pad (SPEC-v0 5.14) in the optical session, at the message
//! level: the pad bytes key every message after META, END and DONE carry the one-time tag,
//! and every refusal fails the session before `Complete`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use rand_core::OsRng;
use vernam_optical::{Error, Geometry, Phase, Receiver, Resolver, Sender, SenderConfig};
use vernam_transfer::repair::{RepairKey, RepairSecret};
use zeroize::Zeroizing;

const REF: &[u8] = b"slot 9 of the old pad";
const META: &[u8] = b"VMT1 test metadata";

fn cfg() -> SenderConfig {
    SenderConfig {
        data: Geometry::DATA,
        target_frames: 3,
        meta: META.to_vec(),
    }
}

fn secret(ikm: u8, mac: u8) -> RepairSecret {
    RepairSecret {
        ikm: Zeroizing::new([ikm; 32]),
        mac_key: Zeroizing::new([mac; 32]),
    }
}

fn sender(repair: Option<(u8, u8)>) -> Sender {
    match repair {
        None => Sender::new(cfg(), &mut OsRng).unwrap(),
        Some((i, m)) => Sender::with_repair(
            cfg(),
            RepairKey {
                reference: REF.to_vec(),
                secret: secret(i, m),
            },
            &mut OsRng,
        )
        .unwrap(),
    }
}

/// A receiver; with `Some`, its resolver hands out these bytes and records that it ran.
fn receiver(repair: Option<(u8, u8)>, ran: &Arc<AtomicBool>) -> Receiver {
    match repair {
        None => Receiver::new(&mut OsRng),
        Some((i, m)) => {
            let ran = ran.clone();
            let resolver: Resolver = Box::new(move |meta: &[u8], reference: &[u8]| {
                ran.store(true, Ordering::SeqCst);
                assert_eq!(meta, META);
                assert_eq!(reference, REF);
                Ok(secret(i, m))
            });
            Receiver::with_repair(&mut OsRng, resolver)
        }
    }
}

/// Runs both sides with no loss until both complete or one fails (or 200 steps pass).
/// Returns the first fatal error of each side and the two pads.
fn drive(s: &mut Sender, r: &mut Receiver) -> (Option<Error>, Option<Error>, Vec<u8>, Vec<u8>) {
    let fatal = |e: Error| !matches!(e, Error::Malformed | Error::OtherSession | Error::Auth);
    let (mut se, mut re) = (None, None);
    let (mut sp, mut rp) = (Vec::new(), Vec::new());
    let mut n = 0u8;
    for _ in 0..200 {
        if s.status().phase == Phase::Complete && r.status().phase == Phase::Complete {
            break;
        }
        if s.status().phase == Phase::Failed || r.status().phase == Phase::Failed {
            break;
        }
        let payload = s.needs_payload().then(|| {
            n = n.wrapping_add(1);
            vec![n; s.payload_len()]
        });
        let (_, msg) = s.next_message(payload.as_deref()).unwrap();
        if let Err(e) = r.on_message(&msg) {
            if fatal(e.clone()) {
                re.get_or_insert(e);
            }
        }
        if let Some(c) = r.control_message() {
            if let Err(e) = s.on_message(&c) {
                if fatal(e.clone()) {
                    se.get_or_insert(e);
                }
            }
        }
        for f in s.take_confirmed() {
            sp.extend_from_slice(&f);
        }
        for f in r.take_confirmed() {
            rp.extend_from_slice(&f);
        }
    }
    (se, re, sp, rp)
}

#[test]
fn optical_top_up_round_trip() {
    let ran = Arc::new(AtomicBool::new(false));
    let (mut s, mut r) = (sender(Some((1, 2))), receiver(Some((1, 2)), &ran));
    let (se, re, sp, rp) = drive(&mut s, &mut r);
    assert_eq!((se, re), (None, None));
    assert!(ran.load(Ordering::SeqCst));
    assert_eq!(s.status().phase, Phase::Complete);
    assert_eq!(r.status().phase, Phase::Complete);
    assert_eq!(sp, rp);
    assert_eq!(sp.len(), 3 * s.payload_len());
    assert_eq!(s.status().verify, r.status().verify);
    assert_eq!(r.meta(), Some(META));
}

#[test]
fn optical_first_meeting_is_unchanged() {
    let ran = Arc::new(AtomicBool::new(false));
    let (mut s, mut r) = (sender(None), receiver(None, &ran));
    let (se, re, sp, rp) = drive(&mut s, &mut r);
    assert_eq!((se, re), (None, None));
    assert_eq!(r.status().phase, Phase::Complete);
    assert_eq!(sp, rp);
}

/// Different existing-pad bytes: the key check fails when META arrives, before any pad frame
/// is stored; the sender never streams (it waits for an ACK under the re-paired keys).
#[test]
fn optical_wrong_existing_pad_fails_before_any_pad_byte() {
    let ran = Arc::new(AtomicBool::new(false));
    let (mut s, mut r) = (sender(Some((1, 2))), receiver(Some((7, 2)), &ran));
    let (_, re, sp, rp) = drive(&mut s, &mut r);
    assert!(
        matches!(re, Some(Error::ExistingPad(ref w)) if w.contains("differ")),
        "{re:?}"
    );
    assert_eq!(r.status().phase, Phase::Failed);
    assert_eq!(s.status().phase, Phase::Meta);
    assert!(sp.is_empty() && rp.is_empty());
}

#[test]
fn optical_missing_existing_pad_on_either_side_fails() {
    let ran = Arc::new(AtomicBool::new(false));
    let (mut s, mut r) = (sender(None), receiver(Some((1, 2)), &ran));
    let (_, re, _, rp) = drive(&mut s, &mut r);
    assert!(matches!(re, Some(Error::ExistingPad(_))), "{re:?}");
    assert!(!ran.load(Ordering::SeqCst));
    assert!(rp.is_empty());

    let (mut s, mut r) = (sender(Some((1, 2))), receiver(None, &ran));
    let (_, re, _, rp) = drive(&mut s, &mut r);
    assert!(matches!(re, Some(Error::ExistingPad(_))), "{re:?}");
    assert!(rp.is_empty());
}

/// The sender knows the key bytes but not the one-time MAC key (or the receiver does not):
/// the tag on END fails the receiver, so neither side reaches `Complete`.
#[test]
fn optical_tag_without_the_mac_key_is_refused() {
    for (tx, rx) in [((1, 66), (1, 2)), ((1, 2), (1, 66))] {
        let ran = Arc::new(AtomicBool::new(false));
        let (mut s, mut r) = (sender(Some(tx)), receiver(Some(rx), &ran));
        let (_, re, _, _) = drive(&mut s, &mut r);
        assert!(
            matches!(re, Some(Error::ExistingPad(ref w)) if w.contains("tag")),
            "{re:?}"
        );
        assert_eq!(r.status().phase, Phase::Failed);
        assert_ne!(s.status().phase, Phase::Complete);
    }
}

#[test]
fn optical_resolver_refusal_fails_the_session() {
    let mut s = sender(Some((1, 2)));
    let resolver: Resolver = Box::new(|_, _| Err("those bytes are already used".into()));
    let mut r = Receiver::with_repair(&mut OsRng, resolver);
    let (_, re, _, _) = drive(&mut s, &mut r);
    assert_eq!(
        re,
        Some(Error::ExistingPad("those bytes are already used".into()))
    );
}

#[test]
fn optical_repair_reference_limits() {
    let long = RepairKey {
        reference: vec![1; 65],
        secret: secret(1, 2),
    };
    assert!(Sender::with_repair(cfg(), long, &mut OsRng).is_err());
    let big_meta = SenderConfig {
        meta: vec![0; vernam_optical::MAX_META],
        ..cfg()
    };
    let key = RepairKey {
        reference: REF.to_vec(),
        secret: secret(1, 2),
    };
    assert!(Sender::with_repair(big_meta, key, &mut OsRng).is_err());
}
