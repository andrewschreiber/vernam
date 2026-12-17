# Rigorous Walsh envelope for tiered flat credit (prototype, 2026-12-09)

Prototype, copied from unpublished working files on 2026-12-09. Not part of the build. Files:

- `envbb/` (Rust): the rigorous branch-and-bound on the envelope. This is the bound that the tables use.
- `finish.py`: adds the zero mass p0 and the decode term. It computes c exactly in rationals and
  takes a lower bound on H_t with mpmath intervals.
- `hankel_check.py`: an exhaustive GF(2) rank check of u = T^T r for the Hankel indexing.
- `dimming.py`: the lowest current-pair mean that the per-pixel motion check lets through.
- `frames_stats.py`, `throughput.py`: counts on the real iPhone pairs.
- `bb.py`, `proto_compare.py`: Python prototypes. They are superseded, and the tables do not use them.
- `out/*.log|json`: the run logs and the envelope vectors (LB = grid points, UB = rigorous).

The tables and verdict are in ../13-tiered-credit-envelope-prototype-2026-12-09.md. This file holds the method.

## 1. The family F_t

Per pixel and pair, frame j in {1, 2}:

    K_j ~ Poisson(lam_j), independent;  code n_j = round((g K_j + nu_j) / s);  X = (n_2 - n_1 + c) mod 256

- lam_j = S_j / g, with S_j >= F_t for each frame separately (unequal means allowed, up to any ratio).
- g is in [0.75, 1.25] g_cal, the same for both frames. It is bounded by the PtcSlope check (±25 %,
  soft fail, drops the block) and by the pooled Fano check (1 ± 0.25). Gross limits are 0.5–2.
- nu_j is any real: the read-noise realisation, the black offset and the grid offset. All of them are
  given to the attacker. c in Z_256 is the integer part.
  Because the attacker knows nu, the real law is a mixture over nu, and |phi| of a mixture is at most
  the sup. So the Gaussian read-noise tail never enters the envelope.
- Decode: the generator computes round((v_b - v_a)/s_cal). With integer codes v = round(c0 + s n)
  and |s/s_cal - 1| <= eta = 0.002, this equals n_2 - n_1 unless |n_2 - n_1| >= (1/2 - 1/s)/eta.
  The probability of that case is bounded by Chernoff (Poisson plus Gaussian read noise, worst means)
  and is added as 2·P to env. On the moto g, s = 1, so the decode is exact.
- Equal pixels: P = (1-p) P_model + p δ_0 with p <= p0, so env <= (1-p0) env_model + p0.
  On the iPhone the red plane shows 2.10 % raw equal pixels in all four pairs.
  - The code-level zero excess over the model is smaller (see the report).
  - p0 = 0.021 treats every equal pixel as excess. A sensitivity run uses p0 = 0.035, which covers the
    3.05 % on-grid conditional rate from doc 10.
  - On the moto g no excess was measured. I report p0 = 0 and p0 = 0.01.

### Monotonicity lemma (it removes S from the search)

