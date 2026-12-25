use crate::modules::library::application::mods::dds_inspector::{
    estimate_dds_vram_bytes, inspect_dds_file, DdsHeaderInfo,
};
use crate::shared::errors::AppError;
use serde::{Deserialize, Serialize};
use std::path::Path;
use walkdir::WalkDir;

const MAX_SCAN_FILES: usize = 5_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct TexturePlanEntry {
    pub path: String,
    pub rel_path: String,
    pub current_width: u32,
    pub current_height: u32,
    pub target_width: Option<u32>,
    pub target_height: Option<u32>,
    pub mipmap_count: u32,
    pub fourcc: Option<String>,
    pub dxgi_format: Option<u32>,
    #[specta(type = f64)]
    pub file_size_bytes: u64,
    pub linear_warning: bool,
    pub role_hint: Option<String>,
    pub skip_reason: Option<String>,
    #[serde(default)]
    #[specta(type = f64)]
    pub est_before_vram_bytes: u64,
    #[serde(default)]
    #[specta(type = f64)]
    pub est_after_vram_bytes: u64,
    #[serde(default)]
    #[specta(type = f64)]
    pub est_after_file_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct TextureBatchPlan {
    pub max_dimension: u32,
    pub total_found: u32,
    pub actionable_count: u32,
    pub skipped_count: u32,
    #[serde(default)]
    #[specta(type = f64)]
    pub est_before_vram_bytes: u64,
    #[serde(default)]
    #[specta(type = f64)]
    pub est_after_vram_bytes: u64,
    #[serde(default)]
    #[specta(type = f64)]
    pub est_saved_vram_bytes: u64,
    #[serde(default)]
    #[specta(type = f64)]
    pub est_before_file_bytes: u64,
    #[serde(default)]
    #[specta(type = f64)]
    pub est_after_file_bytes: u64,
    pub entries: Vec<TexturePlanEntry>,
}

pub(crate) fn infer_role_and_linear(
    rel_path: &str,
    header: &DdsHeaderInfo,
) -> (Option<String>, bool) {
    let lower = rel_path.to_ascii_lowercase();
    let is_bc_linear = matches!(header.dxgi_format, Some(80 | 81 | 83 | 84 | 95 | 96))
        || matches!(
            header.fourcc.as_deref(),
            Some("ATI1" | "ATI2" | "BC4U" | "BC5U")
        );
    if lower.contains("normal") {
        return (Some("NormalMap".to_string()), true);
    }
    if lower.contains("lightmap") || lower.contains("light_map") {
        return (Some("LightMap".to_string()), true);
    }
    if lower.contains("materialmap") || lower.contains("shadowramp") {
        return (Some("MaterialMap".to_string()), true);
    }
    if lower.contains("mask") || lower.contains("metal") || lower.contains("rough") {
        return (Some("Mask".to_string()), true);
    }
    if lower.contains("diffuse") || lower.contains("albedo") || lower.contains("basecolor") {
        return (Some("Diffuse".to_string()), is_bc_linear);
    }
    (None, is_bc_linear)
}

/// Computes an aspect-preserving target dimension bounded by `max_dimension` using
/// power-of-two / 1024px-step alignment suitable for 3DMigoto DDS textures.
pub fn compute_target_dimensions(
    width: u32,
    height: u32,
    max_dimension: u32,
) -> Option<(u32, u32)> {
    let clamped_max = max_dimension.max(256);
    let longest = width.max(height);
    if longest <= clamped_max {
        return None;
    }
    let scale = clamped_max as f64 / longest as f64;
    let raw_w = ((width as f64 * scale).round() as u32).max(4);
    let raw_h = ((height as f64 * scale).round() as u32).max(4);
    // Align to 4-pixel blocks so block-compressed decoders stay happy.
    let aligned_w = (raw_w / 4).max(1) * 4;
    let aligned_h = (raw_h / 4).max(1) * 4;
    if aligned_w >= width && aligned_h >= height {
        return None;
    }
    Some((aligned_w, aligned_h))
}

fn is_cubemap_or_array(path: &Path) -> bool {
    use std::io::Read;
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let mut header = [0_u8; 148];
    let n = file.read(&mut header).unwrap_or(0);
    if n < 128 {
        return false;
    }
    // DDS_CAPS2 at offset 112: DDSCAPS2_CUBEMAP (0x200)
    let caps2 = u32::from_le_bytes([header[112], header[113], header[114], header[115]]);
    if (caps2 & 0x200) != 0 {
        return true;
    }
    if n >= 148 && &header[84..88] == b"DX10" {
        let array_size = u32::from_le_bytes([header[140], header[141], header[142], header[143]]);
        if array_size > 1 {
            return true;
        }
    }
    false
}

/// Scans a single `.dds` file or directory recursively and builds a dry-run resize plan.
pub fn preview_texture_batch(
    target_root: &Path,
    max_dimension: u32,
) -> Result<TextureBatchPlan, AppError> {
    let canonical = target_root
        .canonicalize()
        .map_err(|e| AppError::NotFound(format!("Texture target unavailable: {e}")))?;
    let mut entries = Vec::new();
    let files: Vec<std::path::PathBuf> = if canonical.is_file() {
        vec![canonical.clone()]
    } else {
        WalkDir::new(&canonical)
            .follow_links(false)
            .into_iter()
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_file())
            .filter(|e| {
                e.path()
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("dds"))
            })
            .take(MAX_SCAN_FILES)
            .map(|e| e.into_path())
            .collect()
    };

    let base_dir = if canonical.is_file() {
        canonical.parent().unwrap_or(&canonical)
    } else {
        &canonical
    };

    let mut actionable_count = 0_u32;
    let mut skipped_count = 0_u32;
    let mut est_before_vram_bytes = 0_u64;
    let mut est_after_vram_bytes = 0_u64;
    let mut est_before_file_bytes = 0_u64;
    let mut est_after_file_bytes = 0_u64;
    for path in files {
        let rel_path = path
            .strip_prefix(base_dir)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        let clean_path = path
            .to_string_lossy()
            .strip_prefix(r"\\?\")
            .map(str::to_string)
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        let Ok(header) = inspect_dds_file(&path) else {
            skipped_count += 1;
            entries.push(TexturePlanEntry {
                path: clean_path,
                rel_path,
                current_width: 0,
                current_height: 0,
                target_width: None,
                target_height: None,
                mipmap_count: 0,
                fourcc: None,
                dxgi_format: None,
                file_size_bytes: 0,
                linear_warning: false,
                role_hint: None,
                skip_reason: Some("Invalid or unreadable DDS header".to_string()),
                est_before_vram_bytes: 0,
                est_after_vram_bytes: 0,
                est_after_file_bytes: 0,
            });
            continue;
        };
        let (role_hint, linear_warning) = infer_role_and_linear(&rel_path, &header);
        let mut skip_reason = None;
        let mut target_dims = None;

        if is_cubemap_or_array(&path) {
            skip_reason = Some("Cubemap or texture array unsupported for resize".to_string());
        } else if matches!(header.dxgi_format, Some(95 | 96)) {
            skip_reason = Some("HDR BC6H texture unsupported for safe downscale".to_string());
        } else if let Some((tw, th)) =
            compute_target_dimensions(header.width, header.height, max_dimension)
        {
            target_dims = Some((tw, th));
        } else {
            skip_reason = Some(format!("Already <= {max_dimension}px"));
        }

        let before_vram = estimate_dds_vram_bytes(
            header.width,
            header.height,
            header.mipmap_count,
            header.fourcc.as_deref(),
            header.dxgi_format,
        );
        est_before_vram_bytes = est_before_vram_bytes.saturating_add(before_vram);
        est_before_file_bytes = est_before_file_bytes.saturating_add(header.file_size_bytes);

        let mut entry_after_vram = before_vram;
        let mut entry_after_file = header.file_size_bytes;

        if let Some((tw, th)) = target_dims {
            actionable_count += 1;
            entry_after_vram = estimate_dds_vram_bytes(
                tw,
                th,
                header.mipmap_count,
                header.fourcc.as_deref(),
                header.dxgi_format,
            );
            let old_pixels = (header.width as u128)
                .saturating_mul(header.height as u128)
                .max(1);
            let new_pixels = (tw as u128).saturating_mul(th as u128);
            let scaled_file =
                ((header.file_size_bytes as u128).saturating_mul(new_pixels) / old_pixels) as u64;
            entry_after_file = scaled_file.min(header.file_size_bytes);
        } else {
            skipped_count += 1;
        }
        est_after_vram_bytes = est_after_vram_bytes.saturating_add(entry_after_vram);
        est_after_file_bytes = est_after_file_bytes.saturating_add(entry_after_file);

        entries.push(TexturePlanEntry {
            path: clean_path,
            rel_path,
            current_width: header.width,
            current_height: header.height,
            target_width: target_dims.map(|d| d.0),
            target_height: target_dims.map(|d| d.1),
            mipmap_count: header.mipmap_count,
            fourcc: header.fourcc,
            dxgi_format: header.dxgi_format,
            file_size_bytes: header.file_size_bytes,
            linear_warning,
            role_hint,
            skip_reason,
            est_before_vram_bytes: before_vram,
            est_after_vram_bytes: entry_after_vram,
            est_after_file_bytes: entry_after_file,
        });
    }

    entries.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    Ok(TextureBatchPlan {
        max_dimension,
        total_found: entries.len() as u32,
        actionable_count,
        skipped_count,
        est_before_vram_bytes,
        est_after_vram_bytes,
        est_saved_vram_bytes: est_before_vram_bytes.saturating_sub(est_after_vram_bytes),
        est_before_file_bytes,
        est_after_file_bytes,
        entries,
    })
}
