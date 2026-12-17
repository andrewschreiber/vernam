# Vernam v0 status against SPEC-v0 (2026-12-07, phase 3, Desktop, gap 5 on the phones, audit fixes; 2026-12-10 re-pairing)

This file compares `docs/SPEC-v0.md` with the code in this workspace. It is a snapshot. Change
it when a crate or a fork changes. Nothing here has had a cryptographer's review.

Commit hashes in `docs/` and `SECURITY.md` refer to the core's history before publication
(2026-12-17) or to the app-fork repositories; pre-publication core hashes do not resolve in this
repository.

**Split, 2026-12-16: `vernam-otp` and `camera-entropy` are their own repositories.**
`crates/vernam-otp` and `crates/vernam-entropy` moved, with their history, to the repositories
`vernam-otp` and `camera-entropy` (renamed; crate `camera_entropy`), relicensed to Apache-2.0.
Both are Apache-2.0 and published (2026-12-17): crates.io 0.1.0 and public GitHub repositories,
tag `v0.1.0`. In this file, `crates/vernam-otp/...` and `crates/vernam-entropy/...`
paths before this note mean those repositories (`src/...`, `README.md`), and "vernam-entropy"
means `camera-entropy`.

- **Check out both as sibling directories of this repository** (`../vernam-otp`,
  `../camera-entropy`). `vernam-ffi` depends on them by path (`version = "0.1"`), so the
  workspace, `scripts/check-bindings.sh`, `crates/vernam-ffi/scripts/build-{android,ios}.sh` and
  the forks' sync scripts (Android `vernam/scripts/sync-ffi.sh`, iOS
  `Scripts/vernam/sync-ffi.sh`, both run the core's build scripts from the core checkout) fail
  without them. CI checks out both beside this repository, at their default branch.
- **Gap: no pin covers the siblings.** The Android fork's `vernam/FFI_REV` check compares only this
  repository's `crates/`, `Cargo.toml` and `Cargo.lock`; Cargo.lock records no revision for a
  path dependency, and CI takes the siblings' default branch. A change in a sibling can change
  `libvernam_ffi` with no change here. Until the forks pin the sibling revisions too (or the core
  depends on a published version), build only from sibling checkouts at a known commit.
- I read both sync scripts and ran `scripts/check-bindings.sh` (the bindings changed only in one
  doc comment, `vernam-entropy` to `camera-entropy`). `cargo check -p vernam-ffi --lib` passed
  for `aarch64-apple-ios` and `aarch64-linux-android`. I did not run the full Android NDK or iOS
  xcframework builds, or the forks' sync scripts, after the split.

## Build and test results

Run on the build Mac, 2026-12-06, at `1ec637d` (Cargo.lock not yet committed).

| Command | Result |
|---|---|
| `cargo test --workspace --release` | 44 passed, 0 failed, 1 ignored (`toeplitz_throughput`, a benchmark) |
| `cargo clippy --workspace --all-targets` | 0 warnings, 0 errors |

Per crate: `vernam-otp` 11; `vernam-entropy` 11 + 1 doctest (1 ignored); `vernam-transfer` 4
unit + 7 integration; `vernam-ffi` 4 integration; `apns-gateway` 2 unit + 4 integration.

Re-run on the build Mac, 2026-12-06, at `f1880ea` (streaming transfer, file carrier API, control
policy), through `scripts/heavy.sh`: `cargo test --workspace --release` 50 passed, 0 failed,
1 ignored (`vernam-otp` 15, `vernam-transfer` 5 + 8, `vernam-ffi` 4, `vernam-entropy` 11 + 1,
`apns-gateway` 2 + 4); `cargo clippy --workspace --all-targets` 0 warnings.
`crates/vernam-ffi/scripts/build-android.sh` exit 0 (31 s; arm64-v8a 1.50 MB, armeabi-v7a
1.14 MB, x86_64 1.58 MB) and `build-ios.sh` exit 0 (38 s; Swift typecheck passed). Neither fork
has picked up these bindings yet (Android `vernam/FFI_REV` still pins `b7ae00c`).

Re-run at `0259c47` (keep hook before consumption, gap 4), through `scripts/heavy.sh`:
`cargo test --workspace --release` 51 passed, 0 failed, 1 ignored (`vernam-otp` 16);
`cargo clippy --workspace --all-targets` 0 warnings; `build-ios.sh` and `build-android.sh` exit 0
(bindings `e042b32`).

Re-run on the build Mac, 2026-12-07, at `8e6d384` (SPLIT for linked devices, `vernam-node`), through
`scripts/heavy.sh`: `cargo test --workspace --release` 55 passed, 0 failed, 1 ignored
(`vernam-otp` 19, `vernam-ffi` 5); `cargo clippy --workspace --all-targets` 0 warnings;
`build-ios.sh` (Swift typecheck passed) and `build-android.sh` exit 0.
`crates/vernam-node/scripts/build.sh` exit 0 (darwin-arm64, 2.18 MB `.node`), and
`node test/roundtrip.mjs` (Node 24.19, no Electron) passes. Other Desktop platforms are not built.

Re-run on the build Mac, 2026-12-07, at `c1c0129` (stale `SPLIT` fix): `cargo test -p vernam-otp` 20
passed (new `stale_controls_after_reclaim_keep_the_split_table`, which fails on the old
`split.rs`), clippy clean. Only the final tree was tested, not each commit. The Desktop fork build
is in "Desktop" below.

Later builds on the build Mac, 2026-12-06 (each through `scripts/heavy.sh`):

| Build | Result |
|---|---|
| `docker build -f services/apns-gateway/Dockerfile -t vernam/apns-gateway:dev .` at `c4d424c` | Exit 0. `cargo build --release --locked` finished in 52 s with no warnings. Image `ff25d8c6e7de`, 163 MB, **linux/arm64** (the host's architecture). Not run, not pushed. A hosted x86 server needs `--platform linux/amd64` or a multi-arch build. |
| `vernam-ios`: the `docs/integration/ios.md` 13.5 `xcodebuild` (simulator, `CODE_SIGNING_ALLOWED=NO`, Xcode 26.2) after the review fixes | `** BUILD SUCCEEDED **` (reported by the iOS track). `Scripts/vernam/test-carrier.sh` and `check-push-contract.sh` pass. |
| `vernam-android`: `./gradlew --max-workers=2 :app:assembleProdStoreDebug` (JDK 21) after the review fixes | Passed, and the `:vernam` unit tests pass (reported by the Android track). |

Phase 3 builds on the build Mac, 2026-12-06 (each through `scripts/heavy.sh`, as reported by the tracks):

| Build | Result |
|---|---|
| `vernam-android` at `8c80a4f4ac` (FFI pin `e461ada`): the final Android build after the phase 3 review fixes | Passed (reported by the Android track). |
| `vernam` at `302b267`: new test `locked_vault_on_receive_keeps_the_envelope_openable` | Fails before the fix and passes after it (reported by the Android track). I did not re-run the full workspace test count for this file. |
| `vernam-ios` at `4ec9ee21a06` (bindings `e042b32`): the 13.5 `xcodebuild` simulator build after the phase 3 review fixes | `** BUILD SUCCEEDED **` (reported by the iOS track). |

Gap 5 (phone side of `SPLIT`) builds on the build Mac, 2026-12-07 (each through `scripts/heavy.sh`, as
reported by the tracks; logs not published, `split-*-build*.log`):

| Build | Result |
|---|---|
| `vernam-android` at `d251baf9af` (FFI pin `0401f5c`): `:vernam:checkVernamHooks :vernam:testDebugUnitTest :app:assembleProdStoreDebug` | `BUILD SUCCESSFUL in 1m`. heavy.sh needed `JAVA_HOME=/opt/homebrew/opt/openjdk@21` and `ANDROID_HOME` set by hand. |
| `vernam-ios` at `26c4c51f847` (bindings `46d88f0`, xcframework from `0401f5c`): the 13.5 `xcodebuild` simulator build | First run: `** BUILD FAILED **` (exit 65), an ambiguous `queue.sync` in the new `VernamInbox.afterOpeningDelivered` (PromiseKit adds `sync` overloads to `DispatchQueue`). After `queue.sync(execute:)`: `** BUILD SUCCEEDED **`. |

Audit fixes builds on the build Mac, 2026-12-07 (the Fable audit in `docs/audits/2026-12-07-*.json`; see
"Audit 2026-12-07" under "Missing"). Each through `scripts/heavy.sh`; logs not
published, `integ-*.log`:

| Build | Result |
|---|---|
| `vernam` at `4e67405`: `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings` | All test binaries pass (`vernam-otp` 21, 0 failed); clippy clean. |
| `vernam-desktop` at `f931c2366`: `sync-vernam-node.mjs --build` (addon at core `4e67405`), `tsc --noEmit`, `test:vernam` | Addon built in 39 s; `check:types` exit 0; `test:vernam` 13/13 pass. `pnpm` is a lazy nvm shell function that `heavy.sh` cannot see, so `tsc` and `node --import=tsx --test` ran directly. |
| `vernam-android` at `66735f9630` (FFI pin `4e67405`): `sync-ffi.sh --update`, then `:vernam:testDebugUnitTest :app:assembleProdStoreDebug` | `vernam_ffi.kt` regenerated byte for byte (the UniFFI surface did not change); `checkVernamHooks`, `checkVernamNative` pass; `BUILD SUCCESSFUL`. |
| `vernam-ios` at `67f49b84789`: `Scripts/vernam/sync-ffi.sh --build` (xcframework at `4e67405`), then the 13.5 `xcodebuild` simulator build | `VernamFfi.swift` unchanged; `** BUILD SUCCEEDED **`. |

Push builds on the build Mac, 2026-12-09 (research 15 steps 1-3), through `scripts/heavy.sh`, at
`6b54993`:

| Command | Result |
|---|---|
| `cargo fmt --all --check` | clean |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | clean |
| `cargo test --workspace --locked` | 112 passed, 0 failed, 2 ignored. New: `vernam-push` 3 consent + 11 machine + 6 vectors; `vernam-ffi` 2 push; `push-gateway` 7 unit + 5 FCM + 4 gateway. |
| `cargo deny check` | advisories, bans, licenses, sources ok (RUSTSEC-2026-0387 fixed by p256 0.14, `580989b`; its ignore removed) |
| `scripts/check-bindings.sh` | Kotlin and Swift bindings match (regenerated in `6b54993`) |

Only the final tree was tested, not each commit. Neither app has picked up the new bindings.

Nothing ran on a device, in a simulator or in an emulator. No fork registered with Signal.

Re-pairing with an existing pad on the build Mac, 2026-12-10 (research 17 §5 item 8, SPEC 5.14),
through `scripts/heavy.sh`, `-j 4`, at `9f2e8f1` (commits `03b2b7d`..`9f2e8f1`):

| Command | Result |
|---|---|
| `cargo fmt --all -- --check` | clean |
| `cargo clippy -j 4 --workspace --all-targets --locked -- -D warnings` | clean |
| `cargo test -j 4 --workspace --locked` | 163 passed, 0 failed, 4 ignored. New: `vernam-otp` 3 (`repair_*`: both sides get the same bytes, burned durably, `Replay` on reuse and after a reopen; reference checks; linked device); `vernam-transfer` 1 unit (tag) + 6 integration (`tests/repair.rs`: QR and code top-up, first meeting unchanged, wrong bytes, missing on either side, tag without the MAC key, resolver refusal); `vernam-optical` 7 (`tests/repair.rs`); `vernam-ffi` 5 (`tests/repair.rs`: TCP top-ups and a refused one burn 64 keystream bytes on both sides, missing or wrong existing pad, linked device, optical) |
| `cargo deny check` | advisories, bans, licenses, sources ok |
| `scripts/check-bindings.sh` | Kotlin and Swift bindings match (regenerated in `6eab600`) |

Only the final tree was tested, not each commit. No app has picked up these bindings. Nothing ran
on a device.

Re-pairing fix W19 (research 20) on the build Mac, 2026-12-10: a forged reference no longer moves
the receiver's epoch, highest offset or counter (before the fix, the victim's next `ACK` made the
honest peer burn its sending half; `forged_repair_reference_cannot_burn_the_peer` failed, then
passed). `confirm_repair_bytes` raises them after the transfer succeeds; `send_with` takes the
`RepairKey` by value. `cargo test -j 4 --workspace --locked` 165 passed, 0 failed, 4 ignored (163
before, + `forged_repair_reference_cannot_burn_the_peer`, `confirmed_repair_reference_raises_the_lane`);
clippy `-D warnings` clean; fmt clean; `scripts/check-bindings.sh` match (the UniFFI surface did
not change). The FFI confirm calls have no test of their own.

Optical transfer on the build Mac, 2026-12-09 (research 19, SPEC 5.13), through
`scripts/heavy.sh`, `-j 4`, at `f58eb73` (commits `70916c0`, `39e85c6`, `f58eb73`):

