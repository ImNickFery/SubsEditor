//! Unicode- and tag-aware search & replace engine (literal + linear-time regex).

use crate::error::Result;
use crate::model::Subtitle;
use crate::regex::{
    Regex, RegexOptions, expand_replacement, fix_newline_pattern,
};

/// Options for regex-based subtitle search and replace ([`find_regex`], [`replace_regex`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegexSearchOptions {
    /// Match exact letter case (default: `false` = case-insensitive).
    pub case_sensitive: bool,
    /// Multi-line anchors `^` / `$` match start/end of each line (default: `true`).
    pub multiline: bool,
    /// Dot `.` also matches `\n` (default: `false`).
    pub dot_all: bool,
    /// Skip matches that start or end inside `<...>` HTML or `{...}` ASS tags (default: `false`
    /// so regex rules can intentionally inspect or transform markup tags when desired).
    pub ignore_tags: bool,
    /// Optional cap on total replacements per cue (`None` = replace all).
    pub max_replacements_per_cue: Option<usize>,
}

impl Default for RegexSearchOptions {
    fn default() -> Self {
        Self {
            case_sensitive: false,
            multiline: true,
            dot_all: false,
            ignore_tags: false,
            max_replacements_per_cue: None,
        }
    }
}

/// A regex search hit with captured group strings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegexSearchMatch {
    /// 0-based cue index.
    pub cue_index: usize,
    /// Byte offset inside `cue.text`.
    pub byte_start: usize,
    /// Byte end offset inside `cue.text`.
    pub byte_end: usize,
    /// Full matched substring.
    pub matched: String,
    /// Captured groups (`index 0` = full match, `1..` = numbered capture groups).
    pub groups: Vec<Option<String>>,
}

/// Finds all regex matches of `pattern` across `sub` using the linear-time PikeVM engine.
pub fn find_regex(
    sub: &Subtitle,
    pattern: &str,
    opts: &RegexSearchOptions,
) -> Result<Vec<RegexSearchMatch>> {
    let compiled = compile_search_regex(pattern, opts)?;
    let mut results = Vec::new();

    for (idx, cue) in sub.cues.iter().enumerate() {
        let tag_mask = if opts.ignore_tags {
            build_tag_mask(&cue.text)
        } else {
            Vec::new()
        };
        for m in compiled.find_all(&cue.text) {
            if opts.ignore_tags && match_touches_tag(&tag_mask, m.start, m.end) {
                continue;
            }
            let groups = (0..m.group_count())
                .map(|g| m.group(&cue.text, g).map(str::to_string))
                .collect();
            results.push(RegexSearchMatch {
                cue_index: idx,
                byte_start: m.start,
                byte_end: m.end,
                matched: m.as_str(&cue.text).to_string(),
                groups,
            });
        }
    }
    Ok(results)
}

/// Replaces regex matches of `pattern` across `sub` with `replacement` (supporting `$1`,
/// `${name}`, `\u`, `\l`, `\U`, `\L`, `\E` with ASS `{\u1}` tag safety), returning total
/// replacement count.
pub fn replace_regex(
    sub: &mut Subtitle,
    pattern: &str,
    replacement: &str,
    opts: &RegexSearchOptions,
) -> Result<usize> {
    let compiled = compile_search_regex(pattern, opts)?;
    let mut total = 0usize;

    for cue in &mut sub.cues {
        let (updated, count) = replace_regex_in_text(&cue.text, &compiled, replacement, opts);
        if count > 0 {
            cue.text = updated;
            total += count;
        }
    }
    Ok(total)
}

pub(crate) fn replace_regex_in_text(
    text: &str,
    compiled: &Regex,
    replacement: &str,
    opts: &RegexSearchOptions,
) -> (String, usize) {
    let norm = text.replace("\r\n", "\n").replace('\r', "\n");
    let matches = compiled.find_all(&norm);
    if matches.is_empty() || opts.max_replacements_per_cue == Some(0) {
        return (norm, 0);
    }
    let tag_mask = if opts.ignore_tags {
        build_tag_mask(&norm)
    } else {
        Vec::new()
    };
    let limit = opts.max_replacements_per_cue.unwrap_or(usize::MAX);
    let mut out = String::with_capacity(norm.len());
    let mut cursor = 0usize;
    let mut count = 0usize;

    for m in matches {
        if count >= limit {
            break;
        }
        if opts.ignore_tags && match_touches_tag(&tag_mask, m.start, m.end) {
            continue;
        }
        out.push_str(&norm[cursor..m.start]);
        out.push_str(&expand_replacement(replacement, &norm, &m));
        cursor = m.end;
        count += 1;
    }
    out.push_str(&norm[cursor..]);
    (out, count)
}

fn compile_search_regex(pattern: &str, opts: &RegexSearchOptions) -> Result<Regex> {
    let norm_pat = fix_newline_pattern(pattern);
    Regex::with_options(
        &norm_pat,
        RegexOptions {
            case_insensitive: !opts.case_sensitive,
            multiline: opts.multiline,
            dot_all: opts.dot_all,
        },
    )
}

fn match_touches_tag(mask: &[bool], start: usize, end: usize) -> bool {
    if mask.is_empty() {
        return false;
    }
    if start == end {
        return mask.get(start).copied().unwrap_or(false);
    }
    let hi = end.min(mask.len());
    mask[start..hi].iter().any(|&v| v)
}

