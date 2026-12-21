//! Tests for Part A (Broadcast & Video Containers) and Part B (Additional Subtitle Formats).

use subcore::cea708::{Cea708Packet, decode_cea708, decode_cea708_dtvcc, extract_service_blocks};
use subcore::containers::chapters::{
    Chapter, chapters_to_subtitle, format_ogm_chapters, format_youtube_chapters, parse_chapters,
};
use subcore::containers::ts::{detect_ts_stride, extract_pes_packets, is_ts, list_tracks};
use subcore::containers::{ContainerKind, detect_container, list_subtitle_tracks};
use subcore::formats::vtt::{
    apply_timestamp_map, merge_identical_vtt_cues, parse_timestamp_map,
};
use subcore::formats::{FormatRegistry, ParseOptions, SaveOptions};
use subcore::model::{Cue, Subtitle};
use subcore::time::{FrameRate, Timestamp};

#[test]
fn cea708_service_extraction_and_window_decoding() {
    // Build a service-1 block:
    // DF0 (visible=1 -> flag 0x20), SPA italic+underline (0xC0), "Hi", CR, SPA reset (0x00), 0x7F (♪), HDW bit 0
    let mut svc1 = vec![
        0x98, 0x20, 0x00, 0x00, 0x00, 0x00, 0x00, // DF0 visible
        0x90, 0x00, 0xC0, // SPA italic + underline
        b'H', b'i',
        0x0D, // CR (closes </u></i> and pushes line)
        0x90, 0x00, 0x00, // SPA normal
        0x7F, // musical note ♪
    ];
    let svc2 = vec![b'X', b'Y']; // ignored service 2

    // Wrap in DTVCC packet header: size_code = (1 + (2+svc1.len()) + (1+svc2.len())) rounded up to even
    let mut dtvcc = vec![0u8]; // header placeholder
    dtvcc.push((1 << 5) | (svc1.len() as u8));
    dtvcc.append(&mut svc1);
    dtvcc.push((2 << 5) | (svc2.len() as u8));
    dtvcc.extend_from_slice(&svc2);
    if dtvcc.len() % 2 == 1 {
        dtvcc.push(0x00);
    }
    dtvcc[0] = (dtvcc.len() / 2) as u8;

    let extracted = extract_service_blocks(&dtvcc, 1);
    assert!(extracted.starts_with(&[0x98, 0x20]));
    assert!(!extracted.contains(&b'X'));

    let mut p2_dtvcc = vec![0x02, (1 << 5) | 2, 0x8A, 0x01];
    p2_dtvcc.resize(4, 0);
    let pkts_framed = vec![
        Cea708Packet {
            pts: Timestamp::from_millis(1000),
            data: dtvcc,
        },
        Cea708Packet {
            pts: Timestamp::from_millis(3500),
            data: p2_dtvcc,
        },
    ];

    let sub = decode_cea708_dtvcc(&pkts_framed, 1);
    assert_eq!(sub.cues.len(), 1);
    assert_eq!(sub.cues[0].start, Timestamp::from_millis(1000));
    assert_eq!(sub.cues[0].end, Timestamp::from_millis(3500));
    assert_eq!(sub.cues[0].text, "<i><u>Hi</u></i>\n♪");

    // Raw service-block API works identically
    let raw_sub = decode_cea708(&[
        Cea708Packet {
            pts: Timestamp::from_millis(500),
            data: extracted,
        },
        Cea708Packet {
            pts: Timestamp::from_millis(2000),
            data: vec![0x8A, 0x01],
        },
    ]);
    assert_eq!(raw_sub.cues.len(), 1);
    assert_eq!(raw_sub.cues[0].text, "<i><u>Hi</u></i>\n♪");
}

fn make_ts_packet(pid: u16, pusi: bool, cc: u8, payload: &[u8]) -> [u8; 188] {
    let mut pkt = [0xFFu8; 188];
    pkt[0] = 0x47;
    pkt[1] = (if pusi { 0x40 } else { 0x00 }) | ((pid >> 8) as u8 & 0x1F);
    pkt[2] = pid as u8;
    pkt[3] = 0x10 | (cc & 0x0F); // payload only
    let n = payload.len().min(184);
    pkt[4..4 + n].copy_from_slice(&payload[..n]);
    pkt
}

