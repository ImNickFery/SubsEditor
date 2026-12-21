//! TTML / DFXP (`.ttml`, `.dfxp`, `.xml`) codec using a safe zero-dependency XML scanner.

use super::SubtitleFormat;
use crate::error::{ParseWarning, Result, WarningSeverity};
use crate::model::{Cue, Subtitle};
use crate::time::{FrameRate, Timestamp};

/// TTML / DFXP XML subtitle codec.
pub struct TtmlFormat;

impl SubtitleFormat for TtmlFormat {
    fn id(&self) -> &'static str {
        "ttml"
    }

    fn name(&self) -> &'static str {
        "TTML / DFXP"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["ttml", "dfxp", "xml"]
    }

    fn detect(&self, text: &str) -> u8 {
        let end = text.floor_char_boundary(text.len().min(1024));
        let head = &text[..end];
        if (head.contains("<tt ") || head.contains("<tt>"))
            && (head.contains("ttml") || head.contains("dfxp") || head.contains("<body") || head.contains("<p "))
        {
            98
        } else if head.contains("<p begin=") && head.contains("end=") {
            85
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

        // Check optional ttp:tickRate attribute on <tt ...>
        let tick_rate = extract_xml_attr(text, "ttp:tickRate")
            .or_else(|| extract_xml_attr(text, "tickRate"))
            .and_then(|s| s.parse::<f64>().ok());

        let mut search_from = 0;
        while let Some(rel) = find_p_open(&text[search_from..]) {
            let tag_start = search_from + rel;
            let Some(tag_end_rel) = text[tag_start..].find('>') else {
                break;
            };
            let tag_end = tag_start + tag_end_rel;
            let open_tag = &text[tag_start..=tag_end];
            let self_closing = open_tag.ends_with("/>");

            let begin_attr = extract_xml_attr(open_tag, "begin");
            let end_attr = extract_xml_attr(open_tag, "end");
            let dur_attr = extract_xml_attr(open_tag, "dur");

            let body = if self_closing {
                search_from = tag_end + 1;
                ""
            } else {
                let content_start = tag_end + 1;
                let Some(close_rel) = text[content_start..].find("</p>") else {
                    warnings.push(ParseWarning::new(
                        None,
                        WarningSeverity::Error,
                        "ttml.unclosed_p",
                        "Unclosed <p> element in TTML",
                    ));
                    break;
                };
                search_from = content_start + close_rel + 4;
                &text[content_start..content_start + close_rel]
            };

            let Some(begin_s) = begin_attr else {
                continue;
            };
            let Ok(start) = parse_ttml_time(begin_s, tick_rate) else {
                warnings.push(ParseWarning::new(
                    None,
                    WarningSeverity::Error,
                    "ttml.bad_begin",
                    format!("Invalid TTML begin time: {begin_s}"),
                ));
                continue;
            };
            let end = if let Some(es) = end_attr {
                match parse_ttml_time(es, tick_rate) {
                    Ok(t) => t,
                    Err(_) => {
                        warnings.push(ParseWarning::new(
                            None,
                            WarningSeverity::Error,
                            "ttml.bad_end",
                            format!("Invalid TTML end time: {es}"),
                        ));
                        continue;
                    }
                }
            } else if let Some(ds) = dur_attr {
                start + parse_ttml_time(ds, tick_rate).unwrap_or(Timestamp::from_millis(2000))
            } else {
                start + Timestamp::from_millis(2000)
            };

            let clean = ttml_body_to_text(body);
            sub.cues.push(Cue::new(sub.cues.len() + 1, start, end, clean));
        }

        Ok(sub)
    }

    fn format(&self, sub: &Subtitle, _fps: Option<FrameRate>) -> Result<String> {
        let mut out = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <tt xmlns=\"http://www.w3.org/ns/ttml\" xmlns:tts=\"http://www.w3.org/ns/ttml#styling\" xml:lang=\"en\">\n\
             \x20 <head>\n\
             \x20   <styling>\n\
             \x20     <style xml:id=\"default\" tts:color=\"white\" tts:fontSize=\"100%\" tts:textAlign=\"center\"/>\n\
             \x20     <style xml:id=\"italic\" tts:fontStyle=\"italic\"/>\n\
             \x20   </styling>\n\
             \x20 </head>\n\
             \x20 <body>\n\
             \x20   <div style=\"default\">\n",
        );

        for cue in &sub.cues {
            let begin = cue.start.format_vtt();
            let end = cue.end.format_vtt();
            let rt = crate::richtext::RichText::parse(&cue.text);
            let mut inner = String::new();
            for span in &rt.spans {
                let escaped = escape_xml(&span.text).replace('\n', "<br/>");
                if span.style.italic {
                    inner.push_str("<span tts:fontStyle=\"italic\">");
                    inner.push_str(&escaped);
                    inner.push_str("</span>");
                } else if span.style.bold {
                    inner.push_str("<span tts:fontWeight=\"bold\">");
                    inner.push_str(&escaped);
                    inner.push_str("</span>");
                } else {
                    inner.push_str(&escaped);
                }
            }
            out.push_str(&format!(
                "      <p begin=\"{begin}\" end=\"{end}\">{inner}</p>\n"
            ));
        }

        out.push_str("    </div>\n  </body>\n</tt>\n");
        Ok(out)
    }
}

fn find_p_open(s: &str) -> Option<usize> {
    let mut offset = 0;
    while let Some(pos) = s[offset..].find("<p") {
        let abs = offset + pos;
        let next = s[abs + 2..].chars().next();
        if matches!(next, Some(' ') | Some('\t') | Some('\n') | Some('>')) {
            return Some(abs);
        }
        offset = abs + 2;
    }
    None
}

fn parse_ttml_time(s: &str, tick_rate: Option<f64>) -> Result<Timestamp> {
    let trimmed = s.trim();
    if let Some(ticks) = trimmed.strip_suffix('t')
        && let (Ok(v), Some(rate)) = (ticks.parse::<f64>(), tick_rate)
        && rate > 0.0
    {
        return Ok(Timestamp::from_secs_f64(v / rate));
    }
    Timestamp::parse_any(trimmed)
}

fn extract_xml_attr<'a>(tag: &'a str, attr: &str) -> Option<&'a str> {
    let needle = format!("{attr}=");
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

fn ttml_body_to_text(body: &str) -> String {
    let mut out = String::new();
    let mut span_italic_stack: Vec<bool> = Vec::new();
    let mut i = 0;
    let bytes = body.as_bytes();
    while i < bytes.len() {
        if bytes[i] == b'<'
            && let Some(end_rel) = body[i..].find('>')
        {
            let tag = body[i + 1..i + end_rel].trim();
            let lower = tag.to_ascii_lowercase();
            if lower.starts_with("br") {
                out.push('\n');
            } else if lower.starts_with("span") && !lower.ends_with('/') {
                let is_italic = lower.contains("italic");
                span_italic_stack.push(is_italic);
                if is_italic {
                    out.push_str("<i>");
                }
            } else if lower == "/span"
                && span_italic_stack.pop().unwrap_or(false)
            {
                out.push_str("</i>");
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
                _ if ent.starts_with("#x") => {
                    u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32)
                }
                _ if ent.starts_with('#') => ent[1..].parse::<u32>().ok().and_then(char::from_u32),
                _ => None,
            };
            if let Some(c) = ch {
                out.push(c);
                i += semi + 1;
                continue;
            }
        }
        let ch = body[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out.trim().to_string()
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
