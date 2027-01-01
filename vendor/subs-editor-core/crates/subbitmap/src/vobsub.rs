//! DVD VobSub (`.idx` + `.sub`) parser and SPU 2-bpp interlaced RLE decoder.
//!
//! Matches Subtitle Edit's `ColorUtilsTest.IdxPalette_EightDigitHex_KeepsChannelOrder`
//! (`rrggbb` AND `aarrggbb` hex palette entries!).

use crate::bitmap::{IndexedBitmap, RgbaColor};
use subcore::error::{Result, SubError};
use subcore::time::Timestamp;

/// Parsed `.idx` index entry pointing to a byte offset in the companion `.sub` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VobSubEntry {
    /// Cue start timestamp.
    pub timestamp: Timestamp,
    /// Byte offset in the `.sub` MPEG-2 Program Stream.
    pub filepos: usize,
}

/// Parsed DVD VobSub `.idx` metadata file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VobSubIndex {
    /// Video width in pixels (default `720`).
    pub width: u16,
    /// Video height in pixels (default `480`).
    pub height: u16,
    /// 16-color DVD palette (channel order strictly `ARGB`).
    pub palette: Vec<RgbaColor>,
    /// Index entries (`timestamp`, `filepos`).
    pub entries: Vec<VobSubEntry>,
}

/// A decoded DVD VobSub subtitle bitmap cue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VobSubCue {
    /// Display start timestamp.
    pub start: Timestamp,
    /// Display end timestamp.
    pub end: Timestamp,
    /// Left screen coordinate.
    pub x: u16,
    /// Top screen coordinate.
    pub y: u16,
    /// Whether this SPU is forced (`FSTA_DSP`).
    pub is_forced: bool,
    /// Decoded 4-color indexed bitmap.
    pub bitmap: IndexedBitmap,
}

impl VobSubIndex {
    /// Parses a VobSub `.idx` text file.
    pub fn parse(text: &str) -> Self {
        let mut idx = Self {
            width: 720,
            height: 480,
            palette: Vec::new(),
            entries: Vec::new(),
        };

        for line in text.lines() {
            let t = line.trim();
            if t.is_empty() || t.starts_with('#') {
                continue;
            }
            if let Some(sz) = t.strip_prefix("size:") {
                if let Some((w, h)) = sz.trim().split_once('x')
                    && let (Ok(wv), Ok(hv)) = (w.trim().parse::<u16>(), h.trim().parse::<u16>())
                {
                    idx.width = wv;
                    idx.height = hv;
                }
            } else if let Some(pal) = t.strip_prefix("palette:") {
                idx.palette.clear();
                for tok in pal.split(',') {
                    if let Some(c) = parse_idx_hex_color(tok.trim()) {
                        idx.palette.push(c);
                    }
                }
            } else if let Some(rest) = t.strip_prefix("timestamp:")
                && let Some((ts_part, fp_part)) = rest.split_once(", filepos:")
                && let Ok(ts) = parse_idx_timestamp(ts_part.trim())
                && let Ok(fp) = usize::from_str_radix(fp_part.trim().trim_start_matches("0x"), 16)
            {
                idx.entries.push(VobSubEntry {
                    timestamp: ts,
                    filepos: fp,
                });
            }
        }
        idx
    }
}

/// Parses 6-digit (`rrggbb`) or 8-digit (`aarrggbb`) `.idx` palette hex colors.
pub fn parse_idx_hex_color(hex: &str) -> Option<RgbaColor> {
    let h = hex.trim().trim_start_matches('#');
    if !h.is_ascii() {
        return None;
    }
    match h.len() {
        6 => {
            let r = u8::from_str_radix(&h[0..2], 16).ok()?;
            let g = u8::from_str_radix(&h[2..4], 16).ok()?;
            let b = u8::from_str_radix(&h[4..6], 16).ok()?;
            Some(RgbaColor { r, g, b, a: 255 })
        }
        8 => {
            let a = u8::from_str_radix(&h[0..2], 16).ok()?;
            let r = u8::from_str_radix(&h[2..4], 16).ok()?;
            let g = u8::from_str_radix(&h[4..6], 16).ok()?;
            let b = u8::from_str_radix(&h[6..8], 16).ok()?;
            Some(RgbaColor { r, g, b, a })
        }
        _ => None,
    }
}

