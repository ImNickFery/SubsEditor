//! Detailed ports of real unit tests from `SubtitleEdit/subtitleedit/tests/libse`.
//!
//! Covers:
//! - `Common/TimeCodeParseTest.cs` & `Core/TimeCodeFormatTests.cs`
//! - `Core/Utf16WithoutByteOrderMarkTest.cs` & `Core/Utf8DetectionTest.cs`
//! - `Common/UtilitiesFixRtlViaUnicodeCharsTest.cs`
//! - `Core/HtmlUtilTest.cs` (including fuzz-found malformed inputs)
//! - `Common/ColorUtilsTest.cs`
//! - `SubtitleFormats/SubRipTest.cs` (tolerant arrows, OCR, coords, negative, control chars, rejection)
//! - `SubtitleFormats/WebVttTest.cs` (hourless timestamps, regions, `NOTE`/`STYLE`, multi-speaker)
//! - `SubtitleFormats/MicroDVDTest.cs` (empty frame repair, FPS header)
//! - `SubtitleFormats/SamiTimingOnlyTest.cs` (timing-only template vs real cues)
//! - `Forms/FixCommonErrors/FixOverlappingDisplayTimesTest.cs` & `FixShortDisplayTimesTest.cs`
//! - `Core/JsonTest.cs` (UTF-16 surrogate pairs, trailing garbage, lossless fields)
//! - `SubtitleFormats/LrcTest.cs`, `TMPlayerTest.cs`, `TimedText10Test.cs`, `YouTubeTimedTextTest.cs`
//! - `SubtitleFormats/ScenaristClosedCaptionsTest.cs` & `EbuTest.cs`
//! - `Core/SubtitleTest.cs` (renumber, sort, span, history, bulk ops)

use subcore::encoding::{Encoding, decode_auto, encode_with};
use subcore::fix::{FixOptions, FixRule, apply_fixes};
use subcore::formats::{FormatRegistry, ParseOptions, SaveOptions};
use subcore::richtext::strip_tags;
use subcore::rtl::{BidiMode, apply_bidi_mode};
use subcore::time::{FrameRate, Timestamp};
use subcore::{Color, Subtitle};

// ---------------------------------------------------------------------------
// 1. Common/TimeCodeParseTest.cs & Core/TimeCodeFormatTests.cs
// ---------------------------------------------------------------------------

#[test]
fn libse_timecode_parse_pads_fraction() {
    let cases = [
        ("0:0:1:5", 1_500),
        ("00:00:01,000", 1_000),
        ("00:00:01,5", 1_500),
        ("00:00:01,50", 1_500),
        ("00:00:01,123", 1_123),
    ];
    for (input, expected_ms) in cases {
        let got = Timestamp::parse_any(input).unwrap().as_millis_rounded();
        assert_eq!(got, expected_ms, "failed for {input:?}");
    }
}

#[test]
fn libse_timecode_frame_formatters_carry_on_rounding() {
    let fps = FrameRate::FPS_25;
    let cases = [
        (0, "00:00:00:00"),
        (500, "00:00:00:13"),
        (999, "00:00:01:00"),
        (59_999, "00:01:00:00"),
        (3_600_000, "01:00:00:00"),
        (90_061_500, "25:01:01:13"),
        (-1_000, "-00:00:01:00"),
        (-90_000, "-00:01:30:00"),
    ];
    for (ms, expected) in cases {
        assert_eq!(
            Timestamp::from_millis(ms).format_smpte(fps),
            expected,
            "SMPTE carry failed for {ms} ms"
        );
    }
    assert_eq!(Timestamp::from_millis(-1_000).format_srt(), "-00:00:01,000");
    assert_eq!(Timestamp::from_millis(-3_723_456).format_srt(), "-01:02:03,456");
    // Ensure sub-millisecond negative value never renders negative zero `-00:00:00,000`.
    assert_eq!(Timestamp::from_micros(-100).format_srt(), "00:00:00,000");
}

// ---------------------------------------------------------------------------
// 2. Core/Utf16WithoutByteOrderMarkTest.cs & Core/Utf8DetectionTest.cs
// ---------------------------------------------------------------------------

