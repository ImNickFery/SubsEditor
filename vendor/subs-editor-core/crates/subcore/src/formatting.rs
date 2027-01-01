//! Granular formatting removal (`RemoveFormattingUtil`), speaker color-to-dialogue
//! conversion (`ConvertColorsToDialogUtils`), actor/speaker label conversion (`ActorConverter`),
//! and structured subtitle comparison (`diff_subtitles`).

use crate::model::{Cue, Subtitle};
use crate::richtext::strip_tags;

/// Fine-grained flags selecting which formatting categories to strip.
///
/// Mirrors Subtitle Edit's `RemoveFormattingUtil` contract:
/// - `all == true` is wholesale (also removes positioning tags like `{\pos(10,20)}`).
/// - Combining individual named categories removes **only** those categories and leaves
///   uncovered tags like `{\pos(10,20)}` untouched!
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RemoveFormattingFlags {
    /// Strip ALL HTML & ASS markup tags wholesale (overrides individual flags).
    pub all: bool,
    /// Strip italic (`<i>`, `</i>`, `{\i0}`, `{\i1}`).
    pub italic: bool,
    /// Strip bold (`<b>`, `</b>`, `{\b0}`, `{\b1}`, `{\b700}`).
    pub bold: bool,
    /// Strip underline (`<u>`, `</u>`, `{\u0}`, `{\u1}`).
    pub underline: bool,
    /// Strip font name (`<font face="...">`, `{\fn...}`).
    pub font_name: bool,
    /// Strip color (`<font color="...">`, `{\c...}`, `{\1c...}`, `{\2c...}`, `{\3c...}`, `{\4c...}`).
    pub color: bool,
    /// Strip alignment tags (`{\an1}`..`{\an9}`, `{\a1}`..`{\a11}`).
    pub alignment: bool,
    /// Strip font size (`<font size="...">`, `{\fs...}`).
    pub font_size: bool,
}

impl RemoveFormattingFlags {
    /// Empty flags (no-op).
    pub const NONE: Self = Self {
        all: false,
        italic: false,
        bold: false,
        underline: false,
        font_name: false,
        color: false,
        alignment: false,
        font_size: false,
    };

    /// Wholesale removal of every HTML & ASS tag.
    pub const ALL: Self = Self {
        all: true,
        italic: false,
        bold: false,
        underline: false,
        font_name: false,
        color: false,
        alignment: false,
        font_size: false,
    };

    /// Returns `true` if no category is enabled.
    pub const fn is_none(self) -> bool {
        !self.all
            && !self.italic
            && !self.bold
            && !self.underline
            && !self.font_name
            && !self.color
            && !self.alignment
            && !self.font_size
    }

    /// Parses a comma-separated list of rule names (`"all"`, `"italic"`, `"bold"`, `"underline"`,
    /// `"font-name"`, `"color"`, `"alignment"`, `"font-size"`).
    pub fn parse_list(csv: &str) -> Self {
        let mut f = Self::NONE;
        for tok in csv.split([',', '|', ' ']) {
            match tok.trim().to_ascii_lowercase().replace('_', "-").as_str() {
                "all" => f.all = true,
                "italic" | "i" => f.italic = true,
                "bold" | "b" => f.bold = true,
                "underline" | "u" => f.underline = true,
                "font-name" | "fontname" | "face" | "fn" => f.font_name = true,
                "color" | "colour" | "c" => f.color = true,
                "alignment" | "align" | "an" => f.alignment = true,
                "font-size" | "fontsize" | "size" | "fs" => f.font_size = true,
                _ => {}
            }
        }
        f
    }
}

/// Removes selected formatting categories from `text`.
pub fn remove_formatting(text: &str, flags: RemoveFormattingFlags) -> String {
    if text.is_empty() || flags.is_none() {
        return text.to_string();
    }
    if flags.all {
        return strip_tags(text);
    }

    let mut s = text.to_string();

    // 1. Simple HTML inline tags
    if flags.italic {
        s = strip_simple_html_tag(&s, "i");
        s = strip_simple_html_tag(&s, "em");
    }
    if flags.bold {
        s = strip_simple_html_tag(&s, "b");
        s = strip_simple_html_tag(&s, "strong");
    }
    if flags.underline {
        s = strip_simple_html_tag(&s, "u");
    }

    // 2. HTML `<font ...>` attribute pruning (drops empty `<font>...</font>` pair cleanly)
    if flags.color || flags.font_name || flags.font_size {
        s = strip_font_html_attrs(&s, flags);
    }

    // 3. ASS override blocks `{...}` — prune only selected commands, keep others (like `\pos`)!
    if s.contains("{\\") {
        s = strip_ass_overrides(&s, flags);
    }

    s
}

