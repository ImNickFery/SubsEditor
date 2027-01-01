//! Dictionaries (`NameList`, `AbbreviationList`, `NoBreakAfterList`),
//! tag-safe smart casing (`change_casing`), and dialogue dash/space styling
//! (`DialogueStyle`), inspired by Subtitle Edit (`libse`).

use crate::model::Subtitle;

/// A case-preserving proper-noun / acronym dictionary (compatible with Subtitle Edit's
/// `NamesList` / `en_names.xml` format).
#[derive(Debug, Clone, Default)]
pub struct NameList {
    names: Vec<String>,
}

const DEFAULT_NAMES: &[&str] = &[
    // Multi-word places & institutions
    "New York City",
    "New York",
    "Los Angeles",
    "San Francisco",
    "Las Vegas",
    "United States",
    "United Kingdom",
    "Middle East",
    "North America",
    "South America",
    "Great Britain",
    "White House",
    "World War",
    // Days & months
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
    "January",
    "February",
    "March",
    "April",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
    // Languages & countries
    "English",
    "Persian",
    "Farsi",
    "Arabic",
    "French",
    "German",
    "Spanish",
    "Italian",
    "Russian",
    "Japanese",
    "Chinese",
    "Korean",
    "Turkish",
    "Iran",
    "Tehran",
    "America",
    "American",
    "Europe",
    "European",
    "London",
    "Paris",
    "Berlin",
    "Tokyo",
    "Rome",
    "Moscow",
    // Common names & titles
    "John",
    "James",
    "Michael",
    "David",
    "Robert",
    "William",
    "Richard",
    "Thomas",
    "Charles",
    "Mary",
    "Sarah",
    "Emily",
    "Emma",
    "Anna",
    "Peter",
    "Paul",
    "Jack",
    "Joe",
    "Pete",
    "Alice",
    "Bob",
    "Charlie",
    "Daniel",
    "Alex",
    "Maria",
    "Ali",
    "Reza",
    "Sara",
    "Nima",
    "O'Brien",
    "McDonald's",
    "van Gogh",
    // Acronyms & brands
    "NASA",
    "FBI",
    "CIA",
    "NSA",
    "UN",
    "EU",
    "UK",
    "USA",
    "U.S.A.",
    "U.S.",
    "DNA",
    "RNA",
    "AI",
    "CPU",
    "GPU",
    "TV",
    "DVD",
    "CD",
    "OK",
    "VIP",
    "CEO",
    "Ph.D.",
    "iPhone",
    "iPad",
    "YouTube",
    "Netflix",
    "Google",
    "Rust",
];

impl NameList {
    /// Creates an empty [`NameList`].
    pub fn new() -> Self {
        Self { names: Vec::new() }
    }

    /// Creates a [`NameList`] populated with curated common names, places, days,
    /// months, languages, and acronyms.
    pub fn builtin_default() -> Self {
        let mut list = Self::new();
        for &n in DEFAULT_NAMES {
            list.add(n);
        }
        list
    }

    /// Adds a name (deduplicated case-insensitively; later additions override casing).
    pub fn add(&mut self, name: impl AsRef<str>) {
        let trimmed = name.as_ref().trim();
        if trimmed.is_empty() {
            return;
        }
        let lower = trimmed.to_lowercase();
        if let Some(existing) = self.names.iter_mut().find(|n| n.to_lowercase() == lower) {
            *existing = trimmed.to_string();
        } else {
            self.names.push(trimmed.to_string());
        }
    }

    /// Removes a name (case-insensitive). Returns `true` if removed.
    pub fn remove(&mut self, name: &str) -> bool {
        let lower = name.trim().to_lowercase();
        let before = self.names.len();
        self.names.retain(|n| n.to_lowercase() != lower);
        self.names.len() < before
    }

    /// Returns `true` if `name` is present (case-insensitive).
    pub fn contains(&self, name: &str) -> bool {
        let lower = name.trim().to_lowercase();
        self.names.iter().any(|n| n.to_lowercase() == lower)
    }

