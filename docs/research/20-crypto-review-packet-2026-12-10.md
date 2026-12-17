# 20. Cryptographer review packet (2026-12-10)

Scope: everything an outside cryptographer needs to review Vernam's cryptography in one sitting.
Vernam is an open-source Signal client (forks of Molly, Signal-iOS and Signal-Desktop) with a
one-time-pad (OTP) layer on top of Signal. The core is the Rust workspace in this repository.

Method: I read the code for every layout below and give `file:line` pointers at commit `539ac4b`.
Where the code and `docs/SPEC-v0.md` differ, the code wins and I say so. No code ran for this
packet. Nothing here has had a cryptographer's review; that is the point of this packet.

Layout note (2026-12-17): pointers were taken at commit 539ac4b in the pre-split workspace.
crates/vernam-otp/ is now https://github.com/andrewschreiber/vernam-otp and crates/vernam-entropy/
is now https://github.com/andrewschreiber/camera-entropy (both tag v0.1.0; line numbers may have
moved).

Evidence tags: **[R]** read in this repo for this packet. **[U]** UNVERIFIED: my reasoning, not
tested and not checked by anyone else. **[S]** stated in SPEC-v0, STATUS or research 12-19.

Read first, if you have more time: `docs/SPEC-v0.md` (2.1-2.10 pad, 4 entropy, 5 transfer),
`docs/STATUS.md` ("Deviations", "Missing", "Not verified"), research 12 and 13 (extractor and
credit model), research 17 (pad sharing audit), research 19 (optical codec).

---

## 1. What we ask

1. Check the constructions in §3 against the claims in §4.
2. Tell us which claims are wrong, which are weaker than stated, and which wording we must drop.
3. Answer the questions in §6. The five that matter most are marked **[top 5]**.

Out of scope: Signal's own protocol (we treat it as a channel), the push service (SPEC §6), UI.

---

## 2. Threat model

### 2.1 Assets

- **Message content** sent under the pad (text, files, control messages).
- **The pad** itself: true-random bytes shared by two parties, held on each of their devices.
- **The pad's integrity**: both parties must hold the same bytes, and nobody else may hold them.

### 2.2 Parties

- Two parties, `I` and `R`. Each is one Signal account. `I` holds the lexicographically smaller
  33-byte serialized ACI identity key (`crates/vernam-otp/src/layout.rs:51-63`) [R].
- A party may have linked devices (a phone and a Desktop). Each device holds the whole pad and
  sends only from its own disjoint sub-range (SPEC 2.10) [S].

### 2.3 Adversaries

| Id | Adversary | Can | Cannot (assumed) |
|---|---|---|---|
| A1 | Signal server or network | See, drop, delay, reorder and replay Signal messages; learn sizes and timing | Break Signal's E2E today |
| A2 | Signal broken (now or later) | Read and inject Signal-layer messages, so read every Vernam envelope and inject forged ones | Learn pad bytes from envelopes |
| A3 | Unbounded, incl. quantum | Everything A2 can, plus break any computational primitive given a recording | Learn what never crossed a channel it saw |
| A4 | Local link during a transfer | Record, relay, inject on the LAN, hotspot or cable; MITM | See the QR or the code (unless A5) |
| A5 | Saw the QR code, the 10-digit code or the sender's screen | Use those secrets with A4's powers | -- |
| A6 | Controls the light the camera sees | Set each pixel's mean signal during entropy capture and calibration | Control shot noise; change the sensor, ISP, driver or firmware |
| A7 | Device thief / forensics after deletion | Read flash, try backups and rollbacks | Recover a key the platform keystore destroyed |

Explicitly out of scope: a compromised device (OS, app, camera firmware). A fake sensor that draws
noise from a generator the attacker knows passes every test (SPEC 4, "ε-secrecy") [S].

### 2.4 Trust anchors

- Signal authenticates **who** sent an envelope. The pad alone cannot tell the two parties apart,
  because both hold every MAC key (SPEC 2.10, "Origin") [S].
- The in-person meeting authenticates a pad transfer: a scanned QR, a typed code, or a screen in a
  closed box, plus a human compare of a verify code (SPEC 5.8) [S].
- The platform keystore authenticates deletion: Android Keystore, iOS Keychain
  `WhenUnlockedThisDeviceOnly`. Desktop has no erasable key storage (SPEC 2.3, audit D9) [S].

---

## 3. Constructions

All integers are little-endian unless stated. `lp(x) = u16 LE len(x) || x`.

### 3.1 Pad layout, lanes and MAC key slots

Regions of a pad of `P` bytes (`crates/vernam-otp/src/layout.rs:107-145`) [R]. Boundaries are
rounded down to a chunk boundary (64 KiB):

| Region | Id | Owner | Share | Smallest block `n_min` |
|---|---|---|---|---|
| `T_IR`, `T_RI` | 1, 2 | I, R | 10 % each | 256 (text) |
| `B_IR`, `B_RI` | 3, 4 | I, R | 38 % each | 65 536 (bulk) |
| `C_IR`, `C_RI` | 5, 6 | I, R | 0.5 % each | 64 (control) |
| `RES` | 7 | per 1 MiB slab, by `GIFT` | rest | 64 |

- **Lane** = one fixed region, one 1 MiB `RES` slab, or one linked-device entry of a split region.
- A lane `[start, start+L)` holds `S = floor(L / (32 + n_min))` MAC key slots at its end. Its
  keystream is `[start, ks_end)` with `ks_end = start + L − 32·S`. Counter `c` (1-based) selects the
  slot at `ks_end + 32·(c − 1)` (`crates/vernam-otp/src/pad.rs:143-165`) [R].
