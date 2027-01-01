//! Subtitle translation pipeline helpers (tag-safe placeholder protection & batching),
//! dual-language subtitle merging, side-by-side translation pairing, subtitle splitting,
//! and multi-part appending.

use crate::dictionaries::split_markup_segments;
use crate::model::{Cue, Subtitle};
use crate::time::Timestamp;

/// Result of replacing markup tags in a cue with translation-safe indexed placeholders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtectedText {
    /// Clean text where each HTML/ASS tag has been replaced by `[[T0]]`, `[[T1]]`, ...
    pub clean_text: String,
    /// Original tag strings indexed by placeholder number.
    pub tokens: Vec<String>,
}

/// Replaces HTML (`<i>`, `<font ...>`) and ASS (`{\an8}`, `{\pos(...)}`) tags with
/// translation-safe placeholders (`[[T0]]`, `[[T1]]`, ...) so machine translators or LLMs
/// do not corrupt subtitle markup.
pub fn protect_tags(text: &str) -> ProtectedText {
    let mut clean_text = String::with_capacity(text.len());
    let mut tokens = Vec::new();
    for (is_tag, seg) in split_markup_segments(text) {
        if is_tag {
            let idx = tokens.len();
            tokens.push(seg.to_string());
            clean_text.push_str(&format!("[[T{idx}]]"));
        } else {
            clean_text.push_str(seg);
        }
    }
    ProtectedText { clean_text, tokens }
}

/// Restores placeholders (`[[T0]]`, tolerating case or inner spaces like `[[ t0 ]]`) back
/// into their original markup tags.
///
/// Returns `(restored_text, missing_token_indices)` so callers can flag cues whose tags
/// were dropped by a translator.
pub fn restore_tags(translated: &str, tokens: &[String]) -> (String, Vec<usize>) {
    if tokens.is_empty() {
        return (translated.to_string(), Vec::new());
    }
    let mut used = vec![false; tokens.len()];
    let mut out = String::with_capacity(translated.len() + tokens.len() * 8);
    let bytes = translated.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        if i + 5 < bytes.len()
            && bytes[i] == b'['
            && bytes[i + 1] == b'['
            && let Some(rel_end) = translated[i + 2..].find("]]")
        {
            let inner = translated[i + 2..i + 2 + rel_end].trim();
            let digits = inner
                .strip_prefix('T')
                .or_else(|| inner.strip_prefix('t'))
                .map(str::trim);
            if let Some(d) = digits
                && !d.is_empty()
                && d.bytes().all(|b| b.is_ascii_digit())
                && let Ok(idx) = d.parse::<usize>()
                && let Some(tag) = tokens.get(idx)
            {
                out.push_str(tag);
                used[idx] = true;
                i += 2 + rel_end + 2;
                continue;
            }
        }
        let ch = translated[i..].chars().next().unwrap_or('\0');
        out.push(ch);
        i += ch.len_utf8();
    }

    let missing = used
        .iter()
        .enumerate()
        .filter_map(|(idx, &seen)| (!seen).then_some(idx))
        .collect();
    (out, missing)
}

/// One cue prepared inside a [`TranslationBatch`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranslationBatchItem {
    /// Zero-based index into `sub.cues`.
    pub cue_index: usize,
    /// Tag-protected payload to send to a translator / LLM.
    pub protected: ProtectedText,
}

/// A size-bounded chunk of cues ready for one translation API request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranslationBatch {
    /// Zero-based batch index.
    pub batch_index: usize,
    /// Cues contained in this batch.
    pub items: Vec<TranslationBatchItem>,
    /// Total character count of protected cue texts in this batch.
    pub total_chars: usize,
}

/// Groups all cues of `sub` into character- and count-bounded translation batches with
/// tag protection applied.
pub fn build_translation_batches(
    sub: &Subtitle,
    max_chars_per_batch: usize,
    max_cues_per_batch: usize,
) -> Vec<TranslationBatch> {
    let max_chars = max_chars_per_batch.max(64);
    let max_cues = max_cues_per_batch.max(1);
    let mut batches: Vec<TranslationBatch> = Vec::new();
    let mut cur_items: Vec<TranslationBatchItem> = Vec::new();
    let mut cur_chars = 0usize;

    for (cue_index, cue) in sub.cues.iter().enumerate() {
        let protected = protect_tags(&cue.text);
        let item_len = protected.clean_text.chars().count();
        if !cur_items.is_empty()
            && (cur_chars + item_len > max_chars || cur_items.len() >= max_cues)
        {
            batches.push(TranslationBatch {
                batch_index: batches.len(),
                items: std::mem::take(&mut cur_items),
                total_chars: cur_chars,
            });
            cur_chars = 0;
        }
        cur_chars += item_len;
        cur_items.push(TranslationBatchItem {
            cue_index,
            protected,
        });
    }

    if !cur_items.is_empty() {
        batches.push(TranslationBatch {
            batch_index: batches.len(),
            items: cur_items,
            total_chars: cur_chars,
        });
    }
    batches
}

