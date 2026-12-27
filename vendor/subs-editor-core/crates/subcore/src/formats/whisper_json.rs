//! OpenAI Whisper & AWS Transcribe JSON subtitle codec.
//!
//! Parses:
//! - OpenAI Whisper output: `{ "segments": [{ "start": 0.0, "end": 2.5, "text": "..." }], "language": "fa" }`
//! - AWS Transcribe output: `{ "results": { "items": [{ "start_time": "0.10", "end_time": "0.50", "alternatives": [{ "content": "Hello" }] }] } }`
//!
//! Saves canonical Whisper-compatible segment JSON with exact millisecond precision.

use super::SubtitleFormat;
use crate::error::{ParseWarning, Result, SubError};
use crate::model::{Cue, Subtitle};
use crate::time::{FrameRate, Timestamp};

/// OpenAI Whisper / AWS Transcribe JSON codec.
pub struct WhisperJsonFormat;

impl SubtitleFormat for WhisperJsonFormat {
    fn id(&self) -> &'static str {
        "whisper-json"
    }

    fn name(&self) -> &'static str {
        "Whisper / AWS Transcribe JSON"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["whisper", "json"]
    }

    fn detect(&self, text: &str) -> u8 {
        let end = text.floor_char_boundary(text.len().min(4096));
        let head = &text[..end];
        if head.trim_start().starts_with('{') {
            if head.contains("\"segments\"") && head.contains("\"start\"") && head.contains("\"end\"") {
                97
            } else if head.contains("\"results\"") && head.contains("\"items\"") && head.contains("\"alternatives\"") {
                96
            } else {
                0
            }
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
        let trimmed = text.trim();
        if !trimmed.starts_with('{') {
            return Err(SubError::ParseError {
                format: "whisper-json".into(),
                line: None,
                message: "expected JSON object".into(),
            });
        }

        // Detect Whisper `"segments": [...]`
        if trimmed.contains("\"segments\"") {
            if let Some(lang) = extract_json_string_field(trimmed, "language") {
                sub.metadata.insert("language".into(), lang);
            }
            if let Some(seg_start) = find_array_after_key(trimmed, "segments") {
                let seg_slice = extract_balanced_array(&trimmed[seg_start..]).unwrap_or("");
                for obj in iter_objects(seg_slice) {
                    let Some(s) = extract_json_number_field(obj, "start") else { continue };
                    let Some(e) = extract_json_number_field(obj, "end") else { continue };
                    let Some(t) = extract_json_string_field(obj, "text") else { continue };
                    let clean = t.trim().to_string();
                    if clean.is_empty() {
                        continue;
                    }
                    let mut cue = Cue::new(
                        sub.cues.len() + 1,
                        Timestamp::from_secs_f64(s),
                        Timestamp::from_secs_f64(e),
                        clean,
                    );
                    if let Some(sp) = extract_json_string_field(obj, "speaker") {
                        cue.actor = Some(sp);
                    }
                    sub.cues.push(cue);
                }
            }
            return Ok(sub);
        }

        // Detect AWS Transcribe `"results": { "items": [...] }`
        if trimmed.contains("\"items\"")
            && let Some(items_start) = find_array_after_key(trimmed, "items")
        {
            let items_slice = extract_balanced_array(&trimmed[items_start..]).unwrap_or("");
            let mut cur_start: Option<f64> = None;
            let mut cur_end: f64 = 0.0;
            let mut cur_text = String::new();

            for obj in iter_objects(items_slice) {
                let item_type = extract_json_string_field(obj, "type").unwrap_or_default();
                let content = extract_json_string_field(obj, "content").unwrap_or_default();
                if content.is_empty() {
                    continue;
                }
                if item_type == "punctuation" {
                    cur_text.push_str(&content);
                    if matches!(content.as_str(), "." | "?" | "!" | "؟")
                        && let Some(st) = cur_start.take()
                    {
                        sub.cues.push(Cue::new(
                            sub.cues.len() + 1,
                            Timestamp::from_secs_f64(st),
                            Timestamp::from_secs_f64(cur_end.max(st + 0.5)),
                            std::mem::take(&mut cur_text).trim().to_string(),
                        ));
                    }
                    continue;
                }
                let st = extract_json_string_field(obj, "start_time")
                    .and_then(|s| s.parse::<f64>().ok())
                    .or_else(|| extract_json_number_field(obj, "start_time"));
                let en = extract_json_string_field(obj, "end_time")
                    .and_then(|s| s.parse::<f64>().ok())
                    .or_else(|| extract_json_number_field(obj, "end_time"));
                if let Some(s_val) = st {
                    if cur_start.is_none() {
                        cur_start = Some(s_val);
                    }
                    cur_end = en.unwrap_or(s_val + 0.3);
                    if !cur_text.is_empty() {
                        cur_text.push(' ');
                    }
                    cur_text.push_str(&content);
                    if cur_text.len() >= 70
                        && let Some(cs) = cur_start.take()
                    {
                        sub.cues.push(Cue::new(
                            sub.cues.len() + 1,
                            Timestamp::from_secs_f64(cs),
                            Timestamp::from_secs_f64(cur_end),
                            std::mem::take(&mut cur_text).trim().to_string(),
                        ));
                    }
                }
            }
            if let Some(cs) = cur_start.take()
                && !cur_text.trim().is_empty()
            {
                sub.cues.push(Cue::new(
                    sub.cues.len() + 1,
                    Timestamp::from_secs_f64(cs),
                    Timestamp::from_secs_f64(cur_end.max(cs + 0.5)),
                    cur_text.trim().to_string(),
                ));
            }
        }

        Ok(sub)
    }

    fn format(&self, sub: &Subtitle, _fps: Option<FrameRate>) -> Result<String> {
        let lang = sub.metadata.get("language").map(String::as_str).unwrap_or("en");
        let full_text: String = sub
            .cues
            .iter()
            .map(|c| c.plain_text().replace('\n', " "))
            .collect::<Vec<_>>()
            .join(" ");

        let mut out = format!(
            "{{\n  \"text\": {},\n  \"language\": {},\n  \"segments\": [",
            json_escape(&full_text),
            json_escape(lang)
        );
        for (idx, cue) in sub.cues.iter().enumerate() {
            if idx > 0 {
                out.push(',');
            }
            out.push_str(&format!(
                "\n    {{\n      \"id\": {},\n      \"start\": {:.3},\n      \"end\": {:.3},\n      \"text\": {}",
                idx,
                cue.start.as_secs_f64(),
                cue.end.as_secs_f64(),
                json_escape(&cue.plain_text().replace('\n', " "))
            ));
            if let Some(ref actor) = cue.actor {
                out.push_str(&format!(",\n      \"speaker\": {}", json_escape(actor)));
            }
            out.push_str("\n    }");
        }
        if !sub.cues.is_empty() {
            out.push_str("\n  ");
        }
        out.push_str("]\n}\n");
        Ok(out)
    }
}

