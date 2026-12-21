//! Bitmap primitives, BT.709 YCbCr ↔ RGB conversion, trimming, OCR binarization,
//! and a minimal zero-dependency PNG encoder (stored DEFLATE blocks + CRC32 + Adler-32).

/// Straight RGBA8 pixel color.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct RgbaColor {
    /// Red channel (0–255).
    pub r: u8,
    /// Green channel (0–255).
    pub g: u8,
    /// Blue channel (0–255).
    pub b: u8,
    /// Alpha channel (0 = transparent, 255 = opaque).
    pub a: u8,
}

impl RgbaColor {
    /// Fully transparent black.
    pub const TRANSPARENT: Self = Self { r: 0, g: 0, b: 0, a: 0 };
    /// Opaque white.
    pub const WHITE: Self = Self { r: 255, g: 255, b: 255, a: 255 };
    /// Opaque black.
    pub const BLACK: Self = Self { r: 0, g: 0, b: 0, a: 255 };

    /// Creates an RGBA color.
    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }
}

/// Converts studio-range BT.709 `(Y, Cb, Cr, Alpha)` to [`RgbaColor`].
///
/// Verified against Subtitle Edit's `ColorUtilsTest.TextStPalette_YCbCr_MapsToRgbNotBgr`
/// (`Y=81, Cb=90, Cr=240` → red-dominant RGB, NOT BGR!).
pub fn ycbcr_bt709_to_rgba(y: u8, cb: u8, cr: u8, a: u8) -> RgbaColor {
    let yf = (y as f64 - 16.0).max(0.0);
    let cbf = cb as f64 - 128.0;
    let crf = cr as f64 - 128.0;

    let r = (1.164 * yf + 1.793 * crf).round().clamp(0.0, 255.0) as u8;
    let g = (1.164 * yf - 0.213 * cbf - 0.533 * crf)
        .round()
        .clamp(0.0, 255.0) as u8;
    let b = (1.164 * yf + 2.112 * cbf).round().clamp(0.0, 255.0) as u8;
    RgbaColor { r, g, b, a }
}

/// Converts [`RgbaColor`] to studio-range BT.709 `(Y, Cr, Cb, Alpha)` (note PGS `PDS` order: `Y, Cr, Cb, A`).
pub fn rgba_to_ycbcr_bt709(c: RgbaColor) -> (u8, u8, u8, u8) {
    let r = c.r as f64;
    let g = c.g as f64;
    let b = c.b as f64;
    let y = (16.0 + 0.183 * r + 0.614 * g + 0.062 * b)
        .round()
        .clamp(16.0, 235.0) as u8;
    let cb = (128.0 - 0.101 * r - 0.339 * g + 0.439 * b)
        .round()
        .clamp(16.0, 240.0) as u8;
    let cr = (128.0 + 0.439 * r - 0.399 * g - 0.040 * b)
        .round()
        .clamp(16.0, 240.0) as u8;
    (y, cr, cb, c.a)
}

/// Palette-indexed bitmap (used natively by Blu-ray PGS and DVD VobSub).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedBitmap {
    /// Width in pixels.
    pub width: u16,
    /// Height in pixels.
    pub height: u16,
    /// Palette entries (up to 256 for PGS, 4/16 for VobSub).
    pub palette: Vec<RgbaColor>,
    /// Row-major palette indices (`width * height`).
    pub pixels: Vec<u8>,
}

impl IndexedBitmap {
    /// Expands this indexed bitmap to an [`RgbaBitmap`].
    pub fn to_rgba(&self) -> RgbaBitmap {
        let mut data = Vec::with_capacity(self.pixels.len() * 4);
        for &idx in &self.pixels {
            let c = self
                .palette
                .get(idx as usize)
                .copied()
                .unwrap_or(RgbaColor::TRANSPARENT);
            data.extend_from_slice(&[c.r, c.g, c.b, c.a]);
        }
        RgbaBitmap {
            width: self.width as u32,
            height: self.height as u32,
            data,
        }
    }
}

/// Straight RGBA8 pixel buffer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbaBitmap {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Row-major RGBA bytes (`width * height * 4`).
    pub data: Vec<u8>,
}

