//! DVB Subtitles (ETS 300 743) binary decoder & safe PES packet parser.
//!
//! Supports:
//! - Safe `private_stream_1` PES framing (`parse_dvbsub_pes`), clamping declared
//!   `PES_packet_length` strictly to the valid buffer slice (matching Subtitle Edit's
//!   `DvbSubPesTest`).
//! - DVB segment decoding (`sync_byte == 0x0F`):
//!   - `0x10` Page Composition Segment (PCS)
//!   - `0x11` Region Composition Segment (RCS)
//!   - `0x12` CLUT Definition Segment (CDS — BT.709 `Y, Cr, Cb, T` → `RgbaColor`)
//!   - `0x13` Object Data Segment (ODS — interlaced **2-bpp, 4-bpp, and 8-bpp** RLE)
//!   - `0x14` Display Definition Segment (DDS)
//!   - `0x80` End of Display Set
//!
//! Zero external dependencies, zero `unsafe`.

use crate::bitmap::{IndexedBitmap, RgbaColor, ycbcr_bt709_to_rgba};
use std::collections::BTreeMap;
use subcore::time::Timestamp;

const SEG_PCS: u8 = 0x10;
const SEG_RCS: u8 = 0x11;
const SEG_CDS: u8 = 0x12;
const SEG_ODS: u8 = 0x13;
const SEG_DDS: u8 = 0x14;
const SEG_END: u8 = 0x80;

/// Parsed DVB subtitle `private_stream_1` PES packet header and clamped payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DvbSubPes {
    /// PES stream ID (typically `0xBD` for `private_stream_1`).
    pub stream_id: u8,
    /// Clamped PES length field (never exceeds valid input slice).
    pub length: usize,
    /// PES header data length byte.
    pub header_data_length: u8,
    /// Decoded 90 kHz PTS timestamp (when `PTS_DTS_flags` bit 7 is set).
    pub pts: Option<Timestamp>,
    /// Subtitle stream ID byte (e.g. `0x20` for DVB/VobSub sub-picture).
    pub sub_picture_stream_id: u8,
    /// Raw DVB subtitle payload starting after the PES header (and `0x20` stream ID if present).
    pub payload: Vec<u8>,
}

/// Safely parses a DVB subtitle PES packet from `buf[offset..offset + valid_len]`.
///
/// Mirrors Subtitle Edit's `DvbSubPes` bounds guarantees:
/// - Returns `None` if `valid_len < 9` or start code is not `00 00 01`.
/// - Clamps oversized declared `PES_packet_length` strictly to `valid_len - 6`
///   so trailing bytes in an oversized/pooled buffer are never read.
pub fn parse_dvbsub_pes(buf: &[u8], offset: usize, valid_len: usize) -> Option<DvbSubPes> {
    if valid_len < 9 || offset >= buf.len() {
        return None;
    }
    let avail = valid_len.min(buf.len() - offset);
    if avail < 9 {
        return None;
    }
    let s = &buf[offset..offset + avail];
    if s[0] != 0x00 || s[1] != 0x00 || s[2] != 0x01 {
        return None;
    }
    let stream_id = s[3];
    let declared = u16::from_be_bytes([s[4], s[5]]) as usize;
    let max_len = avail - 6;
    let length = if declared == 0 {
        max_len
    } else {
        declared.min(max_len)
    };
    let pes_end = 6 + length;
    let flags = s[7];
    let header_data_length = s[8];
    let pts = if (flags & 0x80) != 0 && s.len() >= 14 && 14 <= pes_end {
        Some(decode_pts_90khz(&s[9..14]))
    } else {
        None
    };
    let data_start = (9 + header_data_length as usize).min(pes_end);
    let (sub_picture_stream_id, pay_start) = if data_start < pes_end {
        (s[data_start], data_start + 1)
    } else {
        (0, data_start)
    };
    Some(DvbSubPes {
        stream_id,
        length,
        header_data_length,
        pts,
        sub_picture_stream_id,
        payload: s[pay_start..pes_end].to_vec(),
    })
}

