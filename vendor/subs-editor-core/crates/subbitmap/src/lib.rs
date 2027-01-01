//! # `subbitmap`
//!
//! Zero-dependency Pure-Rust bitmap subtitle codecs for the `subcore` workspace:
//! - **Blu-ray PGS / SUP (`.sup`)** — full binary load & save (`PCS`, `WDS`, `PDS`, `ODS`
//!   multi-fragment reassembly, `END`, RLE codec, 90 kHz PTS timing).
//! - **DVD VobSub (`.idx` + `.sub`)** — `.idx` load & save (`rrggbb` and `aarrggbb`),
//!   MPEG-2 PS private_stream_1 demuxer, SPU control table & 2-bpp interlaced RLE codec.
//! - **DVB Subtitles (ETS 300 743)** — safe `PES` parser + 2/4/8-bpp RLE region decoder.
//! - **BDN XML + PNG exporter** — converts decoded PGS cues directly into BDN XML + PNG assets.
//! - **Bitmap & OCR prep** — BT.709 YCbCr ↔ RGB, transparent-bounds trimming, OCR binarization,
//!   and uncompressed-DEFLATE PNG writer.

pub mod bdn;
pub mod bitmap;
pub mod dvbsub;
pub mod pgs;
pub mod vobsub;

pub use bdn::{BdnExportBundle, BdnPngAsset, export_pgs_to_bdn};
pub use bitmap::{IndexedBitmap, RgbaBitmap, RgbaColor, rgba_to_ycbcr_bt709, ycbcr_bt709_to_rgba};
pub use dvbsub::{
    DvbDisplayDefinition, DvbSubPes, DvbSubRegion, decode_dvbsub_segments, parse_dvbsub_pes,
};
pub use pgs::{
    PgsStreamInfo, SupCue, detect_pgs_frame_rate, encode_pgs, parse_pgs, parse_pgs_with_info,
    pgs_fps_code_to_f64,
};
pub use vobsub::{
    VobSubCue, VobSubIndex, decode_vobsub_spu, encode_vobsub_idx, encode_vobsub_spu,
    extract_vobsub_cues,
};