| Command | Result |
|---|---|
| `cargo fmt --all -- --check` | clean |
| `cargo clippy -j 4 --workspace --all-targets --locked -- -D warnings` | clean |
| `cargo test -j 4 --workspace --locked` | 141 passed, 0 failed, 4 ignored. New: `vernam-optical` 7 unit + 5 codec (1 ignored: the grid) + 7 session + 1 end to end (53 s); `vernam-ffi` 3 optical (1 ignored: the 16 MiB pad) |
| `cargo deny check` | advisories, bans, licenses, sources ok |
| `scripts/check-bindings.sh` | Kotlin and Swift bindings match (regenerated in `f58eb73`) |

Impairment grid (simulated camera, 6 frames per cell): every single impairment up to blur σ 1.6,
tilt 40°, noise 16 and JPEG q50 decodes 6/6; blur 2.0, moiré at 700 px and the "harsh" row fail;
0 wrong frames anywhere. Decode 28-36 ms per frame on one M1 Max core (release). No phone ran it.

Pad sharing builds on the build Mac, 2026-12-09 (research 17: local links only, wire version 2),
through `scripts/heavy.sh`, at `24ace90` (commits `9cdc6fd`, `1bd36d8`, `e195a6c`, `24ace90`):

| Command | Result |
|---|---|
| `cargo fmt --all --check` | clean |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | clean |
| `cargo test --workspace --locked` | 118 passed, 0 failed, 2 ignored. New: `vernam-transfer` 2 address-class unit + 1 non-local-hint unit + 2 integration (`connect_refuses_non_local_hints`, `metadata_and_length_are_not_in_clear`); `vernam-ffi` 1 (`internet_addresses_are_refused`); more cases in the courier tampering and replay tests. |
| `cargo deny check` | advisories, bans, licenses, sources ok |
| `scripts/check-bindings.sh` | Kotlin and Swift bindings match (regenerated in `1bd36d8`) |

Only the final tree was tested, not each commit. No app has picked up these bindings, and the
wire format changed (`vernam-xfer:2:`), so an app on the old core cannot talk to one on the new.
Nothing ran on a device; no cable transfer has been tried.

## Implemented

Each item matches the spec, or matches it except for a deviation listed below.

- **2.1 Roles and regions.** Role from the two 33-byte ACI keys
  (`crates/vernam-otp/src/layout.rs:47-53`). Layout 10/10/38/38/0.5/0.5/rest, rounded down to a
  chunk (`layout.rs:104-121`). Region ids 1-7. `RES` in 1 MiB slabs (`layout.rs:14`).
- **2.2 `VPAD1` at rest.** 256-byte header, magic `VERNPAD1`, chunk 65536, grade, region table,
  `hdr_mac` (`crates/vernam-otp/src/header.rs:1-27`). Per-chunk ChaCha20-Poly1305 under GGM
  leaf keys. A separate encrypted state file (`crates/vernam-otp/src/state.rs`).
- **2.3 Puncturable key tree.** GGM with HKDF-SHA256 `vernam-ggm-L` / `vernam-ggm-R`
  (`crates/vernam-otp/src/ggm.rs:28`). Frontier only in the state file. A fresh wrap key per
  state write from `KeyVault`; the old key is destroyed after fsync + rename
  (`crates/vernam-otp/src/pad.rs:899`, `persist`). Since `c2d8338` (audit A3) an old key whose
  destroy failed is kept in memory (`stale_wrap`) and destroyed before the next state write, which
  fails untouched if it cannot. Since `0d4fb55` (A4) `Pad::destroy` destroys the wrap keys first
  (stale, prev, next, then the sealing key) and deletes the files last.
- **2.4 / 2.5 `VENV1` and buckets.** `pad_tag` = SHA-256(`"vernam-pad-id"` || `pad_id`)[..8]
  (`crates/vernam-otp/src/envelope.rs:66-68`). 31-byte header, 33 for bulk (`envelope.rs:48-49`).
  Text 256/1024/4096/16384, control 0x40, bulk 0x80 with `u16 k` (`envelope.rs:9-12`).
- **2.6 Encrypt.** `len u32`, bit 31 reserved (it was the DEFLATE flag until 2026-12-16; text is
  no longer compressed, so the bucket follows the plaintext length). Durable
  reservation before any pad byte is read. Poly1305 one-time MAC. `PadExhausted`
  (`crates/vernam-otp/src/error.rs:19`).
- **2.7 Decrypt.** All five reject rules with no state change. Constant-time tag check. Burn
  after 16 failures (`pad.rs:28`), reported as `AuthFailed { burned: true }` (`error.rs:34`).
- **2.8 Control messages.** `ACK`, `GIFT`, `EPOCH`, `LOW`, `RETIRE`
  (`crates/vernam-otp/src/control.rs`). Rollback detection by the vault counter and by a peer
  `ACK`, then an epoch skip (`pad.rs:814`). Since `89f7994`, `4e67405` (audit A2): a rollback
  that may have lost a hand-off, or one found only from a peer `ACK`, burns sending instead
  (see "Deviations").
- **2.9 Attachments.** Whole file in one `B_*` envelope (`pad.rs:368`). Signal-only above
  16 MiB (`pad.rs:30`, `pad.rs:375-381`). The attachment key is never wrapped alone.
- **4 Entropy.** Bayer frames, clean-plane and pixel-mask calibration, disjoint-pair
  differences quantized to the gain step, live shot-noise model with safety 0.5, RCT/APT,
  photon transfer ±25 %, Fano, comb (per frame pair), frame duplicate. Toeplitz with
  `m = ⌊k − 2·log2(1/ε) − log2(1/δ) + 2⌋` (`k − 190` at ε = 2^-64, `k − 318` at 2^-128),
  δ = 2^-64 over one fixed public seed "v1" (SHA-256 counter mode, since 2026-12-08; was a
  fresh OS seed per block with `m = k − 2·log2(1/ε)`). Per-block `(k, m, ε, δ, seed)` claim.
  Grade 0 only with no hard failure, and with three counted exceptions whose counts must stay
  consistent with their bounds (Chernoff at 2^-40, `health::AlarmTally`): SP 800-90B alarms
  (2026-12-07), soft noise-model failures (`PtcSlope`/`Fano` short of gross) and soft
  frame-reuse failures (2026-12-08). CSPRNG mix gives grade 1 (`vernam-ffi`,
  `takePadSource(len, true)`).
- **5 Transfer.** QR `vernam-xfer:1:` + base64url(secret || x25519 || hints). SPAKE2 with a
  10-digit code. HKDF-SHA256 with salt `vernam-xfer-1` (`crates/vernam-transfer/src/keys.rs:69`).
  1 MiB chunks, XChaCha20-Poly1305 (`keys.rs:43`). FINAL carries SHA-256(pad). Verify code as
  4 words / 12 digits (`crates/vernam-transfer/src/verify.rs:17-61`). TCP and the `*.vpadx`
  courier file.
- **6 Push.** `POST /v1/register`, `POST /push/<id>` (201/404/410, ≤ 4 KiB),
  `DELETE /v1/register/<id>` with `delete_token` (`services/push-gateway/src/lib.rs`; renamed
  from `apns-gateway` on 2026-12-09, `fc6b46d`). APNs HTTP/2 with ES256 JWT, `alert`, priority
  10, the exact payload (`services/push-gateway/src/apns.rs`). FCM HTTP v1 with an OAuth2
  service-account JWT (`services/push-gateway/src/fcm.rs`, `892cddd`). `GET /source` for
  AGPL-3.0 section 13. SQLite store with no IPs or bodies logged
  (`services/push-gateway/src/store.rs`). Self-hosting: `deploy/self-host/` (compose, Caddy).
  The hosted push-gateway: `deploy/cloudflare/` (no hosted MollySocket since 2026-12-11; item 18).
  `MOLLY_ALLOWED_ENDPOINTS` is required
  by the compose file (`deploy/self-host/docker-compose.yml:43`).
- **Push client contract** (`crates/vernam-push`, `4dabcb1`; research 15 step 1). Every gateway and
  MollySocket request and parse, the `mollysocket://link` QR, the URL rules, the push state
  machine and the retired hosted-push consent text (embedded from `deploy/hosted/CONSENT.md`; no
  app shows it since 2026-12-11). No I/O. Exposed as
  `PushMachine` and free functions in `vernam-ffi` (`6b54993`). Golden vectors from the iOS
  and Kotlin code. Neither app uses it yet.
- **FFI.** One UniFFI 0.31 library for Kotlin and Swift over the three crates
  (`crates/vernam-ffi`). Android `.so` (3 ABIs) and the iOS xcframework build.
- **5 Streaming transfer (core, 2026-12-06).** `vernam-transfer` `receive_streaming` /
  `courier::read_streaming` call a header callback after the first chunk authenticated; the FFI
  streams every receive into a `vernam_otp::PadWriter` (one chunk sealed at a time), so the
  receiver holds about two chunks, not the pad. `maxPadLen` default 8 GiB. `TransferObserver`
  (`receiveQrObserved`, `receiveCodeObserved`, `readCourierObserved`) shows size, id and grade
  before any byte is stored.
- **2.9 file carrier API (core only).** `VernamPad.encryptFile` / `decryptFile` (path to path,
  64 KiB units, 16 MiB cap, `.part` output) and `carrierAttachment()`. Both forks call them
  since phase 3 (gap 1, closed). `decryptKept` / `decryptFileKept` (`0259c47`) call a keeper
  before the range is consumed. Since `302b267` a receive restores its state when the state write
  fails before the disk (for example a locked vault), so the retry is not a `Replay`.
- **2.8 control policy API (core only).** `VernamPad.lowStatus()`, `controlsPending()`,
  `takeDueControls()`; `LOW` when under 10 % or under 1000 text messages, re-sent only after the
  pool halves or grows (`crates/vernam-otp/README.md`, Spec note 28). Both forks call them since
  phase 3 (gap 6, closed).
- **3 Carrier (decided from source).** `docs/carrier-decision.md`: text and control envelopes
  ride inline in `DataMessage` field 22094 with the stub body; bulk `B_*` uses an
  `application/vnd.vernam.otp` attachment. Decided from the official clients' source, not from a
  device test. Amended `e461ada`: the `B_*` carrier pointer carries `uploadTimestamp`, because
  Signal clients set it on the pointers they upload and a pointer without it would stand out.
- **5.13 Optical transfer (core and FFI, 2026-12-09; research 19).** `crates/vernam-optical`:
  a clean-room screen-to-camera code (120 x 120 tile data frames, 8 530 pad bytes each, own
  Reed-Solomon), a decoder for RGB(A), BGRA and YUV 4:2:0 camera frames, and the two-way session
  (`PAIR`, `HELLO`, sealed `META`/`DATA`/`ACK`/`END`/`DONE`, XChaCha20-Poly1305 under
  HKDF(S, X25519)). FFI `OpticalSender` / `OpticalReceiver` end in a `PendingPad` with the 5.8
  verify code. Simulator only: no phone ran it, and neither app has a UI for it (gap 13).
- **5.14 Re-pairing with an existing pad (core and FFI, 2026-12-10; research 17 §5 item 8).**
  `vernam-otp` `Pad::reserve_repair_bytes` / `accept_repair_bytes` (one control block of the
  sender's own control lane: 32 keystream bytes for the HKDF, a MAC key slot for the tag; durable
  before any byte is read, burned on both sides whatever the result; `Replay` on reuse).
  `vernam-transfer` `send_with` / `receive_streaming_with` and `vernam-optical`
  `Sender::with_repair` / `Receiver::with_repair` add `lp(pad_ikm)` to the HKDF input and a
  one-time Poly1305 tag over `SHA-256(new pad) || binding`, checked on both sides. FFI:
  `PadSetup.existingPad` and `sendDevice*(.., existingPad)`, error `TransferError.ExistingPad`.
  Loopback and message-level tests only (gap 14).

## Implemented in the forks (branch `vernam`)

All three forks build. Every item below is **[B]**: it compiles and its contract checks pass. None
of it ran on a device or in Electron, so the run-time behaviour is not verified.

### Android (`vernam-android`, Molly v8.37.3-2, 19 commits `dd7a0edb62`..`41b873c8c6`)

Vernam code is in the `:vernam` module and `app/src/main/java/chat/vernam/` (changed 2026-12-10: prefix im.vernam -> chat.vernam). Upstream files get
`// VERNAM:` hooks, and `checkVernamHooks` (on `preBuild`) fails when a hook line is gone. Docs:
`vernam/README.md`, `docs/integration/android.md`.

- **Separate app.** Package and name Vernam, placeholder icon, a string overlay for "Molly"
  (`vernam/scripts/rebrand-strings.py`), Molly's updater off (`2378db657c`, `0ce05f4c46`).
