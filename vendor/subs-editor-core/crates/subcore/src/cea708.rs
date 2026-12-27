//! CEA-708 (ATSC Digital TV Closed Captions) DTVCC decoder.
//!
//! Supports:
//! - DTVCC packet header & service block extraction (`service_no 1..=6` + extended)
//! - Window commands (`CW0..7`, `CLW`, `DSW`, `HDW`, `TGW`, `DLW`, `DF0..7`, `RST`)
//! - Pen attributes (`SPA` italic & underline flags)
//! - `C0` (`ETX`, `BS`, `CR`, `HCR`, `FF`), `G0` printable ASCII (`0x7F` = `♪`), and `G1` Latin-1
//! - Decodes timestamped [`Cea708Packet`] sequences into a [`Subtitle`] document.

use crate::model::{Cue, Subtitle};
use crate::time::Timestamp;

/// A timestamped CEA-708 DTVCC payload chunk (typically extracted from MPEG-2/H.264 SEI `user_data`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cea708Packet {
    /// Presentation timestamp of this packet.
    pub pts: Timestamp,
    /// Raw DTVCC service-block bytes (without `cc_type` framing).
    pub data: Vec<u8>,
}

/// Active CEA-708 window text buffer.
#[derive(Debug, Clone, Default)]
struct Window {
    visible: bool,
    lines: Vec<String>,
    cur_line: String,
    italic: bool,
    underline: bool,
    shown_at: Option<Timestamp>,
}

impl Window {
    fn clear(&mut self) {
        self.lines.clear();
        self.cur_line.clear();
        self.italic = false;
        self.underline = false;
    }

    fn flush_line(&mut self) {
        if self.underline && !self.cur_line.is_empty() {
            self.cur_line.push_str("</u>");
        }
        if self.italic && !self.cur_line.is_empty() {
            self.cur_line.push_str("</i>");
        }
        if !self.cur_line.is_empty() {
            self.lines.push(std::mem::take(&mut self.cur_line));
        }
        self.italic = false;
        self.underline = false;
    }

    fn render_text(&self) -> String {
        let mut out = self.lines.clone();
        if !self.cur_line.is_empty() {
            let mut tail = self.cur_line.clone();
            if self.underline {
                tail.push_str("</u>");
            }
            if self.italic {
                tail.push_str("</i>");
            }
            out.push(tail);
        }
        out.join("\n")
    }
}

/// Extracts service-block payloads matching `target_service` (1-based, usually `1` for primary CC)
/// from a raw DTVCC packet (`packet_header + service blocks`).
pub fn extract_service_blocks(dtvcc_packet: &[u8], target_service: u8) -> Vec<u8> {
    if dtvcc_packet.is_empty() {
        return Vec::new();
    }
    let size_code = (dtvcc_packet[0] & 0x3F) as usize;
    let pkt_len = if size_code == 0 { 128 } else { size_code * 2 };
    let end = pkt_len.min(dtvcc_packet.len());
    let mut pos = 1usize;
    let mut out = Vec::new();

    while pos < end {
        let hdr = dtvcc_packet[pos];
        pos += 1;
        let mut service_no = hdr >> 5;
        let block_size = (hdr & 0x1F) as usize;
        if service_no == 0 && block_size == 0 {
            break; // Null terminator
        }
        if service_no == 7 {
            if pos >= end {
                break;
            }
            service_no = dtvcc_packet[pos] & 0x3F;
            pos += 1;
        }
        if pos + block_size > end {
            break;
        }
        if service_no == target_service {
            out.extend_from_slice(&dtvcc_packet[pos..pos + block_size]);
        }
        pos += block_size;
    }

    out
}

/// Decodes a sequence of timestamped raw DTVCC packets (each containing a DTVCC header
/// plus one or more service blocks) for `target_service` (1-based, usually `1`).
pub fn decode_cea708_dtvcc(packets: &[Cea708Packet], target_service: u8) -> Subtitle {
    let filtered: Vec<Cea708Packet> = packets
        .iter()
        .map(|p| Cea708Packet {
            pts: p.pts,
            data: extract_service_blocks(&p.data, target_service),
        })
        .filter(|p| !p.data.is_empty())
        .collect();
    decode_cea708(&filtered)
}

