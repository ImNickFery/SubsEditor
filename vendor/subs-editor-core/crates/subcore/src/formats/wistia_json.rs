//! Wistia JSON transcript/caption codec (`.wistia.json` / `.json`).
//!
//! Structure:
//! ```json
//! {
//!   "captions": {
//!     "language": "eng",
//!     "lines": [
//!       { "start": 0.5, "end": 3.2, "text": ["Hello world"] }
//!     ]
//!   }
//! }
//! ```
//! Also accepts `"text"` as a plain string or an array of lines.

use super::SubtitleFormat;
use crate::error::{ParseWarning, Result, SubError};
use crate::model::{Cue, Subtitle};
use crate::time::{FrameRate, Timestamp};

/// Wistia JSON caption format codec.
pub struct WistiaJsonFormat;

impl SubtitleFormat for WistiaJsonFormat {
    fn id(&self) -> &'static str {
        "wistia-json"
    }

    fn name(&self) -> &'static str {
        "Wistia JSON"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["wistia.json"]
    }

    fn detect(&self, text: &str) -> u8 {
        let t = text.trim_start();
        if t.starts_with('{') && t.contains("\"captions\"") && t.contains("\"lines\"") {
            94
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
        let root = parse_json(text).map_err(|m| SubError::ParseError {
            format: "wistia-json".into(),
            line: None,
            message: m,
        })?;
        let mut sub = Subtitle::new();

        let captions = root
            .get_obj()
            .and_then(|o| find_key(o, "captions"))
            .and_then(JVal::get_obj)
            .ok_or_else(|| SubError::ParseError {
                format: "wistia-json".into(),
                line: None,
                message: "missing 'captions' object".into(),
            })?;

        if let Some(lang) = find_key(captions, "language").and_then(JVal::get_str) {
            sub.metadata.insert("language".into(), lang.to_string());
        }

        let lines = find_key(captions, "lines")
            .and_then(JVal::get_arr)
            .ok_or_else(|| SubError::ParseError {
                format: "wistia-json".into(),
                line: None,
                message: "missing 'captions.lines' array".into(),
            })?;

        for item in lines {
            let Some(obj) = item.get_obj() else {
                continue;
            };
            let start_s = find_key(obj, "start")
                .and_then(JVal::get_num)
                .unwrap_or(0.0);
            let end_s = find_key(obj, "end")
                .and_then(JVal::get_num)
                .unwrap_or(start_s + 2.0);
            let text_val = match find_key(obj, "text") {
                Some(JVal::Str(s)) => s.clone(),
                Some(JVal::Arr(arr)) => arr
                    .iter()
                    .filter_map(JVal::get_str)
                    .collect::<Vec<_>>()
                    .join("\n"),
                _ => String::new(),
            };
            if text_val.trim().is_empty() {
                continue;
            }
            sub.cues.push(Cue::new(
                sub.cues.len() + 1,
                Timestamp::from_secs_f64(start_s),
                Timestamp::from_secs_f64(end_s),
                text_val,
            ));
        }

        Ok(sub)
    }

    fn format(&self, sub: &Subtitle, _fps: Option<FrameRate>) -> Result<String> {
        let lang = sub
            .metadata
            .get("language")
            .map(String::as_str)
            .unwrap_or("eng");
        let mut out = format!(
            "{{\n  \"captions\": {{\n    \"language\": \"{}\",\n    \"lines\": [\n",
            esc_json(lang)
        );
        for (i, cue) in sub.cues.iter().enumerate() {
            let line_items: Vec<String> = cue
                .text
                .split('\n')
                .map(|l| format!("\"{}\"", esc_json(l)))
                .collect();
            let comma = if i + 1 < sub.cues.len() { "," } else { "" };
            out.push_str(&format!(
                "      {{ \"start\": {:.3}, \"end\": {:.3}, \"text\": [{}] }}{comma}\n",
                cue.start.as_secs_f64(),
                cue.end.as_secs_f64(),
                line_items.join(", ")
            ));
        }
        out.push_str("    ]\n  }\n}\n");
        Ok(out)
    }
}

#[derive(Debug, Clone)]
enum JVal {
    Null,
    Bool,
    Num(f64),
    Str(String),
    Arr(Vec<JVal>),
    Obj(Vec<(String, JVal)>),
}

impl JVal {
    fn get_str(&self) -> Option<&str> {
        if let Self::Str(s) = self { Some(s) } else { None }
    }
    fn get_num(&self) -> Option<f64> {
        if let Self::Num(n) = self { Some(*n) } else { None }
    }
    fn get_arr(&self) -> Option<&[JVal]> {
        if let Self::Arr(a) = self { Some(a) } else { None }
    }
    fn get_obj(&self) -> Option<&[(String, JVal)]> {
        if let Self::Obj(o) = self { Some(o) } else { None }
    }
}

fn find_key<'a>(obj: &'a [(String, JVal)], key: &str) -> Option<&'a JVal> {
    obj.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

