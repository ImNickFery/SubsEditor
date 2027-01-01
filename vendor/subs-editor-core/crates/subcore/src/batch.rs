//! Multi-file **Batch Convert** pipeline (`#![forbid(unsafe_code)]`, zero external dependencies).
//!
//! Inspired by Subtitle Edit's flagship *Batch Convert* dialog:
//! - Recursive or flat directory/file discovery with deterministic sorted order and format filtering.
//! - Configurable multi-stage processing pipeline per file:
//!   `remove_hi` → `remove_formatting` → `FixCommonErrors` → `MultipleReplace` →
//!   `PersianOrthography` → `OcrFixEngine` → `change_casing` → `apply_dialogue_style` →
//!   `merge_rollup` → `merge_short_lines` → `unbreak_lines` → `shift_ms` → `change_fps` →
//!   `fix_duration_limits` → `resample_ass_full` → `strip_comments` → `remove_comment_blocks` →
//!   `sort_cues` → optional `QcProfile` audit!
//! - Output directory mirroring (`preserve_tree`), filename suffixing, `overwrite` guard,
//!   non-mutating `dry_run`, and per-file error resilience (a single corrupt file never aborts
//!   the rest of the batch).

use crate::assa::{remove_comment_blocks_subtitle, resample_ass_full};
use crate::dictionaries::{
    AbbreviationList, CasingMode, DialogueStyle, NameList, apply_dialogue_style, change_casing,
};
use crate::error::{Result, SubError};
use crate::fix::{FixOptions, apply_fixes};
use crate::formats::{FormatRegistry, ParseOptions, SaveOptions};
use crate::formatting::{RemoveFormattingFlags, remove_formatting_subtitle};
use crate::merge::{merge_lines_same_text, merge_short_lines};
use crate::multiple_replace::MultipleReplaceSet;
use crate::ocr_fix::{OcrFixEngine, OcrFixReplaceList};
use crate::persian::{PersianOrthographyOptions, normalize_persian_subtitle};
use crate::qc::{QcProfile, check_qc};
use crate::selection::{CueSelection, strip_comments};
use crate::sync::{change_frame_rate, shift_all};
use crate::time::{FrameRate, Timestamp};
use crate::tools::{RemoveHiOptions, SortBy, fix_duration_limits, remove_text_for_hi, sort_cues, unbreak_lines};
use std::path::{Path, PathBuf};

/// Ordered per-file transformations executed during a batch conversion run.
#[derive(Debug, Clone, Default)]
pub struct BatchPipeline {
    /// Remove Hearing-Impaired / SDH annotations if set.
    pub remove_hi: Option<RemoveHiOptions>,
    /// Strip formatting rules (`"all"`, `"italic,color"`, etc.) if set.
    pub remove_formatting: Option<String>,
    /// Run `FixCommonErrors` with these options if set.
    pub fix_options: Option<FixOptions>,
    /// Apply a `MultipleReplaceSet` if set.
    pub multiple_replace: Option<MultipleReplaceSet>,
    /// Apply Persian ZWNJ & orthography engine if set.
    pub persian: Option<PersianOrthographyOptions>,
    /// Run `OcrFixEngine` (`"auto"`, `"en"`, `"fa"`) if set.
    pub ocr_fix_language: Option<String>,
    /// Optional custom Subtitle Edit `<OCRFixReplaceList>` XML merged into `OcrFixEngine`.
    pub ocr_xml: Option<String>,
    /// Apply tag-safe smart casing if set.
    pub casing: Option<CasingMode>,
    /// Normalize dialogue dashes/spaces if set.
    pub dialog_style: Option<DialogueStyle>,
    /// Merge roll-up / duplicate consecutive cues (`max_gap_ms = 250`).
    pub merge_rollup: bool,
    /// Merge short continuation lines `(max_gap_ms, max_cpl, only_continuation)`.
    pub merge_short_lines: Option<(i64, usize, bool)>,
    /// Unbreak 2-line cues shorter than `max_len` chars.
    pub unbreak_max_len: Option<usize>,
    /// Shift all timestamps by `shift_ms`.
    pub shift_ms: Option<i64>,
    /// Convert frame rate `(from, to)`.
    pub change_fps: Option<(FrameRate, FrameRate)>,
    /// Clamp min/max cue durations `(min_ms, max_ms, min_gap_ms)`.
    pub fix_duration_limits: Option<(i64, i64, i64)>,
    /// Resample ASS resolution `(width, height)`.
    pub ass_resample: Option<(u32, u32)>,
    /// Strip ASS `Comment:` event cues.
    pub strip_comments: bool,
    /// Strip inline `{comment}` blocks from ASS text (dropping comment-only cues).
    pub strip_ass_comment_blocks: bool,
    /// Sort cues `(sort_by, descending)`.
    pub sort_by: Option<(SortBy, bool)>,
    /// Optional QC profile name (`"netflix-en"`, `"netflix-fa"`, `"bbc"`, `"ebu"`, `"netflix-cjk"`).
    pub qc_profile: Option<String>,
}

