//! Blu-ray BDN XML (`.xml` / `.bdn`) image-subtitle descriptor codec.
//!
//! Parses and writes `<BDN>` descriptors referencing PNG graphic events:
//! ```xml
//! <Event InTC="00:00:01:00" OutTC="00:00:03:00" Forced="False">
//!   <Graphic Width="400" Height="60" X="760" Y="950">sub_0001.png</Graphic>
//! </Event>
//! ```
//!
//! On parse, each cue stores the graphic filename as its text (or joined by `\n`
//! when multiple `<Graphic>` elements appear in a single event) and preserves
//! geometry/forced attributes in `cue.extra` (`bdn_graphic`, `bdn_width`,
//! `bdn_height`, `bdn_x`, `bdn_y`, `bdn_forced`).

use super::SubtitleFormat;
use crate::error::{ParseWarning, Result};
use crate::model::{Cue, Subtitle};
use crate::time::{FrameRate, Timestamp};

/// Blu-ray BDN XML (`.bdn` / `.xml`) subtitle format codec.
pub struct BdnXmlFormat;

impl SubtitleFormat for BdnXmlFormat {
    fn id(&self) -> &'static str {
        "bdn-xml"
    }

    fn name(&self) -> &'static str {
        "Blu-ray BDN XML"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["bdn"]
    }

    fn is_frame_based(&self) -> bool {
        true
    }

    fn detect(&self, text: &str) -> u8 {
        let end = text.floor_char_boundary(text.len().min(2048));
        let head = &text[..end];
        if head.contains("<BDN") && (head.contains("<Events") || head.contains("<Description")) {
            98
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
        let fps = parse_bdn_fps(text).or(fps_opt).unwrap_or(FrameRate::FPS_23_976);
        sub.frame_rate = Some(fps);

        if let Some(title) = extract_attr_value(text, "Name", "Content") {
            sub.metadata.insert("title".into(), unescape_xml(&title));
        }
        if let Some(lang) = extract_attr_value(text, "Language", "Code") {
            sub.metadata.insert("language".into(), unescape_xml(&lang));
        }
        if let Some(vf) = extract_attr_value(text, "Format", "VideoFormat") {
            sub.metadata.insert("video_format".into(), unescape_xml(&vf));
        }
        if let Some(df) = extract_attr_value(text, "Format", "DropFrame") {
            sub.metadata.insert("drop_frame".into(), df);
        }

        let mut pos = 0usize;
        while let Some(rel) = text[pos..].find("<Event ") {
            let ev_start = pos + rel;
            let Some(open_end_rel) = text[ev_start..].find('>') else {
                break;
            };
            let open_end = ev_start + open_end_rel;
            let tag = &text[ev_start..=open_end];
            let Some(close_rel) = text[open_end + 1..].find("</Event>") else {
                break;
            };
            let body = &text[open_end + 1..open_end + 1 + close_rel];
            pos = open_end + 1 + close_rel + 8;

            let Some(in_tc) = attr(tag, "InTC") else {
                continue;
            };
            let Some(out_tc) = attr(tag, "OutTC") else {
                continue;
            };
            let start = Timestamp::parse_smpte(in_tc, fps)
                .or_else(|_| Timestamp::parse_any(in_tc))
                .unwrap_or(Timestamp::ZERO);
            let end = Timestamp::parse_smpte(out_tc, fps)
                .or_else(|_| Timestamp::parse_any(out_tc))
                .unwrap_or(start + Timestamp::from_millis(2000));

            let mut graphics = Vec::new();
            let mut first_geom: Option<(&str, &str, &str, &str)> = None;
            let mut gp = 0usize;
            while let Some(gr) = body[gp..].find("<Graphic") {
                let gs = gp + gr;
                let Some(ge_rel) = body[gs..].find('>') else {
                    break;
                };
                let ge = gs + ge_rel;
                let gtag = &body[gs..=ge];
                let Some(gc_rel) = body[ge + 1..].find("</Graphic>") else {
                    break;
                };
                let file = unescape_xml(body[ge + 1..ge + 1 + gc_rel].trim());
                gp = ge + 1 + gc_rel + 10;
                if !file.is_empty() {
                    if first_geom.is_none() {
                        first_geom = Some((
                            attr(gtag, "Width").unwrap_or("0"),
                            attr(gtag, "Height").unwrap_or("0"),
                            attr(gtag, "X").unwrap_or("0"),
                            attr(gtag, "Y").unwrap_or("0"),
                        ));
                    }
                    graphics.push(file);
                }
            }

            let cue_text = graphics.join("\n");
            let mut cue = Cue::new(sub.cues.len() + 1, start, end, cue_text);
            if let Some(first) = graphics.first() {
                cue.extra.insert("bdn_graphic".into(), first.clone());
            }
            if let Some((w, h, x, y)) = first_geom {
                cue.extra.insert("bdn_width".into(), w.to_string());
                cue.extra.insert("bdn_height".into(), h.to_string());
                cue.extra.insert("bdn_x".into(), x.to_string());
                cue.extra.insert("bdn_y".into(), y.to_string());
            }
            if let Some(forced) = attr(tag, "Forced") {
                cue.extra.insert("bdn_forced".into(), forced.to_string());
            }
            sub.cues.push(cue);
        }

        Ok(sub)
    }

    fn format(&self, sub: &Subtitle, fps_opt: Option<FrameRate>) -> Result<String> {
        let fps = fps_opt.or(sub.frame_rate).unwrap_or(FrameRate::FPS_23_976);
        let title = sub
            .metadata
            .get("title")
            .map(String::as_str)
            .unwrap_or("Subtitle");
        let lang = sub
            .metadata
            .get("language")
            .map(String::as_str)
            .unwrap_or("eng");
        let video_format = sub
            .metadata
            .get("video_format")
            .map(String::as_str)
            .unwrap_or("1080p");
        let fps_str = format_bdn_fps(fps);
        let drop_frame = if fps.drop_frame { "True" } else { "False" };

        let first_tc = sub
            .cues
            .first()
            .map(|c| c.start.format_smpte(fps))
            .unwrap_or_else(|| "00:00:00:00".into());
        let last_tc = sub
            .cues
            .last()
            .map(|c| c.end.format_smpte(fps))
            .unwrap_or_else(|| "00:00:00:00".into());

        let mut out = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <BDN Version=\"0.93\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" xsi:noNamespaceSchemaLocation=\"BD-03-006-0093b BDN File Format.xsd\">\n\
             \x20 <Description>\n\
             \x20   <Name Title=\"{}\" Content=\"{}\"/>\n\
             \x20   <Language Code=\"{}\"/>\n\
             \x20   <Format VideoFormat=\"{}\" FrameRate=\"{fps_str}\" DropFrame=\"{drop_frame}\"/>\n\
             \x20   <Events Type=\"Graphic\" FirstEventInTC=\"{first_tc}\" LastEventOutTC=\"{last_tc}\" NumberofEvents=\"{}\"/>\n\
             \x20 </Description>\n\
             \x20 <Events>\n",
            escape_xml(title),
            escape_xml(title),
            escape_xml(lang),
            escape_xml(video_format),
            sub.cues.len()
        );

        for (i, cue) in sub.cues.iter().enumerate() {
            let forced = cue
                .extra
                .get("bdn_forced")
                .map(String::as_str)
                .unwrap_or("False");
            let width = cue.extra.get("bdn_width").map(String::as_str).unwrap_or("0");
            let height = cue
                .extra
                .get("bdn_height")
                .map(String::as_str)
                .unwrap_or("0");
            let x = cue.extra.get("bdn_x").map(String::as_str).unwrap_or("0");
            let y = cue.extra.get("bdn_y").map(String::as_str).unwrap_or("0");
            let fallback = format!("sub_{:04}.png", i + 1);
            let graphic = if let Some(g) = cue.extra.get("bdn_graphic") {
                g.as_str()
            } else if cue.text.trim().ends_with(".png") {
                cue.text.trim()
            } else {
                fallback.as_str()
            };

            out.push_str(&format!(
                "    <Event InTC=\"{}\" OutTC=\"{}\" Forced=\"{}\">\n\
                 \x20     <Graphic Width=\"{width}\" Height=\"{height}\" X=\"{x}\" Y=\"{y}\">{}</Graphic>\n\
                 \x20   </Event>\n",
                cue.start.format_smpte(fps),
                cue.end.format_smpte(fps),
                escape_xml(forced),
                escape_xml(graphic)
            ));
        }

        out.push_str("  </Events>\n</BDN>\n");
        Ok(out)
    }
}

