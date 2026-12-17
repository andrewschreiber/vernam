// SPDX-License-Identifier: AGPL-3.0-only
//! A camera simulator for the optical codec tests: a phone screen seen by a phone camera.
//!
//! Screen (sRGB pixels, optional RGB stripe subpixels and black matrix) -> random pose
//! (a pinhole camera looking at a tilted, rotated, shifted plane: a homography) -> area
//! sampling of each camera pixel (supersampled, so fine screen structure aliases into moire
//! as on a real sensor) -> optional rolling-shutter tear between two screen frames ->
//! colour crosstalk, white balance, exposure, vignetting (linear light) -> Gaussian lens
//! blur -> camera tone curve (gamma) and sensor noise -> 8-bit -> optional 2x downscale ->
//! optional JPEG-like coding (YCbCr 4:2:0, 8 x 8 DCT quantisation) -> RGB or YUV 4:2:0.
//!
//! Independent of the crate's internals on purpose (its own homography solve).

#![allow(dead_code, clippy::needless_range_loop)]

use vernam_optical::{CameraImage, PackedImage, PixelFormat, RgbImage, Yuv420Image};

/// splitmix64: a small deterministic generator for tests.
#[derive(Clone)]
pub struct Rng(pub u64);

impl Rng {
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    /// Uniform in [0, 1).
    pub fn f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
    /// Uniform in [-a, a].
    pub fn sym(&mut self, a: f64) -> f64 {
        (self.f64() * 2.0 - 1.0) * a
    }
    pub fn gauss(&mut self) -> f64 {
        let u = self.f64().max(1e-12);
        let v = self.f64();
        (-2.0 * u.ln()).sqrt() * (std::f64::consts::TAU * v).cos()
    }
    pub fn fill(&mut self, buf: &mut [u8]) {
        for b in buf.iter_mut() {
            *b = self.next_u64() as u8;
        }
    }
}

/// One set of impairments. Random parts (pose, tear row) are drawn per frame.
#[derive(Clone, Debug)]
pub struct Impair {
    pub cam_w: usize,
    pub cam_h: usize,
    /// Width of the whole code image (grid + margin) in camera pixels, before tilt.
    pub code_px: f64,
    /// Largest out-of-plane tilt, degrees (random direction).
    pub tilt_deg: f64,
    /// Largest in-plane rotation, degrees.
    pub rot_deg: f64,
    /// Largest shift of the code centre, as a fraction of the camera width.
    pub shift: f64,
    pub blur_sigma: f64,
    /// Sensor noise standard deviation, 8-bit units.
    pub noise: f64,
    /// Camera tone curve exponent (1 / 2.2 nominal).
    pub gamma: f64,
    /// White-balance gains (R, G, B), relative.
    pub wb: [f64; 3],
    /// Colour crosstalk: each channel mixes this fraction of the mean of all three.
    pub crosstalk: f64,
    /// Exposure: linear gain on the screen's white.
    pub exposure: f64,
    /// Brightness falloff at the corners (0 = none).
    pub vignette: f64,
    /// Draw the screen as RGB stripe subpixels with a black matrix (moire source).
    pub subpixels: bool,
    /// Supersampling per camera pixel axis (area integration).
    pub ss: usize,
    /// Simulate at 2x and box-downscale (an ISP scaler).
    pub downscale2: bool,
    /// JPEG-like quality (1..=100); `None` = no block coding.
    pub jpeg: Option<u32>,
    /// Output YUV 4:2:0 instead of packed RGB.
    pub yuv: bool,
    /// Rolling shutter: tear to the next screen frame at a random row.
    pub tear: bool,
}

impl Impair {
    /// A phone in a jig: the code fills most of a 1280 x 960 frame, mild everything.
    pub fn baseline() -> Impair {
        Impair {
            cam_w: 1280,
            cam_h: 960,
            code_px: 860.0,
            tilt_deg: 8.0,
            rot_deg: 4.0,
            shift: 0.03,
            blur_sigma: 0.7,
            noise: 3.0,
            gamma: 1.0 / 2.2,
            wb: [1.0, 1.0, 1.0],
            crosstalk: 0.1,
            exposure: 0.9,
            vignette: 0.2,
            subpixels: false,
            ss: 2,
            downscale2: false,
            jpeg: None,
            yuv: false,
            tear: false,
        }
    }

