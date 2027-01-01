//! Batch **Multiple Replace** rule-pipeline engine (inspired by Subtitle Edit's
//! `MultipleReplace` / `MultipleSearchAndReplaceGroup`), with dry-run diff previews,
//! per-rule hit counters, Subtitle Edit XML import/export, and built-in cleanup presets.

use crate::error::{Result, SubError};
use crate::model::Subtitle;
use crate::regex::{
    Regex, RegexOptions, build_whole_word_pattern, escape_regex, fix_newline_pattern,
};
use crate::search::{RegexSearchOptions, replace_regex_in_text};

/// Matching semantics for a [`ReplaceRule`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ReplaceRuleKind {
    /// Case-insensitive literal text replacement.
    #[default]
    Normal,
    /// Case-sensitive literal text replacement.
    CaseSensitive,
    /// Regular expression replacement (linear-time PikeVM with `$1`, `${name}`, `\u \l \U \L \E`).
    RegularExpression,
    /// Whole-word case-insensitive replacement (exact `build_whole_word_pattern` boundaries).
    WholeWord,
}

impl ReplaceRuleKind {
    /// Canonical lowercase identifier.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::CaseSensitive => "case-sensitive",
            Self::RegularExpression => "regex",
            Self::WholeWord => "whole-word",
        }
    }

    /// Parses a rule kind identifier (case-insensitive, supporting Subtitle Edit XML names).
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().replace('_', "-").as_str() {
            "normal" | "literal" | "insensitive" => Some(Self::Normal),
            "case-sensitive" | "casesensitive" | "sensitive" => Some(Self::CaseSensitive),
            "regex" | "regularexpression" | "regular-expression" => Some(Self::RegularExpression),
            "whole-word" | "wholeword" => Some(Self::WholeWord),
            _ => None,
        }
    }

    fn to_se_xml(self) -> &'static str {
        match self {
            Self::Normal => "Normal",
            Self::CaseSensitive => "CaseSensitive",
            Self::RegularExpression => "RegularExpression",
            Self::WholeWord => "WholeWord",
        }
    }
}

/// One ordered find-and-replace rule inside a [`ReplaceGroup`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplaceRule {
    /// Whether this rule participates in execution.
    pub enabled: bool,
    /// Pattern or literal search text.
    pub find: String,
    /// Replacement template (supports `$1`/`${name}`/`\u`/`\l`/`\U`/`\L`/`\E` in regex mode).
    pub replace_with: String,
    /// Rule matching mode.
    pub kind: ReplaceRuleKind,
    /// Human-readable description shown in UIs and diff reports.
    pub description: String,
    /// Skip matches touching `<...>` HTML or `{...}` ASS markup tags.
    pub ignore_tags: bool,
}

impl ReplaceRule {
    /// Creates an enabled literal case-insensitive rule.
    pub fn normal(find: impl Into<String>, replace_with: impl Into<String>) -> Self {
        Self {
            enabled: true,
            find: find.into(),
            replace_with: replace_with.into(),
            kind: ReplaceRuleKind::Normal,
            description: String::new(),
            ignore_tags: false,
        }
    }

    /// Creates an enabled regex rule.
    pub fn regex(
        find: impl Into<String>,
        replace_with: impl Into<String>,
        description: impl Into<String>,
    ) -> Self {
        Self {
            enabled: true,
            find: find.into(),
            replace_with: replace_with.into(),
            kind: ReplaceRuleKind::RegularExpression,
            description: description.into(),
            ignore_tags: false,
        }
    }

    /// Creates an enabled whole-word rule.
    pub fn whole_word(
        find: impl Into<String>,
        replace_with: impl Into<String>,
        description: impl Into<String>,
    ) -> Self {
        Self {
            enabled: true,
            find: find.into(),
            replace_with: replace_with.into(),
            kind: ReplaceRuleKind::WholeWord,
            description: description.into(),
            ignore_tags: false,
        }
    }
}

/// A named toggleable group of [`ReplaceRule`]s (matching Subtitle Edit's rule groups).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplaceGroup {
    /// Display name of the group (e.g. `"Persian Cleanup"`, `"OCR Fixes"`).
    pub name: String,
    /// Whether this entire group is enabled.
    pub enabled: bool,
    /// Ordered list of rules executed sequentially.
    pub rules: Vec<ReplaceRule>,
}

