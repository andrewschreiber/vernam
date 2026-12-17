// SPDX-License-Identifier: AGPL-3.0-only
//! Frame geometry and the mapping between message bytes and tile symbols.
//!
//! A frame is a square grid of `grid x grid` tiles. Each corner holds an 8 x 8 block: a 7 x 7
//! anchor (a white ring, a black ring, a white 3 x 3 core) and a one-tile black separator.
//! Six pilot tiles per corner carry fixed symbols (orientation and colour calibration). Every
//! other tile is a data tile and carries 6 bits:
//!
//! * 4 bits of brightness, one per quadrant (bit 3 top-left, 2 top-right, 1 bottom-left,
//!   0 bottom-right; 1 = bright, 0 = dark), and
//! * 2 bits of colour, Gray-coded around the hue circle (red 00, yellow 01, green 11,
//!   blue 10), so the likely confusion (a neighbouring hue) costs one bit.
//!
//! Message bytes are split into Reed-Solomon codewords (`parity` bytes each), byte-interleaved
//! across the frame so a local defect (glare, a moire band, a torn region) costs each
//! codeword only a few bytes, XORed with a fixed keystream (so a run of zeros does not
//! draw a flat area), and read out 6 bits per data tile in raster order.

use crate::rs;

/// Anchor width in tiles.
pub const ANCHOR_TILES: u16 = 7;
/// Corner block width in tiles: the anchor plus a one-tile separator.
pub const CORNER_TILES: u16 = 8;
/// Pilot tiles per corner.
pub const PILOTS_PER_CORNER: usize = 6;
/// Pilot positions in corner-local tile coordinates (x, y) for the top-left corner; the
/// other corners mirror them.
const PILOT_POS: [(u16, u16); PILOTS_PER_CORNER] = [(8, 0), (8, 2), (8, 4), (0, 8), (2, 8), (4, 8)];

/// The two-bright, two-dark quadrant patterns. Pilots use only these, so the orientation
/// check can compare the two brightest quadrants without a calibrated threshold.
pub(crate) const TWO_BRIGHT: [u8; 6] = [0b0011, 0b0101, 0b0110, 0b1001, 0b1010, 0b1100];

/// The size of a frame and its error-correction strength. Both sides must use the same one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Geometry {
    /// Tiles per side (32..=255).
    pub grid: u16,
    /// Reed-Solomon parity bytes per codeword (2..=128); corrects `parity / 2` byte errors.
    pub parity: u8,
}

impl Geometry {
    /// Data frames: 120 x 120 tiles, 8 532 payload bytes per frame, 48 parity bytes per
    /// codeword of about 252 bytes (19 %).
    pub const DATA: Geometry = Geometry {
        grid: 120,
        parity: 48,
    };
    /// Control frames (pairing, hello, meta, acks, end, done): 32 x 32 tiles, 366 message
    /// bytes, 64 parity bytes per codeword of 186 bytes (34 %). Larger tiles on the same
    /// screen area, so a weaker (front) camera reads them.
    pub const CONTROL: Geometry = Geometry {
        grid: 32,
        parity: 64,
    };

    /// `true` for a geometry this crate can lay out.
    pub fn is_valid(&self) -> bool {
        (32..=255).contains(&self.grid)
            && (2..=128).contains(&self.parity)
            && Layout::plan(*self).is_some()
    }
}

/// Where a tile is and what it carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TileKind {
    /// Inside a corner block; `white` is the colour of this anchor module or separator.
    Anchor { white: bool },
    /// A pilot with a fixed symbol.
    Pilot(u8),
    /// The `n`-th data tile in raster order.
    Data(u32),
}

/// Everything derived from a [`Geometry`]: tile classes, codeword split, keystream. Built
/// once per geometry and reused for every frame.
#[derive(Debug, Clone)]
pub struct Layout {
    pub(crate) geometry: Geometry,
    /// Data tile coordinates in raster order.
    pub(crate) data_tiles: Vec<(u16, u16)>,
    /// Pilot tiles: coordinates and fixed symbol, corner by corner (TL, TR, BR, BL).
    pub(crate) pilots: Vec<((u16, u16), u8)>,
    /// Length of each codeword (message + parity), at most 255.
    pub(crate) codewords: Vec<usize>,
    /// Bytes in the interleaved stream.
    pub(crate) stream_len: usize,
    /// Message bytes per frame.
    pub(crate) message_len: usize,
    pub(crate) generator: Vec<u8>,
    pub(crate) keystream: Vec<u8>,
}

