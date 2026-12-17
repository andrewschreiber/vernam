# SP 800-90B restart test and PractRand, iPhone 13 mini (2026-12-08)

Follows `08-nist-90b-iphone-13-mini-2026-12-08.md` (non-IID estimate 5.51 bits per symbol). The
moto g counterpart is `09-restart-test-moto-g-2026-12-08.md`.

## Set-up

- iPhone 13 mini, iOS 18.6, front camera, face down on white paper lit by the screen at full
  brightness. ISO 400, 1/30 s, 1536x1536 crop, Bayer `bggr`, black 2112.
- vernam-ios harness `d65ecf05af1` (`-restart N`, `-out 1`), with the shutter sound off
  (`30bc03de02b`). Core `990393f`.

## Restart test (section 3.1.4)

- Each restart makes a new `AVCaptureSession` (the camera powers down between restarts), locks
  the exposure, and takes the first frame pair. No extra settle delay. Open to first pair: about
  0.7 s. 1000 symbols per restart: red-plane `b - a`, low 8 bits (the core's symbol), at the first
  1000 red sites of the crop, row-major (crop rows 1 and 3). 1000 x 1000 samples.
- `ea_restart -v restart.bin 8 5.51`.

| Run | Light (red mean above black) | Sanity check at 5.51 | H_r | H_c | Result |
|---|---|---|---|---|---|
| 1 | about 100 DN to restart 300, then about 550 DN (the light changed) | **Failed** (X_max 80, cutoff 49) | 5.17 | 5.18 | passes at H_I 4.5, fails at 5.0 |
| 2 | 547 to 569 DN, steady | **Passed** (X_max 39, cutoff 49) | 5.50 | 5.31 | **H_I = 5.31 bits per symbol** |

- Run 1's failure was in rows (restarts), not columns. Its excess value was 0, and the count of
  zeros per restart halved where the light rose. Less light gives a smaller difference spread, so
  0 is more likely. Run 2, with steady light, has 19 to 20 zeros per restart in every block of 100
  restarts. I found no sign of state carried from one restart to the next.
- The final restart-adjusted estimate, 5.31 bits per symbol, is about 4 times the live credit
  (about 1.32 bits per symbol in this set-up).

> **Evidence limit (review, 2026-12-08).** 90B treats the 1000 positions as one source, so a
> claim must hold at the worst position. This run passed at every position, but the samples come
> from two crop rows only, and the test was run at the 90B estimate, not at the credited h.

## Equal pixels (a finding)

- About 2.1% of red pixels are exactly equal in both frames of a pair (blue 4.5%, green 0.4%).
  That is about 8 times the rate of a difference of +1 or -1. The same holds in the four
  collection pairs of doc 08.
- The equal sites are not fixed: two pairs share only 3.7% of them, and the per-position counts in
  the restart matrix stay under the cutoff. They are not clustered (16x16 tile counts are close to
  binomial). They are not tied to signal level. The values at equal sites favour some low-bit
  patterns, and the raw values' low bits are not uniform overall, so the RAW path is not a plain
  linear ADC output.
- The calibration mask cannot remove them because they move.
- Likely cause (review, same day; not verified on the device): the red codes sit on a grid about
  14.27 DN apart, (16383 - 2112) / 1000, which fits a ~10-bit ADC scaled to 14 bits. P(a = b) is
  3.05% when a is on a grid code and 1.09% when it is not; the pair difference has peaks at
  multiples of about 14. Green has no grid. The conversion gain here (17.7 DN per electron) is
  above the grid step, so the credit at this setting is not affected; at a lower gain (lower ISO)
  it would be. The comb check, which should catch such a grid, reports a step of 1 on this phone.
- Effect: a zero difference at about 2.1% caps the symbol's min-entropy near 5.6 bits. The 90B
  estimates (5.51 non-IID, 5.31 after the restart test) already include it. The live credit comes
  from the photon-transfer model, not from this histogram, and stays far below.

## PractRand on the extractor output

- `-mib 256 -out 1`: 256.04 MiB in 512.8 s (29.95 MiB/min, 11.6 frames/s). Calibration OK (bound
  4.94 bits per sample, read noise 1.84 e-, signal 1 to 1350 DN). 337,758 blocks passed, 150
  dropped (2 failed, 148 rolled back), 0 of 820 allowed 90B alarms, min k 4440.
- PractRand 0.95, `RNG_test stdin -tlmax 256MB`: **no anomalies in 217 test results.**
- At 256 MiB this catches gross faults only.

> **Evidence limit (review, 2026-12-08).** PractRand on the extractor output does not test the
> camera. The Toeplitz seed comes from the OS CSPRNG, so the output looks uniform for almost any
> non-zero input, including an input with far less entropy than credited. Treat a clean PractRand
> run only as a check that the extractor and the byte path are not broken. It is not evidence for
> the entropy credit.
>
> Later the same day (`a4bbf7a`) the seed became a fixed public value (SHA-256 counter mode over
> "Vernam Toeplitz seed v1"), so the claim no longer rests on the OS CSPRNG. PractRand still does
> not test the camera: a fixed seed also makes the output look uniform for most inputs.

## Two photon-transfer slope failures

- The run logged two `PtcSlope` failures: block 2148 (measured 11.0 against an expected 17.7,
  about 4 s into the collection) and block 329957 (24.7 against 17.7, near the end). Both blocks
  were dropped with their pair. Because a non-90B health test failed, the session lost grade 0
  (`grade` is `None`): the app would mix this output with the OS CSPRNG (grade 1).
- Correction (same day, after review): an earlier version of this note called the first failure
  "likely real: the screen brightness ramps". That is wrong. Calibration level 4 already set the
  brightness to 1.0 about 8 s before block 2148, so nothing ramped.
- Both are most likely false alarms of the check itself. A Python re-implementation of the check
  on a simulated sensor (Poisson plus 1.84 e- read noise, this run's scene) failed about 2 per
  million blocks with no fault, with the same pattern (slope -41% to +44%, pooled Fano in range).
  The fit weights use each bin's measured variance, so a bin that is low by chance both pulls the
  slope and narrows the band. Weights from the model's predicted variance gave 0 failures in
  1.945 M blocks. The simulation is not the crate's code.
- The credit was not at risk in these blocks: the block credit already takes the lower of the
  calibrated and measured gain.
- A real light drop (blocks per pair 119 to 90 at t+423 s, probably iOS dimming the screen) did
  not trip the check, as expected: the slope is the conversion gain, not a light measure.

## Not done

- The restart test with the camera process killed (here only the capture session restarts).
- Other iPhones, the back camera, the lit mode.
- The cause of the equal pixels.
- PractRand on gigabytes.
