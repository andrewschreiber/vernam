"""Lowest true current-pair mean that passes the per-pixel motion check while the pixel is placed
in tier F by its previous-pair estimate (generator.rs: S_lo = S_hat - 3 sqrt(var1/2) >= F;
motion: |s2c - s2p| <= ceil(5 * 2 sqrt(var1)), sum units). Adversary sets the previous pair's mean at
S_p (estimate ~ S_p) and the current mean at the edge of the window."""
import math, sys
devs = {"iphone": (17.7, (1.84*17.7)**2 + 14.258**2/12, [24,38,64,100,181,300,512,800]),
        "moto": (0.14738, 0.3803, [2,4,8,12,16,24,32])}
for name, (g, o, floors) in devs.items():
    print(name)
    for F in floors:
        S = F
        while S - 3*math.sqrt((o+g*S)/2) < F: S += 0.01*max(1,F/50)
        thr = math.ceil(5*2*math.sqrt(o+g*S)) / 2   # mean units
        print(f"  floor {F:6}: S_prev {S:8.1f}  window +-{thr:7.1f}  lowest current mean {max(0,S-thr):8.1f}")
