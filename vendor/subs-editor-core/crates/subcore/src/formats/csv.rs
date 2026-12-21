//! RFC 4180 CSV subtitle table codec (`.csv`) for spreadsheet & localization workflows.

use super::SubtitleFormat;
use crate::error::{ParseWarning, Result};
use crate::model::{Cue, Subtitle};
use crate::time::{FrameRate, Timestamp};

/// CSV subtitle table codec (`Number,Start,End,Duration,Actor,Style,Text`).
pub struct CsvFormat;

impl SubtitleFormat for CsvFormat {
    fn id(&self) -> &'static str {
        "csv"
    }

    fn name(&self) -> &'static str {
        "CSV Subtitle Table"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["csv"]
    }

    fn detect(&self, text: &str) -> u8 {
        let first = text.lines().next().unwrap_or("").to_ascii_lowercase();
        if first.contains("start") && first.contains("end") && first.contains("text") && first.contains(',') {
            91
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
        let rows = parse_csv_rows(text);
        let mut sub = Subtitle::new();
        let Some(header) = rows.first() else {
            return Ok(sub);
        };

        let col = |names: &[&str]| -> Option<usize> {
            header
                .iter()
                .position(|h| names.contains(&h.trim().to_ascii_lowercase().as_str()))
        };
        let i_start = col(&["start", "in", "start_time", "begin"]).unwrap_or(1);
        let i_end = col(&["end", "out", "end_time", "stop"]).unwrap_or(2);
        let i_actor = col(&["actor", "speaker", "name"]);
        let i_style = col(&["style"]);
        let i_text = col(&["text", "subtitle", "line", "dialogue"]).unwrap_or(header.len().saturating_sub(1));

        for row in rows.iter().skip(1) {
            let Some(s_str) = row.get(i_start) else { continue };
            let Some(e_str) = row.get(i_end) else { continue };
            let Ok(start) = Timestamp::parse_any(s_str) else { continue };
            let Ok(end) = Timestamp::parse_any(e_str) else { continue };
            let text_val = row.get(i_text).cloned().unwrap_or_default();
            let mut cue = Cue::new(sub.cues.len() + 1, start, end, text_val);
            if let Some(ia) = i_actor {
                cue.actor = row.get(ia).filter(|s| !s.is_empty()).cloned();
            }
            if let Some(is) = i_style {
                cue.style = row.get(is).filter(|s| !s.is_empty()).cloned();
            }
            sub.cues.push(cue);
        }

        Ok(sub)
    }

    fn format(&self, sub: &Subtitle, _fps: Option<FrameRate>) -> Result<String> {
        let mut out = String::from("Number,Start,End,DurationMs,Actor,Style,Text\n");
        for (idx, cue) in sub.cues.iter().enumerate() {
            out.push_str(&format!(
                "{},{},{},{},{},{},{}\n",
                idx + 1,
                csv_field(&cue.start.format_srt()),
                csv_field(&cue.end.format_srt()),
                cue.duration().as_millis_rounded(),
                csv_field(cue.actor.as_deref().unwrap_or("")),
                csv_field(cue.style.as_deref().unwrap_or("")),
                csv_field(&cue.text),
            ));
        }
        Ok(out)
    }
}

fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

fn parse_csv_rows(input: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut chars = input.chars().peekable();

    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(ch);
            }
        } else {
            match ch {
                '"' => in_quotes = true,
                ',' => {
                    row.push(std::mem::take(&mut field));
                }
                '\n' => {
                    row.push(std::mem::take(&mut field));
                    if !(row.len() == 1 && row[0].is_empty()) {
                        rows.push(std::mem::take(&mut row));
                    } else {
                        row.clear();
                    }
                }
                '\r' => {}
                c => field.push(c),
            }
        }
    }

    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}