    /// Cheap and mild (end-to-end session tests): small camera, no supersampling.
    pub fn cheap() -> Impair {
        Impair {
            cam_w: 960,
            cam_h: 960,
            code_px: 860.0,
            ss: 1,
            blur_sigma: 0.6,
            ..Impair::baseline()
        }
    }
}

/// A simulated camera frame.
pub struct Shot {
    pub w: usize,
    pub h: usize,
    /// RGB8 (when not YUV).
    pub rgb: Vec<u8>,
    /// I420 planes (when YUV).
    pub y: Vec<u8>,
    pub u: Vec<u8>,
    pub v: Vec<u8>,
    pub yuv: bool,
}

impl Shot {
    pub fn image(&self) -> CameraImage<'_> {
        if self.yuv {
            CameraImage::Yuv420(Yuv420Image {
                width: self.w as u32,
                height: self.h as u32,
                y: &self.y,
                y_stride: self.w,
                u: &self.u,
                v: &self.v,
                uv_stride: self.w.div_ceil(2),
                uv_pixel_stride: 1,
                full_range: true,
            })
        } else {
            CameraImage::Packed(PackedImage {
                width: self.w as u32,
                height: self.h as u32,
                stride: self.w * 3,
                format: PixelFormat::Rgb,
                data: &self.rgb,
            })
        }
    }
}

fn srgb_to_linear(v: u8) -> f32 {
    let c = f32::from(v) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Homography mapping src[i] -> dst[i] (row-major, h[8] = 1).
pub fn homography(src: [[f64; 2]; 4], dst: [[f64; 2]; 4]) -> [f64; 9] {
    let mut a = [[0f64; 9]; 8];
    for i in 0..4 {
        let ([x, y], [u, v]) = (src[i], dst[i]);
        a[2 * i] = [x, y, 1.0, 0.0, 0.0, 0.0, -u * x, -u * y, u];
        a[2 * i + 1] = [0.0, 0.0, 0.0, x, y, 1.0, -v * x, -v * y, v];
    }
    for c in 0..8 {
        let p = (c..8)
            .max_by(|&i, &j| a[i][c].abs().total_cmp(&a[j][c].abs()))
            .unwrap();
        a.swap(c, p);
        for r in 0..8 {
            if r != c {
                let f = a[r][c] / a[c][c];
                for k in c..9 {
                    a[r][k] -= f * a[c][k];
                }
            }
        }
    }
    let h: Vec<f64> = (0..8).map(|i| a[i][8] / a[i][i]).collect();
    [h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7], 1.0]
}

/// The camera-to-screen homography for a random pose (screen image `side` px square).
fn pose(im: &Impair, side: f64, cw: f64, ch: f64, rng: &mut Rng) -> [f64; 9] {
    let f = 0.5 * cw / (35f64.to_radians().tan());
    let s = im.code_px * (cw / im.cam_w as f64) / side;
    for attempt in 0.. {
        let shrink = 0.92f64.powi(attempt);
        let dir = rng.f64() * std::f64::consts::TAU;
        let tilt = rng.f64().sqrt() * im.tilt_deg.to_radians();
        let (ax, ay) = (tilt * dir.cos(), tilt * dir.sin());
        let rz = rng.sym(im.rot_deg.to_radians());
        let (tx, ty) = (rng.sym(im.shift) * cw, rng.sym(im.shift) * cw);
        let corners = [[0.0, 0.0], [side, 0.0], [side, side], [0.0, side]];
        let mut dst = [[0f64; 2]; 4];
        let mut inside = true;
        for (i, &[x, y]) in corners.iter().enumerate() {
            let (px, py) = ((x - side / 2.0) * s * shrink, (y - side / 2.0) * s * shrink);
            // Ry(ay) * Rx(ax) * Rz(rz)
            let (x1, y1) = (px * rz.cos() - py * rz.sin(), px * rz.sin() + py * rz.cos());
            let (y2, z2) = (y1 * ax.cos(), y1 * ax.sin());
            let (x3, z3) = (
                x1 * ay.cos() + z2 * ay.sin(),
                -x1 * ay.sin() + z2 * ay.cos(),
            );
            let z = f + z3;
            let (u, v) = (f * (x3 + tx) / z + cw / 2.0, f * (y2 + ty) / z + ch / 2.0);
            inside &= u > 2.0 && v > 2.0 && u < cw - 2.0 && v < ch - 2.0;
            dst[i] = [u, v];
        }
        if inside || attempt > 40 {
            return homography(dst, corners);
        }
    }
    unreachable!()
}

