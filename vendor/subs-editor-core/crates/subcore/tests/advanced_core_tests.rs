//! Comprehensive tests for advanced core modules inspired by Subtitle Edit (`libse`):
//! - `text_length`: multi-strategy CPL/CPS calculators (`CalcCjk`, `IgnoreArabicDiacritics`, etc.)
//! - `language`: automatic language detection, filename extraction, ISO-639 mapping
//! - `hash`: OpenSubtitles `MovieHasher` and `MurmurHash3`
//! - `formatting`: `RemoveFormattingUtil`, `ConvertColorsToDialog`, `ActorConverter`, `SubtitleDiff`
//! - `converter`: `WebVttToAssa` CSS `::cue` & positioning conversion
//! - `tools`: `sort_cues`, `fix_duration_limits`, `unbreak_lines`, granular `remove_text_for_hi`
//! - `bridge`: JSON-RPC 2.0 endpoints for all new capabilities

use subcore::bridge::SessionHost;
use subcore::converter::webvtt_to_assa;
use subcore::formats::{FormatRegistry, ParseOptions};
use subcore::formatting::{
    ActorCasing, ActorSource, ActorTarget, DiffKind, RemoveFormattingFlags, convert_actors,
    convert_colors_to_dialog, diff_subtitles, remove_formatting,
};
use subcore::hash::{movie_hash_bytes, murmurhash3_32};
use subcore::language::{detect_language, detect_language_from_filename, lookup_language};
use subcore::model::{Cue, Subtitle};
use subcore::qc::{QcProfile, check_qc};
use subcore::text_length::{TextLengthStrategy, calculate_length, is_cjk_char, max_line_length_with};
use subcore::time::Timestamp;
use subcore::tools::{
    RemoveHiOptions, SortBy, fix_duration_limits, remove_text_for_hi, sort_cues, unbreak_lines,
};

#[test]
fn text_length_strategies_cjk_arabic_and_qc_profiles() {
    // CJK block boundaries (matching Subtitle Edit CalcCjkTest)
    assert!(is_cjk_char('あ')); // Hiragana
    assert!(is_cjk_char('テ')); // Full-width Katakana
    assert!(!is_cjk_char('ﾃ')); // Half-width Katakana (width 1)
    assert!(is_cjk_char('中')); // CJK Unified Ideograph
    assert!(is_cjk_char('한')); // Hangul Syllable
    assert!(is_cjk_char('。')); // CJK punctuation
    assert!(!is_cjk_char('A'));
    assert!(!is_cjk_char('س'));

    // CJK width = 2 per CJK char, 1 per ASCII
    assert_eq!(calculate_length("<i>Hi</i> 日本", TextLengthStrategy::Cjk), 7.0); // H,i,' '=3 + 日,本=4
    assert_eq!(calculate_length("<i>Hi</i> 日本", TextLengthStrategy::CjkNoSpace), 6.0);
    assert_eq!(calculate_length("a, b!", TextLengthStrategy::NoSpaceOrPunctuation), 2.0);

    // Arabic/Persian harakat & tatweel ignored by IgnoreArabicDiacritics
    let with_harakat = "سَلامـ"; // س + fatha + ل + ا + م + tatweel
    assert_eq!(
        calculate_length(with_harakat, TextLengthStrategy::IgnoreArabicDiacritics),
        4.0
    );
    assert_eq!(
        calculate_length(with_harakat, TextLengthStrategy::IncludeCompositionCharacters),
        6.0
    );

    // Netflix CJK QC triggers line_too_long on 17 CJK chars (width 34 > 32)
    let mut sub = Subtitle::new();
    sub.cues.push(Cue::new(
        1,
        Timestamp::ZERO,
        Timestamp::from_millis(3000),
        "これは日本語の長い字幕テストです。", // 17 CJK chars -> width 34
    ));
    assert_eq!(max_line_length_with(&sub.cues[0].text, TextLengthStrategy::Cjk), 34.0);
    let rep = check_qc(&sub, &QcProfile::NETFLIX_CJK);
    assert!(rep.issues.iter().any(|i| i.code == "qc.line_too_long"));
}

