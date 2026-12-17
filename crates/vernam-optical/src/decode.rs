// SPDX-License-Identifier: AGPL-3.0-only
//! Camera image to frame message: anchors, orientation, calibration, tile classification,
//! Reed-Solomon.
//!
//! 1. Four anchors ([`crate::finder`]): a coarse search on a half-resolution whiteness plane,
//!    each centre refined at full resolution; a full-resolution search if that fails.
//! 2. Grid size from the anchor spacing in modules; pick the matching expected geometry.
//! 3. For each of the 8 ways the four anchors can map to the grid corners (rotations and
//!    mirrors), a homography; the one whose pilots match is the orientation.
//! 4. White and black references from the anchors; every tile sampled (a small square of
//!    four bilinear samples) at its centre (hue) and its four quadrant centres
//!    (brightness), in linear light.
//! 5. Hue: k-means in rg-chromaticity seeded by the pilots' colours. Brightness: an
//!    inter-quadrant equaliser against lens blur (strength chosen per frame from four), then
//!    a two-cluster threshold per screen region and colour (vignetting, uneven light).
//! 6. Symbols to codewords, error correction.

use crate::finder::{self, Anchor};
use crate::homography::{self, Homography};
use crate::image::CameraImage;
use crate::layout::{corner_tile, Geometry, Layout, PILOTS_PER_CORNER};
use crate::render::quadrant_bit;

/// A frame read from a camera image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedFrame {
    pub geometry: Geometry,
    /// The frame message, [`Layout::message_len`] bytes (zero-filled past the content).
    pub message: Vec<u8>,
    /// Bytes the error correction repaired (a signal-quality measure).
    pub corrected: usize,
}

/// The tile symbols read from an image, before error correction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SymbolFrame {
    pub geometry: Geometry,
    /// One 6-bit symbol per data tile, raster order.
    pub symbols: Vec<u8>,
    /// Pilots (of 24) that matched in the chosen orientation.
    pub pilot_matches: u32,
}

/// Decodes camera images for a fixed set of expected geometries. Build once, reuse.
#[derive(Debug, Clone)]
pub struct Decoder {
    layouts: Vec<Layout>,
}

impl Decoder {
    /// A decoder that accepts frames of any of `geometries` (invalid ones are skipped).
    pub fn new(geometries: &[Geometry]) -> Decoder {
        Decoder {
            layouts: geometries
                .iter()
                .filter(|g| g.is_valid())
                .map(|&g| Layout::new(g))
                .collect(),
        }
    }

    /// The frame in `img`, or `None` if no frame of an expected geometry decodes cleanly.
    pub fn decode(&self, img: &CameraImage<'_>) -> Option<DecodedFrame> {
        let (layout, sf) = self.read(img)?;
        let (message, corrected) = layout.correct(layout.symbols_to_codewords(&sf.symbols))?;
        Some(DecodedFrame {
            geometry: sf.geometry,
            message,
            corrected,
        })
    }

    /// The raw tile symbols in `img` (no error correction), for diagnostics and tests.
    pub fn read_symbols(&self, img: &CameraImage<'_>) -> Option<SymbolFrame> {
        self.read(img).map(|(_, sf)| sf)
    }

    fn read(&self, img: &CameraImage<'_>) -> Option<(&Layout, SymbolFrame)> {
        if !img.is_valid() || self.layouts.is_empty() {
            return None;
        }
        let (w, h) = (img.width() as usize, img.height() as usize);
        let anchors = locate(img, w, h)?;
        let layout = self.pick_layout(&anchors)?;
        let (hm, pilot_matches) = orient(img, layout, &anchors)?;
        let symbols = classify(img, layout, &hm)?;
        Some((
            layout,
            SymbolFrame {
                geometry: layout.geometry,
                symbols,
                pilot_matches,
            },
        ))
    }

