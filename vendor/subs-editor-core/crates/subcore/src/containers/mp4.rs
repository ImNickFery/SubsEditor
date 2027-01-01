//! Pure-Rust MP4 / M4V / MOV subtitle demuxer (ISO Base Media File Format).
//!
//! Parses both progressive (`moov` → `trak` → `edts`/`elst`, `mdia` → `mdhd`/`hdlr`/`minf`
//! → `stbl`) and **fragmented / DASH MP4** (`moof` → `traf` → `tfhd`/`tfdt`/`trun` + `mdat`)
//! streams, honoring `elst` edit-list presentation timelines, ISO-639-2 language codes
//! (filtering QuickTime `0x7FFF`/`0x0000`), track names, and `tx3g`/`wvtt`/`stpp` payloads
//! without FFmpeg.

use super::SubtitleTrackInfo;
use crate::error::{Result, SubError};
use crate::model::{Cue, Subtitle};
use crate::time::Timestamp;

/// Returns `true` if `bytes` begins with an ISO BMFF `ftyp` box.
pub fn is_mp4(bytes: &[u8]) -> bool {
    bytes.len() >= 12 && &bytes[4..8] == b"ftyp"
}

#[derive(Debug, Clone, Copy)]
struct EditEntry {
    segment_duration: u64,
    media_time: i64,
}

#[derive(Debug, Clone, Copy, Default)]
struct TrexDefaults {
    default_sample_duration: u32,
    default_sample_size: u32,
}

struct Mp4Track {
    info: SubtitleTrackInfo,
    movie_timescale: u64,
    timescale: u64,
    stts: Vec<(u32, u32)>,
    stsc: Vec<(u32, u32, u32)>,
    sample_sizes: Vec<u32>,
    chunk_offsets: Vec<u64>,
    edits: Vec<EditEntry>,
    trex: TrexDefaults,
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
    if let Some(ref name) = trk.info.name {
        sub.metadata.insert("title".into(), name.clone());
    }
    sub.source_format = Some("srt".into());

    // 1. Progressive samples from `stbl` (`stts` + `stsc` + `stsz` + `stco`/`co64`).
    let mut raw_cues = extract_progressive_cues(bytes, &trk);

    // 2. Fragmented / DASH samples from `moof` + `mdat` boxes.
    let frag_cues = extract_fragmented_cues(bytes, &trk);
    raw_cues.extend(frag_cues);

    // 3. Apply MP4 Edit List (`edts`/`elst`) mapping onto presentation timeline if present.
    let final_cues = if !trk.edits.is_empty() && trk.movie_timescale > 0 {
        apply_edit_list(&raw_cues, &trk.edits, trk.movie_timescale, trk.timescale)
    } else {
        raw_cues
    };

    sub.cues = final_cues;
    sub.renumber();
    Ok(sub)
}

fn extract_progressive_cues(bytes: &[u8], trk: &Mp4Track) -> Vec<Cue> {
    let mut cues = Vec::new();
    let mut durations = Vec::with_capacity(trk.sample_sizes.len());
    for (count, delta) in &trk.stts {
        for _ in 0..*count {
            durations.push(*delta as u64);
            if durations.len() >= trk.sample_sizes.len() {
                break;
            }
        }
    }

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
            let start_us = ticks_to_us(time_ticks, trk.timescale);
            let next_ticks = time_ticks.saturating_add(dur_ticks);
            let end_us = ticks_to_us(next_ticks, trk.timescale);
            time_ticks = next_ticks;

            let Some(sample_end) = offset.checked_add(sz) else {
                break;
            };
            if sample_end <= bytes.len()
                && let Some(text) = decode_sample(&trk.info.codec_id, &bytes[offset..sample_end])
                && !text.trim().is_empty()
            {
                cues.push(Cue::new(
                    cues.len() + 1,
                    Timestamp::from_micros(start_us),
                    Timestamp::from_micros(end_us),
                    text,
                ));
            }
            offset = sample_end;
            sample_idx += 1;
        }
    }
    cues
}

