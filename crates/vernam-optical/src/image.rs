// SPDX-License-Identifier: AGPL-3.0-only
//! Camera images as the platforms deliver them: packed RGB / RGBA / BGRA, or YUV 4:2:0 with
//! a full-resolution luma plane and half-resolution chroma (I420, NV12, NV21, Android
//! `YUV_420_888` through the plane strides).

/// Byte order of a packed pixel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixelFormat {
    Rgb,
    Rgba,
    Bgra,
}

impl PixelFormat {
    fn bytes(self) -> usize {
        match self {
            PixelFormat::Rgb => 3,
            PixelFormat::Rgba | PixelFormat::Bgra => 4,
        }
    }

    /// Offsets of R, G, B within a pixel.
    fn order(self) -> [usize; 3] {
        match self {
            PixelFormat::Rgb | PixelFormat::Rgba => [0, 1, 2],
            PixelFormat::Bgra => [2, 1, 0],
        }
    }
}

/// A packed image. `stride` is the byte distance between rows (at least `width * bytes`).
#[derive(Debug, Clone, Copy)]
pub struct PackedImage<'a> {
    pub width: u32,
    pub height: u32,
    pub stride: usize,
    pub format: PixelFormat,
    pub data: &'a [u8],
}

/// A YUV 4:2:0 image (BT.601 matrix). The chroma planes are `ceil(width / 2) x
/// ceil(height / 2)` samples; `uv_pixel_stride` is 1 for planar (I420) and 2 for
/// interleaved (NV12: `u = &uv[0..]`, `v = &uv[1..]`; NV21 the reverse).
#[derive(Debug, Clone, Copy)]
pub struct Yuv420Image<'a> {
    pub width: u32,
    pub height: u32,
    pub y: &'a [u8],
    pub y_stride: usize,
    pub u: &'a [u8],
    pub v: &'a [u8],
    pub uv_stride: usize,
    pub uv_pixel_stride: usize,
    /// `true`: Y and chroma use 0..255 (iOS `420f`, JPEG). `false`: video range 16..235.
    pub full_range: bool,
}

