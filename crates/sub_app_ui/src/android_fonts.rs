//! Universal world-script system font fallback loader for Android (`fontique 0.12`).
//!
//! Works around an upstream gap in `fontique-0.12.0/src/backend/android.rs`:
//! 1. `fontique 0.12` discards every `<font>` entry in `/system/etc/fonts.xml` that lacks a
//!    `postScriptName` attribute — which drops nearly every non-Latin `.ttf` script font on
//!    Android (`NotoSansHebrew`, `NotoSansDevanagari`, `NotoSansThai`, `NotoSansBengali`,
//!    `NotoSansTamil`, `NotoSansTelugu`, `NotoSansArmenian`, `NotoSansGeorgian`, `NotoSansKhmer`,
//!    `NotoSansMyanmar`, `NotoSansLao`, `NotoSansEthiopic`, `NotoSansTibetan`, etc.).
//! 2. `fontique 0.12` does not read Android 15+ `/system/etc/font_fallback.xml`.
//! 3. `fontique 0.12` does not map `lang="ja"` (`Hira`/`Kana`/`Hani`), `lang="ko"` (`Hang`/`Hani`),
//!    or `lang="zh-Hans"` (`Hani`) into default script fallbacks cleanly.
//!
//! This module parses Android's live `font_fallback.xml` + `fonts.xml` (handling variable-font
//! `<axis/>` children and `.ttc` `index` sub-faces), maps every file directly onto the already-
//! scanned `fontique::Collection` `FamilyId`s (zero APK bloat, zero duplicate font loading), and
//! adds a comprehensive OEM family-name safety net covering 35+ world scripts, symbols, and emoji.

#![cfg_attr(not(target_os = "android"), allow(dead_code))]

/// Parsed `<font ...>FileName.ttf</font>` entry from Android `fonts.xml` / `font_fallback.xml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XmlFontEntry {
    /// Trimmed font filename (e.g. `"NotoSansHebrew-Regular.ttf"` or `"NotoSansCJK-Regular.ttc"`).
    pub file: String,
    /// Optional TTC face index (`index="2"`).
    pub index: Option<u32>,
    /// Numeric CSS weight (default `400`).
    pub weight: u16,
    /// `true` if `style="italic"`.
    pub is_italic: bool,
    /// Optional `fallbackFor` override on this individual `<font>` tag.
    pub fallback_for: Option<String>,
    /// Optional `postScriptName` attribute.
    pub postscript_name: Option<String>,
}

/// Parsed `<family ...>` fallback block from Android `fonts.xml` / `font_fallback.xml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XmlFallbackFamily {
    /// BCP-47 / `und-<Script>` language tags (comma or space separated in `lang="..."`).
    pub langs: Vec<String>,
    /// Optional `fallbackFor` attribute on `<family>`.
    pub fallback_for: Option<String>,
    /// Child `<font>` entries in declaration order.
    pub fonts: Vec<XmlFontEntry>,
}

/// Extracts an XML attribute value (supports `"..."` and `'...'`) from a tag attribute slice.
fn xml_attr<'a>(attrs: &'a str, key: &str) -> Option<&'a str> {
    let bytes = attrs.as_bytes();
    let kbytes = key.as_bytes();
    let mut i = 0;
    while i + kbytes.len() < bytes.len() {
        let boundary_ok = i == 0
            || bytes[i - 1].is_ascii_whitespace()
            || bytes[i - 1] == b':';
        if boundary_ok && attrs[i..].starts_with(key) {
            let mut j = i + kbytes.len();
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'=' {
                j += 1;
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < bytes.len() && (bytes[j] == b'"' || bytes[j] == b'\'') {
                    let quote = bytes[j];
                    let start = j + 1;
                    if let Some(rel_end) = attrs[start..].find(quote as char) {
                        return Some(&attrs[start..start + rel_end]);
                    }
                }
            }
        }
        i += 1;
    }
    None
}

/// Strips `<!-- ... -->` XML comments so commented-out fonts are never registered.
fn strip_xml_comments(xml: &str) -> String {
    let mut out = String::with_capacity(xml.len());
    let mut rest = xml;
    while let Some(start) = rest.find("<!--") {
        out.push_str(&rest[..start]);
        if let Some(end) = rest[start + 4..].find("-->") {
            rest = &rest[start + 4 + end + 3..];
        } else {
            return out;
        }
    }
    out.push_str(rest);
    out
}

