//! Subtitle format trait, registry, confidence-based auto-detection, and codecs.

pub mod ass;
pub mod bdn_xml;
pub mod cavena890;
pub mod csv;
pub mod davinci_edl;
pub mod dcinema;
pub mod dvd_studio_pro;
pub mod ebu_stl;
pub mod ebu_tt_d;
pub mod f4_text;
pub mod itt;
pub mod json;
pub mod lrc;
pub mod microdvd;
pub mod mpl2;
pub mod pac;
pub mod plaintext;
pub mod sami;
pub mod sbv;
pub mod scc;
pub mod srt;
pub mod srv3;
pub mod subviewer;
pub mod tmplayer;
pub mod ttml;
pub mod vtt;
pub mod whisper_json;
pub mod wistia_json;
pub mod youtube_markdown;

use crate::encoding::{Encoding, decode_auto, decode_with, encode_with};
use crate::error::{ParseWarning, Result, SubError, WarningSeverity};
use crate::model::Subtitle;
use crate::time::FrameRate;

/// Result of parsing a subtitle file or text.
#[derive(Debug, Clone)]
pub struct ParseReport {
    /// Parsed subtitle document.
    pub subtitle: Subtitle,
    /// Detected format identifier (e.g. `"srt"`, `"vtt"`, `"ass"`).
    pub format_id: &'static str,
    /// Detected format display name.
    pub format_name: &'static str,
    /// Confidence score (0–100) from format auto-detection.
    pub confidence: u8,
    /// Detected character encoding.
    pub encoding: Encoding,
    /// Non-fatal diagnostics encountered during parsing.
    pub warnings: Vec<ParseWarning>,
}

/// Options controlling subtitle parsing.
#[derive(Debug, Clone, Default)]
pub struct ParseOptions {
    /// Explicit encoding override (if `None`, auto-detects BOM / UTF-8 / Win-1256 / Win-1252).
    pub encoding: Option<Encoding>,
    /// Explicit format ID override (if `None`, auto-detects by confidence score).
    pub format: Option<String>,
    /// Optional frame rate for frame-based formats (e.g. MicroDVD).
    pub frame_rate: Option<FrameRate>,
}

/// Options controlling subtitle serialization.
#[derive(Debug, Clone)]
pub struct SaveOptions {
    /// Target encoding (defaults to UTF-8).
    pub encoding: Encoding,
    /// Line ending style (`"\n"` or `"\r\n"`).
    pub line_ending: &'static str,
    /// Frame rate override for frame-based formats (e.g. MicroDVD).
    pub frame_rate: Option<FrameRate>,
}

impl Default for SaveOptions {
    fn default() -> Self {
        Self {
            encoding: Encoding::Utf8,
            line_ending: "\n",
            frame_rate: None,
        }
    }
}

/// Trait implemented by every subtitle format codec.
pub trait SubtitleFormat: Send + Sync {
    /// Short lowercase identifier (e.g. `"srt"`, `"vtt"`, `"ass"`).
    fn id(&self) -> &'static str;

    /// Human-readable name (e.g. `"SubRip"`, `"WebVTT"`).
    fn name(&self) -> &'static str;

    /// File extensions handled by this format (without leading dot).
    fn extensions(&self) -> &'static [&'static str];

    /// Whether this format stores frame numbers rather than absolute timestamps.
    fn is_frame_based(&self) -> bool {
        false
    }

    /// Whether this format is a binary container (e.g. EBU STL) rather than text.
    fn is_binary(&self) -> bool {
        false
    }

    /// Confidence score (0–100) that raw `bytes` belong to this binary format.
    fn detect_bytes(&self, _bytes: &[u8]) -> u8 {
        0
    }

    /// Confidence score (0–100) that `text` belongs to this format.
    fn detect(&self, text: &str) -> u8;

    /// Parses raw bytes directly (overridden by binary formats such as EBU STL).
    fn parse_raw_bytes(
        &self,
        bytes: &[u8],
        fps: Option<FrameRate>,
        warnings: &mut Vec<ParseWarning>,
    ) -> Result<Subtitle> {
        let decoded = decode_auto(bytes)?;
        self.parse(&decoded.text, fps, warnings)
    }

    /// Serializes directly to raw bytes (overridden by binary formats such as EBU STL).
    fn format_raw_bytes(
        &self,
        sub: &Subtitle,
        fps: Option<FrameRate>,
        opts: &SaveOptions,
    ) -> Result<Vec<u8>> {
        let text = self.format(sub, fps)?;
        let with_eol = if opts.line_ending == "\n" {
            text
        } else {
            text.replace('\n', opts.line_ending)
        };
        encode_with(&with_eol, opts.encoding)
    }

    /// Parses LF-normalized UTF-8 text into a [`Subtitle`], recording non-fatal warnings.
    fn parse(
        &self,
        text: &str,
        fps: Option<FrameRate>,
        warnings: &mut Vec<ParseWarning>,
    ) -> Result<Subtitle>;

    /// Serializes a [`Subtitle`] to LF-normalized UTF-8 text.
    fn format(&self, sub: &Subtitle, fps: Option<FrameRate>) -> Result<String>;
}

