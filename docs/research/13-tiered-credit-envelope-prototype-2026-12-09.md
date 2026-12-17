# Tiered flat credit with a rigorous Walsh envelope: prototype (2026-12-09)

Follow-up to doc 12, section 5.3. Can tiered flat credit, with a rigorously computed Walsh
envelope, give a practical output rate on both phones? Code, logs and envelope vectors are in
`13-envelope-prototype/` (its README holds the method). The core was not changed.

Tags: **[M]** proven (sketch in the README), **[X]** computed or measured, **[U]** unverified.

## Result

- **Inside the stated light family, yes on both phones.**
  - iPhone 13 mini: +20% to +27% over today's credit on real frames.
  - moto g: about +15%, from the model only.
- **Against adversary (b) (per-pixel light control), no.** Two gaps stay open (section 4, gaps 3
  and 4). Under (b) the low tiers are not secured. At floors that are safe from dimming, the
  iPhone keeps only about 10% of today's output.
- **Doc 12 was optimistic.** The rigorous H values are lower than doc 12's grid values:
  - iPhone: 1.19 / 2.68 / 3.51 against 1.43 / 2.80 / 3.70 at 38 / 181 / 512 DN;
  - moto g at 8 DN: 1.16 against 1.25.

## 1. The family 𝓕_t

Per pixel and pair, frame j ∈ {1, 2}:

    K_j ~ Poisson(S_j/g),  n_j = round((g·K_j + ν_j)/s),  X = (n₂ − n₁ + c) mod 256

- **Signal:** S₁ and S₂ are each ≥ F_t and chosen independently, so unequal means are included.
- **Offsets:** ν_j is any real value and c ∈ Z₂₅₆. The attacker is given read noise, black level
  and grid offset. So the Gaussian tail never enters the bound.
- **Gain:** g ∈ [0.75, 1.25]·g_cal, shared by both frames. PtcSlope (±25%, soft) and pooled
  Fano (1 ± 0.25) bound it.
- **Decode:** a step mismatch |s/s_cal − 1| ≤ η. The chance of a wrong decode is a Chernoff term
  added to the envelope. Decode is exact on the moto g. On the iPhone, η ≤ 0.0015 is assumed
  from calibration accuracy (14.258 against a 14.271 grid is 0.09%) [U].
- **Equal pixels:** an extra point mass at d = 0 with mass p₀.
  - iPhone: p₀ = 0.021, the full raw-equal rate. The symbol-level excess on real frames is only
    0.5–0.7%, so this is about 3 times conservative. A sensitivity run uses 0.035.
  - moto g: p₀ = 0, with a 0.01 sensitivity run.
- **Monotonicity lemma [M]:** at a fixed gain, more light only mixes the symbol law over offsets
  the attacker already controls. So the worst case for all S_j ≥ F_t is both frames at F_t. The
  non-monotonicity in doc 12 came from its 8-offset grid.

## 2. Method [M, with a float caveat]

- **Search:** branch-and-bound over gain and the two offsets. Each mask and shift has its own
  error radius. A cross term covers a change in both frames at once.
- **Truncation:** Poisson tails are cut at 1e-13 with a Chernoff bound. Float slack is 1e-9.
- **Final step:** c is computed exactly in rationals. H is the lower end of an mpmath interval.
- **Independent check:** a sampler drew 150–400 random members per tier, unequal means included.
  None exceeded the bound by more than 3e-13 (float rounding on masks capped at 1).
- **Caveat:** inside the loop the arithmetic is float64 with a standard error argument and wide
  slack. It is not interval arithmetic.

## 3. Tier tables [X]

μ_t = H_t − 23/N and k = N·μ_t, with N = 4096.

**iPhone 13 mini** (g 17.7, step 14.258, read noise 1.84 e⁻, S_max 1350 DN):

| floor (DN) | H, refined grid | H rigorous (p₀ 0.021, η 0.0015) | k/block | H rigorous (p₀ 0.035, η 0.002) | k/block |
|---|---|---|---|---|---|
| 38 | 1.193 | 1.159 | 4,726 | 1.087 | 4,429 |
| 100 | 2.183 | 2.133 | 8,713 | 2.026 | 8,274 |
| 181 | 2.693 | 2.612 | 10,677 | 2.490 | 10,175 |
| 300 | 3.102 | 3.007 | 12,295 | 2.859 | 11,687 |
| 512 | 3.533 | 3.421 | 13,989 | 3.252 | 13,297 |

**moto g** (g 0.14738, step 1, read noise 3.70 e⁻, S_max 49.93 DN, p₀ = 0):

