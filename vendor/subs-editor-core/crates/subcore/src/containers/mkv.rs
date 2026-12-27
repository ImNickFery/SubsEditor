//! Pure-Rust Matroska (`.mkv` / `.mka` / `.webm`) EBML subtitle demuxer.
//!
//! Extracts embedded text subtitle tracks:
//! - `S_TEXT/UTF8` (SubRip)
//! - `S_TEXT/ASS` / `S_TEXT/SSA` (parses `CodecPrivate` styles + `Dialogue` payload!)
//! - `S_TEXT/WEBVTT`
//!
//! Zero external dependencies, zero FFmpeg, zero `unsafe`.

use super::SubtitleTrackInfo;
use crate::error::{Result, SubError};
use crate::model::{Cue, Subtitle};
use crate::time::Timestamp;

// EBML / Matroska Element IDs
const ID_EBML: u64 = 0x1A45_DFA3;
const ID_SEGMENT: u64 = 0x1853_8067;
const ID_INFO: u64 = 0x1549_A966;
const ID_TIMESTAMP_SCALE: u64 = 0x2A_D7B1;
const ID_TRACKS: u64 = 0x1654_AE6B;
const ID_TRACK_ENTRY: u64 = 0xAE;
const ID_TRACK_NUMBER: u64 = 0xD7;
const ID_TRACK_TYPE: u64 = 0x83;
const ID_LANGUAGE: u64 = 0x22_B59C;
const ID_NAME: u64 = 0x536E;
const ID_CODEC_ID: u64 = 0x86;
const ID_CODEC_PRIVATE: u64 = 0x63A2;
const ID_SEEK_HEAD: u64 = 0x114D_9B74;
const ID_CUES: u64 = 0x1C53_BB6B;
const ID_TAGS: u64 = 0x1254_C367;
const ID_CHAPTERS: u64 = 0x1043_A770;
const ID_CLUSTER: u64 = 0x1F43_B675;
const ID_CLUSTER_TIME: u64 = 0xE7;
const ID_SIMPLE_BLOCK: u64 = 0xA3;
const ID_BLOCK_GROUP: u64 = 0xA0;
const ID_BLOCK: u64 = 0xA1;
const ID_BLOCK_DURATION: u64 = 0x9B;

const TRACK_TYPE_SUBTITLE: u64 = 0x11;

/// Returns `true` if `bytes` starts with the EBML header magic (`1A 45 DF A3`).
pub fn is_mkv(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0x1A, 0x45, 0xDF, 0xA3])
}

/// Internal representation of a parsed MKV subtitle track entry.
struct MkvTrack {
    info: SubtitleTrackInfo,
    codec_private: Vec<u8>,
}

/// Lists all subtitle tracks found in a Matroska/WebM file.
pub fn list_tracks(bytes: &[u8]) -> Result<Vec<SubtitleTrackInfo>> {
    let (_, tracks) = parse_header(bytes)?;
    Ok(tracks.into_iter().map(|t| t.info).collect())
}