/// One camera frame.
#[derive(Debug, Clone, Copy)]
pub enum CameraImage<'a> {
    Packed(PackedImage<'a>),
    Yuv420(Yuv420Image<'a>),
}

impl CameraImage<'_> {
    pub fn width(&self) -> u32 {
        match self {
            CameraImage::Packed(p) => p.width,
            CameraImage::Yuv420(y) => y.width,
        }
    }

    pub fn height(&self) -> u32 {
        match self {
            CameraImage::Packed(p) => p.height,
            CameraImage::Yuv420(y) => y.height,
        }
    }

    /// `true` when every row and plane the dimensions promise is inside the buffers.
    pub fn is_valid(&self) -> bool {
        fn fits(len: usize, rows: usize, stride: usize, row_bytes: usize) -> bool {
            rows == 0
                || (stride >= row_bytes
                    && (rows - 1)
                        .checked_mul(stride)
                        .and_then(|v| v.checked_add(row_bytes))
                        .is_some_and(|need| need <= len))
        }
        let (w, h) = (self.width() as usize, self.height() as usize);
        if w < 16 || h < 16 {
            return false;
        }
        match self {
            CameraImage::Packed(p) => fits(p.data.len(), h, p.stride, w * p.format.bytes()),
            CameraImage::Yuv420(y) => {
                let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
                let crow = (cw - 1) * y.uv_pixel_stride + 1;
                y.uv_pixel_stride >= 1
                    && fits(y.y.len(), h, y.y_stride, w)
                    && fits(y.u.len(), ch, y.uv_stride, crow)
                    && fits(y.v.len(), ch, y.uv_stride, crow)
            }
        }
    }

    /// RGB (0..255) of pixel `(x, y)`, clamped to the image.
    #[inline]
    pub(crate) fn rgb(&self, x: i32, y: i32) -> [f32; 3] {
        let x = x.clamp(0, self.width() as i32 - 1) as usize;
        let y = y.clamp(0, self.height() as i32 - 1) as usize;
        match self {
            CameraImage::Packed(p) => {
                let o = y * p.stride + x * p.format.bytes();
                let [r, g, b] = p.format.order();
                [p.data[o + r], p.data[o + g], p.data[o + b]].map(f32::from)
            }
            CameraImage::Yuv420(i) => {
                let luma = f32::from(i.y[y * i.y_stride + x]);
                let c = (y / 2) * i.uv_stride + (x / 2) * i.uv_pixel_stride;
                yuv_to_rgb(luma, f32::from(i.u[c]), f32::from(i.v[c]), i.full_range)
            }
        }
    }

    /// RGB at a sub-pixel position (pixel centres on integers), bilinear. For YUV the luma
    /// and the chroma are each interpolated at their own resolution.
    pub(crate) fn rgb_bilinear(&self, x: f32, y: f32) -> [f32; 3] {
        match self {
            CameraImage::Packed(_) => {
                let (x0, y0) = (x.floor(), y.floor());
                let (fx, fy) = (x - x0, y - y0);
                let (xi, yi) = (x0 as i32, y0 as i32);
                let a = self.rgb(xi, yi);
                let b = self.rgb(xi + 1, yi);
                let c = self.rgb(xi, yi + 1);
                let d = self.rgb(xi + 1, yi + 1);
                [0, 1, 2].map(|k| {
                    let top = a[k] + (b[k] - a[k]) * fx;
                    let bot = c[k] + (d[k] - c[k]) * fx;
                    top + (bot - top) * fy
                })
            }
            CameraImage::Yuv420(i) => {
                let luma = bilinear(x, y, i.width, i.height, |px, py| i.y[py * i.y_stride + px]);
                let (cx, cy) = ((x - 0.5) * 0.5, (y - 0.5) * 0.5);
                let (cw, ch) = (i.width.div_ceil(2), i.height.div_ceil(2));
                let u = bilinear(cx, cy, cw, ch, |px, py| {
                    i.u[py * i.uv_stride + px * i.uv_pixel_stride]
                });
                let v = bilinear(cx, cy, cw, ch, |px, py| {
                    i.v[py * i.uv_stride + px * i.uv_pixel_stride]
                });
                yuv_to_rgb(luma, u, v, i.full_range)
            }
        }
    }

    /// Mean RGB of the 2 x 2 pixels `(x..=x+1, y..=y+1)`, clamped to the image. For YUV the
    /// four lumas and their chroma samples are averaged first (the conversion is affine, so
    /// this equals the mean of the converted pixels).
    #[inline]
    fn box_rgb(&self, x: usize, y: usize) -> [f32; 3] {
        let (w, h) = (self.width() as usize, self.height() as usize);
        let (x1, y1) = ((x + 1).min(w - 1), (y + 1).min(h - 1));
        match self {
            CameraImage::Packed(p) => {
                let n = p.format.bytes();
                let [r, g, b] = p.format.order();
                let mut acc = [0u32; 3];
                for (xx, yy) in [(x, y), (x1, y), (x, y1), (x1, y1)] {
                    let o = yy * p.stride + xx * n;
                    acc[0] += u32::from(p.data[o + r]);
                    acc[1] += u32::from(p.data[o + g]);
                    acc[2] += u32::from(p.data[o + b]);
                }
                acc.map(|v| v as f32 * 0.25)
            }
            CameraImage::Yuv420(i) => {
                let (mut l, mut u, mut v) = (0u32, 0u32, 0u32);
                for (xx, yy) in [(x, y), (x1, y), (x, y1), (x1, y1)] {
                    l += u32::from(i.y[yy * i.y_stride + xx]);
                    let c = (yy / 2) * i.uv_stride + (xx / 2) * i.uv_pixel_stride;
                    u += u32::from(i.u[c]);
                    v += u32::from(i.v[c]);
                }
                yuv_to_rgb(
                    l as f32 * 0.25,
                    u as f32 * 0.25,
                    v as f32 * 0.25,
                    i.full_range,
                )
            }
        }
    }

    /// Whiteness, `min(R, G, B)` after a 2 x 2 box filter, of a region sampled every `step`
    /// pixels: output pixel `(i, j)` covers image pixels `(x0 + step * i ..= +1, y0 + step * j
    /// ..= +1)`, centre `(x0 + step * i + 0.5, y0 + step * j + 0.5)`. High only where the
    /// screen shows white (the anchors), since every data colour has a zero channel; the box
    /// removes most subpixel colour fringes (moire). Returns `(plane, width, height)`.
    pub(crate) fn whiteness(
        &self,
        x0: usize,
        y0: usize,
        w: usize,
        h: usize,
        step: usize,
    ) -> (Vec<u8>, usize, usize) {
        let (iw, ih) = (self.width() as usize, self.height() as usize);
        let ow = w.min(iw.saturating_sub(x0)) / step;
        let oh = h.min(ih.saturating_sub(y0)) / step;
        let mut out = Vec::with_capacity(ow * oh);
        for j in 0..oh {
            for i in 0..ow {
                let c = self.box_rgb(x0 + step * i, y0 + step * j);
                out.push(c[0].min(c[1]).min(c[2]).clamp(0.0, 255.0) as u8);
            }
        }
        (out, ow, oh)
    }
}

/// Bilinear read of a `w x h` plane through `at(x, y)`, clamped at the edges.
#[inline]
fn bilinear(x: f32, y: f32, w: u32, h: u32, at: impl Fn(usize, usize) -> u8) -> f32 {
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let cl = |v: f32, max: u32| (v as i32).clamp(0, max as i32 - 1) as usize;
    let (xa, xb) = (cl(x0, w), cl(x0 + 1.0, w));
    let (ya, yb) = (cl(y0, h), cl(y0 + 1.0, h));
    let p = |px, py| f32::from(at(px, py));
    let top = p(xa, ya) + (p(xb, ya) - p(xa, ya)) * fx;
    let bot = p(xa, yb) + (p(xb, yb) - p(xa, yb)) * fx;
    top + (bot - top) * fy
}

/// BT.601 YCbCr to RGB, 0..255 (not clamped, so averages stay unbiased).
#[inline]
pub(crate) fn yuv_to_rgb(y: f32, u: f32, v: f32, full_range: bool) -> [f32; 3] {
    let (y, u, v) = if full_range {
        (y, u - 128.0, v - 128.0)
    } else {
        (
            (y - 16.0) * (255.0 / 219.0),
            (u - 128.0) * (255.0 / 224.0),
            (v - 128.0) * (255.0 / 224.0),
        )
    };
    [
        y + 1.402 * v,
        y - 0.344_136 * u - 0.714_136 * v,
        y + 1.772 * u,
    ]
}
