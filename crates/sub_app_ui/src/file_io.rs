//! Pure Rust cross-platform file browser, quick folder shortcuts, subtitle import
//! (auto-detecting format + encoding via `subcore`), and flexible export-anywhere writer.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use subcore::encoding::Encoding;
use subcore::formats::{FormatRegistry, ParseOptions, ParseReport, SaveOptions};
use subcore::model::Subtitle;
use subcore::richtext::strip_tags;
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
    /// Pick a subtitle file for the Home Subtitle-to-TXT quick converter.
    TxtToolInputSub,
    /// Pick a destination folder for the Home Subtitle-to-TXT output file.
    TxtToolOutputFolder,
    /// Pick subtitle file(s) for Batch Convert.
    BatchInputSub,
    /// Pick an input folder for Batch Convert.
    BatchInputFolder,
    /// Pick an output folder for Batch Convert.
    BatchOutputFolder,
}

impl BrowsePurpose {
    /// Returns `true` when the browser is selecting a directory rather than a file.
    pub fn is_folder_mode(self) -> bool {
        matches!(
            self,
            Self::ExportFolder
                | Self::VideoToolOutputFolder
                | Self::TxtToolOutputFolder
                | Self::BatchInputFolder
                | Self::BatchOutputFolder
        )
    }
}

/// One row shown inside the built-in directory browser or smart file search.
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
    /// Optional compact parent folder path shown during recursive device search.
    pub parent_label: String,
    /// Optional similarity label (`"Similar"` / `"مشابه"`) for fuzzy matches.
    pub match_badge: String,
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
        #[cfg(target_os = "windows")]
        {
            for letter in b'C'..=b'Z' {
                let drv = format!("{}:\\", letter as char);
                let p = PathBuf::from(&drv);
                if p.exists() {
                    out.push((format!("{}:", letter as char), p));
                }
            }
        }
    }
    if out.is_empty() {
        out.push(("Root".to_string(), PathBuf::from("/")));
    }
    out
}

/// Opens a native OS file-open dialog on Windows/macOS (`rfd`).
/// Returns `Some(Some(path))` if picked, `Some(None)` if user canceled, or `None` when native dialogs are unavailable.
pub fn pick_native_file(title: &str, purpose: BrowsePurpose, start_dir: &Path) -> Option<Option<PathBuf>> {
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    {
        let mut dlg = rfd::FileDialog::new().set_title(title);
        if start_dir.is_dir() {
            dlg = dlg.set_directory(start_dir);
        }
        dlg = match purpose {
            BrowsePurpose::Video | BrowsePurpose::VideoToolInputVideo => dlg.add_filter(
                "Video Files",
                &["mp4", "mkv", "avi", "mov", "webm", "ts", "m4v", "flv"],
            ),
            BrowsePurpose::ReferenceSub
            | BrowsePurpose::TranslatedSub
            | BrowsePurpose::VideoToolInputSub
            | BrowsePurpose::TxtToolInputSub
            | BrowsePurpose::BatchInputSub => dlg.add_filter(
                "Subtitle Files",
                &[
                    "srt", "ass", "ssa", "vtt", "sbv", "sub", "ttml", "dfxp", "xml", "smi",
                    "sami", "lrc", "scc", "stl", "pac", "890", "srv3", "itt", "edl", "json",
                ],
            ),
            _ => dlg,
        };
        Some(dlg.pick_file())
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = (title, purpose, start_dir);
        None
    }
}

/// Opens a native OS multi-file picker on Windows/macOS (ideal for Batch Convert).
pub fn pick_native_subtitle_files(title: &str, start_dir: &Path) -> Option<Option<Vec<PathBuf>>> {
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    {
        let mut dlg = rfd::FileDialog::new().set_title(title).add_filter(
            "Subtitle Files",
            &[
                "srt", "ass", "ssa", "vtt", "sbv", "sub", "ttml", "dfxp", "xml", "smi", "sami",
                "lrc", "scc", "stl", "pac", "890", "srv3", "itt", "edl", "json",
            ],
        );
        if start_dir.is_dir() {
            dlg = dlg.set_directory(start_dir);
        }
        Some(dlg.pick_files())
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = (title, start_dir);
        None
    }
}

