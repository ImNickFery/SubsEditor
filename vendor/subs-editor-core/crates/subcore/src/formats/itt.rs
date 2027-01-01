//! Apple iTunes Timed Text (`.itt`) subtitle format — broadcast / Apple TV+ profile of
//! TTML with SMPTE frame-based timecodes (`HH:MM:SS:FF`), `xmlns:itt`, top/bottom layout
//! regions, and inline `italic`/`bold` spans.

use crate::error::{ParseWarning, Result};
use crate::formats::SubtitleFormat;
use crate::model::{Cue, Subtitle};
use crate::time::{FrameRate, Timestamp};

/// Apple iTunes Timed Text (`.itt`) codec.
pub struct ItunesTimedTextFormat;

impl SubtitleFormat for ItunesTimedTextFormat {
    fn id(&self) -> &'static str {
        "itt"
    }

    fn name(&self) -> &'static str {
        "iTunes Timed Text (iTT)"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["itt"]
    }

    fn is_frame_based(&self) -> bool {
        true
    }

    fn detect(&self, text: &str) -> u8 {
        let end = text.floor_char_boundary(text.len().min(2048));
        let head = &text[..end];
        if head.contains("xmlns:itt=") {
            return 99;
        }
        if head.contains("<tt")
            && head.contains("http://www.w3.org/ns/ttml")
            && head.contains("ttp:timeBase=\"smpte\"")
            && head.contains("ttp:frameRate=")
        {
            return 99;
        }
        0
    }

    fn parse(
        &self,
        text: &str,
        fps: Option<FrameRate>,
        _warnings: &mut Vec<ParseWarning>,
    ) -> Result<Subtitle> {
        let mut sub = Subtitle::new();

        // Extract header metadata (`xml:lang`, `ttp:frameRate`, `ttp:frameRateMultiplier`, `ttp:dropMode`).
        let tt_open = extract_tag_attrs(text, "tt").unwrap_or_default();
        if let Some(lang) = extract_xml_attr(&tt_open, "xml:lang") {
            sub.metadata.insert("language".into(), lang);
        }
        let header_fps = parse_itt_frame_rate(&tt_open);
        let rate = fps.or(header_fps).unwrap_or(FrameRate::FPS_23_976);

        // Scan `<p ...>...</p>` elements.
        let mut rest = text;
        while let Some(p_start) = find_open_p_tag(rest) {
            let after_lt = &rest[p_start..];
            let Some(gt_rel) = after_lt.find('>') else {
                break;
            };
            let open_tag = &after_lt[..gt_rel + 1];
            let body_start = &after_lt[gt_rel + 1..];
            let Some(close_rel) = body_start.find("</p>") else {
                break;
            };
            let inner = &body_start[..close_rel];
            rest = &body_start[close_rel + 4..];

            let Some(begin_s) = extract_xml_attr(open_tag, "begin") else {
                continue;
            };
            let Some(end_s) = extract_xml_attr(open_tag, "end") else {
                continue;
            };
            let Some(start) = parse_itt_time(&begin_s, rate) else {
                continue;
            };
            let Some(end) = parse_itt_time(&end_s, rate) else {
                continue;
            };

            let mut cue_text = convert_itt_inner_to_text(inner);
            if let Some(region) = extract_xml_attr(open_tag, "region")
                && region.eq_ignore_ascii_case("top")
                && !cue_text.starts_with("{\\an8}")
            {
                cue_text = format!("{{\\an8}}{cue_text}");
            }
            if !cue_text.trim().is_empty() {
                sub.cues.push(Cue::new(sub.cues.len() + 1, start, end, cue_text));
            }
        }

        sub.source_format = Some(self.id().to_string());
        Ok(sub)
    }

    fn format(&self, sub: &Subtitle, fps: Option<FrameRate>) -> Result<String> {
        let rate = fps.unwrap_or(FrameRate::FPS_23_976);
        let lang = sub
            .metadata
            .get("language")
            .map(String::as_str)
            .unwrap_or("en-US");
        let (fr_num, mult, drop_mode) = itt_rate_attrs(rate);

        let mut out = String::new();
        out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
        out.push_str(&format!(
            "<tt xml:lang=\"{lang}\" xmlns=\"http://www.w3.org/ns/ttml\" \
             xmlns:tts=\"http://www.w3.org/ns/ttml#styling\" \
             xmlns:ttp=\"http://www.w3.org/ns/ttml#parameter\" \
             xmlns:itt=\"http://www.w3.org/ns/ttml#styling\" \
             ttp:timeBase=\"smpte\" ttp:frameRate=\"{fr_num}\" \
             ttp:frameRateMultiplier=\"{mult}\" ttp:dropMode=\"{drop_mode}\">\n"
        ));
        out.push_str("  <head>\n");
        out.push_str("    <styling>\n");
        out.push_str("      <style xml:id=\"normal\" tts:fontFamily=\"sansSerif\" tts:fontSize=\"100%\" tts:color=\"white\"/>\n");
        out.push_str("    </styling>\n");
        out.push_str("    <layout>\n");
        out.push_str("      <region xml:id=\"bottom\" tts:origin=\"0% 85%\" tts:extent=\"100% 15%\" tts:textAlign=\"center\" tts:displayAlign=\"after\"/>\n");
        out.push_str("      <region xml:id=\"top\" tts:origin=\"0% 0%\" tts:extent=\"100% 15%\" tts:textAlign=\"center\" tts:displayAlign=\"before\"/>\n");
        out.push_str("    </layout>\n");
        out.push_str("  </head>\n");
        out.push_str("  <body style=\"normal\" region=\"bottom\">\n");
        out.push_str("    <div>\n");

        for cue in &sub.cues {
            let begin = format_itt_smpte(cue.start, rate);
            let end = format_itt_smpte(cue.end, rate);
            let (region_attr, clean) = if let Some(stripped) = cue.text.strip_prefix("{\\an8}") {
                (" region=\"top\"", stripped)
            } else {
                ("", cue.text.as_str())
            };
            let xml_body = convert_text_to_itt_inner(clean);
            out.push_str(&format!(
                "      <p begin=\"{begin}\" end=\"{end}\"{region_attr}>{xml_body}</p>\n"
            ));
        }

        out.push_str("    </div>\n");
        out.push_str("  </body>\n");
        out.push_str("</tt>\n");
        Ok(out)
    }
}

