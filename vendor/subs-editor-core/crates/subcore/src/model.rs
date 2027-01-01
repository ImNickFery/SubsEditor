//! Core subtitle document model.
//!
//! Designed to preserve metadata across format conversions (ASS styles, WebVTT
//! cue settings, speaker tags, coordinates, and format-specific extra fields)
//! without losing fidelity.

use crate::time::Timestamp;
use std::collections::BTreeMap;

/// A complete subtitle document containing ordered cues, metadata, and styles.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Subtitle {
    /// Ordered list of subtitle cues (paragraphs).
    pub cues: Vec<Cue>,
    /// Named styles (used by ASS/SSA, WebVTT `STYLE`, TTML styling).
    pub styles: Vec<StyleDef>,
    /// Document-level metadata (`title`, `language`, `play_res_x`, `play_res_y`, `artist`, etc.).
    pub metadata: BTreeMap<String, String>,
    /// Header text or extra non-cue sections preserved for lossless round-tripping.
    pub header_extras: Vec<String>,
    /// Detected or assigned source format identifier (e.g. `"srt"`, `"ass"`, `"vtt"`).
    pub source_format: Option<String>,
    /// Detected or assigned character encoding name (e.g. `"utf-8"`, `"windows-1256"`).
    pub source_encoding: Option<String>,
    /// Nominal frame rate associated with this subtitle (if known).
    pub frame_rate: Option<crate::time::FrameRate>,
    /// Next unique internal ID generator.
    next_id: u64,
}

impl Subtitle {
    /// Creates an empty subtitle document.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a cue with a fresh unique ID and appends it.
    pub fn push_cue(&mut self, start: Timestamp, end: Timestamp, text: impl Into<String>) -> u64 {
        let id = self.alloc_id();
        let number = self.cues.len() + 1;
        self.cues.push(Cue {
            id,
            number,
            start,
            end,
            text: text.into(),
            ..Cue::default()
        });
        id
    }

    /// Allocates a monotonically increasing internal cue identifier.
    pub fn alloc_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    /// Ensures every cue has a unique non-zero internal ID.
    pub fn ensure_ids(&mut self) {
        for cue in &mut self.cues {
            if cue.id == 0 {
                self.next_id += 1;
                cue.id = self.next_id;
            } else if cue.id > self.next_id {
                self.next_id = cue.id;
            }
        }
    }

    /// Renumbers `cue.number` sequentially starting from 1.
    pub fn renumber(&mut self) {
        for (idx, cue) in self.cues.iter_mut().enumerate() {
            cue.number = idx + 1;
        }
    }

    /// Sorts cues chronologically by `(start, end, number)` and renumbers them.
    pub fn sort_by_time(&mut self) {
        self.cues.sort_by_key(|a| (a.start, a.end, a.number));
        self.renumber();
    }

    /// Returns the total duration span from first cue start to last cue end.
    pub fn total_span(&self) -> Option<Timestamp> {
        let min_start = self.cues.iter().map(|c| c.start).min()?;
        let max_end = self.cues.iter().map(|c| c.end).max()?;
        Some(max_end - min_start)
    }

    /// Finds a style definition by name (case-insensitive).
    pub fn find_style(&self, name: &str) -> Option<&StyleDef> {
        self.styles
            .iter()
            .find(|s| s.name.eq_ignore_ascii_case(name))
    }

    /// Returns `true` if there are no cues.
    pub fn is_empty(&self) -> bool {
        self.cues.is_empty()
    }

    /// Returns the number of cues.
    pub fn len(&self) -> usize {
        self.cues.len()
    }
}