/// Opens a native OS folder picker on Windows/macOS (`rfd`).
pub fn pick_native_folder(title: &str, start_dir: &Path) -> Option<Option<PathBuf>> {
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    {
        let mut dlg = rfd::FileDialog::new().set_title(title);
        if start_dir.is_dir() {
            dlg = dlg.set_directory(start_dir);
        }
        Some(dlg.pick_folder())
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = (title, start_dir);
        None
    }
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
    matches!(
        ext,
        "srt"
            | "ass"
            | "ssa"
            | "vtt"
            | "sbv"
            | "sub"
            | "ttml"
            | "dfxp"
            | "xml"
            | "smi"
            | "sami"
            | "lrc"
            | "scc"
            | "stl"
            | "pac"
            | "890"
            | "srv3"
            | "itt"
            | "edl"
            | "json"
    )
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
                parent_label: String::new(),
                match_badge: String::new(),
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
                | BrowsePurpose::VideoToolInputSub
                | BrowsePurpose::TxtToolInputSub
                | BrowsePurpose::BatchInputSub => is_sub_ext(&ext),
                BrowsePurpose::ExportFolder
                | BrowsePurpose::VideoToolOutputFolder
                | BrowsePurpose::TxtToolOutputFolder
                | BrowsePurpose::BatchInputFolder
                | BrowsePurpose::BatchOutputFolder => false,
            };
            if keep {
                files.push(DirEntryItem {
                    name,
                    full_path: path.to_string_lossy().to_string(),
                    is_dir: false,
                    size_label: fmt_size(meta.len()),
                    parent_label: String::new(),
                    match_badge: String::new(),
                });
            }
        }
    }

    dirs.sort_by_key(|a| a.name.to_lowercase());
    files.sort_by_key(|a| a.name.to_lowercase());
    dirs.extend(files);
    Ok(dirs)
}

