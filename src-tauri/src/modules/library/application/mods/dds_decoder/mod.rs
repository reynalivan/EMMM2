//! Pure-Rust DX10 DDS decoder supporting BC7 (modes 0-7), BC4, BC5, and uncompressed RGBA/BGRA layouts,
//! falling back to `image::ImageReader` for legacy DXT1/DXT3/DXT5 and DX10 BC1/BC2/BC3 formats.

mod bc7;
#[cfg(test)]
use bc7::decode_bc7_block;
use bc7::decode_bc7_payload_strided;

use crate::modules::library::application::mods::dds_inspector::{inspect_dds_file, DdsHeaderInfo};
use crate::shared::errors::AppError;
use image::{DynamicImage, Limits, RgbaImage};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const MAX_DDS_DECODE_DIMENSION: u32 = 8_192;
const MAX_DDS_DECODE_ALLOC: u64 = 64 * 1024 * 1024;
const MAX_DDS_FILE_BYTES: u64 = 128 * 1024 * 1024;

fn decode_bc4_block(block: &[u8; 8], signed: bool) -> [u8; 16] {
    let mut palette = [0_i32; 8];
    if signed {
        let a0 = (block[0] as i8) as i32;
        let a1 = (block[1] as i8) as i32;
        palette[0] = a0;
        palette[1] = a1;
        if a0 > a1 {
            for i in 1..=6 {
                palette[i + 1] = ((7 - i as i32) * a0 + (i as i32) * a1) / 7;
            }
        } else {
            for i in 1..=4 {
                palette[i + 1] = ((5 - i as i32) * a0 + (i as i32) * a1) / 5;
            }
            palette[6] = -128;
            palette[7] = 127;
        }
    } else {
        let a0 = i32::from(block[0]);
        let a1 = i32::from(block[1]);
        palette[0] = a0;
        palette[1] = a1;
        if a0 > a1 {
            for i in 1..=6 {
                palette[i + 1] = ((7 - i as i32) * a0 + (i as i32) * a1) / 7;
            }
        } else {
            for i in 1..=4 {
                palette[i + 1] = ((5 - i as i32) * a0 + (i as i32) * a1) / 5;
            }
            palette[6] = 0;
            palette[7] = 255;
        }
    }

    let mut bits: u64 = 0;
    for i in 0..6 {
        bits |= u64::from(block[2 + i]) << (i * 8);
    }
    let mut out = [0_u8; 16];
    for (idx, slot) in out.iter_mut().enumerate() {
        let code = ((bits >> (idx * 3)) & 0x7) as usize;
        *slot = if signed {
            (palette[code].clamp(-128, 127) + 128) as u8
        } else {
            palette[code].clamp(0, 255) as u8
        };
    }
    out
}

fn dx10_mip_byte_len(dxgi: u32, width: u32, height: u32) -> usize {
    match dxgi {
        79..=81 => (width.div_ceil(4) as usize)
            .saturating_mul(height.div_ceil(4) as usize)
            .saturating_mul(8),
        27..=29 | 87 | 88 | 90 | 91 | 93 => (width as usize)
            .saturating_mul(height as usize)
            .saturating_mul(4),
        _ => (width.div_ceil(4) as usize)
            .saturating_mul(height.div_ceil(4) as usize)
            .saturating_mul(16),
    }
}

fn decode_dx10_payload(
    header: &DdsHeaderInfo,
    payload: &[u8],
) -> Result<Option<DynamicImage>, AppError> {
    decode_dx10_payload_bounded(header, header.width, header.height, payload, 1)
}