/// Report produced by [`apply_translated_items`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TranslationApplyReport {
    /// Number of cues updated with translated text.
    pub applied: usize,
    /// Zero-based cue indices where one or more markup tag placeholders were lost.
    pub missing_tag_cues: Vec<usize>,
}

/// Applies translated protected texts back to `sub`, restoring all original markup tags
/// from `batches` and recording any cues with missing tags.
pub fn apply_translated_items(
    sub: &mut Subtitle,
    translations: &[(usize, String)],
    batches: &[TranslationBatch],
) -> TranslationApplyReport {
    let mut report = TranslationApplyReport::default();
    for (cue_idx, translated_clean) in translations {
        let Some(cue) = sub.cues.get_mut(*cue_idx) else {
            continue;
        };
        let tokens = batches
            .iter()
            .flat_map(|b| b.items.iter())
            .find(|item| item.cue_index == *cue_idx)
            .map(|item| item.protected.tokens.as_slice())
            .unwrap_or(&[]);
        let (restored, missing) = restore_tags(translated_clean, tokens);
        cue.text = restored;
        report.applied += 1;
        if !missing.is_empty() {
            report.missing_tag_cues.push(*cue_idx);
        }
    }
    report
}

/// Strategy for merging two subtitles (e.g. Original + Translation) into one file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DualMergeMode {
    /// Primary cues stay at default bottom position; secondary cues are tagged with `{\an8}`
    /// (top-center) and merged on a unified sorted timeline.
    #[default]
    BottomAndTop,
    /// Temporally overlapping secondary cues are stacked onto the primary cue (`primary\nsecondary`);
    /// unmatched secondary cues are preserved at their own timestamps.
    StackedAligned,
    /// Interleaves all cues from both tracks in chronological order without modifying position.
    InterleavedSorted,
}

impl DualMergeMode {
    /// Parses a dual-merge mode name (case-insensitive).
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().replace('_', "-").as_str() {
            "bottom-and-top" | "top-bottom" | "top" => Some(Self::BottomAndTop),
            "stacked" | "stacked-aligned" | "aligned" => Some(Self::StackedAligned),
            "interleaved" | "interleaved-sorted" => Some(Self::InterleavedSorted),
            _ => None,
        }
    }
}

/// Options for [`merge_dual_subtitles`].
#[derive(Debug, Clone)]
pub struct DualMergeOptions {
    /// Layout / merging strategy.
    pub mode: DualMergeMode,
    /// Optional HTML hex color (e.g. `"#FFFF00"`) applied to secondary-language text.
    pub secondary_color: Option<String>,
    /// Optional ASS style name assigned to secondary cues (e.g. `"Top"` / `"Translation"`).
    pub secondary_style: Option<String>,
    /// Minimum temporal overlap ratio (0.0..=1.0) required in `StackedAligned` mode (default: `0.2`).
    pub min_overlap_ratio: f64,
}

impl Default for DualMergeOptions {
    fn default() -> Self {
        Self {
            mode: DualMergeMode::BottomAndTop,
            secondary_color: None,
            secondary_style: None,
            min_overlap_ratio: 0.2,
        }
    }
}

