//! Pure-Rust **MPEG-2 Program Stream / DVD VOB** (`.vob` / `.mpg` / `.mpeg`) subtitle demuxer
//! (`#![forbid(unsafe_code)]`, zero external dependencies).
//!
//! Features (matching `VobSubParserTest.cs` & `VobSubMergedPackTest.cs`):
//! - Robust `00 00 01 BA` / `00 00 01 BD` start-code scanner that skips video packs (`0xE0`),
//!   audio packs (`0xC0`, AC-3 `0x80..0x8F`), and arbitrary unaligned junk / false start codes.
//! - Extracts DVD Private Stream 1 (`0xBD`) Subpicture streams (`0x20..=0x3F`, tracks `0..=31`).
//! - Decodes 33-bit 90 kHz PTS timestamps with wraparound awareness and optional program-zero rebasing.
//! - Reassembles multi-pack DVD SPU bitmaps (`spu_size` header) into [`VobMergedPack`]s.
//! - `fix_pack_times` preserving explicit durations while repairing zero/missing durations
//!   (leaving at least 1 DVD tick = 12 ms on tight gaps, or 3 s on trailing cues).

use super::SubtitleTrackInfo;
use crate::error::{Result, SubError};
use crate::time::Timestamp;
use std::collections::BTreeMap;

/// One raw Private Stream 1 (`0xBD`) DVD subpicture PES pack extracted from an MPEG-PS/VOB stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VobSubPack {
    /// DVD subpicture stream ID (`0x20..=0x3F`, where `0x20` = track 0).
    pub stream_id: u8,
    /// Optional 90 kHz PTS timestamp carried in this PES pack header.
    pub pts: Option<Timestamp>,
    /// Raw subpicture payload bytes (excluding the leading `stream_id` byte).
    pub payload: Vec<u8>,
}

/// One reassembled DVD Subpicture Unit (SPU) across one or more [`VobSubPack`]s.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VobMergedPack {
    /// DVD subpicture stream ID (`0x20..=0x3F`).
    pub stream_id: u8,
    /// Presentation start timestamp.
    pub start: Timestamp,
    /// Presentation end timestamp (`end == start` if SPU lacked an explicit `STP_DSP` stop delay).
    pub end: Timestamp,
    /// Complete reassembled SPU bytes (starting with 2-byte `spu_size` & 2-byte `ctrl_offset`).
    pub spu_data: Vec<u8>,
    /// Optional declared canvas width (e.g. `720`).
    pub screen_width: Option<u16>,
    /// Optional declared canvas height (e.g. `480` NTSC or `576` PAL).
    pub screen_height: Option<u16>,
}

impl VobMergedPack {
    /// Returns the effective DVD screen size, defaulting to NTSC `(720, 480)` unless both
    /// width and height are explicitly set (exact parity with `VobSubMergedPackTest.cs`).
    pub const fn screen_size(&self) -> (u16, u16) {
        match (self.screen_width, self.screen_height) {
            (Some(w), Some(h)) if w > 0 && h > 0 => (w, h),
            _ => (720, 480),
        }
    }
}

/// Returns `true` if `bytes` begins with (or contains near the start) a valid MPEG-1/2
/// Program Stream Pack Header (`00 00 01 BA`).
pub fn is_mpeg_ps(bytes: &[u8]) -> bool {
    let scan_limit = bytes.len().min(65_536);
    let mut i = 0usize;
    while i + 12 <= scan_limit {
        if bytes[i] == 0x00 && bytes[i + 1] == 0x00 && bytes[i + 2] == 0x01 && bytes[i + 3] == 0xBA
        {
            let b4 = bytes[i + 4];
            let valid_mpeg2 = (b4 & 0xC0) == 0x40 && i + 14 <= bytes.len();
            let valid_mpeg1 = (b4 & 0xF0) == 0x20;
            if valid_mpeg2 || valid_mpeg1 {
                return true;
            }
        }
        i += 1;
    }
    false
}

/// Lists all DVD Subpicture tracks (`0x20..=0x3F`) present inside an MPEG-PS / VOB stream.
pub fn list_tracks(bytes: &[u8]) -> Result<Vec<SubtitleTrackInfo>> {
    if !is_mpeg_ps(bytes) {
        return Err(SubError::ParseError {
            format: "mpeg-ps".into(),
            line: None,
            message: "not a valid MPEG-PS / DVD VOB stream".into(),
        });
    }
    let packs = extract_raw_packs(bytes);
    let mut stream_ids: Vec<u8> = Vec::new();
    for p in &packs {
        if !stream_ids.contains(&p.stream_id) {
            stream_ids.push(p.stream_id);
        }
    }
    stream_ids.sort_unstable();

    Ok(stream_ids
        .into_iter()
        .map(|sid| SubtitleTrackInfo {
            track_number: sid as u64,
            codec_id: "S_VOBSUB".into(),
            language: None,
            name: Some(format!("DVD Subpicture 0x{sid:02X}")),
            is_text: false,
        })
        .collect())
}

