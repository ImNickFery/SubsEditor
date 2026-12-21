//! Pure Rust cross-platform UI host powered by **Slint 1.19.1** + `sub_app_core` + `sub_media`.
//!
//! Runs identically on **Android** (`android_main` via `backend-android-activity-06`),
//! **Windows**, **macOS**, and **Linux** — zero Kotlin, zero Java, zero Gradle.

mod file_io;
mod media_engine;
mod updater_client;

use file_io::{
    BrowsePurpose, align_reference_texts, default_start_dir, export_subtitle_file,
    import_subtitle_bytes, import_subtitle_file, list_directory, quick_folders,
};
use media_engine::{
    extract_audio_waveform, extract_embedded_subtitle, extract_frame_rgba_raw, ffmpeg_status_label,
    probe_video, raw_frame_to_image,
};
use slint::{Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, VecModel, Weak};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use sub_app_core::{
    AppController, AppSettings, LATIN_FONTS, PERSIAN_FONTS, ReleaseInfo, TextDirection,
    compute_asymmetric_lanes, compute_cue_telemetry,
};
use sub_media::{VadSegment, WaveformMipmap};
use subcore::model::Subtitle;
use subcore::qc::{QcProfile, QcSeverity};
use subcore::time::Timestamp;
use updater_client::{
    UpdateCheckOutcome, check_for_update_blocking, current_version, download_asset_blocking,
    ensure_android_storage_access, install_downloaded_package, load_settings, save_settings,
};

mod ui_generated {
    #![allow(missing_docs, clippy::all, warnings)]
    slint::include_modules!();
}
pub use ui_generated::*;

struct UiState {
    ctrl: AppController,
    settings: AppSettings,
    active_cue_id: u64,
    playhead_ms: i64,
    center_ms: i64,
    zoom: f32,
    snap_cut: bool,
    snap_vad: bool,
    spotting_start_ms: Option<i64>,
    lock_timing: bool,
    inspector_open: bool,
    mobile_tab: i32,
    studio_preset: i32,
    shot_changes_ms: Vec<i64>,
    file_name: String,
    file_meta: String,
    // Media & Import/Export state
    video_path: Option<PathBuf>,
    video_w: u32,
    video_h: u32,
    real_waveform: Option<WaveformMipmap>,
    real_vad: Vec<VadSegment>,
    ref_sub: Option<Subtitle>,
    ref_sub_path: String,
    trans_sub_path: String,
    browse_purpose: BrowsePurpose,
    browser_dir: PathBuf,
    export_folder: PathBuf,
    export_format_idx: i32,
    export_encoding_idx: i32,
    export_rtl_mode_idx: i32,
}

impl UiState {
    fn sample() -> Self {
        let settings = load_settings();
        let mut ctrl = AppController::new();
        ctrl.qc_profile = if settings.ui_persian {
            QcProfile::NETFLIX_FA
        } else {
            QcProfile::NETFLIX_EN
        };
        let samples = [
            (718_000, 720_900, "در تاریکی شب‌های صحرا،"),
            (721_000, 723_800, "تنها نور ستاره‌ها باقی می‌ماند."),
            (
                723_824,
                726_724,
                "مستند حیاط وحش در غالب یک فیلم خیلی طولانی که از سقف نتفلیکس عبور می‌کند",
            ),
            (
                726_584,
                729_300,
                "و اما هیچ‌كس متوجه آن نشد؛\nآیا شما صدای باد را شنیدید؟",
            ),
            (729_500, 732_600, "The desert wind carries every whisper."),
            (732_750, 735_200, "- کجا می‌روی؟\n- به سمت شمال."),
            (735_300, 738_600, ""),
        ];
        for (s, e, text) in samples {
            ctrl.subtitle
                .push_cue(Timestamp::from_millis(s), Timestamp::from_millis(e), text);
        }
        let active_cue_id = ctrl.subtitle.cues.get(2).map(|c| c.id).unwrap_or(1);
        let start_dir = default_start_dir();
        Self {
            ctrl,
            settings,
            active_cue_id,
            playhead_ms: 724_400,
            center_ms: 725_000,
            zoom: 1.0,
            snap_cut: true,
            snap_vad: true,
            spotting_start_ms: None,
            lock_timing: false,
            inspector_open: false,
            mobile_tab: 0,
            studio_preset: 0,
            shot_changes_ms: vec![720_950, 723_800, 729_400, 735_250],
            file_name: "PlanetEarth.S03E02.fa.srt".to_string(),
            file_meta: "SRT · UTF-8 · Sample".to_string(),
            video_path: None,
            video_w: 1280,
            video_h: 720,
            real_waveform: None,
            real_vad: Vec::new(),
            ref_sub: None,
            ref_sub_path: String::new(),
            trans_sub_path: String::new(),
            browse_purpose: BrowsePurpose::Video,
            browser_dir: start_dir.clone(),
            export_folder: start_dir,
            export_format_idx: 0,
            export_encoding_idx: 0,
            export_rtl_mode_idx: 0,
        }
    }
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
    let m = (abs % 3_600_000) / 60_000;
    let s = (abs % 60_000) / 1000;
    let t = (abs % 1000) / 100;
    format!("{m:02}:{s:02}.{t}")
}

