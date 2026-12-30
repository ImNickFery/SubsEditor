#![forbid(unsafe_code)]
//! Zero-dependency media analysis helpers for the subtitle editor UI:
//! - Dual-envelope **SWFM** waveform mipmap pyramid (`Peak` + `RMS`) for 120fps Canvas rendering
//! - Adaptive noise-floor Voice Activity Detection (**VAD**) segmenter
//! - 64-bin luminance histogram **Chi-Squared shot-change detector** feeding `subcore::sync`

use subcore::time::Timestamp;

/// Magic bytes for binary `SWFM` waveform cache files.
pub const SWFM_MAGIC: &[u8; 4] = b"SWFM";

/// Binary format version for [`WaveformMipmap`] (v3: 250Hz 4ms signed pos/neg/rms peaks, PTS-aligned).
pub const SWFM_VERSION: u16 = 3;

/// One dual-envelope signed waveform sample (quantized `0..=255` for compact memory and crisp Subtitle Edit rendering).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WaveformBin {
    /// Maximum positive excursion above zero (`0..=255`).
    pub pos_peak: u8,
    /// Maximum negative excursion below zero (`0..=255`).
    pub neg_peak: u8,
    /// Root-mean-square energy (`0..=255`).
    pub rms: u8,
}

impl WaveformBin {
    /// Absolute peak amplitude (`max(pos_peak, neg_peak)`).
    pub const fn peak(self) -> u8 {
        if self.pos_peak >= self.neg_peak {
            self.pos_peak
        } else {
            self.neg_peak
        }
    }
}

/// Streaming incremental builder for [`WaveformMipmap`] requiring O(1) audio RAM even for 4-hour movies.
pub struct WaveformStreamBuilder {
    sr: u64,
    bin_ms: u64,
    samples_per_bin: usize,
    total_samples: u64,
    cur_count: usize,
    cur_pos_max: i32,
    cur_neg_max: i32,
    cur_sum_sq: f64,
    pending_byte: Option<u8>,
    level0: Vec<WaveformBin>,
}

impl WaveformStreamBuilder {
    /// Creates a new incremental builder for mono `s16le` PCM at `sample_rate_hz`.
    pub fn new(sample_rate_hz: u32, base_bin_ms: u32) -> Self {
        let sr = sample_rate_hz.max(1) as u64;
        let bin_ms = base_bin_ms.max(1) as u64;
        let samples_per_bin = ((sr * bin_ms) / 1000).max(1) as usize;
        Self {
            sr,
            bin_ms,
            samples_per_bin,
            total_samples: 0,
            cur_count: 0,
            cur_pos_max: 0,
            cur_neg_max: 0,
            cur_sum_sq: 0.0,
            pending_byte: None,
            level0: Vec::new(),
        }
    }

    #[inline]
    fn push_sample(&mut self, s: i16) {
        let v = s as i32;
        if v > self.cur_pos_max {
            self.cur_pos_max = v;
        } else if -v > self.cur_neg_max {
            self.cur_neg_max = -v;
        }
        let norm = (s as f64) / 32768.0;
        self.cur_sum_sq += norm * norm;
        self.cur_count += 1;
        self.total_samples += 1;
        if self.cur_count >= self.samples_per_bin {
            self.flush_bin();
        }
    }

    fn flush_bin(&mut self) {
        if self.cur_count == 0 {
            return;
        }
        let pos_peak = ((self.cur_pos_max as f64 / 32768.0).clamp(0.0, 1.0) * 255.0).round() as u8;
        let neg_peak = ((self.cur_neg_max as f64 / 32768.0).clamp(0.0, 1.0) * 255.0).round() as u8;
        let rms_norm = (self.cur_sum_sq / (self.cur_count as f64))
            .sqrt()
            .clamp(0.0, 1.0);
        let rms = (rms_norm * 255.0).round() as u8;
        self.level0.push(WaveformBin {
            pos_peak,
            neg_peak,
            rms,
        });
        self.cur_count = 0;
        self.cur_pos_max = 0;
        self.cur_neg_max = 0;
        self.cur_sum_sq = 0.0;
    }

