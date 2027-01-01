//! Pure-Rust media analysis primitives (zero external dependencies):
//! - **WAV PCM / IEEE-Float reader & waveform peak generator** (`extract_wav_peaks`)
//!   for instant UI audio timeline rendering.
//! - **Adaptive energy VAD (Voice Activity Detection)** (`detect_speech_regions`) and
//!   cue-to-speech snapping (`snap_cues_to_speech`).
//! - **Shot-change / scene-cut importer & exporter** (`parse_shot_changes` supporting
//!   Subtitle Edit `.shotchanges`, FFmpeg `showinfo`/`scdet`, timecodes, and frame lists).

use crate::error::{Result, SubError};
use crate::model::Subtitle;
use crate::time::{FrameRate, Timestamp};

/// Metadata parsed from a RIFF/WAVE header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WavInfo {
    /// Sample rate in Hz (e.g. `16000`, `44100`, `48000`).
    pub sample_rate: u32,
    /// Number of interleaved audio channels.
    pub channels: u16,
    /// Bits per sample (`8`, `16`, `24`, `32`).
    pub bits_per_sample: u16,
    /// `true` if IEEE 32-bit floating-point PCM (`format_tag == 3`), `false` for integer PCM.
    pub is_float: bool,
    /// Total number of sample frames (samples per channel).
    pub total_frames: u64,
    /// Total audio duration.
    pub duration: Timestamp,
}

/// One downsampled waveform bucket covering `1 / peaks_per_second` seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WaveformPeak {
    /// Minimum normalized sample amplitude in `-1.0..=1.0`.
    pub min: f32,
    /// Maximum normalized sample amplitude in `-1.0..=1.0`.
    pub max: f32,
    /// Root-mean-square energy in `0.0..=1.0`.
    pub rms: f32,
}

/// Compact waveform representation ready for UI timeline rendering and speech detection.
#[derive(Debug, Clone)]
pub struct WaveformPeaks {
    /// Source WAV header information.
    pub info: WavInfo,
    /// Number of buckets per second (e.g. `100` → 10 ms per bucket).
    pub peaks_per_second: u32,
    /// Peak buckets in chronological order.
    pub peaks: Vec<WaveformPeak>,
}

