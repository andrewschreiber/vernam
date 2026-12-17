# Vernam v0 specification (working draft, 2026-12-06)

This is the contract between the crates and the two client forks. It narrows the research
strawman (`docs/research/02-otp-protocol-design.md`, section STRAWMAN) into concrete v0 choices.
**Nothing here has had a cryptographer's review.** Change this file when a choice changes.

All integers are little-endian unless stated. "Pad" means true-random bytes from
`vernam-entropy` (or an external TRNG); the UI must never say "one-time pad" for CSPRNG bytes.

On 2026-12-06 this file was brought in line with the reviewed code (`docs/STATUS.md`,
Deviations; the crate READMEs' "Spec notes"). Each changed paragraph carries a
"(changed 2026-12-06 after review: ...)" marker.

## 1. Repos

| Repo | Role |
|---|---|
| `vernam` (this repo) | Rust workspace: `vernam-transfer`, `vernam-optical`, `vernam-push`, `vernam-ffi` (UniFFI), `vernam-node` (Node-API), `services/push-gateway`, `deploy/` |
| `vernam-otp` | Pad store, framing and MAC (separate repository, Apache-2.0): https://github.com/andrewschreiber/vernam-otp |
| `camera-entropy` | Camera entropy extractor and health tests (separate repository, Apache-2.0; formerly `vernam-entropy`): https://github.com/andrewschreiber/camera-entropy |
| `vernam-android` | Fork of `signalapp/Signal-Android` (remote `upstream`), branch `vernam` (since 2026-12-09; the earlier Molly fork is frozen and not published) |
| `vernam-ios` | Fork of `signalapp/Signal-iOS` (remote `upstream`), branch `vernam` |
| `vernam-desktop` | Fork of `signalapp/Signal-Desktop` (remote `upstream`), branch `vernam` |

Safe Rust only (`unsafe_code = "forbid"`), except `vernam-ffi` and `vernam-node` (generated UniFFI and napi-rs glue).

## 2. Pad (`vernam-otp`)

### 2.1 Roles and regions
- Role `I` = the party whose Signal ACI identity public key is lexicographically smaller;
  `R` = the other. Both hold the whole pad; each sends only from regions it owns. Both keys
  must be the 33-byte serialized form with the `0x05` type prefix; anything else is refused.
  (changed 2026-12-06 after review: Signal-iOS stores 32-byte keys, and a mixed 32/33-byte
  comparison can give both parties role `I`, which is a two-time pad.)
- Default layout of a pad of `P` bytes (offsets rounded down to a chunk boundary):
  `T_IR` 10 %, `T_RI` 10 %, `B_IR` 38 %, `B_RI` 38 %, `C_IR` 0.5 %, `C_RI` 0.5 %, `RES` rest.
  `create` refuses a pad in which a fixed region would be shorter than one chunk or hold no
  message (about 13 MiB at 64 KiB chunks). (changed 2026-12-06 after review: below that size
  `C_*` rounds to 0 and no control message can be sent.)
- Region ids: `T_IR=1 T_RI=2 B_IR=3 B_RI=4 C_IR=5 C_RI=6 RES=7`.
- `RES` is cut into whole 1 MiB slabs counted from the start of `RES`; the tail under 1 MiB is
  never used. A slab is owned by nobody until gifted. The default giver is `I` for even slab
  indexes and `R` for odd ones; the giver may give a slab to either party, itself included. An
  owner may gift only a slab it has never sent from, and a `GIFT` is never sent from the slab it
  gives away. A received `GIFT` for a peer-owned slab is refused if any byte of it is consumed.
  Owned slabs extend the owner's text and control pools when `T_*` or `C_*` is full (the
  envelope names region 7; a message never spans two slabs); bulk content never uses slabs.
  (changed 2026-12-06 after review: "owned by nobody until gifted" left no giver and no use;
  parity gives conflict-free gifts.)
- v0 is two-party. Linked devices: each device of a party gets a disjoint sub-range of its
  party's regions by an explicit `SPLIT` control message (2.10, added 2026-12-07).

### 2.2 At-rest format `VPAD1`
- Header, 256 bytes, plaintext: `magic "VERNPAD1"`, `version u16 = 1`, `pad_id [16]`,
  `created u64`, `total_len u64`, `chunk_size u32 = 65536`,
  `entropy_grade u8` (0 = physical TRNG with an assessed bound, 1 = TRNG XOR CSPRNG,
  2 = CSPRNG only, never labelled OTP), region table at offset 47: exactly 8 entries of 18 bytes
  (`id u8, owner u8 (0=I,1=R,2=none), start u64, len u64`; `id = 0` = unused, no count field),
  zero fill to byte 224, bytes 224..256 = `hdr_mac`
  (HMAC-SHA256 under `hdr_key`; tamper/accident detection only). `hdr_key` is 32 random bytes
  made at creation and stored in the encrypted state file; the header is checked on open, after
  the state is decrypted. (changed 2026-12-06 after review: the wrap key rotates on every state
  write, so a key derived from it would force a header rewrite each time; the table layout was
  unspecified.)
