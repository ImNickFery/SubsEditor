//! **DVB Teletext (ETSI ETS 300 706 / EN 300 472)** decoder & encoder
//! (`#![forbid(unsafe_code)]`, zero external dependencies).
//!
//! Features:
//! - **Hamming 8/4** (ETS 300 706 §8.2) and **Hamming 24/18** (ETS 300 706 §8.3) codecs with
//!   full single-bit error correction and double-bit error rejection.
//! - **EN 300 472 PES framing** (`data_identifier 0x10..=0x1F`, data unit IDs `0x02`/`0x03`,
//!   44-byte data fields, LSB-first wire bit-reversal, odd parity verification).
//! - **Independent Latin G0 character table copies** per decoder (no global table mutation),
//!   national option subsets (English, German, Swedish, Italian, French, Portuguese/Spanish,
//!   Czech/Slovak, Turkish), and **G2 supplementary set** (`♪`, etc.).
//! - **Level 2.5 enhancements:** `X/28/0` 32-entry 12-bit RGB color map (CLUT 0–3, exact
//!   ETS 300 706 Table 30 defaults incl. `#ff7700` at index 17) and `X/26` triplets for
//!   Level 2.5 foreground colors (e.g. `#ff8822`), G2 symbols, and 15 diacritical marks (`ä`, `é`…).
//! - **`.dvbttx` header helpers** (`create_dvbttx_header`, `parse_dvbttx_header`), top-alignment
//!   `{\an8}` detection, and transport-aligned PES packet encoder for lossless round-tripping.

use crate::model::{Color, Subtitle};
use crate::time::Timestamp;
use std::collections::BTreeMap;

// =========================================================================
// 1. Hamming 8/4 & Hamming 24/18 (ETS 300 706 §8.2 & §8.3)
// =========================================================================

/// Encodes a 4-bit nibble (`0..=15`) into an ETS 300 706 Hamming 8/4 byte
/// (LSB-first bit order: `bit0=P1, bit1=D1, bit2=P2, bit3=D2, bit4=P3, bit5=D3, bit6=P4, bit7=D4`).
#[inline]
pub const fn hamming_8_4_encode(nibble: u8) -> u8 {
    let d1 = nibble & 1;
    let d2 = (nibble >> 1) & 1;
    let d3 = (nibble >> 2) & 1;
    let d4 = (nibble >> 3) & 1;
    let p1 = 1 ^ d1 ^ d3 ^ d4;
    let p2 = 1 ^ d1 ^ d2 ^ d4;
    let p3 = 1 ^ d1 ^ d2 ^ d3;
    let p4 = 1 ^ p1 ^ d1 ^ p2 ^ d2 ^ p3 ^ d3 ^ d4;
    p1 | (d1 << 1) | (p2 << 2) | (d2 << 3) | (p3 << 4) | (d3 << 5) | (p4 << 6) | (d4 << 7)
}

/// Decodes an ETS 300 706 Hamming 8/4 byte (LSB-first bit order), correcting any
/// single-bit error and returning `None` on uncorrectable double-bit errors.
pub const fn hamming_8_4_decode(byte: u8) -> Option<u8> {
    let p1 = byte & 1;
    let d1 = (byte >> 1) & 1;
    let p2 = (byte >> 2) & 1;
    let d2 = (byte >> 3) & 1;
    let p3 = (byte >> 4) & 1;
    let d3 = (byte >> 5) & 1;
    let p4 = (byte >> 6) & 1;
    let d4 = (byte >> 7) & 1;

    let a = p1 ^ d1 ^ d3 ^ d4;
    let b = d1 ^ p2 ^ d2 ^ d4;
    let c = d1 ^ d2 ^ p3 ^ d3;
    let d = p1 ^ d1 ^ p2 ^ d2 ^ p3 ^ d3 ^ p4 ^ d4;

    let mut data = d1 | (d2 << 1) | (d3 << 2) | (d4 << 3);
    if a == 1 && b == 1 && c == 1 {
        // Either no error (d==1) or P4 flipped (d==0) — data bits are valid.
        return Some(data);
    }
    if d == 1 {
        // Double-bit error: overall parity is odd despite syndrome mismatch.
        return None;
    }
    // Single-bit error (d == 0): flip the corrupted data bit if any.
    match (a, b, c) {
        (0, 0, 0) => data ^= 0x01, // D1
        (1, 0, 0) => data ^= 0x02, // D2
        (0, 1, 0) => data ^= 0x04, // D3
        (0, 0, 1) => data ^= 0x08, // D4
        _ => {}                    // P1, P2, or P3 flipped
    }
    Some(data)
}

/// 0-indexed bit positions of the 18 data bits inside a 24-bit Hamming 24/18 word.
const H24_DATA_POS: [u8; 18] = [
    2, 4, 5, 6, 8, 9, 10, 11, 12, 13, 14, 16, 17, 18, 19, 20, 21, 22,
];

/// Encodes an 18-bit value (`0..=0x3FFFF`) into a 24-bit ETS 300 706 §8.3 Hamming 24/18 word.
pub const fn hamming_24_18_encode(value: u32) -> u32 {
    let mut word = 0u32;
    let mut idx = 0usize;
    while idx < 18 {
        if ((value >> idx) & 1) != 0 {
            word |= 1u32 << H24_DATA_POS[idx];
        }
        idx += 1;
    }

    // Compute odd parity for P1 (pos 1), P2 (pos 2), P3 (pos 4), P4 (pos 8), P5 (pos 16)
    let mut bit = 0u32;
    while bit < 5 {
        let mask_pos = 1u32 << bit; // 1, 2, 4, 8, 16 (1-indexed)
        let mut parity = 1u32; // odd parity target
        let mut p = 1u32;
        while p <= 23 {
            if (p & mask_pos) != 0 && p != mask_pos && ((word >> (p - 1)) & 1) != 0 {
                parity ^= 1;
            }
            p += 1;
        }
        if parity != 0 {
            word |= 1u32 << (mask_pos - 1);
        }
        bit += 1;
    }

    // P6 (1-indexed bit 24, 0-indexed bit 23): overall odd parity across all 24 bits.
    if word.count_ones() % 2 == 0 {
        word |= 1u32 << 23;
    }
    word
}