fn parse_idx_timestamp(s: &str) -> Result<Timestamp> {
    // `.idx` uses `HH:MM:SS:mmm`
    Timestamp::parse_any(s)
}

/// Extracts and decodes all DVD SPU subtitle cues referenced by `index` from `sub_bytes`.
pub fn extract_vobsub_cues(index: &VobSubIndex, sub_bytes: &[u8]) -> Result<Vec<VobSubCue>> {
    let mut cues = Vec::with_capacity(index.entries.len());
    for (ei, entry) in index.entries.iter().enumerate() {
        let next_pos = index
            .entries
            .get(ei + 1)
            .map(|e| e.filepos)
            .unwrap_or(sub_bytes.len())
            .min(sub_bytes.len());
        if entry.filepos >= next_pos {
            continue;
        }
        let slice = &sub_bytes[entry.filepos..next_pos];
        let spu = extract_spu_from_ps(slice).unwrap_or_else(|| slice.to_vec());
        if let Ok(cue) = decode_vobsub_spu(&spu, &index.palette, entry.timestamp) {
            cues.push(cue);
        }
    }
    Ok(cues)
}

/// Demuxes and decodes DVD Subpicture cues directly from a raw MPEG-PS / `.vob` byte stream
/// (without requiring a companion `.idx` file), using `subcore::containers::mpeg_ps`.
/// If `stream_id` is `None`, selects the lowest available subpicture stream (`0x20..=0x3F`).
pub fn decode_vob_stream(
    vob_bytes: &[u8],
    stream_id: Option<u8>,
    palette: &[RgbaColor],
) -> Result<Vec<VobSubCue>> {
    let mut by_stream = subcore::containers::mpeg_ps::extract_merged_packs(vob_bytes);
    if by_stream.is_empty() {
        return Ok(Vec::new());
    }
    let sid = match stream_id {
        Some(s) => s,
        None => *by_stream.keys().next().unwrap_or(&0x20),
    };
    let mut packs = by_stream.remove(&sid).unwrap_or_default();
    subcore::containers::mpeg_ps::fix_pack_times(&mut packs, true);

    let mut cues = Vec::with_capacity(packs.len());
    for pack in packs {
        if let Ok(mut cue) = decode_vobsub_spu(&pack.spu_data, palette, pack.start) {
            if pack.end > pack.start {
                cue.end = pack.end;
            }
            cues.push(cue);
        }
    }
    Ok(cues)
}

/// Extracts raw DVD SPU payload from MPEG-2 Program Stream `private_stream_1` (`00 00 01 BD`) packets.
fn extract_spu_from_ps(slice: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut i = 0usize;
    let mut found_any = false;
    while i + 9 <= slice.len() {
        if slice[i] == 0x00 && slice[i + 1] == 0x00 && slice[i + 2] == 0x01 && slice[i + 3] == 0xBD {
            let pkt_len = u16::from_be_bytes([slice[i + 4], slice[i + 5]]) as usize;
            let pes_hdr_data_len = slice.get(i + 8).copied()? as usize;
            let payload_start = i + 9 + pes_hdr_data_len + 1; // +1 for substream ID (0x20..=0x3F)
            let pkt_end = (i + 6 + pkt_len).min(slice.len());
            if payload_start < pkt_end {
                found_any = true;
                out.extend_from_slice(&slice[payload_start..pkt_end]);
            }
            i = pkt_end;
            continue;
        }
        i += 1;
    }
    if found_any { Some(out) } else { None }
}