- **FFI.** `:vernam` with the Kotlin bindings and JNA (checksum in Gradle verification).
  `vernam/FFI_REV` pinned core `b7ae00c` (now `e461ada`, see Phase 3); the build fails on a stale
  `.so` (`dd7a0edb62`, `2b4d75a6be`).
- **2.3 KeyVault.** `KeystoreKeyVault`: AES-256-GCM Keystore keys (StrongBox when present,
  `setUnlockedDeviceRequired`). The public SDK has no rollback-resistance request (`25dd7e53a9`).
- **2.3 Backups.** `no_backup/vernam` plus backup and transfer exclusion rules (`da32cea018`).
  Signal exports (v1 local backup, v2 backup, link-and-sync archive) carry the stub, not the pad
  text (`af2021bd81`).
- **3 Carrier.** Send (`prepare` + `seal`, fail closed, one encryption reused by retries) and
  receive (stub replaced before insert, visible failure bodies, locked-phone queue opened on
  unlock), the pad-to-chat binding and a separate SQLCipher label database (`b65cf12a4d`,
  `d42aae78a0`). Review fixes (`be1316a603`, `b0b7f1c39d`): a reprocessed envelope keeps its
  text, controls stay invisible while locked, notifications show the stub, a late retire fails
  the queued send, pad quotes are stripped, and the composer fetches no link preview.
- **6 Push.** Own MollySocket only; FCM is opt-in, so `fetchesMessages = true` by default. The
  hosted option and its `CONSENT.md` screen were removed on 2026-12-11: Vernam runs no hosted
  MollySocket (Andrew; item 18).
- **UI (2.7, 2.9, 4, 5).** Pad screen per chat (status, budget per direction, create, send,
  receive, verify-code compare, retire), QR scanner, LocalOnlyHotspot hint, courier file, RAW
  camera entropy screen with calibration and the live report, lock badge, per-file choice
  (`37bad24467`, `3c6275731a`, `f0a1ad0f10`). Grade 2 is never called a one-time pad.

Phase 3 (16 commits `bf9d0eacc5`..`8c80a4f4ac`, FFI pin `e461ada` since `ecf455146d`):

- **2.9 Pad-protected files** (`8627b03ce2`, gap 1). One `B_*` envelope per file as one
  `application/vnd.vernam.otp` attachment with the stub body. Send seals with `encryptFile`
  before any send. Receive opens with `decryptFile` into Signal's attachment store; a failure keeps
  the carrier and shows the reason. Pad files never go to shared storage, backups or
  notifications. `CARRIER_LIMIT` is 16,842,801 bytes, the largest carrier a sender can make
  (`8c80a4f4ac`, with a regression test).
- **5 Streaming receive** (`96e6db5956`). `*Observed` receive calls. The header callback refuses a
  pad that does not fit (pad + 256 MiB). `PadDirs` no longer shreds a directory that a running
  transfer in this process writes (`26cba11d23`).
- **Pad text out of Signal's table** (`647610ffb2`, `952b237915`, gap 2). Signal's row holds the
  stub. The text is in `VernamMessageDatabase` v4 (`text_sealed`, AES-256-GCM under a KeyVault
  key, bound to the row id). Deletes and remote deletes remove it; a 15-minute sweep cleans up.
- **Keep before consume** (`66ac05c09a`, `1a580b4f18`, gap 4). Text: `decryptKept` with one
  transaction for the OK row and the sealed text. Files: `decryptFileKept` with an idempotent
  keeper. Storage errors retry instead of fail. A tmp sweep runs at launch.
- **2.8 Automatic controls** (`647610ffb2`, `b17d6432ae`, gap 6). A launch `ACK` per pad on
  foreground (first after 1 h, then every 6 h), and due controls (`EPOCH`, `GIFT`, `LOW`) after
  each pad send and open, through `takeDueControls()`. One lock per peer for control send and
  flush (`00cb6b406c`).
- **Rebrand leftovers** (`4e7a1fb504`, `e334040eea`, gap 10). The overlay covers library modules,
  inflected "Molly" forms and "Signal" as the app name. Pad UI strings are in
  `vernam/src/main/res/values/vernam_strings.xml`, English only, ready for translation.

Gap 5, phone side of `SPLIT` (7 commits `45495a5c02`..`d251baf9af`, FFI pin `0401f5c` since
`dad88aba3e`; the bindings are core `46d88f0`, the `.so` files are rebuilt at `0401f5c`, after
`c1c0129`):

- **Launcher icon** (`45495a5c02`) from `design/icon.svg`, replacing the placeholder.
- **SPLIT, phone side** (`a695c360b8`). Every receive opens with `decryptFromKept` /
  `decryptFileFromKept` and the origin; sent transcripts route through `envelopeSender`
  (`VernamInbox.openSent` hook). `Split`/`Revoke`/`Release`/`SubEpoch` apply with no chat row;
  `RELEASE`-driven `REVOKE`s go out from `afterTraffic`. Controls go to the peer and to own devices
  (`VernamControlSender`), `RETIRE` included. Launch `ACK`s use `encryptAcks()`. The pad screen
  assigns a share (`addDevice`, 1-90 %, default 20 %), flushes the `SPLIT`s, and sends the copy by
  QR, code or courier, with the code compare; a failed export is revoked (`reclaim = 0`).
  Unlinking a Signal device offers to revoke its shares (`VernamUnlinkPromptActivity`).
  `VernamLinkedShares` joins pad device numbers to Signal device ids. This commit holds the work an
  earlier workflow step left uncommitted; it was committed as found, as one large commit.
- **Review fixes** (`003bd62a3e`, `88038439b3`, `8ca7cebb54`, `d251baf9af`). "They differ" on the
  copy compare now revokes the share and retires the pad (`RETIRE` to the peer), under
  `NonCancellable`, and says why; Back no longer counts as a match. The revoke of a failed export
  survives a closed screen. A refused or pad-less control envelope makes no chat row. A share entry
  is `<id>;<createdMillis>`, so a reused Signal device id never inherits an old share; entries for
  devices Signal no longer lists are pruned.

Audit fixes, 2026-12-07 (`1c88c3d0c1`, `2924d2fa5a`, FFI pin `4e67405` since `66735f9630`):

- **No pad file in the remote media archive** (`1c88c3d0c1`, audit P1).
  `VernamExport.archiveExclusion` (in `AttachmentTable.buildAttachmentsThatCanArchiveQuery` and
  `createRemoteKeyForAttachmentsThatNeedArchiveUpload`) excludes every attachment of a
  pad-protected message, by (peer, sent timestamp), and every carrier by content type. A failed
  pad lookup throws. `UploadAttachmentToArchiveJob`, `CopyAttachmentToArchiveJob` and
  `ArchiveThumbnailUploadJob` refuse `VernamExport.blocksArchive(attachmentId)`, which covers the
  direct enqueues. Pad files again go to no backup, local or remote.
- **No media pre-upload in a pad chat** (`2924d2fa5a`, audit P6).
  `MessageSender.preUploadPushAttachment` returns null when the one recipient has a bound pad or
  the lookup fails, so a file reaches the CDN only after the per-file choice. A pre-upload made
  before the pad was bound is cancelled and deleted after its carrier is sent.
- 6 new `// VERNAM:` hooks, all in the `checkVernamHooks` list: `AttachmentTable.kt` (2),
  `UploadAttachmentToArchiveJob.kt`, `CopyAttachmentToArchiveJob.kt`,
  `ArchiveThumbnailUploadJob.kt`, `MessageSender.java`.

Audit follow-ups, 2026-12-07 second pass (`63a3e71d22`, `b559c64919`, `10a1dbc132`):

- **P1 residual: no pad file thumbnail in a quoting message** (`63a3e71d22`).
  `VernamOutgoing.stubPadQuote` drops the quote attachment whenever the quoted message is
  pad-protected, with or without quote text (an uncaptioned image has none). It is also a hook in
  `MessageSender.sendPushWithPreUploadedMedia`.
- **P6: media whose chat is picked after the media** (`b559c64919`, `VernamMediaRoute`). One
  destination that is a pad chat: the media open in that chat as a draft, and the chat's own
  media-send screen (no pre-upload, then the per-file choice) runs. Camera or gallery first does
  this at its send. It still pre-uploads with no recipient while the user picks media
  (`blocksPreUpload` passes a null recipient): an upload that finished before the send leaves a
  Signal-encrypted copy on the CDN (size and timing visible) whose key is never sent; the route
  cancels the unfinished jobs and deletes the rows at send. A forward of one media message does it
  from the picker; the share sheet already opened the chat. A pad chat among other destinations, or several forwarded
  messages to a pad chat: refused in the picker ("Pad chat selected"), nothing uploaded or sent.
  `MultiShareSender.sendSync` refuses media to a pad chat as a last check. A failed pad lookup
  counts as a pad chat.
- **Rollback prompt** (`10a1dbc132`, `6417a85fff`, SPEC 2.8 burn, audit A2 app side). A copy is
  "stopped" when the core reported a rollback (`rollbackDetected`) and every region it sends from
  (control included) and its reserve slab bytes are spent (`PadBudgets.stoppedSending`, one unit
  test), as on iOS and Desktop. A linked device with no live own entry (unlinked or released) is
  never stopped. The core reports `rollbackDetected` only while the pad is open, so the answer is
  stored per pad directory (`no_backup/vernam/stopped.properties`); a new pad gets a new directory.
  It is checked on pad open, on a control with `rollbackDetected` and on a `PadExhausted` send. The pad screen
  shows "Pad stopped sending" with the body text, hides Retire (a `RETIRE` needs the dead control
  lane) and shows the make or receive a new pad section; the pad is not retired, so receiving goes
  on. The chat settings row says "Pad stopped sending". A text send in that chat shows the same
  title and body with "Pad settings" and keeps the text; a send that gets past it fails with the
  stored reason "Pad stopped sending" (a `PadExhausted` on a copy that is not stopped keeps its own
  reason).
  A pad-protected file says "the pad stopped sending on this device".
- 6 more `// VERNAM:` hooks, all in `checkVernamHooks`: `MessageSender.java`,
  `MultiselectForwardFragment.kt`, `MediaSelectionRepository.kt`, `MultiShareSender.java`,
  `ConversationFragment.kt`. (5 files; `MessageSender.java` now has 2.)
- Review fixes (`6417a85fff`, `01b63e04d7`, `8e4acb0c96`):
  - **P1 residual, receive side** (`01b63e04d7`). `DataMessageProcessor.getValidatedQuote` built a
    received quote from the local quoted row, whose body and files are the opened plaintext. A
    Signal-only reply to an uncaptioned pad-protected image got a plaintext thumbnail that the
    archive exclusions did not cover. `VernamInbox.stubPadQuote` (a new hook, used by the peer's
    messages and by sent transcripts) drops the thumbnail and stubs the text when the quoted
    message is pad-protected; a failed lookup counts as pad-protected.
  - **P6, view-once and scheduled** (`8e4acb0c96`). The chat draft cannot carry either flag, so
    a view-once or scheduled send to a pad chat from the media flow is refused with the reason
    (in the picker for view-once, at the send for both); before, it became a plain, immediate
    draft.
  - **Rollback prompt** (`6417a85fff`): see above. Before, a pad used to the end or an unlinked
    linked device showed "Pad stopped sending" and claimed a restore.
- Run on a device: the debug APK installed on the moto g test phone and opened to the passphrase screen with no crash. No chat, pad or media flow ran:
  the phone has no Signal account (item 20).
