//! Roll-up caption re-chunking, duplicate/incremental line merging, smart short-line
//! merging, and plain-text auto-import into timed subtitles — inspired by Subtitle Edit
//! (`MergeLinesSameTextUtils`, `MergeShortLinesUtils`, and `ImportPlainText`).

use crate::model::{Cue, Subtitle};
use crate::richtext::strip_tags;
use crate::time::Timestamp;

/// Re-chunks rolling/scroll-up live captions (e.g., broadcast CEA-608 Roll-Up or YouTube
/// auto-captions where each cue drops the top line and appends a new bottom line) into
/// clean, non-overlapping 2-line cues with exact arrival/departure timing.
///
/// Purely incremental sequences that never drop a top line (`"A"` → `"A\nB"`) are left
/// unchanged for [`merge_lines_same_text`].
pub fn merge_roll_up_captions(sub: &Subtitle, max_gap_ms: i64) -> Subtitle {
    merge_roll_up_captions_with_max_lines(sub, max_gap_ms, 2)
}

/// Same as [`merge_roll_up_captions`], with configurable `max_lines` per output cue.
pub fn merge_roll_up_captions_with_max_lines(
    sub: &Subtitle,
    max_gap_ms: i64,
    max_lines: usize,
) -> Subtitle {
    let max_lines = max_lines.max(1);
    let max_gap_us = max_gap_ms.max(0).saturating_mul(1_000);

    let mut out = sub.clone();
    out.cues.clear();

    let n = sub.cues.len();
    let mut i = 0usize;

    while i < n {
        let first_lines = non_empty_lines(&sub.cues[i].text);
        if first_lines.is_empty() {
            out.cues.push(sub.cues[i].clone());
            i += 1;
            continue;
        }

        // Try extending a roll-up chain starting at `i`.
        #[derive(Clone)]
        struct LogicalLine {
            text: String,
            arrived_at: Timestamp,
            dropped_at: Option<Timestamp>,
        }

        let mut logical: Vec<LogicalLine> = first_lines
            .iter()
            .map(|l| LogicalLine {
                text: l.clone(),
                arrived_at: sub.cues[i].start,
                dropped_at: None,
            })
            .collect();
        let mut active_start_idx = 0usize; // index in `logical` corresponding to prev_lines[0]
        let mut prev_lines = first_lines;
        let mut had_roll_drop = false;
        let mut j = i + 1;

        while j < n {
            let gap = sub.cues[j].start.as_micros() - sub.cues[j - 1].end.as_micros();
            if gap > max_gap_us {
                break;
            }
            let next_lines = non_empty_lines(&sub.cues[j].text);
            if next_lines.is_empty() {
                break;
            }

            // Find overlap where `prev_lines[drop..]` equals a prefix of `next_lines`.
            let mut found_drop: Option<usize> = None;
            for drop in 0..prev_lines.len() {
                let overlap_len = prev_lines.len() - drop;
                if overlap_len <= next_lines.len()
                    && prev_lines[drop..]
                        .iter()
                        .zip(&next_lines[..overlap_len])
                        .all(|(a, b)| a == b)
                {
                    // Must either drop a line (drop > 0) or strictly grow (next_lines.len() > prev_lines.len()).
                    if drop > 0 || next_lines.len() > prev_lines.len() {
                        found_drop = Some(drop);
                        break;
                    }
                }
            }

            let Some(drop) = found_drop else {
                break;
            };

            if drop > 0 {
                had_roll_drop = true;
                for d in 0..drop {
                    if let Some(entry) = logical.get_mut(active_start_idx + d)
                        && entry.dropped_at.is_none()
                    {
                        entry.dropped_at = Some(sub.cues[j].start);
                    }
                }
                active_start_idx += drop;
            }

            let overlap_len = prev_lines.len() - drop;
            for new_line in &next_lines[overlap_len..] {
                logical.push(LogicalLine {
                    text: new_line.clone(),
                    arrived_at: sub.cues[j].start,
                    dropped_at: None,
                });
            }

            prev_lines = next_lines;
            j += 1;
        }

        if !had_roll_drop || j <= i + 1 {
            // Not a rolling chain — preserve original cue `i` untouched.
            out.cues.push(sub.cues[i].clone());
            i += 1;
            continue;
        }

        let chain_end = sub.cues[j - 1].end;
        let chunks: Vec<&[LogicalLine]> = logical.chunks(max_lines).collect();
        let mut prev_chunk_end = Timestamp::from_micros(i64::MIN);

        for (ci, chunk) in chunks.iter().enumerate() {
            let start = if ci == 0 {
                chunk[0].arrived_at
            } else {
                chunk[0].arrived_at.max(prev_chunk_end)
            };

            let end = if let Some(next_chunk) = chunks.get(ci + 1) {
                let candidate = next_chunk[0].arrived_at;
                if candidate > start {
                    candidate
                } else if let Some(drop_ts) = chunk[0].dropped_at
                    && drop_ts > start
                {
                    drop_ts
                } else if let Some(later) = chunk.iter().skip(1).find(|l| l.arrived_at > start) {
                    later.arrived_at
                } else {
                    chain_end.max(start + Timestamp::from_millis(1))
                }
            } else {
                chain_end.max(start + Timestamp::from_millis(1))
            };

            let text = chunk
                .iter()
                .map(|l| l.text.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            let mut cue = sub.cues[i].clone();
            cue.start = start;
            cue.end = end;
            cue.text = text;
            out.cues.push(cue);
            prev_chunk_end = end;
        }

        i = j;
    }

    out.renumber();
    out
}

/// Merges roll-up chains, identical consecutive cues within `max_gap_ms`, and (when
/// `include_incrementing` is `true`) incrementally built captions (`"A"` → `"A\nB"`).
pub fn merge_lines_same_text(
    sub: &Subtitle,
    max_gap_ms: i64,
    include_incrementing: bool,
) -> Subtitle {
    let rolled = merge_roll_up_captions(sub, max_gap_ms);
    let max_gap_us = max_gap_ms.max(0).saturating_mul(1_000);

    let mut out = rolled.clone();
    out.cues.clear();

    for cue in rolled.cues {
        if let Some(prev) = out.cues.last_mut() {
            let gap = cue.start.as_micros() - prev.end.as_micros();
            if gap <= max_gap_us {
                let prev_norm = normalize_compare_text(&prev.text);
                let cur_norm = normalize_compare_text(&cue.text);
                if prev_norm == cur_norm {
                    prev.end = prev.end.max(cue.end);
                    continue;
                }
                if include_incrementing && is_incremental_extension(&prev.text, &cue.text) {
                    prev.text = cue.text;
                    prev.end = prev.end.max(cue.end);
                    continue;
                }
            }
        }
        out.cues.push(cue);
    }

    out.renumber();
    out
}

/// Returns `true` if `prev` and `next` qualify to be merged into one line under
/// `max_gap_ms`, `max_chars_per_line`, and `only_continuation` (matching Subtitle Edit's
/// `Utilities.QualifiesForMerge`).
pub fn qualifies_for_merge(
    prev: &Cue,
    next: &Cue,
    max_gap_ms: i64,
    max_chars_per_line: usize,
    only_continuation: bool,
) -> bool {
    let gap_us = next.start.as_micros() - prev.end.as_micros();
    let max_gap_us = max_gap_ms.max(0).saturating_mul(1_000);
    if gap_us > max_gap_us {
        return false;
    }

    let prev_plain = strip_tags(&prev.text);
    let next_plain = strip_tags(&next.text);
    let prev_trim = prev_plain.trim();
    let next_trim = next_plain.trim();
    if prev_trim.is_empty() || next_trim.is_empty() {
        return false;
    }

    // Do not merge multi-line or speaker-dialogue cues.
    if prev_trim.contains('\n') || next_trim.contains('\n') {
        return false;
    }
    if prev_trim.starts_with('-') || next_trim.starts_with('-') {
        return false;
    }

    let combined_len = prev_trim.chars().count() + 1 + next_trim.chars().count();
    if combined_len > max_chars_per_line {
        return false;
    }

    if only_continuation {
        // Walk past trailing Unicode combining / tone / vowel marks (e.g. Thai `ไม้โท`,
        // Arabic/Persian harakat, Hebrew niqqud, Latin combining accents) to inspect the
        // trailing base character.
        let Some(last_ch) = prev_trim
            .chars()
            .rev()
            .find(|&c| !is_combining_or_tone_mark(c))
        else {
            return false;
        };
        // Continuation ends with any Unicode letter, Unicode digit/number (incl. fullwidth),
        // or a comma — NOT sentence-ending punctuation (`.`, `?`, `!`, `:`, `؟`, etc.).
        if !(last_ch.is_alphabetic()
            || last_ch.is_numeric()
            || matches!(last_ch, ',' | '،' | '、' | ';' | '؛'))
        {
            return false;
        }
    }

    true
}

#[inline]
const fn is_combining_or_tone_mark(ch: char) -> bool {
    let cp = ch as u32;
    matches!(
        cp,
        0x0300..=0x036F   // Combining Diacritical Marks
        | 0x0483..=0x0489 // Cyrillic combining
        | 0x0591..=0x05C7 // Hebrew points/cantillation
        | 0x064B..=0x065F // Arabic/Persian harakat
        | 0x0670          // Arabic superscript alef
        | 0x06D6..=0x06ED // Quranic marks
        | 0x0900..=0x0903 // Devanagari combining signs
        | 0x093A..=0x094F // Devanagari vowel signs
        | 0x0E31          // Thai mai han-akat
        | 0x0E34..=0x0E3A // Thai upper/lower vowels
        | 0x0E47..=0x0E4E // Thai tone & diacritic marks
        | 0x0EB1          // Lao combining vowel
        | 0x0EB4..=0x0EBC // Lao combining vowels
        | 0x0EC8..=0x0ECD // Lao tone marks
        | 0xFE20..=0xFE2F // Combining Half Marks
    )
}

/// Merges consecutive short single-line cues into longer lines up to `max_chars_per_line`
/// when their temporal gap is `<= max_gap_ms` (exact parity with `MergeShortLinesUtils`).
pub fn merge_short_lines(
    sub: &Subtitle,
    max_gap_ms: i64,
    max_chars_per_line: usize,
    only_continuation: bool,
) -> Subtitle {
    let mut out = sub.clone();
    out.cues.clear();

    for cue in &sub.cues {
        if let Some(prev) = out.cues.last_mut()
            && qualifies_for_merge(prev, cue, max_gap_ms, max_chars_per_line, only_continuation)
        {
            prev.text = format!("{} {}", prev.text.trim_end(), cue.text.trim_start());
            prev.end = prev.end.max(cue.end);
            continue;
        }
        out.cues.push(cue.clone());
    }

    out.renumber();
    out
}

/// How raw plain text is segmented when importing into timed cues.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlainTextSplitMode {
    /// Automatically splits prose into balanced 1–2 line cues at sentence/clause boundaries.
    #[default]
    AutoSplit,
    /// Every non-empty line becomes one cue.
    OneLinePerCue,
    /// Blank-line-separated paragraphs become cues.
    ParagraphPerCue,
}

