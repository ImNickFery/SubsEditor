//! EBU-TT-D / IMSC 1.1 broadcast streaming Timed Text XML codec (`.ebuttd`, `.imsc`).
//!
//! Emits spec-compliant `ttp:timeBase="media"`, `<layout>` top/bottom regions,
//! `<styling>` definitions, and automatic `tts:direction="rtl"` for Persian/Arabic cues.

use super::SubtitleFormat;
use crate::error::{ParseWarning, Result};
use crate::model::Subtitle;
use crate::time::FrameRate;

/// EBU-TT-D / IMSC 1.1 streaming TTML codec.
pub struct EbuTtDFormat;

impl SubtitleFormat for EbuTtDFormat {
    fn id(&self) -> &'static str {
        "ebu-tt-d"
    }

    fn name(&self) -> &'static str {
        "EBU-TT-D / IMSC 1.1"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["ebuttd", "imsc"]
    }

    fn detect(&self, text: &str) -> u8 {
        let end = text.floor_char_boundary(text.len().min(2048));
        let head = &text[..end];
        if head.contains("ebuttm")
            || head.contains("ebutts")
            || head.contains("imsc")
            || head.contains("ttp:timeBase=\"media\"")
        {
            99
        } else {
            0
        }
    }

    fn parse(
        &self,
        text: &str,
        fps: Option<FrameRate>,
        warnings: &mut Vec<ParseWarning>,
    ) -> Result<Subtitle> {
        // Delegate XML cue parsing to our battle-tested TTML scanner.
        super::ttml::TtmlFormat.parse(text, fps, warnings)
    }

    fn format(&self, sub: &Subtitle, _fps: Option<FrameRate>) -> Result<String> {
        let sample: String = sub
            .cues
            .iter()
            .take(20)
            .map(|c| c.plain_text())
            .collect::<Vec<_>>()
            .join("\n");
        let script = crate::rtl::detect_script(&sample);
        let dir = if script.is_rtl() { "rtl" } else { "ltr" };
        let lang = sub
            .metadata
            .get("language")
            .map(String::as_str)
            .unwrap_or(script.lang_hint());

        let mut out = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <tt xmlns=\"http://www.w3.org/ns/ttml\"\n\
             \x20   xmlns:ttp=\"http://www.w3.org/ns/ttml#parameter\"\n\
             \x20   xmlns:tts=\"http://www.w3.org/ns/ttml#styling\"\n\
             \x20   xmlns:ittp=\"http://www.w3.org/ns/ttml/profile/imsc1#parameter\"\n\
             \x20   xmlns:ebutts=\"urn:ebu:tt:style\"\n\
             \x20   ttp:timeBase=\"media\"\n\
             \x20   xml:lang=\"{lang}\">\n\
             \x20 <head>\n\
             \x20   <styling>\n\
             \x20     <style xml:id=\"sDefault\" tts:fontFamily=\"proportionalSansSerif\" tts:fontSize=\"100%\" tts:color=\"#FFFFFFFF\" tts:backgroundColor=\"#000000C0\" tts:textAlign=\"center\" tts:direction=\"{dir}\" ebutts:linePadding=\"0.5c\"/>\n\
             \x20     <style xml:id=\"sItalic\" tts:fontStyle=\"italic\"/>\n\
             \x20     <style xml:id=\"sBold\" tts:fontWeight=\"bold\"/>\n\
             \x20   </styling>\n\
             \x20   <layout>\n\
             \x20     <region xml:id=\"bottom\" tts:origin=\"10% 10%\" tts:extent=\"80% 80%\" tts:displayAlign=\"after\"/>\n\
             \x20     <region xml:id=\"top\" tts:origin=\"10% 10%\" tts:extent=\"80% 80%\" tts:displayAlign=\"before\"/>\n\
             \x20   </layout>\n\
             \x20 </head>\n\
             \x20 <body region=\"bottom\">\n\
             \x20   <div style=\"sDefault\">\n"
        );

        for (idx, cue) in sub.cues.iter().enumerate() {
            let begin = cue.start.format_vtt();
            let end = cue.end.format_vtt();
            let rt = crate::richtext::RichText::parse(&cue.text);
            let region_attr = if matches!(rt.alignment, Some(7..=9)) {
                " region=\"top\""
            } else {
                ""
            };
            let mut inner = String::new();
            for span in &rt.spans {
                let esc = escape_xml(&span.text).replace('\n', "<br/>");
                if span.style.italic {
                    inner.push_str(&format!("<span style=\"sItalic\" tts:fontStyle=\"italic\">{esc}</span>"));
                } else if span.style.bold {
                    inner.push_str(&format!("<span style=\"sBold\" tts:fontWeight=\"bold\">{esc}</span>"));
                } else {
                    inner.push_str(&esc);
                }
            }
            out.push_str(&format!(
                "      <p xml:id=\"sub{}\" begin=\"{begin}\" end=\"{end}\"{region_attr}>{inner}</p>\n",
                idx + 1
            ));
        }

        out.push_str("    </div>\n  </body>\n</tt>\n");
        Ok(out)
    }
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
