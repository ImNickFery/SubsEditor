//! RTL (Right-to-Left), BiDi, Persian (Farsi), and script detection utilities.
//!
//! First-class support for Persian and Arabic subtitles, including:
//! - Arabic → Persian letter normalization (`ي`/`ى` → `ی`, `ك` → `ک`, `ۀ` → `هٔ`)
//! - Punctuation normalization (`,` → `،`, `?` → `؟`, `;` → `؛` in Persian text)
//! - ZWNJ (نیم‌فاصله) normalization for common prefixes/suffixes (`می `, `نمی `, ` ها`)
//! - BiDi directional control mark stripping & clean RLE/PDF or RLM wrapping
//! - Visual character width counting (ignoring zero-width marks & combining diacritics)
//! - Automatic script/language family detection

/// Unicode Left-to-Right Mark.
pub const LRM: char = '\u{200E}';
/// Unicode Right-to-Left Mark.
pub const RLM: char = '\u{200F}';
/// Unicode Zero-Width Non-Joiner (نیم‌فاصله).
pub const ZWNJ: char = '\u{200C}';
/// Unicode Right-to-Left Embedding.
pub const RLE: char = '\u{202B}';
/// Unicode Left-to-Right Embedding.
pub const LRE: char = '\u{202A}';
/// Unicode Pop Directional Formatting.
pub const PDF: char = '\u{202C}';
/// Unicode Right-to-Left Isolate.
pub const RLI: char = '\u{2067}';
/// Unicode First Strong Isolate.
pub const FSI: char = '\u{2068}';
/// Unicode Pop Directional Isolate.
pub const PDI: char = '\u{2069}';

/// Broad script/language family detected from subtitle text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DetectedScript {
    /// Latin (English, French, Spanish, German, etc.).
    Latin,
    /// Persian (Farsi).
    Persian,
    /// Arabic.
    Arabic,
    /// Hebrew.
    Hebrew,
    /// Cyrillic (Russian, Ukrainian, etc.).
    Cyrillic,
    /// Greek.
    Greek,
    /// CJK (Chinese, Japanese, Korean).
    Cjk,
    /// Mixed or indeterminate.
    Unknown,
}

impl DetectedScript {
    /// Returns `true` if the script is primarily Right-to-Left.
    #[inline]
    pub const fn is_rtl(self) -> bool {
        matches!(self, Self::Persian | Self::Arabic | Self::Hebrew)
    }

    /// Returns a representative ISO 639-1 language code hint.
    pub const fn lang_hint(self) -> &'static str {
        match self {
            Self::Persian => "fa",
            Self::Arabic => "ar",
            Self::Hebrew => "he",
            Self::Cyrillic => "ru",
            Self::Greek => "el",
            Self::Cjk => "zh",
            Self::Latin | Self::Unknown => "en",
        }
    }
}

/// Strategy for wrapping RTL lines with Unicode BiDi control characters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BidiMode {
    /// Strip all directional control characters (`RLM`, `LRM`, `RLE`, `LRE`, `PDF`, `RLI`, `FSI`, `PDI`).
    Strip,
    /// Wrap each RTL line with `RLE` (`\u{202B}`) and `PDF` (`\u{202C}`) (classic player compatibility).
    RlePdf,
    /// Wrap each RTL line with `RLI` (`\u{2067}`) and `PDI` (`\u{2069}`) (modern Unicode isolate).
    Isolate,
    /// Prefix each RTL line with `RLM` (`\u{200F}`).
    PrefixRlm,
}

/// Returns `true` if `ch` is an invisible Unicode directional control mark.
#[inline]
pub const fn is_bidi_control(ch: char) -> bool {
    matches!(
        ch,
        '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{061C}'
    )
}

/// Returns `true` if `ch` is an Arabic/Persian combining diacritic (harakat/tashdid/etc.).
#[inline]
pub const fn is_combining_mark(ch: char) -> bool {
    matches!(
        ch,
        '\u{0300}'..='\u{036F}'
            | '\u{0610}'..='\u{061A}'
            | '\u{064B}'..='\u{065F}'
            | '\u{0670}'
            | '\u{06D6}'..='\u{06DC}'
            | '\u{06DF}'..='\u{06E4}'
            | '\u{06E7}'..='\u{06E8}'
            | '\u{06EA}'..='\u{06ED}'
    )
}

/// Counts visible characters in a line, excluding zero-width BiDi marks, ZWNJ, and combining diacritics.
pub fn visible_char_count(s: &str) -> usize {
    s.chars()
        .filter(|&c| !is_bidi_control(c) && !is_combining_mark(c) && c != ZWNJ && c != '\u{200D}')
        .count()
}