/// Decodes a raw DVD Sub-Picture Unit (SPU) into a [`VobSubCue`].
pub fn decode_vobsub_spu(
    spu: &[u8],
    global_palette: &[RgbaColor],
    start: Timestamp,
) -> Result<VobSubCue> {
    if spu.len() < 4 {
        return Err(SubError::ParseError {
            format: "vobsub".into(),
            line: None,
            message: "SPU too short".into(),
        });
    }
    let spu_size = u16::from_be_bytes([spu[0], spu[1]]) as usize;
    let ctrl_off = u16::from_be_bytes([spu[2], spu[3]]) as usize;
    if ctrl_off >= spu.len() || spu_size > spu.len() {
        return Err(SubError::ParseError {
            format: "vobsub".into(),
            line: None,
            message: "invalid SPU control table offset".into(),
        });
    }

    let mut color_idx = [0usize, 1, 2, 3];
    let mut alpha_4bit = [0u8, 15, 15, 15];
    let mut x1 = 0u16;
    let mut y1 = 0u16;
    let mut x2 = 0u16;
    let mut y2 = 0u16;
    let mut even_off = 4usize;
    let mut odd_off = 4usize;
    let mut is_forced = false;
    let mut dur_ms = 2_000i64;

    let mut p = ctrl_off;
    while p + 4 <= spu.len() {
        let cur_ctrl = p;
        let stm = u16::from_be_bytes([spu[p], spu[p + 1]]) as i64;
        let next_ctrl = u16::from_be_bytes([spu[p + 2], spu[p + 3]]) as usize;
        p += 4;
        while p < spu.len() {
            let cmd = spu[p];
            p += 1;
            match cmd {
                0x00 => is_forced = true, // FSTA_DSP
                0x01 => {}                // STA_DSP
                0x02 => {
                    // STP_DSP: STM is in 90kHz / 1024 units (~11.377 ms)
                    dur_ms = ((stm * 1024 * 1000) / 90_000).max(100);
                }
                0x03 if p + 2 <= spu.len() => {
                    // SET_COLOR (e2, e1, p, b)
                    let b0 = spu[p];
                    let b1 = spu[p + 1];
                    color_idx[3] = (b0 >> 4) as usize;
                    color_idx[2] = (b0 & 0x0F) as usize;
                    color_idx[1] = (b1 >> 4) as usize;
                    color_idx[0] = (b1 & 0x0F) as usize;
                    p += 2;
                }
                0x04 if p + 2 <= spu.len() => {
                    // SET_CONTR (e2, e1, p, b)
                    let b0 = spu[p];
                    let b1 = spu[p + 1];
                    alpha_4bit[3] = b0 >> 4;
                    alpha_4bit[2] = b0 & 0x0F;
                    alpha_4bit[1] = b1 >> 4;
                    alpha_4bit[0] = b1 & 0x0F;
                    p += 2;
                }
                0x05 if p + 6 <= spu.len() => {
                    // SET_DAREA (x1, x2, y1, y2 packed 12-bit)
                    x1 = ((spu[p] as u16) << 4) | ((spu[p + 1] >> 4) as u16);
                    x2 = (((spu[p + 1] & 0x0F) as u16) << 8) | spu[p + 2] as u16;
                    y1 = ((spu[p + 3] as u16) << 4) | ((spu[p + 4] >> 4) as u16);
                    y2 = (((spu[p + 4] & 0x0F) as u16) << 8) | spu[p + 5] as u16;
                    p += 6;
                }
                0x06 if p + 4 <= spu.len() => {
                    // SET_DSPXA (top/even field ptr, bottom/odd field ptr)
                    even_off = u16::from_be_bytes([spu[p], spu[p + 1]]) as usize;
                    odd_off = u16::from_be_bytes([spu[p + 2], spu[p + 3]]) as usize;
                    p += 4;
                }
                0xFF => break, // END
                _ => break,
            }
        }
        if next_ctrl <= cur_ctrl || next_ctrl >= spu.len() {
            break;
        }
        p = next_ctrl;
    }

    let width = x2.saturating_sub(x1) + 1;
    let height = y2.saturating_sub(y1) + 1;
    let mut palette = Vec::with_capacity(4);
    for i in 0..4 {
        let mut c = global_palette
            .get(color_idx[i])
            .copied()
            .unwrap_or(RgbaColor::WHITE);
        c.a = alpha_4bit[i] * 17;
        palette.push(c);
    }

    let mut pixels = vec![0u8; width as usize * height as usize];
    decode_dvd_field(spu, even_off, width, height, 0, &mut pixels);
    decode_dvd_field(spu, odd_off, width, height, 1, &mut pixels);

    Ok(VobSubCue {
        start,
        end: start + Timestamp::from_millis(dur_ms),
        x: x1,
        y: y1,
        is_forced,
        bitmap: IndexedBitmap {
            width,
            height,
            palette,
            pixels,
        },
    })
}

