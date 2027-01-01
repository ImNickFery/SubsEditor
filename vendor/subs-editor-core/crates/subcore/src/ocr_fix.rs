//! **OCR Fix Engine & Word Dictionary** (`#![forbid(unsafe_code)]`, zero external dependencies).
//!
//! Inspired by Subtitle Edit's `OcrFixEngine` & `OcrFixReplaceList` (`libse`):
//! - **Full 7-section Subtitle Edit XML compatibility** (`<OCRFixReplaceList>`):
//!   `<WholeWords>`, `<PartialWordsAlways>`, `<PartialWords>` (dictionary-validated!),
//!   `<BeginLines>`, `<EndLines>`, `<WholeLines>`, and `<RegularExpressions>` (powered by
//!   our linear-time, ReDoS-proof [`crate::regex::Regex`] engine).
//! - **Tag-safe processing:** HTML (`<i>`, `<font ...>`) and ASS (`{\an8...}`) markup blocks
//!   and `\N`/`\n`/`\h` escapes are preserved verbatim.
//! - **Contextual `I`/`l`/`1`/`0`/`O` disambiguation:** fixes `l'm`→`I'm`, `ln`→`In`,
//!   `heIIo`→`hello`, `TlME`→`TIME` vs `WElCOME`→`WELCOME` (dictionary-guided!), and
//!   `w0rld`→`world`, while protecting Roman numerals (`III`, `IV`), proper names (`iPhone`),
//!   and alphanumeric codes (`H264`, `CO2`, `1080p`, `007`).
//! - **Built-in English & Persian lexicons** + **OCR-weighted Damerau-Levenshtein** spell
//!   suggestions and unknown-word scanner for interactive UI review.

use crate::dictionaries::NameList;
use crate::model::Subtitle;
use crate::persian::{PersianOrthographyOptions, normalize_persian_text};
use crate::regex::{Regex, RegexOptions};
use crate::rtl::{DetectedScript, detect_script};
use crate::selection::CueSelection;
use std::collections::BTreeSet;

// =========================================================================
// 1. Word Dictionary & OCR-Weighted Damerau-Levenshtein Suggestions
// =========================================================================

/// Compact, zero-dependency word dictionary supporting fast lookup and OCR-weighted
/// Damerau-Levenshtein spell suggestions.
#[derive(Debug, Clone, Default)]
pub struct WordDictionary {
    words_lower: BTreeSet<String>,
}

impl WordDictionary {
    /// Creates an empty dictionary.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a dictionary preloaded with high-frequency English subtitle words.
    pub fn builtin_english() -> Self {
        let mut dict = Self::new();
        for w in ENGLISH_CORE_WORDS.split_whitespace() {
            dict.add(w);
        }
        for name in NameList::builtin_default().entries() {
            for part in name.split_whitespace() {
                dict.add(part);
            }
        }
        dict
    }

    /// Creates a dictionary preloaded with high-frequency Persian subtitle words.
    pub fn builtin_persian() -> Self {
        let mut dict = Self::new();
        for w in PERSIAN_CORE_WORDS.split_whitespace() {
            dict.add(w);
        }
        dict
    }

    /// Loads a newline-separated or whitespace-separated word list (ignoring `#` comments).
    pub fn from_lines(text: &str) -> Self {
        let mut dict = Self::new();
        for line in text.lines() {
            let t = line.trim();
            if t.is_empty() || t.starts_with('#') {
                continue;
            }
            for tok in t.split_whitespace() {
                dict.add(tok);
            }
        }
        dict
    }

    /// Inserts a word (stored case-insensitively).
    pub fn add(&mut self, word: impl AsRef<str>) {
        let w = word.as_ref().trim();
        if !w.is_empty() {
            self.words_lower.insert(w.to_lowercase());
        }
    }

    /// Merges another dictionary into `self`.
    pub fn extend_from(&mut self, other: &Self) {
        for w in &other.words_lower {
            self.words_lower.insert(w.clone());
        }
    }

    /// Number of distinct words stored.
    pub fn len(&self) -> usize {
        self.words_lower.len()
    }

    /// Returns `true` if empty.
    pub fn is_empty(&self) -> bool {
        self.words_lower.is_empty()
    }

    /// Returns `true` if `word` (or its common English inflection / contraction base) is known.
    pub fn contains(&self, word: &str) -> bool {
        let w = word.trim();
        if w.is_empty() {
            return true;
        }
        let lower = w.to_lowercase();
        if self.words_lower.contains(&lower) {
            return true;
        }
        // Contraction base (`don't`, `john's`, `we're`, `i've`, `he'll`, `she'd`)
        if let Some((base, suffix)) = lower.split_once('\'')
            && matches!(suffix, "s" | "t" | "m" | "re" | "ve" | "ll" | "d")
            && !base.is_empty()
            && self.words_lower.contains(base)
        {
            return true;
        }
        // Basic English inflections (-s, -es, -ed, -ing, -er, -est, -ly)
        if lower.is_ascii() && lower.len() >= 4 {
            if let Some(stem) = lower.strip_suffix('s')
                && self.words_lower.contains(stem)
            {
                return true;
            }
            if let Some(stem) = lower.strip_suffix("es")
                && self.words_lower.contains(stem)
            {
                return true;
            }
            if let Some(stem) = lower.strip_suffix("ies")
                && self.words_lower.contains(&format!("{stem}y"))
            {
                return true;
            }
            if let Some(stem) = lower.strip_suffix("ed")
                && (self.words_lower.contains(stem)
                    || self.words_lower.contains(&format!("{stem}e")))
            {
                return true;
            }
            if let Some(stem) = lower.strip_suffix("ing")
                && (self.words_lower.contains(stem)
                    || self.words_lower.contains(&format!("{stem}e")))
            {
                return true;
            }
            if let Some(stem) = lower.strip_suffix("ly")
                && self.words_lower.contains(stem)
            {
                return true;
            }
            if let Some(stem) = lower.strip_suffix("er")
                && (self.words_lower.contains(stem)
                    || self.words_lower.contains(&format!("{stem}e")))
            {
                return true;
            }
            if let Some(stem) = lower.strip_suffix("est")
                && (self.words_lower.contains(stem)
                    || self.words_lower.contains(&format!("{stem}e")))
            {
                return true;
            }
        }
        false
    }

    /// Returns up to `max_results` ranked spelling suggestions for `word` using
    /// OCR-weighted Damerau-Levenshtein distance (including multi-char OCR confusions
    /// `rn↔m`, `vv↔w`, `cl↔d`, `li↔h`, `ii↔u`).
    pub fn suggest(&self, word: &str, max_results: usize) -> Vec<String> {
        if max_results == 0 || word.trim().is_empty() {
            return Vec::new();
        }
        let lower = word.trim().to_lowercase();
        let wlen = lower.chars().count();
        let mut scored: Vec<(u32, String)> = Vec::new();

        // 1. Direct multi-char OCR-confusion probes (rank 1 = highest priority!)
        for &(from, to) in OCR_MULTI_CHAR_PROBES {
            if lower.contains(from) {
                let cand = lower.replace(from, to);
                if self.contains(&cand) && !scored.iter().any(|(_, s)| s == &cand) {
                    scored.push((5, cand));
                }
            }
        }

        // 2. OCR-weighted Damerau-Levenshtein scan over dictionary entries within length band
        let max_cost = if wlen <= 4 { 15 } else { 22 }; // units of 10 = 1.0 edit
        for entry in &self.words_lower {
            let elen = entry.chars().count();
            if elen.abs_diff(wlen) > 2 {
                continue;
            }
            let cost = ocr_damerau_distance(&lower, entry);
            if cost > 0 && cost <= max_cost && !scored.iter().any(|(_, s)| s == entry) {
                scored.push((cost, entry.clone()));
            }
        }

        scored.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        scored.truncate(max_results);

        let all_upper = word.chars().any(|c| c.is_alphabetic())
            && word.chars().filter(|c| c.is_alphabetic()).all(|c| c.is_uppercase());
        let first_upper = word.chars().next().is_some_and(|c| c.is_uppercase());

        scored
            .into_iter()
            .map(|(_, s)| apply_case_template(&s, all_upper, first_upper))
            .collect()
    }
}

const OCR_MULTI_CHAR_PROBES: &[(&str, &str)] = &[
    ("rn", "m"),
    ("vv", "w"),
    ("cl", "d"),
    ("li", "h"),
    ("ii", "u"),
    ("tb", "th"),
    ("wb", "wh"),
    ("cb", "ch"),
    ("0", "o"),
    ("1", "i"),
    ("1", "l"),
    ("5", "s"),
];

