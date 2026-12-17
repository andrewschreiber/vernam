// SPDX-License-Identifier: AGPL-3.0-only
//! Rigorous Walsh-envelope bound by branch and bound (see ../bb.py for the same algorithm in
//! Python, and ../README.md for the model and the proof of each bound).
//!
//! Symbol model: frame j: K_j ~ Po(lam_j), code n_j = round((g (K_j - kappa) + nu_j) / s);
//! X = (n_2 - n_1 + c) mod 256. Parameters g in [glo, ghi] (shared), S_j = lam_j g in
//! [F_t, S_max] (independent per frame), nu_j in [0, s), c in Z_256.
//!
//! For a box with centre theta0 and any theta in it:
//!   |phi_theta(a, c) - phi_theta0(a, c)| <= ||P_theta - P_theta0||_1 <= 2 (t_1 + t_2),
//!   t_j = |sqrt(lam) - sqrt(lam0)|_max + mass(K whose code is not fixed over the box, not
//!         enumerated) + Poisson tail + float slack.
//! TV(Po(a), Po(b)) <= sqrt(1 - BC^2) <= |sqrt a - sqrt b| (Bhattacharyya BC = exp(-(sqrt a -
//! sqrt b)^2 / 2)).

use std::collections::HashMap;
use std::env;
use std::fs::File;
use std::io::Write;
use std::sync::Arc;
use std::time::Instant;

const M: usize = 256;
const TAIL: f64 = 1e-13;
const FLOAT_SLACK: f64 = 1e-9;
const W_HEAVY: f64 = 5e-3;
const MAX_HEAVY: usize = 3;

fn ln_gamma(x: f64) -> f64 {
    const G: [f64; 9] = [
        0.999_999_999_999_809_9,
        676.520_368_121_885_1,
        -1_259.139_216_722_402_8,
        771.323_428_777_653_1,
        -176.615_029_162_140_6,
        12.507_343_278_686_905,
        -0.138_571_095_265_720_12,
        9.984_369_578_019_572e-6,
        1.505_632_735_149_311_6e-7,
    ];
    if x < 0.5 {
        return (std::f64::consts::PI / (std::f64::consts::PI * x).sin()).ln() - ln_gamma(1.0 - x);
    }
    let x = x - 1.0;
    let mut a = G[0];
    let t = x + 7.5;
    for (i, g) in G.iter().enumerate().skip(1) {
        a += g / (x + i as f64);
    }
    0.5 * (2.0 * std::f64::consts::PI).ln() + (x + 0.5) * t.ln() - t + a.ln()
}

/// Chernoff: P(K >= k) (k > lam) and P(K <= k) (0 < k < lam) are both <= this.
fn chernoff(lam: f64, k: f64) -> f64 {
    (-lam + k * (1.0 + lam.ln() - k.ln())).exp()
}

fn k_range(lam: f64) -> (i64, i64) {
    let stepk = ((lam.sqrt() / 4.0) as i64).max(1);
    let mut hi = lam.ceil() as i64 + 1;
    while chernoff(lam, hi as f64) > TAIL / 2.0 {
        hi += stepk;
    }
    let mut lo = lam.floor() as i64 - 1;
    if lo <= 0 {
        lo = 0;
    } else {
        while lo > 0 && chernoff(lam, lo as f64) > TAIL / 2.0 {
            lo -= stepk;
        }
        lo = lo.max(0);
    }
    (lo, hi)
}

#[derive(Clone, Copy, Debug)]
struct Iv(f64, f64);
impl Iv {
    fn mid(&self) -> f64 {
        0.5 * (self.0 + self.1)
    }
    fn w(&self) -> f64 {
        self.1 - self.0
    }
    fn halves(&self) -> [Iv; 2] {
        let m = self.mid();
        [Iv(self.0, m), Iv(m, self.1)]
    }
}

struct Cell {
    centre: [f64; M],
    /// (m mod 256, weight): ambiguous mass whose code may cross the m -> m+1 step.
    wtrans: Vec<(usize, f64)>,
    variants: Vec<[f64; M]>,
    t: f64,
    sp_w: f64,
    sp_nu: f64,
    sp_g: f64,
}

struct Dev {
    g0: f64,
    s: f64,
}

fn code_bounds(km: f64, g: Iv, nu: Iv, s: f64) -> (f64, f64) {
    let (lo, hi) = if km >= 0.0 {
        (g.0 * km + nu.0, g.1 * km + nu.1)
    } else {
        (g.1 * km + nu.0, g.0 * km + nu.1)
    };
    ((lo / s - 0.5).ceil(), (hi / s + 0.5).floor())
}