/// Parses a RIFF/WAVE audio buffer (`8/16/24/32-bit` PCM or `32-bit IEEE float`, any
/// channel count) and generates compact downsampled `(min, max, rms)` waveform peaks.
pub fn extract_wav_peaks(wav_bytes: &[u8], peaks_per_second: u32) -> Result<WaveformPeaks> {
    if wav_bytes.len() < 44 || &wav_bytes[0..4] != b"RIFF" || &wav_bytes[8..12] != b"WAVE" {
        return Err(SubError::ParseError {
            format: "wav".into(),
            line: None,
            message: "invalid RIFF/WAVE header".into(),
        });
    }

    let mut fmt_tag = 0u16;
    let mut channels = 0u16;
    let mut sample_rate = 0u32;
    let mut bits_per_sample = 0u16;
    let mut is_float = false;
    let mut data_slice: Option<&[u8]> = None;

    let mut pos = 12usize;
    while pos + 8 <= wav_bytes.len() {
        let chunk_id = &wav_bytes[pos..pos + 4];
        let chunk_size = u32::from_le_bytes([
            wav_bytes[pos + 4],
            wav_bytes[pos + 5],
            wav_bytes[pos + 6],
            wav_bytes[pos + 7],
        ]) as usize;
        pos += 8;
        let end = pos.saturating_add(chunk_size).min(wav_bytes.len());
        let body = &wav_bytes[pos..end];

        if chunk_id == b"fmt " && body.len() >= 16 {
            fmt_tag = u16::from_le_bytes([body[0], body[1]]);
            channels = u16::from_le_bytes([body[2], body[3]]);
            sample_rate = u32::from_le_bytes([body[4], body[5], body[6], body[7]]);
            bits_per_sample = u16::from_le_bytes([body[14], body[15]]);
            is_float = if fmt_tag == 3 {
                true
            } else if fmt_tag == 0xFFFE && body.len() >= 26 {
                // WAVE_FORMAT_EXTENSIBLE SubFormat first 2 bytes: 1=PCM, 3=IEEE_FLOAT
                u16::from_le_bytes([body[24], body[25]]) == 3
            } else {
                false
            };
        } else if chunk_id == b"data" {
            data_slice = Some(body);
        }

        // RIFF chunks are word-aligned (padded by 1 byte when chunk_size is odd).
        let step = chunk_size.saturating_add(chunk_size & 1);
        match pos.checked_add(step) {
            Some(next) if next > pos => pos = next,
            _ => break,
        }
    }

    if !matches!(fmt_tag, 1 | 3 | 0xFFFE) || channels == 0 || sample_rate == 0 {
        return Err(SubError::UnsupportedFormat(format!(
            "unsupported WAV format tag {fmt_tag} (channels={channels}, rate={sample_rate})"
        )));
    }
    let bytes_per_sample = match (is_float, bits_per_sample) {
        (false, 8) => 1usize,
        (false, 16) => 2usize,
        (false, 24) => 3usize,
        (false, 32) | (true, 32) => 4usize,
        _ => {
            return Err(SubError::UnsupportedFormat(format!(
                "unsupported WAV bit depth {bits_per_sample} (float={is_float})"
            )));
        }
    };

    let data = data_slice.ok_or_else(|| SubError::ParseError {
        format: "wav".into(),
        line: None,
        message: "WAV file missing 'data' chunk".into(),
    })?;

    let frame_bytes = bytes_per_sample * (channels as usize);
    let total_frames = (data.len() / frame_bytes) as u64;
    let duration_us = ((total_frames as u128 * 1_000_000) / sample_rate as u128)
        .min(i64::MAX as u128) as i64;
    let pps = peaks_per_second.clamp(1, 1000);
    let frames_per_bucket = ((sample_rate as u64) / (pps as u64)).max(1) as usize;
    let bucket_count = (total_frames as usize).div_ceil(frames_per_bucket);
    let mut peaks = Vec::with_capacity(bucket_count);

    let mut frame_idx = 0usize;
    let total_frames_usize = total_frames as usize;
    while frame_idx < total_frames_usize {
        let bucket_end = (frame_idx + frames_per_bucket).min(total_frames_usize);
        let mut min_v = 0.0f32;
        let mut max_v = 0.0f32;
        let mut sum_sq = 0.0f64;
        let mut count = 0u64;

        for fi in frame_idx..bucket_end {
            let base = fi * frame_bytes;
            let mut mono = 0.0f32;
            for ch in 0..(channels as usize) {
                let off = base + ch * bytes_per_sample;
                mono += decode_sample(&data[off..off + bytes_per_sample], bits_per_sample, is_float);
            }
            mono /= channels as f32;
            if count == 0 {
                min_v = mono;
                max_v = mono;
            } else {
                min_v = min_v.min(mono);
                max_v = max_v.max(mono);
            }
            sum_sq += (mono as f64) * (mono as f64);
            count += 1;
        }

        let rms = if count > 0 {
            (sum_sq / count as f64).sqrt() as f32
        } else {
            0.0
        };
        peaks.push(WaveformPeak {
            min: min_v,
            max: max_v,
            rms,
        });
        frame_idx = bucket_end;
    }

    Ok(WaveformPeaks {
        info: WavInfo {
            sample_rate,
            channels,
            bits_per_sample,
            is_float,
            total_frames,
            duration: Timestamp::from_micros(duration_us),
        },
        peaks_per_second: pps,
        peaks,
    })
}

