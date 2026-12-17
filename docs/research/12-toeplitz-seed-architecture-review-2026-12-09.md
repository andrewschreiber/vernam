# Toeplitz seed architecture review: public quantum seed, reuse, adaptive sources (2026-12-09)

Question: can Vernam drop every computational assumption from Toeplitz seed selection by
bundling one reusable, publicly sourced quantum-random seed? This report audits the current
code, reviews the literature and beacons, analyses the adversary, compares five architectures,
and recommends one. **No implementation changes were made.**

Method: three independent reviews on 2026-12-09 (a code audit of core `4199cdc`; a literature
and beacon review that fetched primary sources; an adversary and architecture analysis with
numerical checks against `model.rs`), then this synthesis. Working notes, quoted source texts
and scripts (`seed-research/`, `vernam/fourier.py`, `envelope.py`, `kraft.py`, `floor.py`) are
not published.

Tags used throughout:

- **[M]** mathematical guarantee: proven, with the theorem or proof sketch named.
- **[X]** experimentally or numerically supported: measured on a device, or computed from the
  photon-transfer model (numerical, not measured).
- **[U]** unverified or open.

Secrecy terms: the output is **ε-close to uniform** (statistical distance). A one-time pad with
such a key gives **ε-secrecy** in the composable sense, not Shannon perfect secrecy (section 7).

---

## 1. Summary

1. **A bundled quantum seed alone does not remove the main gap.** Every leftover-hash guarantee
   is an average over a seed that is uniform and independent of the source [M; Tomamichel et al.
   2011, Lemma 2; HILL 1999, Lemma 4.8]. A quantum seed makes "the seed was drawn uniformly"
   true instead of heuristic. It does nothing against a source that adapts to the seed. No fixed
   seed works for every high-min-entropy source [M; Vadhan, *Pseudorandomness*, Prop. 6.11;
   Dodis–Ristenpart–Vadhan 2012, Prop. 3.1]. For Toeplitz this is concrete: a source uniform on a
   coset of ker T has min-entropy ≥ n − m and maps to a constant.
2. **A quantum seed becomes valuable together with a change to the credit rule.** A Walsh-envelope
   bound (section 5.3) covers every source the physics allows, chosen after the seed is known,
   under one seed-quality event of probability ≤ δ for all sessions and devices. That event is a
   probability over the seed draw. With a verifiably quantum seed, the probability is real. With
   today's SHA-256 label, it rests on a random-oracle belief.
3. **The bound does not cover today's per-symbol credit.** It needs "tiered flat credit": every
   symbol in a block credited at one tier value [M for the bound; X for the numbers]. On the
   numbers computed so far, tiered credit gives the same or more output than today.
4. **A seedless alternative exists on paper:** bit 0 of each symbol through an explicit binary
   code of proven distance (e.g. BCH). It needs no seed and has no δ, at about 4 times less
   throughput. It is an estimate only, not built [U].
5. **Five defects need fixing whatever the seed choice:**
   - (a) a replayed frame stream now gives byte-identical pads across sessions (a two-time pad);
   - (b) an attacker who controls the light can over-credit by dimming under the motion
     threshold, with no seed knowledge needed;
   - (c) the leak deduction does not cover everything the report publishes;
   - (d) one SPEC sentence is false;
   - (e) the output buffer has no cap.

   Details are in section 4.
6. **Beacons:** CURBy (NIST/CU Boulder) is the strongest public source found. It is Bell-test
   certified and gives 512 bits per pulse at about 186 pulses per day. A 2^16-bit seed is 128
   pulses (about 0.7 day). Three caveats: CURBy's own extractor seed is a DRAND pulse expanded by
   SHAKE256, so a CURBy pulse is not CSPRNG-free; no licence for bundling was found; and the paper
   does not rule out an operator holding back pulses.

**Recommendation (section 8):** fix the five defects first. Then implement tiered flat credit with
a rigorously computed envelope, keep Toeplitz, and bundle one verifiably quantum seed chosen by a
selection rule published in advance. Claim ε-secrecy against a remote or light-controlling
adversary, and nothing against compromised hardware. Keep the seedless BCH route as the fallback
if the envelope cannot be made rigorous.

---

## 2. Current implementation (core `4199cdc`)

### 2.1 Seed generation, storage and use [M: verified in code]

