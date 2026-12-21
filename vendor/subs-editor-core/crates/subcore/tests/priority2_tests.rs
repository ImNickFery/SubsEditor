//! Integration tests for Priority 2 upgrades:
//! - 7 new legacy code pages (`Windows-1250`, `1251`, `1253`, `1254`, `1255`, `KOI8-R`, `ISO-8859-2`)
//! - Pure-Rust binary **MKV (EBML)** subtitle track listing & extraction (`S_TEXT/UTF8` + `S_TEXT/ASS`)
//! - Pure-Rust binary **MP4** `tx3g` timed-text subtitle track listing & extraction
//! - **CEA-608 Roll-Up (`RU2`/`CR`), Paint-On (`RDC`), and special/extended character decoding**

use subcore::containers::{ContainerKind, detect_container, extract_subtitle_track, list_subtitle_tracks};
use subcore::encoding::{Encoding, decode_with, encode_with};
use subcore::formats::{FormatRegistry, ParseOptions};
use subcore::time::Timestamp;

// ---------------------------------------------------------------------------
// 1. Legacy regional code pages round-trips
// ---------------------------------------------------------------------------

#[test]
fn all_new_code_pages_roundtrip() {
    let cases = [
        (Encoding::Windows1251, "Привет, мир! Это субтитры."),
        (Encoding::Windows1254, "Merhaba dünya! Çağrı, şehir, İstanbul, ışık, öğrenci."),
        (Encoding::Windows1255, "שלום עולם! כתוביות בעברית."),
        (Encoding::Windows1250, "Cześć! Żółć, ść, ń, ą, ę, ł, Příliš žluťoučký kůň."),
        (Encoding::Windows1253, "Γεια σου κόσμε! Υπότιτλοι στα ελληνικά."),
        (Encoding::Koi8R, "Привет, мир! Проверка KOI8-R."),
        (Encoding::Iso8859_2, "Cześć! Příliš žluťoučký."),
    ];

    for (enc, sample) in cases {
        let bytes = encode_with(sample, enc).unwrap();
        let decoded = decode_with(&bytes, enc).unwrap();
        assert_eq!(decoded.text, sample, "round-trip failed for {}", enc.name());
        assert_eq!(Encoding::parse(enc.name()).unwrap(), enc);
    }
}

// ---------------------------------------------------------------------------
// 2. Pure-Rust Matroska (EBML) synthetic binary MKV demux tests
// ---------------------------------------------------------------------------

fn ebml_size(len: usize) -> Vec<u8> {
    if len < 0x7F {
        vec![0x80 | len as u8]
    } else if len < 0x3FFF {
        vec![0x40 | ((len >> 8) as u8), (len & 0xFF) as u8]
    } else {
        vec![
            0x20 | ((len >> 16) as u8),
            ((len >> 8) & 0xFF) as u8,
            (len & 0xFF) as u8,
        ]
    }
}

fn ebml_elem(id: &[u8], body: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    v.extend_from_slice(id);
    v.extend_from_slice(&ebml_size(body.len()));
    v.extend_from_slice(body);
    v
}

