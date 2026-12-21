//! Apple DVD Studio Pro text subtitle codec (`.dsp.stl` / text `.stl`).
//!
//! Format:
//! ```text
//! $TapeOffset = False
//! $FontName = Arial
//! $FontSize = 30
//! 00:00:01:00 , 00:00:04:00 , First line|Second line
//! ```
//! Uses text detection (`detect`) only so it never collides with binary
//! EBU Tech 3264 `.stl` detection (`detect_bytes`).

use super::SubtitleFormat;
use crate::error::{ParseWarning, Result};
use crate::model::{Cue, Subtitle};
use crate::time::{FrameRate, Timestamp};

/// Apple DVD Studio Pro text `.stl` codec.
pub struct DvdStudioProFormat;

impl SubtitleFormat for DvdStudioProFormat {
    fn id(&self) -> &'static str {
        "dvd-studio-pro"
    }

    fn name(&self) -> &'static str {
        "Apple DVD Studio Pro"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["dsp.stl"]
    }

    fn is_frame_based(&self) -> bool {
        true
    }

    fn detect(&self, text: &str) -> u8 {
        let mut has_directive = false;
        let mut cue_hits = 0usize;
        for line in text.lines().take(60) {
            let t = line.trim();
            if t.starts_with("$TapeOffset")
                || t.starts_with("$FontName")
                || t.starts_with("$SetFilePathToken")
                || t.starts_with("$HorzAlign")
                || t.starts_with("$VertAlign")
            {
                has_directive = true;
            }
            if split_dsp_line(t).is_some() {
                cue_hits += 1;
            }
        }
        if has_directive && cue_hits >= 1 {
            98
        } else if cue_hits >= 2 {
            88
        } else {
            0
        }
    }

    fn parse(
        &self,
        text: &str,
        fps_opt: Option<FrameRate>,
        _warnings: &mut Vec<ParseWarning>,
    ) -> Result<Subtitle> {
        let mut sub = Subtitle::new();
        let fps = fps_opt.unwrap_or(FrameRate::FPS_25);
        sub.frame_rate = Some(fps);

        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with("//") {
                continue;
            }
            if let Some(rest) = line.strip_prefix('$') {
                if let Some((k, v)) = rest.split_once('=') {
                    let key = format!("dsp_{}", k.trim().to_ascii_lowercase());
                    sub.metadata.insert(key, v.trim().to_string());
                }
                continue;
            }
            if let Some((in_s, out_s, body)) = split_dsp_line(line) {
                let start = Timestamp::parse_smpte(in_s, fps)
                    .or_else(|_| Timestamp::parse_any(in_s))
                    .unwrap_or(Timestamp::ZERO);
                let end = Timestamp::parse_smpte(out_s, fps)
                    .or_else(|_| Timestamp::parse_any(out_s))
                    .unwrap_or(start + Timestamp::from_millis(2000));
                let formatted = body.replace('|', "\n").replace("^I", "<i>").replace("^B", "<b>");
                let normalized = normalize_dsp_tags(&formatted);
                sub.cues.push(Cue::new(
                    sub.cues.len() + 1,
                    start,
                    end,
                    normalized,
                ));
            }
        }

        Ok(sub)
    }

    fn format(&self, sub: &Subtitle, fps_opt: Option<FrameRate>) -> Result<String> {
        let fps = fps_opt.or(sub.frame_rate).unwrap_or(FrameRate::FPS_25);
        let font_name = sub
            .metadata
            .get("dsp_fontname")
            .map(String::as_str)
            .unwrap_or("Arial");
        let font_size = sub
            .metadata
            .get("dsp_fontsize")
            .map(String::as_str)
            .unwrap_or("30");
        let tape_offset = sub
            .metadata
            .get("dsp_tapeoffset")
            .map(String::as_str)
            .unwrap_or("False");

        let mut out = format!(
            "$TapeOffset = {tape_offset}\n\
             $FontName = {font_name}\n\
             $FontSize = {font_size}\n\
             $HorzAlign = Center\n\
             $VertAlign = Bottom\n\n"
        );

        for cue in &sub.cues {
            let body = encode_dsp_text(&cue.text);
            out.push_str(&format!(
                "{} , {} , {body}\n",
                cue.start.format_smpte(fps),
                cue.end.format_smpte(fps)
            ));
        }
        Ok(out)
    }
}

fn split_dsp_line(line: &str) -> Option<(&str, &str, &str)> {
    let (in_s, rest) = line.split_once(',')?;
    let (out_s, body) = rest.split_once(',')?;
    let in_t = in_s.trim();
    let out_t = out_s.trim();
    if !is_smpte_like(in_t) || !is_smpte_like(out_t) {
        return None;
    }
    Some((in_t, out_t, body.trim()))
}

fn is_smpte_like(s: &str) -> bool {
    let parts: Vec<&str> = s.split([':', ';']).collect();
    parts.len() == 4
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.len() <= 2 && p.bytes().all(|b| b.is_ascii_digit()))
}

fn normalize_dsp_tags(s: &str) -> String {
    // Convert DVD Studio Pro `^I...^I` toggles cleanly when balanced.
    let mut out = s.to_string();
    for (open, close) in [("<i>", "</i>"), ("<b>", "</b>")] {
        let mut count = 0usize;
        let mut res = String::with_capacity(out.len());
        let mut rest = out.as_str();
        while let Some(pos) = rest.find(open) {
            res.push_str(&rest[..pos]);
            if count.is_multiple_of(2) {
                res.push_str(open);
            } else {
                res.push_str(close);
            }
            count += 1;
            rest = &rest[pos + open.len()..];
        }
        res.push_str(rest);
        if !count.is_multiple_of(2) {
            res.push_str(close);
        }
        out = res;
    }
    out
}

fn encode_dsp_text(text: &str) -> String {
    let rt = crate::richtext::RichText::parse(text);
    let mut out = String::new();
    for span in &rt.spans {
        if span.style.italic {
            out.push_str("^I");
        }
        if span.style.bold {
            out.push_str("^B");
        }
        out.push_str(&span.text.replace('\n', "|"));
        if span.style.bold {
            out.push_str("^B");
        }
        if span.style.italic {
            out.push_str("^I");
        }
    }
    out
}
