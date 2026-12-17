// SPDX-License-Identifier: AGPL-3.0-only
//! Reed-Solomon over GF(2^8): systematic encoder and an errors-only decoder
//! (Berlekamp-Massey, Chien search, Forney).
//!
//! Field: primitive polynomial `x^8 + x^4 + x^3 + x^2 + 1` (0x11d), generator `alpha = 2`.
//! Code: generator polynomial `g(x) = (x - alpha^0)(x - alpha^1)..(x - alpha^(p-1))`
//! (first consecutive root 0). A codeword is `message || parity`, highest-degree coefficient
//! first, and at most 255 bytes long; a shorter one is a shortened code (implicit leading
//! zeros). With `p` parity bytes the decoder corrects up to `p / 2` byte errors.

/// `EXP[i] = alpha^i` for `i` in `0..510` (doubled so a product needs no reduction).
const EXP: [u8; 512] = tables().0;
/// `LOG[x] = i` with `alpha^i = x`, for `x != 0` (`LOG[0]` is unused).
const LOG: [u8; 256] = tables().1;

const fn tables() -> ([u8; 512], [u8; 256]) {
    let mut exp = [0u8; 512];
    let mut log = [0u8; 256];
    let mut x: u16 = 1;
    let mut i = 0;
    while i < 255 {
        exp[i] = x as u8;
        log[x as usize] = i as u8;
        x <<= 1;
        if x & 0x100 != 0 {
            x ^= 0x11d;
        }
        i += 1;
    }
    while i < 512 {
        exp[i] = exp[i - 255];
        i += 1;
    }
    (exp, log)
}

/// Product in GF(256).
pub(crate) fn mul(a: u8, b: u8) -> u8 {
    if a == 0 || b == 0 {
        0
    } else {
        EXP[LOG[a as usize] as usize + LOG[b as usize] as usize]
    }
}

/// Quotient in GF(256); `b` must be nonzero.
fn div(a: u8, b: u8) -> u8 {
    debug_assert!(b != 0);
    if a == 0 {
        0
    } else {
        EXP[LOG[a as usize] as usize + 255 - LOG[b as usize] as usize]
    }
}

/// `alpha^e` for any `e >= 0`.
fn pow_alpha(e: usize) -> u8 {
    EXP[e % 255]
}

/// The generator polynomial for `parity` parity bytes, highest degree first, leading 1.
pub(crate) fn generator(parity: usize) -> Vec<u8> {
    let mut g = vec![1u8];
    for i in 0..parity {
        // g(x) * (x - alpha^i); in characteristic 2, minus is plus.
        let root = pow_alpha(i);
        let mut next = vec![0u8; g.len() + 1];
        for (j, &c) in g.iter().enumerate() {
            next[j] ^= c;
            next[j + 1] ^= mul(c, root);
        }
        g = next;
    }
    g
}

/// The parity bytes of `msg`: the remainder of `msg(x) * x^p` divided by `g(x)`.
/// `gen` comes from [`generator`]; `msg.len() + parity` must be at most 255.
pub(crate) fn encode(msg: &[u8], gen: &[u8]) -> Vec<u8> {
    let parity = gen.len() - 1;
    debug_assert!(msg.len() + parity <= 255);
    let mut rem = vec![0u8; parity];
    for &m in msg {
        let factor = m ^ rem[0];
        rem.rotate_left(1);
        rem[parity - 1] = 0;
        if factor != 0 {
            for (r, &g) in rem.iter_mut().zip(&gen[1..]) {
                *r ^= mul(g, factor);
            }
        }
    }
    rem
}

/// Syndromes `S_j = c(alpha^j)` for `j` in `0..parity`. All zero: a valid codeword.
fn syndromes(cw: &[u8], parity: usize) -> Vec<u8> {
    (0..parity)
        .map(|j| {
            let a = pow_alpha(j);
            cw.iter().fold(0u8, |acc, &c| mul(acc, a) ^ c)
        })
        .collect()
}

/// Berlekamp-Massey: the error locator `Lambda(x)`, lowest degree first, from the syndromes.
/// `None` when its degree exceeds `parity / 2` (too many errors).
fn berlekamp_massey(s: &[u8]) -> Option<Vec<u8>> {
    let mut c = vec![1u8];
    let mut b = vec![1u8];
    let mut l = 0usize;
    let mut m = 1usize;
    let mut last = 1u8;
    for n in 0..s.len() {
        let mut d = s[n];
        for i in 1..=l.min(c.len() - 1) {
            d ^= mul(c[i], s[n - i]);
        }
        if d == 0 {
            m += 1;
            continue;
        }
        let coef = div(d, last);
        let mut t = c.clone();
        if t.len() < b.len() + m {
            t.resize(b.len() + m, 0);
        }
        for (i, &bi) in b.iter().enumerate() {
            t[i + m] ^= mul(coef, bi);
        }
        if 2 * l <= n {
            l = n + 1 - l;
            b = c;
            last = d;
            m = 1;
        } else {
            m += 1;
        }
        c = t;
    }
    // Degree at most l; the Chien search below rejects a locator with fewer than l roots.
    c.resize(l + 1, 0);
    (2 * l <= s.len()).then_some(c)
}