- **Construction:** seed bytes = SHA-256("Vernam Toeplitz seed v1" ‖ be64(ctr)), for ctr = 0, 1, ….
  Bit i is bit i mod 8 of byte ⌊i/8⌋ (`toeplitz.rs:55, 88-103`). A test pins the full 262,144-byte
  stream. The audit reproduced it independently.
- **One matrix for everything:** each generator makes `fixed_seed(2n)` once (`generator.rs:512`).
  A block reads the first n + m − 1 bits. T[i][j] = s[i + j], so a block with a smaller m uses the
  first m rows of one fixed n × m_max matrix. All blocks, sessions, devices and installations use
  the same matrix. Nothing in the extractor is per-device or per-session.
- **No OS randomness on the grade-0 path:**
  - the crate depends only on `sha2` and `zeroize`;
  - `getrandom` appears only in the grade-1 CSPRNG mix (`vernam-ffi/src/entropy.rs:550-556`);
  - grade-0 bytes are copied out unchanged.

### 2.2 Dimensions and accounting [M: verified in code]

| Quantity | Value | Where |
|---|---|---|
| Symbol | low 8 bits of round((v_b − v_a)/step), two's complement | `generator.rs:847-850` |
| n (input bits per block) | 4096 symbols × 8 = 32,768 | `generator.rs:89-90` |
| k (credited min-entropy) | 0.5 · Σ_bins count · h_bin − 17 (leak for m and pass/fail) | `generator.rs:929, 986, 467` |
| h_bin | min(h at calibrated gain, h at measured gain on a 1/64 grid, h_bound) | `generator.rs:910-927` |
| m (output bits) | ⌊k − 190⌋ (ε = δ = 2^-64), at 0 the block fails | `toeplitz.rs:68-82` |
| Seed bits used | n + m − 1, at most 2n allocated, m ≤ n − 207 | `toeplitz.rs:106-121` |

| Phone | typical k | m | seed bits used | output bits per symbol |
|---|---|---|---|---|
| iPhone, low end | 3,800 | 3,610 | 36,377 | 0.88 |
| iPhone, 1.32 bits/symbol credited | 5,407 | 5,217 | 37,984 | 1.27 |
| moto g, min k | 3,430 | 3,240 | 36,007 | 0.79 |

### 2.3 Error per block and per session [M: arithmetic checked]

For a 2-universal family (Toeplitz with n + m − 1 uniform seed bits is exactly universal) and a
seed s that is uniform and independent of X:

    Δ_s = ½‖P_{h_s(X)} − U_m‖₁ ≤ ½·sqrt(2^m·Col(h_s(X)) − 1)
    E_s[Col(h_s(X))] ≤ Col(X) + 2^-m
    ⇒ E_s[Δ_s²] ≤ ¼·2^(m − H₂(X)) ≤ 2^(m − k − 2)                                (1)

Markov's inequality on Δ² (the code calls it Chebyshev):

    P_s[Δ_s > ε] ≤ 2^(m − k − 2)/ε² ≤ δ  ⇔  m ≤ k + 2 − 2·log₂(1/ε) − log₂(1/δ)     (2)

That gives m = k − 190 at ε = δ = 2^-64. Over the N blocks of one session (hybrid argument plus
Cauchy–Schwarz on Σ Δ_i): P_s[Σ Δ_i > N·ε] ≤ δ, with δ independent of N. This needs k_i to bound
block i's min-entropy **given all earlier blocks' inputs and the adversary's knowledge** (A3 below).
Over S sessions the bad-seed probability is S·δ. The SPEC states this.

### 2.4 Assumptions the current code relies on

- **A1 [U]: the central one.** The δ in (2) is a probability over a uniform seed. The seed `v1` is a
  constant. For a given source it is either good or bad. Carrying δ over to `v1` rests only on
  the belief that SHA-256(label ‖ ctr) behaves like a random function with respect to membership
  in the bad set for physical sources: a random-oracle or "nothing up my sleeve" heuristic. No
  computational property of SHA-256 is used in a reduction, and secrecy is not needed. With seed
  min-entropy h ≈ 0, the information-theoretic weak-seed bound is empty: it multiplies the error
  by 2^((d − h)/2) for 2-universal families, with d ≈ 37,767 [M; Hayashi–Tsurumaru 2016, Thm 6,
  eq. (115)].
- **A2 [U]: the source does not depend on the seed.** It is open against a light-controlling
  adversary (section 5). SPEC §4 says so.
