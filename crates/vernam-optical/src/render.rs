// SPDX-License-Identifier: AGPL-3.0-only
//! Tile symbols to an RGB image for the screen.

use crate::layout::{Layout, TileKind};

/// Black tiles around the grid. The app shows the image on black, so the quiet zone may be
/// cropped by the screen edge only beyond these tiles.
pub const MARGIN_TILES: u16 = 2;

/// The four colours, indexed by the 2 colour bits (Gray order around the hue circle:
/// red 00, yellow 01, green 11, blue 10). sRGB, full intensity.
pub(crate) const PALETTE: [[u8; 3]; 4] = [[255, 0, 0], [255, 255, 0], [0, 0, 255], [0, 255, 0]];

/// A dark quadrant shows its colour at this fraction (of 256) of full intensity, so the hue
/// stays measurable in an all-dark tile.
const DARK: u16 = 77;

/// An 8-bit RGB image, rows top to bottom, 3 bytes per pixel, no padding.
#[derive(Clone, PartialEq, Eq)]
pub struct RgbImage {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

impl std::fmt::Debug for RgbImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "RgbImage({}x{})", self.width, self.height)
    }
}

/// The colour of one quadrant of a symbol.
pub(crate) fn quadrant_rgb(symbol: u8, bright: bool) -> [u8; 3] {
    let c = PALETTE[usize::from(symbol & 3)];
    if bright {
        c
    } else {
        c.map(|v| ((u16::from(v) * DARK) >> 8) as u8)
    }
}

/// Bit for quadrant `(qx, qy)` (0 or 1 each) in a symbol's brightness nibble.
pub(crate) fn quadrant_bit(qx: usize, qy: usize) -> u8 {
    3 - (2 * qy + qx) as u8
}

/// Draws a frame: `symbols` (one per data tile, from [`Layout::encode_symbols`]) at
/// `tile_px` screen pixels per tile (an even number, at least 2), with the black margin.
pub(crate) fn render(layout: &Layout, symbols: &[u8], tile_px: u32) -> RgbImage {
    let tile_px = tile_px.max(2) & !1;
    let g = u32::from(layout.geometry.grid);
    let side = (g + 2 * u32::from(MARGIN_TILES)) * tile_px;
    let mut data = vec![0u8; (side * side * 3) as usize];
    let half = tile_px / 2;
    let mut next_data = 0usize;
    for ty in 0..g {
        for tx in 0..g {
            let kind = layout.tile(tx as u16, ty as u16);
            let quads: [[u8; 3]; 4] = match kind {
                TileKind::Anchor { white } => [if white { [255; 3] } else { [0; 3] }; 4],
                TileKind::Pilot(s) => symbol_quads(s),
                TileKind::Data(_) => {
                    let s = symbols.get(next_data).copied().unwrap_or(0);
                    next_data += 1;
                    symbol_quads(s)
                }
            };
            let x0 = (tx + u32::from(MARGIN_TILES)) * tile_px;
            let y0 = (ty + u32::from(MARGIN_TILES)) * tile_px;
            for dy in 0..tile_px {
                let row = ((y0 + dy) * side + x0) as usize * 3;
                for dx in 0..tile_px {
                    let q = quads[usize::from(dy >= half) * 2 + usize::from(dx >= half)];
                    let o = row + dx as usize * 3;
                    data[o..o + 3].copy_from_slice(&q);
                }
            }
        }
    }
    RgbImage {
        width: side,
        height: side,
        data,
    }
}

/// Quadrant colours of a symbol in the order TL, TR, BL, BR.
fn symbol_quads(s: u8) -> [[u8; 3]; 4] {
    let q = s >> 2;
    [(0, 0), (1, 0), (0, 1), (1, 1)]
        .map(|(qx, qy)| quadrant_rgb(s, q >> quadrant_bit(qx, qy) & 1 == 1))
}