impl RgbaBitmap {
    /// Creates an RGBA bitmap filled with transparent black.
    pub fn empty(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            data: vec![0u8; (width as usize) * (height as usize) * 4],
        }
    }

    /// Gets the pixel at `(x, y)`.
    pub fn pixel(&self, x: u32, y: u32) -> RgbaColor {
        let off = ((y * self.width + x) * 4) as usize;
        RgbaColor {
            r: self.data[off],
            g: self.data[off + 1],
            b: self.data[off + 2],
            a: self.data[off + 3],
        }
    }

    /// Sets the pixel at `(x, y)`.
    pub fn set_pixel(&mut self, x: u32, y: u32, c: RgbaColor) {
        let off = ((y * self.width + x) * 4) as usize;
        self.data[off] = c.r;
        self.data[off + 1] = c.g;
        self.data[off + 2] = c.b;
        self.data[off + 3] = c.a;
    }

    /// Crops transparent margins (`alpha <= min_alpha`) and returns `(trimmed, offset_x, offset_y)`.
    ///
    /// Matches Subtitle Edit's `SkiaExtTrimTest`. Returns `None` if all pixels are transparent.
    pub fn trim_transparent_bounds(&self, min_alpha: u8) -> Option<(Self, u32, u32)> {
        let mut min_x = self.width;
        let mut min_y = self.height;
        let mut max_x = 0u32;
        let mut max_y = 0u32;
        let mut found = false;

        for y in 0..self.height {
            for x in 0..self.width {
                if self.pixel(x, y).a > min_alpha {
                    found = true;
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    max_x = max_x.max(x);
                    max_y = max_y.max(y);
                }
            }
        }
        if !found {
            return None;
        }
        let nw = max_x - min_x + 1;
        let nh = max_y - min_y + 1;
        let mut out = Self::empty(nw, nh);
        for y in 0..nh {
            let src_start = (((min_y + y) * self.width + min_x) * 4) as usize;
            let dst_start = (y * nw * 4) as usize;
            let row_bytes = (nw * 4) as usize;
            out.data[dst_start..dst_start + row_bytes]
                .copy_from_slice(&self.data[src_start..src_start + row_bytes]);
        }
        Some((out, min_x, min_y))
    }

    /// Binarizes to crisp **black text on pure white background** for OCR engines
    /// (matches Subtitle Edit's `NikseBitmapOcrBinarizeTest`).
    pub fn binarize_for_ocr(&self, luminance_threshold: u8) -> Self {
        let mut out = Self::empty(self.width, self.height);
        for i in (0..self.data.len()).step_by(4) {
            let r = self.data[i] as f64;
            let g = self.data[i + 1] as f64;
            let b = self.data[i + 2] as f64;
            let a = self.data[i + 3];
            let luma = (0.299 * r + 0.587 * g + 0.114 * b).round() as u8;
            let is_fg = a >= 128 && luma >= luminance_threshold;
            let v = if is_fg { 0u8 } else { 255u8 };
            out.data[i] = v;
            out.data[i + 1] = v;
            out.data[i + 2] = v;
            out.data[i + 3] = 255;
        }
        out
    }

    /// Encodes as a valid **zero-dependency PNG** (RGBA8, uncompressed DEFLATE blocks).
    pub fn to_png_bytes(&self) -> Vec<u8> {
        let mut raw = Vec::with_capacity((self.width as usize * 4 + 1) * self.height as usize);
        let row_bytes = self.width as usize * 4;
        for y in 0..self.height as usize {
            raw.push(0); // filter type 0 (None)
            raw.extend_from_slice(&self.data[y * row_bytes..(y + 1) * row_bytes]);
        }

        let zlib = wrap_zlib_stored(&raw);
        let mut out = Vec::with_capacity(64 + zlib.len());
        out.extend_from_slice(b"\x89PNG\r\n\x1a\n");

        let mut ihdr = Vec::with_capacity(13);
        ihdr.extend_from_slice(&self.width.to_be_bytes());
        ihdr.extend_from_slice(&self.height.to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8-bit RGBA, deflate, no interlace
        write_png_chunk(&mut out, b"IHDR", &ihdr);
        write_png_chunk(&mut out, b"IDAT", &zlib);
        write_png_chunk(&mut out, b"IEND", &[]);
        out
    }
}

fn wrap_zlib_stored(raw: &[u8]) -> Vec<u8> {
    let mut z = Vec::with_capacity(raw.len() + 32);
    z.extend_from_slice(&[0x78, 0x01]); // zlib header (CM=8, CINFO=7, FCHECK ok)
    let mut pos = 0usize;
    while pos < raw.len() || raw.is_empty() {
        let chunk_len = (raw.len() - pos).min(65_535);
        let is_final = pos + chunk_len >= raw.len();
        z.push(if is_final { 1 } else { 0 });
        let len = chunk_len as u16;
        z.extend_from_slice(&len.to_le_bytes());
        z.extend_from_slice(&(!len).to_le_bytes());
        z.extend_from_slice(&raw[pos..pos + chunk_len]);
        pos += chunk_len;
        if is_final {
            break;
        }
    }
    z.extend_from_slice(&adler32(raw).to_be_bytes());
    z
}

fn write_png_chunk(dst: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    dst.extend_from_slice(&(data.len() as u32).to_be_bytes());
    dst.extend_from_slice(kind);
    dst.extend_from_slice(data);
    let mut crc_buf = Vec::with_capacity(4 + data.len());
    crc_buf.extend_from_slice(kind);
    crc_buf.extend_from_slice(data);
    dst.extend_from_slice(&crc32(&crc_buf).to_be_bytes());
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            if (crc & 1) != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    let mut a = 1u32;
    let mut b = 0u32;
    for &byte in data {
        a = (a + byte as u32) % 65_521;
        b = (b + a) % 65_521;
    }
    (b << 16) | a
}
