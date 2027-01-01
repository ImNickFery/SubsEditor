//! Pure Rust ultra-lightweight FFmpeg wrapper (`libffmpeg_bin.so` on Android,
//! bundled `ffmpeg` sidecar or `PATH` on Desktop) — zero unsafe FFI.

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::UNIX_EPOCH;
use sub_media::{VadSegment, WaveformMipmap, WaveformStreamBuilder, detect_vad_segments};

/// Embedded subtitle track discovered inside a video container (MKV / MP4 / etc.).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubtitleTrackInfo {
    /// 0-based subtitle stream index (`-map 0:s:<index>`).
    pub sub_index: usize,
    /// Short language code (e.g. `eng`, `fas`, `und`).
    pub language: String,
    /// Codec name (e.g. `subrip`, `ass`, `webvtt`).
    pub codec: String,
}

impl SubtitleTrackInfo {
    /// Returns `true` when this subtitle stream is text-based and convertible to `mov_text` / `srt`.
    pub fn is_text_codec(&self) -> bool {
        matches!(
            self.codec.to_ascii_lowercase().as_str(),
            "subrip" | "srt" | "ass" | "ssa" | "webvtt" | "mov_text" | "text" | "utf8"
        )
    }
}

/// Basic metadata returned by [`probe_video`].
#[derive(Debug, Clone, Default)]
pub struct VideoProbe {
    /// Container format name reported by FFmpeg (e.g. `matroska`, `mov,mp4`).
    pub container: String,
    /// Total duration in milliseconds.
    pub duration_ms: i64,
    /// Video frame width in pixels.
    pub width: u32,
    /// Video frame height in pixels.
    pub height: u32,
    /// Primary video stream codec name (e.g. `h264`, `hevc`, `vp9`).
    pub video_codec: String,
    /// Audio stream codec names (e.g. `["aac", "eac3"]`).
    pub audio_codecs: Vec<String>,
    /// File size on disk in bytes.
    pub file_size_bytes: u64,
    /// Embedded subtitle tracks inside the container.
    pub sub_tracks: Vec<SubtitleTrackInfo>,
}

impl VideoProbe {
    /// Formats a compact one-line technical summary for the UI.
    pub fn summary_label(&self) -> String {
        let mut parts = Vec::new();
        if !self.container.is_empty() {
            let fmt = if self.container.contains("matroska") {
                "MKV"
            } else if self.container.contains("mp4") {
                "MP4/MOV"
            } else if self.container.contains("mpegts") {
                "TS"
            } else if self.container.contains("avi") {
                "AVI"
            } else if self.container.contains("flv") {
                "FLV"
            } else {
                self.container.split(',').next().unwrap_or("")
            };
            if !fmt.is_empty() {
                parts.push(fmt.to_ascii_uppercase());
            }
        }
        if self.width > 0 && self.height > 0 {
            parts.push(format!("{}×{}", self.width, self.height));
        }
        if !self.video_codec.is_empty() {
            parts.push(self.video_codec.to_ascii_uppercase());
        }
        if let Some(ac) = self.audio_codecs.first() {
            if self.audio_codecs.len() > 1 {
                parts.push(format!("{} (+{})", ac.to_ascii_uppercase(), self.audio_codecs.len() - 1));
            } else {
                parts.push(ac.to_ascii_uppercase());
            }
        }
        if !self.sub_tracks.is_empty() {
            parts.push(format!("{} sub", self.sub_tracks.len()));
        }
        if self.duration_ms > 0 {
            let secs = (self.duration_ms / 1000) as u64;
            let h = secs / 3600;
            let m = (secs % 3600) / 60;
            let s = secs % 60;
            if h > 0 {
                parts.push(format!("{h:02}:{m:02}:{s:02}"));
            } else {
                parts.push(format!("{m:02}:{s:02}"));
            }
        }
        if self.file_size_bytes > 0 {
            parts.push(crate::file_io::fmt_size(self.file_size_bytes));
        }
        parts.join(" · ")
    }
}

