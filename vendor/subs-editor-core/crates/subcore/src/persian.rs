//! Advanced **Persian (Farsi) ZWNJ (نیم‌فاصله) & Orthography Engine**
//! (`#![forbid(unsafe_code)]`, zero external dependencies).
//!
//! Designed specifically for Persian subtitles with **strict tag safety** (HTML tags,
//! ASS `{...}` override blocks, `\N`/`\n`/`\h`, and URLs are never corrupted),
//! **strict idempotency** (`normalize(normalize(x)) == normalize(x)`), and linguistic
//! false-positive guards:
//! - Presentation Forms A/B (`U+FB50..=U+FEFF`, e.g. `ﺳﻼﻡ`, `ﻻ`) → canonical Persian Unicode.
//! - Arabic/Urdu variants (`ي`, `ى`, `ك`, `ھ`, `ە`, `ة`, `ۀ`) → standard Persian letters.
//! - Configurable Ezafe style (`خانهٔ` vs `خانه‌ی` vs keep) and digit style (`۰-۹`, `0-9`, keep)
//!   with Latin-identifier protection (`MP4`, `H264`, `1080p`, `COVID-19` stay intact).
//! - Context-aware ZWNJ prefixes (`می `, `نمی `) with guards for non-prefix `می`
//!   (`ماه می است`, `می و معشوق`, `جام می`) and allowlisted verb-stem splitting for joined
//!   forms (`میخواهم` → `می‌خواهم`, `نمیدونم` → `نمی‌دونم`, `میشه` → `می‌شه`) that NEVER
//!   corrupts nouns like `میدان`, `میگو`, `میوه`, `میمون`, `میخ`, `میلیون`, `میراث`.
//! - ZWNJ suffixes (`ها`/`های`/`هایی`/`هایم`…/`هام`…, `تر`/`ترین`/`تری`, silent-`ه` enclitics
//!   `ام`/`ات`/`اش`/`ای`/`ایم`/`اید`/`اند` while preserving `رفته است` with space).
//! - Curated ZWNJ compounds (`بی‌شک` while keeping `بی تو`/`بی من`, `هیچ‌کس`, `هم‌زمان`,
//!   `سه‌شنبه`, `فوق‌العاده`, `بین‌المللی`, etc.).
//! - RTL-aware Persian punctuation (`،`, `؟`, `؛`), spacing normalization, and optional `«...»`.

use crate::model::Subtitle;
use crate::rtl::{ZWNJ, is_arabic_script, is_combining_mark, line_is_rtl};
use crate::selection::CueSelection;

/// How final-heh ezafe (`ۀ` / `هٔ` / `ه‌ی`) is normalized.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EzafeStyle {
    /// Standard `هٔ` (`ه` + `U+0654`, Academy of Persian Language & Literature).
    #[default]
    HeHamza,
    /// `ه\u{200C}ی` (`خانه‌ی من`).
    HeZwnjYe,
    /// Leave existing `ۀ` / `هٔ` / `ه‌ی` unchanged.
    Keep,
}

impl EzafeStyle {
    /// Parses an ezafe style identifier (`"hamza"`, `"ye"`, `"keep"`).
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().replace('_', "-").as_str() {
            "hamza" | "he-hamza" | "academy" => Some(Self::HeHamza),
            "ye" | "zwnj-ye" | "he-zwnj-ye" => Some(Self::HeZwnjYe),
            "keep" | "none" => Some(Self::Keep),
            _ => None,
        }
    }
}

/// How digits in plain Persian subtitle text are normalized.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DigitStyle {
    /// Leave existing digits untouched.
    #[default]
    Keep,
    /// Convert ASCII (`0-9`) and Arabic-Indic (`٠-٩`) digits to Persian (`۰-۹`),
    /// preserving digits attached to Latin identifiers (`MP4`, `H264`, `1080p`, `v2`).
    Persian,
    /// Convert Persian (`۰-۹`) and Arabic-Indic (`٠-٩`) digits to ASCII (`0-9`).
    Latin,
}

impl DigitStyle {
    /// Parses a digit style identifier (`"keep"`, `"persian"`, `"latin"`).
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "keep" | "none" => Some(Self::Keep),
            "persian" | "fa" | "farsi" => Some(Self::Persian),
            "latin" | "ascii" | "en" => Some(Self::Latin),
            _ => None,
        }
    }
}

/// Configuration options for the Persian ZWNJ & orthography engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersianOrthographyOptions {
    /// Normalize Arabic/Urdu variants (`ي`, `ى`, `ك`, `ھ`, `ە`) and Presentation Forms (`U+FB50..=U+FEFF`).
    pub normalize_letters: bool,
    /// Convert `ة` (`U+0629`) to `ه`.
    pub normalize_teh_marbuta: bool,
    /// Ezafe representation style (`هٔ`, `ه‌ی`, or keep).
    pub ezafe_style: EzafeStyle,
    /// Remove decorative kashida/tatweel (`ـ`, `U+0640`).
    pub strip_kashida: bool,
    /// Remove optional Arabic/Persian harakat diacritics (preserving `U+0654` hamza on `هٔ`).
    pub strip_diacritics: bool,
    /// Digit conversion mode.
    pub digits: DigitStyle,
    /// Fix spaced `می ` / `نمی ` → `می‌` / `نمی‌` with noun/May/preposition false-positive guards.
    pub fix_zwnj_prefixes: bool,
    /// Fix joined `میخواهم` / `نمیدانم` / `میشه` → `می‌خواهم` using allowlisted verb stems only.
    pub fix_joined_mi: bool,
    /// Fix spaced suffixes (`ها`/`های`…, `تر`/`ترین`, silent-`ه` + `ام`/`ات`/`اش`/`ای`/`ایم`/`اید`/`اند`).
    pub fix_zwnj_suffixes: bool,
    /// Fix `بی ` (with pronoun/preposition guard) and curated Persian compounds (`هیچ‌کس`, `هم‌زمان`, `سه‌شنبه`…).
    pub fix_zwnj_compounds: bool,
    /// Remove ZWNJ immediately following right-joining-only letters (`ا`, `آ`, `د`, `ذ`, `ر`, `ز`, `ژ`, `و`).
    pub strip_non_joining_zwnj: bool,
    /// Convert ASCII `,`, `?`, `;` to `،`, `؟`, `؛` on RTL lines (preserving numeric `1,000`).
    pub fix_punctuation: bool,
    /// Normalize whitespace around Persian punctuation (`،`, `؟`, `؛`, `!`, `.`, `:`, `«»`, `()`).
    pub fix_spacing: bool,
    /// Convert balanced `"..."` quotes wrapping RTL text to Persian guillemets `«...»`.
    pub convert_quotes_to_guillemets: bool,
}