    /// The expected geometry whose grid matches the anchor spacing (within 20 %).
    fn pick_layout(&self, a: &[Anchor; 4]) -> Option<&Layout> {
        let module = a.iter().map(|p| p.module).sum::<f32>() / 4.0;
        let side = (0..4)
            .map(|i| {
                let (p, q) = (a[i], a[(i + 1) % 4]);
                (p.x - q.x).hypot(p.y - q.y)
            })
            .sum::<f32>()
            / 4.0;
        let est = side / module + 7.0;
        self.layouts
            .iter()
            .map(|l| (l, (est / f32::from(l.geometry.grid) - 1.0).abs()))
            .filter(|&(_, err)| err < 0.2)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(l, _)| l)
    }
}

/// The four anchors, in image coordinates. A coarse search on a half-resolution whiteness
/// plane, then each centre refined at full resolution in a window around it. Falls back to a
/// full-resolution search (small codes, whose anchor modules are only a few pixels).
fn locate(img: &CameraImage<'_>, w: usize, h: usize) -> Option<[Anchor; 4]> {
    let (half, hw, hh) = img.whiteness(0, 0, w, h, 2);
    if let Some(coarse) = finder::find(&half, hw, hh) {
        // Half-plane pixel (i, j) is centred on image (2i + 0.5, 2j + 0.5).
        let refined: Option<Vec<Anchor>> = coarse
            .iter()
            .map(|a| {
                let (x, y, m) = (2.0 * a.x + 0.5, 2.0 * a.y + 0.5, 2.0 * a.module);
                let r = (6.0 * m) as usize;
                let (x0, y0) = (
                    (x as usize).saturating_sub(r),
                    (y as usize).saturating_sub(r),
                );
                let (patch, pw, ph) = img.whiteness(x0, y0, 2 * r, 2 * r, 1);
                let (px, py) = (x - x0 as f32 - 0.5, y - y0 as f32 - 0.5);
                finder::refine(&patch, pw, ph, px, py, m).map(|f| Anchor {
                    x: f.x + x0 as f32 + 0.5,
                    y: f.y + y0 as f32 + 0.5,
                    hits: a.hits,
                    ..f
                })
            })
            .collect();
        if let Some(r) = refined {
            return Some([r[0], r[1], r[2], r[3]]);
        }
    }
    let (full, fw, fh) = img.whiteness(0, 0, w, h, 1);
    finder::find(&full, fw, fh).map(|a| {
        a.map(|a| Anchor {
            x: a.x + 0.5,
            y: a.y + 0.5,
            ..a
        })
    })
}

/// Grid coordinates (tile units) of the anchor centres TL, TR, BR, BL.
fn anchor_grid(g: u16) -> [[f64; 2]; 4] {
    let (a, b) = (3.5, f64::from(g) - 3.5);
    [[a, a], [b, a], [b, b], [a, b]]
}

#[inline]
fn project(hm: &Homography, gx: f64, gy: f64) -> (f32, f32) {
    let (x, y) = homography::apply(hm, gx, gy);
    (x as f32, y as f32)
}

/// Raw brightness (sum of channels) of the four quadrants of tile `(tx, ty)`.
fn raw_quads(img: &CameraImage<'_>, hm: &Homography, tx: u16, ty: u16) -> [f32; 4] {
    [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(qx, qy)| {
        let (x, y) = project(
            hm,
            f64::from(tx) + 0.25 + 0.5 * f64::from(qx),
            f64::from(ty) + 0.25 + 0.5 * f64::from(qy),
        );
        img.rgb_bilinear(x, y).iter().sum()
    })
}

/// The nibble of the two brightest quadrants.
fn top_two(q: [f32; 4]) -> u8 {
    let mut idx = [0usize, 1, 2, 3];
    idx.sort_by(|&a, &b| q[b].total_cmp(&q[a]));
    let bit = |i: usize| 1u8 << quadrant_bit(i % 2, i / 2);
    bit(idx[0]) | bit(idx[1])
}

