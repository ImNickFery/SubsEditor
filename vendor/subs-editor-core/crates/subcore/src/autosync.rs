//! Automatic **Sync via Other Subtitle** (reference-subtitle synchronization).
//!
//! Aligns an out-of-sync subtitle (e.g. a Persian translation) to a properly timed reference
//! subtitle (e.g. an English track extracted from the video) **without relying on text
//! similarity or 1-to-1 cue counts**.
//!
//! ### 3-Stage Algorithm
//! 1. **Coarse Global Alignment (Generalized Hough Voting + Exact Continuous Interval F1):**
//!    Tests candidate playback-speed ratios (`1.0`, `25/23.976`, `23.976/25`, `25/24`, `24/25`,
//!    `1001/1000`, `1000/1001`), votes on offset histograms over representative cues, evaluates
//!    exact continuous speech-activity overlap (Dice/F1 via an `O(N + M)` two-pointer sweep)
//!    plus onset alignment, and refines via multi-resolution hill climbing.
//! 2. **Sliding-Window Breakpoint Detection & Optimal Cut Localization:**
//!    Scans chronological windows to detect mid-movie scene cuts / commercial breaks
//!    (e.g. Blu-ray vs WEB-DL edits). When no significant cuts exist, fits an outlier-rejected
//!    IRLS [`LinearSync`] over matched inlier cues; when real cuts exist, locates the exact
//!    split cue via optimal regime-boundary search and aligns every act independently with zero
//!    cue stretching.
//! 3. **Optional Reference Edge Snapping:**
//!    When `snap_threshold_ms > 0`, optionally snaps cue start/end boundaries to uniquely
//!    matched reference cue edges while maintaining non-overlapping gaps.

use crate::error::{Result, SubError};
use crate::model::Subtitle;
use crate::sync::LinearSync;
use crate::time::Timestamp;

/// Strategy chosen automatically by [`sync_via_other_subtitle`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReferenceSyncMode {
    /// Single global linear transform (`scale * t + offset`) — covers constant shift & FPS drift.
    GlobalLinear,
    /// Multiple per-act regimes separated by detected mid-movie cuts / commercial breaks.
    PiecewiseCuts,
}

/// Configuration for [`sync_via_other_subtitle`].
#[derive(Debug, Clone)]
pub struct ReferenceSyncOptions {
    /// Search standard broadcast/cinema FPS ratios (`23.976 ↔ 25`, `24 ↔ 25`, `1.001 ↔ 0.999`)
    /// in addition to `1.0` (default: `true`).
    pub detect_fps_drift: bool,
    /// Detect mid-movie scene cuts / commercial breaks via sliding-window offset analysis
    /// (default: `true`).
    pub detect_mid_movie_cuts: bool,
    /// Maximum global offset search radius in milliseconds (default: `600_000` = ±10 minutes).
    pub max_offset_ms: i64,
    /// Maximum local offset jump search radius around the global estimate for mid-movie cuts
    /// in milliseconds (default: `120_000` = ±2 minutes).
    pub max_cut_jump_ms: i64,
    /// Minimum offset difference (ms) between consecutive acts to trigger a piecewise cut
    /// instead of a smooth global fit (default: `600` ms).
    pub cut_jump_threshold_ms: i64,
    /// Minimum post-sync continuous overlap F1 required to accept the alignment (default: `0.25`).
    /// Prevents corrupting a subtitle when an unrelated reference file is accidentally supplied.
    pub min_confidence: f64,
    /// Optional fine per-cue snapping radius (ms) to matched reference edges after alignment
    /// (`0` = disabled, default: `0`).
    pub snap_threshold_ms: i64,
    /// When `true`, computes the full [`ReferenceSyncReport`] without mutating `target`.
    pub dry_run: bool,
}

impl Default for ReferenceSyncOptions {
    fn default() -> Self {
        Self {
            detect_fps_drift: true,
            detect_mid_movie_cuts: true,
            max_offset_ms: 600_000,
            max_cut_jump_ms: 120_000,
            cut_jump_threshold_ms: 600,
            min_confidence: 0.25,
            snap_threshold_ms: 0,
            dry_run: false,
        }
    }
}

