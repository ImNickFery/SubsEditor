//! Zero-dependency East Asian (CJK) multibyte encoding codecs backed by exact
//! official mapping tables (`Shift_JIS` / CP932, `EUC-JP`, `GBK` / CP936,
//! `Big5` / CP950, and `EUC-KR` / CP949).
//!
//! Each `.bin` table stores:
//! - `single_high: [u16 LE; 128]` for bytes `0x80..=0xFF` (`0` = unmapped / lead byte)
//! - `pair_count: u32 LE` followed by sorted `(mb: u16 LE, cp: u16 LE)` decode entries
//! - `rev_count: u32 LE` followed by sorted `(cp: u16 LE, mb: u16 LE)` encode entries
//!
//! All lookups are `O(log N)` with zero heap allocations for the tables and
//! zero `unsafe` code.

use crate::encoding::Encoding;

const TABLE_SHIFT_JIS: &[u8] = include_bytes!("cjk_tables/shift_jis.bin");
const TABLE_EUC_JP: &[u8] = include_bytes!("cjk_tables/euc_jp.bin");
const TABLE_GBK: &[u8] = include_bytes!("cjk_tables/gbk.bin");
const TABLE_BIG5: &[u8] = include_bytes!("cjk_tables/big5.bin");
const TABLE_EUC_KR: &[u8] = include_bytes!("cjk_tables/euc_kr.bin");

struct CjkTable<'a> {
    data: &'a [u8],
    pair_count: usize,
    rev_offset: usize,
    rev_count: usize,
}

impl<'a> CjkTable<'a> {
    const fn from_bytes(data: &'a [u8]) -> Self {
        let pair_count = u32::from_le_bytes([data[256], data[257], data[258], data[259]]) as usize;
        let rev_offset = 260 + pair_count * 4;
        let rev_count = u32::from_le_bytes([
            data[rev_offset],
            data[rev_offset + 1],
            data[rev_offset + 2],
            data[rev_offset + 3],
        ]) as usize;
        Self {
            data,
            pair_count,
            rev_offset: rev_offset + 4,
            rev_count,
        }
    }

    #[inline]
    fn single_high(&self, b: u8) -> Option<char> {
        let idx = (b - 0x80) as usize * 2;
        let cp = u16::from_le_bytes([self.data[idx], self.data[idx + 1]]);
        if cp == 0 {
            None
        } else {
            char::from_u32(cp as u32)
        }
    }

    #[inline]
    fn decode_pair(&self, b1: u8, b2: u8) -> Option<char> {
        let target = ((b1 as u16) << 8) | b2 as u16;
        let mut lo = 0usize;
        let mut hi = self.pair_count;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let off = 260 + mid * 4;
            let mb = u16::from_le_bytes([self.data[off], self.data[off + 1]]);
            match mb.cmp(&target) {
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
                std::cmp::Ordering::Equal => {
                    let cp = u16::from_le_bytes([self.data[off + 2], self.data[off + 3]]);
                    return char::from_u32(cp as u32);
                }
            }
        }
        None
    }

    #[inline]
    fn encode_char(&self, ch: char) -> Option<u16> {
        let cp = ch as u32;
        if cp > 0xFFFF {
            return None;
        }
        let target = cp as u16;
        let mut lo = 0usize;
        let mut hi = self.rev_count;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let off = self.rev_offset + mid * 4;
            let cur = u16::from_le_bytes([self.data[off], self.data[off + 1]]);
            match cur.cmp(&target) {
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
                std::cmp::Ordering::Equal => {
                    let mb = u16::from_le_bytes([self.data[off + 2], self.data[off + 3]]);
                    return Some(mb);
                }
            }
        }
        None
    }
}

fn table_for(enc: Encoding) -> Option<CjkTable<'static>> {
    match enc {
        Encoding::ShiftJis => Some(CjkTable::from_bytes(TABLE_SHIFT_JIS)),
        Encoding::EucJp => Some(CjkTable::from_bytes(TABLE_EUC_JP)),
        Encoding::Gbk => Some(CjkTable::from_bytes(TABLE_GBK)),
        Encoding::Big5 => Some(CjkTable::from_bytes(TABLE_BIG5)),
        Encoding::EucKr => Some(CjkTable::from_bytes(TABLE_EUC_KR)),
        _ => None,
    }
}

