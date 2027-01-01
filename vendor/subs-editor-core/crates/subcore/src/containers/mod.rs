//! Pure-Rust video container subtitle demuxers (**zero FFmpeg required!**).
//!
//! Supports listing and extracting embedded subtitle tracks from:
//! - **Matroska (`.mkv` / `.mka` / `.webm`)** via native EBML parser ([`mkv`])
//! - **MP4 / M4V / MOV (`.mp4` / `.m4v` / `.mov`)** via native ISO BMFF box parser ([`mp4`])
//! - **MPEG-2 Transport Stream (`.ts` / `.m2ts`)** via native PAT/PMT/PES + DVB Teletext ([`ts`])
//! - **MPEG-2 Program Stream / DVD VOB (`.vob` / `.mpg`)** via native Private Stream 1 parser ([`mpeg_ps`])

pub mod chapters;
pub mod mkv;
pub mod mp4;
pub mod mpeg_ps;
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
    /// MPEG-1/2 Program Stream / DVD VOB (`00 00 01 BA`).
    MpegPs,
}

/// Metadata describing a subtitle track inside a media container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubtitleTrackInfo {
    /// Container track number (elementary PID for TS/M2TS, or `0x20..=0x3F` stream ID for VOB).
    pub track_number: u64,
    /// Codec identifier (e.g. `"S_TEXT/UTF8"`, `"S_TEXT/ASS"`, `"tx3g"`, `"S_TELETEXT"`, `"S_VOBSUB"`).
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
    } else if mpeg_ps::is_mpeg_ps(bytes) {
        Some(ContainerKind::MpegPs)
    } else {
        None
    }
}

/// Lists all embedded subtitle tracks in an MKV, MP4, MPEG-TS/M2TS, or MPEG-PS/VOB buffer.
pub fn list_subtitle_tracks(bytes: &[u8]) -> Result<Vec<SubtitleTrackInfo>> {
    match detect_container(bytes) {
        Some(ContainerKind::Matroska) => mkv::list_tracks(bytes),
        Some(ContainerKind::Mp4) => mp4::list_tracks(bytes),
        Some(ContainerKind::TransportStream) => ts::list_tracks(bytes),
        Some(ContainerKind::MpegPs) => mpeg_ps::list_tracks(bytes),
        None => Err(SubError::UnsupportedFormat(
            "unrecognized container (expected MKV/WebM, MP4/MOV, TS/M2TS, or MPEG-PS/VOB)".into(),
        )),
    }
}

/// Extracts a specific text subtitle track (by `track_number`) into a [`Subtitle`].
/// Supports MKV, MP4, and MPEG-TS/M2TS **DVB Teletext** tracks directly.
pub fn extract_subtitle_track(bytes: &[u8], track_number: u64) -> Result<Subtitle> {
    match detect_container(bytes) {
        Some(ContainerKind::Matroska) => mkv::extract_track(bytes, track_number),
        Some(ContainerKind::Mp4) => mp4::extract_track(bytes, track_number),
        Some(ContainerKind::TransportStream) => {
            let tracks = ts::list_tracks(bytes)?;
            let is_ttx = tracks
                .iter()
                .find(|t| t.track_number == track_number)
                .is_some_and(|t| t.codec_id == "S_TELETEXT");
            if is_ttx {
                ts::extract_teletext_subtitle(bytes, Some(track_number as u16), None)
            } else {
                Err(SubError::UnsupportedFormat(
                    "bitmap MPEG-TS track; use containers::ts::extract_pes_packets".into(),
                ))
            }
        }
        Some(ContainerKind::MpegPs) => Err(SubError::UnsupportedFormat(
            "MPEG-PS/VOB carries bitmap DVD Subpictures; use containers::mpeg_ps::extract_merged_packs or subbitmap::vobsub::decode_vob_stream".into(),
        )),
        None => Err(SubError::UnsupportedFormat(
            "unrecognized container (expected MKV/WebM, MP4/MOV, TS/M2TS, or MPEG-PS/VOB)".into(),
        )),
    }
}