/// Normalizes a filename or search query for separator-insensitive & Persian/Arabic matching.
fn normalize_search_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut prev_space = true;
    for raw in input.chars() {
        let ch = match raw {
            'ي' | 'ى' | 'ئ' => 'ی',
            'ك' => 'ک',
            'أ' | 'إ' | 'آ' => 'ا',
            'ة' => 'ه',
            '\u{200c}' | '.' | '_' | '-' | '/' | '\\' | '[' | ']' | '(' | ')' | '+' | ':' | ',' => ' ',
            c => c,
        };
        if ch.is_whitespace() {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
            prev_space = false;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

/// Bounded Levenshtein edit distance between two lowercase character slices.
fn edit_distance(a: &[char], b: &[char]) -> usize {
    if a.is_empty() {
        return b.len();
    }
    if b.is_empty() {
        return a.len();
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut curr = vec![0usize; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        curr[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            curr[j + 1] = (prev[j + 1] + 1).min(curr[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[b.len()]
}

/// Checks if `needle` appears in `hay` as an ordered subsequence (e.g. `"nttt"` in `"notailtotell"`).
fn is_subsequence(needle: &str, hay: &str) -> bool {
    if needle.chars().count() < 2 {
        return false;
    }
    let mut it = hay.chars();
    for nc in needle.chars() {
        if !it.any(|hc| hc == nc) {
            return false;
        }
    }
    true
}

/// Scores how well `file_name` matches `query`. Returns `(score, is_similar_fuzzy)`.
pub fn score_file_match(file_name: &str, query: &str) -> Option<(u32, bool)> {
    let q_norm = normalize_search_text(query);
    if q_norm.is_empty() {
        return Some((1000, false));
    }
    let stem = Path::new(file_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(file_name);
    let stem_norm = normalize_search_text(stem);
    let full_norm = normalize_search_text(file_name);

    // Tier 1: Exact, prefix, or contiguous substring match
    if stem_norm == q_norm || full_norm == q_norm {
        return Some((1000, false));
    }
    if stem_norm.starts_with(&q_norm) {
        let len_pen = stem_norm.len().saturating_sub(q_norm.len()).min(80) as u32;
        return Some((940 - len_pen, false));
    }
    if let Some(pos) = full_norm.find(&q_norm) {
        let pos_pen = (pos.min(60) as u32) * 2;
        let len_pen = full_norm.len().saturating_sub(q_norm.len()).min(60) as u32;
        return Some((860u32.saturating_sub(pos_pen + len_pen), false));
    }

    // Tier 2: Multi-token AND match (any word order, e.g. "e03 boss")
    let q_tokens: Vec<&str> = q_norm.split(' ').filter(|t| !t.is_empty()).collect();
    if !q_tokens.is_empty() && q_tokens.iter().all(|tok| full_norm.contains(tok)) {
        let len_pen = full_norm.len().saturating_sub(q_norm.len()).min(60) as u32;
        return Some((740u32.saturating_sub(len_pen), false));
    }

    // Tier 3: Compact subsequence match (ignores separators/spaces, e.g. "mydmn" -> "My.Demon")
    let q_compact: String = q_norm.chars().filter(|c| !c.is_whitespace()).collect();
    let f_compact: String = full_norm.chars().filter(|c| !c.is_whitespace()).collect();
    if q_compact.chars().count() >= 3 && f_compact.contains(&q_compact) {
        return Some((640, true));
    }
    if q_compact.chars().count() >= 3 && is_subsequence(&q_compact, &f_compact) {
        return Some((510, true));
    }

    // Tier 4: Typo-tolerant fuzzy similarity against filename word tokens
    let f_tokens: Vec<Vec<char>> = full_norm
        .split(' ')
        .filter(|t| !t.is_empty())
        .map(|t| t.chars().collect())
        .collect();
    if f_tokens.is_empty() || q_tokens.is_empty() {
        return None;
    }
    let mut matched = 0usize;
    let mut score_acc = 0.0f32;
    for qt in &q_tokens {
        let qc: Vec<char> = qt.chars().collect();
        if qc.len() < 2 {
            continue;
        }
        let max_dist = match qc.len() {
            0..=2 => 0,
            3..=5 => 1,
            6..=9 => 2,
            _ => 3,
        };
        let mut best_sim = 0.0f32;
        if full_norm.contains(qt) {
            best_sim = 1.0;
        } else {
            for ft in &f_tokens {
                if ft.len() + max_dist < qc.len() || qc.len() + max_dist < ft.len() {
                    continue;
                }
                let dist = edit_distance(&qc, ft);
                if dist <= max_dist {
                    let denom = qc.len().max(ft.len()).max(1) as f32;
                    let sim = (1.0 - dist as f32 / denom).max(0.0);
                    if sim > best_sim {
                        best_sim = sim;
                    }
                }
            }
        }
        if best_sim >= 0.55 {
            matched += 1;
            score_acc += best_sim;
        }
    }
    let sig_tokens = q_tokens.iter().filter(|t| t.chars().count() >= 2).count().max(1);
    if matched == 0 {
        return None;
    }
    let ratio = matched as f32 / sig_tokens as f32;
    if matched == sig_tokens {
        let avg = score_acc / matched as f32;
        Some((320 + (avg * 170.0) as u32, true))
    } else if sig_tokens >= 2 && score_acc >= 0.72 {
        Some((150 + (ratio * 140.0) as u32, true))
    } else {
        None
    }
}

fn matches_purpose(path: &Path, is_dir: bool, purpose: BrowsePurpose) -> bool {
    if is_dir {
        return purpose.is_folder_mode();
    }
    if purpose.is_folder_mode() {
        return false;
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match purpose {
        BrowsePurpose::Video | BrowsePurpose::VideoToolInputVideo => is_video_ext(&ext),
        BrowsePurpose::ReferenceSub
        | BrowsePurpose::TranslatedSub
        | BrowsePurpose::VideoToolInputSub
        | BrowsePurpose::TxtToolInputSub
        | BrowsePurpose::BatchInputSub => is_sub_ext(&ext),
        BrowsePurpose::ExportFolder
        | BrowsePurpose::VideoToolOutputFolder
        | BrowsePurpose::TxtToolOutputFolder
        | BrowsePurpose::BatchInputFolder
        | BrowsePurpose::BatchOutputFolder => false,
    }
}

fn should_skip_search_dir(path: &Path, name: &str) -> bool {
    if name.starts_with('.') {
        return true;
    }
    let low = name.to_ascii_lowercase();
    if matches!(
        low.as_str(),
        "node_modules" | "target" | "cache" | "code cache" | "temp" | "tmp" | "appdata" | "$recycle.bin"
    ) {
        return true;
    }
    let full = path.to_string_lossy();
    let full_low = full.to_ascii_lowercase();
    full_low.contains("/android/data")
        || full_low.contains("/android/obb")
        || full_low.contains("\\android\\data")
        || full_low.contains("\\android\\obb")
}

fn compact_parent_label(path: &Path) -> String {
    let Some(parent) = path.parent() else {
        return String::new();
    };
    let s = parent.to_string_lossy().to_string();
    for prefix in ["/storage/emulated/0/", "/sdcard/"] {
        if let Some(rest) = s.strip_prefix(prefix) {
            return rest.to_string();
        }
    }
    if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        let hs = home.to_string_lossy();
        if let Some(rest) = s.strip_prefix(hs.as_ref()) {
            return rest.trim_start_matches(['/', '\\']).to_string();
        }
    }
    s
}

/// Summary of a completed local file search.
#[derive(Debug, Clone)]
pub struct FileSearchResult {
    /// Ranked matching rows (exact matches first, then similar/fuzzy matches).
    pub entries: Vec<DirEntryItem>,
    /// Number of exact / token-complete matches.
    pub exact_count: usize,
    /// Number of fuzzy / similar matches.
    pub similar_count: usize,
    /// `true` when capped early for responsiveness on very large storage trees.
    pub truncated: bool,
}

/// Instant fuzzy/similar search inside a single directory (keeps matching folders & files).
pub fn search_files_in_dir(
    dir: &Path,
    purpose: BrowsePurpose,
    query: &str,
    is_persian: bool,
) -> Result<FileSearchResult, String> {
    let items = list_directory(dir, purpose)?;
    let sim_lbl = if is_persian { "مشابه" } else { "Similar" };
    let mut scored: Vec<(u32, bool, DirEntryItem)> = Vec::new();
    for mut item in items {
        if let Some((score, is_sim)) = score_file_match(&item.name, query) {
            if is_sim {
                item.match_badge = sim_lbl.to_string();
            }
            scored.push((score, is_sim, item));
        }
    }
    scored.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.2.is_dir.cmp(&a.2.is_dir))
            .then_with(|| a.2.name.to_lowercase().cmp(&b.2.name.to_lowercase()))
    });
    let exact_count = scored.iter().filter(|(_, sim, _)| !*sim).count();
    let similar_count = scored.len().saturating_sub(exact_count);
    let entries = scored.into_iter().take(120).map(|(_, _, item)| item).collect();
    Ok(FileSearchResult {
        entries,
        exact_count,
        similar_count,
        truncated: false,
    })
}

/// Recursive smart search across device storage roots (cancellable via `cancel_gen`).
pub fn search_files_on_device(
    priority_dir: &Path,
    purpose: BrowsePurpose,
    query: &str,
    is_persian: bool,
    gen_id: u64,
    cancel_gen: &AtomicU64,
) -> FileSearchResult {
    const MAX_RESULTS: usize = 100;
    const MAX_VISITED: usize = 28_000;
    const MAX_DEPTH: usize = 8;

    let mut roots: Vec<PathBuf> = Vec::new();
    if priority_dir.exists() {
        roots.push(priority_dir.to_path_buf());
    }
    for (_, p) in quick_folders() {
        if p.exists() && !roots.contains(&p) {
            roots.push(p);
        }
    }
    #[cfg(target_os = "android")]
    {
        for extra in ["/sdcard/Telegram", "/sdcard/Android/media"] {
            let p = PathBuf::from(extra);
            if p.exists() && !roots.contains(&p) {
                roots.push(p);
            }
        }
    }

    let sim_lbl = if is_persian { "مشابه" } else { "Similar" };
    let mut seen_paths: HashSet<PathBuf> = HashSet::new();
    let mut scored: Vec<(u32, bool, DirEntryItem)> = Vec::new();
    let mut stack: Vec<(PathBuf, usize)> = Vec::new();
    let mut visited = 0usize;
    let mut truncated = false;

    for root in roots {
        if cancel_gen.load(Ordering::SeqCst) != gen_id {
            return FileSearchResult {
                entries: Vec::new(),
                exact_count: 0,
                similar_count: 0,
                truncated: false,
            };
        }
        stack.push((root, 0));
        while let Some((dir, depth)) = stack.pop() {
            if cancel_gen.load(Ordering::SeqCst) != gen_id {
                return FileSearchResult {
                    entries: Vec::new(),
                    exact_count: 0,
                    similar_count: 0,
                    truncated: false,
                };
            }
            if visited >= MAX_VISITED {
                truncated = true;
                break;
            }
            let Ok(rd) = fs::read_dir(&dir) else {
                continue;
            };
            for entry in rd.flatten() {
                visited += 1;
                if visited >= MAX_VISITED {
                    truncated = true;
                    break;
                }
                let path = entry.path();
                if !seen_paths.insert(path.clone()) {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().to_string();
                let Ok(meta) = entry.metadata() else {
                    continue;
                };
                if meta.is_dir() {
                    if should_skip_search_dir(&path, &name) {
                        continue;
                    }
                    if matches_purpose(&path, true, purpose)
                        && let Some((score, is_sim)) = score_file_match(&name, query)
                    {
                        scored.push((
                            score,
                            is_sim,
                            DirEntryItem {
                                name: name.clone(),
                                full_path: path.to_string_lossy().to_string(),
                                is_dir: true,
                                size_label: "Folder".to_string(),
                                parent_label: compact_parent_label(&path),
                                match_badge: if is_sim { sim_lbl.to_string() } else { String::new() },
                            },
                        ));
                    }
                    if depth < MAX_DEPTH {
                        stack.push((path, depth + 1));
                    }
                } else if matches_purpose(&path, false, purpose)
                    && let Some((score, is_sim)) = score_file_match(&name, query)
                {
                    scored.push((
                        score,
                        is_sim,
                        DirEntryItem {
                            name,
                            full_path: path.to_string_lossy().to_string(),
                            is_dir: false,
                            size_label: fmt_size(meta.len()),
                            parent_label: compact_parent_label(&path),
                            match_badge: if is_sim { sim_lbl.to_string() } else { String::new() },
                        },
                    ));
                }
            }
            if truncated {
                break;
            }
        }
        if truncated {
            break;
        }
    }

    scored.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.2.is_dir.cmp(&a.2.is_dir))
            .then_with(|| a.2.name.to_lowercase().cmp(&b.2.name.to_lowercase()))
    });
    let total_exact = scored.iter().filter(|(_, sim, _)| !*sim).count();
    let total_sim = scored.len().saturating_sub(total_exact);
    let capped = scored.into_iter().take(MAX_RESULTS).collect::<Vec<_>>();
    let exact_count = capped.iter().filter(|(_, sim, _)| !*sim).count().min(total_exact);
    let similar_count = capped.len().saturating_sub(exact_count).min(total_sim);
    let entries = capped.into_iter().map(|(_, _, item)| item).collect();
    FileSearchResult {
        entries,
        exact_count,
        similar_count,
        truncated,
    }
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

/// Imports arbitrary subtitle bytes (e.g. from an Android `content://` URI) with automatic
/// binary/content detection and filename-extension fallback across all `subcore` formats.
pub fn import_subtitle_bytes_with_hint(
    bytes: &[u8],
    file_name: &str,
) -> Result<ParseReport, String> {
    let reg = FormatRegistry::with_builtins();
    let ext = Path::new(file_name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase());

    // 1. Prefer binary auto-detection (e.g. EBU STL, PAC, Cavena 890)
    if reg
        .all()
        .iter()
        .any(|f| f.is_binary() && f.detect_bytes(bytes) >= 70)
    {
        return reg
            .parse_bytes(bytes, &ParseOptions::default())
            .map_err(|e| format!("Subtitle parse failed: {e}"));
    }

    // 2. Try content confidence auto-detection first; fall back to extension hint when weak
    let mut opts = ParseOptions::default();
    if let Ok(decoded) = subcore::encoding::decode_auto(bytes)
        && reg.detect(&decoded.text).is_none_or(|(_, score)| score < 40)
        && let Some(ref ext_str) = ext
        && let Some(fmt) = reg.find(ext_str)
    {
        opts.format = Some(fmt.id().to_string());
    }

    match reg.parse_bytes(bytes, &opts) {
        Ok(rep) => Ok(rep),
        Err(first_err) => {
            if let Some(ref ext_str) = ext
                && let Some(fmt) = reg.find(ext_str)
            {
                let fallback = ParseOptions {
                    format: Some(fmt.id().to_string()),
                    ..ParseOptions::default()
                };
                if let Ok(rep) = reg.parse_bytes(bytes, &fallback) {
                    return Ok(rep);
                }
            }
            Err(format!("Subtitle parse failed: {first_err}"))
        }
    }
}

/// Matches each cue in `target` with the best time-overlapping cue text in `reference`.
/// Preserves intentional multi-line breaks (`\n`) so the Translate reference card and
/// copy-to-active action retain original line structure.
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
                .filter(|rc| !sub_app_core::is_ass_drawing_only_cue(&rc.text))
                .filter_map(|rc| {
                    let rs = rc.start.as_millis_rounded();
                    let re = rc.end.as_millis_rounded();
                    let ov = (te.min(re) - ts.max(rs)).max(0);
                    (ov > 0).then_some((ov, rc.text.as_str()))
                })
                .max_by_key(|(ov, _)| *ov)
                .map(|(_, t)| {
                    let (vis, _) = sub_app_core::strip_ass_drawing_segments(t);
                    vis.replace("\\N", "\n").replace("\\n", "\n")
                })
                .unwrap_or_default()
        })
        .collect()
}

fn fmt_txt_timecode(ms: i64) -> String {
    let clamped = ms.max(0);
    let h = clamped / 3_600_000;
    let m = (clamped % 3_600_000) / 60_000;
    let s = (clamped % 60_000) / 1_000;
    let millis = clamped % 1_000;
    format!("{h:02}:{m:02}:{s:02}.{millis:03}")
}

/// Formats a 1-based inclusive cue range (`start_1..=end_1`) as clean UTF-8 plain text.
///
/// Returns `(formatted_text, clamped_start, clamped_end, total_cues)`.
pub fn format_subtitle_range_as_txt(
    subtitle: &Subtitle,
    include_timecodes: bool,
    rtl_mode_idx: i32,
    start_1: usize,
    end_1: usize,
) -> (String, usize, usize, usize) {
    let total = subtitle.cues.len();
    if total == 0 {
        return (String::new(), 0, 0, 0);
    }
    let from = start_1.clamp(1, total);
    let to = end_1.max(from).clamp(from, total);
    let bidi = match rtl_mode_idx {
        1 => BidiMode::PrefixRlm,
        2 => BidiMode::RlePdf,
        _ => BidiMode::Strip,
    };
    let slice = &subtitle.cues[(from - 1)..to];
    let mut blocks: Vec<String> = Vec::with_capacity(slice.len());
    for cue in slice {
        if sub_app_core::is_ass_drawing_only_cue(&cue.text) {
            continue;
        }
        let (visible_raw, _) = sub_app_core::strip_ass_drawing_segments(&cue.text);
        let stripped = strip_tags(&visible_raw).replace("\\N", "\n").replace("\\n", "\n");
        let clean = apply_bidi_mode(stripped.trim(), bidi);
        if include_timecodes {
            let start = fmt_txt_timecode(cue.start.as_millis_rounded());
            let end = fmt_txt_timecode(cue.end.as_millis_rounded());
            blocks.push(format!("[{start} -> {end}]\n{clean}"));
        } else if !clean.is_empty() {
            blocks.push(clean);
        }
    }
    (blocks.join("\n\n"), from, to, total)
}

/// Formats an entire subtitle cleanly as plain UTF-8 text (with optional timecodes and BiDi markers).
pub fn format_subtitle_as_txt(
    subtitle: &Subtitle,
    include_timecodes: bool,
    rtl_mode_idx: i32,
) -> String {
    format_subtitle_range_as_txt(subtitle, include_timecodes, rtl_mode_idx, 1, usize::MAX).0
}

/// Infers a canonical `subcore` format identifier (`"srt"`, `"ass"`, `"ssa"`, `"vtt"`, `"sbv"`,
/// `"ttml"`, `"microdvd"`, `"subviewer"`, etc.) from a file's extension and detected `format_hint`.
pub fn format_id_from_path_or_hint(path: &Path, format_hint: &str) -> &'static str {
    let reg = FormatRegistry::with_builtins();
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let hint = format_hint.trim();
    // Prefer exact detected format_hint when it agrees with the file extension (crucial for
    // ambiguous extensions like `.sub` = microdvd vs subviewer or `.xml` = ttml vs bdn_xml).
    if !hint.is_empty()
        && let Some(fmt) = reg.find(hint)
        && (ext.is_empty() || fmt.extensions().iter().any(|e| *e == ext))
    {
        return fmt.id();
    }
    if !ext.is_empty()
        && let Some(fmt) = reg.find(&ext)
    {
        return fmt.id();
    }
    if !hint.is_empty()
        && let Some(fmt) = reg.find(hint)
    {
        return fmt.id();
    }
    "srt"
}

