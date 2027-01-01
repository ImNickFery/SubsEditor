//! Quality-Control (QC) linter with Netflix, BBC, EBU, and Persian broadcast profiles.

use crate::model::Subtitle;
use crate::text_length::{TextLengthStrategy, chars_per_second_with, max_line_length_with};
use crate::time::Timestamp;

/// Severity level of a QC finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum QcSeverity {
    /// Advisory note.
    Info,
    /// Style or readability warning.
    Warning,
    /// Hard specification violation.
    Error,
}

/// Thresholds defining a subtitle delivery standard.
#[derive(Debug, Clone, PartialEq)]
pub struct QcProfile {
    /// Profile display name.
    pub name: &'static str,
    /// Maximum reading speed in characters per second (CPS).
    pub max_cps: f64,
    /// Maximum visible characters per line (CPL).
    pub max_cpl: usize,
    /// Maximum number of lines per cue.
    pub max_lines: usize,
    /// Minimum cue duration in milliseconds.
    pub min_duration_ms: i64,
    /// Maximum cue duration in milliseconds.
    pub max_duration_ms: i64,
    /// Minimum gap between consecutive cues in milliseconds.
    pub min_gap_ms: i64,
    /// Strategy for measuring visible character width (CPL) and reading speed (CPS).
    pub length_strategy: TextLengthStrategy,
}

impl QcProfile {
    /// Netflix Timed Text Style Guide (English default).
    pub const NETFLIX_EN: Self = Self {
        name: "Netflix EN",
        max_cps: 20.0,
        max_cpl: 42,
        max_lines: 2,
        min_duration_ms: 833,
        max_duration_ms: 7_000,
        min_gap_ms: 83,
        length_strategy: TextLengthStrategy::All,
    };

    /// Netflix Timed Text Style Guide (Persian / RTL — ignores Arabic/Persian harakat & tatweel).
    pub const NETFLIX_FA: Self = Self {
        name: "Netflix FA (RTL)",
        max_cps: 17.0,
        max_cpl: 42,
        max_lines: 2,
        min_duration_ms: 833,
        max_duration_ms: 7_000,
        min_gap_ms: 83,
        length_strategy: TextLengthStrategy::IgnoreArabicDiacritics,
    };

    /// Netflix Timed Text Style Guide (CJK — double-width CJK measurement).
    pub const NETFLIX_CJK: Self = Self {
        name: "Netflix CJK",
        max_cps: 12.0,
        max_cpl: 32,
        max_lines: 2,
        min_duration_ms: 833,
        max_duration_ms: 7_000,
        min_gap_ms: 83,
        length_strategy: TextLengthStrategy::Cjk,
    };

    /// BBC Subtitle Guidelines.
    pub const BBC: Self = Self {
        name: "BBC",
        max_cps: 17.0,
        max_cpl: 37,
        max_lines: 2,
        min_duration_ms: 1_200,
        max_duration_ms: 6_000,
        min_gap_ms: 40,
        length_strategy: TextLengthStrategy::All,
    };

    /// General broadcast / EBU relaxed preset.
    pub const EBU: Self = Self {
        name: "EBU",
        max_cps: 15.0,
        max_cpl: 40,
        max_lines: 2,
        min_duration_ms: 1_000,
        max_duration_ms: 6_000,
        min_gap_ms: 40,
        length_strategy: TextLengthStrategy::All,
    };

    /// Looks up a built-in profile by name.
    pub fn by_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().replace([' ', '_'], "-").as_str() {
            "netflix" | "netflix-en" => Some(Self::NETFLIX_EN),
            "netflix-fa" | "fa" | "persian" => Some(Self::NETFLIX_FA),
            "netflix-cjk" | "cjk" | "ja" | "zh" | "ko" => Some(Self::NETFLIX_CJK),
            "bbc" => Some(Self::BBC),
            "ebu" => Some(Self::EBU),
            _ => None,
        }
    }
}

impl Default for QcProfile {
    fn default() -> Self {
        Self::NETFLIX_EN
    }
}

/// A single issue reported by [`check_qc`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QcIssue {
    /// 1-based cue number.
    pub cue_number: usize,
    /// Issue severity.
    pub severity: QcSeverity,
    /// Machine-readable rule code (e.g. `qc.cps_high`, `qc.overlap`).
    pub code: &'static str,
    /// Human-readable message.
    pub message: String,
}

