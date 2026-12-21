//! Comprehensive tests for Priority 1 upgrades:
//! - 36 `FixCommonErrors` rules (single-pass idempotency & exact outputs)
//! - `tools` (`split_long_lines`, `move_word_up/down`, `remove_interjections`, `merge_same_text`,
//!   `resample_ass_resolution`, `beautify_timecodes`)
//! - `WhisperJsonFormat` (OpenAI Whisper + AWS Transcribe JSON)
//! - `EbuTtDFormat` (EBU-TT-D / IMSC 1.1 with auto RTL direction)

use subcore::fix::{FixOptions, FixRule, apply_fixes};
use subcore::formats::{FormatRegistry, ParseOptions, SaveOptions};
use subcore::model::StyleDef;
use subcore::time::{FrameRate, Timestamp};
use subcore::tools::{
    DEFAULT_INTERJECTIONS, beautify_timecodes, merge_same_text, move_word_down, move_word_up,
    remove_interjections, resample_ass_resolution, split_long_lines,
};
use subcore::Subtitle;

#[test]
fn fix_new_rules_individual_and_idempotent() {
    let mut sub = Subtitle::new();
    sub.push_cue(Timestamp::from_millis(1000), Timestamp::from_millis(3000), ">> # Look at thIs !. 1 000 #");
    sub.push_cue(Timestamp::from_millis(3500), Timestamp::from_millis(5500), "- Wait! - Come back!");
    sub.push_cue(Timestamp::from_millis(6000), Timestamp::from_millis(8000), "...after period line");
    sub.push_cue(Timestamp::from_millis(8500), Timestamp::from_millis(10500), "said: hello world");
    sub.push_cue(Timestamp::from_millis(11000), Timestamp::from_millis(13000), "laughs]");
    sub.push_cue(Timestamp::from_millis(13500), Timestamp::from_millis(15500), "\"Unclosed quote");

    let opts = FixOptions {
        rules: vec![
            FixRule::FixDoubleGreaterThan,
            FixRule::FixMusicNotation,
            FixRule::FixUppercaseIInsideWords,
            FixRule::FixUnneededPeriods,
            FixRule::FixSpacesAroundPunctuation,
            FixRule::RemoveSpaceBetweenNumbers,
            FixRule::FixDialogsOnOneLine,
            FixRule::FixUnnecessaryLeadingDots,
            FixRule::FixStartWithUppercaseLetterAfterColon,
            FixRule::FixStartWithUppercaseLetterAfterParagraph,
            FixRule::FixMissingOpenBracket,
            FixRule::AddMissingQuotes,
        ],
        ..FixOptions::default()
    };

    let r1 = apply_fixes(&mut sub, &opts);
    assert!(r1.total_changes() > 0);
    assert_eq!(sub.cues[0].text, "♪ Look at this! 1000 ♪");
    assert_eq!(sub.cues[1].text, "- Wait!\n- Come back!");
    assert_eq!(sub.cues[2].text, "After period line");
    assert_eq!(sub.cues[3].text, "said: Hello world");
    assert_eq!(sub.cues[4].text, "[laughs]");
    assert_eq!(sub.cues[5].text, "\"Unclosed quote\"");

    let r2 = apply_fixes(&mut sub, &opts);
    assert_eq!(r2.total_changes(), 0, "expected single-pass idempotency, got: {:?}", r2.changes);
}