/// Per-rule match statistics recorded in [`MultipleReplaceReport`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleHitCount {
    /// Group name containing this rule.
    pub group_name: String,
    /// 0-based rule index within its group.
    pub rule_index: usize,
    /// Rule description (or `find` pattern when description is empty).
    pub label: String,
    /// Number of replacements performed by this rule.
    pub hits: usize,
}

/// Per-cue before/after diff entry recorded in [`MultipleReplaceReport`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplaceChange {
    /// 0-based index into `sub.cues`.
    pub cue_index: usize,
    /// 1-based cue number.
    pub cue_number: usize,
    /// Text before running the pipeline.
    pub before: String,
    /// Text after running the pipeline.
    pub after: String,
    /// Labels of rules that modified this cue.
    pub applied_rules: Vec<String>,
}

/// Detailed audit report produced by [`MultipleReplaceSet::apply`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MultipleReplaceReport {
    /// Total number of individual replacements performed across all cues and rules.
    pub total_replacements: usize,
    /// Number of cues whose text changed.
    pub cues_changed: usize,
    /// Hit counts for every enabled rule evaluated.
    pub rule_hits: Vec<RuleHitCount>,
    /// Detailed before/after diff for every modified cue.
    pub changes: Vec<ReplaceChange>,
}

/// A complete collection of [`ReplaceGroup`]s that can be executed sequentially with
/// dry-run diff previews and imported/exported as Subtitle Edit XML.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MultipleReplaceSet {
    /// Ordered groups of replacement rules.
    pub groups: Vec<ReplaceGroup>,
}

struct CompiledRule<'a> {
    group_name: &'a str,
    rule_index: usize,
    label: String,
    regex: Regex,
    replacement: String,
    is_regex_template: bool,
    ignore_tags: bool,
    hits: usize,
}

impl MultipleReplaceSet {
    /// Creates an empty rule set.
    pub fn new() -> Self {
        Self { groups: Vec::new() }
    }

    /// Creates a rule set containing a single enabled group with `rules`.
    pub fn from_rules(group_name: impl Into<String>, rules: Vec<ReplaceRule>) -> Self {
        Self {
            groups: vec![ReplaceGroup {
                name: group_name.into(),
                enabled: true,
                rules,
            }],
        }
    }

    /// Built-in preset for common English/international subtitle cleanup (ellipses, spaces,
    /// HTML underline to ASS underline, etc.).
    pub fn preset_common_cleanup() -> Self {
        Self::from_rules(
            "Common Cleanup",
            vec![
                ReplaceRule::regex(r"(?:…|\.{4,})", "...", "Normalize ellipses"),
                ReplaceRule::regex(r"[ \t]{2,}", " ", "Collapse repeated spaces"),
                ReplaceRule::regex(r"[ \t]+$", "", "Strip trailing spaces"),
                ReplaceRule::regex(r"^[ \t]+", "", "Strip leading spaces"),
            ],
        )
    }

    /// Built-in preset for Persian (Farsi) subtitle typography cleanup using linear-time
    /// regex & lookaround assertions.
    pub fn preset_persian_cleanup() -> Self {
        Self::from_rules(
            "Persian Cleanup",
            vec![
                ReplaceRule::regex("ي", "ی", "Arabic yeh to Persian yeh"),
                ReplaceRule::regex("ك", "ک", "Arabic kaf to Persian kaf"),
                ReplaceRule::regex(r"(?<=[\u0600-\u06FF]) +(?=[،؛؟!.:])", "", "Remove space before Persian punctuation"),
                ReplaceRule::regex(r"(?<=\bمی) (?=[\u0600-\u06FF]{2,})", "\u{200C}", "Insert ZWNJ after می prefix"),
                ReplaceRule::regex(r"(?<=\bنمی) (?=[\u0600-\u06FF]{2,})", "\u{200C}", "Insert ZWNJ after نمی prefix"),
                ReplaceRule::regex(r"(?<=[\u0600-\u06FF]) (?=ها(?:ی|یی|یم|یت|یش|یمان|یتان|یشان)?\b)", "\u{200C}", "Insert ZWNJ before plural ها"),
            ],
        )
    }