/// Returns `true` if `ch` belongs to the Arabic/Persian Unicode block.
#[inline]
pub const fn is_arabic_script(ch: char) -> bool {
    matches!(
        ch,
        '\u{0600}'..='\u{06FF}'
            | '\u{0750}'..='\u{077F}'
            | '\u{08A0}'..='\u{08FF}'
            | '\u{FB50}'..='\u{FDFF}'
            | '\u{FE70}'..='\u{FEFF}'
    )
}

/// Returns `true` if `ch` is a distinctly Persian letter (`پ`, `چ`, `ژ`, `گ`, `ک`, `ی`).
#[inline]
pub const fn is_persian_specific(ch: char) -> bool {
    matches!(ch, 'پ' | 'چ' | 'ژ' | 'گ' | 'ک' | 'ی' | ZWNJ)
}

/// Detects the dominant script of a text sample.
pub fn detect_script(text: &str) -> DetectedScript {
    let mut latin = 0usize;
    let mut arabic_block = 0usize;
    let mut persian_hint = 0usize;
    let mut hebrew = 0usize;
    let mut cyrillic = 0usize;
    let mut greek = 0usize;
    let mut cjk = 0usize;

    for ch in text.chars() {
        if is_persian_specific(ch) {
            persian_hint += 1;
            arabic_block += 1;
        } else if is_arabic_script(ch) && ch.is_alphabetic() {
            arabic_block += 1;
        } else if matches!(ch, '\u{0590}'..='\u{05FF}') && ch.is_alphabetic() {
            hebrew += 1;
        } else if matches!(ch, '\u{0400}'..='\u{04FF}') && ch.is_alphabetic() {
            cyrillic += 1;
        } else if matches!(ch, '\u{0370}'..='\u{03FF}') && ch.is_alphabetic() {
            greek += 1;
        } else if matches!(
            ch,
            '\u{4E00}'..='\u{9FFF}' | '\u{3040}'..='\u{30FF}' | '\u{AC00}'..='\u{D7AF}'
        ) {
            cjk += 1;
        } else if ch.is_ascii_alphabetic() {
            latin += 1;
        }
    }

    let max = [arabic_block, hebrew, cyrillic, greek, cjk, latin]
        .into_iter()
        .max()
        .unwrap_or(0);
    if max == 0 {
        return DetectedScript::Unknown;
    }
    if max == arabic_block {
        if persian_hint > 0 {
            DetectedScript::Persian
        } else {
            DetectedScript::Arabic
        }
    } else if max == hebrew {
        DetectedScript::Hebrew
    } else if max == cyrillic {
        DetectedScript::Cyrillic
    } else if max == greek {
        DetectedScript::Greek
    } else if max == cjk {
        DetectedScript::Cjk
    } else {
        DetectedScript::Latin
    }
}

/// Returns `true` if a line has meaningful RTL content (at least 1/3 of strong letters),
/// so lines like `{not a block هذا صحيح.` still receive BiDi embedding while mostly-English
/// lines with a single loanword remain LTR.
fn line_has_significant_rtl(line: &str) -> bool {
    let mut rtl = 0usize;
    let mut ltr = 0usize;
    for ch in line.chars() {
        if is_arabic_script(ch) || matches!(ch, '\u{0590}'..='\u{05FF}') {
            if ch.is_alphabetic() {
                rtl += 1;
            }
        } else if ch.is_ascii_alphabetic() {
            ltr += 1;
        }
    }
    rtl > 0 && rtl * 2 >= ltr
}

/// Returns `true` if a single line contains RTL letters as its dominant strong script.
pub fn line_is_rtl(line: &str) -> bool {
    let mut rtl = 0usize;
    let mut ltr = 0usize;
    for ch in line.chars() {
        if is_arabic_script(ch) || matches!(ch, '\u{0590}'..='\u{05FF}') {
            if ch.is_alphabetic() {
                rtl += 1;
            }
        } else if ch.is_ascii_alphabetic() {
            ltr += 1;
        }
    }
    rtl > 0 && rtl >= ltr
}

/// Strips all Unicode BiDi directional control characters from `text`.
pub fn strip_bidi_controls(text: &str) -> String {
    text.chars().filter(|&c| !is_bidi_control(c)).collect()
}