    /// Number of entries in the list.
    pub fn len(&self) -> usize {
        self.names.len()
    }

    /// Returns `true` if empty.
    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    /// Returns all entries.
    pub fn entries(&self) -> &[String] {
        &self.names
    }

    /// Parses Subtitle Edit's XML names format (`<names><name>...</name></names>`),
    /// ignoring any `<blacklist>` section.
    pub fn from_subtitle_edit_xml(xml: &str) -> Self {
        let mut list = Self::new();
        // Strip `<blacklist>...</blacklist>` blocks if present.
        let cleaned = strip_xml_section(xml, "blacklist");
        let mut rest = cleaned.as_str();
        while let Some(start) = rest.find("<name>") {
            let after = &rest[start + 6..];
            let Some(end) = after.find("</name>") else {
                break;
            };
            let entry = decode_basic_xml_entities(after[..end].trim());
            list.add(entry);
            rest = &after[end + 7..];
        }
        list
    }

    /// Exports this [`NameList`] in Subtitle Edit XML format.
    pub fn to_subtitle_edit_xml(&self) -> String {
        let mut out = String::from("<names>\n");
        for name in &self.names {
            let esc = name
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;");
            out.push_str("  <name>");
            out.push_str(&esc);
            out.push_str("</name>\n");
        }
        out.push_str("</names>\n");
        out
    }

    /// Parses a newline-separated name list (ignoring blank lines and `#` comments).
    pub fn from_lines(text: &str) -> Self {
        let mut list = Self::new();
        for line in text.lines() {
            let t = line.trim();
            if !t.is_empty() && !t.starts_with('#') {
                list.add(t);
            }
        }
        list
    }

    /// Applies proper-noun casing from this list to `text`, leaving HTML/ASS markup tags
    /// completely untouched. Longest multi-word names are matched first.
    pub fn apply_to_text(&self, text: &str) -> String {
        if self.names.is_empty() || text.is_empty() {
            return text.to_string();
        }
        let mut sorted: Vec<(&str, String)> = self
            .names
            .iter()
            .map(|n| (n.as_str(), n.to_lowercase()))
            .collect();
        sorted.sort_by_key(|a| std::cmp::Reverse(a.0.chars().count()));

        let mut out = String::with_capacity(text.len());
        for (is_tag, seg) in split_markup_segments(text) {
            if is_tag {
                out.push_str(seg);
            } else {
                out.push_str(&apply_names_plain(seg, &sorted));
            }
        }
        out
    }
}

fn apply_names_plain(plain: &str, sorted_names: &[(&str, String)]) -> String {
    let mut current = plain.to_string();
    for &(canonical, ref lower_needle) in sorted_names {
        if lower_needle.is_empty() {
            continue;
        }
        current = replace_word_case_insensitive(&current, lower_needle, canonical);
    }
    current
}

fn replace_word_case_insensitive(text: &str, lower_needle: &str, replacement: &str) -> String {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let needle_chars: Vec<char> = lower_needle.chars().collect();
    let nlen = needle_chars.len();
    if nlen == 0 || chars.len() < nlen {
        return text.to_string();
    }

    // Lowercase each char (1-to-1 fast path for BMP/standard scripts).
    let lower_chars: Vec<char> = chars
        .iter()
        .map(|&(_, c)| c.to_lowercase().next().unwrap_or(c))
        .collect();

    let mut out = String::with_capacity(text.len());
    let mut i = 0usize;
    let mut last_byte = 0usize;

    while i + nlen <= chars.len() {
        let mut matched = true;
        for j in 0..nlen {
            if lower_chars[i + j] != needle_chars[j] {
                matched = false;
                break;
            }
        }
        if matched {
            let prev_ok = i == 0 || !is_word_char(chars[i - 1].1);
            let next_ok = i + nlen == chars.len() || !is_word_char(chars[i + nlen].1);
            // Avoid replacing inside contractions like `can't` unless needle contains `'`.
            let apostrophe_ok = if !lower_needle.contains('\'') {
                let prev_apos = i > 0 && chars[i - 1].1 == '\'' && i >= 2 && chars[i - 2].1.is_alphabetic();
                !prev_apos
            } else {
                true
            };
            if prev_ok && next_ok && apostrophe_ok {
                let start_byte = chars[i].0;
                let end_byte = if i + nlen < chars.len() {
                    chars[i + nlen].0
                } else {
                    text.len()
                };
                out.push_str(&text[last_byte..start_byte]);
                out.push_str(replacement);
                last_byte = end_byte;
                i += nlen;
                continue;
            }
        }
        i += 1;
    }

    if last_byte == 0 {
        return text.to_string();
    }
    out.push_str(&text[last_byte..]);
    out
}