/// `p(x)` (lowest degree first) at `x`.
fn eval_low(p: &[u8], x: u8) -> u8 {
    p.iter().rev().fold(0u8, |acc, &c| mul(acc, x) ^ c)
}

/// Corrects `cw` (message || parity) in place. Returns the number of corrected bytes, or
/// `None` when the errors exceed what the code can locate. A result is always re-checked:
/// on `Some` the codeword has all-zero syndromes.
pub(crate) fn decode(cw: &mut [u8], parity: usize) -> Option<usize> {
    let n = cw.len();
    if n > 255 || parity == 0 || parity >= n {
        return None;
    }
    let s = syndromes(cw, parity);
    if s.iter().all(|&x| x == 0) {
        return Some(0);
    }
    let lambda = berlekamp_massey(&s)?;
    let errors = lambda.len() - 1;
    if errors == 0 {
        return None;
    }
    // Omega(x) = S(x) * Lambda(x) mod x^parity.
    let mut omega = vec![0u8; parity];
    for (i, &li) in lambda.iter().enumerate() {
        for (j, &sj) in s.iter().enumerate() {
            if i + j < parity {
                omega[i + j] ^= mul(li, sj);
            }
        }
    }
    // Lambda'(x): in characteristic 2 only the odd-degree terms survive.
    let deriv: Vec<u8> = (1..lambda.len())
        .map(|i| if i % 2 == 1 { lambda[i] } else { 0 })
        .collect();
    let mut found = 0;
    for (pos, byte) in cw.iter_mut().enumerate() {
        let degree = n - 1 - pos;
        let x_inv = pow_alpha(255 - degree % 255);
        if eval_low(&lambda, x_inv) != 0 {
            continue;
        }
        let x = pow_alpha(degree);
        let den = eval_low(&deriv, x_inv);
        if den == 0 {
            return None;
        }
        // Forney with first root 0: e = X * Omega(X^-1) / Lambda'(X^-1).
        *byte ^= mul(x, div(eval_low(&omega, x_inv), den));
        found += 1;
    }
    if found != errors || syndromes(cw, parity).iter().any(|&x| x != 0) {
        return None;
    }
    Some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lcg(seed: &mut u64) -> u64 {
        *seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        *seed >> 33
    }

    #[test]
    fn field_inverse_and_generator_roots() {
        for a in 1..=255u8 {
            assert_eq!(mul(a, div(1, a)), 1);
        }
        let g = generator(16);
        assert_eq!(g.len(), 17);
        for i in 0..16 {
            let x = pow_alpha(i);
            assert_eq!(g.iter().fold(0u8, |acc, &c| mul(acc, x) ^ c), 0);
        }
    }

    #[test]
    fn corrects_up_to_half_the_parity() {
        let mut seed = 7;
        for &(n, p) in &[(255usize, 32usize), (186, 64), (100, 20), (40, 7)] {
            let gen = generator(p);
            for trial in 0..40 {
                let msg: Vec<u8> = (0..n - p).map(|_| lcg(&mut seed) as u8).collect();
                let mut cw = msg.clone();
                cw.extend(encode(&msg, &gen));
                assert!(syndromes(&cw, p).iter().all(|&s| s == 0));
                let errs = trial % (p / 2 + 1);
                let good = cw.clone();
                let mut hit = std::collections::BTreeSet::new();
                while hit.len() < errs {
                    hit.insert(lcg(&mut seed) as usize % n);
                }
                for &i in &hit {
                    cw[i] ^= (lcg(&mut seed) % 255 + 1) as u8;
                }
                assert_eq!(decode(&mut cw, p), Some(errs), "n={n} p={p} errs={errs}");
                assert_eq!(cw, good);
            }
        }
    }

    #[test]
    fn too_many_errors_never_return_a_wrong_codeword_as_clean() {
        let mut seed = 11;
        let (n, p) = (120usize, 16usize);
        let gen = generator(p);
        let mut refused = 0;
        for _ in 0..200 {
            let msg: Vec<u8> = (0..n - p).map(|_| lcg(&mut seed) as u8).collect();
            let mut cw = msg.clone();
            cw.extend(encode(&msg, &gen));
            for _ in 0..(p / 2 + 4) {
                let i = lcg(&mut seed) as usize % n;
                cw[i] ^= (lcg(&mut seed) % 255 + 1) as u8;
            }
            match decode(&mut cw, p) {
                None => refused += 1,
                // A miscorrection is possible beyond the bound; it must still be a codeword.
                Some(_) => assert!(syndromes(&cw, p).iter().all(|&s| s == 0)),
            }
        }
        assert!(refused > 190, "refused {refused} of 200");
    }
}
