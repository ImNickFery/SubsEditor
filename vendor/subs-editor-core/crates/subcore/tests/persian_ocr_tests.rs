//! Comprehensive tests for Priority #5:
//! - Advanced Persian (Farsi) ZWNJ & Orthography Engine (`subcore::persian`)
//! - Subtitle Edit-compatible `OcrFixEngine`, 7-section `OcrFixReplaceList` XML,
//!   dictionary-guided partial fixes, contextual `I`/`l`/`1`/`0` disambiguation,
//!   OCR-weighted Damerau-Levenshtein suggestions, and JSON-RPC 2.0 endpoints.

use subcore::ocr_fix::{OcrFixEngine, OcrFixReplaceList, OcrRegexRule, WordDictionary};
use subcore::persian::{
    DigitStyle, EzafeStyle, PersianOrthographyOptions, normalize_persian_subtitle,
    normalize_persian_text,
};
use subcore::{CueSelection, SessionHost, Subtitle, Timestamp};

fn ts(ms: i64) -> Timestamp {
    Timestamp::from_millis(ms)
}

// =========================================================================
// 1. Persian Orthography: Letters, Presentation Forms, Ezafe, Digits & Tags
// =========================================================================

#[test]
fn persian_presentation_forms_variants_kashida_and_ezafe() {
    let std = PersianOrthographyOptions::standard();

    // Presentation Forms A/B (e.g. from PDF / DVB extraction) + Lam-Alef ligature
    let pf = "\u{FEB3}\u{FEFC}\u{FEE1} \u{FEA9}\u{FEE7}\u{FEF4}\u{FE8E}\u{060C} \u{FEFB}\u{FEB0}\u{FEE1} \u{FE8D}\u{FEB3}\u{FE96}";
    assert_eq!(normalize_persian_text(pf, &std), "سلام دنیا، لازم است");

    // Urdu/Arabic variants (ي ى ك ھ ة) + kashida stripping
    assert_eq!(
        normalize_persian_text("خـیـلـی ھم كتاب خوبي در مدرسة است", &std),
        "خیلی هم کتاب خوبی در مدرسه است"
    );

    // Ezafe styles: HeHamza (default) vs HeZwnjYe vs Keep
    assert_eq!(normalize_persian_text("خانۀ من", &std), "خانه\u{0654} من");
    let mut ye_opts = std.clone();
    ye_opts.ezafe_style = EzafeStyle::HeZwnjYe;
    assert_eq!(normalize_persian_text("خانۀ من", &ye_opts), "خانه\u{200C}ی من");
    assert_eq!(
        normalize_persian_text("خانه\u{0654} من", &ye_opts),
        "خانه\u{200C}ی من"
    );
    let mut keep_opts = std;
    keep_opts.ezafe_style = EzafeStyle::Keep;
    assert_eq!(normalize_persian_text("خانۀ من", &keep_opts), "خانۀ من");
}

#[test]
fn persian_zwnj_prefixes_and_false_positive_guards() {
    let std = PersianOrthographyOptions::standard();

    // Non-prefix `می` (month of May, poetic wine, musical note) must NOT get ZWNJ,
    // while genuine verbs `می خواهم`, `نمی دانم`, `می شد` MUST get ZWNJ!
    let input = "ماه می است و جام می در دست، اما می خواهم بروم و نمی دانم می شد یا نه.";
    let out = normalize_persian_text(input, &std);
    assert!(out.contains("ماه می است"), "got: {out}");
    assert!(out.contains("جام می در دست"), "got: {out}");
    assert!(out.contains("می\u{200C}خواهم"), "got: {out}");
    assert!(out.contains("نمی\u{200C}دانم"), "got: {out}");
    assert!(out.contains("می\u{200C}شد"), "got: {out}");

    // Musical note `دو ر می فا` and `می و معشوق` stay untouched
    assert_eq!(normalize_persian_text("دو ر می فا سل", &std), "دو ر می فا سل");
    assert_eq!(normalize_persian_text("می و معشوق", &std), "می و معشوق");
}

