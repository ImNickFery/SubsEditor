//! Integration tests for `subcore`.

use subcore::autobreak::{BreakOptions, auto_break_line};
use subcore::encoding::{Encoding, decode_auto, encode_with};
use subcore::fix::{FixOptions, FixRule, apply_fixes};
use subcore::formats::{FormatRegistry, ParseOptions, SaveOptions};
use subcore::history::HistoryStack;
use subcore::ops::{merge_bilingual, merge_cues, split_cue};
use subcore::qc::{QcProfile, QcSeverity, check_qc};
use subcore::richtext::RichText;
use subcore::rtl::{BidiMode, DetectedScript, apply_bidi_mode, detect_script, normalize_persian};
use subcore::search::{SearchOptions, find_all, replace_all};
use subcore::sync::{LinearSync, change_frame_rate, snap_to_shot_changes};
use subcore::time::{FrameRate, Timestamp};
use subcore::{Color, Subtitle};

#[test]
fn timestamp_exact_arithmetic_and_smpte_drop_frame() {
    let t = Timestamp::from_hms_ms(1, 23, 45, 678);
    assert_eq!(t.format_srt(), "01:23:45,678");
    assert_eq!(t.format_vtt(), "01:23:45.678");
    assert_eq!(t.format_ass(), "1:23:45.68");
    assert_eq!(Timestamp::parse_any("01:23:45,678").unwrap(), t);
    assert_eq!(Timestamp::parse_any("05:12.345").unwrap(), Timestamp::from_hms_ms(0, 5, 12, 345));
    assert_eq!(Timestamp::parse_any("12.5s").unwrap(), Timestamp::from_millis(12_500));
    assert_eq!(Timestamp::parse_any("500ms").unwrap(), Timestamp::from_millis(500));

    // Exact rational 23.976 -> 25 -> 23.976 round-trip with sub-microsecond drift
    let orig = Timestamp::from_hms_ms(1, 42, 17, 250);
    let (n1, d1) = FrameRate::FPS_23_976.conversion_ratio(FrameRate::FPS_25);
    let (n2, d2) = FrameRate::FPS_25.conversion_ratio(FrameRate::FPS_23_976);
    let converted = orig.scale_ratio(n1, d1).unwrap();
    let back = converted.scale_ratio(n2, d2).unwrap();
    assert!((orig.as_micros() - back.as_micros()).abs() <= 2);

    // 29.97 DF SMPTE round-trip at minute boundary where frames 00 and 01 are dropped
    let fps = FrameRate::FPS_29_97_DF;
    let tc = Timestamp::parse_smpte("00:01:00;02", fps).unwrap();
    assert_eq!(tc.format_smpte(fps), "00:01:00;02");
    let ten_min = Timestamp::parse_smpte("00:10:00;00", fps).unwrap();
    assert_eq!(ten_min.format_smpte(fps), "00:10:00;00");
}

#[test]
fn encoding_autodetect_persian_windows_1256() {
    let sample = "1\n00:00:01,000 --> 00:00:03,500\nسلام دنیا، چطوری؟ این یک زیرنویس فارسی است.\n";
    let encoded = encode_with(sample, Encoding::Windows1256).unwrap();
    assert!(!encoded.is_empty());
    let decoded = decode_auto(&encoded).unwrap();
    assert_eq!(decoded.encoding, Encoding::Windows1256);
    assert!(decoded.text.contains("سلام دن"));
    assert!(normalize_persian(&decoded.text, false).contains("سلام دنیا"));
    assert_eq!(detect_script(&decoded.text), DetectedScript::Persian);
}

#[test]
fn encoding_autodetect_utf8_bom_and_utf16() {
    let txt = "1\n00:00:01,000 --> 00:00:02,000\nHello world!\n";
    let bom = encode_with(txt, Encoding::Utf8Bom).unwrap();
    let d_bom = decode_auto(&bom).unwrap();
    assert_eq!(d_bom.encoding, Encoding::Utf8Bom);
    assert!(d_bom.had_bom);
    assert_eq!(d_bom.text, txt);

    let u16le = encode_with(txt, Encoding::Utf16Le).unwrap();
    let d_u16 = decode_auto(&u16le).unwrap();
    assert_eq!(d_u16.encoding, Encoding::Utf16Le);
    assert_eq!(d_u16.text, txt);
}

