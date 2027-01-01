//! Tests for DVB Subtitles (ETS 300 743), VobSub encoding round-trip, and BDN XML+PNG export.

use subbitmap::{
    IndexedBitmap, RgbaColor, SupCue, decode_dvbsub_segments, decode_vobsub_spu, encode_vobsub_idx,
    encode_vobsub_spu, export_pgs_to_bdn, parse_dvbsub_pes,
};
use subcore::formats::FormatRegistry;
use subcore::formats::ParseOptions;
use subcore::time::{FrameRate, Timestamp};

fn make_dvb_pes(total_size: usize, declared_length: Option<u16>) -> Vec<u8> {
    let mut buf = vec![0u8; total_size];
    buf[0] = 0x00;
    buf[1] = 0x00;
    buf[2] = 0x01;
    buf[3] = 0xBD; // private_stream_1
    let len = declared_length.unwrap_or((total_size - 6) as u16);
    buf[4..6].copy_from_slice(&len.to_be_bytes());
    buf[6] = 0x00;
    buf[7] = 0x80; // PTS present
    buf[8] = 5;
    buf[9] = 0x21;
    buf[10] = 0x12;
    buf[11] = 0x34;
    buf[12] = 0x56;
    buf[13] = 0x79;
    buf[14] = 0x20; // sub-picture stream ID
    for (i, b) in buf.iter_mut().enumerate().skip(15) {
        *b = i as u8;
    }
    buf
}

#[test]
fn libse_dvbsub_pes_clamping_and_bounds() {
    let exact = make_dvb_pes(30, None);
    let mut oversized = vec![0xEEu8; 100];
    oversized[..exact.len()].copy_from_slice(&exact);

    let p_exact = parse_dvbsub_pes(&exact, 0, exact.len()).unwrap();
    let p_over = parse_dvbsub_pes(&oversized, 0, exact.len()).unwrap();
    assert_eq!(p_exact, p_over);
    assert_eq!(p_exact.stream_id, 0xBD);
    assert_eq!(p_exact.sub_picture_stream_id, 0x20);
    assert!(p_exact.pts.is_some());

    // Declared length larger than valid data must clamp to valid_len, never reading 0xEE garbage.
    let bad = make_dvb_pes(30, Some(100));
    let mut bad_over = vec![0xEEu8; 100];
    bad_over[..bad.len()].copy_from_slice(&bad);
    let p_bad = parse_dvbsub_pes(&bad_over, 0, bad.len()).unwrap();
    assert_eq!(p_bad.length, 24);
    assert!(!p_bad.payload.contains(&0xEE));

    // Shorter than fixed 9-byte PES header returns None even when buffer is larger.
    assert!(parse_dvbsub_pes(&exact, 0, 8).is_none());
}

fn push_dvb_seg(dst: &mut Vec<u8>, seg_type: u8, page_id: u16, body: &[u8]) {
    dst.push(0x0F);
    dst.push(seg_type);
    dst.extend_from_slice(&page_id.to_be_bytes());
    dst.extend_from_slice(&(body.len() as u16).to_be_bytes());
    dst.extend_from_slice(body);
}