| floor (DN) | 4 | 8 | 12 | 16 | 24 | 32 |
|---|---|---|---|---|---|---|
| H rigorous | 0.714 | 1.161 | 1.463 | 1.668 | 1.949 | 2.167 |
| k/block | 2,902 | 4,734 | 5,971 | 6,809 | 7,962 | 8,853 |

- **Against today's minimum k:**
  - The iPhone's lowest tier (4,726) is above today's minimum (about 3,780).
  - On the moto g, F = 4 (2,902) is below today's 3,240, and F = 8 (4,734) is above it.
- **Recommended tier sets:**
  - iPhone: 38 / 100 / 181 / 300 / 512 DN.
  - moto g: 4 / 8 / 12 / 16 / 24 / 32 DN.
  - Extra moto tiers at 5, 6 and 10 DN would recover the low-signal loss. They were not computed.

## 4. Throughput and gaps

**Throughput:**
- **iPhone, real pairs:** about 482k symbols per pair land in tiers (110k / 112k / 109k / 104k /
  47k).
  - Tiered output is 1.10 Mbit per pair (1.04 Mbit conservative). Today's credit on the same
    frames gives 0.865 Mbit per pair: +27% (+20% conservative).
  - The dimmer run1g scene gives 0.50 Mbit per pair today.
- **moto g, model only:** per symbol, the tiered credit is 0.77–0.95 times today's for S_lo of
  4–7 DN, and 1.12–1.47 times for S_lo ≥ 8 DN. The live mean credit matches S_lo of about 9 DN,
  so the estimate is about +15%. This is not verified on moto frames [U].

**Gaps in the theorem and in its use:**
1. **Hankel uniformity holds [M].** For T[i][j] = s[i+j], the map from s to u = Tᵀr is lower
   triangular with a unit diagonal. It was also checked exhaustively for m ≤ 8, n ≤ 16.
2. **The 23/N term is safe, but its parts are wrong.** Only the largest m per tier matters, so
   the union costs log₂T, about 7.02 bits for 130 tiers. The 17-bit leak is already out of k.
   The clean rule is μ_t ≤ H_t − ⌈log₂T⌉/N, which leaves about 40 bits of slack per block today.
3. **Product source and health-check selection are not covered [U].** The theorem bounds
   unconditioned product sources. The generator drops pixels, pairs and blocks on tests of the
   block's own data. Doc 12's "−1 bit for passing" is a min-entropy step, and the envelope route
   has no min-entropy step. One candidate repair: test only data that is not extracted, and halt
   on failure instead of dropping. That repair is unproved.
4. **The per-frame floor is not enforced.** Tiers come from the previous pair. The only per-pixel
   check on the current pair is the motion window on the sum, and at low signal it is wider than
   the floor. A fully dark current pair (read noise only) is still credited:
   - iPhone: every floor up to 181 DN; at 300 DN it can drop to 9.5 DN; at 512 DN to 163 DN.
   - moto g: at 8 DN it can drop to 3.5 DN; at 16 DN to 10.4 DN.

   The pooled Fano check does not catch a block that is up to about 20% dark. The current-pair
   bound added for D2 (core `a9e752d`) narrows this. The prototype did not re-run against it.
5. **The family depends on calibration.** "One δ for every device" needs a fixed, finite set of
   device profiles, a union over them, and refusal of calibrations outside the set. Under (b)
   the attacker also controls the calibration scene.

## 5. Design note for the core (not implemented)

- One block buffer per tier, with flat credit k = N·μ_t.
- A tier table per device, with its hash in every claim.
- Rollback across all tier buffers, and a buffer cap per tier.
- 90B cutoffs from H_env/2, not H_env, because H_env bounds collision entropy only.
- SPEC wording that states the open conditions: gaps 3 and 4, crosstalk, and the grid with p₀.

## 6. Not verified

- moto g throughput on real frames.
- Tiers below 38 DN or above 512 DN on the iPhone, and the saturation range.
- The cause of the iPhone's off-grid codes. The model assumes a uniform grid.
- That the true step mismatch η is ≤ 0.0015. At 0.002 the decode term costs about 0.07 bits.
- Image lag and crosstalk.
- A second, independent implementation of the bound step (`box_bound`). Only the sampler checks it.
- An outside review of the monotonicity lemma and the radius proof.

## Next steps

1. Re-run gap 4 against the D2 current-pair bound now in the core.
2. Close gap 3: a proof for selection by health checks, or a change to test-only data and halt
   on failure.
3. Then implement tier buffers in the core and measure both phones.
