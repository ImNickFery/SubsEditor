//! Professional editing tools inspired by `SubtitleEdit/src/libse/Forms/`.
//!
//! Includes:
//! - [`split_long_lines`] (`SplitLongLinesHelper`) — splits overly long cues into
//!   multiple properly timed cues on sentence/clause/word boundaries.
//! - [`move_word_up`] / [`move_word_down`] (`MoveWordUpDown`) — transfers one word
//!   between line 1 and line 2 cleanly.
//! - [`remove_interjections`] (`RemoveInterjection`) — removes standalone filler words.
//! - [`merge_same_text`] (`MergeLinesSameTextUtils`) — merges consecutive identical cues
//!   (ideal for YouTube roll-up captions).
//! - [`resample_ass_resolution`] (**ASSA Resampler**) — scales `PlayResX/Y`, style font
//!   sizes, outline/shadow, margins, and inline `\pos(x,y)` / `\fs<n>` tags.
//! - [`beautify_timecodes`] (`TimeCodesBeautifier`) — snaps cue edges to shot changes
//!   and quantizes to exact frame boundaries.

use crate::model::{Cue, Subtitle};
use crate::time::{FrameRate, Timestamp};

/// Splits any cue exceeding `max_line_len * max_lines` visible characters (or having
/// too many lines) into multiple cues with proportionally apportioned timestamps.
///
/// Returns the total number of new cues created.
pub fn split_long_lines(
    sub: &mut Subtitle,
    max_line_len: usize,
    max_lines: usize,
    min_gap_ms: i64,
) -> usize {
    let max_total = max_line_len.saturating_mul(max_lines.max(1));
    let min_gap = Timestamp::from_millis(min_gap_ms);
    let mut out: Vec<Cue> = Vec::with_capacity(sub.cues.len());
    let mut added = 0usize;

    let original = std::mem::take(&mut sub.cues);
    for cue in original {
        let plain = cue.plain_text();
        let flat = plain.replace('\n', " ");
        let vis_len = crate::rtl::visible_char_count(&flat);
        if vis_len <= max_total && cue.line_count() <= max_lines {
            out.push(cue);
            continue;
        }

        // Partition words into balanced chunks each fitting within `max_total`.
        let words: Vec<&str> = flat.split_whitespace().collect();
        if words.len() < 2 {
            out.push(cue);
            continue;
        }

        let num_parts = (vis_len.div_ceil(max_total.max(1))).max(2);
        let target_chunk = vis_len.div_ceil(num_parts);
        let mut chunks: Vec<String> = Vec::new();
        let mut cur = String::new();
        for w in words {
            let cur_len = crate::rtl::visible_char_count(&cur);
            let w_len = crate::rtl::visible_char_count(w);
            if !cur.is_empty() && cur_len + 1 + w_len > target_chunk && chunks.len() + 1 < num_parts {
                chunks.push(std::mem::take(&mut cur));
            }
            if !cur.is_empty() {
                cur.push(' ');
            }
            cur.push_str(w);
        }
        if !cur.is_empty() {
            chunks.push(cur);
        }

        if chunks.len() <= 1 {
            out.push(cue);
            continue;
        }

        let weights: Vec<i128> = chunks
            .iter()
            .map(|c| crate::rtl::visible_char_count(c).max(1) as i128)
            .collect();
        let total_w: i128 = weights.iter().sum();
        let total_dur = cue.duration().as_micros().max(0) as i128;

        let mut cursor = cue.start;
        let last_idx = chunks.len() - 1;
        for (ci, chunk_text) in chunks.into_iter().enumerate() {
            let end = if ci == last_idx {
                cue.end
            } else {
                let slice_us = (total_dur * weights[ci] / total_w) as i64;
                let raw_end = cursor + Timestamp::from_micros(slice_us);
                (raw_end - min_gap).max(cursor + Timestamp::from_millis(100)).min(cue.end)
            };
            let id = if ci == 0 { cue.id } else { sub.alloc_id() };
            let wrapped = crate::autobreak::auto_break_line(
                &chunk_text,
                &crate::autobreak::BreakOptions {
                    max_line_length: max_line_len,
                    single_line_max: max_line_len,
                    preserve_dialogue: true,
                },
            );
            out.push(Cue {
                id,
                start: cursor,
                end,
                text: wrapped,
                ..cue.clone()
            });
            cursor = (end + min_gap).min(cue.end);
            if ci > 0 {
                added += 1;
            }
        }
    }

    sub.cues = out;
    sub.renumber();
    added
}

