//! Per-language font settings and independent Unicode BiDi direction engine.
//!
//! Ensures UI language direction (e.g. English LTR) and subtitle text direction
//! (e.g. Persian RTL) work completely independently and professionally.

/// Explicit or automatic paragraph direction for subtitle text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextDirection {
    /// Detect direction per cue from the first strong Unicode directional character.
    #[default]
    Auto,
    /// Force right-to-left layout (Persian, Arabic, Hebrew).
    Rtl,
    /// Force left-to-right layout (English, Latin, Cyrillic).
    Ltr,
}

impl TextDirection {
    /// Integer code used across the UI boundary (`0=Auto, 1=RTL, 2=LTR`).
    pub const fn to_int(self) -> i32 {
        match self {
            Self::Auto => 0,
            Self::Rtl => 1,
            Self::Ltr => 2,
        }
    }

    /// Converts a UI integer code back into [`TextDirection`].
    pub const fn from_int(v: i32) -> Self {
        match v {
            1 => Self::Rtl,
            2 => Self::Ltr,
            _ => Self::Auto,
        }
    }

    /// Human-readable label for persistence.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Rtl => "rtl",
            Self::Ltr => "ltr",
        }
    }

    /// Parses a persisted direction label.
    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "rtl" => Self::Rtl,
            "ltr" => Self::Ltr,
            _ => Self::Auto,
        }
    }
}

/// Video preview resolution & frame-rate quality preset during continuous playback.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlaybackQuality {
    /// Battery-saving mode (`480p @ 20 FPS`, `640p` paused still frames).
    Eco,
    /// Recommended balanced mode (`720p @ 24 FPS`, `800p` paused still frames).
    #[default]
    Balanced,
    /// High-sharpness mode (`960p @ 30 FPS`, `960p` paused still frames).
    High,
}

impl PlaybackQuality {
    /// Integer code used across the UI boundary (`0=Eco, 1=Balanced, 2=High`).
    pub const fn to_int(self) -> i32 {
        match self {
            Self::Eco => 0,
            Self::Balanced => 1,
            Self::High => 2,
        }
    }

    /// Converts a UI integer code back into [`PlaybackQuality`].
    pub const fn from_int(v: i32) -> Self {
        match v {
            0 => Self::Eco,
            2 => Self::High,
            _ => Self::Balanced,
        }
    }

    /// Human-readable label for persistence.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Eco => "eco",
            Self::Balanced => "balanced",
            Self::High => "high",
        }
    }

    /// Parses a persisted quality label.
    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "eco" | "low" | "480p" => Self::Eco,
            "high" | "960p" | "1080p" => Self::High,
            _ => Self::Balanced,
        }
    }

    /// Target maximum video width in pixels during continuous playback.
    pub const fn max_playback_width(self) -> u32 {
        match self {
            Self::Eco => 480,
            Self::Balanced => 720,
            Self::High => 960,
        }
    }

    /// Target playback frame rate in frames per second.
    pub const fn target_fps(self) -> u64 {
        match self {
            Self::Eco => 20,
            Self::Balanced => 24,
            Self::High => 30,
        }
    }

    /// Target paused/scrubbed still-frame width in pixels.
    pub const fn still_frame_width(self) -> u32 {
        match self {
            Self::Eco => 640,
            Self::Balanced => 800,
            Self::High => 960,
        }
    }
}

/// Isolated visual UI shell preset (`Classic` default original studio vs `Modern` floating-dock studio).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UiStyle {
    /// Exact original Monochrome Graphite Studio interface (default — 100% preserved).
    #[default]
    Classic,
    /// Isolated Modern Studio interface with floating capsule dock, specular rims & bottom sheets.
    Modern,
}

impl UiStyle {
    /// Integer code used across the UI boundary (`0=Classic, 1=Modern`).
    pub const fn to_int(self) -> i32 {
        match self {
            Self::Classic => 0,
            Self::Modern => 1,
        }
    }

    /// Converts a UI integer code back into [`UiStyle`].
    pub const fn from_int(v: i32) -> Self {
        match v {
            1 => Self::Modern,
            _ => Self::Classic,
        }
    }

    /// Human-readable label for persistence.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Classic => "classic",
            Self::Modern => "modern",
        }
    }

    /// Parses a persisted UI style label.
    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "modern" | "aurora" | "floating" => Self::Modern,
            _ => Self::Classic,
        }
    }
}

/// Curated studio accent palette shared across both Classic & Modern UI styles (WCAG AA/AAA calibrated).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AccentColor {
    /// Studio Emerald (default).
    #[default]
    Emerald,
    /// Aurora Indigo.
    Indigo,
    /// Broadcast Cyan.
    Cyan,
    /// Cinema Amber.
    Amber,
    /// Studio Rose.
    Rose,
    /// Quiet Monochrome Graphite.
    Graphite,
}

impl AccentColor {
    /// Integer code used across the UI boundary (`0=Emerald, 1=Indigo, 2=Cyan, 3=Amber, 4=Rose, 5=Graphite`).
    pub const fn to_int(self) -> i32 {
        match self {
            Self::Emerald => 0,
            Self::Indigo => 1,
            Self::Cyan => 2,
            Self::Amber => 3,
            Self::Rose => 4,
            Self::Graphite => 5,
        }
    }

    /// Converts a UI integer code back into [`AccentColor`].
    pub const fn from_int(v: i32) -> Self {
        match v {
            1 => Self::Indigo,
            2 => Self::Cyan,
            3 => Self::Amber,
            4 => Self::Rose,
            5 => Self::Graphite,
            _ => Self::Emerald,
        }
    }

    /// Human-readable label for persistence.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Emerald => "emerald",
            Self::Indigo => "indigo",
            Self::Cyan => "cyan",
            Self::Amber => "amber",
            Self::Rose => "rose",
            Self::Graphite => "graphite",
        }
    }

    /// Parses a persisted accent label.
    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "indigo" | "violet" => Self::Indigo,
            "cyan" | "blue" | "ocean" => Self::Cyan,
            "amber" | "gold" | "cinema" => Self::Amber,
            "rose" | "coral" | "crimson" => Self::Rose,
            "graphite" | "mono" | "neutral" | "silver" => Self::Graphite,
            _ => Self::Emerald,
        }
    }
}

/// Application surface theme (`Dark` default Graphite/Obsidian, `SoftLight`, `Dim` charcoal, or `Amoled` pure black).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeMode {
    /// Original Monochrome Graphite / Obsidian Dark studio theme (default).
    #[default]
    Dark,
    /// Gentle daylight theme with crisp elevated cards and dark video/waveform studio canvas.
    SoftLight,
    /// Soft charcoal midnight surface for extended low-strain editing (Classic & Modern).
    Dim,
    /// True pure-black `#000000` canvas for OLED displays & night sessions (Classic & Modern).
    Amoled,
}

