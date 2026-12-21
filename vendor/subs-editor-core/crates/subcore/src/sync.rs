//! Precision synchronization and timing tools.
//!
//! Includes:
//! - Constant offset shifting (all cues or selected range)
//! - Exact rational frame-rate conversion (zero floating-point drift)
//! - Two-point and multi-point least-squares linear drift sync (`t' = a*t + b`)
//! - Shot-change snapping (align cue edges to video scene cuts)
//! - Duration scaling / stretch

use crate::error::{Result, SubError};
use crate::model::Subtitle;
use crate::time::{FrameRate, Timestamp};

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
