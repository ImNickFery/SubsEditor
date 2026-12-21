//! SubRip (`.srt`) codec — permissive parser inspired by Subtitle Edit's battle-tested SRT reader.

use super::SubtitleFormat;
use crate::error::{ParseWarning, Result, WarningSeverity};
use crate::model::{Cue, Subtitle};
use crate::time::{FrameRate, Timestamp};

/// SubRip (`.srt`) format codec.
pub struct SrtFormat;

impl SubtitleFormat for SrtFormat {
    fn id(&self) -> &'static str {
        "srt"
    }

    fn name(&self) -> &'static str {
        "SubRip"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["srt"]
    }

    fn detect(&self, text: &str) -> u8 {
        if text.trim_start().starts_with("WEBVTT") {
            return 5;
        }
        let mut arrows = 0u32;
        let mut comma_arrows = 0u32;
        for line in text.lines().take(200) {
            if let Some((l, r, _)) = split_srt_arrow(line.trim())
                && Timestamp::parse_permissive_srt(&l).is_ok()
                && Timestamp::parse_permissive_srt(&r).is_ok()
            {
                arrows += 1;
                if l.contains([',', '،']) || r.contains([',', '،']) {
                    comma_arrows += 1;
                }
            }
        }
        if comma_arrows >= 1 {
            95
        } else if arrows >= 1 {
            78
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
            // Skip blank lines between cues.
            while i < lines.len() && lines[i].trim().is_empty() {
                i += 1;
            }
            if i >= lines.len() {
                break;
            }

            let line_no = i + 1;
            let trimmed = lines[i].trim();

            // Check if current line is a cue number followed by a timing line, OR directly a timing line.
            let (cue_number, timing_line_idx) = if let Some(num) = trimmed
                .parse::<usize>()
                .ok()
                .filter(|_| i + 1 < lines.len() && is_candidate_timing_line(lines[i + 1]))
            {
                (num, i + 1)
            } else if let Some(num) = trimmed
                .parse::<usize>()
                .ok()
                .filter(|_| i + 1 < lines.len() && lines[i + 1].trim().is_empty())
            {
                // Skip extra blank lines between index and timing line (SubRipTest.ExtraBlankLines).
                let mut probe = i + 1;
                while probe < lines.len() && lines[probe].trim().is_empty() {
                    probe += 1;
                }
                if probe < lines.len() && is_candidate_timing_line(lines[probe]) {
                    (num, probe)
                } else {
                    warnings.push(ParseWarning::new(
                        Some(line_no),
                        WarningSeverity::Warning,
                        "srt.skipped_line",
                        format!("Skipped unexpected line: {}", truncate(trimmed, 40)),
                    ));
                    i += 1;
                    continue;
                }
            } else if is_candidate_timing_line(trimmed) {
                warnings.push(ParseWarning::new(
                    Some(line_no),
                    WarningSeverity::Warning,
                    "srt.missing_index",
                    "Cue is missing a numeric sequence index",
                ));
                (sub.cues.len() + 1, i)
            } else {
                // Skip stray garbage line gracefully.
                warnings.push(ParseWarning::new(
                    Some(line_no),
                    WarningSeverity::Warning,
                    "srt.skipped_line",
                    format!("Skipped unexpected line: {}", truncate(trimmed, 40)),
                ));
                i += 1;
                continue;
            };

            let timing_line = lines[timing_line_idx].trim();
            let Some((start, end, settings)) =
                parse_srt_timing_line(timing_line, timing_line_idx + 1, warnings)
            else {
                i = timing_line_idx + 1;
                continue;
            };

            // Skip optional extra blank lines immediately after the timing line before text.
            i = timing_line_idx + 1;
            let mut body: Vec<String> = Vec::new();
            let mut had_text = false;
            while i < lines.len() {
                let l = lines[i];
                if l.trim().is_empty() {
                    // Look ahead past blank lines to distinguish end-of-cue from blank line *inside* cue text.
                    let mut next = i + 1;
                    while next < lines.len() && lines[next].trim().is_empty() {
                        next += 1;
                    }
                    if next >= lines.len() {
                        i = next;
                        break;
                    }
                    let next_starts_cue = is_strict_cue_header(&lines, next);
                    if next_starts_cue {
                        i = next;
                        break;
                    }
                    // If we haven't seen any text yet, ignore extra blank lines between timing and text.
                    if !had_text {
                        i = next;
                        continue;
                    }
                    // Blank line inside cue text (SubRipTest.BlankLineInsideTextIsKept).
                    body.push(String::new());
                    i += 1;
                    continue;
                }
                // Guard against cues missing a blank separator line.
                if is_strict_cue_header(&lines, i) {
                    warnings.push(ParseWarning::new(
                        Some(i + 1),
                        WarningSeverity::Warning,
                        "srt.missing_blank_line",
                        "Missing blank line between cues",
                    ));
                    break;
                }
                had_text = true;
                body.push(clean_srt_text_line(l));
                i += 1;
            }

            // Trim trailing empty lines inside body.
            while body.last().is_some_and(|s| s.is_empty()) {
                body.pop();
            }

            let mut cue = Cue::new(cue_number, start, end, body.join("\n"));
            cue.settings = settings;
            sub.cues.push(cue);
        }

        Ok(sub)
    }

    fn format(&self, sub: &Subtitle, _fps: Option<FrameRate>) -> Result<String> {
        let mut out = String::new();
        for (idx, cue) in sub.cues.iter().enumerate() {
            if idx > 0 {
                out.push('\n');
            }
            out.push_str(&(idx + 1).to_string());
            out.push('\n');
            out.push_str(&cue.start.format_srt());
            out.push_str(" --> ");
            out.push_str(&cue.end.format_srt());
            if let Some(ref settings) = cue.settings
                && !settings.trim().is_empty()
                && settings.contains("X1:")
            {
                out.push(' ');
                out.push_str(settings.trim());
            }
            out.push('\n');
            let final_text = if cue.text.contains("{\\") || cue.text.contains("{y:") || cue.text.contains("{Y:") {
                crate::richtext::RichText::parse(&cue.text).to_srt_html()
            } else {
                cue.text.clone()
            };
            out.push_str(&final_text);
            out.push('\n');
        }
        Ok(out)
    }
}

