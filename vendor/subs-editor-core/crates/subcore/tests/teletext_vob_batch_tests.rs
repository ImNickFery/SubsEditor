//! Comprehensive `libse`-parity tests for Priority #6:
//! - **DVB Teletext (ETS 300 706 / EN 300 472):** `TeletextTablesTest.cs`, `DvbTeletextTest.cs`,
//!   `ManzanitaTeletextTest.cs`, and TS/PAT/PMT/PES extraction with 33-bit PTS wraparound.
//! - **MPEG-PS / DVD VOB demuxer:** `VobSubParserTest.cs` & `VobSubMergedPackTest.cs`.
//! - **Batch Convert pipeline:** recursive discovery, multi-stage transforms, QC, overwrite guard,
//!   error resilience, and JSON-RPC 2.0 `teletext.*` + `batch.convert`.

use std::path::PathBuf;
use subcore::batch::{BatchFileStatus, BatchOptions, BatchPipeline, batch_convert};
use subcore::containers::mpeg_ps::{
    VobMergedPack, extract_merged_packs, extract_raw_packs, fix_pack_times, is_mpeg_ps,
};
use subcore::containers::{
    ContainerKind, detect_container, extract_subtitle_track, list_subtitle_tracks, ts,
};
use subcore::persian::PersianOrthographyOptions;
use subcore::teletext::*;
use subcore::{SessionHost, Subtitle, Timestamp};

fn ts_ms(ms: i64) -> Timestamp {
    Timestamp::from_millis(ms)
}

// =========================================================================
// 1. TeletextTablesTest.cs & DvbTeletextTest.cs parity
// =========================================================================

#[test]
fn teletext_tables_hamming_g0_g2_and_clut_match_libse() {
    // Independent Latin G0 row copy — mutating one copy must never leak
    let pos = NATIONAL_SUBSET_POSITIONS[0];
    let mut row = create_latin_g0_row(0);
    let orig = row[pos];
    row[pos] = 'Ł';
    assert_eq!(row[pos], 'Ł');
    assert_eq!(create_latin_g0_row(0)[pos], orig);

    // X/28 designation map length
    assert_eq!(G0_DESIGNATION_COUNT, 56);

    // Hamming 8/4 round-trip + all 8 single-bit error corrections + double-bit rejection
    for nibble in 0u8..16 {
        let enc = hamming_8_4_encode(nibble);
        assert_eq!(hamming_8_4_decode(enc), Some(nibble));
        for bit in 0..8 {
            assert_eq!(hamming_8_4_decode(enc ^ (1 << bit)), Some(nibble));
        }
        assert_eq!(hamming_8_4_decode(enc ^ 0b0000_0011), None);
    }

    // Hamming 24/18 round-trip + all 24 single-bit error corrections (TeletextTablesTest.cs)
    for val in [0x00000u32, 0x3FFFF, 0x05937, 0x2ABC3] {
        let enc = hamming_24_18_encode(val);
        assert_eq!(hamming_24_18_decode(enc), Some(val));
        for bit in 0..24 {
            assert_eq!(
                hamming_24_18_decode(enc ^ (1u32 << bit)),
                Some(val),
                "val=0x{val:05x} bit={bit}"
            );
        }
    }

    // Teletext Latin G0 non-ASCII positions (# at 0x5F, £ at 0x23, no [ or ~)
    assert_eq!(try_get_latin_g0_code('#'), Some(0x5F));
    assert_eq!(try_get_latin_g0_code('£'), Some(0x23));
    assert_eq!(try_get_latin_g0_code('['), None);
    assert_eq!(try_get_latin_g0_code('~'), None);

    // G2 & diacritical X/26 replacements (`♪` -> (0x0F, 0x55), `ä` -> (0x18, b'a'), space -> None)
    assert_eq!(try_get_x26_replacement('♪'), Some((X26_G2_MODE, 0x55)));
    assert_eq!(try_get_x26_replacement('ä'), Some((0x18, b'a')));
    assert_eq!(try_get_x26_replacement(' '), None);

    // ETS 300 706 Table 30 default 32-entry color map
    assert_eq!(DEFAULT_COLOR_MAP.len(), 32);
    let level1 = [
        "#000000", "#ff0000", "#00ff00", "#ffff00", "#0000ff", "#ff00ff", "#00ffff", "#ffffff",
    ];
    for (i, &exp) in level1.iter().enumerate() {
        assert_eq!(teletext_color_to_html(DEFAULT_COLOR_MAP[i]), exp);
    }
    assert_eq!(teletext_color_to_html(DEFAULT_COLOR_MAP[17]), "#ff7700");
}

