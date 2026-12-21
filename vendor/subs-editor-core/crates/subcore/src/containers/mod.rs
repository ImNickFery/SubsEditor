//! Pure-Rust video container subtitle demuxers (**zero FFmpeg required!**).
//!
//! Supports listing and extracting embedded text subtitle tracks from:
//! - **Matroska (`.mkv` / `.mka` / `.webm`)** via native EBML parser ([`mkv`])
//! - **MP4 / M4V / MOV (`.mp4` / `.m4v` / `.mov`)** via native ISO BMFF box parser ([`mp4`])

pub mod chapters;
pub mod mkv;
pub mod mp4;
pub mod ts;

use crate::error::{Result, SubError};
use crate::model::Subtitle;

/// Container format detected from file magic bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ContainerKind {
    /// Matroska / WebM (EBML header `1A 45 DF A3`).
    Matroska,
    /// ISO Base Media File Format (`ftyp` box).
    Mp4,
    /// MPEG-2 Transport Stream (`.ts` / `.m2ts`).
    TransportStream,
}

/// Metadata describing a subtitle track inside a media container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubtitleTrackInfo {
    /// Container track number (or elementary PID for MPEG-TS/M2TS).
    pub track_number: u64,
    /// Codec identifier (e.g. `"S_TEXT/UTF8"`, `"S_TEXT/ASS"`, `"tx3g"`, `"DVB_SUBTITLE"`).
    pub codec_id: String,
    /// Optional ISO language code (e.g. `"eng"`, `"fas"`).
    pub language: Option<String>,
    /// Optional human-readable track name.
    pub name: Option<String>,
    /// Whether this track contains text subtitles (vs. bitmap/raw stream).
    pub is_text: bool,
}

/// Detects container type from magic bytes.
pub fn detect_container(bytes: &[u8]) -> Option<ContainerKind> {
    if mkv::is_mkv(bytes) {
        Some(ContainerKind::Matroska)
    } else if mp4::is_mp4(bytes) {
        Some(ContainerKind::Mp4)
    } else if ts::is_ts(bytes) {
        Some(ContainerKind::TransportStream)
    } else {
        None
    }
}

/// Lists all embedded subtitle tracks in an MKV, MP4, or MPEG-TS/M2TS byte buffer.
pub fn list_subtitle_tracks(bytes: &[u8]) -> Result<Vec<SubtitleTrackInfo>> {
    match detect_container(bytes) {
        Some(ContainerKind::Matroska) => mkv::list_tracks(bytes),
        Some(ContainerKind::Mp4) => mp4::list_tracks(bytes),
        Some(ContainerKind::TransportStream) => ts::list_tracks(bytes),
        None => Err(SubError::UnsupportedFormat(
            "unrecognized container (expected MKV/WebM, MP4/MOV, or TS/M2TS)".into(),
        )),
    }
}

/// Extracts a specific subtitle track (by `track_number`) into a [`Subtitle`].
pub fn extract_subtitle_track(bytes: &[u8], track_number: u64) -> Result<Subtitle> {
    match detect_container(bytes) {
        Some(ContainerKind::Matroska) => mkv::extract_track(bytes, track_number),
        Some(ContainerKind::Mp4) => mp4::extract_track(bytes, track_number),
        Some(ContainerKind::TransportStream) => Err(SubError::UnsupportedFormat(
            "MPEG-TS carries raw PES subtitle packets; use containers::ts::extract_pes_packets".into(),
        )),
        None => Err(SubError::UnsupportedFormat(
            "unrecognized container (expected MKV/WebM, MP4/MOV, or TS/M2TS)".into(),
        )),
    }
}
