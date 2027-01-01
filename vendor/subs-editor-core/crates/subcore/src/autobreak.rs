//! Smart linguistic, tag-safe line breaker (`AutoBreakLine`).
//!
//! Inspired by Subtitle Edit's `Utilities.AutoBreakLine`, enhanced with:
//! - Linguistic break scoring for both Latin (English) and Persian (Farsi) conjunctions
//! - Punctuation boundary preference (`,`, `،`, `.`, `?`, `؟`, `;`, `؛`, `:`, `—`)
//! - Strict protection of HTML/ASS tags (never splits inside `<i>` or `{\an8}`)
//! - Visual width counting ignoring ZWNJ, BiDi marks, and combining diacritics

use crate::rtl::visible_char_count;

/// Configuration for [`auto_break_line`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BreakOptions {
    /// Maximum visible characters per line (default: 42 — Netflix standard).
    pub max_line_length: usize,
    /// Minimum visual balance threshold before wrapping single line (default: 42).
    pub single_line_max: usize,
    /// Preserve explicit dialogue lines (`- ...`) without re-merging them.
    pub preserve_dialogue: bool,
}

impl Default for BreakOptions {
    fn default() -> Self {
        Self {
            max_line_length: 42,
            single_line_max: 42,
            preserve_dialogue: true,
        }
    }
}

/// Breaks `text` into up to two balanced lines using linguistic and visual scoring.
pub fn auto_break_line(text: &str, opts: &BreakOptions) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    // Preserve explicit dialogue cues (`- line1\n- line2`), ignoring leading BiDi controls.
    if opts.preserve_dialogue && trimmed.contains('\n') {
        let lines: Vec<&str> = trimmed.lines().map(str::trim).collect();
        if lines.len() == 2
            && lines.iter().any(|l| {
                let vis = l.trim_start_matches(|c: char| {
                    c.is_whitespace() || crate::rtl::is_bidi_control(c)
                });
                vis.starts_with('-') || vis.starts_with('–') || vis.starts_with('—')
            })
        {
            return trimmed.to_string();
        }
    }

    // Unwrap existing breaks into a single candidate line (collapsing whitespace).
    let flat = collapse_whitespace(&trimmed.replace('\n', " "));
    let visible_len = visible_char_count(&crate::richtext::strip_tags(&flat));
    if visible_len <= opts.single_line_max {
        return flat;
    }

    // Collect tag-safe space break candidates.
    let candidates = find_safe_space_breaks(&flat);
    if candidates.is_empty() {
        return flat;
    }

    let mut best_pos = None;
    let mut best_score = f64::INFINITY;

    for pos in candidates {
        let left = flat[..pos].trim_end();
        let right = flat[pos..].trim_start();
        let l_vis = visible_char_count(&crate::richtext::strip_tags(left));
        let r_vis = visible_char_count(&crate::richtext::strip_tags(right));
        if l_vis == 0 || r_vis == 0 {
            continue;
        }

        // Balance penalty (slight bottom-heavy pyramid preference like Netflix).
        let diff = (l_vis as f64 - r_vis as f64).abs();
        let mut score = diff;
        if l_vis > r_vis + 2 {
            score += 2.0; // slight preference for bottom-heavy
        }

        // Strong penalty if either half exceeds max_line_length.
        if l_vis > opts.max_line_length {
            score += (l_vis - opts.max_line_length) as f64 * 12.0;
        }
        if r_vis > opts.max_line_length {
            score += (r_vis - opts.max_line_length) as f64 * 12.0;
        }

        // Linguistic bonuses.
        let left_plain = crate::richtext::strip_tags(left);
        let right_plain = crate::richtext::strip_tags(right);
        if ends_with_strong_punct(&left_plain) {
            score -= 14.0;
        } else if ends_with_soft_punct(&left_plain) {
            score -= 9.0;
        }

        let first_right = right_plain
            .split_whitespace()
            .next()
            .unwrap_or("")
            .trim_matches(|c: char| !c.is_alphabetic());
        if is_break_before_word(first_right) {
            score -= 11.0;
        }
        if is_bad_break_before_word(first_right) {
            score += 10.0;
        }

        let last_left = left_plain
            .split_whitespace()
            .last()
            .unwrap_or("")
            .trim_matches(|c: char| !c.is_alphabetic());
        if is_bad_break_after_word(last_left) {
            score += 10.0;
        }

        if score < best_score {
            best_score = score;
            best_pos = Some(pos);
        }
    }

    if let Some(pos) = best_pos {
        let left = flat[..pos].trim_end();
        let right = flat[pos..].trim_start();
        format!("{left}\n{right}")
    } else {
        flat
    }
}

/// Returns byte offsets of spaces that are outside `<...>` and `{...}` tags.
fn find_safe_space_breaks(s: &str) -> Vec<usize> {
    let mut positions = Vec::new();
    let mut in_angle = false;
    let mut in_brace = false;
    for (idx, ch) in s.char_indices() {
        match ch {
            '<' => in_angle = true,
            '>' => in_angle = false,
            '{' => in_brace = true,
            '}' => in_brace = false,
            ' ' if !in_angle && !in_brace => positions.push(idx),
            _ => {}
        }
    }
    positions
}

fn collapse_whitespace(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_space = false;
    for ch in s.chars() {
        if ch.is_whitespace() {
            if !prev_space && !out.is_empty() {
                out.push(' ');
            }
            prev_space = true;
        } else {
            out.push(ch);
            prev_space = false;
        }
    }
    out.trim_end().to_string()
}

fn ends_with_strong_punct(s: &str) -> bool {
    let last = s.trim_end().chars().last();
    matches!(
        last,
        Some('.') | Some('?') | Some('؟') | Some('!') | Some(':') | Some(';') | Some('؛')
    )
}

fn ends_with_soft_punct(s: &str) -> bool {
    let last = s.trim_end().chars().last();
    matches!(last, Some(',') | Some('،') | Some('—') | Some('–') | Some('…'))
}

fn is_break_before_word(word: &str) -> bool {
    let lower = word.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        // English conjunctions / prepositions / relative pronouns
        "and"
            | "or"
            | "but"
            | "so"
            | "yet"
            | "because"
            | "although"
            | "though"
            | "while"
            | "when"
            | "where"
            | "if"
            | "unless"
            | "until"
            | "that"
            | "which"
            | "who"
            | "with"
            | "without"
            | "from"
            | "into"
            | "about"
            | "before"
            | "after"
            // Persian (Farsi) conjunctions
            | "و"
            | "که"
            | "اما"
            | "ولی"
            | "اگر"
            | "چون"
            | "تا"
            | "یا"
            | "بلکه"
            | "زیرا"
            | "وقتی"
            | "چرا"
            | "با"
            | "بدون"
            | "برای"
    )
}

fn is_bad_break_before_word(word: &str) -> bool {
    matches!(
        word,
        // Persian auxiliary/enclitic verbs that should stay attached to their predicate
        "است" | "هست" | "نیست" | "بود" | "شد" | "شود" | "شده" | "باش" | "باشد" | "بودند" | "شدند" | "هستند" | "نیستند"
    )
}

fn is_bad_break_after_word(word: &str) -> bool {
    let lower = word.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "a" | "an" | "the" | "to" | "of" | "in" | "on" | "at" | "my" | "your" | "his" | "her" | "our"
            | "their" | "no" | "not"
            // Persian prefixes/articles that should not dangle at line end
            | "در" | "به" | "از" | "با" | "بی" | "بر" | "تا" | "را" | "این" | "آن" | "یک" | "هم"
    )
}
