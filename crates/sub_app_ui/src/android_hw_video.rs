#![cfg_attr(not(target_os = "android"), allow(dead_code))]
//! Android NDK hardware-accelerated video decoder (`libmediandk.so`: `AMediaExtractor` + `AMediaCodec`)
//! plus fast cross-platform 1-pass scaled YUV420 (I420 / NV12) -> RGBA converter.
//!
//! Design goals:
//! - **Hardware VPU offload on Android:** Decodes H.264 / HEVC / VP8 / VP9 / AV1 / MPEG-4 on the
//!   device's dedicated video silicon with zero child FFmpeg video processes.
//! - **100% compatibility safety net:** Validates track format, rotation (`0°`), and linear YUV420
//!   layout (`I420` / `NV12`) before committing Frame 0. Any exotic container, 10-bit format, rotated
//!   phone clip, or vendor tiled layout cleanly returns `HwVideoOutcome::FallbackToFfmpeg` before the
//!   sync barrier releases so playback transparently uses the optimized FFmpeg path.
//! - **Zero per-frame heap allocation:** Converts decoded YUV frames directly into recycled RGBA
//!   buffers from `FrameBufferPool` in a single scaled BT.709/BT.601 fixed-point integer pass.

/// Supported linear YUV420 memory layouts emitted by Android `AMediaCodec`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum YuvLayout {
    /// Planar 3-plane Y + U + V (`COLOR_FormatYUV420Planar = 19`).
    I420,
    /// Semi-planar 2-plane Y + interleaved UV (`COLOR_FormatYUV420SemiPlanar = 21`).
    Nv12,
    /// Semi-planar 2-plane Y + interleaved VU (`COLOR_QCOM_FormatYUV420SemiPlanar = 0x7FA30C00`).
    Nv21,
}

/// Decoded YUV420 frame geometry extracted from `AMediaCodec_getOutputFormat`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct YuvFrameSpec {
    /// Display crop left edge (pixels).
    pub crop_left: usize,
    /// Display crop top edge (pixels).
    pub crop_top: usize,
    /// Visible display width after crop (pixels).
    pub crop_w: usize,
    /// Visible display height after crop (pixels).
    pub crop_h: usize,
    /// Row stride of the Y plane in bytes.
    pub stride: usize,
    /// Vertical slice height of the Y plane in rows (start of UV plane = `stride * slice_height`).
    pub slice_height: usize,
    /// Linear pixel layout (`I420` or `NV12`).
    pub layout: YuvLayout,
}

impl YuvFrameSpec {
    /// Minimum required byte length of the YUV buffer for this geometry.
    pub fn min_required_bytes(&self) -> Option<usize> {
        let y_plane = self.stride.checked_mul(self.slice_height)?;
        let chroma_h = self.slice_height.div_ceil(2);
        let chroma_bytes = match self.layout {
            YuvLayout::Nv12 | YuvLayout::Nv21 => self.stride.checked_mul(chroma_h)?,
            YuvLayout::I420 => {
                let half_stride = self.stride.div_ceil(2);
                half_stride.checked_mul(chroma_h)?.checked_mul(2)?
            }
        };
        y_plane.checked_add(chroma_bytes)
    }

    /// Computes even target output dimensions fitting within `max_w` while preserving aspect ratio.
    pub fn target_dimensions(&self, max_w: u32) -> (u32, u32) {
        let sw = (self.crop_w as u32).max(2);
        let sh = (self.crop_h as u32).max(2);
        let out_w = (max_w.min(sw) & !1).max(2);
        let out_h = (((u64::from(out_w) * u64::from(sh)) / u64::from(sw)) as u32 & !1).max(2);
        (out_w, out_h)
    }
}

/// Reusable lookup table for 1-pass scaled YUV420 -> RGBA conversion (computed once per format change).
#[derive(Debug, Clone, Default)]
pub struct YuvScaleLut {
    src_crop_w: usize,
    src_crop_h: usize,
    out_w: usize,
    out_h: usize,
    x_src: Vec<usize>,
    y_src: Vec<usize>,
}

impl YuvScaleLut {
    /// Rebuilds the coordinate mapping tables only when source or target dimensions change.
    pub fn prepare(&mut self, crop_w: usize, crop_h: usize, out_w: usize, out_h: usize) {
        if self.src_crop_w == crop_w
            && self.src_crop_h == crop_h
            && self.out_w == out_w
            && self.out_h == out_h
        {
            return;
        }
        self.src_crop_w = crop_w;
        self.src_crop_h = crop_h;
        self.out_w = out_w;
        self.out_h = out_h;
        self.x_src.clear();
        self.x_src.reserve(out_w);
        for ox in 0..out_w {
            let sx = ((ox * crop_w + crop_w / 2) / out_w).min(crop_w.saturating_sub(1));
            self.x_src.push(sx);
        }
        self.y_src.clear();
        self.y_src.reserve(out_h);
        for oy in 0..out_h {
            let sy = ((oy * crop_h + crop_h / 2) / out_h).min(crop_h.saturating_sub(1));
            self.y_src.push(sy);
        }
    }
}