fn encode_pts_bytes(pts_90k: u64) -> [u8; 5] {
    let b0 = 0x21 | ((((pts_90k >> 30) & 0x07) as u8) << 1);
    let b1 = ((pts_90k >> 22) & 0xFF) as u8;
    let b2 = 0x01 | ((((pts_90k >> 15) & 0x7F) as u8) << 1);
    let b3 = ((pts_90k >> 7) & 0xFF) as u8;
    let b4 = 0x01 | (((pts_90k & 0x7F) as u8) << 1);
    [b0, b1, b2, b3, b4]
}

fn build_synthetic_ts(m2ts: bool) -> Vec<u8> {
    let pmt_pid: u16 = 0x0100;
    let sub_pid: u16 = 0x0200;

    // PAT section (table_id 0x00)
    let mut pat = vec![
        0x00, // pointer field
        0x00, // table_id
        0xB0, 0x0D, // section_length = 13 (5 hdr + 4 entry + 4 crc)
        0x00, 0x01, // transport_stream_id
        0xC1, 0x00, 0x00, // version/cur, section, last_section
        0x00, 0x01, // program_number = 1
        0xE0 | ((pmt_pid >> 8) as u8), pmt_pid as u8,
        0x00, 0x00, 0x00, 0x00, // dummy CRC
    ];
    let pat_pkt = make_ts_packet(0x0000, true, 0, &pat);
    pat.clear();

    // PMT section (table_id 0x02) with DVB Subtitle descriptor (0x59, lang "eng")
    let desc = [0x59u8, 0x08, b'e', b'n', b'g', 0x10, 0x00, 0x01, 0x00, 0x02];
    let es_info_len = desc.len() as u16;
    let section_len = (9 + 5 + desc.len() + 4) as u16;
    let mut pmt = vec![
        0x00, // pointer field
        0x02, // table_id
        0xB0 | ((section_len >> 8) as u8), section_len as u8,
        0x00, 0x01, // program_number
        0xC1, 0x00, 0x00,
        0xE1, 0x00, // PCR PID
        0xF0, 0x00, // program_info_length = 0
        0x06, // stream_type = private PES
        0xE0 | ((sub_pid >> 8) as u8), sub_pid as u8,
        0xF0 | ((es_info_len >> 8) as u8), es_info_len as u8,
    ];
    pmt.extend_from_slice(&desc);
    pmt.extend_from_slice(&[0x00, 0x00, 0x00, 0x00]); // dummy CRC
    let pmt_pkt = make_ts_packet(pmt_pid, true, 0, &pmt);

    // PES packet for sub_pid with PTS = 90_000 * 5 = 5.0 seconds
    let sub_payload = [0x20u8, 0x00, 0x0F, 0xAA, 0xBB, 0xFF];
    let pts_bytes = encode_pts_bytes(450_000);
    let mut pes = vec![
        0x00, 0x00, 0x01, // start code
        0xBD, // private_stream_1
        0x00, (3 + 5 + sub_payload.len()) as u8,
        0x80, 0x80, 0x05, // flags + PTS present + hdr_data_len
    ];
    pes.extend_from_slice(&pts_bytes);
    pes.extend_from_slice(&sub_payload);
    let sub_pkt = make_ts_packet(sub_pid, true, 0, &pes);

    // Second PUSI packet to flush first PES
    let mut pes2 = vec![0x00, 0x00, 0x01, 0xBD, 0x00, 0x09, 0x80, 0x80, 0x05];
    pes2.extend_from_slice(&encode_pts_bytes(900_000));
    pes2.push(0xCC);
    let sub_pkt2 = make_ts_packet(sub_pid, true, 1, &pes2);

    let mut out = Vec::new();
    for p in [pat_pkt, pmt_pkt, sub_pkt, sub_pkt2] {
        if m2ts {
            out.extend_from_slice(&[0x00, 0x00, 0x00, 0x01]); // 4-byte BDAV timestamp
        }
        out.extend_from_slice(&p);
    }
    out
}

