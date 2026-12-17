# NIST SP 800-90B restart test, moto g 2025 front camera (2026-12-08)

The restart test (90B section 3.1.4) on the same source as doc 07, with H_I = 1.80 bits per symbol
from doc 07's non-IID estimate.

**Result: the sanity check fails at H_I = 1.80** (X_max 387, X_cutoff 354). The failure is in 5
columns, which are sample positions. No row fails, and a row is one restart. The weak positions are
at the dim right end of the first red rows, so the cause is spatial: they get less light than the
plane average. A restart does not carry state into the next one. The test passes at H_I = 1.65 and
lower, with H_r = 2.03 and H_c = 2.01.

## Data

- Phone: moto g 2025, camera 1 (front), FACE_DOWN in a dark room, ISO 100, 20 ms, 1024x1024
  crop, red plane (512x512), black 64. The screen was white at brightness 0.6, the collection level,
  for the whole test. This is the same set-up as doc 07.
- vernam-android `3e84270d16` added a debug-only restart mode
  (`am start ... --ez restart_test true --ei restarts 1000`). No collector is made in this mode, so
  nothing from it can become a pad. Release builds ignore the extra.
- Each restart:
  1. Open the camera device.
  2. Create a new capture session with the same manual request (TEMPLATE_MANUAL, AE/AF/AWB off,
     noise reduction, edge, hot-pixel and shading correction off, ISO 100, 20 ms).
  3. Keep the first two consecutive frames whose capture result reports ISO 100 and 20 ms.
  4. Close the session and the device, and wait for the close to finish.
  5. Write 1000 samples: the difference b - a at the first 1000 red positions of the crop in
     row-major order. These are red row 0 (512) and the first 488 of red row 1. This is the order
     the core reads the plane in, so they are the first 1000 symbols after a restart.
- **Delay after a restart: none was added.** The pair is the first two frames the camera delivers.
  Every first frame already carried the locked settings (0 frames skipped in 1000 restarts).
  Open to first frame: median 302 ms (280-330 ms, 737 ms on the first open of the pilot).
  Gap from frame a to frame b: median 33 ms (26-39 ms), which is one frame time.
  The only fixed wait is 5 s before the first restart, while the screen ramps to 0.6.
- **Brightness, logged per restart:** red mean above black of frame a was 11.71-11.90 DN, median
  11.85 DN (frame b the same). This is the same light as doc 07 (11.3 DN for the dumped pairs).
- Run time: 1000 restarts in 422 s (0.42 s per restart), with 0 failed opens.
- Encoding: b - a as a signed byte on the phone (no value clipped; range -9..12). For the tool it is
  offset by +9 to 0..21 (22 symbols, 21 used) and read as 5-bit symbols. The offset matches doc 07's
  `diff` input, so H_I = 1.80 applies to the same symbol.
- File: 1000 rows of 1000 samples, one byte per sample (row = restart). The signed file has SHA-256
  `5d3bf285...e7e500991607`, and the offset file has `aa282807...0445912fa5e97`. Both are not
  published.

## Result

`ea_restart -v <file> 5 1.80` (usnistgov/SP800-90B_EntropyAssessment, the default 5,000,000
simulation rounds):

| H_I | X_cutoff | X_max | Sanity check | H_r | H_c | min(H_r, H_c, H_I) |
|---|---|---|---|---|---|---|
| **1.80** | 354 | 387 | **Failed** | not run | not run | none: the test fails |
| 1.70 | 376 | 387 | Failed | not run | not run | none |
| 1.65 | 387 | 387 | Passed (equal) | 2.035 | 2.015 | 1.65 |
| 1.60 | 400 | 387 | Passed | 2.035 | 2.015 | 1.60 |
| 1.40 | 450 | 387 | Passed | 2.035 | 2.015 | 1.40 |
| 1.30 | 477 | 387 | Passed | 2.035 | 2.015 | 1.30 |

- The 1.80 row is the test as asked. The other rows are diagnostics. They show the highest H_I that
  this data supports. X_cutoff comes from a simulation, so the 1.65 pass at equality is marginal.
- H_r and H_c do not depend on H_I. Both are above 1.80, and the t-tuple estimate is the lowest for
  both. The validation test would pass at 1.80 if the sanity check passed.
- **Rows (restarts): the highest count of one value in a row is 262**, far under the 354 cutoff
  (median 221). A restart does not repeat or fix its first samples.
- **Columns (positions): 5 columns are over 354.** They are positions 495, 492, 509, 507 and 505,
  all in red row 0 at the right end of the crop. The most common value is a difference of 0
  (387 of 1000 at position 495, so about 1.37 bits of min-entropy there).
- The diff variance per position falls toward the right end of both sampled rows: about 4.1 in the
  middle and 1.5 at the end (by 32-position bins: 3.5, 3.9, ..., 4.15, ..., 2.2, 1.9, 1.7, 1.5).
  161 of the 1000 positions have a variance under 2. A difference of two dark-limited frames has a
  variance of 2 x (read noise^2 + shot noise), so less light means a smaller variance. This edge of
  the crop is lit more weakly by the screen, or its lens shading is stronger.

## What it means

- Doc 07's 1.80 is an average over the whole 512x512 plane. The first 1000 positions after a
  restart are on the dim top edge of the crop, and some of them hold less entropy than that average.
  So at the sample level, a single H_I of 1.80 is too high for every position.
- The live credit is not affected by this result. The core credits about 0.83 bits per symbol
  (doc 07), which is below the weakest position measured here (about 1.37, by the naive
  most-common-value count) and below 1.65.
- The test gave no sign that a restart carries state into the next one. A flaw of that kind would
  show as a high count in a row, and no row came near the cutoff.

> **Evidence limit (review, 2026-12-08).** "Dim columns" explains the failure but does not excuse
> it under 90B, which requires the claim to hold at the worst position. The comparison above sets
> the average credit (0.83) against one position's entropy; those are not comparable. The per-pixel
> credit may still be right, but only a per-signal-level, per-position test of the model can show
> it (not done yet; the restart file holds the difference only, not the signal level).

## Not done

- A restart test on positions from the centre of the crop, or spread over the plane. The test as
  run uses the first 1000 symbols in the core's read order, which is what 90B asks for.
- A per-position (or per-region) entropy estimate across the whole plane, to see how far the dim
  edges fall below the average. The core's per-pixel photon-transfer model should cover this, but it
  is not checked against these numbers here.
- The 90B IID permutation tests, and the bit-string estimates (ea_restart computes H_r and H_c on
  the symbols only).
- Restart tests on more phones and on the torch-down mode.
- I did not check the screen's light uniformity directly. The edge-falloff cause comes from the diff
  variance alone.
