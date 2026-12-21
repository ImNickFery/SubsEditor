//! D-Cinema SMPTE & Interop XML subtitle codec (`.dcxml` / `.xml`).

use super::SubtitleFormat;
use crate::error::{ParseWarning, Result};
use crate::model::{Cue, Subtitle};
use crate::time::{FrameRate, Timestamp};

/// D-Cinema SMPTE / Interop subtitle XML codec.
pub struct DCinemaFormat;

impl SubtitleFormat for DCinemaFormat {
    fn id(&self) -> &'static str {
        "dcinema"
    }

    fn name(&self) -> &'static str {
        "D-Cinema SMPTE / Interop"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["dcxml"]
    }

    fn detect(&self, text: &str) -> u8 {
        let end = text.floor_char_boundary(text.len().min(2048));
        let head = &text[..end];
        if head.contains("<DCSubtitle") || head.contains("<SubtitleReel") {
            99
        } else {
            0
        }
    }

    fn parse(
        &self,
        text: &str,
        fps_opt: Option<FrameRate>,
        _warnings: &mut Vec<ParseWarning>,
    ) -> Result<Subtitle> {
        let mut sub = Subtitle::new();
        let fps = parse_edit_rate(text)
            .or(fps_opt)
            .unwrap_or(FrameRate::FPS_24);
        sub.frame_rate = Some(fps);

        if let Some(title) = extract_tag_text(text, "ContentTitleText")
            .or_else(|| extract_tag_text(text, "MovieTitle"))
        {
            sub.metadata.insert("title".into(), title);
        }
        if let Some(lang) = extract_tag_text(text, "Language") {
            sub.metadata.insert("language".into(), lang);
        }

        let mut pos = 0usize;
        while let Some(rel) = text[pos..].find("<Subtitle ") {
            let start_tag = pos + rel;
            let Some(open_end_rel) = text[start_tag..].find('>') else { break };
            let open_end = start_tag + open_end_rel;
            let tag = &text[start_tag..=open_end];
            let Some(close_rel) = text[open_end + 1..].find("</Subtitle>") else { break };
            let body = &text[open_end + 1..open_end + 1 + close_rel];
            pos = open_end + 1 + close_rel + 11;

            let Some(in_s) = attr(tag, "TimeIn") else { continue };
            let Some(out_s) = attr(tag, "TimeOut") else { continue };
            let start = Timestamp::parse_smpte(in_s, fps)
                .or_else(|_| Timestamp::parse_any(in_s))
                .unwrap_or(Timestamp::ZERO);
            let end = Timestamp::parse_smpte(out_s, fps)
                .or_else(|_| Timestamp::parse_any(out_s))
                .unwrap_or(start + Timestamp::from_millis(2000));

            let mut lines = Vec::new();
            let mut tp = 0usize;
            while let Some(tr) = body[tp..].find("<Text") {
                let ts = tp + tr;
                let Some(te_rel) = body[ts..].find('>') else { break };
                let te = ts + te_rel;
                let Some(tc_rel) = body[te + 1..].find("</Text>") else { break };
                let inner = &body[te + 1..te + 1 + tc_rel];
                tp = te + 1 + tc_rel + 7;
                let line = parse_dcinema_text_inner(inner);
                if !line.is_empty() {
                    lines.push(line);
                }
            }
            if !lines.is_empty() {
                sub.cues.push(Cue::new(sub.cues.len() + 1, start, end, lines.join("\n")));
            }
        }

        Ok(sub)
    }

    fn format(&self, sub: &Subtitle, fps_opt: Option<FrameRate>) -> Result<String> {
        let fps = fps_opt.or(sub.frame_rate).unwrap_or(FrameRate::FPS_24);
        let title = sub.metadata.get("title").map(String::as_str).unwrap_or("Subtitle");
        let lang = sub.metadata.get("language").map(String::as_str).unwrap_or("en");
        let mut out = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <SubtitleReel xmlns=\"http://www.smpte-ra.org/schemas/428-7/2014/DCST\">\n\
             \x20 <ContentTitleText>{}</ContentTitleText>\n\
             \x20 <Language>{lang}</Language>\n\
             \x20 <EditRate>{} {}</EditRate>\n\
             \x20 <SubtitleList>\n\
             \x20   <Font Id=\"Font1\" Color=\"FFFFFFFF\" Effect=\"border\" EffectColor=\"FF000000\" Size=\"42\">\n",
            escape_xml(title),
            fps.num,
            fps.den
        );

        for (idx, cue) in sub.cues.iter().enumerate() {
            out.push_str(&format!(
                "      <Subtitle SpotNumber=\"{}\" TimeIn=\"{}\" TimeOut=\"{}\" FadeUpTime=\"00:00:00:00\" FadeDownTime=\"00:00:00:00\">\n",
                idx + 1,
                cue.start.format_smpte(fps),
                cue.end.format_smpte(fps)
            ));
            let lines: Vec<&str> = cue.text.split('\n').collect();
            for (li, line) in lines.iter().enumerate() {
                let vpos = 8 + (lines.len() - 1 - li) * 6;
                let rt = crate::richtext::RichText::parse(line);
                let mut inner = String::new();
                for span in &rt.spans {
                    let esc = escape_xml(&span.text);
                    if span.style.italic {
                        inner.push_str(&format!("<Font Italic=\"yes\">{esc}</Font>"));
                    } else {
                        inner.push_str(&esc);
                    }
                }
                out.push_str(&format!(
                    "        <Text VAlign=\"bottom\" VPosition=\"{vpos}\">{inner}</Text>\n"
                ));
            }
            out.push_str("      </Subtitle>\n");
        }

        out.push_str("    </Font>\n  </SubtitleList>\n</SubtitleReel>\n");
        Ok(out)
    }
}

