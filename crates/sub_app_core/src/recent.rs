//! Persistent Recent Projects store (zero external dependencies, UTF-8 safe).
//!
//! Stores project paths, attached video/reference metadata, translation progress,
//! last active cue index, and crash-safe autosave filenames across app restarts.

/// Maximum number of recent projects kept on disk.
pub const MAX_RECENT_PROJECTS: usize = 12;

/// One persisted recent subtitle project record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentProject {
    /// Stable unique identifier (canonical subtitle path, video+track key, or untitled key).
    pub id: String,
    /// Display filename shown in Project Hub (e.g. `NoTailToTell_S01E08.fa.srt`).
    pub name: String,
    /// Subtitle format tag (e.g. `SRT`, `ASS`, `VTT`).
    pub format: String,
    /// Path to main/translated subtitle file on disk (empty if unsaved / embedded-only).
    pub sub_path: String,
    /// Path to reference subtitle file on disk (empty if none or embedded).
    pub ref_path: String,
    /// Path to attached video file on disk (empty if audio/video not attached).
    pub video_path: String,
    /// Autosave filename inside the app's `autosave/` directory (e.g. `proj_0123456789abcdef.srt`).
    pub autosave_file: String,
    /// Embedded main subtitle track index inside `video_path` (`-1` if not embedded).
    pub embedded_main_track: i32,
    /// Embedded reference subtitle track index inside `video_path` (`-1` if not embedded).
    pub embedded_ref_track: i32,
    /// Total number of subtitle cues in the project.
    pub cue_count: usize,
    /// Number of non-empty translated cues.
    pub translated_count: usize,
    /// 0-based index of the last active cue so reopening restores exact position.
    pub last_cue_index: usize,
    /// Whether the project has unexported edits since last export.
    pub dirty: bool,
    /// Unix epoch timestamp (seconds) of the last touch/save.
    pub updated_epoch_secs: u64,
}

impl RecentProject {
    /// Returns translation progress percentage in `0..=100`.
    pub fn progress_percent(&self) -> i32 {
        self.translated_count
            .saturating_mul(100)
            .checked_div(self.cue_count)
            .unwrap_or(0)
            .min(100) as i32
    }

    /// Returns `true` when `video_path` points to an online `http(s)://` stream URL.
    pub fn is_online_video(&self) -> bool {
        let t = self.video_path.trim();
        t.starts_with("http://") || t.starts_with("https://")
    }

    /// Extracts a clean display name for the attached video (handles local paths & online URLs).
    pub fn video_display_name(&self) -> &str {
        if self.video_path.is_empty() {
            return "";
        }
        if self.is_online_video() {
            let no_q = self.video_path.split(['?', '#']).next().unwrap_or(&self.video_path);
            let seg = no_q.rsplit('/').next().unwrap_or(no_q);
            if !seg.is_empty() && seg.contains('.') {
                return seg;
            }
            return no_q
                .split_once("://")
                .map(|x| x.1)
                .unwrap_or(no_q)
                .split('/')
                .next()
                .unwrap_or(no_q);
        }
        self.video_path
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(self.video_path.as_str())
    }

    /// Formats a compact human-readable relative timestamp in Persian or English.
    pub fn relative_updated_label(&self, now_epoch_secs: u64, is_persian: bool) -> String {
        let elapsed = now_epoch_secs.saturating_sub(self.updated_epoch_secs);
        if elapsed < 60 {
            return if is_persian {
                "همین الان".to_string()
            } else {
                "Just now".to_string()
            };
        }
        let mins = elapsed / 60;
        if mins < 60 {
            return if is_persian {
                format!("{mins} دقیقه پیش")
            } else {
                format!("{mins}m ago")
            };
        }
        let hours = mins / 60;
        if hours < 24 {
            return if is_persian {
                format!("{hours} ساعت پیش")
            } else {
                format!("{hours}h ago")
            };
        }
        let days = hours / 24;
        if days == 1 {
            return if is_persian {
                "دیروز".to_string()
            } else {
                "Yesterday".to_string()
            };
        }
        if is_persian {
            format!("{days} روز پیش")
        } else {
            format!("{days}d ago")
        }
    }
}