#[test]
fn language_auto_detect_filename_and_iso_lookup() {
    assert_eq!(
        detect_language("سلام دنیا، این یک زیرنویس فارسی است و خیلی خوب کار می‌کند.")
            .unwrap()
            .info
            .iso639_1,
        "fa"
    );
    assert_eq!(
        detect_language("مرحبا، هذا اختبار للترجمة العربية في هذا الفيلم.")
            .unwrap()
            .info
            .iso639_1,
        "ar"
    );
    assert_eq!(
        detect_language("Hello there, I think this is a great movie and you will know why.")
            .unwrap()
            .info
            .iso639_1,
        "en"
    );
    assert_eq!(
        detect_language("Bonjour, c'est très bien avec vous dans cette maison.")
            .unwrap()
            .info
            .iso639_1,
        "fr"
    );
    assert_eq!(
        detect_language("Hallo, das ist nicht mein Haus und wir haben hier alles.")
            .unwrap()
            .info
            .iso639_1,
        "de"
    );
    assert_eq!(
        detect_language("こんにちは、日本語の字幕です。")
            .unwrap()
            .info
            .iso639_1,
        "ja"
    );
    assert_eq!(
        detect_language("안녕하세요, 한국어 자막입니다.")
            .unwrap()
            .info
            .iso639_1,
        "ko"
    );
    assert_eq!(
        detect_language("Привет, это очень хороший фильм.")
            .unwrap()
            .info
            .iso639_1,
        "ru"
    );
    assert_eq!(
        detect_language("Привіт, це дуже гарний фільм, але також цікавий.")
            .unwrap()
            .info
            .iso639_1,
        "uk"
    );

    // Filename extraction
    assert_eq!(
        detect_language_from_filename("Movie.2026.1080p.fa.forced.srt")
            .unwrap()
            .iso639_2,
        "fas"
    );
    assert_eq!(
        detect_language_from_filename("Show.S01E02.pt-BR.sdh.vtt")
            .unwrap()
            .iso639_1,
        "pt"
    );
    assert_eq!(lookup_language("per").unwrap().iso639_1, "fa");
    assert_eq!(lookup_language("farsi").unwrap().iso639_2, "fas");
}

#[test]
fn movie_hasher_opensubtitles_and_murmurhash3() {
    // 131072-byte zero buffer: hash == file_size (0x0000000000020000)
    let zeros = vec![0u8; 131_072];
    assert_eq!(movie_hash_bytes(&zeros).unwrap(), "0000000000020000");

    // First 8 bytes = 1 (LE), last 8 bytes = 2 (LE) -> size + 1 + 2 = 0x20003
    let mut patterned = vec![0u8; 131_072];
    patterned[0..8].copy_from_slice(&1u64.to_le_bytes());
    let n = patterned.len();
    patterned[n - 8..n].copy_from_slice(&2u64.to_le_bytes());
    assert_eq!(movie_hash_bytes(&patterned).unwrap(), "0000000000020003");

    // Buffer smaller than 64 KiB returns error
    assert!(movie_hash_bytes(&[0u8; 1024]).is_err());

    // Known MurmurHash3 x86-32 reference vectors
    assert_eq!(murmurhash3_32(b"", 0), 0x0000_0000);
    assert_eq!(murmurhash3_32(b"hello", 0), 0x248B_FA47);
}

#[test]
fn libse_remove_formatting_util_categories() {
    let all_named = RemoveFormattingFlags {
        all: false,
        italic: true,
        bold: true,
        underline: true,
        font_name: true,
        color: true,
        alignment: true,
        font_size: false,
    };

    assert_eq!(
        remove_formatting("<i>Hi</i>", RemoveFormattingFlags::NONE),
        "<i>Hi</i>"
    );
    assert_eq!(
        remove_formatting(
            "<i>Hi</i> <b>there</b>",
            RemoveFormattingFlags {
                italic: true,
                ..RemoveFormattingFlags::NONE
            }
        ),
        "Hi <b>there</b>"
    );
    assert_eq!(
        remove_formatting(
            "{\\an8}{\\c&H0000FF&}Hi",
            RemoveFormattingFlags {
                color: true,
                ..RemoveFormattingFlags::NONE
            }
        ),
        "{\\an8}Hi"
    );
    // Partial <font> attribute removal keeps remaining attributes!
    assert_eq!(
        remove_formatting(
            "<font color=\"red\" face=\"Arial\">Hi</font>",
            RemoveFormattingFlags {
                color: true,
                ..RemoveFormattingFlags::NONE
            }
        ),
        "<font face=\"Arial\">Hi</font>"
    );
    assert_eq!(
        remove_formatting(
            "<font face=\"Arial\">Hi</font>",
            RemoveFormattingFlags {
                font_name: true,
                ..RemoveFormattingFlags::NONE
            }
        ),
        "Hi"
    );
    // All is wholesale (strips \pos), whereas all_named preserves \pos!
    assert_eq!(
        remove_formatting("{\\pos(10,20)}<i>Hi</i>", RemoveFormattingFlags::ALL),
        "Hi"
    );
    assert_eq!(
        remove_formatting("{\\pos(10,20)}<i>Hi</i>", all_named),
        "{\\pos(10,20)}Hi"
    );
}

