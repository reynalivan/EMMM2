use super::resolver::resolve_contained_file;
use crate::shared::errors::AppError;
use image::imageops::FilterType;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::UNIX_EPOCH;

static TMP_FILE_COUNTER: AtomicU64 = AtomicU64::new(0);

const TEXTURE_CACHE_DIR_NAME: &str = "mod3d-textures";
const MAX_CACHE_TOTAL_BYTES: u64 = 256 * 1024 * 1024;
const MIN_TARGET_DIMENSION: u32 = 256;
const MAX_TARGET_DIMENSION: u32 = 2_048;

pub fn texture_cache_dir(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join(TEXTURE_CACHE_DIR_NAME)
}

pub fn texture_cache_key(
    abs_path: &str,
    size_bytes: u64,
    modified_ns: u128,
    max_dimension: u32,
    fix_zero_alpha: bool,
) -> String {
    texture_cache_key_with_mode(
        abs_path,
        size_bytes,
        modified_ns,
        max_dimension,
        fix_zero_alpha,
        false,
    )
}

fn texture_cache_key_with_mode(
    abs_path: &str,
    size_bytes: u64,
    modified_ns: u128,
    max_dimension: u32,
    fix_zero_alpha: bool,
    force_opaque: bool,
) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(abs_path.as_bytes());
    hasher.update(b"|");
    hasher.update(&size_bytes.to_le_bytes());
    hasher.update(b"|");
    hasher.update(&modified_ns.to_le_bytes());
    hasher.update(b"|");
    hasher.update(&max_dimension.to_le_bytes());
    hasher.update(if fix_zero_alpha { b"|a1" } else { b"|a0" });
    if force_opaque {
        hasher.update(b"|f2");
    }
    hasher.finalize().to_hex().to_string()
}

fn is_face_diffuse_path(rel_path: &str) -> bool {
    rel_path.to_ascii_lowercase().contains("face")
}

/// Forces every pixel's alpha channel to 255. Genshin/HoYo face diffuses pack blush/shadow masks
/// into alpha (leaving eyebrows, lashes, mouth, and skin at A=0), which browsers wipe via
/// premultiplied alpha unless flattened to opaque before upload.
pub fn force_opaque_alpha(rgba: &mut image::RgbaImage) {
    for alpha in rgba.as_mut().iter_mut().skip(3).step_by(4) {
        *alpha = 255;
    }
}

/// Reads `DXGI_FORMAT` from a DDS DX10 header without decoding pixel data.
/// Returns `None` for non-DDS, legacy FourCC-only, or truncated files.
pub fn probe_dds_dxgi_format(path: &Path) -> Option<u32> {
    use std::io::Read;
    let mut file = std::fs::File::open(path).ok()?;
    let mut header = [0_u8; 148];
    file.read_exact(&mut header).ok()?;
    if &header[0..4] != b"DDS " {
        return None;
    }
    let pf_flags = u32::from_le_bytes(header[80..84].try_into().ok()?);
    if pf_flags & 0x4 == 0 || &header[84..88] != b"DX10" {
        return None;
    }
    Some(u32::from_le_bytes(header[128..132].try_into().ok()?))
}

fn is_dds_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("dds"))
}

fn is_browser_image_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            ["png", "jpg", "jpeg", "webp"]
                .iter()
                .any(|allowed| ext.eq_ignore_ascii_case(allowed))
        })
}

/// Repairs diffuse DDS textures whose alpha channel is uniformly 0 (common in game dumps).
pub fn repair_all_zero_alpha(rgba: &mut image::RgbaImage) -> bool {
    let raw = rgba.as_mut();
    if raw.len() < 4 {
        return false;
    }
    if raw.iter().skip(3).step_by(4).any(|&alpha| alpha != 0) {
        return false;
    }
    for alpha in raw.iter_mut().skip(3).step_by(4) {
        *alpha = 255;
    }
    true
}

