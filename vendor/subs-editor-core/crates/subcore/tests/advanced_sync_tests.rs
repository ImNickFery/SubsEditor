//! Comprehensive tests for Piecewise Multi-Point Sync and Automatic Reference-Subtitle Sync
//! (`sync_via_other_subtitle`):
//! - `PiecewiseSync`: exact anchor identity, 3 extrapolation modes, commercial-break
//!   duration preservation guard, `from_cue_anchors`, validation errors
//! - `sync_via_other_subtitle`:
//!   - Pure global shift (positive & negative) across mismatched Persian/English cue structures
//!     (missing/extra SDH cues, split/merged cues, natural timing jitter)
//!   - PAL ↔ Film FPS mismatch (`23.976` → `25.0`) + offset over a 50-minute movie
//!   - 3-Act mid-movie commercial breaks (`PiecewiseCuts`, exact cut localization, 0 stretched cues)
//!   - Unrelated subtitle safety guard, dry-run preview & optional edge snapping
//! - Full JSON-RPC 2.0 `SessionHost` integration (`sync.piecewise`, `sync.via_reference`, Undo)

use subcore::bridge::SessionHost;
use subcore::model::{Cue, Subtitle};
use subcore::sync::{
    ExtrapolationMode, PiecewiseSync, ReferenceSyncMode, ReferenceSyncOptions,
    interval_overlap_f1, sync_via_other_subtitle,
};
use subcore::time::Timestamp;

/// Builds a realistic pseudo-random movie dialogue timeline with varying cue lengths and
/// scene pauses (so autocorrelation has a sharp unique peak, just like real movies).
fn build_movie_reference(cue_count: usize, start_ms: i64) -> Subtitle {
    let mut sub = Subtitle::new();
    let mut seed = 0x5EED_CAFE_u64;
    let mut t_ms = start_ms;
    for i in 0..cue_count {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let dur_ms = 1_100 + ((seed >> 33) % 2_600) as i64;
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        // Periodic scene silence pauses create strong structural landmarks.
        let gap_ms = if i % 7 == 6 {
            4_500 + ((seed >> 33) % 8_000) as i64
        } else {
            180 + ((seed >> 33) % 1_400) as i64
        };
        sub.cues.push(Cue::new(
            i + 1,
            Timestamp::from_millis(t_ms),
            Timestamp::from_millis(t_ms + dur_ms),
            format!("English reference line #{i}"),
        ));
        t_ms += dur_ms + gap_ms;
    }
    sub
}

// =========================================================================
// 1. PiecewiseSync — Anchors, Extrapolation Modes, Jump-Slope Guard & Errors
// =========================================================================

