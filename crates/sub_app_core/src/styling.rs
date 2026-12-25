//! Rich HTML & ASS subtitle styling engine for tag-shielded editing,
//! Browse list visual cues, and multi-cue / multi-span live video overlays.

use subcore::model::{Color, Cue, StyleDef, Subtitle};
use subcore::richtext::{RichText, Span, TextStyle};

/// Curated broadcast-grade subtitle color swatches (high contrast on video scrim & dark UI).
pub const SUBTITLE_COLOR_SWATCHES: &[(&str, &str, &str)] = &[
    ("#FFFFFF", "White", "سفید"),
    ("#FFE066", "Yellow", "زرد نرم"),
    ("#67E8F9", "Cyan", "فیروزه‌ای"),
    ("#86EFAC", "Green", "سبز ملایم"),
    ("#FDA4AF", "Pink", "صورتی"),
    ("#D8B4FE", "Lavender", "یاسی"),
    ("#FDBA74", "Orange", "نارنجی"),
    ("#F87171", "Coral", "مرجانی"),
];

/// Inline toggleable style flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StyleFlag {
    /// Italic (`<i>` / `{\i1}`).
    Italic,
    /// Bold (`<b>` / `{\b1}`).
    Bold,
    /// Underline (`<u>` / `{\u1}`).
    Underline,
}

/// Cue-level visual style attributes extracted from inline HTML / ASS override tags.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CueVisualStyle {
    /// Italic override.
    pub italic: bool,
    /// Bold override.
    pub bold: bool,
    /// Underline override.
    pub underline: bool,
    /// Strikeout override.
    pub strikeout: bool,
    /// Foreground color override.
    pub color: Option<Color>,
    /// Inline font family override.
    pub font_name: Option<String>,
    /// Inline font size override.
    pub font_size: Option<i32>,
    /// ASS 9-grid numpad alignment (`1..=9`).
    pub alignment: Option<u8>,
    /// ASS absolute position `\pos(x,y)`.
    pub position: Option<(i32, i32)>,
    /// Preserved advanced ASS override commands (`\fad`, `\move`, `\blur`, `\bord`, `\3c`, `\clip`, `\t(...)`, etc.).
    pub extra_ass_tags: Vec<String>,
    /// Non-default ASS `Style` column name (e.g. `"Sign"`, `"Lyrics"`).
    pub ass_style_name: Option<String>,
}

impl CueVisualStyle {
    /// Returns `true` if any inline styling or ASS override is present.
    pub fn has_any_inline(&self) -> bool {
        self.italic
            || self.bold
            || self.underline
            || self.strikeout
            || self.color.is_some()
            || self.font_name.is_some()
            || self.font_size.is_some()
            || self.alignment.is_some()
            || self.position.is_some()
            || !self.extra_ass_tags.is_empty()
    }

    /// Returns `true` when advanced ASS positioning or FX commands are attached and protected.
    pub fn has_ass_fx(&self) -> bool {
        self.position.is_some() || !self.extra_ass_tags.is_empty()
    }
}

/// Clean tag-shielded representation of a single cue for Visual Mode vs Raw `</>` editing.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CueStyleEnvelope {
    /// Pure visible text (`\N` normalized to `\n`, zero HTML/ASS markup noise).
    pub clean_text: String,
    /// Inline cue-level styling overrides.
    pub style: CueVisualStyle,
    /// `true` when visible spans inside this cue carry two or more distinct inline styles.
    pub is_multi_span: bool,
    /// `true` when the raw cue text contains unclosed or mismatched HTML tags (e.g. `<i>text` without `</i>`).
    pub has_broken_tags: bool,
    /// `true` when updates should serialize as ASS override syntax rather than SRT HTML.
    pub prefers_ass: bool,
}

