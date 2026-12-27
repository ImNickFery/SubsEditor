//! High-precision integer timing, rational frame rates, and SMPTE conversions.
//!
//! Unlike Subtitle Edit's `double`-based millisecond `TimeCode` (which can suffer
//! from floating-point drift across repeated frame-rate conversions), [`Timestamp`]
//! stores exact signed microseconds (`i64`), giving:
//! - Microsecond precision (1000x finer than milliseconds).
//! - Exact integer addition, subtraction, and duration calculations.
//! - Zero drift across round-trip edits and ~292,000 years of representable range.

use crate::error::{Result, SubError};
use std::fmt;
use std::ops::{Add, AddAssign, Neg, Sub, SubAssign};

/// Number of microseconds in one millisecond.
pub const MICROS_PER_MS: i64 = 1_000;
/// Number of microseconds in one second.
pub const MICROS_PER_SEC: i64 = 1_000_000;
/// Number of microseconds in one minute.
pub const MICROS_PER_MIN: i64 = 60 * MICROS_PER_SEC;
/// Number of microseconds in one hour.
pub const MICROS_PER_HOUR: i64 = 60 * MICROS_PER_MIN;

/// Exact signed timestamp in microseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Timestamp(i64);

impl Timestamp {
    /// Zero timestamp (`00:00:00.000`).
    pub const ZERO: Self = Self(0);

    /// Creates a timestamp from microseconds.
    #[inline]
    pub const fn from_micros(us: i64) -> Self {
        Self(us)
    }

    /// Creates a timestamp from milliseconds.
    #[inline]
    pub const fn from_millis(ms: i64) -> Self {
        Self(ms.saturating_mul(MICROS_PER_MS))
    }

    /// Creates a timestamp from centiseconds (10ms units, used by ASS/SSA and SubViewer).
    #[inline]
    pub const fn from_centis(cs: i64) -> Self {
        Self(cs.saturating_mul(10 * MICROS_PER_MS))
    }

    /// Creates a timestamp from deciseconds (100ms units, used by MPL2).
    #[inline]
    pub const fn from_decis(ds: i64) -> Self {
        Self(ds.saturating_mul(100 * MICROS_PER_MS))
    }

    /// Creates a timestamp from floating-point seconds (rounded to nearest microsecond).
    #[inline]
    pub fn from_secs_f64(secs: f64) -> Self {
        Self((secs * MICROS_PER_SEC as f64).round() as i64)
    }

    /// Creates a timestamp from hours, minutes, seconds, and milliseconds.
    #[inline]
    pub const fn from_hms_ms(h: i64, m: i64, s: i64, ms: i64) -> Self {
        let total = h
            .saturating_mul(MICROS_PER_HOUR)
            .saturating_add(m.saturating_mul(MICROS_PER_MIN))
            .saturating_add(s.saturating_mul(MICROS_PER_SEC))
            .saturating_add(ms.saturating_mul(MICROS_PER_MS));
        Self(total)
    }

    /// Returns total microseconds.
    #[inline]
    pub const fn as_micros(self) -> i64 {
        self.0
    }

    /// Returns total milliseconds rounded half-away-from-zero.
    #[inline]
    pub const fn as_millis_rounded(self) -> i64 {
        let v = self.0 as i128;
        let r = if v >= 0 {
            (v + 500) / MICROS_PER_MS as i128
        } else {
            (v - 500) / MICROS_PER_MS as i128
        };
        r as i64
    }

    /// Returns total centiseconds (10ms) rounded half-away-from-zero.
    #[inline]
    pub const fn as_centis_rounded(self) -> i64 {
        let v = self.0 as i128;
        let div = (10 * MICROS_PER_MS) as i128;
        let r = if v >= 0 { (v + 5_000) / div } else { (v - 5_000) / div };
        r as i64
    }

    /// Returns total deciseconds (100ms) rounded half-away-from-zero.
    #[inline]
    pub const fn as_decis_rounded(self) -> i64 {
        let v = self.0 as i128;
        let div = (100 * MICROS_PER_MS) as i128;
        let r = if v >= 0 {
            (v + 50_000) / div
        } else {
            (v - 50_000) / div
        };
        r as i64
    }

    /// Returns total seconds as `f64`.
    #[inline]
    pub fn as_secs_f64(self) -> f64 {
        self.0 as f64 / MICROS_PER_SEC as f64
    }