/// The fixed symbol of pilot `j` at corner `k`: a two-bright pattern and a colour, chosen so
/// that no other corner or mirror of the grid shows the same sequence (checked by a test).
pub(crate) fn pilot_symbol(corner: usize, j: usize) -> u8 {
    const PAT: [[usize; PILOTS_PER_CORNER]; 4] = [
        [0, 3, 5, 1, 4, 2],
        [2, 0, 4, 5, 1, 3],
        [5, 1, 2, 3, 0, 4],
        [3, 4, 1, 0, 2, 5],
    ];
    // Each colour appears six times over the 24 pilots, so every colour has a seed.
    let colour = ((corner + j) % 4) as u8;
    (TWO_BRIGHT[PAT[corner][j]] << 2) | colour
}

/// The corner block containing tile `(x, y)`, as corner-local coordinates, if any.
fn corner_local(g: u16, x: u16, y: u16) -> Option<(u16, u16)> {
    let lx = if x < CORNER_TILES {
        x
    } else if x >= g - CORNER_TILES {
        g - 1 - x
    } else {
        return None;
    };
    let ly = if y < CORNER_TILES {
        y
    } else if y >= g - CORNER_TILES {
        g - 1 - y
    } else {
        return None;
    };
    Some((lx, ly))
}

/// Corner index (0 TL, 1 TR, 2 BR, 3 BL) and tile position for a corner-local position.
pub(crate) fn corner_tile(g: u16, corner: usize, (lx, ly): (u16, u16)) -> (u16, u16) {
    match corner {
        0 => (lx, ly),
        1 => (g - 1 - lx, ly),
        2 => (g - 1 - lx, g - 1 - ly),
        _ => (lx, g - 1 - ly),
    }
}

/// The class of tile `(x, y)` without the data index (a pure function of the geometry).
fn classify(g: u16, x: u16, y: u16) -> Option<TileKind> {
    if let Some((lx, ly)) = corner_local(g, x, y) {
        if lx == ANCHOR_TILES || ly == ANCHOR_TILES {
            return Some(TileKind::Anchor { white: false });
        }
        let d = lx.abs_diff(3).max(ly.abs_diff(3));
        return Some(TileKind::Anchor { white: d != 2 });
    }
    for corner in 0..4 {
        for (j, &p) in PILOT_POS.iter().enumerate() {
            if corner_tile(g, corner, p) == (x, y) {
                return Some(TileKind::Pilot(pilot_symbol(corner, j)));
            }
        }
    }
    None
}

impl Layout {
    /// The codeword split for `g`, or `None` if the geometry cannot carry a message.
    fn plan(g: Geometry) -> Option<(usize, Vec<usize>, usize)> {
        if !(32..=255).contains(&g.grid) || !(2..=128).contains(&g.parity) {
            return None;
        }
        let grid = usize::from(g.grid);
        let reserved = 4 * usize::from(CORNER_TILES).pow(2) + 4 * PILOTS_PER_CORNER;
        let data = grid * grid - reserved;
        let stream = data * 6 / 8;
        let count = stream.div_ceil(255);
        let lens: Vec<usize> = (0..count)
            .map(|i| stream / count + usize::from(i < stream % count))
            .collect();
        let parity = usize::from(g.parity);
        if lens.iter().any(|&n| n <= parity + 8) {
            return None;
        }
        let message = stream - count * parity;
        Some((stream, lens, message))
    }

    /// The layout of `g`. Panics on an invalid geometry (see [`Geometry::is_valid`]).
    pub fn new(g: Geometry) -> Layout {
        let (stream_len, codewords, message_len) =
            Layout::plan(g).expect("invalid optical geometry");
        let mut data_tiles = Vec::new();
        for y in 0..g.grid {
            for x in 0..g.grid {
                if classify(g.grid, x, y).is_none() {
                    data_tiles.push((x, y));
                }
            }
        }
        let pilots = (0..4)
            .flat_map(|c| {
                PILOT_POS
                    .iter()
                    .enumerate()
                    .map(move |(j, &p)| (corner_tile(g.grid, c, p), pilot_symbol(c, j)))
            })
            .collect();
        Layout {
            geometry: g,
            data_tiles,
            pilots,
            codewords,
            stream_len,
            message_len,
            generator: rs::generator(usize::from(g.parity)),
            keystream: keystream(stream_len + 1),
        }
    }

