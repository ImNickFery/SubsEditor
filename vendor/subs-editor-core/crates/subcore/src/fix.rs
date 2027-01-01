//! Modular, audit-logged `FixCommonErrors` engine (inspired by Subtitle Edit).
//!
//! Supports dry-run previewing (`dry_run: true`) returning a structured list of
//! every proposed [`FixChange`] before mutating a [`Subtitle`].

use crate::autobreak::{BreakOptions, auto_break_line};
use crate::model::Subtitle;
use crate::richtext::fix_unbalanced_html_tags;
use crate::rtl::{BidiMode, apply_bidi_mode, normalize_persian};
use crate::time::Timestamp;

/// Individual cleanup rules in the `FixCommonErrors` pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FixRule {
    /// Trim leading/trailing whitespace on every line.
    TrimLines,
    /// Collapse duplicate consecutive spaces inside lines.
    FixDuplicateSpaces,
    /// Remove blank lines inside cues and delete completely empty cues.
    RemoveEmptyLinesAndCues,
    /// Fix invalid/zero/negative cue durations (ensure minimum duration).
    FixShortDisplayTimes,
    /// Cap overly long cue durations.
    FixLongDisplayTimes,
    /// Resolve overlapping timestamps between consecutive cues.
    FixOverlappingTimecodes,
    /// Normalize ellipsis (`..`, `....`, `…`) to `...`.
    FixEllipses,
    /// Replace double apostrophes (`''`) with double quote (`"`).
    FixDoubleApostrophes,
    /// Normalize spacing around punctuation (LTR and RTL aware).
    FixSpacesAroundPunctuation,
    /// Balance unclosed/stray HTML tags (`<i>`, `<b>`, `<u>`, `<s>`, `<font>`).
    FixUnbalancedTags,
    /// Normalize dialogue hyphens (`-word` → `- word`).
    FixDialogueHyphens,
    /// Fix common OCR confusions (`|`, standalone `l` → `I`, etc.).
    FixOcrCommonErrors,
    /// Remove Hearing-Impaired / SDH annotations (`[music]`, `(laughs)`, `♪...♪`).
    RemoveHearingImpaired,
    /// Wrap long single-line cues using smart [`auto_break_line`].
    FixLongLines,
    /// Merge consecutive cues with identical start/end timestamps.
    MergeSameTimeCodes,
    /// Normalize Persian/Arabic characters (`ي`→`ی`, `ك`→`ک`), ZWNJ, and punctuation.
    FixPersianText,
    /// Strip stray BiDi control marks or apply consistent RTL line wrapping.
    FixRtlBiDi,
    /// Normalize `--` to em-dash (`—`) inside prose or `- ` at dialogue start.
    FixDoubleDash,
    /// Remove leading `>> ` / `>>> ` speaker markers.
    FixDoubleGreaterThan,
    /// Split two dialogue turns placed on the same line (`- Hi! - Bye!` → two lines).
    FixDialogsOnOneLine,
    /// Remove stray leading dialogue dash on single-line non-dialog cues.
    FixHyphensRemoveDashSingleLine,
    /// Reflow cues with 3 or more lines down to 2 balanced lines.
    Fix3PlusLines,
    /// Normalize music notation (`♫`, `# ` music wrappers) to `♪`.
    FixMusicNotation,
    /// Remove stray spaces inside numeric expressions (`10 : 30`, `3 , 5`, `1 000`).
    RemoveSpaceBetweenNumbers,
    /// Add missing opening `[` or `(` when a closing bracket/paren has no opener.
    FixMissingOpenBracket,
    /// Add missing opening or closing double quote `"` when odd count on a cue.
    AddMissingQuotes,
    /// Strip unnecessary leading `...` when previous cue ended a full sentence.
    FixUnnecessaryLeadingDots,
    /// Remove redundant periods after `!`, `?`, `,` (`!.` → `!`, `?.` → `?`, `,.` → `,`).
    FixUnneededPeriods,
    /// Add missing trailing `.` on narrative cues ending with a letter.
    FixMissingPeriodsAtEndOfLine,
    /// Capitalize first letter of a cue after previous cue ended with `.`/`!`/`?`.
    FixStartWithUppercaseLetterAfterParagraph,
    /// Capitalize first letter after `. `, `! `, `? ` inside a cue.
    FixStartWithUppercaseLetterAfterPeriodInsideParagraph,
    /// Capitalize first letter after `: ` in English text.
    FixStartWithUppercaseLetterAfterColon,
    /// Fix uppercase `I` mistakenly placed inside lowercase words (`thIs` → `this`).
    FixUppercaseIInsideWords,
    /// Close small inter-cue gaps (`<= min_gap_ms * 2`) to `min_gap_ms`.
    FixShortGaps,
    /// Merge consecutive very short cues into 2 balanced lines when duration & CPL allow.
    FixShortLines,
    /// Pair missing Spanish inverted question/exclamation marks (`¿` / `¡`).
    FixSpanishInvertedMarks,
    /// Fix OCR-misread quotes (`"Hello'`, `'Hello"`, `'Hello'`, `''Hello''` → `"Hello"`).
    FixMisreadQuotes,
    /// Enforce consistent trailing `...` continuation style between continuing cues.
    FixContinuationStyle,
    /// Capitalize standalone lowercase English `i` (`i`, `i'm`, `i'll`, `i've`, `i'd`).
    FixAloneLowercaseI,
    /// Convert accidental ALL-CAPS lines to sentence case while preserving acronyms & `I`.
    FixCasing,
    /// Remove unneeded spaces inside `(...)`, `[...]`, and HTML tags (`<i> hi </i>`).
    FixUnneededSpaces,
    /// Add missing `- ` on line 1 of a 2-line cue when line 2 begins with `- `.
    FixHyphensAddDash,
}