/// Detailed diagnostic report produced by [`sync_via_other_subtitle`].
#[derive(Debug, Clone)]
pub struct ReferenceSyncReport {
    /// Whether global linear or piecewise cut alignment was selected.
    pub mode: ReferenceSyncMode,
    /// Detected playback speed ratio (`1.0` = no FPS change).
    pub detected_scale: f64,
    /// Primary/average offset applied in milliseconds.
    pub global_offset_ms: f64,
    /// Continuous speech-activity F1 overlap before synchronization (`0.0..=1.0`).
    pub before_score: f64,
    /// Continuous speech-activity F1 overlap after synchronization (`0.0..=1.0`).
    pub confidence: f64,
    /// Number of target cues aligned closely to a reference cue.
    pub matched_cues: usize,
    /// Number of mid-movie offset discontinuities (commercial breaks / cuts) detected.
    pub detected_cuts: usize,
    /// Number of target cues whose timestamps changed.
    pub cues_adjusted: usize,
    /// Derived `(old_timestamp, new_timestamp)` anchors describing the synchronization.
    pub anchors: Vec<(Timestamp, Timestamp)>,
}

#[derive(Clone, Copy)]
struct Span {
    cue_idx: usize,
    start: i64,
    end: i64,
}

impl Span {
    #[inline]
    fn dur(self) -> i64 {
        (self.end - self.start).max(1)
    }
}

/// Computes exact continuous speech-activity Dice/F1 overlap (`0.0..=1.0`) between two
/// subtitles via an `O(N + M)` two-pointer sweep (zero quantization error).
pub fn interval_overlap_f1(a: &Subtitle, b: &Subtitle) -> f64 {
    let sa = extract_active_spans(a);
    let sb = extract_active_spans(b);
    let ia = merge_intervals(&sa);
    let ib = merge_intervals(&sb);
    merged_interval_f1(&ia, &ib)
}