- **Slots are never keystream and never exposed.** This replaced a first design with
  `r || s = pad[offset..offset+32]`, which let an attacker pick an offset whose key bytes lay in
  known keystream (SPEC 2.4 note) [S].
- `RES` slab parity sets the default giver (`I` even, `R` odd). A slab is owned only after a `GIFT`
  control message; slabs extend text and control, never bulk (SPEC 2.1) [S].

### 3.2 Pad at rest (`VPAD1`) and shredding

Not part of the information-theoretic claim; listed because it guards the pad.

- Header 256 bytes: `"VERNPAD1" | version u16 | pad_id [16] | created u64 | total_len u64 |
  chunk_size u32 | entropy_grade u8 | region table at 47 (8 × 18 bytes) | zero fill | hdr_mac at
  224..256` (`crates/vernam-otp/src/header.rs:23-28`). `hdr_mac` = HMAC-SHA256 under a random
  `hdr_key` kept in the state file [R].
- Chunk `i` = ChaCha20-Poly1305 with `key = leaf_key(i)`, **nonce = 0^12**, AAD = `pad_id || i u64`
  (`crates/vernam-otp/src/pad/writer.rs:82-101`, read path `pad.rs:1756`) [R]. Each leaf key seals
  one chunk once; pad bytes are never rewritten.
- Leaf keys come from a GGM tree: children `HKDF-SHA256(ikm = k, info = "vernam-ggm-L" | "-R")`
  (`crates/vernam-otp/src/ggm.rs:28-33`). A chunk whose bytes are all consumed is punctured: its
  covering node is replaced by the sibling subtrees [R].
- The frontier lives in a state file `"VERNST01" || pad_id || id_len u16 || wrap_id || nonce [12]
  || ChaCha20-Poly1305(ct)`, random nonce, sealed under a **fresh wrap key per write** from the
  platform keystore; the old key is destroyed after the new file is durable
  (`crates/vernam-otp/src/state.rs:4-5`, `534-551`) [R].
- Rollback detection: a per-pad monotonic counter in the platform vault, and a second per-pad
  hand-off counter. A rollback across a hand-off **burns** sending (SPEC 2.3, 2.8) [S].

### 3.3 Message encryption (`VENV1`)

Envelope (`crates/vernam-otp/src/envelope.rs:93-171`) [R]:

| Offset | Field | Size | Meaning |
|---|---|---|---|
| 0 | `v` | 1 | 1 |
| 1 | `pad_tag` | 8 | first 8 bytes of SHA-256("vernam-pad-id" + pad_id) (`envelope.rs:67-73`) |
| 9 | `region` | 1 | 1..7 |
| 10 | `epoch` | 4 | sender's epoch for the lane |
| 14 | `offset` | 8 | absolute keystream offset |
| 22 | `bucket` | 1 | 0-3 text (256, 1024, 4096, 16384), 0x40 control (64), 0x80 bulk |
| 23 | `k` (bulk only) | 2 | bulk size `k · 65 536`, `k ≥ 1` |
| 23 or 25 | `counter` | 8 | MAC key slot, 1-based |
| 31 or 33 | `ct` | N | `block XOR pad[offset..offset+N]` |
| end − 16 | `tag` | 16 | Poly1305 |

- Plaintext block = `len u32 || content || zero fill` to N. Bit 31 of `len` = raw DEFLATE, text
  only; uncompressed text ≤ 1 MiB (`envelope.rs:175-227`) [R].
- **Send** (`pad.rs:898-923`, `933-972`) [R]: pick a lane I own; reserve `offset = cursor`,
  `cursor += N`, `counter += 1`; write the state durably and advance the vault counter **before**
  any pad byte is read; never roll back. Then `ct = block XOR ks`, `tag = Poly1305(r || s =
  pad[slot(counter)..+32], header_without_tag || ct)` (`crates/vernam-otp/src/mac.rs:9-12`; RFC
  8439 Poly1305 through the `poly1305` 0.8 crate, `r` clamped). Then everything below the cursor
  and counter is marked consumed (`settle`, `pad.rs:974-980`).
- **Receive** (`pad.rs:1017-1060`, `locate` `1074-1172`) [R]. Reject with no state change: unknown
  `pad_tag`; bucket that does not match the region kind; region (or slab, or entry) not owned by
  the sending party (Signal says who sent it); epoch older than recorded; counter outside the lane;
  range outside the lane's keystream; any byte of the range **or the slot** already consumed
  (`Replay`). Then verify the tag in constant time (`subtle`).
- **Failure budget per slot** (`pad.rs:43-48`, `1219-1250`) [R]: a MAC failure is counted against
  `(region, slot offset)`. The 16th failure burns the slot (`BURN_AFTER = 16`). At most 1024 failing
  slots are remembered; when full, the **oldest is burned, not forgotten**.
- On success: decrypt, mark range and slot consumed, raise the lane's recorded epoch, highest
  offset and highest counter (`accept`, `pad.rs:1174-1186`), interpret, persist. An authentic
  envelope with bad content is consumed and reported as `Dropped`.
- **Streamed attachments** (`crates/vernam-otp/src/pad/stream.rs:37-221`) [R]: two passes over the
  file; the first checks the MAC, the second XORs and checks the MAC again (`MacStream`,
  `mac.rs:20-60`, same tag as one-shot).

**MAC bound as we state it** (SPEC 2.6 step 6) [S]: Poly1305 with a fresh uniform key per message
is a Wegman-Carter MAC; forgery ≤ `8·⌈ℓ/16⌉ / 2^106` per try, ℓ = MAC input length in bytes. With 16
tries per slot:

| Bucket | ℓ (bytes) | Per try | 16 tries |
|---|---|---|---|
| control 64 | 95 | about 2^-100.4 | about 2^-96.4 |
| text 16384 | 16 415 | about 2^-93 | about 2^-89 |
| bulk max (65535 × 64 KiB) | about 2^32 | about 2^-75 | about 2^-71 |

These hold against an unbounded attacker, up to the extractor's ε per pad block (§3.10) [S].

**Control messages** (content `type u8 || body`, `crates/vernam-otp/src/control.rs:81-200`) [R]:
`ACK=1`, `GIFT=2`, `EPOCH=3`, `LOW=4`, `RETIRE=5`, `SPLIT=6`, `REVOKE=7`, `RELEASE=8`, `SUBEPOCH=9`.
They change pad state (slab ownership, epochs, device entries), so they are authenticated like any
envelope. Bodies: SPEC 2.8, 2.10.

### 3.4 The courier and `GIFT`

Two different things share the "move pad" idea; neither sends pad over the internet.

- **`GIFT`** (`control.rs`, SPEC 2.8) moves ownership of a 1 MiB `RES` slab to a party. It moves no
  bytes. Rules: an owner may gift only a slab it never sent from; a `GIFT` is never sent from the
  slab it gives; a received `GIFT` for a peer slab with any consumed byte is refused. A `GIFT` is a
  hand-off for rollback purposes [S].
- **The courier file** `*.vpadx` (`crates/vernam-transfer/src/courier.rs`) [R] is the TCP stream of
  §3.5 written to a file, header mode 3, QR pairing only. It has no fresh receiver key, no `READY`
  and no `CONFIRM`, so a leak of the pairing secrets before the file is read opens it (no forward
  secrecy). It refuses re-pairing (`crates/vernam-ffi/src/transfer.rs:372-379`). **No app may offer
  it** (SPEC 5.10, decided 2026-12-09); the core keeps it for a later hand-carried USB drive mode.
- Why no network pad transfer exists at all (SPEC 5.11): moving pad under pad spends at least as
  many pad bytes as it moves, and `GIFT` rebalances for free. So the computational transfer crypto
  is never exposed to an internet recorder [S].

### 3.5 Transfer wire version 2 (TCP, QR mode)

QR text: `"vernam-xfer:2:" || base64url(secret [32] || x25519_pub [32] || hints)`
(`crates/vernam-transfer/src/pairing.rs:17-63`) [R]. Hints: comma-separated IP literals (≤ 512
bytes, local only, §3.7), and optionally `wifi:<b64 ssid>:<b64 passphrase>` for an Android
hotspot (`pairing.rs:250-279`). The QR is the authenticated out-of-band channel.

Message flow (`crates/vernam-transfer/src/session.rs:1-18`, `118-218`, `255-370`) [R]:

```
S->R header   "VXFR" | 2 | mode u8 | eph_pub [32]               38 bytes, the only clear part
R->S          "VXFE" | 2 | y [32]                                 fresh receiver X25519 (QR/TCP)
R->S READY    r2s index 0, empty                                  key confirmation
S->R META     s2r index 0, sealed
S->R DATA     s2r index 1..n, exactly min(1 MiB, rest) pad bytes each
S->R FINAL    s2r index n+1: total_len u64 || SHA-256(pad) [|| tag 16]
R->S CONFIRM  r2s index 1: SHA-256(pad) [|| tag 16]
```

Key schedule (`crates/vernam-transfer/src/keys.rs:20-28`, `68-108`) [R]:

```
transcript = SHA-256("vernam-xfer-2/transcript" || x25519_pub || u16 len(extra) || extra || header)
             extra = y (QR/TCP) | msg_A || msg_B (code) | empty (courier)
ikm        = lp(secret) || lp(X25519(eph, x25519_pub)) [|| lp(X25519(eph, y))]
okm[128]   = HKDF-SHA256(salt "vernam-xfer-2", ikm, info = transcript)
             [0..32] s2r key, [32..64] r2s key, [64..96] binding, [96..128] key check
```

- Both X25519 outputs must be contributory (`keys.rs:30-36`, `x25519-dalek` 2.0.1) [R].
- Stream: XChaCha20-Poly1305 (`chacha20poly1305` 0.10.1) per direction. Nonce = `dir u8 || index
  u64 LE || 0^15`; AAD = `transcript || frame type u8` (`keys.rs:128-158`) [R]. Frame on the wire =
  `type u8 || ct_len u32 || ct` (`frame.rs:229-236`).
- `META` plaintext (`frame.rs:129-166`) [R]: `chunk_size u32 (= 1 MiB) || total_len u64 || meta_len
  u16 || meta || ref_len u16 || [reference || key_check 32] || zero fill to a multiple of 128`.
  `meta` = `"VMT1" || pad_id [16] || created u64 || entropy_grade u8 || chunk_size u32 ||
  sender_identity [33] || receiver_identity [33]` (`VMD1` for a device copy, SPEC 5.6). The
  receiver refuses a `meta` whose identity keys do not match its own setup before it writes.
- The pairing is single-use: a successful receive burns it (`session.rs:365-367`) [R].
- **Verify code** (`crates/vernam-transfer/src/verify.rs:60-80`) [R]: `v` = first 48 bits
  (big-endian) of `SHA-256("vernam-verify" || pad_hash || binding)`. Shown as 4 BIP-39 words (top 44
  bits) and 12 digits (`v mod 10^12`, about 39.9 bits). The pad is not usable until the user
  confirms a match.