/// Configuration for [`import_plain_text`].
#[derive(Debug, Clone)]
pub struct PlainTextImportOptions {
    /// Segmentation strategy.
    pub split_mode: PlainTextSplitMode,
    /// Maximum characters per line when `AutoSplit` wraps long prose (default: `42`).
    pub max_chars_per_line: usize,
    /// Maximum lines per cue in `AutoSplit` mode (default: `2`).
    pub max_lines_per_cue: usize,
    /// Target reading speed in characters per second (default: `17.0`).
    pub target_cps: f64,
    /// Minimum cue display duration in milliseconds (default: `1000`).
    pub min_duration_ms: i64,
    /// Maximum cue display duration in milliseconds (default: `6000`).
    pub max_duration_ms: i64,
    /// Gap inserted between consecutive generated cues in milliseconds (default: `80`).
    pub gap_ms: i64,
    /// Starting timestamp for the first cue (default: `0`).
    pub start_offset: Timestamp,
}

impl Default for PlainTextImportOptions {
    fn default() -> Self {
        Self {
            split_mode: PlainTextSplitMode::AutoSplit,
            max_chars_per_line: 42,
            max_lines_per_cue: 2,
            target_cps: 17.0,
            min_duration_ms: 1_000,
            max_duration_ms: 6_000,
            gap_ms: 80,
            start_offset: Timestamp::ZERO,
        }
    }
}