fn parse_bdn_fps(text: &str) -> Option<FrameRate> {
    let fps_s = extract_attr_value(text, "Format", "FrameRate")?;
    let df = extract_attr_value(text, "Format", "DropFrame")
        .is_some_and(|v| v.eq_ignore_ascii_case("true"));
    match fps_s.trim() {
        "23.976" => Some(FrameRate::FPS_23_976),
        "24" => Some(FrameRate::FPS_24),
        "25" => Some(FrameRate::FPS_25),
        "29.97" => Some(if df {
            FrameRate::FPS_29_97_DF
        } else {
            FrameRate::FPS_29_97_NDF
        }),
        "30" => Some(FrameRate::FPS_30),
        "50" => Some(FrameRate::FPS_50),
        "59.94" => Some(if df {
            FrameRate::FPS_59_94_DF
        } else {
            FrameRate::FPS_59_94_NDF
        }),
        "60" => Some(FrameRate::FPS_60),
        other => other.parse::<f64>().ok().and_then(|v| {
            let n = (v * 1000.0).round() as u64;
            FrameRate::new(n, 1000, df).ok()
        }),
    }
}

fn format_bdn_fps(fps: FrameRate) -> String {
    let v = fps.num as f64 / fps.den as f64;
    if (v - 23.976).abs() < 0.01 {
        "23.976".into()
    } else if (v - 29.97).abs() < 0.01 {
        "29.97".into()
    } else if (v - 59.94).abs() < 0.01 {
        "59.94".into()
    } else {
        format!("{}", v.round() as u64)
    }
}

fn extract_attr_value(xml: &str, element: &str, attr_name: &str) -> Option<String> {
    let open = format!("<{element} ");
    let start = xml.find(&open)?;
    let end = xml[start..].find('>')? + start;
    attr(&xml[start..=end], attr_name).map(str::to_string)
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