/// Automatically synchronizes `target` to match the timing of `reference` (e.g. syncing a
/// Persian subtitle to a synced English reference track).
pub fn sync_via_other_subtitle(
    target: &mut Subtitle,
    reference: &Subtitle,
    opts: &ReferenceSyncOptions,
) -> Result<ReferenceSyncReport> {
    let t_spans = extract_active_spans(target);
    let r_spans = extract_active_spans(reference);
    if t_spans.len() < 2 || r_spans.len() < 2 {
        return Err(SubError::InvalidArgument(
            "sync_via_other_subtitle requires at least 2 non-comment cues in both target and reference"
                .into(),
        ));
    }

    let r_merged = merge_intervals(&r_spans);
    let before_score = merged_interval_f1(&merge_intervals(&t_spans), &r_merged);

    // -------------------------------------------------------------------------
    // STAGE 1: Coarse global scale + offset search (Hough voting + exact F1)
    // -------------------------------------------------------------------------
    let candidate_scales: Vec<f64> = if opts.detect_fps_drift {
        vec![
            1.0,
            25.0 / (24_000.0 / 1001.0), // 23.976 -> 25 PAL speedup (~1.042709)
            (24_000.0 / 1001.0) / 25.0, // 25 -> 23.976 PAL slowdown (~0.95904)
            25.0 / 24.0,                // 24 -> 25
            24.0 / 25.0,                // 25 -> 24
            1001.0 / 1000.0,            // 24 -> 23.976 / 30 -> 29.97
            1000.0 / 1001.0,            // 23.976 -> 24 / 29.97 -> 30
        ]
    } else {
        vec![1.0]
    };

    let max_off_us = opts.max_offset_ms.abs().saturating_mul(1_000);
    let t_rep = sample_representative(&t_spans, 220);
    let r_rep = sample_representative(&r_spans, 220);

    let mut best_scale = 1.0f64;
    let mut best_offset_us = 0i64;
    let mut best_obj = -1.0f64;

    for &scale in &candidate_scales {
        let mut peaks = hough_top_offsets(&t_rep, &r_rep, scale, max_off_us, 250_000, 4);
        if (scale - 1.0).abs() < 1e-9 && !peaks.contains(&0) {
            peaks.push(0);
        }
        for peak in peaks {
            let (refined_off, obj) =
                refine_offset(&t_spans, &r_spans, &r_merged, scale, peak, 600_000);
            // Slight tie-breaker favoring `scale == 1.0` when scores are virtually identical.
            let adj_obj = if (scale - 1.0).abs() < 1e-9 {
                obj + 0.003
            } else {
                obj
            };
            if adj_obj > best_obj {
                best_obj = adj_obj;
                best_scale = scale;
                best_offset_us = refined_off;
            }
        }
    }

    // Refine global linear fit via robust IRLS on matched inlier cue pairs.
    let global_linear = refine_global_linear(&t_spans, &r_spans, best_scale, best_offset_us);
    let global_transformed = transform_spans_linear(&t_spans, global_linear);
    let global_f1 = merged_interval_f1(&merge_intervals(&global_transformed), &r_merged);

    // -------------------------------------------------------------------------
    // STAGE 2: Sliding-window mid-movie cut / commercial-break detection
    // -------------------------------------------------------------------------
    let mut chosen_mode = ReferenceSyncMode::GlobalLinear;
    let mut final_spans = global_transformed;
    let mut final_f1 = global_f1;
    let mut detected_cuts = 0usize;
    let mut anchors: Vec<(Timestamp, Timestamp)> = vec![
        (
            Timestamp::from_micros(t_spans[0].start),
            global_linear.map(Timestamp::from_micros(t_spans[0].start)),
        ),
        (
            Timestamp::from_micros(t_spans[t_spans.len() - 1].start),
            global_linear.map(Timestamp::from_micros(t_spans[t_spans.len() - 1].start)),
        ),
    ];

    if opts.detect_mid_movie_cuts
        && t_spans.len() >= 12
        && let Some(pw) = detect_piecewise_regimes(
            &t_spans,
            &r_spans,
            &r_merged,
            best_scale,
            best_offset_us,
            opts,
        )
        && pw.f1 > global_f1 + 0.04
    {
        chosen_mode = ReferenceSyncMode::PiecewiseCuts;
        final_spans = pw.transformed;
        final_f1 = pw.f1;
        detected_cuts = pw.cuts;
        anchors = pw.anchors;
    }

    if final_f1 < opts.min_confidence {
        return Err(SubError::InvalidArgument(format!(
            "sync_via_other_subtitle low alignment confidence ({:.1}% < {:.1}%): subtitles may not belong to the same media",
            final_f1 * 100.0,
            opts.min_confidence * 100.0
        )));
    }

    // -------------------------------------------------------------------------
    // STAGE 3: Optional per-cue reference edge snapping
    // -------------------------------------------------------------------------
    if opts.snap_threshold_ms > 0 {
        snap_spans_to_reference(
            &mut final_spans,
            &r_spans,
            opts.snap_threshold_ms.saturating_mul(1_000),
        );
        final_f1 = merged_interval_f1(&merge_intervals(&final_spans), &r_merged);
    }

    let matched_cues = count_matched_cues(&final_spans, &r_spans, 400_000);
    let mut cues_adjusted = 0usize;
    for (orig, mapped) in t_spans.iter().zip(final_spans.iter()) {
        if orig.start != mapped.start || orig.end != mapped.end {
            cues_adjusted += 1;
        }
    }

    // Apply timestamps to `target` unless dry_run.
    if !opts.dry_run {
        for mapped in &final_spans {
            let cue = &mut target.cues[mapped.cue_idx];
            let s = mapped.start.max(0);
            let e = mapped.end.max(s + 1_000);
            cue.start = Timestamp::from_micros(s);
            cue.end = Timestamp::from_micros(e);
        }
    }

    let avg_offset_ms = if !final_spans.is_empty() {
        let sum: f64 = t_spans
            .iter()
            .zip(final_spans.iter())
            .map(|(o, m)| (m.start as f64 - o.start as f64 * best_scale) / 1000.0)
            .sum();
        sum / final_spans.len() as f64
    } else {
        best_offset_us as f64 / 1000.0
    };

    Ok(ReferenceSyncReport {
        mode: chosen_mode,
        detected_scale: if chosen_mode == ReferenceSyncMode::GlobalLinear {
            global_linear.scale
        } else {
            best_scale
        },
        global_offset_ms: avg_offset_ms,
        before_score,
        confidence: final_f1,
        matched_cues,
        detected_cuts,
        cues_adjusted,
        anchors,
    })
}

// =========================================================================
// Internal Helpers
// =========================================================================