- **First camera TRNG run on real hardware (2026-12-07, moto g 2025, Android 16).** Debug builds
  export `RawCaptureActivity` (`0a28281b70`, debug manifest only) so `adb shell am start` reaches
  it with no account. The probe found RAW + MANUAL_SENSOR on all 3 cameras (camera 0 back
  4080x3060 GBRG ISO 100-6400 analog; camera 1 front 2320x1740 GBRG ISO 100-800 analog; camera 2
  back 1600x1200 BGGR, LIMITED). Face-down mode on camera 1 ran with the phone lying face **up**
  (gravity z +9.79, 78 lux), so the scene was the room, not lit paper. Calibration still passed:
  1024x1024 crop, ISO 100, 20.0 ms, gain step 1.000 DN, read noise 3.84 e-, PTC slope 0.147,
  signal 1-185 DN, 53762 pixels masked, bound 4.19 bits per sample. Two collections: 16 MiB in
  about 25 s; per block at least 5941 (run 2: 5910) bits of min-entropy in, 5812 (5781) bits out
  at ε = 2^-64; health failures 9 at 301 frames and 14 at 385 frames (REPETITION_COUNT at the
  cutoff 6-8, BIN_FANO factor 0.53-0.57, one PTC_SLOPE 0.184 against 0.147). Both sessions were
  refused grade 0 and offered only the grade 1 mix: fail closed held. No crash, no native load
  error. A run face down on white paper has not been done (it needs Andrew at the phone).
  - **Follow-up, same day (`fc06ad3`, `01ac7df`): the REPETITION_COUNT failures are the
    cutoffs' design false alarms, and the grade rule is fixed.** The RCT/APT cutoffs alarm about
    once per 2^20 samples on an ideal source. These sessions tested about 134 M and 169 M
    samples (32680 and 41298 blocks of 4096), so an ideal source could have up to about 128 and
    161 alarms (an upper bound; the runs had at most 9 and 14 failures of any kind), and "any failure costs grade 0" could never be met. A synthetic ideal run
    showed it too: 1 RCT alarm (run 6 = cutoff) in 18 M samples. Now an alarm still drops its
    block, and grade 0 goes only when the alarm count is inconsistent with the design rate
    (SPEC §4). The per-bin Fano test standardized by the measured variance and failed at
    4.0 sd on its low side (ratio < 0.570 at n = 128); the moto g factors 0.53-0.57 sit on that
    edge. A fitted slope scatters about 6.5 % per block, so the 25 % tolerance was about
    3.4 sd; the one PTC_SLOPE (0.184 / 0.147 = 1.25) is consistent with that. Both thresholds
    now have a negligible per-test false-alarm rate (SPEC §4). I did not re-run the phone, so
    I did not verify how many failures these runs would now show, or whether the scene was
    the cause of any of them.
  - Calibration now refuses levels whose mean signal spans less than 2× (`LevelsTooClose`).
    The face-up run should be refused when the screen levels did not change the scene's light.
    I did not verify that with that run's frames.
  - Review fix: a 90B refusal is now sticky for the session (`AlarmTally.refused`). Before, a
    long clean run after a burst of alarms raised `lambda` until grade 0 came back.
  - **App follow-ups:** iOS gated "Keep as grade 0" on `report.grade == 0 &&
    report.failures == 0` (`VernamEntropyViewController.swift:278`); it now gates on `grade`
    only (vernam-ios, not built). Android gates on `grade` already;
    its `vernam_cam_not_grade0` text ("a health check failed") is still true. Both apps should
    check gravity before a face-down calibration (screen facing down: z about −9.8), and show
    the calibration error's reason text. No FFI or napi API changed; the bindings need a rebuild
    only for the doc comments.
  - **Later runs, 2026-12-07 (vernam-android `2a84639cb8`..): FACE_DOWN is the working mode.** Phone
    screen down, camera 1, ISO 100, 20 ms: three runs at grade 0 (bound 2.31-3.32 bits per sample,
    0-2 REPETITION_COUNT alarms). The new TORCH_DOWN mode (back camera, own torch) and LIT_SCENE in
    a dark room were refused with NoCleanPlane (neighbour correlation about 0.10 and 0.07). Open:
    - The torch exposure fit swings between values in a scene with a clipped highlight and dim
      areas (10 → 1 → 8 → 2 ms); it should stop with a clear reason.
    - The core refuses exposure-varied calibration (`calibration.rs` `same_settings`,
      `Inconsistent("exposure")`), which an on/off torch needs: the moto g back torch has no
      strength levels (`torchStrengthMaxLevel` 1).
  - **First iPhone run, 2026-12-08 (vernam-ios `bc482b45ae2`, `Vernam/EntropyHarness`).** A test-only
    app compiles the fork's real `VernamRawCamera.swift` and `VernamEntropy.swift` without Signal.
    iPhone 13 mini, iOS 18.6, front camera (Bayer RAW `bggr`, 14-bit, black 2112), face down, ISO
    400, 1/30 s, 1536 crop, red plane only: calibration OK (bound 4.69 bits per sample, read noise
    1.84 e-); 16.08 MiB in 29.1 s (33 MiB/min, 12 frames/s); 0 drops, 0 failures, 0 of 50.2 allowed
    90B alarms; grade 0. One run, one phone; no NIST 90B on iPhone frames yet. Drops by cause
    (`Drops`, core `6d3d479`): on the moto g, 317 of 319 dropped blocks were rollbacks after 2 alarms.
  - **Health-check fixes after the iPhone review, 2026-12-08.**
    - `PtcSlope` fit weights now come from the model's predicted variance, not the bins' measured
      variance (SPEC §4). The new test `ptc_slope_z_scores_have_unit_spread` fails on the old
      weights (z mean −0.39, sd 1.15). The event now carries its evidence (bins, se, tolerance,
      pooled Fano, anchored slope); `Fano` and `BinFano` carry their bins. I did not re-run the
      phone.
    - The comb step is now measured from pair differences (periodogram), per frame pair. The
      iPhone 13 mini red plane gives 14.24 (fixture from one real pair), where the old estimator
      gave 1; Gaussian noise of sd 0.7-120 DN gives 1. On that phone the credit does not change
      (`h_bound` 4.940 at 1328 DN and `h` 4.038 at 382 DN with step 1 or 14.27; a proxy block
      credit on pair 10 is 6713 bits either way). **Stored calibrations (`VCAL1`) are refused on
      load as `StaleCalibration` (format 2 since the review, 2026-12-08): recalibrate.** I did not verify the moto g (no frames
      here); its differences span about 21 codes, inside the range where the tests give 1.
    - Comb fix after review (2026-12-08): the first periodogram took the real part
      `mean cos(2π d/P)` of `|d|`, so a common offset in `d` (a brightness change of 4, 8 or
      15 DN between the frames) read as a comb on a step-1 sensor and failed every pair. It now
      takes `|mean exp(2πi d/P)|` of the signed differences. Step-1 noise of sd 2-5 DN with
      offsets 4, 8 and 15 gives 1; a 14.27 grid with those offsets gives 14.27; the real-pair
      fixture (now signed) gives 14.242 with or without a shift. `Generator::new` refuses a calibration
      with fewer than 10,527 unmasked clean-plane pixels (`TooFewPixels`: 10,000 differences
      after up to 5 % clipped); a pair with too few differences anyway fails `Comb` hard. (The
      first version credited 8 untested pairs in a row, then failed one, forever; re-check,
      2026-12-08.) iPhone 1536 crop, red plane: 589,824 pixels, 56x the threshold; moto g 1024
      crop, one plane at least: 262,144, 25x. The synthetic
      test sensors grew from 192 x 128 to 256 x 192 so a pair stays testable.
    - Two tiers (SPEC §4): `PtcSlope`, pooled `Fano` and `DuplicateFrame::Correlated` are hard
      only when gross (slope or Fano outside [0.5, 2] × calibrated with model chance below
      2^-40; reuse |r| ≥ 0.35). Short of that they drop the block or pair and are counted
      (`model_alarms`, `reuse_alarms` and their `_expected` bounds in `Report` and the FFI
      `EntropyReport`), with the 90B Chernoff rule. Bounds on real iPhone block layouts: 5.4e-8
      per block (6.2e-8 before the kurtosis term was dropped as fail-closed, 2026-12-08), 5.9e-7
      per pair. Both iPhone `PtcSlope` failures (0.623, 1.398) would now be
      soft. FFI bindings regenerated; the Android and iOS forks need their FFI pin bumped.
      I did not re-run the phone.
    - The Toeplitz seed is now one fixed public string (SHA-256 counter mode over
      "Vernam Toeplitz seed v1"), not the OS CSPRNG. `m = k − 190` (was `k − 128`): ε = 2^-64
      except for a δ = 2^-64 share of seeds, by Markov's inequality on the second moment; about
      1.2 to 1.5 % less output on the iPhone. `SeedSource`, `OsSeed`, `SeedError` and
      `FeedError::Seed` are gone; `Generator::new` takes two arguments. **Open, for outside
      review:** a source shaped with knowledge of the seed is not covered (SPEC §4,
      "Adaptive sources").
    - δ scope (review, 2026-12-08): δ = 2^-64 covers one session's blocks as one source;
      across S sessions the seed is bad for some session with chance at most S·2^-64 (SPEC §4).
      `BlockClaim` and `Report` (core and FFI) now carry `delta_log2` (64) and `seed_id` ("v1").
    - Intercept guard (review, 2026-12-08): `calibrate` can fit a photon-transfer intercept
      at or below 0 (synthetic sensor with no read noise: 5 of 12 seeds). It now raises the
      fit to the quantization floor `step²/12`, and `Generator::new` refuses a calibration below
      it. Real iPhone intercepts (about 1060 DN²) are far above the floor.
    - Review doc 12 (`docs/research/12-toeplitz-seed-architecture-review-2026-12-09.md` §4)
      fixes, 2026-12-09:
      - D4: SPEC §4 no longer says the credit never depends on the credited samples (the
        measured gain enters through a minimum); "Chebyshev" corrected to Markov on Δ².
      - D2: the credit bin is the lower of the previous pair's bound and the current pair's
        own (z = 3), so a light that dims between pairs is not credited at the old level
        (`dimming_between_pairs_is_not_over_credited`). A symbol whose bin the current bound
        set loses 0.5 bit for the sum–difference coupling (lattice parity), chosen by exact
        enumeration of the average-case criterion (SPEC §4 "Two signal bounds"; numerical,
        not a proof). In a still scene about half the symbols pay it; I did not measure the
        output change on either phone. The enumeration gives `G` up to 1 + 3.7e-6, not ≤ 1, so
        every block also pays 1 bit of slack (`COUPLING_SLACK_BITS`; covers G ≤ 1 + 1.7e-4).
      - D3: the leak charge per block is `⌈log2(n+1)⌉ + 1 + L`, `L` for one outcome of the next
        pair's reuse and motion checks (18 bits on the iPhone 13 mini's 352 bands); the reuse
        correlation and the scene-change fraction are published on 0.01 and 0.001 grids; a pair
        that fails a frame check becomes the next estimate, so an output pair is read once;
        `k` is published rounded down (a function of `m`). After review: every block also
        pays 4 × 17 bits for the `m` and pass/fail of the up to 4 later blocks over its pixels,
        and failed blocks publish no per-bin evidence unless `Config::bin_evidence`. Still
        uncharged (SPEC §4): a fifth later block (brightening), the per-pair block count, and
        a failed block's scalar statistics.
      - D5: the output buffer has a cap, `Config::max_buffered_bytes` (64 MiB default). A full
        buffer makes `feed` return `BufferFull` (FFI `EntropyError.BufferFull`); no credited byte
        is lost. FFI: `EntropyCollector(calibration, epsLog2, maxBufferedBytes)`, bindings
        regenerated; the Android and iOS forks need a pin bump.
      - D1: a per-device frame ledger (`vernam_entropy::ledger`, FFI `VLEDG2` file): a 16-byte
        truncated SHA-256 per CFA phase of each frame (clean phases checked, all four recorded;
        64 bytes per frame, cap 2^20 frames, about 30 GiB of pad), recorded when fed and fsynced before
        bytes leave (`read`, one sync per read); a frame fed in any earlier session fails hard (`Replayed`). FFI:
        `EntropyCollector(calibration, epsLog2, ledgerPath, maxBufferedBytes)`,
        `EntropyError.Ledger`, bindings regenerated, `vernam-ffi` now needs Rust 1.89. The
        Android and iOS forks need a pin bump and must pass a ledger path in app storage.
        Residual: a reinstall or a restored older ledger forgets frames; two devices are not
        cross-checked; a replay that changes any clean sample is not caught across sessions
        (with a known input XOR δ, pad1 ⊕ pad2 = T(δ)). FFI: a replayed frame is
        `HealthKind.Replayed` (appended last); an app must close the old collector before
        opening a new one on the same ledger.

### iOS (`vernam-ios`, Signal-iOS 8.39.1.2043, 24 commits `2046b895c7`..`e54554173a`)

Vernam code is in `SignalServiceKit/Vernam/`, `Signal/Vernam/` and the `VernamKit` package.
Upstream files get `// VERNAM:` hooks; `Scripts/vernam/test-carrier.sh` and
`check-push-contract.sh` check that they survive. Docs: `docs/integration/ios.md` 13-17.

- **Separate app.** Bundle prefix `chat.vernam` (changed 2026-12-10: prefix im.vernam -> chat.vernam), display name Vernam, own `vernam://` URL scheme,
  no Signal team ids, Signal-only entitlements stripped, placeholder icon (`933b761084`,
  `c91f9750f8`).
- **FFI.** `VernamKit` local package with the xcframework (gitignored) and committed bindings;
  the fourth Rust staticlib links (`e24ed71276`, `da007458d2`, `ed2393744f`).
- **2.3 KeyVault and backups.** Keychain `KeyVault` (`WhenUnlockedThisDeviceOnly`, not synced);
  pads under the App Group with `FileProtectionType.complete` and excluded from backup; launch
  `ACK`s (`25c684933f`). BackupArchive and notification previews carry the stub (`1b6ba39033`).