    /// Compiles every enabled rule and runs them sequentially across `sub`.
    ///
    /// When `dry_run` is `true`, `sub` is NOT mutated, while the full [`MultipleReplaceReport`]
    /// (with every cue's `before`/`after` diff and per-rule hit counts) is still returned.
    pub fn apply(&self, sub: &mut Subtitle, dry_run: bool) -> Result<MultipleReplaceReport> {
        // 1. Pre-compile every active rule (fail fast with exact group/rule diagnostics).
        let mut compiled: Vec<CompiledRule<'_>> = Vec::new();
        for group in &self.groups {
            if !group.enabled {
                continue;
            }
            for (rule_index, rule) in group.rules.iter().enumerate() {
                if !rule.enabled || rule.find.is_empty() {
                    continue;
                }
                let (pattern, opts, is_regex_template) = match rule.kind {
                    ReplaceRuleKind::Normal => (
                        escape_regex(&fix_newline_pattern(&rule.find)),
                        RegexOptions {
                            case_insensitive: true,
                            multiline: true,
                            dot_all: false,
                        },
                        false,
                    ),
                    ReplaceRuleKind::CaseSensitive => (
                        escape_regex(&fix_newline_pattern(&rule.find)),
                        RegexOptions {
                            case_insensitive: false,
                            multiline: true,
                            dot_all: false,
                        },
                        false,
                    ),
                    ReplaceRuleKind::WholeWord => (
                        build_whole_word_pattern(&fix_newline_pattern(&rule.find)),
                        RegexOptions {
                            case_insensitive: true,
                            multiline: true,
                            dot_all: false,
                        },
                        false,
                    ),
                    ReplaceRuleKind::RegularExpression => (
                        fix_newline_pattern(&rule.find),
                        RegexOptions {
                            case_insensitive: false,
                            multiline: true,
                            dot_all: false,
                        },
                        true,
                    ),
                };

                let regex = Regex::with_options(&pattern, opts).map_err(|e| {
                    SubError::InvalidArgument(format!(
                        "multiple_replace group '{}' rule #{}: {e}",
                        group.name,
                        rule_index + 1
                    ))
                })?;

                let replacement = if is_regex_template {
                    rule.replace_with.clone()
                } else {
                    // Escape `$` and `\` so literal rules never expand `$1` or `\u` unexpectedly.
                    escape_literal_replacement(&fix_newline_pattern(&rule.replace_with))
                };

                let label = if rule.description.trim().is_empty() {
                    rule.find.clone()
                } else {
                    rule.description.clone()
                };

                compiled.push(CompiledRule {
                    group_name: &group.name,
                    rule_index,
                    label,
                    regex,
                    replacement,
                    is_regex_template,
                    ignore_tags: rule.ignore_tags,
                    hits: 0,
                });
            }
        }

        let mut report = MultipleReplaceReport::default();

        // 2. Apply compiled rules cue-by-cue.
        for (cue_index, cue) in sub.cues.iter_mut().enumerate() {
            let before = cue.text.clone();
            let mut current = before.clone();
            let mut applied_rules = Vec::new();

            for cr in &mut compiled {
                let search_opts = RegexSearchOptions {
                    case_sensitive: true, // already baked into compiled `cr.regex`
                    multiline: true,
                    dot_all: false,
                    ignore_tags: cr.ignore_tags,
                    max_replacements_per_cue: None,
                };
                let (next, count) =
                    replace_regex_in_text(&current, &cr.regex, &cr.replacement, &search_opts);
                let _ = cr.is_regex_template;
                if count > 0 {
                    cr.hits += count;
                    report.total_replacements += count;
                    if next != current {
                        applied_rules.push(cr.label.clone());
                        current = next;
                    }
                }
            }

            if current != before {
                report.cues_changed += 1;
                report.changes.push(ReplaceChange {
                    cue_index,
                    cue_number: cue.number,
                    before,
                    after: current.clone(),
                    applied_rules,
                });
                if !dry_run {
                    cue.text = current;
                }
            }
        }

        report.rule_hits = compiled
            .into_iter()
            .map(|cr| RuleHitCount {
                group_name: cr.group_name.to_string(),
                rule_index: cr.rule_index,
                label: cr.label,
                hits: cr.hits,
            })
            .collect();

        Ok(report)
    }

