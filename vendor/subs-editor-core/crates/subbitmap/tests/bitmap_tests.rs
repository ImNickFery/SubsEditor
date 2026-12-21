//! Integration tests for `subbitmap` (Blu-ray PGS, DVD VobSub, BT.709, OCR binarize, PNG).

use subbitmap::bitmap::{IndexedBitmap, RgbaBitmap, RgbaColor, ycbcr_bt709_to_rgba};
use subbitmap::pgs::{SupCue, encode_pgs, parse_pgs};
use subbitmap::vobsub::{VobSubIndex, decode_vobsub_spu};
use subcore::time::Timestamp;

#[test]
fn libse_ycbcr_bt709_maps_to_rgb_not_bgr() {
    // Exact port of SubtitleEdit/tests/libse/Common/ColorUtilsTest.TextStPalette_YCbCr_MapsToRgbNotBgr
    let color = ycbcr_bt709_to_rgba(81, 90, 240, 255);
    assert!(color.r > 200, "expected red-dominant color, got {color:?}");
    assert!(color.b < 60, "expected little blue, got {color:?}");
}

#[test]
fn libse_idx_palette_eight_digit_hex_keeps_channel_order() {
    // Exact port of SubtitleEdit/tests/libse/Common/ColorUtilsTest.IdxPalette_EightDigitHex_KeepsChannelOrder
    let idx = VobSubIndex::parse(
        "size: 720x480\npalette: 80ff8000, 000000\ntimestamp: 00:00:01:500, filepos: 000000000\n",
    );
    assert_eq!(idx.width, 720);
    assert_eq!(idx.height, 480);
    assert_eq!(idx.palette.len(), 2);
    assert_eq!(idx.palette[0], RgbaColor::new(255, 128, 0, 0x80));
    assert_eq!(idx.palette[1], RgbaColor::new(0, 0, 0, 255));
    assert_eq!(idx.entries.len(), 1);
    assert_eq!(idx.entries[0].timestamp, Timestamp::from_millis(1500));
}

#[test]
fn bitmap_trim_ocr_binarize_and_valid_png() {
    let mut bmp = RgbaBitmap::empty(10, 10);
    bmp.set_pixel(3, 4, RgbaColor::WHITE);
    bmp.set_pixel(6, 7, RgbaColor::WHITE);

    let (trimmed, ox, oy) = bmp.trim_transparent_bounds(0).unwrap();
    assert_eq!((ox, oy), (3, 4));
    assert_eq!((trimmed.width, trimmed.height), (4, 4));

    let mono = trimmed.binarize_for_ocr(180);
    assert_eq!(mono.pixel(0, 0), RgbaColor::BLACK); // foreground text -> black
    assert_eq!(mono.pixel(1, 0), RgbaColor::WHITE); // background -> white

    let png = mono.to_png_bytes();
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
    assert!(png.windows(4).any(|w| w == b"IHDR"));
    assert!(png.windows(4).any(|w| w == b"IDAT"));
    assert!(png.windows(4).any(|w| w == b"IEND"));
}

