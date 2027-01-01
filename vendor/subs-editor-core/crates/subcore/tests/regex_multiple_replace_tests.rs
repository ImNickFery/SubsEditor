//! Comprehensive tests for the zero-dependency linear-time PikeVM regex engine,
//! Subtitle Edit `RegexUtilsTest.cs` parity, ReDoS immunity, variable-length lookaround,
//! tag-aware regex search/replace, and `MultipleReplaceSet` rule pipelines.

use std::time::Instant;
use subcore::bridge::SessionHost;
use subcore::formats::FormatRegistry;
use subcore::model::{Cue, Subtitle};
use subcore::multiple_replace::{MultipleReplaceSet, ReplaceGroup, ReplaceRule};
use subcore::regex::{
    Regex, RegexOptions, build_whole_word_pattern, count_newline_safe, fix_newline_pattern,
    replace_newline_safe,
};
use subcore::search::{RegexSearchOptions, find_regex, replace_regex};
use subcore::time::Timestamp;

// =========================================================================
// 1. Exact parity with Subtitle Edit's `RegexUtilsTest.cs` — Newlines & ASS
// =========================================================================

#[test]
fn libse_regex_utils_newline_safe_and_ass_roundtrip() {
    assert_eq!(fix_newline_pattern(r"ear\r\ntwice"), "ear\ntwice");
    assert_eq!(fix_newline_pattern(r"ear\ntwice"), "ear\ntwice");
    assert_eq!(fix_newline_pattern(r"ear\rtwice"), "ear\ntwice");

    let rx = Regex::new(&fix_newline_pattern(r"ear\r\ntwice")).unwrap();
    assert_eq!(
        replace_newline_safe(&rx, "each ear\ntwice a day", "ear twice", None),
        "each ear twice a day"
    );
    let rx2 = Regex::new(&fix_newline_pattern(r"ear\ntwice")).unwrap();
    assert_eq!(
        replace_newline_safe(&rx2, "each ear\r\ntwice a day", "ear twice", None),
        "each ear twice a day"
    );
    let rx3 = Regex::new(&fix_newline_pattern(r"a\r\nb")).unwrap();
    assert_eq!(count_newline_safe(&rx3, "xa\nbx"), 1);

    let rx_ell = Regex::new(&fix_newline_pattern(r"(?:…|\.{4,})")).unwrap();
    assert_eq!(
        replace_newline_safe(&rx_ell, "First line…\r\nSecond line", "...", None),
        "First line...\nSecond line"
    );
    let rx_split = Regex::new(" - ").unwrap();
    assert_eq!(
        replace_newline_safe(&rx_split, "First part - second part", r"\n", None),
        "First part\nsecond part"
    );

    // ASS round-trip keeps \N after newline-safe regex replacement (#12620)
    let mut sub = Subtitle::new();
    sub.cues.push(Cue::new(
        1,
        Timestamp::from_millis(1000),
        Timestamp::from_millis(4000),
        "First line…\nSecond line",
    ));
    sub.cues[0].text = replace_newline_safe(&rx_ell, &sub.cues[0].text, "...", None);
    let reg = FormatRegistry::with_builtins();
    let ass = reg.find("ass").unwrap().format(&sub, None).unwrap();
    assert!(ass.contains(r"First line...\NSecond line"), "ass={ass}");
}

// =========================================================================
// 2. Exact parity with `RegexUtilsTest.cs` — ALL 18 Whole-Word Cases
// =========================================================================

#[test]
fn libse_build_whole_word_pattern_all_18_cases() {
    let cases = [
        ("Zeyn", "Zeyn is here", true),
        ("Zeyn", "Zeynep is here", false),
        ("Zeyn ", "Zeyn is here", true),
        ("Zeyn ", "Zeynep is here", false),
        (" Zeyn", "Hi Zeyn", true),
        (" Zeyn", "Hi Zeynep", false),
        (" Zeyn", "Hi AZeyn", false),
        (" Zeyn ", "Hi Zeyn there", true),
        ("|t", "|t is", true),
        ("|t", "a|t is", false),
        ("'Tis", "'Tis true", true),
        ("'Tis", "'Tisk", false),
        ("Mr.", "Mr. Smith", true),
        ("Mr.", "Mr.Smith", false),
        ("*", "*Mesmo sem ainda merecer...*", true),
        ("*", "botão*", true),
        ("♪", "♪Um jardim", true),
        ("...", "merecer...", true),
        ("*", "Mesmo sem ainda", false),
    ];
    for (needle, hay, expected) in cases {
        let pat = build_whole_word_pattern(needle);
        let rx = Regex::new(&pat).unwrap_or_else(|e| panic!("compile {pat} failed: {e}"));
        assert_eq!(
            rx.is_match(hay),
            expected,
            "whole-word needle={needle:?} pat={pat:?} hay={hay:?}"
        );
    }
}