/// Linear-light screen sample at continuous screen coordinates.
#[inline]
fn screen_at(img: &RgbImage, lut: &[f32; 256], sx: f64, sy: f64, sub: bool) -> [f32; 3] {
    let side = img.width as f64;
    if sx < 0.0 || sy < 0.0 || sx >= side || sy >= img.height as f64 {
        return [0.0; 3];
    }
    let (px, py) = (sx as usize, sy as usize);
    let o = (py * img.width as usize + px) * 3;
    let c = [
        lut[img.data[o] as usize],
        lut[img.data[o + 1] as usize],
        lut[img.data[o + 2] as usize],
    ];
    if !sub {
        return c;
    }
    let (fx, fy) = (sx - px as f64, sy - py as f64);
    let k = ((fx * 3.0) as usize).min(2);
    let in_stripe = (fx * 3.0).fract() < 0.8 && fy < 0.85;
    let mut out = [0f32; 3];
    if in_stripe {
        out[k] = c[k] * 3.0 / (0.8 * 0.85);
    }
    out
}

/// One camera frame of `frame` (and of `next` below a tear row, if tearing).
pub fn shoot(im: &Impair, frame: &RgbImage, next: Option<&RgbImage>, rng: &mut Rng) -> Shot {
    let k = if im.downscale2 { 2 } else { 1 };
    let (w, h) = (im.cam_w * k, im.cam_h * k);
    let hm = pose(im, frame.width as f64, w as f64, h as f64, rng);
    let mut lut = [0f32; 256];
    for (i, l) in lut.iter_mut().enumerate() {
        *l = srgb_to_linear(i as u8);
    }
    let tear_row = if im.tear {
        (0.2 + 0.6 * rng.f64()) * h as f64
    } else {
        f64::MAX
    };
    let ss = im.ss.max(1);
    let mut lin = vec![[0f32; 3]; w * h];
    for j in 0..h {
        for i in 0..w {
            let mut acc = [0f32; 3];
            for b in 0..ss {
                for a in 0..ss {
                    let cx = i as f64 + (a as f64 + 0.5) / ss as f64;
                    let cy = j as f64 + (b as f64 + 0.5) / ss as f64;
                    let wq = hm[6] * cx + hm[7] * cy + hm[8];
                    let sx = (hm[0] * cx + hm[1] * cy + hm[2]) / wq;
                    let sy = (hm[3] * cx + hm[4] * cy + hm[5]) / wq;
                    // A 6-row blend band around the tear: both frames partly exposed.
                    let mix = ((cy - tear_row) / 6.0 + 0.5).clamp(0.0, 1.0) as f32;
                    let src = if mix <= 0.0 {
                        frame
                    } else {
                        next.unwrap_or(frame)
                    };
                    let mut c = screen_at(src, &lut, sx, sy, im.subpixels);
                    if mix > 0.0 && mix < 1.0 {
                        let d = screen_at(frame, &lut, sx, sy, im.subpixels);
                        for q in 0..3 {
                            c[q] = c[q] * mix + d[q] * (1.0 - mix);
                        }
                    }
                    for q in 0..3 {
                        acc[q] += c[q];
                    }
                }
            }
            let n = (ss * ss) as f32;
            lin[j * w + i] = acc.map(|v| v / n);
        }
    }
    // Crosstalk, white balance, exposure, vignetting.
    let (cxm, cym) = (w as f32 / 2.0, h as f32 / 2.0);
    let r2max = cxm * cxm + cym * cym;
    let ct = im.crosstalk as f32;
    for j in 0..h {
        for i in 0..w {
            let p = &mut lin[j * w + i];
            let mean = (p[0] + p[1] + p[2]) / 3.0;
            let r2 = ((i as f32 - cxm).powi(2) + (j as f32 - cym).powi(2)) / r2max;
            let g = im.exposure as f32 * (1.0 - im.vignette as f32 * r2);
            for q in 0..3 {
                p[q] = ((1.0 - ct) * p[q] + ct * mean) * im.wb[q] as f32 * g;
            }
        }
    }
    let sigma = im.blur_sigma * k as f64;
    if sigma > 0.05 {
        blur(&mut lin, w, h, sigma as f32);
    }
    let mut rgb = vec![0u8; w * h * 3];
    let gamma = im.gamma as f32;
    for (o, p) in rgb.as_chunks_mut::<3>().0.iter_mut().zip(&lin) {
        for q in 0..3 {
            let v = 255.0 * p[q].clamp(0.0, 1.0).powf(gamma) + (im.noise * rng.gauss()) as f32;
            o[q] = v.round().clamp(0.0, 255.0) as u8;
        }
    }
    let (rgb, w, h) = if im.downscale2 {
        (half(&rgb, w, h), w / 2, h / 2)
    } else {
        (rgb, w, h)
    };
    finish(im, rgb, w, h)
}