/// Extracts subtitle cues from `track_number` in a Matroska/WebM file.
pub fn extract_track(bytes: &[u8], track_number: u64) -> Result<Subtitle> {
    let (ts_scale_ns, tracks) = parse_header(bytes)?;
    let target = tracks
        .into_iter()
        .find(|t| t.info.track_number == track_number)
        .ok_or_else(|| SubError::InvalidArgument(format!("subtitle track {track_number} not found")))?;

    if !target.info.is_text {
        return Err(SubError::UnsupportedFormat(format!(
            "track {track_number} uses non-text codec {} (OCR required)",
            target.info.codec_id
        )));
    }

    let is_ass = target.info.codec_id == "S_TEXT/ASS" || target.info.codec_id == "S_TEXT/SSA";
    let mut sub = if is_ass && !target.codec_private.is_empty() {
        let header = String::from_utf8_lossy(&target.codec_private);
        let mut warnings = Vec::new();
        let fmt_id = if target.info.codec_id == "S_TEXT/SSA" { "ssa" } else { "ass" };
        let reg = crate::formats::FormatRegistry::with_builtins();
        reg.find(fmt_id)
            .and_then(|f| f.parse(&header, None, &mut warnings).ok())
            .unwrap_or_default()
    } else {
        Subtitle::new()
    };

    if let Some(ref lang) = target.info.language {
        sub.metadata.insert("language".into(), lang.clone());
    }
    if let Some(ref name) = target.info.name {
        sub.metadata.insert("title".into(), name.clone());
    }
    sub.source_format = Some(if is_ass {
        "ass".into()
    } else if target.info.codec_id == "S_TEXT/WEBVTT" {
        "vtt".into()
    } else {
        "srt".into()
    });

    // Scan Segment -> Cluster elements.
    let seg_range = find_segment_body(bytes)?;
    let mut pos = seg_range.0;
    let seg_end = seg_range.1;

    while pos < seg_end {
        let Some((id, id_len)) = read_vint_id(&bytes[pos..seg_end]) else { break };
        pos += id_len;
        let Some((size_opt, sz_len)) = read_vint_size(&bytes[pos..seg_end]) else { break };
        pos += sz_len;
        let elem_end = ebml_end(pos, size_opt, seg_end);

        if id == ID_CLUSTER {
            let consumed = parse_cluster(&bytes[pos..elem_end], ts_scale_ns, track_number, is_ass, &mut sub);
            if size_opt.is_none() {
                pos = pos.saturating_add(consumed);
                continue;
            }
        }
        pos = elem_end;
    }

    sub.sort_by_time();
    Ok(sub)
}

fn parse_header(bytes: &[u8]) -> Result<(u64, Vec<MkvTrack>)> {
    if !is_mkv(bytes) {
        return Err(SubError::ParseError {
            format: "mkv".into(),
            line: None,
            message: "missing EBML magic header".into(),
        });
    }
    let seg = find_segment_body(bytes)?;
    let mut ts_scale_ns: u64 = 1_000_000; // default 1 ms per tick
    let mut tracks = Vec::new();
    let mut pos = seg.0;

    while pos < seg.1 {
        let Some((id, id_len)) = read_vint_id(&bytes[pos..seg.1]) else { break };
        pos += id_len;
        let Some((size_opt, sz_len)) = read_vint_size(&bytes[pos..seg.1]) else { break };
        pos += sz_len;
        let elem_end = ebml_end(pos, size_opt, seg.1);

        match id {
            ID_INFO => {
                if let Some(s) = find_uint_child(&bytes[pos..elem_end], ID_TIMESTAMP_SCALE)
                    && s > 0
                {
                    ts_scale_ns = s;
                }
            }
            ID_TRACKS => {
                parse_tracks(&bytes[pos..elem_end], &mut tracks);
            }
            ID_CLUSTER => break, // Stop header scan once clusters start.
            _ => {}
        }
        pos = elem_end;
    }

    Ok((ts_scale_ns, tracks))
}

fn find_segment_body(bytes: &[u8]) -> Result<(usize, usize)> {
    let mut pos = 0usize;
    while pos < bytes.len() {
        let Some((id, id_len)) = read_vint_id(&bytes[pos..]) else { break };
        pos += id_len;
        let Some((size_opt, sz_len)) = read_vint_size(&bytes[pos..]) else { break };
        pos += sz_len;
        let elem_end = ebml_end(pos, size_opt, bytes.len());
        if id == ID_SEGMENT {
            return Ok((pos, elem_end));
        }
        if id != ID_EBML && pos == id_len + sz_len {
            return Err(SubError::ParseError {
                format: "mkv".into(),
                line: None,
                message: "invalid top-level EBML element".into(),
            });
        }
        pos = elem_end;
    }
    Err(SubError::ParseError {
        format: "mkv".into(),
        line: None,
        message: "Segment element not found".into(),
    })
}

fn parse_tracks(data: &[u8], out: &mut Vec<MkvTrack>) {
    let mut pos = 0usize;
    while pos < data.len() {
        let Some((id, id_len)) = read_vint_id(&data[pos..]) else { break };
        pos += id_len;
        let Some((size_opt, sz_len)) = read_vint_size(&data[pos..]) else { break };
        pos += sz_len;
        let end = ebml_end(pos, size_opt, data.len());

        if id == ID_TRACK_ENTRY
            && let Some(t) = parse_track_entry(&data[pos..end])
        {
            out.push(t);
        }
        pos = end;
    }
}

