//! Pure Rust hybrid Hardware (`Android NDK AMediaCodec`) + FFmpeg synchronized Video + Audio engine:
//! - **Android Hardware VPU First:** On Android, decodes H.264/HEVC/VP8/VP9/AV1/MPEG-4 directly on
//!   the device's hardware video silicon via `libmediandk.so` (`AMediaExtractor` + `AMediaCodec`)
//!   with 1-pass scaled BT.709/BT.601 YUV420→RGBA conversion into a zero-allocation buffer pool.
//! - **Automatic FFmpeg Fallback:** Transparently falls back to optimized `-O3` FFmpeg on Desktop
//!   or for rotated/10-bit/exotic formats without breaking the pre-roll sync barrier.
//! - **Audio-Master Hardware Clock (Android):** Tracks exact speaker/headphone presentation time
//!   via `AudioTrack.getTimestamp(AudioTimestamp)` (automatically compensating AudioFlinger, HAL,
//!   and Bluetooth latency) with `getPlaybackHeadPosition()` fallback and bounded 60 Hz interpolation.
//! - **2-Thread Pre-Roll Sync Barrier:** Video Frame 0 and Audio Chunk 0 decode into RAM before
//!   audio playback starts, eliminating the 300–900 ms startup A/V skew on H.264/HEVC keyframe seeks.

use crate::media_engine::{RawRgbaFrame, ffmpeg_command, find_ffmpeg_path};
use std::io::Read;
use std::path::PathBuf;
use std::process::Child;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use sub_app_core::PlaybackQuality;

/// Active video decode backend indicator: not yet started.
pub(crate) const BACKEND_IDLE: u8 = 0;
/// Active video decode backend indicator: Android NDK `AMediaCodec` hardware decoder.
pub(crate) const BACKEND_HW_MEDIACODEC: u8 = 1;
/// Active video decode backend indicator: bundled FFmpeg software decoder.
pub(crate) const BACKEND_SW_FFMPEG: u8 = 2;

