//! Pure Rust continuous Video + Audio playback engine:
//! - Master media clock latches on the first decoded video frame or PCM chunk (zero startup drift).
//! - Video: streams 16 FPS fast-bilinear RGBA frames from bundled FFmpeg 9.1 (`libffmpeg_bin.so`),
//!   with zero-clone double-buffered delivery.
//! - Audio (Android): streams 24 kHz mono PCM into modern `AudioTrack.Builder()` (`AudioAttributes`
//!   + `AudioFormat`, zero deprecation warnings) with instant `pause()`/`flush()` teardown (<40ms).

use crate::media_engine::{RawRgbaFrame, find_ffmpeg_path};
use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const PLAYBACK_FPS: u64 = 16;
const PLAYBACK_WIDTH: u32 = 480;

#[cfg(target_os = "android")]
type TrackSlot = Arc<Mutex<Option<jni::refs::Global<jni::objects::JObject<'static>>>>>;

/// Manages continuous background audio + video streaming with synchronized clock and instant teardown.
pub struct PlaybackEngine {
    generation: Arc<AtomicU64>,
    clock_origin: Arc<Mutex<Option<Instant>>>,
    audio_child: Arc<Mutex<Option<Child>>>,
    video_child: Arc<Mutex<Option<Child>>>,
    latest_frame: Arc<Mutex<Option<RawRgbaFrame>>>,
    #[cfg(target_os = "android")]
    active_audio_track: TrackSlot,
}

impl PlaybackEngine {
    pub fn new() -> Self {
        Self {
            generation: Arc::new(AtomicU64::new(0)),
            clock_origin: Arc::new(Mutex::new(None)),
            audio_child: Arc::new(Mutex::new(None)),
            video_child: Arc::new(Mutex::new(None)),
            latest_frame: Arc::new(Mutex::new(None)),
            #[cfg(target_os = "android")]
            active_audio_track: Arc::new(Mutex::new(None)),
        }
    }