/// Resolves a browser-decodable preview path for a contained mod texture.
/// PNG/JPG/WebP files are returned directly; DDS files are decoded and cached as bounded PNGs.
pub fn resolve_mod_3d_texture_preview_path(
    app_data_dir: &Path,
    mod_root: &Path,
    rel_path: &str,
    max_dimension: u32,
    fix_zero_alpha: bool,
) -> Result<PathBuf, AppError> {
    let canonical_root = mod_root
        .canonicalize()
        .map_err(|e| AppError::NotFound(format!("Mod folder unavailable: {e}")))?;
    let (canonical_file, _, size_bytes) =
        resolve_contained_file(&canonical_root, &canonical_root, rel_path).ok_or_else(|| {
            AppError::Validation("Texture path is invalid, linked, or escapes mod folder".into())
        })?;

    let force_opaque_face = fix_zero_alpha && is_face_diffuse_path(rel_path);
    let is_browser_img = is_browser_image_extension(&canonical_file);
    if is_browser_img && !force_opaque_face {
        return Ok(canonical_file);
    }
    if !is_browser_img && !is_dds_extension(&canonical_file) {
        return Err(AppError::Validation(format!(
            "Unsupported 3D texture format: {rel_path}"
        )));
    }

    let clamped_dim = max_dimension.clamp(MIN_TARGET_DIMENSION, MAX_TARGET_DIMENSION);
    let metadata = std::fs::metadata(&canonical_file)?;
    let modified_ns = metadata
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let abs_key = canonical_file.to_string_lossy();
    let key = texture_cache_key_with_mode(
        &abs_key,
        size_bytes,
        modified_ns,
        clamped_dim,
        fix_zero_alpha,
        force_opaque_face,
    );
    let cache_dir = texture_cache_dir(app_data_dir);
    let target = cache_dir.join(format!("{key}.png"));
    if target.is_file() {
        return Ok(target);
    }

    let decoded = if is_browser_img {
        crate::platform::images::decode_bounded_image_from_path(&canonical_file)
            .map_err(|e| AppError::Io(format!("Failed to decode 3D face image {rel_path}: {e}")))?
    } else if force_opaque_face {
        // Decode DDS at full resolution so alpha is flattened BEFORE resizing (prevents
        // premultiplied-alpha cheek blush halos on DDS face diffuses too).
        let (_header, img) =
            crate::modules::library::application::mods::dds_decoder::decode_dds_to_image(
                &canonical_file,
            )?;
        img
    } else {
        let (_header, img) =
            crate::modules::library::application::mods::dds_decoder::decode_dds_to_image_bounded(
                &canonical_file,
                clamped_dim,
            )?;
        img
    };

    let mut rgba = decoded.to_rgba8();
    // Flatten face diffuse alpha BEFORE resizing so premultiplied-alpha resampling never
    // zeroes out A=0 eyebrows/lashes/mouth or creates halos around A>0 cheek blush ovals.
    if force_opaque_face {
        force_opaque_alpha(&mut rgba);
    } else if fix_zero_alpha {
        repair_all_zero_alpha(&mut rgba);
    }
    if rgba.width() > clamped_dim || rgba.height() > clamped_dim {
        let scale = (clamped_dim as f32 / rgba.width() as f32)
            .min(clamped_dim as f32 / rgba.height() as f32);
        let nw = ((rgba.width() as f32 * scale).round() as u32).max(1);
        let nh = ((rgba.height() as f32 * scale).round() as u32).max(1);
        rgba = image::imageops::resize(&rgba, nw, nh, FilterType::Triangle);
    }

    std::fs::create_dir_all(&cache_dir)?;
    let seq = TMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let temp = cache_dir.join(format!("{key}.tmp-{}-{seq}", std::process::id()));
    let mut png_bytes = Vec::new();
    rgba.write_to(
        &mut std::io::Cursor::new(&mut png_bytes),
        image::ImageFormat::Png,
    )
    .map_err(|e| {
        AppError::Io(format!(
            "Failed to encode 3D preview PNG for {rel_path}: {e}"
        ))
    })?;
    std::fs::write(&temp, png_bytes)?;
    std::fs::rename(&temp, &target)?;
    let _ = prune_lru_cache(&cache_dir, MAX_CACHE_TOTAL_BYTES);
    Ok(target)
}