#[test]
fn dvbsub_segments_decode_8bpp_region_and_clut() {
    let mut raw = vec![0x20u8, 0x00]; // PES data_identifier + stream_id

    // DDS (1920x1080, offset 10, 20)
    let mut dds = vec![0x08u8]; // display_window_flag = 1
    dds.extend_from_slice(&1919u16.to_be_bytes());
    dds.extend_from_slice(&1079u16.to_be_bytes());
    dds.extend_from_slice(&10u16.to_be_bytes()); // win x min
    dds.extend_from_slice(&1909u16.to_be_bytes()); // win x max
    dds.extend_from_slice(&20u16.to_be_bytes()); // win y min
    dds.extend_from_slice(&1059u16.to_be_bytes()); // win y max
    push_dvb_seg(&mut raw, 0x14, 1, &dds);

    // PCS: region 0 at (100, 200)
    let mut pcs = vec![0x00, 0x00];
    pcs.extend_from_slice(&[0x00, 0x00, 0x00, 100, 0x00, 200]);
    push_dvb_seg(&mut raw, 0x10, 1, &pcs);

    // RCS: region 0, 4x2, 8-bpp (depth_code=3 -> 0x0C), clut 0, object 7 at (0, 0)
    let mut rcs = vec![0x00, 0x00];
    rcs.extend_from_slice(&4u16.to_be_bytes());
    rcs.extend_from_slice(&2u16.to_be_bytes());
    rcs.push(0x0C); // 8-bpp
    rcs.push(0x00); // clut_id = 0
    rcs.extend_from_slice(&[0x00, 0x00]); // bg colors
    rcs.extend_from_slice(&7u16.to_be_bytes()); // obj_id = 7
    rcs.extend_from_slice(&[0x00, 0x00, 0x00, 0x00]); // rel_x=0, rel_y=0
    push_dvb_seg(&mut raw, 0x11, 1, &rcs);

    // CDS: entry 0 transparent, entry 1 opaque white (Y=235, Cr=128, Cb=128, T=0)
    let cds = vec![
        0x00, 0x00,
        0x00, 0x01, 16, 128, 128, 255, // entry 0: T=255 -> alpha=0
        0x01, 0x01, 235, 128, 128, 0, // entry 1: T=0 -> alpha=255 white
    ];
    push_dvb_seg(&mut raw, 0x12, 1, &cds);

    // ODS: object 7, 8-bpp top field = [1, 1, 0x00, 0x02, 0xF0] (2 white, 2 transparent), bot same
    let field = vec![0x12, 0x01, 0x01, 0x00, 0x02, 0x00, 0x00, 0xF0];
    let mut ods = vec![0x00, 0x07, 0x00];
    ods.extend_from_slice(&(field.len() as u16).to_be_bytes());
    ods.extend_from_slice(&(field.len() as u16).to_be_bytes());
    ods.extend_from_slice(&field);
    ods.extend_from_slice(&field);
    push_dvb_seg(&mut raw, 0x13, 1, &ods);

    push_dvb_seg(&mut raw, 0x80, 1, &[]);

    let (dds_out, regions) = decode_dvbsub_segments(&raw);
    assert_eq!(dds_out.unwrap().width, 1920);
    assert_eq!(regions.len(), 1);
    assert_eq!(regions[0].x, 110); // 10 (DDS) + 100 (PCS)
    assert_eq!(regions[0].y, 220); // 20 (DDS) + 200 (PCS)
    assert_eq!(regions[0].bitmap.pixels, vec![1, 1, 0, 0, 1, 1, 0, 0]);
    assert_eq!(regions[0].bitmap.palette[0].a, 0);
    assert_eq!(regions[0].bitmap.palette[1].a, 255);
}

#[test]
fn vobsub_spu_and_idx_roundtrip() {
    let palette = vec![
        RgbaColor::TRANSPARENT,
        RgbaColor::WHITE,
        RgbaColor::new(255, 255, 0, 255),
        RgbaColor::BLACK,
    ];
    let bmp = IndexedBitmap {
        width: 8,
        height: 4,
        palette: palette.clone(),
        pixels: vec![
            0, 1, 1, 1, 1, 2, 2, 0,
            0, 3, 3, 1, 1, 3, 3, 0,
            1, 1, 1, 1, 0, 0, 0, 0,
            2, 2, 2, 2, 2, 2, 2, 2,
        ],
    };

    let spu = encode_vobsub_spu(&bmp);
    let mut full_pal = palette;
    full_pal.resize(16, RgbaColor::BLACK);
    let decoded = decode_vobsub_spu(&spu, &full_pal, Timestamp::ZERO).unwrap();
    assert_eq!(decoded.bitmap.width, 8);
    assert_eq!(decoded.bitmap.height, 4);
    assert_eq!(decoded.bitmap.pixels, bmp.pixels);

    let idx = subbitmap::vobsub::VobSubIndex {
        width: 720,
        height: 480,
        palette: full_pal,
        entries: vec![subbitmap::vobsub::VobSubEntry {
            timestamp: Timestamp::from_millis(1234),
            filepos: 0x0000_0800,
        }],
    };
    let idx_text = encode_vobsub_idx(&idx);
    let reparsed = subbitmap::VobSubIndex::parse(&idx_text);
    assert_eq!(reparsed.width, 720);
    assert_eq!(reparsed.entries.len(), 1);
    assert_eq!(reparsed.entries[0].filepos, 0x800);
}

