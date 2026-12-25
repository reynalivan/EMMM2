use super::super::types::{ModPerfProfile, ModPerfTier};
use super::{has_extension, without_comment, ScannedFile};
use crate::modules::library::application::mods::dds_inspector::{
    estimate_dds_vram_bytes, inspect_dds_file,
};
use crate::modules::library::application::texture_tools::plan::{
    compute_target_dimensions, infer_role_and_linear,
};
use std::path::PathBuf;

const MB: u64 = 1024 * 1024;
const LARGE_TEXTURE_DIM: u32 = 4_096;
const OVERKILL_TEXTURE_DIM: u32 = 8_192;
const MIPMAP_CHECK_MIN_DIM: u32 = 1_024;

fn is_inactive_or_backup_path(relative_path: &str) -> bool {
    if relative_path.to_ascii_lowercase().ends_with(".bak") {
        return true;
    }
    relative_path
        .split(['/', '\\'])
        .any(crate::modules::workspace::api::domain::normalizer::is_disabled_folder)
}

fn count_active_ini_hooks(active_ini_refs: &[(PathBuf, String, &[String])]) -> u32 {
    let mut hooks = 0_u32;
    for (_, _, lines) in active_ini_refs {
        for raw_line in *lines {
            let trimmed = without_comment(raw_line).trim();
            if !(trimmed.starts_with('[') && trimmed.ends_with(']')) {
                continue;
            }
            let section = trimmed[1..trimmed.len() - 1].trim().to_ascii_lowercase();
            if section.starts_with("textureoverride")
                || section.starts_with("shaderoverride")
                || section.starts_with("customshader")
            {
                hooks = hooks.saturating_add(1);
            }
        }
    }
    hooks
}

fn classify_perf_tier(
    est_vram_bytes: u64,
    peak_texture_dim: u32,
    large_texture_count: u32,
    missing_mipmap_count: u32,
    mesh_buffer_bytes: u64,
    ini_hook_count: u32,
) -> ModPerfTier {
    if est_vram_bytes >= 300 * MB
        || peak_texture_dim >= OVERKILL_TEXTURE_DIM
        || mesh_buffer_bytes >= 80 * MB
    {
        return ModPerfTier::Overkill;
    }
    if est_vram_bytes >= 160 * MB
        || large_texture_count >= 2
        || mesh_buffer_bytes >= 50 * MB
        || ini_hook_count >= 40
    {
        return ModPerfTier::Heavy;
    }
    if est_vram_bytes >= 64 * MB
        || large_texture_count >= 1
        || mesh_buffer_bytes >= 20 * MB
        || missing_mipmap_count >= 2
    {
        return ModPerfTier::Medium;
    }
    ModPerfTier::Light
}

/// Lightweight file descriptor for header-only performance profiling without hashing.
pub(crate) struct PerfFileInput<'a> {
    pub absolute_path: &'a std::path::Path,
    pub relative_path: &'a str,
    pub size_bytes: u64,
}

/// Computes a header-only performance and VRAM profile for a mod without decoding pixels.
pub(super) fn compute_mod_perf_profile(
    files: &[ScannedFile],
    active_ini_refs: &[(PathBuf, String, &[String])],
) -> ModPerfProfile {
    let inputs: Vec<PerfFileInput<'_>> = files
        .iter()
        .map(|f| PerfFileInput {
            absolute_path: f.absolute_path.as_path(),
            relative_path: f.relative_path.as_str(),
            size_bytes: f.size_bytes,
        })
        .collect();
    let ini_hook_count = count_active_ini_hooks(active_ini_refs);
    compute_perf_profile_from_inputs(&inputs, ini_hook_count)
}

