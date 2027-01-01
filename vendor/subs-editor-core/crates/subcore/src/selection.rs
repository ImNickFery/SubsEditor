//! **Selection Scope**, **Bulk Operations**, and **Bookmark / Comment Management**.
//!
//! Enables GUIs (Android, Desktop, Web) and CLIs to operate precisely on any subset of cues —
//! contiguous ranges, arbitrary multi-selections, time windows, bookmarked cues, comments,
//! specific ASS styles/actors, or inverted/composed selections — without touching unselected cues.

use crate::autobreak::{BreakOptions, auto_break_line};
use crate::dictionaries::{
    AbbreviationList, CasingMode, DialogueStyle, NameList, change_casing_text, fix_dialogue_dashes,
};
use crate::error::{Result, SubError};
use crate::fix::{FixOptions, FixReport, apply_fixes};
use crate::formatting::{RemoveFormattingFlags, remove_formatting};
use crate::model::{Cue, Subtitle};
use crate::multiple_replace::{MultipleReplaceReport, MultipleReplaceSet};
use crate::time::Timestamp;
use std::collections::BTreeSet;

/// Composable selector identifying a subset of cues inside a [`Subtitle`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum CueSelection {
    /// Every cue in the document.
    #[default]
    All,
    /// Explicit 0-based cue indices (automatically sorted, deduplicated, and bounds-checked).
    Indices(Vec<usize>),
    /// Inclusive 0-based index range `[start..=end]`.
    Range {
        /// First 0-based cue index (inclusive).
        start: usize,
        /// Last 0-based cue index (inclusive).
        end: usize,
    },
    /// Every cue whose display interval overlaps `[start, end]`.
    TimeRange {
        /// Inclusive window start.
        start: Timestamp,
        /// Inclusive window end.
        end: Timestamp,
    },
    /// Every cue that has a bookmark (`cue.bookmark.is_some()`).
    Bookmarked,
    /// Every cue marked as a comment (`cue.is_comment == true`).
    Comments,
    /// Every active non-comment cue (`cue.is_comment == false`).
    NonComments,
    /// Every cue whose `style` matches (case-insensitive).
    Style(String),
    /// Every cue whose `actor` matches (case-insensitive).
    Actor(String),
    /// Complement selection (`All \ inner`).
    Inverted(Box<CueSelection>),
    /// Set union of child selections.
    Union(Vec<CueSelection>),
    /// Set intersection of child selections.
    Intersection(Vec<CueSelection>),
}

