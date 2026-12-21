//! Export helper bridging Blu-ray PGS (`SupCue`) bitmaps to **BDN XML + PNG** bundles.

use crate::pgs::SupCue;
use subcore::error::Result;
use subcore::formats::SaveOptions;
use subcore::formats::bdn_xml::BdnXmlFormat;
use subcore::formats::SubtitleFormat;
use subcore::model::{Cue, Subtitle};
use subcore::time::FrameRate;

/// A single generated PNG frame inside a BDN XML export bundle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BdnPngAsset {
    /// Relative PNG filename referenced by `<Graphic>` (e.g. `"sub_0001.png"`).
    pub filename: String,
    /// Encoded PNG bytes (zero-dependency uncompressed DEFLATE PNG).
    pub png_bytes: Vec<u8>,
}

/// Complete Blu-ray BDN XML descriptor paired with its rendered PNG frames.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BdnExportBundle {
    /// Serialized BDN XML descriptor text.
    pub xml: String,
    /// Rendered PNG image assets matching the `<Graphic>` entries in `xml`.
    pub assets: Vec<BdnPngAsset>,
}

/// Converts decoded [`SupCue`] frames into a ready-to-write BDN XML descriptor + PNG assets.
pub fn export_pgs_to_bdn(cues: &[SupCue], fps: FrameRate, language: &str) -> Result<BdnExportBundle> {
    let mut sub = Subtitle::new();
    sub.frame_rate = Some(fps);
    sub.metadata.insert("language".into(), language.to_string());

    let mut assets = Vec::with_capacity(cues.len());
    for (i, sc) in cues.iter().enumerate() {
        let filename = format!("sub_{:04}.png", i + 1);
        let rgba = sc.bitmap.to_rgba();
        let (trimmed, off_x, off_y) = rgba
            .trim_transparent_bounds(0)
            .unwrap_or((rgba.clone(), 0, 0));
        let png_bytes = trimmed.to_png_bytes();

        let mut cue = Cue::new(i + 1, sc.start, sc.end, filename.clone());
        cue.extra.insert("bdn_graphic".into(), filename.clone());
        cue.extra
            .insert("bdn_width".into(), trimmed.width.to_string());
        cue.extra
            .insert("bdn_height".into(), trimmed.height.to_string());
        cue.extra
            .insert("bdn_x".into(), (sc.x as u32 + off_x).to_string());
        cue.extra
            .insert("bdn_y".into(), (sc.y as u32 + off_y).to_string());
        if sc.is_forced {
            cue.extra.insert("bdn_forced".into(), "True".into());
        }
        sub.cues.push(cue);
        assets.push(BdnPngAsset {
            filename,
            png_bytes,
        });
    }

    let xml_bytes = BdnXmlFormat.format_raw_bytes(
        &sub,
        Some(fps),
        &SaveOptions {
            frame_rate: Some(fps),
            ..Default::default()
        },
    )?;
    let xml = String::from_utf8(xml_bytes).unwrap_or_default();
    Ok(BdnExportBundle { xml, assets })
}