#[inline]
fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

/// Abbreviation dictionary used to distinguish abbreviations (`Mr.`, `Dr.`, `e.g.`, `U.S.A.`)
/// from true sentence-ending periods.
#[derive(Debug, Clone, Default)]
pub struct AbbreviationList {
    items: Vec<String>,
}

const DEFAULT_ABBREVIATIONS: &[&str] = &[
    "mr.", "mrs.", "ms.", "dr.", "prof.", "sr.", "jr.", "st.", "vs.", "etc.", "e.g.", "i.e.",
    "a.m.", "p.m.", "no.", "vol.", "fig.", "inc.", "ltd.", "corp.", "capt.", "lt.", "sgt.",
    "gen.", "col.", "rev.", "hon.", "u.s.", "u.s.a.", "u.k.", "ph.d.", "m.d.", "دکتر", "مهندس",
    "آقای", "خانم", "جناب", "استاد",
];

impl AbbreviationList {
    /// Creates an empty abbreviation list.
    pub fn new() -> Self {
        Self { items: Vec::new() }
    }

    /// Creates a list pre-populated with common English & Persian abbreviations.
    pub fn builtin_default() -> Self {
        let mut list = Self::new();
        for &a in DEFAULT_ABBREVIATIONS {
            list.add(a);
        }
        list
    }

    /// Adds an abbreviation (stored lowercase).
    pub fn add(&mut self, abbr: impl AsRef<str>) {
        let t = abbr.as_ref().trim().to_lowercase();
        if !t.is_empty() && !self.items.contains(&t) {
            self.items.push(t);
        }
    }

    /// Returns `true` if `token` is a known abbreviation (case-insensitive).
    pub fn contains(&self, token: &str) -> bool {
        let t = token.trim().to_lowercase();
        self.items.iter().any(|a| a == &t)
    }

    /// Returns `true` if `prefix` (text immediately up to and including a `.`) ends
    /// with a known abbreviation or single-letter initial (e.g. `"J."`, `"Dr."`, `"U.S.A."`).
    pub fn ends_with_abbreviation(&self, prefix: &str) -> bool {
        let trimmed = prefix.trim_end();
        if trimmed.is_empty() {
            return false;
        }
        // Extract trailing token up to whitespace or opening punctuation.
        let token = trimmed
            .rsplit(|c: char| c.is_whitespace() || matches!(c, '(' | '[' | '"' | '«' | '-'))
            .next()
            .unwrap_or("");
        if token.is_empty() {
            return false;
        }
        if self.contains(token) {
            return true;
        }
        // Single uppercase/lowercase initial followed by `.` (e.g. "J." in "J. K. Rowling")
        let mut chars = token.chars();
        if let (Some(first), Some('.'), None) = (chars.next(), chars.next(), chars.next())
            && first.is_alphabetic()
        {
            return true;
        }
        false
    }
}

/// Words after which line-breaking should be avoided (`NoBreakAfterList`).
#[derive(Debug, Clone, Default)]
pub struct NoBreakAfterList {
    items: Vec<String>,
}

const DEFAULT_NO_BREAK_AFTER: &[&str] = &[
    "mr.", "mrs.", "ms.", "dr.", "st.", "prof.", "a", "an", "the", "of", "to", "in", "on", "at",
    "for", "with", "by", "from", "در", "به", "از", "با", "برای", "آقای", "خانم", "دکتر", "مهندس",
];