    /// Feeds an arbitrary chunk of raw little-endian signed 16-bit PCM bytes.
    pub fn push_s16le_bytes(&mut self, bytes: &[u8]) {
        let mut slice = bytes;
        if let Some(lo) = self.pending_byte.take() {
            if let Some((&hi, rest)) = slice.split_first() {
                self.push_sample(i16::from_le_bytes([lo, hi]));
                slice = rest;
            } else {
                self.pending_byte = Some(lo);
                return;
            }
        }
        let (chunks, rem) = slice.as_chunks::<2>();
        for &pair in chunks {
            self.push_sample(i16::from_le_bytes(pair));
        }
        if let Some(&b) = rem.first() {
            self.pending_byte = Some(b);
        }
    }

    /// Returns total audio samples ingested so far.
    pub fn total_samples(&self) -> u64 {
        self.total_samples
    }

    /// Finalizes the 6-level [`WaveformMipmap`] pyramid.
    pub fn finish(mut self) -> WaveformMipmap {
        self.flush_bin();
        let duration_us = ((self.total_samples as u128 * 1_000_000u128) / self.sr as u128) as u64;
        let mut levels = vec![self.level0];
        for _ in 1..6 {
            let prev = levels.last().unwrap();
            if prev.len() <= 1 {
                break;
            }
            let mut next = Vec::with_capacity(prev.len().div_ceil(2));
            for pair in prev.chunks(2) {
                let pos_peak = pair.iter().map(|b| b.pos_peak).max().unwrap_or(0);
                let neg_peak = pair.iter().map(|b| b.neg_peak).max().unwrap_or(0);
                let rms =
                    (pair.iter().map(|b| b.rms as u16).sum::<u16>() / (pair.len() as u16)) as u8;
                next.push(WaveformBin {
                    pos_peak,
                    neg_peak,
                    rms,
                });
            }
            levels.push(next);
        }
        WaveformMipmap {
            base_bin_us: self.bin_ms * 1000,
            duration_us,
            levels,
        }
    }
}

/// Multi-resolution waveform pyramid (`6` mipmap levels, doubling bucket size per level).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaveformMipmap {
    /// Base sample duration per level-0 bin in microseconds.
    pub base_bin_us: u64,
    /// Total audio duration covered in microseconds.
    pub duration_us: u64,
    /// Pyramid levels (`levels[0]` is finest, `levels[k]` halves resolution of `levels[k - 1]`).
    pub levels: Vec<Vec<WaveformBin>>,
}

impl WaveformMipmap {
    /// Computes a 6-level dual-envelope signed pyramid from mono signed 16-bit PCM samples.
    pub fn from_pcm_i16(samples: &[i16], sample_rate_hz: u32, base_bin_ms: u32) -> Self {
        let sr = sample_rate_hz.max(1) as u64;
        let bin_ms = base_bin_ms.max(1) as u64;
        let samples_per_bin = ((sr * bin_ms) / 1000).max(1) as usize;
        let duration_us = ((samples.len() as u128 * 1_000_000u128) / sr as u128) as u64;

        let mut level0 = Vec::with_capacity(samples.len().div_ceil(samples_per_bin));
        for chunk in samples.chunks(samples_per_bin) {
            let mut pos_max: i32 = 0;
            let mut neg_max: i32 = 0;
            let mut sum_sq: f64 = 0.0;
            for &s in chunk {
                let v = s as i32;
                if v > pos_max {
                    pos_max = v;
                } else if -v > neg_max {
                    neg_max = -v;
                }
                let norm = (s as f64) / 32768.0;
                sum_sq += norm * norm;
            }
            let pos_peak = ((pos_max as f64 / 32768.0).clamp(0.0, 1.0) * 255.0).round() as u8;
            let neg_peak = ((neg_max as f64 / 32768.0).clamp(0.0, 1.0) * 255.0).round() as u8;
            let rms_norm = (sum_sq / (chunk.len().max(1) as f64)).sqrt().clamp(0.0, 1.0);
            let rms = (rms_norm * 255.0).round() as u8;
            level0.push(WaveformBin {
                pos_peak,
                neg_peak,
                rms,
            });
        }

        let mut levels = vec![level0];
        for _ in 1..6 {
            let prev = levels.last().unwrap();
            if prev.len() <= 1 {
                break;
            }
            let mut next = Vec::with_capacity(prev.len().div_ceil(2));
            for pair in prev.chunks(2) {
                let pos_peak = pair.iter().map(|b| b.pos_peak).max().unwrap_or(0);
                let neg_peak = pair.iter().map(|b| b.neg_peak).max().unwrap_or(0);
                let rms = (pair.iter().map(|b| b.rms as u16).sum::<u16>() / (pair.len() as u16)) as u8;
                next.push(WaveformBin {
                    pos_peak,
                    neg_peak,
                    rms,
                });
            }
            levels.push(next);
        }

        Self {
            base_bin_us: bin_ms * 1000,
            duration_us,
            levels,
        }
    }