fn extract_active_spans(sub: &Subtitle) -> Vec<Span> {
    sub.cues
        .iter()
        .enumerate()
        .filter(|(_, c)| !c.is_comment && c.end > c.start)
        .map(|(cue_idx, c)| Span {
            cue_idx,
            start: c.start.as_micros(),
            end: c.end.as_micros(),
        })
        .collect()
}

fn merge_intervals(spans: &[Span]) -> Vec<(i64, i64)> {
    if spans.is_empty() {
        return Vec::new();
    }
    let mut raw: Vec<(i64, i64)> = spans.iter().map(|s| (s.start, s.end)).collect();
    raw.sort_unstable_by_key(|&(s, e)| (s, e));
    let mut out: Vec<(i64, i64)> = Vec::with_capacity(raw.len());
    for (s, e) in raw {
        if let Some(last) = out.last_mut()
            && s <= last.1
        {
            last.1 = last.1.max(e);
        } else {
            out.push((s, e));
        }
    }
    out
}

fn merged_interval_f1(a: &[(i64, i64)], b: &[(i64, i64)]) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let total_a: i128 = a.iter().map(|&(s, e)| (e - s).max(0) as i128).sum();
    let total_b: i128 = b.iter().map(|&(s, e)| (e - s).max(0) as i128).sum();
    if total_a + total_b == 0 {
        return 0.0;
    }
    let mut inter: i128 = 0;
    let mut i = 0usize;
    let mut j = 0usize;
    while i < a.len() && j < b.len() {
        let lo = a[i].0.max(b[j].0);
        let hi = a[i].1.min(b[j].1);
        if hi > lo {
            inter += (hi - lo) as i128;
        }
        if a[i].1 < b[j].1 {
            i += 1;
        } else {
            j += 1;
        }
    }
    (2.0 * inter as f64) / ((total_a + total_b) as f64)
}

fn merged_interval_recall_on_a(a: &[(i64, i64)], b: &[(i64, i64)]) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let total_a: i128 = a.iter().map(|&(s, e)| (e - s).max(0) as i128).sum();
    if total_a == 0 {
        return 0.0;
    }
    let mut inter: i128 = 0;
    let mut i = 0usize;
    let mut j = 0usize;
    while i < a.len() && j < b.len() {
        let lo = a[i].0.max(b[j].0);
        let hi = a[i].1.min(b[j].1);
        if hi > lo {
            inter += (hi - lo) as i128;
        }
        if a[i].1 < b[j].1 {
            i += 1;
        } else {
            j += 1;
        }
    }
    (inter as f64) / (total_a as f64)
}

fn sample_representative(spans: &[Span], max_n: usize) -> Vec<Span> {
    if spans.len() <= max_n {
        return spans.to_vec();
    }
    let mut out = Vec::with_capacity(max_n);
    for k in 0..max_n {
        let idx = (k * (spans.len() - 1)) / (max_n - 1);
        out.push(spans[idx]);
    }
    out
}

/// Generalized Hough offset voting over `(target, reference)` pairs at candidate `scale`.
fn hough_top_offsets(
    target: &[Span],
    reference: &[Span],
    scale: f64,
    max_offset_us: i64,
    bin_us: i64,
    top_k: usize,
) -> Vec<i64> {
    use std::collections::BTreeMap;
    let mut hist: BTreeMap<i64, f64> = BTreeMap::new();

    for t in target {
        let ts = (t.start as f64 * scale).round() as i64;
        let td = (t.dur() as f64 * scale).round() as i64;
        for r in reference {
            let delta = r.start - ts;
            if delta.abs() > max_offset_us {
                continue;
            }
            let dur_diff = (r.dur() - td).abs() as f64;
            let weight = 1.0 + 1.0 / (1.0 + dur_diff / 400_000.0);
            let bin = delta.div_euclid(bin_us);
            *hist.entry(bin).or_insert(0.0) += weight;
            *hist.entry(bin - 1).or_insert(0.0) += weight * 0.5;
            *hist.entry(bin + 1).or_insert(0.0) += weight * 0.5;
        }
    }

    let mut ranked: Vec<(i64, f64)> = hist.into_iter().collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1));

    // Non-maximum suppression: keep distinct peaks at least 1.5s apart.
    let mut peaks = Vec::new();
    let min_sep_bins = (1_500_000 / bin_us).max(2);
    for (bin, _) in ranked {
        if peaks
            .iter()
            .all(|&prev_bin: &i64| (bin - prev_bin).abs() >= min_sep_bins)
        {
            peaks.push(bin);
            if peaks.len() >= top_k {
                break;
            }
        }
    }
    peaks
        .into_iter()
        .map(|b| b * bin_us + bin_us / 2)
        .collect()
}

