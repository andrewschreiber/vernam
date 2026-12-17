"""Turn the branch-and-bound envelope (envbb JSON) into rigorous H_t lower bounds.

env_final(a) = min(1, (1 - p0) * UB(a) + p0 + delta_dec)   for a != 0, env_final(0) = 1.
  p0: extra point mass at X = 0 (equal pixels): phi = (1-p) phi_model + p, |phi| <= (1-p0)|phi_model| + p0.
  delta_dec: 2 * P(decoded symbol != n2 - n1), from the step mismatch |s_true/s_cal - 1| <= eta.
c = 2^-8 sum_a env_final(a)^2 is computed exactly in rationals from the float64 env values; then
H = -log2 c is bounded below with mpmath interval arithmetic.
"""
import json, math, sys
from fractions import Fraction
import mpmath
from mpmath import iv

iv.dps = 30


def delta_decode(step, g_hi, lam_max, sigma_r_e, eta):
    """2 * P(misdecode). Misdecode needs |dn| >= N* = (1/2 - 1/step)/eta, and
    |dn| <= |g (K2 - K1 + R)| / step + 1, R ~ N(0, 2 sigma_r^2) (read-noise difference, electrons).
    So need |K2 - K1 + R| >= t = (N* - 1) step / g_hi. Chernoff with the worst means (one frame at
    lam_max, the other at 0), both signs."""
    if eta == 0:
        return 0.0
    nstar = (0.5 - 1.0 / step) / eta
    t = (nstar - 1) * step / g_hi
    var_r = 2 * sigma_r_e ** 2
    best = 1.0
    for i in range(1, 4000):
        th = i / 4000 * 2.0
        e = lam_max * (math.exp(th) - 1) + th * th * var_r / 2 - th * t
        best = min(best, math.exp(e))
    p = 2 * best  # two signs
    return 2 * p


def h_lower(env):
    c = sum(Fraction(x) ** 2 for x in env) / 256
    ci = iv.mpf([mpmath.mpf(c.numerator) / c.denominator] * 2)
    # interval for c then -log2 c; take the lower end
    num, den = iv.mpf(c.numerator), iv.mpf(c.denominator)
    h = -iv.log(num / den) / iv.log(2)
    return float(h.a), c


def finish(js, p0, ddec):
    out = []
    for t, F in enumerate(js["floors"]):
        ub = js["UB"][t]
        env = [1.0] + [min(1.0, (1 - p0) * u + p0 + ddec) for u in ub[1:]]
        # round each up to a float that is >= the exact real expression: add 1e-12 slack
        env = [min(1.0, e + 1e-12) if i else 1.0 for i, e in enumerate(env)]
        h, _ = h_lower(env)
        hg = -math.log2(sum(x * x for x in js["LB"][t]) / 256)
        hr0 = -math.log2(sum(x * x for x in ub) / 256)
        out.append({"floor": F, "H_grid": hg, "H_rig_model": hr0, "H_rig": h})
    return out


if __name__ == "__main__":
    path, dev = sys.argv[1], sys.argv[2]
    p0s = [float(x) for x in sys.argv[3].split(",")]
    js = json.load(open(path))
    if dev == "iphone":
        lam_max = js["smax"] / js["glo"]
        ddec = delta_decode(js["step"], js["ghi"], lam_max, 1.84, 0.002)
    else:
        ddec = 0.0
    print(f"{dev}: delta_dec = {ddec:.3e}, rho = {js['rho']}, boxes {js['done']} (forced {js['forced']})")
    for p0 in p0s:
        print(f" p0 = {p0}")
        for r in finish(js, p0, ddec):
            print(f"  floor {r['floor']:7.1f}: H_grid {r['H_grid']:.4f}  H_rig(no p0) {r['H_rig_model']:.4f}"
                  f"  H_rig {r['H_rig']:.4f}")
