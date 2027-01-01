//! Comprehensive integration tests for the v0.2.0 core expansion:
//! - `dictionaries`: `NameList` (XML/multi-word), `AbbreviationList`, `NoBreakAfterList`,
//!   `change_casing` (tag-safe), and `DialogueStyle` (`DialogTypeTest.cs` parity)
//! - `merge`: `merge_roll_up_captions` (`MergeLinesSameTextUtilsRollUpTest.cs` parity),
//!   `merge_short_lines` (`MergeShortLinesUtilsTest.cs` parity), `import_plain_text`
//! - `translate`: tag protection/restoration, translation batching, dual-subtitle merge,
//!   side-by-side cue pairing, split & append
//! - `media`: pure-Rust WAV peak extraction, energy VAD speech detection, cue-to-speech snap,
//!   shot-change parsing (FFmpeg/SE/SMPTE/frames)
//! - `formats`: DaVinci Resolve Marker EDL (`DaVinciResolveMarkerEdlTest.cs` parity) &
//!   Apple iTunes Timed Text (`itt`)
//! - `containers::mp4`: `elst` Edit Lists (`Mp4EditListTest.cs` parity), QuickTime `0x7FFF`/`0x0000`
//!   language guard, track names, and fragmented DASH (`moof`/`traf`/`trun`/`mdat`) `wvtt`
//! - `bridge`: JSON-RPC 2.0 coverage for all 11 new endpoints

use subcore::bridge::SessionHost;
use subcore::containers::mp4;
use subcore::dictionaries::{
    AbbreviationList, CasingMode, DialogueStyle, NameList, NoBreakAfterList, apply_dialogue_style,
    change_casing, change_casing_text, fix_dialogue_dashes, fix_dialogue_spaces,
};
use subcore::formats::{FormatRegistry, ParseOptions};
use subcore::media::{
    VadOptions, detect_speech_regions, encode_wav_pcm16, extract_wav_peaks,
    format_shot_changes_frames, format_shot_changes_seconds, parse_shot_changes,
    snap_cues_to_speech,
};
use subcore::merge::{
    PlainTextImportOptions, PlainTextSplitMode, import_plain_text, merge_lines_same_text,
    merge_roll_up_captions, merge_short_lines, qualifies_for_merge,
};
use subcore::model::{Cue, Subtitle};
use subcore::time::{FrameRate, Timestamp};
use subcore::translate::{
    DualMergeMode, DualMergeOptions, SplitMode, append_subtitles, apply_translated_items,
    build_translation_batches, merge_dual_subtitles, pair_subtitles, protect_tags, restore_tags,
    split_subtitle,
};

// =========================================================================
// 1. Roll-up & Duplicate Merging (exact parity with MergeLinesSameTextUtilsRollUpTest.cs)
// =========================================================================

#[test]
fn roll_up_chain_rechunked_into_two_line_cues() {
    let mut s = Subtitle::new();
    s.cues.push(Cue::new(1, Timestamp::from_millis(1000), Timestamp::from_millis(1900), "FOUR SCORE"));
    s.cues.push(Cue::new(2, Timestamp::from_millis(2000), Timestamp::from_millis(2900), "FOUR SCORE\nAND SEVEN YEARS AGO,"));
    s.cues.push(Cue::new(3, Timestamp::from_millis(3000), Timestamp::from_millis(3900), "FOUR SCORE\nAND SEVEN YEARS AGO,\nOUR FATHERS"));
    s.cues.push(Cue::new(4, Timestamp::from_millis(4000), Timestamp::from_millis(4900), "AND SEVEN YEARS AGO,\nOUR FATHERS\nBROUGHT FORTH"));
    s.cues.push(Cue::new(5, Timestamp::from_millis(5000), Timestamp::from_millis(5900), "OUR FATHERS\nBROUGHT FORTH\nUPON THIS CONTINENT"));
    s.cues.push(Cue::new(6, Timestamp::from_millis(6000), Timestamp::from_millis(6900), "BROUGHT FORTH\nUPON THIS CONTINENT\nA NEW NATION:"));

    let r = merge_roll_up_captions(&s, 250);
    assert_eq!(r.cues.len(), 3);
    assert_eq!(r.cues[0].text, "FOUR SCORE\nAND SEVEN YEARS AGO,");
    assert_eq!(r.cues[0].start.as_millis_rounded(), 1000);
    assert_eq!(r.cues[0].end.as_millis_rounded(), 3000);
    assert_eq!(r.cues[1].text, "OUR FATHERS\nBROUGHT FORTH");
    assert_eq!(r.cues[1].start.as_millis_rounded(), 3000);
    assert_eq!(r.cues[1].end.as_millis_rounded(), 5000);
    assert_eq!(r.cues[2].text, "UPON THIS CONTINENT\nA NEW NATION:");
    assert_eq!(r.cues[2].start.as_millis_rounded(), 5000);
    assert_eq!(r.cues[2].end.as_millis_rounded(), 6900);
}