fn parse_track_entry(data: &[u8]) -> Option<MkvTrack> {
    let mut track_number = 0u64;
    let mut track_type = 0u64;
    let mut codec_id = String::new();
    let mut language = None;
    let mut name = None;
    let mut codec_private = Vec::new();
    let mut pos = 0usize;

    while pos < data.len() {
        let (id, id_len) = read_vint_id(&data[pos..])?;
        pos += id_len;
        let (size_opt, sz_len) = read_vint_size(&data[pos..])?;
        pos += sz_len;
        let end = ebml_end(pos, size_opt, data.len());
        let body = &data[pos..end];

        match id {
            ID_TRACK_NUMBER => track_number = read_uint_be(body),
            ID_TRACK_TYPE => track_type = read_uint_be(body),
            ID_CODEC_ID => codec_id = String::from_utf8_lossy(body).trim_matches('\0').to_string(),
            ID_LANGUAGE => language = Some(String::from_utf8_lossy(body).trim_matches('\0').to_string()),
            ID_NAME => name = Some(String::from_utf8_lossy(body).trim_matches('\0').to_string()),
            ID_CODEC_PRIVATE => codec_private = body.to_vec(),
            _ => {}
        }
        pos = end;
    }

    if track_type != TRACK_TYPE_SUBTITLE {
        return None;
    }
    let is_text = matches!(
        codec_id.as_str(),
        "S_TEXT/UTF8" | "S_TEXT/ASS" | "S_TEXT/SSA" | "S_TEXT/WEBVTT"
    );
    Some(MkvTrack {
        info: SubtitleTrackInfo {
            track_number,
            codec_id,
            language,
            name,
            is_text,
        },
        codec_private,
    })
}

fn parse_cluster(
    data: &[u8],
    ts_scale_ns: u64,
    target_track: u64,
    is_ass: bool,
    sub: &mut Subtitle,
) -> usize {
    let mut cluster_time: i128 = 0;
    let mut pos = 0usize;

    while pos < data.len() {
        let elem_start = pos;
        let Some((id, id_len)) = read_vint_id(&data[pos..]) else { break };
        // Stop before consuming the next Segment-level sibling (needed for unknown-size clusters).
        if matches!(
            id,
            ID_CLUSTER | ID_INFO | ID_TRACKS | ID_CUES | ID_TAGS | ID_CHAPTERS | ID_SEEK_HEAD
        ) {
            return elem_start;
        }
        pos += id_len;
        let Some((size_opt, sz_len)) = read_vint_size(&data[pos..]) else { break };
        pos += sz_len;
        let end = ebml_end(pos, size_opt, data.len());
        let body = &data[pos..end];

        match id {
            ID_CLUSTER_TIME => cluster_time = read_uint_be(body) as i128,
            ID_SIMPLE_BLOCK => {
                emit_block(body, cluster_time, None, ts_scale_ns, target_track, is_ass, sub);
            }
            ID_BLOCK_GROUP => {
                let mut block_slice: Option<&[u8]> = None;
                let mut block_dur: Option<u64> = None;
                let mut bp = 0usize;
                while bp < body.len() {
                    let Some((bid, bl)) = read_vint_id(&body[bp..]) else { break };
                    bp += bl;
                    let Some((bs_opt, bsl)) = read_vint_size(&body[bp..]) else { break };
                    bp += bsl;
                    let bend = ebml_end(bp, bs_opt, body.len());
                    match bid {
                        ID_BLOCK => block_slice = Some(&body[bp..bend]),
                        ID_BLOCK_DURATION => block_dur = Some(read_uint_be(&body[bp..bend])),
                        _ => {}
                    }
                    bp = bend;
                }
                if let Some(blk) = block_slice {
                    emit_block(blk, cluster_time, block_dur, ts_scale_ns, target_track, is_ass, sub);
                }
            }
            _ => {}
        }
        pos = end;
    }
    pos
}

#[inline]
fn ebml_end(pos: usize, size_opt: Option<u64>, limit: usize) -> usize {
    size_opt.map_or(limit, |s| {
        pos.saturating_add(usize::try_from(s).unwrap_or(usize::MAX))
            .min(limit)
    })
}

