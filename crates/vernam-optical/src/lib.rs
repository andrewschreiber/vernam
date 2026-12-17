// SPDX-License-Identifier: AGPL-3.0-only
//! vernam-optical: move a pad from one phone screen to the other phone's camera (SPEC-v0
//! 5.13, design in `docs/research/19-optical-codec-design-2026-12-09.md`).
//!
//! * The code: a clean-room colour tile code. A square grid of tiles; four corner anchors;
//!   each data tile carries 4 brightness bits (quadrants) and 2 hue bits; Reed-Solomon per
//!   frame ([`Geometry`], [`encode_message`], [`Decoder`]).
//! * The session: the sender shows a pairing frame, then sealed data frames of fresh random
//!   pad bytes; the receiver answers with compact acknowledgement frames on its own screen
//!   (or the same bytes over a local link: they hold frame indexes, never pad bytes). A frame
//!   the receiver missed is skipped by both sides. The pad is the first `target_frames`
//!   frames both sides confirmed, in index order, checked by a hash and the SPEC-v0 5.8
//!   verify code ([`Sender`], [`Receiver`]).
//! * Defense in depth: each data frame is sealed with XChaCha20-Poly1305 under a key from the
//!   optical pairing secret and an X25519 exchange. Against anyone who did not see the screen
//!   the pad is information-theoretic; against anyone who filmed it, computational.
//!
//! Everything here is pure: no I/O, no clock, no threads. Randomness comes in as arguments.
//! Nothing here has had a cryptographer's review.

mod decode;
mod finder;
mod homography;
mod image;
mod layout;
mod render;
mod rs;
mod session;

pub use decode::{DecodedFrame, Decoder, SymbolFrame};
pub use image::{CameraImage, PackedImage, PixelFormat, Yuv420Image};
pub use layout::{Geometry, Layout};
pub use render::{RgbImage, MARGIN_TILES};
pub use session::{
    payload_len, Error, FrameKind, Phase, Receiver, Resolver, Sender, SenderConfig, Status,
    ACK_WINDOW, MAX_META, PROTOCOL_VERSION,
};

/// Draws `message` (at most `layout.message_len()` bytes, zero-filled) as a frame image with
/// `tile_px` screen pixels per tile (even, at least 2). The image is
/// `(grid + 2 * MARGIN_TILES) * tile_px` pixels square.
pub fn encode_message(layout: &Layout, message: &[u8], tile_px: u32) -> RgbImage {
    let n = message.len().min(layout.message_len());
    render::render(layout, &layout.encode_symbols(&message[..n]), tile_px)
}

/// The tile symbols [`encode_message`] draws for `message` (for tests and diagnostics: compare
/// with [`SymbolFrame::symbols`] to measure the raw error rate).
pub fn message_symbols(layout: &Layout, message: &[u8]) -> Vec<u8> {
    let n = message.len().min(layout.message_len());
    layout.encode_symbols(&message[..n])
}