fn frame_cell(dev: &Dev, g: Iv, w: Iv, nu: Iv) -> Cell {
    let s = dev.s;
    let (g0, w0, n0) = (g.mid(), w.mid(), nu.mid());
    let mut lam0 = w0 * w0 / g0;
    let (lam_lo, lam_hi) = (w.0 * w.0 / g.1, w.1 * w.1 / g.0);
    let sl0 = lam0.sqrt();
    let mut tv_lam = (lam_hi.sqrt() - sl0).max(sl0 - lam_lo.sqrt());
    let mut tv_w = (w.1 / g0.sqrt() - sl0).max(sl0 - w.0 / g0.sqrt());
    let mut tv_g = (w0 / g.0.sqrt() - sl0).max(sl0 - w0 / g.1.sqrt());
    if w.w() == 0.0 {
        // Floor mode: env is non-increasing in lam at fixed g (Poisson splitting; the extra
        // electrons only move nu). For g in [g.0, g.1] the smallest lam in the tier is F / g.1, and
        // env(g, F/g) <= env(g, F/g.1). So the whole box is covered by lam = F / g.1: no TV term.
        lam0 = w0 * w0 / g.1;
        tv_lam = 0.0;
        tv_w = 0.0;
        tv_g = 0.0;
    }
    let (lo, hi) = k_range(lam0);
    let n = (hi - lo + 1) as usize;
    let ll = lam0.ln();
    let mut p = Vec::with_capacity(n);
    let mut center = Vec::with_capacity(n);
    let mut mlo = Vec::with_capacity(n);
    let mut amb = Vec::with_capacity(n);
    let (mut a_nu, mut a_g) = (0.0, 0.0);
    for k in lo..=hi {
        let kf = k as f64;
        let pk = (kf * ll - lam0 - ln_gamma(kf + 1.0)).exp();
        let km = kf - lam0;
        p.push(pk);
        center.push(((g0 * km + n0) / s + 0.5).floor());
        let (a, b) = code_bounds(km, g, nu, s);
        mlo.push(a);
        amb.push(b - a);
        let (a1, b1) = code_bounds(km, Iv(g0, g0), nu, s);
        if b1 > a1 {
            a_nu += pk;
        }
        let (a2, b2) = code_bounds(km, g, Iv(n0, n0), s);
        if b2 > a2 {
            a_g += pk;
        }
    }
    // heavy ambiguous K (exactly two possible codes): enumerate the largest MAX_HEAVY
    let mut cand: Vec<usize> = (0..n).filter(|&i| amb[i] == 1.0 && p[i] >= W_HEAVY).collect();
    cand.sort_by(|&a, &b| p[b].partial_cmp(&p[a]).unwrap());
    cand.truncate(MAX_HEAVY);
    let mut light = 0.0;
    for i in 0..n {
        if amb[i] > 0.0 && !cand.contains(&i) {
            light += p[i];
        }
    }

    if light > 0.02 {
        // coarse cell: enumeration would not make it tight; charge everything to the radius
        for &i in &cand {
            light += p[i];
        }
        cand.clear();
    }
    let t = tv_lam + light + TAIL + FLOAT_SLACK;
    let mut wt = [0f64; M];
    for i in 0..n {
        if amb[i] > 0.0 && !cand.contains(&i) {
            let mut m = mlo[i] as i64;
            while (m as f64) < mlo[i] + amb[i] {
                wt[m.rem_euclid(M as i64) as usize] += p[i];
                m += 1;
            }
        }
    }
    let wtrans: Vec<(usize, f64)> = (0..M).filter(|&m| wt[m] > 0.0).map(|m| (m, wt[m])).collect();
    let mut centre = [0f64; M];
    for i in 0..n {
        centre[(center[i] as i64).rem_euclid(M as i64) as usize] += p[i];
    }
    let mut variants = Vec::with_capacity(1 << cand.len());
    for bits in 0..(1usize << cand.len()) {
        let mut f = [0f64; M];
        for i in 0..n {
            let mut code = center[i];
            if let Some(h) = cand.iter().position(|&c| c == i) {
                code = mlo[i] + ((bits >> h) & 1) as f64;
            }
            let idx = (code as i64).rem_euclid(M as i64) as usize;
            f[idx] += p[i];
        }
        variants.push(f);
    }
    Cell { centre, wtrans, variants, t, sp_w: tv_w, sp_nu: a_nu, sp_g: tv_g + a_g }
}

