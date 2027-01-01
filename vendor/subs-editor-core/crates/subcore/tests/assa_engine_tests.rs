//! Comprehensive `libse`-parity tests for `subcore::assa`:
//! - `ResamplerTest.cs` (font, blur, fscx/fscy, pos, negative/decimal pos, clip/iclip, \p1/\p2 drawings)
//! - `LayoutResolutionTest.cs` (libass 0.17+ `LayoutResX`/`LayoutResY` & display aspect math)
//! - `AssaFontScaleRunsTest.cs` (`has_size_tags`, `\fs`, `\fscx`, relative `\fs±`, `\r`, `\t(...)`, line breaks)
//! - `AssaCommentBlockCountTest.cs` (`remove_ssa_tags`, `calculate_length_assa`, `remove_comment_blocks`, `is_comment_only`)
//! - `AssaLineBreakToSrtTest.cs` (`\N`/`\n` single-cue conversion & `ass_to_srt_text`)
//! - Karaoke engine (`\k`, `\kf`, `\ko`, `\K`), Style Manager, selection-scoped overrides, and JSON-RPC 2.0 `assa.*` endpoints.

use subcore::assa::*;
use subcore::formats::{FormatRegistry, ParseOptions, SaveOptions};
use subcore::text_length::TextLengthStrategy;
use subcore::{Color, Cue, CueSelection, SessionHost, StyleDef, Subtitle, Timestamp};

fn ts(ms: i64) -> Timestamp {
    Timestamp::from_millis(ms)
}

// =========================================================================
// 1. ResamplerTest.cs parity (all 15 libse tests + full document resample)
// =========================================================================

#[test]
fn resampler_override_font_and_blur_tags_match_libse() {
    assert_eq!(
        resample_override_tags_font(100, 200, 100, 200, r"{\fs10}Hallo!"),
        r"{\fs20}Hallo!"
    );
    assert_eq!(
        resample_override_tags_font(100, 200, 100, 200, r"{\fs10}Hallo! {\fs20}Hallo!"),
        r"{\fs20}Hallo! {\fs40}Hallo!"
    );
    assert_eq!(
        resample_override_tags_font(100, 200, 100, 200, r"{\fs10\fs20\fs30}Hallo!"),
        r"{\fs20\fs40\fs60}Hallo!"
    );
    assert_eq!(
        resample_override_tags_font(100, 200, 100, 200, r"{\blur1.111}Hallo!"),
        r"{\blur2.2}Hallo!"
    );
    assert_eq!(
        resample_override_tags_font(1280, 1920, 720, 1080, r"{\blur0.667}Hallo!"),
        r"{\blur1}Hallo!"
    );
    // \fscx / \fscy are percentage scales and must NOT change.
    assert_eq!(
        resample_override_tags_font(100, 200, 100, 200, r"{\fscx110\fscy138}Hallo!"),
        r"{\fscx110\fscy138}Hallo!"
    );
    // Relative font-size deltas keep their +/- sign.
    assert_eq!(
        resample_override_tags_font(100, 200, 100, 200, r"{\fs+10}A{\fs-5}B"),
        r"{\fs+20}A{\fs-10}B"
    );
}

#[test]
fn resampler_override_position_move_org_and_rect_clip_match_libse() {
    assert_eq!(
        resample_override_tags_position(100, 200, 100, 200, r"{\pos(10,20)}Hallo!"),
        r"{\pos(20,40)}Hallo!"
    );
    assert_eq!(
        resample_override_tags_position(100, 200, 100, 200, r"{\pos(10,20)\pos(20,30)}Hallo!"),
        r"{\pos(20,40)\pos(40,60)}Hallo!"
    );
    assert_eq!(
        resample_override_tags_position(100, 200, 100, 200, r"{\pos(-10,20)\pos(20,-30)}Hallo!"),
        r"{\pos(-20,40)\pos(40,-60)}Hallo!"
    );
    assert_eq!(
        resample_override_tags_position(
            100,
            200,
            100,
            200,
            r"{\pos(10.111,20.222)\pos(20.333,30.444)}Hallo!"
        ),
        r"{\pos(20.2,40.4)\pos(40.7,60.9)}Hallo!"
    );
    assert_eq!(
        resample_override_tags_position(
            100,
            200,
            100,
            200,
            r"{\move(10,20,30,40,100,500)\org(50,60)\clip(1,2,3,4)}Hi"
        ),
        r"{\move(20,40,60,80,100,500)\org(100,120)\clip(2,4,6,8)}Hi"
    );
}