- `pad_id` is random (sender's OS CSPRNG), independent of content, and is an input to pad
  creation: both parties take it from the transfer metadata (5.6). (changed 2026-12-06 after
  review: both sides must hold the same id, so it cannot be generated locally on each.)
- Chunk size: 65536 is the v0 value and the only one written; readers accept any power of two
  from 4 KiB to 1 MiB. (changed 2026-12-06 after review: the code accepts this range on read.)
- Body: chunk `i` = `ChaCha20-Poly1305(key = leaf_key(i), nonce = 0^12, aad = pad_id || i_u64)`
  of 64 KiB pad bytes. Leaf keys come from a puncturable key tree (2.3).
- Mutable state file (separate): `"VERNST01" || pad_id || id_len u16 || wrap_id || nonce [12]
  || ChaCha20-Poly1305(ct)` under the current wrap key, with the clear part as AAD. The
  plaintext holds, per lane (2.4), the send `cursor` and `counter` (monotonic); per peer region
  a consumed interval set (the watermark is derived from it as its contiguous prefix, not
  stored); the slab owner table; send and received `epoch` per region; `state_version u64`; the
  punctured key-tree frontier; `hdr_key`; failure records (2.7); queued control envelopes
  (2.8); the previous and the next wrap id (2.3). (changed 2026-12-06 after review: the
  envelope format, the per-lane counter and the derived watermark were left open.)

### 2.3 Crypto-shredding (puncturable key tree)
- GGM tree over leaves `0..ceil(P / chunk_size)`: node key `k`, children
  `left = HKDF-SHA256(k, info "vernam-ggm-L")`, `right = ... "vernam-ggm-R"`, 32 bytes.
- The stored frontier is the minimal set of node keys covering every un-punctured leaf.
  Puncturing a leaf replaces its covering node with the sibling subtrees along the path.
- A chunk is punctured when every byte in it is consumed or abandoned.
- The frontier lives only in the state file. Every state write is encrypted under a **fresh wrap
  key** obtained from a platform callback, the `KeyVault` trait:
  `new_wrap_key() -> (id, key)`, `load(id)`, `destroy(id)`, `read_counter(pad_id) -> u64` and
  `advance_counter(pad_id, v)`. All five are required (no defaults). The counter is per pad,
  stored where a restore cannot roll it back (Android Keystore with rollback resistance where
  available). (changed 2026-12-06 after review: one vault serves every pad, and one global
  counter made every other pad see a false rollback; defaults would let an adapter drop it.)
- Wrap keys run one write ahead: each state records `next_wrap_id`, the key that seals the next
  write, and the previous wrap id. After the new state is durably written (fsync + rename), the
  old wrap key is destroyed in the platform keystore; a crash between rename and `destroy` is
  cleaned up on the next open, and a failed store never destroys the key that may seal the file
  on disk. (changed 2026-12-06 after review: otherwise a crash after the temp write could leave
  a sealed file under a key nothing records.)
- The security of deletion rests on keystore key destruction (Android Keystore with rollback
  resistance where available; iOS Keychain `kSecAttrAccessibleWhenUnlockedThisDeviceOnly`), not
  on overwriting flash. State and pad files are excluded from backups. **Known deviation, Desktop
  (2026-12-07, audit D9):** no Desktop API offers erasable per-key storage, so a Desktop wrap key
  is a file sealed with the one Electron `safeStorage` key, and destroying it overwrites and
  unlinks that file. A local snapshot or the SSD can keep it (`docs/STATUS.md`, "Deviations").
- A second per-pad counter, `handoff_counter_id(pad_id)`, counts hand-offs (2.10); the state
  records its own count. Both counters use `read_counter` / `advance_counter`, and a platform that
  forgets a shredded pad's counter forgets both. (added 2026-12-07 after audit A2.)

### 2.4 Envelope (`VENV1`)
```
v        u8    = 1
pad_tag  [8]   = first 8 bytes of SHA-256("vernam-pad-id" || pad_id)
region   u8
epoch    u32
offset   u64   absolute byte offset of the keystream range
bucket   u8    length-bucket code (2.5)
counter  u64   1-based MAC key slot index in the lane
ct       [N]   N = bucket size in bytes
tag      [16]
```
Header is 31 bytes. **Lanes and MAC key slots:** a lane is one fixed region, or one 1 MiB
`RES` slab. A lane `[start, end)` of length `L` whose smallest block is `n_min` (text 256,
control 64, bulk 65536, slab 64) holds `S = floor(L / (32 + n_min))` MAC key slots in its last
`32·S` bytes; its keystream is `[start, end − 32·S)`. `counter = c` (`1..=S`) selects the key at
`end − 32·S + 32·(c − 1)`. The consumed ranges of an envelope are the keystream
`[offset, offset + N)` and that one slot. Key slots are never keystream and never exposed.
`counter` is per lane (per slab in `RES`, not per region). (changed 2026-12-06 after review:
with `r || s = pad[offset..offset+32]` and any unconsumed offset accepted, an attacker who holds
back an envelope can choose an offset whose key bytes and keystream lie in known keystream (the
zero fill) and forge any content.)

### 2.5 Length buckets
- Text regions: N ∈ {256, 1024, 4096, 16384} (codes 0–3). A text takes the smallest N with
  `N ≥ len(text) + 4`, from the plaintext length alone; text is not compressed, so a text is at
  most 16380 bytes. (changed 2026-12-16 after review: text was DEFLATE-compressed and the bucket
  chosen from the compressed size, so near a bucket edge the bucket depended on how well the
  content compressed, a CRIME-style leak for an attacker who can place text next to a secret.)
- Control regions: N = 64 (code 0x40).
- Bulk regions: code 0x80, N = k · 65536 for k ∈ 1..=65535. For code 0x80 only, `k` is
  carried as a `u16` immediately after `bucket`, so the bulk header is 33 bytes.

### 2.6 Encrypt
1. Pick the lane from the content kind (text → `T_*` then owned slabs, attachment → `B_*`,
   control → `C_*` then owned slabs) owned by me. Fail with `PadExhausted` if it lacks `N`
   keystream bytes or a free key slot.
2. Plaintext block = `len u32 || content || zero fill` to N bytes. Bit 31 of `len` is reserved
   and must be zero for every kind, so content is at most 2^31 − 1 bytes; a block with it set is
   malformed. (changed 2026-12-06 after review: the framing and an inflation bound were
   unspecified. Changed 2026-12-16: bit 31 was the DEFLATE flag for text; compression is gone,
   see 2.5.)
3. Reserve: `offset = cursor`, `cursor += N`, `counter += 1`; durably write state
   (`state_version += 1`, vault counter advanced) **before** reading pad bytes. Never roll back.
4. `r || s = pad[slot(counter) .. slot(counter)+32]` (2.4), `ks = pad[offset .. offset+N]`.
   (changed 2026-12-06 after review: MAC keys from the slot pool, never keystream; see 2.4.)
5. `ct = block XOR ks`.
6. `tag = Poly1305(key = r || s, msg = header_without_tag || ct)` (Poly1305 clamps `r`; with a
   fresh one-time key per message this is a Wegman–Carter MAC; forgery ≤ 8·⌈ℓ/16⌉ / 2^106 per
   try, where ℓ is the MAC input length in bytes, not the lane length `L`; with at most 16 tries
   per slot (2.7) this is about 2^-89 for a 16 KiB text bucket and about 2^-71 for the largest bulk
   bucket. The bound is information-theoretic: it holds against an unbounded attacker, up to the
   extractor's ε per pad block (entropy SPEC).
7. Mark the ranges consumed, puncture fully used chunks, persist. The sender marks a lane's
   rest dead once it cannot hold one smallest block or has no slot left.

### 2.7 Decrypt
Reject (no state change) if: unknown `pad_tag`; region not owned by the peer; `epoch` older
than recorded; keystream range or key slot overlaps the consumed set; range outside the lane's
keystream or `counter` outside `1..=S`. Verify the tag in constant time; on failure count
failures per **MAC key slot** `(region, slot offset)` (16 → burn the slot and its range, surface
an alert). At most 1024 slots are remembered; when the table is full the oldest slot is burned,
not forgotten. A burned slot is refused like a consumed one. (changed 2026-12-16: the state
records burned slots as one bit per slot of each lane, not as consumed ranges, so forged
envelopes cannot grow the state beyond the 1024 records and the bitmaps.) (changed 2026-12-06 after review: the key is what an attacker attacks; counting
per range let varied offsets or buckets buy fresh tries, and forgetting would reset the count.)
On success XOR, parse `len`, mark consumed, puncture, persist. An envelope
that passes the MAC but whose content is malformed or not applicable (a bad `len`, a set bit 31
of `len`, an unknown control type, an unauthorized `GIFT`) is consumed and reported as `Dropped`.
(changed 2026-12-06 after review: an authenticated envelope must not stay replayable.)
An envelope with a newer epoch raises the recorded epoch as an `EPOCH` message does; nothing
below it is abandoned automatically. The receiver marks a lane's tail dead once less than one
smallest block lies above the highest keystream end seen, plus every slot above the highest
counter seen, so an exhausted lane is punctured on both sides. (changed 2026-12-06 after review:
received epochs and abandoned tails were unspecified.)

### 2.8 Control messages (in `C_*` lanes or owned slabs, content = `type u8 || body`)
- `ACK=1 {region u8, highest_offset u64, epoch u32}`: `highest_offset` is the exclusive end of
  the highest keystream range that decrypted successfully (or an `EPOCH` cursor), never a burned
  range; `epoch` is the epoch the ACK sender has recorded. For `RES` there is one ACK per slab.
- `GIFT=2 {slab_index u32, new_owner u8 (0=I, 1=R)}`. `GIFT` is queued: the new owner and the
  queued envelope are written in one state write.
- `EPOCH=3 {region u8, new_epoch u32, new_cursor u64, new_counter u64}`: the receiver abandons
  (and punctures) all peer keystream below `new_cursor` and every slot up to `new_counter`. For
  `RES` both are 0 and every slab the sender owned is abandoned.
- `LOW=4 {region u8, remaining u64}`, `RETIRE=5 {}`.

(changed 2026-12-06 after review: `ACK` carries `epoch` so a rolled-back sender can move past
the peer's recorded epoch; `EPOCH` carries the new cursor and counter so the receiver can
puncture what will never arrive; a per-slab ACK stops one maximum hiding a lower slab's rollback;
burned ranges never count, so forged traffic cannot fake a rollback.)

**Rollback.** Detected when the vault counter for the pad is greater than `state_version` (a
counter that is behind, from a crash before `advance_counter`, is raised instead), or when a
peer `ACK` shows an offset above my cursor or an epoch above my send epoch. Response, per
owned region: `step = min(64 MiB, region_len / 8)` measured from the region start; the new
cursor is the next step boundary strictly above
`max(cursor, peer ACK hint) + lost × largest block`, with `lost = vault counter − state_version`
(0 on the ACK path) and largest block 16384 (text), 64 (control), 65535 × 64 KiB (bulk); the
counter skips by `ceil(cursor delta / smallest block)`; `send_epoch` rises by `lost + 1` and past
the epoch the peer reported. Owned `RES` slabs are abandoned outright. Then `EPOCH` is sent for
each region. A counter-detected rollback with any lost write therefore exhausts the bulk region.
(changed 2026-12-06 after review: a fixed 64 MiB step exhausts every `C_*` region of a pad
under 12.8 GiB so `EPOCH` itself could not be sent, and a state more than one step behind would
land inside spent pad.)

**Burn instead of skip.** The skip above runs only for a rollback found by the vault counter
when the vault's hand-off counter (2.3, 2.10) is not above the state's hand-off count. When it
is above, or when the rollback was found from a peer `ACK` (the counter missed it, so it cannot
say whether a hand-off was lost), the copy **burns**: every lane it sends from is dead from its
start to its end (keystream and slots), its owned slabs are abandoned, the control queue is
cleared and no `EPOCH` is sent. The state records `burned`; a burned copy sends nothing
(`PadExhausted`), never exports a device copy, never sends `GIFT`, and never reclaims through
`REVOKE` or `RELEASE`. Receiving is unchanged. The app must offer a new pad or a new device link.
(changed 2026-12-07 after audit A2: a state from before a lost `SPLIT`, export, reclaim or `GIFT`
cannot see that another device or the peer may already send from the range it would skip into.)

### 2.9 Attachments
Per-item choice: **pad-protected** (whole file OTP-encrypted in a `B_*` envelope, file then sent
as a normal Signal attachment of the envelope bytes) or **Signal-only** (default above 16 MiB).
The UI labels each item. Wrapping only Signal's attachment key in OTP is forbidden: it gives the
file no information-theoretic protection.

### 2.10 Linked devices: `SPLIT` and the party-internal copy (added 2026-12-07)
A party is one Signal account with one or more devices (phone, linked Desktop). Every device
holds the whole pad and its own state file. Two devices of one party must never send from the
same pad byte or MAC key slot, so each sending device gets its own disjoint part of its party's
fixed regions.

- **Devices.** Each pad copy records `device u32`: 0 = the **primary**, the copy made by the pad
  transfer with the peer (normally the phone). The primary numbers linked devices 1, 2, ... from a
  counter in its state; a number is never reused.
- **Entries.** A fixed region (`T_*`, `B_*`, `C_*`) is either unsplit (one lane, sent only by the
  primary, as in 2.4) or split into **entries** that tile it: entry = `{region, device,
  keystream [a, b), counters (c0, c1], revoked?}`. The tiling covers the region's keystream
  `[start, ks_end)` and its counter range `(0, S]` exactly; the MAC key of counter `c` stays at
  `ks_end − 32·S + 32·(c − 1)` (2.4), so the envelope format and slot positions do not change.
  Each entry is its own lane for sending (cursor from `a`, counter from `c0`), for receiving
  (highest offset and counter seen), and for epochs (send and receive epoch per entry). A device
  sends only from its own non-revoked entries. `RES` slabs stay primary-only: a linked device never
  sends from a slab and never sends `GIFT`.
- **`SPLIT=6 {region u8, device u32, a u64, b u64, c0 u64, c1 u64}`**, sent by the primary only.
  The primary carves the top part of one of its own entries, above its cursor and counter, and
  assigns it to `device` (the first `SPLIT` of a region turns the unsplit lane into entry 0,
  device 0, with the lane's cursors and epochs). Default share: a fraction of the remaining
  keystream and of the remaining counters of each of `T`, `B` and `C`. The new assignment and the
  queued `SPLIT`s are one state write, made before the new device gets anything. A receiver
  (the peer's devices, and this party's other devices through Signal's sent transcript) accepts a
  `SPLIT` only from an envelope sent by device 0 of the region's party, and only when `[a, b)` and
  `(c0, c1]` lie inside one non-revoked entry of device 0; that entry splits into up to three
  pieces. An exact repeat of an existing entry is a no-op.
- **Origin.** The fork tells the core where an envelope came from: from the peer's account, or
  from one of the user's own devices (a sent transcript). A peer envelope must lie in a region or
  slab of the peer party; an own-device envelope must lie in an entry of this party that belongs to
  another device (or, on a linked device, in a slab of this party, sent by the primary). The
  account is authenticated by Signal; the pad alone cannot tell the parties apart, because both
  hold every MAC key.
- **Receive.** Envelopes in a split region are located by their offset: the entry that contains
  `offset` must also contain the counter, and its receive epoch applies. Consumed ranges stay one
  set per region; highest offset and counter are tracked per entry. An envelope that arrives
  before the `SPLIT` that announced its entry is accepted as device 0's (the MAC proves only pad
  knowledge); the later `SPLIT` re-derives each piece's highest offset and counter from the
  consumed set.
- **`ACK` and rollback.** For a split region an `ACK` speaks for the entry that contains
  `highest_offset − 1` (the receiver sends one `ACK` per entry it has received from). Only the
  device that owns that entry compares it with its own cursor and epoch. A rollback skip (2.8)
  runs over the device's own entries and sends **`SUBEPOCH=9 {region u8, a u64, new_epoch u32,
  new_cursor u64, new_counter u64}`** per entry (`a` names the entry); a receiver applies it only
  when the envelope came from the device that owns entry `a`. Only the primary abandons slabs.
- **`REVOKE=7 {region u8, a u64, final_cursor u64, final_counter u64, reclaim u8}`**, primary only,
  for an entry of another device. Every holder then accepts from that entry only envelopes that
  end at or below `final_cursor` with a counter at or below `final_counter`; anything later is
  refused with `Revoked`. `reclaim = 0`: the rest is dead (punctured). `reclaim = 1`: the rest,
  `[final_cursor, b)` and `(final_counter, c1]`, becomes a new entry of device 0.
- **Unlink.** A cooperative device sends **`RELEASE=8 {t_cursor, t_counter, b_cursor, b_counter,
  c_cursor, c_counter}`** (all u64; the `C` values count the `RELEASE` itself) from its own `C`
  entry, through Signal to the user's own devices, and stops sending in the same state write. The
  primary, on a `RELEASE` from its own party, takes for each entry the larger of the released and
  the seen values and sends `REVOKE` with `reclaim = 1`. A lost or unresponsive device is revoked
  with the highest offset and counter the primary has seen from it and `reclaim = 0`, so its
  unseen in-flight envelopes are lost, never reused. A device that was assigned but whose copy was
  never exported is revoked with `reclaim = 1` from the entry start. A re-split is a new `SPLIT`
  for a new device number.
- **Party-internal copy.** The primary makes a new linked device's pad over 5 (QR or code, over a
  local link only, 5.11) with metadata `VMD1` (5.6). (changed 2026-12-09: the courier is not
  offered in app UI, 5.10.) Order: assign (`SPLIT` queued, durable), then export the
  snapshot once per device number (marked durably; a retry needs a new device number, and the
  failed one is revoked with `reclaim = 0`), then stream. The stream is the pad, with shredded
  chunks and every consumed byte sent as zeros, followed by the snapshot
  `"VERNDEV1" || device u32 || role u8 || retired u8 || epochs || lanes || consumed sets ||
  slab owners || entries`, without any key-tree node, header key or wrap id. The receiver writes
  the pad under its own key tree and header key, punctures every chunk the consumed sets cover,
  and refuses a snapshot whose role does not match its identity keys or whose entries do not fit
  the layout. The verify-code compare (5.8) applies as for any transfer.
- **Hand-offs.** A state write after which another device or the peer may send from pad this copy
  could otherwise send from is a hand-off: `add_device` (the `SPLIT`), the export of a device
  copy, a `REVOKE` with `reclaim = 1` of a device never exported, an applied `RELEASE` that
  reclaims, the device's own `RELEASE`, and `GIFT`. Each raises the state's hand-off count in that
  write, and the vault's hand-off counter right after it; a rollback across one burns (2.8).
  (added 2026-12-07 after audit A2.)
- Known limits: control messages from different devices of one party can arrive in any order, so
  a `SUBEPOCH` for an entry the receiver has not yet learned is ignored; an `ACK` is per entry, so a
  receiver with many entries sends many `ACK`s.

## 3. Carrier inside Signal (fork-only)
Decided 2026-12-06 from the official clients' source; evidence, citations and hook points in
`docs/carrier-decision.md`. Not yet confirmed on devices.

- A Vernam message is a normal Signal `DataMessage` with the constant stub body
  `"🔒 Vernam message"` and no `bodyRanges`, `preview`, `quote` text, `contact` or `sticker`.
- **Primary carrier (`T_*`, `C_*` envelopes): inline field.** `DataMessage` field **22094**, wire
  type 2 (`bytes`), holds exactly one VENV1 envelope (2.4); more than one occurrence → reject.
  Official Android (Wire), iOS (SwiftProtobuf) and Desktop (protopiler) keep it as an unknown
  field and render only the stub. No CDN round trip; the envelope is atomic with the message.
- **Attachment carrier (all `B_*` envelopes; fallback for text).** One `AttachmentPointer` with
  `contentType = "application/vnd.vernam.otp"`, `fileName = "vernam.bin"`, only the fetch fields
  (CDN pointer, key, digest, size; no `blurHash`, `width`, `height`, `caption`, `flags`). Official
  clients show the stub plus a generic "vernam.bin" file card. The CDN learns the padded size.
- **Never** put the envelope in the body (official clients silently drop a body over 2 KiB, and
  base64 of the 4096/16384 buckets exceeds it) and **never** raise `requiredProtocolVersion`
  (official clients replace the message with an "update Signal" notice).
- Receive: a fork reads field 22094 from `DataMessage.unknownFields`, or a carrier attachment by
  its `contentType`. Peer with a pad → decrypt (2.7) and replace the stub; no pad for `pad_tag` →
  keep the stub with a "no pad on this device" note. Vernam messages are not editable in v0.
- **Control envelopes** (bucket code 0x40) ride in a `DataMessage` with **no body** (timestamp
  and field 22094 only), sent not urgent with the implicit content hint. A receiver identifies one
  by its bucket code and never makes a chat row for it, whatever the open result. (added
  2026-12-07: the phones sent this shape already; Desktop matched it after audit D6. Not yet seen
  on an official client.)
- Linked devices get the same `DataMessage` (fan-out and sent transcript), so one envelope serves
  every device; an official linked Desktop shows the stub.

## 4. Entropy (`vernam-entropy`)
- Input: raw Bayer frames (`u16` samples, width, height, CFA pattern, black level, white level,
  ISO, exposure). Use only the plane(s) the per-device calibration marks clean (iPhone: red).
  v0 takes one black level for all planes (Android: pass the per-channel maximum) and needs a
  lit sensor; dark (covered-lens) mode is not in v0. (changed 2026-12-06 after review: the code
  supports only these; a block with shot noise below read noise fails `SignalTooLow`.)
- Symbol: difference of the same pixel in two **disjoint** frames, quantized to the
  measured digital-gain step; the symbol is the low 8 bits (two's complement) of
  `round(d/step)`, and the model accounts for the wrap. Low-noise pixels masked by calibration.
  (changed 2026-12-06 after review: the encoding was unspecified; the wrap caps credit at 8 bits.)
- Per block (default 4096 symbols), credited min-entropy `k` = (symbols) × (h per symbol from
  the live model, never above the assessed bound, safety factor 0.5 by default), minus
  `⌈log2(n+1)⌉ + 1` bits for the leakage of `m` and the pass/fail outcome, 4 × that for the
  same outcome of the later blocks over its pixels, `L` bits for the next pair's checks, and
  1 bit of coupling slack (below; added 2026-12-09). The live model is shot
  noise only, worst case over the grid offset, the lower of the calibrated and measured gain,
  and evaluated at the lower of two signal lower bounds: the previous pair's and the current
  pair's own (next item). (changed 2026-12-06 after review: "live model" was undefined, and
  crediting from the same samples would leak.) The credit does depend on the credited samples:
  the measured gain is the current block's own photon-transfer slope, and since 2026-12-09
  the current pair's sum sets the second bound. Both enter only through a minimum (the model at
  the calibrated gain, at the measured gain on the 1/64 grid either side, and the assessed
  bound; the lower signal bound), so they can only lower the credit. What the gain changes in
  the output is `m`, which the leak deduction covers; the current-pair bound has its own charge
  (next item). (corrected 2026-12-09, review doc 12 D4: this said the credit "never depends on
  the credited samples".)
- **Two signal bounds (added 2026-12-09, review doc 12 D2).** A pixel's credit bin is the lower
  of `bin(ŝ_prev − 3·sd₁/√2)` from the previous pair's two-frame mean and `bin(ŝ_cur −
  3·sd₁/√2)` from the current pair's (`Config::current_signal_z`, 3), `sd₁² = o + g·ŝ`.
  - Why: with the previous-pair bound alone, a light that dims between the pairs was credited
    at the old level. The motion check passes `|s2c − s2p| ≤ 10·sd₁` (sum units), so the
    current mean could sit about 3.2·sd₁ below the old one with 0.5 % of the pixels flagged.
    On the iPhone 13 mini (o ≈ 1060 DN², g ≈ 17.7 DN/e⁻) 90 % of the pixels could drop from
    200 DN to 0 and still be credited at about 56 DN, about 5,590 bits per block against a
    model min-entropy near 1,740, with no knowledge of the seed. Now such a pixel is credited at
    most at its current mean minus 3 sd, so it is skipped. Test:
    `dimming_between_pairs_is_not_over_credited` (synthetic sensor with 4 e⁻ read noise, 90 %
    of the pixels from 120 DN to 0; it fails on the old code, which credited the blocks of the
    dimmed pair beyond the most their symbols carry).
  - Coupling: the current sum `v0 + v1` and the credited difference `v1 − v0` are not
    independent, and the coupling is not small. On the quantizer's lattice they have the same
    parity (`q0 + q1 − (q1 − q0) = 2·q0`), so a credit bin that pins the sum pins the
    difference's low bit (a Gaussian lattice difference loses 1 bit given the exact sum); shot
    noise adds a smaller term (given the electron sum N, the difference has variance N). Read
    noise and the grid offsets are given to the attacker, as in the model. The previous-pair
    bound is independent of the current pair, so the coupling matters only where the current
    bound is the lower one (about half the pixels of a still scene).
  - Charge: a symbol whose bin the current bound set is credited `h − 0.5` bit
    (`COUPLING_CHARGE_BITS`); the others are not charged. Criterion: for a pixel whose true
    signal is at least the previous-pair bound, `G = P(no symbol) + Σ_c max_x P(symbol = x,
    credit c)·2^h(c) ≤ 1` over the credit outcomes `c`, i.e. `E_c[2^(h(c) − H_min(symbol | c))]
    ≤ 1`. Pixels are independent, so `E[2^(k − H_min(X | credit pattern))] ≤ 1` for the block,
    and by Jensen `E_s[Δ²] ≤ E_c[2^(m(c) − H₂(X | c))]/4` with the pattern given to the
    attacker: the second-moment bound below holds with `m` set from `k`. Exact enumeration of a
    pixel's two current frames (Poisson shot noise; true signal 1 to 3 × the bound; 8 × 8 grid
    offsets; bins every 3/8 octave):

    | Sensor (g DN/e⁻, step DN, o DN²) | worst G, no charge | worst G, 0.5 bit |
    |---|---|---|
    | synthetic (7.788, 14.3, 213), bound 7 to 2,700 DN | 1.34 | 0.95 on this grid; 1 + 2e-6 on the crate test's |
    | iPhone 13 mini-like (17.7, 14.27, 1060), 16 to 2,900 DN | 1.085 | ≤ 1 |
    | step 1 (4, 1, 12), 1 to 180 DN | 1.013 (to 83 DN) | ≤ 1 |
    | step 1 (2, 1, 4), 1 to 180 DN | ≤ 1 (to 108 DN) | ≤ 1 |
    | step 1 (1, 1, 2), 1 to 64 DN | not run | ≤ 1 |

    (`G` tends to 1 in the dimmest bins, where most outcomes give no symbol.) So `G ≤ 1` does
    not hold exactly. The crate test `coupling_charge_covers_the_current_sum_bound` (run with
    `--ignored`) enumerates a different grid: true signals 0.3 to 2 × the bin's lower edge, the
    bins of five fixed previous signals, 4 × 4 offsets. There `G` reaches 1 + 3.7e-6; 1 + 2e-6
    of that is on the synthetic sensor at a true signal 2 × the bound, credited only when the
    current sum falls back inside the motion window (the branch with no charge), a point the
    grid of this table missed. Pixels are independent, so a block's `E[2^(k − H_min)]` is at
    most `G^n`. Every block pays `COUPLING_SLACK_BITS` = 1 bit for it, which covers
    `n·log2 G ≤ 1` (`G ≤ 1 + 1.7e-4` at n = 4,096); the test asserts that with no tolerance
    (0.02 bit per block at the worst point). This is
    a numerical bound under the model, not a proof; 1 bit is the parity argument's value. A
    pixel whose current bound is itself wrong (true signal below it, about 0.13 % at z = 3) is
    the same accepted exception as for the previous-pair bound.
  - Cost: in a still scene the current bound is the lower one for about half the pixels, which
    then lose the 0.5 bit and about one bin. A larger `current_signal_z` would make that rarer
    but raises the lowest usable signal (at 5, a step-1 sensor at 15 DN, the moto g's level,
    gives no symbol). I did not measure the change in output on either phone.
- **What a block publishes, and the leak charge (added 2026-12-09, review doc 12 D3).** The
  deduction is `5·(⌈log2(n+1)⌉ + 1) + L + 1` bits per block (the last bit is the coupling
  slack, "Two signal bounds"): 104 bits on the iPhone 13 mini, 99 on the synthetic sensor,
  about 2.3 % of the lowest usable `k`. Conditioning on a published value with at
  most 2^b values costs at most b bits of (average-case) min-entropy, for any block it touches.
  - `m` and pass/fail: `⌈log2(n+1)⌉ + 1` = 17 bits at n = 32,768. "Pass" is one event covering
    every check that ran before the block's bytes existed, including its own pair's frame
    checks.
  - `k`: published as an integer, `⌊safety·Σh − leak⌋`, so `m = k − 190` (or `k − 318`) and
    `k` is a function of `m` when `m > 0`: it adds nothing. (Before 2026-12-09 `k` was the
    unrounded f64, which also carried the 1/64 gain grid and the bin composition.) `total_k`
    and `min_k` in the report are functions of the per-block `k`. A failed block publishes its
    own `k` only in `InsufficientEntropy`, about discarded symbols.
  - The next pair's checks, `L` bits: pair P+1's reuse check correlates its differences with
    pair P's already credited ones, and its motion check reads pair P's sums. Pair P+1
    publishes one outcome about them: none of these failed; a reuse failure (band index,
    correlation on a 0.01 grid, gross or soft); or a scene change (moved fraction on a 0.001
    grid). That is at most `1 + 2·B·201 + 1001` values, `L = ⌈log2⌉` of it (B row bands: 18
    bits on the iPhone 13 mini's 352 bands, 13 on the synthetic test sensor's 10). Each pair's
    data is read by one later pair only: a pair that fails a frame check is still stored as
    the next estimate (it is not credited; the next pair only primes), so the pair after it
    does not read pair P again. (Before, a failed pair left pair P as the estimate, and every
    later pair until a pass read it again.) A block that spans pairs P and P+1 is released
    after P+1's checks passed (its pass/fail bit) and is charged `L` for P+2's.
  - Later blocks over the block's pixels, `4·(⌈log2(n+1)⌉ + 1)` = 68 bits (added after review,
    2026-12-09): pair P's sums set pair P+1's previous-pair bins, so the `m` and pass/fail of a
    P+1 block that holds pixels of P's block B depend on B's sums, and through the
    sum–difference coupling ("Two signal bounds") on B's credited differences. Blocks follow
    raster order: the P+1 blocks over B's pixels are the one that starts inside B's span and
    the one before it, and a block that spans a pair boundary has pixels in two pairs, so at
    most 4 (`LATER_BLOCKS_CHARGED`).
  - Failed blocks publish no per-bin evidence by default: `PtcSlope` and `Fano` carry no `bins`,
    `BinFano` carries no signal, count or variance and appears at most once per block, and
    `SignalTooLow` carries no signal (`Config::bin_evidence` turns them back on, for diagnostic
    captures whose pads are not used). Charging them was not an option: about 130 bins, each
    with a count up to 4,096 and a signal, are hundreds of bits per block.
  - What remains uncharged: (a) a fifth or later P+1 block over B's pixels, which needs pair
    P+1 to credit more than a block of symbols beyond B's own count in one span (the light
    brightened between pairs); (b) the number of blocks each pair completes, a function of all
    of the previous pair's sums; (c) the scalar statistics of a failed block (`PtcSlope`'s
    slope, se, tolerance and Fano factor; `Fano`'s factor; `p_null`; RCT/APT cutoffs, runs and
    counts; `Untested`'s fraction; `InsufficientEntropy`'s `k`) and the report's
    expected-alarm sums, which are functions of the bins. Each reaches B only through the
    sum–difference coupling.
  - Health events of failed blocks and pairs describe discarded data, except through the
    channels above.
- **Frame ledger (added 2026-12-09, review doc 12 D1).** The extractor is a fixed public
  function of the frames, so the same frames fed again in a later session would give the same
  pad bytes (a two-time pad); the session's own duplicate check forgets everything when the
  generator ends. A per-device ledger keeps four digests per frame ever fed (one per CFA
  phase), and a frame with a clean phase whose digest is in it fails hard
  (`DuplicateFrame { kind: Replayed }`, costs grade 0).
  - Digests: for each CFA phase `p = 2·(y mod 2) + x mod 2`, the first 16 bytes of
    SHA-256(`"Vernam frame phase digest v2"` ‖ be32 width ‖ be32 height ‖ the byte `p` ‖ the
    phase's samples as little-endian u16 in raster order) (`ledger::frame_digests`). The
    generator checks the digests of the calibration's clean phases and records all four, so a
    phase fed under one calibration is refused under another whose clean phases differ.
    (Changed after review, 2026-12-09: the first version hashed only the clean planes together,
    keyed by the clean-phase set, so a recalibration with other clean phases missed a replay.)
    A digest covers every sample of its phase (masked pixels included, so a new mask does not
    change it) and the geometry. It leaves out the CFA label, the levels, ISO and exposure (the
    same samples under another label are the same noise). A fresh phase collides with one of N
    stored digests with probability at most N·2^-128 (2^-96 at 2^32 records); the cost is one
    refused frame. Cost: one SHA-256 pass over the whole frame.
  - Interface: the core does no I/O. It computes the digest and calls a `FrameLedger`
    (`contains`, `record`, `sync`). `Generator::new` uses a `MemoryLedger` (one session only);
    `Generator::with_ledger` takes another. The FFI's `EntropyCollector` requires a ledger path
    and keeps `VLEDG2` there: an 8-byte magic, then 16-byte records (four per frame),
    append-only, never pruned.
    Apps keep it next to the stored calibration and outside backups that could be restored
    older.
  - Order: each frame's digest is recorded when it is fed. `Generator::read` (the FFI's
    `pull_bytes` and `take_pad_source`) first calls `sync` (write, then `File::sync_all`;
    `F_FULLFSYNC` on Apple platforms), then copies bytes out: no byte leaves before the digests
    of the frames it came from are durable. One sync per read, not per pair (changed after
    review, 2026-12-09: one `F_FULLFSYNC` per pair inside the collector's lock was the
    original order). A crash before the sync loses the unsynced digests and the bytes made
    from them, which nobody saw; feeding those frames again gives the same bytes, but no one
    holds the first copy. A record error refuses the frame (`FeedError::Ledger`), drops the
    pending frame and makes the next pair only prime the estimate. A sync error lets no byte
    out (`read` returns it; FFI `EntropyError::Ledger`), and the file ledger then refuses every
    call until a new collector reopens it, which cuts a torn last record (no byte from its
    frame left). The path is claimed in-process and the file is locked for the collector's
    life, so a second collector on it fails to open and two sessions cannot accept one frame at
    once. Android has no standard-library file lock, so there only the in-process claim
    applies (a second process of the app is not detected; the app collects in one process). The lock is freed with the
    Rust object: Kotlin must `close()` the old collector (or use `use { }`) and Swift must
    release its last reference before a new collector opens the ledger.
  - Growth: 64 bytes per frame (four records) on disk and in memory, about 35,000 frames
    (2.2 MiB) per GiB of pad at the iPhone 13 mini's rate. The file ledger holds at most 2^22
    records (64 MiB, 2^20 frames, about 30 GiB of pad); then `record` fails and the collector
    makes no more bytes. A larger file is refused at open before it is read, so open-time
    memory is bounded by the same 64 MiB. Nothing is pruned: a pruned digest reopens its frame
    to a replay. A header that a crash at creation left torn or zero-filled (with nothing but
    zeros after it) is rewritten at open. The FFI crate needs Rust 1.89 (`File::try_lock`).
  - Residual risk: deleting the app's data (a reinstall) or restoring an older ledger forgets
    frames, and a replay after that is accepted. Each device has its own ledger, so the same
    frames fed to two devices with identical calibrations are not caught. A replay that changes
    any clean-plane sample (re-encoded, cropped differently, partly overwritten) has a new
    digest; within a session the near-duplicate and reuse checks still apply, across sessions
    nothing does. The extractor is linear, so if such a near-replay changes the extractor's
    input blocks by a known XOR δ, then pad1 ⊕ pad2 = T(δ) and the attacker learns the XOR of
    the two pads: a limit of this ledger, not covered by it. An attacker who controls the
    frame feed is out of scope anyway: it could feed frames whose noise it knows.
- **Output buffer cap (added 2026-12-09, review doc 12 D5).** The generator holds at most
  `max_buffered_bytes` unread output bytes (default 64 MiB; the FFI's `EntropyCollector` takes
  it as `maxBufferedBytes`, `null` for the default). Before a frame is used, `feed` checks that
  one more pair (every clean pixel a symbol, plus a carried partial block) still fits; if not, it
  returns `BufferFull { available, cap }`. The frame is not used and no credited byte is lost.
  The pending first frame is dropped and the signal estimate is cleared, so no pair spans the
  pause and the next pair only primes. A cap below one pair's maximum is a configuration error.
  Why: an iOS harness that never pulled bytes held about 1 GiB and iOS killed it.
- Health tests on every block: SP 800-90B repetition count (C = 1 + ⌈20/H⌉) and adaptive
  proportion (W = 512), run per half-bit class of credited `h`, each at its lowest `h`;
  photon-transfer check (variance must track mean with the calibrated slope ±25 %; the slope is
  fitted only when the block spans ≥ 4× in signal over ≥ 3 bins, otherwise anchored to the
  calibrated intercept. The calibrated intercept is at least the quantization variance
  `step²/12`: calibration raises a lower fit to it and the generator refuses a calibration
  below it. Added 2026-12-08, review: with little read noise the fit gave intercepts ≤ 0, and
  the model weights `1/(o + g·S)²` blew up at low signal. The credit does not use the
  intercept); Fano factor (overall and per bin); digital-gain comb check (per
  frame pair, see below); frame-duplicate check (exact hash against every frame of the session, the device's frame
  ledger across sessions (above), near-identical pairs,
  sample reuse against the previous pair); settings match against calibration; clipping;
  scene change; bin coverage. Any failure drops the block (and every block the same pair
  completed) and raises a typed event; 16 consecutive failures halt the session. (changed
  2026-12-06 after review: the checks were added or sharpened in review; the list matches the
  code.)
- Statistical thresholds are set so an ideal source does not trip them over a long run, except
  the 90B pair, whose design rate is counted (next item). A fitted slope fails outside
  max(±25 %, 6 standard errors of the fit). A per-bin Fano factor fails outside ±25 % only when
  the bin's variance ratio is also outside the Wilson-Hilferty band at z = 7 for its count.
  (changed 2026-12-07: the fixed slope tolerance was about 3.4 sd for a fitted slope, and the
  per-bin Fano test, standardized by the measured variance, failed at 4.0 sd on its low side.)
  The fit weights each bin by the inverse sampling variance of its variance under the calibrated
  model, `(n − 1) / (2 (o + g·S)²)`, and the standard error comes from those weights. (changed
  2026-12-08: the weights used each bin's measured variance, so a bin low by chance pulled the
  slope and narrowed the band together; a simulation of the iPhone 13 mini run gave about 2e-6
  false failures per block, against 2 in 337,908 on the phone.) A `PtcSlope` event carries
  its evidence: per bin `(n, S, var)`, the standard error, the tolerance, the pooled Fano
  factor and the anchored slope.
- Digital-gain comb (changed 2026-12-08 after the iPhone 13 mini review). The step is the period
  of the lattice that same-pixel pair differences sit on, measured on
  `C(P) = |mean exp(2πi d / P)|` over the signed differences, for P from 2 to 64 DN: the longest
  period whose peak stands above the lowest `C` at any longer period by at least max(0.08,
  half the highest such excess); 1 when none does. Differences, not raw codes, because a
  per-pixel grid offset cancels in `d`; the modulus, because it does not change when every `d`
  shifts by the same amount. (changed 2026-12-08, review: the first version used the real part
  `mean cos(2π d / P)` of `|d|`, so a brightness change of 4, 8 or 15 DN between the two frames
  of a step-1 sensor showed as a comb at that offset and failed every pair.) Every pair must test the comb
  on at least 10,000 differences (below that the noise floor 8/√n would rise above 0.08): the
  generator refuses a calibration with fewer than ⌈10,000 / (1 − max clipped fraction)⌉ =
  10,527 unmasked clean-plane pixels (`TooFewPixels`), and a pair with too few differences
  anyway, or fewer than two distinct ones (stuck), fails `Comb` hard. (changed 2026-12-08,
  re-check: the first version credited up to 8 untestable pairs in a row, so a too-small
  configuration ran 8 credited, 1 failed, forever.) The iPhone 1536 × 1536 crop has 589,824
  red pixels (56× the threshold); the moto g 1024 × 1024 crop has 262,144 per plane (25×).
  **Stable scene required.** The modulus ignores one common offset, not two: if part of one
  frame shifts by 10 to 25 DN against the rest (a flicker band, or a light that changes in one
  region), the differences form two clusters and the estimator can report a false step (18 of
  36 such cases in the 2026-12-08 re-check). That fails `Comb` hard and costs grade 0, so it
  costs availability, not soundness; the capture must keep the light steady across the frame.
  The scene-change check does not catch these pairs first: it compares each pixel's two-frame
  sum with the previous pair's against 5 × 2 sd of that sum (at least about 2·5·√o: 146 DN on
  the synthetic sensor, about 330 DN on the iPhone at o ≈ 1060), so a 10 to 25 DN shift stays
  far below it. A probe on the synthetic sensor (shifts 10 to 25 DN on 30 to 70 % of the rows,
  36 pairs) raised no `SceneChange`; 3 raised `Comb`, the rest passed.
  Calibration pools its pairs as the count-weighted mean of
  each pair's modulus, so pairs with different offsets neither cancel nor fake a peak. Calibration
  records this step (it enters the model's `h` and the symbol's quantization); the live check
  runs **per frame pair** on all usable pixels and fails the pair when the step moved by more
  than ±5 % either way (a coarser step over-credits; a finer step or none means something fills
  the comb). Before, the estimator took the median gap between raw codes holding ≥ 1 % of the
  peak count, per block. On the iPhone 13 mini the red codes sit on a ~14.27 DN grid with smear
  around each code, so it reported 1; per block, 4096 differences are too few for the new
  estimator on a partial grid. On that phone the step does not change the credit (conversion
  gain 17.7 DN/e⁻ is above the step: `h` at 382 DN is 4.038 bits with either step, the bound
  at 1328 DN 4.940), but at half that gain `h` at 382 DN falls from 4.53 to 3.72 bits. A
  calibration stored before this change records step 1 on such a phone and now fails every
  pair (`Comb`, measured ≈ 14.2): recalibrate.
- Extractor: Toeplitz hashing with **one fixed public seed** (changed 2026-12-08, Andrew: the
  claim must not rest on the OS CSPRNG; before, the seed was `n + m − 1` fresh bits from the
  OS CSPRNG per block). The seed is the byte stream
  `SHA-256("Vernam Toeplitz seed v1" ‖ be64(0)) ‖ SHA-256(… ‖ be64(1)) ‖ …`, read as
  little-endian 64-bit words (`toeplitz::fixed_seed`); a block uses its first `n + m − 1`
  bits. Blocks are at most 2^20 input bits (`block_symbols × symbol_bits`; the generator
  refuses more), so the seed is at most 2^21 − 2 bits; the test vector pins the first and
  last 32 bytes and the SHA-256 of the full 262,144-byte stream. Never from pad output.
- ε with a fixed seed. The leftover hash lemma bounds the distance on average over a uniform
  seed. For 2-universal hashing it also bounds the second moment:
  `E_s[Δ_s²] ≤ 2^(m−k) / 4` (from `Δ_s ≤ ½·√(2^m·Col(h_s(X)) − 1)` and
  `E_s[Col] ≤ 2^-k + 2^-m`). The seed is modelled as uniform and independent of the camera
  (SHA-256 of a string fixed before any frame), and Markov's inequality on Δ² gives
  `P_s[Δ_s > ε] ≤ 2^(m−k−2) / ε²`. With ε = 2^-64 and that probability at most δ = 2^-64:
  `m = ⌊k − 2·log2(1/ε) − log2(1/δ) + 2⌋ = ⌊k − 190⌋` (2^-128 option: `k − 318`). This costs
  62 bits per block against a fresh seed's `k − 128` (Markov on Δ instead of on Δ², with
  `E_s[Δ_s] ≤ √E_s[Δ_s²] ≤ 2^((m−k)/2 − 1)`, gives `m ≤ k − 2·log2(1/ε) − 2·log2(1/δ) + 2
  = k − 254`, 64 bits more; corrected 2026-12-08, the text said 128 more). On the iPhone 13
  mini, at min k 5,396 to 4,440 bits (m = 5,206 to 4,250), the 62 bits are 1.2 to 1.5 % of the
  output m (1.15 to 1.40 % of k). (corrected 2026-12-09: the text said "Chebyshev", which is
  Markov's inequality applied to Δ², and gave the share as "1.2 to 1.4 % of the output".) The claim per block is (k, m, ε) **with the δ exception**: for any one source
  that does not depend on the seed, all but a 2^-64 share of seeds give distance ≤ ε.
- Sessions reuse the seed for N blocks. By the hybrid argument the session's distance is at
  most `Σ Δ_i(s)`, with Δ_i block i's distance given the earlier blocks' inputs (block i keeps
  min-entropy k_i given them), so `E_s[(Σ Δ_i)²] ≤ N²·2^(m−k−2)` and
  `P_s[Σ Δ_i > N·ε] ≤ δ`. `union_eps_log2 = log2(N) − 64` in the report stays the session
  bound, with the same δ = 2^-64 exception and the same independence assumption.
- **What δ covers (added 2026-12-08, review).** δ applies to **one session's joint source**: the
  N blocks of one generator session, taken together, fixed independently of the seed. It is not
  a per-block exception that can be multiplied by N, and it is not a bound for all sessions at
  once. Every session runs under the same seed, so across S sessions (on one device or on many)
  the chance that the seed is bad for **some** session is at most S·2^-64 by the union bound,
  again only for sessions whose sources do not depend on the seed. At 10^9 sessions that is
  about 2^-34. δ is fixed at 2^-64 in this build (the 2^-128 option moves ε only); a smaller
  total needs a larger `SEED_DELTA_LOG2`, at one output bit per block for each bit of δ. Each `BlockClaim` and the `Report` (and the FFI's) carry `delta_log2`
  (64) and `seed_id` ("v1", the last word of the seed label), so a stored claim names the seed
  and the δ it was made under.
- **Adaptive sources (open; needs outside review).** A fixed seed is known before anyone acts,
  so the bound above holds only for sources not chosen with knowledge of it. For any fixed
  linear extractor there are k-sources that defeat it: X flat on a coset of a k-dimensional
  subspace inside the matrix's kernel (dimension `n − m ≥ k` here) gives a constant output.
  The question is whether a camera attacker can build one. What the attacker controls: the
  light, so each pixel's mean (λ_i electrons), and through it which pixels are credited and
  so which input positions they fill (dark or moved pixels are skipped and later pixels shift
  forward). What it does not control: the shot noise. Each symbol is the low 8 bits of the
  quantized difference of two independent frames: independent across pixels, symmetric
  about 0 whatever λ_i is, with its spread set by λ_i. My assessment:
  - Such a product source is not flat on a coset: each symbol's values (`q` and `−q` equally
    likely, unimodal) are not a coset of a subspace of F₂⁸, and the attacker cannot make
    symbols depend on each other. This is an observation, not a proof that no aligned source
    exists. For a single source fixed independently of the seed, the
    second-moment bound above applies with the source's collision entropy, which is at least
    its true min-entropy, about twice the credit (safety 0.5).
  - Against an attacker who picks the source after seeing the seed, the bound must hold for
    every source it could pick at once. A union bound over a family of F sources gives
    `P_s[some member has Δ > ε] ≤ F·2^(m−H₂−2)/ε²`. With `H₂ ≥ 2(k + 17)` (if the model's
    per-symbol min-entropy is right) and `m = k − 190`, this stays below 2^-64 while
    `log2 F < k + 34`: about 4,500 to 5,400 bits per block on the iPhone 13 mini (min k
    4440 to 5396).
  - A light pattern of limited resolution (a screen or a scene behind the lens, blurred by the
    optics) plausibly has far fewer than 2^4500 distinguishable effects on one block. An
    attacker with per-pixel control of λ (say 4 levels per pixel, 8,192 bits per 4096-symbol
    block, plus the choice of which pixels are skipped) exceeds that, so the union bound does
    not cover it. That does not show an attack: the attacker would still need a choice of
    spreads and skipped pixels that puts nearly all of the output's linear tests on
    nearly-constant bit combinations, and I found no construction. I could not settle it.
  - Mitigations if review says the gap matters: derive a per-device seed at calibration from
    the OS CSPRNG and store it with the calibration (an attacker who sets the light before
    calibration cannot know it; it rests on the CSPRNG once, not per block), or use a seed
    from the frames of a separate earlier session (a two-source construction).
- The claim is stated per block as (k, m, ε, δ, seed); `eps_log2` in the report is ε,
  `delta_log2` is δ, fixed at 2^-64 (`toeplitz::SEED_DELTA_LOG2`), and `seed_id` is "v1".
- Output grade 0 only if every block of the **session** passed, with counted exceptions for the
  SP 800-90B pair and for soft noise-model and frame-reuse failures (below): any other failure,
  or a halt, loses grade 0 until a new generator session. Mixing with CSPRNG output gives
  grade 1. (changed 2026-12-06 after review: per-session is the stricter reading; changed
  2026-12-08: soft tiers.)
- 90B alarms and grade 0 (changed 2026-12-07 after the first real-hardware run, where both
  sessions lost grade 0 to repetition runs at the cutoff). Per-sample α stays 2^-20 (800-90B
  allows 2^-20 to 2^-40; 2^-40 would raise C from 6 to 11 at H = 4.19 and weaken each block's
  own test). At that α an ideal source alarms up to about N / 2^20 times in N tested samples
  (λ ≤ about 128 in 134 M; this bound is tight only for a uniform source, and the moto g runs
  had at most 9 and 14 failures of any kind), so "no alarm in the session" is not reachable. Rule:
  - An alarm drops its block as above. No output block ever failed a test.
  - Count `k` = blocks with an RCT or APT alarm. Under the null (IID symbols at least at the
    credited `h`), block `j` alarms with probability at most
    `p_j = Σ_classes n_c·2^(-h_c(C_c−1)) + ⌊n_c/512⌋·P[Binom(511, 2^-h_c) ≥ c_c − 1]`.
    Blocks are disjoint, so with `λ = Σ p_j` the Chernoff bound
    `P[X ≥ k] ≤ e^-λ (eλ/k)^k` (for k > λ) holds.
  - Grade 0 is refused when that bound is below 2^-40. Refusal thresholds: λ = 0.01 → 6 alarms,
    1 → 16, 10 → 42, 128 → 222. A source below its claim alarms at many times λ: at
    p_max = 0.35 credited at h = 2, 340 of 400 blocks alarm (λ = 1.6).
  - The refusal is sticky until a new generator session (added 2026-12-07 after review: a
    later clean run raises λ and would dilute an earlier burst until grade 0 came back). The
    bound can only cross 2^-40 at an alarm, so it is tested at each alarm; an ideal source is
    ever refused with probability at most k·2^-40.
  - Power: λ is the cutoffs' worst case, so a moderate rise in a real sensor's alarm rate
    (which sits below λ) can stay under the threshold. The count only keeps the false alarms
    from blocking grade 0. Each alarm still drops its block, and the photon-transfer, Fano and
    comb checks test the noise model directly.
- Two tiers for the noise-model and frame-reuse checks (changed 2026-12-08 after the iPhone
  13 mini run, where a false `PtcSlope` at 0.623 g cost grade 0 for the session). Each check
  still drops its block or pair; what differs is whether one failure costs grade 0.
  - **Gross (hard).** Photon-transfer slope (fitted or anchored) or pooled Fano factor outside
    [0.5, 2] × the calibrated value, or not finite, **and** the model's chance of so large a
    deviation below 2^-40. The live credit clamps the measured gain at 2×, and noise of
    constant variance reads as about 0.15 g, so the faults these checks exist for are gross.
    Frame reuse: a row band's correlation |r| ≥ 0.35 (a reuse of about 70 % of the band; a
    full reuse gives 0.5) with chance below 2^-40 for independent frames (always, at the
    default 1024-pixel bands: 7e-31). One gross failure loses grade 0.
  - **Soft (counted).** Outside the tolerance (slope: max(25 %, 6 se); Fano: 25 %; reuse:
    max(0.1, 6/√n)) but short of gross. Counted as `model_alarms` (blocks) and
    `reuse_alarms` (pairs) against bounds on the counts a source that follows the calibration
    gives, with the same Chernoff rule, threshold 2^-40 and stickiness as the 90B count.
  - Per-block bound for the slope and Fano checks. With model weights, the fitted slope and the
    pooled Fano factor are fixed linear combinations `Σ a_i (χ²_{k_i} − k_i)` of the bins'
    variance estimates (for Gaussian pair differences, a bin variance is `v·χ²_k / k`,
    `v = o + g·S`, `k = n − 1`). The two-sided Chernoff bound on such a sum (`health::
    chi2_sum_tail`) is a true bound under that assumption. Shot noise gives the pair
    difference an excess kurtosis κ = `S·g³ / (2 v²)` (at most `g² / (8 o)`, 0.04 on the
    iPhone), which widens the true tails; the bound leaves it out, so it understates them on
    both sides and errs **fail-closed** (the tally refuses and the gross test turns hard earlier:
    availability, not soundness). (changed 2026-12-08, review: the first version folded κ in as
    `k' = 2k / (2 + κ)`; a Monte Carlo of Poisson pair differences showed that moment matching
    overstates the true low-variance tail, true/model 0.45 to 0.9 at 1e-4, which is the
    over-credit side. Without κ the true tails are 1.0 to 1.65 × the model's at 1e-4 for κ up
    to 0.09, inside the Chernoff slack.) A
    block's bound is the slope's plus the Fano factor's (union; one term when the slope is
    anchored, since it is then the Fano factor). On 532 real iPhone 13 mini block layouts
    (pairs 10, 40, 70, 100; ISO 400): 5.4e-8 per block (the Gaussian tail at 6 se is about
    2e-9; Chernoff is loose here), 0.13 per hour at 660 blocks/s, 0.018 over the 337,908-block
    run.
  - Per-pair bound for frame reuse: for independent Gaussian differences `r²` is
    Beta(1/2, (n−2)/2), and `P[r² ≥ u] ≤ u^(-1/2) (1−u)^(m/2) / ((m/2) B(1/2, m/2))`,
    `m = n − 2` (`health::corr_tail`), summed over the pair's bands: 1.5e-9 per 1024-pixel band
    at the 6/√n threshold, about 5.9e-7 per iPhone pair (352 bands of 1536 pixels), 0.013 per
    hour at 6 pairs/s. The standardization by the model sd and the independence of
    consecutive pairs' correlations (which share one difference) hold for Gaussian
    differences; for camera noise they are approximations.
  - 16 consecutive failures of any tier still halt the session, which loses grade 0.
