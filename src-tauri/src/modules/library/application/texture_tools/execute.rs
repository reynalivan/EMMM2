use super::plan::TexturePlanEntry;
use crate::modules::library::application::mods::dds_decoder::decode_dds_to_image;
use crate::modules::library::application::mods::dds_inspector::{
    inspect_dds_file, is_srgb_dxgi_format,
};
use crate::shared::errors::AppError;
use image::{imageops::FilterType, RgbaImage};
use image_dds::{ImageFormat, Mipmaps, Quality, SurfaceRgba8};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use uuid::Uuid;

const DDS_MAGIC: &[u8; 4] = b"DDS ";
const DXGI_FORMAT_R8G8B8A8_UNORM: u32 = 28;
const DXGI_FORMAT_R8G8B8A8_UNORM_SRGB: u32 = 29;
const MAX_DECODE_DIM: u32 = 8_192;
const MAX_DECODE_BYTES: u64 = 128 * 1024 * 1024;

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct TextureBatchOptions {
    pub create_backup: bool,
    pub allow_larger_output: bool,
    pub generate_mipmaps: bool,
    #[serde(default = "default_true")]
    pub skip_linear_maps: bool,
    #[serde(default)]
    pub encode_bc7_diffuse: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct TextureBatchResult {
    pub completed: u32,
    pub skipped: u32,
    pub failed: u32,
    pub cancelled: bool,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct TextureBackupSummary {
    pub file_count: u32,
    #[specta(type = f64)]
    pub total_bytes: u64,
}

fn build_mip_chain(base: RgbaImage, max_levels: u32) -> Vec<RgbaImage> {
    let mut levels = vec![base];
    while (levels.len() as u32) < max_levels {
        let prev = levels.last().expect("at least base mip");
        if prev.width() <= 1 && prev.height() <= 1 {
            break;
        }
        let next_w = (prev.width() / 2).max(1);
        let next_h = (prev.height() / 2).max(1);
        levels.push(image::imageops::resize(
            prev,
            next_w,
            next_h,
            FilterType::Triangle,
        ));
    }
    levels
}

/// Encodes an RGBA8 image (and optional mip chain) as a standard DX10 DDS buffer.
/// Zero external crates; natively supported by D3D11/3DMigoto.
pub fn encode_rgba8_dx10_dds(mips: &[RgbaImage]) -> Result<Vec<u8>, AppError> {
    encode_rgba8_dx10_dds_with_format(mips, DXGI_FORMAT_R8G8B8A8_UNORM)
}

pub fn encode_rgba8_dx10_dds_with_format(
    mips: &[RgbaImage],
    dxgi_format: u32,
) -> Result<Vec<u8>, AppError> {
    let Some(base) = mips.first() else {
        return Err(AppError::Validation("Empty mip chain".into()));
    };
    let width = base.width();
    let height = base.height();
    let mip_count = mips.len() as u32;
    let pixel_bytes: usize = mips.iter().map(|m| m.as_raw().len()).sum();
    let mut out = Vec::with_capacity(148 + pixel_bytes);

    out.extend_from_slice(DDS_MAGIC);
    out.extend_from_slice(&124_u32.to_le_bytes()); // dwSize
                                                   // DDSD_CAPS | DDSD_HEIGHT | DDSD_WIDTH | DDSD_PIXELFORMAT | DDSD_PITCH | (DDSD_MIPMAPCOUNT)
    let mut flags: u32 = 0x1 | 0x2 | 0x4 | 0x1000 | 0x8;
    if mip_count > 1 {
        flags |= 0x20000;
    }
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&height.to_le_bytes());
    out.extend_from_slice(&width.to_le_bytes());
    out.extend_from_slice(&(width * 4).to_le_bytes()); // dwPitchOrLinearSize
    out.extend_from_slice(&0_u32.to_le_bytes()); // dwDepth
    out.extend_from_slice(&mip_count.to_le_bytes());
    out.extend_from_slice(&[0_u8; 44]); // dwReserved1[11]
                                        // DDS_PIXELFORMAT (32 bytes)
    out.extend_from_slice(&32_u32.to_le_bytes()); // dwSize
    out.extend_from_slice(&0x4_u32.to_le_bytes()); // DDPF_FOURCC
    out.extend_from_slice(b"DX10");
    out.extend_from_slice(&[0_u8; 20]);
    // dwCaps
    let caps: u32 = if mip_count > 1 {
        0x1000 | 0x400000 | 0x8
    } else {
        0x1000
    };
    out.extend_from_slice(&caps.to_le_bytes());
    out.extend_from_slice(&[0_u8; 16]); // caps2..4 + reserved2
                                        // DDS_HEADER_DXT10 (20 bytes)
    out.extend_from_slice(&dxgi_format.to_le_bytes());
    out.extend_from_slice(&3_u32.to_le_bytes()); // D3D10_RESOURCE_DIMENSION_TEXTURE2D
    out.extend_from_slice(&0_u32.to_le_bytes()); // miscFlag
    out.extend_from_slice(&1_u32.to_le_bytes()); // arraySize
    out.extend_from_slice(&0_u32.to_le_bytes()); // miscFlags2

    for mip in mips {
        out.extend_from_slice(mip.as_raw());
    }
    Ok(out)
}

fn backup_path_for(path: &Path) -> PathBuf {
    crate::modules::library::application::ini::write::backup_path_with_suffix(path, ".bak")
}

fn encode_bc7_dds(
    img: &RgbaImage,
    is_srgb: bool,
    generate_mipmaps: bool,
) -> Result<Vec<u8>, AppError> {
    let format = if is_srgb {
        ImageFormat::BC7RgbaUnormSrgb
    } else {
        ImageFormat::BC7RgbaUnorm
    };
    let mipmaps = if generate_mipmaps {
        Mipmaps::GeneratedAutomatic
    } else {
        Mipmaps::Disabled
    };
    let surface = SurfaceRgba8::from_image(img);
    let encoded = surface
        .encode(format, Quality::Fast, mipmaps)
        .map_err(|err| AppError::Validation(format!("BC7 encode failed: {err}")))?;
    let dds = encoded
        .to_dds()
        .map_err(|err| AppError::Validation(format!("BC7 container failed: {err}")))?;
    let mut bytes = Vec::new();
    dds.write(&mut bytes)
        .map_err(|err| AppError::Io(format!("BC7 write failed: {err}")))?;
    Ok(bytes)
}

fn decode_texture_rgba8(path: &Path) -> Result<(RgbaImage, bool), AppError> {
    if let Ok(header) = inspect_dds_file(path) {
        let is_srgb = header.is_srgb || is_srgb_dxgi_format(header.dxgi_format);
        if matches!(
            header.dxgi_format,
            Some(DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_R8G8B8A8_UNORM_SRGB)
        ) {
            if header.width > MAX_DECODE_DIM || header.height > MAX_DECODE_DIM {
                return Err(AppError::Validation(format!(
                    "DDS dimensions {}x{} exceed decode limit of {}px",
                    header.width, header.height, MAX_DECODE_DIM
                )));
            }
            let expected_bytes = (header.width as usize)
                .checked_mul(header.height as usize)
                .and_then(|pixels| pixels.checked_mul(4))
                .ok_or_else(|| {
                    AppError::Validation("DDS dimensions overflow buffer size".into())
                })?;
            if expected_bytes as u64 > MAX_DECODE_BYTES {
                return Err(AppError::Validation(
                    "DDS payload exceeds decode limit".into(),
                ));
            }
            let mut file = fs::File::open(path).map_err(|e| AppError::Io(e.to_string()))?;
            file.seek(SeekFrom::Start(148))
                .map_err(|e| AppError::Io(e.to_string()))?;
            let mut raw = vec![0_u8; expected_bytes];
            file.read_exact(&mut raw)
                .map_err(|e| AppError::Validation(format!("Truncated RGBA8 DDS payload: {e}")))?;
            let img = RgbaImage::from_raw(header.width, header.height, raw)
                .ok_or_else(|| AppError::Validation("Invalid RGBA8 DDS image dimensions".into()))?;
            return Ok((img, is_srgb));
        }
        if let Ok((decoded_header, decoded_img)) = decode_dds_to_image(path) {
            return Ok((decoded_img.to_rgba8(), decoded_header.is_srgb || is_srgb));
        }
    }

    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_DECODE_DIM);
    limits.max_image_height = Some(MAX_DECODE_DIM);
    limits.max_alloc = Some(MAX_DECODE_BYTES);
    let mut reader = image::ImageReader::open(path)
        .map_err(|e| AppError::Io(e.to_string()))?
        .with_guessed_format()
        .map_err(|e| AppError::Io(e.to_string()))?;
    reader.limits(limits);
    let img = reader
        .decode()
        .map_err(|e| AppError::Validation(format!("Decode failed: {e}")))?;
    Ok((img.to_rgba8(), false))
}

