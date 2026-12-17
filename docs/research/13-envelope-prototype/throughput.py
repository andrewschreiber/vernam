"""Throughput of tiered flat credit on the real iPhone pairs, and the model check of P(X = 0).

Usage: throughput.py <mu_json>   where mu_json = {"floors": [...], "H": [...]} (rigorous H_t).
Each pixel goes to the highest tier whose floor its estimate S_lo meets (S_lo from another
pair, as in today's generator). Output per pair = sum_t n_t * mu_t - (n_t / N) * (leak + 190),
mu_t = H_t - 23/N (the doc's rule). Partial blocks carry over between pairs, so the count is the
long-run rate.
"""
import sys, json, math
import numpy as np

import os
D = os.environ.get("IOS_PAIRS", "ios-pairs/")  # dir of pairNa.u16 / pairNb.u16 (1536x1536 LE, bggr)
W = 1536
BLACK = 2112
G, STEP, RN = 17.7, 14.258, 1.84
O = (RN * G) ** 2 + STEP ** 2 / 12
N = 4096
LEAK, OVER = 17, 190


def load(name):
    a = np.fromfile(D + name, dtype="<u2").reshape(W, W)
    return a[1::2, 1::2].astype(np.int64)


def model_q_probs(S, nmu=16):
    """P(q=0), P(|q|=1)/2 for the difference symbol at mean S (both frames), averaged over offsets."""
    lam = S / G
    k = np.arange(0, int(lam + 12 * math.sqrt(lam) + 20))
    lp = k * math.log(lam) - lam - np.array([math.lgamma(x + 1) for x in k])
    p = np.exp(lp)
    p0 = p1 = 0.0
    for i in range(nmu):
        for j in range(nmu):
            q1 = np.floor((G * k + STEP * i / nmu) / STEP + 0.5).astype(int)
            q2 = np.floor((G * k + STEP * j / nmu) / STEP + 0.5).astype(int)
            base = min(q1.min(), q2.min())
            L = 2 * (max(q1.max(), q2.max()) - base + 1) + 8
            f1p = np.bincount(q1 - base, weights=p, minlength=L)[:L]
            f2 = np.bincount(q2 - base, weights=p, minlength=L)[:L]
            d = np.real(np.fft.ifft(np.fft.fft(f2) * np.conj(np.fft.fft(f1p))))
            p0 += d[0]
            p1 += (d[1] + d[-1]) / 2
    return p0 / nmu ** 2, p1 / nmu ** 2


def main(mu_path):
    mj = json.load(open(mu_path))
    floors, Hs = mj["floors"], mj["H"]
    mus = [h - 23 / N for h in Hs]
    pairs = [10, 40, 70, 100]
    fr = {n: (load(f"pair{n}a.u16"), load(f"pair{n}b.u16")) for n in pairs}
    res = []
    for i, n in enumerate(pairs):
        pa, pb = fr[pairs[i - 1]]
        va, vb = fr[n]
        s_hat = (pa + pb) / 2 - BLACK
        s_lo = s_hat - 3 * np.sqrt((O + G * np.clip(s_hat, 0, None)) / 2)
        tier = np.full(s_lo.shape, -1)
        for t, F in enumerate(floors):
            if mus[t] > OVER / N:
                tier[s_lo >= F] = t
        counts = [int((tier == t).sum()) for t in range(len(floors))]
        bits = sum(c * mu - c / N * (LEAK + OVER) for c, mu in zip(counts, mus) if c)
        res.append({"pair": n, "counts": counts, "bits": bits})
    # model check of the zero excess, weighted by the scene's S distribution
    va, vb = fr[40]
    s = ((va + vb) / 2 - BLACK).ravel()
    hist, edges = np.histogram(np.clip(s, 1, 1400), bins=28)
    m0 = m1 = 0.0
    for h, a, b in zip(hist, edges[:-1], edges[1:]):
        if h:
            q0, q1 = model_q_probs(max((a + b) / 2, 1.0))
            m0 += h * q0
            m1 += h * q1
    m0 /= hist.sum()
    m1 /= hist.sum()
    q = np.rint((vb - va) / STEP)
    obs0, obs1 = float((q == 0).mean()), float((np.abs(q) == 1).mean() / 2)
    return {"floors": floors, "H": Hs, "mu": mus, "pairs": res,
            "q0_model": m0, "q1_model": m1, "q0_obs": obs0, "q1_obs": obs1}


if __name__ == "__main__":
    r = main(sys.argv[1])
    print(json.dumps(r, indent=1))