#[inline]
fn wht(v: &mut [f64; M]) {
    let mut h = 1;
    while h < M {
        let mut i = 0;
        while i < M {
            for j in i..i + h {
                let (x, y) = (v[j], v[j + h]);
                v[j] = x + y;
                v[j + h] = x - y;
            }
            i += 2 * h;
        }
        h *= 2;
    }
}

/// max over variant pairs and shifts c of |phi(a, c)|, X = n2 - n1 + c.
/// |phi(a, c + 128)| = |phi(a, c)| (adding 128 flips bit 7 only), so c < 128 suffices.
/// Shift-Walsh table T[u][a] = sum_t f(t) chi_a(t + u), u in 0..256.
fn shift_table(f: &[f64; M]) -> Vec<[f64; M]> {
    let mut fd = [0f64; 2 * M];
    fd[..M].copy_from_slice(f);
    fd[M..].copy_from_slice(f);
    (0..M)
        .map(|u| {
            // v[x'] = f(x' - u)  =>  WHT gives sum_x' f(x'-u) chi(x') = sum_t f(t) chi(t + u)
            let mut v = [0f64; M];
            v.copy_from_slice(&fd[M - u..2 * M - u]);
            wht(&mut v);
            v
        })
        .collect()
}

/// Refined bound. phi(a,c) = sum_r f1(r) Phi2(a, c - r) = sum_t f2(t) Psi1(a, c + t), with
/// Phi2(a,u) = sum_t f2(t) chi_a(t+u) and Psi1(a,u) = sum_r f1(r) chi_a(u - r).
/// Moving frame-1 mass w from code m to m+1 changes phi(a,c) by w (Phi2(a,c-m-1) - Phi2(a,c-m));
/// moving frame-2 mass from m to m+1 changes it by w (Psi1(a,c+m+1) - Psi1(a,c+m)). The joint
/// change adds the bilinear cross term phi(df1, df2) <= ||df1||_1 ||df2||_1 <= 4 t1 t2.
/// Returns (max_c |phi0| + R1 + R2, max_c |phi0|).
fn box_bound(c1: &Cell, c2: &Cell) -> ([f64; M], [f64; M]) {
    let mut ub = [0f64; M];
    let mut cen = [0f64; M];
    for f1 in &c1.variants {
        for f2 in &c2.variants {
            let (u, c) = box_bound1(f1, f2, &c1.wtrans, &c2.wtrans);
            for a in 0..M {
                ub[a] = ub[a].max(u[a]);
                cen[a] = cen[a].max(c[a]);
            }
        }
    }
    (ub, cen)
}

fn box_bound1(
    f1c: &[f64; M],
    f2c: &[f64; M],
    w1: &[(usize, f64)],
    w2: &[(usize, f64)],
) -> ([f64; M], [f64; M]) {
    let phi2 = shift_table(f2c);
    let mut f1r = [0f64; M];
    for r in 0..M {
        f1r[(M - r) & (M - 1)] = f1c[r];
    }
    let psi1 = shift_table(&f1r); // psi1[u][a] = sum_r f1(r) chi_a(u - r)
    let mut ub = [0f64; M];
    let mut cen = [0f64; M];
    for c in 0..M / 2 {
        // phi0(a,c) = sum_r f1(r) phi2[c - r][a]
        let mut row = [0f64; M];
        for r in 0..M {
            let w = f1c[r];
            if w == 0.0 {
                continue;
            }
            let t = &phi2[(c + M - r) & (M - 1)];
            for a in 0..M {
                row[a] += w * t[a];
            }
        }
        let mut tot = [0f64; M];
        for a in 0..M {
            tot[a] = row[a].abs();
            if tot[a] > cen[a] {
                cen[a] = tot[a];
            }
        }
        for &(m, w) in w1 {
            let (x, y) = (&phi2[(c + 2 * M - m - 1) & (M - 1)], &phi2[(c + M - m) & (M - 1)]);
            for a in 0..M {
                tot[a] += w * (x[a] - y[a]).abs();
            }
        }
        for &(m, w) in w2 {
            let (x, y) = (&psi1[(c + m + 1) & (M - 1)], &psi1[(c + m) & (M - 1)]);
            for a in 0..M {
                tot[a] += w * (x[a] - y[a]).abs();
            }
        }
        for a in 0..M {
            if tot[a] > ub[a] {
                ub[a] = tot[a];
            }
        }
    }
    (ub, cen)
}

