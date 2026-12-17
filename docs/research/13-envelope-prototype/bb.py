"""Rigorous upper bound on the Walsh envelope env_t(a) = sup_{P in F_t} |phi_P(a)| by branch and bound.

Model of one symbol (see NOTES in README section of the report):
  frame j in {1,2}: K_j ~ Poisson(lam_j), code n_j = round((g (K_j - kappa) + nu_j) / s), nu_j real
  symbol X = (n_2 - n_1 + c) mod 256, c in Z_256 (integer part of the offsets), all given to the attacker.
  Parameters: g in [g_lo, g_hi] (shared by both frames), S_j = lam_j g in [F_t, S_max] (independent),
  nu_j in [0, s), c in Z_256.  The zero-difference point mass and the decode term are added in
  finish.py, not here.

Box = g-interval x (sqrtS-interval, nu-interval) for frame 1 x the same for frame 2.
For a box with centre parameters theta0 and any theta in the box:
  |phi_theta(a,c) - phi_theta0(a,c)| <= ||P_theta - P_theta0||_1 <= 2 (t_1 + t_2),
  t_j = TV(Po(lam), Po(lam0)) + P_{K~Po(lam0)}(code of K differs) + tail
      <= |sqrt(lam) - sqrt(lam0)| + (mass of K whose code is not fixed over the box) + tail.
Heavy K whose code can take two values over the box are enumerated (variants) instead of charged.
Every bound is max over variants of max_c |phi_variant(a,c)| + 2 (t_1 + t_2) + FLOAT_SLACK.
"""
import math, sys, time, json, pickle
from collections import defaultdict
import numpy as np

M = 256
H = np.array([[1.0]])
for _ in range(8):
    H = np.block([[H, H], [H, -H]])
IDX = (np.arange(M)[:, None] - np.arange(M)[None, :]) % M  # IDX[x', c] = x' - c
TAIL = 1e-13          # Poisson tail mass left out per frame (bounded by Chernoff)
FLOAT_SLACK = 1e-9    # covers float64 rounding in pmf, FFT and matmul (all << 1e-11)
W_HEAVY = 0.02        # ambiguous K with at least this mass are enumerated, not charged
MAX_HEAVY = 3


def chernoff_upper(lam, k):
    """P(K >= k) <= exp(-lam) (e lam / k)^k for k > lam."""
    return math.exp(-lam + k * (1 + math.log(lam) - math.log(k)))


def k_range(lam, tail):
    hi = max(int(math.ceil(lam)) + 1, 1)
    while chernoff_upper(lam, hi) > tail / 2:
        hi += max(1, int(math.sqrt(lam) / 4))
    lo = int(math.floor(lam)) - 1
    if lo <= 0:
        lo = 0
    else:
        # P(K <= k) <= exp(-lam) (e lam / k)^k for k < lam
        while lo > 0 and math.exp(-lam + lo * (1 + math.log(lam) - math.log(lo))) > tail / 2:
            lo -= max(1, int(math.sqrt(lam) / 4))
        lo = max(lo, 0)
    return lo, hi


_lg = {}


def pmf(lam, lo, hi):
    k = np.arange(lo, hi + 1, dtype=np.float64)
    from math import lgamma
    lgk = np.array([lgamma(x + 1) for x in range(lo, hi + 1)])
    return np.exp(k * math.log(lam) - lam - lgk)


class Dev:
    def __init__(self, g0, s, gband=(0.75, 1.25)):
        self.g0, self.s = g0, s
        self.glo, self.ghi = g0 * gband[0], g0 * gband[1]


def code_bounds(km, ga, gb, na, nb, s):
    """km = K - kappa (array). Returns (m_lo, m_hi) of possible codes over the (g, nu) box."""
    pos = km >= 0
    lo = np.where(pos, ga * km, gb * km) + na
    hi = np.where(pos, gb * km, ga * km) + nb
    return np.ceil(lo / s - 0.5), np.floor(hi / s + 0.5)