    pub fn geometry(&self) -> Geometry {
        self.geometry
    }

    /// Message bytes one frame carries.
    pub fn message_len(&self) -> usize {
        self.message_len
    }

    /// The class of tile `(x, y)`.
    pub(crate) fn tile(&self, x: u16, y: u16) -> TileKind {
        classify(self.geometry.grid, x, y).unwrap_or(TileKind::Data(0))
    }

    /// Message (zero-filled to [`message_len`](Self::message_len)) to one 6-bit symbol per
    /// data tile.
    pub(crate) fn encode_symbols(&self, message: &[u8]) -> Vec<u8> {
        debug_assert!(message.len() <= self.message_len);
        let parity = usize::from(self.geometry.parity);
        let mut cws: Vec<Vec<u8>> = Vec::with_capacity(self.codewords.len());
        let mut off = 0;
        for &n in &self.codewords {
            let k = n - parity;
            let mut cw = vec![0u8; n];
            let end = (off + k).min(message.len());
            if off < end {
                cw[..end - off].copy_from_slice(&message[off..end]);
            }
            let par = rs::encode(&cw[..k], &self.generator);
            cw[k..].copy_from_slice(&par);
            cws.push(cw);
            off += k;
        }
        let mut stream = self.interleave(&cws);
        stream.push(0);
        for (b, k) in stream.iter_mut().zip(&self.keystream) {
            *b ^= k;
        }
        bytes_to_symbols(&stream, self.data_tiles.len())
    }

    /// Byte-interleave: byte `j` of every codeword, then byte `j + 1`, ...
    fn interleave(&self, cws: &[Vec<u8>]) -> Vec<u8> {
        let max = self.codewords.iter().copied().max().unwrap_or(0);
        let mut out = Vec::with_capacity(self.stream_len);
        for j in 0..max {
            for cw in cws {
                if j < cw.len() {
                    out.push(cw[j]);
                }
            }
        }
        out
    }

    /// Symbols back to the descrambled, de-interleaved codewords (before error correction).
    pub(crate) fn symbols_to_codewords(&self, symbols: &[u8]) -> Vec<Vec<u8>> {
        let mut stream = symbols_to_bytes(symbols, self.stream_len);
        for (b, k) in stream.iter_mut().zip(&self.keystream) {
            *b ^= k;
        }
        let mut cws: Vec<Vec<u8>> = self
            .codewords
            .iter()
            .map(|&n| Vec::with_capacity(n))
            .collect();
        let max = self.codewords.iter().copied().max().unwrap_or(0);
        let mut it = stream.into_iter();
        for j in 0..max {
            for (cw, &n) in cws.iter_mut().zip(&self.codewords) {
                if j < n {
                    cw.push(it.next().unwrap_or(0));
                }
            }
        }
        cws
    }

    /// Error-corrects the codewords and joins their message parts. `None` if any codeword
    /// fails; otherwise the message and the number of corrected bytes.
    pub(crate) fn correct(&self, mut cws: Vec<Vec<u8>>) -> Option<(Vec<u8>, usize)> {
        let parity = usize::from(self.geometry.parity);
        let mut msg = Vec::with_capacity(self.message_len);
        let mut fixed = 0;
        for cw in cws.iter_mut() {
            fixed += rs::decode(cw, parity)?;
            msg.extend_from_slice(&cw[..cw.len() - parity]);
        }
        Some((msg, fixed))
    }
}

/// A fixed xorshift32 keystream (not a secret: it only whitens the tile pattern).
fn keystream(len: usize) -> Vec<u8> {
    let mut s: u32 = 0x9e37_79b9;
    (0..len)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            (s >> 24) as u8
        })
        .collect()
}

/// Big-endian bit stream, 6 bits per symbol; missing bits are zero.
fn bytes_to_symbols(bytes: &[u8], count: usize) -> Vec<u8> {
    (0..count)
        .map(|i| {
            let mut v = 0u8;
            for b in 0..6 {
                let bit = i * 6 + b;
                let byte = bytes.get(bit / 8).copied().unwrap_or(0);
                v = (v << 1) | ((byte >> (7 - bit % 8)) & 1);
            }
            v
        })
        .collect()
}