#[test]
fn piecewise_sync_exact_anchors_extrapolation_and_commercial_break_guard() {
    // 1. Exact identity at every anchor across 4 points
    let anchors = [
        (Timestamp::from_millis(10_000), Timestamp::from_millis(12_000)), // +2s
        (Timestamp::from_millis(60_000), Timestamp::from_millis(62_000)), // +2s (slope 1.0)
        (Timestamp::from_millis(65_000), Timestamp::from_millis(187_000)), // +122s (commercial break! slope = 25.0)
        (Timestamp::from_millis(120_000), Timestamp::from_millis(242_000)), // +122s (slope 1.0)
    ];
    let pw = PiecewiseSync::from_anchors(&anchors, ExtrapolationMode::ConstantOffset).unwrap();
    for &(x, y) in &anchors {
        assert_eq!(pw.map(x), y, "exact anchor identity failed at {x:?}");
    }
    // Extrapolation ConstantOffset: before 10s uses +2s, after 120s uses +122s
    assert_eq!(pw.map(Timestamp::from_millis(2_000)), Timestamp::from_millis(4_000));
    assert_eq!(pw.map(Timestamp::from_millis(130_000)), Timestamp::from_millis(252_000));

    // EdgeSlope vs GlobalTrend extrapolation
    let fps_anchors = [
        (Timestamp::from_millis(100_000), Timestamp::from_millis(110_000)),
        (Timestamp::from_millis(200_000), Timestamp::from_millis(220_000)), // slope = 1.1
    ];
    let pw_edge = PiecewiseSync::from_anchors(&fps_anchors, ExtrapolationMode::EdgeSlope).unwrap();
    assert_eq!(pw_edge.map(Timestamp::from_millis(0)), Timestamp::from_millis(0));
    assert_eq!(pw_edge.map(Timestamp::from_millis(300_000)), Timestamp::from_millis(330_000));

    let pw_global = PiecewiseSync::from_anchors(&fps_anchors, ExtrapolationMode::GlobalTrend).unwrap();
    assert_eq!(pw_global.map(Timestamp::from_millis(300_000)), Timestamp::from_millis(330_000));

    // Commercial-break jump-slope duration guard: a 2s cue straddling [61s..63s] (inside the
    // slope=25.0 break between 60s and 65s) MUST preserve its 2s duration instead of stretching to 50s!
    let mut sub = Subtitle::new();
    sub.cues.push(Cue::new(1, Timestamp::from_millis(30_000), Timestamp::from_millis(32_000), "Act 1"));
    sub.cues.push(Cue::new(2, Timestamp::from_millis(61_000), Timestamp::from_millis(63_000), "Across cut"));
    sub.cues.push(Cue::new(3, Timestamp::from_millis(100_000), Timestamp::from_millis(102_000), "Act 2"));
    pw.apply(&mut sub);

    assert_eq!(sub.cues[0].start.as_millis_rounded(), 32_000);
    assert_eq!(sub.cues[0].duration().as_millis_rounded(), 2_000);
    assert_eq!(sub.cues[1].duration().as_millis_rounded(), 2_000); // NOT 50,000ms!
    assert_eq!(sub.cues[2].start.as_millis_rounded(), 222_000);

    // from_cue_anchors & validation errors
    let pw_cue = PiecewiseSync::from_cue_anchors(
        &sub,
        &[(0, Timestamp::from_millis(40_000)), (2, Timestamp::from_millis(240_000))],
        ExtrapolationMode::ConstantOffset,
    )
    .unwrap();
    assert_eq!(pw_cue.anchors().len(), 2);

    assert!(PiecewiseSync::from_anchors(&[], ExtrapolationMode::ConstantOffset).is_err());
    // Conflicting targets at same source time
    assert!(
        PiecewiseSync::from_anchors(
            &[
                (Timestamp::from_millis(1000), Timestamp::from_millis(2000)),
                (Timestamp::from_millis(1000), Timestamp::from_millis(3000)),
            ],
            ExtrapolationMode::ConstantOffset
        )
        .is_err()
    );
    // Non-monotonic target timestamps
    assert!(
        PiecewiseSync::from_anchors(
            &[
                (Timestamp::from_millis(1000), Timestamp::from_millis(5000)),
                (Timestamp::from_millis(2000), Timestamp::from_millis(4000)),
            ],
            ExtrapolationMode::ConstantOffset
        )
        .is_err()
    );
}

// =========================================================================
// 2. Sync via Other Subtitle — Offset + Mismatched Persian/English Cues
// =========================================================================