fn decode_sample(bytes: &[u8], bits: u16, is_float: bool) -> f32 {
    match (is_float, bits) {
        (false, 8) => (bytes[0] as f32 - 128.0) / 128.0,
        (false, 16) => (i16::from_le_bytes([bytes[0], bytes[1]]) as f32) / 32768.0,
        (false, 24) => {
            let sign = if (bytes[2] & 0x80) != 0 { 0xFF } else { 0x00 };
            let v = i32::from_le_bytes([bytes[0], bytes[1], bytes[2], sign]);
            (v as f32) / 8_388_608.0
        }
        (false, 32) => {
            let v = i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
            ((v as f64) / 2_147_483_648.0) as f32
        }
        (true, 32) => {
            let v = f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
            if v.is_finite() { v.clamp(-1.0, 1.0) } else { 0.0 }
        }
        _ => 0.0,
    }
}

/// Encodes interleaved signed 16-bit PCM samples into a standard RIFF/WAVE byte buffer.
pub fn encode_wav_pcm16(sample_rate: u32, channels: u16, samples: &[i16]) -> Vec<u8> {
    let channels = channels.max(1);
    let data_bytes = (samples.len() * 2) as u32;
    let byte_rate = sample_rate.saturating_mul(channels as u32).saturating_mul(2);
    let block_align = channels.saturating_mul(2);
    let riff_size = 36u32.saturating_add(data_bytes);

    let mut out = Vec::with_capacity(44 + samples.len() * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

/// Configuration for [`detect_speech_regions`].
#[derive(Debug, Clone)]
pub struct VadOptions {
    /// Minimum absolute RMS threshold (`0.0..=1.0`, default: `0.03`).
    pub threshold_rms: f32,
    /// Adaptive multiplier applied to the estimated 20th-percentile noise floor (default: `2.5`).
    pub adaptive_multiplier: f32,
    /// Minimum speech segment duration in milliseconds (default: `150`).
    pub min_speech_ms: i64,
    /// Silence gaps shorter than this (ms) bridge adjacent speech segments (default: `250`).
    pub min_silence_ms: i64,
    /// Padding added around each detected speech segment in milliseconds (default: `40`).
    pub pad_ms: i64,
}

impl Default for VadOptions {
    fn default() -> Self {
        Self {
            threshold_rms: 0.03,
            adaptive_multiplier: 2.5,
            min_speech_ms: 150,
            min_silence_ms: 250,
            pad_ms: 40,
        }
    }
}

/// A detected speech / voice-activity interval in an audio track.
#[derive(Debug, Clone, PartialEq)]
pub struct SpeechRegion {
    /// Start timestamp of active speech.
    pub start: Timestamp,
    /// End timestamp of active speech.
    pub end: Timestamp,
    /// Peak RMS energy observed within this region.
    pub peak_rms: f32,
}

/// Detects active speech intervals from [`WaveformPeaks`] using adaptive noise-floor
/// energy thresholding with hangover silence bridging.
pub fn detect_speech_regions(waveform: &WaveformPeaks, opts: &VadOptions) -> Vec<SpeechRegion> {
    if waveform.peaks.is_empty() || waveform.peaks_per_second == 0 {
        return Vec::new();
    }

    let mut rms_sorted: Vec<f32> = waveform.peaks.iter().map(|p| p.rms).collect();
    rms_sorted.sort_by(|a, b| a.total_cmp(b));
    let noise_floor = rms_sorted[rms_sorted.len() / 5];
    let threshold = opts
        .threshold_rms
        .max(noise_floor * opts.adaptive_multiplier.max(1.0));

    let bucket_us = 1_000_000i64 / (waveform.peaks_per_second as i64);
    let min_silence_us = opts.min_silence_ms.max(0).saturating_mul(1_000);
    let min_speech_us = opts.min_speech_ms.max(1).saturating_mul(1_000);
    let pad_us = opts.pad_ms.max(0).saturating_mul(1_000);

    // 1. Collect raw active runs.
    let mut raw: Vec<SpeechRegion> = Vec::new();
    let mut active_start: Option<usize> = None;
    let mut active_peak = 0.0f32;

    for (i, p) in waveform.peaks.iter().enumerate() {
        if p.rms >= threshold {
            if active_start.is_none() {
                active_start = Some(i);
                active_peak = p.rms;
            } else {
                active_peak = active_peak.max(p.rms);
            }
        } else if let Some(s) = active_start.take() {
            raw.push(SpeechRegion {
                start: Timestamp::from_micros(s as i64 * bucket_us),
                end: Timestamp::from_micros(i as i64 * bucket_us),
                peak_rms: active_peak,
            });
        }
    }
    if let Some(s) = active_start {
        raw.push(SpeechRegion {
            start: Timestamp::from_micros(s as i64 * bucket_us),
            end: waveform.info.duration,
            peak_rms: active_peak,
        });
    }

    // 2. Merge runs separated by short silences (`< min_silence_us`).
    let mut merged: Vec<SpeechRegion> = Vec::new();
    for r in raw {
        if let Some(last) = merged.last_mut()
            && r.start.as_micros() - last.end.as_micros() <= min_silence_us
        {
            last.end = r.end;
            last.peak_rms = last.peak_rms.max(r.peak_rms);
            continue;
        }
        merged.push(r);
    }

    // 3. Filter short blips and apply symmetric padding clamped to `[0, duration]`.
    let max_us = waveform.info.duration.as_micros();
    let mut out: Vec<SpeechRegion> = Vec::new();
    for mut r in merged {
        if r.end.as_micros() - r.start.as_micros() < min_speech_us {
            continue;
        }
        r.start = Timestamp::from_micros((r.start.as_micros() - pad_us).max(0));
        r.end = Timestamp::from_micros((r.end.as_micros() + pad_us).min(max_us));
        if let Some(prev) = out.last_mut()
            && r.start <= prev.end
        {
            prev.end = prev.end.max(r.end);
            prev.peak_rms = prev.peak_rms.max(r.peak_rms);
        } else {
            out.push(r);
        }
    }
    out
}

/// Snaps cue start/end timestamps to nearby [`SpeechRegion`] onsets/offsets within
/// `max_snap_ms` while preserving a minimum gap of `min_gap_ms` between adjacent cues.
///
/// Returns the number of cues whose timing was adjusted.
pub fn snap_cues_to_speech(
    sub: &mut Subtitle,
    regions: &[SpeechRegion],
    max_snap_ms: i64,
    min_gap_ms: i64,
) -> usize {
    if regions.is_empty() || sub.cues.is_empty() {
        return 0;
    }
    let tol_us = max_snap_ms.max(0).saturating_mul(1_000);
    let min_gap_us = min_gap_ms.max(0).saturating_mul(1_000);
    let mut adjusted = 0usize;
    let n = sub.cues.len();

    for i in 0..n {
        let orig_start = sub.cues[i].start;
        let orig_end = sub.cues[i].end;
        let mut new_start = orig_start;
        let mut new_end = orig_end;

        if let Some(best_s) = regions
            .iter()
            .map(|r| r.start)
            .min_by_key(|t| (t.as_micros() - orig_start.as_micros()).abs())
            && (best_s.as_micros() - orig_start.as_micros()).abs() <= tol_us
        {
            new_start = best_s;
        }
        if let Some(best_e) = regions
            .iter()
            .map(|r| r.end)
            .min_by_key(|t| (t.as_micros() - orig_end.as_micros()).abs())
            && (best_e.as_micros() - orig_end.as_micros()).abs() <= tol_us
        {
            new_end = best_e;
        }

        // Clamp against previous cue end.
        if i > 0 {
            let floor = sub.cues[i - 1].end.as_micros() + min_gap_us;
            if new_start.as_micros() < floor {
                new_start = orig_start.max(Timestamp::from_micros(floor));
            }
        }
        if new_end > new_start && (new_start != orig_start || new_end != orig_end) {
            sub.cues[i].start = new_start;
            sub.cues[i].end = new_end;
            adjusted += 1;
        }
    }
    adjusted
}

/// Parses shot-change / scene-cut timestamps from:
/// - Subtitle Edit `.shotchanges` files (decimal seconds or integer frame numbers)
/// - FFmpeg `showinfo` / `scdet` logs (`pts_time:12.345`, `lavfi.scd.time=12.345`)
/// - SMPTE (`HH:MM:SS:FF`) or wall-clock (`HH:MM:SS.mmm` / `HH:MM:SS,mmm`) timecodes
///
/// Returns sorted, deduplicated [`Timestamp`]s ready for `sync::snap_to_shot_changes`
/// and `tools::beautify_timecodes`.
pub fn parse_shot_changes(text: &str, fps: FrameRate) -> Vec<Timestamp> {
    let mut out = Vec::new();
    let trimmed_lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect();

    for line in trimmed_lines {
        // 1. FFmpeg `pts_time:12.345` or `lavfi.scd.time=12.345`
        if let Some(secs) = extract_key_float(line, "pts_time:")
            .or_else(|| extract_key_float(line, "lavfi.scd.time="))
        {
            out.push(Timestamp::from_micros((secs * 1_000_000.0).round() as i64));
            continue;
        }
        // 2. SMPTE `HH:MM:SS:FF` or `HH:MM:SS;FF`
        if let Some(ts) = parse_smpte_or_clock(line, fps) {
            out.push(ts);
            continue;
        }
        // 3. Decimal seconds (`12.345` or `12,345`)
        if line.contains('.') || line.contains(',') {
            let norm = line.replace(',', ".");
            if let Ok(secs) = norm.parse::<f64>()
                && secs.is_finite()
                && secs >= 0.0
            {
                out.push(Timestamp::from_micros((secs * 1_000_000.0).round() as i64));
                continue;
            }
        }
        // 4. Pure integer frame number
        if line.bytes().all(|b| b.is_ascii_digit())
            && let Ok(frame) = line.parse::<i64>()
        {
            out.push(Timestamp::from_frame(frame, fps));
        }
    }

    out.sort();
    out.dedup();
    out
}

/// Formats shot changes as decimal seconds (Subtitle Edit `.shotchanges` seconds style).
pub fn format_shot_changes_seconds(timestamps: &[Timestamp]) -> String {
    let mut out = String::new();
    for ts in timestamps {
        let secs = (ts.as_micros() as f64) / 1_000_000.0;
        out.push_str(&format!("{secs:.3}\n"));
    }
    out
}

/// Formats shot changes as integer frame numbers at `fps`.
pub fn format_shot_changes_frames(timestamps: &[Timestamp], fps: FrameRate) -> String {
    let mut out = String::new();
    for ts in timestamps {
        let frame = ts.to_frame(fps);
        out.push_str(&format!("{frame}\n"));
    }
    out
}

fn extract_key_float(line: &str, key: &str) -> Option<f64> {
    let idx = line.find(key)?;
    let rest = line[idx + key.len()..].trim_start();
    let token: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
        .collect();
    let val = token.parse::<f64>().ok()?;
    (val.is_finite() && val >= 0.0).then_some(val)
}

fn parse_smpte_or_clock(s: &str, fps: FrameRate) -> Option<Timestamp> {
    let token = s.split_whitespace().next()?;
    let colon_count = token.bytes().filter(|&b| b == b':').count();
    let semi_count = token.bytes().filter(|&b| b == b';').count();
    if colon_count == 3 || (colon_count == 2 && semi_count == 1) {
        let parts: Vec<&str> = token.split([':', ';']).collect();
        if parts.len() == 4 {
            let h: i64 = parts[0].parse().ok()?;
            let m: i64 = parts[1].parse().ok()?;
            let sec: i64 = parts[2].parse().ok()?;
            let frames: i64 = parts[3].parse().ok()?;
            let base_us = (h * 3600 + m * 60 + sec) * 1_000_000;
            let frame_us = Timestamp::from_frame(frames, fps).as_micros();
            return Some(Timestamp::from_micros(base_us + frame_us));
        }
    }
    if colon_count == 2 && (token.contains('.') || token.contains(',')) {
        return Timestamp::parse_any(token).ok();
    }
    None
}
