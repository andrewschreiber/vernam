// SPDX-License-Identifier: AGPL-3.0-only
//! Decode time per frame (release build). Run niced, through the heavy-build lock:
//!
//! `scripts/heavy.sh nice -n 19 cargo run --release -j 4 -p vernam-optical --example decode_bench`
//!
//! Single-threaded. Prints the time to encode (draw) a data frame, to decode a camera frame
//! (RGB 1280 x 960 and YUV 4:2:0 1920 x 1080), and the throughput this allows.

#[path = "../tests/common/mod.rs"]
mod common;

use std::time::Instant;

use common::{shoot, Impair, Rng};
use vernam_optical::{encode_message, payload_len, Decoder, Geometry, Layout};

fn stats(mut v: Vec<f64>) -> (f64, f64, f64) {
    v.sort_by(|a, b| a.total_cmp(b));
    let mean = v.iter().sum::<f64>() / v.len() as f64;
    (v[v.len() / 2], mean, v[v.len() * 9 / 10])
}

fn main() {
    let frames: usize = std::env::var("BENCH_FRAMES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(24);
    let layout = Layout::new(Geometry::DATA);
    let dec = Decoder::new(&[Geometry::DATA, Geometry::CONTROL]);
    let mut rng = Rng(42);
    let payload = payload_len(Geometry::DATA);
    println!(
        "data frame: {} message bytes, {payload} pad bytes",
        layout.message_len()
    );

    let mut enc = Vec::new();
    let mut screens = Vec::new();
    for _ in 0..frames {
        let mut msg = vec![0u8; layout.message_len()];
        rng.fill(&mut msg);
        let t = Instant::now();
        let img = encode_message(&layout, &msg, 8);
        enc.push(t.elapsed().as_secs_f64() * 1e3);
        screens.push((msg, img));
    }
    let (m, a, p90) = stats(enc);
    println!("encode (draw 992 x 992): median {m:.2} ms, mean {a:.2} ms, p90 {p90:.2} ms");

    let cases = [
        ("RGB 1280x960, code 860 px", Impair::baseline()),
        (
            "YUV420 1920x1080, code 1000 px, JPEG-free",
            Impair {
                cam_w: 1920,
                cam_h: 1080,
                code_px: 1000.0,
                yuv: true,
                ..Impair::baseline()
            },
        ),
        (
            "phone-like YUV 1920x1080: tilt 15, blur 1.0, noise 6, q85",
            Impair {
                cam_w: 1920,
                cam_h: 1080,
                code_px: 1000.0,
                yuv: true,
                tilt_deg: 15.0,
                blur_sigma: 1.0,
                noise: 6.0,
                jpeg: Some(85),
                ..Impair::baseline()
            },
        ),
    ];
    for (name, im) in cases {
        let shots: Vec<_> = screens
            .iter()
            .map(|(_, s)| shoot(&im, s, None, &mut rng))
            .collect();
        // Warm up once.
        let _ = dec.decode(&shots[0].image());
        let mut times = Vec::new();
        let mut ok = 0;
        for (shot, (msg, _)) in shots.iter().zip(&screens) {
            let t = Instant::now();
            let out = dec.decode(&shot.image());
            times.push(t.elapsed().as_secs_f64() * 1e3);
            ok += usize::from(out.is_some_and(|d| &d.message == msg));
        }
        let (m, a, p90) = stats(times);
        println!(
            "decode {name}: {ok}/{frames} ok; median {m:.1} ms, mean {a:.1} ms, p90 {p90:.1} ms"
        );
        println!(
            "  one core keeps up with {:.1} camera frames/s = {:.0} KiB/s of pad if every frame is new",
            1e3 / m,
            1e3 / m * payload as f64 / 1024.0
        );
    }
    // A shot with no code in it (the cost of a miss).
    let blank = vernam_optical::RgbImage {
        width: 992,
        height: 992,
        data: vec![0; 992 * 992 * 3],
    };
    let shot = shoot(
        &Impair {
            cam_w: 1920,
            cam_h: 1080,
            yuv: true,
            ..Impair::baseline()
        },
        &blank,
        None,
        &mut rng,
    );
    let t = Instant::now();
    for _ in 0..8 {
        assert!(dec.decode(&shot.image()).is_none());
    }
    println!(
        "decode, no code in view (YUV 1920x1080): {:.1} ms",
        t.elapsed().as_secs_f64() * 1e3 / 8.0
    );
}