    /// Returns `true` if timestamp is negative.
    #[inline]
    pub const fn is_negative(self) -> bool {
        self.0 < 0
    }

    /// Clamps negative timestamps to zero.
    #[inline]
    pub const fn clamp_non_negative(self) -> Self {
        if self.0 < 0 { Self::ZERO } else { self }
    }

    /// Saturating addition.
    #[inline]
    pub const fn saturating_add(self, rhs: Self) -> Self {
        Self(self.0.saturating_add(rhs.0))
    }

    /// Saturating subtraction.
    #[inline]
    pub const fn saturating_sub(self, rhs: Self) -> Self {
        Self(self.0.saturating_sub(rhs.0))
    }

    /// Scales the timestamp by an exact rational `num / den`.
    pub fn scale_ratio(self, num: i128, den: i128) -> Result<Self> {
        if den == 0 {
            return Err(SubError::InvalidFrameRate("denominator cannot be zero".into()));
        }
        let v = self.0 as i128 * num;
        let half = den.abs() / 2;
        let rounded = if (v >= 0) == (den > 0) {
            (v + half) / den
        } else {
            (v - half) / den
        };
        Ok(Self(rounded.clamp(i64::MIN as i128, i64::MAX as i128) as i64))
    }

    /// Converts to a frame index using the given [`FrameRate`].
    pub fn to_frame(self, fps: FrameRate) -> i64 {
        let num = self.0 as i128 * fps.num as i128;
        let den = MICROS_PER_SEC as i128 * fps.den as i128;
        let half = den / 2;
        let frame = if num >= 0 {
            (num + half) / den
        } else {
            (num - half) / den
        };
        frame as i64
    }

    /// Converts a frame index to a [`Timestamp`] using the given [`FrameRate`].
    pub fn from_frame(frame: i64, fps: FrameRate) -> Self {
        let num = frame as i128 * MICROS_PER_SEC as i128 * fps.den as i128;
        let den = fps.num as i128;
        let half = den / 2;
        let us = if num >= 0 {
            (num + half) / den
        } else {
            (num - half) / den
        };
        Self(us as i64)
    }

    /// Decomposes into `(is_negative, hours, minutes, seconds, millis)` rounded to ms.
    ///
    /// Avoids emitting negative zero (`-00:00:00,000`) when rounding small negative values to 0.
    pub const fn to_hms_ms(self) -> (bool, u64, u64, u64, u64) {
        let rounded_ms = self.as_millis_rounded();
        let neg = rounded_ms < 0;
        let total_ms = rounded_ms.unsigned_abs();
        let ms = total_ms % 1_000;
        let total_s = total_ms / 1_000;
        let s = total_s % 60;
        let total_m = total_s / 60;
        let m = total_m % 60;
        let h = total_m / 60;
        (neg, h, m, s, ms)
    }

    /// Formats as SubRip (`HH:MM:SS,mmm`).
    pub fn format_srt(self) -> String {
        let (neg, h, m, s, ms) = self.to_hms_ms();
        let sign = if neg { "-" } else { "" };
        format!("{sign}{h:02}:{m:02}:{s:02},{ms:03}")
    }

    /// Formats as WebVTT (`HH:MM:SS.mmm`).
    pub fn format_vtt(self) -> String {
        let (neg, h, m, s, ms) = self.to_hms_ms();
        let sign = if neg { "-" } else { "" };
        format!("{sign}{h:02}:{m:02}:{s:02}.{ms:03}")
    }

    /// Formats as ASS/SSA (`H:MM:SS.cc`).
    pub fn format_ass(self) -> String {
        let rounded_cs = self.as_centis_rounded();
        let neg = rounded_cs < 0;
        let total_cs = rounded_cs.unsigned_abs();
        let cs = total_cs % 100;
        let total_s = total_cs / 100;
        let s = total_s % 60;
        let total_m = total_s / 60;
        let m = total_m % 60;
        let h = total_m / 60;
        let sign = if neg { "-" } else { "" };
        format!("{sign}{h}:{m:02}:{s:02}.{cs:02}")
    }

