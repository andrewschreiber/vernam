# Vernam

A new project Andrew started on 2026-12-06: **a Signal client in the spirit of Molly that adds a
one-time-pad (OTP) layer**. Pads are true random bytes generated on the device (raw camera sensor
noise first), exchanged in person over a local link only (Wi-Fi, a hotspot or a cable; never the
internet, SPEC §5.11, decided 2026-12-09), and
consumed by messages that also ride Signal's normal encryption. Fully open source. Targets iOS,
Android, macOS, Windows and Linux. Code: this repository.

The background research is reports 01 to 06 in `docs/research/` (all 2026-12-06). Nothing below has had a cryptographer's review.

## What Vernam honestly adds over Signal

Signal already resists harvest-now-decrypt-later: PQXDH (2023) and the SPQR "triple ratchet" with
ML-KEM-768 (2025). Vernam's real addition is **confidentiality with no computational assumption**
for pad-protected content, plus an independent integrity layer. It does **not** hide metadata
(that stays Signal's), and it does not survive a seized, unlocked device: an unused pad on a seized
phone exposes future messages. The docs must say this up front; the "crypto unicorns" critique
(Bonneau) is the bar.

## Architecture (decided 2026-12-06)

**Andrew's decision (2026-12-06): fork the official clients.**
- **Android:** fork Molly (`mollyim-android`). This is a fork of a fork.
- **iOS:** fork Signal-iOS.
- **iOS background delivery:** add APNs support to Molly's push server, MollySocket, and host it
  ourselves.
- **License:** AGPL-3.0 is accepted.

This reverses the research recommendation of a shared Rust core with native UIs (below, kept for
the record). The reasons: the fork path ships real clients with full Signal features from day one,
and an APNs-capable MollySocket that we host removes the iOS push blocker. The cost is upstream
merge work on two forks. Desktop was left open here; it later became a third fork, of
Signal-Desktop (`docs/integration/desktop.md`).

### Feasibility of the fork path (research report 06, 2026-12-06)

- **MollySocket** (Rust, AGPL, last release 1.7.1 on 2026-03-25) is a separate linked device that
  Molly creates with `fetchesMessages=true`. It decodes only the `Envelope`, has no keys, and
  pushes `{"urgent":true}` to an endpoint.
- **⚠ A MollySocket operator holds account-takeover power.** Its README says the operator can
  delete the account, change the recovery key, take the account over and remove registration lock.
  It also sees per-message timing and ciphertext lengths. **Hosting it for users means holding
  that power over them.** It needs a threat model, explicit consent, and a self-host path. The OTP
  layer still protects pad content after a takeover (the pad is not on the new device), but
  everything else is exposed.
- **APNs:** nobody has built it. The report recommends a **separate APNs gateway, not a MollySocket
  patch**. The iOS app registers a gateway URL as its MollySocket endpoint. The gateway maps it to
  the APNs token and sends Signal's own shape: `alert` + `mutable-content`, priority 10, no content.
  It returns 410 on a dead token. The gateway alone learns only "a push at time T".
- **Signal-iOS fork:** registration already supports `fetchesMessages=true` with no APNs token.
  The fork must never call `PUT /v1/accounts/apn` (Signal pushes with one key and one bundle id).
  `SIGNAL_BUNDLEID_PREFIX` moves bundle ids, App Group and keychain group together. Signal's
  `usernotifications.filtering` entitlement needs Apple approval; without it, every push must show
  a generic visible notification. The NSE is killed after 30 s.
- **Only a primary device can create the MollySocket linked device**, so the iOS app must be the
  primary or another primary must do it.
- **Builds expire:** Signal-iOS `AppExpiry` expires a build 90 days after its build date, and the
  server answers 499. Upstream merges are mandatory, not optional.
- **Prior fork:** `kirikakaese/Ivy` (created 2026-10-15) is the only Signal-iOS fork on production
  Signal found. It has no push and plans a relay.
- **Molly's diff** vs `upstream-stable`: 1725 commits, 3436 files, ~+58k/−105k lines. Estimate (not
  measured): half a day to 2 days a week per fork. Keep the OTP code in its own module with few
  hook points.
- **Desktop:** Signal-Desktop (Electron) always uses `fetchesMessages=true`, so it needs no push.
  Each linked device needs its own pad ranges; the MollySocket device is excluded from pad
  accounting.
