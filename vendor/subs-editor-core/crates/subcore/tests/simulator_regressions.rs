//! Regression tests locking in genuine bugs discovered by the 20-shard adversarial simulator (`se-sim`).

use subcore::fix::{FixOptions, FixRule, apply_fixes};
use subcore::persian::{PersianOrthographyOptions, normalize_persian_text};
use subcore::{Subtitle, Timestamp};

#[test]
fn regression_fix_short_duration_and_overlap_reach_fixed_point() {
    // Discovered by shard s06_fix_idempotency: when two cues start simultaneously or
    // within `min_gap_ms`, FixShortDisplayTimes used to ignore `cap` whenever `cap <= start`,
    // extending cue[0] into cue[1] only for FixOverlappingTimecodes to chop it back to 1ms
    // on every single pass (infinite ping-pong oscillation).
    let mut sub = Subtitle::new();
    sub.push_cue(
        Timestamp::from_millis(29_237),
        Timestamp::from_millis(29_400),
        "First overlapping cue",
    );
    sub.push_cue(
        Timestamp::from_millis(29_237),
        Timestamp::from_millis(31_000),
        "Simultaneous second cue",
    );
    sub.push_cue(
        Timestamp::from_millis(31_020),
        Timestamp::from_millis(38_500),
        "Long cue with tiny gap to next",
    );
    sub.push_cue(
        Timestamp::from_millis(38_100),
        Timestamp::from_millis(40_000),
        "Fourth cue",
    );

    let opts = FixOptions {
        rules: FixRule::all_rules(),
        ..FixOptions::default()
    };

    let _r1 = apply_fixes(&mut sub, &opts);
    let after_pass1 = sub.clone();
    let r2 = apply_fixes(&mut sub, &opts);
    let after_pass2 = sub.clone();
    let r3 = apply_fixes(&mut sub, &opts);

    assert_eq!(after_pass2, sub, "FixCommonErrors failed to converge");
    assert_eq!(
        r3.total_changes(),
        0,
        "Pass 3 must make 0 changes (pass2={}, pass3={:?})",
        r2.total_changes(),
        r3.changes
    );
    // Ensure cue 0 didn't bounce back into cue 1
    assert!(after_pass1.cues[0].end <= Timestamp::from_millis(29_238));
}

#[test]
fn regression_fix_short_gaps_respects_max_duration_no_oscillation() {
    // Cue 0 exceeds max_duration (7000ms) -> trimmed to 8000ms, leaving 80ms gap (< 100ms) to cue 1.
    // FixShortGaps must NOT stretch cue 0 back to 8040ms (7040ms > max_duration).
    let mut sub = Subtitle::new();
    sub.push_cue(
        Timestamp::from_millis(1_000),
        Timestamp::from_millis(8_060),
        "Long cue near max duration.",
    );
    sub.push_cue(
        Timestamp::from_millis(8_080),
        Timestamp::from_millis(10_000),
        "Following cue.",
    );

    let opts = FixOptions {
        rules: vec![FixRule::FixLongDisplayTimes, FixRule::FixShortGaps],
        min_duration_ms: 1_000,
        max_duration_ms: 7_000,
        min_gap_ms: 40,
        ..FixOptions::default()
    };

    let _ = apply_fixes(&mut sub, &opts);
    let snap = sub.clone();
    let r2 = apply_fixes(&mut sub, &opts);
    assert_eq!(sub, snap);
    assert_eq!(r2.total_changes(), 0);
}

#[test]
fn regression_persian_multi_space_before_punctuation_and_zwnj_is_single_pass_idempotent() {
    // Discovered by shard s12_persian_rtl (70 cases): multiple ASCII spaces before Persian
    // punctuation (e.g. "   ؟", "   ؛", "   ،") left one residual space after Pass 1 that was
    // only removed on Pass 2; similarly "می   خواهم" needed multi-space collapse before ZWNJ rules.
    let opts = PersianOrthographyOptions::standard();
    let samples = [
        "ماه می است   ؟<u>\u{200c}\u{200c} دنیا    III III",
        "</i>   ;رفته است",
        "Dr. .    ,بی تو",
        "می   خواهم کتاب   ها را بخوانم   !",
        "سلام (   دنیا   )   ،   خوبی   ؟",
    ];

    for sample in samples {
        let p1 = normalize_persian_text(sample, &opts);
        let p2 = normalize_persian_text(&p1, &opts);
        assert_eq!(
            p1, p2,
            "normalize_persian_text not idempotent in 1 pass for {sample:?}:\n  p1={p1:?}\n  p2={p2:?}"
        );
    }

    assert_eq!(
        normalize_persian_text("می   خواهم کتاب   ها را بخوانم   !", &opts),
        "می\u{200c}خواهم کتاب\u{200c}ها را بخوانم!"
    );
}