/// Decoded DVB display window dimensions from a `DDS` (`0x14`) segment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DvbDisplayDefinition {
    /// Display width (e.g. `1920` for HD).
    pub width: u16,
    /// Display height (e.g. `1080` for HD).
    pub height: u16,
    /// Horizontal window offset.
    pub window_x: u16,
    /// Vertical window offset.
    pub window_y: u16,
}

/// A rendered DVB subtitle region with its screen position and palette-indexed bitmap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DvbSubRegion {
    /// Page ID this region belongs to.
    pub page_id: u16,
    /// Region ID within the page.
    pub region_id: u8,
    /// Horizontal screen position (includes `DDS` window offset if present).
    pub x: u16,
    /// Vertical screen position (includes `DDS` window offset if present).
    pub y: u16,
    /// Decoded palette-indexed region bitmap.
    pub bitmap: IndexedBitmap,
}

#[derive(Debug, Clone, Default)]
struct RegionState {
    width: u16,
    height: u16,
    depth_bits: u8,
    clut_id: u8,
    x: u16,
    y: u16,
    objects: Vec<(u16, u16, u16)>, // (object_id, rel_x, rel_y)
}

#[derive(Debug, Clone)]
struct ObjectBitmap {
    pixels: Vec<u8>,
    width: u16,
    height: u16,
}