fn apply_case_template(candidate: &str, all_upper: bool, first_upper: bool) -> String {
    if all_upper {
        candidate.to_uppercase()
    } else if first_upper {
        let mut chars = candidate.chars();
        match chars.next() {
            Some(first) => {
                let mut out = first.to_uppercase().to_string();
                out.push_str(chars.as_str());
                out
            }
            None => String::new(),
        }
    } else {
        candidate.to_string()
    }
}

/// OCR-weighted Damerau-Levenshtein distance in tenths (10 = standard edit, 4 = classic OCR confusion).
fn ocr_damerau_distance(a: &str, b: &str) -> u32 {
    let ac: Vec<char> = a.chars().collect();
    let bc: Vec<char> = b.chars().collect();
    let m = ac.len();
    let n = bc.len();
    if m == 0 {
        return (n as u32) * 10;
    }
    if n == 0 {
        return (m as u32) * 10;
    }

    let cols = n + 1;
    let mut dp = vec![0u32; (m + 1) * cols];
    for i in 0..=m {
        dp[i * cols] = (i as u32) * 10;
    }
    for (j, cell) in dp.iter_mut().enumerate().take(n + 1) {
        *cell = (j as u32) * 10;
    }

    for i in 1..=m {
        for j in 1..=n {
            let sub_cost = if ac[i - 1] == bc[j - 1] {
                0
            } else if is_ocr_confusable_pair(ac[i - 1], bc[j - 1]) {
                4
            } else {
                10
            };
            let del = dp[(i - 1) * cols + j] + 10;
            let ins = dp[i * cols + (j - 1)] + 10;
            let sub = dp[(i - 1) * cols + (j - 1)] + sub_cost;
            let mut best = del.min(ins).min(sub);
            if i > 1 && j > 1 && ac[i - 1] == bc[j - 2] && ac[i - 2] == bc[j - 1] {
                best = best.min(dp[(i - 2) * cols + (j - 2)] + 7);
            }
            dp[i * cols + j] = best;
        }
    }
    dp[m * cols + n]
}

fn is_ocr_confusable_pair(a: char, b: char) -> bool {
    let pair = if a < b { (a, b) } else { (b, a) };
    matches!(
        pair,
        ('1', 'i')
            | ('1', 'l')
            | ('i', 'l')
            | ('0', 'o')
            | ('5', 's')
            | ('8', 'b')
            | ('b', 'h')
            | ('c', 'e')
            | ('c', 'o')
            | ('e', 'o')
            | ('f', 't')
            | ('h', 'n')
            | ('i', 'j')
            | ('i', 't')
            | ('m', 'n')
            | ('n', 'r')
            | ('n', 'u')
            | ('u', 'v')
            | ('v', 'w')
            | ('ب', 'پ')
            | ('ت', 'ث')
            | ('ت', 'ن')
            | ('ج', 'چ')
            | ('ح', 'خ')
            | ('د', 'ذ')
            | ('ر', 'ز')
            | ('ز', 'ژ')
            | ('س', 'ش')
            | ('ص', 'ض')
            | ('ع', 'غ')
            | ('ف', 'ق')
            | ('ک', 'گ')
    )
}

// =========================================================================
// 2. Subtitle Edit `OcrFixReplaceList` (Full 7-Section XML Support)
// =========================================================================

/// A regex rule inside `<RegularExpressions>` of an `OcrFixReplaceList`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OcrRegexRule {
    /// Regex pattern (run with linear-time [`crate::regex::Regex`]).
    pub find: String,
    /// Replacement string (supports `$1`, `\u`, etc.).
    pub replace_with: String,
}

/// Complete Subtitle Edit `OcrFixReplaceList` rule collection (all 7 XML sections).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OcrFixReplaceList {
    /// Exact whole-word replacements (`<WholeWords><Word from="..." to="..." /></WholeWords>`).
    pub whole_words: Vec<(String, String)>,
    /// Unconditional partial-word/ligature replacements (`<PartialWordsAlways>`).
    pub partial_words_always: Vec<(String, String)>,
    /// Dictionary-validated partial-word replacements (`<PartialWords>` — only applied when
    /// original word is unknown and candidate word is in dictionary!).
    pub partial_words: Vec<(String, String)>,
    /// Line-start replacements (`<BeginLines><Beginning from="..." to="..." /></BeginLines>`).
    pub begin_lines: Vec<(String, String)>,
    /// Line-end replacements (`<EndLines><Ending from="..." to="..." /></EndLines>`).
    pub end_lines: Vec<(String, String)>,
    /// Exact whole-line replacements (`<WholeLines><Line from="..." to="..." /></WholeLines>`).
    pub whole_lines: Vec<(String, String)>,
    /// Regex replacements (`<RegularExpressions><RegEx find="..." replaceWith="..." /></RegularExpressions>`).
    pub regular_expressions: Vec<OcrRegexRule>,
}

impl OcrFixReplaceList {
    /// Creates an empty replacement list.
    pub fn new() -> Self {
        Self::default()
    }

    /// Curated built-in English OCR fix list (ligatures, common VobSub/PGS confusions,
    /// dictionary-validated `rn→m` / `vv→w` / `cl→d` / `li→h`).
    pub fn builtin_english() -> Self {
        Self {
            whole_words: vec![
                ("teh".into(), "the".into()),
                ("tlie".into(), "the".into()),
                ("tbe".into(), "the".into()),
                ("tbat".into(), "that".into()),
                ("tbis".into(), "this".into()),
                ("tben".into(), "then".into()),
                ("tbey".into(), "they".into()),
                ("tbere".into(), "there".into()),
                ("tbeir".into(), "their".into()),
                ("tbese".into(), "these".into()),
                ("tbose".into(), "those".into()),
                ("tbink".into(), "think".into()),
                ("tbing".into(), "thing".into()),
                ("tbrough".into(), "through".into()),
                ("witb".into(), "with".into()),
                ("wbat".into(), "what".into()),
                ("wben".into(), "when".into()),
                ("wbere".into(), "where".into()),
                ("wbich".into(), "which".into()),
                ("wbo".into(), "who".into()),
                ("abont".into(), "about".into()),
                ("wouid".into(), "would".into()),
                ("couid".into(), "could".into()),
                ("shouid".into(), "should".into()),
                ("peopie".into(), "people".into()),
                ("iike".into(), "like".into()),
                ("iook".into(), "look".into()),
                ("iove".into(), "love".into()),
                ("iife".into(), "life".into()),
                ("iittle".into(), "little".into()),
                ("iight".into(), "light".into()),
                ("iater".into(), "later".into()),
                ("ieave".into(), "leave".into()),
                ("iearn".into(), "learn".into()),
                ("iisten".into(), "listen".into()),
                ("l'm".into(), "I'm".into()),
                ("l'll".into(), "I'll".into()),
                ("l've".into(), "I've".into()),
                ("l'd".into(), "I'd".into()),
                ("lt's".into(), "It's".into()),
                ("lsn't".into(), "Isn't".into()),
                ("ln".into(), "In".into()),
                ("lf".into(), "If".into()),
                ("ls".into(), "Is".into()),
                ("lt".into(), "It".into()),
            ],
            partial_words_always: vec![
                ("\u{FB00}".into(), "ff".into()),
                ("\u{FB01}".into(), "fi".into()),
                ("\u{FB02}".into(), "fl".into()),
                ("\u{FB03}".into(), "ffi".into()),
                ("\u{FB04}".into(), "ffl".into()),
                ("|".into(), "I".into()),
            ],
            partial_words: vec![
                ("rn".into(), "m".into()),
                ("vv".into(), "w".into()),
                ("cl".into(), "d".into()),
                ("li".into(), "h".into()),
                ("ii".into(), "u".into()),
                ("tb".into(), "th".into()),
                ("wb".into(), "wh".into()),
                ("cb".into(), "ch".into()),
                ("0".into(), "o".into()),
                ("1".into(), "i".into()),
                ("1".into(), "l".into()),
                ("5".into(), "s".into()),
            ],
            begin_lines: vec![
                ("l ".into(), "I ".into()),
                ("l'".into(), "I'".into()),
                ("- l ".into(), "- I ".into()),
                ("- l'".into(), "- I'".into()),
            ],
            end_lines: vec![(" l".into(), " I".into())],
            whole_lines: vec![("l".into(), "I".into()), ("ll".into(), "II".into())],
            regular_expressions: Vec::new(),
        }
    }