/// Tries the 8 corner assignments; returns the homography (grid to image) whose pilots
/// match best, if at least 18 of 24 match and the runner-up is clearly worse.
fn orient(img: &CameraImage<'_>, layout: &Layout, a: &[Anchor; 4]) -> Option<(Homography, u32)> {
    let src = anchor_grid(layout.geometry.grid);
    let mut scores: Vec<(u32, Homography)> = Vec::with_capacity(8);
    for mirror in [false, true] {
        for rot in 0..4 {
            let dst: [[f64; 2]; 4] = std::array::from_fn(|c| {
                let i = if mirror {
                    (rot + 4 - c) % 4
                } else {
                    (c + rot) % 4
                };
                [f64::from(a[i].x), f64::from(a[i].y)]
            });
            let Some(hm) = homography::from_points(&src, &dst) else {
                continue;
            };
            let score = layout
                .pilots
                .iter()
                .filter(|&&((tx, ty), sym)| top_two(raw_quads(img, &hm, tx, ty)) == sym >> 2)
                .count() as u32;
            scores.push((score, hm));
        }
    }
    scores.sort_by_key(|x| std::cmp::Reverse(x.0));
    let best = scores.first()?;
    let runner = scores.get(1).map_or(0, |s| s.0);
    let need = (layout.pilots.len() * 3 / 4) as u32;
    (best.0 >= need && runner + 4 <= best.0).then_some((best.1, best.0))
}

/// Mean RGB at grid points.
fn mean_rgb(img: &CameraImage<'_>, hm: &Homography, pts: &[(f64, f64)]) -> [f32; 3] {
    let mut acc = [0f32; 3];
    for &(gx, gy) in pts {
        let (x, y) = project(hm, gx, gy);
        let c = img.rgb_bilinear(x, y);
        for k in 0..3 {
            acc[k] += c[k];
        }
    }
    acc.map(|v| v / pts.len() as f32)
}

/// White (anchor cores) and black (anchor inner rings) references.
fn references(img: &CameraImage<'_>, hm: &Homography, g: u16) -> ([f32; 3], [f32; 3]) {
    let mut white = Vec::new();
    let mut black = Vec::new();
    for c in 0..4 {
        for (dx, dy) in [
            (-0.6, -0.6),
            (0.6, -0.6),
            (-0.6, 0.6),
            (0.6, 0.6),
            (0.0, 0.0),
        ] {
            let (tx, ty) = corner_tile(g, c, (3, 3));
            white.push((f64::from(tx) + 0.5 + dx, f64::from(ty) + 0.5 + dy));
        }
        for p in [(1, 3), (5, 3), (3, 1), (3, 5)] {
            let (tx, ty) = corner_tile(g, c, p);
            black.push((f64::from(tx) + 0.5, f64::from(ty) + 0.5));
        }
    }
    (mean_rgb(img, hm, &white), mean_rgb(img, hm, &black))
}

/// Sample offsets within a quadrant (tile units): a small square, so the sample averages
/// the quadrant's area rather than one point (less aliasing, less moire, less noise).
const QUAD_SPREAD: [(f64, f64); 4] = [(-0.07, -0.07), (0.07, -0.07), (-0.07, 0.07), (0.07, 0.07)];
/// Equaliser strengths tried for inter-quadrant blur (see [`equalise`]).
const ALPHAS: [f32; 4] = [0.0, 0.35, 0.7, 1.1];

/// Linear light from a 0..1 camera value, assuming a 2.2 tone curve (a 1024-entry table).
struct Linear([f32; 1025]);

impl Linear {
    fn new() -> Linear {
        Linear(std::array::from_fn(|i| (i as f32 / 1024.0).powf(2.2)))
    }
    #[inline]
    fn at(&self, v: f32) -> f32 {
        self.0[(v.clamp(0.0, 1.0) * 1024.0) as usize]
    }
}

