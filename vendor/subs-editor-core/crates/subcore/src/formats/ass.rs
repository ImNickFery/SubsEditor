//! SubStation Alpha (`.ssa`) & Advanced SubStation Alpha (`.ass`) codec.
//!
//! Supports arbitrary `Format:` column ordering, preserves `[Script Info]`,
//! `[V4+ Styles]`, `Dialogue:` / `Comment:` lines, and extra sections losslessly.

use super::SubtitleFormat;
use crate::error::{ParseWarning, Result, WarningSeverity};
use crate::model::{Color, Cue, StyleDef, Subtitle};
use crate::time::{FrameRate, Timestamp};

/// Advanced SubStation Alpha (`.ass`) codec.
pub struct AssFormat;

/// Legacy SubStation Alpha v4 (`.ssa`) codec.
pub struct SsaFormat;

impl SubtitleFormat for AssFormat {
    fn id(&self) -> &'static str {
        "ass"
    }

    fn name(&self) -> &'static str {
        "Advanced SubStation Alpha"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["ass"]
    }

    fn detect(&self, text: &str) -> u8 {
        let has_info = text.contains("[Script Info]");
        let has_v4p = text.contains("[V4+ Styles]");
        let has_events = text.contains("[Events]");
        if has_v4p && has_events {
            100
        } else if has_info && has_events && !text.contains("[V4 Styles]") {
            92
        } else if has_events && text.contains("Dialogue:") {
            80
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
        parse_ass_ssa(text, true, warnings)
    }

    fn format(&self, sub: &Subtitle, _fps: Option<FrameRate>) -> Result<String> {
        format_ass_ssa(sub, true)
    }
}

impl SubtitleFormat for SsaFormat {
    fn id(&self) -> &'static str {
        "ssa"
    }

    fn name(&self) -> &'static str {
        "SubStation Alpha"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["ssa"]
    }

    fn detect(&self, text: &str) -> u8 {
        if text.contains("[V4 Styles]") && text.contains("[Events]") {
            100
        } else if text.contains("[V4 Styles]") {
            85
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
        parse_ass_ssa(text, false, warnings)
    }

    fn format(&self, sub: &Subtitle, _fps: Option<FrameRate>) -> Result<String> {
        format_ass_ssa(sub, false)
    }
}

fn parse_ass_ssa(
    text: &str,
    _is_ass: bool,
    warnings: &mut Vec<ParseWarning>,
) -> Result<Subtitle> {
    let mut sub = Subtitle::new();
    let mut section = String::new();
    let mut style_cols: Vec<String> = Vec::new();
    let mut event_cols: Vec<String> = Vec::new();

    for (idx, raw_line) in text.split('\n').enumerate() {
        let line_no = idx + 1;
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with(';') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].trim().to_ascii_lowercase();
            continue;
        }

        match section.as_str() {
            "script info" => {
                if let Some((k, v)) = line.split_once(':') {
                    sub.metadata
                        .insert(k.trim().to_string(), v.trim().to_string());
                }
            }
            "v4+ styles" | "v4 styles" => {
                if let Some(rest) = line.strip_prefix("Format:") {
                    style_cols = rest
                        .split(',')
                        .map(|s| s.trim().to_ascii_lowercase())
                        .collect();
                } else if let Some(rest) = line.strip_prefix("Style:") {
                    let vals: Vec<&str> = rest.split(',').map(str::trim).collect();
                    sub.styles.push(parse_style(&style_cols, &vals));
                }
            }
            "events" => {
                if let Some(rest) = line.strip_prefix("Format:") {
                    event_cols = rest
                        .split(',')
                        .map(|s| s.trim().to_ascii_lowercase())
                        .collect();
                } else if let Some(rest) = line
                    .strip_prefix("Dialogue:")
                    .or_else(|| line.strip_prefix("Comment:"))
                {
                    let is_comment = line.starts_with("Comment:");
                    let cols = if event_cols.is_empty() {
                        default_event_cols()
                    } else {
                        event_cols.clone()
                    };
                    if let Some(cue) = parse_event(rest.trim_start(), &cols, is_comment, sub.cues.len() + 1, line_no, warnings) {
                        sub.cues.push(cue);
                    }
                }
            }
            _ => {
                // Preserve unknown sections (e.g. [Aegisub Project Garbage], [Fonts], [Graphics]).
                if !section.is_empty() {
                    sub.header_extras.push(format!("[{section}] {line}"));
                }
            }
        }
    }

    Ok(sub)
}

fn default_event_cols() -> Vec<String> {
    vec![
        "layer", "start", "end", "style", "name", "marginl", "marginr", "marginv", "effect", "text",
    ]
    .into_iter()
    .map(String::from)
    .collect()
}

