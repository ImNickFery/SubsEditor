//! Blu-ray PGS / Presentation Graphic Stream (`.sup`) binary codec.
//!
//! Full **load and save** support with:
//! - Exact 13-byte `"PG"` segment headers (90 kHz PTS/DTS timestamps)
//! - `PDS` (`0x14`) Palette Definition Segment (BT.709 `Y, Cr, Cb, A` ↔ `RgbaColor`)
//! - `ODS` (`0x15`) Object Definition Segment (multi-fragment reassembly + PGS RLE codec)
//! - `PCS` (`0x16`) Presentation Composition Segment (position `(x, y)`, video resolution, frame rate)
//! - `WDS` (`0x17`) Window Definition Segment
//! - `END` (`0x80`) End of Display Set

use crate::bitmap::{IndexedBitmap, RgbaColor, rgba_to_ycbcr_bt709, ycbcr_bt709_to_rgba};
use subcore::error::{Result, SubError};
use subcore::time::Timestamp;

const SEG_PDS: u8 = 0x14;
const SEG_ODS: u8 = 0x15;
const SEG_PCS: u8 = 0x16;
const SEG_WDS: u8 = 0x17;
const SEG_END: u8 = 0x80;

const TICKS_PER_SEC: i128 = 90_000;
const MAX_ODS_FIRST_DATA: usize = 65_500;
/// Maximum allowed PGS bitmap dimension (covers up to 8K UHD; blocks 65535×65535 = 4.3 GB DoS bombs).
const MAX_PGS_DIM: u16 = 8_192;
/// Maximum allowed PGS bitmap pixel count (32 MiB — covers 8K UHD `7680×4320`).
const MAX_PGS_PIXELS: usize = 33_554_432;

/// A single decoded or encodable Blu-ray PGS bitmap subtitle cue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SupCue {
    /// Display start timestamp.
    pub start: Timestamp,
    /// Display end timestamp.
    pub end: Timestamp,
    /// Horizontal screen offset in pixels.
    pub x: u16,
    /// Vertical screen offset in pixels.
    pub y: u16,
    /// Full canvas width (e.g. `1920`).
    pub video_width: u16,
    /// Full canvas height (e.g. `1080`).
    pub video_height: u16,
    /// Whether this cue is marked as forced.
    pub is_forced: bool,
    /// Palette-indexed bitmap payload.
    pub bitmap: IndexedBitmap,
}