#[test]
fn reference_sync_constant_offset_with_missing_extra_and_split_cues() {
    let reference = build_movie_reference(50, 20_000);

    // Build a realistic Persian target shifted by -14,350 ms (so target needs +14,350 ms),
    // dropping every 5th cue (extra SDH in English), adding 2 extra translator credits,
    // splitting every 9th cue into two, and adding ±35 ms human timing jitter!
    let shift_ms = -14_350i64;
    let mut target = Subtitle::new();
    target.cues.push(Cue::new(
        1,
        Timestamp::from_millis(500),
        Timestamp::from_millis(2_500),
        "ترجمه فارسی توسط تیم زیرنویس",
    ));
    for (i, rc) in reference.cues.iter().enumerate() {
        if i % 5 == 0 {
            continue; // missing SDH line in Persian
        }
        let jitter = ((i as i64 % 3) - 1) * 30;
        let s = rc.start.as_millis_rounded() + shift_ms + jitter;
        let e = rc.end.as_millis_rounded() + shift_ms + jitter;
        if i % 9 == 4 && e - s > 1_200 {
            let mid = (s + e) / 2;
            target.cues.push(Cue::new(
                target.cues.len() + 1,
                Timestamp::from_millis(s),
                Timestamp::from_millis(mid - 40),
                format!("بخش اول خط {i}"),
            ));
            target.cues.push(Cue::new(
                target.cues.len() + 1,
                Timestamp::from_millis(mid + 40),
                Timestamp::from_millis(e),
                format!("بخش دوم خط {i}"),
            ));
        } else {
            target.cues.push(Cue::new(
                target.cues.len() + 1,
                Timestamp::from_millis(s),
                Timestamp::from_millis(e),
                format!("خط فارسی شماره {i}"),
            ));
        }
    }

    let before = interval_overlap_f1(&target, &reference);
    assert!(before < 0.65, "before={before}");

    let rep = sync_via_other_subtitle(&mut target, &reference, &ReferenceSyncOptions::default())
        .expect("reference sync should succeed");
    assert_eq!(rep.mode, ReferenceSyncMode::GlobalLinear);
    assert!(rep.confidence > before + 0.20 && rep.confidence > 0.78, "before={before:.3} conf={:.3}", rep.confidence);
    assert!((rep.global_offset_ms - 14_350.0).abs() < 60.0, "offset={:.1}", rep.global_offset_ms);
    assert!((rep.detected_scale - 1.0).abs() < 0.002, "scale={:.6}", rep.detected_scale);
}

// =========================================================================
// 3. Sync via Other Subtitle — PAL ↔ Film FPS Drift (23.976 -> 25) + Offset
// =========================================================================

#[test]
fn reference_sync_detects_fps_drift_23976_to_25_plus_offset() {
    // 50-minute movie (300 cues spanning ~30+ minutes)
    let reference = build_movie_reference(120, 15_000);
    let pal_over_film = 25.0 / (24_000.0 / 1001.0); // ~1.042709
    let offset_ms = 5_200.0;

    // Target was timed for 25 fps and shifted early by 5.2s relative to 23.976 reference:
    // reference = target * pal_over_film + offset_ms  =>  target = (reference - offset_ms) / pal_over_film
    let mut target = Subtitle::new();
    for (i, rc) in reference.cues.iter().enumerate() {
        if i % 8 == 3 {
            continue;
        }
        let ts = ((rc.start.as_micros() as f64 - offset_ms * 1000.0) / pal_over_film).round() as i64;
        let te = ((rc.end.as_micros() as f64 - offset_ms * 1000.0) / pal_over_film).round() as i64;
        target.cues.push(Cue::new(
            target.cues.len() + 1,
            Timestamp::from_micros(ts),
            Timestamp::from_micros(te),
            format!("زیرنویس ۲۵ فریم شماره {i}"),
        ));
    }

    let before = interval_overlap_f1(&target, &reference);
    assert!(before < 0.65, "before={before}");

    let rep = sync_via_other_subtitle(&mut target, &reference, &ReferenceSyncOptions::default())
        .expect("FPS drift reference sync");
    assert!(
        (rep.detected_scale - pal_over_film).abs() < 0.001,
        "expected scale ~{pal_over_film:.6}, got {:.6}",
        rep.detected_scale
    );
    assert!(rep.confidence > before + 0.25 && rep.confidence > 0.90, "before={before:.3} conf={:.3}", rep.confidence);

    // Check first and last cues are both tightly aligned (< 40ms error!)
    let first_err = (target.cues[0].start.as_millis_rounded() - reference.cues[0].start.as_millis_rounded()).abs();
    let last_err = (target.cues.last().unwrap().start.as_millis_rounded()
        - reference.cues.last().unwrap().start.as_millis_rounded())
    .abs();
    assert!(first_err < 40, "first_err={first_err}ms");
    assert!(last_err < 40, "last_err={last_err}ms");
}