impl ThemeMode {
    /// Integer code used across the UI boundary (`0=Dark, 1=SoftLight, 2=Dim, 3=Amoled`).
    pub const fn to_int(self) -> i32 {
        match self {
            Self::Dark => 0,
            Self::SoftLight => 1,
            Self::Dim => 2,
            Self::Amoled => 3,
        }
    }

    /// Converts a UI integer code back into [`ThemeMode`].
    pub const fn from_int(v: i32) -> Self {
        match v {
            1 => Self::SoftLight,
            2 => Self::Dim,
            3 => Self::Amoled,
            _ => Self::Dark,
        }
    }

    /// Human-readable label for persistence.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::SoftLight => "soft_light",
            Self::Dim => "dim",
            Self::Amoled => "amoled",
        }
    }

    /// Parses a persisted theme label.
    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "light" | "soft_light" | "softlight" => Self::SoftLight,
            "dim" | "slate" | "charcoal" => Self::Dim,
            "amoled" | "oled" | "black" | "pure_black" => Self::Amoled,
            _ => Self::Dark,
        }
    }
}

/// Corner geometry preset across cards, buttons, sheets, and panels (`Default`, `Sharp`, `Soft`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CornerStyle {
    /// Exact original geometry for Classic (`4..16px`) and Modern (`6..24px`).
    #[default]
    Default,
    /// Tighter broadcast-instrument corners.
    Sharp,
    /// Extra-soft pillowy corners.
    Soft,
}

impl CornerStyle {
    /// Integer code (`0=Default, 1=Sharp, 2=Soft`).
    pub const fn to_int(self) -> i32 {
        match self {
            Self::Default => 0,
            Self::Sharp => 1,
            Self::Soft => 2,
        }
    }

    /// Converts a UI integer code back into [`CornerStyle`].
    pub const fn from_int(v: i32) -> Self {
        match v {
            1 => Self::Sharp,
            2 => Self::Soft,
            _ => Self::Default,
        }
    }

    /// Human-readable label for persistence.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Sharp => "sharp",
            Self::Soft => "soft",
        }
    }

    /// Parses a persisted corner style label.
    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "sharp" | "tight" | "crisp" => Self::Sharp,
            "soft" | "round" | "rounded" => Self::Soft,
            _ => Self::Default,
        }
    }
}

/// Browse cue list row density (`Compact`, `Balanced` default, `Comfortable`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ListDensity {
    /// Higher information density — shows more subtitle cues at once.
    Compact,
    /// Default balanced studio row height.
    #[default]
    Balanced,
    /// Taller, airy rows for relaxed long translation sessions.
    Comfortable,
}

impl ListDensity {
    /// Integer code (`0=Compact, 1=Balanced, 2=Comfortable`).
    pub const fn to_int(self) -> i32 {
        match self {
            Self::Compact => 0,
            Self::Balanced => 1,
            Self::Comfortable => 2,
        }
    }

    /// Converts a UI integer code back into [`ListDensity`].
    pub const fn from_int(v: i32) -> Self {
        match v {
            0 => Self::Compact,
            2 => Self::Comfortable,
            _ => Self::Balanced,
        }
    }

    /// Human-readable label for persistence.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Compact => "compact",
            Self::Balanced => "balanced",
            Self::Comfortable => "comfortable",
        }
    }

    /// Parses a persisted density label.
    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "compact" | "dense" => Self::Compact,
            "comfortable" | "cozy" | "spacious" => Self::Comfortable,
            _ => Self::Balanced,
        }
    }
}

/// Adjustable height preset for mobile Video Stage & Browse Waveform strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StageSizePreset {
    /// Smaller media stage to maximize subtitle rows visible underneath.
    Compact,
    /// Exact original default dimensions.
    #[default]
    Default,
    /// Larger cinema/waveform canvas for close inspection.
    Large,
}

impl StageSizePreset {
    /// Integer code (`0=Compact, 1=Default, 2=Large`).
    pub const fn to_int(self) -> i32 {
        match self {
            Self::Compact => 0,
            Self::Default => 1,
            Self::Large => 2,
        }
    }

    /// Converts a UI integer code back into [`StageSizePreset`].
    pub const fn from_int(v: i32) -> Self {
        match v {
            0 => Self::Compact,
            2 => Self::Large,
            _ => Self::Default,
        }
    }

    /// Human-readable label for persistence.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Compact => "compact",
            Self::Default => "default",
            Self::Large => "large",
        }
    }

    /// Parses a persisted stage size label.
    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "compact" | "small" => Self::Compact,
            "large" | "tall" | "big" => Self::Large,
            _ => Self::Default,
        }
    }
}

/// Color palette for the 250Hz audio waveform Peak + RMS envelope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WaveformTheme {
    /// Classic Subtitle Edit emerald green (default).
    #[default]
    Emerald,
    /// Automatically matches the user's selected Studio Accent Color.
    Accent,
    /// Broadcast DAW ocean cyan-blue.
    Ocean,
    /// Analog VU warm studio amber.
    Amber,
}

impl WaveformTheme {
    /// Integer code (`0=Emerald, 1=Accent, 2=Ocean, 3=Amber`).
    pub const fn to_int(self) -> i32 {
        match self {
            Self::Emerald => 0,
            Self::Accent => 1,
            Self::Ocean => 2,
            Self::Amber => 3,
        }
    }

    /// Converts a UI integer code back into [`WaveformTheme`].
    pub const fn from_int(v: i32) -> Self {
        match v {
            1 => Self::Accent,
            2 => Self::Ocean,
            3 => Self::Amber,
            _ => Self::Emerald,
        }
    }

    /// Human-readable label for persistence.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Emerald => "emerald",
            Self::Accent => "accent",
            Self::Ocean => "ocean",
            Self::Amber => "amber",
        }
    }

    /// Parses a persisted waveform theme label.
    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "accent" | "match" | "auto" => Self::Accent,
            "ocean" | "blue" | "cyan" => Self::Ocean,
            "amber" | "gold" | "warm" => Self::Amber,
            _ => Self::Emerald,
        }
    }
}

/// Video preview live subtitle font-size multiplier preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OverlaySizePreset {
    /// Compact subtitle text on video (`0.85x`).
    Small,
    /// Exact default subtitle preview size (`1.0x`).
    #[default]
    Medium,
    /// Larger readable subtitle preview (`1.2x`).
    Large,
    /// Extra-large cinema preview (`1.38x`).
    ExtraLarge,
}

impl OverlaySizePreset {
    /// Integer code (`0=Small, 1=Medium, 2=Large, 3=ExtraLarge`).
    pub const fn to_int(self) -> i32 {
        match self {
            Self::Small => 0,
            Self::Medium => 1,
            Self::Large => 2,
            Self::ExtraLarge => 3,
        }
    }

    /// Converts a UI integer code back into [`OverlaySizePreset`].
    pub const fn from_int(v: i32) -> Self {
        match v {
            0 => Self::Small,
            2 => Self::Large,
            3 => Self::ExtraLarge,
            _ => Self::Medium,
        }
    }

