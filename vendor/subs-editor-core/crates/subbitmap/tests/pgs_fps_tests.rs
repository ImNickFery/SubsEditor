//! Exact parity tests with Subtitle Edit's `BluRaySupFrameRateDetectorTests.cs`.

use subbitmap::{
    IndexedBitmap, RgbaColor, SupCue, detect_pgs_frame_rate, encode_pgs, parse_pgs_with_info,
};
use subcore::time::Timestamp;

const CODE_23976: u8 = 0x10;
const CODE_25: u8 = 0x30;
const FPS_23976: f64 = 24_000.0 / 1001.0;
const FPS_2997: f64 = 30_000.0 / 1001.0;

/// Deterministic LCG matching the structure of `BluRaySupFrameRateDetectorTests.FramePts`.
fn frame_pts(fps: f64, count: usize, whole_milliseconds: bool, origin: i64) -> Vec<i64> {
    let mut seed = (count as u64).wrapping_mul(6364136223846793005).wrapping_add(1);
    let mut pts = Vec::with_capacity(count);
    let mut frame = 10i64;
    for _ in 0..count {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let step = 20 + ((seed >> 33) % 180) as i64;
        frame += step;
        let exact = origin as f64 + (frame as f64) * 90_000.0 / fps;
        let v = if whole_milliseconds {
            ((exact / 90.0).round() * 90.0) as i64
        } else {
            exact.floor() as i64
        };
        pts.push(v);
    }
    pts
}

#[test]
fn pgs_frame_rate_detector_matches_libse_suite() {
    // 1. 23.976 timing with mislabeled 25 fps byte -> 23.976
    let pts = frame_pts(FPS_23976, 500, true, 0);
    assert!((detect_pgs_frame_rate(&pts, CODE_25) - FPS_23976).abs() < 1e-4);

    // 2. 25 fps timing with mislabeled 23.976 byte -> 25
    let pts = frame_pts(25.0, 500, true, 0);
    assert!((detect_pgs_frame_rate(&pts, CODE_23976) - 25.0).abs() < 1e-4);

    // 3. Disc rip 23.976 with non-zero origin 1234 -> 23.976
    let pts = frame_pts(FPS_23976, 800, false, 1234);
    assert!((detect_pgs_frame_rate(&pts, CODE_23976) - FPS_23976).abs() < 1e-4);

    // 4. 25 fps with declared 25 -> 25
    let pts = frame_pts(25.0, 300, true, 0);
    assert!((detect_pgs_frame_rate(&pts, CODE_25) - 25.0).abs() < 1e-4);

    // 5. 25 fps with unknown byte -> prefers lower rate (25 over 50)
    let pts = frame_pts(25.0, 300, true, 0);
    assert!((detect_pgs_frame_rate(&pts, 0) - 25.0).abs() < 1e-4);

    // 6. 29.97 timing with wrong byte -> 29.97
    let pts = frame_pts(FPS_2997, 500, true, 0);
    assert!((detect_pgs_frame_rate(&pts, CODE_25) - FPS_2997).abs() < 1e-4);

    // 7. Random times -> 0.0
    let mut seed = 42u64;
    let mut rand_pts = Vec::with_capacity(500);
    for _ in 0..500 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        rand_pts.push(((seed >> 16) % (90_000 * 3600 * 2)) as i64);
    }
    assert_eq!(detect_pgs_frame_rate(&rand_pts, CODE_25), 0.0);

    // 8. Whole-second times are ambiguous -> 0.0
    let whole_sec: Vec<i64> = (1..=30).map(|i| i * 7 * 90_000).collect();
    assert_eq!(detect_pgs_frame_rate(&whole_sec, CODE_23976), 0.0);

    // 9. Few times keep declared
    assert!((detect_pgs_frame_rate(&[1001, 50_000], CODE_25) - 25.0).abs() < 1e-4);
    assert!((detect_pgs_frame_rate(&[], CODE_25) - 25.0).abs() < 1e-4);
}

#[test]
fn parse_pgs_with_info_round_trip() {
    let mut palette = vec![RgbaColor::TRANSPARENT; 256];
    palette[1] = RgbaColor::new(255, 255, 255, 255);
    let bmp = IndexedBitmap {
        width: 4,
        height: 2,
        palette,
        pixels: vec![1, 1, 0, 0, 0, 1, 1, 0],
    };
    let cue = SupCue {
        start: Timestamp::from_millis(1000),
        end: Timestamp::from_millis(2500),
        x: 100,
        y: 900,
        video_width: 1920,
        video_height: 1080,
        is_forced: false,
        bitmap: bmp,
    };
    let encoded = encode_pgs(&[cue], 1920, 1080);
    let info = parse_pgs_with_info(&encoded).expect("parse pgs with info");
    assert_eq!(info.cues.len(), 1);
    assert_eq!(info.declared_fps_code, CODE_23976);
    assert!((info.detected_fps - FPS_23976).abs() < 1e-4);
}