/// Matches Subtitle Edit's tolerant SRT arrow detection (`-->`, `->`, `—>`, `–`, `- >`, `-- >`, `-->>`, `--->`, `==>`, `--`).
fn split_srt_arrow(line: &str) -> Option<(String, String, Option<String>)> {
    let cleaned = line.trim_matches(|c: char| c.is_whitespace() || c == '\u{200B}' || c == '\u{FEFF}');
    // Match explicit arrow tokens first so `" -- "` never shadows `"-- >"`.
    const ARROWS: &[&str] = &[
        "--->", "-->>", "-->", "-- >", "- >", "—>", "==>", "->", "–",
    ];
    let mut best: Option<(usize, usize)> = None;
    for arrow in ARROWS {
        if let Some(pos) = cleaned.find(arrow)
            && best.is_none_or(|(bp, _)| pos < bp)
        {
            best = Some((pos, arrow.len()));
        }
    }
    if best.is_none()
        && let Some(pos) = cleaned.find(" -- ")
    {
        best = Some((pos, 4));
    }
    let (pos, alen) = best?;
    let left = cleaned[..pos].trim();
    let right_full = cleaned[pos + alen..].trim();
    if left.is_empty() || right_full.is_empty() {
        return None;
    }

    let right_norm = normalize_internal_ts_spaces(right_full);
    let right_ref = right_norm.as_str();

    // Separate end timestamp from trailing coordinates (`X1:100...` or glued `00:00:02,000X1:100` or `{X1:...}`).
    let (end_part, rest) = if let Some(x_pos) = right_ref
        .find(['X', 'x', '{'])
        .filter(|&p| p > 0)
    {
        let candidate = &right_ref[x_pos..];
        let is_coord = candidate.starts_with('{')
            || candidate.starts_with("X1:")
            || candidate.starts_with("x1:")
            || candidate.starts_with("X2:")
            || candidate.starts_with("x2:")
            || candidate.starts_with("Y1:")
            || candidate.starts_with("y1:");
        if is_coord {
            (right_ref[..x_pos].trim(), Some(candidate.trim()))
        } else {
            split_ws_first(right_ref)
        }
    } else {
        split_ws_first(right_ref)
    };

    // Reject lines like `00:00:01,000 --> 00:00:02,000Hello` or `\tHello` (other formats per SubRipTest).
    if let Some(r) = rest {
        let ok_trailing = r.starts_with("X1:")
            || r.starts_with("x1:")
            || r.starts_with("X2:")
            || r.starts_with("x2:")
            || r.starts_with("Y1:")
            || r.starts_with("y1:")
            || r.starts_with('{');
        if !ok_trailing {
            return None;
        }
    }

    Some((
        left.to_string(),
        end_part.to_string(),
        rest.filter(|s| !s.is_empty()).map(str::to_string),
    ))
}

