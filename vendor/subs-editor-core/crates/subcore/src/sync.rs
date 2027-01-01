//! Precision synchronization and timing tools.
//!
//! Includes:
//! - Constant offset shifting (all cues or selected range)
//! - Exact rational frame-rate conversion (zero floating-point drift)
//! - Two-point and multi-point least-squares linear drift sync (`t' = a*t + b`)
//! - **Piecewise multi-point sync** ([`PiecewiseSync`]) with commercial-break duration protection
//! - **Automatic reference-subtitle synchronization** (`sync_via_other_subtitle` in [`crate::autosync`])
//! - Shot-change snapping (align cue edges to video scene cuts)
//! - Short-gap bridging

use crate::error::{Result, SubError};
use crate::model::Subtitle;
use crate::time::{FrameRate, Timestamp};

pub use crate::autosync::{
    ReferenceSyncMode, ReferenceSyncOptions, ReferenceSyncReport, interval_overlap_f1,
    sync_via_other_subtitle,
};

/// Shifts every cue in `sub` by `delta` (positive moves later, negative moves earlier).
pub fn shift_all(sub: &mut Subtitle, delta: Timestamp) {
    for cue in &mut sub.cues {
        cue.shift(delta);
    }
}

/// Shifts cues within the inclusive 0-based index range `[from, to]`.
pub fn shift_range(sub: &mut Subtitle, from: usize, to: usize, delta: Timestamp) {
    let end = to.min(sub.cues.len().saturating_sub(1));
    if from > end || sub.cues.is_empty() {
        return;
    }
    for cue in &mut sub.cues[from..=end] {
        cue.shift(delta);
    }
}

/// Converts subtitle timing from `source_fps` to `target_fps` using exact rational math.
pub fn change_frame_rate(sub: &mut Subtitle, source_fps: FrameRate, target_fps: FrameRate) -> Result<()> {
    let (num, den) = source_fps.conversion_ratio(target_fps);
    for cue in &mut sub.cues {
        cue.start = cue.start.scale_ratio(num, den)?;
        cue.end = cue.end.scale_ratio(num, den)?;
    }
    sub.frame_rate = Some(target_fps);
    Ok(())
}

/// Linear synchronization parameters `t' = scale * t + offset_us`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LinearSync {
    /// Multiplicative drift factor (1.0 = no drift).
    pub scale: f64,
    /// Additive offset in microseconds.
    pub offset_us: f64,
}

impl LinearSync {
    /// Fits an exact line through two sync points `(old_1 -> new_1)` and `(old_2 -> new_2)`.
    pub fn from_two_points(
        old_1: Timestamp,
        new_1: Timestamp,
        old_2: Timestamp,
        new_2: Timestamp,
    ) -> Result<Self> {
        Self::fit_points(&[(old_1, new_1), (old_2, new_2)])
    }

    /// Fits a least-squares linear transform `t' = a*t + b` from 2 or more `(old, new)` anchor pairs.
    ///
    /// Outperforms standard two-point sync when several dialog anchors are available
    /// because measurement noise averages out across all anchors.
    pub fn fit_points(points: &[(Timestamp, Timestamp)]) -> Result<Self> {
        if points.len() < 2 {
            return Err(SubError::InvalidArgument(
                "linear sync requires at least 2 anchor points".into(),
            ));
        }
        let n = points.len() as f64;
        let mean_x = points.iter().map(|(x, _)| x.as_micros() as f64).sum::<f64>() / n;
        let mean_y = points.iter().map(|(_, y)| y.as_micros() as f64).sum::<f64>() / n;

        let mut sxx = 0.0;
        let mut sxy = 0.0;
        for (x, y) in points {
            let dx = x.as_micros() as f64 - mean_x;
            let dy = y.as_micros() as f64 - mean_y;
            sxx += dx * dx;
            sxy += dx * dy;
        }
        if sxx.abs() < 1e-9 {
            return Err(SubError::InvalidArgument(
                "sync anchor source timestamps must not all be identical".into(),
            ));
        }
        let scale = sxy / sxx;
        if !scale.is_finite() || scale <= 0.0 {
            return Err(SubError::InvalidArgument(format!(
                "invalid computed sync scale: {scale}"
            )));
        }
        let offset_us = mean_y - scale * mean_x;
        Ok(Self { scale, offset_us })
    }