#[test]
fn persian_joined_mi_verbs_and_protected_nouns() {
    let std = PersianOrthographyOptions::standard();

    // Joined formal & colloquial Persian verbs get ZWNJ
    assert_eq!(
        normalize_persian_text("میخواهم نمیدانم میشه نمیتونم میگم میرفتم", &std),
        "می\u{200C}خواهم نمی\u{200C}دانم می\u{200C}شه نمی\u{200C}تونم می\u{200C}گم می\u{200C}رفتم"
    );

    // Real Persian nouns starting with `می` MUST NEVER be split!
    let nouns = "میدان میگو میمون میوه میز میخ میلیون میراث میهن میلاد تحقیق میدانی";
    assert_eq!(normalize_persian_text(nouns, &std), nouns);
}

#[test]
fn persian_zwnj_suffixes_enclitics_compounds_and_non_joining_option() {
    let std = PersianOrthographyOptions::standard();

    // Plurals, comparatives, silent-ه enclitics, AND `رفته است` stays spaced!
    let line = "کتاب های من بزرگ تر و زیبا ترین هستند، رفته ام و دیده ای که گفته اند او رفته است و خانه اش آماده است.";
    let out = normalize_persian_text(line, &std);
    assert!(out.contains("کتاب\u{200C}های"), "got: {out}");
    assert!(out.contains("بزرگ\u{200C}تر"), "got: {out}");
    assert!(out.contains("زیبا\u{200C}ترین"), "got: {out}");
    assert!(out.contains("رفته\u{200C}ام"), "got: {out}");
    assert!(out.contains("دیده\u{200C}ای"), "got: {out}");
    assert!(out.contains("گفته\u{200C}اند"), "got: {out}");
    assert!(out.contains("رفته است"), "got: {out}");
    assert!(out.contains("خانه\u{200C}اش"), "got: {out}");

    // `خیس و تر` (wet) is never merged!
    assert_eq!(normalize_persian_text("خیس و تر", &std), "خیس و تر");

    // Compounds join while `بی تو` / `بی من` keep space!
    let comp = "بی تو هیچ کس هم زمان سه شنبه فوق العاده بی شک";
    assert_eq!(
        normalize_persian_text(comp, &std),
        "بی تو هیچ\u{200C}کس هم\u{200C}زمان سه\u{200C}شنبه فوق\u{200C}العاده بی\u{200C}شک"
    );

    // Strict academy mode strips redundant ZWNJ after non-joining letters (`ا`, `ر`, `و`...)
    let strict = PersianOrthographyOptions::strict_academy();
    let strict_out = normalize_persian_text("زیبا ترین کار ها در روز ها", &strict);
    assert_eq!(strict_out, "زیباترین کارها در روزها");
}