pub fn execute_texture_batch(
    allowed_root: &Path,
    entries: &[TexturePlanEntry],
    options: &TextureBatchOptions,
    cancel: &AtomicBool,
) -> Result<TextureBatchResult, AppError> {
    let canonical_root = allowed_root
        .canonicalize()
        .map_err(|e| AppError::NotFound(format!("Texture root unavailable: {e}")))?;
    let mut result = TextureBatchResult::default();

    for entry in entries {
        if cancel.load(Ordering::Relaxed) {
            result.cancelled = true;
            break;
        }
        let (Some(tw), Some(th)) = (entry.target_width, entry.target_height) else {
            result.skipped += 1;
            continue;
        };
        if entry.skip_reason.is_some() {
            result.skipped += 1;
            continue;
        }
        if options.skip_linear_maps && entry.linear_warning {
            result.skipped += 1;
            continue;
        }

        let path = PathBuf::from(&entry.path);
        let canonical_file = match path.canonicalize() {
            Ok(c) if c.starts_with(&canonical_root) && c.is_file() => c,
            _ => {
                result.failed += 1;
                result
                    .errors
                    .push(format!("Rejected path: {}", entry.rel_path));
                continue;
            }
        };

        let (base, decoded_srgb) = match decode_texture_rgba8(&canonical_file) {
            Ok(decoded) => decoded,
            Err(err) => {
                result.failed += 1;
                result.errors.push(format!("{}: {err}", entry.rel_path));
                continue;
            }
        };
        let is_srgb = decoded_srgb || is_srgb_dxgi_format(entry.dxgi_format);

        let resized = image::imageops::resize(&base, tw, th, FilterType::Lanczos3);
        let use_bc7 = options.encode_bc7_diffuse
            && !entry.linear_warning
            && (is_srgb || entry.role_hint.as_deref() == Some("Diffuse"))
            && tw % 4 == 0
            && th % 4 == 0;
        let encoded_res = if use_bc7 {
            encode_bc7_dds(
                &resized,
                is_srgb,
                options.generate_mipmaps && entry.mipmap_count > 1,
            )
        } else {
            let max_mips = if options.generate_mipmaps {
                entry.mipmap_count.max(1)
            } else {
                1
            };
            let mips = build_mip_chain(resized, max_mips);
            let target_format = if is_srgb {
                DXGI_FORMAT_R8G8B8A8_UNORM_SRGB
            } else {
                DXGI_FORMAT_R8G8B8A8_UNORM
            };
            encode_rgba8_dx10_dds_with_format(&mips, target_format)
        };
        let encoded = match encoded_res {
            Ok(bytes) => bytes,
            Err(err) => {
                result.failed += 1;
                result.errors.push(format!("{}: {err}", entry.rel_path));
                continue;
            }
        };

        if !options.allow_larger_output && encoded.len() as u64 >= entry.file_size_bytes {
            result.skipped += 1;
            continue;
        }

        let tmp_path = canonical_file.with_file_name(format!(".emmm-tex-{}.tmp", Uuid::new_v4()));
        let write_res = (|| -> Result<(), AppError> {
            let mut file = fs::File::create(&tmp_path)?;
            file.write_all(&encoded)?;
            file.sync_all()?;
            Ok(())
        })();
        if let Err(err) = write_res {
            let _ = fs::remove_file(&tmp_path);
            result.failed += 1;
            result.errors.push(format!("{}: {err}", entry.rel_path));
            continue;
        }

        if options.create_backup {
            let bak = backup_path_for(&canonical_file);
            if !bak.exists() {
                if let Err(err) = fs::copy(&canonical_file, &bak) {
                    let _ = fs::remove_file(&tmp_path);
                    result.failed += 1;
                    result
                        .errors
                        .push(format!("{}: backup failed: {err}", entry.rel_path));
                    continue;
                }
            }
        }

        if let Err(err) = fs::rename(&tmp_path, &canonical_file) {
            let _ = fs::remove_file(&tmp_path);
            result.failed += 1;
            result
                .errors
                .push(format!("{}: replace failed: {err}", entry.rel_path));
            continue;
        }
        result.completed += 1;
    }

    Ok(result)
}