/// Resolved visual properties for displaying a cue cleanly in Browse / Desktop tables.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CueRowStyleSummary {
    /// Tag-free single-line display text.
    pub clean_text: String,
    /// Resolved foreground color (merging ASS `[V4+ Styles]` + inline override), if non-default white.
    pub display_color: Option<Color>,
    /// Resolved italic state.
    pub italic: bool,
    /// Resolved bold state.
    pub bold: bool,
    /// Resolved underline state.
    pub underline: bool,
    /// Resolved 9-grid alignment (`1..=9`, default `2`).
    pub alignment: u8,
    /// Compact badge label (e.g. `"↑"`, `"Sign"`, `"FX"`, `"Multi"`), empty for plain cues.
    pub style_badge: String,
    /// `true` when unbalanced HTML tags were detected.
    pub has_broken_tags: bool,
}

/// One styled text run inside a live video overlay line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RichOverlaySpan {
    /// Literal text of this span (no newlines).
    pub text: String,
    /// Resolved RGBA foreground color.
    pub color: Color,
    /// Bold weight flag.
    pub bold: bool,
    /// Italic slant flag.
    pub italic: bool,
    /// Underline decoration flag.
    pub underline: bool,
}

/// One visual line inside a live video overlay cue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RichOverlayLine {
    /// Ordered styled runs on this line.
    pub spans: Vec<RichOverlaySpan>,
}

impl RichOverlayLine {
    /// Returns the combined plain text of this line.
    pub fn plain_text(&self) -> String {
        let mut out = String::new();
        for s in &self.spans {
            out.push_str(&s.text);
        }
        out
    }

    /// Returns `true` when this line has multiple differently-styled runs.
    pub fn has_multi_spans(&self) -> bool {
        self.spans.len() > 1
    }
}

/// One independently positioned active cue rendered over the video stage.
#[derive(Debug, Clone, PartialEq)]
pub struct RichOverlayCue {
    /// Horizontal placement: `0` = left (`\an1,4,7`), `1` = center (`\an2,5,8`), `2` = right (`\an3,6,9`).
    pub align_h: i32,
    /// Vertical placement: `0` = bottom (`\an1..3`), `1` = middle (`\an4..6`), `2` = top (`\an7..9`).
    pub align_v: i32,
    /// `true` when `\pos(x,y)` explicitly pins this cue's coordinates.
    pub has_pos: bool,
    /// Normalized X position (`0.0..=1.0`) when `has_pos` is `true`.
    pub pos_x_ratio: f32,
    /// Normalized Y position (`0.0..=1.0`) when `has_pos` is `true`.
    pub pos_y_ratio: f32,
    /// Plain combined text (for font/RTL auto-detection).
    pub plain_text: String,
    /// Styled visual lines in top-to-bottom order.
    pub lines: Vec<RichOverlayLine>,
}

/// Full multi-cue live subtitle overlay snapshot at a specific timestamp.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RichVideoOverlay {
    /// Independently styled & positioned active cues at `playhead_ms`.
    pub cues: Vec<RichOverlayCue>,
    /// Total count of active non-empty cues.
    pub active_count: usize,
}

/// Detects whether `raw` uses ASS inline style overrides (`{\i1}`, `{\c&H...}`, `{\b1}`, `{\fn...}`)
/// or belongs to an ASS/SSA document.
pub fn cue_prefers_ass(raw: &str, sub: &Subtitle) -> bool {
    if matches!(
        sub.source_format.as_deref().map(str::to_ascii_lowercase).as_deref(),
        Some("ass" | "ssa")
    ) {
        return true;
    }
    let has_html = raw.contains('<') && raw.contains('>');
    if has_html {
        return false;
    }
    raw.contains("{\\c")
        || raw.contains("{\\1c")
        || raw.contains("{\\i1")
        || raw.contains("{\\b1")
        || raw.contains("{\\u1")
        || raw.contains("\\c&H")
        || raw.contains("\\c&h")
}