def frame_cell(dev, gi, wi, ni):
    """gi=(ga,gb), wi=(wa,wb) in sqrt(S), ni=(na,nb) nu. Returns dict with variants and t terms."""
    ga, gb = gi
    wa, wb = wi
    na, nb = ni
    s = dev.s
    g0, w0, n0 = (ga + gb) / 2, (wa + wb) / 2, (na + nb) / 2
    lam0 = w0 * w0 / g0
    lam_lo, lam_hi = wa * wa / gb, wb * wb / ga
    tv_lam = max(math.sqrt(lam_hi) - math.sqrt(lam0), math.sqrt(lam0) - math.sqrt(lam_lo))
    # w-only and g-only parts of tv_lam (for split choice)
    tv_w = max(wb / math.sqrt(g0) - math.sqrt(lam0), math.sqrt(lam0) - wa / math.sqrt(g0))
    tv_g = max(w0 / math.sqrt(ga) - math.sqrt(lam0), math.sqrt(lam0) - w0 / math.sqrt(gb))
    lo, hi = k_range(lam0, TAIL)
    p = pmf(lam0, lo, hi)
    kappa = lam0
    km = np.arange(lo, hi + 1) - kappa
    c0 = np.floor((g0 * km + n0) / s + 0.5)
    mlo, mhi = code_bounds(km, ga, gb, na, nb, s)
    amb = mhi > mlo
    # split diagnostics: ambiguity from nu width alone, from g width alone
    a_nu = code_bounds(km, g0, g0, na, nb, s)
    a_nu = float(p[a_nu[1] > a_nu[0]].sum())
    a_g = code_bounds(km, ga, gb, n0, n0, s)
    a_g = float(p[a_g[1] > a_g[0]].sum())
    two = amb & (mhi - mlo == 1) & (p >= W_HEAVY)
    heavy = np.nonzero(two)[0]
    if len(heavy) > MAX_HEAVY:
        heavy = heavy[np.argsort(-p[heavy])[:MAX_HEAVY]]
    light = amb.copy()
    light[heavy] = False
    t = tv_lam + float(p[light].sum()) + TAIL + FLOAT_SLACK
    base = c0.copy()
    variants = []
    for bits in range(1 << len(heavy)):
        cc = base.copy()
        for hbit, kidx in enumerate(heavy):
            cc[kidx] = mlo[kidx] + ((bits >> hbit) & 1)
        f = np.zeros(M)
        np.add.at(f, cc.astype(np.int64) % M, p)
        variants.append(f)
    return {
        "F": np.fft.rfft(np.array(variants), axis=1),
        "t": t,
        "split": {"w": tv_w, "nu": a_nu, "g": tv_g + a_g},
        "nvar": len(variants),
    }


def phi_max(F1, F2):
    """F1 (V1, 129), F2 (V2, 129) rfft of folded pmfs. Returns (256,) max over variants, c of |phi|."""
    Pd = np.fft.irfft((np.conj(F1)[:, None, :] * F2[None, :, :]).reshape(-1, F1.shape[1]), n=M, axis=1)
    out = np.zeros(M)
    for i in range(0, Pd.shape[0], 64):
        Pm = Pd[i:i + 64][:, IDX]                    # (B, x', c)
        Phi = np.matmul(H[None], Pm)                 # (B, a, c)
        out = np.maximum(out, np.abs(Phi).max(axis=2).max(axis=0))
    return out