For lam' <= lam, write K = K' + K'' with K' ~ Po(lam') and K'' ~ Po(lam - lam') independent. Then
g K + nu = g K' + (nu + g K''). So for each K'' the law of X is a member of the family at
(lam', nu + g K''), where an integer part goes into c. Hence the law at lam is a mixture of laws at
lam', and sup_{nu,c} |phi| is non-increasing in each lam_j at fixed g. Consequences:

- The sup over all S_j >= F_t (unequal means included) is attained at S_1 = S_2 = F_t.
- The doc-12 remark that the envelope "is not monotone in S" is a grid artefact (8 offsets).
  With continuous offsets it is monotone.
- In a g-box [g_a, g_b], lam = F_t / g_b covers the whole box, so the box needs no TV term for lam.

### The bound per box (sound)

For a box (g in [g_a, g_b], nu_1 in I_1, nu_2 in I_2), take the centre theta0 and any theta in the box.
Couple K under theta and under theta0 identically (same lam = F/g_b). Then

    |phi_theta(a,c) - phi_theta0(a,c)| <= ||P_theta - P_theta0||_1 <= 2 (t_1 + t_2)

- t_j = the Po(lam) mass of K whose code is not fixed over the box, plus the Poisson tail (1e-13,
  Chernoff), plus float slack (1e-9).
- K whose code can take two values and that carry mass >= 0.002 are enumerated (up to 3 per frame,
  so up to 8 variants) instead of charged, when the rest of the ambiguous mass is < 0.01.
- UB_box(a) = min(1, max over variants and c of |phi(a,c)| + 2 (t_1 + t_2)).
- env_t(a) <= max over all leaf boxes of UB_box(a). Every leaf counts. A box that hits the size or
  count limit is kept with its larger UB, so the result is always a valid bound.
- The refinement stops when UB_box(a) <= sqrt(LB(a)^2 + rho·mean LB^2) for every mask, where LB is the
  best grid value seen. rho = 0.02 caps the looseness at about 2 % of c, which is about 0.03 bits.
- Float: the pmf comes from a Lanczos ln Γ (relative error about 1e-15) and has an absolute error
  below 1e-12. The WHT and the correlation use about 2·10^3 float64 adds and multiplies on unit-mass
  vectors. All of this is well under the 1e-9 slack per frame, and finish.py adds 1e-12 per mask
  again. This is a standard float64 error argument, not interval arithmetic in the inner loop.

c_t = 2^-8 sum_a env_t(a)^2 is computed exactly as a rational from the float values.
H_t = -log2 c_t is the lower end of an mpmath interval.

## 2. Gaps found in the theorem and its use (doc 12 §5.3, §5.6)

1. **Hankel uniformity holds.** Take u_j = sum_i r_i s[i+j], and let i* be the highest set index of r.
   For j' >= j, the coefficient of s[i*+j] in u_{j'} is r_{i*+j-j'}. That gives a lower-triangular
   n x n submatrix with a unit diagonal, so the map is onto and u is uniform on F2^n. The largest
   index used is m+n-2, inside the n+m-1 seed. Also checked exhaustively: `hankel_check.py`, all r != 0,
   m <= 8, n <= 16.
2. **The 23/N term double-counts, and it has the wrong parts.**
   - The bad-seed event for a tier only needs that tier's largest m: fewer output rows are a marginal.
     So the union is over tiers, which costs log2 T bits (T <= 130 gives 7.02).
   - The generator already takes the 17-bit leak out of k: ceil(log2(32769)) + 1 = 17, not 16. With
     m = floor(N mu_t - 17 - 190) the condition is mu_t <= H_t + (17 - log2 T)/N. So mu_t = H_t - 23/N is
     safe, by 40 bits per block.
   - Under the envelope route the leak of m carries no information: with flat credit, m is a function of
     the tier. The 1 bit for "passed" is not a valid charge (gap 4). The clean rule is
     mu_t <= H_t - ceil(log2 T)/N, with no leak term.
3. **The family depends on the calibration.** The bad-seed event is defined for one fixed F. F changes
   with g_cal, s and the signal range, and the calibration scene is under the attacker's control in
   adversary (b).
   - "One delta for every device" holds only if the envelope tables come from a fixed, finite set of
     device profiles, with a union over them, and the generator refuses a calibration that its profile
     does not cover.
4. **Health-test gating is outside the theorem.** The theorem bounds Delta for unconditioned product
   sources. The generator releases a block only if tests on the block's own symbols pass:
   - per pixel: the clip and motion skips;
   - per pair: duplicate, reuse, scene change, comb;
   - per block: PTC/Fano, 90B, Untested.
   Each of these is a condition on X. The §5.6 argument (H_min(X | pass) >= H_min(X) - 1) is a
   min-entropy argument, and the envelope route has no min-entropy step. Conditioning on an event that
   depends on X can correlate with T_s X, which an adaptive adversary can choose after seeing s.
   - Per-pixel selection is covered only if F contains the conditional laws.
   - Block- and pair-level gating is not covered at all.
   - Possible repair (not proved here): release decisions depend only on data that the extractor does
     not use (a separate test stream, or the previous block's tests), and a failure halts later output
     instead of dropping the current block.
5. **The per-frame floor is not enforced: the dimming attack.** F_t needs each frame's mean >= F_t.
   The generator places a pixel by the previous pair's estimate. The only per-pixel check on the
   current pair is the sum-based motion window, which is +-5 sqrt(var1) in mean units and includes
   read noise. `dimming.py` gives the lowest current mean that passes:
   - iPhone: 0 DN for every floor up to 181 DN, 9.5 DN at 300, 163 DN at 512, 386 DN at 800.
   - moto g: 0 at 2 DN, 0.4 at 4, 3.5 at 8, 10.4 at 16, 17.6 at 24, 24.6 at 32.
   So an adversary with per-pixel, frame-synchronous light control can darken the current pair. The
   symbol is then read noise only, which is given to the attacker. It is deterministic, yet it is
   credited at mu_t.
   - The pooled Fano check (±25 %) catches this only when a large share of a block is dark. It does
     not catch about 20 % or less.
   - Read noise dominates at low signal, so no per-pixel test on the current pair can tell a 38 DN
     pixel from a dark one. Any such test would itself condition on X (gap 4).
   - This applies to adversary (b) only. The tables below hold under the stated family, that is, for
     a scene the attacker does not modulate per pixel per frame below the floor.
6. **Within-pair splits are unconstrained,** but this is harmless inside F: by the monotonicity
   lemma, any split with both frames >= F_t is dominated by both at F_t. A split with one frame below
   the floor is gap 5.
7. **Non-uniform grid on the iPhone.** Doc 10 reports off-grid codes (P(a=b) is 3.05 % on-grid and
   1.09 % off-grid). The model has a uniform grid, and only the point mass p0 covers the departure.
   The decode term assumes |s/s_cal - 1| <= 0.002, not the comb check's 5 %.

## 3. Design note: tier buffers in generator.rs (proposal only; the core is unchanged)

**Data.**
- `TierTable { profile_id, floors: Vec<f64>, h_env: Vec<f64>, mu: Vec<f64>, p0, gain_band, step, hash }`
  is computed offline by `envbb` + `finish.py`. It is a const per device profile, and its hash goes into
  every claim.
- `Generator::new` refuses a calibration whose g_cal, step or grid fall outside the profile's cover.
  This closes gap 3, at the cost of a union over profiles.

**Flow.**
- In `process_pair`, `bin_table` maps the previous-pair sum to a tier index, not to a credit bin:
  `t = max{t : S_lo >= F_t}`, or SKIP.
- There is one `Block` per tier: `blocks: Vec<Block>`, each holding symbols plus the per-bin
  accumulators for the PTC/Fano checks.
- A symbol goes to `blocks[t]`. When a block reaches N, `finish_block(t)` runs, with:
  - `k = N * mu_t` (flat), `m = output_len(k - leak, eps)`. Or drop the leak and use
    `mu_t = H_t - ceil(log2 T)/N` (gap 2).
  - The 90B tests run on one class per block, with cutoffs from a min-entropy proxy. Note that
    H_env bounds collision entropy, so H_min >= H_env / 2. Use the model h or H_env / 2 for the
    cutoffs, never H_env itself.
  - The measured-gain test stays a model check. It no longer feeds the credit: a gain outside the
    profile's band is a hard failure.
- `rollback` must snapshot every tier buffer (today it snapshots one block). The D5 buffer cap
  applies per tier. A tier block that does not fill within a pair count limit is dropped and counted,
  so stale symbols do not mix sessions.
- `BlockClaim` gains `tier`, `h_env`, `profile_id`. `SEED_DELTA_LOG2` stays per (profile, tier) event,
  and the report states delta_total = (#profiles x #tiers) x 2^-64.

**Claims and SPEC wording.**
- "Each released block is within 2^-64 of uniform for every source in F_t^N, for all but a
  delta_total share of seeds, where F_t is [the family of §1]. The source may be chosen after the seed
  is known."
- Replace "min-entropy k" with "envelope rate H_t" in the claim fields. k = N mu_t is no longer a
  min-entropy claim.
- State the open conditions explicitly:
  - (i) per-frame means >= F_t (gap 5: not enforced against per-pixel, frame-synchronous light control);
  - (ii) product structure across pixels: crosstalk and image lag are unmeasured;
  - (iii) release gating (gap 4);
  - (iv) the uniform code grid with an equal-pixel mass <= p0.
- Keep "no claim if the sensor or firmware is compromised."

**Before writing code.**
- Fix gap 4: separate test data from extracted data.
- Decide what to do about gap 5. The options are physical assumptions, or moving the floor to the
  lowest mean that passes the motion check (from `dimming.py`), which costs most of the iPhone's
  low tiers.
- Make the tier tables for every supported profile with this tool. Have an independent check of
  envbb, at least a second implementation of `box_bound`.

## 4. Results (envbb floor mode, rho = 0.02, 2 threads; logs in out/)

All runs: zero forced boxes, except moto F24 with 2 forced boxes, which are still sound. Independent
sampler (`sample_check.py`): 150–400 random members per tier, unequal means up to S_max included.
No |phi| exceeds UB by more than 3e-13 (float rounding on masks capped at 1).

mu = H - 23/N, k = N mu, m = floor(k - 17 - 190), N = 4096.

iPhone 13 mini (g_cal 17.7, step 14.258, gain 0.75–1.25 g, S_max 1350):

| floor DN | H grid (refined) | H rig, p0=0 | H rig, p0=0.021, eta<=0.0015 | k/block | H rig, p0=0.035, eta=0.002 | k/block |
|---|---|---|---|---|---|---|
| 38  | 1.193 | 1.186 | 1.159 | 4,726  | 1.087 | 4,429 |
| 100 | 2.183 | 2.182 | 2.133 | 8,713  | 2.026 | 8,274 |
| 181 | 2.693 | 2.675 | 2.612 | 10,677 | 2.490 | 10,175 |
| 300 | 3.102 | 3.083 | 3.007 | 12,295 | 2.859 | 11,687 |
| 512 | 3.533 | 3.512 | 3.421 | 13,989 | 3.252 | 13,297 |

moto g (g_cal 0.14738, step 1, gain 0.75–1.25 g, S_max 49.93, exact decode):

| floor DN | H grid | H rig, p0=0 | k/block | H rig, p0=0.01 | k/block |
|---|---|---|---|---|---|
| 4  | 0.728 | 0.714 | 2,902 | 0.708 | 2,875 |
| 8  | 1.179 | 1.161 | 4,734 | 1.151 | 4,692 |
| 12 | 1.478 | 1.463 | 5,971 | 1.451 | 5,921 |
| 16 | 1.686 | 1.668 | 6,809 | 1.654 | 6,753 |
| 24 | 1.970 | 1.949 | 7,962 | 1.934 | 7,899 |
| 32 | 2.183 | 2.167 | 8,853 | 2.150 | 8,785 |

Doc 12's grid numbers were optimistic. iPhone 38 DN: 1.43 there against 1.19 rigorous; 181 DN: 2.80
against 2.68; 512 DN: 3.70 against 3.51. moto 8 DN: 1.25 against 1.16. The cause is the coarse offset
grid (8 offsets). The refined grid search alone already finds the lower values.

Throughput, iPhone pairs 10/40/70/100 (estimate from the other pair, S_lo rule as today):
- Tier counts per pair (38/100/181/300/512): about 110k / 112k / 109k / 104k / 46.7k, so 482k symbols.
- Tiered: 1.097 Mbit/pair (p0 0.021, eta 0.0015) or 1.040 Mbit/pair (p0 0.035, eta 0.002).
- Today's credit on the same frames: 0.865 Mbit/pair (543k symbols, mean 1.64 bits/symbol).
- So the tiered output is +27 % or +20 %.
- run1g (a dimmer scene) gave 0.497 Mbit/pair today.
- moto (model only, no frames): per symbol, tiered mu over today's 0.5 h(bin_lo) is 0.77–0.95 for
  S_lo between 4 and 7 DN, and 1.12–1.47 for S_lo >= 8 DN. The live mean credit, 1.011 bits, matches
  S_lo of about 9 DN, so the change is roughly +15 %. I did not verify this on moto frames.
