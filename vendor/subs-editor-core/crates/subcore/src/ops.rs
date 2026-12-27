//! Cue editing operations: split, merge, bilingual dual-track merge, and selection helpers.

use crate::error::{Result, SubError};
use crate::model::{Cue, Subtitle};
use crate::time::Timestamp;

/// Splits the cue at 0-based `index` into two cues at a smart midpoint.
///
/// If the cue has multiple lines, splits between lines; otherwise splits near
/// the middle word boundary and apportions duration proportionally by visible length.
pub fn split_cue(sub: &mut Subtitle, index: usize) -> Result<()> {
    let Some(cue) = sub.cues.get(index).cloned() else {
        return Err(SubError::InvalidArgument(format!("cue index out of range: {index}")));
    };

    let (mut left_text, mut right_text) = if let Some((a, b)) = cue.text.split_once('\n') {
        (a.trim().to_string(), b.trim().to_string())
    } else {
        let words: Vec<&str> = cue.text.split_whitespace().collect();
        if words.len() < 2 {
            return Err(SubError::InvalidArgument("cannot split single-word cue".into()));
        }
        let mid = words.len() / 2;
        (words[..mid].join(" "), words[mid..].join(" "))
    };

    // Rebalance HTML tags if splitting severed an inline span like `<i>Line 1\nLine 2</i>`.
    if left_text.contains('<') || right_text.contains('<') {
        left_text = crate::richtext::fix_unbalanced_html_tags(&left_text);
        if left_text.starts_with("<i>") && !right_text.contains("<i>") && right_text.contains("</i>") {
            right_text = format!("<i>{right_text}");
        }
        right_text = crate::richtext::fix_unbalanced_html_tags(&right_text);
    }

    let l_len = crate::rtl::visible_char_count(&crate::richtext::strip_tags(&left_text)).max(1) as i128;
    let r_len = crate::rtl::visible_char_count(&crate::richtext::strip_tags(&right_text)).max(1) as i128;
    let dur = cue.duration().as_micros() as i128;
    let split_offset = Timestamp::from_micros((dur * l_len / (l_len + r_len)) as i64);
    let split_time = cue.start + split_offset;

    let id1 = cue.id;
    let id2 = sub.alloc_id();
    let first = Cue {
        id: id1,
        end: split_time,
        text: left_text,
        ..cue.clone()
    };
    let second = Cue {
        id: id2,
        start: split_time,
        text: right_text,
        ..cue
    };

    sub.cues.splice(index..=index, [first, second]);
    sub.renumber();
    Ok(())
}

/// Merges two adjacent cues `index` and `index + 1` into one.
pub fn merge_cues(sub: &mut Subtitle, index: usize, as_dialogue: bool) -> Result<()> {
    if index.saturating_add(1) >= sub.cues.len() {
        return Err(SubError::InvalidArgument(format!("cannot merge cue at index {index}")));
    }
    let second = sub.cues.remove(index + 1);
    let first = &mut sub.cues[index];
    first.end = first.end.max(second.end);
    if as_dialogue {
        let t1 = if first.text.trim_start().starts_with('-') {
            first.text.clone()
        } else {
            format!("- {}", first.text.trim())
        };
        let t2 = if second.text.trim_start().starts_with('-') {
            second.text
        } else {
            format!("- {}", second.text.trim())
        };
        first.text = format!("{t1}\n{t2}");
    } else {
        first.text = format!("{}\n{}", first.text.trim_end(), second.text.trim_start());
    }
    sub.renumber();
    Ok(())
}

/// Merges a primary subtitle track and a secondary subtitle track into a bilingual
/// (dual-language) subtitle by pairing cues with maximum time overlap.
///
/// Optionally colors the secondary track using HTML `<font color="...">` markup.
pub fn merge_bilingual(
    primary: &Subtitle,
    secondary: &Subtitle,
    secondary_color: Option<&str>,
    tolerance: Timestamp,
) -> Subtitle {
    let mut out = Subtitle::new();
    let mut used = vec![false; secondary.cues.len()];

    for p in &primary.cues {
        let mut best_match: Option<(usize, i64)> = None;
        for (j, s) in secondary.cues.iter().enumerate() {
            if used[j] {
                continue;
            }
            let overlap_start = p.start.max(s.start);
            let overlap_end = p.end.min(s.end);
            let overlap = (overlap_end - overlap_start).as_micros();
            if overlap > 0 {
                if best_match.is_none_or(|(_, bo)| overlap > bo) {
                    best_match = Some((j, overlap));
                }
            } else if (p.start - s.start).as_micros().abs() <= tolerance.as_micros() {
                let closeness = -((p.start - s.start).as_micros().abs());
                if best_match.is_none_or(|(_, bo)| bo <= 0 && closeness > bo) {
                    best_match = Some((j, closeness));
                }
            }
        }

        let text = if let Some((j, _)) = best_match {
            used[j] = true;
            let sec_text = secondary.cues[j].text.trim();
            let styled = if let Some(color) = secondary_color {
                format!("<font color=\"{color}\">{sec_text}</font>")
            } else {
                sec_text.to_string()
            };
            format!("{}\n{styled}", p.text.trim())
        } else {
            p.text.clone()
        };

        out.push_cue(p.start, p.end, text);
    }

    // Include unmatched secondary cues in chronological order.
    for (j, s) in secondary.cues.iter().enumerate() {
        if !used[j] {
            let styled = if let Some(color) = secondary_color {
                format!("<font color=\"{color}\">{}</font>", s.text.trim())
            } else {
                s.text.clone()
            };
            out.push_cue(s.start, s.end, styled);
        }
    }

    out.sort_by_time();
    out
}

/// Removes cues whose visible text matches `predicate` and renumbers.
pub fn retain_cues<F>(sub: &mut Subtitle, predicate: F) -> usize
where
    F: FnMut(&Cue) -> bool,
{
    let before = sub.cues.len();
    sub.cues.retain(predicate);
    sub.renumber();
    before - sub.cues.len()
}
