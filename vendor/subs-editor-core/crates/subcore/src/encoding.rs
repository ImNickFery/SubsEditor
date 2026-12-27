//! Character encoding detection and decoding (zero external dependencies).
//!
//! Supports:
//! - UTF-8 (with or without BOM)
//! - UTF-16 LE / BE (with BOM or null-byte heuristic)
//! - UTF-32 LE / BE (with BOM)
//! - Windows-1256 (Persian / Arabic legacy `.srt` files)
//! - Windows-1250/1251/1252/1253/1254/1255, KOI8-R, ISO-8859-1/2
//! - East Asian CJK multibyte encodings: **Shift_JIS (CP932)**, **EUC-JP**,
//!   **GBK (CP936 / GB2312)**, **Big5 (CP950)**, and **EUC-KR (CP949)**

use crate::error::{Result, SubError};

/// Supported character encodings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Encoding {
    /// UTF-8 (no BOM).
    Utf8,
    /// UTF-8 with BOM (`EF BB BF`).
    Utf8Bom,
    /// UTF-16 Little Endian.
    Utf16Le,
    /// UTF-16 Big Endian.
    Utf16Be,
    /// UTF-32 Little Endian.
    Utf32Le,
    /// UTF-32 Big Endian.
    Utf32Be,
    /// Windows-1256 (Arabic / Persian).
    Windows1256,
    /// Windows-1252 (Western European).
    Windows1252,
    /// Windows-1250 (Central / Eastern European: Polish, Czech, Hungarian, Romanian).
    Windows1250,
    /// Windows-1251 (Cyrillic: Russian, Ukrainian, Bulgarian, Serbian).
    Windows1251,
    /// Windows-1253 (Greek).
    Windows1253,
    /// Windows-1254 (Turkish).
    Windows1254,
    /// Windows-1255 (Hebrew RTL).
    Windows1255,
    /// KOI8-R (Russian).
    Koi8R,
    /// ISO-8859-2 (Latin-2 Central European).
    Iso8859_2,
    /// ISO-8859-1 (Latin-1).
    Iso8859_1,
    /// Shift_JIS / Windows-932 (Japanese).
    ShiftJis,
    /// EUC-JP (Japanese).
    EucJp,
    /// GBK / CP936 (Simplified Chinese, superset of GB2312).
    Gbk,
    /// Big5 / CP950 (Traditional Chinese).
    Big5,
    /// EUC-KR / CP949 (Korean).
    EucKr,
}

impl Encoding {
    /// Canonical lowercase encoding name.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Utf8 => "utf-8",
            Self::Utf8Bom => "utf-8-bom",
            Self::Utf16Le => "utf-16le",
            Self::Utf16Be => "utf-16be",
            Self::Utf32Le => "utf-32le",
            Self::Utf32Be => "utf-32be",
            Self::Windows1256 => "windows-1256",
            Self::Windows1252 => "windows-1252",
            Self::Windows1250 => "windows-1250",
            Self::Windows1251 => "windows-1251",
            Self::Windows1253 => "windows-1253",
            Self::Windows1254 => "windows-1254",
            Self::Windows1255 => "windows-1255",
            Self::Koi8R => "koi8-r",
            Self::Iso8859_2 => "iso-8859-2",
            Self::Iso8859_1 => "iso-8859-1",
            Self::ShiftJis => "shift_jis",
            Self::EucJp => "euc-jp",
            Self::Gbk => "gbk",
            Self::Big5 => "big5",
            Self::EucKr => "euc-kr",
        }
    }

    /// Parses an encoding name (case-insensitive, flexible aliases).
    pub fn parse(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().replace('_', "-").as_str() {
            "utf-8" | "utf8" => Ok(Self::Utf8),
            "utf-8-bom" | "utf8-bom" | "utf8bom" => Ok(Self::Utf8Bom),
            "utf-16le" | "utf16le" | "utf-16" => Ok(Self::Utf16Le),
            "utf-16be" | "utf16be" => Ok(Self::Utf16Be),
            "utf-32le" | "utf32le" => Ok(Self::Utf32Le),
            "utf-32be" | "utf32be" => Ok(Self::Utf32Be),
            "windows-1256" | "cp1256" | "win1256" | "1256" | "persian" | "arabic" => {
                Ok(Self::Windows1256)
            }
            "windows-1252" | "cp1252" | "win1252" | "1252" | "ansi" => Ok(Self::Windows1252),
            "windows-1250" | "cp1250" | "win1250" | "1250" => Ok(Self::Windows1250),
            "windows-1251" | "cp1251" | "win1251" | "1251" | "cyrillic" => Ok(Self::Windows1251),
            "windows-1253" | "cp1253" | "win1253" | "1253" | "greek" => Ok(Self::Windows1253),
            "windows-1254" | "cp1254" | "win1254" | "1254" | "turkish" => Ok(Self::Windows1254),
            "windows-1255" | "cp1255" | "win1255" | "1255" | "hebrew" => Ok(Self::Windows1255),
            "koi8-r" | "koi8r" | "koi8" => Ok(Self::Koi8R),
            "iso-8859-2" | "latin2" | "latin-2" => Ok(Self::Iso8859_2),
            "iso-8859-1" | "latin1" | "latin-1" => Ok(Self::Iso8859_1),
            "shift-jis" | "shiftjis" | "sjis" | "cp932" | "ms932" | "windows-932" => {
                Ok(Self::ShiftJis)
            }
            "euc-jp" | "eucjp" => Ok(Self::EucJp),
            "gbk" | "gb2312" | "gb18030" | "cp936" | "windows-936" => Ok(Self::Gbk),
            "big5" | "big-5" | "cp950" | "windows-950" => Ok(Self::Big5),
            "euc-kr" | "euckr" | "cp949" | "uhc" | "windows-949" => Ok(Self::EucKr),
            other => Err(SubError::EncodingError(format!("unknown encoding: {other}"))),
        }
    }
}