/// Summary statistics returned by [`check_qc`].
#[derive(Debug, Clone, Default)]
pub struct QcReport {
    /// All detected issues in cue order.
    pub issues: Vec<QcIssue>,
    /// Count of [`QcSeverity::Error`] issues.
    pub error_count: usize,
    /// Count of [`QcSeverity::Warning`] issues.
    pub warning_count: usize,
    /// Count of [`QcSeverity::Info`] issues.
    pub info_count: usize,
    /// Average CPS across all valid cues.
    pub avg_cps: f64,
    /// Maximum CPS observed.
    pub max_cps: f64,
}

/// Audits `sub` against the given [`QcProfile`].
pub fn check_qc(sub: &Subtitle, profile: &QcProfile) -> QcReport {
    let mut report = QcReport::default();
    let mut cps_sum = 0.0;
    let mut cps_count = 0usize;

    let min_dur = Timestamp::from_millis(profile.min_duration_ms);
    let max_dur = Timestamp::from_millis(profile.max_duration_ms);
    let min_gap = Timestamp::from_millis(profile.min_gap_ms);

    let mut push = |cue_number: usize, severity: QcSeverity, code: &'static str, message: String| {
        match severity {
            QcSeverity::Error => report.error_count += 1,
            QcSeverity::Warning => report.warning_count += 1,
            QcSeverity::Info => report.info_count += 1,
        }
        report.issues.push(QcIssue {
            cue_number,
            severity,
            code,
            message,
        });
    };

    for (i, cue) in sub.cues.iter().enumerate() {
        let num = i + 1;
        let dur = cue.duration();

        if cue.plain_text().trim().is_empty() {
            push(num, QcSeverity::Warning, "qc.empty_cue", "Cue contains no visible text".into());
        }

        if dur.as_micros() <= 0 {
            push(
                num,
                QcSeverity::Error,
                "qc.invalid_duration",
                format!("Non-positive duration: {} ms", dur.as_millis_rounded()),
            );
        } else {
            if dur < min_dur {
                push(
                    num,
                    QcSeverity::Warning,
                    "qc.short_duration",
                    format!("Duration {} ms < min {} ms", dur.as_millis_rounded(), profile.min_duration_ms),
                );
            }
            if dur > max_dur {
                push(
                    num,
                    QcSeverity::Warning,
                    "qc.long_duration",
                    format!("Duration {} ms > max {} ms", dur.as_millis_rounded(), profile.max_duration_ms),
                );
            }
            let cps = chars_per_second_with(cue, profile.length_strategy);
            if cps.is_finite() {
                cps_sum += cps;
                cps_count += 1;
                if cps > report.max_cps {
                    report.max_cps = cps;
                }
                if cps > profile.max_cps {
                    push(
                        num,
                        QcSeverity::Warning,
                        "qc.cps_high",
                        format!("Reading speed {cps:.1} CPS > max {:.1} CPS", profile.max_cps),
                    );
                }
            }
        }

        let lines = cue.line_count();
        if lines > profile.max_lines {
            push(
                num,
                QcSeverity::Warning,
                "qc.too_many_lines",
                format!("{lines} lines > max {} lines", profile.max_lines),
            );
        }

        let cpl = max_line_length_with(&cue.text, profile.length_strategy);
        if cpl > profile.max_cpl as f64 {
            push(
                num,
                QcSeverity::Warning,
                "qc.line_too_long",
                format!("Line width {cpl:.0} chars > max {} chars", profile.max_cpl),
            );
        }

        if i + 1 < sub.cues.len() {
            let next = &sub.cues[i + 1];
            let gap = next.start - cue.end;
            if gap.as_micros() < 0 {
                push(
                    num,
                    QcSeverity::Error,
                    "qc.overlap",
                    format!("Overlaps next cue by {} ms", (-gap).as_millis_rounded()),
                );
            } else if gap < min_gap {
                push(
                    num,
                    QcSeverity::Info,
                    "qc.gap_too_small",
                    format!("Gap to next cue {} ms < min {} ms", gap.as_millis_rounded(), profile.min_gap_ms),
                );
            }
        }
    }

    if cps_count > 0 {
        report.avg_cps = cps_sum / cps_count as f64;
    }
    report
}