/// Applies the requested [`BidiMode`] to each non-empty line in `text`.
///
/// Matches Subtitle Edit's `Utilities.FixRtlViaUnicodeChars`:
/// - Strips existing directional control characters first (fully idempotent).
/// - Leaves ASS vector drawings (`{\p1}...`, `{\an8\p4}...`) untouched.
/// - Leaves look-alike tags (`{\pos(...)}`, `{\pbo3}`, `{\fsp4}`, `{\p0}`) eligible for embedding.
/// - Places directional marks **after** leading ASS override blocks (`{\i1}`, `{\an8}{\pos(10,20)}`)
///   and **inside** matching outer HTML tags (`<i>...</i>`).
/// - Leaves markup-only lines (`{\an8}`) untouched.
/// - Treats unclosed `{...` braces as literal text.
pub fn apply_bidi_mode(text: &str, mode: BidiMode) -> String {
    let lines: Vec<String> = text
        .split('\n')
        .map(|line| {
            let clean = strip_bidi_controls(line);
            if mode == BidiMode::Strip || clean.trim().is_empty() {
                return clean;
            }
            if is_ass_drawing(&clean) {
                return clean;
            }
            let (prefix, core, suffix) = split_outer_markup(&clean);
            if core.trim().is_empty() || !line_has_significant_rtl(core) {
                return clean;
            }
            match mode {
                BidiMode::Strip => clean,
                BidiMode::RlePdf => format!("{prefix}{RLE}{core}{PDF}{suffix}"),
                BidiMode::Isolate => format!("{prefix}{RLI}{core}{PDI}{suffix}"),
                BidiMode::PrefixRlm => format!("{prefix}{RLM}{core}{suffix}"),
            }
        })
        .collect();
    lines.join("\n")
}

/// Detects an active ASS vector drawing command (`\p1`, `\p2`, ..., `\p9` — NOT `\pos`, `\pbo`, `\p0`, `\fsp`).
fn is_ass_drawing(line: &str) -> bool {
    let mut i = 0;
    let bytes = line.as_bytes();
    while i < bytes.len() {
        if bytes[i] == b'{'
            && let Some(end_rel) = line[i..].find('}')
        {
            let tag = &line[i + 1..i + end_rel];
            if tag.starts_with('\\') {
                for cmd in tag.split('\\') {
                    if let Some(rest) = cmd.strip_prefix('p')
                        && let Some(first) = rest.chars().next()
                        && ('1'..='9').contains(&first)
                        && rest.chars().all(|c| c.is_ascii_digit())
                    {
                        return true;
                    }
                }
            }
            i += end_rel + 1;
            continue;
        }
        i += 1;
    }
    false
}

/// Splits a line into `(leading_markup, inner_text, trailing_markup)` so BiDi controls
/// sit after leading ASS `{\...}` blocks and inside outer HTML tags like `<i>...</i>`.
fn split_outer_markup(line: &str) -> (&str, &str, &str) {
    let mut start = 0usize;
    let mut end = line.len();

    // Advance past leading ASS override blocks `{\...}` and opening HTML tags `<...>`.
    loop {
        let slice = &line[start..end];
        if slice.starts_with("{\\")
            && let Some(rel) = slice.find('}')
        {
            start += rel + 1;
            continue;
        }
        if slice.starts_with('<')
            && !slice.starts_with("</")
            && let Some(rel) = slice.find('>')
        {
            let inner = slice[1..rel].trim();
            let name = inner
                .split(|c: char| c.is_whitespace() || c == '.')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            if matches!(name.as_str(), "i" | "b" | "u" | "s" | "font" | "v" | "c") {
                start += rel + 1;
                continue;
            }
        }
        break;
    }

    // Retreat past trailing closing HTML tags `</...>`.
    loop {
        let slice = &line[start..end];
        if slice.ends_with('>')
            && let Some(open) = slice.rfind("</")
        {
            let inner = slice[open + 2..slice.len() - 1].trim().to_ascii_lowercase();
            if matches!(inner.as_str(), "i" | "b" | "u" | "s" | "font" | "v" | "c") {
                end = start + open;
                continue;
            }
        }
        break;
    }

    (&line[..start], &line[start..end], &line[end..])
}

/// Normalizes Persian (Farsi) text using [`crate::persian::normalize_persian_text`]
/// with standard orthography rules (Arabic/Urdu/Presentation-Form letters → Persian,
/// ZWNJ prefixes/suffixes/compounds with false-positive guards, RTL punctuation, and
/// optional Latin-identifier-safe Persian digits).
pub fn normalize_persian(text: &str, convert_digits_to_persian: bool) -> String {
    let mut opts = crate::persian::PersianOrthographyOptions::standard();
    opts.digits = if convert_digits_to_persian {
        crate::persian::DigitStyle::Persian
    } else {
        crate::persian::DigitStyle::Keep
    };
    crate::persian::normalize_persian_text(text, &opts)
}
