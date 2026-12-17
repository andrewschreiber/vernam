"""Per-pixel signal estimates on the real iPhone pairs: counts per tier floor, equal-pixel rate.

Red plane of bggr = (odd row, odd col). The estimate for pair N comes from a different pair
(the generator uses the previous pair); S_lo = S_hat - signal_z * sqrt(var1 / 2), var1 = o + g S_hat.
"""
import sys, json, math
import numpy as np

import os
D = os.environ.get("IOS_PAIRS", "ios-pairs/")  # dir of pairNa.u16 / pairNb.u16 (1536x1536 LE, bggr)
W = 1536
BLACK, WHITE = 2112, 16383
G, STEP, RN = 17.7, 14.258, 1.84
O = (RN * G) ** 2 + STEP ** 2 / 12


def load(name):
    a = np.fromfile(D + name, dtype="<u2").reshape(W, W)
    return a[1::2, 1::2].astype(np.int64)


def main(floors):
    pairs = [10, 40, 70, 100]
    fr = {n: (load(f"pair{n}a.u16"), load(f"pair{n}b.u16")) for n in pairs}
    out = {}
    for i, n in enumerate(pairs):
        prev = pairs[i - 1]  # estimate from another pair (cyclic)
        pa, pb = fr[prev]
        va, vb = fr[n]
        s_hat = (pa + pb) / 2 - BLACK
        var1 = O + G * np.clip(s_hat, 0, None)
        s_lo = s_hat - 3 * np.sqrt(var1 / 2)
        s_cur = (va + vb) / 2 - BLACK
        eq = float((va == vb).mean())
        d1 = float((np.abs(vb - va) == 1).mean())
        q = np.rint((vb - va) / STEP)
        row = {"pixels": int(va.size), "equal": eq, "abs_d_1": d1,
               "q0": float((q == 0).mean()), "q_pm1": float((np.abs(q) == 1).mean() / 2),
               "S_hat_median": float(np.median(s_hat)), "S_hat_p01": float(np.percentile(s_hat, 1)),
               "S_hat_p99": float(np.percentile(s_hat, 99)), "S_max": float(s_hat.max())}
        cnt = {}
        for F in floors:
            cnt[str(F)] = int((s_lo >= F).sum())
        row["count_S_lo_ge"] = cnt
        row["count_S_cur_ge"] = {str(F): int((s_cur >= F).sum()) for F in floors}
        out[n] = row
    return out


if __name__ == "__main__":
    floors = [float(x) for x in sys.argv[1].split(",")] if len(sys.argv) > 1 else \
        [24, 38, 64, 100, 181, 300, 512, 800]
    print(json.dumps(main(floors), indent=1))
