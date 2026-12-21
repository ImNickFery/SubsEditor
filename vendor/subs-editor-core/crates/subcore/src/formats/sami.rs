//! SAMI (`.smi` / `.sami`) — Microsoft Synchronized Accessible Media Interchange codec.
//!
//! Handles `<SYNC Start=ms>` blocks, clearing `&nbsp;` cues, `<P Class=...>`,
//! `<BR>` line breaks, HTML entities, and inline italic/bold/color tags.

use super::SubtitleFormat;
use crate::error::{ParseWarning, Result, WarningSeverity};
use crate::model::{Cue, Subtitle};
use crate::time::{FrameRate, Timestamp};

/// SAMI (`.smi` / `.sami`) format codec.
pub struct SamiFormat;

impl SubtitleFormat for SamiFormat {
    fn id(&self) -> &'static str {
        "sami"
    }

    fn name(&self) -> &'static str {
        "SAMI"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["smi", "sami"]
    }

    fn detect(&self, text: &str) -> u8 {
        let end = text.floor_char_boundary(text.len().min(4096));
        let lower = text[..end].to_ascii_lowercase();
        if lower.contains("<sami") && lower.contains("<sync") {
            99
        } else if lower.contains("<sync start=") {
            92
        } else {
            0
        }
    }

    fn parse(
        &self,
        text: &str,
        _fps: Option<FrameRate>,
        warnings: &mut Vec<ParseWarning>,
    ) -> Result<Subtitle> {
        let mut sub = Subtitle::new();
        let lower = text.to_ascii_lowercase();

        // Extract optional <TITLE>...</TITLE>
        if let Some(ts) = lower.find("<title>")
            && let Some(te) = lower[ts + 7..].find("</title>")
        {
            let title = text[ts + 7..ts + 7 + te].trim();
            if !title.is_empty() {
                sub.metadata.insert("title".into(), title.to_string());
            }
        }

        // Collect all `<sync ...>` positions.
        let mut syncs: Vec<(i64, usize, usize)> = Vec::new(); // (start_ms, tag_end, tag_start)
        let mut cursor = 0;
        while let Some(rel) = lower[cursor..].find("<sync") {
            let start_pos = cursor + rel;
            let Some(end_rel) = lower[start_pos..].find('>') else {
                break;
            };
            let end_pos = start_pos + end_rel + 1;
            let tag_lower = &lower[start_pos..end_pos];
            if let Some(ms) = parse_sync_start(tag_lower) {
                syncs.push((ms, end_pos, start_pos));
            } else {
                warnings.push(ParseWarning::new(
                    None,
                    WarningSeverity::Warning,
                    "sami.bad_sync_start",
                    format!("Could not parse Start attribute in {}", &text[start_pos..end_pos]),
                ));
            }
            cursor = end_pos;
        }

        let body_end = lower.find("</body>").unwrap_or(text.len());
        let mut raw_entries: Vec<(i64, Option<String>, String, bool)> = Vec::new();
        for i in 0..syncs.len() {
            let (start_ms, content_start, _) = syncs[i];
            let content_end = syncs
                .get(i + 1)
                .map(|s| s.2)
                .unwrap_or(body_end)
                .min(text.len());
            if content_start >= content_end {
                continue;
            }
            let raw_body = &text[content_start..content_end];
            let is_clear_nbsp = raw_body.to_ascii_lowercase().contains("&nbsp;");
            let (class_name, cleaned) = parse_sami_body(raw_body);
            raw_entries.push((start_ms, class_name, cleaned, is_clear_nbsp));
        }

        // Check whether this SAMI file is a timing-only template (all entries empty / `&nbsp;`).
        let has_any_text = raw_entries.iter().any(|(_, _, t, _)| !t.trim().is_empty());

        for i in 0..raw_entries.len() {
            let (start_ms, ref class_name, ref cleaned, is_clear_nbsp) = raw_entries[i];

            if cleaned.trim().is_empty() {
                if let Some(last) = sub.cues.last_mut()
                    && (is_clear_nbsp || has_any_text)
                {
                    let end_ts = Timestamp::from_millis(start_ms);
                    if end_ts > last.start {
                        last.end = end_ts;
                    }
                }
                // Timing-only template: non-`&nbsp;` empty SYNC starts an empty subtitle cue.
                if !has_any_text && !is_clear_nbsp {
                    let start = Timestamp::from_millis(start_ms);
                    let end = raw_entries
                        .get(i + 1)
                        .map(|e| Timestamp::from_millis(e.0))
                        .filter(|&e| e > start)
                        .unwrap_or(start + Timestamp::from_millis(3000));
                    let mut cue = Cue::new(sub.cues.len() + 1, start, end, String::new());
                    cue.style = class_name.clone();
                    sub.cues.push(cue);
                }
                continue;
            }

            let start = Timestamp::from_millis(start_ms);
            let default_end = raw_entries
                .get(i + 1)
                .map(|e| Timestamp::from_millis(e.0))
                .filter(|&e| e > start)
                .unwrap_or(start + Timestamp::from_millis(3000));

            if let Some(last) = sub.cues.last_mut()
                && last.end > start
            {
                last.end = start;
            }

            let mut cue = Cue::new(sub.cues.len() + 1, start, default_end, cleaned.clone());
            cue.style = class_name.clone();
            sub.cues.push(cue);
        }

        Ok(sub)
    }

    fn format(&self, sub: &Subtitle, _fps: Option<FrameRate>) -> Result<String> {
        let title = escape_html(
            sub.metadata
                .get("title")
                .map(String::as_str)
                .unwrap_or("Generated by subcore"),
        );
        let mut out = format!(
            "<SAMI>\n\
             <HEAD>\n\
             <TITLE>{title}</TITLE>\n\
             <STYLE TYPE=\"text/css\">\n\
             <!--\n\
             P {{ font-family: Arial, sans-serif; font-size: 16pt; color: white; text-align: center; }}\n\
             .ENCC {{ Name: English; lang: en-US; SAMIType: CC; }}\n\
             -->\n\
             </STYLE>\n\
             </HEAD>\n\
             <BODY>\n"
        );

        let mut last_end: Option<(i64, String)> = None;
        for cue in &sub.cues {
            let start_ms = cue.start.as_millis_rounded().max(0);
            let end_ms = cue.end.as_millis_rounded().max(start_ms + 1);
            let class = cue.style.as_deref().unwrap_or("ENCC");

            // Emit clearing sync using the *previous* cue's class.
            if let Some((prev_end, ref prev_class)) = last_end
                && start_ms > prev_end + 10
            {
                out.push_str(&format!(
                    "<SYNC Start={prev_end}><P Class={prev_class}>&nbsp;</P></SYNC>\n"
                ));
            }

            let body = cue.text.replace('\n', "<br>");
            out.push_str(&format!(
                "<SYNC Start={start_ms}><P Class={class}>{body}</P></SYNC>\n"
            ));
            last_end = Some((end_ms, class.to_string()));
        }

        if let Some((prev_end, ref prev_class)) = last_end {
            out.push_str(&format!(
                "<SYNC Start={prev_end}><P Class={prev_class}>&nbsp;</P></SYNC>\n"
            ));
        }
        out.push_str("</BODY>\n</SAMI>\n");
        Ok(out)
    }
}