#[test]
fn fix_double_dash_single_line_dash_spanish_and_3plus_lines() {
    let mut sub = Subtitle::new();
    sub.push_cue(Timestamp::from_millis(0), Timestamp::from_millis(2000), "- Solo non dialog");
    sub.push_cue(Timestamp::from_millis(2500), Timestamp::from_millis(4500), "Wait -- what?");
    sub.push_cue(Timestamp::from_millis(5000), Timestamp::from_millis(7000), "First longer line\nSecond longer line\nThird longer line\nFourth longer line");
    sub.push_cue(Timestamp::from_millis(7500), Timestamp::from_millis(9500), "Como estas?");

    let opts = FixOptions {
        rules: vec![
            FixRule::FixHyphensRemoveDashSingleLine,
            FixRule::FixDoubleDash,
            FixRule::Fix3PlusLines,
        ],
        max_line_length: 42,
        ..FixOptions::default()
    };
    apply_fixes(&mut sub, &opts);
    assert_eq!(sub.cues[0].text, "Solo non dialog");
    assert_eq!(sub.cues[1].text, "Wait — what?");
    assert_eq!(sub.cues[2].line_count(), 2);

    let mut es = Subtitle::new();
    es.push_cue(Timestamp::from_millis(0), Timestamp::from_millis(2000), "Como estas?");
    apply_fixes(
        &mut es,
        &FixOptions {
            rules: vec![FixRule::FixSpanishInvertedMarks],
            ..FixOptions::default()
        },
    );
    assert_eq!(es.cues[0].text, "¿Como estas?");
    assert_eq!(FixRule::all_rules().len(), 42);
}

#[test]
fn tools_split_long_lines_move_word_interjections_and_merge_same() {
    // MoveWordUp / MoveWordDown
    assert_eq!(move_word_down("Hello big world\nfriend"), "Hello big\nworld friend");
    assert_eq!(move_word_up("Hello big\nworld friend"), "Hello big world\nfriend");

    // SplitLongLinesHelper
    let mut long = Subtitle::new();
    long.push_cue(
        Timestamp::from_millis(0),
        Timestamp::from_millis(8000),
        "This is an extraordinarily long subtitle paragraph that definitely needs to be split across multiple separate cues so viewers can read it comfortably",
    );
    let added = split_long_lines(&mut long, 42, 2, 40);
    assert!(added >= 1);
    assert!(long.len() >= 2);
    assert_eq!(long.cues[0].start, Timestamp::from_millis(0));
    assert_eq!(long.cues.last().unwrap().end, Timestamp::from_millis(8000));
    assert!(long.cues[0].end < long.cues[1].start);

    // RemoveInterjections
    let mut fillers = Subtitle::new();
    fillers.push_cue(Timestamp::from_millis(0), Timestamp::from_millis(1000), "Uh, hmm");
    fillers.push_cue(Timestamp::from_millis(1500), Timestamp::from_millis(3000), "Um, hello there");
    let changed = remove_interjections(&mut fillers, DEFAULT_INTERJECTIONS);
    assert_eq!(changed, 2);
    assert_eq!(fillers.len(), 1);
    assert_eq!(fillers.cues[0].text, "hello there");

    // MergeSameText (roll-up captions)
    let mut rollup = Subtitle::new();
    rollup.push_cue(Timestamp::from_millis(0), Timestamp::from_millis(1000), "Same line");
    rollup.push_cue(Timestamp::from_millis(1050), Timestamp::from_millis(2500), "<i>Same line</i>");
    let merged = merge_same_text(&mut rollup, 200);
    assert_eq!(merged, 1);
    assert_eq!(rollup.len(), 1);
    assert_eq!(rollup.cues[0].end, Timestamp::from_millis(2500));
}

#[test]
fn tools_assa_resampler_and_beautify_timecodes() {
    let mut ass = Subtitle::new();
    ass.metadata.insert("PlayResX".into(), "1920".into());
    ass.metadata.insert("PlayResY".into(), "1080".into());
    ass.styles.push(StyleDef {
        font_size: 60,
        outline_x10: 40,
        shadow_x10: 20,
        margin_l: 40,
        margin_r: 40,
        margin_v: 60,
        ..StyleDef::default()
    });
    ass.push_cue(
        Timestamp::from_millis(1015),
        Timestamp::from_millis(3990),
        "{\\pos(960,540)\\fs40}Centered",
    );
    ass.cues[0].margin_v = 20;

    // Halve resolution: 1920x1080 -> 960x540
    resample_ass_resolution(&mut ass, 960, 540);
    assert_eq!(ass.metadata.get("PlayResX").map(String::as_str), Some("960"));
    assert_eq!(ass.metadata.get("PlayResY").map(String::as_str), Some("540"));
    assert_eq!(ass.styles[0].font_size, 30);
    assert_eq!(ass.styles[0].outline_x10, 20);
    assert_eq!(ass.styles[0].margin_v, 30);
    assert_eq!(ass.cues[0].margin_v, 10);
    assert_eq!(ass.cues[0].text, "{\\pos(480,270)\\fs20}Centered");

    // TimeCodesBeautifier: snap near 1000ms cut + frame-quantize to 25 fps (40ms grid)
    let modified = beautify_timecodes(&mut ass, FrameRate::FPS_25, &[Timestamp::from_millis(1000)], 100, 80);
    assert_eq!(modified, 1);
    assert_eq!(ass.cues[0].start.as_millis_rounded() % 40, 0);
    assert_eq!(ass.cues[0].end.as_millis_rounded() % 40, 0);
}