/// Creates a [`Command`] configured to hide transient console windows on Windows
/// (`CREATE_NO_WINDOW = 0x0800_0000`) when spawning FFmpeg sidecars from the GUI.
pub(crate) fn ffmpeg_command<S: AsRef<std::ffi::OsStr>>(program: S) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(program);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Resolves the path to the bundled ultra-lightweight `ffmpeg` executable.
pub fn find_ffmpeg_path() -> Option<PathBuf> {
    #[cfg(target_os = "android")]
    if let Some(dir) = crate::updater_client::android_native_lib_dir() {
        let bundled = dir.join("libffmpeg_bin.so");
        if bundled.exists() {
            return Some(bundled);
        }
    }

    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        for name in ["ffmpeg", "ffmpeg.exe", "libffmpeg_bin.so"] {
            let p = dir.join(name);
            if p.exists() {
                return Some(p);
            }
        }
    }

    // Fallback to PATH if available
    let check = ffmpeg_command("ffmpeg")
        .arg("-version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if check.is_ok_and(|s| s.success()) {
        return Some(PathBuf::from("ffmpeg"));
    }
    None
}

/// Returns a short human-readable status describing the bundled FFmpeg engine.
pub fn ffmpeg_status_label() -> String {
    match find_ffmpeg_path() {
        Some(p) => {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("ffmpeg");
            format!("FFmpeg ready ({name})")
        }
        None => "FFmpeg binary not found (audio/video preview limited)".to_string(),
    }
}

fn parse_hms_ms(s: &str) -> Option<i64> {
    let mut parts = s.trim().split(':');
    let h: i64 = parts.next()?.trim().parse().ok()?;
    let m: i64 = parts.next()?.trim().parse().ok()?;
    let sec_part = parts.next()?.trim();
    let (sec_s, frac_s) = sec_part.split_once('.').unwrap_or((sec_part, "0"));
    let sec: i64 = sec_s.parse().ok()?;
    let mut ms: i64 = 0;
    let mut mult: i64 = 100;
    for ch in frac_s.chars().take(3) {
        let d = ch.to_digit(10)? as i64;
        ms += d * mult;
        mult /= 10;
    }
    let total_secs = h
        .checked_mul(3600)?
        .checked_add(m.checked_mul(60)?)?
        .checked_add(sec)?;
    total_secs.checked_mul(1000)?.checked_add(ms)
}