#[test]
fn regression_apply_fixes_selected_preserves_document_cue_numbers() {
    // Discovered by shard s09_selection_history: apply_fixes_selected rebuilt a temporary
    // subset Subtitle, called apply_fixes (which renumbered subset 1..K), and copied back
    // without restoring each cue's original document `number`!
    use subcore::selection::{CueSelection, apply_fixes_selected};

    let mut sub = Subtitle::new();
    for i in 0..6 {
        sub.push_cue(
            Timestamp::from_millis(i * 2_000),
            Timestamp::from_millis(i * 2_000 + 1_500),
            format!("  Cue  {i}  "),
        );
    }

    let sel = CueSelection::Indices(vec![2, 4, 5]);
    let opts = FixOptions {
        rules: vec![FixRule::TrimLines, FixRule::FixDuplicateSpaces],
        ..FixOptions::default()
    };
    let _ = apply_fixes_selected(&mut sub, &sel, &opts);

    for (idx, cue) in sub.cues.iter().enumerate() {
        assert_eq!(
            cue.number,
            idx + 1,
            "cue at index {idx} had corrupted number {}",
            cue.number
        );
    }
    assert_eq!(sub.cues[2].text, "Cue 2");
    assert_eq!(sub.cues[4].text, "Cue 4");
}

#[test]
fn regression_unneeded_periods_preserves_ellipsis_and_add_dash_ignores_bidi() {
    // Discovered by shard s06_fix_idempotency:
    // 1) FixUnneededPeriods chopped one dot off `؟...` -> `؟..`, oscillating with FixEllipses.
    // 2) FixHyphensAddDash didn't skip leading BiDi controls (`\u{2067}`, `\u{200f}`),
    //    prepending `- ` on every pass to Persian RTL dialogue cues (`- - - سلام`).
    // 3) FixLongLines unconditionally unwrapped short 2-line cues merged by FixShortLines.
    let mut sub = Subtitle::new();
    sub.push_cue(
        Timestamp::from_millis(1_000),
        Timestamp::from_millis(2_500),
        "چرا؟... و سلام،...",
    );
    sub.push_cue(
        Timestamp::from_millis(3_000),
        Timestamp::from_millis(5_000),
        "\u{2067}- سلام دنیا\u{2069}\n- حالت چطوره؟",
    );
    sub.push_cue(
        Timestamp::from_millis(5_100),
        Timestamp::from_millis(6_000),
        "Hi.",
    );
    sub.push_cue(
        Timestamp::from_millis(6_100),
        Timestamp::from_millis(7_000),
        "Bye.",
    );

    let opts = FixOptions {
        rules: FixRule::all_rules(),
        bidi_mode: subcore::rtl::BidiMode::Isolate,
        ..FixOptions::default()
    };

    let _ = apply_fixes(&mut sub, &opts);
    let _ = apply_fixes(&mut sub, &opts);
    let snap = sub.clone();
    let r3 = apply_fixes(&mut sub, &opts);
    assert_eq!(sub, snap, "FixCommonErrors failed to stabilize");
    assert_eq!(r3.total_changes(), 0, "unexpected pass-3 changes: {:?}", r3.changes);
    assert!(sub.cues[0].text.contains("؟..."));
    assert!(!sub.cues[1].text.contains("- -"));
}

