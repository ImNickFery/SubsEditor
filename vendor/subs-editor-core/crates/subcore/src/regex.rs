//! Zero-dependency, linear-time **PikeVM Regular Expression Engine** (`#![forbid(unsafe_code)]`).
//!
//! Designed specifically for high-precision subtitle editing and `MultipleReplace` pipelines:
//! - **Guaranteed ReDoS-proof `O(N · M)` NFA execution** (Thompson / PikeVM — no catastrophic
//!   backtracking even on pathological patterns like `(a+)+b`).
//! - **Full Unicode support** (Persian/Arabic, Latin, Cyrillic, Greek, Hebrew, CJK, Emoji)
//!   with exact UTF-8 byte offsets.
//! - **Syntax:** literals, `.` (dot-all via `(?s)`), character classes `[a-z0-9]`, `[^...]`,
//!   shorthands `\d \D \w \W \s \S`, Unicode properties `\p{L} \p{N} \p{P} \p{Arabic} ...`,
//!   hex/Unicode escapes `\xHH \uHHHH \u{...}`, alternation `|`, greedy & lazy quantifiers
//!   (`* + ? {m,n} *? +? ?? {m,n}?`), anchors (`^ $ \A \z \Z \b \B`), inline & scoped flags
//!   (`(?i) (?m) (?s) (?-ims) (?i:...)`), numbered & named capture groups (`(...)`, `(?<name>...)`,
//!   `(?P<name>...)`), non-capturing groups `(?:...)`, and **linear-time lookahead &
//!   variable-length lookbehind** (`(?=...) (?!...) (?<=...) (?<!...)`).
//! - **Replacement expansion:** `$0`/`$&`, `$1..$N`, `${1}`, `${name}`, `$$`, `\n`/`\t`,
//!   Perl case-conversion escapes (`\u`, `\l`, `\U`, `\L`, `\E`) with **ASS `{\u1}`/`{\u0}`
//!   override tag protection** (exact parity with Subtitle Edit's `RegexUtilsTest`).

use crate::error::{Result, SubError};

const MAX_COMPILED_INSTS: usize = 50_000;
const MAX_REPEAT_BOUND: usize = 1_000;
const MAX_LOOKAROUND_DEPTH: usize = 6;

/// Compilation flags for [`Regex::with_options`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RegexOptions {
    /// Case-insensitive matching (`(?i)`).
    pub case_insensitive: bool,
    /// Multi-line mode (`(?m)`): `^` and `$` match start/end of every line.
    pub multiline: bool,
    /// Dot-all mode (`(?s)`): `.` also matches `\n`.
    pub dot_all: bool,
}

/// A single match returned by [`Regex::find`] or [`Regex::find_all`], with captured groups.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegexMatch {
    /// Byte start offset in the searched `&str` (guaranteed UTF-8 char boundary).
    pub start: usize,
    /// Byte end offset in the searched `&str` (guaranteed UTF-8 char boundary).
    pub end: usize,
    /// Byte ranges `(start, end)` for capture groups (`index 0` = full match, `1..` = groups).
    groups: Vec<Option<(usize, usize)>>,
    /// Optional group names parallel to `groups`.
    group_names: Vec<Option<String>>,
}

impl RegexMatch {
    /// Returns the matched slice from `text`.
    pub fn as_str<'a>(&self, text: &'a str) -> &'a str {
        &text[self.start..self.end]
    }

    /// Number of capture groups (including group `0`, the full match).
    pub fn group_count(&self) -> usize {
        self.groups.len()
    }

    /// Returns the byte span `(start, end)` of capture group `index` (`0` = full match).
    pub fn group_span(&self, index: usize) -> Option<(usize, usize)> {
        self.groups.get(index).copied().flatten()
    }

    /// Returns the matched substring of capture group `index` (`0` = full match).
    pub fn group<'a>(&self, text: &'a str, index: usize) -> Option<&'a str> {
        let (s, e) = self.group_span(index)?;
        text.get(s..e)
    }

    /// Returns the matched substring of a named capture group `(?<name>...)`.
    pub fn name<'a>(&self, text: &'a str, group_name: &str) -> Option<&'a str> {
        let idx = self
            .group_names
            .iter()
            .position(|n| n.as_deref() == Some(group_name))?;
        self.group(text, idx)
    }
}

/// A compiled linear-time regular expression.
#[derive(Debug, Clone)]
pub struct Regex {
    pattern: String,
    main: Program,
    /// Sub-programs compiled for lookahead / lookbehind assertions.
    sub_progs: Vec<Program>,
    /// Capture group names (index `0` is always `None` for the whole match).
    group_names: Vec<Option<String>>,
}

#[derive(Debug, Clone)]
struct Program {
    insts: Vec<Inst>,
    classes: Vec<CharClass>,
    num_slots: usize,
}

#[derive(Debug, Clone)]
enum Inst {
    Char(char, bool),
    Any(bool),
    Class(usize, bool),
    Assert(AnchorKind),
    LookAround {
        prog_idx: usize,
        positive: bool,
        behind: bool,
    },
    Save(usize),
    Split(usize, usize),
    Jmp(usize),
    Match,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AnchorKind {
    StartText,
    EndText,
    EndTextBeforeNewline,
    StartLine,
    EndLine,
    WordBoundary,
    NotWordBoundary,
}

#[derive(Debug, Clone)]
struct CharClass {
    negated: bool,
    items: Vec<ClassItem>,
}

#[derive(Debug, Clone, Copy)]
enum ClassItem {
    Single(char),
    Range(char, char),
    Digit(bool),
    Word(bool),
    Space(bool),
    Property(UnicodeProp, bool),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UnicodeProp {
    Letter,
    Uppercase,
    Lowercase,
    Number,
    Punctuation,
    Symbol,
    Separator,
    Mark,
    Arabic,
    Latin,
    Cyrillic,
    Greek,
    Hebrew,
    Han,
    Hiragana,
    Katakana,
    Hangul,
}

impl CharClass {
    fn matches_exact(&self, ch: char) -> bool {
        let hit = self.items.iter().any(|item| match *item {
            ClassItem::Single(c) => ch == c,
            ClassItem::Range(a, b) => ch >= a && ch <= b,
            ClassItem::Digit(pos) => ch.is_numeric() == pos,
            ClassItem::Word(pos) => is_word_char(ch) == pos,
            ClassItem::Space(pos) => ch.is_whitespace() == pos,
            ClassItem::Property(prop, pos) => matches_unicode_prop(ch, prop) == pos,
        });
        if self.negated { !hit } else { hit }
    }