/// Probes duration, resolution, and embedded subtitle tracks using `ffmpeg -i` (supports local files & loopback HTTP URLs).
pub fn probe_video(video_path: &Path) -> Result<VideoProbe, String> {
    let ff = find_ffmpeg_path().ok_or_else(|| "FFmpeg not available".to_string())?;
    let path_str = video_path.to_string_lossy();
    let is_url = crate::online_stream::is_remote_url(&path_str);
    let mut cmd = ffmpeg_command(ff);
    cmd.arg("-hide_banner");
    if is_url {
        cmd.args([
            "-analyzeduration",
            "3000000",
            "-probesize",
            "5000000",
            "-rw_timeout",
            "15000000",
        ]);
    }
    let out = cmd
        .arg("-i")
        .arg(video_path)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("ffmpeg probe failed: {e}"))?;
    let stderr = String::from_utf8_lossy(&out.stderr);

    let mut container = String::new();
    let mut duration_ms = 0i64;
    let mut width = 1280u32;
    let mut height = 720u32;
    let mut got_primary_dims = false;
    let mut video_codec = String::new();
    let mut audio_codecs = Vec::new();
    let mut sub_tracks = Vec::new();
    let mut sub_idx = 0usize;

    for line in stderr.lines() {
        let trim = line.trim();
        if let Some(rest) = trim.strip_prefix("Input #0, ")
            && let Some(fmt_part) = rest.split(", from ").next()
        {
            container = fmt_part.trim().to_string();
        }
        if let Some(rest) = trim.strip_prefix("Duration: ")
            && let Some(ts) = rest.split(',').next()
            && let Some(ms) = parse_hms_ms(ts)
        {
            duration_ms = ms;
        }
        if !trim.starts_with("Stream #") {
            continue;
        }
        if trim.contains("Video:") {
            // Skip embedded cover-art / poster thumbnails so primary video codec & size stay intact
            if trim.contains("(attached pic)") {
                continue;
            }
            if video_codec.is_empty()
                && let Some(after) = trim.split("Video:").nth(1)
                && let Some(codec) = after.split([',', ' ', '(']).find(|t| !t.is_empty())
            {
                video_codec = codec.to_string();
            }
            if !got_primary_dims {
                for token in trim.split([',', ' ']) {
                    if let Some((w_s, h_s)) = token.split_once('x')
                        && let (Ok(w), Ok(h)) = (w_s.parse::<u32>(), h_s.parse::<u32>())
                        && w >= 160
                        && h >= 90
                    {
                        width = w;
                        height = h;
                        got_primary_dims = true;
                        break;
                    }
                }
            }
        }
        if trim.contains("Audio:")
            && let Some(after) = trim.split("Audio:").nth(1)
            && let Some(codec) = after.split([',', ' ', '(']).find(|t| !t.is_empty())
        {
            audio_codecs.push(codec.to_string());
        }
        if trim.contains("Subtitle:") {
            let lang = trim
                .split('(')
                .nth(1)
                .and_then(|s| s.split(')').next())
                .unwrap_or("und")
                .to_string();
            let codec = trim
                .split("Subtitle:")
                .nth(1)
                .and_then(|s| s.split([',', ' ', '(']).find(|t| !t.is_empty()))
                .unwrap_or("sub")
                .to_string();
            sub_tracks.push(SubtitleTrackInfo {
                sub_index: sub_idx,
                language: lang,
                codec,
            });
            sub_idx += 1;
        }
    }

    if container.is_empty() && video_codec.is_empty() && audio_codecs.is_empty() {
        return Err("No playable media streams detected".to_string());
    }

    let file_size_bytes = if is_url {
        0
    } else {
        std::fs::metadata(video_path).map(|m| m.len()).unwrap_or(0)
    };

    Ok(VideoProbe {
        container,
        duration_ms,
        width,
        height,
        video_codec,
        audio_codecs,
        file_size_bytes,
        sub_tracks,
    })
}

/// Send-safe raw RGBA pixel frame decoded by FFmpeg on a background thread.
#[derive(Debug, Clone)]
pub struct RawRgbaFrame {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Tightly packed RGBA8 pixel bytes (`width * height * 4`).
    pub pixels: Vec<u8>,
}

