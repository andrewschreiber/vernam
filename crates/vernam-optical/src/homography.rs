// SPDX-License-Identifier: AGPL-3.0-only
//! Plane-to-plane projective maps (3 x 3 homographies) from four point pairs.

/// Row-major 3 x 3 matrix with `h[8] = 1`.
pub type Homography = [f64; 9];

/// The homography that maps each `src[i]` to `dst[i]`, or `None` if the points are
/// degenerate (three on a line).
pub fn from_points(src: &[[f64; 2]; 4], dst: &[[f64; 2]; 4]) -> Option<Homography> {
    // Unknowns h0..h7; for each pair (x, y) -> (u, v):
    //   x h0 + y h1 + h2 - u x h6 - u y h7 = u
    //   x h3 + y h4 + h5 - v x h6 - v y h7 = v
    let mut a = [[0f64; 9]; 8];
    for i in 0..4 {
        let [x, y] = src[i];
        let [u, v] = dst[i];
        a[2 * i] = [x, y, 1.0, 0.0, 0.0, 0.0, -u * x, -u * y, u];
        a[2 * i + 1] = [0.0, 0.0, 0.0, x, y, 1.0, -v * x, -v * y, v];
    }
    let h = solve8(a)?;
    Some([h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7], 1.0])
}

/// Gaussian elimination with partial pivoting on an 8 x 8 system (augmented column 8).
fn solve8(mut a: [[f64; 9]; 8]) -> Option<[f64; 8]> {
    for col in 0..8 {
        let pivot = (col..8).max_by(|&i, &j| a[i][col].abs().total_cmp(&a[j][col].abs()))?;
        if a[pivot][col].abs() < 1e-12 {
            return None;
        }
        a.swap(col, pivot);
        let pr = a[col];
        for (row, r) in a.iter_mut().enumerate() {
            let f = r[col] / pr[col];
            if row != col && f != 0.0 {
                for (v, p) in r[col..].iter_mut().zip(&pr[col..]) {
                    *v -= f * p;
                }
            }
        }
    }
    let mut x = [0f64; 8];
    for i in 0..8 {
        x[i] = a[i][8] / a[i][i];
        if !x[i].is_finite() {
            return None;
        }
    }
    Some(x)
}

/// `h` applied to `(x, y)`.
#[inline]
pub fn apply(h: &Homography, x: f64, y: f64) -> (f64, f64) {
    let w = h[6] * x + h[7] * y + h[8];
    (
        (h[0] * x + h[1] * y + h[2]) / w,
        (h[3] * x + h[4] * y + h[5]) / w,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_the_four_points_and_lines_stay_lines() {
        let src = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
        let dst = [[3.0, 4.0], [50.0, 9.0], [44.0, 61.0], [-2.0, 40.0]];
        let h = from_points(&src, &dst).unwrap();
        for i in 0..4 {
            let (u, v) = apply(&h, src[i][0], src[i][1]);
            assert!((u - dst[i][0]).abs() < 1e-9 && (v - dst[i][1]).abs() < 1e-9);
        }
        // The midpoint of an edge maps onto the image of that edge.
        let (a, b, m) = (
            apply(&h, 0.0, 0.0),
            apply(&h, 10.0, 0.0),
            apply(&h, 5.0, 0.0),
        );
        let cross = (b.0 - a.0) * (m.1 - a.1) - (b.1 - a.1) * (m.0 - a.0);
        assert!(cross.abs() < 1e-6);
        assert!(from_points(&src, &[[0.0, 0.0], [1.0, 1.0], [2.0, 2.0], [3.0, 3.0]]).is_none());
    }
}