#[test]
fn resampler_override_vector_drawings_and_iclip_match_libse() {
    assert_eq!(
        resample_override_tags_drawing(
            100,
            200,
            100,
            200,
            r"{\iclip(m 0 0 l 100 0 100 100 0 100)}"
        ),
        r"{\iclip(m 0 0 l 200 0 200 200 0 200)}"
    );
    assert_eq!(
        resample_override_tags_drawing(
            100,
            200,
            100,
            200,
            r"{\p1}m 0 0 l 100 0 100 100 0 100{\p0}"
        ),
        r"{\p1}m 0 0 l 200 0 200 200 0 200{\p0}"
    );
    assert_eq!(
        resample_override_tags_drawing(
            100,
            200,
            100,
            200,
            r"{\p2}m 0 0 l 100 0 100 100 0 100{\p0}"
        ),
        r"{\p2}m 0 0 l 200 0 200 200 0 200{\p0}"
    );
    assert_eq!(
        resample_override_tags_drawing(
            100,
            200,
            100,
            200,
            r"{\p1}m 0 0 l 100.1 0.2 100 100 0 100{\p0}"
        ),
        r"{\p1}m 0 0 l 200.2 0.4 200 200 0 200{\p0}"
    );
    assert_eq!(
        resample_override_tags_drawing(
            100,
            200,
            100,
            200,
            r"{\p1\an7}m 0 0 l 100.1 0.2 100 100 0 100{\p0}"
        ),
        r"{\p1\an7}m 0 0 l 200.2 0.4 200 200 0 200{\p0}"
    );
    assert_eq!(
        resample_override_tags_drawing(
            100,
            200,
            100,
            200,
            r"{\p1\an7}m 0 0 l 100.1 0.2 100 100 0 100"
        ),
        r"{\p1\an7}m 0 0 l 200.2 0.4 200 200 0 200"
    );
    let multiline_in = "{\\an7\\p1}m 0 0 l 100 0 100 100 0 100{\\p0}\r\n{\\iclip(m 0 0 l 100 0 100 100 0 100)}";
    let multiline_out = "{\\an7\\p1}m 0 0 l 200 0 200 200 0 200{\\p0}\r\n{\\iclip(m 0 0 l 200 0 200 200 0 200)}";
    assert_eq!(
        resample_override_tags_drawing(100, 200, 100, 200, multiline_in),
        multiline_out
    );
}

#[test]
fn resample_ass_full_scales_styles_margins_tags_and_layout_res() {
    let mut sub = Subtitle::new();
    set_play_res(&mut sub, 1440, 1080);
    set_layout_resolution(&mut sub, 1920, 1080);
    sub.styles.push(StyleDef {
        name: "Default".into(),
        font_size: 40,
        outline_x10: 20,
        shadow_x10: 10,
        margin_l: 30,
        margin_r: 30,
        margin_v: 20,
        ..StyleDef::default()
    });
    let mut c = Cue::new(1, ts(1000), ts(3000), r"{\pos(720,540)\fs40}Centered");
    c.margin_l = 15;
    c.margin_v = 10;
    sub.cues.push(c);

    // Stretch 4:3 (1440x1080) -> 16:9 (1920x1080): X scales by 4/3, Y scales by 1.
    let changed = resample_ass_full(&mut sub, 1920, 1080).unwrap();
    assert_eq!(changed, 1);
    assert_eq!(get_play_res(&sub), Some((1920, 1080)));
    assert_eq!(get_layout_resolution(&sub), Some((2560, 1080)));
    assert_eq!(sub.styles[0].font_size, 40);
    assert_eq!(sub.styles[0].margin_l, 40);
    assert_eq!(sub.styles[0].margin_v, 20);
    assert_eq!(sub.cues[0].margin_l, 20);
    assert_eq!(sub.cues[0].text, r"{\pos(960,540)\fs40}Centered");
}