#[allow(dead_code)]
fn phi_max(c1: &Cell, c2: &Cell) -> ([f64; M], [f64; M]) {
    let cen = phi_pairs(&[c1.centre], &[c2.centre]);
    if c1.variants.len() == 1 && c2.variants.len() == 1 {
        return (cen, cen);
    }
    (phi_pairs(&c1.variants, &c2.variants), cen)
}

fn phi_pairs(v1: &[[f64; M]], v2: &[[f64; M]]) -> [f64; M] {
    let mut out = [0f64; M];
    let mut pd = [0f64; 2 * M];
    let mut v = [0f64; M];
    for f1 in v1 {
        for f2 in v2 {
            // P(x) = sum_r f1(r) f2(r + x)
            let mut p = [0f64; M];
            for r in 0..M {
                let a = f1[r];
                if a == 0.0 {
                    continue;
                }
                for x in 0..M {
                    p[x] += a * f2[(r + x) & (M - 1)];
                }
            }
            pd[..M].copy_from_slice(&p);
            pd[M..].copy_from_slice(&p);
            for c in 0..M / 2 {
                // v[x'] = P(x' - c)
                v.copy_from_slice(&pd[M - c..2 * M - c]);
                wht(&mut v);
                for a in 0..M {
                    let z = v[a].abs();
                    if z > out[a] {
                        out[a] = z;
                    }
                }
            }
        }
    }
    out
}

#[derive(Clone, Copy)]
struct Bx {
    g: Iv,
    w1: Iv,
    n1: Iv,
    w2: Iv,
    n2: Iv,
}

type Key = [u64; 6];
fn key(g: Iv, w: Iv, n: Iv) -> Key {
    [g.0.to_bits(), g.1.to_bits(), w.0.to_bits(), w.1.to_bits(), n.0.to_bits(), n.1.to_bits()]
}