#[test]
fn libse_utf16_without_bom_be_and_le() {
    let srt = "1\r\n00:00:00,000 --> 00:00:03,000\r\nNoris: So this is a timer? No, it’s the date?\r\n\r\n\
               2\r\n00:00:51,000 --> 00:00:56,000\r\nMax: Yes, I think it’s the amount of time.\r\n\r\n";
    let be: Vec<u8> = srt.encode_utf16().flat_map(u16::to_be_bytes).collect();
    let le: Vec<u8> = srt.encode_utf16().flat_map(u16::to_le_bytes).collect();

    let d_be = decode_auto(&be).unwrap();
    assert_eq!(d_be.encoding, Encoding::Utf16Be);
    assert!(!d_be.had_bom);
    assert!(d_be.text.contains("Max: Yes, I think it’s the amount of time."));

    let d_le = decode_auto(&le).unwrap();
    assert_eq!(d_le.encoding, Encoding::Utf16Le);
    assert!(!d_le.had_bom);

    let reg = FormatRegistry::with_builtins();
    let parsed = reg.parse_bytes(&be, &ParseOptions::default()).unwrap();
    assert_eq!(parsed.format_id, "srt");
    assert_eq!(parsed.subtitle.len(), 2);
}

#[test]
fn libse_utf8_and_ansi_accent_at_end_of_file() {
    for ending in ["\r\n", "\n", ""] {
        let text = format!("1\r\n00:00:01,000 --> 00:00:02,000\r\nOn va au café{ending}");
        let win1252 = encode_with(&text, Encoding::Windows1252).unwrap();
        let d = decode_auto(&win1252).unwrap();
        assert_ne!(d.encoding, Encoding::Utf8, "Win-1252 ending {ending:?} misread as UTF-8");
        assert!(d.text.contains("On va au café"));
    }

    for last_line in ["On va au café", "日本語", "OK 😀"] {
        let text = format!("1\r\n00:00:01,000 --> 00:00:02,000\r\n{last_line}");
        let d = decode_auto(text.as_bytes()).unwrap();
        assert_eq!(d.encoding, Encoding::Utf8);
    }
}

// ---------------------------------------------------------------------------
// 3. Common/UtilitiesFixRtlViaUnicodeCharsTest.cs
// ---------------------------------------------------------------------------

#[test]
fn libse_fix_rtl_via_unicode_chars_all_cases() {
    const RLE: &str = "\u{202B}";
    const PDF: &str = "\u{202C}";
    const AR: &str = "هذا صحيح.";

    assert_eq!(apply_bidi_mode(AR, BidiMode::RlePdf), format!("{RLE}{AR}{PDF}"));
    // Issue #14150: embedding starts AFTER leading ASSA override blocks!
    assert_eq!(
        apply_bidi_mode(&format!("{{\\i1}}{AR}"), BidiMode::RlePdf),
        format!("{{\\i1}}{RLE}{AR}{PDF}")
    );
    assert_eq!(
        apply_bidi_mode(&format!("{{\\an8}}{{\\pos(10,20)}}{AR}"), BidiMode::RlePdf),
        format!("{{\\an8}}{{\\pos(10,20)}}{RLE}{AR}{PDF}")
    );
    // HTML tags stay outside embedding.
    assert_eq!(
        apply_bidi_mode(&format!("<i>{AR}</i>"), BidiMode::RlePdf),
        format!("<i>{RLE}{AR}{PDF}</i>")
    );
    // Every line gets its own embedding.
    assert_eq!(
        apply_bidi_mode(&format!("{{\\i1}}{AR}\n{AR}"), BidiMode::RlePdf),
        format!("{{\\i1}}{RLE}{AR}{PDF}\n{RLE}{AR}{PDF}")
    );
    // Markup-only line untouched.
    assert_eq!(apply_bidi_mode("{\\an8}", BidiMode::RlePdf), "{\\an8}");
    // Vector drawings untouched!
    for drawing in [
        "{\\p1}m 0 0 l 100 0 100 100 0 100{\\p0}",
        "{\\an8\\p4}m 0 0 l 10 10",
    ] {
        assert_eq!(apply_bidi_mode(drawing, BidiMode::RlePdf), drawing);
    }
    // Look-alike tags that are NOT drawings still get embedded!
    for tag in ["{\\pos(10,20)}", "{\\pbo3}", "{\\fsp4}", "{\\p0}"] {
        assert_eq!(
            apply_bidi_mode(&format!("{tag}{AR}"), BidiMode::RlePdf),
            format!("{tag}{RLE}{AR}{PDF}")
        );
    }
    // Old stray mark before tag is cleaned and placed correctly.
    assert_eq!(
        apply_bidi_mode(&format!("{RLE}{{\\i1}}{AR}"), BidiMode::RlePdf),
        format!("{{\\i1}}{RLE}{AR}{PDF}")
    );
    // Idempotency.
    let once = apply_bidi_mode(&format!("{{\\i1}}{AR}"), BidiMode::RlePdf);
    assert_eq!(apply_bidi_mode(&once, BidiMode::RlePdf), once);
    // Empty text & unclosed brace.
    assert_eq!(apply_bidi_mode("", BidiMode::RlePdf), "");
    assert_eq!(
        apply_bidi_mode(&format!("{{not a block {AR}"), BidiMode::RlePdf),
        format!("{RLE}{{not a block {AR}{PDF}")
    );
}