#[test]
fn roll_up_edge_cases_top_drop_gap_pure_increment_long_first_and_blank_line() {
    // Top line drops while new second line arrives
    let mut s1 = Subtitle::new();
    s1.cues.push(Cue::new(1, Timestamp::from_millis(1000), Timestamp::from_millis(1900), "A\nB"));
    s1.cues.push(Cue::new(2, Timestamp::from_millis(2000), Timestamp::from_millis(2900), "B\nC"));
    s1.cues.push(Cue::new(3, Timestamp::from_millis(3000), Timestamp::from_millis(3900), "C\nD"));
    s1.cues.push(Cue::new(4, Timestamp::from_millis(4000), Timestamp::from_millis(4900), "Unrelated"));
    let r1 = merge_roll_up_captions(&s1, 250);
    assert_eq!(r1.cues.len(), 3);
    assert_eq!(r1.cues[0].text, "A\nB");
    assert_eq!(r1.cues[0].end.as_millis_rounded(), 2000);
    assert_eq!(r1.cues[1].text, "C\nD");
    assert_eq!(r1.cues[1].start.as_millis_rounded(), 2000);
    assert_eq!(r1.cues[1].end.as_millis_rounded(), 3900);
    assert_eq!(r1.cues[2].text, "Unrelated");

    // Pure incrementing sequence left to merge_lines_same_text
    let mut s2 = Subtitle::new();
    s2.cues.push(Cue::new(1, Timestamp::from_millis(1000), Timestamp::from_millis(1900), "A"));
    s2.cues.push(Cue::new(2, Timestamp::from_millis(2000), Timestamp::from_millis(2900), "A\nB"));
    assert_eq!(merge_roll_up_captions(&s2, 250).cues.len(), 2);
    let m2 = merge_lines_same_text(&s2, 250, true);
    assert_eq!(m2.cues.len(), 1);
    assert_eq!(m2.cues[0].text, "A\nB");

    // Gap larger than max breaks chain
    let mut s3 = Subtitle::new();
    s3.cues.push(Cue::new(1, Timestamp::from_millis(1000), Timestamp::from_millis(1900), "A\nB"));
    s3.cues.push(Cue::new(2, Timestamp::from_millis(5000), Timestamp::from_millis(5900), "B\nC"));
    assert_eq!(merge_roll_up_captions(&s3, 250).cues.len(), 2);

    // First caption longer than max_lines does not produce zero-length chunk
    let mut s4 = Subtitle::new();
    s4.cues.push(Cue::new(1, Timestamp::from_millis(0), Timestamp::from_millis(1000), "A\nB\nC"));
    s4.cues.push(Cue::new(2, Timestamp::from_millis(1000), Timestamp::from_millis(2000), "B\nC\nD"));
    s4.cues.push(Cue::new(3, Timestamp::from_millis(2000), Timestamp::from_millis(3000), "C\nD\nE"));
    let r4 = merge_roll_up_captions(&s4, 250);
    assert_eq!(r4.cues.len(), 3);
    assert_eq!((r4.cues[0].text.as_str(), r4.cues[0].start.as_millis_rounded(), r4.cues[0].end.as_millis_rounded()), ("A\nB", 0, 1000));
    assert_eq!((r4.cues[1].text.as_str(), r4.cues[1].start.as_millis_rounded(), r4.cues[1].end.as_millis_rounded()), ("C\nD", 1000, 2000));
    assert_eq!((r4.cues[2].text.as_str(), r4.cues[2].start.as_millis_rounded(), r4.cues[2].end.as_millis_rounded()), ("E", 2000, 3000));

    // Blank line inside caption does not lose following line
    let mut s5 = Subtitle::new();
    s5.cues.push(Cue::new(1, Timestamp::from_millis(0), Timestamp::from_millis(1000), "A"));
    s5.cues.push(Cue::new(2, Timestamp::from_millis(1000), Timestamp::from_millis(2000), "A\n\nB"));
    s5.cues.push(Cue::new(3, Timestamp::from_millis(2000), Timestamp::from_millis(3000), "B\nC"));
    let r5 = merge_roll_up_captions(&s5, 250);
    assert_eq!(r5.cues.len(), 2);
    assert_eq!((r5.cues[0].text.as_str(), r5.cues[0].start.as_millis_rounded(), r5.cues[0].end.as_millis_rounded()), ("A\nB", 0, 2000));
    assert_eq!((r5.cues[1].text.as_str(), r5.cues[1].start.as_millis_rounded(), r5.cues[1].end.as_millis_rounded()), ("C", 2000, 3000));
}

// =========================================================================
// 2. Short-Line Merging & Plain-Text Import (MergeShortLinesUtilsTest.cs parity)
// =========================================================================

#[test]
fn merge_short_lines_and_plain_text_import() {
    let mut s = Subtitle::new();
    s.cues.push(Cue::new(1, Timestamp::from_millis(0), Timestamp::from_millis(200), "How"));
    s.cues.push(Cue::new(2, Timestamp::from_millis(200), Timestamp::from_millis(400), "are"));
    s.cues.push(Cue::new(3, Timestamp::from_millis(400), Timestamp::from_millis(600), "you?"));

    let merged = merge_short_lines(&s, 500, 80, true);
    assert_eq!(merged.cues.len(), 1);
    assert_eq!(merged.cues[0].text, "How are you?");
    assert_eq!(merge_short_lines(&s, 500, 2, true).cues.len(), 3);

    // Unicode letters, digits, fullwidth digits, commas qualify; sentence enders do not
    let next = Cue::new(2, Timestamp::from_millis(1100), Timestamp::from_millis(2000), "next line.");
    for ok_text in [
        "Ich weiß",
        "Příliš",
        "זה לא",
        "ไม่รู้",
        "Wir treffen uns um 10",
        "午後３",
        "Where are you,",
    ] {
        let p = Cue::new(1, Timestamp::from_millis(0), Timestamp::from_millis(1000), ok_text);
        assert!(qualifies_for_merge(&p, &next, 500, 200, true), "failed for {ok_text}");
    }
    for no_text in ["Das ist groß.", "Wirklich?", "Er sagte:"] {
        let p = Cue::new(1, Timestamp::from_millis(0), Timestamp::from_millis(1000), no_text);
        assert!(!qualifies_for_merge(&p, &next, 500, 200, true), "unexpected match for {no_text}");
    }

    // Plain-text auto importer
    let script = "First sentence here. Second sentence is a bit longer so duration scales up!\n\nThird paragraph.";
    let imported = import_plain_text(script, &PlainTextImportOptions::default());
    assert_eq!(imported.cues.len(), 3);
    assert!(imported.cues[0].duration().as_millis_rounded() >= 1000);
    assert!(imported.cues[1].start > imported.cues[0].end);

    let one_line = import_plain_text(
        "Line one\nLine two\n",
        &PlainTextImportOptions {
            split_mode: PlainTextSplitMode::OneLinePerCue,
            ..Default::default()
        },
    );
    assert_eq!(one_line.cues.len(), 2);
}

