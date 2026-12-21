//! TMPlayer (`.txt`) subtitle codec (`HH:MM:SS:line1|line2`).

use super::SubtitleFormat;
use crate::error::{ParseWarning, Result};
use crate::model::{Cue, Subtitle};
use crate::time::{FrameRate, Timestamp};

/// TMPlayer (`.txt`) format codec.
pub struct TmPlayerFormat;

impl SubtitleFormat for TmPlayerFormat {
    fn id(&self) -> &'static str {
        "tmplayer"
    }

    fn name(&self) -> &'static str {
        "TMPlayer"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["txt"]
    }

    fn detect(&self, text: &str) -> u8 {
        let hits = text
            .lines()
            .take(40)
            .filter(|l| parse_tmplayer_line(l.trim()).is_some())
            .count();
        if hits >= 2 {
            84
        } else if hits == 1 {
            60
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
        for line in text.split('\n') {
            if let Some((start, body)) = parse_tmplayer_line(line.trim()) {
                sub.cues.push(Cue::new(
                    sub.cues.len() + 1,
                    start,
                    start + Timestamp::from_millis(3000),
                    body.replace('|', "\n"),
                ));
            }
        }
        // Compute end times from subsequent cue start when earlier.
        for i in 0..sub.cues.len() {
            if i + 1 < sub.cues.len() {
                let next_start = sub.cues[i + 1].start;
                if next_start > sub.cues[i].start {
                    sub.cues[i].end = sub.cues[i].end.min(next_start);
                }
            }
        }
        Ok(sub)
    }

    fn format(&self, sub: &Subtitle, _fps: Option<FrameRate>) -> Result<String> {
        let mut out = String::new();
        for cue in &sub.cues {
            out.push_str(&format!(
                "{}:{}\n",
                cue.start.format_tmplayer(),
                cue.text.replace('\n', "|")
            ));
        }
        Ok(out)
    }
}

fn parse_tmplayer_line(line: &str) -> Option<(Timestamp, &str)> {
    if line.len() < 9 {
        return None;
    }
    let bytes = line.as_bytes();
    if bytes[2] != b':' || bytes[5] != b':' || !matches!(bytes[8], b':' | b'=') {
        return None;
    }
    if !bytes[0..2].iter().all(u8::is_ascii_digit)
        || !bytes[3..5].iter().all(u8::is_ascii_digit)
        || !bytes[6..8].iter().all(u8::is_ascii_digit)
    {
        return None;
    }
    let ts = Timestamp::parse_any(&line[..8]).ok()?;
    Some((ts, &line[9..]))
}