/// Moves the **last word of line 1** down to the start of line 2 (Subtitle Edit `MoveWordDown`).
pub fn move_word_down(text: &str) -> String {
    let Some((l1, l2)) = text.split_once('\n') else {
        return text.to_string();
    };
    let mut w1: Vec<&str> = l1.split_whitespace().collect();
    if w1.is_empty() {
        return text.to_string();
    }
    let moved = w1.pop().unwrap();
    let new_l1 = w1.join(" ");
    let new_l2 = if l2.trim().is_empty() {
        moved.to_string()
    } else {
        format!("{moved} {}", l2.trim_start())
    };
    if new_l1.is_empty() {
        new_l2
    } else {
        format!("{new_l1}\n{new_l2}")
    }
}

/// Moves the **first word of line 2** up to the end of line 1 (Subtitle Edit `MoveWordUp`).
pub fn move_word_up(text: &str) -> String {
    let Some((l1, l2)) = text.split_once('\n') else {
        return text.to_string();
    };
    let mut w2: Vec<&str> = l2.split_whitespace().collect();
    if w2.is_empty() {
        return text.to_string();
    }
    let moved = w2.remove(0);
    let new_l1 = if l1.trim().is_empty() {
        moved.to_string()
    } else {
        format!("{} {moved}", l1.trim_end())
    };
    let new_l2 = w2.join(" ");
    if new_l2.is_empty() {
        new_l1
    } else {
        format!("{new_l1}\n{new_l2}")
    }
}

/// Default English filler interjections removed by [`remove_interjections`].
pub const DEFAULT_INTERJECTIONS: &[&str] = &[
    "uh", "um", "er", "erm", "hmm", "hm", "uh-huh", "mm-hmm", "ahh", "oh", "ah",
];

/// Removes standalone filler interjections (case-insensitive) from cues, dropping
/// cues that become completely empty. Returns the number of modified/removed cues.
pub fn remove_interjections(sub: &mut Subtitle, interjections: &[&str]) -> usize {
    let list: Vec<String> = interjections
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .collect();
    let mut changed = 0usize;
    let mut kept = Vec::with_capacity(sub.cues.len());

    for mut cue in sub.cues.drain(..) {
        let mut new_lines = Vec::new();
        let mut cue_changed = false;
        for line in cue.text.split('\n') {
            let words: Vec<&str> = line.split_whitespace().collect();
            let filtered: Vec<&str> = words
                .into_iter()
                .filter(|w| {
                    let clean = w
                        .trim_matches(|c: char| !c.is_alphabetic() && c != '-')
                        .to_ascii_lowercase();
                    if list.contains(&clean) {
                        cue_changed = true;
                        false
                    } else {
                        true
                    }
                })
                .collect();
            let joined = filtered.join(" ");
            let trimmed = joined.trim_matches(|c: char| c == ' ' || c == ',' || c == '-').trim();
            if !trimmed.is_empty() {
                new_lines.push(trimmed.to_string());
            } else if !line.trim().is_empty() {
                cue_changed = true;
            }
        }
        if cue_changed {
            changed += 1;
        }
        if !new_lines.is_empty() {
            cue.text = new_lines.join("\n");
            kept.push(cue);
        }
    }

    sub.cues = kept;
    sub.renumber();
    changed
}

/// Merges consecutive cues whose visible text is identical (e.g. YouTube roll-up captions)
/// when separated by at most `max_gap_ms`. Returns the number of merged cues.
pub fn merge_same_text(sub: &mut Subtitle, max_gap_ms: i64) -> usize {
    if sub.cues.len() < 2 {
        return 0;
    }
    let max_gap = Timestamp::from_millis(max_gap_ms);
    let mut out: Vec<Cue> = Vec::with_capacity(sub.cues.len());
    let mut merged = 0usize;

    let original = std::mem::take(&mut sub.cues);
    for cue in original {
        if let Some(prev) = out.last_mut()
            && prev.plain_text().trim() == cue.plain_text().trim()
            && !prev.plain_text().trim().is_empty()
            && (cue.start - prev.end) <= max_gap
        {
            prev.end = prev.end.max(cue.end);
            merged += 1;
        } else {
            out.push(cue);
        }
    }
    sub.cues = out;
    sub.renumber();
    merged
}

