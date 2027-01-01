//! Pure Rust cross-platform UI host powered by **Slint 1.19.1** + `sub_app_core` + `sub_media`.
//!
//! Runs identically on **Android** (`android_main` via `backend-android-activity-06`),
//! **Windows**, **macOS**, and **Linux** using Rust 1.101.0, Slint 1.19.1, and FFmpeg 9.1.

mod android_fonts;
mod android_hw_video;
mod android_intent;
mod file_io;
mod guide_data;
mod media_engine;
mod online_stream;
mod playback_engine;
mod updater_client;
mod video_tools;

use android_intent::{
    IncomingExternalSubtitle, external_subtitle_seq, take_pending_external_subtitle,
};
use file_io::{
    BrowsePurpose, DirEntryItem, FileSearchResult, align_reference_texts, default_start_dir,
    export_subtitle_file, format_id_from_path_or_hint, format_subtitle_as_txt,
    format_subtitle_range_as_txt, import_subtitle_bytes, import_subtitle_bytes_with_hint,
    import_subtitle_file, list_directory, pick_native_file, pick_native_folder,
    pick_native_subtitle_files, quick_folders, save_subtitle_in_place, search_files_in_dir,
    search_files_on_device,
};
use media_engine::{
    FrameFetcher, VideoProbe, extract_audio_waveform_window, extract_embedded_subtitle,
    extract_or_load_audio_waveform, ffmpeg_status_label, probe_video, raw_frame_to_image,
};
use online_stream::{
    OnlineErrorKind, OnlineStreamHeaders, OnlineStreamProxy, ResolvedOnlineMedia,
    extract_display_name, extract_url_credentials, format_stream_bytes, is_remote_url,
};
use playback_engine::PlaybackEngine;
use slint::{Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, VecModel, Weak};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use sub_app_core::{
    AccentColor, AppController, AppSettings, BatchConvertRequest, BulkStylePattern, BulkStyleSpec,
    CornerStyle, CueStyleEnvelope, CueVisualStyle, FixPreviewSummary, LATIN_FONTS, ListDensity,
    MAX_RECENT_PROJECTS, OverlayBgStyle, OverlaySizePreset, PERSIAN_FONTS, PersianStudioConfig,
    PlaybackQuality, RecentProject, ReleaseInfo, SE_FIX_RULES, SearchQuery, StageSizePreset,
    StyleFlag, TextDirection, ThemeMode, UiScalePreset, UiStyle, WaveformTheme, apply_bridge_gaps,
    apply_bulk_style, apply_change_casing, apply_duration_limits, apply_fix_common_errors,
    apply_merge_rollup, apply_merge_short_lines, apply_persian_studio, apply_remove_formatting,
    apply_remove_hi, apply_remove_interjections, apply_resample_ass, apply_sort_cues,
    apply_split_long_lines, apply_two_point_sync, apply_unbreak_lines, clear_all_cue_styles,
    clear_cue_inline_styles, compute_cue_telemetry, compute_rich_video_overlay_at,
    compute_subtitle_stats, count_broken_tag_cues, count_bulk_matches, count_cues_using_style,
    contains_arabic_persian_script, cue_prefers_ass, delete_ass_style, detect_bidi_direction,
    ensure_default_ass_style, extract_inheritable_ref_style, find_first_untranslated_cue,
    fix_rule_preset_flags, format_subtitle_display_bidi, is_ass_drawing_only_cue,
    normalize_numerals, preset_ass_style, preview_fix_common_errors, preview_persian_studio,
    readable_ui_color_for_theme, repair_all_broken_tags, repair_cue_tags, resolve_base_style,
    resolve_goto_target, run_batch_convert, set_cue_alignment_with_base, set_cue_inline_color,
    split_bidi_neutral_boundaries, stable_autosave_filename_with_ext, strip_ass_drawing_segments,
    summarize_cue_row_style, sync_styles_from_reference, toggle_cue_style_flag, upsert_ass_style,
    upsert_recent_project,
};
use sub_media::{VadSegment, WaveformMipmap};
use subcore::encoding::Encoding;
use subcore::formats::{FormatRegistry, SaveOptions};
use subcore::model::Subtitle;
use subcore::qc::{QcProfile, QcSeverity};
use subcore::time::{FrameRate, Timestamp};
use updater_client::{
    UpdateCheckOutcome, app_temp_dir, autosave_dir, check_for_update_blocking,
    copy_text_to_clipboard, current_version, download_asset_blocking,
    ensure_android_storage_access, install_downloaded_package, load_recent_projects, load_settings,
    now_epoch_secs, save_recent_projects, save_settings, waveform_cache_dir,
};
use video_tools::{
    OutputContainer, SoftsubSource, SoftsubTrackSpec, VideoJobCancelHandle, VideoJobOutcome,
    VideoMuxRequest, detect_subtitle_lang_idx, detect_text_lang_idx, format_success_summary,
    lang_preset, run_video_mux_blocking, suggest_output_filename,
};

mod ui_generated {
    #![allow(missing_docs, clippy::all, warnings)]
    slint::include_modules!();
}
pub use ui_generated::*;

const PLAYBACK_SPEEDS: [f32; 16] = [
    0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0, 2.25, 2.5, 2.75, 3.0, 3.25, 3.5, 3.75, 4.0, 5.0,
];

fn nearest_speed_index(speed: f32) -> i32 {
    let mut best_i = 2usize;
    let mut best_diff = f32::MAX;
    for (i, &s) in PLAYBACK_SPEEDS.iter().enumerate() {
        let d = (s - speed).abs();
        if d < best_diff {
            best_diff = d;
            best_i = i;
        }
    }
    best_i as i32
}

fn fmt_speed_label(speed: f32) -> String {
    if (speed - 1.0).abs() < 0.005 {
        "1.0x".to_string()
    } else if (speed - speed.round()).abs() < 0.005 {
        format!("{:.0}x", speed.round())
    } else if ((speed * 10.0) - (speed * 10.0).round()).abs() < 0.005 {
        format!("{speed:.1}x")
    } else {
        format!("{speed:.2}x")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WaveformDragMode {
    None,
    Pan,
    MoveCue,
    ResizeStart,
    ResizeEnd,
}

#[derive(Debug, Clone)]
enum QueuedSubOrigin {
    Disk(PathBuf),
    ActiveProject,
}

#[derive(Debug, Clone)]
struct QueuedSubTrack {
    origin: QueuedSubOrigin,
    name: String,
    detail: String,
    lang_idx: i32,
    title: String,
    is_default: bool,
}

struct UiState {
    ctrl: AppController,
    settings: AppSettings,
    active_cue_id: u64,
    playhead_ms: i64,
    zoom: f32,
    snap_cut: bool,
    snap_vad: bool,
    spotting_start_ms: Option<i64>,
    lock_timing: bool,
    inspector_open: bool,
    mobile_tab: i32,
    browse_filter: i32,
    studio_preset: i32,
    shot_changes_ms: Vec<i64>,
    file_name: String,
    file_meta: String,
    active_project_id: String,
    project_format: String,
    project_dirty: bool,
    autosave_pending: bool,
    autosave_ticks: u8,
    // Media & Import/Export state
    video_path: Option<PathBuf>,
    video_is_online: bool,
    video_online_url: String,
    video_online_seekable: bool,
    video_online_hls: bool,
    video_online_connecting: bool,
    online_open_when_connected: bool,
    online_auth_required: bool,
    online_auth_realm: String,
    video_online_headers: OnlineStreamHeaders,
    online_wf_enabled: bool,
    online_wf_start_ms: i64,
    online_wf_end_ms: i64,
    online_wf_loading: bool,
    online_wf_last_req_ms: i64,
    online_wf_pending_since: Option<std::time::Instant>,
    online_wf_pending_target_ms: i64,
    video_w: u32,
    video_h: u32,
    video_duration_ms: i64,
    real_waveform: Option<WaveformMipmap>,
    real_vad: Vec<VadSegment>,
    ref_sub: Option<Subtitle>,
    ref_sub_path: String,
    trans_sub_path: String,
    disk_sub_path: Option<PathBuf>,
    disk_sub_format: String,
    disk_sub_encoding: Encoding,
    disk_ref_path: Option<PathBuf>,
    // Bulk / Selective Cue Deletion modal state
    bulk_delete_tab: i32,
    bulk_delete_selected_ids: BTreeSet<u64>,
    bulk_delete_filter: String,
    bulk_delete_selected_only: bool,
    bulk_delete_page: usize,
    bulk_delete_range_from_str: String,
    bulk_delete_range_to_str: String,
    browse_purpose: BrowsePurpose,
    browser_dir: PathBuf,
    browser_search_query: String,
    browser_search_scope: i32,
    export_folder: PathBuf,
    export_format_idx: i32,
    export_encoding_idx: i32,
    export_rtl_mode_idx: i32,
    export_strip_styles: bool,
    export_txt_include_timecodes: bool,
    export_txt_copied_until: Option<std::time::Instant>,
    import_picked_ref: bool,
    import_picked_trans: bool,
    // Standalone Home Subtitle-to-TXT converter state
    txt_tool_sub: Option<Subtitle>,
    txt_tool_source_path: Option<PathBuf>,
    txt_tool_source_name: String,
    txt_tool_source_meta: String,
    txt_tool_include_timecodes: bool,
    txt_tool_range_from: usize,
    txt_tool_range_to: usize,
    txt_tool_range_from_str: String,
    txt_tool_range_to_str: String,
    txt_tool_output_folder: PathBuf,
    txt_tool_copied_until: Option<std::time::Instant>,
    shift_scope: i32,
    search_query: SearchQuery,
    search_excluded_ids: BTreeSet<u64>,
    selected_main_track: i32,
    selected_ref_track: i32,
    embedded_track_labels: Vec<String>,
    recent_projects: Vec<RecentProject>,
    // Continuous playback state
    is_playing: bool,
    play_origin_ms: i64,
    play_stop_at_ms: Option<i64>,
    playback_speed: f32,
    waveform_drag: WaveformDragMode,
    waveform_drag_dirty: bool,
    drag_cue_id: u64,
    drag_start_ratio: f32,
    drag_origin_playhead_ms: i64,
    drag_origin_cue_start_ms: i64,
    drag_origin_cue_end_ms: i64,
    drag_was_playing: bool,
    scroll_drag_was_playing: bool,
    waveform_pan_moved: bool,
    pending_tap_cue_id: Option<u64>,
    last_pan_fetch: std::time::Instant,
    last_wf_paint: std::time::Instant,
    wf_resize_last: std::time::Instant,
    wf_resize_seq: Rc<AtomicU64>,
    last_home_back: Option<std::time::Instant>,
    wf_canvas_w: u32,
    wf_canvas_h: u32,
    wf_pixel_scale: f32,
    cached_sev_map: RefCell<BTreeMap<usize, QcSeverity>>,
    last_overlay_sig: RefCell<u64>,
    play_timer: Rc<slint::Timer>,
    browse_scroll_seq: i32,
    // Tag-shielded rich styling editor state & coalesced typing undo
    raw_markup_mode: bool,
    pending_style: Option<(u64, CueVisualStyle)>,
    text_edit_checkpoint_cue: Option<(u64, std::time::Instant)>,
    // Video Tools (FFmpeg Remux, Multi-Softsub & Combined) state
    vt_mode: i32,
    vt_video_path: Option<PathBuf>,
    vt_video_probe: Option<VideoProbe>,
    vt_sub_tracks: Vec<QueuedSubTrack>,
    vt_output_container: i32,
    vt_keep_existing_subs: bool,
    vt_output_filename: String,
    vt_output_folder: PathBuf,
    // Subtitle Edit Powerhouse state (Fix Common Errors, Persian Studio, Batch Convert, Desktop Audio & Double-click)
    fix_rule_flags: Vec<bool>,
    persian_cfg: PersianStudioConfig,
    batch_inputs: Vec<PathBuf>,
    batch_output_dir: Option<PathBuf>,
    audio_volume_pct: i32,
    audio_muted: bool,
    last_clicked_cue: Option<(u64, std::time::Instant)>,
}

impl UiState {
    fn empty() -> Self {
        let settings = load_settings();
        let mut ctrl = AppController::new();
        ctrl.qc_profile = if settings.ui_persian {
            QcProfile::NETFLIX_FA
        } else {
            QcProfile::NETFLIX_EN
        };
        let start_dir = default_start_dir();
        Self {
            ctrl,
            settings,
            active_cue_id: 0,
            playhead_ms: 0,
            zoom: 1.0,
            snap_cut: true,
            snap_vad: true,
            spotting_start_ms: None,
            lock_timing: false,
            inspector_open: false,
            mobile_tab: 0,
            browse_filter: 0,
            studio_preset: 0,
            shot_changes_ms: Vec::new(),
            file_name: String::new(),
            file_meta: String::new(),
            active_project_id: String::new(),
            project_format: "SRT".to_string(),
            project_dirty: false,
            autosave_pending: false,
            autosave_ticks: 0,
            video_path: None,
            video_is_online: false,
            video_online_url: String::new(),
            video_online_seekable: true,
            video_online_hls: false,
            video_online_connecting: false,
            online_open_when_connected: false,
            online_auth_required: false,
            online_auth_realm: String::new(),
            video_online_headers: OnlineStreamHeaders::default(),
            online_wf_enabled: true,
            online_wf_start_ms: 0,
            online_wf_end_ms: 0,
            online_wf_loading: false,
            online_wf_last_req_ms: -1,
            online_wf_pending_since: None,
            online_wf_pending_target_ms: 0,
            video_w: 1280,
            video_h: 720,
            video_duration_ms: 0,
            real_waveform: None,
            real_vad: Vec::new(),
            ref_sub: None,
            ref_sub_path: String::new(),
            trans_sub_path: String::new(),
            disk_sub_path: None,
            disk_sub_format: "srt".to_string(),
            disk_sub_encoding: Encoding::Utf8,
            disk_ref_path: None,
            bulk_delete_tab: 0,
            bulk_delete_selected_ids: BTreeSet::new(),
            bulk_delete_filter: String::new(),
            bulk_delete_selected_only: false,
            bulk_delete_page: 0,
            bulk_delete_range_from_str: "1".to_string(),
            bulk_delete_range_to_str: "1".to_string(),
            browse_purpose: BrowsePurpose::Video,
            browser_dir: start_dir.clone(),
            browser_search_query: String::new(),
            browser_search_scope: 1,
            export_folder: start_dir.clone(),
            export_format_idx: 0,
            export_encoding_idx: 0,
            export_rtl_mode_idx: 0,
            export_strip_styles: false,
            export_txt_include_timecodes: true,
            export_txt_copied_until: None,
            import_picked_ref: false,
            import_picked_trans: false,
            txt_tool_sub: None,
            txt_tool_source_path: None,
            txt_tool_source_name: String::new(),
            txt_tool_source_meta: String::new(),
            txt_tool_include_timecodes: true,
            txt_tool_range_from: 1,
            txt_tool_range_to: 200,
            txt_tool_range_from_str: "1".to_string(),
            txt_tool_range_to_str: "200".to_string(),
            txt_tool_output_folder: start_dir.clone(),
            txt_tool_copied_until: None,
            shift_scope: 0,
            search_query: SearchQuery::default(),
            search_excluded_ids: BTreeSet::new(),
            selected_main_track: -1,
            selected_ref_track: -1,
            embedded_track_labels: Vec::new(),
            recent_projects: load_recent_projects(),
            is_playing: false,
            play_origin_ms: 0,
            play_stop_at_ms: None,
            playback_speed: 1.0,
            waveform_drag: WaveformDragMode::None,
            waveform_drag_dirty: false,
            drag_cue_id: 0,
            drag_start_ratio: 0.0,
            drag_origin_playhead_ms: 0,
            drag_origin_cue_start_ms: 0,
            drag_origin_cue_end_ms: 0,
            drag_was_playing: false,
            scroll_drag_was_playing: false,
            waveform_pan_moved: false,
            pending_tap_cue_id: None,
            last_pan_fetch: std::time::Instant::now(),
            last_wf_paint: std::time::Instant::now(),
            wf_resize_last: std::time::Instant::now(),
            wf_resize_seq: Rc::new(AtomicU64::new(0)),
            last_home_back: None,
            wf_canvas_w: 800,
            wf_canvas_h: 160,
            wf_pixel_scale: 2.0,
            cached_sev_map: RefCell::new(BTreeMap::new()),
            last_overlay_sig: RefCell::new(0),
            play_timer: Rc::new(slint::Timer::default()),
            browse_scroll_seq: 0,
            raw_markup_mode: false,
            pending_style: None,
            text_edit_checkpoint_cue: None,
            vt_mode: 0,
            vt_video_path: None,
            vt_video_probe: None,
            vt_sub_tracks: Vec::new(),
            vt_output_container: 1, // Default MP4 (most common remux target from MKV)
            vt_keep_existing_subs: true,
            vt_output_filename: String::new(),
            vt_output_folder: start_dir,
            fix_rule_flags: fix_rule_preset_flags(0),
            persian_cfg: PersianStudioConfig::default(),
            batch_inputs: Vec::new(),
            batch_output_dir: None,
            audio_volume_pct: 100,
            audio_muted: false,
            last_clicked_cue: None,
        }
    }

    fn refresh_vt_suggested_filename(&mut self) {
        let Some(ref vp) = self.vt_video_path else {
            return;
        };
        let container = OutputContainer::from_idx(self.vt_output_container);
        let langs: Vec<&str> = self
            .vt_sub_tracks
            .iter()
            .map(|t| lang_preset(t.lang_idx).code)
            .collect();
        self.vt_output_filename =
            suggest_output_filename(vp, self.vt_mode, container.ext(), &langs);
    }

    fn set_vt_input_video(&mut self, path: PathBuf) {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            self.vt_output_folder = parent.to_path_buf();
        }
        let src_ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        self.vt_output_container = match self.vt_mode {
            1 => OutputContainer::from_source_ext_for_softsub(&path).to_idx(),
            _ => {
                if src_ext == "mkv" {
                    OutputContainer::Mp4.to_idx()
                } else {
                    OutputContainer::Mkv.to_idx()
                }
            }
        };
        self.vt_video_probe = probe_video(&path).ok();
        self.vt_video_path = Some(path);
        self.refresh_vt_suggested_filename();
    }

    fn add_vt_disk_sub(&mut self, path: PathBuf) {
        // Avoid adding an exact duplicate disk path twice
        if self.vt_sub_tracks.iter().any(|t| matches!(&t.origin, QueuedSubOrigin::Disk(p) if p == &path)) {
            return;
        }
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("subtitle.srt")
            .to_string();
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("SRT")
            .to_ascii_uppercase();
        let size_s = std::fs::metadata(&path)
            .map(|m| file_io::fmt_size(m.len()))
            .unwrap_or_default();
        let detail = if size_s.is_empty() {
            ext
        } else {
            format!("{ext} · {size_s}")
        };
        let lang_idx = detect_subtitle_lang_idx(&path, self.settings.ui_persian);
        let preset = lang_preset(lang_idx);
        let title = if self.settings.ui_persian {
            preset.default_title_fa.to_string()
        } else {
            preset.default_title_en.to_string()
        };
        let is_default = self.vt_sub_tracks.is_empty();
        self.vt_sub_tracks.push(QueuedSubTrack {
            origin: QueuedSubOrigin::Disk(path),
            name,
            detail,
            lang_idx,
            title,
            is_default,
        });
        self.refresh_vt_suggested_filename();
    }

    fn add_vt_project_sub(&mut self) {
        if self.ctrl.subtitle.cues.is_empty() {
            return;
        }
        if self
            .vt_sub_tracks
            .iter()
            .any(|t| matches!(t.origin, QueuedSubOrigin::ActiveProject))
        {
            return;
        }
        let sample: String = self
            .ctrl
            .subtitle
            .cues
            .iter()
            .take(24)
            .map(|c| c.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let lang_idx = detect_text_lang_idx(&sample, self.settings.ui_persian);
        let preset = lang_preset(lang_idx);
        let title = if self.settings.ui_persian {
            preset.default_title_fa.to_string()
        } else {
            preset.default_title_en.to_string()
        };
        let name = if self.file_name.is_empty() {
            "untitled.srt".to_string()
        } else {
            self.file_name.clone()
        };
        let detail = format!("Live Project · {} cues", self.ctrl.subtitle.cues.len());
        let is_default = self.vt_sub_tracks.is_empty();
        self.vt_sub_tracks.push(QueuedSubTrack {
            origin: QueuedSubOrigin::ActiveProject,
            name,
            detail,
            lang_idx,
            title,
            is_default,
        });
        self.refresh_vt_suggested_filename();
    }

    fn vt_pipeline_summary(&self) -> String {
        let Some(ref vp) = self.vt_video_path else {
            return String::new();
        };
        let src_ext = vp
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("VIDEO")
            .to_ascii_uppercase();
        let dst = OutputContainer::from_idx(self.vt_output_container);
        let dst_ext = dst.ext().to_ascii_uppercase();
        let n_subs = if self.vt_mode == 0 {
            0
        } else {
            self.vt_sub_tracks.len()
        };
        let faststart = matches!(dst, OutputContainer::Mp4 | OutputContainer::Mov);
        let is_fa = self.settings.ui_persian;
        if n_subs > 0 {
            if src_ext != dst_ext {
                if is_fa {
                    format!("{src_ext} → {dst_ext} + {n_subs} زیرنویس · تک‌مرحله‌ای بدون افت کیفیت")
                } else {
                    format!("{src_ext} → {dst_ext} + {n_subs} sub(s) · Single-pass lossless")
                }
            } else if is_fa {
                format!("{dst_ext} + {n_subs} زیرنویس سافت‌ساب · کپی مستقیم بدون افت کیفیت")
            } else {
                format!("{dst_ext} + {n_subs} softsub(s) · Lossless stream copy")
            }
        } else if is_fa {
            if faststart {
                format!("{src_ext} → {dst_ext} · ریماکس بدون افت کیفیت (+faststart)")
            } else {
                format!("{src_ext} → {dst_ext} · ریماکس بدون افت کیفیت (-c copy)")
            }
        } else if faststart {
            format!("{src_ext} → {dst_ext} · Lossless remux (+faststart)")
        } else {
            format!("{src_ext} → {dst_ext} · Lossless remux (-c copy)")
        }
    }

    fn mark_dirty(&mut self) {
        self.project_dirty = true;
        self.autosave_pending = true;
    }

    /// Pushes a coalesced Undo checkpoint for keystroke text edits on `cue_id`
    /// (creates one undo entry per typing burst or cue switch, rather than per character).
    fn ensure_text_edit_checkpoint(&mut self, cue_id: u64) {
        let now = std::time::Instant::now();
        let need_cp = match self.text_edit_checkpoint_cue {
            Some((last_id, last_t)) => {
                last_id != cue_id
                    || now.duration_since(last_t) >= std::time::Duration::from_millis(1500)
            }
            None => true,
        };
        if need_cp {
            let ctrl = &mut self.ctrl;
            ctrl.history.checkpoint("Edit text", &ctrl.subtitle);
        }
        self.text_edit_checkpoint_cue = Some((cue_id, now));
    }

    /// Saves outgoing session snapshot, stops playback, and clears all transient per-document
    /// editor state before switching to or loading a new subtitle document.
    fn reset_document_transient_state(&mut self, pb: &PlaybackEngine) {
        self.save_active_project_snapshot(true);
        if self.is_playing {
            stop_playback_session(self, pb);
        }
        self.ctrl.history.clear();
        self.pending_style = None;
        self.raw_markup_mode = false;
        self.spotting_start_ms = None;
        self.browse_filter = 0;
        self.search_excluded_ids.clear();
        self.bulk_delete_selected_ids.clear();
        self.text_edit_checkpoint_cue = None;
        self.cached_sev_map.borrow_mut().clear();
    }

    fn compute_project_key(&self) -> String {
        if let Some(ref p) = self.disk_sub_path {
            return format!("sub:{}", p.to_string_lossy());
        }
        if self.video_is_online && !self.video_online_url.is_empty() {
            return if let Some(ref rp) = self.disk_ref_path {
                format!("url:{}#ref:{}", self.video_online_url, rp.to_string_lossy())
            } else {
                format!("url:{}", self.video_online_url)
            };
        }
        if let Some(ref vp) = self.video_path {
            let ref_suffix = self
                .disk_ref_path
                .as_ref()
                .map(|p| p.to_string_lossy())
                .unwrap_or_default();
            return format!(
                "vid:{}#m:{}#r:{}#rf:{}",
                vp.to_string_lossy(),
                self.selected_main_track,
                self.selected_ref_track,
                ref_suffix
            );
        }
        if let Some(ref rp) = self.disk_ref_path {
            return format!("ref:{}", rp.to_string_lossy());
        }
        format!("new:{}:{}", self.file_name, now_epoch_secs())
    }

    fn save_active_project_snapshot(&mut self, write_autosave_file: bool) {
        if self.file_name.is_empty() {
            return;
        }
        if self.active_project_id.is_empty() {
            self.active_project_id = self.compute_project_key();
        }
        let fmt_id = match self.project_format.trim().to_ascii_lowercase().as_str() {
            "ass" | "ssa" => "ass",
            "vtt" | "webvtt" => "vtt",
            _ => "srt",
        };
        let autosave_file = stable_autosave_filename_with_ext(&self.active_project_id, fmt_id);
        if write_autosave_file {
            let reg = FormatRegistry::with_builtins();
            if let Ok(bytes) = reg.save_bytes(&self.ctrl.subtitle, fmt_id, &SaveOptions::default()) {
                let dest = autosave_dir().join(&autosave_file);
                let tmp = autosave_dir().join(format!("{autosave_file}.tmp"));
                if std::fs::write(&tmp, &bytes).is_ok() {
                    if std::fs::rename(&tmp, &dest).is_err() {
                        let _ = std::fs::write(&dest, &bytes);
                        let _ = std::fs::remove_file(&tmp);
                    }
                } else {
                    let _ = std::fs::write(&dest, &bytes);
                }
            }
        }
        let cue_count = self.ctrl.subtitle.cues.len();
        let translated_count = self
            .ctrl
            .subtitle
            .cues
            .iter()
            .filter(|c| !c.text.trim().is_empty())
            .count();
        let last_cue_index = self
            .ctrl
            .subtitle
            .cues
            .iter()
            .position(|c| c.id == self.active_cue_id)
            .unwrap_or(0);
        let rec = RecentProject {
            id: self.active_project_id.clone(),
            name: self.file_name.clone(),
            format: self.project_format.to_ascii_uppercase(),
            sub_path: self
                .disk_sub_path
                .as_ref()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default(),
            ref_path: self
                .disk_ref_path
                .as_ref()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default(),
            video_path: if self.video_is_online {
                self.video_online_url.clone()
            } else {
                self.video_path
                    .as_ref()
                    .map(|p| p.to_string_lossy().to_string())
                    .unwrap_or_default()
            },
            autosave_file,
            embedded_main_track: self.selected_main_track,
            embedded_ref_track: self.selected_ref_track,
            cue_count,
            translated_count,
            last_cue_index,
            dirty: self.project_dirty,
            updated_epoch_secs: now_epoch_secs(),
        };
        upsert_recent_project(&mut self.recent_projects, rec, MAX_RECENT_PROJECTS);
        save_recent_projects(&self.recent_projects);
        self.autosave_pending = false;
    }

    fn record_recent_project(&mut self, name: &str, format: &str, _cue_count: usize) {
        self.file_name = name.to_string();
        self.project_format = format.to_ascii_uppercase();
        self.active_project_id = self.compute_project_key();
        self.project_dirty = false;
        self.save_active_project_snapshot(true);
    }

    fn record_recent_project_with_id(&mut self, name: &str, format: &str, id: String) {
        self.file_name = name.to_string();
        self.project_format = format.to_ascii_uppercase();
        self.active_project_id = id;
        self.project_dirty = false;
        self.save_active_project_snapshot(true);
    }
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x00000100000001B3);
    }
    hash
}

const TOAST_INFO: i32 = 0;
const TOAST_OK: i32 = 1;
const TOAST_WARN: i32 = 2;
const TOAST_ERR: i32 = 3;

static TOAST_SEQ: AtomicU64 = AtomicU64::new(0);

fn show_toast(ui: &AppWindow, text: impl AsRef<str>, kind: i32) {
    let seq = TOAST_SEQ.fetch_add(1, Ordering::SeqCst) + 1;
    ui.set_toast_text(SharedString::from(text.as_ref()));
    ui.set_toast_kind(kind);
    ui.set_toast_visible(true);
    let uw = ui.as_weak();
    let ms = if kind == TOAST_ERR { 2800 } else { 1900 };
    slint::Timer::single_shot(std::time::Duration::from_millis(ms), move || {
        if TOAST_SEQ.load(Ordering::SeqCst) == seq
            && let Some(u) = uw.upgrade()
        {
            u.set_toast_visible(false);
        }
    });
}

fn show_locked_toast(ui: &AppWindow, is_persian: bool) {
    show_toast(
        ui,
        if is_persian {
            "زمان‌بندی قفل است — ابتدا از منو باز کنید"
        } else {
            "Timing is locked — unlock from drawer first"
        },
        TOAST_WARN,
    );
}

fn severity_to_int(s: QcSeverity) -> i32 {
    match s {
        QcSeverity::Error => 3,
        QcSeverity::Warning => 2,
        QcSeverity::Info => 1,
    }
}

fn fmt_tc(ms: i64) -> String {
    let neg = ms < 0;
    let abs = ms.unsigned_abs();
    let h = abs / 3_600_000;
    let m = (abs % 3_600_000) / 60_000;
    let s = (abs % 60_000) / 1000;
    let frac = abs % 1000;
    format!("{}{h:02}:{m:02}:{s:02},{frac:03}", if neg { "-" } else { "" })
}

fn fmt_tc_short(ms: i64) -> String {
    let abs = ms.unsigned_abs();
    let h = abs / 3_600_000;
    let m = (abs % 3_600_000) / 60_000;
    let s = (abs % 60_000) / 1000;
    let rem_ms = abs % 1000;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}.{rem_ms:03}")
    } else {
        format!("{m:02}:{s:02}.{rem_ms:03}")
    }
}

fn fmt_ruler_label(ms: i64) -> String {
    let abs = ms.unsigned_abs();
    let h = abs / 3_600_000;
    let m = (abs % 3_600_000) / 60_000;
    let s = (abs % 60_000) / 1000;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

/// Single source of truth for the centered waveform viewport (`playhead_ms` is ALWAYS dead-center 0.5).
fn waveform_window(state: &UiState) -> (i64, i64, i64) {
    let span_ms = (14_000.0 / state.zoom.clamp(0.5, 8.0)) as i64;
    let start_ms = state.playhead_ms - span_ms / 2;
    let end_ms = start_ms + span_ms;
    (span_ms, start_ms, end_ms)
}

fn total_timeline_duration_ms(state: &UiState, span_ms: i64) -> i64 {
    let last_cue_ms = state
        .ctrl
        .subtitle
        .cues
        .last()
        .map(|c| c.end.as_millis_rounded())
        .unwrap_or(0);
    state
        .video_duration_ms
        .max(last_cue_ms)
        .max(span_ms)
        .max(60_000)
}

fn max_pan_playhead_ms(state: &UiState) -> i64 {
    let last_cue_ms = state
        .ctrl
        .subtitle
        .cues
        .last()
        .map(|c| c.end.as_millis_rounded())
        .unwrap_or(0);
    if state.video_duration_ms > 0 {
        state.video_duration_ms.max(last_cue_ms + 5_000)
    } else {
        (last_cue_ms + 30_000).max(60_000)
    }
}

struct VisibleCueSlot {
    id: u64,
    num: usize,
    start_ms: i64,
    end_ms: i64,
    lane: u8,
    in_overlap: bool,
}

/// Computes visible cues in `[start_ms, end_ms]` with exact per-cue overlap detection:
/// non-overlapping cues span full waveform height (`in_overlap == false`), while ONLY
/// cues that actually overlap another visible cue split locally into lane 0 (top) / lane 1 (bottom).
fn layout_visible_cues(state: &UiState, start_ms: i64, end_ms: i64) -> Vec<VisibleCueSlot> {
    let mut visible: Vec<VisibleCueSlot> = Vec::with_capacity(24);
    let mut lane0_end = i64::MIN;
    for (idx, c) in state.ctrl.subtitle.cues.iter().enumerate() {
        let cs = c.start.as_millis_rounded();
        let ce = c.end.as_millis_rounded();
        if ce < start_ms || cs > end_ms {
            continue;
        }
        let lane = if cs < lane0_end {
            1u8
        } else {
            lane0_end = lane0_end.max(ce);
            0u8
        };
        visible.push(VisibleCueSlot {
            id: c.id,
            num: idx + 1,
            start_ms: cs,
            end_ms: ce,
            lane,
            in_overlap: false,
        });
    }
    let vis_len = visible.len();
    for i in 0..vis_len {
        for j in (i + 1)..vis_len {
            if visible[i].start_ms < visible[j].end_ms && visible[j].start_ms < visible[i].end_ms {
                visible[i].in_overlap = true;
                visible[j].in_overlap = true;
            }
        }
    }
    visible
}

fn cue_slot_matches_y(slot: &VisibleCueSlot, ry: f32) -> bool {
    if !(0.0..=1.0).contains(&ry) {
        return false;
    }
    if !slot.in_overlap {
        true
    } else if slot.lane == 0 {
        ry < 0.5
    } else {
        ry >= 0.5
    }
}

/// Computes native vector time-ruler tick positions (`0..1` ratios) aligned with the centered waveform grid.
fn compute_ruler_ticks(state: &UiState) -> Vec<RulerTickData> {
    let (span_ms, start_ms, end_ms) = waveform_window(state);
    let major = if span_ms > 18_000 {
        5_000
    } else if span_ms > 7_000 {
        2_000
    } else {
        1_000
    };
    let minor = major / 4;
    let mut tick = (start_ms.max(0) / minor) * minor;
    let mut out = Vec::new();
    let mut last_label_ratio = -1.0f32;
    while tick <= end_ms {
        let ratio = (tick - start_ms) as f32 / span_ms as f32;
        if (0.0..=1.0).contains(&ratio) {
            let is_major = tick % major == 0;
            let show_label = is_major
                && tick >= 0
                && ratio - last_label_ratio >= 0.14
                && ratio <= 0.86;
            let label = if show_label {
                last_label_ratio = ratio;
                fmt_ruler_label(tick)
            } else {
                String::new()
            };
            out.push(RulerTickData {
                ratio,
                label: SharedString::from(label),
                is_major,
            });
        }
        tick += minor;
    }
    out
}

/// Subtitle Edit-inspired pure Rust viewport-culled waveform renderer:
/// - Studio-dark canvas with whisper-quiet 1s/5s vertical grid lines
/// - Auto-gained emerald-green Peak + RMS audio envelope
/// - Unmistakable cue boundaries: 2px dark gutter seam, subtle alternating parity tint,
///   distinct 2px Start/End edge bars with corner notches, 3px amber drag handles with grip tabs,
///   and native vector `#N` block labels (NO harsh full-width horizontal lines)
/// - Golden shot-change markers + bottom Speech VAD strip
#[optimize(speed)]
fn render_waveform_image(
    state: &UiState,
    sev_map: &BTreeMap<usize, QcSeverity>,
    width: u32,
    height: u32,
) -> (Image, Vec<WaveformBlockLabel>) {
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(width, height);
    let pixels = buf.make_mut_slice();
    let set_px = |px: &mut [Rgba8Pixel], x: i32, y: i32, r: u8, g: u8, b: u8| {
        if x >= 0 && y >= 0 && (x as u32) < width && (y as u32) < height {
            px[(y as u32 * width + x as u32) as usize] = Rgba8Pixel { r, g, b, a: 255 };
        }
    };
    let blend_px = |px: &mut [Rgba8Pixel], x: i32, y: i32, r: u8, g: u8, b: u8, alpha: u16| {
        if x >= 0 && y >= 0 && (x as u32) < width && (y as u32) < height {
            let idx = (y as u32 * width + x as u32) as usize;
            let dst = px[idx];
            let inv = 255 - alpha;
            px[idx] = Rgba8Pixel {
                r: ((r as u16 * alpha + dst.r as u16 * inv) / 255) as u8,
                g: ((g as u16 * alpha + dst.g as u16 * inv) / 255) as u8,
                b: ((b as u16 * alpha + dst.b as u16 * inv) / 255) as u8,
                a: 255,
            };
        }
    };

    // Studio-dark Subtitle Edit canvas (#0B0E12) — SIMD vectorized fill
    pixels.fill(Rgba8Pixel { r: 11, g: 14, b: 18, a: 255 });

    let (span_ms, start_ms, end_ms) = waveform_window(state);
    let ms_to_x =
        |ms: i64| -> i32 { (((ms - start_ms) as f64 / span_ms as f64) * width as f64) as i32 };

    // Resolution-independent pixel scale (1:1 native physical pixels up to 3.5x DPI)
    let scale = state.wf_pixel_scale.clamp(1.0, 3.5);
    let d1 = scale.round().max(1.0) as i32;
    let d2 = (2.0 * scale).round().max(2.0) as i32;
    let vad_h = (4.0 * scale).round().clamp(4.0, 10.0) as i32;
    let wave_top = (3.0 * scale).round().max(3.0) as i32;
    let wave_bot = (height as i32 - vad_h - d1 - 1).max(wave_top + 20);
    let wave_h = wave_bot - wave_top;
    let mid_y = wave_top + wave_h / 2;

    // 1. Subtle 1s / 2s / 5s vertical grid lines aligned with the native vector time ruler above
    let major = if span_ms > 18_000 {
        5_000
    } else if span_ms > 7_000 {
        2_000
    } else {
        1_000
    };
    let minor = major / 4;
    let mut tick = (start_ms.max(0) / minor) * minor;
    while tick <= end_ms {
        let tx = ms_to_x(tick);
        let is_major = tick % major == 0;
        if is_major || minor >= 500 {
            // Whisper-quiet 1px hairline grid so cue start/end boundaries always stand out unmistakably
            let (gr, gg, gb) = if is_major { (20, 26, 33) } else { (14, 18, 24) };
            for y in 0..wave_bot {
                set_px(pixels, tx, y, gr, gg, gb);
            }
        }
        tick += minor;
    }

    // 2. Dual-envelope HiDPI auto-gained Peak + RMS waveform with customizable studio color palette
    let (wf_base, wf_peak, wf_rms, wf_crest, wf_edge) = match state.settings.waveform_theme {
        WaveformTheme::Ocean => (
            (20u8, 40u8, 56u8),
            (24u8, 124u8, 186u8),
            (56u8, 189u8, 248u8),
            (186u8, 230u8, 253u8),
            (32u8, 86u8, 124u8),
        ),
        WaveformTheme::Amber => (
            (52u8, 38u8, 18u8),
            (180u8, 114u8, 22u8),
            (245u8, 184u8, 46u8),
            (253u8, 230u8, 138u8),
            (116u8, 78u8, 24u8),
        ),
        WaveformTheme::Accent => match state.settings.accent_color {
            AccentColor::Indigo => (
                (34u8, 30u8, 62u8),
                (106u8, 84u8, 225u8),
                (148u8, 134u8, 255u8),
                (206u8, 198u8, 255u8),
                (66u8, 56u8, 132u8),
            ),
            AccentColor::Cyan => (
                (20u8, 40u8, 56u8),
                (24u8, 124u8, 186u8),
                (56u8, 189u8, 248u8),
                (186u8, 230u8, 253u8),
                (32u8, 86u8, 124u8),
            ),
            AccentColor::Amber => (
                (52u8, 38u8, 18u8),
                (180u8, 114u8, 22u8),
                (245u8, 184u8, 46u8),
                (253u8, 230u8, 138u8),
                (116u8, 78u8, 24u8),
            ),
            AccentColor::Rose => (
                (56u8, 24u8, 34u8),
                (198u8, 56u8, 92u8),
                (251u8, 113u8, 133u8),
                (254u8, 205u8, 211u8),
                (128u8, 40u8, 64u8),
            ),
            AccentColor::Graphite => (
                (38u8, 40u8, 46u8),
                (118u8, 124u8, 136u8),
                (188u8, 194u8, 206u8),
                (236u8, 239u8, 244u8),
                (72u8, 76u8, 86u8),
            ),
            AccentColor::Emerald => (
                (26u8, 46u8, 38u8),
                (24u8, 152u8, 92u8),
                (56u8, 218u8, 154u8),
                (110u8, 231u8, 183u8),
                (32u8, 92u8, 72u8),
            ),
        },
        WaveformTheme::Emerald => (
            (26u8, 46u8, 38u8),
            (24u8, 152u8, 92u8),
            (56u8, 218u8, 154u8),
            (110u8, 231u8, 183u8),
            (32u8, 92u8, 72u8),
        ),
    };

    // Subtle horizontal zero-crossing baseline (starts cleanly at t = 00:00)
    let zero_x = ms_to_x(0).max(0);
    for x in zero_x..width as i32 {
        set_px(pixels, x, mid_y, wf_base.0, wf_base.1, wf_base.2);
    }
    if (start_ms..=end_ms).contains(&0) {
        let ox = ms_to_x(0);
        for y in 0..wave_bot {
            for dx in 0..d1 {
                set_px(pixels, ox + dx, y, 42, 50, 62);
            }
        }
    }

    // Shade outside loaded ±20s sliding window when streaming online & mark window boundaries
    let wf_origin_ms = if state.video_is_online {
        state.online_wf_start_ms
    } else {
        0
    };
    let wf_window_end_ms = if state.video_is_online {
        state.online_wf_end_ms
    } else {
        i64::MAX
    };
    if state.video_is_online && state.real_waveform.is_some() && wf_window_end_ms > wf_origin_ms {
        let bx1 = ms_to_x(wf_origin_ms).clamp(0, width as i32);
        let bx2 = ms_to_x(wf_window_end_ms).clamp(0, width as i32);
        for x in 0..bx1 {
            for y in wave_top..wave_bot {
                set_px(pixels, x, y, 7, 10, 13);
            }
        }
        for x in bx2..width as i32 {
            for y in wave_top..wave_bot {
                set_px(pixels, x, y, 7, 10, 13);
            }
        }
        for y in wave_top..wave_bot {
            for dx in 0..d1 {
                if bx1 > 0 && bx1 < width as i32 {
                    set_px(pixels, bx1 + dx, y, wf_edge.0, wf_edge.1, wf_edge.2);
                }
                if bx2 > 0 && bx2 < width as i32 {
                    set_px(pixels, bx2 - dx, y, wf_edge.0, wf_edge.1, wf_edge.2);
                }
            }
        }
    }

    if let Some(ref wf) = state.real_waveform
        && (!state.video_is_online || wf_window_end_ms > wf_origin_ms)
    {
        let vis_start_ms = start_ms.max(wf_origin_ms);
        let vis_end_ms = end_ms.min(wf_window_end_ms);
        let s_us = (vis_start_ms - wf_origin_ms).max(0) as u64 * 1000;
        let e_us = (vis_end_ms - wf_origin_ms).max(1) as u64 * 1000;
        let (bin_us, bins) = wf.slice_for_viewport(s_us, e_us, width as usize);
        if bin_us > 0 && !bins.is_empty() && vis_end_ms > vis_start_ms {
            // Stable global 99th-percentile track normalization (like Subtitle Edit):
            // silence stays truly flat & dialogue pops consistently with zero viewport gain pumping.
            let ref_peak = wf.global_reference_peak().max(28);
            let gain = (242.0 / ref_peak as f64).min(5.0);
            let base_idx = s_us / bin_us;
            let half_h = (wave_h as f64) * 0.45;
            let us_per_px = (span_ms as f64 * 1000.0) / (width.max(1) as f64);

            for x in 0..width as i32 {
                let abs_t0_ms = (start_ms as f64) + (x as f64) * (span_ms as f64 / width.max(1) as f64);
                let abs_t1_ms = abs_t0_ms + (span_ms as f64 / width.max(1) as f64);
                if abs_t1_ms <= wf_origin_ms as f64 || abs_t0_ms >= wf_window_end_ms as f64 {
                    continue;
                }
                let t0_us = (abs_t0_ms - wf_origin_ms as f64) * 1000.0;
                let t1_us = t0_us + us_per_px;
                if t1_us <= 0.0 {
                    continue;
                }
                let f0 = (t0_us.max(0.0) / bin_us as f64) - (base_idx as f64);
                let f1 = (t1_us.max(0.0) / bin_us as f64) - (base_idx as f64);
                if f1 < 0.0 {
                    continue;
                }
                let (pos_val, neg_val, rms_val) = if f1 - f0 >= 1.0 {
                    // Max-pool signed positive & negative peaks and average RMS across all bins in this physical pixel
                    let i0 = (f0.max(0.0).floor() as usize).min(bins.len() - 1);
                    let i1 = (f1.max(0.0).floor() as usize).min(bins.len() - 1).max(i0);
                    let mut p_max = 0u8;
                    let mut n_max = 0u8;
                    let mut r_sum = 0u32;
                    let count = (i1 - i0 + 1) as u32;
                    for b in &bins[i0..=i1] {
                        if b.pos_peak > p_max {
                            p_max = b.pos_peak;
                        }
                        if b.neg_peak > n_max {
                            n_max = b.neg_peak;
                        }
                        r_sum += b.rms as u32;
                    }
                    (p_max as f64, n_max as f64, (r_sum as f64) / (count as f64))
                } else {
                    // Deep zoom: smooth linear interpolation between adjacent 4ms bins
                    let pos = f0.max(0.0);
                    let i0 = pos.floor() as usize;
                    if i0 >= bins.len() {
                        continue;
                    }
                    let frac = pos - (i0 as f64);
                    let b0 = bins[i0];
                    let b1 = bins.get(i0 + 1).copied().unwrap_or(b0);
                    let p = (b0.pos_peak as f64) * (1.0 - frac) + (b1.pos_peak as f64) * frac;
                    let n = (b0.neg_peak as f64) * (1.0 - frac) + (b1.neg_peak as f64) * frac;
                    let r = (b0.rms as f64) * (1.0 - frac) + (b1.rms as f64) * frac;
                    (p, n, r)
                };

                let norm_pos = ((pos_val * gain) / 255.0).clamp(0.0, 1.0);
                let norm_neg = ((neg_val * gain) / 255.0).clamp(0.0, 1.0);
                let norm_peak = norm_pos.max(norm_neg);
                let norm_rms = ((rms_val * gain) / 255.0).clamp(0.0, norm_peak);

                let pos_f = norm_pos * half_h;
                let neg_f = norm_neg * half_h;
                let pos_i = pos_f.floor() as i32;
                let neg_i = neg_f.floor() as i32;
                let pos_aa = ((pos_f - pos_i as f64) * 255.0).round() as u16;
                let neg_aa = ((neg_f - neg_i as f64) * 255.0).round() as u16;
                let rms_pos = (norm_rms * half_h).min(pos_f).floor() as i32;
                let rms_neg = (norm_rms * half_h).min(neg_f).floor() as i32;

                if pos_i > 0 || neg_i > 0 {
                    // Outer signed Peak envelope
                    for y in (mid_y - pos_i)..=(mid_y + neg_i) {
                        set_px(pixels, x, y, wf_peak.0, wf_peak.1, wf_peak.2);
                    }
                    // Inner luminous RMS energy body
                    for y in (mid_y - rms_pos)..=(mid_y + rms_neg) {
                        set_px(pixels, x, y, wf_rms.0, wf_rms.1, wf_rms.2);
                    }
                    // Crisp anti-aliased sub-pixel peak crest highlights (zero jagged stair-steps)
                    if pos_i > 0 {
                        set_px(pixels, x, mid_y - pos_i, wf_crest.0, wf_crest.1, wf_crest.2);
                        if pos_aa > 16 {
                            blend_px(pixels, x, mid_y - pos_i - 1, wf_crest.0, wf_crest.1, wf_crest.2, pos_aa);
                        }
                    }
                    if neg_i > 0 {
                        set_px(pixels, x, mid_y + neg_i, wf_crest.0, wf_crest.1, wf_crest.2);
                        if neg_aa > 16 {
                            blend_px(pixels, x, mid_y + neg_i + 1, wf_crest.0, wf_crest.1, wf_crest.2, neg_aa);
                        }
                    }
                } else if pos_aa > 24 || neg_aa > 24 {
                    // Sub-pixel quiet-floor detail preserves subtle breath/whisper transients
                    let a = pos_aa.max(neg_aa);
                    blend_px(pixels, x, mid_y, wf_rms.0, wf_rms.1, wf_rms.2, a);
                }
            }
        }
    }

    // 3. Viewport-culled translucent Subtitle Edit cue blocks (O(visible cues), zero duplicate QC!)
    // Normal non-overlapping cues always span the FULL waveform height; ONLY cues that actually
    // overlap another visible cue split locally into top (lane 0) and bottom (lane 1) halves.
    let mut visible = layout_visible_cues(state, start_ms, end_ms);
    // Paint selected cue last so its amber borders stay cleanly above neighbors
    visible.sort_by_key(|b| b.id == state.active_cue_id);

    let mut block_labels: Vec<WaveformBlockLabel> = Vec::with_capacity(visible.len());
    let mut overlap_spans: Vec<(i32, i32)> = Vec::new();

    for blk in visible {
        let sev = sev_map.get(&blk.num).copied();
        let x1 = ms_to_x(blk.start_ms).max(0);
        let x2 = ms_to_x(blk.end_ms).min(width as i32 - 1);
        if x2 <= x1 + 1 {
            continue;
        }
        let is_sel = blk.id == state.active_cue_id;
        let (y1, y2) = if !blk.in_overlap {
            (wave_top + d1, wave_bot - d1)
        } else {
            overlap_spans.push((x1, x2));
            if blk.lane == 0 {
                (wave_top + d1, mid_y - d1)
            } else {
                (mid_y + d1, wave_bot - d1)
            }
        };

        // Crisp 1dp dark outer gutter slit separates touching/tightly-spaced consecutive cues cleanly
        let (gx1, gx2) = if x2 - x1 >= 6 * d1 {
            for y in y1..=y2 {
                for dx in 0..d1 {
                    set_px(pixels, x1 + dx, y, 7, 9, 12);
                    set_px(pixels, x2 - dx, y, 7, 9, 12);
                }
            }
            (x1 + d1, x2 - d1)
        } else {
            (x1, x2)
        };

        // Subtle alternating parity shade (cobalt vs indigo) makes adjacent cue boundaries pop effortlessly
        let is_odd = (blk.num & 1) == 1;
        let (fr, fg, fb, fa) = if is_sel {
            (251, 191, 36, 56) // Warm luminous amber overlay for active cue
        } else if sev == Some(QcSeverity::Error) {
            (229, 72, 77, 48)
        } else if sev == Some(QcSeverity::Warning) {
            (217, 164, 65, 42)
        } else if is_odd {
            (108, 102, 238, 42) // Subtle deep indigo-slate for odd cues
        } else {
            (48, 126, 236, 42) // Classic Subtitle Edit cool cobalt for even cues
        };

        // Distinct Start (brighter) vs End (slightly softer) vertical boundary colors
        let (sr, sg, sb, er, eg, eb) = if is_sel {
            (251, 191, 36, 251, 191, 36)
        } else if sev == Some(QcSeverity::Error) {
            (244, 104, 108, 210, 68, 72)
        } else if sev == Some(QcSeverity::Warning) {
            (238, 184, 78, 196, 146, 56)
        } else if is_odd {
            (165, 160, 255, 118, 114, 216)
        } else {
            (128, 198, 255, 86, 146, 218)
        };

        // Fast pre-clamped row-slice alpha blend (zero per-pixel bounds checks, zero division)
        let row_x1 = (gx1 + 1).clamp(0, width as i32) as usize;
        let row_x2 = gx2.clamp(0, width as i32) as usize;
        if row_x2 > row_x1 && height > 0 {
            let wy1 = y1.clamp(0, height as i32 - 1) as usize;
            let wy2 = y2.clamp(0, height as i32 - 1) as usize;
            let w_us = width as usize;
            let inv = 255u16 - fa;
            let sr_a = fr as u16 * fa + 128;
            let sg_a = fg as u16 * fa + 128;
            let sb_a = fb as u16 * fa + 128;
            for y in wy1..=wy2 {
                let row = &mut pixels[y * w_us + row_x1..y * w_us + row_x2];
                for dst in row.iter_mut() {
                    dst.r = ((sr_a + dst.r as u16 * inv) >> 8) as u8;
                    dst.g = ((sg_a + dst.g as u16 * inv) >> 8) as u8;
                    dst.b = ((sb_a + dst.b as u16 * inv) >> 8) as u8;
                }
            }
        }

        // Crisp HiDPI vertical Start & End boundary bars + 1dp corner bracket notches (no full horizontal lines)
        let notch_w = ((if is_sel { 7.0 } else { 5.0 }) * scale).round() as i32;
        let grip_half = ((12.0 * scale).round() as i32).min(((y2 - y1) / 4).max(4));
        let b_mid = (y1 + y2) / 2;
        let sel_bar = d2; // 2dp active handle
        let idle_bar = d1; // 1dp inactive edge
        for y in y1..=y2 {
            if is_sel {
                for dx in 0..sel_bar {
                    if gx1 + dx < gx2 {
                        set_px(pixels, gx1 + dx, y, sr, sg, sb);
                    }
                    if gx2 - dx > gx1 {
                        set_px(pixels, gx2 - dx, y, er, eg, eb);
                    }
                }
                // Tactile centered bright-gold grip tabs on active Start & End handles
                if (y - b_mid).abs() <= grip_half && gx2 - gx1 >= 10 * d1 {
                    for dx in 1..=(sel_bar + d1 / 2) {
                        if gx1 + dx < gx2 {
                            set_px(pixels, gx1 + dx, y, 254, 240, 138);
                        }
                        if gx2 - dx > gx1 {
                            set_px(pixels, gx2 - dx, y, 254, 240, 138);
                        }
                    }
                }
            } else {
                for dx in 0..idle_bar {
                    let al = if dx == 0 { 225 } else { 170 };
                    let ar = if dx == 0 { 195 } else { 140 };
                    if gx1 + dx < gx2 {
                        blend_px(pixels, gx1 + dx, y, sr, sg, sb, al);
                    }
                    if gx2 - dx > gx1 {
                        blend_px(pixels, gx2 - dx, y, er, eg, eb, ar);
                    }
                }
            }
        }

        // Crisp 1dp inward corner bracket ticks (┌ └ and ┐ ┘) define exact block corners without horizontal lines
        if gx2 - gx1 >= 8 * d1 {
            let l_end = (gx1 + notch_w).min(gx2 - 1);
            let r_start = (gx2 - notch_w).max(gx1 + 1);
            let a_l = if is_sel { 255 } else { 205 };
            let a_r = if is_sel { 255 } else { 180 };
            for dy in 0..d1 {
                for x in gx1..=l_end {
                    blend_px(pixels, x, y1 + dy, sr, sg, sb, a_l);
                    blend_px(pixels, x, y2 - dy, sr, sg, sb, a_l);
                }
                for x in r_start..=gx2 {
                    blend_px(pixels, x, y1 + dy, er, eg, eb, a_r);
                    blend_px(pixels, x, y2 - dy, er, eg, eb, a_r);
                }
            }
        }

        // Subtle centered 3-bar Move Grip at bottom-center of active cue (drag body to slide whole cue)
        if is_sel && !state.lock_timing && gx2 - gx1 >= 24 * d1 && y2 - y1 >= 18 * d1 {
            let cx = (gx1 + gx2) / 2;
            let bar_h = (5.0 * scale).round().max(4.0) as i32;
            let bar_y2 = y2 - 2 * d1;
            let bar_y1 = (bar_y2 - bar_h).max(y1 + 2 * d1);
            let step = (3.0 * scale).round().max(3.0) as i32;
            for offset in [-step, 0, step] {
                for dx in 0..d1 {
                    for y in bar_y1..=bar_y2 {
                        blend_px(pixels, cx + offset + dx, y, 254, 240, 138, 175);
                    }
                }
            }
        }

        // Record native vector cue number badge (#N) for clean crisp rendering above bitmap
        let w_ratio = (gx2 - gx1).max(0) as f32 / width as f32;
        if w_ratio >= 0.055 {
            block_labels.push(WaveformBlockLabel {
                x_ratio: gx1 as f32 / width as f32,
                w_ratio,
                label: SharedString::from(format!("#{}", blk.num)),
                is_selected: is_sel,
                lane: blk.lane as i32,
                two_lanes: blk.in_overlap,
            });
        }
    }

    // Crisp 1dp local horizontal lane separator ONLY across overlapping cue intervals
    for (ox1, ox2) in overlap_spans {
        for dy in 0..d1 {
            let ly = mid_y - d1 / 2 + dy;
            for x in ox1..=ox2 {
                set_px(pixels, x, ly, 7, 9, 12);
            }
        }
    }

    // 4. Shot-change vertical golden dashed lines
    if state.snap_cut {
        let dash = (4.0 * scale).round().max(3.0) as i32;
        for &sc in &state.shot_changes_ms {
            if sc >= start_ms && sc <= end_ms {
                let sx = ms_to_x(sc);
                for y in 0..wave_bot {
                    if (y / dash) % 2 == 0 {
                        set_px(pixels, sx, y, 217, 164, 65);
                    }
                }
            }
        }
    }

    // 5. Sleek 4dp Speech VAD indicator bar at the very bottom edge
    if state.snap_vad && !state.real_vad.is_empty() {
        let vad_y1 = (height as i32 - vad_h - 1).max(wave_bot);
        let vad_y2 = (height as i32 - 1).max(vad_y1 + 1);
        for seg in &state.real_vad {
            let sm = seg.start.as_millis_rounded();
            let em = seg.end.as_millis_rounded();
            if em < start_ms || sm > end_ms {
                continue;
            }
            let x1 = ms_to_x(sm).max(0);
            let x2 = ms_to_x(em).min(width as i32 - 1);
            if x2 > x1 {
                for x in x1..=x2 {
                    for y in vad_y1..vad_y2 {
                        set_px(pixels, x, y, 52, 211, 153);
                    }
                }
            }
        }
    }

    (Image::from_rgba8(buf), block_labels)
}

static FRAME_FETCHER: OnceLock<FrameFetcher> = OnceLock::new();
static STILL_FRAME_WIDTH: AtomicU32 = AtomicU32::new(800);

fn frame_fetcher() -> &'static FrameFetcher {
    FRAME_FETCHER.get_or_init(FrameFetcher::new)
}

fn spawn_video_frame_fetch(weak: Weak<AppWindow>, path: PathBuf, ts_ms: i64, w: u32, h: u32) {
    let target_w = STILL_FRAME_WIDTH.load(Ordering::Relaxed).clamp(480, 1280);
    frame_fetcher().request(path, ts_ms, target_w, w, h, move |raw| {
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(u) = weak.upgrade() {
                u.set_video_frame_image(raw_frame_to_image(&raw));
                u.set_has_video_frame(true);
            }
        });
    });
}

fn start_playback_session(
    s: &mut UiState,
    pb: &PlaybackEngine,
    vp: PathBuf,
    start_ms: i64,
    stop_at_ms: Option<i64>,
) {
    s.is_playing = true;
    s.play_origin_ms = start_ms.max(0);
    s.play_stop_at_ms = stop_at_ms;
    frame_fetcher().set_playing(true);
    pb.start(
        vp,
        s.play_origin_ms,
        s.video_w,
        s.video_h,
        s.playback_speed,
        s.settings.playback_quality,
    );
    s.play_timer.restart();
}

fn stop_playback_session(s: &mut UiState, pb: &PlaybackEngine) {
    s.is_playing = false;
    s.play_stop_at_ms = None;
    s.play_timer.stop();
    pb.stop();
    frame_fetcher().set_playing(false);
}

/// Magnetic snapping for waveform cue edge drags (center playhead, VAD speech boundaries, shot cuts, neighbor gap).
fn snap_drag_edge_ms(
    state: &UiState,
    raw_ms: i64,
    is_start: bool,
    span_ms: i64,
    active_idx: usize,
) -> i64 {
    let tol = ((span_ms as f64) * 0.022).clamp(55.0, 220.0) as i64;
    let mut best = raw_ms;
    let mut best_dist = tol + 1;

    // 1. Fixed center red playhead needle
    let d_ph = (raw_ms - state.playhead_ms).abs();
    if d_ph < best_dist {
        best_dist = d_ph;
        best = state.playhead_ms;
    }

    if state.snap_vad {
        for seg in &state.real_vad {
            let candidate = if is_start {
                seg.start.as_millis_rounded()
            } else {
                seg.end.as_millis_rounded()
            };
            let d = (raw_ms - candidate).abs();
            if d < best_dist {
                best_dist = d;
                best = candidate;
            }
        }
    }

    if state.snap_cut {
        for &sc in &state.shot_changes_ms {
            let d = (raw_ms - sc).abs();
            if d < best_dist {
                best_dist = d;
                best = sc;
            }
        }
    }

    let min_gap = state.ctrl.qc_profile.min_gap_ms.max(0);
    if is_start && active_idx > 0 {
        let neighbor = state.ctrl.subtitle.cues[active_idx - 1].end.as_millis_rounded() + min_gap;
        if (raw_ms - neighbor).abs() < best_dist {
            best = neighbor;
        }
    } else if !is_start && active_idx + 1 < state.ctrl.subtitle.cues.len() {
        let neighbor =
            (state.ctrl.subtitle.cues[active_idx + 1].start.as_millis_rounded() - min_gap).max(0);
        if (raw_ms - neighbor).abs() < best_dist {
            best = neighbor;
        }
    }

    best.max(0)
}

/// Magnetic snapping when dragging an entire cue block forward/backward (preserves exact cue duration).
fn snap_move_cue_ms(
    state: &UiState,
    raw_start_ms: i64,
    dur_ms: i64,
    span_ms: i64,
    active_idx: usize,
) -> i64 {
    let tol = ((span_ms as f64) * 0.022).clamp(55.0, 220.0) as i64;
    let raw_end_ms = raw_start_ms + dur_ms;
    let mut best_start = raw_start_ms;
    let mut best_dist = tol + 1;

    let mut consider = |candidate_start: i64, dist: i64| {
        if candidate_start >= 0 && dist < best_dist {
            best_dist = dist;
            best_start = candidate_start;
        }
    };

    // 1. Fixed center red playhead needle (snap either Start or End to center line)
    consider(state.playhead_ms, (raw_start_ms - state.playhead_ms).abs());
    consider(state.playhead_ms - dur_ms, (raw_end_ms - state.playhead_ms).abs());

    // 2. Speech VAD segment boundaries
    if state.snap_vad {
        for seg in &state.real_vad {
            let ss = seg.start.as_millis_rounded();
            let se = seg.end.as_millis_rounded();
            consider(ss, (raw_start_ms - ss).abs());
            consider(se - dur_ms, (raw_end_ms - se).abs());
        }
    }

    // 3. Shot-change cuts
    if state.snap_cut {
        for &sc in &state.shot_changes_ms {
            consider(sc, (raw_start_ms - sc).abs());
            consider(sc - dur_ms, (raw_end_ms - sc).abs());
        }
    }

    // 4. Neighbor cue boundaries + min_gap
    let min_gap = state.ctrl.qc_profile.min_gap_ms.max(0);
    if active_idx > 0 {
        let prev_end = state.ctrl.subtitle.cues[active_idx - 1].end.as_millis_rounded() + min_gap;
        consider(prev_end, (raw_start_ms - prev_end).abs());
    }
    if active_idx + 1 < state.ctrl.subtitle.cues.len() {
        let next_start = (state.ctrl.subtitle.cues[active_idx + 1].start.as_millis_rounded() - min_gap).max(0);
        consider(next_start - dur_ms, (raw_end_ms - next_start).abs());
    }

    best_start.max(0)
}

fn subcore_color_to_slint(c: subcore::model::Color) -> slint::Color {
    slint::Color::from_argb_u8(c.a, c.r, c.g, c.b)
}

fn find_aligned_ref_cue<'a>(
    cue: &subcore::model::Cue,
    ref_sub: &'a Subtitle,
) -> Option<&'a subcore::model::Cue> {
    let ts = cue.start.as_millis_rounded();
    let te = cue.end.as_millis_rounded();
    ref_sub
        .cues
        .iter()
        .filter(|rc| !is_ass_drawing_only_cue(&rc.text))
        .filter_map(|rc| {
            let rs = rc.start.as_millis_rounded();
            let re = rc.end.as_millis_rounded();
            let ov = (te.min(re) - ts.max(rs)).max(0);
            (ov > 0).then_some((ov, rc))
        })
        .max_by_key(|(ov, _)| *ov)
        .map(|(_, rc)| rc)
}

/// Clean human-readable placeholder shown in Cue Lists and Context Cards for pure ASS vector
/// drawing cues (`{\p1}m 22 0 l ...`), keeping raw Bezier coordinates intact in Raw `</>` mode.
fn format_drawing_cue_placeholder(scale: Option<u8>, persian: bool) -> String {
    let p = scale.unwrap_or(1);
    if persian {
        format!("◆ شکل برداری ASS (\\p{p})")
    } else {
        format!("◆ ASS Vector Drawing (\\p{p})")
    }
}

/// Compact telemetry label shown in the editor header when a pure ASS vector drawing cue is active.
fn format_drawing_cps_label(scale: Option<u8>, persian: bool) -> String {
    let p = scale.unwrap_or(1);
    if persian {
        format!("شکل برداری ASS (\\p{p})")
    } else {
        format!("ASS Vector (\\p{p})")
    }
}

/// Resolves BiDi direction and optimal font family for a bilingual reference subtitle string,
/// independently of the translated track's direction override so Hebrew/Arabic refs align RTL
/// and Chinese/Japanese/Korean/Hindi/Thai/English refs align LTR with native script fallback.
fn resolve_reference_display(raw_ref: &str) -> (String, bool) {
    let (visible, _) = strip_ass_drawing_segments(raw_ref);
    let clean = subcore::richtext::strip_tags(&visible)
        .replace("\\N", "\n")
        .replace("\\n", "\n");
    let is_rtl = detect_bidi_direction(&clean) == TextDirection::Rtl;
    let display = format_subtitle_display_bidi(&clean, is_rtl, false);
    (display, is_rtl)
}

fn resolve_reference_font<'a>(clean_ref: &str, settings: &'a AppSettings) -> &'a str {
    if contains_arabic_persian_script(clean_ref) {
        settings.sub_font_fa.as_str()
    } else {
        ""
    }
}

fn format_neighbor_cue_preview(
    cue: &subcore::model::Cue,
    state: &UiState,
    fallback_ref: Option<&str>,
) -> String {
    let player_preview = state.settings.rtl_player_punct_preview;
    if is_ass_drawing_only_cue(&cue.text) {
        let (_, scale) = strip_ass_drawing_segments(&cue.text);
        return format_drawing_cue_placeholder(scale, state.settings.ui_persian);
    }
    if !cue.text.trim().is_empty() {
        let (vis, _) = strip_ass_drawing_segments(&cue.text);
        let raw = subcore::richtext::strip_tags(&vis)
            .replace("\\N", " / ")
            .replace('\n', " / ");
        let rtl = state.settings.resolve_cue_rtl(&raw);
        format_subtitle_display_bidi(&raw, rtl, player_preview)
    } else if let Some(r) = fallback_ref {
        let (vis, _) = strip_ass_drawing_segments(r);
        let clean = subcore::richtext::strip_tags(&vis).replace('\n', " / ");
        let rtl = detect_bidi_direction(&clean) == TextDirection::Rtl;
        format_subtitle_display_bidi(&clean, rtl, false)
    } else {
        state
            .ref_sub
            .as_ref()
            .and_then(|r| find_aligned_ref_cue(cue, r))
            .map(|rc| {
                let (vis, _) = strip_ass_drawing_segments(&rc.text);
                let clean = subcore::richtext::strip_tags(&vis)
                    .replace("\\N", " / ")
                    .replace('\n', " / ");
                let rtl = detect_bidi_direction(&clean) == TextDirection::Rtl;
                format_subtitle_display_bidi(&clean, rtl, false)
            })
            .unwrap_or_default()
    }
}

fn resolve_active_envelope(state: &UiState, cue: &subcore::model::Cue) -> CueStyleEnvelope {
    let mut env = CueStyleEnvelope::extract(cue, &state.ctrl.subtitle);
    if cue.text.trim().is_empty() {
        if let Some((pid, ref pst)) = state.pending_style
            && pid == cue.id
        {
            env.style = pst.clone();
        } else if state.settings.auto_inherit_ref_style
            && let Some(ref ref_sub) = state.ref_sub
            && let Some(rc) = find_aligned_ref_cue(cue, ref_sub)
            && let Some(inherited) = extract_inheritable_ref_style(rc, ref_sub)
        {
            env.style = inherited;
        }
    }
    env
}

fn sync_styles_sheet_data(ui: &AppWindow, state: &UiState) {
    let sub = &state.ctrl.subtitle;
    let active_style_name = sub
        .cues
        .iter()
        .find(|c| c.id == state.active_cue_id)
        .and_then(|c| c.style.as_deref())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("Default");

    let mut default_fallback = subcore::model::StyleDef {
        name: "Default".to_string(),
        font_name: if state.settings.sub_font_fa.trim().is_empty() {
            "Vazirmatn".to_string()
        } else {
            state.settings.sub_font_fa.clone()
        },
        encoding: 178,
        ..subcore::model::StyleDef::default()
    };
    default_fallback.outline_x10 = 22;
    let styles_slice: &[subcore::model::StyleDef] = if sub.styles.is_empty() {
        std::slice::from_ref(&default_fallback)
    } else {
        &sub.styles
    };

    let is_light = state.settings.theme_mode == ThemeMode::SoftLight;
    let items: Vec<AssStyleItemData> = styles_slice
        .iter()
        .map(|st| AssStyleItemData {
            name: SharedString::from(st.name.as_str()),
            font_name: SharedString::from(st.font_name.as_str()),
            font_size: st.font_size,
            primary_color: subcore_color_to_slint(readable_ui_color_for_theme(
                st.primary_color,
                is_light,
            )),
            primary_hex: SharedString::from(st.primary_color.to_hex_rgb()),
            outline_color: subcore_color_to_slint(st.outline_color),
            outline_hex: SharedString::from(st.outline_color.to_hex_rgb()),
            bold: st.bold,
            italic: st.italic,
            underline: st.underline,
            opaque_box: st.border_style == 3,
            alignment: st.alignment as i32,
            align_label: SharedString::from(CueStyleEnvelope::format_align_label(st.alignment)),
            outline_px: (st.outline_x10 / 10).max(0),
            shadow_px: (st.shadow_x10 / 10).max(0),
            usage_count: count_cues_using_style(sub, &st.name) as i32,
            is_active: st.name.eq_ignore_ascii_case(active_style_name),
            is_default: st.name.eq_ignore_ascii_case("default"),
        })
        .collect();

    ui.set_ass_styles(ModelRc::new(VecModel::from(items)));
    ui.set_bulk_lyrics_count(count_bulk_matches(sub, BulkStylePattern::Lyrics) as i32);
    ui.set_bulk_signs_count(count_bulk_matches(sub, BulkStylePattern::Signs) as i32);
    ui.set_bulk_notes_count(count_bulk_matches(sub, BulkStylePattern::Parentheticals) as i32);
    ui.set_bulk_italic_count(count_bulk_matches(sub, BulkStylePattern::ItalicCues) as i32);
    ui.set_bulk_broken_tags_count(count_broken_tag_cues(sub) as i32);
    ui.set_has_ref_sub(state.ref_sub.is_some());
}

fn sync_active_style_props(
    ui: &AppWindow,
    state: &UiState,
    cue: &subcore::model::Cue,
    env: &CueStyleEnvelope,
) {
    let is_light = state.settings.theme_mode == ThemeMode::SoftLight;
    let base = resolve_base_style(cue, &state.ctrl.subtitle);
    let effective_color = env.style.color.or_else(|| {
        base.map(|b| b.primary_color)
            .filter(|c| !(c.r >= 248 && c.g >= 248 && c.b >= 248))
    });
    let has_color = effective_color.is_some();
    let ui_color = effective_color
        .map(|c| readable_ui_color_for_theme(c, is_light))
        .map(subcore_color_to_slint)
        .unwrap_or_else(|| {
            if is_light {
                slint::Color::from_rgb_u8(0x18, 0x1c, 0x24)
            } else {
                slint::Color::from_rgb_u8(0xed, 0xed, 0xed)
            }
        });
    let hex_str = effective_color.map(|c| c.to_hex_rgb()).unwrap_or_default();
    let align_val = env
        .style
        .alignment
        .or_else(|| base.map(|b| b.alignment))
        .unwrap_or(2);
    let effective_raw = state.raw_markup_mode || env.is_multi_span || env.is_drawing_only();

    ui.set_active_has_color(has_color);
    ui.set_active_color(ui_color);
    ui.set_active_color_hex(SharedString::from(hex_str));
    ui.set_active_is_italic(env.style.italic || base.is_some_and(|b| b.italic));
    ui.set_active_is_bold(env.style.bold || base.is_some_and(|b| b.bold));
    ui.set_active_is_underline(env.style.underline || base.is_some_and(|b| b.underline));
    ui.set_active_align(align_val as i32);
    ui.set_active_align_label(SharedString::from(CueStyleEnvelope::format_align_label(align_val)));
    ui.set_active_has_ass_fx(env.style.has_ass_fx());
    ui.set_active_ass_style_name(SharedString::from(
        env.style.ass_style_name.as_deref().unwrap_or(""),
    ));
    ui.set_active_is_multi_span(env.is_multi_span);
    ui.set_active_has_broken_tags(env.has_broken_tags);
    ui.set_active_raw_mode(effective_raw);
}

/// Builds visual Left-to-Right `OverlaySpanData` runs for a multi-span line, reproducing
/// either standard RTL or 99% LTR-paragraph media-player punctuation placement accurately.
fn build_multi_span_overlay_items(
    spans: &[sub_app_core::RichOverlaySpan],
    is_rtl: bool,
    player_preview: bool,
) -> Vec<OverlaySpanData> {
    let make_item = |text: String, sp: &sub_app_core::RichOverlaySpan| OverlaySpanData {
        text: SharedString::from(text),
        color: subcore_color_to_slint(sp.color),
        bold: sp.bold,
        italic: sp.italic,
        underline: sp.underline,
    };
    if !is_rtl {
        return spans
            .iter()
            .map(|sp| make_item(sp.text.clone(), sp))
            .collect();
    }
    if !player_preview {
        return spans
            .iter()
            .rev()
            .map(|sp| make_item(format_subtitle_display_bidi(&sp.text, true, false), sp))
            .collect();
    }
    // 99% Media-Player LTR-paragraph simulation on multi-span Persian lines:
    // Leading neutral punctuation stays on FAR LEFT; trailing neutral punctuation stays on FAR RIGHT;
    // inner RTL runs reverse visually between them.
    let mut left_visual: Vec<OverlaySpanData> = Vec::new();
    let mut middle: Vec<(String, &sub_app_core::RichOverlaySpan)> = Vec::new();
    let mut right_visual: Vec<OverlaySpanData> = Vec::new();

    // 1. Peel leading neutral spans / prefix
    let mut hit_core = false;
    for sp in spans {
        let clean = subcore::rtl::strip_bidi_controls(&sp.text);
        if !hit_core {
            let (lead, core, trail) = split_bidi_neutral_boundaries(&clean);
            if core.is_empty() {
                if !lead.is_empty() {
                    left_visual.push(make_item(lead.to_string(), sp));
                }
                continue;
            }
            hit_core = true;
            if !lead.is_empty() {
                left_visual.push(make_item(lead.to_string(), sp));
            }
            middle.push((format!("{core}{trail}"), sp));
        } else {
            middle.push((clean, sp));
        }
    }

    // 2. Peel trailing neutral spans / suffix from the end of `middle`
    while let Some((text, sp)) = middle.pop() {
        let (lead, core, trail) = split_bidi_neutral_boundaries(&text);
        if core.is_empty() {
            if !lead.is_empty() {
                right_visual.push(make_item(lead.to_string(), sp));
            }
            continue;
        }
        if !trail.is_empty() {
            right_visual.push(make_item(trail.to_string(), sp));
        }
        middle.push((format!("{lead}{core}"), sp));
        break;
    }
    right_visual.reverse();

    let mut out = Vec::with_capacity(left_visual.len() + middle.len() + right_visual.len());
    out.extend(left_visual);
    for (text, sp) in middle.into_iter().rev() {
        out.push(make_item(format_subtitle_display_bidi(&text, true, false), sp));
    }
    out.extend(right_visual);
    out
}

/// Updates an existing Slint `VecModel<T>` in-place so Slint reuses live widgets
/// instead of tearing down & recreating the entire repeater on every frame.
fn sync_vec_model_in_place<T: Clone + PartialEq + 'static>(
    existing: ModelRc<T>,
    items: Vec<T>,
    setter: impl FnOnce(ModelRc<T>),
) {
    use slint::Model;
    if let Some(vm) = existing.as_any().downcast_ref::<VecModel<T>>() {
        let old_len = vm.row_count();
        let new_len = items.len();
        let common = old_len.min(new_len);
        for (i, item) in items.iter().take(common).enumerate() {
            if vm.row_data(i).as_ref() != Some(item) {
                vm.set_row_data(i, item.clone());
            }
        }
        if new_len > old_len {
            for item in items.into_iter().skip(old_len) {
                vm.push(item);
            }
        } else if old_len > new_len {
            for i in (new_len..old_len).rev() {
                vm.remove(i);
            }
        }
    } else {
        setter(ModelRc::new(VecModel::from(items)));
    }
}

/// Syncs ONLY the decoupled rich multi-cue live video subtitle overlay at `state.playhead_ms`.
/// Uses a fast FNV-1a active-cue fingerprint so unchanged frames return in <1µs with zero widget churn.
fn sync_video_overlay(ui: &AppWindow, state: &UiState) {
    // Compute lightweight fingerprint of cues active at playhead_ms (avoids 60 FPS VecModel rebuilds)
    let mut sig: u64 = 0xcbf2_9ce4_8422_2325;
    let mix = |h: &mut u64, bytes: &[u8]| {
        for &b in bytes {
            *h ^= u64::from(b);
            *h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    mix(&mut sig, &[u8::from(state.settings.rtl_player_punct_preview)]);
    mix(&mut sig, &[u8::from(state.settings.show_ref_on_video)]);
    mix(&mut sig, &[u8::from(state.settings.ref_video_on_top)]);
    mix(&mut sig, &[state.settings.sub_dir_mode.to_int() as u8]);
    mix(&mut sig, &[u8::from(state.settings.ui_persian)]);
    mix(&mut sig, state.settings.sub_font_fa.as_bytes());
    mix(&mut sig, state.settings.sub_font_en.as_bytes());
    let ph = state.playhead_ms;
    let mut active_hits = 0u32;
    for c in &state.ctrl.subtitle.cues {
        let cs = c.start.as_millis_rounded();
        let ce = c.end.as_millis_rounded();
        if ph >= cs && (ph < ce || (ce == cs && ph == cs)) {
            active_hits += 1;
            mix(&mut sig, &c.id.to_le_bytes());
            mix(&mut sig, c.text.as_bytes());
            if let Some(ref st) = c.style {
                mix(&mut sig, st.as_bytes());
            }
        }
    }
    mix(&mut sig, &active_hits.to_le_bytes());
    if state.settings.show_ref_on_video
        && let Some(ref ref_sub) = state.ref_sub
    {
        let mut ref_hits = 0u32;
        for c in &ref_sub.cues {
            let cs = c.start.as_millis_rounded();
            let ce = c.end.as_millis_rounded();
            if ph >= cs && (ph < ce || (ce == cs && ph == cs)) {
                ref_hits += 1;
                mix(&mut sig, &c.id.to_le_bytes());
                mix(&mut sig, c.text.as_bytes());
                if let Some(ref st) = c.style {
                    mix(&mut sig, st.as_bytes());
                }
            }
        }
        mix(&mut sig, &ref_hits.to_le_bytes());
    }
    if sig == 0 {
        sig = 1;
    }
    if *state.last_overlay_sig.borrow() == sig {
        return;
    }
    *state.last_overlay_sig.borrow_mut() = sig;

    let ov = compute_rich_video_overlay_at(&state.ctrl.subtitle, state.playhead_ms);
    let player_preview = state.settings.rtl_player_punct_preview;
    let mut prim_top: Vec<OverlayCueData> = Vec::new();
    let mut prim_mid: Vec<OverlayCueData> = Vec::new();
    let mut prim_bot: Vec<OverlayCueData> = Vec::new();
    let mut pos_cues: Vec<OverlayCueData> = Vec::new();

    for rc in ov.cues {
        let font_family = state.settings.resolve_cue_font(&rc.plain_text);
        let lines: Vec<OverlayLineData> = rc
            .lines
            .iter()
            .filter(|ln| !ln.spans.is_empty())
            .map(|ln| {
                let first = &ln.spans[0];
                let line_plain = ln.plain_text();
                let line_is_rtl = state.settings.resolve_cue_rtl(&line_plain);
                let has_multi = ln.has_multi_spans();
                let span_items = if has_multi {
                    build_multi_span_overlay_items(&ln.spans, line_is_rtl, player_preview)
                } else {
                    Vec::new()
                };
                let display_line =
                    format_subtitle_display_bidi(&line_plain, line_is_rtl, player_preview);
                OverlayLineData {
                    text: SharedString::from(display_line),
                    color: subcore_color_to_slint(first.color),
                    bold: first.bold,
                    italic: first.italic,
                    underline: first.underline,
                    has_multi_spans: has_multi,
                    spans: ModelRc::new(VecModel::from(span_items)),
                }
            })
            .collect();

        let item = OverlayCueData {
            align_h: rc.align_h,
            align_v: rc.align_v,
            has_pos: rc.has_pos,
            pos_x: rc.pos_x_ratio,
            pos_y: rc.pos_y_ratio,
            font_family: SharedString::from(font_family),
            is_ref: false,
            lines: ModelRc::new(VecModel::from(lines)),
        };

        if rc.has_pos {
            pos_cues.push(item);
        } else {
            match rc.align_v {
                2 => prim_top.push(item),
                1 => prim_mid.push(item),
                _ => prim_bot.push(item),
            }
        }
    }

    let mut ref_top: Vec<OverlayCueData> = Vec::new();
    let mut ref_mid: Vec<OverlayCueData> = Vec::new();
    let mut ref_bot: Vec<OverlayCueData> = Vec::new();

    if state.settings.show_ref_on_video
        && let Some(ref ref_sub) = state.ref_sub
    {
        let ref_ov = compute_rich_video_overlay_at(ref_sub, state.playhead_ms);
        let ref_soft_tint = subcore::model::Color::rgb(0xDB, 0xEA, 0xFE);
        let tint_ref_color = |c: subcore::model::Color| {
            if c.r >= 248 && c.g >= 248 && c.b >= 248 {
                ref_soft_tint
            } else {
                c
            }
        };
        for rc in ref_ov.cues {
            let font_family = resolve_reference_font(&rc.plain_text, &state.settings);
            let lines: Vec<OverlayLineData> = rc
                .lines
                .iter()
                .filter(|ln| !ln.spans.is_empty())
                .map(|ln| {
                    let first = &ln.spans[0];
                    let line_plain = ln.plain_text();
                    let line_is_rtl = detect_bidi_direction(&line_plain) == TextDirection::Rtl;
                    let has_multi = ln.has_multi_spans();
                    let span_items = if has_multi {
                        let tinted: Vec<sub_app_core::RichOverlaySpan> = ln
                            .spans
                            .iter()
                            .map(|sp| sub_app_core::RichOverlaySpan {
                                text: sp.text.clone(),
                                color: tint_ref_color(sp.color),
                                bold: sp.bold,
                                italic: sp.italic,
                                underline: sp.underline,
                            })
                            .collect();
                        build_multi_span_overlay_items(&tinted, line_is_rtl, false)
                    } else {
                        Vec::new()
                    };
                    let display_line = format_subtitle_display_bidi(&line_plain, line_is_rtl, false);
                    OverlayLineData {
                        text: SharedString::from(display_line),
                        color: subcore_color_to_slint(tint_ref_color(first.color)),
                        bold: first.bold,
                        italic: first.italic,
                        underline: first.underline,
                        has_multi_spans: has_multi,
                        spans: ModelRc::new(VecModel::from(span_items)),
                    }
                })
                .collect();

            // Anchor reference cues into the vertical overlay stack (never colliding on top of `\pos` primary cues)
            let align_v = if rc.has_pos { 0 } else { rc.align_v };
            let align_h = if rc.has_pos { 1 } else { rc.align_h };
            let item = OverlayCueData {
                align_h,
                align_v,
                has_pos: false,
                pos_x: 0.5,
                pos_y: 0.9,
                font_family: SharedString::from(font_family),
                is_ref: true,
                lines: ModelRc::new(VecModel::from(lines)),
            };
            match align_v {
                2 => ref_top.push(item),
                1 => ref_mid.push(item),
                _ => ref_bot.push(item),
            }
        }
    }

    let merge_stack = |mut prim: Vec<OverlayCueData>, mut ref_c: Vec<OverlayCueData>| {
        if ref_c.is_empty() {
            return prim;
        }
        if state.settings.ref_video_on_top {
            ref_c.append(&mut prim);
            ref_c
        } else {
            prim.append(&mut ref_c);
            prim
        }
    };

    let top_cues = merge_stack(prim_top, ref_top);
    let mid_cues = merge_stack(prim_mid, ref_mid);
    let bot_cues = merge_stack(prim_bot, ref_bot);

    ui.set_overlay_top_cues(ModelRc::new(VecModel::from(top_cues)));
    ui.set_overlay_mid_cues(ModelRc::new(VecModel::from(mid_cues)));
    ui.set_overlay_bot_cues(ModelRc::new(VecModel::from(bot_cues)));
    ui.set_overlay_pos_cues(ModelRc::new(VecModel::from(pos_cues)));
    ui.set_overlay_overlap_count(ov.active_count as i32);
}

/// Ultra-fast 60 FPS waveform/timeline refresh (zero full QC, zero cue list rebuild, in-place VecModel reuse).
fn sync_waveform_fast(ui: &AppWindow, state: &UiState) {
    let (span_ms, _start_ms, _end_ms) = waveform_window(state);
    let total_dur_ms = total_timeline_duration_ms(state, span_ms);
    let scroll_ratio = (state.playhead_ms as f32 / total_dur_ms as f32).clamp(0.0, 1.0);
    let thumb_ratio = (span_ms as f32 / total_dur_ms as f32).clamp(0.05, 1.0);

    if let Some(cue) = state.ctrl.subtitle.cues.iter().find(|c| c.id == state.active_cue_id) {
        let s_tc = fmt_tc(cue.start.as_millis_rounded());
        let e_tc = fmt_tc(cue.end.as_millis_rounded());
        let dur_sec = (cue.end.as_millis_rounded() - cue.start.as_millis_rounded()).max(0) as f64 / 1000.0;
        ui.set_active_start_tc(SharedString::from(s_tc.as_str()));
        ui.set_active_end_tc(SharedString::from(e_tc.as_str()));
        ui.set_active_duration_label(SharedString::from(format!("{dur_sec:.2}s")));
        ui.set_active_tc_range(SharedString::from(format!("{s_tc} → {e_tc}")));
    }

    ui.set_zoom_label(SharedString::from(format!("{:.1}x", state.zoom)));
    ui.set_playhead_ratio(0.5);
    ui.set_waveform_scroll_ratio(scroll_ratio);
    ui.set_waveform_thumb_ratio(thumb_ratio);
    ui.set_playhead_tc(SharedString::from(fmt_tc_short(state.playhead_ms)));
    sync_vec_model_in_place(ui.get_ruler_ticks(), compute_ruler_ticks(state), |m| {
        ui.set_ruler_ticks(m);
    });
    let sev_guard = state.cached_sev_map.borrow();
    let (wf_img, wf_labels) =
        render_waveform_image(state, &sev_guard, state.wf_canvas_w, state.wf_canvas_h);
    ui.set_waveform_image(wf_img);
    sync_vec_model_in_place(ui.get_block_labels(), wf_labels, |m| {
        ui.set_block_labels(m);
    });
    sync_video_overlay(ui, state);
}

/// O(1) in-place patch of the active cue's row inside `VecModel<CueRowData>`
/// so typing and timing nudges reflect immediately in the virtualized table without rebuilding 2,000 rows.
fn sync_active_cue_row_in_place(ui: &AppWindow, state: &UiState) {
    use slint::Model;
    let active_id = state.active_cue_id;
    let Some((idx, cue)) = state
        .ctrl
        .subtitle
        .cues
        .iter()
        .enumerate()
        .find(|(_, c)| c.id == active_id)
    else {
        return;
    };
    let model = ui.get_cues();
    let Some(vec_model) = model.as_any().downcast_ref::<VecModel<CueRowData>>() else {
        return;
    };
    let target_i = active_id as i32;
    let Some(row_idx) = (0..vec_model.row_count())
        .find(|&i| vec_model.row_data(i).is_some_and(|r| r.id == target_i))
    else {
        return;
    };
    let Some(mut row) = vec_model.row_data(row_idx) else {
        return;
    };
    let prev = if idx > 0 {
        state.ctrl.subtitle.cues.get(idx - 1)
    } else {
        None
    };
    let tel = compute_cue_telemetry(cue, prev, &state.ctrl.qc_profile);
    let row_style = summarize_cue_row_style(cue, &state.ctrl.subtitle);
    let is_light = state.settings.theme_mode == ThemeMode::SoftLight;
    let (font_family, is_rtl, display_text, cps_text) = if row_style.is_drawing {
        (
            state.settings.resolve_ui_font(),
            state.settings.ui_persian,
            format_drawing_cue_placeholder(row_style.drawing_scale, state.settings.ui_persian),
            "Draw".to_string(),
        )
    } else {
        let ff = state.settings.resolve_cue_font(&row_style.clean_text);
        let rtl = state.settings.resolve_cue_rtl(&row_style.clean_text);
        let disp = format_subtitle_display_bidi(
            &row_style.multiline_text,
            rtl,
            state.settings.rtl_player_punct_preview,
        );
        (ff, rtl, disp, format!("{:.1}", tel.cps))
    };
    let row_color = row_style
        .display_color
        .map(|c| readable_ui_color_for_theme(c, is_light))
        .map(subcore_color_to_slint)
        .unwrap_or_else(|| {
            if is_light {
                slint::Color::from_rgb_u8(0x18, 0x1c, 0x24)
            } else {
                slint::Color::from_rgb_u8(0xed, 0xed, 0xed)
            }
        });
    row.start_tc = SharedString::from(fmt_tc(cue.start.as_millis_rounded()));
    row.end_tc = SharedString::from(fmt_tc(cue.end.as_millis_rounded()));
    row.dur_text = SharedString::from(format!(
        "{:.1}s",
        (cue.duration().as_millis_rounded().max(0) as f64) / 1000.0
    ));
    row.cps_text = SharedString::from(cps_text);
    row.text = SharedString::from(display_text);
    row.line_count = row_style.line_count as i32;
    row.font_family = SharedString::from(font_family);
    row.is_rtl = is_rtl;
    row.is_drawing = row_style.is_drawing;
    row.align = row_style.alignment as i32;
    row.has_color = !row_style.is_drawing && row_style.display_color.is_some();
    row.text_color = row_color;
    row.is_italic = row_style.italic || row_style.is_drawing;
    row.is_bold = !row_style.is_drawing && row_style.bold;
    row.is_underline = !row_style.is_drawing && row_style.underline;
    row.style_badge = SharedString::from(row_style.style_badge);
    row.has_broken_tags = row_style.has_broken_tags;
    vec_model.set_row_data(row_idx, row);
}

/// O(1) active cue switch (<1ms): flips `.selected` in-place on `VecModel<CueRowData>`,
/// refreshes active editor fields, prev/next preview, and waveform without rerunning QC or rebuilding the cue list.
fn sync_active_cue_fast(ui: &AppWindow, state: &UiState, prev_id: u64) {
    let matched_ref = sync_cues_model_selection(ui, prev_id, state.active_cue_id);
    ui.set_is_playing(state.is_playing);
    ui.set_can_undo(state.ctrl.history.can_undo());
    ui.set_can_redo(state.ctrl.history.can_redo());
    ui.set_has_unsaved_changes(state.project_dirty);

    let total_cues = state.ctrl.subtitle.cues.len();
    if let Some((idx, cue)) = state
        .ctrl
        .subtitle
        .cues
        .iter()
        .enumerate()
        .find(|(_, c)| c.id == state.active_cue_id)
    {
        let prev = if idx > 0 {
            state.ctrl.subtitle.cues.get(idx - 1)
        } else {
            None
        };
        let tel = compute_cue_telemetry(cue, prev, &state.ctrl.qc_profile);
        let sev = state
            .cached_sev_map
            .borrow()
            .get(&(idx + 1))
            .map(|&s| severity_to_int(s))
            .unwrap_or(0);
        let raw_ref = state
            .ref_sub
            .as_ref()
            .and_then(|r| find_aligned_ref_cue(cue, r))
            .map(|c| c.text.as_str())
            .unwrap_or("");
        let (ref_multi, ref_is_rtl) = resolve_reference_display(raw_ref);
        let ref_font_family = resolve_reference_font(&ref_multi, &state.settings);
        let ref_single = matched_ref
            .unwrap_or_else(|| SharedString::from(ref_multi.replace('\n', " / ")));
        let start_tc = fmt_tc(cue.start.as_millis_rounded());
        let end_tc = fmt_tc(cue.end.as_millis_rounded());
        let dur_sec =
            (cue.end.as_millis_rounded() - cue.start.as_millis_rounded()).max(0) as f64 / 1000.0;
        let env = resolve_active_envelope(state, cue);
        let is_drawing = env.is_drawing_only();
        let show_raw = state.raw_markup_mode || env.is_multi_span || is_drawing;
        let is_rtl = if is_drawing {
            false
        } else {
            state.settings.resolve_cue_rtl(&env.clean_text)
        };
        let player_preview = state.settings.rtl_player_punct_preview;
        sync_active_style_props(ui, state, cue, &env);
        ui.set_active_cue_id(cue.id as i32);
        ui.set_active_text(SharedString::from(if show_raw {
            cue.text.as_str()
        } else {
            env.clean_text.as_str()
        }));
        ui.set_active_preview_line(SharedString::from(if is_drawing {
            format_drawing_cue_placeholder(env.drawing_scale, state.settings.ui_persian)
        } else {
            format_subtitle_display_bidi(
                &env.clean_text.replace('\n', " / "),
                is_rtl,
                player_preview,
            )
        }));
        ui.set_active_player_preview(SharedString::from(if player_preview && !is_drawing {
            format_subtitle_display_bidi(&env.clean_text, is_rtl, true)
        } else {
            String::new()
        }));
        ui.set_active_ref(SharedString::from(ref_multi.as_str()));
        ui.set_active_ref_single_line(ref_single);
        ui.set_active_ref_font_family(SharedString::from(ref_font_family));
        ui.set_active_ref_is_rtl(ref_is_rtl);
        ui.set_active_font_family(SharedString::from(if is_drawing {
            ""
        } else {
            state.settings.resolve_cue_font(&env.clean_text)
        }));
        ui.set_active_is_rtl(is_rtl);
        ui.set_active_start_tc(SharedString::from(start_tc.as_str()));
        ui.set_active_end_tc(SharedString::from(end_tc.as_str()));
        ui.set_active_duration_label(SharedString::from(format!("{dur_sec:.2}s")));
        ui.set_active_tc_range(SharedString::from(format!("{start_tc} → {end_tc}")));
        ui.set_active_cue_index_label(SharedString::from(format!(
            "{} / {}",
            idx + 1,
            total_cues
        )));
        if let Some(p) = prev {
            ui.set_has_prev_cue(true);
            ui.set_prev_cue_label(SharedString::from(format!(
                "#{} · {}",
                idx,
                fmt_tc(p.start.as_millis_rounded())
            )));
            ui.set_prev_cue_text(SharedString::from(format_neighbor_cue_preview(
                p, state, None,
            )));
        } else {
            ui.set_has_prev_cue(false);
            ui.set_prev_cue_label(SharedString::from(""));
            ui.set_prev_cue_text(SharedString::from(""));
        }
        if let Some(n) = state.ctrl.subtitle.cues.get(idx + 1) {
            ui.set_has_next_cue(true);
            ui.set_next_cue_label(SharedString::from(format!(
                "#{} · {}",
                idx + 2,
                fmt_tc(n.start.as_millis_rounded())
            )));
            ui.set_next_cue_text(SharedString::from(format_neighbor_cue_preview(
                n, state, None,
            )));
        } else {
            ui.set_has_next_cue(false);
            ui.set_next_cue_label(SharedString::from(""));
            ui.set_next_cue_text(SharedString::from(""));
        }
        if is_drawing {
            ui.set_active_cps_label(SharedString::from(format_drawing_cps_label(
                env.drawing_scale,
                state.settings.ui_persian,
            )));
            ui.set_active_line_stats(SharedString::from(""));
            ui.set_active_line_over(false);
            ui.set_active_vu_percent(0.0);
            ui.set_active_severity(0);
        } else {
            let (line_stats, line_over) = compute_line_stats(
                &env.clean_text,
                state.ctrl.qc_profile.max_cpl,
                state.ctrl.qc_profile.max_lines,
                state.settings.ui_persian,
            );
            ui.set_active_cps_label(SharedString::from(format!(
                "CPS {:.1}/{:.0} · {}/{}",
                tel.cps,
                state.ctrl.qc_profile.max_cps,
                tel.max_cpl,
                state.ctrl.qc_profile.max_cpl
            )));
            ui.set_active_line_stats(SharedString::from(line_stats));
            ui.set_active_line_over(line_over);
            ui.set_active_vu_percent(tel.vu_percent);
            ui.set_active_severity(sev);
        }
    }
    sync_waveform_fast(ui, state);
}

/// Syncs ONLY the Desktop resizable/dockable pane properties in O(1) (never rebuilds cue lists).
fn sync_desktop_layout_props(ui: &AppWindow, state: &UiState) {
    let slots = AppSettings::sanitize_desktop_slots(state.settings.desktop_slots);
    ui.set_desktop_layout_mode(state.settings.desktop_layout_mode as i32);
    ui.set_desktop_slot_0(slots[0] as i32);
    ui.set_desktop_slot_1(slots[1] as i32);
    ui.set_desktop_slot_2(slots[2] as i32);
    ui.set_desktop_slot_3(slots[3] as i32);
    ui.set_desktop_top_split_x(state.settings.desktop_top_split_x as f32 / 1000.0);
    ui.set_desktop_bot_split_x(state.settings.desktop_bot_split_x as f32 / 1000.0);
    ui.set_desktop_split_y(state.settings.desktop_split_y as f32 / 1000.0);
    ui.set_desktop_inspector_width(state.settings.desktop_inspector_width as f32);
    ui.set_desktop_inspector_right(state.settings.desktop_inspector_right);
    ui.set_desktop_wide_on_top(state.settings.desktop_wide_on_top);
}

/// Ultra-fast O(1) keystroke sync for Translate / Desktop editor typing (never rebuilds cue list or waveform).
fn sync_active_text_fast(ui: &AppWindow, state: &UiState) {
    if let Some((idx, cue)) = state
        .ctrl
        .subtitle
        .cues
        .iter()
        .enumerate()
        .find(|(_, c)| c.id == state.active_cue_id)
    {
        let prev = if idx > 0 {
            state.ctrl.subtitle.cues.get(idx - 1)
        } else {
            None
        };
        let tel = compute_cue_telemetry(cue, prev, &state.ctrl.qc_profile);
        let env = resolve_active_envelope(state, cue);
        let is_drawing = env.is_drawing_only();
        sync_active_style_props(ui, state, cue, &env);
        let is_rtl = if is_drawing {
            false
        } else {
            state.settings.resolve_cue_rtl(&env.clean_text)
        };
        let player_preview = state.settings.rtl_player_punct_preview;
        ui.set_can_undo(state.ctrl.history.can_undo());
        ui.set_can_redo(state.ctrl.history.can_redo());
        ui.set_has_unsaved_changes(state.project_dirty);
        ui.set_active_preview_line(SharedString::from(if is_drawing {
            format_drawing_cue_placeholder(env.drawing_scale, state.settings.ui_persian)
        } else {
            format_subtitle_display_bidi(
                &env.clean_text.replace('\n', " / "),
                is_rtl,
                player_preview,
            )
        }));
        ui.set_active_player_preview(SharedString::from(if player_preview && !is_drawing {
            format_subtitle_display_bidi(&env.clean_text, is_rtl, true)
        } else {
            String::new()
        }));
        ui.set_active_font_family(SharedString::from(if is_drawing {
            ""
        } else {
            state.settings.resolve_cue_font(&env.clean_text)
        }));
        ui.set_active_is_rtl(is_rtl);
        if is_drawing {
            ui.set_active_cps_label(SharedString::from(format_drawing_cps_label(
                env.drawing_scale,
                state.settings.ui_persian,
            )));
            ui.set_active_line_stats(SharedString::from(""));
            ui.set_active_line_over(false);
            ui.set_active_vu_percent(0.0);
            ui.set_active_severity(0);
        } else {
            let (line_stats, line_over) = compute_line_stats(
                &env.clean_text,
                state.ctrl.qc_profile.max_cpl,
                state.ctrl.qc_profile.max_lines,
                state.settings.ui_persian,
            );
            let live_sev = if tel.cps > state.ctrl.qc_profile.max_cps * 1.15 || line_over {
                2
            } else {
                0
            };
            ui.set_active_cps_label(SharedString::from(format!(
                "CPS {:.1}/{:.0} · {}/{}",
                tel.cps,
                state.ctrl.qc_profile.max_cps,
                tel.max_cpl,
                state.ctrl.qc_profile.max_cpl
            )));
            ui.set_active_line_stats(SharedString::from(line_stats));
            ui.set_active_line_over(line_over);
            ui.set_active_vu_percent(tel.vu_percent);
            ui.set_active_severity(live_sev);
        }
    }
    sync_active_cue_row_in_place(ui, state);
    sync_video_overlay(ui, state);
}

/// O(1) in-place selection swap on the Browse/Desktop `VecModel` (zero list rebuild during playback/pan).
/// Returns the matched row's pre-aligned single-line reference text if visible in the model.
fn sync_cues_model_selection(ui: &AppWindow, old_id: u64, new_id: u64) -> Option<SharedString> {
    use slint::Model;
    let model = ui.get_cues();
    let vec_model = model.as_any().downcast_ref::<VecModel<CueRowData>>()?;
    let old_i = old_id as i32;
    let new_i = new_id as i32;
    let mut matched_ref = None;
    for i in 0..vec_model.row_count() {
        if let Some(mut row) = vec_model.row_data(i) {
            if row.id == old_i && row.selected {
                row.selected = false;
                vec_model.set_row_data(i, row);
            } else if row.id == new_i {
                matched_ref = Some(row.ref_text.clone());
                if !row.selected {
                    row.selected = true;
                    vec_model.set_row_data(i, row);
                }
            }
        }
    }
    matched_ref
}

/// Follows the waveform timeline during playback/panning when `settings.follow_timeline` is ON:
/// - Updates `active_cue_id`, O(1) Browse row highlight, Timing preview strip metadata, and Browse scroll.
/// - Never interrupts active cue-handle drags or active typing in Translate / Desktop editor.
fn follow_timeline_to_playhead(ui: &AppWindow, state: &mut UiState, scroll_list: bool) {
    if !state.settings.follow_timeline {
        return;
    }
    if matches!(
        state.waveform_drag,
        WaveformDragMode::MoveCue | WaveformDragMode::ResizeStart | WaveformDragMode::ResizeEnd
    ) {
        return;
    }
    let win_w_dp = ui.window().size().width as f32 / ui.window().scale_factor().max(1.0);
    let is_desktop = win_w_dp >= 840.0;
    if !is_desktop && state.mobile_tab == 1 {
        return;
    }
    if is_desktop
        && state
            .text_edit_checkpoint_cue
            .is_some_and(|(_, t)| t.elapsed() < std::time::Duration::from_secs(2))
    {
        return;
    }
    let now_ms = state.playhead_ms;
    let is_active_at = |c: &subcore::model::Cue| {
        let cs = c.start.as_millis_rounded();
        let ce = c.end.as_millis_rounded();
        now_ms >= cs && (now_ms < ce || (ce == cs && now_ms == cs))
    };
    let hit = state
        .ctrl
        .subtitle
        .cues
        .iter()
        .enumerate()
        .find(|(_, c)| is_active_at(c) && !is_ass_drawing_only_cue(&c.text))
        .or_else(|| {
            state
                .ctrl
                .subtitle
                .cues
                .iter()
                .enumerate()
                .find(|(_, c)| is_active_at(c))
        })
        .map(|(idx, c)| (idx, c.id));

    let Some((idx, hit_id)) = hit else {
        return;
    };
    if hit_id == state.active_cue_id {
        return;
    }

    let prev_id = state.active_cue_id;
    state.active_cue_id = hit_id;
    state.text_edit_checkpoint_cue = None;
    ui.set_active_cue_id(hit_id as i32);
    let matched_ref = sync_cues_model_selection(ui, prev_id, hit_id);

    // Refresh Timing strip & header metadata in O(1); on Desktop also keep active_text/ref in sync
    if let Some(cue) = state.ctrl.subtitle.cues.get(idx) {
        let prev = if idx > 0 { state.ctrl.subtitle.cues.get(idx - 1) } else { None };
        let tel = compute_cue_telemetry(cue, prev, &state.ctrl.qc_profile);
        let sev = state
            .cached_sev_map
            .borrow()
            .get(&(idx + 1))
            .map(|&s| severity_to_int(s))
            .unwrap_or(0);
        let start_tc = fmt_tc(cue.start.as_millis_rounded());
        let end_tc = fmt_tc(cue.end.as_millis_rounded());
        let dur_sec =
            (cue.end.as_millis_rounded() - cue.start.as_millis_rounded()).max(0) as f64 / 1000.0;
        let env = resolve_active_envelope(state, cue);
        let is_drawing = env.is_drawing_only();
        sync_active_style_props(ui, state, cue, &env);
        let raw_ref = state
            .ref_sub
            .as_ref()
            .and_then(|r| find_aligned_ref_cue(cue, r))
            .map(|c| c.text.as_str())
            .unwrap_or("");
        let (ref_multi, ref_is_rtl) = resolve_reference_display(raw_ref);
        let ref_font_family = resolve_reference_font(&ref_multi, &state.settings);
        let ref_single = matched_ref.unwrap_or_else(|| {
            SharedString::from(ref_multi.replace('\n', " / "))
        });
        let is_rtl = if is_drawing {
            false
        } else {
            state.settings.resolve_cue_rtl(&env.clean_text)
        };
        let player_preview = state.settings.rtl_player_punct_preview;
        if is_desktop {
            let show_raw = state.raw_markup_mode || env.is_multi_span || is_drawing;
            ui.set_active_text(SharedString::from(if show_raw {
                cue.text.as_str()
            } else {
                env.clean_text.as_str()
            }));
            ui.set_active_ref(SharedString::from(ref_multi.as_str()));
            if is_drawing {
                ui.set_active_line_stats(SharedString::from(""));
                ui.set_active_line_over(false);
                ui.set_active_vu_percent(0.0);
            } else {
                let (line_stats, line_over) = compute_line_stats(
                    &env.clean_text,
                    state.ctrl.qc_profile.max_cpl,
                    state.ctrl.qc_profile.max_lines,
                    state.settings.ui_persian,
                );
                ui.set_active_line_stats(SharedString::from(line_stats));
                ui.set_active_line_over(line_over);
                ui.set_active_vu_percent(tel.vu_percent);
            }
            if let Some(p) = prev {
                ui.set_has_prev_cue(true);
                ui.set_prev_cue_label(SharedString::from(format!(
                    "#{} · {}",
                    idx,
                    fmt_tc(p.start.as_millis_rounded())
                )));
                ui.set_prev_cue_text(SharedString::from(format_neighbor_cue_preview(
                    p, state, None,
                )));
            } else {
                ui.set_has_prev_cue(false);
                ui.set_prev_cue_label(SharedString::from(""));
                ui.set_prev_cue_text(SharedString::from(""));
            }
            if let Some(n) = state.ctrl.subtitle.cues.get(idx + 1) {
                ui.set_has_next_cue(true);
                ui.set_next_cue_label(SharedString::from(format!(
                    "#{} · {}",
                    idx + 2,
                    fmt_tc(n.start.as_millis_rounded())
                )));
                ui.set_next_cue_text(SharedString::from(format_neighbor_cue_preview(
                    n, state, None,
                )));
            } else {
                ui.set_has_next_cue(false);
                ui.set_next_cue_label(SharedString::from(""));
                ui.set_next_cue_text(SharedString::from(""));
            }
        }
        ui.set_active_preview_line(SharedString::from(if is_drawing {
            format_drawing_cue_placeholder(env.drawing_scale, state.settings.ui_persian)
        } else {
            format_subtitle_display_bidi(
                &env.clean_text.replace('\n', " / "),
                is_rtl,
                player_preview,
            )
        }));
        ui.set_active_player_preview(SharedString::from(if player_preview && !is_drawing {
            format_subtitle_display_bidi(&env.clean_text, is_rtl, true)
        } else {
            String::new()
        }));
        ui.set_active_ref_single_line(ref_single);
        ui.set_active_ref_font_family(SharedString::from(ref_font_family));
        ui.set_active_ref_is_rtl(ref_is_rtl);
        ui.set_active_font_family(SharedString::from(if is_drawing {
            ""
        } else {
            state.settings.resolve_cue_font(&env.clean_text)
        }));
        ui.set_active_is_rtl(is_rtl);
        ui.set_active_start_tc(SharedString::from(start_tc.as_str()));
        ui.set_active_end_tc(SharedString::from(end_tc.as_str()));
        ui.set_active_duration_label(SharedString::from(format!("{dur_sec:.2}s")));
        ui.set_active_tc_range(SharedString::from(format!("{start_tc} → {end_tc}")));
        ui.set_active_cue_index_label(SharedString::from(format!(
            "{} / {}",
            idx + 1,
            state.ctrl.subtitle.cues.len()
        )));
        if is_drawing {
            ui.set_active_cps_label(SharedString::from(format_drawing_cps_label(
                env.drawing_scale,
                state.settings.ui_persian,
            )));
            ui.set_active_severity(0);
        } else {
            ui.set_active_cps_label(SharedString::from(format!(
                "CPS {:.1}/{:.0} · {}/{}",
                tel.cps,
                state.ctrl.qc_profile.max_cps,
                tel.max_cpl,
                state.ctrl.qc_profile.max_cpl
            )));
            ui.set_active_severity(sev);
        }
    }

    if scroll_list {
        request_browse_scroll_to_active(ui, state);
    }
}

/// Schedules a post-layout scroll sync so newly remounted Browse `Flickable` instances always snap
/// to the active cue even when `changed height`/`changed content-height` has already settled.
fn schedule_browse_scroll_after_mount(uw: slint::Weak<AppWindow>, st: Rc<RefCell<UiState>>) {
    slint::Timer::single_shot(std::time::Duration::from_millis(24), move || {
        if let Some(u) = uw.upgrade() {
            let mut s = st.borrow_mut();
            if u.get_in_editor() && s.mobile_tab == 0 {
                request_browse_scroll_to_active(&u, &mut s);
            }
        }
    });
}

/// Scrolls the Browse & Desktop cue lists pixel-accurately to the selected cue row under the active filter.
fn request_browse_scroll_to_active(ui: &AppWindow, state: &mut UiState) {
    use slint::Model;
    let cues_model = ui.get_cues();
    let active_id = state.active_cue_id as i32;
    let is_modern = state.settings.ui_style == UiStyle::Modern;
    let mut found_row = -1i32;
    let mut y_px = if is_modern { 4.0f32 } else { 0.0f32 };
    let mut desktop_y_px = if is_modern { 8.0f32 } else { 0.0f32 };
    let scale = state.settings.ui_scale.factor();
    let density = state.settings.list_density;
    let row_gap = if is_modern {
        match density {
            ListDensity::Compact => 4.0f32,
            ListDensity::Balanced => 6.0f32,
            ListDensity::Comfortable => 8.0f32,
        }
    } else {
        0.0f32
    };
    for row_idx in 0..cues_model.row_count() {
        let Some(row) = cues_model.row_data(row_idx) else {
            continue;
        };
        if row.id == active_id {
            found_row = row_idx as i32;
            break;
        }
        let base_h = if is_modern {
            match (density, row.ref_text.is_empty()) {
                (ListDensity::Compact, true) => 56.0,
                (ListDensity::Compact, false) => 74.0,
                (ListDensity::Balanced, true) => 66.0,
                (ListDensity::Balanced, false) => 86.0,
                (ListDensity::Comfortable, true) => 78.0,
                (ListDensity::Comfortable, false) => 98.0,
            }
        } else {
            match (density, row.ref_text.is_empty()) {
                (ListDensity::Compact, true) => 54.0,
                (ListDensity::Compact, false) => 72.0,
                (ListDensity::Balanced, true) => 64.0,
                (ListDensity::Balanced, false) => 82.0,
                (ListDensity::Comfortable, true) => 74.0,
                (ListDensity::Comfortable, false) => 94.0,
            }
        };
        let desk_base_h = if is_modern {
            match (density, row.ref_text.is_empty()) {
                (ListDensity::Compact, true) => 52.0,
                (ListDensity::Compact, false) => 70.0,
                (ListDensity::Balanced, true) => 62.0,
                (ListDensity::Balanced, false) => 80.0,
                (ListDensity::Comfortable, true) => 74.0,
                (ListDensity::Comfortable, false) => 92.0,
            }
        } else {
            match (density, row.ref_text.is_empty()) {
                (ListDensity::Compact, true) => 50.0,
                (ListDensity::Compact, false) => 68.0,
                (ListDensity::Balanced, true) => 60.0,
                (ListDensity::Balanced, false) => 78.0,
                (ListDensity::Comfortable, true) => 70.0,
                (ListDensity::Comfortable, false) => 90.0,
            }
        };
        let extra_h = if row.line_count > 1 { 22.0 } else { 0.0 };
        y_px += (base_h + extra_h) * scale + row_gap;
        desktop_y_px += (desk_base_h + extra_h) * scale + row_gap;
    }
    if found_row >= 0 {
        state.browse_scroll_seq = state.browse_scroll_seq.wrapping_add(1);
        ui.set_browse_scroll_row(found_row);
        ui.set_browse_scroll_y(y_px);
        ui.set_desktop_browse_scroll_y(desktop_y_px);
        ui.set_browse_scroll_seq(state.browse_scroll_seq);
    }
}

/// Jumps directly to 0-based cue `target_idx`, syncing playhead, video frame, active filter, and Browse scroll.
fn jump_to_cue_index(
    ui: &AppWindow,
    state: &mut UiState,
    playback: &Rc<PlaybackEngine>,
    ui_weak: &Weak<AppWindow>,
    target_idx: usize,
) {
    let Some(cue) = state.ctrl.subtitle.cues.get(target_idx) else {
        return;
    };
    let cue_id = cue.id;
    let target_ms = cue.start.as_millis_rounded();
    let is_empty = cue.text.trim().is_empty();
    let has_qc = state.cached_sev_map.borrow().contains_key(&(target_idx + 1));

    // If the active Browse filter would hide the target cue, reset cleanly to "All"
    if (state.browse_filter == 1 && !is_empty) || (state.browse_filter == 2 && !has_qc) {
        state.browse_filter = 0;
    }

    state.active_cue_id = cue_id;
    state.playhead_ms = target_ms;
    state.text_edit_checkpoint_cue = None;

    if state.is_playing {
        if let Some(vp) = state.video_path.clone() {
            start_playback_session(state, playback, vp, target_ms, None);
        }
    } else if let Some(ref vp) = state.video_path {
        spawn_video_frame_fetch(ui_weak.clone(), vp.clone(), target_ms, state.video_w, state.video_h);
    }

    sync_to_window(ui, state);
    request_browse_scroll_to_active(ui, state);
    ui.set_goto_open(false);
    ui.set_goto_error(SharedString::from(""));
    ui.invoke_focus_root();

    let line_num = target_idx + 1;
    let msg = if state.settings.ui_persian {
        format!("پرش به خط #{line_num}")
    } else {
        format!("Jumped to line #{line_num}")
    };
    show_toast(ui, msg, 1);
}

fn map_dir_entries(items: Vec<DirEntryItem>) -> ModelRc<DirEntryData> {
    let rows: Vec<DirEntryData> = items
        .into_iter()
        .map(|e| DirEntryData {
            name: e.name.into(),
            full_path: e.full_path.into(),
            is_dir: e.is_dir,
            size_label: e.size_label.into(),
            parent_label: e.parent_label.into(),
            match_badge: e.match_badge.into(),
        })
        .collect();
    ModelRc::new(VecModel::from(rows))
}

fn format_browser_search_status(res: &FileSearchResult, is_persian: bool) -> String {
    let total = res.entries.len();
    if total == 0 {
        return if is_persian {
            "نتیجه‌ای پیدا نشد".to_string()
        } else {
            "No matches found".to_string()
        };
    }
    let cap_suffix = if res.truncated { "+" } else { "" };
    if res.similar_count > 0 && res.exact_count > 0 {
        if is_persian {
            format!("{} دقیق · {} مشابه{cap_suffix}", res.exact_count, res.similar_count)
        } else {
            format!("{} exact · {} similar{cap_suffix}", res.exact_count, res.similar_count)
        }
    } else if res.similar_count > 0 {
        if is_persian {
            format!("{} نتیجه مشابه{cap_suffix}", res.similar_count)
        } else {
            format!("{} similar{cap_suffix}", res.similar_count)
        }
    } else if is_persian {
        format!("{total}{cap_suffix} نتیجه")
    } else {
        format!("{total}{cap_suffix} found")
    }
}

fn truncate_txt_preview(full: &str) -> (String, bool) {
    const MAX_PREVIEW_CHARS: usize = 24_000;
    if full.chars().count() > MAX_PREVIEW_CHARS {
        let cut_byte = full
            .char_indices()
            .nth(MAX_PREVIEW_CHARS)
            .map(|(i, _)| i)
            .unwrap_or(full.len());
        (full[..cut_byte].to_string(), true)
    } else {
        (full.to_string(), false)
    }
}

fn refresh_export_txt_preview(ui: &AppWindow, state: &UiState) {
    if state.export_format_idx != 3 {
        return;
    }
    let full = format_subtitle_as_txt(
        &state.ctrl.subtitle,
        state.export_txt_include_timecodes,
        state.export_rtl_mode_idx,
    );
    let total_chars = full.chars().count();
    let cue_count = state.ctrl.subtitle.cues.len();
    let (preview, truncated) = truncate_txt_preview(&full);
    let stats = if state.settings.ui_persian {
        format!("{cue_count} خط · {total_chars} کاراکتر")
    } else {
        format!("{cue_count} cues · {total_chars} chars")
    };
    let is_rtl = state.settings.resolve_cue_rtl(&preview);
    ui.set_export_txt_include_timecodes(state.export_txt_include_timecodes);
    ui.set_export_txt_preview(SharedString::from(preview));
    ui.set_export_txt_stats(SharedString::from(stats));
    ui.set_export_txt_is_rtl(is_rtl);
    ui.set_export_txt_truncated(truncated);
}

fn refresh_txt_tool_ui(ui: &AppWindow, state: &UiState, sync_inputs: bool) {
    ui.set_txt_tool_source_name(SharedString::from(state.txt_tool_source_name.as_str()));
    ui.set_txt_tool_source_meta(SharedString::from(state.txt_tool_source_meta.as_str()));
    ui.set_txt_tool_has_project_sub(!state.ctrl.subtitle.cues.is_empty());
    ui.set_txt_tool_include_timecodes(state.txt_tool_include_timecodes);
    ui.set_txt_tool_output_folder(SharedString::from(
        state.txt_tool_output_folder.to_string_lossy().as_ref(),
    ));
    let Some(ref sub) = state.txt_tool_sub else {
        ui.set_txt_tool_total_cues(0);
        ui.set_txt_tool_chunk_chips(ModelRc::new(VecModel::from(Vec::<TxtRangeChipData>::new())));
        ui.set_txt_tool_preview(SharedString::from(""));
        ui.set_txt_tool_font_family(SharedString::from(""));
        ui.set_txt_tool_stats(SharedString::from(""));
        ui.set_txt_tool_truncated(false);
        return;
    };
    let (full, from, to, total) = format_subtitle_range_as_txt(
        sub,
        state.txt_tool_include_timecodes,
        0,
        state.txt_tool_range_from,
        state.txt_tool_range_to,
    );
    let total_chars = full.chars().count();
    let count = if total == 0 { 0 } else { to.saturating_sub(from) + 1 };
    let (preview, truncated) = truncate_txt_preview(&full);
    let stats = if state.settings.ui_persian {
        format!("{count} خط ({from}–{to} از {total}) · {total_chars} کاراکتر")
    } else {
        format!("{count} cues ({from}–{to} of {total}) · {total_chars} chars")
    };
    let mut chips = Vec::new();
    const CHUNK: usize = 200;
    let mut start = 1usize;
    while start <= total && chips.len() < 40 {
        let end = (start + CHUNK - 1).min(total);
        chips.push(TxtRangeChipData {
            label: SharedString::from(format!("{start}–{end}")),
            start: start as i32,
            end: end as i32,
            active: from == start && to == end,
        });
        start += CHUNK;
    }
    ui.set_txt_tool_total_cues(total as i32);
    if sync_inputs {
        ui.set_txt_tool_range_from(SharedString::from(state.txt_tool_range_from_str.as_str()));
        ui.set_txt_tool_range_to(SharedString::from(state.txt_tool_range_to_str.as_str()));
    }
    ui.set_txt_tool_chunk_chips(ModelRc::new(VecModel::from(chips)));
    ui.set_txt_tool_preview(SharedString::from(preview.as_str()));
    ui.set_txt_tool_font_family(SharedString::from(
        state.settings.resolve_cue_font(&preview),
    ));
    ui.set_txt_tool_stats(SharedString::from(stats));
    ui.set_txt_tool_is_rtl(state.settings.resolve_cue_rtl(&preview));
    ui.set_txt_tool_truncated(truncated);
}

fn parse_range_input(raw: &str, fallback: usize) -> usize {
    let mut digits = String::new();
    for ch in raw.chars() {
        let mapped = match ch {
            '۰'..='۹' => char::from(b'0' + (ch as u32 - '۰' as u32) as u8),
            '٠'..='٩' => char::from(b'0' + (ch as u32 - '٠' as u32) as u8),
            c if c.is_ascii_digit() => c,
            _ => continue,
        };
        digits.push(mapped);
    }
    digits.parse::<usize>().ok().filter(|&v| v > 0).unwrap_or(fallback)
}

fn browse_purpose_title(purpose: BrowsePurpose, is_fa: bool) -> &'static str {
    match purpose {
        BrowsePurpose::Video => {
            if is_fa { "انتخاب فایل فیلم" } else { "Select video file" }
        }
        BrowsePurpose::ReferenceSub => {
            if is_fa { "انتخاب زیرنویس اصلی / مرجع" } else { "Select original / reference subtitle" }
        }
        BrowsePurpose::TranslatedSub => {
            if is_fa { "انتخاب زیرنویس ترجمه‌شده" } else { "Select translated subtitle" }
        }
        BrowsePurpose::ExportFolder => {
            if is_fa { "انتخاب پوشه خروجی" } else { "Select destination folder" }
        }
        BrowsePurpose::VideoToolInputVideo => {
            if is_fa { "انتخاب ویدیو برای ابزار ویدیو" } else { "Select video for Video Tools" }
        }
        BrowsePurpose::VideoToolInputSub => {
            if is_fa { "انتخاب زیرنویس برای سافت‌ساب" } else { "Select subtitle for Softsub" }
        }
        BrowsePurpose::VideoToolOutputFolder => {
            if is_fa { "انتخاب پوشه ذخیره خروجی ویدیو" } else { "Select video output folder" }
        }
        BrowsePurpose::TxtToolInputSub => {
            if is_fa { "انتخاب زیرنویس برای تبدیل به TXT" } else { "Select subtitle to convert to TXT" }
        }
        BrowsePurpose::TxtToolOutputFolder => {
            if is_fa { "انتخاب پوشه ذخیره فایل TXT" } else { "Select TXT destination folder" }
        }
        BrowsePurpose::BatchInputSub => {
            if is_fa { "انتخاب فایل‌های زیرنویس برای تبدیل دسته‌ای" } else { "Select subtitle files for Batch Convert" }
        }
        BrowsePurpose::BatchInputFolder => {
            if is_fa { "انتخاب پوشه زیرنویس‌ها برای تبدیل دسته‌ای" } else { "Select subtitle folder for Batch Convert" }
        }
        BrowsePurpose::BatchOutputFolder => {
            if is_fa { "انتخاب پوشه خروجی تبدیل دسته‌ای" } else { "Select Batch Convert output folder" }
        }
    }
}

fn parse_i64_or(raw: &str, fallback: i64) -> i64 {
    let norm = normalize_numerals(raw);
    norm.trim().parse::<i64>().unwrap_or(fallback)
}

fn sync_fix_errors_ui(ui: &AppWindow, state: &UiState) {
    let is_fa = state.settings.ui_persian;
    let items: Vec<FixRuleItemData> = SE_FIX_RULES
        .iter()
        .enumerate()
        .map(|(i, def)| FixRuleItemData {
            index: i as i32,
            label: SharedString::from(if is_fa { def.fa_label } else { def.en_label }),
            enabled: state.fix_rule_flags.get(i).copied().unwrap_or(false),
        })
        .collect();
    ui.set_fix_rules(ModelRc::new(VecModel::from(items)));
    ui.set_fa_opt_letters(state.persian_cfg.normalize_letters);
    ui.set_fa_opt_prefixes(state.persian_cfg.fix_zwnj_prefixes);
    ui.set_fa_opt_joined_mi(state.persian_cfg.fix_joined_mi);
    ui.set_fa_opt_suffixes(state.persian_cfg.fix_zwnj_suffixes);
    ui.set_fa_opt_compounds(state.persian_cfg.fix_zwnj_compounds);
    ui.set_fa_opt_punct(state.persian_cfg.fix_punctuation);
    ui.set_fa_opt_spacing(state.persian_cfg.fix_spacing);
    ui.set_fa_opt_guillemets(state.persian_cfg.convert_quotes_to_guillemets);
    ui.set_fa_opt_kashida(state.persian_cfg.strip_kashida);
    ui.set_fa_opt_ezafe_mode(state.persian_cfg.ezafe_mode);
    ui.set_fa_opt_digit_mode(state.persian_cfg.digit_mode);
}

fn sync_fix_preview_ui(ui: &AppWindow, summary: &FixPreviewSummary) {
    ui.set_fix_preview_total(summary.total_changes as i32);
    let rows: Vec<FixPreviewItemData> = summary
        .rows
        .iter()
        .map(|r| FixPreviewItemData {
            cue_number: r.cue_number as i32,
            rule_label: SharedString::from(r.rule_label.as_str()),
            before: SharedString::from(r.before.as_str()),
            after: SharedString::from(r.after.as_str()),
        })
        .collect();
    ui.set_fix_preview_rows(ModelRc::new(VecModel::from(rows)));
}

fn sync_se_tools_stats_ui(ui: &AppWindow, state: &UiState) {
    let fmt_lbl = if state.project_format.is_empty() {
        "SRT"
    } else {
        state.project_format.as_str()
    };
    let enc_lbl = state.disk_sub_encoding.name();
    let st = compute_subtitle_stats(&state.ctrl.subtitle, &state.ctrl.qc_profile, fmt_lbl, enc_lbl);
    let fmt_sec = |ms: i64| format!("{:.2}s", (ms.max(0) as f64) / 1000.0);
    let fmt_span = |ms: i64| {
        let secs = (ms.max(0) / 1000) as u64;
        let h = secs / 3600;
        let m = (secs % 3600) / 60;
        let s = secs % 60;
        format!("{h:02}:{m:02}:{s:02}")
    };
    ui.set_sub_stats(SubtitleStatsData {
        total_cues: st.total_cues as i32,
        total_lines: st.total_lines as i32,
        total_words: st.total_words as i32,
        total_chars: st.total_chars as i32,
        empty_cues: st.empty_cues as i32,
        overlap_count: st.overlap_count as i32,
        avg_cps: SharedString::from(format!("{:.1}", st.avg_cps)),
        max_cps: SharedString::from(format!("{:.1}", st.max_cps)),
        avg_dur: SharedString::from(fmt_sec(st.avg_duration_ms)),
        min_dur: SharedString::from(fmt_sec(st.min_duration_ms)),
        max_dur: SharedString::from(fmt_sec(st.max_duration_ms)),
        total_span: SharedString::from(fmt_span(st.total_span_ms)),
        max_cpl: st.max_cpl as i32,
        qc_errors: st.qc_errors as i32,
        qc_warnings: st.qc_warnings as i32,
        ass_res: SharedString::from(st.ass_res_label),
        format_label: SharedString::from(st.format_label),
        encoding_label: SharedString::from(st.encoding_label),
    });
}

fn sync_batch_inputs_ui(ui: &AppWindow, state: &UiState) {
    let items: Vec<SharedString> = state
        .batch_inputs
        .iter()
        .map(|p| SharedString::from(p.to_string_lossy().as_ref()))
        .collect();
    ui.set_batch_inputs(ModelRc::new(VecModel::from(items)));
    ui.set_batch_output_dir(SharedString::from(
        state
            .batch_output_dir
            .as_ref()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default(),
    ));
}

fn refresh_browser_ui(ui: &AppWindow, state: &UiState) {
    let title = browse_purpose_title(state.browse_purpose, state.settings.ui_persian);
    ui.set_browser_title(SharedString::from(title));
    ui.set_browser_folder_mode(state.browse_purpose.is_folder_mode());
    ui.set_browser_dir(SharedString::from(state.browser_dir.to_string_lossy().as_ref()));
    ui.set_browser_search_query(SharedString::from(state.browser_search_query.as_str()));
    ui.set_browser_search_scope(state.browser_search_scope);

    let sc: Vec<ShortcutData> = quick_folders()
        .into_iter()
        .map(|(l, p)| ShortcutData {
            label: l.into(),
            path: p.to_string_lossy().to_string().into(),
        })
        .collect();
    ui.set_browser_shortcuts(ModelRc::new(VecModel::from(sc)));

    match list_directory(&state.browser_dir, state.browse_purpose) {
        Ok(items) => {
            ui.set_browser_entries(map_dir_entries(items));
            ui.set_browser_error(SharedString::from(""));
        }
        Err(err) => {
            ui.set_browser_entries(ModelRc::new(VecModel::from(Vec::<DirEntryData>::new())));
            ui.set_browser_error(SharedString::from(err));
        }
    }
}

fn refresh_search_ui(ui: &AppWindow, state: &UiState) {
    ui.set_search_use_regex(state.search_query.use_regex);
    ui.set_search_case_sensitive(state.search_query.case_sensitive);
    ui.set_search_whole_word(state.search_query.whole_word);
    ui.set_search_ignore_tags(state.search_query.ignore_tags);
    match state.ctrl.search_preview(&state.search_query) {
        Ok(report) => {
            let total_hit_cues = report.hits.len();
            let mut selected_hit_cues = 0usize;
            let mut selected_matches = 0usize;
            for h in &report.hits {
                if !state.search_excluded_ids.contains(&h.cue_id) {
                    selected_hit_cues += 1;
                    selected_matches += h.match_count;
                }
            }
            ui.set_search_is_error(false);
            ui.set_search_total_matches(report.total_matches as i32);
            ui.set_search_total_hit_cues(total_hit_cues as i32);
            ui.set_search_selected_hit_cues(selected_hit_cues as i32);
            ui.set_search_selected_matches(selected_matches as i32);
            let rows: Vec<SearchHitData> = report
                .hits
                .into_iter()
                .take(150)
                .map(|h| {
                    let has_diff = h.before_text != h.after_text;
                    let is_rtl = state.settings.resolve_cue_rtl(&h.before_text);
                    let font = state.settings.resolve_cue_font(&h.before_text);
                    let selected = !state.search_excluded_ids.contains(&h.cue_id);
                    SearchHitData {
                        cue_id: h.cue_id as i32,
                        cue_number: h.cue_number as i32,
                        start_tc: SharedString::from(fmt_tc(h.start_ms)),
                        before_text: SharedString::from(h.before_text.replace('\n', " / ")),
                        after_text: SharedString::from(h.after_text.replace('\n', " / ")),
                        has_diff,
                        is_rtl,
                        font_family: SharedString::from(font),
                        selected,
                    }
                })
                .collect();
            ui.set_search_hits(ModelRc::new(VecModel::from(rows)));
        }
        Err(err) => {
            ui.set_search_is_error(true);
            ui.set_search_total_matches(0);
            ui.set_search_total_hit_cues(0);
            ui.set_search_selected_hit_cues(0);
            ui.set_search_selected_matches(0);
            ui.set_search_status(SharedString::from(err));
            ui.set_search_hits(ModelRc::new(VecModel::from(Vec::<SearchHitData>::new())));
        }
    }
}

const BULK_DELETE_PAGE_SIZE: usize = 150;

fn parse_bulk_delete_range(
    from_raw: &str,
    to_raw: &str,
    total: usize,
    is_persian: bool,
) -> Result<(usize, usize), String> {
    if total == 0 {
        return Err(if is_persian {
            "خطی برای حذف وجود ندارد".to_string()
        } else {
            "No lines available to delete".to_string()
        });
    }
    let f_norm = normalize_numerals(from_raw);
    let t_norm = normalize_numerals(to_raw);
    let f_clean = f_norm.trim().trim_start_matches('#').trim();
    let t_clean = t_norm.trim().trim_start_matches('#').trim();
    if f_clean.is_empty() || t_clean.is_empty() {
        return Err(if is_persian {
            "شماره خط شروع و پایان را وارد کنید".to_string()
        } else {
            "Enter both start and end line numbers".to_string()
        });
    }
    let Ok(from) = f_clean.parse::<usize>() else {
        return Err(if is_persian {
            "شماره شروع معتبر نیست (فقط عدد وارد کنید)".to_string()
        } else {
            "Start line must be a valid number".to_string()
        });
    };
    let Ok(to) = t_clean.parse::<usize>() else {
        return Err(if is_persian {
            "شماره پایان معتبر نیست (فقط عدد وارد کنید)".to_string()
        } else {
            "End line must be a valid number".to_string()
        });
    };
    if from == 0 || to == 0 {
        return Err(if is_persian {
            "شماره خط از ۱ شروع می‌شود".to_string()
        } else {
            "Line numbers start at 1".to_string()
        });
    }
    if from > total || to > total {
        return Err(if is_persian {
            format!("شماره خط نمی‌تواند بیشتر از {total} باشد")
        } else {
            format!("Line number cannot exceed total cues ({total})")
        });
    }
    if from > to {
        return Err(if is_persian {
            "شماره شروع باید کمتر یا مساوی شماره پایان باشد".to_string()
        } else {
            "Start line must be less than or equal to end line".to_string()
        });
    }
    Ok((from, to))
}

fn bulk_delete_filtered_indices(state: &UiState) -> Vec<usize> {
    let raw_q = state.bulk_delete_filter.trim();
    let q_low = raw_q.to_lowercase();
    let q_num = normalize_numerals(raw_q)
        .trim()
        .trim_start_matches('#')
        .to_string();
    let has_filter = !q_low.is_empty();

    state
        .ctrl
        .subtitle
        .cues
        .iter()
        .enumerate()
        .filter(|(idx, cue)| {
            if state.bulk_delete_selected_only && !state.bulk_delete_selected_ids.contains(&cue.id)
            {
                return false;
            }
            if !has_filter {
                return true;
            }
            let num_str = (idx + 1).to_string();
            if !q_num.is_empty() && num_str.contains(&q_num) {
                return true;
            }
            let clean = subcore::richtext::strip_tags(&cue.text).to_lowercase();
            clean.contains(&q_low)
        })
        .map(|(idx, _)| idx)
        .collect()
}

fn refresh_bulk_delete_ui(ui: &AppWindow, state: &mut UiState) {
    let total = state.ctrl.subtitle.cues.len();
    let valid_ids: BTreeSet<u64> = state.ctrl.subtitle.cues.iter().map(|c| c.id).collect();
    state
        .bulk_delete_selected_ids
        .retain(|id| valid_ids.contains(id));

    let filtered = bulk_delete_filtered_indices(state);
    let filtered_count = filtered.len();
    let page_count = filtered_count.div_ceil(BULK_DELETE_PAGE_SIZE).max(1);
    if state.bulk_delete_page >= page_count {
        state.bulk_delete_page = page_count - 1;
    }

    let start_pos = state.bulk_delete_page * BULK_DELETE_PAGE_SIZE;
    let end_pos = (start_pos + BULK_DELETE_PAGE_SIZE).min(filtered_count);
    let player_preview = state.settings.rtl_player_punct_preview;
    let rows: Vec<DeleteCueRowData> = filtered[start_pos..end_pos]
        .iter()
        .filter_map(|&idx| {
            let cue = state.ctrl.subtitle.cues.get(idx)?;
            let (display, is_rtl, font) = if is_ass_drawing_only_cue(&cue.text) {
                let (_, sc) = strip_ass_drawing_segments(&cue.text);
                (
                    format_drawing_cue_placeholder(sc, state.settings.ui_persian),
                    state.settings.ui_persian,
                    state.settings.resolve_ui_font(),
                )
            } else {
                let (vis, _) = strip_ass_drawing_segments(&cue.text);
                let clean = subcore::richtext::strip_tags(&vis)
                    .replace("\\N", " / ")
                    .replace('\n', " / ");
                let rtl = state.settings.resolve_cue_rtl(&clean);
                let f = state.settings.resolve_cue_font(&clean);
                (format_subtitle_display_bidi(&clean, rtl, player_preview), rtl, f)
            };
            let tc = format!(
                "{} → {}",
                fmt_tc(cue.start.as_millis_rounded()),
                fmt_tc(cue.end.as_millis_rounded())
            );
            Some(DeleteCueRowData {
                id: cue.id as i32,
                number: (idx + 1) as i32,
                time_range: SharedString::from(tc),
                text: SharedString::from(display),
                is_rtl,
                font_family: SharedString::from(font),
                selected: state.bulk_delete_selected_ids.contains(&cue.id),
            })
        })
        .collect();

    let page_label = if filtered_count == 0 {
        String::new()
    } else if state.settings.ui_persian {
        format!(
            "{}–{} از {} (صفحه {}/{})",
            start_pos + 1,
            end_pos,
            filtered_count,
            state.bulk_delete_page + 1,
            page_count
        )
    } else {
        format!(
            "{}–{} of {} (Page {}/{})",
            start_pos + 1,
            end_pos,
            filtered_count,
            state.bulk_delete_page + 1,
            page_count
        )
    };

    ui.set_delete_cues_tab(state.bulk_delete_tab);
    ui.set_delete_cues_selected_count(state.bulk_delete_selected_ids.len() as i32);
    ui.set_delete_cues_filtered_count(filtered_count as i32);
    ui.set_delete_cues_selected_only(state.bulk_delete_selected_only);
    ui.set_delete_cues_page_index(state.bulk_delete_page as i32);
    ui.set_delete_cues_page_count(page_count as i32);
    ui.set_delete_cues_page_label(SharedString::from(page_label));
    ui.set_delete_cues_rows(ModelRc::new(VecModel::from(rows)));

    // Tab 1 live range verification
    match parse_bulk_delete_range(
        &state.bulk_delete_range_from_str,
        &state.bulk_delete_range_to_str,
        total,
        state.settings.ui_persian,
    ) {
        Ok((from, to)) => {
            let count = to - from + 1;
            let remaining = total.saturating_sub(count);
            ui.set_delete_cues_range_valid(true);
            ui.set_delete_cues_range_count(count as i32);
            ui.set_delete_cues_range_remaining(remaining as i32);
            ui.set_delete_cues_range_error(SharedString::from(""));

            if let Some(first_cue) = state.ctrl.subtitle.cues.get(from - 1) {
                let clean = subcore::richtext::strip_tags(&first_cue.text)
                    .replace("\\N", " / ")
                    .replace('\n', " / ");
                let is_rtl = state.settings.resolve_cue_rtl(&clean);
                let font = state.settings.resolve_cue_font(&clean);
                ui.set_delete_cues_range_first_meta(SharedString::from(format!(
                    "#{from} · {}",
                    fmt_tc(first_cue.start.as_millis_rounded())
                )));
                ui.set_delete_cues_range_first_text(SharedString::from(
                    format_subtitle_display_bidi(&clean, is_rtl, player_preview),
                ));
                ui.set_delete_cues_range_first_rtl(is_rtl);
                ui.set_delete_cues_range_first_font(SharedString::from(font));
            }
            if let Some(last_cue) = state.ctrl.subtitle.cues.get(to - 1) {
                let clean = subcore::richtext::strip_tags(&last_cue.text)
                    .replace("\\N", " / ")
                    .replace('\n', " / ");
                let is_rtl = state.settings.resolve_cue_rtl(&clean);
                let font = state.settings.resolve_cue_font(&clean);
                ui.set_delete_cues_range_last_meta(SharedString::from(format!(
                    "#{to} · {}",
                    fmt_tc(last_cue.start.as_millis_rounded())
                )));
                ui.set_delete_cues_range_last_text(SharedString::from(
                    format_subtitle_display_bidi(&clean, is_rtl, player_preview),
                ));
                ui.set_delete_cues_range_last_rtl(is_rtl);
                ui.set_delete_cues_range_last_font(SharedString::from(font));
            }
        }
        Err(msg) => {
            ui.set_delete_cues_range_valid(false);
            ui.set_delete_cues_range_count(0);
            ui.set_delete_cues_range_remaining(total as i32);
            ui.set_delete_cues_range_error(SharedString::from(msg));
            ui.set_delete_cues_range_first_meta(SharedString::from(""));
            ui.set_delete_cues_range_first_text(SharedString::from(""));
            ui.set_delete_cues_range_last_meta(SharedString::from(""));
            ui.set_delete_cues_range_last_text(SharedString::from(""));
        }
    }
}

fn compute_line_stats(plain: &str, max_cpl: usize, max_lines: usize, is_persian: bool) -> (String, bool) {
    let trimmed = plain.trim();
    if trimmed.is_empty() {
        let lbl = if is_persian {
            format!("سطر ۱: 0/{max_cpl}")
        } else {
            format!("L1: 0/{max_cpl}")
        };
        return (lbl, false);
    }
    let lines: Vec<&str> = plain.split('\n').collect();
    let mut over = lines.len() > max_lines;
    let mut parts = Vec::with_capacity(lines.len().min(3));
    for (i, line) in lines.iter().take(3).enumerate() {
        let count = line.chars().count();
        if count > max_cpl {
            over = true;
        }
        if is_persian {
            parts.push(format!("سطر {}: {count}/{max_cpl}", i + 1));
        } else {
            parts.push(format!("L{}: {count}/{max_cpl}", i + 1));
        }
    }
    if lines.len() > 3 {
        parts.push(if is_persian {
            format!("+{} سطر", lines.len() - 3)
        } else {
            format!("+{}L", lines.len() - 3)
        });
    }
    (parts.join(" · "), over)
}

fn sync_to_window(ui: &AppWindow, state: &UiState) {
    *state.last_overlay_sig.borrow_mut() = 0;
    sync_desktop_layout_props(ui, state);
    let qc = state.ctrl.run_qc();
    let mut sev_map: BTreeMap<usize, QcSeverity> = BTreeMap::new();
    for iss in qc.issues.iter().filter(|i| i.code != "qc.empty_cue") {
        sev_map
            .entry(iss.cue_number)
            .and_modify(|s| {
                if iss.severity > *s {
                    *s = iss.severity;
                }
            })
            .or_insert(iss.severity);
    }
    *state.cached_sev_map.borrow_mut() = sev_map.clone();

    let aligned_refs = state
        .ref_sub
        .as_ref()
        .map(|r| align_reference_texts(&state.ctrl.subtitle, r))
        .unwrap_or_default();

    let is_light = state.settings.theme_mode == ThemeMode::SoftLight;
    let rows: Vec<CueRowData> = state
        .ctrl
        .subtitle
        .cues
        .iter()
        .enumerate()
        .filter_map(|(idx, cue)| {
            let num = idx + 1;
            let is_untranslated = cue.text.trim().is_empty();
            let sev = sev_map.get(&num).map(|&s| severity_to_int(s)).unwrap_or(0);
            match state.browse_filter {
                1 if !is_untranslated => return None,
                2 if sev == 0 => return None,
                _ => {}
            }
            let prev = if idx > 0 { state.ctrl.subtitle.cues.get(idx - 1) } else { None };
            let tel = compute_cue_telemetry(cue, prev, &state.ctrl.qc_profile);
            let row_style = summarize_cue_row_style(cue, &state.ctrl.subtitle);
            let (font_family, is_rtl, display_text, cps_text) = if row_style.is_drawing {
                (
                    state.settings.resolve_ui_font(),
                    state.settings.ui_persian,
                    format_drawing_cue_placeholder(
                        row_style.drawing_scale,
                        state.settings.ui_persian,
                    ),
                    "Draw".to_string(),
                )
            } else {
                let ff = state.settings.resolve_cue_font(&row_style.clean_text);
                let rtl = state.settings.resolve_cue_rtl(&row_style.clean_text);
                let disp = format_subtitle_display_bidi(
                    &row_style.multiline_text,
                    rtl,
                    state.settings.rtl_player_punct_preview,
                );
                (ff, rtl, disp, format!("{:.1}", tel.cps))
            };
            let raw_ref = aligned_refs.get(idx).map(String::as_str).unwrap_or("");
            let (ref_multi, ref_is_rtl) = resolve_reference_display(raw_ref);
            let ref_font_family = resolve_reference_font(&ref_multi, &state.settings);
            let ref_txt = ref_multi.replace('\n', " / ");
            let row_color = row_style
                .display_color
                .map(|c| readable_ui_color_for_theme(c, is_light))
                .map(subcore_color_to_slint)
                .unwrap_or_else(|| {
                    if is_light {
                        slint::Color::from_rgb_u8(0x18, 0x1c, 0x24)
                    } else {
                        slint::Color::from_rgb_u8(0xed, 0xed, 0xed)
                    }
                });
            Some(CueRowData {
                id: cue.id as i32,
                number: num as i32,
                start_tc: SharedString::from(fmt_tc(cue.start.as_millis_rounded())),
                end_tc: SharedString::from(fmt_tc(cue.end.as_millis_rounded())),
                dur_text: SharedString::from(format!(
                    "{:.1}s",
                    (cue.duration().as_millis_rounded().max(0) as f64) / 1000.0
                )),
                cps_text: SharedString::from(cps_text),
                text: SharedString::from(display_text),
                line_count: row_style.line_count as i32,
                ref_text: SharedString::from(ref_txt),
                ref_font_family: SharedString::from(ref_font_family),
                ref_is_rtl,
                font_family: SharedString::from(font_family),
                is_rtl,
                is_drawing: row_style.is_drawing,
                severity: sev,
                selected: cue.id == state.active_cue_id,
                align: row_style.alignment as i32,
                has_color: !row_style.is_drawing && row_style.display_color.is_some(),
                text_color: row_color,
                is_italic: row_style.italic || row_style.is_drawing,
                is_bold: !row_style.is_drawing && row_style.bold,
                is_underline: !row_style.is_drawing && row_style.underline,
                style_badge: SharedString::from(row_style.style_badge),
                has_broken_tags: row_style.has_broken_tags,
            })
        })
        .collect();

    let fallback_online_name = if state.video_is_online && !state.video_online_url.is_empty() {
        extract_display_name(&state.video_online_url, None)
    } else {
        String::new()
    };
    ui.set_file_name(SharedString::from(if !state.file_name.is_empty() {
        state.file_name.as_str()
    } else if !fallback_online_name.is_empty() {
        fallback_online_name.as_str()
    } else {
        ""
    }));
    ui.set_file_meta(SharedString::from(state.file_meta.as_str()));
    let has_proj = !state.file_name.is_empty()
        || !state.ctrl.subtitle.cues.is_empty()
        || state.video_path.is_some()
        || state.video_is_online;
    ui.set_has_active_project(has_proj);
    ui.set_active_project_name(SharedString::from(if !state.file_name.is_empty() {
        state.file_name.as_str()
    } else if !fallback_online_name.is_empty() {
        fallback_online_name.as_str()
    } else {
        state
            .video_path
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|f| f.to_str())
            .unwrap_or("")
    }));
    ui.set_active_project_meta(SharedString::from(state.file_meta.as_str()));
    let total_cues = state.ctrl.subtitle.cues.len();
    let non_empty = state
        .ctrl
        .subtitle
        .cues
        .iter()
        .filter(|c| !c.text.trim().is_empty())
        .count();
    let untranslated = total_cues.saturating_sub(non_empty);
    let pct = (non_empty * 100).checked_div(total_cues).unwrap_or(0) as i32;
    ui.set_active_project_progress(pct);
    let now_ts = now_epoch_secs();
    let recent_rows: Vec<ProjectItemData> = state
        .recent_projects
        .iter()
        .map(|p| ProjectItemData {
            name: SharedString::from(p.name.as_str()),
            video_name: SharedString::from(p.video_display_name()),
            is_online: p.is_online_video(),
            format: SharedString::from(p.format.as_str()),
            cue_count: p.cue_count as i32,
            progress: p.progress_percent(),
            dirty: p.dirty,
            updated: SharedString::from(p.relative_updated_label(now_ts, state.settings.ui_persian)),
        })
        .collect();
    ui.set_projects(ModelRc::new(VecModel::from(recent_rows)));
    ui.set_selected_main_track(state.selected_main_track);
    ui.set_selected_ref_track(state.selected_ref_track);
    ui.set_shift_scope(state.shift_scope);
    ui.set_total_cue_count(total_cues as i32);
    ui.set_untranslated_count(untranslated as i32);
    ui.set_browse_filter(state.browse_filter);
    ui.set_cues(ModelRc::new(VecModel::from(rows)));
    let qc_items: Vec<QcIssueItemData> = qc
        .issues
        .iter()
        .filter(|iss| iss.code != "qc.empty_cue")
        .filter_map(|iss| {
            let cue = state.ctrl.subtitle.cues.get(iss.cue_number.saturating_sub(1))?;
            Some(QcIssueItemData {
                cue_id: cue.id as i32,
                cue_number: iss.cue_number as i32,
                start_tc: SharedString::from(fmt_tc(cue.start.as_millis_rounded())),
                severity: severity_to_int(iss.severity),
                message: SharedString::from(iss.message.as_str()),
            })
        })
        .collect();
    let real_issue_count = qc_items.len() as i32;
    ui.set_qc_issues(ModelRc::new(VecModel::from(qc_items)));
    ui.set_issue_count(real_issue_count);
    ui.set_can_undo(state.ctrl.history.can_undo());
    ui.set_can_redo(state.ctrl.history.can_redo());
    ui.set_lock_timing(state.lock_timing);
    ui.set_follow_timeline(state.settings.follow_timeline);
    ui.set_editor_auto_correct(state.settings.editor_auto_correct);
    ui.set_playback_quality(state.settings.playback_quality.to_int());
    ui.set_ui_style(state.settings.ui_style.to_int());
    ui.set_accent_preset(state.settings.accent_color.to_int());
    ui.set_theme_mode(state.settings.theme_mode.to_int());
    ui.set_corner_style(state.settings.corner_style.to_int());
    ui.set_ui_scale_preset(state.settings.ui_scale.to_int());
    ui.set_list_density(state.settings.list_density.to_int());
    ui.set_video_stage_size(state.settings.video_stage_size.to_int());
    ui.set_compact_wf_size(state.settings.compact_wf_size.to_int());
    ui.set_waveform_theme(state.settings.waveform_theme.to_int());
    ui.set_overlay_size_preset(state.settings.overlay_size.to_int());
    ui.set_overlay_font_scale(state.settings.overlay_size.factor());
    ui.set_overlay_bg_style(state.settings.overlay_bg_style.to_int());
    ui.set_nav_bar_top(state.settings.nav_bar_top);
    ui.set_waveform_above_video(state.settings.waveform_above_video);
    ui.set_swap_bar_sides(state.settings.swap_bar_sides);
    ui.set_ref_below_editor(state.settings.ref_below_editor);
    let tokens = ui.global::<Tokens>();
    tokens.set_is_modern(state.settings.ui_style == UiStyle::Modern);
    tokens.set_theme_mode(state.settings.theme_mode.to_int());
    tokens.set_accent_preset(state.settings.accent_color.to_int());
    tokens.set_corner_style(state.settings.corner_style.to_int());
    tokens.set_is_light(state.settings.theme_mode == ThemeMode::SoftLight);
    tokens.set_ui_scale(state.settings.ui_scale.factor());
    STILL_FRAME_WIDTH.store(
        state.settings.playback_quality.still_frame_width(),
        Ordering::Relaxed,
    );
    ui.set_inspector_open(state.inspector_open);
    ui.set_spotting_armed(state.spotting_start_ms.is_some());
    ui.set_mobile_tab(state.mobile_tab);
    ui.set_studio_preset(state.studio_preset);
    ui.set_is_persian(state.settings.ui_persian);
    ui.set_ui_font_family(SharedString::from(state.settings.resolve_ui_font()));
    ui.set_ui_font_fa_idx(AppSettings::index_of_fa_font(&state.settings.ui_font_fa));
    ui.set_ui_font_en_idx(AppSettings::index_of_en_font(&state.settings.ui_font_en));
    ui.set_sub_font_fa_idx(AppSettings::index_of_fa_font(&state.settings.sub_font_fa));
    ui.set_sub_font_en_idx(AppSettings::index_of_en_font(&state.settings.sub_font_en));
    ui.set_sub_dir_mode(state.settings.sub_dir_mode.to_int());
    ui.set_rtl_player_punct_preview(state.settings.rtl_player_punct_preview);
    ui.set_show_ref_on_video(state.settings.show_ref_on_video);
    ui.set_ref_video_on_top(state.settings.ref_video_on_top);
    ui.set_has_unsaved_changes(state.project_dirty);
    ui.set_has_disk_sub_path(state.disk_sub_path.is_some());
    if let Some(ref dp) = state.disk_sub_path {
        let fname = dp
            .file_name()
            .and_then(|f| f.to_str())
            .unwrap_or(state.file_name.as_str());
        let parent_disp = dp
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        let meta = format!(
            "{} · {}",
            format_id_from_path_or_hint(dp, &state.disk_sub_format).to_ascii_uppercase(),
            state.disk_sub_encoding.name()
        );
        ui.set_disk_sub_name(SharedString::from(fname));
        ui.set_disk_sub_path_display(SharedString::from(parent_disp));
        ui.set_disk_sub_meta(SharedString::from(meta));
    } else {
        ui.set_disk_sub_name(SharedString::from(""));
        ui.set_disk_sub_path_display(SharedString::from(""));
        ui.set_disk_sub_meta(SharedString::from(""));
    }
    ui.set_auto_check_updates(state.settings.auto_check_updates);
    ui.set_snap_cut(state.snap_cut);
    ui.set_snap_vad(state.snap_vad);
    ui.set_zoom_label(SharedString::from(format!("{:.1}x", state.zoom)));
    ui.set_export_format_idx(state.export_format_idx);
    ui.set_export_encoding_idx(state.export_encoding_idx);
    ui.set_export_rtl_mode_idx(state.export_rtl_mode_idx);
    ui.set_export_strip_styles(state.export_strip_styles);
    ui.set_export_txt_include_timecodes(state.export_txt_include_timecodes);
    ui.set_auto_inherit_ref_style(state.settings.auto_inherit_ref_style);
    if ui.get_styles_open() {
        sync_styles_sheet_data(ui, state);
    }
    ui.set_export_folder(SharedString::from(state.export_folder.to_string_lossy().as_ref()));
    ui.set_video_is_online(state.video_is_online);
    ui.set_video_online_seekable(state.video_online_seekable);
    ui.set_has_waveform(state.real_waveform.is_some());
    ui.set_online_wf_enabled(state.online_wf_enabled);
    ui.set_online_wf_loading(state.online_wf_loading);
    ui.set_online_connected(state.video_is_online && state.video_path.is_some());
    ui.set_online_connecting(state.video_online_connecting);
    ui.set_online_auth_required(state.online_auth_required);
    ui.set_online_auth_realm(SharedString::from(state.online_auth_realm.as_str()));
    ui.set_video_path(SharedString::from(if state.video_is_online {
        state.video_online_url.clone()
    } else {
        state
            .video_path
            .as_ref()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default()
    }));
    ui.set_ref_sub_path(SharedString::from(state.ref_sub_path.as_str()));
    ui.set_trans_sub_path(SharedString::from(state.trans_sub_path.as_str()));

    // Video Tools read-only display properties (user-edited TextInputs are synced explicitly on change)
    ui.set_vt_mode(state.vt_mode);
    ui.set_vt_video_path(SharedString::from(
        state
            .vt_video_path
            .as_ref()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default(),
    ));
    ui.set_vt_video_info(SharedString::from(
        state
            .vt_video_probe
            .as_ref()
            .map(|p| p.summary_label())
            .unwrap_or_default(),
    ));
    ui.set_vt_pipeline_summary(SharedString::from(state.vt_pipeline_summary()));
    ui.set_vt_has_project_video(state.video_path.is_some() && !state.video_is_online);
    ui.set_vt_has_project_sub(!state.ctrl.subtitle.cues.is_empty());
    let proj_sub_lbl = if !state.ctrl.subtitle.cues.is_empty() {
        let name = if state.file_name.is_empty() {
            "untitled.srt"
        } else {
            state.file_name.as_str()
        };
        format!("{name} · {} cues", state.ctrl.subtitle.cues.len())
    } else {
        String::new()
    };
    ui.set_vt_project_sub_label(SharedString::from(proj_sub_lbl));
    let sub_rows: Vec<AttachedSubData> = state
        .vt_sub_tracks
        .iter()
        .enumerate()
        .map(|(i, t)| AttachedSubData {
            index: i as i32,
            name: SharedString::from(t.name.as_str()),
            detail: SharedString::from(t.detail.as_str()),
            lang_idx: t.lang_idx,
            title: SharedString::from(t.title.as_str()),
            is_default: t.is_default,
            is_project: matches!(t.origin, QueuedSubOrigin::ActiveProject),
        })
        .collect();
    ui.set_vt_attached_subs(ModelRc::new(VecModel::from(sub_rows)));
    ui.set_vt_output_container(state.vt_output_container);
    ui.set_vt_keep_existing_subs(state.vt_keep_existing_subs);
    ui.set_vt_output_folder(SharedString::from(
        state.vt_output_folder.to_string_lossy().as_ref(),
    ));
    ui.set_audio_volume_pct(state.audio_volume_pct);
    ui.set_audio_muted(state.audio_muted);

    if let Some((idx, cue)) = state
        .ctrl
        .subtitle
        .cues
        .iter()
        .enumerate()
        .find(|(_, c)| c.id == state.active_cue_id)
    {
        let prev = if idx > 0 { state.ctrl.subtitle.cues.get(idx - 1) } else { None };
        let tel = compute_cue_telemetry(cue, prev, &state.ctrl.qc_profile);
        let sev = sev_map.get(&(idx + 1)).map(|&s| severity_to_int(s)).unwrap_or(0);
        let raw_ref = aligned_refs.get(idx).map(String::as_str).unwrap_or("");
        let (ref_txt, ref_is_rtl) = resolve_reference_display(raw_ref);
        let ref_font_family = resolve_reference_font(&ref_txt, &state.settings);
        let start_tc = fmt_tc(cue.start.as_millis_rounded());
        let end_tc = fmt_tc(cue.end.as_millis_rounded());
        let dur_sec = (cue.end.as_millis_rounded() - cue.start.as_millis_rounded()).max(0) as f64 / 1000.0;
        let env = resolve_active_envelope(state, cue);
        let is_drawing = env.is_drawing_only();
        let show_raw = state.raw_markup_mode || env.is_multi_span || is_drawing;
        let is_rtl = if is_drawing {
            false
        } else {
            state.settings.resolve_cue_rtl(&env.clean_text)
        };
        let player_preview = state.settings.rtl_player_punct_preview;
        sync_active_style_props(ui, state, cue, &env);
        ui.set_active_cue_id(cue.id as i32);
        ui.set_active_text(SharedString::from(if show_raw {
            cue.text.as_str()
        } else {
            env.clean_text.as_str()
        }));
        ui.set_active_preview_line(SharedString::from(if is_drawing {
            format_drawing_cue_placeholder(env.drawing_scale, state.settings.ui_persian)
        } else {
            format_subtitle_display_bidi(
                &env.clean_text.replace('\n', " / "),
                is_rtl,
                player_preview,
            )
        }));
        ui.set_active_player_preview(SharedString::from(if player_preview && !is_drawing {
            format_subtitle_display_bidi(&env.clean_text, is_rtl, true)
        } else {
            String::new()
        }));
        ui.set_active_ref(SharedString::from(ref_txt.as_str()));
        ui.set_active_ref_single_line(SharedString::from(ref_txt.replace('\n', " / ")));
        ui.set_active_ref_font_family(SharedString::from(ref_font_family));
        ui.set_active_ref_is_rtl(ref_is_rtl);
        ui.set_active_font_family(SharedString::from(if is_drawing {
            ""
        } else {
            state.settings.resolve_cue_font(&env.clean_text)
        }));
        ui.set_active_is_rtl(is_rtl);
        ui.set_active_start_tc(SharedString::from(start_tc.as_str()));
        ui.set_active_end_tc(SharedString::from(end_tc.as_str()));
        ui.set_active_duration_label(SharedString::from(format!("{dur_sec:.2}s")));
        ui.set_active_tc_range(SharedString::from(format!("{start_tc} → {end_tc}")));
        ui.set_active_cue_index_label(SharedString::from(format!(
            "{} / {}",
            idx + 1,
            total_cues
        )));
        if let Some(p) = prev {
            ui.set_has_prev_cue(true);
            ui.set_prev_cue_label(SharedString::from(format!(
                "#{} · {}",
                idx,
                fmt_tc(p.start.as_millis_rounded())
            )));
            let p_ref = aligned_refs.get(idx - 1).map(String::as_str);
            ui.set_prev_cue_text(SharedString::from(format_neighbor_cue_preview(
                p, state, p_ref,
            )));
        } else {
            ui.set_has_prev_cue(false);
            ui.set_prev_cue_label(SharedString::from(""));
            ui.set_prev_cue_text(SharedString::from(""));
        }
        if let Some(n) = state.ctrl.subtitle.cues.get(idx + 1) {
            ui.set_has_next_cue(true);
            ui.set_next_cue_label(SharedString::from(format!(
                "#{} · {}",
                idx + 2,
                fmt_tc(n.start.as_millis_rounded())
            )));
            let n_ref = aligned_refs.get(idx + 1).map(String::as_str);
            ui.set_next_cue_text(SharedString::from(format_neighbor_cue_preview(
                n, state, n_ref,
            )));
        } else {
            ui.set_has_next_cue(false);
            ui.set_next_cue_label(SharedString::from(""));
            ui.set_next_cue_text(SharedString::from(""));
        }
        if is_drawing {
            ui.set_active_cps_label(SharedString::from(format_drawing_cps_label(
                env.drawing_scale,
                state.settings.ui_persian,
            )));
            ui.set_active_line_stats(SharedString::from(""));
            ui.set_active_line_over(false);
            ui.set_active_vu_percent(0.0);
            ui.set_active_severity(0);
        } else {
            let (line_stats, line_over) = compute_line_stats(
                &env.clean_text,
                state.ctrl.qc_profile.max_cpl,
                state.ctrl.qc_profile.max_lines,
                state.settings.ui_persian,
            );
            ui.set_active_cps_label(SharedString::from(format!(
                "CPS {:.1}/{:.0} · {}/{}",
                tel.cps,
                state.ctrl.qc_profile.max_cps,
                tel.max_cpl,
                state.ctrl.qc_profile.max_cpl
            )));
            ui.set_active_line_stats(SharedString::from(line_stats));
            ui.set_active_line_over(line_over);
            ui.set_active_vu_percent(tel.vu_percent);
            ui.set_active_severity(sev);
        }
    } else {
        ui.set_active_cue_id(0);
        ui.set_active_text(SharedString::from(""));
        ui.set_active_preview_line(SharedString::from(""));
        ui.set_active_player_preview(SharedString::from(""));
        ui.set_active_ref(SharedString::from(""));
        ui.set_active_ref_single_line(SharedString::from(""));
        ui.set_active_ref_font_family(SharedString::from(""));
        ui.set_active_ref_is_rtl(false);
        ui.set_active_has_color(false);
        ui.set_active_color(if state.settings.theme_mode == ThemeMode::SoftLight {
            slint::Color::from_rgb_u8(0x18, 0x1c, 0x24)
        } else {
            slint::Color::from_rgb_u8(0xed, 0xed, 0xed)
        });
        ui.set_active_color_hex(SharedString::from(""));
        ui.set_active_is_italic(false);
        ui.set_active_is_bold(false);
        ui.set_active_is_underline(false);
        ui.set_active_align(2);
        ui.set_active_align_label(SharedString::from("\\an2"));
        ui.set_active_has_ass_fx(false);
        ui.set_active_ass_style_name(SharedString::from(""));
        ui.set_active_is_multi_span(false);
        ui.set_active_has_broken_tags(false);
        ui.set_active_raw_mode(state.raw_markup_mode);
        ui.set_active_start_tc(SharedString::from("00:00:00,000"));
        ui.set_active_end_tc(SharedString::from("00:00:00,000"));
        ui.set_active_duration_label(SharedString::from("0.00s"));
        ui.set_active_tc_range(SharedString::from("00:00:00,000 → 00:00:00,000"));
        ui.set_active_cue_index_label(SharedString::from("0 / 0"));
        ui.set_has_prev_cue(false);
        ui.set_has_next_cue(false);
        ui.set_prev_cue_label(SharedString::from(""));
        ui.set_prev_cue_text(SharedString::from(""));
        ui.set_next_cue_label(SharedString::from(""));
        ui.set_next_cue_text(SharedString::from(""));
        ui.set_active_cps_label(SharedString::from("CPS 0.0/17 · 0/42"));
        ui.set_active_line_stats(SharedString::from(if state.settings.ui_persian {
            "سطر ۱: 0/42"
        } else {
            "L1: 0/42"
        }));
        ui.set_active_line_over(false);
        ui.set_active_vu_percent(0.0);
        ui.set_active_severity(0);
    }

    let (span_ms, _start_ms, _end_ms) = waveform_window(state);
    let total_dur_ms = total_timeline_duration_ms(state, span_ms);
    let scroll_ratio = (state.playhead_ms as f32 / total_dur_ms as f32).clamp(0.0, 1.0);
    let thumb_ratio = (span_ms as f32 / total_dur_ms as f32).clamp(0.05, 1.0);
    ui.set_is_playing(state.is_playing);
    ui.set_playback_speed_label(SharedString::from(fmt_speed_label(state.playback_speed)));
    ui.set_playback_speed_idx(nearest_speed_index(state.playback_speed));
    ui.set_playhead_ratio(0.5);
    ui.set_waveform_scroll_ratio(scroll_ratio);
    ui.set_waveform_thumb_ratio(thumb_ratio);
    ui.set_playhead_tc(SharedString::from(fmt_tc_short(state.playhead_ms)));
    sync_vec_model_in_place(ui.get_ruler_ticks(), compute_ruler_ticks(state), |m| {
        ui.set_ruler_ticks(m);
    });
    let (wf_img, wf_labels) =
        render_waveform_image(state, &sev_map, state.wf_canvas_w, state.wf_canvas_h);
    ui.set_waveform_image(wf_img);
    sync_vec_model_in_place(ui.get_block_labels(), wf_labels, |m| {
        ui.set_block_labels(m);
    });
    sync_video_overlay(ui, state);
}

fn spawn_update_check(
    weak: Weak<AppWindow>,
    latest: Arc<Mutex<Option<ReleaseInfo>>>,
    url: String,
    token: String,
    is_persian: bool,
) {
    let _ = slint::invoke_from_event_loop({
        let weak = weak.clone();
        move || {
            if let Some(u) = weak.upgrade() {
                u.set_update_is_error(false);
                u.set_update_status(SharedString::from(if is_persian {
                    "در حال بررسی نسخه جدید..."
                } else {
                    "Checking for updates..."
                }));
            }
        }
    });

    std::thread::spawn(move || {
        let outcome = check_for_update_blocking(&url, &token);
        let _ = slint::invoke_from_event_loop(move || {
            let Some(u) = weak.upgrade() else {
                return;
            };
            match outcome {
                UpdateCheckOutcome::Available(info) => {
                    u.set_update_is_error(false);
                    u.set_update_available(true);
                    u.set_update_tag(SharedString::from(info.tag.as_str()));
                    u.set_update_notes(SharedString::from(info.notes.as_str()));
                    u.set_update_status(SharedString::from(format!(
                        "{} {}",
                        if is_persian { "نسخه جدید آماده است:" } else { "New version available:" },
                        info.tag
                    )));
                    if let Ok(mut slot) = latest.lock() {
                        *slot = Some(info);
                    }
                }
                UpdateCheckOutcome::UpToDate(tag) => {
                    u.set_update_is_error(false);
                    u.set_update_available(false);
                    u.set_update_status(SharedString::from(format!(
                        "{} ({tag})",
                        if is_persian { "برنامه به‌روز است" } else { "Up to date" }
                    )));
                }
                UpdateCheckOutcome::Failed(msg) => {
                    u.set_update_is_error(true);
                    u.set_update_available(false);
                    let display = if is_persian && msg.starts_with("Network error:") {
                        "خطای اتصال به سرور (لطفاً اینترنت یا فیلترشکن را بررسی کنید)".to_string()
                    } else {
                        msg
                    };
                    u.set_update_status(SharedString::from(display));
                }
            }
        });
    });
}

type SharedWaveform = Arc<Mutex<Option<(u64, WaveformMipmap, Vec<VadSegment>, bool)>>>;
type SharedOnlineWaveform =
    Arc<Mutex<Option<(u64, i64, i64, Result<(WaveformMipmap, Vec<VadSegment>), String>)>>>;
type SharedRecentHydration = Arc<Mutex<Option<(String, Option<VideoProbe>, Option<Subtitle>)>>>;

fn spawn_online_waveform_window(
    path: PathBuf,
    start_ms: i64,
    duration_ms: i64,
    slot: SharedOnlineWaveform,
    wf_gen: Arc<AtomicU64>,
) {
    let my_gen = wf_gen.fetch_add(1, Ordering::SeqCst) + 1;
    let w_end = start_ms + duration_ms;
    std::thread::spawn(move || {
        let res = extract_audio_waveform_window(&path, start_ms, duration_ms, &wf_gen, my_gen);
        if wf_gen.load(Ordering::SeqCst) == my_gen
            && let Ok(mut guard) = slot.lock()
        {
            *guard = Some((my_gen, start_ms, w_end, res));
        }
    });
}
type SharedBrowserSearch = Arc<Mutex<Option<(u64, FileSearchResult)>>>;

type SharedOnlineConnect = Arc<
    Mutex<Option<(u64, Result<(ResolvedOnlineMedia, Option<VideoProbe>, bool), OnlineErrorKind>)>>,
>;

fn spawn_online_connect_job(
    raw_url: String,
    headers: OnlineStreamHeaders,
    quality: PlaybackQuality,
    from_recent: bool,
    slot: SharedOnlineConnect,
    gen_counter: Arc<AtomicU64>,
) {
    let my_gen = gen_counter.fetch_add(1, Ordering::SeqCst) + 1;
    std::thread::spawn(move || {
        let outcome = OnlineStreamProxy::global()
            .map_err(OnlineErrorKind::Network)
            .and_then(|proxy| proxy.open_url(&raw_url, headers, quality))
            .map(|resolved| {
                let probe_opt = probe_video(&PathBuf::from(&resolved.proxy_url)).ok();
                (resolved, probe_opt, from_recent)
            });
        if gen_counter.load(Ordering::SeqCst) == my_gen
            && let Ok(mut guard) = slot.lock()
        {
            *guard = Some((my_gen, outcome));
        }
    });
}

fn spawn_waveform_job(path: PathBuf, sw: SharedWaveform, wf_gen: Arc<AtomicU64>) {
    let my_gen = wf_gen.fetch_add(1, Ordering::SeqCst) + 1;
    let cache_dir = waveform_cache_dir();
    std::thread::spawn(move || {
        if let Ok((wf, vad, from_cache)) =
            extract_or_load_audio_waveform(&path, &cache_dir, &wf_gen, my_gen)
            && wf_gen.load(Ordering::SeqCst) == my_gen
            && let Ok(mut slot) = sw.lock()
        {
            *slot = Some((my_gen, wf, vad, from_cache));
        }
    });
}

/// Queues a local subtitle file path (used by Desktop CLI / OS file associations) to open
/// directly inside the editor once the UI starts.
pub fn queue_external_subtitle_file(path: PathBuf) -> Result<(), String> {
    android_intent::enqueue_external_file_path(path)
}

fn close_all_overlays(ui: &AppWindow) {
    ui.set_browser_open(false);
    ui.set_import_open(false);
    ui.set_export_open(false);
    ui.set_delete_cues_open(false);
    ui.set_styles_open(false);
    ui.set_sync_open(false);
    ui.set_search_open(false);
    ui.set_goto_open(false);
    ui.set_speed_picker_open(false);
    ui.set_txt_tool_open(false);
    ui.set_video_tools_open(false);
    ui.set_settings_open(false);
    ui.set_guide_open(false);
    ui.set_about_open(false);
    ui.set_editor_drawer_open(false);
    ui.set_editor_qc_open(false);
    ui.set_hub_help_open(false);
}

fn open_external_subtitle_into_editor(
    ui: &AppWindow,
    s: &mut UiState,
    pb: &PlaybackEngine,
    wg: &Arc<AtomicU64>,
    og: &Arc<AtomicU64>,
    incoming: IncomingExternalSubtitle,
) {
    let is_fa = s.settings.ui_persian;
    match import_subtitle_bytes_with_hint(&incoming.bytes, &incoming.display_name) {
        Ok(report) => {
            let n = report.subtitle.cues.len();
            let same_disk_file = incoming
                .disk_path
                .as_ref()
                .is_some_and(|p| s.disk_sub_path.as_ref() == Some(p));
            s.reset_document_transient_state(pb);
            if !same_disk_file {
                wg.fetch_add(1, Ordering::SeqCst);
                og.fetch_add(1, Ordering::SeqCst);
                s.ref_sub = None;
                s.ref_sub_path.clear();
                s.disk_ref_path = None;
                s.video_path = None;
                s.video_duration_ms = 0;
                s.video_w = 1280;
                s.video_h = 720;
                s.video_is_online = false;
                s.video_online_url.clear();
                s.video_online_seekable = true;
                s.video_online_hls = false;
                s.video_online_connecting = false;
                s.online_open_when_connected = false;
                s.online_auth_required = false;
                s.online_auth_realm.clear();
                s.real_waveform = None;
                s.real_vad.clear();
                s.online_wf_start_ms = 0;
                s.online_wf_end_ms = 0;
                s.online_wf_loading = false;
                s.online_wf_last_req_ms = -1;
                s.online_wf_pending_since = None;
                s.embedded_track_labels.clear();
                s.selected_main_track = -1;
                s.selected_ref_track = -1;
                ui.set_has_video_frame(false);
            }

            let name = incoming.display_name;
            s.import_picked_trans = true;
            s.import_picked_ref = false;
            s.ctrl.subtitle = report.subtitle;
            s.active_cue_id = s.ctrl.subtitle.cues.first().map(|c| c.id).unwrap_or(0);
            s.playhead_ms = s
                .ctrl
                .subtitle
                .cues
                .first()
                .map(|c| c.start.as_millis_rounded())
                .unwrap_or(0);
            s.file_name = name.clone();
            s.file_meta = format!(
                "{} · {} · {n} cues",
                report.format_id.to_ascii_uppercase(),
                report.encoding.name()
            );
            let mut resolved_disk_path = incoming.disk_path.clone();
            let mut resolved_project_id: Option<String> = None;
            if resolved_disk_path.is_none() {
                // Deduplicate Android content:// opens against existing Recent Projects:
                // 1) If an existing disk recent project has the same filename and identical bytes,
                //    promote that verified entry instead of creating a duplicate card.
                // 2) Otherwise derive a deterministic content hash key so re-opening the same
                //    content:// file promotes one card instead of spawning timestamped duplicates.
                if let Some((matched_id, matched_path)) = s.recent_projects.iter().find_map(|p| {
                    if p.name == name && !p.sub_path.is_empty() {
                        let pb_path = PathBuf::from(&p.sub_path);
                        if std::fs::read(&pb_path).ok().as_deref() == Some(incoming.bytes.as_slice())
                        {
                            return Some((p.id.clone(), pb_path));
                        }
                    }
                    None
                }) {
                    resolved_disk_path = Some(matched_path);
                    resolved_project_id = Some(matched_id);
                } else {
                    let hash = fnv1a_64(&incoming.bytes);
                    resolved_project_id = Some(format!("content:{name}:{hash:016x}"));
                }
            }

            s.disk_sub_path = resolved_disk_path.clone();
            s.disk_sub_format = report.format_id.to_string();
            s.disk_sub_encoding = report.encoding;
            s.trans_sub_path = resolved_disk_path
                .as_ref()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_else(|| name.clone());
            if let Some(parent) = resolved_disk_path
                .as_ref()
                .and_then(|p| p.parent())
                .filter(|p| p.exists())
            {
                s.export_folder = parent.to_path_buf();
            }
            s.mobile_tab = 0;
            s.browse_filter = 0;
            s.project_dirty = false;
            if let Some(pid) = resolved_project_id {
                s.record_recent_project_with_id(&name, report.format_id, pid);
            } else {
                s.record_recent_project(&name, report.format_id, n);
            }

            close_all_overlays(ui);
            ui.set_export_file_name(SharedString::from(name.as_str()));
            ui.set_in_editor(true);
            sync_to_window(ui, s);
            request_browse_scroll_to_active(ui, s);
            ui.invoke_focus_root();
            show_toast(
                ui,
                if is_fa {
                    format!("فایل «{name}» باز شد ({n} خط) ✓")
                } else {
                    format!("Opened \"{name}\" ({n} cues) ✓")
                },
                TOAST_OK,
            );
        }
        Err(err) => {
            show_toast(
                ui,
                if is_fa {
                    format!("فرمت فایل «{}» قابل خواندن نبود", incoming.display_name)
                } else {
                    format!("Could not open \"{}\": {err}", incoming.display_name)
                },
                TOAST_ERR,
            );
        }
    }
}

/// Starts the Slint event loop shared across Windows, macOS, Linux, and Android.
pub fn run_app() -> Result<(), slint::PlatformError> {
    let ui = AppWindow::new()?;
    let state = Rc::new(RefCell::new(UiState::empty()));
    let playback = Rc::new(PlaybackEngine::new());
    let latest_release: Arc<Mutex<Option<ReleaseInfo>>> = Arc::new(Mutex::new(None));
    let shared_waveform: SharedWaveform = Arc::new(Mutex::new(None));
    let shared_online_waveform: SharedOnlineWaveform = Arc::new(Mutex::new(None));
    let shared_recent_hydration: SharedRecentHydration = Arc::new(Mutex::new(None));
    let shared_online_connect: SharedOnlineConnect = Arc::new(Mutex::new(None));
    let shared_browser_search: SharedBrowserSearch = Arc::new(Mutex::new(None));
    let waveform_gen: Arc<AtomicU64> = Arc::new(AtomicU64::new(0));
    let online_gen: Arc<AtomicU64> = Arc::new(AtomicU64::new(0));
    let browser_search_gen: Arc<AtomicU64> = Arc::new(AtomicU64::new(0));
    let vt_running_flag: Arc<AtomicBool> = Arc::new(AtomicBool::new(false));
    let vt_cancel_handle: Arc<Mutex<Option<VideoJobCancelHandle>>> = Arc::new(Mutex::new(None));
    let update_downloading_flag: Arc<AtomicBool> = Arc::new(AtomicBool::new(false));

    let fa_items: Vec<FontOptionData> = PERSIAN_FONTS
        .iter()
        .map(|f| FontOptionData {
            label: f.label.into(),
            sample: f.sample.into(),
            family: f.family.into(),
        })
        .collect();
    let en_items: Vec<FontOptionData> = LATIN_FONTS
        .iter()
        .map(|f| FontOptionData {
            label: f.label.into(),
            sample: f.sample.into(),
            family: f.family.into(),
        })
        .collect();
    ui.set_fa_fonts(ModelRc::new(VecModel::from(fa_items)));
    ui.set_en_fonts(ModelRc::new(VecModel::from(en_items)));
    ui.set_guide_chapters(guide_data::build_guide_model(
        state.borrow().settings.ui_persian,
    ));
    ui.set_current_version(SharedString::from(current_version()));
    ui.set_ffmpeg_status(SharedString::from(ffmpeg_status_label()));
    ui.set_playback_engine_label(SharedString::from(
        playback.backend_label(state.borrow().settings.ui_persian),
    ));
    ui.set_update_url(SharedString::from(state.borrow().settings.update_url.as_str()));
    ui.set_update_token(SharedString::from(state.borrow().settings.update_token.as_str()));
    sync_to_window(&ui, &state.borrow());

    // Cold-start external "Open With" / "Share" / Desktop CLI subtitle file -> jump straight to Editor!
    if let Some(incoming) = take_pending_external_subtitle() {
        let mut s = state.borrow_mut();
        open_external_subtitle_into_editor(&ui, &mut s, &playback, &waveform_gen, &online_gen, incoming);
    }

    // Pull completed real FFmpeg waveform (or instant SWFM disk cache) & flush periodic autosave
    let wf_timer = slint::Timer::default();
    {
        let sw = Arc::clone(&shared_waveform);
        let sow = Arc::clone(&shared_online_waveform);
        let sh = Arc::clone(&shared_recent_hydration);
        let so = Arc::clone(&shared_online_connect);
        let sbs = Arc::clone(&shared_browser_search);
        let wg = Arc::clone(&waveform_gen);
        let og = Arc::clone(&online_gen);
        let bsg = Arc::clone(&browser_search_gen);
        let st = Rc::clone(&state);
        let pb = Rc::clone(&playback);
        let uw = ui.as_weak();
        let last_pause = Rc::new(std::cell::Cell::new(ANDROID_PAUSE_SEQ.load(Ordering::Relaxed)));
        let last_resume = Rc::new(std::cell::Cell::new(ANDROID_RESUME_SEQ.load(Ordering::Relaxed)));
        let last_ext_sub = Rc::new(std::cell::Cell::new(external_subtitle_seq()));
        wf_timer.start(
            slint::TimerMode::Repeated,
            std::time::Duration::from_millis(250),
            move || {
                // Handle warm-start Android "Open With" / "Share" subtitle handoff seamlessly
                let cur_ext = external_subtitle_seq();
                if cur_ext != last_ext_sub.get() {
                    last_ext_sub.set(cur_ext);
                    if let Some(incoming) = take_pending_external_subtitle()
                        && let Some(u) = uw.upgrade()
                    {
                        let mut s = st.borrow_mut();
                        open_external_subtitle_into_editor(&u, &mut s, &pb, &wg, &og, incoming);
                    }
                }

                // Handle Android sleep / lock (`Pause` / `TerminateWindow`) cleanly
                let cur_pause = ANDROID_PAUSE_SEQ.load(Ordering::SeqCst);
                if cur_pause != last_pause.get() {
                    last_pause.set(cur_pause);
                    let mut s = st.borrow_mut();
                    if s.is_playing {
                        stop_playback_session(&mut s, &pb);
                    }
                    if s.autosave_pending {
                        s.save_active_project_snapshot(true);
                    }
                    if let Some(u) = uw.upgrade() {
                        u.set_is_playing(false);
                    }
                }

                // Handle Android wake / unlock / surface recreation (`InitWindow` / `Resume` / `Resize`)
                let cur_resume = ANDROID_RESUME_SEQ.load(Ordering::SeqCst);
                if cur_resume != last_resume.get() {
                    last_resume.set(cur_resume);
                    let uw_now = uw.clone();
                    let st_now = Rc::clone(&st);
                    let refresh_after_wake = move || {
                        if let Some(u) = uw_now.upgrade() {
                            let mut s = st_now.borrow_mut();
                            if !s.is_playing
                                && let Some(ref vp) = s.video_path
                            {
                                spawn_video_frame_fetch(
                                    uw_now.clone(),
                                    vp.clone(),
                                    s.playhead_ms,
                                    s.video_w,
                                    s.video_h,
                                );
                            }
                            sync_to_window(&u, &s);
                            if u.get_in_editor() && s.mobile_tab == 0 {
                                request_browse_scroll_to_active(&u, &mut s);
                            }
                            u.invoke_focus_root();
                            u.window().request_redraw();
                        }
                    };
                    refresh_after_wake();
                    // Second pass after Android finishes lock-screen & system-bar inset transition
                    let uw_settle = uw.clone();
                    let st_settle = Rc::clone(&st);
                    slint::Timer::single_shot(std::time::Duration::from_millis(220), move || {
                        if let Some(u) = uw_settle.upgrade() {
                            let mut s = st_settle.borrow_mut();
                            sync_waveform_fast(&u, &s);
                            if u.get_in_editor() && s.mobile_tab == 0 {
                                request_browse_scroll_to_active(&u, &mut s);
                            }
                            u.invoke_focus_root();
                            u.window().request_redraw();
                        }
                    });
                }
                if let Some((proj_id, probe_opt, ref_opt)) = sh.lock().ok().and_then(|mut g| g.take()) {
                    let mut s = st.borrow_mut();
                    if s.active_project_id == proj_id {
                        let mut changed = false;
                        if let Some(info) = probe_opt {
                            s.video_w = info.width;
                            s.video_h = info.height;
                            s.video_duration_ms = info.duration_ms;
                            s.embedded_track_labels.clear();
                            let tracks: Vec<SubTrackData> = info
                                .sub_tracks
                                .into_iter()
                                .map(|t| {
                                    let lbl = format!("#{} · {} ({})", t.sub_index + 1, t.language, t.codec);
                                    s.embedded_track_labels.push(lbl.clone());
                                    SubTrackData {
                                        sub_index: t.sub_index as i32,
                                        label: lbl.into(),
                                    }
                                })
                                .collect();
                            if let Some(u) = uw.upgrade() {
                                u.set_embedded_tracks(ModelRc::new(VecModel::from(tracks)));
                            }
                            changed = true;
                        }
                        if let Some(rsub) = ref_opt {
                            s.ref_sub = Some(rsub);
                            let n = s.ctrl.subtitle.cues.len();
                            s.file_meta = format!("{} · UTF-8 · {n} cues (Bilingual)", s.project_format);
                            changed = true;
                        }
                        if changed && let Some(u) = uw.upgrade() {
                            sync_to_window(&u, &s);
                        }
                    }
                }
                // Poll completed background online stream connection (`on_connect_online_video` / recent reopen)
                let online_ready = so.lock().ok().and_then(|mut g| g.take());
                if let Some((gen_id, result)) = online_ready
                    && gen_id == og.load(Ordering::SeqCst)
                {
                    let mut s = st.borrow_mut();
                    let is_fa = s.settings.ui_persian;
                    let auto_open = s.online_open_when_connected;
                    s.online_open_when_connected = false;
                    s.video_online_connecting = false;
                    match result {
                        Ok((resolved, probe_opt, from_recent)) => {
                            let proxy_pb = PathBuf::from(&resolved.proxy_url);
                            s.video_path = Some(proxy_pb.clone());
                            s.video_is_online = true;
                            s.video_online_url = resolved.original_url.clone();
                            s.video_online_seekable = resolved.supports_seek;
                            s.video_online_hls = resolved.is_hls;
                            s.online_auth_required = false;
                            s.online_auth_realm.clear();
                            s.real_waveform = None;
                            s.real_vad.clear();
                            s.online_wf_start_ms = 0;
                            s.online_wf_end_ms = 0;
                            s.online_wf_loading = false;
                            s.online_wf_last_req_ms = -1;
                            s.online_wf_pending_since = None;
                            s.selected_main_track = -1;
                            s.selected_ref_track = -1;
                            s.embedded_track_labels.clear();
                            let mut meta_parts = Vec::new();
                            if resolved.is_hls {
                                meta_parts.push("HLS".to_string());
                            }
                            if let Some(info) = probe_opt {
                                if info.width > 0 && info.height > 0 {
                                    s.video_w = info.width;
                                    s.video_h = info.height;
                                    meta_parts.push(format!("{}x{}", info.width, info.height));
                                }
                                if info.duration_ms > 0 {
                                    s.video_duration_ms = info.duration_ms;
                                }
                                if !info.video_codec.is_empty() && info.video_codec != "unknown" {
                                    meta_parts.push(info.video_codec.to_ascii_uppercase());
                                }
                            }
                            if resolved.total_size > 0 {
                                meta_parts.push(format_stream_bytes(resolved.total_size));
                            }
                            meta_parts.push(if resolved.supports_seek {
                                "Seek ✓".to_string()
                            } else if is_fa {
                                "بدون Seek".to_string()
                            } else {
                                "No Seek".to_string()
                            });
                            let summary = if is_fa {
                                format!(
                                    "متصل شد: {} ({})",
                                    resolved.display_name,
                                    meta_parts.join(" · ")
                                )
                            } else {
                                format!(
                                    "Connected: {} ({})",
                                    resolved.display_name,
                                    meta_parts.join(" · ")
                                )
                            };
                            spawn_video_frame_fetch(
                                uw.clone(),
                                proxy_pb,
                                s.playhead_ms,
                                s.video_w,
                                s.video_h,
                            );
                            s.save_active_project_snapshot(false);
                            if let Some(u) = uw.upgrade() {
                                u.set_online_password_input(SharedString::from(""));
                                u.set_online_url_input(SharedString::from(
                                    resolved.original_url.as_str(),
                                ));
                                u.set_embedded_tracks(ModelRc::new(VecModel::from(
                                    Vec::<SubTrackData>::new(),
                                )));
                                u.set_import_status_error(false);
                                u.set_import_status(SharedString::from(summary.as_str()));
                                if auto_open {
                                    let ref_only = s.import_picked_ref && !s.import_picked_trans;
                                    if ref_only && s.ref_sub.is_some() {
                                        s.mobile_tab = 1;
                                        s.browse_filter = 0;
                                    }
                                    u.set_import_open(false);
                                    u.set_in_editor(true);
                                    sync_to_window(&u, &s);
                                    if !ref_only {
                                        request_browse_scroll_to_active(&u, &mut s);
                                    }
                                } else {
                                    sync_to_window(&u, &s);
                                }
                                show_toast(
                                    &u,
                                    if from_recent {
                                        if is_fa {
                                            "پخش آنلاین مجدداً متصل شد"
                                        } else {
                                            "Online stream reconnected"
                                        }
                                    } else {
                                        summary.as_str()
                                    },
                                    TOAST_OK,
                                );
                            }
                        }
                        Err(err) => {
                            let msg = err.localized_message(is_fa);
                            let open_auth_ui = matches!(
                                &err,
                                OnlineErrorKind::AuthChallenge {
                                    digest_only: false,
                                    ..
                                }
                            );
                            if let OnlineErrorKind::AuthChallenge {
                                realm,
                                digest_only,
                                ..
                            } = err
                            {
                                s.online_auth_required = !digest_only;
                                s.online_auth_realm = realm;
                            } else {
                                s.online_auth_required = false;
                                s.online_auth_realm.clear();
                            }
                            if let Some(u) = uw.upgrade() {
                                if open_auth_ui {
                                    u.set_video_source_mode(1);
                                    u.set_import_open(true);
                                }
                                u.set_import_status_error(true);
                                u.set_import_status(SharedString::from(msg.as_str()));
                                sync_to_window(&u, &s);
                                show_toast(&u, msg, TOAST_ERR);
                            }
                        }
                    }
                }

                // Refresh live downloaded-bytes badge while an online stream is active
                {
                    let s = st.borrow();
                    if s.video_is_online
                        && let Some(u) = uw.upgrade()
                    {
                        let badge = if s.video_online_connecting {
                            if s.settings.ui_persian {
                                "در حال اتصال...".to_string()
                            } else {
                                "Connecting...".to_string()
                            }
                        } else if let Ok(proxy) = OnlineStreamProxy::global() {
                            let bytes_txt = format_stream_bytes(proxy.bytes_downloaded());
                            let hls_tag = if s.video_online_hls { " HLS" } else { "" };
                            if proxy.is_buffering() {
                                if s.settings.ui_persian {
                                    format!("بافر{hls_tag}... · {bytes_txt}")
                                } else {
                                    format!("Buffering{hls_tag}... · {bytes_txt}")
                                }
                            } else if s.settings.ui_persian {
                                format!("آنلاین{hls_tag} · {bytes_txt}")
                            } else {
                                format!("ONLINE{hls_tag} · {bytes_txt}")
                            }
                        } else if s.settings.ui_persian {
                            "آنلاین".to_string()
                        } else {
                            "ONLINE".to_string()
                        };
                        u.set_video_online_status_label(SharedString::from(badge));
                    }
                }

                // Poll completed recursive device file search results
                let bsearch_ready = sbs.lock().ok().and_then(|mut g| g.take());
                if let Some((gen_id, res)) = bsearch_ready
                    && gen_id == bsg.load(Ordering::SeqCst)
                    && let Some(u) = uw.upgrade()
                {
                    let is_fa = st.borrow().settings.ui_persian;
                    u.set_browser_search_busy(false);
                    u.set_browser_search_status(SharedString::from(format_browser_search_status(
                        &res, is_fa,
                    )));
                    u.set_browser_entries(map_dir_entries(res.entries));
                }

                // Clear temporary TXT "Copied" checkmark state after ~2 seconds
                {
                    let mut s = st.borrow_mut();
                    let now = std::time::Instant::now();
                    if let Some(until) = s.export_txt_copied_until
                        && now >= until
                    {
                        s.export_txt_copied_until = None;
                        if let Some(u) = uw.upgrade() {
                            u.set_export_txt_copied(false);
                        }
                    }
                    if let Some(until) = s.txt_tool_copied_until
                        && now >= until
                    {
                        s.txt_tool_copied_until = None;
                        if let Some(u) = uw.upgrade() {
                            u.set_txt_tool_copied(false);
                        }
                    }
                }

                // Poll completed ±20s online sliding-window waveform
                let online_wf_ready = sow.lock().ok().and_then(|mut g| g.take());
                if let Some((gen_id, w_start, w_end, res)) = online_wf_ready
                    && gen_id == wg.load(Ordering::SeqCst)
                {
                    let mut s = st.borrow_mut();
                    s.online_wf_loading = false;
                    if let Ok((wf, vad)) = res {
                        s.real_waveform = Some(wf);
                        s.real_vad = vad;
                        s.online_wf_start_ms = w_start;
                        s.online_wf_end_ms = w_end;
                    }
                    if let Some(u) = uw.upgrade() {
                        u.set_has_waveform(s.real_waveform.is_some());
                        u.set_online_wf_loading(false);
                        sync_waveform_fast(&u, &s);
                    }
                }

                // Auto-schedule debounced ±20s audio waveform around playhead when streaming online
                {
                    let mut s = st.borrow_mut();
                    if s.video_is_online
                        && s.online_wf_enabled
                        && s.waveform_drag == WaveformDragMode::None
                        && let Some(vp) = s.video_path.clone()
                        && let Some(u) = uw.upgrade()
                    {
                        let win_w_dp =
                            u.window().size().width as f32 / u.window().scale_factor().max(1.0);
                        let wf_visible = u.get_in_editor()
                            && if win_w_dp >= 840.0 {
                                s.studio_preset != 1
                            } else {
                                s.mobile_tab != 1
                            };
                        if wf_visible {
                            let cov_start = if s.online_wf_start_ms == 0 {
                                0
                            } else {
                                s.online_wf_start_ms + 5_000
                            };
                            let cov_end = if s.video_duration_ms > 0
                                && s.online_wf_end_ms >= s.video_duration_ms - 500
                            {
                                s.video_duration_ms
                            } else {
                                s.online_wf_end_ms - 5_000
                            };
                            let covered = s.real_waveform.is_some()
                                && s.online_wf_end_ms > s.online_wf_start_ms
                                && s.playhead_ms >= cov_start
                                && s.playhead_ms <= cov_end;
                            let moved_far = s.online_wf_last_req_ms < 0
                                || (s.playhead_ms - s.online_wf_last_req_ms).abs() >= 10_000;
                            if !covered && moved_far && !s.online_wf_loading {
                                let now = std::time::Instant::now();
                                let first_load = s.online_wf_last_req_ms < 0;
                                if first_load
                                    || s.online_wf_pending_since.is_none()
                                    || (s.playhead_ms - s.online_wf_pending_target_ms).abs() >= 3_000
                                {
                                    s.online_wf_pending_since = Some(now);
                                    s.online_wf_pending_target_ms = s.playhead_ms;
                                }
                                let ready_to_fire = first_load
                                    || s.online_wf_pending_since.is_some_and(|t| {
                                        t.elapsed() >= std::time::Duration::from_millis(450)
                                    });
                                if ready_to_fire {
                                    s.online_wf_pending_since = None;
                                    let win_start = (s.playhead_ms - 20_000).max(0);
                                    let max_end = win_start + 40_000;
                                    let win_end = if s.video_duration_ms > 0 {
                                        max_end.min(s.video_duration_ms)
                                    } else {
                                        max_end
                                    };
                                    let dur_ms = (win_end - win_start).max(1_000);
                                    s.online_wf_last_req_ms = s.playhead_ms;
                                    s.online_wf_loading = true;
                                    u.set_online_wf_loading(true);
                                    spawn_online_waveform_window(
                                        vp,
                                        win_start,
                                        dur_ms,
                                        Arc::clone(&sow),
                                        Arc::clone(&wg),
                                    );
                                }
                            } else if covered {
                                s.online_wf_pending_since = None;
                            }
                        }
                    }
                }

                let ready = sw.lock().ok().and_then(|mut g| g.take());
                if let Some((gen_id, wf, vad, from_cache)) = ready
                    && gen_id == wg.load(Ordering::SeqCst)
                {
                    let mut s = st.borrow_mut();
                    s.real_waveform = Some(wf);
                    s.real_vad = vad;
                    let is_fa = s.settings.ui_persian;
                    if let Some(u) = uw.upgrade() {
                        u.set_import_status_error(false);
                        u.set_import_status(SharedString::from(if from_cache {
                            "Audio waveform loaded from cache"
                        } else {
                            "Full audio waveform & VAD ready"
                        }));
                        sync_waveform_fast(&u, &s);
                        if !from_cache {
                            show_toast(
                                &u,
                                if is_fa {
                                    "موج صدای کامل و VAD آماده شد"
                                } else {
                                    "Full audio waveform & VAD ready"
                                },
                                TOAST_OK,
                            );
                        }
                    }
                    return;
                }
                let mut s = st.borrow_mut();
                if s.autosave_pending {
                    s.autosave_ticks = s.autosave_ticks.saturating_add(1);
                    if s.autosave_ticks >= 12 {
                        s.autosave_ticks = 0;
                        s.save_active_project_snapshot(true);
                    }
                } else {
                    s.autosave_ticks = 0;
                }
            },
        );
    }

    // Demand-driven 16ms (~60Hz) playback loop synced to PlaybackEngine's Audio-Master hardware clock:
    // - Started ONLY in `start_playback_session` and stopped in `stop_playback_session` (0 idle wakeups/sec!)
    // - Zero startup drift (2-thread pre-roll barrier + hardware presentation clock)
    // - Zero cue list rebuilds & zero redundant overlay/ruler widget churn
    let play_timer = Rc::clone(&state.borrow().play_timer);
    {
        let st = Rc::clone(&state);
        let pb = Rc::clone(&playback);
        let uw = ui.as_weak();
        play_timer.start(
            slint::TimerMode::Repeated,
            std::time::Duration::from_millis(16),
            move || {
                let mut s = st.borrow_mut();
                if !s.is_playing {
                    s.play_timer.stop();
                    return;
                }
                let elapsed = pb.media_elapsed_ms(s.playback_speed);
                let mut now_ms = (s.play_origin_ms + elapsed).max(0);
                let mut stopped_at_end = false;
                if let Some(stop_ms) = s.play_stop_at_ms
                    && now_ms >= stop_ms
                {
                    now_ms = stop_ms;
                    stop_playback_session(&mut s, &pb);
                    stopped_at_end = true;
                } else if s.video_duration_ms > 0 && now_ms >= s.video_duration_ms {
                    now_ms = s.video_duration_ms;
                    stop_playback_session(&mut s, &pb);
                    stopped_at_end = true;
                }
                s.playhead_ms = now_ms;

                let Some(u) = uw.upgrade() else {
                    return;
                };
                if let Some(raw) = pb.take_latest_frame() {
                    u.set_video_frame_image(raw_frame_to_image(&raw));
                    u.set_has_video_frame(true);
                    pb.recycle_frame_buffer(raw.pixels);
                }

                // Auto-follow active cue in Browse list & Timing strip when Timeline Follow is ON
                follow_timeline_to_playhead(&u, &mut s, true);

                if stopped_at_end {
                    if let Some(ref vp) = s.video_path {
                        spawn_video_frame_fetch(
                            uw.clone(),
                            vp.clone(),
                            s.playhead_ms,
                            s.video_w,
                            s.video_h,
                        );
                    }
                    let cid = s.active_cue_id;
                    sync_active_cue_fast(&u, &s, cid);
                    u.set_playback_engine_label(SharedString::from(
                        pb.backend_label(s.settings.ui_persian),
                    ));
                    if s.settings.follow_timeline {
                        request_browse_scroll_to_active(&u, &mut s);
                    }
                } else {
                    // Save CPU/GPU bandwidth: throttle visible waveform repaints to ~30 Hz (33ms)
                    // while delivering video frames, timecode & cached overlays at full 60 Hz.
                    let win_w_dp =
                        u.window().size().width as f32 / u.window().scale_factor().max(1.0);
                    let is_desktop = win_w_dp >= 840.0;
                    let waveform_visible = if is_desktop {
                        true
                    } else {
                        s.mobile_tab != 1
                    };
                    if waveform_visible
                        && s.last_wf_paint.elapsed() >= std::time::Duration::from_millis(33)
                    {
                        s.last_wf_paint = std::time::Instant::now();
                        sync_waveform_fast(&u, &s);
                    } else {
                        u.set_playhead_tc(SharedString::from(fmt_tc_short(s.playhead_ms)));
                        sync_video_overlay(&u, &s);
                    }
                }
            },
        );
        // Idle by default: wakes ONLY while `start_playback_session` is active!
        play_timer.stop();
    }

    // Automatic non-blocking update check on startup
    {
        let s = state.borrow();
        if s.settings.auto_check_updates {
            spawn_update_check(
                ui.as_weak(),
                Arc::clone(&latest_release),
                s.settings.update_url.clone(),
                s.settings.update_token.clone(),
                s.settings.ui_persian,
            );
        }
    }

    let ui_weak = ui.as_weak();
    macro_rules! wire {
        ($cb:ident, $body:expr) => {{
            let st = Rc::clone(&state);
            let uw = ui_weak.clone();
            ui.$cb(move |arg| {
                $body(&mut st.borrow_mut(), arg);
                if let Some(u) = uw.upgrade() {
                    sync_to_window(&u, &st.borrow());
                }
            });
        }};
    }

    {
        let uw = ui_weak.clone();
        ui.on_dismiss_toast(move || {
            TOAST_SEQ.fetch_add(1, Ordering::SeqCst);
            if let Some(u) = uw.upgrade() {
                u.set_toast_visible(false);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_open_editor(move || {
            let mut s = st.borrow_mut();
            if let Some(u) = uw.upgrade() {
                u.set_in_editor(true);
                request_browse_scroll_to_active(&u, &mut s);
                schedule_browse_scroll_after_mount(uw.clone(), Rc::clone(&st));
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let pb = Rc::clone(&playback);
        let sw = Arc::clone(&shared_waveform);
        let sh = Arc::clone(&shared_recent_hydration);
        let so = Arc::clone(&shared_online_connect);
        let wg = Arc::clone(&waveform_gen);
        let og = Arc::clone(&online_gen);
        let uw = ui_weak.clone();
        ui.on_open_recent_project(move |idx| {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            let Some(rec) = s.recent_projects.get(idx as usize).cloned() else {
                return;
            };
            // Already open in memory? Resume immediately with zero reload!
            if rec.id == s.active_project_id && !s.ctrl.subtitle.cues.is_empty() {
                if let Some(u) = uw.upgrade() {
                    u.set_in_editor(true);
                    request_browse_scroll_to_active(&u, &mut s);
                    schedule_browse_scroll_after_mount(uw.clone(), Rc::clone(&st));
                    show_toast(
                        &u,
                        if is_fa {
                            format!("ادامه پروژه: {}", rec.name)
                        } else {
                            format!("Resumed: {}", rec.name)
                        },
                        TOAST_INFO,
                    );
                }
                return;
            }
            // Persist current active session & clear transient per-document state before switching
            s.reset_document_transient_state(&pb);

            let autosave_path = (!rec.autosave_file.is_empty())
                .then(|| autosave_dir().join(&rec.autosave_file))
                .filter(|p| p.is_file());
            let disk_sub_pb = (!rec.sub_path.is_empty())
                .then(|| PathBuf::from(&rec.sub_path))
                .filter(|p| p.is_file());
            let rec_video_is_online = is_remote_url(&rec.video_path);
            let video_pb = (!rec.video_path.is_empty() && !rec_video_is_online)
                .then(|| PathBuf::from(&rec.video_path))
                .filter(|p| p.is_file());
            let disk_ref_pb = (!rec.ref_path.is_empty())
                .then(|| PathBuf::from(&rec.ref_path))
                .filter(|p| p.is_file());

            // 1. Resolve main subtitle: prefer autosave when dirty, else disk file, else autosave, else embedded track
            let mut loaded_main: Option<(Subtitle, String)> = None;
            let mut loaded_disk_enc = Encoding::Utf8;
            let mut loaded_disk_fmt = rec.format.to_ascii_lowercase();
            if let Some(ref sp) = disk_sub_pb
                && let Ok(rep) = import_subtitle_file(sp)
            {
                loaded_disk_enc = rep.encoding;
                loaded_disk_fmt = rep.format_id.to_string();
                if !rec.dirty {
                    loaded_main = Some((rep.subtitle, rep.format_id.to_ascii_uppercase()));
                }
            }
            if loaded_main.is_none()
                && rec.dirty
                && let Some(ref ap) = autosave_path
                && let Ok(rep) = import_subtitle_file(ap)
            {
                loaded_main = Some((rep.subtitle, rec.format.clone()));
            }
            if loaded_main.is_none()
                && let Some(ref sp) = disk_sub_pb
                && let Ok(rep) = import_subtitle_file(sp)
            {
                loaded_disk_enc = rep.encoding;
                loaded_disk_fmt = rep.format_id.to_string();
                loaded_main = Some((rep.subtitle, rep.format_id.to_ascii_uppercase()));
            }
            if loaded_main.is_none()
                && let Some(ref ap) = autosave_path
                && let Ok(rep) = import_subtitle_file(ap)
            {
                loaded_main = Some((rep.subtitle, rec.format.clone()));
            }
            if loaded_main.is_none()
                && rec.embedded_main_track >= 0
                && let Some(ref vp) = video_pb
                && let Ok(bytes) = extract_embedded_subtitle(vp, rec.embedded_main_track as usize)
                && let Ok(rep) = import_subtitle_bytes(&bytes)
            {
                loaded_main = Some((rep.subtitle, "SRT".to_string()));
            }

            // 2. Resolve fast disk reference subtitle synchronously; defer heavy MKV track demux to background!
            let mut loaded_ref: Option<Subtitle> = None;
            let mut deferred_embedded_ref: Option<usize> = None;
            if let Some(ref rp) = disk_ref_pb
                && let Ok(rep) = import_subtitle_file(rp)
            {
                loaded_ref = Some(rep.subtitle);
            } else if rec.embedded_ref_track >= 0 && video_pb.is_some() {
                if loaded_main.is_some() {
                    // Defer full-MKV embedded reference demux off the UI thread (zero cold-boot ANR!)
                    deferred_embedded_ref = Some(rec.embedded_ref_track as usize);
                } else if let Some(ref vp) = video_pb
                    && let Ok(bytes) = extract_embedded_subtitle(vp, rec.embedded_ref_track as usize)
                    && let Ok(rep) = import_subtitle_bytes(&bytes)
                {
                    loaded_ref = Some(rep.subtitle);
                }
            }

            // If only embedded/disk reference exists and main was never saved, seed blank bilingual cues
            if loaded_main.is_none()
                && let Some(ref rsub) = loaded_ref
            {
                let mut blank = Subtitle::new();
                for c in &rsub.cues {
                    blank.push_cue(c.start, c.end, "");
                }
                loaded_main = Some((blank, "SRT".to_string()));
            }

            let Some((main_sub, fmt_tag)) = loaded_main else {
                if let Some(u) = uw.upgrade() {
                    show_toast(
                        &u,
                        if is_fa {
                            "فایل پروژه روی حافظه پیدا نشد"
                        } else {
                            "Project file no longer found on storage"
                        },
                        TOAST_ERR,
                    );
                }
                return;
            };

            // 3. Apply loaded project state
            let n = main_sub.cues.len();
            s.ctrl.subtitle = main_sub;
            s.ctrl.history.clear();
            let target_idx = rec.last_cue_index.min(n.saturating_sub(1));
            s.active_cue_id = s
                .ctrl
                .subtitle
                .cues
                .get(target_idx)
                .map(|c| c.id)
                .unwrap_or(0);
            s.playhead_ms = s
                .ctrl
                .subtitle
                .cues
                .get(target_idx)
                .map(|c| c.start.as_millis_rounded())
                .unwrap_or(0);
            s.browse_filter = 0;
            s.active_project_id = rec.id.clone();
            s.file_name = rec.name.clone();
            s.project_format = fmt_tag.clone();
            s.project_dirty = rec.dirty;
            s.autosave_pending = false;
            s.disk_sub_path = disk_sub_pb;
            s.disk_sub_format = loaded_disk_fmt;
            s.disk_sub_encoding = loaded_disk_enc;
            s.trans_sub_path = rec.sub_path.clone();
            s.disk_ref_path = disk_ref_pb;
            s.ref_sub_path = rec.ref_path.clone();
            s.ref_sub = loaded_ref;
            s.selected_main_track = rec.embedded_main_track;
            s.selected_ref_track = rec.embedded_ref_track;
            let enc_name = loaded_disk_enc.name();
            s.file_meta = if s.ref_sub.is_some() {
                format!("{fmt_tag} · {enc_name} · {n} cues (Bilingual)")
            } else {
                format!("{fmt_tag} · {enc_name} · {n} cues")
            };

            // 4. Reattach video (local file OR non-blocking online stream URL reconnect)
            s.real_waveform = None;
            s.real_vad.clear();
            s.embedded_track_labels.clear();
            if rec_video_is_online {
                wg.fetch_add(1, Ordering::SeqCst);
                s.video_path = None;
                s.video_is_online = true;
                s.video_online_url = rec.video_path.clone();
                s.video_online_seekable = true;
                s.video_online_hls = false;
                s.video_online_connecting = true;
                s.online_wf_start_ms = 0;
                s.online_wf_end_ms = 0;
                s.online_wf_loading = false;
                s.online_wf_last_req_ms = -1;
                s.online_wf_pending_since = None;
                if let Some(u) = uw.upgrade() {
                    u.set_has_video_frame(false);
                    u.set_online_url_input(SharedString::from(rec.video_path.as_str()));
                    u.set_embedded_tracks(ModelRc::new(VecModel::from(Vec::<SubTrackData>::new())));
                }
                spawn_online_connect_job(
                    rec.video_path.clone(),
                    s.video_online_headers.clone(),
                    s.settings.playback_quality,
                    true,
                    Arc::clone(&so),
                    Arc::clone(&og),
                );
            } else if let Some(vp) = video_pb {
                og.fetch_add(1, Ordering::SeqCst);
                s.video_is_online = false;
                s.video_online_url.clear();
                s.video_online_seekable = true;
                s.video_online_hls = false;
                s.video_online_connecting = false;
                s.video_path = Some(vp.clone());
                spawn_video_frame_fetch(uw.clone(), vp.clone(), s.playhead_ms, s.video_w, s.video_h);
                spawn_waveform_job(vp.clone(), Arc::clone(&sw), Arc::clone(&wg));
                let sh_bg = Arc::clone(&sh);
                let proj_id_bg = s.active_project_id.clone();
                std::thread::spawn(move || {
                    let probe_opt = probe_video(&vp).ok();
                    let ref_opt = deferred_embedded_ref.and_then(|tr_idx| {
                        extract_embedded_subtitle(&vp, tr_idx)
                            .ok()
                            .and_then(|bytes| import_subtitle_bytes(&bytes).ok())
                            .map(|rep| rep.subtitle)
                    });
                    if let Ok(mut slot) = sh_bg.lock() {
                        *slot = Some((proj_id_bg, probe_opt, ref_opt));
                    }
                });
            } else {
                wg.fetch_add(1, Ordering::SeqCst);
                og.fetch_add(1, Ordering::SeqCst);
                s.video_path = None;
                s.video_duration_ms = 0;
                s.video_w = 1280;
                s.video_h = 720;
                s.video_is_online = false;
                s.video_online_url.clear();
                s.video_online_seekable = true;
                s.video_online_hls = false;
                s.video_online_connecting = false;
                if let Some(u) = uw.upgrade() {
                    u.set_has_video_frame(false);
                    u.set_embedded_tracks(ModelRc::new(VecModel::from(Vec::<SubTrackData>::new())));
                }
            }

            s.save_active_project_snapshot(false);
            if let Some(u) = uw.upgrade() {
                u.set_export_file_name(SharedString::from(s.file_name.as_str()));
                sync_to_window(&u, &s);
                u.set_in_editor(true);
                request_browse_scroll_to_active(&u, &mut s);
                show_toast(
                    &u,
                    if is_fa {
                        format!("پروژه باز شد: {}", s.file_name)
                    } else {
                        format!("Opened: {}", s.file_name)
                    },
                    TOAST_OK,
                );
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_remove_recent_project(move |idx| {
            let mut s = st.borrow_mut();
            let i = idx as usize;
            if i < s.recent_projects.len() {
                let removed = s.recent_projects.remove(i);
                // Clean up orphaned autosave file if not currently open
                if removed.id != s.active_project_id && !removed.autosave_file.is_empty() {
                    let _ = std::fs::remove_file(autosave_dir().join(&removed.autosave_file));
                }
                save_recent_projects(&s.recent_projects);
                let is_fa = s.settings.ui_persian;
                if let Some(u) = uw.upgrade() {
                    sync_to_window(&u, &s);
                    show_toast(
                        &u,
                        if is_fa {
                            "از فهرست فایل‌های اخیر حذف شد"
                        } else {
                            "Removed from recent files"
                        },
                        TOAST_INFO,
                    );
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let pb = Rc::clone(&playback);
        let wg = Arc::clone(&waveform_gen);
        let og = Arc::clone(&online_gen);
        let uw = ui_weak.clone();
        ui.on_create_new_project(move || {
            let mut s = st.borrow_mut();
            s.reset_document_transient_state(&pb);
            wg.fetch_add(1, Ordering::SeqCst);
            og.fetch_add(1, Ordering::SeqCst);
            s.ctrl.subtitle = Subtitle::new();
            let id = s
                .ctrl
                .subtitle
                .push_cue(Timestamp::from_millis(0), Timestamp::from_millis(3000), "");
            s.active_cue_id = id;
            s.playhead_ms = 0;
            s.ref_sub = None;
            s.ref_sub_path.clear();
            s.trans_sub_path.clear();
            s.disk_sub_path = None;
            s.disk_sub_format = "srt".to_string();
            s.disk_sub_encoding = Encoding::Utf8;
            s.disk_ref_path = None;
            s.video_path = None;
            s.video_duration_ms = 0;
            s.video_w = 1280;
            s.video_h = 720;
            s.video_is_online = false;
            s.video_online_url.clear();
            s.video_online_seekable = true;
            s.video_online_hls = false;
            s.video_online_connecting = false;
            s.real_waveform = None;
            s.real_vad.clear();
            s.online_wf_start_ms = 0;
            s.online_wf_end_ms = 0;
            s.online_wf_loading = false;
            s.online_wf_last_req_ms = -1;
            s.online_wf_pending_since = None;
            s.selected_main_track = -1;
            s.selected_ref_track = -1;
            s.file_name = "untitled.srt".to_string();
            s.file_meta = "SRT · UTF-8 · 1 cue".to_string();
            s.record_recent_project("untitled.srt", "SRT", 1);
            let is_fa = s.settings.ui_persian;
            if let Some(u) = uw.upgrade() {
                u.set_has_video_frame(false);
                u.set_export_file_name(SharedString::from("untitled.srt"));
                sync_to_window(&u, &s);
                u.set_in_editor(true);
                show_toast(
                    &u,
                    if is_fa {
                        "پروژه جدید آماده ویرایش است"
                    } else {
                        "New subtitle project created"
                    },
                    TOAST_OK,
                );
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let pb = Rc::clone(&playback);
        let uw = ui_weak.clone();
        ui.on_back_to_hub(move || {
            let mut s = st.borrow_mut();
            if s.is_playing {
                stop_playback_session(&mut s, &pb);
            }
            s.save_active_project_snapshot(true);
            if let Some(u) = uw.upgrade() {
                u.set_is_playing(false);
                sync_to_window(&u, &s);
                u.set_in_editor(false);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let pb = Rc::clone(&playback);
        let uw = ui_weak.clone();
        ui.on_toggle_play(move || {
            let mut s = st.borrow_mut();
            if s.is_playing {
                let final_ms = (s.play_origin_ms + pb.media_elapsed_ms(s.playback_speed)).max(0);
                s.playhead_ms = final_ms;
                stop_playback_session(&mut s, &pb);
                if let Some(ref vp) = s.video_path {
                    spawn_video_frame_fetch(
                        uw.clone(),
                        vp.clone(),
                        s.playhead_ms,
                        s.video_w,
                        s.video_h,
                    );
                }
                if let Some(u) = uw.upgrade() {
                    sync_to_window(&u, &s);
                }
            } else if let Some(vp) = s.video_path.clone() {
                let start_ms = if s.video_duration_ms > 0 && s.playhead_ms >= s.video_duration_ms - 100 {
                    0
                } else {
                    s.playhead_ms
                };
                s.playhead_ms = start_ms;
                start_playback_session(&mut s, &pb, vp, start_ms, None);
                if let Some(u) = uw.upgrade() {
                    u.set_is_playing(true);
                    sync_waveform_fast(&u, &s);
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let pb = Rc::clone(&playback);
        let uw = ui_weak.clone();
        ui.on_rewind_2s(move || {
            let mut s = st.borrow_mut();
            s.playhead_ms = (s.playhead_ms - 2000).max(0);
            if s.is_playing {
                if let Some(vp) = s.video_path.clone() {
                    let ph = s.playhead_ms;
                    start_playback_session(&mut s, &pb, vp, ph, None);
                }
            } else if let Some(ref vp) = s.video_path {
                spawn_video_frame_fetch(uw.clone(), vp.clone(), s.playhead_ms, s.video_w, s.video_h);
            }
            if let Some(u) = uw.upgrade() {
                follow_timeline_to_playhead(&u, &mut s, true);
                sync_waveform_fast(&u, &s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let pb = Rc::clone(&playback);
        let uw = ui_weak.clone();
        ui.on_play_active_cue(move || {
            let mut s = st.borrow_mut();
            let Some(vp) = s.video_path.clone() else {
                return;
            };
            let Some(c) = s.ctrl.subtitle.cues.iter().find(|c| c.id == s.active_cue_id) else {
                return;
            };
            let start_ms = c.start.as_millis_rounded().max(0);
            let end_ms = c.end.as_millis_rounded().max(start_ms + 300);
            s.playhead_ms = start_ms;
            start_playback_session(&mut s, &pb, vp, start_ms, Some(end_ms));
            if let Some(u) = uw.upgrade() {
                u.set_is_playing(true);
                sync_waveform_fast(&u, &s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_cycle_speed(move || {
            let s = st.borrow();
            if let Some(u) = uw.upgrade() {
                u.set_playback_speed_idx(nearest_speed_index(s.playback_speed));
                u.set_playback_speed_label(SharedString::from(fmt_speed_label(s.playback_speed)));
                u.set_speed_picker_open(true);
            }
        });
    }
    {
        let uw = ui_weak.clone();
        ui.on_close_speed_picker(move || {
            if let Some(u) = uw.upgrade() {
                u.set_speed_picker_open(false);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let pb = Rc::clone(&playback);
        let uw = ui_weak.clone();
        ui.on_set_playback_speed(move |idx, close_after| {
            let mut s = st.borrow_mut();
            let clamped = idx.clamp(0, (PLAYBACK_SPEEDS.len() - 1) as i32) as usize;
            let new_speed = PLAYBACK_SPEEDS[clamped];
            let changed = (s.playback_speed - new_speed).abs() > 0.005;
            s.playback_speed = new_speed;
            if changed
                && s.is_playing
                && let Some(vp) = s.video_path.clone()
            {
                let ph = s.playhead_ms;
                let stop_at = s.play_stop_at_ms;
                start_playback_session(&mut s, &pb, vp, ph, stop_at);
            }
            let lbl = fmt_speed_label(new_speed);
            let is_fa = s.settings.ui_persian;
            if let Some(u) = uw.upgrade() {
                u.set_playback_speed_idx(clamped as i32);
                u.set_playback_speed_label(SharedString::from(lbl.as_str()));
                if close_after {
                    u.set_speed_picker_open(false);
                }
                if changed {
                    show_toast(
                        &u,
                        if is_fa {
                            format!("سرعت پخش: {lbl} (تُن صدا ثابت)")
                        } else {
                            format!("Playback speed: {lbl} (pitch preserved)")
                        },
                        TOAST_OK,
                    );
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_open_import(move || {
            if let Some(u) = uw.upgrade() {
                let mut s = st.borrow_mut();
                if !u.get_in_editor() {
                    s.import_picked_ref = false;
                    s.import_picked_trans = false;
                }
                if !s.video_online_connecting {
                    u.set_import_status(SharedString::from(""));
                    u.set_import_status_error(false);
                }
                u.set_ffmpeg_status(SharedString::from(ffmpeg_status_label()));
                u.set_import_open(true);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_close_import(move || {
            st.borrow_mut().online_open_when_connected = false;
            if let Some(u) = uw.upgrade() {
                u.set_import_open(false);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_open_export(move || {
            let mut s = st.borrow_mut();
            s.export_txt_copied_until = None;
            if let Some(ref dp) = s.disk_sub_path
                && let Some(parent) = dp.parent()
                && parent.is_dir()
            {
                s.export_folder = parent.to_path_buf();
            }
            if let Some(u) = uw.upgrade() {
                u.set_export_status(SharedString::from(""));
                u.set_export_txt_copied(false);
                sync_to_window(&u, &s);
                refresh_export_txt_preview(&u, &s);
                u.set_export_open(true);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_save_in_place(move || {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            if let Some(dest) = s.disk_sub_path.clone() {
                let fmt_hint = s.disk_sub_format.clone();
                let enc = s.disk_sub_encoding;
                let default_font = s.settings.sub_font_fa.clone();
                match save_subtitle_in_place(&s.ctrl.subtitle, &dest, &fmt_hint, enc, &default_font)
                {
                    Ok(bytes) => {
                        let fname = dest
                            .file_name()
                            .and_then(|f| f.to_str())
                            .unwrap_or(s.file_name.as_str())
                            .to_string();
                        s.file_name = fname.clone();
                        s.project_dirty = false;
                        s.autosave_pending = false;
                        s.save_active_project_snapshot(true);
                        let sz = file_io::fmt_size(bytes);
                        if let Some(u) = uw.upgrade() {
                            u.set_export_ok(true);
                            u.set_export_status(SharedString::from(if is_fa {
                                format!("تغییرات روی فایل اصلی ذخیره شد: {fname} ({sz})")
                            } else {
                                format!("Saved changes to original file: {fname} ({sz})")
                            }));
                            sync_to_window(&u, &s);
                            show_toast(
                                &u,
                                if is_fa {
                                    format!("ذخیره شد روی فایل اصلی: {fname} ({sz})")
                                } else {
                                    format!("Saved: {fname} ({sz})")
                                },
                                TOAST_OK,
                            );
                        }
                    }
                    Err(e) => {
                        if let Some(u) = uw.upgrade() {
                            u.set_export_ok(false);
                            u.set_export_status(SharedString::from(e.as_str()));
                            show_toast(&u, e, TOAST_ERR);
                        }
                    }
                }
            } else {
                // No disk file bound yet (New project, embedded track, or reference-only bilingual draft):
                // Open Save/Export sheet so the user picks name & folder (never overwrites reference file!).
                if s.export_format_idx == 3 {
                    s.export_format_idx = 0;
                }
                s.export_txt_copied_until = None;
                if let Some(u) = uw.upgrade() {
                    if u.get_export_file_name().trim().is_empty() && !s.file_name.is_empty() {
                        u.set_export_file_name(SharedString::from(s.file_name.as_str()));
                    }
                    u.set_export_ok(false);
                    u.set_export_status(SharedString::from(if is_fa {
                        "این زیرنویس هنوز فایل اصلی روی حافظه ندارد — نام و مسیر را انتخاب و ذخیره کنید."
                    } else {
                        "This subtitle has no file on disk yet — choose a name & folder to save it."
                    }));
                    u.set_export_txt_copied(false);
                    sync_to_window(&u, &s);
                    u.set_export_open(true);
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_toggle_rtl_player_punct_preview(move || {
            let mut s = st.borrow_mut();
            s.settings.rtl_player_punct_preview = !s.settings.rtl_player_punct_preview;
            save_settings(&s.settings);
            let on = s.settings.rtl_player_punct_preview;
            let is_fa = s.settings.ui_persian;
            if let Some(u) = uw.upgrade() {
                sync_to_window(&u, &s);
                if u.get_delete_cues_open() {
                    refresh_bulk_delete_ui(&u, &mut s);
                }
                show_toast(
                    &u,
                    if on {
                        if is_fa {
                            "نمایش علائم نگارشی پلیرها روشن شد (فقط پیش‌نمایش)"
                        } else {
                            "Player RTL punctuation preview ON (display only)"
                        }
                    } else if is_fa {
                        "نمایش علائم نگارشی به حالت استاندارد برگشت"
                    } else {
                        "Standard RTL punctuation preview restored"
                    },
                    TOAST_INFO,
                );
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_toggle_show_ref_on_video(move || {
            let mut s = st.borrow_mut();
            s.settings.show_ref_on_video = !s.settings.show_ref_on_video;
            save_settings(&s.settings);
            let on = s.settings.show_ref_on_video;
            let has_ref = s.ref_sub.is_some();
            let is_fa = s.settings.ui_persian;
            if let Some(u) = uw.upgrade() {
                u.set_show_ref_on_video(on);
                sync_video_overlay(&u, &s);
                show_toast(
                    &u,
                    if on {
                        if has_ref {
                            if is_fa {
                                "نمایش هم‌زمان زیرنویس اصلی و ترجمه روی پلیر روشن شد"
                            } else {
                                "Dual subtitles on player ON"
                            }
                        } else if is_fa {
                            "نمایش دوزبانه روشن شد — برای دیدن زبان اصلی، زیرنویس مرجع را وارد کنید"
                        } else {
                            "Dual subtitles ON — attach an original reference subtitle to preview both"
                        }
                    } else if is_fa {
                        "نمایش زیرنویس اصلی روی پلیر خاموش شد"
                    } else {
                        "Dual subtitles on player OFF"
                    },
                    TOAST_INFO,
                );
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_set_ref_video_on_top(move |on_top| {
            let mut s = st.borrow_mut();
            if s.settings.ref_video_on_top == on_top {
                return;
            }
            s.settings.ref_video_on_top = on_top;
            save_settings(&s.settings);
            let is_fa = s.settings.ui_persian;
            if let Some(u) = uw.upgrade() {
                u.set_ref_video_on_top(on_top);
                sync_video_overlay(&u, &s);
                show_toast(
                    &u,
                    if on_top {
                        if is_fa {
                            "چیدمان پلیر: زبان اصلی بالا · فارسی پایین"
                        } else {
                            "Player stack: Original Top · Translation Bottom"
                        }
                    } else if is_fa {
                        "چیدمان پلیر: فارسی بالا · زبان اصلی پایین"
                    } else {
                        "Player stack: Translation Top · Original Bottom"
                    },
                    TOAST_INFO,
                );
            }
        });
    }
    // Bulk / Selective Cue Deletion callbacks
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_open_bulk_delete(move || {
            let mut s = st.borrow_mut();
            let total = s.ctrl.subtitle.cues.len();
            s.bulk_delete_selected_ids.clear();
            s.bulk_delete_filter.clear();
            s.bulk_delete_selected_only = false;
            s.bulk_delete_page = 0;
            let cur_1 = s
                .ctrl
                .subtitle
                .cues
                .iter()
                .position(|c| c.id == s.active_cue_id)
                .map(|i| i + 1)
                .unwrap_or(1)
                .clamp(1, total.max(1));
            let default_to = (cur_1 + 9).min(total.max(1));
            s.bulk_delete_range_from_str = cur_1.to_string();
            s.bulk_delete_range_to_str = default_to.to_string();
            if let Some(u) = uw.upgrade() {
                u.set_delete_cues_filter_text(SharedString::from(""));
                u.set_delete_cues_quick_from(SharedString::from(cur_1.to_string()));
                u.set_delete_cues_quick_to(SharedString::from(default_to.to_string()));
                u.set_delete_cues_range_from(SharedString::from(cur_1.to_string()));
                u.set_delete_cues_range_to(SharedString::from(default_to.to_string()));
                refresh_bulk_delete_ui(&u, &mut s);
                u.set_delete_cues_open(true);
            }
        });
    }
    {
        let uw = ui_weak.clone();
        ui.on_close_bulk_delete(move || {
            if let Some(u) = uw.upgrade() {
                u.set_delete_cues_open(false);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_delete_cues_set_tab(move |tab| {
            let mut s = st.borrow_mut();
            s.bulk_delete_tab = if tab == 1 { 1 } else { 0 };
            if let Some(u) = uw.upgrade() {
                refresh_bulk_delete_ui(&u, &mut s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_delete_cues_filter_changed(move |q| {
            let mut s = st.borrow_mut();
            s.bulk_delete_filter = q.to_string();
            s.bulk_delete_page = 0;
            if let Some(u) = uw.upgrade() {
                refresh_bulk_delete_ui(&u, &mut s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_delete_cues_toggle_selected_only(move || {
            let mut s = st.borrow_mut();
            s.bulk_delete_selected_only = !s.bulk_delete_selected_only;
            s.bulk_delete_page = 0;
            if let Some(u) = uw.upgrade() {
                refresh_bulk_delete_ui(&u, &mut s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_delete_cues_toggle_row(move |cid| {
            let mut s = st.borrow_mut();
            let id = cid as u64;
            if !s.bulk_delete_selected_ids.remove(&id) {
                s.bulk_delete_selected_ids.insert(id);
            }
            if let Some(u) = uw.upgrade() {
                refresh_bulk_delete_ui(&u, &mut s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_delete_cues_select_all_visible(move || {
            let mut s = st.borrow_mut();
            let indices = bulk_delete_filtered_indices(&s);
            let ids: Vec<u64> = indices
                .into_iter()
                .filter_map(|i| s.ctrl.subtitle.cues.get(i).map(|c| c.id))
                .collect();
            for id in ids {
                s.bulk_delete_selected_ids.insert(id);
            }
            if let Some(u) = uw.upgrade() {
                refresh_bulk_delete_ui(&u, &mut s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_delete_cues_deselect_all(move || {
            let mut s = st.borrow_mut();
            s.bulk_delete_selected_ids.clear();
            s.bulk_delete_selected_only = false;
            if let Some(u) = uw.upgrade() {
                refresh_bulk_delete_ui(&u, &mut s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_delete_cues_invert_visible(move || {
            let mut s = st.borrow_mut();
            let indices = bulk_delete_filtered_indices(&s);
            let ids: Vec<u64> = indices
                .into_iter()
                .filter_map(|i| s.ctrl.subtitle.cues.get(i).map(|c| c.id))
                .collect();
            for id in ids {
                if !s.bulk_delete_selected_ids.remove(&id) {
                    s.bulk_delete_selected_ids.insert(id);
                }
            }
            if let Some(u) = uw.upgrade() {
                refresh_bulk_delete_ui(&u, &mut s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_delete_cues_add_quick_range(move |f_str, t_str| {
            let mut s = st.borrow_mut();
            let total = s.ctrl.subtitle.cues.len();
            let is_fa = s.settings.ui_persian;
            match parse_bulk_delete_range(f_str.as_str(), t_str.as_str(), total, is_fa) {
                Ok((from, to)) => {
                    let ids: Vec<u64> = s.ctrl.subtitle.cues[(from - 1)..to]
                        .iter()
                        .map(|c| c.id)
                        .collect();
                    let added = ids.len();
                    for id in ids {
                        s.bulk_delete_selected_ids.insert(id);
                    }
                    if s.bulk_delete_filter.is_empty() && !s.bulk_delete_selected_only {
                        s.bulk_delete_page = (from - 1) / BULK_DELETE_PAGE_SIZE;
                    }
                    if let Some(u) = uw.upgrade() {
                        refresh_bulk_delete_ui(&u, &mut s);
                        show_toast(
                            &u,
                            if is_fa {
                                format!("خطوط #{from} تا #{to} ({added} خط) به انتخاب اضافه شد")
                            } else {
                                format!("Ticked #{from}–#{to} ({added} lines)")
                            },
                            TOAST_INFO,
                        );
                    }
                }
                Err(msg) => {
                    if let Some(u) = uw.upgrade() {
                        show_toast(&u, msg, TOAST_WARN);
                    }
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_delete_cues_prev_page(move || {
            let mut s = st.borrow_mut();
            s.bulk_delete_page = s.bulk_delete_page.saturating_sub(1);
            if let Some(u) = uw.upgrade() {
                refresh_bulk_delete_ui(&u, &mut s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_delete_cues_next_page(move || {
            let mut s = st.borrow_mut();
            s.bulk_delete_page += 1;
            if let Some(u) = uw.upgrade() {
                refresh_bulk_delete_ui(&u, &mut s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_delete_cues_range_changed(move |f_str, t_str| {
            let mut s = st.borrow_mut();
            s.bulk_delete_range_from_str = f_str.to_string();
            s.bulk_delete_range_to_str = t_str.to_string();
            if let Some(u) = uw.upgrade() {
                refresh_bulk_delete_ui(&u, &mut s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_delete_cues_review_range(move |f_str, t_str| {
            let mut s = st.borrow_mut();
            let total = s.ctrl.subtitle.cues.len();
            let is_fa = s.settings.ui_persian;
            match parse_bulk_delete_range(f_str.as_str(), t_str.as_str(), total, is_fa) {
                Ok((from, to)) => {
                    s.bulk_delete_selected_ids.clear();
                    let ids: Vec<u64> = s.ctrl.subtitle.cues[(from - 1)..to]
                        .iter()
                        .map(|c| c.id)
                        .collect();
                    for id in ids {
                        s.bulk_delete_selected_ids.insert(id);
                    }
                    s.bulk_delete_filter.clear();
                    s.bulk_delete_selected_only = false;
                    s.bulk_delete_page = (from - 1) / BULK_DELETE_PAGE_SIZE;
                    s.bulk_delete_tab = 0;
                    if let Some(u) = uw.upgrade() {
                        u.set_delete_cues_filter_text(SharedString::from(""));
                        refresh_bulk_delete_ui(&u, &mut s);
                    }
                }
                Err(msg) => {
                    if let Some(u) = uw.upgrade() {
                        show_toast(&u, msg, TOAST_WARN);
                    }
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_delete_cues_execute_selected(move || {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            if s.lock_timing {
                if let Some(u) = uw.upgrade() {
                    show_locked_toast(&u, is_fa);
                }
                return;
            }
            let ids = s.bulk_delete_selected_ids.clone();
            let cur_active = s.active_cue_id;
            let (deleted, next_active) = s.ctrl.delete_cues_by_ids(&ids, cur_active);
            if deleted == 0 {
                if let Some(u) = uw.upgrade() {
                    show_toast(
                        &u,
                        if is_fa {
                            "خطی برای حذف انتخاب نشده است"
                        } else {
                            "No lines selected to delete"
                        },
                        TOAST_WARN,
                    );
                }
                return;
            }
            s.bulk_delete_selected_ids.clear();
            s.text_edit_checkpoint_cue = None;
            s.active_cue_id = next_active.unwrap_or(0);
            if let Some(active) = s.ctrl.subtitle.cues.iter().find(|c| c.id == s.active_cue_id) {
                s.playhead_ms = active.start.as_millis_rounded();
                if !s.is_playing
                    && let Some(ref vp) = s.video_path
                {
                    spawn_video_frame_fetch(
                        uw.clone(),
                        vp.clone(),
                        s.playhead_ms,
                        s.video_w,
                        s.video_h,
                    );
                }
            }
            s.pending_style = None;
            s.mark_dirty();
            if let Some(u) = uw.upgrade() {
                u.set_delete_cues_open(false);
                sync_to_window(&u, &s);
                request_browse_scroll_to_active(&u, &mut s);
                if u.get_search_open() {
                    refresh_search_ui(&u, &s);
                }
                show_toast(
                    &u,
                    if is_fa {
                        format!("{deleted} خط حذف شد (قابل بازگشت با Undo)")
                    } else {
                        format!("Deleted {deleted} lines (Undo available)")
                    },
                    TOAST_OK,
                );
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_delete_cues_execute_range(move |f_str, t_str| {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            if s.lock_timing {
                if let Some(u) = uw.upgrade() {
                    show_locked_toast(&u, is_fa);
                }
                return;
            }
            let total = s.ctrl.subtitle.cues.len();
            match parse_bulk_delete_range(f_str.as_str(), t_str.as_str(), total, is_fa) {
                Ok((from, to)) => {
                    let cur_active = s.active_cue_id;
                    let (deleted, next_active) = s.ctrl.delete_cue_range(from, to, cur_active);
                    if deleted == 0 {
                        return;
                    }
                    s.bulk_delete_selected_ids.clear();
                    s.text_edit_checkpoint_cue = None;
                    s.active_cue_id = next_active.unwrap_or(0);
                    if let Some(active) =
                        s.ctrl.subtitle.cues.iter().find(|c| c.id == s.active_cue_id)
                    {
                        s.playhead_ms = active.start.as_millis_rounded();
                        if !s.is_playing
                            && let Some(ref vp) = s.video_path
                        {
                            spawn_video_frame_fetch(
                                uw.clone(),
                                vp.clone(),
                                s.playhead_ms,
                                s.video_w,
                                s.video_h,
                            );
                        }
                    }
                    s.pending_style = None;
                    s.mark_dirty();
                    if let Some(u) = uw.upgrade() {
                        u.set_delete_cues_open(false);
                        sync_to_window(&u, &s);
                        request_browse_scroll_to_active(&u, &mut s);
                        if u.get_search_open() {
                            refresh_search_ui(&u, &s);
                        }
                        show_toast(
                            &u,
                            if is_fa {
                                format!("خطوط #{from} تا #{to} ({deleted} خط) حذف شد — قابل بازگشت با Undo")
                            } else {
                                format!("Deleted lines #{from}–#{to} ({deleted} cues) — Undo available")
                            },
                            TOAST_OK,
                        );
                    }
                }
                Err(msg) => {
                    if let Some(u) = uw.upgrade() {
                        show_toast(&u, msg, TOAST_WARN);
                    }
                }
            }
        });
    }
    {
        let uw = ui_weak.clone();
        ui.on_close_export(move || {
            if let Some(u) = uw.upgrade() {
                u.set_export_open(false);
            }
        });
    }
    {
        let uw = ui_weak.clone();
        ui.on_open_sync(move || {
            if let Some(u) = uw.upgrade() {
                u.set_sync_status(SharedString::from(""));
                u.set_sync_is_error(false);
                u.set_sync_open(true);
            }
        });
    }
    {
        let uw = ui_weak.clone();
        ui.on_close_sync(move || {
            if let Some(u) = uw.upgrade() {
                u.set_sync_open(false);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_open_search(move || {
            let s = st.borrow();
            if let Some(u) = uw.upgrade() {
                u.set_search_status(SharedString::from(""));
                refresh_search_ui(&u, &s);
                u.set_search_open(true);
            }
        });
    }
    {
        let uw = ui_weak.clone();
        ui.on_close_search(move || {
            if let Some(u) = uw.upgrade() {
                u.set_search_open(false);
            }
        });
    }
    // ── Go-to-Line / Timecode Navigation ────────────────────────────────────
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_open_goto(move || {
            let s = st.borrow();
            if s.ctrl.subtitle.cues.is_empty() {
                return;
            }
            if let Some(u) = uw.upgrade() {
                u.set_goto_mode(0);
                u.set_goto_query(SharedString::from(""));
                u.set_goto_error(SharedString::from(""));
                u.set_goto_open(true);
            }
        });
    }
    {
        let uw = ui_weak.clone();
        ui.on_close_goto(move || {
            if let Some(u) = uw.upgrade() {
                u.set_goto_open(false);
                u.set_goto_error(SharedString::from(""));
                u.invoke_focus_root();
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let pb = Rc::clone(&playback);
        let uw = ui_weak.clone();
        ui.on_goto_submit(move |raw| {
            let mut s = st.borrow_mut();
            let Some(u) = uw.upgrade() else {
                return;
            };
            if let Some(idx) = resolve_goto_target(raw.as_str(), &s.ctrl.subtitle.cues) {
                jump_to_cue_index(&u, &mut s, &pb, &uw, idx);
            } else {
                let err = if s.settings.ui_persian {
                    format!(
                        "شماره خط معتبر (۱ تا {}) یا تایم‌کد (مثل 45:20) وارد کنید",
                        s.ctrl.subtitle.cues.len()
                    )
                } else {
                    format!(
                        "Enter a valid line (1–{}) or timecode (e.g. 45:20)",
                        s.ctrl.subtitle.cues.len()
                    )
                };
                u.set_goto_error(SharedString::from(err));
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let pb = Rc::clone(&playback);
        let uw = ui_weak.clone();
        ui.on_goto_first(move || {
            let mut s = st.borrow_mut();
            if let Some(u) = uw.upgrade()
                && !s.ctrl.subtitle.cues.is_empty()
            {
                jump_to_cue_index(&u, &mut s, &pb, &uw, 0);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let pb = Rc::clone(&playback);
        let uw = ui_weak.clone();
        ui.on_goto_last(move || {
            let mut s = st.borrow_mut();
            if let Some(u) = uw.upgrade()
                && !s.ctrl.subtitle.cues.is_empty()
            {
                let last = s.ctrl.subtitle.cues.len() - 1;
                jump_to_cue_index(&u, &mut s, &pb, &uw, last);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let pb = Rc::clone(&playback);
        let uw = ui_weak.clone();
        ui.on_goto_first_untranslated(move || {
            let mut s = st.borrow_mut();
            let Some(u) = uw.upgrade() else {
                return;
            };
            if let Some(idx) = find_first_untranslated_cue(&s.ctrl.subtitle.cues) {
                jump_to_cue_index(&u, &mut s, &pb, &uw, idx);
            } else {
                u.set_goto_open(false);
                u.invoke_focus_root();
                let msg = if s.settings.ui_persian {
                    "همه خطوط ترجمه شده‌اند!"
                } else {
                    "All subtitle lines are translated!"
                };
                show_toast(&u, msg, 1);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_search_query_changed(move |find_s, repl_s| {
            let mut s = st.borrow_mut();
            let new_pat = find_s.to_string();
            // Clear manual checkbox exclusions only when the search pattern itself changes,
            // preserving user selections while they tweak the replacement wording!
            if s.search_query.pattern != new_pat {
                s.search_excluded_ids.clear();
            }
            s.search_query.pattern = new_pat;
            s.search_query.replacement = repl_s.to_string();
            if let Some(u) = uw.upgrade() {
                u.set_search_status(SharedString::from(""));
                refresh_search_ui(&u, &s);
            }
        });
    }
    macro_rules! wire_search_toggle {
        ($cb:ident, $field:ident) => {{
            let st = Rc::clone(&state);
            let uw = ui_weak.clone();
            ui.$cb(move || {
                let mut s = st.borrow_mut();
                s.search_query.$field = !s.search_query.$field;
                s.search_excluded_ids.clear();
                if let Some(u) = uw.upgrade() {
                    u.set_search_status(SharedString::from(""));
                    refresh_search_ui(&u, &s);
                }
            });
        }};
    }
    wire_search_toggle!(on_search_toggle_regex, use_regex);
    wire_search_toggle!(on_search_toggle_case, case_sensitive);
    wire_search_toggle!(on_search_toggle_whole_word, whole_word);
    wire_search_toggle!(on_search_toggle_ignore_tags, ignore_tags);
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_search_apply_preset(move |preset| {
            let mut s = st.borrow_mut();
            let (pat, repl, regex, ignore_tags) = match preset {
                0 => (r"\[[^\]]*\]\s*|\([^)]*\)\s*", "", true, true), // Clean SDH [...] / (...)
                1 => (r"<[^>]+>|\{[^}]+\}", "", true, false),         // Strip HTML/ASS tags
                2 => (r"می ([^\s<>{}]+)", "می\u{200C}$1", true, true), // Persian ZWNJ می -> می‌
                _ => (r"[ \t]{2,}", " ", true, true),                 // Collapse extra spaces
            };
            s.search_query.pattern = pat.to_string();
            s.search_query.replacement = repl.to_string();
            s.search_query.use_regex = regex;
            s.search_query.case_sensitive = false;
            s.search_query.whole_word = false;
            s.search_query.ignore_tags = ignore_tags;
            s.search_excluded_ids.clear();
            if let Some(u) = uw.upgrade() {
                u.set_search_find_text(SharedString::from(pat));
                u.set_search_replace_text(SharedString::from(repl));
                u.set_search_status(SharedString::from(""));
                refresh_search_ui(&u, &s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_search_toggle_hit_selected(move |cue_id| {
            let mut s = st.borrow_mut();
            let id = cue_id.max(0) as u64;
            if !s.search_excluded_ids.remove(&id) {
                s.search_excluded_ids.insert(id);
            }
            if let Some(u) = uw.upgrade() {
                refresh_search_ui(&u, &s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_search_select_all_hits(move || {
            let mut s = st.borrow_mut();
            s.search_excluded_ids.clear();
            if let Some(u) = uw.upgrade() {
                refresh_search_ui(&u, &s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_search_deselect_all_hits(move || {
            let mut s = st.borrow_mut();
            if let Ok(report) = s.ctrl.search_preview(&s.search_query) {
                s.search_excluded_ids = report.hits.into_iter().map(|h| h.cue_id).collect();
            }
            if let Some(u) = uw.upgrade() {
                refresh_search_ui(&u, &s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_search_invert_hit_selection(move || {
            let mut s = st.borrow_mut();
            if let Ok(report) = s.ctrl.search_preview(&s.search_query) {
                let mut next = BTreeSet::new();
                for h in report.hits {
                    if !s.search_excluded_ids.contains(&h.cue_id) {
                        next.insert(h.cue_id);
                    }
                }
                s.search_excluded_ids = next;
            }
            if let Some(u) = uw.upgrade() {
                refresh_search_ui(&u, &s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_search_replace_all(move || {
            let mut s = st.borrow_mut();
            let q = s.search_query.clone();
            let excluded = s.search_excluded_ids.clone();
            let is_fa = s.settings.ui_persian;
            match s.ctrl.replace_selected_with_query(&q, &excluded) {
                Ok((occ, cues)) => {
                    if occ > 0 {
                        s.search_excluded_ids.clear();
                        s.mark_dirty();
                    }
                    if let Some(u) = uw.upgrade() {
                        u.set_search_is_error(false);
                        u.set_search_status(SharedString::from(if occ == 0 {
                            if is_fa {
                                "تغییری نیاز نبود".to_string()
                            } else {
                                "No changes needed".to_string()
                            }
                        } else if is_fa {
                            format!("{occ} مورد در {cues} خط جایگزین شد (Undo فعال است)")
                        } else {
                            format!("Replaced {occ} occurrence(s) in {cues} cue(s) (Undo available)")
                        }));
                        sync_to_window(&u, &s);
                        refresh_search_ui(&u, &s);
                        if occ > 0 {
                            show_toast(
                                &u,
                                if is_fa {
                                    format!("{occ} مورد در {cues} خط جایگزین شد")
                                } else {
                                    format!("Replaced {occ} in {cues} cue(s)")
                                },
                                TOAST_OK,
                            );
                        }
                    }
                }
                Err(e) => {
                    if let Some(u) = uw.upgrade() {
                        u.set_search_is_error(true);
                        u.set_search_status(SharedString::from(e));
                    }
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let pb = Rc::clone(&playback);
        let uw = ui_weak.clone();
        ui.on_search_jump_to_hit(move |cue_id| {
            let mut s = st.borrow_mut();
            let target_id = cue_id as u64;
            let found = s
                .ctrl
                .subtitle
                .cues
                .iter()
                .enumerate()
                .find(|(_, c)| c.id == target_id)
                .map(|(idx, c)| (idx, c.text.trim().is_empty(), c.start.as_millis_rounded()));
            if let Some((idx, is_empty, start_ms)) = found {
                let has_qc = s.cached_sev_map.borrow().contains_key(&(idx + 1));
                if (s.browse_filter == 1 && !is_empty) || (s.browse_filter == 2 && !has_qc) {
                    s.browse_filter = 0;
                }
                s.playhead_ms = start_ms;
            }
            s.active_cue_id = target_id;
            s.text_edit_checkpoint_cue = None;
            if s.is_playing {
                if let Some(vp) = s.video_path.clone() {
                    let ph = s.playhead_ms;
                    start_playback_session(&mut s, &pb, vp, ph, None);
                }
            } else if let Some(ref vp) = s.video_path {
                spawn_video_frame_fetch(uw.clone(), vp.clone(), s.playhead_ms, s.video_w, s.video_h);
            }
            if let Some(u) = uw.upgrade() {
                u.set_search_open(false);
                sync_to_window(&u, &s);
                request_browse_scroll_to_active(&u, &mut s);
            }
        });
    }
    wire!(on_sync_set_scope, |s: &mut UiState, scope: i32| {
        s.shift_scope = scope;
    });
    {
        let st = Rc::clone(&state);
        let pb = Rc::clone(&playback);
        let uw = ui_weak.clone();
        ui.on_sync_apply_shift(move |delta_ms| {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            if s.lock_timing {
                if let Some(u) = uw.upgrade() {
                    show_locked_toast(&u, is_fa);
                }
                return;
            }
            if s.ctrl.subtitle.cues.is_empty() {
                if let Some(u) = uw.upgrade() {
                    u.set_sync_is_error(true);
                    u.set_sync_status(SharedString::from(if is_fa {
                        "هیچ خط زیرنویسی برای جابه‌جایی وجود ندارد"
                    } else {
                        "No subtitle cues to shift"
                    }));
                }
                return;
            }
            let scope = s.shift_scope;
            let active_id = s.active_cue_id;
            let n = s.ctrl.shift_scope_ms(scope, active_id, delta_ms as i64);
            if n > 0 {
                s.mark_dirty();
            }
            if let Some(c) = s.ctrl.subtitle.cues.iter().find(|c| c.id == s.active_cue_id) {
                s.playhead_ms = c.start.as_millis_rounded();
            }
            if s.is_playing {
                if let Some(vp) = s.video_path.clone() {
                    let ph = s.playhead_ms;
                    start_playback_session(&mut s, &pb, vp, ph, None);
                }
            } else if let Some(ref vp) = s.video_path {
                spawn_video_frame_fetch(uw.clone(), vp.clone(), s.playhead_ms, s.video_w, s.video_h);
            }
            if let Some(u) = uw.upgrade() {
                let sign = if delta_ms >= 0 { "+" } else { "" };
                let msg = if is_fa {
                    format!("{n} خط به اندازه {sign}{delta_ms}ms جابه‌جا شد")
                } else {
                    format!("Shifted {n} cue(s) by {sign}{delta_ms} ms")
                };
                u.set_sync_is_error(false);
                u.set_sync_status(SharedString::from(msg.as_str()));
                sync_to_window(&u, &s);
                show_toast(&u, msg, TOAST_OK);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let pb = Rc::clone(&playback);
        let uw = ui_weak.clone();
        ui.on_sync_apply_custom_shift(move |ms_str, forward| {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            let norm = normalize_numerals(ms_str.as_str());
            let Ok(raw) = norm.trim().parse::<i64>() else {
                if let Some(u) = uw.upgrade() {
                    u.set_sync_is_error(true);
                    u.set_sync_status(SharedString::from(if is_fa {
                        "یک عدد معتبر بر حسب میلی‌ثانیه وارد کنید"
                    } else {
                        "Enter a valid number in milliseconds"
                    }));
                }
                return;
            };
            let mag = raw.saturating_abs();
            let delta = if forward { mag } else { mag.saturating_neg() };
            if s.lock_timing {
                if let Some(u) = uw.upgrade() {
                    show_locked_toast(&u, is_fa);
                }
                return;
            }
            if s.ctrl.subtitle.cues.is_empty() {
                if let Some(u) = uw.upgrade() {
                    u.set_sync_is_error(true);
                    u.set_sync_status(SharedString::from(if is_fa {
                        "هیچ خط زیرنویسی برای جابه‌جایی وجود ندارد"
                    } else {
                        "No subtitle cues to shift"
                    }));
                }
                return;
            }
            let scope = s.shift_scope;
            let active_id = s.active_cue_id;
            let n = s.ctrl.shift_scope_ms(scope, active_id, delta);
            if n > 0 {
                s.mark_dirty();
            }
            if let Some(c) = s.ctrl.subtitle.cues.iter().find(|c| c.id == s.active_cue_id) {
                s.playhead_ms = c.start.as_millis_rounded();
            }
            if s.is_playing {
                if let Some(vp) = s.video_path.clone() {
                    let ph = s.playhead_ms;
                    start_playback_session(&mut s, &pb, vp, ph, None);
                }
            } else if let Some(ref vp) = s.video_path {
                spawn_video_frame_fetch(uw.clone(), vp.clone(), s.playhead_ms, s.video_w, s.video_h);
            }
            if let Some(u) = uw.upgrade() {
                let sign = if delta >= 0 { "+" } else { "" };
                let msg = if is_fa {
                    format!("{n} خط به اندازه {sign}{delta}ms جابه‌جا شد")
                } else {
                    format!("Shifted {n} cue(s) by {sign}{delta} ms")
                };
                u.set_sync_is_error(false);
                u.set_sync_status(SharedString::from(msg.as_str()));
                sync_to_window(&u, &s);
                show_toast(&u, msg, TOAST_OK);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let pb = Rc::clone(&playback);
        let uw = ui_weak.clone();
        ui.on_sync_convert_fps(move |preset| {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            if s.lock_timing {
                if let Some(u) = uw.upgrade() {
                    show_locked_toast(&u, is_fa);
                }
                return;
            }
            if s.ctrl.subtitle.cues.is_empty() {
                if let Some(u) = uw.upgrade() {
                    u.set_sync_is_error(true);
                    u.set_sync_status(SharedString::from(if is_fa {
                        "هیچ خط زیرنویسی برای تبدیل FPS وجود ندارد"
                    } else {
                        "No subtitle cues to convert"
                    }));
                }
                return;
            }
            let (from, to, label) = match preset {
                0 => (FrameRate::FPS_23_976, FrameRate::FPS_25, "23.976 → 25 fps"),
                1 => (FrameRate::FPS_25, FrameRate::FPS_23_976, "25 → 23.976 fps"),
                2 => (FrameRate::FPS_23_976, FrameRate::FPS_24, "23.976 → 24 fps"),
                3 => (FrameRate::FPS_24, FrameRate::FPS_23_976, "24 → 23.976 fps"),
                4 => (FrameRate::FPS_25, FrameRate::FPS_29_97_NDF, "25 → 29.97 fps"),
                _ => (FrameRate::FPS_29_97_NDF, FrameRate::FPS_25, "29.97 → 25 fps"),
            };
            let (msg, ok) = match s.ctrl.convert_fps(from, to) {
                Ok(()) => {
                    s.mark_dirty();
                    (
                        if is_fa {
                            format!("تبدیل FPS انجام شد ({label})")
                        } else {
                            format!("Converted FPS ({label})")
                        },
                        true,
                    )
                }
                Err(e) => (
                    if is_fa {
                        format!("خطای تبدیل FPS: {e}")
                    } else {
                        format!("FPS error: {e}")
                    },
                    false,
                ),
            };
            if ok {
                if let Some(c) = s.ctrl.subtitle.cues.iter().find(|c| c.id == s.active_cue_id) {
                    s.playhead_ms = c.start.as_millis_rounded();
                }
                if s.is_playing {
                    if let Some(vp) = s.video_path.clone() {
                        let ph = s.playhead_ms;
                        start_playback_session(&mut s, &pb, vp, ph, None);
                    }
                } else if let Some(ref vp) = s.video_path {
                    spawn_video_frame_fetch(
                        uw.clone(),
                        vp.clone(),
                        s.playhead_ms,
                        s.video_w,
                        s.video_h,
                    );
                }
            }
            if let Some(u) = uw.upgrade() {
                u.set_sync_is_error(!ok);
                u.set_sync_status(SharedString::from(msg.as_str()));
                sync_to_window(&u, &s);
                if ok {
                    show_toast(&u, msg, TOAST_OK);
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_sync_fix_overlaps(move || {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            if s.lock_timing {
                if let Some(u) = uw.upgrade() {
                    show_locked_toast(&u, is_fa);
                }
                return;
            }
            let fixed = s.ctrl.fix_overlaps();
            if fixed > 0 {
                s.mark_dirty();
            }
            let msg = if is_fa {
                if fixed > 0 {
                    format!("{fixed} هم‌پوشانی زمانی رفع شد")
                } else {
                    "هم‌پوشانی زمانی یافت نشد ✓".to_string()
                }
            } else if fixed > 0 {
                format!("Fixed {fixed} overlapping cue(s)")
            } else {
                "No timing overlaps found ✓".to_string()
            };
            if let Some(u) = uw.upgrade() {
                u.set_sync_is_error(false);
                u.set_sync_status(SharedString::from(msg.as_str()));
                sync_to_window(&u, &s);
                show_toast(&u, msg, TOAST_OK);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_sync_merge_next(move || {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            if s.lock_timing {
                if let Some(u) = uw.upgrade() {
                    show_locked_toast(&u, is_fa);
                }
                return;
            }
            let (msg, ok) = if let Some(idx) = s.ctrl.subtitle.cues.iter().position(|c| c.id == s.active_cue_id) {
                match s.ctrl.merge_next(idx, false) {
                    Ok(()) => {
                        s.pending_style = None;
                        s.text_edit_checkpoint_cue = None;
                        s.mark_dirty();
                        (
                            if is_fa {
                                "با خط بعدی ادغام شد".to_string()
                            } else {
                                "Merged active cue with next".to_string()
                            },
                            true,
                        )
                    }
                    Err(e) => (
                        if is_fa {
                            format!("خطای ادغام: {e}")
                        } else {
                            format!("Merge error: {e}")
                        },
                        false,
                    ),
                }
            } else {
                (
                    if is_fa {
                        "خط فعالی انتخاب نشده است".to_string()
                    } else {
                        "No active cue".to_string()
                    },
                    false,
                )
            };
            if let Some(u) = uw.upgrade() {
                u.set_sync_is_error(!ok);
                u.set_sync_status(SharedString::from(msg.as_str()));
                sync_to_window(&u, &s);
                if ok {
                    show_toast(&u, msg, TOAST_OK);
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let pb = Rc::clone(&playback);
        let uw = ui_weak.clone();
        ui.on_sync_delete_active(move || {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            if s.lock_timing {
                if let Some(u) = uw.upgrade() {
                    show_locked_toast(&u, is_fa);
                }
                return;
            }
            let id = s.active_cue_id;
            if !s.ctrl.subtitle.cues.iter().any(|c| c.id == id) {
                if let Some(u) = uw.upgrade() {
                    u.set_sync_is_error(true);
                    u.set_sync_status(SharedString::from(if is_fa {
                        "خط فعالی برای حذف وجود ندارد"
                    } else {
                        "No active cue to delete"
                    }));
                }
                return;
            }
            if let Some(next_id) = s.ctrl.delete_cue(id) {
                s.active_cue_id = next_id;
            } else {
                s.active_cue_id = 0;
            }
            s.pending_style = None;
            s.text_edit_checkpoint_cue = None;
            if let Some(active) = s.ctrl.subtitle.cues.iter().find(|c| c.id == s.active_cue_id) {
                s.playhead_ms = active.start.as_millis_rounded();
                if s.is_playing {
                    if let Some(vp) = s.video_path.clone() {
                        let ph = s.playhead_ms;
                        start_playback_session(&mut s, &pb, vp, ph, None);
                    }
                } else if let Some(ref vp) = s.video_path {
                    spawn_video_frame_fetch(
                        uw.clone(),
                        vp.clone(),
                        s.playhead_ms,
                        s.video_w,
                        s.video_h,
                    );
                }
            }
            s.mark_dirty();
            let msg = if is_fa {
                "خط فعال حذف شد (قابل بازگشت)"
            } else {
                "Active cue deleted (Undo available)"
            };
            if let Some(u) = uw.upgrade() {
                u.set_sync_is_error(false);
                u.set_sync_status(SharedString::from(msg));
                sync_to_window(&u, &s);
                request_browse_scroll_to_active(&u, &mut s);
                show_toast(&u, msg, TOAST_INFO);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_nudge_start(move |delta_ms| {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            if s.lock_timing {
                if let Some(u) = uw.upgrade() {
                    show_locked_toast(&u, is_fa);
                }
                return;
            }
            let id = s.active_cue_id;
            if s.ctrl.nudge_cue_start(id, delta_ms as i64) {
                s.mark_dirty();
                if let Some(c) = s.ctrl.subtitle.cues.iter().find(|c| c.id == id) {
                    s.playhead_ms = c.start.as_millis_rounded();
                }
                if let Some(ref vp) = s.video_path {
                    spawn_video_frame_fetch(uw.clone(), vp.clone(), s.playhead_ms, s.video_w, s.video_h);
                }
                if let Some(u) = uw.upgrade() {
                    sync_active_cue_row_in_place(&u, &s);
                    sync_active_cue_fast(&u, &s, id);
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_nudge_end(move |delta_ms| {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            if s.lock_timing {
                if let Some(u) = uw.upgrade() {
                    show_locked_toast(&u, is_fa);
                }
                return;
            }
            let id = s.active_cue_id;
            if s.ctrl.nudge_cue_end(id, delta_ms as i64) {
                s.mark_dirty();
                if let Some(c) = s.ctrl.subtitle.cues.iter().find(|c| c.id == id) {
                    s.playhead_ms = c.end.as_millis_rounded();
                }
                if let Some(ref vp) = s.video_path {
                    spawn_video_frame_fetch(uw.clone(), vp.clone(), s.playhead_ms, s.video_w, s.video_h);
                }
                if let Some(u) = uw.upgrade() {
                    sync_active_cue_row_in_place(&u, &s);
                    sync_active_cue_fast(&u, &s, id);
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_set_start_playhead(move || {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            if s.lock_timing {
                if let Some(u) = uw.upgrade() {
                    show_locked_toast(&u, is_fa);
                }
                return;
            }
            let id = s.active_cue_id;
            let ph = s.playhead_ms;
            if s.ctrl.set_cue_start_ms(id, ph) {
                s.mark_dirty();
                if let Some(u) = uw.upgrade() {
                    sync_active_cue_row_in_place(&u, &s);
                    sync_active_cue_fast(&u, &s, id);
                    show_toast(
                        &u,
                        if is_fa {
                            "زمان شروع روی مکان‌نما تنظیم شد"
                        } else {
                            "Start set to playhead"
                        },
                        TOAST_OK,
                    );
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_set_end_playhead(move || {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            if s.lock_timing {
                if let Some(u) = uw.upgrade() {
                    show_locked_toast(&u, is_fa);
                }
                return;
            }
            let id = s.active_cue_id;
            let ph = s.playhead_ms;
            if s.ctrl.set_cue_end_ms(id, ph) {
                s.mark_dirty();
                if let Some(u) = uw.upgrade() {
                    sync_active_cue_row_in_place(&u, &s);
                    sync_active_cue_fast(&u, &s, id);
                    show_toast(
                        &u,
                        if is_fa {
                            "زمان پایان روی مکان‌نما تنظیم شد"
                        } else {
                            "End set to playhead"
                        },
                        TOAST_OK,
                    );
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let pb = Rc::clone(&playback);
        let so = Arc::clone(&shared_online_connect);
        let og = Arc::clone(&online_gen);
        let wg = Arc::clone(&waveform_gen);
        let uw = ui_weak.clone();
        ui.on_open_imported_project(move || {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            // If user pasted an online link and pressed "Open in Editor" directly without first
            // pressing "Check & Stream Online", connect automatically and open once verified!
            if let Some(u) = uw.upgrade()
                && u.get_video_source_mode() == 1
            {
                let raw_url = u.get_online_url_input().trim().to_string();
                let (clean_url, _) = extract_url_credentials(&raw_url);
                let already_connected = s.video_is_online
                    && s.video_path.is_some()
                    && !clean_url.is_empty()
                    && s.video_online_url == clean_url;
                if !raw_url.is_empty() && !already_connected {
                    if s.is_playing {
                        stop_playback_session(&mut s, &pb);
                    }
                    wg.fetch_add(1, Ordering::SeqCst);
                    let headers = OnlineStreamHeaders {
                        referer: u.get_online_referer_input().to_string(),
                        cookie: u.get_online_cookie_input().to_string(),
                        user_agent: u.get_online_ua_input().to_string(),
                        username: u.get_online_username_input().to_string(),
                        password: u.get_online_password_input().to_string(),
                    };
                    s.video_online_headers = headers.clone();
                    s.video_online_connecting = true;
                    s.online_open_when_connected = true;
                    let quality = s.settings.playback_quality;
                    u.set_import_status_error(false);
                    u.set_import_status(SharedString::from(if is_fa {
                        "در حال بررسی لینک و اتصال..."
                    } else {
                        "Probing URL & connecting..."
                    }));
                    u.set_online_connecting(true);
                    spawn_online_connect_job(
                        raw_url,
                        headers,
                        quality,
                        false,
                        Arc::clone(&so),
                        Arc::clone(&og),
                    );
                    return;
                }
            }
            let ref_only = s.import_picked_ref && !s.import_picked_trans;
            if ref_only && s.ref_sub.is_some() {
                s.mobile_tab = 1; // Jump straight into Translate with Reference card visible!
                s.browse_filter = 0;
            }
            if let Some(u) = uw.upgrade() {
                u.set_import_open(false);
                u.set_in_editor(true);
                sync_to_window(&u, &s);
                if !ref_only {
                    request_browse_scroll_to_active(&u, &mut s);
                }
            }
        });
    }
    {
        let uw = ui_weak.clone();
        ui.on_grant_storage(move || {
            let (msg, is_err) = match ensure_android_storage_access() {
                Ok(true) => ("Storage access granted".to_string(), false),
                Ok(false) => ("Enable All Files Access, then return here".to_string(), false),
                Err(e) => (e, true),
            };
            if let Some(u) = uw.upgrade() {
                u.set_import_status_error(is_err);
                u.set_import_status(SharedString::from(msg));
            }
        });
    }

    // File Browser openers for Video / Reference Sub / Translated Sub / Export Folder
    // Uses native Windows/macOS OS Explorer dialogs (`rfd`) when available, falling back
    // seamlessly to the built-in `FileBrowserSheet` on Android & Linux.
    macro_rules! open_browser_for {
        ($cb:ident, $purpose:expr) => {{
            let st = Rc::clone(&state);
            let uw = ui_weak.clone();
            let bsg = Arc::clone(&browser_search_gen);
            ui.$cb(move || {
                let _ = ensure_android_storage_access();
                bsg.fetch_add(1, Ordering::SeqCst);
                let (title, start_dir) = {
                    let mut s = st.borrow_mut();
                    s.browse_purpose = $purpose;
                    s.browser_search_query.clear();
                    (
                        browse_purpose_title($purpose, s.settings.ui_persian),
                        s.browser_dir.clone(),
                    )
                };
                if $purpose.is_folder_mode() {
                    if let Some(picked) = pick_native_folder(title, &start_dir) {
                        if let Some(folder) = picked {
                            st.borrow_mut().browser_dir = folder.clone();
                            if let Some(u) = uw.upgrade() {
                                u.invoke_browser_confirm_folder(SharedString::from(
                                    folder.to_string_lossy().as_ref(),
                                ));
                            }
                        }
                        return;
                    }
                } else if let Some(picked) = pick_native_file(title, $purpose, &start_dir) {
                    if let Some(file) = picked {
                        if let Some(parent) = file.parent() {
                            st.borrow_mut().browser_dir = parent.to_path_buf();
                        }
                        if let Some(u) = uw.upgrade() {
                            u.invoke_browser_select_entry(
                                SharedString::from(file.to_string_lossy().as_ref()),
                                false,
                            );
                        }
                    }
                    return;
                }
                let s = st.borrow();
                if let Some(u) = uw.upgrade() {
                    u.set_browser_search_busy(false);
                    u.set_browser_search_status(SharedString::from(""));
                    refresh_browser_ui(&u, &s);
                    u.set_browser_open(true);
                }
            });
        }};
    }
    open_browser_for!(on_pick_video, BrowsePurpose::Video);
    {
        let st = Rc::clone(&state);
        let wg = Arc::clone(&waveform_gen);
        let uw = ui_weak.clone();
        ui.on_toggle_online_waveform(move || {
            let mut s = st.borrow_mut();
            s.online_wf_enabled = !s.online_wf_enabled;
            let enabled = s.online_wf_enabled;
            let is_fa = s.settings.ui_persian;
            if enabled {
                s.online_wf_last_req_ms = -1;
                s.online_wf_pending_since = None;
            } else {
                wg.fetch_add(1, Ordering::SeqCst);
                s.online_wf_loading = false;
                s.online_wf_pending_since = None;
                s.online_wf_start_ms = 0;
                s.online_wf_end_ms = 0;
                s.real_waveform = None;
                s.real_vad.clear();
            }
            if let Some(u) = uw.upgrade() {
                u.set_online_wf_enabled(enabled);
                u.set_online_wf_loading(s.online_wf_loading);
                u.set_has_waveform(s.real_waveform.is_some());
                sync_waveform_fast(&u, &s);
                show_toast(
                    &u,
                    if enabled {
                        if is_fa {
                            "موج صدای آنلاین (±20s) روشن شد"
                        } else {
                            "Online ±20s waveform enabled"
                        }
                    } else if is_fa {
                        "موج صدای آنلاین خاموش شد"
                    } else {
                        "Online ±20s waveform disabled"
                    },
                    TOAST_INFO,
                );
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let pb = Rc::clone(&playback);
        let wg = Arc::clone(&waveform_gen);
        let so = Arc::clone(&shared_online_connect);
        let og = Arc::clone(&online_gen);
        let uw = ui_weak.clone();
        ui.on_connect_online_video(move |raw_url, referer, cookie, ua, username, password| {
            let url = raw_url.trim().to_string();
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            if url.is_empty() {
                if let Some(u) = uw.upgrade() {
                    u.set_import_status_error(true);
                    u.set_import_status(SharedString::from(if is_fa {
                        "لطفاً لینک ویدیو را وارد کنید"
                    } else {
                        "Please enter a video URL"
                    }));
                }
                return;
            }
            if s.is_playing {
                stop_playback_session(&mut s, &pb);
            }
            wg.fetch_add(1, Ordering::SeqCst);
            let headers = OnlineStreamHeaders {
                referer: referer.to_string(),
                cookie: cookie.to_string(),
                user_agent: ua.to_string(),
                username: username.to_string(),
                password: password.to_string(),
            };
            s.video_online_headers = headers.clone();
            s.video_online_connecting = true;
            s.online_open_when_connected = false;
            let quality = s.settings.playback_quality;
            if let Some(u) = uw.upgrade() {
                u.set_import_status_error(false);
                u.set_import_status(SharedString::from(if is_fa {
                    "در حال بررسی لینک و اتصال..."
                } else {
                    "Probing URL & connecting..."
                }));
                u.set_online_connecting(true);
            }
            spawn_online_connect_job(
                url,
                headers,
                quality,
                false,
                Arc::clone(&so),
                Arc::clone(&og),
            );
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_cancel_online_auth(move || {
            let mut s = st.borrow_mut();
            s.online_auth_required = false;
            s.online_auth_realm.clear();
            s.online_open_when_connected = false;
            s.video_online_headers.username.clear();
            s.video_online_headers.password.clear();
            if let Some(u) = uw.upgrade() {
                u.set_online_auth_required(false);
                u.set_online_auth_realm(SharedString::from(""));
                u.set_online_password_input(SharedString::from(""));
            }
        });
    }
    open_browser_for!(on_pick_ref_sub, BrowsePurpose::ReferenceSub);
    open_browser_for!(on_pick_trans_sub, BrowsePurpose::TranslatedSub);
    open_browser_for!(on_export_pick_folder, BrowsePurpose::ExportFolder);
    open_browser_for!(on_vt_pick_video, BrowsePurpose::VideoToolInputVideo);
    open_browser_for!(on_vt_add_sub_file, BrowsePurpose::VideoToolInputSub);
    open_browser_for!(on_vt_pick_output_folder, BrowsePurpose::VideoToolOutputFolder);
    open_browser_for!(on_txt_tool_pick_sub, BrowsePurpose::TxtToolInputSub);
    open_browser_for!(on_txt_tool_pick_output_folder, BrowsePurpose::TxtToolOutputFolder);

    // Video Tools (FFmpeg Remux, Multi-Softsub & Combined) handlers
    {
        let st = Rc::clone(&state);
        let running = Arc::clone(&vt_running_flag);
        let uw = ui_weak.clone();
        ui.on_open_video_tools(move || {
            let mut s = st.borrow_mut();
            let mut updated_fname = false;
            if s.vt_video_path.is_none()
                && !s.video_is_online
                && let Some(vp) = s.video_path.clone()
            {
                s.set_vt_input_video(vp);
                updated_fname = true;
            }
            if let Some(u) = uw.upgrade() {
                u.set_ffmpeg_status(SharedString::from(ffmpeg_status_label()));
                if !running.load(Ordering::SeqCst) {
                    u.set_vt_result_status(SharedString::from(""));
                    u.set_vt_result_ok(false);
                    u.set_vt_result_is_error(false);
                }
                if updated_fname || u.get_vt_output_filename().is_empty() {
                    u.set_vt_output_filename(SharedString::from(s.vt_output_filename.as_str()));
                }
                sync_to_window(&u, &s);
                u.set_video_tools_open(true);
            }
        });
    }
    {
        let uw = ui_weak.clone();
        ui.on_close_video_tools(move || {
            if let Some(u) = uw.upgrade() {
                u.set_video_tools_open(false);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_vt_set_mode(move |mode| {
            let mut s = st.borrow_mut();
            s.vt_mode = mode.clamp(0, 2);
            if s.vt_mode != 0 && s.vt_output_container == OutputContainer::Ts.to_idx() {
                s.vt_output_container = OutputContainer::Mkv.to_idx();
            }
            if let Some(ref vp) = s.vt_video_path {
                let src_ext = vp
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if s.vt_mode == 1 {
                    // Softsub mode defaults to keeping the same container when MKV/MP4/MOV
                    s.vt_output_container =
                        OutputContainer::from_source_ext_for_softsub(vp).to_idx();
                } else if s.vt_mode == 2 {
                    // Combined mode defaults to switching MKV <-> MP4 while keeping subtitles
                    let cur_ext = OutputContainer::from_idx(s.vt_output_container).ext();
                    if cur_ext == src_ext {
                        s.vt_output_container = if src_ext == "mkv" {
                            OutputContainer::Mp4.to_idx()
                        } else {
                            OutputContainer::Mkv.to_idx()
                        };
                    }
                }
            }
            s.refresh_vt_suggested_filename();
            if let Some(u) = uw.upgrade() {
                u.set_vt_output_filename(SharedString::from(s.vt_output_filename.as_str()));
                u.set_vt_result_status(SharedString::from(""));
                u.set_vt_result_ok(false);
                u.set_vt_result_is_error(false);
                sync_to_window(&u, &s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_vt_use_project_video(move || {
            let mut s = st.borrow_mut();
            if s.video_is_online {
                let is_fa = s.settings.ui_persian;
                if let Some(u) = uw.upgrade() {
                    show_toast(
                        &u,
                        if is_fa {
                            "ابزارهای ویدیو فقط روی فایل‌های داخل حافظه گوشی کار می‌کنند"
                        } else {
                            "Video Tools require a local video file"
                        },
                        TOAST_WARN,
                    );
                }
                return;
            }
            if let Some(vp) = s.video_path.clone() {
                s.set_vt_input_video(vp);
                if let Some(u) = uw.upgrade() {
                    u.set_vt_output_filename(SharedString::from(s.vt_output_filename.as_str()));
                    u.set_vt_result_status(SharedString::from(""));
                    u.set_vt_result_ok(false);
                    u.set_vt_result_is_error(false);
                    sync_to_window(&u, &s);
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_vt_add_project_sub(move || {
            let mut s = st.borrow_mut();
            s.add_vt_project_sub();
            if let Some(u) = uw.upgrade() {
                u.set_vt_output_filename(SharedString::from(s.vt_output_filename.as_str()));
                u.set_vt_result_status(SharedString::from(""));
                u.set_vt_result_ok(false);
                u.set_vt_result_is_error(false);
                sync_to_window(&u, &s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_vt_remove_sub(move |idx| {
            let mut s = st.borrow_mut();
            let i = idx as usize;
            if i < s.vt_sub_tracks.len() {
                let was_default = s.vt_sub_tracks[i].is_default;
                s.vt_sub_tracks.remove(i);
                if was_default && let Some(first) = s.vt_sub_tracks.first_mut() {
                    first.is_default = true;
                }
                s.refresh_vt_suggested_filename();
                if let Some(u) = uw.upgrade() {
                    u.set_vt_output_filename(SharedString::from(s.vt_output_filename.as_str()));
                    sync_to_window(&u, &s);
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_vt_set_sub_lang(move |idx, lang_idx| {
            let mut s = st.borrow_mut();
            let i = idx as usize;
            let is_fa = s.settings.ui_persian;
            if let Some(track) = s.vt_sub_tracks.get_mut(i) {
                track.lang_idx = lang_idx.clamp(0, 4);
                let preset = lang_preset(track.lang_idx);
                track.title = if is_fa {
                    preset.default_title_fa.to_string()
                } else {
                    preset.default_title_en.to_string()
                };
                s.refresh_vt_suggested_filename();
                if let Some(u) = uw.upgrade() {
                    u.set_vt_output_filename(SharedString::from(s.vt_output_filename.as_str()));
                    sync_to_window(&u, &s);
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        ui.on_vt_set_sub_title(move |idx, next_title| {
            let mut s = st.borrow_mut();
            if let Some(track) = s.vt_sub_tracks.get_mut(idx as usize) {
                track.title = next_title.to_string();
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_vt_toggle_sub_default(move |idx| {
            let mut s = st.borrow_mut();
            let i = idx as usize;
            if i < s.vt_sub_tracks.len() {
                let next_val = !s.vt_sub_tracks[i].is_default;
                for (k, t) in s.vt_sub_tracks.iter_mut().enumerate() {
                    t.is_default = k == i && next_val;
                }
                if let Some(u) = uw.upgrade() {
                    sync_to_window(&u, &s);
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_vt_set_output_container(move |idx| {
            let mut s = st.borrow_mut();
            let max_idx = if s.vt_mode == 0 { 3 } else { 2 };
            s.vt_output_container = idx.clamp(0, max_idx);
            s.refresh_vt_suggested_filename();
            if let Some(u) = uw.upgrade() {
                u.set_vt_output_filename(SharedString::from(s.vt_output_filename.as_str()));
                u.set_vt_result_status(SharedString::from(""));
                u.set_vt_result_ok(false);
                u.set_vt_result_is_error(false);
                sync_to_window(&u, &s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_vt_toggle_keep_existing_subs(move || {
            let mut s = st.borrow_mut();
            s.vt_keep_existing_subs = !s.vt_keep_existing_subs;
            if let Some(u) = uw.upgrade() {
                sync_to_window(&u, &s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        let running = Arc::clone(&vt_running_flag);
        let cancel_slot = Arc::clone(&vt_cancel_handle);
        ui.on_vt_start_job(move |raw_fname| {
            if running.load(Ordering::SeqCst) {
                return;
            }
            let mut s = st.borrow_mut();
            let Some(input_video) = s.vt_video_path.clone() else {
                return;
            };
            let is_persian = s.settings.ui_persian;
            s.vt_output_filename = raw_fname.to_string();

            let container = OutputContainer::from_idx(s.vt_output_container);
            let attach_tracks: Vec<SoftsubTrackSpec> = if s.vt_mode == 0 {
                Vec::new()
            } else {
                let prefer_ass = s.file_name.to_ascii_lowercase().ends_with(".ass")
                    || s.file_name.to_ascii_lowercase().ends_with(".ssa");
                s.vt_sub_tracks
                    .iter()
                    .filter_map(|t| {
                        let source = match &t.origin {
                            QueuedSubOrigin::Disk(p) => SoftsubSource::File(p.clone()),
                            QueuedSubOrigin::ActiveProject => {
                                if s.ctrl.subtitle.cues.is_empty() {
                                    return None;
                                }
                                SoftsubSource::InMemory {
                                    subtitle: s.ctrl.subtitle.clone(),
                                    prefer_ass,
                                }
                            }
                        };
                        Some(SoftsubTrackSpec {
                            source,
                            lang_code: lang_preset(t.lang_idx).code.to_string(),
                            title: t.title.clone(),
                            is_default: t.is_default,
                        })
                    })
                    .collect()
            };

            if s.vt_mode == 1 && attach_tracks.is_empty() {
                if let Some(u) = uw.upgrade() {
                    u.set_vt_result_ok(false);
                    u.set_vt_result_is_error(true);
                    u.set_vt_result_status(SharedString::from(if is_persian {
                        "لطفاً حداقل یک فایل زیرنویس اضافه کنید"
                    } else {
                        "Please add at least one subtitle file"
                    }));
                }
                return;
            }

            let req = VideoMuxRequest {
                input_video,
                output_dir: s.vt_output_folder.clone(),
                output_filename: s.vt_output_filename.clone(),
                container,
                keep_existing_subs: s.vt_keep_existing_subs,
                attach_tracks,
                probe: s.vt_video_probe.clone(),
            };

            let cancel = VideoJobCancelHandle::new();
            if let Ok(mut guard) = cancel_slot.lock() {
                *guard = Some(cancel.clone());
            }
            running.store(true, Ordering::SeqCst);

            if let Some(u) = uw.upgrade() {
                u.set_vt_is_running(true);
                u.set_vt_progress(0);
                u.set_vt_progress_detail(SharedString::from(if is_persian {
                    "در حال آماده‌سازی FFmpeg..."
                } else {
                    "Starting FFmpeg..."
                }));
                u.set_vt_result_status(SharedString::from(""));
                u.set_vt_result_ok(false);
                u.set_vt_result_is_error(false);
            }

            let uw_bg = uw.clone();
            let running_bg = Arc::clone(&running);
            let cancel_slot_bg = Arc::clone(&cancel_slot);
            let temp_dir = app_temp_dir();

            std::thread::spawn(move || {
                let uw_prog = uw_bg.clone();
                let mut on_prog = move |p: video_tools::VideoJobProgress| {
                    let uw_inner = uw_prog.clone();
                    let detail = if p.speed_label.is_empty() {
                        p.time_label
                    } else {
                        format!("{} · {}", p.time_label, p.speed_label)
                    };
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(u) = uw_inner.upgrade() {
                            u.set_vt_progress(p.percent);
                            u.set_vt_progress_detail(SharedString::from(detail));
                        }
                    });
                };

                let outcome = run_video_mux_blocking(&req, &temp_dir, &cancel, &mut on_prog);

                running_bg.store(false, Ordering::SeqCst);
                if let Ok(mut guard) = cancel_slot_bg.lock() {
                    *guard = None;
                }

                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(u) = uw_bg.upgrade() {
                        u.set_vt_is_running(false);
                        match outcome {
                            VideoJobOutcome::Success {
                                output_path,
                                bytes,
                                elapsed_ms,
                                attached_sub_count,
                                skipped_bitmap_subs,
                            } => {
                                u.set_vt_progress(100);
                                u.set_vt_result_ok(true);
                                u.set_vt_result_is_error(false);
                                u.set_vt_result_status(SharedString::from(format_success_summary(
                                    &output_path,
                                    bytes,
                                    elapsed_ms,
                                    attached_sub_count,
                                    skipped_bitmap_subs,
                                    is_persian,
                                )));
                                show_toast(
                                    &u,
                                    if is_persian {
                                        "پردازش ویدیو با موفقیت انجام شد ✓"
                                    } else {
                                        "Video processing completed ✓"
                                    },
                                    TOAST_OK,
                                );
                            }
                            VideoJobOutcome::Cancelled => {
                                u.set_vt_result_ok(false);
                                u.set_vt_result_is_error(false);
                                u.set_vt_result_status(SharedString::from(if is_persian {
                                    "عملیات لغو شد و فایل ناقص پاک گردید"
                                } else {
                                    "Operation cancelled and partial file cleaned up"
                                }));
                                show_toast(
                                    &u,
                                    if is_persian {
                                        "عملیات ویدیو لغو شد"
                                    } else {
                                        "Video job cancelled"
                                    },
                                    TOAST_INFO,
                                );
                            }
                            VideoJobOutcome::Failed(err) => {
                                u.set_vt_result_ok(false);
                                u.set_vt_result_is_error(true);
                                u.set_vt_result_status(SharedString::from(err.as_str()));
                                show_toast(&u, err, TOAST_ERR);
                            }
                        }
                    }
                });
            });
        });
    }
    {
        let cancel_slot = Arc::clone(&vt_cancel_handle);
        ui.on_vt_cancel_job(move || {
            if let Ok(guard) = cancel_slot.lock()
                && let Some(ref handle) = *guard
            {
                handle.cancel();
            }
        });
    }

    {
        let uw = ui_weak.clone();
        let bsg = Arc::clone(&browser_search_gen);
        ui.on_close_browser(move || {
            bsg.fetch_add(1, Ordering::SeqCst);
            if let Some(u) = uw.upgrade() {
                u.set_browser_search_busy(false);
                u.set_browser_open(false);
            }
        });
    }
    let run_browser_search = {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        let sbs = Arc::clone(&shared_browser_search);
        let bsg = Arc::clone(&browser_search_gen);
        Rc::new(move || {
            let (query, scope, dir, purpose, is_fa) = {
                let s = st.borrow();
                (
                    s.browser_search_query.trim().to_string(),
                    s.browser_search_scope,
                    s.browser_dir.clone(),
                    s.browse_purpose,
                    s.settings.ui_persian,
                )
            };
            let my_gen = bsg.fetch_add(1, Ordering::SeqCst) + 1;
            if let Ok(mut guard) = sbs.lock() {
                *guard = None;
            }
            let Some(u) = uw.upgrade() else {
                return;
            };
            if query.is_empty() {
                u.set_browser_search_busy(false);
                u.set_browser_search_status(SharedString::from(""));
                let s = st.borrow();
                refresh_browser_ui(&u, &s);
                return;
            }
            if scope == 0 {
                u.set_browser_search_busy(false);
                match search_files_in_dir(&dir, purpose, &query, is_fa) {
                    Ok(res) => {
                        u.set_browser_search_status(SharedString::from(
                            format_browser_search_status(&res, is_fa),
                        ));
                        u.set_browser_entries(map_dir_entries(res.entries));
                        u.set_browser_error(SharedString::from(""));
                    }
                    Err(e) => {
                        u.set_browser_search_status(SharedString::from(""));
                        u.set_browser_error(SharedString::from(e));
                    }
                }
            } else {
                u.set_browser_search_busy(true);
                u.set_browser_search_status(SharedString::from(if is_fa {
                    "در حال جستجو در حافظه گوشی..."
                } else {
                    "Searching device storage..."
                }));
                let sbs_bg = Arc::clone(&sbs);
                let bsg_bg = Arc::clone(&bsg);
                std::thread::spawn(move || {
                    let res = search_files_on_device(&dir, purpose, &query, is_fa, my_gen, &bsg_bg);
                    if bsg_bg.load(Ordering::SeqCst) == my_gen
                        && let Ok(mut guard) = sbs_bg.lock()
                    {
                        *guard = Some((my_gen, res));
                    }
                });
            }
        })
    };
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        let bsg = Arc::clone(&browser_search_gen);
        let rbs = Rc::clone(&run_browser_search);
        ui.on_browser_navigate(move |dir_str| {
            let mut s = st.borrow_mut();
            s.browser_dir = PathBuf::from(dir_str.as_str());
            if s.browser_search_query.trim().is_empty() || s.browser_search_scope == 1 {
                bsg.fetch_add(1, Ordering::SeqCst);
                s.browser_search_query.clear();
                if let Some(u) = uw.upgrade() {
                    u.set_browser_search_busy(false);
                    u.set_browser_search_status(SharedString::from(""));
                    refresh_browser_ui(&u, &s);
                }
            } else {
                drop(s);
                rbs();
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        let bsg = Arc::clone(&browser_search_gen);
        ui.on_browser_go_up(move || {
            bsg.fetch_add(1, Ordering::SeqCst);
            let mut s = st.borrow_mut();
            s.browser_search_query.clear();
            if let Some(parent) = s.browser_dir.parent().map(PathBuf::from) {
                s.browser_dir = parent;
            }
            if let Some(u) = uw.upgrade() {
                u.set_browser_search_busy(false);
                u.set_browser_search_status(SharedString::from(""));
                refresh_browser_ui(&u, &s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let rbs = Rc::clone(&run_browser_search);
        ui.on_browser_search_changed(move |q| {
            st.borrow_mut().browser_search_query = q.to_string();
            rbs();
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        let rbs = Rc::clone(&run_browser_search);
        ui.on_browser_set_search_scope(move |scope| {
            let clamped = scope.clamp(0, 1);
            st.borrow_mut().browser_search_scope = clamped;
            if let Some(u) = uw.upgrade() {
                u.set_browser_search_scope(clamped);
            }
            rbs();
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_browser_confirm_folder(move |folder| {
            let mut s = st.borrow_mut();
            match s.browse_purpose {
                BrowsePurpose::VideoToolOutputFolder => {
                    s.vt_output_folder = PathBuf::from(folder.as_str());
                }
                BrowsePurpose::TxtToolOutputFolder => {
                    s.txt_tool_output_folder = PathBuf::from(folder.as_str());
                }
                BrowsePurpose::BatchInputFolder => {
                    let p = PathBuf::from(folder.as_str());
                    if !s.batch_inputs.contains(&p) {
                        s.batch_inputs.push(p);
                    }
                }
                BrowsePurpose::BatchOutputFolder => {
                    s.batch_output_dir = Some(PathBuf::from(folder.as_str()));
                }
                _ => {
                    s.export_folder = PathBuf::from(folder.as_str());
                }
            }
            if let Some(u) = uw.upgrade() {
                u.set_browser_open(false);
                if s.browse_purpose == BrowsePurpose::TxtToolOutputFolder {
                    refresh_txt_tool_ui(&u, &s, false);
                }
                if matches!(
                    s.browse_purpose,
                    BrowsePurpose::BatchInputFolder | BrowsePurpose::BatchOutputFolder
                ) {
                    sync_batch_inputs_ui(&u, &s);
                }
                sync_to_window(&u, &s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let pb = Rc::clone(&playback);
        let uw = ui_weak.clone();
        let sw = Arc::clone(&shared_waveform);
        let wg = Arc::clone(&waveform_gen);
        let og = Arc::clone(&online_gen);
        let bsg = Arc::clone(&browser_search_gen);
        ui.on_browser_select_entry(move |full_path, is_dir| {
            let path = PathBuf::from(full_path.as_str());
            bsg.fetch_add(1, Ordering::SeqCst);
            if is_dir {
                let mut s = st.borrow_mut();
                s.browser_dir = path;
                s.browser_search_query.clear();
                if let Some(u) = uw.upgrade() {
                    u.set_browser_search_busy(false);
                    u.set_browser_search_status(SharedString::from(""));
                    refresh_browser_ui(&u, &s);
                }
                return;
            }
            let purpose = st.borrow().browse_purpose;
            match purpose {
                BrowsePurpose::Video => {
                    let mut s = st.borrow_mut();
                    if s.is_playing {
                        stop_playback_session(&mut s, &pb);
                    }
                    og.fetch_add(1, Ordering::SeqCst);
                    s.video_is_online = false;
                    s.video_online_url.clear();
                    s.video_online_seekable = true;
                    s.video_online_hls = false;
                    s.video_online_connecting = false;
                    s.online_open_when_connected = false;
                    s.online_auth_required = false;
                    s.online_auth_realm.clear();
                    s.video_online_headers.username.clear();
                    s.video_online_headers.password.clear();
                    s.video_path = Some(path.clone());
                    s.real_waveform = None;
                    s.real_vad.clear();
                    s.online_wf_start_ms = 0;
                    s.online_wf_end_ms = 0;
                    s.online_wf_loading = false;
                    s.online_wf_last_req_ms = -1;
                    s.online_wf_pending_since = None;
                    s.save_active_project_snapshot(false);
                    let is_fa = s.settings.ui_persian;
                    if let Some(u) = uw.upgrade() {
                        u.set_browser_open(false);
                        u.set_import_status_error(false);
                        u.set_import_status(SharedString::from("Probing video & extracting audio waveform..."));
                        sync_to_window(&u, &s);
                        show_toast(
                            &u,
                            if is_fa {
                                "ویدیو متصل شد — در حال استخراج موج صدا..."
                            } else {
                                "Video attached — extracting waveform..."
                            },
                            TOAST_INFO,
                        );
                    }
                    // Probe video metadata & embedded subtitle tracks
                    s.selected_main_track = -1;
                    s.selected_ref_track = -1;
                    s.embedded_track_labels.clear();
                    if let Ok(info) = probe_video(&path) {
                        s.video_w = info.width;
                        s.video_h = info.height;
                        s.video_duration_ms = info.duration_ms;
                        let tracks: Vec<SubTrackData> = info
                            .sub_tracks
                            .into_iter()
                            .map(|t| {
                                let lbl = format!("#{} · {} ({})", t.sub_index + 1, t.language, t.codec);
                                s.embedded_track_labels.push(lbl.clone());
                                SubTrackData {
                                    sub_index: t.sub_index as i32,
                                    label: lbl.into(),
                                }
                            })
                            .collect();
                        if let Some(u) = uw.upgrade() {
                            u.set_embedded_tracks(ModelRc::new(VecModel::from(tracks)));
                        }
                        spawn_video_frame_fetch(
                            uw.clone(),
                            path.clone(),
                            s.playhead_ms,
                            info.width,
                            info.height,
                        );
                    }
                    // Background full-length streaming audio waveform + VAD + SWFM disk cache
                    spawn_waveform_job(path, Arc::clone(&sw), Arc::clone(&wg));
                }
                BrowsePurpose::ReferenceSub => {
                    let mut s = st.borrow_mut();
                    let is_fa = s.settings.ui_persian;
                    let in_editor = uw.upgrade().is_some_and(|u| u.get_in_editor());
                    match import_subtitle_file(&path) {
                        Ok(report) => {
                            let n = report.subtitle.cues.len();
                            let is_blank_or_fresh = s.ctrl.subtitle.cues.is_empty()
                                || (s.ctrl.subtitle.cues.len() == 1
                                    && s.ctrl.subtitle.cues[0].text.trim().is_empty()
                                    && s.disk_sub_path.is_none());
                            // When importing from Home without picking a translated subtitle,
                            // ALWAYS seed a fresh bilingual draft from this reference file so
                            // translators can import ONLY an English subtitle and translate line by line!
                            let seeded = is_blank_or_fresh || (!in_editor && !s.import_picked_trans);
                            s.import_picked_ref = true;
                            s.disk_ref_path = Some(path.clone());
                            s.ref_sub_path = path.to_string_lossy().to_string();
                            s.selected_ref_track = -1;
                            if seeded {
                                s.reset_document_transient_state(&pb);
                                let mut blank = Subtitle::new();
                                for c in &report.subtitle.cues {
                                    blank.push_cue(c.start, c.end, "");
                                }
                                s.ctrl.subtitle = blank;
                                s.disk_sub_path = None;
                                s.disk_sub_format = "srt".to_string();
                                s.disk_sub_encoding = Encoding::Utf8;
                                s.project_dirty = false;
                                s.trans_sub_path.clear();
                                s.selected_main_track = -1;
                                s.active_cue_id = s.ctrl.subtitle.cues.first().map(|c| c.id).unwrap_or(0);
                                s.playhead_ms = s
                                    .ctrl
                                    .subtitle
                                    .cues
                                    .first()
                                    .map(|c| c.start.as_millis_rounded())
                                    .unwrap_or(0);
                                let stem = path.file_stem().and_then(|f| f.to_str()).unwrap_or("translated");
                                let name = format!("{stem}.fa.srt");
                                s.file_name = name.clone();
                                s.file_meta = format!("SRT · UTF-8 · {n} cues (Bilingual)");
                                s.record_recent_project(&name, "SRT", n);
                                if let Some(ref vp) = s.video_path {
                                    spawn_video_frame_fetch(uw.clone(), vp.clone(), s.playhead_ms, s.video_w, s.video_h);
                                }
                                if let Some(u) = uw.upgrade() {
                                    u.set_export_file_name(SharedString::from(name));
                                }
                            } else {
                                s.save_active_project_snapshot(false);
                            }
                            s.ref_sub = Some(report.subtitle);
                            if let Some(u) = uw.upgrade() {
                                u.set_browser_open(false);
                                u.set_import_status_error(false);
                                u.set_import_status(SharedString::from(if seeded {
                                    if is_fa {
                                        format!("آماده ترجمه دوزبانه: {n} خط از فایل مرجع ساخته شد")
                                    } else {
                                        format!("Bilingual ready: {n} reference cues loaded (translate line by line)")
                                    }
                                } else if is_fa {
                                    format!("فایل مرجع بارگذاری شد: {n} خط")
                                } else {
                                    format!(
                                        "Reference loaded: {n} cues ({} · {})",
                                        report.format_id,
                                        report.encoding.name()
                                    )
                                }));
                                sync_to_window(&u, &s);
                                show_toast(
                                    &u,
                                    if is_fa {
                                        format!("زیرنویس مرجع بارگذاری شد ({n} خط)")
                                    } else {
                                        format!("Reference loaded ({n} cues)")
                                    },
                                    TOAST_OK,
                                );
                            }
                        }
                        Err(e) => {
                            if let Some(u) = uw.upgrade() {
                                u.set_browser_open(false);
                                u.set_import_status_error(true);
                                u.set_import_status(SharedString::from(e.as_str()));
                                show_toast(&u, e, TOAST_ERR);
                            }
                        }
                    }
                }
                BrowsePurpose::TranslatedSub => {
                    let mut s = st.borrow_mut();
                    let is_fa = s.settings.ui_persian;
                    match import_subtitle_file(&path) {
                        Ok(report) => {
                            let n = report.subtitle.cues.len();
                            let name = path
                                .file_name()
                                .and_then(|f| f.to_str())
                                .unwrap_or("subtitle.srt")
                                .to_string();
                            s.reset_document_transient_state(&pb);
                            s.import_picked_trans = true;
                            s.ctrl.subtitle = report.subtitle;
                            s.active_cue_id = s.ctrl.subtitle.cues.first().map(|c| c.id).unwrap_or(0);
                            s.playhead_ms = s
                                .ctrl
                                .subtitle
                                .cues
                                .first()
                                .map(|c| c.start.as_millis_rounded())
                                .unwrap_or(0);
                            s.file_name = name.clone();
                            s.file_meta = format!(
                                "{} · {} · {n} cues",
                                report.format_id.to_ascii_uppercase(),
                                report.encoding.name()
                            );
                            s.disk_sub_path = Some(path.clone());
                            s.disk_sub_format = report.format_id.to_string();
                            s.disk_sub_encoding = report.encoding;
                            s.project_dirty = false;
                            s.selected_main_track = -1;
                            s.trans_sub_path = path.to_string_lossy().to_string();
                            s.record_recent_project(&name, report.format_id, n);
                            if let Some(ref vp) = s.video_path {
                                spawn_video_frame_fetch(
                                    uw.clone(),
                                    vp.clone(),
                                    s.playhead_ms,
                                    s.video_w,
                                    s.video_h,
                                );
                            }
                            if let Some(u) = uw.upgrade() {
                                u.set_browser_open(false);
                                u.set_export_file_name(SharedString::from(name));
                                u.set_import_status_error(false);
                                u.set_import_status(SharedString::from(format!(
                                    "Loaded {n} cues ({} · {})",
                                    report.format_id,
                                    report.encoding.name()
                                )));
                                sync_to_window(&u, &s);
                                show_toast(
                                    &u,
                                    if is_fa {
                                        format!("فایل زیرنویس بارگذاری شد ({n} خط)")
                                    } else {
                                        format!("Subtitle loaded ({n} cues)")
                                    },
                                    TOAST_OK,
                                );
                            }
                        }
                        Err(e) => {
                            if let Some(u) = uw.upgrade() {
                                u.set_browser_open(false);
                                u.set_import_status_error(true);
                                u.set_import_status(SharedString::from(e.as_str()));
                                show_toast(&u, e, TOAST_ERR);
                            }
                        }
                    }
                }
                BrowsePurpose::VideoToolInputVideo => {
                    let mut s = st.borrow_mut();
                    s.set_vt_input_video(path);
                    if let Some(u) = uw.upgrade() {
                        u.set_browser_open(false);
                        u.set_vt_output_filename(SharedString::from(s.vt_output_filename.as_str()));
                        u.set_vt_result_status(SharedString::from(""));
                        u.set_vt_result_ok(false);
                        u.set_vt_result_is_error(false);
                        sync_to_window(&u, &s);
                    }
                }
                BrowsePurpose::VideoToolInputSub => {
                    let mut s = st.borrow_mut();
                    s.add_vt_disk_sub(path);
                    if let Some(u) = uw.upgrade() {
                        u.set_browser_open(false);
                        u.set_vt_output_filename(SharedString::from(s.vt_output_filename.as_str()));
                        u.set_vt_result_status(SharedString::from(""));
                        u.set_vt_result_ok(false);
                        u.set_vt_result_is_error(false);
                        sync_to_window(&u, &s);
                    }
                }
                BrowsePurpose::TxtToolInputSub => {
                    let mut s = st.borrow_mut();
                    let is_fa = s.settings.ui_persian;
                    match import_subtitle_file(&path) {
                        Ok(report) => {
                            let n = report.subtitle.cues.len();
                            let name = path
                                .file_name()
                                .and_then(|f| f.to_str())
                                .unwrap_or("subtitle.srt")
                                .to_string();
                            s.txt_tool_source_meta = format!(
                                "{} · {} · {n} {}",
                                report.format_id.to_ascii_uppercase(),
                                report.encoding.name(),
                                if is_fa { "خط" } else { "cues" }
                            );
                            s.txt_tool_source_name = name;
                            s.txt_tool_source_path = Some(path);
                            s.txt_tool_sub = Some(report.subtitle);
                            s.txt_tool_range_from = 1;
                            s.txt_tool_range_to = n.clamp(1, 200);
                            s.txt_tool_range_from_str = s.txt_tool_range_from.to_string();
                            s.txt_tool_range_to_str = s.txt_tool_range_to.to_string();
                            s.txt_tool_copied_until = None;
                            if let Some(u) = uw.upgrade() {
                                u.set_browser_open(false);
                                u.set_txt_tool_copied(false);
                                u.set_txt_tool_status_text(SharedString::from(""));
                                u.set_txt_tool_status_ok(false);
                                refresh_txt_tool_ui(&u, &s, true);
                            }
                        }
                        Err(e) => {
                            if let Some(u) = uw.upgrade() {
                                u.set_browser_open(false);
                                u.set_txt_tool_status_ok(false);
                                u.set_txt_tool_status_text(SharedString::from(e.as_str()));
                                show_toast(&u, e, TOAST_ERR);
                            }
                        }
                    }
                }
                BrowsePurpose::BatchInputSub => {
                    let mut s = st.borrow_mut();
                    if !s.batch_inputs.contains(&path) {
                        s.batch_inputs.push(path);
                    }
                    if let Some(u) = uw.upgrade() {
                        u.set_browser_open(false);
                        sync_batch_inputs_ui(&u, &s);
                    }
                }
                BrowsePurpose::ExportFolder
                | BrowsePurpose::VideoToolOutputFolder
                | BrowsePurpose::TxtToolOutputFolder
                | BrowsePurpose::BatchInputFolder
                | BrowsePurpose::BatchOutputFolder => {}
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let pb = Rc::clone(&playback);
        let uw = ui_weak.clone();
        ui.on_use_embedded_track_main(move |sub_idx| {
            let mut s = st.borrow_mut();
            if s.video_is_online {
                return;
            }
            let Some(vpath) = s.video_path.clone() else {
                return;
            };
            match extract_embedded_subtitle(&vpath, sub_idx as usize)
                .and_then(|bytes| import_subtitle_bytes(&bytes))
            {
                Ok(report) => {
                    s.reset_document_transient_state(&pb);
                    let n = report.subtitle.cues.len();
                    let stem = vpath
                        .file_stem()
                        .and_then(|f| f.to_str())
                        .unwrap_or("video");
                    let name = format!("{stem}.track{}.srt", sub_idx + 1);
                    s.ctrl.subtitle = report.subtitle;
                    s.active_cue_id = s.ctrl.subtitle.cues.first().map(|c| c.id).unwrap_or(0);
                    s.playhead_ms = s
                        .ctrl
                        .subtitle
                        .cues
                        .first()
                        .map(|c| c.start.as_millis_rounded())
                        .unwrap_or(0);
                    s.file_name = name.clone();
                    s.file_meta = format!("SRT · UTF-8 · {n} cues");
                    s.disk_sub_path = None;
                    s.disk_sub_format = "srt".to_string();
                    s.disk_sub_encoding = Encoding::Utf8;
                    s.trans_sub_path = s
                        .embedded_track_labels
                        .get(sub_idx as usize)
                        .cloned()
                        .unwrap_or_else(|| format!("Embedded track #{}", sub_idx + 1));
                    s.selected_main_track = sub_idx;
                    s.import_picked_trans = true;
                    s.record_recent_project(&name, "SRT", n);
                    let is_fa = s.settings.ui_persian;
                    spawn_video_frame_fetch(uw.clone(), vpath, s.playhead_ms, s.video_w, s.video_h);
                    if let Some(u) = uw.upgrade() {
                        u.set_export_file_name(SharedString::from(name));
                        u.set_import_status_error(false);
                        u.set_import_status(SharedString::from(format!(
                            "Selected track #{} as Main ({n} cues)",
                            sub_idx + 1
                        )));
                        sync_to_window(&u, &s);
                        show_toast(
                            &u,
                            if is_fa {
                                format!("ترک #{} بارگذاری شد ({n} خط)", sub_idx + 1)
                            } else {
                                format!("Loaded track #{} ({n} cues)", sub_idx + 1)
                            },
                            TOAST_OK,
                        );
                    }
                }
                Err(e) => {
                    if let Some(u) = uw.upgrade() {
                        u.set_import_status_error(true);
                        u.set_import_status(SharedString::from(e));
                    }
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let pb = Rc::clone(&playback);
        let uw = ui_weak.clone();
        ui.on_use_embedded_track_ref(move |sub_idx| {
            let mut s = st.borrow_mut();
            if s.video_is_online {
                return;
            }
            let Some(vpath) = s.video_path.clone() else {
                return;
            };
            match extract_embedded_subtitle(&vpath, sub_idx as usize)
                .and_then(|bytes| import_subtitle_bytes(&bytes))
            {
                Ok(report) => {
                    let n = report.subtitle.cues.len();
                    let in_editor = uw.upgrade().is_some_and(|u| u.get_in_editor());
                    let is_blank_or_fresh = s.ctrl.subtitle.cues.is_empty()
                        || (s.ctrl.subtitle.cues.len() == 1
                            && s.ctrl.subtitle.cues[0].text.trim().is_empty()
                            && s.disk_sub_path.is_none());
                    let seeded = is_blank_or_fresh || (!in_editor && !s.import_picked_trans);
                    let is_fa = s.settings.ui_persian;
                    s.import_picked_ref = true;
                    s.disk_ref_path = None;
                    s.selected_ref_track = sub_idx;
                    s.ref_sub_path = s
                        .embedded_track_labels
                        .get(sub_idx as usize)
                        .cloned()
                        .unwrap_or_else(|| format!("Embedded track #{}", sub_idx + 1));
                    if seeded {
                        s.reset_document_transient_state(&pb);
                        let mut blank = Subtitle::new();
                        for c in &report.subtitle.cues {
                            blank.push_cue(c.start, c.end, "");
                        }
                        s.ctrl.subtitle = blank;
                        s.disk_sub_path = None;
                        s.disk_sub_format = "srt".to_string();
                        s.disk_sub_encoding = Encoding::Utf8;
                        s.project_dirty = false;
                        s.trans_sub_path.clear();
                        s.selected_main_track = -1;
                        s.active_cue_id = s.ctrl.subtitle.cues.first().map(|c| c.id).unwrap_or(0);
                        s.playhead_ms = s
                            .ctrl
                            .subtitle
                            .cues
                            .first()
                            .map(|c| c.start.as_millis_rounded())
                            .unwrap_or(0);
                        let stem = vpath.file_stem().and_then(|f| f.to_str()).unwrap_or("video");
                        let name = format!("{stem}.fa.srt");
                        s.file_name = name.clone();
                        s.file_meta = format!("SRT · UTF-8 · {n} cues (Bilingual)");
                        s.record_recent_project(&name, "SRT", n);
                        spawn_video_frame_fetch(uw.clone(), vpath, s.playhead_ms, s.video_w, s.video_h);
                        if let Some(u) = uw.upgrade() {
                            u.set_export_file_name(SharedString::from(name));
                        }
                    } else {
                        s.save_active_project_snapshot(false);
                    }
                    s.ref_sub = Some(report.subtitle);
                    if let Some(u) = uw.upgrade() {
                        u.set_import_status_error(false);
                        u.set_import_status(SharedString::from(if seeded {
                            format!(
                                "Bilingual ready: track #{} ({n} cues) loaded as Reference",
                                sub_idx + 1
                            )
                        } else {
                            format!(
                                "Selected track #{} as Reference ({n} cues)",
                                sub_idx + 1
                            )
                        }));
                        sync_to_window(&u, &s);
                        show_toast(
                            &u,
                            if is_fa {
                                format!("ترک مرجع #{} آماده ترجمه دوزبانه ({n} خط)", sub_idx + 1)
                            } else {
                                format!("Reference track #{} ready ({n} cues)", sub_idx + 1)
                            },
                            TOAST_OK,
                        );
                    }
                }
                Err(e) => {
                    if let Some(u) = uw.upgrade() {
                        u.set_import_status_error(true);
                        u.set_import_status(SharedString::from(e));
                    }
                }
            }
        });
    }

    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_export_set_format(move |idx| {
            let mut s = st.borrow_mut();
            s.export_format_idx = idx;
            s.export_txt_copied_until = None;
            if let Some(u) = uw.upgrade() {
                u.set_export_txt_copied(false);
                sync_to_window(&u, &s);
                refresh_export_txt_preview(&u, &s);
            }
        });
    }
    wire!(on_export_set_encoding, |s: &mut UiState, idx: i32| {
        s.export_encoding_idx = idx;
    });
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_export_set_rtl_mode(move |idx| {
            let mut s = st.borrow_mut();
            s.export_rtl_mode_idx = idx;
            s.export_txt_copied_until = None;
            if let Some(u) = uw.upgrade() {
                u.set_export_txt_copied(false);
                sync_to_window(&u, &s);
                refresh_export_txt_preview(&u, &s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_export_toggle_strip_styles(move || {
            let mut s = st.borrow_mut();
            s.export_strip_styles = !s.export_strip_styles;
            s.export_txt_copied_until = None;
            if let Some(u) = uw.upgrade() {
                u.set_export_txt_copied(false);
                sync_to_window(&u, &s);
                refresh_export_txt_preview(&u, &s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_export_set_txt_include_timecodes(move |val| {
            let mut s = st.borrow_mut();
            s.export_txt_include_timecodes = val;
            s.export_txt_copied_until = None;
            if let Some(u) = uw.upgrade() {
                u.set_export_txt_copied(false);
                sync_to_window(&u, &s);
                refresh_export_txt_preview(&u, &s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_export_copy_txt(move || {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            let full = format_subtitle_as_txt(
                &s.ctrl.subtitle,
                s.export_txt_include_timecodes,
                s.export_rtl_mode_idx,
            );
            if full.is_empty() {
                if let Some(u) = uw.upgrade() {
                    show_toast(
                        &u,
                        if is_fa { "متنی برای کپی وجود ندارد" } else { "Nothing to copy" },
                        TOAST_WARN,
                    );
                }
                return;
            }
            match copy_text_to_clipboard(&full) {
                Ok(()) => {
                    s.export_txt_copied_until =
                        Some(std::time::Instant::now() + std::time::Duration::from_secs(2));
                    if let Some(u) = uw.upgrade() {
                        u.set_export_txt_copied(true);
                        show_toast(
                            &u,
                            if is_fa {
                                "کل متن TXT در کلیپ‌بورد کپی شد"
                            } else {
                                "Copied full TXT to clipboard"
                            },
                            TOAST_OK,
                        );
                    }
                }
                Err(e) => {
                    if let Some(u) = uw.upgrade() {
                        show_toast(&u, e, TOAST_ERR);
                    }
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_perform_export(move |file_name| {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            let style_or_timed = if s.export_format_idx == 3 {
                s.export_txt_include_timecodes
            } else {
                s.export_strip_styles
            };
            let res = export_subtitle_file(
                &s.ctrl.subtitle,
                &s.export_folder,
                file_name.as_str(),
                s.export_format_idx,
                s.export_encoding_idx,
                s.export_rtl_mode_idx,
                style_or_timed,
                &s.settings.sub_font_fa,
            );
            match res {
                Ok((dest, bytes)) => {
                    let is_txt = s.export_format_idx == 3;
                    let exported_name = dest
                        .file_name()
                        .and_then(|f| f.to_str())
                        .unwrap_or("subtitle")
                        .to_string();
                    let exported_fmt = match s.export_format_idx {
                        1 => "ass",
                        2 => "vtt",
                        4 => "ttml",
                        5 => "ebu-stl",
                        6 => "sbv",
                        7 => "json",
                        _ => "srt",
                    };
                    let exported_enc = match s.export_encoding_idx {
                        1 => Encoding::Utf8Bom,
                        2 => Encoding::Windows1256,
                        _ => Encoding::Utf8,
                    };
                    if !is_txt && !s.export_strip_styles {
                        let same_as_orig = s.disk_sub_path.as_ref().is_some_and(|p| p == &dest);
                        if s.disk_sub_path.is_none() || same_as_orig {
                            let n = s.ctrl.subtitle.cues.len();
                            s.disk_sub_path = Some(dest.clone());
                            s.disk_sub_format = exported_fmt.to_string();
                            s.disk_sub_encoding = exported_enc;
                            s.project_format = exported_fmt.to_ascii_uppercase();
                            s.ctrl.subtitle.source_format = Some(exported_fmt.to_string());
                            s.trans_sub_path = dest.to_string_lossy().to_string();
                            s.file_name = exported_name.clone();
                            s.file_meta = if s.ref_sub.is_some() {
                                format!(
                                    "{} · {} · {n} cues (Bilingual)",
                                    s.project_format,
                                    exported_enc.name()
                                )
                            } else {
                                format!(
                                    "{} · {} · {n} cues",
                                    s.project_format,
                                    exported_enc.name()
                                )
                            };
                            let old_id = s.active_project_id.clone();
                            let new_id = s.compute_project_key();
                            if !old_id.is_empty() && old_id != new_id
                                && let Some(pos) =
                                    s.recent_projects.iter().position(|p| p.id == old_id)
                            {
                                let removed = s.recent_projects.remove(pos);
                                if !removed.autosave_file.is_empty() {
                                    let _ = std::fs::remove_file(
                                        autosave_dir().join(&removed.autosave_file),
                                    );
                                }
                            }
                            s.active_project_id = new_id;
                            s.project_dirty = false;
                            s.autosave_pending = false;
                            s.save_active_project_snapshot(true);
                        }
                    }
                    let sz = file_io::fmt_size(bytes);
                    if let Some(u) = uw.upgrade() {
                        u.set_export_ok(true);
                        u.set_export_status(SharedString::from(if is_fa {
                            format!("فایل جدید ذخیره شد: {} ({sz})", dest.display())
                        } else {
                            format!("Exported {} ({sz})", dest.display())
                        }));
                        sync_to_window(&u, &s);
                        show_toast(
                            &u,
                            if is_fa {
                                format!("فایل جدید ذخیره شد: {exported_name} ({sz})")
                            } else {
                                format!("Exported: {exported_name} ({sz})")
                            },
                            TOAST_OK,
                        );
                    }
                }
                Err(e) => {
                    if let Some(u) = uw.upgrade() {
                        u.set_export_ok(false);
                        u.set_export_status(SharedString::from(e.as_str()));
                        show_toast(&u, e, TOAST_ERR);
                    }
                }
            }
        });
    }

    // Standalone Home Subtitle-to-TXT Converter callbacks
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_open_txt_tool(move || {
            let mut s = st.borrow_mut();
            s.txt_tool_copied_until = None;
            if let Some(u) = uw.upgrade() {
                u.set_txt_tool_copied(false);
                u.set_txt_tool_status_text(SharedString::from(""));
                refresh_txt_tool_ui(&u, &s, true);
                u.set_txt_tool_open(true);
            }
        });
    }
    {
        let uw = ui_weak.clone();
        ui.on_close_txt_tool(move || {
            if let Some(u) = uw.upgrade() {
                u.set_txt_tool_open(false);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_txt_tool_use_project_sub(move || {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            if s.ctrl.subtitle.cues.is_empty() {
                return;
            }
            let n = s.ctrl.subtitle.cues.len();
            let name = if s.file_name.is_empty() {
                "subtitle.srt".to_string()
            } else {
                s.file_name.clone()
            };
            s.txt_tool_source_meta = format!(
                "{} · {n} {}",
                s.project_format,
                if is_fa { "خط" } else { "cues" }
            );
            s.txt_tool_source_name = name;
            s.txt_tool_source_path = s.disk_sub_path.clone();
            s.txt_tool_sub = Some(s.ctrl.subtitle.clone());
            s.txt_tool_range_from = 1;
            s.txt_tool_range_to = n.clamp(1, 200);
            s.txt_tool_range_from_str = s.txt_tool_range_from.to_string();
            s.txt_tool_range_to_str = s.txt_tool_range_to.to_string();
            s.txt_tool_copied_until = None;
            if let Some(u) = uw.upgrade() {
                u.set_txt_tool_copied(false);
                u.set_txt_tool_status_text(SharedString::from(""));
                refresh_txt_tool_ui(&u, &s, true);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_txt_tool_set_include_timecodes(move |val| {
            let mut s = st.borrow_mut();
            s.txt_tool_include_timecodes = val;
            s.txt_tool_copied_until = None;
            if let Some(u) = uw.upgrade() {
                u.set_txt_tool_copied(false);
                refresh_txt_tool_ui(&u, &s, false);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_txt_tool_range_changed(move |f_str, t_str| {
            let mut s = st.borrow_mut();
            s.txt_tool_range_from_str = f_str.to_string();
            s.txt_tool_range_to_str = t_str.to_string();
            let total = s.txt_tool_sub.as_ref().map(|x| x.cues.len()).unwrap_or(0);
            if total == 0 {
                return;
            }
            if f_str.trim().is_empty() || t_str.trim().is_empty() {
                return;
            }
            let from = parse_range_input(f_str.as_str(), s.txt_tool_range_from).clamp(1, total);
            let to = parse_range_input(t_str.as_str(), s.txt_tool_range_to)
                .max(from)
                .clamp(from, total);
            s.txt_tool_range_from = from;
            s.txt_tool_range_to = to;
            s.txt_tool_copied_until = None;
            if let Some(u) = uw.upgrade() {
                u.set_txt_tool_copied(false);
                refresh_txt_tool_ui(&u, &s, false);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_txt_tool_apply_range(move |from, to| {
            let mut s = st.borrow_mut();
            let total = s.txt_tool_sub.as_ref().map(|x| x.cues.len()).unwrap_or(0);
            if total == 0 {
                return;
            }
            let f = (from.max(1) as usize).clamp(1, total);
            let t = (to.max(from) as usize).clamp(f, total);
            s.txt_tool_range_from = f;
            s.txt_tool_range_to = t;
            s.txt_tool_range_from_str = f.to_string();
            s.txt_tool_range_to_str = t.to_string();
            s.txt_tool_copied_until = None;
            if let Some(u) = uw.upgrade() {
                u.set_txt_tool_copied(false);
                refresh_txt_tool_ui(&u, &s, true);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_txt_tool_next_chunk(move || {
            let mut s = st.borrow_mut();
            let total = s.txt_tool_sub.as_ref().map(|x| x.cues.len()).unwrap_or(0);
            if total == 0 {
                return;
            }
            let span = s.txt_tool_range_to.saturating_sub(s.txt_tool_range_from) + 1;
            let step = span.max(1);
            let next_from = if s.txt_tool_range_to >= total {
                1
            } else {
                s.txt_tool_range_to + 1
            };
            let next_to = (next_from + step - 1).min(total);
            s.txt_tool_range_from = next_from;
            s.txt_tool_range_to = next_to;
            s.txt_tool_range_from_str = next_from.to_string();
            s.txt_tool_range_to_str = next_to.to_string();
            s.txt_tool_copied_until = None;
            if let Some(u) = uw.upgrade() {
                u.set_txt_tool_copied(false);
                refresh_txt_tool_ui(&u, &s, true);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_txt_tool_copy(move || {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            let Some(ref sub) = s.txt_tool_sub else {
                return;
            };
            let (full, from, to, _) = format_subtitle_range_as_txt(
                sub,
                s.txt_tool_include_timecodes,
                0,
                s.txt_tool_range_from,
                s.txt_tool_range_to,
            );
            if full.is_empty() {
                return;
            }
            match copy_text_to_clipboard(&full) {
                Ok(()) => {
                    s.txt_tool_copied_until =
                        Some(std::time::Instant::now() + std::time::Duration::from_secs(2));
                    if let Some(u) = uw.upgrade() {
                        u.set_txt_tool_copied(true);
                        show_toast(
                            &u,
                            if is_fa {
                                format!("خطوط {from} تا {to} در کلیپ‌بورد کپی شد")
                            } else {
                                format!("Copied lines {from}–{to} to clipboard")
                            },
                            TOAST_OK,
                        );
                    }
                }
                Err(e) => {
                    if let Some(u) = uw.upgrade() {
                        show_toast(&u, e, TOAST_ERR);
                    }
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_txt_tool_save(move || {
            let s = st.borrow();
            let is_fa = s.settings.ui_persian;
            let Some(ref sub) = s.txt_tool_sub else {
                return;
            };
            let (full, from, to, total) = format_subtitle_range_as_txt(
                sub,
                s.txt_tool_include_timecodes,
                0,
                s.txt_tool_range_from,
                s.txt_tool_range_to,
            );
            let stem = s
                .txt_tool_source_path
                .as_ref()
                .and_then(|p| p.file_stem())
                .and_then(|f| f.to_str())
                .unwrap_or("subtitle");
            let file_name = if from == 1 && to == total {
                format!("{stem}.txt")
            } else {
                format!("{stem}.{from}-{to}.txt")
            };
            let _ = std::fs::create_dir_all(&s.txt_tool_output_folder);
            let dest = s.txt_tool_output_folder.join(&file_name);
            match std::fs::write(&dest, full.as_bytes()) {
                Ok(()) => {
                    if let Some(u) = uw.upgrade() {
                        u.set_txt_tool_status_ok(true);
                        u.set_txt_tool_status_text(SharedString::from(if is_fa {
                            format!("ذخیره شد: {} ({} بایت)", dest.display(), full.len())
                        } else {
                            format!("Saved: {} ({} bytes)", dest.display(), full.len())
                        }));
                        show_toast(
                            &u,
                            if is_fa {
                                format!("فایل {file_name} ذخیره شد")
                            } else {
                                format!("Saved {file_name}")
                            },
                            TOAST_OK,
                        );
                    }
                }
                Err(e) => {
                    if let Some(u) = uw.upgrade() {
                        u.set_txt_tool_status_ok(false);
                        u.set_txt_tool_status_text(SharedString::from(format!("Save failed: {e}")));
                        show_toast(&u, format!("Save failed: {e}"), TOAST_ERR);
                    }
                }
            }
        });
    }

    // Settings & Update handlers
    {
        let st = Rc::clone(&state);
        let pb = Rc::clone(&playback);
        let uw = ui_weak.clone();
        ui.on_open_settings(move || {
            if let Some(u) = uw.upgrade() {
                let s = st.borrow();
                u.set_playback_engine_label(SharedString::from(
                    pb.backend_label(s.settings.ui_persian),
                ));
                u.set_settings_open(true);
            }
        });
    }
    {
        let uw = ui_weak.clone();
        ui.on_close_settings(move || {
            if let Some(u) = uw.upgrade() {
                u.set_settings_open(false);
                u.set_settings_active_tab(0);
            }
        });
    }
    {
        let uw = ui_weak.clone();
        ui.on_open_guide(move || {
            if let Some(u) = uw.upgrade() {
                u.set_guide_open(true);
            }
        });
    }
    {
        let uw = ui_weak.clone();
        ui.on_close_guide(move || {
            if let Some(u) = uw.upgrade() {
                u.set_guide_open(false);
            }
        });
    }
    {
        let uw = ui_weak.clone();
        ui.on_open_about(move || {
            if let Some(u) = uw.upgrade() {
                u.set_about_open(true);
            }
        });
    }
    {
        let uw = ui_weak.clone();
        ui.on_close_about(move || {
            if let Some(u) = uw.upgrade() {
                u.set_about_open(false);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let pb = Rc::clone(&playback);
        let bsg = Arc::clone(&browser_search_gen);
        let vt_running = Arc::clone(&vt_running_flag);
        let uw = ui_weak.clone();
        ui.on_handle_back(move || -> bool {
            let Some(u) = uw.upgrade() else {
                return false;
            };
            let mut s = st.borrow_mut();

            // Layer 1: File browser overlay (highest z-order modal)
            if u.get_browser_open() {
                bsg.fetch_add(1, Ordering::SeqCst);
                s.last_home_back = None;
                u.set_browser_search_busy(false);
                u.set_browser_open(false);
                u.invoke_focus_root();
                return true;
            }

            // Layer 2: Open modal sheets in strict top-to-bottom ui/main.slint z-order
            if u.get_batch_convert_open() {
                s.last_home_back = None;
                u.set_batch_convert_open(false);
                u.invoke_focus_root();
                return true;
            }
            if u.get_se_tools_open() {
                s.last_home_back = None;
                u.set_se_tools_open(false);
                u.invoke_focus_root();
                return true;
            }
            if u.get_fix_errors_open() {
                s.last_home_back = None;
                u.set_fix_errors_open(false);
                u.invoke_focus_root();
                return true;
            }
            if u.get_txt_tool_open() {
                s.last_home_back = None;
                u.set_txt_tool_open(false);
                u.invoke_focus_root();
                return true;
            }
            if u.get_speed_picker_open() {
                s.last_home_back = None;
                u.set_speed_picker_open(false);
                u.invoke_focus_root();
                return true;
            }
            if u.get_goto_open() {
                s.last_home_back = None;
                u.set_goto_open(false);
                u.set_goto_error(SharedString::from(""));
                u.invoke_focus_root();
                return true;
            }
            if u.get_guide_open() {
                s.last_home_back = None;
                u.set_guide_open(false);
                u.invoke_focus_root();
                return true;
            }
            if u.get_settings_open() {
                s.last_home_back = None;
                u.set_settings_open(false);
                u.set_settings_active_tab(0);
                u.invoke_focus_root();
                return true;
            }
            if u.get_about_open() {
                s.last_home_back = None;
                u.set_about_open(false);
                u.invoke_focus_root();
                return true;
            }
            if u.get_video_tools_open() {
                s.last_home_back = None;
                if vt_running.load(Ordering::SeqCst) {
                    show_toast(
                        &u,
                        if s.settings.ui_persian {
                            "عملیات FFmpeg در حال اجراست — برای توقف، «لغو عملیات» را بزنید"
                        } else {
                            "FFmpeg job is running — tap Cancel Operation to stop"
                        },
                        TOAST_WARN,
                    );
                    return true;
                }
                u.set_video_tools_open(false);
                u.invoke_focus_root();
                return true;
            }
            if u.get_search_open() {
                s.last_home_back = None;
                u.set_search_open(false);
                u.invoke_focus_root();
                return true;
            }
            if u.get_sync_open() {
                s.last_home_back = None;
                u.set_sync_open(false);
                u.invoke_focus_root();
                return true;
            }
            if u.get_styles_open() {
                s.last_home_back = None;
                u.set_styles_open(false);
                u.invoke_focus_root();
                return true;
            }
            if u.get_delete_cues_open() {
                s.last_home_back = None;
                u.set_delete_cues_open(false);
                u.invoke_focus_root();
                return true;
            }
            if u.get_export_open() {
                s.last_home_back = None;
                u.set_export_open(false);
                u.invoke_focus_root();
                return true;
            }
            if u.get_import_open() {
                s.last_home_back = None;
                s.online_open_when_connected = false;
                u.set_import_open(false);
                u.invoke_focus_root();
                return true;
            }

            // Layer 3 & 4: Inside Editor (Drawer -> QC Sheet/Inspector -> Mobile Tab -> Project Hub)
            if u.get_in_editor() {
                s.last_home_back = None;
                if u.get_editor_drawer_open() {
                    u.set_editor_drawer_open(false);
                    u.invoke_focus_root();
                    return true;
                }
                if u.get_editor_qc_open() {
                    u.set_editor_qc_open(false);
                    u.invoke_focus_root();
                    return true;
                }
                if s.inspector_open {
                    s.inspector_open = false;
                    sync_to_window(&u, &s);
                    u.invoke_focus_root();
                    return true;
                }
                let win_w_dp =
                    u.window().size().width as f32 / u.window().scale_factor().max(1.0);
                let is_desktop = win_w_dp >= 840.0;
                if !is_desktop && s.mobile_tab != 0 {
                    s.mobile_tab = 0;
                    sync_to_window(&u, &s);
                    request_browse_scroll_to_active(&u, &mut s);
                    schedule_browse_scroll_after_mount(uw.clone(), Rc::clone(&st));
                    u.invoke_focus_root();
                    return true;
                }
                // From Browse tab -> save snapshot cleanly and return to Project Hub
                if s.is_playing {
                    stop_playback_session(&mut s, &pb);
                }
                s.save_active_project_snapshot(true);
                u.set_editor_drawer_open(false);
                u.set_editor_qc_open(false);
                u.set_in_editor(false);
                sync_to_window(&u, &s);
                u.invoke_focus_root();
                return true;
            }

            // Layer 5: On Project Hub (Guide tab -> Projects tab; Projects tab -> double-back exit guard)
            if u.get_hub_help_open() {
                s.last_home_back = None;
                u.set_hub_help_open(false);
                u.invoke_focus_root();
                return true;
            }

            let now = std::time::Instant::now();
            if s.last_home_back
                .is_some_and(|prev| now.duration_since(prev) < std::time::Duration::from_millis(2200))
            {
                s.last_home_back = None;
                if s.autosave_pending {
                    s.save_active_project_snapshot(true);
                }
                // Return false -> Slint returns EventIgnored -> Android exits naturally
                return false;
            }

            s.last_home_back = Some(now);
            let is_fa = s.settings.ui_persian;
            show_toast(
                &u,
                if is_fa {
                    "برای خروج دوباره بازگشت را بزنید"
                } else {
                    "Press back again to exit"
                },
                TOAST_INFO,
            );
            true
        });
    }
    {
        let st = Rc::clone(&state);
        let pb = Rc::clone(&playback);
        let uw = ui_weak.clone();
        ui.on_toggle_language(move || {
            let mut s = st.borrow_mut();
            s.settings.ui_persian = !s.settings.ui_persian;
            s.ctrl.qc_profile = if s.settings.ui_persian {
                QcProfile::NETFLIX_FA
            } else {
                QcProfile::NETFLIX_EN
            };
            save_settings(&s.settings);
            if let Some(u) = uw.upgrade() {
                u.set_guide_chapters(guide_data::build_guide_model(s.settings.ui_persian));
                u.set_playback_engine_label(SharedString::from(
                    pb.backend_label(s.settings.ui_persian),
                ));
                sync_to_window(&u, &s);
            }
        });
    }
    wire!(on_pick_ui_font_fa, |s: &mut UiState, idx: i32| {
        if let Some(f) = PERSIAN_FONTS.get(idx as usize) {
            s.settings.ui_font_fa = f.family.to_string();
            save_settings(&s.settings);
        }
    });
    wire!(on_pick_ui_font_en, |s: &mut UiState, idx: i32| {
        if let Some(f) = LATIN_FONTS.get(idx as usize) {
            s.settings.ui_font_en = f.family.to_string();
            save_settings(&s.settings);
        }
    });
    wire!(on_pick_sub_font_fa, |s: &mut UiState, idx: i32| {
        if let Some(f) = PERSIAN_FONTS.get(idx as usize) {
            s.settings.sub_font_fa = f.family.to_string();
            save_settings(&s.settings);
        }
    });
    wire!(on_pick_sub_font_en, |s: &mut UiState, idx: i32| {
        if let Some(f) = LATIN_FONTS.get(idx as usize) {
            s.settings.sub_font_en = f.family.to_string();
            save_settings(&s.settings);
        }
    });
    wire!(on_set_sub_dir_mode, |s: &mut UiState, mode: i32| {
        s.settings.sub_dir_mode = TextDirection::from_int(mode);
        save_settings(&s.settings);
    });
    {
        let st = Rc::clone(&state);
        ui.on_save_update_config(move |url, token| {
            let mut s = st.borrow_mut();
            s.settings.update_url = url.to_string();
            s.settings.update_token = token.to_string();
            save_settings(&s.settings);
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        let lr = Arc::clone(&latest_release);
        ui.on_check_updates_now(move || {
            let s = st.borrow();
            spawn_update_check(
                uw.clone(),
                Arc::clone(&lr),
                s.settings.update_url.clone(),
                s.settings.update_token.clone(),
                s.settings.ui_persian,
            );
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        let lr = Arc::clone(&latest_release);
        let ud_flag = Arc::clone(&update_downloading_flag);
        ui.on_download_install_update(move || {
            if ud_flag
                .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
            {
                return;
            }
            let info_opt = lr.lock().ok().and_then(|g| g.clone());
            let Some(info) = info_opt else {
                ud_flag.store(false, Ordering::SeqCst);
                return;
            };
            let is_fa = st.borrow().settings.ui_persian;
            let Some(url) = info.download_url.clone() else {
                ud_flag.store(false, Ordering::SeqCst);
                if let Some(u) = uw.upgrade() {
                    u.set_update_is_error(true);
                    u.set_update_status(SharedString::from(if is_fa {
                        "فایل سازگار با معماری این دستگاه پیدا نشد"
                    } else {
                        "No matching binary asset for this ABI"
                    }));
                }
                return;
            };
            let tag = info.tag.clone();
            let asset_name = info
                .asset_name
                .clone()
                .unwrap_or_else(|| "subs-editor-update.apk".to_string());
            let token = st.borrow().settings.update_token.clone();
            if let Some(u) = uw.upgrade() {
                u.set_update_is_error(false);
                u.set_update_downloading(true);
                u.set_update_progress(0);
                u.set_update_status(SharedString::from(if is_fa {
                    "در حال دانلود نسخه جدید..."
                } else {
                    "Downloading update..."
                }));
            }
            let uw_bg = uw.clone();
            let ud_flag_bg = Arc::clone(&ud_flag);
            std::thread::spawn(move || {
                let uw_prog = uw_bg.clone();
                let res = download_asset_blocking(&url, &token, &tag, &asset_name, move |pct| {
                    let uw_inner = uw_prog.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(u) = uw_inner.upgrade() {
                            u.set_update_progress(pct);
                        }
                    });
                });
                let (msg, is_err) = match res {
                    Ok((path, _from_cache)) => match install_downloaded_package(&path, is_fa) {
                        Ok(ok_msg) => (ok_msg, false),
                        Err(e) => (
                            if is_fa {
                                format!("خطا در نصب بسته: {e}")
                            } else {
                                format!("Install error: {e}")
                            },
                            true,
                        ),
                    },
                    Err(e) => (
                        if is_fa {
                            format!("خطا در دانلود ({e})")
                        } else {
                            e
                        },
                        true,
                    ),
                };
                ud_flag_bg.store(false, Ordering::SeqCst);
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(u) = uw_bg.upgrade() {
                        u.set_update_downloading(false);
                        u.set_update_is_error(is_err);
                        u.set_update_status(SharedString::from(msg));
                    }
                });
            });
        });
    }

    // Core Editor actions (trigger real FFmpeg video frame sync when a video is loaded)
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_select_mobile_tab(move |tab| {
            let mut s = st.borrow_mut();
            if s.autosave_pending {
                s.save_active_project_snapshot(true);
            }
            s.mobile_tab = tab;
            if let Some(u) = uw.upgrade() {
                sync_to_window(&u, &s);
                if tab == 0 {
                    request_browse_scroll_to_active(&u, &mut s);
                    schedule_browse_scroll_after_mount(uw.clone(), Rc::clone(&st));
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_set_browse_filter(move |filter| {
            let mut s = st.borrow_mut();
            s.browse_filter = filter.clamp(0, 2);
            if let Some(u) = uw.upgrade() {
                sync_to_window(&u, &s);
                request_browse_scroll_to_active(&u, &mut s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let pb = Rc::clone(&playback);
        let uw = ui_weak.clone();
        ui.on_select_cue(move |id| {
            let mut s = st.borrow_mut();
            let prev_id = s.active_cue_id;
            let now = std::time::Instant::now();
            let is_double_click = matches!(
                s.last_clicked_cue,
                Some((prev_click_id, prev_t))
                    if prev_click_id == id as u64 && now.duration_since(prev_t) < std::time::Duration::from_millis(380)
            );
            s.last_clicked_cue = if is_double_click { None } else { Some((id as u64, now)) };
            s.active_cue_id = id as u64;
            s.text_edit_checkpoint_cue = None;
            let cue_bounds = s
                .ctrl
                .subtitle
                .cues
                .iter()
                .find(|c| c.id == s.active_cue_id)
                .map(|c| (c.start.as_millis_rounded(), c.end.as_millis_rounded()));
            if let Some((st_ms, _)) = cue_bounds {
                s.playhead_ms = st_ms;
            }
            if is_double_click && let Some(vp) = s.video_path.clone() {
                let (st_ms, en_ms) = cue_bounds.unwrap_or((s.playhead_ms, s.playhead_ms + 2000));
                start_playback_session(&mut s, &pb, vp, st_ms, Some(en_ms.max(st_ms + 200)));
            } else if s.is_playing {
                if let Some(vp) = s.video_path.clone() {
                    let ph = s.playhead_ms;
                    start_playback_session(&mut s, &pb, vp, ph, None);
                }
            } else if let Some(ref vp) = s.video_path {
                spawn_video_frame_fetch(uw.clone(), vp.clone(), s.playhead_ms, s.video_w, s.video_h);
            }
            if let Some(u) = uw.upgrade() {
                sync_active_cue_fast(&u, &s, prev_id);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let pb = Rc::clone(&playback);
        let uw = ui_weak.clone();
        ui.on_edit_cue(move |id| {
            let mut s = st.borrow_mut();
            let prev_id = s.active_cue_id;
            s.active_cue_id = id as u64;
            s.text_edit_checkpoint_cue = None;
            if let Some(c) = s.ctrl.subtitle.cues.iter().find(|c| c.id == s.active_cue_id) {
                s.playhead_ms = c.start.as_millis_rounded();
            }
            s.mobile_tab = 1;
            if s.is_playing {
                if let Some(vp) = s.video_path.clone() {
                    let ph = s.playhead_ms;
                    start_playback_session(&mut s, &pb, vp, ph, None);
                }
            } else if let Some(ref vp) = s.video_path {
                spawn_video_frame_fetch(uw.clone(), vp.clone(), s.playhead_ms, s.video_w, s.video_h);
            }
            if let Some(u) = uw.upgrade() {
                u.set_mobile_tab(1);
                sync_active_cue_fast(&u, &s, prev_id);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_text_edited(move |next| {
            let mut s = st.borrow_mut();
            let active_id = s.active_cue_id;
            let Some(idx) = s.ctrl.subtitle.cues.iter().position(|c| c.id == active_id) else {
                return;
            };
            let normalized = next.as_str().replace("\r\n", "\n").replace('\r', "\n");
            let env = resolve_active_envelope(&s, &s.ctrl.subtitle.cues[idx]);
            let use_raw = s.raw_markup_mode || env.is_multi_span || env.is_drawing_only();
            let new_raw = if use_raw {
                normalized.clone()
            } else {
                env.compose(&normalized)
            };
            if s.ctrl.subtitle.cues[idx].text != new_raw {
                s.ensure_text_edit_checkpoint(active_id);
                if !use_raw
                    && normalized.is_empty()
                    && (env.style.has_any_inline() || env.style.ass_style_name.is_some())
                {
                    s.pending_style = Some((active_id, env.style.clone()));
                }
                s.ctrl.subtitle.cues[idx].text = new_raw;
                if !normalized.trim().is_empty() {
                    if s.ctrl.subtitle.cues[idx].style.is_none()
                        && let Some(ref sn) = env.style.ass_style_name
                    {
                        s.ctrl.subtitle.cues[idx].style = Some(sn.clone());
                    }
                    if s.pending_style.as_ref().is_some_and(|(pid, _)| *pid == active_id) {
                        s.pending_style = None;
                    }
                }
                s.mark_dirty();
                if let Some(u) = uw.upgrade() {
                    sync_active_text_fast(&u, &s);
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let pb = Rc::clone(&playback);
        let uw = ui_weak.clone();
        ui.on_scrub_ratio(move |ratio| {
            let mut s = st.borrow_mut();
            let (span_ms, start_ms, _end_ms) = waveform_window(&s);
            let next_ph = (start_ms + (ratio.clamp(0.0, 1.0) * span_ms as f32) as i64).max(0);
            s.playhead_ms = next_ph;
            if s.is_playing {
                if let Some(vp) = s.video_path.clone() {
                    start_playback_session(&mut s, &pb, vp, next_ph, None);
                }
            } else if let Some(ref vp) = s.video_path {
                spawn_video_frame_fetch(uw.clone(), vp.clone(), s.playhead_ms, s.video_w, s.video_h);
            }
            if let Some(u) = uw.upgrade() {
                sync_waveform_fast(&u, &s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let pb = Rc::clone(&playback);
        ui.on_waveform_down(move |rx, ry| {
            let mut s = st.borrow_mut();
            let rx = rx.clamp(0.0, 1.0);
            let (span_ms, start_ms, end_ms) = waveform_window(&s);
            let click_ms = start_ms + (rx as f64 * span_ms as f64).round() as i64;
            let visible = layout_visible_cues(&s, start_ms, end_ms);

            // 1. Active cue handles (ResizeStart / ResizeEnd) and body (MoveCue) below Time Ruler
            let active_hit = if !s.lock_timing && ry >= 0.0 {
                visible
                    .iter()
                    .find(|slot| slot.id == s.active_cue_id && cue_slot_matches_y(slot, ry))
                    .and_then(|slot| {
                        let cs = slot.start_ms;
                        let ce = slot.end_ms;
                        let dur = (ce - cs).max(150);
                        let outer_tol = ((span_ms as f64) * 0.045).clamp(140.0, 380.0) as i64;
                        let inner_tol = (((span_ms as f64) * 0.040).clamp(120.0, 340.0))
                            .min((dur as f64) * 0.24) as i64;
                        // Clamp outer handle reach to Voronoi midpoint so adjacent cues are never stolen
                        let prev_end = visible
                            .iter()
                            .filter(|o| {
                                o.id != slot.id
                                    && o.end_ms <= cs
                                    && (!o.in_overlap || !slot.in_overlap || o.lane == slot.lane)
                            })
                            .map(|o| o.end_ms)
                            .max();
                        let next_start = visible
                            .iter()
                            .filter(|o| {
                                o.id != slot.id
                                    && o.start_ms >= ce
                                    && (!o.in_overlap || !slot.in_overlap || o.lane == slot.lane)
                            })
                            .map(|o| o.start_ms)
                            .min();
                        let left_outer = match prev_end {
                            Some(pe) => ((cs - pe) / 2).clamp(0, outer_tol),
                            None => outer_tol,
                        };
                        let right_outer = match next_start {
                            Some(ns) => ((ns - ce) / 2).clamp(0, outer_tol),
                            None => outer_tol,
                        };

                        if (cs - left_outer..=cs + inner_tol).contains(&click_ms) {
                            Some((WaveformDragMode::ResizeStart, slot.id, cs, ce))
                        } else if (ce - inner_tol..=ce + right_outer).contains(&click_ms) {
                            Some((WaveformDragMode::ResizeEnd, slot.id, cs, ce))
                        } else if (cs..=ce).contains(&click_ms) {
                            Some((WaveformDragMode::MoveCue, slot.id, cs, ce))
                        } else {
                            None
                        }
                    })
            } else {
                None
            };

            if let Some((mode, cue_id, cs, ce)) = active_hit {
                let was_playing = s.is_playing;
                if was_playing {
                    stop_playback_session(&mut s, &pb);
                }
                s.waveform_drag = mode;
                s.waveform_drag_dirty = false;
                s.drag_cue_id = cue_id;
                s.drag_start_ratio = rx;
                s.drag_origin_playhead_ms = s.playhead_ms;
                s.drag_origin_cue_start_ms = cs;
                s.drag_origin_cue_end_ms = ce;
                s.drag_was_playing = was_playing;
                s.waveform_pan_moved = false;
                s.pending_tap_cue_id = None;
            } else {
                // 2. Default gesture: Pan the waveform smoothly under the fixed center playhead!
                let was_playing = s.is_playing;
                if was_playing {
                    stop_playback_session(&mut s, &pb);
                }
                let tap_cue_id = if ry >= 0.0 {
                    visible
                        .iter()
                        .find(|slot| {
                            slot.id != s.active_cue_id
                                && (slot.start_ms..=slot.end_ms).contains(&click_ms)
                                && cue_slot_matches_y(slot, ry)
                        })
                        .map(|slot| slot.id)
                } else {
                    None
                };
                s.waveform_drag = WaveformDragMode::Pan;
                s.waveform_drag_dirty = false;
                s.drag_cue_id = 0;
                s.drag_start_ratio = rx;
                s.drag_origin_playhead_ms = s.playhead_ms;
                s.drag_was_playing = was_playing;
                s.waveform_pan_moved = false;
                s.pending_tap_cue_id = tap_cue_id;
                s.last_pan_fetch = std::time::Instant::now();
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_waveform_move(move |rx| {
            let mut s = st.borrow_mut();
            let rx = rx.clamp(0.0, 1.0);
            let (span_ms, _start_ms, _end_ms) = waveform_window(&s);
            let delta_rx = rx - s.drag_start_ratio;
            let delta_ms = (delta_rx as f64 * span_ms as f64).round() as i64;
            let drag_id = s.drag_cue_id;

            match s.waveform_drag {
                WaveformDragMode::Pan => {
                    if !s.waveform_pan_moved && delta_rx.abs() < 0.012 {
                        return;
                    }
                    s.waveform_pan_moved = true;
                    let max_ms = max_pan_playhead_ms(&s).max(s.drag_origin_playhead_ms);
                    // Dragging finger RIGHT pulls waveform right (earlier time -> lower playhead_ms);
                    // dragging finger LEFT pushes waveform left (later time -> higher playhead_ms).
                    let next_ph = (s.drag_origin_playhead_ms - delta_ms).clamp(0, max_ms);
                    if next_ph == s.playhead_ms {
                        return;
                    }
                    s.playhead_ms = next_ph;
                    if s.last_pan_fetch.elapsed() >= std::time::Duration::from_millis(140)
                        && let Some(vp) = s.video_path.clone()
                    {
                        s.last_pan_fetch = std::time::Instant::now();
                        spawn_video_frame_fetch(
                            uw.clone(),
                            vp,
                            s.playhead_ms,
                            s.video_w,
                            s.video_h,
                        );
                    }
                }
                WaveformDragMode::MoveCue => {
                    if !s.waveform_drag_dirty && delta_rx.abs() < 0.006 {
                        return;
                    }
                    let Some(idx) = s.ctrl.subtitle.cues.iter().position(|c| c.id == drag_id) else {
                        return;
                    };
                    let dur = (s.drag_origin_cue_end_ms - s.drag_origin_cue_start_ms).max(150);
                    let cur_s = s.ctrl.subtitle.cues[idx].start.as_millis_rounded();
                    let cur_e = s.ctrl.subtitle.cues[idx].end.as_millis_rounded();
                    let raw_start = (s.drag_origin_cue_start_ms + delta_ms).max(0);
                    let ns = snap_move_cue_ms(&s, raw_start, dur, span_ms, idx);
                    let ne = ns + dur;
                    if ns != cur_s || ne != cur_e {
                        if !s.waveform_drag_dirty {
                            let ctrl = &mut s.ctrl;
                            ctrl.history.checkpoint("Move cue", &ctrl.subtitle);
                            s.waveform_drag_dirty = true;
                        }
                        s.ctrl.subtitle.cues[idx].start = Timestamp::from_millis(ns);
                        s.ctrl.subtitle.cues[idx].end = Timestamp::from_millis(ne);
                    }
                }
                WaveformDragMode::ResizeStart => {
                    if !s.waveform_drag_dirty && delta_rx.abs() < 0.006 {
                        return;
                    }
                    let Some(idx) = s.ctrl.subtitle.cues.iter().position(|c| c.id == drag_id) else {
                        return;
                    };
                    let ce = s.ctrl.subtitle.cues[idx].end.as_millis_rounded();
                    let cur_s = s.ctrl.subtitle.cues[idx].start.as_millis_rounded();
                    let raw_start = (s.drag_origin_cue_start_ms + delta_ms).max(0);
                    let snapped = snap_drag_edge_ms(&s, raw_start, true, span_ms, idx);
                    let ns = snapped.clamp(0, (ce - 150).max(0));
                    if ns != cur_s {
                        if !s.waveform_drag_dirty {
                            let ctrl = &mut s.ctrl;
                            ctrl.history.checkpoint("Drag cue start", &ctrl.subtitle);
                            s.waveform_drag_dirty = true;
                        }
                        s.ctrl.subtitle.cues[idx].start = Timestamp::from_millis(ns);
                    }
                }
                WaveformDragMode::ResizeEnd => {
                    if !s.waveform_drag_dirty && delta_rx.abs() < 0.006 {
                        return;
                    }
                    let Some(idx) = s.ctrl.subtitle.cues.iter().position(|c| c.id == drag_id) else {
                        return;
                    };
                    let cs = s.ctrl.subtitle.cues[idx].start.as_millis_rounded();
                    let cur_e = s.ctrl.subtitle.cues[idx].end.as_millis_rounded();
                    let raw_end = (s.drag_origin_cue_end_ms + delta_ms).max(cs + 150);
                    let snapped = snap_drag_edge_ms(&s, raw_end, false, span_ms, idx);
                    let ne = snapped.max(cs + 150);
                    if ne != cur_e {
                        if !s.waveform_drag_dirty {
                            let ctrl = &mut s.ctrl;
                            ctrl.history.checkpoint("Drag cue end", &ctrl.subtitle);
                            s.waveform_drag_dirty = true;
                        }
                        s.ctrl.subtitle.cues[idx].end = Timestamp::from_millis(ne);
                    }
                }
                WaveformDragMode::None => return,
            }
            if let Some(u) = uw.upgrade() {
                if s.waveform_drag == WaveformDragMode::Pan {
                    follow_timeline_to_playhead(&u, &mut s, true);
                }
                sync_waveform_fast(&u, &s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let pb = Rc::clone(&playback);
        let uw = ui_weak.clone();
        ui.on_waveform_up(move || {
            let mut s = st.borrow_mut();
            let prev_drag = s.waveform_drag;
            let was_dirty = s.waveform_drag_dirty;
            let was_playing = s.drag_was_playing;
            let pan_moved = s.waveform_pan_moved;
            let tap_cue_id = s.pending_tap_cue_id.take();

            s.waveform_drag = WaveformDragMode::None;
            s.waveform_drag_dirty = false;
            s.drag_cue_id = 0;
            s.drag_was_playing = false;
            s.waveform_pan_moved = false;

            if was_dirty {
                s.ctrl.subtitle.sort_by_time();
                s.mark_dirty();
                if was_playing && let Some(vp) = s.video_path.clone() {
                    let ph = s.playhead_ms;
                    start_playback_session(&mut s, &pb, vp, ph, None);
                }
                if let Some(u) = uw.upgrade() {
                    sync_to_window(&u, &s);
                }
            } else if prev_drag == WaveformDragMode::Pan {
                if was_playing {
                    if let Some(vp) = s.video_path.clone() {
                        let ph = s.playhead_ms;
                        start_playback_session(&mut s, &pb, vp, ph, None);
                    }
                    if let Some(u) = uw.upgrade() {
                        u.set_is_playing(s.is_playing);
                        sync_waveform_fast(&u, &s);
                    }
                } else if pan_moved {
                    if let Some(ref vp) = s.video_path {
                        spawn_video_frame_fetch(
                            uw.clone(),
                            vp.clone(),
                            s.playhead_ms,
                            s.video_w,
                            s.video_h,
                        );
                    }
                } else if let Some(cid) = tap_cue_id {
                    // Clean short tap on an inactive cue block -> O(1) select right in place
                    let prev_id = s.active_cue_id;
                    s.active_cue_id = cid;
                    s.text_edit_checkpoint_cue = None;
                    if let Some(u) = uw.upgrade() {
                        sync_active_cue_fast(&u, &s, prev_id);
                        request_browse_scroll_to_active(&u, &mut s);
                    }
                }
            } else if was_playing {
                if let Some(vp) = s.video_path.clone() {
                    let ph = s.playhead_ms;
                    start_playback_session(&mut s, &pb, vp, ph, None);
                }
                if let Some(u) = uw.upgrade() {
                    u.set_is_playing(s.is_playing);
                    sync_waveform_fast(&u, &s);
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let pb = Rc::clone(&playback);
        let uw = ui_weak.clone();
        ui.on_waveform_cancel(move || {
            let mut s = st.borrow_mut();
            let prev_drag = s.waveform_drag;
            if prev_drag == WaveformDragMode::None {
                return;
            }
            let was_dirty = s.waveform_drag_dirty;
            let was_playing = s.drag_was_playing;
            let origin_ph = s.drag_origin_playhead_ms;

            s.waveform_drag = WaveformDragMode::None;
            s.waveform_drag_dirty = false;
            s.drag_cue_id = 0;
            s.drag_was_playing = false;
            s.waveform_pan_moved = false;
            s.pending_tap_cue_id = None;

            if was_dirty {
                let _ = s.ctrl.undo();
            } else if prev_drag == WaveformDragMode::Pan {
                s.playhead_ms = origin_ph;
            }
            if was_playing && let Some(vp) = s.video_path.clone() {
                let ph = s.playhead_ms;
                start_playback_session(&mut s, &pb, vp, ph, None);
            }
            if let Some(u) = uw.upgrade() {
                sync_to_window(&u, &s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_waveform_resized(move |w_dp, h_dp| {
            if w_dp < 80 || h_dp < 32 {
                return;
            }
            let wf = w_dp as f32;
            let hf = h_dp as f32;
            let native_dpi = uw
                .upgrade()
                .map(|u| u.window().scale_factor().clamp(1.0, 3.0))
                .unwrap_or(2.0);
            let max_area = if cfg!(target_os = "android") {
                900_000.0
            } else {
                540_000.0
            };
            let max_w = if cfg!(target_os = "android") {
                1440.0
            } else {
                1280.0
            };
            let area = (wf * hf).max(1.0);
            let scale = native_dpi
                .min((max_area / area).sqrt())
                .min(max_w / wf)
                .clamp(1.0, 3.0);
            let pw = ((wf * scale).round() as u32).max(160);
            let ph = ((hf * scale).round() as u32).max(64);
            let mut s = st.borrow_mut();
            let dw = (pw as i32 - s.wf_canvas_w as i32).abs();
            let dh = (ph as i32 - s.wf_canvas_h as i32).abs();
            if dw < 6 && dh < 6 {
                return;
            }
            s.wf_canvas_w = pw;
            s.wf_canvas_h = ph;
            s.wf_pixel_scale = pw as f32 / wf;
            let seq = s.wf_resize_seq.fetch_add(1, Ordering::SeqCst) + 1;
            if s.wf_resize_last.elapsed() >= std::time::Duration::from_millis(32) {
                s.wf_resize_last = std::time::Instant::now();
                if let Some(u) = uw.upgrade() {
                    sync_waveform_fast(&u, &s);
                }
            } else {
                // Coalesce rapid splitter/window drags and paint crisp final frame right after drag settles
                let seq_ref = Rc::clone(&s.wf_resize_seq);
                let st_later = Rc::clone(&st);
                let uw_later = uw.clone();
                slint::Timer::single_shot(std::time::Duration::from_millis(45), move || {
                    if seq_ref.load(Ordering::SeqCst) == seq
                        && let Some(u) = uw_later.upgrade()
                    {
                        let mut st_m = st_later.borrow_mut();
                        st_m.wf_resize_last = std::time::Instant::now();
                        sync_waveform_fast(&u, &st_m);
                    }
                });
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let pb = Rc::clone(&playback);
        ui.on_scroll_timeline_down(move || {
            let mut s = st.borrow_mut();
            if s.is_playing {
                stop_playback_session(&mut s, &pb);
                s.scroll_drag_was_playing = true;
            } else {
                s.scroll_drag_was_playing = false;
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_scroll_timeline(move |ratio| {
            let mut s = st.borrow_mut();
            let (span_ms, _start_ms, _end_ms) = waveform_window(&s);
            let total_dur_ms = total_timeline_duration_ms(&s, span_ms);
            let next_ph = ((ratio.clamp(0.0, 1.0) as f64) * (total_dur_ms as f64)) as i64;
            s.playhead_ms = next_ph;
            if !s.is_playing
                && s.last_pan_fetch.elapsed() >= std::time::Duration::from_millis(120)
                && let Some(vp) = s.video_path.clone()
            {
                s.last_pan_fetch = std::time::Instant::now();
                spawn_video_frame_fetch(uw.clone(), vp, s.playhead_ms, s.video_w, s.video_h);
            }
            if let Some(u) = uw.upgrade() {
                follow_timeline_to_playhead(&u, &mut s, true);
                sync_waveform_fast(&u, &s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let pb = Rc::clone(&playback);
        let uw = ui_weak.clone();
        ui.on_scroll_timeline_up(move || {
            let mut s = st.borrow_mut();
            let was_playing = s.scroll_drag_was_playing;
            s.scroll_drag_was_playing = false;
            if was_playing {
                if let Some(vp) = s.video_path.clone() {
                    let ph = s.playhead_ms;
                    start_playback_session(&mut s, &pb, vp, ph, None);
                }
                if let Some(u) = uw.upgrade() {
                    u.set_is_playing(s.is_playing);
                    sync_waveform_fast(&u, &s);
                }
            } else if let Some(ref vp) = s.video_path {
                spawn_video_frame_fetch(
                    uw.clone(),
                    vp.clone(),
                    s.playhead_ms,
                    s.video_w,
                    s.video_h,
                );
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let pb = Rc::clone(&playback);
        let uw = ui_weak.clone();
        ui.on_jump_to_cue(move |id| {
            let mut s = st.borrow_mut();
            let prev_id = s.active_cue_id;
            let target_id = id as u64;
            let mut filter_reset = false;
            let found = s
                .ctrl
                .subtitle
                .cues
                .iter()
                .enumerate()
                .find(|(_, c)| c.id == target_id)
                .map(|(idx, c)| (idx, c.text.trim().is_empty(), c.start.as_millis_rounded()));
            if let Some((idx, is_empty, start_ms)) = found {
                let has_qc = s.cached_sev_map.borrow().contains_key(&(idx + 1));
                if (s.browse_filter == 1 && !is_empty) || (s.browse_filter == 2 && !has_qc) {
                    s.browse_filter = 0;
                    filter_reset = true;
                }
                s.playhead_ms = start_ms;
            }
            s.active_cue_id = target_id;
            s.text_edit_checkpoint_cue = None;
            if s.is_playing {
                if let Some(vp) = s.video_path.clone() {
                    let ph = s.playhead_ms;
                    start_playback_session(&mut s, &pb, vp, ph, None);
                }
            } else if let Some(ref vp) = s.video_path {
                spawn_video_frame_fetch(uw.clone(), vp.clone(), s.playhead_ms, s.video_w, s.video_h);
            }
            if let Some(u) = uw.upgrade() {
                if filter_reset {
                    sync_to_window(&u, &s);
                } else {
                    sync_active_cue_fast(&u, &s, prev_id);
                }
                request_browse_scroll_to_active(&u, &mut s);
            }
        });
    }

    macro_rules! wire0 {
        ($cb:ident, $body:expr) => {{
            let st = Rc::clone(&state);
            let uw = ui_weak.clone();
            ui.$cb(move || {
                $body(&mut st.borrow_mut());
                if let Some(u) = uw.upgrade() {
                    sync_to_window(&u, &st.borrow());
                }
            });
        }};
    }

    wire0!(on_toggle_auto_update, |s: &mut UiState| {
        s.settings.auto_check_updates = !s.settings.auto_check_updates;
        save_settings(&s.settings);
    });
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_toggle_follow_timeline(move || {
            let mut s = st.borrow_mut();
            s.settings.follow_timeline = !s.settings.follow_timeline;
            save_settings(&s.settings);
            let on = s.settings.follow_timeline;
            let is_fa = s.settings.ui_persian;
            if let Some(u) = uw.upgrade() {
                u.set_follow_timeline(on);
                if on {
                    follow_timeline_to_playhead(&u, &mut s, true);
                }
                show_toast(
                    &u,
                    if on {
                        if is_fa {
                            "همگام‌سازی لیست با تایم‌لاین فعال شد"
                        } else {
                            "Timeline auto-follow enabled"
                        }
                    } else if is_fa {
                        "همگام‌سازی لیست با تایم‌لاین خاموش شد"
                    } else {
                        "Timeline auto-follow paused"
                    },
                    TOAST_INFO,
                );
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_toggle_editor_auto_correct(move || {
            let mut s = st.borrow_mut();
            s.settings.editor_auto_correct = !s.settings.editor_auto_correct;
            save_settings(&s.settings);
            let on = s.settings.editor_auto_correct;
            let is_fa = s.settings.ui_persian;
            if let Some(u) = uw.upgrade() {
                u.set_editor_auto_correct(on);
                show_toast(
                    &u,
                    if on {
                        if is_fa {
                            "اصلاح خودکار غلط املایی کیبورد فعال شد"
                        } else {
                            "Keyboard auto-correct enabled"
                        }
                    } else if is_fa {
                        "اصلاح خودکار غلط املایی کیبورد خاموش شد"
                    } else {
                        "Keyboard auto-correct disabled"
                    },
                    TOAST_INFO,
                );
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let pb = Rc::clone(&playback);
        let uw = ui_weak.clone();
        ui.on_set_playback_quality(move |q_idx| {
            let mut s = st.borrow_mut();
            let q = PlaybackQuality::from_int(q_idx);
            s.settings.playback_quality = q;
            save_settings(&s.settings);
            STILL_FRAME_WIDTH.store(q.still_frame_width(), Ordering::Relaxed);
            let is_fa = s.settings.ui_persian;

            if s.is_playing {
                if let Some(vp) = s.video_path.clone() {
                    let ph = s.playhead_ms;
                    let stop_at = s.play_stop_at_ms;
                    start_playback_session(&mut s, &pb, vp, ph, stop_at);
                }
            } else if let Some(ref vp) = s.video_path {
                spawn_video_frame_fetch(
                    uw.clone(),
                    vp.clone(),
                    s.playhead_ms,
                    s.video_w,
                    s.video_h,
                );
            }

            if let Some(u) = uw.upgrade() {
                u.set_playback_quality(q.to_int());
                u.set_playback_engine_label(SharedString::from(pb.backend_label(is_fa)));
                let label = match q {
                    PlaybackQuality::Eco => {
                        if is_fa {
                            "کیفیت پخش: اقتصادی (480p · 20fps)"
                        } else {
                            "Playback quality: Eco (480p · 20fps)"
                        }
                    }
                    PlaybackQuality::Balanced => {
                        if is_fa {
                            "کیفیت پخش: HD پیشنهادی (720p · 24fps)"
                        } else {
                            "Playback quality: HD Balanced (720p · 24fps)"
                        }
                    }
                    PlaybackQuality::High => {
                        if is_fa {
                            "کیفیت پخش: عالی (960p · 30fps)"
                        } else {
                            "Playback quality: High (960p · 30fps)"
                        }
                    }
                };
                show_toast(&u, label, TOAST_INFO);
            }
        });
    }
    // Appearance & Layout Customization callbacks (Dual UI Style, Accent, Theme, UI Scale & Element Rearrangement)
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_set_ui_style(move |style_idx| {
            let mut s = st.borrow_mut();
            let style = UiStyle::from_int(style_idx);
            s.settings.ui_style = style;
            save_settings(&s.settings);
            let is_fa = s.settings.ui_persian;
            if let Some(u) = uw.upgrade() {
                sync_to_window(&u, &s);
                if u.get_in_editor() {
                    request_browse_scroll_to_active(&u, &mut s);
                }
                show_toast(
                    &u,
                    if style == UiStyle::Modern {
                        if is_fa { "رابط کاربری مدرن فعال شد" } else { "Modern UI style enabled" }
                    } else if is_fa {
                        "رابط کاربری کلاسیک (پیش‌فرض) فعال شد"
                    } else {
                        "Classic UI (Default) enabled"
                    },
                    TOAST_OK,
                );
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_set_accent_preset(move |accent_idx| {
            let mut s = st.borrow_mut();
            let accent = AccentColor::from_int(accent_idx);
            s.settings.accent_color = accent;
            save_settings(&s.settings);
            let is_fa = s.settings.ui_persian;
            if let Some(u) = uw.upgrade() {
                sync_to_window(&u, &s);
                let msg = match accent {
                    AccentColor::Emerald => if is_fa { "رنگ تأکید: زمردی" } else { "Accent color: Emerald" },
                    AccentColor::Indigo => if is_fa { "رنگ تأکید: نیلی" } else { "Accent color: Indigo" },
                    AccentColor::Cyan => if is_fa { "رنگ تأکید: آبی یخی" } else { "Accent color: Cyan" },
                    AccentColor::Amber => if is_fa { "رنگ تأکید: کهربایی" } else { "Accent color: Amber" },
                    AccentColor::Rose => if is_fa { "رنگ تأکید: رز" } else { "Accent color: Rose" },
                    AccentColor::Graphite => if is_fa { "رنگ تأکید: تک‌رنگ گرافیتی" } else { "Accent color: Graphite Mono" },
                };
                show_toast(&u, msg, TOAST_OK);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_set_theme_mode(move |mode_idx| {
            let mut s = st.borrow_mut();
            let mode = ThemeMode::from_int(mode_idx);
            s.settings.theme_mode = mode;
            save_settings(&s.settings);
            let is_fa = s.settings.ui_persian;
            if let Some(u) = uw.upgrade() {
                sync_to_window(&u, &s);
                let msg = match mode {
                    ThemeMode::SoftLight => {
                        if is_fa { "تم روشن ملایم فعال شد" } else { "Soft Light theme enabled" }
                    }
                    ThemeMode::Dim => {
                        if is_fa { "تم ذغالی نرم فعال شد" } else { "Dim Charcoal theme enabled" }
                    }
                    ThemeMode::Amoled => {
                        if is_fa { "تم مشکی خالص OLED فعال شد" } else { "AMOLED Pure Black enabled" }
                    }
                    ThemeMode::Dark => {
                        if is_fa { "تم تیره پیش‌فرض فعال شد" } else { "Dark theme enabled" }
                    }
                };
                show_toast(&u, msg, TOAST_OK);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_set_corner_style(move |corner_idx| {
            let mut s = st.borrow_mut();
            let style = CornerStyle::from_int(corner_idx);
            s.settings.corner_style = style;
            save_settings(&s.settings);
            let is_fa = s.settings.ui_persian;
            if let Some(u) = uw.upgrade() {
                sync_to_window(&u, &s);
                let msg = match style {
                    CornerStyle::Sharp => if is_fa { "شکل گوشه‌ها: تیز و فنی" } else { "Corners: Sharp" },
                    CornerStyle::Soft => if is_fa { "شکل گوشه‌ها: نرم و گرد" } else { "Corners: Soft" },
                    CornerStyle::Default => if is_fa { "شکل گوشه‌ها: پیش‌فرض" } else { "Corners: Default" },
                };
                show_toast(&u, msg, TOAST_OK);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_set_ui_scale_preset(move |preset_idx| {
            let mut s = st.borrow_mut();
            let preset = UiScalePreset::from_int(preset_idx);
            s.settings.ui_scale = preset;
            save_settings(&s.settings);
            let is_fa = s.settings.ui_persian;
            if let Some(u) = uw.upgrade() {
                sync_to_window(&u, &s);
                if u.get_in_editor() {
                    request_browse_scroll_to_active(&u, &mut s);
                }
                let msg = match preset {
                    UiScalePreset::Normal => {
                        if is_fa { "اندازه رابط کاربری: معمولی (1.0×)" } else { "UI size: Normal (1.0×)" }
                    }
                    UiScalePreset::Large => {
                        if is_fa { "اندازه رابط کاربری: بزرگ (1.12×)" } else { "UI size: Large (1.12×)" }
                    }
                    UiScalePreset::ExtraLarge => {
                        if is_fa { "اندازه رابط کاربری: خیلی بزرگ (1.24×)" } else { "UI size: Extra Large (1.24×)" }
                    }
                };
                show_toast(&u, msg, TOAST_OK);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_set_list_density(move |density_idx| {
            let mut s = st.borrow_mut();
            let density = ListDensity::from_int(density_idx);
            s.settings.list_density = density;
            save_settings(&s.settings);
            let is_fa = s.settings.ui_persian;
            if let Some(u) = uw.upgrade() {
                sync_to_window(&u, &s);
                if u.get_in_editor() {
                    request_browse_scroll_to_active(&u, &mut s);
                }
                let msg = match density {
                    ListDensity::Compact => if is_fa { "تراکم لیست: فشرده" } else { "List density: Compact" },
                    ListDensity::Balanced => if is_fa { "تراکم لیست: متعادل" } else { "List density: Balanced" },
                    ListDensity::Comfortable => if is_fa { "تراکم لیست: راحت" } else { "List density: Cozy" },
                };
                show_toast(&u, msg, TOAST_INFO);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_set_video_stage_size(move |sz_idx| {
            let mut s = st.borrow_mut();
            let sz = StageSizePreset::from_int(sz_idx);
            s.settings.video_stage_size = sz;
            save_settings(&s.settings);
            let is_fa = s.settings.ui_persian;
            if let Some(u) = uw.upgrade() {
                sync_to_window(&u, &s);
                let msg = match sz {
                    StageSizePreset::Compact => if is_fa { "ارتفاع ویدیو: کوچک" } else { "Video height: Compact" },
                    StageSizePreset::Default => if is_fa { "ارتفاع ویدیو: پیش‌فرض" } else { "Video height: Default" },
                    StageSizePreset::Large => if is_fa { "ارتفاع ویدیو: بزرگ" } else { "Video height: Large" },
                };
                show_toast(&u, msg, TOAST_INFO);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_set_compact_wf_size(move |sz_idx| {
            let mut s = st.borrow_mut();
            let sz = StageSizePreset::from_int(sz_idx);
            s.settings.compact_wf_size = sz;
            save_settings(&s.settings);
            let is_fa = s.settings.ui_persian;
            if let Some(u) = uw.upgrade() {
                sync_to_window(&u, &s);
                let msg = match sz {
                    StageSizePreset::Compact => if is_fa { "ارتفاع ویوفورم مرور: باریک" } else { "Browse waveform: Slim" },
                    StageSizePreset::Default => if is_fa { "ارتفاع ویوفورم مرور: پیش‌فرض" } else { "Browse waveform: Default" },
                    StageSizePreset::Large => if is_fa { "ارتفاع ویوفورم مرور: بلند" } else { "Browse waveform: Tall" },
                };
                show_toast(&u, msg, TOAST_INFO);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_set_waveform_theme(move |wf_idx| {
            let mut s = st.borrow_mut();
            let theme = WaveformTheme::from_int(wf_idx);
            s.settings.waveform_theme = theme;
            save_settings(&s.settings);
            let is_fa = s.settings.ui_persian;
            if let Some(u) = uw.upgrade() {
                sync_to_window(&u, &s);
                let msg = match theme {
                    WaveformTheme::Emerald => if is_fa { "رنگ موج صدا: زمردی" } else { "Waveform color: Emerald" },
                    WaveformTheme::Accent => if is_fa { "رنگ موج صدا: هم‌رنگ تم" } else { "Waveform color: Match Accent" },
                    WaveformTheme::Ocean => if is_fa { "رنگ موج صدا: اقیانوسی" } else { "Waveform color: Ocean" },
                    WaveformTheme::Amber => if is_fa { "رنگ موج صدا: کهربایی" } else { "Waveform color: Amber" },
                };
                show_toast(&u, msg, TOAST_OK);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_set_overlay_size_preset(move |ov_idx| {
            let mut s = st.borrow_mut();
            let sz = OverlaySizePreset::from_int(ov_idx);
            s.settings.overlay_size = sz;
            save_settings(&s.settings);
            let is_fa = s.settings.ui_persian;
            if let Some(u) = uw.upgrade() {
                sync_to_window(&u, &s);
                let msg = match sz {
                    OverlaySizePreset::Small => if is_fa { "اندازه زیرنویس روی ویدیو: کوچک" } else { "Overlay text: Small" },
                    OverlaySizePreset::Medium => if is_fa { "اندازه زیرنویس روی ویدیو: متوسط" } else { "Overlay text: Medium" },
                    OverlaySizePreset::Large => if is_fa { "اندازه زیرنویس روی ویدیو: بزرگ" } else { "Overlay text: Large" },
                    OverlaySizePreset::ExtraLarge => if is_fa { "اندازه زیرنویس روی ویدیو: خیلی بزرگ" } else { "Overlay text: Extra Large" },
                };
                show_toast(&u, msg, TOAST_INFO);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_set_overlay_bg_style(move |bg_idx| {
            let mut s = st.borrow_mut();
            let bg = OverlayBgStyle::from_int(bg_idx);
            s.settings.overlay_bg_style = bg;
            save_settings(&s.settings);
            let is_fa = s.settings.ui_persian;
            if let Some(u) = uw.upgrade() {
                sync_to_window(&u, &s);
                let msg = match bg {
                    OverlayBgStyle::DarkBox => if is_fa { "کادر زیرنویس: تیره استاندارد" } else { "Overlay box: Dark" },
                    OverlayBgStyle::SubtleTint => if is_fa { "کادر زیرنویس: نیمه‌شفاف" } else { "Overlay box: Subtle" },
                    OverlayBgStyle::SolidBlack => if is_fa { "کادر زیرنویس: مشکی کامل" } else { "Overlay box: Solid Black" },
                    OverlayBgStyle::CleanOutline => if is_fa { "کادر زیرنویس: شفاف با حاشیه" } else { "Overlay box: Clean" },
                };
                show_toast(&u, msg, TOAST_INFO);
            }
        });
    }
    macro_rules! wire_layout_toggle {
        ($cb:ident, $field:ident, $fa_on:expr, $fa_off:expr, $en_on:expr, $en_off:expr) => {{
            let st = Rc::clone(&state);
            let uw = ui_weak.clone();
            ui.$cb(move || {
                let mut s = st.borrow_mut();
                s.settings.$field = !s.settings.$field;
                let on = s.settings.$field;
                let is_fa = s.settings.ui_persian;
                save_settings(&s.settings);
                if let Some(u) = uw.upgrade() {
                    sync_to_window(&u, &s);
                    show_toast(
                        &u,
                        if is_fa {
                            if on { $fa_on } else { $fa_off }
                        } else if on {
                            $en_on
                        } else {
                            $en_off
                        },
                        TOAST_INFO,
                    );
                }
            });
        }};
    }
    wire_layout_toggle!(
        on_toggle_nav_bar_top,
        nav_bar_top,
        "نوار تب‌ها به بالای صفحه منتقل شد",
        "نوار تب‌ها به پایین صفحه برگشت",
        "Tab bar moved to top",
        "Tab bar returned to bottom"
    );
    wire_layout_toggle!(
        on_toggle_waveform_above_video,
        waveform_above_video,
        "ویوفورم بالای ویدیو قرار گرفت",
        "ویدیو بالای ویوفورم برگشت",
        "Waveform placed above video",
        "Video placed above waveform"
    );
    wire_layout_toggle!(
        on_toggle_swap_bar_sides,
        swap_bar_sides,
        "دکمه منو به راست و پرچم به چپ رفت",
        "چیدمان منو و پرچم به پیش‌فرض برگشت",
        "Menu moved right, QC Flag moved left",
        "Menu & QC Flag reset to default"
    );
    wire_layout_toggle!(
        on_toggle_ref_below_editor,
        ref_below_editor,
        "کارت متن مرجع زیر کادر ترجمه قرار گرفت",
        "کارت متن مرجع بالای کادر ترجمه برگشت",
        "Reference placed below editor",
        "Reference placed above editor"
    );
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_reset_ui_customization(move || {
            let mut s = st.borrow_mut();
            s.settings.ui_style = UiStyle::Classic;
            s.settings.accent_color = AccentColor::Emerald;
            s.settings.theme_mode = ThemeMode::Dark;
            s.settings.corner_style = CornerStyle::Default;
            s.settings.ui_scale = UiScalePreset::Normal;
            s.settings.list_density = ListDensity::Balanced;
            s.settings.video_stage_size = StageSizePreset::Default;
            s.settings.compact_wf_size = StageSizePreset::Default;
            s.settings.waveform_theme = WaveformTheme::Emerald;
            s.settings.overlay_size = OverlaySizePreset::Medium;
            s.settings.overlay_bg_style = OverlayBgStyle::DarkBox;
            s.settings.nav_bar_top = false;
            s.settings.waveform_above_video = false;
            s.settings.swap_bar_sides = false;
            s.settings.ref_below_editor = false;
            s.settings.reset_desktop_layout();
            save_settings(&s.settings);
            let is_fa = s.settings.ui_persian;
            if let Some(u) = uw.upgrade() {
                sync_to_window(&u, &s);
                if u.get_in_editor() {
                    request_browse_scroll_to_active(&u, &mut s);
                }
                show_toast(
                    &u,
                    if is_fa {
                        "ظاهر و چیدمان به پیش‌فرض بازنشانی شد"
                    } else {
                        "Appearance & layout reset to defaults"
                    },
                    TOAST_OK,
                );
            }
        });
    }
    wire0!(on_cycle_sub_dir, |s: &mut UiState| {
        s.settings.sub_dir_mode = match s.settings.sub_dir_mode {
            TextDirection::Auto => TextDirection::Rtl,
            TextDirection::Rtl => TextDirection::Ltr,
            TextDirection::Ltr => TextDirection::Auto,
        };
        save_settings(&s.settings);
    });
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_undo(move || {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            if s.ctrl.undo().is_some() {
                s.pending_style = None;
                s.text_edit_checkpoint_cue = None;
                if !s.ctrl.subtitle.cues.iter().any(|c| c.id == s.active_cue_id) {
                    s.active_cue_id = s.ctrl.subtitle.cues.first().map(|c| c.id).unwrap_or(0);
                }
                if let Some(c) = s.ctrl.subtitle.cues.iter().find(|c| c.id == s.active_cue_id) {
                    s.playhead_ms = c.start.as_millis_rounded();
                    if !s.is_playing
                        && let Some(ref vp) = s.video_path
                    {
                        spawn_video_frame_fetch(
                            uw.clone(),
                            vp.clone(),
                            s.playhead_ms,
                            s.video_w,
                            s.video_h,
                        );
                    }
                }
                s.mark_dirty();
                if let Some(u) = uw.upgrade() {
                    sync_to_window(&u, &s);
                    request_browse_scroll_to_active(&u, &mut s);
                    show_toast(&u, if is_fa { "بازگشت انجام شد" } else { "Undone" }, TOAST_INFO);
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_redo(move || {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            if s.ctrl.redo().is_some() {
                s.pending_style = None;
                s.text_edit_checkpoint_cue = None;
                if !s.ctrl.subtitle.cues.iter().any(|c| c.id == s.active_cue_id) {
                    s.active_cue_id = s.ctrl.subtitle.cues.first().map(|c| c.id).unwrap_or(0);
                }
                if let Some(c) = s.ctrl.subtitle.cues.iter().find(|c| c.id == s.active_cue_id) {
                    s.playhead_ms = c.start.as_millis_rounded();
                    if !s.is_playing
                        && let Some(ref vp) = s.video_path
                    {
                        spawn_video_frame_fetch(
                            uw.clone(),
                            vp.clone(),
                            s.playhead_ms,
                            s.video_w,
                            s.video_h,
                        );
                    }
                }
                s.mark_dirty();
                if let Some(u) = uw.upgrade() {
                    sync_to_window(&u, &s);
                    request_browse_scroll_to_active(&u, &mut s);
                    show_toast(&u, if is_fa { "انجام مجدد" } else { "Redone" }, TOAST_INFO);
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_toggle_lock(move || {
            let mut s = st.borrow_mut();
            s.lock_timing = !s.lock_timing;
            let locked = s.lock_timing;
            let is_fa = s.settings.ui_persian;
            if let Some(u) = uw.upgrade() {
                sync_to_window(&u, &s);
                show_toast(
                    &u,
                    if locked {
                        if is_fa { "زمان‌بندی قفل شد" } else { "Timing locked" }
                    } else if is_fa {
                        "قفل زمان‌بندی باز شد"
                    } else {
                        "Timing unlocked"
                    },
                    if locked { TOAST_WARN } else { TOAST_OK },
                );
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_toggle_inspector(move || {
            let mut s = st.borrow_mut();
            s.inspector_open = !s.inspector_open;
            if let Some(u) = uw.upgrade() {
                u.set_inspector_open(s.inspector_open);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_cycle_preset(move || {
            let mut s = st.borrow_mut();
            let next_mode = (s.settings.desktop_layout_mode + 1) % 3;
            s.settings.desktop_layout_mode = next_mode;
            s.studio_preset = next_mode as i32;
            save_settings(&s.settings);
            if let Some(u) = uw.upgrade() {
                u.set_studio_preset(s.studio_preset);
                sync_desktop_layout_props(&u, &s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_set_desktop_layout_mode(move |mode| {
            let mut s = st.borrow_mut();
            let m = mode.clamp(0, 2) as u8;
            if s.settings.desktop_layout_mode == m {
                return;
            }
            s.settings.desktop_layout_mode = m;
            s.studio_preset = m as i32;
            save_settings(&s.settings);
            if let Some(u) = uw.upgrade() {
                u.set_studio_preset(s.studio_preset);
                sync_desktop_layout_props(&u, &s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_swap_desktop_slots(move |a, b| {
            if !(0..4).contains(&a) || !(0..4).contains(&b) || a == b {
                return;
            }
            let mut s = st.borrow_mut();
            let mut slots = AppSettings::sanitize_desktop_slots(s.settings.desktop_slots);
            slots.swap(a as usize, b as usize);
            s.settings.desktop_slots = slots;
            save_settings(&s.settings);
            if let Some(u) = uw.upgrade() {
                sync_desktop_layout_props(&u, &s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        ui.on_commit_desktop_layout(move |top_x, bot_x, split_y, insp_w| {
            let mut s = st.borrow_mut();
            s.settings.desktop_top_split_x = (top_x.clamp(0.22, 0.78) * 1000.0).round() as u16;
            s.settings.desktop_bot_split_x = (bot_x.clamp(0.22, 0.78) * 1000.0).round() as u16;
            s.settings.desktop_split_y = (split_y.clamp(0.22, 0.78) * 1000.0).round() as u16;
            s.settings.desktop_inspector_width = insp_w.clamp(220.0, 520.0).round() as u16;
            save_settings(&s.settings);
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_toggle_desktop_wide_top(move || {
            let mut s = st.borrow_mut();
            s.settings.desktop_wide_on_top = !s.settings.desktop_wide_on_top;
            save_settings(&s.settings);
            if let Some(u) = uw.upgrade() {
                sync_desktop_layout_props(&u, &s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_toggle_desktop_inspector_side(move || {
            let mut s = st.borrow_mut();
            s.settings.desktop_inspector_right = !s.settings.desktop_inspector_right;
            save_settings(&s.settings);
            if let Some(u) = uw.upgrade() {
                sync_desktop_layout_props(&u, &s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_reset_desktop_layout(move || {
            let mut s = st.borrow_mut();
            s.settings.reset_desktop_layout();
            s.studio_preset = 0;
            save_settings(&s.settings);
            let is_fa = s.settings.ui_persian;
            if let Some(u) = uw.upgrade() {
                u.set_studio_preset(0);
                sync_desktop_layout_props(&u, &s);
                show_toast(
                    &u,
                    if is_fa {
                        "چیدمان و اندازه پنل‌ها به حالت پیش‌فرض برگشت"
                    } else {
                        "Desktop pane layout reset to default"
                    },
                    TOAST_INFO,
                );
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_toggle_snap_cut(move || {
            let mut s = st.borrow_mut();
            s.snap_cut = !s.snap_cut;
            if let Some(u) = uw.upgrade() {
                u.set_snap_cut(s.snap_cut);
                sync_waveform_fast(&u, &s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_toggle_snap_vad(move || {
            let mut s = st.borrow_mut();
            s.snap_vad = !s.snap_vad;
            if let Some(u) = uw.upgrade() {
                u.set_snap_vad(s.snap_vad);
                sync_waveform_fast(&u, &s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_zoom_in(move || {
            let mut s = st.borrow_mut();
            s.zoom = (s.zoom + 0.5).min(8.0);
            if let Some(u) = uw.upgrade() {
                sync_waveform_fast(&u, &s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_zoom_out(move || {
            let mut s = st.borrow_mut();
            s.zoom = (s.zoom - 0.5).max(0.5);
            if let Some(u) = uw.upgrade() {
                sync_waveform_fast(&u, &s);
            }
        });
    }
    wire0!(on_insert_zwnj, |s: &mut UiState| {
        let active_id = s.active_cue_id;
        if let Some(idx) = s.ctrl.subtitle.cues.iter().position(|c| c.id == active_id) {
            s.ensure_text_edit_checkpoint(active_id);
            let env = resolve_active_envelope(s, &s.ctrl.subtitle.cues[idx]);
            if s.raw_markup_mode || env.is_multi_span {
                s.ctrl.subtitle.cues[idx].text.push('\u{200c}');
            } else {
                let mut clean = env.clean_text.clone();
                clean.push('\u{200c}');
                s.ctrl.subtitle.cues[idx].text = env.compose(&clean);
            }
            s.mark_dirty();
        }
    });
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_auto_balance(move || {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            if let Some(idx) = s.ctrl.subtitle.cues.iter().position(|c| c.id == s.active_cue_id) {
                let changed = s.ctrl.auto_break_cue(idx);
                if changed {
                    s.mark_dirty();
                }
                if let Some(u) = uw.upgrade() {
                    sync_to_window(&u, &s);
                    show_toast(
                        &u,
                        if changed {
                            if is_fa { "تراز ۲ سطر انجام شد" } else { "Balanced to 2 lines" }
                        } else if is_fa {
                            "خط از قبل تراز است ✓"
                        } else {
                            "Line is already balanced ✓"
                        },
                        if changed { TOAST_OK } else { TOAST_INFO },
                    );
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_split_cue(move || {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            if s.lock_timing {
                if let Some(u) = uw.upgrade() {
                    show_locked_toast(&u, is_fa);
                }
                return;
            }
            if let Some(idx) = s.ctrl.subtitle.cues.iter().position(|c| c.id == s.active_cue_id)
                && s.ctrl.split_at(idx).is_ok()
            {
                s.text_edit_checkpoint_cue = None;
                s.mark_dirty();
                if let Some(u) = uw.upgrade() {
                    sync_to_window(&u, &s);
                    show_toast(
                        &u,
                        if is_fa { "خط به دو بخش تقسیم شد" } else { "Cue split into two" },
                        TOAST_OK,
                    );
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let pb = Rc::clone(&playback);
        let uw = ui_weak.clone();
        ui.on_prev_cue(move || {
            let mut s = st.borrow_mut();
            if let Some(idx) = s.ctrl.subtitle.cues.iter().position(|c| c.id == s.active_cue_id)
                && idx > 0
            {
                let prev_active = s.active_cue_id;
                let (prev_id, prev_start) = {
                    let prev = &s.ctrl.subtitle.cues[idx - 1];
                    (prev.id, prev.start.as_millis_rounded())
                };
                s.active_cue_id = prev_id;
                s.playhead_ms = prev_start;
                s.text_edit_checkpoint_cue = None;
                if s.is_playing {
                    if let Some(vp) = s.video_path.clone() {
                        start_playback_session(&mut s, &pb, vp, prev_start, None);
                    }
                } else if let Some(ref vp) = s.video_path {
                    spawn_video_frame_fetch(uw.clone(), vp.clone(), s.playhead_ms, s.video_w, s.video_h);
                }
                if let Some(u) = uw.upgrade() {
                    sync_active_cue_fast(&u, &s, prev_active);
                    request_browse_scroll_to_active(&u, &mut s);
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let pb = Rc::clone(&playback);
        let uw = ui_weak.clone();
        ui.on_next_cue(move || {
            let mut s = st.borrow_mut();
            if let Some(idx) = s.ctrl.subtitle.cues.iter().position(|c| c.id == s.active_cue_id)
                && idx + 1 < s.ctrl.subtitle.cues.len()
            {
                let prev_active = s.active_cue_id;
                let (next_id, next_start) = {
                    let next = &s.ctrl.subtitle.cues[idx + 1];
                    (next.id, next.start.as_millis_rounded())
                };
                s.active_cue_id = next_id;
                s.playhead_ms = next_start;
                s.text_edit_checkpoint_cue = None;
                if s.is_playing {
                    if let Some(vp) = s.video_path.clone() {
                        start_playback_session(&mut s, &pb, vp, next_start, None);
                    }
                } else if let Some(ref vp) = s.video_path {
                    spawn_video_frame_fetch(uw.clone(), vp.clone(), s.playhead_ms, s.video_w, s.video_h);
                }
                if let Some(u) = uw.upgrade() {
                    sync_active_cue_fast(&u, &s, prev_active);
                    request_browse_scroll_to_active(&u, &mut s);
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_add_cue_after(move || {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            if s.lock_timing {
                if let Some(u) = uw.upgrade() {
                    show_locked_toast(&u, is_fa);
                }
                return;
            }
            let start_ms = s
                .ctrl
                .subtitle
                .cues
                .iter()
                .find(|c| c.id == s.active_cue_id)
                .map(|c| c.end.as_millis_rounded() + 100)
                .unwrap_or(s.playhead_ms);
            let id = s.ctrl.commit_spotted_cue(start_ms, start_ms + 2500, 0, "");
            s.active_cue_id = id;
            s.playhead_ms = start_ms;
            s.text_edit_checkpoint_cue = None;
            s.mark_dirty();
            if let Some(ref vp) = s.video_path {
                spawn_video_frame_fetch(uw.clone(), vp.clone(), s.playhead_ms, s.video_w, s.video_h);
            }
            if let Some(u) = uw.upgrade() {
                sync_to_window(&u, &s);
                show_toast(
                    &u,
                    if is_fa { "خط جدید اضافه شد" } else { "New cue added" },
                    TOAST_OK,
                );
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_copy_ref_to_active(move || {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            let active_id = s.active_cue_id;
            let Some(idx) = s.ctrl.subtitle.cues.iter().position(|c| c.id == active_id) else {
                return;
            };
            let Some(ref_txt) = s
                .ref_sub
                .as_ref()
                .and_then(|r| find_aligned_ref_cue(&s.ctrl.subtitle.cues[idx], r))
                .map(|rc| {
                    subcore::richtext::strip_tags(&rc.text)
                        .replace("\\N", "\n")
                        .replace("\\n", "\n")
                })
                .filter(|t| !t.is_empty())
            else {
                return;
            };
            {
                let ctrl = &mut s.ctrl;
                ctrl.history.checkpoint("Copy reference", &ctrl.subtitle);
                ctrl.subtitle.cues[idx].text = ref_txt;
            }
            s.pending_style = None;
            s.text_edit_checkpoint_cue = None;
            s.mark_dirty();
            if let Some(u) = uw.upgrade() {
                sync_to_window(&u, &s);
                show_toast(
                    &u,
                    if is_fa { "متن اصلی در ترجمه کپی شد" } else { "Reference copied to editor" },
                    TOAST_INFO,
                );
            }
        });
    }
    wire!(on_format_active, |s: &mut UiState, kind: SharedString| {
        let active_id = s.active_cue_id;
        let Some(idx) = s.ctrl.subtitle.cues.iter().position(|c| c.id == active_id) else {
            return;
        };
        let is_empty = s.ctrl.subtitle.cues[idx].text.trim().is_empty();
        let env = resolve_active_envelope(s, &s.ctrl.subtitle.cues[idx]);
        let prefers_ass = cue_prefers_ass(&s.ctrl.subtitle.cues[idx].text, &s.ctrl.subtitle);
        match kind.as_str() {
            "italic" | "bold" | "underline" => {
                let flag = match kind.as_str() {
                    "italic" => StyleFlag::Italic,
                    "bold" => StyleFlag::Bold,
                    _ => StyleFlag::Underline,
                };
                if is_empty {
                    let mut st = env.style;
                    match flag {
                        StyleFlag::Italic => st.italic = !st.italic,
                        StyleFlag::Bold => st.bold = !st.bold,
                        StyleFlag::Underline => st.underline = !st.underline,
                    }
                    s.pending_style = Some((active_id, st));
                } else {
                    let next = toggle_cue_style_flag(&s.ctrl.subtitle.cues[idx].text, flag, prefers_ass);
                    let ctrl = &mut s.ctrl;
                    ctrl.history.checkpoint("Format cue", &ctrl.subtitle);
                    ctrl.subtitle.cues[idx].text = next;
                    s.text_edit_checkpoint_cue = None;
                    s.mark_dirty();
                }
            }
            "music" => {
                let next_raw = if env.is_multi_span {
                    let mut rt = subcore::richtext::RichText::parse(&s.ctrl.subtitle.cues[idx].text);
                    let first_i = rt.spans.iter().position(|sp| !sp.text.is_empty());
                    let last_i = rt.spans.iter().rposition(|sp| !sp.text.is_empty());
                    if let (Some(fi), Some(li)) = (first_i, last_i) {
                        let starts = rt.spans[fi].text.starts_with("♪ ");
                        let ends = rt.spans[li].text.ends_with(" ♪");
                        if starts && ends && (fi != li || rt.spans[fi].text.len() > 6) {
                            rt.spans[fi].text = rt.spans[fi]
                                .text
                                .strip_prefix("♪ ")
                                .unwrap_or(&rt.spans[fi].text)
                                .to_string();
                            rt.spans[li].text = rt.spans[li]
                                .text
                                .strip_suffix(" ♪")
                                .unwrap_or(&rt.spans[li].text)
                                .to_string();
                        } else if starts {
                            rt.spans[fi].text = rt.spans[fi]
                                .text
                                .strip_prefix("♪ ")
                                .unwrap_or(&rt.spans[fi].text)
                                .to_string();
                        } else {
                            rt.spans[fi].text = format!("♪ {}", rt.spans[fi].text);
                            rt.spans[li].text.push_str(" ♪");
                        }
                    }
                    if prefers_ass {
                        rt.to_ass_text()
                    } else {
                        rt.to_srt_html()
                    }
                } else {
                    let mut clean = env.clean_text.clone();
                    if clean.starts_with("♪ ") && clean.ends_with(" ♪") && clean.len() > 6 {
                        clean = clean
                            .strip_prefix("♪ ")
                            .unwrap_or(&clean)
                            .strip_suffix(" ♪")
                            .unwrap_or(&clean)
                            .to_string();
                    } else if clean.starts_with("♪ ") {
                        clean = clean.strip_prefix("♪ ").unwrap_or(&clean).to_string();
                    } else {
                        clean = format!("♪ {clean} ♪");
                    }
                    env.compose(&clean)
                };
                let ctrl = &mut s.ctrl;
                ctrl.history.checkpoint("Format cue", &ctrl.subtitle);
                ctrl.subtitle.cues[idx].text = next_raw;
                s.text_edit_checkpoint_cue = None;
                s.mark_dirty();
            }
            "dash" => {
                let next_raw = if env.is_multi_span {
                    let mut rt = subcore::richtext::RichText::parse(&s.ctrl.subtitle.cues[idx].text);
                    if let Some(fi) = rt.spans.iter().position(|sp| !sp.text.is_empty()) {
                        if let Some(stripped) = rt.spans[fi].text.strip_prefix("- ") {
                            rt.spans[fi].text = stripped.to_string();
                        } else {
                            rt.spans[fi].text = format!("- {}", rt.spans[fi].text);
                        }
                    }
                    if prefers_ass {
                        rt.to_ass_text()
                    } else {
                        rt.to_srt_html()
                    }
                } else {
                    let mut clean = env.clean_text.clone();
                    if let Some(stripped) = clean.strip_prefix("- ") {
                        clean = stripped.to_string();
                    } else {
                        clean = format!("- {clean}");
                    }
                    env.compose(&clean)
                };
                let ctrl = &mut s.ctrl;
                ctrl.history.checkpoint("Format cue", &ctrl.subtitle);
                ctrl.subtitle.cues[idx].text = next_raw;
                s.text_edit_checkpoint_cue = None;
                s.mark_dirty();
            }
            _ => {}
        }
    });
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_set_active_color(move |hex| {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            let active_id = s.active_cue_id;
            let Some(idx) = s.ctrl.subtitle.cues.iter().position(|c| c.id == active_id) else {
                return;
            };
            let trimmed = hex.trim();
            let parsed_color = if trimmed.is_empty() {
                None
            } else if let Some(c) = subcore::model::Color::parse(trimmed) {
                Some(c)
            } else {
                if let Some(u) = uw.upgrade() {
                    show_toast(
                        &u,
                        if is_fa { "کد رنگ معتبر نیست (مثال: #FFE066)" } else { "Invalid color hex (e.g. #FFE066)" },
                        TOAST_WARN,
                    );
                }
                return;
            };

            let is_empty = s.ctrl.subtitle.cues[idx].text.trim().is_empty();
            if is_empty {
                let mut pending = resolve_active_envelope(&s, &s.ctrl.subtitle.cues[idx]).style;
                pending.color = parsed_color;
                s.pending_style = Some((active_id, pending));
            } else {
                let prefers_ass = cue_prefers_ass(&s.ctrl.subtitle.cues[idx].text, &s.ctrl.subtitle);
                let next = set_cue_inline_color(&s.ctrl.subtitle.cues[idx].text, parsed_color, prefers_ass);
                let ctrl = &mut s.ctrl;
                ctrl.history.checkpoint("Set cue color", &ctrl.subtitle);
                ctrl.subtitle.cues[idx].text = next;
                s.mark_dirty();
            }
            if let Some(u) = uw.upgrade() {
                sync_to_window(&u, &s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_set_active_align(move |an| {
            let mut s = st.borrow_mut();
            let active_id = s.active_cue_id;
            let Some(idx) = s.ctrl.subtitle.cues.iter().position(|c| c.id == active_id) else {
                return;
            };
            let base_align = resolve_base_style(&s.ctrl.subtitle.cues[idx], &s.ctrl.subtitle)
                .map(|b| b.alignment)
                .unwrap_or(2);
            let target_align = if (1..=9).contains(&an) && (an as u8) != base_align {
                Some(an as u8)
            } else {
                None
            };
            let is_empty = s.ctrl.subtitle.cues[idx].text.trim().is_empty();
            if is_empty {
                let mut pending = resolve_active_envelope(&s, &s.ctrl.subtitle.cues[idx]).style;
                pending.alignment = target_align;
                s.pending_style = Some((active_id, pending));
            } else {
                let prefers_ass = cue_prefers_ass(&s.ctrl.subtitle.cues[idx].text, &s.ctrl.subtitle);
                let next = set_cue_alignment_with_base(
                    &s.ctrl.subtitle.cues[idx].text,
                    target_align,
                    base_align,
                    prefers_ass,
                );
                let ctrl = &mut s.ctrl;
                ctrl.history.checkpoint("Set cue alignment", &ctrl.subtitle);
                ctrl.subtitle.cues[idx].text = next;
                s.text_edit_checkpoint_cue = None;
                s.mark_dirty();
            }
            if let Some(u) = uw.upgrade() {
                sync_to_window(&u, &s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_toggle_raw_mode(move || {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            s.raw_markup_mode = !s.raw_markup_mode;
            let on = s.raw_markup_mode;
            if let Some(u) = uw.upgrade() {
                sync_to_window(&u, &s);
                show_toast(
                    &u,
                    if on {
                        if is_fa { "حالت کد خام HTML/ASS فعال شد" } else { "Raw HTML/ASS markup mode enabled" }
                    } else if is_fa {
                        "حالت ویرایش تمیز (بدون تگ) فعال شد"
                    } else {
                        "Clean tag-shielded mode enabled"
                    },
                    TOAST_INFO,
                );
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_fix_active_tags(move || {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            let active_id = s.active_cue_id;
            let Some(idx) = s.ctrl.subtitle.cues.iter().position(|c| c.id == active_id) else {
                return;
            };
            let prefers_ass = cue_prefers_ass(&s.ctrl.subtitle.cues[idx].text, &s.ctrl.subtitle);
            let repaired = repair_cue_tags(&s.ctrl.subtitle.cues[idx].text, prefers_ass);
            let ctrl = &mut s.ctrl;
            ctrl.history.checkpoint("Repair HTML/ASS tags", &ctrl.subtitle);
            ctrl.subtitle.cues[idx].text = repaired;
            s.mark_dirty();
            if let Some(u) = uw.upgrade() {
                sync_to_window(&u, &s);
                show_toast(
                    &u,
                    if is_fa { "تگ‌های شکسته خط اصلاح شدند ✓" } else { "Broken tags repaired ✓" },
                    TOAST_OK,
                );
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_clear_active_styles(move || {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            let active_id = s.active_cue_id;
            if s.pending_style.as_ref().is_some_and(|(pid, _)| *pid == active_id) {
                s.pending_style = None;
            }
            if let Some(idx) = s.ctrl.subtitle.cues.iter().position(|c| c.id == active_id) {
                let is_empty = s.ctrl.subtitle.cues[idx].text.trim().is_empty();
                if is_empty {
                    // Explicit plain override suppresses bilingual auto-inherit on this empty cue
                    s.pending_style = Some((active_id, CueVisualStyle::default()));
                } else {
                    if s.pending_style.as_ref().is_some_and(|(pid, _)| *pid == active_id) {
                        s.pending_style = None;
                    }
                    let plain = clear_cue_inline_styles(&s.ctrl.subtitle.cues[idx].text);
                    let had_style = s.ctrl.subtitle.cues[idx]
                        .style
                        .as_deref()
                        .is_some_and(|n| !n.is_empty() && !n.eq_ignore_ascii_case("default"));
                    if plain != s.ctrl.subtitle.cues[idx].text || had_style {
                        let ctrl = &mut s.ctrl;
                        ctrl.history.checkpoint("Clear cue styles", &ctrl.subtitle);
                        ctrl.subtitle.cues[idx].text = plain;
                        if had_style {
                            ctrl.subtitle.cues[idx].style = Some("Default".to_string());
                        }
                        s.mark_dirty();
                    }
                }
            }
            if let Some(u) = uw.upgrade() {
                sync_to_window(&u, &s);
                show_toast(
                    &u,
                    if is_fa { "استایل‌های خط پاک شدند" } else { "Line styles cleared" },
                    TOAST_INFO,
                );
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_toggle_auto_inherit_ref_style(move || {
            let mut s = st.borrow_mut();
            s.settings.auto_inherit_ref_style = !s.settings.auto_inherit_ref_style;
            let on = s.settings.auto_inherit_ref_style;
            let is_fa = s.settings.ui_persian;
            save_settings(&s.settings);
            if let Some(u) = uw.upgrade() {
                sync_to_window(&u, &s);
                show_toast(
                    &u,
                    if on {
                        if is_fa { "ارث‌بری خودکار استایل خط مرجع روشن شد ✓" } else { "Auto-inherit reference style ON ✓" }
                    } else if is_fa {
                        "ارث‌بری خودکار استایل خاموش شد"
                    } else {
                        "Auto-inherit reference style OFF"
                    },
                    TOAST_INFO,
                );
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_open_styles_sheet(move || {
            let s = st.borrow();
            if let Some(u) = uw.upgrade() {
                sync_styles_sheet_data(&u, &s);
                u.set_styles_open(true);
            }
        });
    }
    {
        let uw = ui_weak.clone();
        ui.on_close_styles_sheet(move || {
            if let Some(u) = uw.upgrade() {
                u.set_styles_open(false);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_styles_create_preset(move |kind| {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            let def_font = s.settings.sub_font_fa.clone();
            let preset = preset_ass_style(kind.as_str(), &def_font);
            let pname = preset.name.clone();
            {
                let ctrl = &mut s.ctrl;
                ctrl.history.checkpoint("Add ASS preset style", &ctrl.subtitle);
                upsert_ass_style(&mut ctrl.subtitle, preset, &def_font);
            }
            s.mark_dirty();
            if let Some(u) = uw.upgrade() {
                sync_to_window(&u, &s);
                show_toast(
                    &u,
                    if is_fa {
                        format!("استایل ASS «{pname}» اضافه شد ✓")
                    } else {
                        format!("Added ASS style \"{pname}\" ✓")
                    },
                    TOAST_OK,
                );
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_styles_save_ass(move |name, font, size, phex, ohex, bold, italic, underline, opaque_box, align| {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            // Strip commas and newlines so ASS `[V4+ Styles]` CSV format stays strictly valid
            let clean_name: String = name
                .trim()
                .chars()
                .filter(|c| !matches!(c, ',' | '\r' | '\n'))
                .collect();
            let clean_name = clean_name.trim();
            if clean_name.is_empty() {
                return;
            }
            let def_font = s.settings.sub_font_fa.clone();
            let clean_font: String = font
                .trim()
                .chars()
                .filter(|c| !matches!(c, ',' | '\r' | '\n'))
                .collect();
            let primary = subcore::model::Color::parse(phex.as_str()).unwrap_or(subcore::model::Color::WHITE);
            let outline = subcore::model::Color::parse(ohex.as_str()).unwrap_or(subcore::model::Color::BLACK);
            // Clone existing style if updating so unexposed ASS fields (margins, scale, shadow, spacing) stay intact
            let mut style = s
                .ctrl
                .subtitle
                .styles
                .iter()
                .find(|st| st.name.eq_ignore_ascii_case(clean_name))
                .cloned()
                .unwrap_or_else(|| subcore::model::StyleDef {
                    encoding: 178,
                    ..subcore::model::StyleDef::default()
                });
            style.name = clean_name.to_string();
            style.font_name = if clean_font.trim().is_empty() {
                def_font.clone()
            } else {
                clean_font.trim().to_string()
            };
            style.font_size = size.clamp(16, 120);
            style.primary_color = primary;
            style.outline_color = outline;
            style.bold = bold;
            style.italic = italic;
            style.underline = underline;
            style.border_style = if opaque_box { 3 } else { 1 };
            style.alignment = align.clamp(1, 9) as u8;
            {
                let ctrl = &mut s.ctrl;
                ctrl.history.checkpoint("Save ASS style", &ctrl.subtitle);
                upsert_ass_style(&mut ctrl.subtitle, style, &def_font);
            }
            s.mark_dirty();
            if let Some(u) = uw.upgrade() {
                sync_to_window(&u, &s);
                show_toast(
                    &u,
                    if is_fa {
                        format!("استایل «{clean_name}» ذخیره شد ✓")
                    } else {
                        format!("Saved ASS style \"{clean_name}\" ✓")
                    },
                    TOAST_OK,
                );
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_styles_apply_active(move |style_name| {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            let active_id = s.active_cue_id;
            let def_font = s.settings.sub_font_fa.clone();
            let Some(idx) = s.ctrl.subtitle.cues.iter().position(|c| c.id == active_id) else {
                return;
            };
            {
                let ctrl = &mut s.ctrl;
                ctrl.history.checkpoint("Assign ASS style", &ctrl.subtitle);
                ensure_default_ass_style(&mut ctrl.subtitle, &def_font);
                ctrl.subtitle.cues[idx].style = Some(style_name.to_string());
            }
            s.mark_dirty();
            if let Some(u) = uw.upgrade() {
                sync_to_window(&u, &s);
                show_toast(
                    &u,
                    if is_fa {
                        format!("استایل «{style_name}» به خط فعلی اعمال شد ✓")
                    } else {
                        format!("Applied style \"{style_name}\" to active cue ✓")
                    },
                    TOAST_OK,
                );
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_styles_delete_ass(move |style_name| {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            let deleted = {
                let ctrl = &mut s.ctrl;
                ctrl.history.checkpoint("Delete ASS style", &ctrl.subtitle);
                delete_ass_style(&mut ctrl.subtitle, style_name.as_str())
            };
            if deleted {
                s.mark_dirty();
                if let Some(u) = uw.upgrade() {
                    sync_to_window(&u, &s);
                    show_toast(
                        &u,
                        if is_fa {
                            format!("استایل «{style_name}» حذف شد")
                        } else {
                            format!("Deleted style \"{style_name}\"")
                        },
                        TOAST_INFO,
                    );
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_styles_run_recipe(move |recipe| {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            let (changed, msg_fa, msg_en) = match recipe.as_str() {
                "lyrics_yellow" => {
                    let spec = BulkStyleSpec {
                        color: Some(Some(subcore::model::Color::rgb(0xFF, 0xE0, 0x66))),
                        alignment: Some(8),
                        italic: Some(true),
                        ..BulkStyleSpec::default()
                    };
                    let mut next_doc = s.ctrl.subtitle.clone();
                    let n = apply_bulk_style(&mut next_doc, BulkStylePattern::Lyrics, &spec);
                    if n > 0 {
                        let ctrl = &mut s.ctrl;
                        ctrl.history.checkpoint("Bulk style lyrics", &ctrl.subtitle);
                        ctrl.subtitle = next_doc;
                    }
                    (n, format!("{n} خط شعر استایل‌دهی شد ✓"), format!("Styled {n} lyric cues ✓"))
                }
                "signs_cyan" => {
                    let spec = BulkStyleSpec {
                        color: Some(Some(subcore::model::Color::rgb(0x67, 0xE8, 0xF9))),
                        alignment: Some(8),
                        ..BulkStyleSpec::default()
                    };
                    let mut next_doc = s.ctrl.subtitle.clone();
                    let n = apply_bulk_style(&mut next_doc, BulkStylePattern::Signs, &spec);
                    if n > 0 {
                        let ctrl = &mut s.ctrl;
                        ctrl.history.checkpoint("Bulk style signs", &ctrl.subtitle);
                        ctrl.subtitle = next_doc;
                    }
                    (n, format!("{n} تابلو استایل‌دهی شد ✓"), format!("Styled {n} sign cues ✓"))
                }
                "repair_tags" => {
                    let mut next_doc = s.ctrl.subtitle.clone();
                    let n = repair_all_broken_tags(&mut next_doc);
                    if n > 0 {
                        let ctrl = &mut s.ctrl;
                        ctrl.history.checkpoint("Repair all broken tags", &ctrl.subtitle);
                        ctrl.subtitle = next_doc;
                    }
                    (n, format!("{n} خط دارای تگ شکسته تعمیر شد ✓"), format!("Repaired {n} cues with broken tags ✓"))
                }
                "sync_ref" => {
                    let n = if let Some(ref ref_sub) = s.ref_sub {
                        let mut next_doc = s.ctrl.subtitle.clone();
                        let cnt = sync_styles_from_reference(&mut next_doc, ref_sub);
                        if cnt > 0 {
                            let ctrl = &mut s.ctrl;
                            ctrl.history.checkpoint("Sync styles from reference", &ctrl.subtitle);
                            ctrl.subtitle = next_doc;
                        }
                        cnt
                    } else {
                        0
                    };
                    (n, format!("استایل {n} خط از مرجع منتقل شد ✓"), format!("Synced styles onto {n} cues from reference ✓"))
                }
                "clear_all" => {
                    let mut next_doc = s.ctrl.subtitle.clone();
                    let n = clear_all_cue_styles(&mut next_doc);
                    if n > 0 {
                        let ctrl = &mut s.ctrl;
                        ctrl.history.checkpoint("Strip all styles", &ctrl.subtitle);
                        ctrl.subtitle = next_doc;
                    }
                    (n, format!("استایل {n} خط پاک‌سازی شد"), format!("Cleared styles from {n} cues"))
                }
                _ => (0, String::new(), String::new()),
            };
            if changed > 0 {
                s.mark_dirty();
            }
            if let Some(u) = uw.upgrade() {
                sync_to_window(&u, &s);
                let txt = if changed > 0 {
                    if is_fa { msg_fa } else { msg_en }
                } else if is_fa {
                    "خط منطبق جدیدی برای تغییر وجود نداشت".to_string()
                } else {
                    "No matching cues needed changes".to_string()
                };
                show_toast(&u, txt, if changed > 0 { TOAST_OK } else { TOAST_INFO });
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_styles_run_custom_bulk(move |pat_idx, color_cmd, align_val, italic_mode, bold_mode| {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            let pattern = BulkStylePattern::from_idx(pat_idx);
            let color = match color_cmd.trim() {
                "keep" => None,
                "reset" => Some(None),
                hex => subcore::model::Color::parse(hex).map(Some),
            };
            let spec = BulkStyleSpec {
                color,
                alignment: if (1..=9).contains(&align_val) { Some(align_val as u8) } else { None },
                italic: match italic_mode {
                    1 => Some(true),
                    0 => Some(false),
                    _ => None,
                },
                bold: match bold_mode {
                    1 => Some(true),
                    0 => Some(false),
                    _ => None,
                },
                underline: None,
                ass_style_name: None,
            };
            let mut next_doc = s.ctrl.subtitle.clone();
            let n = apply_bulk_style(&mut next_doc, pattern, &spec);
            if n > 0 {
                let ctrl = &mut s.ctrl;
                ctrl.history.checkpoint("Custom bulk style", &ctrl.subtitle);
                ctrl.subtitle = next_doc;
                s.mark_dirty();
            }
            if let Some(u) = uw.upgrade() {
                sync_to_window(&u, &s);
                show_toast(
                    &u,
                    if n > 0 {
                        if is_fa { format!("استایل روی {n} خط اعمال شد ✓") } else { format!("Applied style to {n} cues ✓") }
                    } else if is_fa {
                        "تغییری اعمال نشد".to_string()
                    } else {
                        "No cues changed".to_string()
                    },
                    if n > 0 { TOAST_OK } else { TOAST_INFO },
                );
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let pb = Rc::clone(&playback);
        let uw = ui_weak.clone();
        ui.on_next_qc(move || {
            let mut s = st.borrow_mut();
            let qc = s.ctrl.run_qc();
            let real_issues: Vec<_> = qc
                .issues
                .iter()
                .filter(|iss| iss.code != "qc.empty_cue")
                .collect();
            let pool: Vec<_> = if !real_issues.is_empty() {
                real_issues
            } else {
                qc.issues.iter().collect()
            };
            if pool.is_empty() {
                return;
            }
            let cur_idx = s
                .ctrl
                .subtitle
                .cues
                .iter()
                .position(|c| c.id == s.active_cue_id)
                .map(|i| i + 1)
                .unwrap_or(0);
            let picked = pool
                .iter()
                .find(|iss| iss.cue_number > cur_idx)
                .unwrap_or(&pool[0]);
            let target = s
                .ctrl
                .subtitle
                .cues
                .get(picked.cue_number.saturating_sub(1))
                .map(|cue| {
                    (
                        cue.id,
                        cue.start.as_millis_rounded(),
                        cue.text.trim().is_empty(),
                        picked.cue_number,
                    )
                });
            if let Some((cid, start_ms, is_empty, num)) = target {
                let has_qc = s.cached_sev_map.borrow().contains_key(&num);
                if (s.browse_filter == 1 && !is_empty) || (s.browse_filter == 2 && !has_qc) {
                    s.browse_filter = 0;
                }
                s.active_cue_id = cid;
                s.playhead_ms = start_ms;
                s.text_edit_checkpoint_cue = None;
            }
            if s.is_playing {
                if let Some(vp) = s.video_path.clone() {
                    let ph = s.playhead_ms;
                    start_playback_session(&mut s, &pb, vp, ph, None);
                }
            } else if let Some(ref vp) = s.video_path {
                spawn_video_frame_fetch(uw.clone(), vp.clone(), s.playhead_ms, s.video_w, s.video_h);
            }
            if let Some(u) = uw.upgrade() {
                sync_to_window(&u, &s);
                request_browse_scroll_to_active(&u, &mut s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_mark_spot_toggle(move || {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            if s.lock_timing {
                if let Some(u) = uw.upgrade() {
                    show_locked_toast(&u, is_fa);
                }
                return;
            }
            let committed = if let Some(start) = s.spotting_start_ms.take() {
                let end_ms = s.playhead_ms.max(start + 900);
                let id = s.ctrl.commit_spotted_cue(start, end_ms, 0, "New cue");
                s.active_cue_id = id;
                s.mark_dirty();
                true
            } else {
                s.spotting_start_ms = Some(s.playhead_ms);
                false
            };
            if let Some(u) = uw.upgrade() {
                sync_to_window(&u, &s);
                show_toast(
                    &u,
                    if committed {
                        if is_fa { "خط جدید روی تایم‌لاین ثبت شد" } else { "Spotted new cue on timeline" }
                    } else if is_fa {
                        "زمان شروع ثبت شد — برای ثبت پایان بزنید"
                    } else {
                        "In-point marked — tap again for Out"
                    },
                    if committed { TOAST_OK } else { TOAST_INFO },
                );
            }
        });
    }

    // ── Desktop Audio Volume / Mute & Inline Cue Operations ──────────────────
    {
        let st = Rc::clone(&state);
        let pb = Rc::clone(&playback);
        let uw = ui_weak.clone();
        ui.on_toggle_mute(move || {
            let mut s = st.borrow_mut();
            s.audio_muted = pb.toggle_mute();
            if let Some(u) = uw.upgrade() {
                u.set_audio_muted(s.audio_muted);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let pb = Rc::clone(&playback);
        let uw = ui_weak.clone();
        ui.on_step_volume(move |delta| {
            let mut s = st.borrow_mut();
            let next = (s.audio_volume_pct + delta).clamp(0, 100);
            s.audio_volume_pct = next;
            pb.set_volume_pct(next as u32);
            if next > 0 && s.audio_muted {
                s.audio_muted = pb.toggle_mute();
            }
            if let Some(u) = uw.upgrade() {
                u.set_audio_volume_pct(s.audio_volume_pct);
                u.set_audio_muted(s.audio_muted);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_move_word_up(move || {
            let mut s = st.borrow_mut();
            let Some(idx) = s.ctrl.subtitle.cues.iter().position(|c| c.id == s.active_cue_id) else {
                return;
            };
            if s.ctrl.move_word_up_cue(idx) {
                s.mark_dirty();
                if let Some(u) = uw.upgrade() {
                    sync_to_window(&u, &s);
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_move_word_down(move || {
            let mut s = st.borrow_mut();
            let Some(idx) = s.ctrl.subtitle.cues.iter().position(|c| c.id == s.active_cue_id) else {
                return;
            };
            if s.ctrl.move_word_down_cue(idx) {
                s.mark_dirty();
                if let Some(u) = uw.upgrade() {
                    sync_to_window(&u, &s);
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_merge_next_cue(move || {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            if s.lock_timing {
                if let Some(u) = uw.upgrade() {
                    show_locked_toast(&u, is_fa);
                }
                return;
            }
            let Some(idx) = s.ctrl.subtitle.cues.iter().position(|c| c.id == s.active_cue_id) else {
                return;
            };
            if s.ctrl.merge_next(idx, false).is_ok() {
                s.mark_dirty();
                if let Some(u) = uw.upgrade() {
                    sync_to_window(&u, &s);
                    show_toast(
                        &u,
                        if is_fa { "با خط بعدی ادغام شد" } else { "Merged with next cue" },
                        TOAST_OK,
                    );
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_insert_cue_before(move || {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            if s.lock_timing {
                if let Some(u) = uw.upgrade() {
                    show_locked_toast(&u, is_fa);
                }
                return;
            }
            let idx = s
                .ctrl
                .subtitle
                .cues
                .iter()
                .position(|c| c.id == s.active_cue_id)
                .unwrap_or(0);
            let new_id = s.ctrl.insert_cue_before(idx);
            s.active_cue_id = new_id;
            if let Some(c) = s.ctrl.subtitle.cues.iter().find(|c| c.id == new_id) {
                s.playhead_ms = c.start.as_millis_rounded();
            }
            s.mark_dirty();
            if let Some(u) = uw.upgrade() {
                sync_to_window(&u, &s);
                request_browse_scroll_to_active(&u, &mut s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_duplicate_active_cue(move || {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            if s.lock_timing {
                if let Some(u) = uw.upgrade() {
                    show_locked_toast(&u, is_fa);
                }
                return;
            }
            let Some(idx) = s.ctrl.subtitle.cues.iter().position(|c| c.id == s.active_cue_id) else {
                return;
            };
            if let Some(new_id) = s.ctrl.duplicate_cue(idx) {
                s.active_cue_id = new_id;
                s.mark_dirty();
                if let Some(u) = uw.upgrade() {
                    sync_to_window(&u, &s);
                    request_browse_scroll_to_active(&u, &mut s);
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_delete_active_cue(move || {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            if s.lock_timing {
                if let Some(u) = uw.upgrade() {
                    show_locked_toast(&u, is_fa);
                }
                return;
            }
            let active = s.active_cue_id;
            if let Some(next_id) = s.ctrl.delete_cue(active) {
                s.active_cue_id = next_id;
                s.mark_dirty();
            } else if !s.ctrl.subtitle.cues.is_empty() || active != 0 {
                s.active_cue_id = 0;
                s.mark_dirty();
            }
            if let Some(u) = uw.upgrade() {
                sync_to_window(&u, &s);
            }
        });
    }

    // ── Two-Point / Visual Sync (Subtitle Edit Point Sync) ───────────────────
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_sync_capture_point(move |slot| {
            let s = st.borrow();
            let cue_tc = s
                .ctrl
                .subtitle
                .cues
                .iter()
                .find(|c| c.id == s.active_cue_id)
                .map(|c| fmt_tc(c.start.as_millis_rounded()))
                .unwrap_or_else(|| "00:00:00,000".to_string());
            let ph_tc = fmt_tc(s.playhead_ms);
            if let Some(u) = uw.upgrade() {
                match slot {
                    0 => u.set_sync_pt1_orig(SharedString::from(cue_tc)),
                    1 => u.set_sync_pt1_target(SharedString::from(ph_tc)),
                    2 => u.set_sync_pt2_orig(SharedString::from(cue_tc)),
                    _ => u.set_sync_pt2_target(SharedString::from(ph_tc)),
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let pb = Rc::clone(&playback);
        let uw = ui_weak.clone();
        ui.on_sync_apply_two_point(move |o1, t1, o2, t2| {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            if s.lock_timing {
                if let Some(u) = uw.upgrade() {
                    show_locked_toast(&u, is_fa);
                }
                return;
            }
            match apply_two_point_sync(&mut s.ctrl, o1.as_str(), t1.as_str(), o2.as_str(), t2.as_str()) {
                Ok((scale, offset_ms)) => {
                    s.mark_dirty();
                    if let Some(c) = s.ctrl.subtitle.cues.iter().find(|c| c.id == s.active_cue_id) {
                        s.playhead_ms = c.start.as_millis_rounded();
                    }
                    if s.is_playing {
                        if let Some(vp) = s.video_path.clone() {
                            let ph = s.playhead_ms;
                            start_playback_session(&mut s, &pb, vp, ph, None);
                        }
                    } else if let Some(ref vp) = s.video_path {
                        spawn_video_frame_fetch(uw.clone(), vp.clone(), s.playhead_ms, s.video_w, s.video_h);
                    }
                    let msg = if is_fa {
                        format!("سینک دو نقطه‌ای اعمال شد (ضریب {scale:.5} · آفست {offset_ms:+}ms)")
                    } else {
                        format!("Point Sync applied (scale {scale:.5} · offset {offset_ms:+} ms)")
                    };
                    if let Some(u) = uw.upgrade() {
                        u.set_sync_is_error(false);
                        u.set_sync_status(SharedString::from(msg.as_str()));
                        sync_to_window(&u, &s);
                        show_toast(&u, msg, TOAST_OK);
                    }
                }
                Err(e) => {
                    if let Some(u) = uw.upgrade() {
                        u.set_sync_is_error(true);
                        u.set_sync_status(SharedString::from(e.as_str()));
                        show_toast(&u, e, TOAST_ERR);
                    }
                }
            }
        });
    }

    // ── Fix Common Errors & Persian ZWNJ Studio Callbacks ────────────────────
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_open_fix_errors(move |tab| {
            let s = st.borrow();
            if let Some(u) = uw.upgrade() {
                u.set_fix_errors_tab(tab.clamp(0, 1));
                u.set_fix_status_msg(SharedString::from(""));
                u.set_fix_status_ok(false);
                sync_fix_errors_ui(&u, &s);
                let prev = if tab == 1 {
                    preview_persian_studio(&s.ctrl.subtitle, &s.persian_cfg, s.settings.ui_persian)
                } else {
                    preview_fix_common_errors(
                        &s.ctrl.subtitle,
                        &s.fix_rule_flags,
                        &s.ctrl.qc_profile,
                        s.settings.ui_persian,
                    )
                };
                sync_fix_preview_ui(&u, &prev);
                u.set_fix_errors_open(true);
            }
        });
    }
    {
        let uw = ui_weak.clone();
        ui.on_close_fix_errors(move || {
            if let Some(u) = uw.upgrade() {
                u.set_fix_errors_open(false);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_fix_set_tab(move |tab| {
            let s = st.borrow();
            if let Some(u) = uw.upgrade() {
                u.set_fix_errors_tab(tab.clamp(0, 1));
                u.set_fix_status_msg(SharedString::from(""));
                let prev = if tab == 1 {
                    preview_persian_studio(&s.ctrl.subtitle, &s.persian_cfg, s.settings.ui_persian)
                } else {
                    preview_fix_common_errors(
                        &s.ctrl.subtitle,
                        &s.fix_rule_flags,
                        &s.ctrl.qc_profile,
                        s.settings.ui_persian,
                    )
                };
                sync_fix_preview_ui(&u, &prev);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_fix_toggle_rule(move |idx| {
            let mut s = st.borrow_mut();
            if let Some(flag) = s.fix_rule_flags.get_mut(idx as usize) {
                *flag = !*flag;
            }
            if let Some(u) = uw.upgrade() {
                sync_fix_errors_ui(&u, &s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_fix_apply_rule_preset(move |preset| {
            let mut s = st.borrow_mut();
            s.fix_rule_flags = fix_rule_preset_flags(preset);
            if let Some(u) = uw.upgrade() {
                sync_fix_errors_ui(&u, &s);
                let prev = preview_fix_common_errors(
                    &s.ctrl.subtitle,
                    &s.fix_rule_flags,
                    &s.ctrl.qc_profile,
                    s.settings.ui_persian,
                );
                sync_fix_preview_ui(&u, &prev);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_fix_preview_common(move || {
            let s = st.borrow();
            let prev = preview_fix_common_errors(
                &s.ctrl.subtitle,
                &s.fix_rule_flags,
                &s.ctrl.qc_profile,
                s.settings.ui_persian,
            );
            if let Some(u) = uw.upgrade() {
                sync_fix_preview_ui(&u, &prev);
                let msg = if s.settings.ui_persian {
                    format!("{} مورد اصلاح پیشنهادی پیدا شد.", prev.total_changes)
                } else {
                    format!("Found {} proposed fix(es).", prev.total_changes)
                };
                u.set_fix_status_ok(prev.total_changes > 0);
                u.set_fix_status_msg(SharedString::from(msg));
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_fix_apply_common(move || {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            let flags = s.fix_rule_flags.clone();
            let n = apply_fix_common_errors(&mut s.ctrl, &flags);
            if n > 0 {
                s.mark_dirty();
            }
            if let Some(u) = uw.upgrade() {
                let prev = preview_fix_common_errors(
                    &s.ctrl.subtitle,
                    &s.fix_rule_flags,
                    &s.ctrl.qc_profile,
                    is_fa,
                );
                sync_fix_preview_ui(&u, &prev);
                let msg = if n > 0 {
                    if is_fa {
                        format!("{n} خطا با موفقیت اصلاح شد (قابل بازگشت با Undo)")
                    } else {
                        format!("Applied {n} fix(es) (undoable with Ctrl+Z)")
                    }
                } else if is_fa {
                    "هیچ خطایی برای قوانین انتخاب‌شده یافت نشد".to_string()
                } else {
                    "No issues found for selected rules".to_string()
                };
                u.set_fix_status_ok(n > 0);
                u.set_fix_status_msg(SharedString::from(msg.as_str()));
                sync_to_window(&u, &s);
                if n > 0 {
                    show_toast(&u, msg, TOAST_OK);
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_fix_apply_persian_preset(move |preset| {
            let mut s = st.borrow_mut();
            s.persian_cfg = PersianStudioConfig::from_preset(preset);
            if let Some(u) = uw.upgrade() {
                sync_fix_errors_ui(&u, &s);
                let prev = preview_persian_studio(&s.ctrl.subtitle, &s.persian_cfg, s.settings.ui_persian);
                sync_fix_preview_ui(&u, &prev);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_fix_toggle_fa_opt(move |opt| {
            let mut s = st.borrow_mut();
            match opt {
                0 => s.persian_cfg.normalize_letters = !s.persian_cfg.normalize_letters,
                1 => s.persian_cfg.fix_zwnj_prefixes = !s.persian_cfg.fix_zwnj_prefixes,
                2 => s.persian_cfg.fix_joined_mi = !s.persian_cfg.fix_joined_mi,
                3 => s.persian_cfg.fix_zwnj_suffixes = !s.persian_cfg.fix_zwnj_suffixes,
                4 => s.persian_cfg.fix_zwnj_compounds = !s.persian_cfg.fix_zwnj_compounds,
                5 => s.persian_cfg.fix_punctuation = !s.persian_cfg.fix_punctuation,
                6 => s.persian_cfg.fix_spacing = !s.persian_cfg.fix_spacing,
                7 => s.persian_cfg.convert_quotes_to_guillemets = !s.persian_cfg.convert_quotes_to_guillemets,
                8 => s.persian_cfg.strip_kashida = !s.persian_cfg.strip_kashida,
                _ => {}
            }
            if let Some(u) = uw.upgrade() {
                sync_fix_errors_ui(&u, &s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_fix_set_fa_ezafe(move |m| {
            let mut s = st.borrow_mut();
            s.persian_cfg.ezafe_mode = m.clamp(0, 2);
            if let Some(u) = uw.upgrade() {
                sync_fix_errors_ui(&u, &s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_fix_set_fa_digits(move |m| {
            let mut s = st.borrow_mut();
            s.persian_cfg.digit_mode = m.clamp(0, 2);
            if let Some(u) = uw.upgrade() {
                sync_fix_errors_ui(&u, &s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_fix_preview_persian(move || {
            let s = st.borrow();
            let prev = preview_persian_studio(&s.ctrl.subtitle, &s.persian_cfg, s.settings.ui_persian);
            if let Some(u) = uw.upgrade() {
                sync_fix_preview_ui(&u, &prev);
                let msg = if s.settings.ui_persian {
                    format!("{} خط قابل ویراستاری فارسی است.", prev.total_changes)
                } else {
                    format!("Found {} cue(s) to polish.", prev.total_changes)
                };
                u.set_fix_status_ok(prev.total_changes > 0);
                u.set_fix_status_msg(SharedString::from(msg));
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_fix_apply_persian(move || {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            let cfg = s.persian_cfg.clone();
            let n = apply_persian_studio(&mut s.ctrl, &cfg);
            if n > 0 {
                s.mark_dirty();
            }
            if let Some(u) = uw.upgrade() {
                let prev = preview_persian_studio(&s.ctrl.subtitle, &s.persian_cfg, is_fa);
                sync_fix_preview_ui(&u, &prev);
                let msg = if n > 0 {
                    if is_fa {
                        format!("ویراستاری فارسی روی {n} خط اعمال شد")
                    } else {
                        format!("Polished Persian orthography on {n} cue(s)")
                    }
                } else if is_fa {
                    "متن فارسی از قبل استاندارد و تمیز است".to_string()
                } else {
                    "Subtitle is already clean".to_string()
                };
                u.set_fix_status_ok(n > 0);
                u.set_fix_status_msg(SharedString::from(msg.as_str()));
                sync_to_window(&u, &s);
                if n > 0 {
                    show_toast(&u, msg, TOAST_OK);
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_fix_jump_to_cue_number(move |num| {
            let mut s = st.borrow_mut();
            let idx = (num.max(1) as usize).saturating_sub(1);
            if let Some((cid, st_ms)) = s
                .ctrl
                .subtitle
                .cues
                .get(idx)
                .map(|c| (c.id, c.start.as_millis_rounded()))
            {
                s.active_cue_id = cid;
                s.playhead_ms = st_ms;
            }
            if let Some(u) = uw.upgrade() {
                u.set_fix_errors_open(false);
                sync_to_window(&u, &s);
                request_browse_scroll_to_active(&u, &mut s);
            }
        });
    }

    // ── Subtitle Edit Pro Tools & Statistics Callbacks ───────────────────────
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_open_se_tools(move |tab| {
            let s = st.borrow();
            if let Some(u) = uw.upgrade() {
                u.set_se_tools_tab(tab.clamp(0, 3));
                u.set_se_tools_status(SharedString::from(""));
                u.set_se_tools_ok(false);
                sync_se_tools_stats_ui(&u, &s);
                u.set_se_tools_open(true);
            }
        });
    }
    {
        let uw = ui_weak.clone();
        ui.on_close_se_tools(move || {
            if let Some(u) = uw.upgrade() {
                u.set_se_tools_open(false);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_se_tools_set_tab(move |tab| {
            let s = st.borrow();
            if let Some(u) = uw.upgrade() {
                u.set_se_tools_tab(tab.clamp(0, 3));
                if tab == 3 {
                    sync_se_tools_stats_ui(&u, &s);
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_se_tools_duration_limits(move |mn, mx, g| {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            if s.lock_timing {
                if let Some(u) = uw.upgrade() {
                    show_locked_toast(&u, is_fa);
                }
                return;
            }
            let n = apply_duration_limits(
                &mut s.ctrl,
                parse_i64_or(mn.as_str(), 1000),
                parse_i64_or(mx.as_str(), 7000),
                parse_i64_or(g.as_str(), 40),
            );
            if n > 0 {
                s.mark_dirty();
            }
            let msg = if is_fa {
                format!("مدت نمایش {n} خط تنظیم شد")
            } else {
                format!("Adjusted duration on {n} cue(s)")
            };
            if let Some(u) = uw.upgrade() {
                u.set_se_tools_ok(n > 0);
                u.set_se_tools_status(SharedString::from(msg.as_str()));
                sync_se_tools_stats_ui(&u, &s);
                sync_to_window(&u, &s);
                if n > 0 {
                    show_toast(&u, msg, TOAST_OK);
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_se_tools_bridge_gaps(move |mx, tg| {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            if s.lock_timing {
                if let Some(u) = uw.upgrade() {
                    show_locked_toast(&u, is_fa);
                }
                return;
            }
            let n = apply_bridge_gaps(
                &mut s.ctrl,
                parse_i64_or(mx.as_str(), 250),
                parse_i64_or(tg.as_str(), 40),
            );
            if n > 0 {
                s.mark_dirty();
            }
            let msg = if is_fa {
                format!("فاصله کوتاه {n} خط بسته شد")
            } else {
                format!("Bridged {n} short gap(s)")
            };
            if let Some(u) = uw.upgrade() {
                u.set_se_tools_ok(n > 0);
                u.set_se_tools_status(SharedString::from(msg.as_str()));
                sync_se_tools_stats_ui(&u, &s);
                sync_to_window(&u, &s);
                if n > 0 {
                    show_toast(&u, msg, TOAST_OK);
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_se_tools_remove_hi(move |brackets, parens, music, speaker, upper_only, interj| {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            let opts = subcore::tools::RemoveHiOptions {
                remove_square_brackets: brackets,
                remove_parentheses: parens,
                remove_music_lines: music,
                remove_speaker_before_colon: speaker,
                only_uppercase_speakers: upper_only,
                remove_interjections: interj,
                remove_empty_cues: true,
            };
            let n = apply_remove_hi(&mut s.ctrl, &opts);
            if n > 0 {
                s.mark_dirty();
            }
            let msg = if is_fa {
                format!("پاک‌سازی SDH/HI روی {n} خط انجام شد")
            } else {
                format!("Cleaned HI / SDH annotations across {n} cue(s)")
            };
            if let Some(u) = uw.upgrade() {
                u.set_se_tools_ok(n > 0);
                u.set_se_tools_status(SharedString::from(msg.as_str()));
                sync_se_tools_stats_ui(&u, &s);
                sync_to_window(&u, &s);
                if n > 0 {
                    show_toast(&u, msg, TOAST_OK);
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_se_tools_merge_short(move |gap_s, cpl_s, cont| {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            if s.lock_timing {
                if let Some(u) = uw.upgrade() {
                    show_locked_toast(&u, is_fa);
                }
                return;
            }
            let n = apply_merge_short_lines(
                &mut s.ctrl,
                parse_i64_or(gap_s.as_str(), 400),
                parse_i64_or(cpl_s.as_str(), 42).max(15) as usize,
                cont,
            );
            if n > 0 {
                s.mark_dirty();
            }
            let msg = if is_fa {
                format!("{n} خط کوتاه ادغام شد")
            } else {
                format!("Merged {n} short line(s)")
            };
            if let Some(u) = uw.upgrade() {
                u.set_se_tools_ok(n > 0);
                u.set_se_tools_status(SharedString::from(msg.as_str()));
                sync_se_tools_stats_ui(&u, &s);
                sync_to_window(&u, &s);
                if n > 0 {
                    show_toast(&u, msg, TOAST_OK);
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_se_tools_merge_rollup(move || {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            if s.lock_timing {
                if let Some(u) = uw.upgrade() {
                    show_locked_toast(&u, is_fa);
                }
                return;
            }
            let n = apply_merge_rollup(&mut s.ctrl, 300);
            if n > 0 {
                s.mark_dirty();
            }
            let msg = if is_fa {
                format!("{n} خط Roll-Up / تکراری ادغام شد")
            } else {
                format!("Merged {n} roll-up / duplicate cue(s)")
            };
            if let Some(u) = uw.upgrade() {
                u.set_se_tools_ok(n > 0);
                u.set_se_tools_status(SharedString::from(msg.as_str()));
                sync_se_tools_stats_ui(&u, &s);
                sync_to_window(&u, &s);
                if n > 0 {
                    show_toast(&u, msg, TOAST_OK);
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_se_tools_split_long(move |cpl_s| {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            if s.lock_timing {
                if let Some(u) = uw.upgrade() {
                    show_locked_toast(&u, is_fa);
                }
                return;
            }
            let cpl = parse_i64_or(cpl_s.as_str(), 42).max(15) as usize;
            let min_gap = s.ctrl.qc_profile.min_gap_ms;
            let n = apply_split_long_lines(&mut s.ctrl, cpl, 2, min_gap);
            if n > 0 {
                s.mark_dirty();
            }
            let msg = if is_fa {
                format!("{n} خط جدید از تقسیم خطوط طولانی ایجاد شد")
            } else {
                format!("Split long cues (+{n} cue(s) created)")
            };
            if let Some(u) = uw.upgrade() {
                u.set_se_tools_ok(n > 0);
                u.set_se_tools_status(SharedString::from(msg.as_str()));
                sync_se_tools_stats_ui(&u, &s);
                sync_to_window(&u, &s);
                if n > 0 {
                    show_toast(&u, msg, TOAST_OK);
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_se_tools_unbreak(move |len_s| {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            let max_len = parse_i64_or(len_s.as_str(), 42).max(15) as usize;
            let n = apply_unbreak_lines(&mut s.ctrl, max_len);
            if n > 0 {
                s.mark_dirty();
            }
            let msg = if is_fa {
                format!("{n} خط کوتاه یک‌خطی شد")
            } else {
                format!("Unbroke {n} short multi-line cue(s)")
            };
            if let Some(u) = uw.upgrade() {
                u.set_se_tools_ok(n > 0);
                u.set_se_tools_status(SharedString::from(msg.as_str()));
                sync_se_tools_stats_ui(&u, &s);
                sync_to_window(&u, &s);
                if n > 0 {
                    show_toast(&u, msg, TOAST_OK);
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_se_tools_remove_interjections(move || {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            let n = apply_remove_interjections(&mut s.ctrl);
            if n > 0 {
                s.mark_dirty();
            }
            let msg = if is_fa {
                format!("آواهای اضافه از {n} خط حذف شد")
            } else {
                format!("Removed interjections from {n} cue(s)")
            };
            if let Some(u) = uw.upgrade() {
                u.set_se_tools_ok(n > 0);
                u.set_se_tools_status(SharedString::from(msg.as_str()));
                sync_se_tools_stats_ui(&u, &s);
                sync_to_window(&u, &s);
                if n > 0 {
                    show_toast(&u, msg, TOAST_OK);
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_se_tools_change_casing(move |mode| {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            let n = apply_change_casing(&mut s.ctrl, mode);
            if n > 0 {
                s.mark_dirty();
            }
            let msg = if is_fa {
                format!("حروف {n} خط تغییر کرد")
            } else {
                format!("Updated casing on {n} cue(s)")
            };
            if let Some(u) = uw.upgrade() {
                u.set_se_tools_ok(n > 0);
                u.set_se_tools_status(SharedString::from(msg.as_str()));
                sync_to_window(&u, &s);
                if n > 0 {
                    show_toast(&u, msg, TOAST_OK);
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_se_tools_remove_formatting(move |mode| {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            let n = apply_remove_formatting(&mut s.ctrl, mode);
            if n > 0 {
                s.mark_dirty();
            }
            let msg = if is_fa {
                format!("تگ‌های فرمت‌بندی از {n} خط حذف شد")
            } else {
                format!("Stripped formatting from {n} cue(s)")
            };
            if let Some(u) = uw.upgrade() {
                u.set_se_tools_ok(n > 0);
                u.set_se_tools_status(SharedString::from(msg.as_str()));
                sync_to_window(&u, &s);
                if n > 0 {
                    show_toast(&u, msg, TOAST_OK);
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_se_tools_sort_cues(move |key, desc| {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            let n = apply_sort_cues(&mut s.ctrl, key, desc);
            if n > 0 {
                s.mark_dirty();
            }
            let msg = if n > 0 {
                if is_fa {
                    format!("{n} خط مرتب‌سازی شد")
                } else {
                    format!("Sorted {n} cue(s)")
                }
            } else if is_fa {
                "خطوط از قبل مرتب هستند".to_string()
            } else {
                "Cues are already in order".to_string()
            };
            if let Some(u) = uw.upgrade() {
                u.set_se_tools_ok(n > 0);
                u.set_se_tools_status(SharedString::from(msg.as_str()));
                sync_to_window(&u, &s);
                if n > 0 {
                    show_toast(&u, msg, TOAST_OK);
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_se_tools_resample_ass(move |w_s, h_s| {
            let mut s = st.borrow_mut();
            let is_fa = s.settings.ui_persian;
            let tw = parse_i64_or(w_s.as_str(), 1920).max(1) as u32;
            let th = parse_i64_or(h_s.as_str(), 1080).max(1) as u32;
            match apply_resample_ass(&mut s.ctrl, tw, th) {
                Ok(n) => {
                    s.mark_dirty();
                    let msg = if is_fa {
                        format!("رزولوشن ASS به {tw}×{th} مقیاس‌بندی شد ({n} خط به‌روزرسانی شد)")
                    } else {
                        format!("Resampled ASS PlayRes to {tw}×{th} ({n} cue(s) scaled)")
                    };
                    if let Some(u) = uw.upgrade() {
                        u.set_se_tools_ok(true);
                        u.set_se_tools_status(SharedString::from(msg.as_str()));
                        sync_se_tools_stats_ui(&u, &s);
                        sync_to_window(&u, &s);
                        show_toast(&u, msg, TOAST_OK);
                    }
                }
                Err(e) => {
                    if let Some(u) = uw.upgrade() {
                        u.set_se_tools_ok(false);
                        u.set_se_tools_status(SharedString::from(e.as_str()));
                        show_toast(&u, e, TOAST_ERR);
                    }
                }
            }
        });
    }

    // ── Multi-File Batch Convert Callbacks ───────────────────────────────────
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_open_batch_convert(move || {
            let s = st.borrow();
            if let Some(u) = uw.upgrade() {
                sync_batch_inputs_ui(&u, &s);
                u.set_batch_convert_open(true);
            }
        });
    }
    {
        let uw = ui_weak.clone();
        ui.on_close_batch_convert(move || {
            if let Some(u) = uw.upgrade() {
                u.set_batch_convert_open(false);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        let bsg = Arc::clone(&browser_search_gen);
        ui.on_batch_add_files(move || {
            let _ = ensure_android_storage_access();
            bsg.fetch_add(1, Ordering::SeqCst);
            let (title, start_dir) = {
                let s = st.borrow();
                (
                    browse_purpose_title(BrowsePurpose::BatchInputSub, s.settings.ui_persian),
                    s.browser_dir.clone(),
                )
            };
            if let Some(picked) = pick_native_subtitle_files(title, &start_dir) {
                if let Some(files) = picked {
                    let mut s = st.borrow_mut();
                    for f in files {
                        if let Some(parent) = f.parent() {
                            s.browser_dir = parent.to_path_buf();
                        }
                        if !s.batch_inputs.contains(&f) {
                            s.batch_inputs.push(f);
                        }
                    }
                    if let Some(u) = uw.upgrade() {
                        sync_batch_inputs_ui(&u, &s);
                    }
                }
                return;
            }
            let mut s = st.borrow_mut();
            s.browse_purpose = BrowsePurpose::BatchInputSub;
            s.browser_search_query.clear();
            if let Some(u) = uw.upgrade() {
                u.set_browser_search_busy(false);
                u.set_browser_search_status(SharedString::from(""));
                refresh_browser_ui(&u, &s);
                u.set_browser_open(true);
            }
        });
    }
    open_browser_for!(on_batch_add_folder, BrowsePurpose::BatchInputFolder);
    open_browser_for!(on_batch_pick_output_dir, BrowsePurpose::BatchOutputFolder);
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_batch_clear_inputs(move || {
            let mut s = st.borrow_mut();
            s.batch_inputs.clear();
            if let Some(u) = uw.upgrade() {
                sync_batch_inputs_ui(&u, &s);
                u.set_batch_summary_text(SharedString::from(""));
                u.set_batch_results(ModelRc::new(VecModel::from(Vec::<BatchFileItemData>::new())));
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_batch_clear_output_dir(move || {
            let mut s = st.borrow_mut();
            s.batch_output_dir = None;
            if let Some(u) = uw.upgrade() {
                sync_batch_inputs_ui(&u, &s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_batch_run(move |dry_run| {
            let Some(u) = uw.upgrade() else {
                return;
            };
            let s = st.borrow();
            let is_fa = s.settings.ui_persian;
            let target_format = match u.get_batch_target_format_idx() {
                1 => "ass",
                2 => "vtt",
                3 => "ttml",
                4 => "ebu-stl",
                5 => "sbv",
                6 => "json",
                7 => "txt",
                _ => "srt",
            }
            .to_string();
            let req = BatchConvertRequest {
                inputs: s.batch_inputs.clone(),
                output_dir: s.batch_output_dir.clone(),
                target_format,
                encoding_idx: u.get_batch_encoding_idx(),
                suffix: u.get_batch_suffix().to_string(),
                recursive: u.get_batch_recursive(),
                overwrite: u.get_batch_overwrite(),
                dry_run,
                run_fix_common: u.get_batch_pipe_fix_common(),
                run_persian: u.get_batch_pipe_persian(),
                run_remove_hi: u.get_batch_pipe_remove_hi(),
                run_remove_formatting: u.get_batch_pipe_remove_fmt(),
                run_merge_rollup: u.get_batch_pipe_merge_rollup(),
                run_fix_durations: u.get_batch_pipe_fix_durations(),
                shift_ms: parse_i64_or(u.get_batch_shift_ms().as_str(), 0),
            };
            drop(s);

            u.set_batch_is_running(true);
            u.set_batch_summary_text(SharedString::from(if is_fa {
                "در حال پردازش فایل‌ها..."
            } else {
                "Processing batch..."
            }));
            u.set_batch_summary_ok(true);

            let uw_bg = uw.clone();
            std::thread::spawn(move || {
                let res = run_batch_convert(&req);
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(u) = uw_bg.upgrade() else {
                        return;
                    };
                    u.set_batch_is_running(false);
                    match res {
                        Ok(report) => {
                            let ok = report.failed == 0 && report.total > 0;
                            let summary = if is_fa {
                                format!(
                                    "{} · کل: {} · موفق: {} · ردشده: {} · خطا: {}",
                                    if report.dry_run { "آزمایشی (Dry-Run)" } else { "انجام شد" },
                                    report.total,
                                    report.succeeded,
                                    report.skipped,
                                    report.failed
                                )
                            } else {
                                format!(
                                    "{} · Total: {} · OK: {} · Skipped: {} · Failed: {}",
                                    if report.dry_run { "Dry-Run" } else { "Done" },
                                    report.total,
                                    report.succeeded,
                                    report.skipped,
                                    report.failed
                                )
                            };
                            let rows: Vec<BatchFileItemData> = report
                                .files
                                .into_iter()
                                .take(250)
                                .map(|f| {
                                    let fname = f
                                        .input_path
                                        .file_name()
                                        .and_then(|n| n.to_str())
                                        .unwrap_or("subtitle")
                                        .to_string();
                                    let (status, status_label, detail) = match f.status {
                                        subcore::batch::BatchFileStatus::Succeeded => (
                                            0,
                                            if report.dry_run { "DRY OK".to_string() } else { "OK".to_string() },
                                            format!(
                                                "{} → {} ({} → {} cues)",
                                                f.source_format.as_deref().unwrap_or("?").to_ascii_uppercase(),
                                                f.output_path
                                                    .file_name()
                                                    .and_then(|n| n.to_str())
                                                    .unwrap_or("out"),
                                                f.cue_count_before,
                                                f.cue_count_after
                                            ),
                                        ),
                                        subcore::batch::BatchFileStatus::Skipped(reason) => {
                                            (1, "SKIP".to_string(), reason)
                                        }
                                        subcore::batch::BatchFileStatus::Failed(err) => {
                                            (2, "ERR".to_string(), err)
                                        }
                                    };
                                    BatchFileItemData {
                                        file_name: SharedString::from(fname),
                                        detail: SharedString::from(detail),
                                        status,
                                        status_label: SharedString::from(status_label),
                                    }
                                })
                                .collect();
                            u.set_batch_summary_ok(ok);
                            u.set_batch_summary_text(SharedString::from(summary.as_str()));
                            u.set_batch_results(ModelRc::new(VecModel::from(rows)));
                            show_toast(&u, summary, if ok { TOAST_OK } else { TOAST_WARN });
                        }
                        Err(e) => {
                            u.set_batch_summary_ok(false);
                            u.set_batch_summary_text(SharedString::from(e.as_str()));
                            show_toast(&u, e, TOAST_ERR);
                        }
                    }
                });
            });
        });
    }

    ui.run()
}

/// Monotonic counters signaled from Android lifecycle events (screen lock/sleep & wake/surface recreate).
static ANDROID_PAUSE_SEQ: AtomicU64 = AtomicU64::new(0);
static ANDROID_RESUME_SEQ: AtomicU64 = AtomicU64::new(0);

#[cfg(target_os = "android")]
static SLINT_UI_ACTIVE: AtomicBool = AtomicBool::new(false);
#[cfg(target_os = "android")]
static MAIN_ACTIVITY_TASK_ID: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);
#[cfg(target_os = "android")]
static MAIN_SESSION_GEN: AtomicU64 = AtomicU64::new(0);

/// Pure Rust Android entry point (`cdylib` via `backend-android-activity-06` + `cargo-apk2`).
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: slint::android::AndroidApp) {
    use slint::android::android_activity::{MainEvent, PollEvent};

    if updater_client::handle_install_callback_intent(&app) {
        return;
    }

    // Immediately extract any incoming "Open With" / "Share" subtitle while this Activity's
    // temporary ContentResolver read permission is active.
    if let Some(incoming) = android_intent::extract_incoming_subtitle_intent(&app) {
        android_intent::enqueue_external_subtitle(incoming);
    }

    // Warm-start handoff & single-instance protection: if the live Slint UI is already active in
    // this process, focus the existing task and cleanly finish this transient NativeActivity.
    if SLINT_UI_ACTIVE
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        let main_tid = MAIN_ACTIVITY_TASK_ID.load(Ordering::SeqCst);
        android_intent::focus_main_activity_and_finish(&app, main_tid);
        return;
    }

    struct ActiveUiGuard;
    impl Drop for ActiveUiGuard {
        fn drop(&mut self) {
            SLINT_UI_ACTIVE.store(false, Ordering::SeqCst);
            MAIN_ACTIVITY_TASK_ID.store(-1, Ordering::SeqCst);
        }
    }
    let session_gen = MAIN_SESSION_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let _active_guard = ActiveUiGuard;

    MAIN_ACTIVITY_TASK_ID.store(android_intent::get_activity_task_id(&app), Ordering::SeqCst);
    updater_client::register_android_app(&app);

    let _ = slint::android::init_with_event_listener(app, |event| {
        if let PollEvent::Main(main_ev) = event {
            match main_ev {
                MainEvent::Pause { .. }
                | MainEvent::Stop { .. }
                | MainEvent::TerminateWindow { .. } => {
                    ANDROID_PAUSE_SEQ.fetch_add(1, Ordering::SeqCst);
                }
                MainEvent::InitWindow { .. }
                | MainEvent::Resume { .. }
                | MainEvent::GainedFocus { .. }
                | MainEvent::WindowResized { .. }
                | MainEvent::ConfigChanged { .. }
                | MainEvent::ContentRectChanged { .. } => {
                    ANDROID_RESUME_SEQ.fetch_add(1, Ordering::SeqCst);
                }
                _ => {}
            }
        }
    });
    android_fonts::register_android_world_script_fallbacks();
    let _ = run_app();
    drop(_active_guard);

    // Let `android-activity` finish `ANativeActivity_onDestroy` cleanly, then exit the idle
    // process if no new Activity started so the next cold launch gets a fresh Slint init.
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(180));
        if !SLINT_UI_ACTIVE.load(Ordering::SeqCst)
            && MAIN_SESSION_GEN.load(Ordering::SeqCst) == session_gen
        {
            std::process::exit(0);
        }
    });
}
