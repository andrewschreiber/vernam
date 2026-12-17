# vernam-transfer

Moves a pad between two devices (SPEC-v0 section 5). Pairing by QR code or a 10-digit
SPAKE2 code; one authenticated, chunked, streamed format over TCP or a courier file.
Nothing here has had a cryptographer's review.

**Pad material never crosses the internet** (SPEC-v0 5.11, decided 2026-12-09). Every hint,
bind address and TCP peer must be a local address (`addr`); a cable (USB-C Ethernet adapters
or USB tethering) is a local IP link (SPEC-v0 5.12). The only network path for pad-derived
bytes is an ordinary pad message, and `GIFT` moves slab ownership without moving bytes.

**The courier file is not for app UI.** The code stays here for a later local-drive mode, but
an app must not offer a `.vpadx` through a share sheet (AirDrop, iCloud, mail, messengers) or
any other network path.

## API

| Item | Use |
|---|---|
| `ReceiverPairing::new(hints)` | Receiver: fresh secret + X25519 key. `qr_text()` for the QR code; `to_bytes()` / `from_bytes()` to keep it while a courier file travels. Spent by the first successful receive (`Error::Spent` after); a failed session leaves it usable. |
| `QrPayload::parse(text)` | Sender: parse `vernam-xfer:2:...`. A non-local hint fails with `Error::NotLocal`. |
| `addr::classify(ip)` / `is_local_addr(ip)` / `AddressScope` | The local-only policy (SPEC-v0 5.11). Allowed: loopback, RFC 1918, `169.254/16`, `fe80::/10`, `fc00::/7`. Refused: public, CGNAT `100.64/10` and the Tailscale IPv6 prefix (`Overlay`), multicast, unspecified, reserved. |
| `generate_code()` / `normalize_code()` | 10-digit code for SPAKE2 (no camera). One attempt per code. |
| `send(conn, SenderAuth, pad, len, meta, progress)` | Sender over any `Read + Write` (a `TcpStream`). |
| `receive(conn, ReceiverAuth, sink, progress)` | Receiver. `ReceiverAuth::Qr(&mut pairing)` spends the pairing on `Ok`. |
| `receive_streaming(conn, ReceiverAuth, on_header, progress)` | Receiver with a header callback: `on_header(&StreamHeader { total_len, meta })` runs once, after META and the first DATA frame authenticated and before any pad byte reaches a sink, and returns the sink (for example a `vernam_otp::PadWriter`). Its `Err` is the call's error. Returns `(Transferred, sink)`. |
| `send_with(.., repair: Option<&RepairKey>, ..)` / `receive_streaming_with(.., resolver: Option<Resolver>, ..)` | Re-pairing with an existing pad (SPEC-v0 5.14, note 21). The sender passes the pad bytes and their reference (`vernam_otp::Pad::reserve_repair_bytes`); the receiver passes a resolver `(meta, reference) -> RepairSecret` (`Pad::accept_repair_bytes`). A resolver on one side only fails with `Error::ExistingPad`. |
| `courier::write` / `courier::read` / `courier::read_streaming` | `*.vpadx` file (QR pairing only). `read` spends the pairing on `Ok`. Not for app UI (see above). |
| `tcp::connect_hints(hints, connect_timeout, io_timeout)` / `tcp::connect_hints_scoped(hints, link_local_scopes, ..)` / `tcp::accept_one(listener, io_timeout)` | Blocking std TCP helpers, used as a pair (banner `VXFB 2`). Both set read and write timeouts. `connect_hints*` fails with `NotLocal` before any connection if a hint is not local, and skips a hint that accepts but sends no banner; `connect_hints_scoped` tries an `fe80::` hint once per given interface index. `accept_one` closes a non-local peer and keeps listening. |
| `write_atomically(path, f)` | For ciphertext (the sender's `.vpadx`): `<path>.part`, fsync, rename, fsync the directory; deleted on error; a stale part file is replaced. Never for pad plaintext. |
| `Transferred { total_len, pad_hash, meta, verify }` | Result; show `verify.words_joined()` or `verify.digits_grouped()` on both screens. |

`progress(done, total) -> bool` is called after each 1 MiB chunk; return `false` to cancel.
Memory use is about two chunks regardless of pad size.

Rules for the app:

* **On `Err`, the receiver discards everything written to the sink** (pad bytes arrive before
  the final frame proves completeness).
* **Install a pad only when both devices finished with `Ok` and show the same verify code.**
  An `Err` on either side means both discard. The receiver can return `Ok` while the sender
  never sees CONFIRM (a link that drops at the end), and a sender failure can mean someone
  else reached the receiver first.
* **QR retry:** after a failed session, discard the sink and `accept_one` again with the same
  pairing. **Code retry:** show a new code.
* **Delete any stored pairing copy (`to_bytes`) at the first success,** or when the user
  gives up waiting for a courier file.
* **Local links only.** Put only Wi-Fi, hotspot and wired interface addresses in the hints,
  never a VPN (`tun`, `utun`, `ipsec`) or cellular one: a VPN can use a private range, which
  the address check alone cannot tell apart. Bind `0.0.0.0:0` or a local interface address.
* **Label a transfer "wired"** only when the connection's local address belongs to a wired or
  USB interface (SPEC-v0 5.12). A link-local scope is typical of a cable, not proof of one.

## Wire format

```text
TCP banner       R->S "VXFB" | 2                        (tcp::accept_one, on accept)
code mode:       S->R "VXFP" | 2 | spake2_msg_A [33]
                 R->S "VXFP" | 2 | spake2_msg_B [33] | receiver_x25519_pub [32]   (per session)
                 S->R header (mode 2)
QR mode (TCP):   S->R header (mode 1)
                 R->S "VXFE" | 2 | receiver_session_x25519_pub y [32]             (per session)
header           "VXFR" | 2 | mode u8 (1 QR/TCP, 2 code/TCP, 3 QR/courier) | eph_pub [32]   (38 bytes, clear)
frame            type u8 | ct_len u32 | ct (incl. 16-byte tag)
TCP              ... R->S READY; S->R META(0), DATA(1..n), FINAL(n+1); R->S CONFIRM
re-paired TCP    ... R->S READY; S->R META(0); then under the re-paired keys:
                 R->S READY(0); S->R DATA(1..n), FINAL(n+1); R->S CONFIRM(1)
courier file     header (mode 3), META(0), DATA(1..n), FINAL(n+1), EOF
META plaintext   chunk_size u32 = 2^20 | total_len u64 | meta_len u16 | meta
                 | ref_len u16 | [reference | key check [32]] | zero fill to a multiple of 128
FINAL plaintext  total_len u64 || SHA-256(pad) [|| tag [16], re-paired]
CONFIRM          SHA-256(pad) as the receiver computed it [|| tag [16], re-paired]
```

* `transcript = SHA-256("vernam-xfer-2/transcript" || receiver_pub || u16 len || extra || header)`;
  `extra` = the two SPAKE2 messages (code), `y` (QR over TCP), empty (courier).
* `okm[96] = HKDF-SHA256(ikm = lp(secret) || lp(dh)..., salt = "vernam-xfer-2", info = transcript)`,
  `lp(x) = u16 LE len(x) || x`; `okm[0..32]` = sender-to-receiver key, `okm[32..64]` =
  receiver-to-sender key, `okm[64..96]` = verify binding (expanded to 128 bytes since
  2026-12-10; `okm[96..128]` is the key check, sent only when re-paired, note 21). `dh...` = `X25519(eph, receiver_pub),
  X25519(eph, y)` (QR over TCP), `X25519(eph, receiver_pub)` (courier, code mode with the
  per-session key).
* Frame types: `DATA=1`, `FINAL=2`, `READY=3`, `CONFIRM=4`, `META=5`.
* XChaCha20-Poly1305 nonce = `dir u8 (0 s2r, 1 r2s) || index u64 LE || 0^15`;
  AAD = `transcript || frame type`.
* Verify code = first 48 bits of `SHA-256("vernam-verify" || pad_hash || binding)`.
* Every DATA frame holds exactly `min(1 MiB, remaining)` bytes, so reorder, drop, splice from
  another session, and truncation (including a clean cut before FINAL) all fail.

## Tests

`tests/repair.rs` (6, re-pairing): top-up round trip in QR and code mode (same verify code on
both sides, a different one without re-pairing); first meeting unchanged; wrong existing-pad
bytes fail at the key check before any pad byte; a missing existing pad on either side fails
(also a stripped re-pairing block); a sender or receiver without the one-time MAC key fails the
tag at FINAL; a resolver refusal (used bytes) ends the receive.

`cargo test -p vernam-transfer`: 8 unit (address classes allowed and refused; QR round trip
and rejects incl. host-name hints; non-local hints refused in a new pairing, a crafted QR and a
stored pairing; Wi-Fi hint; code format; BIP-39 list hash; verify-code known answer computed
outside Rust) and 10 integration: 64 MiB TCP end to end over localhost with QR pairing (falls
through a dead link-local hint and a silent listener; pairing spent after); `connect_hints`
refuses a list with a non-local hint before connecting and skips an unscoped `fe80::` hint;
SPAKE2 right and wrong code; wrong QR secret (pairing still usable after); recorded QR session
replayed over TCP and as a courier file (rejected; the recording holds no metadata); courier
round trip (stale `.part` replaced, receive into a hashing sink, second read refused as spent);
courier tampering (flipped data byte, edited ephemeral key, flipped META byte, version-1
header, dropped chunk, reordered chunks, mid-frame cut, cut before META, cut before FINAL,
trailing bytes, spliced DATA or META frame from another session; same pad in another session
gives a different verify code); metadata and length not in clear (and one META size for a
`VMT1` or a `VMD1` block); short pad source; header callback refuses then streams.
The 64 MiB test takes ~25 s in a debug build and ~3 s with `--release`.

## Spec notes

1. **Verify string bits.** SPEC says "the first 48 bits ... as 4 words / 12 digits". 4 words
   of a 2048-word list carry 44 bits and 12 decimal digits carry about 39.9 bits. Choice: take
   the first 48 bits big-endian as `v`; words = the top 44 bits as four 11-bit indexes into
   the BIP-39 English list; digits = `v mod 10^12`, zero-padded. Both forms come from the same
   48-bit value.
2. **Per-direction keys.** SPEC gives one HKDF with `info = transcript_hash` and "separate keys
   per direction". Choice: one 64-byte expand, split s2r || r2s.
3. **Nonce layout.** "direction byte || chunk index" is 9 bytes of a 24-byte XNonce: index is
   u64 little-endian, rest zero. FINAL uses the next index after the last DATA frame.
4. **AAD.** SPEC says AAD = header hash. Choice: the transcript hash (which covers the header,
   the receiver key and any SPAKE2 messages) plus the frame type byte, so a FINAL can never
   be read as DATA.
5. **Hints encoding** is unspecified: UTF-8 `ip:port` entries joined by `,`, at most 512
   bytes; IPv6 as `[addr]:port`. IP literals only (2026-12-06): a host name needs a blocking
   DNS lookup with no timeout, and a hotspot or USB link usually has no resolver.
6. **SPAKE2 roles.** Sender = side A (`vernam-xfer-1/sender`), receiver = side B
   (`vernam-xfer-1/receiver`), password = the 10 normalized digits. The receiver's X25519 key
   travels in-band and is bound by the transcript. The SPAKE2 key is the `secret` in the HKDF.
7. **Courier mode is QR-only.** SPAKE2 is interactive and the courier file has no return path.
8. **Key confirmation.** Added READY (r2s, index 0) before any pad byte is sent, and CONFIRM
   (r2s, index 1, the receiver's pad hash) after FINAL. A wrong QR secret or code fails at
   READY on the sender side (`Error::Auth`); the receiver then sees the stream end.
9. **Metadata.** The sealed META frame (version 2, note 18) carries an opaque `meta` blob (at most 65535 bytes)
   for the pad id / entropy grade / region table, so this crate does not depend on
   `vernam-otp`. The stream carries the raw pad bytes; re-encryption into `VPAD1` is the
   caller's job, through `receive_streaming`'s header callback into `Pad::create_writer`, never through a plaintext file (SPEC 2.2/2.3: pad bytes at rest
   only as per-chunk AEAD). The callback runs after META and the first DATA frame opened: both
   are sealed under the session key, so the metadata is the paired sender's, and an unpaired
   peer cannot make the receiver start a pad.
10. **Chunk size** is in META and must be exactly 1 MiB. Empty pads are rejected.
11. **Receiver session key in QR mode over TCP** (2026-12-06, review). SPEC's key uses only
    the QR secret, the static `x25519_pub` and the sender's ephemeral key, so the receiver adds
    nothing fresh: a recorded session replays to the same pairing, and a later leak of the
    stored pairing opens every recorded session. Choice: after the header the receiver sends
    a fresh X25519 key `y` (`"VXFE" | 1 | y`), and the HKDF input becomes
    `secret || X25519(eph, x25519_pub) || X25519(eph, y)` with `y` in the transcript. Code
    mode already has a fresh receiver key; the courier file cannot have one (see open issues).
12. **Header mode 3 = courier.** SPEC lists modes 1 (QR) and 2 (code). The courier file uses
    mode 3 so a recorded TCP stream is never accepted as a `.vpadx`, or the reverse.
13. **Verify code bound to the session** (2026-12-06, review). SPEC's
    `SHA-256("vernam-verify" || pad hash)` is the same on both screens under a relay that
    forwards the pad, and every frame is already authenticated, so the compare caught
    nothing. Choice: `SHA-256("vernam-verify" || pad_hash || binding)`, `binding` =
    `okm[64..96]` of the session HKDF. A relayed or substituted session shows different codes.
14. **TCP banner.** `accept_one` writes `"VXFB" | 2` so `connect_hints` can tell a Vernam
    receiver from another host on a stale hint address and move on. It is a TCP-helper
    convention outside `send` / `receive`.
15. **Single-use pairing.** SPEC does not say. A successful `receive` or `courier::read`
    destroys the pairing's secrets; a failed one keeps them so QR mode can retry.

16. **Wi-Fi hint** (2026-12-06, Android hotspot transfer). SPEC 5.1 allows `ip:port` hints
    only. A hint may also be `wifi:<base64url(ssid)>:<base64url(passphrase)>` (`wifi_hint`,
    `parse_wifi_hint`): the receiver's LocalOnlyHotspot, so the sender can join it before it
    connects. `connect_hints` skips it. The passphrase is exactly as secret as the QR code that
    carries it. SPEC 5.1 should adopt this form.
17. **Local links only** (2026-12-09, Andrew's decision after research 17, B4). SPEC 5.10
    allowed any `ip:port`. Now every hint, typed hint, bind address and TCP peer must be local
    (`addr`, SPEC 5.11): a QR or stored pairing with any other address does not parse,
    `connect_hints*` refuses the whole list before connecting, and `accept_one` closes a
    non-local peer. Loopback stays allowed for tests and for `adb forward` / `usbmuxd`
    tunnels. CGNAT `100.64/10` is refused because carriers and Tailscale route it across the
    internet; `fd7a:115c:a1e0::/48` (Tailscale's ULA prefix) for the same reason.
18. **Version 2 header** (2026-12-09, research 17 B3). Version 1 sent `total_len` and `meta`
    in clear. Version 2 keeps only magic, version, mode and `eph_pub` in clear and seals
    `chunk_size || total_len || meta_len || meta` (zero-filled to a multiple of 128) in a META
    frame at s2r index 0, sent after READY over TCP. DATA moves to indexes 1..n. The transcript
    no longer covers the metadata, but META is sealed under a key derived from it, so a relay
    cannot change it. The pad length still shows in the number and size of the DATA frames.
19. **Length-prefixed HKDF input** (2026-12-09, research 17 B14). `ikm` parts are each
    `u16 LE len || part`. Every part was 32 bytes, so version 1 had no concrete ambiguity; the
    prefix keeps a later part of another size (an ML-KEM secret) unambiguous.
20. **IPv6 link-local hints** (2026-12-09). A hint carries no scope id (refused if present):
    the receiver's interface index means nothing on the sender. `connect_hints_scoped` tries
    each interface index the app passes (`TransferOptions.link_local_scopes` over FFI);
    `connect_hints` skips such hints. A cable link usually also has an IPv4 `169.254/16`
    address, which needs no scope, so apps should put that hint first when they have it.

## Open issues

* A code-mode listener accepts one connection at a time; a LAN attacker who connects first gets
  one guess (1 in 10^10) and blocks the real sender for that attempt. The UI should show a new
  code after any failure. In QR mode a first connection costs only a retry (see API rules).
* Anyone who saw the QR code can act as a sender. Over TCP they can win the race to connect;
  by courier they can send a file at any time. The session-bound verify code makes the
  screens differ, so the human compare (and "any `Err` = discard both") is the defence.
* The address policy is necessary, not sufficient: a VPN can use a private range, and a local
  host can relay a connection from the internet. The apps must advertise and listen only on
  Wi-Fi, hotspot and wired interfaces.
* The courier file is one-way, so the receiver cannot add a fresh key. The same `.vpadx`
  decrypts again under any stored copy of the pairing, and whoever gets that copy later can
  decrypt a recorded file. The in-memory pairing is spent on success; the app must delete the
  stored copy and should reject a known `pad_id`. A pairing expiry is not built.
* TCP completion is asymmetric (two generals): the receiver can return `Ok` while the sender
  returns `Truncated`. No protocol fix removes this; the install rule above covers it.
* The sink gets pad plaintext; zeroizing it is the sink's job. Stack copies made inside the SHA-256 and ChaCha20 code are not.
21. **Re-pairing with an existing pad** (2026-12-10, research 17 §5 item 8, SPEC-v0 5.14). When
    both devices already hold a pad, META carries a reference to 32 never-used bytes of it and
    a key check. Both sides derive the re-paired keys: the same HKDF with `lp(pad_ikm)`
    appended to `ikm` and `info = SHA-256("vernam-xfer-2/repair" || transcript || u16 len ||
    reference)`, expanded to 128 bytes (`okm[96..128]` = key check). The receiver checks the key
    check and answers a second READY under the new keys before any pad byte leaves. DATA,
    FINAL and CONFIRM use the new keys; FINAL and CONFIRM carry
    `Poly1305(mac_key, SHA-256(pad) || binding)`, keyed by a one-time MAC key slot of the
    existing pad, checked in constant time on both sides. The verify code uses the new
    binding. A receiver with a resolver refuses a stream without a reference, so stripping it
    fails. A courier file cannot be re-paired (no return channel). The frame sizes (META 256
    bytes, the extra READY, the 16-byte tags) show an observer that a transfer was re-paired;
    the reference itself is sealed.