#[test]
fn persian_normalization_and_bidi_modes() {
    let raw = "سلام، مي خواهم كتاب هاي جديدم را بخوانم? اين خيلي خوب است, 123";
    let norm = normalize_persian(raw, true);
    assert!(norm.contains("می\u{200C}خواهم"));
    assert!(norm.contains("کتاب\u{200C}های"));
    assert!(norm.contains("؟"));
    assert!(norm.contains("،"));
    assert!(norm.contains("۱۲۳"));
    assert!(!norm.contains('ي') && !norm.contains('ك'));

    let wrapped = apply_bidi_mode("سلام دنیا", BidiMode::RlePdf);
    assert!(wrapped.starts_with('\u{202B}') && wrapped.ends_with('\u{202C}'));
    assert_eq!(apply_bidi_mode(&wrapped, BidiMode::RlePdf), wrapped); // idempotent
    assert_eq!(apply_bidi_mode(&wrapped, BidiMode::Strip), "سلام دنیا");
}

#[test]
fn richtext_ast_roundtrip_ass_srt() {
    let ass = "{\\an8\\i1\\c&H00FFFF&}Yellow italic\\NSecond line{\\i0\\c} normal";
    let rt = RichText::parse(ass);
    assert_eq!(rt.alignment, Some(8));
    let html = rt.to_srt_html();
    assert!(html.contains("<i>"));
    assert!(html.contains("#FFFF00"));
    assert!(html.contains('\n'));
    assert_eq!(Color::parse("#FFFF00").unwrap().to_ass_bgr(), "&H00FFFF&");

    let back_ass = RichText::parse(&html).to_ass_text();
    assert!(back_ass.contains("\\i1"));
    assert!(back_ass.contains("\\N"));
}

#[test]
fn permissive_srt_parsing_with_warnings() {
    let messy = "\
00:00:01.200 --> 00:00:03,400 X1:10 Y1:20
First cue without index!
2
00:00:04,000 --> 00:00:06,000
Second cue missing blank line before third
3
00:00:06,500 --> 00:00:08,000
Third cue
";
    let reg = FormatRegistry::with_builtins();
    let report = reg.parse_bytes(messy.as_bytes(), &ParseOptions::default()).unwrap();
    assert_eq!(report.format_id, "srt");
    assert_eq!(report.subtitle.len(), 3);
    assert!(!report.warnings.is_empty());
    assert_eq!(report.subtitle.cues[0].settings.as_deref(), Some("X1:10 Y1:20"));
}

#[test]
fn all_formats_roundtrip() {
    let reg = FormatRegistry::with_builtins();
    let mut sub = Subtitle::new();
    sub.metadata.insert("title".into(), "Test Sub".into());
    sub.push_cue(Timestamp::from_millis(1000), Timestamp::from_millis(3500), "Hello world!");
    sub.push_cue(Timestamp::from_millis(4000), Timestamp::from_millis(6500), "<i>Line one</i>\nLine two");

    for fmt in [
        "srt",
        "vtt",
        "ass",
        "ssa",
        "sami",
        "sbv",
        "srv3",
        "scc",
        "ebu-stl",
        "microdvd",
        "ttml",
        "subviewer",
        "mpl2",
        "tmplayer",
        "lrc",
        "csv",
        "json",
    ] {
        let save_opts = SaveOptions {
            frame_rate: Some(FrameRate::FPS_25),
            ..SaveOptions::default()
        };
        let bytes = reg.save_bytes(&sub, fmt, &save_opts).unwrap();
        let parse_opts = ParseOptions {
            frame_rate: Some(FrameRate::FPS_25),
            format: if fmt == "microdvd" || fmt == "subviewer" || fmt == "mpl2" || fmt == "tmplayer" {
                Some(fmt.into())
            } else {
                None
            },
            ..ParseOptions::default()
        };
        let parsed = reg.parse_bytes(&bytes, &parse_opts).unwrap();
        assert_eq!(parsed.format_id, fmt, "auto-detect mismatch for {fmt}");
        assert_eq!(parsed.subtitle.len(), 2, "cue count mismatch for {fmt}");
        // Plain text of first cue preserved across all codecs
        assert!(parsed.subtitle.cues[0].plain_text().contains("Hello world"), "text lost in {fmt}");
    }
}