/// Top-level options for [`batch_convert`].
#[derive(Debug, Clone)]
pub struct BatchOptions {
    /// Target format ID (e.g. `"srt"`, `"vtt"`, `"ass"`, `"ebu-stl"`, `"itt"`, `"json"`).
    pub target_format: String,
    /// Optional output directory (`None` writes alongside each source file).
    pub output_dir: Option<PathBuf>,
    /// Recurse into subdirectories when an input path is a directory.
    pub recursive: bool,
    /// Mirror relative directory structure under `output_dir` when recursing.
    pub preserve_tree: bool,
    /// Optional lowercase extension allowlist (without leading dot); empty = all known subtitle extensions.
    pub extensions: Vec<String>,
    /// Optional filename stem suffix (e.g. `".fixed"`).
    pub suffix: String,
    /// Allow overwriting existing output files (when `false`, existing targets are skipped).
    pub overwrite: bool,
    /// Run full parse + pipeline + QC without writing any files to disk.
    pub dry_run: bool,
    /// Parse options (override input encoding/format/FPS if needed).
    pub parse_options: ParseOptions,
    /// Save options (output encoding, CRLF, output FPS).
    pub save_options: SaveOptions,
    /// Per-file processing pipeline.
    pub pipeline: BatchPipeline,
}

impl Default for BatchOptions {
    fn default() -> Self {
        Self {
            target_format: "srt".into(),
            output_dir: None,
            recursive: false,
            preserve_tree: true,
            extensions: Vec::new(),
            suffix: String::new(),
            overwrite: false,
            dry_run: false,
            parse_options: ParseOptions::default(),
            save_options: SaveOptions::default(),
            pipeline: BatchPipeline::default(),
        }
    }
}

/// Per-file outcome status in a [`BatchReport`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BatchFileStatus {
    /// Converted (or simulated in `dry_run`) successfully.
    Succeeded,
    /// Skipped (e.g. destination exists and `overwrite == false`).
    Skipped(String),
    /// Failed with diagnostic message (remaining files still processed).
    Failed(String),
}

/// Result record for one input file processed by [`batch_convert`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchFileResult {
    /// Input file path.
    pub input_path: PathBuf,
    /// Resolved output file path.
    pub output_path: PathBuf,
    /// Detected input format ID (if parsing succeeded).
    pub source_format: Option<String>,
    /// Detected input encoding name (if parsing succeeded).
    pub source_encoding: Option<String>,
    /// Cue count before pipeline transforms.
    pub cue_count_before: usize,
    /// Cue count after pipeline transforms.
    pub cue_count_after: usize,
    /// QC error count (when `pipeline.qc_profile` is set).
    pub qc_errors: usize,
    /// QC warning count (when `pipeline.qc_profile` is set).
    pub qc_warnings: usize,
    /// File conversion outcome.
    pub status: BatchFileStatus,
}