fn par_map<T: Sync, R: Send>(items: &[T], threads: usize, f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let chunk = items.len().div_ceil(threads.max(1)).max(1);
    let mut out: Vec<Vec<R>> = Vec::new();
    std::thread::scope(|sc| {
        let hs: Vec<_> = items
            .chunks(chunk)
            .map(|ch| {
                let f = &f;
                sc.spawn(move || ch.iter().map(f).collect::<Vec<R>>())
            })
            .collect();
        for h in hs {
            out.push(h.join().unwrap());
        }
    });
    out.into_iter().flatten().collect()
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let get = |name: &str| -> Option<String> {
        args.iter().position(|a| a == name).map(|i| args[i + 1].clone())
    };
    let g0: f64 = get("--g0").unwrap().parse().unwrap();
    let s: f64 = get("--step").unwrap().parse().unwrap();
    let gband: Vec<f64> =
        get("--gband").unwrap_or("0.75,1.25".into()).split(',').map(|x| x.parse().unwrap()).collect();
    let floors: Vec<f64> = get("--floors").unwrap().split(',').map(|x| x.parse().unwrap()).collect();
    let smax: f64 = get("--smax").unwrap().parse().unwrap();
    let rho: f64 = get("--rho").unwrap_or("0.02".into()).parse().unwrap();
    let threads: usize = get("--threads").unwrap_or("6".into()).parse().unwrap();
    let max_boxes: usize = get("--max-boxes").unwrap_or("40000000".into()).parse().unwrap();
    let out_path = get("--out").unwrap();
    let init_w: usize = get("--init-w").unwrap_or("4".into()).parse().unwrap();
    let init_nu: usize = get("--init-nu").unwrap_or("4".into()).parse().unwrap();
    let init_g: usize = get("--init-g").unwrap_or("4".into()).parse().unwrap();
    let max_rounds: usize = get("--max-rounds").unwrap_or("1000".into()).parse().unwrap();
    let min_w: f64 = get("--min-w").unwrap_or("1e-5".into()).parse().unwrap();
    let dev = Dev { g0, s };
    let (glo, ghi) = (g0 * gband[0], g0 * gband[1]);
    let nt = floors.len();
    let mut edges: Vec<f64> = floors.iter().map(|f| f.sqrt()).collect();
    edges.push(smax.sqrt());
    let band_of = |w: Iv| -> usize {
        for b in 0..nt {
            if w.0 >= edges[b] - 1e-12 && w.1 <= edges[b + 1] + 1e-12 {
                return b;
            }
        }
        panic!("band");
    };
    let split = |a: f64, b: f64, n: usize| -> Vec<Iv> {
        (0..n).map(|i| Iv(a + (b - a) * i as f64 / n as f64, a + (b - a) * (i + 1) as f64 / n as f64)).collect()
    };
    let floor_only = args.iter().any(|a| a == "--floor-only");
    let mut frames = Vec::new();
    if floor_only {
        assert!(nt == 1);
    } else {
        panic!("only --floor-only is sound with the refined radius (no TV term for lam)");
    }
    if floor_only {
        for ni in split(0.0, s, init_nu) {
            frames.push((Iv(edges[0], edges[0]), ni));
        }
    }
    for b in 0..(if floor_only { 0 } else { nt }) {
        for wi in split(edges[b], edges[b + 1], init_w) {
            for ni in split(0.0, s, init_nu) {
                frames.push((wi, ni));
            }
        }
    }
    let mut queue: Vec<Bx> = Vec::new();
    for gi in split(glo, ghi, init_g) {
        for f1 in &frames {
            for f2 in &frames {
                queue.push(Bx { g: gi, w1: f1.0, n1: f1.1, w2: f2.0, n2: f2.1 });
            }
        }
    }
    let mut lb = vec![[0f64; M]; nt];
    let mut ubmax = vec![[0f64; M]; nt];
    for t in 0..nt {
        lb[t][0] = 1.0;
        ubmax[t][0] = 1.0;
    }
    let (mut done, mut forced, mut evals) = (0usize, 0usize, 0u64);
    let t0 = Instant::now();
    let mut round = 0;
    let mut logf = File::create(format!("{out_path}.log")).unwrap();
    let mut log = |m: String| {
        println!("{m}");
        writeln!(logf, "{m}").unwrap();
        logf.flush().unwrap();
    };
    log(format!(
        "g0 {g0} step {s} gain [{glo}, {ghi}] floors {floors:?} smax {smax} rho {rho} threads {threads}"
    ));
    const CHUNK: usize = 200_000;
    while !queue.is_empty() {
        round += 1;
        let mut next: Vec<Bx> = Vec::new();
        let mut pend = ubmax.clone();
        let nq = queue.len();
        for chunk in queue.chunks(CHUNK) {
            // cells needed by this chunk
            let mut need: HashMap<Key, (Iv, Iv, Iv)> = HashMap::new();
            for b in chunk {
                need.entry(key(b.g, b.w1, b.n1)).or_insert((b.g, b.w1, b.n1));
                need.entry(key(b.g, b.w2, b.n2)).or_insert((b.g, b.w2, b.n2));
            }
            let list: Vec<(Key, (Iv, Iv, Iv))> = need.into_iter().collect();
            let built = par_map(&list, threads, |(_, (g, w, n))| Arc::new(frame_cell(&dev, *g, *w, *n)));
            let cells: HashMap<Key, Arc<Cell>> =
                list.iter().map(|x| x.0).zip(built.into_iter()).collect();
            let pms = par_map(chunk, threads, |b| {
                let c1 = &cells[&key(b.g, b.w1, b.n1)];
                let c2 = &cells[&key(b.g, b.w2, b.n2)];
                box_bound(c1, c2)
            });
            for (b, (_, cen)) in chunk.iter().zip(&pms) {
                let c1 = &cells[&key(b.g, b.w1, b.n1)];
                let c2 = &cells[&key(b.g, b.w2, b.n2)];
                evals += (c1.variants.len() * c2.variants.len()) as u64;
                let pm = cen;
                {
                    let tb = band_of(b.w1).min(band_of(b.w2));
                    for t in 0..=tb {
                        for a in 0..M {
                            lb[t][a] = lb[t][a].max(pm[a]);
                        }
                    }
                }
            }
            let target: Vec<[f64; M]> = (0..nt)
                .map(|t| {
                    let cbar = lb[t].iter().map(|x| x * x).sum::<f64>() / M as f64;
                    let mut tg = [0f64; M];
                    for a in 0..M {
                        tg[a] = (lb[t][a] * lb[t][a] + rho * cbar).sqrt();
                    }
                    tg
                })
                .collect();
            for (b, (pm, _)) in chunk.iter().zip(&pms) {
                let c1 = &cells[&key(b.g, b.w1, b.n1)];
                let c2 = &cells[&key(b.g, b.w2, b.n2)];
                let rad = 4.0 * c1.t * c2.t + 4.0 * (TAIL + FLOAT_SLACK);
                let tb = band_of(b.w1).min(band_of(b.w2));
                let mut ub = [0f64; M];
                let mut ok = true;
                for a in 0..M {
                    ub[a] = if a == 0 { 1.0 } else { (pm[a] + rad).min(1.0) };
                    if ub[a] > target[tb][a] + 1e-15 {
                        ok = false;
                    }
                }
                let accept = |ubmax: &mut Vec<[f64; M]>| {
                    for t in 0..=tb {
                        for a in 0..M {
                            ubmax[t][a] = ubmax[t][a].max(ub[a]);
                        }
                    }
                };
                if ok {
                    accept(&mut ubmax);
                    done += 1;
                    continue;
                }
                let mut cand: Vec<(f64, u8)> = Vec::new();
                if b.w1.w() > min_w {
                    cand.push((c1.sp_w, 0));
                }
                if b.w2.w() > min_w {
                    cand.push((c2.sp_w, 1));
                }
                if b.n1.w() > 1e-6 * s {
                    cand.push((c1.sp_nu + if c1.variants.len() > 2 { 0.01 } else { 0.0 }, 2));
                }
                if b.n2.w() > 1e-6 * s {
                    cand.push((c2.sp_nu + if c2.variants.len() > 2 { 0.01 } else { 0.0 }, 3));
                }
                if b.g.w() > 1e-6 * g0 {
                    cand.push((c1.sp_g + c2.sp_g, 4));
                }
                if cand.is_empty() || next.len() + 2 > max_boxes || round >= max_rounds {
                    accept(&mut ubmax);
                    done += 1;
                    forced += 1;
                    continue;
                }
                for t in 0..=tb {
                    for a in 0..M {
                        pend[t][a] = pend[t][a].max(ub[a]);
                    }
                }
                cand.sort_by(|x, y| y.0.partial_cmp(&x.0).unwrap());
                match cand[0].1 {
                    0 => b.w1.halves().iter().for_each(|&w| next.push(Bx { w1: w, ..*b })),
                    1 => b.w2.halves().iter().for_each(|&w| next.push(Bx { w2: w, ..*b })),
                    2 => b.n1.halves().iter().for_each(|&n| next.push(Bx { n1: n, ..*b })),
                    3 => b.n2.halves().iter().for_each(|&n| next.push(Bx { n2: n, ..*b })),
                    _ => b.g.halves().iter().for_each(|&g| next.push(Bx { g, ..*b })),
                }
            }
        }
        let hs: Vec<String> = (0..nt)
            .map(|t| {
                let c = lb[t].iter().map(|x| x * x).sum::<f64>() / M as f64;
                format!("{:.3}", -c.log2())
            })
            .collect();
        let hstop: Vec<String> = (0..nt)
            .map(|t| {
                let c = pend[t].iter().map(|x| x * x).sum::<f64>() / M as f64;
                format!("{:.4}", -c.log2())
            })
            .collect();
        log(format!("  H(rigorous if stopped now) {}", hstop.join(" ")));
        log(format!(
            "round {round}: {nq} boxes, {evals} pair evals, done {done} (forced {forced}), next {}, {:.0}s, H(grid) {}",
            next.len(),
            t0.elapsed().as_secs_f64(),
            hs.join(" ")
        ));
        queue = next;
    }
    // output
    let mut js = String::from("{");
    js += &format!("\"g0\":{g0},\"step\":{s},\"glo\":{glo},\"ghi\":{ghi},\"smax\":{smax},\"rho\":{rho},");
    js += &format!("\"floors\":{floors:?},\"done\":{done},\"forced\":{forced},\"evals\":{evals},");
    let arr = |v: &Vec<[f64; M]>| -> String {
        let rows: Vec<String> = v
            .iter()
            .map(|r| format!("[{}]", r.iter().map(|x| format!("{x:e}")).collect::<Vec<_>>().join(",")))
            .collect();
        format!("[{}]", rows.join(","))
    };
    js += &format!("\"LB\":{},\"UB\":{}}}", arr(&lb), arr(&ubmax));
    std::fs::write(format!("{out_path}.json"), js).unwrap();
    for t in 0..nt {
        let c_lb = lb[t].iter().map(|x| x * x).sum::<f64>() / M as f64;
        let c_ub = ubmax[t].iter().map(|x| x * x).sum::<f64>() / M as f64;
        log(format!(
            "floor {}: H(grid points) {:.4}  H(rigorous, before p0/decode) {:.4}",
            floors[t],
            -c_lb.log2(),
            -c_ub.log2()
        ));
    }
}