impl CueSelection {
    /// Resolves this selector against `sub` into a sorted, deduplicated list of valid
    /// 0-based cue indices.
    pub fn resolve(&self, sub: &Subtitle) -> Vec<usize> {
        let len = sub.cues.len();
        if len == 0 {
            return Vec::new();
        }
        match self {
            Self::All => (0..len).collect(),
            Self::Indices(raw) => {
                let mut set = BTreeSet::new();
                for &idx in raw {
                    if idx < len {
                        set.insert(idx);
                    }
                }
                set.into_iter().collect()
            }
            Self::Range { start, end } => {
                if *start > *end || *start >= len {
                    return Vec::new();
                }
                let hi = (*end).min(len - 1);
                (*start..=hi).collect()
            }
            Self::TimeRange { start, end } => {
                let lo = (*start).min(*end);
                let hi = (*start).max(*end);
                sub.cues
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| c.end >= lo && c.start <= hi)
                    .map(|(i, _)| i)
                    .collect()
            }
            Self::Bookmarked => sub
                .cues
                .iter()
                .enumerate()
                .filter(|(_, c)| c.is_bookmarked())
                .map(|(i, _)| i)
                .collect(),
            Self::Comments => sub
                .cues
                .iter()
                .enumerate()
                .filter(|(_, c)| c.is_comment)
                .map(|(i, _)| i)
                .collect(),
            Self::NonComments => sub
                .cues
                .iter()
                .enumerate()
                .filter(|(_, c)| !c.is_comment)
                .map(|(i, _)| i)
                .collect(),
            Self::Style(target) => {
                let t = target.trim();
                sub.cues
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| {
                        c.style
                            .as_deref()
                            .is_some_and(|s| s.eq_ignore_ascii_case(t))
                    })
                    .map(|(i, _)| i)
                    .collect()
            }
            Self::Actor(target) => {
                let t = target.trim();
                sub.cues
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| {
                        c.actor
                            .as_deref()
                            .is_some_and(|a| a.eq_ignore_ascii_case(t))
                    })
                    .map(|(i, _)| i)
                    .collect()
            }
            Self::Inverted(inner) => {
                let excluded: BTreeSet<usize> = inner.resolve(sub).into_iter().collect();
                (0..len).filter(|i| !excluded.contains(i)).collect()
            }
            Self::Union(children) => {
                let mut set = BTreeSet::new();
                for child in children {
                    set.extend(child.resolve(sub));
                }
                set.into_iter().collect()
            }
            Self::Intersection(children) => {
                let Some((first, rest)) = children.split_first() else {
                    return Vec::new();
                };
                let mut set: BTreeSet<usize> = first.resolve(sub).into_iter().collect();
                for child in rest {
                    let other: BTreeSet<usize> = child.resolve(sub).into_iter().collect();
                    set.retain(|idx| other.contains(idx));
                }
                set.into_iter().collect()
            }
        }
    }

    /// Parses a human-friendly **1-based** cue selector string (e.g. `"1-5,8,10..12"` or
    /// `"bookmarked"` or `"comments"`) into a [`CueSelection`].
    pub fn parse_one_based_spec(spec: &str) -> Result<Self> {
        let trimmed = spec.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("all") {
            return Ok(Self::All);
        }
        if trimmed.eq_ignore_ascii_case("bookmarked") || trimmed.eq_ignore_ascii_case("bookmarks") {
            return Ok(Self::Bookmarked);
        }
        if trimmed.eq_ignore_ascii_case("comments") {
            return Ok(Self::Comments);
        }
        if trimmed.eq_ignore_ascii_case("non-comments") || trimmed.eq_ignore_ascii_case("dialogues")
        {
            return Ok(Self::NonComments);
        }

        let mut indices = Vec::new();
        for part in trimmed.split(',') {
            let p = part.trim();
            if p.is_empty() {
                continue;
            }
            let sep = if p.contains("..=") {
                Some("..=")
            } else if p.contains("..") {
                Some("..")
            } else if p.contains('-') {
                Some("-")
            } else {
                None
            };
            if let Some(s) = sep {
                let (a_str, b_str) = p.split_once(s).ok_or_else(|| {
                    SubError::InvalidArgument(format!("invalid cue range '{p}'"))
                })?;
                let a: usize = a_str.trim().parse().map_err(|_| {
                    SubError::InvalidArgument(format!("invalid start cue number in '{p}'"))
                })?;
                let b: usize = b_str.trim().parse().map_err(|_| {
                    SubError::InvalidArgument(format!("invalid end cue number in '{p}'"))
                })?;
                if a == 0 || b == 0 || a > b {
                    return Err(SubError::InvalidArgument(format!(
                        "cue numbers are 1-based and must satisfy 1 <= start <= end in '{p}'"
                    )));
                }
                for n in a..=b {
                    indices.push(n - 1);
                }
            } else {
                let n: usize = p.parse().map_err(|_| {
                    SubError::InvalidArgument(format!("invalid cue number '{p}'"))
                })?;
                if n == 0 {
                    return Err(SubError::InvalidArgument(
                        "cue numbers are 1-based (minimum 1)".into(),
                    ));
                }
                indices.push(n - 1);
            }
        }
        Ok(Self::Indices(indices))
    }
}

/// Strategy for [`merge_selected`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MergeSelectionMode {
    /// Merge every selected cue into the earliest selected cue (`start = min`, `end = max`).
    #[default]
    AllIntoOne,
    /// Merge each maximal contiguous run of 2+ selected cues separately (e.g. `[1,2,3, 7,8]`
    /// merges `(1,2,3)` and `(7,8)` into two cues).
    ContiguousRuns,
}