### 3.6 Code mode (SPAKE2)

(`session.rs:156-185` sender, `288-322` receiver) [R]

```
S->R "VXFP" | 2 | msg_A [33]
R->S "VXFP" | 2 | msg_B [33] | x_pub [32]          receiver's fresh X25519 key, in-band
S->R header (mode 2)
ikm = lp(K_spake) || lp(X25519(eph, x))           K_spake replaces the QR secret
```

- `spake2` 0.4.0, `Ed25519Group`, password = the 10 ASCII digits (spaces and dashes stripped,
  `pairing.rs:296-306`), identities `"vernam-xfer-2/sender"` (A) and `"vernam-xfer-2/receiver"` (B)
  (`session.rs:42-46`).
- The code is uniform over 10^10 (about 33.2 bits), from the OS CSPRNG with rejection sampling
  (`pairing.rs:282-293`). One code per attempt.
- **Labelled "Not quantum-safe if recorded"** in every UI (SPEC 5.2): every key input is
  elliptic-curve, so a future quantum computer breaks a recorded session passively [S].

### 3.7 Local-only address policy

(`crates/vernam-transfer/src/addr.rs:60-118`, `tcp.rs:39-120`) [R]

- Allowed: RFC 1918, `169.254/16`, `fe80::/10`, `fc00::/7`, loopback.
- Refused: public, CGNAT `100.64/10`, Tailscale `fd7a:115c:a1e0::/48`, multicast, broadcast,
  unspecified, documentation and reserved ranges. An IPv4-mapped IPv6 address is judged by its IPv4.
- Enforced at QR parse, before any client connect (`tcp.rs:66-68`), and on accept (a non-local peer
  is closed with no banner, `tcp.rs:111`).
- **Necessary, not sufficient** (SPEC 5.11): a VPN can use a private range, and a local host can
  relay from the internet. The apps must advertise only Wi-Fi, hotspot and wired interfaces. This
  is a policy that limits exposure of the computational crypto; it is not a security mechanism a
  cryptographer should rely on [S].

### 3.8 Re-pairing with an existing pad (SPEC 5.14, built 2026-12-10)

When both devices already hold a pad, a new transfer is also keyed with bytes of that pad.

**Byte source** (`crates/vernam-otp/src/pad/repair.rs:48-65`) [R]. The sender reserves one control
block of **its own** control lane, exactly as for an outgoing control envelope (durable reservation
before any read, never rolled back), and marks it consumed at once:

| Bytes | Use |
|---|---|
| keystream `[offset, offset+32)` | `pad_ikm`, into the HKDF |
| keystream `[offset+32, offset+64)` | burned unused |
| slot of `counter` (32 bytes) | `mac_key`, a one-time Poly1305 key |

So each re-pairing spends 96 pad bytes, on success and on failure.

**Reference** (30 bytes, `repair.rs:18-21`, `99-126`) [R]: `version u8 = 1 || pad_tag [8] || region
u8 || epoch u32 || offset u64 || counter u64`. It travels only inside the sealed `META`.