    /// Multiplier applied on top of base video overlay font size.
    pub const fn factor(self) -> f32 {
        match self {
            Self::Small => 0.85,
            Self::Medium => 1.0,
            Self::Large => 1.2,
            Self::ExtraLarge => 1.38,
        }
    }

    /// Human-readable label for persistence.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Small => "small",
            Self::Medium => "medium",
            Self::Large => "large",
            Self::ExtraLarge => "xl",
        }
    }

    /// Parses a persisted overlay size label.
    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "small" | "sm" => Self::Small,
            "large" | "lg" => Self::Large,
            "xl" | "xlarge" | "extra_large" => Self::ExtraLarge,
            _ => Self::Medium,
        }
    }
}

/// Backdrop box style behind live subtitle overlays rendered over video frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OverlayBgStyle {
    /// Cinema translucent dark pill (`#000000cc`, default).
    #[default]
    DarkBox,
    /// Lighter film scrim (`#00000078`).
    SubtleTint,
    /// High-contrast solid broadcast box (`#000000f4`).
    SolidBlack,
    /// Minimal whisper scrim with subtle border for maximum frame visibility.
    CleanOutline,
}

impl OverlayBgStyle {
    /// Integer code (`0=DarkBox, 1=SubtleTint, 2=SolidBlack, 3=CleanOutline`).
    pub const fn to_int(self) -> i32 {
        match self {
            Self::DarkBox => 0,
            Self::SubtleTint => 1,
            Self::SolidBlack => 2,
            Self::CleanOutline => 3,
        }
    }

    /// Converts a UI integer code back into [`OverlayBgStyle`].
    pub const fn from_int(v: i32) -> Self {
        match v {
            1 => Self::SubtleTint,
            2 => Self::SolidBlack,
            3 => Self::CleanOutline,
            _ => Self::DarkBox,
        }
    }

    /// Human-readable label for persistence.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DarkBox => "dark_box",
            Self::SubtleTint => "subtle_tint",
            Self::SolidBlack => "solid_black",
            Self::CleanOutline => "clean_outline",
        }
    }

    /// Parses a persisted overlay box style label.
    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "subtle" | "subtle_tint" | "tint" => Self::SubtleTint,
            "solid" | "solid_black" | "opaque" => Self::SolidBlack,
            "clean" | "outline" | "clean_outline" | "none" => Self::CleanOutline,
            _ => Self::DarkBox,
        }
    }
}

/// Adjustable UI typography & element scale preset (`Normal = 1.0` preserves exact default UI).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UiScalePreset {
    /// Exact default compact studio scale (`1.0x`).
    #[default]
    Normal,
    /// Comfortable enlarged text & touch targets (`1.12x`).
    Large,
    /// High-legibility extra-large text & touch targets (`1.24x`).
    ExtraLarge,
}

impl UiScalePreset {
    /// Integer code used across the UI boundary (`0=Normal, 1=Large, 2=ExtraLarge`).
    pub const fn to_int(self) -> i32 {
        match self {
            Self::Normal => 0,
            Self::Large => 1,
            Self::ExtraLarge => 2,
        }
    }

    /// Converts a UI integer code back into [`UiScalePreset`].
    pub const fn from_int(v: i32) -> Self {
        match v {
            1 => Self::Large,
            2 => Self::ExtraLarge,
            _ => Self::Normal,
        }
    }

    /// Exact scale multiplier fed to Slint `Tokens.ui-scale`.
    pub const fn factor(self) -> f32 {
        match self {
            Self::Normal => 1.0,
            Self::Large => 1.12,
            Self::ExtraLarge => 1.24,
        }
    }

    /// Human-readable label for persistence.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Large => "large",
            Self::ExtraLarge => "xl",
        }
    }

    /// Parses a persisted scale label.
    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "large" | "lg" | "1.12" => Self::Large,
            "xl" | "xlarge" | "extra_large" | "1.24" | "1.25" => Self::ExtraLarge,
            _ => Self::Normal,
        }
    }
}

/// Curated font entry bundled in `ui/fonts/` (or system default when `family` is empty).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FontChoice {
    /// Exact TrueType `name` table family name passed to Slint (`""` = system default).
    pub family: &'static str,
    /// Short display label in the font picker UI.
    pub label: &'static str,
    /// Native preview sample displayed next to the font name.
    pub sample: &'static str,
}

/// Built-in Persian font families bundled inside `ui/fonts/`.
pub const PERSIAN_FONTS: &[FontChoice] = &[
    FontChoice {
        family: "Vazirmatn",
        label: "Vazirmatn",
        sample: "وزیرمتن — پیش‌فرض",
    },
    FontChoice {
        family: "IRANSansX",
        label: "IRANSansX",
        sample: "ایران‌سنس ایکس",
    },
    FontChoice {
        family: "Yekan Bakh",
        label: "Yekan Bakh",
        sample: "یکان بخ",
    },
    FontChoice {
        family: "SF Arabic",
        label: "SF Arabic",
        sample: "اس‌اف عربیک",
    },
    FontChoice {
        family: "Ravi",
        label: "Ravi",
        sample: "راوی",
    },
    FontChoice {
        family: "Far.Khodkar",
        label: "Far.Khodkar",
        sample: "خودکار",
    },
];

/// Built-in Latin / English font choices (`""` = platform system font).
pub const LATIN_FONTS: &[FontChoice] = &[
    FontChoice {
        family: "",
        label: "System Default",
        sample: "Roboto / Segoe / SF",
    },
    FontChoice {
        family: "Vazirmatn",
        label: "Vazirmatn",
        sample: "Clean bilingual sans",
    },
    FontChoice {
        family: "IRANSansX",
        label: "IRANSansX",
        sample: "Modern neutral sans",
    },
    FontChoice {
        family: "Yekan Bakh",
        label: "Yekan Bakh",
        sample: "Geometric sans",
    },
    FontChoice {
        family: "Ravi",
        label: "Ravi",
        sample: "Editorial sans",
    },
];

/// Returns `true` if `ch` belongs to a strong RTL script letter (Persian, Arabic, Hebrew, Syriac, Thaana, etc.).
///
/// Excludes Arabic/Persian punctuation (`؟`, `،`, `؛`), numerals (`۰-۹`), and combining marks
/// which are neutral/weak in Unicode UAX #9.
fn is_strong_rtl(ch: char) -> bool {
    if !ch.is_alphabetic() {
        return false;
    }
    let cp = ch as u32;
    matches!(
        cp,
        0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF | 0x10800..=0x10FFF | 0x1E800..=0x1EEFF
    )
}