fn parse_sync_start(tag_lower: &str) -> Option<i64> {
    let pos = tag_lower.find("start=")?;
    let rest = tag_lower[pos + 6..].trim_start();
    let trimmed = rest.trim_start_matches(['"', '\'']);
    let digits: String = trimmed
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '-')
        .collect();
    digits.parse::<i64>().ok()
}

fn parse_sami_body(raw: &str) -> (Option<String>, String) {
    let mut class_name = None;
    let mut out = String::new();
    let mut i = 0;
    let bytes = raw.as_bytes();

    while i < bytes.len() {
        if bytes[i] == b'<'
            && let Some(end_rel) = raw[i..].find('>')
        {
            let tag = raw[i + 1..i + end_rel].trim();
            let tl = tag.to_ascii_lowercase();
            if tl.starts_with("br") {
                out.push('\n');
            } else if tl.starts_with("p ") {
                if let Some(cp) = tl.find("class=") {
                    let rest = &tag[cp + 6..];
                    let cls: String = rest
                        .trim_start_matches(['"', '\''])
                        .chars()
                        .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '-')
                        .collect();
                    if !cls.is_empty() {
                        class_name = Some(cls);
                    }
                }
            } else if matches!(tl.as_str(), "i" | "/i" | "b" | "/b" | "u" | "/u" | "s" | "/s") {
                out.push('<');
                out.push_str(&tl);
                out.push('>');
            }
            i += end_rel + 1;
            continue;
        }
        if bytes[i] == b'&'
            && let Some(semi) = raw[i..].find(';')
            && semi <= 10
        {
            let ent = &raw[i + 1..i + semi];
            let repl = match ent.to_ascii_lowercase().as_str() {
                "nbsp" => Some(' '),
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
            if let Some(ch) = repl {
                out.push(ch);
                i += semi + 1;
                continue;
            }
        }
        let ch = raw[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    let cleaned = out
        .split('\n')
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    (class_name, cleaned)
}

fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
    out
}