- **3 Carrier.** Inline field 22094 send, receive, edit and footer hooks; the NSE stores
  envelopes and the main app opens them (`405fda7e30`, `bda75cd684`, `56413316dc`). Review
  fixes (`43705f4491`): edits refused in a pad chat, quotes stubbed after retire, resend after a
  locked pad, a background task over the inbox window.
- **6 Push client.** apns-gateway registration, a headless MollySocket linked device
  (`fetchesMessages = true`), no APNs token ever given to Signal, the Background delivery screen
  with the verbatim consent text, and an NSE that always shows a notification (`b6633ba018`,
  `c1e837a53b`, `5b61c48e98`, `5cb2dff057`, `17aaa2923d`).
- **UI (2.7, 2.9, 4, 5).** Pad screen, transfer (QR, code, courier, Android hotspot join),
  4-word + 12-digit compare, RAW camera entropy screen, lock badge, per-file choice, location
  asks first, no composer link-preview fetch (`0c3cbd6127`, `e355e44932`, `d6d231edeb`,
  `7afeeac1ff`, `6066633bc0`).

Phase 3 (16 commits `df7ad333196`..`4ec9ee21a06`, bindings `e042b32`; `docs/integration/ios.md`
18-20):

- **2.9 Pad-protected files and long text** (`2b74134732a`, `d32f4b7d1a2`, gaps 1 and 9). A "Pad"
  file (≤ 16 MiB, not view-once) is sealed once with `encryptFile` and sent as its own message
  with one carrier attachment. Text up to 64 KiB goes inline when it fits the 16 KiB bucket,
  else as a `B_*` carrier of type `text/x-signal-plain`. Receive downloads past the
  auto-download setting, and the main app opens the file with `decryptFile`.
- **5 Streaming receive** (`3903e9341a1`) with a free-space check at the header.
- **Pad text out of Signal's table, keep before consume, automatic controls** (`8d7eed97428`,
  gaps 2, 4, 6). Quote ids for deleted Vernam messages (`371c4cccaf5`, gap 3).
- **Rebrand leftovers** (`4d38a38c0aa`, `8bca5c6904e`, `2fcf95879d3`, gap 10).
- **Review fixes** (`3c1c356d495`, `4ec9ee21a06`). "Delete for everyone" and view-once now
  remove the pad text copy and the opened file (a `// VERNAM:` hook in
  `-[TSMessage removeAllRenderableContentWithTransaction:]`); a retracted pending envelope is
  never decrypted. "Delete for me" and expiry remove the sender's file. File names and types
  leave Signal's database (the label keeps only size and local name). The files sweep keeps
  files younger than 1 hour. `VERNAM_*` strings fall back to English in every locale (a one-line
  `// VERNAM:` hook in `OWSLocalizedString`, guarded by `check-rebrand.sh` step 5).

Gap 5, phone side of `SPLIT` (5 commits `78202b17636`..`26c4c51f847`; bindings `46d88f0` since
`d25af944ad3`, the gitignored xcframework rebuilt at `0401f5c`, after `c1c0129`):

- **App icon** (`78202b17636`) from `design/icon.svg`, replacing the placeholder V.
- **SPLIT, phone side** (`c2dd9176bed`). `VernamLinkedDevices` (assign with `addDevice`, revoke,
  reassign after a failed copy, the Signal device record). The party-internal copy over QR, code
  and a courier file through the Files exporter (`VernamTransferSession`,
  `VernamTransferViewController`). A Linked devices section on the pad screen, and an unlink prompt
  (`VernamUnlinkPrompt`, hooked in `LinkedDevicesView`). Sent transcripts from own devices open
  with `fromOwnDevice` (`decryptFromKept`, `decryptFileFromKept`, `envelopeSender` routing).
  `RELEASE` handling. Controls, `RETIRE` included, go to own devices too
  (`VernamControlMessage.syncsToOwnDevices`). Launch `ACK`s use `encryptAcks()`. This commit holds
  the work the implement step left uncommitted; it was committed as the reviewed baseline.
- **Review fixes** (`d35e499dc15`, `26c4c51f847`). A copy whose codes differ has its own alert:
  the pad is exposed and not shredded, with "Retire the Pad" (revoke, then retire) as the preferred
  action. `revoke()` runs on the inbox queue after the pending inbox is opened
  (`VernamInbox.afterOpeningDelivered`). `NotPeerRegion` on a sent transcript is labelled "sent
  from this phone". Try Again stays after a failed reassign, and leaving revokes the failed number.

Audit fixes, 2026-12-07 (`67f49b84789`; the gitignored xcframework rebuilt at core `4e67405`,
bindings unchanged):

- **No carrier in the backup media tier** (`67f49b84789`, audit P1).
  `BackupAttachmentUploadScheduler.Eligibility.forAttachment` refuses the
  `application/vnd.vernam.otp` content type (one `// VERNAM:` hook); all three scheduler entry
  points use it, and the queue runner re-checks eligibility. Opened pad files were never in
  Signal's attachment store on iOS (`Vernam/files/`).
- Audit P6 does not apply: iOS has no media pre-upload (no `preUpload` in Signal, SignalUI or
  SignalServiceKit; attachments upload after the send).

### Desktop (`vernam-desktop`, Signal-Desktop v8.37.0, 19 commits `82f363075`..`16475f2dd`)

Base: tag `v8.37.0` (`e94e95ec9`), branch `vernam`. The clone's `main` is ahead of that tag
(`v8.40.0-alpha.1`); the fork stays on the stable tag (`docs/integration/desktop.md` 13). Desktop
is a Signal **linked device** of the user's phone, so it is the same party. It gets its pad from
that phone (party-internal copy, SPEC 2.10), and it sends only from the `SPLIT` entries the phone
assigned to it. Vernam code is in `ts/vernam/**`, `packages/vernam-node/**` and `scripts/vernam/**`;
34 upstream files carry `// VERNAM:` hooks (`git grep -n "VERNAM:"`). Native code is the new core
crate `crates/vernam-node` (napi-rs, `8e6d384`), loaded as the `@vernam/node` workspace package.
Docs: `docs/integration/desktop.md` (sections 0-14 the map, 15 what the fork does).

- **Stage 1** (`82f363075`..`f349aee43`). Rebrand to Vernam (own userData, `vernam://` only, no
  `sgnl:`/`signalcaptcha` default handler), auto-update off, debug-log upload off. The
  `@vernam/node` package and `pnpm vernam:sync-node`. `KeyVault` on Electron `safeStorage`
  (`vault.main.ts`, `keyVault.preload.ts`).
- **Stage 2** (`3bed99a46`..`b42f428b2`). Field 22094 carrier (`carrier.std.ts`), the Vernam text
  store (`store.node.ts`, AES-256-GCM under a vault key), the engine (`engine.node.ts`: seal once
  per message id, open inside the keep callback), and the send, receive, bubble, search, edit and
  delete hooks. Receive passes `fromOwnDevice` (an outgoing sent transcript = own device). Send is
  allowed only from this computer's own non-revoked `SPLIT` text entries (`model.std.ts`
  `computeSendStatus`); with no entry the chat is receive-only.
- **Stage 3** (`fa8ddf940`..`cab2dc759`). Per-file choice ("Over the pad" up to 16 MiB, or
  "Signal only"), lock badge, the "One-time pad" panel in a one-to-one chat (status, this
  computer's entries, file budget, "Get pad from my phone" by QR or 10-digit code, courier
  `*.vpadx` import, the 4-word / 12-digit compare, Retire), control envelopes as a stub
  DataMessage with no chat row (`controlSend.preload.ts`), and a Settings page.
- **Review fixes** (`cc9645626`..`16475f2dd`, 8 commits, and core `c1c0129`). A re-imported
  courier file cannot reinstall the pad copy in use (`cc9645626`). Envelopes that arrive before
  the pad is installed open after it, and the 'pending' retry now has a caller (`c6e476597`).
  "Delete all data" and a re-link wipe all of `userData/vernam` (`c2562b63f`). A pad text over
  2 KiB no longer leaves a plaintext `LONG_MESSAGE` body file in Signal's attachment folder
  (`015bbde06`). Edits are refused in a pad chat instead of going out as clear Signal text
  (`075ac55a6`). Plaintext temp files a crash left behind are shredded at start (`2be6c0661`).
  Upstream's license-comment and `knip:prod` gates pass (`5d84f9a37`). A pack whose arch has no
  addon fails in afterPack, and the sync refuses an addon older than the core source
  (`16475f2dd`).

Build, 2026-12-07, at `16475f2dd` with core `c1c0129`:
`scripts/heavy.sh <scratch>/dt-build-review.sh` (Node 24.22.3, pnpm 11.24.0,
`--child-concurrency=2`; `docs/integration/desktop.md` 12).

| Step | Result |
|---|---|
| `crates/vernam-node` cargo release, darwin-arm64 | OK, 23 s |
| `pnpm vernam:sync-node` | OK |
| `pnpm run test:vernam` (plain Node, real addon, no Electron) | 11/11 pass |
| `pnpm run check:types` | rc=0 |
| `lint-license-comments`, `lint-knip:prod` | rc=0 |
| `pnpm run generate` | rc=0 |
| electron-builder `--mac dir --arm64 --publish never` (unsigned) | OK; `vernam_node.node` is in `app.asar.unpacked` |
| electron-builder `--mac dir --x64` | Fails in afterPack with the `check-vernam-node` message, as intended: no x64 addon is built |

Not run, by the rules: `pnpm start`, `test-node`, `test-electron`, `test-mock` (each starts
Electron). The app was never opened.

Audit fixes, 2026-12-07 (`daf64548e`, `3b9625921`, `700fe4600`, `17b5abbdc`, `f65ad43c0`; addon and
typings at core `4e67405` since `f931c2366`):

- **An unreadable pad registry blocks, never falls back** (`700fe4600`, audit D1). `readRegistry()`
  means "no pads" only when the store was never written or has no registry entry; a read error or
  a malformed registry throws (not cached), `padPresence()` is `'unknown'`, and every one-to-one
  chat then blocks text and file sends (`REGISTRY_UNREADABLE`), forwards, edits and link previews.
  `installPad` and `removePad` can no longer overwrite an unreadable registry with `{}`.
- **No forward of a pad message from select mode** (`daf64548e`, D2). `canForward()` refuses
  `isVernamMessage` (bubble, select mode and `maybeForwardMessages`); `isVernamMessage` answers
  "pad message" when the store cannot be read.
- **Receive crash window closed** (`f65ad43c0`, D3; STATUS gap 4). `openInline` marks the record
  "unconfirmed" with its envelope id (pad tag, region, counter, as iOS
  `VernamCarrierWire.envelopeId`) before it writes it. A redelivery that gets `Replay` takes the kept
  text when the earlier message id never got a row. `vernamAfterDrain()` (at most once an hour)
  confirms marked records that have a row and deletes those with no row after 1 h.
- **Controls like the phones** (`17b5abbdc`, `f65ad43c0`, D6). Send: no body, field 22094 only, not
  urgent, implicit content hint; `assertInlineCarrierShape` refuses a body on a control. Receive:
  a control envelope (bucket code 0x40) never makes a row; with no pad or a failing vault it is kept
  for `retryPending` and dropped after 7 days; a refused control is dropped.
- **Shredding limit stated** (`3b9625921`, D9). Settings, "One-time pad", has "Used pad on this
  computer"; the `vaultStore.node.ts` header names the SPEC 2.3 deviation (see "Deviations").

Open on Desktop:

- **Controls it does not send:** no `ACK`, `LOW` or `RELEASE`. So an unlink is never
  cooperative: the phone must revoke this computer with `reclaim = 0` and lose its unseen
  envelopes. Control send is best effort, with no job queue. Since `17b5abbdc` a control has no
  body (field 22094 only), as on the phones.
- **Audit follow-ups (review of the D fixes, read only):** the first hourly sweep after a start can
  delete a kept text before its redelivery reaches the hook (the age counts from the first
  receive, and `handleDataMessage` is not awaited); `keep` now fails if the "unconfirmed" meta file
  cannot be read or written, and that map is rewritten with an fsync per incoming pad message;
  `handleEditMessage` drops every incoming edit, in every chat, while the store is unreadable
  (`isVernamMessage` fails closed); a registry that stays unreadable has no way out short of
  "delete all data" (no reset action, and the dialog says only "restart"); an old stub row of a
  still-kept control takes the kept envelope with it on the next `retryKept`.
- **Counter files are never forgotten.** `VaultStore` has no `forgetCounter`, so a new copy of the
  same pad starts below the old copy's counters (a false rollback). After the core's hand-off
  counter (`4e67405`), a new copy whose old copy called `release()` would burn at its first reopen.
  Latent: Desktop does not call `release()` yet.
