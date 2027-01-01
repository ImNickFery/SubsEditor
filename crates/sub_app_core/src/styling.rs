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
    /// Pure visible text (`\N` normalized to `\n`, zero HTML/ASS markup or `\p1` vector path noise).
    pub clean_text: String,
    /// Inline cue-level styling overrides.
    pub style: CueVisualStyle,
    /// `true` when visible spans inside this cue carry two or more distinct inline styles.
    pub is_multi_span: bool,
    /// `true` when the raw cue text contains unclosed or mismatched HTML tags (e.g. `<i>text` without `</i>`).
    pub has_broken_tags: bool,
    /// `true` when updates should serialize as ASS override syntax rather than SRT HTML.
    pub prefers_ass: bool,
    /// Highest non-zero ASS vector drawing scale (`\p1`, `\p2`, `\p4`...) present in this cue, if any.
    pub drawing_scale: Option<u8>,
}

impl CueStyleEnvelope {
    /// Returns `true` when this cue consists solely of ASS vector drawing commands (`{\p1}...`)
    /// with no spoken dialogue text (e.g. rounded background boxes, signs, or vector logos).
    pub fn is_drawing_only(&self) -> bool {
        self.drawing_scale.is_some() && self.clean_text.trim().is_empty()
    }
}

/// Resolved visual properties for displaying a cue cleanly in Browse / Desktop tables.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CueRowStyleSummary {
    /// Tag-free single-line display text.
    pub clean_text: String,
    /// Tag-free display text preserving real line breaks (up to 2 visual lines) for Browse rows.
    pub multiline_text: String,
    /// Number of visible lines in `multiline_text` (`1` or `2`).
    pub line_count: usize,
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
    /// Compact badge label (e.g. `"↑"`, `"Sign"`, `"Draw"`, `"FX"`, `"Multi"`), empty for plain cues.
    pub style_badge: String,
    /// `true` when unbalanced HTML tags were detected.
    pub has_broken_tags: bool,
    /// `true` when this cue is a pure ASS vector drawing shape (`{\p1}`..`{\pN}`).
    pub is_drawing: bool,
    /// Highest ASS vector drawing scale (`\p1`..`\pN`) when `is_drawing` is true.
    pub drawing_scale: Option<u8>,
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

/// Parses a single top-level ASS command for vector drawing mode (`\p1`, `\p2`, `\p4`, `\p0`, `\p`).
/// Explicitly rejects `\pos(...)`, `\pbo...`, and `\pb...`.
fn parse_ass_drawing_cmd(cmd: &str) -> Option<u8> {
    let rest = cmd.strip_prefix('p')?;
    let trimmed = rest.trim();
    if trimmed.is_empty() {
        return Some(0);
    }
    if !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n = trimmed.parse::<u32>().unwrap_or(1);
    Some(n.min(255) as u8)
}

/// Scans an ASS `{...}` override block (without braces) for top-level `\p<n>` commands
/// while ignoring nested commands inside parentheses such as `\t(...)`.
fn update_drawing_scale_from_block(block: &str, drawing_scale: &mut u8, max_scale: &mut Option<u8>) {
    let bytes = block.as_bytes();
    let mut depth = 0i32;
    let mut start: Option<usize> = None;
    let mut handle_cmd = |cmd: &str| {
        if let Some(scale) = parse_ass_drawing_cmd(cmd) {
            *drawing_scale = scale;
            if scale > 0 {
                *max_scale = Some(max_scale.map_or(scale, |prev| prev.max(scale)));
            }
        }
    };
    for (idx, &b) in bytes.iter().enumerate() {
        match b {
            b'(' => depth += 1,
            b')' => depth = (depth - 1).max(0),
            b'\\' if depth == 0 => {
                if let Some(s) = start {
                    handle_cmd(block[s..idx].trim());
                }
                start = Some(idx + 1);
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        handle_cmd(block[s..].trim());
    }
}

/// Strips ASS vector drawing segments (`{\p1}m 22 0 l ...` until `{\p0}` or end-of-cue)
/// from `raw`, returning `(visible_text_with_non_drawing_tags, max_drawing_scale)`.
///
/// Leaves `\pos(...)`, `\pbo`, and normal cues completely untouched.
pub fn strip_ass_drawing_segments(raw: &str) -> (String, Option<u8>) {
    if !raw.contains("\\p") {
        return (raw.to_string(), None);
    }
    let mut out = String::with_capacity(raw.len());
    let mut drawing_scale = 0u8;
    let mut max_scale: Option<u8> = None;
    let bytes = raw.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] == b'{'
            && let Some(rel_end) = raw[i..].find('}')
        {
            let inner = &raw[i + 1..i + rel_end];
            if inner.starts_with('\\') {
                update_drawing_scale_from_block(inner, &mut drawing_scale, &mut max_scale);
                if drawing_scale == 0 {
                    out.push_str(&raw[i..=i + rel_end]);
                }
                i += rel_end + 1;
                continue;
            }
        }
        let ch = raw[i..].chars().next().unwrap();
        if drawing_scale == 0 {
            out.push(ch);
        }
        i += ch.len_utf8();
    }
    (out, max_scale)
}

