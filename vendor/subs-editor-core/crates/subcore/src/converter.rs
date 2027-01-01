//! Rich style-preserving cross-format converters (inspired by Subtitle Edit's
//! `WebVttToAssa` and `SubtitlePositionToAssa`).

use crate::model::{Color, StyleDef, Subtitle};

/// Converts a WebVTT [`Subtitle`] (including `STYLE` `::cue(.class)` CSS rules,
/// `<c.class>` spans, `<i>`/`<b>`/`<u>` tags, and cue settings `line:`/`align:`)
/// into a styled ASS [`Subtitle`] with `PlayResX`/`PlayResY` and `StyleDef` entries.
pub fn webvtt_to_assa(src: &Subtitle, play_res_x: u32, play_res_y: u32) -> Subtitle {
    let mut out = src.clone();
    out.source_format = Some("ass".into());
    out.metadata
        .insert("PlayResX".into(), play_res_x.to_string());
    out.metadata
        .insert("PlayResY".into(), play_res_y.to_string());

    if !out.styles.iter().any(|s| s.name == "Default") {
        out.styles.insert(0, StyleDef::default());
    }

    // 1. Parse CSS `::cue(...) { ... }` rules from WebVTT `STYLE` header blocks.
    let mut css_styles: Vec<StyleDef> = Vec::new();
    for extra in &src.header_extras {
        if extra.trim_start().starts_with("STYLE") {
            parse_vtt_style_block(extra, &mut css_styles);
        }
    }
    for st in &css_styles {
        if !out.styles.iter().any(|existing| existing.name == st.name) {
            out.styles.push(st.clone());
        }
    }

    // 2. Rewrite each cue's `<c.class>` tags, inline HTML, and WebVTT positioning into ASS.
    for cue in &mut out.cues {
        let trimmed = cue.text.trim();
        // Single whole-cue class wrapper like `<c.styledotEAC118>Hi</c>` -> assign ASS Style!
        if let Some((classes, inner)) = strip_whole_cue_class_tag(trimmed) {
            if classes.len() == 1 {
                let style_name = format!(".{}", classes[0]);
                if css_styles.iter().any(|s| s.name == style_name) {
                    cue.style = Some(style_name);
                    cue.text = convert_inline_vtt_html_to_ass(inner);
                } else {
                    cue.text = convert_inline_vtt_html_to_ass(&cue.text);
                }
            } else {
                // Multi-class `<c.styleItalic.styleColor123456>Hi</c>` -> inline ASS override block!
                let mut overrides = String::new();
                for cls in &classes {
                    let style_name = format!(".{cls}");
                    if let Some(st) = css_styles.iter().find(|s| s.name == style_name) {
                        if st.primary_color != StyleDef::default().primary_color {
                            overrides.push_str(&format!(
                                "\\c&H{:02X}{:02X}{:02X}",
                                st.primary_color.b, st.primary_color.g, st.primary_color.r
                            ));
                        }
                        if st.italic {
                            overrides.push_str("\\i1");
                        }
                        if st.bold {
                            overrides.push_str("\\b1");
                        }
                        if st.underline {
                            overrides.push_str("\\u1");
                        }
                    }
                }
                let body = convert_inline_vtt_html_to_ass(inner);
                cue.text = if overrides.is_empty() {
                    body
                } else {
                    format!("{{{overrides}}}{body}")
                };
            }
        } else {
            cue.text = convert_inline_vtt_html_to_ass(&cue.text);
        }

        // Convert WebVTT positioning settings (`line:` / `align:`) to ASS `{\an1}`..`{\an9}`.
        if let Some(ref settings) = cue.settings
            && let Some(an) = vtt_settings_to_an(settings)
            && !cue.text.contains("\\an")
        {
            cue.text = format!("{{\\an{an}}}{}", cue.text);
        }
    }

    out
}

/// Converts WebVTT positioning settings (`line:` / `align:`) on cues into ASS `{\an1}`..`{\an9}` tags.
/// Returns the number of cues updated.
pub fn apply_position_to_assa(sub: &mut Subtitle) -> usize {
    let mut changed = 0usize;
    for cue in &mut sub.cues {
        if let Some(ref settings) = cue.settings
            && let Some(an) = vtt_settings_to_an(settings)
            && !cue.text.contains("\\an")
        {
            cue.text = format!("{{\\an{an}}}{}", cue.text);
            changed += 1;
        }
    }
    changed
}

fn parse_vtt_style_block(block: &str, out: &mut Vec<StyleDef>) {
    let mut pos = 0usize;
    while let Some(rel) = block[pos..].find("::cue(") {
        let sel_start = pos + rel + 6;
        let Some(sel_end_rel) = block[sel_start..].find(')') else {
            break;
        };
        let selector = block[sel_start..sel_start + sel_end_rel].trim();
        let after_sel = sel_start + sel_end_rel + 1;
        let Some(brace_open_rel) = block[after_sel..].find('{') else {
            break;
        };
        let body_start = after_sel + brace_open_rel + 1;
        let Some(brace_close_rel) = block[body_start..].find('}') else {
            break;
        };
        let body = &block[body_start..body_start + brace_close_rel];
        pos = body_start + brace_close_rel + 1;

        if selector.is_empty() {
            continue;
        }

        let mut st = StyleDef {
            name: selector.to_string(),
            ..StyleDef::default()
        };

        for decl in body.split(';') {
            let Some((prop, val)) = decl.split_once(':') else {
                continue;
            };
            let prop_l = prop.trim().to_ascii_lowercase();
            let val_t = val.trim();
            match prop_l.as_str() {
                "color" => {
                    if let Some(c) = parse_css_color(val_t) {
                        st.primary_color = c;
                    }
                }
                "background-color" => {
                    if let Some(c) = parse_css_color(val_t) {
                        st.back_color = c;
                    }
                }
                "font-family" => {
                    let font = val_t
                        .split(',')
                        .next()
                        .unwrap_or(val_t)
                        .trim()
                        .trim_matches(['"', '\'']);
                    if !font.is_empty() {
                        st.font_name = font.to_string();
                    }
                }
                "font-style" => {
                    st.italic = val_t.eq_ignore_ascii_case("italic")
                        || val_t.eq_ignore_ascii_case("oblique");
                }
                "font-weight" => {
                    st.bold = val_t.eq_ignore_ascii_case("bold")
                        || val_t.parse::<u32>().is_ok_and(|w| w >= 600);
                }
                "text-decoration" => {
                    st.underline = val_t.to_ascii_lowercase().contains("underline");
                    st.strikeout = val_t.to_ascii_lowercase().contains("line-through");
                }
                "text-shadow" => {
                    // e.g. `#101010 3px` or `2px 2px #000`
                    for tok in val_t.split_whitespace() {
                        if let Some(px) = tok.strip_suffix("px")
                            && let Ok(v) = px.parse::<f32>()
                        {
                            st.shadow_x10 = (v.abs() * 10.0).round() as i32;
                        }
                    }
                }
                _ => {}
            }
        }
        out.push(st);
    }
}