- **The phone side builds but never ran.** Both phone forks can assign a `SPLIT` and send a
  device copy since 2026-12-07 (gap 5), but only as builds. The receive path in the panel has
  never had a real sender.
- **Other platforms:** only darwin-arm64 is built. The `x86_64-apple-darwin` rustup target is not
  installed on the build Mac, so the x64 zip and the universal DMG cannot be packed. Linux and Windows
  are not started.
- No UI to save an opened pad file. A Signal-only file in a pad chat has no label (only the
  missing lock shows it).
- Build expiry: with updates off, a build stops working after 30 days (`desktop.md` 11.2).
  `signalcaptcha:` challenges cannot be solved in Vernam (`desktop.md` 11.4).
- Not verified: Electron's `safeStorage` Keychain service name, the macOS firewall prompt for
  the transfer listener, that every stored peer identity key is 33 bytes, and every hook at run
  time.
- The reverse-DNS app id is `chat.vernam.desktop` (changed 2026-12-10: prefix im.vernam -> chat.vernam); Andrew chose the prefix
  2026-12-10 (research 16 decision 1).

## Deviations

Each deviation is recorded in a crate README "Spec notes" list. The numbers point there.
Items marked **(spec change)** were wrong in the first SPEC-v0. SPEC-v0 adopted the code's
choice in `686920f` (each changed paragraph says "changed 2026-12-06 after review").

### vernam-otp (the `vernam-otp` repository, `README.md`, Spec notes)

- **(spec change) MAC keys from a slot pool, not from `pad[offset..offset+32]`** (note 17;
  `crates/vernam-otp/src/pad.rs:93-112`). The spec's layout lets an attacker forge content from
  known keystream (zero fill). Each lane keeps `S` 32-byte key slots at its end; `counter`
  selects the slot. The consumed range is `[offset, offset + N)` plus that slot, not
  `[offset, offset + 32 + N)`.
- **(spec change) Epoch skip step** is `min(64 MiB, region_len / 8)` above
  `max(cursor, ACK hint) + lost × largest block`, not a fixed 64 MiB boundary (note 3;
  `pad.rs:841-843`). A fixed 64 MiB step exhausts every `C_*` region of a pad under 12.8 GiB.
- **`hdr_mac` key** is a random `hdr_key` stored in the state file, not derived from the
  rotating wrap key (note 1; `crates/vernam-otp/src/state.rs:47`).
- **Header table** has no count field: 8 entries of 18 bytes at offset 47 (note 2;
  `header.rs:25-27`).
- **`RES` slab rules:** default giver by slab parity (note 4); slabs extend text and control,
  never bulk (note 5); slab index from the start of `RES` (note 6); `counter` per slab (note 18).
- **Control body layout** is defined by the code (note 19). `ACK` adds `epoch u32`; `EPOCH` adds
  `new_cursor u64` and `new_counter u64`.
- **Watermark** is derived from the interval set, not stored (note 13).
- **State-file envelope** `VERNST01` and wrap keys one write ahead (notes 14, 23).
- **Rollback counter per pad:** `KeyVault` adds `read_counter(pad_id)` and
  `advance_counter(pad_id, v)` (notes 15, 22). The spec's trait has only three methods.
- **Failure count per MAC key slot**, at most 1024 remembered (note 12).
- Smaller notes: bit 31 of `len` reserved for every kind (7), text cap 16380 bytes (8; was 1 MiB
  before 2026-12-16), chunk sizes 4 KiB-1 MiB accepted on read (9), `ACK.highest_offset`
  semantics (10), received epochs (11), no text compression (20; was raw DEFLATE until
  2026-12-16), abandoned tails (21), minimum pad about 13 MiB (24), 33-byte `0x05` keys only (25),
  `Error::Dropped` (26), queued `GIFT` (27), `pad_id` as an input (16).
- **Automatic `LOW` policy** (note 28): SPEC 2.8 does not say when to send `LOW`. State format 3
  records the last `LOW` per region; format 2 is still read.
- **Streamed attachments** (note 29): two passes over the envelope (MAC first, then XOR with a
  second MAC check).
- **Hand-off counter and burn** (audit A2; `89f7994`, `4e67405`; SPEC-v0 2.8 and 2.10 amended
  2026-12-07; not yet a crate README note, because an edit under `crates/` moves the Android FFI
  pin). A second per-pad vault counter, id `handoff_counter_id(pad_id)` (SHA-256 of
  `"vernam handoff counter v1"` || `pad_id`, first 16 bytes), counts hand-offs: `add_device`,
  `copy_for_device`, a reclaiming `revoke_device`, an applied `RELEASE` that reclaims, `release`
  and `gift_slab`. State format 5 adds `handoffs` and `burned` (formats 2-4 still read). State
  format 6 (2026-12-16) adds a bitmap of burned MAC key slots per lane (formats 2-5 still read).
  `open()` burns when the vault's hand-off counter is above the state's; a rollback found from a
  peer `ACK` always burns. A burned copy sends nothing (`PadExhausted`), refuses
  `copy_for_device` and `gift_slab`, never reclaims through `REVOKE` or `RELEASE`, and still
  receives. The SPEC's response was an epoch skip in every case. `state_version` still rises by 1
  per write.

### Desktop fork (`ts/vernam/vaultStore.node.ts` header; audit D9)

- **SPEC 2.3 shredding rests on overwriting a file on Desktop.** Every wrap key is a file sealed
  with the one long-lived Electron `safeStorage` key, and `destroy` overwrites and unlinks it. An
  APFS local snapshot (hourly, about 24 h, not covered by `tmutil addexclusion`) or the SSD can
  keep an old key file, and someone with the disk and the login Keychain password can open it.
  No Desktop API offers erasable per-key storage (a Keychain item is also a row in a file on the
  same disk). Settings, "One-time pad", states the limit (`3b9625921`).

### camera-entropy, was vernam-entropy (the `camera-entropy` repository, `README.md`, Spec notes)

- Symbol = low 8 bits of `round(d/step)` (note 1).
- "Live model" = shot noise only, worst case over the grid offset, credited from the lower of
  the previous and the current pair's signal lower bounds (0.5 bit less when the current one
  sets it), minus `5·(⌈log2(n+1)⌉ + 1) + L + 1` leak bits (note 2).
- "Assessed bound" = the model at the brightest calibrated bin, unless the caller passes an
  external `assessed_bound` (note 3). Without it, the bound is not independent.
- Lit sensor only; dark mode is not supported (note 4).
- Photon-transfer slope is anchored when a block spans less than 4× in signal (note 5).
- RCT/APT run per block and per half-bit class of `h` (note 6).
- Duplicate check: exact hash against every frame, near-duplicate pairs, reuse only against the
  previous pair (note 8).
- Extra checks: settings, clipping, scene change, per-bin Fano, coverage, halt after 16 failures
  (note 9). Failure scope (note 10).
- Grade 0 is per session: any hard failure loses it until a new `Generator`. 90B alarms
  (note 11, changed 2026-12-07) and soft noise-model and frame-reuse failures (changed
  2026-12-08) are counted instead, and lose it only when a count exceeds its bound.
- One black level for all planes; packed samples in the crate, row stride in the FFI (note 12).
- Block 4096 symbols (note 13). Fixed public seed (note 14). `VCAL2` storage (note 15;
  `VCAL1` loads as `StaleCalibration` since 2026-12-08).

### vernam-transfer (`crates/vernam-transfer/README.md`, Spec notes)

- **(spec change) Fresh receiver key in QR mode over TCP** (`"VXFE"`, `y` in the HKDF input and
  the transcript) (note 11). The spec's key schedule lets a recorded session replay and lets a
  later pairing leak open recorded sessions.
- **(spec change) Verify code bound to the session:**
  `SHA-256("vernam-verify" || pad_hash || binding)` (note 13; `verify.rs:57-61`). The spec's
  code is the same on both screens under a relay.
- **(spec change) 48 bits do not fit 4 words / 12 digits:** words = top 44 bits, digits =
  `v mod 10^12` (note 1).
- One 96-byte HKDF expand: s2r, r2s, binding (notes 2, 13). Nonce = `dir || u64 LE || 0^15`
  (note 3). AAD = transcript hash || frame type, not the header hash (note 4).
- Hints: comma-separated IP literals only, at most 512 bytes (note 5).
- SPAKE2 roles and identities (note 6). Courier is QR-only (note 7). READY and CONFIRM frames
  (note 8). Opaque `meta` blob (note 9). Chunk exactly 1 MiB (note 10). Header mode 3 = courier
  (note 12). TCP banner `VXFB` (note 14). Single-use pairing (note 15).
- **(spec change, 2026-12-09) Local links only** (note 17; SPEC 5.11): non-local hints fail the QR
  parse, `connect_hints*` refuses them before connecting, `accept_one` closes non-local peers.
  IPv6 link-local hints carry no scope; the sender tries the app's interface indexes (note 20;
  SPEC 5.12).
- **(spec change, 2026-12-09) Wire version 2** (notes 18, 19; SPEC 5.4, 5.5, 5.7): a 38-byte clear
  header, the length and `meta` in a sealed META frame (research 17 B3), length-prefixed HKDF
  input (B14). The courier stays in the crate but is not for app UI (SPEC 5.10).

### vernam-ffi (`crates/vernam-ffi/README.md`, Spec notes)

- `meta` = `"VMT1"` + pad id, created, grade, chunk size and both identity keys (note 1). The
  receiver refuses a mismatched identity (note 2).
- **The receiver streams the pad into its directory** (note 3, changed 2026-12-06; it used to
  hold the whole pad in RAM). `maxPadLen` defaults to 8 GiB. The sender still holds its
  `PadSource` in RAM.
- **`VFM1` file framing** (note 14): the `B_*` content of `encryptFile` starts with the real
  content type and file name, because the carrier attachment hides them. SPEC 2.9 says only
  "whole file". `encryptAttachment` (memory) stays unframed.
- `PendingPad`: no `VernamPad` exists until `confirm()` (note 4).
- Source reuse only before the first pad byte is read (note 5). The sender's pad is written
  first (note 6). Grade from the collector report (note 7). Chunk size fixed at 65536 (note 8).
  `create` refuses a non-empty directory (note 9). Text is a `String` with U+FFFD (note 10).
  `KeyVault` is a foreign trait (note 11). Frames are bytes with `rowStride` (note 12).
  `cancel()` is final (note 13).

### push-gateway (`services/push-gateway/README.md`, Spec notes; was apns-gateway)

- **Not every body pushes:** `{"test":true}` and `{"code":4409}` return 201 with no APNs alert
  (note 1; `services/push-gateway/src/lib.rs`). The spec says any body pushes.
- Ids and delete tokens are stored as SHA-256 hashes (note 2; `store.rs:50-51`).
- `DeviceTokenNotForTopic` counts as dead (note 3).
- `apns-collapse-id: incoming-message` and `apns-expiration` = now + 1 h (note 4;
  `apns.rs:123`).
- JWT reused for 40 min (note 5; `services/push-gateway/src/jwt.rs:15`).
- `environment` ∈ {`production`, `sandbox`} (note 6). Delete token by Bearer header or JSON
  (note 7). Optional VAPID check, 401 never 403 (note 8). Rate limits answer 429 (note 9).
  4 KiB cap on every route (note 10). Re-registering makes a new id (note 11).
  `retention_days` (note 12). Blank topics ignored; an empty list refuses to start (note 13).
  One retry on transient APNs errors (note 14).
- **FCM is a second provider** (note 15; SPEC-v0 section 6 names APNs only). Only `UNREGISTERED`
  and an `INVALID_ARGUMENT` on `message.token` delete a row; `SENDER_ID_MISMATCH` keeps it.
  `restricted_package_name` = the registered `app_id`. `GET /source` (note 16).

### vernam-push (`crates/vernam-push/README.md`, "Differences from the current app code")

- A failed enable is stored and retried at the next `Sync` (iOS left push off).
- A server URL with a query is refused for the link too (Android accepted one).

## Missing

Each item is in SPEC-v0, or needed for a release, and is not done. "Both" means both forks.

### Code gaps

1. ~~SPEC 2.9 pad-protected files (`B_*` carrier), both.~~ **Closed 2026-12-06 (phase 3).**
   Android `8627b03ce2` (limit fix `8c80a4f4ac`, keeper `1a580b4f18`); iOS `2b74134732a`,
   `d32f4b7d1a2` (review fixes `3c1c356d495`). Both send and receive one
   `application/vnd.vernam.otp` attachment per file up to 16 MiB; larger files stay
   Signal-only by the spec. Build-only: no file has gone between two phones.
2. ~~Pad text in Signal's database.~~ **Closed 2026-12-06.** iOS `8d7eed97428`
   (`docs/integration/ios.md` 19): the text is in `Vernam/texts/` under its own Keychain key,
   outside backups and device transfer; "Delete for everyone" removes it since `3c1c356d495`.
   Android `952b237915` (finding 4): the text is sealed in `VernamMessageDatabase` v4, and
   Signal's row holds the stub. On Android, the sealed text falls back to plaintext in the same
   SQLCipher file when the KeyVault key cannot be loaded, until the sweep seals it.