fn eval_transform_objective(
    t_spans: &[Span],
    r_spans: &[Span],
    r_merged: &[(i64, i64)],
    scale: f64,
    offset_us: i64,
    use_recall_only: bool,
) -> f64 {
    let shifted: Vec<Span> = t_spans
        .iter()
        .map(|s| Span {
            cue_idx: s.cue_idx,
            start: (s.start as f64 * scale).round() as i64 + offset_us,
            end: (s.end as f64 * scale).round() as i64 + offset_us,
        })
        .collect();
    let t_merged = merge_intervals(&shifted);
    let overlap = if use_recall_only {
        merged_interval_recall_on_a(&t_merged, r_merged)
    } else {
        merged_interval_f1(&t_merged, r_merged)
    };
    let onset = onset_alignment_score(&shifted, r_spans, 250_000);
    overlap + 0.35 * onset
}

fn onset_alignment_score(shifted: &[Span], reference: &[Span], tol_us: i64) -> f64 {
    if shifted.is_empty() || reference.is_empty() {
        return 0.0;
    }
    let mut sum = 0.0f64;
    let mut j = 0usize;
    for s in shifted {
        while j + 1 < reference.len() && reference[j + 1].start <= s.start {
            j += 1;
        }
        let mut best_dist = (reference[j].start - s.start).abs();
        if j + 1 < reference.len() {
            best_dist = best_dist.min((reference[j + 1].start - s.start).abs());
        }
        if best_dist <= tol_us {
            sum += 1.0 - (best_dist as f64 / tol_us as f64);
        }
    }
    sum / shifted.len() as f64
}

fn refine_offset(
    t_spans: &[Span],
    r_spans: &[Span],
    r_merged: &[(i64, i64)],
    scale: f64,
    initial_offset_us: i64,
    initial_radius_us: i64,
) -> (i64, f64) {
    refine_offset_mode(
        t_spans,
        r_spans,
        r_merged,
        scale,
        initial_offset_us,
        initial_radius_us,
        false,
    )
}

fn refine_offset_mode(
    t_spans: &[Span],
    r_spans: &[Span],
    r_merged: &[(i64, i64)],
    scale: f64,
    initial_offset_us: i64,
    initial_radius_us: i64,
    use_recall_only: bool,
) -> (i64, f64) {
    let mut best_off = initial_offset_us;
    let mut best_val =
        eval_transform_objective(t_spans, r_spans, r_merged, scale, best_off, use_recall_only);

    let stages = [
        (initial_radius_us, (initial_radius_us / 12).max(25_000)),
        (60_000, 10_000),
        (12_000, 2_000),
    ];
    for (radius, step) in stages {
        let center = best_off;
        let mut off = center - radius;
        while off <= center + radius {
            let val = eval_transform_objective(t_spans, r_spans, r_merged, scale, off, use_recall_only);
            if val > best_val {
                best_val = val;
                best_off = off;
            }
            off += step;
        }
    }
    (best_off, best_val)
}

/// Refines a global linear transform via robust outlier-rejected least-squares over matched
/// `(target_start, ref_start)` pairs.
fn refine_global_linear(
    t_spans: &[Span],
    r_spans: &[Span],
    scale: f64,
    offset_us: i64,
) -> LinearSync {
    let base = LinearSync {
        scale,
        offset_us: offset_us as f64,
    };
    let mut pairs: Vec<(Timestamp, Timestamp)> = Vec::new();
    let tol_us = 350_000i64;

    for t in t_spans {
        let pred = base.map(Timestamp::from_micros(t.start)).as_micros();
        if let Some(best_r) = find_nearest_ref_start(r_spans, pred, tol_us) {
            pairs.push((Timestamp::from_micros(t.start), Timestamp::from_micros(best_r)));
        }
    }
    if pairs.len() < 4 {
        return base;
    }

    // 2 rounds of IRLS outlier trimming so misaligned cues cannot tilt the slope.
    let mut model = match LinearSync::fit_points(&pairs) {
        Ok(m) if (m.scale / scale - 1.0).abs() < 0.015 => m,
        _ => return base,
    };
    let inliers: Vec<(Timestamp, Timestamp)> = pairs
        .into_iter()
        .filter(|&(x, y)| (model.map(x).as_micros() - y.as_micros()).abs() <= 150_000)
        .collect();
    if inliers.len() >= 4
        && let Ok(refined) = LinearSync::fit_points(&inliers)
        && (refined.scale / scale - 1.0).abs() < 0.015
    {
        model = refined;
    }
    model
}