// =========================================================================
// 3. Dictionaries, Smart Casing & Dialogue Styling (DialogTypeTest.cs parity)
// =========================================================================

#[test]
fn dictionaries_casing_and_dialogue_styles() {
    // NameList XML import (ignoring blacklist) & multi-word replacement
    let xml = "<names><name>New York City</name><name>van Gogh</name><blacklist><name>ignored</name></blacklist></names>";
    let mut names = NameList::from_subtitle_edit_xml(xml);
    assert!(names.contains("New York City"));
    assert!(!names.contains("ignored"));
    names.add("Dr. Watson");
    let exported = names.to_subtitle_edit_xml();
    assert!(exported.contains("<name>van Gogh</name>"));

    let abbrevs = AbbreviationList::builtin_default();
    let nobreak = NoBreakAfterList::builtin_default();
    assert!(abbrevs.ends_with_abbreviation("Hello Dr."));
    assert!(nobreak.should_not_break_after("آقای"));

    // Tag-safe smart casing
    let mut sub = Subtitle::new();
    sub.cues.push(Cue::new(
        1,
        Timestamp::ZERO,
        Timestamp::from_millis(2000),
        "<i>I MET DR. WATSON IN NEW YORK CITY ON MONDAY.</i>",
    ));
    let mut full_names = NameList::builtin_default();
    full_names.add("Dr. Watson");
    let changed = change_casing(&mut sub, CasingMode::Normal, &full_names, &abbrevs);
    assert_eq!(changed, 1);
    assert_eq!(sub.cues[0].text, "<i>I met Dr. Watson in New York City on Monday.</i>");

    assert_eq!(
        change_casing_text("{\\an8}hello world", CasingMode::AllUppercase, &full_names, &abbrevs),
        "{\\an8}HELLO WORLD"
    );
    assert_eq!(
        change_casing_text("<i>lord of the rings</i>", CasingMode::TitleCase, &full_names, &abbrevs),
        "<i>Lord of the Rings</i>"
    );

    // Exact DialogTypeTest.cs cases
    assert_eq!(
        fix_dialogue_spaces("-How are you?\n-I'm fine.", DialogueStyle::DashBothLinesWithSpace),
        "- How are you?\n- I'm fine."
    );
    assert_eq!(
        fix_dialogue_spaces("{\\an8}-How are you?\n{\\an8}-I'm fine.", DialogueStyle::DashBothLinesWithSpace),
        "{\\an8}- How are you?\n{\\an8}- I'm fine."
    );
    assert_eq!(
        fix_dialogue_spaces("<i>-How are you?</i>\n<i>-I'm fine.</i>", DialogueStyle::DashBothLinesWithSpace),
        "<i>- How are you?</i>\n<i>- I'm fine.</i>"
    );
    assert_eq!(
        fix_dialogue_spaces("- How are you?\n- I'm fine.", DialogueStyle::DashBothLinesWithoutSpace),
        "-How are you?\n-I'm fine."
    );
    assert_eq!(
        fix_dialogue_dashes("How are you?\n- I'm fine.", DialogueStyle::DashBothLinesWithSpace),
        "- How are you?\n- I'm fine."
    );
    assert_eq!(
        fix_dialogue_dashes("- How are you?\n- I'm fine.", DialogueStyle::DashSecondLineWithSpace),
        "How are you?\n- I'm fine."
    );
    assert_eq!(
        fix_dialogue_dashes("-How are you?\n-I'm fine.", DialogueStyle::DashSecondLineWithoutSpace),
        "How are you?\n-I'm fine."
    );
    assert_eq!(
        fix_dialogue_spaces("-(howling)\n-I see what's on the other side.", DialogueStyle::DashBothLinesWithSpace),
        "- (howling)\n- I see what's on the other side."
    );

    let mut dsub = Subtitle::new();
    dsub.cues.push(Cue::new(1, Timestamp::ZERO, Timestamp::from_millis(1000), "Hi Joe!\n- Hi Pete!"));
    assert_eq!(apply_dialogue_style(&mut dsub, DialogueStyle::DashBothLinesWithSpace), 1);
    assert_eq!(dsub.cues[0].text, "- Hi Joe!\n- Hi Pete!");
}

// =========================================================================
// 4. Translation Tag Protection, Batching, Dual Subtitles, Pairing, Split & Append
// =========================================================================