#[test]
fn regression_dialogue_dash_before_punct_and_continuation_bidi_no_six_dots() {
    // Discovered by shard s06_fix_idempotency (Round 3):
    // 1) FixSpacesAroundPunctuation stripped the space after a speaker dialogue dash in `- ؟`.
    // 2) FixContinuationStyle appended `...` after `...\u{64b}\u{2069}` producing `......`.
    // 3) FixMissingPeriods appended `.` after trailing ASS tag + BiDi control `{\i0}\u{202c}`.
    let mut sub = Subtitle::new();
    sub.push_cue(
        Timestamp::from_millis(1_000),
        Timestamp::from_millis(2_500),
        "- ؟\n- بی‌شک هم",
    );
    sub.push_cue(
        Timestamp::from_millis(3_000),
        Timestamp::from_millis(4_500),
        "hello world...\u{64b}\u{2069}",
    );
    sub.push_cue(
        Timestamp::from_millis(5_000),
        Timestamp::from_millis(6_500),
        "and then more",
    );
    sub.push_cue(
        Timestamp::from_millis(7_500),
        Timestamp::from_millis(9_000),
        "1080p world\n\u{202b}نمی‌دانم {\\fs0}world {\\i0}\u{202c}",
    );

    let opts = FixOptions {
        rules: FixRule::all_rules(),
        bidi_mode: subcore::rtl::BidiMode::RlePdf,
        ..FixOptions::default()
    };

    let _ = apply_fixes(&mut sub, &opts);
    let _ = apply_fixes(&mut sub, &opts);
    let snap = sub.clone();
    let r3 = apply_fixes(&mut sub, &opts);
    assert_eq!(sub, snap);
    assert_eq!(r3.total_changes(), 0, "unexpected pass-3 changes: {:?}", r3.changes);
    assert!(sub.cues[0].text.contains("- ؟"));
    assert!(sub.cues.iter().all(|c| !c.text.contains("......")));
    assert!(sub.cues.last().is_some_and(|c| !c.text.ends_with("\u{202c}.")));
}

#[test]
fn regression_ocr_fix_preserves_ass_vector_drawing_commands() {
    // Discovered by shard s06_fix_idempotency (Round 4): fix_ocr_errors turned standalone
    // lowercase `l` (line-to) inside `{\p1}m 0 0 l 50 50{\p0}` into `I`, breaking ASS drawings!
    let mut sub = Subtitle::new();
    sub.push_cue(
        Timestamp::from_millis(1_000),
        Timestamp::from_millis(3_000),
        "{\\p1}m 0 0 l 50 50{\\p0} l'm here | ok",
    );

    let opts = FixOptions {
        rules: vec![FixRule::FixOcrCommonErrors],
        ..FixOptions::default()
    };
    let _ = apply_fixes(&mut sub, &opts);
    assert_eq!(
        sub.cues[0].text,
        "{\\p1}m 0 0 l 50 50{\\p0} I'm here I ok",
        "ASS vector drawing `l` command must NEVER be mutated by OCR fix"
    );
}

#[test]
fn regression_persian_url_after_digits_and_dialogue_closing_tag_idempotent() {
    // Discovered by EXTREME 850k-case run:
    // 1) s12_persian_rtl (iter=11242, 22859): `۱۲۳https://example.com/a,b?x=1` converted digits
    //    to `123https://...` on Pass 1, then Pass 2 failed to recognize `https://` after ASCII `3`
    //    and corrupted `,` and `?` inside the URL!
    let mut opts = PersianOrthographyOptions::standard();
    opts.digits = subcore::persian::DigitStyle::Latin;
    for sample in [
        "سلام ۱۲۳https://example.com/a,b?x=1 دنیا",
        "سلام ۱۲۳www.test.org/x?y=2 دنیا",
    ] {
        let p1 = normalize_persian_text(sample, &opts);
        let p2 = normalize_persian_text(&p1, &opts);
        assert_eq!(p1, p2, "URL after digits failed idempotency: p1={p1:?} p2={p2:?}");
        assert!(p1.contains("example.com/a,b?x=1") || p1.contains("www.test.org/x?y=2"));
    }

    // 2) s06_fix_idempotency (iter=14820, 18764): FixUnneededSpaces (`- </b>` -> `-</b>`)
    //    and FixDialogueHyphens (`-</b>` -> `- </b>`) ping-ponged infinitely!
    let mut sub = Subtitle::new();
    sub.push_cue(
        Timestamp::from_millis(1_000),
        Timestamp::from_millis(3_000),
        "- Hello\n- </b>",
    );
    let fix_opts = FixOptions {
        rules: vec![FixRule::FixUnneededSpaces, FixRule::FixDialogueHyphens],
        ..FixOptions::default()
    };
    let _ = apply_fixes(&mut sub, &fix_opts);
    let snap = sub.clone();
    let r2 = apply_fixes(&mut sub, &fix_opts);
    assert_eq!(sub, snap);
    assert_eq!(r2.total_changes(), 0);
}