fn itt_rate_attrs(rate: FrameRate) -> (u64, &'static str, &'static str) {
    if rate.den == 1001 {
        let nominal = (rate.num + 500) / 1000;
        let drop = if rate.drop_frame {
            "dropNTSC"
        } else {
            "nonDrop"
        };
        (nominal, "999 1000", drop)
    } else {
        (rate.nominal_int().max(1), "1 1", "nonDrop")
    }
}

fn parse_itt_frame_rate(tt_tag: &str) -> Option<FrameRate> {
    let fr: u64 = extract_xml_attr(tt_tag, "ttp:frameRate")?.parse().ok()?;
    let mult = extract_xml_attr(tt_tag, "ttp:frameRateMultiplier");
    let drop = extract_xml_attr(tt_tag, "ttp:dropMode")
        .is_some_and(|d| d.eq_ignore_ascii_case("dropNTSC"));

    let is_ntsc_1001 = mult
        .as_deref()
        .is_some_and(|m| m.contains("1001") || m.trim() == "999 1000");

    if is_ntsc_1001 {
        FrameRate::new(fr * 1000, 1001, drop).ok()
    } else {
        FrameRate::new(fr, 1, drop).ok()
    }
}

fn parse_itt_time(s: &str, rate: FrameRate) -> Option<Timestamp> {
    let t = s.trim();
    let parts: Vec<&str> = t.split([':', ';']).collect();
    if parts.len() == 4 {
        let h: i64 = parts[0].parse().ok()?;
        let m: i64 = parts[1].parse().ok()?;
        let sec: i64 = parts[2].parse().ok()?;
        let f: i64 = parts[3].parse().ok()?;
        let base_us = (h * 3600 + m * 60 + sec) * 1_000_000;
        let frame_us = Timestamp::from_frame(f, rate).as_micros();
        return Some(Timestamp::from_micros(base_us + frame_us));
    }
    Timestamp::parse_any(t).ok()
}

