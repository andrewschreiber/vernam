# Vernam research 03: camera TRNG, extraction, backups, health tests

Date: 2026-12-06. Scope: Android, desktop webcams, prior art, extraction, backup entropy, health tests and UX.
Prior in-house work (not redone): the author's unpublished camera-entropy notes, sections "iPhone options" to the end. Facts taken from it: iPhone 17 Bayer RAW at 29.5 fps, only the red plane is clean, dark frames about 1.5 bits per red difference if read noise counts, a lit sensor gives a quantum-only bound above 4 bits per red difference, photon-transfer fit var = 194.3 + 7.788 S.

Rules for this report: a claim has a URL I fetched. "(search summary)" means the claim came from a WebSearch result text and I did not open the page. UNVERIFIED means no fetched source.

---

## 0. Result first

1. **The physics is sound, the access is the problem.** Shot noise from a lit sensor is the one source that has a published model, a live self-check and a precedent in shipping hardware. The risk is whether the OS gives you unfiltered samples.
2. **Phones are the entropy source. Desktops are not.** I found no source showing that a built-in or UVC webcam gives raw Bayer on macOS or Windows. The Windows inbox UVC driver documents YUV or MJPEG only. A processed YUV frame cannot be credited with quantum entropy.
3. **Android can do it on paper** (`RAW_SENSOR`, manual ISO/exposure, `NOISE_REDUCTION_MODE_OFF` "for both raw and YUV domain"). Whether each OEM honours that is UNVERIFIED. Treat every phone model as untrusted until an on-device photon-transfer test passes.
4. **Extractor: seeded Toeplitz hashing** with output length m = k - 2 log2(1/eps). Seed need not be secret. Use eps = 2^-64 or lower per block.
5. **Desktop plan:** generate the pad on a phone and transfer it, or use an external USB TRNG as a second, XOR-mixed source. A webcam may only be an extra XOR layer with zero credited entropy.

---

## 1. Android

### 1.1 What the API guarantees (fetched)

| Item | Fact | Source |
|---|---|---|
| RAW capability | `REQUEST_AVAILABLE_CAPABILITIES_RAW` (value 3): "supports outputting RAW buffers and metadata for interpreting them." Devices with it support `RAW_SENSOR`, max RAW size equals the pixel array or pre-correction active array, and provide all DNG metadata. | https://developer.android.com/reference/android/hardware/camera2/CameraMetadata |
| Manual control | `REQUEST_AVAILABLE_CAPABILITIES_MANUAL_SENSOR`: "3A algorithms ... can be bypassed." | same |
| Burst | `BURST_CAPTURE` promises >= 20 fps, but "in at least the uncompressed YUV format". It says nothing about RAW. | same |
| ISO and exposure | `SENSOR_SENSITIVITY` below `SENSOR_MAX_ANALOG_SENSITIVITY` "is guaranteed to use only analog amplification". `SENSOR_EXPOSURE_TIME` in ns. Both need AE off. | https://developer.android.com/reference/android/hardware/camera2/CaptureRequest |
| RAW gain | "The sensitivity of RAW format images will always be `android.sensor.sensitivity`." `POST_RAW_SENSITIVITY_BOOST` does not touch RAW outputs. | same |
| Noise reduction | `OFF`: "no noise reduction ... for both raw and YUV domain." `MINIMAL`: "only sensor raw domain basic noise reduction". `FAST` and `HIGH_QUALITY`: device decides. | same |
| Shading, hot pixels | `SHADING_MODE_OFF`, `HOT_PIXEL_MODE_OFF` exist. `SENSOR_INFO_LENS_SHADING_APPLIED` reports whether RAW has shading correction. | CaptureRequest page, https://developer.android.com/reference/android/hardware/camera2/CameraCharacteristics |
| Calibration keys | `SENSOR_BLACK_LEVEL_PATTERN`, `SENSOR_INFO_WHITE_LEVEL`, `SENSOR_OPTICAL_BLACK_REGIONS` exist. | CameraCharacteristics page |
| Streams | A RAW stream is a Surface (an `ImageReader` with `RAW_SENSOR`). Repeating requests are the video mechanism. Frames drop if a pipeline cannot keep up. | https://developer.android.com/media/camera/camera2/capture-sessions-requests |

I did not find `SENSOR_NOISE_PROFILE` on the CameraCharacteristics page text I could read (the page was truncated at 100 KB). It is in the DNG metadata the RAW capability requires, but I did not see it quoted. UNVERIFIED as a Camera2 key name.

### 1.2 Which phones

