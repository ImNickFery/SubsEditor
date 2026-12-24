//! Pure Rust continuous Video + Audio playback engine:
//! - Video: streams scaled RGBA frames from bundled FFmpeg 9.1 (`libffmpeg_bin.so`), paced to the master clock.
//! - Audio (Android): streams 24 kHz mono PCM from bundled FFmpeg 9.1 directly into `android.media.AudioTrack` via JNI (zero Kotlin/Java).

use crate::media_engine::{RawRgbaFrame, find_ffmpeg_path};
use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const PLAYBACK_FPS: u64 = 12;
const PLAYBACK_WIDTH: u32 = 480;

/// Manages continuous background audio + video streaming with instant pause/seek teardown.
pub struct PlaybackEngine {
    generation: Arc<AtomicU64>,
    audio_child: Arc<Mutex<Option<Child>>>,
    video_child: Arc<Mutex<Option<Child>>>,
    latest_frame: Arc<Mutex<Option<RawRgbaFrame>>>,
}

impl PlaybackEngine {
    pub fn new() -> Self {
        Self {
            generation: Arc::new(AtomicU64::new(0)),
            audio_child: Arc::new(Mutex::new(None)),
            video_child: Arc::new(Mutex::new(None)),
            latest_frame: Arc::new(Mutex::new(None)),
        }
    }

    /// Stops any active playback streams immediately.
    pub fn stop(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        kill_child_slot(&self.audio_child);
        kill_child_slot(&self.video_child);
    }

    /// Takes the most recently decoded video frame (if a new one arrived since last tick).
    pub fn take_latest_frame(&self) -> Option<RawRgbaFrame> {
        self.latest_frame.lock().ok().and_then(|mut g| g.take())
    }

    /// Starts continuous video + audio streaming from `start_ms` at `speed` (e.g. `1.0`).
    pub fn start(
        &self,
        video_path: PathBuf,
        start_ms: i64,
        src_w: u32,
        src_h: u32,
        speed: f32,
    ) {
        self.stop();
        let Some(ffmpeg) = find_ffmpeg_path() else {
            return;
        };
        let my_gen = self.generation.load(Ordering::SeqCst);
        let speed = speed.clamp(0.5, 2.0);
        let ss = format!("{:.3}", (start_ms.max(0) as f64) / 1000.0);

        // 1. Spawn Video Stream Thread
        {
            let gen_counter = Arc::clone(&self.generation);
            let v_slot = Arc::clone(&self.video_child);
            let frame_slot = Arc::clone(&self.latest_frame);
            let ff = ffmpeg.clone();
            let vp = video_path.clone();
            let ss_v = ss.clone();
            std::thread::spawn(move || {
                run_video_stream(ff, vp, ss_v, src_w, src_h, speed, my_gen, gen_counter, v_slot, frame_slot);
            });
        }

        // 2. Spawn Audio Stream Thread (Android AudioTrack via pure Rust JNI)
        #[cfg(target_os = "android")]
        {
            let gen_counter = Arc::clone(&self.generation);
            let a_slot = Arc::clone(&self.audio_child);
            std::thread::spawn(move || {
                run_android_audio_stream(ffmpeg, video_path, ss, speed, my_gen, gen_counter, a_slot);
            });
        }
    }
}

impl Drop for PlaybackEngine {
    fn drop(&mut self) {
        self.stop();
    }
}

fn kill_child_slot(slot: &Arc<Mutex<Option<Child>>>) {
    if let Ok(mut guard) = slot.lock()
        && let Some(mut child) = guard.take()
    {
        let _ = child.kill();
        let _ = child.wait();
    }
}