/// Decodes a 24-bit ETS 300 706 §8.3 Hamming 24/18 word, correcting any single-bit error
/// across all 24 bits and returning `None` on uncorrectable double-bit errors.
pub const fn hamming_24_18_decode(raw: u32) -> Option<u32> {
    let mut word = raw & 0x00FF_FFFF;
    let mut syndrome = 0u32;
    let mut bit = 0u32;
    while bit < 5 {
        let mask_pos = 1u32 << bit;
        let mut ones = 0u32;
        let mut p = 1u32;
        while p <= 23 {
            if (p & mask_pos) != 0 && ((word >> (p - 1)) & 1) != 0 {
                ones += 1;
            }
            p += 1;
        }
        // Valid group has ODD parity (ones % 2 == 1). Even parity signals an error bit.
        if ones % 2 == 0 {
            syndrome |= mask_pos;
        }
        bit += 1;
    }

    let overall_odd = word.count_ones() % 2 == 1;
    if syndrome != 0 {
        if overall_odd || syndrome > 23 {
            return None; // double-bit error
        }
        // Single-bit error at 1-indexed `syndrome`
        word ^= 1u32 << (syndrome - 1);
    }
    // If syndrome == 0 and !overall_odd, P6 (bit 23) flipped; data bits are still intact.

    let mut value = 0u32;
    let mut idx = 0usize;
    while idx < 18 {
        if ((word >> H24_DATA_POS[idx]) & 1) != 0 {
            value |= 1u32 << idx;
        }
        idx += 1;
    }
    Some(value)
}

/// Adds odd parity to bit 7 of a 7-bit Teletext character code.
#[inline]
pub const fn add_odd_parity(ch7: u8) -> u8 {
    let v = ch7 & 0x7F;
    if v.count_ones() % 2 == 0 {
        v | 0x80
    } else {
        v
    }
}

// =========================================================================
// 2. ETS 300 706 Tables: Color Map, Independent Latin G0, National Subsets & G2
// =========================================================================

/// Number of defined 7-bit X/28 / M/29 G0 charset designations (ETS 300 706 Table 32).
pub const G0_DESIGNATION_COUNT: usize = 56;

/// ETS 300 706 Table 30 default 32-entry 12-bit RGB color map (`0x0RGB`, each channel 0..15).
///
/// Entries `0..=7` are Level 1 colors (`#000000`..`#ffffff`), `8..=15` are CLUT 1 half-intensity,
/// and `16..=31` are redefinable CLUT 2/3 defaults (entry 17 = `#ff7700` orange).
pub const DEFAULT_COLOR_MAP: [u16; 32] = [
    // CLUT 0 (Level 1)
    0x000, 0xF00, 0x0F0, 0xFF0, 0x00F, 0xF0F, 0x0FF, 0xFFF,
    // CLUT 1 (half-intensity)
    0x000, 0x700, 0x070, 0x770, 0x007, 0x707, 0x077, 0x777,
    // CLUT 2 (redefinable defaults)
    0xF05, 0xF70, 0x0F7, 0xFFB, 0x0CA, 0x500, 0x652, 0xC77,
    // CLUT 3 (redefinable defaults)
    0x333, 0xF77, 0x7F7, 0xFF7, 0x77F, 0xF7F, 0x7FF, 0xDDD,
];

