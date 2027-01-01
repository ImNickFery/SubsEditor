//! Pure-Rust MPEG-2 Transport Stream (`.ts` / `.m2ts`) PAT/PMT/PES subtitle demuxer.
//!
//! Detects both 188-byte broadcast TS and 192-byte Blu-ray M2TS (`0x47` sync byte stride),
//! discovers subtitle elementary streams from `PAT` → `PMT` descriptors (`DVB Subtitle 0x59`,
//! `DVB Teletext 0x56`, `HDMV PGS 0x90`), reassembles PES packets, and decodes 33-bit 90 kHz PTS.

use super::SubtitleTrackInfo;
use crate::error::{Result, SubError};
use crate::model::Subtitle;
use crate::teletext::{TeletextPesPacket, decode_teletext_pes_stream};
use crate::time::Timestamp;
use std::collections::BTreeMap;

/// Reassembled subtitle PES packet extracted from an MPEG-TS/M2TS stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TsSubtitlePacket {
    /// Elementary stream PID.
    pub pid: u16,
    /// Decoded 90 kHz PTS timestamp (if present in PES header).
    pub pts: Option<Timestamp>,
    /// Raw PES payload (e.g. DVB subtitle, Teletext, or HDMV PGS segments).
    pub payload: Vec<u8>,
}

/// Returns `(packet_size, sync_offset)` if `bytes` looks like a TS (188) or M2TS (192) stream.
pub fn detect_ts_stride(bytes: &[u8]) -> Option<(usize, usize)> {
    for (stride, sync_off) in [(188usize, 0usize), (192usize, 4usize)] {
        if bytes.len() >= stride * 3 {
            let ok = (0..3).all(|k| bytes.get(k * stride + sync_off) == Some(&0x47));
            if ok {
                return Some((stride, sync_off));
            }
        }
    }
    None
}

/// Returns `true` if `bytes` is an MPEG-2 TS or BDAV M2TS stream.
pub fn is_ts(bytes: &[u8]) -> bool {
    detect_ts_stride(bytes).is_some()
}

/// Lists subtitle tracks discovered via `PAT` → `PMT` descriptors in a TS/M2TS stream.
pub fn list_tracks(bytes: &[u8]) -> Result<Vec<SubtitleTrackInfo>> {
    let Some((stride, sync_off)) = detect_ts_stride(bytes) else {
        return Err(SubError::ParseError {
            format: "ts".into(),
            line: None,
            message: "not a valid MPEG-2 TS or M2TS stream".into(),
        });
    };

    let mut pmt_pids: Vec<u16> = Vec::new();
    let mut tracks: Vec<SubtitleTrackInfo> = Vec::new();

    for pkt in iter_packets(bytes, stride, sync_off) {
        let pid = (((pkt[1] & 0x1F) as u16) << 8) | pkt[2] as u16;
        let payload = packet_payload(pkt);
        let pusi = (pkt[1] & 0x40) != 0;
        if payload.is_empty() || !pusi {
            continue;
        }
        // PSI pointer field
        let ptr = payload[0] as usize;
        if 1 + ptr >= payload.len() {
            continue;
        }
        let sec = &payload[1 + ptr..];
        if pid == 0x0000 && sec.first() == Some(&0x00) {
            // PAT
            parse_pat(sec, &mut pmt_pids);
        } else if pmt_pids.contains(&pid) && sec.first() == Some(&0x02) {
            // PMT
            parse_pmt(sec, &mut tracks);
        }
    }

    Ok(tracks)
}

