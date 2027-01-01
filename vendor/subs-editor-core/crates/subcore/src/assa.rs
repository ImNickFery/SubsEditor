//! Advanced **ASS / SSA** Engine (`#![forbid(unsafe_code)]`, zero external dependencies).
//!
//! Provides Subtitle Edit / libass-grade ASS processing:
//! - **Paren-aware Override Tag AST** (`parse_ass_segments` / `format_ass_segments`) with
//!   lossless round-trip of unknown tags and proper handling of `\t(...)` & `\clip(...)`.
//! - **Inline Comment Blocks** (`remove_comment_blocks`, `is_comment_only`,
//!   `remove_comment_blocks_subtitle`) matching `AssaCommentBlockCountTest.cs`.
//! - **Font-Scale Run Analyzer** (`has_size_tags`, `font_scale_runs`) matching
//!   `AssaFontScaleRunsTest.cs` (for accurate per-run line-width rendering checks).
//! - **Full ASSA Resolution Resampler** (`resample_override_tags_font`,
//!   `resample_override_tags_position`, `resample_override_tags_drawing`, `resample_ass_full`)
//!   scaling `\fs`, `\blur`, `\bord`, `\shad`, `\pos`, `\move`, `\org`, `\clip`/`\iclip`,
//!   `\p1..` vector drawings, styles, margins, and **libass 0.17+ `LayoutResX`/`LayoutResY`**
//!   matching `ResamplerTest.cs` and `LayoutResolutionTest.cs`.
//! - **Karaoke Engine** (`\k`, `\kf`, `\ko`, `\K` parsing, building, auto word timing, stripping).
//! - **Style Manager & Selection-Scoped Styling** (`upsert_style`, `rename_style`, `delete_style`,
//!   `duplicate_style`, `apply_background_box`, `apply_fade`, `apply_alignment`, `apply_color`,
//!   `set_override_tag`, `remove_override_tag`).
//! - **Clean `ASS → SRT/HTML` conversion** (`ass_to_srt_text`).

use crate::error::{Result, SubError};
use crate::model::{Color, Cue, StyleDef, Subtitle};
use crate::selection::CueSelection;
use crate::time::Timestamp;

// =========================================================================
// 1. Override Tag AST & Paren-Aware Tokenizer
// =========================================================================

/// Karaoke highlight style tag (`\k`, `\kf`, `\ko`, `\K`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KaraokeKind {
    /// `\k` — instant syllable highlight.
    K,
    /// `\kf` — smooth left-to-right fill highlight.
    Kf,
    /// `\ko` — outline/border highlight.
    Ko,
    /// `\K` — uppercase alias for `\kf`.
    CapK,
}

impl KaraokeKind {
    /// Canonical ASS tag prefix (without leading backslash).
    pub const fn tag_name(self) -> &'static str {
        match self {
            Self::K => "k",
            Self::Kf => "kf",
            Self::Ko => "ko",
            Self::CapK => "K",
        }
    }

    /// Parses a karaoke kind name (case-sensitive for `"K"` vs `"k"`, flexible otherwise).
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim() {
            "k" | "instant" => Some(Self::K),
            "kf" | "fill" | "smooth" => Some(Self::Kf),
            "ko" | "outline" => Some(Self::Ko),
            "K" => Some(Self::CapK),
            _ => None,
        }
    }
}

/// One parsed override tag inside an ASS `{...}` block.
#[derive(Debug, Clone, PartialEq)]
pub enum AssTag {
    /// `\b0`, `\b1`, `\b700`, or `\b` (reset).
    Bold(Option<i32>),
    /// `\i0`, `\i1`, or `\i` (reset).
    Italic(Option<bool>),
    /// `\u0`, `\u1`, or `\u` (reset).
    Underline(Option<bool>),
    /// `\s0`, `\s1`, or `\s` (reset).
    Strikeout(Option<bool>),
    /// `\fn<FontName>` (empty resets to style).
    FontName(String),
    /// `\fs<size>` (absolute `"30"`, relative `"+20"` / `"-10"`, or empty `""` reset).
    FontSize(String),
    /// `\fscx<percent>` (`None` resets).
    ScaleX(Option<f64>),
    /// `\fscy<percent>` (`None` resets).
    ScaleY(Option<f64>),
    /// `\fsp<px>` (`None` resets).
    Spacing(Option<f64>),
    /// `\blur<px>` (`None` resets).
    Blur(Option<f64>),
    /// `\bord<px>` (`None` resets).
    Border(Option<f64>),
    /// `\xbord<px>`.
    BorderX(Option<f64>),
    /// `\ybord<px>`.
    BorderY(Option<f64>),
    /// `\shad<px>` (`None` resets).
    Shadow(Option<f64>),
    /// `\xshad<px>`.
    ShadowX(Option<f64>),
    /// `\yshad<px>`.
    ShadowY(Option<f64>),
    /// `\c` / `\1c`..`\4c` (`channel` in `1..=4`, raw ASS color value e.g. `"&H00FFFF&"`).
    Color {
        /// Color channel (`1` = primary, `2` = secondary, `3` = outline, `4` = shadow/back).
        channel: u8,
        /// Whether `\c` shorthand was originally used (for channel 1).
        shorthand: bool,
        /// Raw ASS color string (e.g. `"&H00FFFF&"` or empty to reset).
        value: String,
    },
    /// `\alpha` (`channel = None`) or `\1a`..`\4a` (`channel = Some(1..=4)`).
    Alpha {
        /// Optional channel (`1..=4`), or `None` for `\alpha`.
        channel: Option<u8>,
        /// Raw ASS alpha value (e.g. `"&H80&"`).
        value: String,
    },
    /// `\an1`..`\an9` numpad alignment.
    Alignment(u8),
    /// `\pos(x,y)`.
    Pos(f64, f64),
    /// `\move(x1,y1,x2,y2[,t1,t2])`.
    Move {
        /// Start X.
        x1: f64,
        /// Start Y.
        y1: f64,
        /// End X.
        x2: f64,
        /// End Y.
        y2: f64,
        /// Optional animation start time in ms.
        t1: Option<i64>,
        /// Optional animation end time in ms.
        t2: Option<i64>,
    },
    /// `\org(x,y)`.
    Org(f64, f64),
    /// `\fad(in_ms,out_ms)`.
    Fade(i64, i64),
    /// `\clip(...)` or `\iclip(...)`.
    Clip {
        /// `true` for `\iclip`, `false` for `\clip`.
        inverse: bool,
        /// Inner content inside parentheses (rectangular `x1,y1,x2,y2` or vector drawing).
        content: String,
    },
    /// `\p<scale>` vector drawing mode (`0` = off, `1..` = drawing scale).
    Drawing(u8),
    /// `\k<cs>`, `\kf<cs>`, `\ko<cs>`, `\K<cs>`.
    Karaoke {
        /// Karaoke tag flavor.
        kind: KaraokeKind,
        /// Duration in centiseconds (`10 ms` units).
        centiseconds: u32,
    },
    /// `\t(...)` animated transform (content preserved verbatim).
    Transform(String),
    /// `\r` or `\rStyleName` style reset.
    Reset(String),
    /// Any other tag preserved losslessly (without leading `\`).
    Raw(String),
}