// =========================================================================
// 4. Sync via Other Subtitle — 3-Act Mid-Movie Commercial Breaks (PiecewiseCuts)
// =========================================================================

#[test]
fn reference_sync_detects_three_act_commercial_breaks_piecewise() {
    // Reference movie has 60 cues with two commercial breaks inserted:
    //   Act 1 (cues 0..20):  target shifted by -2,000 ms (needs +2,000 ms)
    //   Act 2 (cues 20..40): target shifted by -19,500 ms (needs +19,500 ms, +17.5s break!)
    //   Act 3 (cues 40..60): target shifted by -38,000 ms (needs +38,000 ms, +18.5s break!)
    let mut reference = build_movie_reference(60, 45_000);
    // Insert real gaps in reference timeline matching the commercial breaks
    for c in &mut reference.cues[20..40] {
        c.shift(Timestamp::from_millis(17_500));
    }
    for c in &mut reference.cues[40..60] {
        c.shift(Timestamp::from_millis(36_000));
    }

    let mut target = Subtitle::new();
    for (i, rc) in reference.cues.iter().enumerate() {
        let needed_shift_ms = if i < 20 {
            2_000
        } else if i < 40 {
            19_500
        } else {
            38_000
        };
        target.cues.push(Cue::new(
            i + 1,
            Timestamp::from_millis(rc.start.as_millis_rounded() - needed_shift_ms),
            Timestamp::from_millis(rc.end.as_millis_rounded() - needed_shift_ms),
            format!("زیرنویس پارت‌دار #{i}"),
        ));
    }

    let rep = sync_via_other_subtitle(&mut target, &reference, &ReferenceSyncOptions::default())
        .expect("3-act commercial break sync");
    assert_eq!(rep.mode, ReferenceSyncMode::PiecewiseCuts);
    assert_eq!(rep.detected_cuts, 2, "expected 2 commercial breaks, got {}", rep.detected_cuts);
    assert!(rep.confidence > 0.95, "confidence={:.3}", rep.confidence);

    // Verify cues in ALL 3 acts aligned accurately (< 50ms error)!
    for idx in [0, 10, 19, 20, 30, 39, 40, 50, 59] {
        let err = (target.cues[idx].start.as_millis_rounded()
            - reference.cues[idx].start.as_millis_rounded())
        .abs();
        assert!(err < 50, "cue #{idx} error {err}ms too high");
    }
}

// =========================================================================
// 5. Safety Guard (Unrelated Movies), Dry-Run & Edge Snapping
// =========================================================================

