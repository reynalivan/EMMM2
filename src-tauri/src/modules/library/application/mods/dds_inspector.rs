//! Pure read-only DDS header inspection and bounded RGBA decoding.
//!
//! Keeps DDS texture parsing isolated from mod thumbnail/gallery discovery
//! (`preview_visibility` / `IMAGE_EXTENSIONS`) so `.dds` assets never leak into
//! user-facing thumbnail pickers.

use crate::shared::errors::AppError;
use serde::Serialize;
use std::path::Path;

const DDS_MAGIC: &[u8; 4] = b"DDS ";
const DDS_HEADER_SIZE: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct DdsHeaderInfo {
    pub width: u32,
    pub height: u32,
    pub mipmap_count: u32,
    pub fourcc: Option<String>,
    pub has_dx10_header: bool,
    pub dxgi_format: Option<u32>,
    pub is_srgb: bool,
    #[specta(type = f64)]
    pub file_size_bytes: u64,
}

pub fn is_srgb_dxgi_format(dxgi_format: Option<u32>) -> bool {
    matches!(dxgi_format, Some(29 | 72 | 75 | 78 | 91 | 93 | 99))
}

fn read_u32_le(bytes: &[u8], offset: usize) -> Option<u32> {
    let slice = bytes.get(offset..offset + 4)?;
    Some(u32::from_le_bytes(slice.try_into().ok()?))
}

fn parse_fourcc(bytes: &[u8], offset: usize) -> Option<String> {
    let slice = bytes.get(offset..offset + 4)?;
    if slice.iter().all(|b| *b == 0) {
        return None;
    }
    let text = slice
        .iter()
        .map(|b| {
            if b.is_ascii_graphic() {
                *b as char
            } else {
                '?'
            }
        })
        .collect();
    Some(text)
}

/// Parses structural metadata from a DDS header buffer without decoding pixels.
pub fn parse_dds_header(bytes: &[u8], file_size_bytes: u64) -> Result<DdsHeaderInfo, AppError> {
    if bytes.len() < DDS_HEADER_SIZE || &bytes[0..4] != DDS_MAGIC {
        return Err(AppError::Validation("Invalid DDS header signature".into()));
    }
    let header_size = read_u32_le(bytes, 4).unwrap_or(0);
    if header_size != 124 {
        return Err(AppError::Validation(format!(
            "Unsupported DDS header size: {header_size}"
        )));
    }
    let height = read_u32_le(bytes, 12).unwrap_or(0);
    let width = read_u32_le(bytes, 16).unwrap_or(0);
    let mipmap_count = read_u32_le(bytes, 28).unwrap_or(1).max(1);
    let fourcc = parse_fourcc(bytes, 84);
    let has_dx10_header = fourcc.as_deref() == Some("DX10");
    let dxgi_format = if has_dx10_header {
        read_u32_le(bytes, 128)
    } else {
        None
    };

    if width == 0 || height == 0 {
        return Err(AppError::Validation(
            "DDS texture has zero dimensions".into(),
        ));
    }

    Ok(DdsHeaderInfo {
        width,
        height,
        mipmap_count,
        fourcc,
        has_dx10_header,
        dxgi_format,
        is_srgb: is_srgb_dxgi_format(dxgi_format),
        file_size_bytes,
    })
}

/// Reads and validates a DDS file's header metadata from disk.
pub fn inspect_dds_file(path: &Path) -> Result<DdsHeaderInfo, AppError> {
    use std::io::Read;

    let metadata = std::fs::metadata(path)?;
    if !metadata.is_file() {
        return Err(AppError::NotFound("DDS file does not exist".into()));
    }
    let file = std::fs::File::open(path)?;
    let mut header = [0_u8; 148];
    let mut read_total = 0;
    let mut limited = file.take(header.len() as u64);
    loop {
        let n = limited.read(&mut header[read_total..])?;
        if n == 0 || read_total + n == header.len() {
            read_total += n;
            break;
        }
        read_total += n;
    }
    parse_dds_header(&header[..read_total], metadata.len())
}

