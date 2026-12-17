# Health-check false-alarm rates over 1 GiB per phone (2026-12-09)

Thresholds fixed before the runs, in core `4199cdc` (no tuning after). Both phones face down as
in docs 07 and 10. Goal: measure each check's rate against the bound the core computes for it.

## Set-up

| | iPhone 13 mini | moto g 2025 |
|---|---|---|
| App | vernam-ios harness, core `4199cdc` | vernam-android `48b8537cd7`, core `4199cdc`, `test_bytes` |
| Camera | front, ISO 400, 1/30 s, 1536 crop, red plane | front, ISO 100, 20 ms, 1024 crop, 4 clean planes |
| Calibration | gain step 14.258 DN, read noise 1.84 e-, bound 4.88 bits/sample | gain step 1.0, read noise 3.70 e-, bound 3.25 bits/sample |
| Sessions | 1 session, 1023.6 MiB (see "iPhone kill" below) | 4 sessions of 256 MiB on one calibration (the app offers 16, 64 and 256 MiB only) |
| Throughput | about 19 MiB/min over 53 min | 15.9 MiB/min over 64.5 min |

## Result

Every session ended at grade 0, with no halt.

| Check | iPhone count / expected | moto g count / expected | Note |
|---|---|---|---|
| 90B repetition count + adaptive proportion | 16 / 3764 bound | 92 / 7130 bound (sum of 4) | iPhone 1.0e-5 per block; moto g 4.2e-5 per block, about 1/78 of its bound |
| Model (PtcSlope, Fano, BinFano soft tier) | 0 / 0.04 | 0 / 0.095 | no model alarm in 3.7 M blocks |
| Reuse (DuplicateFrame / Correlated soft tier) | 1 / 0.01 | 0 / 0.008 | iPhone frame 4754, band 276, r = 0.219, not gross |
| Hard (gross) failures of any check | 0 | 0 | |

Blocks: iPhone 1,534,835 (1,534,295 passed, 540 dropped: 16 failed, 523 rolled back, 1 partial);
moto g 2,199,950 (2,189,968 passed, 9,982 dropped: 92 failed, 9,890 rolled back).

## Reading

- The fixed model checks raised no alarm in about 3.7 million blocks on two phones. Before the fix
  (`27db101`) the iPhone raised PtcSlope at about 6e-6 per block. The one soft PtcSlope in the
  256 MiB run on `93fda75` did not recur.
- The iPhone reuse alarm is a single event at an expected 0.01, about a 1% chance under the
  model. With the earlier PtcSlope alarm (about 2%), it is weak evidence that the iPhone's RAW path
  sometimes departs from the model (the 14.27 DN code grid; the equal pixels in doc 10). Neither
  cost grade 0. Not explained.
- The moto g 90B alarm count per 256 MiB session rose from 14 (on `93fda75`) to 17–27. All are far
  inside the bound. Not explained.

## iPhone kill

- iOS killed the harness (signal 9) at 1023.57 MiB, 3198 s into collection, a few frames short
  of the 1024 MiB target. Likely cause: memory. The harness never moves bytes out, so about 1 GiB
  of output sat in the generator's buffer. Not verified from the device crash log.
- The real apps move bytes out at the target. Still, the generator's output buffer has no cap. A cap
  with a typed error would turn a caller's mistake into an error, not a killed app.

## Not done

- One single 1 GiB moto g session (needs a 1024 MiB target in the app).
- The iOS crash log for the kill.
- Longer runs (the check bounds are per block; a few GiB more would tighten the reuse estimate on
  the iPhone).

Logs: `run1g-iphone.log`, `run1g-moto-logcat.txt`, `run1g-screen-finals.txt` (not
published).