#[test]
fn pgs_sup_binary_roundtrip() {
    let palette = vec![
        RgbaColor::TRANSPARENT,
        RgbaColor::WHITE,
        RgbaColor::new(255, 0, 0, 255),
    ];
    let mut pixels = vec![0u8; 8 * 4];
    // Draw a crisp red/white pattern across rows.
    for x in 1..7 {
        pixels[x] = 1;
        pixels[8 + x] = 2;
        pixels[16 + x] = 1;
    }
    let cue1 = SupCue {
        start: Timestamp::from_millis(1000),
        end: Timestamp::from_millis(3500),
        x: 400,
        y: 900,
        video_width: 1920,
        video_height: 1080,
        is_forced: true,
        bitmap: IndexedBitmap {
            width: 8,
            height: 4,
            palette: palette.clone(),
            pixels: pixels.clone(),
        },
    };
    let cue2 = SupCue {
        start: Timestamp::from_millis(4000),
        end: Timestamp::from_millis(6500),
        x: 500,
        y: 920,
        video_width: 1920,
        video_height: 1080,
        is_forced: false,
        bitmap: IndexedBitmap {
            width: 8,
            height: 4,
            palette,
            pixels: vec![1u8; 8 * 4],
        },
    };

    let bytes = encode_pgs(&[cue1, cue2], 1920, 1080);
    assert!(bytes.starts_with(b"PG"));

    let decoded = parse_pgs(&bytes).unwrap();
    assert_eq!(decoded.len(), 2);
    assert_eq!(decoded[0].x, 400);
    assert_eq!(decoded[0].y, 900);
    assert!(decoded[0].is_forced);
    assert_eq!(decoded[0].start, Timestamp::from_millis(1000));
    assert_eq!(decoded[0].end, Timestamp::from_millis(3500));
    assert_eq!(decoded[0].bitmap.width, 8);
    assert_eq!(decoded[0].bitmap.height, 4);
    assert_eq!(decoded[0].bitmap.pixels, pixels);

    assert!(!decoded[1].is_forced);
    assert_eq!(decoded[1].x, 500);
    assert!(decoded[1].bitmap.pixels.iter().all(|&p| p == 1));
}

#[test]
fn vobsub_spu_control_and_rle_decode() {
    // Minimal synthetic SPU: 4x2 pixels, color 1 on even row, color 2 on odd row.
    // Even row (offset 4): 4 pixels of color 1 -> 0x11 (count 4, color 1) -> 2 nibbles: (4<<2)|1 = 0x11!
    // Odd row (offset 5):  4 pixels of color 2 -> (4<<2)|2 = 0x12!
    let rle_even = 0x11u8;
    let rle_odd = 0x12u8;
    let ctrl_off = 6u16;
    let mut spu = vec![0u8, 0u8, (ctrl_off >> 8) as u8, ctrl_off as u8, rle_even, rle_odd];
    // Control block at offset 6:
    spu.extend_from_slice(&[0x00, 0x00]); // STM = 0
    spu.extend_from_slice(&[0x00, ctrl_off as u8]); // self next ptr
    spu.push(0x00); // FSTA_DSP (forced)
    spu.extend_from_slice(&[0x03, 0x32, 0x10]); // SET_COLOR: 3->3, 2->2, 1->1, 0->0
    spu.extend_from_slice(&[0x04, 0xFF, 0xF0]); // SET_CONTR: 3,2,1 opaque (15), 0 transparent (0)
    // SET_DAREA: x1=10, x2=13, y1=20, y2=21 -> width=4, height=2
    spu.extend_from_slice(&[0x05, 0x00, 0xA0, 0x0D, 0x01, 0x40, 0x15]);
    // SET_DSPXA: even=4, odd=5
    spu.extend_from_slice(&[0x06, 0x00, 0x04, 0x00, 0x05]);
    spu.push(0xFF); // END
    let total = spu.len() as u16;
    spu[0] = (total >> 8) as u8;
    spu[1] = total as u8;

    let palette = vec![
        RgbaColor::BLACK,
        RgbaColor::WHITE,
        RgbaColor::new(255, 0, 0, 255),
        RgbaColor::new(0, 255, 0, 255),
    ];
    let cue = decode_vobsub_spu(&spu, &palette, Timestamp::from_millis(500)).unwrap();
    assert!(cue.is_forced);
    assert_eq!((cue.x, cue.y), (10, 20));
    assert_eq!((cue.bitmap.width, cue.bitmap.height), (4, 2));
    assert_eq!(cue.bitmap.pixels[0..4], [1, 1, 1, 1]);
    assert_eq!(cue.bitmap.pixels[4..8], [2, 2, 2, 2]);
    assert_eq!(cue.bitmap.palette[0].a, 0);
    assert_eq!(cue.bitmap.palette[1].a, 255);
}