/// Returns `true` if `ch` belongs strictly to the Arabic / Persian / Urdu / Pashto / Kurdish script
/// (explicitly excluding Hebrew `0x0590..=0x05FF` so bundled Persian fonts are never forced onto Hebrew).
fn is_arabic_persian_char(ch: char) -> bool {
    if !ch.is_alphabetic() {
        return false;
    }
    matches!(
        ch as u32,
        0x0600..=0x06FF | 0x0750..=0x077F | 0x08A0..=0x08FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF
    )
}

/// Returns `true` if `ch` is a Latin alphabetic letter (ASCII, Latin-1/Extended, Vietnamese, Turkish, etc.).
fn is_latin_char(ch: char) -> bool {
    ch.is_ascii_alphabetic()
        || matches!(
            ch as u32,
            0x00C0..=0x02AF | 0x1E00..=0x1EFF | 0x2C60..=0x2C7F | 0xA720..=0xA7FF
        )
}

/// Returns `true` if `ch` belongs to a world script outside Latin and Arabic/Persian
/// (Hebrew, Chinese/Han, Japanese Kana, Korean Hangul, Devanagari/Hindi, Thai, Bengali,
/// Tamil, Telugu, Malayalam, Kannada, Gujarati, Punjabi, Sinhala, Myanmar, Khmer, Lao,
/// Tibetan, Armenian, Georgian, Ethiopic, Cyrillic, Greek, etc.).
fn is_other_world_script_char(ch: char) -> bool {
    ch.is_alphabetic() && !is_arabic_persian_char(ch) && !is_latin_char(ch)
}

/// Returns `true` if `ch` is a strong LTR alphabetic character across ALL Unicode LTR scripts
/// (Latin, Cyrillic, Greek, Armenian, Georgian, Devanagari/Hindi, Bengali, Tamil, Telugu,
/// Kannada, Malayalam, Gujarati, Gurmukhi, Oriya, Sinhala, Thai, Lao, Tibetan, Myanmar,
/// Khmer, Ethiopic, Han/CJK including Plane 2 extensions, Hiragana, Katakana, Hangul, Bopomofo, etc.).
fn is_strong_ltr(ch: char) -> bool {
    ch.is_alphabetic() && !is_strong_rtl(ch)
}

/// Strips inline subtitle tags (`{\...}` and `<...>`) before BiDi or script detection.
fn strip_inline_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_brace = false;
    let mut in_angle = false;
    for ch in input.chars() {
        match ch {
            '{' => in_brace = true,
            '}' if in_brace => in_brace = false,
            '<' => in_angle = true,
            '>' if in_angle => in_angle = false,
            _ if !in_brace && !in_angle => out.push(ch),
            _ => {}
        }
    }
    out
}

/// Detects the base paragraph direction using the Unicode first-strong-character rule (UAX #9).
///
/// Inline ASS/SRT tags such as `{\an8}` or `<i>` are ignored so Persian cues tagged with
/// ASCII override tags are still accurately detected as `RTL`.
pub fn detect_bidi_direction(text: &str) -> TextDirection {
    let clean = strip_inline_tags(text);
    for ch in clean.chars() {
        if is_strong_rtl(ch) {
            return TextDirection::Rtl;
        }
        if is_strong_ltr(ch) {
            return TextDirection::Ltr;
        }
    }
    TextDirection::Auto
}

/// Returns `true` when `text` contains any Persian/Arabic/Hebrew/Syriac/Thaana RTL script character.
pub fn contains_rtl_script(text: &str) -> bool {
    strip_inline_tags(text).chars().any(is_strong_rtl)
}

/// Returns `true` when `text` contains any Persian/Arabic/Urdu/Pashto/Kurdish script character
/// (excludes Hebrew so bundled Persian fonts without Hebrew glyphs are not applied to Hebrew cues).
pub fn contains_arabic_persian_script(text: &str) -> bool {
    strip_inline_tags(text).chars().any(is_arabic_persian_char)
}

/// Returns `true` when `text` contains a non-Latin, non-Arabic/Persian world script
/// (Hebrew, Chinese, Japanese, Korean, Hindi/Indic, Thai, Khmer, Myanmar, Cyrillic, Greek, etc.).
fn contains_other_world_script(text: &str) -> bool {
    strip_inline_tags(text)
        .chars()
        .any(is_other_world_script_char)
}

/// Returns `true` when `ch` is a BiDi neutral/weak boundary character (punctuation, whitespace, symbol)
/// that jumps to opposite visual ends in LTR-paragraph media players.
#[inline]
pub fn is_bidi_neutral_boundary_char(ch: char) -> bool {
    !is_strong_rtl(ch)
        && !is_strong_ltr(ch)
        && !ch.is_alphanumeric()
        && !subcore::rtl::is_combining_mark(ch)
        && ch != subcore::rtl::ZWNJ
        && ch != '\u{200D}'
}

/// Splits `s` into `(leading_neutrals, inner_core, trailing_neutrals)` using
/// [`is_bidi_neutral_boundary_char`] for accurate multi-span player BiDi preview.
pub fn split_bidi_neutral_boundaries(s: &str) -> (&str, &str, &str) {
    let lead_end = s
        .char_indices()
        .find(|&(_, ch)| !is_bidi_neutral_boundary_char(ch))
        .map(|(i, _)| i)
        .unwrap_or(s.len());
    if lead_end == s.len() {
        return (s, "", "");
    }
    let rest = &s[lead_end..];
    let trail_start_rel = rest
        .char_indices()
        .rev()
        .find(|&(_, ch)| !is_bidi_neutral_boundary_char(ch))
        .map(|(i, ch)| i + ch.len_utf8())
        .unwrap_or(0);
    let core = &rest[..trail_start_rel];
    let trail = &rest[trail_start_rel..];
    (&s[..lead_end], core, trail)
}

/// Formats subtitle **display** text (never saved file content or editor input!) for Skia/Slint:
/// - `player_ltr_punct_preview == false` (Standard RTL): wraps each RTL line in `RLE...PDF`
///   (`\u{202B}...\u{202C}`) so leading `- ` stays on visual RIGHT and trailing `؟`/`.` stays on LEFT.
/// - `player_ltr_punct_preview == true` (99% Media-Player Simulation): wraps each RTL line in
///   `LRE...PDF` (`\u{202A}...\u{202C}`) so leading `- ` jumps to visual LEFT and trailing `؟`/` -`
///   jumps to visual RIGHT — faithfully reproducing MX Player / VLC / PotPlayer / TV rendering.
/// - Pure Latin/English lines stay LTR without altering punctuation.
pub fn format_subtitle_display_bidi(
    text: &str,
    is_rtl: bool,
    player_ltr_punct_preview: bool,
) -> String {
    if text.is_empty() {
        return String::new();
    }
    use subcore::rtl::{LRE, PDF, RLE, strip_bidi_controls};
    let lines: Vec<String> = text
        .split('\n')
        .map(|line| {
            let clean = strip_bidi_controls(line);
            if clean.trim().is_empty() {
                return clean;
            }
            let has_rtl = clean.chars().any(is_strong_rtl);
            let has_ltr = clean.chars().any(is_strong_ltr);
            // Respect explicit LTR (`!is_rtl`): never flip an LTR English line containing one loanword
            // into RTL! Only treat a line as RTL when the cue is RTL (and not purely Latin) OR when
            // the line's own first strong character is RTL while `is_rtl` is true.
            let line_is_rtl = is_rtl && (has_rtl || !has_ltr);
            if line_is_rtl {
                if player_ltr_punct_preview {
                    format!("{LRE}{clean}{PDF}")
                } else {
                    format!("{RLE}{clean}{PDF}")
                }
            } else if is_rtl {
                format!("{LRE}{clean}{PDF}")
            } else {
                clean
            }
        })
        .collect();
    lines.join("\n")
}

