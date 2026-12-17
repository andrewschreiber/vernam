# 19. Optical codec and session: design and first results (2026-12-09)

Scope: the design of `crates/vernam-optical` (screen-to-camera pad transfer, SPEC-v0 5.13) and
its FFI (`crates/vernam-ffi/src/optical.rs`). This follows research 18, which recommended a
cimbar-class code for **text-sized pads of 16-256 MiB**, on every phone pair, iPhone to iPhone
included.

**No phone ran this code.** Every decode figure below comes from a camera simulator on the build
Mac (`crates/vernam-optical/tests/common/mod.rs`). The simulator is my own model of a phone
camera; it is not calibrated against a real phone. Nothing here has had a cryptographer's review.

Evidence tags: **[M]** measured here (command given). **[U]** UNVERIFIED: an estimate or a
reason. **[R]** read in this repo or in research 18.

---

## 1. Bottom line

- **The code works in simulation.** A 120 x 120 tile data frame carries **8 530 pad bytes**. It
  decodes 6 of 6 frames at baseline and over most of an impairment grid: tilt to 40°, any
  rotation, Gaussian blur to σ 1.6 px, noise to σ 16, JPEG-like q50, YUV 4:2:0, moiré at 860 px,
  crosstalk, white balance, exposure and vignetting [M, §5.1].
- **No decoder output was ever wrong.** A frame that fails is refused (`None`), never decoded to
  wrong bytes, over every grid cell and every torn frame [M]. On top of that, every message is
  AEAD-sealed, so a wrong decode would also fail authentication.
- **Decode costs 28-36 ms per frame on one M1 Max core** (release, `nice -n 19`, box load 9-23)
  [M, §5.2]. A phone core is perhaps 1.5-2x slower [U]; two decode threads keep up with 30 fps.
- **Expected throughput: about 105-140 KiB/s** at 15-20 displayed frames per second with about
  15 % frame loss [U, from M]. **16 MiB in about 2-3 min, 64 MiB in about 8-10 min, 256 MiB in
  about 30-40 min.** That is near research 18's best measured cimbar figures (80-106 KB/s) [R].
- **End to end, 3 MiB moved through simulated camera images with 15 % random frame drops**, and
  both sides held the same pad [M, §5.3]. Through the FFI objects, the 16 MiB minimum pad gave
  two `PendingPad`s with the same verify code [M].
- **What is left is the apps and a device test** (§7): camera at fixed focus and exposure, the
  sender's screen at full brightness at a stable frame rate, the UI, and a box or jig.

---

## 2. Decisions

### 2.1 Clean-room, not a libcimbar port

- **Decision: a clean-room code, cimbar-class but not cimbar-compatible.**
- libcimbar is MPL-2.0 C++ with OpenCV, and wirehair (BSD) for the fountain code [R]. A port means
  either a C++ dependency (the safe-Rust rule forbids `extern "C"`) or a line-by-line Rust
  translation that still carries its design choices, which we do not need.
- Cimbar is one-way: the sender loops a fountain-coded file [R]. We have a back channel (§2.4), so
  no fountain code is needed: a missed frame is simply skipped by both sides, because pad bytes
  are random and need no particular content.
- Compatibility with cimbar's app has no value here: the payload is sealed and Vernam-specific.
- No libcimbar code was copied or translated. The crate follows research 18's description (tile
  = symbol shape + colour, 6 bits per tile, Reed-Solomon, anchors) and standard methods
  (QR-style finder patterns, homography, Reed-Solomon with Berlekamp-Massey).

### 2.2 Frame geometry

- **A square grid of tiles on a black margin of 2 tiles.** Each corner holds a 7 x 7 **anchor**
  (white ring, black ring, white 3 x 3 core: a 1:1:3:1:1 run pattern on every line through its
  centre, as a QR finder) and a black separator, so each 8 x 8 corner block is reserved. Four
  anchors give a homography directly; the anchors' spacing in modules gives the grid size, so one
  decoder reads both geometries.
- **24 pilot tiles** (6 per corner) have fixed symbols. They fix the orientation (the 8 rotations
  and mirrors; under every wrong one at most 10 of 24 pilots match, test
  `pilots_identify_the_orientation`) and seed the colour classes.