/// 2x box downscale of RGB8.
fn half(rgb: &[u8], w: usize, h: usize) -> Vec<u8> {
    let (w2, h2) = (w / 2, h / 2);
    let mut out = vec![0u8; w2 * h2 * 3];
    for y in 0..h2 {
        for x in 0..w2 {
            for q in 0..3 {
                let at = |xx: usize, yy: usize| u32::from(rgb[(yy * w + xx) * 3 + q]);
                let s = at(2 * x, 2 * y)
                    + at(2 * x + 1, 2 * y)
                    + at(2 * x, 2 * y + 1)
                    + at(2 * x + 1, 2 * y + 1);
                out[(y * w2 + x) * 3 + q] = ((s + 2) / 4) as u8;
            }
        }
    }
    out
}

fn blur(img: &mut [[f32; 3]], w: usize, h: usize, sigma: f32) {
    let r = (3.0 * sigma).ceil() as isize;
    let kern: Vec<f32> = (-r..=r)
        .map(|x| (-(x * x) as f32 / (2.0 * sigma * sigma)).exp())
        .collect();
    let sum: f32 = kern.iter().sum();
    let kern: Vec<f32> = kern.iter().map(|v| v / sum).collect();
    let mut tmp = vec![[0f32; 3]; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0f32; 3];
            for (t, &kv) in kern.iter().enumerate() {
                let xx = (x as isize + t as isize - r).clamp(0, w as isize - 1) as usize;
                let p = img[y * w + xx];
                for q in 0..3 {
                    acc[q] += kv * p[q];
                }
            }
            tmp[y * w + x] = acc;
        }
    }
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0f32; 3];
            for (t, &kv) in kern.iter().enumerate() {
                let yy = (y as isize + t as isize - r).clamp(0, h as isize - 1) as usize;
                let p = tmp[yy * w + x];
                for q in 0..3 {
                    acc[q] += kv * p[q];
                }
            }
            img[y * w + x] = acc;
        }
    }
}

const LUMA_Q: [u16; 64] = [
    16, 11, 10, 16, 24, 40, 51, 61, 12, 12, 14, 19, 26, 58, 60, 55, 14, 13, 16, 24, 40, 57, 69, 56,
    14, 17, 22, 29, 51, 87, 80, 62, 18, 22, 37, 56, 68, 109, 103, 77, 24, 35, 55, 64, 81, 104, 113,
    92, 49, 64, 78, 87, 103, 121, 120, 101, 72, 92, 95, 98, 112, 100, 103, 99,
];
const CHROMA_Q: [u16; 64] = [
    17, 18, 24, 47, 99, 99, 99, 99, 18, 21, 26, 66, 99, 99, 99, 99, 24, 26, 56, 99, 99, 99, 99, 99,
    47, 66, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
];