#[test]
fn pgs_exports_to_bdn_xml_and_valid_png() {
    let cue = SupCue {
        start: Timestamp::from_millis(1000),
        end: Timestamp::from_millis(3000),
        x: 100,
        y: 800,
        video_width: 1920,
        video_height: 1080,
        is_forced: true,
        bitmap: IndexedBitmap {
            width: 4,
            height: 4,
            palette: vec![RgbaColor::TRANSPARENT, RgbaColor::WHITE],
            pixels: vec![
                0, 0, 0, 0,
                0, 1, 1, 0,
                0, 1, 1, 0,
                0, 0, 0, 0,
            ],
        },
    };

    let bundle = export_pgs_to_bdn(&[cue], FrameRate::FPS_25, "eng").unwrap();
    assert_eq!(bundle.assets.len(), 1);
    assert_eq!(bundle.assets[0].filename, "sub_0001.png");
    assert!(bundle.assets[0].png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));

    let reg = FormatRegistry::with_builtins();
    let rep = reg
        .parse_bytes(bundle.xml.as_bytes(), &ParseOptions::default())
        .unwrap();
    assert_eq!(rep.format_id, "bdn-xml");
    assert_eq!(rep.subtitle.cues.len(), 1);
    assert_eq!(rep.subtitle.cues[0].text, "sub_0001.png");
    // Trimmed 2x2 opaque center at offset (+1, +1)
    assert_eq!(rep.subtitle.cues[0].extra.get("bdn_width").map(String::as_str), Some("2"));
    assert_eq!(rep.subtitle.cues[0].extra.get("bdn_x").map(String::as_str), Some("101"));
    assert_eq!(rep.subtitle.cues[0].extra.get("bdn_y").map(String::as_str), Some("801"));
    assert_eq!(rep.subtitle.cues[0].extra.get("bdn_forced").map(String::as_str), Some("True"));
}

#[test]
fn audit_v011_vobsub_multipacket_spu_and_non_ascii_idx_color() {
    // 1. Non-ASCII 6-byte string must return None, never panic on char boundary
    assert!(subbitmap::vobsub::parse_idx_hex_color("あい").is_none());

    // 2. Multi-packet DVD SPU (packet 1 -> packet 2 with STP_DSP pointing to itself) must terminate!
    let mut spu = vec![0u8; 4]; // header placeholder
    spu.extend_from_slice(&[0x40, 0x40]); // minimal 2-byte RLE
    let ctrl1_off = spu.len(); // 6
    let ctrl2_off = ctrl1_off + 20; // 26
    // Packet 1: date=0, next=ctrl2_off, SET_COLOR, SET_ALPHA, SET_DAREA (2x2), SET_DSPXA, STA_DSP, END
    spu.extend_from_slice(&[
        0x00, 0x00,
        (ctrl2_off >> 8) as u8, ctrl2_off as u8,
        0x03, 0x32, 0x10,
        0x04, 0xFF, 0xF0,
        0x05, 0x00, 0x00, 0x01, 0x00, 0x00, 0x01,
        0x06, 0x00, 0x04, 0x00, 0x05,
        0x01, 0xFF,
    ]);
    let actual_ctrl2 = spu.len();
    // Fix next pointer in packet 1
    spu[ctrl1_off + 2] = (actual_ctrl2 >> 8) as u8;
    spu[ctrl1_off + 3] = actual_ctrl2 as u8;
    // Packet 2: date=100, next=actual_ctrl2 (self = end of chain), STP_DSP (0x02), END (0xFF)
    spu.extend_from_slice(&[
        0x00, 100,
        (actual_ctrl2 >> 8) as u8, actual_ctrl2 as u8,
        0x02, 0xFF,
    ]);
    let total = spu.len() as u16;
    spu[0..2].copy_from_slice(&total.to_be_bytes());
    spu[2..4].copy_from_slice(&(ctrl1_off as u16).to_be_bytes());

    let pal = vec![RgbaColor::WHITE; 16];
    let cue = decode_vobsub_spu(&spu, &pal, Timestamp::ZERO).unwrap();
    assert_eq!(cue.bitmap.width, 2);
    assert_eq!(cue.bitmap.height, 2);
    assert!(cue.end > Timestamp::from_millis(1000));
}