/// Imports un-timed plain text (a script, transcript, or translation) into a timed
/// [`Subtitle`] with CPS-based durations and configurable gaps.
pub fn import_plain_text(text: &str, opts: &PlainTextImportOptions) -> Subtitle {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let raw_blocks: Vec<String> = match opts.split_mode {
        PlainTextSplitMode::OneLinePerCue => normalized
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(String::from)
            .collect(),
        PlainTextSplitMode::ParagraphPerCue => {
            let mut paras = Vec::new();
            let mut cur = Vec::new();
            for line in normalized.lines() {
                if line.trim().is_empty() {
                    if !cur.is_empty() {
                        paras.push(cur.join("\n"));
                        cur.clear();
                    }
                } else {
                    cur.push(line.trim());
                }
            }
            if !cur.is_empty() {
                paras.push(cur.join("\n"));
            }
            paras
        }
        PlainTextSplitMode::AutoSplit => auto_split_prose(
            &normalized,
            opts.max_chars_per_line.max(10),
            opts.max_lines_per_cue.max(1),
        ),
    };

    let cps = if opts.target_cps > 0.5 {
        opts.target_cps
    } else {
        17.0
    };
    let min_ms = opts.min_duration_ms.max(100);
    let max_ms = opts.max_duration_ms.max(min_ms);
    let gap_us = opts.gap_ms.max(0).saturating_mul(1_000);

    let mut sub = Subtitle::new();
    let mut cursor = opts.start_offset;

    for (idx, block) in raw_blocks.into_iter().enumerate() {
        let visible_chars = block.chars().filter(|&c| c != '\n').count().max(1) as f64;
        let ideal_ms = ((visible_chars / cps) * 1000.0).round() as i64;
        let dur_ms = ideal_ms.clamp(min_ms, max_ms);
        let end = cursor + Timestamp::from_millis(dur_ms);
        sub.cues.push(Cue::new(idx + 1, cursor, end, block));
        cursor = end + Timestamp::from_micros(gap_us);
    }

    sub
}