/// A single subtitle cue (corresponds to Subtitle Edit's `Paragraph`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Cue {
    /// Stable internal identifier (preserved across renumbering/sorting).
    pub id: u64,
    /// Display/sequence index (1-based).
    pub number: usize,
    /// Start timestamp.
    pub start: Timestamp,
    /// End timestamp.
    pub end: Timestamp,
    /// Raw cue text (may contain format markup such as HTML or ASS override tags).
    pub text: String,
    /// Optional style name (e.g. ASS `Style` column or WebVTT class).
    pub style: Option<String>,
    /// Optional speaker/actor name (ASS `Name` column or WebVTT `<v Speaker>`).
    pub actor: Option<String>,
    /// Optional WebVTT cue identifier.
    pub cue_id: Option<String>,
    /// Optional WebVTT cue settings or positioning metadata.
    pub region: Option<String>,
    /// Layer number (ASS/SSA).
    pub layer: i32,
    /// Left/Right/Vertical margins (ASS/SSA).
    pub margin_l: i32,
    /// Right margin (ASS/SSA).
    pub margin_r: i32,
    /// Vertical margin (ASS/SSA).
    pub margin_v: i32,
    /// Effect string (ASS/SSA).
    pub effect: Option<String>,
    /// Whether this cue is an ASS `Comment:` line rather than `Dialogue:`.
    pub is_comment: bool,
    /// Optional editor bookmark note (`None` = not bookmarked; `Some("")` = bookmarked without text).
    pub bookmark: Option<String>,
    /// Optional positioning coordinates (`X1:.. Y1:.. X2:.. Y2:..` in SRT or WebVTT settings).
    pub settings: Option<String>,
    /// Extra format-specific key/value attributes preserved across round-trips.
    pub extra: BTreeMap<String, String>,
}

impl Cue {
    /// Creates a new cue with start, end, and text.
    pub fn new(number: usize, start: Timestamp, end: Timestamp, text: impl Into<String>) -> Self {
        Self {
            number,
            start,
            end,
            text: text.into(),
            ..Self::default()
        }
    }

    /// Returns `true` if this cue carries an editor bookmark.
    #[inline]
    pub const fn is_bookmarked(&self) -> bool {
        self.bookmark.is_some()
    }

    /// Sets or updates this cue's bookmark note (empty string marks a bookmark without note text).
    pub fn set_bookmark(&mut self, note: impl Into<String>) {
        self.bookmark = Some(note.into());
    }

    /// Clears this cue's bookmark.
    pub fn clear_bookmark(&mut self) {
        self.bookmark = None;
    }

    /// Returns the cue duration (`end - start`). May be negative if malformed.
    #[inline]
    pub const fn duration(&self) -> Timestamp {
        self.end.saturating_sub(self.start)
    }

    /// Returns the visible text stripped of HTML/ASS/MicroDVD markup and BiDi controls.
    pub fn plain_text(&self) -> String {
        crate::richtext::strip_tags(&self.text)
    }

    /// Returns the number of visible lines in this cue.
    pub fn line_count(&self) -> usize {
        if self.text.is_empty() {
            return 0;
        }
        self.plain_text().split('\n').count()
    }

    /// Computes reading speed in characters per second (excluding markup & newlines).
    pub fn chars_per_second(&self) -> f64 {
        let dur_s = self.duration().as_secs_f64();
        if dur_s <= 0.0 {
            return f64::INFINITY;
        }
        let plain = self.plain_text();
        let chars = crate::rtl::visible_char_count(&plain.replace('\n', ""));
        chars as f64 / dur_s
    }

    /// Computes the maximum visible character width across lines.
    pub fn max_line_length(&self) -> usize {
        let plain = self.plain_text();
        plain
            .split('\n')
            .map(crate::rtl::visible_char_count)
            .max()
            .unwrap_or(0)
    }

    /// Returns `true` if `self` strictly overlaps `other` in time.
    #[inline]
    pub const fn overlaps(&self, other: &Self) -> bool {
        self.start.as_micros() < other.end.as_micros()
            && other.start.as_micros() < self.end.as_micros()
    }

    /// Shifts both start and end by `delta`.
    pub fn shift(&mut self, delta: Timestamp) {
        self.start += delta;
        self.end += delta;
    }
}

/// ARGB color representation (`a = 0` opaque in ASS is converted to standard alpha `255` opaque).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Color {
    /// Red channel (0–255).
    pub r: u8,
    /// Green channel (0–255).
    pub g: u8,
    /// Blue channel (0–255).
    pub b: u8,
    /// Alpha channel (0 = transparent, 255 = opaque).
    pub a: u8,
}