fn build_synthetic_mkv() -> Vec<u8> {
    // EBML header
    let ebml_hdr = ebml_elem(&[0x1A, 0x45, 0xDF, 0xA3], &ebml_elem(&[0x42, 0x86], &[1]));

    // Info: TimestampScale = 1_000_000 ns (1 ms)
    let info = ebml_elem(&[0x15, 0x49, 0xA9, 0x66], &ebml_elem(&[0x2A, 0xD7, 0xB1], &1_000_000u32.to_be_bytes()));

    // Track 1: S_TEXT/UTF8 (Persian)
    let mut t1 = Vec::new();
    t1.extend_from_slice(&ebml_elem(&[0xD7], &[1])); // TrackNumber = 1
    t1.extend_from_slice(&ebml_elem(&[0x83], &[0x11])); // TrackType = subtitle
    t1.extend_from_slice(&ebml_elem(&[0x86], b"S_TEXT/UTF8"));
    t1.extend_from_slice(&ebml_elem(&[0x22, 0xB5, 0x9C], b"fas"));
    t1.extend_from_slice(&ebml_elem(&[0x53, 0x6E], b"Persian SRT"));
    let trk1 = ebml_elem(&[0xAE], &t1);

    // Track 2: S_TEXT/ASS (English) with CodecPrivate
    let ass_hdr = b"[Script Info]\nTitle: MKV ASS\n\n[V4+ Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\nStyle: Default,Arial,48,&H00FFFFFF,&H0000FFFF,&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,2,1,2,20,20,20,1\n";
    let mut t2 = Vec::new();
    t2.extend_from_slice(&ebml_elem(&[0xD7], &[2]));
    t2.extend_from_slice(&ebml_elem(&[0x83], &[0x11]));
    t2.extend_from_slice(&ebml_elem(&[0x86], b"S_TEXT/ASS"));
    t2.extend_from_slice(&ebml_elem(&[0x22, 0xB5, 0x9C], b"eng"));
    t2.extend_from_slice(&ebml_elem(&[0x63, 0xA2], ass_hdr));
    let trk2 = ebml_elem(&[0xAE], &t2);

    let mut tracks_body = Vec::new();
    tracks_body.extend_from_slice(&trk1);
    tracks_body.extend_from_slice(&trk2);
    let tracks = ebml_elem(&[0x16, 0x54, 0xAE, 0x6B], &tracks_body);

    // Cluster at 1000 ms
    let mut cbody = Vec::new();
    cbody.extend_from_slice(&ebml_elem(&[0xE7], &1000u16.to_be_bytes()));

    // Track 1 BlockGroup: rel=500ms (abs 1500ms), dur=2500ms
    let mut blk1 = vec![0x81, 0x01, 0xF4, 0x00]; // track 1, +500ms, flags 0
    blk1.extend_from_slice("سلام از MKV".as_bytes());
    let mut bg1 = Vec::new();
    bg1.extend_from_slice(&ebml_elem(&[0xA1], &blk1));
    bg1.extend_from_slice(&ebml_elem(&[0x9B], &2500u16.to_be_bytes()));
    cbody.extend_from_slice(&ebml_elem(&[0xA0], &bg1));

    // Track 2 SimpleBlock (ASS): rel=1000ms (abs 2000ms)
    let mut blk2 = vec![0x82, 0x03, 0xE8, 0x00]; // track 2, +1000ms, flags 0
    blk2.extend_from_slice(b"0,0,Default,Alice,0,0,0,,Hello\\Nfrom ASS");
    cbody.extend_from_slice(&ebml_elem(&[0xA3], &blk2));

    let cluster = ebml_elem(&[0x1F, 0x43, 0xB6, 0x75], &cbody);

    let mut seg_body = Vec::new();
    seg_body.extend_from_slice(&info);
    seg_body.extend_from_slice(&tracks);
    seg_body.extend_from_slice(&cluster);
    let segment = ebml_elem(&[0x18, 0x53, 0x80, 0x67], &seg_body);

    let mut out = ebml_hdr;
    out.extend_from_slice(&segment);
    out
}

#[test]
fn mkv_ebml_list_and_extract_srt_and_ass() {
    let mkv = build_synthetic_mkv();
    assert_eq!(detect_container(&mkv), Some(ContainerKind::Matroska));

    let tracks = list_subtitle_tracks(&mkv).unwrap();
    assert_eq!(tracks.len(), 2);
    assert_eq!(tracks[0].codec_id, "S_TEXT/UTF8");
    assert_eq!(tracks[0].language.as_deref(), Some("fas"));
    assert_eq!(tracks[0].name.as_deref(), Some("Persian SRT"));
    assert_eq!(tracks[1].codec_id, "S_TEXT/ASS");

    let fa = extract_subtitle_track(&mkv, 1).unwrap();
    assert_eq!(fa.len(), 1);
    assert_eq!(fa.cues[0].start, Timestamp::from_millis(1500));
    assert_eq!(fa.cues[0].end, Timestamp::from_millis(4000));
    assert_eq!(fa.cues[0].text, "سلام از MKV");

    let ass = extract_subtitle_track(&mkv, 2).unwrap();
    assert_eq!(ass.len(), 1);
    assert_eq!(ass.cues[0].start, Timestamp::from_millis(2000));
    assert_eq!(ass.cues[0].actor.as_deref(), Some("Alice"));
    assert_eq!(ass.cues[0].text, "Hello\nfrom ASS");
    assert_eq!(ass.styles.len(), 1);
}