    /// Applies this transform to a single timestamp.
    #[inline]
    pub fn map(self, t: Timestamp) -> Timestamp {
        Timestamp::from_micros((t.as_micros() as f64 * self.scale + self.offset_us).round() as i64)
    }

    /// Applies this transform to every cue in `sub`.
    pub fn apply(self, sub: &mut Subtitle) {
        for cue in &mut sub.cues {
            cue.start = self.map(cue.start);
            cue.end = self.map(cue.end);
        }
    }
}

/// Extrapolation strategy used by [`PiecewiseSync`] for timestamps before the first
/// anchor or after the last anchor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExtrapolationMode {
    /// Apply constant offset of the nearest boundary anchor (`t + (y_0 - x_0)` before first,
    /// `t + (y_last - x_last)` after last). Safest default when anchors span commercial cuts.
    #[default]
    ConstantOffset,
    /// Extend the slope of the first segment backward and the last segment forward (matches
    /// classic 2-point FPS drift extrapolation).
    EdgeSlope,
    /// Extend the overall global trend slope `(y_last - y_first) / (x_last - x_first)` beyond
    /// both ends — immune to local cut jumps near the start or end.
    GlobalTrend,
}

impl ExtrapolationMode {
    /// Parses an extrapolation mode name (case-insensitive).
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().replace('_', "-").as_str() {
            "constant" | "constant-offset" | "offset" => Some(Self::ConstantOffset),
            "edge" | "edge-slope" | "slope" => Some(Self::EdgeSlope),
            "global" | "global-trend" | "trend" => Some(Self::GlobalTrend),
            _ => None,
        }
    }
}

/// Multi-anchor **piecewise linear synchronization** (`t' = f(t)`).
///
/// Unlike [`LinearSync`] (which fits one global line across the whole movie),
/// `PiecewiseSync` passes **exactly** through every `(old_timestamp, new_timestamp)` anchor
/// and linearly interpolates each segment independently — ideal for movies with mid-film
/// commercial breaks, scene insertions, or varying drift.
///
/// When a segment exhibits an extreme step-jump slope (`< 0.75` or `> 1.35`, indicating a
/// commercial break or cut between two anchors), [`Self::apply`] automatically preserves
/// original cue durations instead of stretching cues across the cut.
#[derive(Debug, Clone, PartialEq)]
pub struct PiecewiseSync {
    anchors: Vec<(Timestamp, Timestamp)>,
    /// Extrapolation policy outside `[first_anchor, last_anchor]`.
    pub extrapolation: ExtrapolationMode,
    /// Clamp mapped cue timestamps to `>= 0` when applying to a [`Subtitle`] (default: `true`).
    pub clamp_non_negative: bool,
}

impl PiecewiseSync {
    /// Constructs a validated [`PiecewiseSync`] from 1 or more `(old, new)` anchor pairs.
    ///
    /// Anchors are sorted by source (`old`) timestamp. Contradictory duplicate source
    /// timestamps or non-monotonic target (`new`) timestamps return an error.
    pub fn from_anchors(
        points: &[(Timestamp, Timestamp)],
        extrapolation: ExtrapolationMode,
    ) -> Result<Self> {
        if points.is_empty() {
            return Err(SubError::InvalidArgument(
                "piecewise sync requires at least 1 anchor point".into(),
            ));
        }
        let mut sorted = points.to_vec();
        sorted.sort_by_key(|&(x, _)| x);

        let mut deduped: Vec<(Timestamp, Timestamp)> = Vec::with_capacity(sorted.len());
        for (x, y) in sorted {
            if let Some(&(px, py)) = deduped.last() {
                if x == px {
                    if y != py {
                        return Err(SubError::InvalidArgument(format!(
                            "conflicting sync anchors at source time {}",
                            x.format_srt()
                        )));
                    }
                    continue;
                }
                if y <= py {
                    return Err(SubError::InvalidArgument(format!(
                        "piecewise sync target timestamps must be strictly increasing ({} -> {})",
                        py.format_srt(),
                        y.format_srt()
                    )));
                }
            }
            deduped.push((x, y));
        }

        Ok(Self {
            anchors: deduped,
            extrapolation,
            clamp_non_negative: true,
        })
    }