3. ~~A quote of a deleted Vernam message, iOS.~~ **Closed 2026-12-06** (`ios.md` 19.3): the ids of
   Vernam messages (author, timestamp) are kept apart from pads and messages, for sends and
   backups.
4. ~~Crash window between decrypt and the body write, iOS.~~ **Closed 2026-12-06** (`ios.md` 19.4):
   the core calls a keeper before it consumes the range (`decryptKept`, `decryptFileKept`, ffi
   Spec note 16), and iOS keeps the copy by message id and envelope id. **Android: closed
   2026-12-06** (vernam-android `66ac05c09a`, `1a580b4f18`, core pin `e461ada`): texts use
   `decryptKept` (the OK row and the sealed text in one transaction), pad files use
   `decryptFileKept` with an idempotent keeper. Core `302b267`: a receive whose state write fails
   before the disk (a locked keystore) restores the state, so the retry is not a `Replay`.
   **Desktop: closed 2026-12-07** (vernam-desktop `f65ad43c0`, audit D3): the envelope id is kept
   with the text, and a redelivery that gets `Replay` takes it. Not swept: an outgoing record a
   crash orphaned before Signal's save, and records from before that commit.
5. **SPEC 2.1 `SPLIT` for linked devices: closed in code in the core, on Desktop and on both
   phones (2026-12-07), build-only.** Core (SPEC 2.10; `vernam-otp` `9010544`, fix `c1c0129`; ffi `7373223`, `6076703`;
   bindings `64c7cf0`, `46d88f0`; Node binding `8e6d384`): the primary assigns each linked device
   disjoint keystream and counter sub-ranges, announced by `SPLIT`; `REVOKE`, `RELEASE` and
   `SUBEPOCH` handle unlink, reclaim and per-entry rollback; the phone sends its pad and a state
   snapshot to a new device over vernam-transfer. `c1c0129`: a stale `SPLIT` after a reclaim no
   longer carves a phantom entry, and `SUBEPOCH` and `REVOKE` skip the empty revoked entry.
   Desktop (receiver side): device-copy receive, `fromOwnDevice`, send only from its own entries
   (see "Desktop"). Not run on a device or in Electron.

   **Phones, 2026-12-07: all 7 items below are in code on both phones, and both builds pass.**
   Re-pin done: Android `vernam/FFI_REV` `0401f5c` (`dad88aba3e`), iOS bindings `46d88f0`
   (`d25af944ad3`); both native libraries are rebuilt at `0401f5c`, which includes `c1c0129`.
   Android: `a695c360b8` and fixes `003bd62a3e`, `88038439b3`, `8ca7cebb54`, `d251baf9af`. iOS:
   `c2dd9176bed` and fixes `d35e499dc15`, `26c4c51f847`. Details are under "Implemented in the
   forks". Item 7: both phones now send `RETIRE` to own devices too (Android
   `VernamControlSender`, iOS `syncsToOwnDevices`). I read the call sites; I did not trace each
   control end to end.

   Open on the phones after the review:
   - **iOS: a revoke loses a not-yet-downloaded carrier file.** `revoke()` opens the pending inbox
     first, but a `B_*` carrier from the revoked device whose attachment is not downloaded yet
     cannot be opened first, so it falls past the final cursor and is refused.
   - ~~A copy mismatch differs between the phones.~~ **Resolved 2026-12-07** (iOS `bd33a1085cb`):
     both phones now retire the pad at once on "They differ". iOS dropped "Keep Using It", because
     the other device holds every unused pad byte.
   - **Android device-id join.** A share entry is `<id>;<createdMillis>`. I did not verify the
     Signal server's rule for reusing a device id.
   - **Not run anywhere:** no phone -> Desktop copy (QR, code, courier), no Desktop send opened by
     a phone, no unlink, `RELEASE` or `SUBEPOCH` round trip. Only the Android `:vernam` unit tests
     (`LinkedDevicesTest`, `ControlScheduleTest`) and the iOS script checks ran.

   **What each phone had to add** (kept as the checklist for the device test):
   1. **Origin on every receive.** Replace `decrypt` / `decryptKept` / `decryptFileKept` with
      `decryptFrom` / `decryptFromKept` / `decryptFileFromKept`, passing `fromOwnDevice = true` for
      a sent transcript from the user's own linked device and `false` for the peer. Use
      `envelopeSender` (`{ownParty, device}`, no state change) where the fork must route an
      envelope before it opens it. Without this, a Desktop's sent transcripts are refused, and so
      are envelopes from the peer's linked devices.
   2. **The new controls.** Handle `Split`, `Revoke`, `Release` and `SubEpoch` in the control
      switch: apply them silently, and never show them as chat rows. On the primary, a `Release`
      from its own party must answer with the `REVOKE` (`reclaim = 1`) envelopes the core queues.
      Show `PadError.Revoked` as its own failure reason.
   3. **Control transport to own devices.** Send `SPLIT`, `REVOKE` and `SUBEPOCH` both to the peer
      and as a sent transcript to the user's own devices, through the existing control path.
   4. **Primary-side assignment UI** on the pad screen: "Send pad to my computer" shows this
      device's number and entries from `deviceInfo`; it calls `addDevice(share_percent)` (1-90 %,
      one state write with the queued `SPLIT`s), flushes the queued controls, then sends the copy.
      "Unlink computer" calls `revokeDevice(device)` and sends the result. A failed export takes a
      new device number; the failed number is revoked with `reclaim = 0` (SPEC 2.10).
   5. **Party-internal copy, send side.** Scan the computer's QR and call `sendDeviceQr`, or type
      its 10-digit code into `sendDeviceCode`, or write a courier file with `writeDeviceCourier`
      (Android: the share sheet; iOS: the Files exporter). Then the 4-word / 12-digit compare on
      both screens. Android needs no hotspot here: the computer listens on the LAN.
   6. **Per-entry `ACK`s.** Send `encryptAcks()` (one `ACK` per entry received from) instead of the
      single launch `ACK`.
   7. **Retire reaches the linked devices.** Send the `RETIRE` also as a sent transcript, so a
      linked Desktop marks the pad retired and offers to remove its copy (Desktop panel "Remove").

   The receive-side calls (`receiveDeviceQr`, `receiveDeviceCode`, `readDeviceCourier`) stay
   unused on the phones: a phone is always the primary in v0.
6. ~~SPEC 2.8 automatic `LOW`.~~ **Closed 2026-12-06.** iOS `8d7eed97428` (`ios.md` 19.5): due
   controls go out after each pad send and receive, and with the launch `ACK`s. Android
   `647610ffb2`, `b17d6432ae`, `00cb6b406c`: a launch `ACK` on foreground (first after 1 h, then
   every 6 h) and due controls after each pad send and open, one lock per peer.
7. **SPEC 2.3 rollback resistance.** Android: the public SDK cannot request rollback-resistant
   Keystore keys. iOS: the Keychain counter rolls back with the Keychain. On both, a full-device
   rollback is found only by a peer `ACK`. Since `4e67405` an `ACK`-found rollback burns sending
   (audit A2). On a vault with no counter, nothing finds a rollback to a state between
   `add_device` and the export: the peer's `ACK` for the device's entry is ignored, and the primary
   sent nothing a peer `ACK` could show. Desktop's counter lives with its wrap keys
   (`desktop.md` 10), the same class.
8. **SPEC 5 streaming, sender side.** The receiver streams since 2026-12-06 (header callback,
   `PadWriter`; `maxPadLen` 8 GiB). The sender still holds the whole `PadSource` in RAM, so a
   large pad needs that much free RAM on the sending phone. A file- or collector-backed source is
   not built. Both forks use the streaming receive since phase 3 (Android `96e6db5956`, iOS
   `3903e9341a1`).
9. ~~Text length, iOS.~~ **Closed 2026-12-06** (iOS `2b74134732a`): text up to 64 KiB, inline
   when it fits the 16 KiB bucket, else a `B_*` carrier of type `text/x-signal-plain`. Android
   folds long text into the pad envelope up to its bucket.
10. **Rebrand leftovers: closed in code, translations open.** iOS (`ios.md` 20; `4d38a38c0aa`,
    `8bca5c6904e`, `2fcf95879d3`): Signal's 11 alternate icons are out of the bundle, the purpose
    strings say Vernam, the non-English `InfoPlist.strings` are empty, and
    `Scripts/vernam/check-rebrand.sh` fails when a merge or translation pull brings any of it
    back. The 212 `VERNAM_*` keys are English only; since `4ec9ee21a06` every locale falls back
    to English instead of showing the raw key. Android (`4e7a1fb504`, `e334040eea`): the overlay
    covers library modules, inflected "Molly" forms and "Signal" as the app name; pad UI strings
    are in resources, English only. Open on both: no translation of the pad UI. Stored failure
    reasons, the wire stub and the consent screen stay English on purpose.
11. **Push: the apps do not use the shared core yet** (research 15, steps 4-6). iOS still runs
    its own `VernamPushClients.swift` / `VernamPush.swift`; Android has no MollySocket client and
    no FCM flavor. (The `CONSENT.md` part of this item is void: on 2026-12-11 both apps dropped the
    hosted option and its consent screen.)
12. **Local-only pad transfer: the apps have not adopted it** (SPEC 5.11, 5.12; core `9cdc6fd`..
    `24ace90`). Each app must: pick up the new bindings (QR prefix `vernam-xfer:2:`, the iOS and
    Android scanners hard-code `vernam-xfer:1:`); remove the courier UI (iOS share sheet and
    document picker, Android share intent, Desktop courier import and its stored pairing);
    put only Wi-Fi, hotspot and wired addresses in hints, filtered with
    `transferAddressAllowed`, never VPN or cellular (Android `LocalNet.kt` rank 3); handle
    `TransferError.NotLocal`; pass the wired interface index in
    `TransferOptions.linkLocalScopes`; label a transfer "wired" from `PendingPad.route()` only
    when its local address is on a wired or USB interface; and drop iOS's dead global IPv6 hints
    (research 17 B11; global IPv6 is now refused by the core anyway). `vernam-node` does not
    export the address helpers to Desktop yet.
13. **Optical transfer (SPEC 5.13): no app has it.** The core and the bindings exist (`f58eb73`).
    Each app must build: the camera at locked focus, exposure and white balance, YUV frames to
    `onCameraFrame` on 1-2 background threads; the sender's screen at full brightness at a stable
    frame rate (frames drawn on black, integer scale, nearest-neighbour); progress and the
    verify-code compare; the ACK path (optical by default, local link as a fallback; never pad
    bytes over it); thermal back-off; and a box or jig (research 19 §7).
14. **Re-pairing (SPEC 5.14): no app passes an existing pad** (core and bindings 2026-12-10).
    Each app must: for a top-up with a peer it already shares a pad with, open that pad and set
    `PadSetup.existingPad` on **both** phones (QR, code and optical); for a new linked device that
    still holds an old copy, pass that copy as `PadSetup.existingPad` on the device and
    `existingPad` to `sendDeviceQr` / `sendDeviceCode` on the phone; handle
    `TransferError.ExistingPad` (one side without it, another pad, used bytes, no control block
    left: never fall back to a plain transfer silently); and give an optical sender a timeout,
    because a receiver that refuses the existing pad shows nothing more. `vernam-node` sets
    `existingPad` to none, so the Desktop cannot re-pair a device copy yet.

Not in the spec, but open in the crate READMEs: a gap policy for lost messages, a pairing
expiry, App Attest for gateway registration, and a hardware carry-less multiply.

### Audit 2026-12-07 (`docs/audits/2026-12-07-fable-audit.json`, `-verdicts.json`)

A Fable audit of the four repos found 48 items. The verifier rated the 25 the audit called
critical, high or medium: 8 stay medium, 16 drop to low, and A6 is refuted. Ten were fixed on
2026-12-07 and reviewed (read only): the 8 medium ones, and A3 and A4 (low). A1 (`gift_slab` of a
slab a lost `GIFT` gave away) is closed on counter vaults as a side effect of A2 (`GIFT` is a
hand-off; a burned copy refuses `gift_slab`). The rest are open and listed only in the audit
files.

