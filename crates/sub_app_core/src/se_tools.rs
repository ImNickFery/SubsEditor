#![forbid(unsafe_code)]
//! Subtitle Edit-grade batch, cleanup, Persian orthography, timing, formatting,
//! statistics, and Point/Visual Sync engine powered by [`subcore`].

use crate::{
    AppController, check_qc_ignoring_ass_drawings, is_ass_drawing_only_cue, parse_goto_timecode_ms,
};
use std::path::PathBuf;
use subcore::assa::{get_play_res, resample_ass_full};
use subcore::batch::{BatchOptions, BatchPipeline, BatchReport, batch_convert};
use subcore::dictionaries::{AbbreviationList, CasingMode, NameList, change_casing};
use subcore::encoding::Encoding;
use subcore::fix::{FixOptions, FixRule, apply_fixes};
use subcore::formats::{ParseOptions, SaveOptions};
use subcore::formatting::{RemoveFormattingFlags, remove_formatting_subtitle};
use subcore::merge::{merge_lines_same_text, merge_short_lines};
use subcore::model::Subtitle;
use subcore::persian::{
    DigitStyle, EzafeStyle, PersianOrthographyOptions, normalize_persian_subtitle,
};
use subcore::qc::{QcProfile, QcSeverity};
use subcore::richtext::strip_tags;
use subcore::rtl::{BidiMode, visible_char_count};
use subcore::selection::CueSelection;
use subcore::sync::bridge_short_gaps;
use subcore::time::Timestamp;
use subcore::tools::{
    DEFAULT_INTERJECTIONS, RemoveHiOptions, SortBy, fix_duration_limits, remove_interjections,
    remove_text_for_hi, sort_cues, split_long_lines, unbreak_lines,
};

/// Metadata for one curated Subtitle Edit `Fix Common Errors` rule shown in the UI.
#[derive(Debug, Clone, Copy)]
pub struct SeFixRuleDef {
    /// Underlying `subcore` rule variant.
    pub rule: FixRule,
    /// English rule title.
    pub en_label: &'static str,
    /// Persian rule title.
    pub fa_label: &'static str,
    /// Enabled in the default `Recommended` preset.
    pub default_on: bool,
    /// Enabled in the `Persian Clean` preset.
    pub persian_on: bool,
    /// Enabled in the `Netflix / QC` preset.
    pub netflix_on: bool,
}

/// Curated 20 high-impact Subtitle Edit `Fix Common Errors` rules.
pub const SE_FIX_RULES: &[SeFixRuleDef] = &[
    SeFixRuleDef {
        rule: FixRule::FixOverlappingTimecodes,
        en_label: "Fix overlapping timecodes",
        fa_label: "اصلاح هم‌پوشانی زمان‌بندی خطوط",
        default_on: true,
        persian_on: true,
        netflix_on: true,
    },
    SeFixRuleDef {
        rule: FixRule::FixShortDisplayTimes,
        en_label: "Fix short display times (< min duration)",
        fa_label: "اصلاح مدت نمایش خیلی کوتاه",
        default_on: true,
        persian_on: true,
        netflix_on: true,
    },
    SeFixRuleDef {
        rule: FixRule::FixLongDisplayTimes,
        en_label: "Fix long display times (> max duration)",
        fa_label: "اصلاح مدت نمایش خیلی طولانی",
        default_on: true,
        persian_on: true,
        netflix_on: true,
    },
    SeFixRuleDef {
        rule: FixRule::FixShortGaps,
        en_label: "Fix short gaps between cues",
        fa_label: "اصلاح فاصله کوتاه بین خطوط مجاور",
        default_on: false,
        persian_on: false,
        netflix_on: true,
    },
    SeFixRuleDef {
        rule: FixRule::MergeSameTimeCodes,
        en_label: "Merge cues with identical timecodes",
        fa_label: "ادغام خطوط با زمان‌بندی یکسان",
        default_on: true,
        persian_on: true,
        netflix_on: true,
    },
    SeFixRuleDef {
        rule: FixRule::RemoveEmptyLinesAndCues,
        en_label: "Remove empty lines & blank cues",
        fa_label: "حذف سطرها و خطوط کاملاً خالی",
        default_on: true,
        persian_on: true,
        netflix_on: true,
    },
    SeFixRuleDef {
        rule: FixRule::TrimLines,
        en_label: "Trim leading & trailing spaces",
        fa_label: "حذف فاصله‌های ابتدا و انتهای خط",
        default_on: true,
        persian_on: true,
        netflix_on: true,
    },
    SeFixRuleDef {
        rule: FixRule::FixDuplicateSpaces,
        en_label: "Collapse duplicate spaces",
        fa_label: "حذف فاصله‌های تکراری بین کلمات",
        default_on: true,
        persian_on: true,
        netflix_on: true,
    },
    SeFixRuleDef {
        rule: FixRule::FixUnneededSpaces,
        en_label: "Remove spaces inside brackets & tags",
        fa_label: "حذف فاصله اضافی داخل پرانتز و تگ‌ها",
        default_on: true,
        persian_on: true,
        netflix_on: true,
    },
    SeFixRuleDef {
        rule: FixRule::FixSpacesAroundPunctuation,
        en_label: "Fix spaces around punctuation",
        fa_label: "اصلاح فاصله اطراف علائم نگارشی",
        default_on: true,
        persian_on: true,
        netflix_on: true,
    },
    SeFixRuleDef {
        rule: FixRule::FixEllipses,
        en_label: "Normalize ellipses (.. / … → ...)",
        fa_label: "یکدست‌سازی سه‌نقطه (...)",
        default_on: true,
        persian_on: true,
        netflix_on: true,
    },
    SeFixRuleDef {
        rule: FixRule::FixUnbalancedTags,
        en_label: "Repair unbalanced HTML tags",
        fa_label: "ترمیم تگ‌های HTML باز و بسته",
        default_on: true,
        persian_on: true,
        netflix_on: true,
    },
    SeFixRuleDef {
        rule: FixRule::FixDialogueHyphens,
        en_label: "Normalize dialogue hyphens (- )",
        fa_label: "یکدست‌سازی خط تیره دیالوگ (- )",
        default_on: true,
        persian_on: true,
        netflix_on: true,
    },
    SeFixRuleDef {
        rule: FixRule::FixDialogsOnOneLine,
        en_label: "Split two dialogue turns on one line",
        fa_label: "تفکیک دو دیالوگ روی یک سطر",
        default_on: false,
        persian_on: true,
        netflix_on: true,
    },
    SeFixRuleDef {
        rule: FixRule::Fix3PlusLines,
        en_label: "Reflow 3+ line cues to 2 balanced lines",
        fa_label: "تبدیل خطوط ۳ سطری و بیشتر به ۲ سطر",
        default_on: false,
        persian_on: true,
        netflix_on: true,
    },
    SeFixRuleDef {
        rule: FixRule::FixLongLines,
        en_label: "Auto-break overly long lines (CPL)",
        fa_label: "شکستن هوشمند خطوط طولانی (CPL)",
        default_on: true,
        persian_on: true,
        netflix_on: true,
    },
    SeFixRuleDef {
        rule: FixRule::FixOcrCommonErrors,
        en_label: "Fix common OCR errors (| / l → I)",
        fa_label: "اصلاح خطاهای رایج OCR",
        default_on: false,
        persian_on: false,
        netflix_on: false,
    },
    SeFixRuleDef {
        rule: FixRule::RemoveHearingImpaired,
        en_label: "Remove Hearing-Impaired / SDH tags",
        fa_label: "حذف توضیحات ناشنوایان ([...] / ♪)",
        default_on: false,
        persian_on: false,
        netflix_on: false,
    },
    SeFixRuleDef {
        rule: FixRule::FixPersianText,
        en_label: "Normalize Persian letters & ZWNJ",
        fa_label: "اصلاح حروف ی/ک و نیم‌فاصله فارسی",
        default_on: false,
        persian_on: true,
        netflix_on: false,
    },
    SeFixRuleDef {
        rule: FixRule::FixCasing,
        en_label: "Fix accidental ALL-CAPS lines",
        fa_label: "اصلاح حروف بزرگ تصادفی (ALL-CAPS)",
        default_on: false,
        persian_on: false,
        netflix_on: false,
    },
];