#[test]
fn teletext_dvbttx_header_and_transport_alignment_match_libse() {
    // Plain vs hearing_impaired header formatting & validation (DvbTeletextTest.cs)
    let plain = create_dvbttx_header(888, "eng", false);
    assert_eq!(plain, "<dvbteletext page=\"888\" language=\"eng\" />");
    assert_eq!(
        parse_dvbttx_header(&plain),
        Some((888, "eng".into(), false))
    );

    let hi = create_dvbttx_header(777, "fre", true);
    assert_eq!(parse_dvbttx_header(&hi), Some((777, "fre".into(), true)));

    assert_eq!(parse_dvbttx_header(""), None);
    assert_eq!(
        parse_dvbttx_header("<dvbteletext page=\"1200\" language=\"eng\" />"),
        None
    );

    // EN 300 472 transport packet alignment (ManzanitaTeletextTest.cs)
    for (max_u, exp) in [(0, 3), (3, 3), (4, 7), (5, 7), (7, 7), (8, 11)] {
        let units = teletext_data_units_per_packet(max_u);
        assert_eq!(units, exp);
        assert_eq!((45 + 1 + units * 46) % 184, 0);
    }
}

// =========================================================================
// 2. ManzanitaTeletextTest.cs Round-Trip (Level 1 + Level 2.5 + G2 + Alignment)
// =========================================================================

#[test]
fn teletext_round_trip_level1_level25_colors_g2_diacritics_alignment_and_pages() {
    let mut sub = Subtitle::new();
    sub.push_cue(ts_ms(1_000), ts_ms(3_000), "Hello world!");
    sub.push_cue(ts_ms(5_000), ts_ms(8_500), "Two lines\nof text.");
    sub.push_cue(
        ts_ms(10_000),
        ts_ms(12_000),
        "<font color=\"#00ff00\">Green line</font>",
    );
    sub.push_cue(
        ts_ms(13_000),
        ts_ms(15_000),
        "<font color=\"#ff8822\">♪ La la ä</font>",
    );
    sub.push_cue(
        ts_ms(16_000),
        ts_ms(18_000),
        "<font color=\"#770000\">Half red</font>",
    );
    sub.push_cue(ts_ms(19_000), ts_ms(21_000), "{\\an8}Up here");

    // MarginV = 5 -> rows 5 and 7 (NOT top aligned); MarginV = 1 -> rows 1 and 3 (top aligned)
    sub.push_cue(ts_ms(22_000), ts_ms(24_000), "First\nSecond");
    sub.cues.last_mut().unwrap().margin_v = 5;
    sub.push_cue(ts_ms(25_000), ts_ms(27_000), "Top1\nTop2");
    sub.cues.last_mut().unwrap().margin_v = 1;

    let pes = encode_teletext_pes_stream(&sub, 801);
    let pages = decode_teletext_pes_stream(&pes);
    let decoded = pages.get(&801).expect("page 801 present");

    assert_eq!(decoded.cues.len(), 8);
    assert_eq!(decoded.cues[0].text, "Hello world!");
    assert_eq!(decoded.cues[0].start, ts_ms(1_000));
    assert_eq!(decoded.cues[0].end, ts_ms(3_000));
    assert_eq!(decoded.cues[1].text, "Two lines\nof text.");
    assert_eq!(
        decoded.cues[2].text,
        "<font color=\"#00ff00\">Green line</font>"
    );
    assert_eq!(
        decoded.cues[3].text,
        "<font color=\"#ff8822\">♪ La la ä</font>"
    );
    assert_eq!(
        decoded.cues[4].text,
        "<font color=\"#770000\">Half red</font>"
    );
    assert_eq!(decoded.cues[5].text, "{\\an8}Up here");
    assert_eq!(decoded.cues[6].text, "First\nSecond");
    assert_eq!(decoded.cues[7].text, "{\\an8}Top1\nTop2");

    // 17 custom Level 2.5 colors: 17th snaps to nearest CLUT 2/3 entry (#ee1122 -> #ee1133)
    let mut color_sub = Subtitle::new();
    for i in 0..16 {
        let hex = format!("#{i:x}{i:x}1133");
        color_sub.push_cue(
            ts_ms(i * 3_000 + 1_000),
            ts_ms(i * 3_000 + 2_500),
            format!("<font color=\"{hex}\">Line {i}</font>"),
        );
    }
    color_sub.push_cue(
        ts_ms(49_000),
        ts_ms(50_500),
        "<font color=\"#ee1122\">Line 16</font>",
    );
    let c_pes = encode_teletext_pes_stream(&color_sub, 888);
    let c_dec = decode_teletext_pes_stream(&c_pes).remove(&888).unwrap();
    assert_eq!(c_dec.cues.len(), 17);
    assert_eq!(
        c_dec.cues[16].text,
        "<font color=\"#ee1133\">Line 16</font>"
    );
}

