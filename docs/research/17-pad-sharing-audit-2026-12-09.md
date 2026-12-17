# 17. Pad sharing audit (2026-12-09)

Scope: how two phones share a pad at an in-person meeting, and whether that step can match the
information-theoretic (IT) claim of the one-time-pad layer (SPEC-v0 2.4-2.7).

Method: three independent audits (current code, physical channels, cryptography), merged here.
Where the three reports disagreed or made a claim about code, I read the files again. No code ran.
Nothing was tested on a device. Nothing here has had a cryptographer's review.

Evidence tags: **[R]** read in a repo for this audit. **[F]** a web page that a sub-audit fetched.
**[S]** a search-result summary only (weak). **[U]** UNVERIFIED: memory, estimate or reasoning.

---

## Resolved (2026-12-09, after Andrew's decision)

Andrew decided (§6 items 2 and 3): **no pad material crosses the internet**, and the courier is
removed from the apps. The core changes are commits `9cdc6fd`, `1bd36d8`, `e195a6c` and `24ace90`
in this repo (SPEC-v0 5.10-5.12). The apps have not adopted them yet (`docs/STATUS.md`, code gap 12).

- **B3 fixed in the core.** Wire version 2: the clear header is 38 bytes (magic, version, mode,
  ephemeral key). The pad length and the metadata go in a sealed META frame, zero-filled to 128
  bytes. The pad length still shows in the stream's size.
- **B4 fixed in the core.** A QR, stored pairing or typed hint with a non-local address is refused;
  the client never connects to one; the listener closes a non-local peer. CGNAT `100.64/10` and
  Tailscale's IPv6 prefix are refused. Open in the apps: advertise only Wi-Fi, hotspot and wired
  interfaces (Android rank-3 `rmnet`/`tun`), and handle `TransferError.NotLocal`.
- **B5 decided; the app part is open.** The courier code stays in the core for a later local-drive
  mode, but SPEC 5.10 and the FFI docs say no app may offer it through a share sheet or any network
  path. The apps must remove the share sheet, the document picker and the stored pairings.
- **B6 not changed here.** iOS screen-capture protection is app work.
- **B11 partly fixed.** The core refuses global IPv6 hints, so iOS's global IPv6 hints now fail
  `ReceiverPairing` creation until the app drops them. ULA hints still need a dual-stack listener
  or removal.
- **B14 fixed.** The HKDF input parts are length-prefixed (`u16 LE len || part`).
- **§5.10 "Wired" has core support, not a test.** A cable is a local IP link. IPv6 link-local hints
  carry no scope; the sender tries the interface indexes the app passes
  (`TransferOptions.linkLocalScopes`). `PendingPad.route()` gives the local and peer address for
  the "wired" label. No cable transfer has run.
- **§5 item 8 (pad-keyed re-pairing) built in the core, 2026-12-10** (SPEC-v0 5.14). From the
  second meeting on, QR/TCP, code/TCP and optical transfers mix 32 never-used bytes of the
  existing pad into the HKDF input and authenticate the new pad with a one-time Poly1305 tag.
  The cost is 96 pad bytes (one control block: 64 keystream bytes and one 32-byte MAC key slot),
  not the 64 estimated in §4. Both sides burn the block whether the transfer succeeds or fails.
  Code mode is quantum-safe against a recorder from the second meeting on. The FFI takes
  `PadSetup.existingPad`; the apps have not adopted it. Unit and loopback tests only: no device
  run, no cryptographer's review.

---

## 1. Bottom line

- **No current mode is information-theoretic.** Every mode sends the whole pad as
  XChaCha20-Poly1305 ciphertext under one 256-bit session key [R]. An unbounded adversary who
  records the ciphertext can search that key. So the pad is only as safe as the transfer's
  computational crypto. The Wegman-Carter and XOR guarantees hold only if nobody captured the
  transfer.
