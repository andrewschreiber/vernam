// SPDX-License-Identifier: AGPL-3.0-only
//! The optical codec through the camera simulator (tests/common).
//!
//! `cargo test -p vernam-optical --test codec -- --ignored --nocapture impairment_grid`
//! prints the decode rate and the raw bit-error rate over a grid of impairments.

mod common;

use common::{bit_errors, shoot, Impair, Rng};
use vernam_optical::{
    encode_message, message_symbols, CameraImage, Decoder, Geometry, Layout, PackedImage,
    PixelFormat, RgbImage,
};

/// Screen pixels per tile for a data frame: (120 + 4) * 8 = 992 px, a phone screen width.
const TILE_PX: u32 = 8;

fn packed(img: &RgbImage) -> CameraImage<'_> {
    CameraImage::Packed(PackedImage {
        width: img.width,
        height: img.height,
        stride: img.width as usize * 3,
        format: PixelFormat::Rgb,
        data: &img.data,
    })
}

fn random_message(layout: &Layout, rng: &mut Rng) -> Vec<u8> {
    let mut m = vec![0u8; layout.message_len()];
    rng.fill(&mut m);
    m
}

/// Rotates an RGB image by 90 degrees clockwise, optionally mirrored.
fn rotate(img: &RgbImage, mirror: bool) -> RgbImage {
    let (w, h) = (img.width as usize, img.height as usize);
    let mut data = vec![0u8; w * h * 3];
    for y in 0..h {
        for x in 0..w {
            let (nx, ny) = (h - 1 - y, x);
            let nx = if mirror { h - 1 - nx } else { nx };
            let (o, n) = ((y * w + x) * 3, (ny * h + nx) * 3);
            data[n..n + 3].copy_from_slice(&img.data[o..o + 3]);
        }
    }
    RgbImage {
        width: h as u32,
        height: w as u32,
        data,
    }
}

#[test]
fn clean_frames_round_trip_in_every_orientation() {
    let mut rng = Rng(1);
    for g in [Geometry::DATA, Geometry::CONTROL] {
        let layout = Layout::new(g);
        let dec = Decoder::new(&[Geometry::DATA, Geometry::CONTROL]);
        let msg = random_message(&layout, &mut rng);
        let img = encode_message(
            &layout,
            &msg,
            if g == Geometry::DATA { TILE_PX } else { 28 },
        );
        for (rot, mirror) in [(0, false), (1, false), (2, false), (3, true)] {
            let mut im = img.clone();
            for _ in 0..rot {
                im = rotate(&im, false);
            }
            if mirror {
                im = rotate(&im, true);
            }
            let out = dec
                .decode(&packed(&im))
                .unwrap_or_else(|| panic!("{g:?} rot {rot} mirror {mirror}"));
            assert_eq!(out.geometry, g);
            assert_eq!(out.message, msg);
            assert_eq!(out.corrected, 0);
        }
    }
}

#[test]
fn a_frame_is_refused_by_a_decoder_for_another_geometry() {
    let mut rng = Rng(2);
    let layout = Layout::new(Geometry::CONTROL);
    let img = encode_message(&layout, &random_message(&layout, &mut rng), 28);
    assert!(Decoder::new(&[Geometry::DATA])
        .decode(&packed(&img))
        .is_none());
}