/// Extracts all raw Private Stream 1 (`0xBD`) DVD Subpicture (`0x20..=0x3F`) PES packs,
/// resyncing cleanly across video/audio packs and arbitrary unaligned junk bytes.
pub fn extract_raw_packs(bytes: &[u8]) -> Vec<VobSubPack> {
    let mut out = Vec::new();
    let len = bytes.len();
    let mut i = 0usize;
    let mut pts_wrap = PtsWrapTracker::default();

    while i + 4 <= len {
        // Fast scan to next `00 00 01` start code prefix
        if bytes[i] != 0x00 || bytes[i + 1] != 0x00 || bytes[i + 2] != 0x01 {
            i += 1;
            continue;
        }
        let code = bytes[i + 3];
        match code {
            0xBA => {
                // Pack Header: validate MPEG-2 (`01xxxxxx`) or MPEG-1 (`0010xxxx`) marker bits
                if i + 14 <= len && (bytes[i + 4] & 0xC0) == 0x40 {
                    let stuffing = (bytes[i + 13] & 0x07) as usize;
                    i += 14 + stuffing;
                } else if i + 12 <= len && (bytes[i + 4] & 0xF0) == 0x20 {
                    i += 12;
                } else {
                    // False/corrupt start code in junk — advance 1 byte and keep resyncing!
                    i += 1;
                }
            }
            0xBB => {
                // System Header
                if i + 6 <= len {
                    let hdr_len = u16::from_be_bytes([bytes[i + 4], bytes[i + 5]]) as usize;
                    if i + 6 + hdr_len <= len {
                        i += 6 + hdr_len;
                        continue;
                    }
                }
                i += 1;
            }
            0xBD => {
                // Private Stream 1 (DVD Subpicture 0x20..=0x3F, AC-3 0x80..0x87, LPCM 0xA0..0xA7)
                if i + 9 > len {
                    break;
                }
                let pes_len = u16::from_be_bytes([bytes[i + 4], bytes[i + 5]]) as usize;
                let pes_end = (i + 6 + pes_len).min(len);
                // Validate MPEG-2 PES header marker bits (`10xxxxxx` in byte 6)
                if (bytes[i + 6] & 0xC0) != 0x80 {
                    i += 1;
                    continue;
                }
                let flags = bytes[i + 7];
                let hdr_data_len = bytes[i + 8] as usize;
                let pay_start = i + 9 + hdr_data_len;
                if pay_start >= pes_end {
                    i = pes_end.max(i + 4);
                    continue;
                }
                let pts = if (flags & 0x80) != 0 && i + 14 <= pay_start {
                    Some(pts_wrap.decode(&bytes[i + 9..i + 14]))
                } else {
                    None
                };
                let sub_stream_id = bytes[pay_start];
                if (0x20..=0x3F).contains(&sub_stream_id) {
                    out.push(VobSubPack {
                        stream_id: sub_stream_id,
                        pts,
                        payload: bytes[pay_start + 1..pes_end].to_vec(),
                    });
                }
                i = pes_end;
            }
            0xBE..=0xEF => {
                // Padding / Private 2 / Audio / Video PES — skip cleanly when packet length fits
                if i + 6 <= len {
                    let pes_len = u16::from_be_bytes([bytes[i + 4], bytes[i + 5]]) as usize;
                    if pes_len > 0 && i + 6 + pes_len <= len {
                        i += 6 + pes_len;
                        continue;
                    }
                }
                i += 4;
            }
            _ => {
                i += 1;
            }
        }
    }

    out
}

/// Extracts and reassembles complete DVD Subpicture Units ([`VobMergedPack`]) for each
/// subpicture stream ID (`0x20..=0x3F`) found in `bytes`.
pub fn extract_merged_packs(bytes: &[u8]) -> BTreeMap<u8, Vec<VobMergedPack>> {
    let raw = extract_raw_packs(bytes);
    let mut by_stream: BTreeMap<u8, Vec<VobMergedPack>> = BTreeMap::new();
    let mut pending: BTreeMap<u8, (Timestamp, usize, Vec<u8>)> = BTreeMap::new();

    for pack in raw {
        if pack.payload.is_empty() {
            continue;
        }
        let sid = pack.stream_id;
        let entry = pending.get_mut(&sid);

        let start_new = match entry {
            None => true,
            Some((_, expected_len, buf)) => {
                // If a new PTS arrives while buffer is empty or already complete, start fresh
                buf.is_empty() || buf.len() >= *expected_len
            }
        };

        if start_new {
            if pack.payload.len() < 4 {
                continue;
            }
            let spu_size = u16::from_be_bytes([pack.payload[0], pack.payload[1]]) as usize;
            if spu_size < 4 {
                continue;
            }
            let start_pts = pack.pts.unwrap_or(Timestamp::ZERO);
            let mut buf = Vec::with_capacity(spu_size);
            buf.extend_from_slice(&pack.payload);
            if buf.len() >= spu_size {
                buf.truncate(spu_size);
                let end_pts = parse_spu_stop_time(start_pts, &buf);
                by_stream.entry(sid).or_default().push(VobMergedPack {
                    stream_id: sid,
                    start: start_pts,
                    end: end_pts,
                    spu_data: buf,
                    screen_width: None,
                    screen_height: None,
                });
            } else {
                pending.insert(sid, (start_pts, spu_size, buf));
            }
        } else if let Some((start_pts, expected_len, buf)) = pending.get_mut(&sid) {
            buf.extend_from_slice(&pack.payload);
            if buf.len() >= *expected_len {
                let mut completed = std::mem::take(buf);
                completed.truncate(*expected_len);
                let st = *start_pts;
                let end_pts = parse_spu_stop_time(st, &completed);
                by_stream.entry(sid).or_default().push(VobMergedPack {
                    stream_id: sid,
                    start: st,
                    end: end_pts,
                    spu_data: completed,
                    screen_width: None,
                    screen_height: None,
                });
                pending.remove(&sid);
            }
        }
    }

    by_stream
}