/// Merges a `primary` subtitle (e.g. Persian translation) and a `secondary` subtitle
/// (e.g. original English) into a single dual-language [`Subtitle`].
pub fn merge_dual_subtitles(
    primary: &Subtitle,
    secondary: &Subtitle,
    opts: &DualMergeOptions,
) -> Subtitle {
    let mut out = primary.clone();
    out.cues.clear();

    let wrap_secondary = |text: &str| -> String {
        if let Some(ref color) = opts.secondary_color
            && !color.trim().is_empty()
        {
            format!("<font color=\"{}\">{text}</font>", color.trim())
        } else {
            text.to_string()
        }
    };

    match opts.mode {
        DualMergeMode::BottomAndTop | DualMergeMode::InterleavedSorted => {
            for cue in &primary.cues {
                out.cues.push(cue.clone());
            }
            for cue in &secondary.cues {
                let mut c = cue.clone();
                let colored = wrap_secondary(&c.text);
                c.text = if opts.mode == DualMergeMode::BottomAndTop {
                    if colored.starts_with("{\\an") {
                        colored
                    } else {
                        format!("{{\\an8}}{colored}")
                    }
                } else {
                    colored
                };
                if let Some(ref st) = opts.secondary_style {
                    c.style = Some(st.clone());
                }
                out.cues.push(c);
            }
            out.cues.sort_by_key(|c| (c.start, c.end));
        }
        DualMergeMode::StackedAligned => {
            let mut used_secondary = vec![false; secondary.cues.len()];
            for p in &primary.cues {
                let mut combined = p.clone();
                let mut matched_texts = Vec::new();
                for (si, s) in secondary.cues.iter().enumerate() {
                    if used_secondary[si] {
                        continue;
                    }
                    if temporal_overlap_ratio(p, s) >= opts.min_overlap_ratio {
                        used_secondary[si] = true;
                        matched_texts.push(wrap_secondary(&s.text));
                    }
                }
                if !matched_texts.is_empty() {
                    combined.text = format!("{}\n{}", combined.text, matched_texts.join("\n"));
                }
                out.cues.push(combined);
            }
            for (si, s) in secondary.cues.iter().enumerate() {
                if !used_secondary[si] {
                    let mut c = s.clone();
                    c.text = wrap_secondary(&c.text);
                    if let Some(ref st) = opts.secondary_style {
                        c.style = Some(st.clone());
                    }
                    out.cues.push(c);
                }
            }
            out.cues.sort_by_key(|c| (c.start, c.end));
        }
    }

    out.renumber();
    out
}

/// One side-by-side alignment row between an original subtitle and a translation.
#[derive(Debug, Clone, PartialEq)]
pub struct CuePair {
    /// Zero-based index into `original.cues`, if present.
    pub original_index: Option<usize>,
    /// Zero-based index into `translated.cues`, if matched.
    pub translated_index: Option<usize>,
    /// Overlap ratio in `0.0..=1.0` (`0.0` for unmatched rows).
    pub overlap_ratio: f64,
}

/// Aligns `original` and `translated` cues side-by-side by best temporal overlap for
/// dual-pane translation editors.
pub fn pair_subtitles(
    original: &Subtitle,
    translated: &Subtitle,
    min_overlap_ratio: f64,
) -> Vec<CuePair> {
    let min_ov = min_overlap_ratio.clamp(0.0, 1.0);
    let mut used_tr = vec![false; translated.cues.len()];
    let mut pairs: Vec<(Timestamp, CuePair)> = Vec::new();

    for (oi, oc) in original.cues.iter().enumerate() {
        let mut best: Option<(usize, f64)> = None;
        for (ti, tc) in translated.cues.iter().enumerate() {
            if used_tr[ti] {
                continue;
            }
            let ratio = temporal_overlap_ratio(oc, tc);
            if ratio >= min_ov && best.is_none_or(|(_, br)| ratio > br) {
                best = Some((ti, ratio));
            }
        }
        if let Some((ti, ratio)) = best {
            used_tr[ti] = true;
            pairs.push((
                oc.start,
                CuePair {
                    original_index: Some(oi),
                    translated_index: Some(ti),
                    overlap_ratio: ratio,
                },
            ));
        } else {
            pairs.push((
                oc.start,
                CuePair {
                    original_index: Some(oi),
                    translated_index: None,
                    overlap_ratio: 0.0,
                },
            ));
        }
    }

    for (ti, tc) in translated.cues.iter().enumerate() {
        if !used_tr[ti] {
            pairs.push((
                tc.start,
                CuePair {
                    original_index: None,
                    translated_index: Some(ti),
                    overlap_ratio: 0.0,
                },
            ));
        }
    }

    pairs.sort_by_key(|(ts, _)| *ts);
    pairs.into_iter().map(|(_, p)| p).collect()
}

/// Strategy for splitting one [`Subtitle`] into multiple parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SplitMode {
    /// Split into `parts` roughly equal cue-count partitions.
    ByPartCount {
        /// Number of output parts (clamped to `>= 1`).
        parts: usize,
        /// If `true`, shift each part after the first so it starts at `00:00:00.000`.
        rebase_to_zero: bool,
    },
    /// Split at explicit timeline cut points (e.g. chapter boundaries or disc splits).
    AtTimestamps {
        /// Cut timestamps separating consecutive parts.
        cut_points: Vec<Timestamp>,
        /// If `true`, shift part `k > 0` backward by `cut_points[k - 1]`.
        rebase_to_zero: bool,
    },
}