impl Default for PersianOrthographyOptions {
    fn default() -> Self {
        Self::standard()
    }
}

impl PersianOrthographyOptions {
    /// Balanced, production-grade Persian subtitle preset (safe for everyday movies/series).
    pub const fn standard() -> Self {
        Self {
            normalize_letters: true,
            normalize_teh_marbuta: true,
            ezafe_style: EzafeStyle::HeHamza,
            strip_kashida: true,
            strip_diacritics: false,
            digits: DigitStyle::Keep,
            fix_zwnj_prefixes: true,
            fix_joined_mi: true,
            fix_zwnj_suffixes: true,
            fix_zwnj_compounds: true,
            strip_non_joining_zwnj: false,
            fix_punctuation: true,
            fix_spacing: true,
            convert_quotes_to_guillemets: false,
        }
    }

    /// Strict Academy / broadcast typography preset (Persian digits, guillemets, minimal ZWNJ).
    pub const fn strict_academy() -> Self {
        Self {
            normalize_letters: true,
            normalize_teh_marbuta: true,
            ezafe_style: EzafeStyle::HeHamza,
            strip_kashida: true,
            strip_diacritics: false,
            digits: DigitStyle::Persian,
            fix_zwnj_prefixes: true,
            fix_joined_mi: true,
            fix_zwnj_suffixes: true,
            fix_zwnj_compounds: true,
            strip_non_joining_zwnj: true,
            fix_punctuation: true,
            fix_spacing: true,
            convert_quotes_to_guillemets: true,
        }
    }

    /// Minimal, conservative preset (letters + basic ZWNJ + punctuation; no spacing or joined-verb edits).
    pub const fn minimal() -> Self {
        Self {
            normalize_letters: true,
            normalize_teh_marbuta: true,
            ezafe_style: EzafeStyle::HeHamza,
            strip_kashida: false,
            strip_diacritics: false,
            digits: DigitStyle::Keep,
            fix_zwnj_prefixes: true,
            fix_joined_mi: false,
            fix_zwnj_suffixes: true,
            fix_zwnj_compounds: false,
            strip_non_joining_zwnj: false,
            fix_punctuation: true,
            fix_spacing: false,
            convert_quotes_to_guillemets: false,
        }
    }

    /// Parses a preset name (`"standard"`, `"strict"`, `"minimal"`).
    pub fn by_preset(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().replace('_', "-").as_str() {
            "standard" | "default" => Some(Self::standard()),
            "strict" | "strict-academy" | "academy" => Some(Self::strict_academy()),
            "minimal" | "basic" => Some(Self::minimal()),
            _ => None,
        }
    }
}

/// One cue modified by [`normalize_persian_subtitle`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersianFixChange {
    /// 0-based cue index.
    pub cue_index: usize,
    /// 1-based display cue number.
    pub cue_number: usize,
    /// Original cue text.
    pub before: String,
    /// Normalized cue text.
    pub after: String,
}

/// Summary report returned by [`normalize_persian_subtitle`].
#[derive(Debug, Clone, Default)]
pub struct PersianFixReport {
    /// Whether this run was a non-mutating dry run.
    pub dry_run: bool,
    /// Per-cue changes detected/applied.
    pub changes: Vec<PersianFixChange>,
}

/// Applies Persian ZWNJ & orthography normalization to all cues matching `sel`.
pub fn normalize_persian_subtitle(
    sub: &mut Subtitle,
    sel: &CueSelection,
    opts: &PersianOrthographyOptions,
    dry_run: bool,
) -> PersianFixReport {
    let mut report = PersianFixReport {
        dry_run,
        changes: Vec::new(),
    };
    for idx in sel.resolve(sub) {
        let before = sub.cues[idx].text.clone();
        let after = normalize_persian_text(&before, opts);
        if after != before {
            report.changes.push(PersianFixChange {
                cue_index: idx,
                cue_number: sub.cues[idx].number,
                before,
                after: after.clone(),
            });
            if !dry_run {
                sub.cues[idx].text = after;
            }
        }
    }
    report
}

/// Normalizes a single Persian subtitle string (multi-line safe, tag-safe, URL-safe, idempotent).
pub fn normalize_persian_text(text: &str, opts: &PersianOrthographyOptions) -> String {
    if text.is_empty() {
        return String::new();
    }
    text.split('\n')
        .map(|line| normalize_persian_line(line, opts))
        .collect::<Vec<_>>()
        .join("\n")
}

// =========================================================================
// Tag / Escape / URL Segmentation (guarantees zero markup corruption)
// =========================================================================