/// Pure Rust dual-envelope Peak + RMS waveform + VAD + shot-change + asymmetric 48/20dp cue blocks.
/// Renders real FFmpeg-extracted PCM mipmap when a video is loaded, or a crisp preview otherwise.
fn render_waveform_image(state: &UiState, width: u32, height: u32) -> Image {
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(width, height);
    let pixels = buf.make_mut_slice();
    let set_px = |px: &mut [Rgba8Pixel], x: i32, y: i32, r: u8, g: u8, b: u8| {
        if x >= 0 && y >= 0 && (x as u32) < width && (y as u32) < height {
            px[(y as u32 * width + x as u32) as usize] = Rgba8Pixel { r, g, b, a: 255 };
        }
    };

    for p in pixels.iter_mut() {
        *p = Rgba8Pixel { r: 15, g: 15, b: 16, a: 255 };
    }

    let span_ms = (14_000.0 / state.zoom.clamp(0.5, 8.0)) as i64;
    let start_ms = state.center_ms - (span_ms as f64 * 0.45) as i64;
    let end_ms = start_ms + span_ms;
    let ms_to_x =
        |ms: i64| -> i32 { (((ms - start_ms) as f64 / span_ms as f64) * width as f64) as i32 };

    // 1. Time Ruler (top 20px)
    let ruler_h = 20i32;
    for y in 0..ruler_h {
        for x in 0..width as i32 {
            set_px(pixels, x, y, 20, 20, 21);
        }
    }
    for x in 0..width as i32 {
        set_px(pixels, x, ruler_h, 42, 42, 44);
    }

    let major = if span_ms > 18_000 {
        5_000
    } else if span_ms > 7_000 {
        2_000
    } else {
        1_000
    };
    let minor = major / 4;
    let mut tick = (start_ms / minor) * minor;
    while tick <= end_ms {
        let tx = ms_to_x(tick);
        let is_major = tick % major == 0;
        let top = if is_major { 8 } else { 14 };
        let c = if is_major { 86 } else { 44 };
        for y in top..ruler_h {
            set_px(pixels, tx, y, c, c, c + 2);
        }
        tick += minor;
    }

    // 2. Dual-envelope Peak + RMS waveform (real FFmpeg PCM mipmap if loaded)
    let wave_top = ruler_h + 2;
    let wave_h = ((height as i32) * 42 / 100).max(36);
    let mid_y = wave_top + wave_h / 2;

    if let Some(ref wf) = state.real_waveform {
        let s_us = start_ms.max(0) as u64 * 1000;
        let e_us = end_ms.max(1) as u64 * 1000;
        let (bin_us, bins) = wf.slice_for_viewport(s_us, e_us, width as usize);
        if bin_us > 0 && !bins.is_empty() {
            let base_idx = s_us / bin_us;
            for x in (0..width as i32).step_by(2) {
                let ms = start_ms + ((x as f64 / width as f64) * span_ms as f64) as i64;
                if ms < 0 {
                    continue;
                }
                let abs_idx = (ms as u64 * 1000) / bin_us;
                let Some(rel_idx) = abs_idx.checked_sub(base_idx) else {
                    continue;
                };
                let Some(b) = bins.get(rel_idx as usize) else {
                    continue;
                };
                let ph = ((b.peak as f64 / 255.0) * (wave_h as f64 * 0.48)) as i32;
                let rh = ((b.rms as f64 / 255.0) * (wave_h as f64 * 0.48)) as i32;
                for y in (mid_y - ph)..=(mid_y + ph) {
                    set_px(pixels, x, y, 52, 52, 56);
                }
                for y in (mid_y - rh)..=(mid_y + rh) {
                    set_px(pixels, x, y, 110, 110, 116);
                }
            }
        }
    } else {
        for x in (0..width as i32).step_by(2) {
            let ms = start_ms + ((x as f64 / width as f64) * span_ms as f64) as i64;
            let in_speech = state.ctrl.subtitle.cues.iter().any(|c| {
                ms >= c.start.as_millis_rounded() + 50 && ms <= c.end.as_millis_rounded() - 60
            });
            let osc = ((ms as f64 * 0.013).sin() * (ms as f64 * 0.0041).cos()).abs();
            let peak = if in_speech { 0.25 + osc * 0.68 } else { 0.04 + osc * 0.07 };
            let rms = peak * if in_speech { 0.56 } else { 0.42 };
            let ph = (peak * (wave_h as f64 * 0.46)) as i32;
            let rh = (rms * (wave_h as f64 * 0.46)) as i32;
            for y in (mid_y - ph)..=(mid_y + ph) {
                set_px(pixels, x, y, 48, 48, 50);
            }
            for y in (mid_y - rh)..=(mid_y + rh) {
                set_px(pixels, x, y, 96, 96, 100);
            }
        }
    }

    // 3. Shot-change vertical dashed lines
    for &sc in &state.shot_changes_ms {
        if sc >= start_ms && sc <= end_ms {
            let sx = ms_to_x(sc);
            for y in ruler_h..height as i32 {
                if (y / 4) % 2 == 0 {
                    set_px(pixels, sx, y, 128, 128, 134);
                }
            }
        }
    }

    // 4. VAD speech bar (real FFmpeg VAD when available)
    let vad_top = wave_top + wave_h + 2;
    if !state.real_vad.is_empty() {
        for seg in &state.real_vad {
            let x1 = ms_to_x(seg.start.as_millis_rounded()).max(0);
            let x2 = ms_to_x(seg.end.as_millis_rounded()).min(width as i32 - 1);
            if x2 > x1 {
                for x in x1..=x2 {
                    for y in (vad_top + 1)..(vad_top + 7) {
                        set_px(pixels, x, y, 52, 128, 92);
                    }
                }
            }
        }
    } else {
        for c in &state.ctrl.subtitle.cues {
            let x1 = ms_to_x(c.start.as_millis_rounded() + 80).max(0);
            let x2 = ms_to_x(c.end.as_millis_rounded() - 100).min(width as i32 - 1);
            for x in x1..=x2 {
                for y in (vad_top + 1)..(vad_top + 7) {
                    set_px(pixels, x, y, 52, 128, 92);
                }
            }
        }
    }

    // 5. Dynamic asymmetric 48/20dp overlapping cue blocks (draw inactive first, active on top)
    let qc = state.ctrl.run_qc();
    let mut lanes = compute_asymmetric_lanes(&state.ctrl.subtitle, state.active_cue_id, &qc);
    lanes.sort_by_key(|b| b.cue_id == state.active_cue_id);
    let lane_top = vad_top + 12;
    let lane_avail = (height as i32 - lane_top - 4).max(20);
    for blk in lanes {
        let x1 = ms_to_x(blk.start_us / 1000).max(0);
        let x2 = ms_to_x(blk.end_us / 1000).min(width as i32 - 1);
        if x2 <= x1 {
            continue;
        }
        let is_sel = blk.cue_id == state.active_cue_id;
        let bh = if is_sel {
            (blk.height_dp as i32).min(lane_avail)
        } else {
            (blk.height_dp as i32).min((lane_avail / 2 - 2).max(16))
        };
        let y1 = if is_sel {
            lane_top + (blk.lane as i32 * 4).min((lane_avail - bh).max(0))
        } else if blk.lane == 0 {
            lane_top
        } else {
            (lane_top + (blk.lane as i32 * (bh + 3)))
                .min(height as i32 - bh - 2)
                .max(lane_top)
        };
        let y2 = (y1 + bh).min(height as i32 - 1);
        let (br, bg, bb) = if is_sel {
            (237, 237, 237)
        } else if blk.severity == QcSeverity::Error {
            (229, 72, 77)
        } else if blk.severity == QcSeverity::Warning {
            (217, 164, 65)
        } else {
            (80, 80, 86)
        };
        let (fr, fg, fb) = if is_sel { (44, 44, 47) } else { (25, 25, 27) };
        for y in y1..=y2 {
            for x in x1..=x2 {
                if x == x1 || x == x2 || y == y1 || y == y2 {
                    set_px(pixels, x, y, br, bg, bb);
                } else if is_sel && (x < x1 + 4 || x > x2 - 4) {
                    set_px(pixels, x, y, 237, 237, 237);
                } else {
                    set_px(pixels, x, y, fr, fg, fb);
                }
            }
        }
    }

    Image::from_rgba8(buf)
}