impl Color {
    /// Opaque white.
    pub const WHITE: Self = Self { r: 255, g: 255, b: 255, a: 255 };
    /// Opaque black.
    pub const BLACK: Self = Self { r: 0, g: 0, b: 0, a: 255 };
    /// Opaque yellow.
    pub const YELLOW: Self = Self { r: 255, g: 255, b: 0, a: 255 };

    /// Creates an opaque RGB color.
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    /// Formats as `#RRGGBB`.
    pub fn to_hex_rgb(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }

    /// Formats as ASS `&HAABBGGRR` (note: ASS alpha `00` is opaque, `FF` is transparent).
    pub fn to_ass_color(self) -> String {
        let ass_a = 255 - self.a;
        format!("&H{ass_a:02X}{:02X}{:02X}{:02X}", self.b, self.g, self.r)
    }

    /// Formats as ASS override tag `&HBBGGRR&`.
    pub fn to_ass_bgr(self) -> String {
        format!("&H{:02X}{:02X}{:02X}&", self.b, self.g, self.r)
    }

    /// Parses `#RGB`, `#RRGGBB`, `#RRGGBBAA`, ASS `&HAABBGGRR` / `&HBBGGRR&`, or common CSS names.
    pub fn parse(input: &str) -> Option<Self> {
        let s = input.trim();
        if let Some(hex) = s.strip_prefix('#') {
            if !hex.is_ascii() {
                return None;
            }
            return match hex.len() {
                3 => {
                    let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
                    let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
                    let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
                    Some(Self::rgb(r, g, b))
                }
                6 => {
                    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                    Some(Self::rgb(r, g, b))
                }
                8 => {
                    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                    let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
                    Some(Self { r, g, b, a })
                }
                _ => None,
            };
        }
        if let Some(ass) = s
            .strip_prefix("&H")
            .or_else(|| s.strip_prefix("&h"))
            .map(|x| x.trim_end_matches('&'))
        {
            let v = u32::from_str_radix(ass, 16).ok()?;
            let ass_a = ((v >> 24) & 0xFF) as u8;
            let b = ((v >> 16) & 0xFF) as u8;
            let g = ((v >> 8) & 0xFF) as u8;
            let r = (v & 0xFF) as u8;
            let a = if ass.len() > 6 { 255 - ass_a } else { 255 };
            return Some(Self { r, g, b, a });
        }
        // Bare 6-digit hex color without `#` (common in legacy SRT `<font color="FFE066">`),
        // gated on containing at least one A-F letter so pure numeric SSA decimal BGR stays intact.
        if s.len() == 6
            && s.bytes().all(|b| b.is_ascii_hexdigit())
            && s.bytes().any(|b| b.is_ascii_alphabetic())
        {
            let r = u8::from_str_radix(&s[0..2], 16).ok()?;
            let g = u8::from_str_radix(&s[2..4], 16).ok()?;
            let b = u8::from_str_radix(&s[4..6], 16).ok()?;
            return Some(Self::rgb(r, g, b));
        }
        // SSA decimal numeric BGR color (e.g. "255" = red, "16711680" = blue).
        if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
            && let Ok(v) = s.parse::<u32>()
        {
            let r = (v & 0xFF) as u8;
            let g = ((v >> 8) & 0xFF) as u8;
            let b = ((v >> 16) & 0xFF) as u8;
            return Some(Self::rgb(r, g, b));
        }
        match s.to_ascii_lowercase().as_str() {
            "white" => Some(Self::WHITE),
            "black" => Some(Self::BLACK),
            "yellow" => Some(Self::YELLOW),
            "red" => Some(Self::rgb(255, 0, 0)),
            "green" => Some(Self::rgb(0, 128, 0)),
            "lime" => Some(Self::rgb(0, 255, 0)),
            "blue" => Some(Self::rgb(0, 0, 255)),
            "cyan" | "aqua" => Some(Self::rgb(0, 255, 255)),
            "magenta" | "fuchsia" => Some(Self::rgb(255, 0, 255)),
            "silver" => Some(Self::rgb(192, 192, 192)),
            "gray" | "grey" => Some(Self::rgb(128, 128, 128)),
            "orange" => Some(Self::rgb(255, 165, 0)),
            "gold" => Some(Self::rgb(255, 215, 0)),
            "pink" => Some(Self::rgb(255, 192, 203)),
            "purple" => Some(Self::rgb(128, 0, 128)),
            "violet" => Some(Self::rgb(238, 130, 238)),
            "navy" => Some(Self::rgb(0, 0, 128)),
            "teal" => Some(Self::rgb(0, 128, 128)),
            "maroon" => Some(Self::rgb(128, 0, 0)),
            "olive" => Some(Self::rgb(128, 128, 0)),
            "coral" => Some(Self::rgb(255, 127, 80)),
            "tomato" => Some(Self::rgb(255, 99, 71)),
            "crimson" => Some(Self::rgb(220, 20, 60)),
            "skyblue" => Some(Self::rgb(135, 206, 235)),
            "deepskyblue" => Some(Self::rgb(0, 191, 255)),
            "lightblue" => Some(Self::rgb(173, 216, 230)),
            "lightgreen" => Some(Self::rgb(144, 238, 144)),
            "lightyellow" => Some(Self::rgb(255, 255, 224)),
            "khaki" => Some(Self::rgb(240, 230, 140)),
            "turquoise" => Some(Self::rgb(64, 224, 208)),
            _ => None,
        }
    }
}

