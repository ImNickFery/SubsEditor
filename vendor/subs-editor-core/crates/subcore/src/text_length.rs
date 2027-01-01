//! Multi-strategy subtitle text length calculation (inspired by
//! `SubtitleEdit/src/libse/Common/TextLengthCalculator/`).
//!
//! Supports standard visible characters, no-space, no-space-or-punctuation,
//! **CJK double-width** (matching `CalcCjkTest`), **Arabic/Persian diacritic-ignoring**,
//! and composition-character-inclusive strategies.

use crate::model::Cue;
use crate::richtext::strip_tags;
use crate::rtl::is_bidi_control;

/// Strategy used to measure visible subtitle line width (CPL) and reading speed (CPS).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TextLengthStrategy {
    /// Count all visible base characters (strips markup tags, BiDi marks, and combining marks).
    #[default]
    All,
    /// Ignore whitespace characters.
    NoSpace,
    /// Ignore whitespace and ASCII/Unicode punctuation.
    NoSpaceOrPunctuation,
    /// CJK characters (Han, Hangul, Hiragana, CJK symbols/radicals) count as `2.0`; others `1.0`.
    Cjk,
    /// Like [`Self::Cjk`], excluding whitespace.
    CjkNoSpace,
    /// Ignore Arabic/Persian diacritics (harakat/tashdid) and tatweel (`ـ`).
    IgnoreArabicDiacritics,
    /// Like [`Self::IgnoreArabicDiacritics`], excluding whitespace.
    IgnoreArabicDiacriticsNoSpace,
    /// Count Unicode combining/composition characters in addition to base characters.
    IncludeCompositionCharacters,
}

impl TextLengthStrategy {
    /// Canonical lowercase identifier.
    pub const fn id(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::NoSpace => "no-space",
            Self::NoSpaceOrPunctuation => "no-space-or-punctuation",
            Self::Cjk => "cjk",
            Self::CjkNoSpace => "cjk-no-space",
            Self::IgnoreArabicDiacritics => "ignore-arabic-diacritics",
            Self::IgnoreArabicDiacriticsNoSpace => "ignore-arabic-diacritics-no-space",
            Self::IncludeCompositionCharacters => "include-composition",
        }
    }

    /// Parses a strategy identifier (case-insensitive).
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().replace('_', "-").as_str() {
            "all" | "default" => Some(Self::All),
            "no-space" | "nospace" => Some(Self::NoSpace),
            "no-space-or-punctuation" | "nospaceorpunctuation" => Some(Self::NoSpaceOrPunctuation),
            "cjk" => Some(Self::Cjk),
            "cjk-no-space" | "cjknospace" => Some(Self::CjkNoSpace),
            "ignore-arabic-diacritics" | "arabic" | "persian" => Some(Self::IgnoreArabicDiacritics),
            "ignore-arabic-diacritics-no-space" => Some(Self::IgnoreArabicDiacriticsNoSpace),
            "include-composition" | "composition" => Some(Self::IncludeCompositionCharacters),
            _ => None,
        }
    }
}

/// Returns `true` if `ch` belongs to the full-width CJK/Hangul/Kana BMP ranges
/// (Hiragana, full-width Katakana, Han ideographs, Hangul, CJK radicals/symbols).
/// Half-width Katakana (`U+FF61..=U+FF9F`) returns `false` (width `1.0`).
#[inline]
pub const fn is_cjk_char(ch: char) -> bool {
    let cp = ch as u32;
    matches!(
        cp,
        0x1100..=0x11FF   // Hangul Jamo
        | 0x2E80..=0x2EFF // CJK Radicals Supplement
        | 0x3000..=0x303F // CJK Symbols and Punctuation
        | 0x3040..=0x30FF // Hiragana + Full-width Katakana
        | 0x3200..=0x32FF // Enclosed CJK Letters and Months
        | 0x3300..=0x33FF // CJK Compatibility
        | 0x3400..=0x4DBF // CJK Unified Ideographs Extension A
        | 0x4E00..=0x9FFF // CJK Unified Ideographs
        | 0xAC00..=0xD7AF // Hangul Syllables
        | 0xFE30..=0xFE4F // CJK Compatibility Forms
    )
}

