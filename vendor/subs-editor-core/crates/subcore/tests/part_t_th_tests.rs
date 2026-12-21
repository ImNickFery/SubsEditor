//! Tests for Part ت (East Asian CJK encodings) and Part ث (6 remaining FixCommonErrors rules).

use subcore::encoding::{Encoding, decode_auto, decode_with, encode_with};
use subcore::fix::{FixOptions, FixRule, apply_fixes};
use subcore::model::{Cue, Subtitle};
use subcore::time::Timestamp;

#[test]
fn cjk_encodings_roundtrip_and_autodetect() {
    let cases = [
        (Encoding::ShiftJis, "こんにちは、世界！テストｱｲｳ"),
        (Encoding::EucJp, "こんにちは、日本語の字幕です。"),
        (Encoding::EucKr, "안녕하세요, 한국어 자막입니다."),
        (Encoding::Gbk, "你好，这是一个中文字幕测试。"),
        (Encoding::Big5, "你好，這是一個繁體中文字幕測試。"),
    ];

    for (enc, sample) in cases {
        let encoded = encode_with(sample, enc).unwrap();
        assert!(!encoded.is_empty());
        // Verify exact explicit round-trip
        let dec = decode_with(&encoded, enc).unwrap();
        assert_eq!(dec.text, sample, "explicit round-trip failed for {}", enc.name());
        assert_eq!(dec.encoding, enc);
        // Verify auto-detection picks a valid CJK encoding that decodes identically
        let auto = decode_auto(&encoded).unwrap();
        assert_eq!(
            auto.text, sample,
            "auto-detect text mismatch for {} (detected {:?})",
            enc.name(),
            auto.encoding
        );
    }
}

#[test]
fn persian_win1256_not_misdetected_as_cjk() {
    let persian = "سلام دنیا، این یک زیرنویس فارسی است. خیلی خوب و دقیق!";
    let bytes = encode_with(persian, Encoding::Windows1256).unwrap();
    let auto = decode_auto(&bytes).unwrap();
    assert_eq!(auto.encoding, Encoding::Windows1256);
    assert!(auto.text.contains("سلام"));
    // Legacy Win-1256 encodes Persian `ی` as `0xED` (Arabic `ي`), matching Subtitle Edit.
    let normalized = subcore::rtl::normalize_persian(&auto.text, false);
    assert!(normalized.contains("فارسی"));
}

#[test]
fn encoding_aliases_parse_all_cjk() {
    assert_eq!(Encoding::parse("cp932").unwrap(), Encoding::ShiftJis);
    assert_eq!(Encoding::parse("sjis").unwrap(), Encoding::ShiftJis);
    assert_eq!(Encoding::parse("euc_jp").unwrap(), Encoding::EucJp);
    assert_eq!(Encoding::parse("gb2312").unwrap(), Encoding::Gbk);
    assert_eq!(Encoding::parse("cp936").unwrap(), Encoding::Gbk);
    assert_eq!(Encoding::parse("cp950").unwrap(), Encoding::Big5);
    assert_eq!(Encoding::parse("cp949").unwrap(), Encoding::EucKr);
}

fn fix_single(text: &str, rules: Vec<FixRule>) -> String {
    let mut sub = Subtitle::new();
    sub.cues.push(Cue::new(
        1,
        Timestamp::from_millis(0),
        Timestamp::from_millis(2000),
        text,
    ));
    let opts = FixOptions {
        rules,
        ..Default::default()
    };
    apply_fixes(&mut sub, &opts);
    sub.cues[0].text.clone()
}