/// Decoded text along with the detected encoding and normalized line endings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedText {
    /// Decoded UTF-8 string with LF (`\n`) line endings.
    pub text: String,
    /// Detected or explicitly chosen encoding.
    pub encoding: Encoding,
    /// Whether a byte-order mark was stripped.
    pub had_bom: bool,
}

/// Automatically detects encoding and decodes raw bytes into LF-normalized UTF-8.
pub fn decode_auto(bytes: &[u8]) -> Result<DecodedText> {
    if bytes.is_empty() {
        return Ok(DecodedText {
            text: String::new(),
            encoding: Encoding::Utf8,
            had_bom: false,
        });
    }

    // 1. Check BOMs (order matters: UTF-32LE starts with UTF-16LE prefix).
    if bytes.starts_with(&[0xFF, 0xFE, 0x00, 0x00]) {
        return Ok(DecodedText {
            text: normalize_eol(&decode_utf32(&bytes[4..], true)?),
            encoding: Encoding::Utf32Le,
            had_bom: true,
        });
    }
    if bytes.starts_with(&[0x00, 0x00, 0xFE, 0xFF]) {
        return Ok(DecodedText {
            text: normalize_eol(&decode_utf32(&bytes[4..], false)?),
            encoding: Encoding::Utf32Be,
            had_bom: true,
        });
    }
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        let s = String::from_utf8_lossy(&bytes[3..]);
        return Ok(DecodedText {
            text: normalize_eol(&s),
            encoding: Encoding::Utf8Bom,
            had_bom: true,
        });
    }
    if bytes.starts_with(&[0xFF, 0xFE]) {
        return Ok(DecodedText {
            text: normalize_eol(&decode_utf16(&bytes[2..], true)),
            encoding: Encoding::Utf16Le,
            had_bom: true,
        });
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        return Ok(DecodedText {
            text: normalize_eol(&decode_utf16(&bytes[2..], false)),
            encoding: Encoding::Utf16Be,
            had_bom: true,
        });
    }

    // 2. UTF-16 without BOM heuristic MUST run before valid UTF-8 fast path!
    // Otherwise ASCII-heavy UTF-16BE/LE files (which contain valid 0x00 NUL bytes)
    // get misdetected as UTF-8 (Subtitle Edit: Utf16WithoutByteOrderMarkTest).
    if bytes.len() >= 12 && bytes.len().is_multiple_of(2) {
        let sample = &bytes[..bytes.len().min(512)];
        let even_zeros = sample.iter().step_by(2).filter(|&&b| b == 0).count();
        let odd_zeros = sample.iter().skip(1).step_by(2).filter(|&&b| b == 0).count();
        let half = sample.len() / 2;
        if odd_zeros * 10 > half * 4 && even_zeros * 20 < half {
            return Ok(DecodedText {
                text: normalize_eol(&decode_utf16(bytes, true)),
                encoding: Encoding::Utf16Le,
                had_bom: false,
            });
        }
        if even_zeros * 10 > half * 4 && odd_zeros * 20 < half {
            return Ok(DecodedText {
                text: normalize_eol(&decode_utf16(bytes, false)),
                encoding: Encoding::Utf16Be,
                had_bom: false,
            });
        }
    }

    // 3. Valid UTF-8 fast path.
    if let Ok(s) = std::str::from_utf8(bytes) {
        return Ok(DecodedText {
            text: normalize_eol(s),
            encoding: Encoding::Utf8,
            had_bom: false,
        });
    }

    // 4. Strict East Asian CJK multibyte detection (guarded against Win-1256 false positives).
    if let Some(cjk) = crate::encoding_cjk::detect_cjk(bytes) {
        return decode_with(bytes, cjk);
    }

    // 5. Statistical Windows-1256 (Persian/Arabic) vs Windows-1252 detector.
    let enc = detect_legacy_8bit(bytes);
    decode_with(bytes, enc)
}

