// SPDX-License-Identifier: AGPL-3.0-only
//! The optical session at the message level (no images): frame loss, duplicates, late
//! frames, lost ACKs, tampering, other sessions, a forged HELLO.

mod common;

use common::Rng;
use rand_core::OsRng;
use sha2::{Digest, Sha256};
use vernam_optical::{Error, FrameKind, Geometry, Phase, Receiver, Sender, SenderConfig};
use zeroize::Zeroizing;

fn sender(target: u64) -> Sender {
    Sender::new(
        SenderConfig {
            data: Geometry::DATA,
            target_frames: target,
            meta: b"VMT1 test metadata".to_vec(),
        },
        &mut OsRng,
    )
    .unwrap()
}

struct Lossy {
    drop_data: f64,
    drop_ack: f64,
    /// Chance a data frame is held back and delivered a few steps later.
    late: f64,
    /// Chance a data frame is delivered twice (the camera caught it twice).
    dup: f64,
}

struct Outcome {
    s_pad: Vec<u8>,
    r_pad: Vec<u8>,
    s: Sender,
    r: Receiver,
    steps: usize,
}

fn drain(v: Vec<Zeroizing<Vec<u8>>>, into: &mut Vec<u8>) {
    for p in v {
        into.extend_from_slice(&p);
    }
}

fn run(target: u64, loss: &Lossy, seed: u64) -> Outcome {
    let mut rng = Rng(seed);
    let mut s = sender(target);
    let mut r = Receiver::new(&mut OsRng);
    let (mut s_pad, mut r_pad) = (Vec::new(), Vec::new());
    let mut delayed: Vec<(usize, Vec<u8>)> = Vec::new();
    let mut steps = 0;
    while !(s.status().phase == Phase::Complete && r.status().phase == Phase::Complete) {
        steps += 1;
        assert!(
            steps < 20 * target as usize + 2000,
            "stuck: {:?} / {:?}",
            s.status(),
            r.status()
        );
        let payload = s.needs_payload().then(|| {
            let mut p = vec![0u8; s.payload_len()];
            rng.fill(&mut p);
            p
        });
        let (g, msg) = s.next_message(payload.as_deref()).unwrap();
        let is_data = g == Geometry::DATA;
        if is_data && rng.f64() < loss.drop_data {
            // lost
        } else if is_data && rng.f64() < loss.late {
            delayed.push((steps + 1 + (rng.next_u64() % 6) as usize, msg));
        } else {
            r.on_message(&msg).unwrap();
            if is_data && rng.f64() < loss.dup {
                r.on_message(&msg).unwrap();
            }
        }
        let due: Vec<Vec<u8>> = {
            let (now, later): (Vec<_>, Vec<_>) = delayed.drain(..).partition(|(t, _)| *t <= steps);
            delayed = later;
            now.into_iter().map(|(_, m)| m).collect()
        };
        for m in due {
            r.on_message(&m).unwrap();
        }
        // The receiver refreshes its screen every other slot.
        if steps.is_multiple_of(2) {
            if let Some(c) = r.control_message() {
                if rng.f64() >= loss.drop_ack {
                    s.on_message(&c).unwrap();
                }
            }
        }
        drain(s.take_confirmed(), &mut s_pad);
        drain(r.take_confirmed(), &mut r_pad);
    }
    Outcome {
        s_pad,
        r_pad,
        s,
        r,
        steps,
    }
}

#[test]
fn lossless_session_delivers_the_target() {
    let o = run(
        20,
        &Lossy {
            drop_data: 0.0,
            drop_ack: 0.0,
            late: 0.0,
            dup: 0.0,
        },
        1,
    );
    let st = o.s.status();
    assert_eq!(o.s_pad.len(), 20 * st.payload_len);
    assert_eq!(o.s_pad, o.r_pad);
    assert_eq!(st.frames_lost, 0);
    assert_eq!(o.r.meta(), Some(&b"VMT1 test metadata"[..]));
    let (vs, vr) = (st.verify.unwrap(), o.r.status().verify.unwrap());
    assert_eq!(vs, vr);
    assert_eq!(o.s.pad_hash(), o.r.pad_hash());
    assert_eq!(
        o.s.pad_hash().unwrap(),
        <[u8; 32]>::from(Sha256::digest(&o.s_pad))
    );
}

#[test]
fn heavy_loss_late_and_duplicate_frames_still_agree() {
    for seed in 0..6 {
        let o = run(
            150,
            &Lossy {
                drop_data: 0.3,
                drop_ack: 0.5,
                late: 0.15,
                dup: 0.2,
            },
            100 + seed,
        );
        assert_eq!(o.s_pad.len(), 150 * o.s.payload_len());
        assert_eq!(o.s_pad, o.r_pad, "seed {seed}");
        assert_eq!(o.s.status().verify, o.r.status().verify);
        let lost = o.s.status().frames_lost;
        assert!(lost > 20, "seed {seed}: only {lost} lost");
        assert!(o.steps > 150);
    }
}