fn decode_dvd_field(
    data: &[u8],
    start_off: usize,
    width: u16,
    height: u16,
    start_row: usize,
    pixels: &mut [u8],
) {
    let w = width as usize;
    let h = height as usize;
    let mut reader = NibbleReader {
        data,
        byte_pos: start_off,
        high: true,
    };
    let mut y = start_row;

    while y < h {
        let mut x = 0usize;
        while x < w {
            let Some(first) = reader.next_nibble() else {
                return;
            };
            let code = if first >= 4 {
                first as u16
            } else if let Some(n2) = reader.next_nibble() {
                let v = ((first as u16) << 4) | n2 as u16;
                if v >= 16 {
                    v
                } else if let Some(n3) = reader.next_nibble() {
                    let v = (v << 4) | n3 as u16;
                    if v >= 64 {
                        v
                    } else if let Some(n4) = reader.next_nibble() {
                        (v << 4) | n4 as u16
                    } else {
                        return;
                    }
                } else {
                    return;
                }
            } else {
                return;
            };

            let color = (code & 0x03) as u8;
            let count = (code >> 2) as usize;
            let run = if count == 0 {
                w - x
            } else {
                count.min(w - x)
            };
            for dx in 0..run {
                pixels[y * w + x + dx] = color;
            }
            x += run;
        }
        // Byte-align at end of scanline.
        reader.align();
        y += 2;
    }
}

/// Formats a [`VobSubIndex`] back to a valid DVD `.idx` metadata file.
pub fn encode_vobsub_idx(idx: &VobSubIndex) -> String {
    let mut out = format!(
        "# VobSub index file, v7 (do not modify this line!)\n\
         size: {}x{}\n\
         palette: ",
        idx.width, idx.height
    );
    let pal: Vec<String> = idx
        .palette
        .iter()
        .take(16)
        .map(|c| format!("{:02x}{:02x}{:02x}", c.r, c.g, c.b))
        .collect();
    out.push_str(&pal.join(", "));
    out.push('\n');
    for e in &idx.entries {
        let (_, h, m, s, ms) = e.timestamp.to_hms_ms();
        out.push_str(&format!(
            "timestamp: {h:02}:{m:02}:{s:02}:{ms:03}, filepos: {:09x}\n",
            e.filepos
        ));
    }
    out
}