impl FixRule {
    /// Short CLI/config identifier (matching `seconv` ergonomics).
    pub const fn id(self) -> &'static str {
        match self {
            Self::TrimLines => "trim-lines",
            Self::FixDuplicateSpaces => "duplicate-spaces",
            Self::RemoveEmptyLinesAndCues => "empty-lines",
            Self::FixShortDisplayTimes => "short-duration",
            Self::FixLongDisplayTimes => "long-duration",
            Self::FixOverlappingTimecodes => "overlaps",
            Self::FixEllipses => "ellipses",
            Self::FixDoubleApostrophes => "double-apostrophes",
            Self::FixSpacesAroundPunctuation => "punctuation-spaces",
            Self::FixUnbalancedTags => "unbalanced-tags",
            Self::FixDialogueHyphens => "dialogue-hyphens",
            Self::FixOcrCommonErrors => "ocr-errors",
            Self::RemoveHearingImpaired => "remove-hi",
            Self::FixLongLines => "long-lines",
            Self::MergeSameTimeCodes => "merge-same-time",
            Self::FixPersianText => "persian",
            Self::FixRtlBiDi => "rtl-bidi",
            Self::FixDoubleDash => "double-dash",
            Self::FixDoubleGreaterThan => "double-greater-than",
            Self::FixDialogsOnOneLine => "dialogs-on-one-line",
            Self::FixHyphensRemoveDashSingleLine => "remove-dash-single-line",
            Self::Fix3PlusLines => "fix-3plus-lines",
            Self::FixMusicNotation => "music-notation",
            Self::RemoveSpaceBetweenNumbers => "space-between-numbers",
            Self::FixMissingOpenBracket => "missing-open-bracket",
            Self::AddMissingQuotes => "missing-quotes",
            Self::FixUnnecessaryLeadingDots => "unnecessary-leading-dots",
            Self::FixUnneededPeriods => "unneeded-periods",
            Self::FixMissingPeriodsAtEndOfLine => "missing-periods",
            Self::FixStartWithUppercaseLetterAfterParagraph => "uppercase-after-paragraph",
            Self::FixStartWithUppercaseLetterAfterPeriodInsideParagraph => "uppercase-after-period",
            Self::FixStartWithUppercaseLetterAfterColon => "uppercase-after-colon",
            Self::FixUppercaseIInsideWords => "uppercase-i-inside-words",
            Self::FixShortGaps => "short-gaps",
            Self::FixShortLines => "short-lines",
            Self::FixSpanishInvertedMarks => "spanish-inverted-marks",
            Self::FixMisreadQuotes => "misread-quotes",
            Self::FixContinuationStyle => "continuation-style",
            Self::FixAloneLowercaseI => "alone-lowercase-i",
            Self::FixCasing => "fix-casing",
            Self::FixUnneededSpaces => "unneeded-spaces",
            Self::FixHyphensAddDash => "add-dash-dialogue",
        }
    }

    /// Parses a rule ID (case-insensitive).
    pub fn from_id(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().replace('_', "-").as_str() {
            "trim-lines" | "trim" => Some(Self::TrimLines),
            "duplicate-spaces" | "spaces" => Some(Self::FixDuplicateSpaces),
            "empty-lines" | "empty" => Some(Self::RemoveEmptyLinesAndCues),
            "short-duration" | "short" => Some(Self::FixShortDisplayTimes),
            "long-duration" | "long" => Some(Self::FixLongDisplayTimes),
            "overlaps" | "overlap" => Some(Self::FixOverlappingTimecodes),
            "ellipses" | "ellipsis" => Some(Self::FixEllipses),
            "double-apostrophes" | "apostrophes" => Some(Self::FixDoubleApostrophes),
            "punctuation-spaces" | "punctuation" => Some(Self::FixSpacesAroundPunctuation),
            "unbalanced-tags" | "tags" => Some(Self::FixUnbalancedTags),
            "dialogue-hyphens" | "hyphens" | "dialogs" => Some(Self::FixDialogueHyphens),
            "ocr-errors" | "ocr" => Some(Self::FixOcrCommonErrors),
            "remove-hi" | "hi" | "sdh" => Some(Self::RemoveHearingImpaired),
            "long-lines" | "break-lines" | "autobreak" => Some(Self::FixLongLines),
            "merge-same-time" => Some(Self::MergeSameTimeCodes),
            "persian" | "farsi" | "fa" => Some(Self::FixPersianText),
            "rtl-bidi" | "rtl" | "bidi" => Some(Self::FixRtlBiDi),
            "double-dash" => Some(Self::FixDoubleDash),
            "double-greater-than" | ">>" => Some(Self::FixDoubleGreaterThan),
            "dialogs-on-one-line" => Some(Self::FixDialogsOnOneLine),
            "remove-dash-single-line" => Some(Self::FixHyphensRemoveDashSingleLine),
            "fix-3plus-lines" | "3plus-lines" => Some(Self::Fix3PlusLines),
            "music-notation" | "music" => Some(Self::FixMusicNotation),
            "space-between-numbers" => Some(Self::RemoveSpaceBetweenNumbers),
            "missing-open-bracket" => Some(Self::FixMissingOpenBracket),
            "missing-quotes" => Some(Self::AddMissingQuotes),
            "unnecessary-leading-dots" => Some(Self::FixUnnecessaryLeadingDots),
            "unneeded-periods" => Some(Self::FixUnneededPeriods),
            "missing-periods" => Some(Self::FixMissingPeriodsAtEndOfLine),
            "uppercase-after-paragraph" => Some(Self::FixStartWithUppercaseLetterAfterParagraph),
            "uppercase-after-period" => Some(Self::FixStartWithUppercaseLetterAfterPeriodInsideParagraph),
            "uppercase-after-colon" => Some(Self::FixStartWithUppercaseLetterAfterColon),
            "uppercase-i-inside-words" => Some(Self::FixUppercaseIInsideWords),
            "short-gaps" => Some(Self::FixShortGaps),
            "short-lines" => Some(Self::FixShortLines),
            "spanish-inverted-marks" | "spanish" => Some(Self::FixSpanishInvertedMarks),
            "misread-quotes" => Some(Self::FixMisreadQuotes),
            "continuation-style" | "continuation" => Some(Self::FixContinuationStyle),
            "alone-lowercase-i" | "lowercase-i" => Some(Self::FixAloneLowercaseI),
            "fix-casing" | "casing" | "all-caps" => Some(Self::FixCasing),
            "unneeded-spaces" => Some(Self::FixUnneededSpaces),
            "add-dash-dialogue" | "hyphens-add" => Some(Self::FixHyphensAddDash),
            _ => None,
        }
    }

    /// Canonical execution priority so rules are naturally idempotent in a single pass
    /// (e.g. `RemoveHearingImpaired` runs before `FixDialogueHyphens`, `RemoveEmptyLinesAndCues`,
    /// and `FixLongLines` regardless of insertion order).
    const fn priority(self) -> u8 {
        match self {
            Self::FixPersianText => 1,
            Self::FixOcrCommonErrors => 2,
            Self::FixUppercaseIInsideWords => 3,
            Self::FixDoubleGreaterThan => 4,
            Self::FixMusicNotation => 5,
            Self::RemoveHearingImpaired => 6,
            Self::FixUnneededSpaces => 7,
            Self::FixUnbalancedTags => 8,
            Self::TrimLines => 9,
            Self::FixDuplicateSpaces => 10,
            Self::RemoveSpaceBetweenNumbers => 11,
            Self::FixSpacesAroundPunctuation => 12,
            Self::FixEllipses => 13,
            Self::FixUnneededPeriods => 14,
            Self::FixMisreadQuotes => 15,
            Self::FixDoubleApostrophes => 16,
            Self::FixDoubleDash => 17,
            Self::FixMissingOpenBracket => 18,
            Self::AddMissingQuotes => 19,
            Self::FixDialogsOnOneLine => 20,
            Self::FixDialogueHyphens => 21,
            Self::FixHyphensAddDash => 22,
            Self::FixHyphensRemoveDashSingleLine => 23,
            Self::MergeSameTimeCodes => 24,
            Self::RemoveEmptyLinesAndCues => 25,
            Self::FixMissingPeriodsAtEndOfLine => 26,
            Self::FixUnnecessaryLeadingDots => 27,
            Self::FixCasing => 28,
            Self::FixAloneLowercaseI => 29,
            Self::FixStartWithUppercaseLetterAfterPeriodInsideParagraph => 30,
            Self::FixStartWithUppercaseLetterAfterColon => 31,
            Self::FixStartWithUppercaseLetterAfterParagraph => 32,
            Self::FixSpanishInvertedMarks => 33,
            Self::FixShortLines => 34,
            Self::FixShortDisplayTimes => 35,
            Self::FixLongDisplayTimes => 36,
            Self::FixOverlappingTimecodes => 37,
            Self::FixShortGaps => 38,
            Self::FixContinuationStyle => 39,
            Self::Fix3PlusLines => 40,
            Self::FixLongLines => 41,
            Self::FixRtlBiDi => 42,
        }
    }

    /// Every available rule in canonical execution order.
    pub fn all_rules() -> Vec<Self> {
        let mut all = vec![
            Self::FixPersianText,
            Self::FixOcrCommonErrors,
            Self::FixUppercaseIInsideWords,
            Self::FixDoubleGreaterThan,
            Self::FixMusicNotation,
            Self::RemoveHearingImpaired,
            Self::TrimLines,
            Self::FixDuplicateSpaces,
            Self::RemoveSpaceBetweenNumbers,
            Self::FixUnbalancedTags,
            Self::FixEllipses,
            Self::FixUnneededPeriods,
            Self::FixMisreadQuotes,
            Self::FixDoubleApostrophes,
            Self::FixDoubleDash,
            Self::FixUnneededSpaces,
            Self::FixSpacesAroundPunctuation,
            Self::FixMissingOpenBracket,
            Self::AddMissingQuotes,
            Self::FixDialogsOnOneLine,
            Self::FixDialogueHyphens,
            Self::FixHyphensAddDash,
            Self::FixHyphensRemoveDashSingleLine,
            Self::MergeSameTimeCodes,
            Self::RemoveEmptyLinesAndCues,
            Self::FixUnnecessaryLeadingDots,
            Self::FixMissingPeriodsAtEndOfLine,
            Self::FixCasing,
            Self::FixAloneLowercaseI,
            Self::FixStartWithUppercaseLetterAfterPeriodInsideParagraph,
            Self::FixStartWithUppercaseLetterAfterColon,
            Self::FixStartWithUppercaseLetterAfterParagraph,
            Self::FixSpanishInvertedMarks,
            Self::FixContinuationStyle,
            Self::FixShortLines,
            Self::FixShortDisplayTimes,
            Self::FixLongDisplayTimes,
            Self::FixOverlappingTimecodes,
            Self::FixShortGaps,
            Self::Fix3PlusLines,
            Self::FixLongLines,
            Self::FixRtlBiDi,
        ];
        all.sort_by_key(|r| r.priority());
        all
    }

    /// Default safe rule set suitable for general-purpose subtitle cleanup.
    pub fn default_rules() -> Vec<Self> {
        vec![
            Self::TrimLines,
            Self::FixDuplicateSpaces,
            Self::FixUnbalancedTags,
            Self::FixEllipses,
            Self::FixDoubleApostrophes,
            Self::FixSpacesAroundPunctuation,
            Self::FixDialogueHyphens,
            Self::MergeSameTimeCodes,
            Self::RemoveEmptyLinesAndCues,
            Self::FixShortDisplayTimes,
            Self::FixLongDisplayTimes,
            Self::FixOverlappingTimecodes,
            Self::FixLongLines,
        ]
    }
}