fn extract_fragmented_cues(bytes: &[u8], trk: &Mp4Track) -> Vec<Cue> {
    let mut cues = Vec::new();
    let boxes = iter_boxes_with_offset(bytes);

    for (bi, &(moof_off, kind, moof_body)) in boxes.iter().enumerate() {
        if &kind != b"moof" {
            continue;
        }
        // Find the immediately following `mdat` payload if needed as fallback base offset.
        let next_mdat_payload_off = boxes
            .get(bi + 1)
            .filter(|(_, k, _)| k == b"mdat")
            .map(|(off, _, body)| {
                let hdr = (bytes.len() - *off).saturating_sub(body.len());
                // Compute exact offset of body inside `bytes` via pointer difference avoided:
                let box_hdr_len = if *off + 8 <= bytes.len() && read_u32_be(&bytes[*off..*off + 4]) == 1 {
                    16usize
                } else {
                    8usize
                };
                let _ = hdr;
                *off + box_hdr_len
            });

        for (tk, traf_body) in iter_boxes(moof_body) {
            if &tk != b"traf" {
                continue;
            }
            let mut tf_track_id = 0u64;
            let mut base_data_offset: Option<u64> = None;
            let mut default_dur = trk.trex.default_sample_duration;
            let mut default_sz = trk.trex.default_sample_size;
            let mut base_decode_time = 0u64;
            let mut truns: Vec<&[u8]> = Vec::new();

            for (fk, fb) in iter_boxes(traf_body) {
                match &fk {
                    b"tfhd" if fb.len() >= 8 => {
                        let flags = u32::from_be_bytes([0, fb[1], fb[2], fb[3]]);
                        tf_track_id = read_u32_be(&fb[4..8]) as u64;
                        let mut p = 8usize;
                        if (flags & 0x000001) != 0 && p + 8 <= fb.len() {
                            base_data_offset = Some(read_u64_be(&fb[p..p + 8]));
                            p += 8;
                        }
                        if (flags & 0x000002) != 0 && p + 4 <= fb.len() {
                            p += 4; // sample_description_index
                        }
                        if (flags & 0x000008) != 0 && p + 4 <= fb.len() {
                            default_dur = read_u32_be(&fb[p..p + 4]);
                            p += 4;
                        }
                        if (flags & 0x000010) != 0 && p + 4 <= fb.len() {
                            default_sz = read_u32_be(&fb[p..p + 4]);
                        }
                    }
                    b"tfdt" if fb.len() >= 8 => {
                        let ver = fb[0];
                        if ver == 1 && fb.len() >= 12 {
                            base_decode_time = read_u64_be(&fb[4..12]);
                        } else {
                            base_decode_time = read_u32_be(&fb[4..8]) as u64;
                        }
                    }
                    b"trun" if fb.len() >= 8 => {
                        truns.push(fb);
                    }
                    _ => {}
                }
            }

            if tf_track_id != trk.info.track_number {
                continue;
            }

            let mut cur_ticks = base_decode_time;
            for trun in truns {
                let flags = u32::from_be_bytes([0, trun[1], trun[2], trun[3]]);
                let sample_count = read_u32_be(&trun[4..8]) as usize;
                let mut p = 8usize;

                let data_offset = if (flags & 0x000001) != 0 && p + 4 <= trun.len() {
                    let v = i32::from_be_bytes([trun[p], trun[p + 1], trun[p + 2], trun[p + 3]]);
                    p += 4;
                    Some(v as i64)
                } else {
                    None
                };
                if (flags & 0x000004) != 0 && p + 4 <= trun.len() {
                    p += 4; // first_sample_flags
                }

                let base = base_data_offset.unwrap_or(moof_off as u64) as i64;
                let mut sample_pos = if let Some(doff) = data_offset {
                    let signed = base.saturating_add(doff);
                    if signed < 0 {
                        continue;
                    }
                    signed as usize
                } else if let Some(mdat_off) = next_mdat_payload_off {
                    mdat_off
                } else {
                    continue;
                };

                for _ in 0..sample_count {
                    let dur = if (flags & 0x000100) != 0 {
                        if p + 4 > trun.len() {
                            break;
                        }
                        let v = read_u32_be(&trun[p..p + 4]);
                        p += 4;
                        v
                    } else {
                        default_dur
                    };
                    let sz = if (flags & 0x000200) != 0 {
                        if p + 4 > trun.len() {
                            break;
                        }
                        let v = read_u32_be(&trun[p..p + 4]);
                        p += 4;
                        v
                    } else {
                        default_sz
                    };
                    if (flags & 0x000400) != 0 {
                        if p + 4 > trun.len() {
                            break;
                        }
                        p += 4; // sample_flags
                    }
                    if (flags & 0x000800) != 0 {
                        if p + 4 > trun.len() {
                            break;
                        }
                        p += 4; // sample_composition_time_offset
                    }

                    let start_us = ticks_to_us(cur_ticks, trk.timescale);
                    let next_ticks = cur_ticks.saturating_add(dur as u64);
                    let end_us = ticks_to_us(next_ticks, trk.timescale);
                    cur_ticks = next_ticks;

                    let Some(sample_end) = sample_pos.checked_add(sz as usize) else {
                        break;
                    };
                    if sample_end <= bytes.len()
                        && let Some(text) =
                            decode_sample(&trk.info.codec_id, &bytes[sample_pos..sample_end])
                        && !text.trim().is_empty()
                    {
                        cues.push(Cue::new(
                            cues.len() + 1,
                            Timestamp::from_micros(start_us),
                            Timestamp::from_micros(end_us),
                            text,
                        ));
                    }
                    sample_pos = sample_end;
                }
            }
        }
    }

    cues
}