/// Applies [`remove_formatting`] across all cues of `sub`. Returns the number of modified cues.
pub fn remove_formatting_subtitle(sub: &mut Subtitle, flags: RemoveFormattingFlags) -> usize {
    let mut changed = 0usize;
    for cue in &mut sub.cues {
        let next = remove_formatting(&cue.text, flags);
        if next != cue.text {
            cue.text = next;
            changed += 1;
        }
    }
    changed
}

fn strip_simple_html_tag(s: &str, tag: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'<'
            && let Some(end_rel) = s[i + 1..].find('>')
        {
            let inner = s[i + 1..i + 1 + end_rel].trim();
            let clean = inner.trim_start_matches('/').trim_end_matches('/').trim();
            if clean.eq_ignore_ascii_case(tag) {
                i += end_rel + 2;
                continue;
            }
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn strip_font_html_attrs(s: &str, flags: RemoveFormattingFlags) -> String {
    let mut out = String::with_capacity(s.len());
    // Stack tracks whether each open `<font ...>` was removed (true = removed, so drop matching `</font>`).
    let mut removed_stack: Vec<bool> = Vec::new();
    let bytes = s.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        if bytes[i] == b'<'
            && let Some(end_rel) = s[i + 1..].find('>')
        {
            let raw = s[i + 1..i + 1 + end_rel].trim();
            let lower = raw.to_ascii_lowercase();
            if lower == "/font" {
                let was_removed = removed_stack.pop().unwrap_or(false);
                if !was_removed {
                    out.push_str(&s[i..i + end_rel + 2]);
                }
                i += end_rel + 2;
                continue;
            }
            if lower.starts_with("font")
                && (lower.len() == 4 || lower.as_bytes()[4].is_ascii_whitespace())
            {
                let attrs_str = raw[4..].trim();
                let kept = filter_font_attrs(attrs_str, flags);
                if kept.is_empty() {
                    removed_stack.push(true);
                } else {
                    removed_stack.push(false);
                    out.push_str("<font ");
                    out.push_str(&kept);
                    out.push('>');
                }
                i += end_rel + 2;
                continue;
            }
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn filter_font_attrs(attrs: &str, flags: RemoveFormattingFlags) -> String {
    let mut kept = Vec::new();
    let mut i = 0usize;
    let b = attrs.as_bytes();
    while i < b.len() {
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= b.len() {
            break;
        }
        let name_start = i;
        while i < b.len() && b[i] != b'=' && !b[i].is_ascii_whitespace() {
            i += 1;
        }
        let name = &attrs[name_start..i];
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < b.len() && b[i] == b'=' {
            i += 1;
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            let val_start = i;
            if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
                let q = b[i];
                i += 1;
                while i < b.len() && b[i] != q {
                    i += 1;
                }
                if i < b.len() {
                    i += 1;
                }
            } else {
                while i < b.len() && !b[i].is_ascii_whitespace() {
                    i += 1;
                }
            }
            let full = format!("{name}={}", &attrs[val_start..i]);
            let drop_attr = (flags.color && name.eq_ignore_ascii_case("color"))
                || (flags.font_name && name.eq_ignore_ascii_case("face"))
                || (flags.font_size && name.eq_ignore_ascii_case("size"));
            if !drop_attr {
                kept.push(full);
            }
        }
    }
    kept.join(" ")
}

fn strip_ass_overrides(s: &str, flags: RemoveFormattingFlags) -> String {
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        if bytes[i] == b'{'
            && let Some(end_rel) = s[i + 1..].find('}')
        {
            let inner = &s[i + 1..i + 1 + end_rel];
            if inner.starts_with('\\') {
                let mut kept = String::new();
                for cmd in inner.split('\\').filter(|c| !c.is_empty()) {
                    if !ass_cmd_matches(cmd, flags) {
                        kept.push('\\');
                        kept.push_str(cmd);
                    }
                }
                if !kept.is_empty() {
                    out.push('{');
                    out.push_str(&kept);
                    out.push('}');
                }
                i += end_rel + 2;
                continue;
            }
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn ass_cmd_matches(cmd: &str, flags: RemoveFormattingFlags) -> bool {
    if flags.italic && matches!(cmd, "i" | "i0" | "i1") {
        return true;
    }
    if flags.bold
        && let Some(rest) = cmd.strip_prefix('b')
        && (rest.is_empty() || rest.bytes().all(|b| b.is_ascii_digit()))
    {
        return true;
    }
    if flags.underline && matches!(cmd, "u" | "u0" | "u1") {
        return true;
    }
    if flags.font_name && cmd.starts_with("fn") {
        return true;
    }
    if flags.font_size
        && let Some(rest) = cmd.strip_prefix("fs")
        && (rest.is_empty() || rest.as_bytes()[0].is_ascii_digit())
    {
        return true;
    }
    if flags.alignment
        && (cmd.strip_prefix("an").is_some_and(|r| r.bytes().all(|b| b.is_ascii_digit()))
            || (cmd.starts_with('a')
                && cmd.len() >= 2
                && cmd[1..].bytes().all(|b| b.is_ascii_digit())))
    {
        return true;
    }
    if flags.color
        && let Some(rest) = cmd
            .strip_prefix("1c")
            .or_else(|| cmd.strip_prefix("2c"))
            .or_else(|| cmd.strip_prefix("3c"))
            .or_else(|| cmd.strip_prefix("4c"))
            .or_else(|| cmd.strip_prefix('c'))
        && (rest.is_empty() || rest.starts_with('&'))
    {
        return true;
    }
    false
}

// ── Color-coded speakers -> dialogue dashes (ConvertColorsToDialogUtils) ────────

/// Converts color-coded multi-speaker cues (common in DVB/Teletext subtitles) into
/// standard `- ` dialogue cues, removing the speaker color tags.
///
/// Example:
/// `<font color="#ffff00">Hi there</font>\n<font color="#00ffff">Hello!</font>`
/// becomes `- Hi there\n- Hello!` (or `Hi there\n- Hello!` when `dash_on_first == false`).
///
/// Returns the number of cues converted.
pub fn convert_colors_to_dialog(sub: &mut Subtitle, dash_on_first: bool) -> usize {
    let mut converted = 0usize;
    let color_only = RemoveFormattingFlags {
        color: true,
        ..RemoveFormattingFlags::NONE
    };

    for cue in &mut sub.cues {
        let lines: Vec<&str> = cue.text.split('\n').collect();
        if lines.len() < 2 {
            continue;
        }
        let line_colors: Vec<Option<String>> = lines.iter().map(|l| leading_line_color(l)).collect();
        let distinct_colors: Vec<&str> = {
            let mut v = Vec::new();
            for c in line_colors.iter().flatten() {
                if !v.contains(&c.as_str()) {
                    v.push(c.as_str());
                }
            }
            v
        };
        if distinct_colors.len() < 2 {
            continue;
        }

        let mut new_lines = Vec::with_capacity(lines.len());
        let mut prev_color: Option<&str> = None;
        for (idx, line) in lines.iter().enumerate() {
            let clean = remove_formatting(line, color_only);
            let trimmed = clean.trim();
            let cur_color = line_colors[idx].as_deref();
            let speaker_changed = idx > 0 && cur_color != prev_color;
            let need_dash = (idx == 0 && dash_on_first) || speaker_changed;
            if need_dash && !trimmed.starts_with('-') && !trimmed.is_empty() {
                new_lines.push(format!("- {trimmed}"));
            } else {
                new_lines.push(trimmed.to_string());
            }
            prev_color = cur_color;
        }
        cue.text = new_lines.join("\n");
        converted += 1;
    }

    converted
}

fn leading_line_color(line: &str) -> Option<String> {
    let t = line.trim();
    // Check `<font ... color="...">`
    if let Some(fpos) = t.to_ascii_lowercase().find("<font")
        && let Some(fend) = t[fpos..].find('>')
    {
        let tag = &t[fpos..fpos + fend];
        let lower = tag.to_ascii_lowercase();
        if let Some(cpos) = lower.find("color=") {
            let rest = tag[cpos + 6..].trim_start();
            let val = if let Some(q) = rest.strip_prefix('"') {
                q.split('"').next()
            } else if let Some(q) = rest.strip_prefix('\'') {
                q.split('\'').next()
            } else {
                rest.split_whitespace().next()
            };
            if let Some(v) = val {
                return Some(v.trim().to_ascii_lowercase());
            }
        }
    }
    // Check `{\c&H...&}` or `{\1c&H...&}`
    if let Some(bpos) = t.find("{\\")
        && let Some(bend) = t[bpos..].find('}')
    {
        let inner = &t[bpos + 1..bpos + bend];
        for cmd in inner.split('\\').filter(|c| !c.is_empty()) {
            if let Some(rest) = cmd.strip_prefix("1c").or_else(|| cmd.strip_prefix('c'))
                && rest.starts_with('&')
            {
                return Some(rest.to_ascii_lowercase());
            }
        }
    }
    None
}

// ── Actor / Speaker Label Converter (ActorConverter) ────────────────────────────

/// Where speaker/actor names are read from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActorSource {
    /// Square brackets at line start: `[Joe] How are you?`
    SquareBrackets,
    /// Parentheses at line start: `(Joe) How are you?`
    Parentheses,
    /// Prefix before colon: `NARRATOR: Long ago.`
    BeforeColon,
    /// The structured `cue.actor` metadata field (ASS/WebVTT).
    ActorField,
}

/// Target format for converted speaker/actor labels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActorTarget {
    /// `[Actor] text`
    SquareBrackets,
    /// `(Actor) text`
    Parentheses,
    /// `Actor: text`
    BeforeColon,
    /// Move into `cue.actor` and strip from line text.
    ActorField,
    /// Strip speaker label completely.
    Strip,
}

/// Letter-casing transform applied to converted actor names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ActorCasing {
    /// Keep original casing.
    #[default]
    Keep,
    /// `UPPERCASE`
    Upper,
    /// `lowercase`
    Lower,
    /// `Title Case`
    Title,
}

/// Result of converting actor labels across a cue or subtitle.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ActorConvertResult {
    /// Number of cues modified.
    pub changed_cues: usize,
    /// Source actor names discovered (before casing/bracket rewriting), matching `ActorConverterTest`.
    pub actors: Vec<String>,
}

/// Converts actor/speaker labels across all cues of `sub`.
pub fn convert_actors(
    sub: &mut Subtitle,
    source: ActorSource,
    target: ActorTarget,
    casing: ActorCasing,
) -> ActorConvertResult {
    let mut res = ActorConvertResult::default();
    for cue in &mut sub.cues {
        let mut found_in_cue = Vec::new();
        let before_text = cue.text.clone();
        let before_actor = cue.actor.clone();

        match source {
            ActorSource::ActorField => {
                if let Some(actor_raw) = cue.actor.clone().filter(|a| !a.trim().is_empty()) {
                    let orig = actor_raw.trim().to_string();
                    found_in_cue.push(orig.clone());
                    let formatted = apply_actor_casing(&orig, casing);
                    match target {
                        ActorTarget::ActorField => cue.actor = Some(formatted),
                        ActorTarget::Strip => cue.actor = None,
                        _ => {
                            cue.actor = None;
                            cue.text = format_actor_prefix(&formatted, target, &cue.text);
                        }
                    }
                }
            }
            ActorSource::SquareBrackets | ActorSource::Parentheses | ActorSource::BeforeColon => {
                let mut new_lines = Vec::new();
                for line in cue.text.split('\n') {
                    if let Some((lead, actor_raw, rest)) = extract_line_actor(line, source) {
                        found_in_cue.push(actor_raw.to_string());
                        let formatted = apply_actor_casing(actor_raw, casing);
                        match target {
                            ActorTarget::ActorField => {
                                if cue.actor.is_none() {
                                    cue.actor = Some(formatted);
                                }
                                new_lines.push(format!("{lead}{}", rest.trim_start()));
                            }
                            ActorTarget::Strip => {
                                new_lines.push(format!("{lead}{}", rest.trim_start()));
                            }
                            _ => {
                                new_lines.push(format!(
                                    "{lead}{}",
                                    format_actor_prefix(&formatted, target, rest.trim_start())
                                ));
                            }
                        }
                    } else {
                        new_lines.push(line.to_string());
                    }
                }
                cue.text = new_lines.join("\n");
            }
        }

        if !found_in_cue.is_empty() {
            res.actors.extend(found_in_cue);
        }
        if cue.text != before_text || cue.actor != before_actor {
            res.changed_cues += 1;
        }
    }
    res
}

fn extract_line_actor(line: &str, source: ActorSource) -> Option<(&str, &str, &str)> {
    let trimmed = line.trim_start();
    let (lead, body) = if let Some(after) = trimmed.strip_prefix("- ") {
        ("- ", after)
    } else {
        ("", trimmed)
    };
    match source {
        ActorSource::SquareBrackets => {
            let rest = body.strip_prefix('[')?;
            let end = rest.find(']')?;
            let actor = rest[..end].trim();
            let tail = &rest[end + 1..];
            if actor.is_empty() || tail.trim().is_empty() {
                None
            } else {
                Some((lead, actor, tail))
            }
        }
        ActorSource::Parentheses => {
            let rest = body.strip_prefix('(')?;
            let end = rest.find(')')?;
            let actor = rest[..end].trim();
            let tail = &rest[end + 1..];
            if actor.is_empty() || tail.trim().is_empty() {
                None
            } else {
                Some((lead, actor, tail))
            }
        }
        ActorSource::BeforeColon => {
            let (left, right) = body.split_once(':')?;
            let actor = left.trim();
            if actor.is_empty()
                || actor.len() > 32
                || right.trim().is_empty()
                || actor.contains('<')
                || actor.contains('{')
                || actor.chars().all(|c| c.is_ascii_digit())
            {
                return None;
            }
            Some((lead, actor, right))
        }
        ActorSource::ActorField => None,
    }
}

fn format_actor_prefix(actor: &str, target: ActorTarget, rest: &str) -> String {
    match target {
        ActorTarget::SquareBrackets => format!("[{actor}] {rest}"),
        ActorTarget::Parentheses => format!("({actor}) {rest}"),
        ActorTarget::BeforeColon => format!("{actor}: {rest}"),
        ActorTarget::ActorField | ActorTarget::Strip => rest.to_string(),
    }
}

fn apply_actor_casing(name: &str, casing: ActorCasing) -> String {
    match casing {
        ActorCasing::Keep => name.to_string(),
        ActorCasing::Upper => name.to_uppercase(),
        ActorCasing::Lower => name.to_lowercase(),
        ActorCasing::Title => name
            .split_whitespace()
            .map(|w| {
                let mut chars = w.chars();
                match chars.next() {
                    Some(first) => {
                        let mut s: String = first.to_uppercase().collect();
                        for c in chars {
                            for lc in c.to_lowercase() {
                                s.push(lc);
                            }
                        }
                        s
                    }
                    None => String::new(),
                }
            })
            .collect::<Vec<_>>()
            .join(" "),
    }
}

// ── Subtitle Diff (Compare Tool) ────────────────────────────────────────────────

/// Classification of a single row in [`SubtitleDiff`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffKind {
    /// Identical timing and text.
    Unchanged,
    /// Same cue slot with changed text and/or timing.
    Modified {
        /// Whether visible/markup text differs.
        text_changed: bool,
        /// Whether start or end timestamp differs.
        timing_changed: bool,
    },
    /// Cue present only in `right` (`b`).
    Added,
    /// Cue present only in `left` (`a`).
    Removed,
}

