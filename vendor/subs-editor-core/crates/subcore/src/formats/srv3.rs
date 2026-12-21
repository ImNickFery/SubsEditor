//! YouTube SRV3 / YTT (`.srv3` / `.ytt`) timed-text XML codec.
//!
//! Supports `<timedtext format="3">`, `<pen>` styling flags (`i`, `b`, `u`, `fc`),
//! `<p t="ms" d="ms">` cues, and `<s>` inline segments.

use super::SubtitleFormat;
use crate::error::{ParseWarning, Result};
use crate::model::{Cue, Subtitle};
use crate::time::{FrameRate, Timestamp};

/// YouTube SRV3 / YTT format codec.
pub struct Srv3Format;

impl SubtitleFormat for Srv3Format {
    fn id(&self) -> &'static str {
        "srv3"
    }

    fn name(&self) -> &'static str {
        "YouTube SRV3 / YTT"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["srv3", "ytt"]
    }

    fn detect(&self, text: &str) -> u8 {
        let end = text.floor_char_boundary(text.len().min(1024));
        let head = &text[..end];
        if head.contains("<timedtext") && (head.contains("format=\"3\"") || head.contains("<p t=")) {
            99
        } else if head.contains("<timedtext") {
            80
        } else {
            0
        }
    }

    fn parse(
        &self,
        text: &str,
        _fps: Option<FrameRate>,
        _warnings: &mut Vec<ParseWarning>,
    ) -> Result<Subtitle> {
        let mut sub = Subtitle::new();
        let mut pens: Vec<(String, bool, bool, bool)> = Vec::new(); // (id, italic, bold, underline)

        // Scan `<pen .../>` definitions.
        let mut pos = 0;
        while let Some(rel) = text[pos..].find("<pen ") {
            let start = pos + rel;
            let Some(end_rel) = text[start..].find('>') else {
                break;
            };
            let tag = &text[start..=start + end_rel];
            if let Some(id) = extract_attr(tag, "id") {
                let italic = extract_attr(tag, "i").is_some_and(|v| v == "1");
                let bold = extract_attr(tag, "b").is_some_and(|v| v == "1");
                let underline = extract_attr(tag, "u").is_some_and(|v| v == "1");
                pens.push((id.to_string(), italic, bold, underline));
            }
            pos = start + end_rel + 1;
        }

        // Scan `<p ...>...</p>` cues.
        let mut cursor = 0;
        while let Some(rel) = text[cursor..].find("<p ") {
            let start = cursor + rel;
            let Some(open_end_rel) = text[start..].find('>') else {
                break;
            };
            let open_end = start + open_end_rel;
            let open_tag = &text[start..=open_end];
            if open_tag.ends_with("/>") {
                cursor = open_end + 1;
                continue;
            }
            let Some(close_rel) = text[open_end + 1..].find("</p>") else {
                break;
            };
            let body = &text[open_end + 1..open_end + 1 + close_rel];
            cursor = open_end + 1 + close_rel + 4;

            let Some(t_ms) = extract_attr(open_tag, "t").and_then(|s| s.parse::<i64>().ok()) else {
                continue;
            };
            let d_ms = extract_attr(open_tag, "d")
                .and_then(|s| s.parse::<i64>().ok())
                .unwrap_or(2000);
            let p_pen = extract_attr(open_tag, "p");

            let decoded = render_srv3_body(body, p_pen, &pens);
            if decoded.trim().is_empty() {
                continue;
            }
            sub.cues.push(Cue::new(
                sub.cues.len() + 1,
                Timestamp::from_millis(t_ms),
                Timestamp::from_millis(t_ms + d_ms),
                decoded,
            ));
        }

        Ok(sub)
    }

    fn format(&self, sub: &Subtitle, _fps: Option<FrameRate>) -> Result<String> {
        let mut out = String::from(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
             <timedtext format=\"3\">\n\
             <head>\n\
             <pen id=\"0\" fc=\"#FFFFFF\"/>\n\
             <pen id=\"1\" i=\"1\" fc=\"#FFFFFF\"/>\n\
             <pen id=\"2\" b=\"1\" fc=\"#FFFFFF\"/>\n\
             <pen id=\"3\" b=\"1\" i=\"1\" fc=\"#FFFFFF\"/>\n\
             </head>\n\
             <body>\n",
        );

        for cue in &sub.cues {
            let t_ms = cue.start.as_millis_rounded().max(0);
            let d_ms = cue.duration().as_millis_rounded().max(1);
            let rt = crate::richtext::RichText::parse(&cue.text);
            let mut inner = String::new();
            for span in &rt.spans {
                let esc = escape_xml(&span.text);
                let pen_id = match (span.style.bold, span.style.italic) {
                    (false, false) => 0,
                    (false, true) => 1,
                    (true, false) => 2,
                    (true, true) => 3,
                };
                if pen_id == 0 {
                    inner.push_str(&esc);
                } else {
                    inner.push_str(&format!("<s p=\"{pen_id}\">{esc}</s>"));
                }
            }
            out.push_str(&format!("<p t=\"{t_ms}\" d=\"{d_ms}\">{inner}</p>\n"));
        }

        out.push_str("</body>\n</timedtext>\n");
        Ok(out)
    }
}

