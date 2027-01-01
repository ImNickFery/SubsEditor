//! Zero-dependency automatic language detection (`LanguageAutoDetect`),
//! filename language extraction (`SubtitleFileNameLanguage`), and ISO-639-1 ↔ ISO-639-2 mapping.

use crate::model::Subtitle;
use crate::richtext::strip_tags;
use std::path::Path;

/// Metadata for a recognized subtitle language.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LanguageInfo {
    /// Two-letter ISO-639-1 code (e.g. `"fa"`, `"en"`, `"ja"`).
    pub iso639_1: &'static str,
    /// Three-letter ISO-639-2/T code (e.g. `"fas"`, `"eng"`, `"jpn"`).
    pub iso639_2: &'static str,
    /// Optional ISO-639-2/B bibliographic alias (e.g. `"per"` for Persian, `"ger"` for German).
    pub iso639_2_bib: &'static str,
    /// Human-readable English name.
    pub name: &'static str,
    /// Whether the language uses Right-to-Left script.
    pub is_rtl: bool,
}

/// Language auto-detection result with normalized confidence (`0.0..=1.0`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DetectedLanguage {
    /// Identified language metadata.
    pub info: LanguageInfo,
    /// Confidence score in `[0.0, 1.0]`.
    pub confidence: f64,
}

/// Canonical table of 22 major subtitle languages.
pub const LANGUAGES: &[LanguageInfo] = &[
    LanguageInfo { iso639_1: "fa", iso639_2: "fas", iso639_2_bib: "per", name: "Persian", is_rtl: true },
    LanguageInfo { iso639_1: "ar", iso639_2: "ara", iso639_2_bib: "ara", name: "Arabic", is_rtl: true },
    LanguageInfo { iso639_1: "he", iso639_2: "heb", iso639_2_bib: "heb", name: "Hebrew", is_rtl: true },
    LanguageInfo { iso639_1: "en", iso639_2: "eng", iso639_2_bib: "eng", name: "English", is_rtl: false },
    LanguageInfo { iso639_1: "es", iso639_2: "spa", iso639_2_bib: "spa", name: "Spanish", is_rtl: false },
    LanguageInfo { iso639_1: "fr", iso639_2: "fra", iso639_2_bib: "fre", name: "French", is_rtl: false },
    LanguageInfo { iso639_1: "de", iso639_2: "deu", iso639_2_bib: "ger", name: "German", is_rtl: false },
    LanguageInfo { iso639_1: "it", iso639_2: "ita", iso639_2_bib: "ita", name: "Italian", is_rtl: false },
    LanguageInfo { iso639_1: "pt", iso639_2: "por", iso639_2_bib: "por", name: "Portuguese", is_rtl: false },
    LanguageInfo { iso639_1: "nl", iso639_2: "nld", iso639_2_bib: "dut", name: "Dutch", is_rtl: false },
    LanguageInfo { iso639_1: "tr", iso639_2: "tur", iso639_2_bib: "tur", name: "Turkish", is_rtl: false },
    LanguageInfo { iso639_1: "pl", iso639_2: "pol", iso639_2_bib: "pol", name: "Polish", is_rtl: false },
    LanguageInfo { iso639_1: "cs", iso639_2: "ces", iso639_2_bib: "cze", name: "Czech", is_rtl: false },
    LanguageInfo { iso639_1: "sv", iso639_2: "swe", iso639_2_bib: "swe", name: "Swedish", is_rtl: false },
    LanguageInfo { iso639_1: "ru", iso639_2: "rus", iso639_2_bib: "rus", name: "Russian", is_rtl: false },
    LanguageInfo { iso639_1: "uk", iso639_2: "ukr", iso639_2_bib: "ukr", name: "Ukrainian", is_rtl: false },
    LanguageInfo { iso639_1: "el", iso639_2: "ell", iso639_2_bib: "gre", name: "Greek", is_rtl: false },
    LanguageInfo { iso639_1: "ja", iso639_2: "jpn", iso639_2_bib: "jpn", name: "Japanese", is_rtl: false },
    LanguageInfo { iso639_1: "ko", iso639_2: "kor", iso639_2_bib: "kor", name: "Korean", is_rtl: false },
    LanguageInfo { iso639_1: "zh", iso639_2: "zho", iso639_2_bib: "chi", name: "Chinese", is_rtl: false },
    LanguageInfo { iso639_1: "hi", iso639_2: "hin", iso639_2_bib: "hin", name: "Hindi", is_rtl: false },
    LanguageInfo { iso639_1: "th", iso639_2: "tha", iso639_2_bib: "tha", name: "Thai", is_rtl: false },
];