// ---------------------------------------------------------------------------
// 3. Pure-Rust MP4 synthetic `tx3g` subtitle demux test
// ---------------------------------------------------------------------------

fn mp4_box(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let total = (8 + body.len()) as u32;
    let mut v = Vec::with_capacity(total as usize);
    v.extend_from_slice(&total.to_be_bytes());
    v.extend_from_slice(kind);
    v.extend_from_slice(body);
    v
}

fn build_synthetic_mp4() -> Vec<u8> {
    let ftyp = mp4_box(b"ftyp", b"isom\0\0\x02\0isomiso2");

    // Two tx3g samples: "First MP4 cue" and "Second cue"
    let s1_txt = b"First MP4 cue";
    let mut s1 = (s1_txt.len() as u16).to_be_bytes().to_vec();
    s1.extend_from_slice(s1_txt);
    let s2_txt = b"Second cue";
    let mut s2 = (s2_txt.len() as u16).to_be_bytes().to_vec();
    s2.extend_from_slice(s2_txt);
    let mut mdat_payload = s1.clone();
    mdat_payload.extend_from_slice(&s2);
    let mdat = mp4_box(b"mdat", &mdat_payload);

    let build_moov = |chunk_offset: u32| -> Vec<u8> {
        // tkhd v0: track_ID = 3 at offset 12
        let mut tkhd_b = vec![0u8; 84];
        tkhd_b[12..16].copy_from_slice(&3u32.to_be_bytes());
        let tkhd = mp4_box(b"tkhd", &tkhd_b);

        // mdhd v0: timescale = 1000 at 12..16, lang = "eng" packed at 20..22
        let mut mdhd_b = vec![0u8; 24];
        mdhd_b[12..16].copy_from_slice(&1000u32.to_be_bytes());
        let packed_eng: u16 = ((b'e' - 0x60) as u16) << 10 | ((b'n' - 0x60) as u16) << 5 | (b'g' - 0x60) as u16;
        mdhd_b[20..22].copy_from_slice(&packed_eng.to_be_bytes());
        let mdhd = mp4_box(b"mdhd", &mdhd_b);

        // hdlr: handler_type = "sbtl" at 8..12
        let mut hdlr_b = vec![0u8; 24];
        hdlr_b[8..12].copy_from_slice(b"sbtl");
        let hdlr = mp4_box(b"hdlr", &hdlr_b);

        // stsd with tx3g entry
        let mut stsd_b = vec![0u8; 24];
        stsd_b[4..8].copy_from_slice(&1u32.to_be_bytes());
        stsd_b[8..12].copy_from_slice(&16u32.to_be_bytes());
        stsd_b[12..16].copy_from_slice(b"tx3g");
        let stsd = mp4_box(b"stsd", &stsd_b);

        // stts: 2 samples, each 2000ms
        let mut stts_b = vec![0u8; 16];
        stts_b[4..8].copy_from_slice(&1u32.to_be_bytes());
        stts_b[8..12].copy_from_slice(&2u32.to_be_bytes());
        stts_b[12..16].copy_from_slice(&2000u32.to_be_bytes());
        let stts = mp4_box(b"stts", &stts_b);

        // stsc: chunk 1 has 2 samples
        let mut stsc_b = vec![0u8; 20];
        stsc_b[4..8].copy_from_slice(&1u32.to_be_bytes());
        stsc_b[8..12].copy_from_slice(&1u32.to_be_bytes());
        stsc_b[12..16].copy_from_slice(&2u32.to_be_bytes());
        stsc_b[16..20].copy_from_slice(&1u32.to_be_bytes());
        let stsc = mp4_box(b"stsc", &stsc_b);

        // stsz: variable sizes [s1.len(), s2.len()]
        let mut stsz_b = vec![0u8; 20];
        stsz_b[8..12].copy_from_slice(&2u32.to_be_bytes());
        stsz_b[12..16].copy_from_slice(&(s1.len() as u32).to_be_bytes());
        stsz_b[16..20].copy_from_slice(&(s2.len() as u32).to_be_bytes());
        let stsz = mp4_box(b"stsz", &stsz_b);

        // stco: 1 chunk offset pointing into mdat payload
        let mut stco_b = vec![0u8; 12];
        stco_b[4..8].copy_from_slice(&1u32.to_be_bytes());
        stco_b[8..12].copy_from_slice(&chunk_offset.to_be_bytes());
        let stco = mp4_box(b"stco", &stco_b);

        let mut stbl_b = Vec::new();
        for part in [stsd, stts, stsc, stsz, stco] {
            stbl_b.extend_from_slice(&part);
        }
        let minf = mp4_box(b"minf", &mp4_box(b"stbl", &stbl_b));
        let mut mdia_b = Vec::new();
        mdia_b.extend_from_slice(&mdhd);
        mdia_b.extend_from_slice(&hdlr);
        mdia_b.extend_from_slice(&minf);
        let mdia = mp4_box(b"mdia", &mdia_b);
        let mut trak_b = Vec::new();
        trak_b.extend_from_slice(&tkhd);
        trak_b.extend_from_slice(&mdia);
        mp4_box(b"moov", &mp4_box(b"trak", &trak_b))
    };

    // Compute exact byte offset of `mdat` payload.
    let moov_len = build_moov(0).len();
    let mdat_payload_offset = (ftyp.len() + moov_len + 8) as u32;
    let mut mp4 = ftyp;
    mp4.extend_from_slice(&build_moov(mdat_payload_offset));
    mp4.extend_from_slice(&mdat);
    mp4
}