#[test]
fn broadcast_ebu_stl_and_cea608_scc_details() {
    let reg = FormatRegistry::with_builtins();
    let mut sub = Subtitle::new();
    sub.metadata.insert("title".into(), "Broadcast Demo".into());
    sub.push_cue(Timestamp::from_millis(2_000), Timestamp::from_millis(5_000), "First broadcast line");
    sub.push_cue(Timestamp::from_millis(6_000), Timestamp::from_millis(9_000), "<i>Italic second</i>\nLine two");

    // Binary EBU STL structure: exact 1024 + 128*N bytes
    let stl = reg
        .save_bytes(&sub, "ebu-stl", &SaveOptions { frame_rate: Some(FrameRate::FPS_25), ..SaveOptions::default() })
        .unwrap();
    assert_eq!(stl.len(), 1024 + 128 * 2);
    assert_eq!(&stl[3..11], b"STL25.01");
    let stl_parsed = reg.parse_bytes(&stl, &ParseOptions::default()).unwrap();
    assert_eq!(stl_parsed.format_id, "ebu-stl");
    assert_eq!(stl_parsed.subtitle.metadata.get("title").map(String::as_str), Some("Broadcast Demo"));
    assert!(stl_parsed.subtitle.cues[1].text.contains("<i>Italic second</i>"));

    // Scenarist SCC / CEA-608 round-trip with odd parity & Pop-On controls
    let scc = reg
        .save_bytes(&sub, "scc", &SaveOptions { frame_rate: Some(FrameRate::FPS_29_97_DF), ..SaveOptions::default() })
        .unwrap();
    let scc_text = std::str::from_utf8(&scc).unwrap();
    assert!(scc_text.starts_with("Scenarist_SCC V1.0"));
    let scc_parsed = reg.parse_bytes(&scc, &ParseOptions::default()).unwrap();
    assert_eq!(scc_parsed.format_id, "scc");
    assert_eq!(scc_parsed.subtitle.len(), 2);
    assert!(scc_parsed.subtitle.cues[0].plain_text().contains("First broadcast line"));
    assert!(scc_parsed.subtitle.cues[1].text.contains("<i>Italic second</i>"));
}

#[test]
fn sami_sbv_srv3_csv_specifics() {
    let reg = FormatRegistry::with_builtins();

    let sami = "<SAMI><BODY><SYNC Start=1000><P Class=ENCC>Hello<br>World</P></SYNC><SYNC Start=3500><P Class=ENCC>&nbsp;</P></SYNC></BODY></SAMI>";
    let p_sami = reg.parse_bytes(sami.as_bytes(), &ParseOptions::default()).unwrap();
    assert_eq!(p_sami.format_id, "sami");
    assert_eq!(p_sami.subtitle.len(), 1);
    assert_eq!(p_sami.subtitle.cues[0].end, Timestamp::from_millis(3500));
    assert_eq!(p_sami.subtitle.cues[0].text, "Hello\nWorld");

    let csv_in = "Number,Start,End,DurationMs,Actor,Style,Text\n1,\"00:00:01,000\",\"00:00:03,000\",2000,Ali,Default,\"Hello, \"\"world\"\"!\"\n";
    let p_csv = reg.parse_bytes(csv_in.as_bytes(), &ParseOptions::default()).unwrap();
    assert_eq!(p_csv.format_id, "csv");
    assert_eq!(p_csv.subtitle.cues[0].actor.as_deref(), Some("Ali"));
    assert_eq!(p_csv.subtitle.cues[0].text, "Hello, \"world\"!");
}

#[test]
fn ass_preserves_custom_column_order_and_comments() {
    let ass = "\
[Script Info]
Title: Custom Order
PlayResX: 1920
PlayResY: 1080

[V4+ Styles]
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding
Style: Default,Vazirmatn,54,&H00FFFFFF,&H0000FFFF,&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,2,1,2,20,20,30,178

[Events]
Format: Start, End, Style, Text
Dialogue: 0:00:01.00,0:00:03.50,Default,سلام، دنیا!
Comment: 0:00:04.00,0:00:05.00,Default,Internal note
";
    let reg = FormatRegistry::with_builtins();
    let report = reg.parse_bytes(ass.as_bytes(), &ParseOptions::default()).unwrap();
    assert_eq!(report.format_id, "ass");
    assert_eq!(report.subtitle.styles[0].font_name, "Vazirmatn");
    assert_eq!(report.subtitle.styles[0].encoding, 178);
    assert_eq!(report.subtitle.cues.len(), 2);
    assert!(!report.subtitle.cues[0].is_comment);
    assert!(report.subtitle.cues[1].is_comment);
}