/// Returns boolean rule enable flags for a preset (`0`=Recommended, `1`=Persian, `2`=Netflix QC, `3`=All, `4`=None).
pub fn fix_rule_preset_flags(preset: i32) -> Vec<bool> {
    SE_FIX_RULES
        .iter()
        .map(|r| match preset {
            0 => r.default_on,
            1 => r.persian_on,
            2 => r.netflix_on,
            3 => true,
            _ => false,
        })
        .collect()
}

/// One proposed or applied change shown in the Fix Common Errors / Persian preview table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixPreviewRow {
    /// 1-based cue number.
    pub cue_number: usize,
    /// Localized rule name.
    pub rule_label: String,
    /// Text or timing before the fix.
    pub before: String,
    /// Text or timing after the fix.
    pub after: String,
}

/// Preview summary for Fix Common Errors or Persian Orthography dry-runs.
#[derive(Debug, Clone, Default)]
pub struct FixPreviewSummary {
    /// Total number of changes across the entire subtitle.
    pub total_changes: usize,
    /// Capped list of preview rows (max 200 for fast UI binding).
    pub rows: Vec<FixPreviewRow>,
}

fn build_fix_options(enabled: &[bool], profile: &QcProfile, dry_run: bool) -> FixOptions {
    let mut rules = Vec::new();
    for (def, &on) in SE_FIX_RULES.iter().zip(enabled.iter()) {
        if on {
            rules.push(def.rule);
        }
    }
    FixOptions {
        rules,
        min_duration_ms: profile.min_duration_ms,
        max_duration_ms: profile.max_duration_ms,
        min_gap_ms: profile.min_gap_ms,
        max_line_length: profile.max_cpl,
        bidi_mode: BidiMode::Strip,
        persian_digits: false,
        dry_run,
    }
}

fn rule_display_name(rule: FixRule, persian: bool) -> String {
    if let Some(def) = SE_FIX_RULES.iter().find(|r| r.rule == rule) {
        if persian {
            def.fa_label.to_string()
        } else {
            def.en_label.to_string()
        }
    } else {
        rule.id().to_string()
    }
}

/// Splits `sub` into `(spoken_only_sub, orig_1based_numbers, saved_drawing_cues)` so text/timing
/// cleanup tools never corrupt ASS vector drawing shapes (`{\p1}m ...`).
fn split_spoken_and_drawings(sub: &Subtitle) -> (Subtitle, Vec<usize>, Vec<(usize, subcore::model::Cue)>) {
    let mut spoken = Subtitle {
        cues: Vec::with_capacity(sub.cues.len()),
        styles: sub.styles.clone(),
        metadata: sub.metadata.clone(),
        source_format: sub.source_format.clone(),
        source_encoding: sub.source_encoding.clone(),
        frame_rate: sub.frame_rate,
    };
    let mut orig_nums = Vec::with_capacity(sub.cues.len());
    let mut drawings = Vec::new();
    for (idx, cue) in sub.cues.iter().enumerate() {
        if is_ass_drawing_only_cue(&cue.text) {
            drawings.push((idx, cue.clone()));
        } else {
            orig_nums.push(idx + 1);
            spoken.cues.push(cue.clone());
        }
    }
    (spoken, orig_nums, drawings)
}