/// Deterministically detects unclosed or stray HTML formatting tags (`<i>`, `<b>`, `<u>`, `<s>`, `<font>`).
pub fn detect_unbalanced_html_tags(raw: &str) -> bool {
    let mut stack: Vec<String> = Vec::new();
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<'
            && let Some(rel_end) = raw[i..].find('>')
        {
            let body = raw[i + 1..i + rel_end].trim();
            if let Some((name, is_close)) = parse_html_balance_tag(body) {
                if name != "br" {
                    if is_close {
                        if let Some(pos) = stack.iter().rposition(|n| n == &name) {
                            stack.remove(pos);
                        } else {
                            return true; // Stray closing tag with no opener
                        }
                    } else {
                        stack.push(name);
                    }
                }
                i += rel_end + 1;
                continue;
            }
        }
        i += 1;
    }
    !stack.is_empty()
}

fn parse_html_balance_tag(body: &str) -> Option<(String, bool)> {
    if body.is_empty() || body.contains('<') {
        return None;
    }
    let is_close = body.starts_with('/');
    let trimmed = body.trim_start_matches('/').trim_end_matches('/').trim();
    if trimmed.is_empty() || !trimmed.bytes().next().is_some_and(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    let name = trimmed
        .split(|c: char| c.is_whitespace() || c == '.')
        .next()?
        .to_ascii_lowercase();
    let rest = trimmed[name.len()..].trim();
    let valid = match name.as_str() {
        "i" | "b" | "u" | "s" | "em" | "strong" | "br" => rest.is_empty(),
        "font" => is_close || rest.is_empty() || rest.contains('='),
        _ => false,
    };
    if valid {
        Some((name, is_close))
    } else {
        None
    }
}

/// Resolves the base ASS `StyleDef` for a cue (if the subtitle defines named styles).
pub fn resolve_base_style<'a>(cue: &Cue, sub: &'a Subtitle) -> Option<&'a StyleDef> {
    if let Some(ref name) = cue.style
        && let Some(st) = sub.find_style(name)
    {
        return Some(st);
    }
    sub.find_style("Default")
}

/// Ensures dark subtitle colors (e.g. `#000044`) remain readable on `#141415` dark studio UI
/// without altering the true color stored in the subtitle file or shown over the video scrim.
pub fn readable_dark_ui_color(c: Color) -> Color {
    let lum = 0.299 * (c.r as f32) + 0.587 * (c.g as f32) + 0.114 * (c.b as f32);
    if lum >= 92.0 {
        return Color { r: c.r, g: c.g, b: c.b, a: 255 };
    }
    // Gently lift dark hues toward legible pastel contrast on #141415 background
    let lift = (112.0 - lum).max(0.0);
    Color {
        r: ((c.r as f32) + lift).min(245.0) as u8,
        g: ((c.g as f32) + lift).min(245.0) as u8,
        b: ((c.b as f32) + lift).min(245.0) as u8,
        a: 255,
    }
}

/// Returns `true` when `c` is effectively pure default white (`#FFFFFF` / near-white).
fn is_default_white(c: Color) -> bool {
    c.r >= 248 && c.g >= 248 && c.b >= 248
}

impl CueStyleEnvelope {
    /// Extracts clean text and cue-level inline style envelope from `cue`.
    pub fn extract(cue: &Cue, sub: &Subtitle) -> Self {
        let rt = RichText::parse(&cue.text);
        let visible_spans: Vec<&Span> = rt
            .spans
            .iter()
            .filter(|s| !s.text.trim().is_empty())
            .collect();

        let first_style = visible_spans
            .first()
            .map(|s| s.style.clone())
            .unwrap_or_default();
        let is_multi_span = visible_spans
            .iter()
            .skip(1)
            .any(|s| s.style != first_style);

        let ass_style_name = cue
            .style
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty() && !n.eq_ignore_ascii_case("default"))
            .map(ToString::to_string);

        let clean_text = rt.to_plain_text();
        let style = CueVisualStyle {
            italic: first_style.italic,
            bold: first_style.bold,
            underline: first_style.underline,
            strikeout: first_style.strikeout,
            color: first_style.color,
            font_name: first_style.font_name,
            font_size: first_style.font_size,
            alignment: rt.alignment,
            position: rt.position,
            extra_ass_tags: rt.extra_ass_tags,
            ass_style_name,
        };

