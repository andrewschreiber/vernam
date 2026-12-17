# 18. Optical (screen-to-camera) pad transfer (2026-12-09)

Scope: can two phones move a pad of 64 MiB to several GiB from one screen to the other camera, with
security that rests on physical privacy (line of sight, no RF)? It must work for iPhone-iPhone,
Android-Android and iPhone-Android. This follows research 17 §4, which estimated animated QR at
6-20 h per GiB.

Method: web research only. I read the libcimbar repository, its release notes and nine of its
issues through the GitHub API, and four papers as full text. **No code ran. No phone was tested.**
Every throughput figure below comes from other people's setups, and most are monitor-to-phone, not
phone-to-phone.

Evidence tags: **[F]** fetched and read for this report (URL given). **[S]** secondhand: a search
summary, or a paper's claim about another paper. **[U]** UNVERIFIED: my estimate or reasoning.
**[R]** read in this repo (as in research 17).

---

## 1. Bottom line

- **Research 17's "6-20 h per GiB" is too slow for the best code and too fast for plain QR.**
  - libcimbar mode B measured 852 kbit/s (about 106 KB/s), monitor to an Android phone [F].
    That is **about 2.8 h per GiB** one way.
  - The only iPhone receivers measured 80-86 KiB/s [F]: **about 3.4 h per GiB**.
  - A second Android result was about 50 KB/s [F]: **about 6 h per GiB**.
  - Plain animated QR (TXQR) peaked at about 9 KB/s and usually gave 1-2 KB/s [F]: **33 h to
    8 days per GiB**.
  - So a realistic range for a cimbar-class code is **3-6 h per GiB, one way** [F rates, U on
    phone-to-phone].
- **64 MiB takes about 10-22 min. 256 MiB takes about 42-90 min.** Both are practical at one
  meeting [U, from F rates].
- **1 GiB or more is not practical as a normal user flow.** It needs hours, a stand, external power
  and cooling. The cimbar author calls 500 MB "on the edge of feasible" only with "some sort of
  fixed camera apparatus" [F]. One user reports that files over 20 MB overheated a phone and
  crashed the app [F].
- **Optical is the only no-hardware path that can be information-theoretic (IT) for
  iPhone-iPhone.** Wired Ethernet (research 17 §5.10) is about 100x faster, but it needs two
  adapters and a cable.
- **Recommendation:** build optical as an IT option for **text-sized pads (16-256 MiB)**, on all
  three platform pairs. Do not offer it for GiB pads. Keep XChaCha (and the planned ML-KEM hybrid)
  on top of the optical frames. Put both phones in a closed opaque box or a Faraday bag during the
  transfer. Details in §7.

---

## 2. Cimbar / libcimbar

### 2.1 How it works

- **The code.** A grid of 8x8-pixel tiles. Each tile is one of 16 symbol shapes (4 bits) in one of
  4 colours (2 bits): 6 bits per tile [F]. A frame holds 12,400 data tiles, 9,300 bytes raw, and
  "7500 bytes per cimbar image, after error correction" [F].
  https://github.com/sz3/libcimbar/blob/master/DETAILS.md
  https://github.com/sz3/libcimbar/blob/master/PERFORMANCE.md
- **Error correction.** Reed-Solomon-style blocks of 155 bytes with 30 ECC bytes (`ecc=30/155`).
  The README says "Sub-1% error rates are expected, and corrected" [F].
- **Fountain code.** The file layer uses wirehair (a fountain code) plus zstd. The receiver needs
  about N+1 distinct frames in any order; lost or bad frames do not matter [F]. Overhead is 6 bytes
  per 744 bytes [F].
- **One-way.** The sender loops the frames. The receiver has no back channel. The page states that
  no internet, Bluetooth or NFC is used [F].
- **The frame shakes on purpose.** Frames caught between two display refreshes are blurred mixes.
  Moving the code makes the corner anchors overlap, so the decoder rejects those frames early.
  The author says this matters because "heat is our enemy" [F, issue 127].
  https://github.com/sz3/libcimbar/issues/127
- **Calibration.** The grid is sized for about 1080p capture ("in practice ~900p is fine") [F,
  issue 127]. The minimum is about 700x700 [F].

### 2.2 Modes and measured throughput

