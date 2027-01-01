#![forbid(unsafe_code)]
//! UI-agnostic application core & layout brain for the cross-platform subtitle editor.
//!
//! Wraps [`subcore`] (`subs-editor-core`), [`subbitmap`], and [`sub_media`] so Android
//! (Jetpack Compose + Media3 + Skia Canvas), Desktop, and iOS share **one exact engine**
//! for layout classes, Priority Shedding Ladder, asymmetric overlapping timeline lanes,
//! live QC/CPS telemetry, glossary consistency, snapshots, and TalkBack semantics.

pub mod recent;
pub mod se_tools;
pub mod search_engine;
pub mod settings;
pub mod styling;
pub mod updater;

pub use se_tools::{
    BatchConvertRequest, FixPreviewRow, FixPreviewSummary, PersianStudioConfig, SE_FIX_RULES,
    SeFixRuleDef, SubtitleStats, apply_bridge_gaps, apply_change_casing, apply_duration_limits,
    apply_fix_common_errors, apply_merge_rollup, apply_merge_short_lines, apply_persian_studio,
    apply_remove_formatting, apply_remove_hi, apply_remove_interjections, apply_resample_ass,
    apply_sort_cues, apply_split_long_lines, apply_two_point_sync, apply_unbreak_lines,
    compute_subtitle_stats, current_ass_play_res, fix_rule_preset_flags,
    preview_fix_common_errors, preview_persian_studio, run_batch_convert,
};

pub use recent::{
    MAX_RECENT_PROJECTS, RecentProject, decode_recent_projects, encode_recent_projects,
    stable_autosave_filename, stable_autosave_filename_with_ext, upsert_recent_project,
};
pub use search_engine::{
    SearchHit, SearchQuery, SearchReport, execute_replace_all, execute_replace_selected,
    preview_search,
};
pub use settings::{
    AccentColor, AppSettings, CornerStyle, FontChoice, LATIN_FONTS, ListDensity, OverlayBgStyle,
    OverlaySizePreset, PERSIAN_FONTS, PlaybackQuality, StageSizePreset, TextDirection, ThemeMode,
    UiScalePreset, UiStyle, WaveformTheme, contains_arabic_persian_script, contains_rtl_script,
    detect_bidi_direction, format_subtitle_display_bidi, is_bidi_neutral_boundary_char,
    split_bidi_neutral_boundaries, wrap_bidi_text,
};
pub use styling::{
    BulkStylePattern, BulkStyleSpec, CueRowStyleSummary, CueStyleEnvelope, CueVisualStyle,
    RichOverlayCue, RichOverlayLine, RichOverlaySpan, RichVideoOverlay, SUBTITLE_COLOR_SWATCHES,
    StyleFlag, apply_bulk_style, clear_all_cue_styles, clear_cue_inline_styles,
    compute_rich_video_overlay_at, count_broken_tag_cues, count_bulk_matches,
    count_cues_using_style, cue_prefers_ass, delete_ass_style, detect_unbalanced_html_tags,
    ensure_default_ass_style, extract_inheritable_ref_style, is_ass_drawing_only_cue,
    prepare_subtitle_for_export, preset_ass_style, readable_dark_ui_color,
    readable_light_ui_color, readable_ui_color_for_theme, repair_all_broken_tags, repair_cue_tags,
    resolve_base_style, set_cue_alignment, set_cue_alignment_with_base, set_cue_inline_color,
    strip_ass_drawing_segments, summarize_cue_row_style, sync_styles_from_reference,
    toggle_cue_style_flag, upsert_ass_style,
};
pub use sub_media;
pub use subbitmap;
pub use subcore;
pub use updater::{
    ReleaseInfo, is_newer_version, parse_best_release_json, parse_release_json, parse_semver,
    semver_to_version_code,
};

use std::collections::BTreeMap;
use subcore::autobreak::{BreakOptions, auto_break_line};
use subcore::bridge::SessionHost;
use subcore::formats::{FormatRegistry, ParseOptions, SaveOptions};
use subcore::history::HistoryStack;
use subcore::model::{Cue, Subtitle};
use subcore::ops::{merge_cues, split_cue};
use subcore::qc::{QcProfile, QcReport, QcSeverity, check_qc};
use subcore::richtext::strip_tags;
use subcore::rtl::visible_char_count;
use subcore::sync::{LinearSync, change_frame_rate, shift_all, snap_to_shot_changes};
use subcore::time::{FrameRate, Timestamp};

/// Two-dimensional responsive layout class combining width and height (`dp`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowSizeClass {
    /// `width < 600dp` — 3 focused mobile views (`Browse` / `Translate` / `Timing`).
    CompactPortrait,
    /// `width >= 600dp && height < 480dp` — lightweight 2-column landscape editor.
    CompactLandscape,
    /// `600 <= width < 840dp && height >= 480dp` — 2-tier tablet/foldable layout.
    Medium,
    /// `840 <= width < 1200dp && height >= 480dp` — 3-zone studio + overlay inspector.
    ExpandedStandard,
    /// `width >= 1200dp && height >= 480dp` — 3-zone studio + push 4th-column inspector.
    ExpandedWide,
}

impl WindowSizeClass {
    /// Classifies a window viewport in logical `dp`.
    pub fn classify(width_dp: f32, height_dp: f32) -> Self {
        if width_dp < 600.0 {
            Self::CompactPortrait
        } else if height_dp < 480.0 {
            Self::CompactLandscape
        } else if width_dp < 840.0 {
            Self::Medium
        } else if width_dp < 1200.0 {
            Self::ExpandedStandard
        } else {
            Self::ExpandedWide
        }
    }

    /// Whether the inspector drawer should push the layout (true) or overlay the table (false).
    pub fn inspector_pushes_layout(self) -> bool {
        matches!(self, Self::ExpandedWide)
    }

    /// Recommended cue-number column width (`dp`) preventing horizontal jitter.
    pub fn cue_number_column_dp(total_cues: usize) -> u16 {
        if total_cues >= 10_000 {
            48
        } else if total_cues >= 1_000 {
            40
        } else {
            32
        }
    }

    /// Hard vertical cap (`dp`) preventing `9:16` vertical videos from swallowing the phone screen.
    pub fn max_video_height_dp(usable_height_dp: f32, aspect_width: f32, aspect_height: f32) -> f32 {
        let ratio = if aspect_width > 0.0 {
            aspect_height / aspect_width
        } else {
            9.0 / 16.0
        };
        let natural = (usable_height_dp * 0.52) * ratio;
        let cap = usable_height_dp * 0.36;
        natural.min(cap).max(120.0)
    }
}

/// Priority Shedding Ladder for Mobile `Focus Translate` when the virtual keyboard (`IME`) is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusSheddingTier {
    /// `avail >= 490dp`: mini-media `72dp`, prev/next context visible, full ref box.
    Full,
    /// `400 <= avail < 490dp`: hide next context, cap ref box to 2 lines, compact prev pill.
    Compact,
    /// `avail < 400dp` (e.g. `360×740` + `300dp` Gboard): collapse mini-media to `56dp` (`100×56`).
    Tight,
}

impl FocusSheddingTier {
    /// Picks the exact tier for the remaining viewport height above the keyboard (`dp`).
    pub fn for_height_above_ime(avail_dp: f32) -> Self {
        if avail_dp >= 490.0 {
            Self::Full
        } else if avail_dp >= 400.0 {
            Self::Compact
        } else {
            Self::Tight
        }
    }

    /// Mini-media row height (`dp`), `0` when no video is attached.
    pub fn mini_media_height_dp(self, has_video: bool) -> u16 {
        if !has_video {
            0
        } else if matches!(self, Self::Tight) {
            56
        } else {
            72
        }
    }
}

/// Gap relationship between two consecutive cues.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GapKind {
    /// Meets or exceeds active QC profile `min_gap_ms`.
    Healthy(i64),
    /// Non-negative gap shorter than `min_gap_ms`.
    ShortGap(i64),
    /// Negative gap (time overlap in milliseconds).
    Overlap(i64),
}