/// Parses a Blu-ray PGS `.sup` binary stream into [`SupCue`] items.
pub fn parse_pgs(bytes: &[u8]) -> Result<Vec<SupCue>> {
    let mut cues: Vec<SupCue> = Vec::new();
    let mut pos = 0usize;

    // Active Display Set state
    let mut ds_pts = Timestamp::ZERO;
    let mut ds_vw = 1920u16;
    let mut ds_vh = 1080u16;
    let mut ds_x = 0u16;
    let mut ds_y = 0u16;
    let mut ds_forced = false;
    let mut ds_has_obj = false;
    let mut palette = vec![RgbaColor::TRANSPARENT; 256];
    let mut ods_w = 0u16;
    let mut ods_h = 0u16;
    let mut ods_data: Vec<u8> = Vec::new();
    let mut open_cue: Option<SupCue> = None;

    while pos + 13 <= bytes.len() {
        if &bytes[pos..pos + 2] != b"PG" {
            return Err(SubError::ParseError {
                format: "pgs".into(),
                line: None,
                message: format!("expected 'PG' magic at byte {pos}"),
            });
        }
        let pts_ticks = u32::from_be_bytes([
            bytes[pos + 2],
            bytes[pos + 3],
            bytes[pos + 4],
            bytes[pos + 5],
        ]) as i128;
        let seg_type = bytes[pos + 10];
        let seg_size = u16::from_be_bytes([bytes[pos + 11], bytes[pos + 12]]) as usize;
        pos += 13;
        if pos + seg_size > bytes.len() {
            break;
        }
        let payload = &bytes[pos..pos + seg_size];
        pos += seg_size;

        match seg_type {
            SEG_PCS => {
                if payload.len() >= 11 {
                    ds_pts = pts_ticks_to_timestamp(pts_ticks);
                    ds_vw = u16::from_be_bytes([payload[0], payload[1]]);
                    ds_vh = u16::from_be_bytes([payload[2], payload[3]]);
                    let obj_count = payload[10];
                    ds_has_obj = obj_count > 0 && payload.len() >= 19;
                    if ds_has_obj {
                        ds_forced = (payload[14] & 0x40) != 0;
                        ds_x = u16::from_be_bytes([payload[15], payload[16]]);
                        ds_y = u16::from_be_bytes([payload[17], payload[18]]);
                    }
                }
            }
            SEG_PDS => {
                if payload.len() >= 2 {
                    let entries = &payload[2..];
                    for chunk in entries.as_chunks::<5>().0 {
                        let id = chunk[0] as usize;
                        let y = chunk[1];
                        let cr = chunk[2];
                        let cb = chunk[3];
                        let a = chunk[4];
                        palette[id] = ycbcr_bt709_to_rgba(y, cb, cr, a);
                    }
                }
            }
            SEG_ODS => {
                if payload.len() >= 4 {
                    let seq_flag = payload[3];
                    let is_first = (seq_flag & 0x80) != 0;
                    if is_first {
                        if payload.len() >= 11 {
                            ods_w = u16::from_be_bytes([payload[7], payload[8]]);
                            ods_h = u16::from_be_bytes([payload[9], payload[10]]);
                            ods_data.clear();
                            ods_data.extend_from_slice(&payload[11..]);
                        }
                    } else {
                        ods_data.extend_from_slice(&payload[4..]);
                    }
                }
            }
            SEG_END => {
                // Close any open cue at this display set's PTS.
                if let Some(mut prev) = open_cue.take() {
                    prev.end = ds_pts.max(prev.start + Timestamp::from_millis(1));
                    cues.push(prev);
                }
                let ods_pixels = (ods_w as usize).saturating_mul(ods_h as usize);
                if ds_has_obj
                    && ods_w > 0
                    && ods_h > 0
                    && ods_w <= MAX_PGS_DIM
                    && ods_h <= MAX_PGS_DIM
                    && ods_pixels <= MAX_PGS_PIXELS
                    && !ods_data.is_empty()
                {
                    let pixels = decode_pgs_rle(&ods_data, ods_w, ods_h);
                    open_cue = Some(SupCue {
                        start: ds_pts,
                        end: ds_pts + Timestamp::from_millis(2000),
                        x: ds_x,
                        y: ds_y,
                        video_width: ds_vw,
                        video_height: ds_vh,
                        is_forced: ds_forced,
                        bitmap: IndexedBitmap {
                            width: ods_w,
                            height: ods_h,
                            palette: palette.clone(),
                            pixels,
                        },
                    });
                    ods_data.clear();
                }
                ds_has_obj = false;
            }
            _ => {}
        }
    }

    if let Some(prev) = open_cue.take() {
        cues.push(prev);
    }
    Ok(cues)
}

