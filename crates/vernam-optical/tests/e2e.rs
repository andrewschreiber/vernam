// SPDX-License-Identifier: AGPL-3.0-only
//! End to end through images: the sender's frames are drawn, shot by the simulated camera
//! and decoded by the receiver; the receiver's ACK frames go back the same way (or, some of
//! the time, as bytes over a "local link"). Random frame drops on both paths.

mod common;

use common::{shoot, Impair, Rng};
use rand_core::OsRng;
use vernam_optical::{Decoder, Geometry, Phase, Receiver, Sender, SenderConfig};

#[test]
fn three_mib_through_the_camera_with_random_drops() {
    let mib = 3usize;
    let payload = vernam_optical::payload_len(Geometry::DATA);
    let target = (mib << 20).div_ceil(payload) as u64;
    let mut s = Sender::new(
        SenderConfig {
            data: Geometry::DATA,
            target_frames: target,
            meta: vec![1, 2, 3],
        },
        &mut OsRng,
    )
    .unwrap();
    let mut r = Receiver::new(&mut OsRng);
    let mut rng = Rng(77);
    let cam = Impair::cheap();
    let ack_cam = Impair {
        code_px: 600.0,
        ..Impair::cheap()
    };
    let (mut s_pad, mut r_pad) = (Vec::new(), Vec::new());
    let s_dec = Decoder::new(&s.expects());
    let mut r_dec = Decoder::new(&r.expects());
    let (mut shown, mut decoded, mut dropped, mut acks_optical) = (0u64, 0u64, 0u64, 0u64);
    let mut steps = 0usize;
    while !(s.status().phase == Phase::Complete && r.status().phase == Phase::Complete) {
        steps += 1;
        assert!(
            steps < 3 * target as usize + 400,
            "stuck: {:?} / {:?}",
            s.status(),
            r.status()
        );
        let p = s.needs_payload().then(|| {
            let mut p = vec![0u8; payload];
            rng.fill(&mut p);
            p
        });
        let frame = s.next_frame(p.as_deref(), 992).unwrap();
        shown += 1;
        // 15 % of the frames are missed (camera busy, motion, a torn exposure).
        if rng.f64() < 0.15 {
            dropped += 1;
        } else {
            let shot = shoot(&cam, &frame, None, &mut rng);
            if let Some(d) = r_dec.decode(&shot.image()) {
                decoded += 1;
                // Errors here mean "ignore this frame".
                let paired = r.expects().len();
                let _ = r.on_message(&d.message);
                if r.expects().len() != paired {
                    r_dec = Decoder::new(&r.expects()); // paired: now data frames too
                }
            }
        }
        // The receiver's screen changes every third slot. Half the ACKs travel optically,
        // half over the link; a fifth of each are lost.
        if steps.is_multiple_of(3) {
            if rng.f64() < 0.5 {
                if let Some(img) = r.control_frame(640) {
                    if rng.f64() >= 0.2 {
                        let shot = shoot(&ack_cam, &img, None, &mut rng);
                        if let Some(d) = s_dec.decode(&shot.image()) {
                            acks_optical += 1;
                            let _ = s.on_message(&d.message);
                        }
                    }
                }
            } else if let Some(m) = r.control_message() {
                if rng.f64() >= 0.2 {
                    let _ = s.on_message(&m);
                }
            }
        }
        for f in s.take_confirmed() {
            s_pad.extend_from_slice(&f);
        }
        for f in r.take_confirmed() {
            r_pad.extend_from_slice(&f);
        }
    }
    println!(
        "{target} frames ({} bytes): {shown} shown, {dropped} dropped, {decoded} decoded, \
         {acks_optical} optical ACKs, {} lost",
        s_pad.len(),
        s.status().frames_lost
    );
    assert_eq!(s_pad.len(), target as usize * payload);
    assert!(s_pad.len() >= mib << 20);
    assert_eq!(s_pad, r_pad);
    assert_eq!(s.status().verify, r.status().verify);
    assert!(s.status().verify.is_some());
    assert!(acks_optical > 0);
    assert_eq!(r.meta(), Some(&[1u8, 2, 3][..]));
}