#[test]
fn mpeg_ts_and_m2ts_demux_pat_pmt_pes_and_pts() {
    for m2ts in [false, true] {
        let data = build_synthetic_ts(m2ts);
        assert!(is_ts(&data));
        assert_eq!(detect_container(&data), Some(ContainerKind::TransportStream));
        let expected_stride = if m2ts { (192, 4) } else { (188, 0) };
        assert_eq!(detect_ts_stride(&data), Some(expected_stride));

        let tracks = list_tracks(&data).unwrap();
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].track_number, 0x0200);
        assert_eq!(tracks[0].language.as_deref(), Some("eng"));
        assert!(!tracks[0].is_text);

        // Via unified container API
        let unified = list_subtitle_tracks(&data).unwrap();
        assert_eq!(unified, tracks);

        let pkts = extract_pes_packets(&data, 0x0200).unwrap();
        assert_eq!(pkts.len(), 2);
        assert_eq!(pkts[0].pts, Some(Timestamp::from_millis(5000)));
        assert_eq!(pkts[0].payload, vec![0x20, 0x00, 0x0F, 0xAA, 0xBB, 0xFF]);
        assert_eq!(pkts[1].pts, Some(Timestamp::from_millis(10_000)));
        assert_eq!(pkts[1].payload, vec![0xCC]);
    }
}

#[test]
fn chapters_ogm_mkv_xml_and_youtube_roundtrip() {
    let sample = vec![
        Chapter {
            start: Timestamp::ZERO,
            title: "Intro".into(),
        },
        Chapter {
            start: Timestamp::from_millis(95_000),
            title: "Main Topic".into(),
        },
        Chapter {
            start: Timestamp::from_millis(3_665_000),
            title: "Conclusion".into(),
        },
    ];

    let ogm = format_ogm_chapters(&sample);
    assert_eq!(parse_chapters(&ogm), sample);

    let yt = format_youtube_chapters(&sample);
    assert_eq!(parse_chapters(&yt), sample);

    let mkv_xml = r#"<Chapters><EditionEntry>
      <ChapterAtom>
        <ChapterTimeStart>00:00:00.000000000</ChapterTimeStart>
        <ChapterDisplay><ChapterString>Opening</ChapterString></ChapterDisplay>
      </ChapterAtom>
      <ChapterAtom>
        <ChapterTimeStart>00:02:15.500000000</ChapterTimeStart>
        <ChapterDisplay><ChapterString>Scene Two</ChapterString></ChapterDisplay>
      </ChapterAtom>
    </EditionEntry></Chapters>"#;
    let parsed_xml = parse_chapters(mkv_xml);
    assert_eq!(parsed_xml.len(), 2);
    assert_eq!(parsed_xml[0].title, "Opening");
    assert_eq!(parsed_xml[1].start, Timestamp::from_millis(135_500));

    let sub = chapters_to_subtitle(&sample);
    assert_eq!(sub.cues.len(), 3);
    assert_eq!(sub.cues[0].end, Timestamp::from_millis(95_000));
    assert_eq!(sub.cues[2].end, Timestamp::from_millis(3_670_000));
}

fn sample_sub(fps: FrameRate) -> Subtitle {
    let mut sub = Subtitle::new();
    sub.frame_rate = Some(fps);
    sub.metadata.insert("title".into(), "PartAB Test".into());
    sub.metadata.insert("language".into(), "eng".into());
    sub.cues.push(Cue::new(
        1,
        Timestamp::from_millis(1000),
        Timestamp::from_millis(3000),
        "Hello <i>world</i>\nLine two",
    ));
    sub.cues.push(Cue::new(
        2,
        Timestamp::from_millis(4000),
        Timestamp::from_millis(6000),
        "Second & final",
    ));
    sub
}