/// Encodes [`SupCue`] items into a spec-compliant Blu-ray PGS `.sup` binary stream.
pub fn encode_pgs(cues: &[SupCue], video_width: u16, video_height: u16) -> Vec<u8> {
    let mut out = Vec::new();
    for (comp_num, cue) in cues.iter().enumerate() {
        let pts_in = timestamp_to_pts_ticks(cue.start);
        let pts_out = timestamp_to_pts_ticks(cue.end);
        let cn = comp_num as u16;

        // 1. PCS (Epoch Start, 1 object)
        let mut pcs = Vec::with_capacity(19);
        pcs.extend_from_slice(&video_width.to_be_bytes());
        pcs.extend_from_slice(&video_height.to_be_bytes());
        pcs.push(0x10); // frame rate 23.976
        pcs.extend_from_slice(&cn.to_be_bytes());
        pcs.push(0x80); // Epoch Start
        pcs.push(0x00); // palette update flag
        pcs.push(0x00); // palette id
        pcs.push(0x01); // 1 composition object
        pcs.extend_from_slice(&0u16.to_be_bytes()); // object id
        pcs.push(0x00); // window id
        pcs.push(if cue.is_forced { 0x40 } else { 0x00 }); // flags
        pcs.extend_from_slice(&cue.x.to_be_bytes());
        pcs.extend_from_slice(&cue.y.to_be_bytes());
        write_pg_seg(&mut out, pts_in, 0, SEG_PCS, &pcs);

        // 2. WDS (1 window matching object box)
        let mut wds = Vec::with_capacity(10);
        wds.push(0x01);
        wds.push(0x00);
        wds.extend_from_slice(&cue.x.to_be_bytes());
        wds.extend_from_slice(&cue.y.to_be_bytes());
        wds.extend_from_slice(&cue.bitmap.width.to_be_bytes());
        wds.extend_from_slice(&cue.bitmap.height.to_be_bytes());
        write_pg_seg(&mut out, pts_in, 0, SEG_WDS, &wds);

        // 3. PDS (Palette Definition)
        let mut pds = Vec::with_capacity(2 + cue.bitmap.palette.len() * 5);
        pds.push(0x00); // palette id
        pds.push(0x00); // version
        for (idx, &c) in cue.bitmap.palette.iter().take(256).enumerate() {
            let (y, cr, cb, a) = rgba_to_ycbcr_bt709(c);
            pds.extend_from_slice(&[idx as u8, y, cr, cb, a]);
        }
        write_pg_seg(&mut out, pts_in, 0, SEG_PDS, &pds);

        // 4. ODS (RLE bitmap, fragmented if > MAX_ODS_FIRST_DATA)
        let rle = encode_pgs_rle(&cue.bitmap.pixels, cue.bitmap.width, cue.bitmap.height);
        let obj_data_len = (4 + rle.len()) as u32;
        if rle.len() <= MAX_ODS_FIRST_DATA {
            let mut ods = Vec::with_capacity(11 + rle.len());
            ods.extend_from_slice(&0u16.to_be_bytes()); // object id
            ods.push(0x00); // version
            ods.push(0xC0); // first AND last in sequence
            ods.extend_from_slice(&obj_data_len.to_be_bytes()[1..4]);
            ods.extend_from_slice(&cue.bitmap.width.to_be_bytes());
            ods.extend_from_slice(&cue.bitmap.height.to_be_bytes());
            ods.extend_from_slice(&rle);
            write_pg_seg(&mut out, pts_in, 0, SEG_ODS, &ods);
        } else {
            let mut offset = 0usize;
            while offset < rle.len() {
                let first = offset == 0;
                let max_chunk = if first { MAX_ODS_FIRST_DATA } else { 65_510 };
                let end = (offset + max_chunk).min(rle.len());
                let last = end == rle.len();
                let flag = match (first, last) {
                    (true, true) => 0xC0,
                    (true, false) => 0x80,
                    (false, true) => 0x40,
                    (false, false) => 0x00,
                };
                let mut ods = Vec::new();
                ods.extend_from_slice(&0u16.to_be_bytes());
                ods.push(0x00);
                ods.push(flag);
                if first {
                    ods.extend_from_slice(&obj_data_len.to_be_bytes()[1..4]);
                    ods.extend_from_slice(&cue.bitmap.width.to_be_bytes());
                    ods.extend_from_slice(&cue.bitmap.height.to_be_bytes());
                }
                ods.extend_from_slice(&rle[offset..end]);
                write_pg_seg(&mut out, pts_in, 0, SEG_ODS, &ods);
                offset = end;
            }
        }

        // 5. END of display cue
        write_pg_seg(&mut out, pts_in, 0, SEG_END, &[]);

        // 6. Clear-screen PCS + END at `end` timestamp
        let mut clear = Vec::with_capacity(11);
        clear.extend_from_slice(&video_width.to_be_bytes());
        clear.extend_from_slice(&video_height.to_be_bytes());
        clear.push(0x10);
        clear.extend_from_slice(&(cn.wrapping_add(1)).to_be_bytes());
        clear.push(0x00); // Normal
        clear.push(0x00);
        clear.push(0x00);
        clear.push(0x00); // 0 objects = clear screen
        write_pg_seg(&mut out, pts_out, 0, SEG_PCS, &clear);
        write_pg_seg(&mut out, pts_out, 0, SEG_END, &[]);
    }
    out
}

fn write_pg_seg(dst: &mut Vec<u8>, pts: u32, dts: u32, seg_type: u8, payload: &[u8]) {
    dst.extend_from_slice(b"PG");
    dst.extend_from_slice(&pts.to_be_bytes());
    dst.extend_from_slice(&dts.to_be_bytes());
    dst.push(seg_type);
    dst.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    dst.extend_from_slice(payload);
}

#[inline]
fn pts_ticks_to_timestamp(ticks: i128) -> Timestamp {
    Timestamp::from_micros(((ticks * 1_000_000) / TICKS_PER_SEC) as i64)
}

