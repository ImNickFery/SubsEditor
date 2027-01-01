//! Pure Rust FFmpeg Video Tools engine supporting three seamless workflows in a single pass:
//! 1. **Lossless Container Remux** (`MKV`, `MP4`, `MOV`, `TS`) with `-c copy`, smart stream mapping,
//!    `-movflags +faststart`, and bitmap/text subtitle compatibility handling.
//! 2. **Multi-Track Softsub Muxing** (`MKV` / `MP4` / `MOV`) — attach 1, 2, or many subtitles
//!    simultaneously (disk files and/or live active project subtitle) with automatic Windows-1256 /
//!    UTF-16 -> UTF-8 and `.sbv`/`.sub`/`.ttml` -> `.srt` normalization, smart language detection,
//!    per-track ISO 639-2 language + custom title, and exact default-track disposition control.
//! 3. **Combined Remux + Multi-Softsub** — swap container format AND attach multiple softsub tracks
//!    in ONE single lossless FFmpeg pass (zero re-encoding, zero double-write overhead).

use crate::file_io::fmt_size;
use crate::media_engine::{VideoProbe, find_ffmpeg_path, probe_video};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use subcore::encoding::{Encoding, decode_auto};
use subcore::formats::{FormatRegistry, ParseOptions, SaveOptions};
use subcore::model::Subtitle;

/// Output container format choices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputContainer {
    Mkv,
    Mp4,
    Mov,
    Ts,
}

impl OutputContainer {
    /// Converts a UI pill index (`0..=3`) to an [`OutputContainer`].
    pub fn from_idx(idx: i32) -> Self {
        match idx {
            1 => Self::Mp4,
            2 => Self::Mov,
            3 => Self::Ts,
            _ => Self::Mkv,
        }
    }

    /// Converts back to UI pill index (`0..=3`).
    pub fn to_idx(self) -> i32 {
        match self {
            Self::Mkv => 0,
            Self::Mp4 => 1,
            Self::Mov => 2,
            Self::Ts => 3,
        }
    }

    /// File extension without leading dot.
    pub fn ext(self) -> &'static str {
        match self {
            Self::Mkv => "mkv",
            Self::Mp4 => "mp4",
            Self::Mov => "mov",
            Self::Ts => "ts",
        }
    }

    /// Explicit FFmpeg `-f` muxer name (ensures temp output paths write the exact container format).
    pub fn ffmpeg_format(self) -> &'static str {
        match self {
            Self::Mkv => "matroska",
            Self::Mp4 => "mp4",
            Self::Mov => "mov",
            Self::Ts => "mpegts",
        }
    }

    /// Returns `true` when this container accepts attached softsub tracks (`MKV`, `MP4`, `MOV`).
    pub fn supports_softsub(self) -> bool {
        !matches!(self, Self::Ts)
    }

    /// Detects the closest softsub-capable container from a source video file extension.
    pub fn from_source_ext_for_softsub(path: &Path) -> Self {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        match ext.as_str() {
            "mp4" | "m4v" => Self::Mp4,
            "mov" => Self::Mov,
            _ => Self::Mkv,
        }
    }
}

/// Supported ISO 639-2 language presets for attached softsub tracks.
pub struct SoftsubLangPreset {
    /// ISO 639-2 code written to FFmpeg `-metadata:s:s:<k> language=...`.
    pub code: &'static str,
    /// Default English track title.
    pub default_title_en: &'static str,
    /// Default Persian track title.
    pub default_title_fa: &'static str,
}

/// Ordered language presets matching UI pill indices `0..=4`.
pub const SOFTSUB_LANGS: &[SoftsubLangPreset] = &[
    SoftsubLangPreset {
        code: "fas",
        default_title_en: "Persian",
        default_title_fa: "فارسی",
    },
    SoftsubLangPreset {
        code: "eng",
        default_title_en: "English",
        default_title_fa: "انگلیسی",
    },
    SoftsubLangPreset {
        code: "ara",
        default_title_en: "Arabic",
        default_title_fa: "عربی",
    },
    SoftsubLangPreset {
        code: "tur",
        default_title_en: "Turkish",
        default_title_fa: "ترکی",
    },
    SoftsubLangPreset {
        code: "und",
        default_title_en: "Subtitle",
        default_title_fa: "زیرنویس",
    },
];

/// Returns the [`SoftsubLangPreset`] for UI index `idx`.
pub fn lang_preset(idx: i32) -> &'static SoftsubLangPreset {
    SOFTSUB_LANGS
        .get(idx.max(0) as usize)
        .unwrap_or(&SOFTSUB_LANGS[0])
}

/// Heuristically detects a subtitle track's language index (`0=FA, 1=EN, 2=AR, 3=TR, 4=UND`)
/// from filename tags first, then from file contents (supports UTF-8 & Windows-1256).
pub fn detect_subtitle_lang_idx(path: &Path, fallback_persian: bool) -> i32 {
    let fname = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    for token in fname.split(['.', '_', '-', ' ', '(', ')', '[', ']']) {
        match token {
            "fa" | "fas" | "per" | "persian" | "farsi" | "ir" => return 0,
            "en" | "eng" | "english" => return 1,
            "ar" | "ara" | "arabic" => return 2,
            "tr" | "tur" | "turkish" => return 3,
            _ => {}
        }
    }

    if let Ok(raw) = fs::read(path) {
        let sample = if raw.len() <= 8192 {
            &raw[..]
        } else {
            let mut end = 4096;
            // Backtrack out of any trailing UTF-8 continuation bytes so valid UTF-8 isn't split mid-char
            while end > 0 && end < raw.len() && (raw[end] & 0xC0) == 0x80 {
                end -= 1;
            }
            &raw[..end]
        };
        if let Ok(decoded) = decode_auto(sample) {
            return detect_text_lang_idx(&decoded.text, fallback_persian);
        }
    }

    if fallback_persian { 0 } else { 1 }
}

