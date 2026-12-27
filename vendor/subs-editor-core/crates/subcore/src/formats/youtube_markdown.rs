//! YouTube Transcript Markdown (`.md`) subtitle codec.
//!
//! Supports common Markdown transcript layouts:
//! - `**0:00** Hello world` or `**01:02:03** Hello world`
//! - `- [01:23] Hello world` or `[01:23] Hello world`

use super::SubtitleFormat;
use crate::error::{ParseWarning, Result};
use crate::model::{Cue, Subtitle};
use crate::time::{FrameRate, Timestamp};

/// YouTube Transcript Markdown format codec.
pub struct YouTubeMarkdownFormat;

impl SubtitleFormat for YouTubeMarkdownFormat {
    fn id(&self) -> &'static str {
        "youtube-markdown"
    }

    fn name(&self) -> &'static str {
        "YouTube Transcript Markdown"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["md"]
    }

    fn detect(&self, text: &str) -> u8 {
        let mut hits = 0usize;
        for line in text.lines().take(40) {
            if parse_yt_md_line(line.trim()).is_some() {
                hits += 1;
            }
        }
        if hits >= 2 {
            86
        } else if hits == 1 {
            55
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
        let mut entries: Vec<(Timestamp, String)> = Vec::new();

        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() {
                continue;
            }
            if let Some((ts, body)) = parse_yt_md_line(line) {
                entries.push((ts, body.to_string()));
            } else if let Some(last) = entries.last_mut()
                && !line.starts_with('#')
            {
                if !last.1.is_empty() {
                    last.1.push('\n');
                }
                last.1.push_str(line);
            }
        }

        for i in 0..entries.len() {
            let start = entries[i].0;
            let end = entries
                .get(i + 1)
                .map(|n| n.0)
                .filter(|&e| e > start)
                .unwrap_or(start + Timestamp::from_millis(3000));
            sub.cues
                .push(Cue::new(i + 1, start, end, entries[i].1.clone()));
        }

        Ok(sub)
    }

    fn format(&self, sub: &Subtitle, _fps: Option<FrameRate>) -> Result<String> {
        let mut out = String::new();
        for cue in &sub.cues {
            let (_, h, m, s, _) = cue.start.to_hms_ms();
            let body = cue.text.replace('\n', " ");
            if h > 0 {
                out.push_str(&format!("**{h}:{m:02}:{s:02}** {body}\n"));
            } else {
                out.push_str(&format!("**{m}:{s:02}** {body}\n"));
            }
        }
        Ok(out)
    }
}

fn parse_yt_md_line(line: &str) -> Option<(Timestamp, &str)> {
    // Pattern 1: **0:00** text
    if let Some(rest) = line.strip_prefix("**")
        && let Some(end) = rest.find("**")
    {
        let ts = parse_mm_ss_or_hh_mm_ss(rest[..end].trim())?;
        return Some((ts, rest[end + 2..].trim()));
    }
    // Pattern 2: - [0:00] text or [0:00] text
    let after_bullet = line
        .strip_prefix("- ")
        .or_else(|| line.strip_prefix("* "))
        .unwrap_or(line);
    if let Some(rest) = after_bullet.strip_prefix('[')
        && let Some(end) = rest.find(']')
    {
        let ts = parse_mm_ss_or_hh_mm_ss(rest[..end].trim())?;
        let mut body = rest[end + 1..].trim();
        if let Some(after_dash) = body.strip_prefix('-').or_else(|| body.strip_prefix(':')) {
            body = after_dash.trim();
        }
        return Some((ts, body));
    }
    None
}

fn parse_mm_ss_or_hh_mm_ss(s: &str) -> Option<Timestamp> {
    let parts: Vec<&str> = s.split(':').collect();
    let total_secs: u64 = match parts.as_slice() {
        [m_s, sec_s] => {
            let m: u64 = m_s.parse().ok()?;
            let sec: u64 = sec_s.parse().ok()?;
            if sec >= 60 {
                return None;
            }
            m.checked_mul(60)?.checked_add(sec)?
        }
        [h_s, m_s, sec_s] => {
            let h: u64 = h_s.parse().ok()?;
            let m: u64 = m_s.parse().ok()?;
            let sec: u64 = sec_s.parse().ok()?;
            if m >= 60 || sec >= 60 {
                return None;
            }
            h.checked_mul(3600)?
                .checked_add(m.checked_mul(60)?)?
                .checked_add(sec)?
        }
        _ => return None,
    };
    let ms = i64::try_from(total_secs.checked_mul(1000)?).ok()?;
    Some(Timestamp::from_millis(ms))
}