// =========================================================================
// 3. Exact parity with `RegexUtilsTest.cs` — Case Conversion & ASS `{\u1}` Safety
// =========================================================================

#[test]
fn libse_case_conversion_escapes_and_ass_underline_protection() {
    let cases = [
        (r"^Um,\s*(\w)", "Um, so I went home.", r"\u$1", "So I went home."),
        (r"(\w+) (\w+)", "hello world", r"\U$1\E $2", "HELLO world"),
        (r"(\w+) (\w+)", "HELLO WORLD", r"\L$1 $2", "hello world"),
        (r"(\w+)", "HELLO", r"\l$1", "hELLO"),
        (r"(\w+)", "wORD", r"\u\L$1", "Word"),
        (r"(\w+)", "word", r"x\Uy$1\Ez", "xYWORDz"),
        (r"(\w+)", "word", r"\\u$1", r"\uword"),
        (r"(\w+)", "word", r"a\b$1", r"a\bword"),
        (r"(?<w>\w+)", "word", r"\U${w}", "WORD"),
        (r"<u>(.*?)</u>", "<u>word</u>", r"{\u1}$1{\u0}", r"{\u1}word{\u0}"),
        (r"(\w+)", "word", r"{\u1}\u$1", r"{\u1}Word"),
    ];
    let opts = RegexOptions {
        multiline: true,
        ..Default::default()
    };
    for (pat, text, rep, expected) in cases {
        let rx = Regex::with_options(pat, opts).unwrap();
        let actual = replace_newline_safe(&rx, text, rep, None);
        assert_eq!(actual, expected, "pat={pat} text={text} rep={rep}");
    }

    // Multiline case conversion on each line of two-line text
    let rx_ml = Regex::with_options(&fix_newline_pattern(r"^(?:Um|Uh),\s*(\w)"), opts).unwrap();
    assert_eq!(
        replace_newline_safe(&rx_ml, "Um, so I went home.\r\nUh, and then?", r"\u$1", None),
        "So I went home.\nAnd then?"
    );

    // Honours replacement count limit = 1
    let rx_cnt = Regex::new(r"\b(\w)").unwrap();
    assert_eq!(
        replace_newline_safe(&rx_cnt, "one two three", r"\u$1", Some(1)),
        "One two three"
    );
}

// =========================================================================
// 4. ReDoS Immunity & Zero-Width Epsilon-Loop Safety
// =========================================================================

#[test]
fn pikevm_is_redos_proof_and_terminates_on_zero_width_loops() {
    // Classic catastrophic-backtracking patterns that hang PCRE/.NET on 35+ chars
    let evil_input = format!("{}!", "a".repeat(80));
    let start = Instant::now();
    for pat in [r"(a+)+b", r"(a|aa)+b", r"^([a-zA-Z]+)*$", r"(a+)*b"] {
        let rx = Regex::new(pat).unwrap();
        assert!(!rx.is_match(&evil_input), "unexpected match for {pat}");
    }
    assert!(
        start.elapsed().as_millis() < 2_000,
        "PikeVM took too long on ReDoS patterns: {:?}",
        start.elapsed()
    );

    // Zero-width epsilon loops must never hang
    for pat in [r"(a*)*", r"(|a)*", r"(?:)*", r"\b"] {
        let rx = Regex::new(pat).unwrap();
        let matches = rx.find_all("aba");
        assert!(!matches.is_empty());
    }
}

// =========================================================================
// 5. Lookahead, Variable-Length Lookbehind, Inline Flags & Unicode Properties
// =========================================================================