/// Formats subtitle display text with an explicit Unicode direction mark when needed,
/// keeping mixed Persian + English/number punctuation visually anchored on Skia/HarfBuzz.
pub fn wrap_bidi_text(text: &str, rtl: bool) -> String {
    if text.is_empty() {
        return String::new();
    }
    // Strip existing leading isolate/override markers before applying cleanly.
    let stripped = text
        .trim_start_matches(['\u{200e}', '\u{200f}', '\u{2066}', '\u{2067}', '\u{2068}']);
    if rtl {
        format!("\u{200f}{stripped}")
    } else {
        format!("\u{200e}{stripped}")
    }
}

/// Persistent user preferences for fonts, BiDi direction, and auto-update behavior.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppSettings {
    /// UI locale Persian (`true`) vs English (`false`).
    pub ui_persian: bool,
    /// Font family for Persian UI chrome (default: `Vazirmatn`).
    pub ui_font_fa: String,
    /// Font family for English/Latin UI chrome (default: `""` = System Default).
    pub ui_font_en: String,
    /// Font family for Persian subtitle cues & editor input (default: `Vazirmatn`).
    pub sub_font_fa: String,
    /// Font family for English/Latin subtitle cues & editor input (default: `""` = System Default).
    pub sub_font_en: String,
    /// Subtitle direction override (`Auto` detects per cue independently of UI language).
    pub sub_dir_mode: TextDirection,
    /// Simulate LTR-paragraph media-player punctuation ordering (`-`, `؟`, `.`) on Persian RTL previews.
    /// Strictly visual display simulation — never mutates stored subtitle text or saved files.
    pub rtl_player_punct_preview: bool,
    /// Display the aligned original/reference subtitle simultaneously alongside the translation on the video player (default: OFF).
    pub show_ref_on_video: bool,
    /// Dual-subtitle vertical order on the video player when `show_ref_on_video` is ON:
    /// `true` = original/reference on top & translation on bottom; `false` = translation on top & original on bottom.
    pub ref_video_on_top: bool,
    /// Automatically inherit color, italic/bold/underline, alignment, and ASS style from aligned bilingual reference cues.
    pub auto_inherit_ref_style: bool,
    /// Automatically track & scroll the subtitle list as the waveform timeline moves or plays.
    pub follow_timeline: bool,
    /// Allow the mobile keyboard (IME) to auto-correct / auto-complete words in the translation editor.
    pub editor_auto_correct: bool,
    /// Video preview quality preset during playback & scrubbing (`Eco` / `Balanced` / `High`).
    pub playback_quality: PlaybackQuality,
    /// Isolated UI style (`Classic` default original studio vs `Modern` floating-dock studio).
    pub ui_style: UiStyle,
    /// Studio accent color used across both Classic & Modern styles.
    pub accent_color: AccentColor,
    /// Visual theme (`Dark` default / `SoftLight` / `Dim` / `Amoled`).
    pub theme_mode: ThemeMode,
    /// Corner roundness preset (`Default` / `Sharp` / `Soft`).
    pub corner_style: CornerStyle,
    /// UI text & element size preset (`Normal = 1.0x` default / `Large = 1.12x` / `ExtraLarge = 1.24x`).
    pub ui_scale: UiScalePreset,
    /// Cue list row density (`Compact` / `Balanced` default / `Comfortable`).
    pub list_density: ListDensity,
    /// Mobile Video stage height preset (`Compact` / `Default` / `Large`).
    pub video_stage_size: StageSizePreset,
    /// Mobile Browse compact waveform height preset (`Compact` / `Default` / `Large`).
    pub compact_wf_size: StageSizePreset,
    /// Waveform envelope color palette (`Emerald` / `Accent` / `Ocean` / `Amber`).
    pub waveform_theme: WaveformTheme,
    /// Live video subtitle overlay font size multiplier (`Small` / `Medium` / `Large` / `ExtraLarge`).
    pub overlay_size: OverlaySizePreset,
    /// Live video subtitle overlay backdrop box style (`DarkBox` / `SubtleTint` / `SolidBlack` / `CleanOutline`).
    pub overlay_bg_style: OverlayBgStyle,
    /// Place the mobile Editor tab bar (`Browse | Translate | Timing`) at top instead of bottom.
    pub nav_bar_top: bool,
    /// Place the Waveform timeline above the Video preview in mobile Browse & Timing tabs.
    pub waveform_above_video: bool,
    /// Swap the Hamburger menu and QC Flag corners on the Editor navigation bar (left/right handedness).
    pub swap_bar_sides: bool,
    /// Place the bilingual Reference card below the translation editor instead of above it.
    pub ref_below_editor: bool,
    /// Desktop workspace grid mode (`0` = 2x2 Subtitle Edit Grid, `1` = Wide Full-Width Timeline, `2` = Timing Focus).
    pub desktop_layout_mode: u8,
    /// Which studio pane (`0=List, 1=Video, 2=Editor, 3=Waveform`) occupies each of the 4 dock slots `[TL, TR, BL, BR]`.
    pub desktop_slots: [u8; 4],
    /// Desktop top row horizontal split ratio in per-mille (`220..=780`, default `540` = 54%).
    pub desktop_top_split_x: u16,
    /// Desktop bottom row horizontal split (or right stack vertical split in Wide mode) in per-mille (`220..=780`, default `440`).
    pub desktop_bot_split_x: u16,
    /// Desktop main vertical split ratio (top row vs bottom row) in per-mille (`220..=780`, default `560`).
    pub desktop_split_y: u16,
    /// Desktop QC Inspector dock width in logical pixels (`220..=520`, default `300`).
    pub desktop_inspector_width: u16,
    /// Dock desktop QC Inspector on the right edge instead of the left edge.
    pub desktop_inspector_right: bool,
    /// In Wide Timeline mode (`desktop_layout_mode == 1`), place the full-width dock at the top instead of the bottom.
    pub desktop_wide_on_top: bool,
    /// Check for updates automatically every time the app opens.
    pub auto_check_updates: bool,
    /// GitHub Releases API or `update.json` manifest URL.
    pub update_url: String,
    /// Optional user-supplied token for checking a private GitHub repository (never hardcoded).
    pub update_token: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            ui_persian: false,
            ui_font_fa: "Vazirmatn".to_string(),
            ui_font_en: String::new(),
            sub_font_fa: "Vazirmatn".to_string(),
            sub_font_en: String::new(),
            sub_dir_mode: TextDirection::Auto,
            rtl_player_punct_preview: false,
            show_ref_on_video: false,
            ref_video_on_top: true,
            auto_inherit_ref_style: true,
            follow_timeline: true,
            editor_auto_correct: false,
            playback_quality: PlaybackQuality::Balanced,
            ui_style: UiStyle::Classic,
            accent_color: AccentColor::Emerald,
            theme_mode: ThemeMode::Dark,
            corner_style: CornerStyle::Default,
            ui_scale: UiScalePreset::Normal,
            list_density: ListDensity::Balanced,
            video_stage_size: StageSizePreset::Default,
            compact_wf_size: StageSizePreset::Default,
            waveform_theme: WaveformTheme::Emerald,
            overlay_size: OverlaySizePreset::Medium,
            overlay_bg_style: OverlayBgStyle::DarkBox,
            nav_bar_top: false,
            waveform_above_video: false,
            swap_bar_sides: false,
            ref_below_editor: false,
            desktop_layout_mode: 0,
            desktop_slots: [0, 1, 2, 3],
            desktop_top_split_x: 540,
            desktop_bot_split_x: 440,
            desktop_split_y: 560,
            desktop_inspector_width: 300,
            desktop_inspector_right: false,
            desktop_wide_on_top: false,
            auto_check_updates: true,
            update_url:
                "https://api.github.com/repos/ImNickFery/SubsEditor/releases/latest"
                    .to_string(),
            update_token: String::new(),
        }
    }
}