#[test]
fn fix_common_errors_dry_run_and_idempotency() {
    let mut sub = Subtitle::new();
    sub.push_cue(Timestamp::from_millis(1000), Timestamp::from_millis(3000), "  Hello ,world ..   ");
    sub.push_cue(Timestamp::from_millis(2500), Timestamp::from_millis(2600), "<i>Unclosed italic ''test''");
    sub.push_cue(Timestamp::from_millis(4000), Timestamp::from_millis(6000), "[music] JOHN:   -hi\n-hello");

    let mut opts = FixOptions::default();
    opts.rules.push(FixRule::RemoveHearingImpaired);
    opts.dry_run = true;

    let before = sub.clone();
    let dry_report = apply_fixes(&mut sub, &opts);
    assert!(dry_report.total_changes() > 0);
    assert_eq!(sub, before, "dry-run must not mutate subtitle");

    opts.dry_run = false;
    let real_report = apply_fixes(&mut sub, &opts);
    assert!(real_report.total_changes() > 0);
    assert_eq!(sub.cues[0].text, "Hello, world...");
    assert!(sub.cues[0].end < sub.cues[1].start, "overlap must be fixed");
    assert!(sub.cues[1].text.contains("</i>"), "unclosed tag must be closed");
    assert!(sub.cues[1].text.contains("\"test\""), "double apostrophes fixed");
    assert!(!sub.cues[2].text.contains("[music]"));
    assert!(!sub.cues[2].text.contains("JOHN:"));

    // Second pass should produce zero changes (idempotent!)
    let pass2 = apply_fixes(&mut sub, &opts);
    assert_eq!(pass2.total_changes(), 0, "expected idempotency, got: {:?}", pass2.changes);
}

#[test]
fn autobreak_respects_tags_and_persian_conjunctions() {
    let en = "<i>I wanted to tell you that everything is going to be completely fine</i>";
    let wrapped = auto_break_line(en, &BreakOptions::default());
    assert_eq!(wrapped.lines().count(), 2);
    assert!(!wrapped.contains("<\ni") && !wrapped.contains("</\ni"));

    let fa = "ما همه می‌دانیم که این راه طولانی است اما در نهایت به مقصد می‌رسیم";
    let wrapped_fa = auto_break_line(fa, &BreakOptions::default());
    assert_eq!(wrapped_fa.lines().count(), 2);
    let second_line = wrapped_fa.lines().nth(1).unwrap();
    assert!(second_line.starts_with("اما ") || second_line.starts_with("که "), "unexpected break: {wrapped_fa}");
}

#[test]
fn qc_linter_detects_issues() {
    let mut sub = Subtitle::new();
    sub.push_cue(
        Timestamp::from_millis(1000),
        Timestamp::from_millis(1400),
        "This is a way too fast and extremely long single subtitle line exceeding forty two chars",
    );
    sub.push_cue(Timestamp::from_millis(1200), Timestamp::from_millis(2500), "Overlapping cue");

    let report = check_qc(&sub, &QcProfile::NETFLIX_EN);
    assert!(report.error_count >= 1);
    assert!(report.issues.iter().any(|i| i.code == "qc.overlap" && i.severity == QcSeverity::Error));
    assert!(report.issues.iter().any(|i| i.code == "qc.cps_high"));
    assert!(report.issues.iter().any(|i| i.code == "qc.line_too_long"));
    assert!(report.issues.iter().any(|i| i.code == "qc.short_duration"));
}