/// Positioned timeline block supporting **asymmetric `48dp` active / `20dp` inactive** overlap lanes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineBlockLayout {
    /// Internal cue ID.
    pub cue_id: u64,
    /// 1-based cue display number.
    pub number: usize,
    /// Start timestamp in microseconds.
    pub start_us: i64,
    /// End timestamp in microseconds.
    pub end_us: i64,
    /// Assigned lane (`0` or `1`).
    pub lane: u8,
    /// Rendered block height in logical `dp` (`48` when active overlapping, `20` inactive overlapping, `68` solo).
    pub height_dp: u16,
    /// Whether this cue overlaps its neighbor.
    pub overlaps: bool,
    /// Highest QC severity for this cue.
    pub severity: QcSeverity,
}

/// Computes asymmetric dynamic 2-lane heights so touch handles stay `48dp` on the active cue.
pub fn compute_asymmetric_lanes(
    sub: &Subtitle,
    active_cue_id: u64,
    qc: &QcReport,
) -> Vec<TimelineBlockLayout> {
    let mut sev_by_num: BTreeMap<usize, QcSeverity> = BTreeMap::new();
    for issue in qc.issues.iter().filter(|i| i.code != "qc.empty_cue") {
        sev_by_num
            .entry(issue.cue_number)
            .and_modify(|s| {
                if issue.severity > *s {
                    *s = issue.severity;
                }
            })
            .or_insert(issue.severity);
    }

    let mut lane_end = [i64::MIN, i64::MIN];
    let mut lane_last_idx: [Option<usize>; 2] = [None, None];
    let mut raw: Vec<(usize, u8, bool)> = Vec::with_capacity(sub.cues.len());
    let mut any_overlap = false;

    for (i, cue) in sub.cues.iter().enumerate() {
        let s = cue.start.as_micros();
        let e = cue.end.as_micros();
        let overlaps = s < lane_end[0] || s < lane_end[1];
        if overlaps {
            any_overlap = true;
            if s < lane_end[0]
                && let Some(prev_i) = lane_last_idx[0]
            {
                raw[prev_i].2 = true;
            }
            if s < lane_end[1]
                && let Some(prev_i) = lane_last_idx[1]
            {
                raw[prev_i].2 = true;
            }
        }
        let lane = if s < lane_end[0] { 1u8 } else { 0u8 };
        if e >= lane_end[lane as usize] {
            lane_end[lane as usize] = e;
            lane_last_idx[lane as usize] = Some(i);
        }
        raw.push((i, lane, overlaps));
    }

    sub.cues
        .iter()
        .zip(raw)
        .map(|(cue, (i, lane, overlaps))| {
            let num = i + 1;
            let height_dp = if !any_overlap {
                64
            } else if cue.id == active_cue_id {
                48
            } else {
                20
            };
            TimelineBlockLayout {
                cue_id: cue.id,
                number: num,
                start_us: cue.start.as_micros(),
                end_us: cue.end.as_micros(),
                lane,
                height_dp,
                overlaps,
                severity: sev_by_num.get(&num).copied().unwrap_or(QcSeverity::Info),
            }
        })
        .collect()
}

/// Resolved live subtitle overlay for the video player at a given `playhead_ms`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VideoOverlayState {
    /// Clean rendered text (tags stripped, `\N` normalized, simultaneous cues joined).
    pub text: String,
    /// `true` when any active cue carries `<i>` or `{\i1}` styling.
    pub italic: bool,
    /// Vertical screen placement: `0` = bottom (default `\an1..3`), `1` = middle (`\an4..6`), `2` = top (`\an7..9`).
    pub align_v: i32,
    /// Number of non-empty cues simultaneously active at `playhead_ms`.
    pub active_count: usize,
}

fn parse_ass_align_v(raw: &str) -> Option<i32> {
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i + 3 < bytes.len() {
        if bytes[i] == b'\\' && bytes[i + 1] == b'a' && bytes[i + 2] == b'n' {
            match bytes[i + 3] {
                b'7'..=b'9' => return Some(2), // Top
                b'4'..=b'6' => return Some(1), // Middle
                b'1'..=b'3' => return Some(0), // Bottom
                _ => {}
            }
        }
        i += 1;
    }
    None
}

fn cue_has_italic_tag(raw: &str) -> bool {
    let lower = raw.to_ascii_lowercase();
    lower.contains("<i>") || lower.contains("\\i1")
}

/// Computes the exact tag-clean, multi-cue live video overlay active at `playhead_ms`.
pub fn compute_video_overlay_at(sub: &Subtitle, playhead_ms: i64) -> VideoOverlayState {
    let mut lines: Vec<String> = Vec::new();
    let mut italic = false;
    let mut align_v = 0i32;

    for cue in &sub.cues {
        if cue.is_comment {
            continue;
        }
        let cs = cue.start.as_millis_rounded();
        let ce = cue.end.as_millis_rounded();
        let active = playhead_ms >= cs && (playhead_ms < ce || (ce == cs && playhead_ms == cs));
        if !active {
            continue;
        }
        let (visible_raw, _) = strip_ass_drawing_segments(&cue.text);
        let normalized = visible_raw.replace("\\N", "\n").replace("\\n", "\n");
        let clean = strip_tags(&normalized).trim().to_string();
        if clean.is_empty() {
            continue;
        }
        if lines.is_empty()
            && let Some(av) = parse_ass_align_v(&cue.text)
        {
            align_v = av;
        }
        if cue_has_italic_tag(&cue.text) {
            italic = true;
        }
        lines.push(clean);
    }

    let active_count = lines.len();
    VideoOverlayState {
        text: lines.join("\n"),
        italic,
        align_v,
        active_count,
    }
}

/// Live telemetry readout for the active cue editor and hardware-style CPS VU meter.
#[derive(Debug, Clone, PartialEq)]
pub struct CueTelemetry {
    /// Reading speed in visible characters per second.
    pub cps: f64,
    /// Longest visible line in characters.
    pub max_cpl: usize,
    /// Number of lines in the cue.
    pub line_count: usize,
    /// Cue duration in milliseconds.
    pub duration_ms: i64,
    /// VU meter percentage (`0.0..=100.0`, where `76.9%` equals `100%` of `max_cps`).
    pub vu_percent: f32,
    /// Gap relative to the previous cue.
    pub gap_from_prev: Option<GapKind>,
}

/// Computes live [`CueTelemetry`] for one cue against the active [`QcProfile`].
pub fn compute_cue_telemetry(
    cue: &Cue,
    prev_cue: Option<&Cue>,
    profile: &QcProfile,
) -> CueTelemetry {
    let duration_ms = cue.duration().as_millis_rounded().max(1);
    if is_ass_drawing_only_cue(&cue.text) {
        return CueTelemetry {
            cps: 0.0,
            max_cpl: 0,
            line_count: 0,
            duration_ms,
            vu_percent: 0.0,
            gap_from_prev: None,
        };
    }
    let (visible_raw, _) = strip_ass_drawing_segments(&cue.text);
    let clean = strip_tags(&visible_raw);
    let lines: Vec<&str> = clean.lines().collect();
    let line_count = lines.len().max(1);
    let max_cpl = lines
        .iter()
        .map(|l| visible_char_count(l))
        .max()
        .unwrap_or(0);
    let total_chars: usize = lines.iter().map(|l| visible_char_count(l)).sum();
    let cps = (total_chars as f64) / ((duration_ms as f64) / 1000.0);
    let vu_percent = ((cps / (profile.max_cps * 1.3)) * 100.0).clamp(0.0, 100.0) as f32;

    let gap_from_prev = prev_cue
        .filter(|p| !is_ass_drawing_only_cue(&p.text))
        .map(|p| {
            let gap_ms = (cue.start - p.end).as_millis_rounded();
            if gap_ms < 0 {
                GapKind::Overlap(gap_ms)
            } else if gap_ms < profile.min_gap_ms {
                GapKind::ShortGap(gap_ms)
            } else {
                GapKind::Healthy(gap_ms)
            }
        });

    CueTelemetry {
        cps,
        max_cpl,
        line_count,
        duration_ms,
        vu_percent,
        gap_from_prev,
    }
}