/// Computes a deterministic, filesystem-safe autosave filename for a project key with extension `ext`.
pub fn stable_autosave_filename_with_ext(project_id: &str, ext: &str) -> String {
    // 64-bit FNV-1a hash
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in project_id.as_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    let safe_ext = match ext.trim().to_ascii_lowercase().as_str() {
        "ass" | "ssa" => "ass",
        "vtt" => "vtt",
        _ => "srt",
    };
    format!("proj_{hash:016x}.{safe_ext}")
}

/// Computes a deterministic, filesystem-safe `.srt` autosave filename for a project key.
pub fn stable_autosave_filename(project_id: &str) -> String {
    stable_autosave_filename_with_ext(project_id, "srt")
}

/// Inserts or promotes `item` to index `0`, deduplicating by `id` or non-empty `sub_path`.
pub fn upsert_recent_project(
    list: &mut Vec<RecentProject>,
    item: RecentProject,
    max_items: usize,
) {
    list.retain(|existing| {
        if existing.id == item.id {
            return false;
        }
        if !item.sub_path.is_empty() && existing.sub_path == item.sub_path {
            return false;
        }
        true
    });
    list.insert(0, item);
    if list.len() > max_items {
        list.truncate(max_items);
    }
}

fn escape_field(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '%' => out.push_str("%25"),
            '\t' => out.push_str("%09"),
            '\n' => out.push_str("%0A"),
            '\r' => out.push_str("%0D"),
            _ => out.push(ch),
        }
    }
    out
}

fn unescape_field(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            match &bytes[i + 1..i + 3] {
                b"25" => {
                    out.push(b'%');
                    i += 3;
                    continue;
                }
                b"09" => {
                    out.push(b'\t');
                    i += 3;
                    continue;
                }
                b"0A" | b"0a" => {
                    out.push(b'\n');
                    i += 3;
                    continue;
                }
                b"0D" | b"0d" => {
                    out.push(b'\r');
                    i += 3;
                    continue;
                }
                _ => {}
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Serializes recent projects into a compact, dependency-free UTF-8 TSV file.
pub fn encode_recent_projects(list: &[RecentProject]) -> String {
    let mut out = String::from("# subs-editor-recent v1\n");
    for p in list {
        let dirty_flag = if p.dirty { 1 } else { 0 };
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            escape_field(&p.id),
            escape_field(&p.name),
            escape_field(&p.format),
            escape_field(&p.sub_path),
            escape_field(&p.ref_path),
            escape_field(&p.video_path),
            escape_field(&p.autosave_file),
            p.embedded_main_track,
            p.embedded_ref_track,
            p.cue_count,
            p.translated_count,
            p.last_cue_index,
            dirty_flag,
            p.updated_epoch_secs,
        ));
    }
    out
}