/// Decodes raw bytes with an explicitly requested [`Encoding`].
pub fn decode_with(bytes: &[u8], encoding: Encoding) -> Result<DecodedText> {
    let (raw, had_bom) = match encoding {
        Encoding::Utf8 => {
            let (slice, bom) = strip_utf8_bom(bytes);
            (String::from_utf8_lossy(slice).into_owned(), bom)
        }
        Encoding::Utf8Bom => {
            let (slice, bom) = strip_utf8_bom(bytes);
            (String::from_utf8_lossy(slice).into_owned(), bom)
        }
        Encoding::Utf16Le => {
            let (slice, bom) = if let Some(s) = bytes.strip_prefix(&[0xFF, 0xFE]) {
                (s, true)
            } else {
                (bytes, false)
            };
            (decode_utf16(slice, true), bom)
        }
        Encoding::Utf16Be => {
            let (slice, bom) = if let Some(s) = bytes.strip_prefix(&[0xFE, 0xFF]) {
                (s, true)
            } else {
                (bytes, false)
            };
            (decode_utf16(slice, false), bom)
        }
        Encoding::Utf32Le => {
            let (slice, bom) = if let Some(s) = bytes.strip_prefix(&[0xFF, 0xFE, 0x00, 0x00]) {
                (s, true)
            } else {
                (bytes, false)
            };
            (decode_utf32(slice, true)?, bom)
        }
        Encoding::Utf32Be => {
            let (slice, bom) = if let Some(s) = bytes.strip_prefix(&[0x00, 0x00, 0xFE, 0xFF]) {
                (s, true)
            } else {
                (bytes, false)
            };
            (decode_utf32(slice, false)?, bom)
        }
        Encoding::Windows1256 => (decode_table(bytes, &WIN1256_HIGH), false),
        Encoding::Windows1252 => (decode_table(bytes, &WIN1252_HIGH), false),
        Encoding::Windows1250 => (decode_table(bytes, &WIN1250_HIGH), false),
        Encoding::Windows1251 => (decode_table(bytes, &WIN1251_HIGH), false),
        Encoding::Windows1253 => (decode_table(bytes, &WIN1253_HIGH), false),
        Encoding::Windows1254 => (decode_table(bytes, &WIN1254_HIGH), false),
        Encoding::Windows1255 => (decode_table(bytes, &WIN1255_HIGH), false),
        Encoding::Koi8R => (decode_table(bytes, &KOI8R_HIGH), false),
        Encoding::Iso8859_2 => (decode_table(bytes, &ISO8859_2_HIGH), false),
        Encoding::Iso8859_1 => (bytes.iter().map(|&b| b as char).collect(), false),
        cjk @ (Encoding::ShiftJis
        | Encoding::EucJp
        | Encoding::Gbk
        | Encoding::Big5
        | Encoding::EucKr) => (crate::encoding_cjk::decode_cjk(bytes, cjk), false),
    };

    Ok(DecodedText {
        text: normalize_eol(&raw),
        encoding,
        had_bom,
    })
}

/// Encodes a UTF-8 string into bytes using the given [`Encoding`].
pub fn encode_with(text: &str, encoding: Encoding) -> Result<Vec<u8>> {
    match encoding {
        Encoding::Utf8 => Ok(text.as_bytes().to_vec()),
        Encoding::Utf8Bom => {
            let mut out = Vec::with_capacity(3 + text.len());
            out.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
            out.extend_from_slice(text.as_bytes());
            Ok(out)
        }
        Encoding::Utf16Le => {
            let mut out = Vec::with_capacity(2 + text.len() * 2);
            out.extend_from_slice(&[0xFF, 0xFE]);
            for u in text.encode_utf16() {
                out.extend_from_slice(&u.to_le_bytes());
            }
            Ok(out)
        }
        Encoding::Utf16Be => {
            let mut out = Vec::with_capacity(2 + text.len() * 2);
            out.extend_from_slice(&[0xFE, 0xFF]);
            for u in text.encode_utf16() {
                out.extend_from_slice(&u.to_be_bytes());
            }
            Ok(out)
        }
        Encoding::Utf32Le => {
            let mut out = Vec::with_capacity(4 + text.len() * 4);
            out.extend_from_slice(&[0xFF, 0xFE, 0x00, 0x00]);
            for ch in text.chars() {
                out.extend_from_slice(&(ch as u32).to_le_bytes());
            }
            Ok(out)
        }
        Encoding::Utf32Be => {
            let mut out = Vec::with_capacity(4 + text.len() * 4);
            out.extend_from_slice(&[0x00, 0x00, 0xFE, 0xFF]);
            for ch in text.chars() {
                out.extend_from_slice(&(ch as u32).to_be_bytes());
            }
            Ok(out)
        }
        Encoding::Windows1256 => Ok(encode_table(text, &WIN1256_HIGH, true)),
        Encoding::Windows1252 => Ok(encode_table(text, &WIN1252_HIGH, false)),
        Encoding::Windows1250 => Ok(encode_table(text, &WIN1250_HIGH, false)),
        Encoding::Windows1251 => Ok(encode_table(text, &WIN1251_HIGH, false)),
        Encoding::Windows1253 => Ok(encode_table(text, &WIN1253_HIGH, false)),
        Encoding::Windows1254 => Ok(encode_table(text, &WIN1254_HIGH, false)),
        Encoding::Windows1255 => Ok(encode_table(text, &WIN1255_HIGH, false)),
        Encoding::Koi8R => Ok(encode_table(text, &KOI8R_HIGH, false)),
        Encoding::Iso8859_2 => Ok(encode_table(text, &ISO8859_2_HIGH, false)),
        Encoding::Iso8859_1 => Ok(text
            .chars()
            .map(|c| if (c as u32) <= 0xFF { c as u8 } else { b'?' })
            .collect()),
        cjk @ (Encoding::ShiftJis
        | Encoding::EucJp
        | Encoding::Gbk
        | Encoding::Big5
        | Encoding::EucKr) => Ok(crate::encoding_cjk::encode_cjk(text, cjk)),
    }
}

/// Normalizes CRLF and CR line endings to LF (`\n`).
pub fn normalize_eol(s: &str) -> String {
    if !s.contains('\r') {
        return s.to_string();
    }
    s.replace("\r\n", "\n").replace('\r', "\n")
}

fn strip_utf8_bom(bytes: &[u8]) -> (&[u8], bool) {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        (rest, true)
    } else {
        (bytes, false)
    }
}

fn decode_utf16(bytes: &[u8], little_endian: bool) -> String {
    let (chunks, _) = bytes.as_chunks::<2>();
    let mut units = Vec::with_capacity(chunks.len());
    for c in chunks {
        let u = if little_endian {
            u16::from_le_bytes([c[0], c[1]])
        } else {
            u16::from_be_bytes([c[0], c[1]])
        };
        units.push(u);
    }
    String::from_utf16_lossy(&units)
}

