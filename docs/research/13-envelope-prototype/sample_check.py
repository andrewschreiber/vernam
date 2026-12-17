"""Independent necessary-condition check of envbb: sample random family members, including
unequal means S_1, S_2 >= F anywhere up to S_max (tests the monotonicity lemma), random gain
in the band, random continuous offsets and all 256 shifts. Every |phi| must be <= UB.
Independent code path: direct pmf of X by convolution, explicit Walsh matrix."""
import json, math, sys
import numpy as np

M = 256
H = np.array([[1.0]])
for _ in range(8):
    H = np.block([[H, H], [H, -H]])


def fold(lam, g, s, nu):
    sp = 14 * math.sqrt(lam) + 20
    k = np.arange(max(0, int(lam - sp)), int(lam + sp) + 1)
    p = np.exp(k * math.log(lam) - lam - np.array([math.lgamma(x + 1) for x in k]))
    q = np.floor((g * k + nu) / s + 0.5).astype(np.int64)
    f = np.zeros(M)
    np.add.at(f, q % M, p)
    return f


def main(path, n, seed, smax):
    js = json.load(open(path))
    F, s, glo, ghi = js["floors"][0], js["step"], js["glo"], js["ghi"]
    UB = np.array(js["UB"][0])
    rng = np.random.default_rng(seed)
    worst = -1.0
    worst_mask = None
    for i in range(n):
        g = rng.uniform(glo, ghi)
        if i % 2 == 0:
            S1 = S2 = F
        else:
            # unequal, log-uniform in [F, smax]
            S1, S2 = np.exp(rng.uniform(math.log(F), math.log(smax), 2))
        f1 = fold(S1 / g, g, s, rng.uniform(0, s))
        f2 = fold(S2 / g, g, s, rng.uniform(0, s))
        # P(x) = sum_r f1(r) f2(r + x)
        P = np.array([np.dot(f1, np.roll(f2, -x)) for x in range(M)])
        Pm = np.stack([np.roll(P, c) for c in range(M)], axis=1)
        e = np.abs(H @ Pm).max(axis=1)
        excess = e[1:] - UB[1:]
        if excess.max() > worst:
            worst = excess.max()
            worst_mask = int(np.argmax(excess)) + 1
    return worst, worst_mask


if __name__ == "__main__":
    path, n, smax = sys.argv[1], int(sys.argv[2]), float(sys.argv[3])
    w, a = main(path, n, 1, smax)
    print(f"{path}: {n} samples, max(|phi| - UB) = {w:.3e} at mask {a:08b}  ->  "
          f"{'OK' if w <= 1e-9 else 'VIOLATION'}")
