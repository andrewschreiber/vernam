# vernam-ffi

The one native library that the Vernam forks load. It uses UniFFI 0.31 in proc-macro style (no
UDL). It wraps `vernam-otp` (pads), `camera-entropy` (the camera TRNG) and `vernam-transfer` (pad
transfer) in one small API. `vernam-otp` and `camera-entropy` are their own repositories, checked
out beside this one (`docs/STATUS.md`). The API is for Kotlin (Molly fork) and Swift
(Signal-iOS fork). Nothing here has had a cryptographer's review.

Every call blocks. Call it from a background thread, never from the UI thread. The objects are
thread-safe, and calls on one object run one at a time.

## API

| Item | Use |
|---|---|
| `KeyVault` (foreign trait) | The app implements it: Android Keystore in Kotlin, Keychain in Swift. `newWrapKey() -> WrapKey{id, key}`, `load(id)`, `destroy(id)`, `readCounter(padId)`, `advanceCounter(padId, value)`. SPEC-v0 2.3. |
| `VernamPad.open(dir, vault)` / `VernamPad.create(dir, padId, source, myIdentity, peerIdentity, vault)` | Open a stored pad, or make one from a `PadSource`. The transfer functions call `create` for you. One handle per pad directory, across processes: a second open while one is held fails with `PadError.PadBusy` (nothing changed; retry after the other handle is closed). |
| `pad.encryptText` / `encryptAttachment` / `decrypt` | SPEC-v0 2.6 / 2.7 / 2.9. `decrypt` returns `DecryptedMessage.Text`, `.Attachment` or `.Control{message, rollbackDetected}`. |
| `pad.encryptFile(inputPath, outputPath, contentType, fileName) -> SealedFile` / `pad.decryptFile(inputPath, outputPath) -> OpenedFile` | Pad-protected files (SPEC-v0 2.9) for the `B_*` carrier: path to path, one 64 KiB unit at a time, at most 16 MiB, written through `<outputPath>.part`. `SealedFile{envelopeLen, protection, entropyGrade, carrier}`, `OpenedFile{contentType, fileName, len, protection, entropyGrade}`. Spec note 14. |
| `pad.decryptKept(envelope, keeper: DecryptKeeper)` / `pad.decryptFileKept(inputPath, outputPath, keeper: FileKeeper)` | Crash-safe receive: `keeper.keep(...)` gets the opened message (or the file, already fsynced and renamed into place) before the pad range is marked consumed. Return `true` once it is stored; `false` leaves the state unchanged and fails with `Io`. Spec note 16. |
| `carrierAttachment() -> CarrierAttachment{contentType, fileName}` | `application/vnd.vernam.otp` / `vernam.bin` (SPEC-v0 3). |
| `pad.lowStatus()` / `controlsPending()` / `takeDueControls()` | Automatic control policy: `LowStatus{region, remaining, capacity, messagesLeft, low, due}` per own region; `controlsPending()` is true when a queued control or a `LOW` is due; `takeDueControls()` returns the queued envelopes, then a `LOW` per due region. Policy: `vernam-otp` README, Spec note 28. |
| `pad.encryptAck` / `encryptSlabAck` / `encryptLow` / `giftSlab` / `takePendingControls` / `retire` / `shred` | Control messages (SPEC-v0 2.8) and shredding. |
| `pad.info()` / `budget()` / `recommendAttachmentMode(len)` | Role, grade, rollback flag, and bytes and messages left per region. |
| `envelopePadTag(envelope)` / `padTagFor(padId)` | Route an incoming envelope to its pad. |
| `PadSource.fromBytes(data, grade)` / `PadSource.csprng(len)` / `collector.takePadSource(len, mix)` | The bytes for a new pad. A source is used once and is zeroized. |
| `Calibrator(config)` → `addFrame(level, frame)` → `finish()` | Calibration from bursts at 3 or more brightness levels (SPEC-v0 4). |
| `EntropyCalibration.fromBytes` / `toBytes` / `summary()` | Store a calibration (`VCAL2`) and show what it found. A `VCAL1` one returns `StaleCalibration`: calibrate again. |
| `EntropyCollector(calibration, epsLog2, ledgerPath, maxBufferedBytes)` → `feed(frame)`, `report()`, `drainEvents()`, `resetHalt()`, `pullBytes(max)`, `takePadSource(len, mixWithCsprng)` | The live generator. |
| `TransferListener.bind("0.0.0.0:0")` → `port()`, `receiveQr(pairing, ...)`, `receiveCode(code, ...)`, `cancel()` | The receiver side over TCP. The pad streams into its directory (no pad in RAM). |
| `receiveQrObserved` / `receiveCodeObserved` / `readCourierObserved(..., observer)` | The same with a `TransferObserver`: `onHeader(IncomingPad{totalLen, padId, created, entropyGrade}) -> Bool` before any pad byte is stored (false refuses: `Cancelled`), then `onProgress`. |
| `ReceiverPairing(hints)` → `qrText()`, `toBytes()`, `fromBytes()`, `isSpent()` | The receiver's QR pairing (SPEC-v0 5). |
| `sendPadQr(qrText, source, setup, options, vault, progress)` / `sendPadCode(code, hints, ...)` / `generatePairingCode()` | The sender side over TCP. |
| `PadSetup.existingPad: VernamPad?` (default `null` / `nil`) | **Re-pairing** (SPEC-v0 5.14, added 2026-12-10): an open pad this device already shares with the other device, for the same two identity keys. Set it on **both** sides of a top-up (TCP QR or code, optical) or of a device copy (the new device passes its old copy; the primary passes `existingPad` to `sendDevice*`). The transfer burns one control block (about 96 bytes) of that pad on each side, success or failure: 32 bytes join the session key (a recording is safe without them, 256-bit and quantum-safe), and a one-time MAC key authenticates the new pad (Wegman-Carter Poly1305). One side alone, another pad, or used bytes fail with `TransferError.ExistingPad` before anything is installed. Not for the courier. |
| `writeCourier(path, qrText, ...)` / `readCourier(path, pairing, ...)` | The `*.vpadx` courier file. |
| `TransferOptions.maxPadLen` | The largest pad a receiver accepts. Default 8 GiB (disk, not RAM). |
| `PendingPad` → `verify()`, `confirm()`, `discard()` | The result of every transfer: see "Install rule" below. |
| `TransferProgress` (callback interface) | `onProgress(done, total) -> Bool`. It is called after each 1 MiB chunk. Return false to cancel. |
| `OpticalSender(source, setup, targetFrames)` → `nextFrame(sidePx) -> OpticalImage`, `onCameraFrame(OpticalCameraFrame) -> Bool`, `onLinkMessage(bytes) -> Bool`, `status() -> OpticalStatus`, `finish(vault) -> PendingPad` | Optical transfer, screen to camera (SPEC-v0 5.13, research 19). `targetFrames >= opticalMinFrames()` (16 MiB); the source holds at least `opticalSourceBytes(targetFrames)` (missed frames are discarded, so it holds a quarter more than the pad). `OpticalImage{width, height, rgba}`: show it on black at full brightness, scaled only by an integer, nearest-neighbour. |
| `OpticalReceiver(setup, maxPadLen, vault)` → `onCameraFrame(frame) -> Bool`, `controlFrame(sidePx) -> OpticalImage?`, `controlMessage() -> bytes?`, `incoming() -> IncomingPad?`, `status()`, `finish() -> PendingPad` | The receiving phone. Show `controlFrame` (the sender's camera reads it), or send `controlMessage` over a local link: either holds frame indexes, never pad bytes. Each call commits an acknowledgement, so show or send every result. The pad streams into `setup.dir` as frames are confirmed. Wrong peer: `IdentityMismatch`. |
| `OpticalCameraFrame{width, height, format, plane0, stride0, plane1, plane2, uvStride, uvPixelStride, fullRange}` / `opticalDecode(frame)` / `opticalFrameBytes()` | `format`: `Rgb`, `Rgba`, `Bgra` (iOS `32BGRA`), `Yuv420Planar` (Android `YUV_420_888`: U and V planes with their pixel stride), `Nv12` (iOS `420f`), `Nv21`. `opticalDecode` is for an aiming indicator. |
| `pad.decryptFrom(envelope, fromOwnDevice) -> OpenedMessage{message, ownParty, senderDevice}` / `decryptFromKept(envelope, fromOwnDevice, keeper)` / `decryptFileFromKept(inputPath, outputPath, fromOwnDevice, keeper)` | Linked devices (SPEC-v0 2.10, added 2026-12-07). `fromOwnDevice` = Signal says the envelope came from this user's own account (a sent transcript of another linked device). `OpenedFile` also carries `ownParty` and `senderDevice`. |
| `pad.addDevice(sharePercent) -> UInt32` / `revokeDevice(device) -> [envelope]` / `release() -> envelope` / `deviceInfo() -> DeviceInfo{device, assignments, linked}` / `encryptAcks() -> [envelope]` | The primary assigns a linked device a share (1-90 %) of its remaining `T`, `B`, `C` pad (queued `SPLIT`: send `takePendingControls()`), unlinks it, or a linked device releases its share. `PadInfo.device`: 0 = primary. `encryptAcks` sends one `ACK` per peer entry. `PadError.Revoked`: an envelope from a revoked device. |
| `sendDeviceQr(qrText, pad, device, myIdentity, peerIdentity, options, progress, existingPad = null)` / `sendDeviceCode(code, hints, ..., existingPad = null)` / `writeDeviceCourier(path, qrText, ...) -> VerifyCode` | The primary copies its pad and state to linked device `device` (metadata `VMD1`). Once per device number: after a failure, `revokeDevice(device)` and `addDevice` again. `existingPad`: re-pairing with a pad the new device already holds (often `pad` itself). |
| `listener.receiveDeviceQr(pairing, setup, options, vault, observer)` / `receiveDeviceCode(code, ...)` / `readDeviceCourier(path, pairing, ...) -> PendingPad` | The new linked device receives its copy. `setup.myIdentity` is this account's key (the same as the phone's), `setup.peerIdentity` the peer's. The verify-code compare and `confirm()` apply. |
| `PushMachine(stateJson)` → `handle(PushEvent) -> PushAction`, `recordHostedConsent(now)`, `state() -> PushState`, `stateJson()`, `isBusy()` | Push (SPEC-v0 6, research 15), over `vernam-push`: the one push contract for both apps. No I/O. The app sends each `PushAction.Http{request}` (no redirects, no cookies), creates or removes the MollySocket linked device for `LinkDevice` / `UnlinkDevice` with libsignal, and feeds the outcome back (`HttpResponse`, `HttpFailed`, `DeviceLinked{MollySocketCredentials}`, `DeviceLinkFailed`, `DeviceUnlinked`, `DeviceUnlinkFailed`). Save `stateJson()` after every call: it holds the device password, so Keychain or encrypted storage only. Triggers: `Enable{PushTarget, now}`, `Sync{PushProvider, now}`, `Disable`. `PushProvider` = `Apns{token, topic, environment}`, `Fcm{token, appId}` or `UnifiedPush{endpoint}`. The run is in `crates/vernam-push/README.md`. |
| `hostedConsentText()` / `hostedConsentSha256()` | `deploy/hosted/CONSENT.md`, byte for byte. Retired 2026-12-11: Vernam runs no hosted MollySocket, so no app shows it. |
| `pushParseServerUrl(text, allowInsecureLocalhost)` / `pushIsHosted(url, hostedUrl)` / `pushIsPlaceholder(url)` / `mollysocketLink(url, vapid)` / `parseMollysocketLink(text) -> MollySocketLink?` / `pushErrorMessage(PushError)` / `pushCheckIntervalSecs()` | URL checks, the `mollysocket://link` QR, the error text to show. |
| `gatewayRegisterRequest` / `parseGatewayRegister` / `gatewayDeleteRequest` / `parseGatewayDelete` / `mollysocketDiscoverRequest` / `parseMollysocketDiscover` / `mollysocketConnectionRequest` / `parseMollysocketStatus` | Each request on its own, for tests and one-off screens. `PushMachine` uses the same functions. |
| Errors | `PadError`, `EntropyError`, `TransferError`, `VaultError`, `PushError`, `PushInputError`. These are typed enums: sealed exception classes in Kotlin, `Error` enums in Swift. |

