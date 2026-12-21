//! MicroDVD (`.sub`) frame-based subtitle codec (`{start}{end}line1|line2`).

use super::SubtitleFormat;
use crate::error::{ParseWarning, Result, WarningSeverity};
use crate::model::{Cue, Subtitle};
use crate::time::{FrameRate, Timestamp};

/// MicroDVD (`.sub`) codec.
pub struct MicroDvdFormat;

impl SubtitleFormat for MicroDvdFormat {
    fn id(&self) -> &'static str {
        "microdvd"
    }

    fn name(&self) -> &'static str {
        "MicroDVD"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["sub"]
    }

    fn is_frame_based(&self) -> bool {
        true
    }

    fn detect(&self, text: &str) -> u8 {
        let mut hits = 0u32;
        for line in text.lines().take(50) {
            let t = line.trim();
            if parse_frame_pair(t).is_some() {
                hits += 1;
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
        fps_opt: Option<FrameRate>,
        warnings: &mut Vec<ParseWarning>,
    ) -> Result<Subtitle> {
        let mut sub = Subtitle::new();
        let mut fps = fps_opt.unwrap_or(FrameRate::FPS_23_976);

        for (idx, raw_line) in text.split('\n').enumerate() {
            let line = raw_line.trim();
            if line.is_empty() {
                continue;
            }
            let Some((sf, ef, rest)) = parse_frame_pair(line) else {
                warnings.push(ParseWarning::new(
                    Some(idx + 1),
                    WarningSeverity::Warning,
                    "microdvd.skipped_line",
                    format!("Invalid MicroDVD line: {line}"),
                ));
                continue;
            };

            // Detect embedded FPS header like `{1}{1}23.976` or `{0}{0}25.000`.
            if sf <= 1
                && ef <= 1
                && sub.cues.is_empty()
                && fps_opt.is_none()
                && let Ok(detected_fps) = FrameRate::parse(rest.trim())
            {
                fps = detected_fps;
                sub.frame_rate = Some(fps);
                continue;
            }

            let start = Timestamp::from_frame(sf, fps);
            let end = Timestamp::from_frame(ef, fps);
            let body = rest.replace('|', "\n");
            let normalized = if body.contains("{y:") || body.contains("{Y:") {
                crate::richtext::RichText::parse(&body).to_srt_html()
            } else {
                body
            };
            sub.cues.push(Cue::new(sub.cues.len() + 1, start, end, normalized));
        }

        sub.frame_rate = Some(fps);
        Ok(sub)
    }

    fn format(&self, sub: &Subtitle, fps_opt: Option<FrameRate>) -> Result<String> {
        let fps = fps_opt.or(sub.frame_rate).unwrap_or(FrameRate::FPS_23_976);
        let mut out = String::new();
        for cue in &sub.cues {
            let sf = cue.start.to_frame(fps).max(0);
            let ef = cue.end.to_frame(fps).max(sf);
            let text = cue.text.replace('\n', "|");
            out.push_str(&format!("{{{sf}}}{{{ef}}}{text}\n"));
        }
        Ok(out)
    }
}

fn parse_frame_pair(line: &str) -> Option<(i64, i64, &str)> {
    let rest = line.strip_prefix('{')?;
    let end1 = rest.find('}')?;
    let s1 = rest[..end1].trim();
    let after1 = rest[end1 + 1..].strip_prefix('{')?;
    let end2 = after1.find('}')?;
    let s2 = after1[..end2].trim();

    // Permit empty frame placeholders like `{}{}Text` or `{}{25}Text` (matches Subtitle Edit MicroDVDTest).
    let sf = if s1.is_empty() { 0 } else { s1.parse::<i64>().ok()? };
    let ef = if s2.is_empty() { sf } else { s2.parse::<i64>().ok()? };
    Some((sf, ef, &after1[end2 + 1..]))
}