pub(crate) fn count_ini_hooks_in_lines(lines: &[String]) -> u32 {
    let mut hooks = 0_u32;
    for raw_line in lines {
        let trimmed = without_comment(raw_line).trim();
        if !(trimmed.starts_with('[') && trimmed.ends_with(']')) {
            continue;
        }
        let section = trimmed[1..trimmed.len() - 1].trim().to_ascii_lowercase();
        if section.starts_with("textureoverride")
            || section.starts_with("shaderoverride")
            || section.starts_with("customshader")
        {
            hooks = hooks.saturating_add(1);
        }
    }
    hooks
}

pub(crate) fn compute_perf_profile_from_inputs(
    files: &[PerfFileInput<'_>],
    ini_hook_count: u32,
) -> ModPerfProfile {
    let mut est_vram_bytes = 0_u64;
    let mut mesh_buffer_bytes = 0_u64;
    let mut texture_count = 0_u32;
    let mut large_texture_count = 0_u32;
    let mut missing_mipmap_count = 0_u32;
    let mut peak_texture_dim = 0_u32;
    let mut savable_2048 = 0_u64;
    let mut savable_1024 = 0_u64;

    for file in files {
        if is_inactive_or_backup_path(file.relative_path) {
            continue;
        }
        if has_extension(file.relative_path, &["buf", "ib"]) {
            mesh_buffer_bytes = mesh_buffer_bytes.saturating_add(file.size_bytes);
            continue;
        }
        if !has_extension(file.relative_path, &["dds"]) {
            continue;
        }
        let Ok(header) = inspect_dds_file(file.absolute_path) else {
            continue;
        };
        texture_count = texture_count.saturating_add(1);
        let max_dim = header.width.max(header.height);
        peak_texture_dim = peak_texture_dim.max(max_dim);
        if max_dim >= LARGE_TEXTURE_DIM {
            large_texture_count = large_texture_count.saturating_add(1);
        }
        if max_dim >= MIPMAP_CHECK_MIN_DIM && header.mipmap_count <= 1 {
            missing_mipmap_count = missing_mipmap_count.saturating_add(1);
        }
        let vram = estimate_dds_vram_bytes(
            header.width,
            header.height,
            header.mipmap_count,
            header.fourcc.as_deref(),
            header.dxgi_format,
        );
        est_vram_bytes = est_vram_bytes.saturating_add(vram);

        let (_, is_linear_protected) = infer_role_and_linear(file.relative_path, &header);
        if !is_linear_protected {
            if let Some((tw, th)) = compute_target_dimensions(header.width, header.height, 2_048) {
                let after = estimate_dds_vram_bytes(
                    tw,
                    th,
                    header.mipmap_count,
                    header.fourcc.as_deref(),
                    header.dxgi_format,
                );
                savable_2048 = savable_2048.saturating_add(vram.saturating_sub(after));
            }
            if let Some((tw, th)) = compute_target_dimensions(header.width, header.height, 1_024) {
                let after = estimate_dds_vram_bytes(
                    tw,
                    th,
                    header.mipmap_count,
                    header.fourcc.as_deref(),
                    header.dxgi_format,
                );
                savable_1024 = savable_1024.saturating_add(vram.saturating_sub(after));
            }
        }
    }

    let tier = classify_perf_tier(
        est_vram_bytes,
        peak_texture_dim,
        large_texture_count,
        missing_mipmap_count,
        mesh_buffer_bytes,
        ini_hook_count,
    );

    let (recommended_max_dim, est_savable_vram_bytes) = if savable_2048 > 0 {
        (Some(2_048), savable_2048)
    } else if matches!(tier, ModPerfTier::Heavy | ModPerfTier::Overkill) && savable_1024 > 0 {
        (Some(1_024), savable_1024)
    } else {
        (None, 0)
    };

    ModPerfProfile {
        tier,
        est_vram_bytes,
        mesh_buffer_bytes,
        texture_count,
        large_texture_count,
        missing_mipmap_count,
        peak_texture_dim,
        ini_hook_count,
        can_optimize_textures: recommended_max_dim.is_some(),
        recommended_max_dim,
        est_savable_vram_bytes,
    }
}