`CameraFrame` carries 16-bit little-endian samples as bytes with a `rowStride`. Pass Android's
`Image.planes[0]` buffer and `rowStride` as they are. On iOS, use `CVPixelBufferGetBytesPerRowOfPlane`.
Frames stay in memory. Never write them to disk.

### Install rule

Each transfer returns a `PendingPad` on both devices. The pad files are already in the pad
directory. Show `verify().words` (or `.digits`) on both screens. Call `confirm()` only when both
devices finished without an error and the users say that the codes match. In every other case,
call `discard()`. If the app crashes before `confirm()`, it must treat that directory as
unconfirmed: open it and `shred()` it. The library does not record the confirmation.

### Platform notes

- **Kotlin:** `chat.vernam.ffi` (`bindings/kotlin/chat/vernam/ffi/vernam_ffi.kt`; changed 2026-12-10: prefix im.vernam -> chat.vernam). It needs
  `net.java.dev.jna:jna:<v>@aar` and loads `libvernam_ffi.so` from `jniLibs`.
- **Swift:** module `VernamFfi` (`bindings/swift/VernamFfi.swift`) over the C module
  `VernamFfiFFI` in `VernamFfi.xcframework`. A Swift `KeyVault` must be `Sendable`, so guard its
  state with a lock. Keychain calls are thread-safe.