fn esc_json(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn parse_json(src: &str) -> std::result::Result<JVal, String> {
    let mut p = Parser {
        b: src.as_bytes(),
        i: 0,
    };
    p.ws();
    let v = p.val()?;
    p.ws();
    if p.i != p.b.len() {
        return Err("unexpected trailing data".into());
    }
    Ok(v)
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Parser<'a> {
    fn ws(&mut self) {
        while self.i < self.b.len() && matches!(self.b[self.i], b' ' | b'\t' | b'\r' | b'\n') {
            self.i += 1;
        }
    }

    fn val(&mut self) -> std::result::Result<JVal, String> {
        self.ws();
        match self.b.get(self.i).copied() {
            Some(b'"') => self.string().map(JVal::Str),
            Some(b'{') => self.obj(),
            Some(b'[') => self.arr(),
            Some(b't') if self.b[self.i..].starts_with(b"true") => {
                self.i += 4;
                Ok(JVal::Bool)
            }
            Some(b'f') if self.b[self.i..].starts_with(b"false") => {
                self.i += 5;
                Ok(JVal::Bool)
            }
            Some(b'n') if self.b[self.i..].starts_with(b"null") => {
                self.i += 4;
                Ok(JVal::Null)
            }
            Some(b'-' | b'0'..=b'9') => self.num().map(JVal::Num),
            _ => Err(format!("unexpected byte at {}", self.i)),
        }
    }

    fn obj(&mut self) -> std::result::Result<JVal, String> {
        self.i += 1;
        let mut out = Vec::new();
        self.ws();
        if self.b.get(self.i) == Some(&b'}') {
            self.i += 1;
            return Ok(JVal::Obj(out));
        }
        loop {
            self.ws();
            let k = self.string()?;
            self.ws();
            if self.b.get(self.i) != Some(&b':') {
                return Err("expected ':'".into());
            }
            self.i += 1;
            let v = self.val()?;
            out.push((k, v));
            self.ws();
            match self.b.get(self.i).copied() {
                Some(b',') => self.i += 1,
                Some(b'}') => {
                    self.i += 1;
                    return Ok(JVal::Obj(out));
                }
                _ => return Err("expected ',' or '}'".into()),
            }
        }
    }

    fn arr(&mut self) -> std::result::Result<JVal, String> {
        self.i += 1;
        let mut out = Vec::new();
        self.ws();
        if self.b.get(self.i) == Some(&b']') {
            self.i += 1;
            return Ok(JVal::Arr(out));
        }
        loop {
            out.push(self.val()?);
            self.ws();
            match self.b.get(self.i).copied() {
                Some(b',') => self.i += 1,
                Some(b']') => {
                    self.i += 1;
                    return Ok(JVal::Arr(out));
                }
                _ => return Err("expected ',' or ']'".into()),
            }
        }
    }

    fn num(&mut self) -> std::result::Result<f64, String> {
        let start = self.i;
        while self.i < self.b.len()
            && matches!(self.b[self.i], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')
        {
            self.i += 1;
        }
        let s = std::str::from_utf8(&self.b[start..self.i]).map_err(|e| e.to_string())?;
        s.parse::<f64>().map_err(|e| e.to_string())
    }

    fn string(&mut self) -> std::result::Result<String, String> {
        if self.b.get(self.i) != Some(&b'"') {
            return Err("expected '\"'".into());
        }
        self.i += 1;
        let mut out = String::new();
        while self.i < self.b.len() {
            let c = self.b[self.i];
            if c == b'"' {
                self.i += 1;
                return Ok(out);
            }
            if c == b'\\' {
                self.i += 1;
                let esc = *self.b.get(self.i).ok_or("unterminated escape")?;
                self.i += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\x08'),
                    b'f' => out.push('\x0c'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let cp = self.hex4()?;
                        if (0xD800..=0xDBFF).contains(&cp)
                            && self.b.get(self.i..self.i + 2) == Some(b"\\u")
                        {
                            self.i += 2;
                            let low = self.hex4()?;
                            if (0xDC00..=0xDFFF).contains(&low) {
                                let full = 0x10000
                                    + (((cp as u32 - 0xD800) << 10) | (low as u32 - 0xDC00));
                                if let Some(ch) = char::from_u32(full) {
                                    out.push(ch);
                                }
                            } else {
                                out.push(char::REPLACEMENT_CHARACTER);
                            }
                        } else if let Some(ch) = char::from_u32(cp as u32) {
                            out.push(ch);
                        } else {
                            out.push(char::REPLACEMENT_CHARACTER);
                        }
                    }
                    other => out.push(other as char),
                }
            } else {
                let s = std::str::from_utf8(&self.b[self.i..]).map_err(|e| e.to_string())?;
                let ch = s.chars().next().ok_or("unexpected eof")?;
                out.push(ch);
                self.i += ch.len_utf8();
            }
        }
        Err("unterminated string".into())
    }

    fn hex4(&mut self) -> std::result::Result<u16, String> {
        let slice = self.b.get(self.i..self.i + 4).ok_or("short \\u escape")?;
        let s = std::str::from_utf8(slice).map_err(|e| e.to_string())?;
        self.i += 4;
        u16::from_str_radix(s, 16).map_err(|e| e.to_string())
    }
}