fn apply_edit_list(
    raw_cues: &[Cue],
    edits: &[EditEntry],
    movie_timescale: u64,
    media_timescale: u64,
) -> Vec<Cue> {
    let mut out = Vec::new();
    let mut pres_cursor_us = 0i64;

    for edit in edits {
        let seg_dur_us = if edit.segment_duration == 0 {
            i64::MAX
        } else {
            ticks_to_us(edit.segment_duration, movie_timescale)
        };

        if edit.media_time < 0 {
            // Empty edit: advances presentation timeline (delays subsequent cues).
            if seg_dur_us < i64::MAX {
                pres_cursor_us = pres_cursor_us.saturating_add(seg_dur_us);
            }
            continue;
        }

        let media_start_us = ticks_to_us(edit.media_time as u64, media_timescale);
        let media_end_us = if seg_dur_us == i64::MAX {
            i64::MAX
        } else {
            media_start_us.saturating_add(seg_dur_us)
        };

        for cue in raw_cues {
            let cs = cue.start.as_micros();
            let ce = cue.end.as_micros();
            if ce <= media_start_us || cs >= media_end_us {
                continue;
            }
            let clipped_s = cs.max(media_start_us);
            let clipped_e = ce.min(media_end_us);
            if clipped_e <= clipped_s {
                continue;
            }
            let mapped_s = pres_cursor_us.saturating_add(clipped_s - media_start_us);
            let mapped_e = pres_cursor_us.saturating_add(clipped_e - media_start_us);
            let mut mapped = cue.clone();
            mapped.start = Timestamp::from_micros(mapped_s);
            mapped.end = Timestamp::from_micros(mapped_e);
            out.push(mapped);
        }

        if seg_dur_us < i64::MAX {
            pres_cursor_us = pres_cursor_us.saturating_add(seg_dur_us);
        }
    }

    out
}

fn decode_sample(codec_id: &str, sample: &[u8]) -> Option<String> {
    match codec_id {
        "wvtt" => decode_wvtt_sample(sample),
        "stpp" => decode_stpp_sample(sample),
        _ => decode_tx3g_sample(sample),
    }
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
    let mut movie_timescale = 1_000u64;
    let mut trex_map: Vec<(u64, TrexDefaults)> = Vec::new();

    for (kind, body) in iter_boxes(bytes) {
        if &kind == b"moov" {
            // Pass 1: read `mvhd` movie timescale and `mvex`/`trex` defaults.
            for (mk, mb) in iter_boxes(body) {
                if &mk == b"mvhd" && mb.len() >= 16 {
                    let ver = mb[0];
                    if ver == 1 && mb.len() >= 24 {
                        movie_timescale = read_u32_be(&mb[20..24]) as u64;
                    } else {
                        movie_timescale = read_u32_be(&mb[12..16]) as u64;
                    }
                } else if &mk == b"mvex" {
                    for (xk, xb) in iter_boxes(mb) {
                        if &xk == b"trex" && xb.len() >= 24 {
                            let tid = read_u32_be(&xb[4..8]) as u64;
                            let def_dur = read_u32_be(&xb[12..16]);
                            let def_sz = read_u32_be(&xb[16..20]);
                            trex_map.push((
                                tid,
                                TrexDefaults {
                                    default_sample_duration: def_dur,
                                    default_sample_size: def_sz,
                                },
                            ));
                        }
                    }
                }
            }

            // Pass 2: parse `trak` boxes.
            for (tk, tb) in iter_boxes(body) {
                if &tk == b"trak"
                    && let Some(mut trk) = parse_trak(tb, bytes.len(), movie_timescale)
                {
                    if let Some((_, defaults)) = trex_map
                        .iter()
                        .find(|(tid, _)| *tid == trk.info.track_number)
                    {
                        trk.trex = *defaults;
                    }
                    tracks.push(trk);
                }
            }
        }
    }
    Ok(tracks)
}