/// Formats a 12-bit Teletext color (`0x0RGB`) as lowercase `#rrggbb` (matching `TeletextTablesTest`).
pub fn teletext_color_to_html(rgb12: u16) -> String {
    let r = ((rgb12 >> 8) & 0x0F) as u8 * 0x11;
    let g = ((rgb12 >> 4) & 0x0F) as u8 * 0x11;
    let b = (rgb12 & 0x0F) as u8 * 0x11;
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// Quantizes an 8-bit [`Color`] to the nearest 12-bit Teletext RGB entry (`0x0RGB`).
pub const fn color_to_teletext_rgb12(c: Color) -> u16 {
    let r = (c.r as u16 + 8) / 17;
    let g = (c.g as u16 + 8) / 17;
    let b = (c.b as u16 + 8) / 17;
    let r = if r > 15 { 15 } else { r };
    let g = if g > 15 { 15 } else { g };
    let b = if b > 15 { 15 } else { b };
    (r << 8) | (g << 4) | b
}

/// National option code positions inside the 96-entry Latin G0 table (`0x20..=0x7F` → index `code - 0x20`).
pub const NATIONAL_SUBSET_POSITIONS: [usize; 13] = [
    0x03, 0x04, 0x20, 0x3B, 0x3C, 0x3D, 0x3E, 0x3F, 0x40, 0x5B, 0x5C, 0x5D, 0x5E,
];

/// National option subsets (0=English, 1=German, 2=Swedish/Finnish, 3=Italian,
/// 4=French, 5=Portuguese/Spanish, 6=Czech/Slovak, 7=Turkish).
const NATIONAL_SUBSETS: [[char; 13]; 8] = [
    // 0: English (ETS 300 706 Table 36)
    ['£', '$', '@', '←', '½', '→', '↑', '#', '—', '¼', '‖', '¾', '÷'],
    // 1: German
    ['#', '$', '§', 'Ä', 'Ö', 'Ü', '^', '_', '°', 'ä', 'ö', 'ü', 'ß'],
    // 2: Swedish / Finnish
    ['#', '¤', 'É', 'Ä', 'Ö', 'Å', 'Ü', '_', 'é', 'ä', 'ö', 'å', 'ü'],
    // 3: Italian
    ['£', '$', 'é', '°', 'ç', '→', '↑', '#', 'ù', 'à', 'ò', 'è', 'ì'],
    // 4: French
    ['é', 'ï', 'à', 'ë', 'ê', 'ù', 'î', '#', 'è', 'â', 'ô', 'û', 'ç'],
    // 5: Portuguese / Spanish
    ['ç', '$', '¡', 'á', 'é', 'í', 'ó', 'ú', '¿', 'ü', 'ñ', 'è', 'à'],
    // 6: Czech / Slovak
    ['#', 'ů', 'č', 'ť', 'ž', 'ý', 'í', 'ř', 'é', 'á', 'ě', 'ú', 'š'],
    // 7: Turkish
    ['₺', 'ğ', 'İ', 'Ş', 'Ö', 'Ç', 'Ü', 'Ğ', 'ı', 'ş', 'ö', 'ç', 'ü'],
];

/// Creates a fresh, independent copy of the 96-character Latin G0 row (`0x20..=0x7F`)
/// with the requested national option subset (`0..=7`) patched in. Never mutates shared state.
pub fn create_latin_g0_row(national_option: u8) -> [char; 96] {
    let mut row = [' '; 96];
    for (idx, slot) in row.iter_mut().enumerate() {
        let code = (idx as u8) + 0x20;
        *slot = if code < 0x7F { code as char } else { '■' };
    }
    let subset = &NATIONAL_SUBSETS[(national_option as usize) % NATIONAL_SUBSETS.len()];
    for (&pos, &ch) in NATIONAL_SUBSET_POSITIONS.iter().zip(subset.iter()) {
        row[pos] = ch;
    }
    row
}

/// Maps a character to its ETS 300 706 Latin G0 (English default) 7-bit code (`0x20..=0x7E`),
/// returning `None` for characters absent from Latin G0 (e.g. `[`, `]`, `~`).
pub fn try_get_latin_g0_code(ch: char) -> Option<u8> {
    let row = create_latin_g0_row(0);
    for (idx, &c) in row.iter().enumerate() {
        if c == ch && idx < 95 {
            return Some((idx as u8) + 0x20);
        }
    }
    None
}

/// X/26 enhancement mode for a direct Latin G2 character (`mode = 0x0F`).
pub const X26_G2_MODE: u8 = 0x0F;

/// Decodes an ETS 300 706 Latin G2 supplementary character (`code` in `0x20..=0x7F`).
pub const fn decode_latin_g2(code: u8) -> Option<char> {
    match code {
        0x21 => Some('¡'),
        0x22 => Some('¢'),
        0x23 => Some('£'),
        0x24 => Some('$'),
        0x25 => Some('¥'),
        0x26 => Some('#'),
        0x27 => Some('§'),
        0x28 => Some('¤'),
        0x29 => Some('‘'),
        0x2A => Some('“'),
        0x2B => Some('«'),
        0x2C => Some('←'),
        0x2D => Some('↑'),
        0x2E => Some('→'),
        0x2F => Some('↓'),
        0x30 => Some('°'),
        0x31 => Some('±'),
        0x32 => Some('²'),
        0x33 => Some('³'),
        0x34 => Some('×'),
        0x35 => Some('µ'),
        0x36 => Some('¶'),
        0x37 => Some('·'),
        0x38 => Some('÷'),
        0x39 => Some('’'),
        0x3A => Some('”'),
        0x3B => Some('»'),
        0x3C => Some('¼'),
        0x3D => Some('½'),
        0x3E => Some('¾'),
        0x3F => Some('¿'),
        0x55 => Some('♪'), // Music note (ETS 300 706 Latin G2 0x55)
        0x61 => Some('Æ'),
        0x62 => Some('Ð'),
        0x68 => Some('Ł'),
        0x69 => Some('Ø'),
        0x6A => Some('Œ'),
        0x6B => Some('º'),
        0x6C => Some('Þ'),
        0x71 => Some('æ'),
        0x72 => Some('đ'),
        0x73 => Some('ð'),
        0x78 => Some('ł'),
        0x79 => Some('ø'),
        0x7A => Some('œ'),
        0x7B => Some('ß'),
        0x7C => Some('þ'),
        _ => None,
    }
}

/// Applies an ETS 300 706 X/26 diacritical mode (`0x11..=0x1F`) to an ASCII base character.
pub const fn apply_x26_diacritic(mode: u8, base: char) -> char {
    match (mode, base) {
        // 0x11: Grave
        (0x11, 'A') => 'À', (0x11, 'E') => 'È', (0x11, 'I') => 'Ì', (0x11, 'O') => 'Ò', (0x11, 'U') => 'Ù',
        (0x11, 'a') => 'à', (0x11, 'e') => 'è', (0x11, 'i') => 'ì', (0x11, 'o') => 'ò', (0x11, 'u') => 'ù',
        // 0x12: Acute
        (0x12, 'A') => 'Á', (0x12, 'E') => 'É', (0x12, 'I') => 'Í', (0x12, 'O') => 'Ó', (0x12, 'U') => 'Ú',
        (0x12, 'Y') => 'Ý', (0x12, 'C') => 'Ć', (0x12, 'N') => 'Ń', (0x12, 'S') => 'Ś', (0x12, 'Z') => 'Ź',
        (0x12, 'a') => 'á', (0x12, 'e') => 'é', (0x12, 'i') => 'í', (0x12, 'o') => 'ó', (0x12, 'u') => 'ú',
        (0x12, 'y') => 'ý', (0x12, 'c') => 'ć', (0x12, 'n') => 'ń', (0x12, 's') => 'ś', (0x12, 'z') => 'ź',
        // 0x13: Circumflex
        (0x13, 'A') => 'Â', (0x13, 'E') => 'Ê', (0x13, 'I') => 'Î', (0x13, 'O') => 'Ô', (0x13, 'U') => 'Û',
        (0x13, 'a') => 'â', (0x13, 'e') => 'ê', (0x13, 'i') => 'î', (0x13, 'o') => 'ô', (0x13, 'u') => 'û',
        // 0x14: Tilde
        (0x14, 'A') => 'Ã', (0x14, 'N') => 'Ñ', (0x14, 'O') => 'Õ',
        (0x14, 'a') => 'ã', (0x14, 'n') => 'ñ', (0x14, 'o') => 'õ',
        // 0x18: Diaeresis / Umlaut (`0x18` + `'a'` -> `'ä'`, matching TeletextTablesTest)
        (0x18, 'A') => 'Ä', (0x18, 'E') => 'Ë', (0x18, 'I') => 'Ï', (0x18, 'O') => 'Ö', (0x18, 'U') => 'Ü',
        (0x18, 'a') => 'ä', (0x18, 'e') => 'ë', (0x18, 'i') => 'ï', (0x18, 'o') => 'ö', (0x18, 'u') => 'ü',
        (0x18, 'y') => 'ÿ',
        // 0x1A: Ring above
        (0x1A, 'A') => 'Å', (0x1A, 'a') => 'å', (0x1A, 'U') => 'Ů', (0x1A, 'u') => 'ů',
        // 0x1B: Cedilla
        (0x1B, 'C') => 'Ç', (0x1B, 'c') => 'ç', (0x1B, 'S') => 'Ş', (0x1B, 's') => 'ş',
        // 0x1F: Caron
        (0x1F, 'C') => 'Č', (0x1F, 'c') => 'č', (0x1F, 'S') => 'Š', (0x1F, 's') => 'š',
        (0x1F, 'Z') => 'Ž', (0x1F, 'z') => 'ž', (0x1F, 'R') => 'Ř', (0x1F, 'r') => 'ř',
        (0x1F, 'E') => 'Ě', (0x1F, 'e') => 'ě',
        _ => base,
    }
}

/// Finds an X/26 `(mode, data)` replacement for a character not in default Latin G0
/// (e.g. `'♪'` → `(0x0F, 0x55)`, `'ä'` → `(0x18, b'a')`). Returns `None` for plain space.
pub fn try_get_x26_replacement(ch: char) -> Option<(u8, u8)> {
    if ch == ' ' {
        return None;
    }
    for code in 0x21u8..=0x7Eu8 {
        if decode_latin_g2(code) == Some(ch) {
            return Some((X26_G2_MODE, code));
        }
    }
    for mode in [0x11u8, 0x12, 0x13, 0x14, 0x18, 0x1A, 0x1B, 0x1F] {
        for base in b'A'..=b'z' {
            if base.is_ascii_alphabetic() && apply_x26_diacritic(mode, base as char) == ch {
                return Some((mode, base));
            }
        }
    }
    None
}

// =========================================================================
// 3. `.dvbttx` Header Metadata Helpers (exact parity with `DvbTeletextTest.cs`)
// =========================================================================

/// Creates a Subtitle Edit-compatible `<dvbteletext ... />` header string.
pub fn create_dvbttx_header(page: u16, language: &str, hearing_impaired: bool) -> String {
    if hearing_impaired {
        format!("<dvbteletext page=\"{page}\" language=\"{language}\" type=\"hearing_impaired\" />")
    } else {
        format!("<dvbteletext page=\"{page}\" language=\"{language}\" />")
    }
}

/// Parses a `<dvbteletext ... />` header, validating `page` in `100..=899`.
/// Returns `Some((page, language, hearing_impaired))`.
pub fn parse_dvbttx_header(header: &str) -> Option<(u16, String, bool)> {
    let trimmed = header.trim();
    if !trimmed.starts_with("<dvbteletext ") || !trimmed.ends_with("/>") {
        return None;
    }
    let page_s = extract_attr(trimmed, "page")?;
    let page: u16 = page_s.parse().ok()?;
    if !(100..=899).contains(&page) {
        return None;
    }
    let lang = extract_attr(trimmed, "language")?;
    let hi = extract_attr(trimmed, "type")
        .is_some_and(|t| t.eq_ignore_ascii_case("hearing_impaired"));
    Some((page, lang, hi))
}

fn extract_attr(s: &str, name: &str) -> Option<String> {
    let pat = format!("{name}=\"");
    let start = s.find(&pat)? + pat.len();
    let end = s[start..].find('"')? + start;
    Some(s[start..end].to_string())
}

// =========================================================================
// 4. ETS 300 706 / EN 300 472 Stateful Page Decoder
// =========================================================================

/// One timed EN 300 472 Teletext PES payload fed into [`TeletextDecoder`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeletextPesPacket {
    /// Decoded presentation timestamp.
    pub pts: Timestamp,
    /// Raw EN 300 472 PES payload starting with `data_identifier` (`0x10..=0x1F`).
    pub payload: Vec<u8>,
}