- Not verified: Apple's NSE memory limit (~24 MB) and silent-push throttling (forum evidence only).

### Superseded recommendation (research, 2026-12-06)

- **One shared Rust core, native UIs; not three forks.** Upstream churn makes forks expensive:
  266 / 341 / 218 / 98 commits in 28 days for Signal-Android / iOS / Desktop / libsignal.
  Molly (Android only, ~3–4 people) already lags upstream with 78- and 113-day release gaps in 2026.
- Core = libsignal + a vendored libsignal-service-rs + a new `vernam-otp` crate (pad store, framing, MAC, shredding) + `vernam-entropy`
  (extractor, health tests). Presage, signal-cli and gurk-rs are active references; Axolotl is
  archived. libsignal's README says "use outside of Signal is unsupported".
- **Order:** a carrier spike first, then desktop, then Android (UnifiedPush), then iOS. Keep a
  Molly-style Android fork as the fallback.
- **iOS push is the hard blocker.** Signal-iOS's BUILDING.md says push works only with Signal's
  production certificate, so a third-party iOS client has no normal background delivery. (The
  2026-12-06 decision answered this with our own hosted MollySocket that sends APNs. Reversed
  2026-12-11: Vernam runs no hosted MollySocket, only the push-gateway that sends APNs; the user
  runs MollySocket.)

## Carrying OTP inside Signal (open)

`SignalService.proto` has no extension range. Options: body text (1000-character UI cap, ugly for
normal users), an attachment, or an extra protobuf field. **How official clients treat unknown
fields is not verified**; it decides what a non-Vernam recipient sees. The first spike tests this
against official Android, iOS and Desktop.

## Pad generation (entropy)

| Platform | Plan |
|---|---|
| iOS | **Go.** Bayer RAW via AVFoundation; use the red plane only (Apple filters the other three); lit flat scene or face-down on the phone's own screen light. Our iPhone 17 measurement: >4 bits per red difference quantum-only when lit, ~1.5 dark (rests on read noise). |
| Android | **Conditional go.** Camera2 `RAW_SENSOR` + manual control + `NOISE_REDUCTION_MODE_OFF`; whether each OEM honours it is unverified. Ship a runtime probe + photon-transfer test per device, not an allow-list. Use Camera2, not CameraX. |
| macOS / Windows / Linux | **Receive the pad from a phone**, or a USB TRNG (Infinite Noise, TrueRNG) as an XORed source. Webcams give ISP-denoised YUV/MJPEG: credit zero quantum entropy. |

- **Extractor:** seeded Toeplitz hashing, output m = k − 2·log2(1/ε), ε = 2^-64 (2^-128 for a root
  pad). The seed must be uniform and independent of the source but need not be secret; take it from
  the OS CSPRNG per block, never from earlier pad. SHA conditioning gives only a computational claim.
- **Health tests, live:** SP 800-90B repetition count (C = 11 at H = 2, α = 2^-20) and adaptive
  proportion (W = 512), plus a variance-vs-mean photon-transfer fit (shot-noise variance must scale
  with signal; no dither does), a Fano-factor check and a digital-gain comb check.
- **Rate:** the iPhone red plane is ~47M differences/s, so the pre-extraction ceiling is MB/s. A 1 GB
  pad should take minutes, not days. This is an inference; on-device extraction throughput is not
  measured. (The protocol report's "1 GB needs a hardware TRNG" used the Mac's 0.29 MB/h PMU source,
  not the camera.)
- Prior art: Sanguinetti et al. PRX 2014 (phone camera QRNG), ID Quantique's LED+CMOS chip. No
  2021–2026 smartphone-camera QRNG paper with a min-entropy analysis was found.

## Local pad transfer

**Every channel carries only ciphertext.** Vernam's own layer authenticates the link: a QR-code
secret or a PAKE with a short authentication string (the Magic Wormhole / SPAKE2 idea, without its
servers), AEAD-encrypted chunks, then a pad-hash comparison on both screens.

- **AirDrop cannot guarantee "never touches a network":** since iOS 17.1 a transfer can continue over
  iCloud/cellular when devices move apart, and an app cannot turn that off. Its sender hashes are
  also reversible (the 2024 China findings). Fine as a ciphertext courier only.
