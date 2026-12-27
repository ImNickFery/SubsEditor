//! Pure-Rust MP4 / M4V / MOV subtitle demuxer (ISO Base Media File Format).
//!
//! Parses `moov` → `trak` → `mdia` (`mdhd`, `hdlr`, `minf` → `stbl`: `stsd`, `stts`,
//! `stsc`, `stsz`, `stco`/`co64`) and extracts `tx3g` timed-text subtitle samples
//! into [`Subtitle`] documents without FFmpeg.

use super::SubtitleTrackInfo;
use crate::error::{Result, SubError};
use crate::model::{Cue, Subtitle};
use crate::time::Timestamp;

/// Returns `true` if `bytes` begins with an ISO BMFF `ftyp` box.
pub fn is_mp4(bytes: &[u8]) -> bool {
    bytes.len() >= 12 && &bytes[4..8] == b"ftyp"
}

struct Mp4Track {
    info: SubtitleTrackInfo,
    timescale: u64,
    stts: Vec<(u32, u32)>,
    stsc: Vec<(u32, u32, u32)>,
    sample_sizes: Vec<u32>,
    chunk_offsets: Vec<u64>,
}

/// Lists all embedded subtitle tracks (`sbtl` / `text` / `subt` handlers) in an MP4/MOV buffer.
pub fn list_tracks(bytes: &[u8]) -> Result<Vec<SubtitleTrackInfo>> {
    let tracks = parse_tracks(bytes)?;
    Ok(tracks.into_iter().map(|t| t.info).collect())
}

/// Extracts cues from `track_number` (MP4 `track_ID`) in an MP4/MOV buffer.
pub fn extract_track(bytes: &[u8], track_number: u64) -> Result<Subtitle> {
    let tracks = parse_tracks(bytes)?;
    let trk = tracks
        .into_iter()
        .find(|t| t.info.track_number == track_number)
        .ok_or_else(|| SubError::InvalidArgument(format!("subtitle track {track_number} not found")))?;

    if !trk.info.is_text {
        return Err(SubError::UnsupportedFormat(format!(
            "track {track_number} uses non-text codec {}",
            trk.info.codec_id
        )));
    }
    if trk.timescale == 0 {
        return Err(SubError::ParseError {
            format: "mp4".into(),
            line: None,
            message: "subtitle track has zero timescale".into(),
        });
    }

    let mut sub = Subtitle::new();
    if let Some(ref lang) = trk.info.language {
        sub.metadata.insert("language".into(), lang.clone());
    }
    sub.source_format = Some("srt".into());

    // Build flat sample durations from `stts`.
    let mut durations = Vec::with_capacity(trk.sample_sizes.len());
    for (count, delta) in &trk.stts {
        for _ in 0..*count {
            durations.push(*delta as u64);
            if durations.len() >= trk.sample_sizes.len() {
                break;
            }
        }
    }

    // Walk chunks via `stsc` + `stco`/`co64`.
    let mut sample_idx = 0usize;
    let mut time_ticks = 0u64;
    let chunk_count = trk.chunk_offsets.len();

    for ci in 0..chunk_count {
        let chunk_num = (ci + 1) as u32;
        let samples_per_chunk = trk
            .stsc
            .iter()
            .rev()
            .find(|(first, _, _)| chunk_num >= *first)
            .map(|(_, spc, _)| *spc as usize)
            .unwrap_or(1);
        let Ok(mut offset) = usize::try_from(trk.chunk_offsets[ci]) else {
            break;
        };

        for _ in 0..samples_per_chunk {
            if sample_idx >= trk.sample_sizes.len() {
                break;
            }
            let sz = trk.sample_sizes[sample_idx] as usize;
            let dur_ticks = durations.get(sample_idx).copied().unwrap_or(0);
            let start_us = ((time_ticks as u128 * 1_000_000) / trk.timescale as u128)
                .min(i64::MAX as u128) as i64;
            let next_ticks = time_ticks.saturating_add(dur_ticks);
            let end_us = ((next_ticks as u128 * 1_000_000) / trk.timescale as u128)
                .min(i64::MAX as u128) as i64;
            time_ticks = next_ticks;

            let Some(sample_end) = offset.checked_add(sz) else {
                break;
            };
            if sample_end <= bytes.len() {
                let sample = &bytes[offset..sample_end];
                let decoded = match trk.info.codec_id.as_str() {
                    "wvtt" => decode_wvtt_sample(sample),
                    "stpp" => decode_stpp_sample(sample),
                    _ => decode_tx3g_sample(sample),
                };
                if let Some(text) = decoded
                    && !text.trim().is_empty()
                {
                    sub.cues.push(Cue::new(
                        sub.cues.len() + 1,
                        Timestamp::from_micros(start_us),
                        Timestamp::from_micros(end_us),
                        text,
                    ));
                }
            }
            offset = sample_end;
            sample_idx += 1;
        }
    }

    Ok(sub)
}