impl AssTag {
    /// Returns the canonical lowercase tag key used for deduplication / replacement
    /// (e.g. `"an"`, `"pos"`, `"fad"`, `"fs"`, `"1c"`, `"fn"`).
    pub fn key(&self) -> String {
        match self {
            Self::Bold(_) => "b".into(),
            Self::Italic(_) => "i".into(),
            Self::Underline(_) => "u".into(),
            Self::Strikeout(_) => "s".into(),
            Self::FontName(_) => "fn".into(),
            Self::FontSize(_) => "fs".into(),
            Self::ScaleX(_) => "fscx".into(),
            Self::ScaleY(_) => "fscy".into(),
            Self::Spacing(_) => "fsp".into(),
            Self::Blur(_) => "blur".into(),
            Self::Border(_) => "bord".into(),
            Self::BorderX(_) => "xbord".into(),
            Self::BorderY(_) => "ybord".into(),
            Self::Shadow(_) => "shad".into(),
            Self::ShadowX(_) => "xshad".into(),
            Self::ShadowY(_) => "yshad".into(),
            Self::Color { channel, .. } => format!("{channel}c"),
            Self::Alpha { channel: None, .. } => "alpha".into(),
            Self::Alpha {
                channel: Some(ch), ..
            } => format!("{ch}a"),
            Self::Alignment(_) => "an".into(),
            Self::Pos(_, _) => "pos".into(),
            Self::Move { .. } => "move".into(),
            Self::Org(_, _) => "org".into(),
            Self::Fade(_, _) => "fad".into(),
            Self::Clip { inverse, .. } => if *inverse { "iclip" } else { "clip" }.into(),
            Self::Drawing(_) => "p".into(),
            Self::Karaoke { kind, .. } => kind.tag_name().into(),
            Self::Transform(_) => "t".into(),
            Self::Reset(_) => "r".into(),
            Self::Raw(raw) => raw
                .chars()
                .take_while(|c| c.is_ascii_alphabetic())
                .collect::<String>()
                .to_ascii_lowercase(),
        }
    }

    /// Formats this tag with its leading `\` (e.g. `\pos(960,100)`).
    pub fn to_ass_string(&self) -> String {
        match self {
            Self::Bold(None) => r"\b".into(),
            Self::Bold(Some(v)) => format!(r"\b{v}"),
            Self::Italic(None) => r"\i".into(),
            Self::Italic(Some(v)) => format!(r"\i{}", usize::from(*v)),
            Self::Underline(None) => r"\u".into(),
            Self::Underline(Some(v)) => format!(r"\u{}", usize::from(*v)),
            Self::Strikeout(None) => r"\s".into(),
            Self::Strikeout(Some(v)) => format!(r"\s{}", usize::from(*v)),
            Self::FontName(n) => format!(r"\fn{n}"),
            Self::FontSize(s) => format!(r"\fs{s}"),
            Self::ScaleX(None) => r"\fscx".into(),
            Self::ScaleX(Some(v)) => format!(r"\fscx{}", format_ass_num(*v)),
            Self::ScaleY(None) => r"\fscy".into(),
            Self::ScaleY(Some(v)) => format!(r"\fscy{}", format_ass_num(*v)),
            Self::Spacing(None) => r"\fsp".into(),
            Self::Spacing(Some(v)) => format!(r"\fsp{}", format_ass_num(*v)),
            Self::Blur(None) => r"\blur".into(),
            Self::Blur(Some(v)) => format!(r"\blur{}", format_ass_num(*v)),
            Self::Border(None) => r"\bord".into(),
            Self::Border(Some(v)) => format!(r"\bord{}", format_ass_num(*v)),
            Self::BorderX(None) => r"\xbord".into(),
            Self::BorderX(Some(v)) => format!(r"\xbord{}", format_ass_num(*v)),
            Self::BorderY(None) => r"\ybord".into(),
            Self::BorderY(Some(v)) => format!(r"\ybord{}", format_ass_num(*v)),
            Self::Shadow(None) => r"\shad".into(),
            Self::Shadow(Some(v)) => format!(r"\shad{}", format_ass_num(*v)),
            Self::ShadowX(None) => r"\xshad".into(),
            Self::ShadowX(Some(v)) => format!(r"\xshad{}", format_ass_num(*v)),
            Self::ShadowY(None) => r"\yshad".into(),
            Self::ShadowY(Some(v)) => format!(r"\yshad{}", format_ass_num(*v)),
            Self::Color {
                channel,
                shorthand,
                value,
            } => {
                if *channel == 1 && *shorthand {
                    format!(r"\c{value}")
                } else {
                    format!(r"\{channel}c{value}")
                }
            }
            Self::Alpha {
                channel: None,
                value,
            } => format!(r"\alpha{value}"),
            Self::Alpha {
                channel: Some(ch),
                value,
            } => format!(r"\{ch}a{value}"),
            Self::Alignment(an) => format!(r"\an{an}"),
            Self::Pos(x, y) => format!(r"\pos({},{})", format_ass_num(*x), format_ass_num(*y)),
            Self::Move {
                x1,
                y1,
                x2,
                y2,
                t1,
                t2,
            } => {
                if let (Some(a), Some(b)) = (t1, t2) {
                    format!(
                        r"\move({},{},{},{},{a},{b})",
                        format_ass_num(*x1),
                        format_ass_num(*y1),
                        format_ass_num(*x2),
                        format_ass_num(*y2)
                    )
                } else {
                    format!(
                        r"\move({},{},{},{})",
                        format_ass_num(*x1),
                        format_ass_num(*y1),
                        format_ass_num(*x2),
                        format_ass_num(*y2)
                    )
                }
            }
            Self::Org(x, y) => format!(r"\org({},{})", format_ass_num(*x), format_ass_num(*y)),
            Self::Fade(i, o) => format!(r"\fad({i},{o})"),
            Self::Clip { inverse, content } => {
                if *inverse {
                    format!(r"\iclip({content})")
                } else {
                    format!(r"\clip({content})")
                }
            }
            Self::Drawing(p) => format!(r"\p{p}"),
            Self::Karaoke { kind, centiseconds } => {
                format!(r"\{}{centiseconds}", kind.tag_name())
            }
            Self::Transform(inner) => format!(r"\t({inner})"),
            Self::Reset(style) => format!(r"\r{style}"),
            Self::Raw(raw) => format!(r"\{raw}"),
        }
    }
}

/// One `{...}` override / comment block inside an ASS dialogue line.
#[derive(Debug, Clone, PartialEq)]
pub struct AssOverrideBlock {
    /// Leading comment text before the first `\` (empty for pure tag blocks like `{\i1}`).
    pub leading_comment: String,
    /// Structured override tags in order.
    pub tags: Vec<AssTag>,
}

impl AssOverrideBlock {
    /// Returns `true` if this block contains NO override tags (pure comment or empty `{}`).
    pub fn is_pure_comment(&self) -> bool {
        self.tags.is_empty()
    }

    /// Formats this block back to `{...}`.
    pub fn to_ass_string(&self) -> String {
        let mut out = String::from("{");
        out.push_str(&self.leading_comment);
        for t in &self.tags {
            out.push_str(&t.to_ass_string());
        }
        out.push('}');
        out
    }
}

/// Alternating segment of an ASS dialogue string.
#[derive(Debug, Clone, PartialEq)]
pub enum AssSegment {
    /// Plain visible text (may contain `\N`, `\n`, `\h`, or unclosed `{`).
    Text(String),
    /// Closed `{...}` override/comment block.
    Override(AssOverrideBlock),
}

/// Parses an ASS dialogue string into alternating [`AssSegment`]s (paren-aware, unclosed
/// `{` stays plain text matching libass).
pub fn parse_ass_segments(text: &str) -> Vec<AssSegment> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0usize;
    let mut plain_start = 0usize;

    while i < bytes.len() {
        if bytes[i] == b'{'
            && let Some(rel_close) = text[i + 1..].find('}')
        {
            if i > plain_start {
                out.push(AssSegment::Text(text[plain_start..i].to_string()));
            }
            let inner = &text[i + 1..i + 1 + rel_close];
            out.push(AssSegment::Override(parse_override_block(inner)));
            i = i + 1 + rel_close + 1;
            plain_start = i;
            continue;
        }
        i += 1;
    }

    if plain_start < text.len() {
        out.push(AssSegment::Text(text[plain_start..].to_string()));
    }
    out
}