enum TextPiece<'a> {
    Protected(&'a str),
    Plain(&'a str),
}

fn split_protected_pieces(line: &str) -> Vec<TextPiece<'_>> {
    let mut pieces = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0usize;
    let mut plain_start = 0usize;

    while i < bytes.len() {
        // 1. ASS override block `{...}`
        if bytes[i] == b'{'
            && let Some(rel) = line[i + 1..].find('}')
        {
            if i > plain_start {
                pieces.push(TextPiece::Plain(&line[plain_start..i]));
            }
            let end = i + 1 + rel + 1;
            pieces.push(TextPiece::Protected(&line[i..end]));
            i = end;
            plain_start = end;
            continue;
        }
        // 2. HTML / WebVTT tag `<...>` (strict check so `< 5` is not swallowed)
        if bytes[i] == b'<'
            && let Some(rel) = line[i + 1..].find('>')
            && is_likely_markup_tag(&line[i + 1..i + 1 + rel])
        {
            if i > plain_start {
                pieces.push(TextPiece::Plain(&line[plain_start..i]));
            }
            let end = i + 1 + rel + 1;
            pieces.push(TextPiece::Protected(&line[i..end]));
            i = end;
            plain_start = end;
            continue;
        }
        // 3. ASS line/space escapes `\N`, `\n`, `\h`
        if bytes[i] == b'\\'
            && i + 1 < bytes.len()
            && matches!(bytes[i + 1], b'N' | b'n' | b'h')
        {
            if i > plain_start {
                pieces.push(TextPiece::Plain(&line[plain_start..i]));
            }
            let end = i + 2;
            pieces.push(TextPiece::Protected(&line[i..end]));
            i = end;
            plain_start = end;
            continue;
        }
        // 4. URLs (`http://`, `https://`, `www.`) — only check at ASCII `h`/`w` (guaranteed char boundary).
        // Guard only against preceding ASCII letters (NOT digits), so `۱۲۳https://...` and
        // `123https://...` (after Persian→Latin digit conversion) both consistently protect the URL.
        if matches!(bytes[i], b'h' | b'w')
            && (i == 0 || !bytes[i - 1].is_ascii_alphabetic())
            && (line[i..].starts_with("http://")
                || line[i..].starts_with("https://")
                || line[i..].starts_with("www."))
        {
            let rest = &line[i..];
            if i > plain_start {
                pieces.push(TextPiece::Plain(&line[plain_start..i]));
            }
            let len = rest
                .find(|c: char| {
                    c.is_whitespace() || !c.is_ascii() || matches!(c, '<' | '>' | '{' | '}' | '"' | '\'')
                })
                .unwrap_or(rest.len());
            let end = i + len;
            pieces.push(TextPiece::Protected(&line[i..end]));
            i = end;
            plain_start = end;
            continue;
        }

        i += 1;
    }

    if plain_start < line.len() {
        pieces.push(TextPiece::Plain(&line[plain_start..]));
    }
    pieces
}

fn is_likely_markup_tag(inner: &str) -> bool {
    let t = inner.trim();
    if t.is_empty() {
        return false;
    }
    let body = t.strip_prefix('/').unwrap_or(t);
    let Some(first) = body.chars().next() else {
        return false;
    };
    first.is_ascii_alphabetic()
}

fn normalize_persian_line(line: &str, opts: &PersianOrthographyOptions) -> String {
    let pieces = split_protected_pieces(line);
    // Determine RTL status on the combined plain text of this line (after normalizing letters).
    let mut normalized_pieces: Vec<(bool, String)> = Vec::with_capacity(pieces.len());
    let mut combined_plain = String::new();

    for piece in pieces {
        match piece {
            TextPiece::Protected(s) => normalized_pieces.push((true, s.to_string())),
            TextPiece::Plain(s) => {
                let step1 = normalize_plain_chars(s, opts);
                combined_plain.push_str(&step1);
                normalized_pieces.push((false, step1));
            }
        }
    }

    let is_rtl = line_is_rtl(&combined_plain);
    let mut out = String::with_capacity(line.len() + 16);

    for (protected, text) in normalized_pieces {
        if protected {
            out.push_str(&text);
            continue;
        }
        let mut cur = cleanup_zwnj(&text, false);
        if is_rtl && opts.fix_spacing {
            cur = collapse_repeated_ascii_spaces(&cur);
        }
        if opts.fix_joined_mi {
            cur = fix_joined_mi_verbs(&cur);
        }
        if opts.fix_zwnj_prefixes {
            cur = fix_spaced_mi_prefixes(&cur);
        }
        if opts.fix_zwnj_compounds {
            cur = fix_persian_compounds(&cur);
        }
        if opts.fix_zwnj_suffixes {
            cur = fix_persian_suffixes(&cur);
        }
        if opts.ezafe_style == EzafeStyle::HeZwnjYe {
            cur = convert_hamza_to_zwnj_ye(&cur);
        }
        cur = cleanup_zwnj(&cur, opts.strip_non_joining_zwnj);
        if is_rtl && opts.fix_punctuation {
            cur = fix_persian_punctuation(&cur);
        }
        if is_rtl && opts.convert_quotes_to_guillemets {
            cur = convert_quotes_to_guillemets(&cur);
        }
        if is_rtl && opts.fix_spacing {
            cur = fix_persian_spacing(&cur);
        }
        out.push_str(&cur);
    }

    out
}

// =========================================================================
// Step 1: Canonical Unicode Letters, Presentation Forms & Smart Digits
// =========================================================================