/// Detects language index from decoded subtitle text content.
pub fn detect_text_lang_idx(text: &str, fallback_persian: bool) -> i32 {
    let mut persian_specific = 0usize;
    let mut arabic_script = 0usize;
    let mut turkish_specific = 0usize;
    let mut latin_letters = 0usize;

    for ch in text.chars().take(2000) {
        match ch {
            'پ' | 'چ' | 'ژ' | 'گ' | 'ک' | 'ی' => {
                persian_specific += 1;
                arabic_script += 1;
            }
            '\u{0600}'..='\u{06FF}' => arabic_script += 1,
            'ğ' | 'Ğ' | 'ş' | 'Ş' | 'ı' | 'İ' => {
                turkish_specific += 1;
                latin_letters += 1;
            }
            'a'..='z' | 'A'..='Z' => latin_letters += 1,
            _ => {}
        }
    }

    if persian_specific >= 2 {
        0
    } else if arabic_script >= 8 {
        if fallback_persian { 0 } else { 2 }
    } else if turkish_specific >= 2 {
        3
    } else if latin_letters >= 12 {
        1
    } else if fallback_persian {
        0
    } else {
        4
    }
}

/// Source of one subtitle track queued for Softsub / Combined Muxing.
#[derive(Debug, Clone)]
pub enum SoftsubSource {
    /// Existing subtitle file on disk (any format/encoding supported by `subcore`).
    File(PathBuf),
    /// Snapshot of the currently active in-memory project subtitle.
    InMemory {
        subtitle: Subtitle,
        prefer_ass: bool,
    },
}

/// Specification of one subtitle track to attach in a Softsub or Combined job.
#[derive(Debug, Clone)]
pub struct SoftsubTrackSpec {
    pub source: SoftsubSource,
    pub lang_code: String,
    pub title: String,
    pub is_default: bool,
}

/// Unified job request for Remux (`tracks.is_empty()`), Multi-Softsub, or Combined Remux + Multi-Softsub.
#[derive(Debug, Clone)]
pub struct VideoMuxRequest {
    pub input_video: PathBuf,
    pub output_dir: PathBuf,
    pub output_filename: String,
    pub container: OutputContainer,
    pub keep_existing_subs: bool,
    pub attach_tracks: Vec<SoftsubTrackSpec>,
    pub probe: Option<VideoProbe>,
}

/// Live progress snapshot emitted while FFmpeg is running.
#[derive(Debug, Clone)]
pub struct VideoJobProgress {
    /// Progress percentage (`0..=100`).
    pub percent: i32,
    /// Processed media position formatted as `HH:MM:SS` or `MM:SS`.
    pub time_label: String,
    /// FFmpeg speed label (e.g. `48.2x`) when available.
    pub speed_label: String,
}

/// Final outcome of a Video Tools job.
#[derive(Debug, Clone)]
pub enum VideoJobOutcome {
    Success {
        output_path: PathBuf,
        bytes: u64,
        elapsed_ms: u64,
        attached_sub_count: usize,
        skipped_bitmap_subs: usize,
    },
    Cancelled,
    Failed(String),
}

/// Handle allowing the UI thread to cancel an in-flight FFmpeg job cleanly.
#[derive(Clone, Default)]
pub struct VideoJobCancelHandle {
    cancelled: Arc<AtomicBool>,
    child: Arc<Mutex<Option<Child>>>,
}

impl VideoJobCancelHandle {
    /// Creates a fresh cancellation handle.
    pub fn new() -> Self {
        Self::default()
    }

    /// Signals cancellation and terminates the active FFmpeg child process immediately.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        if let Ok(mut guard) = self.child.lock()
            && let Some(mut c) = guard.take()
        {
            let _ = c.kill();
            let _ = c.wait();
        }
    }

    /// Returns `true` if cancellation has been requested.
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
}

/// RAII wrapper holding a subtitle path ready for FFmpeg, deleting any temporary normalized file on drop.
pub struct PreparedSubtitle {
    pub path: PathBuf,
    temp_file: Option<PathBuf>,
}

impl Drop for PreparedSubtitle {
    fn drop(&mut self) {
        if let Some(ref tmp) = self.temp_file {
            let _ = fs::remove_file(tmp);
        }
    }
}

