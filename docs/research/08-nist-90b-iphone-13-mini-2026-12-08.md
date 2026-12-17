# NIST SP 800-90B non-IID estimate, iPhone 13 mini front camera (2026-12-08)

The iPhone counterpart of `07-nist-90b-moto-g-2026-12-07.md`.

## Data

- Phone: iPhone 13 mini, iOS 18.6, front camera (Bayer RAW `bggr`, 14-bit, black 2112, white
  16383), face down on white paper lit by the screen. ISO 400, 1/30 s, centred 1536x1536 crop.
  These are the fork's default face-down settings, not the moto g's.
- Capture: vernam-ios `Vernam/EntropyHarness` (`da03a2ad9f6`, `-dump 1`), a test-only app that runs
  the fork's real `VernamRawCamera.swift` and `VernamEntropy.swift` with core `990393f`. It saved
  pairs 10, 40, 70 and 100 of the collection. The red plane mean is about 382 DN above black in
  every pair; the pair difference has a standard deviation of about 127 DN.
- Input to the tool (`ea_non_iid -v diff8.bin 8`): the red-plane pair difference `b - a`, low
  8 bits, which is the core's symbol at gain step 1 DN and `symbol_bits` 8 (`generator.rs`).
  262144 samples from each pair, 1,048,576 in all. The calibration mask (48388 pixels) is not
  applied here: all red pixels are included.

## Result

| Input | H_original | H_bitstring x 8 | Assessed (min) |
|---|---|---|---|
| diff, 8-bit | 5.513 (t-tuple) | 5.786 (compression 0.723) | **5.51 bits per symbol** |

## Comparison with the core's credit

The run that saved these pairs credited min k 5396 bits per 4096-symbol block, about 1.32 bits
per symbol after the safety factor. The 90B estimate is about 4.2 times higher. On the moto g the
margin was about 2.2 times (0.83 against 1.80).

> **Evidence limit (review, 2026-12-08).** The "times higher" ratio compares unlike things. The
> 90B estimators measure everything in the symbol, including read noise and the sensor's code
> grid. The credit comes from the photon-transfer model, which gives read noise to the attacker,
> then applies a 0.5 safety factor. The ratio is not a safety margin. The test that supports the
> credit is a per-signal-level, per-position comparison of the model's h with the measured
> min-entropy (not done yet). The 90B input here is also not the generator's own symbol stream
> (the calibration mask is not applied and the pairs are not consecutive).

The same run: calibration OK (bound 4.75 bits per sample, read noise 1.83 e-), 16.01 MiB in 28.8 s
(33 MiB/min, 12 frames/s), 0 drops, 0 failures, 0 of 50.3 allowed 90B alarms, grade 0. An earlier
run the same day gave the same numbers (16.08 MiB in 29.1 s, grade 0).

## Not done

- Restart tests and the IID permutation tests.
- PractRand on the extractor output (the harness drops the bytes; it has no test-output option).
- Other iPhones, other settings, the back camera.
- Masked pixels removed before the estimate.