/// Aggregate report returned by [`batch_convert`].
#[derive(Debug, Clone, Default)]
pub struct BatchReport {
    /// Whether this batch ran in dry-run mode.
    pub dry_run: bool,
    /// Total discovered input files.
    pub total: usize,
    /// Count of files with [`BatchFileStatus::Succeeded`].
    pub succeeded: usize,
    /// Count of files with [`BatchFileStatus::Skipped`].
    pub skipped: usize,
    /// Count of files with [`BatchFileStatus::Failed`].
    pub failed: usize,
    /// Per-file detailed results in deterministic order.
    pub files: Vec<BatchFileResult>,
}

/// Collects input subtitle files from a slice of file and/or directory paths.
/// Returns `(file_path, optional_root_dir)` pairs in deterministic sorted order.
pub fn collect_batch_inputs(
    inputs: &[PathBuf],
    recursive: bool,
    extensions: &[String],
    reg: &FormatRegistry,
) -> Vec<(PathBuf, Option<PathBuf>)> {
    let allowed: Vec<String> = if extensions.is_empty() {
        let mut exts: Vec<String> = reg
            .all()
            .iter()
            .flat_map(|f| f.extensions().iter().map(|e| e.to_ascii_lowercase()))
            .collect();
        exts.sort();
        exts.dedup();
        exts
    } else {
        extensions
            .iter()
            .map(|e| e.trim().trim_start_matches('.').to_ascii_lowercase())
            .collect()
    };

    let mut found: Vec<(PathBuf, Option<PathBuf>)> = Vec::new();
    for inp in inputs {
        if inp.is_file() {
            found.push((inp.clone(), inp.parent().map(Path::to_path_buf)));
        } else if inp.is_dir() {
            walk_dir(inp, inp, recursive, &allowed, &mut found);
        }
    }
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found.dedup_by(|a, b| a.0 == b.0);
    found
}

fn walk_dir(
    root: &Path,
    dir: &Path,
    recursive: bool,
    allowed_exts: &[String],
    out: &mut Vec<(PathBuf, Option<PathBuf>)>,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|de| de.path()))
        .collect();
    paths.sort();

    for p in paths {
        if p.is_dir() {
            if recursive {
                walk_dir(root, &p, true, allowed_exts, out);
            }
        } else if p.is_file()
            && let Some(ext) = p.extension().and_then(|s| s.to_str())
            && allowed_exts.iter().any(|a| a.eq_ignore_ascii_case(ext))
        {
            out.push((p, Some(root.to_path_buf())));
        }
    }
}