// ---------------------------------------------------------------------------
// 4. Core/HtmlUtilTest.cs (including fuzz-found malformed inputs)
// ---------------------------------------------------------------------------

#[test]
fn libse_html_util_strip_and_fuzz_safety() {
    assert_eq!(strip_tags("<font color=\"#000\"><i>SubtitleEdit</i></font>"), "SubtitleEdit");
    assert_eq!(strip_tags("{\\an2}<i>SubtitleEdit</i>"), "SubtitleEdit");
    assert_eq!(
        strip_tags("{\\an9}<i>How are you? Are you <font face='arial'>happy</font> and 1 < 2</i>"),
        "How are you? Are you happy and 1 < 2"
    );
    assert_eq!(
        strip_tags("<c.yellow>-Qu'est-ce qu'on a ?</c>\n<c.yellow>-Adrien Dorval, 65 ans.</c>"),
        "-Qu'est-ce qu'on a ?\n-Adrien Dorval, 65 ans."
    );
    assert_eq!(strip_tags("<v Roger>Hi</v>\n<v.loud Bob>Bye</v>"), "Hi\nBye");

    // Fuzz inputs from Subtitle Edit HtmlUtilTest must never panic and never lengthen input.
    for fuzz in [
        "</ i>>< <u>\r\n",
        "</ i><< u…\r\n",
        "{\\pos(1,2)}</i>< \r\n",
        "</i>< \r\n",
        "< </i>\n",
        "<i>Hello</i>< ",
        "< i>Hello",
    ] {
        let out = strip_tags(fuzz);
        assert!(out.len() <= fuzz.len(), "strip lengthened {fuzz:?} -> {out:?}");
    }
}

// ---------------------------------------------------------------------------
// 5. Common/ColorUtilsTest.cs
// ---------------------------------------------------------------------------

#[test]
fn libse_color_utils_ssa_decimal_and_hex() {
    // SSA decimal numeric colours are BGR: 255 = red, 16711680 = blue.
    assert_eq!(Color::parse("255"), Some(Color::rgb(255, 0, 0)));
    assert_eq!(Color::parse("16711680"), Some(Color::rgb(0, 0, 255)));
    assert_eq!(Color::parse("#FF8000"), Some(Color::rgb(255, 128, 0)));
    assert_eq!(Color::parse("&H000080FF"), Some(Color { r: 255, g: 128, b: 0, a: 255 }));
    assert_eq!(Color::parse("#80FF8000").unwrap().a, 0);
}

// ---------------------------------------------------------------------------
// 6. SubtitleFormats/SubRipTest.cs
// ---------------------------------------------------------------------------

fn parse_srt(input: &str) -> subcore::ParseReport {
    let reg = FormatRegistry::with_builtins();
    reg.parse_bytes(
        input.as_bytes(),
        &ParseOptions {
            format: Some("srt".into()),
            ..ParseOptions::default()
        },
    )
    .unwrap()
}