/// Parameters controlling `FixCommonErrors` execution.
#[derive(Debug, Clone)]
pub struct FixOptions {
    /// Ordered list of rules to execute.
    pub rules: Vec<FixRule>,
    /// Minimum cue duration in milliseconds (default: 1000 ms).
    pub min_duration_ms: i64,
    /// Maximum cue duration in milliseconds (default: 7000 ms).
    pub max_duration_ms: i64,
    /// Minimum gap between consecutive cues in milliseconds (default: 40 ms).
    pub min_gap_ms: i64,
    /// Maximum visible line length for [`FixRule::FixLongLines`] (default: 42).
    pub max_line_length: usize,
    /// BiDi wrapping mode used by [`FixRule::FixRtlBiDi`].
    pub bidi_mode: BidiMode,
    /// Convert digits to Persian numerals when [`FixRule::FixPersianText`] runs.
    pub persian_digits: bool,
    /// When `true`, computes changes on a clone without mutating input.
    pub dry_run: bool,
}

impl Default for FixOptions {
    fn default() -> Self {
        Self {
            rules: FixRule::default_rules(),
            min_duration_ms: 1_000,
            max_duration_ms: 7_000,
            min_gap_ms: 40,
            max_line_length: 42,
            bidi_mode: BidiMode::Strip,
            persian_digits: false,
            dry_run: false,
        }
    }
}

/// Audit record describing a single modification performed by a fixer rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixChange {
    /// 1-based cue index affected.
    pub cue_number: usize,
    /// Rule that produced this change.
    pub rule: FixRule,
    /// Short summary before change.
    pub before: String,
    /// Short summary after change.
    pub after: String,
}

/// Report returned by [`apply_fixes`].
#[derive(Debug, Clone, Default)]
pub struct FixReport {
    /// Every individual change made (or proposed if `dry_run` is true).
    pub changes: Vec<FixChange>,
}

impl FixReport {
    /// Total number of changes recorded.
    pub fn total_changes(&self) -> usize {
        self.changes.len()
    }
}

/// Runs the configured [`FixOptions`] pipeline over `sub`.
pub fn apply_fixes(sub: &mut Subtitle, opts: &FixOptions) -> FixReport {
    let mut working = if opts.dry_run {
        sub.clone()
    } else {
        std::mem::take(sub)
    };
    let mut report = FixReport::default();

    let mut ordered_rules = opts.rules.clone();
    ordered_rules.sort_by_key(|r| r.priority());

    for rule in ordered_rules {
        match rule {
            FixRule::TrimLines => fix_text_rule(&mut working, rule, &mut report, |t| {
                t.split('\n')
                    .map(str::trim)
                    .collect::<Vec<_>>()
                    .join("\n")
            }),
            FixRule::FixDuplicateSpaces => fix_text_rule(&mut working, rule, &mut report, collapse_spaces_per_line),
            FixRule::FixEllipses => fix_text_rule(&mut working, rule, &mut report, fix_ellipses),
            FixRule::FixDoubleApostrophes => {
                fix_text_rule(&mut working, rule, &mut report, |t| t.replace("''", "\""))
            }
            FixRule::FixSpacesAroundPunctuation => {
                fix_text_rule(&mut working, rule, &mut report, fix_punctuation_spaces)
            }
            FixRule::FixUnbalancedTags => fix_text_rule(&mut working, rule, &mut report, |t| {
                if t.contains('<') && t.contains('>') && !t.contains("{\\") {
                    fix_unbalanced_html_tags(t)
                } else {
                    t.to_string()
                }
            }),
            FixRule::FixDialogueHyphens => {
                fix_text_rule(&mut working, rule, &mut report, fix_dialogue_hyphens)
            }
            FixRule::FixOcrCommonErrors => {
                fix_text_rule(&mut working, rule, &mut report, fix_ocr_errors)
            }
            FixRule::RemoveHearingImpaired => {
                fix_text_rule(&mut working, rule, &mut report, remove_hi_annotations)
            }
            FixRule::FixLongLines => {
                let limit = opts.max_line_length;
                let bo = BreakOptions {
                    max_line_length: limit,
                    single_line_max: limit,
                    preserve_dialogue: true,
                };
                fix_text_rule(&mut working, rule, &mut report, |t| {
                    // Only re-wrap cues that actually exceed `max_line_length`, so intentional
                    // 2-line cues (including `FixShortLines` merges) are never collapsed back into 1 line.
                    let has_long_line = t.split('\n').any(|line| {
                        crate::rtl::visible_char_count(&crate::richtext::strip_tags(line)) > limit
                    });
                    if has_long_line {
                        auto_break_line(t, &bo)
                    } else {
                        t.to_string()
                    }
                });
            }
            FixRule::FixPersianText => {
                let digits = opts.persian_digits;
                fix_text_rule(&mut working, rule, &mut report, |t| {
                    normalize_persian(t, digits)
                });
            }
            FixRule::FixRtlBiDi => {
                let mode = opts.bidi_mode;
                fix_text_rule(&mut working, rule, &mut report, |t| apply_bidi_mode(t, mode));
            }
            FixRule::MergeSameTimeCodes => merge_same_timecodes(&mut working, &mut report),
            FixRule::RemoveEmptyLinesAndCues => remove_empty(&mut working, &mut report),
            FixRule::FixShortDisplayTimes => {
                fix_short_durations(&mut working, opts.min_duration_ms, opts.min_gap_ms, &mut report);
            }
            FixRule::FixLongDisplayTimes => {
                fix_long_durations(&mut working, opts.max_duration_ms, &mut report);
            }
            FixRule::FixOverlappingTimecodes => {
                fix_overlaps(&mut working, opts.min_gap_ms, &mut report);
            }
            FixRule::FixDoubleDash => {
                fix_text_rule(&mut working, rule, &mut report, fix_double_dash)
            }
            FixRule::FixDoubleGreaterThan => {
                fix_text_rule(&mut working, rule, &mut report, fix_double_greater_than)
            }
            FixRule::FixDialogsOnOneLine => {
                fix_text_rule(&mut working, rule, &mut report, fix_dialogs_on_one_line)
            }
            FixRule::FixHyphensRemoveDashSingleLine => {
                fix_text_rule(&mut working, rule, &mut report, fix_remove_dash_single_line)
            }
            FixRule::Fix3PlusLines => {
                let bo = BreakOptions {
                    max_line_length: opts.max_line_length,
                    single_line_max: opts.max_line_length,
                    preserve_dialogue: false,
                };
                fix_text_rule(&mut working, rule, &mut report, |t| {
                    if t.split('\n').count() >= 3 {
                        auto_break_line(t, &bo)
                    } else {
                        t.to_string()
                    }
                })
            }
            FixRule::FixMusicNotation => {
                fix_text_rule(&mut working, rule, &mut report, fix_music_notation)
            }
            FixRule::RemoveSpaceBetweenNumbers => {
                fix_text_rule(&mut working, rule, &mut report, remove_space_between_numbers)
            }
            FixRule::FixMissingOpenBracket => {
                fix_text_rule(&mut working, rule, &mut report, fix_missing_open_bracket)
            }
            FixRule::AddMissingQuotes => {
                fix_text_rule(&mut working, rule, &mut report, add_missing_quotes)
            }
            FixRule::FixUnnecessaryLeadingDots => {
                fix_unnecessary_leading_dots(&mut working, &mut report);
            }
            FixRule::FixUnneededPeriods => {
                fix_text_rule(&mut working, rule, &mut report, fix_unneeded_periods)
            }
            FixRule::FixMissingPeriodsAtEndOfLine => {
                fix_text_rule(&mut working, rule, &mut report, fix_missing_periods)
            }
            FixRule::FixStartWithUppercaseLetterAfterParagraph => {
                fix_uppercase_after_paragraph(&mut working, &mut report);
            }
            FixRule::FixStartWithUppercaseLetterAfterPeriodInsideParagraph => {
                fix_text_rule(&mut working, rule, &mut report, fix_uppercase_after_period)
            }
            FixRule::FixStartWithUppercaseLetterAfterColon => {
                fix_text_rule(&mut working, rule, &mut report, fix_uppercase_after_colon)
            }
            FixRule::FixUppercaseIInsideWords => {
                fix_text_rule(&mut working, rule, &mut report, fix_uppercase_i_inside_words)
            }
            FixRule::FixShortGaps => {
                fix_short_gaps(
                    &mut working,
                    opts.min_gap_ms,
                    opts.max_duration_ms,
                    &mut report,
                );
            }
            FixRule::FixShortLines => {
                fix_short_lines(&mut working, opts.max_line_length, opts.max_duration_ms, &mut report);
            }
            FixRule::FixSpanishInvertedMarks => {
                fix_text_rule(&mut working, rule, &mut report, fix_spanish_inverted_marks)
            }
            FixRule::FixMisreadQuotes => {
                fix_text_rule(&mut working, rule, &mut report, fix_misread_quotes)
            }
            FixRule::FixContinuationStyle => {
                fix_continuation_style(&mut working, &mut report);
            }
            FixRule::FixAloneLowercaseI => {
                fix_text_rule(&mut working, rule, &mut report, fix_alone_lowercase_i)
            }
            FixRule::FixCasing => {
                fix_text_rule(&mut working, rule, &mut report, fix_casing)
            }
            FixRule::FixUnneededSpaces => {
                fix_text_rule(&mut working, rule, &mut report, fix_unneeded_spaces)
            }
            FixRule::FixHyphensAddDash => {
                fix_text_rule(&mut working, rule, &mut report, fix_hyphens_add_dash)
            }
        }
    }

    working.renumber();
    if !opts.dry_run {
        *sub = working;
    }
    report
}