#[test]
fn audit_v011_dvbsub_dds_max_u16_does_not_overflow() {
    let mut raw = Vec::new();
    // DDS with 0xFFFF width & height (would panic before saturating_add)
    let mut dds = vec![0x00u8];
    dds.extend_from_slice(&0xFFFFu16.to_be_bytes());
    dds.extend_from_slice(&0xFFFFu16.to_be_bytes());
    push_dvb_seg(&mut raw, 0x14, 1, &dds);
    push_dvb_seg(&mut raw, 0x80, 1, &[]);
    let (dds_out, _) = decode_dvbsub_segments(&raw);
    assert_eq!(dds_out.unwrap().width, u16::MAX);
}

#[test]
fn decode_vob_stream_demuxes_and_decodes_raw_mpeg_ps_vob() {
    // Build a valid 2x2 DVD SPU and wrap it inside an MPEG-2 PS (VOB) Private Stream 1 pack
    let mut spu = vec![0u8; 4];
    spu.extend_from_slice(&[0x40, 0x40]);
    let ctrl1_off = spu.len();
    spu.extend_from_slice(&[
        0x00, 0x00, 0x00, 0x00,
        0x03, 0x32, 0x10,
        0x04, 0xFF, 0xF0,
        0x05, 0x00, 0x00, 0x01, 0x00, 0x00, 0x01,
        0x06, 0x00, 0x04, 0x00, 0x05,
        0x01, 0xFF,
    ]);
    let ctrl2_off = spu.len();
    spu[ctrl1_off + 2] = (ctrl2_off >> 8) as u8;
    spu[ctrl1_off + 3] = ctrl2_off as u8;
    spu.extend_from_slice(&[0x00, 90, (ctrl2_off >> 8) as u8, ctrl2_off as u8, 0x02, 0xFF]);
    let total = spu.len() as u16;
    spu[0..2].copy_from_slice(&total.to_be_bytes());
    spu[2..4].copy_from_slice(&(ctrl1_off as u16).to_be_bytes());

    let mut vob = vec![
        0x00, 0x00, 0x01, 0xBA, 0x44, 0x00, 0x04, 0x00, 0x04, 0x01, 0x01, 0x89, 0xC3, 0xF8,
    ];
    let pes_len = (8 + 1 + spu.len()) as u16;
    vob.extend_from_slice(&[0x00, 0x00, 0x01, 0xBD]);
    vob.extend_from_slice(&pes_len.to_be_bytes());
    // PTS = 90_000 ticks (1.000 s)
    vob.extend_from_slice(&[0x81, 0x80, 0x05, 0x21, 0x00, 0x05, 0xBF, 0x21]);
    vob.push(0x20); // subpicture stream 0
    vob.extend_from_slice(&spu);

    let pal = vec![RgbaColor::WHITE; 16];
    let cues = subbitmap::vobsub::decode_vob_stream(&vob, Some(0x20), &pal).unwrap();
    assert_eq!(cues.len(), 1);
    assert_eq!(cues[0].bitmap.width, 2);
    assert_eq!(cues[0].bitmap.height, 2);
    assert!(cues[0].end > cues[0].start);
}