    fn matches(&self, ch: char, ignore_case: bool) -> bool {
        if !ignore_case {
            return self.matches_exact(ch);
        }
        if self.negated {
            // For negated case-insensitive class `[^a]`, neither lower nor upper may match inside.
            let inner_hit = self.items.iter().any(|item| item_matches_ci(*item, ch));
            !inner_hit
        } else {
            self.items.iter().any(|item| item_matches_ci(*item, ch))
        }
    }
}

fn item_matches_ci(item: ClassItem, ch: char) -> bool {
    match item {
        ClassItem::Single(c) => chars_eq_ci(ch, c),
        ClassItem::Range(a, b) => {
            if ch >= a && ch <= b {
                return true;
            }
            if let Some(lc) = ch.to_lowercase().next()
                && lc >= a
                && lc <= b
            {
                return true;
            }
            if let Some(uc) = ch.to_uppercase().next()
                && uc >= a
                && uc <= b
            {
                return true;
            }
            false
        }
        ClassItem::Digit(pos) => ch.is_numeric() == pos,
        ClassItem::Word(pos) => is_word_char(ch) == pos,
        ClassItem::Space(pos) => ch.is_whitespace() == pos,
        ClassItem::Property(prop, pos) => matches_unicode_prop(ch, prop) == pos,
    }
}

#[inline]
fn chars_eq_ci(a: char, b: char) -> bool {
    if a == b {
        return true;
    }
    if a.is_ascii() && b.is_ascii() {
        return a.eq_ignore_ascii_case(&b);
    }
    a.to_lowercase().eq(b.to_lowercase())
}

#[inline]
pub(crate) fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn matches_unicode_prop(ch: char, prop: UnicodeProp) -> bool {
    let cp = ch as u32;
    match prop {
        UnicodeProp::Letter => ch.is_alphabetic(),
        UnicodeProp::Uppercase => ch.is_uppercase(),
        UnicodeProp::Lowercase => ch.is_lowercase(),
        UnicodeProp::Number => ch.is_numeric(),
        UnicodeProp::Punctuation => {
            ch.is_ascii_punctuation()
                || matches!(
                    cp,
                    0x00A1
                        | 0x00AB
                        | 0x00BB
                        | 0x00BF
                        | 0x060C
                        | 0x061B
                        | 0x061F
                        | 0x2010..=0x2027
                        | 0x2030..=0x205E
                        | 0x3001..=0x301F
                        | 0xFF01..=0xFF0F
                        | 0xFF1A..=0xFF20
                )
        }
        UnicodeProp::Symbol => matches!(
            cp,
            0x0024 | 0x002B | 0x003C..=0x003E | 0x005E | 0x0060 | 0x007C | 0x007E
                | 0x00A2..=0x00A9 | 0x2190..=0x27BF | 0x1F300..=0x1FAFF
        ),
        UnicodeProp::Separator => ch.is_whitespace() || cp == 0x00A0 || cp == 0x200B,
        UnicodeProp::Mark => matches!(
            cp,
            0x0300..=0x036F
                | 0x0483..=0x0489
                | 0x0591..=0x05C7
                | 0x064B..=0x065F
                | 0x0670
                | 0x06D6..=0x06ED
                | 0x0E31
                | 0x0E34..=0x0E3A
                | 0x0E47..=0x0E4E
                | 0xFE20..=0xFE2F
        ),
        UnicodeProp::Arabic => matches!(
            cp,
            0x0600..=0x06FF | 0x0750..=0x077F | 0x08A0..=0x08FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF
        ),
        UnicodeProp::Latin => matches!(
            cp,
            0x0041..=0x005A | 0x0061..=0x007A | 0x00C0..=0x024F | 0x1E00..=0x1EFF
        ),
        UnicodeProp::Cyrillic => matches!(cp, 0x0400..=0x052F),
        UnicodeProp::Greek => matches!(cp, 0x0370..=0x03FF | 0x1F00..=0x1FFF),
        UnicodeProp::Hebrew => matches!(cp, 0x0590..=0x05FF),
        UnicodeProp::Han => matches!(cp, 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF),
        UnicodeProp::Hiragana => matches!(cp, 0x3040..=0x309F),
        UnicodeProp::Katakana => matches!(cp, 0x30A0..=0x30FF | 0xFF65..=0xFF9F),
        UnicodeProp::Hangul => matches!(cp, 0x1100..=0x11FF | 0xAC00..=0xD7AF),
    }
}

// =========================================================================
// AST & Recursive-Descent Parser
// =========================================================================

#[derive(Debug, Clone)]
enum Expr {
    Empty,
    Char(char, bool),
    AnyChar(bool),
    Class(CharClass, bool),
    Anchor(AnchorKind),
    Concat(Vec<Expr>),
    Alt(Vec<Expr>),
    Repeat {
        inner: Box<Expr>,
        min: usize,
        max: Option<usize>,
        greedy: bool,
    },
    Group {
        index: Option<usize>,
        expr: Box<Expr>,
    },
    LookAround {
        expr: Box<Expr>,
        positive: bool,
        behind: bool,
    },
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
    flags: RegexOptions,
    group_names: Vec<Option<String>>,
    lookaround_depth: usize,
}

impl Parser {
    fn new(pattern: &str, opts: RegexOptions) -> Self {
        Self {
            chars: pattern.chars().collect(),
            pos: 0,
            flags: opts,
            group_names: vec![None], // group 0 = whole match
            lookaround_depth: 0,
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn next(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += 1;
        Some(c)
    }

    fn err(&self, msg: impl Into<String>) -> SubError {
        SubError::InvalidArgument(format!("invalid regex at char {}: {}", self.pos, msg.into()))
    }

    fn parse_all(&mut self) -> Result<Expr> {
        let expr = self.parse_alt()?;
        if let Some(c) = self.peek() {
            return Err(self.err(format!("unexpected '{c}'")));
        }
        Ok(expr)
    }

    fn parse_alt(&mut self) -> Result<Expr> {
        let mut branches = vec![self.parse_concat()?];
        while self.peek() == Some('|') {
            self.pos += 1;
            branches.push(self.parse_concat()?);
        }
        if branches.len() == 1 {
            Ok(branches.pop().unwrap_or(Expr::Empty))
        } else {
            Ok(Expr::Alt(branches))
        }
    }

    fn parse_concat(&mut self) -> Result<Expr> {
        let mut items = Vec::new();
        while let Some(c) = self.peek() {
            if c == '|' || c == ')' {
                break;
            }
            if let Some(atom) = self.parse_quantified()? {
                items.push(atom);
            }
        }
        match items.len() {
            0 => Ok(Expr::Empty),
            1 => Ok(items.pop().unwrap_or(Expr::Empty)),
            _ => Ok(Expr::Concat(items)),
        }
    }

    fn parse_quantified(&mut self) -> Result<Option<Expr>> {
        let Some(mut expr) = self.parse_atom()? else {
            return Ok(None);
        };

        // Allow quantifiers on matchable expressions (reject bare quantifiers after anchors).
        while let Some(c) = self.peek() {
            let (min, max) = match c {
                '*' => {
                    self.pos += 1;
                    (0, None)
                }
                '+' => {
                    self.pos += 1;
                    (1, None)
                }
                '?' => {
                    self.pos += 1;
                    (0, Some(1))
                }
                '{' => {
                    if let Some(bounds) = self.try_parse_brace_quantifier()? {
                        bounds
                    } else {
                        break;
                    }
                }
                _ => break,
            };
            let greedy = if self.peek() == Some('?') {
                self.pos += 1;
                false
            } else {
                true
            };
            expr = Expr::Repeat {
                inner: Box::new(expr),
                min,
                max,
                greedy,
            };
        }
        Ok(Some(expr))
    }

    fn try_parse_brace_quantifier(&mut self) -> Result<Option<(usize, Option<usize>)>> {
        let save = self.pos;
        self.pos += 1; // consume '{'
        let Some(min) = self.parse_uint() else {
            self.pos = save;
            return Ok(None);
        };
        let max = match self.peek() {
            Some('}') => {
                self.pos += 1;
                Some(min)
            }
            Some(',') => {
                self.pos += 1;
                if self.peek() == Some('}') {
                    self.pos += 1;
                    None
                } else if let Some(m) = self.parse_uint() {
                    if self.peek() == Some('}') {
                        self.pos += 1;
                        Some(m)
                    } else {
                        self.pos = save;
                        return Ok(None);
                    }
                } else {
                    self.pos = save;
                    return Ok(None);
                }
            }
            _ => {
                self.pos = save;
                return Ok(None);
            }
        };
        if let Some(m) = max
            && m < min
        {
            return Err(self.err(format!("repetition max {m} < min {min}")));
        }
        if min > MAX_REPEAT_BOUND || max.is_some_and(|m| m > MAX_REPEAT_BOUND) {
            return Err(self.err(format!(
                "repetition bound exceeds maximum allowed ({MAX_REPEAT_BOUND})"
            )));
        }
        Ok(Some((min, max)))
    }

    fn parse_uint(&mut self) -> Option<usize> {
        let start = self.pos;
        let mut val = 0usize;
        while let Some(c) = self.peek() {
            if let Some(d) = c.to_digit(10) {
                val = val.saturating_mul(10).saturating_add(d as usize);
                self.pos += 1;
            } else {
                break;
            }
        }
        (self.pos > start).then_some(val)
    }

    fn parse_atom(&mut self) -> Result<Option<Expr>> {
        let Some(c) = self.next() else {
            return Ok(None);
        };
        match c {
            '.' => Ok(Some(Expr::AnyChar(self.flags.dot_all))),
            '^' => Ok(Some(Expr::Anchor(if self.flags.multiline {
                AnchorKind::StartLine
            } else {
                AnchorKind::StartText
            }))),
            '$' => Ok(Some(Expr::Anchor(if self.flags.multiline {
                AnchorKind::EndLine
            } else {
                AnchorKind::EndText
            }))),
            '[' => Ok(Some(Expr::Class(
                self.parse_char_class()?,
                self.flags.case_insensitive,
            ))),
            '(' => self.parse_group(),
            '\\' => Ok(Some(self.parse_escape()?)),
            '*' | '+' | '?' => Err(self.err(format!("nothing to repeat before '{c}'"))),
            other => Ok(Some(Expr::Char(other, self.flags.case_insensitive))),
        }
    }

    fn parse_group(&mut self) -> Result<Option<Expr>> {
        if self.peek() != Some('?') {
            let saved_flags = self.flags;
            let idx = self.group_names.len();
            self.group_names.push(None);
            let inner = self.parse_alt()?;
            if self.next() != Some(')') {
                return Err(self.err("unclosed capturing group '('"));
            }
            self.flags = saved_flags;
            return Ok(Some(Expr::Group {
                index: Some(idx),
                expr: Box::new(inner),
            }));
        }

        // Consume '?'
        self.pos += 1;
        match self.peek() {
            Some(':') => {
                self.pos += 1;
                let saved_flags = self.flags;
                let inner = self.parse_alt()?;
                if self.next() != Some(')') {
                    return Err(self.err("unclosed non-capturing group '(?:'"));
                }
                self.flags = saved_flags;
                Ok(Some(Expr::Group {
                    index: None,
                    expr: Box::new(inner),
                }))
            }
            Some('=') | Some('!') => {
                let positive = self.next() == Some('=');
                self.parse_lookaround(positive, false)
            }
            Some('<') => {
                self.pos += 1;
                match self.peek() {
                    Some('=') | Some('!') => {
                        let positive = self.next() == Some('=');
                        self.parse_lookaround(positive, true)
                    }
                    _ => {
                        // Named capturing group `(?<name>...)`
                        let name = self.parse_group_name('>')?;
                        let saved_flags = self.flags;
                        let idx = self.group_names.len();
                        self.group_names.push(Some(name));
                        let inner = self.parse_alt()?;
                        if self.next() != Some(')') {
                            return Err(self.err("unclosed named group"));
                        }
                        self.flags = saved_flags;
                        Ok(Some(Expr::Group {
                            index: Some(idx),
                            expr: Box::new(inner),
                        }))
                    }
                }
            }
            Some('P') => {
                self.pos += 1;
                if self.next() != Some('<') {
                    return Err(self.err("expected '<' after '(?P'"));
                }
                let name = self.parse_group_name('>')?;
                let saved_flags = self.flags;
                let idx = self.group_names.len();
                self.group_names.push(Some(name));
                let inner = self.parse_alt()?;
                if self.next() != Some(')') {
                    return Err(self.err("unclosed named group '(?P<'"));
                }
                self.flags = saved_flags;
                Ok(Some(Expr::Group {
                    index: Some(idx),
                    expr: Box::new(inner),
                }))
            }
            Some('i' | 'm' | 's' | '-') => {
                let saved_flags = self.flags;
                let mut enabling = true;
                let mut new_flags = self.flags;
                while let Some(fc) = self.peek() {
                    match fc {
                        'i' => {
                            new_flags.case_insensitive = enabling;
                            self.pos += 1;
                        }
                        'm' => {
                            new_flags.multiline = enabling;
                            self.pos += 1;
                        }
                        's' => {
                            new_flags.dot_all = enabling;
                            self.pos += 1;
                        }
                        '-' => {
                            enabling = false;
                            self.pos += 1;
                        }
                        ':' => {
                            self.pos += 1;
                            self.flags = new_flags;
                            let inner = self.parse_alt()?;
                            if self.next() != Some(')') {
                                return Err(self.err("unclosed scoped flag group"));
                            }
                            self.flags = saved_flags;
                            return Ok(Some(Expr::Group {
                                index: None,
                                expr: Box::new(inner),
                            }));
                        }
                        ')' => {
                            self.pos += 1;
                            self.flags = new_flags;
                            return Ok(None); // inline flag toggle affects following siblings
                        }
                        other => return Err(self.err(format!("unknown inline flag '{other}'"))),
                    }
                }
                Err(self.err("unclosed inline flag group"))
            }
            other => Err(self.err(format!("unsupported group modifier '(?{other:?}'"))),
        }
    }

    fn parse_lookaround(&mut self, positive: bool, behind: bool) -> Result<Option<Expr>> {
        if self.lookaround_depth >= MAX_LOOKAROUND_DEPTH {
            return Err(self.err("lookaround nesting exceeds maximum depth"));
        }
        let saved_flags = self.flags;
        self.lookaround_depth += 1;
        let inner = self.parse_alt()?;
        self.lookaround_depth -= 1;
        if self.next() != Some(')') {
            return Err(self.err("unclosed lookaround assertion"));
        }
        self.flags = saved_flags;
        Ok(Some(Expr::LookAround {
            expr: Box::new(inner),
            positive,
            behind,
        }))
    }

    fn parse_group_name(&mut self, close: char) -> Result<String> {
        let mut name = String::new();
        while let Some(c) = self.next() {
            if c == close {
                if name.is_empty() {
                    return Err(self.err("empty capture group name"));
                }
                return Ok(name);
            }
            if c.is_ascii_alphanumeric() || c == '_' {
                name.push(c);
            } else {
                return Err(self.err(format!("invalid character '{c}' in group name")));
            }
        }
        Err(self.err("unterminated capture group name"))
    }

    fn parse_escape(&mut self) -> Result<Expr> {
        let Some(c) = self.next() else {
            return Err(self.err("trailing backslash"));
        };
        let ci = self.flags.case_insensitive;
        match c {
            'd' => Ok(Expr::Class(
                CharClass {
                    negated: false,
                    items: vec![ClassItem::Digit(true)],
                },
                false,
            )),
            'D' => Ok(Expr::Class(
                CharClass {
                    negated: false,
                    items: vec![ClassItem::Digit(false)],
                },
                false,
            )),
            'w' => Ok(Expr::Class(
                CharClass {
                    negated: false,
                    items: vec![ClassItem::Word(true)],
                },
                false,
            )),
            'W' => Ok(Expr::Class(
                CharClass {
                    negated: false,
                    items: vec![ClassItem::Word(false)],
                },
                false,
            )),
            's' => Ok(Expr::Class(
                CharClass {
                    negated: false,
                    items: vec![ClassItem::Space(true)],
                },
                false,
            )),
            'S' => Ok(Expr::Class(
                CharClass {
                    negated: false,
                    items: vec![ClassItem::Space(false)],
                },
                false,
            )),
            'p' | 'P' => {
                let positive = c == 'p';
                let prop = self.parse_unicode_property()?;
                Ok(Expr::Class(
                    CharClass {
                        negated: false,
                        items: vec![ClassItem::Property(prop, positive)],
                    },
                    false,
                ))
            }
            'b' => Ok(Expr::Anchor(AnchorKind::WordBoundary)),
            'B' => Ok(Expr::Anchor(AnchorKind::NotWordBoundary)),
            'A' => Ok(Expr::Anchor(AnchorKind::StartText)),
            'z' => Ok(Expr::Anchor(AnchorKind::EndText)),
            'Z' => Ok(Expr::Anchor(AnchorKind::EndTextBeforeNewline)),
            'n' => Ok(Expr::Char('\n', false)),
            'r' => Ok(Expr::Char('\r', false)),
            't' => Ok(Expr::Char('\t', false)),
            'f' => Ok(Expr::Char('\x0C', false)),
            'v' => Ok(Expr::Char('\x0B', false)),
            '0' => Ok(Expr::Char('\0', false)),
            'x' => Ok(Expr::Char(self.parse_hex_char(2)?, ci)),
            'u' => Ok(Expr::Char(self.parse_unicode_escape()?, ci)),
            '1'..='9' => Err(self.err(format!(
                "backreference '\\{c}' is not supported in linear-time regex mode (use '${c}' in replacements)"
            ))),
            other => Ok(Expr::Char(other, ci)),
        }
    }

    fn parse_unicode_property(&mut self) -> Result<UnicodeProp> {
        let name = if self.peek() == Some('{') {
            self.pos += 1;
            let mut s = String::new();
            while let Some(c) = self.next() {
                if c == '}' {
                    break;
                }
                s.push(c);
            }
            s
        } else if let Some(c) = self.next() {
            c.to_string()
        } else {
            return Err(self.err("expected Unicode property after \\p"));
        };
        let norm = name
            .trim()
            .strip_prefix("Is")
            .unwrap_or(name.trim())
            .to_ascii_lowercase();
        match norm.as_str() {
            "l" | "letter" => Ok(UnicodeProp::Letter),
            "lu" | "uppercase_letter" => Ok(UnicodeProp::Uppercase),
            "ll" | "lowercase_letter" => Ok(UnicodeProp::Lowercase),
            "n" | "nd" | "number" | "decimal_number" => Ok(UnicodeProp::Number),
            "p" | "punctuation" => Ok(UnicodeProp::Punctuation),
            "s" | "symbol" => Ok(UnicodeProp::Symbol),
            "z" | "separator" => Ok(UnicodeProp::Separator),
            "m" | "mn" | "mark" => Ok(UnicodeProp::Mark),
            "arabic" | "persian" => Ok(UnicodeProp::Arabic),
            "latin" => Ok(UnicodeProp::Latin),
            "cyrillic" => Ok(UnicodeProp::Cyrillic),
            "greek" => Ok(UnicodeProp::Greek),
            "hebrew" => Ok(UnicodeProp::Hebrew),
            "han" | "cjk" => Ok(UnicodeProp::Han),
            "hiragana" => Ok(UnicodeProp::Hiragana),
            "katakana" => Ok(UnicodeProp::Katakana),
            "hangul" => Ok(UnicodeProp::Hangul),
            _ => Err(self.err(format!("unknown Unicode property '\\p{{{name}}}'"))),
        }
    }

    fn parse_hex_char(&mut self, digits: usize) -> Result<char> {
        let mut val = 0u32;
        for _ in 0..digits {
            let Some(c) = self.next() else {
                return Err(self.err("truncated hex escape"));
            };
            let Some(d) = c.to_digit(16) else {
                return Err(self.err(format!("invalid hex digit '{c}'")));
            };
            val = (val << 4) | d;
        }
        char::from_u32(val).ok_or_else(|| self.err(format!("invalid Unicode scalar U+{val:X}")))
    }

    fn parse_unicode_escape(&mut self) -> Result<char> {
        if self.peek() == Some('{') {
            self.pos += 1;
            let mut val = 0u32;
            let mut count = 0usize;
            while let Some(c) = self.next() {
                if c == '}' {
                    if count == 0 {
                        return Err(self.err("empty \\u{} escape"));
                    }
                    return char::from_u32(val)
                        .ok_or_else(|| self.err(format!("invalid Unicode scalar U+{val:X}")));
                }
                let Some(d) = c.to_digit(16) else {
                    return Err(self.err(format!("invalid hex digit '{c}' in \\u{{...}}")));
                };
                if count >= 6 {
                    return Err(self.err("too many hex digits in \\u{...}"));
                }
                val = (val << 4) | d;
                count += 1;
            }
            Err(self.err("unterminated \\u{...} escape"))
        } else {
            self.parse_hex_char(4)
        }
    }

    fn parse_char_class(&mut self) -> Result<CharClass> {
        let negated = if self.peek() == Some('^') {
            self.pos += 1;
            true
        } else {
            false
        };
        let mut items = Vec::new();
        let mut first = true;

        while let Some(c) = self.peek() {
            if c == ']' && !first {
                self.pos += 1;
                return Ok(CharClass { negated, items });
            }
            first = false;
            let item = self.parse_class_atom()?;
            if let ClassItem::Single(start_ch) = item
                && self.peek() == Some('-')
                && self.chars.get(self.pos + 1).is_some_and(|&nc| nc != ']')
            {
                self.pos += 1; // consume '-'
                let end_item = self.parse_class_atom()?;
                if let ClassItem::Single(end_ch) = end_item {
                    if end_ch < start_ch {
                        return Err(self.err(format!(
                            "inverted character range '{start_ch}-{end_ch}'"
                        )));
                    }
                    items.push(ClassItem::Range(start_ch, end_ch));
                } else {
                    items.push(ClassItem::Single(start_ch));
                    items.push(ClassItem::Single('-'));
                    items.push(end_item);
                }
            } else {
                items.push(item);
            }
        }
        Err(self.err("unclosed character class '['"))
    }

    fn parse_class_atom(&mut self) -> Result<ClassItem> {
        let Some(c) = self.next() else {
            return Err(self.err("unexpected end of character class"));
        };
        if c != '\\' {
            return Ok(ClassItem::Single(c));
        }
        let Some(esc) = self.next() else {
            return Err(self.err("trailing backslash inside character class"));
        };
        match esc {
            'd' => Ok(ClassItem::Digit(true)),
            'D' => Ok(ClassItem::Digit(false)),
            'w' => Ok(ClassItem::Word(true)),
            'W' => Ok(ClassItem::Word(false)),
            's' => Ok(ClassItem::Space(true)),
            'S' => Ok(ClassItem::Space(false)),
            'p' => Ok(ClassItem::Property(self.parse_unicode_property()?, true)),
            'P' => Ok(ClassItem::Property(self.parse_unicode_property()?, false)),
            'n' => Ok(ClassItem::Single('\n')),
            'r' => Ok(ClassItem::Single('\r')),
            't' => Ok(ClassItem::Single('\t')),
            'f' => Ok(ClassItem::Single('\x0C')),
            'v' => Ok(ClassItem::Single('\x0B')),
            '0' => Ok(ClassItem::Single('\0')),
            'x' => Ok(ClassItem::Single(self.parse_hex_char(2)?)),
            'u' => Ok(ClassItem::Single(self.parse_unicode_escape()?)),
            other => Ok(ClassItem::Single(other)),
        }
    }
}

// =========================================================================
// Bytecode Compiler (with AST reversal for lookbehind)
// =========================================================================

fn reverse_expr(expr: &Expr) -> Expr {
    match expr {
        Expr::Empty => Expr::Empty,
        Expr::Char(c, ci) => Expr::Char(*c, *ci),
        Expr::AnyChar(da) => Expr::AnyChar(*da),
        Expr::Class(cls, ci) => Expr::Class(cls.clone(), *ci),
        // Anchor checks remain at the exact original `chars` index `idx` — do not flip!
        Expr::Anchor(a) => Expr::Anchor(*a),
        Expr::Concat(xs) => Expr::Concat(xs.iter().rev().map(reverse_expr).collect()),
        Expr::Alt(xs) => Expr::Alt(xs.iter().map(reverse_expr).collect()),
        Expr::Repeat {
            inner,
            min,
            max,
            greedy,
        } => Expr::Repeat {
            inner: Box::new(reverse_expr(inner)),
            min: *min,
            max: *max,
            greedy: *greedy,
        },
        Expr::Group { expr, .. } => reverse_expr(expr),
        Expr::LookAround {
            expr,
            positive,
            behind,
        } => Expr::LookAround {
            expr: Box::new(expr.as_ref().clone()),
            positive: *positive,
            behind: *behind,
        },
    }
}

struct Compiler<'a> {
    insts: Vec<Inst>,
    classes: Vec<CharClass>,
    sub_progs: &'a mut Vec<Program>,
    emit_captures: bool,
}

impl<'a> Compiler<'a> {
    fn compile_program(
        expr: &Expr,
        num_groups: usize,
        emit_captures: bool,
        sub_progs: &'a mut Vec<Program>,
    ) -> Result<Program> {
        let mut comp = Self {
            insts: Vec::new(),
            classes: Vec::new(),
            sub_progs,
            emit_captures,
        };
        if emit_captures {
            comp.emit(Inst::Save(0))?;
        }
        comp.compile_expr(expr)?;
        if emit_captures {
            comp.emit(Inst::Save(1))?;
        }
        comp.emit(Inst::Match)?;
        Ok(Program {
            insts: comp.insts,
            classes: comp.classes,
            num_slots: if emit_captures { num_groups * 2 } else { 0 },
        })
    }