- **A3 [X/U]: k_i is a conditional min-entropy given earlier blocks, the light pattern, read noise,
  fixed pattern and all published leaks.** The physics supports it (fresh frames, disjoint pixels,
  per-pixel independence). Pixel independence is only measured at calibration (plane correlation
  ≤ 0.03), not bounded. Image lag and crosstalk are unmeasured.
- **A4 [U]: N is fixed in advance.** In practice N depends on the data (pass, fail, halt). A
  fixed-length pad request largely removes this. A strict proof pads to an N_max fixed in advance.

---

## 3. Public quantum seed

### 3.1 Beacons [fetched sources; see the source table in section 9]

| Beacon | Quantum? | Device-independent? | Output | Verification of a past pulse | Notes |
|---|---|---|---|---|---|
| **CURBy** (NIST + CU Boulder), Kavuri et al., Nature 2025 | yes, loophole-free Bell test | yes | 512 bits per successful run, about 186 per day (7,434 of 7,454 runs) | signed chains (RSA-4096, P-256; not post-quantum); `curby-js-client` checks signatures and causal order; `curby_verify` re-runs the extractor on the raw data | error × success probability ≤ 2^-64 per pulse; extractor Trevisan, seeded by 512 bits of DRAND expanded by **SHAKE256** |
| NIST Beacon 2.0 | partly (combines ≥ 2 RNGs, one a photon QRNG) | no | 512 bits per 60 s | signed, hash-chained, skiplist | not a quantum-only output |
| USTC (Li et al., PNAS 2023) | Bell-test certified | yes | not stated on the abstract page | post-quantum authentication | public access not confirmed |
| Bierhorst et al., Nature 2018 | Bell test | yes | 1024 bits, uniform within 10^-12 | one-off experiment | not a beacon |
| Liu et al., Nature 2025 (trapped ion) | random-circuit sampling | no (restricted adversary) | 71,313 bits | — | computational assumptions |
| ANU QRNG, CLCERT (Chile), Inmetro | — | — | — | — | sites unreachable; not reviewed [U] |

### 3.2 How much seed Vernam needs

- **Today:** at most n + m − 1 ≤ 2n − 208. With n = 32,768 and m ≤ 5,500, about 38,300 bits suffice.
  The code allocates 2n = 65,536 bits. A larger block size raises this linearly. The code
  allows up to `MAX_INPUT_BITS` = 2^20, which needs about 2^21 seed bits.
- **CURBy pulses:** 38,400 bits = 75 pulses (about 0.4 day); 2^16 = 128 pulses (about 0.7 day);
  2^21 = 4,096 pulses (about 22 days).
- **Seed error:** if each pulse is 2^-64-close to uniform given everything else, the concatenation
  of N pulses is about N·2^-64-close (2^-57.8 for 75 pulses) [U: composition of CURBy's per-run
  guarantee across pulses not verified]. Frauchiger–Renner–Troyer eq. (A2) adds this ε_seed once
  to the total, not per block [M].

### 3.3 Bundling with reproducible provenance (no CSPRNG expansion)

1. **Publish a selection rule before the pulses exist.** For example: "the first 128 successful
   CURBy-Q rounds after <date-time UTC>, in round order, each pulse's 512 bits concatenated". This
   stops anyone, the team included, from picking pulses. Commit to the rule in a public, timestamped
   place (a signed git tag in the public repo, and optionally a NIST Beacon pulse index).
2. **Fetch the rounds and verify each one:** signatures and causal order with `curby-js-client`;
   the extractor output with `curby_verify` (`docker compose run --rm verify <round>`). The
   `curby_verify` README does not mention re-checking the Bell certificate itself [U].
3. **Ship:** the round list, the rule, the concatenated seed bytes, SHA-256 of the seed, and a
   script that re-fetches and re-verifies. The app uses the bytes directly: no expansion.
4. **Licence:** no CURBy terms of use were found. NIST's general copyright page covers NIST
   content only. Ask CU Boulder for written terms before bundling [U].

### 3.4 What a quantum seed buys, and what it does not

- **It buys:** "the seed was drawn uniformly, independently of everything, and nobody chose it"
  becomes an experimentally certified statement (trusting the Bell-test physics and the operators)
  instead of a random-oracle belief. Under any bound of the form "P_seed[bad] ≤ δ", the δ becomes
  a real probability.