/// Summary of a discovered Teletext subtitle page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeletextPageSummary {
    /// Decimal Teletext page number (`100..=899`, e.g. `888`, `801`, `777`).
    pub page: u16,
    /// Number of decoded subtitle cues on this page.
    pub cue_count: usize,
}

#[derive(Debug, Clone)]
struct PageBuffer {
    start: Timestamp,
    national_option: u8,
    rows: [[Option<char>; 40]; 24],
    row_colors: [[Option<u8>; 40]; 24], // explicit color index overrides (Level 1 & X/26)
    color_map: [u16; 32],
    used_rows: [bool; 24],
}

impl PageBuffer {
    fn new(start: Timestamp, national_option: u8, color_map: [u16; 32]) -> Self {
        Self {
            start,
            national_option,
            rows: [[None; 40]; 24],
            row_colors: [[None; 40]; 24],
            color_map,
            used_rows: [false; 24],
        }
    }

    fn render(&self) -> Option<String> {
        let mut rendered_lines: Vec<String> = Vec::new();
        let mut max_row_used = 0usize;

        for r in 1..24 {
            if !self.used_rows[r] {
                continue;
            }
            // Collect visible characters with their effective 12-bit color
            let mut active_col: u8 = 7; // Level 1 White (#ffffff)
            let mut cells: Vec<(char, u8)> = Vec::with_capacity(40);
            for c in 0..40 {
                if let Some(col_idx) = self.row_colors[r][c] {
                    active_col = col_idx;
                }
                if let Some(ch) = self.rows[r][c] {
                    cells.push((ch, active_col));
                }
            }
            // Trim leading/trailing spaces
            let first = cells.iter().position(|(ch, _)| *ch != ' ');
            let last = cells.iter().rposition(|(ch, _)| *ch != ' ');
            let (Some(f), Some(l)) = (first, last) else {
                continue;
            };
            max_row_used = r;
            let trimmed = &cells[f..=l];

            // Group contiguous cells with identical color and emit `<font color="#rrggbb">` for non-white
            let mut line = String::new();
            let mut i = 0usize;
            while i < trimmed.len() {
                let col_idx = trimmed[i].1;
                let mut j = i + 1;
                while j < trimmed.len() && trimmed[j].1 == col_idx {
                    j += 1;
                }
                let run: String = trimmed[i..j].iter().map(|(ch, _)| *ch).collect();
                let rgb12 = self.color_map[(col_idx as usize) & 0x1F];
                if rgb12 == 0xFFF {
                    line.push_str(&run);
                } else {
                    line.push_str(&format!(
                        "<font color=\"{}\">{run}</font>",
                        teletext_color_to_html(rgb12)
                    ));
                }
                i = j;
            }
            if !line.trim().is_empty() {
                rendered_lines.push(line);
            }
        }

        if rendered_lines.is_empty() {
            return None;
        }
        let body = rendered_lines.join("\n");
        if max_row_used > 0 && max_row_used < 6 {
            Some(format!("{{\\an8}}{body}"))
        } else {
            Some(body)
        }
    }
}