    /// Computes a stable global 99th-percentile reference peak across the entire track
    /// so quiet passages stay truly flat instead of pumping up when panning/playing.
    pub fn global_reference_peak(&self) -> u8 {
        let Some(bins) = self
            .levels
            .get(3)
            .or_else(|| self.levels.last())
            .filter(|b| !b.is_empty())
        else {
            return 128;
        };
        let mut hist = [0u32; 256];
        for b in bins {
            hist[b.peak() as usize] += 1;
        }
        let target = ((bins.len() as f64) * 0.99) as u32;
        let mut acc = 0u32;
        for (val, &cnt) in hist.iter().enumerate() {
            acc += cnt;
            if acc >= target {
                return (val as u8).max(32);
            }
        }
        200
    }

    /// Picks the best mipmap level for a requested visible span and pixel width.
    pub fn slice_for_viewport(
        &self,
        start_us: u64,
        end_us: u64,
        viewport_px: usize,
    ) -> (u64, &[WaveformBin]) {
        if self.levels.is_empty() || self.base_bin_us == 0 || viewport_px == 0 || end_us <= start_us
        {
            return (self.base_bin_us.max(1), &[]);
        }
        let span = end_us - start_us;
        let ideal_bin_us = (span / (viewport_px as u64)).max(1);

        let mut chosen_idx = 0usize;
        for (i, _) in self.levels.iter().enumerate() {
            let Some(bin_us) = self.base_bin_us.checked_shl(i as u32) else {
                break;
            };
            if bin_us <= ideal_bin_us {
                chosen_idx = i;
            }
        }

        let Some(bin_us) = self.base_bin_us.checked_shl(chosen_idx as u32).filter(|&v| v > 0) else {
            return (self.base_bin_us.max(1), &[]);
        };
        let bins = &self.levels[chosen_idx];
        let s_idx = (start_us / bin_us) as usize;
        let e_idx = (end_us.div_ceil(bin_us) as usize).min(bins.len());
        if s_idx >= bins.len() || s_idx >= e_idx {
            return (bin_us, &[]);
        }
        (bin_us, &bins[s_idx..e_idx])
    }

    /// Encodes this pyramid into compact binary `SWFM` bytes for on-disk caching.
    pub fn encode_swfm(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(SWFM_MAGIC);
        out.extend_from_slice(&SWFM_VERSION.to_le_bytes());
        out.extend_from_slice(&(self.levels.len() as u16).to_le_bytes());
        out.extend_from_slice(&self.base_bin_us.to_le_bytes());
        out.extend_from_slice(&self.duration_us.to_le_bytes());
        for level in &self.levels {
            out.extend_from_slice(&(level.len() as u32).to_le_bytes());
            for b in level {
                out.push(b.pos_peak);
                out.push(b.neg_peak);
                out.push(b.rms);
            }
        }
        out
    }