/// Suggests a clean, descriptive output filename matching the selected mode, container, and attached tracks.
pub fn suggest_output_filename(
    video_path: &Path,
    mode: i32,
    ext: &str,
    attached_langs: &[&str],
) -> String {
    let stem = video_path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("video");
    match mode {
        0 => format!("{stem}_remux.{ext}"),
        1 => match attached_langs.len() {
            0 => format!("{stem}_subbed.{ext}"),
            1 => {
                let code = attached_langs[0];
                let tag = if code.is_empty() || code == "und" {
                    "subbed"
                } else {
                    code
                };
                format!("{stem}.{tag}.{ext}")
            }
            n => format!("{stem}.{n}subs.{ext}"),
        },
        _ => match attached_langs.len() {
            0 => format!("{stem}_remux.{ext}"),
            1 => {
                let code = attached_langs[0];
                let tag = if code.is_empty() || code == "und" {
                    "sub"
                } else {
                    code
                };
                format!("{stem}_remux.{tag}.{ext}")
            }
            n => format!("{stem}_remux.{n}subs.{ext}"),
        },
    }
}

/// Validates and resolves the destination file path, preventing accidental overwrite of `input_video`.
pub fn resolve_safe_output_path(
    input_video: &Path,
    output_dir: &Path,
    raw_filename: &str,
    ext: &str,
) -> Result<PathBuf, String> {
    let mut name = raw_filename
        .trim()
        .replace(['/', '\\', '\0', ':', '*', '?', '"', '<', '>', '|'], "_");
    if name.is_empty() {
        name = format!("output.{ext}");
    } else {
        let lower = name.to_ascii_lowercase();
        for old_ext in [".mkv", ".mp4", ".mov", ".ts", ".webm", ".avi", ".flv", ".m4v"] {
            if lower.ends_with(old_ext) {
                let keep = name.len().saturating_sub(old_ext.len());
                name.truncate(keep);
                break;
            }
        }
        if name.trim().is_empty() {
            name = "output".to_string();
        }
        name = format!("{name}.{ext}");
    }

    let dest = output_dir.join(&name);

    // Prevent FFmpeg in-place corruption when destination matches source file
    // (including Unix inode aliases and case-insensitive filesystems such as Android /sdcard FUSE & Windows).
    let same_canon = match (fs::canonicalize(input_video), fs::canonicalize(&dest)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    };
    #[cfg(unix)]
    let same_inode = {
        use std::os::unix::fs::MetadataExt;
        match (fs::metadata(input_video), fs::metadata(&dest)) {
            (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
            _ => false,
        }
    };
    #[cfg(not(unix))]
    let same_inode = false;
    let same_ci = dest == input_video
        || dest
            .to_string_lossy()
            .eq_ignore_ascii_case(&input_video.to_string_lossy());
    if same_canon || same_inode || same_ci {
        let stem = Path::new(&name)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("output");
        return Ok(output_dir.join(format!("{stem}_out.{ext}")));
    }

    Ok(dest)
}

/// Normalizes a subtitle file for FFmpeg:
/// - Keeps UTF-8 `.srt`/`.ass`/`.ssa`/`.vtt` files untouched so ASS styles/tags stay byte-for-byte intact.
/// - Converts Windows-1256 / UTF-16 Persian subtitles to clean UTF-8 temp files (preserving extension).
/// - Converts non-FFmpeg formats (`.sbv`, `.sub`, `.ttml`, `.xml`) via `subcore` into a UTF-8 temp `.srt`.
pub fn prepare_subtitle_file_for_mux(
    source: &Path,
    temp_dir: &Path,
    slot_idx: usize,
) -> Result<PreparedSubtitle, String> {
    let raw = fs::read(source)
        .map_err(|e| format!("Cannot read subtitle {}: {e}", source.display()))?;
    if raw.is_empty() {
        return Err(format!(
            "Subtitle file is empty: {}",
            source.file_name().and_then(|n| n.to_str()).unwrap_or("file")
        ));
    }

    let ext = source
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let ffmpeg_native_ext = matches!(ext.as_str(), "srt" | "ass" | "ssa" | "vtt");

    if ffmpeg_native_ext {
        let decoded = decode_auto(&raw)
            .map_err(|e| format!("Subtitle encoding decode failed: {e}"))?;
        if matches!(decoded.encoding, Encoding::Utf8 | Encoding::Utf8Bom) {
            return Ok(PreparedSubtitle {
                path: source.to_path_buf(),
                temp_file: None,
            });
        }

        let _ = fs::create_dir_all(temp_dir);
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let tmp = temp_dir.join(format!("subs_mux_{stamp}_{slot_idx}.{ext}"));
        fs::write(&tmp, decoded.text.as_bytes())
            .map_err(|e| format!("Cannot write normalized UTF-8 subtitle: {e}"))?;
        return Ok(PreparedSubtitle {
            path: tmp.clone(),
            temp_file: Some(tmp),
        });
    }

    // Non-native format (.sbv, .sub, .ttml, etc.): parse with subcore and export clean UTF-8 SRT.
    let reg = FormatRegistry::with_builtins();
    let report = reg
        .parse_bytes(&raw, &ParseOptions::default())
        .map_err(|e| format!("Subtitle parse failed: {e}"))?;
    let _ = fs::create_dir_all(temp_dir);
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = temp_dir.join(format!("subs_mux_{stamp}_{slot_idx}.srt"));
    let opts = SaveOptions {
        encoding: Encoding::Utf8,
        line_ending: "\n",
        frame_rate: None,
    };
    reg.save_file(&report.subtitle, &tmp, Some("srt"), &opts)
        .map_err(|e| format!("Subtitle normalization failed: {e}"))?;
    Ok(PreparedSubtitle {
        path: tmp.clone(),
        temp_file: Some(tmp),
    })
}

/// Serializes an in-memory [`Subtitle`] into a temporary UTF-8 `.srt` or `.ass` file for muxing.
pub fn prepare_in_memory_subtitle_for_mux(
    subtitle: &Subtitle,
    prefer_ass: bool,
    temp_dir: &Path,
    slot_idx: usize,
) -> Result<PreparedSubtitle, String> {
    if subtitle.cues.is_empty() {
        return Err("Active subtitle project has no cues".to_string());
    }
    let _ = fs::create_dir_all(temp_dir);
    let (fmt_id, ext) = if prefer_ass {
        ("ass", "ass")
    } else {
        ("srt", "srt")
    };
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = temp_dir.join(format!("subs_project_mux_{stamp}_{slot_idx}.{ext}"));
    let reg = FormatRegistry::with_builtins();
    let opts = SaveOptions {
        encoding: Encoding::Utf8,
        line_ending: "\n",
        frame_rate: None,
    };
    reg.save_file(subtitle, &tmp, Some(fmt_id), &opts)
        .map_err(|e| format!("Could not prepare project subtitle: {e}"))?;
    Ok(PreparedSubtitle {
        path: tmp.clone(),
        temp_file: Some(tmp),
    })
}

/// Metadata for a prepared subtitle track passed into [`build_mux_args`].
#[derive(Debug, Clone)]
pub struct PreparedTrackMeta<'a> {
    pub path: &'a Path,
    pub lang_code: &'a str,
    pub title: &'a str,
    pub is_default: bool,
}