#[test]
fn translation_pipeline_dual_sub_pairing_split_and_append() {
    let prot = protect_tags("{\\an8}<i>Hello</i>, <font color=\"#FFFF00\">world</font>!");
    assert_eq!(prot.clean_text, "[[T0]][[T1]]Hello[[T2]], [[T3]]world[[T4]]!");
    assert_eq!(prot.tokens.len(), 5);

    // Restores even if translator adds spaces inside placeholder or reorders
    let (restored, missing) = restore_tags("[[T0]][[ T1 ]]سلام[[T2]]، [[t3]]دنیا[[T4]]!", &prot.tokens);
    assert!(missing.is_empty());
    assert_eq!(restored, "{\\an8}<i>سلام</i>، <font color=\"#FFFF00\">دنیا</font>!");

    // Detects dropped tag placeholder
    let (_, missing_drop) = restore_tags("سلام دنیا!", &prot.tokens);
    assert_eq!(missing_drop, vec![0, 1, 2, 3, 4]);

    let mut sub = Subtitle::new();
    for i in 0..4 {
        sub.cues.push(Cue::new(
            i + 1,
            Timestamp::from_millis(i as i64 * 2000),
            Timestamp::from_millis(i as i64 * 2000 + 1500),
            format!("<i>Cue {}</i>", i + 1),
        ));
    }
    let batches = build_translation_batches(&sub, 100, 2);
    assert_eq!(batches.len(), 2);
    let rep = apply_translated_items(
        &mut sub,
        &[(0, "[[T0]]خط ۱[[T1]]".into()), (1, "خط ۲ بدون تگ".into())],
        &batches,
    );
    assert_eq!(rep.applied, 2);
    assert_eq!(sub.cues[0].text, "<i>خط ۱</i>");
    assert_eq!(rep.missing_tag_cues, vec![1]);

    // Dual-subtitle merge & pairing
    let mut en = Subtitle::new();
    en.cues.push(Cue::new(1, Timestamp::from_millis(1000), Timestamp::from_millis(3000), "Hello"));
    en.cues.push(Cue::new(2, Timestamp::from_millis(4000), Timestamp::from_millis(6000), "Goodbye"));
    let mut fa = Subtitle::new();
    fa.cues.push(Cue::new(1, Timestamp::from_millis(1100), Timestamp::from_millis(2900), "سلام"));
    fa.cues.push(Cue::new(2, Timestamp::from_millis(4200), Timestamp::from_millis(5900), "خداحافظ"));

    let dual_top = merge_dual_subtitles(
        &fa,
        &en,
        &DualMergeOptions {
            mode: DualMergeMode::BottomAndTop,
            secondary_color: Some("#FFFF00".into()),
            ..Default::default()
        },
    );
    assert_eq!(dual_top.cues.len(), 4);
    assert!(dual_top.cues.iter().any(|c| c.text == "{\\an8}<font color=\"#FFFF00\">Hello</font>"));

    let dual_stacked = merge_dual_subtitles(
        &fa,
        &en,
        &DualMergeOptions {
            mode: DualMergeMode::StackedAligned,
            ..Default::default()
        },
    );
    assert_eq!(dual_stacked.cues.len(), 2);
    assert_eq!(dual_stacked.cues[0].text, "سلام\nHello");

    let pairs = pair_subtitles(&en, &fa, 0.2);
    assert_eq!(pairs.len(), 2);
    assert_eq!(pairs[0].original_index, Some(0));
    assert_eq!(pairs[0].translated_index, Some(0));

    // Split & Append round-trip
    let parts = split_subtitle(
        &sub,
        &SplitMode::ByPartCount {
            parts: 2,
            rebase_to_zero: true,
        },
    );
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[0].cues.len(), 2);
    assert_eq!(parts[1].cues.len(), 2);
    assert_eq!(parts[1].cues[0].start, Timestamp::ZERO);

    let recombined = append_subtitles(&[&parts[0], &parts[1]], Timestamp::from_millis(500), true);
    assert_eq!(recombined.cues.len(), 4);
    assert_eq!(recombined.cues[2].start, Timestamp::from_millis(4000));
}

// =========================================================================
// 5. Media Analysis: Pure-Rust WAV Peaks, Energy VAD, Speech Snap & Shot Changes
// =========================================================================