fn render_srv3_body(body: &str, default_pen: Option<&str>, pens: &[(String, bool, bool, bool)]) -> String {
    let mut out = String::new();
    let mut i = 0;
    let bytes = body.as_bytes();
    let mut active_pen = default_pen.and_then(|id| pens.iter().find(|p| p.0 == id));

    let wrap = |txt: &str, pen: Option<&(String, bool, bool, bool)>, dst: &mut String| {
        if txt.is_empty() {
            return;
        }
        let Some(&(_, italic, bold, underline)) = pen else {
            dst.push_str(txt);
            return;
        };
        if bold {
            dst.push_str("<b>");
        }
        if italic {
            dst.push_str("<i>");
        }
        if underline {
            dst.push_str("<u>");
        }
        dst.push_str(txt);
        if underline {
            dst.push_str("</u>");
        }
        if italic {
            dst.push_str("</i>");
        }
        if bold {
            dst.push_str("</b>");
        }
    };

    let mut buf = String::new();
    while i < bytes.len() {
        if bytes[i] == b'<'
            && let Some(end_rel) = body[i..].find('>')
        {
            let tag = body[i + 1..i + end_rel].trim();
            if tag.starts_with("s ") || tag == "s" {
                wrap(&buf, active_pen, &mut out);
                buf.clear();
                active_pen = extract_attr(tag, "p")
                    .and_then(|id| pens.iter().find(|p| p.0 == id))
                    .or(default_pen.and_then(|id| pens.iter().find(|p| p.0 == id)));
            } else if tag == "/s" {
                wrap(&buf, active_pen, &mut out);
                buf.clear();
                active_pen = default_pen.and_then(|id| pens.iter().find(|p| p.0 == id));
            }
            i += end_rel + 1;
            continue;
        }
        if bytes[i] == b'&'
            && let Some(semi) = body[i..].find(';')
            && semi <= 10
        {
            let ent = &body[i + 1..i + semi];
            let ch = match ent {
                "lt" => Some('<'),
                "gt" => Some('>'),
                "amp" => Some('&'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                    u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32)
                }
                _ if ent.starts_with('#') => ent[1..].parse::<u32>().ok().and_then(char::from_u32),
                _ => None,
            };
            if let Some(c) = ch {
                buf.push(c);
                i += semi + 1;
                continue;
            }
        }
        let ch = body[i..].chars().next().unwrap();
        buf.push(ch);
        i += ch.len_utf8();
    }
    wrap(&buf, active_pen, &mut out);
    out
}

fn extract_attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let needle = format!("{name}=");
    let mut offset = 0;
    while let Some(rel) = tag[offset..].find(&needle) {
        let pos = offset + rel;
        let boundary_ok = pos == 0 || tag.as_bytes()[pos - 1].is_ascii_whitespace();
        if boundary_ok {
            let rest = tag[pos + needle.len()..].trim_start();
            if let Some(q) = rest.strip_prefix('"') {
                return Some(&q[..q.find('"')?]);
            } else if let Some(q) = rest.strip_prefix('\'') {
                return Some(&q[..q.find('\'')?]);
            }
        }
        offset = pos + needle.len();
    }
    None
}

fn escape_xml(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}
