"""Tier tables from the envbb runs: rigorous H_t (with p0 and decode term), mu_t = H_t - 23/N,
k = N mu_t, m = floor(k - 17 - 190). Writes out/<dev>_mu.json for throughput.py."""
import json, glob, re, math, sys
from finish import finish, delta_decode

N = 4096
for dev, p0s in (("moto", (0.0, 0.01)), ("iphone", (0.021, 0.035))):
    files = sorted(glob.glob(f"out/{dev}_F*.json"), key=lambda f: float(re.findall(r"F([\d.]+)", f)[0]))
    files = [f for f in files if re.search(rf"{dev}_F[\d.]+\.json$", f)]
    print(f"\n{dev}")
    print(" floor_DN  H_grid  H_rig(p0=0)  " + "  ".join(f"H_rig(p0={p})  mu  k/block  m/block" for p in p0s))
    first = {}
    for f in files:
        js = json.load(open(f))
        ddec = delta_decode(js["step"], js["ghi"], js["smax"] / js["glo"], 1.84, 0.002) if dev == "iphone" else 0.0
        row = f" {js['floors'][0]:8.0f}"
        r0 = finish(js, 0.0, ddec)[0]
        row += f" {r0['H_grid']:7.3f} {r0['H_rig']:9.3f}  "
        for p in p0s:
            r = finish(js, p, ddec)[0]
            mu = r["H_rig"] - 23 / N
            k = N * mu
            m = math.floor(k - 17 - 190)
            row += f"   {r['H_rig']:9.3f} {mu:6.3f} {k:7.0f} {m:7d}"
            first.setdefault(p, []).append((js["floors"][0], r["H_rig"]))
        print(row + (f"   (decode term {ddec:.1e}, forced boxes {js['forced']})"))
    for p, lst in first.items():
        json.dump({"floors": [x[0] for x in lst], "H": [x[1] for x in lst], "p0": p},
                  open(f"out/{dev}_mu_p0_{p}.json", "w"))