fn decode_utf32(bytes: &[u8], little_endian: bool) -> Result<String> {
    let (chunks, _) = bytes.as_chunks::<4>();
    let mut out = String::with_capacity(chunks.len());
    for c in chunks {
        let v = if little_endian {
            u32::from_le_bytes([c[0], c[1], c[2], c[3]])
        } else {
            u32::from_be_bytes([c[0], c[1], c[2], c[3]])
        };
        out.push(char::from_u32(v).unwrap_or(char::REPLACEMENT_CHARACTER));
    }
    Ok(out)
}

fn decode_table(bytes: &[u8], table: &[char; 128]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        if b < 0x80 {
            out.push(b as char);
        } else {
            out.push(table[(b - 0x80) as usize]);
        }
    }
    out
}

fn encode_table(text: &str, table: &[char; 128], map_persian_yeh: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    for ch in text.chars() {
        if (ch as u32) < 0x80 {
            out.push(ch as u8);
        } else if let Some(idx) = table.iter().position(|&t| t == ch) {
            out.push((idx + 0x80) as u8);
        } else if map_persian_yeh && ch == 'ی' {
            // Standard legacy Windows-1256 convention (matches Subtitle Edit): map Persian Yeh to 0xED (`ي`).
            out.push(0xED);
        } else {
            out.push(b'?');
        }
    }
    out
}

/// Heuristic detector distinguishing Windows-1256 (Persian/Arabic) from Windows-1252.
///
/// Counts high-byte frequency in the Arabic/Persian letter range (`0xC1..=0xFA`,
/// plus Persian letters `پ`=0x81, `چ`=0x8D, `ژ`=0x8E, `گ`=0x90, `ک`=0x98, `ی`=0xEC/0xED)
/// and compares against typical Windows-1252 punctuation/accented letters.
fn detect_legacy_8bit(bytes: &[u8]) -> Encoding {
    let mut ar_score: i64 = 0;
    let mut win1252_score: i64 = 0;

    let mut high_count = 0usize;
    let mut prev_high = false;

    for &b in bytes {
        if b < 0x80 {
            prev_high = false;
            continue;
        }
        high_count += 1;

        // Strong Persian/Arabic indicators (most common letters: ا=C7, ل=E1, ه=E5, ی=ED/EC, ر=D1, ن=E4, م=E3, و=E6, د=CF, ت=CA, ک=98/DF, پ=81, چ=8D, ژ=8E, گ=90, ZWNJ=9D)
        match b {
            0xC7 | 0xE1 | 0xE4 | 0xE3 | 0xE6 | 0xD1 | 0xCF | 0xCA | 0xE5 | 0xEC | 0xED => {
                ar_score += 4;
            }
            0x81 | 0x8D | 0x8E | 0x90 | 0x98 | 0x9D | 0xA1 | 0xBF => {
                // Persian-specific letters + Arabic comma/question mark + ZWNJ
                ar_score += 6;
            }
            0xC1..=0xFA => {
                ar_score += 2;
            }
            // Typical Windows-1252 punctuation: smart quotes, em-dash, ellipsis
            0x85 | 0x91 | 0x92 | 0x93 | 0x94 | 0x96 | 0x97 => {
                win1252_score += 4;
            }
            _ => {}
        }

        // Arabic/Persian words form long consecutive runs of high bytes.
        if prev_high {
            ar_score += 3;
        }
        prev_high = true;
    }

    if high_count == 0 {
        return Encoding::Utf8;
    }

    if ar_score > win1252_score {
        Encoding::Windows1256
    } else {
        Encoding::Windows1252
    }
}

/// Windows-1256 mapping table for byte values `0x80..=0xFF`.
const WIN1256_HIGH: [char; 128] = [
    '\u{20AC}', '\u{067E}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{02C6}', '\u{2030}', '\u{0679}', '\u{2039}', '\u{0152}', '\u{0686}', '\u{0698}', '\u{0688}',
    '\u{06AF}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{06A9}', '\u{2122}', '\u{0691}', '\u{203A}', '\u{0153}', '\u{200C}', '\u{200D}', '\u{06BA}',
    '\u{00A0}', '\u{060C}', '\u{00A2}', '\u{00A3}', '\u{00A4}', '\u{00A5}', '\u{00A6}', '\u{00A7}',
    '\u{00A8}', '\u{00A9}', '\u{06BE}', '\u{00AB}', '\u{00AC}', '\u{00AD}', '\u{00AE}', '\u{00AF}',
    '\u{00B0}', '\u{00B1}', '\u{00B2}', '\u{00B3}', '\u{00B4}', '\u{00B5}', '\u{00B6}', '\u{00B7}',
    '\u{00B8}', '\u{00B9}', '\u{061B}', '\u{00BB}', '\u{00BC}', '\u{00BD}', '\u{00BE}', '\u{061F}',
    '\u{06C1}', '\u{0621}', '\u{0622}', '\u{0623}', '\u{0624}', '\u{0625}', '\u{0626}', '\u{0627}',
    '\u{0628}', '\u{0629}', '\u{062A}', '\u{062B}', '\u{062C}', '\u{062D}', '\u{062E}', '\u{062F}',
    '\u{0630}', '\u{0631}', '\u{0632}', '\u{0633}', '\u{0634}', '\u{0635}', '\u{0636}', '\u{00D7}',
    '\u{0637}', '\u{0638}', '\u{0639}', '\u{063A}', '\u{0640}', '\u{0641}', '\u{0642}', '\u{0643}',
    '\u{00E0}', '\u{0644}', '\u{00E2}', '\u{0645}', '\u{0646}', '\u{0647}', '\u{0648}', '\u{00E7}',
    '\u{00E8}', '\u{00E9}', '\u{00EA}', '\u{00EB}', '\u{0649}', '\u{064A}', '\u{00EE}', '\u{00EF}',
    '\u{064B}', '\u{064C}', '\u{064D}', '\u{064E}', '\u{064F}', '\u{0650}', '\u{0651}', '\u{00F7}',
    '\u{0652}', '\u{00F9}', '\u{0654}', '\u{00FB}', '\u{00FC}', '\u{200E}', '\u{200F}', '\u{06D2}',
];