#[test]
fn wav_waveform_vad_speech_snap_and_shot_changes() {
    // Synthesize 4 seconds @ 8000 Hz mono PCM16:
    //   0.0..1.0s silence
    //   1.0..2.0s loud 440 Hz tone (speech burst 1)
    //   2.0..2.8s silence
    //   2.8..3.5s loud tone (speech burst 2)
    //   3.5..4.0s silence
    let sr = 8000u32;
    let total_samples = (sr * 4) as usize;
    let mut pcm = vec![0i16; total_samples];
    for (i, sample) in pcm.iter_mut().enumerate() {
        let t = i as f64 / sr as f64;
        if (1.0..2.0).contains(&t) || (2.8..3.5).contains(&t) {
            *sample = ((t * 440.0 * std::f64::consts::TAU).sin() * 20_000.0) as i16;
        }
    }
    let wav = encode_wav_pcm16(sr, 1, &pcm);
    let wf = extract_wav_peaks(&wav, 50).expect("extract wav peaks");
    assert_eq!(wf.info.sample_rate, 8000);
    assert_eq!(wf.info.channels, 1);
    assert_eq!(wf.info.duration.as_millis_rounded(), 4000);
    assert_eq!(wf.peaks.len(), 200);

    let regions = detect_speech_regions(&wf, &VadOptions::default());
    assert_eq!(regions.len(), 2, "expected 2 speech regions, got {regions:?}");
    assert!((regions[0].start.as_millis_rounded() - 960).abs() <= 60);
    assert!((regions[0].end.as_millis_rounded() - 2040).abs() <= 60);

    // Snap slightly off-timed cues to detected speech regions
    let mut sub = Subtitle::new();
    sub.cues.push(Cue::new(1, Timestamp::from_millis(850), Timestamp::from_millis(2150), "Hello"));
    let snapped = snap_cues_to_speech(&mut sub, &regions, 200, 40);
    assert_eq!(snapped, 1);
    assert_eq!(sub.cues[0].start, regions[0].start);
    assert_eq!(sub.cues[0].end, regions[0].end);

    // Shot-change parser (FFmpeg showinfo + decimal seconds + SMPTE + integer frames)
    let log = "\
# shot changes
[Parsed_showinfo_0 @ 0x1] n:10 pts:90000 pts_time:1.250 fmt:yuv420p
5.500
00:00:10:00
250
";
    let shots = parse_shot_changes(log, FrameRate::FPS_25);
    assert_eq!(shots.len(), 3); // 1.25s, 5.5s, and 10.0s (frame 250 @ 25fps == 10.0s deduped!)
    assert_eq!(shots[0].as_millis_rounded(), 1250);
    assert_eq!(shots[1].as_millis_rounded(), 5500);
    assert_eq!(shots[2].as_millis_rounded(), 10000);
    assert!(format_shot_changes_seconds(&shots).contains("5.500"));
    assert!(format_shot_changes_frames(&shots, FrameRate::FPS_25).contains("250"));
}

// =========================================================================
// 6. New Broadcast/NLE Codecs: DaVinci Resolve Marker EDL & Apple iTT
// =========================================================================