fn spawn_video_frame_fetch(weak: Weak<AppWindow>, path: PathBuf, ts_ms: i64, w: u32, h: u32) {
    std::thread::spawn(move || {
        if let Ok(raw) = extract_frame_rgba_raw(&path, ts_ms, 640, w, h) {
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(u) = weak.upgrade() {
                    u.set_video_frame_image(raw_frame_to_image(&raw));
                    u.set_has_video_frame(true);
                }
            });
        }
    });
}

fn refresh_browser_ui(ui: &AppWindow, state: &UiState) {
    let title = match state.browse_purpose {
        BrowsePurpose::Video => {
            if state.settings.ui_persian { "انتخاب فایل فیلم" } else { "Select video file" }
        }
        BrowsePurpose::ReferenceSub => {
            if state.settings.ui_persian { "انتخاب زیرنویس اصلی / مرجع" } else { "Select original / reference subtitle" }
        }
        BrowsePurpose::TranslatedSub => {
            if state.settings.ui_persian { "انتخاب زیرنویس ترجمه‌شده" } else { "Select translated subtitle" }
        }
        BrowsePurpose::ExportFolder => {
            if state.settings.ui_persian { "انتخاب پوشه خروجی" } else { "Select destination folder" }
        }
    };
    ui.set_browser_title(SharedString::from(title));
    ui.set_browser_folder_mode(state.browse_purpose == BrowsePurpose::ExportFolder);
    ui.set_browser_dir(SharedString::from(state.browser_dir.to_string_lossy().as_ref()));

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
            let rows: Vec<DirEntryData> = items
                .into_iter()
                .map(|e| DirEntryData {
                    name: e.name.into(),
                    full_path: e.full_path.into(),
                    is_dir: e.is_dir,
                    size_label: e.size_label.into(),
                })
                .collect();
            ui.set_browser_entries(ModelRc::new(VecModel::from(rows)));
            ui.set_browser_error(SharedString::from(""));
        }
        Err(err) => {
            ui.set_browser_entries(ModelRc::new(VecModel::from(Vec::<DirEntryData>::new())));
            ui.set_browser_error(SharedString::from(err));
        }
    }
}