// =========================================================================
// 3. DVB Teletext inside MPEG-2 TS (PAT + PMT + 33-bit PTS wraparound)
// =========================================================================

fn encode_pts_90khz(ticks_33bit: u64) -> [u8; 5] {
    let p = ticks_33bit & ((1u64 << 33) - 1);
    [
        0x21 | (((p >> 30) as u8 & 0x07) << 1),
        ((p >> 22) & 0xFF) as u8,
        0x01 | (((p >> 15) as u8 & 0x7F) << 1),
        ((p >> 7) & 0xFF) as u8,
        0x01 | (((p as u8) & 0x7F) << 1),
    ]
}

fn build_ts_with_teletext(ttx_pid: u16, packets: &[(u64, Vec<u8>)]) -> Vec<u8> {
    let mut ts_bytes = Vec::new();
    let push_psi = |dst: &mut Vec<u8>, pid: u16, section: &[u8]| {
        let mut pkt = [0xFFu8; 188];
        pkt[0] = 0x47;
        pkt[1] = 0x40 | ((pid >> 8) as u8 & 0x1F);
        pkt[2] = (pid & 0xFF) as u8;
        pkt[3] = 0x10;
        pkt[4] = 0x00; // pointer field
        pkt[5..5 + section.len()].copy_from_slice(section);
        dst.extend_from_slice(&pkt);
    };

    // PAT: program 1 -> PMT PID 0x0100
    let pat = [
        0x00, 0xB0, 0x0D, 0x00, 0x01, 0xC1, 0x00, 0x00, 0x00, 0x01, 0xE1, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ];
    push_psi(&mut ts_bytes, 0x0000, &pat);

    // PMT: stream_type 0x06, elem PID = ttx_pid, descriptor 0x56 (DVB Teletext "eng")
    let desc = [0x56, 0x05, b'e', b'n', b'g', 0x10, 0x88];
    let es_len = desc.len() as u16;
    let sec_len = (9 + 5 + desc.len() + 4) as u16;
    let mut pmt = vec![
        0x02,
        0xB0 | ((sec_len >> 8) as u8 & 0x0F),
        (sec_len & 0xFF) as u8,
        0x00,
        0x01,
        0xC1,
        0x00,
        0x00,
        0xE1,
        0xFF,
        0xF0,
        0x00, // prog_info_len = 0
        0x06,
        0xE0 | ((ttx_pid >> 8) as u8 & 0x1F),
        (ttx_pid & 0xFF) as u8,
        0xF0 | ((es_len >> 8) as u8 & 0x0F),
        (es_len & 0xFF) as u8,
    ];
    pmt.extend_from_slice(&desc);
    pmt.extend_from_slice(&[0, 0, 0, 0]); // CRC placeholder
    push_psi(&mut ts_bytes, 0x0100, &pmt);

    // Packetize each Teletext PES payload across 188-byte TS packets
    for (pts_ticks, payload) in packets {
        let mut pes = Vec::with_capacity(14 + payload.len());
        let pes_len = (8 + payload.len()) as u16;
        pes.extend_from_slice(&[0x00, 0x00, 0x01, 0xBD]);
        pes.extend_from_slice(&pes_len.to_be_bytes());
        pes.extend_from_slice(&[0x80, 0x80, 0x05]);
        pes.extend_from_slice(&encode_pts_90khz(*pts_ticks));
        pes.extend_from_slice(payload);

        for (ci, chunk) in pes.chunks(184).enumerate() {
            let mut pkt = [0xFFu8; 188];
            pkt[0] = 0x47;
            pkt[1] = (if ci == 0 { 0x40 } else { 0x00 }) | ((ttx_pid >> 8) as u8 & 0x1F);
            pkt[2] = (ttx_pid & 0xFF) as u8;
            if chunk.len() == 184 {
                pkt[3] = 0x10;
                pkt[4..188].copy_from_slice(chunk);
            } else {
                let pad = 184 - chunk.len();
                pkt[3] = 0x30;
                pkt[4] = (pad - 1) as u8;
                if pad > 1 {
                    pkt[5] = 0x00;
                }
                pkt[4 + pad..188].copy_from_slice(chunk);
            }
            ts_bytes.extend_from_slice(&pkt);
        }
    }

    ts_bytes
}

