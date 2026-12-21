//! F4 / f4transkript inline timestamp text format (`.f4`).
//!
//! Uses inline markers of the form `#HH:MM:SS-d#` (where `d` is tenths of a second):
//! ```text
//! First line of transcript #00:00:03-5#
//! Second line continues here #00:00:07-0#
//! ```

use super::SubtitleFormat;
use crate::error::{ParseWarning, Result};
use crate::model::{Cue, Subtitle};
use crate::time::{FrameRate, Timestamp};

/// F4 / f4transkript text format codec.
pub struct F4TextFormat;

impl SubtitleFormat for F4TextFormat {
    fn id(&self) -> &'static str {
        "f4"
    }

    fn name(&self) -> &'static str {
        "F4 Text"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["f4"]
    }

    fn detect(&self, text: &str) -> u8 {
        let mut hits = 0u8;
        let mut pos = 0usize;
        while pos < text.len() && hits < 5 {
            let Some(rel) = text[pos..].find('#') else {
                break;
            };
            let start = pos + rel;
            if let Some(after) = parse_f4_marker_at(&text[start..]) {
                hits += 1;
                pos = start + after.0;
            } else {
                pos = start + 1;
            }
        }
        if hits >= 2 {
            92
        } else if hits == 1 {
            70
        } else {
            0
        }
    }

    fn parse(
        &self,
        text: &str,
        _fps: Option<FrameRate>,
        _warnings: &mut Vec<ParseWarning>,
    ) -> Result<Subtitle> {
        let mut sub = Subtitle::new();
        let mut markers: Vec<(usize, usize, Timestamp)> = Vec::new();
        let mut pos = 0usize;

        while pos < text.len() {
            let Some(rel) = text[pos..].find('#') else {
                break;
            };
            let start = pos + rel;
            if let Some((len, ts)) = parse_f4_marker_at(&text[start..]) {
                markers.push((start, start + len, ts));
                pos = start + len;
            } else {
                pos = start + 1;
            }
        }

        if markers.is_empty() {
            return Ok(sub);
        }

        let mut prev_marker_end = 0usize;
        let mut prev_ts = Timestamp::ZERO;

        for (i, &(m_start, m_end, ts)) in markers.iter().enumerate() {
            let seg = text[prev_marker_end..m_start].trim();
            if !seg.is_empty() {
                let start = if i == 0 { Timestamp::ZERO } else { prev_ts };
                let end = ts.max(start + Timestamp::from_millis(100));
                sub.cues
                    .push(Cue::new(sub.cues.len() + 1, start, end, seg.to_string()));
            }
            prev_marker_end = m_end;
            prev_ts = ts;
        }

        let tail = text[prev_marker_end..].trim();
        if !tail.is_empty() {
            let end = prev_ts + Timestamp::from_millis(3000);
            sub.cues
                .push(Cue::new(sub.cues.len() + 1, prev_ts, end, tail.to_string()));
        }

        Ok(sub)
    }

    fn format(&self, sub: &Subtitle, _fps: Option<FrameRate>) -> Result<String> {
        let mut out = String::new();
        for cue in &sub.cues {
            let body = cue.text.replace('\n', " ");
            let body = body.trim();
            if !body.is_empty() {
                out.push_str(body);
                out.push(' ');
            }
            out.push_str(&format_f4_marker(cue.end));
            out.push('\n');
        }
        Ok(out)
    }
}

/// Attempts to parse `#HH:MM:SS-d#` at the start of `s`. Returns `(byte_len, Timestamp)`.
fn parse_f4_marker_at(s: &str) -> Option<(usize, Timestamp)> {
    let bytes = s.as_bytes();
    // Exact format: `#HH:MM:SS-d#` = 12 bytes
    if bytes.len() < 12 || bytes[0] != b'#' || bytes[11] != b'#' {
        return None;
    }
    if bytes[3] != b':' || bytes[6] != b':' || bytes[9] != b'-' {
        return None;
    }
    let h: i64 = std::str::from_utf8(&bytes[1..3]).ok()?.parse().ok()?;
    let m: i64 = std::str::from_utf8(&bytes[4..6]).ok()?.parse().ok()?;
    let sec: i64 = std::str::from_utf8(&bytes[7..9]).ok()?.parse().ok()?;
    let tenth: i64 = std::str::from_utf8(&bytes[10..11]).ok()?.parse().ok()?;
    if m >= 60 || sec >= 60 {
        return None;
    }
    let ms = ((h * 3600 + m * 60 + sec) * 1000) + tenth * 100;
    Some((12, Timestamp::from_millis(ms)))
}

fn format_f4_marker(ts: Timestamp) -> String {
    let (_, h, m, s, ms) = ts.to_hms_ms();
    let tenth = (ms / 100).min(9);
    format!("#{h:02}:{m:02}:{s:02}-{tenth}#")
}