/// Decodes a DVB subtitle display set (starting with sync byte `0x0F`, optionally preceded
/// by the 2-byte `data_identifier = 0x20, subtitle_stream_id = 0x00` PES header) into
/// positioned [`DvbSubRegion`] bitmaps.
pub fn decode_dvbsub_segments(raw: &[u8]) -> (Option<DvbDisplayDefinition>, Vec<DvbSubRegion>) {
    let mut pos = if raw.len() >= 2 && raw[0] == 0x20 && raw[1] == 0x00 {
        2usize
    } else {
        0usize
    };

    let mut dds: Option<DvbDisplayDefinition> = None;
    let mut page_id: u16 = 0;
    let mut regions: BTreeMap<u8, RegionState> = BTreeMap::new();
    let mut cluts: BTreeMap<u8, Vec<RgbaColor>> = BTreeMap::new();
    let mut objects: BTreeMap<u16, ObjectBitmap> = BTreeMap::new();

    while pos + 6 <= raw.len() {
        if raw[pos] != 0x0F {
            break;
        }
        let seg_type = raw[pos + 1];
        let seg_page = u16::from_be_bytes([raw[pos + 2], raw[pos + 3]]);
        let seg_len = u16::from_be_bytes([raw[pos + 4], raw[pos + 5]]) as usize;
        pos += 6;
        if pos + seg_len > raw.len() {
            break;
        }
        let body = &raw[pos..pos + seg_len];
        pos += seg_len;
        page_id = seg_page;

        match seg_type {
            SEG_DDS if body.len() >= 5 => {
                let flags = body[0];
                let width = u16::from_be_bytes([body[1], body[2]]).saturating_add(1);
                let height = u16::from_be_bytes([body[3], body[4]]).saturating_add(1);
                let (wx, wy) = if (flags & 0x08) != 0 && body.len() >= 13 {
                    (
                        u16::from_be_bytes([body[5], body[6]]),
                        u16::from_be_bytes([body[9], body[10]]),
                    )
                } else {
                    (0, 0)
                };
                dds = Some(DvbDisplayDefinition {
                    width,
                    height,
                    window_x: wx,
                    window_y: wy,
                });
            }
            SEG_PCS if body.len() >= 2 => {
                let mut i = 2usize;
                while i + 6 <= body.len() {
                    let rid = body[i];
                    let rx = u16::from_be_bytes([body[i + 2], body[i + 3]]);
                    let ry = u16::from_be_bytes([body[i + 4], body[i + 5]]);
                    let r = regions.entry(rid).or_default();
                    r.x = rx;
                    r.y = ry;
                    i += 6;
                }
            }
            SEG_RCS if body.len() >= 10 => {
                let rid = body[0];
                let width = u16::from_be_bytes([body[2], body[3]]);
                let height = u16::from_be_bytes([body[4], body[5]]);
                let depth_code = (body[6] >> 2) & 0x07;
                let depth_bits = match depth_code {
                    1 => 2,
                    2 => 4,
                    3 => 8,
                    _ => 4,
                };
                let clut_id = body[7];
                let r = regions.entry(rid).or_default();
                r.width = width;
                r.height = height;
                r.depth_bits = depth_bits;
                r.clut_id = clut_id;
                r.objects.clear();

                let mut i = 10usize;
                while i + 6 <= body.len() {
                    let obj_id = u16::from_be_bytes([body[i], body[i + 1]]);
                    let obj_type = (body[i + 2] >> 6) & 0x03;
                    let rel_x = u16::from_be_bytes([body[i + 2] & 0x0F, body[i + 3]]);
                    let rel_y = u16::from_be_bytes([body[i + 4] & 0x0F, body[i + 5]]);
                    r.objects.push((obj_id, rel_x, rel_y));
                    i += if obj_type == 1 || obj_type == 2 { 8 } else { 6 };
                }
            }
            SEG_CDS if body.len() >= 2 => {
                let clut_id = body[0];
                let pal = cluts
                    .entry(clut_id)
                    .or_insert_with(|| vec![RgbaColor::TRANSPARENT; 256]);
                let mut i = 2usize;
                while i + 2 <= body.len() {
                    let entry_id = body[i] as usize;
                    let flags = body[i + 1];
                    i += 2;
                    let full_range = (flags & 0x01) != 0;
                    let (y, cr, cb, t) = if full_range {
                        if i + 4 > body.len() {
                            break;
                        }
                        let vals = (body[i], body[i + 1], body[i + 2], body[i + 3]);
                        i += 4;
                        vals
                    } else {
                        if i + 2 > body.len() {
                            break;
                        }
                        let y = body[i] & 0xFC;
                        let cr = ((body[i] & 0x03) << 6) | ((body[i + 1] >> 2) & 0x30);
                        let cb = (body[i + 1] & 0x3C) << 2;
                        let t = (body[i + 1] & 0x03) * 85;
                        i += 2;
                        (y, cr, cb, t)
                    };
                    if entry_id < pal.len() {
                        let a = 255u8.saturating_sub(t);
                        pal[entry_id] = ycbcr_bt709_to_rgba(y, cb, cr, a);
                    }
                }
            }
            SEG_ODS if body.len() >= 7 => {
                let obj_id = u16::from_be_bytes([body[0], body[1]]);
                let coding = (body[2] >> 2) & 0x03;
                if coding != 0 {
                    continue; // only pixel coding (0x00)
                }
                let top_len = u16::from_be_bytes([body[3], body[4]]) as usize;
                let bot_len = u16::from_be_bytes([body[5], body[6]]) as usize;
                let top_start = 7usize;
                let top_end = (top_start + top_len).min(body.len());
                let bot_end = (top_end + bot_len).min(body.len());
                let top = &body[top_start..top_end];
                let bot = &body[top_end..bot_end];

                // Infer target dimensions from the region referencing this object.
                let (w, h, bpp) = regions
                    .values()
                    .find(|r| r.objects.iter().any(|&(oid, _, _)| oid == obj_id))
                    .map(|r| (r.width, r.height, r.depth_bits))
                    .unwrap_or((1920, 1080, 4));
                let obj_pixels = (w as usize).saturating_mul(h as usize);
                if w > 0 && h > 0 && w <= 8_192 && h <= 8_192 && obj_pixels <= 33_554_432 {
                    let mut pixels = vec![0u8; obj_pixels];
                    decode_dvb_field(top, w, h, 0, bpp, &mut pixels);
                    if !bot.is_empty() {
                        decode_dvb_field(bot, w, h, 1, bpp, &mut pixels);
                    } else {
                        // Duplicate top field onto odd lines if bottom field omitted.
                        for y in (1..h as usize).step_by(2) {
                            let src = (y - 1) * w as usize;
                            let dst = y * w as usize;
                            pixels.copy_within(src..src + w as usize, dst);
                        }
                    }
                    objects.insert(obj_id, ObjectBitmap { pixels, width: w, height: h });
                }
            }
            SEG_END => break,
            _ => {}
        }
    }

    let (off_x, off_y) = dds.map(|d| (d.window_x, d.window_y)).unwrap_or((0, 0));
    let mut out = Vec::new();

    for (rid, r) in regions {
        let reg_pixels = (r.width as usize).saturating_mul(r.height as usize);
        if r.width == 0
            || r.height == 0
            || r.width > 8_192
            || r.height > 8_192
            || reg_pixels > 33_554_432
        {
            continue;
        }
        let palette = cluts
            .get(&r.clut_id)
            .cloned()
            .unwrap_or_else(|| vec![RgbaColor::TRANSPARENT, RgbaColor::WHITE, RgbaColor::BLACK]);
        let mut pixels = vec![0u8; reg_pixels];
        for (oid, rel_x, rel_y) in r.objects {
            if let Some(obj) = objects.get(&oid) {
                for sy in 0..obj.height as usize {
                    let dy = rel_y as usize + sy;
                    if dy >= r.height as usize {
                        break;
                    }
                    for sx in 0..obj.width as usize {
                        let dx = rel_x as usize + sx;
                        if dx >= r.width as usize {
                            break;
                        }
                        pixels[dy * r.width as usize + dx] =
                            obj.pixels[sy * obj.width as usize + sx];
                    }
                }
            }
        }
        out.push(DvbSubRegion {
            page_id,
            region_id: rid,
            x: off_x.saturating_add(r.x),
            y: off_y.saturating_add(r.y),
            bitmap: IndexedBitmap {
                width: r.width,
                height: r.height,
                palette,
                pixels,
            },
        });
    }

    (dds, out)
}