/// Estimates GPU VRAM bytes for a 2D DDS texture from its header without decoding pixels.
///
/// Uses standard block-compressed footprints:
/// - `BC1`/`DXT1`, `BC4`/`ATI1`: 8 bytes per 4x4 block (0.5 B/px)
/// - `BC2`/`DXT3`, `BC3`/`DXT5`, `BC5`/`ATI2`, `BC6H`, `BC7`: 16 bytes per 4x4 block (1.0 B/px)
/// - Uncompressed RGBA8/unknown: 4 bytes/pixel
///
/// Adds ~33% overhead when mipmaps are present (`mipmap_count > 1`).
pub fn estimate_dds_vram_bytes(
    width: u32,
    height: u32,
    mipmap_count: u32,
    fourcc: Option<&str>,
    dxgi_format: Option<u32>,
) -> u64 {
    let w = width as u64;
    let h = height as u64;
    if w == 0 || h == 0 {
        return 0;
    }
    let blocks = w.div_ceil(4).saturating_mul(h.div_ceil(4));
    let base_bytes = match (dxgi_format, fourcc) {
        (Some(70..=72 | 79..=81), _) | (_, Some("DXT1" | "ATI1" | "BC4U" | "BC4S")) => {
            blocks.saturating_mul(8)
        }
        (Some(73..=78 | 82..=84 | 94..=99), _)
        | (_, Some("DXT2" | "DXT3" | "DXT4" | "DXT5" | "ATI2" | "BC5U" | "BC5S")) => {
            blocks.saturating_mul(16)
        }
        _ => w.saturating_mul(h).saturating_mul(4),
    };
    if mipmap_count > 1 {
        base_bytes.saturating_mul(4) / 3
    } else {
        base_bytes
    }
}

/// Decodes a bounded DDS texture into a PNG byte buffer for preview inspection.
/// Supports DX10 BC7/BC4/BC5/RGBA8/BGRA8 as well as legacy DXT1/DXT3/DXT5 layouts.
pub fn decode_dds_preview_png(path: &Path) -> Result<(DdsHeaderInfo, Vec<u8>), AppError> {
    let (header, image) =
        crate::modules::library::application::mods::dds_decoder::decode_dds_to_image(path)?;

    let mut png_bytes = Vec::new();
    image
        .write_to(
            &mut std::io::Cursor::new(&mut png_bytes),
            image::ImageFormat::Png,
        )
        .map_err(|e| AppError::Io(format!("Failed to encode DDS preview PNG: {e}")))?;
    Ok((header, png_bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_dds_header(
        width: u32,
        height: u32,
        mips: u32,
        fourcc: &[u8; 4],
        dxgi: Option<u32>,
    ) -> Vec<u8> {
        let mut buf = vec![0_u8; if dxgi.is_some() { 148 } else { 128 }];
        buf[0..4].copy_from_slice(DDS_MAGIC);
        buf[4..8].copy_from_slice(&124_u32.to_le_bytes());
        buf[12..16].copy_from_slice(&height.to_le_bytes());
        buf[16..20].copy_from_slice(&width.to_le_bytes());
        buf[28..32].copy_from_slice(&mips.to_le_bytes());
        buf[84..88].copy_from_slice(fourcc);
        if let Some(fmt) = dxgi {
            buf[128..132].copy_from_slice(&fmt.to_le_bytes());
        }
        buf
    }

    #[test]
    fn parses_dxt5_and_dx10_dds_headers() {
        let dxt5 = synthetic_dds_header(1024, 512, 10, b"DXT5", None);
        let info = parse_dds_header(&dxt5, 512_000).unwrap();
        assert_eq!(info.width, 1024);
        assert_eq!(info.height, 512);
        assert_eq!(info.mipmap_count, 10);
        assert_eq!(info.fourcc.as_deref(), Some("DXT5"));
        assert!(!info.has_dx10_header);
        assert_eq!(info.dxgi_format, None);

        let dx10 = synthetic_dds_header(2048, 2048, 1, b"DX10", Some(98));
        let dx10_info = parse_dds_header(&dx10, 4_000_000).unwrap();
        assert!(dx10_info.has_dx10_header);
        assert_eq!(dx10_info.dxgi_format, Some(98));
        assert!(!dx10_info.is_srgb);

        let dx10_srgb = synthetic_dds_header(1024, 1024, 1, b"DX10", Some(99));
        let dx10_srgb_info = parse_dds_header(&dx10_srgb, 1_000_000).unwrap();
        assert!(dx10_srgb_info.is_srgb);
    }

    #[test]
    fn rejects_invalid_dds_signatures() {
        assert!(parse_dds_header(b"NOT_A_DDS", 9).is_err());
        let zero = synthetic_dds_header(0, 256, 1, b"DXT1", None);
        assert!(parse_dds_header(&zero, 128).is_err());
    }

    #[test]
    fn estimates_vram_for_compressed_uncompressed_and_mipmapped_dds() {
        assert_eq!(
            estimate_dds_vram_bytes(2048, 2048, 1, Some("DXT1"), None),
            2 * 1024 * 1024
        );
        assert_eq!(
            estimate_dds_vram_bytes(4096, 4096, 1, Some("DX10"), Some(98)),
            16 * 1024 * 1024
        );
        assert_eq!(
            estimate_dds_vram_bytes(2048, 2048, 1, Some("DX10"), Some(28)),
            16 * 1024 * 1024
        );
        assert_eq!(
            estimate_dds_vram_bytes(4096, 4096, 12, Some("DXT5"), None),
            (16 * 1024 * 1024 * 4) / 3
        );
        assert_eq!(estimate_dds_vram_bytes(0, 512, 1, Some("DXT5"), None), 0);
    }
}
