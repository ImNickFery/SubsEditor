//! Pure Rust cross-platform file browser, quick folder shortcuts, subtitle import
//! (auto-detecting format + encoding via `subcore`), and flexible export-anywhere writer.

use std::fs;
use std::path::{Path, PathBuf};
use subcore::encoding::Encoding;
use subcore::formats::{FormatRegistry, ParseOptions, ParseReport, SaveOptions};
use subcore::model::Subtitle;
use subcore::rtl::{BidiMode, apply_bidi_mode};

/// Filter mode for the built-in file browser.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrowsePurpose {
    /// Pick a video file (`.mp4`, `.mkv`, `.avi`, `.mov`, `.webm`, `.ts`).
    Video,
    /// Pick an original / reference subtitle file.
    ReferenceSub,
    /// Pick a translated / primary subtitle file.
    TranslatedSub,
    /// Pick any destination directory for exporting.
    ExportFolder,
    /// Pick an input video file for Video Tools (Remux / Softsub).
    VideoToolInputVideo,
    /// Pick an input subtitle file for Video Tools Softsub Mux.
    VideoToolInputSub,
    /// Pick a destination folder for Video Tools output.
    VideoToolOutputFolder,
}

impl BrowsePurpose {
    /// Returns `true` when the browser is selecting a directory rather than a file.
    pub fn is_folder_mode(self) -> bool {
        matches!(self, Self::ExportFolder | Self::VideoToolOutputFolder)
    }
}

/// One row shown inside the built-in directory browser.
#[derive(Debug, Clone)]
pub struct DirEntryItem {
    /// Display name (filename or folder name).
    pub name: String,
    /// Absolute path on disk.
    pub full_path: String,
    /// `true` for folders, `false` for files.
    pub is_dir: bool,
    /// Compact size label (e.g. `142 MB` or `48 KB`).
    pub size_label: String,
}

/// Quick folder shortcuts suitable for translators on Android and Desktop.
pub fn quick_folders() -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    #[cfg(target_os = "android")]
    {
        for (label, path) in [
            ("Download", "/sdcard/Download"),
            ("Movies", "/sdcard/Movies"),
            ("Documents", "/sdcard/Documents"),
            ("DCIM", "/sdcard/DCIM"),
            ("Storage", "/sdcard"),
        ] {
            let p = PathBuf::from(path);
            if p.exists() {
                out.push((label.to_string(), p));
            }
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        let home = std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from);
        if let Some(h) = home {
            for (label, sub) in [
                ("Downloads", "Downloads"),
                ("Videos", "Videos"),
                ("Documents", "Documents"),
                ("Desktop", "Desktop"),
            ] {
                let p = h.join(sub);
                if p.exists() {
                    out.push((label.to_string(), p));
                }
            }
            out.push(("Home".to_string(), h));
        }
    }
    if out.is_empty() {
        out.push(("Root".to_string(), PathBuf::from("/")));
    }
    out
}

/// Default initial folder when opening the file browser.
pub fn default_start_dir() -> PathBuf {
    quick_folders()
        .into_iter()
        .next()
        .map(|(_, p)| p)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn is_video_ext(ext: &str) -> bool {
    matches!(ext, "mp4" | "mkv" | "avi" | "mov" | "webm" | "ts" | "m4v" | "flv")
}

fn is_sub_ext(ext: &str) -> bool {
    matches!(ext, "srt" | "ass" | "ssa" | "vtt" | "sbv" | "sub" | "ttml" | "xml")
}

/// Formats a byte count into a compact human-readable string (`B` / `KB` / `MB` / `GB`).
pub fn fmt_size(bytes: u64) -> String {
    if bytes >= 1_073_741_824 {
        format!("{:.1} GB", bytes as f64 / 1_073_741_824.0)
    } else if bytes >= 1_048_576 {
        format!("{:.1} MB", bytes as f64 / 1_048_576.0)
    } else if bytes >= 1024 {
        format!("{} KB", bytes / 1024)
    } else {
        format!("{bytes} B")
    }
}

/// Lists directories and matching files inside `dir`, sorted folders-first.
pub fn list_directory(dir: &Path, purpose: BrowsePurpose) -> Result<Vec<DirEntryItem>, String> {
    let rd = fs::read_dir(dir).map_err(|e| format!("Cannot read {}: {e}", dir.display()))?;
    let mut dirs = Vec::new();
    let mut files = Vec::new();

    for entry in rd.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_dir() {
            dirs.push(DirEntryItem {
                name,
                full_path: path.to_string_lossy().to_string(),
                is_dir: true,
                size_label: "Folder".to_string(),
            });
        } else if !purpose.is_folder_mode() {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let keep = match purpose {
                BrowsePurpose::Video | BrowsePurpose::VideoToolInputVideo => is_video_ext(&ext),
                BrowsePurpose::ReferenceSub
                | BrowsePurpose::TranslatedSub
                | BrowsePurpose::VideoToolInputSub => is_sub_ext(&ext),
                BrowsePurpose::ExportFolder | BrowsePurpose::VideoToolOutputFolder => false,
            };
            if keep {
                files.push(DirEntryItem {
                    name,
                    full_path: path.to_string_lossy().to_string(),
                    is_dir: false,
                    size_label: fmt_size(meta.len()),
                });
            }
        }
    }

    dirs.sort_by_key(|a| a.name.to_lowercase());
    files.sort_by_key(|a| a.name.to_lowercase());
    dirs.extend(files);
    Ok(dirs)
}

