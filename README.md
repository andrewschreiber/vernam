# Vernam

Vernam is an open-source Signal client, in the spirit of Molly, that adds a **one-time-pad (OTP)
layer** on top of Signal's normal end-to-end encryption.

- **Pads come from the camera.** The phone reads raw sensor frames and keeps the photon shot noise.
  Live health tests check it, and a Toeplitz extractor turns it into pad bytes.
- **Pads move in person, never over the internet.** Two people exchange a pad over a local link
  only: the same Wi-Fi, a hotspot, or a cable (SPEC §5.11, §5.12). The core refuses any address
  that could reach the internet. The stream is encrypted and authenticated under Vernam's own
  transfer, paired by a QR code or a short code.
- **Messages use the pad and also ride Signal.** Each pad byte is used once, and used pad is
  crypto-shredded (on Desktop only by file overwrite: see `SECURITY.md`).
- **Targets:** iOS and Android (camera pads), and macOS, Windows and Linux (pads from a phone).

Unofficial. Not affiliated with Signal. Licence: AGPL-3.0-only (see `LICENSE` and `NOTICE`); the
`vernam-otp` and `camera-entropy` repositories are Apache-2.0.

> **Status: research software. Do not rely on it.** No cryptographer has reviewed the design or
> the code. Most features have only been built, not run on a device. See "Status" below.

## This repository

This is the Rust core. The app forks live in separate repositories and pin a revision of this one
(see `CONTRIBUTING.md`).

Two crates of the core are their own repositories since 2026-12-16, under Apache-2.0, and this
workspace uses them as path dependencies. **Check them out as sibling directories of this
repository** (`../vernam-otp` and `../camera-entropy`), or nothing here builds:

| Repository | What it is |
|---|---|
| `vernam-otp` (https://github.com/andrewschreiber/vernam-otp) | The pad engine: at-rest format, puncturable key tree, envelopes, controls, linked devices (SPEC §2). Was `crates/vernam-otp`. |
| `camera-entropy` (https://github.com/andrewschreiber/camera-entropy) | The camera TRNG: calibration, noise model, health tests, frame ledger, Toeplitz extractor (SPEC §4). Was `crates/vernam-entropy`. |

This repository:

| Path | What it is |
|---|---|
| `crates/vernam-transfer` | In-person pad transfer: QR or SPAKE2 pairing, TCP over a local link only (SPEC §5); a courier file in the core, not offered in app UI |
| `crates/vernam-ffi` | One native library for the Android and iOS forks, through UniFFI. The generated Kotlin and Swift bindings are committed under `bindings/`. |
| `crates/vernam-node` | The same core as a Node-API addon for the Desktop fork |
| `services/push-gateway` | A small push gateway so MollySocket can wake the iOS app through APNs (SPEC §6) |
| `deploy/` | Self-hosted and hosted push deployment |
| `docs/` | Specification, status, research, integration notes, audits |
| `scripts/` | `heavy.sh` (one heavy build at a time on a shared machine), `check-bindings.sh` |

The app forks:

- **Android:** a fork of Signal-Android (since 2026-12-09). The earlier Molly fork is frozen and
  not published.
- **iOS:** a fork of Signal-iOS, with push through MollySocket and `services/push-gateway`.
- **Desktop:** a fork of Signal-Desktop, over `vernam-node`. Desktop is a linked device: it gets
  its pad from the user's phone and never makes one.

## Build and test

Requirements: Rust stable (`rust-toolchain.toml` adds `rustfmt` and `clippy`). The workspace
minimum is Rust 1.85; `vernam-ffi` needs 1.89.
The `vernam-otp` and `camera-entropy` checkouts must sit beside this one (see above).

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
cargo deny check                 # licences, advisories, sources (deny.toml)
scripts/check-bindings.sh        # the committed Kotlin and Swift bindings match a fresh generation
```

CI runs the same checks (`.github/workflows/ci.yml`). On a shared or loaded machine, prefix heavy
commands with `scripts/heavy.sh`.

Mobile libraries (not part of CI):

- Android: `crates/vernam-ffi/scripts/build-android.sh` (Android NDK; see the script header).
- iOS: `crates/vernam-ffi/scripts/build-ios.sh` (Xcode; builds the xcframework and checks the
  Swift bindings).
- Desktop addon: see `crates/vernam-node/README.md`.

## What Vernam claims, and what it does not

The pad engine is a one-time pad: XOR with pad bytes that are used once, and a Poly1305 tag under
a one-time key from the pad. Its secrecy is only as good as the pad, so the claim rests on the
camera generator. The wording follows `docs/research/12-toeplitz-seed-architecture-review-2026-12-09.md`
§7 and §8.

- **ε-secure, not perfectly secret.** Each extracted block is within statistical distance
  ε = 2^-64 of uniform. A pad's distance is at most the sum over its blocks: about 2^-43 for
  1 GB. A one-time pad with such a key is ε-secure in the composable sense. It is **not** Shannon
  perfect secrecy, which needs an exactly uniform key. Vernam never claims "perfect secrecy".
- **A seed exception δ.** The extractor uses one fixed public seed. For a source that does not
  depend on that seed, the bound holds except with probability δ = 2^-64 per generator session
  (at most S·2^-64 over S sessions).
- **An assumed physical model.** The credit assumes independent photon shot noise as modelled,
  with read noise, black level and grid offsets given to the attacker. Measurements on two phones
  (an iPhone 13 mini and a moto g 2025) are consistent with the model, but they do not prove it.
  Pixel crosstalk and image lag are not measured.
- **An attacker who controls the light: not claimed today.** Against an adversary who controls
  the scene or illumination and knows the seed, the bound is open. Doc 13 found two gaps that keep
  it open (health-check selection, and the per-frame floor).
- **No claim if the camera or its firmware is compromised.** A fake sensor, image processor or
  driver that draws noise from a generator the attacker knows passes every statistical test.
- **Outside the pad:** pad transfer, storage on the phone and Signal itself are computational
  (standard, well-studied primitives). Metadata, a compromised or unlocked phone, and groups are
  out of scope. `SECURITY.md` has the threat model.

## Status

- **No cryptographer's review** of the crates, the specification or the carrier inside Signal.
- **Most features have not run on a device.** The forks build, and the camera generator has run
  on two phones (docs 07 to 11 and 14). Sending and opening a pad message, pad transfer between
  phones, push, linked-device copies and Desktop at run time have not been tested.
- **Open security items** are listed in `SECURITY.md`.
- Nothing is released. The only hosted service is the push gateway at https://push.vernam.chat, in
  dry-run mode: it contacts neither Apple nor Google (`deploy/cloudflare/README.md`).

## Documents

- `docs/SPEC-v0.md`: the specification, the contract between the core and the forks.
- `docs/STATUS.md`: what is implemented, the deviations from the SPEC, open gaps and test results.
- `docs/OVERVIEW.md`: the synthesis, decisions and next steps.
- `docs/carrier-decision.md`: how a pad message travels inside a Signal message.
- `docs/integration/`: how each fork wires in the core.
- `docs/research/`:
  - 01 Signal fork landscape; 02 OTP protocol design; 03 camera TRNG; 04 local pad transfer;
    05 legal, licensing and distribution; 06 Molly fork, MollySocket and APNs;
  - 07 to 11: NIST SP 800-90B, restart and false-alarm runs on the moto g and the iPhone 13 mini;
  - 12: Toeplitz seed architecture review (the claims and their limits);
  - 13: tiered credit with a rigorous Walsh envelope (prototype);
  - 14: defect fixes D1 to D5 on both phones;
  - 15: one push architecture for iOS and Android;
  - 16: launch decisions (recommendations);
  - 17: pad sharing audit;
  - 18: optical (screen-to-camera) pad transfer;
  - 19: optical codec and session, design and first results;
  - 20: cryptographer review packet.
- `docs/audits/`: the 2026-12-07 code audit and its verdicts.
- `SECURITY.md`: how to report a vulnerability, the threat model and the open security items.
- `CONTRIBUTING.md`: building, tests, the safe-Rust rule and how the forks pin the core.

Commit hashes in `docs/` and `SECURITY.md` refer to the core's history before publication
(2026-12-17) or to the app-fork repositories; pre-publication core hashes do not resolve in this
repository.