fn sync_to_window(ui: &AppWindow, state: &UiState) {
    let qc = state.ctrl.run_qc();
    let mut sev_map: BTreeMap<usize, QcSeverity> = BTreeMap::new();
    for iss in &qc.issues {
        sev_map
            .entry(iss.cue_number)
            .and_modify(|s| {
                if iss.severity > *s {
                    *s = iss.severity;
                }
            })
            .or_insert(iss.severity);
    }

    let aligned_refs = state
        .ref_sub
        .as_ref()
        .map(|r| align_reference_texts(&state.ctrl.subtitle, r))
        .unwrap_or_default();

    let rows: Vec<CueRowData> = state
        .ctrl
        .subtitle
        .cues
        .iter()
        .enumerate()
        .map(|(idx, cue)| {
            let num = idx + 1;
            let prev = if idx > 0 { state.ctrl.subtitle.cues.get(idx - 1) } else { None };
            let tel = compute_cue_telemetry(cue, prev, &state.ctrl.qc_profile);
            let sev = sev_map.get(&num).map(|&s| severity_to_int(s)).unwrap_or(0);
            let font_family = state.settings.resolve_cue_font(&cue.text);
            let is_rtl = state.settings.resolve_cue_rtl(&cue.text);
            let ref_txt = aligned_refs.get(idx).map(|s| s.as_str()).unwrap_or("");
            CueRowData {
                id: cue.id as i32,
                number: num as i32,
                start_tc: SharedString::from(fmt_tc(cue.start.as_millis_rounded())),
                end_tc: SharedString::from(fmt_tc(cue.end.as_millis_rounded())),
                cps_text: SharedString::from(format!("{:.1}", tel.cps)),
                text: SharedString::from(cue.text.replace('\n', " / ")),
                ref_text: SharedString::from(ref_txt),
                font_family: SharedString::from(font_family),
                is_rtl,
                severity: sev,
                selected: cue.id == state.active_cue_id,
                align: 2,
            }
        })
        .collect();

    ui.set_file_name(SharedString::from(state.file_name.as_str()));
    ui.set_file_meta(SharedString::from(state.file_meta.as_str()));
    ui.set_cues(ModelRc::new(VecModel::from(rows)));
    let qc_items: Vec<QcIssueItemData> = qc
        .issues
        .iter()
        .filter_map(|iss| {
            let cue = state.ctrl.subtitle.cues.get(iss.cue_number.saturating_sub(1))?;
            Some(QcIssueItemData {
                cue_id: cue.id as i32,
                cue_number: iss.cue_number as i32,
                severity: severity_to_int(iss.severity),
                message: SharedString::from(iss.message.as_str()),
            })
        })
        .collect();
    ui.set_qc_issues(ModelRc::new(VecModel::from(qc_items)));
    ui.set_issue_count((qc.error_count + qc.warning_count) as i32);
    ui.set_can_undo(state.ctrl.history.can_undo());
    ui.set_can_redo(state.ctrl.history.can_redo());
    ui.set_lock_timing(state.lock_timing);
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
    ui.set_auto_check_updates(state.settings.auto_check_updates);
    ui.set_snap_cut(state.snap_cut);
    ui.set_snap_vad(state.snap_vad);
    ui.set_zoom_label(SharedString::from(format!("{:.1}x", state.zoom)));
    ui.set_export_format_idx(state.export_format_idx);
    ui.set_export_encoding_idx(state.export_encoding_idx);
    ui.set_export_rtl_mode_idx(state.export_rtl_mode_idx);
    ui.set_export_folder(SharedString::from(state.export_folder.to_string_lossy().as_ref()));
    ui.set_video_path(SharedString::from(
        state
            .video_path
            .as_ref()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default(),
    ));
    ui.set_ref_sub_path(SharedString::from(state.ref_sub_path.as_str()));
    ui.set_trans_sub_path(SharedString::from(state.trans_sub_path.as_str()));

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
        let ref_txt = aligned_refs.get(idx).map(|s| s.as_str()).unwrap_or("");
        ui.set_active_cue_id(cue.id as i32);
        ui.set_active_text(SharedString::from(cue.text.as_str()));
        ui.set_active_ref(SharedString::from(ref_txt));
        ui.set_active_font_family(SharedString::from(state.settings.resolve_cue_font(&cue.text)));
        ui.set_active_is_rtl(state.settings.resolve_cue_rtl(&cue.text));
        ui.set_active_tc_range(SharedString::from(format!(
            "{} → {}",
            fmt_tc(cue.start.as_millis_rounded()),
            fmt_tc(cue.end.as_millis_rounded())
        )));
        ui.set_active_cps_label(SharedString::from(format!(
            "CPS {:.1}/{:.0} · {}/{}",
            tel.cps, state.ctrl.qc_profile.max_cps, tel.max_cpl, state.ctrl.qc_profile.max_cpl
        )));
        ui.set_active_vu_percent(tel.vu_percent);
        ui.set_active_severity(sev);
    }

    let span_ms = (14_000.0 / state.zoom.clamp(0.5, 8.0)) as i64;
    let start_ms = state.center_ms - (span_ms as f64 * 0.45) as i64;
    let ratio = ((state.playhead_ms - start_ms) as f32 / span_ms as f32).clamp(0.0, 1.0);
    ui.set_playhead_ratio(ratio);
    ui.set_playhead_tc(SharedString::from(fmt_tc_short(state.playhead_ms)));
    ui.set_waveform_image(render_waveform_image(state, 960, 168));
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
                    u.set_update_available(false);
                    u.set_update_status(SharedString::from(format!(
                        "{} ({tag})",
                        if is_persian { "برنامه به‌روز است" } else { "Up to date" }
                    )));
                }
                UpdateCheckOutcome::Failed(msg) => {
                    u.set_update_available(false);
                    u.set_update_status(SharedString::from(msg));
                }
            }
        });
    });
}

