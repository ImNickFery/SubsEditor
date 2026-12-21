//! # `subcore`
//!
//! A high-precision, zero-dependency Rust subtitle engine inspired by
//! [Subtitle Edit (`libse`)](https://github.com/SubtitleEdit/subtitleedit) and
//! architected to eliminate its legacy limitations:
//!
//! - **Exact microsecond integer timing** ([`Timestamp`]) — zero floating-point drift.
//! - **Rational frame rates & SMPTE drop-frame math** ([`FrameRate`]).
//! - **Structured rich-text AST** ([`RichText`]) instead of fragile regex tag munging.
//! - **Built-in legacy encoding auto-detection** including Persian/Arabic **Windows-1256**,
//!   UTF-8/BOM, UTF-16 LE/BE, UTF-32 LE/BE, and Windows-1252.
//! - **First-class Persian (Farsi) / Arabic / Hebrew RTL & BiDi support** ([`rtl`]).
//! - **Confidence-scored multi-format registry** with 12 codecs ([`formats`]).
//! - **Audit-logged `FixCommonErrors` pipeline** with dry-run diff previews ([`fix`]).
//! - **Smart linguistic `AutoBreakLine`** (English & Persian conjunctions, tag-safe).
//! - **Broadcast QC linter** (Netflix EN/FA, BBC, EBU profiles) ([`qc`]).
//! - **Two-point & multi-point least-squares drift sync** and shot-change snapping ([`sync`]).
//! - **Built-in Undo/Redo history stack** ([`HistoryStack`]).

pub mod autobreak;
pub mod bridge;
pub mod cea708;
pub mod containers;
pub mod encoding;
pub mod encoding_cjk;
pub mod error;
pub mod fix;
pub mod formats;
pub mod history;
pub mod model;
pub mod ops;
pub mod qc;
pub mod richtext;
pub mod rtl;
pub mod search;
pub mod sync;
pub mod time;
pub mod tools;

pub use bridge::{OpenDocument, SessionHost, handle_stateless_json};
pub use encoding::Encoding;
pub use error::{ParseWarning, Result, SubError, WarningSeverity};
pub use fix::{FixChange, FixOptions, FixReport, FixRule, apply_fixes};
pub use formats::{FormatRegistry, ParseOptions, ParseReport, SaveOptions, SubtitleFormat};
pub use history::HistoryStack;
pub use model::{Color, Cue, StyleDef, Subtitle};
pub use qc::{QcIssue, QcProfile, QcReport, QcSeverity, check_qc};
pub use richtext::{RichText, Span, TextStyle};
pub use rtl::{BidiMode, DetectedScript};
pub use search::{SearchMatch, SearchOptions};
pub use sync::LinearSync;
pub use time::{FrameRate, Timestamp};