/// Extracts reassembled PES packets belonging to `target_pid` from a TS/M2TS stream.
pub fn extract_pes_packets(bytes: &[u8], target_pid: u16) -> Result<Vec<TsSubtitlePacket>> {
    let Some((stride, sync_off)) = detect_ts_stride(bytes) else {
        return Err(SubError::ParseError {
            format: "ts".into(),
            line: None,
            message: "not a valid MPEG-2 TS or M2TS stream".into(),
        });
    };

    let mut out = Vec::new();
    let mut cur_pes: Vec<u8> = Vec::new();
    let mut last_raw_pts: Option<u64> = None;
    let mut wrap_count: u64 = 0;

    let mut flush = |buf: &mut Vec<u8>, dst: &mut Vec<TsSubtitlePacket>| {
        if buf.len() >= 9 && buf[0] == 0x00 && buf[1] == 0x00 && buf[2] == 0x01 {
            let pes_len = u16::from_be_bytes([buf[4], buf[5]]) as usize;
            let pay_end = if pes_len > 0 {
                (6 + pes_len).min(buf.len())
            } else {
                buf.len()
            };
            let hdr_data_len = buf[8] as usize;
            let pts = if (buf[7] & 0x80) != 0 && buf.len() >= 14 {
                Some(decode_pts_90khz_unfolded(
                    &buf[9..14],
                    &mut last_raw_pts,
                    &mut wrap_count,
                ))
            } else {
                None
            };
            let pay_start = (9 + hdr_data_len).min(pay_end);
            dst.push(TsSubtitlePacket {
                pid: target_pid,
                pts,
                payload: buf[pay_start..pay_end].to_vec(),
            });
        }
        buf.clear();
    };

    for pkt in iter_packets(bytes, stride, sync_off) {
        let pid = (((pkt[1] & 0x1F) as u16) << 8) | pkt[2] as u16;
        if pid != target_pid {
            continue;
        }
        let pusi = (pkt[1] & 0x40) != 0;
        let payload = packet_payload(pkt);
        if pusi && !cur_pes.is_empty() {
            flush(&mut cur_pes, &mut out);
        }
        cur_pes.extend_from_slice(payload);
    }
    flush(&mut cur_pes, &mut out);

    Ok(out)
}

/// Extracts and decodes all DVB Teletext (ETS 300 706 / EN 300 472) subtitle pages from
/// an MPEG-TS/M2TS stream. If `target_pid` is `None`, auto-selects the first `S_TELETEXT` track.
pub fn extract_teletext_pages(
    bytes: &[u8],
    target_pid: Option<u16>,
) -> Result<BTreeMap<u16, Subtitle>> {
    let pid = match target_pid {
        Some(p) => p,
        None => {
            let tracks = list_tracks(bytes)?;
            tracks
                .iter()
                .find(|t| t.codec_id == "S_TELETEXT")
                .map(|t| t.track_number as u16)
                .ok_or_else(|| {
                    SubError::UnsupportedFormat("no DVB Teletext track found in TS stream".into())
                })?
        }
    };
    let pes = extract_pes_packets(bytes, pid)?;
    let ttx_packets: Vec<TeletextPesPacket> = pes
        .into_iter()
        .filter_map(|p| {
            let pts = p.pts?;
            Some(TeletextPesPacket {
                pts,
                payload: p.payload,
            })
        })
        .collect();
    Ok(decode_teletext_pes_stream(&ttx_packets))
}

/// Extracts a single DVB Teletext subtitle page from an MPEG-TS/M2TS stream.
/// When `page` is `None`, prefers page `888` if present, otherwise the page with the most cues.
pub fn extract_teletext_subtitle(
    bytes: &[u8],
    target_pid: Option<u16>,
    page: Option<u16>,
) -> Result<Subtitle> {
    let mut pages = extract_teletext_pages(bytes, target_pid)?;
    if pages.is_empty() {
        return Err(SubError::ParseError {
            format: "teletext".into(),
            line: None,
            message: "no decoded DVB Teletext subtitle pages found".into(),
        });
    }
    let chosen_page = match page {
        Some(p) => p,
        None if pages.contains_key(&888) => 888,
        None => pages
            .iter()
            .max_by_key(|(_, sub)| sub.cues.len())
            .map(|(&p, _)| p)
            .unwrap_or(888),
    };
    let mut sub = pages.remove(&chosen_page).ok_or_else(|| {
        SubError::InvalidArgument(format!("Teletext page {chosen_page} not found in stream"))
    })?;
    sub.metadata
        .insert("TeletextPage".into(), chosen_page.to_string());
    Ok(sub)
}

fn iter_packets(bytes: &[u8], stride: usize, sync_off: usize) -> impl Iterator<Item = &[u8]> {
    bytes
        .chunks_exact(stride)
        .filter_map(move |chunk| {
            if chunk[sync_off] == 0x47 {
                Some(&chunk[sync_off..sync_off + 188])
            } else {
                None
            }
        })
}

fn packet_payload(pkt: &[u8]) -> &[u8] {
    let afc = (pkt[3] >> 4) & 0x03;
    match afc {
        0b01 => &pkt[4..],
        0b11 => {
            let adapt_len = pkt[4] as usize;
            let start = (5 + adapt_len).min(pkt.len());
            &pkt[start..]
        }
        _ => &[],
    }
}

