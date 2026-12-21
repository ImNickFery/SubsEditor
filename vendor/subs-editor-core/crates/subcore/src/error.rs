//! Error and diagnostic types for `subcore`.

use std::fmt;

/// Severity of a non-fatal parse diagnostic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WarningSeverity {
    /// Informational note (e.g., BOM stripped, minor whitespace normalized).
    Info,
    /// Recoverable anomaly (e.g., missing cue index, dot instead of comma).
    Warning,
    /// Serious issue that required fallback recovery (e.g., malformed timestamp).
    Error,
}

/// Non-fatal diagnostic recorded during parsing or serialization.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseWarning {
    /// 1-based line number in the source text, if applicable.
    pub line: Option<usize>,
    /// Severity level.
    pub severity: WarningSeverity,
    /// Short machine-readable code (e.g. `srt.missing_index`).
    pub code: &'static str,
    /// Human-readable description.
    pub message: String,
}

impl ParseWarning {
    /// Creates a new warning diagnostic.
    pub fn new(
        line: Option<usize>,
        severity: WarningSeverity,
        code: &'static str,
        message: impl Into<String>,
    ) -> Self {
        Self {
            line,
            severity,
            code,
            message: message.into(),
        }
    }
}

impl fmt::Display for ParseWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(line) = self.line {
            write!(f, "[{:?} @ line {}] ({}) {}", self.severity, line, self.code, self.message)
        } else {
            write!(f, "[{:?}] ({}) {}", self.severity, self.code, self.message)
        }
    }
}

/// Unified error type returned by `subcore` operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubError {
    /// The input format could not be detected or is unsupported.
    UnsupportedFormat(String),
    /// A format-specific parse error prevented loading the subtitle.
    ParseError {
        /// Format identifier.
        format: String,
        /// Optional 1-based line number.
        line: Option<usize>,
        /// Error detail.
        message: String,
    },
    /// Invalid timestamp text or out-of-range value.
    InvalidTimestamp(String),
    /// Invalid frame rate specification.
    InvalidFrameRate(String),
    /// Invalid encoding or decoding failure.
    EncodingError(String),
    /// Invalid index or argument passed to an editing/sync operation.
    InvalidArgument(String),
    /// I/O error wrapper.
    Io(String),
}

impl fmt::Display for SubError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedFormat(s) => write!(f, "unsupported subtitle format: {s}"),
            Self::ParseError {
                format,
                line: Some(line),
                message,
            } => write!(f, "failed to parse {format} at line {line}: {message}"),
            Self::ParseError {
                format,
                line: None,
                message,
            } => write!(f, "failed to parse {format}: {message}"),
            Self::InvalidTimestamp(s) => write!(f, "invalid timestamp: {s}"),
            Self::InvalidFrameRate(s) => write!(f, "invalid frame rate: {s}"),
            Self::EncodingError(s) => write!(f, "encoding error: {s}"),
            Self::InvalidArgument(s) => write!(f, "invalid argument: {s}"),
            Self::Io(s) => write!(f, "I/O error: {s}"),
        }
    }
}

impl std::error::Error for SubError {}

impl From<std::io::Error> for SubError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err.to_string())
    }
}

/// Convenience result alias for `subcore`.
pub type Result<T> = std::result::Result<T, SubError>;