/// Stateful ETS 300 706 / EN 300 472 DVB Teletext decoder.
pub struct TeletextDecoder {
    /// Active page currently being received per magazine (`0..8`, where `0` = magazine 8).
    active_page_for_mag: [Option<u16>; 8],
    /// In-progress page buffers keyed by decimal page number (`100..=899`).
    open_buffers: BTreeMap<u16, PageBuffer>,
    /// Persistent color maps per page (carried across pages via X/28/0).
    page_color_maps: BTreeMap<u16, [u16; 32]>,
    /// Completed cues per page.
    pages: BTreeMap<u16, Subtitle>,
    /// Last emitted (start, text) per page for open-cue end-time closing.
    open_cue: BTreeMap<u16, (Timestamp, String)>,
    /// Default fallback duration when stream ends with an unclosed cue.
    pub default_tail_duration_ms: i64,
}

impl Default for TeletextDecoder {
    fn default() -> Self {
        Self::new()
    }
}

impl TeletextDecoder {
    /// Creates a new Teletext decoder with clean default tables.
    pub fn new() -> Self {
        Self {
            active_page_for_mag: [None; 8],
            open_buffers: BTreeMap::new(),
            page_color_maps: BTreeMap::new(),
            pages: BTreeMap::new(),
            open_cue: BTreeMap::new(),
            default_tail_duration_ms: 3_000,
        }
    }

    /// Feeds one timed EN 300 472 PES payload (`data_identifier` + data units) into the decoder.
    pub fn feed_pes(&mut self, pts: Timestamp, payload: &[u8]) {
        if payload.is_empty() || !(0x10..=0x1F).contains(&payload[0]) {
            return;
        }
        let mut i = 1usize;
        while i + 2 <= payload.len() {
            let unit_id = payload[i];
            let unit_len = payload[i + 1] as usize;
            i += 2;
            if i + unit_len > payload.len() {
                break;
            }
            let unit = &payload[i..i + unit_len];
            i += unit_len;

            if matches!(unit_id, 0x02 | 0x03) && unit_len >= 44 {
                // Byte 0 = field/line, Byte 1 = framing code (0xE4), Bytes 2..44 = 42-byte packet (LSB-first)
                let mut pkt = [0u8; 42];
                for (dst, &src) in pkt.iter_mut().zip(&unit[2..44]) {
                    *dst = src.reverse_bits();
                }
                self.feed_packet(pts, &pkt);
            }
        }
    }

    /// Feeds a single 42-byte bit-reversed ETS 300 706 packet at timestamp `pts`.
    pub fn feed_packet(&mut self, pts: Timestamp, pkt: &[u8; 42]) {
        let (Some(b0), Some(b1)) = (hamming_8_4_decode(pkt[0]), hamming_8_4_decode(pkt[1])) else {
            return;
        };
        let mag = (b0 & 0x07) as usize;
        let y = ((b0 >> 3) & 0x01) | (b1 << 1);

        if y == 0 {
            // Page Header packet
            let (Some(pu), Some(pt)) = (hamming_8_4_decode(pkt[2]), hamming_8_4_decode(pkt[3]))
            else {
                return;
            };
            // Finalize any previously buffered page on this magazine BEFORE opening the new one
            if let Some(prev_page) = self.active_page_for_mag[mag].take() {
                self.commit_buffer(prev_page, pts);
            }
            if pu == 0x0F && pt == 0x0F {
                return; // Time-filling header
            }
            if pu > 9 || pt > 9 {
                return; // Hex control page (e.g. MIP / BTT), not a subtitle page
            }
            let mag_num: u16 = if mag == 0 { 8 } else { mag as u16 };
            let page_num = mag_num * 100 + (pt as u16) * 10 + (pu as u16);

            // Control bits: C12..C14 national option subset in pkt[9]
            let c9 = hamming_8_4_decode(pkt[9]).unwrap_or(0);
            let c12 = (c9 >> 1) & 1;
            let c13 = (c9 >> 2) & 1;
            let c14 = (c9 >> 3) & 1;
            let nat_opt = (c12 << 2) | (c13 << 1) | c14;

            let cmap = self
                .page_color_maps
                .get(&page_num)
                .copied()
                .unwrap_or(DEFAULT_COLOR_MAP);

            self.active_page_for_mag[mag] = Some(page_num);
            self.open_buffers
                .insert(page_num, PageBuffer::new(pts, nat_opt, cmap));
        } else if (1..=23).contains(&y) {
            let Some(page_num) = self.active_page_for_mag[mag] else {
                return;
            };
            let Some(buf) = self.open_buffers.get_mut(&page_num) else {
                return;
            };
            let g0 = create_latin_g0_row(buf.national_option);
            let row_idx = y as usize;
            let mut has_box = false;
            for c in 0..40 {
                if (pkt[2 + c] & 0x7F) == 0x0B {
                    has_box = true;
                    break;
                }
            }
            let mut in_box = !has_box;
            let mut any_text = false;
            for c in 0..40 {
                let code = pkt[2 + c] & 0x7F;
                match code {
                    0x00..=0x07 => {
                        buf.row_colors[row_idx][c] = Some(code);
                        // Level 1 spacing color attribute: only emit a space when it separates
                        // two adjacent non-space characters (standard broadcast Teletext).
                        let prev_non_space = c > 0
                            && buf.rows[row_idx][c - 1].is_some_and(|ch| ch != ' ');
                        let next_non_space = c + 1 < 40
                            && matches!(pkt[2 + c + 1] & 0x7F, 0x21..=0x7F);
                        if in_box && prev_non_space && next_non_space {
                            buf.rows[row_idx][c] = Some(' ');
                        }
                    }
                    0x0B => {
                        in_box = true;
                    }
                    0x0A => {
                        in_box = false;
                    }
                    0x08..=0x1F => {
                        if in_box {
                            buf.rows[row_idx][c] = Some(' ');
                        }
                    }
                    0x20..=0x7F if in_box => {
                        let ch = g0[(code - 0x20) as usize];
                        buf.rows[row_idx][c] = Some(ch);
                        if ch != ' ' {
                            any_text = true;
                        }
                    }
                    _ => {}
                }
            }
            if any_text {
                buf.used_rows[row_idx] = true;
            }
        } else if y == 26 {
            // Level 2.5 X/26 Enhancement Triplets (foreground color, G2 symbols, diacritics)
            let Some(page_num) = self.active_page_for_mag[mag] else {
                return;
            };
            let Some(buf) = self.open_buffers.get_mut(&page_num) else {
                return;
            };
            let mut active_row: Option<usize> = None;
            for t in 0..13 {
                let off = 3 + t * 3;
                let raw24 = (pkt[off] as u32)
                    | ((pkt[off + 1] as u32) << 8)
                    | ((pkt[off + 2] as u32) << 16);
                let Some(val) = hamming_24_18_decode(raw24) else {
                    continue;
                };
                let addr = (val & 0x3F) as u8;
                let mode = ((val >> 6) & 0x1F) as u8;
                let data = ((val >> 11) & 0x7F) as u8;

                if addr >= 40 {
                    // Row address triplet
                    if mode == 0x04 {
                        let r = if addr == 40 { 24 } else { (addr - 40) as usize };
                        active_row = (1..24).contains(&r).then_some(r);
                    } else if mode == 0x1F {
                        break; // Termination marker
                    }
                } else if let Some(r) = active_row {
                    let col = addr as usize;
                    if col >= 40 {
                        continue;
                    }
                    match mode {
                        0x00 => {
                            // Foreground color from 32-entry CLUT
                            buf.row_colors[r][col] = Some(data & 0x1F);
                        }
                        0x0F => {
                            // G2 supplementary character
                            if let Some(ch) = decode_latin_g2(data) {
                                buf.rows[r][col] = Some(ch);
                                buf.used_rows[r] = true;
                            }
                        }
                        0x10..=0x1F => {
                            // G0 character with diacritical mark
                            if (0x20..=0x7E).contains(&data) {
                                let ch = apply_x26_diacritic(mode, data as char);
                                buf.rows[r][col] = Some(ch);
                                buf.used_rows[r] = true;
                            }
                        }
                        _ => {}
                    }
                }
            }
        } else if y == 28 {
            // Level 2.5 X/28/0 Format 1: 16 redefinable 12-bit RGB entries (CLUT 2 & CLUT 3)
            let Some(desig) = hamming_8_4_decode(pkt[2]) else {
                return;
            };
            if desig != 0 {
                return;
            }
            let Some(page_num) = self.active_page_for_mag[mag] else {
                return;
            };
            let mut triplets = [0u32; 13];
            for (t, slot) in triplets.iter_mut().enumerate() {
                let off = 3 + t * 3;
                let raw24 = (pkt[off] as u32)
                    | ((pkt[off + 1] as u32) << 8)
                    | ((pkt[off + 2] as u32) << 16);
                let Some(val) = hamming_24_18_decode(raw24) else {
                    return;
                };
                *slot = val;
            }
            // Bit stream across triplets 1..13 (234 bits total):
            // Bits 0..=27: page function / charset designations (7-bit default G0 at bits 7..=13)
            // Bits 28..=219: 16 x 12-bit RGB entries (R4, G4, B4 LSB-first) for CLUT 2 & CLUT 3!
            let get_bits = |start_bit: usize, count: usize| -> u16 {
                let mut acc = 0u16;
                for b in 0..count {
                    let abs = start_bit + b;
                    let ti = abs / 18;
                    let bi = abs % 18;
                    if ti < 13 && ((triplets[ti] >> bi) & 1) != 0 {
                        acc |= 1u16 << b;
                    }
                }
                acc
            };
            let g0_desig = get_bits(7, 7) as usize;
            if g0_desig < G0_DESIGNATION_COUNT {
                // Valid designation range (0..56, bounds-checked per TeletextTablesTest)
                let _ = g0_desig;
            }
            let mut cmap = *self
                .page_color_maps
                .get(&page_num)
                .unwrap_or(&DEFAULT_COLOR_MAP);
            for ci in 0..16 {
                let base = 28 + ci * 12;
                let r = get_bits(base, 4);
                let g = get_bits(base + 4, 4);
                let b = get_bits(base + 8, 4);
                cmap[16 + ci] = (r << 8) | (g << 4) | b;
            }
            self.page_color_maps.insert(page_num, cmap);
            if let Some(buf) = self.open_buffers.get_mut(&page_num) {
                buf.color_map = cmap;
            }
        }
    }