    /// Formats as SubViewer 2.0 (`HH:MM:SS.cc`).
    pub fn format_subviewer(self) -> String {
        let rounded_cs = self.as_centis_rounded();
        let neg = rounded_cs < 0;
        let total_cs = rounded_cs.unsigned_abs();
        let cs = total_cs % 100;
        let total_s = total_cs / 100;
        let s = total_s % 60;
        let total_m = total_s / 60;
        let m = total_m % 60;
        let h = total_m / 60;
        let sign = if neg { "-" } else { "" };
        format!("{sign}{h:02}:{m:02}:{s:02}.{cs:02}")
    }

    /// Formats as LRC (`MM:SS.cc`).
    pub fn format_lrc(self) -> String {
        let total_cs = self.clamp_non_negative().as_centis_rounded().unsigned_abs();
        let cs = total_cs % 100;
        let total_s = total_cs / 100;
        let s = total_s % 60;
        let m = total_s / 60;
        format!("{m:02}:{s:02}.{cs:02}")
    }

    /// Formats as TMPlayer (`HH:MM:SS`).
    pub fn format_tmplayer(self) -> String {
        let (neg, h, m, s, _) = self.to_hms_ms();
        let sign = if neg { "-" } else { "" };
        format!("{sign}{h:02}:{m:02}:{s:02}")
    }

    /// Formats as SMPTE timecode (`HH:MM:SS:FF`, or `HH:MM:SS;FF` for drop-frame).
    pub fn format_smpte(self, fps: FrameRate) -> String {
        let neg = self.0 < 0;
        let total_frames = self.to_frame(fps).unsigned_abs();
        let sign = if neg { "-" } else { "" };
        if fps.is_drop_frame() {
            let nominal = fps.nominal_int();
            let drop = if nominal == 60 { 4u64 } else { 2u64 };
            let frames_per_min = nominal * 60 - drop;
            let frames_per_10min = nominal * 60 * 10 - drop * 9;
            let d = total_frames / frames_per_10min;
            let m_rem = total_frames % frames_per_10min;
            let f = if m_rem >= drop {
                total_frames + drop * 9 * d + drop * ((m_rem - drop) / frames_per_min)
            } else {
                total_frames + drop * 9 * d
            };
            let ff = f % nominal;
            let s = (f / nominal) % 60;
            let min = (f / (nominal * 60)) % 60;
            let h = f / (nominal * 3600);
            format!("{sign}{h:02}:{min:02}:{s:02};{ff:02}")
        } else {
            let nominal = fps.nominal_int();
            let ff = total_frames % nominal;
            let s = (total_frames / nominal) % 60;
            let min = (total_frames / (nominal * 60)) % 60;
            let h = total_frames / (nominal * 3600);
            format!("{sign}{h:02}:{min:02}:{s:02}:{ff:02}")
        }
    }

    /// Permissive parser supporting SRT, WebVTT (including short `MM:SS.mmm`),
    /// ASS/SSA (`H:MM:SS.cc`), SubViewer, TMPlayer (`HH:MM:SS`), and TTML offset times
    /// (`12.5s`, `500ms`, `1.2m`, `1h`).
    pub fn parse_any(input: &str) -> Result<Self> {
        let s = input.trim();
        if s.is_empty() {
            return Err(SubError::InvalidTimestamp("empty timestamp".into()));
        }

        // Check TTML offset-time suffixes first.
        if !s.contains(':') {
            return Self::parse_offset(s);
        }

        let (neg, rest) = if let Some(stripped) = s.strip_prefix('-') {
            (true, stripped.trim())
        } else if let Some(stripped) = s.strip_prefix('+') {
            (false, stripped.trim())
        } else {
            (false, s)
        };

        // Check 4-part `H:MM:SS:ms` (e.g. Subtitle Edit TimeCodeParseTest: "0:0:1:5" -> 1500 ms).
        let (hms_part, frac_micros) = if let Some(idx) = rest.rfind([',', '.', '،']) {
            let (left, right) = rest.split_at(idx);
            let sep_len = rest[idx..].chars().next().map_or(1, char::len_utf8);
            let frac_digits = &right[sep_len..];
            let us = parse_fraction_micros(frac_digits)
                .ok_or_else(|| SubError::InvalidTimestamp(s.to_string()))?;
            (left, us)
        } else if rest.bytes().filter(|&b| b == b':').count() == 3
            && let Some(idx) = rest.rfind(':')
        {
            let (left, right) = rest.split_at(idx);
            let frac_digits = &right[1..];
            let us = parse_fraction_micros(frac_digits)
                .ok_or_else(|| SubError::InvalidTimestamp(s.to_string()))?;
            (left, us)
        } else {
            (rest, 0)
        };

        let parts: Vec<&str> = hms_part.split(':').collect();
        let (h, m, sec) = match parts.as_slice() {
            [mm, ss] => (
                0i64,
                parse_u64_strict(mm, s)? as i64,
                parse_u64_strict(ss, s)? as i64,
            ),
            [hh, mm, ss] => (
                parse_u64_strict(hh, s)? as i64,
                parse_u64_strict(mm, s)? as i64,
                parse_u64_strict(ss, s)? as i64,
            ),
            _ => return Err(SubError::InvalidTimestamp(s.to_string())),
        };

        let total = h
            .saturating_mul(MICROS_PER_HOUR)
            .saturating_add(m.saturating_mul(MICROS_PER_MIN))
            .saturating_add(sec.saturating_mul(MICROS_PER_SEC))
            .saturating_add(frac_micros);

        Ok(Self(if neg { -total } else { total }))
    }