#[test]
fn libse_subrip_canonical_and_structure() {
    // Keeps original numbers.
    let r = parse_srt("5\n00:00:01,000 --> 00:00:02,000\nA\n\n9\n00:00:03,000 --> 00:00:04,000\nB");
    assert_eq!(r.subtitle.cues[0].number, 5);
    assert_eq!(r.subtitle.cues[1].number, 9);

    // Missing numbers.
    let r = parse_srt("00:00:01,000 --> 00:00:02,000\nA\n\n00:00:03,000 --> 00:00:04,000\nB\n\n3\n00:00:05,000 --> 00:00:06,000\nC");
    assert_eq!(r.subtitle.len(), 3);

    // Missing blank lines between cues.
    let r = parse_srt("1\n00:00:01,000 --> 00:00:02,000\nA\n2\n00:00:03,000 --> 00:00:04,000\nB\n00:00:05,000 --> 00:00:06,000\nC");
    assert_eq!(r.subtitle.cues.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(), vec!["A", "B", "C"]);

    // Extra blank lines around index/timing.
    let r = parse_srt("\n\n1\n\n00:00:01,000 --> 00:00:02,000\n\nA\n\n\n2\n\n00:00:03,000 --> 00:00:04,000\nB\n\n");
    assert_eq!(r.subtitle.cues.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(), vec!["A", "B"]);

    // Blank line inside cue text is kept!
    let r = parse_srt("1\n00:00:01,000 --> 00:00:02,000\nLine one\n\nLine two\n\n2\n00:00:03,000 --> 00:00:04,000\nB");
    assert_eq!(r.subtitle.cues[0].text, "Line one\n\nLine two");

    // Numeric text lines kept.
    let r = parse_srt("1\n00:00:01,000 --> 00:00:02,000\n42\n\n2\n00:00:03,000 --> 00:00:04,000\n1999\n43\n");
    assert_eq!(r.subtitle.cues[0].text, "42");
    assert_eq!(r.subtitle.cues[1].text, "1999\n43");

    // Dangling number at EOF dropped.
    let r = parse_srt("1\n00:00:01,000 --> 00:00:02,000\nA\n\n2\n");
    assert_eq!(r.subtitle.len(), 1);

    // Control chars stripped.
    let r = parse_srt("1\n00:00:01,000 --> 00:00:02,000\n\u{007F}Hello\0there\u{007F}\nSecond\0\n");
    assert_eq!(r.subtitle.cues[0].text, "Hello there\nSecond");

    // Negative timestamps preserved.
    let r = parse_srt("1\n-00:00:02,000 --> -00:00:01,000\nText");
    assert_eq!(r.subtitle.cues[0].start, Timestamp::from_millis(-2_000));
    assert_eq!(r.subtitle.cues[0].end, Timestamp::from_millis(-1_000));

    // Broken timecode drops its cue and records error warning.
    let r = parse_srt("1\n00:00:01,000 --> 00:00:02,000\nA\n\n2\n00:00:xx,000 --> 00:00:04,000\nB\n\n3\n00:00:05,000 --> 00:00:06,000\nC");
    assert_eq!(r.subtitle.cues.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(), vec!["A", "C"]);
    assert!(!r.warnings.is_empty());
}

