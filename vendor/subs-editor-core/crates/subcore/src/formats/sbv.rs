//! YouTube SBV (`.sbv`) subtitle codec (`H:MM:SS.mmm,H:MM:SS.mmm`).

use super::SubtitleFormat;
use crate::error::{ParseWarning, Result, WarningSeverity};
use crate::model::{Cue, Subtitle};
use crate::time::{FrameRate, Timestamp};

/// YouTube SBV (`.sbv`) format codec.
pub struct SbvFormat;

impl SubtitleFormat for SbvFormat {
    fn id(&self) -> &'static str {
        "sbv"
    }

    fn name(&self) -> &'static str {
        "YouTube SBV"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["sbv"]
    }

    fn detect(&self, text: &str) -> u8 {
        let hits = text
            .lines()
            .take(40)
            .filter(|l| parse_sbv_timing(l.trim()).is_some())
            .count();
        if hits >= 2 {
            94
        } else if hits == 1 {
            82
        } else {
            0
        }
    }

    fn parse(
        &self,
        text: &str,
        _fps: Option<FrameRate>,
        warnings: &mut Vec<ParseWarning>,
    ) -> Result<Subtitle> {
        let mut sub = Subtitle::new();
        let lines: Vec<&str> = text.split('\n').collect();
        let mut i = 0;

        while i < lines.len() {
            while i < lines.len() && lines[i].trim().is_empty() {
                i += 1;
            }
            if i >= lines.len() {
                break;
            }

            let line = lines[i].trim();
            if let Some((start, end)) = parse_sbv_timing(line) {
                i += 1;
                let mut body = Vec::new();
                while i < lines.len() && !lines[i].trim().is_empty() {
                    if parse_sbv_timing(lines[i].trim()).is_some() {
                        warnings.push(ParseWarning::new(
                            Some(i + 1),
                            WarningSeverity::Warning,
                            "sbv.missing_blank_line",
                            "Missing blank line between SBV cues",
                        ));
                        break;
                    }
                    body.push(lines[i]);
                    i += 1;
                }
                sub.cues.push(Cue::new(sub.cues.len() + 1, start, end, body.join("\n")));
            } else {
                warnings.push(ParseWarning::new(
                    Some(i + 1),
                    WarningSeverity::Warning,
                    "sbv.skipped_line",
                    format!("Skipped unexpected line: {line}"),
                ));
                i += 1;
            }
        }

        Ok(sub)
    }

    fn format(&self, sub: &Subtitle, _fps: Option<FrameRate>) -> Result<String> {
        let mut out = String::new();
        for (idx, cue) in sub.cues.iter().enumerate() {
            if idx > 0 {
                out.push('\n');
            }
            out.push_str(&format!(
                "{},{}\n{}\n",
                format_sbv_time(cue.start),
                format_sbv_time(cue.end),
                cue.text
            ));
        }
        Ok(out)
    }
}

fn parse_sbv_timing(line: &str) -> Option<(Timestamp, Timestamp)> {
    let (a, b) = line.split_once(',')?;
    let a = a.trim();
    let b = b.trim();
    // SBV uses 3-digit millis with '.' (`H:MM:SS.mmm,H:MM:SS.mmm`), distinct from SubViewer 2.0's 2-digit centiseconds.
    let (_, a_frac) = a.rsplit_once('.')?;
    let (_, b_frac) = b.rsplit_once('.')?;
    if a_frac.len() != 3
        || b_frac.len() != 3
        || !a_frac.bytes().all(|c| c.is_ascii_digit())
        || !b_frac.bytes().all(|c| c.is_ascii_digit())
        || !a.contains(':')
        || !b.contains(':')
    {
        return None;
    }
    let start = Timestamp::parse_any(a).ok()?;
    let end = Timestamp::parse_any(b).ok()?;
    Some((start, end))
}

fn format_sbv_time(ts: Timestamp) -> String {
    let (neg, h, m, s, ms) = ts.to_hms_ms();
    let sign = if neg { "-" } else { "" };
    format!("{sign}{h}:{m:02}:{s:02}.{ms:03}")
}