impl NoBreakAfterList {
    /// Creates an empty list.
    pub fn new() -> Self {
        Self { items: Vec::new() }
    }

    /// Creates a list pre-populated with English & Persian no-break words.
    pub fn builtin_default() -> Self {
        let mut list = Self::new();
        for &w in DEFAULT_NO_BREAK_AFTER {
            list.add(w);
        }
        list
    }

    /// Adds a word (case-insensitive).
    pub fn add(&mut self, word: impl AsRef<str>) {
        let t = word.as_ref().trim().to_lowercase();
        if !t.is_empty() && !self.items.contains(&t) {
            self.items.push(t);
        }
    }

    /// Removes a word.
    pub fn remove(&mut self, word: &str) -> bool {
        let t = word.trim().to_lowercase();
        let before = self.items.len();
        self.items.retain(|w| w != &t);
        self.items.len() < before
    }

    /// Returns `true` if a line break should NOT be placed immediately after `word`.
    pub fn should_not_break_after(&self, word: &str) -> bool {
        let t = word.trim().to_lowercase();
        self.items.iter().any(|w| w == &t)
    }

    /// Parses a newline-separated list (ignoring blank lines and `#` comments).
    pub fn from_lines(text: &str) -> Self {
        let mut list = Self::new();
        for line in text.lines() {
            let t = line.trim();
            if !t.is_empty() && !t.starts_with('#') {
                list.add(t);
            }
        }
        list
    }
}

/// Casing transformation mode (matching Subtitle Edit's `Change casing` tool).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CasingMode {
    /// Normal sentence casing: capitalizes sentence starts (respecting abbreviations),
    /// fixes English pronoun `I`, and applies proper-noun casing from [`NameList`].
    Normal,
    /// Only fixes proper nouns from [`NameList`] without changing other casing.
    FixOnlyNames,
    /// Converts all visible text (outside markup tags) to UPPERCASE.
    AllUppercase,
    /// Converts all visible text (outside markup tags) to lowercase.
    AllLowercase,
    /// Title Case (capitalizes principal words, outside markup tags).
    TitleCase,
}

impl CasingMode {
    /// Parses a casing mode name (case-insensitive).
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().replace('_', "-").as_str() {
            "normal" | "sentence" => Some(Self::Normal),
            "names" | "fix-only-names" | "only-names" => Some(Self::FixOnlyNames),
            "upper" | "uppercase" | "all-uppercase" => Some(Self::AllUppercase),
            "lower" | "lowercase" | "all-lowercase" => Some(Self::AllLowercase),
            "title" | "title-case" | "titlecase" => Some(Self::TitleCase),
            _ => None,
        }
    }
}

/// Applies [`CasingMode`] to a single cue text, keeping HTML (`<i>`, `<font ...>`) and
/// ASS (`{\an8}`, `{\pos(...)}`) tags completely intact.
pub fn change_casing_text(
    text: &str,
    mode: CasingMode,
    names: &NameList,
    abbrevs: &AbbreviationList,
) -> String {
    match mode {
        CasingMode::FixOnlyNames => names.apply_to_text(text),
        CasingMode::AllUppercase => map_non_tag_segments(text, |s| s.to_uppercase()),
        CasingMode::AllLowercase => map_non_tag_segments(text, |s| s.to_lowercase()),
        CasingMode::TitleCase => map_non_tag_segments(text, title_case_plain),
        CasingMode::Normal => {
            let sentenced = normal_sentence_case(text, abbrevs);
            let with_i = fix_english_pronoun_i(&sentenced);
            names.apply_to_text(&with_i)
        }
    }
}