#[test]
fn reference_sync_rejects_unrelated_movies_and_supports_dry_run_and_snap() {
    let reference = build_movie_reference(25, 10_000);

    // Completely unrelated sparse subtitle far outside offset window
    let mut unrelated = Subtitle::new();
    for i in 0..10 {
        unrelated.cues.push(Cue::new(
            i + 1,
            Timestamp::from_millis(i as i64 * 90_000),
            Timestamp::from_millis(i as i64 * 90_000 + 800),
            format!("Unrelated #{i}"),
        ));
    }
    let orig_clone = unrelated.clone();
    let err = sync_via_other_subtitle(
        &mut unrelated,
        &reference,
        &ReferenceSyncOptions {
            min_confidence: 0.45,
            ..Default::default()
        },
    );
    assert!(err.is_err(), "expected unrelated subtitles to fail confidence check");
    assert_eq!(unrelated.cues, orig_clone.cues, "failed sync must not mutate target");

    // Dry-run does not mutate target; snapping locks small ±80ms jitter to exact reference edges
    let mut jittered = reference.clone();
    for (i, c) in jittered.cues.iter_mut().enumerate() {
        let j = if i % 2 == 0 { 60 } else { -60 };
        c.shift(Timestamp::from_millis(3_000 + j));
    }
    let before_dry = jittered.clone();
    let dry_rep = sync_via_other_subtitle(
        &mut jittered,
        &reference,
        &ReferenceSyncOptions {
            dry_run: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(dry_rep.confidence > 0.90);
    assert_eq!(jittered.cues, before_dry.cues);

    let snap_rep = sync_via_other_subtitle(
        &mut jittered,
        &reference,
        &ReferenceSyncOptions {
            snap_threshold_ms: 120,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(snap_rep.confidence > 0.99, "snapped confidence={:.3}", snap_rep.confidence);
    assert_eq!(jittered.cues[0].start, reference.cues[0].start);
}

// =========================================================================
// 6. JSON-RPC 2.0 Bridge Integration (`sync.piecewise` & `sync.via_reference`)
// =========================================================================

#[test]
fn json_rpc_piecewise_and_reference_sync_with_undo() {
    let mut host = SessionHost::new();

    // Build 10-cue reference & shifted target SRT strings
    let reference = build_movie_reference(10, 10_000);
    let mut target = reference.clone();
    for c in &mut target.cues {
        c.shift(Timestamp::from_millis(-4_000));
    }
    let reg = subcore::FormatRegistry::with_builtins();
    let ref_srt = reg.find("srt").unwrap().format(&reference, None).unwrap();
    let tgt_srt = reg.find("srt").unwrap().format(&target, None).unwrap();

    let open_ref = host.handle_json(&format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"doc.open_text","params":{{"text":{:?}}}}}"#,
        ref_srt
    ));
    assert!(open_ref.contains("\"doc_id\":1"), "open_ref={open_ref}");

    let open_tgt = host.handle_json(&format!(
        r#"{{"jsonrpc":"2.0","id":2,"method":"doc.open_text","params":{{"text":{:?}}}}}"#,
        tgt_srt
    ));
    assert!(open_tgt.contains("\"doc_id\":2"), "open_tgt={open_tgt}");

    // Dry-run sync.via_reference
    let dry = host.handle_json(
        r#"{"jsonrpc":"2.0","id":3,"method":"sync.via_reference","params":{"doc_id":2,"reference_doc_id":1,"dry_run":true}}"#,
    );
    assert!(
        dry.contains("\"dry_run\":true") && dry.contains("\"global_offset_ms\":4000"),
        "dry={dry}"
    );

    // Real sync.via_reference + Undo
    let applied = host.handle_json(
        r#"{"jsonrpc":"2.0","id":4,"method":"sync.via_reference","params":{"doc_id":2,"reference_doc_id":1}}"#,
    );
    assert!(
        applied.contains("\"dry_run\":false") && applied.contains("\"confidence_pct\":100"),
        "applied={applied}"
    );

    let undo = host.handle_json(r#"{"jsonrpc":"2.0","id":5,"method":"doc.undo","params":{"doc_id":2}}"#);
    assert!(undo.contains("\"applied\":true"), "undo={undo}");

    // sync.piecewise via cue_points + Undo
    let pw = host.handle_json(
        r#"{"jsonrpc":"2.0","id":6,"method":"sync.piecewise","params":{"doc_id":2,"cue_points":[{"index":0,"target_ms":10000},{"index":9,"target_ms":60000}],"extrapolation":"constant"}}"#,
    );
    assert!(pw.contains("\"anchor_count\":2"), "pw={pw}");
    let got = host.handle_json(r#"{"jsonrpc":"2.0","id":7,"method":"doc.get","params":{"doc_id":2,"limit":1}}"#);
    assert!(got.contains("\"start_us\":10000000"), "got={got}");
}