/// Duration adjustment strategy for [`adjust_duration_selected`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DurationAdjustMode {
    /// Add or subtract milliseconds from each cue's duration (clamped to `>= 1 ms`).
    AddMs(i64),
    /// Scale each cue's duration by a percentage (e.g. `120.0` = +20%, `80.0` = -20%).
    ScalePercent(f64),
    /// Set every selected cue to a fixed duration in milliseconds.
    FixedMs(i64),
    /// Recalculate duration from visible text length and target CPS, clamped to `[min_ms, max_ms]`.
    RecalculateByCps {
        /// Target characters per second (e.g. `17.0`).
        cps: f64,
        /// Minimum cue duration in milliseconds (e.g. `1000`).
        min_ms: i64,
        /// Maximum cue duration in milliseconds (e.g. `6000`).
        max_ms: i64,
    },
}

/// Summary of a single bookmarked cue returned by [`list_bookmarks`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BookmarkEntry {
    /// 0-based index in `sub.cues`.
    pub index: usize,
    /// 1-based display cue number.
    pub number: usize,
    /// Stable internal cue ID.
    pub id: u64,
    /// Cue start timestamp.
    pub start: Timestamp,
    /// Cue end timestamp.
    pub end: Timestamp,
    /// Cue text.
    pub text: String,
    /// Bookmark label / note (may be empty string if bookmarked without text).
    pub note: String,
}

/// Deletes all cues matching `sel`, preserving the order of remaining cues and renumbering.
/// Returns the number of cues removed.
pub fn delete_selected(sub: &mut Subtitle, sel: &CueSelection) -> usize {
    let indices = sel.resolve(sub);
    if indices.is_empty() {
        return 0;
    }
    let remove_set: BTreeSet<usize> = indices.iter().copied().collect();
    let before = sub.cues.len();
    let mut i = 0usize;
    sub.cues.retain(|_| {
        let keep = !remove_set.contains(&i);
        i += 1;
        keep
    });
    let removed = before - sub.cues.len();
    if removed > 0 {
        sub.renumber();
    }
    removed
}

/// Duplicates each selected cue immediately after itself with a fresh unique `cue.id`,
/// returning the number of new cues inserted.
pub fn duplicate_selected(sub: &mut Subtitle, sel: &CueSelection) -> usize {
    let indices = sel.resolve(sub);
    if indices.is_empty() {
        return 0;
    }
    // Insert from back to front so earlier indices stay valid!
    for &idx in indices.iter().rev() {
        let mut copy = sub.cues[idx].clone();
        copy.id = sub.alloc_id();
        sub.cues.insert(idx + 1, copy);
    }
    sub.renumber();
    indices.len()
}

/// Merges selected cues according to `mode`, optionally prefixing speaker dashes when
/// `as_dialogue` is `true`. Returns the number of cues eliminated by merging.
pub fn merge_selected(
    sub: &mut Subtitle,
    sel: &CueSelection,
    mode: MergeSelectionMode,
    as_dialogue: bool,
) -> Result<usize> {
    let indices = sel.resolve(sub);
    if indices.len() < 2 {
        return Err(SubError::InvalidArgument(
            "merge_selected requires at least 2 selected cues".into(),
        ));
    }

    let groups: Vec<Vec<usize>> = match mode {
        MergeSelectionMode::AllIntoOne => vec![indices],
        MergeSelectionMode::ContiguousRuns => {
            let mut runs: Vec<Vec<usize>> = Vec::new();
            for idx in indices {
                if let Some(last_run) = runs.last_mut()
                    && *last_run.last().unwrap_or(&0) + 1 == idx
                {
                    last_run.push(idx);
                } else {
                    runs.push(vec![idx]);
                }
            }
            runs.into_iter().filter(|r| r.len() >= 2).collect()
        }
    };

    if groups.is_empty() {
        return Err(SubError::InvalidArgument(
            "no contiguous run of 2 or more selected cues to merge".into(),
        ));
    }

    let mut to_remove: Vec<usize> = Vec::new();
    for group in groups {
        let first_idx = group[0];
        let mut min_start = sub.cues[first_idx].start;
        let mut max_end = sub.cues[first_idx].end;
        let mut parts: Vec<String> = Vec::with_capacity(group.len());

        for &idx in &group {
            let c = &sub.cues[idx];
            min_start = min_start.min(c.start);
            max_end = max_end.max(c.end);
            let t = c.text.trim();
            if as_dialogue {
                if t.starts_with('-') {
                    parts.push(t.to_string());
                } else {
                    parts.push(format!("- {t}"));
                }
            } else {
                parts.push(t.to_string());
            }
        }

        let target = &mut sub.cues[first_idx];
        target.start = min_start;
        target.end = max_end;
        target.text = parts.join("\n");

        to_remove.extend(&group[1..]);
    }

    to_remove.sort_unstable();
    to_remove.dedup();
    let removed = to_remove.len();
    for idx in to_remove.into_iter().rev() {
        sub.cues.remove(idx);
    }
    sub.renumber();
    Ok(removed)
}