/// Decodes a sequence of timestamped [`Cea708Packet`] **service-block** streams
/// into a [`Subtitle`] document.
///
/// If your packets still carry the outer DTVCC packet header, call
/// [`decode_cea708_dtvcc`] (or [`extract_service_blocks`]) first.
pub fn decode_cea708(packets: &[Cea708Packet]) -> Subtitle {
    let mut sub = Subtitle::new();
    sub.source_format = Some("cea708".into());
    let mut windows: [Window; 8] = Default::default();
    let mut cur_win = 0usize;

    let emit_window = |w: &mut Window, end_ts: Timestamp, sub: &mut Subtitle| {
        if let Some(start) = w.shown_at.take() {
            let text = w.render_text();
            if !text.trim().is_empty() {
                let end = end_ts.max(start + Timestamp::from_millis(100));
                sub.cues.push(Cue::new(sub.cues.len() + 1, start, end, text));
            }
        }
    };

    for pkt in packets {
        if pkt.data.is_empty() {
            continue;
        }
        let data = &pkt.data;
        let pts = pkt.pts;
        let mut i = 0usize;

        while i < data.len() {
            let b = data[i];
            i += 1;

            match b {
                // C0 control codes
                0x00 | 0x03 => {} // NUL, ETX
                0x08 => {
                    // BS: backspace
                    windows[cur_win].cur_line.pop();
                }
                0x0C => {
                    // FF: form feed (clear current window)
                    emit_window(&mut windows[cur_win], pts, &mut sub);
                    windows[cur_win].clear();
                    if windows[cur_win].visible {
                        windows[cur_win].shown_at = Some(pts);
                    }
                }
                0x0D => {
                    // CR: carriage return
                    windows[cur_win].flush_line();
                }
                0x0E => {
                    // HCR: horizontal carriage return (clear current line)
                    windows[cur_win].cur_line.clear();
                }
                // Extended command prefix (ignore 2-byte ext char safely)
                0x10 => {
                    if i < data.len() {
                        i += 1;
                    }
                }
                // G0 printable ASCII (`0x7F` = musical note ♪ in CEA-708)
                0x20..=0x7E => {
                    let w = &mut windows[cur_win];
                    if w.visible && w.shown_at.is_none() {
                        w.shown_at = Some(pts);
                    }
                    w.cur_line.push(b as char);
                }
                0x7F => {
                    let w = &mut windows[cur_win];
                    if w.visible && w.shown_at.is_none() {
                        w.shown_at = Some(pts);
                    }
                    w.cur_line.push('♪');
                }
                // C1 command codes
                0x80..=0x87 => {
                    // CW0..CW7: Set current window
                    cur_win = (b - 0x80) as usize;
                }
                0x88 => {
                    // CLW: Clear Windows (bitmask)
                    if let Some(&mask) = data.get(i) {
                        i += 1;
                        for (wi, w) in windows.iter_mut().enumerate() {
                            if (mask & (1 << wi)) != 0 {
                                if w.visible {
                                    emit_window(w, pts, &mut sub);
                                }
                                w.clear();
                                if w.visible {
                                    w.shown_at = Some(pts);
                                }
                            }
                        }
                    }
                }
                0x89 => {
                    // DSW: Display Windows (bitmask)
                    if let Some(&mask) = data.get(i) {
                        i += 1;
                        for (wi, w) in windows.iter_mut().enumerate() {
                            if (mask & (1 << wi)) != 0 && !w.visible {
                                w.visible = true;
                                w.shown_at = Some(pts);
                            }
                        }
                    }
                }
                0x8A => {
                    // HDW: Hide Windows (bitmask)
                    if let Some(&mask) = data.get(i) {
                        i += 1;
                        for (wi, w) in windows.iter_mut().enumerate() {
                            if (mask & (1 << wi)) != 0 && w.visible {
                                emit_window(w, pts, &mut sub);
                                w.visible = false;
                            }
                        }
                    }
                }
                0x8B => {
                    // TGW: Toggle Windows (bitmask)
                    if let Some(&mask) = data.get(i) {
                        i += 1;
                        for (wi, w) in windows.iter_mut().enumerate() {
                            if (mask & (1 << wi)) != 0 {
                                if w.visible {
                                    emit_window(w, pts, &mut sub);
                                    w.visible = false;
                                } else {
                                    w.visible = true;
                                    w.shown_at = Some(pts);
                                }
                            }
                        }
                    }
                }
                0x8C => {
                    // DLW: Delete Windows (bitmask)
                    if let Some(&mask) = data.get(i) {
                        i += 1;
                        for (wi, w) in windows.iter_mut().enumerate() {
                            if (mask & (1 << wi)) != 0 {
                                if w.visible {
                                    emit_window(w, pts, &mut sub);
                                }
                                w.visible = false;
                                w.clear();
                            }
                        }
                    }
                }
                0x8D => {
                    // DLY: delay (1 arg)
                    i = (i + 1).min(data.len());
                }
                0x8E => {} // DLC: delay cancel
                0x8F => {
                    // RST: reset all windows
                    for w in &mut windows {
                        if w.visible {
                            emit_window(w, pts, &mut sub);
                        }
                        w.visible = false;
                        w.clear();
                    }
                    cur_win = 0;
                }
                0x90 => {
                    // SPA: Set Pen Attributes (2 args; byte 1 bit 7 = italic, bit 6 = underline)
                    if i + 1 < data.len() {
                        let attr = data[i + 1];
                        let want_ital = (attr & 0x80) != 0;
                        let want_under = (attr & 0x40) != 0;
                        let w = &mut windows[cur_win];
                        if want_ital && !w.italic {
                            w.cur_line.push_str("<i>");
                            w.italic = true;
                        } else if !want_ital && w.italic {
                            w.cur_line.push_str("</i>");
                            w.italic = false;
                        }
                        if want_under && !w.underline {
                            w.cur_line.push_str("<u>");
                            w.underline = true;
                        } else if !want_under && w.underline {
                            w.cur_line.push_str("</u>");
                            w.underline = false;
                        }
                        i += 2;
                    } else {
                        break;
                    }
                }
                0x91 => {
                    // SPC: Set Pen Color (3 args)
                    i = (i + 3).min(data.len());
                }
                0x92 => {
                    // SPL: Set Pen Location (2 args)
                    if i + 1 < data.len() {
                        if !windows[cur_win].cur_line.is_empty() {
                            windows[cur_win].flush_line();
                        }
                        i += 2;
                    } else {
                        break;
                    }
                }
                0x97 => {
                    // SWA: Set Window Attributes (4 args)
                    i = (i + 4).min(data.len());
                }
                0x98..=0x9F => {
                    // DF0..DF7: Define Window (6 args; byte 0 bit 5 = visible)
                    cur_win = (b - 0x98) as usize;
                    if let Some(&flags) = data.get(i) {
                        let vis = (flags & 0x20) != 0;
                        if vis && !windows[cur_win].visible {
                            windows[cur_win].visible = true;
                            windows[cur_win].shown_at = Some(pts);
                        } else if !vis && windows[cur_win].visible {
                            emit_window(&mut windows[cur_win], pts, &mut sub);
                            windows[cur_win].visible = false;
                        }
                    }
                    i = (i + 6).min(data.len());
                }
                // G1 Latin-1 printable characters
                0xA0..=0xFF => {
                    windows[cur_win].cur_line.push(b as char);
                }
                _ => {}
            }
        }
    }

    // Flush any remaining visible windows.
    for w in &mut windows {
        if w.visible && let Some(st) = w.shown_at {
            emit_window(w, st + Timestamp::from_millis(3000), &mut sub);
        }
    }

    sub.sort_by_time();
    sub
}