- Calibration needs the light to change between levels: the brightest level's mean signal at
  least 2× the dimmest's, else it fails with a reason. (added 2026-12-07: face-down mode run
  face up calibrated from the room's own contrast.) The core does not see the phone's
  orientation; the apps check it.
- Calibration is stored as `VCAL2` (little-endian binary). The format version moves whenever
  calibration measures a stored value differently; an older calibration is refused on load
  (`StaleCalibration`), never run. (changed 2026-12-08: `VCAL1` recorded the comb step from raw
  codes, 1 on the iPhone 13 mini, and would have failed every pair or under-checked the comb.)
- **ε-secrecy, not perfect secrecy (added 2026-12-09, review doc 12 §7).** The claim above is
  that the output is ε-close to uniform in statistical distance: Δ(K, U) ≤ ε, so by the coupling
  lemma the pad equals an ideal uniform pad except with probability ε. A one-time pad with such a
  key is **ε-secure** in the composable sense: Δ((M, M ⊕ K, E), (M, U, E)) ≤ ε, and two messages'
  ciphertext distributions differ by at most 2ε. It is **not** Shannon perfect secrecy, which needs
  an exactly uniform key and P(M | C) = P(M) exactly. Every claim made for Vernam pads, in the apps,
  the docs or the site, says "ε-secure with ε = …" (per block 2^-64; for a pad, the sum over its
  blocks, about 2^-43 per GB), names the δ exception and the assumed physical model, and never
  says "perfectly secret". No claim is made if the camera, its image processor, its driver or its
  firmware is compromised: a fake sensor that draws noise from a generator the attacker knows
  passes every test in this section.