/// Re-integrates untouched ASS vector drawing cues alongside mutated spoken cues in timeline order.
fn recombine_spoken_and_drawings(
    mut spoken: Subtitle,
    drawings: Vec<(usize, subcore::model::Cue)>,
) -> Subtitle {
    if drawings.is_empty() {
        return spoken;
    }
    for (_, dc) in drawings {
        spoken.cues.push(dc);
    }
    spoken.sort_by_time();
    spoken
}

/// Computes a non-mutating dry-run preview of selected `Fix Common Errors` rules
/// (automatically protecting pure ASS vector drawing cues).
pub fn preview_fix_common_errors(
    sub: &Subtitle,
    enabled: &[bool],
    profile: &QcProfile,
    persian_ui: bool,
) -> FixPreviewSummary {
    let opts = build_fix_options(enabled, profile, true);
    if opts.rules.is_empty() {
        return FixPreviewSummary::default();
    }
    let (mut spoken, orig_nums, _) = split_spoken_and_drawings(sub);
    let report = apply_fixes(&mut spoken, &opts);
    let total_changes = report.total_changes();
    let rows = report
        .changes
        .into_iter()
        .take(200)
        .map(|c| {
            let cue_number = orig_nums
                .get(c.cue_number.saturating_sub(1))
                .copied()
                .unwrap_or(c.cue_number);
            FixPreviewRow {
                cue_number,
                rule_label: rule_display_name(c.rule, persian_ui),
                before: c.before.replace('\n', " ↵ "),
                after: c.after.replace('\n', " ↵ "),
            }
        })
        .collect();
    FixPreviewSummary { total_changes, rows }
}

/// Applies selected `Fix Common Errors` rules in one atomic Undo transaction
/// while leaving pure ASS vector drawing cues 100% untouched.
pub fn apply_fix_common_errors(ctrl: &mut AppController, enabled: &[bool]) -> usize {
    let opts = build_fix_options(enabled, &ctrl.qc_profile, false);
    if opts.rules.is_empty() || ctrl.subtitle.cues.is_empty() {
        return 0;
    }
    let (mut spoken, _, drawings) = split_spoken_and_drawings(&ctrl.subtitle);
    let report = apply_fixes(&mut spoken, &opts);
    let count = report.total_changes();
    if count > 0 {
        ctrl.history.checkpoint("Fix Common Errors", &ctrl.subtitle);
        ctrl.subtitle = recombine_spoken_and_drawings(spoken, drawings);
    }
    count
}

/// Flat UI configuration for the Persian ZWNJ & Orthography Studio.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersianStudioConfig {
    /// Normalize Arabic/Urdu variants & presentation forms (`ي`→`ی`, `ك`→`ک`).
    pub normalize_letters: bool,
    /// Fix spaced `می ` / `نمی ` prefixes to ZWNJ.
    pub fix_zwnj_prefixes: bool,
    /// Fix joined allowlisted verb stems (`میخواهم` → `می‌خواهم`).
    pub fix_joined_mi: bool,
    /// Fix spaced suffixes (`ها`, `تر`, `ترین`, silent-`ه` enclitics).
    pub fix_zwnj_suffixes: bool,
    /// Fix curated ZWNJ compounds (`بی‌شک`, `هیچ‌کس`, `هم‌زمان`…).
    pub fix_zwnj_compounds: bool,
    /// Convert `,`, `?`, `;` to Persian `،`, `؟`, `؛` on RTL lines.
    pub fix_punctuation: bool,
    /// Normalize whitespace around punctuation.
    pub fix_spacing: bool,
    /// Convert balanced `"..."` quotes on RTL lines to `«...»`.
    pub convert_quotes_to_guillemets: bool,
    /// Strip decorative kashida (`ـ`).
    pub strip_kashida: bool,
    /// Ezafe style (`0`=HeHamza `خانهٔ`, `1`=HeZwnjYe `خانه‌ی`, `2`=Keep).
    pub ezafe_mode: i32,
    /// Digit style (`0`=Keep, `1`=Persian `۰-۹`, `2`=Latin `0-9`).
    pub digit_mode: i32,
}

impl Default for PersianStudioConfig {
    fn default() -> Self {
        Self::from_preset(0)
    }
}

impl PersianStudioConfig {
    /// Builds a config from preset index (`0`=Standard, `1`=Strict Academy, `2`=Minimal).
    pub fn from_preset(preset: i32) -> Self {
        let opts = match preset {
            1 => PersianOrthographyOptions::strict_academy(),
            2 => PersianOrthographyOptions::minimal(),
            _ => PersianOrthographyOptions::standard(),
        };
        Self {
            normalize_letters: opts.normalize_letters,
            fix_zwnj_prefixes: opts.fix_zwnj_prefixes,
            fix_joined_mi: opts.fix_joined_mi,
            fix_zwnj_suffixes: opts.fix_zwnj_suffixes,
            fix_zwnj_compounds: opts.fix_zwnj_compounds,
            fix_punctuation: opts.fix_punctuation,
            fix_spacing: opts.fix_spacing,
            convert_quotes_to_guillemets: opts.convert_quotes_to_guillemets,
            strip_kashida: opts.strip_kashida,
            ezafe_mode: match opts.ezafe_style {
                EzafeStyle::HeHamza => 0,
                EzafeStyle::HeZwnjYe => 1,
                EzafeStyle::Keep => 2,
            },
            digit_mode: match opts.digits {
                DigitStyle::Keep => 0,
                DigitStyle::Persian => 1,
                DigitStyle::Latin => 2,
            },
        }
    }

