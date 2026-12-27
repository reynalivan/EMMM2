//! Unified, inspect-first `ModProfile` V2 profiler (`Analyze Once → Consume Everywhere`).
//!
//! Runs a deterministic 4-stage pipeline cached per `(canonical_root, game_type, fingerprint)`:
//! 1. `ini_ast` — `tree-sitter-migoto` AST + `CommandList` call-graph + `namespace` + hashes.
//! 2. `geometry_probe` — 256-vertex `vb0` AABB + `kiddo` weapon outlier (`BodyArchetype`).
//! 3. `texture_classifier` + `channel_math` — 5-axis weighted evidence scorer + `Ambiguous` guard.
//! 4. `uv_projection` — lazy 128x128 UV-to-3D anatomy region maps (`LEGS`, `TORSO`, `HEAD`, `WEAPON`).

pub mod cache;
pub mod channel_math;
pub mod entity_classifier;
pub mod file_transaction;
pub mod geometry_probe;
pub mod ini_ast;
pub mod mesh_topology;
pub mod primitives;
pub mod texture_classifier;
pub mod types;
pub mod uv_projection;

pub use cache::{invalidate_mod_caches, invalidate_mod_profile_cache};
pub use types::{
    BodyArchetype, ChannelSemantic, DrawAnatomyKind, DrawCallBinding, MaterialChannelMap,
    ModEntityKind, ModPackagingKind, ModProfile, ModProfileSummary, ProfileIniBufferGraph,
    RoleConfidence, ShaderConvention, SkinBaselineProfile, TextureProfileEntry,
    TextureSemanticRole, VariantGroup,
};

use crate::modules::games::api::domain::models::GameType;
use crate::shared::errors::AppError;
use primitives::GLOSSY_BACKUP_SUFFIX;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;
use walkdir::WalkDir;

const MAX_FP_FILES: usize = 2_000;
const MAX_FP_DEPTH: usize = 6;

fn compute_lightweight_fingerprint(canonical_root: &Path, game_type: GameType) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"mod-profile-v5:");
    hasher.update(format!("{game_type:?}").as_bytes());
    let mut entries: Vec<(String, u64, u64)> = Vec::new();
    for entry in WalkDir::new(canonical_root)
        .max_depth(MAX_FP_DEPTH)
        .into_iter()
        .filter_map(Result::ok)
        .take(MAX_FP_FILES)
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        if !matches!(ext.as_str(), "ini" | "dds" | "buf" | "ib" | "vb" | "png") {
            continue;
        }
        let Ok(rel) = path.strip_prefix(canonical_root) else {
            continue;
        };
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        entries.push((
            rel.to_string_lossy()
                .replace('\\', "/")
                .to_ascii_lowercase(),
            meta.len(),
            mtime,
        ));
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    for (rel, len, mtime) in entries {
        hasher.update(rel.as_bytes());
        hasher.update(&len.to_le_bytes());
        hasher.update(&mtime.to_le_bytes());
    }
    hasher.finalize().to_hex()[..24].to_string()
}