fn format_itt_smpte(ts: Timestamp, rate: FrameRate) -> String {
    ts.format_smpte(rate).replace(';', ":")
}

fn extract_tag_attrs(xml: &str, tag: &str) -> Option<String> {
    let needle = format!("<{tag}");
    let idx = xml.find(&needle)?;
    let rest = &xml[idx..];
    let end = rest.find('>')?;
    Some(rest[..=end].to_string())
}

fn find_open_p_tag(xml: &str) -> Option<usize> {
    let mut off = 0usize;
    while let Some(rel) = xml[off..].find("<p") {
        let idx = off + rel;
        let next = xml.as_bytes().get(idx + 2).copied();
        if matches!(next, Some(b' ' | b'\t' | b'\r' | b'\n' | b'>')) {
            return Some(idx);
        }
        off = idx + 2;
    }
    None
}

fn extract_xml_attr(tag: &str, attr: &str) -> Option<String> {
    let needle = format!("{attr}=");
    let idx = tag.find(&needle)?;
    let rest = tag[idx + needle.len()..].trim_start();
    let quote = rest.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let inner = &rest[1..];
    let end = inner.find(quote)?;
    Some(inner[..end].to_string())
}

fn convert_itt_inner_to_text(inner: &str) -> String {
    let mut out = String::with_capacity(inner.len());
    let mut rest = inner;
    let mut span_stack: Vec<Option<&'static str>> = Vec::new();

    while let Some(lt) = rest.find('<') {
        out.push_str(&unescape_xml(&rest[..lt]));
        let after = &rest[lt..];
        let Some(gt) = after.find('>') else {
            out.push_str(&unescape_xml(after));
            rest = "";
            break;
        };
        let tag = &after[1..gt];
        let trimmed = tag.trim();
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("br") {
            out.push('\n');
        } else if lower.starts_with("span") {
            if lower.contains("fontstyle=\"italic\"") || lower.contains("fontstyle='italic'") {
                out.push_str("<i>");
                span_stack.push(Some("</i>"));
            } else if lower.contains("fontweight=\"bold\"") || lower.contains("fontweight='bold'") {
                out.push_str("<b>");
                span_stack.push(Some("</b>"));
            } else {
                span_stack.push(None);
            }
        } else if lower == "/span"
            && let Some(Some(close)) = span_stack.pop()
        {
            out.push_str(close);
        }
        rest = &after[gt + 1..];
    }
    out.push_str(&unescape_xml(rest));
    out.trim().to_string()
}

fn convert_text_to_itt_inner(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let mut rest = text;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix("<i>").or_else(|| rest.strip_prefix("<I>")) {
            out.push_str("<span tts:fontStyle=\"italic\">");
            rest = after;
        } else if let Some(after) = rest.strip_prefix("</i>").or_else(|| rest.strip_prefix("</I>")) {
            out.push_str("</span>");
            rest = after;
        } else if let Some(after) = rest.strip_prefix("<b>").or_else(|| rest.strip_prefix("<B>")) {
            out.push_str("<span tts:fontWeight=\"bold\">");
            rest = after;
        } else if let Some(after) = rest.strip_prefix("</b>").or_else(|| rest.strip_prefix("</B>")) {
            out.push_str("</span>");
            rest = after;
        } else if let Some(after) = rest.strip_prefix('\n') {
            out.push_str("<br/>");
            rest = after;
        } else {
            let ch = rest.chars().next().unwrap_or('\0');
            match ch {
                '&' => out.push_str("&amp;"),
                '<' => out.push_str("&lt;"),
                '>' => out.push_str("&gt;"),
                _ => out.push(ch),
            }
            rest = &rest[ch.len_utf8()..];
        }
    }
    out
}

fn unescape_xml(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}