- **A data tile carries 6 bits:** 4 quadrant brightness bits (each quadrant at full or 77/256 of
  the tile's colour) and 2 Gray-coded hue bits (red 00, yellow 01, green 11, blue 10, so the
  likely hue confusion, a neighbour on the hue circle, costs one bit). Quadrants instead of
  cimbar's 16 symbol shapes: a quadrant is a 2 x 2 sample grid, the simplest shape a blurred
  camera can still split, and its bits are independent [U].
- **Two geometries:**

  | Geometry | Grid | Data tiles | RS parity per codeword | Message bytes | Use |
  |---|---|---|---|---|---|
  | `DATA` | 120 | 14 120 | 48 | 8 574 (8 530 pad bytes) | sender's frames |
  | `CONTROL` | 32 | 744 | 64 | 366 | receiver's ACK frames; pairing; hello |

- A data frame at 7 px per tile is 868 px square: it fits a phone screen's width (1080-1290 px)
  with room to spare [U]. The tile size is the app's choice (`side_px`).

### 2.3 Error correction

- **Reed-Solomon over GF(256)** (polynomial 0x11d), written here (`src/rs.rs`, about 200 lines):
  systematic encoding, errors-only decoding (Berlekamp-Massey, Chien, Forney), and a syndrome
  recheck after correction.
- Codewords of up to 255 bytes, 48 parity bytes in a data frame (corrects 24 byte errors per
  codeword, about 9.5 %). The control frame uses 64 parity bytes: it is small and must survive.
- **Interleaving:** codeword bytes are spread round-robin over the whole frame, so a smear, a tear
  band or a glare patch spreads over many codewords. A fixed xorshift keystream whitens the bytes,
  so all-zero or repeated content does not draw patterns.
- **A frame decodes only if every codeword corrects.** Then it is a whole message or nothing. A
  miscorrection (a decode to a wrong codeword) is possible in principle; the AEAD tag (§2.5)
  catches it.
- No erasure decoding, no soft decisions: the measured margin did not need them. They are the
  next step if a device test shows blur limits (§6).

### 2.4 Frame loss and the back channel

- **Data frames are never repeated.** Each carries fresh random pad bytes, sealed. The receiver
  ACKs which frame indexes it decoded: `base`, `end` and a 512-bit bitmap (`ACK_WINDOW`).
- **An ACK commits the receiver.** Every index in `[base, end)` is answered: received or lost.
  A data frame that arrives after an ACK called it lost is dropped. So every ACK the sender ever
  reads agrees with every other one, whichever ones it misses.
- **The pad on both sides is the first `target_frames` frames resolved as received, in index
  order.** Lost frames are discarded by both sides. The sender keeps up to 8 extra frames in
  flight (`slack`), and shows `IDLE` (sealed, carrying the latest index sent) when its window is
  full, so the receiver can close out the last frames.
- **The ACK path is either optical or a local link.** The receiver shows a small `CONTROL`
  frame, which the sender's camera reads; or the app sends the same bytes over Wi-Fi or Bluetooth.
  An ACK holds frame indexes only, sealed with the receiver-to-sender key. **Pad bytes never go
  over a radio.** A radio observer of the ACKs learns the loss pattern and the pad length, not
  any pad byte.
- With phones face to face in a box, both screens and both front cameras face each other, so the
  optical ACK needs no second camera [U]. The local link is the fallback when the front camera
  cannot focus that close.

### 2.5 Pairing and binding

```text
sender screen                         receiver screen (or local link)
PAIR   (clear, checksum)  ---------->
                          <---------  HELLO (y, tag: proves it saw PAIR)
META   (sealed)           ---------->
                          <---------  ACK   (sealed, meta ok)
DATA i (sealed, fresh pad bytes) --->
IDLE   (sealed, when the window is full)
                          <---------  ACK   (sealed: base, end, bitmap of received i)
END    (sealed: frame count, pad hash) ->
                          <---------  DONE  (sealed: the receiver's pad hash)
```

- **PAIR** (a `CONTROL` frame, shown first and again until HELLO arrives): session id, a 32-byte
  secret `S`, the sender's ephemeral X25519 key `e`, the data geometry, `target_frames`, the payload
  length, and a SHA-256 checksum. It is QR-style pairing: whoever sees the sender's screen gets `S`.
- **HELLO**: the receiver's ephemeral key `y` and an XChaCha20-Poly1305 tag under the new
  receiver-to-sender key, which proves it saw PAIR (test `hello_without_the_screen_secret_is_refused`).