/// Decodes `n` simulated shots; returns (decoded, symbols read, raw bit errors, bits read,
/// wrong accepted frames, corrected bytes).
fn run(
    im: &Impair,
    g: Geometry,
    n: usize,
    seed: u64,
) -> (usize, usize, usize, usize, usize, usize) {
    let mut rng = Rng(seed);
    let layout = Layout::new(g);
    let dec = Decoder::new(&[g]);
    let (mut ok, mut read, mut errs, mut bits, mut wrong, mut fixed) = (0, 0, 0, 0, 0, 0);
    for _ in 0..n {
        let msg = random_message(&layout, &mut rng);
        let img = encode_message(&layout, &msg, TILE_PX);
        let next_msg = random_message(&layout, &mut rng);
        let next = im.tear.then(|| encode_message(&layout, &next_msg, TILE_PX));
        let shot = shoot(im, &img, next.as_ref(), &mut rng);
        let cam = shot.image();
        if let Some(sf) = dec.read_symbols(&cam) {
            let truth = message_symbols(&layout, &msg);
            read += 1;
            errs += bit_errors(&sf.symbols, &truth);
            bits += truth.len() * 6;
        }
        if let Some(d) = dec.decode(&cam) {
            if d.message == msg || (im.tear && d.message == next_msg) {
                ok += 1;
                fixed += d.corrected;
            } else {
                wrong += 1;
            }
        }
    }
    (ok, read, errs, bits, wrong, fixed)
}

#[test]
fn baseline_camera_frames_decode() {
    let (ok, read, errs, bits, wrong, _) = run(&Impair::baseline(), Geometry::DATA, 6, 10);
    assert_eq!(wrong, 0);
    assert!(
        ok >= 5,
        "decoded {ok} of 6 (read {read}, raw BER {:.4})",
        errs as f64 / bits.max(1) as f64
    );
}

#[test]
fn yuv_jpeg_frames_decode() {
    let im = Impair {
        yuv: true,
        jpeg: Some(85),
        ..Impair::baseline()
    };
    let (ok, _, _, _, wrong, _) = run(&im, Geometry::DATA, 4, 11);
    assert_eq!(wrong, 0);
    assert!(ok >= 3, "decoded {ok} of 4");
}

#[test]
fn torn_frames_are_refused_or_decode_to_one_of_the_two() {
    let im = Impair {
        tear: true,
        ..Impair::baseline()
    };
    let (_, _, _, _, wrong, _) = run(&im, Geometry::DATA, 4, 12);
    assert_eq!(wrong, 0);
}