// =========================================================================
// 2. LayoutResolutionTest.cs parity (libass 0.17+)
// =========================================================================

#[test]
fn layout_resolution_get_set_remove_and_ass_round_trip() {
    let mut sub = Subtitle::new();
    assert_eq!(get_layout_resolution(&sub), None);

    // Missing LayoutResY or zero/invalid -> None
    sub.metadata.insert("LayoutResX".into(), "1024".into());
    assert_eq!(get_layout_resolution(&sub), None);
    sub.metadata.insert("LayoutResX".into(), "0".into());
    sub.metadata.insert("LayoutResY".into(), "576".into());
    assert_eq!(get_layout_resolution(&sub), None);
    sub.metadata.insert("LayoutResX".into(), "abc".into());
    assert_eq!(get_layout_resolution(&sub), None);

    // Set without touching PlayRes
    set_play_res(&mut sub, 1920, 1080);
    set_layout_resolution(&mut sub, 1280, 720);
    set_layout_resolution(&mut sub, 1024, 576);
    assert_eq!(get_layout_resolution(&sub), Some((1024, 576)));
    assert_eq!(get_play_res(&sub), Some((1920, 1080)));

    // ASS format save + reload preserves LayoutResX / LayoutResY
    sub.push_cue(ts(1000), ts(2000), "Hello");
    let reg = FormatRegistry::with_builtins();
    let ass_bytes = reg
        .save_bytes(&sub, "ass", &SaveOptions::default())
        .unwrap();
    let ass_text = String::from_utf8(ass_bytes).unwrap();
    assert!(ass_text.contains("LayoutResX: 1024"));
    assert!(ass_text.contains("LayoutResY: 576"));

    let reloaded = reg
        .parse_bytes(ass_text.as_bytes(), &ParseOptions::default())
        .unwrap()
        .subtitle;
    assert_eq!(get_layout_resolution(&reloaded), Some((1024, 576)));

    // Passing (0, 0) removes both keys cleanly
    let mut cleared = reloaded;
    set_layout_resolution(&mut cleared, 0, 0);
    assert_eq!(get_layout_resolution(&cleared), None);
    assert!(!cleared.metadata.contains_key("LayoutResX"));
    assert!(!cleared.metadata.contains_key("LayoutResY"));
}

#[test]
fn layout_resolution_after_resample_and_display_resolution_match_libse() {
    // AfterResample_FollowsAspectRatioChangeOnly
    assert_eq!(
        layout_resolution_after_resample(1920, 1080, 1280, 720, 1920, 1080),
        (1920, 1080)
    );
    assert_eq!(
        layout_resolution_after_resample(1920, 1080, 640, 480, 1440, 1080),
        (1920, 1080)
    );
    assert_eq!(
        layout_resolution_after_resample(1920, 1080, 1440, 1080, 1920, 1080),
        (2560, 1080)
    );
    assert_eq!(
        layout_resolution_after_resample(1024, 576, 720, 576, 1024, 576),
        (1456, 576)
    );

    // DisplayResolution_WidensToDisplayAspect
    assert_eq!(display_resolution(720, 576, 16.0 / 9.0), (1024, 576));
    assert_eq!(display_resolution(720, 576, 4.0 / 3.0), (768, 576));
    assert_eq!(display_resolution(720, 480, 4.0 / 3.0), (720, 540));
    assert_eq!(display_resolution(1920, 1080, 16.0 / 9.0), (1920, 1080));
    assert_eq!(display_resolution(1920, 1080, 0.0), (1920, 1080));
}

// =========================================================================
// 3. AssaFontScaleRunsTest.cs parity
// =========================================================================