/// Runs [`check_qc`] while excluding pure ASS vector drawing cues (`{\p1}`..`{\pN}`)
/// so vector boxes/shapes never produce false CPS, CPL, duration, or overlap errors on themselves
/// or on the spoken dialogue cues sharing their timestamps. All returned `cue_number`s remain
/// exact 1-based indices into `sub.cues`.
pub fn check_qc_ignoring_ass_drawings(sub: &Subtitle, profile: &QcProfile) -> QcReport {
    if !sub.cues.iter().any(|c| is_ass_drawing_only_cue(&c.text)) {
        return check_qc(sub, profile);
    }
    let mut filtered = Subtitle {
        cues: Vec::with_capacity(sub.cues.len()),
        ..Subtitle::new()
    };
    let mut orig_numbers: Vec<usize> = Vec::with_capacity(sub.cues.len());
    for (idx, cue) in sub.cues.iter().enumerate() {
        if is_ass_drawing_only_cue(&cue.text) {
            continue;
        }
        orig_numbers.push(idx + 1);
        filtered.cues.push(cue.clone());
    }
    let mut report = check_qc(&filtered, profile);
    for issue in &mut report.issues {
        if let Some(&orig) = orig_numbers.get(issue.cue_number.saturating_sub(1)) {
            issue.cue_number = orig;
        }
    }
    report
}

/// User glossary mapping enforcing consistent Persian spelling & character names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlossaryRule {
    /// Discouraged or inconsistent form (e.g. `"حیاط وحش"`).
    pub wrong: String,
    /// Canonical preferred form (e.g. `"حیات وحش"`).
    pub canonical: String,
}

/// Named in-memory snapshot for crash-recovery / manual checkpoints.
#[derive(Debug, Clone)]
pub struct SnapshotRecord {
    /// Stable snapshot ID.
    pub id: u64,
    /// Human-readable checkpoint label.
    pub label: String,
    /// Saved subtitle state.
    pub subtitle: Subtitle,
}

/// Entry in the Navigation Drawer Quick Filter / `Ctrl+K` Command Palette.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandItem {
    /// Stable command identifier.
    pub id: &'static str,
    /// English label.
    pub label_en: &'static str,
    /// Persian label.
    pub label_fa: &'static str,
    /// Optional keyboard shortcut hint.
    pub shortcut: &'static str,
}

/// Built-in commands powering both the Drawer Quick Filter and `Ctrl+K` Command Palette.
pub const BUILTIN_COMMANDS: &[CommandItem] = &[
    CommandItem { id: "open", label_en: "Open subtitle", label_fa: "باز کردن زیرنویس", shortcut: "Ctrl+O" },
    CommandItem { id: "export", label_en: "Export / Convert", label_fa: "خروجی و تبدیل فرمت", shortcut: "Ctrl+E" },
    CommandItem { id: "shift", label_en: "Shift timing", label_fa: "جابه‌جایی زمانی", shortcut: "" },
    CommandItem { id: "fps", label_en: "Convert FPS", label_fa: "تبدیل کسری FPS", shortcut: "" },
    CommandItem { id: "point_sync", label_en: "Visual point sync", label_fa: "سینک نقطه‌ای", shortcut: "" },
    CommandItem { id: "fix", label_en: "Fix common errors (42)", label_fa: "اصلاح خطاهای رایج", shortcut: "" },
    CommandItem { id: "search", label_en: "Search / Regex replace", label_fa: "جست‌وجو و جایگزینی", shortcut: "Ctrl+F" },
    CommandItem { id: "sdh", label_en: "Clean SDH / HI", label_fa: "پاک‌سازی SDH", shortcut: "" },
    CommandItem { id: "balance", label_en: "Auto-balance 2 lines", label_fa: "تراز ۲ سطری خط", shortcut: "Ctrl+Shift+B" },
    CommandItem { id: "split", label_en: "Split cue", label_fa: "تقسیم خط", shortcut: "Ctrl+Shift+S" },
    CommandItem { id: "glossary", label_en: "Glossary & consistency", label_fa: "واژه‌نامه و یکدستی", shortcut: "" },
    CommandItem { id: "snapshots", label_en: "Recovery snapshots", label_fa: "اسنپ‌شات‌های بازیابی", shortcut: "" },
    CommandItem { id: "qc_next", label_en: "Next QC issue", label_fa: "خطای QC بعدی", shortcut: "F8" },
];

/// Filters [`BUILTIN_COMMANDS`] case-insensitively across both EN and FA labels.
pub fn filter_commands(query: &str) -> Vec<&'static CommandItem> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return BUILTIN_COMMANDS.iter().collect();
    }
    BUILTIN_COMMANDS
        .iter()
        .filter(|c| {
            c.id.contains(&q)
                || c.label_en.to_lowercase().contains(&q)
                || c.label_fa.contains(query.trim())
        })
        .collect()
}

/// Formats an accessible TalkBack / VoiceOver announcement for a subtitle cue.
pub fn describe_cue_for_screen_reader(
    number: usize,
    cue: &Cue,
    telemetry: &CueTelemetry,
    profile: &QcProfile,
    persian: bool,
) -> String {
    let text = strip_tags(&cue.text).replace('\n', " ");
    let speed_warn = telemetry.cps > profile.max_cps;
    if persian {
        let warn = if speed_warn {
            format!("، هشدار سرعت بیشتر از سقف {}", profile.max_cps)
        } else {
            String::new()
        };
        format!(
            "خط {}، زمان {} تا {}، سرعت {:.1} کاراکتر بر ثانیه{}، متن: {}",
            number, cue.start, cue.end, telemetry.cps, warn, text
        )
    } else {
        let warn = if speed_warn {
            format!(", exceeds {} CPS limit", profile.max_cps)
        } else {
            String::new()
        };
        format!(
            "Cue {}, {} to {}, {:.1} CPS{}, {}",
            number, cue.start, cue.end, telemetry.cps, warn, text
        )
    }
}

/// Unified stateful application controller wrapping [`subcore`]'s JSON-RPC [`SessionHost`]
/// plus active-editor state, glossary, snapshots, and QC profile.
pub struct AppController {
    /// Underlying multi-document JSON-RPC host from `subcore`.
    pub host: SessionHost,
    /// Active subtitle document edited directly by UI actions.
    pub subtitle: Subtitle,
    /// Undo/redo history stack.
    pub history: HistoryStack,
    /// Active broadcast QC profile.
    pub qc_profile: QcProfile,
    /// Active UI glossary rules.
    pub glossary: Vec<GlossaryRule>,
    /// Named recovery snapshots.
    pub snapshots: Vec<SnapshotRecord>,
    next_snapshot_id: u64,
    /// Format registry reused for load/save operations.
    registry: FormatRegistry,
}

impl Default for AppController {
    fn default() -> Self {
        Self::new()
    }
}

impl AppController {
    /// Creates a new controller initialized with `Netflix FA (RTL)` QC profile and all 28 codecs.
    pub fn new() -> Self {
        Self {
            host: SessionHost::new(),
            subtitle: Subtitle::new(),
            history: HistoryStack::new(200),
            qc_profile: QcProfile::NETFLIX_FA,
            glossary: Vec::new(),
            snapshots: Vec::new(),
            next_snapshot_id: 1,
            registry: FormatRegistry::with_builtins(),
        }
    }

    /// Forward raw JSON-RPC 2.0 calls directly to `subcore::SessionHost`.
    pub fn rpc_json(&mut self, request_json: &str) -> String {
        self.host.handle_json(request_json)
    }

    /// Parses subtitle bytes (auto-detecting format & encoding incl. `Windows-1256`).
    pub fn open_bytes(&mut self, bytes: &[u8]) -> subcore::Result<(String, u8, String)> {
        let rep = self.registry.parse_bytes(bytes, &ParseOptions::default())?;
        self.subtitle = rep.subtitle;
        self.history.clear();
        Ok((rep.format_id.to_string(), rep.confidence, rep.encoding.name().to_string()))
    }

