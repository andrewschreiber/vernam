# vernam-optical

Moves a pad from one phone's screen to the other phone's camera (SPEC-v0 5.13). It is the
information-theoretic transfer mode for any pair of phones, iPhone to iPhone included, where no
cable works. Design and results: `docs/research/19-optical-codec-design-2026-12-09.md`.
Nothing here has had a cryptographer's review. No phone has run it yet.

Pure safe Rust: no I/O, no clock, no threads, no `unsafe`. Randomness comes in as an argument.

## API

| Item | Use |
|---|---|
| `Geometry::DATA` / `Geometry::CONTROL` | Data frames: 120 x 120 tiles, 8 530 pad bytes per frame. Control frames: 32 x 32 tiles, 366 message bytes. |
| `Layout::new(g)`, `encode_message(layout, msg, tile_px)` | Message to an RGB frame image (`(grid + 4) * tile_px` square, black margin). |
| `Decoder::new(&[g..]).decode(&CameraImage)` | Camera image (packed RGB/RGBA/BGRA or YUV 4:2:0, any size, skewed, blurred, noisy, colour-shifted) to `Option<DecodedFrame>`. `read_symbols` gives the raw tiles for diagnostics. |
| `Sender::new(SenderConfig { data, target_frames, meta }, rng)` | `needs_payload()`, `next_message(payload)` / `next_frame(payload, side_px)`, `on_message(ack)`, `take_confirmed()`, `status()`. |
| `Receiver::new(rng)` | `on_message(frame)`, `control_message()` / `control_frame(side_px)` (each call commits an ACK), `take_confirmed()`, `meta()`, `status()`. |
| `Sender::with_repair(cfg, RepairKey, rng)` / `Receiver::with_repair(rng, Resolver)` | Re-pairing with an existing pad (SPEC-v0 5.14): META also carries a reference to 32 never-used pad bytes and a key check; every later message is sealed under keys that include those bytes; END and DONE carry a one-time Poly1305 tag. A side without it, different bytes or a bad tag fails the session with `Error::ExistingPad`. With re-pairing and a 30-byte reference (`vernam_otp::REPAIR_REF_LEN`) the metadata may be at most 264 bytes. |
| `Status { phase, frames_confirmed, frames_lost, verify, .. }` | `verify` is the SPEC-v0 5.8 code (`vernam_transfer::verify_code`). |

Rules for the app (the FFI in `vernam-ffi/src/optical.rs` follows them):

* **A payload is `payload_len` fresh random pad bytes**, used once. A frame the receiver misses is
  discarded by both sides; it is never shown again.
* **Write confirmed frames as they come, and discard the whole pad unless the session ends
  `Complete` and both screens show the same verify code.**
* **ACK bytes may go over a local link (Wi-Fi, Bluetooth); pad bytes never do.** An ACK holds
  frame indexes only, sealed under the receiver's key.

## Tests and benchmark

```sh
scripts/heavy.sh cargo test -j 4 -p vernam-optical                       # unit, codec, session, re-pairing, 3 MiB end to end
scripts/heavy.sh cargo test -j 4 -p vernam-optical --test codec -- --ignored --nocapture   # impairment grid
scripts/heavy.sh nice -n 19 cargo run --release -j 4 -p vernam-optical --example decode_bench
```

`tests/common/mod.rs` is the camera simulator: random pose (homography), area sampling with
optional RGB-stripe subpixels (moire), rolling-shutter tear, crosstalk, white balance, exposure,
vignetting, Gaussian blur, tone curve, sensor noise, 2x downscale, JPEG-like 4:2:0 DCT coding.
The workspace builds this crate at `opt-level = 3` even in test builds.