fn decode_tx3g_sample(sample: &[u8]) -> Option<String> {
    if sample.len() < 2 {
        return None;
    }
    let text_len = u16::from_be_bytes([sample[0], sample[1]]) as usize;
    let end = 2usize.saturating_add(text_len).min(sample.len());
    let text = String::from_utf8_lossy(&sample[2..end]).to_string();
    Some(text)
}

fn decode_wvtt_sample(sample: &[u8]) -> Option<String> {
    let mut parts = Vec::new();
    for (kind, body) in iter_boxes(sample) {
        if &kind == b"vttc" {
            for (ck, cb) in iter_boxes(body) {
                if &ck == b"payl" {
                    let t = String::from_utf8_lossy(cb).trim().to_string();
                    if !t.is_empty() {
                        parts.push(t);
                    }
                }
            }
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("\n"))
    }
}

fn decode_stpp_sample(sample: &[u8]) -> Option<String> {
    let xml = String::from_utf8_lossy(sample);
    let mut warnings = Vec::new();
    if let Ok(sub) = crate::formats::SubtitleFormat::parse(
        &crate::formats::ttml::TtmlFormat,
        &xml,
        None,
        &mut warnings,
    ) && !sub.cues.is_empty()
    {
        return Some(
            sub.cues
                .into_iter()
                .map(|c| c.text)
                .collect::<Vec<_>>()
                .join("\n"),
        );
    }
    None
}

fn parse_tracks(bytes: &[u8]) -> Result<Vec<Mp4Track>> {
    if !is_mp4(bytes) {
        return Err(SubError::ParseError {
            format: "mp4".into(),
            line: None,
            message: "missing MP4 ftyp box".into(),
        });
    }
    let mut tracks = Vec::new();
    for (kind, body) in iter_boxes(bytes) {
        if &kind == b"moov" {
            for (tk, tb) in iter_boxes(body) {
                if &tk == b"trak"
                    && let Some(trk) = parse_trak(tb, bytes.len())
                {
                    tracks.push(trk);
                }
            }
        }
    }
    Ok(tracks)
}

