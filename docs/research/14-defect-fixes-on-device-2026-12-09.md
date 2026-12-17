# Defect fixes D1–D5 on both phones: function and output cost (2026-12-09)

Core `d42d5e6` (doc 12 defects D1–D5, review follow-ups, Android lock fix). Apps: vernam-ios
`5629a00e7ae` harness build; vernam-android `78701a6581`. Both phones face down, as in doc 11.

## Result

- **Both phones keep grade 0 with no halt.** No model or reuse alarms on either phone. The 90B
  alarm counts are far inside their bounds.
- **On the moto g, the phone run found a real bug, now fixed.** The collector refused to start with
  `lock: try_lock() not supported`, because the standard library has no file lock on Android.
  Core `d42d5e6` falls back to an in-process claim on the ledger path.
- **The frame ledger works on both phones.**
  - The iPhone ledger grew to 208 frames, then to 416 after a second session. All records are
    distinct, with no torn bytes. Reopening appends.
  - The moto g ledger holds 1,371 frames after a run that reported 1,358. More records than frames
    is the safe direction. I did not check where the 13 extra frames come from.
  - Records reach disk only when bytes leave the generator. The iPhone `-out 0` run reads no bytes,
    so its ledger held only the header. This is by design.
- **Output cost: about 13% on the moto g (measured) and about 25% on the iPhone (synthetic).**

## Runs

| | iPhone 13 mini | moto g 2025 |
|---|---|---|
| Run | 64 MiB `-out 0`; two 8 MiB `-out 1` | 64 MiB `test_bytes`, stored calibration from doc 11 |
| Grade, halt | grade 0, no halt | `PHYSICAL_TRNG`, no halt |
| 90B alarms (bound) | 0 (246.0) | 5 (456.8) |
| Model / reuse alarms | 0 / 0 | 0 / 0 |
| Min k / min m | 3,668 / not logged | 2,847 / 2,657 |
| Throughput | 22.96 MiB/min, 80.8 KB per pair | 98.9 KB per pair |

## Output cost

**moto g, real device:** same calibration and scene as doc 11 (brightness 0.0158 against 0.0159).

| | bytes per pair | min k | min m |
|---|---|---|---|
| Old core `4199cdc` (doc 11, session 1) | 114.1 KB | 3,353.5 | 3,163 |
| New core `d42d5e6` | 98.9 KB | 2,847 | 2,657 |
| New / old | **0.87** | | |

**iPhone:** the scene differed from doc 11 (level 1 at 39.7 DN against 14.3 DN), so the device
numbers cannot be compared. A synthetic A/B ran the same frames through both cores (3 seeds × 11
credited pairs per row; the `synth` sensor with phone-like gain, step and read noise):

| Scene | iPhone new/old | moto g new/old |
|---|---|---|
| Still | 0.75 | 0.86 |
| Drift ±3% | 0.76 | 0.87 |
| Drift ±10% | 0.78 | 0.96 (mixed with drop counts) |

The synthetic moto g ratio (0.86) matches the device ratio (0.87). Min k drops by about 1,000 bits
per block on the iPhone and about 480 on the moto g. The cause is the larger leak charge (D3, about
35 to about 104 bits) plus the 0.5-bit coupling charge per symbol (D2). The 0.5-bit charge falls on
more symbols on the iPhone.

## Not verified

- An iPhone device A/B on one scene. Only the synthetic ratio exists.
- The cause of the 13 extra moto g ledger records.
- A replay caught on a device. Unit tests cover it.
- Ledger behaviour after a real power loss.
- Doc 13's tiered credit (+20% to +27% on the iPhone) would roughly offset the iPhone cost. It
  waits on the two gaps listed there.

Logs: `m64-iphone.log`, `m8out-iphone.log`, `m8out2-iphone.log`, `m64-moto.txt`,
`ab/` (synthetic A/B tool). These are not published.