        Self {
            clean_text,
            style,
            is_multi_span,
            has_broken_tags: detect_unbalanced_html_tags(&cue.text),
            prefers_ass: cue_prefers_ass(&cue.text, sub),
        }
    }

    /// Re-wraps `new_clean_text` with this envelope's inline styles cleanly.
    pub fn compose(&self, new_clean_text: &str) -> String {
        if new_clean_text.is_empty() {
            return String::new();
        }
        let rt = RichText {
            spans: vec![Span {
                text: new_clean_text.to_string(),
                style: TextStyle {
                    italic: self.style.italic,
                    bold: self.style.bold,
                    underline: self.style.underline,
                    strikeout: self.style.strikeout,
                    color: self.style.color,
                    font_name: self.style.font_name.clone(),
                    font_size: self.style.font_size,
                },
            }],
            alignment: self.style.alignment,
            position: self.style.position,
            extra_ass_tags: self.style.extra_ass_tags.clone(),
        };
        if self.prefers_ass {
            rt.to_ass_text()
        } else {
            rt.to_srt_html()
        }
    }

    /// Returns a compact human-readable alignment label (`\an8`, `\an2`, etc.) for a resolved numpad value.
    pub fn format_align_label(align: u8) -> String {
        match align {
            7 => "↖ \\an7".into(),
            8 => "↑ \\an8".into(),
            9 => "↗ \\an9".into(),
            4 => "← \\an4".into(),
            5 => "· \\an5".into(),
            6 => "→ \\an6".into(),
            1 => "↙ \\an1".into(),
            3 => "↘ \\an3".into(),
            2 => "\\an2".into(),
            n => format!("\\an{n}"),
        }
    }

    /// Returns a compact human-readable alignment label (`\an8`, `\an2`, etc.).
    pub fn alignment_chip_label(&self) -> String {
        Self::format_align_label(self.style.alignment.unwrap_or(2))
    }
}

/// Computes Browse / Desktop row visual summary (merging `[V4+ Styles]` + inline overrides).
pub fn summarize_cue_row_style(cue: &Cue, sub: &Subtitle) -> CueRowStyleSummary {
    let env = CueStyleEnvelope::extract(cue, sub);
    let base = resolve_base_style(cue, sub);

    let effective_color = env
        .style
        .color
        .or_else(|| base.map(|b| b.primary_color).filter(|&c| !is_default_white(c)));
    let italic = env.style.italic || base.is_some_and(|b| b.italic);
    let bold = env.style.bold || base.is_some_and(|b| b.bold);
    let underline = env.style.underline || base.is_some_and(|b| b.underline);
    let alignment = env
        .style
        .alignment
        .or_else(|| base.map(|b| b.alignment))
        .unwrap_or(2);

    let mut badges: Vec<String> = Vec::new();
    if let Some(ref st_name) = env.style.ass_style_name {
        badges.push(st_name.clone());
    }
    match alignment {
        7 => badges.push("↖7".into()),
        8 => badges.push("↑8".into()),
        9 => badges.push("↗9".into()),
        4 => badges.push("←4".into()),
        5 => badges.push("↕5".into()),
        6 => badges.push("→6".into()),
        1 => badges.push("↙1".into()),
        3 => badges.push("↘3".into()),
        _ => {}
    }
    if env.style.has_ass_fx() {
        badges.push("FX".into());
    }
    if env.is_multi_span {
        badges.push("Multi".into());
    }

    CueRowStyleSummary {
        clean_text: env.clean_text.replace('\n', " / "),
        display_color: effective_color.map(readable_dark_ui_color),
        italic,
        bold,
        underline,
        alignment,
        style_badge: badges.join(" · "),
        has_broken_tags: env.has_broken_tags,
    }
}