#[test]
fn davinci_resolve_marker_edl_and_itunes_timed_text() {
    let reg = FormatRegistry::with_builtins();
    assert_eq!(reg.all().len(), 30);

    // Exact DaVinciResolveMarkerEdlTest.cs sample
    let edl_sample = "\
TITLE: Timeline 1
FCM: NON-DROP FRAME

001  001      V     C        01:00:05:00 01:00:05:01 01:00:05:00 01:00:05:01
 |C:ResolveColorCyan |M:First marker |D:120

002  001      V     C        01:00:10:12 01:00:10:13 01:00:10:12 01:00:10:13
 |C:ResolveColorBlue |M:Second one |D:1
";
    let rep = reg
        .parse_bytes(
            edl_sample.as_bytes(),
            &ParseOptions {
                frame_rate: Some(FrameRate::FPS_25),
                ..Default::default()
            },
        )
        .expect("parse davinci edl");
    assert_eq!(rep.format_id, "davinci-edl");
    assert_eq!(rep.subtitle.cues.len(), 2);
    assert_eq!(rep.subtitle.cues[0].text, "First marker");
    assert_eq!(rep.subtitle.cues[0].start.as_millis_rounded(), 3_605_000);
    assert_eq!(rep.subtitle.cues[0].duration().as_millis_rounded(), 4_800); // 120 * 40ms @ 25fps
    assert_eq!(rep.subtitle.cues[1].text, "Second one");

    // Round-trip DaVinci EDL
    let edl_fmt = reg.find("davinci-edl").unwrap();
    let saved_edl = edl_fmt.format(&rep.subtitle, Some(FrameRate::FPS_25)).unwrap();
    let reloaded = reg
        .parse_bytes(
            saved_edl.as_bytes(),
            &ParseOptions {
                frame_rate: Some(FrameRate::FPS_25),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(reloaded.format_id, "davinci-edl");
    assert_eq!(reloaded.subtitle.cues[0].start.as_millis_rounded(), 3_605_000);
    assert_eq!(reloaded.subtitle.cues[0].duration().as_millis_rounded(), 4_800);

    // Apple iTunes Timed Text (iTT)
    let mut itt_sub = Subtitle::new();
    itt_sub.metadata.insert("language".into(), "en-US".into());
    itt_sub.cues.push(Cue::new(
        1,
        Timestamp::from_millis(1000),
        Timestamp::from_millis(3000),
        "<i>Italic line</i>\nSecond line",
    ));
    itt_sub.cues.push(Cue::new(
        2,
        Timestamp::from_millis(4000),
        Timestamp::from_millis(6000),
        "{\\an8}Top caption",
    ));

    let itt_fmt = reg.find("itt").unwrap();
    let itt_xml = itt_fmt.format(&itt_sub, Some(FrameRate::FPS_25)).unwrap();
    assert!(itt_xml.contains("xmlns:itt="));
    let rep_itt = reg.parse_bytes(itt_xml.as_bytes(), &ParseOptions::default()).unwrap();
    assert_eq!(rep_itt.format_id, "itt");
    assert_eq!(rep_itt.subtitle.cues.len(), 2);
    assert_eq!(rep_itt.subtitle.cues[0].text, "<i>Italic line</i>\nSecond line");
    assert_eq!(rep_itt.subtitle.cues[1].text, "{\\an8}Top caption");
    assert_eq!(rep_itt.subtitle.cues[0].start.as_millis_rounded(), 1000);
}

// =========================================================================
// 7. MP4 Edit Lists (`elst`), Language Safety (`0x7FFF`/`0x0000`), Names & DASH `moof`
// =========================================================================

fn mp4_box(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let len = (8 + body.len()) as u32;
    let mut out = Vec::with_capacity(len as usize);
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(body);
    out
}

fn build_tx3g_mp4_with_edits(packed_lang: u16, track_name: &str, edits: &[(u32, i32)]) -> Vec<u8> {
    let ftyp = mp4_box(b"ftyp", b"isom\x00\x00\x02\x00isommp41");

    // 3 tx3g samples ("First", "Second", "Third") at [0..1s], [2..3s], [4..5s]
    let samples_raw: Vec<Vec<u8>> = ["First", "", "Second", "", "Third"]
        .iter()
        .map(|s| {
            let mut v = Vec::new();
            v.extend_from_slice(&(s.len() as u16).to_be_bytes());
            v.extend_from_slice(s.as_bytes());
            v
        })
        .collect();
    let sample_sizes: Vec<u32> = samples_raw.iter().map(|s| s.len() as u32).collect();
    let mdat_payload: Vec<u8> = samples_raw.into_iter().flatten().collect();

    // mvhd (v0, movie timescale = 600)
    let mut mvhd_body = vec![0u8; 100];
    mvhd_body[12..16].copy_from_slice(&600u32.to_be_bytes());
    let mvhd = mp4_box(b"mvhd", &mvhd_body);

    // tkhd (v0, track_id = 1)
    let mut tkhd_body = vec![0u8; 84];
    tkhd_body[12..16].copy_from_slice(&1u32.to_be_bytes());
    let tkhd = mp4_box(b"tkhd", &tkhd_body);

    // optional edts/elst
    let edts = if edits.is_empty() {
        Vec::new()
    } else {
        let mut elst_body = vec![0u8; 4]; // version 0, flags 0
        elst_body.extend_from_slice(&(edits.len() as u32).to_be_bytes());
        for &(seg_dur, media_time) in edits {
            elst_body.extend_from_slice(&seg_dur.to_be_bytes());
            elst_body.extend_from_slice(&media_time.to_be_bytes());
            elst_body.extend_from_slice(&0x0001_0000u32.to_be_bytes()); // media_rate 1.0
        }
        mp4_box(b"edts", &mp4_box(b"elst", &elst_body))
    };

    // mdhd (v0, media timescale = 1000, packed_lang)
    let mut mdhd_body = vec![0u8; 24];
    mdhd_body[12..16].copy_from_slice(&1000u32.to_be_bytes());
    mdhd_body[20..22].copy_from_slice(&packed_lang.to_be_bytes());
    let mdhd = mp4_box(b"mdhd", &mdhd_body);

    // hdlr (`sbtl` + track name)
    let mut hdlr_body = vec![0u8; 24];
    hdlr_body[8..12].copy_from_slice(b"sbtl");
    hdlr_body.extend_from_slice(track_name.as_bytes());
    hdlr_body.push(0);
    let hdlr = mp4_box(b"hdlr", &hdlr_body);

    // stsd (`tx3g`)
    let mut stsd_body = vec![0u8; 16];
    stsd_body[7] = 1;
    stsd_body[11] = 8;
    stsd_body[12..16].copy_from_slice(b"tx3g");
    let stsd = mp4_box(b"stsd", &stsd_body);

    // stts: 5 samples × 1000 ticks each
    let mut stts_body = vec![0u8; 4];
    stts_body.extend_from_slice(&1u32.to_be_bytes());
    stts_body.extend_from_slice(&5u32.to_be_bytes());
    stts_body.extend_from_slice(&1000u32.to_be_bytes());
    let stts = mp4_box(b"stts", &stts_body);

    // stsc: 1 chunk with 5 samples
    let mut stsc_body = vec![0u8; 4];
    stsc_body.extend_from_slice(&1u32.to_be_bytes());
    stsc_body.extend_from_slice(&1u32.to_be_bytes());
    stsc_body.extend_from_slice(&5u32.to_be_bytes());
    stsc_body.extend_from_slice(&1u32.to_be_bytes());
    let stsc = mp4_box(b"stsc", &stsc_body);

    // stsz
    let mut stsz_body = vec![0u8; 8];
    stsz_body.extend_from_slice(&(sample_sizes.len() as u32).to_be_bytes());
    for sz in &sample_sizes {
        stsz_body.extend_from_slice(&sz.to_be_bytes());
    }
    let stsz = mp4_box(b"stsz", &stsz_body);

    // Compute chunk offset placeholder first, then patch with exact mdat payload offset.
    let make_moov = |chunk_off: u32| -> Vec<u8> {
        let mut stco_body = vec![0u8; 4];
        stco_body.extend_from_slice(&1u32.to_be_bytes());
        stco_body.extend_from_slice(&chunk_off.to_be_bytes());
        let stco = mp4_box(b"stco", &stco_body);

        let mut stbl_b = Vec::new();
        stbl_b.extend_from_slice(&stsd);
        stbl_b.extend_from_slice(&stts);
        stbl_b.extend_from_slice(&stsc);
        stbl_b.extend_from_slice(&stsz);
        stbl_b.extend_from_slice(&stco);
        let minf = mp4_box(b"minf", &mp4_box(b"stbl", &stbl_b));

        let mut mdia_b = Vec::new();
        mdia_b.extend_from_slice(&mdhd);
        mdia_b.extend_from_slice(&hdlr);
        mdia_b.extend_from_slice(&minf);
        let mdia = mp4_box(b"mdia", &mdia_b);

        let mut trak_b = Vec::new();
        trak_b.extend_from_slice(&tkhd);
        trak_b.extend_from_slice(&edts);
        trak_b.extend_from_slice(&mdia);
        let trak = mp4_box(b"trak", &trak_b);

        let mut moov_b = Vec::new();
        moov_b.extend_from_slice(&mvhd);
        moov_b.extend_from_slice(&trak);
        mp4_box(b"moov", &moov_b)
    };

    let moov_probe = make_moov(0);
    let mdat_payload_offset = (ftyp.len() + moov_probe.len() + 8) as u32;
    let moov = make_moov(mdat_payload_offset);
    let mdat = mp4_box(b"mdat", &mdat_payload);

    let mut file = Vec::new();
    file.extend_from_slice(&ftyp);
    file.extend_from_slice(&moov);
    file.extend_from_slice(&mdat);
    file
}

#[test]
fn mp4_edit_list_language_guard_name_and_fragmented_dash() {
    // 1. Empty edit delays all cues by 5000ms (3000 ticks @ movie timescale 600)
    let delayed_mp4 = build_tx3g_mp4_with_edits(0x55C4, "English SDH", &[(3000, -1), (9000, 0)]);
    let tracks = mp4::list_tracks(&delayed_mp4).unwrap();
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0].name.as_deref(), Some("English SDH"));

    let sub_delayed = mp4::extract_track(&delayed_mp4, 1).unwrap();
    assert_eq!(sub_delayed.cues.len(), 3);
    assert_eq!(sub_delayed.cues[0].start.as_millis_rounded(), 5000);
    assert_eq!(sub_delayed.cues[0].end.as_millis_rounded(), 6000);
    assert_eq!(sub_delayed.cues[1].start.as_millis_rounded(), 7000);
    assert_eq!(sub_delayed.cues[2].start.as_millis_rounded(), 9000);

    // 2. Media start_time 2000ms skips "First" and shifts "Second" -> 0..1000, "Third" -> 2000..3000
    let trimmed_mp4 = build_tx3g_mp4_with_edits(0x15C7, "English", &[(4800, 2000)]);
    let sub_trimmed = mp4::extract_track(&trimmed_mp4, 1).unwrap();
    assert_eq!(sub_trimmed.cues.len(), 2);
    assert_eq!(sub_trimmed.cues[0].text, "Second");
    assert_eq!(sub_trimmed.cues[0].start.as_millis_rounded(), 0);
    assert_eq!(sub_trimmed.cues[1].text, "Third");
    assert_eq!(sub_trimmed.cues[1].start.as_millis_rounded(), 2000);

    // 3. QuickTime unspecified language 0x7FFF and 0x0000 never produce control chars
    for bad_lang in [0x7FFFu16, 0x0000u16] {
        let qt_mp4 = build_tx3g_mp4_with_edits(bad_lang, "", &[]);
        let t = mp4::list_tracks(&qt_mp4).unwrap();
        assert_eq!(t[0].language, None);
    }

    // 4. Fragmented DASH MP4 (`moof`/`traf`/`tfhd`/`tfdt`/`trun` + `mdat` with `wvtt` `vttc`/`payl`)
    let ftyp = mp4_box(b"ftyp", b"iso5\x00\x00\x00\x01iso5dash");
    let mut mvhd_b = vec![0u8; 100];
    mvhd_b[12..16].copy_from_slice(&1000u32.to_be_bytes());
    let mut tkhd_b = vec![0u8; 84];
    tkhd_b[12..16].copy_from_slice(&2u32.to_be_bytes());
    let mut mdhd_b = vec![0u8; 24];
    mdhd_b[12..16].copy_from_slice(&1000u32.to_be_bytes());
    let mut hdlr_b = vec![0u8; 24];
    hdlr_b[8..12].copy_from_slice(b"text");
    let mut stsd_b = vec![0u8; 16];
    stsd_b[7] = 1;
    stsd_b[11] = 8;
    stsd_b[12..16].copy_from_slice(b"wvtt");
    let stbl = mp4_box(b"stbl", &mp4_box(b"stsd", &stsd_b));
    let mut mdia_b = Vec::new();
    mdia_b.extend_from_slice(&mp4_box(b"mdhd", &mdhd_b));
    mdia_b.extend_from_slice(&mp4_box(b"hdlr", &hdlr_b));
    mdia_b.extend_from_slice(&mp4_box(b"minf", &stbl));
    let mut trak_b = Vec::new();
    trak_b.extend_from_slice(&mp4_box(b"tkhd", &tkhd_b));
    trak_b.extend_from_slice(&mp4_box(b"mdia", &mdia_b));
    let mut moov_b = Vec::new();
    moov_b.extend_from_slice(&mp4_box(b"mvhd", &mvhd_b));
    moov_b.extend_from_slice(&mp4_box(b"trak", &trak_b));
    let moov = mp4_box(b"moov", &moov_b);

    let vttc = mp4_box(b"vttc", &mp4_box(b"payl", b"DASH WebVTT cue"));
    // tfhd: track_id = 2
    let mut tfhd_b = vec![0u8; 8];
    tfhd_b[4..8].copy_from_slice(&2u32.to_be_bytes());
    // tfdt: v0, base_decode_time = 5000 (5.0s)
    let mut tfdt_b = vec![0u8; 8];
    tfdt_b[4..8].copy_from_slice(&5000u32.to_be_bytes());
    // trun: flags = 0x000300 (duration + size present), 1 sample (dur=2500, size=vttc.len())
    let mut trun_b = vec![0u8, 0x00, 0x03, 0x00];
    trun_b.extend_from_slice(&1u32.to_be_bytes());
    trun_b.extend_from_slice(&2500u32.to_be_bytes());
    trun_b.extend_from_slice(&(vttc.len() as u32).to_be_bytes());

    let mut traf_b = Vec::new();
    traf_b.extend_from_slice(&mp4_box(b"tfhd", &tfhd_b));
    traf_b.extend_from_slice(&mp4_box(b"tfdt", &tfdt_b));
    traf_b.extend_from_slice(&mp4_box(b"trun", &trun_b));
    let moof = mp4_box(b"moof", &mp4_box(b"traf", &traf_b));
    let mdat = mp4_box(b"mdat", &vttc);

    let mut dash_mp4 = Vec::new();
    dash_mp4.extend_from_slice(&ftyp);
    dash_mp4.extend_from_slice(&moov);
    dash_mp4.extend_from_slice(&moof);
    dash_mp4.extend_from_slice(&mdat);

    let dash_sub = mp4::extract_track(&dash_mp4, 2).expect("extract DASH wvtt");
    assert_eq!(dash_sub.cues.len(), 1);
    assert_eq!(dash_sub.cues[0].text, "DASH WebVTT cue");
    assert_eq!(dash_sub.cues[0].start.as_millis_rounded(), 5000);
    assert_eq!(dash_sub.cues[0].end.as_millis_rounded(), 7500);
}