    /// Converts into `subcore::persian::PersianOrthographyOptions`.
    pub fn to_subcore(&self) -> PersianOrthographyOptions {
        PersianOrthographyOptions {
            normalize_letters: self.normalize_letters,
            normalize_teh_marbuta: self.normalize_letters,
            ezafe_style: match self.ezafe_mode {
                1 => EzafeStyle::HeZwnjYe,
                2 => EzafeStyle::Keep,
                _ => EzafeStyle::HeHamza,
            },
            strip_kashida: self.strip_kashida,
            strip_diacritics: false,
            digits: match self.digit_mode {
                1 => DigitStyle::Persian,
                2 => DigitStyle::Latin,
                _ => DigitStyle::Keep,
            },
            fix_zwnj_prefixes: self.fix_zwnj_prefixes,
            fix_joined_mi: self.fix_joined_mi,
            fix_zwnj_suffixes: self.fix_zwnj_suffixes,
            fix_zwnj_compounds: self.fix_zwnj_compounds,
            strip_non_joining_zwnj: false,
            fix_punctuation: self.fix_punctuation,
            fix_spacing: self.fix_spacing,
            convert_quotes_to_guillemets: self.convert_quotes_to_guillemets,
        }
    }
}

/// Computes a non-mutating dry-run preview of Persian ZWNJ & Orthography fixes
/// (automatically protecting pure ASS vector drawing cues).
pub fn preview_persian_studio(
    sub: &Subtitle,
    cfg: &PersianStudioConfig,
    persian_ui: bool,
) -> FixPreviewSummary {
    let (mut spoken, orig_nums, _) = split_spoken_and_drawings(sub);
    let report = normalize_persian_subtitle(&mut spoken, &CueSelection::All, &cfg.to_subcore(), true);
    let total_changes = report.changes.len();
    let label = if persian_ui {
        "ویراستاری فارسی و نیم‌فاصله".to_string()
    } else {
        "Persian ZWNJ & Orthography".to_string()
    };
    let rows = report
        .changes
        .into_iter()
        .take(200)
        .map(|c| FixPreviewRow {
            cue_number: orig_nums
                .get(c.cue_number.saturating_sub(1))
                .copied()
                .unwrap_or(c.cue_number),
            rule_label: label.clone(),
            before: c.before.replace('\n', " ↵ "),
            after: c.after.replace('\n', " ↵ "),
        })
        .collect();
    FixPreviewSummary { total_changes, rows }
}

/// Applies Persian ZWNJ & Orthography Studio rules in one atomic Undo transaction
/// while leaving pure ASS vector drawing cues 100% untouched.
pub fn apply_persian_studio(ctrl: &mut AppController, cfg: &PersianStudioConfig) -> usize {
    if ctrl.subtitle.cues.is_empty() {
        return 0;
    }
    let (mut spoken, _, drawings) = split_spoken_and_drawings(&ctrl.subtitle);
    let report = normalize_persian_subtitle(&mut spoken, &CueSelection::All, &cfg.to_subcore(), false);
    let count = report.changes.len();
    if count > 0 {
        ctrl.history.checkpoint("Persian Orthography", &ctrl.subtitle);
        ctrl.subtitle = recombine_spoken_and_drawings(spoken, drawings);
    }
    count
}

// ── Subtitle Edit Tools Suite (every operation pushes one Undo checkpoint) ──

/// Enforces min/max display durations without colliding with the next cue
/// (preserving pure ASS vector drawing cues untouched).
pub fn apply_duration_limits(
    ctrl: &mut AppController,
    min_ms: i64,
    max_ms: i64,
    min_gap_ms: i64,
) -> usize {
    let (mut spoken, _, drawings) = split_spoken_and_drawings(&ctrl.subtitle);
    let changed = fix_duration_limits(
        &mut spoken,
        min_ms.max(100),
        max_ms.max(min_ms.max(100)),
        min_gap_ms.max(0),
    );
    if changed > 0 {
        ctrl.history.checkpoint("Adjust durations", &ctrl.subtitle);
        ctrl.subtitle = recombine_spoken_and_drawings(spoken, drawings);
    }
    changed
}

/// Bridges small gaps (`<= max_gap_ms`) between consecutive cues down to `target_gap_ms`
/// (preserving pure ASS vector drawing cues untouched).
pub fn apply_bridge_gaps(
    ctrl: &mut AppController,
    max_gap_ms: i64,
    target_gap_ms: i64,
) -> usize {
    let (mut spoken, _, drawings) = split_spoken_and_drawings(&ctrl.subtitle);
    let changed = bridge_short_gaps(
        &mut spoken,
        Timestamp::from_millis(max_gap_ms.max(0)),
        Timestamp::from_millis(target_gap_ms.max(0)),
    );
    if changed > 0 {
        ctrl.history.checkpoint("Bridge gaps", &ctrl.subtitle);
        ctrl.subtitle = recombine_spoken_and_drawings(spoken, drawings);
    }
    changed
}