def run(dev, floors, s_max, rho=0.02, min_w=1e-4, min_nu=1e-5, min_g=1e-5, log=print,
        max_boxes=5_000_000, init_g=2, init_w=2, init_nu=2):
    s = dev.s
    T = len(floors)
    edges = [math.sqrt(f) for f in floors] + [math.sqrt(s_max)]
    cells = {}

    def cell(gi, wi, ni):
        key = (gi, wi, ni)
        c = cells.get(key)
        if c is None:
            c = frame_cell(dev, gi, wi, ni)
            cells[key] = c
        return c

    def band_of(wi):
        for b in range(T):
            if wi[0] >= edges[b] - 1e-12 and wi[1] <= edges[b + 1] + 1e-12:
                return b
        raise ValueError(wi)

    def splits(a, b, n):
        return [(a + (b - a) * i / n, a + (b - a) * (i + 1) / n) for i in range(n)]

    gints = splits(dev.glo, dev.ghi, init_g)
    wints = []
    for b in range(T):
        wints += splits(edges[b], edges[b + 1], init_w)
    nints = splits(0.0, s, init_nu)
    queue = []
    for gi in gints:
        fr = [(wi, ni) for wi in wints for ni in nints]
        for f1 in fr:
            for f2 in fr:
                queue.append((gi, f1[0], f1[1], f2[0], f2[1]))
    LB = np.zeros((T, M))
    LB[:, 0] = 1.0
    UBmax = np.zeros((T, M))  # final bound: max over finished boxes of UB, per tier
    UBmax[:, 0] = 1.0
    done = 0
    evals = 0
    t0 = time.time()
    rounds = 0
    while queue:
        rounds += 1
        nxt = []
        # evaluate all boxes in this round; LB first from centres
        results = []
        for box in queue:
            gi, w1, n1, w2, n2 = box
            c1, c2 = cell(gi, w1, n1), cell(gi, w2, n2)
            pm = phi_max(c1["F"], c2["F"])
            evals += c1["nvar"] * c2["nvar"]
            tb = min(band_of(w1), band_of(w2))
            results.append((box, c1, c2, pm, tb))
            if c1["nvar"] == 1 and c2["nvar"] == 1:
                LB[: tb + 1] = np.maximum(LB[: tb + 1], pm[None, :])
        cbar = (LB ** 2).mean(axis=1)
        target = np.sqrt(LB ** 2 + rho * cbar[:, None])
        for box, c1, c2, pm, tb in results:
            ub = np.minimum(1.0, pm + 2 * (c1["t"] + c2["t"]))
            ub[0] = 1.0
            if np.all(ub <= target[tb] + 1e-15):
                UBmax[: tb + 1] = np.maximum(UBmax[: tb + 1], ub[None, :])
                done += 1
                continue
            gi, w1, n1, w2, n2 = box
            # choose a split dimension
            cand = []
            if w1[1] - w1[0] > min_w:
                cand.append((c1["split"]["w"], "w1"))
            if w2[1] - w2[0] > min_w:
                cand.append((c2["split"]["w"], "w2"))
            if n1[1] - n1[0] > min_nu:
                cand.append((c1["split"]["nu"] + 0.01 * (c1["nvar"] > 2), "n1"))
            if n2[1] - n2[0] > min_nu:
                cand.append((c2["split"]["nu"] + 0.01 * (c2["nvar"] > 2), "n2"))
            if gi[1] - gi[0] > min_g * dev.g0:
                cand.append((c1["split"]["g"] + c2["split"]["g"], "g"))
            if not cand or done + len(nxt) + len(queue) > max_boxes:
                UBmax[: tb + 1] = np.maximum(UBmax[: tb + 1], ub[None, :])
                done += 1
                continue
            dim = max(cand)[1]
            half = lambda iv: [(iv[0], (iv[0] + iv[1]) / 2), ((iv[0] + iv[1]) / 2, iv[1])]
            if dim == "w1":
                nxt += [(gi, w, n1, w2, n2) for w in half(w1)]
            elif dim == "w2":
                nxt += [(gi, w1, n1, w, n2) for w in half(w2)]
            elif dim == "n1":
                nxt += [(gi, w1, n, w2, n2) for n in half(n1)]
            elif dim == "n2":
                nxt += [(gi, w1, n1, w2, n) for n in half(n2)]
            else:
                nxt += [(g, w1, n1, w2, n2) for g in half(gi)]
        Hlb = -np.log2((LB ** 2).mean(axis=1))
        log(f"round {rounds}: evaluated {len(queue)} boxes ({evals} pair evals), done {done}, "
            f"next {len(nxt)}, cells {len(cells)}, {time.time()-t0:.0f}s, H_lb(grid) "
            + " ".join(f"{h:.3f}" for h in Hlb))
        queue = nxt
        if len(cells) > 400_000:
            cells.clear()
    return {"floors": floors, "s_max": s_max, "LB": LB, "UB": UBmax, "done": done, "evals": evals,
            "rho": rho}


if __name__ == "__main__":
    import argparse
    ap = argparse.ArgumentParser()
    ap.add_argument("dev")
    ap.add_argument("--floors", type=str)
    ap.add_argument("--smax", type=float)
    ap.add_argument("--rho", type=float, default=0.02)
    ap.add_argument("--out", type=str)
    a = ap.parse_args()
    if a.dev == "iphone":
        dev = Dev(17.7, 14.258)
        floors = [24, 38, 64, 100, 181, 300, 512, 800]
        smax = 1350
    else:
        dev = Dev(0.14737758229986592, 1.0)
        floors = [2, 4, 8, 12, 16, 24, 32]
        smax = 49.92625
    if a.floors:
        floors = [float(x) for x in a.floors.split(",")]
    if a.smax:
        smax = a.smax
    logf = open(a.out + ".log", "w") if a.out else None

    def log(m):
        print(m, flush=True)
        if logf:
            logf.write(m + "\n")
            logf.flush()

    log(f"{a.dev}: g0={dev.g0} s={dev.s} gain band [{dev.glo:.4f},{dev.ghi:.4f}] floors {floors} "
        f"S_max {smax} rho {a.rho}")
    res = run(dev, floors, smax, rho=a.rho, log=log)
    res.update({"dev": a.dev, "g0": dev.g0, "s": dev.s, "glo": dev.glo, "ghi": dev.ghi})
    if a.out:
        with open(a.out + ".pkl", "wb") as f:
            pickle.dump(res, f)
    for t, F in enumerate(floors):
        lb = -math.log2((res["LB"][t] ** 2).mean())
        ub = -math.log2((res["UB"][t] ** 2).mean())
        log(f"floor {F}: H from grid points {lb:.4f}, rigorous H (before p0/decode) {ub:.4f}")