    /// Builds a [`PiecewiseSync`] from 0-based `(cue_index, target_start_timestamp)` pairs
    /// (matching Subtitle Edit's Point Sync workflow).
    pub fn from_cue_anchors(
        sub: &Subtitle,
        cue_points: &[(usize, Timestamp)],
        extrapolation: ExtrapolationMode,
    ) -> Result<Self> {
        let mut pairs = Vec::with_capacity(cue_points.len());
        for &(idx, target_ts) in cue_points {
            let cue = sub.cues.get(idx).ok_or_else(|| {
                SubError::InvalidArgument(format!("sync anchor cue index out of range: {idx}"))
            })?;
            pairs.push((cue.start, target_ts));
        }
        Self::from_anchors(&pairs, extrapolation)
    }

    /// Returns the sorted `(old, new)` anchor pairs.
    pub fn anchors(&self) -> &[(Timestamp, Timestamp)] {
        &self.anchors
    }

    /// Returns the local slope `(dy / dx)` active at timestamp `t`.
    pub fn local_slope(&self, t: Timestamp) -> f64 {
        let k = self.anchors.len();
        if k == 1 {
            return 1.0;
        }
        let tu = t.as_micros();
        if tu < self.anchors[0].0.as_micros() {
            return match self.extrapolation {
                ExtrapolationMode::ConstantOffset => 1.0,
                ExtrapolationMode::EdgeSlope => segment_slope(self.anchors[0], self.anchors[1]),
                ExtrapolationMode::GlobalTrend => {
                    segment_slope(self.anchors[0], self.anchors[k - 1])
                }
            };
        }
        if tu >= self.anchors[k - 1].0.as_micros() {
            return match self.extrapolation {
                ExtrapolationMode::ConstantOffset => 1.0,
                ExtrapolationMode::EdgeSlope => {
                    segment_slope(self.anchors[k - 2], self.anchors[k - 1])
                }
                ExtrapolationMode::GlobalTrend => {
                    segment_slope(self.anchors[0], self.anchors[k - 1])
                }
            };
        }
        let pos = self.anchors.partition_point(|&(x, _)| x.as_micros() <= tu);
        let seg = pos.saturating_sub(1).min(k - 2);
        segment_slope(self.anchors[seg], self.anchors[seg + 1])
    }

    /// Maps a single timestamp through the piecewise linear function.
    /// Guarantees exact identity at every anchor: `map(x_i) == y_i`.
    pub fn map(&self, t: Timestamp) -> Timestamp {
        let k = self.anchors.len();
        let tu = t.as_micros();

        if k == 1 {
            let (x0, y0) = self.anchors[0];
            return Timestamp::from_micros(tu.saturating_add(y0.as_micros() - x0.as_micros()));
        }

        let (x0, y0) = self.anchors[0];
        let (xn, yn) = self.anchors[k - 1];

        if tu <= x0.as_micros() {
            if tu == x0.as_micros() {
                return y0;
            }
            let slope = self.local_slope(t);
            let mapped = y0.as_micros() as f64 + (tu - x0.as_micros()) as f64 * slope;
            return Timestamp::from_micros(mapped.round() as i64);
        }
        if tu >= xn.as_micros() {
            if tu == xn.as_micros() {
                return yn;
            }
            let slope = self.local_slope(t);
            let mapped = yn.as_micros() as f64 + (tu - xn.as_micros()) as f64 * slope;
            return Timestamp::from_micros(mapped.round() as i64);
        }

        let pos = self.anchors.partition_point(|&(x, _)| x.as_micros() <= tu);
        let seg = pos.saturating_sub(1).min(k - 2);
        let (xa, ya) = self.anchors[seg];
        let (xb, yb) = self.anchors[seg + 1];
        if tu == xa.as_micros() {
            return ya;
        }
        if tu == xb.as_micros() {
            return yb;
        }
        let frac = (tu - xa.as_micros()) as f64 / (xb.as_micros() - xa.as_micros()) as f64;
        let mapped = ya.as_micros() as f64 + frac * (yb.as_micros() - ya.as_micros()) as f64;
        Timestamp::from_micros(mapped.round() as i64)
    }