#[test]
fn every_lost_frame_is_skipped_by_both_sides() {
    // Drop every data frame whose index is odd: the pad is exactly the even ones.
    let mut rng = Rng(3);
    let mut s = sender(10);
    let mut r = Receiver::new(&mut OsRng);
    let mut sent: Vec<(u64, Vec<u8>)> = Vec::new();
    let mut index = 0u64;
    let (mut s_pad, mut r_pad) = (Vec::new(), Vec::new());
    for _ in 0..400 {
        let payload = s.needs_payload().then(|| {
            let mut p = vec![0u8; s.payload_len()];
            rng.fill(&mut p);
            p
        });
        let (_, msg) = s.next_message(payload.as_deref()).unwrap();
        if let Some(p) = payload {
            sent.push((index, p));
            index += 1;
            if index.is_multiple_of(2) {
                continue; // index - 1 was odd: lost
            }
        }
        r.on_message(&msg).unwrap();
        if let Some(c) = r.control_message() {
            s.on_message(&c).unwrap();
        }
        drain(s.take_confirmed(), &mut s_pad);
        drain(r.take_confirmed(), &mut r_pad);
        if s.status().phase == Phase::Complete {
            break;
        }
    }
    assert_eq!(s.status().phase, Phase::Complete);
    let expect: Vec<u8> = sent
        .iter()
        .filter(|(i, _)| i % 2 == 0)
        .take(10)
        .flat_map(|(_, p)| p.clone())
        .collect();
    assert_eq!(s_pad, expect);
    assert_eq!(r_pad, expect);
}

/// Pairs a sender and a receiver up to streaming.
fn paired(target: u64) -> (Sender, Receiver) {
    let mut s = sender(target);
    let mut r = Receiver::new(&mut OsRng);
    while s.status().phase != Phase::Streaming {
        let (_, m) = s.next_message(None).unwrap();
        r.on_message(&m).unwrap();
        if let Some(c) = r.control_message() {
            s.on_message(&c).unwrap();
        }
    }
    (s, r)
}

#[test]
fn tampered_and_foreign_frames_are_refused() {
    let (mut s, mut r) = paired(4);
    let payload = vec![7u8; s.payload_len()];
    let (_, mut msg) = s.next_message(Some(&payload)).unwrap();
    assert_eq!(FrameKind::of(&msg), Some(FrameKind::Data));
    let last = msg.len() - 1;
    msg[last] ^= 1;
    assert_eq!(r.on_message(&msg), Err(Error::Auth));
    msg[last] ^= 1;
    msg[30] ^= 0x10;
    assert_eq!(r.on_message(&msg), Err(Error::Auth));
    // A frame from another session (another sender on another screen).
    let (mut s2, _r2) = paired(4);
    let (_, other) = s2.next_message(Some(&payload)).unwrap();
    assert_eq!(r.on_message(&other), Err(Error::OtherSession));
    // Neither failed the session.
    assert_eq!(r.status().phase, Phase::Streaming);
    assert_eq!(s.status().phase, Phase::Streaming);
    // Payload checks.
    assert!(matches!(
        s.next_message(Some(&payload[1..])),
        Err(Error::Payload(_))
    ));
    assert!(matches!(s.next_message(None), Err(Error::Payload(_))));
}

/// Someone who did not see the sender's screen (a radio attacker on the ACK link) does not
/// know the pairing secret, so a HELLO built from a guessed secret fails.
#[test]
fn hello_without_the_screen_secret_is_refused() {
    let mut s = sender(4);
    let (_, mut pair) = s.next_message(None).unwrap();
    assert_eq!(FrameKind::of(&pair), Some(FrameKind::Pair));
    // The attacker knows the format and the public key, not the 32-byte secret at 25..57.
    for b in &mut pair[25..57] {
        *b = 0x42;
    }
    let sum = Sha256::new_with_prefix(b"vernam-optical-1/pair")
        .chain_update(&pair[..89])
        .finalize();
    pair[89..97].copy_from_slice(&sum[..8]);
    let mut attacker = Receiver::new(&mut OsRng);
    attacker.on_message(&pair).unwrap();
    let hello = attacker.control_message().unwrap();
    assert_eq!(s.on_message(&hello), Err(Error::Auth));
    assert_eq!(s.status().phase, Phase::Pairing);
}

#[test]
fn a_corrupted_pairing_frame_is_ignored() {
    let mut s = sender(4);
    let (_, mut pair) = s.next_message(None).unwrap();
    pair[40] ^= 1;
    let mut r = Receiver::new(&mut OsRng);
    assert_eq!(r.on_message(&pair), Err(Error::Malformed));
    assert_eq!(r.status().phase, Phase::Pairing);
}

#[test]
fn configuration_is_checked() {
    let bad = |data, target, meta: usize| {
        Sender::new(
            SenderConfig {
                data,
                target_frames: target,
                meta: vec![0; meta],
            },
            &mut OsRng,
        )
        .err()
    };
    assert!(bad(Geometry::DATA, 0, 0).is_some());
    assert!(bad(Geometry::CONTROL, 4, 0).is_some());
    assert!(bad(Geometry::DATA, 4, vernam_optical::MAX_META + 1).is_some());
    assert!(bad(Geometry::DATA, 4, vernam_optical::MAX_META).is_none());
}