/// Imports any subtitle file with automatic format + encoding detection via `subcore`.
pub fn import_subtitle_file(path: &Path) -> Result<ParseReport, String> {
    let reg = FormatRegistry::with_builtins();
    reg.parse_file(path, &ParseOptions::default())
        .map_err(|e| format!("Subtitle import failed: {e}"))
}

/// Imports embedded SRT bytes extracted by FFmpeg.
pub fn import_subtitle_bytes(bytes: &[u8]) -> Result<ParseReport, String> {
    let reg = FormatRegistry::with_builtins();
    reg.parse_bytes(
        bytes,
        &ParseOptions {
            format: Some("srt".to_string()),
            ..ParseOptions::default()
        },
    )
    .map_err(|e| format!("Subtitle parse failed: {e}"))
}

/// Matches each cue in `target` with the best time-overlapping cue text in `reference`.
pub fn align_reference_texts(target: &Subtitle, reference: &Subtitle) -> Vec<String> {
    target
        .cues
        .iter()
        .map(|tc| {
            let ts = tc.start.as_millis_rounded();
            let te = tc.end.as_millis_rounded();
            reference
                .cues
                .iter()
                .filter_map(|rc| {
                    let rs = rc.start.as_millis_rounded();
                    let re = rc.end.as_millis_rounded();
                    let ov = (te.min(re) - ts.max(rs)).max(0);
                    (ov > 0).then_some((ov, rc.text.as_str()))
                })
                .max_by_key(|(ov, _)| *ov)
                .map(|(_, t)| t.replace('\n', " "))
                .unwrap_or_default()
        })
        .collect()
}

/// Exports `subtitle` to `folder / file_name` with the chosen format, encoding, BiDi mode,
/// cross-format style conversion (`SRT ↔ ASS ↔ VTT`), and optional `strip_styles` plain TV-safe mode.
#[allow(clippy::too_many_arguments)]
pub fn export_subtitle_file(
    subtitle: &Subtitle,
    folder: &Path,
    file_name: &str,
    format_idx: i32,
    encoding_idx: i32,
    rtl_mode_idx: i32,
    strip_styles: bool,
    default_font: &str,
) -> Result<(PathBuf, u64), String> {
    let (fmt_id, ext) = match format_idx {
        1 => ("ass", "ass"),
        2 => ("vtt", "vtt"),
        _ => ("srt", "srt"),
    };
    let encoding = match encoding_idx {
        1 => Encoding::Utf8Bom,
        2 => Encoding::Windows1256,
        _ => Encoding::Utf8,
    };
    let bidi = match rtl_mode_idx {
        1 => BidiMode::PrefixRlm,
        2 => BidiMode::RlePdf,
        _ => BidiMode::Strip,
    };

    let mut clean_name = file_name.trim().to_string();
    if clean_name.is_empty() {
        clean_name = format!("translated.{ext}");
    } else {
        let lower = clean_name.to_ascii_lowercase();
        for old_ext in [".srt", ".ass", ".ssa", ".vtt", ".sbv", ".sub"] {
            if lower.ends_with(old_ext) {
                let keep = clean_name.len().saturating_sub(old_ext.len());
                clean_name.truncate(keep);
                break;
            }
        }
        clean_name = format!("{clean_name}.{ext}");
    }

    let mut out_doc =
        sub_app_core::prepare_subtitle_for_export(subtitle, fmt_id, strip_styles, default_font);
    for cue in &mut out_doc.cues {
        cue.text = apply_bidi_mode(&cue.text, bidi);
    }

    fs::create_dir_all(folder).map_err(|e| format!("Cannot create folder: {e}"))?;
    let dest = folder.join(clean_name);
    let reg = FormatRegistry::with_builtins();
    let opts = SaveOptions {
        encoding,
        line_ending: "\n",
        frame_rate: None,
    };
    reg.save_file(&out_doc, &dest, Some(fmt_id), &opts)
        .map_err(|e| format!("Export failed: {e}"))?;
    let bytes = fs::metadata(&dest).map(|m| m.len()).unwrap_or(0);
    Ok((dest, bytes))
}