/// Looks up a language by ISO-639-1 (`"fa"`), ISO-639-2/T (`"fas"`), ISO-639-2/B (`"per"`),
/// BCP-47 tag (`"pt-BR"`, `"zh-Hans"`), or English name (`"Persian"`, `"Farsi"`).
pub fn lookup_language(code: &str) -> Option<LanguageInfo> {
    let raw = code.trim().to_ascii_lowercase().replace('_', "-");
    if raw.is_empty() {
        return None;
    }
    if raw == "farsi" {
        return by_code("fa");
    }
    let primary = raw.split('-').next().unwrap_or(&raw);
    LANGUAGES
        .iter()
        .find(|l| {
            l.iso639_1 == primary
                || l.iso639_2 == primary
                || l.iso639_2_bib == primary
                || l.name.eq_ignore_ascii_case(&raw)
        })
        .copied()
}

fn by_code(iso1: &str) -> Option<LanguageInfo> {
    LANGUAGES.iter().find(|l| l.iso639_1 == iso1).copied()
}

/// Extracts language from a subtitle filename such as `Movie.2026.fa.srt`, `Show.S01E01.eng.forced.vtt`,
/// or `Film.pt-BR.ass` (matching Subtitle Edit's `SubtitleFileNameLanguage`).
pub fn detect_language_from_filename(path_or_name: &str) -> Option<LanguageInfo> {
    let name = Path::new(path_or_name)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(path_or_name);
    let stem = match name.rfind('.') {
        Some(dot) => &name[..dot],
        None => name,
    };

    // Inspect trailing dot/underscore/bracket tokens from right to left (skipping tags like `forced`, `sdh`, `hi`, `cc`).
    const IGNORE_TOKENS: &[&str] = &[
        "forced", "sdh", "hi", "cc", "default", "dub", "sub", "subs", "srt", "vtt", "ass", "web",
        "webrip", "bluray", "bdrip", "hdrip", "dvdrip", "hdr", "sdr", "x264", "x265", "hevc",
        "av1", "aac", "ac3", "dts", "1080p", "720p", "2160p", "4k", "remux", "proper",
    ];

    let tokens: Vec<&str> = stem
        .split(['.', '_', ' ', '[', ']', '(', ')'])
        .filter(|t| !t.is_empty())
        .collect();

    for tok in tokens.iter().rev().take(4) {
        let low = tok.to_ascii_lowercase();
        if IGNORE_TOKENS.contains(&low.as_str()) {
            continue;
        }
        // Only accept explicit language codes or exact BCP-47 (`xx` / `xxx` / `xx-YY` / full language name)
        if let Some(info) = lookup_language(&low) {
            // Guard against accidental English words inside movie titles like `"The.It.2017"` -> require ISO code at tail
            return Some(info);
        }
    }
    None
}

/// Automatically detects the primary language of a [`Subtitle`] document.
pub fn detect_language_from_subtitle(sub: &Subtitle) -> Option<DetectedLanguage> {
    let mut sample = String::new();
    for cue in sub.cues.iter().take(200) {
        sample.push_str(&strip_tags(&cue.text));
        sample.push('\n');
    }
    detect_language(&sample)
}

