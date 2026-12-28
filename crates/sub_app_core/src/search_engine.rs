//! Unicode- and tag-aware Search, Replace & Regex engine with live Before/After diff previews.

use regex::RegexBuilder;
use std::collections::BTreeSet;
use subcore::model::Subtitle;
use subcore::search::{SearchOptions, find_all};

/// User query & flags for Search and Replace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchQuery {
    /// Text or regex pattern to find.
    pub pattern: String,
    /// Replacement string (supports `$1`, `$2`, ... in regex mode).
    pub replacement: String,
    /// Interpret `pattern` as a Unicode regular expression.
    pub use_regex: bool,
    /// Match exact letter case.
    pub case_sensitive: bool,
    /// Require word boundaries around matches.
    pub whole_word: bool,
    /// Skip matches inside `<...>` HTML or `{...}` ASS tags.
    pub ignore_tags: bool,
}

impl Default for SearchQuery {
    fn default() -> Self {
        Self {
            pattern: String::new(),
            replacement: String::new(),
            use_regex: false,
            case_sensitive: false,
            whole_word: false,
            ignore_tags: true,
        }
    }
}

/// One matching cue with live Before/After replacement preview.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchHit {
    /// Stable cue ID.
    pub cue_id: u64,
    /// 1-based cue display number.
    pub cue_number: usize,
    /// Cue start time in milliseconds.
    pub start_ms: i64,
    /// Number of matches inside this cue.
    pub match_count: usize,
    /// Original cue text.
    pub before_text: String,
    /// Resulting cue text if replacement is applied.
    pub after_text: String,
}

/// Summary of a search pass across a [`Subtitle`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchReport {
    /// Per-cue hits in document order.
    pub hits: Vec<SearchHit>,
    /// Total number of individual matches across all cues.
    pub total_matches: usize,
}

fn build_tag_mask(text: &str) -> Vec<bool> {
    let mut mask = vec![false; text.len()];
    let mut in_angle = false;
    let mut in_brace = false;
    for (idx, b) in text.bytes().enumerate() {
        if b == b'<' {
            in_angle = true;
        } else if b == b'{' {
            in_brace = true;
        }
        if in_angle || in_brace {
            mask[idx] = true;
        }
        if b == b'>' {
            in_angle = false;
        } else if b == b'}' {
            in_brace = false;
        }
    }
    mask
}

fn compile_regex(query: &SearchQuery) -> Result<regex::Regex, String> {
    let raw = if query.whole_word {
        format!(r"\b(?:{})\b", query.pattern)
    } else {
        query.pattern.clone()
    };
    RegexBuilder::new(&raw)
        .case_insensitive(!query.case_sensitive)
        .multi_line(true)
        .build()
        .map_err(|e| format!("Invalid regex: {e}"))
}

fn apply_regex_to_text(
    text: &str,
    re: &regex::Regex,
    replacement: &str,
    ignore_tags: bool,
) -> (usize, String) {
    let tag_mask = if ignore_tags {
        build_tag_mask(text)
    } else {
        Vec::new()
    };
    let mut out = String::with_capacity(text.len());
    let mut last = 0usize;
    let mut count = 0usize;

    for caps in re.captures_iter(text) {
        let Some(m) = caps.get(0) else {
            continue;
        };
        let s = m.start();
        let e = m.end();
        if ignore_tags
            && s < tag_mask.len()
            && (tag_mask[s] || (e > s && tag_mask[e.saturating_sub(1)]))
        {
            continue;
        }
        out.push_str(&text[last..s]);
        let mut expanded = String::new();
        caps.expand(replacement, &mut expanded);
        out.push_str(&expanded);
        last = e;
        count += 1;
    }
    out.push_str(&text[last..]);
    (count, out)
}

/// Runs a non-destructive search across `sub`, returning per-cue hits and live Before/After previews.
pub fn preview_search(sub: &Subtitle, query: &SearchQuery) -> Result<SearchReport, String> {
    if query.pattern.is_empty() {
        return Ok(SearchReport {
            hits: Vec::new(),
            total_matches: 0,
        });
    }

    let mut hits = Vec::new();
    let mut total_matches = 0usize;

    if query.use_regex {
        let re = compile_regex(query)?;
        for (idx, cue) in sub.cues.iter().enumerate() {
            let (cnt, after) =
                apply_regex_to_text(&cue.text, &re, &query.replacement, query.ignore_tags);
            if cnt > 0 {
                total_matches += cnt;
                hits.push(SearchHit {
                    cue_id: cue.id,
                    cue_number: idx + 1,
                    start_ms: cue.start.as_millis_rounded(),
                    match_count: cnt,
                    before_text: cue.text.clone(),
                    after_text: after,
                });
            }
        }
    } else {
        let opts = SearchOptions {
            case_sensitive: query.case_sensitive,
            whole_word: query.whole_word,
            ignore_tags: query.ignore_tags,
        };
        let matches = find_all(sub, &query.pattern, &opts);
        let mut by_cue: std::collections::BTreeMap<usize, Vec<(usize, usize)>> =
            std::collections::BTreeMap::new();
        for m in matches {
            by_cue
                .entry(m.cue_index)
                .or_default()
                .push((m.byte_start, m.byte_end));
        }
        for (idx, spans) in by_cue {
            let Some(cue) = sub.cues.get(idx) else {
                continue;
            };
            let cnt = spans.len();
            let mut rebuilt = String::with_capacity(cue.text.len());
            let mut cursor = 0usize;
            for (s, e) in spans {
                rebuilt.push_str(&cue.text[cursor..s]);
                rebuilt.push_str(&query.replacement);
                cursor = e;
            }
            rebuilt.push_str(&cue.text[cursor..]);
            total_matches += cnt;
            hits.push(SearchHit {
                cue_id: cue.id,
                cue_number: idx + 1,
                start_ms: cue.start.as_millis_rounded(),
                match_count: cnt,
                before_text: cue.text.clone(),
                after_text: rebuilt,
            });
        }
    }

    Ok(SearchReport {
        hits,
        total_matches,
    })
}