fn parse_event(
    rest: &str,
    cols: &[String],
    is_comment: bool,
    number: usize,
    line_no: usize,
    warnings: &mut Vec<ParseWarning>,
) -> Option<Cue> {
    let field_count = cols.len();
    let fields = split_n_commas(rest, field_count);
    let get = |name: &str| -> Option<&str> {
        cols.iter()
            .position(|c| c == name)
            .and_then(|i| fields.get(i).copied())
    };

    let start_str = get("start")?;
    let end_str = get("end")?;
    let start = match Timestamp::parse_any(start_str.trim()) {
        Ok(t) => t,
        Err(e) => {
            warnings.push(ParseWarning::new(
                Some(line_no),
                WarningSeverity::Error,
                "ass.bad_start_time",
                e.to_string(),
            ));
            return None;
        }
    };
    let end = match Timestamp::parse_any(end_str.trim()) {
        Ok(t) => t,
        Err(e) => {
            warnings.push(ParseWarning::new(
                Some(line_no),
                WarningSeverity::Error,
                "ass.bad_end_time",
                e.to_string(),
            ));
            return None;
        }
    };

    let raw_text = get("text").unwrap_or("");
    let text = raw_text.replace("\\N", "\n").replace("\\n", "\n");

    let mut cue = Cue::new(number, start, end, text);
    cue.is_comment = is_comment;
    cue.layer = get("layer")
        .or_else(|| get("marked"))
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0);
    cue.style = get("style")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    cue.actor = get("name")
        .or_else(|| get("actor"))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    cue.margin_l = get("marginl")
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0);
    cue.margin_r = get("marginr")
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0);
    cue.margin_v = get("marginv")
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0);
    cue.effect = get("effect")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    Some(cue)
}

fn split_n_commas(s: &str, max_parts: usize) -> Vec<&str> {
    if max_parts <= 1 {
        return vec![s];
    }
    let mut parts = Vec::with_capacity(max_parts);
    let mut start = 0;
    for (idx, b) in s.bytes().enumerate() {
        if b == b',' && parts.len() + 1 < max_parts {
            parts.push(&s[start..idx]);
            start = idx + 1;
        }
    }
    parts.push(&s[start..]);
    parts
}

fn parse_style(cols: &[String], vals: &[&str]) -> StyleDef {
    let mut st = StyleDef::default();
    for (i, col) in cols.iter().enumerate() {
        let Some(&v) = vals.get(i) else { break };
        match col.as_str() {
            "name" => st.name = v.to_string(),
            "fontname" => st.font_name = v.to_string(),
            "fontsize" => st.font_size = v.parse::<f64>().map(|x| x.round() as i32).unwrap_or(st.font_size),
            "primarycolour" => {
                if let Some(c) = Color::parse(v) {
                    st.primary_color = c;
                }
            }
            "secondarycolour" => {
                if let Some(c) = Color::parse(v) {
                    st.secondary_color = c;
                }
            }
            "outlinecolour" | "tertiarycolour" => {
                if let Some(c) = Color::parse(v) {
                    st.outline_color = c;
                }
            }
            "backcolour" => {
                if let Some(c) = Color::parse(v) {
                    st.back_color = c;
                }
            }
            "bold" => st.bold = v == "-1" || v == "1",
            "italic" => st.italic = v == "-1" || v == "1",
            "underline" => st.underline = v == "-1" || v == "1",
            "strikeout" => st.strikeout = v == "-1" || v == "1",
            "scalex" => st.scale_x = v.parse::<f64>().map(|x| x.round() as i32).unwrap_or(100),
            "scaley" => st.scale_y = v.parse::<f64>().map(|x| x.round() as i32).unwrap_or(100),
            "spacing" => st.spacing = v.parse::<f64>().map(|x| x.round() as i32).unwrap_or(0),
            "angle" => st.angle = v.parse::<f64>().map(|x| x.round() as i32).unwrap_or(0),
            "borderstyle" => st.border_style = v.parse().unwrap_or(1),
            "outline" => st.outline_x10 = v.parse::<f64>().map(|x| (x * 10.0).round() as i32).unwrap_or(20),
            "shadow" => st.shadow_x10 = v.parse::<f64>().map(|x| (x * 10.0).round() as i32).unwrap_or(10),
            "alignment" => st.alignment = v.parse().unwrap_or(2),
            "marginl" => st.margin_l = v.parse().unwrap_or(20),
            "marginr" => st.margin_r = v.parse().unwrap_or(20),
            "marginv" => st.margin_v = v.parse().unwrap_or(20),
            "encoding" => st.encoding = v.parse().unwrap_or(1),
            _ => {}
        }
    }
    st
}