| Mode | What it is | Measured or claimed | Tag |
|---|---|---|---|
| B (default since 0.6.0) | 8x8, 4 colours, ecc 30/155; symbol and colour decoded apart | 4,689,084 B in 44 s = 852 kbit/s (~106 KB/s) | [F] PERFORMANCE.md |
| 4C (legacy) | 8x8, 4 colours | 838 kbit/s (~104 KB/s) | [F] |
| 8C (removed in 0.6.0) | 8x8, 8 colours | 943 kbit/s (~118 KB/s) | [F] |
| Bm (0.6.3, experimental) | compact, for more cameras | "about 70% of mode B" | [F] release notes |
| Bu (0.6.4) | max compatibility | "~43% of mode B" | [F] release notes |
| S (beta, special build) | 5x5 tiles, ecc 40/216 | "safely >1 Mbit/s" | [F] PERFORMANCE.md |

- **Test conditions for the table.** Sender: the cimbar.org WASM encoder on a monitor. Receiver:
  the Android app cfc on a Snapdragon 625 with 4 threads [F]. The page gives no distance, and the
  frame rate is the default: **15 fps** [F, release v0.6.8: "the default 15 fps"].
- **Frame-rate dependence.** v0.6.4 added a sender slider of 5, 10, 15 and 20 fps. At 20 fps,
  transfers "can sometimes achieve higher transfer speeds" in bright light [F]. The ceiling at
  15 fps is 15 x 7,500 B = 112.5 KB/s, so mode B at 106 KB/s already uses about 95% of the frames
  [U, arithmetic on F].
- **The bottleneck.** The author says "the camera is usually the bottleneck", so a faster CPU helps
  little [F]. Elsewhere he says "the receiver/decoder is the bottleneck" [F, issue 149]. On the
  Snapdragon 625 one frame costs about 45 ms scan + 90 ms extract + 90 ms decode [F, issue 127].
  I read this as: old phones are CPU-bound, new phones are camera-bound [U].
- **Real-world numbers from issues:**
  - iPhone SE, web decoder (re.cimbar.org): "about 80 kb/s" [F, issue 99]. The unit is unclear
    (kbit or KB). Given the other figures I think KB/s [U].
    https://github.com/sz3/libcimbar/issues/99
  - iPhone, WeChat mini program running libcimbar as WASM, mode B: **86.4 KiB/s** effective; about
    80% of cfc's native speed in the author's side-by-side test [F, issue 189].
  - Android, same mini program: **~50 KB/s** [F, issue 189].
    https://github.com/sz3/libcimbar/issues/189
  - The author's own estimate for large files: "100 kilobytes/s. So ~1.5 hours" for 500 MB, and
    "9 hours(!)" for 3 GB [F, issue 158].
    https://github.com/sz3/libcimbar/issues/158
  - A laptop webcam could not read a phone screen at all in one user's tests. The author says
    laptop-to-phone is "a much better tested path" [F, issue 147].
    https://github.com/sz3/libcimbar/issues/147
- **Phone-to-phone.** I found **no measured phone-screen-to-phone-camera figure** for cimbar. The
  author suggests old phones as sender and receiver as a cheap setup, but he has not done it
  [F, issue 149]. A phone screen is small, but at 10-20 cm a phone camera fills its frame with it.
  Close focus causes fisheye distortion; the author worked on that in v0.6.4 [F, issue 147].
  I estimate phone-to-phone at 50-100% of the monitor figures [U].

### 2.3 Time per pad size (one way)

Computed from the rates above. 64 MiB = 67,108,864 B; 1 GiB = 1,073,741,824 B [U, arithmetic].

| Rate (source) | 64 MiB | 256 MiB | 1 GiB | 4 GiB |
|---|---|---|---|---|
| Mode B, Android cfc, 106,570 B/s [F] | 10 min | 42 min | 2.8 h | 11.2 h |
| Mode S, >125,000 B/s [F claim] | <9 min | <36 min | <2.4 h | <9.5 h |
| Mode B, iPhone WASM, 86.4 KiB/s [F] | 13 min | 51 min | 3.4 h | 13.5 h |
| Mode Bm, 70% of B [F] | 15 min | 60 min | 4.0 h | 16.0 h |
| Mode B, Android WASM, ~50 KB/s [F] | 22 min | 89 min | 6.0 h | 23.9 h |
| Mode Bu, 43% of B [F] | 24 min | 1.6 h | 6.5 h | 26.0 h |

- A pad is random, so zstd saves nothing. The cimbar figures are already "after compression", so
  they apply to random bytes unchanged [U].
- The camera TRNG makes about 23-33 MiB/min (research 17 §4), so pad generation (2-3 min for
  64 MiB) is not the bottleneck [R via research 17].