#[test]
fn colors_to_dialog_actor_converter_and_subtitle_diff() {
    // 1. ConvertColorsToDialog
    let mut sub = Subtitle::new();
    sub.cues.push(Cue::new(
        1,
        Timestamp::ZERO,
        Timestamp::from_millis(2500),
        "<font color=\"#ffff00\">Hi there</font>\n<font color=\"#00ffff\">Hello!</font>",
    ));
    assert_eq!(convert_colors_to_dialog(&mut sub, true), 1);
    assert_eq!(sub.cues[0].text, "- Hi there\n- Hello!");

    // 2. ActorConverter (matching ActorConverterTest.cs)
    let mut actor_sub = Subtitle::new();
    actor_sub.cues.push(Cue::new(
        1,
        Timestamp::ZERO,
        Timestamp::from_millis(2000),
        "[Joe] How are you?\n[Jane] Fine.",
    ));
    let res = convert_actors(
        &mut actor_sub,
        ActorSource::SquareBrackets,
        ActorTarget::Parentheses,
        ActorCasing::Upper,
    );
    assert_eq!(res.actors, vec!["Joe", "Jane"]);
    assert_eq!(actor_sub.cues[0].text, "(JOE) How are you?\n(JANE) Fine.");

    let mut colon_sub = Subtitle::new();
    colon_sub.cues.push(Cue::new(
        1,
        Timestamp::ZERO,
        Timestamp::from_millis(2000),
        "NARRATOR: Long ago.",
    ));
    let res2 = convert_actors(
        &mut colon_sub,
        ActorSource::BeforeColon,
        ActorTarget::ActorField,
        ActorCasing::Title,
    );
    assert_eq!(res2.actors, vec!["NARRATOR"]);
    assert_eq!(colon_sub.cues[0].actor.as_deref(), Some("Narrator"));
    assert_eq!(colon_sub.cues[0].text, "Long ago.");

    // 3. SubtitleDiff
    let mut left = Subtitle::new();
    left.cues.push(Cue::new(1, Timestamp::ZERO, Timestamp::from_millis(1000), "Same"));
    left.cues.push(Cue::new(
        2,
        Timestamp::from_millis(2000),
        Timestamp::from_millis(4000),
        "Old text",
    ));
    let mut right = left.clone();
    right.cues[1].text = "New text".into();
    right.cues.push(Cue::new(
        3,
        Timestamp::from_millis(5000),
        Timestamp::from_millis(6000),
        "Extra",
    ));
    let diff = diff_subtitles(&left, &right);
    assert_eq!(diff.unchanged, 1);
    assert_eq!(diff.modified, 1);
    assert_eq!(diff.added, 1);
    assert_eq!(diff.removed, 0);
    assert_eq!(
        diff.entries[1].kind,
        DiffKind::Modified {
            text_changed: true,
            timing_changed: false
        }
    );
}