/// Named subtitle style definition (rich enough for lossless ASS/SSA round-trip).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyleDef {
    /// Style name (e.g. `"Default"`).
    pub name: String,
    /// Font family name.
    pub font_name: String,
    /// Font size in points.
    pub font_size: i32,
    /// Primary text color.
    pub primary_color: Color,
    /// Secondary (karaoke) color.
    pub secondary_color: Color,
    /// Outline color.
    pub outline_color: Color,
    /// Shadow/box background color.
    pub back_color: Color,
    /// Bold flag.
    pub bold: bool,
    /// Italic flag.
    pub italic: bool,
    /// Underline flag.
    pub underline: bool,
    /// Strikeout flag.
    pub strikeout: bool,
    /// Horizontal scale percent (default 100).
    pub scale_x: i32,
    /// Vertical scale percent (default 100).
    pub scale_y: i32,
    /// Letter spacing.
    pub spacing: i32,
    /// Rotation angle.
    pub angle: i32,
    /// Border style (1 = outline+shadow, 3 = opaque box).
    pub border_style: i32,
    /// Outline thickness (scaled x10 in integer to avoid floats).
    pub outline_x10: i32,
    /// Shadow depth (scaled x10 in integer to avoid floats).
    pub shadow_x10: i32,
    /// Numpad alignment (1–9, default 2 = bottom center).
    pub alignment: u8,
    /// Left margin.
    pub margin_l: i32,
    /// Right margin.
    pub margin_r: i32,
    /// Vertical margin.
    pub margin_v: i32,
    /// ASS font encoding ID (1 = default, 178 = Arabic/Persian).
    pub encoding: i32,
}

impl Default for StyleDef {
    fn default() -> Self {
        Self {
            name: "Default".into(),
            font_name: "Arial".into(),
            font_size: 48,
            primary_color: Color::WHITE,
            secondary_color: Color::YELLOW,
            outline_color: Color::BLACK,
            back_color: Color { r: 0, g: 0, b: 0, a: 128 },
            bold: false,
            italic: false,
            underline: false,
            strikeout: false,
            scale_x: 100,
            scale_y: 100,
            spacing: 0,
            angle: 0,
            border_style: 1,
            outline_x10: 20,
            shadow_x10: 10,
            alignment: 2,
            margin_l: 20,
            margin_r: 20,
            margin_v: 20,
            encoding: 1,
        }
    }
}