    /// Curated built-in Persian OCR fix list (ligatures & common Tesseract/DVB Persian errors).
    pub fn builtin_persian() -> Self {
        Self {
            whole_words: vec![
                ("خيلي".into(), "خیلی".into()),
                ("ميشه".into(), "می‌شه".into()),
                ("نميشه".into(), "نمی‌شه".into()),
                ("ميتونم".into(), "می‌تونم".into()),
                ("نميتونم".into(), "نمی‌تونم".into()),
                ("نميدونم".into(), "نمی‌دونم".into()),
                ("ميخوام".into(), "می‌خوام".into()),
                ("نميخوام".into(), "نمی‌خوام".into()),
            ],
            partial_words_always: vec![
                ("\u{FEFB}".into(), "لا".into()),
                ("\u{FEFC}".into(), "لا".into()),
                ("ي".into(), "ی".into()),
                ("ى".into(), "ی".into()),
                ("ك".into(), "ک".into()),
                ("ھ".into(), "ه".into()),
            ],
            partial_words: Vec::new(),
            begin_lines: Vec::new(),
            end_lines: Vec::new(),
            whole_lines: Vec::new(),
            regular_expressions: Vec::new(),
        }
    }

    /// Appends all rules from `other` into `self`.
    pub fn merge(&mut self, other: Self) {
        self.whole_words.extend(other.whole_words);
        self.partial_words_always.extend(other.partial_words_always);
        self.partial_words.extend(other.partial_words);
        self.begin_lines.extend(other.begin_lines);
        self.end_lines.extend(other.end_lines);
        self.whole_lines.extend(other.whole_lines);
        self.regular_expressions.extend(other.regular_expressions);
    }

    /// Parses Subtitle Edit's `<OCRFixReplaceList>` XML format (all 7 sections).
    pub fn from_subtitle_edit_xml(xml: &str) -> Self {
        let mut list = Self::new();
        if let Some(sec) = extract_xml_section(xml, "WholeWords") {
            list.whole_words = parse_from_to_elements(sec, "Word");
        }
        if let Some(sec) = extract_xml_section(xml, "PartialWordsAlways") {
            list.partial_words_always = parse_from_to_elements(sec, "WordPart");
        }
        if let Some(sec) = extract_xml_section(xml, "PartialWords") {
            list.partial_words = parse_from_to_elements(sec, "WordPart");
        }
        if let Some(sec) = extract_xml_section(xml, "BeginLines") {
            list.begin_lines = parse_from_to_elements(sec, "Beginning");
        }
        if let Some(sec) = extract_xml_section(xml, "EndLines") {
            list.end_lines = parse_from_to_elements(sec, "Ending");
        }
        if let Some(sec) = extract_xml_section(xml, "WholeLines") {
            list.whole_lines = parse_from_to_elements(sec, "Line");
        }
        if let Some(sec) = extract_xml_section(xml, "RegularExpressions") {
            list.regular_expressions = parse_regex_elements(sec);
        }
        list
    }

    /// Serializes this rule list to Subtitle Edit's `<OCRFixReplaceList>` XML format.
    pub fn to_subtitle_edit_xml(&self) -> String {
        let mut out = String::from("<OCRFixReplaceList>\n");
        write_xml_section(&mut out, "WholeWords", "Word", &self.whole_words);
        write_xml_section(
            &mut out,
            "PartialWordsAlways",
            "WordPart",
            &self.partial_words_always,
        );
        write_xml_section(&mut out, "PartialWords", "WordPart", &self.partial_words);
        write_xml_section(&mut out, "BeginLines", "Beginning", &self.begin_lines);
        write_xml_section(&mut out, "EndLines", "Ending", &self.end_lines);
        write_xml_section(&mut out, "WholeLines", "Line", &self.whole_lines);
        if !self.regular_expressions.is_empty() {
            out.push_str("  <RegularExpressions>\n");
            for r in &self.regular_expressions {
                out.push_str(&format!(
                    "    <RegEx find=\"{}\" replaceWith=\"{}\" />\n",
                    escape_xml_attr(&r.find),
                    escape_xml_attr(&r.replace_with)
                ));
            }
            out.push_str("  </RegularExpressions>\n");
        }
        out.push_str("</OCRFixReplaceList>\n");
        out
    }
}

// =========================================================================
// 3. `OcrFixEngine` Configuration, Reports & Execution
// =========================================================================

/// Options controlling [`OcrFixEngine`] stages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OcrFixOptions {
    /// Apply contextual Latin `I` / `l` / `1` / `0` / `O` disambiguation.
    pub fix_i_l_and_digits: bool,
    /// Apply dictionary-validated `<PartialWords>` fixes (`rn→m`, `vv→w`, etc.).
    pub use_dictionary_partial_fixes: bool,
    /// Apply `<RegularExpressions>` rules from the replacement list.
    pub apply_regex_rules: bool,
    /// Apply Persian ZWNJ & orthography engine automatically on Persian text.
    pub apply_persian_orthography: bool,
    /// Persian orthography options used when `apply_persian_orthography` is `true`.
    pub persian_options: PersianOrthographyOptions,
}

impl Default for OcrFixOptions {
    fn default() -> Self {
        Self {
            fix_i_l_and_digits: true,
            use_dictionary_partial_fixes: true,
            apply_regex_rules: true,
            apply_persian_orthography: true,
            persian_options: PersianOrthographyOptions::standard(),
        }
    }
}

/// One cue modified by [`OcrFixEngine::fix_subtitle`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OcrFixChange {
    /// 0-based cue index.
    pub cue_index: usize,
    /// 1-based cue display number.
    pub cue_number: usize,
    /// Original cue text.
    pub before: String,
    /// Repaired cue text.
    pub after: String,
}

/// Report returned by [`OcrFixEngine::fix_subtitle`].
#[derive(Debug, Clone, Default)]
pub struct OcrFixReport {
    /// Whether this run was a dry run.
    pub dry_run: bool,
    /// Per-cue changes detected/applied.
    pub changes: Vec<OcrFixChange>,
}

/// One unknown/suspect word discovered by [`OcrFixEngine::find_unknown_words`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownWordHit {
    /// 0-based cue index.
    pub cue_index: usize,
    /// 1-based cue display number.
    pub cue_number: usize,
    /// Unknown token text.
    pub word: String,
    /// Ranked spelling suggestions from the dictionary.
    pub suggestions: Vec<String>,
}

/// Full Subtitle Edit-style **OCR Fix Engine** combining replacement lists, dictionary-guided
/// disambiguation, linear-time regex rules, and Persian orthography.
#[derive(Debug, Clone)]
pub struct OcrFixEngine {
    /// Active replacement list (built-in and/or loaded from Subtitle Edit XML).
    pub replace_list: OcrFixReplaceList,
    /// Active word dictionary for partial-word validation & suggestions.
    pub dictionary: WordDictionary,
    /// Protected proper names / acronyms.
    pub names: NameList,
    /// Engine stage options.
    pub options: OcrFixOptions,
}

impl OcrFixEngine {
    /// Creates an English OCR fix engine preloaded with built-in rules and dictionary.
    pub fn english() -> Self {
        Self {
            replace_list: OcrFixReplaceList::builtin_english(),
            dictionary: WordDictionary::builtin_english(),
            names: NameList::builtin_default(),
            options: OcrFixOptions::default(),
        }
    }

    /// Creates a Persian OCR fix engine preloaded with Persian rules, dictionary, and orthography.
    pub fn persian() -> Self {
        Self {
            replace_list: OcrFixReplaceList::builtin_persian(),
            dictionary: WordDictionary::builtin_persian(),
            names: NameList::builtin_default(),
            options: OcrFixOptions::default(),
        }
    }

    /// Creates an engine tailored to `"en"`, `"fa"`, or `"auto"` (inspecting `sample_text`).
    pub fn for_language(lang: &str, sample_text: &str) -> Self {
        match lang.trim().to_ascii_lowercase().as_str() {
            "fa" | "fas" | "per" | "persian" | "farsi" => Self::persian(),
            "en" | "eng" | "english" => Self::english(),
            _ => {
                if detect_script(sample_text) == DetectedScript::Persian {
                    Self::persian()
                } else {
                    Self::english()
                }
            }
        }
    }

    /// Fixes a single subtitle string (multi-line safe, tag-safe).
    pub fn fix_text(&self, text: &str) -> String {
        if text.is_empty() {
            return String::new();
        }
        let joined = text
            .split('\n')
            .map(|line| self.fix_line(line))
            .collect::<Vec<_>>()
            .join("\n");

        if self.options.apply_persian_orthography
            && detect_script(&joined) == DetectedScript::Persian
        {
            normalize_persian_text(&joined, &self.options.persian_options)
        } else {
            joined
        }
    }