#[test]
fn teletext_inside_mpeg_ts_pat_pmt_and_33bit_pts_wrap() {
    let mut sub = Subtitle::new();
    sub.push_cue(ts_ms(1_000), ts_ms(3_000), "Before wrap");
    sub.push_cue(ts_ms(5_000), ts_ms(7_000), "After wrap");

    let encoded = encode_teletext_pes_stream(&sub, 888);
    // Shift timestamps so cue 1 is 2 seconds before the 33-bit 90 kHz wrap and cue 2 crosses it!
    let base_ticks: u64 = (1u64 << 33) - 90_000 * 4;
    let wrapped_pes: Vec<(u64, Vec<u8>)> = encoded
        .into_iter()
        .map(|p| {
            let delta = ((p.pts.as_micros() as u128 * 90_000) / 1_000_000) as u64;
            ((base_ticks + delta) & ((1u64 << 33) - 1), p.payload)
        })
        .collect();

    let ts_bytes = build_ts_with_teletext(0x0200, &wrapped_pes);
    assert_eq!(detect_container(&ts_bytes), Some(ContainerKind::TransportStream));

    let tracks = list_subtitle_tracks(&ts_bytes).unwrap();
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0].track_number, 0x0200);
    assert_eq!(tracks[0].codec_id, "S_TELETEXT");
    assert_eq!(tracks[0].language.as_deref(), Some("eng"));
    assert!(tracks[0].is_text);

    // Direct container extraction decodes Teletext page 888 with monotonic unfolded timestamps!
    let extracted = extract_subtitle_track(&ts_bytes, 0x0200).unwrap();
    assert_eq!(extracted.cues.len(), 2);
    assert_eq!(extracted.cues[0].text, "Before wrap");
    assert_eq!(extracted.cues[1].text, "After wrap");
    assert_eq!(extracted.cues[0].duration(), ts_ms(2_000));
    assert_eq!(extracted.cues[1].duration(), ts_ms(2_000));
    // Exact 2-second gap preserved across 33-bit wrap!
    assert_eq!(extracted.cues[1].start - extracted.cues[0].end, ts_ms(2_000));

    let pages = ts::extract_teletext_pages(&ts_bytes, None).unwrap();
    assert!(pages.contains_key(&888));
}

// =========================================================================
// 4. MPEG-PS / DVD VOB Demuxer (`VobSubParserTest` & `VobSubMergedPackTest`)
// =========================================================================

const VOB_PACK_HDR: [u8; 14] = [
    0x00, 0x00, 0x01, 0xBA, 0x44, 0x00, 0x04, 0x00, 0x04, 0x01, 0x01, 0x89, 0xC3, 0xF8,
];