/// Samples every tile, classifies hue and brightness, returns one symbol per data tile.
fn classify(img: &CameraImage<'_>, layout: &Layout, hm: &Homography) -> Option<Vec<u8>> {
    let g = layout.geometry.grid;
    let gs = usize::from(g);
    let (white, black) = references(img, hm, g);
    let span = [0, 1, 2].map(|k| white[k] - black[k]);
    if span.iter().any(|&s| s < 16.0) {
        return None;
    }
    let lin = Linear::new();
    let norm = |c: [f32; 3]| [0, 1, 2].map(|k| lin.at((c[k] - black[k]) / span[k]));
    let mean_at = |gx: f64, gy: f64| -> [f32; 3] {
        let mut acc = [0f32; 3];
        for (dx, dy) in QUAD_SPREAD {
            let (x, y) = project(hm, gx + dx, gy + dy);
            let c = img.rgb_bilinear(x, y);
            for k in 0..3 {
                acc[k] += c[k];
            }
        }
        norm(acc.map(|v| v / QUAD_SPREAD.len() as f32))
    };
    // Brightness of every quadrant of the whole grid (2g x 2g), linear light, and the
    // chromaticity of every tile centre (the four quadrants share a hue, so the centre is
    // the point least disturbed by neighbouring tiles).
    let qside = 2 * gs;
    let mut quads = vec![0f32; qside * qside];
    let mut chroma = vec![[0f32; 2]; gs * gs];
    for ty in 0..gs {
        for tx in 0..gs {
            let (fx, fy) = (tx as f64, ty as f64);
            let c = mean_at(fx + 0.5, fy + 0.5);
            let s = (c[0] + c[1] + c[2]).max(1e-4);
            chroma[ty * gs + tx] = [c[0] / s, c[1] / s];
            for (qx, qy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let q = mean_at(fx + 0.25 + 0.5 * qx as f64, fy + 0.25 + 0.5 * qy as f64);
                quads[(2 * ty + qy) * qside + 2 * tx + qx] = q.iter().sum();
            }
        }
    }
    let data_chroma: Vec<[f32; 2]> = layout
        .data_tiles
        .iter()
        .map(|&(x, y)| chroma[usize::from(y) * gs + usize::from(x)])
        .collect();
    let pilot_chroma: Vec<([f32; 2], u8)> = layout
        .pilots
        .iter()
        .map(|&((x, y), s)| (chroma[usize::from(y) * gs + usize::from(x)], s & 3))
        .collect();
    let colours = hue_classes(&data_chroma, &pilot_chroma)?;

    let regions = (gs / 30).clamp(1, 4);
    let bucket_of = |(x, y): (u16, u16), c: u8| {
        let r = |v: u16| usize::from(v) * regions / gs;
        (r(y) * regions + r(x)) * 4 + usize::from(c)
    };
    // Pick the equaliser strength whose brightness clusters separate best.
    let mut best: Option<(f32, Vec<f32>, Vec<f32>)> = None;
    for alpha in ALPHAS {
        let eq = equalise(&quads, qside, alpha);
        let mut buckets: Vec<Vec<f32>> = vec![Vec::new(); regions * regions * 4];
        for (&(x, y), &c) in layout.data_tiles.iter().zip(&colours) {
            let b = &mut buckets[bucket_of((x, y), c)];
            let (qx, qy) = (2 * usize::from(x), 2 * usize::from(y));
            b.extend_from_slice(&eq[qy * qside + qx..qy * qside + qx + 2]);
            b.extend_from_slice(&eq[(qy + 1) * qside + qx..(qy + 1) * qside + qx + 2]);
        }
        let fits: Vec<Option<(f32, f32)>> = buckets.iter().map(|v| two_means(v)).collect();
        let fallback: Vec<f32> = (0..4)
            .map(|c| {
                let all: Vec<f32> = buckets
                    .iter()
                    .skip(c)
                    .step_by(4)
                    .flatten()
                    .copied()
                    .collect();
                two_means(&all).map_or(0.5, |f| f.0)
            })
            .collect();
        let thresholds: Vec<f32> = fits
            .iter()
            .enumerate()
            .map(|(i, f)| f.map_or(fallback[i % 4], |f| f.0))
            .collect();
        let (n, sum) = fits
            .iter()
            .flatten()
            .fold((0, 0f32), |(n, s), f| (n + 1, s + f.1));
        let score = if n > 0 { sum / n as f32 } else { 0.0 };
        if best.as_ref().is_none_or(|b| score > b.0) {
            best = Some((score, thresholds, eq));
        }
    }
    let (_, thresholds, eq) = best?;
    Some(
        layout
            .data_tiles
            .iter()
            .zip(&colours)
            .map(|(&(x, y), &c)| {
                let th = thresholds[bucket_of((x, y), c)];
                let mut q = 0u8;
                for (qx, qy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    if eq[(2 * usize::from(y) + qy) * qside + 2 * usize::from(x) + qx] > th {
                        q |= 1 << quadrant_bit(qx, qy);
                    }
                }
                (q << 2) | c
            })
            .collect(),
    )
}

