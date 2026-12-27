//! Regression tests for every bug discovered and fixed in the v0.1.1 core audit.

use subcore::bridge::handle_stateless_json;
use subcore::cea708::{Cea708Packet, decode_cea708};
use subcore::encoding::{Encoding, encode_with};
use subcore::formats::{FormatRegistry, ParseOptions, SaveOptions};
use subcore::model::{Cue, Subtitle};
use subcore::ops::merge_cues;
use subcore::richtext::RichText;
use subcore::rtl::normalize_persian;
use subcore::search::{SearchOptions, find_all};
use subcore::time::{FrameRate, Timestamp};

#[test]
fn audit_v011_no_panics_on_malformed_json_surrogates_and_overflows() {
    // 1. Bridge JSON parser must not panic on malformed surrogate pair (`\uD800\u0041`)
    let resp = handle_stateless_json(r#"{"jsonrpc":"2.0","id":1,"method":"\uD800\u0041"}"#);
    assert!(resp.contains("\"error\""));

    // 2. Wistia JSON parser must not panic on malformed surrogate pair
    let reg = FormatRegistry::with_builtins();
    let bad_wistia = r#"{"captions":{"language":"en","lines":[{"start":0.0,"end":1.0,"text":["\uD800\u0041"]}]}}"#;
    let rep = reg
        .parse_bytes(
            bad_wistia.as_bytes(),
            &ParseOptions {
                format: Some("wistia-json".into()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(rep.subtitle.cues.len(), 1);
    assert!(rep.subtitle.cues[0].text.contains('\u{FFFD}'));

    // 3. Timestamp rounding near i64::MAX / i64::MIN must not overflow
    let max_ts = Timestamp::from_micros(i64::MAX);
    let min_ts = Timestamp::from_micros(i64::MIN);
    assert!(max_ts.as_millis_rounded() > 0);
    assert!(min_ts.as_millis_rounded() < 0);
    assert!(max_ts.as_centis_rounded() > 0);
    assert!(min_ts.as_decis_rounded() < 0);

    // 4. Huge SMPTE fields & huge FrameRate drop-frame check must not panic
    assert!(Timestamp::parse_smpte("99999999999999999:00:00:00", FrameRate::FPS_29_97_DF).is_err());
    let huge_fps = FrameRate::new(u64::MAX / 2, 1, true).unwrap();
    assert!(!huge_fps.is_drop_frame());

    // 5. merge_cues with usize::MAX must return Err, not overflow
    let mut sub = Subtitle::new();
    sub.cues
        .push(Cue::new(1, Timestamp::ZERO, Timestamp::from_millis(1000), "a"));
    assert!(merge_cues(&mut sub, usize::MAX, false).is_err());

    // 6. YouTube Markdown negative or overflowing timestamps rejected cleanly
    let bad_yt = "**-1:-5** bad\n**99999999999999999:00** huge\n";
    let yt_rep = reg
        .parse_bytes(
            bad_yt.as_bytes(),
            &ParseOptions {
                format: Some("youtube-markdown".into()),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(yt_rep.subtitle.cues.is_empty());
}

#[test]
fn audit_v011_encoding_rtl_richtext_and_search_fixes() {
    // 1. Persian 'ی' must only map to 0xED in Windows-1256, NOT Windows-1252 / Windows-1251
    let w1252 = encode_with("ی", Encoding::Windows1252).unwrap();
    assert_eq!(w1252, vec![b'?']);
    let w1256 = encode_with("ی", Encoding::Windows1256).unwrap();
    assert_eq!(w1256, vec![0xED]);

    // 2. normalize_persian with digit conversion must NOT corrupt HTML or ASS tags
    let tagged = r#"{\an8}<font size="18">سلام 123</font>"#;
    let norm = normalize_persian(tagged, true);
    assert!(norm.starts_with(r#"{\an8}<font size="18">"#), "got: {norm}");
    assert!(norm.contains("۱۲۳"), "got: {norm}");

    // 3. RichText::to_srt_html preserves face & size alongside color, and \clip/\fscx don't wipe style
    let rt = RichText::parse(r#"{\c&H0000FF&\fnArial\fs24\clip(0,0,100,100)\fscx120}Hello"#);
    let html = rt.to_srt_html();
    assert!(html.contains("color=\"#FF0000\""), "got: {html}");
    assert!(html.contains("face=\"Arial\""), "got: {html}");
    assert!(html.contains("size=\"24\""), "got: {html}");

    // 4. Unclosed `<` in cue text must not hide the rest of the line from search
    let mut sub = Subtitle::new();
    sub.cues.push(Cue::new(
        1,
        Timestamp::ZERO,
        Timestamp::from_millis(2000),
        "x < y and target word",
    ));
    let hits = find_all(&sub, "target", &SearchOptions::default());
    assert_eq!(hits.len(), 1);
}

#[test]
fn audit_v011_formats_cea708_and_containers_fixes() {
    let reg = FormatRegistry::with_builtins();

    // 1. Whisper JSON `\uXXXX` escapes (e.g. Persian "سلام")
    let whisper = r#"{"segments":[{"start":0.0,"end":2.0,"text":"\u0633\u0644\u0627\u0645 \uD83D\uDE00"}]}"#;
    let wrep = reg.parse_bytes(whisper.as_bytes(), &ParseOptions::default()).unwrap();
    assert_eq!(wrep.format_id, "whisper-json");
    assert_eq!(wrep.subtitle.cues[0].text, "سلام 😀");

    // 2. WebVTT blank separator lines containing spaces/tabs
    let vtt = "WEBVTT\n   \n00:00:01.000 --> 00:00:03.000\nFirst\n\t\n00:00:04.000 --> 00:00:06.000\nSecond\n";
    let vrep = reg.parse_bytes(vtt.as_bytes(), &ParseOptions::default()).unwrap();
    assert_eq!(vrep.subtitle.cues.len(), 2);
    assert_eq!(vrep.subtitle.cues[0].text, "First");
    assert_eq!(vrep.subtitle.cues[1].text, "Second");

    // 3. Headerless SubViewer 2.0 (2-digit centiseconds) must NOT be stolen by SBV, and metadata parses
    let subviewer = "[TITLE]My Film\n[DELAY]0\n00:00:01.00,00:00:03.00\nLine 1[br]Line 2\n";
    let sv_rep = reg.parse_bytes(subviewer.as_bytes(), &ParseOptions::default()).unwrap();
    assert_eq!(sv_rep.format_id, "subviewer");
    assert_eq!(sv_rep.subtitle.metadata.get("TITLE").map(String::as_str), Some("My Film"));
    assert_eq!(sv_rep.subtitle.cues[0].text, "Line 1\nLine 2");

    // 4. Cavena 890 preserves header FPS (30fps) on reload without explicit fps_opt
    let mut c_sub = Subtitle::new();
    c_sub.frame_rate = Some(FrameRate::FPS_30);
    c_sub.cues.push(Cue::new(
        1,
        Timestamp::from_millis(1000),
        Timestamp::from_millis(3000),
        "Thirty fps",
    ));
    let c_bytes = reg
        .save_bytes(
            &c_sub,
            "cavena890",
            &SaveOptions {
                frame_rate: Some(FrameRate::FPS_30),
                ..Default::default()
            },
        )
        .unwrap();
    let c_rep = reg.parse_bytes(&c_bytes, &ParseOptions::default()).unwrap();
    assert_eq!(c_rep.subtitle.cues[0].start, Timestamp::from_millis(1000));
    assert_eq!(c_rep.subtitle.cues[0].end, Timestamp::from_millis(3000));

    // 5. CEA-708 FF (`0x0C`) on a visible window must NOT drop subsequent captions
    let cea_sub = decode_cea708(&[
        Cea708Packet {
            pts: Timestamp::from_millis(1000),
            data: vec![0x98, 0x20, 0, 0, 0, 0, 0, b'O', b'n', b'e'],
        },
        Cea708Packet {
            pts: Timestamp::from_millis(2500),
            data: vec![0x0C, b'T', b'w', b'o'],
        },
        Cea708Packet {
            pts: Timestamp::from_millis(4000),
            data: vec![0x8A, 0x01],
        },
    ]);
    assert_eq!(cea_sub.cues.len(), 2);
    assert_eq!(cea_sub.cues[0].text, "One");
    assert_eq!(cea_sub.cues[1].text, "Two");

    // 6. Crafted MP4 with 64-bit box size = u64::MAX must not panic
    let mut bad_mp4 = b"\x00\x00\x00\x10ftypisom\x00\x00\x00\x00".to_vec();
    bad_mp4.extend_from_slice(&[0x00, 0x00, 0x00, 0x01]); // size32 == 1 (64-bit size)
    bad_mp4.extend_from_slice(b"moov");
    bad_mp4.extend_from_slice(&u64::MAX.to_be_bytes());
    let _ = subcore::containers::list_subtitle_tracks(&bad_mp4);
}