fn make_vob_pack(subtitle: bool, stream_id: u8, payload: &[u8], pts_ticks: u64) -> Vec<u8> {
    let mut pack = vec![0xFFu8; 2048];
    pack[0..14].copy_from_slice(&VOB_PACK_HDR);
    if subtitle {
        let pes_len = (8 + 1 + payload.len()) as u16;
        pack[14..18].copy_from_slice(&[0x00, 0x00, 0x01, 0xBD]);
        pack[18..20].copy_from_slice(&pes_len.to_be_bytes());
        pack[20..23].copy_from_slice(&[0x81, 0x80, 0x05]);
        pack[23..28].copy_from_slice(&encode_pts_90khz(pts_ticks));
        pack[28] = stream_id;
        pack[29..29 + payload.len()].copy_from_slice(payload);
    } else {
        pack[14..20].copy_from_slice(&[0x00, 0x00, 0x01, 0xE0, 0x07, 0xEC]);
    }
    pack
}

#[test]
fn mpeg_ps_vob_skips_video_packs_junk_and_straddling_start_codes() {
    // Exact parity with VobSubParserTest::OpenSkipsVideoPacksAndJunkToEverySubtitlePack
    let mut vob = Vec::new();
    let mut expected = 0usize;
    for i in 0..80 {
        let is_sub = i % 7 == 3;
        let fill = vec![(i + 1) as u8; 32];
        vob.extend_from_slice(&make_vob_pack(is_sub, 0x20, &fill, (i as u64 + 1) * 90_000));
        if is_sub {
            expected += 1;
        }
        if i % 11 == 5 {
            // Unaligned junk including a false pack start code & partial start code
            vob.extend_from_slice(&[0, 0, 1, 0xBA, 9, 9, 9, 0, 0, 1]);
        }
    }

    assert!(is_mpeg_ps(&vob));
    assert_eq!(detect_container(&vob), Some(ContainerKind::MpegPs));
    let tracks = list_subtitle_tracks(&vob).unwrap();
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0].track_number, 0x20);
    assert_eq!(tracks[0].codec_id, "S_VOBSUB");

    let packs = extract_raw_packs(&vob);
    assert_eq!(packs.len(), expected);
    assert!(packs.iter().all(|p| p.stream_id == 0x20));

    // Parity with OpenFindsSubtitlePackWhoseStartCodeStraddlesTheReadChunk (64 KiB boundary)
    for junk_len in [65533usize, 65534, 65535, 65536, 65538] {
        let mut buf = make_vob_pack(false, 0x20, &[], 0);
        buf.resize(buf.len() + junk_len, 0xAA);
        buf.extend_from_slice(&make_vob_pack(true, 0x21, &[0x00, 0x08, 0x00, 0x04, 0, 0, 0, 0], 90_000));
        let found = extract_raw_packs(&buf);
        assert_eq!(found.len(), 1, "junk_len={junk_len}");
        assert_eq!(found[0].stream_id, 0x21);
    }
}