fn find_nearest_ref_start(r_spans: &[Span], target_us: i64, tol_us: i64) -> Option<i64> {
    let idx = r_spans.partition_point(|r| r.start < target_us);
    let mut best: Option<(i64, i64)> = None;
    for cand in [idx.checked_sub(1).and_then(|i| r_spans.get(i)), r_spans.get(idx)]
        .into_iter()
        .flatten()
    {
        let d = (cand.start - target_us).abs();
        if d <= tol_us && best.is_none_or(|(bd, _)| d < bd) {
            best = Some((d, cand.start));
        }
    }
    best.map(|(_, s)| s)
}

fn transform_spans_linear(spans: &[Span], model: LinearSync) -> Vec<Span> {
    spans
        .iter()
        .map(|s| Span {
            cue_idx: s.cue_idx,
            start: model.map(Timestamp::from_micros(s.start)).as_micros(),
            end: model.map(Timestamp::from_micros(s.end)).as_micros(),
        })
        .collect()
}

struct PiecewiseResult {
    transformed: Vec<Span>,
    f1: f64,
    cuts: usize,
    anchors: Vec<(Timestamp, Timestamp)>,
}

/// Sliding-window regime detection + exact DP split-point localization for mid-movie cuts
/// and commercial breaks.
fn detect_piecewise_regimes(
    t_spans: &[Span],
    r_spans: &[Span],
    r_merged: &[(i64, i64)],
    scale: f64,
    global_offset_us: i64,
    opts: &ReferenceSyncOptions,
) -> Option<PiecewiseResult> {
    let n = t_spans.len();
    let win_size = (n / 8).clamp(5, 25);
    let step = (win_size / 2).max(3);
    let jump_radius_us = opts.max_cut_jump_ms.abs().saturating_mul(1_000);
    let jump_thresh_us = opts.cut_jump_threshold_ms.abs().saturating_mul(1_000);

    #[derive(Clone)]
    struct WindowEst {
        start_idx: usize,
        end_idx: usize,
        offset_us: i64,
        recall: f64,
    }

    let mut windows: Vec<WindowEst> = Vec::new();
    let mut w_start = 0usize;
    while w_start < n {
        let w_end = (w_start + win_size).min(n);
        if w_end - w_start < 3 {
            break;
        }
        let slice = &t_spans[w_start..w_end];
        let win_min_t = (slice[0].start as f64 * scale).round() as i64 + global_offset_us - jump_radius_us;
        let win_max_t = (slice[slice.len() - 1].end as f64 * scale).round() as i64
            + global_offset_us
            + jump_radius_us;

        // Slice nearby reference spans for fast local Hough voting.
        let r_lo = r_spans.partition_point(|r| r.end < win_min_t);
        let r_hi = r_spans.partition_point(|r| r.start <= win_max_t);
        let r_local = &r_spans[r_lo..r_hi];

        if !r_local.is_empty() {
            let local_max_off = global_offset_us.abs() + jump_radius_us;
            let mut peaks = hough_top_offsets(slice, r_local, scale, local_max_off, 250_000, 3);
            if !peaks.contains(&global_offset_us) {
                peaks.push(global_offset_us);
            }
            let mut best_off = global_offset_us;
            let mut best_obj = -1.0f64;
            for p in peaks {
                if (p - global_offset_us).abs() > jump_radius_us {
                    continue;
                }
                let (off, obj) = refine_offset_mode(slice, r_local, r_merged, scale, p, 400_000, true);
                if obj > best_obj {
                    best_obj = obj;
                    best_off = off;
                }
            }
            let shifted: Vec<Span> = slice
                .iter()
                .map(|s| Span {
                    cue_idx: s.cue_idx,
                    start: (s.start as f64 * scale).round() as i64 + best_off,
                    end: (s.end as f64 * scale).round() as i64 + best_off,
                })
                .collect();
            let recall = merged_interval_recall_on_a(&merge_intervals(&shifted), r_merged);
            if recall >= 0.45 {
                windows.push(WindowEst {
                    start_idx: w_start,
                    end_idx: w_end,
                    offset_us: best_off,
                    recall,
                });
            }
        }
        if w_end == n {
            break;
        }
        w_start += step;
    }

    if windows.len() < 2 {
        return None;
    }

    // Group consecutive windows whose offsets stay within `jump_thresh_us` into distinct acts.
    #[derive(Clone)]
    struct Regime {
        start_idx: usize,
        end_idx: usize,
        offset_us: i64,
        offsets: Vec<(i64, f64)>,
    }

    let mut regimes: Vec<Regime> = Vec::new();
    for w in windows {
        if let Some(last) = regimes.last_mut()
            && (w.offset_us - last.offset_us).abs() < jump_thresh_us
        {
            last.end_idx = last.end_idx.max(w.end_idx);
            last.offsets.push((w.offset_us, w.recall));
            let wsum: f64 = last.offsets.iter().map(|&(_, r)| r).sum();
            let mean: f64 = last.offsets.iter().map(|&(o, r)| o as f64 * r).sum::<f64>() / wsum;
            last.offset_us = mean.round() as i64;
        } else {
            regimes.push(Regime {
                start_idx: w.start_idx,
                end_idx: w.end_idx,
                offset_us: w.offset_us,
                offsets: vec![(w.offset_us, w.recall)],
            });
        }
    }

    // Prune isolated single-window boundary artifacts when > 2 regimes exist so a straddling
    // transition window never splits one true cut into two false cuts.
    if regimes.len() > 2 {
        let mut pruned: Vec<Regime> = Vec::with_capacity(regimes.len());
        for (i, r) in regimes.iter().enumerate() {
            let is_interior_singleton =
                i > 0 && i + 1 < regimes.len() && r.offsets.len() == 1;
            if !is_interior_singleton {
                if let Some(last) = pruned.last_mut()
                    && (r.offset_us - last.offset_us).abs() < jump_thresh_us
                {
                    last.end_idx = last.end_idx.max(r.end_idx);
                    continue;
                }
                pruned.push(r.clone());
            }
        }
        regimes = pruned;
    }

    if regimes.len() < 2 {
        return None;
    }

    // Find exact optimal split cue index between every adjacent pair of regimes!
    let mut split_indices = vec![0usize];
    for i in 0..regimes.len() - 1 {
        let lo = regimes[i].start_idx.max(*split_indices.last().unwrap_or(&0));
        let hi = regimes[i + 1].end_idx.min(n);
        let off_a = regimes[i].offset_us;
        let off_b = regimes[i + 1].offset_us;

        // Precompute per-cue match score under regime A vs regime B for `k in lo..hi`.
        let scores_a: Vec<f64> = (lo..hi)
            .map(|idx| single_cue_alignment_score(t_spans[idx], r_spans, scale, off_a))
            .collect();
        let scores_b: Vec<f64> = (lo..hi)
            .map(|idx| single_cue_alignment_score(t_spans[idx], r_spans, scale, off_b))
            .collect();

        let len = hi - lo;
        let mut prefix_a = vec![0.0f64; len + 1];
        for p in 0..len {
            prefix_a[p + 1] = prefix_a[p] + scores_a[p];
        }
        let mut suffix_b = vec![0.0f64; len + 1];
        for p in (0..len).rev() {
            suffix_b[p] = suffix_b[p + 1] + scores_b[p];
        }

        let mut best_k = lo + len / 2;
        let mut best_total = -1.0f64;
        for rel in 1..len {
            let total = prefix_a[rel] + suffix_b[rel];
            if total > best_total {
                best_total = total;
                best_k = lo + rel;
            }
        }
        split_indices.push(best_k);
    }
    split_indices.push(n);

    // Refine each act's offset over its exact cue slice and produce final spans + anchors.
    let mut transformed = Vec::with_capacity(n);
    let mut anchors = Vec::new();
    let mut actual_cuts = 0usize;
    let mut prev_refined_off: Option<i64> = None;

    for (ri, regime) in regimes.iter().enumerate() {
        let seg_lo = split_indices[ri];
        let seg_hi = split_indices[ri + 1];
        if seg_lo >= seg_hi {
            continue;
        }
        let slice = &t_spans[seg_lo..seg_hi];
        let (refined_off, _) =
            refine_offset_mode(slice, r_spans, r_merged, scale, regime.offset_us, 400_000, true);
        if let Some(po) = prev_refined_off
            && (refined_off - po).abs() >= jump_thresh_us
        {
            actual_cuts += 1;
        }
        prev_refined_off = Some(refined_off);

        let act_model = refine_global_linear(slice, r_spans, scale, refined_off);
        for s in slice {
            let ns = act_model.map(Timestamp::from_micros(s.start)).as_micros();
            let ne = act_model.map(Timestamp::from_micros(s.end)).as_micros();
            transformed.push(Span {
                cue_idx: s.cue_idx,
                start: ns,
                end: ne,
            });
        }
        anchors.push((
            Timestamp::from_micros(slice[0].start),
            act_model.map(Timestamp::from_micros(slice[0].start)),
        ));
        if slice.len() > 1 {
            anchors.push((
                Timestamp::from_micros(slice[slice.len() - 1].start),
                act_model.map(Timestamp::from_micros(slice[slice.len() - 1].start)),
            ));
        }
    }

    if actual_cuts == 0 || transformed.len() != n {
        return None;
    }

    let f1 = merged_interval_f1(&merge_intervals(&transformed), r_merged);
    Some(PiecewiseResult {
        transformed,
        f1,
        cuts: actual_cuts,
        anchors,
    })
}