    fn parse_offset(s: &str) -> Result<Self> {
        let (num_str, scale) = if let Some(n) = s.strip_suffix("ms") {
            (n, 1_000.0)
        } else if let Some(n) = s.strip_suffix('s') {
            (n, 1_000_000.0)
        } else if let Some(n) = s.strip_suffix('m') {
            (n, 60_000_000.0)
        } else if let Some(n) = s.strip_suffix('h') {
            (n, 3_600_000_000.0)
        } else {
            return Err(SubError::InvalidTimestamp(s.to_string()));
        };
        let val: f64 = num_str
            .trim()
            .parse()
            .map_err(|_| SubError::InvalidTimestamp(s.to_string()))?;
        if !val.is_finite() {
            return Err(SubError::InvalidTimestamp(s.to_string()));
        }
        Ok(Self((val * scale).round() as i64))
    }

    /// Parses a timestamp specifically permitting malformed SRT quirks like
    /// extra spaces around colons (`00:01 :02,340`), semicolon or Arabic comma decimal separators,
    /// dot-separated HMS (`00.00.01,000`), OCR letter `O` for `0`, zero-width spaces / BOM,
    /// or missing leading zeros.
    pub fn parse_permissive_srt(input: &str) -> Result<Self> {
        let mut cleaned = String::with_capacity(input.len());
        for ch in input.chars() {
            match ch {
                ' ' | '\t' | '\u{200B}' | '\u{FEFF}' => {}
                ';' | '،' => cleaned.push(','),
                'O' | 'o' => cleaned.push('0'),
                _ => cleaned.push(ch),
            }
        }
        // Normalize dot-separated HMS like `00.00.01,000` -> `00:00:01,000`.
        if cleaned.bytes().filter(|&b| b == b'.').count() == 2 && !cleaned.contains(':') {
            cleaned = cleaned.replace('.', ":");
        }
        Self::parse_any(&cleaned)
    }

    /// Parses a SMPTE timecode string (`HH:MM:SS:FF` or `HH:MM:SS;FF`) into a [`Timestamp`].
    pub fn parse_smpte(input: &str, fps: FrameRate) -> Result<Self> {
        let s = input.trim();
        let (neg, rest) = if let Some(stripped) = s.strip_prefix('-') {
            (true, stripped)
        } else {
            (false, s)
        };
        let drop_marker = rest.contains(';');
        let parts: Vec<&str> = rest.split([':', ';']).collect();
        if parts.len() != 4 {
            return Err(SubError::InvalidTimestamp(s.to_string()));
        }
        let h = parse_u64_strict(parts[0], s)? as u128;
        let m = parse_u64_strict(parts[1], s)? as u128;
        let sec = parse_u64_strict(parts[2], s)? as u128;
        let ff = parse_u64_strict(parts[3], s)? as u128;
        let nominal = fps.nominal_int() as u128;

        let total_secs = h
            .checked_mul(3600)
            .and_then(|v| v.checked_add(m.checked_mul(60)?))
            .and_then(|v| v.checked_add(sec))
            .ok_or_else(|| SubError::InvalidTimestamp(s.to_string()))?;
        let raw = total_secs
            .checked_mul(nominal)
            .and_then(|v| v.checked_add(ff))
            .ok_or_else(|| SubError::InvalidTimestamp(s.to_string()))?;

        let total_frames = if fps.is_drop_frame() || drop_marker {
            let drop = if nominal == 60 { 4u128 } else { 2u128 };
            let total_minutes = h
                .checked_mul(60)
                .and_then(|v| v.checked_add(m))
                .ok_or_else(|| SubError::InvalidTimestamp(s.to_string()))?;
            let dropped = drop.saturating_mul(total_minutes - total_minutes / 10);
            raw.saturating_sub(dropped)
        } else {
            raw
        };

        let frames_i64 = i64::try_from(total_frames)
            .map_err(|_| SubError::InvalidTimestamp(s.to_string()))?;
        let ts = Self::from_frame(frames_i64, fps);
        Ok(if neg { -ts } else { ts })
    }
}