/// Saves `subtitle` directly back onto its original file path `dest` in-place, preserving its
/// detected format, character encoding (`UTF-8` / `UTF-8 BOM` / `Windows-1256` / etc.), styles,
/// and existing cue text verbatim without stripping BiDi marks or destructive cross-format rewrites.
///
/// Writes to a sibling temporary file and atomically renames where supported, falling back
/// cleanly to direct `fs::write` on filesystems (such as Android FUSE `/sdcard/`) that reject
/// cross-handle rename overwrites.
pub fn save_subtitle_in_place(
    subtitle: &Subtitle,
    dest: &Path,
    format_hint: &str,
    encoding: Encoding,
    default_font: &str,
) -> Result<u64, String> {
    let fmt_id = format_id_from_path_or_hint(dest, format_hint);
    if let Some(parent) = dest.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|e| format!("Cannot create folder: {e}"))?;
    }

    let same_format = subtitle
        .source_format
        .as_deref()
        .is_some_and(|sf| sf.eq_ignore_ascii_case(fmt_id))
        || format_hint.trim().eq_ignore_ascii_case(fmt_id);
    let mut out_doc = if same_format || !matches!(fmt_id, "srt" | "ass" | "vtt") {
        subtitle.clone()
    } else {
        sub_app_core::prepare_subtitle_for_export(subtitle, fmt_id, false, default_font)
    };
    if matches!(fmt_id, "ass" | "ssa") {
        sub_app_core::ensure_default_ass_style(&mut out_doc, default_font);
    }

    let reg = FormatRegistry::with_builtins();
    let opts = SaveOptions {
        encoding,
        line_ending: "\n",
        frame_rate: None,
    };
    let bytes = reg
        .save_bytes(&out_doc, fmt_id, &opts)
        .map_err(|e| format!("Save serialization failed: {e}"))?;

    // Atomic temp-file write + rename, with clean FUSE-safe direct fallback
    let tmp_name = format!(
        ".{}.subs_tmp.{}",
        dest.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("subtitle"),
        std::process::id()
    );
    let tmp_path = dest.with_file_name(tmp_name);
    let wrote_atomic = fs::write(&tmp_path, &bytes)
        .and_then(|()| fs::rename(&tmp_path, dest))
        .is_ok();
    if !wrote_atomic {
        let _ = fs::remove_file(&tmp_path);
        fs::write(dest, &bytes).map_err(|e| format!("Save failed: {e}"))?;
    }
    Ok(bytes.len() as u64)
}