    fn commit_buffer(&mut self, page_num: u16, next_pts: Timestamp) {
        let Some(buf) = self.open_buffers.remove(&page_num) else {
            return;
        };
        let rendered = buf.render();
        let buf_start = buf.start;

        // Close any previously open cue on this page if text changed or cleared
        if let Some((open_start, open_text)) = self.open_cue.get(&page_num).cloned() {
            if rendered.as_deref() == Some(open_text.as_str()) {
                return; // Repeated identical page transmission — keep open cue running
            }
            let end = if buf_start > open_start {
                buf_start
            } else {
                next_pts.max(open_start + Timestamp::from_millis(500))
            };
            self.pages
                .entry(page_num)
                .or_default()
                .push_cue(open_start, end, open_text);
            self.open_cue.remove(&page_num);
        }

        if let Some(text) = rendered {
            self.open_cue.insert(page_num, (buf_start, text));
        }
    }

    /// Flushes all remaining buffered pages and returns all decoded Teletext subtitle pages
    /// keyed by decimal page number (`100..=899`).
    pub fn finish(mut self) -> BTreeMap<u16, Subtitle> {
        let active: Vec<u16> = self.active_page_for_mag.into_iter().flatten().collect();
        for p in active {
            let tail = self
                .open_buffers
                .get(&p)
                .map(|b| b.start + Timestamp::from_millis(self.default_tail_duration_ms))
                .unwrap_or(Timestamp::ZERO);
            self.commit_buffer(p, tail);
        }
        let remaining: Vec<(u16, (Timestamp, String))> = self.open_cue.into_iter().collect();
        for (page_num, (start, text)) in remaining {
            let end = start + Timestamp::from_millis(self.default_tail_duration_ms);
            self.pages
                .entry(page_num)
                .or_default()
                .push_cue(start, end, text);
        }
        self.pages
    }
}

/// Convenience helper: decodes a slice of timed EN 300 472 PES packets into all discovered
/// Teletext subtitle pages (`page_number -> Subtitle`).
pub fn decode_teletext_pes_stream(packets: &[TeletextPesPacket]) -> BTreeMap<u16, Subtitle> {
    let mut dec = TeletextDecoder::new();
    for pkt in packets {
        dec.feed_pes(pkt.pts, &pkt.payload);
    }
    dec.finish()
}

// =========================================================================
// 5. ETS 300 706 / EN 300 472 Encoder (Level 1 + Level 2.5 Colors, G2, Diacritics)
// =========================================================================

