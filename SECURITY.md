# Security

Vernam is research software. **No cryptographer has reviewed the design or the code**, and most
features have not run on a device. Do not rely on it to protect anything yet.

## Reporting a vulnerability

Email **security@vernam.chat** (the contact in https://vernam.chat/.well-known/security.txt).
Please include the affected revision, the component (`vernam-otp`, `camera-entropy`,
`vernam-transfer`, `vernam-ffi`, `vernam-node`, `push-gateway`, or a fork) and the steps to
reproduce it.

- Report privately first. Please do not open a public issue for an unfixed vulnerability.
- No release exists yet, so a fix lands in the main branch, and the open list below changes
  with it.
- A problem with the claims (the mathematics, the noise model, an argument in `docs/research/`)
  is as welcome as a code bug. If it is not exploitable today, a public issue is fine.

## Threat model (summary)

What Vernam protects: the **content of pad-protected messages and files** between two people who
exchanged a pad in person. Everything else rides Signal and has Signal's protection.

| Adversary | What Vernam claims |
|---|---|
| Network or server (Signal's servers, a push operator, anyone on the path), passive or active, with unlimited computation, including "harvest now, decrypt later" | Pad-protected content is ε-secure: it does not depend on any hard problem. Forging a message succeeds with probability about 2^-98 per try for a short text (Poly1305 under a one-time pad key). The envelope header (pad id, offset, size class) is protected only by Signal's encryption. |
| Someone near the camera who controls the light or the scene, and knows the public extractor seed | **Not claimed today.** The extractor bound against an adaptive source is open (doc 12 §5; doc 13, gaps 3 and 4). |
| A compromised camera, image processor, driver or firmware | **No claim.** A fake sensor that draws its noise from a generator the attacker knows passes every statistical test. |
| Someone who seizes an unlocked phone, or malware on either phone | **No claim** for the unused pad and future messages. Used pad is crypto-shredded, so past messages stay protected if the key store really destroys keys (see the Desktop limit below). |
| Someone who restores a phone backup or rolls back app state | Partial: pad files and state are excluded from backups, and rollback is detected by a per-pad counter and by the peer's acknowledgements. Gaps are listed below. |
| An attacker during the in-person transfer | The link is authenticated by a QR secret (or a 10-digit SPAKE2 code) and a 4-word / 12-digit compare on both screens. The transfer itself is computational (X25519, HKDF, XChaCha20-Poly1305). |

Out of scope: metadata (who talks to whom, when, message size class), groups, chats with regular
Signal users, and Signal-only attachments.

**The secrecy claim** (wording from doc 12 §7 and §8):

- Each extracted block is within statistical distance ε = 2^-64 of uniform. A pad's total is the
  sum over its blocks: about 2^-43 for 1 GB. A one-time pad with such a key is **ε-secure**, not
  Shannon **perfectly secret**.
- The bound holds for sources that do not depend on the fixed public seed, except with
  probability δ = 2^-64 per generator session (S·2^-64 over S sessions). That δ is a probability
  over a seed drawn uniformly. The shipped seed is a SHA-256 output, so carrying δ over to it is a
  random-oracle belief, not a theorem (doc 12, assumption A1).
- It rests on an **assumed physical model**: independent photon shot noise as modelled, with read
  noise, black level and grid offsets given to the attacker. Measurements on two phones are
  consistent with the model; they do not prove it.

## Open security items

The list below is public on purpose. Sources: doc 12 = `docs/research/12-toeplitz-seed-architecture-review-2026-12-09.md`,
doc 13 = `docs/research/13-tiered-credit-envelope-prototype-2026-12-09.md`,
doc 14 = `docs/research/14-defect-fixes-on-device-2026-12-09.md`, and `docs/STATUS.md`.

### Camera generator and extractor

1. **Adaptive source (light-controlling attacker).** Open. A fixed linear extractor has sources
   that defeat it (doc 12 §5.1), and counting the attacker's choices does not close the gap
   (§5.2). The recommended route, tiered flat credit with a rigorous Walsh envelope, is a
   prototype only (doc 13).
2. **Health-check selection is not covered by the envelope theorem** (doc 13 gap 3). The theorem
   bounds unconditioned product sources, but the generator drops pixels, pairs and blocks on tests
   of the block's own data. A candidate repair (test only data that is not extracted, and halt
   instead of drop) is unproved.
3. **The per-frame floor is not enforced** (doc 13 gap 4). Tiers come from the previous pair. A
   fully dark current pair could still be credited at low floors. The D2 current-pair bound
   (core `a9e752d`) narrows this; the prototype has not been re-run against it.
4. **Seed provenance (doc 12 A1).** δ assumes a uniform seed; the shipped seed is
   SHA-256("Vernam Toeplitz seed v1" ‖ counter). A verifiably quantum seed under a published
   selection rule is recommended (doc 12 §3.3, §8) and not done.
5. **Conditional min-entropy across blocks (doc 12 A3).** Pixel independence is measured only at
   calibration. Crosstalk and image lag are not measured.
6. **Fixed block count (doc 12 A4).** The session bound assumes N fixed in advance; in practice N
   depends on the data.
7. **Leak accounting.** Still uncharged: a fifth later block (brightening), the per-pair block
   count, and a failed block's scalar statistics (`docs/STATUS.md`, D3).
8. **Lesser items (doc 12 §4).** A failed block can contain carry-over symbols from the previous
   pair's tail (by design). Grade 0 is checked when bytes are taken, not when they are made.
9. **Frame ledger residuals (D1).** A reinstall or a restored older ledger forgets frames; two
   devices are not cross-checked; a replay that changes any clean sample is not caught across
   sessions.
10. **Doc 12 §8, "still needed to substantiate the claims":**
    - a rigorous envelope bound in interval arithmetic over continuous parameters;
    - tiered flat credit implemented, with throughput measured on both phones;
    - a proof bounding the sum–difference coupling under Poisson noise (after the D2 fix);
    - crosstalk and image-lag measurements on the clean plane;
    - the cause of the iPhone's equal pixels;
    - a per-level, per-position comparison of model entropy with measured min-entropy;
    - for a CURBy seed: written terms, pulse-error composition, how its SHAKE256 seed step enters
      its bound, and whether operators can withhold pulses;
    - an outside expert review of the envelope theorem, the δ composition, the leak accounting and
      doc 12;
    - if the seedless BCH route is pursued: the code construction, its bit-0 envelope over the
      full parameter range, and throughput on both phones.
11. **Not verified on a device (doc 14):** an iPhone A/B of the D1–D5 fixes on one scene (only a
    synthetic ratio exists); the cause of 13 extra moto g ledger records; a replay caught on a
    device (unit tests only); ledger behaviour after a real power loss.

### Pad engine and forks

12. **A2: a false `ACK` burn.** A linked device can report its own party's slab epoch in an `ACK`
    for a peer slab, and a new device copy's re-derived `highest_ok` can exceed the owner's cursor.
    Either makes the owner burn every lane (stop sending) with no real rollback. No test covers it.
    The FFI also has no `burned` accessor, so an app infers a burn and can miss one.
13. **Rollback resistance (STATUS gap 7).** Android's public SDK cannot request rollback-resistant
    Keystore keys; the iOS Keychain counter rolls back with the Keychain; Desktop's counter lives
    with its wrap keys. A full-device rollback is found only by a peer `ACK`. On a vault with no
    counter, a rollback to a state between `add_device` and the export is not found.
14. **D9: Desktop shredding is a file overwrite.** Each wrap key is a file sealed with one
    long-lived Electron `safeStorage` key. An APFS local snapshot or the SSD can keep an old key
    file, and someone with the disk and the login Keychain password can open it. Desktop states
    this limit in its settings.
15. **The hand-off counter is not forgotten on shred.** Android `forgetPad`, iOS `forgetCounter`
    and the Desktop counter files remove only the `pad_id` counter. The FFI and Node addon do not
    expose `handoff_counter_id`. On Android this leaves one Keystore key per pad that made a
    hand-off.
16. **iOS: a revoke loses a carrier file not yet downloaded.** A `B_*` carrier from the revoked
    device whose attachment is not downloaded cannot be opened first, falls past the final cursor
    and is refused.
17. **Android P6: media pre-upload.** Choosing the camera or gallery first still pre-uploads with
    no recipient: a finished upload stays on Signal's CDN, its key never sent. Mixed destinations,
    view-once and scheduled sends to a pad chat are refused, not split.
18. **No run-time testing.** Sending and opening pad messages, pad transfer between phones, push,
    linked-device copies and Desktop have not run on devices (`docs/STATUS.md`, "Not verified").
19. **No cryptographer's review** of `vernam-otp`, `vernam-transfer`, `camera-entropy` or the
    carrier inside Signal.

### Dependencies

20. ~~**crypto-bigint 0.5.5 timing variability (RUSTSEC-2026-0387)** in `services/push-gateway`,
    through p256 0.13, which signs the APNs provider token (ES256) with the APNs key.~~ **Fixed
    2026-12-09:** the gateway moved to p256 0.14 (crypto-bigint 0.7.12, past the patched 0.7.9),
    and `deny.toml` no longer ignores the advisory.
21. **curve25519-dalek 4.1.3 AVX-512 backend bug (RUSTSEC-2026-0620)**, through `spake2` and
    `x25519-dalek` in `vernam-transfer`. Not reachable in Vernam builds: 4.x selects that backend
    only on nightly Rust on an AVX-512 CPU, Vernam builds on stable, and x25519 is unaffected.
    Ignored in `deny.toml` with that reason.

The rest of the 2026-12-07 audit's low-severity items are in `docs/audits/`.