fn find_array_after_key(s: &str, key: &str) -> Option<usize> {
    let needle = format!("\"{key}\"");
    let pos = s.find(&needle)?;
    let rest = &s[pos + needle.len()..];
    let colon = rest.find(':')?;
    let after = &rest[colon + 1..];
    let bracket = after.find('[')?;
    Some(pos + needle.len() + colon + 1 + bracket)
}

fn extract_balanced_array(s: &str) -> Option<&str> {
    let mut depth = 0i32;
    let mut in_str = false;
    let mut esc = false;
    for (idx, b) in s.bytes().enumerate() {
        if in_str {
            if esc {
                esc = false;
            } else if b == b'\\' {
                esc = true;
            } else if b == b'"' {
                in_str = false;
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&s[..=idx]);
                }
            }
            _ => {}
        }
    }
    None
}

fn iter_objects(arr: &str) -> Vec<&str> {
    let mut objs = Vec::new();
    let mut depth = 0i32;
    let mut start = None;
    let mut in_str = false;
    let mut esc = false;
    for (idx, b) in arr.bytes().enumerate() {
        if in_str {
            if esc {
                esc = false;
            } else if b == b'\\' {
                esc = true;
            } else if b == b'"' {
                in_str = false;
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'{' => {
                if depth == 0 {
                    start = Some(idx);
                }
                depth += 1;
            }
            b'}' => {
                depth -= 1;
                if depth == 0
                    && let Some(st) = start.take()
                {
                    objs.push(&arr[st..=idx]);
                }
            }
            _ => {}
        }
    }
    objs
}

fn extract_json_string_field(obj: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let pos = obj.find(&needle)?;
    let rest = obj[pos + needle.len()..].trim_start();
    let after_colon = rest.strip_prefix(':')?.trim_start();
    let after_q = after_colon.strip_prefix('"')?;
    let mut out = String::new();
    let bytes = after_q.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            match bytes[i + 1] {
                b'"' => {
                    out.push('"');
                    i += 2;
                }
                b'\\' => {
                    out.push('\\');
                    i += 2;
                }
                b'n' => {
                    out.push('\n');
                    i += 2;
                }
                b'r' => {
                    out.push('\r');
                    i += 2;
                }
                b't' => {
                    out.push('\t');
                    i += 2;
                }
                b'/' => {
                    out.push('/');
                    i += 2;
                }
                b'b' => {
                    out.push('\x08');
                    i += 2;
                }
                b'f' => {
                    out.push('\x0c');
                    i += 2;
                }
                b'u' if i + 6 <= bytes.len() => {
                    if let Ok(hex_s) = std::str::from_utf8(&bytes[i + 2..i + 6])
                        && let Ok(cp) = u16::from_str_radix(hex_s, 16)
                    {
                        i += 6;
                        if (0xD800..=0xDBFF).contains(&cp)
                            && i + 6 <= bytes.len()
                            && &bytes[i..i + 2] == b"\\u"
                            && let Ok(low_s) = std::str::from_utf8(&bytes[i + 2..i + 6])
                            && let Ok(low) = u16::from_str_radix(low_s, 16)
                            && (0xDC00..=0xDFFF).contains(&low)
                        {
                            i += 6;
                            let full = 0x10000
                                + (((cp as u32 - 0xD800) << 10) | (low as u32 - 0xDC00));
                            out.push(char::from_u32(full).unwrap_or(char::REPLACEMENT_CHARACTER));
                        } else {
                            out.push(char::from_u32(cp as u32).unwrap_or(char::REPLACEMENT_CHARACTER));
                        }
                    } else {
                        out.push('u');
                        i += 2;
                    }
                }
                other => {
                    out.push(other as char);
                    i += 2;
                }
            }
            continue;
        }
        if bytes[i] == b'"' {
            return Some(out);
        }
        let ch = after_q[i..].chars().next()?;
        out.push(ch);
        i += ch.len_utf8();
    }
    None
}

fn extract_json_number_field(obj: &str, key: &str) -> Option<f64> {
    let needle = format!("\"{key}\"");
    let pos = obj.find(&needle)?;
    let rest = obj[pos + needle.len()..].trim_start();
    let after_colon = rest.strip_prefix(':')?.trim_start();
    let num_s: String = after_colon
        .chars()
        .take_while(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E'))
        .collect();
    num_s.parse::<f64>().ok()
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