fn fix_text_rule<F>(sub: &mut Subtitle, rule: FixRule, report: &mut FixReport, f: F)
where
    F: Fn(&str) -> String,
{
    for (i, cue) in sub.cues.iter_mut().enumerate() {
        let after = f(&cue.text);
        if after != cue.text {
            report.changes.push(FixChange {
                cue_number: i + 1,
                rule,
                before: cue.text.clone(),
                after: after.clone(),
            });
            cue.text = after;
        }
    }
}

fn collapse_spaces_per_line(text: &str) -> String {
    text.split('\n')
        .map(|line| {
            let mut out = String::with_capacity(line.len());
            let mut prev_space = false;
            for ch in line.chars() {
                if ch == ' ' || ch == '\t' {
                    if !prev_space {
                        out.push(' ');
                    }
                    prev_space = true;
                } else {
                    out.push(ch);
                    prev_space = false;
                }
            }
            out
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn fix_ellipses(text: &str) -> String {
    let mut s = text.replace('…', "...");
    // Normalize runs of 4+ dots down to 3 dots.
    while s.contains("....") {
        s = s.replace("....", "...");
    }
    // Normalize exactly `..` (not preceded/followed by `.`) to `...`.
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '.' {
            let start = i;
            while i < chars.len() && chars[i] == '.' {
                i += 1;
            }
            let count = i - start;
            if count == 2 {
                out.push_str("...");
            } else {
                for _ in 0..count {
                    out.push('.');
                }
            }
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

fn fix_punctuation_spaces(text: &str) -> String {
    text.split('\n')
        .map(|line| {
            let mut out = String::with_capacity(line.len());
            let mut in_tag = false;
            let chars: Vec<char> = line.chars().collect();
            for (i, &ch) in chars.iter().enumerate() {
                if ch == '<' || ch == '{' {
                    in_tag = true;
                }
                if !in_tag {
                    let is_punct = matches!(
                        ch,
                        ',' | '،' | ';' | '؛' | ':' | '!' | '?' | '؟' | '.'
                    );
                    if is_punct {
                        // Do not collapse a space inside `...` followed by a new word;
                        // only strip spaces immediately BEFORE punctuation (not between dots).
                        let prev_is_dot = i > 0 && chars[i - 1] == '.';
                        let prev_is_space = i > 0 && chars[i - 1] == ' ';
                        if !prev_is_dot && prev_is_space && !is_leading_dialogue_dash_prefix(&out) {
                            // Standard typography: no space before `.`, `,`, `!`, `?`, `:`, `;`, `...`,
                            // while preserving speaker dialogue dashes (`- ؟`, `- ?`, `- ...`).
                            while out.ends_with(' ') {
                                out.pop();
                            }
                        }
                        out.push(ch);
                        // Ensure space after `,`/`،`/`;`/`؛` if followed directly by a letter.
                        if matches!(ch, ',' | '،' | ';' | '؛')
                            && let Some(&next) = chars.get(i + 1)
                            && next.is_alphabetic()
                        {
                            out.push(' ');
                        }
                        continue;
                    }
                }
                out.push(ch);
                if ch == '>' || ch == '}' {
                    in_tag = false;
                }
            }
            out
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn fix_dialogue_hyphens(text: &str) -> String {
    let lines: Vec<&str> = text.split('\n').collect();
    if lines.len() < 2 {
        return text.to_string();
    }
    let has_dialog = lines.iter().any(|l| {
        let t = l.trim_start();
        t.starts_with("- ") || t.starts_with("– ") || t.starts_with("— ") || (t.starts_with('-') && t.chars().nth(1).is_some_and(|c| c.is_alphabetic()))
    });
    if !has_dialog {
        return text.to_string();
    }
    lines
        .into_iter()
        .map(|l| {
            let trimmed = l.trim_start();
            if let Some(rest) = trimmed.strip_prefix('-')
                && (rest.starts_with(|c: char| c.is_alphabetic())
                    || (rest.starts_with('<') && !rest.starts_with("</")))
                && !rest.starts_with("--")
            {
                format!("- {rest}")
            } else {
                l.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn fix_ocr_errors(text: &str) -> String {
    let is_rtl = crate::rtl::line_is_rtl(text);
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0usize;
    let mut in_ass_drawing = false;

    while i < chars.len() {
        // Preserve ASS override blocks `{...}` verbatim and track `\p1..9` / `\p0` vector drawing mode!
        if chars[i] == '{'
            && let Some(rel) = chars[i + 1..].iter().position(|&c| c == '}')
        {
            let block: String = chars[i..=i + 1 + rel].iter().collect();
            if let Some(inner) = block.strip_prefix("{\\").and_then(|s| s.strip_suffix('}')) {
                for cmd in inner.split('\\') {
                    if let Some(rest) = cmd.strip_prefix('p')
                        && !rest.is_empty()
                        && rest.chars().all(|c| c.is_ascii_digit())
                    {
                        in_ass_drawing = rest != "0";
                    }
                }
            }
            out.push_str(&block);
            i += rel + 2;
            continue;
        }
        // Preserve HTML/WebVTT tags `<...>` verbatim
        if chars[i] == '<'
            && let Some(rel) = chars[i + 1..].iter().position(|&c| c == '>')
            && chars[i + 1..i + 1 + rel]
                .first()
                .is_some_and(|c| c.is_ascii_alphabetic() || *c == '/')
        {
            for &c in &chars[i..=i + 1 + rel] {
                out.push(c);
            }
            i += rel + 2;
            continue;
        }
        // Never mutate ASS vector drawing commands (`{\p1}m 0 0 l 50 50{\p0}`)!
        if in_ass_drawing {
            out.push(chars[i]);
            i += 1;
            continue;
        }

        match chars[i] {
            '|' => out.push('I'),
            '\u{FB00}' => out.push_str("ff"),
            '\u{FB01}' => out.push_str("fi"),
            '\u{FB02}' => out.push_str("fl"),
            '\u{FB03}' => out.push_str("ffi"),
            '\u{FB04}' => out.push_str("ffl"),
            'l' if !is_rtl => {
                let prev_bound = i == 0 || !chars[i - 1].is_alphabetic();
                let next_bound = i + 1 == chars.len()
                    || (!chars[i + 1].is_alphabetic() && chars[i + 1] != '.');
                let prev_tag = i > 0 && chars[i - 1] == '<';
                let next_tag = i + 1 < chars.len() && chars[i + 1] == '>';
                if prev_bound && next_bound && !prev_tag && !next_tag {
                    out.push('I');
                } else {
                    out.push('l');
                }
            }
            other => out.push(other),
        }
        i += 1;
    }
    out
}

fn remove_hi_annotations(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '[' || ch == '(' {
            let close = if ch == '[' { ']' } else { ')' };
            if let Some(rel) = chars[i + 1..].iter().position(|&c| c == close) {
                i += rel + 2;
                continue;
            }
        }
        if ch == '♪' || ch == '♫' {
            // Skip entire musical cue line up to newline.
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        out.push(ch);
        i += 1;
    }

    // Strip leading ALL-CAPS speaker prefixes like `JOHN: `
    out.split('\n')
        .map(|line| {
            let t = line.trim();
            if let Some((prefix, rest)) = t.split_once(':') {
                let p = prefix.trim();
                if !p.is_empty()
                    && p.len() <= 24
                    && p.chars().all(|c| c.is_ascii_uppercase() || c == ' ' || c == '.')
                    && p.chars().any(|c| c.is_ascii_uppercase())
                {
                    return rest.trim().to_string();
                }
            }
            t.to_string()
        })
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn remove_empty(sub: &mut Subtitle, report: &mut FixReport) {
    let mut kept = Vec::with_capacity(sub.cues.len());
    for (idx, mut cue) in sub.cues.drain(..).enumerate() {
        let cleaned = cue
            .text
            .split('\n')
            .filter(|l| !l.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        if cleaned.is_empty() {
            report.changes.push(FixChange {
                cue_number: idx + 1,
                rule: FixRule::RemoveEmptyLinesAndCues,
                before: cue.text,
                after: "<removed>".into(),
            });
            continue;
        }
        if cleaned != cue.text {
            report.changes.push(FixChange {
                cue_number: idx + 1,
                rule: FixRule::RemoveEmptyLinesAndCues,
                before: cue.text,
                after: cleaned.clone(),
            });
            cue.text = cleaned;
        }
        kept.push(cue);
    }
    sub.cues = kept;
}

fn merge_same_timecodes(sub: &mut Subtitle, report: &mut FixReport) {
    if sub.cues.len() < 2 {
        return;
    }
    let mut out: Vec<crate::model::Cue> = Vec::with_capacity(sub.cues.len());
    for (idx, cue) in sub.cues.drain(..).enumerate() {
        if let Some(prev) = out.last_mut()
            && prev.start == cue.start
            && prev.end == cue.end
        {
            let before = prev.text.clone();
            prev.text.push('\n');
            prev.text.push_str(&cue.text);
            report.changes.push(FixChange {
                cue_number: idx + 1,
                rule: FixRule::MergeSameTimeCodes,
                before,
                after: prev.text.clone(),
            });
        } else {
            out.push(cue);
        }
    }
    sub.cues = out;
}

fn fix_short_durations(sub: &mut Subtitle, min_ms: i64, min_gap_ms: i64, report: &mut FixReport) {
    let min_dur = Timestamp::from_millis(min_ms);
    let min_gap = Timestamp::from_millis(min_gap_ms);
    let len = sub.cues.len();
    for i in 0..len {
        let cur_dur = sub.cues[i].duration();
        if cur_dur < min_dur {
            let before = sub.cues[i].end.format_srt();
            let mut desired_end = sub.cues[i].start + min_dur;
            if i + 1 < len {
                let cap = sub.cues[i + 1].start - min_gap;
                if cap <= sub.cues[i].start {
                    // Next cue starts simultaneously or already overlaps; extending would
                    // collide into cue[i + 1] and oscillate with FixOverlappingTimecodes.
                    continue;
                }
                if desired_end > cap {
                    desired_end = cap;
                }
            }
            if desired_end > sub.cues[i].end {
                sub.cues[i].end = desired_end;
                report.changes.push(FixChange {
                    cue_number: i + 1,
                    rule: FixRule::FixShortDisplayTimes,
                    before,
                    after: desired_end.format_srt(),
                });
            }
        }
    }
}

fn fix_long_durations(sub: &mut Subtitle, max_ms: i64, report: &mut FixReport) {
    let max_dur = Timestamp::from_millis(max_ms);
    for (i, cue) in sub.cues.iter_mut().enumerate() {
        if cue.duration() > max_dur {
            let before = cue.end.format_srt();
            cue.end = cue.start + max_dur;
            report.changes.push(FixChange {
                cue_number: i + 1,
                rule: FixRule::FixLongDisplayTimes,
                before,
                after: cue.end.format_srt(),
            });
        }
    }
}

fn fix_overlaps(sub: &mut Subtitle, min_gap_ms: i64, report: &mut FixReport) {
    let gap = Timestamp::from_millis(min_gap_ms);
    for i in 0..sub.cues.len().saturating_sub(1) {
        let next_start = sub.cues[i + 1].start;
        let max_end = next_start - gap;
        if sub.cues[i].end > max_end {
            let before = sub.cues[i].end.format_srt();
            // Always prefer resolving overlap; fall back to at least 1 ms duration only if next cue starts before current.
            let min_end = sub.cues[i].start + Timestamp::from_millis(1);
            let safe_end = if max_end >= min_end {
                max_end
            } else {
                next_start.max(min_end)
            };
            if safe_end != sub.cues[i].end {
                sub.cues[i].end = safe_end;
                report.changes.push(FixChange {
                    cue_number: i + 1,
                    rule: FixRule::FixOverlappingTimecodes,
                    before,
                    after: safe_end.format_srt(),
                });
            }
        }
    }
}

fn fix_double_dash(text: &str) -> String {
    text.split('\n')
        .map(|l| {
            let trimmed = l.trim_start();
            if let Some(rest) = trimmed.strip_prefix("--")
                && !rest.starts_with('-')
            {
                let inner = rest.trim_start();
                if inner.is_empty() {
                    l.to_string()
                } else {
                    format!("- {inner}")
                }
            } else {
                l.replace(" -- ", " — ")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn fix_double_greater_than(text: &str) -> String {
    text.split('\n')
        .map(|l| {
            let mut s = l.trim_start();
            let mut stripped = false;
            while let Some(rest) = s.strip_prefix(">>") {
                s = rest.trim_start_matches('>').trim_start();
                stripped = true;
            }
            if stripped { s } else { l }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn fix_dialogs_on_one_line(text: &str) -> String {
    text.split('\n')
        .map(|line| {
            let trimmed = line.trim();
            if let Some(pos) = trimmed.find(" - ")
                && pos > 0
            {
                let left = trimmed[..pos].trim_end();
                let right = trimmed[pos + 3..].trim_start();
                let left_ends_sentence = left
                    .chars()
                    .last()
                    .is_some_and(|c| matches!(c, '.' | '?' | '؟' | '!' | '…' | '"'));
                if left_ends_sentence
                    && right.chars().next().is_some_and(|c| c.is_alphabetic() || c == '<')
                {
                    let l_pref = if left.starts_with('-') {
                        left.to_string()
                    } else {
                        format!("- {left}")
                    };
                    return format!("{l_pref}\n- {right}");
                }
            }
            line.to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn fix_remove_dash_single_line(text: &str) -> String {
    if text.contains('\n') {
        return text.to_string();
    }
    let trimmed = text.trim_start();
    if let Some(rest) = trimmed.strip_prefix("- ") {
        rest.to_string()
    } else if let Some(rest) = trimmed.strip_prefix("– ") {
        rest.to_string()
    } else if let Some(rest) = trimmed.strip_prefix("— ") {
        rest.to_string()
    } else {
        text.to_string()
    }
}

fn fix_music_notation(text: &str) -> String {
    text.split('\n')
        .map(|line| {
            let mut s = line.replace(['♫', '♬'], "♪");
            let t = s.trim();
            if t.starts_with("# ") && t.ends_with(" #") && t.len() > 4 {
                s = format!("♪ {} ♪", t[2..t.len() - 2].trim());
            } else if t.starts_with('*') && t.ends_with('*') && t.len() > 2 && !t[1..t.len() - 1].contains('*') {
                s = format!("♪ {} ♪", t[1..t.len() - 1].trim());
            }
            s
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn remove_space_between_numbers(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == ' '
            && i > 0
            && i + 1 < chars.len()
            && chars[i - 1].is_ascii_digit()
            && chars[i + 1].is_ascii_digit()
            && (i + 3 >= chars.len() || chars[i + 2].is_ascii_digit())
            && (i + 4 >= chars.len() || chars[i + 3].is_ascii_digit())
        {
            // Collapse thousands separator space like `1 000` -> `1000` (3 trailing digits).
            if i + 3 < chars.len()
                && chars[i + 1].is_ascii_digit()
                && chars[i + 2].is_ascii_digit()
                && chars[i + 3].is_ascii_digit()
                && (i + 4 == chars.len() || !chars[i + 4].is_ascii_digit())
            {
                i += 1;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn fix_missing_open_bracket(text: &str) -> String {
    let mut s = text.to_string();
    for (open, close) in [('[', ']'), ('(', ')')] {
        let opens = s.chars().filter(|&c| c == open).count();
        let closes = s.chars().filter(|&c| c == close).count();
        if closes == opens + 1 && s.trim_end().ends_with(close) && !s.trim_start().starts_with(open) {
            s = format!("{open}{s}");
        }
    }
    s
}

fn add_missing_quotes(text: &str) -> String {
    let quotes = text.chars().filter(|&c| c == '"').count();
    if quotes != 1 {
        return text.to_string();
    }
    let trimmed = text.trim();
    if trimmed.starts_with('"') && !trimmed.ends_with('"') {
        format!("{trimmed}\"")
    } else if !trimmed.starts_with('"') && trimmed.ends_with('"') {
        format!("\"{trimmed}")
    } else {
        text.to_string()
    }
}

fn fix_unnecessary_leading_dots(sub: &mut Subtitle, report: &mut FixReport) {
    for i in 1..sub.cues.len() {
        let prev_ends_sentence = sub.cues[i - 1]
            .plain_text()
            .trim_end()
            .chars()
            .last()
            .is_some_and(|c| matches!(c, '.' | '!' | '?' | '؟'));
        let prev_ends_ellipsis = sub.cues[i - 1].plain_text().trim_end().ends_with("...");
        if prev_ends_sentence && !prev_ends_ellipsis {
            let trimmed = sub.cues[i].text.trim_start();
            if let Some(rest) = trimmed.strip_prefix("...") {
                let after = rest.trim_start().to_string();
                if !after.is_empty() {
                    let before = sub.cues[i].text.clone();
                    sub.cues[i].text = after.clone();
                    report.changes.push(FixChange {
                        cue_number: i + 1,
                        rule: FixRule::FixUnnecessaryLeadingDots,
                        before,
                        after,
                    });
                }
            }
        }
    }
}

fn fix_unneeded_periods(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        out.push(ch);
        // Strip a single stray period right after punctuation (e.g. `!.`, `?.`, `؟.`, `،.`),
        // while preserving multi-dot ellipses (`؟...`, `،...`, `?...`) so it never oscillates
        // with `FixEllipses`.
        if matches!(ch, '!' | '?' | '؟' | ',' | '،')
            && chars.get(i + 1) == Some(&'.')
            && chars.get(i + 2) != Some(&'.')
        {
            i += 2;
            continue;
        }
        i += 1;
    }
    out
}

fn fix_missing_periods(text: &str) -> String {
    let raw_trimmed = text.trim_end();
    if raw_trimmed.is_empty()
        || raw_trimmed.ends_with(['>', '}'])
        || raw_trimmed
            .chars()
            .last()
            .is_some_and(crate::rtl::is_bidi_control)
    {
        return text.to_string();
    }
    let plain = crate::richtext::strip_tags(raw_trimmed);
    let trimmed = plain.trim_end_matches(|c: char| {
        c.is_whitespace() || crate::rtl::is_bidi_control(c) || crate::rtl::is_combining_mark(c)
    });
    let last_line = trimmed.rsplit('\n').next().unwrap_or("");
    if trimmed.is_empty() || crate::rtl::line_is_rtl(trimmed) || crate::rtl::line_is_rtl(last_line)
    {
        return text.to_string();
    }
    let last = trimmed.chars().last().unwrap();
    if last.is_ascii_alphanumeric() {
        format!("{raw_trimmed}.")
    } else {
        text.to_string()
    }
}

fn fix_uppercase_after_paragraph(sub: &mut Subtitle, report: &mut FixReport) {
    for i in 1..sub.cues.len() {
        let prev = sub.cues[i - 1].plain_text();
        let prev_end = prev.trim_end();
        let sentence_ended = prev_end.ends_with('.') && !prev_end.ends_with("...")
            || prev_end.ends_with('!')
            || prev_end.ends_with('?');
        if !sentence_ended || crate::rtl::line_is_rtl(&sub.cues[i].text) {
            continue;
        }
        let after = capitalize_first_ascii_outside_tags(&sub.cues[i].text);
        if after != sub.cues[i].text {
            let before = sub.cues[i].text.clone();
            sub.cues[i].text = after.clone();
            report.changes.push(FixChange {
                cue_number: i + 1,
                rule: FixRule::FixStartWithUppercaseLetterAfterParagraph,
                before,
                after,
            });
        }
    }
}

fn capitalize_first_ascii_outside_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    let mut done = false;
    for ch in s.chars() {
        if ch == '<' || ch == '{' {
            in_tag = true;
        }
        if !done && !in_tag && ch.is_ascii_alphabetic() {
            out.push(ch.to_ascii_uppercase());
            done = true;
        } else {
            if !done && !in_tag && ch != ' ' && ch != '-' && ch != '"' && ch != '\'' {
                done = true;
            }
            out.push(ch);
        }
        if ch == '>' || ch == '}' {
            in_tag = false;
        }
    }
    out
}

fn fix_uppercase_after_period(text: &str) -> String {
    if crate::rtl::line_is_rtl(text) {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut cap_next = false;
    let mut in_tag = false;
    for i in 0..chars.len() {
        let ch = chars[i];
        if ch == '<' || ch == '{' {
            in_tag = true;
        }
        if !in_tag && cap_next && ch.is_ascii_alphabetic() {
            out.push(ch.to_ascii_uppercase());
            cap_next = false;
        } else {
            out.push(ch);
            if !in_tag {
                if matches!(ch, '!' | '?') {
                    cap_next = true;
                } else if ch == '.' {
                    let is_ellipsis = (i > 0 && chars[i - 1] == '.')
                        || (i + 1 < chars.len() && chars[i + 1] == '.');
                    if !is_ellipsis {
                        cap_next = true;
                    }
                } else if ch != ' ' && ch != '\n' {
                    cap_next = false;
                }
            }
        }
        if ch == '>' || ch == '}' {
            in_tag = false;
        }
    }
    out
}

fn fix_uppercase_after_colon(text: &str) -> String {
    if crate::rtl::line_is_rtl(text) {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut after_colon = false;
    let mut in_tag = false;
    for ch in chars {
        if ch == '<' || ch == '{' {
            in_tag = true;
        }
        if !in_tag && after_colon && ch.is_ascii_alphabetic() {
            out.push(ch.to_ascii_uppercase());
            after_colon = false;
        } else {
            out.push(ch);
            if !in_tag {
                if ch == ':' {
                    after_colon = true;
                } else if ch != ' ' {
                    after_colon = false;
                }
            }
        }
        if ch == '>' || ch == '}' {
            in_tag = false;
        }
    }
    out
}

fn fix_uppercase_i_inside_words(text: &str) -> String {
    if crate::rtl::line_is_rtl(text) {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut in_tag = false;
    for i in 0..chars.len() {
        let ch = chars[i];
        if ch == '<' || ch == '{' {
            in_tag = true;
        }
        if !in_tag
            && ch == 'I'
            && i > 0
            && i + 1 < chars.len()
            && chars[i - 1].is_ascii_lowercase()
            && chars[i + 1].is_ascii_lowercase()
        {
            out.push('i');
        } else {
            out.push(ch);
        }
        if ch == '>' || ch == '}' {
            in_tag = false;
        }
    }
    out
}

fn fix_short_gaps(
    sub: &mut Subtitle,
    min_gap_ms: i64,
    max_duration_ms: i64,
    report: &mut FixReport,
) {
    let min_gap = Timestamp::from_millis(min_gap_ms);
    let max_dur = Timestamp::from_millis(max_duration_ms);
    let max_close = Timestamp::from_millis(min_gap_ms.saturating_mul(2).max(100));
    for i in 0..sub.cues.len().saturating_sub(1) {
        let gap = sub.cues[i + 1].start - sub.cues[i].end;
        if gap > Timestamp::ZERO && gap < max_close && gap != min_gap {
            let new_end = sub.cues[i + 1].start - min_gap;
            if new_end <= sub.cues[i].start || new_end == sub.cues[i].end {
                continue;
            }
            // Never stretch a cue past `max_duration_ms` (which would oscillate with FixLongDisplayTimes).
            if new_end > sub.cues[i].end && (new_end - sub.cues[i].start) > max_dur {
                continue;
            }
            let before = sub.cues[i].end.format_srt();
            sub.cues[i].end = new_end;
            report.changes.push(FixChange {
                cue_number: i + 1,
                rule: FixRule::FixShortGaps,
                before,
                after: new_end.format_srt(),
            });
        }
    }
}

fn fix_short_lines(
    sub: &mut Subtitle,
    max_line_len: usize,
    max_dur_ms: i64,
    report: &mut FixReport,
) {
    let max_dur = Timestamp::from_millis(max_dur_ms);
    let max_gap = Timestamp::from_millis(350);
    let mut i = 0;
    while i + 1 < sub.cues.len() {
        let c1_lines = sub.cues[i].line_count();
        let c2_lines = sub.cues[i + 1].line_count();
        let gap = sub.cues[i + 1].start - sub.cues[i].end;
        let combined_dur = sub.cues[i + 1].end - sub.cues[i].start;
        let c1_len = crate::rtl::visible_char_count(&sub.cues[i].plain_text());
        let c2_len = crate::rtl::visible_char_count(&sub.cues[i + 1].plain_text());

        if c1_lines == 1
            && c2_lines == 1
            && c1_len <= max_line_len
            && c2_len <= max_line_len
            && (c1_len <= 18 || c2_len <= 18)
            && gap <= max_gap
            && combined_dur <= max_dur
            && !strip_leading_bidi_and_ws(&sub.cues[i].text).starts_with('-')
            && !strip_leading_bidi_and_ws(&sub.cues[i + 1].text).starts_with('-')
        {
            let before = sub.cues[i].text.clone();
            let second = sub.cues.remove(i + 1);
            sub.cues[i].end = second.end;
            sub.cues[i].text = format!("{}\n{}", sub.cues[i].text.trim(), second.text.trim());
            report.changes.push(FixChange {
                cue_number: i + 1,
                rule: FixRule::FixShortLines,
                before,
                after: sub.cues[i].text.clone(),
            });
            continue;
        }
        i += 1;
    }
}

fn fix_spanish_inverted_marks(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.ends_with('?') && !trimmed.contains('¿') && !crate::rtl::line_is_rtl(trimmed) {
        return format!("¿{trimmed}");
    }
    if trimmed.ends_with('!') && !trimmed.contains('¡') && !crate::rtl::line_is_rtl(trimmed) {
        return format!("¡{trimmed}");
    }
    text.to_string()
}

fn split_outer_tags(s: &str) -> (&str, &str, &str) {
    let mut start = 0usize;
    let bytes = s.as_bytes();
    while start < bytes.len() {
        if bytes[start] == b'<'
            && let Some(end) = s[start..].find('>')
        {
            start += end + 1;
            continue;
        }
        if bytes[start] == b'{'
            && let Some(end) = s[start..].find('}')
        {
            start += end + 1;
            continue;
        }
        break;
    }
    let mut end = bytes.len();
    while end > start {
        if bytes[end - 1] == b'>'
            && let Some(open) = s[start..end].rfind('<')
        {
            end = start + open;
            continue;
        }
        if bytes[end - 1] == b'}'
            && let Some(open) = s[start..end].rfind('{')
        {
            end = start + open;
            continue;
        }
        break;
    }
    (&s[..start], &s[start..end], &s[end..])
}

fn is_leading_elision(inner: &str) -> bool {
    let lower = inner.to_ascii_lowercase();
    for el in ["'cause", "'em", "'til", "'round", "'n'"] {
        if lower.starts_with(el) {
            return true;
        }
    }
    // Decade abbreviations like `'60s`, `'90s`
    let b = inner.as_bytes();
    b.len() >= 3 && b[0] == b'\'' && b[1].is_ascii_digit() && b[2].is_ascii_digit()
}

fn is_trailing_contraction_or_possessive(before_quote: &str) -> bool {
    const NON_POSSESSIVE_S: &[&str] = &[
        "yes", "his", "was", "has", "this", "thus", "plus", "bus", "gas", "its", "us", "as", "is",
        "miss", "kiss", "less", "loss", "pass", "boss", "mess", "guess", "glass", "class", "dress",
        "press", "grass", "cross",
    ];
    let lower = before_quote.to_ascii_lowercase();
    if let Some(last_word) = lower.split_whitespace().next_back() {
        let w = last_word.trim_matches(|c: char| !c.is_ascii_alphabetic());
        if w.ends_with('s') && w.len() >= 3 && !NON_POSSESSIVE_S.contains(&w) {
            return true; // boys', parents', Parkers'
        }
        if w.ends_with("in") && w.len() >= 4 {
            return true; // goin', leavin'
        }
    }
    false
}

fn fix_misread_quotes_segment(raw: &str) -> String {
    if raw.is_empty() || crate::rtl::line_is_rtl(raw) || raw.contains('„') {
        return raw.to_string();
    }
    let (lead_tags, body, trail_tags) = split_outer_tags(raw);
    let (dash_prefix, inner) = if let Some(rest) = body.strip_prefix("- ") {
        ("- ", rest)
    } else {
        ("", body)
    };
    if inner.len() < 2 {
        return raw.to_string();
    }

    // Inline `"Stop' he said.` / `He said "yes'.` when there is exactly one `"` and one mismatched `'`.
    let quote_count = inner.bytes().filter(|&b| b == b'"').count();
    let apos_count = inner.bytes().filter(|&b| b == b'\'').count();

    let fixed_inner = if let Some(res) = fix_outer_quote_pair(inner) {
        res
    } else if quote_count == 1 && apos_count == 1 && !inner.starts_with('\'') {
        // Inline `"word'` or `'word"`
        if let Some(dq_pos) = inner.find('"')
            && let Some(sq_pos) = inner.find('\'')
            && dq_pos < sq_pos
            && !is_trailing_contraction_or_possessive(&inner[..sq_pos])
            && (sq_pos + 1 == inner.len()
                || matches!(inner.as_bytes()[sq_pos + 1], b' ' | b'.' | b',' | b'!' | b'?'))
            && inner
                .as_bytes()
                .get(sq_pos.saturating_sub(1))
                .is_some_and(|b| !b.is_ascii_whitespace())
        {
            let mut s = inner.to_string();
            s.replace_range(sq_pos..sq_pos + 1, "\"");
            s
        } else {
            inner.to_string()
        }
    } else {
        inner.to_string()
    };

    format!("{lead_tags}{dash_prefix}{fixed_inner}{trail_tags}")
}

fn fix_outer_quote_pair(inner: &str) -> Option<String> {
    let open_tok = if inner.starts_with("''") {
        "''"
    } else if inner.starts_with('"') {
        "\""
    } else if inner.starts_with('\'') {
        "'"
    } else {
        return None;
    };

    // Guard against `'Cause`, `'em`, `'60s` etc. when single apostrophe opens.
    if open_tok == "'" && is_leading_elision(inner) {
        return None;
    }

    // Allow trailing sentence punctuation outside the closing quote (e.g. `'Hello'.`).
    let trimmed_end = inner.trim_end_matches(['.', ',', '!', '?']);
    let trailing_punct = &inner[trimmed_end.len()..];
    let after_open = &trimmed_end[open_tok.len()..];
    if after_open.is_empty() {
        return None;
    }

    let close_tok = if after_open.ends_with("''") {
        "''"
    } else if after_open.ends_with('"') {
        "\""
    } else if after_open.ends_with('\'') {
        "'"
    } else {
        return None;
    };

    let core = &after_open[..after_open.len() - close_tok.len()];
    if core.is_empty() {
        return None;
    }

    // Already properly double-quoted.
    if open_tok == "\"" && close_tok == "\"" {
        return None;
    }

    // Guard against `'Cause I'm leavin'`, `"I'm goin'`, `"We stayed at the Parkers'.`,
    // `"We ate at my parents'`, `'em all'`.
    if close_tok == "'" {
        let core_no_punct = core.trim_end_matches(['.', ',', '!', '?']);
        if is_trailing_contraction_or_possessive(core_no_punct) {
            return None;
        }
    }

    // Guard against `"He said 'hi'` (single quotes embedded inside outer double quotes).
    if open_tok == "\"" && close_tok == "'" && core.contains('\'') {
        let inner_apos = core.bytes().filter(|&b| b == b'\'').count();
        // Allow genuine apostrophe inside a contraction (`don't`), block paired `'hi'` (`>= 1` spaced `'`).
        if core.contains(" '") || inner_apos >= 2 {
            return None;
        }
    }

    // Guard against `'Hello' and "bye"` or `"Hello' and 'bye'` (two separate quoted phrases).
    if (open_tok == "'" && close_tok == "\"" && core.contains("' "))
        || (open_tok == "\"" && close_tok == "'" && core.contains("' "))
    {
        return None;
    }

    // Guard against `I'm 'fine'` or `She said 'hi' to me.` — already rejected because open_tok checks start.
    // Replace mismatched/double-apostrophe outer pair with `"`.
    Some(format!("\"{core}\"{trailing_punct}"))
}

fn fix_misread_quotes(text: &str) -> String {
    if crate::rtl::line_is_rtl(text) {
        return text.to_string();
    }
    let lines: Vec<&str> = text.split('\n').collect();
    if lines.len() >= 2 && lines.iter().any(|l| l.trim_start().starts_with("- ")) {
        // Dialogue: fix line-by-line
        return lines
            .iter()
            .map(|l| fix_misread_quotes_segment(l))
            .collect::<Vec<_>>()
            .join("\n");
    }
    fix_misread_quotes_segment(text)
}

fn fix_continuation_style(sub: &mut Subtitle, report: &mut FixReport) {
    let max_gap = Timestamp::from_millis(1_000);
    for i in 0..sub.cues.len().saturating_sub(1) {
        let gap = sub.cues[i + 1].start - sub.cues[i].end;
        if gap > max_gap || gap < Timestamp::ZERO {
            continue;
        }
        let cur_plain = sub.cues[i].plain_text();
        let next_plain = sub.cues[i + 1].plain_text();
        let cur_t = cur_plain.trim();
        let next_t = next_plain.trim();
        if cur_t.is_empty() || next_t.is_empty() || crate::rtl::line_is_rtl(cur_t) {
            continue;
        }
        // Skip SDH cues like `[door slams]` or `(sighs)` or music lines.
        if cur_t.starts_with('[')
            || cur_t.starts_with('(')
            || next_t.starts_with('[')
            || next_t.starts_with('(')
            || cur_t.contains('♪')
            || next_t.contains('♪')
        {
            continue;
        }
        // Skip cues already ending with terminal punctuation or ellipsis (ignoring trailing BiDi/diacritics).
        let cur_vis_end = cur_t.trim_end_matches(|c: char| {
            c.is_whitespace() || crate::rtl::is_bidi_control(c) || crate::rtl::is_combining_mark(c)
        });
        if cur_vis_end.ends_with(['.', '!', '?', '؟', '…', ':', ';', '؛', '-']) {
            continue;
        }
        // Continue when next cue begins with a lowercase letter.
        let Some(first_next) = next_t.chars().next() else {
            continue;
        };
        if !first_next.is_lowercase() {
            continue;
        }
        let (lead, body, trail) = split_outer_tags(&sub.cues[i].text);
        let trimmed_body = body.trim_end();
        let body_vis_end = trimmed_body.trim_end_matches(|c: char| {
            c.is_whitespace() || crate::rtl::is_bidi_control(c) || crate::rtl::is_combining_mark(c)
        });
        if !body_vis_end.ends_with(['.', '!', '?', '؟', '…']) {
            let before = sub.cues[i].text.clone();
            sub.cues[i].text = format!("{lead}{trimmed_body}...{trail}");
            report.changes.push(FixChange {
                cue_number: i + 1,
                rule: FixRule::FixContinuationStyle,
                before,
                after: sub.cues[i].text.clone(),
            });
        }
    }
}

fn fix_alone_lowercase_i(text: &str) -> String {
    if crate::rtl::line_is_rtl(text) {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut in_tag = false;
    for i in 0..chars.len() {
        let ch = chars[i];
        if ch == '<' || ch == '{' {
            in_tag = true;
        }
        if !in_tag && ch == 'i' {
            let prev_ok = i == 0 || !chars[i - 1].is_alphanumeric();
            let next_ok = if i + 1 >= chars.len() {
                true
            } else {
                let n = chars[i + 1];
                !n.is_alphanumeric()
                    && (n != '\''
                        || matches!(
                            chars.get(i + 2).copied(),
                            Some('m' | 'd' | 'l' | 'v' | 'M' | 'D' | 'L' | 'V')
                        ))
            };
            if prev_ok && next_ok {
                // Skip `i.` inside abbreviations? Only capitalize true standalone `i` or `i'm`/`i'll`/`i've`/`i'd`.
                let is_contraction = chars.get(i + 1) == Some(&'\'');
                let prev_is_period = i > 0 && chars[i - 1] == '.';
                if !prev_is_period && (is_contraction || chars.get(i + 1) != Some(&'.')) {
                    out.push('I');
                } else {
                    out.push('i');
                }
            } else {
                out.push('i');
            }
        } else {
            out.push(ch);
        }
        if ch == '>' || ch == '}' {
            in_tag = false;
        }
    }
    out
}

fn fix_casing(text: &str) -> String {
    if crate::rtl::line_is_rtl(text) {
        return text.to_string();
    }
    let plain: String = crate::richtext::RichText::parse(text).to_plain_text();
    let trimmed = plain.trim();
    if trimmed.is_empty()
        || (trimmed.starts_with('[') && trimmed.ends_with(']'))
        || (trimmed.starts_with('(') && trimmed.ends_with(')'))
    {
        return text.to_string();
    }
    let upper = trimmed.chars().filter(|c| c.is_ascii_uppercase()).count();
    let lower = trimmed.chars().filter(|c| c.is_ascii_lowercase()).count();
    let words = trimmed.split_whitespace().count();
    // Only touch clear ALL-CAPS lines (no lowercase letters, >= 2 words and >= 8 uppercase letters).
    if lower > 0 || upper < 8 || words < 2 {
        return text.to_string();
    }

    const ACRONYMS: &[&str] = &[
        "USA", "FBI", "CIA", "NASA", "TV", "DVD", "UK", "OK", "AI", "CEO", "VIP", "DNA", "UN",
    ];
    let mut out = String::with_capacity(text.len());
    let mut in_tag = false;
    let mut cap_next = true;
    let mut cur = String::new();
    let flush_word = |w: &mut String, cap: &mut bool, dst: &mut String| {
        if w.is_empty() {
            return;
        }
        let alpha: String = w.chars().filter(|c| c.is_ascii_alphabetic()).collect();
        if ACRONYMS.contains(&alpha.as_str()) {
            dst.push_str(w);
            *cap = false;
        } else if alpha == "I" || w.starts_with("I'") {
            let mut first = true;
            for ch in w.chars() {
                if first && ch == 'I' {
                    dst.push('I');
                    first = false;
                } else {
                    dst.push(ch.to_ascii_lowercase());
                }
            }
            *cap = false;
        } else {
            for ch in w.chars() {
                if *cap && ch.is_ascii_alphabetic() {
                    dst.push(ch.to_ascii_uppercase());
                    *cap = false;
                } else {
                    dst.push(ch.to_ascii_lowercase());
                }
            }
        }
        if w.ends_with(['.', '!', '?']) {
            *cap = true;
        }
        w.clear();
    };

    for ch in text.chars() {
        if ch == '<' || ch == '{' {
            flush_word(&mut cur, &mut cap_next, &mut out);
            in_tag = true;
            out.push(ch);
            continue;
        }
        if in_tag {
            out.push(ch);
            if ch == '>' || ch == '}' {
                in_tag = false;
            }
            continue;
        }
        if ch.is_whitespace() || ch == '\n' {
            flush_word(&mut cur, &mut cap_next, &mut out);
            out.push(ch);
            if ch == '\n' && text.contains("\n-") {
                cap_next = true;
            }
        } else {
            cur.push(ch);
        }
    }
    flush_word(&mut cur, &mut cap_next, &mut out);
    out
}

fn fix_unneeded_spaces(text: &str) -> String {
    let mut s = text.to_string();
    for (open, close) in [('(', ')'), ('[', ']')] {
        s = s.replace(&format!("{open} "), &open.to_string());
        s = s.replace(&format!(" {close}"), &close.to_string());
    }
    // Trim leading/trailing spaces inside common HTML style tags: `<i> hi </i>` -> `<i>hi</i>`
    for tag in ["i", "b", "u", "s"] {
        let open = format!("<{tag}> ");
        let open_clean = format!("<{tag}>");
        let close = format!(" </{tag}>");
        let close_clean = format!("</{tag}>");
        while s.contains(&open) {
            s = s.replace(&open, &open_clean);
        }
        while s.contains(&close) {
            s = s.replace(&close, &close_clean);
        }
    }
    s
}

fn strip_leading_bidi_and_ws(s: &str) -> &str {
    s.trim_start_matches(|c: char| c.is_whitespace() || crate::rtl::is_bidi_control(c))
}

fn is_leading_dialogue_dash_prefix(s: &str) -> bool {
    let (_, body, _) = split_outer_tags(s);
    let vis = strip_leading_bidi_and_ws(body).trim_end();
    matches!(vis, "-" | "–" | "—")
}

fn fix_hyphens_add_dash(text: &str) -> String {
    let lines: Vec<&str> = text.split('\n').collect();
    if lines.len() != 2 {
        return text.to_string();
    }
    let (l1_tags, l1_body, l1_trail) = split_outer_tags(lines[0]);
    let (_, l2_body, _) = split_outer_tags(lines[1]);
    let l1_vis = strip_leading_bidi_and_ws(l1_body);
    let l2_vis = strip_leading_bidi_and_ws(l2_body);
    if !l1_vis.starts_with('-')
        && !l1_vis.starts_with('–')
        && !l1_vis.is_empty()
        && (l2_vis.starts_with("- ") || l2_vis.starts_with("– "))
    {
        let l1_prefix_len = l1_body.len() - l1_vis.len();
        let l1_bidi_prefix = l1_body[..l1_prefix_len].trim_start();
        return format!("{l1_tags}{l1_bidi_prefix}- {l1_vis}{l1_trail}\n{}", lines[1]);
    }
    text.to_string()
}