#[test]
fn linear_sync_multi_point_and_shot_snap() {
    let mut sub = Subtitle::new();
    sub.push_cue(Timestamp::from_millis(10_000), Timestamp::from_millis(12_000), "A");
    sub.push_cue(Timestamp::from_millis(60_000), Timestamp::from_millis(62_000), "B");

    // True mapping: t' = 1.001 * t + 2_000_000 us
    let points = vec![
        (Timestamp::from_millis(0), Timestamp::from_millis(2_000)),
        (Timestamp::from_millis(50_000), Timestamp::from_millis(52_050)),
        (Timestamp::from_millis(100_000), Timestamp::from_millis(102_100)),
    ];
    let model = LinearSync::fit_points(&points).unwrap();
    model.apply(&mut sub);
    assert_eq!(sub.cues[0].start, Timestamp::from_millis(12_010));
    assert_eq!(sub.cues[1].start, Timestamp::from_millis(62_060));

    let cuts = vec![Timestamp::from_millis(12_000)];
    let snapped = snap_to_shot_changes(&mut sub, &cuts, Timestamp::from_millis(150), Timestamp::from_millis(80));
    assert_eq!(snapped, 1);
    assert_eq!(sub.cues[0].start, Timestamp::from_millis(12_080));

    change_frame_rate(&mut sub, FrameRate::FPS_25, FrameRate::FPS_23_976).unwrap();
    assert_eq!(sub.frame_rate, Some(FrameRate::FPS_23_976));
}

#[test]
fn search_replace_ignores_tags_and_history_undo_redo() {
    let mut sub = Subtitle::new();
    sub.push_cue(Timestamp::from_millis(0), Timestamp::from_millis(2000), "<font color=\"white\"><i>I like it</i></font>");

    let opts = SearchOptions {
        case_sensitive: false,
        whole_word: true,
        ignore_tags: true,
    };
    let hits = find_all(&sub, "i", &opts);
    assert_eq!(hits.len(), 1, "should match only pronoun 'I', not <i> tag");

    let mut hist = HistoryStack::new(10);
    let n = hist.execute("replace", &mut sub, |d| replace_all(d, "i", "We", &opts));
    assert_eq!(n, 1);
    assert_eq!(sub.cues[0].text, "<font color=\"white\"><i>We like it</i></font>");
    assert!(hist.can_undo());

    hist.undo(&mut sub);
    assert_eq!(sub.cues[0].text, "<font color=\"white\"><i>I like it</i></font>");
    hist.redo(&mut sub);
    assert_eq!(sub.cues[0].text, "<font color=\"white\"><i>We like it</i></font>");
}

#[test]
fn split_merge_and_bilingual() {
    let mut en = Subtitle::new();
    en.push_cue(Timestamp::from_millis(1000), Timestamp::from_millis(5000), "First line\nSecond line");
    split_cue(&mut en, 0).unwrap();
    assert_eq!(en.len(), 2);
    merge_cues(&mut en, 0, true).unwrap();
    assert_eq!(en.len(), 1);
    assert!(en.cues[0].text.starts_with("- First line\n- Second line"));

    let mut fa = Subtitle::new();
    fa.push_cue(Timestamp::from_millis(1100), Timestamp::from_millis(4900), "خط اول\nخط دوم");
    let bi = merge_bilingual(&en, &fa, Some("#FFFF00"), Timestamp::from_millis(250));
    assert_eq!(bi.len(), 1);
    assert!(bi.cues[0].text.contains("#FFFF00"));
    assert!(bi.cues[0].text.contains("خط اول"));
}