#[test]
fn pac_and_cavena890_binary_roundtrip() {
    let reg = FormatRegistry::with_builtins();
    let fps = FrameRate::FPS_25;
    let orig = sample_sub(fps);
    let save_opts = SaveOptions {
        frame_rate: Some(fps),
        ..Default::default()
    };

    for fmt_id in ["pac", "cavena890"] {
        let bytes = reg.save_bytes(&orig, fmt_id, &save_opts).unwrap();
        let report = reg
            .parse_bytes(
                &bytes,
                &ParseOptions {
                    frame_rate: Some(fps),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(report.format_id, fmt_id, "auto-detect failed for {fmt_id}");
        assert_eq!(report.subtitle.cues.len(), 2);
        assert_eq!(report.subtitle.cues[0].text, "Hello <i>world</i>\nLine two");
        assert_eq!(report.subtitle.cues[0].start, Timestamp::from_millis(1000));
        assert_eq!(report.subtitle.cues[0].end, Timestamp::from_millis(3000));
        assert_eq!(report.subtitle.cues[1].text, "Second & final");
    }
}

#[test]
fn dcinema_and_part_b_formats_roundtrip() {
    let reg = FormatRegistry::with_builtins();
    let fps = FrameRate::FPS_24;
    let orig = sample_sub(fps);
    let save_opts = SaveOptions {
        frame_rate: Some(fps),
        ..Default::default()
    };

    // D-Cinema SMPTE XML (including XML escaping of `&` and italics)
    let dc_bytes = reg.save_bytes(&orig, "dcinema", &save_opts).unwrap();
    let dc_rep = reg.parse_bytes(&dc_bytes, &ParseOptions::default()).unwrap();
    assert_eq!(dc_rep.format_id, "dcinema");
    assert_eq!(dc_rep.subtitle.cues.len(), 2);
    assert_eq!(dc_rep.subtitle.cues[0].text, "Hello <i>world</i>\nLine two");
    assert_eq!(dc_rep.subtitle.cues[1].text, "Second & final");

    // Blu-ray BDN XML
    let mut bdn_sub = Subtitle::new();
    bdn_sub.frame_rate = Some(FrameRate::FPS_25);
    let mut c1 = Cue::new(
        1,
        Timestamp::from_millis(1000),
        Timestamp::from_millis(3000),
        "sub_0001.png",
    );
    c1.extra.insert("bdn_width".into(), "420".into());
    c1.extra.insert("bdn_height".into(), "80".into());
    c1.extra.insert("bdn_x".into(), "750".into());
    c1.extra.insert("bdn_y".into(), "920".into());
    c1.extra.insert("bdn_forced".into(), "True".into());
    bdn_sub.cues.push(c1);

    let bdn_bytes = reg
        .save_bytes(
            &bdn_sub,
            "bdn-xml",
            &SaveOptions {
                frame_rate: Some(FrameRate::FPS_25),
                ..Default::default()
            },
        )
        .unwrap();
    let bdn_rep = reg.parse_bytes(&bdn_bytes, &ParseOptions::default()).unwrap();
    assert_eq!(bdn_rep.format_id, "bdn-xml");
    assert_eq!(bdn_rep.subtitle.cues.len(), 1);
    assert_eq!(bdn_rep.subtitle.cues[0].text, "sub_0001.png");
    assert_eq!(
        bdn_rep.subtitle.cues[0].extra.get("bdn_width").map(String::as_str),
        Some("420")
    );
    assert_eq!(
        bdn_rep.subtitle.cues[0].extra.get("bdn_forced").map(String::as_str),
        Some("True")
    );

    // F4 Text
    let f4_bytes = reg.save_bytes(&orig, "f4", &SaveOptions::default()).unwrap();
    let f4_rep = reg.parse_bytes(&f4_bytes, &ParseOptions::default()).unwrap();
    assert_eq!(f4_rep.format_id, "f4");
    assert_eq!(f4_rep.subtitle.cues.len(), 2);
    assert_eq!(f4_rep.subtitle.cues[0].end, Timestamp::from_millis(3000));
    assert_eq!(f4_rep.subtitle.cues[1].end, Timestamp::from_millis(6000));

    // YouTube Transcript Markdown (both `**m:ss**` roundtrip and `- [mm:ss]` parse)
    let md_bytes = reg
        .save_bytes(&orig, "youtube-markdown", &SaveOptions::default())
        .unwrap();
    let md_rep = reg.parse_bytes(&md_bytes, &ParseOptions::default()).unwrap();
    assert_eq!(md_rep.format_id, "youtube-markdown");
    assert_eq!(md_rep.subtitle.cues.len(), 2);
    assert_eq!(md_rep.subtitle.cues[0].start, Timestamp::from_millis(1000));
    let md_bullet = "- [00:05] First part\n- [01:12] Second part\n";
    let md_bullet_rep = reg
        .parse_bytes(md_bullet.as_bytes(), &ParseOptions::default())
        .unwrap();
    assert_eq!(md_bullet_rep.format_id, "youtube-markdown");
    assert_eq!(md_bullet_rep.subtitle.cues[1].start, Timestamp::from_millis(72_000));

    // Wistia JSON
    let wis_bytes = reg
        .save_bytes(&orig, "wistia-json", &SaveOptions::default())
        .unwrap();
    let wis_rep = reg.parse_bytes(&wis_bytes, &ParseOptions::default()).unwrap();
    assert_eq!(wis_rep.format_id, "wistia-json");
    assert_eq!(wis_rep.subtitle.cues.len(), 2);
    assert_eq!(wis_rep.subtitle.cues[0].text, "Hello <i>world</i>\nLine two");
    assert_eq!(wis_rep.subtitle.metadata.get("language").map(String::as_str), Some("eng"));

    // Apple DVD Studio Pro text `.stl` (must NOT collide with binary EBU STL)
    let dsp_bytes = reg
        .save_bytes(
            &orig,
            "dvd-studio-pro",
            &SaveOptions {
                frame_rate: Some(FrameRate::FPS_25),
                ..Default::default()
            },
        )
        .unwrap();
    let dsp_rep = reg
        .parse_bytes(
            &dsp_bytes,
            &ParseOptions {
                frame_rate: Some(FrameRate::FPS_25),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(dsp_rep.format_id, "dvd-studio-pro");
    assert_eq!(dsp_rep.subtitle.cues.len(), 2);
    assert_eq!(dsp_rep.subtitle.cues[0].text, "Hello <i>world</i>\nLine two");
    assert_eq!(dsp_rep.subtitle.cues[1].text, "Second & final");
}

#[test]
fn webvtt_timestamp_map_and_identical_cue_merging() {
    let reg = FormatRegistry::with_builtins();

    // Concatenated HLS WebVTT segments with X-TIMESTAMP-MAP and duplicate cue
    let hls_vtt = "WEBVTT\n\
X-TIMESTAMP-MAP=MPEGTS:900000,LOCAL:00:00:00.000\n\n\
STYLE\n::cue(.s) { color:#ebebeb }\n\n\
14\n00:00:01.000 --> 00:00:03.000 region:top\nHello\n\n\
15\n00:00:01.000 --> 00:00:03.000 region:bottom\nOther region\n\n\
WEBVTT\nX-TIMESTAMP-MAP=MPEGTS:900000,LOCAL:00:00:00.000\n\n\
14\n00:00:01.000 --> 00:00:03.000 region:top\nHello\n\n\
16\n00:00:05.000 --> 00:00:08.000 position:36%,start line:79%\nLeft half\n\n\
17\n00:00:05.000 --> 00:00:08.000 position:60%,start line:84%\nRight half\n";

    let mut rep = reg
        .parse_bytes(hls_vtt.as_bytes(), &ParseOptions::default())
        .unwrap();
    assert_eq!(rep.format_id, "vtt");
    // Default keeps cues separate (does not auto-merge)
    assert_eq!(rep.subtitle.cues.len(), 5);

    let map = parse_timestamp_map(rep.subtitle.metadata.get("x-timestamp-map").unwrap()).unwrap();
    assert_eq!(map.mpegts, 900_000);
    assert_eq!(map.offset(), Timestamp::from_millis(10_000));

    // Merge identical timecodes: drops exact duplicate, respects regions, merges near-identical line%
    merge_identical_vtt_cues(&mut rep.subtitle);
    assert_eq!(rep.subtitle.cues.len(), 3);
    assert_eq!(rep.subtitle.cues[0].text, "Hello");
    assert_eq!(rep.subtitle.cues[1].text, "Other region");
    assert_eq!(rep.subtitle.cues[2].text, "Left half\nRight half");

    // Apply X-TIMESTAMP-MAP shift (+10s)
    let applied = apply_timestamp_map(&mut rep.subtitle);
    assert_eq!(applied, Some(Timestamp::from_millis(10_000)));
    assert_eq!(rep.subtitle.cues[0].start, Timestamp::from_millis(11_000));

    // Ensure saved VTT retains X-TIMESTAMP-MAP header
    let saved = String::from_utf8(
        reg.save_bytes(&rep.subtitle, "vtt", &SaveOptions::default())
            .unwrap(),
    )
    .unwrap();
    assert!(saved.contains("X-TIMESTAMP-MAP=MPEGTS:900000,LOCAL:00:00:00.000"));
}