- **Bluetooth is for the handshake only:** ~60–120 KB/s, so 1 GB is 2.5–4.6 hours.
- **USB:** usbmuxd/libimobiledevice reach an iOS app's file-sharing Documents from Mac, Windows and
  Linux; Android via ADB/MTP. Phone-to-phone USB-C mostly does not move data (unverified).
- **iPhone↔Android:** Android `LocalOnlyHotspot` + a LocalSend-style HTTPS transport + our auth.
  iOS 26 Wi-Fi Aware exists (iPhone 12+) but Android pairing reports fail. Pixel Quick Share↔AirDrop
  (Nov 2025) has no third-party API.
- **LocalSend** (Apache-2.0, all five platforms) is a good transport shape, but its spec ignores the
  cert fingerprint in HTTPS mode: no defence against an active LAN attacker. Reuse the shape, not
  the trust.
- Animated QR: keys and hashes only (1 GB would take days).

## Protocol strawman (in the OTP report, section "STRAWMAN")

- Roles from comparing Signal identity keys. The pad splits into per-direction text, bulk and control
  pools plus a reserve; 1 MiB slabs can be gifted between directions without conflict.
- Envelope inside the Signal payload: pad id, region, offset, length bucket, counter, ciphertext,
  16-byte tag. Messages pad to length buckets; text is compressed first.
- **MAC:** a Poly1305-style one-time polynomial MAC keyed by 32 pad bytes per message (forgery ~2^-99
  for a text). Prior art falls short here: Jericho's "IT MAC" is `H(K||M)` with a computational hash.
- **Rollback is the VENONA risk:** cursors are monotonic and fsynced before send; pad state is
  excluded from backups; a detected restore or clone skips to a new 64 MiB epoch.
- **Deletion:** overwrite does not work on flash (Wei et al., FAST 2011). Crypto-shred: per-chunk
  AEAD keys in a puncturable key tree wrapped by the platform keystore. Android Keystore deletion is
  secure only with rollback resistance; iOS per-file key destruction is unverified.
- **Attachments** need an explicit per-item "pad-protected vs Signal-only" label: wrapping only
  Signal's attachment key in OTP gives the file no IT protection.
- Budget at 500 MB per direction: ~24 years of 200 texts/day; ~333 days of 5 photos/day; ~46 hours
  of voice; ~8 minutes of 1080p video.

## Legal, licensing, naming

- Signal clients and libsignal are **AGPL-3.0**; Vernam must stay AGPL and publish source. App Store
  distribution of a third-party AGPL fork is a real risk (VLC 2011). Android: copy Molly's path
  (own F-Droid repo, GitHub Releases, Accrescent, reproducible builds).
- Using Signal's servers rests on **tolerance, not permission**: the ToS bars "unauthorized" use and
  the trademark; Moxie asked LibreSignal to stop in 2016; no enforcement against Molly or signal-cli
  was found. Say "unofficial, not affiliated" plainly, as Molly's LEGAL.md does.
- **Name conflicts exist** in the OTP niche: `dag0310/vernam` (a GPL pseudo-OTP messenger), a
  "Vernam Cipher" Android app, and a Play developer named "Vernam". No trademark search was run.
- Export: public open-source crypto is outside the EAR under 742.15(b); a BIS email is still needed
  for "non-standard cryptography", and whether OTP counts is unverified (sending one is cheap).
- **Novelty:** no app was found that adds an in-person, true-random OTP layer on top of Signal.
  Closest: Zendo (2015, AES-wrapped "pads"; check its patent), BeProg (closed), dag0310/vernam.
- Funding: NLnet is realistic (it funded Molly and Briar); NLnet rejects LLM-generated work.

## Next steps

1. Fork `mollyim-android` and `Signal-iOS`; get each building under our own app ID.
2. Carrier spike: from the Molly fork, send framed payloads to official Android, iOS and Desktop;
   record what each shows for an unknown field, an attachment and body text.
3. MollySocket + APNs gateway: decide who hosts MollySocket (takeover power, see above), then build the gateway.
4. Port the iPhone camera probe (an unpublished probe) into the iOS fork with Toeplitz +
   health tests; measure on-device throughput; run the Android Camera2 RAW probe. A shared Rust
   `vernam-otp` / `vernam-entropy` library is still a candidate for code both forks call.
5. Decide the name (conflict check). The desktop path is decided: a Signal-Desktop fork.
6. Get a cryptographer to review the strawman before any user sees "OTP".