fn emit_block(
    block: &[u8],
    cluster_time: i128,
    block_dur: Option<u64>,
    ts_scale_ns: u64,
    target_track: u64,
    is_ass: bool,
    sub: &mut Subtitle,
) {
    let Some((trk_opt, tlen)) = read_vint_size(block) else { return };
    if trk_opt != Some(target_track) || block.len() < tlen + 3 {
        return;
    }
    let rel_time = i16::from_be_bytes([block[tlen], block[tlen + 1]]) as i128;
    let payload = &block[tlen + 3..];
    let abs_ticks = (cluster_time + rel_time).max(0);
    let start_us = ((abs_ticks.saturating_mul(ts_scale_ns as i128)) / 1_000)
        .clamp(i64::MIN as i128, i64::MAX as i128) as i64;
    let dur_us = block_dur
        .map(|d| {
            ((d as i128).saturating_mul(ts_scale_ns as i128) / 1_000)
                .clamp(0, i64::MAX as i128) as i64
        })
        .unwrap_or(2_000_000);
    let start = Timestamp::from_micros(start_us);
    let end = Timestamp::from_micros(start_us.saturating_add(dur_us));

    let raw = String::from_utf8_lossy(payload).trim_matches('\0').to_string();
    if raw.is_empty() {
        return;
    }

    let mut cue = Cue::new(sub.cues.len() + 1, start, end, raw.clone());
    if is_ass {
        // MKV ASS block payload is: `ReadOrder,Layer,Style,Name,MarginL,MarginR,MarginV,Effect,Text`
        let parts: Vec<&str> = raw.splitn(9, ',').collect();
        if parts.len() == 9 {
            cue.layer = parts[1].trim().parse().unwrap_or(0);
            cue.style = Some(parts[2].trim().to_string()).filter(|s| !s.is_empty());
            cue.actor = Some(parts[3].trim().to_string()).filter(|s| !s.is_empty());
            cue.margin_l = parts[4].trim().parse().unwrap_or(0);
            cue.margin_r = parts[5].trim().parse().unwrap_or(0);
            cue.margin_v = parts[6].trim().parse().unwrap_or(0);
            cue.effect = Some(parts[7].trim().to_string()).filter(|s| !s.is_empty());
            cue.text = parts[8].replace("\\N", "\n").replace("\\n", "\n");
        }
    }
    sub.cues.push(cue);
}

fn find_uint_child(data: &[u8], target_id: u64) -> Option<u64> {
    let mut pos = 0usize;
    while pos < data.len() {
        let (id, id_len) = read_vint_id(&data[pos..])?;
        pos += id_len;
        let (size_opt, sz_len) = read_vint_size(&data[pos..])?;
        pos += sz_len;
        let end = size_opt.map_or(data.len(), |s| (pos + s as usize).min(data.len()));
        if id == target_id {
            return Some(read_uint_be(&data[pos..end]));
        }
        pos = end;
    }
    None
}

/// Reads an EBML Element ID (keeps the leading VINT marker bit).
fn read_vint_id(bytes: &[u8]) -> Option<(u64, usize)> {
    let first = *bytes.first()?;
    if first == 0 {
        return None;
    }
    let len = first.leading_zeros() as usize + 1;
    if len > 4 || len > bytes.len() {
        return None;
    }
    let mut val = 0u64;
    for &b in &bytes[..len] {
        val = (val << 8) | b as u64;
    }
    Some((val, len))
}

/// Reads an EBML VINT data size (masks out the leading length bit; `None` = unknown size).
fn read_vint_size(bytes: &[u8]) -> Option<(Option<u64>, usize)> {
    let first = *bytes.first()?;
    if first == 0 {
        return None;
    }
    let len = first.leading_zeros() as usize + 1;
    if len > 8 || len > bytes.len() {
        return None;
    }
    let mask = if len == 8 { 0 } else { 0xFFu8 >> len };
    let mut val = (first & mask) as u64;
    let mut all_ones = val == mask as u64;
    for &b in &bytes[1..len] {
        val = (val << 8) | b as u64;
        if b != 0xFF {
            all_ones = false;
        }
    }
    if all_ones {
        Some((None, len))
    } else {
        Some((Some(val), len))
    }
}

fn read_uint_be(bytes: &[u8]) -> u64 {
    let mut v = 0u64;
    for &b in bytes.iter().take(8) {
        v = (v << 8) | b as u64;
    }
    v
}