fn normalize_plain_chars(s: &str, opts: &PersianOrthographyOptions) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());

    for (i, &ch) in chars.iter().enumerate() {
        // Optional kashida removal
        if opts.strip_kashida && ch == '\u{0640}' {
            continue;
        }
        // Optional harakat removal (keep U+0654 hamza above for هٔ)
        if opts.strip_diacritics && is_harakat_to_strip(ch) {
            continue;
        }
        // Letter normalization (incl. Arabic Presentation Forms A & B)
        if opts.normalize_letters
            && let Some(mapped) = map_persian_presentation_or_variant(ch)
        {
            out.push_str(mapped);
            continue;
        }
        if opts.normalize_teh_marbuta && ch == 'ة' {
            out.push('ه');
            continue;
        }
        if ch == 'ۀ' {
            match opts.ezafe_style {
                EzafeStyle::HeHamza => {
                    out.push('ه');
                    out.push('\u{0654}');
                }
                EzafeStyle::HeZwnjYe => {
                    out.push('ه');
                    out.push(ZWNJ);
                    out.push('ی');
                }
                EzafeStyle::Keep => out.push('ۀ'),
            }
            continue;
        }
        // Smart digit conversion (protect digits inside Latin identifiers like MP4, H264, 1080p)
        match opts.digits {
            DigitStyle::Keep => out.push(ch),
            DigitStyle::Persian => {
                if ('٠'..='٩').contains(&ch) {
                    let d = (ch as u32) - ('٠' as u32);
                    out.push(char::from_u32('۰' as u32 + d).unwrap_or(ch));
                } else if ch.is_ascii_digit() && !digit_touches_latin_identifier(&chars, i) {
                    let d = (ch as u32) - ('0' as u32);
                    out.push(char::from_u32('۰' as u32 + d).unwrap_or(ch));
                } else {
                    out.push(ch);
                }
            }
            DigitStyle::Latin => {
                if ('۰'..='۹').contains(&ch) {
                    let d = (ch as u32) - ('۰' as u32);
                    out.push(char::from_u32('0' as u32 + d).unwrap_or(ch));
                } else if ('٠'..='٩').contains(&ch) {
                    let d = (ch as u32) - ('٠' as u32);
                    out.push(char::from_u32('0' as u32 + d).unwrap_or(ch));
                } else {
                    out.push(ch);
                }
            }
        }
    }
    out
}

fn digit_touches_latin_identifier(chars: &[char], idx: usize) -> bool {
    // Walk backward across contiguous ASCII digits
    let mut left = idx;
    while left > 0 && chars[left - 1].is_ascii_digit() {
        left -= 1;
    }
    if left > 0 && (chars[left - 1].is_ascii_alphabetic() || chars[left - 1] == '_') {
        return true;
    }
    // Check hyphenated code like `COVID-19` or `F-16`
    if left >= 2 && chars[left - 1] == '-' && chars[left - 2].is_ascii_alphabetic() {
        return true;
    }
    // Walk forward across contiguous ASCII digits
    let mut right = idx + 1;
    while right < chars.len() && chars[right].is_ascii_digit() {
        right += 1;
    }
    right < chars.len() && chars[right].is_ascii_alphabetic()
}

#[inline]
const fn is_harakat_to_strip(ch: char) -> bool {
    matches!(
        ch,
        '\u{064B}'..='\u{0653}' | '\u{0655}'..='\u{065F}' | '\u{0670}'
    )
}

/// Maps Arabic/Urdu variants and Arabic Presentation Forms A/B (`U+FB50..=U+FEFC`)
/// back to canonical standard Persian letters.
fn map_persian_presentation_or_variant(ch: char) -> Option<&'static str> {
    match ch {
        // Common Arabic / Urdu / Kurdish variants
        'ي' | 'ى' | 'ۍ' | 'ێ' | 'ې' | 'ے' => Some("ی"),
        'ك' | 'ګ' | 'ڪ' => Some("ک"),
        'ھ' | 'ە' => Some("ه"),
        // Presentation Forms-A (Persian letters پ چ ژ گ ک ی)
        '\u{FB56}'..='\u{FB59}' => Some("پ"),
        '\u{FB7A}'..='\u{FB7D}' => Some("چ"),
        '\u{FB8A}' | '\u{FB8B}' => Some("ژ"),
        '\u{FB8E}'..='\u{FB91}' => Some("ک"),
        '\u{FB92}'..='\u{FB95}' => Some("گ"),
        '\u{FBFC}'..='\u{FBFF}' => Some("ی"),
        // Presentation Forms-B (U+FE80..=U+FEFC)
        '\u{FE80}' => Some("ء"),
        '\u{FE81}' | '\u{FE82}' => Some("آ"),
        '\u{FE83}' | '\u{FE84}' => Some("أ"),
        '\u{FE85}' | '\u{FE86}' => Some("ؤ"),
        '\u{FE87}' | '\u{FE88}' => Some("إ"),
        '\u{FE89}'..='\u{FE8C}' => Some("ئ"),
        '\u{FE8D}' | '\u{FE8E}' => Some("ا"),
        '\u{FE8F}'..='\u{FE92}' => Some("ب"),
        '\u{FE93}' | '\u{FE94}' => Some("ه"),
        '\u{FE95}'..='\u{FE98}' => Some("ت"),
        '\u{FE99}'..='\u{FE9C}' => Some("ث"),
        '\u{FE9D}'..='\u{FEA0}' => Some("ج"),
        '\u{FEA1}'..='\u{FEA4}' => Some("ح"),
        '\u{FEA5}'..='\u{FEA8}' => Some("خ"),
        '\u{FEA9}' | '\u{FEAA}' => Some("د"),
        '\u{FEAB}' | '\u{FEAC}' => Some("ذ"),
        '\u{FEAD}' | '\u{FEAE}' => Some("ر"),
        '\u{FEAF}' | '\u{FEB0}' => Some("ز"),
        '\u{FEB1}'..='\u{FEB4}' => Some("س"),
        '\u{FEB5}'..='\u{FEB8}' => Some("ش"),
        '\u{FEB9}'..='\u{FEBC}' => Some("ص"),
        '\u{FEBD}'..='\u{FEC0}' => Some("ض"),
        '\u{FEC1}'..='\u{FEC4}' => Some("ط"),
        '\u{FEC5}'..='\u{FEC8}' => Some("ظ"),
        '\u{FEC9}'..='\u{FECC}' => Some("ع"),
        '\u{FECD}'..='\u{FED0}' => Some("غ"),
        '\u{FED1}'..='\u{FED4}' => Some("ف"),
        '\u{FED5}'..='\u{FED8}' => Some("ق"),
        '\u{FED9}'..='\u{FEDC}' => Some("ک"),
        '\u{FEDD}'..='\u{FEE0}' => Some("ل"),
        '\u{FEE1}'..='\u{FEE4}' => Some("م"),
        '\u{FEE5}'..='\u{FEE8}' => Some("ن"),
        '\u{FEE9}'..='\u{FEEC}' => Some("ه"),
        '\u{FEED}' | '\u{FEEE}' => Some("و"),
        '\u{FEEF}'..='\u{FEF4}' => Some("ی"),
        // Lam-Alef ligatures
        '\u{FEF5}' | '\u{FEF6}' => Some("لآ"),
        '\u{FEF7}' | '\u{FEF8}' => Some("لأ"),
        '\u{FEF9}' | '\u{FEFA}' => Some("لإ"),
        '\u{FEFB}' | '\u{FEFC}' => Some("لا"),
        _ => None,
    }
}