/// Shifts start and end timestamps of ONLY the selected cues by `delta`.
/// Returns the number of cues shifted.
pub fn shift_selected(sub: &mut Subtitle, sel: &CueSelection, delta: Timestamp) -> usize {
    let indices = sel.resolve(sub);
    for &idx in &indices {
        sub.cues[idx].shift(delta);
    }
    indices.len()
}

/// Adjusts durations of ONLY the selected cues according to `mode`.
///
/// When `avoid_overlap` is `true`, each cue's new `end` is clamped so it leaves at least
/// `min_gap_ms` before the next cue's `start` (if a following cue exists).
/// Returns the number of cues whose `end` changed.
pub fn adjust_duration_selected(
    sub: &mut Subtitle,
    sel: &CueSelection,
    mode: DurationAdjustMode,
    avoid_overlap: bool,
    min_gap_ms: i64,
) -> usize {
    let indices = sel.resolve(sub);
    if indices.is_empty() {
        return 0;
    }
    let min_gap_us = min_gap_ms.max(0).saturating_mul(1_000);
    let mut changed = 0usize;
    let total = sub.cues.len();

    for &idx in &indices {
        let start_us = sub.cues[idx].start.as_micros();
        let old_end_us = sub.cues[idx].end.as_micros();
        let old_dur_us = (old_end_us - start_us).max(1_000);

        let new_dur_us = match mode {
            DurationAdjustMode::AddMs(delta_ms) => {
                old_dur_us.saturating_add(delta_ms.saturating_mul(1_000)).max(1_000)
            }
            DurationAdjustMode::ScalePercent(pct) => {
                let factor = if pct.is_finite() && pct > 0.0 {
                    pct / 100.0
                } else {
                    1.0
                };
                ((old_dur_us as f64 * factor).round() as i64).max(1_000)
            }
            DurationAdjustMode::FixedMs(ms) => ms.max(1).saturating_mul(1_000),
            DurationAdjustMode::RecalculateByCps {
                cps,
                min_ms,
                max_ms,
            } => {
                let rate = if cps.is_finite() && cps > 0.5 { cps } else { 17.0 };
                let chars = sub.cues[idx]
                    .plain_text()
                    .chars()
                    .filter(|&c| c != '\n')
                    .count()
                    .max(1) as f64;
                let lo = min_ms.max(100);
                let hi = max_ms.max(lo);
                let ms = ((chars / rate) * 1000.0).round() as i64;
                ms.clamp(lo, hi).saturating_mul(1_000)
            }
        };

        let mut new_end_us = start_us.saturating_add(new_dur_us);
        if avoid_overlap && idx + 1 < total {
            let next_start_us = sub.cues[idx + 1].start.as_micros();
            let ceiling = next_start_us.saturating_sub(min_gap_us);
            if ceiling > start_us && new_end_us > ceiling {
                new_end_us = ceiling;
            }
        }
        if new_end_us != old_end_us {
            sub.cues[idx].end = Timestamp::from_micros(new_end_us);
            changed += 1;
        }
    }
    changed
}

/// Sets or clears `cue.style` on selected cues. Returns the number of cues modified.
pub fn set_style_selected(sub: &mut Subtitle, sel: &CueSelection, style: Option<&str>) -> usize {
    let target = style
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let mut changed = 0usize;
    for idx in sel.resolve(sub) {
        if sub.cues[idx].style != target {
            sub.cues[idx].style = target.clone();
            changed += 1;
        }
    }
    changed
}

