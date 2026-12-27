//! WebVTT (`.vtt`) codec with support for `NOTE`, `STYLE`, `REGION`, cue IDs,
//! cue settings (`align`, `line`, `position`, `size`), `<v Speaker>` voice tags,
//! Apple TV HLS `X-TIMESTAMP-MAP`, and optional identical-timecode cue merging.

use super::SubtitleFormat;
use crate::error::{ParseWarning, Result, WarningSeverity};
use crate::model::{Cue, Subtitle};
use crate::time::{FrameRate, Timestamp};

/// Parsed Apple TV / HLS `X-TIMESTAMP-MAP` header values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimestampMap {
    /// 90 kHz MPEG-TS reference clock value (`MPEGTS:...`).
    pub mpegts: u64,
    /// Local WebVTT timestamp corresponding to `mpegts` (`LOCAL:...`).
    pub local: Timestamp,
}

impl TimestampMap {
    /// Effective offset to shift local WebVTT timestamps into the MPEG-TS timeline.
    pub fn offset(&self) -> Timestamp {
        Timestamp::from_micros((self.mpegts as i128 * 1_000_000 / 90_000) as i64) - self.local
    }
}

/// Parses a WebVTT `X-TIMESTAMP-MAP=MPEGTS:900000,LOCAL:00:00:00.000` header line or value.
pub fn parse_timestamp_map(value: &str) -> Option<TimestampMap> {
    let raw = value
        .trim()
        .strip_prefix("X-TIMESTAMP-MAP=")
        .or_else(|| value.trim().strip_prefix("x-timestamp-map="))
        .unwrap_or(value.trim());
    let mut mpegts: Option<u64> = None;
    let mut local: Option<Timestamp> = None;
    for part in raw.split(',') {
        let (k, v) = part.split_once(':')?;
        match k.trim().to_ascii_uppercase().as_str() {
            "MPEGTS" => {
                mpegts = v.trim().parse::<u64>().ok();
            }
            "LOCAL" => {
                local = Timestamp::parse_any(v.trim()).ok();
            }
            _ => {}
        }
    }
    Some(TimestampMap {
        mpegts: mpegts?,
        local: local?,
    })
}

/// Applies the `x-timestamp-map` header stored on `sub.metadata` to all cue timestamps.
/// Returns `Some(offset)` when a valid map was found and applied.
pub fn apply_timestamp_map(sub: &mut Subtitle) -> Option<Timestamp> {
    let raw = sub.metadata.get("x-timestamp-map")?;
    let map = parse_timestamp_map(raw)?;
    let offset = map.offset();
    if offset != Timestamp::ZERO {
        for cue in &mut sub.cues {
            cue.start += offset;
            cue.end += offset;
        }
    }
    Some(offset)
}

/// Merges WebVTT cues that share identical `(start, end)` timecodes (opt-in,
/// matching Subtitle Edit's `WebVttMergeCuesWithIdenticalTimeCodes`):
/// - Exact duplicate cues (same timecodes and same text) are dropped rather than stacked.
/// - Cues with different `region:...` settings are never merged.
/// - Cues with explicit `line:...%` settings merge only when within 10% vertically.
pub fn merge_identical_vtt_cues(sub: &mut Subtitle) {
    let original = std::mem::take(&mut sub.cues);
    let mut out: Vec<Cue> = Vec::with_capacity(original.len());

    for cue in original {
        if let Some(target_idx) = out.iter().position(|prev| {
            prev.start == cue.start
                && prev.end == cue.end
                && same_region(prev.settings.as_deref(), cue.settings.as_deref())
                && compatible_line_pct(prev.settings.as_deref(), cue.settings.as_deref())
        }) {
            let prev = &mut out[target_idx];
            if prev.text.trim() == cue.text.trim() {
                // Drop exact duplicate from concatenated HLS segments.
                continue;
            }
            if !prev.text.is_empty() && !cue.text.is_empty() {
                prev.text.push('\n');
            }
            prev.text.push_str(&cue.text);
        } else {
            out.push(cue);
        }
    }

    for (i, c) in out.iter_mut().enumerate() {
        c.number = i + 1;
    }
    sub.cues = out;
}