fn detect_packaging(
    canonical_root: &Path,
    game_type: GameType,
    has_component_sections: bool,
) -> ModPackagingKind {
    if matches!(game_type, GameType::Efmi | GameType::Wwmi) || has_component_sections {
        return ModPackagingKind::ComponentBased;
    }
    let mut non_disabled_subdirs = 0_usize;
    let mut hex8_ini_subdirs = 0_usize;
    if let Ok(rd) = fs::read_dir(canonical_root) {
        for entry in rd.flatten() {
            if !entry
                .file_type()
                .is_ok_and(|t| t.is_dir() && !t.is_symlink())
            {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            let low = name.to_ascii_lowercase();
            if low.starts_with('.') || low.starts_with("disabled") {
                continue;
            }
            non_disabled_subdirs += 1;
            let is_hex8 = name.len() == 8 && name.chars().all(|c| c.is_ascii_hexdigit());
            if is_hex8 {
                let has_ini = fs::read_dir(entry.path()).ok().is_some_and(|sub| {
                    sub.flatten().any(|f| {
                        f.file_type().is_ok_and(|t| t.is_file())
                            && f.file_name()
                                .to_string_lossy()
                                .to_ascii_lowercase()
                                .ends_with(".ini")
                    })
                });
                if has_ini {
                    hex8_ini_subdirs += 1;
                }
            }
        }
    }
    if hex8_ini_subdirs >= 2 {
        ModPackagingKind::SplitHashParts
    } else if non_disabled_subdirs >= 2 {
        ModPackagingKind::MultiVariantSubdirs
    } else {
        ModPackagingKind::SingleMod
    }
}

fn detect_shader_convention(
    game_type: GameType,
    packaging: ModPackagingKind,
    ini_scan: &ini_ast::IniProfileScan,
    textures: &[TextureProfileEntry],
) -> ShaderConvention {
    match game_type {
        GameType::Gimi => {
            let has_swapped_lightmap = textures.iter().any(|t| {
                (t.role == TextureSemanticRole::LightMap
                    && (t.rel_path.to_ascii_lowercase().contains("shadow")
                        || t.rel_path.to_ascii_lowercase().contains("diffuse")))
                    || (t.role.is_diffuse()
                        && (t.rel_path.to_ascii_lowercase().contains("lightmap")
                            || t.rel_path.to_ascii_lowercase().contains("normalmap")
                            || t.rel_path.to_ascii_lowercase().contains("normal")))
            });
            let has_swapped_face = textures.iter().any(|t| {
                t.role == TextureSemanticRole::FaceDiffuse
                    && t.rel_path.to_ascii_lowercase().contains("normal")
            });
            if has_swapped_lightmap || has_swapped_face {
                ShaderConvention::GimiOrfixSwapped
            } else {
                ShaderConvention::GimiClassic
            }
        }
        GameType::Srmi | GameType::Himi => ShaderConvention::SrmiStandard,
        GameType::Zzmi => {
            let has_highlight = textures
                .iter()
                .any(|t| t.rel_path.to_ascii_lowercase().contains("highlightmap"));
            if packaging == ModPackagingKind::SplitHashParts
                || ini_scan.has_resource_underscore_typo
                || has_highlight
            {
                ShaderConvention::ZzmiLegacySplitHash
            } else {
                ShaderConvention::ZzmiModern
            }
        }
        GameType::Efmi => ShaderConvention::EfmiComponent,
        GameType::Wwmi => ShaderConvention::WwmiComponent,
    }
}

fn backup_or_live_path(canonical_root: &Path, rel_path: &str) -> PathBuf {
    let abs = canonical_root.join(rel_path);
    let bak = crate::modules::library::application::ini::write::backup_path_with_suffix(
        &abs,
        GLOSSY_BACKUP_SUFFIX,
    );
    if bak.is_file() {
        bak
    } else {
        abs
    }
}

#[allow(clippy::too_many_arguments)]
fn build_diagnostic_badges(
    packaging: ModPackagingKind,
    convention: ShaderConvention,
    entity_kind: ModEntityKind,
    has_orfix: bool,
    has_srgb_mismatch: bool,
    has_lod_duplicates: bool,
    ambiguous_count: usize,
    is_naturally_dark_skin: bool,
    zzmi_r_is_roughness: bool,
    variant_count: usize,
) -> Vec<String> {
    let mut badges = Vec::new();
    if let Some(eb) = entity_kind.diagnostic_badge() {
        badges.push(eb.to_string());
    }
    match convention {
        ShaderConvention::GimiOrfixSwapped => badges.push("GIMI ORFix Swapped".to_string()),
        ShaderConvention::GimiClassic if has_orfix => badges.push("GIMI ORFix".to_string()),
        ShaderConvention::GimiClassic => badges.push("GIMI Classic".to_string()),
        ShaderConvention::SrmiStandard => badges.push("SRMI".to_string()),
        ShaderConvention::ZzmiLegacySplitHash => badges.push("ZZMI Split-Hash".to_string()),
        ShaderConvention::ZzmiModern => badges.push("ZZMI".to_string()),
        ShaderConvention::EfmiComponent => badges.push("EFMI Component".to_string()),
        ShaderConvention::WwmiComponent => badges.push("WWMI Component".to_string()),
        ShaderConvention::Generic => {}
    }
    if packaging == ModPackagingKind::SplitHashParts
        && convention != ShaderConvention::ZzmiLegacySplitHash
    {
        badges.push("Split-Hash".to_string());
    }
    if has_lod_duplicates {
        badges.push("LOD0 Dedup".to_string());
    }
    if has_srgb_mismatch {
        badges.push("sRGB LightMap Hint".to_string());
    }
    if is_naturally_dark_skin {
        badges.push("Dark Skin Baseline".to_string());
    }
    if zzmi_r_is_roughness {
        badges.push("ZZMI MatMap R-Roughness".to_string());
    }
    if variant_count >= 2 {
        badges.push(format!("{variant_count} Variants"));
    }
    if ambiguous_count > 0 {
        badges.push(format!("{ambiguous_count} Ambiguous"));
    }
    badges
}

/// Inspects `mod_root` once (or returns the cached `Arc<ModProfile>` for the current
/// filesystem fingerprint) and returns the canonical `ModProfile`.
pub fn profile_mod(mod_root: &Path, game_type: GameType) -> Result<Arc<ModProfile>, AppError> {
    let canonical_root = mod_root
        .canonicalize()
        .map_err(|e| AppError::NotFound(format!("Mod folder unavailable: {e}")))?;
    let fingerprint = compute_lightweight_fingerprint(&canonical_root, game_type);
    let cache_key = cache::make_cache_key(&canonical_root, game_type, &fingerprint);
    if let Some(hit) = cache::get_cached(&cache_key) {
        return Ok(hit);
    }

    // Stage 1: AST + CommandList call-graph INI scan.
    let (ini_scan, _) = ini_ast::analyze_mod_inis(&canonical_root, game_type);
    let packaging = detect_packaging(&canonical_root, game_type, ini_scan.has_component_sections);
    // Stage 2: Fast 256-vertex 3D VB0 geometry archetype + per-texture/VB0 anatomy probe.
    let geo = geometry_probe::probe_mod_geometry(&canonical_root, game_type, &ini_scan);
    // Stage 2B (V4): Entity-kind taxonomy separating humanoids from partners/creatures/weapons/hair/LODs.
    let entity_kind =
        entity_classifier::classify_mod_entity(&canonical_root, game_type, &ini_scan, &geo);
    // Stage 3: 5-Axis weighted evidence texture classification + draw-call co-occurrence pairing.
    let (textures, own_face_diffuse_rel, warnings) = texture_classifier::classify_mod_textures(
        &canonical_root,
        game_type,
        packaging,
        &ini_scan,
        &geo.texture_anatomies,
    );
    let shader_convention = detect_shader_convention(game_type, packaging, &ini_scan, &textures);

    // Stage 3C (V3): Material channel semantics (ZZMI R cutout vs roughness) + skin lightness baseline.
    let zzmi_mat_r_is_cutout = if game_type == GameType::Zzmi {
        textures
            .iter()
            .filter(|t| t.role == TextureSemanticRole::MaterialMap)
            .max_by_key(|t| {
                let paired = u8::from(t.paired_diffuse_rel.is_some());
                (paired, u64::from(t.width) * u64::from(t.height))
            })
            .and_then(|t| {
                let src = backup_or_live_path(&canonical_root, &t.rel_path);
                channel_math::probe_zzmi_mat_r_is_cutout(&src)
            })
            .unwrap_or(true)
    } else {
        false
    };
    let channel_map = MaterialChannelMap::for_game(game_type, zzmi_mat_r_is_cutout);

    let mut body_diffuse_candidates: Vec<&TextureProfileEntry> = textures
        .iter()
        .filter(|t| {
            t.role == TextureSemanticRole::BodyDiffuse
                && t.confidence != RoleConfidence::Ambiguous
                && !matches!(
                    geo.texture_anatomies
                        .get(&t.rel_path.to_ascii_lowercase())
                        .copied(),
                    Some(DrawAnatomyKind::Weapon | DrawAnatomyKind::HeadHair)
                )
        })
        .collect();
    body_diffuse_candidates.sort_by(|a, b| {
        let area_a = u64::from(a.width) * u64::from(a.height);
        let area_b = u64::from(b.width) * u64::from(b.height);
        area_b
            .cmp(&area_a)
            .then_with(|| a.rel_path.len().cmp(&b.rel_path.len()))
    });
    let skin_baseline = body_diffuse_candidates
        .into_iter()
        .take(2)
        .filter_map(|t| {
            let src = backup_or_live_path(&canonical_root, &t.rel_path);
            channel_math::probe_skin_baseline(&src)
        })
        .max_by_key(|s| s.sampled_skin_px);

    // Group textures and VB0s by variant subgroup (`"root"` for single-mod packs).
    let mut vg_map: BTreeMap<String, (Vec<String>, Vec<String>)> = BTreeMap::new();
    for t in &textures {
        vg_map
            .entry(t.variant_group.clone())
            .or_default()
            .0
            .push(t.rel_path.clone());
    }
    for vb_rel in &ini_scan.buffer_graph.vb0_rels {
        let vg = texture_classifier::variant_group_of(vb_rel, packaging);
        vg_map.entry(vg).or_default().1.push(vb_rel.clone());
    }
    let variant_groups: Vec<VariantGroup> = vg_map
        .into_iter()
        .map(|(id, (texture_rels, vb0_rels))| VariantGroup {
            id,
            texture_rels,
            vb0_rels,
        })
        .collect();

    let up_axis = match game_type {
        GameType::Zzmi | GameType::Wwmi | GameType::Efmi => "z".to_string(),
        GameType::Gimi | GameType::Srmi | GameType::Himi => "y".to_string(),
    };
    let has_srgb_mismatch = textures.iter().any(|t| t.has_srgb_mismatch_warning);
    let ambiguous_count = textures
        .iter()
        .filter(|t| t.confidence == RoleConfidence::Ambiguous)
        .count();
    let is_naturally_dark_skin = skin_baseline.is_some_and(|s| s.is_naturally_dark_skin);
    let zzmi_r_is_roughness = game_type == GameType::Zzmi && !zzmi_mat_r_is_cutout;
    let diagnostic_badges = build_diagnostic_badges(
        packaging,
        shader_convention,
        entity_kind,
        ini_scan.has_orfix,
        has_srgb_mismatch,
        ini_scan.has_lod_duplicates,
        ambiguous_count,
        is_naturally_dark_skin,
        zzmi_r_is_roughness,
        variant_groups.len(),
    );

    let profile = Arc::new(ModProfile {
        fingerprint,
        game_type,
        packaging,
        shader_convention,
        body_archetype: geo.body_archetype,
        entity_kind,
        up_axis,
        has_orfix: ini_scan.has_orfix,
        has_slotfix: ini_scan.has_slotfix,
        has_draw_type_guards: ini_scan.has_draw_type_guards,
        has_lod_duplicates: ini_scan.has_lod_duplicates,
        has_empty_default_swapvar: ini_scan.has_empty_default_swapvar,
        has_resource_underscore_typo: ini_scan.has_resource_underscore_typo,
        own_face_diffuse_rel,
        channel_map,
        skin_baseline,
        variant_groups,
        textures,
        diagnostic_badges,
        warnings,
        buffer_graph: ini_scan.buffer_graph,
        draw_calls: ini_scan.draw_calls,
        texture_anatomies: geo.texture_anatomies,
        vb0_anatomies: geo.vb0_anatomies,
    });
    cache::put_cached(cache_key, Arc::clone(&profile));
    Ok(profile)
}

#[cfg(test)]
mod tests;