/// Toggles an inline style flag (`Italic`, `Bold`, `Underline`) safely across a cue's full `RichText`
/// without double-wrapping tags or destroying `{\an8}` / ASS FX prefixes.
pub fn toggle_cue_style_flag(raw: &str, flag: StyleFlag, prefers_ass: bool) -> String {
    if raw.trim().is_empty() {
        return raw.to_string();
    }
    let mut rt = RichText::parse(raw);
    let all_set = rt
        .spans
        .iter()
        .filter(|s| !s.text.trim().is_empty())
        .all(|s| match flag {
            StyleFlag::Italic => s.style.italic,
            StyleFlag::Bold => s.style.bold,
            StyleFlag::Underline => s.style.underline,
        });
    let target = !all_set;
    for span in &mut rt.spans {
        match flag {
            StyleFlag::Italic => span.style.italic = target,
            StyleFlag::Bold => span.style.bold = target,
            StyleFlag::Underline => span.style.underline = target,
        }
    }
    if prefers_ass {
        rt.to_ass_text()
    } else {
        rt.to_srt_html()
    }
}

/// Sets or clears a cue's inline foreground color across all spans cleanly.
pub fn set_cue_inline_color(raw: &str, color: Option<Color>, prefers_ass: bool) -> String {
    if raw.trim().is_empty() {
        return raw.to_string();
    }
    let mut rt = RichText::parse(raw);
    for span in &mut rt.spans {
        span.style.color = color;
    }
    if prefers_ass {
        rt.to_ass_text()
    } else {
        rt.to_srt_html()
    }
}

/// Sets or clears a cue's 9-grid alignment (`\an1..9`) while preserving ALL inner spans and FX tags.
pub fn set_cue_alignment(raw: &str, alignment: Option<u8>, prefers_ass: bool) -> String {
    if raw.trim().is_empty() {
        return raw.to_string();
    }
    let mut rt = RichText::parse(raw);
    rt.alignment = alignment.filter(|&a| (1..=9).contains(&a) && a != 2);
    if prefers_ass {
        rt.to_ass_text()
    } else {
        rt.to_srt_html()
    }
}

/// Repairs unbalanced HTML tags (`<i>...` missing `</i>`) while preserving `{\an8}` and ASS FX tags.
pub fn repair_cue_tags(raw: &str, prefers_ass: bool) -> String {
    let rt = RichText::parse(raw);
    if prefers_ass {
        rt.to_ass_text()
    } else {
        rt.to_srt_html()
    }
}

/// Strips all inline HTML and ASS tags from a cue, returning clean multi-line plain text.
pub fn clear_cue_inline_styles(raw: &str) -> String {
    RichText::parse(raw).to_plain_text()
}