/// Converts a linear `I420` or `NV12` YUV420 frame directly into a tightly packed scaled RGBA8 buffer.
///
/// Uses BT.709 coefficients for HD (`crop_h >= 720`) and BT.601 for SD (`crop_h < 720`) in pure
/// fixed-point integer math (zero floating point, zero heap allocations when `dst` is reused).
/// Returns `false` if the source buffer is shorter than required by `spec`.
#[optimize(speed)]
pub fn convert_yuv420_scaled_to_rgba(
    src: &[u8],
    spec: &YuvFrameSpec,
    out_w: u32,
    out_h: u32,
    lut: &mut YuvScaleLut,
    dst: &mut Vec<u8>,
) -> bool {
    let ow = out_w as usize;
    let oh = out_h as usize;
    if ow == 0 || oh == 0 || spec.crop_w == 0 || spec.crop_h == 0 || spec.stride == 0 {
        return false;
    }
    if matches!(spec.layout, YuvLayout::Nv12 | YuvLayout::Nv21) && (spec.stride & 1) != 0 {
        return false;
    }
    let Some(min_bytes) = spec.min_required_bytes() else {
        return false;
    };
    if src.len() < min_bytes {
        return false;
    }
    if spec.crop_left + spec.crop_w > spec.stride
        || spec.crop_top + spec.crop_h > spec.slice_height
    {
        return false;
    }

    lut.prepare(spec.crop_w, spec.crop_h, ow, oh);
    let needed = ow * oh * 4;
    if dst.len() != needed {
        dst.resize(needed, 255);
    }

    let y_plane_len = spec.stride * spec.slice_height;
    let is_hd = spec.crop_h >= 720;

    // Fixed-point 8-bit shift coefficients (studio-swing Y: 16..235, U/V: 16..240 centered at 128)
    let (c_rv, c_gu, c_gv, c_bu): (i32, i32, i32, i32) = if is_hd {
        // BT.709
        (459, 55, 136, 541)
    } else {
        // BT.601
        (409, 100, 208, 516)
    };

    match spec.layout {
        YuvLayout::Nv12 | YuvLayout::Nv21 => {
            let swap_uv = spec.layout == YuvLayout::Nv21;
            let uv_base = y_plane_len;
            for (oy, &sy_rel) in lut.y_src.iter().enumerate() {
                let sy = spec.crop_top + sy_rel;
                let y_row = sy * spec.stride;
                let uv_row = uv_base + (sy >> 1) * spec.stride;
                let dst_row = &mut dst[oy * ow * 4..(oy + 1) * ow * 4];
                for (ox, &sx_rel) in lut.x_src.iter().enumerate() {
                    let sx = spec.crop_left + sx_rel;
                    let yv = i32::from(src[y_row + sx]);
                    let uv_idx = uv_row + (sx & !1);
                    let (u, v) = if swap_uv {
                        (i32::from(src[uv_idx + 1]) - 128, i32::from(src[uv_idx]) - 128)
                    } else {
                        (i32::from(src[uv_idx]) - 128, i32::from(src[uv_idx + 1]) - 128)
                    };

                    let c = (yv - 16) * 298 + 128;
                    let r = ((c + c_rv * v) >> 8).clamp(0, 255) as u8;
                    let g = ((c - c_gu * u - c_gv * v) >> 8).clamp(0, 255) as u8;
                    let b = ((c + c_bu * u) >> 8).clamp(0, 255) as u8;

                    let d = ox * 4;
                    dst_row[d] = r;
                    dst_row[d + 1] = g;
                    dst_row[d + 2] = b;
                    dst_row[d + 3] = 255;
                }
            }
        }
        YuvLayout::I420 => {
            let half_stride = spec.stride.div_ceil(2);
            let chroma_h = spec.slice_height.div_ceil(2);
            let u_base = y_plane_len;
            let v_base = y_plane_len + half_stride * chroma_h;
            for (oy, &sy_rel) in lut.y_src.iter().enumerate() {
                let sy = spec.crop_top + sy_rel;
                let y_row = sy * spec.stride;
                let uv_row_off = (sy >> 1) * half_stride;
                let dst_row = &mut dst[oy * ow * 4..(oy + 1) * ow * 4];
                for (ox, &sx_rel) in lut.x_src.iter().enumerate() {
                    let sx = spec.crop_left + sx_rel;
                    let yv = i32::from(src[y_row + sx]);
                    let uv_col = sx >> 1;
                    let u = i32::from(src[u_base + uv_row_off + uv_col]) - 128;
                    let v = i32::from(src[v_base + uv_row_off + uv_col]) - 128;

                    let c = (yv - 16) * 298 + 128;
                    let r = ((c + c_rv * v) >> 8).clamp(0, 255) as u8;
                    let g = ((c - c_gu * u - c_gv * v) >> 8).clamp(0, 255) as u8;
                    let b = ((c + c_bu * u) >> 8).clamp(0, 255) as u8;

                    let d = ox * 4;
                    dst_row[d] = r;
                    dst_row[d + 1] = g;
                    dst_row[d + 2] = b;
                    dst_row[d + 3] = 255;
                }
            }
        }
    }

    true
}