- **Keys:** `okm = HKDF-SHA256(salt "vernam-optical-1", ikm = lp(S) || lp(X25519(e, y)), info =
  transcript)`, where the transcript is SHA-256 over PAIR and `y`. 96 bytes: sender-to-receiver
  key, receiver-to-sender key, and a 32-byte binding. Every later message is XChaCha20-Poly1305
  under its direction's key; the nonce is `direction || kind || seq`; the AAD is the transcript
  and the clear header (`kind | version | session | seq | length`).
- **What this protects against:** someone who never saw the sender's screen lacks `S`, so cannot
  read any pad byte or forge any message. Someone who filmed both screens has `S` and both public
  keys, and must break X25519 to read the frames (a quantum computer could; the planned ML-KEM
  hybrid of research 18 §7 is not built). **The information-theoretic claim rests on nobody
  seeing the sender's screen**: hence the box.
- **META** carries the `VMT1` metadata (pad id, created, grade, both identities), as the TCP
  transfer does; the receiver checks the identities before it stores a pad byte
  (`IdentityMismatch`).
- **Final check:** END carries the sender's frame count and SHA-256 over its pad; DONE carries the
  receiver's. A mismatch fails the session on both sides (`Mismatch`). Then both screens show the
  **SPEC-v0 5.8 verify code** (`vernam_transfer::verify_code(pad_hash, binding)`), compared by the
  users before `confirm()`, as in every transfer mode.

### 2.6 The decoder

1. Whiteness plane = min(R, G, B) after a 2 x 2 box filter, at half resolution: only white is
   bright in all three channels, so coloured data tiles vanish and the anchors stand out.
2. Finder: row scans for 1:1:3:1:1 runs at three thresholds between the median and the 99.97th
   percentile, column cross-checks, then each anchor refined at full resolution. A full-resolution
   search is the fallback for a small code.
3. Grid size from the anchor spacing; 8 orientation hypotheses scored by the pilots (at least 18
   of 24, and 4 ahead of the runner-up).
4. White and black references from the anchors. Each tile is sampled at its centre (hue) and its
   four quadrant centres (brightness), each as the mean of 4 bilinear samples at ±0.07 tile, in
   linear light (gamma 2.2).
5. Hue: k-means in rg-chromaticity seeded by the pilots. Brightness: an inter-quadrant equaliser
   `q + α (q - mean of the 4)` against blur, with α chosen per frame from {0, 0.35, 0.7, 1.1} by a
   separation score; then a two-cluster threshold per screen region and per colour.
6. Symbols to codewords, Reed-Solomon, unscramble.

Input: packed RGB, RGBA, BGRA, or YUV 4:2:0 (I420, NV12, NV21, Android `YUV_420_888`, full or
video range), any stride.

### 2.7 Safe Rust and dependencies

- No `unsafe` anywhere (`unsafe_code = "forbid"` in the workspace). No I/O, no clock, no threads in
  the crate; randomness comes in as an argument. Functions are small and pure where they can be.
- No new third-party crate: `vernam-optical` uses `chacha20poly1305`, `hkdf`, `sha2`,
  `x25519-dalek`, `subtle`, `zeroize` and `rand_core`, the same versions `vernam-transfer`
  already uses (the lock file gained only `vernam-optical` itself). `cargo deny check` passes
  (§5.4).

---

## 3. API

Crate (`vernam-optical`, README in the crate): `Layout`, `encode_message`, `Decoder::decode`,
`Sender`, `Receiver`, `Status`. FFI (`vernam-ffi`, README "API"):

| Item | Use |
|---|---|
| `OpticalSender(source, setup, targetFrames)` | `nextFrame(sidePx) -> OpticalImage` (RGBA), `onCameraFrame(OpticalCameraFrame) -> Bool`, `onLinkMessage(bytes) -> Bool`, `status() -> OpticalStatus`, `finish(vault) -> PendingPad` |
| `OpticalReceiver(setup, maxPadLen, vault)` | `onCameraFrame(frame) -> Bool`, `controlFrame(sidePx) -> OpticalImage?`, `controlMessage() -> bytes?`, `incoming() -> IncomingPad?`, `status()`, `finish() -> PendingPad` |
| `OpticalCameraFrame` | `width, height, format (Rgb, Rgba, Bgra, Yuv420Planar, Nv12, Nv21), plane0, stride0, plane1, plane2, uvStride, uvPixelStride, fullRange` |
| `OpticalStatus` | `phase, targetFrames, frameBytes, framesSeen, framesConfirmed, framesLost, verify` |
| `opticalFrameBytes()`, `opticalMinFrames()`, `opticalSourceBytes(n)`, `opticalDecode(frame)` | 8 530; 1 967 frames (16 MiB, the smallest pad the pad layout accepts); source size with a quarter extra for missed frames; a decode for an aiming indicator |