    /// Fixes all cues matching `sel` in `sub` (supports non-mutating `dry_run`).
    pub fn fix_subtitle(
        &self,
        sub: &mut Subtitle,
        sel: &CueSelection,
        dry_run: bool,
    ) -> OcrFixReport {
        let mut report = OcrFixReport {
            dry_run,
            changes: Vec::new(),
        };
        for idx in sel.resolve(sub) {
            let before = sub.cues[idx].text.clone();
            let after = self.fix_text(&before);
            if after != before {
                report.changes.push(OcrFixChange {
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

    /// Scans cues matching `sel` for words not found in `self.dictionary` or `self.names`,
    /// returning up to `max_suggestions` ranked spelling suggestions per hit.
    pub fn find_unknown_words(
        &self,
        sub: &Subtitle,
        sel: &CueSelection,
        max_suggestions: usize,
    ) -> Vec<UnknownWordHit> {
        let mut hits = Vec::new();
        for idx in sel.resolve(sub) {
            let cue = &sub.cues[idx];
            for seg in split_tag_segments(&cue.text) {
                if seg.is_tag {
                    continue;
                }
                for word in iter_words(seg.text) {
                    if self.is_known_or_ignored(word) {
                        continue;
                    }
                    let suggestions = self.dictionary.suggest(word, max_suggestions);
                    hits.push(UnknownWordHit {
                        cue_index: idx,
                        cue_number: cue.number,
                        word: word.to_string(),
                        suggestions,
                    });
                }
            }
        }
        hits
    }

    fn is_known_or_ignored(&self, word: &str) -> bool {
        let chars: Vec<char> = word.chars().collect();
        if chars.len() <= 1 {
            return true;
        }
        // Pure numbers or Roman numerals
        if chars.iter().all(|c| c.is_numeric()) || is_roman_numeral(word) {
            return true;
        }
        // Alphanumeric codes like H264, 1080p, CO2, 007
        let has_digit = chars.iter().any(|c| c.is_ascii_digit());
        let has_alpha = chars.iter().any(|c| c.is_ascii_alphabetic());
        if has_digit && has_alpha && is_likely_alphanumeric_code(word) {
            return true;
        }
        self.dictionary.contains(word) || self.names.contains(word)
    }

    fn fix_line(&self, line: &str) -> String {
        // Split outer wrapper tags so `<WholeLines>`, `<BeginLines>`, and `<EndLines>`
        // never clobber `<i>...</i>` or `{\an8}`.
        let (lead, core, trail) = split_outer_line_tags(line);
        let mut cur = core.to_string();

        // Stage 1: WholeLines
        for (from, to) in &self.replace_list.whole_lines {
            if cur == *from {
                cur = to.clone();
                return format!("{lead}{cur}{trail}");
            }
        }

        // Stage 2: BeginLines & EndLines
        for (from, to) in &self.replace_list.begin_lines {
            if let Some(rest) = cur.strip_prefix(from.as_str()) {
                cur = format!("{to}{rest}");
            }
        }
        for (from, to) in &self.replace_list.end_lines {
            if let Some(prefix) = cur.strip_suffix(from.as_str()) {
                cur = format!("{prefix}{to}");
            }
        }

        // Stages 3..7 operate strictly on non-tag segments so inner HTML/ASS stays intact.
        let segs = split_tag_segments(&cur);
        let mut rebuilt = String::with_capacity(cur.len());
        for seg in segs {
            if seg.is_tag {
                rebuilt.push_str(seg.text);
                continue;
            }
            let mut plain = seg.text.to_string();

            // Stage 3: PartialWordsAlways
            for (from, to) in &self.replace_list.partial_words_always {
                if !from.is_empty() && plain.contains(from.as_str()) {
                    plain = plain.replace(from.as_str(), to.as_str());
                }
            }

            // Stage 4, 5, 6: Word-level WholeWords + Contextual I/l/1/0 + Dictionary PartialWords
            plain = self.fix_words_in_plain(&plain);

            // Stage 7: RegularExpressions (linear-time ReDoS-proof PikeVM)
            if self.options.apply_regex_rules {
                for rule in &self.replace_list.regular_expressions {
                    if let Ok(rx) = Regex::with_options(&rule.find, RegexOptions::default()) {
                        plain = rx.replace_all(&plain, &rule.replace_with);
                    }
                }
            }

            rebuilt.push_str(&plain);
        }

        format!("{lead}{rebuilt}{trail}")
    }

    fn fix_words_in_plain(&self, plain: &str) -> String {
        let mut out = String::with_capacity(plain.len());
        let mut start: Option<usize> = None;

        let flush_word = |out: &mut String, tok: &str| {
            let trimmed_start = tok.trim_start_matches('\'');
            let lead_q = tok.len() - trimmed_start.len();
            let core = trimmed_start.trim_end_matches('\'');
            let trail_q = trimmed_start.len() - core.len();
            out.push_str(&tok[..lead_q]);
            if !core.is_empty() {
                out.push_str(&self.fix_single_word(core));
            }
            out.push_str(&tok[tok.len() - trail_q..]);
        };

        for (idx, ch) in plain.char_indices() {
            let in_word = is_ocr_word_char(ch);
            if in_word {
                if start.is_none() {
                    start = Some(idx);
                }
            } else if let Some(s) = start.take() {
                flush_word(&mut out, &plain[s..idx]);
                out.push(ch);
            } else {
                out.push(ch);
            }
        }
        if let Some(s) = start {
            flush_word(&mut out, &plain[s..]);
        }
        out
    }

    fn fix_single_word(&self, word: &str) -> String {
        // Skip protected proper names/acronyms (e.g. `iPhone`, `iPad`, `FBI`, `NASA`)
        if self.names.contains(word) || is_roman_numeral(word) {
            return word.to_string();
        }

        // Stage 4: Exact WholeWords (case-sensitive first, then case-preserving lowercase match)
        for (from, to) in &self.replace_list.whole_words {
            if word == from {
                return to.clone();
            }
        }
        let lower = word.to_lowercase();
        for (from, to) in &self.replace_list.whole_words {
            if from.chars().all(|c| !c.is_uppercase()) && lower == *from {
                let all_up = word.chars().all(|c| !c.is_alphabetic() || c.is_uppercase());
                let first_up = word.chars().next().is_some_and(|c| c.is_uppercase());
                // Leading `I` in `Iittle`/`Iove`/`Iook` is OCR confusion for lowercase `l`,
                // not intentional Title Case — keep lowercase `l` unless ALL-CAPS.
                let ocr_i_for_l = word.starts_with('I') && !all_up && to.starts_with('l');
                return apply_case_template(to, all_up, first_up && !ocr_i_for_l);
            }
        }

        let mut cur = word.to_string();

        // Stage 5: Contextual Latin I / l / 1 / 0 disambiguation
        if self.options.fix_i_l_and_digits && cur.is_ascii() {
            cur = self.fix_latin_contextual_word(&cur);
        }

        // Stage 6: Dictionary-validated PartialWords (NEVER touches already-known words!)
        if self.options.use_dictionary_partial_fixes
            && !self.dictionary.is_empty()
            && !self.is_known_or_ignored(&cur)
        {
            let cur_lower = cur.to_lowercase();
            let all_up = cur.chars().any(|c| c.is_alphabetic())
                && cur.chars().all(|c| !c.is_alphabetic() || c.is_uppercase());
            let first_up = cur.chars().next().is_some_and(|c| c.is_uppercase());

            for (from, to) in &self.replace_list.partial_words {
                if !from.is_empty() && cur_lower.contains(from.as_str()) {
                    let cand = cur_lower.replace(from.as_str(), to.as_str());
                    if self.dictionary.contains(&cand) {
                        return apply_case_template(&cand, all_up, first_up);
                    }
                }
            }
        }

        cur
    }

    fn fix_latin_contextual_word(&self, word: &str) -> String {
        if is_likely_alphanumeric_code(word) || self.names.contains(word) || is_roman_numeral(word) {
            return word.to_string();
        }
        // Standalone lowercase `l` -> `I`
        if word == "l" {
            return "I".to_string();
        }
        let bytes = word.as_bytes();
        // Leading `l` + consonant that never starts an English word (`lnteresting`, `lmportant`)
        if bytes.len() >= 2
            && bytes[0] == b'l'
            && matches!(
                bytes[1],
                b'n' | b't' | b's' | b'f' | b'm' | b'd' | b'v' | b'k' | b'p' | b'r' | b'g' | b'c' | b'b'
            )
            && !matches!(word, "lbs" | "ltd" | "llc" | "llp" | "lpg" | "lcd")
        {
            let cand = format!("I{}", &word[1..]);
            if self.dictionary.is_empty() || self.dictionary.contains(&cand) || !self.dictionary.contains(word) {
                return cand;
            }
        }

        // Leading uppercase `I` misread from lowercase `l` (`Iittle` -> `little`, `Iove` -> `love`)
        // ONLY when the original word is NOT in the dictionary and the `l`-prefixed word IS!
        if bytes.len() >= 3
            && bytes[0] == b'I'
            && bytes[1..].iter().all(|b| b.is_ascii_lowercase())
            && !self.dictionary.is_empty()
            && !self.dictionary.contains(word)
        {
            let cand = format!("l{}", &word[1..]);
            if self.dictionary.contains(&cand) {
                return cand;
            }
        }

        // Uppercase `I` inside a lowercase word (`heIIo` -> `hello`, `aIways` -> `always`)
        let has_lower = bytes.iter().any(|b| b.is_ascii_lowercase());
        let has_upper_after_first = bytes[1..].iter().any(|b| b.is_ascii_uppercase());
        if has_lower && has_upper_after_first && bytes.contains(&b'I') {
            // Only replace `I` that sits adjacent to a lowercase letter or another `I` inside lowercase context
            let all_other_upper_are_i = bytes[1..]
                .iter()
                .all(|&b| !b.is_ascii_uppercase() || b == b'I');
            if all_other_upper_are_i {
                let mut rebuilt = String::with_capacity(word.len());
                for (i, &b) in bytes.iter().enumerate() {
                    if b == b'I' && (i > 0 || (bytes.len() > 1 && bytes[1].is_ascii_lowercase())) {
                        // Keep leading `I` if word like `In` / `It` / `Into` / `Is` is valid!
                        if i == 0 {
                            rebuilt.push('I');
                        } else {
                            rebuilt.push('l');
                        }
                    } else {
                        rebuilt.push(b as char);
                    }
                }
                if rebuilt != word
                    && (self.dictionary.is_empty()
                        || self.dictionary.contains(&rebuilt)
                        || !self.dictionary.contains(word))
                {
                    return rebuilt;
                }
            }
        }

        // Lowercase `l` inside an ALL-CAPS word (`TlME` -> `TIME` vs `WElCOME` -> `WELCOME`)
        let upper_count = bytes.iter().filter(|b| b.is_ascii_uppercase()).count();
        let lower_non_l = bytes
            .iter()
            .any(|&b| b.is_ascii_lowercase() && b != b'l');
        if upper_count >= 2 && !lower_non_l && bytes.contains(&b'l') {
            let as_i = word.replace('l', "I");
            let as_l = word.replace('l', "L");
            let i_known = self.dictionary.contains(&as_i);
            let l_known = self.dictionary.contains(&as_l);
            if i_known && !l_known {
                return as_i;
            }
            if l_known && !i_known {
                return as_l;
            }
            return as_i;
        }

        // Digit `0` inside an alphabetic word (`w0rld` -> `world`, `L0ND0N` -> `LONDON`)
        if bytes.contains(&b'0') && bytes.iter().any(|b| b.is_ascii_alphabetic()) {
            let all_up = bytes
                .iter()
                .filter(|b| b.is_ascii_alphabetic())
                .all(|b| b.is_ascii_uppercase());
            let repl = if all_up { "O" } else { "o" };
            let cand = word.replace('0', repl);
            if self.dictionary.contains(&cand) {
                return cand;
            }
        }

        // Digit `1` inside an alphabetic word (`w1th` -> `with`, `1ove` -> `love`)
        if bytes.contains(&b'1') && bytes.iter().any(|b| b.is_ascii_alphabetic()) {
            for repl in ["i", "l", "I"] {
                let cand = word.replace('1', repl);
                if self.dictionary.contains(&cand) {
                    return cand;
                }
            }
        }

        word.to_string()
    }
}

// =========================================================================
// Helpers: Tag Segmentation, Word Guards & XML Utilities
// =========================================================================

struct TagSeg<'a> {
    is_tag: bool,
    text: &'a str,
}

fn split_tag_segments(s: &str) -> Vec<TagSeg<'_>> {
    let mut out = Vec::new();
    let bytes = s.as_bytes();
    let mut i = 0usize;
    let mut start = 0usize;

    while i < bytes.len() {
        if bytes[i] == b'{'
            && let Some(rel) = s[i + 1..].find('}')
        {
            if i > start {
                out.push(TagSeg {
                    is_tag: false,
                    text: &s[start..i],
                });
            }
            let end = i + 1 + rel + 1;
            out.push(TagSeg {
                is_tag: true,
                text: &s[i..end],
            });
            i = end;
            start = end;
            continue;
        }
        if bytes[i] == b'<'
            && let Some(rel) = s[i + 1..].find('>')
            && s[i + 1..i + 1 + rel]
                .trim()
                .strip_prefix('/')
                .unwrap_or(s[i + 1..i + 1 + rel].trim())
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic())
        {
            if i > start {
                out.push(TagSeg {
                    is_tag: false,
                    text: &s[start..i],
                });
            }
            let end = i + 1 + rel + 1;
            out.push(TagSeg {
                is_tag: true,
                text: &s[i..end],
            });
            i = end;
            start = end;
            continue;
        }
        if bytes[i] == b'\\'
            && i + 1 < bytes.len()
            && matches!(bytes[i + 1], b'N' | b'n' | b'h')
        {
            if i > start {
                out.push(TagSeg {
                    is_tag: false,
                    text: &s[start..i],
                });
            }
            let end = i + 2;
            out.push(TagSeg {
                is_tag: true,
                text: &s[i..end],
            });
            i = end;
            start = end;
            continue;
        }
        i += 1;
    }

    if start < s.len() {
        out.push(TagSeg {
            is_tag: false,
            text: &s[start..],
        });
    }
    out
}

fn split_outer_line_tags(line: &str) -> (&str, &str, &str) {
    let mut start = 0usize;
    let mut end = line.len();
    loop {
        let s = &line[start..end];
        if s.starts_with('{')
            && let Some(rel) = s.find('}')
        {
            start += rel + 1;
            continue;
        }
        if s.starts_with('<')
            && !s.starts_with("</")
            && let Some(rel) = s.find('>')
            && s[1..rel]
                .trim()
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic())
        {
            start += rel + 1;
            continue;
        }
        break;
    }
    loop {
        let s = &line[start..end];
        if s.ends_with('>')
            && let Some(open) = s.rfind("</")
            && s[open + 2..s.len() - 1]
                .trim()
                .chars()
                .all(|c| c.is_ascii_alphabetic())
        {
            end = start + open;
            continue;
        }
        break;
    }
    (&line[..start], &line[start..end], &line[end..])
}

#[inline]
fn is_ocr_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '\'' || ch == '\u{200C}'
}