/// The impairment grid. Each row changes one thing from the baseline (a phone in a jig:
/// the code 860 px wide in a 1280 x 960 frame, 8 degree tilt, blur 0.7 px, noise 3).
#[test]
#[ignore = "slow report: run with --ignored --nocapture"]
fn impairment_grid() {
    let b = Impair::baseline;
    let rows: Vec<(String, Impair)> = vec![
        ("baseline".into(), b()),
        (
            "code 1000 px (8.1 px/tile)".into(),
            Impair {
                code_px: 1000.0,
                cam_w: 1440,
                cam_h: 1080,
                ..b()
            },
        ),
        (
            "code 700 px (5.6 px/tile)".into(),
            Impair {
                code_px: 700.0,
                ..b()
            },
        ),
        (
            "code 600 px (4.8 px/tile)".into(),
            Impair {
                code_px: 600.0,
                ..b()
            },
        ),
        (
            "code 520 px (4.2 px/tile)".into(),
            Impair {
                code_px: 520.0,
                ..b()
            },
        ),
        (
            "tilt 20 deg".into(),
            Impair {
                tilt_deg: 20.0,
                ..b()
            },
        ),
        (
            "tilt 30 deg".into(),
            Impair {
                tilt_deg: 30.0,
                ..b()
            },
        ),
        (
            "tilt 40 deg".into(),
            Impair {
                tilt_deg: 40.0,
                ..b()
            },
        ),
        (
            "rotation any (180 deg)".into(),
            Impair {
                rot_deg: 180.0,
                ..b()
            },
        ),
        (
            "blur 1.0 px".into(),
            Impair {
                blur_sigma: 1.0,
                ..b()
            },
        ),
        (
            "blur 1.3 px".into(),
            Impair {
                blur_sigma: 1.3,
                ..b()
            },
        ),
        (
            "blur 1.6 px".into(),
            Impair {
                blur_sigma: 1.6,
                ..b()
            },
        ),
        (
            "blur 2.0 px".into(),
            Impair {
                blur_sigma: 2.0,
                ..b()
            },
        ),
        ("noise 6".into(), Impair { noise: 6.0, ..b() }),
        ("noise 10".into(), Impair { noise: 10.0, ..b() }),
        ("noise 16".into(), Impair { noise: 16.0, ..b() }),
        (
            "gamma 1/1.6, WB 1.3/1/0.7".into(),
            Impair {
                gamma: 1.0 / 1.6,
                wb: [1.3, 1.0, 0.7],
                ..b()
            },
        ),
        (
            "gamma 1/3, WB 0.7/1/1.4".into(),
            Impair {
                gamma: 1.0 / 3.0,
                wb: [0.7, 1.0, 1.4],
                ..b()
            },
        ),
        (
            "crosstalk 0.25".into(),
            Impair {
                crosstalk: 0.25,
                ..b()
            },
        ),
        (
            "crosstalk 0.4".into(),
            Impair {
                crosstalk: 0.4,
                ..b()
            },
        ),
        (
            "under-exposed 0.35".into(),
            Impair {
                exposure: 0.35,
                ..b()
            },
        ),
        (
            "over-exposed 1.6".into(),
            Impair {
                exposure: 1.6,
                ..b()
            },
        ),
        (
            "vignette 0.5".into(),
            Impair {
                vignette: 0.5,
                ..b()
            },
        ),
        (
            "JPEG q90 4:2:0 (YUV out)".into(),
            Impair {
                jpeg: Some(90),
                yuv: true,
                ..b()
            },
        ),
        (
            "JPEG q75 4:2:0".into(),
            Impair {
                jpeg: Some(75),
                ..b()
            },
        ),
        (
            "JPEG q50 4:2:0".into(),
            Impair {
                jpeg: Some(50),
                ..b()
            },
        ),
        ("YUV 4:2:0 no DCT".into(), Impair { yuv: true, ..b() }),
        (
            "subpixel moire, 860 px".into(),
            Impair {
                subpixels: true,
                ss: 4,
                ..b()
            },
        ),
        (
            "subpixel moire, 700 px".into(),
            Impair {
                subpixels: true,
                ss: 4,
                code_px: 700.0,
                ..b()
            },
        ),
        (
            "2x downscale (ISP scaler)".into(),
            Impair {
                downscale2: true,
                ..b()
            },
        ),
        ("rolling-shutter tear".into(), Impair { tear: true, ..b() }),
        (
            "phone-like: tilt 15, blur 1.0, noise 6, q85 YUV, moire".into(),
            Impair {
                tilt_deg: 15.0,
                blur_sigma: 1.0,
                noise: 6.0,
                jpeg: Some(85),
                yuv: true,
                subpixels: true,
                ss: 3,
                ..b()
            },
        ),
        (
            "harsh: 650 px, tilt 25, blur 1.2, noise 8, q75, WB".into(),
            Impair {
                code_px: 650.0,
                tilt_deg: 25.0,
                blur_sigma: 1.2,
                noise: 8.0,
                jpeg: Some(75),
                wb: [1.2, 1.0, 0.8],
                crosstalk: 0.2,
                ..b()
            },
        ),
    ];
    let n: usize = std::env::var("OPTICAL_GRID_FRAMES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(8);
    println!(
        "\n| Impairment | Decoded | Anchors found | Raw BER | Bytes corrected / frame | Wrong |"
    );
    println!("|---|---|---|---|---|---|");
    for (i, (name, im)) in rows.iter().enumerate() {
        let (ok, read, errs, bits, wrong, fixed) = run(im, Geometry::DATA, n, 100 + i as u64);
        println!(
            "| {name} | {ok}/{n} | {read}/{n} | {} | {} | {wrong} |",
            if bits > 0 {
                format!("{:.2e}", errs as f64 / bits as f64)
            } else {
                "-".into()
            },
            if ok > 0 {
                format!("{:.0}", fixed as f64 / ok as f64)
            } else {
                "-".into()
            },
        );
        assert_eq!(wrong, 0, "{name}: a wrong frame was accepted");
    }
}