fn convert_hamza_to_zwnj_ye(s: &str) -> String {
    s.replace("ه\u{0654}", "ه\u{200C}ی")
}

// =========================================================================
// Step 2: ZWNJ Cleanup & Non-Joining Letter Rules
// =========================================================================

#[inline]
const fn is_non_left_joining(ch: char) -> bool {
    matches!(
        ch,
        'ا' | 'آ' | 'أ' | 'إ' | 'د' | 'ذ' | 'ر' | 'ز' | 'ژ' | 'و' | 'ؤ' | 'ة' | 'ۀ'
    )
}

#[inline]
pub(crate) const fn is_persian_word_letter(ch: char) -> bool {
    is_arabic_script(ch)
        && !is_combining_mark(ch)
        && !matches!(
            ch,
            '،' | '؟' | '؛' | '۰'..='۹' | '٠'..='٩' | '\u{0640}' | '\u{06D4}'
        )
}

fn cleanup_zwnj(s: &str, strip_after_non_joiners: bool) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    for (i, &ch) in chars.iter().enumerate() {
        if ch == ZWNJ {
            // Collapse duplicates
            if out.ends_with(ZWNJ) {
                continue;
            }
            // Strip ZWNJ at edges or adjacent to non-Persian characters (spaces, punctuation, digits)
            let prev = out.chars().last();
            let next = chars.get(i + 1).copied();
            let Some(p) = prev else {
                continue;
            };
            let Some(n) = next else {
                continue;
            };
            if !is_persian_word_letter(p) || !is_persian_word_letter(n) {
                continue;
            }
            if strip_after_non_joiners && is_non_left_joining(p) {
                continue;
            }
        }
        out.push(ch);
    }
    out
}

// =========================================================================
// Step 3: Joined `می` / `نمی` Verb Splitter (Allowlist of Verb Stems ONLY!)
// =========================================================================

/// Past stems that are valid bare (3rd-person singular) OR with personal/subjunctive endings.
const PERSIAN_PAST_STEMS: &[&str] = &[
    "رفت", "گفت", "کرد", "شد", "بود", "داشت", "خواست", "توانست", "تونست", "دانست", "دونست",
    "آمد", "اومد", "دید", "زد", "داد", "گرفت", "ماند", "موند", "نشست", "خواند", "خوند", "نوشت",
    "خورد", "برد", "آورد", "اورد", "فرستاد", "فهمید", "رسید", "پرسید", "کشید", "خرید", "فروخت",
    "ساخت", "انداخت", "شناخت", "گذاشت", "ذاشت", "افتاد", "ایستاد", "شنید", "ترسید", "خندید",
    "گریست", "دوید", "پرید", "بست", "شکست", "شست", "کشت", "گذشت", "گشت", "یافت", "پخت", "دوخت",
    "سوخت", "ریخت", "آموخت", "پرداخت", "پذیرفت", "پنداشت", "تراشید", "جنبید", "چرخید", "چید",
    "خوابید", "خوابوند", "درخشید", "دزدید", "راند", "رقصید", "ریخت", "سپرد", "ستود", "شمارد",
    "شمرد", "طلبید", "غلتید", "فشرد", "کوشید", "لرزید", "مالید", "نوشید", "نگریست", "ورزید",
    "هراسید", "پیچید", "پوشید", "تکاند", "جست", "چسبید", "خارید", "خمید", "خیسید", "دمید",
    "رنجید", "زارید", "زایید", "سابید", "سنجید", "شتافت", "شگفت", "غارید", "فرمود", "کاشت",
    "کند", "کوبید", "گداخت", "گزید", "گشود", "گنجید", "لغزید", "مکید", "نالید", "نامید",
    "نهاد", "نواخت", "نمود", "وررفت", "پایید", "پرستید", "پژمرد", "پسندید", "پوسید", "تابید",
];

/// Present stems that MUST be followed by a personal verb ending (`م`, `ی`, `د`, `یم`, `ید`, `ند`,
/// or colloquial `ه`, `ن`) — NEVER bare, so nouns like `میدان`, `میگو`, `میمون`, `میدون` stay untouched!
const PERSIAN_PRESENT_STEMS: &[&str] = &[
    "رو", "ر", "گوی", "گو", "گ", "کن", "شو", "ش", "باش", "دار", "خواه", "خوا", "توان",
    "تون", "دان", "دون", "آی", "آ", "بین", "زن", "ده", "د", "گیر", "مان", "مون", "نشین",
    "شین", "خوان", "خون", "نویس", "خور", "بر", "آور", "فرست", "فهم", "رس", "پرس", "کش",
    "خر", "فروش", "ساز", "انداز", "نداز", "شناس", "گذار", "ذار", "افت", "ایست", "شنو",
    "ترس", "خند", "گری", "دو", "پر", "بند", "شکن", "شوی", "شور", "گذر", "گرد", "یاب", "پز",
    "دوز", "سوز", "ریز", "آموز", "پرداز", "پذیر", "چرخ", "چین", "خواب", "دزد", "ران", "رقص",
    "سپار", "شمار", "نوش", "پوش", "پیچ", "چسب", "تاب", "بخش", "ارز", "بوی", "بوس", "جه", "جو",
    "جوش", "خیز", "درخش", "رسان", "رسون", "روید", "سنج", "شتاب", "شمر", "فرما", "کار", "کوب",
    "گشای", "لرز", "مال", "نام", "نواز", "نما", "پسند", "پاش", "پچ", "تکان", "تکون", "جنب",
];