### 2.4 Platforms, iOS status, license, language

- **Language:** C++17. Dependencies: OpenCV, GLFW, wirehair, libcorrect, zstd, concurrentqueue,
  libpopcnt, PicoSHA2, base91, intx, fmt, stb, cxxopts [F, repo tree].
- **License:** MPL-2.0 [F]. The cfc app code is MIT [F]. wirehair is BSD-3-Clause [F, issue 163].
  MPL-2.0 is file-level copyleft and allows combination with GPL-family code (its "Secondary
  License" clause), so it should fit the AGPL-3.0 Signal forks [U: check with counsel].
- **Official platforms:** amd64 Linux; arm64 Android (decoder only, the cfc app); Emscripten/WASM
  (encoder at cimbar.org, and since v0.6.2c a beta web decoder at re.cimbar.org); Windows "best
  efforts" [F]. https://github.com/sz3/libcimbar https://github.com/sz3/cfc
- **iOS:**
  - No official native iOS app. The author: "at *some* point I might write a 'cfc-ios' ... not
    likely in the near term" (2026-11-24) [F, issue 196].
  - **A third party built a native iOS receiver** ("OptiDrop", working title) on unmodified
    libcimbar with an Objective-C++ bridge, AVFoundation and SwiftUI. The author approved
    publishing it (2026-11-24). The repository was private on that date [F, issue 196]. I found
    no public repository on 2026-12-09 [F, GitHub search].
    https://github.com/sz3/libcimbar/issues/196
  - The port found two build changes in wirehair for iOS (`-march=native`, and `<elf.h>` unless
    `IOS` is defined), and a thread-pool setting that **dropped about 96% of camera frames on iOS**
    [F, issue 196]. So an iOS build is proven possible, with small patches.
  - The WeChat mini program runs libcimbar as WASM on iPhone at 86.4 KiB/s [F, issue 189].
- **Size limit:** 33.55 MB per encode, a wirehair memory limit; the author says it is "pretty
  fixed" [F]. A community tool (cimbar-bigfile) splits files into 10 MB chunks with separate
  `encode_id`s; 100 MB round-trip tested in software, about 28 MB over a real optical link [F,
  issue 163]. `encode_id` wraps at 128 [F, issue 149].
- **Other cimbar-like code:**
  - CimBar-XL (mezinster/cimbar): an independent format, MIT, Dart/JS. Repair coding only up to
    8.6 MB. Its iOS build is "compile-checked in CI" and "not signed or distributed yet" [F].
    https://github.com/mezinster/cimbar
  - lcr-codes: a Rust colour code with LDPC, "mostly generated using AI", 2 stars [F]. Not a
    cimbar port, and not proven [U]. https://github.com/TheRincon/lcr-codes

### 2.5 Can Vernam build it in?

- **Android:** yes. cfc already ships libcimbar through JNI on arm64 [F]. Effort is integration,
  not invention [U].
- **iOS:** yes, through an Objective-C++ bridge, as the OptiDrop port shows [F]. OpenCV for iOS adds
  binary size (I estimate tens of MB) [U].
- **Sender side:** the encoder is C++ and also a WebGL shader [F]. A native app can call the C++
  encoder and draw each frame to a Metal or GL view [U].
- **Rust core and the safe-Rust rule:**
  - The Rust rule (`unsafe_code = "forbid"`) applies to our crates. C++ in the app layer is outside
    it, as the task brief says.
  - A clean split [U]: C++ (libcimbar) turns camera frames into raw frame bytes and back. Safe Rust
    owns everything else: frame headers, the per-frame XChaCha AEAD, the received-frame set, the
    pad assembly and the verify step. The C++ layer then never sees pad plaintext if frames are
    encrypted first.
  - A safe-Rust port of the decoder is possible but large: perspective transform, adaptive
    threshold, image hashing, colour correction. I estimate 6-10 weeks to reach cimbar's speed
    [U]. I found no Rust port [F, GitHub search].
  - A Rust fountain code exists (`raptorq`, Apache-2.0), but it has `unsafe` in its SIMD files
    [F, code search: `octets_gfni.rs`, `octet.rs`, `octets.rs`, `symbol_slab.rs`]. §5.3 shows we
    may not need a fountain code at all.

---

## 3. Other optical codes and research systems

### 3.1 Practical open-source codes

| Code | Throughput | Notes | Tag |
|---|---|---|---|
| TXQR (animated QR, iOS) | best ~9 KB/s (850-byte chunks, 11 fps); "in the vast majority of cases ... 1-2KB/s" | Peak was not reliable; missed frames timed out | [F] https://divan.dev/posts/animatedqr/ |
| BC-UR multipart (crypto wallets) | no figure published | QR v40 max 2,953 B; rateless XOR fountain parts; CRC-32 of the whole message | [F] https://github.com/BlockchainCommons/Research/blob/master/papers/bcr-2020-005-ur.md |
| JAB Code (ISO/IEC 23634:2022) | no streaming figure found | 4 or 8 colours; about 2x / 3x a black-and-white code's data | [S] https://en.wikipedia.org/wiki/JAB_Code |
| CimBar-XL | none given | 8.6 MB repair limit | [F] |

- BC-UR at typical wallet settings is a few KB/s [U]. That is 1-2 orders of magnitude below cimbar.
  Plain QR codes are built for sparse data, not bulk; the RescQR authors say the same [F].

### 3.2 Research systems (phone-to-phone and monitor-to-phone)

| System | Result | Setup | Tag |
|---|---|---|---|
| PixNet (MIT, 2010) | up to 12 Mbit/s at 10 m | 30-inch LCD to a 6 MP CCD camera, not a phone | [S] https://dspace.mit.edu/handle/1721.1/61553 |
| COBRA (MobiSys 2012) | figure not found | tested only up to 22 cm; at 1/4.5 of computed capacity | [F] via https://www3.cs.stonybrook.edu/~jain/papers/shubham_pmc.pdf |
| SBVLC (TMC 2016) | QR streaming peak 70 kbit/s (Galaxy S3, QR v19); <20 kbit/s on Nexus S | phone to phone, front camera | [F] https://eprints.lancs.ac.uk/id/eprint/79109/1/TMC.pdf |
| RDCode (CoNEXT 2015) | "at least" 2x COBRA; ~10% error rate | phones | [S] |
| LightSync (MobiCom 2014) | no figure found; black and white only | asynchronous inter-frame coding | [S] via RescQR |
| RainBar / RainBar+ | RainBar+ about 325 kbit/s goodput (derived: RescQR is "nearly 24%" better) | phones, with a feedback channel | [F derived] |
| ChromaCode (MobiCom 2018) | 777 kbit/s raw, **120 kbit/s goodput**, BER 0.05 | hidden code, 120 Hz monitor to phone | [F] https://www.cs.purdue.edu/homes/chunyi/pubs/mobicom18-zhang.pdf |
| AirCode | ~1 Mbit/s raw, goodput below RescQR | hidden code | [F via RescQR] |
| RescQR (TMC 2024) | **804 kbit/s raw, 402 kbit/s goodput** at 31 fps display, 50 cm | standard QR v19; monitor-to-mobile and mobile-to-mobile, 60 fps capture | [F] https://hhannuaa.github.io/papers/tmc2024_hhan.pdf |
| HiLight | 11 kbit/s at 30 cm | hidden code | [S] |
| ColorBars | 5.2 kbit/s (Nexus 5), 2.5 kbit/s (iPhone 5S) | rolling-shutter LED style | [S] |

- **Best measured goodput in this set: cimbar mode B at ~852 kbit/s.** RescQR (402 kbit/s
  goodput) is the best academic phone figure I read. No published system I found beats cimbar in
  goodput with a phone receiver [F for the figures, U for "none beats it"].
- **Capacity is higher than any prototype.** Ashok et al. compute ~1 bit per camera pixel; at
  1080p and 30 fps that is **31 Mbit/s** from a monitor to a tablet camera at 2.6 m. They find
  prototypes at 1/2.5 to 1/7 of capacity [F]. So the limit is engineering (blur, distortion,
  decode CPU), not physics [U].

### 3.3 High frame rate (120 Hz screens, 240 fps cameras)

- RescQR shows the key rule: older systems "failed to deliver any information when the
  display-capture ratio is greater than 1/2" [F]. So a 60 fps camera supports at most about 30 fps
  of display, and a 240 fps camera about 120 fps [U, from F].
- iPhones record 1080p at 240 fps (slow motion) and many recent phones have 120 Hz screens [S].
  TextureCode used a 120 Hz monitor with an iPhone 6 at 240 fps [S].
- **The catch:** decode cost per frame stays the same. At 4x the frame rate, the receiver needs
  4x the CPU, and heat is already the limit [F, issues 127 and 149]. A 240 fps stream is also
  usually lower resolution or noisier (shorter exposure) [U].
- My estimate: 60 fps display with a 120-240 fps camera could reach 2-4x mode B (about
  200-400 KB/s) on a recent phone, **only if** decode moves to the GPU or Neural Engine [U]. Nobody
  has published this for cimbar. 1 GiB would still take about 45-90 min [U].

### 3.4 Two-way and multiple-screen tricks

- **Two-way (full duplex):** both phones show a code and film the other at once, with the front
  cameras. CamTalk (2014) and SBVLC did this with QR codes [S, F for SBVLC].
  - For Vernam each phone can send its own half of the pad. The pad is then the two halves joined,
    so the wall time halves [U].
  - Risks: front cameras are weaker (fixed focus on many Android phones), each phone now encodes,
    renders and decodes, so heat doubles per phone, and alignment is harder [U].
  - No cimbar two-way build exists [F, nothing found].
- **XOR two-way (SBVLC style):** each phone shows its own random stream and pad = A XOR B. An
  eavesdropper must capture both screens. SBVLC shows that with phones 10 cm apart, a single
  observer more than about 1.4 m away cannot see both screens [F]. This gives no speed gain: each
  direction carries the full pad length [U].
- **A bigger sender screen** (tablet, laptop) does not help much: the camera resolution, not the
  screen, limits the cells per frame [F, issue 127 calibration; U]. It also adds a third device
  that sees the pad [U].
- **4K capture** could carry about 4x the cells per frame, but cimbar's grid is fixed near 1024 px
  and the decode CPU grows 4x [U].

---

## 4. Practical limits

- **CPU and heat.** The decoder "will use all the processing it can" [F, issue 149]. Files over
  20 MB overheated a phone and crashed the app [F, issue 149]. The author names heat as the main
  physical constraint [F, issue 127].
- **Battery (estimate).** Camera + full multi-core decode + bright screen is about 4-7 W [U].
  An iPhone 13 mini battery is about 9.3 Wh [U]. So one charge gives roughly 1.5-2 h of receiving.
  Fast charging while hot is throttled by the OS [U]. Plan on external power for anything over
  about 256 MiB [U].
- **Thermal throttling over an hour.** Sustained phone workloads throttle within 10-20 min [U].
  The cimbar frame rate is fixed by the sender, so a throttled receiver drops frames and goodput
  falls. A fountain code or a frame-ack scheme (§5.3) absorbs the drops [U].
- **Alignment and a stand.** The code must fill as much of the camera frame as possible [F, issue
  147]. A hand cannot hold this for 10+ min [U]. A simple fixed jig (cardboard, or the box in
  §5.2) is needed: sender screen up, receiver camera down, about 10-15 cm apart [U].
- **Focus.** Autofocus at close range is the main failure. The tips: pause the sender to let focus
  settle, a bright room, and lower frame rates [F, issue 147]. A native app can lock focus and
  exposure through AVFoundation / Camera2, which a web decoder cannot do well [U].
- **Error rates.** "Sub-1% error rates are expected, and corrected" [F]. In-between (smeared) frames
  are rejected early [F]. RDCode reported about 10% error [S]; ChromaCode BER 0.05 [F].
- **Ambient light.** Bright ambient light helps autoexposure with a webcam [F, issue 147]. In a
  closed dark box the screen is the only light source; I expect this to remove glare and
  reflections and help colour decoding, but I did not verify it [U].
- **Accessibility.** The author added an epilepsy warning: 15 fps is "right in the 'danger zone'"
  [F, v0.6.8]. A closed box also solves this [U].

---

## 5. Security

### 5.1 Optical leakage

- **The screen radiates the pad to every camera that can see it.** An eavesdropper needs each frame
  only once, at the display rate or above; any phone camera meets that [U].
- **Resolution needed (estimate).** A cimbar tile is 9 screen pixels. On a 476 ppi iPhone 13 mini,
  that is about 0.48 mm [U]. To read it the attacker needs about 2-3 camera pixels per tile [U].
  - A typical wide-angle ceiling camera at 3 m resolves about 1 mm per pixel or worse: it cannot
    read the tiles [U].
  - A telephoto lens at several metres, or a phone held 1-2 m away, can [U].
  - Reflections: glasses, a window or a glossy table at night can carry a readable image if the
    reflecting surface is flat and close [U].
- **SBVLC's geometry result** (two phones 10 cm apart): a single observer more than about 1.4 m
  away cannot see both screens at once; with privacy filters (30 degree cut-off) that drops to
  about 8.7 cm [F]. This needs the XOR two-way design. It does not cover two cooperating
  cameras [F, the paper's "single-receiver" model].
- **Partial capture is partial loss.** With a fountain code, frames carry XOR mixes, so a partial
  capture may still reveal blocks. With a systematic code it reveals the captured bytes directly.
  Either way, captured pad bytes break the messages that use them [U].
  - Privacy amplification (a Toeplitz hash, which Vernam already has, research 12) could compress
    the pad to remove a bounded leak. But we cannot measure what an unseen attacker captured, so
    I do not recommend relying on it [U].

### 5.2 Mitigations

- **Close the channel physically. This is the main control.** Put both phones in an opaque closed
  box, face to camera, with a fixed spacer. Then no outside camera has line of sight [U].
- **A Faraday bag does both jobs.** A metallised RF-shielding bag is also opaque. Both phones
  inside one bag block outside optical capture and attenuate EM emanations [U]. The phones can
  then stay in airplane mode inside it. Test that the cameras still focus in the dark [U].
- **Low brightness.** Cuts reflections and the range of a reflected image. Too low hurts decoding
  [U].
- **Privacy filter (louvre film).** Narrows the screen's view angle to about ±30 degrees [F, SBVLC
  uses this value]. It does not stop a camera in that cone, such as one in the ceiling above a
  screen that faces up [U].
- **Screen-down orientation.** A screen facing the table or a wall is hard to see [F, SBVLC
  suggests a wall]. A jig with the sender screen facing down onto the receiver camera does this
  [U].

### 5.3 Screen EM emanation (TEMPEST)

- **Screen Gleaning (NDSS 2021)** rebuilt a grayscale image of an iPhone 6s screen from its display
  cable emission with an antenna "at a close distance (<1cm)" [F]. A CNN read 6-digit codes at
  89.8% per digit; the whole code at 50.5% in one try [F]. A Galaxy A3 (AMOLED) leaked at
  295 MHz, but they did not test it quantitatively [F]. Longer range was future work [F].
  https://ar5iv.arxiv.org/html/2011.09877
- Kuhn showed some flat-panel displays leak over real distances with sub-$2,000 equipment [S].
  HDMI attacks reach about 50 cm with a plain SDR and about 20 m with a directional antenna and
  amplifier [S]. These are external display cables, not phone panels [S].
- **Assessment:** a phone panel is a weak, short-range emitter, and our signal is dense colour
  tiles at 15 fps, not large text [U]. An attacker would need a probe near the phone or a strong
  directional antenna. A Faraday bag removes the risk [U]. I found no published attack that reads
  a phone OLED from metres away [F, search found none].

### 5.4 Defense in depth with XChaCha

- **Yes: keep the transfer AEAD on top of the optical frames.** Encrypt each frame with
  XChaCha20-Poly1305 under the transfer key (QR secret S, plus ML-KEM when added) before
  rendering [U].
  - An attacker who did **not** film the frames has nothing: the pad is IT-secret against them.
  - An attacker who **did** film every frame still needs to break the transfer key exchange
    (PQ-computational with ML-KEM).
  - An attacker who did only one of the two learns nothing.
- **The key exchange must not depend only on the optical channel.** If S travels in the same
  filmed stream, a filming attacker has S. Use an X25519 + ML-KEM exchange (its transcript can be
  public) or show S separately [U].
- **Cost:** XChaCha speed on a phone is far above 100 KB/s, so the overhead is negligible
  (16-byte tag + 24-byte nonce per ~7.5 KB frame, about 0.5%) [U].
- **Frame acks are not secret.** Because the pad content is random, a lost frame can simply be
  dropped by both sides. The receiver sends the list of received frame numbers back over any
  channel (the existing local TCP session, or a small reverse QR). Frame numbers reveal nothing
  about pad content [U]. This removes the need for a fountain code, its RAM, and its 33 MB limit
  [U]. It also removes the "two generals" ambiguity of a one-way stream (research 17, B13), if the
  final list is confirmed by both sides [U].
- **Wording:** "IT against anyone who did not see the screen; quantum-safe-computational against
  anyone who did." Say nothing stronger [U].

---

## 6. Hybrid designs and pad size

### 6.1 What a year of texting needs

From SPEC-v0 2.4-2.5 [R, `docs/SPEC-v0.md`]: a short text uses a 256 B bucket plus a 32 B MAC key
slot, so 288 B. A control envelope (`ACK` etc.) is 64 B + 32 B = 96 B. Text regions are 10% of the
pad per direction (`T_IR`, `T_RI`); control 0.5% each; bulk 38% each.

Assumptions [U]: most texts fit 256 B after DEFLATE; about 10% need 1 KiB; one control envelope per
5 texts. That gives about 400 B per text on average [U].

| Use (both directions together) | Texts per year | Text bytes per year | Pad needed with today's 10% text regions | Pad needed with a text-only layout (~45% per direction) |
|---|---|---|---|---|
| Light, 20/day | 7,300 | ~3 MB | ~15 MiB | ~4 MiB |
| Typical, 100/day | 36,500 | ~15 MB | ~70 MiB | ~16 MiB |
| Heavy, 500/day | 182,500 | ~73 MB | ~350 MiB | ~80 MiB |

- **So a 64 MiB pad is about one year of typical texting with today's layout, or about 4 years with
  a text-heavy layout** [U].
- The control regions (0.5%) may run out before the text regions if `ACK`s are frequent. I did not
  check the ACK cadence in the apps [U].
- **Attachments dominate.** One 0.5-1 MB photo per day is 180-365 MB per year; voice notes and
  video are larger [U]. SPEC 2.9 already defaults items above 16 MiB to Signal-only [R].

### 6.2 Hybrid options

| Design | Optical bytes | Security | Verdict |
|---|---|---|---|
| **Optical text pad + Wi-Fi bulk pad** (two pads, two labels) | 16-128 MiB | Text: IT if unseen. Attachments: PQ-computational (Wi-Fi + XChaCha + ML-KEM) | **Recommended.** Matches what IT is worth: texts are small |
| Optical "top-up" pads of 32-64 MiB at each meeting | 32-64 MiB, 5-15 min | IT if unseen | Recommended as the routine flow |
| XOR split: optical mask, masked pad over Wi-Fi | **Same as the pad** (the mask must be as long as the pad and truly random) | IT if either leg is unobserved | **No speed gain.** Adds security only. A shorter mask expanded by a PRG is not IT |
| XOR two-way optical (SBVLC style) | Same as the pad, each direction | Attacker must film both screens | Optional hardening; no speed gain |
| Optical seed + PRG expansion | Tiny | Computational only | Not IT. Adds nothing over ML-KEM |
| Optical for GiB pads | 1-4 GiB, 3-24 h | IT if unseen | Not viable for users |

- **XOR splitting does not reduce optical volume.** Research 17 listed it as a split across two
  channels. Its value is "two independent captures needed", not speed [U].

---

## 7. Recommendation

### 7.1 Answers

- **(a) The IT option for iPhone-iPhone: yes, for text-sized pads.** It is the only IT path that
  needs no extra hardware, since iOS gives apps no USB access. 64 MiB in about 10-15 min is
  acceptable at a meeting [U, from F rates]. It is not viable for GiB pads.
- **(b) A general option: yes, on all three pairs**, as the "no radio, no cable" mode next to
  Wi-Fi (fast, computational) and wired Ethernet (fast, IT, needs adapters) [U].
- **Correction to research 17 §4:** replace "6-20 h per GiB; 64 MiB about 11-75 min" with "about
  3-6 h per GiB one way with a cimbar-class code (measured monitor-to-phone; phone-to-phone not
  measured); 64 MiB about 10-22 min. Plain animated QR is 33 h or more per GiB."

### 7.2 What to build first

1. **Bench test before any code (1-2 days) [U].** Use cimbar.org on the iPhone 13 mini as the
   sender and cfc on the moto g as the receiver, in a cardboard jig. Then the reverse with the
   re.cimbar.org web decoder on the iPhone. Send a 30 MB random file. Measure goodput, phone
   temperature and battery drop over 10 and 30 min. This settles phone-to-phone speed. Run this by hand on
   the phones.
2. **Prototype, one way (2-3 weeks) [U].**
   - libcimbar in both apps (JNI on Android, Objective-C++ on iOS), mode B, focus and exposure
     locked.
   - Our own frame format in safe Rust: `frame_no || XChaCha20-Poly1305(pad chunk)`, one frame =
     one cimbar image (~7,500 B).
   - No fountain code: the receiver returns its received-frame list over the existing local TCP
     session; both sides keep only frames on that list (§5.4).
   - The pad, verify code and Wegman-Carter tag work as today.
3. **Production (another 3-5 weeks) [U].** The jig or box instructions, a progress UI, resume after
   a thermal pause, a "text pad" layout option (§6.1), labels that say what is IT and what is not.
4. **Later, only if measured need:** two-way with front cameras, high-fps capture with GPU decode,
   or a safe-Rust decoder port (6-10 weeks) [U].

### 7.3 Effort summary

| Item | Effort | Tag |
|---|---|---|
| Bench test with existing apps | 1-2 days | [U] |
| One-way prototype (C++ decode, Rust framing) | 2-3 weeks | [U] |
| Production polish, both platforms | +3-5 weeks | [U] |
| Two-way optical | +2-4 weeks, uncertain | [U] |
| Safe-Rust cimbar decoder port | 6-10 weeks | [U] |

---

## 8. Decisions only Andrew can make

1. Ship optical as an IT mode for small pads, or keep wired Ethernet as the only IT mode.
2. Accept C++ (libcimbar, OpenCV) in both app layers, outside the safe-Rust rule.
3. Add a "text pad" layout (larger text regions) for optical pads.
4. Offer two pads per contact (optical text pad, Wi-Fi bulk pad) with separate labels.
5. Recommend or ship a box or Faraday bag for the swap.

---

## 9. UNVERIFIED items

- Phone-screen-to-phone-camera throughput for cimbar. No source measured it.
- The unit of the author's "80 kb/s" on iPhone SE (kbit/s or KB/s).
- That a closed box or Faraday bag does not break autofocus or autoexposure.
- Battery, heat and throttling figures in §4. All are estimates.
- The pad-size table in §6.1. All usage figures are assumptions.
- That MPL-2.0 libcimbar is compatible with the AGPL-3.0 forks.
- That no phone OLED emanation attack works at a distance; I only found close-range work.
- That frame-ack without a fountain code beats cimbar's fountain layer in practice.
- COBRA, RDCode and LightSync absolute throughputs: I did not read those papers.

---

## Sources

- libcimbar README: https://github.com/sz3/libcimbar
- PERFORMANCE.md: https://github.com/sz3/libcimbar/blob/master/PERFORMANCE.md
- DETAILS.md: https://github.com/sz3/libcimbar/blob/master/DETAILS.md
- Release notes: https://github.com/sz3/libcimbar/releases
- cfc (CameraFileCopy): https://github.com/sz3/cfc
- Issues: https://github.com/sz3/libcimbar/issues/99 https://github.com/sz3/libcimbar/issues/127
  https://github.com/sz3/libcimbar/issues/147 https://github.com/sz3/libcimbar/issues/149
  https://github.com/sz3/libcimbar/issues/158 https://github.com/sz3/libcimbar/issues/163
  https://github.com/sz3/libcimbar/issues/189 https://github.com/sz3/libcimbar/issues/196
  https://github.com/sz3/libcimbar/issues/69
- WeChat receiver: https://github.com/lejw0925/wechat-libcimbar
- cimbar-bigfile: https://github.com/xPeiPeix/cimbar-bigfile
- CimBar-XL: https://github.com/mezinster/cimbar
- lcr-codes: https://github.com/TheRincon/lcr-codes
- raptorq: https://github.com/cberner/raptorq
- TXQR: https://divan.dev/posts/animatedqr/
- BC-UR: https://github.com/BlockchainCommons/Research/blob/master/papers/bcr-2020-005-ur.md
- RescQR (TMC 2024): https://hhannuaa.github.io/papers/tmc2024_hhan.pdf
- ChromaCode (MobiCom 2018): https://www.cs.purdue.edu/homes/chunyi/pubs/mobicom18-zhang.pdf
- Capacity under perspective distortion (Ashok et al.): https://www3.cs.stonybrook.edu/~jain/papers/shubham_pmc.pdf
- PixNet thesis: https://dspace.mit.edu/handle/1721.1/61553
- SBVLC (TMC 2016): https://eprints.lancs.ac.uk/id/eprint/79109/1/TMC.pdf
- Screen Gleaning (NDSS 2021): https://ar5iv.arxiv.org/html/2011.09877
- Kuhn, flat-panel emanations: https://www.cl.cam.ac.uk/~mgk25/pet2004-fpd.pdf
- Deep-TEMPEST: https://arxiv.org/abs/2407.09717
- JAB Code: https://en.wikipedia.org/wiki/JAB_Code
- Research 17 (this repo): `docs/research/17-pad-sharing-audit-2026-12-09.md`
- SPEC-v0 (this repo): `docs/SPEC-v0.md` §2.1, 2.4, 2.5, 2.9