fn format_ass_ssa(sub: &Subtitle, is_ass: bool) -> Result<String> {
    let mut out = String::new();
    out.push_str("[Script Info]\n");
    let title = sub
        .metadata
        .get("Title")
        .or_else(|| sub.metadata.get("title"))
        .map(String::as_str)
        .unwrap_or("Generated by subcore");
    out.push_str(&format!("Title: {title}\n"));
    out.push_str(&format!(
        "ScriptType: {}\n",
        if is_ass { "v4.00+" } else { "v4.00" }
    ));
    let wrap = sub
        .metadata
        .get("WrapStyle")
        .map(String::as_str)
        .unwrap_or("0");
    out.push_str(&format!("WrapStyle: {wrap}\n"));
    let res_x = sub
        .metadata
        .get("PlayResX")
        .map(String::as_str)
        .unwrap_or("1920");
    let res_y = sub
        .metadata
        .get("PlayResY")
        .map(String::as_str)
        .unwrap_or("1080");
    out.push_str(&format!("PlayResX: {res_x}\n"));
    out.push_str(&format!("PlayResY: {res_y}\n"));
    for (k, v) in &sub.metadata {
        if matches!(
            k.as_str(),
            "Title" | "title" | "ScriptType" | "WrapStyle" | "PlayResX" | "PlayResY"
        ) {
            continue;
        }
        out.push_str(&format!("{k}: {v}\n"));
    }

    out.push('\n');
    let default_style = StyleDef::default();
    let styles: &[StyleDef] = if sub.styles.is_empty() {
        std::slice::from_ref(&default_style)
    } else {
        &sub.styles
    };

    if is_ass {
        out.push_str("[V4+ Styles]\n");
        out.push_str("Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n");
        for st in styles {
            out.push_str(&format!(
                "Style: {},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}\n",
                st.name,
                st.font_name,
                st.font_size,
                st.primary_color.to_ass_color(),
                st.secondary_color.to_ass_color(),
                st.outline_color.to_ass_color(),
                st.back_color.to_ass_color(),
                if st.bold { -1 } else { 0 },
                if st.italic { -1 } else { 0 },
                if st.underline { -1 } else { 0 },
                if st.strikeout { -1 } else { 0 },
                st.scale_x,
                st.scale_y,
                st.spacing,
                st.angle,
                st.border_style,
                format_tenth(st.outline_x10),
                format_tenth(st.shadow_x10),
                st.alignment,
                st.margin_l,
                st.margin_r,
                st.margin_v,
                st.encoding
            ));
        }
    } else {
        out.push_str("[V4 Styles]\n");
        out.push_str("Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, TertiaryColour, BackColour, Bold, Italic, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, AlphaLevel, Encoding\n");
        for st in styles {
            out.push_str(&format!(
                "Style: {},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},0,{}\n",
                st.name,
                st.font_name,
                st.font_size,
                st.primary_color.to_ass_color(),
                st.secondary_color.to_ass_color(),
                st.outline_color.to_ass_color(),
                st.back_color.to_ass_color(),
                if st.bold { -1 } else { 0 },
                if st.italic { -1 } else { 0 },
                st.border_style,
                format_tenth(st.outline_x10),
                format_tenth(st.shadow_x10),
                st.alignment,
                st.margin_l,
                st.margin_r,
                st.margin_v,
                st.encoding
            ));
        }
    }

    out.push_str("\n[Events]\n");
    if is_ass {
        out.push_str("Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n");
    } else {
        out.push_str("Format: Marked, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n");
    }

    for cue in &sub.cues {
        let kind = if cue.is_comment { "Comment" } else { "Dialogue" };
        let style = cue.style.as_deref().unwrap_or("Default");
        let actor = cue.actor.as_deref().unwrap_or("");
        let effect = cue.effect.as_deref().unwrap_or("");
        // Convert HTML tags to ASS overrides (RichText now preserves \an, \pos, and advanced ASS FX tags).
        let body = if cue.text.contains("<i>")
            || cue.text.contains("<b>")
            || cue.text.contains("<u>")
            || cue.text.contains("<s>")
            || cue.text.contains("<font")
            || cue.text.contains("<FONT")
            || cue.text.contains("<I>")
            || cue.text.contains("<B>")
        {
            crate::richtext::srt_html_to_ass(&cue.text)
        } else {
            cue.text.replace('\n', "\\N")
        };
        let layer_field = if is_ass {
            cue.layer.to_string()
        } else {
            format!("Marked={}", cue.layer)
        };
        out.push_str(&format!(
            "{kind}: {layer_field},{},{},{style},{actor},{},{},{},{effect},{body}\n",
            cue.start.format_ass(),
            cue.end.format_ass(),
            cue.margin_l,
            cue.margin_r,
            cue.margin_v
        ));
    }

    Ok(out)
}

fn format_tenth(v: i32) -> String {
    if v % 10 == 0 {
        (v / 10).to_string()
    } else {
        format!("{:.1}", v as f64 / 10.0)
    }
}