/// Exports `subtitle` to `folder / file_name` with the chosen format (`SRT`/`ASS`/`VTT`/`TXT`),
/// encoding, BiDi mode, cross-format style conversion (`SRT ↔ ASS ↔ VTT`), and optional
/// `strip_styles` plain TV-safe mode (or `include_timecodes` when `format_idx == 3`).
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
        3 => ("txt", "txt"),
        4 => ("ttml", "ttml"),
        5 => ("ebu-stl", "stl"),
        6 => ("sbv", "sbv"),
        7 => ("json", "json"),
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
        for old_ext in [
            ".srt", ".ass", ".ssa", ".vtt", ".sbv", ".sub", ".txt", ".ttml", ".stl", ".json", ".xml",
        ] {
            if lower.ends_with(old_ext) {
                let keep = clean_name.len().saturating_sub(old_ext.len());
                clean_name.truncate(keep);
                break;
            }
        }
        clean_name = format!("{clean_name}.{ext}");
    }

    fs::create_dir_all(folder).map_err(|e| format!("Cannot create folder: {e}"))?;
    let dest = folder.join(clean_name);

    if fmt_id == "txt" {
        let text = format_subtitle_as_txt(subtitle, strip_styles, rtl_mode_idx);
        let bytes_out = subcore::encoding::encode_with(&text, encoding)
            .map_err(|e| format!("TXT encoding failed: {e}"))?;
        fs::write(&dest, &bytes_out).map_err(|e| format!("TXT export failed: {e}"))?;
        return Ok((dest, bytes_out.len() as u64));
    }

    let mut out_doc =
        sub_app_core::prepare_subtitle_for_export(subtitle, fmt_id, strip_styles, default_font);
    for cue in &mut out_doc.cues {
        if fmt_id == "ass" {
            // In ASS, line breaks are serialized as `\N`; apply BiDi marks to every visual line.
            cue.text = cue
                .text
                .split("\\N")
                .map(|seg| apply_bidi_mode(seg, bidi))
                .collect::<Vec<_>>()
                .join("\\N");
        } else {
            cue.text = apply_bidi_mode(&cue.text, bidi);
        }
    }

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