/// Returns `true` when `raw` is a pure ASS vector drawing cue (`{\p1}`..`{\pN}`) with no spoken text
/// (e.g. background boxes, vector signs, or logos drawn with `m x y l ... b ...` path commands).
pub fn is_ass_drawing_only_cue(raw: &str) -> bool {
    if !raw.contains("\\p") {
        return false;
    }
    let (visible, scale) = strip_ass_drawing_segments(raw);
    scale.is_some() && RichText::parse(&visible).to_plain_text().trim().is_empty()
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

/// Ensures bright subtitle colors (e.g. `#FFFFFF`, `#FFE066`, `#67E8F9`, `#86EFAC`) remain crisp
/// and legible on Soft Light white/paper cards (`#FFFFFF` / `#F3F4F6`) without altering stored colors.
pub fn readable_light_ui_color(c: Color) -> Color {
    let lum = 0.299 * (c.r as f32) + 0.587 * (c.g as f32) + 0.114 * (c.b as f32);
    if lum <= 118.0 {
        return Color { r: c.r, g: c.g, b: c.b, a: 255 };
    }
    // Preserve hue saturation while darkening bright yellows/cyans/greens/whites to readable ink
    let scale = (106.0 / lum).clamp(0.18, 0.72);
    Color {
        r: ((c.r as f32) * scale).round().clamp(16.0, 175.0) as u8,
        g: ((c.g as f32) * scale).round().clamp(16.0, 165.0) as u8,
        b: ((c.b as f32) * scale).round().clamp(16.0, 185.0) as u8,
        a: 255,
    }
}

/// Theme-aware readable subtitle UI ink (`SoftLight` vs `Dark`).
pub fn readable_ui_color_for_theme(c: Color, is_light: bool) -> Color {
    if is_light {
        readable_light_ui_color(c)
    } else {
        readable_dark_ui_color(c)
    }
}

/// Returns `true` when `c` is effectively pure default white (`#FFFFFF` / near-white).
fn is_default_white(c: Color) -> bool {
    c.r >= 248 && c.g >= 248 && c.b >= 248
}

impl CueStyleEnvelope {
    /// Extracts clean text and cue-level inline style envelope from `cue`.
    pub fn extract(cue: &Cue, sub: &Subtitle) -> Self {
        let (visible_raw, drawing_scale) = strip_ass_drawing_segments(&cue.text);
        let rt_visible = RichText::parse(&visible_raw);
        let clean_text = rt_visible.to_plain_text();
        let is_drawing_only = drawing_scale.is_some() && clean_text.trim().is_empty();
        // For pure ASS drawing cues, parse metadata (alignment, color, position, FX) from the full raw
        // cue so inspector chips remain accurate, while keeping `clean_text` empty (no raw coordinates).
        let rt_meta = if is_drawing_only {
            RichText::parse(&cue.text)
        } else {
            rt_visible
        };
        let visible_spans: Vec<&Span> = rt_meta
            .spans
            .iter()
            .filter(|s| !s.text.trim().is_empty())
            .collect();

        let first_style = visible_spans
            .first()
            .map(|s| s.style.clone())
            .unwrap_or_default();
        let is_multi_span = !is_drawing_only
            && visible_spans
                .iter()
                .skip(1)
                .any(|s| s.style != first_style);

        let ass_style_name = cue
            .style
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty() && !n.eq_ignore_ascii_case("default"))
            .map(ToString::to_string);

        let style = CueVisualStyle {
            italic: first_style.italic,
            bold: first_style.bold,
            underline: first_style.underline,
            strikeout: first_style.strikeout,
            color: first_style.color,
            font_name: first_style.font_name,
            font_size: first_style.font_size,
            alignment: rt_meta.alignment,
            position: rt_meta.position,
            extra_ass_tags: rt_meta.extra_ass_tags,
            ass_style_name,
        };

        Self {
            clean_text,
            style,
            is_multi_span,
            has_broken_tags: !is_drawing_only && detect_unbalanced_html_tags(&cue.text),
            prefers_ass: cue_prefers_ass(&cue.text, sub),
            drawing_scale,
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

    let is_drawing = env.is_drawing_only();
    let mut badges: Vec<String> = Vec::new();
    if let Some(ref st_name) = env.style.ass_style_name {
        badges.push(st_name.clone());
    }
    if is_drawing {
        badges.push("Draw".into());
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
    if env.style.has_ass_fx() && !is_drawing {
        badges.push("FX".into());
    }
    if env.is_multi_span {
        badges.push("Multi".into());
    }

    let lines: Vec<&str> = env
        .clean_text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let (multiline_text, line_count) = match lines.len() {
        0 => (String::new(), 1),
        1 => (lines[0].to_string(), 1),
        2 => (format!("{}\n{}", lines[0], lines[1]), 2),
        _ => (format!("{}\n{}", lines[0], lines[1..].join(" / ")), 2),
    };

    CueRowStyleSummary {
        clean_text: env.clean_text.replace('\n', " / "),
        multiline_text,
        line_count,
        display_color: effective_color.map(readable_dark_ui_color),
        italic,
        bold,
        underline,
        alignment,
        style_badge: badges.join(" · "),
        has_broken_tags: env.has_broken_tags,
        is_drawing,
        drawing_scale: env.drawing_scale,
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
/// Emits an explicit `\an2` override when the cue's resolved ASS base style has `base_alignment != 2`.
pub fn set_cue_alignment_with_base(
    raw: &str,
    alignment: Option<u8>,
    base_alignment: u8,
    prefers_ass: bool,
) -> String {
    if raw.trim().is_empty() {
        return raw.to_string();
    }
    let mut rt = RichText::parse(raw);
    rt.alignment = alignment.filter(|&a| (1..=9).contains(&a) && a != base_alignment);
    if prefers_ass {
        rt.to_ass_text()
    } else {
        rt.to_srt_html()
    }
}

/// Sets or clears a cue's 9-grid alignment (`\an1..9`) while preserving ALL inner spans and FX tags.
pub fn set_cue_alignment(raw: &str, alignment: Option<u8>, prefers_ass: bool) -> String {
    set_cue_alignment_with_base(raw, alignment, 2, prefers_ass)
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
        // Standard half-open interval [start, end): touching back-to-back cues
        // (e.g. cue1.end == 04:13.277 and cue2.start == 04:13.277) never stack on screen.
        if playhead_ms < cs || (ce > cs && playhead_ms >= ce) || (ce == cs && playhead_ms != cs) {
            continue;
        }
        // Strip ASS vector drawing commands (`{\p1}m 22 0 l ...`) so background shapes never
        // render as raw coordinate gibberish over the video preview.
        let (visible_raw, _) = strip_ass_drawing_segments(&cue.text);
        let rt = RichText::parse(&visible_raw);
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

// ---------------------------------------------------------------------------
// Phase 2: ASS [V4+ Styles] Manager, Smart Bulk Styling, Bilingual Inherit & Export Conversion
// ---------------------------------------------------------------------------

/// Smart pattern selector for one-tap Bulk Styling across a subtitle file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BulkStylePattern {
    /// Cues containing music note glyphs (`♪` or `♫`).
    Lyrics,
    /// Cues wrapped in square brackets (`[...]`) such as signs, locations, titles, and names.
    Signs,
    /// Cues wrapped in parentheses (`(...)`) such as scene notes and timestamps.
    Parentheticals,
    /// Cues styled as italic (`<i>` or `{\i1}`).
    ItalicCues,
    /// Every non-empty cue in the document.
    AllCues,
}

impl BulkStylePattern {
    /// Converts a UI integer selector (`0..=4`) into a [`BulkStylePattern`].
    pub const fn from_idx(idx: i32) -> Self {
        match idx {
            0 => Self::Lyrics,
            1 => Self::Signs,
            2 => Self::Parentheticals,
            3 => Self::ItalicCues,
            _ => Self::AllCues,
        }
    }

    /// Returns `true` when `cue` matches this pattern.
    pub fn matches(&self, cue: &Cue, sub: &Subtitle) -> bool {
        let env = CueStyleEnvelope::extract(cue, sub);
        if env.is_drawing_only() {
            return false;
        }
        let trimmed = env.clean_text.trim();
        if trimmed.is_empty() {
            return false;
        }
        match self {
            Self::Lyrics => trimmed.contains('♪') || trimmed.contains('♫'),
            Self::Signs => trimmed.starts_with('[') && trimmed.ends_with(']'),
            Self::Parentheticals => trimmed.starts_with('(') && trimmed.ends_with(')'),
            Self::ItalicCues => env.style.italic,
            Self::AllCues => true,
        }
    }
}

/// Bulk style mutation payload applied atomically to all matched cues.
#[derive(Debug, Clone, Default)]
pub struct BulkStyleSpec {
    /// Optional color action: `None` = keep unchanged, `Some(None)` = reset to default, `Some(Some(c))` = set color.
    pub color: Option<Option<Color>>,
    /// Optional alignment override (`1..=9`). `Some(2)` resets to default bottom-center.
    pub alignment: Option<u8>,
    /// Optional explicit italic flag.
    pub italic: Option<bool>,
    /// Optional explicit bold flag.
    pub bold: Option<bool>,
    /// Optional explicit underline flag.
    pub underline: Option<bool>,
    /// Optional ASS named `Style` assignment (e.g. `Some("Sign")`, `Some("Default")`).
    pub ass_style_name: Option<String>,
}

/// Ensures the subtitle contains a Persian-friendly `Default` ASS style when `sub.styles` is empty.
pub fn ensure_default_ass_style(sub: &mut Subtitle, default_font: &str) {
    if !sub.styles.is_empty() {
        return;
    }
    let font = if default_font.trim().is_empty() {
        "Vazirmatn"
    } else {
        default_font.trim()
    };
    sub.styles.push(StyleDef {
        name: "Default".to_string(),
        font_name: font.to_string(),
        font_size: 48,
        primary_color: Color::WHITE,
        outline_color: Color::BLACK,
        back_color: Color { r: 0, g: 0, b: 0, a: 140 },
        outline_x10: 22,
        shadow_x10: 10,
        alignment: 2,
        margin_l: 30,
        margin_r: 30,
        margin_v: 28,
        encoding: 178, // Arabic/Persian charset
        ..StyleDef::default()
    });
}

/// Returns a broadcast-ready ASS preset style (`"sign"`, `"lyrics"`, `"thought"`).
pub fn preset_ass_style(kind: &str, default_font: &str) -> StyleDef {
    let font = if default_font.trim().is_empty() {
        "Vazirmatn"
    } else {
        default_font.trim()
    };
    match kind {
        "sign" => StyleDef {
            name: "Sign".to_string(),
            font_name: font.to_string(),
            font_size: 44,
            primary_color: Color::rgb(0x67, 0xE8, 0xF9), // Crisp Cyan
            outline_color: Color::rgb(0x0B, 0x13, 0x20),
            back_color: Color { r: 0, g: 0, b: 0, a: 165 },
            bold: true,
            border_style: 1,
            outline_x10: 24,
            shadow_x10: 8,
            alignment: 8, // Top-Center
            margin_v: 24,
            encoding: 178,
            ..StyleDef::default()
        },
        "lyrics" => StyleDef {
            name: "Lyrics".to_string(),
            font_name: font.to_string(),
            font_size: 44,
            primary_color: Color::rgb(0xFF, 0xE0, 0x66), // Soft Yellow
            outline_color: Color::rgb(0x1A, 0x14, 0x05),
            back_color: Color { r: 0, g: 0, b: 0, a: 150 },
            italic: true,
            outline_x10: 20,
            shadow_x10: 10,
            alignment: 8, // Top-Center
            margin_v: 22,
            encoding: 178,
            ..StyleDef::default()
        },
        _ => StyleDef {
            name: "Thought".to_string(),
            font_name: font.to_string(),
            font_size: 46,
            primary_color: Color::rgb(0xD8, 0xB4, 0xFE), // Soft Lavender
            outline_color: Color::BLACK,
            back_color: Color { r: 0, g: 0, b: 0, a: 140 },
            italic: true,
            outline_x10: 20,
            shadow_x10: 10,
            alignment: 2,
            margin_v: 28,
            encoding: 178,
            ..StyleDef::default()
        },
    }
}

/// Inserts or updates a named ASS `StyleDef` (case-insensitive on `name`).
pub fn upsert_ass_style(sub: &mut Subtitle, style: StyleDef, default_font: &str) {
    ensure_default_ass_style(sub, default_font);
    if let Some(existing) = sub
        .styles
        .iter_mut()
        .find(|s| s.name.eq_ignore_ascii_case(&style.name))
    {
        *existing = style;
    } else {
        sub.styles.push(style);
    }
}

/// Deletes a named ASS `StyleDef` (refuses deleting `"Default"`), resetting cues using it back to `Default`.
pub fn delete_ass_style(sub: &mut Subtitle, name: &str) -> bool {
    if name.eq_ignore_ascii_case("default") {
        return false;
    }
    let before = sub.styles.len();
    sub.styles.retain(|s| !s.name.eq_ignore_ascii_case(name));
    if sub.styles.len() == before {
        return false;
    }
    for cue in &mut sub.cues {
        if cue
            .style
            .as_deref()
            .is_some_and(|s| s.eq_ignore_ascii_case(name))
        {
            cue.style = Some("Default".to_string());
        }
    }
    true
}

/// Counts how many cues currently reference `style_name` (empty/`None` counts toward `"Default"`).
pub fn count_cues_using_style(sub: &Subtitle, style_name: &str) -> usize {
    let is_def = style_name.eq_ignore_ascii_case("default");
    sub.cues
        .iter()
        .filter(|c| match c.style.as_deref() {
            Some(s) if !s.trim().is_empty() => s.eq_ignore_ascii_case(style_name),
            _ => is_def,
        })
        .count()
}

/// Counts how many cues match a [`BulkStylePattern`].
pub fn count_bulk_matches(sub: &Subtitle, pattern: BulkStylePattern) -> usize {
    sub.cues.iter().filter(|c| pattern.matches(c, sub)).count()
}

/// Counts how many cues across the document currently have unbalanced/broken HTML tags.
pub fn count_broken_tag_cues(sub: &Subtitle) -> usize {
    sub.cues
        .iter()
        .filter(|c| detect_unbalanced_html_tags(&c.text))
        .count()
}

/// Applies `spec` cleanly to every cue matching `pattern`. Returns the number of modified cues.
pub fn apply_bulk_style(
    sub: &mut Subtitle,
    pattern: BulkStylePattern,
    spec: &BulkStyleSpec,
) -> usize {
    let mut changed = 0usize;
    let is_ass_doc = matches!(
        sub.source_format.as_deref().map(str::to_ascii_lowercase).as_deref(),
        Some("ass" | "ssa")
    );
    let snapshot_styles: Vec<bool> = sub.cues.iter().map(|c| pattern.matches(c, sub)).collect();

    for (cue, matched) in sub.cues.iter_mut().zip(snapshot_styles) {
        if !matched {
            continue;
        }
        let mut modified = false;

        if let Some(ref style_name) = spec.ass_style_name {
            let trimmed = style_name.trim();
            if !trimmed.is_empty() && cue.style.as_deref() != Some(trimmed) {
                cue.style = Some(trimmed.to_string());
                modified = true;
            }
        }

        let has_inline_change = spec.color.is_some()
            || spec.alignment.is_some()
            || spec.italic.is_some()
            || spec.bold.is_some()
            || spec.underline.is_some();

        if has_inline_change {
            let prefers_ass = is_ass_doc
                || (!cue.text.contains('<')
                    && (cue.text.contains("{\\c")
                        || cue.text.contains("{\\1c")
                        || cue.text.contains("{\\i1")));
            let mut rt = RichText::parse(&cue.text);
            if let Some(an) = spec.alignment {
                rt.alignment = if (1..=9).contains(&an) && an != 2 {
                    Some(an)
                } else {
                    None
                };
            }
            for span in &mut rt.spans {
                if let Some(col_opt) = spec.color {
                    span.style.color = col_opt;
                }
                if let Some(it) = spec.italic {
                    span.style.italic = it;
                }
                if let Some(bd) = spec.bold {
                    span.style.bold = bd;
                }
                if let Some(ul) = spec.underline {
                    span.style.underline = ul;
                }
            }
            let next = if prefers_ass {
                rt.to_ass_text()
            } else {
                rt.to_srt_html()
            };
            if next != cue.text {
                cue.text = next;
                modified = true;
            }
        }

        if modified {
            changed += 1;
        }
    }
    changed
}

/// Repairs unbalanced HTML tags across the whole subtitle document. Returns count of fixed cues.
pub fn repair_all_broken_tags(sub: &mut Subtitle) -> usize {
    let mut fixed = 0usize;
    let is_ass_doc = matches!(
        sub.source_format.as_deref().map(str::to_ascii_lowercase).as_deref(),
        Some("ass" | "ssa")
    );
    for cue in &mut sub.cues {
        if !detect_unbalanced_html_tags(&cue.text) {
            continue;
        }
        let next = repair_cue_tags(&cue.text, is_ass_doc);
        if next != cue.text {
            cue.text = next;
            fixed += 1;
        }
    }
    fixed
}

/// Strips all inline styles across every cue in `sub` (and resets ASS `Style` to `None`).
/// Preserves pure ASS vector drawing cues untouched so background shapes aren't corrupted into plain text.
pub fn clear_all_cue_styles(sub: &mut Subtitle) -> usize {
    let mut cleared = 0usize;
    for cue in &mut sub.cues {
        if is_ass_drawing_only_cue(&cue.text) {
            continue;
        }
        let plain = clear_cue_inline_styles(&cue.text);
        let style_reset = cue
            .style
            .as_deref()
            .is_some_and(|s| !s.is_empty() && !s.eq_ignore_ascii_case("default"));
        if plain != cue.text || style_reset {
            cue.text = plain;
            if style_reset {
                cue.style = Some("Default".to_string());
            }
            cleared += 1;
        }
    }
    cleared
}

/// Extracts an inheritable [`CueVisualStyle`] from an aligned bilingual reference cue
/// (merging the reference's ASS `[V4+ Styles]` non-default color/italic/bold/alignment + inline tags).
pub fn extract_inheritable_ref_style(ref_cue: &Cue, ref_sub: &Subtitle) -> Option<CueVisualStyle> {
    let env = CueStyleEnvelope::extract(ref_cue, ref_sub);
    let base = resolve_base_style(ref_cue, ref_sub);
    let mut st = env.style;
    if st.color.is_none()
        && let Some(b) = base
        && !is_default_white(b.primary_color)
    {
        st.color = Some(b.primary_color);
    }
    if !st.italic && base.is_some_and(|b| b.italic) {
        st.italic = true;
    }
    if !st.bold && base.is_some_and(|b| b.bold) {
        st.bold = true;
    }
    if !st.underline && base.is_some_and(|b| b.underline) {
        st.underline = true;
    }
    if st.alignment.is_none()
        && let Some(b) = base
        && b.alignment != 2
    {
        st.alignment = Some(b.alignment);
    }
    if st.has_any_inline() || st.ass_style_name.is_some() {
        Some(st)
    } else {
        None
    }
}

/// Syncs styling (color, italic, bold, underline, `\an1..9`, ASS FX, and referenced `StyleDef`)
/// from aligned reference cues onto all translated non-empty cues in `target` that don't yet carry their own styling.
pub fn sync_styles_from_reference(target: &mut Subtitle, reference: &Subtitle) -> usize {
    let mut updated = 0usize;
    let is_ass_doc = matches!(
        target.source_format.as_deref().map(str::to_ascii_lowercase).as_deref(),
        Some("ass" | "ssa")
    );
    let mut styles_to_copy: Vec<String> = Vec::new();
    let mut probe_doc = Subtitle::new();
    probe_doc.styles = target.styles.clone();
    probe_doc.source_format = target.source_format.clone();

    for tc in &mut target.cues {
        if tc.text.trim().is_empty() || is_ass_drawing_only_cue(&tc.text) {
            continue;
        }
        let ts = tc.start.as_millis_rounded();
        let te = tc.end.as_millis_rounded();
        let best_ref = reference
            .cues
            .iter()
            .filter(|rc| !is_ass_drawing_only_cue(&rc.text))
            .filter_map(|rc| {
                let rs = rc.start.as_millis_rounded();
                let re = rc.end.as_millis_rounded();
                let ov = (te.min(re) - ts.max(rs)).max(0);
                (ov > 0).then_some((ov, rc))
            })
            .max_by_key(|(ov, _)| *ov)
            .map(|(_, rc)| rc);

        let Some(rc) = best_ref else {
            continue;
        };
        let Some(ref_style) = extract_inheritable_ref_style(rc, reference) else {
            continue;
        };
        let cur_env = CueStyleEnvelope::extract(tc, &probe_doc);
        if cur_env.is_multi_span || cur_env.style.has_any_inline() {
            continue;
        }
        let new_env = CueStyleEnvelope {
            clean_text: cur_env.clean_text.clone(),
            style: ref_style.clone(),
            is_multi_span: false,
            has_broken_tags: false,
            prefers_ass: is_ass_doc,
            drawing_scale: None,
        };
        let composed = new_env.compose(&cur_env.clean_text);
        let mut cue_changed = false;
        if composed != tc.text {
            tc.text = composed;
            cue_changed = true;
        }
        if let Some(ref sn) = ref_style.ass_style_name
            && tc.style.as_deref() != Some(sn.as_str())
        {
            tc.style = Some(sn.clone());
            styles_to_copy.push(sn.clone());
            cue_changed = true;
        }
        if cue_changed {
            updated += 1;
        }
    }

    // Copy any referenced ASS StyleDef from `reference` into `target` so style names never dangle
    for sn in styles_to_copy {
        if target.find_style(&sn).is_none()
            && let Some(ref_def) = reference.find_style(&sn)
        {
            target.styles.push(ref_def.clone());
        }
    }
    updated
}

/// Prepares a cloned [`Subtitle`] for clean cross-format export (`"srt"`, `"ass"`, `"vtt"`)
/// with optional full style stripping (`strip_styles = true` for plain TV-safe output).
pub fn prepare_subtitle_for_export(
    source: &Subtitle,
    target_fmt: &str,
    strip_styles: bool,
    default_font: &str,
) -> Subtitle {
    let mut out = source.clone();

    if strip_styles {
        out.cues.retain(|c| !is_ass_drawing_only_cue(&c.text));
        for cue in &mut out.cues {
            let (visible, _) = strip_ass_drawing_segments(&cue.text);
            cue.text = clear_cue_inline_styles(&visible);
            cue.style = None;
        }
        out.styles.clear();
        return out;
    }

    match target_fmt {
        "ass" | "ssa" => {
            ensure_default_ass_style(&mut out, default_font);
            for cue in &mut out.cues {
                if is_ass_drawing_only_cue(&cue.text) {
                    continue;
                }
                if cue.text.contains('<') && cue.text.contains('>') {
                    cue.text = RichText::parse(&cue.text).to_ass_text();
                }
            }
        }
        "vtt" => {
            out.cues.retain(|c| !is_ass_drawing_only_cue(&c.text));
            for cue in &mut out.cues {
                let (visible, _) = strip_ass_drawing_segments(&cue.text);
                if visible.contains("{\\") || visible.contains('<') || visible != cue.text {
                    cue.text = RichText::parse(&visible).to_vtt_text();
                }
            }
        }
        "srt" => {
            // Exporting to SRT: drop pure ASS vector drawing shapes (`{\p1}m ...`) which SRT cannot render,
            // and fold non-Default ASS StyleDef properties into SRT HTML.
            out.cues.retain(|c| !is_ass_drawing_only_cue(&c.text));
            let base_styles = out.styles.clone();
            for cue in &mut out.cues {
                let (visible, _) = strip_ass_drawing_segments(&cue.text);
                let mut rt = RichText::parse(&visible);
                let has_ass_tags = visible.contains("{\\") || visible.contains("\\N") || visible != cue.text;
                let named_style = cue
                    .style
                    .as_deref()
                    .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("default"))
                    .and_then(|name| {
                        base_styles
                            .iter()
                            .find(|st| st.name.eq_ignore_ascii_case(name))
                    });

                if let Some(st) = named_style {
                    if rt.alignment.is_none() && st.alignment != 2 {
                        rt.alignment = Some(st.alignment);
                    }
                    for span in &mut rt.spans {
                        if span.style.color.is_none() && !is_default_white(st.primary_color) {
                            span.style.color = Some(st.primary_color);
                        }
                        if st.italic {
                            span.style.italic = true;
                        }
                        if st.bold {
                            span.style.bold = true;
                        }
                        if st.underline {
                            span.style.underline = true;
                        }
                    }
                    rt.extra_ass_tags.clear();
                    rt.position = None;
                    cue.text = rt.to_srt_html();
                } else if has_ass_tags {
                    rt.extra_ass_tags.clear();
                    rt.position = None;
                    cue.text = rt.to_srt_html();
                }
            }
        }
        _ => {
            // Other formats (SBV, TTML, MicroDVD, SubViewer): preserve cues cleanly without injecting SRT HTML
        }
    }

    out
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

    #[test]
    fn phase2_bulk_style_ass_presets_inherit_and_cross_format_export() {
        let mut sub = Subtitle::new();
        sub.source_format = Some("srt".into());
        sub.push_cue(Timestamp::from_millis(0), Timestamp::from_millis(2000), "♪ در وجودم پیچیده‌ای ♪");
        sub.push_cue(Timestamp::from_millis(2100), Timestamp::from_millis(4000), "[شو رولین، دادستان ارشد]");
        sub.push_cue(Timestamp::from_millis(4100), Timestamp::from_millis(6000), "<i>-تمام شب زندونیش کردن...");

        assert_eq!(count_bulk_matches(&sub, BulkStylePattern::Lyrics), 1);
        assert_eq!(count_bulk_matches(&sub, BulkStylePattern::Signs), 1);
        assert_eq!(count_broken_tag_cues(&sub), 1);

        // Create Sign ASS style & bulk apply to [Signs]
        let sign_st = preset_ass_style("sign", "Vazirmatn");
        upsert_ass_style(&mut sub, sign_st, "Vazirmatn");
        assert_eq!(sub.styles.len(), 2); // Default + Sign

        let changed = apply_bulk_style(
            &mut sub,
            BulkStylePattern::Lyrics,
            &BulkStyleSpec {
                color: Some(Some(Color::rgb(0xFF, 0xE0, 0x66))),
                alignment: Some(8),
                italic: Some(true),
                ..BulkStyleSpec::default()
            },
        );
        assert_eq!(changed, 1);
        assert!(sub.cues[0].text.contains("{\\an8}"));
        assert!(sub.cues[0].text.contains("#FFE066"));
        assert!(sub.cues[0].text.contains("<i>"));

        assert_eq!(repair_all_broken_tags(&mut sub), 1);
        assert_eq!(sub.cues[2].text, "<i>-تمام شب زندونیش کردن...</i>");

        // Export to ASS converts HTML to ASS overrides and keeps Persian Default style
        let ass_doc = prepare_subtitle_for_export(&sub, "ass", false, "Vazirmatn");
        assert!(ass_doc.cues[0].text.contains("\\c&H66E0FF&"));
        assert!(ass_doc.cues[0].text.contains("\\an8"));

        // Strip Styles export produces 100% clean plain text
        let plain_doc = prepare_subtitle_for_export(&sub, "srt", true, "Vazirmatn");
        assert_eq!(plain_doc.cues[0].text, "♪ در وجودم پیچیده‌ای ♪");
        assert_eq!(plain_doc.cues[2].text, "-تمام شب زندونیش کردن...");
    }

    #[test]
    fn touching_back_to_back_cues_never_stack_at_exact_boundary() {
        let mut sub = Subtitle::new();
        sub.push_cue(
            Timestamp::from_millis(250_000),
            Timestamp::from_millis(253_277),
            "خط اول",
        );
        sub.push_cue(
            Timestamp::from_millis(253_277),
            Timestamp::from_millis(256_500),
            "خط دوم\nسطر دوم",
        );

        let before = compute_rich_video_overlay_at(&sub, 253_276);
        assert_eq!(before.active_count, 1);
        assert_eq!(before.cues[0].lines[0].plain_text(), "خط اول");

        let exact = compute_rich_video_overlay_at(&sub, 253_277);
        assert_eq!(exact.active_count, 1);
        assert_eq!(exact.cues[0].lines.len(), 2);
        assert_eq!(exact.cues[0].lines[0].plain_text(), "خط دوم");

        let after_end = compute_rich_video_overlay_at(&sub, 256_500);
        assert_eq!(after_end.active_count, 0);

        let row = summarize_cue_row_style(&sub.cues[1], &sub);
        assert_eq!(row.line_count, 2);
        assert_eq!(row.multiline_text, "خط دوم\nسطر دوم");
        assert_eq!(row.clean_text, "خط دوم / سطر دوم");
    }

    #[test]
    fn ass_vector_drawing_cues_are_detected_hidden_on_video_and_dropped_on_srt_export() {
        let mut sub = Subtitle::new();
        sub.source_format = Some("ass".into());
        let box_raw = "{\\an7\\pos(120,900)\\c&H444444&\\p1}m 22 0 l 498 0 b 510.2 0 520 9.8 520 22 l 520 84";
        sub.push_cue(Timestamp::from_millis(1000), Timestamp::from_millis(3000), box_raw);
        sub.cues[0].style = Some("Box".into());
        sub.push_cue(
            Timestamp::from_millis(1000),
            Timestamp::from_millis(3000),
            "{\\an5\\pos(380,940)}انفجار رو می‌بینی.",
        );
        sub.push_cue(
            Timestamp::from_millis(3500),
            Timestamp::from_millis(5000),
            "{\\p1}m 0 0 l 12 0 12 12{\\p0\\c&H66E0FF&}متن همراه شکل",
        );

        assert!(is_ass_drawing_only_cue(box_raw));
        // `\pos(...)` must NEVER be mistaken for `\p<n>`
        assert!(!is_ass_drawing_only_cue(&sub.cues[1].text));
        // Mixed drawing + text cue keeps the visible text and strips the path commands
        assert!(!is_ass_drawing_only_cue(&sub.cues[2].text));
        let (vis2, sc2) = strip_ass_drawing_segments(&sub.cues[2].text);
        assert_eq!(sc2, Some(1));
        assert_eq!(RichText::parse(&vis2).to_plain_text(), "متن همراه شکل");

        // Row summary flags pure drawing cue cleanly with `Draw` badge and empty raw coords
        let row0 = summarize_cue_row_style(&sub.cues[0], &sub);
        assert!(row0.is_drawing);
        assert_eq!(row0.drawing_scale, Some(1));
        assert!(row0.clean_text.is_empty());
        assert!(row0.style_badge.contains("Box"));
        assert!(row0.style_badge.contains("Draw"));

        // Video overlay at 1500ms renders ONLY the spoken dialogue (never raw `m 22 0 l ...`!)
        let ov = compute_rich_video_overlay_at(&sub, 1500);
        assert_eq!(ov.active_count, 1);
        assert_eq!(ov.cues[0].plain_text, "انفجار رو می‌بینی.");

        // Mixed cue overlay at 4000ms renders ONLY "متن همراه شکل"
        let ov2 = compute_rich_video_overlay_at(&sub, 4000);
        assert_eq!(ov2.active_count, 1);
        assert_eq!(ov2.cues[0].plain_text, "متن همراه شکل");

        // Exporting to ASS keeps the vector drawing cue intact; exporting to SRT drops it cleanly
        let ass_out = prepare_subtitle_for_export(&sub, "ass", false, "Vazirmatn");
        assert_eq!(ass_out.cues.len(), 3);
        assert_eq!(ass_out.cues[0].text, box_raw);

        let srt_out = prepare_subtitle_for_export(&sub, "srt", false, "Vazirmatn");
        assert_eq!(srt_out.cues.len(), 2);
        assert!(srt_out.cues.iter().all(|c| !c.text.contains("m 22 0")));
        assert!(srt_out.cues[1].text.contains("متن همراه شکل"));
        assert!(!srt_out.cues[1].text.contains("m 0 0"));
    }
}
