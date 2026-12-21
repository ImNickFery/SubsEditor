//! MPL2 (`.txt`) decisecond subtitle codec (`[start][end]line1|line2`).

use super::SubtitleFormat;
use crate::error::{ParseWarning, Result};
use crate::model::{Cue, Subtitle};
use crate::time::{FrameRate, Timestamp};

/// MPL2 (`.txt`) codec.
pub struct Mpl2Format;

impl SubtitleFormat for Mpl2Format {
    fn id(&self) -> &'static str {
        "mpl2"
    }

    fn name(&self) -> &'static str {
        "MPL2"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["txt"]
    }

    fn detect(&self, text: &str) -> u8 {
        let hits = text
            .lines()
            .take(40)
            .filter(|l| parse_mpl2_line(l.trim()).is_some())
            .count();
        if hits >= 2 {
            88
        } else if hits == 1 {
            65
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
            if let Some((s, e, body)) = parse_mpl2_line(line.trim()) {
                let converted: Vec<String> = body
                    .split('|')
                    .map(|l| {
                        if let Some(rest) = l.strip_prefix('/') {
                            format!("<i>{rest}</i>")
                        } else {
                            l.to_string()
                        }
                    })
                    .collect();
                sub.cues.push(Cue::new(
                    sub.cues.len() + 1,
                    Timestamp::from_decis(s),
                    Timestamp::from_decis(e),
                    converted.join("\n"),
                ));
            }
        }
        Ok(sub)
    }

    fn format(&self, sub: &Subtitle, _fps: Option<FrameRate>) -> Result<String> {
        let mut out = String::new();
        for cue in &sub.cues {
            let s = cue.start.as_decis_rounded().max(0);
            let e = cue.end.as_decis_rounded().max(s);
            let body: Vec<String> = cue
                .text
                .split('\n')
                .map(|l| {
                    if let Some(inner) = l.strip_prefix("<i>").and_then(|x| x.strip_suffix("</i>")) {
                        format!("/{inner}")
                    } else {
                        l.to_string()
                    }
                })
                .collect();
            out.push_str(&format!("[{s}][{e}]{}\n", body.join("|")));
        }
        Ok(out)
    }
}

fn parse_mpl2_line(line: &str) -> Option<(i64, i64, &str)> {
    let rest = line.strip_prefix('[')?;
    let end1 = rest.find(']')?;
    let s: i64 = rest[..end1].trim().parse().ok()?;
    let after1 = rest[end1 + 1..].strip_prefix('[')?;
    let end2 = after1.find(']')?;
    let e: i64 = after1[..end2].trim().parse().ok()?;
    Some((s, e, &after1[end2 + 1..]))
}