    /// Exports the current document as UTF-8 text in `format_id` (e.g. `"srt"`, `"vtt"`, `"ass"`).
    pub fn export_string(&self, format_id: &str) -> subcore::Result<String> {
        let bytes = self
            .registry
            .save_bytes(&self.subtitle, format_id, &SaveOptions::default())?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// Exports the current document as raw bytes (supports both text and binary formats like EBU-STL/PAC).
    pub fn export_bytes(&self, format_id: &str, opts: &SaveOptions) -> subcore::Result<Vec<u8>> {
        self.registry.save_bytes(&self.subtitle, format_id, opts)
    }

    /// Saves a named checkpoint snapshot of the active subtitle document.
    pub fn save_snapshot(&mut self, label: impl Into<String>) -> u64 {
        let id = self.next_snapshot_id;
        self.next_snapshot_id += 1;
        self.snapshots.insert(
            0,
            SnapshotRecord {
                id,
                label: label.into(),
                subtitle: self.subtitle.clone(),
            },
        );
        id
    }

    /// Restores a previously saved snapshot in one undoable transaction.
    pub fn restore_snapshot(&mut self, snapshot_id: u64) -> bool {
        if let Some(found) = self.snapshots.iter().find(|s| s.id == snapshot_id) {
            self.history.checkpoint("Restore snapshot", &self.subtitle);
            self.subtitle = found.subtitle.clone();
            true
        } else {
            false
        }
    }

    /// Applies a single `Shift` across all cues in one undoable transaction.
    pub fn shift_all_ms(&mut self, delta_ms: i64) {
        self.history.checkpoint("Shift timing", &self.subtitle);
        shift_all(&mut self.subtitle, Timestamp::from_millis(delta_ms));
    }

    /// Shifts cues according to `scope`: `0` = all cues, `1` = from `active_cue_id` to end,
    /// `2` = `active_cue_id` only. Clamps start/end to `>= 0` and records one undo checkpoint.
    pub fn shift_scope_ms(&mut self, scope: i32, active_cue_id: u64, delta_ms: i64) -> usize {
        if delta_ms == 0 || self.subtitle.cues.is_empty() {
            return 0;
        }
        let delta = Timestamp::from_millis(delta_ms);
        match scope {
            0 => {
                self.history.checkpoint("Shift all cues", &self.subtitle);
                shift_all(&mut self.subtitle, delta);
                for c in &mut self.subtitle.cues {
                    if c.start.as_micros() < 0 {
                        c.start = Timestamp::ZERO;
                    }
                    if c.end.as_micros() < c.start.as_micros() + 100_000 {
                        c.end = Timestamp::from_micros(c.start.as_micros() + 100_000);
                    }
                }
                self.subtitle.cues.len()
            }
            1 => {
                let Some(start_idx) = self.subtitle.cues.iter().position(|c| c.id == active_cue_id)
                else {
                    return 0;
                };
                self.history.checkpoint("Shift from active cue", &self.subtitle);
                let mut count = 0usize;
                for c in &mut self.subtitle.cues[start_idx..] {
                    let ns = c.start.as_micros().saturating_add(delta.as_micros()).max(0);
                    let ne = c
                        .end
                        .as_micros()
                        .saturating_add(delta.as_micros())
                        .max(ns.saturating_add(100_000));
                    c.start = Timestamp::from_micros(ns);
                    c.end = Timestamp::from_micros(ne);
                    count += 1;
                }
                self.subtitle.sort_by_time();
                count
            }
            _ => {
                let Some(idx) = self.subtitle.cues.iter().position(|c| c.id == active_cue_id) else {
                    return 0;
                };
                self.history.checkpoint("Shift active cue", &self.subtitle);
                let c = &mut self.subtitle.cues[idx];
                let ns = c.start.as_micros().saturating_add(delta.as_micros()).max(0);
                let ne = c
                    .end
                    .as_micros()
                    .saturating_add(delta.as_micros())
                    .max(ns.saturating_add(100_000));
                c.start = Timestamp::from_micros(ns);
                c.end = Timestamp::from_micros(ne);
                self.subtitle.sort_by_time();
                1
            }
        }
    }

    /// Nudges the start time of `cue_id` by `delta_ms` while keeping duration >= 150ms.
    pub fn nudge_cue_start(&mut self, cue_id: u64, delta_ms: i64) -> bool {
        let Some(idx) = self.subtitle.cues.iter().position(|c| c.id == cue_id) else {
            return false;
        };
        let cur_start = self.subtitle.cues[idx].start.as_millis_rounded();
        let cur_end = self.subtitle.cues[idx].end.as_millis_rounded();
        let next_start = (cur_start + delta_ms).clamp(0, (cur_end - 150).max(0));
        if next_start == cur_start {
            return false;
        }
        self.history.checkpoint("Adjust start time", &self.subtitle);
        self.subtitle.cues[idx].start = Timestamp::from_millis(next_start);
        true
    }

    /// Nudges the end time of `cue_id` by `delta_ms` while keeping duration >= 150ms.
    pub fn nudge_cue_end(&mut self, cue_id: u64, delta_ms: i64) -> bool {
        let Some(idx) = self.subtitle.cues.iter().position(|c| c.id == cue_id) else {
            return false;
        };
        let cur_start = self.subtitle.cues[idx].start.as_millis_rounded();
        let cur_end = self.subtitle.cues[idx].end.as_millis_rounded();
        let next_end = (cur_end + delta_ms).max(cur_start + 150);
        if next_end == cur_end {
            return false;
        }
        self.history.checkpoint("Adjust end time", &self.subtitle);
        self.subtitle.cues[idx].end = Timestamp::from_millis(next_end);
        true
    }

    /// Sets the start time of `cue_id` directly to `start_ms` (e.g. current playhead).
    pub fn set_cue_start_ms(&mut self, cue_id: u64, start_ms: i64) -> bool {
        let Some(idx) = self.subtitle.cues.iter().position(|c| c.id == cue_id) else {
            return false;
        };
        let s = start_ms.max(0);
        let cur_start = self.subtitle.cues[idx].start.as_millis_rounded();
        let cur_end = self.subtitle.cues[idx].end.as_millis_rounded();
        let next_end = if cur_end < s.saturating_add(250) {
            s.saturating_add(1000)
        } else {
            cur_end
        };
        if s == cur_start && next_end == cur_end {
            return false;
        }
        self.history.checkpoint("Set start to playhead", &self.subtitle);
        self.subtitle.cues[idx].start = Timestamp::from_millis(s);
        self.subtitle.cues[idx].end = Timestamp::from_millis(next_end);
        self.subtitle.sort_by_time();
        true
    }

    /// Sets the end time of `cue_id` directly to `end_ms` (e.g. current playhead).
    pub fn set_cue_end_ms(&mut self, cue_id: u64, end_ms: i64) -> bool {
        let Some(idx) = self.subtitle.cues.iter().position(|c| c.id == cue_id) else {
            return false;
        };
        let cur_start = self.subtitle.cues[idx].start.as_millis_rounded();
        let cur_end = self.subtitle.cues[idx].end.as_millis_rounded();
        let e = end_ms.max(cur_start.saturating_add(200));
        if e == cur_end {
            return false;
        }
        self.history.checkpoint("Set end to playhead", &self.subtitle);
        self.subtitle.cues[idx].end = Timestamp::from_millis(e);
        true
    }

    /// Fixes overlapping consecutive spoken cues by trimming the earlier cue's end time to respect
    /// `min_gap_ms` (pure ASS vector drawing cues are left untouched so background boxes stay aligned).
    pub fn fix_overlaps(&mut self) -> usize {
        if self.subtitle.cues.len() < 2 {
            return 0;
        }
        let min_gap = self.qc_profile.min_gap_ms.max(0);
        let mut next = self.subtitle.clone();
        let spoken_indices: Vec<usize> = next
            .cues
            .iter()
            .enumerate()
            .filter(|(_, c)| !is_ass_drawing_only_cue(&c.text))
            .map(|(i, _)| i)
            .collect();
        let mut fixed = 0usize;
        for pair in spoken_indices.windows(2) {
            let i = pair[0];
            let j = pair[1];
            let next_start = next.cues[j].start.as_millis_rounded();
            let cur_start = next.cues[i].start.as_millis_rounded();
            let cur_end = next.cues[i].end.as_millis_rounded();
            let max_allowed = next_start - min_gap;
            if cur_end > max_allowed && max_allowed > cur_start + 150 {
                next.cues[i].end = Timestamp::from_millis(max_allowed);
                fixed += 1;
            }
        }
        if fixed > 0 {
            self.history.checkpoint("Fix overlaps", &self.subtitle);
            self.subtitle = next;
        }
        fixed
    }

    /// Deletes `cue_id` in one undoable transaction and returns the next active cue ID (if any).
    pub fn delete_cue(&mut self, cue_id: u64) -> Option<u64> {
        let idx = self.subtitle.cues.iter().position(|c| c.id == cue_id)?;
        self.history.checkpoint("Delete cue", &self.subtitle);
        self.subtitle.cues.remove(idx);
        let next_idx = idx.min(self.subtitle.cues.len().saturating_sub(1));
        self.subtitle.cues.get(next_idx).map(|c| c.id)
    }

    /// Deletes all cues whose IDs are in `cue_ids` in **one atomic undoable transaction**.
    ///
    /// Returns `(deleted_count, next_active_cue_id)`. Preserves `current_active_id` if it
    /// survived; otherwise picks the nearest surviving cue around the first deleted position.
    pub fn delete_cues_by_ids(
        &mut self,
        cue_ids: &std::collections::BTreeSet<u64>,
        current_active_id: u64,
    ) -> (usize, Option<u64>) {
        if cue_ids.is_empty() || self.subtitle.cues.is_empty() {
            let cur = self
                .subtitle
                .cues
                .iter()
                .find(|c| c.id == current_active_id)
                .map(|c| c.id)
                .or_else(|| self.subtitle.cues.first().map(|c| c.id));
            return (0, cur);
        }
        let Some(first_removed_idx) = self
            .subtitle
            .cues
            .iter()
            .position(|c| cue_ids.contains(&c.id))
        else {
            let cur = self
                .subtitle
                .cues
                .iter()
                .find(|c| c.id == current_active_id)
                .map(|c| c.id)
                .or_else(|| self.subtitle.cues.first().map(|c| c.id));
            return (0, cur);
        };
        let active_survives = !cue_ids.contains(&current_active_id)
            && self.subtitle.cues.iter().any(|c| c.id == current_active_id);

        self.history.checkpoint("Delete cues", &self.subtitle);
        let before = self.subtitle.cues.len();
        self.subtitle.cues.retain(|c| !cue_ids.contains(&c.id));
        let deleted = before.saturating_sub(self.subtitle.cues.len());

        let next_active = if active_survives {
            Some(current_active_id)
        } else if self.subtitle.cues.is_empty() {
            None
        } else {
            let next_idx = first_removed_idx.min(self.subtitle.cues.len() - 1);
            Some(self.subtitle.cues[next_idx].id)
        };
        (deleted, next_active)
    }

    /// Deletes a 1-based inclusive range of cues (`from_1..=to_1`) in **one atomic undoable transaction**.
    ///
    /// Returns `(deleted_count, next_active_cue_id)`. Returns `(0, current)` without adding an
    /// undo checkpoint if `from_1 == 0`, `to_1 < from_1`, or `from_1 > cues.len()`.
    pub fn delete_cue_range(
        &mut self,
        from_1: usize,
        to_1: usize,
        current_active_id: u64,
    ) -> (usize, Option<u64>) {
        let total = self.subtitle.cues.len();
        if total == 0 || from_1 == 0 || to_1 < from_1 || from_1 > total {
            let cur = self
                .subtitle
                .cues
                .iter()
                .find(|c| c.id == current_active_id)
                .map(|c| c.id)
                .or_else(|| self.subtitle.cues.first().map(|c| c.id));
            return (0, cur);
        }
        let start_idx = from_1 - 1;
        let end_idx = (to_1 - 1).min(total - 1);
        let ids: std::collections::BTreeSet<u64> = self.subtitle.cues[start_idx..=end_idx]
            .iter()
            .map(|c| c.id)
            .collect();
        self.delete_cues_by_ids(&ids, current_active_id)
    }

    /// Runs a non-destructive search/regex preview across the current document.
    pub fn search_preview(&self, query: &SearchQuery) -> Result<SearchReport, String> {
        preview_search(&self.subtitle, query)
    }

    /// Replaces only selected (non-excluded) matches in one atomic undoable transaction,
    /// returning `(occurrences, cues_modified)`.
    pub fn replace_selected_with_query(
        &mut self,
        query: &SearchQuery,
        excluded_cue_ids: &std::collections::BTreeSet<u64>,
    ) -> Result<(usize, usize), String> {
        let preview = preview_search(&self.subtitle, query)?;
        let would_change = preview
            .hits
            .iter()
            .any(|h| !excluded_cue_ids.contains(&h.cue_id) && h.before_text != h.after_text);
        if !would_change {
            return Ok((0, 0));
        }
        self.history.checkpoint("Search & Replace", &self.subtitle);
        execute_replace_selected(&mut self.subtitle, query, excluded_cue_ids)
    }

    /// Replaces all matches in one atomic undoable transaction, returning `(occurrences, cues_modified)`.
    pub fn replace_all_with_query(&mut self, query: &SearchQuery) -> Result<(usize, usize), String> {
        let empty = std::collections::BTreeSet::new();
        self.replace_selected_with_query(query, &empty)
    }

    /// Converts subtitle frame rate using exact rational arithmetic.
    pub fn convert_fps(&mut self, from: FrameRate, to: FrameRate) -> subcore::Result<()> {
        let mut next = self.subtitle.clone();
        change_frame_rate(&mut next, from, to)?;
        self.history.checkpoint("Convert FPS", &self.subtitle);
        self.subtitle = next;
        Ok(())
    }

    /// Fits least-squares linear drift from 2+ `(old, new)` anchors and applies it atomically.
    pub fn apply_linear_sync(&mut self, points: &[(Timestamp, Timestamp)]) -> subcore::Result<LinearSync> {
        let fit = LinearSync::fit_points(points)?;
        self.history.checkpoint("Linear sync", &self.subtitle);
        fit.apply(&mut self.subtitle);
        Ok(fit)
    }

    /// Snaps cue boundaries to detected video shot changes while respecting `min_gap_ms`.
    pub fn snap_cuts(&mut self, shot_changes: &[Timestamp], threshold_ms: i64) -> usize {
        let mut next = self.subtitle.clone();
        let snapped = snap_to_shot_changes(
            &mut next,
            shot_changes,
            Timestamp::from_millis(threshold_ms),
            Timestamp::from_millis(self.qc_profile.min_gap_ms),
        );
        if snapped > 0 {
            self.history.checkpoint("Snap to shot changes", &self.subtitle);
            self.subtitle = next;
        }
        snapped
    }

    /// Smart tag-safe Persian/English 2-line balancer for one cue.
    pub fn auto_break_cue(&mut self, index: usize) -> bool {
        let Some(cue) = self.subtitle.cues.get(index) else {
            return false;
        };
        let opts = BreakOptions {
            max_line_length: self.qc_profile.max_cpl,
            single_line_max: self.qc_profile.max_cpl,
            preserve_dialogue: true,
        };
        let env = CueStyleEnvelope::extract(cue, &self.subtitle);
        let next = if !env.is_multi_span {
            let broken = auto_break_line(&env.clean_text, &opts);
            env.compose(&broken)
        } else {
            auto_break_line(&cue.text, &opts)
        };
        if next != cue.text {
            self.history.checkpoint("Auto-break cue", &self.subtitle);
            self.subtitle.cues[index].text = next;
            true
        } else {
            false
        }
    }

    /// Splits a cue into two proportional cues (undoable; never pushes a checkpoint on failure).
    pub fn split_at(&mut self, index: usize) -> subcore::Result<()> {
        let mut next = self.subtitle.clone();
        split_cue(&mut next, index)?;
        self.history.checkpoint("Split cue", &self.subtitle);
        self.subtitle = next;
        Ok(())
    }

    /// Merges cue `index` with `index + 1` (undoable; never pushes a checkpoint on failure).
    pub fn merge_next(&mut self, index: usize, as_dialogue: bool) -> subcore::Result<()> {
        let mut next = self.subtitle.clone();
        merge_cues(&mut next, index, as_dialogue)?;
        self.history.checkpoint("Merge cues", &self.subtitle);
        self.subtitle = next;
        Ok(())
    }

    /// Moves the first word of line 2 up to the end of line 1 (Subtitle Edit `MoveWordUp`).
    pub fn move_word_up_cue(&mut self, index: usize) -> bool {
        let Some(cue) = self.subtitle.cues.get(index) else {
            return false;
        };
        let env = CueStyleEnvelope::extract(cue, &self.subtitle);
        let next = if !env.is_multi_span {
            env.compose(&subcore::tools::move_word_up(&env.clean_text))
        } else {
            subcore::tools::move_word_up(&cue.text)
        };
        if next != cue.text {
            self.history.checkpoint("Move word up", &self.subtitle);
            self.subtitle.cues[index].text = next;
            true
        } else {
            false
        }
    }

    /// Moves the last word of line 1 down to the start of line 2 (Subtitle Edit `MoveWordDown`).
    pub fn move_word_down_cue(&mut self, index: usize) -> bool {
        let Some(cue) = self.subtitle.cues.get(index) else {
            return false;
        };
        let env = CueStyleEnvelope::extract(cue, &self.subtitle);
        let next = if !env.is_multi_span {
            env.compose(&subcore::tools::move_word_down(&env.clean_text))
        } else {
            subcore::tools::move_word_down(&cue.text)
        };
        if next != cue.text {
            self.history.checkpoint("Move word down", &self.subtitle);
            self.subtitle.cues[index].text = next;
            true
        } else {
            false
        }
    }

    /// Inserts a new 2-second cue immediately before `index` (or at `0..2s` if empty).
    pub fn insert_cue_before(&mut self, index: usize) -> u64 {
        self.history.checkpoint("Insert cue before", &self.subtitle);
        let (start_ms, end_ms) = if let Some(cur) = self.subtitle.cues.get(index) {
            let cur_s = cur.start.as_millis_rounded();
            let prev_e = index
                .checked_sub(1)
                .and_then(|pi| self.subtitle.cues.get(pi))
                .map(|p| p.end.as_millis_rounded())
                .unwrap_or(0);
            let gap = cur_s - prev_e;
            if gap >= 500 {
                let s = (prev_e + 40).max(0);
                let e = (cur_s - 40).max(s + 300).min(s + 2000);
                (s, e)
            } else {
                let s = (cur_s - 1500).max(0);
                (s, (cur_s - 40).max(s + 400))
            }
        } else {
            (0, 2000)
        };
        let id = self.subtitle.push_cue(
            Timestamp::from_millis(start_ms),
            Timestamp::from_millis(end_ms),
            "",
        );
        self.subtitle.sort_by_time();
        id
    }

    /// Inserts a new 2-second cue immediately after `index` (or at `0..2s` if empty).
    pub fn insert_cue_after(&mut self, index: usize) -> u64 {
        self.history.checkpoint("Insert cue after", &self.subtitle);
        let (start_ms, end_ms) = if let Some(cur) = self.subtitle.cues.get(index) {
            let cur_e = cur.end.as_millis_rounded();
            let next_s = self
                .subtitle
                .cues
                .get(index + 1)
                .map(|n| n.start.as_millis_rounded());
            let s = cur_e + 40;
            let e = match next_s {
                Some(ns) if ns > s + 350 => (ns - 40).min(s + 2000),
                _ => s + 2000,
            };
            (s, e)
        } else {
            (0, 2000)
        };
        let id = self.subtitle.push_cue(
            Timestamp::from_millis(start_ms),
            Timestamp::from_millis(end_ms),
            "",
        );
        self.subtitle.sort_by_time();
        id
    }

    /// Duplicates cue `index` right after it in one undoable transaction.
    pub fn duplicate_cue(&mut self, index: usize) -> Option<u64> {
        let cur = self.subtitle.cues.get(index)?.clone();
        self.history.checkpoint("Duplicate cue", &self.subtitle);
        let dur_ms = cur.duration().as_millis_rounded().max(500);
        let s = cur.end.as_millis_rounded() + 40;
        let e = s + dur_ms;
        let id = self.subtitle.push_cue(
            Timestamp::from_millis(s),
            Timestamp::from_millis(e),
            cur.text,
        );
        self.subtitle.sort_by_time();
        Some(id)
    }

    /// Applies all configured glossary rules in a single undoable transaction.
    pub fn unify_glossary(&mut self) -> usize {
        if self.glossary.is_empty() {
            return 0;
        }
        let mut changed = 0usize;
        let mut next = self.subtitle.clone();
        for cue in &mut next.cues {
            let mut updated = cue.text.clone();
            for rule in &self.glossary {
                if !rule.wrong.is_empty() && updated.contains(&rule.wrong) {
                    updated = updated.replace(&rule.wrong, &rule.canonical);
                }
            }
            if updated != cue.text {
                cue.text = updated;
                changed += 1;
            }
        }
        if changed > 0 {
            self.history.checkpoint("Unify glossary", &self.subtitle);
            self.subtitle = next;
        }
        changed
    }

    /// Commits a newly spotted cue from `Hold-to-Spot` or single-tap `In`/`Out` (with BT latency offset).
    pub fn commit_spotted_cue(&mut self, start_ms: i64, end_ms: i64, bt_latency_offset_ms: i64, text: impl Into<String>) -> u64 {
        self.history.checkpoint("Spot cue", &self.subtitle);
        let s = Timestamp::from_millis((start_ms - bt_latency_offset_ms).max(0));
        let e = Timestamp::from_millis((end_ms - bt_latency_offset_ms).max(s.as_millis_rounded() + 250));
        let id = self.subtitle.push_cue(s, e, text);
        self.subtitle.sort_by_time();
        id
    }

    /// Runs the active QC linter over the whole document (ignoring pure ASS vector drawing shapes).
    pub fn run_qc(&self) -> QcReport {
        check_qc_ignoring_ass_drawings(&self.subtitle, &self.qc_profile)
    }

    /// Steps back one transaction, returning its label if available.
    pub fn undo(&mut self) -> Option<String> {
        self.history.undo(&mut self.subtitle)
    }

    /// Steps forward one transaction, returning its label if available.
    pub fn redo(&mut self) -> Option<String> {
        self.history.redo(&mut self.subtitle)
    }
}

/// Converts Persian (`۰-۹`) and Arabic-Indic (`٠-٩`) numerals to ASCII `0-9`
/// while preserving all other characters (such as `:`, `.`, `,`, `#`).
pub fn normalize_numerals(input: &str) -> String {
    input
        .chars()
        .map(|c| match c {
            '\u{06F0}'..='\u{06F9}' => char::from_u32(('0' as u32) + (c as u32 - 0x06F0)).unwrap_or(c),
            '\u{0660}'..='\u{0669}' => char::from_u32(('0' as u32) + (c as u32 - 0x0660)).unwrap_or(c),
            '\u{066B}' | '\u{060C}' => '.',
            _ => c,
        })
        .collect()
}

/// Parses a human-entered timecode (`MM:SS`, `HH:MM:SS`, `MM:SS.mmm`, `HH:MM:SS,mmm`) into milliseconds.
pub fn parse_goto_timecode_ms(raw: &str) -> Option<i64> {
    let norm = normalize_numerals(raw);
    let cleaned = norm.trim().replace(',', ".");
    if !cleaned.contains(':') {
        return None;
    }
    let parts: Vec<&str> = cleaned.split(':').collect();
    if parts.len() != 2 && parts.len() != 3 {
        return None;
    }
    let (hours, minutes, sec_part) = if parts.len() == 3 {
        (parts[0].trim().parse::<i64>().ok()?, parts[1].trim().parse::<i64>().ok()?, parts[2].trim())
    } else {
        (0i64, parts[0].trim().parse::<i64>().ok()?, parts[1].trim())
    };
    if hours < 0 || minutes < 0 {
        return None;
    }
    let (secs, ms) = if let Some((s_str, frac_str)) = sec_part.split_once('.') {
        let s = s_str.parse::<i64>().ok()?;
        let frac_digits: String = frac_str.chars().take(3).collect();
        if frac_digits.is_empty() || !frac_digits.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let scale = match frac_digits.len() {
            1 => 100,
            2 => 10,
            _ => 1,
        };
        (s, frac_digits.parse::<i64>().ok()? * scale)
    } else {
        (sec_part.parse::<i64>().ok()?, 0i64)
    };
    if secs < 0 {
        return None;
    }
    let total_secs = hours
        .checked_mul(3600)?
        .checked_add(minutes.checked_mul(60)?)?
        .checked_add(secs)?;
    total_secs.checked_mul(1000)?.checked_add(ms)
}

/// Resolves a user "Go to Line / Timecode" query into a 0-based cue index.
///
/// Supports:
/// - 1-based line numbers in ASCII, Persian (`۱۹۰۰`), or Arabic-Indic (`١٩٠٠`) digits, with optional `#` prefix.
///   Numbers greater than `cues.len()` clamp cleanly to the last line; `0` or empty input returns `None`.
/// - Timecodes (`MM:SS`, `HH:MM:SS`, `HH:MM:SS.mmm`) in ASCII/Persian/Arabic digits, jumping to the cue
///   covering that timestamp or the closest cue on the timeline.
pub fn resolve_goto_target(raw: &str, cues: &[Cue]) -> Option<usize> {
    if cues.is_empty() {
        return None;
    }
    let norm = normalize_numerals(raw);
    let trimmed = norm.trim().trim_start_matches('#').trim();
    if trimmed.is_empty() {
        return None;
    }

    if trimmed.contains(':') {
        let target_ms = parse_goto_timecode_ms(trimmed)?;
        // 1. Prefer a cue actively covering `target_ms`
        if let Some((idx, _)) = cues.iter().enumerate().find(|(_, c)| {
            target_ms >= c.start.as_millis_rounded() && target_ms <= c.end.as_millis_rounded()
        }) {
            return Some(idx);
        }
        // 2. Otherwise pick the cue with the closest start timestamp
        return cues
            .iter()
            .enumerate()
            .min_by_key(|(_, c)| c.start.as_millis_rounded().abs_diff(target_ms))
            .map(|(idx, _)| idx);
    }

    let line_num: usize = trimmed.replace([',', ' ', '_'], "").parse().ok()?;
    if line_num == 0 {
        return None;
    }
    Some(line_num.saturating_sub(1).min(cues.len() - 1))
}

/// Finds the 0-based index of the first untranslated (blank) cue, if any exists
/// (ignoring pure ASS vector drawing cues).
pub fn find_first_untranslated_cue(cues: &[Cue]) -> Option<usize> {
    cues.iter()
        .position(|c| !is_ass_drawing_only_cue(&c.text) && c.plain_text().trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_size_class_2d_breakpoints() {
        assert_eq!(WindowSizeClass::classify(360.0, 740.0), WindowSizeClass::CompactPortrait);
        assert_eq!(WindowSizeClass::classify(844.0, 390.0), WindowSizeClass::CompactLandscape);
        assert_eq!(WindowSizeClass::classify(768.0, 1024.0), WindowSizeClass::Medium);
        assert_eq!(WindowSizeClass::classify(960.0, 720.0), WindowSizeClass::ExpandedStandard);
        assert!(!WindowSizeClass::ExpandedStandard.inspector_pushes_layout());
        assert_eq!(WindowSizeClass::classify(1280.0, 800.0), WindowSizeClass::ExpandedWide);
        assert!(WindowSizeClass::ExpandedWide.inspector_pushes_layout());
        assert_eq!(WindowSizeClass::cue_number_column_dp(500), 32);
        assert_eq!(WindowSizeClass::cue_number_column_dp(2500), 40);
        assert_eq!(WindowSizeClass::cue_number_column_dp(12000), 48);
    }

    #[test]
    fn focus_shedding_ladder() {
        assert_eq!(FocusSheddingTier::for_height_above_ime(520.0), FocusSheddingTier::Full);
        assert_eq!(FocusSheddingTier::for_height_above_ime(440.0), FocusSheddingTier::Compact);
        assert_eq!(FocusSheddingTier::for_height_above_ime(392.0), FocusSheddingTier::Tight);
        assert_eq!(FocusSheddingTier::Tight.mini_media_height_dp(true), 56);
        assert_eq!(FocusSheddingTier::Full.mini_media_height_dp(false), 0);
    }

    #[test]
    fn asymmetric_overlap_lanes_keep_48dp_active() {
        let mut sub = Subtitle::new();
        let id1 = sub.push_cue(Timestamp::from_millis(1000), Timestamp::from_millis(4000), "First");
        let id2 = sub.push_cue(Timestamp::from_millis(3500), Timestamp::from_millis(6000), "Overlap");
        let qc = check_qc(&sub, &QcProfile::NETFLIX_FA);
        let lanes = compute_asymmetric_lanes(&sub, id2, &qc);
        assert_eq!(lanes.len(), 2);
        let b1 = lanes.iter().find(|b| b.cue_id == id1).unwrap();
        let b2 = lanes.iter().find(|b| b.cue_id == id2).unwrap();
        assert_eq!(b2.height_dp, 48);
        assert_eq!(b1.height_dp, 20);
        assert_ne!(b1.lane, b2.lane);
    }

    #[test]
    fn controller_shift_glossary_snapshot_and_undo() {
        let mut ctrl = AppController::new();
        ctrl.subtitle.push_cue(Timestamp::from_millis(1000), Timestamp::from_millis(3500), "مستند حیاط وحش");
        ctrl.glossary.push(GlossaryRule {
            wrong: "حیاط وحش".into(),
            canonical: "حیات وحش".into(),
        });
        let snap_id = ctrl.save_snapshot("initial");
        assert_eq!(ctrl.unify_glossary(), 1);
        assert_eq!(ctrl.subtitle.cues[0].text, "مستند حیات وحش");
        assert!(ctrl.undo().is_some());
        assert_eq!(ctrl.subtitle.cues[0].text, "مستند حیاط وحش");

        ctrl.shift_all_ms(500);
        assert_eq!(ctrl.subtitle.cues[0].start.as_millis_rounded(), 1500);
        assert!(ctrl.restore_snapshot(snap_id));
        assert_eq!(ctrl.subtitle.cues[0].start.as_millis_rounded(), 1000);
    }

    #[test]
    fn controller_spot_and_linear_sync() {
        let mut ctrl = AppController::new();
        ctrl.commit_spotted_cue(2000, 4000, 150, "Spotted");
        assert_eq!(ctrl.subtitle.cues[0].start.as_millis_rounded(), 1850);
        assert_eq!(ctrl.subtitle.cues[0].end.as_millis_rounded(), 3850);

        ctrl.subtitle.push_cue(Timestamp::from_millis(10_000), Timestamp::from_millis(12_000), "End");
        let fit = ctrl
            .apply_linear_sync(&[
                (Timestamp::from_millis(1850), Timestamp::from_millis(2850)),
                (Timestamp::from_millis(10_000), Timestamp::from_millis(11_000)),
            ])
            .expect("linear sync fit");
        assert!((fit.scale - 1.0).abs() < 1e-6);
        assert_eq!(ctrl.subtitle.cues[0].start.as_millis_rounded(), 2850);
    }

    #[test]
    fn video_overlay_strips_tags_handles_overlap_and_gaps() {
        let mut sub = Subtitle::new();
        sub.push_cue(
            Timestamp::from_millis(1000),
            Timestamp::from_millis(3000),
            "{\\an8}<i>فصل ۲</i>\\Nقسمت ۸",
        );
        sub.push_cue(
            Timestamp::from_millis(2500),
            Timestamp::from_millis(4500),
            "NO TAIL TO TELL",
        );
        // Before any cue -> empty
        assert_eq!(compute_video_overlay_at(&sub, 500).active_count, 0);
        // Single top-aligned italic cue
        let o1 = compute_video_overlay_at(&sub, 1500);
        assert_eq!(o1.active_count, 1);
        assert_eq!(o1.align_v, 2);
        assert!(o1.italic);
        assert_eq!(o1.text, "فصل ۲\nقسمت ۸");
        // Overlap region -> both active cues cleanly joined
        let o2 = compute_video_overlay_at(&sub, 2700);
        assert_eq!(o2.active_count, 2);
        assert_eq!(o2.text, "فصل ۲\nقسمت ۸\nNO TAIL TO TELL");
        // After all cues -> empty gap
        assert!(compute_video_overlay_at(&sub, 5000).text.is_empty());
    }

    #[test]
    fn command_palette_and_screen_reader_text() {
        assert!(!filter_commands("fps").is_empty());
        assert!(!filter_commands("واژه‌نامه").is_empty());
        let mut sub = Subtitle::new();
        sub.push_cue(Timestamp::from_millis(0), Timestamp::from_millis(2000), "سلام دنیا");
        let tel = compute_cue_telemetry(&sub.cues[0], None, &QcProfile::NETFLIX_FA);
        let desc = describe_cue_for_screen_reader(1, &sub.cues[0], &tel, &QcProfile::NETFLIX_FA, true);
        assert!(desc.contains("خط 1"));
    }

    #[test]
    fn goto_target_parses_ascii_persian_arabic_lines_and_timecodes() {
        let mut sub = Subtitle::new();
        for i in 0..2000u64 {
            let start = (i * 2000) as i64;
            let text = if i == 1450 { "" } else { "line" };
            sub.push_cue(Timestamp::from_millis(start), Timestamp::from_millis(start + 1500), text);
        }
        assert_eq!(resolve_goto_target("1900", &sub.cues), Some(1899));
        assert_eq!(resolve_goto_target("#1900", &sub.cues), Some(1899));
        assert_eq!(resolve_goto_target("۱۹۰۰", &sub.cues), Some(1899));
        assert_eq!(resolve_goto_target("١٩٠٠", &sub.cues), Some(1899));
        assert_eq!(resolve_goto_target("99999", &sub.cues), Some(1999));
        assert_eq!(resolve_goto_target("0", &sub.cues), None);
        assert_eq!(resolve_goto_target("", &sub.cues), None);

        // 01:00 -> 60_000ms -> cue index 30 (starts at 60_000ms)
        assert_eq!(resolve_goto_target("01:00", &sub.cues), Some(30));
        assert_eq!(resolve_goto_target("۰۱:۰۰", &sub.cues), Some(30));
        // 1:03:20 -> 3_800_000ms -> cue index 1900 (starts at 3_800_000ms)
        assert_eq!(resolve_goto_target("1:03:20", &sub.cues), Some(1900));

        assert_eq!(find_first_untranslated_cue(&sub.cues), Some(1450));
    }

    #[test]
    fn bulk_delete_selected_ids_is_single_atomic_undo() {
        let mut ctrl = AppController::new();
        let mut ids = Vec::new();
        for i in 0..10u64 {
            ids.push(ctrl.subtitle.push_cue(
                Timestamp::from_millis((i * 2000) as i64),
                Timestamp::from_millis((i * 2000 + 1500) as i64),
                format!("Line {}", i + 1),
            ));
        }
        let to_del: std::collections::BTreeSet<u64> = [ids[1], ids[3], ids[7]].into_iter().collect();
        let (deleted, next_active) = ctrl.delete_cues_by_ids(&to_del, ids[3]);
        assert_eq!(deleted, 3);
        assert_eq!(ctrl.subtitle.cues.len(), 7);
        assert_eq!(next_active, Some(ids[2]));
        assert_eq!(ctrl.subtitle.cues[0].text, "Line 1");
        assert_eq!(ctrl.subtitle.cues[1].text, "Line 3");

        // Single undo restores all 3 lines at once!
        assert!(ctrl.undo().is_some());
        assert_eq!(ctrl.subtitle.cues.len(), 10);
        assert_eq!(ctrl.subtitle.cues[1].text, "Line 2");
        assert_eq!(ctrl.subtitle.cues[3].text, "Line 4");
        assert_eq!(ctrl.subtitle.cues[7].text, "Line 8");
    }

    #[test]
    fn bulk_delete_range_validates_and_handles_full_clear() {
        let mut ctrl = AppController::new();
        let mut ids = Vec::new();
        for i in 0..6u64 {
            ids.push(ctrl.subtitle.push_cue(
                Timestamp::from_millis((i * 2000) as i64),
                Timestamp::from_millis((i * 2000 + 1500) as i64),
                format!("L{}", i + 1),
            ));
        }
        // Invalid inverted range does nothing and creates no undo entry
        assert_eq!(ctrl.delete_cue_range(4, 2, ids[0]).0, 0);
        assert!(ctrl.undo().is_none());

        // Delete 2..=4 (3 cues) while active is #1 (preserved)
        let (d1, next1) = ctrl.delete_cue_range(2, 4, ids[0]);
        assert_eq!(d1, 3);
        assert_eq!(next1, Some(ids[0]));
        assert_eq!(ctrl.subtitle.cues.len(), 3);
        assert_eq!(ctrl.subtitle.cues[1].text, "L5");

        // Delete remaining 1..=3 -> empty list, next_active = None
        let (d2, next2) = ctrl.delete_cue_range(1, 3, ids[0]);
        assert_eq!(d2, 3);
        assert_eq!(next2, None);
        assert!(ctrl.subtitle.cues.is_empty());

        // Undo restores the 3 cues, second undo restores all 6
        assert!(ctrl.undo().is_some());
        assert_eq!(ctrl.subtitle.cues.len(), 3);
        assert!(ctrl.undo().is_some());
        assert_eq!(ctrl.subtitle.cues.len(), 6);
    }

    #[test]
    fn qc_and_telemetry_ignore_ass_vector_drawing_boxes_without_false_overlaps() {
        let mut ctrl = AppController::new();
        ctrl.subtitle.push_cue(
            Timestamp::from_millis(1000),
            Timestamp::from_millis(2600),
            "{\\an7\\p1}m 22 0 l 498 0 b 510.2 0 520 9.8 520 22 l 520 84 b 520 96.2 510.2 106 498 106",
        );
        ctrl.subtitle.push_cue(
            Timestamp::from_millis(1000),
            Timestamp::from_millis(2600),
            "انفجار رو می‌بینی.",
        );
        ctrl.subtitle.push_cue(
            Timestamp::from_millis(3000),
            Timestamp::from_millis(5000),
            "{\\an7\\p1}m 0 0 l 200 0 l 200 80 l 0 80",
        );
        ctrl.subtitle.push_cue(
            Timestamp::from_millis(3000),
            Timestamp::from_millis(3400),
            "خیلی کوتاه",
        );

        let tel0 = compute_cue_telemetry(&ctrl.subtitle.cues[0], None, &ctrl.qc_profile);
        assert_eq!(tel0.cps, 0.0);
        assert_eq!(tel0.max_cpl, 0);
        assert_eq!(tel0.vu_percent, 0.0);

        let qc = ctrl.run_qc();
        // Zero issues on drawing cues (#1, #3) and zero false overlap on #2!
        assert!(qc.issues.iter().all(|i| i.cue_number != 1 && i.cue_number != 3));
        assert!(qc.issues.iter().all(|i| i.code != "qc.overlap"));
        // Real issue on #4 (400ms < 833ms min duration) is remapped accurately to cue_number == 4
        assert!(qc.issues.iter().any(|i| i.cue_number == 4 && i.code == "qc.short_duration"));
    }
}