/// Encodes a 2-bpp (4-color) [`IndexedBitmap`] into a standalone DVD SPU packet
/// compatible with [`decode_vobsub_spu`].
pub fn encode_vobsub_spu(bmp: &IndexedBitmap) -> Vec<u8> {
    let w = bmp.width;
    let h = bmp.height;
    let mut rle = Vec::new();

    // Top field (even rows), then bottom field (odd rows).
    let top_off = 4usize;
    encode_dvd_field(bmp, 0, &mut rle);
    let bot_off = 4 + rle.len();
    encode_dvd_field(bmp, 1, &mut rle);

    let ctrl_off = 4 + rle.len();
    // Minimal SPU control sequence: SET_COLOR (0x03), SET_ALPHA (0x04), SET_DAREA (0x05),
    // SET_DSPXA (0x06), STA_DSP (0x01), END (0xFF).
    let x2 = w.saturating_sub(1);
    let y2 = h.saturating_sub(1);
    let mut ctrl = vec![
        0x00, 0x00, // date = 0
        ((ctrl_off as u16) >> 8) as u8,
        ctrl_off as u8, // next = self (end of chain)
        0x03, 0x32, 0x10, // SET_COLOR: indices 3,2,1,0
        0x04, 0xFF, 0xF0, // SET_ALPHA: 3,2,1 opaque, 0 transparent
        0x05,
        0x00,
        ((x2 >> 8) & 0x0F) as u8,
        (x2 & 0xFF) as u8,
        0x00,
        ((y2 >> 8) & 0x0F) as u8,
        (y2 & 0xFF) as u8,
        0x06,
        (top_off >> 8) as u8, top_off as u8,
        (bot_off >> 8) as u8, bot_off as u8,
        0x01, // STA_DSP
        0xFF, // END
    ];

    let total_len = ctrl_off + ctrl.len();
    let mut out = Vec::with_capacity(total_len);
    out.extend_from_slice(&(total_len as u16).to_be_bytes());
    out.extend_from_slice(&(ctrl_off as u16).to_be_bytes());
    out.extend_from_slice(&rle);
    out.append(&mut ctrl);
    out
}

fn encode_dvd_field(bmp: &IndexedBitmap, start_row: usize, dst: &mut Vec<u8>) {
    let w = bmp.width as usize;
    let h = bmp.height as usize;
    let mut y = start_row;
    while y < h {
        let mut x = 0usize;
        let mut nw = NibbleWriter::default();
        while x < w {
            let color = bmp.pixels[y * w + x] & 0x03;
            let mut run = 1usize;
            while x + run < w && run < 255 && (bmp.pixels[y * w + x + run] & 0x03) == color {
                run += 1;
            }
            let code = ((run as u16) << 2) | color as u16;
            if run <= 3 {
                nw.push(code as u8);
            } else if run <= 15 {
                nw.push((code >> 4) as u8);
                nw.push((code & 0x0F) as u8);
            } else if run <= 63 {
                nw.push((code >> 8) as u8);
                nw.push(((code >> 4) & 0x0F) as u8);
                nw.push((code & 0x0F) as u8);
            } else {
                nw.push((code >> 12) as u8);
                nw.push(((code >> 8) & 0x0F) as u8);
                nw.push(((code >> 4) & 0x0F) as u8);
                nw.push((code & 0x0F) as u8);
            }
            x += run;
        }
        nw.flush_to(dst);
        y += 2;
    }
}

#[derive(Default)]
struct NibbleWriter {
    high: Option<u8>,
    buf: Vec<u8>,
}

impl NibbleWriter {
    fn push(&mut self, nib: u8) {
        let n = nib & 0x0F;
        if let Some(h) = self.high.take() {
            self.buf.push((h << 4) | n);
        } else {
            self.high = Some(n);
        }
    }

    fn flush_to(mut self, dst: &mut Vec<u8>) {
        if let Some(h) = self.high.take() {
            self.buf.push(h << 4);
        }
        dst.extend_from_slice(&self.buf);
    }
}

struct NibbleReader<'a> {
    data: &'a [u8],
    byte_pos: usize,
    high: bool,
}

impl<'a> NibbleReader<'a> {
    fn next_nibble(&mut self) -> Option<u8> {
        let b = *self.data.get(self.byte_pos)?;
        if self.high {
            self.high = false;
            Some(b >> 4)
        } else {
            self.high = true;
            self.byte_pos += 1;
            Some(b & 0x0F)
        }
    }

    fn align(&mut self) {
        if !self.high {
            self.high = true;
            self.byte_pos += 1;
        }
    }
}