/// Parses `<family>` fallback blocks from Android `fonts.xml` (API 21–34) or
/// `font_fallback.xml` (API 35+), safely ignoring variable-font `<axis .../>` child tags.
pub fn parse_android_font_xml(xml: &str) -> Vec<XmlFallbackFamily> {
    let clean = strip_xml_comments(xml);
    let mut families = Vec::new();
    let mut pos = 0usize;

    while let Some(rel_open) = clean[pos..].find("<family") {
        let open_start = pos + rel_open;
        let after_kw = open_start + "<family".len();
        let Some(next_ch) = clean.as_bytes().get(after_kw).copied() else {
            break;
        };
        if !next_ch.is_ascii_whitespace() && next_ch != b'>' && next_ch != b'/' {
            pos = after_kw;
            continue;
        }
        let Some(rel_gt) = clean[after_kw..].find('>') else {
            break;
        };
        let attrs = &clean[after_kw..after_kw + rel_gt];
        let self_closing = attrs.trim_end().ends_with('/');
        let body_start = after_kw + rel_gt + 1;
        if self_closing {
            pos = body_start;
            continue;
        }
        let Some(rel_close) = clean[body_start..].find("</family>") else {
            break;
        };
        let body = &clean[body_start..body_start + rel_close];
        pos = body_start + rel_close + "</family>".len();

        // Skip named generic families (`<family name="sans-serif">`) unless they also carry `lang`.
        let has_name = xml_attr(attrs, "name").is_some_and(|n| !n.trim().is_empty());
        let langs: Vec<String> = xml_attr(attrs, "lang")
            .map(|l| {
                l.split(|c: char| c == ',' || c.is_ascii_whitespace())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string)
                    .collect()
            })
            .unwrap_or_default();
        if has_name && langs.is_empty() {
            continue;
        }
        let fam_fallback_for = xml_attr(attrs, "fallbackFor")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);

        let mut fonts = Vec::new();
        let mut fpos = 0usize;
        while let Some(frel) = body[fpos..].find("<font") {
            let fstart = fpos + frel;
            let fafter = fstart + "<font".len();
            let Some(fnext) = body.as_bytes().get(fafter).copied() else {
                break;
            };
            if !fnext.is_ascii_whitespace() && fnext != b'>' && fnext != b'/' {
                fpos = fafter;
                continue;
            }
            let Some(fgt) = body[fafter..].find('>') else {
                break;
            };
            let fattrs = &body[fafter..fafter + fgt];
            let fbody_start = fafter + fgt + 1;
            if fattrs.trim_end().ends_with('/') {
                fpos = fbody_start;
                continue;
            }
            let Some(fclose) = body[fbody_start..].find("</font>") else {
                break;
            };
            let fbody = &body[fbody_start..fbody_start + fclose];
            fpos = fbody_start + fclose + "</font>".len();

            // Variable fonts embed `<axis tag="wght" .../>` inside `<font>...</font>`;
            // the font filename is always the text node before the first child `<`.
            let file_text = fbody.split('<').next().unwrap_or("").trim();
            if file_text.is_empty() {
                continue;
            }
            let index = xml_attr(fattrs, "index").and_then(|v| v.trim().parse::<u32>().ok());
            let weight = xml_attr(fattrs, "weight")
                .and_then(|v| v.trim().parse::<u16>().ok())
                .unwrap_or(400);
            let is_italic = xml_attr(fattrs, "style")
                .is_some_and(|s| s.trim().eq_ignore_ascii_case("italic"));
            let fallback_for = xml_attr(fattrs, "fallbackFor")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .or_else(|| fam_fallback_for.clone());
            let postscript_name = xml_attr(fattrs, "postScriptName")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string);

            fonts.push(XmlFontEntry {
                file: file_text.to_string(),
                index,
                weight,
                is_italic,
                fallback_for,
                postscript_name,
            });
        }

        if !fonts.is_empty() {
            families.push(XmlFallbackFamily {
                langs,
                fallback_for: fam_fallback_for,
                fonts,
            });
        }
    }

    families
}

/// Normalizes a 4-letter ISO 15924 script subtag to canonical `[A, b, c, d]` bytes.
fn parse_iso_script_4(s: &str) -> Option<[u8; 4]> {
    let b = s.as_bytes();
    if b.len() == 4 && b.iter().all(u8::is_ascii_alphabetic) {
        Some([
            b[0].to_ascii_uppercase(),
            b[1].to_ascii_lowercase(),
            b[2].to_ascii_lowercase(),
            b[3].to_ascii_lowercase(),
        ])
    } else {
        None
    }
}

