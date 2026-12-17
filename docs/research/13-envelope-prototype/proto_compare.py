"""Prototype: how loose is the Fourier-decoupled bound vs the grid envelope (non-rigorous both)."""
import math, sys
import numpy as np

M = 256
Hm = np.array([[1.0]])
for _ in range(8):
    Hm = np.block([[Hm, Hm], [Hm, -Hm]])
CHI = Hm  # CHI[a, x] = (-1)^{a.x}
CHIF = np.abs(np.fft.fft(CHI, axis=1))  # |chi_a^(k)|


def fold(lam, g, s, mu):
    sp = 12 * math.sqrt(lam) + 12
    k = np.arange(max(0, math.floor(lam - sp)), math.ceil(lam + sp) + 1)
    lp = k * math.log(lam) - lam - np.array([math.lgamma(x + 1) for x in k])
    p = np.exp(lp)
    q = np.floor((g * k + mu) / s + 0.5).astype(np.int64)
    f = np.zeros(M)
    np.add.at(f, q % M, p)
    return f


def grid_env(S_list, g0, s, gains, nmu):
    env = np.zeros(M)
    for gf in gains:
        g = g0 * gf
        fs = [fold(S / g, g, s, s * j / nmu) for S in S_list for j in range(nmu)]
        Fs = [np.fft.fft(f) for f in fs]
        for F1 in Fs:
            for F2 in Fs:
                pd = np.real(np.fft.ifft(F2 * np.conj(F1)))
                P = np.stack([np.roll(pd, c) for c in range(M)], axis=1)
                env = np.maximum(env, np.abs(CHI @ P).max(axis=1))
    env[0] = 1
    return env


def fourier_bound(S_list, g0, s, gains, nmu):
    A = np.zeros(M)
    for gf in gains:
        g = g0 * gf
        for S in S_list:
            for j in range(nmu):
                A = np.maximum(A, np.abs(np.fft.fft(fold(S / g, g, s, s * j / nmu))))
    env = np.minimum(1.0, (CHIF * A[None, :] ** 2).sum(axis=1) / M)
    env[0] = 1
    return env


dev = sys.argv[1]
if dev == "iphone":
    g0, s, Ss = 17.7, 14.258, [38, 60, 100, 181, 300, 512, 900, 1350]
else:
    g0, s, Ss = 0.14738, 1.0, [4, 8, 12, 20, 30, 50]
for i, F in enumerate(Ss):
    Sl = [x for x in Ss[i:]]
    e1 = grid_env(Sl, g0, s, (0.75, 1.0, 1.25), 6)
    e2 = fourier_bound(Sl, g0, s, (0.75, 1.0, 1.25), 6)
    print(f"floor {F}: H grid {-math.log2((e1**2).mean()):.3f}  H fourier {-math.log2((e2**2).mean()):.3f}")