fn parse_u64_strict(part: &str, full: &str) -> Result<u64> {
    if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
        return Err(SubError::InvalidTimestamp(full.to_string()));
    }
    part.parse::<u64>()
        .map_err(|_| SubError::InvalidTimestamp(full.to_string()))
}

fn parse_fraction_micros(digits: &str) -> Option<i64> {
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut acc: i64 = 0;
    let mut mult: i64 = 100_000;
    for (idx, b) in digits.bytes().enumerate() {
        if idx < 6 {
            acc += (b - b'0') as i64 * mult;
            mult /= 10;
        } else {
            // Round using 7th digit
            if idx == 6 && b >= b'5' {
                acc += 1;
            }
            break;
        }
    }
    Some(acc)
}

impl fmt::Display for Timestamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.format_srt())
    }
}

impl Add for Timestamp {
    type Output = Self;
    #[inline]
    fn add(self, rhs: Self) -> Self {
        self.saturating_add(rhs)
    }
}

impl AddAssign for Timestamp {
    #[inline]
    fn add_assign(&mut self, rhs: Self) {
        self.0 = self.0.saturating_add(rhs.0);
    }
}

impl Sub for Timestamp {
    type Output = Self;
    #[inline]
    fn sub(self, rhs: Self) -> Self {
        self.saturating_sub(rhs)
    }
}

impl SubAssign for Timestamp {
    #[inline]
    fn sub_assign(&mut self, rhs: Self) {
        self.0 = self.0.saturating_sub(rhs.0);
    }
}

impl Neg for Timestamp {
    type Output = Self;
    #[inline]
    fn neg(self) -> Self {
        Self(self.0.saturating_neg())
    }
}

/// Exact rational frame rate (`num / den` frames per second).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FrameRate {
    /// Numerator (e.g. `24000` for 23.976 fps).
    pub num: u64,
    /// Denominator (e.g. `1001` for 23.976 fps).
    pub den: u64,
    /// Whether SMPTE drop-frame counting applies (valid for 29.97 / 59.94).
    pub drop_frame: bool,
}

impl FrameRate {
    /// 23.976 fps (`24000/1001`).
    pub const FPS_23_976: Self = Self { num: 24_000, den: 1_001, drop_frame: false };
    /// 24 fps.
    pub const FPS_24: Self = Self { num: 24, den: 1, drop_frame: false };
    /// 25 fps (PAL).
    pub const FPS_25: Self = Self { num: 25, den: 1, drop_frame: false };
    /// 29.97 fps non-drop-frame (`30000/1001`).
    pub const FPS_29_97_NDF: Self = Self { num: 30_000, den: 1_001, drop_frame: false };
    /// 29.97 fps drop-frame (`30000/1001`).
    pub const FPS_29_97_DF: Self = Self { num: 30_000, den: 1_001, drop_frame: true };
    /// 30 fps.
    pub const FPS_30: Self = Self { num: 30, den: 1, drop_frame: false };
    /// 50 fps.
    pub const FPS_50: Self = Self { num: 50, den: 1, drop_frame: false };
    /// 59.94 fps non-drop-frame (`60000/1001`).
    pub const FPS_59_94_NDF: Self = Self { num: 60_000, den: 1_001, drop_frame: false };
    /// 59.94 fps drop-frame (`60000/1001`).
    pub const FPS_59_94_DF: Self = Self { num: 60_000, den: 1_001, drop_frame: true };
    /// 60 fps.
    pub const FPS_60: Self = Self { num: 60, den: 1, drop_frame: false };