    /// Decodes a binary `SWFM` cache buffer produced by [`Self::encode_swfm`].
    pub fn decode_swfm(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < 24 || &bytes[0..4] != SWFM_MAGIC {
            return None;
        }
        let version = u16::from_le_bytes([bytes[4], bytes[5]]);
        if version != SWFM_VERSION {
            return None;
        }
        let level_count = u16::from_le_bytes([bytes[6], bytes[7]]) as usize;
        let base_bin_us = u64::from_le_bytes(bytes[8..16].try_into().ok()?);
        let duration_us = u64::from_le_bytes(bytes[16..24].try_into().ok()?);
        if level_count == 0
            || level_count > 16
            || base_bin_us == 0
            || base_bin_us.checked_shl((level_count - 1) as u32).is_none()
        {
            return None;
        }
        let mut cursor = 24usize;
        let mut levels = Vec::with_capacity(level_count);
        for _ in 0..level_count {
            let hdr_end = cursor.checked_add(4)?;
            if hdr_end > bytes.len() {
                return None;
            }
            let count = u32::from_le_bytes(bytes[cursor..hdr_end].try_into().ok()?) as usize;
            cursor = hdr_end;
            let byte_len = count.checked_mul(3)?;
            let data_end = cursor.checked_add(byte_len)?;
            if data_end > bytes.len() {
                return None;
            }
            let mut bins = Vec::with_capacity(count);
            for i in 0..count {
                bins.push(WaveformBin {
                    pos_peak: bytes[cursor + i * 3],
                    neg_peak: bytes[cursor + i * 3 + 1],
                    rms: bytes[cursor + i * 3 + 2],
                });
            }
            cursor = data_end;
            levels.push(bins);
        }
        Some(Self {
            base_bin_us,
            duration_us,
            levels,
        })
    }
}

/// Detected speech interval from adaptive noise-floor VAD.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VadSegment {
    /// Segment start time.
    pub start: Timestamp,
    /// Segment end time.
    pub end: Timestamp,
}

/// Estimates speech intervals from a [`WaveformMipmap`] using adaptive noise-floor thresholding.
pub fn detect_vad_segments(mipmap: &WaveformMipmap, min_speech_ms: i64, bridge_silence_ms: i64) -> Vec<VadSegment> {
    let Some(bins) = mipmap.levels.first() else {
        return Vec::new();
    };
    if bins.is_empty() {
        return Vec::new();
    }

    // Estimate noise floor using the 20th percentile RMS energy.
    let mut rms_sorted: Vec<u8> = bins.iter().map(|b| b.rms).collect();
    rms_sorted.sort_unstable();
    let p20 = rms_sorted[rms_sorted.len() / 5] as u16;
    let threshold = (p20 * 2 + 12).clamp(10, 120) as u8;

    let bin_us = mipmap.base_bin_us as i64;
    let mut raw: Vec<VadSegment> = Vec::new();
    let mut active_start: Option<i64> = None;

    for (i, b) in bins.iter().enumerate() {
        let t_us = (i as i64) * bin_us;
        if b.rms >= threshold {
            if active_start.is_none() {
                active_start = Some(t_us);
            }
        } else if let Some(s) = active_start.take() {
            raw.push(VadSegment {
                start: Timestamp::from_micros(s),
                end: Timestamp::from_micros(t_us),
            });
        }
    }
    if let Some(s) = active_start {
        raw.push(VadSegment {
            start: Timestamp::from_micros(s),
            end: Timestamp::from_micros((bins.len() as i64) * bin_us),
        });
    }

    // Bridge tiny pauses inside a sentence.
    let bridge_us = bridge_silence_ms * 1000;
    let mut bridged: Vec<VadSegment> = Vec::new();
    for seg in raw {
        if let Some(prev) = bridged.last_mut()
            && (seg.start - prev.end).as_micros() <= bridge_us
        {
            prev.end = seg.end;
            continue;
        }
        bridged.push(seg);
    }

    let min_us = min_speech_ms * 1000;
    bridged
        .into_iter()
        .filter(|s| (s.end - s.start).as_micros() >= min_us)
        .collect()
}