const PAST_ENDINGS: &[&str] = &["", "م", "ی", "یم", "ید", "ند", "ن", "ه"];
const PRESENT_ENDINGS: &[&str] = &["م", "ی", "د", "یم", "ید", "ند", "ه", "ن"];

/// Explicitly protected Persian words that must NEVER be split on `می`/`نمی`.
const MI_PROTECTED_WORDS: &[&str] = &[
    "میدان", "میدون", "میگو", "میمون", "میوه", "میز", "میزان", "میخ", "میله", "میش", "میل",
    "میلاد", "میلان", "مین", "میهن", "میراث", "میهمان", "میان", "میانگین", "میعاد", "میثاق",
    "میزبان", "میقات", "میسر", "میکروب", "میلیون", "میلیارد", "میلیمتر", "میلیگرم", "میترا",
    "مینا", "مینو", "میثم", "میکروفون", "میکروسکوپ", "میرزا", "میرداماد", "میانه", "میانی",
    "میدانی", "میخک", "میخکوب", "میخانه", "میگسار", "میگون", "میمنت", "میمونک", "میرایی",
    "نمین", "نمیر", "نمید",
];

fn is_valid_joined_mi_verb(word: &str) -> Option<(&'static str, &str)> {
    if word.contains(ZWNJ) || MI_PROTECTED_WORDS.contains(&word) {
        return None;
    }
    let (prefix, rest) = if let Some(r) = word.strip_prefix("نمی") {
        ("نمی", r)
    } else {
        let r = word.strip_prefix("می")?;
        ("می", r)
    };
    if rest.chars().count() < 2 {
        return None;
    }
    // Check past stems (bare or with valid ending)
    for &stem in PERSIAN_PAST_STEMS {
        if let Some(tail) = rest.strip_prefix(stem)
            && PAST_ENDINGS.contains(&tail)
        {
            return Some((prefix, rest));
        }
    }
    // Check present stems (MUST have a non-empty personal ending!)
    for &stem in PERSIAN_PRESENT_STEMS {
        if let Some(tail) = rest.strip_prefix(stem)
            && PRESENT_ENDINGS.contains(&tail)
        {
            // Extra guard: avoid 1-char colloquial stems (`ر`, `گ`, `ش`, `د`) matching rare nouns
            // except exact colloquial endings (`رم/ری/ره/ریم/رید/رن`, `گم/گی/گه/گیم/گید/گن`,
            // `شم/شی/شه/شیم/شید/شن`, `دم/دی/ده/دیم/دید/دن`).
            if stem.chars().count() == 1 && tail == "د" {
                continue;
            }
            return Some((prefix, rest));
        }
    }
    None
}

fn fix_joined_mi_verbs(s: &str) -> String {
    map_persian_words(s, |word| {
        if let Some((prefix, rest)) = is_valid_joined_mi_verb(word) {
            format!("{prefix}{ZWNJ}{rest}")
        } else {
            word.to_string()
        }
    })
}

fn map_persian_words<F: Fn(&str) -> String>(s: &str, f: F) -> String {
    let mut out = String::with_capacity(s.len());
    let mut word_start: Option<usize> = None;

    for (idx, ch) in s.char_indices() {
        let in_word = is_persian_word_letter(ch) || ch == ZWNJ || ch == '\u{0654}';
        if in_word {
            if word_start.is_none() {
                word_start = Some(idx);
            }
        } else if let Some(ws) = word_start.take() {
            out.push_str(&f(&s[ws..idx]));
            out.push(ch);
        } else {
            out.push(ch);
        }
    }
    if let Some(ws) = word_start {
        out.push_str(&f(&s[ws..]));
    }
    out
}

// =========================================================================
// Step 4: Token-Aware Spaced Prefixes, Compounds & Suffixes
// =========================================================================

#[derive(Debug, Clone)]
enum Tok {
    Word(String),
    Other(String),
}

fn tokenize_words_and_other(s: &str) -> Vec<Tok> {
    let mut toks = Vec::new();
    let mut start = 0usize;
    let mut is_word = false;

    for (idx, ch) in s.char_indices() {
        let w = is_persian_word_letter(ch) || ch == ZWNJ || ch == '\u{0654}';
        if idx == 0 {
            is_word = w;
        } else if w != is_word {
            let slice = s[start..idx].to_string();
            toks.push(if is_word {
                Tok::Word(slice)
            } else {
                Tok::Other(slice)
            });
            start = idx;
            is_word = w;
        }
    }
    if start < s.len() {
        let slice = s[start..].to_string();
        toks.push(if is_word {
            Tok::Word(slice)
        } else {
            Tok::Other(slice)
        });
    }
    toks
}

fn join_toks(toks: &[Tok]) -> String {
    let mut out = String::new();
    for t in toks {
        match t {
            Tok::Word(w) | Tok::Other(w) => out.push_str(w),
        }
    }
    out
}

fn is_single_space(tok: &Tok) -> bool {
    matches!(tok, Tok::Other(s) if s == " ")
}

/// Words that follow noun/month/note `می` (never a verbal prefix).
const MI_NON_VERB_NEXT: &[&str] = &[
    "و", "را", "به", "در", "از", "با", "بر", "تا", "که", "یا", "اما", "ولی", "هم", "نیز", "است",
    "نیست", "فا", "این", "آن", "یک", "من", "تو", "او", "ما", "شما", "آنها", "آن‌ها", "ها", "های",
];