The receiver writes confirmed frames to the pad file as they come (no pad in RAM). The sender
holds its `PadSource` in RAM, as the TCP sender does (vernam-ffi open issue).

---

## 4. Test set-up

- **Camera simulator** (`tests/common/mod.rs`): the frame drawn at `code_px` on a screen, a random
  pinhole pose (tilt, rotation, shift) as a homography, area sampling at 1 or 2 x 2 supersampling,
  optional RGB-stripe subpixels (moiré), rolling-shutter tear (the top rows from the previous
  frame), channel crosstalk, white balance, exposure, vignetting, Gaussian blur, a tone curve,
  sensor noise, 2 x downscale, and JPEG-like 4:2:0 DCT quantisation at a quality.
- Baseline: a 1280 x 960 camera, the code 860 px wide, tilt 8°, blur σ 0.7, noise σ 3.
- **Limits of the simulator:** no lens distortion, no motion blur, no screen PWM flicker, no
  auto-exposure drift, no glare or reflections, no real JPEG or HEVC encoder. Moiré is modelled
  by sampling subpixels before blur, which is pessimistic [U].

---

## 5. Results

### 5.1 Impairment grid (DATA geometry, 6 frames per cell)

Command: `OPTICAL_GRID_FRAMES=6 scripts/heavy.sh nice -n 19 cargo test -j 4 -p vernam-optical
--test codec impairment_grid -- --ignored --nocapture` [M]. "Wrong" is a frame decoded to wrong
bytes. BER is the raw symbol bit error rate before Reed-Solomon, over the frames whose anchors
were found.

| Impairment | Decoded | Anchors found | Raw BER | Bytes corrected / frame | Wrong |
|---|---|---|---|---|---|
| baseline | 6/6 | 6/6 | 0.00e0 | 0 | 0 |
| code 1000 px (8.1 px/tile) | 6/6 | 6/6 | 0.00e0 | 0 | 0 |
| code 700 px (5.6 px/tile) | 6/6 | 6/6 | 0.00e0 | 0 | 0 |
| code 600 px (4.8 px/tile) | 6/6 | 6/6 | 0.00e0 | 0 | 0 |
| code 520 px (4.2 px/tile) | 6/6 | 6/6 | 3.74e-5 | 3 | 0 |
| tilt 20 deg | 6/6 | 6/6 | 0.00e0 | 0 | 0 |
| tilt 30 deg | 6/6 | 6/6 | 3.93e-6 | 0 | 0 |
| tilt 40 deg | 6/6 | 6/6 | 1.44e-4 | 12 | 0 |
| rotation any (180 deg) | 6/6 | 6/6 | 0.00e0 | 0 | 0 |
| blur 1.0 px | 6/6 | 6/6 | 0.00e0 | 0 | 0 |
| blur 1.3 px | 6/6 | 6/6 | 7.87e-6 | 1 | 0 |
| blur 1.6 px | 6/6 | 6/6 | 1.69e-3 | 136 | 0 |
| blur 2.0 px | 0/6 | 0/6 | - | - | 0 |
| noise 6 | 6/6 | 6/6 | 0.00e0 | 0 | 0 |
| noise 10 | 6/6 | 6/6 | 0.00e0 | 0 | 0 |
| noise 16 | 6/6 | 6/6 | 9.84e-6 | 1 | 0 |
| gamma 1/1.6, WB 1.3/1/0.7 | 6/6 | 6/6 | 0.00e0 | 0 | 0 |
| gamma 1/3, WB 0.7/1/1.4 | 6/6 | 6/6 | 0.00e0 | 0 | 0 |
| crosstalk 0.25 | 6/6 | 6/6 | 0.00e0 | 0 | 0 |
| crosstalk 0.4 | 6/6 | 6/6 | 0.00e0 | 0 | 0 |
| under-exposed 0.35 | 6/6 | 6/6 | 0.00e0 | 0 | 0 |
| over-exposed 1.6 | 6/6 | 6/6 | 0.00e0 | 0 | 0 |
| vignette 0.5 | 6/6 | 6/6 | 0.00e0 | 0 | 0 |
| JPEG q90 4:2:0 (YUV out) | 6/6 | 6/6 | 5.90e-6 | 0 | 0 |
| JPEG q75 4:2:0 | 6/6 | 6/6 | 3.15e-4 | 27 | 0 |
| JPEG q50 4:2:0 | 6/6 | 6/6 | 4.76e-3 | 390 | 0 |
| YUV 4:2:0 no DCT | 6/6 | 6/6 | 0.00e0 | 0 | 0 |
| subpixel moire, 860 px | 6/6 | 6/6 | 2.87e-4 | 24 | 0 |
| subpixel moire, 700 px | 2/6 | 4/6 | 2.77e-2 | 30 | 0 |
| 2x downscale (ISP scaler) | 6/6 | 6/6 | 0.00e0 | 0 | 0 |
| rolling-shutter tear | 0/6 | 6/6 | 2.62e-1 | - | 0 |
| phone-like: tilt 15, blur 1.0, noise 6, q85 YUV, moire | 5/6 | 6/6 | 5.89e-3 | 339 | 0 |
| harsh: 650 px, tilt 25, blur 1.2, noise 8, q75, WB | 0/6 | 5/6 | 4.81e-2 | - | 0 |