/// Outcome of attempting Android NDK hardware video decoding.
#[cfg(target_os = "android")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HwVideoOutcome {
    /// Hardware decoder successfully drove the stream until stop or natural EOF.
    Completed,
    /// Hardware decoder could not handle this file/format cleanly before Frame 0; fall back to FFmpeg.
    FallbackToFfmpeg,
}

#[cfg(target_os = "android")]
mod ndk_mediacodec {
    use super::{HwVideoOutcome, YuvFrameSpec, YuvLayout, YuvScaleLut, convert_yuv420_scaled_to_rgba};
    use crate::media_engine::RawRgbaFrame;
    use crate::playback_engine::{FrameBufferPool, MediaClock, SharedSyncGate, signal_video_ready_and_wait};
    use std::ffi::{CStr, c_char, c_int, c_void};
    use std::fs::File;
    use std::os::fd::AsRawFd;
    use std::path::Path;
    use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    #[repr(C)]
    struct AMediaExtractor {
        _private: [u8; 0],
    }
    #[repr(C)]
    struct AMediaFormat {
        _private: [u8; 0],
    }
    #[repr(C)]
    struct AMediaCodec {
        _private: [u8; 0],
    }

    #[repr(C)]
    #[derive(Debug, Default, Clone, Copy)]
    struct AMediaCodecBufferInfo {
        offset: i32,
        size: i32,
        presentation_time_us: i64,
        flags: u32,
    }

    const AMEDIA_OK: i32 = 0;
    const AMEDIAEXTRACTOR_SEEK_PREVIOUS_SYNC: i32 = 0;
    const AMEDIACODEC_INFO_TRY_AGAIN_LATER: isize = -1;
    const AMEDIACODEC_INFO_OUTPUT_FORMAT_CHANGED: isize = -2;
    const AMEDIACODEC_INFO_OUTPUT_BUFFERS_CHANGED: isize = -3;
    const AMEDIACODEC_BUFFER_FLAG_END_OF_STREAM: u32 = 4;
    const AMEDIACODEC_BUFFER_FLAG_PARTIAL_FRAME: u32 = 8;
    const AMEDIAEXTRACTOR_SAMPLE_FLAG_ENCRYPTED: u32 = 2;
    const AMEDIAEXTRACTOR_SAMPLE_FLAG_PARTIAL_FRAME: u32 = 4;

    const COLOR_FORMAT_YUV420_PLANAR: i32 = 19;
    const COLOR_FORMAT_YUV420_SEMI_PLANAR: i32 = 21;
    const COLOR_FORMAT_YUV420_FLEXIBLE: i32 = 0x7F42_0888;
    const COLOR_FORMAT_TI_YUV420_PACKED_SEMI_PLANAR: i32 = 0x7F00_0100;
    const COLOR_FORMAT_QCOM_YUV420_SEMI_PLANAR: i32 = 0x7FA3_0C00;

    #[link(name = "mediandk")]
    unsafe extern "C" {
        fn AMediaExtractor_new() -> *mut AMediaExtractor;
        fn AMediaExtractor_delete(ex: *mut AMediaExtractor) -> i32;
        fn AMediaExtractor_setDataSource(
            ex: *mut AMediaExtractor,
            location: *const c_char,
        ) -> i32;
        fn AMediaExtractor_setDataSourceFd(
            ex: *mut AMediaExtractor,
            fd: c_int,
            offset: i64,
            length: i64,
        ) -> i32;
        fn AMediaExtractor_getTrackCount(ex: *mut AMediaExtractor) -> usize;
        fn AMediaExtractor_getTrackFormat(
            ex: *mut AMediaExtractor,
            idx: usize,
        ) -> *mut AMediaFormat;
        fn AMediaExtractor_selectTrack(ex: *mut AMediaExtractor, idx: usize) -> i32;
        fn AMediaExtractor_seekTo(
            ex: *mut AMediaExtractor,
            seek_pos_us: i64,
            mode: i32,
        ) -> i32;
        fn AMediaExtractor_readSampleData(
            ex: *mut AMediaExtractor,
            buffer: *mut u8,
            capacity: usize,
        ) -> isize;
        fn AMediaExtractor_getSampleTime(ex: *mut AMediaExtractor) -> i64;
        fn AMediaExtractor_getSampleFlags(ex: *mut AMediaExtractor) -> u32;
        fn AMediaExtractor_advance(ex: *mut AMediaExtractor) -> bool;

        fn AMediaFormat_delete(fmt: *mut AMediaFormat) -> i32;
        fn AMediaFormat_getString(
            fmt: *mut AMediaFormat,
            name: *const c_char,
            out: *mut *const c_char,
        ) -> bool;
        fn AMediaFormat_getInt32(
            fmt: *mut AMediaFormat,
            name: *const c_char,
            out: *mut i32,
        ) -> bool;
        fn AMediaFormat_setInt32(fmt: *mut AMediaFormat, name: *const c_char, value: i32);

        fn AMediaCodec_createDecoderByType(mime_type: *const c_char) -> *mut AMediaCodec;
        fn AMediaCodec_delete(codec: *mut AMediaCodec) -> i32;
        fn AMediaCodec_configure(
            codec: *mut AMediaCodec,
            format: *const AMediaFormat,
            surface: *mut c_void,
            crypto: *mut c_void,
            flags: u32,
        ) -> i32;
        fn AMediaCodec_start(codec: *mut AMediaCodec) -> i32;
        fn AMediaCodec_stop(codec: *mut AMediaCodec) -> i32;
        fn AMediaCodec_dequeueInputBuffer(codec: *mut AMediaCodec, timeout_us: i64) -> isize;
        fn AMediaCodec_getInputBuffer(
            codec: *mut AMediaCodec,
            idx: usize,
            out_size: *mut usize,
        ) -> *mut u8;
        fn AMediaCodec_queueInputBuffer(
            codec: *mut AMediaCodec,
            idx: usize,
            offset: isize,
            size: usize,
            time: u64,
            flags: u32,
        ) -> i32;
        fn AMediaCodec_dequeueOutputBuffer(
            codec: *mut AMediaCodec,
            info: *mut AMediaCodecBufferInfo,
            timeout_us: i64,
        ) -> isize;
        fn AMediaCodec_getOutputBuffer(
            codec: *mut AMediaCodec,
            idx: usize,
            out_size: *mut usize,
        ) -> *mut u8;
        fn AMediaCodec_getOutputFormat(codec: *mut AMediaCodec) -> *mut AMediaFormat;
        fn AMediaCodec_releaseOutputBuffer(
            codec: *mut AMediaCodec,
            idx: usize,
            render: bool,
        ) -> i32;
    }