/// The inverse of [`bytes_to_symbols`] for the first `len` bytes.
fn symbols_to_bytes(symbols: &[u8], len: usize) -> Vec<u8> {
    let mut out = vec![0u8; len];
    for (i, &s) in symbols.iter().enumerate() {
        for b in 0..6 {
            let bit = i * 6 + b;
            if bit / 8 >= len {
                return out;
            }
            out[bit / 8] |= ((s >> (5 - b)) & 1) << (7 - bit % 8);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_geometries() {
        let d = Layout::new(Geometry::DATA);
        assert_eq!(d.data_tiles.len(), 120 * 120 - 256 - 24);
        assert_eq!(d.message_len(), 8574);
        assert!(d.codewords.iter().all(|&n| n <= 255));
        let c = Layout::new(Geometry::CONTROL);
        assert_eq!(c.message_len(), 366);
        assert!(!Geometry {
            grid: 31,
            parity: 8
        }
        .is_valid());
        assert!(!Geometry {
            grid: 32,
            parity: 200
        }
        .is_valid());
    }

    #[test]
    fn symbols_round_trip_and_correct_errors() {
        let l = Layout::new(Geometry::CONTROL);
        let msg: Vec<u8> = (0..l.message_len()).map(|i| (i * 7 + 3) as u8).collect();
        let mut sym = l.encode_symbols(&msg);
        assert!(sym.iter().all(|&s| s < 64));
        for i in (0..sym.len()).step_by(40) {
            sym[i] ^= 0b100001;
        }
        let (out, fixed) = l.correct(l.symbols_to_codewords(&sym)).unwrap();
        assert_eq!(out, msg);
        assert!(fixed > 0);
    }

    /// Under each of the seven wrong symmetries of the square (rotations, mirrors), the
    /// pilots a decoder reads must mostly differ from the expected ones, or the orientation
    /// would be ambiguous.
    #[test]
    fn pilots_identify_the_orientation() {
        let g = 32u16;
        let sym_at = |x: u16, y: u16| match classify(g, x, y) {
            Some(TileKind::Pilot(s)) => Some(s),
            _ => None,
        };
        let quadrant_bit = |qx: f32, qy: f32| match (qx > 0.5, qy > 0.5) {
            (false, false) => 3,
            (true, false) => 2,
            (false, true) => 1,
            (true, true) => 0,
        };
        // What a decoder reads at hypothesized quadrants, given the true pattern `q` and the
        // map `f` from a hypothesized in-tile position to the true in-tile position.
        let map_q = |q: u8, f: &dyn Fn(f32, f32) -> (f32, f32)| {
            let mut out = 0u8;
            for (qx, qy) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                let (tx, ty) = f(qx, qy);
                if q >> quadrant_bit(tx, ty) & 1 == 1 {
                    out |= 1 << quadrant_bit(qx, qy);
                }
            }
            out
        };
        let n = f32::from(g);
        type Symmetry = Box<dyn Fn(f32, f32) -> (f32, f32)>;
        let syms: Vec<Symmetry> = vec![
            Box::new(move |x, y| (n - x, y)),
            Box::new(move |x, y| (x, n - y)),
            Box::new(move |x, y| (n - x, n - y)),
            Box::new(|x, y| (y, x)),
            Box::new(move |x, y| (n - y, x)),
            Box::new(move |x, y| (y, n - x)),
            Box::new(move |x, y| (n - y, n - x)),
        ];
        for f in &syms {
            let mut same = 0;
            for corner in 0..4 {
                for (j, &p) in PILOT_POS.iter().enumerate() {
                    let (x, y) = corner_tile(g, corner, p);
                    let (mx, my) = f(f32::from(x) + 0.5, f32::from(y) + 0.5);
                    let (tx, ty) = (mx.floor() as u16, my.floor() as u16);
                    let truth = sym_at(tx, ty).unwrap();
                    let expect = pilot_symbol(corner, j);
                    // What a decoder under the wrong orientation reads at this pilot.
                    let seen = map_q(truth >> 2, &|qx, qy| {
                        let (a, b) = f(f32::from(x) + qx, f32::from(y) + qy);
                        (a - f32::from(tx), b - f32::from(ty))
                    });
                    if seen == expect >> 2 {
                        same += 1;
                    }
                }
            }
            assert!(
                same <= 10,
                "a wrong orientation matches {same} of 24 pilots"
            );
        }
    }
}