/// Builds the exact single-pass FFmpeg argument list for:
/// - Pure lossless Remux (`attached.is_empty()`)
/// - Multi-track Softsub Mux (`!attached.is_empty()`)
/// - Combined Remux + Multi-track Softsub (container swap + multiple subtitles in one pass!)
///
/// Returns `(args, skipped_bitmap_sub_count)`.
pub fn build_mux_args(
    video: &Path,
    attached: &[PreparedTrackMeta<'_>],
    output: &Path,
    container: OutputContainer,
    keep_existing_subs: bool,
    probe: Option<&VideoProbe>,
) -> (Vec<String>, usize) {
    let mut args = vec![
        "-hide_banner".to_string(),
        "-loglevel".to_string(),
        "error".to_string(),
        "-nostats".to_string(),
        "-progress".to_string(),
        "pipe:1".to_string(),
        "-y".to_string(),
        "-i".to_string(),
        video.to_string_lossy().to_string(),
    ];

    let effective_attached: &[PreparedTrackMeta<'_>] = if container.supports_softsub() {
        attached
    } else {
        &[]
    };

    for t in effective_attached {
        args.push("-i".to_string());
        args.push(t.path.to_string_lossy().to_string());
    }

    // Map primary video streams (skipping attached cover-art thumbnails) and all audio streams.
    args.push("-map".to_string());
    args.push("0:V".to_string());
    args.push("-map".to_string());
    args.push("0:a?".to_string());

    let mut skipped_bitmap_subs = 0usize;
    let mut existing_kept_subs = 0usize;
    let mut mapped_any_existing_sub = false;

    match container {
        OutputContainer::Mkv => {
            let mut mov_text_indices: Vec<usize> = Vec::new();
            if keep_existing_subs {
                if let Some(p) = probe {
                    args.push("-map".to_string());
                    args.push("0:s?".to_string());
                    for (i, track) in p.sub_tracks.iter().enumerate() {
                        if track.codec.eq_ignore_ascii_case("mov_text") {
                            mov_text_indices.push(i);
                        }
                    }
                    existing_kept_subs = p.sub_tracks.len();
                    mapped_any_existing_sub = existing_kept_subs > 0;
                } else if effective_attached.is_empty() {
                    args.push("-map".to_string());
                    args.push("0:s?".to_string());
                    mapped_any_existing_sub = true;
                }
            }
            args.push("-map".to_string());
            args.push("0:t?".to_string());
            for j in 0..effective_attached.len() {
                args.push("-map".to_string());
                args.push(format!("{}:0", j + 1));
            }
            args.push("-map_chapters".to_string());
            args.push("0".to_string());
            args.push("-c".to_string());
            args.push("copy".to_string());
            // Matroska does not accept MP4 `mov_text` (tx3g) streams raw; transcode those tracks to SRT.
            for idx in mov_text_indices {
                args.push(format!("-c:s:{idx}"));
                args.push("srt".to_string());
            }
            let _ = mapped_any_existing_sub;
        }
        OutputContainer::Mp4 | OutputContainer::Mov => {
            if keep_existing_subs {
                if let Some(p) = probe {
                    for track in &p.sub_tracks {
                        if track.is_text_codec() {
                            args.push("-map".to_string());
                            args.push(format!("0:s:{}", track.sub_index));
                            existing_kept_subs += 1;
                            mapped_any_existing_sub = true;
                        } else {
                            skipped_bitmap_subs += 1;
                        }
                    }
                } else if effective_attached.is_empty() {
                    args.push("-map".to_string());
                    args.push("0:s?".to_string());
                    mapped_any_existing_sub = true;
                }
            }
            for j in 0..effective_attached.len() {
                args.push("-map".to_string());
                args.push(format!("{}:0", j + 1));
            }
            args.push("-map_chapters".to_string());
            args.push("0".to_string());
            args.push("-c:v".to_string());
            args.push("copy".to_string());
            args.push("-c:a".to_string());
            args.push("copy".to_string());
            if mapped_any_existing_sub || !effective_attached.is_empty() {
                args.push("-c:s".to_string());
                args.push("mov_text".to_string());
            }
            args.push("-movflags".to_string());
            args.push("+faststart".to_string());
        }
        OutputContainer::Ts => {
            args.push("-c:v".to_string());
            args.push("copy".to_string());
            args.push("-c:a".to_string());
            args.push("copy".to_string());
        }
    }

    // Write exact per-track language, title, and default disposition for all attached subtitles.
    if !effective_attached.is_empty() {
        let any_attached_default = effective_attached.iter().any(|t| t.is_default);
        if any_attached_default {
            for i in 0..existing_kept_subs {
                args.push(format!("-disposition:s:{i}"));
                args.push("0".to_string());
            }
        }
        for (j, track) in effective_attached.iter().enumerate() {
            let out_idx = existing_kept_subs + j;
            let clean_lang = track.lang_code.trim();
            if !clean_lang.is_empty() {
                args.push(format!("-metadata:s:s:{out_idx}"));
                args.push(format!("language={clean_lang}"));
            }
            let clean_title = track.title.trim();
            if !clean_title.is_empty() {
                args.push(format!("-metadata:s:s:{out_idx}"));
                args.push(format!("title={clean_title}"));
            }
            args.push(format!("-disposition:s:{out_idx}"));
            args.push(if track.is_default {
                "default".to_string()
            } else {
                "0".to_string()
            });
        }
    }

    args.push("-max_muxing_queue_size".to_string());
    args.push("1024".to_string());
    args.push("-f".to_string());
    args.push(container.ffmpeg_format().to_string());
    args.push(output.to_string_lossy().to_string());

    (args, skipped_bitmap_subs)
}

#[derive(Default)]
struct ProgressAccum {
    out_time_us: i64,
    speed: String,
}

fn fmt_hms_from_ms(ms: i64) -> String {
    let secs = (ms.max(0) / 1000) as u64;
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if h > 0 {
        format!("{h:02}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

fn parse_progress_line(
    line: &str,
    duration_ms: i64,
    acc: &mut ProgressAccum,
) -> Option<VideoJobProgress> {
    let (key, val) = line.trim().split_once('=')?;
    match key {
        "out_time_us" | "out_time_ms" => {
            if let Ok(us) = val.trim().parse::<i64>()
                && us >= 0
            {
                acc.out_time_us = us;
            }
            None
        }
        "speed" => {
            let v = val.trim();
            if !v.is_empty() && v != "N/A" {
                acc.speed = v.to_string();
            }
            None
        }
        "progress" => {
            let done = val.trim() == "end";
            let pos_ms = acc.out_time_us / 1000;
            let pct = if done {
                100
            } else {
                pos_ms
                    .max(0)
                    .saturating_mul(100)
                    .checked_div(duration_ms.max(0))
                    .unwrap_or(0)
                    .clamp(0, 99) as i32
            };
            Some(VideoJobProgress {
                percent: pct,
                time_label: fmt_hms_from_ms(pos_ms),
                speed_label: acc.speed.clone(),
            })
        }
        _ => None,
    }
}

static MUX_TMP_SEQ: AtomicU64 = AtomicU64::new(1);

fn execute_ffmpeg_job(
    args: &[String],
    (temp_output_path, final_output_path): (&Path, &Path),
    duration_ms: i64,
    attached_sub_count: usize,
    skipped_bitmap_subs: usize,
    cancel: &VideoJobCancelHandle,
    mut on_progress: impl FnMut(VideoJobProgress),
) -> VideoJobOutcome {
    if cancel.is_cancelled() {
        return VideoJobOutcome::Cancelled;
    }
    let Some(ff) = find_ffmpeg_path() else {
        return VideoJobOutcome::Failed("FFmpeg binary is not available on this device".to_string());
    };

    if let Some(parent) = final_output_path.parent()
        && let Err(e) = fs::create_dir_all(parent)
    {
        return VideoJobOutcome::Failed(format!("Cannot create output folder: {e}"));
    }

    let started = Instant::now();
    let mut child = match crate::media_engine::ffmpeg_command(&ff)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => return VideoJobOutcome::Failed(format!("Failed to launch FFmpeg: {e}")),
    };

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    if let Ok(mut slot) = cancel.child.lock() {
        *slot = Some(child);
    }
    if cancel.is_cancelled() {
        cancel.cancel();
        let _ = fs::remove_file(temp_output_path);
        return VideoJobOutcome::Cancelled;
    }

    // Drain stderr concurrently to avoid pipe deadlocks and capture the last diagnostics.
    let stderr_thread = std::thread::spawn(move || {
        let mut tail = Vec::new();
        if let Some(err_stream) = stderr {
            let reader = BufReader::new(err_stream);
            for line in reader.lines().map_while(Result::ok) {
                let t = line.trim().to_string();
                if !t.is_empty() {
                    if tail.len() >= 16 {
                        tail.remove(0);
                    }
                    tail.push(t);
                }
            }
        }
        tail
    });

    if let Some(out_stream) = stdout {
        let reader = BufReader::new(out_stream);
        let mut acc = ProgressAccum::default();
        let mut last_emit = Instant::now();
        let mut last_pct = -1i32;

        for line in reader.lines().map_while(Result::ok) {
            if cancel.is_cancelled() {
                break;
            }
            if let Some(prog) = parse_progress_line(&line, duration_ms, &mut acc)
                && (prog.percent != last_pct
                    || last_emit.elapsed().as_millis() >= 180
                    || prog.percent == 100)
            {
                last_pct = prog.percent;
                last_emit = Instant::now();
                on_progress(prog);
            }
        }
    }

    let status = cancel
        .child
        .lock()
        .ok()
        .and_then(|mut g| g.take())
        .and_then(|mut c| c.wait().ok());
    let stderr_lines = stderr_thread.join().unwrap_or_default();

    if cancel.is_cancelled() {
        let _ = fs::remove_file(temp_output_path);
        return VideoJobOutcome::Cancelled;
    }

    let ok = status.is_some_and(|s| s.success());
    if ok && temp_output_path.exists() {
        let bytes = fs::metadata(temp_output_path).map(|m| m.len()).unwrap_or(0);
        if bytes > 0 {
            if fs::rename(temp_output_path, final_output_path).is_err() {
                if let Err(e) = fs::copy(temp_output_path, final_output_path) {
                    let _ = fs::remove_file(temp_output_path);
                    return VideoJobOutcome::Failed(format!("Cannot finalize output file: {e}"));
                }
                let _ = fs::remove_file(temp_output_path);
            }
            return VideoJobOutcome::Success {
                output_path: final_output_path.to_path_buf(),
                bytes,
                elapsed_ms: started.elapsed().as_millis() as u64,
                attached_sub_count,
                skipped_bitmap_subs,
            };
        }
    }

    let _ = fs::remove_file(temp_output_path);
    let diag = stderr_lines
        .last()
        .cloned()
        .unwrap_or_else(|| "FFmpeg exited with an unknown error".to_string());
    let friendly = if diag.to_ascii_lowercase().contains("could not find tag for codec")
        || diag.to_ascii_lowercase().contains("codec not currently supported in container")
    {
        format!("{diag} — Tip: try MKV container for universal codec support.")
    } else {
        diag
    };
    VideoJobOutcome::Failed(friendly)
}

/// Runs a blocking single-pass Video Tools job (Remux, Multi-Softsub, or Combined).
pub fn run_video_mux_blocking(
    req: &VideoMuxRequest,
    temp_dir: &Path,
    cancel: &VideoJobCancelHandle,
    on_progress: impl FnMut(VideoJobProgress),
) -> VideoJobOutcome {
    if cancel.is_cancelled() {
        return VideoJobOutcome::Cancelled;
    }
    if !req.input_video.exists() {
        return VideoJobOutcome::Failed("Input video file does not exist".to_string());
    }
    if !req.attach_tracks.is_empty() && !req.container.supports_softsub() {
        return VideoJobOutcome::Failed(
            "MPEG-TS does not support softsub tracks; choose MKV, MP4, or MOV".to_string(),
        );
    }

    let output_path = match resolve_safe_output_path(
        &req.input_video,
        &req.output_dir,
        &req.output_filename,
        req.container.ext(),
    ) {
        Ok(p) => p,
        Err(e) => return VideoJobOutcome::Failed(e),
    };

    // Prepare every queued subtitle track (UTF-8 normalization / format conversion) before launching FFmpeg.
    let mut prepared_guards = Vec::with_capacity(req.attach_tracks.len());
    for (idx, track) in req.attach_tracks.iter().enumerate() {
        if cancel.is_cancelled() {
            return VideoJobOutcome::Cancelled;
        }
        let prep = match &track.source {
            SoftsubSource::File(p) => prepare_subtitle_file_for_mux(p, temp_dir, idx),
            SoftsubSource::InMemory {
                subtitle,
                prefer_ass,
            } => prepare_in_memory_subtitle_for_mux(subtitle, *prefer_ass, temp_dir, idx),
        };
        match prep {
            Ok(p) => prepared_guards.push(p),
            Err(e) => return VideoJobOutcome::Failed(e),
        }
    }

    if cancel.is_cancelled() {
        return VideoJobOutcome::Cancelled;
    }

    let probe = req
        .probe
        .clone()
        .or_else(|| probe_video(&req.input_video).ok());
    let duration_ms = probe.as_ref().map(|p| p.duration_ms).unwrap_or(0);

    let meta_refs: Vec<PreparedTrackMeta<'_>> = prepared_guards
        .iter()
        .zip(req.attach_tracks.iter())
        .map(|(guard, spec)| PreparedTrackMeta {
            path: &guard.path,
            lang_code: spec.lang_code.as_str(),
            title: spec.title.as_str(),
            is_default: spec.is_default,
        })
        .collect();

    // Write into a unique sibling temp file and only swap over `output_path` after verified success,
    // so cancelling or failing NEVER destroys an existing destination file.
    let seq = MUX_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let fname = output_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("output");
    let temp_output_path =
        output_path.with_file_name(format!(".{fname}.subs_mux_tmp.{}.{seq}", std::process::id()));

    let (args, skipped) = build_mux_args(
        &req.input_video,
        &meta_refs,
        &temp_output_path,
        req.container,
        req.keep_existing_subs,
        probe.as_ref(),
    );

    let outcome = execute_ffmpeg_job(
        &args,
        (&temp_output_path, &output_path),
        duration_ms,
        meta_refs.len(),
        skipped,
        cancel,
        on_progress,
    );
    drop(prepared_guards);
    outcome
}

/// Formats a user-facing completion summary in Persian or English.
pub fn format_success_summary(
    output_path: &Path,
    bytes: u64,
    elapsed_ms: u64,
    attached_sub_count: usize,
    skipped_bitmap_subs: usize,
    is_persian: bool,
) -> String {
    let fname = output_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("output");
    let size = fmt_size(bytes);
    let secs = (elapsed_ms as f64) / 1000.0;
    if is_persian {
        let mut msg = format!("با موفقیت ذخیره شد: {fname} ({size} در {secs:.1} ثانیه)");
        if attached_sub_count > 0 {
            msg.push_str(&format!(" · +{attached_sub_count} زیرنویس"));
        }
        if skipped_bitmap_subs > 0 {
            msg.push_str(&format!(" · {skipped_bitmap_subs} ترک تصویری در MP4/MOV حذف شد"));
        }
        msg
    } else {
        let mut msg = format!("Saved {fname} ({size} in {secs:.1}s)");
        if attached_sub_count > 0 {
            msg.push_str(&format!(" · +{attached_sub_count} sub(s)"));
        }
        if skipped_bitmap_subs > 0 {
            msg.push_str(&format!(" · skipped {skipped_bitmap_subs} bitmap sub(s)"));
        }
        msg
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media_engine::SubtitleTrackInfo;
    use subcore::time::Timestamp;

    fn sample_probe() -> VideoProbe {
        VideoProbe {
            container: "matroska,webm".to_string(),
            duration_ms: 3_600_000,
            width: 1920,
            height: 1080,
            video_codec: "h264".to_string(),
            audio_codecs: vec!["eac3".to_string(), "aac".to_string()],
            file_size_bytes: 2_147_483_648,
            sub_tracks: vec![
                SubtitleTrackInfo {
                    sub_index: 0,
                    language: "kor".to_string(),
                    codec: "subrip".to_string(),
                },
                SubtitleTrackInfo {
                    sub_index: 1,
                    language: "jpn".to_string(),
                    codec: "hdmv_pgs_subtitle".to_string(),
                },
                SubtitleTrackInfo {
                    sub_index: 2,
                    language: "eng".to_string(),
                    codec: "ass".to_string(),
                },
            ],
        }
    }

    #[test]
    fn remux_mkv_keeps_or_strips_subs_cleanly() {
        let p = sample_probe();
        let (keep_args, skipped) = build_mux_args(
            Path::new("/movies/ep1.mp4"),
            &[],
            Path::new("/movies/ep1_remux.mkv"),
            OutputContainer::Mkv,
            true,
            Some(&p),
        );
        assert_eq!(skipped, 0);
        assert!(keep_args.contains(&"0:V".to_string()));
        assert!(keep_args.contains(&"0:a?".to_string()));
        assert!(keep_args.contains(&"0:s?".to_string()));
        assert!(keep_args.contains(&"copy".to_string()));

        let (strip_args, _) = build_mux_args(
            Path::new("/movies/ep1.mp4"),
            &[],
            Path::new("/movies/ep1_remux.mkv"),
            OutputContainer::Mkv,
            false,
            Some(&p),
        );
        assert!(!strip_args.contains(&"0:s?".to_string()));
    }

    #[test]
    fn combined_remux_mp4_with_multiple_subtitles_single_pass() {
        let p = sample_probe();
        let tracks = vec![
            PreparedTrackMeta {
                path: Path::new("/subs/ep1.fa.srt"),
                lang_code: "fas",
                title: "فارسی",
                is_default: true,
            },
            PreparedTrackMeta {
                path: Path::new("/subs/ep1.en.srt"),
                lang_code: "eng",
                title: "English",
                is_default: false,
            },
            PreparedTrackMeta {
                path: Path::new("/subs/ep1.ar.srt"),
                lang_code: "ara",
                title: "عربی",
                is_default: false,
            },
        ];

        // Source has 2 text subs (0, 2) + 1 bitmap sub (1 skipped) -> new tracks occupy indices 2, 3, 4
        let (args, skipped) = build_mux_args(
            Path::new("/movies/ep1.mkv"),
            &tracks,
            Path::new("/movies/ep1_remux.3subs.mp4"),
            OutputContainer::Mp4,
            true,
            Some(&p),
        );
        assert_eq!(skipped, 1);
        assert!(args.contains(&"0:s:0".to_string()));
        assert!(!args.contains(&"0:s:1".to_string()));
        assert!(args.contains(&"0:s:2".to_string()));
        assert!(args.contains(&"1:0".to_string()));
        assert!(args.contains(&"2:0".to_string()));
        assert!(args.contains(&"3:0".to_string()));
        assert!(args.contains(&"mov_text".to_string()));
        assert!(args.contains(&"+faststart".to_string()));
        // Existing subs 0..2 cleared from default
        assert!(args.contains(&"-disposition:s:0".to_string()));
        assert!(args.contains(&"-disposition:s:1".to_string()));
        // Track 0 (Persian) -> index 2 = default
        assert!(args.contains(&"-metadata:s:s:2".to_string()));
        assert!(args.contains(&"language=fas".to_string()));
        assert!(args.contains(&"title=فارسی".to_string()));
        assert!(args.contains(&"-disposition:s:2".to_string()));
        // Track 1 (English) -> index 3
        assert!(args.contains(&"-metadata:s:s:3".to_string()));
        assert!(args.contains(&"language=eng".to_string()));
        // Track 2 (Arabic) -> index 4
        assert!(args.contains(&"-metadata:s:s:4".to_string()));
        assert!(args.contains(&"language=ara".to_string()));
    }

    #[test]
    fn multi_softsub_mkv_replace_existing_maps_indices_0_and_1() {
        let p = sample_probe();
        let tracks = vec![
            PreparedTrackMeta {
                path: Path::new("/subs/ep1.fa.ass"),
                lang_code: "fas",
                title: "Persian ASS",
                is_default: true,
            },
            PreparedTrackMeta {
                path: Path::new("/subs/ep1.en.srt"),
                lang_code: "eng",
                title: "English",
                is_default: false,
            },
        ];
        let (args, skipped) = build_mux_args(
            Path::new("/movies/ep1.mkv"),
            &tracks,
            Path::new("/movies/ep1.2subs.mkv"),
            OutputContainer::Mkv,
            false,
            Some(&p),
        );
        assert_eq!(skipped, 0);
        assert!(!args.contains(&"0:s?".to_string()));
        assert!(args.contains(&"1:0".to_string()));
        assert!(args.contains(&"2:0".to_string()));
        assert!(args.contains(&"-metadata:s:s:0".to_string()));
        assert!(args.contains(&"-metadata:s:s:1".to_string()));
        assert!(args.contains(&"-disposition:s:0".to_string()));
        assert!(args.contains(&"default".to_string()));
    }

    #[test]
    fn detect_lang_recognizes_filename_and_script() {
        assert_eq!(detect_subtitle_lang_idx(Path::new("/tmp/ep01.fa.srt"), false), 0);
        assert_eq!(detect_subtitle_lang_idx(Path::new("/tmp/ep01_english.srt"), true), 1);
        assert_eq!(detect_subtitle_lang_idx(Path::new("/tmp/ep01.ara.ass"), true), 2);
        assert_eq!(detect_subtitle_lang_idx(Path::new("/tmp/ep01.tr.srt"), true), 3);
        assert_eq!(detect_text_lang_idx("سلام، چطوری؟ گنجشک پرید", false), 0);
        assert_eq!(detect_text_lang_idx("Hello world, this is English.", true), 1);
    }

    #[test]
    fn output_path_prevents_in_place_overwrite() {
        let input = Path::new("/sdcard/Movies/ep1.mkv");
        let resolved = resolve_safe_output_path(input, Path::new("/sdcard/Movies"), "ep1.mkv", "mkv")
            .expect("safe path");
        assert_ne!(resolved, input);
        assert_eq!(
            resolved.file_name().and_then(|n| n.to_str()),
            Some("ep1_out.mkv")
        );
    }

    #[test]
    fn progress_parser_tracks_microseconds_and_speed() {
        let mut acc = ProgressAccum::default();
        assert!(parse_progress_line("out_time_us=1800000000", 3_600_000, &mut acc).is_none());
        assert!(parse_progress_line("speed=52.4x", 3_600_000, &mut acc).is_none());
        let p = parse_progress_line("progress=continue", 3_600_000, &mut acc).expect("update");
        assert_eq!(p.percent, 50);
        assert_eq!(p.time_label, "30:00");
        assert_eq!(p.speed_label, "52.4x");

        let done = parse_progress_line("progress=end", 3_600_000, &mut acc).expect("end");
        assert_eq!(done.percent, 100);
    }

    #[test]
    fn prepare_in_memory_subtitle_writes_valid_utf8_and_cleans_up() {
        let mut sub = Subtitle::new();
        sub.push_cue(
            Timestamp::from_millis(1000),
            Timestamp::from_millis(4000),
            "سلام دنیا",
        );
        let tmp_dir = std::env::temp_dir().join("subs_editor_vt_test");
        let path_copy = {
            let prep = prepare_in_memory_subtitle_for_mux(&sub, false, &tmp_dir, 0).expect("prep");
            assert!(prep.path.exists());
            let txt = fs::read_to_string(&prep.path).expect("utf8");
            assert!(txt.contains("سلام دنیا"));
            prep.path.clone()
        };
        assert!(!path_copy.exists(), "temp file must be deleted on Drop");
    }

    #[test]
    fn prepare_windows_1256_subtitle_converts_to_utf8() {
        let persian_srt = "1\n00:00:01,000 --> 00:00:03,000\nسلام دنیا، حال شما چطور است؟\n";
        let raw = subcore::encoding::encode_with(persian_srt, Encoding::Windows1256)
            .expect("encode win1256");
        let tmp_dir = std::env::temp_dir().join("subs_editor_vt_w1256");
        let _ = fs::create_dir_all(&tmp_dir);
        let src = tmp_dir.join("legacy_fa.srt");
        fs::write(&src, &raw).expect("write win1256");

        let normalized_path = {
            let prep = prepare_subtitle_file_for_mux(&src, &tmp_dir, 1).expect("normalize");
            assert_ne!(prep.path, src);
            let txt = fs::read_to_string(&prep.path).expect("utf8 output");
            assert!(txt.contains("سلام") && txt.contains("چطور است"));
            prep.path.clone()
        };
        assert!(!normalized_path.exists());
        let _ = fs::remove_file(&src);
    }
}