#[test]
fn mpeg_ps_vob_merged_pack_reassembly_and_fix_pack_times_match_libse() {
    // Build a 16-byte synthetic SPU with STP_DSP at 180 ticks (~2048 ms) split across 2 VOB packs!
    let spu: Vec<u8> = vec![
        0x00, 0x10, // spu_size = 16
        0x00, 0x06, // ctrl_offset = 6
        0xAA, 0xBB, // pixel payload
        // Sequence 0 at offset 6 (delay=0, next=11): STA_DSP (0x01), CMD_END (0xFF)
        0x00, 0x00, 0x00, 0x0B, 0x01,
        // Sequence 1 at offset 11 (delay=180 ticks = 2.048 s, next=11): STP_DSP (0x02)
        0x00, 0xB4, 0x00, 0x0B, 0x02,
    ];
    let mut vob = Vec::new();
    vob.extend_from_slice(&make_vob_pack(true, 0x20, &spu[..8], 90_000)); // 1.0 s
    vob.extend_from_slice(&make_vob_pack(true, 0x20, &spu[8..], 90_000)); // continuation

    let merged = extract_merged_packs(&vob);
    let list = merged.get(&0x20).expect("stream 0x20 present");
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].spu_data, spu);
    assert_eq!(list[0].start, ts_ms(1_000));
    assert!(list[0].end > ts_ms(3_000));

    // Exact parity with VobSubMergedPackTest.cs
    let mut timed = VobMergedPack {
        stream_id: 0x20,
        start: ts_ms(0),
        end: ts_ms(30_000),
        spu_data: vec![0, 8, 0, 4, 0, 0, 0, 0],
        screen_width: None,
        screen_height: None,
    };
    let missing = VobMergedPack {
        stream_id: 0x20,
        start: ts_ms(31_000),
        end: ts_ms(31_000),
        spu_data: vec![0, 8, 0, 4, 0, 0, 0, 0],
        screen_width: None,
        screen_height: None,
    };
    assert_eq!(timed.screen_size(), (720, 480));
    timed.screen_width = Some(720);
    assert_eq!(timed.screen_size(), (720, 480)); // partial ignored
    timed.screen_height = Some(576);
    assert_eq!(timed.screen_size(), (720, 576)); // PAL size honored

    let mut two = vec![timed, missing];
    fix_pack_times(&mut two, true);
    assert_eq!(two[0].end, ts_ms(30_000)); // explicit preserved
    assert_eq!(two[1].end - two[1].start, ts_ms(3_000)); // missing repaired to 3 s

    // Close cues leave at least 1 DVD tick (12 ms)
    let mut close = vec![
        VobMergedPack {
            stream_id: 0x20,
            start: ts_ms(0),
            end: ts_ms(0),
            spu_data: vec![],
            screen_width: None,
            screen_height: None,
        },
        VobMergedPack {
            stream_id: 0x20,
            start: ts_ms(1),
            end: ts_ms(1),
            spu_data: vec![],
            screen_width: None,
            screen_height: None,
        },
    ];
    fix_pack_times(&mut close, true);
    assert_eq!(close[0].end, ts_ms(12));
}

// =========================================================================
// 5. Batch Convert Pipeline + JSON-RPC 2.0 `teletext.*` & `batch.convert`
// =========================================================================

fn make_temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "se_core_{tag}_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn batch_convert_recursive_pipeline_qc_overwrite_and_resilience() {
    let root = make_temp_dir("batch_in");
    let sub_dir = root.join("season1");
    let out_dir = make_temp_dir("batch_out");
    std::fs::create_dir_all(&sub_dir).unwrap();

    // 1. English OCR-dirty SRT
    std::fs::write(
        root.join("ep1.srt"),
        "1\n00:00:01,000 --> 00:00:03,000\nl'm sure teh tirne has corne\n",
    )
    .unwrap();
    // 2. Persian SRT inside nested folder
    std::fs::write(
        sub_dir.join("ep2.srt"),
        "1\n00:00:02,000 --> 00:00:04,000\nمي خواهم كتاب ها را بخوانم?\n",
    )
    .unwrap();
    // 3. Corrupt STL file (valid subtitle extension, invalid binary content -> resilient failure)
    std::fs::write(sub_dir.join("broken.stl"), b"NOT_A_VALID_EBU_STL_HEADER").unwrap();

    let mut opts = BatchOptions {
        target_format: "vtt".into(),
        output_dir: Some(out_dir.clone()),
        recursive: true,
        preserve_tree: true,
        suffix: ".clean".into(),
        overwrite: false,
        dry_run: true,
        pipeline: BatchPipeline {
            persian: Some(PersianOrthographyOptions::standard()),
            ocr_fix_language: Some("auto".into()),
            shift_ms: Some(500),
            qc_profile: Some("netflix-en".into()),
            ..BatchPipeline::default()
        },
        ..BatchOptions::default()
    };

    // Dry run: nothing written on disk, report counts match
    let dry = batch_convert(std::slice::from_ref(&root), &opts).unwrap();
    assert!(dry.dry_run);
    assert_eq!(dry.total, 3);
    assert_eq!(dry.succeeded, 2);
    assert_eq!(dry.failed, 1);
    assert!(!out_dir.join("ep1.clean.vtt").exists());

    // Real run: writes mirrored tree, fixes EN OCR + FA ZWNJ + shifts +500ms, survives broken file
    opts.dry_run = false;
    let rep = batch_convert(std::slice::from_ref(&root), &opts).unwrap();
    assert_eq!(rep.succeeded, 2);
    assert_eq!(rep.failed, 1);

    let ep1_vtt = std::fs::read_to_string(out_dir.join("ep1.clean.vtt")).unwrap();
    assert!(ep1_vtt.contains("00:00:01.500 --> 00:00:03.500"), "got: {ep1_vtt}");
    assert!(ep1_vtt.contains("I'm sure the time has come"), "got: {ep1_vtt}");

    let ep2_vtt = std::fs::read_to_string(out_dir.join("season1").join("ep2.clean.vtt")).unwrap();
    assert!(ep2_vtt.contains("00:00:02.500 --> 00:00:04.500"), "got: {ep2_vtt}");
    assert!(ep2_vtt.contains("می\u{200C}خواهم کتاب\u{200C}ها را بخوانم؟"), "got: {ep2_vtt}");

    // Second run with overwrite=false skips existing outputs
    let rep2 = batch_convert(std::slice::from_ref(&root), &opts).unwrap();
    assert_eq!(rep2.skipped, 2);
    assert!(rep2
        .files
        .iter()
        .any(|f| matches!(f.status, BatchFileStatus::Skipped(_))));

    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&out_dir);
}