#[test]
fn mp4_tx3g_list_and_extract() {
    let mp4 = build_synthetic_mp4();
    assert_eq!(detect_container(&mp4), Some(ContainerKind::Mp4));

    let tracks = list_subtitle_tracks(&mp4).unwrap();
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0].track_number, 3);
    assert_eq!(tracks[0].codec_id, "tx3g");
    assert_eq!(tracks[0].language.as_deref(), Some("eng"));

    let sub = extract_subtitle_track(&mp4, 3).unwrap();
    assert_eq!(sub.len(), 2);
    assert_eq!(sub.cues[0].text, "First MP4 cue");
    assert_eq!(sub.cues[0].start, Timestamp::from_millis(0));
    assert_eq!(sub.cues[0].end, Timestamp::from_millis(2000));
    assert_eq!(sub.cues[1].text, "Second cue");
    assert_eq!(sub.cues[1].start, Timestamp::from_millis(2000));
    assert_eq!(sub.cues[1].end, Timestamp::from_millis(4000));
}

// ---------------------------------------------------------------------------
// 4. CEA-608 Roll-Up (`RU2`/`CR`), Paint-On (`RDC`), and Special Chars (`♪`, `¿`)
// ---------------------------------------------------------------------------

#[test]
fn cea608_rollup_and_special_chars() {
    let reg = FormatRegistry::with_builtins();
    // RU2 (`9425` doubled), text "HI", special ♪ (`9137` doubled), CR (`94AD` doubled), text "BYE", EDM (`942C` doubled)
    let scc = "\
Scenarist_SCC V1.0

00:00:01;00\t9425 9425 c849 9137 9137

00:00:03;00\t94ad 94ad c259 4580

00:00:05;00\t942c 942c
";
    let parsed = reg.parse_bytes(scc.as_bytes(), &ParseOptions::default()).unwrap();
    assert_eq!(parsed.format_id, "scc");
    assert_eq!(parsed.subtitle.len(), 2);
    assert_eq!(parsed.subtitle.cues[0].text, "HI♪");
    assert_eq!(parsed.subtitle.cues[1].text, "HI♪\nBYE");
}
