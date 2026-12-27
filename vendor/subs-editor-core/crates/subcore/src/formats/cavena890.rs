//! Cavena 890 (`.890`) binary broadcast subtitle codec.
//!
//! Layout:
//! - Exact **128-byte header block** (magic `CAVENA890` + title + language)
//! - Followed by **N × 128-byte record blocks**:
//!   - `[0..2]` cue number (u16 BE)
//!   - `[2..6]` start frame (u32 BE)
//!   - `[6..10]` end frame (u32 BE)
//!   - `[10]` alignment / justification
//!   - `[11..128]` text payload (`0x7F` newline, `0x88`/`0x98` italic on/off, `0x00` padding)

use super::{SaveOptions, SubtitleFormat};
use crate::error::{ParseWarning, Result, SubError};
use crate::model::{Cue, Subtitle};
use crate::time::{FrameRate, Timestamp};

const BLOCK_LEN: usize = 128;
const TEXT_OFFSET: usize = 11;
const TEXT_LEN: usize = BLOCK_LEN - TEXT_OFFSET;
const MAGIC: &[u8; 9] = b"CAVENA890";

/// Cavena 890 (`.890`) binary broadcast codec.
pub struct Cavena890Format;

impl SubtitleFormat for Cavena890Format {
    fn id(&self) -> &'static str {
        "cavena890"
    }

    fn name(&self) -> &'static str {
        "Cavena 890"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["890"]
    }

    fn is_binary(&self) -> bool {
        true
    }

    fn detect_bytes(&self, bytes: &[u8]) -> u8 {
        if bytes.len() >= BLOCK_LEN * 2
            && bytes.len().is_multiple_of(BLOCK_LEN)
            && &bytes[0..9] == MAGIC
        {
            100
        } else {
            0
        }
    }

    fn detect(&self, _text: &str) -> u8 {
        0
    }

    fn parse_raw_bytes(
        &self,
        bytes: &[u8],
        fps_opt: Option<FrameRate>,
        _warnings: &mut Vec<ParseWarning>,
    ) -> Result<Subtitle> {
        if bytes.len() < BLOCK_LEN {
            return Err(SubError::ParseError {
                format: "cavena890".into(),
                line: None,
                message: "file shorter than 128-byte header".into(),
            });
        }
        let header_fps = match bytes[10] {
            24 => Some(FrameRate::FPS_24),
            25 => Some(FrameRate::FPS_25),
            30 => Some(FrameRate::FPS_30),
            50 => Some(FrameRate::FPS_50),
            60 => Some(FrameRate::FPS_60),
            _ => None,
        };
        let fps = fps_opt.or(header_fps).unwrap_or(FrameRate::FPS_25);
        let mut sub = Subtitle::new();
        sub.frame_rate = Some(fps);

        let title = String::from_utf8_lossy(&bytes[16..64]).trim_matches(['\0', ' ']).to_string();
        if !title.is_empty() {
            sub.metadata.insert("title".into(), title);
        }

        for blk in bytes[BLOCK_LEN..].as_chunks::<BLOCK_LEN>().0 {
            let start_f = u32::from_be_bytes([blk[2], blk[3], blk[4], blk[5]]) as i64;
            let end_f = u32::from_be_bytes([blk[6], blk[7], blk[8], blk[9]]) as i64;
            let text = decode_cavena_text(&blk[TEXT_OFFSET..]);
            if !text.trim().is_empty() {
                sub.cues.push(Cue::new(
                    sub.cues.len() + 1,
                    Timestamp::from_frame(start_f, fps),
                    Timestamp::from_frame(end_f, fps),
                    text,
                ));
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
        let mut out = Vec::with_capacity(BLOCK_LEN * (1 + sub.cues.len()));

        let mut hdr = [0u8; BLOCK_LEN];
        hdr[0..9].copy_from_slice(MAGIC);
        hdr[10] = fps.nominal_int() as u8;
        let title = sub.metadata.get("title").map(String::as_str).unwrap_or("");
        let tb = title.as_bytes();
        let tn = tb.len().min(48);
        hdr[16..16 + tn].copy_from_slice(&tb[..tn]);
        out.extend_from_slice(&hdr);

        for (idx, cue) in sub.cues.iter().enumerate() {
            let mut blk = [0u8; BLOCK_LEN];
            blk[0..2].copy_from_slice(&((idx + 1) as u16).to_be_bytes());
            let sf = cue.start.to_frame(fps).max(0) as u32;
            let ef = cue.end.to_frame(fps).max(sf as i64) as u32;
            blk[2..6].copy_from_slice(&sf.to_be_bytes());
            blk[6..10].copy_from_slice(&ef.to_be_bytes());
            blk[10] = 0x02; // center alignment
            let enc = encode_cavena_text(&cue.text);
            let n = enc.len().min(TEXT_LEN);
            blk[TEXT_OFFSET..TEXT_OFFSET + n].copy_from_slice(&enc[..n]);
            out.extend_from_slice(&blk);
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
            format: "cavena890".into(),
            line: None,
            message: "Cavena 890 is binary; use parse_raw_bytes / parse_bytes".into(),
        })
    }

    fn format(&self, _sub: &Subtitle, _fps: Option<FrameRate>) -> Result<String> {
        Err(SubError::UnsupportedFormat(
            "Cavena 890 is binary; use format_raw_bytes / save_bytes".into(),
        ))
    }
}

fn decode_cavena_text(bytes: &[u8]) -> String {
    let mut out = String::new();
    let mut italic = false;
    for &b in bytes {
        match b {
            0x00 => break,
            0x7F => out.push('\n'),
            0x88 => {
                if !italic {
                    out.push_str("<i>");
                    italic = true;
                }
            }
            0x98 => {
                if italic {
                    out.push_str("</i>");
                    italic = false;
                }
            }
            0x20..=0x7E | 0xA0..=0xFF => out.push(b as char),
            _ => {}
        }
    }
    if italic {
        out.push_str("</i>");
    }
    out
}

fn encode_cavena_text(text: &str) -> Vec<u8> {
    let rt = crate::richtext::RichText::parse(text);
    let mut out = Vec::new();
    for span in &rt.spans {
        if span.style.italic {
            out.push(0x88);
        }
        for ch in span.text.chars() {
            if ch == '\n' {
                out.push(0x7F);
            } else if (ch as u32) >= 0x20 && (ch as u32) <= 0xFF {
                out.push(ch as u8);
            } else {
                out.push(b'?');
            }
        }
        if span.style.italic {
            out.push(0x98);
        }
    }
    out
}