#[cfg(target_os = "android")]
type TrackSlot = Arc<Mutex<Option<(u64, jni::refs::Global<jni::objects::JObject<'static>>)>>>;

type ChildSlot = Arc<Mutex<Option<(u64, Child)>>>;

pub(crate) type SharedSyncGate = Arc<(Mutex<SyncGate>, Condvar)>;

/// Zero-allocation recycled RGBA frame buffer pool shared between decode thread and UI thread.
pub(crate) struct FrameBufferPool {
    buffers: Mutex<Vec<Vec<u8>>>,
}

impl FrameBufferPool {
    pub(crate) fn new() -> Self {
        Self {
            buffers: Mutex::new(Vec::with_capacity(2)),
        }
    }

    pub(crate) fn take(&self, byte_len: usize) -> Vec<u8> {
        if let Ok(mut guard) = self.buffers.lock()
            && let Some(mut buf) = guard.pop()
        {
            if buf.len() != byte_len {
                buf.resize(byte_len, 255);
            }
            return buf;
        }
        vec![255u8; byte_len]
    }

    pub(crate) fn recycle(&self, buf: Vec<u8>) {
        if buf.capacity() == 0 {
            return;
        }
        if let Ok(mut guard) = self.buffers.lock()
            && guard.len() < 2
        {
            guard.push(buf);
        }
    }
}

/// Pre-roll synchronization gate ensuring Video Frame 0 and Audio Chunk 0 are both decoded
/// before playback starts (prevents audio from jumping 300–900 ms ahead during keyframe seek).
pub(crate) struct SyncGate {
    video_ready: bool,
    audio_ready: bool,
    aborted: bool,
}

impl SyncGate {
    fn new(has_audio_thread: bool) -> Self {
        Self {
            video_ready: false,
            audio_ready: !has_audio_thread,
            aborted: false,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct ClockState {
    /// Last authoritative media timestamp (ms since `start_ms`).
    anchor_media_ms: f64,
    /// Wall-clock instant when `anchor_media_ms` was sampled.
    anchor_instant: Instant,
    /// Monotonic floor so the waveform playhead never jitters backward.
    last_reported_ms: f64,
    /// `true` once audio hardware starts presenting (or video-only fallback engages).
    active: bool,
    /// `true` when playing without an Android hardware audio clock (Desktop or silent video).
    video_only: bool,
}

impl Default for ClockState {
    fn default() -> Self {
        Self {
            anchor_media_ms: 0.0,
            anchor_instant: Instant::now(),
            last_reported_ms: 0.0,
            active: false,
            video_only: false,
        }
    }
}

/// Builds a pitch-preserving FFmpeg audio filter chain locked to `-ss <ss>` for `0.5x..=5.0x`.
///
/// Always keeps every `atempo` stage inside `[0.5, 2.0]` (compatible across FFmpeg versions)
/// so voice pitch stays completely natural even at `3x`, `4x`, and `5x`.
pub(crate) fn build_atempo_filter_chain(speed: f32) -> String {
    let mut rem = speed.clamp(0.5, 5.0) as f64;
    let mut stages = vec!["aresample=async=1000:first_pts=0".to_string()];
    if (rem - 1.0).abs() <= 0.005 {
        return stages.remove(0);
    }
    while rem > 2.0001 {
        stages.push("atempo=2.0".to_string());
        rem /= 2.0;
    }
    while rem < 0.4999 {
        stages.push("atempo=0.5".to_string());
        rem /= 0.5;
    }
    stages.push(format!("atempo={rem:.4}"));
    stages.join(",")
}

/// Shared Audio-Master media clock (interpolated smoothly at 60 Hz, bounded against runaway drift).
pub(crate) struct MediaClock {
    inner: Mutex<ClockState>,
}

impl MediaClock {
    fn new() -> Self {
        Self {
            inner: Mutex::new(ClockState::default()),
        }
    }

    fn reset(&self) {
        if let Ok(mut g) = self.inner.lock() {
            *g = ClockState::default();
        }
    }

    /// Switches to wall-clock master when no audio stream is present (or on Desktop).
    pub(crate) fn activate_video_only(&self) {
        if let Ok(mut g) = self.inner.lock()
            && !g.active
        {
            g.active = true;
            g.video_only = true;
            g.anchor_media_ms = 0.0;
            g.anchor_instant = Instant::now();
            g.last_reported_ms = 0.0;
        }
    }

    /// Seamlessly transitions an active Audio-Master clock to wall-clock progression when the
    /// audio track finishes early (EOF) or errors out before video reaches EOF.
    pub(crate) fn transition_to_video_only(&self) {
        if let Ok(mut g) = self.inner.lock() {
            g.anchor_media_ms = g.last_reported_ms.max(g.anchor_media_ms);
            g.anchor_instant = Instant::now();
            g.active = true;
            g.video_only = true;
        }
    }

    /// Publishes an authoritative hardware audio presentation timestamp (in media ms).
    fn update_audio_anchor(&self, media_ms: f64) {
        if let Ok(mut g) = self.inner.lock() {
            let clamped = media_ms.max(0.0);
            g.active = true;
            g.video_only = false;
            // Always anchor strictly to hardware audio (never ratchet anchor upward from
            // extrapolated guesses; `last_reported_ms` remains the display monotonic floor).
            g.anchor_media_ms = clamped;
            g.anchor_instant = Instant::now();
            if clamped > g.last_reported_ms {
                g.last_reported_ms = clamped;
            }
        }
    }

    #[cfg(target_os = "android")]
    fn is_active(&self) -> bool {
        self.inner.lock().map(|g| g.active).unwrap_or(false)
    }

    /// Returns elapsed media time in milliseconds since `start_ms`.
    ///
    /// Stays at `0` while pre-rolling / priming the audio hardware, then glides smoothly at 60 Hz
    /// tightly bounded to the latest hardware audio anchor (never runs away during CPU/IO hiccups).
    pub(crate) fn media_elapsed_ms(&self, speed: f32) -> i64 {
        let Ok(mut g) = self.inner.lock() else {
            return 0;
        };
        if !g.active {
            return 0;
        }
        let spd = speed.clamp(0.5, 5.0) as f64;
        let wall_delta_ms = g.anchor_instant.elapsed().as_secs_f64() * 1000.0 * spd;
        let est = if g.video_only {
            g.anchor_media_ms + wall_delta_ms
        } else {
            // Bound extrapolation to at most +85 ms past the last hardware audio sample
            // so waveform & video immediately hold steady if audio ever stalls/buffers.
            g.anchor_media_ms + wall_delta_ms.min(85.0 * spd)
        };
        if est > g.last_reported_ms {
            g.last_reported_ms = est;
        }
        g.last_reported_ms.round() as i64
    }
}

/// Manages synchronized continuous background audio + video streaming with instant teardown.
pub struct PlaybackEngine {
    generation: Arc<AtomicU64>,
    clock: Mutex<Arc<MediaClock>>,
    active_gate: Mutex<Option<SharedSyncGate>>,
    audio_child: ChildSlot,
    video_child: ChildSlot,
    latest_frame: Arc<Mutex<Option<RawRgbaFrame>>>,
    frame_pool: Arc<FrameBufferPool>,
    active_backend: Arc<AtomicU8>,
    volume_pct: Arc<AtomicU32>,
    muted: Arc<AtomicBool>,
    #[cfg(target_os = "android")]
    active_audio_track: TrackSlot,
}

impl PlaybackEngine {
    pub fn new() -> Self {
        Self {
            generation: Arc::new(AtomicU64::new(0)),
            clock: Mutex::new(Arc::new(MediaClock::new())),
            active_gate: Mutex::new(None),
            audio_child: Arc::new(Mutex::new(None)),
            video_child: Arc::new(Mutex::new(None)),
            latest_frame: Arc::new(Mutex::new(None)),
            frame_pool: Arc::new(FrameBufferPool::new()),
            active_backend: Arc::new(AtomicU8::new(BACKEND_IDLE)),
            volume_pct: Arc::new(AtomicU32::new(100)),
            muted: Arc::new(AtomicBool::new(false)),
            #[cfg(target_os = "android")]
            active_audio_track: Arc::new(Mutex::new(None)),
        }
    }

    /// Sets playback volume (`0..=100` percent) immediately for desktop audio streams.
    pub fn set_volume_pct(&self, pct: u32) {
        self.volume_pct.store(pct.min(100), Ordering::Relaxed);
    }

    /// Toggles desktop audio mute state and returns the new muted status.
    pub fn toggle_mute(&self) -> bool {
        let next = !self.muted.load(Ordering::Relaxed);
        self.muted.store(next, Ordering::Relaxed);
        next
    }

    /// Returns whether audio output is currently muted.
    pub fn is_muted(&self) -> bool {
        self.muted.load(Ordering::Relaxed)
    }

    /// Returns current playback volume percent (`0..=100`).
    pub fn volume_pct(&self) -> u32 {
        self.volume_pct.load(Ordering::Relaxed)
    }

    /// Stops any active playback streams immediately (including waking sync barrier & flushing `AudioTrack`).
    pub fn stop(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut gate_slot) = self.active_gate.lock()
            && let Some(gate) = gate_slot.take()
        {
            if let Ok(mut g) = gate.0.lock() {
                g.aborted = true;
            }
            gate.1.notify_all();
        }
        // Swap to a fresh MediaClock instance so stale threads from prior generations can never
        // update or poison a future playback run.
        if let Ok(mut clk) = self.clock.lock() {
            clk.reset();
            *clk = Arc::new(MediaClock::new());
        }
        #[cfg(target_os = "android")]
        flush_active_audio_track(&self.active_audio_track);
        kill_child_slot(&self.audio_child);
        kill_child_slot(&self.video_child);
        if let Ok(mut f) = self.latest_frame.lock()
            && let Some(old) = f.take()
        {
            self.frame_pool.recycle(old.pixels);
        }
    }

    /// Returns elapsed media time in milliseconds since `start_ms` locked to hardware audio presentation.
    pub fn media_elapsed_ms(&self, speed: f32) -> i64 {
        let clk = self.clock.lock().ok().map(|g| Arc::clone(&g));
        clk.map(|c| c.media_elapsed_ms(speed)).unwrap_or(0)
    }

    /// Takes the most recently decoded video frame (if a new one arrived since last tick).
    pub fn take_latest_frame(&self) -> Option<RawRgbaFrame> {
        self.latest_frame.lock().ok().and_then(|mut g| g.take())
    }

    /// Returns a consumed RGBA frame pixel buffer back into the zero-allocation pool.
    pub fn recycle_frame_buffer(&self, pixels: Vec<u8>) {
        self.frame_pool.recycle(pixels);
    }

    /// Returns a short localized label identifying the active or last-used video decoder backend.
    pub fn backend_label(&self, is_persian: bool) -> &'static str {
        match self.active_backend.load(Ordering::Relaxed) {
            BACKEND_HW_MEDIACODEC => {
                if is_persian {
                    "MediaCodec (سخت‌افزاری)"
                } else {
                    "MediaCodec (Hardware)"
                }
            }
            BACKEND_SW_FFMPEG => {
                if cfg!(target_os = "windows") {
                    if is_persian {
                        "FFmpeg + WASAPI (ویندوز)"
                    } else {
                        "FFmpeg + WASAPI"
                    }
                } else if is_persian {
                    "FFmpeg (نرم‌افزاری)"
                } else {
                    "FFmpeg (Software)"
                }
            }
            _ => {
                if cfg!(target_os = "android") {
                    if is_persian {
                        "آماده · MediaCodec + FFmpeg"
                    } else {
                        "Ready · MediaCodec + FFmpeg"
                    }
                } else if cfg!(target_os = "windows") {
                    if is_persian {
                        "آماده · FFmpeg + WASAPI"
                    } else {
                        "Ready · FFmpeg + WASAPI"
                    }
                } else if is_persian {
                    "آماده · FFmpeg + Audio"
                } else {
                    "Ready · FFmpeg + Audio"
                }
            }
        }
    }

    /// Starts synchronized continuous video + audio streaming from `start_ms` at `speed` (`0.5..=5.0`).
    pub fn start(
        &self,
        video_path: PathBuf,
        start_ms: i64,
        src_w: u32,
        src_h: u32,
        speed: f32,
        quality: PlaybackQuality,
    ) {
        self.stop();
        let ffmpeg = find_ffmpeg_path();
        if !cfg!(target_os = "android") && ffmpeg.is_none() {
            return;
        }
        let my_gen = self.generation.load(Ordering::SeqCst);
        let speed = speed.clamp(0.5, 5.0);
        let max_width = quality.max_playback_width();
        let target_fps = quality.target_fps();
        let ss = format!("{:.3}", (start_ms.max(0) as f64) / 1000.0);

        let run_clock = Arc::new(MediaClock::new());
        if let Ok(mut clk_slot) = self.clock.lock() {
            *clk_slot = Arc::clone(&run_clock);
        }

        let has_audio_thread = ffmpeg.is_some();
        let gate = Arc::new((Mutex::new(SyncGate::new(has_audio_thread)), Condvar::new()));
        if let Ok(mut slot) = self.active_gate.lock() {
            *slot = Some(Arc::clone(&gate));
        }

        // 1. Spawn Video Stream Thread (Android NDK Hardware MediaCodec first, automatic FFmpeg fallback)
        {
            let gen_counter = Arc::clone(&self.generation);
            let clock = Arc::clone(&run_clock);
            let gate_v = Arc::clone(&gate);
            let v_slot = Arc::clone(&self.video_child);
            let frame_slot = Arc::clone(&self.latest_frame);
            let pool = Arc::clone(&self.frame_pool);
            let backend = Arc::clone(&self.active_backend);
            let ff = ffmpeg.clone();
            let vp = video_path.clone();
            let ss_v = ss.clone();
            std::thread::spawn(move || {
                run_video_stream(
                    ff,
                    vp,
                    start_ms,
                    ss_v,
                    src_w,
                    src_h,
                    max_width,
                    target_fps,
                    speed,
                    my_gen,
                    gen_counter,
                    clock,
                    gate_v,
                    v_slot,
                    frame_slot,
                    pool,
                    backend,
                );
            });
        }

        // 2. Spawn Audio Stream Thread (Android AudioTrack OR Desktop WASAPI/CoreAudio/ALSA via cpal)
        #[cfg(target_os = "android")]
        if let Some(ffmpeg_audio) = ffmpeg {
            let gen_counter = Arc::clone(&self.generation);
            let clock = Arc::clone(&run_clock);
            let gate_a = Arc::clone(&gate);
            let a_slot = Arc::clone(&self.audio_child);
            let track_slot = Arc::clone(&self.active_audio_track);
            std::thread::spawn(move || {
                run_android_audio_stream(
                    ffmpeg_audio,
                    video_path,
                    ss,
                    speed,
                    my_gen,
                    gen_counter,
                    clock,
                    gate_a,
                    a_slot,
                    track_slot,
                );
            });
        }

        #[cfg(not(target_os = "android"))]
        if let Some(ffmpeg_audio) = ffmpeg {
            let gen_counter = Arc::clone(&self.generation);
            let clock = Arc::clone(&run_clock);
            let gate_a = Arc::clone(&gate);
            let a_slot = Arc::clone(&self.audio_child);
            let vol = Arc::clone(&self.volume_pct);
            let mut_flag = Arc::clone(&self.muted);
            std::thread::spawn(move || {
                run_desktop_audio_stream(
                    ffmpeg_audio,
                    video_path,
                    ss,
                    speed,
                    my_gen,
                    gen_counter,
                    clock,
                    gate_a,
                    a_slot,
                    vol,
                    mut_flag,
                );
            });
        }
    }
}

impl Drop for PlaybackEngine {
    fn drop(&mut self) {
        self.stop();
    }
}

pub(crate) fn signal_video_ready_and_wait(
    gate: &SharedSyncGate,
    timeout: Duration,
) -> bool {
    let (lock, cvar) = &**gate;
    let Ok(mut g) = lock.lock() else {
        return false;
    };
    g.video_ready = true;
    cvar.notify_all();
    let deadline = Instant::now() + timeout;
    while !g.audio_ready && !g.aborted {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        match cvar.wait_timeout(g, deadline - now) {
            Ok((next, _)) => g = next,
            Err(_) => return false,
        }
    }
    !g.aborted
}

fn signal_audio_ready_and_wait(
    gate: &SharedSyncGate,
    timeout: Duration,
) -> bool {
    let (lock, cvar) = &**gate;
    let Ok(mut g) = lock.lock() else {
        return false;
    };
    g.audio_ready = true;
    cvar.notify_all();
    let deadline = Instant::now() + timeout;
    while !g.video_ready && !g.aborted {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        match cvar.wait_timeout(g, deadline - now) {
            Ok((next, _)) => g = next,
            Err(_) => return false,
        }
    }
    !g.aborted
}

fn kill_child_slot(slot: &ChildSlot) {
    if let Ok(mut guard) = slot.lock()
        && let Some((_, mut child)) = guard.take()
    {
        let _ = child.kill();
        let _ = child.wait();
    }
}

fn kill_child_if_gen(slot: &ChildSlot, my_gen: u64) {
    if let Ok(mut guard) = slot.lock()
        && guard.as_ref().is_some_and(|(g, _)| *g == my_gen)
        && let Some((_, mut child)) = guard.take()
    {
        let _ = child.kill();
        let _ = child.wait();
    }
}

#[cfg(target_os = "android")]
fn flush_active_audio_track(track_slot: &TrackSlot) {
    use jni::{jni_sig, jni_str};

    let Some(vm) = crate::updater_client::android_java_vm() else {
        return;
    };
    let Ok(guard) = track_slot.lock() else {
        return;
    };
    let Some((_, ref global_track)) = *guard else {
        return;
    };
    let obj = global_track.as_obj();
    let _ = vm.attach_current_thread(|env| -> jni::errors::Result<()> {
        let _ = env.call_method(obj, jni_str!("pause"), jni_sig!("()V"), &[]);
        env.exception_clear();
        let _ = env.call_method(obj, jni_str!("flush"), jni_sig!("()V"), &[]);
        env.exception_clear();
        Ok(())
    });
}

#[allow(clippy::too_many_arguments)]
fn run_video_stream(
    ffmpeg: Option<PathBuf>,
    video_path: PathBuf,
    start_ms: i64,
    ss: String,
    src_w: u32,
    src_h: u32,
    max_width: u32,
    target_fps: u64,
    speed: f32,
    my_gen: u64,
    gen_counter: Arc<AtomicU64>,
    clock: Arc<MediaClock>,
    gate: SharedSyncGate,
    v_slot: ChildSlot,
    frame_slot: Arc<Mutex<Option<RawRgbaFrame>>>,
    pool: Arc<FrameBufferPool>,
    active_backend: Arc<AtomicU8>,
) {
    if gen_counter.load(Ordering::SeqCst) != my_gen {
        return;
    }

    // 1. Android Hardware-First Path: NDK AMediaExtractor + AMediaCodec (zero child FFmpeg video process)
    #[cfg(target_os = "android")]
    {
        let outcome = crate::android_hw_video::run_android_hw_video_stream(
            &video_path,
            start_ms,
            max_width,
            target_fps,
            speed,
            my_gen,
            &gen_counter,
            &clock,
            &gate,
            &frame_slot,
            &pool,
            &active_backend,
        );
        if outcome == crate::android_hw_video::HwVideoOutcome::Completed
            || gen_counter.load(Ordering::SeqCst) != my_gen
        {
            return;
        }
    }
    #[cfg(not(target_os = "android"))]
    let _ = start_ms;

    // 2. Supercharged FFmpeg Path (Desktop primary + seamless Android fallback for exotic/rotated/10-bit streams)
    let Some(ffmpeg) = ffmpeg else {
        let _ = signal_video_ready_and_wait(&gate, Duration::from_millis(1));
        return;
    };

    let out_w = if src_w > 0 {
        (max_width.min(src_w) & !1).max(2)
    } else {
        (max_width & !1).max(2)
    };
    let out_h = if src_w > 0 && src_h > 0 {
        ((out_w as u64 * src_h as u64 / src_w as u64) as u32 & !1).max(2)
    } else {
        ((out_w * 9 / 16) & !1).max(2)
    };
    let frame_len = (out_w as usize) * (out_h as usize) * 4;
    if frame_len == 0 {
        let _ = signal_video_ready_and_wait(&gate, Duration::from_millis(1));
        return;
    }

    let decode_threads = std::thread::available_parallelism()
        .map(|n| n.get().clamp(2, 4))
        .unwrap_or(2)
        .to_string();
    let is_url = crate::online_stream::is_remote_url(&video_path.to_string_lossy());

    let mut cmd = ffmpeg_command(&ffmpeg);
    cmd.args([
        "-nostdin",
        "-hide_banner",
        "-loglevel",
        "error",
        "-threads",
        &decode_threads,
    ]);
    if is_url {
        cmd.args([
            "-reconnect",
            "1",
            "-reconnect_streamed",
            "1",
            "-reconnect_delay_max",
            "2",
            "-rw_timeout",
            "20000000",
        ]);
    }
    let Ok(mut child) = cmd
        .args(["-ss", &ss, "-i"])
        .arg(&video_path)
        .args([
            "-an",
            "-sn",
            "-dn",
            "-vf",
            &format!("scale={out_w}:{out_h}:flags=bilinear,format=rgba"),
            "-fps_mode",
            "cfr",
            "-r",
            &target_fps.to_string(),
            "-pix_fmt",
            "rgba",
            "-f",
            "rawvideo",
            "pipe:1",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        let _ = signal_video_ready_and_wait(&gate, Duration::from_millis(1));
        return;
    };

    let Some(mut stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = signal_video_ready_and_wait(&gate, Duration::from_millis(1));
        return;
    };

    if let Ok(mut slot) = v_slot.lock() {
        if gen_counter.load(Ordering::SeqCst) != my_gen {
            let _ = child.kill();
            let _ = child.wait();
            return;
        }
        *slot = Some((my_gen, child));
    }

    // Decode Frame 0 first and meet Audio Chunk 0 at the pre-roll sync barrier
    let mut buf0 = pool.take(frame_len);
    if stdout.read_exact(&mut buf0).is_err() || gen_counter.load(Ordering::SeqCst) != my_gen {
        pool.recycle(buf0);
        let _ = signal_video_ready_and_wait(&gate, Duration::from_millis(1));
        kill_child_if_gen(&v_slot, my_gen);
        return;
    }

    active_backend.store(BACKEND_SW_FFMPEG, Ordering::SeqCst);

    // Deliver Frame 0 immediately so the exact starting scene appears crisp without waiting
    if let Ok(mut slot) = frame_slot.lock() {
        if let Some(old) = slot.replace(RawRgbaFrame {
            width: out_w,
            height: out_h,
            pixels: buf0,
        }) {
            pool.recycle(old.pixels);
        }
    } else {
        pool.recycle(buf0);
    }

    if !signal_video_ready_and_wait(&gate, Duration::from_millis(1200))
        || gen_counter.load(Ordering::SeqCst) != my_gen
    {
        kill_child_if_gen(&v_slot, my_gen);
        return;
    }

    // If audio thread timed out (e.g., silent video without audio), ensure clock activates
    let mut frame_idx: u64 = 1;
    let mut consecutive_skips: u32 = 0;

    while gen_counter.load(Ordering::SeqCst) == my_gen {
        let mut buf = pool.take(frame_len);
        if stdout.read_exact(&mut buf).is_err() {
            pool.recycle(buf);
            break;
        }
        if gen_counter.load(Ordering::SeqCst) != my_gen {
            pool.recycle(buf);
            break;
        }

        // Exact media timestamp of this CFR frame relative to `start_ms`
        let frame_pts_ms = ((frame_idx * 1000) as f64 / target_fps as f64).round() as i64;

        // Pace directly against the shared Audio-Master clock!
        // While audio hardware is priming (`clock_ms == 0`), hold Frame 1 cleanly until audio moves.
        let mut wait_total_ms = 0u64;
        loop {
            if gen_counter.load(Ordering::SeqCst) != my_gen {
                break;
            }
            let clock_ms = clock.media_elapsed_ms(speed);
            if clock_ms >= frame_pts_ms - 8 {
                break;
            }
            let ahead_media_ms = (frame_pts_ms - clock_ms) as f64;
            let sleep_wall_ms = ((ahead_media_ms / speed as f64).round() as u64).clamp(4, 24);
            std::thread::sleep(Duration::from_millis(sleep_wall_ms));
            wait_total_ms += sleep_wall_ms;
            // Safety fallback if a silent video had no audio clock after 1.4s
            if clock_ms == 0 && wait_total_ms >= 1400 {
                clock.activate_video_only();
            }
        }

        if gen_counter.load(Ordering::SeqCst) != my_gen {
            pool.recycle(buf);
            break;
        }

        let clock_ms = clock.media_elapsed_ms(speed);
        let late_ms = clock_ms - frame_pts_ms;
        let late_thresh_ms = (85.0 * speed.max(1.0)).round() as i64;
        let max_skips = if speed >= 2.25 { 18 } else { 6 };
        // Drop stale frames when behind audio so video catches right back up cleanly (including 3x-5x)
        if late_ms > late_thresh_ms && consecutive_skips < max_skips {
            consecutive_skips += 1;
            pool.recycle(buf);
        } else {
            consecutive_skips = 0;
            if let Ok(mut slot) = frame_slot.lock() {
                if let Some(old) = slot.replace(RawRgbaFrame {
                    width: out_w,
                    height: out_h,
                    pixels: buf,
                }) {
                    pool.recycle(old.pixels);
                }
            } else {
                pool.recycle(buf);
            }
        }
        frame_idx += 1;
    }

    kill_child_if_gen(&v_slot, my_gen);
}

#[cfg(target_os = "android")]
#[allow(clippy::too_many_arguments)]
fn run_android_audio_stream(
    ffmpeg: PathBuf,
    video_path: PathBuf,
    ss: String,
    speed: f32,
    my_gen: u64,
    gen_counter: Arc<AtomicU64>,
    clock: Arc<MediaClock>,
    gate: SharedSyncGate,
    a_slot: ChildSlot,
    track_slot: TrackSlot,
) {
    use jni::objects::JValue;
    use jni::{jni_sig, jni_str};

    let release_gate_video_only = |gate: &SharedSyncGate, clock: &Arc<MediaClock>| {
        clock.activate_video_only();
        let (lock, cvar) = &**gate;
        if let Ok(mut g) = lock.lock() {
            g.audio_ready = true;
        }
        cvar.notify_all();
    };

    if gen_counter.load(Ordering::SeqCst) != my_gen {
        return;
    }
    let Some(vm) = crate::updater_client::android_java_vm() else {
        release_gate_video_only(&gate, &clock);
        return;
    };

    const SAMPLE_RATE: i32 = 24_000;
    const CHANNEL_OUT_MONO: i32 = 4;
    const ENCODING_PCM_16BIT: i32 = 2;
    const MODE_STREAM: i32 = 1;
    const USAGE_MEDIA: i32 = 1;
    const CONTENT_TYPE_MOVIE: i32 = 3;

    let _ = vm.attach_current_thread(|env| -> jni::errors::Result<()> {
        let Ok(at_cls) = env.find_class(jni_str!("android/media/AudioTrack")) else {
            release_gate_video_only(&gate, &clock);
            return Ok(());
        };
        let min_buf = env
            .call_static_method(
                &at_cls,
                jni_str!("getMinBufferSize"),
                jni_sig!("(III)I"),
                &[
                    JValue::Int(SAMPLE_RATE),
                    JValue::Int(CHANNEL_OUT_MONO),
                    JValue::Int(ENCODING_PCM_16BIT),
                ],
            )
            .and_then(|v| v.i())
            .unwrap_or(4096)
            .max(3840);
        // Tight buffer keeps pause/seek teardown instantaneous while preventing underruns
        let buf_size = min_buf.max(7680);

        // Build modern AudioAttributes + AudioFormat + AudioTrack.Builder (API 28+)
        let track_res: jni::errors::Result<jni::objects::JObject<'_>> = (|| {
            let attr_b_cls = env.find_class(jni_str!("android/media/AudioAttributes$Builder"))?;
            let attr_b = env.new_object(&attr_b_cls, jni_sig!("()V"), &[])?;
            let _ = env.call_method(
                &attr_b,
                jni_str!("setUsage"),
                jni_sig!("(I)Landroid/media/AudioAttributes$Builder;"),
                &[JValue::Int(USAGE_MEDIA)],
            )?;
            let _ = env.call_method(
                &attr_b,
                jni_str!("setContentType"),
                jni_sig!("(I)Landroid/media/AudioAttributes$Builder;"),
                &[JValue::Int(CONTENT_TYPE_MOVIE)],
            )?;
            let attrs = env
                .call_method(
                    &attr_b,
                    jni_str!("build"),
                    jni_sig!("()Landroid/media/AudioAttributes;"),
                    &[],
                )?
                .l()?;

            let fmt_b_cls = env.find_class(jni_str!("android/media/AudioFormat$Builder"))?;
            let fmt_b = env.new_object(&fmt_b_cls, jni_sig!("()V"), &[])?;
            let _ = env.call_method(
                &fmt_b,
                jni_str!("setSampleRate"),
                jni_sig!("(I)Landroid/media/AudioFormat$Builder;"),
                &[JValue::Int(SAMPLE_RATE)],
            )?;
            let _ = env.call_method(
                &fmt_b,
                jni_str!("setEncoding"),
                jni_sig!("(I)Landroid/media/AudioFormat$Builder;"),
                &[JValue::Int(ENCODING_PCM_16BIT)],
            )?;
            let _ = env.call_method(
                &fmt_b,
                jni_str!("setChannelMask"),
                jni_sig!("(I)Landroid/media/AudioFormat$Builder;"),
                &[JValue::Int(CHANNEL_OUT_MONO)],
            )?;
            let fmt = env
                .call_method(
                    &fmt_b,
                    jni_str!("build"),
                    jni_sig!("()Landroid/media/AudioFormat;"),
                    &[],
                )?
                .l()?;

            let trk_b_cls = env.find_class(jni_str!("android/media/AudioTrack$Builder"))?;
            let trk_b = env.new_object(&trk_b_cls, jni_sig!("()V"), &[])?;
            let _ = env.call_method(
                &trk_b,
                jni_str!("setAudioAttributes"),
                jni_sig!("(Landroid/media/AudioAttributes;)Landroid/media/AudioTrack$Builder;"),
                &[JValue::Object(&attrs)],
            )?;
            let _ = env.call_method(
                &trk_b,
                jni_str!("setAudioFormat"),
                jni_sig!("(Landroid/media/AudioFormat;)Landroid/media/AudioTrack$Builder;"),
                &[JValue::Object(&fmt)],
            )?;
            let _ = env.call_method(
                &trk_b,
                jni_str!("setBufferSizeInBytes"),
                jni_sig!("(I)Landroid/media/AudioTrack$Builder;"),
                &[JValue::Int(buf_size)],
            )?;
            let _ = env.call_method(
                &trk_b,
                jni_str!("setTransferMode"),
                jni_sig!("(I)Landroid/media/AudioTrack$Builder;"),
                &[JValue::Int(MODE_STREAM)],
            )?;
            env.call_method(
                &trk_b,
                jni_str!("build"),
                jni_sig!("()Landroid/media/AudioTrack;"),
                &[],
            )?
            .l()
        })();

        let Ok(track) = track_res else {
            env.exception_clear();
            release_gate_video_only(&gate, &clock);
            return Ok(());
        };

        // Keep AudioTrack locked at native 24kHz! Speed changes are performed via FFmpeg `atempo`
        // so human voices keep their exact natural pitch at every speed from 0.5x up to 5.0x.
        let audio_filter = build_atempo_filter_chain(speed);

        let Ok(global_track) = env.new_global_ref(&track) else {
            let _ = env.call_method(&track, jni_str!("release"), jni_sig!("()V"), &[]);
            release_gate_video_only(&gate, &clock);
            return Ok(());
        };

        // Pre-allocate reusable AudioTimestamp + System class for zero-allocation hardware clock reads
        let ts_obj = env
            .find_class(jni_str!("android/media/AudioTimestamp"))
            .ok()
            .and_then(|c| env.new_object(&c, jni_sig!("()V"), &[]).ok());
        env.exception_clear();
        let sys_cls = env.find_class(jni_str!("java/lang/System")).ok();
        env.exception_clear();

        // `-af aresample=async=1000:first_pts=0` guarantees sample 0 is locked strictly to `-ss <ss>`
        // (eliminating MKV/MP4 AAC priming & container seek offset skew vs video and waveform).
        let is_url = crate::online_stream::is_remote_url(&video_path.to_string_lossy());
        let mut cmd = ffmpeg_command(&ffmpeg);
        cmd.args(["-nostdin", "-hide_banner", "-loglevel", "error"]);
        if is_url {
            cmd.args([
                "-reconnect",
                "1",
                "-reconnect_streamed",
                "1",
                "-reconnect_delay_max",
                "2",
                "-rw_timeout",
                "20000000",
            ]);
        }
        let Ok(mut child) = cmd
            .args(["-ss", &ss, "-i"])
            .arg(&video_path)
            .args([
                "-vn",
                "-sn",
                "-dn",
                "-af",
                &audio_filter,
                "-ac",
                "1",
                "-ar",
                "24000",
                "-f",
                "s16le",
                "pipe:1",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        else {
            let _ = env.call_method(&track, jni_str!("release"), jni_sig!("()V"), &[]);
            release_gate_video_only(&gate, &clock);
            return Ok(());
        };

        let Some(mut stdout) = child.stdout.take() else {
            let _ = child.kill();
            let _ = env.call_method(&track, jni_str!("release"), jni_sig!("()V"), &[]);
            release_gate_video_only(&gate, &clock);
            return Ok(());
        };

        if let Ok(mut slot) = a_slot.lock() {
            if gen_counter.load(Ordering::SeqCst) != my_gen {
                let _ = child.kill();
                let _ = child.wait();
                let _ = env.call_method(&track, jni_str!("release"), jni_sig!("()V"), &[]);
                return Ok(());
            }
            *slot = Some((my_gen, child));
        }

        // Register active AudioTrack so `stop()` can immediately pause+flush it before teardown
        if let Ok(mut tslot) = track_slot.lock() {
            if gen_counter.load(Ordering::SeqCst) != my_gen {
                let _ = env.call_method(&track, jni_str!("release"), jni_sig!("()V"), &[]);
                kill_child_if_gen(&a_slot, my_gen);
                return Ok(());
            }
            *tslot = Some((my_gen, global_track));
        }

        // 40ms chunks (1920 bytes @ 24kHz mono s16le) for crisp stop/seek responsiveness
        let mut chunk = vec![0u8; 1920];
        let first_n = match stdout.read(&mut chunk) {
            Ok(n) if n > 0 => n,
            _ => {
                // Silent video (no audio track) — cleanly release video barrier in video-only mode
                release_gate_video_only(&gate, &clock);
                if let Ok(mut tslot) = track_slot.lock() {
                    if tslot.as_ref().is_some_and(|(g, _)| *g == my_gen) {
                        let _ = tslot.take();
                    }
                    let _ = env.call_method(&track, jni_str!("release"), jni_sig!("()V"), &[]);
                    env.exception_clear();
                }
                kill_child_if_gen(&a_slot, my_gen);
                return Ok(());
            }
        };

        // Wait at the 2-thread pre-roll barrier until Video Frame 0 is also decoded & ready
        let proceed = signal_audio_ready_and_wait(&gate, Duration::from_millis(1500))
            && gen_counter.load(Ordering::SeqCst) == my_gen;

        if proceed {
            let _ = env.call_method(&track, jni_str!("play"), jni_sig!("()V"), &[]);
            env.exception_clear();

            let mut written_bytes: u64 = 0;
            let mut pending_first: Option<usize> = Some(first_n);
            let mut pending_odd_byte: Option<u8> = None;
            let mut frame_buf: Vec<u8> = Vec::with_capacity(1922);

            while gen_counter.load(Ordering::SeqCst) == my_gen {
                let n = if let Some(n0) = pending_first.take() {
                    n0
                } else {
                    match stdout.read(&mut chunk) {
                        Ok(0) => break,
                        Ok(n) => n,
                        Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(_) => break,
                    }
                };
                if gen_counter.load(Ordering::SeqCst) != my_gen {
                    break;
                }

                // Preserve strict 2-byte PCM16 sample alignment across arbitrary pipe read boundaries
                frame_buf.clear();
                if let Some(b) = pending_odd_byte.take() {
                    frame_buf.push(b);
                }
                frame_buf.extend_from_slice(&chunk[..n]);
                if (frame_buf.len() & 1) == 1 {
                    pending_odd_byte = frame_buf.pop();
                }
                if frame_buf.is_empty() {
                    continue;
                }

                let mut write_failed = false;
                if let Ok(jarr) = env.byte_array_from_slice(&frame_buf) {
                    let mut off = 0usize;
                    while off < frame_buf.len() && gen_counter.load(Ordering::SeqCst) == my_gen {
                        let rem = frame_buf.len() - off;
                        let written = env
                            .call_method(
                                &track,
                                jni_str!("write"),
                                jni_sig!("([BII)I"),
                                &[
                                    JValue::Object(jarr.as_ref()),
                                    JValue::Int(off as i32),
                                    JValue::Int(rem as i32),
                                ],
                            )
                            .and_then(|v| v.i())
                            .unwrap_or(-1);
                        env.exception_clear();
                        if written < 0 {
                            write_failed = true;
                            break;
                        }
                        if written == 0 {
                            break;
                        }
                        off += written as usize;
                        written_bytes += written as u64;
                    }
                    env.delete_local_ref(jarr);
                }
                if write_failed {
                    break;
                }

                // Sample authoritative hardware presentation timestamp for A/V + waveform master clock.
                // Because FFmpeg `atempo=speed` already time-stretches PCM at native 24kHz, each output
                // PCM second represents `speed` seconds of original media time.
                let spd_f64 = speed as f64;
                let written_frames = written_bytes / 2;
                let written_media_ms =
                    (written_frames as f64) * 1000.0 / (SAMPLE_RATE as f64) * spd_f64;
                let mut hw_ms: Option<f64> = None;

                if let (Some(ts), Some(s_cls)) = (ts_obj.as_ref(), sys_cls.as_ref()) {
                    let ok = env
                        .call_method(
                            &track,
                            jni_str!("getTimestamp"),
                            jni_sig!("(Landroid/media/AudioTimestamp;)Z"),
                            &[JValue::Object(ts)],
                        )
                        .and_then(|v| v.z())
                        .unwrap_or(false);
                    env.exception_clear();
                    if ok {
                        let fp = env
                            .get_field(ts, jni_str!("framePosition"), jni_sig!("J"))
                            .and_then(|v| v.j())
                            .unwrap_or(0);
                        let ts_ns = env
                            .get_field(ts, jni_str!("nanoTime"), jni_sig!("J"))
                            .and_then(|v| v.j())
                            .unwrap_or(0);
                        let now_ns = env
                            .call_static_method(s_cls, jni_str!("nanoTime"), jni_sig!("()J"), &[])
                            .and_then(|v| v.j())
                            .unwrap_or(0);
                        env.exception_clear();
                        if fp > 0 && ts_ns > 0 && now_ns > 0 {
                            let delta_wall_ms =
                                ((now_ns - ts_ns) as f64 / 1_000_000.0).clamp(-100.0, 400.0);
                            let out_ms =
                                (fp as f64) * 1000.0 / (SAMPLE_RATE as f64) + delta_wall_ms;
                            let est = out_ms * spd_f64;
                            if (0.0..=written_media_ms + 40.0 * spd_f64).contains(&est) {
                                hw_ms = Some(est.min(written_media_ms));
                            }
                        }
                    }
                }

                if hw_ms.is_none() {
                    let raw_head = env
                        .call_method(
                            &track,
                            jni_str!("getPlaybackHeadPosition"),
                            jni_sig!("()I"),
                            &[],
                        )
                        .and_then(|v| v.i())
                        .unwrap_or(0);
                    env.exception_clear();
                    let head_frames = (raw_head as u32) as u64;
                    if head_frames > 0 {
                        let head_out_ms = (head_frames as f64) * 1000.0 / (SAMPLE_RATE as f64);
                        // Subtract wall-time AudioFlinger HAL latency before mapping into media time
                        let est = ((head_out_ms - 45.0).max(0.0) * spd_f64).min(written_media_ms);
                        hw_ms = Some(est);
                    }
                }

                if let Some(ms) = hw_ms {
                    clock.update_audio_anchor(ms);
                } else if !clock.is_active() && written_media_ms >= 220.0 * spd_f64 {
                    // Graceful fallback if an emulator audio HAL never reports playback head movement
                    clock.update_audio_anchor((written_media_ms - 160.0 * spd_f64).max(0.0));
                }
            }

            // If audio reached EOF/error while this playback generation is still active,
            // seamlessly hand off the master clock to wall-clock progression so video never freezes.
            if gen_counter.load(Ordering::SeqCst) == my_gen {
                clock.transition_to_video_only();
            }
        }

        // Synchronized teardown under track_slot lock so `stop()` never races with `release()`
        if let Ok(mut tslot) = track_slot.lock() {
            if tslot.as_ref().is_some_and(|(g, _)| *g == my_gen) {
                let _ = tslot.take();
            }
            let _ = env.call_method(&track, jni_str!("pause"), jni_sig!("()V"), &[]);
            env.exception_clear();
            let _ = env.call_method(&track, jni_str!("flush"), jni_sig!("()V"), &[]);
            env.exception_clear();
            let _ = env.call_method(&track, jni_str!("stop"), jni_sig!("()V"), &[]);
            env.exception_clear();
            let _ = env.call_method(&track, jni_str!("release"), jni_sig!("()V"), &[]);
            env.exception_clear();
        }
        kill_child_if_gen(&a_slot, my_gen);
        Ok(())
    });
}

/// Synchronized Desktop Audio-Master thread (Windows WASAPI / macOS CoreAudio / Linux ALSA via `cpal`).
///
/// Decodes pitch-preserving `atempo` PCM at the output device's native sample rate & channel count,
/// meets Video Frame 0 at the pre-roll sync barrier, and continuously updates [`MediaClock`] from
/// hardware-consumed audio frames so video, waveform, and audio stay tightly locked.
#[cfg(not(target_os = "android"))]
#[allow(clippy::too_many_arguments)]
fn run_desktop_audio_stream(
    ffmpeg: PathBuf,
    video_path: PathBuf,
    ss: String,
    speed: f32,
    my_gen: u64,
    gen_counter: Arc<AtomicU64>,
    clock: Arc<MediaClock>,
    gate: SharedSyncGate,
    a_slot: ChildSlot,
    volume_pct: Arc<AtomicU32>,
    muted: Arc<AtomicBool>,
) {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use std::collections::VecDeque;

    let abort_to_video_only = || {
        let _ = signal_audio_ready_and_wait(&gate, Duration::from_millis(1));
        clock.transition_to_video_only();
        kill_child_if_gen(&a_slot, my_gen);
    };

    if gen_counter.load(Ordering::SeqCst) != my_gen {
        return;
    }

    let host = cpal::default_host();
    let Some(device) = host.default_output_device() else {
        abort_to_video_only();
        return;
    };
    let Ok(default_cfg) = device.default_output_config() else {
        abort_to_video_only();
        return;
    };
    let sample_format = default_cfg.sample_format();
    let config: cpal::StreamConfig = default_cfg.into();
    let sample_rate = config.sample_rate.0.max(8_000);
    let channels = (config.channels as usize).clamp(1, 2);
    let sr_str = sample_rate.to_string();
    let ch_str = channels.to_string();
    let atempo = build_atempo_filter_chain(speed);
    let is_url = crate::online_stream::is_remote_url(&video_path.to_string_lossy());

    let mut cmd = ffmpeg_command(&ffmpeg);
    cmd.args(["-nostdin", "-hide_banner", "-loglevel", "error"]);
    if is_url {
        cmd.args([
            "-reconnect",
            "1",
            "-reconnect_streamed",
            "1",
            "-reconnect_delay_max",
            "2",
            "-rw_timeout",
            "20000000",
        ]);
    }
    let Ok(mut child) = cmd
        .args(["-ss", &ss, "-i"])
        .arg(&video_path)
        .args([
            "-vn",
            "-sn",
            "-dn",
            "-af",
            &atempo,
            "-ac",
            &ch_str,
            "-ar",
            &sr_str,
            "-f",
            "s16le",
            "pipe:1",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        abort_to_video_only();
        return;
    };

    let Some(mut stdout) = child.stdout.take() else {
        let _ = child.kill();
        abort_to_video_only();
        return;
    };

    if let Ok(mut slot) = a_slot.lock() {
        if gen_counter.load(Ordering::SeqCst) != my_gen {
            let _ = child.kill();
            let _ = child.wait();
            return;
        }
        *slot = Some((my_gen, child));
    }

    // Pre-roll first ~50ms of PCM so audio starts immediately at barrier with zero startup underrun
    let preroll_frames = ((sample_rate as usize) / 20).max(512);
    let preroll_bytes = preroll_frames * channels * 2;
    let max_ring_samples = ((sample_rate as usize) * channels) / 2; // ~500ms bounded ring
    let ring: Arc<Mutex<VecDeque<i16>>> = Arc::new(Mutex::new(VecDeque::with_capacity(max_ring_samples)));
    let mut raw = vec![0u8; 4096];
    let mut total_preroll = 0usize;
    let mut saw_eof = false;

    while total_preroll < preroll_bytes && gen_counter.load(Ordering::SeqCst) == my_gen {
        match stdout.read(&mut raw) {
            Ok(0) => {
                saw_eof = true;
                break;
            }
            Ok(n) => {
                let even = n & !1;
                if let Ok(mut q) = ring.lock() {
                    for chunk in raw[..even].chunks_exact(2) {
                        q.push_back(i16::from_le_bytes([chunk[0], chunk[1]]));
                    }
                }
                total_preroll += even;
            }
            Err(_) => {
                saw_eof = true;
                break;
            }
        }
    }

    if total_preroll == 0 || gen_counter.load(Ordering::SeqCst) != my_gen {
        abort_to_video_only();
        return;
    }

    // Synchronize with Video Frame 0 before opening live hardware output stream
    if !signal_audio_ready_and_wait(&gate, Duration::from_millis(2000))
        || gen_counter.load(Ordering::SeqCst) != my_gen
    {
        kill_child_if_gen(&a_slot, my_gen);
        return;
    }

    let frames_played = Arc::new(AtomicU64::new(0));
    let out_channels = config.channels.max(1) as usize;
    let stream_res = match sample_format {
        cpal::SampleFormat::F32 => {
            let r = Arc::clone(&ring);
            let fp = Arc::clone(&frames_played);
            let vp = Arc::clone(&volume_pct);
            let mf = Arc::clone(&muted);
            device.build_output_stream(
                &config,
                move |data: &mut [f32], _| {
                    let gain = if mf.load(Ordering::Relaxed) {
                        0.0f32
                    } else {
                        (vp.load(Ordering::Relaxed).min(100) as f32) / 100.0
                    };
                    let mut consumed_frames = 0u64;
                    if let Ok(mut q) = r.lock() {
                        for frame in data.chunks_mut(out_channels) {
                            let mut any = false;
                            for ch_i in 0..channels {
                                if let Some(s) = q.pop_front() {
                                    any = true;
                                    if ch_i < frame.len() {
                                        frame[ch_i] = (s as f32 / 32768.0) * gain;
                                    }
                                } else if ch_i < frame.len() {
                                    frame[ch_i] = 0.0;
                                }
                            }
                            for extra in frame.iter_mut().skip(channels) {
                                *extra = 0.0;
                            }
                            if any {
                                consumed_frames += 1;
                            }
                        }
                    } else {
                        data.fill(0.0);
                    }
                    if consumed_frames > 0 {
                        fp.fetch_add(consumed_frames, Ordering::Relaxed);
                    }
                },
                |_| {},
                None,
            )
        }
        cpal::SampleFormat::I16 => {
            let r = Arc::clone(&ring);
            let fp = Arc::clone(&frames_played);
            let vp = Arc::clone(&volume_pct);
            let mf = Arc::clone(&muted);
            device.build_output_stream(
                &config,
                move |data: &mut [i16], _| {
                    let gain = if mf.load(Ordering::Relaxed) {
                        0.0f32
                    } else {
                        (vp.load(Ordering::Relaxed).min(100) as f32) / 100.0
                    };
                    let mut consumed_frames = 0u64;
                    if let Ok(mut q) = r.lock() {
                        for frame in data.chunks_mut(out_channels) {
                            let mut any = false;
                            for ch_i in 0..channels {
                                if let Some(s) = q.pop_front() {
                                    any = true;
                                    if ch_i < frame.len() {
                                        frame[ch_i] =
                                            ((s as f32) * gain).clamp(-32768.0, 32767.0) as i16;
                                    }
                                } else if ch_i < frame.len() {
                                    frame[ch_i] = 0;
                                }
                            }
                            for extra in frame.iter_mut().skip(channels) {
                                *extra = 0;
                            }
                            if any {
                                consumed_frames += 1;
                            }
                        }
                    } else {
                        data.fill(0);
                    }
                    if consumed_frames > 0 {
                        fp.fetch_add(consumed_frames, Ordering::Relaxed);
                    }
                },
                |_| {},
                None,
            )
        }
        cpal::SampleFormat::U16 => {
            let r = Arc::clone(&ring);
            let fp = Arc::clone(&frames_played);
            let vp = Arc::clone(&volume_pct);
            let mf = Arc::clone(&muted);
            device.build_output_stream(
                &config,
                move |data: &mut [u16], _| {
                    let gain = if mf.load(Ordering::Relaxed) {
                        0.0f32
                    } else {
                        (vp.load(Ordering::Relaxed).min(100) as f32) / 100.0
                    };
                    let mut consumed_frames = 0u64;
                    if let Ok(mut q) = r.lock() {
                        for frame in data.chunks_mut(out_channels) {
                            let mut any = false;
                            for ch_i in 0..channels {
                                if let Some(s) = q.pop_front() {
                                    any = true;
                                    if ch_i < frame.len() {
                                        frame[ch_i] = ((s as f32 * gain) + 32768.0)
                                            .clamp(0.0, 65535.0)
                                            as u16;
                                    }
                                } else if ch_i < frame.len() {
                                    frame[ch_i] = 32768;
                                }
                            }
                            for extra in frame.iter_mut().skip(channels) {
                                *extra = 32768;
                            }
                            if any {
                                consumed_frames += 1;
                            }
                        }
                    } else {
                        data.fill(32768);
                    }
                    if consumed_frames > 0 {
                        fp.fetch_add(consumed_frames, Ordering::Relaxed);
                    }
                },
                |_| {},
                None,
            )
        }
        _ => {
            abort_to_video_only();
            return;
        }
    };

    let Ok(stream) = stream_res else {
        abort_to_video_only();
        return;
    };
    if stream.play().is_err() {
        abort_to_video_only();
        return;
    }

    let spd = speed.clamp(0.5, 5.0) as f64;
    clock.update_audio_anchor(0.0);

    // Feed decoded PCM into ring buffer while pacing Audio-Master clock from hardware frames played
    let mut leftover_byte: Option<u8> = None;
    while gen_counter.load(Ordering::SeqCst) == my_gen {
        let played = frames_played.load(Ordering::Relaxed);
        let media_ms = (played as f64 / sample_rate as f64) * 1000.0 * spd;
        clock.update_audio_anchor(media_ms);

        if saw_eof {
            let remaining = ring.lock().map(|q| q.len()).unwrap_or(0);
            if remaining == 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(12));
            continue;
        }

        let cur_len = ring.lock().map(|q| q.len()).unwrap_or(0);
        if cur_len >= max_ring_samples {
            std::thread::sleep(Duration::from_millis(10));
            continue;
        }

        match stdout.read(&mut raw) {
            Ok(0) => {
                saw_eof = true;
            }
            Ok(n) => {
                if let Ok(mut q) = ring.lock() {
                    let mut idx = 0usize;
                    if let Some(prev) = leftover_byte.take()
                        && n >= 1
                    {
                        q.push_back(i16::from_le_bytes([prev, raw[0]]));
                        idx = 1;
                    }
                    while idx + 1 < n {
                        q.push_back(i16::from_le_bytes([raw[idx], raw[idx + 1]]));
                        idx += 2;
                    }
                    if idx < n {
                        leftover_byte = Some(raw[idx]);
                    }
                }
            }
            Err(_) => {
                saw_eof = true;
            }
        }
    }

    drop(stream);
    if gen_counter.load(Ordering::SeqCst) == my_gen {
        clock.transition_to_video_only();
    }
    kill_child_if_gen(&a_slot, my_gen);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_clock_stays_zero_until_audio_starts_and_never_runs_away() {
        let clock = MediaClock::new();
        assert_eq!(clock.media_elapsed_ms(1.0), 0);

        clock.update_audio_anchor(120.0);
        let t1 = clock.media_elapsed_ms(1.0);
        assert!((120..=205).contains(&t1));

        // Monotonic guard: tiny backward jitter from AudioTimestamp must not pull playhead backward
        clock.update_audio_anchor(115.0);
        let t2 = clock.media_elapsed_ms(1.0);
        assert!(t2 >= t1);

        // Speed 5.0x keeps anchor monotonic and bounded
        clock.update_audio_anchor(500.0);
        let t3 = clock.media_elapsed_ms(5.0);
        assert!((500..=950).contains(&t3));

        // Audio EOF handoff to video-only continues monotonically from the last position
        clock.transition_to_video_only();
        let t4 = clock.media_elapsed_ms(1.0);
        assert!(t4 >= t3);
    }

    #[test]
    fn atempo_filter_chain_preserves_pitch_up_to_5x() {
        assert_eq!(
            build_atempo_filter_chain(1.0),
            "aresample=async=1000:first_pts=0"
        );
        assert_eq!(
            build_atempo_filter_chain(0.5),
            "aresample=async=1000:first_pts=0,atempo=0.5000"
        );
        assert_eq!(
            build_atempo_filter_chain(1.25),
            "aresample=async=1000:first_pts=0,atempo=1.2500"
        );
        assert_eq!(
            build_atempo_filter_chain(1.75),
            "aresample=async=1000:first_pts=0,atempo=1.7500"
        );
        assert_eq!(
            build_atempo_filter_chain(2.5),
            "aresample=async=1000:first_pts=0,atempo=2.0,atempo=1.2500"
        );
        assert_eq!(
            build_atempo_filter_chain(3.25),
            "aresample=async=1000:first_pts=0,atempo=2.0,atempo=1.6250"
        );
        assert_eq!(
            build_atempo_filter_chain(4.0),
            "aresample=async=1000:first_pts=0,atempo=2.0,atempo=2.0000"
        );
        assert_eq!(
            build_atempo_filter_chain(5.0),
            "aresample=async=1000:first_pts=0,atempo=2.0,atempo=2.0,atempo=1.2500"
        );
    }
}
