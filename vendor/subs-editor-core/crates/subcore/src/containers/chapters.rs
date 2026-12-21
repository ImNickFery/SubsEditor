//! Video chapter parser & exporter (OGM/MKV simple chapters, Matroska XML, YouTube chapters).

use crate::model::{Cue, Subtitle};
use crate::time::Timestamp;

/// A single media chapter marker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chapter {
    /// Chapter start timestamp.
    pub start: Timestamp,
    /// Chapter title.
    pub title: String,
}

/// Parses OGM simple chapters (`CHAPTER01=00:00:00.000` / `CHAPTER01NAME=Intro`),
/// Matroska XML chapters (`<ChapterAtom>`), or YouTube description chapters (`0:00 Intro`).
pub fn parse_chapters(text: &str) -> Vec<Chapter> {
    if text.contains("<ChapterAtom>") {
        return parse_mkv_xml_chapters(text);
    }
    if text.contains("CHAPTER") && text.contains("NAME=") {
        return parse_ogm_chapters(text);
    }
    parse_youtube_chapters(text)
}

/// Formats chapters as OGM/MKV simple chapter text.
pub fn format_ogm_chapters(chapters: &[Chapter]) -> String {
    let mut out = String::new();
    for (i, ch) in chapters.iter().enumerate() {
        let idx = i + 1;
        out.push_str(&format!(
            "CHAPTER{idx:02}={}\nCHAPTER{idx:02}NAME={}\n",
            ch.start.format_vtt(),
            ch.title
        ));
    }
    out
}

/// Formats chapters as YouTube description timestamp lines (`00:00 Intro`).
pub fn format_youtube_chapters(chapters: &[Chapter]) -> String {
    let mut out = String::new();
    for ch in chapters {
        let (_, h, m, s, _) = ch.start.to_hms_ms();
        if h > 0 {
            out.push_str(&format!("{h}:{m:02}:{s:02} {}\n", ch.title));
        } else {
            out.push_str(&format!("{m:02}:{s:02} {}\n", ch.title));
        }
    }
    out
}

/// Converts chapters into a [`Subtitle`] document for editing/export.
pub fn chapters_to_subtitle(chapters: &[Chapter]) -> Subtitle {
    let mut sub = Subtitle::new();
    for (i, ch) in chapters.iter().enumerate() {
        let end = chapters
            .get(i + 1)
            .map(|n| n.start)
            .filter(|&e| e > ch.start)
            .unwrap_or(ch.start + Timestamp::from_millis(5000));
        sub.cues.push(Cue::new(i + 1, ch.start, end, ch.title.clone()));
    }
    sub
}

fn parse_ogm_chapters(text: &str) -> Vec<Chapter> {
    let mut times: std::collections::BTreeMap<String, Timestamp> = Default::default();
    let mut names: std::collections::BTreeMap<String, String> = Default::default();

    for line in text.lines() {
        let t = line.trim();
        if let Some((k, v)) = t.split_once('=') {
            let key = k.trim().to_ascii_uppercase();
            if let Some(id) = key.strip_prefix("CHAPTER").and_then(|r| r.strip_suffix("NAME")) {
                names.insert(id.to_string(), v.trim().to_string());
            } else if let Some(id) = key.strip_prefix("CHAPTER")
                && let Ok(ts) = Timestamp::parse_any(v.trim())
            {
                times.insert(id.to_string(), ts);
            }
        }
    }

    times
        .into_iter()
        .map(|(id, start)| Chapter {
            start,
            title: names.remove(&id).unwrap_or_else(|| format!("Chapter {id}")),
        })
        .collect()
}

fn parse_mkv_xml_chapters(text: &str) -> Vec<Chapter> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while let Some(rel) = text[pos..].find("<ChapterAtom>") {
        let start = pos + rel;
        let Some(end_rel) = text[start..].find("</ChapterAtom>") else { break };
        let block = &text[start..start + end_rel];
        pos = start + end_rel + 14;

        let ts = extract_tag_inner(block, "ChapterTimeStart")
            .and_then(|s| Timestamp::parse_any(s).ok());
        let title = extract_tag_inner(block, "ChapterString").unwrap_or_default();
        if let Some(t) = ts {
            out.push(Chapter {
                start: t,
                title: title.to_string(),
            });
        }
    }
    out
}

fn parse_youtube_chapters(text: &str) -> Vec<Chapter> {
    let mut out = Vec::new();
    for line in text.lines() {
        let t = line.trim().trim_start_matches(['-', '*', '•']).trim();
        if let Some((ts_tok, rest)) = t.split_once(char::is_whitespace)
            && ts_tok.contains(':')
            && let Ok(start) = Timestamp::parse_any(ts_tok.trim_matches(['[', ']', '(', ')']))
        {
            let title = rest.trim().trim_start_matches(['-', '–', '—', ':']).trim();
            if !title.is_empty() {
                out.push(Chapter {
                    start,
                    title: title.to_string(),
                });
            }
        }
    }
    out
}

fn extract_tag_inner<'a>(xml: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let s = xml.find(&open)? + open.len();
    let e = s + xml[s..].find(&close)?;
    Some(xml[s..e].trim())
}