- **Open conditions on the claim (added 2026-12-09, review doc 13 §5).** The claim holds only
  under these conditions, none of which is proven or measured yet:
  - **Health-check selection (doc 13 gap 3).** The bounds above, and the Walsh-envelope route of
    doc 12 §5.3, treat the source as unconditioned. The generator drops pixels, pairs and blocks
    on tests of the block's own data. The 1-bit pass charge is a min-entropy step that covers
    P(pass) ≥ ½ only, and the envelope route has no min-entropy step at all. Candidate repair, not
    proven: test only data that is not extracted, and halt on a failure instead of dropping.
  - **The per-frame floor (doc 13 gap 4).** A symbol's credit level comes from the previous pair,
    narrowed by the current pair's own bound (D2 above). No per-pixel check enforces a floor on the
    current pair; at low signal the motion window is wider than the floor. Doc 13 found that a
    fully dark current pair could be credited before the D2 bound; it has not been re-run against
    it.
  - **Crosstalk and image lag.** Pixel independence is measured only at calibration (plane
    correlation ≤ 0.03), not bounded. Electrical crosstalk would correlate neighbouring pixels,
    and image lag would correlate consecutive frames. Neither is measured, and no spatial
    correlation test runs live.
  - **The code grid and equal pixels (p₀).** The model assumes a uniform quantization grid. The
    iPhone 13 mini's red codes sit on a ~14.27 DN grid with off-grid codes, and about 2.1 % of raw
    pixel pairs are equal (8 times the ±1 rate). Doc 13 models this as an extra point mass p₀ at
    d = 0 (p₀ = 0.021, about 3 times the symbol-level excess) and a step mismatch η ≤ 0.0015.
    Neither the cause of the equal pixels nor η is verified.
  - **Calibration dependence (doc 13 gap 5).** "One δ for every device" needs a fixed, finite set
    of device profiles, a union over them, and refusal of calibrations outside the set. Under an
    attacker who controls the light, the attacker also controls the calibration scene.
  - **Not implemented (doc 13 §5 design note).** Tiered flat credit (one block buffer per tier,
    flat credit `k = N·μ_t`), a per-device tier table whose hash is in every claim, rollback across
    all tier buffers, a buffer cap per tier, and 90B cutoffs from H_env/2. Until that route exists
    and gaps 3 and 4 are closed, the claim against an attacker who controls the light stays open
    ("Adaptive sources" above).

