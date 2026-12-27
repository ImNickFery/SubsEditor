//! Structured rich-text AST and cross-format markup conversions.
//!
//! Instead of fragile regex replacements between SRT/HTML, WebVTT, ASS/SSA,
//! and MicroDVD tags, `subcore` parses inline formatting into typed [`Span`]
//! nodes and renders cleanly to any target format.

use crate::model::Color;
use crate::rtl::strip_bidi_controls;

/// Inline formatting state applied to a [`Span`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TextStyle {
    /// Italic (`<i>`, `{\i1}`, `{y:i}`).
    pub italic: bool,
    /// Bold (`<b>`, `{\b1}`, `{y:b}`).
    pub bold: bool,
    /// Underline (`<u>`, `{\u1}`, `{y:u}`).
    pub underline: bool,
    /// Strikeout (`<s>`, `{\s1}`, `{y:s}`).
    pub strikeout: bool,
    /// Optional foreground color.
    pub color: Option<Color>,
    /// Optional font family name.
    pub font_name: Option<String>,
    /// Optional font size.
    pub font_size: Option<i32>,
}

/// A styled segment of visible text inside a [`RichText`] document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    /// Literal text (using `\n` for line breaks).
    pub text: String,
    /// Active inline style.
    pub style: TextStyle,
}

/// Structured rich-text representation of a single cue's content.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RichText {
    /// Ordered sequence of styled spans.
    pub spans: Vec<Span>,
    /// Optional ASS alignment override (`\an1`–`\an9`).
    pub alignment: Option<u8>,
    /// Optional ASS absolute position override (`\pos(x,y)`).
    pub position: Option<(i32, i32)>,
    /// Preserved advanced ASS override commands (`\fad(...)`, `\move(...)`, `\blur`, `\bord`, `\3c`, `\clip`, `\t(...)`, etc.).
    pub extra_ass_tags: Vec<String>,
}