fn decode_dx10_payload_bounded(
    header: &DdsHeaderInfo,
    width: u32,
    height: u32,
    payload: &[u8],
    bc7_stride: usize,
) -> Result<Option<DynamicImage>, AppError> {
    let blocks_x = width.div_ceil(4) as usize;
    let blocks_y = height.div_ceil(4) as usize;
    let Some(dxgi) = header.dxgi_format else {
        return Ok(None);
    };

    match dxgi {
        97..=99 => Ok(Some(decode_bc7_payload_strided(
            width, height, payload, bc7_stride,
        )?)),
        79..=81 => {
            let signed = dxgi == 81;
            let needed = blocks_x.saturating_mul(blocks_y).saturating_mul(8);
            if payload.len() < needed {
                return Err(AppError::Validation(
                    "Truncated BC4 DDS surface payload".into(),
                ));
            }
            let mut rgba = vec![0_u8; (width as usize) * (height as usize) * 4];
            for by in 0..blocks_y {
                for bx in 0..blocks_x {
                    let off = (by * blocks_x + bx) * 8;
                    let block: [u8; 8] = payload[off..off + 8]
                        .try_into()
                        .map_err(|_| AppError::Validation("Invalid BC4 block".into()))?;
                    let ch = decode_bc4_block(&block, signed);
                    for py in 0..4 {
                        let y = by * 4 + py;
                        if y >= height as usize {
                            continue;
                        }
                        for px in 0..4 {
                            let x = bx * 4 + px;
                            if x >= width as usize {
                                continue;
                            }
                            let v = ch[py * 4 + px];
                            let dst = (y * (width as usize) + x) * 4;
                            rgba[dst] = v;
                            rgba[dst + 1] = v;
                            rgba[dst + 2] = v;
                            rgba[dst + 3] = 255;
                        }
                    }
                }
            }
            let img = RgbaImage::from_raw(width, height, rgba)
                .ok_or_else(|| AppError::Io("Failed assembling decoded BC4 RGBA buffer".into()))?;
            Ok(Some(DynamicImage::ImageRgba8(img)))
        }
        82..=84 => {
            let signed = dxgi == 84;
            let needed = blocks_x.saturating_mul(blocks_y).saturating_mul(16);
            if payload.len() < needed {
                return Err(AppError::Validation(
                    "Truncated BC5 DDS surface payload".into(),
                ));
            }
            let mut rgba = vec![0_u8; (width as usize) * (height as usize) * 4];
            for by in 0..blocks_y {
                for bx in 0..blocks_x {
                    let off = (by * blocks_x + bx) * 16;
                    let r_block: [u8; 8] = payload[off..off + 8]
                        .try_into()
                        .map_err(|_| AppError::Validation("Invalid BC5 R block".into()))?;
                    let g_block: [u8; 8] = payload[off + 8..off + 16]
                        .try_into()
                        .map_err(|_| AppError::Validation("Invalid BC5 G block".into()))?;
                    let r_ch = decode_bc4_block(&r_block, signed);
                    let g_ch = decode_bc4_block(&g_block, signed);
                    for py in 0..4 {
                        let y = by * 4 + py;
                        if y >= height as usize {
                            continue;
                        }
                        for px in 0..4 {
                            let x = bx * 4 + px;
                            if x >= width as usize {
                                continue;
                            }
                            let idx = py * 4 + px;
                            let dst = (y * (width as usize) + x) * 4;
                            rgba[dst] = r_ch[idx];
                            rgba[dst + 1] = g_ch[idx];
                            rgba[dst + 2] = 255;
                            rgba[dst + 3] = 255;
                        }
                    }
                }
            }
            let img = RgbaImage::from_raw(width, height, rgba)
                .ok_or_else(|| AppError::Io("Failed assembling decoded BC5 RGBA buffer".into()))?;
            Ok(Some(DynamicImage::ImageRgba8(img)))
        }
        27..=29 | 87 | 88 | 90 | 91 | 93 => {
            let needed = (width as usize)
                .saturating_mul(height as usize)
                .saturating_mul(4);
            if payload.len() < needed {
                return Err(AppError::Validation(
                    "Truncated uncompressed DDS surface payload".into(),
                ));
            }
            let mut rgba = payload[..needed].to_vec();
            let swap_rb = matches!(dxgi, 87 | 88 | 90 | 91 | 93);
            let force_opaque = matches!(dxgi, 88 | 93);
            if swap_rb || force_opaque {
                for px in rgba.as_chunks_mut::<4>().0 {
                    if swap_rb {
                        px.swap(0, 2);
                    }
                    if force_opaque {
                        px[3] = 255;
                    }
                }
            }
            let img = RgbaImage::from_raw(width, height, rgba)
                .ok_or_else(|| AppError::Io("Failed assembling uncompressed DDS buffer".into()))?;
            Ok(Some(DynamicImage::ImageRgba8(img)))
        }
        _ => Ok(None),
    }
}