## 5. Pad transfer (`vernam-transfer`)
- 5.1 Pairing (primary): the receiver shows a QR code = `vernam-xfer:2:` + base64url(`secret [32]`
  `|| x25519_pub [32] || hints`) where hints = optional UTF-8 `ip:port` entries joined by `,`
  (IPv6 as `[addr]:port` with no scope id, IP literals only, at most 512 bytes). Every address
  must be local (5.11); a QR with any other address does not parse. Scanning the QR is the
  authenticated out-of-band channel. (changed 2026-12-06 after review: a host name needs a
  blocking DNS lookup, and a hotspot or USB link usually has no resolver.) (changed 2026-12-09,
  Andrew's decision after research 17: prefix version 2 with the wire format, and local
  addresses only.)
- 5.2 Pairing (no camera): SPAKE2 over Ed25519 with a 10-digit code shown on one device and typed
  on the other; sender = side A (`vernam-xfer-2/sender`), receiver = side B
  (`vernam-xfer-2/receiver`). The receiver's X25519 key travels in-band. The derived key replaces
  `secret`. The typed hints follow 5.11.
  (changed 2026-12-09, Andrew's decision after research 17 §2: code mode is not quantum-safe if
  recorded. SPAKE2 is a classical key exchange, so a future quantum computer can break a recorded
  session passively. Every UI that offers code mode must label it "Not quantum-safe if recorded"
  and point to the QR code, which stays the default. QR mode is quantum-safe as long as nobody saw
  the QR code.)