/// Removes Hearing-Impaired / SDH annotations with fine-grained options
/// (preserving pure ASS vector drawing cues untouched).
pub fn apply_remove_hi(ctrl: &mut AppController, opts: &RemoveHiOptions) -> usize {
    let (mut spoken, _, drawings) = split_spoken_and_drawings(&ctrl.subtitle);
    let changed = remove_text_for_hi(&mut spoken, opts);
    if changed > 0 {
        ctrl.history.checkpoint("Remove HI / SDH", &ctrl.subtitle);
        ctrl.subtitle = recombine_spoken_and_drawings(spoken, drawings);
    }
    changed
}

/// Merges consecutive short single-line cues when gap & combined CPL allow
/// (preserving pure ASS vector drawing cues untouched).
pub fn apply_merge_short_lines(
    ctrl: &mut AppController,
    max_gap_ms: i64,
    max_cpl: usize,
    only_continuation: bool,
) -> usize {
    let (spoken, _, drawings) = split_spoken_and_drawings(&ctrl.subtitle);
    let before = spoken.cues.len();
    let next = merge_short_lines(&spoken, max_gap_ms.max(0), max_cpl.max(12), only_continuation);
    let merged = before.saturating_sub(next.cues.len());
    if merged > 0 {
        ctrl.history.checkpoint("Merge short lines", &ctrl.subtitle);
        ctrl.subtitle = recombine_spoken_and_drawings(next, drawings);
    }
    merged
}

/// Merges roll-up / duplicate consecutive cues (YouTube / broadcast live captions)
/// while keeping pure ASS vector drawing cues untouched.
pub fn apply_merge_rollup(ctrl: &mut AppController, max_gap_ms: i64) -> usize {
    let (spoken, _, drawings) = split_spoken_and_drawings(&ctrl.subtitle);
    let before = spoken.cues.len();
    let next = merge_lines_same_text(&spoken, max_gap_ms.max(0), true);
    let merged = before.saturating_sub(next.cues.len());
    if merged > 0 {
        ctrl.history.checkpoint("Merge roll-up / same text", &ctrl.subtitle);
        ctrl.subtitle = recombine_spoken_and_drawings(next, drawings);
    }
    merged
}

/// Splits overly long cues into multiple proportionally timed cues
/// (preserving pure ASS vector drawing cues untouched).
pub fn apply_split_long_lines(
    ctrl: &mut AppController,
    max_cpl: usize,
    max_lines: usize,
    min_gap_ms: i64,
) -> usize {
    let (mut spoken, _, drawings) = split_spoken_and_drawings(&ctrl.subtitle);
    let added = split_long_lines(
        &mut spoken,
        max_cpl.max(15),
        max_lines.clamp(1, 3),
        min_gap_ms.max(0),
    );
    if added > 0 {
        ctrl.history.checkpoint("Split long lines", &ctrl.subtitle);
        ctrl.subtitle = recombine_spoken_and_drawings(spoken, drawings);
    }
    added
}

/// Joins unnecessary multi-line cues back onto a single line when visible length fits `max_len`
/// (preserving pure ASS vector drawing cues untouched).
pub fn apply_unbreak_lines(ctrl: &mut AppController, max_len: usize) -> usize {
    let (mut spoken, _, drawings) = split_spoken_and_drawings(&ctrl.subtitle);
    let changed = unbreak_lines(&mut spoken, max_len.max(15));
    if changed > 0 {
        ctrl.history.checkpoint("Unbreak short lines", &ctrl.subtitle);
        ctrl.subtitle = recombine_spoken_and_drawings(spoken, drawings);
    }
    changed
}

/// Removes standalone English filler interjections (`uh`, `um`, `hmm`, etc.)
/// while keeping pure ASS vector drawing cues untouched.
pub fn apply_remove_interjections(ctrl: &mut AppController) -> usize {
    let (mut spoken, _, drawings) = split_spoken_and_drawings(&ctrl.subtitle);
    let changed = remove_interjections(&mut spoken, DEFAULT_INTERJECTIONS);
    if changed > 0 {
        ctrl.history.checkpoint("Remove interjections", &ctrl.subtitle);
        ctrl.subtitle = recombine_spoken_and_drawings(spoken, drawings);
    }
    changed
}

/// Changes casing across all spoken cues (`0`=Normal, `1`=Names only, `2`=UPPER, `3`=lower, `4`=Title)
/// while keeping pure ASS vector drawing cues untouched.
pub fn apply_change_casing(ctrl: &mut AppController, mode_idx: i32) -> usize {
    let mode = match mode_idx {
        1 => CasingMode::FixOnlyNames,
        2 => CasingMode::AllUppercase,
        3 => CasingMode::AllLowercase,
        4 => CasingMode::TitleCase,
        _ => CasingMode::Normal,
    };
    let names = NameList::builtin_default();
    let abbrevs = AbbreviationList::builtin_default();
    let (mut spoken, _, drawings) = split_spoken_and_drawings(&ctrl.subtitle);
    let changed = change_casing(&mut spoken, mode, &names, &abbrevs);
    if changed > 0 {
        ctrl.history.checkpoint("Change casing", &ctrl.subtitle);
        ctrl.subtitle = recombine_spoken_and_drawings(spoken, drawings);
    }
    changed
}

