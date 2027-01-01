//! Canonical lossless JSON codec (`.subjson` / `.json`) — zero dependencies.
//!
//! Preserves exact microsecond timestamps, cue IDs, actors, styles, settings,
//! metadata, and extra attributes.

use super::SubtitleFormat;
use crate::error::{ParseWarning, Result, SubError};
use crate::model::{Cue, Subtitle};
use crate::time::{FrameRate, Timestamp};

/// Lossless canonical JSON subtitle format.
pub struct JsonFormat;

impl SubtitleFormat for JsonFormat {
    fn id(&self) -> &'static str {
        "json"
    }

    fn name(&self) -> &'static str {
        "SubCore JSON"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["subjson", "json"]
    }

    fn detect(&self, text: &str) -> u8 {
        let t = text.trim_start();
        if t.starts_with('{') && t.contains("\"cues\"") && t.contains("\"start_us\"") {
            99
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
        let val = JsonVal::parse(text).map_err(|msg| SubError::ParseError {
            format: "json".into(),
            line: None,
            message: msg,
        })?;
        let obj = val.as_obj().ok_or_else(|| SubError::ParseError {
            format: "json".into(),
            line: None,
            message: "root must be a JSON object".into(),
        })?;

        let mut sub = Subtitle::new();
        if let Some(meta) = obj.find_key("metadata").and_then(JsonVal::as_obj) {
            for (k, v) in meta {
                if let Some(s) = v.as_str() {
                    sub.metadata.insert(k.clone(), s.to_string());
                }
            }
        }
        if let Some(cues) = obj.find_key("cues").and_then(JsonVal::as_arr) {
            for item in cues {
                let Some(co) = item.as_obj() else { continue };
                let start_us = co.find_key("start_us").and_then(JsonVal::as_i64).unwrap_or(0);
                let end_us = co.find_key("end_us").and_then(JsonVal::as_i64).unwrap_or(start_us);
                let text = co
                    .find_key("text")
                    .and_then(JsonVal::as_str)
                    .unwrap_or("")
                    .to_string();
                let mut cue = Cue::new(
                    sub.cues.len() + 1,
                    Timestamp::from_micros(start_us),
                    Timestamp::from_micros(end_us),
                    text,
                );
                cue.id = co.find_key("id").and_then(JsonVal::as_i64).unwrap_or(0).max(0) as u64;
                cue.style = co.find_key("style").and_then(JsonVal::as_str).map(str::to_string);
                cue.actor = co.find_key("actor").and_then(JsonVal::as_str).map(str::to_string);
                cue.cue_id = co.find_key("cue_id").and_then(JsonVal::as_str).map(str::to_string);
                cue.settings = co
                    .find_key("settings")
                    .and_then(JsonVal::as_str)
                    .map(str::to_string);
                cue.layer = co.find_key("layer").and_then(JsonVal::as_i64).unwrap_or(0) as i32;
                cue.margin_l = co.find_key("margin_l").and_then(JsonVal::as_i64).unwrap_or(0) as i32;
                cue.margin_r = co.find_key("margin_r").and_then(JsonVal::as_i64).unwrap_or(0) as i32;
                cue.margin_v = co.find_key("margin_v").and_then(JsonVal::as_i64).unwrap_or(0) as i32;
                cue.effect = co.find_key("effect").and_then(JsonVal::as_str).map(str::to_string);
                cue.region = co.find_key("region").and_then(JsonVal::as_str).map(str::to_string);
                cue.is_comment = co.find_key("is_comment").and_then(JsonVal::as_bool).unwrap_or(false);
                cue.bookmark = co
                    .find_key("bookmark")
                    .and_then(JsonVal::as_str)
                    .map(str::to_string);
                sub.cues.push(cue);
            }
        }
        sub.ensure_ids();
        Ok(sub)
    }

    fn format(&self, sub: &Subtitle, _fps: Option<FrameRate>) -> Result<String> {
        let mut out = String::from("{\n  \"version\": 1,\n  \"metadata\": {");
        let mut first_m = true;
        for (k, v) in &sub.metadata {
            if !first_m {
                out.push(',');
            }
            first_m = false;
            out.push_str(&format!("\n    {}: {}", json_str(k), json_str(v)));
        }
        if !first_m {
            out.push_str("\n  ");
        }
        out.push_str("},\n  \"cues\": [");
        for (i, cue) in sub.cues.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&format!(
                "\n    {{\n      \"id\": {},\n      \"start_us\": {},\n      \"end_us\": {},\n      \"text\": {}",
                cue.id,
                cue.start.as_micros(),
                cue.end.as_micros(),
                json_str(&cue.text),
            ));
            if let Some(ref s) = cue.style {
                out.push_str(&format!(",\n      \"style\": {}", json_str(s)));
            }
            if let Some(ref a) = cue.actor {
                out.push_str(&format!(",\n      \"actor\": {}", json_str(a)));
            }
            if let Some(ref cid) = cue.cue_id {
                out.push_str(&format!(",\n      \"cue_id\": {}", json_str(cid)));
            }
            if let Some(ref st) = cue.settings {
                out.push_str(&format!(",\n      \"settings\": {}", json_str(st)));
            }
            if cue.layer != 0 {
                out.push_str(&format!(",\n      \"layer\": {}", cue.layer));
            }
            if cue.margin_l != 0 {
                out.push_str(&format!(",\n      \"margin_l\": {}", cue.margin_l));
            }
            if cue.margin_r != 0 {
                out.push_str(&format!(",\n      \"margin_r\": {}", cue.margin_r));
            }
            if cue.margin_v != 0 {
                out.push_str(&format!(",\n      \"margin_v\": {}", cue.margin_v));
            }
            if let Some(ref eff) = cue.effect {
                out.push_str(&format!(",\n      \"effect\": {}", json_str(eff)));
            }
            if let Some(ref reg) = cue.region {
                out.push_str(&format!(",\n      \"region\": {}", json_str(reg)));
            }
            if cue.is_comment {
                out.push_str(",\n      \"is_comment\": true");
            }
            if let Some(ref bm) = cue.bookmark {
                out.push_str(&format!(",\n      \"bookmark\": {}", json_str(bm)));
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

fn json_str(s: &str) -> String {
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

enum JsonVal {
    Null,
    Bool(bool),
    Int(i64),
    Str(String),
    Arr(Vec<JsonVal>),
    Obj(Vec<(String, JsonVal)>),
}

impl JsonVal {
    fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s.as_str()),
            _ => None,
        }
    }
    fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Int(n) => Some(*n),
            _ => None,
        }
    }
    fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }
    fn as_arr(&self) -> Option<&[JsonVal]> {
        match self {
            Self::Arr(a) => Some(a.as_slice()),
            _ => None,
        }
    }
    fn as_obj(&self) -> Option<&[(String, JsonVal)]> {
        match self {
            Self::Obj(o) => Some(o.as_slice()),
            _ => None,
        }
    }

    fn parse(input: &str) -> std::result::Result<Self, String> {
        let mut p = JsonParser {
            bytes: input.as_bytes(),
            pos: 0,
        };
        let v = p.parse_val()?;
        p.skip_ws();
        if p.pos != p.bytes.len() {
            return Err(format!("trailing garbage at byte {}", p.pos));
        }
        Ok(v)
    }
}