impl RichText {
    /// Parses mixed HTML (SRT/WebVTT) and ASS override tags into a [`RichText`] AST.
    pub fn parse(input: &str) -> Self {
        let mut rt = Self::default();
        let mut style = TextStyle::default();
        let mut stack: Vec<(String, TextStyle)> = Vec::new();
        let mut buf = String::new();

        let flush = |buf: &mut String, spans: &mut Vec<Span>, st: &TextStyle| {
            if !buf.is_empty() {
                if let Some(last) = spans.last_mut()
                    && last.style == *st
                {
                    last.text.push_str(buf);
                    buf.clear();
                    return;
                }
                spans.push(Span {
                    text: std::mem::take(buf),
                    style: st.clone(),
                });
            }
        };

        let bytes = input.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            match bytes[i] {
                // ASS / MicroDVD override block `{...}`
                b'{' => {
                    if let Some(rel_end) = input[i..].find('}') {
                        let tag = &input[i + 1..i + rel_end];
                        if tag.starts_with('\\') {
                            flush(&mut buf, &mut rt.spans, &style);
                            apply_ass_override(tag, &mut style, &mut rt);
                            i += rel_end + 1;
                            continue;
                        }
                        if let Some(rest) = tag
                            .strip_prefix("y:")
                            .or_else(|| tag.strip_prefix("Y:"))
                        {
                            flush(&mut buf, &mut rt.spans, &style);
                            for c in rest.chars() {
                                match c.to_ascii_lowercase() {
                                    'i' => style.italic = true,
                                    'b' => style.bold = true,
                                    'u' => style.underline = true,
                                    's' => style.strikeout = true,
                                    _ => {}
                                }
                            }
                            i += rel_end + 1;
                            continue;
                        }
                    }
                    buf.push('{');
                    i += 1;
                }
                // HTML / WebVTT tag `<...>` (strict validation so `< b and c >` is never eaten as `<b>`).
                b'<' => {
                    if let Some(rel_end) = input[i..].find('>') {
                        let raw_tag = input[i + 1..i + rel_end].trim();
                        if let Some((tag_name, tag_body, is_close)) = parse_valid_html_tag(raw_tag) {
                            flush(&mut buf, &mut rt.spans, &style);
                            if tag_name == "br" {
                                buf.push('\n');
                                flush(&mut buf, &mut rt.spans, &style);
                            } else if is_close {
                                if let Some(pos) =
                                    stack.iter().rposition(|(n, _)| n == &tag_name)
                                {
                                    // Restore only the closed tag's effect if other tags remain open (handles `<b><i>hi</b></i>`).
                                    let (_, prev) = stack.remove(pos);
                                    match tag_name.as_str() {
                                        "i" | "em" => style.italic = prev.italic,
                                        "b" | "strong" => style.bold = prev.bold,
                                        "u" => style.underline = prev.underline,
                                        "s" => style.strikeout = prev.strikeout,
                                        "font" => {
                                            style.color = prev.color;
                                            style.font_name = prev.font_name;
                                            style.font_size = prev.font_size;
                                        }
                                        _ => {}
                                    }
                                } else {
                                    match tag_name.as_str() {
                                        "i" | "em" => style.italic = false,
                                        "b" | "strong" => style.bold = false,
                                        "u" => style.underline = false,
                                        "s" => style.strikeout = false,
                                        "font" => {
                                            style.color = None;
                                            style.font_name = None;
                                            style.font_size = None;
                                        }
                                        _ => {}
                                    }
                                }
                            } else {
                                stack.push((tag_name.clone(), style.clone()));
                                match tag_name.as_str() {
                                    "i" | "em" => style.italic = true,
                                    "b" | "strong" => style.bold = true,
                                    "u" => style.underline = true,
                                    "s" => style.strikeout = true,
                                    "font" => apply_font_attrs(tag_body, &mut style),
                                    _ => {}
                                }
                            }
                            i += rel_end + 1;
                            continue;
                        }
                    }
                    buf.push('<');
                    i += 1;
                }
                // ASS line break escapes `\N`, `\n`, `\h`
                b'\\' if i + 1 < bytes.len() => {
                    match bytes[i + 1] {
                        b'N' | b'n' => {
                            buf.push('\n');
                            i += 2;
                        }
                        b'h' => {
                            buf.push('\u{00A0}');
                            i += 2;
                        }
                        _ => {
                            buf.push('\\');
                            i += 1;
                        }
                    }
                }
                _ => {
                    let ch = input[i..].chars().next().unwrap();
                    buf.push(ch);
                    i += ch.len_utf8();
                }
            }
        }
        flush(&mut buf, &mut rt.spans, &style);
        rt
    }

    /// Renders as plain visible text without any markup.
    pub fn to_plain_text(&self) -> String {
        let mut out = String::new();
        for span in &self.spans {
            out.push_str(&span.text);
        }
        out
    }

    /// Renders using SRT-compatible HTML tags (`{\an8}`, `<i>`, `<b>`, `<u>`, `<font color="...">`).
    pub fn to_srt_html(&self) -> String {
        let mut out = String::new();
        let mut ass_prefix = String::new();
        if let Some(an) = self.alignment {
            ass_prefix.push_str(&format!("\\an{an}"));
        }
        if let Some((x, y)) = self.position {
            ass_prefix.push_str(&format!("\\pos({x},{y})"));
        }
        for tag in &self.extra_ass_tags {
            ass_prefix.push_str(tag);
        }
        if !ass_prefix.is_empty() {
            out.push('{');
            out.push_str(&ass_prefix);
            out.push('}');
        }
        for span in &self.spans {
            if span.text.is_empty() {
                continue;
            }
            let st = &span.style;
            let has_font = st.color.is_some() || st.font_name.is_some() || st.font_size.is_some();
            if has_font {
                out.push_str("<font");
                if let Some(c) = st.color {
                    out.push_str(&format!(" color=\"{}\"", c.to_hex_rgb()));
                }
                if let Some(fnm) = &st.font_name {
                    out.push_str(&format!(" face=\"{fnm}\""));
                }
                if let Some(fs) = st.font_size {
                    out.push_str(&format!(" size=\"{fs}\""));
                }
                out.push('>');
            }
            if st.bold {
                out.push_str("<b>");
            }
            if st.italic {
                out.push_str("<i>");
            }
            if st.underline {
                out.push_str("<u>");
            }
            if st.strikeout {
                out.push_str("<s>");
            }
            out.push_str(&span.text);
            if st.strikeout {
                out.push_str("</s>");
            }
            if st.underline {
                out.push_str("</u>");
            }
            if st.italic {
                out.push_str("</i>");
            }
            if st.bold {
                out.push_str("</b>");
            }
            if has_font {
                out.push_str("</font>");
            }
        }
        out
    }

    /// Renders using ASS/SSA override tags (`{\i1}`, `{\b1}`, `{\an8}`, `\N`).
    pub fn to_ass_text(&self) -> String {
        let mut out = String::new();
        let mut prefix = String::new();
        if let Some(an) = self.alignment {
            prefix.push_str(&format!("\\an{an}"));
        }
        if let Some((x, y)) = self.position {
            prefix.push_str(&format!("\\pos({x},{y})"));
        }
        for tag in &self.extra_ass_tags {
            prefix.push_str(tag);
        }
        if !prefix.is_empty() {
            out.push('{');
            out.push_str(&prefix);
            out.push('}');
        }

        let mut cur = TextStyle::default();
        for span in &self.spans {
            let mut tags = String::new();
            let target = &span.style;
            if target.italic != cur.italic {
                tags.push_str(if target.italic { "\\i1" } else { "\\i0" });
            }
            if target.bold != cur.bold {
                tags.push_str(if target.bold { "\\b1" } else { "\\b0" });
            }
            if target.underline != cur.underline {
                tags.push_str(if target.underline { "\\u1" } else { "\\u0" });
            }
            if target.strikeout != cur.strikeout {
                tags.push_str(if target.strikeout { "\\s1" } else { "\\s0" });
            }
            if target.color != cur.color {
                if let Some(c) = target.color {
                    tags.push_str(&format!("\\c{}", c.to_ass_bgr()));
                } else {
                    tags.push_str("\\c");
                }
            }
            if target.font_name != cur.font_name {
                if let Some(ref f) = target.font_name {
                    tags.push_str(&format!("\\fn{f}"));
                } else {
                    tags.push_str("\\fn");
                }
            }
            if target.font_size != cur.font_size {
                if let Some(fs) = target.font_size {
                    tags.push_str(&format!("\\fs{fs}"));
                } else {
                    tags.push_str("\\fs");
                }
            }
            if !tags.is_empty() {
                out.push('{');
                out.push_str(&tags);
                out.push('}');
            }
            out.push_str(&span.text.replace('\n', "\\N"));
            cur = target.clone();
        }
        out
    }

    /// Renders as WebVTT cue text (`<i>`, `<b>`, `<u>`).
    pub fn to_vtt_text(&self) -> String {
        let mut out = String::new();
        for span in &self.spans {
            let st = &span.style;
            if st.bold {
                out.push_str("<b>");
            }
            if st.italic {
                out.push_str("<i>");
            }
            if st.underline {
                out.push_str("<u>");
            }
            out.push_str(&span.text);
            if st.underline {
                out.push_str("</u>");
            }
            if st.italic {
                out.push_str("</i>");
            }
            if st.bold {
                out.push_str("</b>");
            }
        }
        out
    }
}