/// YCbCr 4:2:0, optional DCT quantisation, then the requested output form.
fn finish(im: &Impair, rgb: Vec<u8>, w: usize, h: usize) -> Shot {
    if !im.yuv && im.jpeg.is_none() {
        return Shot {
            w,
            h,
            rgb,
            y: vec![],
            u: vec![],
            v: vec![],
            yuv: false,
        };
    }
    let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
    let mut yp = vec![0f32; w * h];
    let mut up = vec![0f32; cw * ch];
    let mut vp = vec![0f32; cw * ch];
    let mut cnt = vec![0f32; cw * ch];
    for y in 0..h {
        for x in 0..w {
            let o = (y * w + x) * 3;
            let (r, g, b) = (
                f32::from(rgb[o]),
                f32::from(rgb[o + 1]),
                f32::from(rgb[o + 2]),
            );
            yp[y * w + x] = 0.299 * r + 0.587 * g + 0.114 * b;
            let c = (y / 2) * cw + x / 2;
            up[c] += -0.168_736 * r - 0.331_264 * g + 0.5 * b + 128.0;
            vp[c] += 0.5 * r - 0.418_688 * g - 0.081_312 * b + 128.0;
            cnt[c] += 1.0;
        }
    }
    for c in 0..cw * ch {
        up[c] /= cnt[c];
        vp[c] /= cnt[c];
    }
    if let Some(q) = im.jpeg {
        let q = q.clamp(1, 100);
        let scale = if q < 50 { 5000 / q } else { 200 - 2 * q };
        let table = |base: &[u16; 64]| -> [f32; 64] {
            std::array::from_fn(|i| ((u32::from(base[i]) * scale + 50) / 100).clamp(1, 255) as f32)
        };
        dct_quantise(&mut yp, w, h, &table(&LUMA_Q));
        dct_quantise(&mut up, cw, ch, &table(&CHROMA_Q));
        dct_quantise(&mut vp, cw, ch, &table(&CHROMA_Q));
    }
    let to8 = |v: &[f32]| {
        v.iter()
            .map(|x| x.round().clamp(0.0, 255.0) as u8)
            .collect::<Vec<u8>>()
    };
    let (y8, u8p, v8) = (to8(&yp), to8(&up), to8(&vp));
    if im.yuv {
        return Shot {
            w,
            h,
            rgb: vec![],
            y: y8,
            u: u8p,
            v: v8,
            yuv: true,
        };
    }
    let mut out = vec![0u8; w * h * 3];
    for y in 0..h {
        for x in 0..w {
            let l = f32::from(y8[y * w + x]);
            let c = (y / 2) * cw + x / 2;
            let (u, v) = (f32::from(u8p[c]) - 128.0, f32::from(v8[c]) - 128.0);
            let px = [
                l + 1.402 * v,
                l - 0.344_136 * u - 0.714_136 * v,
                l + 1.772 * u,
            ];
            for q in 0..3 {
                out[(y * w + x) * 3 + q] = px[q].round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    Shot {
        w,
        h,
        rgb: out,
        y: vec![],
        u: vec![],
        v: vec![],
        yuv: false,
    }
}

/// 8 x 8 block DCT, quantise with `table`, inverse (edge blocks replicate the border).
fn dct_quantise(p: &mut [f32], w: usize, h: usize, table: &[f32; 64]) {
    let mut c = [[0f32; 8]; 8];
    for (u, row) in c.iter_mut().enumerate() {
        let a = if u == 0 {
            (1.0f32 / 8.0).sqrt()
        } else {
            (2.0f32 / 8.0).sqrt()
        };
        for (x, v) in row.iter_mut().enumerate() {
            *v = a * (((2 * x + 1) as f32 * u as f32 * std::f32::consts::PI) / 16.0).cos();
        }
    }
    for by in (0..h).step_by(8) {
        for bx in (0..w).step_by(8) {
            let mut b = [[0f32; 8]; 8];
            for (y, row) in b.iter_mut().enumerate() {
                for (x, v) in row.iter_mut().enumerate() {
                    let (xx, yy) = ((bx + x).min(w - 1), (by + y).min(h - 1));
                    *v = p[yy * w + xx] - 128.0;
                }
            }
            // F = C B C^T
            let mut t = [[0f32; 8]; 8];
            for u in 0..8 {
                for x in 0..8 {
                    t[u][x] = (0..8).map(|k| c[u][k] * b[k][x]).sum();
                }
            }
            let mut f = [[0f32; 8]; 8];
            for u in 0..8 {
                for v in 0..8 {
                    let val: f32 = (0..8).map(|k| t[u][k] * c[v][k]).sum();
                    let q = table[u * 8 + v];
                    f[u][v] = (val / q).round() * q;
                }
            }
            // B = C^T F C
            for x in 0..8 {
                for v in 0..8 {
                    t[x][v] = (0..8).map(|k| c[k][x] * f[k][v]).sum();
                }
            }
            for y in 0..8 {
                for x in 0..8 {
                    if by + y < h && bx + x < w {
                        let val: f32 = (0..8).map(|k| t[y][k] * c[k][x]).sum();
                        p[(by + y) * w + bx + x] = val + 128.0;
                    }
                }
            }
        }
    }
}

/// Bit errors between two symbol streams (6 bits per symbol).
pub fn bit_errors(a: &[u8], b: &[u8]) -> usize {
    a.iter()
        .zip(b)
        .map(|(x, y)| ((x ^ y) & 63).count_ones() as usize)
        .sum()
}