fn parse_dcinema_text_inner(inner: &str) -> String {
    let mut out = String::new();
    let mut font_italic_stack: Vec<bool> = Vec::new();
    let mut i = 0usize;
    let bytes = inner.as_bytes();
    while i < bytes.len() {
        if bytes[i] == b'<'
            && let Some(er) = inner[i..].find('>')
        {
            let tag = inner[i + 1..i + er].trim();
            let tl = tag.to_ascii_lowercase();
            if tl.starts_with("font") {
                let ital = tl.contains("italic=\"yes\"") || tl.contains("italic=\"true\"");
                font_italic_stack.push(ital);
                if ital {
                    out.push_str("<i>");
                }
            } else if tl == "/font"
                && font_italic_stack.pop().unwrap_or(false)
            {
                out.push_str("</i>");
            }
            i += er + 1;
            continue;
        }
        let ch = inner[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    while let Some(ital) = font_italic_stack.pop() {
        if ital {
            out.push_str("</i>");
        }
    }
    unescape_xml(out.trim())
}

fn parse_edit_rate(text: &str) -> Option<FrameRate> {
    let raw = extract_tag_text(text, "EditRate")?;
    let mut parts = raw.split_whitespace();
    let num: u64 = parts.next()?.parse().ok()?;
    let den: u64 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(1);
    FrameRate::new(num, den, false).ok()
}

fn extract_tag_text(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&close)? + start;
    let val = unescape_xml(xml[start..end].trim());
    if val.is_empty() { None } else { Some(val) }
}

fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let needle = format!("{name}=");
    let mut from = 0usize;
    while let Some(rel) = tag[from..].find(&needle) {
        let pos = from + rel;
        let boundary_ok = pos == 0
            || matches!(tag.as_bytes()[pos - 1], b' ' | b'\t' | b'\n' | b'\r' | b'<');
        if boundary_ok {
            let rest = tag[pos + needle.len()..].trim_start();
            let q = rest.strip_prefix('"')?;
            return Some(&q[..q.find('"')?]);
        }
        from = pos + needle.len();
    }
    None
}

fn unescape_xml(s: &str) -> String {
    s.replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

fn escape_xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