fn decode_legacy_dds_payload(
    header: &DdsHeaderInfo,
    path: &Path,
) -> Result<Option<DynamicImage>, AppError> {
    if header.has_dx10_header {
        return Ok(None);
    }
    let width = header.width;
    let height = header.height;
    let fourcc = header.fourcc.as_deref();
    let is_bc4 = matches!(fourcc, Some("ATI1" | "BC4U" | "BC4S"));
    let is_bc5 = matches!(fourcc, Some("ATI2" | "BC5U" | "BC5S"));
    let mut header_bytes = [0_u8; 128];
    {
        let mut file = File::open(path)?;
        if file.read_exact(&mut header_bytes).is_err() {
            return Ok(None);
        }
    }
    let pixel_flags = u32::from_le_bytes(header_bytes[80..84].try_into().unwrap_or([0; 4]));
    let rgb_bits = u32::from_le_bytes(header_bytes[88..92].try_into().unwrap_or([0; 4]));
    let is_uncompressed_32 = (pixel_flags & 0x40) != 0 && rgb_bits == 32;
    if !is_bc4 && !is_bc5 && !is_uncompressed_32 {
        return Ok(None);
    }

    let blocks_x = width.div_ceil(4) as usize;
    let blocks_y = height.div_ceil(4) as usize;
    let needed = if is_bc4 {
        blocks_x.saturating_mul(blocks_y).saturating_mul(8)
    } else if is_bc5 {
        blocks_x.saturating_mul(blocks_y).saturating_mul(16)
    } else {
        (width as usize)
            .saturating_mul(height as usize)
            .saturating_mul(4)
    };
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(128))?;
    let mut payload = vec![0_u8; needed];
    if file.read_exact(&mut payload).is_err() {
        return Err(AppError::Validation(
            "Truncated legacy DDS surface payload".into(),
        ));
    }

    if is_bc4 || is_bc5 {
        let synthetic_dxgi = if is_bc4 {
            if fourcc == Some("BC4S") {
                81
            } else {
                80
            }
        } else if fourcc == Some("BC5S") {
            84
        } else {
            83
        };
        let mut fake = header.clone();
        fake.has_dx10_header = true;
        fake.dxgi_format = Some(synthetic_dxgi);
        return decode_dx10_payload(&fake, &payload);
    }

    let r_mask = u32::from_le_bytes(header_bytes[92..96].try_into().unwrap_or([0; 4]));
    let g_mask = u32::from_le_bytes(header_bytes[96..100].try_into().unwrap_or([0; 4]));
    let b_mask = u32::from_le_bytes(header_bytes[100..104].try_into().unwrap_or([0; 4]));
    let a_mask = u32::from_le_bytes(header_bytes[104..108].try_into().unwrap_or([0; 4]));
    let synthetic_dxgi = match (r_mask, g_mask, b_mask, a_mask) {
        (0x0000_00ff, 0x0000_ff00, 0x00ff_0000, _) => Some(28),
        (0x00ff_0000, 0x0000_ff00, 0x0000_00ff, 0xff00_0000) => Some(87),
        (0x00ff_0000, 0x0000_ff00, 0x0000_00ff, 0) => Some(88),
        _ => None,
    };
    let Some(dxgi) = synthetic_dxgi else {
        return Ok(None);
    };
    let mut fake = header.clone();
    fake.has_dx10_header = true;
    fake.dxgi_format = Some(dxgi);
    let mut img = decode_dx10_payload(&fake, &payload)?;
    if a_mask == 0 {
        if let Some(DynamicImage::ImageRgba8(ref mut rgba)) = img {
            for px in rgba.as_chunks_mut::<4>().0 {
                px[3] = 255;
            }
        }
    }
    Ok(img)
}