/// Computes a 64-bin luminance histogram (`0..=255` -> `0..64`) for a grayscale luma buffer.
pub fn luma_histogram_64(luma: &[u8]) -> [u32; 64] {
    let mut hist = [0u32; 64];
    for &px in luma {
        hist[(px >> 2) as usize] += 1;
    }
    hist
}

/// Detects scene cuts from `(timestamp, histogram)` frame descriptors using Chi-Squared distance.
pub fn detect_shot_changes_luma64(frames: &[(Timestamp, [u32; 64])], threshold: f64) -> Vec<Timestamp> {
    if frames.len() < 2 {
        return Vec::new();
    }
    let mut cuts = Vec::new();
    for pair in frames.windows(2) {
        let (_, h1) = pair[0];
        let (ts2, h2) = pair[1];
        let mut chi2 = 0.0f64;
        for i in 0..64 {
            let a = h1[i] as f64;
            let b = h2[i] as f64;
            let sum = a + b;
            if sum > 0.0 {
                let d = a - b;
                chi2 += (d * d) / sum;
            }
        }
        let total_px: f64 = h1.iter().map(|&v| v as f64).sum::<f64>().max(1.0);
        if (chi2 / total_px) >= threshold {
            cuts.push(ts2);
        }
    }
    cuts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swfm_roundtrip_and_slice() {
        let mut samples = vec![0i16; 16_000];
        for (i, s) in samples.iter_mut().enumerate().skip(4_000).take(6_000) {
            *s = if i % 2 == 0 { 16_000 } else { -16_000 };
        }
        let mip = WaveformMipmap::from_pcm_i16(&samples, 16_000, 20);
        assert!(mip.levels.len() >= 4);
        assert_eq!(mip.duration_us, 1_000_000);

        let encoded = mip.encode_swfm();
        let decoded = WaveformMipmap::decode_swfm(&encoded).expect("valid SWFM");
        assert_eq!(decoded, mip);

        let (bin_us, slice) = decoded.slice_for_viewport(250_000, 625_000, 100);
        assert!(bin_us >= decoded.base_bin_us);
        assert!(!slice.is_empty());
        assert!(slice.iter().all(|b| b.peak() >= b.rms));
        assert!(decoded.global_reference_peak() >= 100);
    }

    #[test]
    fn streaming_builder_matches_batch_mipmap() {
        let mut samples = vec![0i16; 16_047];
        for (i, s) in samples.iter_mut().enumerate() {
            *s = if i % 7 < 3 { 12_345 } else { -8_192 };
        }
        let batch = WaveformMipmap::from_pcm_i16(&samples, 4_000, 20);
        let raw_bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        let mut builder = WaveformStreamBuilder::new(4_000, 20);
        // Feed odd-sized chunks to test cross-chunk byte boundary handling
        for chunk in raw_bytes.chunks(137) {
            builder.push_s16le_bytes(chunk);
        }
        let streamed = builder.finish();
        assert_eq!(streamed, batch);
    }

    #[test]
    fn vad_detects_speech_burst() {
        let mut samples = vec![0i16; 48_000]; // 3s @ 16kHz
        for s in samples.iter_mut().skip(16_000).take(16_000) {
            *s = 12_000;
        }
        let mip = WaveformMipmap::from_pcm_i16(&samples, 16_000, 20);
        let segs = detect_vad_segments(&mip, 200, 120);
        assert_eq!(segs.len(), 1);
        assert!(segs[0].start.as_millis_rounded() >= 900);
        assert!(segs[0].end.as_millis_rounded() <= 2_100);
    }

    #[test]
    fn shot_change_detector_finds_luma_cut() {
        let dark = luma_histogram_64(&vec![16u8; 640]);
        let bright = luma_histogram_64(&vec![220u8; 640]);
        let frames = vec![
            (Timestamp::from_millis(0), dark),
            (Timestamp::from_millis(1000), dark),
            (Timestamp::from_millis(2000), bright),
            (Timestamp::from_millis(3000), bright),
        ];
        let cuts = detect_shot_changes_luma64(&frames, 0.5);
        assert_eq!(cuts, vec![Timestamp::from_millis(2000)]);
    }
}