fn decode_dvb_field(
    data: &[u8],
    width: u16,
    height: u16,
    start_row: usize,
    bpp: u8,
    pixels: &mut [u8],
) {
    let w = width as usize;
    let h = height as usize;
    let mut pos = 0usize;
    let mut y = start_row;

    while pos < data.len() && y < h {
        let data_type = data[pos];
        pos += 1;
        match data_type {
            0x10 => {
                // 2-bpp pixel code string
                let mut x = 0usize;
                let mut br = BitReader::new(data, pos);
                while x < w {
                    let Some(bits) = br.read(2) else { break };
                    if bits != 0 {
                        pixels[y * w + x] = bits;
                        x += 1;
                    } else if br.read(1) == Some(1) {
                        let len = br.read(3).unwrap_or(0) as usize + 3;
                        let col = br.read(2).unwrap_or(0);
                        fill_run(pixels, y, w, &mut x, len, col);
                    } else if br.read(1) == Some(1) {
                        fill_run(pixels, y, w, &mut x, 1, 0);
                    } else {
                        match br.read(2) {
                            Some(0) => break, // end of 2-bpp string
                            Some(1) => fill_run(pixels, y, w, &mut x, 2, 0),
                            Some(2) => {
                                let len = br.read(4).unwrap_or(0) as usize + 12;
                                let col = br.read(2).unwrap_or(0);
                                fill_run(pixels, y, w, &mut x, len, col);
                            }
                            Some(3) => {
                                let len = br.read(8).unwrap_or(0) as usize + 29;
                                let col = br.read(2).unwrap_or(0);
                                fill_run(pixels, y, w, &mut x, len, col);
                            }
                            None => break,
                            _ => {}
                        }
                    }
                }
                pos = br.byte_pos_aligned();
            }
            0x11 => {
                // 4-bpp pixel code string
                let mut x = 0usize;
                let mut br = BitReader::new(data, pos);
                while x < w {
                    let Some(nib) = br.read(4) else { break };
                    if nib != 0 {
                        pixels[y * w + x] = nib;
                        x += 1;
                    } else if br.read(1) == Some(0) {
                        let run = br.read(3).unwrap_or(0);
                        if run == 0 {
                            break; // end of 4-bpp string
                        }
                        fill_run(pixels, y, w, &mut x, run as usize + 2, 0);
                    } else if br.read(1) == Some(0) {
                        let len = br.read(2).unwrap_or(0) as usize + 4;
                        let col = br.read(4).unwrap_or(0);
                        fill_run(pixels, y, w, &mut x, len, col);
                    } else {
                        match br.read(2) {
                            Some(0) => fill_run(pixels, y, w, &mut x, 1, 0),
                            Some(1) => fill_run(pixels, y, w, &mut x, 2, 0),
                            Some(2) => {
                                let len = br.read(4).unwrap_or(0) as usize + 9;
                                let col = br.read(4).unwrap_or(0);
                                fill_run(pixels, y, w, &mut x, len, col);
                            }
                            Some(3) => {
                                let len = br.read(8).unwrap_or(0) as usize + 25;
                                let col = br.read(4).unwrap_or(0);
                                fill_run(pixels, y, w, &mut x, len, col);
                            }
                            None => break,
                            _ => {}
                        }
                    }
                }
                pos = br.byte_pos_aligned();
            }
            0x12 => {
                // 8-bpp pixel code string
                let mut x = 0usize;
                while pos < data.len() && x < w {
                    let b = data[pos];
                    pos += 1;
                    if b != 0 {
                        pixels[y * w + x] = b;
                        x += 1;
                    } else {
                        let Some(&next) = data.get(pos) else { break };
                        pos += 1;
                        let sw = (next >> 7) & 1;
                        let len = (next & 0x7F) as usize;
                        if sw == 0 {
                            if len == 0 {
                                break; // end of 8-bpp string
                            }
                            fill_run(pixels, y, w, &mut x, len, 0);
                        } else {
                            let Some(&col) = data.get(pos) else { break };
                            pos += 1;
                            fill_run(pixels, y, w, &mut x, len, col);
                        }
                    }
                }
            }
            0xF0 => {
                // End of object line
                y += 2;
            }
            0x20..=0x22 => {
                // Skip optional map tables gracefully
                let skip = if data_type == 0x20 { 2 } else if bpp == 8 { 16 } else { 4 };
                pos = (pos + skip).min(data.len());
            }
            _ => {}
        }
    }
}