/// Registry holding all built-in and user-registered [`SubtitleFormat`] codecs.
pub struct FormatRegistry {
    formats: Vec<Box<dyn SubtitleFormat>>,
}

impl Default for FormatRegistry {
    fn default() -> Self {
        Self::with_builtins()
    }
}

impl FormatRegistry {
    /// Creates an empty registry.
    pub fn empty() -> Self {
        Self {
            formats: Vec::new(),
        }
    }

    /// Creates a registry pre-loaded with all built-in formats.
    pub fn with_builtins() -> Self {
        let mut reg = Self::empty();
        reg.register(Box::new(srt::SrtFormat));
        reg.register(Box::new(vtt::VttFormat));
        reg.register(Box::new(ass::AssFormat));
        reg.register(Box::new(ass::SsaFormat));
        reg.register(Box::new(sami::SamiFormat));
        reg.register(Box::new(sbv::SbvFormat));
        reg.register(Box::new(srv3::Srv3Format));
        reg.register(Box::new(scc::SccFormat));
        reg.register(Box::new(ebu_stl::EbuStlFormat));
        reg.register(Box::new(ebu_tt_d::EbuTtDFormat));
        reg.register(Box::new(itt::ItunesTimedTextFormat));
        reg.register(Box::new(davinci_edl::DaVinciResolveMarkerEdlFormat));
        reg.register(Box::new(pac::PacFormat));
        reg.register(Box::new(cavena890::Cavena890Format));
        reg.register(Box::new(dcinema::DCinemaFormat));
        reg.register(Box::new(bdn_xml::BdnXmlFormat));
        reg.register(Box::new(dvd_studio_pro::DvdStudioProFormat));
        reg.register(Box::new(f4_text::F4TextFormat));
        reg.register(Box::new(youtube_markdown::YouTubeMarkdownFormat));
        reg.register(Box::new(wistia_json::WistiaJsonFormat));
        reg.register(Box::new(microdvd::MicroDvdFormat));
        reg.register(Box::new(ttml::TtmlFormat));
        reg.register(Box::new(subviewer::SubViewerFormat));
        reg.register(Box::new(mpl2::Mpl2Format));
        reg.register(Box::new(tmplayer::TmPlayerFormat));
        reg.register(Box::new(lrc::LrcFormat));
        reg.register(Box::new(csv::CsvFormat));
        reg.register(Box::new(whisper_json::WhisperJsonFormat));
        reg.register(Box::new(json::JsonFormat));
        reg.register(Box::new(plaintext::PlainTextFormat));
        reg
    }

    /// Registers a new format codec.
    pub fn register(&mut self, fmt: Box<dyn SubtitleFormat>) {
        self.formats.push(fmt);
    }

    /// Returns all registered formats.
    pub fn all(&self) -> &[Box<dyn SubtitleFormat>] {
        &self.formats
    }

    /// Finds a format by exact ID or extension alias (case-insensitive).
    pub fn find(&self, id_or_ext: &str) -> Option<&dyn SubtitleFormat> {
        let key = id_or_ext
            .trim()
            .trim_start_matches('.')
            .to_ascii_lowercase();
        self.formats
            .iter()
            .find(|f| f.id() == key)
            .or_else(|| {
                self.formats
                    .iter()
                    .find(|f| f.extensions().iter().any(|e| *e == key))
            })
            .map(|b| b.as_ref())
    }

    /// Scores every registered format and returns `(format, score)` sorted descending.
    pub fn rank_candidates(&self, text: &str) -> Vec<(&dyn SubtitleFormat, u8)> {
        let mut scored: Vec<(&dyn SubtitleFormat, u8)> = self
            .formats
            .iter()
            .map(|f| (f.as_ref(), f.detect(text)))
            .filter(|&(_, s)| s > 0)
            .collect();
        scored.sort_by_key(|a| std::cmp::Reverse(a.1));
        scored
    }

    /// Detects the best-matching format for `text`.
    pub fn detect(&self, text: &str) -> Option<(&dyn SubtitleFormat, u8)> {
        self.rank_candidates(text).into_iter().next()
    }