#[test]
fn regression_fixes_for_audited_quality_bugs() {
    let reg = FormatRegistry::with_builtins();

    // 1. Angle brackets in prose must NOT be eaten as `<b>` tags.
    let rt = RichText::parse("x < b and c > y");
    assert_eq!(rt.to_plain_text(), "x < b and c > y");

    // 2. Overlapping nested tags `<b><i>hi</b> there</i>` must keep italic until `</i>`.
    let nested = RichText::parse("<b><i>hi</b> there</i>");
    assert_eq!(nested.spans.len(), 2);
    assert!(nested.spans[0].style.bold && nested.spans[0].style.italic);
    assert!(!nested.spans[1].style.bold && nested.spans[1].style.italic);

    // 3. Multi-speaker WebVTT must NOT strip the first `<v>` and corrupt the second.
    let vtt = "WEBVTT\n\n00:00:01.000 --> 00:00:03.000\n<v Ali>Hi</v>\n<v Sara>Hello</v>\n";
    let p_vtt = reg.parse_bytes(vtt.as_bytes(), &ParseOptions::default()).unwrap();
    assert_eq!(p_vtt.subtitle.cues[0].actor, None);
    assert!(p_vtt.subtitle.cues[0].text.contains("<v Ali>Hi</v>"));
    assert!(p_vtt.subtitle.cues[0].text.contains("<v Sara>Hello</v>"));

    // 4. TTML non-italic `<span>` after an italic `<span>` must NOT emit stray `</i>`.
    let ttml = "<tt><body><div><p begin=\"00:00:01.000\" end=\"00:00:03.000\"><span tts:fontStyle=\"italic\">hi</span> and <span>bye</span></p></div></body></tt>";
    let p_ttml = reg.parse_bytes(ttml.as_bytes(), &ParseOptions::default()).unwrap();
    assert_eq!(p_ttml.subtitle.cues[0].text, "<i>hi</i> and bye");

    // 5. XML attribute lookup must check whitespace boundaries (`group=` != `p=`).
    let srv3 = "<?xml version=\"1.0\"?><timedtext format=\"3\"><head><pen id=\"1\" i=\"1\"/></head><body><p group=\"1\" t=\"1000\" d=\"2000\">Plain text</p></body></timedtext>";
    let p_srv3 = reg.parse_bytes(srv3.as_bytes(), &ParseOptions::default()).unwrap();
    assert_eq!(p_srv3.subtitle.cues[0].text, "Plain text");

    // 6. Unicode case-fold length change (`İ` -> `i\u{0307}`) must never panic in search.
    let mut sub = Subtitle::new();
    sub.push_cue(Timestamp::from_millis(0), Timestamp::from_millis(1000), "İstanbul city");
    let hits = find_all(&sub, "istanbul", &SearchOptions::default());
    assert!(hits.is_empty() || hits[0].byte_end <= sub.cues[0].text.len());

    // 7. Tight overlap (50 ms gap) must resolve cleanly without staying overlapped.
    let mut tight = Subtitle::new();
    tight.push_cue(Timestamp::from_millis(1000), Timestamp::from_millis(1500), "A");
    tight.push_cue(Timestamp::from_millis(1050), Timestamp::from_millis(2000), "B");
    let fix_opts = FixOptions {
        rules: vec![FixRule::FixOverlappingTimecodes],
        min_gap_ms: 40,
        ..FixOptions::default()
    };
    let r1 = apply_fixes(&mut tight, &fix_opts);
    assert_eq!(r1.total_changes(), 1);
    assert!(tight.cues[0].end <= tight.cues[1].start - Timestamp::from_millis(40));
    let r2 = apply_fixes(&mut tight, &fix_opts);
    assert_eq!(r2.total_changes(), 0);

    // 8. EBU STL extension chaining for cues longer than 112 bytes.
    let mut long_sub = Subtitle::new();
    let long_text = "A".repeat(150);
    long_sub.push_cue(Timestamp::from_millis(1000), Timestamp::from_millis(4000), long_text.clone());
    let stl_bytes = reg
        .save_bytes(&long_sub, "ebu-stl", &SaveOptions { frame_rate: Some(FrameRate::FPS_25), ..SaveOptions::default() })
        .unwrap();
    assert_eq!(stl_bytes.len(), 1024 + 128 * 2);
    let stl_back = reg.parse_bytes(&stl_bytes, &ParseOptions::default()).unwrap();
    assert_eq!(stl_back.subtitle.cues[0].text.len(), 150);

    // 9. Multi-line italic in CEA-608 SCC preserves italic on BOTH lines.
    let mut scc_sub = Subtitle::new();
    scc_sub.push_cue(Timestamp::from_millis(2000), Timestamp::from_millis(5000), "<i>Line A\nLine B</i>");
    let scc_bytes = reg
        .save_bytes(&scc_sub, "scc", &SaveOptions { frame_rate: Some(FrameRate::FPS_29_97_DF), ..SaveOptions::default() })
        .unwrap();
    let scc_back = reg.parse_bytes(&scc_bytes, &ParseOptions::default()).unwrap();
    assert_eq!(scc_back.subtitle.cues[0].text, "<i>Line A</i>\n<i>Line B</i>");
}
