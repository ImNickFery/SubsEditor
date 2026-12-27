//! SubViewer 2.0 (`.sub`) codec.

use super::SubtitleFormat;
use crate::error::{ParseWarning, Result};
use crate::model::{Cue, Subtitle};
use crate::time::{FrameRate, Timestamp};

/// SubViewer 2.0 (`.sub`) format codec.
pub struct SubViewerFormat;

impl SubtitleFormat for SubViewerFormat {
    fn id(&self) -> &'static str {
        "subviewer"
    }

    fn name(&self) -> &'static str {
        "SubViewer 2.0"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["sub"]
    }

    fn detect(&self, text: &str) -> u8 {
        if text.contains("[INFORMATION]") && text.contains("[SUBTITLE]") {
            98
        } else if text.lines().take(30).any(is_subviewer_timing) {
            82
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
        let lines: Vec<&str> = text.split('\n').collect();
        let mut i = 0;

        while i < lines.len() {
            let line = lines[i].trim();
            if let Some(rest) = line.strip_prefix('[') {
                if let Some((k, v)) = rest.split_once(']') {
                    let key = k.trim();
                    let val = v.trim();
                    if !key.is_empty() && !val.is_empty() {
                        sub.metadata.insert(key.to_string(), val.to_string());
                    }
                }
                i += 1;
                continue;
            }
            if is_subviewer_timing(line)
                && let Some((a, b)) = line.split_once(',')
                && let (Ok(start), Ok(end)) = (Timestamp::parse_any(a), Timestamp::parse_any(b))
            {
                i += 1;
                let mut body = Vec::new();
                while i < lines.len() && !lines[i].trim().is_empty() {
                    body.push(lines[i].replace("[br]", "\n").replace("[BR]", "\n"));
                    i += 1;
                }
                sub.cues.push(Cue::new(sub.cues.len() + 1, start, end, body.join("\n")));
                continue;
            }
            i += 1;
        }

        Ok(sub)
    }

    fn format(&self, sub: &Subtitle, _fps: Option<FrameRate>) -> Result<String> {
        let mut out = String::from(
            "[INFORMATION]\n\
             [TITLE]\n\
             [AUTHOR]\n\
             [SOURCE]\n\
             [FILEPATH]\n\
             [DELAY]0\n\
             [COMMENT]\n\
             [END INFORMATION]\n\
             [SUBTITLE]\n\
             [COLF]&HFFFFFF,[STYLE]bd,[SIZE]18,[FONT]Arial\n",
        );

        for cue in &sub.cues {
            out.push_str(&format!(
                "{},{}\n{}\n\n",
                cue.start.format_subviewer(),
                cue.end.format_subviewer(),
                cue.text.replace('\n', "[br]")
            ));
        }

        Ok(out)
    }
}

fn is_subviewer_timing(line: &str) -> bool {
    let Some((a, b)) = line.split_once(',') else {
        return false;
    };
    a.trim().len() >= 10
        && b.trim().len() >= 10
        && a.contains(':')
        && b.contains(':')
        && a.contains('.')
        && b.contains('.')
        && Timestamp::parse_any(a.trim()).is_ok()
        && Timestamp::parse_any(b.trim()).is_ok()
}