fn parse_css_color(raw: &str) -> Option<Color> {
    let t = raw.trim();
    if let Some(inner) = t
        .strip_prefix("rgba(")
        .or_else(|| t.strip_prefix("rgb("))
        .and_then(|s| s.strip_suffix(')'))
    {
        let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
        if parts.len() >= 3 {
            let r: u8 = parts[0].parse().ok()?;
            let g: u8 = parts[1].parse().ok()?;
            let b: u8 = parts[2].parse().ok()?;
            let a: u8 = if parts.len() >= 4 {
                let af: f64 = parts[3].parse().ok()?;
                (af.clamp(0.0, 1.0) * 255.0).round() as u8
            } else {
                255
            };
            return Some(Color { r, g, b, a });
        }
    }
    match t.to_ascii_lowercase().as_str() {
        "aqua" | "cyan" => Some(Color::rgb(0, 255, 255)),
        "white" => Some(Color::WHITE),
        "black" => Some(Color::BLACK),
        "red" => Some(Color::rgb(255, 0, 0)),
        "lime" => Some(Color::rgb(0, 255, 0)),
        "green" => Some(Color::rgb(0, 128, 0)),
        "blue" => Some(Color::rgb(0, 0, 255)),
        "yellow" => Some(Color::YELLOW),
        "magenta" | "fuchsia" => Some(Color::rgb(255, 0, 255)),
        "orange" => Some(Color::rgb(255, 165, 0)),
        "transparent" => Some(Color { r: 0, g: 0, b: 0, a: 0 }),
        _ => Color::parse(t),
    }
}

fn strip_whole_cue_class_tag(s: &str) -> Option<(Vec<&str>, &str)> {
    let rest = s.strip_prefix("<c.")?;
    let close_open = rest.find('>')?;
    let classes_str = &rest[..close_open];
    let after_open = &rest[close_open + 1..];
    let inner = after_open.strip_suffix("</c>")?;
    // Only treat as whole-cue wrapper if there are no intermediate `</c>` tags.
    if inner.contains("</c>") {
        return None;
    }
    let classes: Vec<&str> = classes_str.split('.').filter(|c| !c.is_empty()).collect();
    if classes.is_empty() {
        None
    } else {
        Some((classes, inner))
    }
}

fn convert_inline_vtt_html_to_ass(text: &str) -> String {
    text.replace("<i>", "{\\i1}")
        .replace("</i>", "{\\i0}")
        .replace("<I>", "{\\i1}")
        .replace("</I>", "{\\i0}")
        .replace("<b>", "{\\b1}")
        .replace("</b>", "{\\b0}")
        .replace("<B>", "{\\b1}")
        .replace("</B>", "{\\b0}")
        .replace("<u>", "{\\u1}")
        .replace("</u>", "{\\u0}")
        .replace("<U>", "{\\u1}")
        .replace("</U>", "{\\u0}")
}

fn vtt_settings_to_an(settings: &str) -> Option<u8> {
    let mut row: Option<u8> = None; // 0 = bottom (1..3), 1 = middle (4..6), 2 = top (7..9)
    let mut col: Option<u8> = None; // 1 = left, 2 = center, 3 = right

    for tok in settings.split_whitespace() {
        let Some((k, v)) = tok.split_once(':') else {
            continue;
        };
        if k.eq_ignore_ascii_case("align") {
            match v.to_ascii_lowercase().as_str() {
                "start" | "left" => col = Some(1),
                "center" | "middle" => col = Some(2),
                "end" | "right" => col = Some(3),
                _ => {}
            }
        } else if k.eq_ignore_ascii_case("line") {
            let num_s = v.split(',').next().unwrap_or(v).trim();
            if let Some(pct_s) = num_s.strip_suffix('%')
                && let Ok(pct) = pct_s.parse::<f64>()
            {
                row = Some(if pct <= 33.0 {
                    2 // top
                } else if pct <= 66.0 {
                    1 // middle
                } else {
                    0 // bottom
                });
            } else if let Ok(ln) = num_s.parse::<i32>() {
                row = Some(if (0..=4).contains(&ln) { 2 } else { 0 });
            }
        }
    }

    if row.is_none() && col.is_none() {
        return None;
    }
    let r = row.unwrap_or(0);
    let c = col.unwrap_or(2);
    let an = r * 3 + c;
    // Only emit explicit `\an` when different from default bottom-center (`2`).
    if an == 2 && row.is_none() {
        None
    } else {
        Some(an)
    }
}
