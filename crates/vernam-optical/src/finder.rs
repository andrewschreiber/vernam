// SPDX-License-Identifier: AGPL-3.0-only
//! Finds the four corner anchors (white ring, black ring, white 3 x 3 core: 1:1:3:1:1 along
//! any line through the centre) in the whiteness plane (`min(R, G, B)`, see
//! [`crate::image::CameraImage::whiteness`]). Data tiles have no white, so the binary image
//! is nearly empty outside the anchors and false hits are rare.

/// One anchor seen in the image.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Anchor {
    pub x: f32,
    pub y: f32,
    /// Width of one anchor module (one tile), pixels.
    pub module: f32,
    /// Scan lines that confirmed it.
    pub hits: u32,
}

/// Binarisation thresholds to try, in order: 50 %, then 35 % and 65 %, of the way from the
/// median to the 99.97th percentile (the anchors are a fraction of a percent of the camera
/// frame when the code is small in it). A blurred, gamma-lifted black ring needs the higher
/// one, a dim (vignetted) anchor the lower. Empty for a flat image.
fn thresholds(white: &[u8]) -> Vec<u8> {
    let mut hist = [0usize; 256];
    for &v in white {
        hist[usize::from(v)] += 1;
    }
    let at = |frac: f64| {
        let target = (white.len() as f64 * frac) as usize;
        let mut acc = 0;
        for (v, &n) in hist.iter().enumerate() {
            acc += n;
            if acc > target {
                return v as i32;
            }
        }
        255
    };
    let (lo, hi) = (at(0.5), at(0.9997));
    if hi - lo < 24 {
        return Vec::new();
    }
    [50, 35, 65]
        .iter()
        .map(|pct| (lo + (hi - lo) * pct / 100) as u8)
        .collect()
}

/// `true` when five run lengths fit 1:1:3:1:1. Returns the module size.
fn ratio_ok(r: [usize; 5]) -> Option<f32> {
    let total: usize = r.iter().sum();
    if total < 7 {
        return None;
    }
    let m = total as f32 / 7.0;
    let tol = m * 0.6;
    let side = |v: usize| (v as f32 - m).abs() <= tol;
    (side(r[0])
        && side(r[1])
        && (r[2] as f32 - 3.0 * m).abs() <= 2.0 * tol
        && side(r[3])
        && side(r[4]))
    .then_some(m)
}

/// Runs along a line through `(cx, cy)` with step `(dx, dy)`: the centre (white) run, then
/// black, then white outwards on both sides. Returns `(centre offset along the line, module)`.
fn cross_check(
    bin: &[bool],
    w: usize,
    h: usize,
    cx: usize,
    cy: usize,
    dx: isize,
    dy: isize,
) -> Option<(f32, f32)> {
    let at = |k: isize| -> Option<bool> {
        let x = cx as isize + k * dx;
        let y = cy as isize + k * dy;
        (x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h)
            .then(|| bin[y as usize * w + x as usize])
    };
    if at(0) != Some(true) {
        return None;
    }
    let limit = (w.max(h) / 4) as isize;
    // Walk out in one direction: lengths of [centre part, black, white].
    let walk = |sign: isize| -> Option<[usize; 3]> {
        let mut k = 0isize;
        let mut lens = [0usize; 3];
        for (stage, want) in [true, false, true].into_iter().enumerate() {
            while at(sign * k)? == want {
                lens[stage] += 1;
                k += 1;
                if k > limit {
                    return None;
                }
            }
        }
        Some(lens)
    };
    let pos = walk(1)?;
    let neg = walk(-1)?;
    let centre = pos[0] + neg[0] - 1;
    let m = ratio_ok([neg[2], neg[1], centre, pos[1], pos[2]])?;
    // Centre of the core run, relative to (cx, cy).
    let offset = (pos[0] as f32 - neg[0] as f32) / 2.0;
    Some((offset, m))
}

/// Four anchors in cyclic order around their centroid, or `None` if four are not found at
/// any threshold.
pub(crate) fn find(white: &[u8], w: usize, h: usize) -> Option<[Anchor; 4]> {
    thresholds(white)
        .into_iter()
        .find_map(|t| choose(scan(white, w, h, t)))
}

/// The anchor nearest `(x, y)` (within 1.5 modules) in a small plane around one anchor, for
/// a precise centre after a coarse search.
pub(crate) fn refine(
    white: &[u8],
    w: usize,
    h: usize,
    x: f32,
    y: f32,
    module: f32,
) -> Option<Anchor> {
    thresholds(white).into_iter().find_map(|t| {
        scan(white, w, h, t)
            .into_iter()
            .filter(|a| a.hits >= 2 && (a.x - x).hypot(a.y - y) < 1.5 * module)
            .max_by_key(|a| a.hits)
    })
}