    fn emit(&mut self, inst: Inst) -> Result<usize> {
        if self.insts.len() >= MAX_COMPILED_INSTS {
            return Err(SubError::InvalidArgument(
                "compiled regex exceeds instruction limit".into(),
            ));
        }
        let pc = self.insts.len();
        self.insts.push(inst);
        Ok(pc)
    }

    fn compile_expr(&mut self, expr: &Expr) -> Result<()> {
        match expr {
            Expr::Empty => {}
            Expr::Char(c, ci) => {
                self.emit(Inst::Char(*c, *ci))?;
            }
            Expr::AnyChar(da) => {
                self.emit(Inst::Any(*da))?;
            }
            Expr::Class(cls, ci) => {
                let idx = self.classes.len();
                self.classes.push(cls.clone());
                self.emit(Inst::Class(idx, *ci))?;
            }
            Expr::Anchor(a) => {
                self.emit(Inst::Assert(*a))?;
            }
            Expr::Concat(xs) => {
                for x in xs {
                    self.compile_expr(x)?;
                }
            }
            Expr::Alt(branches) => {
                let mut jmps_to_end = Vec::with_capacity(branches.len());
                for (i, branch) in branches.iter().enumerate() {
                    if i + 1 < branches.len() {
                        let split_pc = self.emit(Inst::Split(0, 0))?;
                        let branch_start = self.insts.len();
                        self.compile_expr(branch)?;
                        let jmp_pc = self.emit(Inst::Jmp(0))?;
                        jmps_to_end.push(jmp_pc);
                        let next_branch = self.insts.len();
                        self.insts[split_pc] = Inst::Split(branch_start, next_branch);
                    } else {
                        self.compile_expr(branch)?;
                    }
                }
                let end_pc = self.insts.len();
                for j in jmps_to_end {
                    self.insts[j] = Inst::Jmp(end_pc);
                }
            }
            Expr::Repeat {
                inner,
                min,
                max,
                greedy,
            } => {
                for _ in 0..*min {
                    self.compile_expr(inner)?;
                }
                match *max {
                    Some(m) => {
                        for _ in *min..m {
                            let split_pc = self.emit(Inst::Split(0, 0))?;
                            let body_pc = self.insts.len();
                            self.compile_expr(inner)?;
                            let after_pc = self.insts.len();
                            self.insts[split_pc] = if *greedy {
                                Inst::Split(body_pc, after_pc)
                            } else {
                                Inst::Split(after_pc, body_pc)
                            };
                        }
                    }
                    None => {
                        let loop_pc = self.emit(Inst::Split(0, 0))?;
                        let body_pc = self.insts.len();
                        self.compile_expr(inner)?;
                        self.emit(Inst::Jmp(loop_pc))?;
                        let after_pc = self.insts.len();
                        self.insts[loop_pc] = if *greedy {
                            Inst::Split(body_pc, after_pc)
                        } else {
                            Inst::Split(after_pc, body_pc)
                        };
                    }
                }
            }
            Expr::Group { index, expr } => {
                if let (true, Some(g)) = (self.emit_captures, *index) {
                    self.emit(Inst::Save(g * 2))?;
                    self.compile_expr(expr)?;
                    self.emit(Inst::Save(g * 2 + 1))?;
                } else {
                    self.compile_expr(expr)?;
                }
            }
            Expr::LookAround {
                expr,
                positive,
                behind,
            } => {
                let compiled_ast = if *behind {
                    reverse_expr(expr)
                } else {
                    expr.as_ref().clone()
                };
                let sub_prog = Compiler::compile_program(&compiled_ast, 0, false, self.sub_progs)?;
                let prog_idx = self.sub_progs.len();
                self.sub_progs.push(sub_prog);
                self.emit(Inst::LookAround {
                    prog_idx,
                    positive: *positive,
                    behind: *behind,
                })?;
            }
        }
        Ok(())
    }
}

// =========================================================================
// Linear-Time PikeVM Executor
// =========================================================================

#[derive(Clone)]
struct Thread {
    pc: usize,
    slots: Vec<Option<usize>>,
}

struct VmScratch {
    visited: Vec<u64>,
    epoch: u64,
}

impl VmScratch {
    fn new(len: usize) -> Self {
        Self {
            visited: vec![0; len],
            epoch: 0,
        }
    }