/// Preceding words that indicate `می` is a noun (May / wine / musical note), NOT a verbal prefix.
const MI_NOUN_PREV: &[&str] = &[
    "ماه", "جام", "باده", "ساغر", "شراب", "پیاله", "پیمانه", "سبوی", "سبو", "نت", "ر",
];

/// Words that follow `نمی` as a preposition (rare noun `نَمِی`).
const NEMI_NON_VERB_NEXT: &[&str] = &["و", "را", "به", "در", "از", "با", "که", "است"];

fn fix_spaced_mi_prefixes(s: &str) -> String {
    let mut toks = tokenize_words_and_other(s);
    let mut i = 0usize;
    while i + 2 < toks.len() {
        if is_single_space(&toks[i + 1])
            && let (Tok::Word(w1), Tok::Word(w2)) = (&toks[i], &toks[i + 2])
        {
            let prev_word = if i >= 2 && is_single_space(&toks[i - 1]) {
                match &toks[i - 2] {
                    Tok::Word(pw) => Some(pw.as_str()),
                    _ => None,
                }
            } else {
                None
            };

            let should_join = if w1 == "نمی" {
                !NEMI_NON_VERB_NEXT.contains(&w2.as_str())
            } else if w1 == "می" {
                !MI_NON_VERB_NEXT.contains(&w2.as_str())
                    && !prev_word.is_some_and(|pw| MI_NOUN_PREV.contains(&pw))
            } else {
                false
            };

            if should_join {
                let merged = format!("{w1}{ZWNJ}{w2}");
                toks[i] = Tok::Word(merged);
                toks.drain(i + 1..=i + 2);
                continue;
            }
        }
        i += 1;
    }
    join_toks(&toks)
}

/// Function words that must NEVER receive a plural/comparative suffix via ZWNJ.
const NON_SUFFIX_HOST_WORDS: &[&str] = &[
    "و", "یا", "که", "را", "از", "به", "در", "با", "بر", "تا", "اما", "ولی", "نه", "بله", "آره",
    "هی", "ای", "آی", "هم", "نیز", "اگر", "چون", "پس", "برای", "خیلی", "خیس",
];

/// Plural suffixes joined with ZWNJ (`کتاب ها` → `کتاب‌ها`).
const PLURAL_SUFFIXES: &[&str] = &[
    "هایشان", "هایمان", "هایتان", "هاشون", "هامون", "هاتون", "هایی", "هایم", "هایت", "هایش",
    "های", "هام", "هات", "هاش", "ها",
];

/// Comparative/superlative suffixes joined with ZWNJ (`بزرگ تر` → `بزرگ‌تر`, `بهترین`).
const COMP_SUFFIXES: &[&str] = &["ترین", "تری", "ترند", "ترها", "ترش", "تر"];

/// Enclitic suffixes after final silent-`ه` (`رفته ام` → `رفته‌ام`, `خانه اش` → `خانه‌اش`).
/// Note: `است` is intentionally EXCLUDED (`رفته است` keeps a space per Academy rules).
const HE_ENCLITICS: &[&str] = &["ام", "ات", "اش", "ای", "ایم", "اید", "اند"];
const HE_ENCLITIC_EXCLUDED_HOSTS: &[&str] = &["که", "به", "نه", "چه", "سه", "ده", "مه"];

fn fix_persian_suffixes(s: &str) -> String {
    let mut toks = tokenize_words_and_other(s);
    let mut i = 0usize;
    while i + 2 < toks.len() {
        if is_single_space(&toks[i + 1])
            && let (Tok::Word(w1), Tok::Word(w2)) = (&toks[i], &toks[i + 2])
        {
            let host_ok = !NON_SUFFIX_HOST_WORDS.contains(&w1.as_str()) && !w1.is_empty();
            let join_plural = host_ok && PLURAL_SUFFIXES.contains(&w2.as_str());
            let join_comp = host_ok
                && COMP_SUFFIXES.contains(&w2.as_str())
                && !matches!(w1.as_str(), "یک" | "این" | "آن" | "هر" | "هیچ" | "چه");
            let join_he_enclitic = w1.ends_with('ه')
                && w1.chars().count() >= 2
                && !HE_ENCLITIC_EXCLUDED_HOSTS.contains(&w1.as_str())
                && HE_ENCLITICS.contains(&w2.as_str());

            if join_plural || join_comp || join_he_enclitic {
                let merged = format!("{w1}{ZWNJ}{w2}");
                toks[i] = Tok::Word(merged);
                toks.drain(i + 1..=i + 2);
                continue;
            }
        }
        i += 1;
    }
    join_toks(&toks)
}

/// Words that must NOT join with `بی ` (`بی تو`, `بی من`, `بی او`, `بی آنکه`, `بی شک` DOES join!).
const BI_NON_COMPOUND_NEXT: &[&str] = &[
    "من", "تو", "او", "ما", "شما", "آن", "این", "آنها", "آن‌ها", "آنکه", "اینکه", "و", "را", "به",
    "در", "از", "با", "بر", "تا", "که", "یا", "است", "بود", "شد", "نیست", "یک", "هم", "هیچ", "بی",
    "کسی", "چیزی", "هیچ‌کس",
];

