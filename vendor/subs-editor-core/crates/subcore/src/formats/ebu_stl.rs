//! EBU STL (`.stl`) binary broadcast codec — European Broadcasting Union Tech 3264.
//!
//! Layout:
//! - Exact **1024-byte GSI** (General Subtitle Information) header block
//! - Followed by **N × 128-byte TTI** (Text and Timing Information) blocks
//! - Handles `0x8A` line breaks, `0x80`/`0x81` italic start/end, `0x8F` padding,
//!   and multi-TTI extension chains (`EBN != 0xFF`).

use super::{SaveOptions, SubtitleFormat};
use crate::error::{ParseWarning, Result, SubError, WarningSeverity};
use crate::model::{Cue, Subtitle};
use crate::time::{FrameRate, Timestamp};

const GSI_LEN: usize = 1024;
const TTI_LEN: usize = 128;
const TTI_TEXT_OFFSET: usize = 16;
const TTI_TEXT_LEN: usize = 112;

/// EBU STL (Tech 3264) binary broadcast subtitle codec.
pub struct EbuStlFormat;

impl SubtitleFormat for EbuStlFormat {
    fn id(&self) -> &'static str {
        "ebu-stl"
    }

    fn name(&self) -> &'static str {
        "EBU STL (Tech 3264)"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["stl"]
    }

    fn is_binary(&self) -> bool {
        true
    }

    fn detect_bytes(&self, bytes: &[u8]) -> u8 {
        if bytes.len() < GSI_LEN + TTI_LEN {
            return 0;
        }
        if !(bytes.len() - GSI_LEN).is_multiple_of(TTI_LEN) {
            return 0;
        }
        // DFC (Disk Format Code) at offset 3..11 starts with "STL" (e.g. "STL25.01", "STL30.01").
        if &bytes[3..6] == b"STL" {
            100
        } else {
            0
        }
    }

    fn detect(&self, _text: &str) -> u8 {
        // Binary format detected via `detect_bytes`.
        0
    }

    fn parse_raw_bytes(
        &self,
        bytes: &[u8],
        fps_opt: Option<FrameRate>,
        warnings: &mut Vec<ParseWarning>,
    ) -> Result<Subtitle> {
        if bytes.len() < GSI_LEN {
            return Err(SubError::ParseError {
                format: "ebu-stl".into(),
                line: None,
                message: format!("file too short ({} bytes, expected >= {GSI_LEN})", bytes.len()),
            });
        }

        let gsi = &bytes[..GSI_LEN];
        let dfc = std::str::from_utf8(&gsi[3..11]).unwrap_or("STL25.01").trim();
        let fps = fps_opt.unwrap_or_else(|| {
            if dfc.contains("30") {
                FrameRate::FPS_30
            } else if dfc.contains("24") {
                FrameRate::FPS_24
            } else {
                FrameRate::FPS_25
            }
        });

        let mut sub = Subtitle::new();
        sub.frame_rate = Some(fps);

        let title = String::from_utf8_lossy(&gsi[16..48]).trim().to_string();
        if !title.is_empty() {
            sub.metadata.insert("title".into(), title);
        }
        let lc = String::from_utf8_lossy(&gsi[14..16]).trim().to_string();
        if !lc.is_empty() {
            sub.metadata.insert("language".into(), lc);
        }
        sub.metadata.insert("dfc".into(), dfc.to_string());

        let tti_bytes = &bytes[GSI_LEN..];
        let block_count = tti_bytes.len() / TTI_LEN;
        if !tti_bytes.len().is_multiple_of(TTI_LEN) {
            warnings.push(ParseWarning::new(
                None,
                WarningSeverity::Warning,
                "stl.trailing_bytes",
                "Trailing bytes after last 128-byte TTI block were ignored",
            ));
        }

        let mut pending_text: Vec<u8> = Vec::new();
        let mut pending_start = Timestamp::ZERO;
        let mut pending_end = Timestamp::ZERO;
        let mut pending_jc: u8 = 2;

        for b_idx in 0..block_count {
            let blk = &tti_bytes[b_idx * TTI_LEN..(b_idx + 1) * TTI_LEN];
            let ebn = blk[3]; // Extension Block Number: 0xFF = last/only block
            let start = decode_stl_timecode(&blk[5..9], fps);
            let end = decode_stl_timecode(&blk[9..13], fps);
            let jc = blk[14];
            let tf = &blk[TTI_TEXT_OFFSET..TTI_TEXT_OFFSET + TTI_TEXT_LEN];

            if pending_text.is_empty() {
                pending_start = start;
                pending_end = end;
                pending_jc = jc;
            }
            // Strip per-block `0x8F` padding before joining extension chains so block 1+ isn't cut off.
            let content_end = tf.iter().position(|&b| b == 0x8F).unwrap_or(tf.len());
            pending_text.extend_from_slice(&tf[..content_end]);

            if ebn == 0xFF {
                let text = decode_stl_text(&pending_text);
                pending_text.clear();
                if !text.trim().is_empty() {
                    let mut cue = Cue::new(sub.cues.len() + 1, pending_start, pending_end, text);
                    cue.extra.insert("jc".into(), pending_jc.to_string());
                    sub.cues.push(cue);
                }
            }
        }

        Ok(sub)
    }

    fn format_raw_bytes(
        &self,
        sub: &Subtitle,
        fps_opt: Option<FrameRate>,
        _opts: &SaveOptions,
    ) -> Result<Vec<u8>> {
        let fps = fps_opt.or(sub.frame_rate).unwrap_or(FrameRate::FPS_25);

        // Pre-encode cues into 112-byte chunks so long cues span extension TTI blocks losslessly.
        let mut encoded_blocks: Vec<(usize, &Cue, Vec<&[u8]>)> = Vec::with_capacity(sub.cues.len());
        let mut raw_payloads: Vec<Vec<u8>> = Vec::with_capacity(sub.cues.len());
        for cue in &sub.cues {
            raw_payloads.push(encode_stl_text(&cue.text));
        }
        let mut total_blocks = 0usize;
        for (idx, cue) in sub.cues.iter().enumerate() {
            let chunks: Vec<&[u8]> = if raw_payloads[idx].is_empty() {
                vec![&[]]
            } else {
                raw_payloads[idx].chunks(TTI_TEXT_LEN).collect()
            };
            total_blocks += chunks.len();
            encoded_blocks.push((idx, cue, chunks));
        }

        let mut out = Vec::with_capacity(GSI_LEN + total_blocks * TTI_LEN);

        // Build 1024-byte GSI header (space-padded per EBU Tech 3264).
        let mut gsi = vec![b' '; GSI_LEN];
        write_ascii(&mut gsi[0..3], "850"); // CPN: Latin code page
        let dfc = if fps.nominal_int() >= 30 { "STL30.01" } else { "STL25.01" };
        write_ascii(&mut gsi[3..11], dfc);
        gsi[11] = b'0'; // DSC: Open subtitling
        write_ascii(&mut gsi[12..14], "00"); // CCT: ISO 6937-2 Latin
        let lang = sub.metadata.get("language").map(String::as_str).unwrap_or("09"); // 09 = English
        write_ascii(&mut gsi[14..16], lang);
        let title = sub.metadata.get("title").map(String::as_str).unwrap_or("subcore export");
        write_ascii(&mut gsi[16..48], title);
        write_ascii(&mut gsi[224..225], "1"); // TCS: timecode intended for use
        write_ascii(&mut gsi[225..233], "00000000"); // TCP: start of programme
        write_ascii(&mut gsi[233..241], "00000000"); // TCF: first subtitle cue
        write_ascii(&mut gsi[241..246], &format!("{total_blocks:05}")); // TNB: total TTI blocks
        write_ascii(&mut gsi[246..251], &format!("{:05}", sub.cues.len())); // TNS: total subtitles
        write_ascii(&mut gsi[251..254], "001"); // TNG: total subtitle groups
        write_ascii(&mut gsi[254..256], "40"); // MNC: max displayable chars per row
        write_ascii(&mut gsi[256..258], "23"); // MNR: max displayable rows
        out.extend_from_slice(&gsi);

        // Emit 128-byte TTI blocks (chaining EBN = 0, 1, ..., 0xFF for long cues).
        for (idx, cue, chunks) in encoded_blocks {
            let jc = cue
                .extra
                .get("jc")
                .and_then(|s| s.parse::<u8>().ok())
                .unwrap_or(2);
            let last_ci = chunks.len() - 1;
            for (ci, chunk) in chunks.iter().enumerate() {
                let mut tti = [0u8; TTI_LEN];
                tti[0] = 0x00; // SGN: group number
                let sn = (idx + 1) as u16;
                tti[1] = (sn & 0xFF) as u8;
                tti[2] = (sn >> 8) as u8;
                tti[3] = if ci == last_ci { 0xFF } else { ci as u8 };
                tti[4] = 0x00; // CS: cumulative status
                encode_stl_timecode(cue.start, fps, &mut tti[5..9]);
                encode_stl_timecode(cue.end, fps, &mut tti[9..13]);
                tti[13] = 22; // VP: vertical position (near bottom)
                tti[14] = jc; // JC: preserved justification code (default 2 = center)
                tti[15] = 0; // CF: subtitle text

                tti[TTI_TEXT_OFFSET..TTI_TEXT_OFFSET + chunk.len()].copy_from_slice(chunk);
                for slot in &mut tti[TTI_TEXT_OFFSET + chunk.len()..] {
                    *slot = 0x8F; // Unused space padding per Tech 3264
                }
                out.extend_from_slice(&tti);
            }
        }

        Ok(out)
    }

    fn parse(
        &self,
        _text: &str,
        _fps: Option<FrameRate>,
        _warnings: &mut Vec<ParseWarning>,
    ) -> Result<Subtitle> {
        Err(SubError::ParseError {
            format: "ebu-stl".into(),
            line: None,
            message: "EBU STL is binary; use parse_raw_bytes / parse_bytes".into(),
        })
    }

    fn format(&self, _sub: &Subtitle, _fps: Option<FrameRate>) -> Result<String> {
        Err(SubError::UnsupportedFormat(
            "EBU STL is binary; use format_raw_bytes / save_bytes".into(),
        ))
    }
}