/// Repairs zero/missing end times on reassembled VobSub packs (exact parity with
/// `VobSubMergedPackTest.cs`):
/// - When `only_missing` is `true`, packs with `end > start` keep their explicit duration.
/// - Missing end times snap to the next pack's start (guaranteeing at least 1 DVD tick = `12 ms`
///   for tight gaps, capped at `3000 ms` on the last cue or wide gaps).
pub fn fix_pack_times(packs: &mut [VobMergedPack], only_missing: bool) {
    const ONE_DVD_TICK_MS: i64 = 12;
    const DEFAULT_DURATION_MS: i64 = 3_000;

    let len = packs.len();
    for i in 0..len {
        let missing = packs[i].end <= packs[i].start;
        if only_missing && !missing {
            continue;
        }
        let start = packs[i].start;
        let next_start = packs.get(i + 1).map(|p| p.start);
        let default_end = start + Timestamp::from_millis(DEFAULT_DURATION_MS);
        let min_end = start + Timestamp::from_millis(ONE_DVD_TICK_MS);

        packs[i].end = match next_start {
            Some(ns) if ns < default_end => {
                let candidate = ns - Timestamp::from_millis(1);
                candidate.max(min_end)
            }
            _ => default_end,
        };
    }
}

/// Scans DVD SPU Display Control Sequence Table (DCSQT) for a `STP_DSP` (`0x02`) stop command
/// and computes `start + delay` (1 DVD tick = `1024 / 90_000 s`). Returns `start` if absent.
fn parse_spu_stop_time(start: Timestamp, spu: &[u8]) -> Timestamp {
    if spu.len() < 8 {
        return start;
    }
    let mut seq_off = u16::from_be_bytes([spu[2], spu[3]]) as usize;
    let mut visited = 0usize;

    while seq_off + 4 <= spu.len() && visited < 32 {
        visited += 1;
        let delay_ticks = u16::from_be_bytes([spu[seq_off], spu[seq_off + 1]]) as i64;
        let next_off = u16::from_be_bytes([spu[seq_off + 2], spu[seq_off + 3]]) as usize;
        let mut cmd_i = seq_off + 4;
        while cmd_i < spu.len() {
            match spu[cmd_i] {
                0x00 | 0x01 => cmd_i += 1, // FSTA_DSP / STA_DSP
                0x02 => {
                    // STP_DSP: stop display after `delay_ticks * 1024 / 90_000` seconds
                    let delay_us = (delay_ticks * 1024 * 1_000_000) / 90_000;
                    return start + Timestamp::from_micros(delay_us);
                }
                0x03 | 0x04 => cmd_i += 3, // SET_COLOR / SET_CONTR (2 arg bytes)
                0x05 => cmd_i += 7,        // SET_DAREA (6 arg bytes)
                0x06 => cmd_i += 5,        // SET_DSPXA (4 arg bytes)
                0xFF => break,             // CMD_END
                _ => break,
            }
        }
        if next_off <= seq_off || next_off >= spu.len() {
            break;
        }
        seq_off = next_off;
    }
    start
}

/// 33-bit 90 kHz PTS decoder with wraparound unfolding (~26.5 hours per cycle).
#[derive(Debug, Default)]
struct PtsWrapTracker {
    last_raw: Option<u64>,
    wrap_count: u64,
}

impl PtsWrapTracker {
    fn decode(&mut self, b: &[u8]) -> Timestamp {
        const WRAP_MOD: u64 = 1u64 << 33;
        const HALF_WRAP: u64 = 1u64 << 32;

        let raw = (((b[0] as u64 >> 1) & 0x07) << 30)
            | ((b[1] as u64) << 22)
            | (((b[2] as u64 >> 1) & 0x7F) << 15)
            | ((b[3] as u64) << 7)
            | ((b[4] as u64 >> 1) & 0x7F);

        if let Some(prev) = self.last_raw
            && prev > raw
            && (prev - raw) > HALF_WRAP
        {
            self.wrap_count += 1;
        }
        self.last_raw = Some(raw);

        let unfolded = (self.wrap_count as i128) * (WRAP_MOD as i128) + (raw as i128);
        Timestamp::from_micros(((unfolded * 1_000_000) / 90_000) as i64)
    }
}
