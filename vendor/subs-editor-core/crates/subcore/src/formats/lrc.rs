//! LRC synchronized lyrics (`.lrc`) codec.

use super::SubtitleFormat;
use crate::error::{ParseWarning, Result};
use crate::model::{Cue, Subtitle};
use crate::time::{FrameRate, Timestamp};

/// LRC synchronized lyrics format codec.
pub struct LrcFormat;

impl SubtitleFormat for LrcFormat {
    fn id(&self) -> &'static str {
        "lrc"
    }

    fn name(&self) -> &'static str {
        "LRC Lyrics"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["lrc"]
    }

    fn detect(&self, text: &str) -> u8 {
        let mut hits = 0u32;
        for line in text.lines().take(50) {
            let t = line.trim();
            if t.starts_with('[')
                && let Some(end) = t.find(']')
                && let Some(tag) = t.get(1..end)
                && tag.contains(':')
                && Timestamp::parse_any(tag).is_ok()
            {
                hits += 1;
            }
        }
        if hits >= 2 {
            90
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
        let mut offset_ms: i64 = 0;

        // First pass: capture `[offset:ms]` regardless of where it appears in the file.
        for line in text.split('\n') {
            let t = line.trim();
            if let Some(inner) = t.strip_prefix("[offset:").and_then(|r| r.strip_suffix(']'))
                && let Ok(ms) = inner.trim().parse::<i64>()
            {
                offset_ms = ms;
            }
        }

        for line in text.split('\n') {
            let mut rest = line.trim();
            if rest.is_empty() {
                continue;
            }
            let mut timestamps = Vec::new();
            while let Some(after_open) = rest.strip_prefix('[') {
                let Some(close) = after_open.find(']') else {
                    break;
                };
                let tag = &after_open[..close];
                if let Ok(ts) = Timestamp::parse_any(tag) {
                    timestamps.push(ts);
                    rest = &after_open[close + 1..];
                } else if let Some((k, v)) = tag.split_once(':') {
                    let key = k.trim().to_ascii_lowercase();
                    let val = v.trim();
                    sub.metadata.insert(key, val.to_string());
                    rest = "";
                    break;
                } else {
                    break;
                }
            }
            if !timestamps.is_empty() {
                let lyric = strip_enhanced_word_tags(rest.trim());
                for ts in timestamps {
                    let start = (ts + Timestamp::from_millis(offset_ms)).clamp_non_negative();
                    sub.cues.push(Cue::new(
                        sub.cues.len() + 1,
                        start,
                        start + Timestamp::from_millis(4000),
                        lyric.clone(),
                    ));
                }
            }
        }

        sub.sort_by_time();
        for i in 0..sub.cues.len() {
            if i + 1 < sub.cues.len() {
                let next_start = sub.cues[i + 1].start;
                if next_start > sub.cues[i].start {
                    sub.cues[i].end = next_start;
                }
            }
        }
        // Remove empty trailing sentinel lyric lines.
        sub.cues.retain(|c| !c.text.trim().is_empty());
        sub.renumber();
        Ok(sub)
    }

    fn format(&self, sub: &Subtitle, _fps: Option<FrameRate>) -> Result<String> {
        let mut out = String::new();
        for (k, v) in &sub.metadata {
            if matches!(k.as_str(), "ar" | "ti" | "al" | "by" | "length") {
                out.push_str(&format!("[{k}:{v}]\n"));
            }
        }
        for cue in &sub.cues {
            out.push_str(&format!(
                "[{}]{}\n",
                cue.start.format_lrc(),
                cue.text.replace('\n', " ")
            ));
        }
        Ok(out)
    }
}

fn strip_enhanced_word_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    let bytes = s.as_bytes();
    while i < bytes.len() {
        if bytes[i] == b'<'
            && let Some(rel) = s[i..].find('>')
            && Timestamp::parse_any(&s[i + 1..i + rel]).is_ok()
        {
            i += rel + 1;
            continue;
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}