/// Sets or clears `cue.actor` on selected cues. Returns the number of cues modified.
pub fn set_actor_selected(sub: &mut Subtitle, sel: &CueSelection, actor: Option<&str>) -> usize {
    let target = actor
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let mut changed = 0usize;
    for idx in sel.resolve(sub) {
        if sub.cues[idx].actor != target {
            sub.cues[idx].actor = target.clone();
            changed += 1;
        }
    }
    changed
}

/// Sets `cue.is_comment` to `is_comment` on selected cues. Returns the number of cues modified.
pub fn set_comment_selected(sub: &mut Subtitle, sel: &CueSelection, is_comment: bool) -> usize {
    let mut changed = 0usize;
    for idx in sel.resolve(sub) {
        if sub.cues[idx].is_comment != is_comment {
            sub.cues[idx].is_comment = is_comment;
            changed += 1;
        }
    }
    changed
}

/// Toggles `cue.is_comment` on every selected cue. Returns the number of cues toggled.
pub fn toggle_comment_selected(sub: &mut Subtitle, sel: &CueSelection) -> usize {
    let indices = sel.resolve(sub);
    for &idx in &indices {
        sub.cues[idx].is_comment = !sub.cues[idx].is_comment;
    }
    indices.len()
}

/// Removes all cues marked `is_comment == true` from `sub` and renumbers.
/// Returns the number of comment cues removed.
pub fn strip_comments(sub: &mut Subtitle) -> usize {
    delete_selected(sub, &CueSelection::Comments)
}

/// Sets (`Some(note)`) or clears (`None`) `cue.bookmark` on selected cues.
/// Returns the number of cues modified.
pub fn set_bookmark_selected(
    sub: &mut Subtitle,
    sel: &CueSelection,
    bookmark: Option<&str>,
) -> usize {
    let target = bookmark.map(str::to_string);
    let mut changed = 0usize;
    for idx in sel.resolve(sub) {
        if sub.cues[idx].bookmark != target {
            sub.cues[idx].bookmark = target.clone();
            changed += 1;
        }
    }
    changed
}

/// Toggles bookmarks on selected cues (clears existing bookmarks; sets `default_note` on unbookmarked cues).
pub fn toggle_bookmark_selected(
    sub: &mut Subtitle,
    sel: &CueSelection,
    default_note: &str,
) -> usize {
    let indices = sel.resolve(sub);
    for &idx in &indices {
        if sub.cues[idx].is_bookmarked() {
            sub.cues[idx].bookmark = None;
        } else {
            sub.cues[idx].bookmark = Some(default_note.to_string());
        }
    }
    indices.len()
}

/// Clears all bookmarks across the entire subtitle. Returns the count cleared.
pub fn clear_all_bookmarks(sub: &mut Subtitle) -> usize {
    set_bookmark_selected(sub, &CueSelection::Bookmarked, None)
}

/// Lists all bookmarked cues in chronological cue order.
pub fn list_bookmarks(sub: &Subtitle) -> Vec<BookmarkEntry> {
    sub.cues
        .iter()
        .enumerate()
        .filter_map(|(index, c)| {
            c.bookmark.as_ref().map(|note| BookmarkEntry {
                index,
                number: c.number,
                id: c.id,
                start: c.start,
                end: c.end,
                text: c.text.clone(),
                note: note.clone(),
            })
        })
        .collect()
}

/// Finds the next bookmarked cue index strictly after `from_index` (wrapping around to the
/// start of the document when `wrap` is `true`, matching Subtitle Edit's `F2` shortcut).
pub fn next_bookmark(sub: &Subtitle, from_index: usize, wrap: bool) -> Option<usize> {
    let bms: Vec<usize> = CueSelection::Bookmarked.resolve(sub);
    if bms.is_empty() {
        return None;
    }
    if let Some(&after) = bms.iter().find(|&&i| i > from_index) {
        Some(after)
    } else if wrap {
        Some(bms[0])
    } else {
        None
    }
}

/// Finds the previous bookmarked cue index strictly before `from_index` (wrapping around to
/// the end when `wrap` is `true`, matching Subtitle Edit's `Shift+F2` shortcut).
pub fn prev_bookmark(sub: &Subtitle, from_index: usize, wrap: bool) -> Option<usize> {
    let bms: Vec<usize> = CueSelection::Bookmarked.resolve(sub);
    if bms.is_empty() {
        return None;
    }
    if let Some(&before) = bms.iter().rev().find(|&&i| i < from_index) {
        Some(before)
    } else if wrap {
        bms.last().copied()
    } else {
        None
    }
}