/// Every anchor candidate at threshold `t`, merged.
fn scan(white: &[u8], w: usize, h: usize, t: u8) -> Vec<Anchor> {
    let bin: Vec<bool> = white.iter().map(|&v| v > t).collect();
    let mut found: Vec<Anchor> = Vec::new();
    for y in 0..h {
        let row = &bin[y * w..(y + 1) * w];
        // Run lengths with the colour of the first run.
        let mut runs: Vec<(bool, usize, usize)> = Vec::new(); // (white, start, len)
        let mut start = 0;
        for x in 1..=w {
            if x == w || row[x] != row[start] {
                runs.push((row[start], start, x - start));
                start = x;
            }
        }
        for win in runs.windows(5) {
            if !win[0].0 {
                continue;
            }
            let lens = [win[0].2, win[1].2, win[2].2, win[3].2, win[4].2];
            if ratio_ok(lens).is_none() {
                continue;
            }
            let cx = win[2].1 + win[2].2 / 2;
            let Some((oy, mv)) = cross_check(&bin, w, h, cx, y, 0, 1) else {
                continue;
            };
            let cy = (y as f32 + oy).round() as usize;
            let Some((ox, mh)) = cross_check(&bin, w, h, cx, cy.min(h - 1), 1, 0) else {
                continue;
            };
            let a = Anchor {
                x: cx as f32 + ox,
                y: y as f32 + oy,
                module: (mv + mh) / 2.0,
                hits: 1,
            };
            merge(&mut found, a);
        }
    }
    found
}

/// Adds a hit to the nearest anchor within two modules, or starts a new one.
fn merge(found: &mut Vec<Anchor>, a: Anchor) {
    for f in found.iter_mut() {
        if (f.x - a.x).hypot(f.y - a.y) < 2.0 * f.module.max(a.module) {
            let n = f.hits as f32;
            f.x = (f.x * n + a.x) / (n + 1.0);
            f.y = (f.y * n + a.y) / (n + 1.0);
            f.module = (f.module * n + a.module) / (n + 1.0);
            f.hits += 1;
            return;
        }
    }
    found.push(a);
}

/// The best four: most hits, similar module sizes, a convex quadrilateral.
fn choose(mut found: Vec<Anchor>) -> Option<[Anchor; 4]> {
    found.retain(|a| a.hits >= 2);
    found.sort_by_key(|a| std::cmp::Reverse(a.hits));
    found.truncate(7);
    let n = found.len();
    let mut best: Option<([Anchor; 4], u32)> = None;
    for i in 0..n {
        for j in i + 1..n {
            for k in j + 1..n {
                for l in k + 1..n {
                    let set = cyclic([found[i], found[j], found[k], found[l]]);
                    let (lo, hi) = set.iter().fold((f32::MAX, 0f32), |(lo, hi), a| {
                        (lo.min(a.module), hi.max(a.module))
                    });
                    if hi > 2.5 * lo || !convex(&set) {
                        continue;
                    }
                    let score: u32 = set.iter().map(|a| a.hits).sum();
                    if best.as_ref().is_none_or(|(_, s)| score > *s) {
                        best = Some((set, score));
                    }
                }
            }
        }
    }
    best.map(|(s, _)| s)
}

/// Sorted by angle around the centroid.
fn cyclic(mut a: [Anchor; 4]) -> [Anchor; 4] {
    let cx = a.iter().map(|p| p.x).sum::<f32>() / 4.0;
    let cy = a.iter().map(|p| p.y).sum::<f32>() / 4.0;
    a.sort_by(|p, q| {
        (p.y - cy)
            .atan2(p.x - cx)
            .total_cmp(&(q.y - cy).atan2(q.x - cx))
    });
    a
}

/// A strictly convex quadrilateral (all turns the same sign) of reasonable size.
fn convex(a: &[Anchor; 4]) -> bool {
    let mut sign = 0f32;
    for i in 0..4 {
        let (p, q, r) = (a[i], a[(i + 1) % 4], a[(i + 2) % 4]);
        let cross = (q.x - p.x) * (r.y - q.y) - (q.y - p.y) * (r.x - q.x);
        if cross.abs() < 1e-3 || (sign != 0.0 && cross.signum() != sign) {
            return false;
        }
        sign = cross.signum();
        // Anchors are far apart compared with their size.
        if (q.x - p.x).hypot(q.y - p.y) < 8.0 * p.module.max(q.module) {
            return false;
        }
    }
    true
}