**Receiver** (`repair.rs:75-96`; FFI `crates/vernam-ffi/src/transfer.rs:352-367`, `650-668`) [R]:
check `meta` identities; check the existing pad's role matches the identities; decode the reference
as a control envelope header and run `locate` (the §3.3 reject rules); `accept` it (mark block and
slot consumed, raise the lane's epoch, highest offset and counter); persist; only then read the
bytes.

**Keys** (`keys.rs:110-126`; optical `crates/vernam-optical/src/session.rs:280-292`) [R]:

```
ikm_2   = ikm || lp(pad_ikm)
okm_2   = HKDF-SHA256(salt "vernam-xfer-2", ikm_2,
                      info = SHA-256("vernam-xfer-2/repair" || transcript || u16 len || reference))
          [0..32] s2r, [32..64] r2s, [64..96] binding_2, [96..128] key_check
```

(Optical: salt `"vernam-optical-1"`, label `"vernam-optical-1/repair"`.)

**Order over TCP** (`session.rs:187-217`, `335-364`) [R]: `READY` (first keys) → `META` (first keys,
with reference and `key_check`) → receiver compares `key_check` in constant time → receiver `READY`
under the re-paired keys (r2s index 0; proves it holds the bytes) → `DATA`, `FINAL` under the
re-paired keys → `CONFIRM`.

**Tag** (`crates/vernam-transfer/src/repair.rs:64-75`) [R]:
`tag = Poly1305(mac_key, SHA-256(new pad) || binding_2)`, a 64-byte message. The receiver checks the
sender's tag in `FINAL` (`frame.rs:378-394`) before it sends `CONFIRM`; the sender checks the tag in
`CONFIRM` (`session.rs:209-215`). Bound as stated: `8·⌈64/16⌉/2^106 = 2^-101` per try, one try per
transfer, because the key burns either way [S].

**Failure**: `ExistingPad` for an existing pad on one side only (a receiver with one refuses a
`META` without a reference, so a MITM cannot strip it), another pad, other identity keys, a refused
reference, a wrong `key_check`, or a bad tag [S]. Visible to an observer: a re-paired stream has a
second `READY` and 16-byte longer `FINAL` and `CONFIRM` (SPEC 5.14) [S].

### 3.9 Optical transfer (screen to camera)

Code (`crates/vernam-optical/src/layout.rs`, `rs.rs`; research 19) [R]: tiles of 6 bits (4
brightness bits, 2 Gray-coded hue bits), four 7×7 corner anchors, 24 pilot tiles. Reed-Solomon over
GF(256) (0x11d, `rs.rs:5`), codewords ≤ 255 bytes, interleaved, XOR-whitened by a fixed xorshift32
stream (`layout.rs:305-316`; **not a secret**). `DATA` = 120 × 120 tiles, 48 parity bytes per
codeword, 8 574 message bytes (8 530 pad bytes per frame). `CONTROL` = 32 × 32 tiles, 64 parity, 366
bytes (`layout.rs:47-57`). The code layer carries no security.

Messages (`session.rs:1-38`, `58-77`) [R]. Header = `kind u8 | version u8 = 1 | session id [8]`.

| Message | Dir | Body | Protection |
|---|---|---|---|
| `PAIR` 'P' | S to R, screen | grid u16, parity u8, target_frames u64, payload_len u32, S [32], e [32], checksum [8] = first 8 bytes of SHA-256("vernam-optical-1/pair" + body) | **clear**, checksum only (`session.rs:403-408`, `470-480`) |
| `HELLO` 'H' | R to S | y [32], then an AEAD tag over an empty plaintext with AAD = transcript + header | first r2s key (`session.rs:926-975`) |
| `META` 'M' | S to R | meta_len u16, meta (at most 320 bytes), and when re-pairing: ref_len u16, reference, key_check [32] | first s2r key, seq 0 |
| `DATA` 'D' | S to R | watermark u64, payload_len pad bytes | seq = frame index |
| `IDLE` 'I' | S to R | watermark u64, next_index u64 | seq = watermark |
| `ACK` 'A' | R to S | meta_ok u8, base u64, end u64, bitmap [64] (512 frames) | seq = ACK counter |
| `END` 'E' | S to R | frame count u64, target u64, pad hash [32], and when re-pairing: tag [16] | seq 0 |
| `DONE` 'F' | R to S | pad hash [32], and when re-pairing: tag [16] | seq 0 |

Keys (`session.rs:219-250`) [R]: `transcript = SHA-256("vernam-optical-1/transcript" || PAIR ||
y)`; `okm[128] = HKDF-SHA256(salt "vernam-optical-1", lp(S) || lp(X25519(e, y)), info =
transcript)`. XChaCha20-Poly1305; nonce = `dir || kind || seq u64 || 0` (`session.rs:263-270`); AAD
= `transcript || kind | version | session | seq | ct_len` (`session.rs:294-318`). Message bytes are
`header | seq u64 | ct_len u16 | ct`.

- **Loss** [R]: a data frame is shown once and never repeated. Each `ACK` commits the receiver to
  an answer for every index in `[base, end)`; a frame arriving after an `ACK` called it lost is
  dropped. The pad on both sides = the first `target_frames` frames acknowledged as received, in
  index order (`on_ack`, `session.rs:685-736`).
- **Back channel**: `ACK` and `DONE` travel as `CONTROL` frames on the receiver's screen, or over a
  local link. Pad bytes never go over a radio; an `ACK` holds indexes only [S].
- **Nonce uniqueness of `IDLE`** rests on an invariant, not on a counter [U]: while the oldest
  unresolved frame `f` stays first, `needs_payload()` (`session.rs:537-542`) stays false, so
  `next_index` cannot change under the same `seq = f`. I checked this by reading only.
- The security assumption is physical: both phones face to face in a closed opaque box. Anyone who
  saw the sender's screen has `S` and the clear `PAIR`, and then only X25519 protects the stream.

### 3.10 Camera TRNG and its health tests (`vernam-entropy`)

Summary only; SPEC §4 is the full text, research 12 and 13 the analysis.

- **Symbol**: same pixel, two disjoint raw Bayer frames, `d = v1 − v0`, quantized by the measured
  digital-gain step; symbol = low 8 bits of `round(d/step)`. Only the planes calibration marks
  clean (iPhone: red); low-noise pixels masked [S].
- **Credit** per 4 096-symbol block: `k = ⌊0.5 · Σ h_symbol − leak⌋`
  (`crates/vernam-entropy/src/generator.rs:1259`) [R], `h` from a shot-noise-only model, worst case
  over the grid offset, at the lower of two signal lower bounds (previous pair, current pair at
  z = 3; a symbol whose bin the current pair set loses 0.5 bit, `generator.rs:413`). Leak =
  `5·(⌈log2(n+1)⌉ + 1) + L + 1` bits (`generator.rs:634-639`): pass/fail and `m`, four later blocks,
  the next pair's check outcomes (`L`), 1 bit coupling slack [S].
- **Extractor**: Toeplitz hashing with **one fixed public seed**, `SHA-256("Vernam Toeplitz seed
  v1" || be64(i))` concatenated (`crates/vernam-entropy/src/toeplitz.rs:54-61`, `90`, `147`) [R].
  `m = ⌊k − 2·64 − 64 + 2⌋ = ⌊k − 190⌋` for ε = 2^-64 and δ = 2^-64 (share of bad seeds, by
  Markov on Δ²) (`toeplitz.rs:68-80`) [R]. The claim per block is (k, m, ε, δ, seed id "v1") [S].
- **Health tests** on every block (SPEC 4) [S]: SP 800-90B RCT (C = 1 + ⌈20/H⌉) and APT (W = 512) per
  half-bit class of `h` (`crates/vernam-entropy/src/health.rs:21-33`); photon-transfer slope and
  Fano factor (overall and per bin), with gross (hard) and soft (counted) tiers; digital-gain comb
  per pair (`health.rs:284-298`); duplicate and near-duplicate frames; sample reuse against the
  previous pair (`corr_tail`, `health.rs:240`); settings match; clipping; scene change; bin
  coverage. Counted alarms use a Chernoff bound with threshold 2^-40 (`health.rs:102-175`); 16
  consecutive failures halt.
- **Frame ledger** across sessions (`crates/vernam-entropy/src/ledger.rs:103`) [R]: four 16-byte
  digests per frame (one per CFA phase), `SHA-256("Vernam frame phase digest v2" || be32 w || be32 h
  || p || samples)[..16]`. A replayed phase fails hard. Digests are synced to disk before any byte
  leaves [S].
- **Grades**: 0 = physical TRNG with every session check passed (the only grade we call a one-time
  pad); 1 = TRNG XOR CSPRNG; 2 = CSPRNG only (`PadSource::csprng`,
  `crates/vernam-ffi/src/pad.rs:484-498`). The grade travels in `meta` and the pad header [R].

---

## 4. The claims we make

None of these is reviewed. Each row says what the claim rests on.

| Component | Claim | Kind | Rests on |
|---|---|---|---|
| Message confidentiality (`VENV1`, grade 0) | ε-secure, not perfect secrecy | **Information-theoretic** | Pad secret; extractor ε per block under the physical model; δ exception per session (SPEC 4) |
| Message authentication (`VENV1`) | Forgery ≤ table in §3.3 | **Information-theoretic** | Uniform one-time slot key; at most one honest tag per slot; ≤ 16 tries per slot |
| Grades 1 and 2 | Not called a one-time pad | Computational | OS CSPRNG |
| Pad at rest, shredding | Deleted pad unrecoverable | Computational + platform | ChaCha20-Poly1305, HKDF GGM tree, keystore key destruction (not on Desktop) |
| Transfer, QR over TCP | Post-quantum **only while nobody saw the QR** | Computational | 256-bit `S` through HKDF-SHA256 (about 128-bit under Grover); else X25519 |
| Transfer, code mode | **Not quantum-safe if recorded** | Computational, classical | SPAKE2 over Ed25519, X25519 |
| Courier (core only) | PQ while `S` and stored pairings stay secret; no forward secrecy | Computational | `S`, X25519 |
| Optical | IT "as long as nobody else sees the sender's screen" (SPEC 5.13); not PQ if the screen was recorded | Physical channel secrecy, then computational | Closed box; else `S` + X25519 |
| Wired | Same as TCP; a cable is just a local link | Computational | As QR/code |
| Re-pairing confidentiality | PQ even if X25519, SPAKE2 or the QR secret broke | Computational, symmetric | 256 bits of unused pad in HKDF-SHA256 |
| Re-pairing authentication | A key-breaker still cannot make a receiver accept another pad; 2^-101 per try | IT tag over a **hash** of the pad | Uniform slot key; SHA-256 collision resistance for the pad itself [U] |
| Verify code | A match proves one session between the two devices, against anyone without `S` or the code | Computational, human | 44-bit words or about 39.9-bit digits, human diligence |

**No transfer mode is information-theoretic.** Every mode sends the pad as XChaCha20-Poly1305
ciphertext under one 256-bit key; an unbounded recorder can search it (research 17 §1) [S]. The
optical claim is IT only in the sense that an adversary who saw nothing has no ciphertext to attack.

---

## 5. Known weaknesses (already listed in STATUS, SPEC or research)

Pad and messages:

- W1. Rollback resistance is weak on phones: Android's public SDK cannot request rollback-resistant
  Keystore keys; the iOS Keychain counter rolls back with the Keychain. A full-device rollback is
  found only by a peer `ACK` (STATUS gap 7) [S].
- W2. A false `ACK` can burn a copy with no rollback (one `RES` receive epoch per copy, audit A7;
  a new device copy's re-derived highest offset) (STATUS, "Audit 2026-12-07") [S].
- W3. Desktop shredding is overwrite and unlink of a file sealed by one long-lived `safeStorage`
  key; APFS snapshots and SSDs can keep it (audit D9) [S].
- W4. The hand-off counter is not forgotten on shred (STATUS, audit follow-ups) [S].
- W5. Lengths: text buckets leak a size class; a bulk envelope leaks size to 64 KiB; the Signal
  carrier and CDN see sizes and timing (SPEC 2.5, 3) [S].
  **Narrowed 2026-12-16:** text was DEFLATE-compressed before its bucket was chosen, so near a
  bucket edge the bucket also leaked how well the content compressed (a CRIME-style leak, found
  in the library review). Compression is removed; the bucket now follows the plaintext length
  only (SPEC 2.5, vernam-otp Spec note 20). The size class itself still leaks.
- W6. The 16-try budget and the burn-oldest rule let anyone who can inject Signal messages as the
  peer burn slots (availability only) [U].
  **Part fixed 2026-12-16:** each burn was also one more consumed interval, so forged envelopes
  on non-adjacent slots grew the state file (16 bytes each) without a bound but the pad size.
  Burned slots are now a bitmap per lane (state format 6), so the state holds at most the 1024
  failure records and one bit per slot. The availability loss itself is unchanged. Also stated
  2026-12-16: the failure count is written after the MAC check, not before, so a failed state
  write or a process killed between the check and the write gives that try back after a reopen
  (`k` such events give up to `16 + k` tries on a slot; vernam-otp README, `BURN_AFTER`).
- W6a. **Two handles on one pad directory** (library review 2026-12-16) would send from the same
  offset and MAC key slot. **Fixed 2026-12-16:** vernam-otp takes an exclusive OS file lock on
  the pad directory (`File::try_lock`) for the life of a `Pad`, so a second open in the same
  process or another one fails; the state-file hash check stays behind it.

Transfer:

- W7. No transfer mode is IT; code mode has no PQ input; optical has no ML-KEM hybrid (research 17
  §1, SPEC 5.2, 5.13) [S].
- W8. The verify compare comes after the whole pad has crossed; there is no commit-before-reveal
  step, and grinding by an attacker who knows `S` was not analysed (research 17 B8) [S].
- W9. The identity check in `meta` is not authentication: identity keys are public (B10) [S].
- W10. Courier: no forward secrecy, no `pad_id` dedupe; not offered in apps (B7, SPEC 5.10) [S].
- W11. The pad length shows in the stream size; a re-paired stream shows that the devices met
  before (SPEC 5.5, 5.14) [S].
- W12. The local-address check is necessary, not sufficient (SPEC 5.11) [S].
- W13. LAN denial of service and asymmetric completion (B12, B13) [S].

Entropy:

- W14. **Adaptive sources are open**: the seed is fixed and public, and for any fixed linear
  extractor there are k-sources that defeat it. Whether an attacker who controls the light can
  build one is unsettled (SPEC 4, "Adaptive sources") [S].
- W15. Health-check selection: the bounds treat the source as unconditioned, but the generator
  drops pixels, pairs and blocks on tests of their own data; the 1-bit pass charge covers
  P(pass) ≥ ½ only (research 13 gap 3) [S].
- W16. No per-pixel floor on the current pair; crosstalk and image lag are not bounded; the equal-
  pixel excess p₀ on the iPhone 13 mini is unexplained; one δ for every device needs a fixed set of
  device profiles (SPEC 4, "Open conditions") [S].
- W17. The coupling slack `G ≤ 1` does not hold exactly; 1 bit per block is a numerical bound under
  the model, not a proof (SPEC 4, "Two signal bounds") [S].
- W18. The frame ledger is per device and lost on reinstall; a near-replay with a known XOR δ gives
  `pad1 ⊕ pad2 = T(δ)` (SPEC 4, "Frame ledger") [S].

Found while writing this packet (read only; no test ran; not in STATUS yet) [U]:

- W19. **The re-pairing reference changes receiver state before anything proves pad knowledge.**
  `accept_repair_bytes` (`crates/vernam-otp/src/pad/repair.rs:80-84`) runs `accept`
  (`pad.rs:1174-1186`), which raises the lane's recorded epoch to `max(recorded, reference.epoch)`,
  raises the highest offset and counter, and may mark the lane's tail dead (`receiver_tail`,
  `pad.rs:888-896`). The reference is authenticated only by the first-stage transfer keys; the
  `key_check` comes after. So anyone who holds those keys (A5 with an active link, or a quantum
  attacker active in code mode) can send `epoch = 2^32 − 1` and an offset near the lane end. If my
  reading is right, every later control envelope from the peer in that lane then fails
  `StaleEpoch` on this device. That is denial of service, not a confidentiality break.
  **Fixed 2026-12-10, and worse than described here.** A second review (Codex) found the larger
  effect: the victim's next authentic `ACK` carries the forged epoch or offset, and the honest
  peer's `apply_control` reads it as a rollback and burns its whole sending half
  (`epoch_skip(burn = true)`). A unit test reproduced it before the fix
  (`forged_repair_reference_cannot_burn_the_peer`: a used block with `epoch + 1`, and a block
  past the sender's cursor). Now `accept_repair_bytes` marks only the 64-byte block and its MAC
  key slot consumed (still durably, before the read, so a failed attempt cannot be replayed),
  and the new `confirm_repair_bytes` raises the epoch, highest offset and counter only after the
  transfer succeeded (key check and tag). The FFI receivers call it then. SPEC 5.14 "Receiver
  accounting" follows. A forged reference can still burn one block of the receiver's copy (the
  peer's later envelope at that range is refused as `Replay`): one lost message, not a burn.
- W20. **The receiver's re-pairing tag is the sender's tag.** Both are `Poly1305(mac_key, pad_hash
  || binding_2)`, and the receiver sends it only after the sender's tag verified, so the hashes are
  equal and so are the tags (`frame.rs:378-394`, `session.rs:359-364`). The sender's check of
  `CONFIRM` therefore proves only what the AEAD on `CONFIRM` proves. This does not hurt the
  receiver's guarantee; it means the "both sides check a tag" wording overstates the sender side.
  **Clarified 2026-12-10:** SPEC 5.14 "Tag" and the `vernam-transfer` module comment now say the
  echo is a reflection of the same tag, and that the re-paired AEAD on `READY` and `CONFIRM` is
  what proves the receiver to the sender. They also say the tag is information-theoretic for its
  64-byte message and the new pad's integrity rests on SHA-256 second-preimage resistance.

---

## 6. Questions for the reviewer

Pad and message layer:

1. **[top 5]** Is the slot-pool Wegman-Carter construction (§3.3) sound as stated? In particular:
   the forger may choose `offset`, `bucket` and `epoch` freely under one slot key, after it has
   held back the one honest envelope for that slot; it gets 16 tries per slot, and the 1024-record
   table burns the oldest slot when full. Is `16 · 8·⌈ℓ/16⌉ / 2^106` the right bound, and does
   the extractor's ε add per key or per block?
2. Does the two-pass streamed attachment (MAC pass, then XOR pass with a second MAC check,
   `pad/stream.rs`) open any gap, for example a file that changes between the passes?
3. Is it safe that the MAC covers the header but the receive checks (epoch, range, consumed set)
   run before the MAC, so a forged header can probe state without spending a try? (Rejections
   before the MAC change nothing; `locate`, `pad.rs:1074`.)
4. Are the control messages (`EPOCH`, `SPLIT`, `REVOKE`, `RELEASE`, `GIFT`) a safe use of
   IT-authenticated but replay-limited messages, given Signal can drop and reorder them?
5. Is nonce `0^12` with one HKDF-GGM leaf key per 64 KiB chunk acceptable for the at-rest pad,
   given chunks are written once and never rewritten (`pad/writer.rs:82-101`)?

Transfer:

6. **[top 5]** The re-pairing tag authenticates `SHA-256(new pad) || binding_2`, not the pad. Is it
   correct to call this an information-theoretic guarantee? We think the honest wording is "IT
   for the 64-byte message, SHA-256 collision resistance for the pad". Is a different construction
   worth it (for example a Wegman-Carter MAC over the whole pad, keyed from more existing pad)?
7. **[top 5]** W19: should the reference be authenticated by the existing pad before any receiver
   state changes (for example a Poly1305 tag over the reference under the slot key, or a
   `key_check` that the receiver verifies before `accept`)? Or should `accept_repair_bytes` skip
   the epoch and tail updates?
8. Is the HKDF schedule sound: length-prefixed `ikm` parts, `salt` per protocol, `info` = a
   transcript hash, 128 bytes split four ways, and the re-paired expansion that appends `lp(pad_ikm)`
   to the same `ikm` and chains the first transcript into the new `info`?
9. Is "QR mode is post-quantum while nobody saw the QR" right, given the 256-bit `S` enters only
   through HKDF-SHA256 with two X25519 outputs? Is 128-bit Grover security the right figure?
10. Code mode: is our use of `spake2` 0.4.0 sound (Ed25519 group, the password as 10 ASCII digits,
    the fixed identities, the receiver X25519 key sent beside `msg_B` and bound only through the
    transcript)? The crate's own README says it has not been audited. Is one online guess per
    session at 10^-10 the real bound?
11. **[top 5]** Verify code: 44 bits (words) or about 39.9 bits (digits) of `SHA-256("vernam-verify"
    || pad_hash || binding)`, compared after the pad has crossed. Can an attacker who knows `S` (or
    the code) grind its side of the session to match codes in the two spliced sessions? Is a
    commit-before-reveal step needed (research 17 B8)?
12. Is the nonce `dir || index u64 || 0^15` with one XChaCha20-Poly1305 key per direction safe across
    the two key sets of a re-paired session (both use r2s index 0 for `READY`, under different
    keys)?
13. Does `META` padding to 128 bytes, plus the visible frame count, leak anything beyond the pad
    length and the fact of re-pairing?

Optical:

14. Is the optical key schedule (clear `PAIR` with `S` and `e`, `HELLO` with `y` and a tag) sound
    against an attacker who can inject frames into the camera's view but did not see the sender's
    screen?
15. The optical nonce is `dir || kind || seq`. `IDLE` uses `seq = watermark` and relies on an
    invariant (§3.9) for uniqueness. Is that acceptable, or must every sealed message get a strict
    counter?
16. Is "information-theoretic as long as nobody else sees the sender's screen" an honest claim when
    the frames are XChaCha20-sealed under a key derived from a secret shown on that screen?

Entropy:

17. **[top 5]** **The fixed public Toeplitz seed** (W14). Is the ε claim defensible against an attacker who sets
    each pixel's mean signal after the seed is public? Should we move now to a per-device seed from
    the OS CSPRNG at calibration, or a two-source construction?
18. Is the leak accounting (§3.10, SPEC 4 "What a block publishes") complete? Is the
    "average-case min-entropy loses at most b bits per b-bit published value" step applied
    correctly when the published values depend on later blocks?
19. Is the Markov-on-Δ² step (`m = k − 190` for ε = δ = 2^-64) correct, and is the session-level
    hybrid argument (`union_eps_log2 = log2 N − 64`) correct with one δ per session?
20. W15: is the proposed repair (test only data that is not extracted, halt instead of drop)
    enough to remove the selection gap?

Claims:

21. Which sentences in §4 must change before we say them in public?

The five I think matter most are 1, 6, 7, 11 and 17.

---

## 7. File map

| Area | Files |
|---|---|
| Pad, envelope, MAC | `crates/vernam-otp/src/{layout,envelope,mac,pad,control,header,ggm,state}.rs`, `pad/{repair,stream,writer,split,device}.rs` |
| Transfer | `crates/vernam-transfer/src/{keys,frame,session,pairing,repair,verify,addr,tcp,courier}.rs` |
| Optical | `crates/vernam-optical/src/{session,layout,rs,decode,finder}.rs` |
| Entropy | `crates/vernam-entropy/src/{generator,health,toeplitz,ledger,model,calibration}.rs` |
| App-facing glue | `crates/vernam-ffi/src/{transfer,optical,pad,entropy}.rs` |

Dependency versions (from `Cargo.lock`) [R]: `poly1305` 0.8.0, `chacha20poly1305` 0.10.1,
`x25519-dalek` 2.0.1, `curve25519-dalek` 4.1.3, `spake2` 0.4.0, `hkdf` 0.12, `sha2` 0.10.

## 8. What is not verified

- No code ran for this packet. The line numbers are from commit `539ac4b`.
- W19 and W20 are my readings of the code. I did not write a test for either. (Later the same
  day W19 was reproduced by a unit test and fixed, and W20 was clarified; see §5.)
- The §3.9 `IDLE` invariant is my reading. I did not test it.
- The MAC bounds in §3.3 are SPEC's figures; I re-did the arithmetic only.
- Almost nothing ran on a phone (STATUS, "Not verified" 11). Re-pairing ran only in tests over
  localhost and at the optical message level (STATUS 17).