/// Decodes a single exact RGBA video frame at `timestamp_ms` directly into `Send`-safe bytes.
pub fn extract_frame_rgba_raw(
    video_path: &Path,
    timestamp_ms: i64,
    target_w: u32,
    src_w: u32,
    src_h: u32,
) -> Result<RawRgbaFrame, String> {
    let ff = find_ffmpeg_path().ok_or_else(|| "FFmpeg not available".to_string())?;
    let w = (target_w / 2) * 2;
    let h = if src_w > 0 && src_h > 0 {
        (((w as f64 * src_h as f64) / src_w as f64) as u32 / 2 * 2).max(2)
    } else {
        (w * 9 / 16 / 2) * 2
    };
    let secs = (timestamp_ms.max(0) as f64) / 1000.0;
    let vf = format!("scale={w}:{h}:flags=bilinear");
    let path_str = video_path.to_string_lossy();
    let is_url = crate::online_stream::is_remote_url(&path_str);

    let mut cmd = ffmpeg_command(ff);
    cmd.args([
        "-nostdin",
        "-hide_banner",
        "-loglevel",
        "error",
        "-threads",
        "2",
    ]);
    if is_url {
        cmd.args([
            "-analyzeduration",
            "3000000",
            "-probesize",
            "5000000",
            "-rw_timeout",
            "15000000",
        ]);
    }
    let out = cmd
        .args(["-ss", &format!("{secs:.3}"), "-i"])
        .arg(video_path)
        .args([
            "-an",
            "-sn",
            "-frames:v",
            "1",
            "-vf",
            &vf,
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "pipe:1",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .map_err(|e| format!("frame grab failed: {e}"))?;

    let expected = (w * h * 4) as usize;
    if out.stdout.len() < expected {
        return Err("empty frame output".to_string());
    }
    Ok(RawRgbaFrame {
        width: w,
        height: h,
        pixels: out.stdout[..expected].to_vec(),
    })
}

type FrameDeliverFn = Box<dyn FnOnce(RawRgbaFrame) + Send + 'static>;

struct PendingFrameRequest {
    seq: u64,
    path: PathBuf,
    ts_ms: i64,
    target_w: u32,
    src_w: u32,
    src_h: u32,
    on_frame: FrameDeliverFn,
}

/// Single-worker latest-wins coalescing still-frame decoder.
///
/// Prevents FFmpeg process storms during rapid nudging/scrubbing and drops stale
/// or superseded frames so an older seek can never overwrite a newer timestamp
/// or active continuous playback.
pub struct FrameFetcher {
    slot: Arc<(Mutex<Option<PendingFrameRequest>>, Condvar)>,
    latest_seq: Arc<AtomicU64>,
    playing_guard: Arc<AtomicBool>,
}

impl FrameFetcher {
    /// Spawns the dedicated background still-frame worker thread.
    pub fn new() -> Self {
        let slot: Arc<(Mutex<Option<PendingFrameRequest>>, Condvar)> =
            Arc::new((Mutex::new(None), Condvar::new()));
        let latest_seq = Arc::new(AtomicU64::new(0));
        let playing_guard = Arc::new(AtomicBool::new(false));

        let slot_bg = Arc::clone(&slot);
        let seq_bg = Arc::clone(&latest_seq);
        let play_bg = Arc::clone(&playing_guard);
        std::thread::spawn(move || {
            let (lock, cvar) = &*slot_bg;
            loop {
                let req = {
                    let Ok(mut guard) = lock.lock() else {
                        return;
                    };
                    while guard.is_none() {
                        match cvar.wait(guard) {
                            Ok(g) => guard = g,
                            Err(_) => return,
                        }
                    }
                    guard.take()
                };
                let Some(req) = req else {
                    continue;
                };
                // Skip immediately if already superseded or continuous playback started
                if req.seq != seq_bg.load(Ordering::SeqCst) || play_bg.load(Ordering::SeqCst) {
                    continue;
                }
                if let Ok(raw) = extract_frame_rgba_raw(
                    &req.path,
                    req.ts_ms,
                    req.target_w,
                    req.src_w,
                    req.src_h,
                ) && req.seq == seq_bg.load(Ordering::SeqCst)
                    && !play_bg.load(Ordering::SeqCst)
                {
                    (req.on_frame)(raw);
                }
            }
        });

        Self {
            slot,
            latest_seq,
            playing_guard,
        }
    }

    /// Marks whether continuous playback is active (suppressing stale still-frame deliveries).
    pub fn set_playing(&self, playing: bool) {
        self.playing_guard.store(playing, Ordering::SeqCst);
        if playing {
            self.latest_seq.fetch_add(1, Ordering::SeqCst);
            if let Ok(mut g) = self.slot.0.lock() {
                *g = None;
            }
        }
    }

    /// Enqueues a frame decode for `ts_ms`, automatically coalescing any older pending request.
    pub fn request(
        &self,
        path: PathBuf,
        ts_ms: i64,
        target_w: u32,
        src_w: u32,
        src_h: u32,
        on_frame: impl FnOnce(RawRgbaFrame) + Send + 'static,
    ) {
        let seq = self.latest_seq.fetch_add(1, Ordering::SeqCst) + 1;
        let (lock, cvar) = &*self.slot;
        if let Ok(mut guard) = lock.lock() {
            *guard = Some(PendingFrameRequest {
                seq,
                path,
                ts_ms,
                target_w,
                src_w,
                src_h,
                on_frame: Box::new(on_frame),
            });
            cvar.notify_one();
        }
    }
}

/// Converts a [`RawRgbaFrame`] into a Slint [`Image`] on the UI thread via a single fast memcpy.
pub fn raw_frame_to_image(frame: &RawRgbaFrame) -> Image {
    let expected = (frame.width as usize) * (frame.height as usize) * 4;
    if frame.pixels.len() >= expected {
        let buf = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
            &frame.pixels[..expected],
            frame.width,
            frame.height,
        );
        return Image::from_rgba8(buf);
    }
    let buf = SharedPixelBuffer::<Rgba8Pixel>::new(frame.width, frame.height);
    Image::from_rgba8(buf)
}

fn waveform_cache_file_path(video_path: &Path, cache_dir: &Path) -> PathBuf {
    let meta = std::fs::metadata(video_path).ok();
    let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
    let mtime = meta
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let key = format!("{}|{}|{}", video_path.to_string_lossy(), size, mtime);
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in key.as_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    cache_dir.join(format!("wf_{hash:016x}.swfm"))
}

static WF_TMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Extracts (or loads from binary `SWFM` disk cache) full-length mono 8kHz PCM into a
/// 6-level 250Hz (`4ms` bin) signed `WaveformMipmap` + VAD segments using O(1) streaming RAM.
pub fn extract_or_load_audio_waveform(
    video_path: &Path,
    cache_dir: &Path,
    cancel_gen: &AtomicU64,
    my_gen: u64,
) -> Result<(WaveformMipmap, Vec<VadSegment>, bool), String> {
    let cache_path = waveform_cache_file_path(video_path, cache_dir);
    if let Ok(bytes) = std::fs::read(&cache_path)
        && let Some(mipmap) = WaveformMipmap::decode_swfm(&bytes)
    {
        if cancel_gen.load(Ordering::SeqCst) != my_gen {
            return Err("cancelled".to_string());
        }
        let vad = detect_vad_segments(&mipmap, 200, 180);
        return Ok((mipmap, vad, true));
    }

    let ff = find_ffmpeg_path().ok_or_else(|| "FFmpeg not available".to_string())?;
    // `-ss 0` normalizes container start_time to 0 (matching playback seeking) while
    // `aresample=async=1000:first_pts=0` pads leading audio track offsets & fills packet gaps
    // so every 8 kHz waveform sample locks to its exact container timestamp.
    let mut child = ffmpeg_command(ff)
        .args(["-nostdin", "-hide_banner", "-loglevel", "error", "-ss", "0", "-i"])
        .arg(video_path)
        .args([
            "-t",
            "14400",
            "-vn",
            "-sn",
            "-dn",
            "-af",
            "aresample=async=1000:first_pts=0",
            "-ac",
            "1",
            "-ar",
            "8000",
            "-f",
            "s16le",
            "pipe:1",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("audio extract spawn failed: {e}"))?;

    let mut builder = WaveformStreamBuilder::new(8000, 4);
    let mut buf = [0u8; 64 * 1024];
    let mut cancelled = false;
    let mut read_failed = false;
    if let Some(mut stdout) = child.stdout.take() {
        loop {
            if cancel_gen.load(Ordering::SeqCst) != my_gen {
                cancelled = true;
                let _ = child.kill();
                break;
            }
            match stdout.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => builder.push_s16le_bytes(&buf[..n]),
                Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => {
                    read_failed = true;
                    let _ = child.kill();
                    break;
                }
            }
        }
    }
    let status = child.wait();
    if cancelled || cancel_gen.load(Ordering::SeqCst) != my_gen {
        return Err("cancelled".to_string());
    }
    if read_failed || !status.is_ok_and(|s| s.success()) {
        return Err("audio waveform extraction failed".to_string());
    }
    if builder.total_samples() < 200 {
        return Err("no decodable audio stream".to_string());
    }

    let mipmap = builder.finish();
    let vad = detect_vad_segments(&mipmap, 200, 180);

    // Persist compact SWFM binary cache atomically using a unique temp filename
    let encoded = mipmap.encode_swfm();
    let seq = WF_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = cache_path.with_extension(format!("swfm.tmp.{}.{seq}", std::process::id()));
    if std::fs::write(&tmp, &encoded).is_ok() {
        if std::fs::rename(&tmp, &cache_path).is_err() {
            let _ = std::fs::write(&cache_path, &encoded);
            let _ = std::fs::remove_file(&tmp);
        }
    } else {
        let _ = std::fs::write(&cache_path, &encoded);
    }

    Ok((mipmap, vad, false))
}

/// Extracts a sliding-window 250Hz (`4ms` bin) signed `WaveformMipmap` + VAD segments for
/// an online video stream (`start_ms .. start_ms + duration_ms`) with zero disk writes.
///
/// Returned `VadSegment` timestamps are already shifted by `+start_ms` so callers can feed
/// them directly into timeline rendering and magnetic snapping.
pub fn extract_audio_waveform_window(
    video_path: &Path,
    start_ms: i64,
    duration_ms: i64,
    cancel_gen: &AtomicU64,
    my_gen: u64,
) -> Result<(WaveformMipmap, Vec<VadSegment>), String> {
    let ff = find_ffmpeg_path().ok_or_else(|| "FFmpeg not available".to_string())?;
    let ss_secs = (start_ms.max(0) as f64) / 1000.0;
    let dur_secs = (duration_ms.clamp(1_000, 120_000) as f64) / 1000.0;
    let mut child = ffmpeg_command(ff)
        .args([
            "-nostdin",
            "-hide_banner",
            "-loglevel",
            "error",
            "-analyzeduration",
            "2000000",
            "-probesize",
            "3000000",
            "-rw_timeout",
            "15000000",
            "-ss",
            &format!("{ss_secs:.3}"),
            "-i",
        ])
        .arg(video_path)
        .args([
            "-t",
            &format!("{dur_secs:.3}"),
            "-vn",
            "-sn",
            "-dn",
            "-af",
            "aresample=async=1000:first_pts=0",
            "-ac",
            "1",
            "-ar",
            "8000",
            "-f",
            "s16le",
            "pipe:1",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("online window extract spawn failed: {e}"))?;

    let mut builder = WaveformStreamBuilder::new(8000, 4);
    let mut buf = [0u8; 32 * 1024];
    let mut cancelled = false;
    let mut read_failed = false;
    if let Some(mut stdout) = child.stdout.take() {
        loop {
            if cancel_gen.load(Ordering::SeqCst) != my_gen {
                cancelled = true;
                let _ = child.kill();
                break;
            }
            match stdout.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => builder.push_s16le_bytes(&buf[..n]),
                Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => {
                    read_failed = true;
                    let _ = child.kill();
                    break;
                }
            }
        }
    }
    let status = child.wait();
    if cancelled || cancel_gen.load(Ordering::SeqCst) != my_gen {
        return Err("cancelled".to_string());
    }
    if read_failed || !status.is_ok_and(|s| s.success()) {
        return Err("online audio window extraction failed".to_string());
    }
    if builder.total_samples() < 200 {
        return Err("no decodable audio in window".to_string());
    }

    let mipmap = builder.finish();
    let offset = start_ms.max(0);
    let vad = detect_vad_segments(&mipmap, 200, 180)
        .into_iter()
        .map(|mut seg| {
            seg.start = subcore::time::Timestamp::from_millis(seg.start.as_millis_rounded() + offset);
            seg.end = subcore::time::Timestamp::from_millis(seg.end.as_millis_rounded() + offset);
            seg
        })
        .collect();
    Ok((mipmap, vad))
}

/// Extracts an embedded subtitle stream (`-map 0:s:<sub_idx>`) as UTF-8 SRT text.
pub fn extract_embedded_subtitle(video_path: &Path, sub_idx: usize) -> Result<Vec<u8>, String> {
    let ff = find_ffmpeg_path().ok_or_else(|| "FFmpeg not available".to_string())?;
    let map = format!("0:s:{sub_idx}");
    let out = ffmpeg_command(ff)
        .args(["-hide_banner", "-loglevel", "error", "-i"])
        .arg(video_path)
        .args(["-map", &map, "-f", "srt", "pipe:1"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("subtitle extract failed: {e}"))?;
    if out.stdout.is_empty() {
        return Err("embedded subtitle track is empty".to_string());
    }
    Ok(out.stdout)
}