    struct ExtractorGuard(*mut AMediaExtractor);
    impl Drop for ExtractorGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    AMediaExtractor_delete(self.0);
                }
            }
        }
    }

    struct FormatGuard(*mut AMediaFormat);
    impl Drop for FormatGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    AMediaFormat_delete(self.0);
                }
            }
        }
    }

    struct CodecGuard {
        ptr: *mut AMediaCodec,
        started: bool,
    }
    impl Drop for CodecGuard {
        fn drop(&mut self) {
            if !self.ptr.is_null() {
                unsafe {
                    if self.started {
                        AMediaCodec_stop(self.ptr);
                    }
                    AMediaCodec_delete(self.ptr);
                }
            }
        }
    }

    fn fmt_get_i32(fmt: *mut AMediaFormat, key: &CStr) -> Option<i32> {
        let mut val: i32 = 0;
        let ok = unsafe { AMediaFormat_getInt32(fmt, key.as_ptr(), &mut val) };
        ok.then_some(val)
    }

    fn parse_output_format(fmt: *mut AMediaFormat) -> Option<YuvFrameSpec> {
        if fmt.is_null() {
            return None;
        }
        let width = fmt_get_i32(fmt, c"width")?;
        let height = fmt_get_i32(fmt, c"height")?;
        if width < 16 || height < 16 {
            return None;
        }
        let color_fmt = fmt_get_i32(fmt, c"color-format")?;
        let layout = match color_fmt {
            COLOR_FORMAT_YUV420_PLANAR => YuvLayout::I420,
            COLOR_FORMAT_YUV420_SEMI_PLANAR | COLOR_FORMAT_TI_YUV420_PACKED_SEMI_PLANAR => {
                YuvLayout::Nv12
            }
            COLOR_FORMAT_QCOM_YUV420_SEMI_PLANAR => YuvLayout::Nv21,
            _ => return None,
        };
        let stride = fmt_get_i32(fmt, c"stride").unwrap_or(width).max(width) as usize;
        if matches!(layout, YuvLayout::Nv12 | YuvLayout::Nv21) && (stride & 1) != 0 {
            return None;
        }
        let slice_height = fmt_get_i32(fmt, c"slice-height")
            .unwrap_or(height)
            .max(height) as usize;

        let crop_left_i = fmt_get_i32(fmt, c"crop-left").unwrap_or(0).max(0);
        let crop_top_i = fmt_get_i32(fmt, c"crop-top").unwrap_or(0).max(0);
        if crop_left_i >= width || crop_top_i >= height {
            return None;
        }
        let crop_left = crop_left_i as usize;
        let crop_top = crop_top_i as usize;
        let crop_right = fmt_get_i32(fmt, c"crop-right")
            .unwrap_or(width - 1)
            .clamp(crop_left_i, width - 1) as usize;
        let crop_bottom = fmt_get_i32(fmt, c"crop-bottom")
            .unwrap_or(height - 1)
            .clamp(crop_top_i, height - 1) as usize;

        let crop_w = crop_right - crop_left + 1;
        let crop_h = crop_bottom - crop_top + 1;
        if crop_w < 16 || crop_h < 16 || crop_left + crop_w > stride || crop_top + crop_h > slice_height {
            return None;
        }

        Some(YuvFrameSpec {
            crop_left,
            crop_top,
            crop_w,
            crop_h,
            stride,
            slice_height,
            layout,
        })
    }

    /// Decodes video using Android NDK `AMediaExtractor` + `AMediaCodec` hardware acceleration.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn run_android_hw_video_stream(
        video_path: &Path,
        start_ms: i64,
        max_width: u32,
        target_fps: u64,
        speed: f32,
        my_gen: u64,
        gen_counter: &Arc<AtomicU64>,
        clock: &Arc<MediaClock>,
        gate: &SharedSyncGate,
        frame_slot: &Arc<Mutex<Option<RawRgbaFrame>>>,
        pool: &Arc<FrameBufferPool>,
        active_backend: &Arc<AtomicU8>,
    ) -> HwVideoOutcome {
        if gen_counter.load(Ordering::SeqCst) != my_gen {
            return HwVideoOutcome::Completed;
        }

        let path_str = video_path.to_string_lossy();
        let is_url = crate::online_stream::is_remote_url(&path_str);
        // HLS (.m3u8) plays far more reliably through FFmpeg's native HLS demuxer.
        if is_url && path_str.contains("/hls?") {
            return HwVideoOutcome::FallbackToFfmpeg;
        }

        let ex_ptr = unsafe { AMediaExtractor_new() };
        if ex_ptr.is_null() {
            return HwVideoOutcome::FallbackToFfmpeg;
        }
        let ex = ExtractorGuard(ex_ptr);

        if is_url {
            let Ok(c_url) = std::ffi::CString::new(path_str.as_ref()) else {
                return HwVideoOutcome::FallbackToFfmpeg;
            };
            let status = unsafe { AMediaExtractor_setDataSource(ex.0, c_url.as_ptr()) };
            if status != AMEDIA_OK {
                return HwVideoOutcome::FallbackToFfmpeg;
            }
        } else {
            let Ok(file) = File::open(video_path) else {
                return HwVideoOutcome::FallbackToFfmpeg;
            };
            let Ok(meta) = file.metadata() else {
                return HwVideoOutcome::FallbackToFfmpeg;
            };
            let file_len = meta.len() as i64;
            if file_len <= 0 {
                return HwVideoOutcome::FallbackToFfmpeg;
            }
            let status =
                unsafe { AMediaExtractor_setDataSourceFd(ex.0, file.as_raw_fd(), 0, file_len) };
            if status != AMEDIA_OK {
                return HwVideoOutcome::FallbackToFfmpeg;
            }
            // `AMediaExtractor_setDataSourceFd` dups the fd internally, so `file` drops cleanly.
        }

        let track_count = unsafe { AMediaExtractor_getTrackCount(ex.0) };
        let mut chosen_track: Option<(usize, FormatGuard, String)> = None;

        for idx in 0..track_count {
            let fmt_ptr = unsafe { AMediaExtractor_getTrackFormat(ex.0, idx) };
            if fmt_ptr.is_null() {
                continue;
            }
            let fmt = FormatGuard(fmt_ptr);
            let mut mime_ptr: *const c_char = std::ptr::null();
            let has_mime =
                unsafe { AMediaFormat_getString(fmt.0, c"mime".as_ptr(), &mut mime_ptr) };
            if has_mime && !mime_ptr.is_null() {
                let mime = unsafe { CStr::from_ptr(mime_ptr) }
                    .to_string_lossy()
                    .into_owned();
                if mime.starts_with("video/") {
                    chosen_track = Some((idx, fmt, mime));
                    break;
                }
            }
        }

        let Some((track_idx, track_fmt, mime)) = chosen_track else {
            return HwVideoOutcome::FallbackToFfmpeg;
        };

        // Phone portrait videos with non-zero rotation metadata fall back to FFmpeg auto-rotation
        if fmt_get_i32(track_fmt.0, c"rotation-degrees").unwrap_or(0) != 0 {
            return HwVideoOutcome::FallbackToFfmpeg;
        }

        if unsafe { AMediaExtractor_selectTrack(ex.0, track_idx) } != AMEDIA_OK {
            return HwVideoOutcome::FallbackToFfmpeg;
        }

        let Ok(mime_c) = std::ffi::CString::new(mime.as_str()) else {
            return HwVideoOutcome::FallbackToFfmpeg;
        };
        let codec_ptr = unsafe { AMediaCodec_createDecoderByType(mime_c.as_ptr()) };
        if codec_ptr.is_null() {
            return HwVideoOutcome::FallbackToFfmpeg;
        }
        let mut codec = CodecGuard {
            ptr: codec_ptr,
            started: false,
        };

        // Request Android CTS-mandated linear YUV420Flexible first; retry default if codec prefers
        unsafe {
            AMediaFormat_setInt32(
                track_fmt.0,
                c"color-format".as_ptr(),
                COLOR_FORMAT_YUV420_FLEXIBLE,
            );
        }
        let mut cfg_rc = unsafe {
            AMediaCodec_configure(
                codec.ptr,
                track_fmt.0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
            )
        };
        if cfg_rc != AMEDIA_OK {
            // Re-fetch fresh untouched track format and configure without explicit color-format
            let fresh_ptr = unsafe { AMediaExtractor_getTrackFormat(ex.0, track_idx) };
            if fresh_ptr.is_null() {
                return HwVideoOutcome::FallbackToFfmpeg;
            }
            let fresh_fmt = FormatGuard(fresh_ptr);
            cfg_rc = unsafe {
                AMediaCodec_configure(
                    codec.ptr,
                    fresh_fmt.0,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    0,
                )
            };
            if cfg_rc != AMEDIA_OK {
                return HwVideoOutcome::FallbackToFfmpeg;
            }
        }

        if unsafe { AMediaCodec_start(codec.ptr) } != AMEDIA_OK {
            return HwVideoOutcome::FallbackToFfmpeg;
        }
        codec.started = true;

        let start_us = start_ms.max(0) * 1000;
        if start_us > 0 {
            let _ = unsafe {
                AMediaExtractor_seekTo(ex.0, start_us, AMEDIAEXTRACTOR_SEEK_PREVIOUS_SYNC)
            };
        }

        // Guard against unusual container base timestamps (e.g., MPEG-TS starting at arbitrary PTS
        // or non-zero start_time clips that would skew against FFmpeg audio `-ss 0`).
        let first_sample_us = unsafe { AMediaExtractor_getSampleTime(ex.0) };
        if first_sample_us < 0
            || (start_us == 0 && first_sample_us > 500_000)
            || (first_sample_us - start_us).abs() > 25_000_000
        {
            return HwVideoOutcome::FallbackToFfmpeg;
        }

        let mut yuv_spec: Option<YuvFrameSpec> = None;
        let mut lut = YuvScaleLut::default();
        let mut input_eos = false;
        let mut delivered_first = false;
        let mut last_delivered_pts_us: i64 = i64::MIN;
        let mut consecutive_skips: u32 = 0;
        let min_frame_interval_us: i64 = (1_000_000 / target_fps.clamp(12, 30)) as i64;
        // Keep preroll timeout shorter than the 1500ms audio barrier so FFmpeg fallback still
        // catches Frame 0 cleanly if hardware initialization stalls.
        let preroll_deadline = Instant::now() + Duration::from_millis(1000);

        while gen_counter.load(Ordering::SeqCst) == my_gen {
            if !delivered_first && Instant::now() >= preroll_deadline {
                return HwVideoOutcome::FallbackToFfmpeg;
            }

            // 1. Feed next demuxed compressed packet into hardware decoder when an input slot is ready
            if !input_eos {
                let in_idx = unsafe { AMediaCodec_dequeueInputBuffer(codec.ptr, 4_000) };
                if in_idx >= 0 {
                    let mut cap: usize = 0;
                    let buf_ptr = unsafe {
                        AMediaCodec_getInputBuffer(codec.ptr, in_idx as usize, &mut cap)
                    };
                    if !buf_ptr.is_null() && cap > 0 {
                        let sample_size =
                            unsafe { AMediaExtractor_readSampleData(ex.0, buf_ptr, cap) };
                        if sample_size < 0 {
                            input_eos = true;
                            let _ = unsafe {
                                AMediaCodec_queueInputBuffer(
                                    codec.ptr,
                                    in_idx as usize,
                                    0,
                                    0,
                                    0,
                                    AMEDIACODEC_BUFFER_FLAG_END_OF_STREAM,
                                )
                            };
                        } else {
                            let pts = unsafe { AMediaExtractor_getSampleTime(ex.0) }.max(0) as u64;
                            let ex_flags = unsafe { AMediaExtractor_getSampleFlags(ex.0) };
                            if (ex_flags & AMEDIAEXTRACTOR_SAMPLE_FLAG_ENCRYPTED) != 0 {
                                if !delivered_first {
                                    return HwVideoOutcome::FallbackToFfmpeg;
                                }
                                break;
                            }
                            let mut codec_flags = 0u32;
                            if (ex_flags & AMEDIAEXTRACTOR_SAMPLE_FLAG_PARTIAL_FRAME) != 0 {
                                codec_flags |= AMEDIACODEC_BUFFER_FLAG_PARTIAL_FRAME;
                            }
                            let _ = unsafe {
                                AMediaCodec_queueInputBuffer(
                                    codec.ptr,
                                    in_idx as usize,
                                    0,
                                    sample_size as usize,
                                    pts,
                                    codec_flags,
                                )
                            };
                            let _ = unsafe { AMediaExtractor_advance(ex.0) };
                        }
                    }
                }
            }

            // 2. Drain decoded output frame from hardware decoder
            let mut info = AMediaCodecBufferInfo::default();
            let out_idx = unsafe { AMediaCodec_dequeueOutputBuffer(codec.ptr, &mut info, 5_000) };

            if out_idx == AMEDIACODEC_INFO_OUTPUT_FORMAT_CHANGED {
                let fmt_ptr = unsafe { AMediaCodec_getOutputFormat(codec.ptr) };
                let fmt = FormatGuard(fmt_ptr);
                let parsed = parse_output_format(fmt.0);
                if parsed.is_none() && !delivered_first {
                    return HwVideoOutcome::FallbackToFfmpeg;
                }
                yuv_spec = parsed;
                continue;
            }
            if out_idx == AMEDIACODEC_INFO_OUTPUT_BUFFERS_CHANGED
                || out_idx == AMEDIACODEC_INFO_TRY_AGAIN_LATER
            {
                continue;
            }
            if out_idx < 0 {
                if !delivered_first {
                    return HwVideoOutcome::FallbackToFfmpeg;
                }
                break;
            }

            let is_eos = (info.flags & AMEDIACODEC_BUFFER_FLAG_END_OF_STREAM) != 0;
            let pts_us = info.presentation_time_us;

            // Skip keyframe pre-roll frames prior to exact requested `start_ms`
            if !delivered_first && pts_us < start_us - 20_000 && !is_eos {
                unsafe {
                    AMediaCodec_releaseOutputBuffer(codec.ptr, out_idx as usize, false);
                }
                continue;
            }

            if yuv_spec.is_none() {
                let fmt_ptr = unsafe { AMediaCodec_getOutputFormat(codec.ptr) };
                let fmt = FormatGuard(fmt_ptr);
                yuv_spec = parse_output_format(fmt.0);
            }
            let Some(spec) = yuv_spec else {
                unsafe {
                    AMediaCodec_releaseOutputBuffer(codec.ptr, out_idx as usize, false);
                }
                if !delivered_first {
                    return HwVideoOutcome::FallbackToFfmpeg;
                }
                break;
            };

            // Throttle excess source frame rate (and keep high speeds 2x-5x cool by capping wall fps)
            let eff_interval_us = (min_frame_interval_us as f64 * f64::from(speed.max(1.0))) as i64;
            if delivered_first
                && !is_eos
                && last_delivered_pts_us != i64::MIN
                && pts_us - last_delivered_pts_us < eff_interval_us - 4_000
            {
                unsafe {
                    AMediaCodec_releaseOutputBuffer(codec.ptr, out_idx as usize, false);
                }
                continue;
            }

            let frame_rel_ms = ((pts_us - start_us) / 1000).max(0);

            if delivered_first {
                // Pace directly against Audio-Master hardware clock before converting/uploading
                let mut wait_total_ms = 0u64;
                loop {
                    if gen_counter.load(Ordering::SeqCst) != my_gen {
                        break;
                    }
                    let clock_ms = clock.media_elapsed_ms(speed);
                    if clock_ms >= frame_rel_ms - 8 {
                        break;
                    }
                    let ahead_ms = (frame_rel_ms - clock_ms) as f64;
                    let sleep_ms = ((ahead_ms / f64::from(speed)).round() as u64).clamp(4, 24);
                    std::thread::sleep(Duration::from_millis(sleep_ms));
                    wait_total_ms += sleep_ms;
                    if clock_ms == 0 && wait_total_ms >= 1400 {
                        clock.activate_video_only();
                    }
                }
                if gen_counter.load(Ordering::SeqCst) != my_gen {
                    unsafe {
                        AMediaCodec_releaseOutputBuffer(codec.ptr, out_idx as usize, false);
                    }
                    break;
                }

                // Drop stale late frames BEFORE YUV conversion so video catches right back up
                let late_ms = clock.media_elapsed_ms(speed) - frame_rel_ms;
                let late_thresh_ms = (80.0 * speed.max(1.0)).round() as i64;
                let max_skips = if speed >= 2.25 { 18 } else { 6 };
                if late_ms > late_thresh_ms && consecutive_skips < max_skips && !is_eos {
                    consecutive_skips += 1;
                    unsafe {
                        AMediaCodec_releaseOutputBuffer(codec.ptr, out_idx as usize, false);
                    }
                    continue;
                }
            }

            if info.size > 0 {
                let mut out_buf_size: usize = 0;
                let out_ptr = unsafe {
                    AMediaCodec_getOutputBuffer(codec.ptr, out_idx as usize, &mut out_buf_size)
                };
                let offset = info.offset.max(0) as usize;
                let avail = out_buf_size.saturating_sub(offset);
                let slice_len = (info.size as usize).min(avail);
                let mut converted_ok = false;

                if !out_ptr.is_null() && slice_len > 0 {
                    let yuv_bytes =
                        unsafe { std::slice::from_raw_parts(out_ptr.add(offset), slice_len) };
                    let (out_w, out_h) = spec.target_dimensions(max_width);
                    let mut rgba_buf = pool.take((out_w as usize) * (out_h as usize) * 4);
                    if convert_yuv420_scaled_to_rgba(
                        yuv_bytes,
                        &spec,
                        out_w,
                        out_h,
                        &mut lut,
                        &mut rgba_buf,
                    ) {
                        converted_ok = true;
                        consecutive_skips = 0;
                        last_delivered_pts_us = pts_us;
                        if let Ok(mut slot) = frame_slot.lock() {
                            if let Some(old) = slot.replace(RawRgbaFrame {
                                width: out_w,
                                height: out_h,
                                pixels: rgba_buf,
                            }) {
                                pool.recycle(old.pixels);
                            }
                        } else {
                            pool.recycle(rgba_buf);
                        }
                    } else {
                        pool.recycle(rgba_buf);
                    }
                }

                unsafe {
                    AMediaCodec_releaseOutputBuffer(codec.ptr, out_idx as usize, false);
                }

                if !converted_ok && !delivered_first {
                    return HwVideoOutcome::FallbackToFfmpeg;
                }

                if !delivered_first && converted_ok {
                    delivered_first = true;
                    active_backend.store(crate::playback_engine::BACKEND_HW_MEDIACODEC, Ordering::SeqCst);
                    if !signal_video_ready_and_wait(gate, Duration::from_millis(1200))
                        || gen_counter.load(Ordering::SeqCst) != my_gen
                    {
                        break;
                    }
                }
            } else {
                unsafe {
                    AMediaCodec_releaseOutputBuffer(codec.ptr, out_idx as usize, false);
                }
            }

            if is_eos {
                break;
            }
        }

        if delivered_first {
            HwVideoOutcome::Completed
        } else {
            HwVideoOutcome::FallbackToFfmpeg
        }
    }
}