#[allow(clippy::too_many_arguments)]
fn run_video_stream(
    ffmpeg: PathBuf,
    video_path: PathBuf,
    ss: String,
    src_w: u32,
    src_h: u32,
    speed: f32,
    my_gen: u64,
    gen_counter: Arc<AtomicU64>,
    v_slot: Arc<Mutex<Option<Child>>>,
    frame_slot: Arc<Mutex<Option<RawRgbaFrame>>>,
) {
    let out_w = PLAYBACK_WIDTH.min(src_w.max(2)) & !1;
    let out_h = if src_w > 0 && src_h > 0 {
        ((out_w as u64 * src_h as u64 / src_w as u64) as u32 & !1).max(2)
    } else {
        270
    };
    let frame_len = (out_w as usize) * (out_h as usize) * 4;
    if frame_len == 0 {
        return;
    }

    let Ok(mut child) = Command::new(&ffmpeg)
        .args([
            "-nostdin",
            "-hide_banner",
            "-loglevel",
            "error",
            "-ss",
            &ss,
            "-i",
        ])
        .arg(&video_path)
        .args([
            "-an",
            "-sn",
            "-vf",
            &format!("scale={out_w}:{out_h},format=rgba"),
            "-r",
            &PLAYBACK_FPS.to_string(),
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
        return;
    };

    let Some(mut stdout) = child.stdout.take() else {
        let _ = child.kill();
        return;
    };

    if let Ok(mut slot) = v_slot.lock() {
        if gen_counter.load(Ordering::SeqCst) != my_gen {
            let _ = child.kill();
            let _ = child.wait();
            return;
        }
        *slot = Some(child);
    }

    let started = Instant::now();
    let mut buf = vec![0u8; frame_len];
    let mut frame_idx: u64 = 0;

    while gen_counter.load(Ordering::SeqCst) == my_gen {
        if stdout.read_exact(&mut buf).is_err() {
            break;
        }
        let target_ms = ((frame_idx * 1000) as f64 / (PLAYBACK_FPS as f64 * speed as f64)) as u64;
        let elapsed_ms = started.elapsed().as_millis() as u64;

        if target_ms > elapsed_ms + 4 {
            let wait_ms = (target_ms - elapsed_ms).min(200);
            std::thread::sleep(Duration::from_millis(wait_ms));
        }

        if gen_counter.load(Ordering::SeqCst) != my_gen {
            break;
        }

        // Only publish if we are not severely lagging behind the master clock
        if elapsed_ms <= target_ms + 160
            && let Ok(mut slot) = frame_slot.lock()
        {
            *slot = Some(RawRgbaFrame {
                width: out_w,
                height: out_h,
                pixels: buf.clone(),
            });
        }
        frame_idx += 1;
    }

    if gen_counter.load(Ordering::SeqCst) == my_gen {
        kill_child_slot(&v_slot);
    }
}

#[cfg(target_os = "android")]
fn run_android_audio_stream(
    ffmpeg: PathBuf,
    video_path: PathBuf,
    ss: String,
    speed: f32,
    my_gen: u64,
    gen_counter: Arc<AtomicU64>,
    a_slot: Arc<Mutex<Option<Child>>>,
) {
    use jni::objects::JValue;

    let Some(vm) = crate::updater_client::android_java_vm() else {
        return;
    };
    let Ok(mut env) = vm.attach_current_thread() else {
        return;
    };

    const SAMPLE_RATE: i32 = 24_000;
    const STREAM_MUSIC: i32 = 3;
    const CHANNEL_OUT_MONO: i32 = 4;
    const ENCODING_PCM_16BIT: i32 = 2;
    const MODE_STREAM: i32 = 1;

    let Ok(at_cls) = env.find_class("android/media/AudioTrack") else {
        return;
    };
    let min_buf = env
        .call_static_method(
            &at_cls,
            "getMinBufferSize",
            "(III)I",
            &[
                JValue::Int(SAMPLE_RATE),
                JValue::Int(CHANNEL_OUT_MONO),
                JValue::Int(ENCODING_PCM_16BIT),
            ],
        )
        .and_then(|v| v.i())
        .unwrap_or(8192)
        .max(4096);
    let buf_size = (min_buf * 2).max(16_384);

    let Ok(track) = env.new_object(
        &at_cls,
        "(IIIIII)V",
        &[
            JValue::Int(STREAM_MUSIC),
            JValue::Int(SAMPLE_RATE),
            JValue::Int(CHANNEL_OUT_MONO),
            JValue::Int(ENCODING_PCM_16BIT),
            JValue::Int(buf_size),
            JValue::Int(MODE_STREAM),
        ],
    ) else {
        return;
    };

    if (speed - 1.0).abs() > 0.01 {
        let rate = ((SAMPLE_RATE as f32) * speed).round() as i32;
        let _ = env.call_method(&track, "setPlaybackRate", "(I)I", &[JValue::Int(rate)]);
    }

    let _ = env.call_method(&track, "play", "()V", &[]);

    let Ok(mut child) = Command::new(&ffmpeg)
        .args([
            "-nostdin",
            "-hide_banner",
            "-loglevel",
            "error",
            "-ss",
            &ss,
            "-i",
        ])
        .arg(&video_path)
        .args([
            "-vn",
            "-sn",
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
        let _ = env.call_method(&track, "stop", "()V", &[]);
        let _ = env.call_method(&track, "release", "()V", &[]);
        return;
    };

    let Some(mut stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = env.call_method(&track, "stop", "()V", &[]);
        let _ = env.call_method(&track, "release", "()V", &[]);
        return;
    };

    if let Ok(mut slot) = a_slot.lock() {
        if gen_counter.load(Ordering::SeqCst) != my_gen {
            let _ = child.kill();
            let _ = child.wait();
            let _ = env.call_method(&track, "stop", "()V", &[]);
            let _ = env.call_method(&track, "release", "()V", &[]);
            return;
        }
        *slot = Some(child);
    }

    let mut chunk = vec![0u8; 4800]; // 100ms of 24kHz mono s16le PCM
    while gen_counter.load(Ordering::SeqCst) == my_gen {
        match stdout.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if let Ok(jarr) = env.byte_array_from_slice(&chunk[..n]) {
                    let obj = jni::objects::JObject::from(jarr);
                    let _ = env.call_method(
                        &track,
                        "write",
                        "([BII)I",
                        &[
                            JValue::Object(&obj),
                            JValue::Int(0),
                            JValue::Int(n as i32),
                        ],
                    );
                    let _ = env.delete_local_ref(obj);
                }
            }
        }
    }

    let _ = env.call_method(&track, "stop", "()V", &[]);
    let _ = env.call_method(&track, "release", "()V", &[]);
    if gen_counter.load(Ordering::SeqCst) == my_gen {
        kill_child_slot(&a_slot);
    }
}