/// Search options for [`find_all`] and [`replace_all`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchOptions {
    /// Match exact letter case.
    pub case_sensitive: bool,
    /// Require word boundaries around the match.
    pub whole_word: bool,
    /// Skip matches inside `<...>` HTML or `{...}` ASS tags.
    pub ignore_tags: bool,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            case_sensitive: false,
            whole_word: false,
            ignore_tags: true,
        }
    }
}

/// A single search hit inside a subtitle document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchMatch {
    /// 0-based cue index.
    pub cue_index: usize,
    /// Byte offset inside `cue.text`.
    pub byte_start: usize,
    /// Byte end offset inside `cue.text`.
    pub byte_end: usize,
    /// Matched substring from `cue.text`.
    pub matched: String,
}

/// Finds all occurrences of `query` in `sub`.
pub fn find_all(sub: &Subtitle, query: &str, opts: &SearchOptions) -> Vec<SearchMatch> {
    if query.is_empty() {
        return Vec::new();
    }
    let mut results = Vec::new();
    for (idx, cue) in sub.cues.iter().enumerate() {
        for (s, e) in find_in_text(&cue.text, query, opts) {
            results.push(SearchMatch {
                cue_index: idx,
                byte_start: s,
                byte_end: e,
                matched: cue.text[s..e].to_string(),
            });
        }
    }
    results
}

/// Replaces all occurrences of `query` with `replacement`, returning the number of replacements.
pub fn replace_all(sub: &mut Subtitle, query: &str, replacement: &str, opts: &SearchOptions) -> usize {
    if query.is_empty() {
        return 0;
    }
    let mut count = 0usize;
    for cue in &mut sub.cues {
        let spans = find_in_text(&cue.text, query, opts);
        if spans.is_empty() {
            continue;
        }
        let mut rebuilt = String::with_capacity(cue.text.len());
        let mut cursor = 0;
        for (s, e) in spans {
            rebuilt.push_str(&cue.text[cursor..s]);
            rebuilt.push_str(replacement);
            cursor = e;
            count += 1;
        }
        rebuilt.push_str(&cue.text[cursor..]);
        cue.text = rebuilt;
    }
    count
}

fn find_in_text(text: &str, query: &str, opts: &SearchOptions) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let tag_mask = if opts.ignore_tags {
        build_tag_mask(text)
    } else {
        Vec::new()
    };

    let q_cmp: String = if opts.case_sensitive {
        query.to_string()
    } else {
        query.to_lowercase()
    };
    let q_chars: Vec<char> = q_cmp.chars().collect();
    if q_chars.is_empty() {
        return out;
    }

    // Build `(byte_offset, char)` mapping for accurate Unicode slicing.
    let chars_with_idx: Vec<(usize, char)> = text.char_indices().collect();

    // Expand every original char into its lowercased char slice so byte offsets
    // always map back safely to the *original* `text` even when `to_lowercase()`
    // changes char or byte count (e.g. Turkish `İ` -> `i\u{0307}`).
    let mut cmp_chars: Vec<(char, usize)> = Vec::with_capacity(chars_with_idx.len());
    if opts.case_sensitive {
        for (orig_i, &(_, ch)) in chars_with_idx.iter().enumerate() {
            cmp_chars.push((ch, orig_i));
        }
    } else {
        for (orig_i, &(_, ch)) in chars_with_idx.iter().enumerate() {
            for lc in ch.to_lowercase() {
                cmp_chars.push((lc, orig_i));
            }
        }
    }

    let mut i = 0;
    while i + q_chars.len() <= cmp_chars.len() {
        let matched = q_chars
            .iter()
            .enumerate()
            .all(|(k, &qc)| cmp_chars[i + k].0 == qc);
        if matched {
            let start_orig_i = cmp_chars[i].1;
            let last_orig_i = cmp_chars[i + q_chars.len() - 1].1;
            let end_orig_i = last_orig_i + 1;
            let byte_start = chars_with_idx[start_orig_i].0;
            let byte_end = if end_orig_i < chars_with_idx.len() {
                chars_with_idx[end_orig_i].0
            } else {
                text.len()
            };

            let inside_tag = opts.ignore_tags
                && (tag_mask[byte_start] || tag_mask[byte_end.saturating_sub(1)]);

            let boundary_ok = if opts.whole_word {
                let left_ok = start_orig_i == 0 || !is_word_char(chars_with_idx[start_orig_i - 1].1);
                let right_ok = end_orig_i == chars_with_idx.len()
                    || !is_word_char(chars_with_idx[end_orig_i].1);
                left_ok && right_ok
            } else {
                true
            };

            if !inside_tag && boundary_ok {
                out.push((byte_start, byte_end));
                i += q_chars.len();
                continue;
            }
        }
        i += 1;
    }
    out
}

fn build_tag_mask(text: &str) -> Vec<bool> {
    let bytes = text.as_bytes();
    let mut mask = vec![false; bytes.len()];
    let mut i = 0usize;
    while i < bytes.len() {
        let close = match bytes[i] {
            b'<' => b'>',
            b'{' => b'}',
            _ => {
                i += 1;
                continue;
            }
        };
        if let Some(rel) = bytes[i + 1..].iter().position(|&b| b == close) {
            let end = i + 1 + rel;
            // Only treat as a tag if there is no nested opener before the closer.
            if !bytes[i + 1..end].contains(&bytes[i]) {
                for slot in &mut mask[i..=end] {
                    *slot = true;
                }
                i = end + 1;
                continue;
            }
        }
        i += 1;
    }
    mask
}

#[inline]
fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_' || ch == '\u{200C}'
}