fn parse_pat(sec: &[u8], pmt_pids: &mut Vec<u16>) {
    if sec.len() < 12 {
        return;
    }
    let sec_len = (((sec[1] & 0x0F) as usize) << 8) | sec[2] as usize;
    let end = (3 + sec_len).saturating_sub(4).min(sec.len());
    let mut i = 8usize;
    while i + 4 <= end {
        let prog_num = u16::from_be_bytes([sec[i], sec[i + 1]]);
        let pid = (((sec[i + 2] & 0x1F) as u16) << 8) | sec[i + 3] as u16;
        if prog_num != 0 && !pmt_pids.contains(&pid) {
            pmt_pids.push(pid);
        }
        i += 4;
    }
}

fn parse_pmt(sec: &[u8], tracks: &mut Vec<SubtitleTrackInfo>) {
    if sec.len() < 16 {
        return;
    }
    let sec_len = (((sec[1] & 0x0F) as usize) << 8) | sec[2] as usize;
    let end = (3 + sec_len).saturating_sub(4).min(sec.len());
    let prog_info_len = (((sec[10] & 0x0F) as usize) << 8) | sec[11] as usize;
    let mut i = 12 + prog_info_len;

    while i + 5 <= end {
        let stream_type = sec[i];
        let elem_pid = (((sec[i + 1] & 0x1F) as u16) << 8) | sec[i + 2] as u16;
        let es_info_len = (((sec[i + 3] & 0x0F) as usize) << 8) | sec[i + 4] as usize;
        let desc_end = (i + 5 + es_info_len).min(end);
        let descs = &sec[i + 5..desc_end];

        let mut codec_id: Option<&'static str> = None;
        let mut lang: Option<String> = None;
        let mut is_text = false;

        if stream_type == 0x90 {
            codec_id = Some("S_HDMV/PGS");
        } else {
            let mut d = 0usize;
            while d + 2 <= descs.len() {
                let tag = descs[d];
                let dlen = descs[d + 1] as usize;
                let dend = (d + 2 + dlen).min(descs.len());
                let dbody = &descs[d + 2..dend];
                match tag {
                    0x59 if dbody.len() >= 3 => {
                        // DVB Subtitling descriptor
                        codec_id = Some("S_DVBSUB");
                        lang = Some(String::from_utf8_lossy(&dbody[0..3]).to_string());
                    }
                    0x56 if dbody.len() >= 3 => {
                        // DVB Teletext descriptor
                        codec_id = Some("S_TELETEXT");
                        lang = Some(String::from_utf8_lossy(&dbody[0..3]).to_string());
                        is_text = true;
                    }
                    0x0A if dbody.len() >= 3 && lang.is_none() => {
                        lang = Some(String::from_utf8_lossy(&dbody[0..3]).to_string());
                    }
                    _ => {}
                }
                d = dend;
            }
        }

        if let Some(cid) = codec_id
            && !tracks.iter().any(|t| t.track_number == elem_pid as u64)
        {
            tracks.push(SubtitleTrackInfo {
                track_number: elem_pid as u64,
                codec_id: cid.into(),
                language: lang,
                name: None,
                is_text,
            });
        }
        i = desc_end;
    }
}

fn decode_pts_90khz_unfolded(
    b: &[u8],
    last_raw: &mut Option<u64>,
    wrap_count: &mut u64,
) -> Timestamp {
    const WRAP_MOD: u64 = 1u64 << 33;
    const HALF_WRAP: u64 = 1u64 << 32;

    let raw = (((b[0] as u64 >> 1) & 0x07) << 30)
        | ((b[1] as u64) << 22)
        | (((b[2] as u64 >> 1) & 0x7F) << 15)
        | ((b[3] as u64) << 7)
        | ((b[4] as u64 >> 1) & 0x7F);

    if let Some(prev) = *last_raw
        && prev > raw
        && (prev - raw) > HALF_WRAP
    {
        *wrap_count += 1;
    }
    *last_raw = Some(raw);

    let unfolded = (*wrap_count as i128) * (WRAP_MOD as i128) + (raw as i128);
    Timestamp::from_micros(((unfolded * 1_000_000) / 90_000) as i64)
}