- **It does not buy:** protection against a source that adapts to the published seed. That is the
  same for any public seed, quantum or not [M; Dodis–Ristenpart–Vadhan 2012: "If there is any chance
  that the future weak sources can be influenced by the seed, then the extractor guarantees will be
  lost."].
- **Caveat on "CSPRNG-free":** CURBy's Trevisan extractor uses a seed that is 512 bits of DRAND
  expanded by SHAKE256, and CU computers run that DRAND chain. So CURBy's own 2^-64 claim has a
  computational component in the seed path. We did not verify how the paper's bound accounts for
  it [U]. Bierhorst-style one-off Bell experiments also need an extractor seed. No public beacon
  was found whose whole pipeline is free of computational steps.

---

## 4. Defects to fix whatever the seed choice

| # | Defect | Status | Fix |
|---|---|---|---|
| D1 | **Replay gives identical pads across sessions.** Since the fixed seed (`a4bbf7a`), the extractor is a public deterministic function of the frames. The duplicate-frame check is per session (`generator.rs:336-337, 529`). A replayed or re-fed frame stream (HAL fault, injected feed, app bug) yields the same pad bytes in a later session: a two-time pad. A per-installation seed does not help. | [M: verified in code] | A frame-hash ledger across sessions (persisted, per device), checked before credit. |
| D2 | **Dimming over-credit, no seed needed.** The credit uses the previous pair's lower bound, S_lo = ŝ_prev − 2.12·sd₁. The motion check flags only \|s2c − s2p\| > 10·sd₁. The current mean can sit about 3.2·sd₁ below ŝ while flagging ≤ 0.5% of pixels. iPhone example: 90% of pixels dimmed from 200 DN to 0 passes every check and credits k ≈ 5,590 against a model min-entropy of about 1,740 bits. Read noise keeps the real output strong, but the stated shot-noise-only claim fails. The moto g is barely affected. | [X: numerical, within the model] | Credit at min(previous-pair bound, current-pair bound), or a one-sided test that the current pair is not below S_lo. Bound the small Poisson coupling between sum and difference. |
| D3 | **Leak accounting incomplete.** The 17-bit deduction pays for m and pass/fail. The report also publishes k per block (a 1/64 grid, about 7 bits, probably inside the 16 bits for m but not argued) and the reuse statistic on pair P+1 computed against pair P's already-credited differences (a pass/fail bit per pair, plus corr on a soft failure). Neither is charged. | [U] | Write the argument, or charge the bits. |
| D4 | **SPEC §4 says the credit "never depends on the credited samples".** It does, through the current block's measured gain. That can only lower the credit, and the 17-bit charge covers a data-dependent m. | [M: verified in code] | Correct the sentence. |
| D5 | **The output buffer has no cap.** On 2026-12-09 iOS killed the harness at 1023.6 MiB held in the buffer (doc 11; memory is the likely cause, not verified). | [X] | A cap with a typed error. |

Lesser items:

- A failed block can contain carry-over symbols from the previous pair's tail (by design).
- Grade 0 is checked when bytes are taken, not when they are made (documented).
- Comment nits: the toeplitz.rs:10 bound form, and "Chebyshev" for Markov on Δ².

---

## 5. Adversarial source model

Setting: unlimited computation, identical camera hardware, the full source code, and knowledge of
the public seed.

### 5.1 The coset attack exists in principle [M]

For the fixed linear map T (m × n over GF(2)), take any source uniform on x₀ + V with V ⊆ ker T.
It has min-entropy dim V ≥ n − m, yet T maps it to the constant T x₀. Sources with most of their
weight on a few cosets of ker T fail in the same way. So the claim must rest on the camera's
**physically reachable source family** excluding such sources.

### 5.2 Counting the adversary's choices does not close it [M, rough count]

The SPEC's union bound needs log₂ F < k + 34, where F is the number of source distributions the
adversary can choose per block. Per-pixel control of the mean, a 256-way shift of the difference,
and the grid offsets give roughly 2^15 distinguishable distributions per pixel. So log₂ F ≈ 61,000
≫ k + 34. A union over sources is hopeless. A bound that covers all sources at once is needed.

### 5.3 The Walsh-envelope bound [M for the theorem; X for the numbers]

Notation:

- X = (X_1, …, X_N), with X_i ∈ F₂⁸ the symbols.
- φ_P(a) = E_P(−1)^⟨a, X_i⟩ is the Walsh coefficient at mask a ∈ F₂⁸.
- 𝓕 is the set of symbol distributions the adversary can induce at one position.
- env(a) = sup_{P∈𝓕} |φ_P(a)|, c = 2^-8 Σ_a env(a)², H_env = −log₂ c.

**Step 1 (Vazirani XOR lemma, L2 form, from Parseval):**

    Δ(Y, U_m) ≤ ½·sqrt( Σ_{r≠0} ε_r² ),  ε_r = E(−1)^⟨r, Y⟩

**Step 2 (factorisation).** For a product source, ⟨r, T X⟩ = ⟨Tᵀr, X⟩ gives ε_r = Π_i φ_i(u_i),
where u = Tᵀr is split into 8-bit chunks u_i.

**Step 3 (Toeplitz codewords are uniform).** For r ≠ 0 with highest set index i*,
u_j = s[i* + j] + (terms with lower seed index). This is triangular with a unit diagonal, so u is
uniform on F₂ⁿ when s is uniform.

**Theorem.** Let Φ(s) = Σ_{r≠0} Π_i env(u_i)². Then:

    P_s[ ∃ product source X ∈ 𝓕^N, chosen after seeing s, with Δ(T_s X, U_m) > ε ] ≤ 2^m·c^N / (4ε²)

**Proof sketch.** 4Δ² ≤ Φ(s) for every source in 𝓕^N, by steps 1–2. By step 3,
E_s Φ = (2^m − 1)c^N. Apply Markov.

With ε = δ = 2^-64: m ≤ N·H_env − 190. This is the current overhead, with N·H_env in place of k.
The bad-seed event depends only on s and 𝓕, so **one δ covers every session, device and adaptive
adversary**. Side information E is covered if the source is a product in 𝓕 given each E = e.

Two points:

1. **The naive version fails.** A uniform per-symbol bias bound β < 1 does not exist. For |d| < 64
   codes, bit 6 equals bit 7 (both equal the sign), so φ(11000000) ≈ 1 at every signal level
   (0.99995 at 1328 DN on the iPhone) [X]. The envelope sum c handles this, because only the
   average of env² over masks matters.
2. **It does not cover today's credit.** Today each symbol gets its own credit 0.5·h_bin. A union
   over credit profiles costs log₂ K ≈ 5.5–5.7 bits per symbol (K = Σ_t 2^(μ_t − H_t) = 50.5 on the
   iPhone, 45.4 on the moto g), which is more than the credit [X].

**Tiered flat credit closes it** [M for the bound; X for the numbers]:

- Put symbols into block buffers per tier t, meaning signal S ≥ floor F_t.
- Credit every symbol in a tier block at the same μ_t ≤ H_t − 23/N, where
  H_t = −log₂ E_a[ sup_{S ≥ F_t} env_S(a)² ]. The sup runs over all brighter levels, because the
  envelope is not monotone in S.
- The union is then over at most about 130 tiers: about 7 bits once per block, not per symbol.

| Tier floor | μ = 0.5·h(floor) | H_floor | k per full block | today's min k |
|---|---|---|---|---|
| iPhone 38 DN | 1.16 | 1.43 | 4,754 | 4,440–5,396 |
| iPhone 181 DN | 1.75 | 2.80 | 7,139 | |
| iPhone 512 DN | 2.13 | 3.70 | 8,688 | |
| moto g 8 DN | 0.98 | 1.25 | 3,981 | about 3,390 |
| moto g 1 DN | 0.27 | 0.18 | **fails** | |

The envelope values are numerical. They take the sup over offsets μ₁, μ₂ (8 each), all 256
integer shifts and gain 0.75–1.25·g, on a discrete grid. A rigorous version needs interval
arithmetic over continuous parameters [U].

### 5.4 Seedless alternative [U: estimate]

- **Construction:** use bit 0 of each symbol only, with an explicit binary code of proven minimum
  distance d. Then Δ ≤ ½·2^(m/2)·ψ₀^d, where ψ₀ is the envelope of bit 0.
- **Example:** BCH [4095, 4095 − 12t, ≥ 2t + 1] with t = 154 gives m = 2,247 and d ≥ 309.
  - iPhone at S ≥ 382 DN, ψ₀ ≈ 0.068: Δ ≤ 2^-64 with **no seed and no δ**.
  - That is about 0.55 bits per pixel, about 4 times below today's credit.
- **Status:** not built, and ψ₀ is not verified over the full gain range.

### 5.5 Three adversaries

| Adversary | Current claim | With tiered credit + envelope | Notes |
|---|---|---|---|
| (a) Remote, no physical access | Holds [M given A3]: the source is seed-independent, so (2) applies. δ is per session (S·2^-64 across sessions). | Holds, one δ overall | |
| (b) Controls illumination or scene, adaptively, knowing the seed | **Open [U]:** no attack found, no proof. Also D2 lets it over-credit without the seed. | Holds [M + X], given the conditions in 5.6 and D2 fixed | |
| (c) Compromised sensor, ISP or firmware | **Nothing holds.** A fake that draws Poisson + Gaussian from a PRNG the adversary knows passes every statistical test. | Nothing holds | State it as out of scope. The honest iPhone RAW path is already non-linear: a 14.27 DN red code grid, and about 2.1% equal pixels, 8 times the ±1 rate [X; doc 10]. |

### 5.6 Does the shot-noise model give conditional min-entropy and seed independence?

- **Per symbol [M]:** with the read noise given to the attacker (frame offsets μ₁, μ₂),
  max_s P(d = s) ≤ ‖f¹‖‖f²‖ ≤ max_μ Σ_a f_a(μ)² by Cauchy–Schwarz. So the single-μ computation in
  `model.rs` is valid. Unequal frame means change h by ≤ 0.02 bits [X].
- **Across blocks [M, with caveat]:** later blocks use fresh frames or disjoint pixels. Earlier data
  enters only through selection and credit. Caveat: image lag is unmeasured [U].
- **Health-test conditioning [M]:** H_min(X | pass) ≥ H_min(X) − log₂(1/P(pass)). The 1-bit charge
  covers P(pass) ≥ ½ only. One block released at a low pass probability is not separately bounded.
- **Selection coupling [U]:** the motion and clipping checks use the current pair's sum, which is
  correlated with d under Poisson noise.
- **Crosstalk [U]:** electrical crosstalk after collection would correlate neighbouring pixels. No
  spatial-correlation test exists in the code.
- **Non-classical light [U]:** squeezing is limited to about 25% by the Fano check. Twin-beam
  correlated photons would break the product assumption, and no test covers them.
- **Seed independence:** holds for (a) by construction. For (b) it does not hold for today's
  credit. Under the envelope bound it is no longer needed for sources inside 𝓕.
- **Model fit:** the iPhone shows two soft alarms at about 1–2% chance each (doc 10, doc 11) and the
  unexplained equal pixels. That is weak evidence of departures from the model on that path [X].

---

## 6. Seed reuse: conditions and cumulative error

### 6.1 Conditions under which one seed is safely reused [literature, fetched]

| Condition | Statement | Source |
|---|---|---|
| R1 seed independence | The seed is uniform and independent of the source and the side information. ε_seed measures the departure. | Frauchiger–Renner–Troyer, arXiv:1311.4547, eq. (A1) [M] |
| R2 average vs fixed seed | Guarantees hold "on average over the choices of f". For one fixed joint distribution "there is a fixed function f". Markov then bounds the share of bad seeds. | Tomamichel et al. IEEE TIT 2011, Lemma 2 [M] |
| R3 reuse across blocks | Total ≤ k·ε_hash + ε_seed, under the block-source condition H_min(X_i \| X_{i−1} … X_1 C) ≥ ℓ. "the input (random) seed can be reused (with a security parameter increased by ε)". | FRT eq. (A2); Ma et al. PRA 87, 062327 (2013); Cryptomite Thm 5 [M] |
| R4 quantum side information | The 2-universal leftover hash lemma holds against quantum side information. | Tomamichel et al. 2011 [M] |
| R5 public seed | f(X) stays random "even if the function f is known". The seed may be hard-coded at manufacture. | FRT Sec. II [M] |
| R6 adaptive sources | Impossible in general for any fixed extractor. | Vadhan Prop. 6.6, 6.11; DRV 2012 Prop. 3.1 [M] |
| R7 seed published before the source | Accepted when the source cannot depend on the seed. A camera QRNG used "a pre-generated constant" matrix. | DRV 2012; Sanguinetti et al. PRX 4, 031056 (2014) |
| R8 across devices and installations | No new term if the devices' sources are independent given the adversary's information. Count every block one adversary can see. | derived from R3 |

### 6.2 Cumulative statistical error

Per block ε = 2^-64; total ≤ N·ε (+ δ terms). The number of blocks is ⌈bits/m⌉.

| Output | moto g, m ≈ 3,240 | iPhone, m ≈ 3,610 | iPhone, m ≈ 5,217 |
|---|---|---|---|
| 1 MB (8·10⁶ bits) | 2,470 blocks → 2^-52.7 | 2,217 → 2^-52.9 | 1,534 → 2^-53.4 |
| 1 GB (8·10⁹ bits) | 2.47·10⁶ → 2^-42.8 | 2.22·10⁶ → 2^-42.9 | 1.53·10⁶ → 2^-43.4 |
| 1 TB (8·10¹² bits) | 2.47·10⁹ → 2^-32.8 | 2.22·10⁹ → 2^-33.0 | 1.53·10⁹ → 2^-33.5 |

δ terms:

- **Today, for sources fixed independently of the seed:** S·2^-64 over S sessions: 10⁶ sessions
  give 2^-44.1, 10⁹ give 2^-34.1, 10¹² give 2^-24.1. Under the envelope bound: one 2^-64 in total.
- **Quantum seed:** add ε_seed from the beacon, about 2^-57.8 for 75 CURBy pulses [U: composition].
- **Per message:** only the blocks its key spans count, so the per-message distance is far smaller.

---

## 7. ε-closeness is not perfect secrecy

- Δ(K, U) ≤ ε means every distinguisher's advantage is at most ε. By the coupling lemma, a joint
  distribution exists with P[K ≠ U] ≤ ε: the real pad equals an ideal uniform pad except with
  probability ε.
- A one-time pad with key K then satisfies Δ((M, M ⊕ K, E), (M, U, E)) ≤ ε. That is ε-secrecy in
  the composable sense. Two messages' ciphertext distributions differ by at most 2ε.
- **It is not Shannon perfect secrecy**, which needs an exactly uniform K and P(M | C) = P(M)
  exactly. Every claim Vernam makes should say "ε-secure with ε = …", never "perfectly secret".

---

## 8. Architectures compared, and recommendation

| | Guarantee | Assumptions | Offline | Complexity | Failure mode |
|---|---|---|---|---|---|
| (i) One global bundled seed (SHA label today, or a quantum beacon seed) | (a) yes; (b) open | seed independent of the source; for a quantum seed, the beacon's physics and operators | yes | none | adaptive gap; δ per session |
| (ii) One quantum seed per installation (fetched once) | same as (i): a beacon value is public | same as (i) | after setup | low | same as (i). A *secret* per-install seed defeats aiming through secrecy, but then rests on how it was made and kept. |
| (iii) Fresh beacon seed per session, fetched after committing H(raw) | standard leftover hash lemma, fresh seed: m = k − 126 for N·ε, no δ. Closes (b). | beacon unpredictable at commit time (XOR several: CURBy, NIST, drand); raw input fixed after the commit; trusted clock | **no** | high: store raw (6–10 times the output) until the pulse; verify signatures | network loss stops output; round or clock spoofing |
| (iv) Local seed from separate camera frames (comparison, von Neumann, two-source) | secret, so aiming fails; its randomness under (b) is not given | exchangeable pairs; a light change between captures biases comparison and von Neumann bits [M]; two-source needs I(X:Y\|E) = 0 (Foreman et al. 2023, Assumption 6) | yes | medium | biased seed under light control; output loses n₂ − k₂ bits |
| (v) Envelope route: tiered flat credit, any fixed seed; or BCH bit 0, no seed | all sources in 𝓕, adaptive; one global δ (Toeplitz) or none (BCH) | product physics and envelope coverage (5.6) | yes | low to medium | envelope must be made rigorous; BCH costs about 4 times the throughput |

### Recommendation: the simplest architecture that stays offline and defensible

1. **Now, independent of the seed:** fix D1 (cross-session frame-hash ledger), D2 (credit at the
   minimum of the previous- and current-pair bounds), D3 (leak argument), D4 (SPEC sentence) and
   D5 (buffer cap).
2. **Credit rule:** move to tiered flat credit with a rigorously computed Walsh envelope (section
   5.3). This is architecture (v) with Toeplitz. It keeps a fixed seed and offline operation, and
   it turns δ into one global seed-quality event.
3. **Seed:** bundle one quantum seed drawn under a published selection rule (section 3.3), sized
   to n + m_max − 1 (≤ 65,536 bits, 128 CURBy pulses). Under (v) this matters: δ is then a real
   probability over a certified draw. Without (v) it changes only provenance. If CURBy's terms or
   its SHAKE256 step are unacceptable, the fallback is the seedless BCH route (5.4), which needs no
   seed at all.
4. **Claim wording:** "ε-secure (ε ≈ 2^-43 per GB) against an adversary with unlimited computation
   who may control the scene, assuming independent shot noise as modelled. No claim if the camera
   or its firmware is compromised." Never "perfect secrecy".

Rejected: (iii) needs the network at generation time and a commit protocol. (iv) adds an
independence assumption that a light-controlling adversary can break. (ii) gives nothing over (i)
unless the seed is secret.

### Still needed to substantiate the claims

| # | Item | Type |
|---|---|---|
| 1 | Rigorous envelope bound: interval arithmetic over continuous μ, S, gain band, unequal λ₁/λ₂, and the measured zero-difference excess | proof + computation |
| 2 | Implement tiered flat credit; recompute throughput on both phones | implementation + experiment |
| 3 | Fix D2, then bound the sum–difference coupling under Poisson noise | proof |
| 4 | Spatial-correlation (crosstalk) and image-lag measurements on the clean plane | experiment |
| 5 | Cause of the iPhone equal pixels; test P(a = b \| a = v) against P(b = v) | experiment |
| 6 | Per-level, per-position comparison of model h against measured min-entropy (open since docs 07–09) | experiment |
| 7 | CURBy: written terms; whether pulse errors compose; how its SHAKE256 seed step enters its bound; whether operators can withhold pulses | correspondence + review |
| 8 | Outside expert review of the envelope theorem, the δ composition, the leak accounting and this report | independent review |
| 9 | If BCH is pursued: code construction, ψ₀ verified over the full parameter range, throughput on both phones | proof + implementation |

---

## 9. Sources (fetched unless marked)

1. Kavuri et al., "Traceable random numbers from a nonlocal quantum advantage", Nature 2025.
   https://arxiv.org/abs/2411.05247 — 512 bits per pulse; 186 pulses per day; error × success
   probability ≤ 2^-64; Trevisan extractor seeded from DRAND via SHAKE256; "no single party has
   complete control".
2. CURBy client docs, https://curby.gitbook.io/curby-js-client ; verifier,
   https://github.com/buff-beacon-project/curby_verify
3. Bierhorst et al., Nature 556:223–226 (2018), https://arxiv.org/abs/1803.06219
4. NIST Beacon 2.0, https://csrc.nist.gov/Projects/interoperable-randomness-beacons/beacon-20
5. Liu et al., Nature 2025, https://arxiv.org/abs/2503.20498 ; Li et al., PNAS 2023,
   https://arxiv.org/abs/2111.06717
6. Håstad, Impagliazzo, Levin, Luby, SIAM J. Comput. 28(4) (1999), Lemma 4.8,
   https://www.cs.bu.edu/fac/lnd/pdf/hill.pdf
7. Vadhan, *Pseudorandomness*, ch. 6 (Thm 6.18; Prop. 6.6, 6.11),
   https://people.seas.harvard.edu/~salil/pseudorandomness/extractors.pdf
8. Tomamichel, Schaffner, Smith, Renner, IEEE TIT 57(8) (2011), Lemma 2,
   https://arxiv.org/abs/1002.2436
9. Frauchiger, Renner, Troyer, arXiv:1311.4547, Sec. II and Appendix A, eq. (A1)–(A2)
10. Ma, Xu, Xu, Tan, Qi, Lo, PRA 87, 062327 (2013), https://arxiv.org/abs/1207.1473
11. Hayashi, Tsurumaru, IEEE TIT 62(4) (2016), Thm 6, eq. (115), https://arxiv.org/abs/1311.5322
12. Dodis, Ristenpart, Vadhan, TCC 2012, Prop. 3.1, https://cs.nyu.edu/~dodis/ps/condense.pdf
13. Coretti, Dodis, Karthikeyan, Tessaro, ePrint 2019/198
14. Chattopadhyay, Zuckerman, STOC 2016 (ECCC TR15-119); Raz, STOC 2005 (ECCC TR04-099)
15. Foreman, Yeung, Edgington, Curchod, "Cryptomite", Quantum 9, 1584 (2025), Thm 5,
    https://arxiv.org/abs/2402.09481
16. Foreman, Wright, Edgington, Berta, Curchod, Quantum 7, 969 (2023), Assumption 6,
    https://arxiv.org/abs/2009.06551
17. Sanguinetti, Martin, Zbinden, Gisin, PRX 4, 031056 (2014), https://arxiv.org/abs/1405.0435
18. Not fetched (cited through the above): Krawczyk, CRYPTO '94 (Toeplitz universality);
    Impagliazzo–Levin–Luby, STOC 1989; Chor–Goldreich, SIAM J. Comput. 17(2) (1988).