fn parse_trak(body: &[u8], file_len: usize, movie_timescale: u64) -> Option<Mp4Track> {
    let mut track_id = 0u64;
    let mut handler = [0u8; 4];
    let mut timescale = 1_000u64;
    let mut language = None;
    let mut name: Option<String> = None;
    let mut codec_id = String::new();
    let mut stts = Vec::new();
    let mut stsc = Vec::new();
    let mut sample_sizes = Vec::new();
    let mut chunk_offsets = Vec::new();
    let mut edits = Vec::new();

    for (kind, b) in iter_boxes(body) {
        match &kind {
            b"tkhd" if b.len() >= 20 => {
                let ver = b[0];
                let id_off = if ver == 1 { 20 } else { 12 };
                if b.len() >= id_off + 4 {
                    track_id = read_u32_be(&b[id_off..id_off + 4]) as u64;
                }
            }
            b"edts" => {
                for (ek, eb) in iter_boxes(b) {
                    if &ek == b"elst" && eb.len() >= 8 {
                        parse_elst(eb, &mut edits);
                    }
                }
            }
            b"udta" => {
                for (uk, ub) in iter_boxes(b) {
                    if &uk == b"name" {
                        let s = String::from_utf8_lossy(ub)
                            .trim_matches('\0')
                            .trim()
                            .to_string();
                        if !s.is_empty() {
                            name = Some(s);
                        }
                    }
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
                            if name.is_none() && mb.len() > 24 {
                                let raw_name = parse_hdlr_name(&mb[24..]);
                                if !raw_name.is_empty()
                                    && !raw_name.eq_ignore_ascii_case("SubtitleHandler")
                                {
                                    name = Some(raw_name);
                                }
                            }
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
            name,
            is_text,
        },
        movie_timescale,
        timescale,
        stts,
        stsc,
        sample_sizes,
        chunk_offsets,
        edits,
        trex: TrexDefaults::default(),
    })
}

fn parse_elst(b: &[u8], edits: &mut Vec<EditEntry>) {
    let ver = b[0];
    let count = read_u32_be(&b[4..8]) as usize;
    let entry_size = if ver == 1 { 20usize } else { 12usize };
    for i in 0..count {
        let off = 8 + i * entry_size;
        if off + entry_size > b.len() {
            break;
        }
        let (segment_duration, media_time) = if ver == 1 {
            let sd = read_u64_be(&b[off..off + 8]);
            let mt = i64::from_be_bytes([
                b[off + 8],
                b[off + 9],
                b[off + 10],
                b[off + 11],
                b[off + 12],
                b[off + 13],
                b[off + 14],
                b[off + 15],
            ]);
            (sd, mt)
        } else {
            let sd = read_u32_be(&b[off..off + 4]) as u64;
            let mt = i32::from_be_bytes([b[off + 4], b[off + 5], b[off + 6], b[off + 7]]) as i64;
            (sd, mt)
        };
        edits.push(EditEntry {
            segment_duration,
            media_time,
        });
    }
}

fn parse_hdlr_name(raw: &[u8]) -> String {
    if raw.is_empty() {
        return String::new();
    }
    // QuickTime `.mov` uses a Pascal length-prefixed string; ISO MP4 uses a NUL-terminated UTF-8 string.
    let slice = if (raw[0] as usize) + 1 == raw.len() && raw[0] > 0 && raw[0] < 0x20 {
        &raw[1..]
    } else {
        raw
    };
    let nul_pos = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
    String::from_utf8_lossy(&slice[..nul_pos]).trim().to_string()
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
    iter_boxes_with_offset(bytes)
        .into_iter()
        .map(|(_, k, b)| (k, b))
        .collect()
}

fn iter_boxes_with_offset(bytes: &[u8]) -> Vec<(usize, [u8; 4], &[u8])> {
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
        out.push((pos, kind, &bytes[pos + hdr_len..end]));
        pos = end;
    }
    out
}

fn decode_iso639_packed(bytes: &[u8]) -> Option<String> {
    let v = u16::from_be_bytes([bytes[0], bytes[1]]);
    // Filter QuickTime "unspecified" (`0x7FFF`) and zero (`0x0000`).
    if v == 0 || v == 0x7FFF {
        return None;
    }
    let c1 = (((v >> 10) & 0x1F) as u8).saturating_add(0x60) as char;
    let c2 = (((v >> 5) & 0x1F) as u8).saturating_add(0x60) as char;
    let c3 = ((v & 0x1F) as u8).saturating_add(0x60) as char;
    if c1.is_ascii_lowercase() && c2.is_ascii_lowercase() && c3.is_ascii_lowercase() {
        let s = format!("{c1}{c2}{c3}");
        if s == "und" || s == "zzz" {
            None
        } else {
            Some(s)
        }
    } else {
        None
    }
}

#[inline]
fn ticks_to_us(ticks: u64, timescale: u64) -> i64 {
    if timescale == 0 {
        return 0;
    }
    ((ticks as u128 * 1_000_000) / timescale as u128).min(i64::MAX as u128) as i64
}

#[inline]
fn read_u32_be(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

#[inline]
fn read_u64_be(b: &[u8]) -> u64 {
    u64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])
}