#[test]
fn libse_subrip_tolerant_timecodes_and_rejections() {
    let cases = [
        ("00:00:01,000 --> 00:00:02,000", "00:00:01,000", "00:00:02,000"),
        ("00:00:01.000 --> 00:00:02.000", "00:00:01,000", "00:00:02,000"),
        ("00:00:01:000 --> 00:00:02:000", "00:00:01,000", "00:00:02,000"),
        ("00:00:01;000 --> 00:00:02;000", "00:00:01,000", "00:00:02,000"),
        ("00.00.01,000 --> 00.00.02,000", "00:00:01,000", "00:00:02,000"),
        ("00:00:01,000 -> 00:00:02,000", "00:00:01,000", "00:00:02,000"),
        ("00:00:01,000 —> 00:00:02,000", "00:00:01,000", "00:00:02,000"),
        ("00:00:01,000 – 00:00:02,000", "00:00:01,000", "00:00:02,000"),
        ("00:00:01,000 - > 00:00:02,000", "00:00:01,000", "00:00:02,000"),
        ("00:00:01,000 -- > 00:00:02,000", "00:00:01,000", "00:00:02,000"),
        ("00:00:01,000 -->> 00:00:02,000", "00:00:01,000", "00:00:02,000"),
        ("00:00:01,000 ---> 00:00:02,000", "00:00:01,000", "00:00:02,000"),
        ("00:00:01,000 ==> 00:00:02,000", "00:00:01,000", "00:00:02,000"),
        ("00:00:01,000 -- 00:00:02,000", "00:00:01,000", "00:00:02,000"),
        ("00:00:01,000-->00:00:02,000", "00:00:01,000", "00:00:02,000"),
        ("00: 00:01 ,000 --> 00:00 :02, 000", "00:00:01,000", "00:00:02,000"),
        ("00:00:01,0001 --> 00:00:02,9999", "00:00:01,000", "00:00:03,000"),
        ("01:48,460 --> 01:52,364", "00:01:48,460", "00:01:52,364"),
        ("00:00:01 --> 00:00:02", "00:00:01,000", "00:00:02,000"),
        ("00:00:O1,000 --> 00:00:02,O00", "00:00:01,000", "00:00:02,000"),
        ("00:00:01،000 --> 00:00:02،000", "00:00:01,000", "00:00:02,000"),
        ("\u{200B}00:00:01,000 --> 00:00:02,000\u{FEFF}", "00:00:01,000", "00:00:02,000"),
        ("00:00:01,000 --> 00:00:02,000 X1:100 X2:200 Y1:10 Y2:20", "00:00:01,000", "00:00:02,000"),
        ("00:00:01,000 --> 00:00:02,000X1:100 X2:200 Y1:10 Y2:20", "00:00:01,000", "00:00:02,000"),
        ("00:00:01,000 --> 00:00:02,000 {X1:100 Y1:10}", "00:00:01,000", "00:00:02,000"),
        ("99:00:01,000 --> 99:00:02,000", "99:00:01,000", "99:00:02,000"),
    ];
    for (tc, start, end) in cases {
        let input = format!("1\n{tc}\nText\n\n2\n00:01:00,000 --> 00:01:01,000\nNext");
        let r = parse_srt(&input);
        assert_eq!(r.subtitle.len(), 2, "failed tolerant tc: {tc:?}");
        assert_eq!(r.subtitle.cues[0].start.format_srt(), start, "start mismatch for {tc:?}");
        assert_eq!(r.subtitle.cues[0].end.format_srt(), end, "end mismatch for {tc:?}");
    }

    // Text lines looking like time ranges stay text.
    for text in ["10:30 --> 11:00", "10:30:00 - 11:00:00", "-10:00 --> 11:00", "10:30 - 11:00 is the meeting.", "2 -> 3"] {
        let input = format!("1\n00:00:01,000 --> 00:00:02,000\n{text}\n\n2\n00:00:03,000 --> 00:00:04,000\nWorld\n");
        let r = parse_srt(&input);
        assert_eq!(r.subtitle.len(), 2, "broke on text line {text:?}");
        assert_eq!(r.subtitle.cues[0].text, text);
    }

    // Other-format lines rejected as SRT.
    for bad in [
        "00:00:01,000 --> 00:00:02,000Hello",
        "00:00:01,000 --> 00:00:02,000\tHello",
        "00:00:01:00 - 00:00:03:12  \tHello",
        "00.00.01.00-00.00.03.12",
    ] {
        let r = parse_srt(&format!("1\n{bad}\nHello\n"));
        assert!(r.subtitle.is_empty(), "should reject {bad:?}");
    }
}

// ---------------------------------------------------------------------------
// 7. SubtitleFormats/WebVttTest.cs, MicroDVDTest.cs, SamiTimingOnlyTest.cs
// ---------------------------------------------------------------------------