fn iter_words(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    for (idx, ch) in s.char_indices() {
        if is_ocr_word_char(ch) {
            if start.is_none() {
                start = Some(idx);
            }
        } else if let Some(ws) = start.take() {
            let trimmed = s[ws..idx].trim_matches('\'');
            if !trimmed.is_empty() {
                out.push(trimmed);
            }
        }
    }
    if let Some(ws) = start {
        let trimmed = s[ws..].trim_matches('\'');
        if !trimmed.is_empty() {
            out.push(trimmed);
        }
    }
    out
}

fn is_roman_numeral(word: &str) -> bool {
    matches!(
        word,
        "I" | "II" | "III" | "IV" | "V" | "VI" | "VII" | "VIII" | "IX" | "X" | "XI" | "XII"
            | "XIII" | "XIV" | "XV" | "XVI" | "XVII" | "XVIII" | "XIX" | "XX"
    )
}

fn is_likely_alphanumeric_code(word: &str) -> bool {
    // Protect real technical / media / chemical / military codes (H264, CO2, H2O, 1080p, 4K, 3D, MP3, MP4, 007, AK47)
    let b = word.as_bytes();
    if b.len() <= 1 {
        return false;
    }
    let digits = b.iter().filter(|c| c.is_ascii_digit()).count();
    let alphas = b.iter().filter(|c| c.is_ascii_alphabetic()).count();
    if digits == 0 || alphas == 0 {
        return false;
    }
    // 2+ digits with short prefix/suffix (1080p, 720p, H264, B52, AK47, 3D, 4K, MP4, MP3)
    if digits >= 2 {
        return true;
    }
    // Single digit that is NOT `0`/`1`/`5` (e.g. CO2, H2O, 3D, 4K, R2D2, MP3, MP4)
    if b.iter().any(|&c| matches!(c, b'2'..=b'4' | b'6'..=b'9')) {
        return true;
    }
    // `F1`, `V8`, `M1`, `C1` (1–2 uppercase letters + digit)
    alphas <= 2 && b.iter().filter(|c| c.is_ascii_alphabetic()).all(|c| c.is_ascii_uppercase())
}