    /// Parses Subtitle Edit's XML rule-group export format (`<Group>...</Group>` containing
    /// `<MultipleSearchAndReplaceItem>` elements).
    pub fn from_subtitle_edit_xml(xml: &str) -> Self {
        let mut set = Self::new();
        let mut rest = xml;
        while let Some(g_start) = rest.find("<Group>") {
            let after = &rest[g_start + 7..];
            let Some(g_end) = after.find("</Group>") else {
                break;
            };
            let g_body = &after[..g_end];
            rest = &after[g_end + 8..];

            let name = extract_xml_tag(g_body, "Name").unwrap_or_else(|| "Default".into());
            let enabled = extract_xml_tag(g_body, "Enabled")
                .map(|v| !v.eq_ignore_ascii_case("false"))
                .unwrap_or(true);

            let mut rules = Vec::new();
            let mut item_rest = g_body;
            while let Some(i_start) = item_rest.find("<MultipleSearchAndReplaceItem>") {
                let i_after = &item_rest[i_start + 30..];
                let Some(i_end) = i_after.find("</MultipleSearchAndReplaceItem>") else {
                    break;
                };
                let ib = &i_after[..i_end];
                item_rest = &i_after[i_end + 31..];

                let r_enabled = extract_xml_tag(ib, "Enabled")
                    .map(|v| !v.eq_ignore_ascii_case("false"))
                    .unwrap_or(true);
                let find = extract_xml_tag(ib, "FindWhat").unwrap_or_default();
                let replace_with = extract_xml_tag(ib, "ReplaceWith").unwrap_or_default();
                let kind = extract_xml_tag(ib, "SearchType")
                    .and_then(|s| ReplaceRuleKind::parse(&s))
                    .unwrap_or(ReplaceRuleKind::Normal);
                let description = extract_xml_tag(ib, "Description").unwrap_or_default();
                let ignore_tags = extract_xml_tag(ib, "IgnoreTags")
                    .map(|v| v.eq_ignore_ascii_case("true"))
                    .unwrap_or(false);

                if !find.is_empty() {
                    rules.push(ReplaceRule {
                        enabled: r_enabled,
                        find,
                        replace_with,
                        kind,
                        description,
                        ignore_tags,
                    });
                }
            }

            set.groups.push(ReplaceGroup {
                name,
                enabled,
                rules,
            });
        }
        set
    }

    /// Exports this [`MultipleReplaceSet`] in Subtitle Edit-compatible XML format.
    pub fn to_subtitle_edit_xml(&self) -> String {
        let mut out = String::from("<Settings>\n  <MultipleSearchAndReplaceList>\n");
        for g in &self.groups {
            out.push_str("    <Group>\n");
            out.push_str(&format!("      <Name>{}</Name>\n", escape_xml(&g.name)));
            out.push_str(&format!(
                "      <Enabled>{}</Enabled>\n",
                if g.enabled { "True" } else { "False" }
            ));
            for r in &g.rules {
                out.push_str("      <MultipleSearchAndReplaceItem>\n");
                out.push_str(&format!(
                    "        <Enabled>{}</Enabled>\n",
                    if r.enabled { "True" } else { "False" }
                ));
                out.push_str(&format!(
                    "        <FindWhat>{}</FindWhat>\n",
                    escape_xml(&r.find)
                ));
                out.push_str(&format!(
                    "        <ReplaceWith>{}</ReplaceWith>\n",
                    escape_xml(&r.replace_with)
                ));
                out.push_str(&format!(
                    "        <SearchType>{}</SearchType>\n",
                    r.kind.to_se_xml()
                ));
                out.push_str(&format!(
                    "        <Description>{}</Description>\n",
                    escape_xml(&r.description)
                ));
                if r.ignore_tags {
                    out.push_str("        <IgnoreTags>True</IgnoreTags>\n");
                }
                out.push_str("      </MultipleSearchAndReplaceItem>\n");
            }
            out.push_str("    </Group>\n");
        }
        out.push_str("  </MultipleSearchAndReplaceList>\n</Settings>\n");
        out
    }
}

fn escape_literal_replacement(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '$' => out.push_str("$$"),
            '\\' => out.push_str("\\\\"),
            other => out.push(other),
        }
    }
    out
}

fn extract_xml_tag(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let s = xml.find(&open)?;
    let rest = &xml[s + open.len()..];
    let e = rest.find(&close)?;
    Some(unescape_xml(&rest[..e]))
}

fn escape_xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn unescape_xml(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}