#[test]
fn lookaround_inline_flags_named_groups_and_unicode_properties() {
    // Positive & negative lookahead
    let la = Regex::new(r"\w+(?=:)").unwrap();
    let m = la.find("JOHN: Hello there!").unwrap();
    assert_eq!(m.as_str("JOHN: Hello there!"), "JOHN");

    let nla = Regex::new(r"foo(?!bar)").unwrap();
    assert!(!nla.is_match("foobar"));
    assert!(nla.is_match("foobaz"));

    // Variable-length positive & negative lookbehind (including anchors!)
    let lb = Regex::new(r"(?<=^Hello\s+)world").unwrap();
    assert!(lb.is_match("Hello   world"));
    assert!(!lb.is_match("Say Hello world"));

    let nlb = Regex::new(r"(?<!un)happy").unwrap();
    assert!(!nlb.is_match("unhappy"));
    assert!(nlb.is_match("very happy"));

    // Scoped & inline flags (?i), (?-i), (?s)
    let fi = Regex::new(r"(?i)hello (?-i)World").unwrap();
    assert!(fi.is_match("HELLO World"));
    assert!(!fi.is_match("HELLO world"));

    let scoped = Regex::new(r"(?i:abc)DEF").unwrap();
    assert!(scoped.is_match("AbCDEF"));
    assert!(!scoped.is_match("AbCdef"));

    let dotall = Regex::new(r"(?s)<i>(.*?)</i>").unwrap();
    let dm = dotall.find("<i>line1\nline2</i>").unwrap();
    assert_eq!(dm.group("<i>line1\nline2</i>", 1), Some("line1\nline2"));

    // Named capture groups (both `(?<name>...)` and `(?P<name>...)`)
    let named = Regex::new(r"(?P<first>\w+)-(?<second>\d+)").unwrap();
    let nm = named.find("ep-42").unwrap();
    assert_eq!(nm.name("ep-42", "first"), Some("ep"));
    assert_eq!(nm.name("ep-42", "second"), Some("42"));

    // Unicode properties (Arabic/Persian, Latin, Numbers)
    let ar = Regex::new(r"\p{Arabic}+").unwrap();
    let am = ar.find("Hello سلام 123").unwrap();
    assert_eq!(am.as_str("Hello سلام 123"), "سلام");
}

// =========================================================================
// 6. Tag-Safe Regex Search & Replace in Subtitles
// =========================================================================

#[test]
fn subtitle_regex_search_and_replace_respects_ignore_tags() {
    let mut sub = Subtitle::new();
    sub.cues.push(Cue::new(
        1,
        Timestamp::ZERO,
        Timestamp::from_millis(2000),
        "<i>color</i> <font color=\"red\">red</font> {\\an8}color",
    ));

    // With ignore_tags = true, `color` inside `<font color="...">` is skipped!
    let opts_safe = RegexSearchOptions {
        ignore_tags: true,
        ..Default::default()
    };
    let hits = find_regex(&sub, r"\bcolor\b", &opts_safe).unwrap();
    assert_eq!(hits.len(), 2);

    let replaced = replace_regex(&mut sub, r"\bcolor\b", "colour", &opts_safe).unwrap();
    assert_eq!(replaced, 2);
    assert_eq!(
        sub.cues[0].text,
        "<i>colour</i> <font color=\"red\">red</font> {\\an8}colour"
    );
}

// =========================================================================
// 7. MultipleReplaceSet — Multi-Group, Dry-Run, XML Round-Trip & Presets
// =========================================================================

#[test]
fn multiple_replace_dry_run_apply_xml_roundtrip_and_presets() {
    let mut sub = Subtitle::new();
    sub.cues.push(Cue::new(
        1,
        Timestamp::ZERO,
        Timestamp::from_millis(2000),
        "<u>Hello</u>….   Mr. Smith said  hi",
    ));
    sub.cues.push(Cue::new(
        2,
        Timestamp::from_millis(2500),
        Timestamp::from_millis(4500),
        "Mr.Smith should stay untouched",
    ));

    let set = MultipleReplaceSet {
        groups: vec![
            ReplaceGroup {
                name: "Formatting".into(),
                enabled: true,
                rules: vec![
                    ReplaceRule::regex(r"<u>(.*?)</u>", r"{\u1}$1{\u0}", "HTML u to ASS"),
                    ReplaceRule::regex(r"(?:…|\.{4,})", "...", "Normalize ellipses"),
                    ReplaceRule::regex(r"[ \t]{2,}", " ", "Collapse spaces"),
                    ReplaceRule::whole_word("Mr.", "Mister", "Expand Mr."),
                ],
            },
            ReplaceGroup {
                name: "Disabled Group".into(),
                enabled: false,
                rules: vec![ReplaceRule::normal("Hello", "SHOULD_NOT_RUN")],
            },
        ],
    };

    // Dry-run does not mutate subtitle, yet computes exact diff & hit counts
    let dry = set.apply(&mut sub, true).unwrap();
    assert_eq!(dry.cues_changed, 1);
    assert!(dry.total_replacements >= 4);
    assert_eq!(sub.cues[0].text, "<u>Hello</u>….   Mr. Smith said  hi");

    // XML export & re-import round-trip preserves groups, enabled flags, kinds & descriptions
    let xml = set.to_subtitle_edit_xml();
    assert!(xml.contains("<MultipleSearchAndReplaceItem>"));
    let reloaded = MultipleReplaceSet::from_subtitle_edit_xml(&xml);
    assert_eq!(reloaded.groups.len(), 2);
    assert!(!reloaded.groups[1].enabled);

    let applied = reloaded.apply(&mut sub, false).unwrap();
    assert_eq!(applied.cues_changed, 1);
    assert_eq!(sub.cues[0].text, "{\\u1}Hello{\\u0}.... Mister Smith said hi");
    // Cue 2 had `Mr.Smith` (no word boundary after `.`), so whole-word rule skipped it!
    assert_eq!(sub.cues[1].text, "Mr.Smith should stay untouched");
}