fn extract_xml_section<'a>(xml: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let s = xml.find(&open)? + open.len();
    let e = xml[s..].find(&close)? + s;
    Some(&xml[s..e])
}

fn parse_from_to_elements(section: &str, elem: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let needle = format!("<{elem} ");
    let mut rest = section;
    while let Some(pos) = rest.find(&needle) {
        let after = &rest[pos + needle.len()..];
        let Some(end) = after.find('>') else {
            break;
        };
        let attrs = &after[..end];
        if let (Some(from), Some(to)) = (extract_xml_attr(attrs, "from"), extract_xml_attr(attrs, "to")) {
            out.push((from, to));
        }
        rest = &after[end + 1..];
    }
    out
}

fn parse_regex_elements(section: &str) -> Vec<OcrRegexRule> {
    let mut out = Vec::new();
    let needle = "<RegEx ";
    let mut rest = section;
    while let Some(pos) = rest.find(needle) {
        let after = &rest[pos + needle.len()..];
        let Some(end) = after.find('>') else {
            break;
        };
        let attrs = &after[..end];
        if let (Some(find), Some(replace_with)) = (
            extract_xml_attr(attrs, "find"),
            extract_xml_attr(attrs, "replaceWith"),
        ) {
            out.push(OcrRegexRule { find, replace_with });
        }
        rest = &after[end + 1..];
    }
    out
}

fn extract_xml_attr(attrs: &str, name: &str) -> Option<String> {
    let needle = format!("{name}=\"");
    let start = attrs.find(&needle)? + needle.len();
    let rest = &attrs[start..];
    let end = rest.find('"')?;
    Some(decode_xml_entities(&rest[..end]))
}