#[inline]
fn timestamp_to_pts_ticks(ts: Timestamp) -> u32 {
    (((ts.as_micros().max(0) as i128) * TICKS_PER_SEC) / 1_000_000) as u32
}

/// Decodes Blu-ray PGS run-length encoded pixel data into row-major indices.
///
/// Returns an empty vector if dimensions are zero or exceed the 32 MiB (8K UHD) safety cap.
pub fn decode_pgs_rle(data: &[u8], width: u16, height: u16) -> Vec<u8> {
    let total = (width as usize).saturating_mul(height as usize);
    if width == 0 || height == 0 || width > MAX_PGS_DIM || height > MAX_PGS_DIM || total > MAX_PGS_PIXELS {
        return Vec::new();
    }
    let mut pixels = Vec::with_capacity(total);
    let mut i = 0usize;

    while i < data.len() && pixels.len() < total {
        let b = data[i];
        i += 1;
        if b != 0 {
            pixels.push(b);
            continue;
        }
        if i >= data.len() {
            break;
        }
        let f = data[i];
        i += 1;
        if f == 0 {
            // End of line: pad remaining columns with color 0.
            let col = pixels.len() % width as usize;
            if col != 0 {
                let pad = (width as usize - col).min(total - pixels.len());
                pixels.resize(pixels.len() + pad, 0);
            }
            continue;
        }
        let len_flag = (f & 0x40) != 0;
        let color_flag = (f & 0x80) != 0;
        let mut count = (f & 0x3F) as usize;
        if len_flag {
            if i >= data.len() {
                break;
            }
            count = (count << 8) | data[i] as usize;
            i += 1;
        }
        let color = if color_flag {
            if i >= data.len() {
                break;
            }
            let c = data[i];
            i += 1;
            c
        } else {
            0
        };
        let n = count.min(total - pixels.len());
        pixels.resize(pixels.len() + n, color);
    }

    pixels.resize(total, 0);
    pixels
}

/// Encodes row-major palette indices using Blu-ray PGS run-length encoding.
pub fn encode_pgs_rle(pixels: &[u8], width: u16, height: u16) -> Vec<u8> {
    let mut out = Vec::with_capacity(pixels.len() / 2 + 16);
    let w = width as usize;
    let h = height as usize;

    for y in 0..h {
        let row = &pixels[y * w..(y + 1) * w];
        let mut x = 0usize;
        while x < w {
            let color = row[x];
            let mut run = 1usize;
            while x + run < w && row[x + run] == color && run < 16_383 {
                run += 1;
            }
            if color == 0 {
                if run <= 63 {
                    out.push(0x00);
                    out.push(run as u8);
                } else {
                    out.push(0x00);
                    out.push(0x40 | ((run >> 8) as u8));
                    out.push((run & 0xFF) as u8);
                }
            } else if run == 1 {
                out.push(color);
            } else if run == 2 {
                out.push(color);
                out.push(color);
            } else if run <= 63 {
                out.push(0x00);
                out.push(0x80 | run as u8);
                out.push(color);
            } else {
                out.push(0x00);
                out.push(0xC0 | ((run >> 8) as u8));
                out.push((run & 0xFF) as u8);
                out.push(color);
            }
            x += run;
        }
        // End of line marker
        out.push(0x00);
        out.push(0x00);
    }

    out
}

/// Decoded Blu-ray PGS stream together with declared and grid-detected frame rates.
#[derive(Debug, Clone)]
pub struct PgsStreamInfo {
    /// Decoded bitmap cues.
    pub cues: Vec<SupCue>,
    /// Raw PCS `frame_rate` byte declared in the stream (e.g. `0x10` = 23.976, `0x30` = 25).
    pub declared_fps_code: u8,
    /// Grid-detected frame rate in frames per second (`0.0` if ambiguous or random).
    pub detected_fps: f64,
}