pub fn restore_texture_backups(allowed_root: &Path) -> Result<u32, AppError> {
    let (canonical_root, files) = collect_texture_backup_files(allowed_root)?;
    let mut restored = 0_u32;
    for (path, _) in files {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some(original_name) = name.strip_suffix(".bak") else {
            continue;
        };
        let original_path = path.with_file_name(original_name);
        if !original_path.starts_with(&canonical_root) {
            continue;
        }
        if fs::symlink_metadata(&original_path).is_ok() {
            crate::platform::fs::file_utils::ensure_non_symlink_within(
                &canonical_root,
                &original_path,
            )?;
        }
        fs::rename(&path, &original_path)?;
        restored += 1;
    }
    Ok(restored)
}

fn collect_texture_backup_files(
    allowed_root: &Path,
) -> Result<(PathBuf, Vec<(PathBuf, u64)>), AppError> {
    let canonical_root = allowed_root
        .canonicalize()
        .map_err(|e| AppError::NotFound(format!("Texture root unavailable: {e}")))?;
    let mut files = Vec::new();
    for entry in walkdir::WalkDir::new(&canonical_root)
        .follow_links(false)
        .into_iter()
        .filter_map(Result::ok)
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let name = entry.file_name().to_string_lossy();
        let Some(original_name) = name.strip_suffix(".bak") else {
            continue;
        };
        if !original_name.to_ascii_lowercase().ends_with(".dds") {
            continue;
        }
        let Ok(canonical) = path.canonicalize() else {
            continue;
        };
        if !canonical.starts_with(&canonical_root) || canonical == canonical_root {
            continue;
        }
        let size = fs::metadata(&canonical).map(|m| m.len()).unwrap_or(0);
        files.push((canonical, size));
    }
    Ok((canonical_root, files))
}