#[inline]
fn fill_run(pixels: &mut [u8], y: usize, w: usize, x: &mut usize, count: usize, color: u8) {
    let end = (*x + count).min(w);
    for px in *x..end {
        pixels[y * w + px] = color;
    }
    *x = end;
}

struct BitReader<'a> {
    data: &'a [u8],
    byte_pos: usize,
    bit_pos: u8, // 0..8
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8], byte_pos: usize) -> Self {
        Self {
            data,
            byte_pos,
            bit_pos: 0,
        }
    }

    fn read(&mut self, mut bits: u8) -> Option<u8> {
        let mut val = 0u8;
        while bits > 0 {
            let b = *self.data.get(self.byte_pos)?;
            let avail = 8 - self.bit_pos;
            let take = bits.min(avail);
            let shift = avail - take;
            let mask = ((1u16 << take) - 1) as u8;
            val = (val << take) | ((b >> shift) & mask);
            self.bit_pos += take;
            if self.bit_pos == 8 {
                self.bit_pos = 0;
                self.byte_pos += 1;
            }
            bits -= take;
        }
        Some(val)
    }

    fn byte_pos_aligned(&self) -> usize {
        if self.bit_pos == 0 {
            self.byte_pos
        } else {
            self.byte_pos + 1
        }
    }
}

fn decode_pts_90khz(b: &[u8]) -> Timestamp {
    let pts = (((b[0] as u64 >> 1) & 0x07) << 30)
        | ((b[1] as u64) << 22)
        | (((b[2] as u64 >> 1) & 0x7F) << 15)
        | ((b[3] as u64) << 7)
        | ((b[4] as u64 >> 1) & 0x7F);
    Timestamp::from_micros(((pts as i128 * 1_000_000) / 90_000) as i64)
}