#[inline]
const fn is_arabic_diacritic_or_tatweel(ch: char) -> bool {
    matches!(
        ch,
        '\u{0640}'          // Tatweel (kashida)
        | '\u{064B}'..='\u{065F}' // Harakat / tashdid / maddah / hamza
        | '\u{0670}'        // Superscript alef
        | '\u{06D6}'..='\u{06ED}' // Quranic annotation signs
    )
}

#[inline]
const fn is_combining_mark(ch: char) -> bool {
    matches!(
        ch,
        '\u{0300}'..='\u{036F}'   // Combining Diacritical Marks
        | '\u{0483}'..='\u{0489}' // Cyrillic combining
        | '\u{0591}'..='\u{05BD}' // Hebrew cantillation/points
        | '\u{05BF}'
        | '\u{05C1}'..='\u{05C2}'
        | '\u{05C4}'..='\u{05C5}'
        | '\u{05C7}'
        | '\u{064B}'..='\u{065F}' // Arabic harakat
        | '\u{0670}'
        | '\u{06D6}'..='\u{06ED}'
        | '\u{FE20}'..='\u{FE2F}' // Combining Half Marks
    )
}

#[inline]
fn is_ignored_punct(ch: char) -> bool {
    ch.is_ascii_punctuation()
        || matches!(
            ch,
            '،' | '؛' | '؟' | '«' | '»' | '…' | '—' | '–' | '‘' | '’' | '“' | '”' | '¡' | '¿'
                | '。' | '、' | '！' | '？' | '「' | '」' | '『' | '』' | '（' | '）' | '♪' | '♫'
        )
}

/// Calculates visible text length of `text` (after stripping HTML/ASS tags) using `strategy`.
///
/// Newlines are excluded from the sum so calling this on a multi-line cue measures total
/// visible characters across all lines (matching CPS calculations).
pub fn calculate_length(text: &str, strategy: TextLengthStrategy) -> f64 {
    let plain = strip_tags(text);
    let mut total = 0.0f64;

    for ch in plain.chars() {
        if ch == '\n' || ch == '\r' || is_bidi_control(ch) || ch == '\u{200C}' || ch == '\u{200D}' {
            continue;
        }
        match strategy {
            TextLengthStrategy::All => {
                if !is_combining_mark(ch) {
                    total += 1.0;
                }
            }
            TextLengthStrategy::NoSpace => {
                if !ch.is_whitespace() && !is_combining_mark(ch) {
                    total += 1.0;
                }
            }
            TextLengthStrategy::NoSpaceOrPunctuation => {
                if !ch.is_whitespace() && !is_ignored_punct(ch) && !is_combining_mark(ch) {
                    total += 1.0;
                }
            }
            TextLengthStrategy::Cjk => {
                if !is_combining_mark(ch) {
                    total += if is_cjk_char(ch) { 2.0 } else { 1.0 };
                }
            }
            TextLengthStrategy::CjkNoSpace => {
                if !ch.is_whitespace() && !is_combining_mark(ch) {
                    total += if is_cjk_char(ch) { 2.0 } else { 1.0 };
                }
            }
            TextLengthStrategy::IgnoreArabicDiacritics => {
                if !is_arabic_diacritic_or_tatweel(ch) {
                    total += 1.0;
                }
            }
            TextLengthStrategy::IgnoreArabicDiacriticsNoSpace => {
                if !ch.is_whitespace() && !is_arabic_diacritic_or_tatweel(ch) {
                    total += 1.0;
                }
            }
            TextLengthStrategy::IncludeCompositionCharacters => {
                total += 1.0;
            }
        }
    }
    total
}

/// Returns the maximum single-line visible width across all lines in `text`.
pub fn max_line_length_with(text: &str, strategy: TextLengthStrategy) -> f64 {
    let plain = strip_tags(text);
    plain
        .split('\n')
        .map(|line| calculate_length(line, strategy))
        .fold(0.0f64, f64::max)
}

/// Returns reading speed (characters per second) for `cue` using `strategy`.
pub fn chars_per_second_with(cue: &Cue, strategy: TextLengthStrategy) -> f64 {
    let secs = cue.duration().as_secs_f64();
    if secs <= 0.0 {
        return f64::INFINITY;
    }
    calculate_length(&cue.text, strategy) / secs
}