/// One aligned row in a [`SubtitleDiff`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffEntry {
    /// 1-based row index.
    pub index: usize,
    /// Difference kind.
    pub kind: DiffKind,
    /// Cue from `left` (`a`), if present.
    pub left: Option<Cue>,
    /// Cue from `right` (`b`), if present.
    pub right: Option<Cue>,
}

/// Structured comparison between two [`Subtitle`] documents.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SubtitleDiff {
    /// All aligned comparison entries.
    pub entries: Vec<DiffEntry>,
    /// Count of unchanged cues.
    pub unchanged: usize,
    /// Count of modified cues.
    pub modified: usize,
    /// Count of added cues.
    pub added: usize,
    /// Count of removed cues.
    pub removed: usize,
}

/// Compares two [`Subtitle`] documents cue-by-cue (suitable for Compare UI & translation QA).
pub fn diff_subtitles(left: &Subtitle, right: &Subtitle) -> SubtitleDiff {
    let max_len = left.cues.len().max(right.cues.len());
    let mut diff = SubtitleDiff {
        entries: Vec::with_capacity(max_len),
        ..Default::default()
    };

    for i in 0..max_len {
        let l = left.cues.get(i).cloned();
        let r = right.cues.get(i).cloned();
        let kind = match (&l, &r) {
            (Some(lc), Some(rc)) => {
                let text_changed = lc.text != rc.text;
                let timing_changed = lc.start != rc.start || lc.end != rc.end;
                if !text_changed && !timing_changed {
                    diff.unchanged += 1;
                    DiffKind::Unchanged
                } else {
                    diff.modified += 1;
                    DiffKind::Modified {
                        text_changed,
                        timing_changed,
                    }
                }
            }
            (None, Some(_)) => {
                diff.added += 1;
                DiffKind::Added
            }
            (Some(_), None) => {
                diff.removed += 1;
                DiffKind::Removed
            }
            (None, None) => unreachable!(),
        };
        diff.entries.push(DiffEntry {
            index: i + 1,
            kind,
            left: l,
            right: r,
        });
    }
    diff
}