/// Windows-1252 mapping table for byte values `0x80..=0xFF`.
const WIN1252_HIGH: [char; 128] = [
    '\u{20AC}', '\u{0081}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{02C6}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\u{008D}', '\u{017D}', '\u{008F}',
    '\u{0090}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}', '\u{0153}', '\u{009D}', '\u{017E}', '\u{0178}',
    '\u{00A0}', '\u{00A1}', '\u{00A2}', '\u{00A3}', '\u{00A4}', '\u{00A5}', '\u{00A6}', '\u{00A7}',
    '\u{00A8}', '\u{00A9}', '\u{00AA}', '\u{00AB}', '\u{00AC}', '\u{00AD}', '\u{00AE}', '\u{00AF}',
    '\u{00B0}', '\u{00B1}', '\u{00B2}', '\u{00B3}', '\u{00B4}', '\u{00B5}', '\u{00B6}', '\u{00B7}',
    '\u{00B8}', '\u{00B9}', '\u{00BA}', '\u{00BB}', '\u{00BC}', '\u{00BD}', '\u{00BE}', '\u{00BF}',
    '\u{00C0}', '\u{00C1}', '\u{00C2}', '\u{00C3}', '\u{00C4}', '\u{00C5}', '\u{00C6}', '\u{00C7}',
    '\u{00C8}', '\u{00C9}', '\u{00CA}', '\u{00CB}', '\u{00CC}', '\u{00CD}', '\u{00CE}', '\u{00CF}',
    '\u{00D0}', '\u{00D1}', '\u{00D2}', '\u{00D3}', '\u{00D4}', '\u{00D5}', '\u{00D6}', '\u{00D7}',
    '\u{00D8}', '\u{00D9}', '\u{00DA}', '\u{00DB}', '\u{00DC}', '\u{00DD}', '\u{00DE}', '\u{00DF}',
    '\u{00E0}', '\u{00E1}', '\u{00E2}', '\u{00E3}', '\u{00E4}', '\u{00E5}', '\u{00E6}', '\u{00E7}',
    '\u{00E8}', '\u{00E9}', '\u{00EA}', '\u{00EB}', '\u{00EC}', '\u{00ED}', '\u{00EE}', '\u{00EF}',
    '\u{00F0}', '\u{00F1}', '\u{00F2}', '\u{00F3}', '\u{00F4}', '\u{00F5}', '\u{00F6}', '\u{00F7}',
    '\u{00F8}', '\u{00F9}', '\u{00FA}', '\u{00FB}', '\u{00FC}', '\u{00FD}', '\u{00FE}', '\u{00FF}',
];

/// Windows-1250 (Central / Eastern European) mapping table for byte values `0x80..=0xFF`.
const WIN1250_HIGH: [char; 128] = [
    '\u{20AC}', '\u{0081}', '\u{201A}', '\u{0083}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{0088}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{015A}', '\u{0164}', '\u{017D}', '\u{0179}',
    '\u{0090}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{0098}', '\u{2122}', '\u{0161}', '\u{203A}', '\u{015B}', '\u{0165}', '\u{017E}', '\u{017A}',
    '\u{00A0}', '\u{02C7}', '\u{02D8}', '\u{0141}', '\u{00A4}', '\u{0104}', '\u{00A6}', '\u{00A7}',
    '\u{00A8}', '\u{00A9}', '\u{015E}', '\u{00AB}', '\u{00AC}', '\u{00AD}', '\u{00AE}', '\u{017B}',
    '\u{00B0}', '\u{00B1}', '\u{02DB}', '\u{0142}', '\u{00B4}', '\u{00B5}', '\u{00B6}', '\u{00B7}',
    '\u{00B8}', '\u{0105}', '\u{015F}', '\u{00BB}', '\u{013D}', '\u{02DD}', '\u{013E}', '\u{017C}',
    '\u{0154}', '\u{00C1}', '\u{00C2}', '\u{0102}', '\u{00C4}', '\u{0139}', '\u{0106}', '\u{00C7}',
    '\u{010C}', '\u{00C9}', '\u{0118}', '\u{00CB}', '\u{011A}', '\u{00CD}', '\u{00CE}', '\u{010E}',
    '\u{0110}', '\u{0143}', '\u{0147}', '\u{00D3}', '\u{00D4}', '\u{0150}', '\u{00D6}', '\u{00D7}',
    '\u{0158}', '\u{016E}', '\u{00DA}', '\u{0170}', '\u{00DC}', '\u{00DD}', '\u{0162}', '\u{00DF}',
    '\u{0155}', '\u{00E1}', '\u{00E2}', '\u{0103}', '\u{00E4}', '\u{013A}', '\u{0107}', '\u{00E7}',
    '\u{010D}', '\u{00E9}', '\u{0119}', '\u{00EB}', '\u{011B}', '\u{00ED}', '\u{00EE}', '\u{010F}',
    '\u{0111}', '\u{0144}', '\u{0148}', '\u{00F3}', '\u{00F4}', '\u{0151}', '\u{00F6}', '\u{00F7}',
    '\u{0159}', '\u{016F}', '\u{00FA}', '\u{0171}', '\u{00FC}', '\u{00FD}', '\u{0163}', '\u{02D9}',
];