/// Formats all bookmarked cues as a readable report (timestamps, cue number, note, text).
pub fn export_bookmarks_text(sub: &Subtitle) -> String {
    let mut out = String::new();
    for bm in list_bookmarks(sub) {
        let preview = bm.text.replace('\n', " / ");
        if bm.note.is_empty() {
            out.push_str(&format!(
                "#{} [{} --> {}] {}\n",
                bm.number,
                bm.start.format_srt(),
                bm.end.format_srt(),
                preview
            ));
        } else {
            out.push_str(&format!(
                "#{} [{} --> {}] ({}) {}\n",
                bm.number,
                bm.start.format_srt(),
                bm.end.format_srt(),
                bm.note,
                preview
            ));
        }
    }
    out
}

/// Extracts ONLY the selected cues into a new standalone [`Subtitle`] document, preserving
/// styles, metadata, and frame rate.
pub fn extract_selected(sub: &Subtitle, sel: &CueSelection) -> Subtitle {
    let mut out = sub.clone();
    let indices = sel.resolve(sub);
    out.cues = indices.into_iter().map(|i| sub.cues[i].clone()).collect();
    out.renumber();
    out
}

/// Runs `FixCommonErrors` ([`apply_fixes`]) strictly on cues matching `sel`, preserving
/// exact original cue numbers in the returned [`FixReport`] and safely propagating any
/// cue removals (e.g. `RemoveEmptyLinesAndCues`) only within the selected subset.
pub fn apply_fixes_selected(
    sub: &mut Subtitle,
    sel: &CueSelection,
    opts: &FixOptions,
) -> FixReport {
    if matches!(sel, CueSelection::All) {
        return apply_fixes(sub, opts);
    }
    let indices = sel.resolve(sub);
    if indices.is_empty() {
        return FixReport::default();
    }

    // Tag each cloned cue with a unique synthetic ID = (local_pos + 1) so even if rules
    // delete or merge cues inside the subset, we know the exact surviving original indices.
    let mut subset = sub.clone();
    subset.cues = indices
        .iter()
        .enumerate()
        .map(|(local_i, &orig_i)| {
            let mut c = sub.cues[orig_i].clone();
            c.id = (local_i + 1) as u64;
            c.number = sub.cues[orig_i].number;
            c
        })
        .collect();

    let mut report = apply_fixes(&mut subset, opts);

    // Remap 1-based local subset cue numbers back to exact original document cue numbers.
    for change in &mut report.changes {
        if let Some(orig_num) = indices
            .get(change.cue_number.saturating_sub(1))
            .map(|&oi| sub.cues[oi].number)
        {
            change.cue_number = orig_num;
        }
    }

    if !opts.dry_run {
        let mut survived = vec![false; indices.len()];
        for c in subset.cues {
            let local_i = (c.id as usize).saturating_sub(1);
            if let Some(&orig_i) = indices.get(local_i) {
                let real_id = sub.cues[orig_i].id;
                let real_number = sub.cues[orig_i].number;
                let mut updated = c;
                updated.id = real_id;
                updated.number = real_number;
                sub.cues[orig_i] = updated;
                survived[local_i] = true;
            }
        }
        let mut removed_any = false;
        for (local_i, &kept) in survived.iter().enumerate().rev() {
            if !kept {
                sub.cues.remove(indices[local_i]);
                removed_any = true;
            }
        }
        if removed_any {
            sub.renumber();
        }
    }

    report
}

/// Applies [`CasingMode`] strictly to selected cues. Returns the number of cues modified.
pub fn change_casing_selected(
    sub: &mut Subtitle,
    sel: &CueSelection,
    mode: CasingMode,
    names: &NameList,
    abbrevs: &AbbreviationList,
) -> usize {
    let mut changed = 0usize;
    for idx in sel.resolve(sub) {
        let updated = change_casing_text(&sub.cues[idx].text, mode, names, abbrevs);
        if updated != sub.cues[idx].text {
            sub.cues[idx].text = updated;
            changed += 1;
        }
    }
    changed
}