- **No encryption can make an observed channel IT.** A GiB of IT secrecy needs a GiB of shared
  secret first (Shannon). Research 02 §2.8 already says this [R]. The only IT path is a channel the
  adversary does not observe: a cable in hand, a drive handed over, or an XOR split where at least
  one leg is unobserved.
- **Post-quantum (PQ) status per mode:**

| Mode | PQ-safe against a recorder? |
|---|---|
| QR / TCP (mode 1) | Yes, **only while nobody saw the QR code**. The 32-byte QR secret is the only PQ input. [R + U] |
| Code / TCP, 10-digit SPAKE2 (mode 2) | **No.** Every key input is elliptic-curve. A future quantum computer breaks a recorded session passively. [R + U] |
| QR / courier `.vpadx` (mode 3) | Yes, only while the QR secret and every stored copy of the pairing stay private. No forward secrecy for a stored pairing. [R + U] |

- **Two cheap changes fix most of the computational gap:** an ML-KEM-768 hybrid in the transfer
  HKDF, and pad-keyed re-pairing from the second meeting on. Neither makes the transfer IT.
- **Public wording is ahead of the code.** The site says the pad moves over "a cable" and that
  Bluetooth does the pairing. Neither exists in code. The site also says Vernam's protection does
  not rest on Signal's assumptions. The pad transfer does rest on the same class of assumptions
  (X25519, an AEAD). See §3, item B1.

---

## 2. Current modes: threat table

