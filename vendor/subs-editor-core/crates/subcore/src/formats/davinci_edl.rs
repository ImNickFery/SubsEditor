//! DaVinci Resolve Marker EDL subtitle/marker format (`.edl`), matching Subtitle Edit's
//! `DaVinciResolveMarkerEdl`.
//!
//! Example:
//! ```text
//! TITLE: Timeline 1
//! FCM: NON-DROP FRAME
//!
//! 001  001      V     C        01:00:05:00 01:00:05:01 01:00:05:00 01:00:05:01
//!  |C:ResolveColorCyan |M:First marker |D:120
//! ```

use crate::error::{ParseWarning, Result};
use crate::formats::SubtitleFormat;
use crate::model::{Cue, Subtitle};
use crate::time::{FrameRate, Timestamp};

/// DaVinci Resolve Marker EDL codec.
pub struct DaVinciResolveMarkerEdlFormat;

impl SubtitleFormat for DaVinciResolveMarkerEdlFormat {
    fn id(&self) -> &'static str {
        "davinci-edl"
    }

    fn name(&self) -> &'static str {
        "DaVinci Resolve Marker EDL"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["edl"]
    }

    fn is_frame_based(&self) -> bool {
        true
    }

    fn detect(&self, text: &str) -> u8 {
        let mut has_resolve_marker = false;
        let mut has_event_tc = false;
        let mut has_fcm = false;
        for line in text.lines().take(120) {
            let t = line.trim();
            if t.starts_with("FCM:") {
                has_fcm = true;
            }
            if t.contains("|C:ResolveColor") || (t.contains("|M:") && t.contains("|D:")) {
                has_resolve_marker = true;
            }
            if parse_edl_event_line(t).is_some() {
                has_event_tc = true;
            }
        }
        if has_resolve_marker && has_event_tc {
            if has_fcm { 96 } else { 92 }
        } else {
            0
        }
    }

    fn parse(
        &self,
        text: &str,
        fps: Option<FrameRate>,
        _warnings: &mut Vec<ParseWarning>,
    ) -> Result<Subtitle> {
        let mut sub = Subtitle::new();
        let mut drop_frame = false;

        for line in text.lines().take(20) {
            let t = line.trim();
            if let Some(title) = t.strip_prefix("TITLE:") {
                let title = title.trim();
                if !title.is_empty() {
                    sub.metadata.insert("title".into(), title.to_string());
                }
            } else if let Some(fcm) = t.strip_prefix("FCM:") {
                drop_frame = fcm.trim().eq_ignore_ascii_case("DROP FRAME");
            }
        }

        let rate = fps.unwrap_or(if drop_frame {
            FrameRate::FPS_29_97_DF
        } else {
            FrameRate::FPS_25
        });

        let mut pending_start: Option<Timestamp> = None;
        let mut pending_fallback_end: Option<Timestamp> = None;

        for raw_line in text.lines() {
            let line = raw_line.trim();
            if line.is_empty() {
                continue;
            }
            if let Some((rec_in, rec_out)) = parse_edl_event_line(line) {
                pending_start = Some(smpte_to_timestamp(&rec_in, rate));
                pending_fallback_end = Some(smpte_to_timestamp(&rec_out, rate));
                continue;
            }
            if let Some(start) = pending_start
                && line.contains("|M:")
            {
                let mut color: Option<String> = None;
                let mut marker_text = String::new();
                let mut duration_frames: Option<i64> = None;

                for part in line.split('|') {
                    let p = part.trim();
                    if let Some(c) = p.strip_prefix("C:") {
                        let c = c.trim();
                        if !c.is_empty() {
                            color = Some(c.to_string());
                        }
                    } else if let Some(m) = p.strip_prefix("M:") {
                        marker_text = m.trim().to_string();
                    } else if let Some(d) = p.strip_prefix("D:")
                        && let Ok(frames) = d.trim().parse::<i64>()
                    {
                        duration_frames = Some(frames.max(1));
                    }
                }

                let end = if let Some(frames) = duration_frames {
                    let dur = Timestamp::from_frame(frames, rate);
                    start + dur
                } else {
                    pending_fallback_end
                        .unwrap_or(start + Timestamp::from_frame(1, rate))
                        .max(start + Timestamp::from_millis(1))
                };

                let mut cue = Cue::new(sub.cues.len() + 1, start, end, marker_text);
                cue.style = color;
                sub.cues.push(cue);
                pending_start = None;
                pending_fallback_end = None;
            }
        }

        sub.source_format = Some(self.id().to_string());
        Ok(sub)
    }

    fn format(&self, sub: &Subtitle, fps: Option<FrameRate>) -> Result<String> {
        let rate = fps.unwrap_or(FrameRate::FPS_25);
        let title = sub
            .metadata
            .get("title")
            .map(String::as_str)
            .unwrap_or("Timeline 1");
        let fcm = if rate.drop_frame {
            "DROP FRAME"
        } else {
            "NON-DROP FRAME"
        };

        let mut out = format!("TITLE: {title}\nFCM: {fcm}\n\n");
        let one_frame = Timestamp::from_frame(1, rate);

        for (idx, cue) in sub.cues.iter().enumerate() {
            let num = idx + 1;
            let tc_in = cue.start.format_smpte(rate);
            let tc_out = (cue.start + one_frame).format_smpte(rate);
            let dur_us = (cue.end.as_micros() - cue.start.as_micros()).max(0);
            let dur_frames = Timestamp::from_micros(dur_us).to_frame(rate).max(1);
            let color = cue
                .style
                .as_deref()
                .filter(|s| s.starts_with("ResolveColor"))
                .unwrap_or("ResolveColorBlue");
            let text = cue.text.replace('\n', " ").replace('|', "/");

            out.push_str(&format!(
                "{num:03}  001      V     C        {tc_in} {tc_out} {tc_in} {tc_out}\n"
            ));
            out.push_str(&format!(
                " |C:{color} |M:{text} |D:{dur_frames}\n\n"
            ));
        }
        Ok(out)
    }
}

fn parse_edl_event_line(line: &str) -> Option<(String, String)> {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    if tokens.len() < 8 {
        return None;
    }
    if !tokens[0].bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    // Event format: `<id> <reel> <track> <trans> <src_in> <src_out> <rec_in> <rec_out>`
    let tcs: Vec<&str> = tokens
        .iter()
        .copied()
        .filter(|t| is_smpte_token(t))
        .collect();
    if tcs.len() >= 4 {
        Some((tcs[2].to_string(), tcs[3].to_string()))
    } else if tcs.len() >= 2 {
        Some((tcs[0].to_string(), tcs[1].to_string()))
    } else {
        None
    }
}

fn is_smpte_token(t: &str) -> bool {
    let parts: Vec<&str> = t.split([':', ';']).collect();
    parts.len() == 4
        && parts
            .iter()
            .all(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_digit()))
}

fn smpte_to_timestamp(tc: &str, rate: FrameRate) -> Timestamp {
    let parts: Vec<&str> = tc.split([':', ';']).collect();
    if parts.len() != 4 {
        return Timestamp::ZERO;
    }
    let h: i64 = parts[0].parse().unwrap_or(0);
    let m: i64 = parts[1].parse().unwrap_or(0);
    let s: i64 = parts[2].parse().unwrap_or(0);
    let f: i64 = parts[3].parse().unwrap_or(0);
    let base_us = (h * 3600 + m * 60 + s) * 1_000_000;
    let frame_us = Timestamp::from_frame(f, rate).as_micros();
    Timestamp::from_micros(base_us + frame_us)
}