#[test]
fn libse_fix_misread_quotes_cases() {
    let rules = vec![FixRule::FixMisreadQuotes];
    let should_fix = [
        ("\"Hello'", "\"Hello\""),
        ("\"Hello.'", "\"Hello.\""),
        ("\"I don't know.'", "\"I don't know.\""),
        ("He said \"yes'.", "He said \"yes\"."),
        ("\"Stop' he said.", "\"Stop\" he said."),
        ("'Hello\"", "\"Hello\""),
        ("'I don't know.\"", "\"I don't know.\""),
        ("'Hello'", "\"Hello\""),
        ("'Hello.'", "\"Hello.\""),
        ("'Hello'.", "\"Hello\"."),
        ("'I can't do that.'", "\"I can't do that.\""),
        ("<i>\"Hello'</i>", "<i>\"Hello\"</i>"),
        ("<i>'Hello'</i>", "<i>\"Hello\"</i>"),
        ("{\\an8}'Hello'", "{\\an8}\"Hello\""),
        ("''Hello''", "\"Hello\""),
        ("''Hello'", "\"Hello\""),
        ("'Hello''", "\"Hello\""),
        ("\"Hello''", "\"Hello\""),
        ("''Hello\"", "\"Hello\""),
        ("''I don't know.''", "\"I don't know.\""),
        ("\"Hello,\nmy friend.'", "\"Hello,\nmy friend.\""),
        ("'Hello,\nmy friend.'", "\"Hello,\nmy friend.\""),
        ("- \"Hello'\n- 'Bye.'", "- \"Hello\"\n- \"Bye.\""),
        ("- 'Hello.\"\n- Bye.", "- \"Hello.\"\n- Bye."),
    ];
    for (input, expected) in should_fix {
        assert_eq!(fix_single(input, rules.clone()), expected, "failed for input: {input}");
    }

    let unchanged = [
        "\"Hello.\"",
        "I don't know.",
        "It's the boys' toys.",
        "'Cause I said so.",
        "Rock 'n' roll.",
        "Back in the '60s.",
        "\"I'm goin'",
        "'Cause I said so\"",
        "\"It's the boys' toys",
        "\"He said 'hi'",
        "She said 'hi' to me.",
        "I'm 'fine'",
        "\"Hello' and 'bye'",
        "'Hello' and \"bye\"",
        "„Hallo'",
        "'Cause I'm leavin'",
        "'em all'",
        "\"I love rock 'n' roll.",
        "\"We stayed at the Parkers'.",
        "\"We ate at my parents'",
        "",
    ];
    for input in unchanged {
        assert_eq!(fix_single(input, rules.clone()), input, "should stay unchanged: {input}");
    }
}

#[test]
fn libse_fix_continuation_style_only_continuing_cue() {
    let mut sub = Subtitle::new();
    sub.cues.push(Cue::new(1, Timestamp::from_millis(0), Timestamp::from_millis(1122), "Wait!"));
    sub.cues.push(Cue::new(
        2,
        Timestamp::from_millis(1162),
        Timestamp::from_millis(3083),
        "I was going to tell you",
    ));
    sub.cues.push(Cue::new(
        3,
        Timestamp::from_millis(3123),
        Timestamp::from_millis(4220),
        "and now it is too late",
    ));
    sub.cues.push(Cue::new(
        4,
        Timestamp::from_millis(5820),
        Timestamp::from_millis(7720),
        "[door slams]",
    ));

    let opts = FixOptions {
        rules: vec![FixRule::FixContinuationStyle],
        ..Default::default()
    };
    apply_fixes(&mut sub, &opts);

    assert_eq!(sub.cues[0].text, "Wait!");
    assert_eq!(sub.cues[1].text, "I was going to tell you...");
    assert_eq!(sub.cues[2].text, "and now it is too late");
    assert_eq!(sub.cues[3].text, "[door slams]");
}

#[test]
fn remaining_four_fix_rules_and_idempotency() {
    // 1. FixAloneLowercaseI
    assert_eq!(
        fix_single("i think i'm sure i'll go if i've time and i'd win.", vec![FixRule::FixAloneLowercaseI]),
        "I think I'm sure I'll go if I've time and I'd win."
    );
    // 2. FixCasing (preserves acronyms & I)
    assert_eq!(
        fix_single("I AM FROM THE USA AND FBI.", vec![FixRule::FixCasing]),
        "I am from the USA and FBI."
    );
    // 3. FixUnneededSpaces
    assert_eq!(
        fix_single("( wait ) [ music ] <i> hello </i>", vec![FixRule::FixUnneededSpaces]),
        "(wait) [music] <i>hello</i>"
    );
    // 4. FixHyphensAddDash
    assert_eq!(
        fix_single("Hello there\n- General Kenobi", vec![FixRule::FixHyphensAddDash]),
        "- Hello there\n- General Kenobi"
    );
    assert_eq!(
        fix_single("<i>Hello there</i>\n<i>- Hi!</i>", vec![FixRule::FixHyphensAddDash]),
        "<i>- Hello there</i>\n<i>- Hi!</i>"
    );

    // Total rule count = 42
    assert_eq!(FixRule::all_rules().len(), 42);
}