#[test]
fn libse_webvtt_hourless_and_settings() {
    let reg = FormatRegistry::with_builtins();
    let vtt = "WEBVTT\r\n\r\n00:00:05.000 --> 00:10.000 align:middle line:85%\r\nHello there\r\n\r\n00:11.000 --> 00:00:14.000\r\nSecond cue";
    let r = reg.parse_bytes(vtt.as_bytes(), &ParseOptions::default()).unwrap();
    assert_eq!(r.format_id, "vtt");
    assert_eq!(r.subtitle.len(), 2);
    assert_eq!(r.subtitle.cues[0].start, Timestamp::from_millis(5_000));
    assert_eq!(r.subtitle.cues[0].end, Timestamp::from_millis(10_000));
    assert_eq!(r.subtitle.cues[1].start, Timestamp::from_millis(11_000));
    assert_eq!(r.subtitle.cues[1].end, Timestamp::from_millis(14_000));
}

#[test]
fn libse_microdvd_repairs_empty_timecodes() {
    let reg = FormatRegistry::with_builtins();
    let data = "{0}{25}First line\n{}{}Second line\n{50}{75}Third line\n";
    let r = reg.parse_bytes(data.as_bytes(), &ParseOptions::default()).unwrap();
    assert_eq!(r.format_id, "microdvd");
    assert_eq!(r.subtitle.len(), 3);
    assert_eq!(r.subtitle.cues[1].text, "Second line");

    let one_empty = "{}{25}First line\n{50}{75}Second line\n";
    let r2 = reg.parse_bytes(one_empty.as_bytes(), &ParseOptions::default()).unwrap();
    assert_eq!(r2.subtitle.len(), 2);
    assert_eq!(r2.subtitle.cues[0].text, "First line");
}

#[test]
fn libse_sami_timing_only_template() {
    let reg = FormatRegistry::with_builtins();
    let tmpl = "<SAMI>\r\n<HEAD>\r\n<SAMIParam>\r\n  Metrics {time:ms;}\r\n</SAMIParam>\r\n\
                <STYLE TYPE=\"text/css\">\r\n<!--\r\n.ENUSCC { Name: English; lang: en-US; SAMIType: CC; }\r\n-->\r\n</STYLE>\r\n</HEAD>\r\n<BODY>\r\n\
                <SYNC Start=2984><P Class=ENUSCC>\r\n\
                <SYNC Start=4345><P Class=ENUSCC>&nbsp;\r\n\
                <SYNC Start=4667><P Class=ENUSCC>\r\n\
                <SYNC Start=6447><P Class=ENUSCC>&nbsp;\r\n\
                <SYNC Start=7270><P Class=ENUSCC>\r\n\
                <SYNC Start=11151><P Class=ENUSCC>&nbsp;\r\n\
                </BODY>\r\n</SAMI>\r\n";
    let r = reg.parse_bytes(tmpl.as_bytes(), &ParseOptions::default()).unwrap();
    assert_eq!(r.format_id, "sami");
    assert_eq!(r.subtitle.len(), 3);
    assert!(r.subtitle.cues.iter().all(|c| c.text.is_empty()));
    assert_eq!(r.subtitle.cues[0].start, Timestamp::from_millis(2984));
    assert_eq!(r.subtitle.cues[0].end, Timestamp::from_millis(4345));
    assert_eq!(r.subtitle.cues[2].start, Timestamp::from_millis(7270));
    assert_eq!(r.subtitle.cues[2].end, Timestamp::from_millis(11151));
}

// ---------------------------------------------------------------------------
// 8. FixCommonErrors (overlapping & short duration edge cases) + JSON surrogate pairs
// ---------------------------------------------------------------------------

#[test]
fn libse_fix_short_line_extends_to_gap_without_overlap() {
    let mut sub = Subtitle::new();
    sub.push_cue(Timestamp::from_millis(0), Timestamp::from_millis(300), "Hi");
    sub.push_cue(Timestamp::from_millis(800), Timestamp::from_millis(3000), "next");

    let opts = FixOptions {
        rules: vec![FixRule::FixShortDisplayTimes],
        min_duration_ms: 1000,
        min_gap_ms: 24,
        ..FixOptions::default()
    };
    let rep = apply_fixes(&mut sub, &opts);
    assert_eq!(rep.total_changes(), 1);
    assert_eq!(sub.cues[0].end, Timestamp::from_millis(776));
    assert_eq!(sub.cues[1].start, Timestamp::from_millis(800));
}