#[cfg(target_os = "android")]
pub(crate) use ndk_mediacodec::run_android_hw_video_stream;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nv12_and_i420_scaled_conversion_produces_accurate_colors_and_handles_padding() {
        // 8x4 padded NV12 frame (stride=16, slice_height=6, visible crop=8x4) filled with studio white (Y=235, U=128, V=128)
        let stride = 16usize;
        let slice_h = 6usize;
        let mut nv12 = vec![0u8; stride * slice_h + stride * (slice_h / 2)];
        for y in 0..4 {
            for x in 0..8 {
                nv12[y * stride + x] = 235;
            }
        }
        let uv_base = stride * slice_h;
        for y in 0..2 {
            for x in (0..8).step_by(2) {
                nv12[uv_base + y * stride + x] = 128;
                nv12[uv_base + y * stride + x + 1] = 128;
            }
        }

        let spec = YuvFrameSpec {
            crop_left: 0,
            crop_top: 0,
            crop_w: 8,
            crop_h: 4,
            stride,
            slice_height: slice_h,
            layout: YuvLayout::Nv12,
        };
        let mut lut = YuvScaleLut::default();
        let mut rgba = Vec::new();
        assert!(convert_yuv420_scaled_to_rgba(&nv12, &spec, 4, 2, &mut lut, &mut rgba));
        assert_eq!(rgba.len(), 4 * 2 * 4);
        for px in rgba.as_chunks::<4>().0 {
            assert!(px[0] >= 253 && px[1] >= 253 && px[2] >= 253 && px[3] == 255);
        }

        // Same test for I420 studio black (Y=16, U=128, V=128)
        let half_stride = stride / 2;
        let chroma_h = slice_h / 2;
        let mut i420 = vec![128u8; stride * slice_h + half_stride * chroma_h * 2];
        for y in 0..4 {
            for x in 0..8 {
                i420[y * stride + x] = 16;
            }
        }
        let spec_i420 = YuvFrameSpec {
            layout: YuvLayout::I420,
            ..spec
        };
        assert!(convert_yuv420_scaled_to_rgba(&i420, &spec_i420, 4, 2, &mut lut, &mut rgba));
        for px in rgba.as_chunks::<4>().0 {
            assert_eq!(px, &[0, 0, 0, 255]);
        }
    }

    #[test]
    fn truncated_yuv_buffer_returns_false_without_panicking() {
        let spec = YuvFrameSpec {
            crop_left: 0,
            crop_top: 0,
            crop_w: 1920,
            crop_h: 1080,
            stride: 1920,
            slice_height: 1080,
            layout: YuvLayout::Nv12,
        };
        let mut lut = YuvScaleLut::default();
        let mut rgba = Vec::new();
        assert!(!convert_yuv420_scaled_to_rgba(&[0u8; 64], &spec, 720, 404, &mut lut, &mut rgba));

        // Odd stride on semi-planar NV12/NV21 must return false safely without OOB indexing
        let odd_spec = YuvFrameSpec {
            crop_left: 0,
            crop_top: 0,
            crop_w: 4,
            crop_h: 4,
            stride: 5,
            slice_height: 4,
            layout: YuvLayout::Nv21,
        };
        assert!(!convert_yuv420_scaled_to_rgba(&[128u8; 64], &odd_spec, 4, 4, &mut lut, &mut rgba));

        // NV21 swaps V/U relative to NV12: high V (first byte), low U (second byte) -> strong Red
        let stride = 8usize;
        let slice_h = 4usize;
        let mut nv21 = vec![81u8; stride * slice_h + stride * (slice_h / 2)];
        let uv_base = stride * slice_h;
        for y in 0..2 {
            for x in (0..stride).step_by(2) {
                nv21[uv_base + y * stride + x] = 240; // V
                nv21[uv_base + y * stride + x + 1] = 90; // U
            }
        }
        let spec_nv21 = YuvFrameSpec {
            crop_left: 0,
            crop_top: 0,
            crop_w: 8,
            crop_h: 4,
            stride,
            slice_height: slice_h,
            layout: YuvLayout::Nv21,
        };
        assert!(convert_yuv420_scaled_to_rgba(&nv21, &spec_nv21, 4, 2, &mut lut, &mut rgba));
        let px = &rgba[0..4];
        assert!(px[0] > 200 && px[1] < 40 && px[2] < 40 && px[3] == 255);
    }
}