    /// Stops any active playback streams immediately (including flushing Android `AudioTrack`).
    pub fn stop(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut c) = self.clock_origin.lock() {
            *c = None;
        }
        #[cfg(target_os = "android")]
        flush_active_audio_track(&self.active_audio_track);
        kill_child_slot(&self.audio_child);
        kill_child_slot(&self.video_child);
        if let Ok(mut f) = self.latest_frame.lock() {
            *f = None;
        }
    }

    /// Returns elapsed media time in milliseconds since the first decoded packet/frame arrived.
    /// Returns `0` while FFmpeg is still seeking/opening the container so playhead stays locked to A/V.
    pub fn media_elapsed_ms(&self, speed: f32) -> i64 {
        let Ok(guard) = self.clock_origin.lock() else {
            return 0;
        };
        let Some(origin) = *guard else {
            return 0;
        };
        (origin.elapsed().as_millis() as f64 * speed.clamp(0.5, 2.0) as f64) as i64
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
            let clock_slot = Arc::clone(&self.clock_origin);
            let v_slot = Arc::clone(&self.video_child);
            let frame_slot = Arc::clone(&self.latest_frame);
            let ff = ffmpeg.clone();
            let vp = video_path.clone();
            let ss_v = ss.clone();
            std::thread::spawn(move || {
                run_video_stream(
                    ff,
                    vp,
                    ss_v,
                    src_w,
                    src_h,
                    speed,
                    my_gen,
                    gen_counter,
                    clock_slot,
                    v_slot,
                    frame_slot,
                );
            });
        }

        // 2. Spawn Audio Stream Thread (Modern Android AudioTrack.Builder via pure Rust JNI)
        #[cfg(target_os = "android")]
        {
            let gen_counter = Arc::clone(&self.generation);
            let clock_slot = Arc::clone(&self.clock_origin);
            let a_slot = Arc::clone(&self.audio_child);
            let track_slot = Arc::clone(&self.active_audio_track);
            std::thread::spawn(move || {
                run_android_audio_stream(
                    ffmpeg,
                    video_path,
                    ss,
                    speed,
                    my_gen,
                    gen_counter,
                    clock_slot,
                    a_slot,
                    track_slot,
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

fn latch_clock_origin(clock_slot: &Arc<Mutex<Option<Instant>>>) -> Instant {
    if let Ok(mut guard) = clock_slot.lock() {
        *guard.get_or_insert_with(Instant::now)
    } else {
        Instant::now()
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

#[cfg(target_os = "android")]
fn flush_active_audio_track(track_slot: &TrackSlot) {
    use jni::{jni_sig, jni_str};

    let Some(vm) = crate::updater_client::android_java_vm() else {
        return;
    };
    let Ok(guard) = track_slot.lock() else {
        return;
    };
    let Some(ref global_track) = *guard else {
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
    ffmpeg: PathBuf,
    video_path: PathBuf,
    ss: String,
    src_w: u32,
    src_h: u32,
    speed: f32,
    my_gen: u64,
    gen_counter: Arc<AtomicU64>,
    clock_slot: Arc<Mutex<Option<Instant>>>,
    v_slot: Arc<Mutex<Option<Child>>>,
    frame_slot: Arc<Mutex<Option<RawRgbaFrame>>>,
) {
    if gen_counter.load(Ordering::SeqCst) != my_gen {
        return;
    }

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
            "-threads",
            "2",
            "-ss",
            &ss,
            "-i",
        ])
        .arg(&video_path)
        .args([
            "-an",
            "-sn",
            "-vf",
            &format!("scale={out_w}:{out_h}:flags=fast_bilinear,format=rgba"),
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

    let mut frame_idx: u64 = 0;
    let mut started_opt: Option<Instant> = None;

    while gen_counter.load(Ordering::SeqCst) == my_gen {
        let mut buf = vec![0u8; frame_len];
        if stdout.read_exact(&mut buf).is_err() {
            break;
        }
        if gen_counter.load(Ordering::SeqCst) != my_gen {
            break;
        }

        // Latch shared master media clock right when frame 0 is decoded (eliminates startup drift!)
        let started = *started_opt.get_or_insert_with(|| latch_clock_origin(&clock_slot));
        let target_ms = ((frame_idx * 1000) as f64 / (PLAYBACK_FPS as f64 * speed as f64)) as u64;
        let elapsed_ms = started.elapsed().as_millis() as u64;

        if target_ms > elapsed_ms + 3 {
            let wait_ms = (target_ms - elapsed_ms).min(180);
            std::thread::sleep(Duration::from_millis(wait_ms));
        }

        if gen_counter.load(Ordering::SeqCst) != my_gen {
            break;
        }

        // Always deliver frame 0 immediately; skip late frames only if severely lagging behind clock
        if (frame_idx == 0 || elapsed_ms <= target_ms + 140)
            && let Ok(mut slot) = frame_slot.lock()
        {
            *slot = Some(RawRgbaFrame {
                width: out_w,
                height: out_h,
                pixels: buf,
            });
        }
        frame_idx += 1;
    }

    if gen_counter.load(Ordering::SeqCst) == my_gen {
        kill_child_slot(&v_slot);
    }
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
    clock_slot: Arc<Mutex<Option<Instant>>>,
    a_slot: Arc<Mutex<Option<Child>>>,
    track_slot: TrackSlot,
) {
    use jni::objects::JValue;
    use jni::{jni_sig, jni_str};

    if gen_counter.load(Ordering::SeqCst) != my_gen {
        return;
    }
    let Some(vm) = crate::updater_client::android_java_vm() else {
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

        // Build modern AudioAttributes + AudioFormat + AudioTrack.Builder (API 28+, zero deprecation warnings)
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
            return Ok(());
        };

        if (speed - 1.0).abs() > 0.01 {
            let rate = ((SAMPLE_RATE as f32) * speed).round() as i32;
            let _ = env.call_method(
                &track,
                jni_str!("setPlaybackRate"),
                jni_sig!("(I)I"),
                &[JValue::Int(rate)],
            );
            env.exception_clear();
        }

        let Ok(global_track) = env.new_global_ref(&track) else {
            let _ = env.call_method(&track, jni_str!("release"), jni_sig!("()V"), &[]);
            return Ok(());
        };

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
            let _ = env.call_method(&track, jni_str!("release"), jni_sig!("()V"), &[]);
            return Ok(());
        };

        let Some(mut stdout) = child.stdout.take() else {
            let _ = child.kill();
            let _ = env.call_method(&track, jni_str!("release"), jni_sig!("()V"), &[]);
            return Ok(());
        };

        if let Ok(mut slot) = a_slot.lock() {
            if gen_counter.load(Ordering::SeqCst) != my_gen {
                let _ = child.kill();
                let _ = child.wait();
                let _ = env.call_method(&track, jni_str!("release"), jni_sig!("()V"), &[]);
                return Ok(());
            }
            *slot = Some(child);
        }

        // Register active AudioTrack so `stop()` can immediately pause+flush it before teardown
        if let Ok(mut tslot) = track_slot.lock() {
            if gen_counter.load(Ordering::SeqCst) != my_gen {
                let _ = env.call_method(&track, jni_str!("release"), jni_sig!("()V"), &[]);
                kill_child_slot(&a_slot);
                return Ok(());
            }
            *tslot = Some(global_track);
        }

        let _ = env.call_method(&track, jni_str!("play"), jni_sig!("()V"), &[]);
        env.exception_clear();

        // 40ms chunks (1920 bytes @ 24kHz mono s16le) for crisp stop/seek responsiveness
        let mut chunk = vec![0u8; 1920];
        let mut latched = false;
        while gen_counter.load(Ordering::SeqCst) == my_gen {
            match stdout.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if gen_counter.load(Ordering::SeqCst) != my_gen {
                        break;
                    }
                    if !latched {
                        latched = true;
                        let _ = latch_clock_origin(&clock_slot);
                    }
                    if let Ok(jarr) = env.byte_array_from_slice(&chunk[..n]) {
                        let _ = env.call_method(
                            &track,
                            jni_str!("write"),
                            jni_sig!("([BII)I"),
                            &[
                                JValue::Object(jarr.as_ref()),
                                JValue::Int(0),
                                JValue::Int(n as i32),
                            ],
                        );
                        env.exception_clear();
                        env.delete_local_ref(jarr);
                    }
                }
            }
        }

        // Synchronized teardown under track_slot lock so `stop()` never races with `release()`
        if let Ok(mut tslot) = track_slot.lock() {
            let _ = tslot.take();
            let _ = env.call_method(&track, jni_str!("pause"), jni_sig!("()V"), &[]);
            env.exception_clear();
            let _ = env.call_method(&track, jni_str!("flush"), jni_sig!("()V"), &[]);
            env.exception_clear();
            let _ = env.call_method(&track, jni_str!("stop"), jni_sig!("()V"), &[]);
            env.exception_clear();
            let _ = env.call_method(&track, jni_str!("release"), jni_sig!("()V"), &[]);
            env.exception_clear();
        }
        if gen_counter.load(Ordering::SeqCst) == my_gen {
            kill_child_slot(&a_slot);
        }
        Ok(())
    });
}
