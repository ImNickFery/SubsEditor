//! Plain text (`.txt`) export and blank-line-delimited import codec.

use super::SubtitleFormat;
use crate::error::{ParseWarning, Result};
use crate::model::{Cue, Subtitle};
use crate::time::{FrameRate, Timestamp};

/// Plain text codec.
pub struct PlainTextFormat;

impl SubtitleFormat for PlainTextFormat {
    fn id(&self) -> &'static str {
        "txt"
    }

    fn name(&self) -> &'static str {
        "Plain Text"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["txt"]
    }

    fn detect(&self, _text: &str) -> u8 {
        // Never beat structured subtitle formats in auto-detection.
        1
    }

    fn parse(
        &self,
        text: &str,
        _fps: Option<FrameRate>,
        _warnings: &mut Vec<ParseWarning>,
    ) -> Result<Subtitle> {
        let mut sub = Subtitle::new();
        let mut cursor = Timestamp::ZERO;
        for block in text.split("\n\n") {
            let trimmed = block.trim();
            if trimmed.is_empty() {
                continue;
            }
            let chars = crate::rtl::visible_char_count(trimmed).max(1);
            let dur_ms = ((chars as i64) * 65).clamp(1500, 6000);
            let end = cursor + Timestamp::from_millis(dur_ms);
            sub.cues.push(Cue::new(sub.cues.len() + 1, cursor, end, trimmed));
            cursor = end + Timestamp::from_millis(200);
        }
        Ok(sub)
    }

    fn format(&self, sub: &Subtitle, _fps: Option<FrameRate>) -> Result<String> {
        let mut out = String::new();
        for (i, cue) in sub.cues.iter().enumerate() {
            if i > 0 {
                out.push('\n');
            }
            out.push_str(&cue.plain_text());
            out.push('\n');
        }
        Ok(out)
    }
}