fn prune_lru_cache(dir: &Path, max_bytes: u64) -> Result<(), std::io::Error> {
    let mut entries: Vec<(PathBuf, u64, std::time::SystemTime)> = Vec::new();
    let mut total = 0_u64;
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("png") {
            continue;
        }
        let meta = entry.metadata()?;
        let modified = meta.modified().unwrap_or(UNIX_EPOCH);
        total += meta.len();
        entries.push((path, meta.len(), modified));
    }
    if total <= max_bytes {
        return Ok(());
    }
    entries.sort_by_key(|(_, _, modified)| *modified);
    for (path, size, _) in entries {
        if total <= max_bytes {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(size);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn passes_through_browser_image_formats_unchanged() {
        let dir = TempDir::new().unwrap();
        let cache_dir = TempDir::new().unwrap();
        let png_path = dir.path().join("preview.png");
        std::fs::write(&png_path, b"fake-png").unwrap();

        let resolved = resolve_mod_3d_texture_preview_path(
            cache_dir.path(),
            dir.path(),
            "preview.png",
            1024,
            true,
        )
        .unwrap();
        assert_eq!(resolved, png_path.canonicalize().unwrap());
    }

    #[test]
    fn rejects_parent_traversal_in_texture_preview() {
        let dir = TempDir::new().unwrap();
        let cache_dir = TempDir::new().unwrap();
        assert!(resolve_mod_3d_texture_preview_path(
            cache_dir.path(),
            dir.path(),
            "../secret.dds",
            1024,
            false
        )
        .is_err());
    }

    #[test]
    fn repairs_all_zero_alpha_only_when_uniformly_zero() {
        let mut zero_alpha =
            image::RgbaImage::from_raw(2, 1, vec![10, 20, 30, 0, 40, 50, 60, 0]).unwrap();
        assert!(repair_all_zero_alpha(&mut zero_alpha));
        assert_eq!(zero_alpha.get_pixel(0, 0).0[3], 255);
        assert_eq!(zero_alpha.get_pixel(1, 0).0[3], 255);

        let mut mixed_alpha =
            image::RgbaImage::from_raw(2, 1, vec![10, 20, 30, 0, 40, 50, 60, 128]).unwrap();
        assert!(!repair_all_zero_alpha(&mut mixed_alpha));
        assert_eq!(mixed_alpha.get_pixel(0, 0).0[3], 0);
        assert_eq!(mixed_alpha.get_pixel(1, 0).0[3], 128);
    }

    #[test]
    fn texture_cache_key_changes_with_dimension_and_alpha_mode() {
        let a = texture_cache_key("C:/a.dds", 100, 1, 1024, true);
        let b = texture_cache_key("C:/a.dds", 100, 1, 2048, true);
        let c = texture_cache_key("C:/a.dds", 100, 1, 1024, false);
        assert_ne!(a, b);
        assert_ne!(a, c);
    }

    #[test]
    fn flattens_face_diffuse_png_alpha_to_opaque_preserving_rgb() {
        let dir = TempDir::new().unwrap();
        let cache_dir = TempDir::new().unwrap();
        let face_path = dir.path().join("Ganyu_Tex_Face_Diffuse.png");
        // 512x512 resized to 256x256 exercises resize path: A=0 brows must NOT be zeroed out.
        let mut src = image::RgbaImage::from_pixel(512, 512, image::Rgba([27, 52, 131, 0]));
        for y in 256..512 {
            for x in 256..512 {
                src.put_pixel(x, y, image::Rgba([243, 228, 215, 207]));
            }
        }
        src.save(&face_path).unwrap();

        let resolved = resolve_mod_3d_texture_preview_path(
            cache_dir.path(),
            dir.path(),
            "Ganyu_Tex_Face_Diffuse.png",
            256,
            true,
        )
        .unwrap();
        assert_ne!(resolved, face_path.canonicalize().unwrap());
        let out = image::open(&resolved).unwrap().to_rgba8();
        assert_eq!(out.dimensions(), (256, 256));
        assert_eq!(out.get_pixel(10, 10).0, [27, 52, 131, 255]);
        assert_eq!(out.get_pixel(240, 240).0, [243, 228, 215, 255]);
    }

    #[test]
    fn probes_dx10_dds_format_without_decoding_pixels() {
        let dir = TempDir::new().unwrap();
        let dds_path = dir.path().join("hash_only.dds");
        let mut header = [0_u8; 148];
        header[0..4].copy_from_slice(b"DDS ");
        header[80..84].copy_from_slice(&0x4_u32.to_le_bytes()); // DDPF_FOURCC
        header[84..88].copy_from_slice(b"DX10");
        header[128..132].copy_from_slice(&83_u32.to_le_bytes()); // DXGI_FORMAT_BC5_UNORM
        std::fs::write(&dds_path, header).unwrap();
        assert_eq!(probe_dds_dxgi_format(&dds_path), Some(83));

        let legacy_path = dir.path().join("legacy.dds");
        let mut legacy = [0_u8; 148];
        legacy[0..4].copy_from_slice(b"DDS ");
        legacy[80..84].copy_from_slice(&0x4_u32.to_le_bytes());
        legacy[84..88].copy_from_slice(b"DXT5");
        std::fs::write(&legacy_path, legacy).unwrap();
        assert_eq!(probe_dds_dxgi_format(&legacy_path), None);
    }
}