#[test]
fn libse_webvtt_to_assa_css_styles_and_positioning() {
    let vtt = "WEBVTT\n\n\
STYLE\n\
::cue(.styledotEAC118) { color:#EAC118 }\n\
::cue(.styleItalic) { font-style:italic }\n\
::cue(.styleColor123456) { color:#123456 }\n\
::cue(.shadow3) { text-shadow: #101010 3px }\n\n\
00:00:01.000 --> 00:00:03.000 line:10% align:center\n\
<c.styledotEAC118>Hi</c>\n\n\
00:00:04.000 --> 00:00:06.000\n\
<c.styleItalic.styleColor123456>Two</c>\n\n\
00:00:07.000 --> 00:00:09.000\n\
Hallo <i>italic</i> and <b>bold</b>.\n";

    let reg = FormatRegistry::with_builtins();
    let parsed = reg.parse_bytes(vtt.as_bytes(), &ParseOptions::default()).unwrap();
    let ass = webvtt_to_assa(&parsed.subtitle, 1920, 1080);

    let st_yellow = ass.find_style(".styledotEAC118").unwrap();
    assert_eq!((st_yellow.primary_color.r, st_yellow.primary_color.g, st_yellow.primary_color.b), (234, 193, 24));
    assert_eq!(ass.find_style(".shadow3").unwrap().shadow_x10, 30);

    assert_eq!(ass.cues[0].style.as_deref(), Some(".styledotEAC118"));
    assert_eq!(ass.cues[0].text, "{\\an8}Hi");
    assert_eq!(ass.cues[1].text, "{\\i1\\c&H563412}Two");
    assert_eq!(ass.cues[2].text, "Hallo {\\i1}italic{\\i0} and {\\b1}bold{\\b0}.");
}

#[test]
fn tools_sort_unbreak_duration_limits_remove_hi_and_rpc() {
    let mut sub = Subtitle::new();
    sub.cues.push(Cue::new(
        1,
        Timestamp::from_millis(0),
        Timestamp::from_millis(300), // too short
        "Short\nline",
    ));
    sub.cues.push(Cue::new(
        2,
        Timestamp::from_millis(2000),
        Timestamp::from_millis(12_000), // too long
        "JOHN: [laughs] Hello!",
    ));
    sub.cues.push(Cue::new(
        3,
        Timestamp::from_millis(13_000),
        Timestamp::from_millis(15_000),
        "♪ music ♪",
    ));

    assert_eq!(fix_duration_limits(&mut sub, 1000, 7000, 40), 2);
    assert_eq!(sub.cues[0].end, Timestamp::from_millis(1000));
    assert_eq!(sub.cues[1].end, Timestamp::from_millis(9000));

    assert_eq!(unbreak_lines(&mut sub, 42), 1);
    assert_eq!(sub.cues[0].text, "Short line");

    assert_eq!(remove_text_for_hi(&mut sub, &RemoveHiOptions::default()), 2);
    assert_eq!(sub.cues.len(), 2);
    assert_eq!(sub.cues[1].text, "Hello!");

    sort_cues(&mut sub, SortBy::Text, false);
    assert_eq!(sub.cues[0].text, "Hello!");
    assert_eq!(sub.cues[1].text, "Short line");

    // Verify new JSON-RPC 2.0 UI bridge methods end-to-end
    let mut host = SessionHost::new();
    let open = host.handle_json(
        r#"{"jsonrpc":"2.0","id":1,"method":"doc.open_text","params":{"text":"1\n00:00:01,000 --> 00:00:03,000\n<i>[Joe] سلام دنیا این یک تست فارسی است</i>\n"}}"#,
    );
    assert!(open.contains("\"doc_id\":1"));

    let lang = host.handle_json(r#"{"jsonrpc":"2.0","id":2,"method":"lang.detect","params":{"doc_id":1}}"#);
    assert!(lang.contains("\"iso639_1\":\"fa\""));
    assert!(lang.contains("\"is_rtl\":true"));

    let fmt = host.handle_json(
        r#"{"jsonrpc":"2.0","id":3,"method":"fmt.remove","params":{"doc_id":1,"rules":"italic"}}"#,
    );
    assert!(fmt.contains("\"changed_cues\":1"));

    let act = host.handle_json(
        r#"{"jsonrpc":"2.0","id":4,"method":"fmt.convert_actors","params":{"doc_id":1,"source":"square","target":"actor"}}"#,
    );
    assert!(act.contains("\"actors\":[\"Joe\"]"));

    // Undo restores actor & formatting cleanly
    let u = host.handle_json(r#"{"jsonrpc":"2.0","id":5,"method":"doc.undo","params":{"doc_id":1}}"#);
    assert!(u.contains("\"label\":\"fmt.convert_actors\""));
}