/// Windows-1251 (Cyrillic) mapping table for byte values `0x80..=0xFF`.
const WIN1251_HIGH: [char; 128] = [
    '\u{0402}', '\u{0403}', '\u{201A}', '\u{0453}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{20AC}', '\u{2030}', '\u{0409}', '\u{2039}', '\u{040A}', '\u{040C}', '\u{040B}', '\u{040F}',
    '\u{0452}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{0098}', '\u{2122}', '\u{0459}', '\u{203A}', '\u{045A}', '\u{045C}', '\u{045B}', '\u{045F}',
    '\u{00A0}', '\u{040E}', '\u{045E}', '\u{0408}', '\u{00A4}', '\u{0490}', '\u{00A6}', '\u{00A7}',
    '\u{0401}', '\u{00A9}', '\u{0404}', '\u{00AB}', '\u{00AC}', '\u{00AD}', '\u{00AE}', '\u{0407}',
    '\u{00B0}', '\u{00B1}', '\u{0406}', '\u{0456}', '\u{0491}', '\u{00B5}', '\u{00B6}', '\u{00B7}',
    '\u{0451}', '\u{2116}', '\u{0454}', '\u{00BB}', '\u{0458}', '\u{0405}', '\u{0455}', '\u{0457}',
    '\u{0410}', '\u{0411}', '\u{0412}', '\u{0413}', '\u{0414}', '\u{0415}', '\u{0416}', '\u{0417}',
    '\u{0418}', '\u{0419}', '\u{041A}', '\u{041B}', '\u{041C}', '\u{041D}', '\u{041E}', '\u{041F}',
    '\u{0420}', '\u{0421}', '\u{0422}', '\u{0423}', '\u{0424}', '\u{0425}', '\u{0426}', '\u{0427}',
    '\u{0428}', '\u{0429}', '\u{042A}', '\u{042B}', '\u{042C}', '\u{042D}', '\u{042E}', '\u{042F}',
    '\u{0430}', '\u{0431}', '\u{0432}', '\u{0433}', '\u{0434}', '\u{0435}', '\u{0436}', '\u{0437}',
    '\u{0438}', '\u{0439}', '\u{043A}', '\u{043B}', '\u{043C}', '\u{043D}', '\u{043E}', '\u{043F}',
    '\u{0440}', '\u{0441}', '\u{0442}', '\u{0443}', '\u{0444}', '\u{0445}', '\u{0446}', '\u{0447}',
    '\u{0448}', '\u{0449}', '\u{044A}', '\u{044B}', '\u{044C}', '\u{044D}', '\u{044E}', '\u{044F}',
];

/// Windows-1253 (Greek) mapping table for byte values `0x80..=0xFF`.
const WIN1253_HIGH: [char; 128] = [
    '\u{20AC}', '\u{0081}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{0088}', '\u{2030}', '\u{008A}', '\u{2039}', '\u{008C}', '\u{008D}', '\u{008E}', '\u{008F}',
    '\u{0090}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{0098}', '\u{2122}', '\u{009A}', '\u{203A}', '\u{009C}', '\u{009D}', '\u{009E}', '\u{009F}',
    '\u{00A0}', '\u{0385}', '\u{0386}', '\u{00A3}', '\u{00A4}', '\u{00A5}', '\u{00A6}', '\u{00A7}',
    '\u{00A8}', '\u{00A9}', '\u{00AA}', '\u{00AB}', '\u{00AC}', '\u{00AD}', '\u{00AE}', '\u{2015}',
    '\u{00B0}', '\u{00B1}', '\u{00B2}', '\u{00B3}', '\u{0384}', '\u{00B5}', '\u{00B6}', '\u{00B7}',
    '\u{0388}', '\u{0389}', '\u{038A}', '\u{00BB}', '\u{038C}', '\u{00BD}', '\u{038E}', '\u{038F}',
    '\u{0390}', '\u{0391}', '\u{0392}', '\u{0393}', '\u{0394}', '\u{0395}', '\u{0396}', '\u{0397}',
    '\u{0398}', '\u{0399}', '\u{039A}', '\u{039B}', '\u{039C}', '\u{039D}', '\u{039E}', '\u{039F}',
    '\u{03A0}', '\u{03A1}', '\u{00D2}', '\u{03A3}', '\u{03A4}', '\u{03A5}', '\u{03A6}', '\u{03A7}',
    '\u{03A8}', '\u{03A9}', '\u{03AA}', '\u{03AB}', '\u{03AC}', '\u{03AD}', '\u{03AE}', '\u{03AF}',
    '\u{03B0}', '\u{03B1}', '\u{03B2}', '\u{03B3}', '\u{03B4}', '\u{03B5}', '\u{03B6}', '\u{03B7}',
    '\u{03B8}', '\u{03B9}', '\u{03BA}', '\u{03BB}', '\u{03BC}', '\u{03BD}', '\u{03BE}', '\u{03BF}',
    '\u{03C0}', '\u{03C1}', '\u{03C2}', '\u{03C3}', '\u{03C4}', '\u{03C5}', '\u{03C6}', '\u{03C7}',
    '\u{03C8}', '\u{03C9}', '\u{03CA}', '\u{03CB}', '\u{03CC}', '\u{03CD}', '\u{03CE}', '\u{00FF}',
];