/// Convenience helper: strips HTML, ASS, MicroDVD tags, and invisible BiDi controls.
pub fn strip_tags(input: &str) -> String {
    strip_bidi_controls(&RichText::parse(input).to_plain_text())
}

/// Convenience helper: converts ASS text to SRT HTML tags.
pub fn ass_to_srt_html(input: &str) -> String {
    RichText::parse(input).to_srt_html()
}

/// Convenience helper: converts SRT HTML text to ASS override tags.
pub fn srt_html_to_ass(input: &str) -> String {
    RichText::parse(input).to_ass_text()
}

/// Balances unclosed/stray HTML tags (`<i>`, `<b>`, `<u>`, `<s>`, `<font>`) in `input`.
pub fn fix_unbalanced_html_tags(input: &str) -> String {
    let rt = RichText::parse(input);
    rt.to_srt_html()
}

/// Splits an ASS override block (`\an8\t(0,500,\c&H0000FF&)\fad(200,200)`) on top-level `\`
/// without breaking nested commands inside parentheses like `\t(...)`.
fn split_ass_commands(tag: &str) -> Vec<&str> {
    let mut cmds = Vec::new();
    let bytes = tag.as_bytes();
    let mut depth = 0i32;
    let mut start: Option<usize> = None;
    for (idx, &b) in bytes.iter().enumerate() {
        match b {
            b'(' => depth += 1,
            b')' => depth = (depth - 1).max(0),
            b'\\' if depth == 0 => {
                if let Some(s) = start {
                    let piece = tag[s..idx].trim();
                    if !piece.is_empty() {
                        cmds.push(piece);
                    }
                }
                start = Some(idx + 1);
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        let piece = tag[s..].trim();
        if !piece.is_empty() {
            cmds.push(piece);
        }
    }
    cmds
}

fn apply_ass_override(tag: &str, style: &mut TextStyle, rt: &mut RichText) {
    for c in split_ass_commands(tag) {
        if c == "i1" {
            style.italic = true;
        } else if c == "i0" || c == "i" {
            style.italic = false;
        } else if c == "b1"
            || c.strip_prefix('b')
                .and_then(|r| r.parse::<u16>().ok())
                .is_some_and(|w| w >= 600)
        {
            style.bold = true;
        } else if c == "b0"
            || c == "b"
            || c.strip_prefix('b')
                .and_then(|r| r.parse::<u16>().ok())
                .is_some_and(|w| w < 600)
        {
            style.bold = false;
        } else if c == "u1" {
            style.underline = true;
        } else if c == "u0" || c == "u" {
            style.underline = false;
        } else if c == "s1" {
            style.strikeout = true;
        } else if c == "s0" || c == "s" {
            style.strikeout = false;
        } else if c == "r" {
            *style = TextStyle::default();
        } else if let Some(rest) = c.strip_prefix("an")
            && let Ok(n) = rest.parse::<u8>()
            && (1..=9).contains(&n)
        {
            rt.alignment = Some(n);
        } else if let Some(rest) = c.strip_prefix("pos(")
            && let Some(inner) = rest.strip_suffix(')')
            && let Some((xs, ys)) = inner.split_once(',')
            && let (Ok(x), Ok(y)) = (xs.trim().parse::<f64>(), ys.trim().parse::<f64>())
        {
            rt.position = Some((x.round() as i32, y.round() as i32));
        } else if c == "1c"
            || c == "c"
            || c.starts_with("1c&")
            || c.starts_with("c&")
            || c.starts_with("1c#")
            || c.starts_with("c#")
        {
            let rest = c.strip_prefix("1c").or_else(|| c.strip_prefix('c')).unwrap_or("");
            if rest.is_empty() {
                style.color = None;
            } else {
                style.color = Color::parse(rest);
            }
        } else if let Some(rest) = c.strip_prefix("fn") {
            style.font_name = if rest.is_empty() {
                None
            } else {
                Some(rest.to_string())
            };
        } else if let Some(rest) = c.strip_prefix("fs")
            && (rest.is_empty() || rest.bytes().all(|b| b.is_ascii_digit() || b == b'.'))
        {
            style.font_size = if rest.is_empty() {
                None
            } else {
                rest.parse::<f64>().ok().map(|v| v.round() as i32)
            };
        } else {
            // Preserve advanced ASS FX tags (\fad, \move, \blur, \bord, \shad, \3c, \4c, \alpha, \clip, \fscx, \t(...), \k...)
            let preserved = format!("\\{c}");
            if !rt.extra_ass_tags.contains(&preserved) {
                rt.extra_ass_tags.push(preserved);
            }
        }
    }
}

fn parse_valid_html_tag(raw_tag: &str) -> Option<(String, &str, bool)> {
    if raw_tag.is_empty() || raw_tag.contains('<') {
        return None;
    }
    let is_close = raw_tag.starts_with('/');
    let tag_body = raw_tag
        .trim_start_matches('/')
        .trim_end_matches('/')
        .trim();
    if tag_body.is_empty() || !tag_body.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let tag_name = tag_body
        .split(|c: char| c.is_whitespace() || c == '.')
        .next()?
        .to_ascii_lowercase();
    let rest = tag_body[tag_name.len()..].trim();

    let valid = match tag_name.as_str() {
        // Simple inline tags must not contain arbitrary prose like `< b and c >`.
        "i" | "b" | "u" | "s" | "em" | "strong" | "br" => rest.is_empty(),
        "font" => is_close || rest.is_empty() || rest.contains('='),
        "v" => is_close || !rest.is_empty(),
        "c" => is_close || rest.is_empty() || rest.starts_with('.'),
        _ => false,
    };
    if valid {
        Some((tag_name, tag_body, is_close))
    } else {
        None
    }
}

fn apply_font_attrs(tag_body: &str, style: &mut TextStyle) {
    let lower = tag_body.to_ascii_lowercase();
    if let Some(val) = extract_attr(tag_body, &lower, "color") {
        style.color = Color::parse(val);
    }
    if let Some(val) = extract_attr(tag_body, &lower, "face") {
        style.font_name = Some(val.to_string());
    }
    if let Some(val) = extract_attr(tag_body, &lower, "size") {
        style.font_size = val.parse::<i32>().ok();
    }
}

fn extract_attr<'a>(original: &'a str, lower: &str, name: &str) -> Option<&'a str> {
    let needle = format!("{name}=");
    let pos = lower.find(&needle)?;
    let after = &original[pos + needle.len()..];
    let trimmed = after.trim_start();
    if let Some(rest) = trimmed.strip_prefix('"') {
        let end = rest.find('"')?;
        Some(&rest[..end])
    } else if let Some(rest) = trimmed.strip_prefix('\'') {
        let end = rest.find('\'')?;
        Some(&rest[..end])
    } else {
        let end = trimmed
            .find(|c: char| c.is_whitespace() || c == '>')
            .unwrap_or(trimmed.len());
        Some(&trimmed[..end])
    }
}