#[test]
fn bridge_teletext_and_batch_convert_rpc_end_to_end() {
    let mut host = SessionHost::new();

    // Check capabilities advertised
    let info = host.handle_json(r#"{"jsonrpc":"2.0","id":1,"method":"engine.info"}"#);
    assert!(info.contains("\"dvb_teletext\""));
    assert!(info.contains("\"mpeg_ps_vob\""));
    assert!(info.contains("\"batch_convert\""));

    let work = make_temp_dir("rpc_p6");
    let ts_path = work.join("broadcast.ts");

    let mut sub = Subtitle::new();
    sub.push_cue(ts_ms(1_000), ts_ms(3_000), "Live DVB Teletext!");
    let ttx_pes: Vec<(u64, Vec<u8>)> = encode_teletext_pes_stream(&sub, 888)
        .into_iter()
        .map(|p| (((p.pts.as_micros() as u128 * 90_000) / 1_000_000) as u64, p.payload))
        .collect();
    std::fs::write(&ts_path, build_ts_with_teletext(0x0300, &ttx_pes)).unwrap();

    // teletext.pages & teletext.extract over JSON-RPC 2.0
    let pages_req = format!(
        r#"{{"jsonrpc":"2.0","id":2,"method":"teletext.pages","params":{{"path":{:?}}}}}"#,
        ts_path.to_string_lossy()
    );
    let pages_resp = host.handle_json(&pages_req);
    assert!(pages_resp.contains("\"page\":888"));
    assert!(pages_resp.contains("\"cue_count\":1"));

    let ext_req = format!(
        r#"{{"jsonrpc":"2.0","id":3,"method":"teletext.extract","params":{{"path":{:?},"page":888}}}}"#,
        ts_path.to_string_lossy()
    );
    let ext_resp = host.handle_json(&ext_req);
    assert!(ext_resp.contains("\"doc_id\":1"));
    assert!(ext_resp.contains("\"cue_count\":1"));

    let get_resp = host.handle_json(r#"{"jsonrpc":"2.0","id":4,"method":"doc.get","params":{"doc_id":1}}"#);
    assert!(get_resp.contains("Live DVB Teletext!"));

    // batch.convert over JSON-RPC 2.0
    let in_srt = work.join("sample.srt");
    let out_dir = work.join("converted");
    std::fs::write(&in_srt, "1\n00:00:01,000 --> 00:00:03,000\nheIIo world\n").unwrap();

    let batch_req = format!(
        r#"{{"jsonrpc":"2.0","id":5,"method":"batch.convert","params":{{"inputs":[{:?}],"target_format":"vtt","output_dir":{:?},"ocr_lang":"en","overwrite":true}}}}"#,
        in_srt.to_string_lossy(),
        out_dir.to_string_lossy()
    );
    let batch_resp = host.handle_json(&batch_req);
    assert!(batch_resp.contains("\"succeeded\":1"));
    assert!(batch_resp.contains("\"failed\":0"));
    let out_text = std::fs::read_to_string(out_dir.join("sample.vtt")).unwrap();
    assert!(out_text.contains("hello world"));

    let _ = std::fs::remove_dir_all(&work);
}