#[cfg(test)]
mod tests {
    use super::*;
    use subcore::model::Cue;
    use subcore::time::Timestamp;

    #[test]
    fn fuzzy_file_search_ranks_exact_and_similar() {
        let (exact_s, exact_sim) =
            score_file_match("No.Tail.to.Tell.S01E01.1080p.mkv", "no tail").expect("exact");
        let (tok_s, tok_sim) =
            score_file_match("What.a.Boss.Wants.S01E03.WEBDL.srt", "e03 boss").expect("tokens");
        let (fuzzy_s, fuzzy_sim) =
            score_file_match("My.Demon.S01E01.540p.NF.mkv", "my demn").expect("fuzzy");
        assert!(!exact_sim);
        assert!(!tok_sim);
        assert!(fuzzy_sim);
        assert!(exact_s > tok_s);
        assert!(tok_s > fuzzy_s);
        assert!(score_file_match("completely_different.srt", "zxyqwv").is_none());
    }

    #[test]
    fn txt_export_strips_tags_and_supports_timecodes() {
        let mut sub = Subtitle::default();
        sub.cues.push(Cue::new(
            1,
            Timestamp::from_millis(1200),
            Timestamp::from_millis(3500),
            "<i>سلام دنیا</i>",
        ));
        sub.cues.push(Cue::new(
            2,
            Timestamp::from_millis(4000),
            Timestamp::from_millis(6000),
            "خط دوم",
        ));
        sub.cues.push(Cue::new(
            3,
            Timestamp::from_millis(7000),
            Timestamp::from_millis(9000),
            "خط سوم",
        ));
        let plain = format_subtitle_as_txt(&sub, false, 0);
        assert_eq!(plain, "سلام دنیا\n\nخط دوم\n\nخط سوم");
        let (ranged, from, to, total) = format_subtitle_range_as_txt(&sub, true, 0, 2, 3);
        assert_eq!((from, to, total), (2, 3, 3));
        assert_eq!(
            ranged,
            "[00:00:04.000 -> 00:00:06.000]\nخط دوم\n\n[00:00:07.000 -> 00:00:09.000]\nخط سوم"
        );
    }

