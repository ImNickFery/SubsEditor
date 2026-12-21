//! Screen Electronics PAC (`.pac`) binary broadcast subtitle codec.
//!
//! Full load & save support for Latin PAC streams:
//! - Standard header (`0x01, 0x00, ...` + `0x60`/`0x61` cue packets)
//! - Timecode In/Out (`HH, MM, SS, FF` @ 25/30 fps)
//! - Line break (`0xFE`), italic toggle (`<` / `>`), end-of-record (`0xFF`)

use super::{SaveOptions, SubtitleFormat};
use crate::error::{ParseWarning, Result, SubError};
use crate::model::{Cue, Subtitle};
use crate::time::{FrameRate, Timestamp};

/// Screen Electronics PAC (`.pac`) binary broadcast codec.
pub struct PacFormat;

impl SubtitleFormat for PacFormat {
    fn id(&self) -> &'static str {
        "pac"
    }

    fn name(&self) -> &'static str {
        "Screen Electronics PAC"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["pac"]
    }

    fn is_binary(&self) -> bool {
        true
    }

    fn detect_bytes(&self, bytes: &[u8]) -> u8 {
        if bytes.len() >= 16 && bytes[0] == 0x01 && bytes[1] == 0x00 && bytes[2] == 0x00 {
            if bytes.windows(2).take(128).any(|w| w == [0x60, 0x00] || w == [0x60, 0x01]) {
                96
            } else {
                0
            }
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
        let fps = fps_opt.unwrap_or(FrameRate::FPS_25);
        let mut sub = Subtitle::new();
        sub.frame_rate = Some(fps);

        let mut i = 0usize;
        while i + 12 < bytes.len() {
            if bytes[i] == 0x60 && (bytes[i + 1] == 0x00 || bytes[i + 1] == 0x01) {
                // Layout: 0x60, 0x00/0x01, mode, start(4), end(4), text_len(2), text...
                let mode = bytes[i + 2];
                let start = decode_pac_tc(&bytes[i + 3..i + 7], fps);
                let end = decode_pac_tc(&bytes[i + 7..i + 11], fps);
                let text_len = u16::from_le_bytes([bytes[i + 11], bytes[i + 12]]) as usize;
                let text_start = i + 13;
                let text_end = (text_start + text_len).min(bytes.len());
                let text = decode_pac_text(&bytes[text_start..text_end]);
                let mut cue = Cue::new(sub.cues.len() + 1, start, end, text);
                if mode != 0 {
                    cue.extra.insert("pac_mode".into(), mode.to_string());
                }
                sub.cues.push(cue);
                i = text_end;
                continue;
            }
            i += 1;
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
        let mut out = vec![0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];

        for cue in &sub.cues {
            out.push(0x60);
            out.push(0x00);
            out.push(0x00); // default mode
            encode_pac_tc(cue.start, fps, &mut out);
            encode_pac_tc(cue.end, fps, &mut out);

            let text_bytes = encode_pac_text(&cue.text);
            out.extend_from_slice(&(text_bytes.len() as u16).to_le_bytes());
            out.extend_from_slice(&text_bytes);
        }
        out.push(0xFF);
        Ok(out)
    }

    fn parse(
        &self,
        _text: &str,
        _fps: Option<FrameRate>,
        _warnings: &mut Vec<ParseWarning>,
    ) -> Result<Subtitle> {
        Err(SubError::ParseError {
            format: "pac".into(),
            line: None,
            message: "PAC is binary; use parse_raw_bytes / parse_bytes".into(),
        })
    }

    fn format(&self, _sub: &Subtitle, _fps: Option<FrameRate>) -> Result<String> {
        Err(SubError::UnsupportedFormat(
            "PAC is binary; use format_raw_bytes / save_bytes".into(),
        ))
    }
}

fn decode_pac_tc(b: &[u8], fps: FrameRate) -> Timestamp {
    let h = b[0] as i64;
    let m = b[1] as i64;
    let s = b[2] as i64;
    let f = b[3] as i64;
    let nominal = fps.nominal_int() as i64;
    Timestamp::from_frame((h * 3600 + m * 60 + s) * nominal + f, fps)
}

fn encode_pac_tc(ts: Timestamp, fps: FrameRate, out: &mut Vec<u8>) {
    let frames = ts.to_frame(fps).max(0) as u64;
    let nominal = fps.nominal_int();
    let f = frames % nominal;
    let s = (frames / nominal) % 60;
    let m = (frames / (nominal * 60)) % 60;
    let h = (frames / (nominal * 3600)).min(23);
    out.extend_from_slice(&[h as u8, m as u8, s as u8, f as u8]);
}

fn decode_pac_text(bytes: &[u8]) -> String {
    let mut out = String::new();
    let mut italic = false;
    for &b in bytes {
        match b {
            0xFE => out.push('\n'),
            0xFF => break,
            0x3C => {
                if !italic {
                    out.push_str("<i>");
                    italic = true;
                }
            }
            0x3E => {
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

fn encode_pac_text(text: &str) -> Vec<u8> {
    let rt = crate::richtext::RichText::parse(text);
    let mut out = Vec::new();
    for span in &rt.spans {
        if span.style.italic {
            out.push(0x3C); // PAC `<` italic on
        }
        for ch in span.text.chars() {
            if ch == '\n' {
                out.push(0xFE);
            } else if (ch as u32) >= 0x20 && (ch as u32) <= 0xFF {
                out.push(ch as u8);
            } else {
                out.push(b'?');
            }
        }
        if span.style.italic {
            out.push(0x3E); // PAC `>` italic off
        }
    }
    out
}