/// Removes selected formatting tags (`0`=All, `1`=Color, `2`=Italic, `3`=Bold, `4`=Alignment, `5`=Font/Size)
/// while keeping pure ASS vector drawing cues untouched.
pub fn apply_remove_formatting(ctrl: &mut AppController, mode_idx: i32) -> usize {
    let flags = match mode_idx {
        1 => RemoveFormattingFlags {
            color: true,
            ..RemoveFormattingFlags::NONE
        },
        2 => RemoveFormattingFlags {
            italic: true,
            ..RemoveFormattingFlags::NONE
        },
        3 => RemoveFormattingFlags {
            bold: true,
            ..RemoveFormattingFlags::NONE
        },
        4 => RemoveFormattingFlags {
            alignment: true,
            ..RemoveFormattingFlags::NONE
        },
        5 => RemoveFormattingFlags {
            font_name: true,
            font_size: true,
            ..RemoveFormattingFlags::NONE
        },
        _ => RemoveFormattingFlags::ALL,
    };
    let (mut spoken, _, drawings) = split_spoken_and_drawings(&ctrl.subtitle);
    let changed = remove_formatting_subtitle(&mut spoken, flags);
    if changed > 0 {
        ctrl.history.checkpoint("Remove formatting", &ctrl.subtitle);
        ctrl.subtitle = recombine_spoken_and_drawings(spoken, drawings);
    }
    changed
}

/// Sorts all cues by key (`0`=Start, `1`=End, `2`=Duration, `3`=Text, `4`=CPS, `5`=CPL, `6`=Lines, `7`=Style).
pub fn apply_sort_cues(ctrl: &mut AppController, sort_idx: i32, descending: bool) -> usize {
    if ctrl.subtitle.cues.len() < 2 {
        return 0;
    }
    let key = match sort_idx {
        1 => SortBy::End,
        2 => SortBy::Duration,
        3 => SortBy::Text,
        4 => SortBy::Cps,
        5 => SortBy::Cpl,
        6 => SortBy::LineCount,
        7 => SortBy::Style,
        _ => SortBy::Start,
    };
    let mut next = ctrl.subtitle.clone();
    sort_cues(&mut next, key, descending);
    let changed = next
        .cues
        .iter()
        .zip(ctrl.subtitle.cues.iter())
        .any(|(a, b)| a.id != b.id);
    if changed {
        ctrl.history.checkpoint("Sort cues", &ctrl.subtitle);
        let n = next.cues.len();
        ctrl.subtitle = next;
        n
    } else {
        0
    }
}

/// Returns the current ASS `PlayResX × PlayResY` (falling back to `384 × 288`).
pub fn current_ass_play_res(sub: &Subtitle) -> (u32, u32) {
    get_play_res(sub).unwrap_or((384, 288))
}

/// Resamples ASS script resolution, styles, margins, positions, and drawings atomically.
pub fn apply_resample_ass(
    ctrl: &mut AppController,
    target_w: u32,
    target_h: u32,
) -> Result<usize, String> {
    if target_w == 0 || target_h == 0 {
        return Err("Invalid target resolution".into());
    }
    let mut next = ctrl.subtitle.clone();
    let changed_cues = resample_ass_full(&mut next, target_w, target_h)
        .map_err(|e| format!("{e}"))?;
    ctrl.history.checkpoint("Resample ASS resolution", &ctrl.subtitle);
    ctrl.subtitle = next;
    Ok(changed_cues)
}

/// Comprehensive subtitle statistics for the Desktop Statistics Dashboard.
#[derive(Debug, Clone, Default)]
pub struct SubtitleStats {
    /// Total number of cues.
    pub total_cues: usize,
    /// Total number of text lines across all cues.
    pub total_lines: usize,
    /// Total word count (tags stripped).
    pub total_words: usize,
    /// Total visible character count (tags stripped).
    pub total_chars: usize,
    /// Number of blank/untranslated cues.
    pub empty_cues: usize,
    /// Number of time overlaps between consecutive cues.
    pub overlap_count: usize,
    /// Average characters per second across non-empty cues.
    pub avg_cps: f64,
    /// Maximum characters per second.
    pub max_cps: f64,
    /// Average cue duration in ms.
    pub avg_duration_ms: i64,
    /// Shortest cue duration in ms.
    pub min_duration_ms: i64,
    /// Longest cue duration in ms.
    pub max_duration_ms: i64,
    /// Span from first cue start to last cue end in ms.
    pub total_span_ms: i64,
    /// Longest visible single line (CPL).
    pub max_cpl: usize,
    /// Count of QC Error issues.
    pub qc_errors: usize,
    /// Count of QC Warning issues.
    pub qc_warnings: usize,
    /// Current ASS `PlayRes` string (`"1920×1080"`).
    pub ass_res_label: String,
    /// Format display label.
    pub format_label: String,
    /// Encoding display label.
    pub encoding_label: String,
}