/// Windows-1254 (Turkish) mapping table for byte values `0x80..=0xFF`.
const WIN1254_HIGH: [char; 128] = [
    '\u{20AC}', '\u{0081}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{02C6}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\u{008D}', '\u{008E}', '\u{008F}',
    '\u{0090}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}', '\u{0153}', '\u{009D}', '\u{009E}', '\u{0178}',
    '\u{00A0}', '\u{00A1}', '\u{00A2}', '\u{00A3}', '\u{00A4}', '\u{00A5}', '\u{00A6}', '\u{00A7}',
    '\u{00A8}', '\u{00A9}', '\u{00AA}', '\u{00AB}', '\u{00AC}', '\u{00AD}', '\u{00AE}', '\u{00AF}',
    '\u{00B0}', '\u{00B1}', '\u{00B2}', '\u{00B3}', '\u{00B4}', '\u{00B5}', '\u{00B6}', '\u{00B7}',
    '\u{00B8}', '\u{00B9}', '\u{00BA}', '\u{00BB}', '\u{00BC}', '\u{00BD}', '\u{00BE}', '\u{00BF}',
    '\u{00C0}', '\u{00C1}', '\u{00C2}', '\u{00C3}', '\u{00C4}', '\u{00C5}', '\u{00C6}', '\u{00C7}',
    '\u{00C8}', '\u{00C9}', '\u{00CA}', '\u{00CB}', '\u{00CC}', '\u{00CD}', '\u{00CE}', '\u{00CF}',
    '\u{011E}', '\u{00D1}', '\u{00D2}', '\u{00D3}', '\u{00D4}', '\u{00D5}', '\u{00D6}', '\u{00D7}',
    '\u{00D8}', '\u{00D9}', '\u{00DA}', '\u{00DB}', '\u{00DC}', '\u{0130}', '\u{015E}', '\u{00DF}',
    '\u{00E0}', '\u{00E1}', '\u{00E2}', '\u{00E3}', '\u{00E4}', '\u{00E5}', '\u{00E6}', '\u{00E7}',
    '\u{00E8}', '\u{00E9}', '\u{00EA}', '\u{00EB}', '\u{00EC}', '\u{00ED}', '\u{00EE}', '\u{00EF}',
    '\u{011F}', '\u{00F1}', '\u{00F2}', '\u{00F3}', '\u{00F4}', '\u{00F5}', '\u{00F6}', '\u{00F7}',
    '\u{00F8}', '\u{00F9}', '\u{00FA}', '\u{00FB}', '\u{00FC}', '\u{0131}', '\u{015F}', '\u{00FF}',
];

/// Windows-1255 (Hebrew) mapping table for byte values `0x80..=0xFF`.
const WIN1255_HIGH: [char; 128] = [
    '\u{20AC}', '\u{0081}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{02C6}', '\u{2030}', '\u{008A}', '\u{2039}', '\u{008C}', '\u{008D}', '\u{008E}', '\u{008F}',
    '\u{0090}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{02DC}', '\u{2122}', '\u{009A}', '\u{203A}', '\u{009C}', '\u{009D}', '\u{009E}', '\u{009F}',
    '\u{00A0}', '\u{00A1}', '\u{00A2}', '\u{00A3}', '\u{20AA}', '\u{00A5}', '\u{00A6}', '\u{00A7}',
    '\u{00A8}', '\u{00A9}', '\u{00D7}', '\u{00AB}', '\u{00AC}', '\u{00AD}', '\u{00AE}', '\u{00AF}',
    '\u{00B0}', '\u{00B1}', '\u{00B2}', '\u{00B3}', '\u{00B4}', '\u{00B5}', '\u{00B6}', '\u{00B7}',
    '\u{00B8}', '\u{00B9}', '\u{00F7}', '\u{00BB}', '\u{00BC}', '\u{00BD}', '\u{00BE}', '\u{00BF}',
    '\u{05B0}', '\u{05B1}', '\u{05B2}', '\u{05B3}', '\u{05B4}', '\u{05B5}', '\u{05B6}', '\u{05B7}',
    '\u{05B8}', '\u{05B9}', '\u{05BA}', '\u{05BB}', '\u{05BC}', '\u{05BD}', '\u{05BE}', '\u{05BF}',
    '\u{05C0}', '\u{05C1}', '\u{05C2}', '\u{05C3}', '\u{05F0}', '\u{05F1}', '\u{05F2}', '\u{05F3}',
    '\u{05F4}', '\u{00D9}', '\u{00DA}', '\u{00DB}', '\u{00DC}', '\u{00DD}', '\u{00DE}', '\u{00DF}',
    '\u{05D0}', '\u{05D1}', '\u{05D2}', '\u{05D3}', '\u{05D4}', '\u{05D5}', '\u{05D6}', '\u{05D7}',
    '\u{05D8}', '\u{05D9}', '\u{05DA}', '\u{05DB}', '\u{05DC}', '\u{05DD}', '\u{05DE}', '\u{05DF}',
    '\u{05E0}', '\u{05E1}', '\u{05E2}', '\u{05E3}', '\u{05E4}', '\u{05E5}', '\u{05E6}', '\u{05E7}',
    '\u{05E8}', '\u{05E9}', '\u{05EA}', '\u{00FB}', '\u{00FC}', '\u{200E}', '\u{200F}', '\u{00FF}',
];