/// Rescales an ASS/SSA subtitle document from its current `PlayResX`/`PlayResY`
/// (defaulting to `1920x1080`) to `(target_w, target_h)`.
///
/// Updates metadata, style font size / outline / shadow / margins, cue margins,
/// and inline `\pos(x,y)` and `\fs<n>` override tags.
pub fn resample_ass_resolution(sub: &mut Subtitle, target_w: u32, target_h: u32) {
    let src_w = sub
        .metadata
        .get("PlayResX")
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|&v| v > 0.0)
        .unwrap_or(1920.0);
    let src_h = sub
        .metadata
        .get("PlayResY")
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|&v| v > 0.0)
        .unwrap_or(1080.0);

    let sx = target_w as f64 / src_w;
    let sy = target_h as f64 / src_h;

    for st in &mut sub.styles {
        st.font_size = ((st.font_size as f64) * sy).round().max(1.0) as i32;
        st.outline_x10 = ((st.outline_x10 as f64) * sy).round() as i32;
        st.shadow_x10 = ((st.shadow_x10 as f64) * sy).round() as i32;
        st.margin_l = ((st.margin_l as f64) * sx).round() as i32;
        st.margin_r = ((st.margin_r as f64) * sx).round() as i32;
        st.margin_v = ((st.margin_v as f64) * sy).round() as i32;
    }

    for cue in &mut sub.cues {
        cue.margin_l = ((cue.margin_l as f64) * sx).round() as i32;
        cue.margin_r = ((cue.margin_r as f64) * sx).round() as i32;
        cue.margin_v = ((cue.margin_v as f64) * sy).round() as i32;
        if cue.text.contains("{\\") {
            cue.text = resample_inline_ass_tags(&cue.text, sx, sy);
        }
    }

    sub.metadata.insert("PlayResX".into(), target_w.to_string());
    sub.metadata.insert("PlayResY".into(), target_h.to_string());
}

fn resample_inline_ass_tags(text: &str, sx: f64, sy: f64) -> String {
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    let bytes = text.as_bytes();
    while i < bytes.len() {
        if bytes[i] == b'{'
            && let Some(rel_end) = text[i..].find('}')
        {
            let tag = &text[i + 1..i + rel_end];
            if tag.starts_with('\\') {
                let mut rebuilt = String::with_capacity(tag.len());
                for part in tag.split('\\') {
                    if part.is_empty() {
                        continue;
                    }
                    rebuilt.push('\\');
                    if let Some(inner) = part.strip_prefix("pos(").and_then(|r| r.strip_suffix(')'))
                        && let Some((xs, ys)) = inner.split_once(',')
                        && let (Ok(x), Ok(y)) = (xs.trim().parse::<f64>(), ys.trim().parse::<f64>())
                    {
                        rebuilt.push_str(&format!("pos({:.0},{:.0})", x * sx, y * sy));
                    } else if let Some(fs_s) = part.strip_prefix("fs")
                        && let Ok(fs) = fs_s.parse::<f64>()
                    {
                        rebuilt.push_str(&format!("fs{:.0}", (fs * sy).max(1.0)));
                    } else {
                        rebuilt.push_str(part);
                    }
                }
                out.push('{');
                out.push_str(&rebuilt);
                out.push('}');
                i += rel_end + 1;
                continue;
            }
        }
        let ch = text[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Snaps cue start/end times to nearby video shot changes and quantizes every edge
/// onto the exact `fps` frame grid (Subtitle Edit `TimeCodesBeautifier`).
///
/// Returns the number of cues modified.
pub fn beautify_timecodes(
    sub: &mut Subtitle,
    fps: FrameRate,
    shot_changes: &[Timestamp],
    snap_threshold_ms: i64,
    min_gap_ms: i64,
) -> usize {
    let before: Vec<(Timestamp, Timestamp)> = sub.cues.iter().map(|c| (c.start, c.end)).collect();

    if !shot_changes.is_empty() {
        crate::sync::snap_to_shot_changes(
            sub,
            shot_changes,
            Timestamp::from_millis(snap_threshold_ms),
            Timestamp::from_millis(min_gap_ms),
        );
    }

    for cue in &mut sub.cues {
        cue.start = Timestamp::from_frame(cue.start.to_frame(fps), fps);
        let quantized_end = Timestamp::from_frame(cue.end.to_frame(fps), fps);
        cue.end = quantized_end.max(cue.start + Timestamp::from_frame(1, fps));
    }

    sub.cues
        .iter()
        .zip(before)
        .filter(|(c, (bs, be))| c.start != *bs || c.end != *be)
        .count()
}