#[test]
fn persian_tag_url_latin_digit_safety_punctuation_spacing_and_idempotency() {
    let mut opts = PersianOrthographyOptions::standard();
    opts.digits = DigitStyle::Persian;
    opts.convert_quotes_to_guillemets = true;

    let raw = r#"{\an8}<font size="18">فیلم MP4 با کیفیت 1080p و H264 سال 1404 در https://example.com/a,b?x=1 ، گفت : " سلام , دنیا ? "</font>"#;
    let once = normalize_persian_text(raw, &opts);

    assert!(once.starts_with(r#"{\an8}<font size="18">"#), "got: {once}");
    assert!(once.ends_with("</font>"), "got: {once}");
    assert!(once.contains("MP4"), "got: {once}");
    assert!(once.contains("1080p"), "got: {once}");
    assert!(once.contains("H264"), "got: {once}");
    assert!(once.contains("۱۴۰۴"), "got: {once}");
    assert!(once.contains("https://example.com/a,b?x=1"), "got: {once}");
    assert!(once.contains("«سلام، دنیا؟»"), "got: {once}");

    // Strict idempotency: running a second time changes NOTHING!
    let twice = normalize_persian_text(&once, &opts);
    assert_eq!(twice, once);
}

#[test]
fn persian_subtitle_scoped_and_dry_run_report() {
    let mut sub = Subtitle::new();
    sub.push_cue(ts(0), ts(2000), "مي خواهم كتاب ها را بخوانم?");
    sub.push_cue(ts(2000), ts(4000), "مي روم و نمي دانم");

    let sel = CueSelection::Indices(vec![0]);
    let opts = PersianOrthographyOptions::standard();

    let dry = normalize_persian_subtitle(&mut sub, &sel, &opts, true);
    assert!(dry.dry_run);
    assert_eq!(dry.changes.len(), 1);
    assert_eq!(sub.cues[0].text, "مي خواهم كتاب ها را بخوانم?"); // unchanged

    let applied = normalize_persian_subtitle(&mut sub, &sel, &opts, false);
    assert_eq!(applied.changes.len(), 1);
    assert_eq!(sub.cues[0].text, "می\u{200C}خواهم کتاب\u{200C}ها را بخوانم؟");
    assert_eq!(sub.cues[1].text, "مي روم و نمي دانم"); // out of selection
}

// =========================================================================
// 2. OcrFixReplaceList 7-Section Subtitle Edit XML Round-Trip
// =========================================================================

#[test]
fn ocr_replace_list_seven_section_xml_round_trip() {
    let xml = r#"<OCRFixReplaceList>
  <WholeWords>
    <Word from="teh" to="the" />
    <Word from="adn" to="and" />
  </WholeWords>
  <PartialWordsAlways>
    <WordPart from="ﬁ" to="fi" />
  </PartialWordsAlways>
  <PartialWords>
    <WordPart from="rn" to="m" />
    <WordPart from="vv" to="w" />
  </PartialWords>
  <BeginLines>
    <Beginning from="l " to="I " />
  </BeginLines>
  <EndLines>
    <Ending from=" l" to=" I" />
  </EndLines>
  <WholeLines>
    <Line from="ll" to="II" />
  </WholeLines>
  <RegularExpressions>
    <RegEx find="\bfoo(\d+)\b" replaceWith="bar$1" />
  </RegularExpressions>
</OCRFixReplaceList>"#;

    let parsed = OcrFixReplaceList::from_subtitle_edit_xml(xml);
    assert_eq!(parsed.whole_words.len(), 2);
    assert_eq!(parsed.partial_words_always, vec![("ﬁ".into(), "fi".into())]);
    assert_eq!(parsed.partial_words.len(), 2);
    assert_eq!(parsed.begin_lines, vec![("l ".into(), "I ".into())]);
    assert_eq!(parsed.end_lines, vec![(" l".into(), " I".into())]);
    assert_eq!(parsed.whole_lines, vec![("ll".into(), "II".into())]);
    assert_eq!(
        parsed.regular_expressions,
        vec![OcrRegexRule {
            find: r"\bfoo(\d+)\b".into(),
            replace_with: "bar$1".into(),
        }]
    );

    let re_serialized = parsed.to_subtitle_edit_xml();
    let reparsed = OcrFixReplaceList::from_subtitle_edit_xml(&re_serialized);
    assert_eq!(reparsed, parsed);
}

// =========================================================================
// 3. OcrFixEngine: Dictionary-Guided PartialWords, Contextual I/l/1/0 & Tags
// =========================================================================

#[test]
fn ocr_engine_dictionary_guided_partial_words_never_corrupts_valid_words() {
    let eng = OcrFixEngine::english();

    // `corne` -> `come`, `tirne` -> `time`, `vvorld` -> `world`,
    // while valid words `morning`, `burn`, `turn` stay 100% untouched!
    let fixed = eng.fix_text("corne on tirne to the vvorld every morning burn turn");
    assert_eq!(fixed, "come on time to the world every morning burn turn");
}

#[test]
fn ocr_engine_contextual_i_l_digits_and_code_protection() {
    let eng = OcrFixEngine::english();

    // All classic VobSub/PGS sans-serif confusions repaired accurately
    let input = "l'm sure heIIo aIways takes a Iittle TlME. WElCOME to the w0rld w1th lnteresting peopie.";
    let fixed = eng.fix_text(input);
    assert_eq!(
        fixed,
        "I'm sure hello always takes a little TIME. WELCOME to the world with Interesting people."
    );

    // Roman numerals, proper names, and technical codes stay 100% protected
    let protected = "Chapter III and IV on iPhone with H264 CO2 1080p MP4";
    assert_eq!(eng.fix_text(protected), protected);
}

#[test]
fn ocr_engine_ligatures_tags_quotes_whole_lines_and_regex() {
    let mut eng = OcrFixEngine::english();
    eng.replace_list.regular_expressions.push(OcrRegexRule {
        find: r"\bfoo(\d+)\b".into(),
        replace_with: "bar$1".into(),
    });

    // Tag-safe HTML/ASS + ligatures + single-quoted tokens + custom RegEx
    let tagged = r#"{\an8}<i>'teh' ﬁnal ﬂight 'corne' foo42</i>"#;
    assert_eq!(
        eng.fix_text(tagged),
        r#"{\an8}<i>'the' final flight 'come' bar42</i>"#
    );

    // WholeLines & BeginLines with outer tags preserved
    assert_eq!(eng.fix_text("<i>ll</i>"), "<i>II</i>");
    assert_eq!(eng.fix_text(r"{\an8}l think so"), r"{\an8}I think so");
}

#[test]
fn ocr_engine_persian_mode_fixes_ocr_and_orthography() {
    let fa = OcrFixEngine::persian();
    let input = "<i>خيلي</i> خوب ميشه اگر كتاب ها را مي خواهي";
    assert_eq!(
        fa.fix_text(input),
        "<i>خیلی</i> خوب می\u{200C}شه اگر کتاب\u{200C}ها را می\u{200C}خواهی"
    );
}

#[test]
fn word_dictionary_ocr_weighted_damerau_suggestions_and_unknown_scanner() {
    let dict = WordDictionary::builtin_english();

    // Adjacent transposition (`recieve` -> `receive`)
    let s1 = dict.suggest("recieve", 5);
    assert!(s1.iter().any(|w| w == "receive"), "got: {s1:?}");

    // Multi-char OCR confusion (`tirne` -> `time` ranked first!)
    let s2 = dict.suggest("tirne", 5);
    assert_eq!(s2.first().map(String::as_str), Some("time"), "got: {s2:?}");

    // Single-char OCR confusion (`peopie` -> `people`) preserving capitalization (`Peopie` -> `People`)
    let s3 = dict.suggest("Peopie", 5);
    assert!(s3.iter().any(|w| w == "People"), "got: {s3:?}");

    // Unknown word scanner skips HTML/ASS tags, numbers, Roman numerals, and known words
    let eng = OcrFixEngine::english();
    let mut sub = Subtitle::new();
    sub.push_cue(
        ts(0),
        ts(2000),
        r"{\an8}<i>Hello</i> world, recieve Chapter IV at 1080p",
    );
    let hits = eng.find_unknown_words(&sub, &CueSelection::All, 3);
    assert_eq!(hits.len(), 1, "hits: {hits:?}");
    assert_eq!(hits[0].word, "recieve");
    assert!(hits[0].suggestions.iter().any(|w| w == "receive"));
}

// =========================================================================
// 4. End-to-End JSON-RPC 2.0 `SessionHost` Tests (`persian.*`, `ocr.*`, Undo)
// =========================================================================

#[test]
fn bridge_persian_normalize_with_selection_dry_run_and_undo() {
    let mut host = SessionHost::new();

    // Verify capabilities advertised
    let info = host.handle_json(r#"{"jsonrpc":"2.0","id":1,"method":"engine.info"}"#);
    assert!(info.contains("\"persian_orthography\""));
    assert!(info.contains("\"ocr_fix_engine\""));
    assert!(info.contains("\"spell_suggestions\""));

    let srt = "1\n00:00:01,000 --> 00:00:03,000\nمي خواهم كتاب ها را بخوانم?\n\n2\n00:00:04,000 --> 00:00:06,000\nماه می است و بی تو نمیدونم\n";
    let open_req = format!(
        r#"{{"jsonrpc":"2.0","id":2,"method":"doc.open_text","params":{{"text":{:?}}}}}"#,
        srt
    );
    assert!(host.handle_json(&open_req).contains("\"cue_count\":2"));

    // Dry-run preview on cue 1 only
    let dry = host.handle_json(
        r#"{"jsonrpc":"2.0","id":3,"method":"persian.normalize","params":{"doc_id":1,"selection":{"indices":[0]},"dry_run":true}}"#,
    );
    assert!(dry.contains("\"dry_run\":true"));
    assert!(dry.contains("\"changed_cues\":1"));

    // Apply strict preset across all cues
    let applied = host.handle_json(
        r#"{"jsonrpc":"2.0","id":4,"method":"persian.normalize","params":{"doc_id":1,"preset":"standard"}}"#,
    );
    assert!(applied.contains("\"changed_cues\":2"));
    assert!(applied.contains("می\u{200C}خواهم کتاب\u{200C}ها را بخوانم؟"));
    assert!(applied.contains("ماه می است و بی تو نمی\u{200C}دونم"));

    // Undo restores original text cleanly
    let undo = host.handle_json(r#"{"jsonrpc":"2.0","id":5,"method":"doc.undo","params":{"doc_id":1}}"#);
    assert!(undo.contains("\"applied\":true"));
    let doc = host.handle_json(r#"{"jsonrpc":"2.0","id":6,"method":"doc.get","params":{"doc_id":1}}"#);
    assert!(doc.contains("مي خواهم"));
}

#[test]
fn bridge_ocr_fix_unknown_words_suggest_and_xml_rules() {
    let mut host = SessionHost::new();

    let srt = "1\n00:00:01,000 --> 00:00:03,000\nl'm sure teh tirne has corne for heIIo\n\n2\n00:00:04,000 --> 00:00:06,000\nPlease recieve customword now\n";
    let open_req = format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"doc.open_text","params":{{"text":{:?}}}}}"#,
        srt
    );
    assert!(host.handle_json(&open_req).contains("\"cue_count\":2"));

    // Unknown words with custom_words whitelist (`customword` ignored, `recieve` reported)
    let unk = host.handle_json(
        r#"{"jsonrpc":"2.0","id":2,"method":"ocr.unknown_words","params":{"doc_id":1,"selection":{"indices":[1]},"language":"en","custom_words":["customword"]}}"#,
    );
    assert!(unk.contains("\"count\":1"));
    assert!(unk.contains("\"word\":\"recieve\""));
    assert!(unk.contains("\"receive\""));

    // Stateless spelling suggestion endpoint
    let sugg = host.handle_json(
        r#"{"jsonrpc":"2.0","id":3,"method":"ocr.suggest","params":{"word":"tirne","language":"en"}}"#,
    );
    assert!(sugg.contains("\"known\":false"));
    assert!(sugg.contains("\"time\""));

    // Apply ocr.fix with extra Subtitle Edit XML rule
    let xml = "<OCRFixReplaceList><WholeWords><Word from=\"recieve\" to=\"receive\" /></WholeWords></OCRFixReplaceList>";
    let fix_req = format!(
        r#"{{"jsonrpc":"2.0","id":4,"method":"ocr.fix","params":{{"doc_id":1,"language":"en","xml":{:?}}}}}"#,
        xml
    );
    let fix_resp = host.handle_json(&fix_req);
    assert!(fix_resp.contains("\"changed_cues\":2"));
    assert!(fix_resp.contains("I'm sure the time has come for hello"));
    assert!(fix_resp.contains("Please receive customword now"));

    // Undo reverts atomically
    let undo = host.handle_json(r#"{"jsonrpc":"2.0","id":5,"method":"doc.undo","params":{"doc_id":1}}"#);
    assert!(undo.contains("\"applied\":true"));
}