/// Applies [`CasingMode`] across every cue in `sub` (preserving sentence continuity across
/// cues when in [`CasingMode::Normal`]), returning the number of cues modified.
pub fn change_casing(
    sub: &mut Subtitle,
    mode: CasingMode,
    names: &NameList,
    abbrevs: &AbbreviationList,
) -> usize {
    let mut changed = 0usize;
    let mut prev_ended_sentence = true;

    for cue in &mut sub.cues {
        let updated = match mode {
            CasingMode::Normal => {
                let s = normal_sentence_case_with_start(&cue.text, abbrevs, prev_ended_sentence);
                let with_i = fix_english_pronoun_i(&s);
                let final_text = names.apply_to_text(&with_i);
                prev_ended_sentence = ends_sentence(&final_text, abbrevs);
                final_text
            }
            _ => change_casing_text(&cue.text, mode, names, abbrevs),
        };
        if updated != cue.text {
            cue.text = updated;
            changed += 1;
        }
    }
    changed
}

fn normal_sentence_case(text: &str, abbrevs: &AbbreviationList) -> String {
    normal_sentence_case_with_start(text, abbrevs, true)
}

fn normal_sentence_case_with_start(
    text: &str,
    abbrevs: &AbbreviationList,
    mut cap_next: bool,
) -> String {
    let mut out = String::with_capacity(text.len());
    let mut plain_history = String::new();

    for (is_tag, seg) in split_markup_segments(text) {
        if is_tag {
            out.push_str(seg);
            continue;
        }
        let chars: Vec<char> = seg.chars().collect();
        for (idx, &ch) in chars.iter().enumerate() {
            if ch == '\n' {
                out.push('\n');
                plain_history.push('\n');
                // Dialogue dash on the next line starts a new speaker sentence.
                let rest: String = chars[idx + 1..].iter().collect();
                if rest.trim_start().starts_with('-') {
                    cap_next = true;
                }
                continue;
            }
            if ch.is_alphabetic() {
                if cap_next {
                    for uc in ch.to_uppercase() {
                        out.push(uc);
                        plain_history.push(uc);
                    }
                    cap_next = false;
                } else {
                    for lc in ch.to_lowercase() {
                        out.push(lc);
                        plain_history.push(lc);
                    }
                }
            } else {
                out.push(ch);
                plain_history.push(ch);
                if matches!(ch, '!' | '?' | '؟' | '！' | '？') {
                    cap_next = true;
                } else if ch == '.' {
                    // Do not trigger sentence break inside `...` mid-token or abbreviations (`Dr.`).
                    let next_is_dot = chars.get(idx + 1) == Some(&'.');
                    if !next_is_dot && !abbrevs.ends_with_abbreviation(&plain_history) {
                        cap_next = true;
                    }
                }
            }
        }
    }
    out
}

fn ends_sentence(text: &str, abbrevs: &AbbreviationList) -> bool {
    let plain: String = split_markup_segments(text)
        .into_iter()
        .filter(|(is_tag, _)| !*is_tag)
        .map(|(_, s)| s)
        .collect();
    let trimmed = plain.trim_end_matches(|c: char| {
        c.is_whitespace() || matches!(c, '"' | '\'' | '”' | '’' | ')' | ']' | '»')
    });
    let Some(last) = trimmed.chars().last() else {
        return true;
    };
    if matches!(last, '!' | '?' | '؟' | '！' | '？') {
        return true;
    }
    if last == '.' {
        if trimmed.ends_with("...") {
            return false;
        }
        return !abbrevs.ends_with_abbreviation(trimmed);
    }
    false
}

fn fix_english_pronoun_i(text: &str) -> String {
    map_non_tag_segments(text, |seg| {
        let mut s = replace_word_case_insensitive(seg, "i", "I");
        for &(pat, rep) in &[
            ("i'm", "I'm"),
            ("i'll", "I'll"),
            ("i've", "I've"),
            ("i'd", "I'd"),
        ] {
            s = replace_word_case_insensitive(&s, pat, rep);
        }
        s
    })
}