/// Splits `sub` into multiple [`Subtitle`] parts according to `mode`.
pub fn split_subtitle(sub: &Subtitle, mode: &SplitMode) -> Vec<Subtitle> {
    match mode {
        SplitMode::ByPartCount {
            parts,
            rebase_to_zero,
        } => {
            let k = (*parts).max(1);
            if sub.cues.is_empty() || k == 1 {
                let mut cloned = sub.clone();
                cloned.renumber();
                return vec![cloned];
            }
            let total = sub.cues.len();
            let mut out = Vec::with_capacity(k);
            let mut start_idx = 0usize;
            for p in 0..k {
                let rem_cues = total.saturating_sub(start_idx);
                let rem_parts = k - p;
                let take = rem_cues.div_ceil(rem_parts);
                let end_idx = (start_idx + take).min(total);
                let mut part = sub.clone();
                part.cues = sub.cues[start_idx..end_idx].to_vec();
                if *rebase_to_zero
                    && p > 0
                    && let Some(first) = part.cues.first()
                {
                    let offset = first.start.as_micros();
                    for c in &mut part.cues {
                        c.start = Timestamp::from_micros((c.start.as_micros() - offset).max(0));
                        c.end = Timestamp::from_micros((c.end.as_micros() - offset).max(0));
                    }
                }
                part.renumber();
                out.push(part);
                start_idx = end_idx;
            }
            out
        }
        SplitMode::AtTimestamps {
            cut_points,
            rebase_to_zero,
        } => {
            let mut cuts = cut_points.clone();
            cuts.sort();
            cuts.dedup();
            let num_parts = cuts.len() + 1;
            let mut parts: Vec<Subtitle> = (0..num_parts)
                .map(|_| {
                    let mut p = sub.clone();
                    p.cues.clear();
                    p
                })
                .collect();

            for cue in &sub.cues {
                let bucket = cuts.partition_point(|&cut| cut <= cue.start);
                let mut c = cue.clone();
                if *rebase_to_zero && bucket > 0 {
                    let base = cuts[bucket - 1].as_micros();
                    c.start = Timestamp::from_micros((c.start.as_micros() - base).max(0));
                    c.end = Timestamp::from_micros((c.end.as_micros() - base).max(0));
                }
                parts[bucket].cues.push(c);
            }
            for p in &mut parts {
                p.renumber();
            }
            parts
        }
    }
}

/// Concatenates multiple subtitle parts (e.g. CD1 + CD2) into a single [`Subtitle`].
///
/// When `shift_by_previous_end` is `true`, each subsequent part is shifted forward by
/// `previous_max_end + gap_between_parts`.
pub fn append_subtitles(
    parts: &[&Subtitle],
    gap_between_parts: Timestamp,
    shift_by_previous_end: bool,
) -> Subtitle {
    let Some(first) = parts.first() else {
        return Subtitle::new();
    };
    let mut out = (*first).clone();
    out.cues.clear();

    let mut offset_us = 0i64;
    let gap_us = gap_between_parts.as_micros().max(0);

    for (idx, part) in parts.iter().enumerate() {
        let mut part_max_end = offset_us;
        for cue in &part.cues {
            let mut c = cue.clone();
            if shift_by_previous_end && idx > 0 {
                c.start = Timestamp::from_micros(c.start.as_micros().saturating_add(offset_us));
                c.end = Timestamp::from_micros(c.end.as_micros().saturating_add(offset_us));
            }
            part_max_end = part_max_end.max(c.end.as_micros());
            out.cues.push(c);
        }
        if shift_by_previous_end {
            offset_us = part_max_end.saturating_add(gap_us);
        }
    }

    out.renumber();
    out
}

fn temporal_overlap_ratio(a: &Cue, b: &Cue) -> f64 {
    let start = a.start.as_micros().max(b.start.as_micros());
    let end = a.end.as_micros().min(b.end.as_micros());
    if end <= start {
        return 0.0;
    }
    let inter = (end - start) as f64;
    let min_dur = (a.end.as_micros() - a.start.as_micros())
        .min(b.end.as_micros() - b.start.as_micros())
        .max(1) as f64;
    (inter / min_dur).clamp(0.0, 1.0)
}