impl AppSettings {
    /// Active font family for UI chrome based on the selected UI language.
    pub fn resolve_ui_font(&self) -> &str {
        if self.ui_persian {
            self.ui_font_fa.as_str()
        } else {
            self.ui_font_en.as_str()
        }
    }

    /// Resolves whether a subtitle cue should lay out right-to-left (`true`) or left-to-right (`false`).
    ///
    /// Completely independent of `ui_persian` so English UI + Persian subtitles works seamlessly.
    pub fn resolve_cue_rtl(&self, cue_text: &str) -> bool {
        match self.sub_dir_mode {
            TextDirection::Rtl => true,
            TextDirection::Ltr => false,
            TextDirection::Auto => match detect_bidi_direction(cue_text) {
                TextDirection::Rtl => true,
                TextDirection::Ltr => false,
                TextDirection::Auto => self.ui_persian,
            },
        }
    }

    /// Resolves the font family for a specific subtitle cue based on its script (independent of UI language).
    ///
    /// - Persian / Arabic / Urdu / Kurdish / Pashto cues use `sub_font_fa` (`Vazirmatn`, etc.).
    /// - Hebrew, Chinese, Japanese, Korean, Hindi/Devanagari, Thai, Bengali, Tamil, Cyrillic, Greek,
    ///   and all other world scripts use `""` (System Default / multi-script fallback) so bundled
    ///   Persian/Latin fonts never distort or hide non-Latin scripts.
    /// - Pure Latin / English cues use `sub_font_en`.
    pub fn resolve_cue_font(&self, cue_text: &str) -> &str {
        if contains_arabic_persian_script(cue_text) {
            return self.sub_font_fa.as_str();
        }
        if contains_other_world_script(cue_text) {
            return "";
        }
        if cue_text.trim().is_empty() {
            let prefer_fa = match self.sub_dir_mode {
                TextDirection::Rtl => true,
                TextDirection::Ltr => false,
                TextDirection::Auto => self.ui_persian,
            };
            return if prefer_fa {
                self.sub_font_fa.as_str()
            } else {
                self.sub_font_en.as_str()
            };
        }
        self.sub_font_en.as_str()
    }

    /// Index of a Persian font family inside [`PERSIAN_FONTS`] (0 if not found).
    pub fn index_of_fa_font(family: &str) -> i32 {
        PERSIAN_FONTS
            .iter()
            .position(|f| f.family == family)
            .unwrap_or(0) as i32
    }

    /// Index of a Latin font family inside [`LATIN_FONTS`] (0 if not found).
    pub fn index_of_en_font(family: &str) -> i32 {
        LATIN_FONTS
            .iter()
            .position(|f| f.family == family)
            .unwrap_or(0) as i32
    }

    /// Normalizes a 4-slot pane permutation so all 4 panes (`0, 1, 2, 3`) appear exactly once.
    pub fn sanitize_desktop_slots(slots: [u8; 4]) -> [u8; 4] {
        let mut seen = [false; 4];
        let mut valid = true;
        for &s in &slots {
            if s < 4 && !seen[s as usize] {
                seen[s as usize] = true;
            } else {
                valid = false;
                break;
            }
        }
        if valid { slots } else { [0, 1, 2, 3] }
    }

    /// Resets only the desktop resizable/dockable pane layout back to Subtitle Edit defaults.
    pub fn reset_desktop_layout(&mut self) {
        self.desktop_layout_mode = 0;
        self.desktop_slots = [0, 1, 2, 3];
        self.desktop_top_split_x = 540;
        self.desktop_bot_split_x = 440;
        self.desktop_split_y = 560;
        self.desktop_inspector_width = 300;
        self.desktop_inspector_right = false;
        self.desktop_wide_on_top = false;
    }