/// Strips selected markup formatting flags strictly on selected cues.
pub fn remove_formatting_selected(
    sub: &mut Subtitle,
    sel: &CueSelection,
    flags: RemoveFormattingFlags,
) -> usize {
    let mut changed = 0usize;
    for idx in sel.resolve(sub) {
        let updated = remove_formatting(&sub.cues[idx].text, flags);
        if updated != sub.cues[idx].text {
            sub.cues[idx].text = updated;
            changed += 1;
        }
    }
    changed
}

/// Applies [`DialogueStyle`] normalization strictly on selected cues.
pub fn apply_dialogue_style_selected(
    sub: &mut Subtitle,
    sel: &CueSelection,
    style: DialogueStyle,
) -> usize {
    let mut changed = 0usize;
    for idx in sel.resolve(sub) {
        let updated = fix_dialogue_dashes(&sub.cues[idx].text, style);
        if updated != sub.cues[idx].text {
            sub.cues[idx].text = updated;
            changed += 1;
        }
    }
    changed
}

/// Runs a [`MultipleReplaceSet`] strictly on cues matching `sel`, remapping every
/// `ReplaceChange.cue_index` and `cue_number` back to the real document positions.
pub fn apply_multiple_replace_selected(
    sub: &mut Subtitle,
    sel: &CueSelection,
    set: &MultipleReplaceSet,
    dry_run: bool,
) -> Result<MultipleReplaceReport> {
    if matches!(sel, CueSelection::All) {
        return set.apply(sub, dry_run);
    }
    let indices = sel.resolve(sub);
    if indices.is_empty() {
        return Ok(MultipleReplaceReport::default());
    }

    let mut subset = sub.clone();
    subset.cues = indices.iter().map(|&i| sub.cues[i].clone()).collect();
    let mut report = set.apply(&mut subset, dry_run)?;

    for change in &mut report.changes {
        if let Some(&orig_idx) = indices.get(change.cue_index) {
            change.cue_index = orig_idx;
            change.cue_number = sub.cues[orig_idx].number;
        }
    }

    if !dry_run {
        for (local_i, &orig_i) in indices.iter().enumerate() {
            sub.cues[orig_i].text = subset.cues[local_i].text.clone();
        }
    }
    Ok(report)
}

/// Smartly auto-breaks long lines strictly on selected cues.
pub fn auto_break_selected(
    sub: &mut Subtitle,
    sel: &CueSelection,
    opts: &BreakOptions,
) -> usize {
    let mut changed = 0usize;
    for idx in sel.resolve(sub) {
        let updated = auto_break_line(&sub.cues[idx].text, opts);
        if updated != sub.cues[idx].text {
            sub.cues[idx].text = updated;
            changed += 1;
        }
    }
    changed
}

/// Unbreaks multi-line cues into single lines (when total visible length `<= max_len` and not
/// a speaker dialogue) strictly on selected cues.
pub fn unbreak_selected(sub: &mut Subtitle, sel: &CueSelection, max_len: usize) -> usize {
    let mut changed = 0usize;
    for idx in sel.resolve(sub) {
        let cue = &mut sub.cues[idx];
        if !cue.text.contains('\n') {
            continue;
        }
        let lines: Vec<&str> = cue.text.lines().map(str::trim).collect();
        if lines.iter().any(|l| l.starts_with('-') || l.starts_with('–')) {
            continue;
        }
        let joined = lines.join(" ");
        let vis = crate::rtl::visible_char_count(&crate::richtext::strip_tags(&joined));
        if vis <= max_len {
            cue.text = joined;
            changed += 1;
        }
    }
    changed
}

/// Helper for checking whether a cue matches a simple filter string (`"all"`, `"bookmarked"`,
/// `"comments"`, `"non_comments"`).
pub fn cue_matches_filter(cue: &Cue, filter: &str) -> bool {
    match filter.trim().to_ascii_lowercase().replace('-', "_").as_str() {
        "bookmarked" | "bookmarks" => cue.is_bookmarked(),
        "comments" | "comment" => cue.is_comment,
        "non_comments" | "dialogues" | "active" => !cue.is_comment,
        _ => true,
    }
}