fn write_ascii(dst: &mut [u8], s: &str) {
    let bytes = s.as_bytes();
    let n = bytes.len().min(dst.len());
    dst[..n].copy_from_slice(&bytes[..n]);
}

fn decode_stl_timecode(bytes: &[u8], fps: FrameRate) -> Timestamp {
    let h = bytes[0] as i64;
    let m = bytes[1] as i64;
    let s = bytes[2] as i64;
    let f = bytes[3] as i64;
    let nominal = fps.nominal_int() as i64;
    let total_frames = ((h * 3600 + m * 60 + s) * nominal) + f;
    Timestamp::from_frame(total_frames, fps)
}

fn encode_stl_timecode(ts: Timestamp, fps: FrameRate, out: &mut [u8]) {
    let frames = ts.to_frame(fps).max(0) as u64;
    let nominal = fps.nominal_int();
    let ff = frames % nominal;
    let s = (frames / nominal) % 60;
    let m = (frames / (nominal * 60)) % 60;
    let h = (frames / (nominal * 3600)).min(23);
    out[0] = h as u8;
    out[1] = m as u8;
    out[2] = s as u8;
    out[3] = ff as u8;
}

fn decode_stl_text(bytes: &[u8]) -> String {
    let mut out = String::new();
    let mut italic = false;
    for &b in bytes {
        match b {
            0x8F => break, // terminator / padding
            0x8A => out.push('\n'),
            0x80 => {
                if !italic {
                    out.push_str("<i>");
                    italic = true;
                }
            }
            0x81 => {
                if italic {
                    out.push_str("</i>");
                    italic = false;
                }
            }
            0x82..=0x85 | 0x00..=0x1F => {} // teletext box / underline / control bytes
            0x20..=0x7E => out.push(b as char),
            0xA0..=0xFF => out.push(b as char),
            _ => {}
        }
    }
    if italic {
        out.push_str("</i>");
    }
    out
}

fn encode_stl_text(text: &str) -> Vec<u8> {
    let rt = crate::richtext::RichText::parse(text);
    let mut out = Vec::new();
    for span in &rt.spans {
        if span.style.italic {
            out.push(0x80);
        }
        for ch in span.text.chars() {
            if ch == '\n' {
                out.push(0x8A);
            } else if (ch as u32) >= 0x20 && (ch as u32) <= 0xFF {
                out.push(ch as u8);
            } else {
                out.push(b'?');
            }
        }
        if span.style.italic {
            out.push(0x81);
        }
    }
    out
}