    /// Serializes settings into a tiny dependency-free UTF-8 `key=value` format.
    pub fn encode(&self) -> String {
        let clean = |s: &str| s.replace(['\r', '\n'], "");
        let slots = Self::sanitize_desktop_slots(self.desktop_slots);
        format!(
            "ui_persian={}\nui_font_fa={}\nui_font_en={}\nsub_font_fa={}\nsub_font_en={}\nsub_dir_mode={}\nrtl_player_punct_preview={}\nshow_ref_on_video={}\nref_video_on_top={}\nauto_inherit_ref_style={}\nfollow_timeline={}\neditor_auto_correct={}\nplayback_quality={}\nui_style={}\naccent_color={}\ntheme_mode={}\ncorner_style={}\nui_scale={}\nlist_density={}\nvideo_stage_size={}\ncompact_wf_size={}\nwaveform_theme={}\noverlay_size={}\noverlay_bg_style={}\nnav_bar_top={}\nwaveform_above_video={}\nswap_bar_sides={}\nref_below_editor={}\ndesktop_layout_mode={}\ndesktop_slots={},{},{},{}\ndesktop_top_split_x={}\ndesktop_bot_split_x={}\ndesktop_split_y={}\ndesktop_inspector_width={}\ndesktop_inspector_right={}\ndesktop_wide_on_top={}\nauto_check_updates={}\nupdate_url={}\nupdate_token={}\n",
            self.ui_persian,
            clean(&self.ui_font_fa),
            clean(&self.ui_font_en),
            clean(&self.sub_font_fa),
            clean(&self.sub_font_en),
            self.sub_dir_mode.as_str(),
            self.rtl_player_punct_preview,
            self.show_ref_on_video,
            self.ref_video_on_top,
            self.auto_inherit_ref_style,
            self.follow_timeline,
            self.editor_auto_correct,
            self.playback_quality.as_str(),
            self.ui_style.as_str(),
            self.accent_color.as_str(),
            self.theme_mode.as_str(),
            self.corner_style.as_str(),
            self.ui_scale.as_str(),
            self.list_density.as_str(),
            self.video_stage_size.as_str(),
            self.compact_wf_size.as_str(),
            self.waveform_theme.as_str(),
            self.overlay_size.as_str(),
            self.overlay_bg_style.as_str(),
            self.nav_bar_top,
            self.waveform_above_video,
            self.swap_bar_sides,
            self.ref_below_editor,
            self.desktop_layout_mode.min(2),
            slots[0],
            slots[1],
            slots[2],
            slots[3],
            self.desktop_top_split_x.clamp(220, 780),
            self.desktop_bot_split_x.clamp(220, 780),
            self.desktop_split_y.clamp(220, 780),
            self.desktop_inspector_width.clamp(220, 520),
            self.desktop_inspector_right,
            self.desktop_wide_on_top,
            self.auto_check_updates,
            clean(&self.update_url),
            clean(&self.update_token),
        )
    }