    #[test]
    fn save_in_place_preserves_format_encoding_and_leaves_no_tmp() {
        let dir = std::env::temp_dir().join(format!("subs_editor_save_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create test dir");

        let mut sub = Subtitle::default();
        sub.cues.push(Cue::new(
            1,
            Timestamp::from_millis(1000),
            Timestamp::from_millis(3200),
            "- سلام، چطوری؟",
        ));

        // 1. UTF-8 BOM SRT
        let srt_path = dir.join("episode_bom.srt");
        let n_bom = save_subtitle_in_place(&sub, &srt_path, "srt", Encoding::Utf8Bom, "Vazirmatn")
            .expect("save utf8-bom srt");
        assert!(n_bom > 10);
        let raw_bom = fs::read(&srt_path).expect("read bom srt");
        assert!(raw_bom.starts_with(&[0xEF, 0xBB, 0xBF]));
        let rep_bom = import_subtitle_file(&srt_path).expect("re-import bom srt");
        assert_eq!(rep_bom.encoding, Encoding::Utf8Bom);
        assert_eq!(rep_bom.format_id, "srt");
        assert_eq!(rep_bom.subtitle.cues[0].text, "- سلام، چطوری؟");

        // 2. Windows-1256 SRT
        let w1256_path = dir.join("legacy_fa.srt");
        save_subtitle_in_place(&sub, &w1256_path, "srt", Encoding::Windows1256, "Vazirmatn")
            .expect("save win1256 srt");
        let rep_1256 = import_subtitle_file(&w1256_path).expect("re-import win1256");
        assert_eq!(rep_1256.encoding, Encoding::Windows1256);
        assert_eq!(rep_1256.subtitle.cues.len(), 1);

        // 3. ASS format preservation
        let ass_path = dir.join("styled.ass");
        save_subtitle_in_place(&sub, &ass_path, "ass", Encoding::Utf8, "Vazirmatn")
            .expect("save ass");
        let rep_ass = import_subtitle_file(&ass_path).expect("re-import ass");
        assert_eq!(rep_ass.format_id, "ass");
        assert_eq!(rep_ass.subtitle.cues[0].text, "- سلام، چطوری؟");

        // 4. Verify zero leftover .subs_tmp files
        let leftovers: Vec<_> = fs::read_dir(&dir)
            .expect("read dir")
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains(".subs_tmp"))
            .collect();
        assert!(leftovers.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }
}