/// Parses recent projects written by [`encode_recent_projects`].
/// Malformed lines are safely skipped without failing the rest of the list.
pub fn decode_recent_projects(raw: &str) -> Vec<RecentProject> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim_end_matches('\r');
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = trimmed.split('\t').collect();
        if cols.len() < 14 {
            continue;
        }
        let id = unescape_field(cols[0]);
        let name = unescape_field(cols[1]);
        if id.is_empty() || name.is_empty() {
            continue;
        }
        out.push(RecentProject {
            id,
            name,
            format: unescape_field(cols[2]),
            sub_path: unescape_field(cols[3]),
            ref_path: unescape_field(cols[4]),
            video_path: unescape_field(cols[5]),
            autosave_file: unescape_field(cols[6]),
            embedded_main_track: cols[7].parse().unwrap_or(-1),
            embedded_ref_track: cols[8].parse().unwrap_or(-1),
            cue_count: cols[9].parse().unwrap_or(0),
            translated_count: cols[10].parse().unwrap_or(0),
            last_cue_index: cols[11].parse().unwrap_or(0),
            dirty: cols[12] == "1" || cols[12] == "true",
            updated_epoch_secs: cols[13].parse().unwrap_or(0),
        });
    }
    out.truncate(MAX_RECENT_PROJECTS);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_projects_round_trip_with_persian_and_special_chars() {
        let p = RecentProject {
            id: "video:/storage/emulated/0/Movies/قسمت 100% اول.mkv#ref:2".to_string(),
            name: "قسمت 100% اول.fa.srt".to_string(),
            format: "SRT".to_string(),
            sub_path: "/storage/emulated/0/Download/ترجمه\t۱.srt".to_string(),
            ref_path: "/storage/emulated/0/Download/en.srt".to_string(),
            video_path: "/storage/emulated/0/Movies/NoTailToTell_S01E08.mkv".to_string(),
            autosave_file: stable_autosave_filename("test-key"),
            embedded_main_track: -1,
            embedded_ref_track: 2,
            cue_count: 937,
            translated_count: 142,
            last_cue_index: 141,
            dirty: true,
            updated_epoch_secs: 1_760_000_123,
        };
        let encoded = encode_recent_projects(std::slice::from_ref(&p));
        let decoded = decode_recent_projects(&encoded);
        assert_eq!(decoded, vec![p.clone()]);
        assert_eq!(decoded[0].progress_percent(), 15);
        assert_eq!(decoded[0].video_display_name(), "NoTailToTell_S01E08.mkv");
    }

    #[test]
    fn upsert_deduplicates_and_promotes() {
        let mut list = Vec::new();
        for i in 0..5 {
            upsert_recent_project(
                &mut list,
                RecentProject {
                    id: format!("id-{i}"),
                    name: format!("file-{i}.srt"),
                    format: "SRT".to_string(),
                    sub_path: format!("/tmp/file-{i}.srt"),
                    ref_path: String::new(),
                    video_path: String::new(),
                    autosave_file: stable_autosave_filename(&format!("id-{i}")),
                    embedded_main_track: -1,
                    embedded_ref_track: -1,
                    cue_count: 10,
                    translated_count: i,
                    last_cue_index: i,
                    dirty: false,
                    updated_epoch_secs: 100 + i as u64,
                },
                3,
            );
        }
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].id, "id-4");

        // Updating an existing item moves it to the top without creating duplicates
        let mut promoted = list[2].clone();
        promoted.translated_count = 9;
        upsert_recent_project(&mut list, promoted, 3);
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].id, "id-2");
        assert_eq!(list[0].translated_count, 9);
    }

    #[test]
    fn relative_time_labels_bilingual() {
        let mut p = RecentProject {
            id: "x".into(),
            name: "x.srt".into(),
            format: "SRT".into(),
            sub_path: String::new(),
            ref_path: String::new(),
            video_path: String::new(),
            autosave_file: String::new(),
            embedded_main_track: -1,
            embedded_ref_track: -1,
            cue_count: 1,
            translated_count: 0,
            last_cue_index: 0,
            dirty: false,
            updated_epoch_secs: 1_000_000,
        };
        assert_eq!(p.relative_updated_label(1_000_030, true), "همین الان");
        assert_eq!(p.relative_updated_label(1_000_030, false), "Just now");
        p.updated_epoch_secs = 1_000_000 - 300;
        assert_eq!(p.relative_updated_label(1_000_000, true), "5 دقیقه پیش");
        assert_eq!(p.relative_updated_label(1_000_000, false), "5m ago");
        p.updated_epoch_secs = 1_000_000 - 7_200;
        assert_eq!(p.relative_updated_label(1_000_000, true), "2 ساعت پیش");
        p.updated_epoch_secs = 1_000_000 - 90_000;
        assert_eq!(p.relative_updated_label(1_000_000, true), "دیروز");
        assert_eq!(p.relative_updated_label(1_000_000, false), "Yesterday");
        p.updated_epoch_secs = 1_000_000 - 3 * 86_400;
        assert_eq!(p.relative_updated_label(1_000_000, true), "3 روز پیش");
        assert_eq!(p.relative_updated_label(1_000_000, false), "3d ago");
    }

    #[test]
    fn online_video_detection_and_display_name() {
        let mut p = RecentProject {
            id: "url:https://cdn.example.com/shows/ep08.mkv?sig=secret".into(),
            name: "ep08.fa.srt".into(),
            format: "SRT".into(),
            sub_path: String::new(),
            ref_path: String::new(),
            video_path: "https://cdn.example.com/shows/ep08.mkv?sig=secret".into(),
            autosave_file: String::new(),
            embedded_main_track: -1,
            embedded_ref_track: -1,
            cue_count: 10,
            translated_count: 5,
            last_cue_index: 2,
            dirty: false,
            updated_epoch_secs: 100,
        };
        assert!(p.is_online_video());
        assert_eq!(p.video_display_name(), "ep08.mkv");

        p.video_path = "https://drive.usercontent.google.com/download?id=abc123".into();
        assert!(p.is_online_video());
        assert_eq!(p.video_display_name(), "drive.usercontent.google.com");
    }
}