/// Computes full document statistics + QC error/warning breakdown.
pub fn compute_subtitle_stats(
    sub: &Subtitle,
    profile: &QcProfile,
    format_label: &str,
    encoding_label: &str,
) -> SubtitleStats {
    let (rw, rh) = current_ass_play_res(sub);
    let mut stats = SubtitleStats {
        total_cues: sub.cues.len(),
        ass_res_label: format!("{rw}×{rh}"),
        format_label: format_label.to_string(),
        encoding_label: encoding_label.to_string(),
        ..SubtitleStats::default()
    };

    if sub.cues.is_empty() {
        return stats;
    }

    let mut sum_cps = 0.0f64;
    let mut cps_n = 0usize;
    let mut sum_dur = 0i128;
    let mut min_dur = i64::MAX;
    let mut max_dur = 0i64;
    let mut first_start = i64::MAX;
    let mut last_end = 0i64;

    let mut prev_spoken_end: Option<Timestamp> = None;
    let mut spoken_count = 0usize;

    for cue in &sub.cues {
        let s_ms = cue.start.as_millis_rounded();
        let e_ms = cue.end.as_millis_rounded();
        first_start = first_start.min(s_ms);
        last_end = last_end.max(e_ms);
        if is_ass_drawing_only_cue(&cue.text) {
            continue;
        }
        spoken_count += 1;
        let dur_ms = (e_ms - s_ms).max(0);
        sum_dur += dur_ms as i128;
        min_dur = min_dur.min(dur_ms);
        max_dur = max_dur.max(dur_ms);

        if let Some(prev_e) = prev_spoken_end
            && cue.start < prev_e
        {
            stats.overlap_count += 1;
        }
        prev_spoken_end = Some(cue.end);

        let plain = strip_tags(&cue.text);
        let trimmed = plain.trim();
        if trimmed.is_empty() {
            stats.empty_cues += 1;
            continue;
        }

        let lines: Vec<&str> = plain.split('\n').collect();
        stats.total_lines += lines.len();
        for l in &lines {
            let cpl = visible_char_count(l);
            if cpl > stats.max_cpl {
                stats.max_cpl = cpl;
            }
            stats.total_chars += cpl;
            stats.total_words += l.split_whitespace().count();
        }
        let cps = cue.chars_per_second();
        if cps.is_finite() {
            sum_cps += cps;
            cps_n += 1;
            if cps > stats.max_cps {
                stats.max_cps = cps;
            }
        }
    }

    stats.avg_cps = if cps_n > 0 { sum_cps / cps_n as f64 } else { 0.0 };
    stats.avg_duration_ms = if spoken_count > 0 {
        (sum_dur / spoken_count as i128) as i64
    } else {
        0
    };
    stats.min_duration_ms = if min_dur == i64::MAX { 0 } else { min_dur };
    stats.max_duration_ms = max_dur;
    stats.total_span_ms = (last_end - first_start).max(0);

    let qc = check_qc_ignoring_ass_drawings(sub, profile);
    for issue in &qc.issues {
        if issue.code == "qc.empty_cue" {
            continue;
        }
        match issue.severity {
            QcSeverity::Error => stats.qc_errors += 1,
            QcSeverity::Warning => stats.qc_warnings += 1,
            QcSeverity::Info => {}
        }
    }

    stats
}

/// Parses two `(original_tc, target_tc)` anchors and applies Subtitle Edit Point / Visual Sync.
/// Returns `(scale, offset_ms)` on success.
pub fn apply_two_point_sync(
    ctrl: &mut AppController,
    orig_1: &str,
    target_1: &str,
    orig_2: &str,
    target_2: &str,
) -> Result<(f64, i64), String> {
    let o1 = parse_goto_timecode_ms(orig_1).ok_or_else(|| "Invalid Point 1 original timecode".to_string())?;
    let t1 = parse_goto_timecode_ms(target_1).ok_or_else(|| "Invalid Point 1 target timecode".to_string())?;
    let o2 = parse_goto_timecode_ms(orig_2).ok_or_else(|| "Invalid Point 2 original timecode".to_string())?;
    let t2 = parse_goto_timecode_ms(target_2).ok_or_else(|| "Invalid Point 2 target timecode".to_string())?;
    if o1 == o2 {
        return Err("Point 1 and Point 2 source timecodes must be different".into());
    }
    let fit = ctrl
        .apply_linear_sync(&[
            (Timestamp::from_millis(o1), Timestamp::from_millis(t1)),
            (Timestamp::from_millis(o2), Timestamp::from_millis(t2)),
        ])
        .map_err(|e| format!("{e}"))?;
    Ok((fit.scale, (fit.offset_us / 1000.0).round() as i64))
}

/// Desktop / Cross-platform Batch Convert request parameters.
#[derive(Debug, Clone)]
pub struct BatchConvertRequest {
    /// Input files and/or directories.
    pub inputs: Vec<PathBuf>,
    /// Optional destination folder (`None` writes alongside source files).
    pub output_dir: Option<PathBuf>,
    /// Target format ID (`"srt"`, `"ass"`, `"vtt"`, `"ttml"`, `"ebu-stl"`, `"pac"`, `"sbv"`, `"json"`, `"txt"`).
    pub target_format: String,
    /// Target encoding (`0`=UTF-8, `1`=UTF-8 BOM, `2`=Windows-1256).
    pub encoding_idx: i32,
    /// Optional filename suffix (e.g. `".fixed"`).
    pub suffix: String,
    /// Scan subfolders recursively when an input is a directory.
    pub recursive: bool,
    /// Allow overwriting existing files.
    pub overwrite: bool,
    /// Simulate without writing files.
    pub dry_run: bool,
    /// Pipeline: run recommended Fix Common Errors.
    pub run_fix_common: bool,
    /// Pipeline: run Persian ZWNJ & Orthography Studio.
    pub run_persian: bool,
    /// Pipeline: remove Hearing-Impaired / SDH tags.
    pub run_remove_hi: bool,
    /// Pipeline: strip all inline formatting tags.
    pub run_remove_formatting: bool,
    /// Pipeline: merge roll-up / duplicate consecutive cues.
    pub run_merge_rollup: bool,
    /// Pipeline: enforce min/max duration limits (`1000..7000ms`, `40ms` gap).
    pub run_fix_durations: bool,
    /// Optional global shift in milliseconds (`0` = disabled).
    pub shift_ms: i64,
}