| Id | State | Commits | What remains |
|---|---|---|---|
| A2 (rollback reuses a linked device's range) | Partly closed | core `89f7994`, `4e67405` | Vault with no counter: a rollback to a state between `add_device` and the export is not found (gap 7). An `ACK` can burn with no rollback (see below). |
| A3 (orphaned wrap key) | Closed | core `c2d8338` | A vault that cannot destroy keys blocks state writes until it can (fail closed). Relies on `KeyVault.destroy` accepting a missing id (true on the three platforms). |
| A4 (shred deletes files before keys) | Closed | core `0d4fb55` | If the sealing key is destroyed and the file delete then fails, `open()` fails with "wrap key ... is gone"; the app must delete the folder. |
| D1 (unreadable registry sends plain) | Closed | desktop `700fe4600` | No way out of a registry that stays unreadable (see "Desktop"). A missing `userData/vernam`, or a deleted registry file with the store key present, still reads as "no pads", by design. |
| D2 (forward from select mode) | Closed | desktop `daf64548e` | Incoming edits are dropped while the store is unreadable. |
| D3 (receive crash window) | Closed | desktop `f65ad43c0` | First-sweep race and the meta-file dependency (see "Desktop"). |
| D6 (control rows and shape) | Closed | desktop `17b5abbdc`, `f65ad43c0` | Old stub rows of kept controls. No device check that official clients drop a body-less control. |
| D9 (shredding by overwrite) | Not closed | desktop `3b9625921` (states it) | A SPEC 2.3 deviation (see "Deviations"). |
| P1 (pad files in the remote archive) | Closed in code | android `1c88c3d0c1`, `63a3e71d22`, `01b63e04d7`; ios `67f49b84789` | Attachments archived before the fix stay. Not run on a device. |
| P6 (media pre-upload before the choice) | Partly closed | android `2924d2fa5a`, `b559c64919`, `8e4acb0c96` | Camera or gallery first still pre-uploads with no recipient: a finished upload stays on the CDN, key never sent. Mixed destinations, view-once and scheduled sends to a pad chat are refused, not split or carried. iOS: not applicable. Not run on a device. |

New or remaining from the fixes and their review:

- **A2, `ACK` burn with no rollback.** `recv_epoch[RES]` is one value per copy (audit A7), so a
  linked device can report its own party's slab epoch in an `ACK` for a peer slab; and a new
  device copy's re-derived `highest_ok = ks_end` can exceed the owner's cursor. Either makes the
  owner burn every lane. Both were false epoch skips before; the burn makes them permanent. No
  test covers them.
- **A2, the app side: the rollback prompt.** Android done (`10a1dbc132`, see "Android"): the
  title "Pad stopped sending", the body "This device's copy of the pad was restored from an older
  state, so it can no longer send safely. You can still read new messages. Make a new pad in
  person.", and the send-failure reason "Pad stopped sending". iOS and Desktop show the same English
  (commits are in the fork repositories).
  Open on all three: the FFI has no `burned` accessor (each app infers it from `rollbackDetected`
  and an empty budget, and stores the answer; a burn the app never saw while the pad was open is
  not shown), and the
  FFI doc comment for `rollback_detected` (`crates/vernam-ffi/src/pad.rs:370`) still says only
  "cursors were skipped". Making a new pad over a stopped one leaves the old pad directory on disk
  (as after a retire); nothing shreds it.
- **The hand-off counter is not forgotten on shred.** Android `forgetPad`, iOS `forgetCounter`
  and the Desktop counter files remove only the `pad_id` counter. The FFI and napi do not expose
  `handoff_counter_id`. On Android this leaves one Keystore key per pad that made a hand-off.
- **Android P1 scale.** `archiveExclusion` lists every pad-protected message id (texts too) in a
  `NOT IN` clause, one message-table query per 500. A long-lived pad chat slows every archive
  query; near 100k+ pad messages the SQL passes SQLite's 1,000,000-byte limit and the archive
  jobs fail (fail closed). Not measured.
- ~~Android, a corner of P6~~ (a pad chat as the one recipient with a non-empty contact list):
  resolved by `b559c64919`, which routes or refuses any contact list with a pad chat before upload.
- **iOS, queued uploads:** a backup upload queued before `67f49b84789` is re-checked by the queue
  runner (`BackupAttachmentUploadQueueRunner.swift:493`, per the review); not verified.

### Not verified

11. **Almost nothing ran on a device.** Both forks are build-only ([B]), except Android start-up
    and the RAW capture screen on the moto g (see the Android section). Not tested: sending and opening
    a pad message, the locked-phone queue, RAW capture and calibration in the intended set-up
    (the 2026-12-07 moto g run was face up; see the Android section),
    transfers (QR, code, courier, Android hotspot, iOS <-> Android), the verify-code compare,
    push delivery, and notifications. Phase 3 adds more run-time paths that are not tested:
    pad-protected files and long-text carriers between two phones (and iOS <-> Android), the
    streaming receive of a large pad, the automatic `ACK`/`LOW` schedule, "Delete for everyone"
    and view-once removing the pad copies, the text-store sweeps, and the English fallback in a
    non-English locale. Desktop: Electron was never launched, so no hook, panel, device-copy
    receive or `SPLIT` send has run. Gap 5 on the phones (2026-12-07) is build-only too: share
    assignment, the device copy and its compare, the unlink prompt, own-device control transport,
    origin-aware receive and the per-entry `ACK`s have not run.
12. **SPEC 3 carrier spike.** The carrier is decided from source only. What official Android,
    iOS and Desktop show for field 22094, the stub and the `B_*` carrier attachment (with
    `uploadTimestamp`, `e461ada`) has not been seen on a device.
13. **SPEC 6 live push.** The gateway was tested against a mock APNs (HTTP/1.1) and a mock FCM
    and token endpoint only. No Firebase project exists, so Google's real endpoints are not
    tested. The Docker
    image builds (arm64) but has never run. I did not test HTTP/2 with Apple's servers or a real
    MollySocket process. The only deployment is the dry-run push gateway (item 18).
14. **No cryptographer's review** of the crates or the carrier.
15. **Wired transfer (SPEC 5.12) is untested.** No phone has run a transfer over USB-C Ethernet
    adapters or USB tethering. iPhone wired-interface use, Android Ethernet per model, Android
    tethering to an iPhone, and whether each side gets a `169.254` address are unverified
    (research 17 §7).
16. **Optical transfer (SPEC 5.13) never ran on a phone.** Decode rates come from a camera
    simulator on the build Mac with no lens distortion, motion blur, flicker, glare or real
    video encoder. Phone decode time, front-camera focus at box distance, heat over 30-40 min,
    and the 105-140 KiB/s estimate are unverified (research 19 §8).
17. **Re-pairing (SPEC 5.14) ran only in tests.** Over localhost TCP, through the FFI objects and
    at the optical message level; never between two phones. Its security claim (256-bit PQ
    confidentiality, Wegman-Carter authentication of the new pad) has had no cryptographer's
    review.

### Only Andrew can do

These block a real test or a release. Each has a `TODO(andrew)` config point in the code.

15. **Apple team and identifiers.** An Apple Developer team id (`Config/Project.xcconfig`, set
    `DEVELOPMENT_TEAM` in `Config/User.xcconfig`). Register the bundle ids `chat.vernam.signal`,
    `chat.vernam.signal.SignalNSE`, `chat.vernam.signal.shareextension`, the App Group
    `group.chat.vernam.signal.group`, the keychain group, and the Hotspot Configuration capability
    on the App ID (`VernamScanViewController.swift`). The prefix is decided: Andrew chose
    `chat.vernam` on 2026-12-10, matching `vernam.chat` and reversing research 16 decision 1
    (keep `im.vernam`); the ids above already use it (changed 2026-12-10: prefix im.vernam -> chat.vernam).
16. **APNs key.** Create the APNs `.p8` auth key for that team. Put its key id, team id and the
    topic `chat.vernam.signal` in the gateway config (`allowed_topics`) and in
    `VernamPushConfig.swift` (gateway URL, topic, `VERNAM_APNS_ENVIRONMENT`).
17. **Signing.** iOS: signing certificates and provisioning profiles for the app and both
    extensions (and TestFlight, if wanted). Android: a release keystore for the Vernam APK.
18. **Hosted server (domain done).** The project domain is `vernam.chat` (bought 2026-12-09;
    `usevernam.com`, bought 2026-12-06, is retired and redirects). The landing site is in the
    site repository. **Push-gateway deployed 2026-12-10, dry-run**
    (`deploy/cloudflare/`): one Cloudflare Worker with one always-on Container (`lite`),
    `https://push.vernam.chat` (push-gateway at the deployed commit, `GET /source`). Its database
    survives restarts as an age-encrypted snapshot in R2 (`containers/persist.sh`). The live test
    (`deploy/cloudflare/livetest`, requests built by `crates/vernam-push`) passed 18 of 18 on
    2026-12-11.
    **Decision (Andrew, 2026-12-11): Vernam does not offer a hosted MollySocket.** Reason: it
    would hold every user's Signal linked-device credentials, which can delete the account,
    change the recovery key and remove the registration lock; and Cloudflare ends TLS, so it would
    see them too. The push-gateway stays. A user may still point the app at a MollySocket they
    host themselves. A hosted MollySocket ran at `molly.vernam.chat` from 2026-12-10 to
    2026-12-11; its container, custom domain, Durable Object class, R2 snapshot and VAPID secret
    were deleted. This reverses the hosted mode of SPEC-v0 section 6 and research 15.
    Still needed: the APNs key (item 16) and a Firebase project for real wakes (until then the
    gateway contacts neither), then `GATEWAY_LIVE` (Android `VernamPush.kt`) and `gatewayLive`
    (iOS `VernamPushConfig.swift`), and `SELF_HOST_GUIDE_URL`.
19. **Public source and distribution.** A public Vernam repository and, if wanted, a Vernam
    F-Droid repo (`FDROID_UPDATE_URL`, `MANAGE_MOLLY_UPDATES`). Support email and site links are
    still `vernam.invalid` placeholders (Android `app/src/vernamBrand/res/values/strings_vernam.xml`
    via `vernam/scripts/rebrand-strings.py`). They can move to `vernam.chat` once Andrew picks
    the support address and the public repo URL.
20. **Signal accounts for testing.** Two phone numbers that can register with Signal, one per
    test phone. No agent registers with the real Signal servers.
21. **Real devices.** A real iPhone and a real Android phone with RAW camera support, to install
    the signed builds and run the device tests in "Next".
22. **Final artwork.** The app icon for both forks (placeholders now).

## Next

1. **Andrew: items 15-21** (Apple team, bundle ids, App Group, APNs `.p8`, signing, Android
   keystore, a hosted server under `vernam.chat`, two test numbers, two phones).
2. **Carrier spike on devices.** Send one pad message from each fork. Record what the peer's
   official Android, iOS and Desktop show. Confirm or change `docs/carrier-decision.md`.
3. **Device test pass, both forks.** Pad creation from the camera (calibrate, grade 0 report),
   a transfer each way (QR, code, courier, and the Android hotspot to an iPhone), the
   verify-code compare, send and open with the phone locked and unlocked, retire, and push
   wake-up through own MollySocket. Phase 3 paths: a pad file and a long text each way
   (including a file at the 16 MiB limit), "Delete for everyone" on a pad text and a pad file,
   and the automatic launch `ACK`.
4. **Run the gateway image** locally against a mock, then with the real `.p8` in APNs sandbox,
   once item 16 exists. Build it for `linux/amd64` if the host is x86.
5. **Streaming sender source** (gap 8) for pads above phone RAM.
6. **Pad UI translations** (gap 10), or a recorded decision to ship English only in v0.
7. **Device test of `SPLIT`** (gap 5; the phone side is in code since 2026-12-07): phone ->
   Desktop copy by QR, code and courier, a Desktop send, an unlink, and a retire seen on Desktop.
   Fix the iOS revoke of an undownloaded carrier file, and choose one copy-mismatch behaviour.
8. **Desktop controls** (`ACK`, `LOW`, `RELEASE`) and an x64 addon build.
9. **Audit follow-ups** ("Audit 2026-12-07"): stop the false `ACK` burn (a per-party `RES` receive
   epoch, and ignore an `ACK` above the cursor in a lane with less than `n_min` left); expose
   `handoff_counter_id` and forget it on shred on all three platforms, plus a Desktop
   `forgetCounter`; a `burned` accessor in the FFI; the Desktop sweep race and registry reset; then
   the low-verdict audit items. (The rollback prompt, the Android quote thumbnail and the
   choose-after-media paths are done in code, 2026-12-07.)
10. **Cryptographer's review** of `vernam-otp`, `vernam-transfer` and the carrier.
11. **Optical device test** (gap 13, research 19 §7): a minimal capture-and-show screen in each
    app, then iPhone to iPhone in a box with a 16 MiB pad; measure decode rate, frames lost, fps,
    heat and time; tune `side_px`, the display rate and the ACK path from the numbers.

Done in phase 3 (were Next 4, 5, 6 and 8): the `B_*` file carrier in both forks, pad text out of
Signal's database, automatic controls on Android, and both forks on the new bindings (Android pin
`e461ada`, iOS `e042b32`) with the `*Observed` streaming receive.