fn parse_trak(body: &[u8], file_len: usize) -> Option<Mp4Track> {
    let mut track_id = 0u64;
    let mut handler = [0u8; 4];
    let mut timescale = 1_000u64;
    let mut language = None;
    let mut codec_id = String::new();
    let mut stts = Vec::new();
    let mut stsc = Vec::new();
    let mut sample_sizes = Vec::new();
    let mut chunk_offsets = Vec::new();

    for (kind, b) in iter_boxes(body) {
        match &kind {
            b"tkhd" if b.len() >= 20 => {
                let ver = b[0];
                let id_off = if ver == 1 { 20 } else { 12 };
                if b.len() >= id_off + 4 {
                    track_id = read_u32_be(&b[id_off..id_off + 4]) as u64;
                }
            }
            b"mdia" => {
                for (mk, mb) in iter_boxes(b) {
                    match &mk {
                        b"mdhd" if mb.len() >= 24 => {
                            let ver = mb[0];
                            if ver == 1 && mb.len() >= 36 {
                                timescale = read_u32_be(&mb[20..24]) as u64;
                                language = decode_iso639_packed(&mb[32..34]);
                            } else {
                                timescale = read_u32_be(&mb[12..16]) as u64;
                                language = decode_iso639_packed(&mb[20..22]);
                            }
                        }
                        b"hdlr" if mb.len() >= 12 => {
                            handler.copy_from_slice(&mb[8..12]);
                        }
                        b"minf" => {
                            for (nk, nb) in iter_boxes(mb) {
                                if &nk == b"stbl" {
                                    parse_stbl(
                                        nb,
                                        file_len,
                                        &mut codec_id,
                                        &mut stts,
                                        &mut stsc,
                                        &mut sample_sizes,
                                        &mut chunk_offsets,
                                    );
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    let is_sub_handler = matches!(&handler, b"sbtl" | b"text" | b"subt");
    if !is_sub_handler {
        return None;
    }
    let is_text = matches!(codec_id.as_str(), "tx3g" | "text" | "wvtt" | "stpp");
    Some(Mp4Track {
        info: SubtitleTrackInfo {
            track_number: track_id,
            codec_id,
            language,
            name: None,
            is_text,
        },
        timescale,
        stts,
        stsc,
        sample_sizes,
        chunk_offsets,
    })
}

fn parse_stbl(
    stbl: &[u8],
    file_len: usize,
    codec_id: &mut String,
    stts: &mut Vec<(u32, u32)>,
    stsc: &mut Vec<(u32, u32, u32)>,
    sample_sizes: &mut Vec<u32>,
    chunk_offsets: &mut Vec<u64>,
) {
    for (kind, b) in iter_boxes(stbl) {
        match &kind {
            b"stsd" if b.len() >= 16 => {
                // version(1)+flags(3)+entry_count(4)+size(4)+format(4)
                *codec_id = String::from_utf8_lossy(&b[12..16]).to_string();
            }
            b"stts" if b.len() >= 8 => {
                let count = read_u32_be(&b[4..8]) as usize;
                for i in 0..count {
                    let off = 8 + i * 8;
                    if off + 8 > b.len() {
                        break;
                    }
                    stts.push((read_u32_be(&b[off..off + 4]), read_u32_be(&b[off + 4..off + 8])));
                }
            }
            b"stsc" if b.len() >= 8 => {
                let count = read_u32_be(&b[4..8]) as usize;
                for i in 0..count {
                    let off = 8 + i * 12;
                    if off + 12 > b.len() {
                        break;
                    }
                    stsc.push((
                        read_u32_be(&b[off..off + 4]),
                        read_u32_be(&b[off + 4..off + 8]),
                        read_u32_be(&b[off + 8..off + 12]),
                    ));
                }
            }
            b"stsz" if b.len() >= 12 => {
                let default_sz = read_u32_be(&b[4..8]);
                let count = read_u32_be(&b[8..12]) as usize;
                if default_sz > 0 {
                    // Guard against OOM from crafted `stsz` declaring billions of samples in a tiny file.
                    let max_possible = file_len / (default_sz as usize).max(1);
                    let bounded = count.min(max_possible).min(1_000_000);
                    sample_sizes.resize(bounded, default_sz);
                } else {
                    for i in 0..count {
                        let off = 12 + i * 4;
                        if off + 4 > b.len() {
                            break;
                        }
                        sample_sizes.push(read_u32_be(&b[off..off + 4]));
                    }
                }
            }
            b"stco" if b.len() >= 8 => {
                let count = read_u32_be(&b[4..8]) as usize;
                for i in 0..count {
                    let off = 8 + i * 4;
                    if off + 4 > b.len() {
                        break;
                    }
                    chunk_offsets.push(read_u32_be(&b[off..off + 4]) as u64);
                }
            }
            b"co64" if b.len() >= 8 => {
                let count = read_u32_be(&b[4..8]) as usize;
                for i in 0..count {
                    let off = 8 + i * 8;
                    if off + 8 > b.len() {
                        break;
                    }
                    chunk_offsets.push(read_u64_be(&b[off..off + 8]));
                }
            }
            _ => {}
        }
    }
}

fn iter_boxes(bytes: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos + 8 <= bytes.len() {
        let size32 = read_u32_be(&bytes[pos..pos + 4]) as u64;
        let mut kind = [0u8; 4];
        kind.copy_from_slice(&bytes[pos + 4..pos + 8]);
        let (hdr_len, box_len) = if size32 == 1 {
            if pos + 16 > bytes.len() {
                break;
            }
            let Ok(len) = usize::try_from(read_u64_be(&bytes[pos + 8..pos + 16])) else {
                break;
            };
            (16usize, len)
        } else if size32 == 0 {
            (8usize, bytes.len() - pos)
        } else {
            (8usize, size32 as usize)
        };
        let Some(end) = pos.checked_add(box_len) else {
            break;
        };
        if box_len < hdr_len || end > bytes.len() {
            break;
        }
        out.push((kind, &bytes[pos + hdr_len..end]));
        pos = end;
    }
    out
}

fn decode_iso639_packed(bytes: &[u8]) -> Option<String> {
    let v = u16::from_be_bytes([bytes[0], bytes[1]]);
    if v == 0 {
        return None;
    }
    let c1 = (((v >> 10) & 0x1F) as u8 + 0x60) as char;
    let c2 = (((v >> 5) & 0x1F) as u8 + 0x60) as char;
    let c3 = ((v & 0x1F) as u8 + 0x60) as char;
    if c1.is_ascii_lowercase() && c2.is_ascii_lowercase() && c3.is_ascii_lowercase() {
        let s = format!("{c1}{c2}{c3}");
        if s == "und" { None } else { Some(s) }
    } else {
        None
    }
}

#[inline]
fn read_u32_be(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

#[inline]
fn read_u64_be(b: &[u8]) -> u64 {
    u64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])
}