trait AssocGet {
    fn find_key(&self, key: &str) -> Option<&JsonVal>;
}

impl AssocGet for [(String, JsonVal)] {
    fn find_key(&self, key: &str) -> Option<&JsonVal> {
        self.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn parse_val(&mut self) -> std::result::Result<JsonVal, String> {
        self.skip_ws();
        match self.peek() {
            Some(b'{') => self.parse_obj(),
            Some(b'[') => self.parse_arr(),
            Some(b'"') => Ok(JsonVal::Str(self.parse_str()?)),
            Some(b't') => self.expect("true", JsonVal::Bool(true)),
            Some(b'f') => self.expect("false", JsonVal::Bool(false)),
            Some(b'n') => self.expect("null", JsonVal::Null),
            Some(b'-') | Some(b'0'..=b'9') => self.parse_num(),
            other => Err(format!("unexpected token at {}: {other:?}", self.pos)),
        }
    }

    fn expect(&mut self, lit: &str, val: JsonVal) -> std::result::Result<JsonVal, String> {
        if self.bytes[self.pos..].starts_with(lit.as_bytes()) {
            self.pos += lit.len();
            Ok(val)
        } else {
            Err(format!("expected {lit} at {}", self.pos))
        }
    }

    fn parse_obj(&mut self) -> std::result::Result<JsonVal, String> {
        self.pos += 1; // '{'
        let mut entries = Vec::new();
        loop {
            self.skip_ws();
            if self.peek() == Some(b'}') {
                self.pos += 1;
                return Ok(JsonVal::Obj(entries));
            }
            let key = self.parse_str()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(format!("expected ':' at {}", self.pos));
            }
            self.pos += 1;
            let val = self.parse_val()?;
            entries.push((key, val));
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(JsonVal::Obj(entries));
                }
                _ => return Err(format!("expected ',' or '}}' at {}", self.pos)),
            }
        }
    }

    fn parse_arr(&mut self) -> std::result::Result<JsonVal, String> {
        self.pos += 1; // '['
        let mut items = Vec::new();
        loop {
            self.skip_ws();
            if self.peek() == Some(b']') {
                self.pos += 1;
                return Ok(JsonVal::Arr(items));
            }
            items.push(self.parse_val()?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(JsonVal::Arr(items));
                }
                _ => return Err(format!("expected ',' or ']' at {}", self.pos)),
            }
        }
    }

    fn parse_str(&mut self) -> std::result::Result<String, String> {
        if self.peek() != Some(b'"') {
            return Err(format!("expected '\"' at {}", self.pos));
        }
        self.pos += 1;
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b == b'"' {
                self.pos += 1;
                return Ok(out);
            }
            if b == b'\\' {
                self.pos += 1;
                let esc = self.bytes.get(self.pos).copied().ok_or("unterminated escape")?;
                self.pos += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'b' => out.push('\x08'),
                    b'f' => out.push('\x0c'),
                    b'u' => {
                        let code = self.parse_hex4()?;
                        // Handle UTF-16 surrogate pairs (e.g. `\uD83D\uDE02` -> emoji).
                        if (0xD800..=0xDBFF).contains(&code)
                            && self.bytes.get(self.pos..self.pos + 2) == Some(b"\\u")
                        {
                            self.pos += 2;
                            let low = self.parse_hex4()?;
                            if (0xDC00..=0xDFFF).contains(&low) {
                                let scalar = 0x10000
                                    + (((code - 0xD800) << 10) | (low - 0xDC00));
                                out.push(char::from_u32(scalar).unwrap_or(char::REPLACEMENT_CHARACTER));
                            } else {
                                out.push(char::REPLACEMENT_CHARACTER);
                            }
                        } else {
                            out.push(char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER));
                        }
                    }
                    _ => return Err("unknown escape".into()),
                }
            } else {
                let s = std::str::from_utf8(&self.bytes[self.pos..])
                    .map_err(|_| "invalid utf-8 in json string")?;
                let ch = s.chars().next().unwrap();
                out.push(ch);
                self.pos += ch.len_utf8();
            }
        }
        Err("unterminated string".into())
    }

    fn parse_hex4(&mut self) -> std::result::Result<u32, String> {
        let slice = self.bytes.get(self.pos..self.pos + 4).ok_or("short \\u")?;
        let hex = std::str::from_utf8(slice).map_err(|_| "bad \\u")?;
        let code = u32::from_str_radix(hex, 16).map_err(|_| "bad \\u hex")?;
        self.pos += 4;
        Ok(code)
    }

    fn parse_num(&mut self) -> std::result::Result<JsonVal, String> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        while self
            .peek()
            .is_some_and(|b| b.is_ascii_digit() || b == b'.' || b == b'e' || b == b'E' || b == b'+' || b == b'-')
        {
            self.pos += 1;
        }
        let s = std::str::from_utf8(&self.bytes[start..self.pos]).map_err(|_| "bad number")?;
        if let Ok(n) = s.parse::<i64>() {
            Ok(JsonVal::Int(n))
        } else if let Ok(f) = s.parse::<f64>() {
            Ok(JsonVal::Int(f.round() as i64))
        } else {
            Err(format!("invalid number: {s}"))
        }
    }
}