    /// Parses settings written by [`Self::encode`]. Missing keys keep defaults.
    pub fn decode(raw: &str) -> Self {
        let mut s = Self::default();
        for line in raw.lines() {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let v = v.trim();
            match k.trim() {
                "ui_persian" => s.ui_persian = v == "true" || v == "1",
                "ui_font_fa" => s.ui_font_fa = v.to_string(),
                "ui_font_en" => s.ui_font_en = v.to_string(),
                "sub_font_fa" => s.sub_font_fa = v.to_string(),
                "sub_font_en" => s.sub_font_en = v.to_string(),
                "sub_dir_mode" => s.sub_dir_mode = TextDirection::parse(v),
                "rtl_player_punct_preview" => {
                    s.rtl_player_punct_preview = v == "true" || v == "1"
                }
                "show_ref_on_video" => s.show_ref_on_video = v == "true" || v == "1",
                "ref_video_on_top" => s.ref_video_on_top = v == "true" || v == "1",
                "auto_inherit_ref_style" => s.auto_inherit_ref_style = v == "true" || v == "1",
                "follow_timeline" => s.follow_timeline = v == "true" || v == "1",
                "editor_auto_correct" => s.editor_auto_correct = v == "true" || v == "1",
                "playback_quality" => s.playback_quality = PlaybackQuality::parse(v),
                "ui_style" => s.ui_style = UiStyle::parse(v),
                "accent_color" => s.accent_color = AccentColor::parse(v),
                "theme_mode" => s.theme_mode = ThemeMode::parse(v),
                "corner_style" => s.corner_style = CornerStyle::parse(v),
                "ui_scale" => s.ui_scale = UiScalePreset::parse(v),
                "list_density" => s.list_density = ListDensity::parse(v),
                "video_stage_size" => s.video_stage_size = StageSizePreset::parse(v),
                "compact_wf_size" => s.compact_wf_size = StageSizePreset::parse(v),
                "waveform_theme" => s.waveform_theme = WaveformTheme::parse(v),
                "overlay_size" => s.overlay_size = OverlaySizePreset::parse(v),
                "overlay_bg_style" => s.overlay_bg_style = OverlayBgStyle::parse(v),
                "nav_bar_top" => s.nav_bar_top = v == "true" || v == "1",
                "waveform_above_video" => s.waveform_above_video = v == "true" || v == "1",
                "swap_bar_sides" => s.swap_bar_sides = v == "true" || v == "1",
                "ref_below_editor" => s.ref_below_editor = v == "true" || v == "1",
                "desktop_layout_mode" => {
                    if let Ok(m) = v.parse::<u8>() {
                        s.desktop_layout_mode = m.min(2);
                    }
                }
                "desktop_slots" => {
                    let parts: Vec<u8> = v
                        .split(',')
                        .filter_map(|p| p.trim().parse::<u8>().ok())
                        .collect();
                    if parts.len() == 4 {
                        s.desktop_slots =
                            Self::sanitize_desktop_slots([parts[0], parts[1], parts[2], parts[3]]);
                    }
                }
                "desktop_top_split_x" => {
                    if let Ok(val) = v.parse::<u16>() {
                        s.desktop_top_split_x = val.clamp(220, 780);
                    }
                }
                "desktop_bot_split_x" => {
                    if let Ok(val) = v.parse::<u16>() {
                        s.desktop_bot_split_x = val.clamp(220, 780);
                    }
                }
                "desktop_split_y" => {
                    if let Ok(val) = v.parse::<u16>() {
                        s.desktop_split_y = val.clamp(220, 780);
                    }
                }
                "desktop_inspector_width" => {
                    if let Ok(val) = v.parse::<u16>() {
                        s.desktop_inspector_width = val.clamp(220, 520);
                    }
                }
                "desktop_inspector_right" => s.desktop_inspector_right = v == "true" || v == "1",
                "desktop_wide_on_top" => s.desktop_wide_on_top = v == "true" || v == "1",
                "auto_check_updates" => s.auto_check_updates = v == "true" || v == "1",
                "update_url" if !v.is_empty() => {
                    s.update_url = if v
                        == "https://api.github.com/repos/ImNickFery/subs-editor-app/releases/latest"
                    {
                        "https://api.github.com/repos/ImNickFery/SubsEditor/releases/latest"
                            .to_string()
                    } else {
                        v.to_string()
                    };
                }
                "update_token" => s.update_token = v.to_string(),
                _ => {}
            }
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bidi_ignores_ass_and_html_tags() {
        assert_eq!(detect_bidi_direction("{\\an8}سلام دنیا"), TextDirection::Rtl);
        assert_eq!(detect_bidi_direction("<i>Hello world</i>"), TextDirection::Ltr);
        assert_eq!(detect_bidi_direction("00:12:04 - تست"), TextDirection::Rtl);
        assert_eq!(detect_bidi_direction("... 123 ..."), TextDirection::Auto);
    }

    #[test]
    fn english_ui_with_persian_subtitles_stays_independent() {
        let s = AppSettings {
            ui_persian: false,
            ui_font_en: String::new(),
            sub_font_fa: "IRANSansX".to_string(),
            sub_dir_mode: TextDirection::Auto,
            ..AppSettings::default()
        };
        assert_eq!(s.resolve_ui_font(), "");
        assert!(s.resolve_cue_rtl("در تاریکی شب‌های صحرا"));
        assert_eq!(s.resolve_cue_font("در تاریکی شب‌های صحرا"), "IRANSansX");
        assert!(!s.resolve_cue_rtl("The wildlife documentary"));
        assert_eq!(s.resolve_cue_font("The wildlife documentary"), "");
    }

    #[test]
    fn settings_round_trip() {
        let orig = AppSettings {
            ui_persian: true,
            ui_font_fa: "Yekan Bakh".to_string(),
            ui_font_en: "Ravi".to_string(),
            sub_font_fa: "SF Arabic".to_string(),
            sub_font_en: "Vazirmatn".to_string(),
            sub_dir_mode: TextDirection::Rtl,
            rtl_player_punct_preview: true,
            show_ref_on_video: true,
            ref_video_on_top: false,
            auto_inherit_ref_style: false,
            follow_timeline: false,
            editor_auto_correct: true,
            playback_quality: PlaybackQuality::High,
            ui_style: UiStyle::Modern,
            accent_color: AccentColor::Rose,
            theme_mode: ThemeMode::Amoled,
            corner_style: CornerStyle::Soft,
            ui_scale: UiScalePreset::Large,
            list_density: ListDensity::Compact,
            video_stage_size: StageSizePreset::Large,
            compact_wf_size: StageSizePreset::Compact,
            waveform_theme: WaveformTheme::Accent,
            overlay_size: OverlaySizePreset::Large,
            overlay_bg_style: OverlayBgStyle::CleanOutline,
            nav_bar_top: true,
            waveform_above_video: true,
            swap_bar_sides: true,
            ref_below_editor: true,
            desktop_layout_mode: 1,
            desktop_slots: [1, 0, 3, 2],
            desktop_top_split_x: 610,
            desktop_bot_split_x: 380,
            desktop_split_y: 640,
            desktop_inspector_width: 360,
            desktop_inspector_right: true,
            desktop_wide_on_top: true,
            auto_check_updates: false,
            update_url: "https://example.com/update.json".to_string(),
            update_token: String::new(),
        };
        assert_eq!(AppSettings::decode(&orig.encode()), orig);
    }

    #[test]
    fn legacy_repo_update_url_migrates_to_subs_editor() {
        let legacy = "update_url=https://api.github.com/repos/ImNickFery/subs-editor-app/releases/latest\n";
        let decoded = AppSettings::decode(legacy);
        assert_eq!(
            decoded.update_url,
            "https://api.github.com/repos/ImNickFery/SubsEditor/releases/latest"
        );
    }

    #[test]
    fn display_bidi_wraps_per_line_for_standard_vs_player_preview() {
        // Standard RTL (OFF): RLE...PDF per line
        let std_out = format_subtitle_display_bidi("- سلام؟\n- خوبی!", true, false);
        assert_eq!(std_out, "\u{202B}- سلام؟\u{202C}\n\u{202B}- خوبی!\u{202C}");

        // 99% Player Preview (ON): LRE...PDF per line (strips existing BiDi marks first)
        let player_out = format_subtitle_display_bidi("\u{202B}؟سلام -\u{202C}\n- خوبی؟", true, true);
        assert_eq!(player_out, "\u{202A}؟سلام -\u{202C}\n\u{202A}- خوبی؟\u{202C}");

        // Pure English remains completely untouched when LTR
        assert_eq!(
            format_subtitle_display_bidi("- Hello world!", false, true),
            "- Hello world!"
        );

        // Multi-span neutral boundary splitter (including Persian ؟/، and preserving combining marks like هٔ)
        assert_eq!(split_bidi_neutral_boundaries("- سلام؟"), ("- ", "سلام", "؟"));
        assert_eq!(split_bidi_neutral_boundaries("؟سلام -"), ("؟", "سلام", " -"));
        assert_eq!(split_bidi_neutral_boundaries("خانهٔ من،"), ("", "خانهٔ من", "،"));
        assert_eq!(split_bidi_neutral_boundaries(" - "), (" - ", "", ""));
    }

    #[test]
    fn world_scripts_resolve_accurate_bidi_and_never_force_persian_font_on_hebrew_or_cjk() {
        let s = AppSettings {
            ui_persian: true,
            sub_font_fa: "Vazirmatn".to_string(),
            sub_font_en: "IRANSansX".to_string(),
            sub_dir_mode: TextDirection::Auto,
            ..AppSettings::default()
        };

        // Hebrew: RTL direction, System Default multi-script font (NOT Vazirmatn!)
        let he = "רואה את הפיצוץ פוגע איפה שרציתי.";
        assert!(s.resolve_cue_rtl(he));
        assert_eq!(s.resolve_cue_font(he), "");

        // Even with forced RTL mode, Hebrew still uses universal fallback ""
        let mut s_rtl = s.clone();
        s_rtl.sub_dir_mode = TextDirection::Rtl;
        assert_eq!(s_rtl.resolve_cue_font(he), "");

        // Persian & Arabic: RTL direction, Persian font
        assert!(s.resolve_cue_rtl("انفجار رو می‌بینی."));
        assert_eq!(s.resolve_cue_font("انفجار رو می‌بینی."), "Vazirmatn");

        // Chinese, Japanese, Korean, Hindi, Thai, Bengali, Tamil, Georgian, Armenian, Cyrillic, Greek:
        // All accurately LTR + universal multi-script font `""` (never forced onto IRANSansX/Vazirmatn!)
        for sample in [
            "你好世界，字幕测试",      // Simplified Chinese
            "繁體中文字幕測試",        // Traditional Chinese
            "こんにちは世界テスト",    // Japanese Hiragana/Kanji
            "カタカナテスト",          // Japanese Katakana
            "안녕하세요 자막 테스트",  // Korean Hangul
            "नमस्ते दुनिया उपशीर्षक",  // Hindi Devanagari
            "สวัสดีชาวโลก คำบรรยาย",   // Thai
            "হ্যালো বিশ্ব সাবটাইটেল",  // Bengali
            "வணக்கம் உலகம்",          // Tamil
            "გამარჯობა მსოფლიო",      // Georgian
            "Բարև աշխարհ",            // Armenian
            "Привет мир субтитры",    // Cyrillic Russian
            "Γεια σου κόσμε",         // Greek
            "សួស្តីពិភពលោក",           // Khmer
            "မင်္ဂလာပါ",               // Myanmar
            "ສະບາຍດີ",                 // Lao
            "ሰላም ዓለም",                 // Amharic Ethiopic
        ] {
            assert!(!s.resolve_cue_rtl(sample), "Expected LTR for: {sample}");
            assert_eq!(
                s.resolve_cue_font(sample),
                "",
                "Expected universal fallback font for: {sample}"
            );
        }

        // Pure Latin still respects user's chosen `sub_font_en`
        assert!(!s.resolve_cue_rtl("Hello world"));
        assert_eq!(s.resolve_cue_font("Hello world"), "IRANSansX");
    }
}