/// Executes Subtitle Edit-grade multi-file [`batch_convert`] via `subcore::batch`.
pub fn run_batch_convert(req: &BatchConvertRequest) -> Result<BatchReport, String> {
    if req.inputs.is_empty() {
        return Err("No input files or folders selected".into());
    }
    let encoding = match req.encoding_idx {
        1 => Encoding::Utf8Bom,
        2 => Encoding::Windows1256,
        _ => Encoding::Utf8,
    };
    let pipeline = BatchPipeline {
        remove_hi: req.run_remove_hi.then(RemoveHiOptions::default),
        remove_formatting: req.run_remove_formatting.then(|| "all".to_string()),
        fix_options: req.run_fix_common.then(FixOptions::default),
        persian: req.run_persian.then(PersianOrthographyOptions::standard),
        merge_rollup: req.run_merge_rollup,
        shift_ms: (req.shift_ms != 0).then_some(req.shift_ms),
        fix_duration_limits: req.run_fix_durations.then_some((1_000, 7_000, 40)),
        ..BatchPipeline::default()
    };
    let opts = BatchOptions {
        target_format: req.target_format.clone(),
        output_dir: req.output_dir.clone(),
        recursive: req.recursive,
        preserve_tree: true,
        extensions: Vec::new(),
        suffix: req.suffix.clone(),
        overwrite: req.overwrite,
        dry_run: req.dry_run,
        parse_options: ParseOptions::default(),
        save_options: SaveOptions {
            encoding,
            line_ending: if cfg!(target_os = "windows") { "\r\n" } else { "\n" },
            frame_rate: None,
        },
        pipeline,
    };
    batch_convert(&req.inputs, &opts).map_err(|e| format!("{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fix_common_errors_preview_and_apply_is_undoable() {
        let mut ctrl = AppController::new();
        ctrl.subtitle.push_cue(
            Timestamp::from_millis(1000),
            Timestamp::from_millis(4000),
            "  Hello   world..  ",
        );
        ctrl.subtitle.push_cue(
            Timestamp::from_millis(3500),
            Timestamp::from_millis(5500),
            "Overlap line",
        );
        let flags = fix_rule_preset_flags(0);
        let prev = preview_fix_common_errors(&ctrl.subtitle, &flags, &ctrl.qc_profile, false);
        assert!(prev.total_changes > 0);
        // Dry-run must not mutate
        assert_eq!(ctrl.subtitle.cues[0].text, "  Hello   world..  ");

        let applied = apply_fix_common_errors(&mut ctrl, &flags);
        assert!(applied > 0);
        assert_eq!(ctrl.subtitle.cues[0].text, "Hello world...");
        assert!(ctrl.subtitle.cues[0].end <= ctrl.subtitle.cues[1].start);

        // Single undo restores everything
        assert!(ctrl.undo().is_some());
        assert_eq!(ctrl.subtitle.cues[0].text, "  Hello   world..  ");
    }

    #[test]
    fn persian_studio_preview_apply_and_undo() {
        let mut ctrl = AppController::new();
        ctrl.subtitle.push_cue(
            Timestamp::from_millis(1000),
            Timestamp::from_millis(3000),
            "من مي خواهم كتاب ها را بخوانم?",
        );
        let cfg = PersianStudioConfig::from_preset(0);
        let prev = preview_persian_studio(&ctrl.subtitle, &cfg, true);
        assert_eq!(prev.total_changes, 1);
        let applied = apply_persian_studio(&mut ctrl, &cfg);
        assert_eq!(applied, 1);
        assert!(ctrl.subtitle.cues[0].text.contains("می\u{200C}خواهم"));
        assert!(ctrl.subtitle.cues[0].text.contains('؟'));
        assert!(ctrl.undo().is_some());
    }

    #[test]
    fn two_point_sync_and_stats_and_tools() {
        let mut ctrl = AppController::new();
        ctrl.subtitle.push_cue(
            Timestamp::from_millis(1000),
            Timestamp::from_millis(1300),
            "[MUSIC]\nJOHN: HELLO WORLD",
        );
        ctrl.subtitle.push_cue(
            Timestamp::from_millis(10_000),
            Timestamp::from_millis(12_000),
            "Second line",
        );

        let stats = compute_subtitle_stats(&ctrl.subtitle, &ctrl.qc_profile, "SRT", "UTF-8");
        assert_eq!(stats.total_cues, 2);
        assert_eq!(stats.min_duration_ms, 300);

        assert!(apply_remove_hi(&mut ctrl, &RemoveHiOptions::default()) > 0);
        assert_eq!(ctrl.subtitle.cues[0].text, "HELLO WORLD");

        assert!(apply_change_casing(&mut ctrl, 0) > 0);
        assert_eq!(ctrl.subtitle.cues[0].text, "Hello world");

        assert!(apply_duration_limits(&mut ctrl, 1000, 7000, 40) > 0);
        assert_eq!(ctrl.subtitle.cues[0].duration().as_millis_rounded(), 1000);

        let (scale, offset) =
            apply_two_point_sync(&mut ctrl, "00:00:01,000", "00:00:02,000", "00:00:10,000", "00:00:11,000")
                .expect("two-point sync");
        assert!((scale - 1.0).abs() < 1e-6);
        assert_eq!(offset, 1000);
        assert_eq!(ctrl.subtitle.cues[0].start.as_millis_rounded(), 2000);
    }
}