    /// Applies this piecewise transform to every cue in `sub`.
    ///
    /// Automatically preserves original cue durations on cues that fall inside an extreme
    /// cut/commercial-break segment (`slope < 0.75 || slope > 1.35`) so cues are never
    /// artificially stretched across a scene jump.
    pub fn apply(&self, sub: &mut Subtitle) {
        let n = sub.cues.len();
        let mut new_times: Vec<(i64, i64)> = Vec::with_capacity(n);

        for cue in &sub.cues {
            let orig_dur = (cue.end.as_micros() - cue.start.as_micros()).max(1_000);
            let s_slope = self.local_slope(cue.start);
            let e_slope = self.local_slope(cue.end);
            let extreme_jump = !(0.75..=1.35).contains(&s_slope)
                || !(0.75..=1.35).contains(&e_slope);

            let mut ns = self.map(cue.start).as_micros();
            let mut ne = if extreme_jump {
                ns.saturating_add(orig_dur)
            } else {
                self.map(cue.end).as_micros()
            };

            if self.clamp_non_negative && ns < 0 {
                let shift = -ns;
                ns = 0;
                ne = ne.saturating_add(shift);
            }
            if ne <= ns {
                ne = ns.saturating_add(orig_dur.max(1_000));
            }
            new_times.push((ns, ne));
        }

        // Prevent duration-preserved jump cues from overlapping the next cue.
        for i in 0..n.saturating_sub(1) {
            let next_start = new_times[i + 1].0;
            if new_times[i].1 > next_start && next_start > new_times[i].0 + 40_000 {
                new_times[i].1 = next_start - 40_000;
            }
        }

        for (cue, (ns, ne)) in sub.cues.iter_mut().zip(new_times) {
            cue.start = Timestamp::from_micros(ns);
            cue.end = Timestamp::from_micros(ne);
        }
    }
}

#[inline]
fn segment_slope(a: (Timestamp, Timestamp), b: (Timestamp, Timestamp)) -> f64 {
    let dx = (b.0.as_micros() - a.0.as_micros()) as f64;
    if dx.abs() < 1e-9 {
        1.0
    } else {
        (b.1.as_micros() - a.1.as_micros()) as f64 / dx
    }
}

/// Snaps cue start/end times to nearby video shot changes within `threshold` while
/// preserving a `min_gap` away from the cut (broadcast convention).
///
/// Returns the number of cue edges snapped.
pub fn snap_to_shot_changes(
    sub: &mut Subtitle,
    shot_changes: &[Timestamp],
    threshold: Timestamp,
    min_gap: Timestamp,
) -> usize {
    if shot_changes.is_empty() {
        return 0;
    }
    let mut sorted = shot_changes.to_vec();
    sorted.sort();
    let max_dist = threshold.as_micros().abs();
    let mut snapped = 0usize;

    for cue in &mut sub.cues {
        if let Some(cut) = nearest_timestamp(&sorted, cue.start, max_dist) {
            let new_start = cut + min_gap;
            if new_start < cue.end && new_start != cue.start {
                cue.start = new_start;
                snapped += 1;
            }
        }
        if let Some(cut) = nearest_timestamp(&sorted, cue.end, max_dist) {
            let new_end = cut - min_gap;
            if new_end > cue.start && new_end != cue.end {
                cue.end = new_end;
                snapped += 1;
            }
        }
    }
    snapped
}

fn nearest_timestamp(sorted: &[Timestamp], target: Timestamp, max_dist: i64) -> Option<Timestamp> {
    let idx = sorted.partition_point(|&t| t < target);
    let mut best: Option<(i64, Timestamp)> = None;
    for candidate in [idx.checked_sub(1).and_then(|i| sorted.get(i)), sorted.get(idx)]
        .into_iter()
        .flatten()
    {
        let dist = (candidate.as_micros() - target.as_micros()).abs();
        if dist <= max_dist && best.is_none_or(|(bd, _)| dist < bd) {
            best = Some((dist, *candidate));
        }
    }
    best.map(|(_, t)| t)
}

/// Extends or trims cue end times to close small gaps smaller than `max_close_gap`
/// down to `target_gap`.
pub fn bridge_short_gaps(
    sub: &mut Subtitle,
    max_close_gap: Timestamp,
    target_gap: Timestamp,
) -> usize {
    let mut adjusted = 0usize;
    for i in 0..sub.cues.len().saturating_sub(1) {
        let gap = sub.cues[i + 1].start - sub.cues[i].end;
        if gap > target_gap && gap <= max_close_gap {
            sub.cues[i].end = sub.cues[i + 1].start - target_gap;
            adjusted += 1;
        }
    }
    adjusted
}