- 5.3 Fresh receiver key (QR mode over TCP): after the sender's header the receiver sends
  `"VXFE" | 2 | y [32]`, a fresh X25519 key. (changed 2026-12-06 after review: without it the
  receiver adds nothing fresh, so a recorded session replays to the same pairing and a later leak
  of the stored pairing opens every recorded session.)
- 5.4 Session key: `okm = HKDF-SHA256(ikm = lp(secret) || lp(X25519(eph_sender, x25519_pub))
  [|| lp(X25519(eph_sender, y))], salt = "vernam-xfer-2", info = transcript_hash)`, with
  `lp(x) = u16 len(x) || x`, 96 bytes: `[0..32]` sender-to-receiver key, `[32..64]`
  receiver-to-sender key, `[64..96]` the verify-code `binding`. `transcript_hash =
  SHA-256("vernam-xfer-2/transcript" || x25519_pub || u16 len || extra || header)`, `extra` = the
  SPAKE2 messages (code mode), `y` (QR over TCP) or empty (courier). Shared secrets must be
  contributory. (changed 2026-12-06 after review: `y` is in the key and the transcript, and the
  binding output feeds the verify code.) (changed 2026-12-09 after research 17 B14: each `ikm`
  part is length-prefixed, so a later part of another size, such as an ML-KEM secret, cannot
  shift the split.) (changed 2026-12-10 for re-pairing, 5.14: `okm` is now 128 bytes; `[96..128]`
  is a key check, sent only by a re-paired session. When both devices already hold a pad, every
  frame after `META` uses the re-paired keys of 5.14, whose `ikm` adds `lp(pad_ikm)`.)