fn title_case_plain(seg: &str) -> String {
    const MINOR_WORDS: &[&str] = &[
        "a", "an", "and", "as", "at", "but", "by", "for", "if", "in", "nor", "of", "on", "or",
        "per", "so", "the", "to", "up", "yet",
    ];
    let mut out = String::with_capacity(seg.len());
    for (line_idx, line) in seg.split('\n').enumerate() {
        if line_idx > 0 {
            out.push('\n');
        }
        let words: Vec<&str> = line.split(' ').collect();
        let last_idx = words.len().saturating_sub(1);
        for (wi, w) in words.iter().enumerate() {
            if wi > 0 {
                out.push(' ');
            }
            if w.is_empty() {
                continue;
            }
            let lower = w.to_lowercase();
            let is_minor = wi > 0 && wi < last_idx && MINOR_WORDS.contains(&lower.as_str());
            if is_minor {
                out.push_str(&lower);
            } else {
                let mut done_first = false;
                for ch in lower.chars() {
                    if !done_first && ch.is_alphabetic() {
                        for uc in ch.to_uppercase() {
                            out.push(uc);
                        }
                        done_first = true;
                    } else {
                        out.push(ch);
                    }
                }
            }
        }
    }
    out
}

/// Dialogue dash formatting style (exact parity with Subtitle Edit's `DialogType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogueStyle {
    /// `- First speaker\n- Second speaker`
    DashBothLinesWithSpace,
    /// `-First speaker\n-Second speaker`
    DashBothLinesWithoutSpace,
    /// `First speaker\n- Second speaker`
    DashSecondLineWithSpace,
    /// `First speaker\n-Second speaker`
    DashSecondLineWithoutSpace,
}

impl DialogueStyle {
    /// Parses a dialogue style identifier (case-insensitive).
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().replace('_', "-").as_str() {
            "both-space" | "dash-both-lines-with-space" | "both-with-space" => {
                Some(Self::DashBothLinesWithSpace)
            }
            "both-no-space" | "dash-both-lines-without-space" | "both-without-space" => {
                Some(Self::DashBothLinesWithoutSpace)
            }
            "second-space" | "dash-second-line-with-space" | "second-with-space" => {
                Some(Self::DashSecondLineWithSpace)
            }
            "second-no-space" | "dash-second-line-without-space" | "second-without-space" => {
                Some(Self::DashSecondLineWithoutSpace)
            }
            _ => None,
        }
    }

    const fn wants_space(self) -> bool {
        matches!(
            self,
            Self::DashBothLinesWithSpace | Self::DashSecondLineWithSpace
        )
    }

    const fn dash_first_line(self) -> bool {
        matches!(
            self,
            Self::DashBothLinesWithSpace | Self::DashBothLinesWithoutSpace
        )
    }
}

/// Normalizes spaces after dialogue dashes (`-` / `–`) on every line that starts with a
/// dialogue dash, preserving leading markup tags (`{\an8}`, `<i>`, etc.).
pub fn fix_dialogue_spaces(text: &str, style: DialogueStyle) -> String {
    let wants_space = style.wants_space();
    text.split('\n')
        .map(|line| normalize_line_dash_space(line, wants_space))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Normalizes both presence of leading dashes (1st vs 2nd line) and dash spacing on
/// two-line dialogues according to [`DialogueStyle`], preserving leading tags (`{\an8}`, `<i>`).
pub fn fix_dialogue_dashes(text: &str, style: DialogueStyle) -> String {
    let lines: Vec<&str> = text.split('\n').collect();
    if lines.len() != 2 {
        return fix_dialogue_spaces(text, style);
    }
    let has_dash_0 = line_has_leading_dash(lines[0]);
    let has_dash_1 = line_has_leading_dash(lines[1]);
    if !has_dash_0 && !has_dash_1 {
        return text.to_string();
    }

    let line0 = if style.dash_first_line() {
        if has_dash_0 {
            normalize_line_dash_space(lines[0], style.wants_space())
        } else {
            insert_leading_dash(lines[0], style.wants_space())
        }
    } else if has_dash_0 && has_dash_1 {
        strip_leading_dash(lines[0])
    } else {
        normalize_line_dash_space(lines[0], style.wants_space())
    };

    let line1 = if has_dash_1 {
        normalize_line_dash_space(lines[1], style.wants_space())
    } else {
        lines[1].to_string()
    };

    format!("{line0}\n{line1}")
}

/// Applies [`DialogueStyle`] normalization across every cue in `sub`, returning the number
/// of cues changed.
pub fn apply_dialogue_style(sub: &mut Subtitle, style: DialogueStyle) -> usize {
    let mut changed = 0usize;
    for cue in &mut sub.cues {
        let updated = fix_dialogue_dashes(&cue.text, style);
        if updated != cue.text {
            cue.text = updated;
            changed += 1;
        }
    }
    changed
}

/// Splits leading markup tags (`{\an8}`, `<i>`, `<font ...>`) + whitespace from the visible body.
fn split_leading_tags(line: &str) -> (&str, &str) {
    let bytes = line.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b' ' || bytes[i] == b'\t' {
            i += 1;
        } else if bytes[i] == b'<' {
            if let Some(rel) = line[i..].find('>') {
                i += rel + 1;
            } else {
                break;
            }
        } else if bytes[i] == b'{' {
            if let Some(rel) = line[i..].find('}') {
                i += rel + 1;
            } else {
                break;
            }
        } else {
            break;
        }
    }
    (&line[..i], &line[i..])
}