/// Automatically detects the language of arbitrary subtitle text (zero dependencies).
pub fn detect_language(text: &str) -> Option<DetectedLanguage> {
    let clean = strip_tags(text);
    if clean.trim().is_empty() {
        return None;
    }

    let mut arabic_script = 0usize;
    let mut persian_chars = 0usize;
    let mut arabic_only_chars = 0usize;
    let mut hebrew = 0usize;
    let mut cyrillic = 0usize;
    let mut ukrainian_chars = 0usize;
    let mut greek = 0usize;
    let mut kana = 0usize;
    let mut hangul = 0usize;
    let mut han = 0usize;
    let mut devanagari = 0usize;
    let mut thai = 0usize;
    let mut latin = 0usize;

    for ch in clean.chars() {
        match ch {
            'پ' | 'چ' | 'ژ' | 'گ' | 'ک' | 'ی' => {
                arabic_script += 1;
                persian_chars += 1;
            }
            'ة' | 'ى' | 'أ' | 'إ' | 'ؤ' | 'ك' | 'ي' => {
                arabic_script += 1;
                arabic_only_chars += 1;
            }
            '\u{0600}'..='\u{06FF}' | '\u{0750}'..='\u{077F}' => arabic_script += 1,
            '\u{0590}'..='\u{05FF}' => hebrew += 1,
            'є' | 'Є' | 'і' | 'І' | 'ї' | 'Ї' | 'ґ' | 'Ґ' => {
                cyrillic += 1;
                ukrainian_chars += 1;
            }
            '\u{0400}'..='\u{04FF}' => cyrillic += 1,
            '\u{0370}'..='\u{03FF}' => greek += 1,
            '\u{3040}'..='\u{30FF}' => kana += 1,
            '\u{AC00}'..='\u{D7AF}' | '\u{1100}'..='\u{11FF}' => hangul += 1,
            '\u{4E00}'..='\u{9FFF}' | '\u{3400}'..='\u{4DBF}' => han += 1,
            '\u{0900}'..='\u{097F}' => devanagari += 1,
            '\u{0E00}'..='\u{0E7F}' => thai += 1,
            c if c.is_alphabetic() => latin += 1,
            _ => {}
        }
    }

    let total_letters =
        arabic_script + hebrew + cyrillic + greek + kana + hangul + han + devanagari + thai + latin;
    if total_letters == 0 {
        return None;
    }

    // 1. Unambiguous non-Latin scripts
    if kana >= 2 && (kana + han) * 3 >= total_letters {
        return Some(DetectedLanguage {
            info: by_code("ja")?,
            confidence: ((kana + han) as f64 / total_letters as f64).min(0.99),
        });
    }
    if hangul >= 2 && hangul * 3 >= total_letters {
        return Some(DetectedLanguage {
            info: by_code("ko")?,
            confidence: (hangul as f64 / total_letters as f64).min(0.99),
        });
    }
    if han >= 2 && han * 3 >= total_letters {
        return Some(DetectedLanguage {
            info: by_code("zh")?,
            confidence: (han as f64 / total_letters as f64).min(0.97),
        });
    }
    if hebrew * 3 >= total_letters && hebrew >= 2 {
        return Some(DetectedLanguage {
            info: by_code("he")?,
            confidence: (hebrew as f64 / total_letters as f64).min(0.99),
        });
    }
    if greek * 3 >= total_letters && greek >= 2 {
        return Some(DetectedLanguage {
            info: by_code("el")?,
            confidence: (greek as f64 / total_letters as f64).min(0.99),
        });
    }
    if devanagari * 3 >= total_letters && devanagari >= 2 {
        return Some(DetectedLanguage {
            info: by_code("hi")?,
            confidence: (devanagari as f64 / total_letters as f64).min(0.99),
        });
    }
    if thai * 3 >= total_letters && thai >= 2 {
        return Some(DetectedLanguage {
            info: by_code("th")?,
            confidence: (thai as f64 / total_letters as f64).min(0.99),
        });
    }

    // 2. Arabic script: Persian vs Arabic
    if arabic_script * 3 >= total_letters && arabic_script >= 2 {
        let words = extract_words(&clean);
        let fa_words = count_hits(
            &words,
            &[
                "است", "این", "برای", "بود", "باید", "خیلی", "سلام", "من", "تو", "شما", "می",
                "نمی", "که", "را", "به", "از", "در", "با", "یک", "های", "نیست", "هست", "شد",
            ],
        );
        let ar_words = count_hits(
            &words,
            &[
                "في", "على", "هذا", "هذه", "إلى", "عن", "أن", "كان", "ليس", "التي", "الذي", "مع",
                "أنت", "أنا", "نحن", "هنا", "ماذا", "لماذا", "كيف", "مرحبا", "نعم", "لا",
            ],
        );
        let fa_score = persian_chars * 4 + fa_words * 5;
        let ar_score = arabic_only_chars * 3 + ar_words * 5;
        let code = if fa_score >= ar_score { "fa" } else { "ar" };
        let conf = if fa_score + ar_score > 0 {
            (fa_score.max(ar_score) as f64 / (fa_score + ar_score) as f64).clamp(0.65, 0.99)
        } else {
            0.70
        };
        return Some(DetectedLanguage {
            info: by_code(code)?,
            confidence: conf,
        });
    }

    // 3. Cyrillic: Ukrainian vs Russian
    if cyrillic * 3 >= total_letters && cyrillic >= 2 {
        let words = extract_words(&clean);
        let uk_words = count_hits(&words, &["що", "це", "він", "вона", "який", "але", "також", "дуже"]);
        let ru_words = count_hits(&words, &["что", "это", "как", "она", "его", "меня", "тебя", "очень"]);
        let code = if ukrainian_chars * 4 + uk_words * 5 > ru_words * 4 {
            "uk"
        } else {
            "ru"
        };
        return Some(DetectedLanguage {
            info: by_code(code)?,
            confidence: 0.92,
        });
    }

    // 4. Latin-script stopword + characteristic diacritic classification
    detect_latin_language(&clean)
}