/// KOI8-R (Russian) mapping table for byte values `0x80..=0xFF`.
const KOI8R_HIGH: [char; 128] = [
    '\u{2500}', '\u{2502}', '\u{250C}', '\u{2510}', '\u{2514}', '\u{2518}', '\u{251C}', '\u{2524}',
    '\u{252C}', '\u{2534}', '\u{253C}', '\u{2580}', '\u{2584}', '\u{2588}', '\u{258C}', '\u{2590}',
    '\u{2591}', '\u{2592}', '\u{2593}', '\u{2320}', '\u{25A0}', '\u{2219}', '\u{221A}', '\u{2248}',
    '\u{2264}', '\u{2265}', '\u{00A0}', '\u{2321}', '\u{00B0}', '\u{00B2}', '\u{00B7}', '\u{00F7}',
    '\u{2550}', '\u{2551}', '\u{2552}', '\u{0451}', '\u{2553}', '\u{2554}', '\u{2555}', '\u{2556}',
    '\u{2557}', '\u{2558}', '\u{2559}', '\u{255A}', '\u{255B}', '\u{255C}', '\u{255D}', '\u{255E}',
    '\u{255F}', '\u{2560}', '\u{2561}', '\u{0401}', '\u{2562}', '\u{2563}', '\u{2564}', '\u{2565}',
    '\u{2566}', '\u{2567}', '\u{2568}', '\u{2569}', '\u{256A}', '\u{256B}', '\u{256C}', '\u{00A9}',
    '\u{044E}', '\u{0430}', '\u{0431}', '\u{0446}', '\u{0434}', '\u{0435}', '\u{0444}', '\u{0433}',
    '\u{0445}', '\u{0438}', '\u{0439}', '\u{043A}', '\u{043B}', '\u{043C}', '\u{043D}', '\u{043E}',
    '\u{043F}', '\u{044F}', '\u{0440}', '\u{0441}', '\u{0442}', '\u{0443}', '\u{0436}', '\u{0432}',
    '\u{044C}', '\u{044B}', '\u{0437}', '\u{0448}', '\u{044D}', '\u{0449}', '\u{0447}', '\u{044A}',
    '\u{042E}', '\u{0410}', '\u{0411}', '\u{0426}', '\u{0414}', '\u{0415}', '\u{0424}', '\u{0413}',
    '\u{0425}', '\u{0418}', '\u{0419}', '\u{041A}', '\u{041B}', '\u{041C}', '\u{041D}', '\u{041E}',
    '\u{041F}', '\u{042F}', '\u{0420}', '\u{0421}', '\u{0422}', '\u{0423}', '\u{0416}', '\u{0412}',
    '\u{042C}', '\u{042B}', '\u{0417}', '\u{0428}', '\u{042D}', '\u{0429}', '\u{0427}', '\u{042A}',
];

/// ISO-8859-2 (Latin-2) mapping table for byte values `0x80..=0xFF`.
const ISO8859_2_HIGH: [char; 128] = [
    '\u{0080}', '\u{0081}', '\u{0082}', '\u{0083}', '\u{0084}', '\u{0085}', '\u{0086}', '\u{0087}',
    '\u{0088}', '\u{0089}', '\u{008A}', '\u{008B}', '\u{008C}', '\u{008D}', '\u{008E}', '\u{008F}',
    '\u{0090}', '\u{0091}', '\u{0092}', '\u{0093}', '\u{0094}', '\u{0095}', '\u{0096}', '\u{0097}',
    '\u{0098}', '\u{0099}', '\u{009A}', '\u{009B}', '\u{009C}', '\u{009D}', '\u{009E}', '\u{009F}',
    '\u{00A0}', '\u{0104}', '\u{02D8}', '\u{0141}', '\u{00A4}', '\u{013D}', '\u{015A}', '\u{00A7}',
    '\u{00A8}', '\u{0160}', '\u{015E}', '\u{0164}', '\u{0179}', '\u{00AD}', '\u{017D}', '\u{017B}',
    '\u{00B0}', '\u{0105}', '\u{02DB}', '\u{0142}', '\u{00B4}', '\u{013E}', '\u{015B}', '\u{02C7}',
    '\u{00B8}', '\u{0161}', '\u{015F}', '\u{0165}', '\u{017A}', '\u{02DD}', '\u{017E}', '\u{017C}',
    '\u{0154}', '\u{00C1}', '\u{00C2}', '\u{0102}', '\u{00C4}', '\u{0139}', '\u{0106}', '\u{00C7}',
    '\u{010C}', '\u{00C9}', '\u{0118}', '\u{00CB}', '\u{011A}', '\u{00CD}', '\u{00CE}', '\u{010E}',
    '\u{0110}', '\u{0143}', '\u{0147}', '\u{00D3}', '\u{00D4}', '\u{0150}', '\u{00D6}', '\u{00D7}',
    '\u{0158}', '\u{016E}', '\u{00DA}', '\u{0170}', '\u{00DC}', '\u{00DD}', '\u{0162}', '\u{00DF}',
    '\u{0155}', '\u{00E1}', '\u{00E2}', '\u{0103}', '\u{00E4}', '\u{013A}', '\u{0107}', '\u{00E7}',
    '\u{010D}', '\u{00E9}', '\u{0119}', '\u{00EB}', '\u{011B}', '\u{00ED}', '\u{00EE}', '\u{010F}',
    '\u{0111}', '\u{0144}', '\u{0148}', '\u{00F3}', '\u{00F4}', '\u{0151}', '\u{00F6}', '\u{00F7}',
    '\u{0159}', '\u{016F}', '\u{00FA}', '\u{0171}', '\u{00FC}', '\u{00FD}', '\u{0163}', '\u{02D9}',
];