/// Curated unambiguous two-word Persian compounds joined with ZWNJ.
const EXACT_ZWNJ_COMPOUNDS: &[(&str, &str)] = &[
    ("هیچ", "کس"),
    ("هیچ", "یک"),
    ("هیچ", "کدام"),
    ("هیچ", "گاه"),
    ("هیچ", "وقت"),
    ("هیچ", "چیز"),
    ("هیچ", "جا"),
    ("همین", "طور"),
    ("همان", "طور"),
    ("این", "طور"),
    ("آن", "طور"),
    ("این", "گونه"),
    ("آن", "گونه"),
    ("این", "قدر"),
    ("آن", "قدر"),
    ("همین", "قدر"),
    ("همان", "قدر"),
    ("هم", "زمان"),
    ("هم", "کار"),
    ("هم", "کاری"),
    ("هم", "وطن"),
    ("هم", "تیمی"),
    ("هم", "اتاقی"),
    ("هم", "کلاسی"),
    ("هم", "بازی"),
    ("هم", "دست"),
    ("هم", "صدا"),
    ("هم", "نام"),
    ("هم", "سن"),
    ("هم", "سفر"),
    ("هم", "نشین"),
    ("هم", "عقیده"),
    ("هم", "خون"),
    ("یک", "شنبه"),
    ("سه", "شنبه"),
    ("پنج", "شنبه"),
    ("یک", "باره"),
    ("یک", "دفعه"),
    ("یک", "نواخت"),
    ("یک", "پارچه"),
    ("فوق", "العاده"),
    ("بین", "المللی"),
    ("خوش", "حال"),
    ("خوش", "حالم"),
    ("خوش", "بخت"),
    ("خوش", "مزه"),
    ("خوش", "بین"),
    ("خوش", "شانس"),
    ("خوش", "اخلاق"),
    ("خوش", "تیپ"),
    ("سپاس", "گزار"),
    ("سپاس", "گزارم"),
    ("عقب", "نشینی"),
    ("غیر", "ممکن"),
    ("غیر", "قانونی"),
    ("غیر", "عادی"),
    ("غیر", "قابل"),
    ("غیر", "مجاز"),
    ("غیر", "رسمی"),
    ("غیر", "مستقیم"),
    ("غیر", "منطقی"),
    ("غیر", "طبیعی"),
    ("ضد", "گلوله"),
    ("ضد", "آب"),
    ("ضد", "عفونی"),
    ("ضد", "حمله"),
];

fn fix_persian_compounds(s: &str) -> String {
    let mut toks = tokenize_words_and_other(s);
    let mut i = 0usize;
    while i + 2 < toks.len() {
        if is_single_space(&toks[i + 1])
            && let (Tok::Word(w1), Tok::Word(w2)) = (&toks[i], &toks[i + 2])
        {
            let join_bi = w1 == "بی" && !BI_NON_COMPOUND_NEXT.contains(&w2.as_str());
            let join_exact = EXACT_ZWNJ_COMPOUNDS
                .iter()
                .any(|&(a, b)| a == w1.as_str() && b == w2.as_str());

            if join_bi || join_exact {
                let merged = format!("{w1}{ZWNJ}{w2}");
                toks[i] = Tok::Word(merged);
                toks.drain(i + 1..=i + 2);
                continue;
            }
        }
        i += 1;
    }
    join_toks(&toks)
}

// =========================================================================
// Step 5: RTL Punctuation, Guillemets & Spacing
// =========================================================================

fn fix_persian_punctuation(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    for (i, &ch) in chars.iter().enumerate() {
        let prev_digit = i > 0 && is_any_digit(chars[i - 1]);
        let next_digit = i + 1 < chars.len() && is_any_digit(chars[i + 1]);
        match ch {
            ',' if !(prev_digit && next_digit) => out.push('،'),
            '?' => out.push('؟'),
            ';' => out.push('؛'),
            _ => out.push(ch),
        }
    }
    out
}

#[inline]
const fn is_any_digit(ch: char) -> bool {
    ch.is_ascii_digit() || matches!(ch, '۰'..='۹' | '٠'..='٩')
}

fn convert_quotes_to_guillemets(s: &str) -> String {
    let quote_count = s.chars().filter(|&c| c == '"').count();
    if quote_count < 2 || quote_count % 2 != 0 {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut open = true;
    for ch in s.chars() {
        if ch == '"' {
            out.push(if open { '«' } else { '»' });
            open = !open;
        } else {
            out.push(ch);
        }
    }
    out
}

fn collapse_repeated_ascii_spaces(s: &str) -> String {
    if !s.contains("  ") {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut prev_space = false;
    for ch in s.chars() {
        if ch == ' ' {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = false;
        }
    }
    out
}

fn fix_persian_spacing(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());

    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        // Consume an entire contiguous run of ASCII spaces and inspect the true
        // first non-space character so multi-space runs before punctuation (e.g. "   ؟")
        // are stripped cleanly in a single idempotent pass.
        if ch == ' ' {
            while i < chars.len() && chars[i] == ' ' {
                i += 1;
            }
            if let Some(&next) = chars.get(i) {
                let is_ellipsis = next == '.'
                    && chars.get(i + 1) == Some(&'.')
                    && chars.get(i + 2) == Some(&'.');
                let after_leading_dash = matches!(
                    out.trim_start_matches(|c: char| {
                        c.is_whitespace() || crate::rtl::is_bidi_control(c)
                    }),
                    "-" | "–" | "—"
                );
                if !after_leading_dash
                    && (matches!(next, '،' | '؛' | '؟' | '!' | ':' | '»' | ')' | ']')
                        || (next == '.' && !is_ellipsis))
                {
                    continue;
                }
            }
            // Drop space run immediately after opening brackets (`«`, `(`, `[`)
            if out.ends_with(['«', '(', '[']) {
                continue;
            }
            if !out.ends_with(' ') {
                out.push(' ');
            }
            continue;
        }

        out.push(ch);

        // Ensure single space AFTER `،`, `؛`, `؟`, `»`, `)`, `]` when followed directly by a word/digit
        if matches!(ch, '،' | '؛' | '؟' | '»' | ')' | ']')
            && let Some(&next) = chars.get(i + 1)
            && (is_persian_word_letter(next)
                || next.is_alphabetic()
                || is_any_digit(next)
                || matches!(next, '«' | '(' | '['))
        {
            out.push(' ');
        }

        i += 1;
    }
    out
}