- `KeyVault` methods run on the thread that called into the library. A method that throws
  anything other than `VaultError` becomes `VaultError.Failed`.

## Building

```sh
crates/vernam-ffi/scripts/build-android.sh   # jniLibs/<abi>/libvernam_ffi.so + Kotlin
crates/vernam-ffi/scripts/build-ios.sh       # VernamFfi.xcframework + Swift
```

- **Android:** the script uses `cargo ndk` when it is installed. Otherwise it uses the NDK
  (`ANDROID_NDK_HOME`, default `~/Library/Android/sdk/ndk/27.0.12077973`) with `cargo rustc
  --target <triple> --crate-type cdylib`, the NDK clang as the linker, and `llvm-strip --strip-debug`.
  The ABIs are arm64-v8a, armeabi-v7a and x86_64, at API 27 (Molly's minSdk). It links with
  `-z max-page-size=16384` for 16 KB-page devices. Set `VERNAM_JNILIBS=<fork>/vernam/src/main/jniLibs`
  to write straight into the fork.
- **iOS:** the script builds a `staticlib` for `aarch64-apple-ios`, `aarch64-apple-ios-sim` and
  `x86_64-apple-ios` (the x86_64 slice is skipped if its target is missing or if `VERNAM_IOS_X86_SIM=0`),
  then runs `lipo` on the simulator slices. The headers go in `Headers/VernamFfiFFI/` (with
  `module.modulemap`), so they do not collide with other xcframeworks. The script then runs
  `xcodebuild -create-xcframework` and typechecks the Swift bindings against the simulator SDK
  with `-swift-version 5 -warnings-as-errors`. `DEVELOPER_DIR` defaults to
  `/Applications/Xcode.app/Contents/Developer` (Xcode 26.2), and `IPHONEOS_DEPLOYMENT_TARGET`
  defaults to 15.0. It boots no simulator.
- **Bindings:** library-mode `uniffi-bindgen` runs from this crate's own binary target
  (`cargo run -p vernam-ffi --features bindgen --bin uniffi-bindgen -- generate <lib> --language ...`).
  The `bindgen` feature keeps UniFFI's CLI out of the mobile builds. The generated `bindings/kotlin`
  and `bindings/swift` files are committed. The `.so` files and the xcframework are gitignored
  build outputs.

### Results (2026-12-06, the build Mac, `nice -n 10`, warm cache)

| Script | Result |
|---|---|
| `build-android.sh` (no cargo-ndk, NDK 27.0.12077973) | exit 0, 39-54 s. `libvernam_ffi.so` sizes: arm64-v8a 1.38 MB, armeabi-v7a 1.04 MB, x86_64 1.46 MB. Every ABI has LOAD alignment `0x4000`, depends only on `libc`, `libm` and `libdl`, and exports 147 `uniffi_vernam_ffi_*` symbols. Kotlin: one file, 297 KB. |
| `build-ios.sh` (Xcode 26.2, 17C52) | exit 0, 56 s. `ios-arm64/libvernam_ffi.a` 7.1 MB, `ios-arm64_x86_64-simulator/libvernam_ffi.a` 14.3 MB (`x86_64 arm64`). The Swift typecheck (Swift 5, warnings as errors) passed. |

Extra checks, run by hand and not part of the scripts:
- The generated Swift typechecks in Swift 6 mode with 0 errors.
- A Swift program that implements `KeyVault` and calls `generatePairingCode`, `VernamPad.open`
  (`PadError.NoState`), `PadSource.csprng` and `TransferOptions()` compiled and **ran** on macOS
  against the host dylib.
- The same program **linked** against both xcframework slices (arm64 iPhoneOS and arm64
  simulator). I did not run it on a device or a simulator.
- **I did not compile the Kotlin bindings.** There is no `kotlinc` on this box, and I did not run
  the fork's Gradle build.

## Tests

`cargo test -p vernam-ffi` runs 4 integration tests through the exported API, with `KeyVault` and
`TransferProgress` implemented in Rust as the apps implement them. They take about 13-19 s in a
debug build.
- **End to end:** QR pairing over localhost TCP with a 16 MiB pad. Both verify codes are equal and
  both sides confirm. Then: text A→B, a replay that is refused, an attachment B→A, an ACK, the
  budget, a pad-protected file path to path (a tampered copy fails with nothing written, the
  real one opens with its type and name, a second open is `Replay`), no controls due on a fresh
  pad, a reopen from disk, and `shred`.
- **Courier:** metadata that names another peer is refused with `IdentityMismatch` and no pad is
  written. A pad larger than `maxPadLen` is refused with `PadTooLarge`. An observer sees the size
  and pad id first and refuses (`Cancelled`, nothing on disk). The correct read gives the same
  verify code, and `discard` shreds the pad.
- **Failed auth (the sender scanned another pairing's QR):** `Auth` on the sender. The local pad is
  shredded, and the source is still whole for a retry.
- **Entropy:** calibrate and collect through `CameraFrame` with padded rows, a frame that is too
  short (`Frame`), `NotEnoughBytes`, and a grade-0 `PadSource`.

`tests/optical.rs` (added 2026-12-09) drives `OpticalSender` and `OpticalReceiver` with the shown
frames as BGRA camera frames, ACKs alternating between the receiver's screen and the link:
pairing, metadata and the first confirmed frames (2-3 s); a receiver set up for another peer
(`IdentityMismatch`); a short source and a malformed NV12 frame. The whole 16 MiB minimum pad
with a fifth of the frames dropped is `--ignored` (about 2 min in a debug build; it passed on
2026-12-09, both `PendingPad`s with the same verify code).

`tests/repair.rs` (added 2026-12-10, SPEC-v0 5.14) runs re-pairing through the exported API: TCP
top-ups in QR and code mode with the control-region budget on both sides 64 keystream bytes lower
after each; a top-up the receiver refuses at the header still burns the bytes on both sides; one
side without the existing pad, another pad between the same identities (`another pad`), and an
existing pad of the wrong role all fail with `ExistingPad` and install nothing; a first meeting is
unchanged; a linked device re-linked with its old copy as the existing pad, and a new device with
no copy refused; an optical top-up reaches streaming with both sides burned, and an optical
receiver without the existing pad fails at META.

## Spec notes

Each item is a choice where SPEC-v0 was silent or did not fit the FFI. SPEC-v0.md is unchanged.

1. **Pad metadata in the transfer.** SPEC-v0 5 does not say how the pad id and grade travel.
   `vernam-transfer`'s authenticated `meta` blob carries `"VMT1" || pad_id[16] || created u64 ||
   entropy_grade u8 || chunk_size u32 (= 65536) || sender_identity[33] || receiver_identity[33]`
   (99 bytes, little-endian). The sender picks `pad_id` from the OS CSPRNG. Both sides store the
   sender's `created`.
2. **The receiver checks both identity keys** in that metadata against its own setup, and refuses
   a mismatch (`IdentityMismatch`) before it writes anything. A receiver set up with the wrong peer
   could otherwise take the same role as the sender, and the result would be a two-time pad.
3. **The receiver streams the pad into its directory** (changed 2026-12-06; before, the whole pad
   was held in RAM). `vernam-transfer`'s header callback runs after the first chunk authenticated;
   it checks `maxPadLen` (default now 8 GiB), the metadata and both identity keys, asks the
   observer, then starts a `vernam_otp::PadWriter`, which seals each 64 KiB chunk as it arrives.
   The pad state is written only after the final frame proved the stream complete; on any error
   the files are removed and no wrap key was made. Memory use is about two chunks. The sender
   still holds its `PadSource` in memory (open issues).
4. **Verify before use.** SPEC-v0 5 says that both screens show the code. The FFI enforces the
   step with `PendingPad`: no `VernamPad` exists until `confirm()`.
5. **Source reuse.** A transfer that fails before it reads any pad byte (no route, wrong QR, wrong
   code, all before the receiver's READY) gives the bytes back to the `PadSource`. After any byte
   was read, the source stays spent, so the same bytes never go into a second session.
6. **The sender's local pad** is written before any pad byte is sent, so a bad identity or a full
   disk fails before anything leaves the device. It is shredded if the transfer then fails.
7. **Grade from the collector.** `takePadSource(len, false)` gives grade 0 only when the session's
   report says grade 0 (no health failure). Otherwise it fails with `NotGradeZero`. With
   `mixWithCsprng = true`, the bytes are XORed with OS CSPRNG output and the pad is grade 1
   (SPEC-v0 4: "mixing with CSPRNG output gives grade 1").
8. **Chunk size** through the FFI is always 65536 (the v0 value).
9. **`create` refuses a directory that already holds a pad.** Writing over a live pad would replace
   its file under its old keys.
10. **Text is a `String`.** Invalid UTF-8 from a peer is decoded with U+FFFD replacement characters.
11. **`KeyVault` is a `with_foreign` trait** (Rust sees `Arc<dyn KeyVault>`), not a
    `callback_interface`, so Rust tests can implement it. Kotlin and Swift see an ordinary
    interface or protocol. The bridge refuses a wrap key that is not 32 bytes, or that has an empty
    id. It moves the bytes into `vernam_otp::WrapKey`, which zeroizes them on drop.
12. **Frames are bytes**, not lists of `u16`. A list would box every sample in Kotlin. Rows may be
    padded (`rowStride`), and the last row may omit its padding.
13. **`TransferListener.cancel()` is final.** Waiting polls `accept` every 50 ms, and a running
    transfer stops at the next chunk. A connection that fails during accept (a stray LAN client)
    does not end the wait.
14. **Pad-protected file framing.** SPEC-v0 2.9 says "whole file"; the carrier attachment hides the
    real type and name, so the `B_*` content of `encryptFile` is `"VFM1" || ct_len u8 ||
    content_type || name_len u8 || file_name || file bytes` (each string at most 255 bytes of
    UTF-8). `decryptFile` requires it: content without it is consumed and reported as `Dropped`.
    `encryptAttachment` (bytes in memory) stays unframed, so pair `encryptFile` with `decryptFile`.
    v0 refuses a file over 16 MiB (`MessageTooLarge`). `decryptFile` checks the MAC in a first pass
    that writes nothing, then writes and re-checks it; the output goes through `.part` and is
    removed on any error. SPEC-v0 2.9 should adopt the framing.
15. **Receiver observer.** The old `receiveQr`/`receiveCode`/`readCourier` keep their signatures and
    accept every pad that passes the checks. The `*Observed` forms add `onHeader`; a new method on
    `TransferProgress` would have broken every existing implementation in the forks.
16. **Keep before consume** (2026-12-06, iOS STATUS gap 4). `decrypt` commits the consumption
    (chunk punctured, state written) before it returns, so an app killed before its own write
    lost the message (`Replay` on the next run). `decryptKept` / `decryptFileKept` call the
    keeper first: a kill after `keep` and before the state write leaves the range unconsumed and
    the next call opens it again, so `keep` must be idempotent (iOS keys its copy by message id
    and envelope id `pad_tag`/region/counter). `keep` is not called for `Dropped` content. It is
    called for a control too (return `true`: the control is applied with the state write). Once a file
    keeper returned `true`, the output is the app's even if the state write then fails;
    `decryptFile` keeps its old contract (no output on any error).

## Open issues

- **I did not compile the Kotlin bindings.** The Swift bindings were compiled, run on macOS, and
  linked for iOS, but were not run on a device or a simulator.
- **The sender still holds the pad in RAM.** `PadSource` (from the collector, `fromBytes` or
  `csprng`) is a memory buffer, so the sender of a large pad needs that much free RAM. The
  receiver streams (spec note 3). A streaming sender needs a file- or collector-backed source.
- **Zeroize stops at the FFI boundary.** UniFFI copies arguments and results through `RustBuffer`s
  and frees them without wiping. Kotlin `ByteArray`/`String` and Swift `Data`/`String` cannot be
  reliably wiped. This covers wrap keys from the vault, message text, attachments, `pullBytes`
  output, and `ReceiverPairing.toBytes()`. Pad bytes from `takePadSource` and from transfers never
  leave Rust memory.
- **Unconfirmed pads after a crash** are the app's job (see "Install rule").
- **The Calibrator keeps every calibration frame in memory** until `finish()`. Use a crop: 16 full
  12 MP frames at each of 4 levels would take about 1.5 GB.
- **The iOS link risk is not tested in the fork:** this would be a fourth Rust staticlib next to
  libsignal, RingRTC and MobileCoin (`docs/integration/ios.md` 9.2).
- **NDK version:** the script uses NDK 27.0.12077973 (the installed one). Molly pins
  28.0.13004108. The fork must also add JNA to Gradle dependency verification
  (`docs/integration/android.md` 7).
- **No async API.** Every call blocks its thread, including a `receiveQr` that waits up to
  `acceptTimeoutMs` (default 5 min). Use `cancel()` to stop it.