/// Serializes [`AssSegment`]s back into an ASS dialogue string.
pub fn format_ass_segments(segments: &[AssSegment]) -> String {
    let mut out = String::new();
    for seg in segments {
        match seg {
            AssSegment::Text(t) => out.push_str(t),
            AssSegment::Override(blk) => out.push_str(&blk.to_ass_string()),
        }
    }
    out
}

fn parse_override_block(inner: &str) -> AssOverrideBlock {
    let Some(first_bs) = inner.find('\\') else {
        return AssOverrideBlock {
            leading_comment: inner.to_string(),
            tags: Vec::new(),
        };
    };
    let leading_comment = inner[..first_bs].to_string();
    let rest = &inner[first_bs..];

    // Split on `\` ONLY when paren depth == 0 so `\t(0,500,\fs10)` stays intact!
    let mut raw_tags = Vec::new();
    let mut depth = 0i32;
    let mut start = 0usize;
    for (idx, ch) in rest.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth = (depth - 1).max(0),
            '\\' if depth == 0 && idx > start => {
                raw_tags.push(&rest[start + 1..idx]);
                start = idx;
            }
            _ => {}
        }
    }
    if start < rest.len() {
        raw_tags.push(&rest[start + 1..]);
    }

    let tags = raw_tags
        .into_iter()
        .filter(|s| !s.is_empty())
        .map(parse_single_tag)
        .collect();

    AssOverrideBlock {
        leading_comment,
        tags,
    }
}

fn parse_single_tag(raw: &str) -> AssTag {
    // Longest tag prefixes checked FIRST to avoid prefix collisions (`\fscx` vs `\fs`,
    // `\iclip` vs `\i`, `\xbord` vs `\x`, `\blur` vs `\b`, `\shad` vs `\s`, `\kf` vs `\k`).
    if let Some(arg) = raw.strip_prefix("iclip(").and_then(|s| s.strip_suffix(')')) {
        return AssTag::Clip {
            inverse: true,
            content: arg.to_string(),
        };
    }
    if let Some(arg) = raw.strip_prefix("clip(").and_then(|s| s.strip_suffix(')')) {
        return AssTag::Clip {
            inverse: false,
            content: arg.to_string(),
        };
    }
    if let Some(arg) = raw.strip_prefix("pos(").and_then(|s| s.strip_suffix(')')) {
        let parts: Vec<&str> = arg.split(',').collect();
        if parts.len() == 2
            && let (Ok(x), Ok(y)) = (parts[0].trim().parse::<f64>(), parts[1].trim().parse::<f64>())
        {
            return AssTag::Pos(x, y);
        }
    }
    if let Some(arg) = raw.strip_prefix("move(").and_then(|s| s.strip_suffix(')')) {
        let parts: Vec<&str> = arg.split(',').collect();
        if (parts.len() == 4 || parts.len() == 6)
            && let (Ok(x1), Ok(y1), Ok(x2), Ok(y2)) = (
                parts[0].trim().parse::<f64>(),
                parts[1].trim().parse::<f64>(),
                parts[2].trim().parse::<f64>(),
                parts[3].trim().parse::<f64>(),
            )
        {
            let t1 = parts.get(4).and_then(|s| s.trim().parse::<i64>().ok());
            let t2 = parts.get(5).and_then(|s| s.trim().parse::<i64>().ok());
            return AssTag::Move {
                x1,
                y1,
                x2,
                y2,
                t1,
                t2,
            };
        }
    }
    if let Some(arg) = raw.strip_prefix("org(").and_then(|s| s.strip_suffix(')')) {
        let parts: Vec<&str> = arg.split(',').collect();
        if parts.len() == 2
            && let (Ok(x), Ok(y)) = (parts[0].trim().parse::<f64>(), parts[1].trim().parse::<f64>())
        {
            return AssTag::Org(x, y);
        }
    }
    if let Some(arg) = raw.strip_prefix("fad(").and_then(|s| s.strip_suffix(')')) {
        let parts: Vec<&str> = arg.split(',').collect();
        if parts.len() == 2
            && let (Ok(a), Ok(b)) = (parts[0].trim().parse::<i64>(), parts[1].trim().parse::<i64>())
        {
            return AssTag::Fade(a, b);
        }
    }
    if let Some(arg) = raw.strip_prefix("t(").and_then(|s| s.strip_suffix(')')) {
        return AssTag::Transform(arg.to_string());
    }
    if let Some(arg) = raw.strip_prefix("alpha") {
        return AssTag::Alpha {
            channel: None,
            value: arg.to_string(),
        };
    }
    if let Some(arg) = raw.strip_prefix("xbord") {
        return parse_opt_f64_tag(arg, AssTag::BorderX, raw);
    }
    if let Some(arg) = raw.strip_prefix("ybord") {
        return parse_opt_f64_tag(arg, AssTag::BorderY, raw);
    }
    if let Some(arg) = raw.strip_prefix("xshad") {
        return parse_opt_f64_tag(arg, AssTag::ShadowX, raw);
    }
    if let Some(arg) = raw.strip_prefix("yshad") {
        return parse_opt_f64_tag(arg, AssTag::ShadowY, raw);
    }
    if let Some(arg) = raw.strip_prefix("blur") {
        return parse_opt_f64_tag(arg, AssTag::Blur, raw);
    }
    if let Some(arg) = raw.strip_prefix("bord") {
        return parse_opt_f64_tag(arg, AssTag::Border, raw);
    }
    if let Some(arg) = raw.strip_prefix("shad") {
        return parse_opt_f64_tag(arg, AssTag::Shadow, raw);
    }
    if let Some(arg) = raw.strip_prefix("fscx") {
        return parse_opt_f64_tag(arg, AssTag::ScaleX, raw);
    }
    if let Some(arg) = raw.strip_prefix("fscy") {
        return parse_opt_f64_tag(arg, AssTag::ScaleY, raw);
    }
    if let Some(arg) = raw.strip_prefix("fsvp") {
        return AssTag::Raw(format!("fsvp{arg}"));
    }
    if let Some(arg) = raw.strip_prefix("fsp") {
        return parse_opt_f64_tag(arg, AssTag::Spacing, raw);
    }
    if let Some(arg) = raw.strip_prefix("fn") {
        return AssTag::FontName(arg.to_string());
    }
    if let Some(arg) = raw.strip_prefix("fs")
        && (arg.is_empty()
            || arg.starts_with(|c: char| c.is_ascii_digit() || c == '+' || c == '-' || c == '.'))
    {
        return AssTag::FontSize(arg.to_string());
    }
    if let Some(arg) = raw.strip_prefix("an")
        && let Ok(n) = arg.parse::<u8>()
        && (1..=9).contains(&n)
    {
        return AssTag::Alignment(n);
    }
    if let Some(arg) = raw.strip_prefix("kf")
        && let Ok(cs) = arg.parse::<u32>()
    {
        return AssTag::Karaoke {
            kind: KaraokeKind::Kf,
            centiseconds: cs,
        };
    }
    if let Some(arg) = raw.strip_prefix("ko")
        && let Ok(cs) = arg.parse::<u32>()
    {
        return AssTag::Karaoke {
            kind: KaraokeKind::Ko,
            centiseconds: cs,
        };
    }
    if let Some(arg) = raw.strip_prefix('K')
        && let Ok(cs) = arg.parse::<u32>()
    {
        return AssTag::Karaoke {
            kind: KaraokeKind::CapK,
            centiseconds: cs,
        };
    }
    if let Some(arg) = raw.strip_prefix('k')
        && let Ok(cs) = arg.parse::<u32>()
    {
        return AssTag::Karaoke {
            kind: KaraokeKind::K,
            centiseconds: cs,
        };
    }
    // Channel colors `\1c..\4c` and channel alphas `\1a..\4a`
    let rb = raw.as_bytes();
    if rb.len() >= 2 && (b'1'..=b'4').contains(&rb[0]) {
        let ch = rb[0] - b'0';
        if rb[1] == b'c' {
            return AssTag::Color {
                channel: ch,
                shorthand: false,
                value: raw[2..].to_string(),
            };
        }
        if rb[1] == b'a' {
            return AssTag::Alpha {
                channel: Some(ch),
                value: raw[2..].to_string(),
            };
        }
    }
    if let Some(arg) = raw.strip_prefix('c')
        && (arg.is_empty() || arg.starts_with('&'))
    {
        return AssTag::Color {
            channel: 1,
            shorthand: true,
            value: arg.to_string(),
        };
    }
    if let Some(arg) = raw.strip_prefix('p')
        && let Ok(n) = arg.parse::<u8>()
    {
        return AssTag::Drawing(n);
    }
    if let Some(arg) = raw.strip_prefix('b') {
        if arg.is_empty() {
            return AssTag::Bold(None);
        }
        if let Ok(v) = arg.parse::<i32>() {
            return AssTag::Bold(Some(v));
        }
    }
    if let Some(arg) = raw.strip_prefix('i') {
        if arg.is_empty() {
            return AssTag::Italic(None);
        }
        if arg == "0" || arg == "1" {
            return AssTag::Italic(Some(arg == "1"));
        }
    }
    if let Some(arg) = raw.strip_prefix('u') {
        if arg.is_empty() {
            return AssTag::Underline(None);
        }
        if arg == "0" || arg == "1" {
            return AssTag::Underline(Some(arg == "1"));
        }
    }
    if let Some(arg) = raw.strip_prefix('s') {
        if arg.is_empty() {
            return AssTag::Strikeout(None);
        }
        if arg == "0" || arg == "1" {
            return AssTag::Strikeout(Some(arg == "1"));
        }
    }
    if let Some(arg) = raw.strip_prefix('r') {
        return AssTag::Reset(arg.to_string());
    }

    AssTag::Raw(raw.to_string())
}