/// Computes the rich multi-cue, multi-span live video subtitle overlay active at `playhead_ms`.
///
/// - Resolves each cue's ASS `[V4+ Styles]` defaults merged with inline HTML/ASS overrides.
/// - Preserves independent 9-grid (`\an1`–`\an9`) and `\pos(x,y)` placement for simultaneous overlapping cues.
/// - Splits multi-line cues into per-line span sequences with real foreground colors, bold, italic, and underline.
pub fn compute_rich_video_overlay_at(sub: &Subtitle, playhead_ms: i64) -> RichVideoOverlay {
    let play_res_x = sub
        .metadata
        .get("play_res_x")
        .or_else(|| sub.metadata.get("PlayResX"))
        .and_then(|v| v.trim().parse::<f32>().ok())
        .filter(|&v| v > 16.0)
        .unwrap_or(1920.0);
    let play_res_y = sub
        .metadata
        .get("play_res_y")
        .or_else(|| sub.metadata.get("PlayResY"))
        .and_then(|v| v.trim().parse::<f32>().ok())
        .filter(|&v| v > 16.0)
        .unwrap_or(1080.0);

    let mut cues: Vec<RichOverlayCue> = Vec::new();

    for cue in &sub.cues {
        if cue.is_comment {
            continue;
        }
        let cs = cue.start.as_millis_rounded();
        let ce = cue.end.as_millis_rounded();
        if playhead_ms < cs || playhead_ms > ce {
            continue;
        }
        let rt = RichText::parse(&cue.text);
        let plain_text = rt.to_plain_text().trim().to_string();
        if plain_text.is_empty() {
            continue;
        }

        let base = resolve_base_style(cue, sub);
        let base_color = base.map(|b| b.primary_color).unwrap_or(Color::WHITE);
        let base_bold = base.is_some_and(|b| b.bold);
        let base_italic = base.is_some_and(|b| b.italic);
        let base_underline = base.is_some_and(|b| b.underline);
        let an = rt
            .alignment
            .or_else(|| base.map(|b| b.alignment))
            .unwrap_or(2);

        let align_v = match an {
            7..=9 => 2, // Top
            4..=6 => 1, // Middle
            _ => 0,     // Bottom
        };
        let align_h = match an {
            1 | 4 | 7 => 0, // Left
            3 | 6 | 9 => 2, // Right
            _ => 1,         // Center
        };
        let (has_pos, pos_x_ratio, pos_y_ratio) = if let Some((px, py)) = rt.position {
            (
                true,
                (px as f32 / play_res_x).clamp(0.05, 0.95),
                (py as f32 / play_res_y).clamp(0.06, 0.94),
            )
        } else {
            (false, 0.5, 0.9)
        };

        // Split spans on `\n` into styled visual lines
        let mut lines: Vec<RichOverlayLine> = vec![RichOverlayLine { spans: Vec::new() }];
        for span in &rt.spans {
            let color = span.style.color.unwrap_or(base_color);
            let bold = span.style.bold || base_bold;
            let italic = span.style.italic || base_italic;
            let underline = span.style.underline || base_underline;
            let parts: Vec<&str> = span.text.split('\n').collect();
            for (p_idx, part) in parts.iter().enumerate() {
                if p_idx > 0 {
                    lines.push(RichOverlayLine { spans: Vec::new() });
                }
                if part.is_empty() {
                    continue;
                }
                if let Some(cur_line) = lines.last_mut() {
                    if let Some(prev_span) = cur_line.spans.last_mut()
                        && prev_span.color == color
                        && prev_span.bold == bold
                        && prev_span.italic == italic
                        && prev_span.underline == underline
                    {
                        prev_span.text.push_str(part);
                    } else {
                        cur_line.spans.push(RichOverlaySpan {
                            text: (*part).to_string(),
                            color,
                            bold,
                            italic,
                            underline,
                        });
                    }
                }
            }
        }
        lines.retain(|l| !l.spans.is_empty());
        if lines.is_empty() {
            continue;
        }

        cues.push(RichOverlayCue {
            align_h,
            align_v,
            has_pos,
            pos_x_ratio,
            pos_y_ratio,
            plain_text,
            lines,
        });
    }

    let active_count = cues.len();
    RichVideoOverlay { cues, active_count }
}

#[cfg(test)]
mod tests {
    use super::*;
    use subcore::time::Timestamp;

    #[test]
    fn extracts_and_recomposes_srt_color_italic_and_an8() {
        let mut sub = Subtitle::new();
        sub.source_format = Some("srt".into());
        sub.push_cue(
            Timestamp::from_millis(1000),
            Timestamp::from_millis(3000),
            "{\\an8}<font color=\"#FFE066\"><i>♪ در وجودم پیچیده‌ای ♪</i></font>",
        );
        let env = CueStyleEnvelope::extract(&sub.cues[0], &sub);
        assert_eq!(env.clean_text, "♪ در وجودم پیچیده‌ای ♪");
        assert!(env.style.italic);
        assert_eq!(env.style.alignment, Some(8));
        assert_eq!(env.style.color, Some(Color::rgb(0xFF, 0xE0, 0x66)));
        assert!(!env.is_multi_span);
        assert!(!env.has_broken_tags);

        let composed = env.compose("♪ متن جدید فارسی ♪");
        assert_eq!(
            composed,
            "{\\an8}<font color=\"#FFE066\"><i>♪ متن جدید فارسی ♪</i></font>"
        );
    }