fn normalize_internal_ts_spaces(s: &str) -> String {
    // Only collapse spaces directly adjacent to timestamp separators (`:`, `,`, `.`, `;`, `،`),
    // so `00:00 :02, 000` -> `00:00:02,000`, while `00:00:02,000\tHello` keeps `\tHello` rejected!
    let mut out = String::with_capacity(s.len());
    let chars: Vec<char> = s.chars().collect();
    let is_ts_sep = |c: char| matches!(c, ':' | ',' | '.' | ';' | '،');
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == ' ' {
            let prev_sep = i > 0 && is_ts_sep(chars[i - 1]);
            let next_sep = i + 1 < chars.len() && is_ts_sep(chars[i + 1]);
            if prev_sep || next_sep {
                i += 1;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn split_ws_first(s: &str) -> (&str, Option<&str>) {
    match s.find(|c: char| c.is_whitespace()) {
        Some(pos) => (&s[..pos], Some(s[pos..].trim())),
        None => (s, None),
    }
}

fn is_candidate_timing_line(line: &str) -> bool {
    let t = line.trim();
    if let Some((l, r, _)) = split_srt_arrow(t) {
        // Guard against text lines like `10:30 --> 11:00` or `-10:00 --> 11:00` (must have 2 colons/dots OR decimal millis).
        let looks_like_time = |p: &str| {
            let trimmed = p.trim_start_matches('-').trim_start_matches('\u{200B}').trim_start_matches('\u{FEFF}');
            let seps = trimmed.bytes().filter(|&b| b == b':' || b == b'.').count();
            seps >= 2 || trimmed.contains(',') || trimmed.contains('،') || trimmed.contains(';')
        };
        if !looks_like_time(&l) || !looks_like_time(&r) {
            return false;
        }
        // Reject lines with literal `xx` or garbage inside known SRT arrow so `BrokenTimeCodeDropsItsParagraph` works!
        return t.contains("-->")
            || (Timestamp::parse_permissive_srt(&l).is_ok()
                && Timestamp::parse_permissive_srt(&r).is_ok());
    }
    false
}

fn is_strict_cue_header(lines: &[&str], idx: usize) -> bool {
    if idx >= lines.len() {
        return false;
    }
    let t = lines[idx].trim();
    if t.parse::<usize>().is_ok() {
        // Allow extra blank lines between index and timing line (SubRipTest.ExtraBlankLines).
        let mut probe = idx + 1;
        while probe < lines.len() && lines[probe].trim().is_empty() {
            probe += 1;
        }
        if probe < lines.len() && is_candidate_timing_line(lines[probe]) {
            // Treat `2\n00:00:xx,000 --> 00:00:04,000` as a new cue header so its broken timecode
            // drops cue 2 with an error rather than swallowing it into cue 1's text.
            return true;
        }
    }
    if let Some((l, r, _)) = split_srt_arrow(t) {
        return is_candidate_timing_line(t)
            && Timestamp::parse_permissive_srt(&l).is_ok()
            && Timestamp::parse_permissive_srt(&r).is_ok();
    }
    false
}

fn clean_srt_text_line(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    for ch in line.chars() {
        match ch {
            '\0' => out.push(' '),
            '\x7F' => {}
            _ => out.push(ch),
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn parse_srt_timing_line(
    line: &str,
    line_no: usize,
    warnings: &mut Vec<ParseWarning>,
) -> Option<(Timestamp, Timestamp, Option<String>)> {
    let (left, end_str, rest) = split_srt_arrow(line)?;
    if left.contains('.') || end_str.contains('.') {
        warnings.push(ParseWarning::new(
            Some(line_no),
            WarningSeverity::Info,
            "srt.dot_separator",
            "Used '.' instead of ',' for millisecond separator",
        ));
    }

    let start = match Timestamp::parse_permissive_srt(&left) {
        Ok(t) => t,
        Err(e) => {
            warnings.push(ParseWarning::new(
                Some(line_no),
                WarningSeverity::Error,
                "srt.bad_start_time",
                e.to_string(),
            ));
            return None;
        }
    };

    let end = match Timestamp::parse_permissive_srt(&end_str) {
        Ok(t) => t,
        Err(e) => {
            warnings.push(ParseWarning::new(
                Some(line_no),
                WarningSeverity::Error,
                "srt.bad_end_time",
                e.to_string(),
            ));
            return None;
        }
    };

    let settings = rest.filter(|s| !s.is_empty());
    Some((start, end, settings))
}

fn truncate(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let mut out: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        out.push_str("...");
    }
    out
}