Reading: the code holds to blur σ 1.6 px, tilt 40°, noise σ 16 and JPEG q50, and down to 4.2
camera pixels per tile. It fails at blur σ 2.0 (the anchors are lost), at moiré with the code at
700 px, and in the "harsh" row (650 px, tilt 25°, blur 1.2, noise 8, q75, white balance, all at
once). The "phone-like" row (tilt 15°, blur 1.0, noise 6, q85 YUV, subpixel moiré) decodes 5 of
6. A torn frame is never decoded, and never wrongly. Across all 33 rows, 0 frames were wrong.

### 5.2 Decode time

Command: `scripts/heavy.sh nice -n 19 cargo run --release -j 4 -p vernam-optical --example
decode_bench` on an M1 Max, one thread, the box at load 9-23 [M]:

| Step | Median |
|---|---|
| Encode (draw) a data frame | 1.3 ms |
| Decode RGB 1280 x 960 | 28.5 ms (35 fps, 293 KiB/s per core) |
| Decode YUV 4:2:0 1920 x 1080 | 35.7 ms (28 fps, 233 KiB/s per core) |
| Decode a phone-like frame | 34.8 ms |
| No code in view | 18.6 ms |

### 5.3 Sessions

- `cargo test -p vernam-optical` [M]: 7 session tests (lossless; heavy loss with late and
  duplicate frames; every lost frame skipped by both; tampered and foreign frames refused; a
  HELLO without `S` refused; a corrupted PAIR ignored; configuration checks), 6 codec tests
  (every orientation, the wrong geometry refused, baseline and YUV/JPEG frames, torn frames).
- **End to end through images** (`tests/e2e.rs`) [M]: 369 frames, 3 147 570 pad bytes; 438
  frames shown, 55 dropped at random, 383 decoded, 51 ACKs read optically; 52 frames lost and
  skipped by both sides; equal pads and equal verify codes. About 54 s.
- **Through the FFI** (`crates/vernam-ffi/tests/optical.rs`) [M]: the 16 MiB minimum pad with 20 %
  of frames dropped, ACKs alternating between screen and link: both `PendingPad`s carry the same
  verify code (`--ignored`, about 2 min in a debug build). The quick tests cover pairing to
  streaming, a wrong peer (`IdentityMismatch`), a short source and a malformed NV12 frame.

### 5.4 Workspace checks

Run on the build Mac, 2026-12-09, at `f58eb73`, through `scripts/heavy.sh`, `-j 4` [M]:

| Command | Result |
|---|---|
| `cargo fmt --all -- --check` | clean |
| `cargo clippy -j 4 --workspace --all-targets --locked -- -D warnings` | clean |
| `cargo test -j 4 --workspace --locked` | 141 passed, 0 failed, 4 ignored. New: `vernam-optical` 7 unit + 5 codec (1 ignored: the grid) + 7 session + 1 end to end (53 s); `vernam-ffi` 3 optical (1 ignored: the 16 MiB pad) |
| `cargo deny check` | advisories, bans, licenses, sources ok |
| `scripts/check-bindings.sh` | Kotlin and Swift bindings match (regenerated in `f58eb73`) |