fn setting_value<'a>(settings: Option<&'a str>, key: &str) -> Option<&'a str> {
    let s = settings?;
    for tok in s.split_whitespace() {
        if let Some((k, v)) = tok.split_once(':')
            && k.eq_ignore_ascii_case(key)
        {
            return Some(v);
        }
    }
    None
}

fn same_region(a: Option<&str>, b: Option<&str>) -> bool {
    setting_value(a, "region") == setting_value(b, "region")
}

fn parse_line_pct(settings: Option<&str>) -> Option<f64> {
    let val = setting_value(settings, "line")?;
    let pct_part = val.split(',').next()?.trim().strip_suffix('%')?;
    pct_part.parse::<f64>().ok()
}

fn compatible_line_pct(a: Option<&str>, b: Option<&str>) -> bool {
    match (parse_line_pct(a), parse_line_pct(b)) {
        (Some(la), Some(lb)) => (la - lb).abs() <= 10.0,
        _ => true,
    }
}

/// WebVTT (`.vtt`) format codec.
pub struct VttFormat;

impl SubtitleFormat for VttFormat {
    fn id(&self) -> &'static str {
        "vtt"
    }

    fn name(&self) -> &'static str {
        "WebVTT"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["vtt", "webvtt"]
    }

    fn detect(&self, text: &str) -> u8 {
        let first = text.lines().next().unwrap_or("").trim();
        if first == "WEBVTT" || first.starts_with("WEBVTT ") || first.starts_with("WEBVTT\t") {
            100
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
        // Split into blocks separated by one or more blank (including whitespace-only) lines.
        let mut blocks: Vec<String> = Vec::new();
        let mut cur: Vec<&str> = Vec::new();
        for line in text.split('\n') {
            if line.trim().is_empty() {
                if !cur.is_empty() {
                    blocks.push(cur.join("\n"));
                    cur.clear();
                }
            } else {
                cur.push(line);
            }
        }
        if !cur.is_empty() {
            blocks.push(cur.join("\n"));
        }

        for (b_idx, raw_block) in blocks.iter().enumerate() {
            let block = raw_block.as_str();
            if block.trim().is_empty() {
                continue;
            }
            let first_line = block.lines().next().unwrap_or("").trim();

            if first_line == "WEBVTT"
                || first_line.starts_with("WEBVTT ")
                || first_line.starts_with("WEBVTT\t")
            {
                if b_idx == 0 {
                    if let Some(title) = first_line.strip_prefix("WEBVTT").map(str::trim)
                        && !title.is_empty()
                    {
                        sub.metadata.insert("title".into(), title.to_string());
                    }
                    for hdr in block.lines().skip(1) {
                        let ht = hdr.trim();
                        if let Some((k, v)) = ht.split_once('=')
                            && k.trim().eq_ignore_ascii_case("X-TIMESTAMP-MAP")
                        {
                            sub.metadata
                                .insert("x-timestamp-map".into(), v.trim().to_string());
                        } else if let Some((k, v)) = ht.split_once(':') {
                            sub.metadata
                                .insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
                        }
                    }
                }
                // Also skip repeated WEBVTT headers inside concatenated HLS segments.
                continue;
            }

            if first_line == "NOTE"
                || first_line.starts_with("NOTE ")
                || first_line == "STYLE"
                || first_line == "REGION"
            {
                sub.header_extras.push(block.to_string());
                continue;
            }

            let lines: Vec<&str> = block.lines().collect();
            let (cue_id, timing_idx) = if lines[0].contains("-->") {
                (None, 0)
            } else if lines.len() > 1 && lines[1].contains("-->") {
                (Some(lines[0].trim().to_string()), 1)
            } else {
                warnings.push(ParseWarning::new(
                    None,
                    WarningSeverity::Warning,
                    "vtt.skipped_block",
                    format!("Skipped non-cue block starting with '{}'", first_line),
                ));
                continue;
            };

            let timing = lines[timing_idx].trim();
            let Some((left, right)) = timing.split_once("-->") else {
                continue;
            };
            let Ok(start) = Timestamp::parse_any(left.trim()) else {
                warnings.push(ParseWarning::new(
                    None,
                    WarningSeverity::Error,
                    "vtt.bad_start_time",
                    format!("Invalid WebVTT start time: {}", left.trim()),
                ));
                continue;
            };
            let right_trim = right.trim();
            let (end_str, settings) = match right_trim.find(|c: char| c.is_whitespace()) {
                Some(pos) => (&right_trim[..pos], Some(right_trim[pos..].trim().to_string())),
                None => (right_trim, None),
            };
            let Ok(end) = Timestamp::parse_any(end_str) else {
                warnings.push(ParseWarning::new(
                    None,
                    WarningSeverity::Error,
                    "vtt.bad_end_time",
                    format!("Invalid WebVTT end time: {end_str}"),
                ));
                continue;
            };

            let mut raw_text = lines[timing_idx + 1..].join("\n");
            // Only hoist `<v Speaker>` into `cue.actor` when there is a single speaker tag wrapping the cue.
            let actor = if raw_text.matches("<v ").count() == 1 {
                let a = extract_voice_tag(&raw_text);
                if a.is_some()
                    && let Some(stripped) = strip_outer_voice_tag(&raw_text)
                {
                    raw_text = stripped;
                }
                a
            } else {
                None
            };

            let mut cue = Cue::new(sub.cues.len() + 1, start, end, raw_text);
            cue.cue_id = cue_id;
            cue.settings = settings.filter(|s| !s.is_empty());
            cue.actor = actor;
            sub.cues.push(cue);
        }

        Ok(sub)
    }

    fn format(&self, sub: &Subtitle, _fps: Option<FrameRate>) -> Result<String> {
        let mut out = String::from("WEBVTT");
        if let Some(title) = sub.metadata.get("title")
            && !title.is_empty()
        {
            out.push(' ');
            out.push_str(title);
        }
        out.push('\n');
        if let Some(tsm) = sub.metadata.get("x-timestamp-map")
            && !tsm.trim().is_empty()
        {
            out.push_str("X-TIMESTAMP-MAP=");
            out.push_str(tsm.trim());
            out.push('\n');
        }
        out.push('\n');

        for extra in &sub.header_extras {
            if extra.starts_with("NOTE")
                || extra.starts_with("STYLE")
                || extra.starts_with("REGION")
            {
                out.push_str(extra);
                out.push_str("\n\n");
            }
        }

        for cue in &sub.cues {
            if let Some(ref cid) = cue.cue_id
                && !cid.is_empty()
            {
                out.push_str(cid);
                out.push('\n');
            }
            out.push_str(&cue.start.format_vtt());
            out.push_str(" --> ");
            out.push_str(&cue.end.format_vtt());
            if let Some(ref settings) = cue.settings
                && !settings.trim().is_empty()
                && !settings.contains("X1:")
            {
                out.push(' ');
                out.push_str(settings.trim());
            }
            out.push('\n');

            let body = if cue.text.contains("{\\") {
                crate::richtext::RichText::parse(&cue.text).to_vtt_text()
            } else {
                cue.text.clone()
            };
            if let Some(ref actor) = cue.actor
                && !actor.is_empty()
                && !body.starts_with("<v ")
            {
                out.push_str(&format!("<v {actor}>{body}</v>\n\n"));
            } else {
                out.push_str(&body);
                out.push_str("\n\n");
            }
        }

        Ok(out)
    }
}

fn extract_voice_tag(text: &str) -> Option<String> {
    let trimmed = text.trim_start();
    let rest = trimmed.strip_prefix("<v ")?;
    let end = rest.find('>')?;
    let speaker = rest[..end].trim();
    if speaker.is_empty() {
        None
    } else {
        Some(speaker.to_string())
    }
}

fn strip_outer_voice_tag(text: &str) -> Option<String> {
    let trimmed = text.trim_start();
    let rest = trimmed.strip_prefix("<v ")?;
    let end = rest.find('>')?;
    let inner = &rest[end + 1..];
    Some(inner.strip_suffix("</v>").unwrap_or(inner).to_string())
}