/// Runs the multi-file **Batch Convert** pipeline over all files/directories in `inputs`.
pub fn batch_convert(inputs: &[PathBuf], opts: &BatchOptions) -> Result<BatchReport> {
    let reg = FormatRegistry::with_builtins();
    let target_fmt = reg
        .all()
        .iter()
        .find(|f| f.id().eq_ignore_ascii_case(&opts.target_format))
        .ok_or_else(|| {
            SubError::UnsupportedFormat(format!("unknown target format: {}", opts.target_format))
        })?;
    let target_ext = target_fmt.extensions().first().copied().unwrap_or("srt");
    let qc_profile = match &opts.pipeline.qc_profile {
        Some(name) => Some(QcProfile::by_name(name).ok_or_else(|| {
            SubError::InvalidArgument(format!("unknown QC profile: {name}"))
        })?),
        None => None,
    };

    let discovered = collect_batch_inputs(inputs, opts.recursive, &opts.extensions, &reg);
    let mut report = BatchReport {
        dry_run: opts.dry_run,
        total: discovered.len(),
        ..BatchReport::default()
    };

    let default_names = NameList::builtin_default();
    let default_abbrevs = AbbreviationList::builtin_default();

    for (in_path, root_dir) in discovered {
        let out_path = compute_output_path(&in_path, root_dir.as_deref(), opts, target_ext);

        if !opts.overwrite && !opts.dry_run && out_path.exists() {
            report.skipped += 1;
            report.files.push(BatchFileResult {
                input_path: in_path,
                output_path: out_path,
                source_format: None,
                source_encoding: None,
                cue_count_before: 0,
                cue_count_after: 0,
                qc_errors: 0,
                qc_warnings: 0,
                status: BatchFileStatus::Skipped("output file already exists".into()),
            });
            continue;
        }

        let parsed = match reg.parse_file(&in_path, &opts.parse_options) {
            Ok(p) => p,
            Err(e) => {
                report.failed += 1;
                report.files.push(BatchFileResult {
                    input_path: in_path,
                    output_path: out_path,
                    source_format: None,
                    source_encoding: None,
                    cue_count_before: 0,
                    cue_count_after: 0,
                    qc_errors: 0,
                    qc_warnings: 0,
                    status: BatchFileStatus::Failed(e.to_string()),
                });
                continue;
            }
        };

        let source_format = Some(parsed.format_id.to_string());
        let source_encoding = Some(parsed.encoding.name().to_string());
        let mut sub = parsed.subtitle;
        let before_count = sub.cues.len();

        // Execute configured pipeline stages
        let pipe = &opts.pipeline;
        if let Some(ref hi_opts) = pipe.remove_hi {
            remove_text_for_hi(&mut sub, hi_opts);
        }
        if let Some(ref fmt_rules) = pipe.remove_formatting {
            let flags = RemoveFormattingFlags::parse_list(fmt_rules);
            remove_formatting_subtitle(&mut sub, flags);
        }
        if let Some(ref fix_opts) = pipe.fix_options {
            let mut fopts = fix_opts.clone();
            fopts.dry_run = false;
            let _ = apply_fixes(&mut sub, &fopts);
        }
        if let Some(ref mr_set) = pipe.multiple_replace
            && let Err(e) = mr_set.apply(&mut sub, false)
        {
            report.failed += 1;
            report.files.push(BatchFileResult {
                input_path: in_path,
                output_path: out_path,
                source_format,
                source_encoding,
                cue_count_before: before_count,
                cue_count_after: sub.cues.len(),
                qc_errors: 0,
                qc_warnings: 0,
                status: BatchFileStatus::Failed(e.to_string()),
            });
            continue;
        }
        if let Some(ref fa_opts) = pipe.persian {
            let _ = normalize_persian_subtitle(&mut sub, &CueSelection::All, fa_opts, false);
        }
        if let Some(ref ocr_lang) = pipe.ocr_fix_language {
            let sample: String = sub
                .cues
                .iter()
                .take(40)
                .map(|c| c.text.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            let mut eng = OcrFixEngine::for_language(ocr_lang, &sample);
            if let Some(ref xml) = pipe.ocr_xml {
                eng.replace_list
                    .merge(OcrFixReplaceList::from_subtitle_edit_xml(xml));
            }
            let _ = eng.fix_subtitle(&mut sub, &CueSelection::All, false);
        }
        if let Some(cm) = pipe.casing {
            change_casing(&mut sub, cm, &default_names, &default_abbrevs);
        }
        if let Some(ds) = pipe.dialog_style {
            apply_dialogue_style(&mut sub, ds);
        }
        if pipe.merge_rollup {
            sub = merge_lines_same_text(&sub, 250, true);
        }
        if let Some((gap, cpl, cont)) = pipe.merge_short_lines {
            sub = merge_short_lines(&sub, gap, cpl, cont);
        }
        if let Some(max_len) = pipe.unbreak_max_len {
            unbreak_lines(&mut sub, max_len);
        }
        if let Some(ms) = pipe.shift_ms {
            shift_all(&mut sub, Timestamp::from_millis(ms));
        }
        if let Some((from_fps, to_fps)) = pipe.change_fps
            && let Err(e) = change_frame_rate(&mut sub, from_fps, to_fps)
        {
            report.failed += 1;
            report.files.push(BatchFileResult {
                input_path: in_path,
                output_path: out_path,
                source_format,
                source_encoding,
                cue_count_before: before_count,
                cue_count_after: sub.cues.len(),
                qc_errors: 0,
                qc_warnings: 0,
                status: BatchFileStatus::Failed(e.to_string()),
            });
            continue;
        }
        if let Some((min_ms, max_ms, gap_ms)) = pipe.fix_duration_limits {
            fix_duration_limits(&mut sub, min_ms, max_ms, gap_ms);
        }
        if let Some((w, h)) = pipe.ass_resample
            && let Err(e) = resample_ass_full(&mut sub, w, h)
        {
            report.failed += 1;
            report.files.push(BatchFileResult {
                input_path: in_path,
                output_path: out_path,
                source_format,
                source_encoding,
                cue_count_before: before_count,
                cue_count_after: sub.cues.len(),
                qc_errors: 0,
                qc_warnings: 0,
                status: BatchFileStatus::Failed(e.to_string()),
            });
            continue;
        }
        if pipe.strip_comments {
            strip_comments(&mut sub);
        }
        if pipe.strip_ass_comment_blocks {
            sub = remove_comment_blocks_subtitle(&sub);
        }
        if let Some((by, desc)) = pipe.sort_by {
            sort_cues(&mut sub, by, desc);
        }

        let (qc_errors, qc_warnings) = match qc_profile {
            Some(ref prof) => {
                let qr = check_qc(&sub, prof);
                (qr.error_count, qr.warning_count)
            }
            None => (0, 0),
        };

        let after_count = sub.cues.len();
        let save_res = if opts.dry_run {
            reg.save_bytes(&sub, &opts.target_format, &opts.save_options)
                .map(|_| ())
        } else {
            if let Some(parent) = out_path.parent()
                && !parent.as_os_str().is_empty()
                && let Err(e) = std::fs::create_dir_all(parent)
            {
                report.failed += 1;
                report.files.push(BatchFileResult {
                    input_path: in_path,
                    output_path: out_path,
                    source_format,
                    source_encoding,
                    cue_count_before: before_count,
                    cue_count_after: after_count,
                    qc_errors,
                    qc_warnings,
                    status: BatchFileStatus::Failed(e.to_string()),
                });
                continue;
            }
            reg.save_file(&sub, &out_path, Some(&opts.target_format), &opts.save_options)
        };

        match save_res {
            Ok(()) => {
                report.succeeded += 1;
                report.files.push(BatchFileResult {
                    input_path: in_path,
                    output_path: out_path,
                    source_format,
                    source_encoding,
                    cue_count_before: before_count,
                    cue_count_after: after_count,
                    qc_errors,
                    qc_warnings,
                    status: BatchFileStatus::Succeeded,
                });
            }
            Err(e) => {
                report.failed += 1;
                report.files.push(BatchFileResult {
                    input_path: in_path,
                    output_path: out_path,
                    source_format,
                    source_encoding,
                    cue_count_before: before_count,
                    cue_count_after: after_count,
                    qc_errors,
                    qc_warnings,
                    status: BatchFileStatus::Failed(e.to_string()),
                });
            }
        }
    }

    Ok(report)
}

fn compute_output_path(
    in_path: &Path,
    root_dir: Option<&Path>,
    opts: &BatchOptions,
    target_ext: &str,
) -> PathBuf {
    let stem = in_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("subtitle");
    let file_name = format!("{stem}{}.{target_ext}", opts.suffix);

    match &opts.output_dir {
        Some(out_dir) => {
            if opts.preserve_tree
                && let Some(root) = root_dir
                && let Ok(rel) = in_path.strip_prefix(root)
                && let Some(rel_parent) = rel.parent()
                && !rel_parent.as_os_str().is_empty()
            {
                return out_dir.join(rel_parent).join(file_name);
            }
            out_dir.join(file_name)
        }
        None => in_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join(file_name),
    }
}