    /// Parses raw bytes with automatic binary/text format and encoding detection.
    pub fn parse_bytes(&self, bytes: &[u8], opts: &ParseOptions) -> Result<ParseReport> {
        let mut warnings = Vec::new();

        // Check explicit binary format override or binary auto-detection first.
        if let Some(ref fid) = opts.format
            && let Some(fmt) = self.find(fid)
            && fmt.is_binary()
        {
            let mut subtitle = fmt.parse_raw_bytes(bytes, opts.frame_rate, &mut warnings)?;
            subtitle.source_format = Some(fmt.id().to_string());
            subtitle.source_encoding = Some("binary".into());
            subtitle.ensure_ids();
            return Ok(ParseReport {
                subtitle,
                format_id: fmt.id(),
                format_name: fmt.name(),
                confidence: 100,
                encoding: Encoding::Iso8859_1,
                warnings,
            });
        }

        if opts.format.is_none() {
            let mut best_bin: Option<(&dyn SubtitleFormat, u8)> = None;
            for f in &self.formats {
                if f.is_binary() {
                    let s = f.detect_bytes(bytes);
                    if s >= 70 && best_bin.is_none_or(|(_, bs)| s > bs) {
                        best_bin = Some((f.as_ref(), s));
                    }
                }
            }
            if let Some((fmt, confidence)) = best_bin {
                let mut subtitle = fmt.parse_raw_bytes(bytes, opts.frame_rate, &mut warnings)?;
                subtitle.source_format = Some(fmt.id().to_string());
                subtitle.source_encoding = Some("binary".into());
                subtitle.ensure_ids();
                return Ok(ParseReport {
                    subtitle,
                    format_id: fmt.id(),
                    format_name: fmt.name(),
                    confidence,
                    encoding: Encoding::Iso8859_1,
                    warnings,
                });
            }
        }

        let decoded = match opts.encoding {
            Some(enc) => decode_with(bytes, enc)?,
            None => decode_auto(bytes)?,
        };
        if decoded.had_bom {
            warnings.push(ParseWarning::new(
                None,
                WarningSeverity::Info,
                "encoding.bom_stripped",
                format!("Stripped BOM ({})", decoded.encoding.name()),
            ));
        }

        let (fmt, confidence) = if let Some(ref fid) = opts.format {
            let f = self
                .find(fid)
                .ok_or_else(|| SubError::UnsupportedFormat(fid.clone()))?;
            (f, 100)
        } else {
            self.detect(&decoded.text)
                .ok_or_else(|| SubError::UnsupportedFormat("could not detect format".into()))?
        };

        let mut subtitle = fmt.parse(&decoded.text, opts.frame_rate, &mut warnings)?;
        subtitle.source_format = Some(fmt.id().to_string());
        subtitle.source_encoding = Some(decoded.encoding.name().to_string());
        subtitle.ensure_ids();

        Ok(ParseReport {
            subtitle,
            format_id: fmt.id(),
            format_name: fmt.name(),
            confidence,
            encoding: decoded.encoding,
            warnings,
        })
    }

    /// Serializes a [`Subtitle`] to bytes in the target format ID/extension.
    pub fn save_bytes(
        &self,
        sub: &Subtitle,
        format_id: &str,
        opts: &SaveOptions,
    ) -> Result<Vec<u8>> {
        let fmt = self
            .find(format_id)
            .ok_or_else(|| SubError::UnsupportedFormat(format_id.to_string()))?;
        fmt.format_raw_bytes(sub, opts.frame_rate.or(sub.frame_rate), opts)
    }

    /// Convenience helper: parses a file from disk.
    pub fn parse_file(
        &self,
        path: &std::path::Path,
        opts: &ParseOptions,
    ) -> Result<ParseReport> {
        let bytes = std::fs::read(path)?;
        let mut effective = opts.clone();
        if effective.format.is_none()
            && !self
                .formats
                .iter()
                .any(|f| f.is_binary() && f.detect_bytes(&bytes) >= 70)
            && let Some(ext) = path.extension().and_then(|e| e.to_str())
        {
            let decoded = match effective.encoding {
                Some(enc) => decode_with(&bytes, enc)?,
                None => decode_auto(&bytes)?,
            };
            if self.detect(&decoded.text).is_none_or(|(_, s)| s < 40)
                && let Some(f) = self.find(ext)
            {
                effective.format = Some(f.id().to_string());
            }
        }
        self.parse_bytes(&bytes, &effective)
    }

    /// Convenience helper: writes a subtitle document to disk.
    pub fn save_file(
        &self,
        sub: &Subtitle,
        path: &std::path::Path,
        format_id: Option<&str>,
        opts: &SaveOptions,
    ) -> Result<()> {
        let fid = format_id
            .or_else(|| path.extension().and_then(|e| e.to_str()))
            .or(sub.source_format.as_deref())
            .ok_or_else(|| SubError::UnsupportedFormat("no format or extension provided".into()))?;
        let bytes = self.save_bytes(sub, fid, opts)?;
        std::fs::write(path, bytes)?;
        Ok(())
    }
}