/// Parses a Blu-ray PGS `.sup` binary stream and additionally detects its true frame rate
/// from the 90 kHz PTS grid (correcting mislabeled PCS `frame_rate` bytes).
pub fn parse_pgs_with_info(bytes: &[u8]) -> Result<PgsStreamInfo> {
    let cues = parse_pgs(bytes)?;
    let mut declared_fps_code = 0u8;
    let mut pts_ticks = Vec::new();
    let mut pos = 0usize;

    while pos + 13 <= bytes.len() {
        if &bytes[pos..pos + 2] != b"PG" {
            break;
        }
        let pts = u32::from_be_bytes([
            bytes[pos + 2],
            bytes[pos + 3],
            bytes[pos + 4],
            bytes[pos + 5],
        ]) as i64;
        let seg_type = bytes[pos + 10];
        let seg_size = u16::from_be_bytes([bytes[pos + 11], bytes[pos + 12]]) as usize;
        pos += 13;
        if pos + seg_size > bytes.len() {
            break;
        }
        let payload = &bytes[pos..pos + seg_size];
        pos += seg_size;
        if seg_type == SEG_PCS && payload.len() >= 11 {
            if declared_fps_code == 0 {
                declared_fps_code = payload[4];
            }
            if payload[10] > 0 {
                pts_ticks.push(pts);
            }
        }
    }

    let detected_fps = detect_pgs_frame_rate(&pts_ticks, declared_fps_code);
    Ok(PgsStreamInfo {
        cues,
        declared_fps_code,
        detected_fps,
    })
}

/// Converts a Blu-ray PGS PCS `frame_rate` byte to frames per second (`0.0` if unknown).
pub fn pgs_fps_code_to_f64(code: u8) -> f64 {
    match code {
        0x10 => 24_000.0 / 1001.0,
        0x20 => 24.0,
        0x30 => 25.0,
        0x40 => 30_000.0 / 1001.0,
        0x60 => 50.0,
        0x70 => 60_000.0 / 1001.0,
        _ => 0.0,
    }
}

/// Detects the true frame rate of a Blu-ray PGS `.sup` stream from its 90 kHz cue start
/// PTS timestamps, matching Subtitle Edit's `BluRaySupFrameRateDetector`.
///
/// - When fewer than 5 timestamps are available, keeps the declared PCS `frame_rate` byte.
/// - Origin-invariant: works even when disc rips start at a non-zero PTS offset.
/// - Tolerates millisecond-rounded PTS values (`±90` ticks).
/// - Returns `0.0` when timestamps are random or fit multiple incompatible frame-rate
///   families simultaneously (e.g. exact whole-second intervals).
/// - Prefers the declared rate within a matching family, or the lowest matching rate
///   (e.g. `25.0` over `50.0`) when the declared byte is unknown or wrong.
pub fn detect_pgs_frame_rate(pts_ticks: &[i64], declared_fps_code: u8) -> f64 {
    let declared = pgs_fps_code_to_f64(declared_fps_code);
    if pts_ticks.len() < 5 {
        return declared;
    }

    // (fps, family_id) — rates in the same harmonic family share `family_id`.
    const CANDIDATES: &[(f64, u8)] = &[
        (24_000.0 / 1001.0, 1), // 23.976
        (24.0, 2),              // 24
        (25.0, 3),              // 25
        (30_000.0 / 1001.0, 4), // 29.97
        (50.0, 3),              // 50 (harmonic of 25)
        (60_000.0 / 1001.0, 4), // 59.94 (harmonic of 29.97)
    ];

    let origin = pts_ticks[0];
    let deltas: Vec<f64> = pts_ticks[1..].iter().map(|&p| (p - origin) as f64).collect();
    if deltas.is_empty() {
        return declared;
    }

    let mut matching: Vec<(f64, u8)> = Vec::new();
    for &(fps, family) in CANDIDATES {
        let period = 90_000.0 / fps;
        let mut ok_count = 0usize;
        let mut sum_err = 0.0f64;
        for &d in &deltas {
            let nearest = (d / period).round() * period;
            let err = (d - nearest).abs();
            sum_err += err;
            if err <= 95.0 {
                ok_count += 1;
            }
        }
        let fit_ratio = (ok_count as f64) / (deltas.len() as f64);
        let mean_err = sum_err / (deltas.len() as f64);
        if fit_ratio >= 0.95 && mean_err <= 50.0 {
            matching.push((fps, family));
        }
    }

    if matching.is_empty() {
        return 0.0;
    }

    // Check if more than one incompatible family fits (ambiguous, e.g., whole-second times).
    let first_family = matching[0].1;
    if matching.iter().any(|&(_, fam)| fam != first_family) {
        return 0.0;
    }

    // If declared rate belongs to the fitting set, trust it; otherwise prefer lowest rate.
    if declared > 0.0
        && let Some(&(fps, _)) = matching.iter().find(|&&(f, _)| (f - declared).abs() < 0.01)
    {
        return fps;
    }
    matching[0].0
}