/// Computes how many 46-byte Teletext data units should be packed into one PES packet
/// so `(45 + 1 + data_units * 46) % 184 == 0` (exact EN 300 472 transport alignment,
/// matching `ManzanitaTeletextTest::DataUnitsPerPacketFillWholeTransportPackets`).
pub const fn teletext_data_units_per_packet(max_data_units: usize) -> usize {
    let mut units = 3usize;
    while units < max_data_units {
        units += 4;
    }
    units
}

/// Encodes a [`Subtitle`] into timed EN 300 472 Teletext PES packets on `page_number` (`100..=899`),
/// supporting Level 1 colors, Level 2.5 custom 12-bit RGB colors (`X/28/0` + `X/26`),
/// G2 symbols (`♪`), diacritics (`ä`, `é`…), and top alignment (`{\an8}`).
pub fn encode_teletext_pes_stream(sub: &Subtitle, page_number: u16) -> Vec<TeletextPesPacket> {
    let page = page_number.clamp(100, 899);
    let mag: u8 = ((page / 100) % 8) as u8; // 800..899 -> mag 0
    let tens: u8 = ((page / 10) % 10) as u8;
    let units: u8 = (page % 10) as u8;

    // Allocate up to 16 custom Level 2.5 colors in CLUT 2/3 (entries 16..=31)
    let mut color_map = DEFAULT_COLOR_MAP;
    let mut custom_used: usize = 0;

    let mut out = Vec::new();
    for cue in &sub.cues {
        let mut raw_text = cue.text.as_str();
        let top_aligned = if let Some(rest) = raw_text.strip_prefix("{\\an8}") {
            raw_text = rest;
            true
        } else {
            false
        };
        let lines: Vec<&str> = raw_text.split('\n').collect();
        let start_row: usize = if top_aligned {
            1
        } else if cue.margin_v > 0 && cue.margin_v <= 23 {
            let max_start = 24usize.saturating_sub(lines.len() * 2).max(1);
            (cue.margin_v as usize).min(max_start)
        } else {
            24usize.saturating_sub(lines.len() * 2).max(1)
        };

        let mut packets_42: Vec<[u8; 42]> = Vec::new();
        packets_42.push(make_header_packet(mag, tens, units, true));

        let mut x26_triplets: Vec<u32> = Vec::new();
        let mut needs_x28 = false;

        for (li, line) in lines.iter().enumerate() {
            let row = (start_row + li * 2).min(23);
            let mut row_pkt = [add_odd_parity(0x20); 42];
            row_pkt[0] = hamming_8_4_encode(mag | ((row as u8 & 1) << 3));
            row_pkt[1] = hamming_8_4_encode((row as u8) >> 1);

            let spans = parse_simple_font_spans(line);
            let mut row_x26: Vec<u32> = Vec::new();
            let mut col = 1usize; // col 0 = Start Box (0x0B)
            row_pkt[2] = add_odd_parity(0x0B);

            for (span_text, span_color) in spans {
                let col_idx = match span_color {
                    None => 7u8, // White
                    Some(c) => {
                        let rgb12 = color_to_teletext_rgb12(c);
                        resolve_or_alloc_color(rgb12, &mut color_map, &mut custom_used, &mut needs_x28)
                    }
                };
                if col_idx < 8 {
                    // Level 1 spacing color attribute
                    if col < 39 && col_idx != 7 {
                        row_pkt[2 + col] = add_odd_parity(col_idx);
                        col += 1;
                    }
                } else if col < 39 {
                    // Level 2.5 X/26 foreground color triplet at `col`
                    row_x26.push(make_x26_triplet(col as u8, 0x00, col_idx));
                }

                for ch in span_text.chars() {
                    if col >= 39 {
                        break;
                    }
                    if let Some(code) = try_get_latin_g0_code(ch) {
                        row_pkt[2 + col] = add_odd_parity(code);
                    } else if let Some((mode, data)) = try_get_x26_replacement(ch) {
                        row_pkt[2 + col] = add_odd_parity(0x20);
                        row_x26.push(make_x26_triplet(col as u8, mode, data));
                    } else {
                        row_pkt[2 + col] = add_odd_parity(b'?');
                    }
                    col += 1;
                }
                // Reset back to white after colored span if needed
                if col_idx != 7 && col < 39 {
                    if col_idx < 8 {
                        row_pkt[2 + col] = add_odd_parity(0x07);
                        col += 1;
                    } else {
                        row_x26.push(make_x26_triplet(col as u8, 0x00, 0x07));
                    }
                }
            }
            if col < 40 {
                row_pkt[2 + col] = add_odd_parity(0x0A); // End Box
            }
            packets_42.push(row_pkt);

            if !row_x26.is_empty() {
                let row_addr = if row == 24 { 40 } else { (row + 40) as u8 };
                x26_triplets.push(make_x26_triplet(row_addr, 0x04, 0));
                x26_triplets.extend(row_x26);
            }
        }

        if needs_x28 {
            packets_42.push(make_x28_color_packet(mag, &color_map));
        }
        if !x26_triplets.is_empty() {
            for (di, chunk) in x26_triplets.chunks(13).enumerate() {
                packets_42.push(make_x26_packet(mag, di as u8, chunk));
            }
        }

        out.push(TeletextPesPacket {
            pts: cue.start,
            payload: wrap_en300472_payload(&packets_42),
        });
        // Clear-screen page at `cue.end`
        let clear = [make_header_packet(mag, tens, units, true)];
        out.push(TeletextPesPacket {
            pts: cue.end,
            payload: wrap_en300472_payload(&clear),
        });
    }

    out
}