S = the 32-byte QR secret. xs = the receiver's static X25519 secret. e = the sender's ephemeral
key. y = the receiver's fresh key. Key derivation: `HKDF-SHA256(ikm = secret || dh_1 || .. ||
dh_n, salt "vernam-xfer-1", info = transcript)` (`crates/vernam-transfer/src/keys.rs:57-86`) [R].

| Adversary | QR / TCP: `S, DH(e,X), DH(e,y)` | Code / TCP: `SPAKE2 key, DH(e,x)` | QR / courier: `S, DH(e,X)` |
|---|---|---|---|
| (a) Passive network eavesdropper today | Needs S and a DH break. Safe. | Needs a CDH break. Safe. | Needs S and xs or e. Safe. |
| (b) Records now, quantum computer later | Needs S as well. Safe if the QR was never seen. | **Breaks it.** Discrete logs of the SPAKE2 messages make the 10^10 codes an offline search [U, not checked against the `spake2` 0.4 source]. | Needs S. Safe if S and the stored pairing stay private. |
| (c) Saw the QR or the code | Passive: needs a recording plus an X25519 break (a quantum computer suffices). Active: can race the real sender and push its own pad. The verify compare is the defence. Cannot act as receiver: READY needs xs. | Active MITM on the path runs SPAKE2 with each side. The attacker gets the pad **before** the verify compare, and the two codes differ. Users must compare and discard. | Can decrypt with an X25519 break. Can send a forged courier file at any time; the verify compare is the defence. |
| (d) Hostile LAN, hotspot or cloud storage | Sees the clear header metadata (§3, B3). | Same. A relay that lacks the code gets one online guess at 10^-10. | Cloud copy plus a **stored pairing** = the pad, with no crypto left to break. |
| (e) Unbounded | Searches the 256-bit stream key. Not IT. | Trivial. | Trivial. |

The phone-to-Desktop device copy (`VMD1`, SPEC 2.10) uses the same modes. It exposes more: every
unconsumed byte in both directions. None of that path has run (`docs/STATUS.md`) [R via report].

What a match on the verify code proves: the two devices that both reached `Ok` ran one session with
each other, against anyone who lacked S or the code. It does not prove that nobody else holds the
pad later.

---

## 3. Bugs and weaknesses (file:line)

Lines are from the 2026-12-09 checkouts. I re-read the ones marked [R]. The others come from the
"current" sub-audit and I did not re-read them [U-line].

### High

- **B1. Public claims do not match the code** (the site repository) [R].
  - `docs/claims.md:89` (M25) and `variants/a/index.html:178`: "scanning it is what proves the other
    phone is really the one in front of you." Code mode needs no scan, and it works over the
    internet (B4).
  - `docs/claims.md:90` (M26): "a cable ... Bluetooth is used only for pairing." No Bluetooth code
    exists in the iOS, Android or transfer trees (grep, no hits). No direct-cable transport exists:
    `usbmuxd` / `adb forward` appear only in doc comments (`crates/vernam-transfer/src/tcp.rs:3-4`,
    `crates/vernam-ffi/src/transfer.rs:559`). Only USB tethering, which is an IP link, can work.
  - `docs/claims.md:92` (M28): "never sends the pad through ... any server." The courier file goes
    to the system share sheet, which includes iCloud, mail and messengers (B5).
  - `docs/claims.md:64` (M10): Vernam's protection "does not rest on any of those assumptions
    holding." The pad transfer rests on X25519 or SPAKE2-Ed25519 and XChaCha20-Poly1305. Pads at
    rest rest on an AEAD under Keystore or Keychain keys (SPEC 2.2/2.3).
  - The site figure (`variants/a/index.html:52`) shows two phones "joined in person by a cable".
- **B2. Code mode has no PQ input** (`crates/vernam-transfer/src/session.rs:126-155`, `243-251`)
  [U-line]. A code-mode pad sent today is a full harvest-now-decrypt-later target. No doc mentions
  PQ for the transfer: SPEC §5, the crate README and research 04 have no hit for
  quantum / PQ / ML-KEM (per the "current" sub-audit) [U].
- **B3. The stream header is authenticated but sent in clear** (`frame.rs:49-72`) [R]. `meta` goes
  into the header bytes as plain text. Per the FFI (`transfer.rs:128-138`, `875-886`) [U-line] it
  carries both 33-byte Signal identity keys, the pad id, the length, the creation time and the
  entropy grade. Any LAN, hotspot or cloud observer of a stream or a `.vpadx` file learns who paired
  with whom, and when.
- **B4. Nothing binds a transfer to an in-person meeting.**
  - A hint is any `ip:port` literal, public addresses included (`pairing.rs:222-231`) [R].
  - Android advertises every up, non-loopback, non-link-local IPv4 interface. Cellular (`rmnet`) and
    VPN (`tun`) fall to rank 3 but stay in the list (`vernam-android-signal/.../transfer/LocalNet.kt:36-54`) [R].
  - All listeners bind `0.0.0.0` (iOS `VernamTransferSession.swift:337` [R]; Android
    `PadTransfers.kt:126`, Desktop `transfer.node.ts:53` [U-line]).
  - So a 10-digit code read over a phone call, plus a VPN or a reachable address, completes a remote
    transfer.
- **B5. Courier exposure.** The courier file goes to any share target (iOS
  `VernamTransferViewController.swift:503-506`, Android `PadActivity.kt:196-206`) [U-line]. A
  stored pairing (`to_bytes` = `secret || x25519_secret || hints`, `pairing.rs:146-153`) [R] plus
  that file is the pad.
  - The Desktop stores the pairing for **every** QR session it shows, TCP included
    (`vernam-desktop/ts/vernam/padPanel.preload.ts:270-273`) [R]. It drops it only on confirm
    (`:332`) [R], not on mismatch, failure or abandon.
  - iOS writes the pairing as a plain file with Complete protection
    (`VernamTransferSession.swift:489-518`) [U-line]. The FFI doc promises Keychain/Keystore
    wrapping (`transfer.rs:543-544`) [U-line].

### Medium

- **B6. No screen protection on the iOS QR or verify code.** No `isCaptured` or screenshot handling
  under `vernam-ios/Signal/Vernam` (grep, no hits) [R]. Android sets `FLAG_SECURE`
  (`PadActivity.kt:95`) [R]. A screenshot of the QR removes the only PQ input of QR mode.
- **B7. Courier replay and dedupe.** `courier.rs:11-12` says a receiver "should refuse a `pad_id`
  it already holds" [R]. The FFI checks only `holds_pad(dir)` (`transfer.rs:384`) [R].
  `from_bytes` restores a pairing with `spent: false` (`pairing.rs:155-170`) [R]. Pairing expiry is
  not built (README open issues) [U].
- **B8. The verify compare comes after the whole pad has crossed.** In every MITM case the attacker
  already holds the pad. Safety rests on users who compare (44 bits as words, about 39.9 bits as
  digits) and discard on a mismatch. There is no commit-before-reveal step; a reviewer should check
  grinding by an attacker who knows S [U].
- **B9. The iOS courier sender UX.** The sender shows the verify code at once. It discards its pad
  if it leaves the screen without "They match" (`VernamTransferViewController.swift:440-445`)
  [U-line]. A real asynchronous courier then fails, or users tap "match" with nothing to compare.
- **B10. The identity check is not authentication** (FFI `transfer.rs:427`, `462`) [U-line].
  Identity keys are public. The check stops a wrong-chat mistake, not an attacker. The sender
  trusts whoever shows the QR. Malware that draws a QR on the Desktop for a device copy gets the pad
  with matching codes.

### Low

- **B11. Dead iOS IPv6 hints.** The listener binds IPv4 `0.0.0.0` (`VernamTransferSession.swift:337`)
  [R], but the hint list includes global and ULA IPv6 (`VernamLocalNetwork.swift:60-71`) [R]. Each
  dead hint can cost the 3 s connect timeout (`transfer.rs:103`) [R].
- **B12. LAN denial of service.** The listener accepts one connection at a time (`tcp.rs:55-61`)
  [R]. A LAN peer can keep connecting first. In code mode each try burns the code.
- **B13. Asymmetric completion (two generals).** The receiver can be `Ok` while the sender is
  `Truncated`. The courier sender is always `Ok` with no receipt. The install rule covers it
  (README) [U].
- **B14. HKDF input has no length prefixes** (`keys.rs:64-68`) [R]. Each part is 32 bytes and the
  mode is in the transcript, so I see no concrete ambiguity [U]. A reviewer should still confirm
  the domain separation, and a v2 should length-prefix each part.
- **B15. Sender RAM.** The sender holds the whole `PadSource` in RAM (STATUS gap 8) [U]. A GiB pad
  needs a GiB free on the sending phone.

### Corrections between the sub-audits

- The crypto sub-audit says cable transports "exist (usbmuxd/adb, courier)". Only the courier
  exists. `usbmuxd` and `adb` appear only in comments [R].
- Real pad sizes are 16-256 MiB, not GiB: iOS camera 16 / 32 / 64 MiB, Android camera
  16 / 64 / 256 MiB, receive limit 8 GiB (`transfer.rs:97-106`) [R for the limit; sizes per two
  sub-audits, U-line].

---

## 4. Options

Throughput figures are estimates unless tagged. The TRNG makes about 23-33 MiB/min (STATUS:379),
so 1 GiB is about 31-45 min of camera time before any transfer [R via sub-audits].

| Option | Channel / crypto | Security type | 1 GiB time | Platforms | Effort |
|---|---|---|---|---|---|
| Current QR / TCP over LAN or Android hotspot | Wi-Fi + X25519 + S + XChaCha | PQ-computational while QR unseen; classical if seen | Tens of MB/s, about 1 min [U] | All pairs (iPhone joins Android hotspot) [R] | Built |
| Current code / TCP | Wi-Fi + SPAKE2 + X25519 | Classical-computational only | Same [U] | All | Built |
| Current courier `.vpadx` | Any file path | PQ-computational while S and stored pairing private | Path-bound | iOS, Android | Built |
| **+ ML-KEM-768 in the HKDF** (X-Wing-style hybrid) | Same channels | PQ-computational against passive attack in all modes; code mode still classical against an active attacker | +about 2.3 KB per session, one half-round [U sizes] | All (Rust core) | Low-medium: `ml-kem` 0.3.7 (unaudited) [F] or `libcrux-ml-kem` 0.0.13 (partly verified) [F]; wire v2, vectors, FFI |
| **Pad-keyed re-pairing** (32 old pad bytes into the HKDF) + Wegman-Carter tag on `SHA-256(new pad) || binding` | Same channels | 256-bit symmetric PQ confidentiality; **IT authentication** of the new pad | About 64 pad bytes per meeting | All, second meeting on | Low |
| PQ PAKE for code mode (CPaceOQUAKE) | Same | PQ, active | Larger messages | All | High; draft -03 [S] |
| **Wired Ethernet** (two USB-C Ethernet adapters, short shielded cable, airplane mode) | Cable + current TCP stack | IT against remote eavesdroppers under a physical assumption; XChaCha stays on top | USB 2 phones about 30-40 MB/s, about 30-60 s [U] | iPhone 15+ supports adapters [S]; Android per model [U]; all pairs in principle [U] | Low: link-local hints exist; test interface binding [U] |
| Direct USB-C, Android-Android (AOA) | Cable, no IP, no RF | IT against remote eavesdroppers (physical) | About 30-60 s [U] | Android-Android only; iOS has no app USB host API [S] | Medium: new `Read + Write` transport |
| Android USB tethering (NCM) to iPhone on one C-C cable | Cable + IP | Same as wired Ethernet | Similar [U] | Untested [U] | Low if it works; test first |
| USB-C flash drive, destroyed at the meeting | Physical courier | IT against remote eavesdroppers; drive remanence is the risk | 1-3 min each way [U] | All; exFAT for >4 GiB [U] | Low: courier path exists, needs a non-share-sheet export |
| XOR split over 2 independent channels | e.g. mask over Wi-Fi, masked pad on drive or cable | IT if at least one leg is unobserved; else two independent breaks | 2x bytes; +1 pad of TRNG time (masks must be true random) | All | Medium: share meta, XOR combiner, two-leg UI |
| Animated QR, two-way, in an opaque bag | Screen to camera | IT if no optical or EM capture (physical) | 6-20 h [S rates, U on phones]; 64 MiB about 11-75 min | All | Medium-high |
| Wi-Fi Aware (NAN) | RF + current crypto | Computational | 1-2 min [S] | iOS 26 iPhone-iPhone [F]; Android [F]; cross-OS unproven [S] | Medium; Apple entitlement |
| Wi-Fi Direct | RF | Computational | Fast [U] | Android only | Medium |
| Bluetooth LE | RF | Computational | 2.5-4.6 h [S] | All | Not worth it |
| NFC, UWB, audio | — | — | Hours to years, or no data API [S/U] | — | Not viable |
| Wireless-reciprocity keys, Maurer key agreement, QKD, privacy amplification | — | IT only under models attacked in print, or with special hardware | Days per GiB or impossible [S/U] | Not on stock phones | Not viable |
| Faraday pouch around today's hotspot transfer | RF, attenuated | Still computational; lowers range only | Same | All | Trivial |

---

## 5. Recommendation (ranked)

### Quick wins (days)

1. **Fix the public wording now** (B1). It costs nothing and removes false claims. Proposed text
   is at the end of this section.
2. **Restrict code mode.** Options, in order of strength:
   - remove it for peer pads, or
   - keep it only as a fallback with a visible label "not quantum-safe if recorded", and only on
     link-local or private addresses.
3. **Bind to the meeting** (B4): accept only RFC 1918, link-local, ULA and hotspot addresses in
   hints and on accept. Drop Android rank-3 interfaces. Refuse a typed public IP.
4. **Encrypt the header metadata** (B3): move `meta` into an encrypted first frame under a key
   derived before the header, or under the session key with a two-step header.
5. **Stop persisting pairings by default** (B5): keep S in memory only for TCP. Store a courier
   pairing only when the user picks "courier", in the Keychain or Keystore, with an expiry. Drop it
   on mismatch, failure and abandon. Enforce the `pad_id` dedupe (B7).
6. **Add iOS screen-capture protection** to the QR and verify screens (B6).
7. **Remove dead IPv6 hints** on iOS, or bind a dual-stack listener (B11).

### Crypto upgrades (1-2 weeks each)

8. **Pad-keyed re-pairing plus the Wegman-Carter tag** (second meeting on). It gives 256-bit PQ
   confidentiality in every mode and IT authentication of the new pad. It removes the trust in the
   human compare. Cost: about 64 pad bytes.
9. **ML-KEM-768 hybrid** (`vernam-xfer-2`): add `ss_mlkem` to the HKDF and `ek || ct` to the
   transcript, with length-prefixed parts (B14). For the courier, either put `ek` in the QR or rely
   on S. Pin test vectors. Note: `ml-kem` 0.3.7 says it was never audited [F]; `x-wing` 0.1.1
   implements draft 06 while the draft is at -11 [F]. Check both crates for `unsafe` against the
   project's safe-Rust rule [U].

### The best IT mode to add

10. **"Wired" mode: two USB-C Ethernet adapters and a short shielded cable, both phones in airplane
    mode, QR pairing, current TCP stream.** It is the only cable path that may cover iPhone-iPhone,
    Android-Android and iPhone-Android. It reuses the shipped stack. It takes about a minute per GiB
    [U]. First test: iPhone 15+ to the moto g with two adapters and Wi-Fi off. Also test Android
    NCM tethering to an iPhone on one C-C cable; if it works, no adapters are needed [U].
    - The app should check that the active route is the wired interface and that Wi-Fi, cellular
      and Bluetooth are off before it labels the transfer as wired.
    - Second choice: a USB-C drive destroyed at the meeting, with an export that bypasses the share
      sheet.
    - Optional later: XOR split (mask on one leg, masked pad on the other) for users who trust no
      single channel.

### UI and site wording that is true today

- **The pad itself:** "Messages use a one-time pad. Each pad byte is used once."
- **The swap, today:** "You swap the pad in person. It moves over local Wi-Fi or a hotspot,
  encrypted. The pad is as safe as that encryption and the QR code."
- **QR mode:** "Keep the QR code private. Anyone who sees it and records the transfer could read
  the pad with a future quantum computer."
- **Code mode (if kept):** "Not quantum-safe if recorded. Use the QR code when you can."
- **Courier:** "The file is encrypted. Do not put it in cloud storage or send it through a
  messenger." Do not say "never through any server" while the share sheet offers those targets.
- **After a wired mode ships and is tested:** "Wired swap: the pad never travels by radio." Say
  "information-theoretic" only for the message layer, never for the swap or for a pad at rest.
- **Remove until built:** "a cable" (B1), "Bluetooth is used only for pairing".
- **Change M10** to: "Vernam's message layer does not rest on those assumptions. The pad swap and
  the pad at rest still use standard encryption."

---

## 6. Decisions only Andrew can make

1. **Code mode:** remove it, keep it labelled as not quantum-safe, or replace it later with a PQ
   PAKE.
   Decided 2026-12-09 (Andrew): keep it, labelled "Not quantum-safe if recorded" in every UI; QR stays the
   default (SPEC-v0 5.2).
2. **Internet transfers:** forbid them (local addresses only), or allow them with a label.
3. **Courier:** keep it, restrict it to a drive with no share sheet, or drop it.
4. **The marketing claim:** accept "computational, PQ" for today's swap, or make a wired IT mode a
   launch requirement.
5. **Which ML-KEM crate:** `ml-kem` (unaudited, RustCrypto) or `libcrux-ml-kem` (partly verified,
   may use `unsafe` in SIMD paths [U]), given the safe-Rust and audit preferences.
6. **Hardware:** recommend or ship USB-C Ethernet adapters for wired swaps.
7. **Pad-keyed re-pairing:** spend about 64 pad bytes per meeting on IT authentication.
8. **External review:** commission a cryptographer before any transfer claim goes public.

---

## 7. UNVERIFIED items

- That a quantum computer recovers the code from a recorded SPAKE2 session. This is reasoning, not
  checked against the `spake2` 0.4 source or a paper.
- Grover leaves about 128-bit security for the 256-bit symmetric key.
- ML-KEM-768 sizes (ek 1184 B, ct 1088 B) and QR version 40-L capacity (about 2953 B).
- Whether the `x-wing` combiner changed between draft 06 and draft 11. I did not check `ml-kem`
  or `libcrux-ml-kem` for `unsafe` blocks.
- Every throughput figure, the TRNG rate aside. Animated-QR goodput comes from search summaries.
- iPhone wired-interface binding, Android Ethernet support per model, Android NCM tethering to an
  iPhone, AOA between two phones, and usbmux from an unrooted Android app.
- Cross-OS Wi-Fi Aware, Faraday-pouch attenuation, cable and screen emanation ranges.
- Carrier CGNAT blocking direct cellular reach in code mode.
- Where `pad_tag` appears on the wire. It is a public function of `pad_id`
  (`vernam-ffi/src/pad.rs:599-600`, per the "current" sub-audit).
- File:line references tagged [U-line] in §3. They come from one sub-audit and I did not re-read
  them.
- No mode was run on a device for this audit (STATUS "Not verified" item 11). No cryptographer has
  reviewed the transfer (STATUS item 10).

## Sources

- https://raw.githubusercontent.com/RustCrypto/PAKEs/master/spake2/README.md
- https://crates.io/api/v1/crates/ml-kem
- https://github.com/RustCrypto/KEMs/tree/master/ml-kem
- https://crates.io/api/v1/crates/x-wing
- https://datatracker.ietf.org/doc/draft-connolly-cfrg-xwing-kem/
- https://crates.io/api/v1/crates/libcrux-ml-kem
- https://pereq.eu/blog/ml-kem-verification/
- https://datatracker.ietf.org/doc/draft-vos-cfrg-pqpake/
- https://www.rfc-editor.org/rfc/rfc9382.html
- https://magic-wormhole.readthedocs.io/en/latest/attacks.html
- https://signal.org/blog/spqr/
- https://cloud.google.com/blog/topics/threat-intelligence/russia-targeting-signal-messenger
- https://developer.apple.com/tutorials/data/documentation/wifiaware.json
- https://source.android.com/docs/core/interaction/accessories/aoa
- https://www.macrumors.com/2023/09/22/iphone-15-usb-c-to-ethernet/
- https://support.apple.com/111811
- https://developer.apple.com/forums/thread/756763
- https://www.cs.dartmouth.edu/~xia/papers/mobisys15-hilight.pdf
- https://www.ndss-symposium.org/wp-content/uploads/ndss2021_4B-2_23021_paper.pdf
- https://engineering.purdue.edu/~shreyas/SparcLab/static/pdfs/c/MF_ISCAS_BrokenCable.pdf
- https://ps.tm.kit.edu/downloads/publications/walther20inference.pdf
- Repo: `crates/vernam-transfer/src/{keys,frame,pairing,tcp,courier}.rs`,
  `crates/vernam-ffi/src/transfer.rs`, `docs/SPEC-v0.md` §2.9 and §5,
  vernam-ios `SignalServiceKit/Vernam/Setup/{VernamTransferSession,VernamLocalNetwork}.swift`,
  vernam-android `vernam/src/main/java/chat/vernam/transfer/LocalNet.kt`,
  vernam-android `app/src/main/java/chat/vernam/pad/PadActivity.kt` (changed 2026-12-10: prefix im.vernam -> chat.vernam),
  vernam-desktop `ts/vernam/padPanel.preload.ts`, the site repository's `docs/claims.md` and
  `variants/a/index.html`.