#[test]
fn multiple_replace_persian_cleanup_preset_handles_zwnj_safely() {
    let mut sub = Subtitle::new();
    sub.cues.push(Cue::new(
        1,
        Timestamp::ZERO,
        Timestamp::from_millis(2500),
        "من مي روم و نمي توانم كتاب هايم را در خانه ها بگذارم !",
    ));
    sub.cues.push(Cue::new(
        2,
        Timestamp::from_millis(3000),
        Timestamp::from_millis(5000),
        "این یک بحث علمی است و هادی آنجاست.",
    ));

    let preset = MultipleReplaceSet::preset_persian_cleanup();
    let rep = preset.apply(&mut sub, false).unwrap();
    assert_eq!(rep.cues_changed, 1);
    assert_eq!(
        sub.cues[0].text,
        "من می‌روم و نمی‌توانم کتاب‌هایم را در خانه‌ها بگذارم!"
    );
    // Crucial boundary check: `علمی است` and `هادی` MUST NOT get false ZWNJ!
    assert_eq!(sub.cues[1].text, "این یک بحث علمی است و هادی آنجاست.");
}

// =========================================================================
// 8. Invalid Regex Diagnostics & JSON-RPC 2.0 Bridge Integration
// =========================================================================

#[test]
fn regex_error_handling_and_json_rpc_bridge() {
    // Malformed patterns return structured errors instead of panicking
    assert!(Regex::new("(unclosed").is_err());
    assert!(Regex::new("[z-a]").is_err());
    assert!(Regex::new("*invalid").is_err());
    assert!(Regex::new(r"\1").is_err());
    assert!(Regex::new("a{1,50000}").is_err());

    let mut host = SessionHost::new();
    let open = host.handle_json(
        r#"{"jsonrpc":"2.0","id":1,"method":"doc.open_text","params":{"text":"1\n00:00:01,000 --> 00:00:03,000\nUm, hello… world!\n"}}"#,
    );
    assert!(open.contains("\"doc_id\":1"), "open={open}");

    // search.find with regex = true returns captured groups
    let found = host.handle_json(
        r#"{"jsonrpc":"2.0","id":2,"method":"search.find","params":{"doc_id":1,"query":"^Um,\\s*(\\w+)","regex":true}}"#,
    );
    assert!(found.contains("\"count\":1") && found.contains("\"hello\""), "found={found}");

    // search.replace with regex = true & \u case conversion
    let rep = host.handle_json(
        r#"{"jsonrpc":"2.0","id":3,"method":"search.replace","params":{"doc_id":1,"query":"^Um,\\s*(\\w)","replacement":"\\u$1","regex":true}}"#,
    );
    assert!(rep.contains("\"replaced\":1"), "rep={rep}");

    // replace.multiple dry-run + apply + undo
    let dry = host.handle_json(
        r#"{"jsonrpc":"2.0","id":4,"method":"replace.multiple","params":{"doc_id":1,"preset":"common","dry_run":true}}"#,
    );
    assert!(dry.contains("\"dry_run\":true") && dry.contains("\"cues_changed\":1"), "dry={dry}");

    let apply = host.handle_json(
        r#"{"jsonrpc":"2.0","id":5,"method":"replace.multiple","params":{"doc_id":1,"preset":"common"}}"#,
    );
    assert!(apply.contains("\"cues_changed\":1"), "apply={apply}");

    let got = host.handle_json(r#"{"jsonrpc":"2.0","id":6,"method":"doc.get","params":{"doc_id":1}}"#);
    assert!(got.contains("Hello... world!"), "got={got}");

    // Undo restores pre-multiple-replace text
    let undo = host.handle_json(r#"{"jsonrpc":"2.0","id":7,"method":"doc.undo","params":{"doc_id":1}}"#);
    assert!(undo.contains("\"applied\":true"), "undo={undo}");
    let got2 = host.handle_json(r#"{"jsonrpc":"2.0","id":8,"method":"doc.get","params":{"doc_id":1}}"#);
    assert!(got2.contains("Hello… world!"), "got2={got2}");

    // Invalid regex in replace.multiple returns RPC error and does not mutate doc
    let bad = host.handle_json(
        r#"{"jsonrpc":"2.0","id":9,"method":"replace.multiple","params":{"doc_id":1,"rules":[{"find":"(bad","replace_with":"x","kind":"regex"}]}}"#,
    );
    assert!(bad.contains("\"error\""), "bad={bad}");
}