#[test]
fn font_scale_runs_has_size_tags_and_basic_scaling() {
    assert!(!has_size_tags("Hello"));
    assert!(!has_size_tags(r"{\i1}Hello"));
    assert!(!has_size_tags(r#"<font size="30">Hello</font>"#));
    assert!(has_size_tags(r"{\fs30}Hello"));
    assert!(has_size_tags(r"{\fscx80}Hello"));
    assert!(has_size_tags(r"{\i1\r}Hello"));

    // Untagged
    let untagged = font_scale_runs("Hello there", 60.0, 100.0);
    assert_eq!(untagged.len(), 1);
    assert_eq!(untagged[0].len(), 1);
    assert_eq!(untagged[0][0].text, "Hello there");
    assert!((untagged[0][0].scale - 1.0).abs() < 1e-6);

    // Relative to style font size & scaleX multiply
    let r1 = font_scale_runs(r"{\fs30}Hello", 60.0, 100.0);
    assert!((r1[0][0].scale - 0.5).abs() < 1e-6);
    let r2 = font_scale_runs(r"{\fs30\fscx50}Hello", 60.0, 100.0);
    assert!((r2[0][0].scale - 0.25).abs() < 1e-6);
    // Style already at 80% scaleX -> setting \fscx80 keeps relative scale = 1.0
    let r3 = font_scale_runs(r"{\fscx80}Hello", 60.0, 80.0);
    assert!((r3[0][0].scale - 1.0).abs() < 1e-6);
}

#[test]
fn font_scale_runs_mixed_reset_relative_animation_and_breaks() {
    // Mixed runs + \fs reset
    let mixed = font_scale_runs(r"Big {\fs30}small{\fs} big again", 60.0, 100.0);
    assert_eq!(mixed[0].len(), 3);
    assert_eq!(mixed[0][0].text, "Big ");
    assert!((mixed[0][0].scale - 1.0).abs() < 1e-6);
    assert_eq!(mixed[0][1].text, "small");
    assert!((mixed[0][1].scale - 0.5).abs() < 1e-6);
    assert_eq!(mixed[0][2].text, " big again");
    assert!((mixed[0][2].scale - 1.0).abs() < 1e-6);

    // \r and \rAlt reset to style
    let reset = font_scale_runs(r"{\fs30\fscx50}a{\r}b{\fs120}c{\rAlt}d", 60.0, 100.0);
    let scales: Vec<f64> = reset[0].iter().map(|r| r.scale).collect();
    assert_eq!(scales, vec![0.25, 1.0, 2.0, 1.0]);

    // Relative \fs+20 / \fs-30
    let rel = font_scale_runs(r"{\fs40}a{\fs+20}b{\fs-30}c", 80.0, 100.0);
    let rel_scales: Vec<f64> = rel[0].iter().map(|r| r.scale).collect();
    assert_eq!(rel_scales, vec![0.5, 0.75, 0.375]);

    // Tags that do NOT change start width
    for sample in [
        r"{\fscy50}Hello",
        r"{\fsp5}Hello",
        r"{\fsvp10}Hello",
        r"{\t(0,500,\fs10)}Hello",
        r"{\fs0}Hello",
        r"{\fsabc}Hello",
    ] {
        let lines = font_scale_runs(sample, 60.0, 100.0);
        assert_eq!(lines[0][0].text, "Hello", "sample: {sample}");
        assert!((lines[0][0].scale - 1.0).abs() < 1e-6, "sample: {sample}");
    }

    // Tags AFTER \t(...) still apply!
    let after_anim = font_scale_runs(r"{\t(0,500,\fs10)\fs30}Hello", 60.0, 100.0);
    assert!((after_anim[0][0].scale - 0.5).abs() < 1e-6);

    // Line breaks split lines while preserving tag state
    let multi = font_scale_runs("{\\fs30}One\\NTwo\r\nThree\\nFour", 60.0, 100.0);
    assert_eq!(multi.len(), 4);
    let texts: Vec<&str> = multi.iter().map(|l| l[0].text.as_str()).collect();
    assert_eq!(texts, vec!["One", "Two", "Three", "Four"]);
    assert!(multi.iter().all(|l| (l[0].scale - 0.5).abs() < 1e-6));

    // HTML tags and \h preserved verbatim; unclosed brace stays plain text at scale 1
    let html = font_scale_runs(r"{\fs30}<i>Hi\hthere</i>", 60.0, 100.0);
    assert_eq!(html[0][0].text, r"<i>Hi\hthere</i>");
    let unclosed = font_scale_runs(r"{\fs30 Hello", 60.0, 100.0);
    assert_eq!(unclosed[0][0].text, r"{\fs30 Hello");
    assert!((unclosed[0][0].scale - 1.0).abs() < 1e-6);
}

// =========================================================================
// 4. AssaCommentBlockCountTest.cs parity
// =========================================================================

#[test]
fn comment_blocks_remove_detect_and_char_count_match_libse() {
    // remove_ssa_tags with remove_comments = true
    let ssa_cases = [
        ("Hello {a note} there", "Hello  there"),
        ("{note}Hello", "Hello"),
        ("Hello{}", "Hello"),
        (r"{note \i1}Hello", "Hello"),
        (r"{\i1}Hello{\i0}", "Hello"),
        ("Hello { there", "Hello { there"),
        ("Hello } there", "Hello } there"),
    ];
    for (inp, exp) in ssa_cases {
        assert_eq!(remove_ssa_tags(inp, true), exp);
    }
    // Keeps comment blocks when remove_comments = false
    assert_eq!(
        remove_ssa_tags(r"Hello {a note} there{\i1}", false),
        "Hello {a note} there"
    );

    // Character length counting with/without ignoring comment blocks
    let bracketed = "{hello I am a bracket}Hi!";
    assert_eq!(
        calculate_length_assa(bracketed, TextLengthStrategy::All, false),
        25.0
    );
    assert_eq!(
        calculate_length_assa(bracketed, TextLengthStrategy::All, true),
        3.0
    );
    assert_eq!(
        calculate_length_assa(bracketed, TextLengthStrategy::NoSpace, true),
        3.0
    );

    // remove_comment_blocks preserves actual override tags
    let block_cases = [
        ("Hello {a note} there", "Hello  there"),
        ("{note}Hello", "Hello"),
        ("Hello{}", "Hello"),
        (r"{note\i1}Hello", r"{\i1}Hello"),
        (r"{\an8}{\i1}Hello{\i0}", r"{\an8}{\i1}Hello{\i0}"),
        ("Hello { there", "Hello { there"),
        ("a {x} b { c", "a  b { c"),
        (r"Line 1\N{tl note}Line 2", r"Line 1\NLine 2"),
        ("", ""),
    ];
    for (inp, exp) in block_cases {
        assert_eq!(remove_comment_blocks(inp), exp);
    }

    // is_comment_only
    let only_cases = [
        ("{TL note}", true),
        (r"{TL note}{\i1}", true),
        ("{TL note} ", true),
        (r"{a}\N{b}", true),
        ("{TL note}Hello", false),
        ("Hello", false),
        ("", false),
        (r"{\i1}", false),
        ("Hello { there", false),
    ];
    for (inp, exp) in only_cases {
        assert_eq!(is_comment_only(inp), exp, "input: {inp:?}");
    }

    // remove_comment_blocks_subtitle drops comment-only cues, keeps originally empty cues & IDs
    let mut sub = Subtitle::new();
    let id0 = sub.push_cue(ts(0), ts(1000), "{note}Hello");
    sub.push_cue(ts(1000), ts(2000), "{TL note: a pun}");
    sub.push_cue(ts(2000), ts(3000), "");
    sub.push_cue(ts(3000), ts(4000), r"{\i1}Bye");

    let cleaned = remove_comment_blocks_subtitle(&sub);
    let texts: Vec<&str> = cleaned.cues.iter().map(|c| c.text.as_str()).collect();
    assert_eq!(texts, vec!["Hello", "", r"{\i1}Bye"]);
    assert_eq!(cleaned.cues[0].id, id0);
    // Input untouched
    assert_eq!(sub.cues[0].text, "{note}Hello");
}

// =========================================================================
// 5. AssaLineBreakToSrtTest.cs parity + ass_to_srt_text
// =========================================================================

#[test]
fn assa_line_breaks_convert_to_single_multiline_srt_cue() {
    let reg = FormatRegistry::with_builtins();
    for br in [r"First line\NSecond line", r"First line\nSecond line"] {
        let ass = format!(
            "[Script Info]\r\nScriptType: v4.00+\r\n\r\n\
             [V4+ Styles]\r\nFormat: Name, Fontname, Fontsize\r\nStyle: Default,Arial,20\r\n\r\n\
             [Events]\r\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\r\n\
             Dialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,{br}\r\n"
        );
        let rep = reg
            .parse_bytes(ass.as_bytes(), &ParseOptions::default())
            .unwrap();
        assert_eq!(rep.format_id, "ass");
        assert_eq!(rep.subtitle.cues.len(), 1);
        assert_eq!(rep.subtitle.cues[0].text, "First line\nSecond line");

        let srt_bytes = reg
            .save_bytes(&rep.subtitle, "srt", &SaveOptions::default())
            .unwrap();
        let srt = String::from_utf8(srt_bytes).unwrap();
        assert!(srt.contains("1\n00:00:01,000 --> 00:00:02,000\nFirst line\nSecond line"));
        assert!(!srt.contains("\n2\n"));
    }

    // Rich ASS -> clean SRT/HTML conversion
    let rich = r"{\an8}{TL note}{\i1\c&H00FFFF&}Hello\hworld\N{\b1}Bold{\r} plain";
    assert_eq!(
        ass_to_srt_text(rich, false),
        "<i><font color=\"#FFFF00\">Hello world\n<b>Bold</b></font></i> plain"
    );
    assert_eq!(
        ass_to_srt_text(r"{\an8}{\i1}Top", true),
        r"{\an8}<i>Top</i>"
    );
}

// =========================================================================
// 6. Karaoke Engine (\k, \kf, \ko, \K)
// =========================================================================

#[test]
fn karaoke_generate_parse_build_and_strip_round_trip() {
    let cue = Cue::new(1, ts(10_000), ts(12_000), r"{\an8}Sing along now");
    let generated = generate_word_karaoke(&cue, KaraokeKind::Kf);
    assert!(generated.starts_with(r"{\an8}{\kf"));

    let mut kcue = cue.clone();
    kcue.text = generated.clone();
    let syls = parse_karaoke(&kcue);
    assert_eq!(syls.len(), 3);
    assert_eq!(syls[0].kind, KaraokeKind::Kf);
    assert_eq!(syls[0].start, ts(10_000));
    assert_eq!(syls.last().unwrap().end, ts(12_000));
    let total_cs: u32 = syls.iter().map(|s| s.duration_cs).sum();
    assert_eq!(total_cs, 200);

    // Strip karaoke leaves non-karaoke leading override intact
    assert_eq!(strip_karaoke(&generated), r"{\an8}Sing along now");

    // Mixed karaoke tag flavors parse & rebuild cleanly
    let mixed = Cue::new(1, ts(0), ts(1_500), r"{\k50}One {\ko40}Two {\K60}Three");
    let parsed = parse_karaoke(&mixed);
    assert_eq!(parsed.len(), 3);
    assert_eq!(parsed[0].kind, KaraokeKind::K);
    assert_eq!(parsed[1].kind, KaraokeKind::Ko);
    assert_eq!(parsed[2].kind, KaraokeKind::CapK);
    assert_eq!(parsed[1].start, ts(500));
    assert_eq!(parsed[2].end, ts(1_500));
    assert_eq!(build_karaoke(&parsed), mixed.text);
}

// =========================================================================
// 7. Style Manager & Selection-Scoped Override Helpers
// =========================================================================

#[test]
fn style_manager_and_scoped_overrides_work_cleanly() {
    let mut sub = Subtitle::new();
    let def = StyleDef {
        name: "Default".into(),
        ..StyleDef::default()
    };
    assert!(!upsert_style(&mut sub, def.clone()));
    assert!(upsert_style(&mut sub, def));

    duplicate_style(&mut sub, "Default", "Sign").unwrap();
    assert_eq!(sub.styles.len(), 2);

    sub.push_cue(ts(0), ts(2000), "Dialogue line");
    sub.push_cue(ts(2000), ts(4000), "Sign line");
    sub.cues[0].style = Some("Default".into());
    sub.cues[1].style = Some("Sign".into());

    // Rename updates both style list and cues referencing it
    assert_eq!(rename_style(&mut sub, "Sign", "TopSign").unwrap(), 1);
    assert_eq!(sub.cues[1].style.as_deref(), Some("TopSign"));
    assert!(rename_style(&mut sub, "TopSign", "Default").is_err());

    // Delete reassigns cues to fallback
    let (removed, reassigned) = delete_style(&mut sub, "TopSign", Some("Default"));
    assert!(removed);
    assert_eq!(reassigned, 1);
    assert_eq!(sub.cues[1].style.as_deref(), Some("Default"));

    // Background box on cue #2 only
    let sel_second = CueSelection::Indices(vec![1]);
    assert_eq!(
        apply_background_box(&mut sub, &sel_second, "OpaqueBox", Color::BLACK, 4.5),
        1
    );
    let box_style = sub.find_style("OpaqueBox").unwrap();
    assert_eq!(box_style.border_style, 3);
    assert_eq!(box_style.outline_x10, 45);
    assert_eq!(sub.cues[1].style.as_deref(), Some("OpaqueBox"));
    assert_eq!(sub.cues[0].style.as_deref(), Some("Default"));

    // Selection-scoped fade, alignment, color & deduplication in leading override block
    assert_eq!(apply_fade(&mut sub, &sel_second, 200, 300), 1);
    assert_eq!(apply_alignment(&mut sub, &sel_second, 8).unwrap(), 1);
    assert_eq!(apply_color(&mut sub, &sel_second, 1, Color::YELLOW).unwrap(), 1);
    assert_eq!(
        sub.cues[1].text,
        r"{\fad(200,300)\an8\c&H00FFFF&}Sign line"
    );
    // Replacing alignment updates in-place without duplicating blocks
    assert_eq!(apply_alignment(&mut sub, &sel_second, 5).unwrap(), 1);
    assert_eq!(
        sub.cues[1].text,
        r"{\fad(200,300)\an5\c&H00FFFF&}Sign line"
    );
    assert_eq!(
        remove_override_tag(&sub.cues[1].text, "fad"),
        r"{\an5\c&H00FFFF&}Sign line"
    );
}

// =========================================================================
// 8. End-to-End JSON-RPC 2.0 `SessionHost` tests for `assa.*` + Undo/Redo
// =========================================================================

#[test]
fn bridge_assa_styles_resampler_overrides_karaoke_and_undo() {
    let mut host = SessionHost::new();

    // Check advertised capabilities
    let info = host.handle_json(r#"{"jsonrpc":"2.0","id":1,"method":"engine.info"}"#);
    assert!(info.contains("\"assa_styles\""));
    assert!(info.contains("\"assa_resampler\""));
    assert!(info.contains("\"assa_karaoke\""));
    assert!(info.contains("\"assa_tags\""));

    // Open an ASS document with LayoutResX/Y and inline comments
    let ass_doc = "[Script Info]\nScriptType: v4.00+\nPlayResX: 1280\nPlayResY: 720\nLayoutResX: 1280\nLayoutResY: 720\n\n[V4+ Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\nStyle: Default,Arial,40,&H00FFFFFF,&H0000FFFF,&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,2,1,2,20,20,20,1\n\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\nDialogue: 0,0:00:01.00,0:00:03.00,Default,,0,0,0,,{note}{\\pos(640,360)}Hello world\nDialogue: 0,0:00:04.00,0:00:05.00,Default,,0,0,0,,{only comment}\nDialogue: 0,0:00:06.00,0:00:08.00,Default,,0,0,0,,Sing this song\n";
    let open_req = format!(
        r#"{{"jsonrpc":"2.0","id":2,"method":"doc.open_text","params":{{"text":{:?}}}}}"#,
        ass_doc
    );
    let open_resp = host.handle_json(&open_req);
    assert!(open_resp.contains("\"format_id\":\"ass\""));
    assert!(open_resp.contains("\"cue_count\":3"));

    // Style Manager: list, upsert, duplicate, rename, delete
    let list_r = host.handle_json(r#"{"jsonrpc":"2.0","id":3,"method":"assa.styles.list","params":{"doc_id":1}}"#);
    assert!(list_r.contains("\"count\":1"));
    assert!(list_r.contains("\"name\":\"Default\""));

    let upsert_r = host.handle_json(r##"{"jsonrpc":"2.0","id":4,"method":"assa.styles.upsert","params":{"doc_id":1,"style":{"name":"Title","font_name":"Vazirmatn","font_size":56,"primary_color":"#FFFF00","bold":true,"alignment":8}}}"##);
    assert!(upsert_r.contains("\"updated\":false"));
    assert!(upsert_r.contains("\"style_count\":2"));

    let dup_r = host.handle_json(r#"{"jsonrpc":"2.0","id":5,"method":"assa.styles.duplicate","params":{"doc_id":1,"source_name":"Title","new_name":"TitleAlt"}}"#);
    assert!(dup_r.contains("\"style_count\":3"));

    let ren_r = host.handle_json(r#"{"jsonrpc":"2.0","id":6,"method":"assa.styles.rename","params":{"doc_id":1,"old_name":"TitleAlt","new_name":"Credits"}}"#);
    assert!(ren_r.contains("\"cues_updated\":0"));

    let del_r = host.handle_json(r#"{"jsonrpc":"2.0","id":7,"method":"assa.styles.delete","params":{"doc_id":1,"name":"Credits","fallback_style":"Default"}}"#);
    assert!(del_r.contains("\"removed\":true"));

    // Resample 1280x720 -> 1920x1080
    let res_r = host.handle_json(r#"{"jsonrpc":"2.0","id":8,"method":"assa.resample","params":{"doc_id":1,"width":1920,"height":1080}}"#);
    assert!(res_r.contains("\"play_res_x\":1920"));
    assert!(res_r.contains("\"play_res_y\":1080"));
    assert!(res_r.contains("\"layout_res_x\":1280"));
    assert!(res_r.contains("\"changed_cues\":1"));

    // Background box on cue 1 only
    let box_r = host.handle_json(r##"{"jsonrpc":"2.0","id":9,"method":"assa.background_box","params":{"doc_id":1,"selection":{"indices":[0]},"style_name":"Boxed","color":"#000000C0","padding_x10":35}}"##);
    assert!(box_r.contains("\"affected_cues\":1"));

    // Strip inline comments (drops comment-only cue #2 -> 2 cues left)
    let ov_strip = host.handle_json(r#"{"jsonrpc":"2.0","id":10,"method":"assa.override","params":{"doc_id":1,"strip_comments":true}}"#);
    assert!(ov_strip.contains("\"cue_count\":2"));

    // Apply fade + karaoke on cue index 1 ("Sing this song")
    let ov_kar = host.handle_json(r#"{"jsonrpc":"2.0","id":11,"method":"assa.override","params":{"doc_id":1,"selection":{"indices":[1]},"fade_in_ms":150,"fade_out_ms":250,"karaoke_kind":"kf"}}"#);
    assert!(ov_kar.contains("\"changed_cues\":2"));

    // Parse karaoke syllables via RPC
    let kparse = host.handle_json(r#"{"jsonrpc":"2.0","id":12,"method":"assa.karaoke.parse","params":{"doc_id":1,"index":1}}"#);
    assert!(kparse.contains("\"count\":3"));
    assert!(kparse.contains("\"kind\":\"kf\""));

    // Undo restores pre-karaoke state
    let undo_r = host.handle_json(r#"{"jsonrpc":"2.0","id":13,"method":"doc.undo","params":{"doc_id":1}}"#);
    assert!(undo_r.contains("\"applied\":true"));
    let kparse_after_undo = host.handle_json(r#"{"jsonrpc":"2.0","id":14,"method":"assa.karaoke.parse","params":{"doc_id":1,"index":1}}"#);
    assert!(kparse_after_undo.contains("\"count\":0"));
}