fn decode_xml_entities(s: &str) -> String {
    s.replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

fn escape_xml_attr(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn write_xml_section(out: &mut String, section: &str, elem: &str, items: &[(String, String)]) {
    if items.is_empty() {
        return;
    }
    out.push_str(&format!("  <{section}>\n"));
    for (from, to) in items {
        out.push_str(&format!(
            "    <{elem} from=\"{}\" to=\"{}\" />\n",
            escape_xml_attr(from),
            escape_xml_attr(to)
        ));
    }
    out.push_str(&format!("  </{section}>\n"));
}

// =========================================================================
// 4. Compact Built-In Core Subtitle Lexicons (English & Persian)
// =========================================================================

const ENGLISH_CORE_WORDS: &str = "\
a about above across act action actually add address admit adult afraid after again against age \
ago agree ahead air alive all allow almost alone along already also although always am amazing \
american among amount an and anger angry animal another answer any anybody anymore anyone \
anything anyway anywhere apart apartment apologize appear apple apply appreciate approach are \
area aren't argue arm army around arrest arrive art article artist as ask asleep assume at attack \
attempt attend attention attitude attract audience aunt author authority auto available avoid \
awake award aware away awesome awful baby back bad bag balance ball band bank bar barely base \
basic basis basket bath bathroom battle be beach bear beat beautiful beauty became because become \
bed bedroom beer before began begin beginning behavior behind being believe bell belong below \
belt bench bend beneath benefit beside best bet better between beyond big bike bill billion bind \
bird birth birthday bit bite black blade blame blank blind block blood blow blue board boat body \
boil bomb bond bone bonus book boom boot border bore born borrow boss both bother bottle bottom \
bought bounce bound bowl box boy boyfriend brain branch brand brave bread break breakfast breath \
breathe brick bridge brief bright bring broad broke broken brother brought brown brush bubble \
buck bucket budget bug build building bullet bunch burden burn burst bury bus bush business busy \
but butter button buy buyer by bye cabin cabinet cable cafe cage cake calculate call calm came \
camera camp campaign can canal cancel cancer candidate candle candy cannot can't cap capable \
capacity capital captain capture car card care career careful carefully carpet carry case cash \
cast castle cat catch category cause ceiling celebrate celebration cell center central century \
certain certainly chain chair chairman challenge chamber champion chance change channel chapter \
character charge charity charm chart chase cheap cheat check cheek cheer cheese chef chemical \
chest chicken chief child childhood children chill chin chip chocolate choice choose chose chosen \
church cigarette circle citizen city civil claim class classic classroom clean clear clearly \
clerk click client cliff climate climb clinic clock close closely closer closest cloth clothes \
clothing cloud club clue cluster coach coal coast coat code coffee coin cold collapse collar \
colleague collect collection college color column combination combine come comedy comfort \
comfortable command commander comment commercial commission commit commitment committee common \
communicate communication community company compare comparison compete competition complain \
complaint complete completely complex computer concentrate concept concern concerned concert \
conclude conclusion concrete condition conduct conference confidence confident confirm conflict \
confront confuse confused confusion connect connection conscious consider consideration consist \
constant construct contact contain contemporary content contest context continue contract \
contrast contribute control conversation convert convince cook cookie cool cope copy core corn \
corner corporate correct cost cotton couch could couldn't council count counter country county \
couple courage course court cousin cover cow crack craft crash crazy cream create creation \
creative creature credit crew crime criminal crisis critic critical criticize crop cross crowd \
crucial cruel cruise crush cry crystal cultural culture cup curious current currently curtain \
curve custom customer cut cute cycle dad daddy daily damage dance dancer danger dangerous dare \
dark darkness data date daughter dawn day dead deal dealer dear death debate debt decade decide \
decision deck declare decline decorate decrease deep deeply deer defeat defend defense deficit \
define definitely degree delay delete delicate delight deliver delivery demand democracy \
demonstrate deny department depend depending deposit depress depression depth deputy derive \
describe description desert deserve design designer desire desk desperate despite destroy \
destruction detail detect determine develop development device devil devote dialogue diamond \
diary did didn't die diet differ difference different difficult difficulty dig digital dignity \
dilemma dimension dinner direct direction directly director dirt dirty disagree disappear \
disappoint disaster discipline discover discovery discuss discussion disease dish disk dismiss \
display distance distant distinct distinguish distribute district disturb dive diverse divide \
division divorce do doctor document does doesn't dog doll dollar domain domestic dominant \
dominate donate done don't door double doubt down downtown dozen draft drag drama dramatic draw \
drawer drawing dream dress dried drift drill drink drive driver drop drown drug drum drunk dry \
duck due dull dumb dump during dust duty dying each eager ear early earn earth ease easily east \
eastern easy eat echo economic economy edge edit edition editor educate education effect \
effective efficiently effort egg eight either elbow elder elect election electric electricity \
electronic element elephant elevator eleven eliminate else elsewhere email embrace emerge \
emergency emotion emotional emphasis emphasize employ employee employer employment empty enable \
encounter encourage end enemy energy enforce engage engine engineer enhance enjoy enormous enough \
ensure enter enterprise entertain entertainment entire entirely entrance entry envelope \
environment episode equal equally equipment era error escape especially essay essential establish \
estate estimate etc ethics ethnic evaluate even evening event eventually ever every everybody \
everyday everyone everything everywhere evidence evil evolution evolve exact exactly exam examine \
example exceed excellent except exception exchange excite excited excitement exciting exclude \
excuse execute executive exercise exhibit exist existence exit expand expect expectation expense \
expensive experience experiment expert explain explanation explode explore explosion expose \
express expression extend extension extensive extent extra extraordinary extreme extremely eye \
fabric face facility fact factor factory faculty fade fail failure faint fair fairly faith fall \
false familiar family famous fan fancy fantastic far fare farm farmer fashion fast fat fate \
father fault favor favorite fear feather feature federal fee feed feel feeling feet fell fellow \
female fence festival fetch fever few fiber fiction field fifteen fifth fifty fight fighter figure \
file fill film filter final finally finance financial find finding fine finger finish fire firm \
first fish fishing fist fit five fix flag flame flash flat flavor flee flesh flight flip float \
flood floor flour flow flower flu fly focus fog fold folk follow following food fool foot \
football for forbid force forecast foreign forest forever forget forgive fork form formal format \
formation former formula forth fortune forty forward found foundation founder fountain four \
fourth fox frame framework free freedom freeze french frequent frequently fresh friday friend \
friendly friendship frighten from front frost frown frozen fruit frustrate fry fuel full fully \
fun function fund fundamental funeral funny fur furniture furthermore future gain galaxy gallery \
gamble game gang gap garage garbage garden garlic gas gate gather gave gay gaze gear gender gene \
general generally generate generation generous genius gentle gentleman gently genuine get ghost \
giant gift girl girlfriend give given glad glance glass global globe glory glove glow glue go \
goal goat god gold golden golf gone good goodbye goods gorgeous got govern government governor \
grab grace grade gradually graduate grain grand grandfather grandmother grant grape graph grasp \
grass grateful grave gravity gray great greatly green greet grey grief grill grin grind grip \
grocery ground group grow growth guarantee guard guess guest guide guideline guilt guilty guitar \
gun guy gym habit had hadn't hair half hall hallway halt hammer hand handful handle hang happen \
happily happiness happy harbor hard hardly harm harmony hat hate have haven't he head headache \
headline headquarters heal health healthy hear heard hearing heart heat heaven heavily heavy heel \
height held helicopter hell hello helmet help helpful hence her herb here hero hers herself \
hesitate hey hi hidden hide high highlight highly highway hill him himself hint hip hire his \
historian historic historical history hit hold hole holiday hollow holy home homeless honest \
honey honor hook hope hopefully horizon horn horror horse hospital host hot hotel hour house \
household housing how however hug huge human humor hundred hung hunger hungry hunt hunter hurry \
hurt husband hut i ice idea ideal identify identity idiot if ignore ill illegal illness illusion \
illustrate image imagination imagine immediate immediately immigrant impact impatient imply \
import importance important impose impossible impress impression impressive improve improvement \
in inch incident include including income increase indeed independent index indicate individual \
industrial industry infant infect infection inflation influence inform information initial \
initially initiative injure injury ink inner innocent input inquiry insect insert inside insist \
inspect inspection inspector inspire install instance instant instead instinct institute \
institution instruct instruction instructor instrument insult insurance intact integrate \
intellectual intelligence intelligent intend intense intensity intent intention interact interest \
interested interesting interfere interior internal international internet interpret interrupt \
interval interview into introduce introduction invade invasion invent invention invest \
investigate investigation investigator investment investor invisible invitation invite involve \
iron is island isn't isolate issue it item its itself jacket jail jam jar jaw jazz jealous jeans \
jet jewel job join joint joke journal journalist journey joy judge judgment juice jump jungle \
junior jury just justice justify keep kept kernel key keyboard kick kid kidnap kill killer \
kilometer kind king kingdom kiss kit kitchen knee kneel knew knife knight knock knot know \
knowledge known lab label labor laboratory lace lack lad ladder lady lake lamb lamp land \
landscape lane language lap laptop large largely laser last late lately later latest latin latter \
laugh laughter launch laundry law lawn lawsuit lawyer lay layer lazy lead leader leadership \
leading leaf league lean leap learn leather leave lecture led left leg legacy legal legend \
legislation legitimate lemon lend length lens less lesson let letter level liberal liberty \
library license lid lie life lifestyle lift light like likely limb limit limitation limited line \
link lion lip liquid list listen literally literature little live lively liver living load loan \
lobby local locate location lock lodge log logic logical lonely long look loop loose lose loss \
lost lot loud loudly lounge love lovely lover low lower loyal luck lucky luggage lump lunch lung \
luxury machine mad madam magazine magic magnetic mail main mainly maintain major majority make \
maker makeup male mall mama man manage management manager manner mansion manual manufacture many \
map marathon march margin marine mark market marketing marriage married marry mask mass massive \
master match mate material math matter mature maximum may maybe mayor me meal mean meaning \
meantime meanwhile measure measurement meat mechanic mechanism medal media medical medicine \
medium meet meeting melt member membership memory mental mention menu mercy mere merely merge \
merit mess message metal meter method middle midnight might mild mile military milk mill million \
mind mine mineral minimal minimum minister minor minority minus minute miracle mirror misery miss \
missile mission mistake mix mixture mobile mode model moderate modern modest modify mom moment \
money monitor monkey monster month monthly mood moon moral more moreover morning mortgage most \
mostly mother motion motivate motive motor mount mountain mouse mouth move movement movie much \
mud mug multiple multiply murder muscle museum mushroom music musical musician must mutual my \
myself mystery myth nail naked name narrative narrow nasty nation national native natural \
naturally nature naval navigate navy near nearby nearly neat necessarily necessary neck need \
needle negative neglect negotiate neighbor neighborhood neither nerve nervous nest net network \
neutral never nevertheless new newly news newspaper next nice nick night nine ninety ninth no \
nobody nod noise noisy none nonetheless noon nor normal normally north northern nose not note \
notebook nothing notice notion novel now nowhere nuclear number numerous nurse nut oak obey \
object objective obligation observe observer obstacle obtain obvious obviously occasion \
occasionally occupation occupy occur ocean odd odds of off offend offense offensive offer office \
officer official often oh oil ok okay old olympic on once one ongoing onion online only onto open \
opening opera operate operation operator opinion opponent opportunity oppose opposite opposition \
option or orange orbit order ordinary organ organic organization organize origin original \
originally other otherwise ought our ours ourselves out outcome outdoor outer outfit outlet \
outline output outside oven over overall overcome overlook overnight owe own owner oxygen pace \
pack package pad page paid pain painful paint painter painting pair palace pale palm pan panel \
panic pants paper parade parallel parent park parking parliament part partially participant \
participate particular particularly partly partner partnership party pass passage passenger \
passion passive past pasta pat patch patent path patience patient patrol pattern pause pay \
payment peace peaceful peak peanut pear peasant peculiar peer pen penalty pencil pending \
penetrate penny people pepper per perceive percent percentage perception perfect perfectly \
perform performance perhaps period permanent permission permit person personal personality \
personally personnel perspective persuade pet phase phenomenon philosophy phone photo photograph \
photographer phrase physical physically piano pick picture pie piece pig pile pill pillow pilot \
pin pinch pine pink pint pioneer pipe pit pitch pity pizza place plain plan plane planet planning \
plant plastic plate platform play player playground pleasant please pleasure plenty plot plug \
plunge plus pocket poem poet poetry point poison pole police policeman policy polish polite \
political politician politics poll pollution pond pony pool poor pop popular population porch \
pork port portable portion portrait pose position positive possess possession possibility \
possible possibly post pot potato potential potentially pound pour poverty powder power \
powerful practical practice praise pray prayer preach precious precise precisely predict prefer \
preference pregnant prejudice preliminary premier premise premium prepare presence present \
presentation preserve president press pressure pretend pretty prevent previous previously price \
pride priest primarily primary prime prince princess principal principle print prior priority \
prison prisoner privacy private privilege prize pro probably problem procedure proceed process \
produce producer product production profession professional professor profile profit program \
progress project prominent promise promote prompt proof proper properly property proportion \
proposal propose prospect protect protection protein protest proud prove provide provider \
province provision psychological psychologist psychology pub public publication publicly publish \
pull pulse pump punch punish punishment pupil purchase pure purple purpose purse pursue push put \
puzzle qualify quality quantity quarter queen quest question quick quickly quiet quietly quit \
quite quote rabbit race racial radar radio rage raid rail railroad rain rainbow raise rake rally \
ram ranch random range rank rapid rapidly rare rarely rat rate rather ratio rational raw ray \
reach react reaction read reader ready real reality realize really realm rear reason reasonable \
rebel rebuild recall receive recent recently recipe recognize recommend record recover recovery \
recruit red reduce reduction refer reference reflect reflection reform refrigerator refuge \
refugee refuse regard regardless regime region regional register regret regular regularly \
regulate regulation reinforce reject relate relation relationship relative relatively relax \
release relevant reliable relief relieve religion religious rely remain remaining remark \
remarkable remedy remember remind remote removal remove rent repair repeat replace reply report \
reporter represent representative republic reputation request require requirement rescue research \
researcher resemble reservation reserve resident resign resist resistance resolution resolve \
resort resource respect respond response responsibility responsible rest restaurant restore \
restrict restriction result resume retail retain retire retirement retreat return reveal revenge \
revenue reverse review revise revolution revolutionary reward rhythm rib ribbon rice rich rid \
ride rider ridge ridiculous rifle right rigid ring riot rip ripe rise risk ritual rival river \
road roar roast rob robber robe robot rock rocket rod role roll roman romantic roof room root \
rope rose rot rough roughly round route routine row royal rub rubber rubbish rude rug ruin rule \
ruler rumor run runner rural rush russian sack sacred sad sadly safe safety said sail sailor \
saint sake salad salary sale salmon salt same sample sanction sand sandwich satellite satisfy \
sauce sausage save saving saw say scale scan scandal scar scarce scare scared scarf scatter \
scene schedule scheme scholar scholarship school science scientific scientist scissors scope \
score scout scramble scrap scratch scream screen script scrub sculpture sea seal search season \
seat second secondary secret secretary section sector secure security see seed seek seem seen \
seize seldom select selection self sell senate senator send senior sense sensitive sentence \
separate sequence series serious seriously servant serve server service session set setting \
settle settlement seven seventeen seventh seventy several severe sew sex sexual shade shadow \
shaft shake shall shallow shame shape share shark sharp shatter shave she shed sheep sheer \
sheet shelf shell shelter shepherd shield shift shine shiny ship shirt shiver shock shoe shook \
shoot shop shopping shore short shortly shot should shouldn't shoulder shout shove shovel show \
shower shrink shrug shut shuttle shy sibling sick side sidewalk siege sigh sight sign signal \
signature significance significant silence silent silk silly silver similar similarly simple \
simply sin since sincere sing singer single sink sir sister sit site situation six sixteen sixth \
sixty size skate skeleton sketch ski skill skilled skin skip skirt skull sky slam slap slash \
slave sleep sleeve slice slide slight slightly slim slip slope slot slow slowly small smart \
smash smell smile smoke smooth snack snake snap snatch sneak sneeze sniff snow so soak soap \
soar soccer social society sock soda sofa soft softly software soil solar sold soldier sole \
solid solution solve some somebody somehow someone something sometimes somewhat somewhere son \
song soon sophisticated sore sorrow sorry sort soul sound soup sour source south southern soviet \
space spare spark speak speaker special specialist species specific specifically specify speech \
speed spell spend spent sphere spice spider spill spin spine spirit spiritual spit spite splash \
split spoil spoke spoken sponsor spoon sport spot spouse spray spread spring spy squad square \
squeeze stable stack stadium staff stage stain stair stake stale stalk stall stamp stand standard \
star stare stark start starve state statement station statistic statue status stay steady steak \
steal steam steel steep steer stem step stereo stern stick sticky stiff still sting stink stir \
stitch stock stomach stone stood stool stoop stop storage store storm story stove straight strain \
strand strange stranger strap strategy straw strawberry stray streak stream street strength \
stress stretch strict strictly stride strike string strip stripe strive stroke strong strongly \
structure struggle stubborn stuck student studio study stuff stumble stun stupid sturdy style \
subject submit subsequent substance substantial substitute subtle suburb succeed success \
successful successfully such suck sudden suddenly sue suffer sufficient sugar suggest suggestion \
suicide suit suitable suite sum summary summer summit sun sunday sunlight sunny super superb \
superior supermarket supervise supper supply support supporter suppose supreme sure surely \
surface surgeon surgery surplus surprise surprised surprising surrender surround survey survival \
survive survivor suspect suspend suspicion sustain swallow swamp swan swap swarm sway swear \
sweat sweater sweep sweet swell swept swift swim swing switch sword swore sworn symbol \
sympathy symptom syndrome system table tablet tackle tactic tag tail tailor take tale talent talk \
tall tame tank tap tape target task taste tax taxi tea teach teacher team tear tease technical \
technique technology tedious teen teenager teeth telephone telescope television tell temper \
temperature temple temporary tempt ten tenant tend tendency tender tennis tense tension tent \
tenth term terminal terrace terrible terribly terrific territory terror terrorism terrorist test \
testify testimony text texture than thank thanks that the theater theatre their theirs them theme \
themselves then theory therapy there therefore these they thick thief thigh thin thing think \
third thirst thirsty thirteen thirty this thorn thorough those though thought thousand thread \
threat threaten three threshold threw thrill thrive throat throne through throughout throw \
thrust thumb thunder thursday thus tick ticket tide tidy tie tiger tight tightly tile till tilt \
timber time timeline timing tin tiny tip tire tired tissue title to toast tobacco today toe \
together toilet token told tolerate toll tomato tomorrow ton tone tongue tonight too took tool \
tooth top topic torch tore torn torture toss total totally touch tough tour tourism tourist \
tournament toward towards towel tower town toy trace track trade tradition traditional traffic \
tragedy tragic trail trailer train trainer training trait traitor tram transfer transform \
transition translate translation transmit transparent transport trap trash trauma travel tray \
tread treasure treat treatment treaty tree tremble tremendous trend trial tribe trick trigger \
trim trio trip triumph troop trophy tropical trouble trousers trout truck true truly trump trunk \
trust truth try tube tuck tuesday tug tulip tumble tumor tuna tune tunnel turkey turn turtle \
tutor twelve twenty twice twin twist two type typical typically tyrant ugly ultimate ultimately \
umbrella unable uncle under undergo understand understanding undertake undo uneasy unexpected \
unfair unfortunately unhappy uniform union unique unit unite united unity universal universe \
university unknown unless unlike unlikely unload unlock unnecessary unpack unpleasant until \
unusual up update upgrade uphold upon upper upset upstairs upward urban urge urgent us usage use \
used useful user usual usually utility utilize utter vacant vacation vacuum vague valid valley \
valuable value valve van vanish vanity vapor variable variation variety various vary vast \
vegetable vehicle veil vein velvet vendor venture venue verb verbal verdict verify version \
versus vertical very vessel veteran veto via viable vibrant vice victim victory video view \
viewer vigor village villain vine vinegar violate violation violence violent violet violin \
virtual virtue virus visa visible vision visit visitor visual vital vitamin vivid vocal voice \
void volcano volume voluntary volunteer vote voter vow vowel voyage vulnerable wage wagon waist \
wait waiter waitress wake walk wall wallet wander want war ward warehouse warm warmth warn \
warning warrant warrior wary was wash wasn't waste watch water waterfall wave wax way we weak \
weakness wealth wealthy weapon wear weary weather weave web wedding wedge wednesday weed week \
weekend weekly weep weigh weight weird welcome welfare well went were weren't west western wet \
whale what whatever wheat wheel when whenever where whereas wherever whether which while whip \
whirl whisper whistle white who whoever whole whom whose why wicked wide widely widen widespread \
widow width wife wild wildlife will willing win wind window wine wing wink winner winter wipe \
wire wisdom wise wish wit witch with withdraw within without witness wolf woman women won \
wonder wonderful won't wood wooden wool word work worker workout world worm worn worry worse \
worship worst worth worthy would wouldn't wound wrap wrath wreck wrench wrestle wrist write \
writer wrong wrote yard yarn yawn yeah year yell yellow yes yesterday yet yield you young your \
yours yourself youth zero zone zoo";

const PERSIAN_CORE_WORDS: &str = "\
از است اگر اما اینجا آنجا این آن آنها آن‌ها او باید برای بسیار بعد بله بود بودن به بهتر بهترین \
بیشتر بین با بالا پایین تا تمام تنها تو توانست جدید جدا جلو چند چرا چطور چه چیز حال خیلی خوب \
خدا خود خواب خانه خواند خورد خوش داخل داشت دارد داد دانست در درست دست دیگر دید را راه رفت \
روز روی زد زمان زندگی زیبا زیر سال سریع سلام شب شد شدن شما شهر صبح صدا صورت طرف طور طولانی \
عالی عشق عقب علی عمر غریب غیر فردا فقط فکر فیلم قبل قرار قلب کار کامل کتاب کسی کجا کرد کردن \
کم کمک کنار کوچک که گفت گاهی گرم گذشته گوش گیر لحظه لازم لطفاً ما مادر مانند ماه مثل مردم \
مشکل معلوم من ممکن مهم موقع می میان می‌خواهم می‌دونم می‌دانم می‌روم می‌شود می‌توانم نمی‌دانم \
نمی‌خواهم نمی‌شود نمی‌توانم ناگهان نام نزدیک نظر نفر نه نهایت نور نوع نگاه نیم نیاز هیچ هیچ‌کس \
هم همان همین همه همه‌چیز همیشه هنوز هوا هر هرگز هست هستند وقت وقتی ولی و یا یاد یک یکی";