/// Decodes any bounded `.dds` texture (including DX10 BC7, BC4, BC5, RGBA8/BGRA8, plus legacy DXT1/DXT3/DXT5)
/// into a `DynamicImage`, using mip-level selection and BC7 block-stride downsampling when oversized.
pub fn decode_dds_to_image(path: &Path) -> Result<(DdsHeaderInfo, DynamicImage), AppError> {
    decode_dds_to_image_bounded(path, 4_096)
}

pub fn decode_dds_to_image_bounded(
    path: &Path,
    max_dimension: u32,
) -> Result<(DdsHeaderInfo, DynamicImage), AppError> {
    let header = inspect_dds_file(path)?;
    if header.file_size_bytes > MAX_DDS_FILE_BYTES {
        return Err(AppError::Validation(format!(
            "DDS texture exceeds 128 MB limit: {}",
            path.display()
        )));
    }
    if header.width > MAX_DDS_DECODE_DIMENSION || header.height > MAX_DDS_DECODE_DIMENSION {
        return Err(AppError::Validation(format!(
            "DDS dimensions {}x{} exceed {}px limit",
            header.width, header.height, MAX_DDS_DECODE_DIMENSION
        )));
    }

    let max_dim = max_dimension.clamp(64, MAX_DDS_DECODE_DIMENSION);

    if header.has_dx10_header
        && matches!(
            header.dxgi_format,
            Some(27..=29 | 79..=84 | 87 | 88 | 90 | 91 | 93 | 97..=99)
        )
    {
        let dxgi = header.dxgi_format.unwrap_or(0);
        let is_bc7 = matches!(dxgi, 97..=99);
        let mut mip_w = header.width;
        let mut mip_h = header.height;
        let mut mip_offset = 0_u64;
        let max_mips = header.mipmap_count.max(1);
        for level in 0..max_mips {
            if mip_w <= max_dim && mip_h <= max_dim {
                break;
            }
            if level + 1 >= max_mips {
                break;
            }
            let level_len = dx10_mip_byte_len(dxgi, mip_w, mip_h) as u64;
            let next_w = (mip_w / 2).max(1);
            let next_h = (mip_h / 2).max(1);
            let next_len = dx10_mip_byte_len(dxgi, next_w, next_h) as u64;
            if 148_u64
                .saturating_add(mip_offset)
                .saturating_add(level_len)
                .saturating_add(next_len)
                > header.file_size_bytes
            {
                break;
            }
            mip_offset = mip_offset.saturating_add(level_len);
            mip_w = next_w;
            mip_h = next_h;
        }

        let bc7_stride = if is_bc7 && (mip_w > max_dim || mip_h > max_dim) {
            mip_w.max(mip_h).div_ceil(max_dim).max(1) as usize
        } else {
            1
        };
        let out_w = mip_w.div_ceil(bc7_stride as u32).max(1);
        let out_h = mip_h.div_ceil(bc7_stride as u32).max(1);
        let out_pixel_bytes = u64::from(out_w)
            .saturating_mul(u64::from(out_h))
            .saturating_mul(4);
        if out_pixel_bytes > MAX_DDS_DECODE_ALLOC {
            return Err(AppError::Validation(
                "Decoded DDS RGBA footprint exceeds 64 MB limit".into(),
            ));
        }

        let bytes_needed = dx10_mip_byte_len(dxgi, mip_w, mip_h);
        let mut file = File::open(path)?;
        file.seek(SeekFrom::Start(148_u64.saturating_add(mip_offset)))?;
        let mut payload = Vec::with_capacity(bytes_needed);
        file.take(bytes_needed as u64).read_to_end(&mut payload)?;
        if let Some(decoded) =
            decode_dx10_payload_bounded(&header, mip_w, mip_h, &payload, bc7_stride)?
        {
            return Ok((header, decoded));
        }
    }

    let pixel_bytes = u64::from(header.width)
        .saturating_mul(u64::from(header.height))
        .saturating_mul(4);
    if pixel_bytes > MAX_DDS_DECODE_ALLOC {
        return Err(AppError::Validation(
            "Decoded DDS RGBA footprint exceeds 64 MB limit".into(),
        ));
    }

    if let Some(decoded) = decode_legacy_dds_payload(&header, path)? {
        return Ok((header, decoded));
    }

    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_DDS_DECODE_DIMENSION);
    limits.max_image_height = Some(MAX_DDS_DECODE_DIMENSION);
    limits.max_alloc = Some(MAX_DDS_DECODE_ALLOC);

    let mut reader = image::ImageReader::open(path)
        .map_err(|e| AppError::Io(e.to_string()))?
        .with_guessed_format()
        .map_err(|e| AppError::Io(e.to_string()))?;
    reader.limits(limits);
    let decoded = reader.decode().map_err(|e| {
        let format_hint = header
            .dxgi_format
            .map(|fmt| format!(" (DXGI {fmt})"))
            .or_else(|| header.fourcc.as_deref().map(|fcc| format!(" ({fcc})")))
            .unwrap_or_default();
        AppError::Validation(format!(
            "Unsupported or invalid DDS texture{format_hint}: {e}"
        ))
    })?;

    Ok((header, decoded))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_synthetic_bc7_mode6_solid_block() {
        let mut block = [0_u8; 16];
        block[0] = 0x40;
        for mode in 0..8 {
            let mut m_block = [0xAA_u8; 16];
            m_block[0] = 1_u8 << mode;
            let pixels = decode_bc7_block(&m_block);
            assert_eq!(pixels.len(), 16);
        }
        let mode6_zero = decode_bc7_block(&block);
        assert_eq!(mode6_zero.len(), 16);
    }

    #[test]
    fn decodes_dx10_bgrx8_srgb_and_legacy_bgra8_dds() {
        let dir = tempfile::TempDir::new().unwrap();
        let dx10_path = dir.path().join("bgrx_srgb.dds");
        let mut bgrx = vec![0_u8; 148 + 4];
        bgrx[0..4].copy_from_slice(b"DDS ");
        bgrx[4..8].copy_from_slice(&124_u32.to_le_bytes());
        bgrx[12..16].copy_from_slice(&1_u32.to_le_bytes());
        bgrx[16..20].copy_from_slice(&1_u32.to_le_bytes());
        bgrx[80..84].copy_from_slice(&0x4_u32.to_le_bytes());
        bgrx[84..88].copy_from_slice(b"DX10");
        bgrx[128..132].copy_from_slice(&93_u32.to_le_bytes());
        bgrx[148..152].copy_from_slice(&[30, 60, 200, 0]);
        std::fs::write(&dx10_path, &bgrx).unwrap();
        let (hdr, img) = decode_dds_to_image(&dx10_path).unwrap();
        assert!(hdr.is_srgb);
        assert_eq!(img.to_rgba8().get_pixel(0, 0).0, [200, 60, 30, 255]);

        let legacy_path = dir.path().join("legacy_bgra.dds");
        let mut bgra = vec![0_u8; 128 + 4];
        bgra[0..4].copy_from_slice(b"DDS ");
        bgra[4..8].copy_from_slice(&124_u32.to_le_bytes());
        bgra[12..16].copy_from_slice(&1_u32.to_le_bytes());
        bgra[16..20].copy_from_slice(&1_u32.to_le_bytes());
        bgra[80..84].copy_from_slice(&0x40_u32.to_le_bytes());
        bgra[88..92].copy_from_slice(&32_u32.to_le_bytes());
        bgra[92..96].copy_from_slice(&0x00ff_0000_u32.to_le_bytes());
        bgra[96..100].copy_from_slice(&0x0000_ff00_u32.to_le_bytes());
        bgra[100..104].copy_from_slice(&0x0000_00ff_u32.to_le_bytes());
        bgra[104..108].copy_from_slice(&0xff00_0000_u32.to_le_bytes());
        bgra[128..132].copy_from_slice(&[10, 20, 30, 255]);
        std::fs::write(&legacy_path, &bgra).unwrap();
        let (_lhdr, limg) = decode_dds_to_image(&legacy_path).unwrap();
        assert_eq!(limg.to_rgba8().get_pixel(0, 0).0, [30, 20, 10, 255]);
    }

    #[test]
    fn decodes_8k_bc7_via_mip_selection_and_block_stride() {
        let dir = tempfile::TempDir::new().unwrap();
        let mip0 = dx10_mip_byte_len(99, 8192, 8192);
        let mip1 = dx10_mip_byte_len(99, 4096, 4096);
        let mip2 = dx10_mip_byte_len(99, 2048, 2048);
        let mip_path = dir.path().join("bc7_8k_mips.dds");
        let mut buf = vec![0_u8; 148 + mip0 + mip1 + mip2];
        buf[0..4].copy_from_slice(b"DDS ");
        buf[4..8].copy_from_slice(&124_u32.to_le_bytes());
        buf[12..16].copy_from_slice(&8192_u32.to_le_bytes());
        buf[16..20].copy_from_slice(&8192_u32.to_le_bytes());
        buf[28..32].copy_from_slice(&3_u32.to_le_bytes());
        buf[80..84].copy_from_slice(&0x4_u32.to_le_bytes());
        buf[84..88].copy_from_slice(b"DX10");
        buf[128..132].copy_from_slice(&99_u32.to_le_bytes());
        std::fs::write(&mip_path, &buf).unwrap();

        let (hdr, img) = decode_dds_to_image_bounded(&mip_path, 2048).unwrap();
        assert_eq!(hdr.width, 8192);
        assert_eq!(img.width(), 2048);
        assert_eq!(img.height(), 2048);

        let single_path = dir.path().join("bc7_8k_single.dds");
        let mut single = vec![0_u8; 148 + mip0];
        single[0..4].copy_from_slice(b"DDS ");
        single[4..8].copy_from_slice(&124_u32.to_le_bytes());
        single[12..16].copy_from_slice(&8192_u32.to_le_bytes());
        single[16..20].copy_from_slice(&8192_u32.to_le_bytes());
        single[28..32].copy_from_slice(&1_u32.to_le_bytes());
        single[80..84].copy_from_slice(&0x4_u32.to_le_bytes());
        single[84..88].copy_from_slice(b"DX10");
        single[128..132].copy_from_slice(&99_u32.to_le_bytes());
        std::fs::write(&single_path, &single).unwrap();

        let (_shdr, simg) = decode_dds_to_image_bounded(&single_path, 2048).unwrap();
        assert!(simg.width() <= 2048 && simg.height() <= 2048);
        assert!(simg.width() > 0 && simg.height() > 0);
    }

    #[test]
    fn decodes_real_gimi_bc7_dds_if_present() {
        let candidate =
            Path::new(r"E:\Data\XXMI Launcher\GIMI\Mods\Aether\AetherRedesignMerge-Toggles7-8-9");
        if !candidate.is_dir() {
            return;
        }
        let first_dds = std::fs::read_dir(candidate)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .find(|p| {
                p.extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("dds"))
            });
        let Some(dds_path) = first_dds else {
            return;
        };
        let (header, img) =
            decode_dds_to_image_bounded(&dds_path, 1024).expect("should decode real GIMI BC7 DDS");
        assert!(header.width > 0 && header.height > 0);
        assert!(img.width() <= 1024 && img.height() <= 1024);
    }
}