#[test]
fn whisper_and_aws_transcribe_json_roundtrip() {
    let reg = FormatRegistry::with_builtins();

    let whisper = r#"{
  "language": "fa",
  "segments": [
    { "id": 0, "start": 0.5, "end": 2.75, "text": "سلام دنیا" },
    { "id": 1, "start": 3.0, "end": 5.2, "text": "خوش آمدید", "speaker": "Host" }
  ]
}"#;
    let p = reg.parse_bytes(whisper.as_bytes(), &ParseOptions::default()).unwrap();
    assert_eq!(p.format_id, "whisper-json");
    assert_eq!(p.subtitle.metadata.get("language").map(String::as_str), Some("fa"));
    assert_eq!(p.subtitle.len(), 2);
    assert_eq!(p.subtitle.cues[0].start, Timestamp::from_millis(500));
    assert_eq!(p.subtitle.cues[1].actor.as_deref(), Some("Host"));

    let saved = reg.save_bytes(&p.subtitle, "whisper-json", &SaveOptions::default()).unwrap();
    let again = reg.parse_bytes(&saved, &ParseOptions::default()).unwrap();
    assert_eq!(again.subtitle.len(), 2);
    assert_eq!(again.subtitle.cues[0].text, "سلام دنیا");

    let aws = r#"{
  "results": {
    "items": [
      { "start_time": "0.10", "end_time": "0.40", "alternatives": [{"content": "Hello"}], "type": "pronunciation" },
      { "start_time": "0.45", "end_time": "0.90", "alternatives": [{"content": "world"}], "type": "pronunciation" },
      { "alternatives": [{"content": "!"}], "type": "punctuation" }
    ]
  }
}"#;
    let pa = reg.parse_bytes(aws.as_bytes(), &ParseOptions::default()).unwrap();
    assert_eq!(pa.format_id, "whisper-json");
    assert_eq!(pa.subtitle.len(), 1);
    assert_eq!(pa.subtitle.cues[0].text, "Hello world!");
}

#[test]
fn ebu_tt_d_imsc11_auto_rtl_and_roundtrip() {
    let reg = FormatRegistry::with_builtins();
    let mut fa = Subtitle::new();
    fa.push_cue(Timestamp::from_millis(1000), Timestamp::from_millis(3500), "<i>سلام دنیا</i>");
    fa.push_cue(Timestamp::from_millis(4000), Timestamp::from_millis(6500), "{\\an8}عنوان بالا");

    let bytes = reg.save_bytes(&fa, "ebu-tt-d", &SaveOptions::default()).unwrap();
    let xml = std::str::from_utf8(&bytes).unwrap();
    assert!(xml.contains("ttp:timeBase=\"media\""));
    assert!(xml.contains("tts:direction=\"rtl\""));
    assert!(xml.contains("region=\"top\""));

    let parsed = reg.parse_bytes(&bytes, &ParseOptions::default()).unwrap();
    assert_eq!(parsed.format_id, "ebu-tt-d");
    assert_eq!(parsed.subtitle.len(), 2);
    assert!(parsed.subtitle.cues[0].text.contains("<i>سلام دنیا</i>"));
}