- 5.5 Header (version 2): `"VXFR" || version 2 || mode u8 || eph_pub [32]`, 38 bytes, the only
  clear part of the stream. Modes: 1 = QR, 2 = code, 3 = courier, so a recorded TCP stream is
  never accepted as a courier file or the reverse. The first sender-to-receiver frame is `META`
  (type 5, index 0), sealed like any frame: `chunk_size u32 || total_len u64 || meta_len u16 ||
  meta`, zero-filled to a multiple of 128 bytes. Over TCP the sender sends `META` only after
  `READY` (5.7). The pad length still shows in the stream's size. (changed 2026-12-06 after
  review: the courier needs its own mode for that separation.) (changed 2026-12-09 after
  research 17 B3: version 1 sent the length and `meta`, so both identity keys, the pad id and the
  creation time, in clear, and any LAN, hotspot or file observer learned who paired with whom and
  when. The 128-byte fill gives a `VMT1` and a `VMD1` block the same size. Nothing had shipped,
  so there is no version-1 reader.)
- 5.6 Metadata: the sealed `META` frame's `meta` (≤ 65535 bytes) is, from the FFI,
  `"VMT1" || pad_id[16] || created u64 || entropy_grade u8 || chunk_size u32 (= 65536) ||
  sender_identity[33] || receiver_identity[33]`. The receiver refuses a mismatch of either
  identity key with its own setup before it writes anything. (changed 2026-12-06 after review:
  how the pad id and grade travel was unspecified, and a wrong-peer receiver could take the
  sender's role.) A party-internal copy (2.10, added 2026-12-07) uses
  `"VMD1" || pad_id[16] || created u64 || entropy_grade u8 || chunk_size u32 ||
  party_identity[33] || peer_identity[33] || pad_len u64 || device u32`; the stream carries
  `pad_len` pad bytes, then the device snapshot. The receiver refuses it unless both identities
  equal its own setup (same account, same peer).
- 5.7 Stream: exactly 1 MiB chunks (empty pads refused), `XChaCha20-Poly1305` per direction,
  nonce = direction byte || frame index `u64` LE || zero fill to 24 bytes, AAD = transcript hash ||
  frame type byte. Frames: `DATA=1`, `FINAL=2`, `READY=3`, `CONFIRM=4`, `META=5`. Over TCP the
  receiver sends `READY` (r2s index 0) before anything secret is sent; the sender then sends
  `META` (s2r index 0), `DATA` (indexes 1..n), then `FINAL` carrying `SHA-256(pad)` at index
  n+1; the receiver answers `CONFIRM` (r2s index 1, its pad hash). A courier file is the header,
  `META`, `DATA..`, `FINAL`. (changed 2026-12-06 after review: AAD over the full transcript covers the
  receiver key and the SPAKE2 messages; the frame byte stops a `FINAL` being read as `DATA`;
  `READY` fails a wrong secret before any pad byte leaves.)
- 5.8 Verify code: both screens show the first 48 bits (big-endian, `v`) of
  `SHA-256("vernam-verify" || pad_hash || binding)` as 4 BIP-39 English words (the top 44 bits,
  four 11-bit indexes) and as 12 digits (`v mod 10^12`, zero-padded). The pad is not usable until
  the user confirms a match. (changed 2026-12-06 after review: without `binding` the code is the
  same on both screens under a relay that forwards the pad, so the compare caught nothing; and 48
  bits do not fit 4 words or 12 digits, so each form takes what fits.)
- 5.9 Pairings are single-use: a successful receive destroys the pairing's secrets; a failed one
  keeps them so QR mode can retry. (changed 2026-12-06 after review: unspecified before.)
- 5.10 Transports: TCP over a local link only (5.11: LAN, Android LocalOnlyHotspot, iOS Personal
  Hotspot, a cable (5.12), `usbmuxd`/`adb forward`; the listener writes a banner `"VXFB" | 2` so
  a client can skip a stale hint address), and **courier file** `*.vpadx` (the same encrypted
  stream in mode 3 written to a file). The courier is QR-only and has no fresh receiver key and
  no `READY`/`CONFIRM`, so a leak of the pairing secrets before the file is read opens it.
  **Apps must not offer the courier through a share sheet (AirDrop, iCloud, mail, messengers) or
  any network path**; it is not exposed in app UI. The core keeps it for a later local-drive
  mode (a USB drive carried by hand). (changed 2026-12-06 after review: SPAKE2 is interactive and
  a file has no return path, so these limits are inherent.) (changed 2026-12-09, Andrew's
  decision after research 17 B5: a share sheet can carry the file over the internet, which 5.11
  forbids.)
- 5.11 **No pad material crosses the internet** (added 2026-12-09, Andrew's decision after
  research 17, B4). Every pad transfer, a peer swap or a party-internal copy to a linked device
  (2.10), runs over a local link: the same Wi-Fi network, a hotspot, or a cable.
  - Reasoning. The only network path for pad-derived bytes is an ordinary pad message (2.6:
    one-time pad plus a one-time Wegman-Carter Poly1305 tag), which already exists as the bulk
    lane. Using pad to courier more pad is net zero: it spends as many pad bytes as it moves (more,
    with the MAC keys), so it can never grow a pair's shared pad. Rebalancing between the parties
    needs no bytes at all: `GIFT` (2.8) moves slab ownership. So no internet pad transfer feature
    is needed, and the computational transfer crypto (X25519, SPAKE2, XChaCha20) is never exposed
    to a recorder on the internet.
  - Address policy (`vernam-transfer` `addr`). Allowed: RFC 1918 `10/8`, `172.16/12`,
    `192.168/16` (the iOS hotspot `172.20.10.0/28` and Android hotspots included), IPv4
    link-local `169.254/16`, IPv6 link-local `fe80::/10`, IPv6 unique local `fc00::/7`, loopback
    (tests, `adb forward`, `usbmuxd`). Refused: public addresses, carrier-grade NAT `100.64/10`
    (carriers and Tailscale route it across the internet), Tailscale's IPv6 prefix
    `fd7a:115c:a1e0::/48`, multicast and broadcast, unspecified, documentation and reserved
    ranges; an IPv4-mapped IPv6 address is judged by its IPv4 part.
  - Enforcement. A QR or stored pairing with a non-local hint does not parse; a client refuses a
    hint list with any non-local address before it connects anywhere; a listener closes a
    connection from a non-local peer with no banner and keeps listening; a listener may not bind
    a specific non-local address. Error: `NotLocal`.
  - The check is necessary, not sufficient: a VPN can use a private range, and a local host can
    relay a connection from the internet. Apps advertise and listen only on Wi-Fi, hotspot and
    wired interfaces, never on a VPN (`tun`, `utun`, `ipsec`) or cellular interface.
- 5.12 **Wired** (added 2026-12-09). A cable is a local IP link, so the stream, the pairing and
  the policy are unchanged. Two set-ups: a USB-C Ethernet adapter on each phone with a short
  cable, or Android USB tethering to the other device on one USB-C cable. With no DHCP server
  the link has only link-local addresses (`169.254/16`, `fe80::/10`); USB tethering gives an RFC
  1918 address.
  - IPv6 link-local hints carry no scope id (the receiver's interface index means nothing on the
    sender). The sender tries such a hint once per interface index the app passes
    (`TransferOptions.link_local_scopes`, the wired interface for a cable); with none it skips
    the hint. Put an IPv4 `169.254` hint first when the link has one: it needs no scope.
  - Label: the app shows a transfer as "wired" only when the connection's local address
    (`PendingPad.route()`) belongs to a wired (Ethernet) or USB interface. A link-local scope is
    typical of a cable but is not proof of one. A wired claim in UI or marketing waits for a test
    on real devices (research 17 §5.10).
- 5.13 **Optical** (added 2026-12-09, research 18 and 19; `crates/vernam-optical`). Screen to
  camera, for any phone pair (iPhone to iPhone included) with no cable. Information-theoretic
  as long as nobody else sees the sender's screen: both phones face to face in a closed, opaque
  box. For pads of 16-256 MiB; the smallest is 16 MiB (`opticalMinFrames`, the 2.x layout needs a
  whole chunk per region).
  - Code. A square grid of tiles on a 2-tile black margin; a 7 x 7 anchor (white ring, black
    ring, white 3 x 3 core) in each corner; 24 pilot tiles fix orientation and colours. A data
    tile carries 6 bits: 4 quadrant brightness bits (full or 77/256) and 2 Gray-coded hue bits
    (red 00, yellow 01, green 11, blue 10). Reed-Solomon over GF(256) (0x11d, first root 0),
    codewords of at most 255 bytes, interleaved byte by byte over the frame, XOR-whitened by a
    fixed xorshift32 stream. `DATA` = 120 x 120 tiles, 48 parity bytes per codeword, 8 574
    message bytes; `CONTROL` = 32 x 32 tiles, 64 parity, 366 bytes. A frame decodes whole or
    not at all.
  - Messages (header `kind | version | session id [8]`): `PAIR` (clear: secret `S` [32], the
    sender's X25519 `e`, the data geometry, `target_frames`, the payload length, a SHA-256
    checksum); `HELLO` (the receiver's X25519 `y` and an AEAD tag); then sealed `META` (`VMT1`,
    5.6), `DATA i` (`seq` = i; the latest index sent and `payload_len` fresh pad bytes), `IDLE` (the latest index sent), `ACK` (`base`, `end`, a
    512-bit bitmap), `END` (frame count, pad hash), `DONE` (the receiver's pad hash).
  - Keys. `okm = HKDF-SHA256(salt "vernam-optical-1", ikm = lp(S) || lp(X25519(e, y)), info =
    SHA-256("vernam-optical-1/transcript" || PAIR || y))`, 96 bytes: the sender-to-receiver key,
    the receiver-to-sender key, the binding. XChaCha20-Poly1305; nonce `direction || kind || seq
    || 0`; AAD = transcript || the clear header (with `seq` and the ciphertext length).
    (changed 2026-12-10 for re-pairing, 5.14: `okm` is 128 bytes, `[96..128]` = key check. With an
    existing pad, `META` carries the 5.14 reference and key check after `meta`, and every message
    after `META` (`ACK`, `DATA`, `IDLE`, `END`, `DONE`) uses the re-paired keys: `ikm` adds
    `lp(pad_ikm)`, `info = SHA-256("vernam-optical-1/repair" || transcript || u16 len ||
    reference)`. `END` and `DONE` add the 16-byte tag.)
  - Loss. A data frame is shown once and never repeated. Every `ACK` answers each index in
    `[base, end)` received or lost, and binds the receiver: a frame that arrives after an `ACK`
    called it lost is dropped. The pad on both sides is the first `target_frames` data frames
    the receiver acknowledged as received, in index order; every other frame is discarded by
    both. The pad hash is SHA-256 over the pad.
  - Back channel. `ACK` and `DONE` travel as `CONTROL` frames on the receiver's screen, or as
    the same bytes over a local link (5.11). **Pad bytes never travel over a radio**; an `ACK`
    holds indexes only.
  - End. `END` and `DONE` hashes must match (`Mismatch` otherwise). Each side shows the 5.8
    verify code from (pad hash, binding); the result is a `PendingPad` (5.6 install rule).
  - The receiver checks the `META` identities before it stores a pad byte (`IdentityMismatch`)
    and `maxPadLen` (`PadTooLarge`). A message that fails its checksum, its session id or its tag
    is ignored, not fatal.
  - Not quantum-safe if the sender's screen was recorded: `S` is then known and the frames rest
    on X25519 (an ML-KEM hybrid is not built). From the second meeting on, re-pairing (5.14)
    removes that dependency.
- 5.14 **Re-pairing with an existing pad** (added 2026-12-10, research 17 §4 and §5 item 8).
  When the two devices already share a pad, the transfer of a new pad is keyed with bytes of the
  existing pad as well. Two cases: a top-up between the same two parties, and a party-internal
  copy (2.10) to a linked device that already holds a copy of the existing pad (often the pad
  being copied). Modes: QR and code over TCP (5.1-5.7), and optical (5.13). Not the courier: it
  has no return channel for the proof below, and a reader refuses a re-paired courier stream.
  - Byte source. The sender (the device that sends the new pad) reserves one control block of the
    existing pad from **its own** control lane: its `C_*` region, or on a split region its own
    `C` entry (2.10), or, when that is full, an owned `RES` slab (2.6 step 1, as for a control
    envelope). The block is `N = 64` keystream bytes at `offset = cursor` and the MAC key slot of
    `counter + 1` (2.4). `pad_ikm` = the first 32 keystream bytes; `mac_key` = the 32-byte slot;
    the other 32 keystream bytes are burned unused. So each re-pairing spends 96 pad bytes.
  - Sender accounting. The reservation follows 2.6 step 3 (cursor and counter advanced, state
    written durably, vault counter advanced) **before** any byte is read, and it is never rolled
    back. The block and everything below the cursor and counter are marked consumed (2.6 step 7)
    before the transfer starts. A sender with no control block left fails (`ExistingPad`, from
    `PadExhausted`); a fallback to a transfer without re-pairing loses every 5.14 guarantee, so
    the app must not make it silently.
  - Reference. `version u8 = 1 || pad_tag [8] || region u8 || epoch u32 || offset u64 ||
    counter u64` (30 bytes), the fields of a control envelope header (2.4) with no `ct` or tag.
    It travels only in the sealed `META` frame: TCP `META` = `chunk_size u32 || total_len u64 ||
    meta_len u16 || meta || ref_len u16 || reference || key_check [32]`, zero-filled to a
    multiple of 128 (`ref_len = 0`, or no room after `meta`, means no re-pairing); optical `META`
    = `meta_len u16 || meta || ref_len u16 || reference || key_check [32]`.
  - Receiver accounting. The receiver first checks the sealed metadata's identity keys against its
    setup (5.6). Then it applies the 2.7 reject rules to the reference as to a control envelope:
    a known `pad_tag`, a region (or slab, or entry) of the sending party (the peer, or for a
    device copy this party's primary), a `C_*` region or slab, an epoch not older than recorded,
    a range inside the lane's keystream, a counter inside the lane, and **no byte of the block or
    the slot already consumed** (`Replay`). A refusal changes nothing. On success it marks
    **only** the block and the slot consumed, writes the state durably, and only then reads the
    bytes. Neither side rolls this back, whether the transfer then succeeds or fails, so a failed
    attempt cannot be replayed. The lane's highest offset, counter and epoch do **not** move yet:
    nothing has proved that the sender holds the pad (anyone who can open the first-stage keys,
    or any optical `PAIR`, can send a reference), and those values go into the receiver's next
    `ACK` (2.8), where a forged epoch or offset above the sender's own state would make the
    honest sender burn its sending half (research 20, W19). They rise, as for an accepted
    envelope, only after the transfer succeeded: the `key_check` matched and the sender's tag
    verified (TCP: the receive returned `Ok`; optical: `Complete`). A receiver that fails after
    the burn leaves them where they were, which is safe: the block is consumed either way.
    (Changed 2026-12-10: the first version raised them on receipt, W19.)
  - Keys. `ikm_2 = ikm || lp(pad_ikm)` (the 5.4 or 5.13 input, then the pad bytes, `lp(x) = u16
    len || x`). TCP: `okm_2 = HKDF-SHA256(ikm_2, salt "vernam-xfer-2", info = SHA-256(
    "vernam-xfer-2/repair" || transcript_hash || u16 len || reference))`; optical: salt
    `"vernam-optical-1"`, info `SHA-256("vernam-optical-1/repair" || transcript || u16 len ||
    reference)`. 128 bytes: sender-to-receiver key, receiver-to-sender key, `binding_2`,
    `key_check`. The receiver compares `key_check` in constant time; a mismatch (other bytes)
    fails at once, before any pad byte arrives.
  - Order over TCP: `READY` (first keys), `META` (first keys, with the reference), then under the
    re-paired keys: the receiver's `READY` (r2s index 0), which proves it holds the bytes; only
    then the sender's `DATA` (s2r from index 1) and `FINAL` (`total_len || pad_hash || tag`); the
    receiver's `CONFIRM` (r2s index 1, `pad_hash || tag`). Optical: `META` (first keys), then
    every message under the re-paired keys; the receiver's first `ACK` under them is the proof,
    and the sender streams no `DATA` before it.
  - Tag. `tag = Poly1305(key = mac_key, msg = SHA-256(new pad) || binding_2)` (64 bytes, RFC 8439,
    `r` clamped). The receiver checks the sender's tag in `FINAL` (`END` optically) in constant
    time before the transfer returns success. The receiver echoes the tag in `CONFIRM` (`DONE`)
    and the sender compares it in constant time, but that echo is a reflection of the same tag,
    not an independent proof: what proves the receiver to the sender is that `READY` and
    `CONFIRM` (the first re-paired `ACK` optically) open under the re-paired AEAD keys, which
    need `pad_ikm`. The verify code (5.8) uses `binding_2`, and the human compare stays as a
    second check. The install rule is unchanged (both sides `Ok`, same code, user confirms).
  - Failure. Every failure below happens before success, so nothing may be installed, and the
    96 bytes stay burned on each side that reached them: the sender burned them before it sent
    anything; the receiver burned them once it read the reference. A receiver that never got
    `META` never burns them; that block is a hole in its copy that no envelope can use (the
    sender's cursor is past it). Error `ExistingPad` for: an existing pad on one side only (a
    receiver with an existing pad refuses a `META` without a reference, so a man in the middle
    cannot strip it; a receiver without one refuses a reference), another pad (`pad_tag`), a
    pad whose role does not match the role of the setup's two identity keys (the pad stores no
    identity keys, so only the role and `pad_tag` are checked), a refused reference (`Replay` and the other 2.7 rules), a wrong
    `key_check`, or a tag that does not verify.
  - Security claim (not reviewed by a cryptographer). Confidentiality: a recording of the
    transfer gives nothing without `pad_ikm`; the session key rests on HKDF-SHA256 with 256 bits
    of pad secret, so it holds against a quantum computer (about 128 bits under Grover) even if
    X25519, SPAKE2 or the QR secret is broken. It is still computational, not
    information-theoretic: the new pad is encrypted under a 256-bit key, not one-time-padded.
    Authentication: `mac_key` is fresh, uniform and used once, so `tag` is a Wegman-Carter MAC
    (information-theoretic for its 64-byte message; the new pad's integrity behind it rests on
    the second-preimage resistance of SHA-256, since the tag covers `SHA-256(new pad)`).
    A forger who saw at most this transfer's one tag succeeds with probability at most about `8·⌈64/16⌉ / 2^106 =
    2^-101` (2.6) per try, against an unbounded attacker, up to the extractor's ε (4); one try per
    transfer, because the key is burned either way. The tag binds the new pad's hash and
    `binding_2`, so an attacker who broke the transfer keys still cannot make a receiver accept
    a pad other than the sender's. Who else holds the bytes: both parties' devices hold the
    existing pad, so in a top-up only the two parties know `pad_ikm`; in a device copy the peer
    also holds it, which reveals nothing new (the peer already holds that pad). The claim holds
    only while the existing pad itself is secret.
  - Linked devices. The same block rules apply to entries (2.10): a linked device may re-pair
    from its own `C` entry; a device copy's reference names the primary's entry, accepted only
    from this party's primary (origin "own device").
  - Visible to an observer: a re-paired TCP stream has a 256-byte `META`, a second `READY` and
    16-byte longer `FINAL` and `CONFIRM`, so the frame sizes show that the two devices met
    before. The reference itself is sealed.

## 6. Push for iOS (`services/push-gateway` + MollySocket)
- Topology: Signal server ⇄ **MollySocket** (unchanged upstream, linked device created by the
  user's primary, `fetchesMessages=true`) → web-push-style `POST` → **push-gateway** → APNs →
  the Vernam iOS app's Notification Service Extension, which fetches and decrypts messages.
- Gateway API: `POST /v1/register {apns_token, topic, environment}` (`environment` ∈
  {`production`, `sandbox`}) →
  `{endpoint: "https://<host>/push/<id>", delete_token}` (id = 32 random bytes, base64url);
  `POST /push/<id>` (any body ≤ 4 KiB, returns 201; 404 unknown; 410 when APNs says the token
  is dead, so MollySocket drops it); `DELETE /v1/register/<id>` with `delete_token` (Bearer
  header or JSON body; wrong token 401). The 4 KiB cap covers every route. Rate limits answer
  429. An optional VAPID check answers 401, never 403. MollySocket's `{"test":true}` and
  `{"code":4409}` bodies return 201 but send no alert. (changed 2026-12-06 after review: a ping
  must not show "New message"; 403 makes MollySocket drop the account.)
- APNs: HTTP/2, token auth (ES256 JWT from a `.p8` key, reused for 40 min; Apple rejects refreshes
  under 20 min), push type `alert`, priority 10, `mutable-content: 1`,
  `apns-collapse-id: incoming-message`, `apns-expiration` = now + 1 h, one retry 250 ms later on a
  transient failure, payload carries no message content
  (`{"aps":{"alert":{"loc-key":"NEW_MESSAGE"},"mutable-content":1}}`). Dead tokens: 410,
  `BadDeviceToken`, `Unregistered`, `DeviceTokenNotForTopic`. (changed 2026-12-06 after review:
  collapse and expiry stop bursts and stale wake-ups; MollySocket never resends.)
- Storage: SQLite (`sha256(id)`, token, topic, env, created, last_push, `sha256(delete_token)`),
  `secure_delete` on, optional `retention_days`. Re-registering makes a new id; old rows stay
  until dead, deleted or expired. No IPs, no bodies logged. (changed 2026-12-06 after review: a
  leaked database must not let anyone push or delete; replacing old rows early makes MollySocket
  drop the account.)
- **One hosting mode: self-host.** The user or team runs MollySocket (+ optionally a
  push-gateway) from `deploy/self-host/` (compose). They need their own APNs key only if they
  build their own iOS app; otherwise they point MollySocket at the public gateway
  `push.vernam.chat` (which learns only push timing). (changed 2026-12-11, Andrew: Vernam does not
  offer a hosted MollySocket. It would hold every user's Signal linked-device credentials, which
  can delete the account, change the recovery key and remove the registration lock, and
  Cloudflare, which ends TLS for Vernam's hosts, would see them too. The hosted mode and its
  `deploy/hosted/CONSENT.md` screen were removed from both apps. The public push-gateway stays.)
- MollySocket must allowlist the gateway origin (`allowed_endpoints`). The gateway refuses to
  start with an empty topic list.