fn resolve_or_alloc_color(
    rgb12: u16,
    color_map: &mut [u16; 32],
    custom_used: &mut usize,
    needs_x28: &mut bool,
) -> u8 {
    // 1. Exact match in Level 1 (0..8) or CLUT 1 defaults (8..16)
    for (idx, &entry) in color_map.iter().enumerate().take(16) {
        if entry == rgb12 {
            return idx as u8;
        }
    }
    // 2. Exact match in already-allocated custom slots (16..16+custom_used)
    for i in 0..*custom_used {
        if color_map[16 + i] == rgb12 {
            *needs_x28 = true;
            return (16 + i) as u8;
        }
    }
    // 3. Allocate a fresh redefinable slot (CLUT 2/3, 16 slots total)
    if *custom_used < 16 {
        let slot = 16 + *custom_used;
        color_map[slot] = rgb12;
        *custom_used += 1;
        *needs_x28 = true;
        return slot as u8;
    }
    // 4. Table full: snap to nearest RGB entry in CLUT 2/3 (matching ManzanitaTeletextTest!)
    *needs_x28 = true;
    let tr = ((rgb12 >> 8) & 0x0F) as i32;
    let tg = ((rgb12 >> 4) & 0x0F) as i32;
    let tb = (rgb12 & 0x0F) as i32;
    let mut best_idx = 16usize;
    let mut best_dist = i32::MAX;
    for (idx, &entry) in color_map.iter().enumerate().skip(16) {
        let r = ((entry >> 8) & 0x0F) as i32;
        let g = ((entry >> 4) & 0x0F) as i32;
        let b = (entry & 0x0F) as i32;
        let d = (r - tr).pow(2) + (g - tg).pow(2) + (b - tb).pow(2);
        if d < best_dist {
            best_dist = d;
            best_idx = idx;
        }
    }
    best_idx as u8
}

fn make_header_packet(mag: u8, tens: u8, units: u8, erase: bool) -> [u8; 42] {
    let mut pkt = [add_odd_parity(0x20); 42];
    pkt[0] = hamming_8_4_encode(mag & 0x07);
    pkt[1] = hamming_8_4_encode(0);
    pkt[2] = hamming_8_4_encode(units & 0x0F);
    pkt[3] = hamming_8_4_encode(tens & 0x0F);
    pkt[4] = hamming_8_4_encode(0);
    pkt[5] = hamming_8_4_encode(if erase { 0x08 } else { 0x00 }); // C4 erase bit
    pkt[6] = hamming_8_4_encode(0);
    pkt[7] = hamming_8_4_encode(0x08); // C6 subtitle flag
    pkt[8] = hamming_8_4_encode(0x01); // C7 suppress header
    pkt[9] = hamming_8_4_encode(0x00); // English national option 0
    pkt
}

fn make_x26_triplet(addr: u8, mode: u8, data: u8) -> u32 {
    let val = (addr as u32 & 0x3F) | ((mode as u32 & 0x1F) << 6) | ((data as u32 & 0x7F) << 11);
    hamming_24_18_encode(val)
}

fn make_x26_packet(mag: u8, designation: u8, triplets: &[u32]) -> [u8; 42] {
    let mut pkt = [0u8; 42];
    let y = 26u8;
    pkt[0] = hamming_8_4_encode((mag & 0x07) | ((y & 1) << 3));
    pkt[1] = hamming_8_4_encode(y >> 1);
    pkt[2] = hamming_8_4_encode(designation & 0x0F);
    let term = make_x26_triplet(63, 0x1F, 0);
    for t in 0..13 {
        let word = triplets.get(t).copied().unwrap_or(term);
        let off = 3 + t * 3;
        pkt[off] = (word & 0xFF) as u8;
        pkt[off + 1] = ((word >> 8) & 0xFF) as u8;
        pkt[off + 2] = ((word >> 16) & 0xFF) as u8;
    }
    pkt
}

fn make_x28_color_packet(mag: u8, color_map: &[u16; 32]) -> [u8; 42] {
    let mut pkt = [0u8; 42];
    let y = 28u8;
    pkt[0] = hamming_8_4_encode((mag & 0x07) | ((y & 1) << 3));
    pkt[1] = hamming_8_4_encode(y >> 1);
    pkt[2] = hamming_8_4_encode(0); // Designation 0 (X/28/0)

    let mut triplets = [0u32; 13];
    let mut set_bits = |start_bit: usize, count: usize, val: u16| {
        for b in 0..count {
            if ((val >> b) & 1) != 0 {
                let abs = start_bit + b;
                let ti = abs / 18;
                let bi = abs % 18;
                if ti < 13 {
                    triplets[ti] |= 1u32 << bi;
                }
            }
        }
    };
    for ci in 0..16 {
        let entry = color_map[16 + ci];
        let base = 28 + ci * 12;
        set_bits(base, 4, (entry >> 8) & 0x0F);
        set_bits(base + 4, 4, (entry >> 4) & 0x0F);
        set_bits(base + 8, 4, entry & 0x0F);
    }

    for (t, &val) in triplets.iter().enumerate() {
        let word = hamming_24_18_encode(val);
        let off = 3 + t * 3;
        pkt[off] = (word & 0xFF) as u8;
        pkt[off + 1] = ((word >> 8) & 0xFF) as u8;
        pkt[off + 2] = ((word >> 16) & 0xFF) as u8;
    }
    pkt
}

fn wrap_en300472_payload(packets: &[[u8; 42]]) -> Vec<u8> {
    let target_units = teletext_data_units_per_packet(packets.len());
    let mut out = Vec::with_capacity(1 + target_units * 46);
    out.push(0x10); // EBU Teletext data_identifier
    for (idx, pkt) in packets.iter().enumerate() {
        out.push(0x03); // EBU Teletext subtitle data_unit_id
        out.push(0x2C); // 44 bytes
        out.push(0xE0 | ((idx as u8) & 0x1F)); // field/line offset
        out.push(0xE4); // framing code
        for &b in pkt {
            out.push(b.reverse_bits());
        }
    }
    for _ in packets.len()..target_units {
        out.push(0xFF); // stuffing data_unit_id
        out.push(0x2C);
        out.resize(out.len() + 44, 0xFF);
    }
    out
}

fn parse_simple_font_spans(line: &str) -> Vec<(String, Option<Color>)> {
    let mut spans = Vec::new();
    let mut rest = line;
    let mut cur_color: Option<Color> = None;

    while !rest.is_empty() {
        if let Some(lt) = rest.find('<') {
            if lt > 0 {
                spans.push((rest[..lt].to_string(), cur_color));
            }
            let after = &rest[lt + 1..];
            if let Some(gt) = after.find('>') {
                let tag = after[..gt].trim();
                let lower = tag.to_ascii_lowercase();
                if lower.starts_with("font")
                    && let Some(col_s) = extract_attr(tag, "color")
                {
                    cur_color = Color::parse(&col_s);
                } else if lower == "/font" {
                    cur_color = None;
                }
                rest = &after[gt + 1..];
                continue;
            }
            spans.push((rest[lt..].to_string(), cur_color));
            break;
        } else {
            spans.push((rest.to_string(), cur_color));
            break;
        }
    }
    spans
}