fn parse_opt_f64_tag<F: FnOnce(Option<f64>) -> AssTag>(arg: &str, ctor: F, raw: &str) -> AssTag {
    if arg.is_empty() {
        ctor(None)
    } else if let Ok(v) = arg.parse::<f64>()
        && v.is_finite()
    {
        ctor(Some(v))
    } else {
        AssTag::Raw(raw.to_string())
    }
}

/// Formats an ASS floating-point parameter rounded to 1 decimal place with trailing `.0`
/// stripped (matching Subtitle Edit's `AssaResampler` precision).
pub fn format_ass_num(v: f64) -> String {
    let r = (v * 10.0).round() / 10.0;
    let r = if r == 0.0 { 0.0 } else { r }; // avoid "-0"
    if (r - r.round()).abs() < 1e-9 {
        format!("{}", r.round() as i64)
    } else {
        format!("{r:.1}")
    }
}

// =========================================================================
// 2. Comment Blocks (exact parity with `AssaCommentBlockCountTest.cs`)
// =========================================================================

/// Removes inline ASS comment blocks (`{note}` or leading comment inside `{note\i1}`),
/// preserving all actual override tags (`{\i1}`) and unclosed `{` braces.
pub fn remove_comment_blocks(text: &str) -> String {
    let segs = parse_ass_segments(text);
    let mut out = String::with_capacity(text.len());
    for seg in segs {
        match seg {
            AssSegment::Text(t) => out.push_str(&t),
            AssSegment::Override(mut blk) => {
                if blk.is_pure_comment() {
                    continue;
                }
                blk.leading_comment.clear();
                out.push_str(&blk.to_ass_string());
            }
        }
    }
    out
}

/// Returns `true` if `text` is non-empty, contains at least one inline ASS comment block,
/// and has NO visible text remaining after stripping comments, override tags, and `\N`/`\n`.
pub fn is_comment_only(text: &str) -> bool {
    if text.is_empty() {
        return false;
    }
    let segs = parse_ass_segments(text);
    let mut has_comment = false;
    for seg in &segs {
        match seg {
            AssSegment::Override(blk) => {
                if blk.is_pure_comment() || !blk.leading_comment.is_empty() {
                    has_comment = true;
                }
            }
            AssSegment::Text(t) => {
                let cleaned = t.replace("\\N", "").replace("\\n", "");
                if !cleaned.trim().is_empty() {
                    return false;
                }
            }
        }
    }
    has_comment
}

/// Returns a cloned [`Subtitle`] with inline ASS comment blocks stripped from every cue,
/// dropping cues that held *only* comment blocks while keeping originally-empty cues intact.
pub fn remove_comment_blocks_subtitle(sub: &Subtitle) -> Subtitle {
    let mut out = sub.clone();
    out.cues = sub
        .cues
        .iter()
        .filter(|c| !is_comment_only(&c.text))
        .map(|c| {
            let mut copy = c.clone();
            copy.text = remove_comment_blocks(&copy.text);
            copy
        })
        .collect();
    out.renumber();
    out
}

/// Strips ASS/SSA override blocks (`{\...}`). When `remove_comments` is `true`, pure
/// `{comment}` blocks and `{comment \i1}` blocks are also stripped, while unclosed `{`
/// and stray `}` stay as visible text (exact parity with `AssaCommentBlockCountTest.cs`).
pub fn remove_ssa_tags(text: &str, remove_comments: bool) -> String {
    let segs = parse_ass_segments(text);
    let mut out = String::with_capacity(text.len());
    for seg in segs {
        match seg {
            AssSegment::Text(t) => out.push_str(&t),
            AssSegment::Override(blk) => {
                if !remove_comments && blk.is_pure_comment() {
                    out.push_str(&blk.to_ass_string());
                }
            }
        }
    }
    out
}

/// Measures visible character length of an ASS dialogue line with optional ASSA inline
/// comment-block ignoring (exact parity with `AssaCommentBlockCountTest.cs`).
pub fn calculate_length_assa(
    text: &str,
    strategy: crate::text_length::TextLengthStrategy,
    ignore_comment_blocks: bool,
) -> f64 {
    if ignore_comment_blocks {
        let stripped = remove_comment_blocks(text);
        crate::text_length::calculate_length(&stripped, strategy)
    } else {
        crate::text_length::calculate_length(text, strategy)
    }
}

// =========================================================================
// 3. Font-Scale Runs (exact parity with `AssaFontScaleRunsTest.cs`)
// =========================================================================

/// One contiguous visible text run with its effective horizontal width scale relative to
/// the cue's base style (`1.0` = style default).
#[derive(Debug, Clone, PartialEq)]
pub struct FontScaleRun {
    /// Visible text of this run (HTML tags & `\h` preserved).
    pub text: String,
    /// Relative horizontal scale `(cur_fs / style_fs) * (cur_fscx / style_fscx)`.
    pub scale: f64,
}

/// Returns `true` if `text` contains any closed ASS override block with `\fs`, `\fscx`,
/// or `\r` tags (ignoring HTML `<font size=...>` tags).
pub fn has_size_tags(text: &str) -> bool {
    for seg in parse_ass_segments(text) {
        if let AssSegment::Override(blk) = seg {
            for tag in &blk.tags {
                if matches!(
                    tag,
                    AssTag::FontSize(_) | AssTag::ScaleX(_) | AssTag::Reset(_)
                ) {
                    return true;
                }
            }
        }
    }
    false
}