/// Undoes some lens blur between neighbouring quadrants: `q + alpha * (q - mean of the four
/// neighbours)` (edges replicate). `alpha = 0` returns the input.
fn equalise(q: &[f32], side: usize, alpha: f32) -> Vec<f32> {
    if alpha == 0.0 {
        return q.to_vec();
    }
    let mut out = vec![0f32; q.len()];
    for y in 0..side {
        for x in 0..side {
            let at = |xx: usize, yy: usize| q[yy * side + xx];
            let n = at(x, y.saturating_sub(1))
                + at(x, (y + 1).min(side - 1))
                + at(x.saturating_sub(1), y)
                + at((x + 1).min(side - 1), y);
            let v = at(x, y);
            out[y * side + x] = v + alpha * (v - n / 4.0);
        }
    }
    out
}

/// Hue class (the 2 colour bits) of each data tile: k-means in rg-chromaticity with 4
/// centres, seeded by the mean chromaticity of the pilots of each colour.
fn hue_classes(data: &[[f32; 2]], pilots: &[([f32; 2], u8)]) -> Option<Vec<u8>> {
    let mut centres = [[0f32; 2]; 4];
    for (k, centre) in centres.iter_mut().enumerate() {
        let seeds: Vec<[f32; 2]> = pilots
            .iter()
            .filter(|p| usize::from(p.1) == k)
            .map(|p| p.0)
            .collect();
        if seeds.len() < PILOTS_PER_CORNER / 2 {
            return None;
        }
        *centre = [0, 1].map(|d| seeds.iter().map(|s| s[d]).sum::<f32>() / seeds.len() as f32);
    }
    let nearest = |c: [f32; 2], centres: &[[f32; 2]; 4]| -> u8 {
        let mut best = (f32::MAX, 0u8);
        for (k, m) in centres.iter().enumerate() {
            let d = (c[0] - m[0]).powi(2) + (c[1] - m[1]).powi(2);
            if d < best.0 {
                best = (d, k as u8);
            }
        }
        best.1
    };
    let mut classes: Vec<u8> = data.iter().map(|&t| nearest(t, &centres)).collect();
    for _ in 0..3 {
        let mut sum = [[0f32; 2]; 4];
        let mut n = [0usize; 4];
        for (t, &c) in data.iter().zip(&classes) {
            let c = usize::from(c);
            sum[c][0] += t[0];
            sum[c][1] += t[1];
            n[c] += 1;
        }
        for k in 0..4 {
            if n[k] > 0 {
                centres[k] = [sum[k][0] / n[k] as f32, sum[k][1] / n[k] as f32];
            }
        }
        classes = data.iter().map(|&t| nearest(t, &centres)).collect();
    }
    Some(classes)
}

/// The threshold between two brightness clusters (iterated means, started at the mean plus
/// and minus one standard deviation) and a separation score: the distance between the
/// cluster means over the pooled standard deviation. `None` for fewer than 16 values.
fn two_means(v: &[f32]) -> Option<(f32, f32)> {
    if v.len() < 16 {
        return None;
    }
    let n = v.len() as f32;
    let mean = v.iter().sum::<f32>() / n;
    let sd = (v.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / n).sqrt();
    let (mut lo, mut hi) = (mean - sd, mean + sd);
    for _ in 0..8 {
        let t = (lo + hi) / 2.0;
        let (mut sl, mut nl, mut sh, mut nh) = (0f32, 0usize, 0f32, 0usize);
        for &x in v {
            if x > t {
                sh += x;
                nh += 1;
            } else {
                sl += x;
                nl += 1;
            }
        }
        if nl == 0 || nh == 0 {
            return Some((t, 0.0));
        }
        (lo, hi) = (sl / nl as f32, sh / nh as f32);
    }
    let t = (lo + hi) / 2.0;
    let var = v
        .iter()
        .map(|&x| (x - if x > t { hi } else { lo }).powi(2))
        .sum::<f32>()
        / n;
    Some((t, (hi - lo) / var.sqrt().max(1e-6)))
}