    /// Creates a reduced rational frame rate.
    pub fn new(num: u64, den: u64, drop_frame: bool) -> Result<Self> {
        if num == 0 || den == 0 {
            return Err(SubError::InvalidFrameRate(format!("{num}/{den}")));
        }
        let g = gcd(num, den);
        Ok(Self {
            num: num / g,
            den: den / g,
            drop_frame,
        })
    }

    /// Parses common NTSC/PAL/custom frame-rate strings (`23.976`, `24000/1001`, `29.97df`, `25`).
    pub fn parse(s: &str) -> Result<Self> {
        let lower = s.trim().to_ascii_lowercase();
        let (clean, df) = if let Some(stripped) = lower.strip_suffix("df") {
            (stripped.trim(), true)
        } else if let Some(stripped) = lower.strip_suffix("ndf") {
            (stripped.trim(), false)
        } else {
            (lower.as_str(), false)
        };

        if let Some((n, d)) = clean.split_once('/') {
            let num: u64 = n
                .trim()
                .parse()
                .map_err(|_| SubError::InvalidFrameRate(s.into()))?;
            let den: u64 = d
                .trim()
                .parse()
                .map_err(|_| SubError::InvalidFrameRate(s.into()))?;
            return Self::new(num, den, df);
        }

        let f: f64 = clean
            .parse()
            .map_err(|_| SubError::InvalidFrameRate(s.into()))?;
        Self::from_f64_with_df(f, df)
    }

    /// Snaps standard broadcast rates (23.976, 29.97, 59.94) to exact NTSC rationals.
    pub fn from_f64(fps: f64) -> Result<Self> {
        Self::from_f64_with_df(fps, false)
    }

    /// Snaps standard broadcast rates to exact rationals with optional drop-frame flag.
    pub fn from_f64_with_df(fps: f64, drop_frame: bool) -> Result<Self> {
        if !fps.is_finite() || fps <= 0.0 || fps > 1_000.0 {
            return Err(SubError::InvalidFrameRate(fps.to_string()));
        }
        if (fps - 23.976).abs() < 0.01 {
            return Ok(Self::FPS_23_976);
        }
        if (fps - 29.97).abs() < 0.01 {
            return Ok(if drop_frame {
                Self::FPS_29_97_DF
            } else {
                Self::FPS_29_97_NDF
            });
        }
        if (fps - 59.94).abs() < 0.01 {
            return Ok(if drop_frame {
                Self::FPS_59_94_DF
            } else {
                Self::FPS_59_94_NDF
            });
        }
        let rounded = fps.round();
        if (fps - rounded).abs() < 1e-6 {
            return Self::new(rounded as u64, 1, drop_frame);
        }
        Self::new((fps * 1_000.0).round() as u64, 1_000, drop_frame)
    }

    /// Returns the frame rate as `f64`.
    #[inline]
    pub fn as_f64(self) -> f64 {
        self.num as f64 / self.den as f64
    }

    /// Returns `true` if SMPTE drop-frame counting is enabled.
    #[inline]
    pub const fn is_drop_frame(self) -> bool {
        let num = self.num as u128;
        let den = self.den as u128;
        self.drop_frame && (num * 1001 == 30_000 * den || num * 1001 == 60_000 * den)
    }

    /// Returns the nominal integer frame rate (e.g. `30` for 29.97, `24` for 23.976).
    #[inline]
    pub fn nominal_int(self) -> u64 {
        ((self.num as f64 / self.den as f64).round() as u64).max(1)
    }

    /// Exact scaling factor `(num, den)` to convert timestamps from `self` fps to `target` fps.
    ///
    /// A subtitle timed for 25 fps that runs on 23.976 fps plays slower by `25 / 23.976`.
    pub fn conversion_ratio(self, target: Self) -> (i128, i128) {
        let num = self.num as i128 * target.den as i128;
        let den = self.den as i128 * target.num as i128;
        let g = gcd_i128(num, den);
        (num / g, den / g)
    }
}

impl Default for FrameRate {
    fn default() -> Self {
        Self::FPS_23_976
    }
}

impl fmt::Display for FrameRate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.den == 1 {
            write!(f, "{}", self.num)
        } else {
            let suffix = if self.drop_frame { " DF" } else { "" };
            write!(f, "{:.3}{suffix}", self.as_f64())
        }
    }
}

const fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a
}

const fn gcd_i128(mut a: i128, mut b: i128) -> i128 {
    a = a.abs();
    b = b.abs();
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    if a == 0 { 1 } else { a }
}