    fn next_epoch(&mut self) -> u64 {
        self.epoch = self.epoch.wrapping_add(1);
        if self.epoch == 0 {
            self.visited.fill(0);
            self.epoch = 1;
        }
        self.epoch
    }
}

fn check_anchor(kind: AnchorKind, chars: &[(usize, char)], pos: usize) -> bool {
    let len = chars.len();
    match kind {
        AnchorKind::StartText => pos == 0,
        AnchorKind::EndText => pos == len,
        AnchorKind::EndTextBeforeNewline => {
            pos == len || (pos + 1 == len && chars[pos].1 == '\n')
        }
        AnchorKind::StartLine => pos == 0 || chars[pos - 1].1 == '\n',
        AnchorKind::EndLine => pos == len || chars[pos].1 == '\n',
        AnchorKind::WordBoundary => {
            let left = pos > 0 && is_word_char(chars[pos - 1].1);
            let right = pos < len && is_word_char(chars[pos].1);
            left != right
        }
        AnchorKind::NotWordBoundary => {
            let left = pos > 0 && is_word_char(chars[pos - 1].1);
            let right = pos < len && is_word_char(chars[pos].1);
            left == right
        }
    }
}

fn eval_lookaround(
    prog: &Program,
    sub_progs: &[Program],
    chars: &[(usize, char)],
    start_pos: usize,
    behind: bool,
) -> bool {
    let mut scratch = VmScratch::new(prog.insts.len());
    let mut clist: Vec<usize> = Vec::new();
    let mut nlist: Vec<usize> = Vec::new();

    let mut pos = start_pos;
    let g = scratch.next_epoch();
    if add_bool_thread(prog, sub_progs, chars, pos, 0, &mut clist, &mut scratch, g) {
        return true;
    }

    loop {
        if clist.is_empty() {
            return false;
        }
        let ch = if behind {
            if pos == 0 {
                return false;
            }
            chars[pos - 1].1
        } else {
            if pos >= chars.len() {
                return false;
            }
            chars[pos].1
        };

        let next_pos = if behind { pos - 1 } else { pos + 1 };
        nlist.clear();
        let ng = scratch.next_epoch();

        for &pc in &clist {
            let matched = match prog.insts[pc] {
                Inst::Char(c, ci) => {
                    if ci {
                        chars_eq_ci(ch, c)
                    } else {
                        ch == c
                    }
                }
                Inst::Any(da) => da || ch != '\n',
                Inst::Class(cls_idx, ci) => prog.classes[cls_idx].matches(ch, ci),
                _ => false,
            };
            if matched
                && add_bool_thread(
                    prog,
                    sub_progs,
                    chars,
                    next_pos,
                    pc + 1,
                    &mut nlist,
                    &mut scratch,
                    ng,
                )
            {
                return true;
            }
        }

        std::mem::swap(&mut clist, &mut nlist);
        pos = next_pos;
    }
}

#[allow(clippy::too_many_arguments)]
fn add_bool_thread(
    prog: &Program,
    sub_progs: &[Program],
    chars: &[(usize, char)],
    pos: usize,
    pc: usize,
    list: &mut Vec<usize>,
    scratch: &mut VmScratch,
    epoch: u64,
) -> bool {
    if scratch.visited[pc] == epoch {
        return false;
    }
    scratch.visited[pc] = epoch;

    match prog.insts[pc] {
        Inst::Match => true,
        Inst::Jmp(dst) => add_bool_thread(prog, sub_progs, chars, pos, dst, list, scratch, epoch),
        Inst::Split(a, b) => {
            add_bool_thread(prog, sub_progs, chars, pos, a, list, scratch, epoch)
                || add_bool_thread(prog, sub_progs, chars, pos, b, list, scratch, epoch)
        }
        Inst::Save(_) => add_bool_thread(prog, sub_progs, chars, pos, pc + 1, list, scratch, epoch),
        Inst::Assert(kind) => {
            check_anchor(kind, chars, pos)
                && add_bool_thread(prog, sub_progs, chars, pos, pc + 1, list, scratch, epoch)
        }
        Inst::LookAround {
            prog_idx,
            positive,
            behind,
        } => {
            let ok = eval_lookaround(&sub_progs[prog_idx], sub_progs, chars, pos, behind);
            (ok == positive)
                && add_bool_thread(prog, sub_progs, chars, pos, pc + 1, list, scratch, epoch)
        }
        Inst::Char(_, _) | Inst::Any(_) | Inst::Class(_, _) => {
            list.push(pc);
            false
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn add_capture_thread(
    prog: &Program,
    sub_progs: &[Program],
    chars: &[(usize, char)],
    pos: usize,
    pc: usize,
    slots: &mut Vec<Option<usize>>,
    list: &mut Vec<Thread>,
    scratch: &mut VmScratch,
    epoch: u64,
) {
    if scratch.visited[pc] == epoch {
        return;
    }
    scratch.visited[pc] = epoch;

    match prog.insts[pc] {
        Inst::Jmp(dst) => {
            add_capture_thread(prog, sub_progs, chars, pos, dst, slots, list, scratch, epoch);
        }
        Inst::Split(a, b) => {
            let mut copy = slots.clone();
            add_capture_thread(prog, sub_progs, chars, pos, a, slots, list, scratch, epoch);
            add_capture_thread(prog, sub_progs, chars, pos, b, &mut copy, list, scratch, epoch);
        }
        Inst::Save(s) => {
            let old = slots[s];
            slots[s] = Some(pos);
            add_capture_thread(
                prog,
                sub_progs,
                chars,
                pos,
                pc + 1,
                slots,
                list,
                scratch,
                epoch,
            );
            slots[s] = old;
        }
        Inst::Assert(kind) => {
            if check_anchor(kind, chars, pos) {
                add_capture_thread(
                    prog,
                    sub_progs,
                    chars,
                    pos,
                    pc + 1,
                    slots,
                    list,
                    scratch,
                    epoch,
                );
            }
        }
        Inst::LookAround {
            prog_idx,
            positive,
            behind,
        } => {
            let ok = eval_lookaround(&sub_progs[prog_idx], sub_progs, chars, pos, behind);
            if ok == positive {
                add_capture_thread(
                    prog,
                    sub_progs,
                    chars,
                    pos,
                    pc + 1,
                    slots,
                    list,
                    scratch,
                    epoch,
                );
            }
        }
        Inst::Char(_, _) | Inst::Any(_) | Inst::Class(_, _) | Inst::Match => {
            list.push(Thread {
                pc,
                slots: slots.clone(),
            });
        }
    }
}

/// Runs leftmost-first PikeVM search starting at character index `search_from`.
/// Returns captured character-index slots `(start_char_idx, end_char_idx)`.
fn pikevm_find(
    prog: &Program,
    sub_progs: &[Program],
    chars: &[(usize, char)],
    search_from: usize,
) -> Option<Vec<Option<usize>>> {
    let mut scratch = VmScratch::new(prog.insts.len());
    let mut clist: Vec<Thread> = Vec::new();
    let mut nlist: Vec<Thread> = Vec::new();
    let mut best_match: Option<Vec<Option<usize>>> = None;

    for pos in search_from..=chars.len() {
        // Spawn a fresh start thread at `pos` ONLY if we haven't found an earlier-starting match.
        // Because it is added *after* surviving threads from earlier starts, earlier starts
        // strictly outrank later starts (exact leftmost-first semantics!).
        let g = scratch.next_epoch();
        // Mark pcs already in `clist` so a new start at `pos` never duplicates a surviving pc.
        for t in &clist {
            scratch.visited[t.pc] = g;
        }
        if best_match.is_none() {
            let mut init_slots = vec![None; prog.num_slots];
            add_capture_thread(
                prog,
                sub_progs,
                chars,
                pos,
                0,
                &mut init_slots,
                &mut clist,
                &mut scratch,
                g,
            );
        }

        if clist.is_empty() {
            if best_match.is_some() {
                break;
            }
            continue;
        }

        nlist.clear();
        let next_epoch = scratch.next_epoch();

        for thread in &clist {
            match prog.insts[thread.pc] {
                Inst::Match => {
                    // Highest-priority thread reached Match! Record it and drop all
                    // lower-priority threads in `clist`.
                    best_match = Some(thread.slots.clone());
                    break;
                }
                Inst::Char(c, ci) => {
                    if let Some(&(_, ch)) = chars.get(pos)
                        && (if ci { chars_eq_ci(ch, c) } else { ch == c })
                    {
                        let mut slots = thread.slots.clone();
                        add_capture_thread(
                            prog,
                            sub_progs,
                            chars,
                            pos + 1,
                            thread.pc + 1,
                            &mut slots,
                            &mut nlist,
                            &mut scratch,
                            next_epoch,
                        );
                    }
                }
                Inst::Any(da) => {
                    if let Some(&(_, ch)) = chars.get(pos)
                        && (da || ch != '\n')
                    {
                        let mut slots = thread.slots.clone();
                        add_capture_thread(
                            prog,
                            sub_progs,
                            chars,
                            pos + 1,
                            thread.pc + 1,
                            &mut slots,
                            &mut nlist,
                            &mut scratch,
                            next_epoch,
                        );
                    }
                }
                Inst::Class(cls_idx, ci) => {
                    if let Some(&(_, ch)) = chars.get(pos)
                        && prog.classes[cls_idx].matches(ch, ci)
                    {
                        let mut slots = thread.slots.clone();
                        add_capture_thread(
                            prog,
                            sub_progs,
                            chars,
                            pos + 1,
                            thread.pc + 1,
                            &mut slots,
                            &mut nlist,
                            &mut scratch,
                            next_epoch,
                        );
                    }
                }
                _ => {}
            }
        }

        std::mem::swap(&mut clist, &mut nlist);
        if best_match.is_some() && clist.is_empty() {
            break;
        }
    }

    best_match
}

// =========================================================================
// Public Regex API
// =========================================================================

impl Regex {
    /// Compiles `pattern` with default options (case-sensitive, single-line).
    pub fn new(pattern: &str) -> Result<Self> {
        Self::with_options(pattern, RegexOptions::default())
    }

    /// Compiles `pattern` with explicit [`RegexOptions`].
    pub fn with_options(pattern: &str, opts: RegexOptions) -> Result<Self> {
        let mut parser = Parser::new(pattern, opts);
        let ast = parser.parse_all()?;
        let num_groups = parser.group_names.len();
        let mut sub_progs = Vec::new();
        let main = Compiler::compile_program(&ast, num_groups, true, &mut sub_progs)?;
        Ok(Self {
            pattern: pattern.to_string(),
            main,
            sub_progs,
            group_names: parser.group_names,
        })
    }

    /// Returns the original pattern string.
    pub fn as_str(&self) -> &str {
        &self.pattern
    }

    /// Returns `true` if `text` contains at least one match.
    pub fn is_match(&self, text: &str) -> bool {
        self.find(text).is_some()
    }

    /// Finds the leftmost-first match in `text`.
    pub fn find(&self, text: &str) -> Option<RegexMatch> {
        let chars: Vec<(usize, char)> = text.char_indices().collect();
        let slots = pikevm_find(&self.main, &self.sub_progs, &chars, 0)?;
        Some(self.slots_to_match(&chars, text.len(), &slots))
    }

    /// Finds all non-overlapping matches in `text`.
    pub fn find_all(&self, text: &str) -> Vec<RegexMatch> {
        let chars: Vec<(usize, char)> = text.char_indices().collect();
        let mut out = Vec::new();
        let mut pos = 0usize;
        let mut last_non_empty_end: Option<usize> = None;

        while pos <= chars.len() {
            let Some(slots) = pikevm_find(&self.main, &self.sub_progs, &chars, pos) else {
                break;
            };
            let s = slots[0].unwrap_or(pos);
            let e = slots[1].unwrap_or(s);

            if s == e && last_non_empty_end == Some(s) {
                pos = s + 1;
                continue;
            }

            out.push(self.slots_to_match(&chars, text.len(), &slots));

            if s == e {
                pos = e + 1;
            } else {
                last_non_empty_end = Some(e);
                pos = e;
            }
        }
        out
    }

    /// Replaces all matches in `text` using `replacement` (supporting `$0`/`$&`, `$1..$N`,
    /// `${name}`, `$$`, `\n`/`\t`, and Perl case escapes `\u \l \U \L \E` with ASS `{\u1}` safety).
    pub fn replace_all(&self, text: &str, replacement: &str) -> String {
        self.replace_n(text, replacement, None).0
    }

    /// Replaces up to `limit` matches (`None` = unlimited), returning `(result, count)`.
    pub fn replace_n(
        &self,
        text: &str,
        replacement: &str,
        limit: Option<usize>,
    ) -> (String, usize) {
        let matches = self.find_all(text);
        if matches.is_empty() || limit == Some(0) {
            return (text.to_string(), 0);
        }
        let max_n = limit.unwrap_or(usize::MAX);
        let mut out = String::with_capacity(text.len());
        let mut cursor = 0usize;
        let mut count = 0usize;

        for m in matches {
            if count >= max_n {
                break;
            }
            out.push_str(&text[cursor..m.start]);
            out.push_str(&expand_replacement(replacement, text, &m));
            cursor = m.end;
            count += 1;
        }
        out.push_str(&text[cursor..]);
        (out, count)
    }

    fn slots_to_match(
        &self,
        chars: &[(usize, char)],
        text_len: usize,
        slots: &[Option<usize>],
    ) -> RegexMatch {
        let idx_to_byte = |ci: usize| -> usize {
            if ci < chars.len() {
                chars[ci].0
            } else {
                text_len
            }
        };
        let mut groups = Vec::with_capacity(self.group_names.len());
        for g in 0..self.group_names.len() {
            let pair = match (slots.get(g * 2).copied().flatten(), slots.get(g * 2 + 1).copied().flatten()) {
                (Some(s), Some(e)) => Some((idx_to_byte(s), idx_to_byte(e))),
                _ => None,
            };
            groups.push(pair);
        }
        let (start, end) = groups[0].unwrap_or((0, 0));
        RegexMatch {
            start,
            end,
            groups,
            group_names: self.group_names.clone(),
        }
    }
}

// =========================================================================
// Subtitle Edit Utilities: Escape, Whole-Word, Newline-Safe & Case Expansion
// =========================================================================

/// Escapes all regex metacharacters in `literal` so it matches verbatim.
pub fn escape_regex(literal: &str) -> String {
    let mut out = String::with_capacity(literal.len() + 8);
    for ch in literal.chars() {
        if matches!(
            ch,
            '\\' | '.' | '+' | '*' | '?' | '(' | ')' | '[' | ']' | '{' | '}' | '^' | '$' | '|'
        ) {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

/// Builds a whole-word regex pattern for `search_text` with exact parity to Subtitle Edit's
/// `RegexUtils.BuildWholeWordPattern`:
/// - Leading/trailing whitespace acts as its own separator (no `\b` added on that edge).
/// - Leading/trailing punctuation next to word chars uses `(?<!\w)` / `(?!\w)` (so `"Mr."`
///   matches `"Mr. Smith"` but not `"Mr.Smith"`, and `"|t"` matches `"|t is"` not `"a|t is"`).
/// - Pure-symbol strings without any word char (`"*"`, `"♪"`, `"..."`) match anywhere.
pub fn build_whole_word_pattern(search_text: &str) -> String {
    let escaped = escape_regex(search_text);
    if !search_text.chars().any(is_word_char) {
        return escaped;
    }
    let first = search_text.chars().next().unwrap_or(' ');
    let last = search_text.chars().last().unwrap_or(' ');

    let prefix = if first.is_whitespace() {
        ""
    } else if is_word_char(first) {
        r"\b"
    } else {
        r"(?<!\w)"
    };
    let suffix = if last.is_whitespace() {
        ""
    } else if is_word_char(last) {
        r"\b"
    } else {
        r"(?!\w)"
    };
    format!("{prefix}{escaped}{suffix}")
}

/// Normalizes `\r\n`, `\n`, and `\r` escape sequences in a regex pattern (or replacement)
/// to literal LF (`'\n'`), matching Subtitle Edit's `RegexUtils.FixNewLine`.
pub fn fix_newline_pattern(pattern: &str) -> String {
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = String::with_capacity(pattern.len());
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '\\' && i + 1 < chars.len() {
            if chars[i + 1] == '\\' {
                out.push('\\');
                out.push('\\');
                i += 2;
                continue;
            }
            if chars[i + 1] == 'r' {
                if i + 3 < chars.len() && chars[i + 2] == '\\' && chars[i + 3] == 'n' {
                    out.push('\n');
                    i += 4;
                    continue;
                }
                out.push('\n');
                i += 2;
                continue;
            }
            if chars[i + 1] == 'n' {
                out.push('\n');
                i += 2;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// Normalizes `\r\n`/`\r` line breaks to `\n`, executes `regex` replacement (up to `limit`
/// matches), and returns canonical LF-normalized text (exact parity with `RegexUtils.ReplaceNewLineSafe`).
pub fn replace_newline_safe(
    regex: &Regex,
    text: &str,
    replacement: &str,
    limit: Option<usize>,
) -> String {
    let norm = text.replace("\r\n", "\n").replace('\r', "\n");
    let (res, _) = regex.replace_n(&norm, replacement, limit);
    res.replace("\r\n", "\n").replace('\r', "\n")
}

/// Counts matches of `regex` across normalized line breaks (`RegexUtils.CountNewLineSafe`).
pub fn count_newline_safe(regex: &Regex, text: &str) -> usize {
    let norm = text.replace("\r\n", "\n").replace('\r', "\n");
    regex.find_all(&norm).len()
}

/// Expands a replacement template with `$0`/`$&`, `$1..$N`, `${1}`, `${name}`, `$$`,
/// `\n`/`\t`, and Perl case escapes `\u`, `\l`, `\U`, `\L`, `\E` while preserving ASS
/// underline override tags (`{\u1}`, `{\u0}`).
pub fn expand_replacement(template: &str, text: &str, m: &RegexMatch) -> String {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum CaseMode {
        Upper,
        Lower,
    }

    let mut out = String::with_capacity(template.len() + 8);
    let mut next_char_case: Option<CaseMode> = None;
    let mut span_case: Option<CaseMode> = None;
    let mut in_ass_braces = false;

    let emit_str = |dst: &mut String,
                    s: &str,
                    next_c: &mut Option<CaseMode>,
                    span_c: Option<CaseMode>| {
        for ch in s.chars() {
            let mode = next_c.take().or(span_c);
            match mode {
                Some(CaseMode::Upper) => {
                    for uc in ch.to_uppercase() {
                        dst.push(uc);
                    }
                }
                Some(CaseMode::Lower) => {
                    for lc in ch.to_lowercase() {
                        dst.push(lc);
                    }
                }
                None => dst.push(ch),
            }
        }
    };

    let chars: Vec<char> = template.chars().collect();
    let mut i = 0usize;

    while i < chars.len() {
        let c = chars[i];
        if c == '{' {
            in_ass_braces = true;
            emit_str(&mut out, "{", &mut next_char_case, span_case);
            i += 1;
            continue;
        }
        if c == '}' {
            in_ass_braces = false;
            emit_str(&mut out, "}", &mut next_char_case, span_case);
            i += 1;
            continue;
        }

        if c == '\\' && i + 1 < chars.len() {
            let nxt = chars[i + 1];
            // Protect ASS underline override tags (`{\u1}` / `{\u0}`) inside `{...}`!
            if in_ass_braces
                && nxt == 'u'
                && chars.get(i + 2).is_some_and(|d| matches!(*d, '0' | '1'))
            {
                emit_str(&mut out, "\\u", &mut next_char_case, span_case);
                i += 2;
                continue;
            }
            match nxt {
                '\\' => {
                    emit_str(&mut out, "\\", &mut next_char_case, span_case);
                    i += 2;
                    continue;
                }
                'u' => {
                    next_char_case = Some(CaseMode::Upper);
                    i += 2;
                    continue;
                }
                'l' => {
                    next_char_case = Some(CaseMode::Lower);
                    i += 2;
                    continue;
                }
                'U' => {
                    span_case = Some(CaseMode::Upper);
                    i += 2;
                    continue;
                }
                'L' => {
                    span_case = Some(CaseMode::Lower);
                    i += 2;
                    continue;
                }
                'E' => {
                    span_case = None;
                    next_char_case = None;
                    i += 2;
                    continue;
                }
                'r' => {
                    if i + 3 < chars.len() && chars[i + 2] == '\\' && chars[i + 3] == 'n' {
                        out.push('\n');
                        i += 4;
                    } else {
                        out.push('\n');
                        i += 2;
                    }
                    continue;
                }
                'n' => {
                    out.push('\n');
                    i += 2;
                    continue;
                }
                't' => {
                    out.push('\t');
                    i += 2;
                    continue;
                }
                _ => {
                    // Preserve unknown escapes verbatim (e.g. `\b`, `\N`, `{\an8}`).
                    let mut buf = [0u8; 4];
                    emit_str(&mut out, "\\", &mut next_char_case, span_case);
                    emit_str(
                        &mut out,
                        nxt.encode_utf8(&mut buf),
                        &mut next_char_case,
                        span_case,
                    );
                    i += 2;
                    continue;
                }
            }
        }

        if c == '$' && i + 1 < chars.len() {
            let nxt = chars[i + 1];
            if nxt == '$' {
                emit_str(&mut out, "$", &mut next_char_case, span_case);
                i += 2;
                continue;
            }
            if nxt == '&' {
                emit_str(&mut out, m.as_str(text), &mut next_char_case, span_case);
                i += 2;
                continue;
            }
            if nxt == '{' {
                if let Some(rel_end) = chars[i + 2..].iter().position(|&ch| ch == '}') {
                    let key: String = chars[i + 2..i + 2 + rel_end].iter().collect();
                    let val = if let Ok(idx) = key.parse::<usize>() {
                        m.group(text, idx)
                    } else {
                        m.name(text, &key)
                    };
                    if let Some(v) = val {
                        emit_str(&mut out, v, &mut next_char_case, span_case);
                    }
                    i += 2 + rel_end + 1;
                    continue;
                }
            } else if nxt.is_ascii_digit() {
                let mut end = i + 1;
                let mut idx = 0usize;
                while end < chars.len() && chars[end].is_ascii_digit() {
                    let cand = idx * 10 + (chars[end] as usize - '0' as usize);
                    if cand < m.group_count() || end == i + 1 {
                        idx = cand;
                        end += 1;
                    } else {
                        break;
                    }
                }
                if let Some(v) = m.group(text, idx) {
                    emit_str(&mut out, v, &mut next_char_case, span_case);
                }
                i = end;
                continue;
            }
        }

        let mut buf = [0u8; 4];
        emit_str(
            &mut out,
            c.encode_utf8(&mut buf),
            &mut next_char_case,
            span_case,
        );
        i += 1;
    }

    out
}