// =========================================================================
// 8. JSON-RPC 2.0 Bridge Coverage for All New Endpoints
// =========================================================================

#[test]
fn json_rpc_bridge_v020_endpoints() {
    let mut host = SessionHost::new();

    // engine.info reports 30 formats
    let info = host.handle_json(r#"{"jsonrpc":"2.0","id":1,"method":"engine.info"}"#);
    assert!(info.contains("\"format_count\":30"), "info={info}");

    // doc.import_plain_text
    let imp = host.handle_json(
        r#"{"jsonrpc":"2.0","id":2,"method":"doc.import_plain_text","params":{"text":"HELLO WORLD.\nTHIS IS DR. WATSON IN NEW YORK.","mode":"one-line"}}"#,
    );
    assert!(imp.contains("\"cue_count\":2"), "imp={imp}");

    // tools.change_casing
    let cas = host.handle_json(
        r#"{"jsonrpc":"2.0","id":3,"method":"tools.change_casing","params":{"doc_id":1,"mode":"normal","custom_names":["Dr. Watson"]}}"#,
    );
    assert!(cas.contains("\"changed_cues\":2"), "cas={cas}");

    // translate.batches
    let bat = host.handle_json(
        r#"{"jsonrpc":"2.0","id":4,"method":"translate.batches","params":{"doc_id":1,"max_chars":500,"max_cues":10}}"#,
    );
    assert!(bat.contains("\"batch_count\":1"), "bat={bat}");

    // doc.split
    let spl = host.handle_json(
        r#"{"jsonrpc":"2.0","id":5,"method":"doc.split","params":{"doc_id":1,"parts":2,"rebase_to_zero":true}}"#,
    );
    assert!(spl.contains("\"doc_ids\":[2,3]"), "spl={spl}");

    // doc.merge_dual & doc.pair
    let dual = host.handle_json(
        r#"{"jsonrpc":"2.0","id":6,"method":"doc.merge_dual","params":{"primary_doc_id":1,"secondary_doc_id":1,"mode":"stacked"}}"#,
    );
    assert!(dual.contains("\"cue_count\":2"), "dual={dual}");

    let pair = host.handle_json(
        r#"{"jsonrpc":"2.0","id":7,"method":"doc.pair","params":{"original_doc_id":1,"translated_doc_id":1}}"#,
    );
    assert!(pair.contains("\"count\":2"), "pair={pair}");

    // media.shot_changes
    let shots = host.handle_json(
        r#"{"jsonrpc":"2.0","id":8,"method":"media.shot_changes","params":{"text":"1.500\npts_time:3.000","fps":"25"}}"#,
    );
    assert!(shots.contains("1500000") && shots.contains("3000000"), "shots={shots}");

    // tools.dialog_style, tools.merge_rollup, tools.merge_short_lines
    let open = host.handle_json(
        r#"{"jsonrpc":"2.0","id":9,"method":"doc.open_text","params":{"text":"1\n00:00:01,000 --> 00:00:02,000\n-Hi\n-Hello\n"}}"#,
    );
    assert!(open.contains("\"doc_id\":5"), "open={open}");
    let ds = host.handle_json(
        r#"{"jsonrpc":"2.0","id":10,"method":"tools.dialog_style","params":{"doc_id":5,"style":"both-space"}}"#,
    );
    assert!(ds.contains("\"changed_cues\":1"), "ds={ds}");
    let ru = host.handle_json(
        r#"{"jsonrpc":"2.0","id":11,"method":"tools.merge_rollup","params":{"doc_id":5}}"#,
    );
    assert!(ru.contains("\"after_count\":1"), "ru={ru}");
    let ms = host.handle_json(
        r#"{"jsonrpc":"2.0","id":12,"method":"tools.merge_short_lines","params":{"doc_id":5}}"#,
    );
    assert!(ms.contains("\"after_count\":1"), "ms={ms}");
}