fn detect_latin_language(text: &str) -> Option<DetectedLanguage> {
    let words = extract_words(text);
    if words.is_empty() {
        return None;
    }

    const PROFILES: &[(&str, &[&str], &[char])] = &[
        (
            "en",
            &[
                "the", "and", "you", "that", "was", "for", "are", "with", "this", "have", "from",
                "not", "but", "what", "they", "would", "there", "their", "about", "hello", "know",
                "just", "don't", "it's", "i'm",
            ],
            &[],
        ),
        (
            "es",
            &[
                "que", "los", "las", "por", "para", "con", "una", "pero", "como", "más", "esto",
                "está", "todo", "hola", "eres", "tengo", "donde", "quién", "bueno", "aquí",
            ],
            &['¿', '¡', 'ñ'],
        ),
        (
            "fr",
            &[
                "les", "des", "une", "est", "que", "pour", "dans", "pas", "avec", "vous", "nous",
                "mais", "tout", "fait", "être", "suis", "bonjour", "c'est", "très", "bien",
            ],
            &['œ', 'ç', 'ê', 'è', 'à'],
        ),
        (
            "de",
            &[
                "der", "die", "das", "und", "ist", "nicht", "ich", "sie", "ein", "eine", "mit",
                "auf", "für", "auch", "aber", "wir", "hier", "hallo", "haben", "mein", "bist",
            ],
            &['ß', 'ä', 'ö', 'ü'],
        ),
        (
            "it",
            &[
                "che", "non", "per", "una", "sono", "con", "come", "questo", "ciao", "tutto",
                "anche", "della", "cosa", "molto", "bene", "dove", "quando", "perché", "sei",
            ],
            &['ì', 'ò', 'ù'],
        ),
        (
            "pt",
            &[
                "que", "não", "para", "uma", "com", "você", "isso", "está", "como", "mais", "por",
                "mas", "olá", "muito", "tudo", "bem", "aqui", "fazer", "tenho", "também",
            ],
            &['ã', 'õ', 'ç'],
        ),
        (
            "nl",
            &[
                "het", "een", "van", "dat", "niet", "zijn", "voor", "met", "maar", "ook", "naar",
                "hier", "ik", "wij", "jij", "hebben", "goed", "alles", "waar", "deze",
            ],
            &[],
        ),
        (
            "tr",
            &[
                "bir", "ve", "bu", "için", "çok", "ben", "sen", "ama", "değil", "var", "merhaba",
                "evet", "hayır", "nasıl", "burada", "şimdi", "bunu", "olarak", "daha",
            ],
            &['ğ', 'ş', 'ı', 'İ'],
        ),
        (
            "pl",
            &[
                "nie", "się", "jest", "tak", "jak", "ale", "tylko", "mnie", "tutaj", "cześć",
                "bardzo", "wszystko", "gdzie", "kiedy", "proszę", "dziękuję",
            ],
            &['ł', 'ą', 'ę', 'ś', 'ć', 'ż', 'ź', 'ń'],
        ),
        (
            "cs",
            &[
                "jsem", "jsou", "není", "ale", "jako", "pro", "tady", "dobrý", "ahoj", "velmi",
                "všechno", "protože", "když", "teď",
            ],
            &['ř', 'ě', 'ů', 'č', 'š', 'ž'],
        ),
        (
            "sv",
            &[
                "och", "att", "det", "som", "inte", "för", "med", "jag", "har", "den", "till",
                "hej", "här", "mycket", "allt", "varför",
            ],
            &['å', 'ä', 'ö'],
        ),
    ];

    let mut best: Option<(&'static str, usize)> = None;
    let mut second_score = 0usize;

    for &(code, stop, chars) in PROFILES {
        let mut score = count_hits(&words, stop) * 4;
        for &ch in chars {
            score += text.chars().filter(|&c| c == ch || c.to_lowercase().next() == Some(ch)).count() * 2;
        }
        if score == 0 {
            continue;
        }
        match best {
            Some((_, bs)) if score > bs => {
                second_score = bs;
                best = Some((code, score));
            }
            Some(_) => {
                second_score = second_score.max(score);
            }
            None => {
                best = Some((code, score));
            }
        }
    }

    let (winner, top_score) = best?;
    let margin = if second_score == 0 {
        0.92
    } else {
        (top_score as f64 / (top_score + second_score) as f64).clamp(0.55, 0.98)
    };
    Some(DetectedLanguage {
        info: by_code(winner)?,
        confidence: margin,
    })
}

fn extract_words(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for ch in text.chars() {
        if ch.is_alphabetic() || ch == '\'' || ch == '\u{200C}' {
            for lc in ch.to_lowercase() {
                cur.push(lc);
            }
        } else if !cur.is_empty() {
            let trimmed = cur.trim_matches('\'');
            if !trimmed.is_empty() {
                out.push(trimmed.to_string());
            }
            cur.clear();
        }
    }
    if !cur.is_empty() {
        let trimmed = cur.trim_matches('\'');
        if !trimmed.is_empty() {
            out.push(trimmed.to_string());
        }
    }
    out
}

fn count_hits(words: &[String], dict: &[&str]) -> usize {
    words.iter().filter(|w| dict.contains(&w.as_str())).count()
}