/// Applies replacement across `sub`, skipping any cue IDs in `excluded_cue_ids`.
/// Returns `(occurrences_replaced, cues_modified)`.
pub fn execute_replace_selected(
    sub: &mut Subtitle,
    query: &SearchQuery,
    excluded_cue_ids: &BTreeSet<u64>,
) -> Result<(usize, usize), String> {
    let report = preview_search(sub, query)?;
    if report.hits.is_empty() {
        return Ok((0, 0));
    }
    let mut cues_changed = 0usize;
    let mut total = 0usize;
    for hit in report.hits {
        if excluded_cue_ids.contains(&hit.cue_id) {
            continue;
        }
        if let Some(cue) = sub.cues.iter_mut().find(|c| c.id == hit.cue_id)
            && cue.text != hit.after_text
        {
            cue.text = hit.after_text;
            cues_changed += 1;
            total += hit.match_count;
        }
    }
    Ok((total, cues_changed))
}

/// Applies replacement across all matching cues in `sub`, returning `(occurrences_replaced, cues_modified)`.
pub fn execute_replace_all(sub: &mut Subtitle, query: &SearchQuery) -> Result<(usize, usize), String> {
    let empty = BTreeSet::new();
    execute_replace_selected(sub, query, &empty)
}

#[cfg(test)]
mod tests {
    use super::*;
    use subcore::time::Timestamp;

    #[test]
    fn literal_search_ignores_tags_and_replaces() {
        let mut sub = Subtitle::new();
        sub.push_cue(
            Timestamp::from_millis(0),
            Timestamp::from_millis(2000),
            "<i>Hello</i> world",
        );
        let q = SearchQuery {
            pattern: "i".into(),
            replacement: "I".into(),
            use_regex: false,
            case_sensitive: false,
            whole_word: false,
            ignore_tags: true,
        };
        let rep = preview_search(&sub, &q).unwrap();
        assert_eq!(rep.total_matches, 0);

        let q2 = SearchQuery {
            pattern: "hello".into(),
            replacement: "Hi".into(),
            ..q
        };
        let (occ, cues) = execute_replace_all(&mut sub, &q2).unwrap();
        assert_eq!((occ, cues), (1, 1));
        assert_eq!(sub.cues[0].text, "<i>Hi</i> world");
    }

    #[test]
    fn regex_capture_groups_and_persian_zwnj() {
        let mut sub = Subtitle::new();
        sub.push_cue(
            Timestamp::from_millis(1000),
            Timestamp::from_millis(3000),
            "[Music] من می روم و می آیم",
        );
        let q_sdh = SearchQuery {
            pattern: r"\[[^\]]*\]\s*".into(),
            replacement: String::new(),
            use_regex: true,
            case_sensitive: false,
            whole_word: false,
            ignore_tags: true,
        };
        let (occ, _) = execute_replace_all(&mut sub, &q_sdh).unwrap();
        assert_eq!(occ, 1);
        assert_eq!(sub.cues[0].text, "من می روم و می آیم");

        let q_zwnj = SearchQuery {
            pattern: r"می (\S+)".into(),
            replacement: "می\u{200C}$1".into(),
            use_regex: true,
            case_sensitive: false,
            whole_word: false,
            ignore_tags: true,
        };
        let (occ2, _) = execute_replace_all(&mut sub, &q_zwnj).unwrap();
        assert_eq!(occ2, 2);
        assert_eq!(sub.cues[0].text, "من می‌روم و می‌آیم");
    }

    #[test]
    fn selective_replace_skips_excluded_cues() {
        let mut sub = Subtitle::new();
        let id1 = sub.push_cue(Timestamp::from_millis(0), Timestamp::from_millis(1000), "ایت‌ها و سومانا");
        let id2 = sub.push_cue(Timestamp::from_millis(1000), Timestamp::from_millis(2000), "خط ایت‌ها");
        let q = SearchQuery {
            pattern: "ایت‌ها".into(),
            replacement: "او".into(),
            use_regex: false,
            case_sensitive: false,
            whole_word: false,
            ignore_tags: true,
        };
        let mut excluded = BTreeSet::new();
        excluded.insert(id1);
        let (occ, cues) = execute_replace_selected(&mut sub, &q, &excluded).unwrap();
        assert_eq!((occ, cues), (1, 1));
        assert_eq!(sub.cues.iter().find(|c| c.id == id1).unwrap().text, "ایت‌ها و سومانا");
        assert_eq!(sub.cues.iter().find(|c| c.id == id2).unwrap().text, "خط او");
    }

    #[test]
    fn invalid_regex_returns_error() {
        let sub = Subtitle::new();
        let q = SearchQuery {
            pattern: "(unclosed".into(),
            use_regex: true,
            ..Default::default()
        };
        assert!(preview_search(&sub, &q).is_err());
    }
}