fn single_cue_alignment_score(t: Span, r_spans: &[Span], scale: f64, offset_us: i64) -> f64 {
    let s = (t.start as f64 * scale).round() as i64 + offset_us;
    let e = (t.end as f64 * scale).round() as i64 + offset_us;
    let dur = (e - s).max(1) as f64;
    let idx = r_spans.partition_point(|r| r.end < s);
    let mut inter = 0i64;
    let mut best_onset_dist = i64::MAX;
    let mut k = idx;
    while k < r_spans.len() && r_spans[k].start <= e + 250_000 {
        let lo = s.max(r_spans[k].start);
        let hi = e.min(r_spans[k].end);
        if hi > lo {
            inter += hi - lo;
        }
        best_onset_dist = best_onset_dist.min((r_spans[k].start - s).abs());
        k += 1;
    }
    let cov = (inter as f64 / dur).clamp(0.0, 1.0);
    let onset = if best_onset_dist <= 250_000 {
        1.0 - (best_onset_dist as f64 / 250_000.0)
    } else {
        0.0
    };
    cov + 0.35 * onset
}

fn count_matched_cues(aligned: &[Span], r_spans: &[Span], tol_us: i64) -> usize {
    aligned
        .iter()
        .filter(|s| find_nearest_ref_start(r_spans, s.start, tol_us).is_some())
        .count()
}

fn snap_spans_to_reference(spans: &mut [Span], r_spans: &[Span], tol_us: i64) {
    let min_gap_us = 40_000i64;
    for i in 0..spans.len() {
        let mut s = spans[i].start;
        let mut e = spans[i].end;
        if let Some(ns) = find_nearest_ref_start(r_spans, s, tol_us) {
            s = ns;
        }
        // Snap end to nearest reference cue end within tol_us.
        let idx = r_spans.partition_point(|r| r.end < e);
        let mut best_e: Option<(i64, i64)> = None;
        for cand in [idx.checked_sub(1).and_then(|k| r_spans.get(k)), r_spans.get(idx)]
            .into_iter()
            .flatten()
        {
            let d = (cand.end - e).abs();
            if d <= tol_us && best_e.is_none_or(|(bd, _)| d < bd) {
                best_e = Some((d, cand.end));
            }
        }
        if let Some((_, ne)) = best_e {
            e = ne;
        }
        if i > 0 {
            let floor = spans[i - 1].end + min_gap_us;
            if s < floor {
                s = spans[i].start.max(floor);
            }
        }
        if e > s + 100_000 {
            spans[i].start = s;
            spans[i].end = e;
        }
    }
}