fn line_has_leading_dash(line: &str) -> bool {
    let (_, body) = split_leading_tags(line);
    body.starts_with('-') && !body.starts_with("--")
}

fn normalize_line_dash_space(line: &str, wants_space: bool) -> String {
    let (prefix, body) = split_leading_tags(line);
    if !body.starts_with('-') || body.starts_with("--") {
        return line.to_string();
    }
    let after_dash = body[1..].trim_start_matches(' ');
    if after_dash.is_empty() {
        return line.to_string();
    }
    if wants_space {
        format!("{prefix}- {after_dash}")
    } else {
        format!("{prefix}-{after_dash}")
    }
}

fn insert_leading_dash(line: &str, wants_space: bool) -> String {
    let (prefix, body) = split_leading_tags(line);
    if wants_space {
        format!("{prefix}- {body}")
    } else {
        format!("{prefix}-{body}")
    }
}

fn strip_leading_dash(line: &str) -> String {
    let (prefix, body) = split_leading_tags(line);
    if body.starts_with('-') && !body.starts_with("--") {
        let after = body[1..].trim_start_matches(' ');
        format!("{prefix}{after}")
    } else {
        line.to_string()
    }
}

/// Splits text into alternating `(is_markup_tag, slice)` spans for `<...>` and `{...}`.
pub(crate) fn split_markup_segments(text: &str) -> Vec<(bool, &str)> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0usize;
    let mut plain_start = 0usize;

    while i < bytes.len() {
        let close = match bytes[i] {
            b'<' => Some(b'>'),
            b'{' => Some(b'}'),
            _ => None,
        };
        if let Some(close_byte) = close
            && let Some(rel) = bytes[i + 1..].iter().position(|&b| b == close_byte)
        {
            if i > plain_start {
                out.push((false, &text[plain_start..i]));
            }
            let end = i + 1 + rel + 1;
            out.push((true, &text[i..end]));
            i = end;
            plain_start = end;
            continue;
        }
        i += 1;
    }
    if plain_start < text.len() {
        out.push((false, &text[plain_start..]));
    }
    out
}

fn map_non_tag_segments<F: Fn(&str) -> String>(text: &str, f: F) -> String {
    let mut out = String::with_capacity(text.len());
    for (is_tag, seg) in split_markup_segments(text) {
        if is_tag {
            out.push_str(seg);
        } else {
            out.push_str(&f(seg));
        }
    }
    out
}

fn strip_xml_section(xml: &str, tag: &str) -> String {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let mut out = String::with_capacity(xml.len());
    let mut rest = xml;
    while let Some(s) = rest.find(&open) {
        out.push_str(&rest[..s]);
        if let Some(e) = rest[s + open.len()..].find(&close) {
            rest = &rest[s + open.len() + e + close.len()..];
        } else {
            return out;
        }
    }
    out.push_str(rest);
    out
}

fn decode_basic_xml_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}