fn is_lead_byte(enc: Encoding, b: u8) -> bool {
    match enc {
        Encoding::ShiftJis => matches!(b, 0x81..=0x9F | 0xE0..=0xFC),
        Encoding::EucJp => matches!(b, 0x8E | 0xA1..=0xFE),
        Encoding::Gbk => matches!(b, 0x81..=0xFE),
        Encoding::Big5 => matches!(b, 0x81..=0xFE),
        Encoding::EucKr => matches!(b, 0x81..=0xFE),
        _ => false,
    }
}

/// Decodes raw bytes using one of the East Asian encodings (`ShiftJis`, `EucJp`, `Gbk`, `Big5`, `EucKr`).
///
/// Unmapped/truncated sequences are replaced with `U+FFFD`.
pub fn decode_cjk(bytes: &[u8], enc: Encoding) -> String {
    let Some(table) = table_for(enc) else {
        return String::from_utf8_lossy(bytes).into_owned();
    };
    let mut out = String::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b < 0x80 {
            out.push(b as char);
            i += 1;
            continue;
        }
        if is_lead_byte(enc, b)
            && let Some(&b2) = bytes.get(i + 1)
            && let Some(ch) = table.decode_pair(b, b2)
        {
            out.push(ch);
            i += 2;
            continue;
        }
        if let Some(ch) = table.single_high(b) {
            out.push(ch);
        } else {
            out.push(char::REPLACEMENT_CHARACTER);
        }
        i += 1;
    }
    out
}

/// Encodes a UTF-8 string into one of the East Asian encodings.
///
/// Characters absent from the target encoding are written as `?`.
pub fn encode_cjk(text: &str, enc: Encoding) -> Vec<u8> {
    let Some(table) = table_for(enc) else {
        return text.as_bytes().to_vec();
    };
    let mut out = Vec::with_capacity(text.len());
    for ch in text.chars() {
        if (ch as u32) < 0x80 {
            out.push(ch as u8);
            continue;
        }
        if let Some(mb) = table.encode_char(ch) {
            out.push((mb >> 8) as u8);
            out.push((mb & 0xFF) as u8);
            continue;
        }
        // Check single-byte high table (e.g., Shift_JIS half-width katakana 0xA1..=0xDF).
        let mut found_single = None;
        for b in 0x80u8..=0xFF {
            if table.single_high(b) == Some(ch) {
                found_single = Some(b);
                break;
            }
        }
        if let Some(b) = found_single {
            out.push(b);
        } else {
            out.push(b'?');
        }
    }
    out
}

/// Scores how strongly `bytes` looks like a valid East Asian multibyte encoding.
///
/// Returns `Some(enc)` only when every high-byte sequence decodes strictly AND
/// the decoded characters show unambiguous East Asian script evidence (Kana,
/// Hangul, or strong CJK Ideograph / CJK punctuation density) so legacy
/// Windows-1256 (Persian/Arabic) and Windows-1252 files are never misdetected.
pub fn detect_cjk(bytes: &[u8]) -> Option<Encoding> {
    let high_count = bytes.iter().filter(|&&b| b >= 0x80).count();
    if high_count < 2 {
        return None;
    }

    // Strong Persian/Arabic indicator bytes (Windows-1256) guard against short Arabic/Persian
    // words whose even byte length could accidentally match a CJK pair range.
    let mut win1256_strong = 0usize;
    let mut has_persian_specific = false;
    for &b in bytes {
        if matches!(b, 0x81 | 0x8D | 0x8E | 0x90 | 0x98 | 0x9D) {
            has_persian_specific = true;
            win1256_strong += 2;
        } else if matches!(b, 0xC7 | 0xE1 | 0xE3 | 0xE4 | 0xE5 | 0xE6 | 0xEC | 0xED) {
            win1256_strong += 1;
        }
    }
    // Check if there are odd-length high-byte runs (very typical in Persian/Arabic/Cyrillic,
    // impossible in pure double-byte CJK without half-width katakana).
    let mut odd_run_count = 0usize;
    let mut run = 0usize;
    for &b in bytes {
        if b >= 0x80 {
            run += 1;
        } else {
            if run > 0 && run % 2 == 1 {
                odd_run_count += 1;
            }
            run = 0;
        }
    }
    if run > 0 && run % 2 == 1 {
        odd_run_count += 1;
    }

    let candidates = [
        Encoding::ShiftJis,
        Encoding::EucJp,
        Encoding::EucKr,
        Encoding::Gbk,
        Encoding::Big5,
    ];

    let mut best: Option<(Encoding, i64)> = None;
    for enc in candidates {
        if let Some(score) = score_cjk_candidate(bytes, enc, has_persian_specific, win1256_strong, odd_run_count)
            && best.is_none_or(|(_, bs)| score > bs)
        {
            best = Some((enc, score));
        }
    }
    best.map(|(e, _)| e)
}