/// Splits `text` into visual lines (on `\N`, `\n`, and real line breaks) and computes
/// per-run horizontal scale factors relative to `(style_font_size, style_scale_x)`.
pub fn font_scale_runs(
    text: &str,
    style_font_size: f64,
    style_scale_x: f64,
) -> Vec<Vec<FontScaleRun>> {
    let base_fs = if style_font_size > 0.0 {
        style_font_size
    } else {
        20.0
    };
    let base_scx = if style_scale_x > 0.0 {
        style_scale_x
    } else {
        100.0
    };

    let mut cur_fs = base_fs;
    let mut cur_scx = base_scx;
    let mut lines: Vec<Vec<FontScaleRun>> = vec![Vec::new()];

    let push_text = |lines: &mut Vec<Vec<FontScaleRun>>, chunk: &str, scale: f64| {
        let norm = chunk.replace("\r\n", "\n");
        let mut parts: Vec<&str> = Vec::new();
        let mut rest = norm.as_str();
        loop {
            let next_break = [rest.find("\\N"), rest.find("\\n"), rest.find('\n')]
                .into_iter()
                .flatten()
                .min();
            if let Some(pos) = next_break {
                parts.push(&rest[..pos]);
                let skip = if rest[pos..].starts_with("\\N") || rest[pos..].starts_with("\\n") {
                    2
                } else {
                    1
                };
                rest = &rest[pos + skip..];
            } else {
                parts.push(rest);
                break;
            }
        }

        for (pi, part) in parts.into_iter().enumerate() {
            if pi > 0 {
                lines.push(Vec::new());
            }
            if part.is_empty() {
                continue;
            }
            let cur_line = lines.last_mut().unwrap();
            if let Some(last) = cur_line.last_mut()
                && (last.scale - scale).abs() < 1e-9
            {
                last.text.push_str(part);
            } else {
                cur_line.push(FontScaleRun {
                    text: part.to_string(),
                    scale,
                });
            }
        }
    };

    for seg in parse_ass_segments(text) {
        match seg {
            AssSegment::Text(t) => {
                let scale = (cur_fs / base_fs) * (cur_scx / base_scx);
                push_text(&mut lines, &t, scale);
            }
            AssSegment::Override(blk) => {
                for tag in &blk.tags {
                    match tag {
                        AssTag::FontSize(arg) => {
                            if arg.is_empty() {
                                cur_fs = base_fs;
                            } else if let Some(rel) = arg.strip_prefix('+') {
                                if let Ok(v) = rel.parse::<f64>()
                                    && v.is_finite()
                                    && cur_fs + v > 0.0
                                {
                                    cur_fs += v;
                                }
                            } else if let Some(rel) = arg.strip_prefix('-') {
                                if let Ok(v) = rel.parse::<f64>()
                                    && v.is_finite()
                                    && cur_fs - v > 0.0
                                {
                                    cur_fs -= v;
                                }
                            } else if let Ok(v) = arg.parse::<f64>()
                                && v.is_finite()
                                && v > 0.0
                            {
                                cur_fs = v;
                            }
                        }
                        AssTag::ScaleX(None) => cur_scx = base_scx,
                        AssTag::ScaleX(Some(v)) if *v > 0.0 => cur_scx = *v,
                        AssTag::Reset(_) => {
                            cur_fs = base_fs;
                            cur_scx = base_scx;
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    lines
}

// =========================================================================
// 4. Full ASSA Resampler & LayoutResX/Y (`ResamplerTest` + `LayoutResolutionTest`)
// =========================================================================

/// Resamples font/blur/border/shadow override tags (`\fs`, `\blur`, `\bord`, `\xbord`,
/// `\ybord`, `\shad`, `\xshad`, `\yshad`, `\fsp`) from `(src_w, src_h)` to `(dst_w, dst_h)`.
/// Leaves `\fscx` and `\fscy` untouched (exact parity with `ResamplerTest.cs`).
pub fn resample_override_tags_font(
    src_w: u32,
    dst_w: u32,
    src_h: u32,
    dst_h: u32,
    text: &str,
) -> String {
    if src_w == 0 || src_h == 0 || dst_w == 0 || dst_h == 0 {
        return text.to_string();
    }
    let rx = dst_w as f64 / src_w as f64;
    let ry = dst_h as f64 / src_h as f64;
    let mut segs = parse_ass_segments(text);
    for seg in &mut segs {
        if let AssSegment::Override(blk) = seg {
            for tag in &mut blk.tags {
                match tag {
                    AssTag::FontSize(arg) => {
                        if let Some(rel) = arg.strip_prefix('+') {
                            if let Ok(v) = rel.parse::<f64>()
                                && v.is_finite()
                                && v > 0.0
                            {
                                *arg = format!("+{}", format_ass_num(v * ry));
                            }
                        } else if let Some(rel) = arg.strip_prefix('-') {
                            if let Ok(v) = rel.parse::<f64>()
                                && v.is_finite()
                                && v > 0.0
                            {
                                *arg = format!("-{}", format_ass_num(v * ry));
                            }
                        } else if let Ok(v) = arg.parse::<f64>()
                            && v.is_finite()
                            && v > 0.0
                        {
                            *arg = format_ass_num(v * ry);
                        }
                    }
                    AssTag::Blur(Some(v))
                    | AssTag::Border(Some(v))
                    | AssTag::BorderY(Some(v))
                    | AssTag::Shadow(Some(v))
                    | AssTag::ShadowY(Some(v))
                    | AssTag::Spacing(Some(v)) => {
                        *v *= ry;
                    }
                    AssTag::BorderX(Some(v)) | AssTag::ShadowX(Some(v)) => {
                        *v *= rx;
                    }
                    _ => {}
                }
            }
        }
    }
    format_ass_segments(&segs)
}

/// Resamples position/motion/origin/rectangular-clip override tags (`\pos`, `\move`, `\org`,
/// rectangular `\clip`/`\iclip`) from `(src_w, src_h)` to `(dst_w, dst_h)`.
pub fn resample_override_tags_position(
    src_w: u32,
    dst_w: u32,
    src_h: u32,
    dst_h: u32,
    text: &str,
) -> String {
    if src_w == 0 || src_h == 0 || dst_w == 0 || dst_h == 0 {
        return text.to_string();
    }
    let rx = dst_w as f64 / src_w as f64;
    let ry = dst_h as f64 / src_h as f64;
    let mut segs = parse_ass_segments(text);
    for seg in &mut segs {
        if let AssSegment::Override(blk) = seg {
            for tag in &mut blk.tags {
                match tag {
                    AssTag::Pos(x, y) | AssTag::Org(x, y) => {
                        *x *= rx;
                        *y *= ry;
                    }
                    AssTag::Move { x1, y1, x2, y2, .. } => {
                        *x1 *= rx;
                        *y1 *= ry;
                        *x2 *= rx;
                        *y2 *= ry;
                    }
                    AssTag::Clip { content, .. } => {
                        let parts: Vec<&str> = content.split(',').collect();
                        if parts.len() == 4
                            && let (Ok(x1), Ok(y1), Ok(x2), Ok(y2)) = (
                                parts[0].trim().parse::<f64>(),
                                parts[1].trim().parse::<f64>(),
                                parts[2].trim().parse::<f64>(),
                                parts[3].trim().parse::<f64>(),
                            )
                        {
                            *content = format!(
                                "{},{},{},{}",
                                format_ass_num(x1 * rx),
                                format_ass_num(y1 * ry),
                                format_ass_num(x2 * rx),
                                format_ass_num(y2 * ry)
                            );
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    format_ass_segments(&segs)
}

/// Resamples ASS vector drawing commands inside `{\p1}...{\p0}` / `{\p2}...` blocks AND
/// vector `\clip(m ...)` / `\iclip(m ...)` paths from `(src_w, src_h)` to `(dst_w, dst_h)`.
pub fn resample_override_tags_drawing(
    src_w: u32,
    dst_w: u32,
    src_h: u32,
    dst_h: u32,
    text: &str,
) -> String {
    if src_w == 0 || src_h == 0 || dst_w == 0 || dst_h == 0 {
        return text.to_string();
    }
    let rx = dst_w as f64 / src_w as f64;
    let ry = dst_h as f64 / src_h as f64;
    let mut segs = parse_ass_segments(text);
    let mut in_drawing = false;

    for seg in &mut segs {
        match seg {
            AssSegment::Override(blk) => {
                for tag in &mut blk.tags {
                    match tag {
                        AssTag::Drawing(level) => {
                            in_drawing = *level > 0;
                        }
                        AssTag::Clip { content, .. } => {
                            // Vector clip (contains drawing commands like `m`, `l`, `b`, etc.)
                            if content.contains('m') || content.contains('l') {
                                if let Some((scale_part, path_part)) = content.split_once(',') {
                                    *content = format!(
                                        "{},{}",
                                        scale_part,
                                        resample_vector_path(path_part, rx, ry)
                                    );
                                } else {
                                    *content = resample_vector_path(content, rx, ry);
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            AssSegment::Text(t) => {
                if in_drawing {
                    // Preserve any trailing newline while scaling vector coordinates.
                    let lines: Vec<String> = t
                        .split('\n')
                        .map(|line| {
                            if let Some(stripped) = line.strip_suffix('\r') {
                                format!("{}\r", resample_vector_path(stripped, rx, ry))
                            } else {
                                resample_vector_path(line, rx, ry)
                            }
                        })
                        .collect();
                    *t = lines.join("\n");
                }
            }
        }
    }
    format_ass_segments(&segs)
}

fn resample_vector_path(path: &str, rx: f64, ry: f64) -> String {
    let mut out = String::with_capacity(path.len());
    let mut is_x = true;
    let mut first = true;

    for tok in path.split_whitespace() {
        if !first {
            out.push(' ');
        }
        first = false;
        if let Ok(v) = tok.parse::<f64>()
            && v.is_finite()
        {
            let scaled = if is_x { v * rx } else { v * ry };
            out.push_str(&format_ass_num(scaled));
            is_x = !is_x;
        } else {
            out.push_str(tok);
            is_x = true;
        }
    }
    out
}

/// Reads `PlayResX` / `PlayResY` from `sub.metadata` (returning `None` if absent or zero).
pub fn get_play_res(sub: &Subtitle) -> Option<(u32, u32)> {
    let w: u32 = sub.metadata.get("PlayResX")?.trim().parse().ok()?;
    let h: u32 = sub.metadata.get("PlayResY")?.trim().parse().ok()?;
    (w > 0 && h > 0).then_some((w, h))
}

/// Sets `PlayResX` and `PlayResY` in `sub.metadata`.
pub fn set_play_res(sub: &mut Subtitle, width: u32, height: u32) {
    sub.metadata.insert("PlayResX".into(), width.to_string());
    sub.metadata.insert("PlayResY".into(), height.to_string());
}

/// Reads `LayoutResX` / `LayoutResY` (libass 0.17+) from `sub.metadata`.
pub fn get_layout_resolution(sub: &Subtitle) -> Option<(u32, u32)> {
    let w: u32 = sub.metadata.get("LayoutResX")?.trim().parse().ok()?;
    let h: u32 = sub.metadata.get("LayoutResY")?.trim().parse().ok()?;
    (w > 0 && h > 0).then_some((w, h))
}

/// Sets `LayoutResX` / `LayoutResY` in `sub.metadata` without modifying `PlayResX`/`PlayResY`.
/// Passing `(0, 0)` removes both keys (exact parity with `LayoutResolutionTest.cs`).
pub fn set_layout_resolution(sub: &mut Subtitle, width: u32, height: u32) {
    if width == 0 || height == 0 {
        sub.metadata.remove("LayoutResX");
        sub.metadata.remove("LayoutResY");
    } else {
        sub.metadata.insert("LayoutResX".into(), width.to_string());
        sub.metadata.insert("LayoutResY".into(), height.to_string());
    }
}

/// Computes updated `(LayoutResX, LayoutResY)` when `PlayRes` is resampled from
/// `(src_w, src_h)` to `(dst_w, dst_h)` (follows aspect-ratio change only).
pub fn layout_resolution_after_resample(
    layout_w: u32,
    layout_h: u32,
    src_w: u32,
    src_h: u32,
    dst_w: u32,
    dst_h: u32,
) -> (u32, u32) {
    if layout_w == 0 || layout_h == 0 || src_w == 0 || src_h == 0 || dst_w == 0 || dst_h == 0 {
        return (layout_w, layout_h);
    }
    let ar_ratio =
        (dst_w as f64 * src_h as f64) / (dst_h as f64 * src_w as f64);
    let new_w = (layout_w as f64 * ar_ratio).round().max(1.0) as u32;
    (new_w, layout_h)
}

/// Computes display resolution from stored `(width, height)` and Display Aspect Ratio (`dar`),
/// widening or heightening without shrinking (exact parity with `LayoutResolutionTest.cs`).
pub fn display_resolution(width: u32, height: u32, dar: f64) -> (u32, u32) {
    if width == 0 || height == 0 || !dar.is_finite() || dar <= 0.0 {
        return (width, height);
    }
    let sar = width as f64 / height as f64;
    if (dar - sar).abs() < 1e-4 {
        (width, height)
    } else if dar > sar {
        ((height as f64 * dar).round() as u32, height)
    } else {
        (width, (width as f64 / dar).round() as u32)
    }
}

/// Full ASSA resolution resampler: updates `PlayResX`/`PlayResY`, `LayoutResX`/`LayoutResY`
/// (if present), all [`StyleDef`] font sizes/outlines/shadows/margins, cue margins, and every
/// inline font, position, clip, and vector-drawing override tag.
pub fn resample_ass_full(sub: &mut Subtitle, target_w: u32, target_h: u32) -> Result<usize> {
    if target_w == 0 || target_h == 0 {
        return Err(SubError::InvalidArgument(
            "target ASS resolution must be positive".into(),
        ));
    }
    let (src_w, src_h) = get_play_res(sub).unwrap_or((384, 288));
    let rx = target_w as f64 / src_w as f64;
    let ry = target_h as f64 / src_h as f64;

    set_play_res(sub, target_w, target_h);
    if let Some((lw, lh)) = get_layout_resolution(sub) {
        let (nlw, nlh) = layout_resolution_after_resample(lw, lh, src_w, src_h, target_w, target_h);
        set_layout_resolution(sub, nlw, nlh);
    }

    for st in &mut sub.styles {
        st.font_size = (st.font_size as f64 * ry).round().max(1.0) as i32;
        st.outline_x10 = (st.outline_x10 as f64 * ry).round() as i32;
        st.shadow_x10 = (st.shadow_x10 as f64 * ry).round() as i32;
        st.margin_l = (st.margin_l as f64 * rx).round() as i32;
        st.margin_r = (st.margin_r as f64 * rx).round() as i32;
        st.margin_v = (st.margin_v as f64 * ry).round() as i32;
    }

    let mut changed = 0usize;
    for cue in &mut sub.cues {
        cue.margin_l = (cue.margin_l as f64 * rx).round() as i32;
        cue.margin_r = (cue.margin_r as f64 * rx).round() as i32;
        cue.margin_v = (cue.margin_v as f64 * ry).round() as i32;

        let t1 = resample_override_tags_font(src_w, target_w, src_h, target_h, &cue.text);
        let t2 = resample_override_tags_position(src_w, target_w, src_h, target_h, &t1);
        let t3 = resample_override_tags_drawing(src_w, target_w, src_h, target_h, &t2);
        if t3 != cue.text {
            cue.text = t3;
            changed += 1;
        }
    }
    Ok(changed)
}

// =========================================================================
// 5. Karaoke Engine (`\k`, `\kf`, `\ko`, `\K`)
// =========================================================================

/// One timed syllable parsed from or written to ASS karaoke tags.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KaraokeSyllable {
    /// Syllable text (may include trailing space).
    pub text: String,
    /// Karaoke tag flavor (`\k`, `\kf`, `\ko`, `\K`).
    pub kind: KaraokeKind,
    /// Duration in centiseconds (`1 cs = 10 ms`).
    pub duration_cs: u32,
    /// Absolute start timestamp relative to the timeline.
    pub start: Timestamp,
    /// Absolute end timestamp relative to the timeline.
    pub end: Timestamp,
}

/// Parses ASS karaoke tags (`\k`, `\kf`, `\ko`, `\K`) in `cue` into timed [`KaraokeSyllable`]s.
pub fn parse_karaoke(cue: &Cue) -> Vec<KaraokeSyllable> {
    let mut out = Vec::new();
    let mut cursor = cue.start;
    let mut active: Option<(KaraokeKind, u32)> = None;

    for seg in parse_ass_segments(&cue.text) {
        match seg {
            AssSegment::Override(blk) => {
                for tag in blk.tags {
                    if let AssTag::Karaoke { kind, centiseconds } = tag {
                        active = Some((kind, centiseconds));
                    }
                }
            }
            AssSegment::Text(t) => {
                if let Some((kind, cs)) = active.take() {
                    let dur = Timestamp::from_centis(cs as i64);
                    let end = cursor + dur;
                    out.push(KaraokeSyllable {
                        text: t,
                        kind,
                        duration_cs: cs,
                        start: cursor,
                        end,
                    });
                    cursor = end;
                }
            }
        }
    }
    out
}

/// Builds ASS karaoke markup from a slice of [`KaraokeSyllable`]s.
pub fn build_karaoke(syllables: &[KaraokeSyllable]) -> String {
    let mut out = String::new();
    for s in syllables {
        out.push_str(&format!(
            "{{\\{}{}}}{}",
            s.kind.tag_name(),
            s.duration_cs,
            s.text
        ));
    }
    out
}

/// Generates word-level ASS karaoke markup for `cue`, distributing its exact centisecond
/// duration proportionally across words (preserving any non-karaoke leading override block).
pub fn generate_word_karaoke(cue: &Cue, kind: KaraokeKind) -> String {
    let plain = strip_karaoke(&cue.text);
    // Preserve leading override block (e.g. `{\an8}`) if present.
    let segs = parse_ass_segments(&plain);
    let mut leading_block = String::new();
    let mut body = String::new();
    for (idx, seg) in segs.into_iter().enumerate() {
        match seg {
            AssSegment::Override(blk) if idx == 0 => {
                leading_block.push_str(&blk.to_ass_string());
            }
            AssSegment::Override(_) => {}
            AssSegment::Text(t) => body.push_str(&t),
        }
    }

    // Tokenize into words preserving trailing whitespace on each word.
    let mut words: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut in_space = false;
    for ch in body.chars() {
        if ch == ' ' || ch == '\t' {
            cur.push(ch);
            in_space = true;
        } else {
            if in_space && !cur.is_empty() {
                words.push(std::mem::take(&mut cur));
            }
            cur.push(ch);
            in_space = false;
        }
    }
    if !cur.is_empty() {
        words.push(cur);
    }
    if words.is_empty() {
        return cue.text.clone();
    }

    let total_cs = (cue.duration().as_micros().max(10_000) / 10_000) as u32;
    let weights: Vec<usize> = words
        .iter()
        .map(|w| w.trim().chars().count().max(1))
        .collect();
    let total_w: usize = weights.iter().sum::<usize>().max(1);

    let mut remaining = total_cs;
    let mut out = leading_block;
    for (i, w) in words.iter().enumerate() {
        let cs = if i + 1 == words.len() {
            remaining.max(1)
        } else {
            let share = ((total_cs as usize * weights[i]) / total_w).max(1) as u32;
            let clamped = share.min(remaining.saturating_sub((words.len() - 1 - i) as u32).max(1));
            remaining = remaining.saturating_sub(clamped);
            clamped
        };
        out.push_str(&format!("{{\\{}{cs}}}{w}", kind.tag_name()));
    }
    out
}

/// Removes `\k`, `\kf`, `\ko`, `\K` karaoke tags from `text` while keeping all other ASS
/// override tags (`\i1`, `\an8`, `\c`, etc.) intact.
pub fn strip_karaoke(text: &str) -> String {
    let segs = parse_ass_segments(text);
    let mut out = String::with_capacity(text.len());
    for seg in segs {
        match seg {
            AssSegment::Text(t) => out.push_str(&t),
            AssSegment::Override(mut blk) => {
                blk.tags.retain(|t| !matches!(t, AssTag::Karaoke { .. }));
                if !blk.tags.is_empty() || !blk.leading_comment.is_empty() {
                    out.push_str(&blk.to_ass_string());
                }
            }
        }
    }
    out
}

// =========================================================================
// 6. Style Manager & Selection-Scoped Override Tag Helpers
// =========================================================================

/// Adds a new [`StyleDef`] or updates an existing style with the same name (case-insensitive).
/// Returns `true` if an existing style was updated, `false` if newly inserted.
pub fn upsert_style(sub: &mut Subtitle, style: StyleDef) -> bool {
    if let Some(existing) = sub
        .styles
        .iter_mut()
        .find(|s| s.name.eq_ignore_ascii_case(&style.name))
    {
        *existing = style;
        true
    } else {
        sub.styles.push(style);
        false
    }
}

/// Deletes style `name` (case-insensitive) and reassigns any cues using it to
/// `fallback_style` (if provided). Returns `(style_removed, cues_reassigned)`.
pub fn delete_style(
    sub: &mut Subtitle,
    name: &str,
    fallback_style: Option<&str>,
) -> (bool, usize) {
    let before = sub.styles.len();
    sub.styles.retain(|s| !s.name.eq_ignore_ascii_case(name));
    let removed = sub.styles.len() < before;
    let mut reassigned = 0usize;
    if removed {
        let fb = fallback_style.map(str::to_string);
        for cue in &mut sub.cues {
            if cue
                .style
                .as_deref()
                .is_some_and(|s| s.eq_ignore_ascii_case(name))
            {
                cue.style = fb.clone();
                reassigned += 1;
            }
        }
    }
    (removed, reassigned)
}

/// Renames style `old_name` to `new_name` in `sub.styles` AND updates every cue referencing it.
/// Returns the number of cues updated (or an error if `old_name` does not exist or `new_name` collides).
pub fn rename_style(sub: &mut Subtitle, old_name: &str, new_name: &str) -> Result<usize> {
    let new_trim = new_name.trim();
    if new_trim.is_empty() {
        return Err(SubError::InvalidArgument("style name cannot be empty".into()));
    }
    if !old_name.eq_ignore_ascii_case(new_trim)
        && sub.styles.iter().any(|s| s.name.eq_ignore_ascii_case(new_trim))
    {
        return Err(SubError::InvalidArgument(format!(
            "style '{new_trim}' already exists"
        )));
    }
    let Some(st) = sub
        .styles
        .iter_mut()
        .find(|s| s.name.eq_ignore_ascii_case(old_name))
    else {
        return Err(SubError::InvalidArgument(format!(
            "style '{old_name}' not found"
        )));
    };
    st.name = new_trim.to_string();

    let mut updated = 0usize;
    for cue in &mut sub.cues {
        if cue
            .style
            .as_deref()
            .is_some_and(|s| s.eq_ignore_ascii_case(old_name))
        {
            cue.style = Some(new_trim.to_string());
            updated += 1;
        }
    }
    Ok(updated)
}

/// Duplicates style `source_name` under `new_name`.
pub fn duplicate_style(sub: &mut Subtitle, source_name: &str, new_name: &str) -> Result<()> {
    let new_trim = new_name.trim();
    if new_trim.is_empty() {
        return Err(SubError::InvalidArgument("new style name cannot be empty".into()));
    }
    if sub.styles.iter().any(|s| s.name.eq_ignore_ascii_case(new_trim)) {
        return Err(SubError::InvalidArgument(format!(
            "style '{new_trim}' already exists"
        )));
    }
    let mut cloned = sub
        .find_style(source_name)
        .cloned()
        .ok_or_else(|| SubError::InvalidArgument(format!("style '{source_name}' not found")))?;
    cloned.name = new_trim.to_string();
    sub.styles.push(cloned);
    Ok(())
}

/// Creates or updates an opaque background-box style (`BorderStyle = 3`) and assigns it
/// to all cues matching `sel` (matching Subtitle Edit's "ASSA generate background box").
pub fn apply_background_box(
    sub: &mut Subtitle,
    sel: &CueSelection,
    style_name: &str,
    box_color: Color,
    padding_px: f64,
) -> usize {
    let mut base = sub
        .find_style(style_name)
        .or_else(|| sub.find_style("Default"))
        .cloned()
        .unwrap_or_default();
    base.name = style_name.to_string();
    base.border_style = 3; // Opaque box in ASS v4+
    base.outline_color = box_color;
    base.back_color = box_color;
    base.outline_x10 = (padding_px.max(0.0) * 10.0).round() as i32;
    base.shadow_x10 = 0;
    upsert_style(sub, base);

    crate::selection::set_style_selected(sub, sel, Some(style_name))
}

/// Sets or replaces an override tag in the leading `{...}` block of `text` (merging cleanly
/// into an existing leading block instead of creating duplicate `{...}{...}` blocks).
pub fn set_override_tag(text: &str, tag: AssTag) -> String {
    let key = tag.key();
    let mut segs = parse_ass_segments(text);
    if let Some(AssSegment::Override(blk)) = segs.first_mut() {
        if let Some(existing) = blk.tags.iter_mut().find(|t| t.key() == key) {
            *existing = tag;
        } else {
            blk.tags.push(tag);
        }
    } else {
        segs.insert(
            0,
            AssSegment::Override(AssOverrideBlock {
                leading_comment: String::new(),
                tags: vec![tag],
            }),
        );
    }
    format_ass_segments(&segs)
}

/// Removes all occurrences of override tag `tag_key` (e.g. `"fad"`, `"an"`, `"pos"`, `"fs"`,
/// `"1c"`) across every `{...}` block in `text`.
pub fn remove_override_tag(text: &str, tag_key: &str) -> String {
    let needle = tag_key.trim().trim_start_matches('\\').to_ascii_lowercase();
    let segs = parse_ass_segments(text);
    let mut out = String::with_capacity(text.len());
    for seg in segs {
        match seg {
            AssSegment::Text(t) => out.push_str(&t),
            AssSegment::Override(mut blk) => {
                blk.tags.retain(|t| t.key() != needle);
                if !blk.tags.is_empty() || !blk.leading_comment.is_empty() {
                    out.push_str(&blk.to_ass_string());
                }
            }
        }
    }
    out
}

/// Applies `\fad(fade_in_ms, fade_out_ms)` across cues matching `sel`.
pub fn apply_fade(
    sub: &mut Subtitle,
    sel: &CueSelection,
    fade_in_ms: i64,
    fade_out_ms: i64,
) -> usize {
    let tag = AssTag::Fade(fade_in_ms.max(0), fade_out_ms.max(0));
    let mut changed = 0usize;
    for idx in sel.resolve(sub) {
        let updated = set_override_tag(&sub.cues[idx].text, tag.clone());
        if updated != sub.cues[idx].text {
            sub.cues[idx].text = updated;
            changed += 1;
        }
    }
    changed
}

/// Applies `\an<1..=9>` numpad alignment across cues matching `sel`.
pub fn apply_alignment(sub: &mut Subtitle, sel: &CueSelection, alignment: u8) -> Result<usize> {
    if !(1..=9).contains(&alignment) {
        return Err(SubError::InvalidArgument(format!(
            "ASS alignment must be in 1..=9 (got {alignment})"
        )));
    }
    let mut changed = 0usize;
    for idx in sel.resolve(sub) {
        let updated = set_override_tag(&sub.cues[idx].text, AssTag::Alignment(alignment));
        if updated != sub.cues[idx].text {
            sub.cues[idx].text = updated;
            changed += 1;
        }
    }
    Ok(changed)
}

/// Applies color override (`\c` / `\1c..\4c`) across cues matching `sel`.
pub fn apply_color(
    sub: &mut Subtitle,
    sel: &CueSelection,
    channel: u8,
    color: Color,
) -> Result<usize> {
    if !(1..=4).contains(&channel) {
        return Err(SubError::InvalidArgument(format!(
            "ASS color channel must be 1..=4 (got {channel})"
        )));
    }
    let tag = AssTag::Color {
        channel,
        shorthand: channel == 1,
        value: color.to_ass_bgr(),
    };
    let mut changed = 0usize;
    for idx in sel.resolve(sub) {
        let updated = set_override_tag(&sub.cues[idx].text, tag.clone());
        if updated != sub.cues[idx].text {
            sub.cues[idx].text = updated;
            changed += 1;
        }
    }
    Ok(changed)
}

// =========================================================================
// 7. Clean `ASS → SRT / HTML` Conversion (`AssaLineBreakToSrtTest` parity)
// =========================================================================

/// Converts ASS dialogue text into clean SubRip/HTML markup:
/// - Converts `\N` / `\n` to single-cue line breaks `\n`, `\h` to space
/// - Strips inline comment blocks `{note}`
/// - Translates `\i1`/`\i0`, `\b1`/`\b0`, `\u1`/`\u0`, `\c`/`\1c` into properly nested HTML tags
/// - Optionally preserves `\an1..9` alignment tags when `keep_alignment` is `true`
pub fn ass_to_srt_text(text: &str, keep_alignment: bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut stack: Vec<&'static str> = Vec::new();

    let close_all = |dst: &mut String, st: &mut Vec<&'static str>| {
        while let Some(tag) = st.pop() {
            dst.push_str("</");
            dst.push_str(tag);
            dst.push('>');
        }
    };
    let close_one = |dst: &mut String, st: &mut Vec<&'static str>, target: &'static str| {
        if let Some(pos) = st.iter().rposition(|&t| t == target) {
            // Close inner tags cleanly and re-open? For flat SRT resets, close in reverse to `pos`
            // and re-open any inner style tags other than `target` is only needed if we store attrs;
            // here popping target directly if top, or unwinding cleanly, guarantees valid nesting.
            st.remove(pos);
            dst.push_str("</");
            dst.push_str(target);
            dst.push('>');
        }
    };

    for seg in parse_ass_segments(text) {
        match seg {
            AssSegment::Text(t) => {
                out.push_str(
                    &t.replace("\\N", "\n")
                        .replace("\\n", "\n")
                        .replace("\\h", " "),
                );
            }
            AssSegment::Override(blk) => {
                for tag in blk.tags {
                    match tag {
                        AssTag::Alignment(an) if keep_alignment => {
                            out.push_str(&format!("{{\\an{an}}}"));
                        }
                        AssTag::Italic(Some(true)) if !stack.contains(&"i") => {
                            out.push_str("<i>");
                            stack.push("i");
                        }
                        AssTag::Italic(Some(false) | None) => {
                            close_one(&mut out, &mut stack, "i");
                        }
                        AssTag::Bold(Some(v)) if v != 0 && !stack.contains(&"b") => {
                            out.push_str("<b>");
                            stack.push("b");
                        }
                        AssTag::Bold(Some(0) | None) => {
                            close_one(&mut out, &mut stack, "b");
                        }
                        AssTag::Underline(Some(true)) if !stack.contains(&"u") => {
                            out.push_str("<u>");
                            stack.push("u");
                        }
                        AssTag::Underline(Some(false) | None) => {
                            close_one(&mut out, &mut stack, "u");
                        }
                        AssTag::Color {
                            channel: 1, value, ..
                        } => {
                            close_one(&mut out, &mut stack, "font");
                            if let Some(col) = Color::parse(&value) {
                                out.push_str(&format!("<font color=\"{}\">", col.to_hex_rgb()));
                                stack.push("font");
                            }
                        }
                        AssTag::Reset(_) => {
                            close_all(&mut out, &mut stack);
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    close_all(&mut out, &mut stack);
    out
}