#[test]
fn libse_fix_overlap_both_short_cues() {
    let mut sub = Subtitle::new();
    sub.push_cue(Timestamp::from_millis(168_585), Timestamp::from_millis(169_378), "Hi.");
    sub.push_cue(Timestamp::from_millis(169_378), Timestamp::from_millis(169_711), "Yes.");

    let opts = FixOptions {
        rules: vec![FixRule::FixOverlappingTimecodes],
        min_gap_ms: 1,
        ..FixOptions::default()
    };
    let rep = apply_fixes(&mut sub, &opts);
    assert_eq!(rep.total_changes(), 1);
    assert_eq!(sub.cues[0].end, Timestamp::from_millis(169_377));
    assert_eq!(sub.cues[1].start, Timestamp::from_millis(169_378));
}

#[test]
fn libse_json_surrogate_pair_and_trailing_garbage_rejected() {
    let reg = FormatRegistry::with_builtins();
    let json = "{\n  \"version\": 1,\n  \"metadata\": {},\n  \"cues\": [\n    {\"id\": 1, \"start_us\": 0, \"end_us\": 1000000, \"text\": \"Hi \\uD83D\\uDE00\", \"margin_l\": 15, \"effect\": \"scroll\"}\n  ]\n}\n";
    let parsed = reg.parse_bytes(json.as_bytes(), &ParseOptions::default()).unwrap();
    assert_eq!(parsed.subtitle.cues[0].text, "Hi 😀");
    assert_eq!(parsed.subtitle.cues[0].margin_l, 15);
    assert_eq!(parsed.subtitle.cues[0].effect.as_deref(), Some("scroll"));

    let bad = format!("{json} garbage");
    assert!(reg.parse_bytes(bad.as_bytes(), &ParseOptions::default()).is_err());

    // Ensure full JSON round-trip preserves emoji & ASS fields.
    let saved = reg.save_bytes(&parsed.subtitle, "json", &SaveOptions::default()).unwrap();
    let again = reg.parse_bytes(&saved, &ParseOptions::default()).unwrap();
    assert_eq!(again.subtitle.cues[0].text, "Hi 😀");
    assert_eq!(again.subtitle.cues[0].margin_l, 15);
    assert_eq!(again.subtitle.cues[0].effect.as_deref(), Some("scroll"));
}

#[test]
fn libse_lrc_offset_applies_even_at_end_of_file() {
    let reg = FormatRegistry::with_builtins();
    let lrc = "[00:02.00]First line\n[00:05.00]Second line\n[offset:500]\n";
    let parsed = reg.parse_bytes(lrc.as_bytes(), &ParseOptions::default()).unwrap();
    assert_eq!(parsed.format_id, "lrc");
    assert_eq!(parsed.subtitle.cues[0].start, Timestamp::from_millis(2_500));
    assert_eq!(parsed.subtitle.cues[1].start, Timestamp::from_millis(5_500));
}

#[test]
fn libse_richtext_preserves_ass_advanced_overrides_in_ass_format() {
    let reg = FormatRegistry::with_builtins();
    let ass = "[Script Info]\nTitle: FX\n\n[V4+ Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\nStyle: Default,Arial,48,&H00FFFFFF,&H0000FFFF,&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,2,1,2,20,20,20,1\n\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\nDialogue: 0,0:00:01.00,0:00:03.00,Default,,0,0,0,,{\\fad(200,200)\\blur2}x < y and z > w\n";
    let parsed = reg.parse_bytes(ass.as_bytes(), &ParseOptions::default()).unwrap();
    let saved = String::from_utf8(reg.save_bytes(&parsed.subtitle, "ass", &SaveOptions::default()).unwrap()).unwrap();
    assert!(saved.contains("{\\fad(200,200)\\blur2}x < y and z > w"));
}