type SharedWaveform = Arc<Mutex<Option<(WaveformMipmap, Vec<VadSegment>)>>>;

/// Starts the Slint event loop shared across Windows, macOS, Linux, and Android.
pub fn run_app() -> Result<(), slint::PlatformError> {
    let ui = AppWindow::new()?;
    let state = Rc::new(RefCell::new(UiState::sample()));
    let latest_release: Arc<Mutex<Option<ReleaseInfo>>> = Arc::new(Mutex::new(None));
    let shared_waveform: SharedWaveform = Arc::new(Mutex::new(None));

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
    ui.set_current_version(SharedString::from(current_version()));
    ui.set_ffmpeg_status(SharedString::from(ffmpeg_status_label()));
    ui.set_update_url(SharedString::from(state.borrow().settings.update_url.as_str()));
    ui.set_update_token(SharedString::from(state.borrow().settings.update_token.as_str()));

    let projects = vec![
        ProjectItemData {
            name: "PlanetEarth.S03E02.fa.srt".into(),
            video_name: "PlanetEarth.S03E02.1080p.mkv".into(),
            format: "SRT".into(),
            cue_count: 1428,
            progress: 64,
            dirty: true,
            updated: "5m ago".into(),
        },
        ProjectItemData {
            name: "TehranArchive.Ep04.ass".into(),
            video_name: "TehranArchive.Ep04.mp4".into(),
            format: "ASS".into(),
            cue_count: 892,
            progress: 92,
            dirty: false,
            updated: "2h ago".into(),
        },
    ];
    ui.set_projects(ModelRc::new(VecModel::from(projects)));
    sync_to_window(&ui, &state.borrow());

    // Pull completed real FFmpeg waveform back onto UI thread periodically when ready
    let wf_timer = slint::Timer::default();
    {
        let sw = Arc::clone(&shared_waveform);
        let st = Rc::clone(&state);
        let uw = ui.as_weak();
        wf_timer.start(
            slint::TimerMode::Repeated,
            std::time::Duration::from_millis(600),
            move || {
                let ready = sw.lock().ok().and_then(|mut g| g.take());
                if let Some((wf, vad)) = ready {
                    let mut s = st.borrow_mut();
                    s.real_waveform = Some(wf);
                    s.real_vad = vad;
                    if let Some(u) = uw.upgrade() {
                        u.set_import_status(SharedString::from("Audio waveform & VAD ready"));
                        sync_to_window(&u, &s);
                    }
                }
            },
        );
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
        ui.on_open_editor(move || {
            if let Some(u) = uw.upgrade() {
                u.set_in_editor(true);
            }
        });
    }
    {
        let uw = ui_weak.clone();
        ui.on_back_to_hub(move || {
            if let Some(u) = uw.upgrade() {
                u.set_in_editor(false);
            }
        });
    }
    {
        let uw = ui_weak.clone();
        ui.on_open_import(move || {
            if let Some(u) = uw.upgrade() {
                u.set_ffmpeg_status(SharedString::from(ffmpeg_status_label()));
                u.set_import_open(true);
            }
        });
    }
    {
        let uw = ui_weak.clone();
        ui.on_close_import(move || {
            if let Some(u) = uw.upgrade() {
                u.set_import_open(false);
            }
        });
    }
    {
        let uw = ui_weak.clone();
        ui.on_open_export(move || {
            if let Some(u) = uw.upgrade() {
                u.set_export_status(SharedString::from(""));
                u.set_export_open(true);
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
        ui.on_open_imported_project(move || {
            if let Some(u) = uw.upgrade() {
                u.set_import_open(false);
                u.set_in_editor(true);
            }
        });
    }
    {
        let uw = ui_weak.clone();
        ui.on_grant_storage(move || {
            let msg = match ensure_android_storage_access() {
                Ok(true) => "Storage access granted".to_string(),
                Ok(false) => "Enable All Files Access, then return here".to_string(),
                Err(e) => e,
            };
            if let Some(u) = uw.upgrade() {
                u.set_import_status(SharedString::from(msg));
            }
        });
    }

    // File Browser openers for Video / Reference Sub / Translated Sub / Export Folder
    macro_rules! open_browser_for {
        ($cb:ident, $purpose:expr) => {{
            let st = Rc::clone(&state);
            let uw = ui_weak.clone();
            ui.$cb(move || {
                let _ = ensure_android_storage_access();
                let mut s = st.borrow_mut();
                s.browse_purpose = $purpose;
                if let Some(u) = uw.upgrade() {
                    refresh_browser_ui(&u, &s);
                    u.set_browser_open(true);
                }
            });
        }};
    }
    open_browser_for!(on_pick_video, BrowsePurpose::Video);
    open_browser_for!(on_pick_ref_sub, BrowsePurpose::ReferenceSub);
    open_browser_for!(on_pick_trans_sub, BrowsePurpose::TranslatedSub);
    open_browser_for!(on_export_pick_folder, BrowsePurpose::ExportFolder);

    {
        let uw = ui_weak.clone();
        ui.on_close_browser(move || {
            if let Some(u) = uw.upgrade() {
                u.set_browser_open(false);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_browser_navigate(move |dir_str| {
            let mut s = st.borrow_mut();
            s.browser_dir = PathBuf::from(dir_str.as_str());
            if let Some(u) = uw.upgrade() {
                refresh_browser_ui(&u, &s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_browser_go_up(move || {
            let mut s = st.borrow_mut();
            if let Some(parent) = s.browser_dir.parent().map(PathBuf::from) {
                s.browser_dir = parent;
            }
            if let Some(u) = uw.upgrade() {
                refresh_browser_ui(&u, &s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_browser_confirm_folder(move |folder| {
            let mut s = st.borrow_mut();
            s.export_folder = PathBuf::from(folder.as_str());
            if let Some(u) = uw.upgrade() {
                u.set_browser_open(false);
                sync_to_window(&u, &s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        let sw = Arc::clone(&shared_waveform);
        ui.on_browser_select_entry(move |full_path, is_dir| {
            let path = PathBuf::from(full_path.as_str());
            if is_dir {
                let mut s = st.borrow_mut();
                s.browser_dir = path;
                if let Some(u) = uw.upgrade() {
                    refresh_browser_ui(&u, &s);
                }
                return;
            }
            let purpose = st.borrow().browse_purpose;
            match purpose {
                BrowsePurpose::Video => {
                    let mut s = st.borrow_mut();
                    s.video_path = Some(path.clone());
                    if let Some(u) = uw.upgrade() {
                        u.set_browser_open(false);
                        u.set_import_status(SharedString::from("Probing video & extracting audio waveform..."));
                        sync_to_window(&u, &s);
                    }
                    // Probe video metadata & embedded subtitle tracks
                    if let Ok(info) = probe_video(&path) {
                        s.video_w = info.width;
                        s.video_h = info.height;
                        let tracks: Vec<SubTrackData> = info
                            .sub_tracks
                            .into_iter()
                            .map(|t| SubTrackData {
                                sub_index: t.sub_index as i32,
                                label: format!("#{} · {} ({})", t.sub_index + 1, t.language, t.codec).into(),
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
                    // Background audio waveform + VAD extraction into `sub_media::WaveformMipmap`
                    let sw_bg = Arc::clone(&sw);
                    let path_bg = path;
                    std::thread::spawn(move || {
                        if let Ok(res) = extract_audio_waveform(&path_bg)
                            && let Ok(mut slot) = sw_bg.lock()
                        {
                            *slot = Some(res);
                        }
                    });
                }
                BrowsePurpose::ReferenceSub => {
                    let mut s = st.borrow_mut();
                    match import_subtitle_file(&path) {
                        Ok(report) => {
                            let n = report.subtitle.cues.len();
                            s.ref_sub = Some(report.subtitle);
                            s.ref_sub_path = path.to_string_lossy().to_string();
                            if let Some(u) = uw.upgrade() {
                                u.set_browser_open(false);
                                u.set_import_status(SharedString::from(format!(
                                    "Reference loaded: {n} cues ({} · {})",
                                    report.format_id,
                                    report.encoding.name()
                                )));
                                sync_to_window(&u, &s);
                            }
                        }
                        Err(e) => {
                            if let Some(u) = uw.upgrade() {
                                u.set_browser_open(false);
                                u.set_import_status(SharedString::from(e));
                            }
                        }
                    }
                }
                BrowsePurpose::TranslatedSub => {
                    let mut s = st.borrow_mut();
                    match import_subtitle_file(&path) {
                        Ok(report) => {
                            let n = report.subtitle.cues.len();
                            let name = path
                                .file_name()
                                .and_then(|f| f.to_str())
                                .unwrap_or("subtitle.srt")
                                .to_string();
                            s.ctrl.subtitle = report.subtitle;
                            s.active_cue_id = s.ctrl.subtitle.cues.first().map(|c| c.id).unwrap_or(1);
                            s.playhead_ms = s
                                .ctrl
                                .subtitle
                                .cues
                                .first()
                                .map(|c| c.start.as_millis_rounded())
                                .unwrap_or(0);
                            s.center_ms = s.playhead_ms;
                            s.file_name = name.clone();
                            s.file_meta = format!(
                                "{} · {} · {n} cues",
                                report.format_id.to_ascii_uppercase(),
                                report.encoding.name()
                            );
                            s.trans_sub_path = path.to_string_lossy().to_string();
                            if let Some(u) = uw.upgrade() {
                                u.set_browser_open(false);
                                u.set_export_file_name(SharedString::from(name));
                                u.set_import_status(SharedString::from(format!(
                                    "Loaded {n} cues ({} · {})",
                                    report.format_id,
                                    report.encoding.name()
                                )));
                                sync_to_window(&u, &s);
                            }
                        }
                        Err(e) => {
                            if let Some(u) = uw.upgrade() {
                                u.set_browser_open(false);
                                u.set_import_status(SharedString::from(e));
                            }
                        }
                    }
                }
                BrowsePurpose::ExportFolder => {}
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_use_embedded_track(move |sub_idx| {
            let mut s = st.borrow_mut();
            let Some(vpath) = s.video_path.clone() else {
                return;
            };
            match extract_embedded_subtitle(&vpath, sub_idx as usize)
                .and_then(|bytes| import_subtitle_bytes(&bytes))
            {
                Ok(report) => {
                    let n = report.subtitle.cues.len();
                    s.ref_sub = Some(report.subtitle);
                    s.ref_sub_path = format!("Embedded track #{}", sub_idx + 1);
                    if let Some(u) = uw.upgrade() {
                        u.set_import_status(SharedString::from(format!(
                            "Extracted embedded track #{}: {n} cues as reference",
                            sub_idx + 1
                        )));
                        sync_to_window(&u, &s);
                    }
                }
                Err(e) => {
                    if let Some(u) = uw.upgrade() {
                        u.set_import_status(SharedString::from(e));
                    }
                }
            }
        });
    }

    wire!(on_export_set_format, |s: &mut UiState, idx: i32| {
        s.export_format_idx = idx;
    });
    wire!(on_export_set_encoding, |s: &mut UiState, idx: i32| {
        s.export_encoding_idx = idx;
    });
    wire!(on_export_set_rtl_mode, |s: &mut UiState, idx: i32| {
        s.export_rtl_mode_idx = idx;
    });
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_perform_export(move |file_name| {
            let s = st.borrow();
            let res = export_subtitle_file(
                &s.ctrl.subtitle,
                &s.export_folder,
                file_name.as_str(),
                s.export_format_idx,
                s.export_encoding_idx,
                s.export_rtl_mode_idx,
            );
            if let Some(u) = uw.upgrade() {
                match res {
                    Ok((dest, bytes)) => {
                        u.set_export_ok(true);
                        u.set_export_status(SharedString::from(format!(
                            "Saved {} ({} bytes)",
                            dest.display(),
                            bytes
                        )));
                    }
                    Err(e) => {
                        u.set_export_ok(false);
                        u.set_export_status(SharedString::from(e));
                    }
                }
            }
        });
    }

    // Settings & Update handlers
    {
        let uw = ui_weak.clone();
        ui.on_open_settings(move || {
            if let Some(u) = uw.upgrade() {
                u.set_settings_open(true);
            }
        });
    }
    {
        let uw = ui_weak.clone();
        ui.on_close_settings(move || {
            if let Some(u) = uw.upgrade() {
                u.set_settings_open(false);
            }
        });
    }
    {
        let st = Rc::clone(&state);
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
        ui.on_download_install_update(move || {
            let info_opt = lr.lock().ok().and_then(|g| g.clone());
            let Some(info) = info_opt else {
                return;
            };
            let Some(url) = info.download_url.clone() else {
                if let Some(u) = uw.upgrade() {
                    u.set_update_status(SharedString::from("No matching binary asset for this ABI"));
                }
                return;
            };
            let asset_name = info
                .asset_name
                .clone()
                .unwrap_or_else(|| "subs-editor-update.apk".to_string());
            let token = st.borrow().settings.update_token.clone();
            if let Some(u) = uw.upgrade() {
                u.set_update_downloading(true);
                u.set_update_progress(0);
                u.set_update_status(SharedString::from("Downloading update..."));
            }
            let uw_bg = uw.clone();
            std::thread::spawn(move || {
                let uw_prog = uw_bg.clone();
                let res = download_asset_blocking(&url, &token, &asset_name, move |pct| {
                    let uw_inner = uw_prog.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(u) = uw_inner.upgrade() {
                            u.set_update_progress(pct);
                        }
                    });
                });
                let msg = match res {
                    Ok(path) => match install_downloaded_package(&path) {
                        Ok(ok_msg) => ok_msg,
                        Err(e) => format!("Install error: {e}"),
                    },
                    Err(e) => e,
                };
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(u) = uw_bg.upgrade() {
                        u.set_update_downloading(false);
                        u.set_update_status(SharedString::from(msg));
                    }
                });
            });
        });
    }

    // Core Editor actions (trigger real FFmpeg video frame sync when a video is loaded)
    wire!(on_select_mobile_tab, |s: &mut UiState, tab: i32| {
        s.mobile_tab = tab;
    });
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_select_cue(move |id| {
            let mut s = st.borrow_mut();
            s.active_cue_id = id as u64;
            if let Some(c) = s.ctrl.subtitle.cues.iter().find(|c| c.id == s.active_cue_id) {
                s.playhead_ms = c.start.as_millis_rounded();
                s.center_ms = s.playhead_ms;
            }
            if let Some(ref vp) = s.video_path {
                spawn_video_frame_fetch(uw.clone(), vp.clone(), s.playhead_ms, s.video_w, s.video_h);
            }
            if let Some(u) = uw.upgrade() {
                sync_to_window(&u, &s);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_edit_cue(move |id| {
            let mut s = st.borrow_mut();
            s.active_cue_id = id as u64;
            if let Some(c) = s.ctrl.subtitle.cues.iter().find(|c| c.id == s.active_cue_id) {
                s.playhead_ms = c.start.as_millis_rounded();
            }
            s.mobile_tab = 1;
            if let Some(ref vp) = s.video_path {
                spawn_video_frame_fetch(uw.clone(), vp.clone(), s.playhead_ms, s.video_w, s.video_h);
            }
            if let Some(u) = uw.upgrade() {
                sync_to_window(&u, &s);
            }
        });
    }
    wire!(on_text_edited, |s: &mut UiState, next: SharedString| {
        if let Some(c) = s.ctrl.subtitle.cues.iter_mut().find(|c| c.id == s.active_cue_id) {
            c.text = next.to_string();
        }
    });
    {
        let st = Rc::clone(&state);
        let uw = ui_weak.clone();
        ui.on_scrub_ratio(move |ratio| {
            let mut s = st.borrow_mut();
            let span_ms = (14_000.0 / s.zoom.clamp(0.5, 8.0)) as i64;
            let start_ms = s.center_ms - (span_ms as f64 * 0.45) as i64;
            s.playhead_ms = (start_ms + (ratio.clamp(0.0, 1.0) * span_ms as f32) as i64).max(0);
            if let Some(ref vp) = s.video_path {
                spawn_video_frame_fetch(uw.clone(), vp.clone(), s.playhead_ms, s.video_w, s.video_h);
            }
            if let Some(u) = uw.upgrade() {
                sync_to_window(&u, &s);
            }
        });
    }
    wire!(on_jump_to_cue, |s: &mut UiState, id: i32| {
        s.active_cue_id = id as u64;
        if let Some(c) = s.ctrl.subtitle.cues.iter().find(|c| c.id == s.active_cue_id) {
            s.playhead_ms = c.start.as_millis_rounded();
            s.center_ms = s.playhead_ms;
        }
    });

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
    wire0!(on_cycle_sub_dir, |s: &mut UiState| {
        s.settings.sub_dir_mode = match s.settings.sub_dir_mode {
            TextDirection::Auto => TextDirection::Rtl,
            TextDirection::Rtl => TextDirection::Ltr,
            TextDirection::Ltr => TextDirection::Auto,
        };
        save_settings(&s.settings);
    });
    wire0!(on_undo, |s: &mut UiState| {
        s.ctrl.undo();
    });
    wire0!(on_redo, |s: &mut UiState| {
        s.ctrl.redo();
    });
    wire0!(on_toggle_lock, |s: &mut UiState| {
        s.lock_timing = !s.lock_timing;
    });
    wire0!(on_toggle_inspector, |s: &mut UiState| {
        s.inspector_open = !s.inspector_open;
    });
    wire0!(on_cycle_preset, |s: &mut UiState| {
        s.studio_preset = (s.studio_preset + 1) % 3;
    });
    wire0!(on_toggle_snap_cut, |s: &mut UiState| {
        s.snap_cut = !s.snap_cut;
    });
    wire0!(on_toggle_snap_vad, |s: &mut UiState| {
        s.snap_vad = !s.snap_vad;
    });
    wire0!(on_zoom_in, |s: &mut UiState| {
        s.zoom = (s.zoom + 0.5).min(8.0);
    });
    wire0!(on_zoom_out, |s: &mut UiState| {
        s.zoom = (s.zoom - 0.5).max(0.5);
    });
    wire0!(on_insert_zwnj, |s: &mut UiState| {
        if let Some(c) = s.ctrl.subtitle.cues.iter_mut().find(|c| c.id == s.active_cue_id) {
            c.text.push('\u{200c}');
        }
    });
    wire0!(on_auto_balance, |s: &mut UiState| {
        if let Some(idx) = s.ctrl.subtitle.cues.iter().position(|c| c.id == s.active_cue_id) {
            s.ctrl.auto_break_cue(idx);
        }
    });
    wire0!(on_split_cue, |s: &mut UiState| {
        if let Some(idx) = s.ctrl.subtitle.cues.iter().position(|c| c.id == s.active_cue_id) {
            let _ = s.ctrl.split_at(idx);
        }
    });
    wire0!(on_next_qc, |s: &mut UiState| {
        let qc = s.ctrl.run_qc();
        if qc.issues.is_empty() {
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
        let picked = qc
            .issues
            .iter()
            .find(|iss| iss.cue_number > cur_idx)
            .unwrap_or(&qc.issues[0]);
        if let Some(cue) = s.ctrl.subtitle.cues.get(picked.cue_number.saturating_sub(1)) {
            s.active_cue_id = cue.id;
            s.playhead_ms = cue.start.as_millis_rounded();
            s.center_ms = s.playhead_ms;
        }
    });
    wire0!(on_mark_spot_toggle, |s: &mut UiState| {
        if s.lock_timing {
            return;
        }
        if let Some(start) = s.spotting_start_ms.take() {
            let id = s
                .ctrl
                .commit_spotted_cue(start, s.playhead_ms.max(start + 900), 0, "New cue");
            s.active_cue_id = id;
        } else {
            s.spotting_start_ms = Some(s.playhead_ms);
        }
    });

    ui.run()
}

/// Pure Rust Android entry point (`cdylib` via `backend-android-activity-06` + `cargo-apk2`).
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: slint::android::AndroidApp) {
    updater_client::register_android_app(&app);
    slint::android::init(app).expect("failed to initialize Slint Android backend");
    run_app().expect("failed to run Subs Editor");
}