/// Counts and sums sizes of all `.dds.bak` backup files under `allowed_root`.
pub fn inspect_texture_backups(allowed_root: &Path) -> Result<TextureBackupSummary, AppError> {
    let (_, files) = collect_texture_backup_files(allowed_root)?;
    let total_bytes = files
        .iter()
        .fold(0_u64, |acc, (_, size)| acc.saturating_add(*size));
    Ok(TextureBackupSummary {
        file_count: files.len() as u32,
        total_bytes,
    })
}

/// Deletes all `.dds.bak` backup files under `allowed_root`, rejecting symlinks/escapes.
pub fn delete_texture_backups(allowed_root: &Path) -> Result<TextureBackupSummary, AppError> {
    let (canonical_root, files) = collect_texture_backup_files(allowed_root)?;
    let mut deleted_count = 0_u32;
    let mut freed_bytes = 0_u64;
    for (path, size) in files {
        if !path.starts_with(&canonical_root) || !path.is_file() {
            continue;
        }
        fs::remove_file(&path)?;
        deleted_count = deleted_count.saturating_add(1);
        freed_bytes = freed_bytes.saturating_add(size);
    }
    Ok(TextureBackupSummary {
        file_count: deleted_count,
        total_bytes: freed_bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::library::application::mods::dds_inspector::parse_dds_header;
    use crate::modules::library::application::texture_tools::plan::{
        compute_target_dimensions, preview_texture_batch,
    };
    use tempfile::TempDir;

    #[test]
    fn compute_target_dimensions_preserves_aspect_and_skips_small() {
        assert_eq!(compute_target_dimensions(512, 512, 1024), None);
        assert_eq!(
            compute_target_dimensions(4096, 2048, 2048),
            Some((2048, 1024))
        );
        assert_eq!(
            compute_target_dimensions(2048, 1024, 1024),
            Some((1024, 512))
        );
    }

    #[test]
    fn encodes_resizes_backs_up_and_restores_dds_round_trip() {
        let dir = TempDir::new().unwrap();
        let img = RgbaImage::from_pixel(512, 512, image::Rgba([200, 100, 50, 255]));
        let dds_bytes = encode_rgba8_dx10_dds(&[img]).unwrap();
        let header = parse_dds_header(&dds_bytes, dds_bytes.len() as u64).unwrap();
        assert_eq!(header.width, 512);
        assert_eq!(header.height, 512);
        assert_eq!(header.dxgi_format, Some(DXGI_FORMAT_R8G8B8A8_UNORM));

        let dds_path = dir.path().join("HeroDiffuse.dds");
        fs::write(&dds_path, &dds_bytes).unwrap();
        let plan = preview_texture_batch(dir.path(), 256).unwrap();
        assert_eq!(plan.actionable_count, 1);
        assert!(plan.est_before_vram_bytes > plan.est_after_vram_bytes);
        assert_eq!(
            plan.est_saved_vram_bytes,
            plan.est_before_vram_bytes - plan.est_after_vram_bytes
        );
        assert_eq!(plan.est_before_file_bytes, dds_bytes.len() as u64);
        assert!(plan.est_after_file_bytes < plan.est_before_file_bytes);

        let cancel = AtomicBool::new(false);
        let res = execute_texture_batch(
            dir.path(),
            &plan.entries,
            &TextureBatchOptions {
                create_backup: true,
                allow_larger_output: true,
                generate_mipmaps: true,
                skip_linear_maps: true,
                encode_bc7_diffuse: false,
            },
            &cancel,
        )
        .unwrap();
        assert_eq!(res.completed, 1);
        assert!(dir.path().join("HeroDiffuse.dds.bak").is_file());

        let restored = restore_texture_backups(dir.path()).unwrap();
        assert_eq!(restored, 1);
        assert_eq!(fs::read(&dds_path).unwrap().len(), dds_bytes.len());
    }

    #[test]
    fn inspects_and_deletes_dds_backups_safely() {
        let dir = TempDir::new().unwrap();
        let bak_path = dir.path().join("BodyDiffuse.dds.bak");
        let keep_path = dir.path().join("BodyDiffuse.dds");
        let other_bak = dir.path().join("mod.ini.bak");
        fs::write(&bak_path, vec![1_u8; 2048]).unwrap();
        fs::write(&keep_path, vec![2_u8; 1024]).unwrap();
        fs::write(&other_bak, b"keep-ini-bak").unwrap();

        let summary = inspect_texture_backups(dir.path()).unwrap();
        assert_eq!(summary.file_count, 1);
        assert_eq!(summary.total_bytes, 2048);

        let deleted = delete_texture_backups(dir.path()).unwrap();
        assert_eq!(deleted.file_count, 1);
        assert_eq!(deleted.total_bytes, 2048);
        assert!(!bak_path.exists());
        assert!(keep_path.exists());
        assert!(other_bak.exists());
    }

    #[test]
    fn skips_linear_maps_and_preserves_srgb_and_bc7_diffuse() {
        let dir = TempDir::new().unwrap();
        let img = RgbaImage::from_pixel(512, 512, image::Rgba([220, 120, 60, 255]));
        let srgb_bytes = encode_rgba8_dx10_dds_with_format(
            std::slice::from_ref(&img),
            DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
        )
        .unwrap();
        let diffuse_path = dir.path().join("HeroDiffuse.dds");
        let normal_path = dir.path().join("HeroNormalMap.dds");
        fs::write(&diffuse_path, &srgb_bytes).unwrap();
        fs::write(&normal_path, &srgb_bytes).unwrap();

        let plan = preview_texture_batch(dir.path(), 256).unwrap();
        assert_eq!(plan.actionable_count, 2);

        let cancel = AtomicBool::new(false);
        let res = execute_texture_batch(
            dir.path(),
            &plan.entries,
            &TextureBatchOptions {
                create_backup: false,
                allow_larger_output: true,
                generate_mipmaps: false,
                skip_linear_maps: true,
                encode_bc7_diffuse: true,
            },
            &cancel,
        )
        .unwrap();
        assert_eq!(res.completed, 1);
        assert_eq!(res.skipped, 1);

        let out_diffuse = inspect_dds_file(&diffuse_path).unwrap();
        assert_eq!(out_diffuse.width, 256);
        assert_eq!(out_diffuse.dxgi_format, Some(99)); // BC7_UNORM_SRGB
        assert!(out_diffuse.is_srgb);
        let out_normal = inspect_dds_file(&normal_path).unwrap();
        assert_eq!(out_normal.width, 512); // untouched!
    }
}