    #[test]
    fn detects_and_repairs_unclosed_html_tags_from_real_fansubs() {
        let mut sub = Subtitle::new();
        sub.source_format = Some("srt".into());
        sub.push_cue(
            Timestamp::from_millis(0),
            Timestamp::from_millis(2000),
            "<i>-تمام شب زندونیش کردن...",
        );
        let env = CueStyleEnvelope::extract(&sub.cues[0], &sub);
        assert!(env.has_broken_tags);
        assert!(env.style.italic);
        assert_eq!(env.clean_text, "-تمام شب زندونیش کردن...");
        assert_eq!(
            repair_cue_tags(&sub.cues[0].text, false),
            "<i>-تمام شب زندونیش کردن...</i>"
        );
    }

    #[test]
    fn preserves_advanced_ass_fx_tags_including_clip_fad_and_transform() {
        let mut sub = Subtitle::new();
        sub.source_format = Some("ass".into());
        sub.push_cue(
            Timestamp::from_millis(0),
            Timestamp::from_millis(3000),
            "{\\an8\\fad(200,200)\\blur1.5\\clip(0,0,100,100)\\t(0,500,\\c&H0000FF&)\\c&H66E0FF&}تابلو",
        );
        let env = CueStyleEnvelope::extract(&sub.cues[0], &sub);
        assert!(env.prefers_ass);
        assert!(env.style.has_ass_fx());
        assert_eq!(env.style.alignment, Some(8));
        assert_eq!(env.style.color, Some(Color::rgb(0xFF, 0xE0, 0x66)));
        let recomposed = env.compose("تابلوی جدید");
        assert!(recomposed.contains("\\fad(200,200)"));
        assert!(recomposed.contains("\\blur1.5"));
        assert!(recomposed.contains("\\clip(0,0,100,100)"));
        assert!(recomposed.contains("\\t(0,500,\\c&H0000FF&)"));
        assert!(recomposed.contains("\\c&H66E0FF&"));
        assert!(recomposed.ends_with("تابلوی جدید"));
    }

    #[test]
    fn rich_video_overlay_separates_simultaneous_top_sign_and_bottom_dialogue() {
        let mut sub = Subtitle::new();
        sub.push_cue(
            Timestamp::from_millis(16_174),
            Timestamp::from_millis(20_130),
            "{\\an8}<font color=\"#67E8F9\">[شو رولین، دادستان ارشد]</font>",
        );
        sub.push_cue(
            Timestamp::from_millis(17_670),
            Timestamp::from_millis(18_440),
            "فهمیدم، فهمیدم",
        );

        let ov = compute_rich_video_overlay_at(&sub, 18_000);
        assert_eq!(ov.active_count, 2);
        assert_eq!(ov.cues[0].align_v, 2); // Top
        assert_eq!(ov.cues[0].lines[0].spans[0].color, Color::rgb(0x67, 0xE8, 0xF9));
        assert_eq!(ov.cues[1].align_v, 0); // Bottom
        assert_eq!(ov.cues[1].lines[0].spans[0].color, Color::WHITE);
    }

    #[test]
    fn multi_span_detection_and_alignment_mutation_preserves_inner_colors() {
        let mut sub = Subtitle::new();
        sub.push_cue(
            Timestamp::from_millis(0),
            Timestamp::from_millis(2000),
            "<font color=\"#FFE066\">سارا:</font> سلام به همه",
        );
        let env = CueStyleEnvelope::extract(&sub.cues[0], &sub);
        assert!(env.is_multi_span);

        let moved = set_cue_alignment(&sub.cues[0].text, Some(8), false);
        assert!(moved.starts_with("{\\an8}"));
        assert!(moved.contains("#FFE066"));
        assert!(moved.contains("سلام به همه"));

        let ov = compute_rich_video_overlay_at(&sub, 1000);
        assert_eq!(ov.cues[0].lines[0].spans.len(), 2);
        assert_eq!(ov.cues[0].lines[0].spans[0].color, Color::rgb(0xFF, 0xE0, 0x66));
        assert_eq!(ov.cues[0].lines[0].spans[1].color, Color::WHITE);
    }
}