fn score_cjk_candidate(
    bytes: &[u8],
    enc: Encoding,
    has_persian_specific: bool,
    win1256_strong: usize,
    odd_run_count: usize,
) -> Option<i64> {
    let table = table_for(enc)?;
    let mut i = 0usize;
    let mut score: i64 = 0;
    let mut kana_count = 0usize;
    let mut hangul_count = 0usize;
    let mut han_count = 0usize;
    let mut cjk_punct_count = 0usize;
    let mut half_kata_count = 0usize;
    let mut mb_count = 0usize;

    while i < bytes.len() {
        let b = bytes[i];
        if b < 0x80 {
            i += 1;
            continue;
        }
        if is_lead_byte(enc, b) {
            let b2 = *bytes.get(i + 1)?;
            let ch = table.decode_pair(b, b2)?;
            mb_count += 1;
            let cp = ch as u32;
            match cp {
                // Hiragana / Katakana (unmistakable Japanese)
                0x3040..=0x30FF => {
                    kana_count += 1;
                    score += 12;
                }
                // Hangul syllables (unmistakable Korean when dominant over Hanja)
                0xAC00..=0xD7AF => {
                    hangul_count += 1;
                }
                // Standalone Compatibility Jamo (`ㅃ ㅛ ㅑ ㅟ` — typical EUC-JP-as-EUC-KR garbage)
                0x3130..=0x318F => {
                    score -= 4;
                }
                // CJK punctuation & full-width forms
                0x3000..=0x303F | 0xFF01..=0xFF60 | 0xFFE0..=0xFFE6 => {
                    cjk_punct_count += 1;
                    score += 6;
                }
                // CJK Unified Ideographs
                0x4E00..=0x9FFF => {
                    han_count += 1;
                    score += 4;
                }
                // Private-use / rare compatibility symbols penalized
                0xE000..=0xF8FF => score -= 8,
                _ => score -= 2,
            }
            i += 2;
        } else {
            let ch = table.single_high(b)?;
            let cp = ch as u32;
            if (0xFF61..=0xFF9F).contains(&cp) {
                half_kata_count += 1;
            } else {
                score -= 4;
            }
            i += 1;
        }
    }

    // Half-width katakana (`0xA1..=0xDF`) in Shift_JIS collides heavily with GBK/Big5 lead bytes:
    // reward it only alongside genuine full-width Hiragana/Katakana, penalize otherwise.
    if half_kata_count > 0 {
        if kana_count > 0 {
            score += half_kata_count as i64 * 2;
        } else {
            score -= half_kata_count as i64 * 3;
        }
        if half_kata_count > mb_count {
            score -= (half_kata_count - mb_count) as i64 * 4;
        }
    }

    // Real Korean (`EUC-KR`) text is dominated by Hangul syllables. Mixed Hangul + Hanja salad
    // (typical when GBK Chinese is speculatively decoded as EUC-KR) is strongly penalized.
    if hangul_count > 0 {
        if hangul_count >= han_count.saturating_mul(2) {
            score += hangul_count as i64 * 12;
        } else {
            score -= hangul_count as i64 * 2;
        }
    }

    let script_hits = kana_count + hangul_count + han_count + cjk_punct_count + half_kata_count;
    if script_hits == 0 || (mb_count == 0 && half_kata_count == 0) {
        return None;
    }

    // Without unmistakable Kana/Hangul/CJK punctuation, be very conservative against Win-1256.
    let unmistakable = kana_count + hangul_count + cjk_punct_count;
    if unmistakable == 0 {
        if has_persian_specific || odd_run_count > 0 {
            return None;
        }
        if win1256_strong * 2 >= mb_count * 3 && han_count < 6 {
            return None;
        }
    }

    // Strong tie-breaker bonuses matching real script expectations.
    if enc == Encoding::ShiftJis && kana_count > 0 {
        score += 6;
    }
    if enc == Encoding::EucJp && kana_count > 0 {
        score += 8;
    }
    if enc == Encoding::EucKr && hangul_count > 0 && hangul_count >= han_count.saturating_mul(2) {
        score += 8;
    }

    if score >= 8 { Some(score) } else { None }
}