- **No list exists in what I fetched.** The only support check is the capability flag plus a `RAW_SENSOR` entry in the `StreamConfigurationMap`. A 2021 CameraX thread says "not many devices output RAW over the camera2 API" (search summary, https://groups.google.com/a/android.com/g/camerax-developers/c/qxQGruF80mA). It is old. The count today is UNVERIFIED.
- A CTS commit note says a camera may list RAW-related keys and still not advertise the capability (search summary). So gate on the flag, not on the keys.
- Open Camera's device page says Camera2 works well on a Pixel 6 Pro and that some Samsung devices lack high-speed modes for third-party apps (search summary, https://opencamera.org.uk/devices.html).
- Vernam should ship a runtime probe, not a device list: check the flag, `MANUAL_SENSOR`, `RAW_SENSOR` output, then run the calibration test in section 6.

### 1.3 Frame rate

- **RAW fps on a repeating request: UNVERIFIED for any named phone.** Two secondary points from a search summary of a Stack Overflow style thread: RAW has a stall duration, and one reporter got about 15 fps with RAW on every frame; another source says a RAW stream cannot be added to a recording session (search summary, https://android.developreference.com/article/13656738/Android+Camera2+RAW+streaming; the host did not resolve when I tried to open it). Treat 15 fps as a planning floor, not a fact.
- Read the real number per device: `StreamConfigurationMap.getOutputMinFrameDuration(RAW_SENSOR, size)` and `getOutputStallDuration`.
- Rate is not the bottleneck for an OTP. Messaging needs small pads (a few MB covers a lot of text). Even 5 fps of one RAW frame is megabits per second before derating.

### 1.4 Do OEM ISPs filter RAW like Apple?

- **Unknown. No fetched source tests it.** Apple's case is documented in the author's earlier measurements (unpublished): 3 of 4 Bayer planes were spatially filtered. Android's API promises `OFF` also covers the raw domain, but compliance is vendor-tested only by CTS "ITS" tests I did not read.
- Hazards to test per model: spatial correlation in each Bayer plane, digital gain "comb" in the histogram (the iPhone showed a 3.6x digital gain at ISO 8000), quad-Bayer binning or remosaic, lens shading applied in RAW, hot-pixel correction, multi-frame fusion.
- Stay at or below `SENSOR_MAX_ANALOG_SENSITIVITY`. That is the documented way to avoid digital gain in RAW.
- Binning note from Apple's forum: 48 MP quad-pixel Bayer RAW is binned and full resolution is ProRAW only (https://developer.apple.com/forums/thread/825883). Android quad-Bayer behaviour is UNVERIFIED.

### 1.5 CameraX

- CameraX 1.5 (Nov 2025) added DNG capture: "CameraX now supports DNG (RAW) capture", alone or with JPEG, via `ImageCapture` with `OUTPUT_FORMAT_RAW_JPEG` after a capabilities check (https://android-developers.googleblog.com/2025/11/introducing-camerax-15-powerful-video.html). The post says nothing about ISO, exposure or frame rate.
- That is a still-capture API: one DNG per request, no live stream, no noise-reduction control that I could confirm. CameraX supports Camera2 interop (`Camera2CameraControl`, `Camera2Interop.Extender`) to set capture request keys, but Google marks it experimental (https://developer.android.com/media/camera/camerax/architecture). I found no source that a RAW `ImageAnalysis` stream exists.
- **Verdict:** use Camera2 directly for Vernam. CameraX is a poor fit.

### 1.6 Published Android camera QRNG work

- **CamRNG** (https://github.com/awasisto/camrng, MIT, v5.0.1): `NoiseBasedCamRng` (shot noise with the lens lit, thermal noise with the lens blocked) and `ImageBasedCamRng` (SHA-512 of captured images). The README does not state the camera API, RAW use, throughput or phones tested. Its NIST SP 800-22 results are images I could not read. No min-entropy analysis. Not usable as a security claim.
- **Zhang et al., Electronics Letters 2014**: phone TRNG using the flash and the operator's thumb for near-uniform light, then vector-matrix extraction (search summary, https://ietresearch.onlinelibrary.wiley.com/doi/full/10.1049/el.2014.2870). I did not open it.
- **Google patent US11294638B2** describes a sleeve that blocks ambient light (search summary). Not a paper.
- No 2021 to 2026 Android camera QRNG paper with min-entropy analysis turned up in my searches. Absence of search results is not proof there is none.

---

## 2. Desktop

### 2.1 What the OS gives you

| OS | Fact found | Source | Raw Bayer? |
|---|---|---|---|
| Windows | The inbox UVC driver "supports cameras that capture the scene in YUV format and transmit the pixel data over USB as uncompressed YUV or as compressed MJPEG frames." Documented special formats are IR (L8, L16, MJPG_IR) and depth (D16). Device MFTs from the vendor can post-process frames. | https://learn.microsoft.com/en-us/windows-hardware/drivers/stream/uvc-camera-implementation-guide | No documented path. A vendor driver or DMFT would be needed. |
| Linux | The V4L2 API defines raw Bayer formats (SBGGR8/10/12/14/16 and packed or compressed variants), "used by image sensors before much if any processing". The page does not say which devices expose them. | https://www.kernel.org/doc/html/latest/userspace-api/media/v4l/pixfmt-bayer.html | API yes. UVC webcams: UNVERIFIED. A kernel patch for 12-bit Bayer in UVC exists (search summary, lore.kernel.org, edgarthier 2019); the page returned 403. MIPI laptop cameras behind libcamera: UNVERIFIED. |
| macOS | Apple's RAW doc describes Bayer RAW on `AVCapturePhotoOutput` (`availableRawPhotoPixelFormatTypes`, `isBayerRAWPixelFormat`) as "minimally processed". Forum: Bayer RAW needs single-camera devices, `photoQualityPrioritization = .speed`, zoom 1.0. | https://developer.apple.com/documentation/avfoundation/capturing-photos-in-raw-and-apple-proraw-formats.md , https://developer.apple.com/forums/thread/825883 | **Tested 2026-12-08: no.** Native macOS marks `availableRawPhotoPixelFormatTypes`, `rawPhotoPixelFormatType` and `isBayerRAWPixelFormat` `API_UNAVAILABLE(macos)`. A Mac Catalyst probe on a MacBookPro18,2 (macOS 27.0 beta) with the FaceTime HD Camera running in an `AVCaptureSession` (.photo preset, `AVCapturePhotoOutput`) got `availableRawPhotoPixelFormatTypes` = `[]`, ProRAW unsupported, photo formats `420f`, `420v`, `BGRA` only. Continuity Camera iPhone: not tested. |

The Hackaday 2026 ESP32 project used an OV3660 module with tape over the lens and read pixel LSBs. That is a bare sensor module, not a UVC webcam (https://hackaday.com/2026/02/25/random-number-generator-uses-camera-noise). A 2024 paper on IP cameras says the tested module "exposed only luminance (Y) data", Y is a weighted mix of neighbouring Bayer pixels, so pixel independence "is not guaranteed", and the vendor correction may be confidential (https://www.oaepublish.com/articles/jsss.2024.16). That is the same situation as a webcam.

### 2.2 Is entropy from processed YUV defensible?

My reasoning (not from a single source):
- A claim of min-entropy needs a model of the source up to the sample the adversary cannot influence. After ISP denoising, demosaic, white balance, scaling, and MJPEG quantisation, the output is a deterministic function of (sensor noise, scene, ISP state), plus any dither or temporal filter the vendor added. You cannot separate the quantum part, and you cannot check for ISP dither.
- Statistical tests (SP 800-22, 90B estimators) only bound what the estimator sees. 90B's own text says the entropy estimate is an assessment, not proof. Gras et al. note that the NIST estimate (0.998 per bit) counts "all sources of noise (quantum and classical) without distinction", while their model that gives Eve the classical noise gives 0.982 (arXiv 2011.14129, local pdftotext of https://arxiv.org/pdf/2011.14129).
- A fixed-pattern or temporal filter can make successive frames correlated, and compression removes the high-frequency noise you wanted.
- **Verdict:** a webcam in YUV mode is a heuristic source. Credit zero quantum bits. It may be XORed in as an extra layer: XOR of independent sources is at least as unpredictable as the best of them, provided independence holds (my reasoning). Do not let it lower any other source's requirements.

### 2.3 What existing tools do

| Tool | Method | Entropy claim | Lesson | Source |
|---|---|---|---|---|
| LavaRnd | A webcam in a light-tight can ("LavaCan"), gain raised, luminance channel only. "Digital Blender": pixel shuffle, 17 SHA-1 hashes, xor-rotate-fold. About 56 octets of luminance per output octet. | No quantified entropy per pixel. Page admits "faint stripes" of non-chaotic signal. | Dark-camera + heavy hashing = a sound idea with no min-entropy proof. Wikipedia's 77 to 206 kbit/s figure is from the search summary only. | https://www.lavarand.org/what/process.html |
| Cloudflare LavaRand | Video of lava lamps feeds a CSPRNG, a "secondary source" hedge. | No entropy figure, no min-entropy language. Dark-camera noise not mentioned. | The camera is a hedge in a mix, not the root of trust. | https://blog.cloudflare.com/randomness-101-lavarand-in-production |
| Shreyas-Profile/quantum-random | Pixel LSBs, von Neumann, SHA-256. | Author "cannot claim pure quantum randomness". README title says "SP 800-22 certified", which is not NIST certification. | Honest limits stated, but no model. | https://github.com/Shreyas-Profile/quantum-random |
| ESP32 + OV3660 | LSBs from a taped sensor. | Only basic bias tests. Commenters: the tape can fall off, temperature and light shift the bias. | A covered lens has a failure mode that must be detected. | Hackaday link above |
| IP camera OBP paper | Optical-black pixels, XOR accumulation, CTR-DRBG. | Min-entropy 0.99 per bit, 7.3 kbps. | Per-pixel RCT/APT and a per-frame check ran live. | OAE link above |

---

## 3. Prior art and literature

### 3.1 Sanguinetti, Martin, Zbinden, Gisin, PRX 4, 031056 (2014)

Read from the arXiv PDF (https://arxiv.org/abs/1405.0435, local pdftotext of https://arxiv.org/pdf/1405.0435):
- Devices: ATIK 383L CCD and a Nokia N9 CMOS phone, LED light. Only the **green** pixels of the N9 were used.
- Model: X = Xq + Xt. "We assume that the technical noise is completely known to an adversary," so only the Poisson entropy counts (their Eq. 1, about log2(2 pi e n)/2 for large n).
- Needs ζ >= 1 electron per ADC code. N9: 1.9 codes per electron at ISO 3200. Saturation about 500 e-, run at 410 e-, technical noise 3.3 e-, quantum sigma 20 e-.
- Table I: N9 quantum entropy 6.4 bits per pixel of 10, so 0.64 per raw bit. CCD: 8.9 of 16, 0.56.
- Linearity check: Fano factor Var(c)/(ζ c) near 1 in the usable range, below 1 at saturation, far above 1 at low light.
- Extractor: modulo-2 vector-matrix product with a random matrix M, "a pre-generated constant." Bound: eps = 2^-(s l - k)/2. Example l = 2000, k = 500: with s = 0.64 that is eps = 2^-390 (my arithmetic), which they write as about 10^-118 trials.
- Result: 48 frames, about 5 Gbit raw, 1.25 Gbit out. IEEE Spectrum says the lab figure was up to 1.25 Gbit/s and a phone might reach a few Mbit/s (search summary).
- Limits (from my reading): Shannon entropy of a Poisson, not min-entropy, drives the accounting (the author's earlier measurements (unpublished) say the same). Technical noise is assumed known. No ISP or RAW-access discussion; the N9 gave raw data.

### 3.2 ID Quantique chip (Samsung Galaxy Quantum series)

- arXiv 2011.14129 (Gras et al., local pdftotext of https://arxiv.org/pdf/2011.14129): LED plus CMOS array. Keeps only **LSB 2 and 3** of a 10-bit ADC. Treats all classical noise (dark electrons, readout) as known to Eve; Eve cannot change it after fabrication and it is uncorrelated with the quantum source. Defines H_min(Z23 | E) = -log2 p_guess. Result: min-entropy 0.982 per bit without post-processing. Runtime check: count pixels outside [T-, T+] per frame; a frame fails if n+- exceeds a preset N+-; thresholds are chosen from a target failure probability. NIST IID track: over 0.998 per bit on 10 MB, higher because it counts classical noise too. Assumes pixel independence and no frame-to-frame effect, checked by 10,000-frame correlation runs.
- NIST entropy certificate E63 lists IDQ chips; a search summary read "Entropy per Sample 1.75, Sample Size 2" (https://csrc.nist.gov/CSRC/media/projects/cryptographic-module-validation-program/documents/entropy/E63_PublicUse.pdf). I did not open it. UNVERIFIED.
- Galaxy Quantum 2 (SK Telecom, April 2021) carries an IDQ 2.5 mm QRNG that reads "noise from an LED and a CMOS sensor" (search summary of gsmarena, https://www.gsmarena.com/samsung_galaxy_quantum2_is_official_in_korea_with_qrng_chip_and_5g-news-48624.php). Reports say the international Galaxy A71 shipped without the chip (search summary). Its use shows the LED-plus-CMOS design in a phone, with a dedicated chip, not the main camera.
- A useful idea for us: a **pre-ISP, designed-in LED and sensor**. Phones with the camera as the only path are weaker.

### 3.3 Other 2020 to 2026 work (limited)

- Choi, Yeom, Kang, *Entropy* 25(7):1056 (2023) (https://pmc.ncbi.nlm.nih.gov/articles/PMC10378222/): 11,520 optical-black pixels of the PV4209K sensor, 2 bits each, XOR accumulation (no hash). Bound H_min >= n - log2(1 + (2^n - 1)(1 - 2^n w)^l) for independent inputs. Min-entropy per 8 bits: 3.305 (l=1), 7.115 (l=2), 7.852 (l=4), 7.864 (l=5). Paper calls the source "QRNG" but does not separate quantum from classical, gives no throughput, no attacker model, and no live health tests. I flag the text/table mismatch (text says 4 XORs suffice, table shows 7.852 below its own 7.86 threshold).
- IP camera OBP paper (2024) above: needs independence at stride 2, 3,782 of 7,513 candidate pixels passed; Y-only access weakens independence; one sensor only.
- The search did not return a 2021 to 2026 paper on a **smartphone** camera QRNG with min-entropy analysis. I did not run exhaustive author searches (Zhang, Xu, Mauerer, Gabriel). Treat the gap as UNVERIFIED.
- Review: arXiv 2611.22681 "Quantum Random Number Generators: principles, practical challenges and mainstream implementations" (Galvao et al.) exists (https://arxiv.org/pdf/2611.22681). The fetch returned compressed bytes, so I did not read its camera section.
- Shepherd and Hurley 2025, arXiv 2502.09535, entropy collapse across phone sensors: from the author's earlier measurements (unpublished); not re-fetched.

### 3.4 Attacks

| Attack | What I found | Applies to a camera? |
|---|---|---|
| Light injection | Garcia-Escartin, Sajeed, Makarov (2020) biased a prototype QRNG through ventilation openings; their device used photomultipliers (search summary of arXiv 1910.08152). | A lit sensor's variance must track its mean (photon transfer). An attacker who controls the light changes the mean; saturation or a dark flood kills entropy. Mean and variance checks catch it. Injection of a known pattern does not give the attacker the Poisson noise (my reasoning, standard physics). |
| EM / RF injection | Smith et al., PR Applied 2021: full output control on a photonic QRNG by EM injection between photodiode and ADC (search summary). A 2021 arXiv paper says light injection is "almost infeasible" on CMOS sensors with a global shutter and proposes an SDR post-transducer attack on image sensors (search summary of arXiv 2108.08881). | Possible in principle. Host-OS compromise makes it moot. Only in-device shielding helps. |
| ISP dither / filtering | The author's earlier measurements (unpublished) found 3-of-4-plane filtering on iPhone RAW. | Yes. Detect with per-plane spatial correlation and photon transfer, per model. |
| Fixed-pattern noise | Deterministic; differencing disjoint frames removes it. | Yes. |
| Dark-current drift | Temperature-dependent (the author's earlier measurements (unpublished)). | Yes for covered-lens mode. |

---

## 4. Extraction

### 4.1 Recommendation

Two layers:
1. **Physics layer (calibration):** per-pixel mask by variance, per-plane clean-channel selection, frame differencing, quantisation to the ADC grid, then a conservative min-entropy bound that counts only the shot-noise part (as Sanguinetti and Gras do). Use a lit-sensor bound, not the dark one.
2. **Extractor:** seeded **Toeplitz hashing** over GF(2), output m = k - 2 log2(1/eps) (Ma et al., arXiv 1207.1473, PRA 87, 062327). Quote from the search summary of that paper: "m = k - 2 log eps", "n + m - 1" random bits to build the Toeplitz matrix, and a 4096 x 3230 matrix gave security below 2^-100 at about 441 kbit/s in their implementation.

Why not SHA-only: SP 800-90B allows vetted conditioning (HMAC, CMAC, CBC-MAC; hash functions; Hash_df; Block_Cipher_df) and "vetted conditioning components are permitted to claim full entropy outputs" via its Output_Entropy formula (local pdftotext of https://nvlpubs.nist.gov/nistpubs/SpecialPublications/NIST.SP.800-90B.pdf, sections 3.1.5.1.1 to 3.1.5.1.2). That is a standards claim for a computational function. For a **one-time pad** the claim should be information-theoretic: a universal-hash extractor gives a provable distance eps from uniform given only a min-entropy bound, with no cipher or hash assumption. Use SHA-3 as a second, XORed layer if you want belt and braces (my recommendation).

Trevisan: seed is poly-logarithmic in input length and the quantum-proof property was shown by De, Portmann, Vidick, Renner (search summary of https://www.arxiv.org/pdf/1212.0520). Use it only if you must minimise seed size. For our sizes a Toeplitz seed is acceptable. Whether Toeplitz is quantum-proof against a quantum-memory adversary is a known result in the literature but I did not fetch it. UNVERIFIED.

### 4.2 Throughput (all estimates)

- Raw ceiling from the author's earlier measurements (unpublished): red plane about 47 M differences per second at 29.5 fps, about 9 MB/s before extraction. That was measured on a phone for sample rate only; on-device extractor speed is UNMEASURED.
- Toeplitz multiply as written is O(n m). Practical code uses FFT or number-theoretic transforms, O(n log n). Ma et al. report 441 kbit/s in a 2012 software implementation on a PC (search summary), and an FPGA paper in the search results cites that as an "early realization". Modern phones should exceed this by a large factor, but I have no measurement. UNVERIFIED.
- Pad demand is small. A 1 MB pad is 8 Mbit. At a conservative 2 bits of min-entropy per sample (below the >4 bits computed in the author's earlier measurements (unpublished) for a lit red-plane difference), 4 M samples is under one second at the iPhone rate.
- Fixed overhead: the 2 log2(1/eps) term is tiny. At eps = 2^-128 and 1 M samples at h = 2 bits, m = 2,000,000 - 256 = 1,999,744 bits (my arithmetic).

### 4.3 The seed

- In Sanguinetti, M is "a pre-generated constant". A strong extractor's seed need not be secret; it must be uniform and independent of the source. Take it from the OS CSPRNG (independence is what matters here; secrecy is not required). My reasoning from the extractor definition.
- Toeplitz needs n + m - 1 seed bits (Ma et al., search summary). The matrix can be re-used across blocks (Ma et al., search summary), but the failure bound grows with the number of uses (my reasoning: union bound). Prefer a fresh seed per block; cost is about one seed bit per input bit.
- Bootstrap alternative: seed block i+1 from output of block i is NOT allowed for the information-theoretic claim (it makes the seed dependent on source output). Use the OS CSPRNG plus a hash-expansion of a user-entered dice seed, never the previous pad.

### 4.4 How to state the claim

> "Each output block is within statistical distance eps = 2^-64 (default; 2^-128 for the root-pad) of uniform, conditioned on everything an adversary knows about the classical noise, provided the lit-sensor shot-noise min-entropy per sample is at least h, as verified live on that block by the checks in section 6. The claim does not hold if the OS camera pipeline, ISP, or sensor is compromised or injects structure."

Always add the model assumptions: pixels independent, linear regime, classical noise known to Eve but fixed, device not compromised (the same assumptions as Sanguinetti and Gras). Do not say "quantum-proof" or "certified". Do not claim 90B validation until a 90B submission exists.

---

## 5. Backup and alternative entropy

| Source | Facts (fetched) | Use |
|---|---|---|
| Infinite Noise TRNG | Thermal noise, modular multiplier, "log2(K)" about log2(1.82) per bit. Small variant 4 MHz "over 3.4 Mbit of entropy per second"; V1 board measured 259,000 bits of entropy per second. Host driver whitens with Keccak-1600 and stops if measured entropy deviates more than 2% over 80,000 bits. Linux and Windows supported; macOS not mentioned. CC0 licence. No min-entropy claim. https://github.com/waywardgeek/infnoise | Best open-hardware option. Pulls fine as a second source, XORed. macOS support UNVERIFIED. |
| TrueRNG v3 | Avalanche diode, USB virtual com port, more than 400 kbps (search summary; older page said 350 kbps). Windows and Linux per maker; macOS not confirmed by the maker. About $49.95 (Wikipedia via search summary). https://ubld.it/products/truerng-hardware-random-number-generator/ | Cheap second source. Closed enough that you must trust its whitening. |
| OneRNG | Avalanche noise, optional RF mode, default mode "Avalanche noise with whitener" (OpenBSD man page, search summary). Reviewer called the design good but did not audit driver code (2014 cryptography list). | Acceptable second source. |
| ChaosKey | v1.0: 20 V noise source from a boost regulator and transistors, op amp. "ChaosKey is now out of production." Linux driver in kernel 4.1 and up. https://altusmetrum.org/ChaosKey/ | Do not plan on it. |
| Dice | Fair d6 gives log2 6 = 2.585 bits per roll (my arithmetic). 1 MB of pad needs about 3.2 M rolls. | Seed or ceremony only; never the pad. |
| Microphone | No source fetched here. The author's earlier measurements (unpublished): weak model, no calibratable input, codec dither and ultrasonic injection risks; guess 5 to 20 kbit/s after derating. | Skip for the pad. At most a XORed hedge, zero credit. |
| Phone to desktop transfer | My design option, no source. Generate on the phone, move over a local channel (USB cable, QR stream, or a direct link), delete after use. | Primary desktop plan. Key issue: the transfer channel must be local, authenticated, and itself not recorded. |

Note on all USB TRNGs: vendors give "entropy" figures from their own estimates, not SP 800-90B reports (Infinite Noise page states its own method, "log2 of one over the probability of seeing a specific output sequence"). Treat each as a supplement, mixed by XOR into a phone-sourced block, with a vendor-independent min-entropy estimate that you run yourself.

Related OTP design point (outside my scope, flagged): an OTP pad must exist identically on both ends. "Generate locally" gives each user their own pad; sharing it with the correspondent needs an in-person or other authenticated exchange. This changes the UX more than the choice of sensor.

---

## 6. Health tests and UX

### 6.1 SP 800-90B tests (from the standard)

Source: local pdftotext of https://nvlpubs.nist.gov/nistpubs/SpecialPublications/NIST.SP.800-90B.pdf, sections 4.4.1 and 4.4.2.
- **Repetition Count Test:** cutoff C = 1 + ceil(-log2(alpha) / H). The standard's example: alpha = 2^-20, H = 2.0 gives C = 11 (my check agrees; H = 4 gives 6, H = 1.5 gives 15). It detects only catastrophic stuck failures. The standard warns it is "not very powerful".
- **Adaptive Proportion Test:** window W = 1024 for binary data, 512 for non-binary. Cutoffs at alpha = 2^-20 (Table 2): non-binary W=512: H=0.5 -> 410, 1 -> 311, 2 -> 177, 4 -> 62, 8 -> 13. Binary W=1024: H=1 -> 589, 0.8 -> 664, 0.6 -> 748, 0.4 -> 840, 0.2 -> 941.
- **Startup:** the continuous tests run over at least 1024 consecutive samples at startup (my grep of section 4.3).
- **Caveat:** a 2024 talk by Hill argues these cutoffs have low statistical power (search summary of the untruth.org / ICMC links). Errata exist (updated 2025-05-29 per search summary). Use them as the required floor, not the only test.
- Sample unit: run them on the **symbol you assess**, i.e. the quantised red-plane difference after masking, and set H to the conservative per-symbol bound, not to the extractor's output rate.

### 6.2 Photon-transfer check (the main defence)

Per block of F frames (say 16 to 64):
- Fit per-pixel (or per-class) variance against mean: var = a + g S. Our iPhone fit: a = 194.3 DN^2, g = 7.788 DN per e- (the author's earlier measurements (unpublished)).
- Fail the block if: g is outside a calibrated band (a frozen PRNU-like dither or a software-added noise would give slope near 0 or a flat variance); the intercept (read-noise term) shifts; mean level leaves the target band (30 to 60% of full well suggested, my choice); the fraction of pixels outside [T-, T+] exceeds N+- (Gras et al. style frame test); per-plane neighbour correlation exceeds a small bound (the iPhone showed 0.17 and 0.215 on filtered planes against 0.008 on red).
- Fano factor check: Var(c) / (ζ c) near 1 in the working range (Sanguinetti). Compute from the same fit.
- Digital-gain check: histogram of raw values for a comb (the iPhone 3.6x comb at ISO 8000). Stay at or below the analog ISO limit.
- Thermal: log sensor or battery temperature; dark-current assumption only matters in covered-lens mode.
- Always count only the shot-noise part of the variance as entropy. Use the fitted g and signal level to compute the Poisson floor per pixel, then take the minimum over a confidence interval.

### 6.3 UX options

| Mode | Entropy basis | Pros | Cons / untested |
|---|---|---|---|
| **Cover lens** (dark) | Dark current plus read noise. The author's earlier measurements (unpublished): quantum-only bound 0.055 bit per red difference at 1/30 s; about 1.5 if read noise counts. | Simple. | Entropy is mostly classical noise (must be known to Eve under Sanguinetti's model); a falling cover or heat shifts it (Hackaday commenters). Use only as a fallback, with a lower claim. |
| **Lit flat scene** (back camera at a white wall or a lit diffuser) | Photon shot noise, a bound above 4 bits (the author's earlier measurements (unpublished)) per red difference. | Strongest and testable by the photon transfer fit. | User must hold the phone steady or fix it; scene detail adds signal, so difference frames and mask. UNTESTED in real hands. |
| **Face-down on its own screen light** | Screen reflected off a table into the front camera, like IDQ's LED-plus-CMOS. | Hands-free, repeatable, and the light source is in your control (brightness set in software). | The author's earlier measurements (unpublished) say "not yet tested". Front camera gain unmeasured. Reflection off a desk may vary; the health tests decide. |
| Back-camera torch face-down | Same idea with the flash LED. | Likely strong light. | UNVERIFIED. Heat and API limits not checked. |

Recommended default: ask for a fixed, dim-flat light (face-down on a table with a white screen, or phone on a white sheet), set exposure and ISO manually, run calibration for 2 seconds, show a pass or fail, then record. Prompt the user to cover the lens only as a labelled fallback.

---

## 7. Per-platform plan

| Platform | Primary pad source | Access path | Verdict | Backup |
|---|---|---|---|---|
| iOS | Back camera Bayer RAW, red plane only, lit scene or screen light | `AVCapturePhotoOutput` Bayer RAW (single-camera, `.speed`, zoom 1.0), manual ISO and exposure. Measured 29.5 fps (the author's earlier measurements (unpublished)). | **Go.** Needs real-hands UX test, ISO sweep, thermal test. | Infinite Noise / TrueRNG via adapter UNVERIFIED on iOS; none practical. |
| Android | Camera2 `RAW_SENSOR` on phones with the RAW capability and a passed per-model photon-transfer test | Camera2 directly, manual sensor, noise reduction OFF, shading OFF, hot pixel OFF, ISO <= max analog. RAW fps unknown, 15 fps planning floor (secondary). | **Conditional go.** Ship a runtime probe and an allow-list built from tests. No model has been tested yet. | Hold the pad generation on another device. |
| macOS | Receive pad from a phone; or a USB TRNG | Built-in camera RAW is UNVERIFIED. | **No-go for the camera** until a Mac exposes Bayer RAW in a test. | Infinite Noise (macOS support UNVERIFIED), TrueRNG (macOS not confirmed by maker), OneRNG. |
| Windows | Receive pad from a phone; or a USB TRNG | Inbox UVC gives YUV or MJPEG. | **No-go for the camera** (processed). | Infinite Noise (documented Windows support), TrueRNG, OneRNG. |
| Linux | Receive pad from a phone; or a USB TRNG; maybe a V4L2 Bayer device | V4L2 Bayer API exists. A given UVC webcam: UNVERIFIED. | **Camera: maybe**, only for a sensor module that reports Bayer in a test. | Infinite Noise (Linux driver), ChaosKey (kernel driver but out of production), OneRNG. |
| Any desktop | Optional XOR layer | Webcam YUV or the OS RNG | Zero credited bits. | |

---

## 8. Open questions

1. Does any Android phone model honour `NOISE_REDUCTION_MODE_OFF` for the RAW stream with no spatial filtering? Which fraction of RAW-capable phones pass a photon-transfer test?
2. What RAW rate can a `RAW_SENSOR` repeating request sustain on a current Pixel and Samsung flagship?
3. Can a Mac FaceTime HD camera, or a Continuity Camera iPhone, deliver Bayer RAW through any public API? **Answered 2026-12-08 for the FaceTime HD camera: no** (macOS row above). Continuity Camera: not tested.
4. Is Toeplitz hashing with a fresh OS-RNG seed accepted as quantum-proof against a quantum-memory adversary? Cite the proof before writing the claim.
5. How should the model treat read noise? The lit bound in the author's earlier measurements (unpublished) counts shot noise only; is the Poisson floor under pixel response non-uniformity safe enough, and what confidence interval?
6. Face-down screen-light mode: stability of the reflected light, front-camera gain, and the effect of a case or table finish.
7. Pad sharing between two users: in-person exchange, size budget per message, and re-use rules. Biggest UX question for Vernam.
8. Does the app need to run its entropy in a separate process or enclave to protect against a compromised OS? Out of scope here, but it bounds the claim.
9. Thermal behaviour of a phone under 30 fps RAW for tens of seconds.

---

## 9. Not verified

- Android RAW frame rates for any named phone; the 15 fps figure is a single secondary anecdote.
- Which Android phones carry the RAW capability today. No list found.
- Whether any OEM ISP filters RAW_SENSOR the way Apple filters 3 of 4 planes.
- `SENSOR_NOISE_PROFILE` as a Camera2 key (not seen in the truncated page text).
- Bayer RAW on a Mac built-in camera or Continuity Camera.
- UVC webcams exposing Bayer on Linux in practice; the 2019 UVC Bayer patch details (page returned 403).
- macOS driver support for Infinite Noise, TrueRNG; iOS support for any USB TRNG.
- IDQ NIST certificate E63 contents and the quoted "1.75 entropy per sample" figure.
- ID Quantique chip use in anything besides the Galaxy Quantum phones; the Galaxy A Quantum international version detail (search summary only).
- Light-injection attack paper details (Garcia-Escartin et al.) and the 2021 CCD/SDR attack paper (search summaries only).
- Any 2021 to 2026 paper on a smartphone camera QRNG with min-entropy analysis; I did not find one and did not search author by author.
- arXiv 2611.22681 camera content (unreadable fetch).
- LavaRnd 77 to 206 kbit/s (Wikipedia via search summary) and the "light-level dependence" LWN comment.
- Toeplitz extractor speed on a phone; Trevisan throughput; any extractor performance numbers I give are estimates.
- Zhang et al. Electronics Letters 2014 content beyond the search summary; Google patent content beyond the summary.
- NIST errata details and Hill's 2024 critique (search summaries only).
- All "bits per symbol" numbers for iPhone are from the author's earlier measurements (unpublished), not re-measured here.

## Local files used

- the author's unpublished camera-entropy notes (read, sections 335 to 440)
- the README of the author's unpublished camera probe, `otp-entropy` (skimmed)
- its iOS probe sources, `ios-probe/Sources/{App,Probe,Runner,Suite}.swift` (listed only)
- its analysis scripts, `scripts/{cam_ptc.py,cam_bound.py,...}` (listed only)
- Scratch: `pdf/{sang,gras,90b}.txt` (pdftotext of Sanguinetti, Gras and SP 800-90B; not published)