/// Target `(ISO-15924 script bytes, optional canonical locale)` slot in `fontique`'s fallback table.
pub type FallbackSlot = ([u8; 4], Option<&'static str>);

fn push_unique_slot(out: &mut Vec<FallbackSlot>, slot: FallbackSlot) {
    if !out.contains(&slot) {
        out.push(slot);
    }
}

/// Expands a BCP-47 or `und-<Script>` Android `lang` attribute value into all `fontique`
/// `(Script, Option<locale>)` fallback keys it should populate.
pub fn lang_tag_to_fallback_slots(raw_tag: &str) -> Vec<FallbackSlot> {
    let mut out = Vec::new();
    let tag = raw_tag.trim();
    if tag.is_empty() {
        return out;
    }
    let parts: Vec<&str> = tag.split(['-', '_']).filter(|p| !p.is_empty()).collect();
    if parts.is_empty() {
        return out;
    }
    let lang = parts[0].to_ascii_lowercase();

    // Check any explicit 4-letter script subtag (e.g. `und-Hebr`, `zh-Hans`, `sr-Cyrl`, `pa-Guru`)
    let mut explicit_script: Option<[u8; 4]> = None;
    for p in parts.iter().skip(1) {
        if let Some(sc) = parse_iso_script_4(p) {
            explicit_script = Some(sc);
            break;
        }
    }

    if let Some(sc) = explicit_script {
        match &sc {
            b"Jpan" => {
                push_unique_slot(&mut out, (*b"Hira", None));
                push_unique_slot(&mut out, (*b"Kana", None));
                push_unique_slot(&mut out, (*b"Hani", Some("ja")));
                push_unique_slot(&mut out, (*b"Hani", None));
            }
            b"Kore" => {
                push_unique_slot(&mut out, (*b"Hang", None));
                push_unique_slot(&mut out, (*b"Hani", Some("ko")));
                push_unique_slot(&mut out, (*b"Hani", None));
            }
            b"Hans" => {
                push_unique_slot(&mut out, (*b"Hans", None));
                push_unique_slot(&mut out, (*b"Hani", Some("zh-CN")));
                push_unique_slot(&mut out, (*b"Hani", None));
            }
            b"Hant" => {
                push_unique_slot(&mut out, (*b"Hant", None));
                let has_hk = parts.iter().any(|p| p.eq_ignore_ascii_case("hk"));
                if has_hk {
                    push_unique_slot(&mut out, (*b"Hani", Some("zh-HK")));
                } else {
                    push_unique_slot(&mut out, (*b"Hani", Some("zh-TW")));
                }
                push_unique_slot(&mut out, (*b"Hani", None));
                push_unique_slot(&mut out, (*b"Bopo", None));
            }
            b"Hebr" => {
                push_unique_slot(&mut out, (*b"Hebr", None));
                push_unique_slot(&mut out, (*b"Hebr", Some("he")));
                push_unique_slot(&mut out, (*b"Hebr", Some("yi")));
            }
            b"Deva" => {
                push_unique_slot(&mut out, (*b"Deva", None));
                push_unique_slot(&mut out, (*b"Deva", Some("hi")));
                push_unique_slot(&mut out, (*b"Deva", Some("mr")));
                push_unique_slot(&mut out, (*b"Deva", Some("sa")));
            }
            b"Beng" => {
                push_unique_slot(&mut out, (*b"Beng", None));
                push_unique_slot(&mut out, (*b"Beng", Some("bn")));
                push_unique_slot(&mut out, (*b"Beng", Some("as")));
            }
            b"Arab" => {
                push_unique_slot(&mut out, (*b"Arab", None));
                push_unique_slot(&mut out, (*b"Arab", Some("ar")));
                push_unique_slot(&mut out, (*b"Arab", Some("fa")));
                push_unique_slot(&mut out, (*b"Arab", Some("ur")));
            }
            b"Ethi" => {
                push_unique_slot(&mut out, (*b"Ethi", None));
                push_unique_slot(&mut out, (*b"Ethi", Some("am")));
                push_unique_slot(&mut out, (*b"Ethi", Some("gez")));
            }
            b"Tibt" => {
                push_unique_slot(&mut out, (*b"Tibt", None));
                push_unique_slot(&mut out, (*b"Tibt", Some("bo")));
                push_unique_slot(&mut out, (*b"Tibt", Some("dz")));
            }
            _ => {
                push_unique_slot(&mut out, (sc, None));
            }
        }
    }

    // Map primary BCP-47 language subtags (handles `ja`, `ko`, `he`, `iw`, `hi`, `th`, `zh`, etc.)
    match lang.as_str() {
        "he" | "iw" => {
            push_unique_slot(&mut out, (*b"Hebr", None));
            push_unique_slot(&mut out, (*b"Hebr", Some("he")));
        }
        "yi" => {
            push_unique_slot(&mut out, (*b"Hebr", None));
            push_unique_slot(&mut out, (*b"Hebr", Some("yi")));
        }
        "ja" => {
            push_unique_slot(&mut out, (*b"Hira", None));
            push_unique_slot(&mut out, (*b"Kana", None));
            push_unique_slot(&mut out, (*b"Hani", Some("ja")));
            push_unique_slot(&mut out, (*b"Hani", None));
        }
        "ko" => {
            push_unique_slot(&mut out, (*b"Hang", None));
            push_unique_slot(&mut out, (*b"Hani", Some("ko")));
            push_unique_slot(&mut out, (*b"Hani", None));
        }
        "zh" => {
            let is_hant = parts.iter().skip(1).any(|p| {
                p.eq_ignore_ascii_case("hant")
                    || p.eq_ignore_ascii_case("tw")
                    || p.eq_ignore_ascii_case("hk")
                    || p.eq_ignore_ascii_case("mo")
            });
            if is_hant {
                push_unique_slot(&mut out, (*b"Hant", None));
                push_unique_slot(&mut out, (*b"Hani", Some("zh-TW")));
                push_unique_slot(&mut out, (*b"Hani", Some("zh-HK")));
                push_unique_slot(&mut out, (*b"Hani", None));
                push_unique_slot(&mut out, (*b"Bopo", None));
            } else {
                push_unique_slot(&mut out, (*b"Hans", None));
                push_unique_slot(&mut out, (*b"Hani", Some("zh-CN")));
                push_unique_slot(&mut out, (*b"Hani", None));
            }
        }
        "hi" | "mr" | "ne" | "sa" | "mai" | "kok" | "bho" => {
            push_unique_slot(&mut out, (*b"Deva", None));
            push_unique_slot(&mut out, (*b"Deva", Some("hi")));
            if lang == "mr" {
                push_unique_slot(&mut out, (*b"Deva", Some("mr")));
            }
        }
        "th" => push_unique_slot(&mut out, (*b"Thai", None)),
        "bn" | "as" => {
            push_unique_slot(&mut out, (*b"Beng", None));
            push_unique_slot(&mut out, (*b"Beng", Some("bn")));
            if lang == "as" {
                push_unique_slot(&mut out, (*b"Beng", Some("as")));
            }
        }
        "ta" => push_unique_slot(&mut out, (*b"Taml", None)),
        "te" => push_unique_slot(&mut out, (*b"Telu", None)),
        "ml" => push_unique_slot(&mut out, (*b"Mlym", None)),
        "kn" => push_unique_slot(&mut out, (*b"Knda", None)),
        "gu" => push_unique_slot(&mut out, (*b"Gujr", None)),
        "pa" if explicit_script != Some(*b"Arab") => {
            push_unique_slot(&mut out, (*b"Guru", None));
        }
        "or" => push_unique_slot(&mut out, (*b"Orya", None)),
        "si" => push_unique_slot(&mut out, (*b"Sinh", None)),
        "my" => push_unique_slot(&mut out, (*b"Mymr", None)),
        "km" => push_unique_slot(&mut out, (*b"Khmr", None)),
        "lo" => push_unique_slot(&mut out, (*b"Laoo", None)),
        "bo" | "dz" => {
            push_unique_slot(&mut out, (*b"Tibt", None));
            push_unique_slot(&mut out, (*b"Tibt", Some("bo")));
        }
        "hy" => push_unique_slot(&mut out, (*b"Armn", None)),
        "ka" => push_unique_slot(&mut out, (*b"Geor", None)),
        "am" | "ti" | "gez" => {
            push_unique_slot(&mut out, (*b"Ethi", None));
            push_unique_slot(&mut out, (*b"Ethi", Some("am")));
        }
        "el" => push_unique_slot(&mut out, (*b"Grek", None)),
        "ru" | "uk" | "bg" | "sr" | "be" | "kk" | "mk" | "ky" | "tg" => {
            push_unique_slot(&mut out, (*b"Cyrl", None));
        }
        "ar" | "fa" | "ur" | "ps" | "ku" | "sd" | "ug" => {
            push_unique_slot(&mut out, (*b"Arab", None));
            match lang.as_str() {
                "fa" => push_unique_slot(&mut out, (*b"Arab", Some("fa"))),
                "ur" => push_unique_slot(&mut out, (*b"Arab", Some("ur"))),
                _ => push_unique_slot(&mut out, (*b"Arab", Some("ar"))),
            }
        }
        "mn" => push_unique_slot(&mut out, (*b"Mong", None)),
        "dv" => push_unique_slot(&mut out, (*b"Thaa", None)),
        "syr" => push_unique_slot(&mut out, (*b"Syrc", None)),
        _ => {}
    }

    out
}

/// Curated script -> preferred lowercase family-name patterns (safety net for custom Android OEMs
/// such as Samsung One UI, Xiaomi HyperOS, Huawei EMUI, LineageOS, GrapheneOS, and Pixel).
const SCRIPT_FAMILY_HINTS: &[([u8; 4], &[&str])] = &[
    (*b"Hebr", &["noto sans hebrew", "sec noto sans hebrew", "droid sans hebrew", "roboto hebrew", "noto serif hebrew"]),
    (*b"Hani", &["noto sans cjk sc", "noto sans sc", "noto sans cjk tc", "noto sans cjk jp", "noto sans cjk kr", "droid sans fallback"]),
    (*b"Hans", &["noto sans cjk sc", "noto sans sc", "noto sans cjk tc", "droid sans fallback"]),
    (*b"Hant", &["noto sans cjk tc", "noto sans tc", "noto sans cjk hk", "noto sans cjk sc", "droid sans fallback"]),
    (*b"Hira", &["noto sans cjk jp", "noto sans jp", "noto sans cjk sc", "droid sans fallback"]),
    (*b"Kana", &["noto sans cjk jp", "noto sans jp", "noto sans cjk sc", "droid sans fallback"]),
    (*b"Hang", &["noto sans cjk kr", "noto sans kr", "samsungone", "noto sans cjk sc", "droid sans fallback"]),
    (*b"Bopo", &["noto sans cjk tc", "noto sans bopo", "noto sans cjk sc"]),
    (*b"Deva", &["noto sans devanagari", "noto sans devanagari ui", "droid sans devanagari", "noto serif devanagari"]),
    (*b"Thai", &["noto sans thai", "noto sans thai ui", "droid sans thai", "noto serif thai"]),
    (*b"Beng", &["noto sans bengali", "noto sans bengali ui", "noto serif bengali"]),
    (*b"Taml", &["noto sans tamil", "noto sans tamil ui", "droid sans tamil", "noto serif tamil"]),
    (*b"Telu", &["noto sans telugu", "noto sans telugu ui", "noto serif telugu"]),
    (*b"Mlym", &["noto sans malayalam", "noto sans malayalam ui", "noto serif malayalam"]),
    (*b"Knda", &["noto sans kannada", "noto sans kannada ui", "noto serif kannada"]),
    (*b"Gujr", &["noto sans gujarati", "noto sans gujarati ui", "noto serif gujarati"]),
    (*b"Guru", &["noto sans gurmukhi", "noto sans gurmukhi ui", "noto serif gurmukhi"]),
    (*b"Orya", &["noto sans oriya", "noto sans oriya ui"]),
    (*b"Sinh", &["noto sans sinhala", "noto sans sinhala ui", "noto serif sinhala"]),
    (*b"Mymr", &["noto sans myanmar", "noto sans myanmar ui", "noto serif myanmar"]),
    (*b"Khmr", &["noto sans khmer", "noto sans khmer ui", "noto serif khmer"]),
    (*b"Laoo", &["noto sans lao", "noto sans lao ui", "noto serif lao"]),
    (*b"Tibt", &["noto serif tibetan", "noto sans tibetan"]),
    (*b"Armn", &["noto sans armenian", "droid sans armenian", "noto serif armenian"]),
    (*b"Geor", &["noto sans georgian", "droid sans georgian", "noto serif georgian"]),
    (*b"Ethi", &["noto sans ethiopic", "droid sans ethiopic", "noto serif ethiopic"]),
    (*b"Arab", &["noto naskh arabic", "noto naskh arabic ui", "noto sans arabic", "droid sans arabic"]),
    (*b"Grek", &["roboto", "roboto flex", "noto sans"]),
    (*b"Cyrl", &["roboto", "roboto flex", "noto sans"]),
    (*b"Latn", &["roboto", "roboto flex", "noto sans"]),
    (*b"Syrc", &["noto sans syriac"]),
    (*b"Thaa", &["noto sans thaana"]),
    (*b"Mong", &["noto sans mongolian"]),
    (*b"Cher", &["noto sans cherokee"]),
    (*b"Cans", &["noto sans canadian aboriginal"]),
    (*b"Tfng", &["noto sans tifinagh"]),
    (*b"Zsye", &["noto color emoji", "samsung color emoji", "twemoji"]),
    (*b"Zsym", &["noto sans symbols", "noto sans symbols 2", "noto sans symbols2"]),
    (*b"Zmth", &["noto sans math", "noto sans symbols"]),
    (*b"Zyyy", &["roboto", "noto sans symbols", "noto sans symbols 2", "noto sans symbols2"]),
];

/// Registers Android's full world-script font fallback table into Slint's live `fontique 0.12`
/// collection so Hebrew, Chinese, Japanese, Korean, Hindi, Thai, Bengali, Tamil, Telugu,
/// Malayalam, Kannada, Gujarati, Punjabi, Sinhala, Myanmar, Khmer, Lao, Tibetan, Armenian,
/// Georgian, Ethiopic, Cyrillic, Greek, Arabic/Persian, Symbols, and Emoji all render crisply.
///
/// Safe to call right after `slint::android::init_with_event_listener(...)` and before
/// `AppWindow::new()`. Runs at most once per process.
#[cfg(target_os = "android")]
pub fn register_android_world_script_fallbacks() {
    use slint::fontique_012::fontique::{
        self, Blob, FallbackKey, FamilyId, GenericFamily, Language, Script, SourceKind,
    };
    use std::collections::{HashMap, HashSet};
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Once};

    static INIT: Once = Once::new();
    INIT.call_once(|| {
        let _ = std::panic::catch_unwind(|| {
            let mut collection = slint::fontique_012::shared_collection();

            // 1. Also scan OEM extension font directories if present (Pixel / Samsung / Xiaomi).
            let extra_dirs: Vec<PathBuf> = [
                "/product/fonts",
                "/system_ext/fonts",
                "/system/product/fonts",
                "/system/system_ext/fonts",
                "/vendor/fonts",
            ]
            .into_iter()
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .collect();
            if !extra_dirs.is_empty() {
                collection.load_fonts_from_paths(&extra_dirs);
            }

            // 2. Index every scanned font by `(lowercase_filename, ttc_index)`, `lowercase_filename`,
            //    and `lowercase_family_name` with ZERO extra disk reads.
            let mut by_file_idx: HashMap<(String, u32), FamilyId> = HashMap::new();
            let mut by_file: HashMap<String, Vec<FamilyId>> = HashMap::new();
            let mut by_name: HashMap<String, FamilyId> = HashMap::new();

            let all_ids: Vec<FamilyId> = collection.family_ids().collect();
            for fid in all_ids {
                let Some(info) = collection.family(fid) else {
                    continue;
                };
                by_name
                    .entry(info.name().to_ascii_lowercase())
                    .or_insert(fid);
                for font in info.fonts() {
                    if let SourceKind::Path(path) = font.source().kind()
                        && let Some(fname) = path.file_name().and_then(|n| n.to_str())
                    {
                        let low = fname.to_ascii_lowercase();
                        by_file_idx.entry((low.clone(), font.index())).or_insert(fid);
                        let list = by_file.entry(low).or_default();
                        if !list.contains(&fid) {
                            list.push(fid);
                        }
                    }
                }
            }

            // 3. Parse Android 15+ `font_fallback.xml` and Android 9–14 `fonts.xml` configs.
            let android_root = std::env::var("ANDROID_ROOT").unwrap_or_else(|_| "/system".into());
            let candidate_xmls = [
                PathBuf::from(&android_root).join("etc/font_fallback.xml"),
                PathBuf::from("/system/etc/font_fallback.xml"),
                PathBuf::from(&android_root).join("etc/fonts.xml"),
                PathBuf::from("/system/etc/fonts.xml"),
                PathBuf::from("/product/etc/fonts_customization.xml"),
                PathBuf::from("/system_ext/etc/fonts_customization.xml"),
            ];
            let mut seen_xml = HashSet::new();
            let mut parsed_families = Vec::new();
            for path in candidate_xmls {
                let canon = std::fs::canonicalize(&path).unwrap_or(path);
                if !seen_xml.insert(canon.clone()) {
                    continue;
                }
                if let Ok(xml) = std::fs::read_to_string(&canon) {
                    parsed_families.extend(parse_android_font_xml(&xml));
                }
            }

            let font_search_dirs = [
                PathBuf::from(&android_root).join("fonts"),
                PathBuf::from("/system/fonts"),
                PathBuf::from("/product/fonts"),
                PathBuf::from("/system_ext/fonts"),
                PathBuf::from("/vendor/fonts"),
            ];

            // Primary (sans-serif / default) and secondary (serif / monospace) buckets per slot.
            let mut primary_map: HashMap<FallbackSlot, Vec<FamilyId>> = HashMap::new();
            let mut secondary_map: HashMap<FallbackSlot, Vec<FamilyId>> = HashMap::new();

            let resolve_xml_font = |entry: &XmlFontEntry,
                                        collection: &mut fontique::Collection,
                                        by_file_idx: &mut HashMap<(String, u32), FamilyId>,
                                        by_file: &mut HashMap<String, Vec<FamilyId>>,
                                        by_name: &mut HashMap<String, FamilyId>|
             -> Option<FamilyId> {
                let low = entry.file.to_ascii_lowercase();
                if let Some(idx) = entry.index
                    && let Some(&fid) = by_file_idx.get(&(low.clone(), idx))
                {
                    return Some(fid);
                }
                if let Some(list) = by_file.get(&low)
                    && let Some(&fid) = list.first()
                {
                    return Some(fid);
                }
                // Try loading directly if file lives on disk outside the scanned roots
                for dir in &font_search_dirs {
                    let full = dir.join(&entry.file);
                    if full.is_file()
                        && let Ok(bytes) = std::fs::read(&full)
                    {
                        let registered =
                            collection.register_fonts(Blob::new(Arc::new(bytes)), None);
                        for (fid, fonts) in &registered {
                            if let Some(name) = collection.family_name(*fid) {
                                by_name.entry(name.to_ascii_lowercase()).or_insert(*fid);
                            }
                            for f in fonts {
                                by_file_idx.entry((low.clone(), f.index())).or_insert(*fid);
                            }
                            let list = by_file.entry(low.clone()).or_default();
                            if !list.contains(fid) {
                                list.push(*fid);
                            }
                        }
                        if let Some(idx) = entry.index
                            && let Some(&fid) = by_file_idx.get(&(low.clone(), idx))
                        {
                            return Some(fid);
                        }
                        if let Some(list) = by_file.get(&low)
                            && let Some(&fid) = list.first()
                        {
                            return Some(fid);
                        }
                        break;
                    }
                }
                // Last-resort stem match against indexed family names
                let stem = Path::new(&low)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .split('-')
                    .next()
                    .unwrap_or("");
                if stem.len() >= 5 {
                    let compact_stem = stem.replace('_', "");
                    for (name, &fid) in by_name.iter() {
                        if name.replace(' ', "") == compact_stem {
                            return Some(fid);
                        }
                    }
                }
                None
            };

            let push_fid = |map: &mut HashMap<FallbackSlot, Vec<FamilyId>>,
                            slot: FallbackSlot,
                            fid: FamilyId| {
                let list = map.entry(slot).or_default();
                if !list.contains(&fid) {
                    list.push(fid);
                }
            };

            for fam in &parsed_families {
                // Pick regular non-italic font entries first so Regular weight wins over Bold/Serif.
                let mut ordered_fonts: Vec<&XmlFontEntry> = fam.fonts.iter().collect();
                ordered_fonts.sort_by_key(|f| (f.is_italic, f.weight.abs_diff(400)));

                if fam.langs.is_empty() {
                    // Catch language-less Symbols / Emoji / Math fallback families from fonts.xml
                    for f in ordered_fonts {
                        let low = f.file.to_ascii_lowercase();
                        if let Some(fid) = resolve_xml_font(
                            f,
                            &mut collection,
                            &mut by_file_idx,
                            &mut by_file,
                            &mut by_name,
                        ) {
                            if low.contains("emoji") {
                                push_fid(&mut primary_map, (*b"Zsye", None), fid);
                            } else if low.contains("symbol") {
                                push_fid(&mut primary_map, (*b"Zsym", None), fid);
                                push_fid(&mut primary_map, (*b"Zyyy", None), fid);
                            } else if low.contains("math") {
                                push_fid(&mut primary_map, (*b"Zmth", None), fid);
                            }
                        }
                    }
                    continue;
                }

                for lang in &fam.langs {
                    let slots = lang_tag_to_fallback_slots(lang);
                    if slots.is_empty() {
                        continue;
                    }
                    for f in &ordered_fonts {
                        let Some(fid) = resolve_xml_font(
                            f,
                            &mut collection,
                            &mut by_file_idx,
                            &mut by_file,
                            &mut by_name,
                        ) else {
                            continue;
                        };
                        let is_secondary = f.fallback_for.as_deref().is_some_and(|ff| {
                            !ff.eq_ignore_ascii_case("sans-serif")
                        });
                        let bucket = if is_secondary {
                            &mut secondary_map
                        } else {
                            &mut primary_map
                        };
                        for &slot in &slots {
                            push_fid(bucket, slot, fid);
                        }
                    }
                }
            }

            // 4. Built-in OEM family-name safety net for all 35+ major world scripts.
            for &(script_bytes, hints) in SCRIPT_FAMILY_HINTS {
                for &hint in hints {
                    if let Some(&fid) = by_name.get(hint) {
                        push_fid(&mut primary_map, (script_bytes, None), fid);
                    }
                }
            }
            // Broad substring catch for OEM-prefixed script fonts (e.g. "SEC Noto Sans Hebrew")
            for (name, &fid) in &by_name {
                let target_scripts: &[([u8; 4], &str)] = &[
                    (*b"Hebr", "hebrew"),
                    (*b"Deva", "devanagari"),
                    (*b"Thai", "thai"),
                    (*b"Beng", "bengali"),
                    (*b"Taml", "tamil"),
                    (*b"Telu", "telugu"),
                    (*b"Mlym", "malayalam"),
                    (*b"Knda", "kannada"),
                    (*b"Gujr", "gujarati"),
                    (*b"Guru", "gurmukhi"),
                    (*b"Orya", "oriya"),
                    (*b"Sinh", "sinhala"),
                    (*b"Mymr", "myanmar"),
                    (*b"Khmr", "khmer"),
                    (*b"Laoo", "lao"),
                    (*b"Tibt", "tibetan"),
                    (*b"Armn", "armenian"),
                    (*b"Geor", "georgian"),
                    (*b"Ethi", "ethiopic"),
                ];
                for &(sc, needle) in target_scripts {
                    if name.contains(needle) {
                        let bucket = if name.contains("serif") {
                            &mut secondary_map
                        } else {
                            &mut primary_map
                        };
                        push_fid(bucket, (sc, None), fid);
                    }
                }
            }

            // 5. Commit deduplicated fallback chains (sans-serif primary first, then secondary).
            let mut all_slots: HashSet<FallbackSlot> = HashSet::new();
            all_slots.extend(primary_map.keys().copied());
            all_slots.extend(secondary_map.keys().copied());

            for slot in all_slots {
                let (script_bytes, locale_opt) = slot;
                let mut merged = Vec::new();
                if let Some(prim) = primary_map.get(&slot) {
                    for &fid in prim {
                        if !merged.contains(&fid) {
                            merged.push(fid);
                        }
                    }
                }
                if let Some(sec) = secondary_map.get(&slot) {
                    for &fid in sec {
                        if !merged.contains(&fid) {
                            merged.push(fid);
                        }
                    }
                }
                if merged.is_empty() {
                    continue;
                }
                let script = Script::from_bytes(script_bytes);
                let lang = locale_opt.and_then(|l| Language::parse(l).ok());
                let key = FallbackKey::new(script, lang.as_ref());
                collection.set_fallbacks(key, merged.into_iter());
            }

            // 6. Ensure Emoji generic family includes OEM emoji fonts (SamsungColorEmoji / NotoColorEmoji)
            //    and SansSerif can fall back to Noto Sans Symbols for `♪`, `♫`, `◆`, `⚠`, `→`.
            if let Some(emoji_ids) = primary_map.get(&(*b"Zsye", None))
                && !emoji_ids.is_empty()
            {
                let mut existing: Vec<FamilyId> =
                    collection.generic_families(GenericFamily::Emoji).collect();
                for &fid in emoji_ids {
                    if !existing.contains(&fid) {
                        existing.push(fid);
                    }
                }
                collection.set_generic_families(GenericFamily::Emoji, existing.into_iter());
            }
            if let Some(sym_ids) = primary_map.get(&(*b"Zsym", None))
                && !sym_ids.is_empty()
            {
                let existing: Vec<FamilyId> = collection
                    .generic_families(GenericFamily::SansSerif)
                    .collect();
                let to_append: Vec<FamilyId> = sym_ids
                    .iter()
                    .copied()
                    .filter(|fid| !existing.contains(fid))
                    .collect();
                if !to_append.is_empty() {
                    collection.append_generic_families(
                        GenericFamily::SansSerif,
                        to_append.into_iter(),
                    );
                }
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_android_fonts_xml_including_unnamed_ttf_variable_axis_and_ttc_indexes() {
        let sample_xml = r#"<?xml version="1.0" encoding="utf-8"?>
        <familyset version="23">
            <!-- Named default sans-serif should be skipped -->
            <family name="sans-serif">
                <font weight="400" style="normal">Roboto-Regular.ttf</font>
            </family>
            <family lang="und-Hebr">
                <font weight="400" style="normal">NotoSansHebrew-Regular.ttf</font>
                <font weight="700" style="normal">NotoSansHebrew-Bold.ttf</font>
            </family>
            <family lang="und-Deva">
                <font weight="400" style="normal">NotoSansDevanagari-VF.ttf
                    <axis tag="wght" stylevalue="400" />
                </font>
            </family>
            <family lang="und-Thai">
                <font weight="400" style="normal">NotoSansThai-Regular.ttf</font>
                <font weight="400" style="normal" fallbackFor="serif">NotoSerifThai-Regular.ttf</font>
            </family>
            <family lang="zh-Hans">
                <font weight="400" style="normal" index="2" postScriptName="NotoSansCJKsc-Regular">NotoSansCJK-Regular.ttc</font>
            </family>
            <family lang="ja">
                <font weight="400" style="normal" index="0">NotoSansCJK-Regular.ttc</font>
            </family>
            <family lang="ko">
                <font weight="400" style="normal" index="1">NotoSansCJK-Regular.ttc</font>
            </family>
            <!-- Commented out entry must be ignored
            <family lang="und-Fake"><font weight="400" style="normal">Fake.ttf</font></family>
            -->
        </familyset>"#;

        let fams = parse_android_font_xml(sample_xml);
        assert_eq!(fams.len(), 6);

        assert_eq!(fams[0].langs, vec!["und-Hebr"]);
        assert_eq!(fams[0].fonts[0].file, "NotoSansHebrew-Regular.ttf");

        // Variable font with nested <axis/> child resolves clean filename
        assert_eq!(fams[1].langs, vec!["und-Deva"]);
        assert_eq!(fams[1].fonts[0].file, "NotoSansDevanagari-VF.ttf");

        // Serif fallbackFor is preserved separately from sans-serif
        assert_eq!(fams[2].fonts[0].fallback_for, None);
        assert_eq!(fams[2].fonts[1].fallback_for.as_deref(), Some("serif"));

        // TTC indexes are captured cleanly
        assert_eq!(fams[3].fonts[0].index, Some(2));
        assert_eq!(fams[4].fonts[0].index, Some(0));
        assert_eq!(fams[5].fonts[0].index, Some(1));
    }

    #[test]
    fn expands_world_language_and_script_tags_accurately() {
        let he = lang_tag_to_fallback_slots("und-Hebr");
        assert!(he.contains(&(*b"Hebr", None)));
        assert!(he.contains(&(*b"Hebr", Some("he"))));

        let iw = lang_tag_to_fallback_slots("iw");
        assert!(iw.contains(&(*b"Hebr", None)));

        let ja = lang_tag_to_fallback_slots("ja");
        assert!(ja.contains(&(*b"Hira", None)));
        assert!(ja.contains(&(*b"Kana", None)));
        assert!(ja.contains(&(*b"Hani", Some("ja"))));
        assert!(ja.contains(&(*b"Hani", None)));

        let ko = lang_tag_to_fallback_slots("ko");
        assert!(ko.contains(&(*b"Hang", None)));
        assert!(ko.contains(&(*b"Hani", Some("ko"))));

        let zh_hans = lang_tag_to_fallback_slots("zh-Hans");
        assert!(zh_hans.contains(&(*b"Hani", None)));
        assert!(zh_hans.contains(&(*b"Hani", Some("zh-CN"))));

        let zh_hant = lang_tag_to_fallback_slots("zh-Hant-HK");
        assert!(zh_hant.contains(&(*b"Hani", Some("zh-HK"))));
        assert!(zh_hant.contains(&(*b"Bopo", None)));

        let hi = lang_tag_to_fallback_slots("hi");
        assert!(hi.contains(&(*b"Deva", None)));

        let th = lang_tag_to_fallback_slots("und-Thai");
        assert!(th.contains(&(*b"Thai", None)));

        // Any arbitrary ISO 15924 script works generically too
        let cher = lang_tag_to_fallback_slots("und-Cher");
        assert_eq!(cher, vec![(*b"Cher", None)]);
    }
}