---

## 6. Throughput estimate and limits

- **Display rate.** A frame is readable when one camera exposure sees it whole. With a 30 fps
  camera, showing each frame for 2 camera periods (15 fps) gives every frame at least one untorn
  exposure if the clocks drift slowly; 20 fps leaves less margin [U]. Phones with a 60 fps camera
  mode may allow 30 fps [U].
- **Rate:** 15-20 fps x 8 530 B = 125-167 KiB/s shown; with about 15 % lost, **about 105-140
  KiB/s of pad** [U]. 16 MiB: 2-3 min. 64 MiB: 8-10 min. 256 MiB: 30-40 min.
- **Decode:** 28-36 ms per frame on the Mac core [M]; an A15 or a mid-range Android core is
  perhaps 1.5-2x slower [U], so two decode threads are needed at 20-30 camera fps. Skipping
  frames when behind costs only loss, not correctness.
- **Heat.** Full brightness, the camera and two busy cores for 30-40 min will throttle a phone
  [U; research 18 cites a user whose phone overheated on files over 20 MB]. Mitigations: external
  power, a fan in the box, a lower frame rate when `thermalState` rises, and pads of 16-64 MiB as
  the default.
- **Alignment.** The decoder accepts tilt to 40° and any rotation [M], but blur beyond σ 1.6 px
  and moiré at small code sizes fail [M]. A jig that holds the phones at a fixed distance, with
  the code filling most of the camera view, removes most of the risk [U].
- **What would raise the rate** if a device test shows margin: larger grids (the code is 868 px at
  7 px per tile), less parity, erasure decoding of tiles the classifier is unsure of, or 3 bits of
  hue [U]. None is tried.

---

## 7. What the apps must build (to-do)

1. **Camera:** front camera (phones face to face) or back camera with a mirror jig; **locked
   focus, exposure and white balance** after a short auto phase on the PAIR frame (iOS
   `AVCaptureDevice` `.locked` modes, Android Camera2 `CONTROL_AE_LOCK`, `CONTROL_AF_MODE_OFF`
   with a fixed focus distance). 30 fps or 60 fps, 1280 x 720 to 1920 x 1080, YUV (iOS `420f`,
   Android `YUV_420_888`) passed straight to `onCameraFrame`.
2. **Display:** the sender's screen at **full brightness**, auto-brightness and True Tone / night
   mode off for the session, the frame drawn 1:1 or at an integer scale with nearest-neighbour
   filtering, on black, at a **stable frame rate** (iOS `CADisplayLink` with
   `preferredFrameRateRange`, Android `Choreographer`), the screen kept awake.
3. **Threads:** decode on 1-2 background threads, dropping camera frames when behind; the FFI
   objects are thread-safe and serialise calls.
4. **UI:** an aiming view (`opticalDecode` or `status().phase`), progress from `OpticalStatus`
   (frames confirmed, lost, the pad size), a clear failure message, and the verify-code compare
   that every transfer mode ends with.
5. **A box or jig:** both phones face to face at a fixed distance in a closed, opaque box (light
   and privacy), with a power cable through it. The IT claim rests on nobody seeing the sender's
   screen.
6. **Thermal:** watch `ProcessInfo.thermalState` / `PowerManager` thermal status; slow the frame
   rate, then pause, before the OS dims the screen.
7. **ACK path choice:** optical by default; the local link (Wi-Fi or Bluetooth) when the front
   camera cannot read the receiver's screen. Never send `nextFrame` output or pad bytes over it.

## 8. Not verified

- **I did not run any of this on a phone.** The simulator is not calibrated against a real camera.
- I did not model lens distortion, motion blur, screen flicker (PWM), auto-exposure changes, glare,
  or a real JPEG/HEVC encoder.
- I did not measure decode time on a phone CPU; the 1.5-2x factor is a guess.
- I did not test whether a front camera can focus at the distance a box allows (iPhone 13's front
  camera is fixed-focus [U]).
- I did not measure heat.
- A torn frame is refused, never salvaged; at high display rates that costs throughput, not safety.
- The Kotlin bindings were not compiled; the Swift bindings were generated, not compiled for this
  change.
- The protocol has had no external review.