fn auto_split_prose(text: &str, max_cpl: usize, max_lines: usize) -> Vec<String> {
    let max_cue_chars = max_cpl * max_lines;
    let mut out = Vec::new();

    // Split by explicit paragraph/sentence breaks first.
    let mut sentences = Vec::new();
    let mut buf = String::new();
    for line in text.lines() {
        let t = line.trim();
        if t.is_empty() {
            if !buf.trim().is_empty() {
                sentences.push(buf.trim().to_string());
                buf.clear();
            }
            continue;
        }
        if !buf.is_empty() {
            buf.push(' ');
        }
        for ch in t.chars() {
            buf.push(ch);
            if matches!(ch, '.' | '!' | '?' | '؟' | '。' | '！' | '？') {
                let candidate = buf.trim().to_string();
                if !candidate.is_empty() {
                    sentences.push(candidate);
                }
                buf.clear();
            }
        }
    }
    if !buf.trim().is_empty() {
        sentences.push(buf.trim().to_string());
    }

    for sentence in sentences {
        if sentence.chars().count() <= max_cue_chars {
            out.push(wrap_into_lines(&sentence, max_cpl, max_lines));
        } else {
            // Split long sentence into word-boundary chunks fitting within `max_cue_chars`.
            let mut chunk = String::new();
            for word in sentence.split_whitespace() {
                let add_len = word.chars().count() + usize::from(!chunk.is_empty());
                if !chunk.is_empty() && chunk.chars().count() + add_len > max_cue_chars {
                    out.push(wrap_into_lines(&chunk, max_cpl, max_lines));
                    chunk.clear();
                }
                if !chunk.is_empty() {
                    chunk.push(' ');
                }
                chunk.push_str(word);
            }
            if !chunk.is_empty() {
                out.push(wrap_into_lines(&chunk, max_cpl, max_lines));
            }
        }
    }
    out
}

fn wrap_into_lines(text: &str, max_cpl: usize, max_lines: usize) -> String {
    if text.chars().count() <= max_cpl || max_lines <= 1 {
        return text.to_string();
    }
    if max_lines == 2 {
        let opts = crate::autobreak::BreakOptions {
            max_line_length: max_cpl,
            single_line_max: max_cpl,
            preserve_dialogue: true,
        };
        return crate::autobreak::auto_break_line(text, &opts);
    }
    let mut lines = Vec::new();
    let mut cur = String::new();
    for word in text.split_whitespace() {
        let add = word.chars().count() + usize::from(!cur.is_empty());
        if !cur.is_empty() && cur.chars().count() + add > max_cpl && lines.len() + 1 < max_lines {
            lines.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(word);
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines.join("\n")
}

fn non_empty_lines(text: &str) -> Vec<String> {
    text.replace("\r\n", "\n")
        .split('\n')
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect()
}

fn normalize_compare_text(text: &str) -> String {
    non_empty_lines(text).join("\n")
}

fn is_incremental_extension(prev: &str, next: &str) -> bool {
    let p_lines = non_empty_lines(prev);
    let n_lines = non_empty_lines(next);
    if p_lines.is_empty() || n_lines.len() < p_lines.len() {
        return false;
    }
    if n_lines.len() > p_lines.len() && n_lines[..p_lines.len()] == p_lines[..] {
        return true;
    }
    if n_lines.len() == p_lines.len() {
        let prefix_same = n_lines[..p_lines.len() - 1] == p_lines[..p_lines.len() - 1];
        let last_p = &p_lines[p_lines.len() - 1];
        let last_n = &n_lines[n_lines.len() - 1];
        return prefix_same && last_n.len() > last_p.len() && last_n.starts_with(last_p.as_str());
    }
    false
}
