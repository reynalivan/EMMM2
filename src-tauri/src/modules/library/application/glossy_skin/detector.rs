//! INI-first, filename-fallback detector for GIMI/ZZMI LightMap & MaterialMap textures.

use super::face_sync::{
    extract_face_hash_from_mod_inis, find_conflicting_active_face_mods, resolve_auto_face,
};
use super::skin_mask::compute_skin_mask;
use super::{
    is_excluded_non_skin_diffuse, FaceSyncContext, GlossyActiveState, GlossyPreviewPlan,
    GlossyTargetEntry, GlossyTargetKind, GLOSSY_BACKUP_SUFFIX, GLOSSY_META_FILENAME,
};
use crate::modules::games::api::domain::models::GameType;
use crate::modules::library::application::ini::document::{list_ini_files, read_ini_document};
use crate::modules::library::application::ini::syntax::strip_3dmigoto_comment;
use crate::modules::library::application::mod3d::base_assets::is_disabled_or_hidden_entry;
use crate::modules::library::application::mods::dds_decoder::decode_dds_to_image_bounded;
use crate::modules::library::application::mods::dds_inspector::inspect_dds_file;
use crate::shared::errors::AppError;
use base64::Engine;
use image::{imageops::FilterType, DynamicImage, ImageFormat, RgbaImage};
use lru::LruCache;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Cursor;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::UNIX_EPOCH;
use walkdir::WalkDir;

const MAX_SCAN_FILES: usize = 5_000;
const MAX_SCAN_DEPTH: usize = 8;
const PREVIEW_MASK_MAX_DIM: u32 = 512;
const IGNORED_DIR_TOKENS: &[&str] = &["/toggles/", "/res_gui/", "/buttonui/", "/ui_icons/"];

pub fn backup_path_for(path: &Path) -> PathBuf {
    crate::modules::library::application::ini::write::backup_path_with_suffix(
        path,
        GLOSSY_BACKUP_SUFFIX,
    )
}

fn normalize_match_key(raw: &str) -> String {
    raw.to_ascii_lowercase().replace(['_', '-'], "")
}

fn strip_trailing_digits(key: &str) -> &str {
    key.trim_end_matches(|c: char| c.is_ascii_digit())
}

/// Shared case-insensitive resolver for auxiliary DDS maps paired with a LightMap/MaterialMap,
/// supporting typo tokens (e.g. `nomalmap`), GIMI 4.x/5.x swapped `*Shadow` LightMaps, and
/// digit-stripped variant fallback (`LightMap2` → base).
fn resolve_paired_aux_map(
    mod_root: &Path,
    target_rel: &str,
    role_tokens: &[&str],
) -> Option<String> {
    let target_path = Path::new(target_rel);
    let parent = target_path.parent()?;
    let stem = target_path.file_stem()?.to_str()?;
    let stem_lower = stem.to_ascii_lowercase();
    let is_gimi_swapped_shadow = stem_lower.contains("shadow")
        && !stem_lower.contains("shadowramp")
        && !stem_lower.contains("ramp");
    let is_light_or_mat = stem_lower.contains("lightmap")
        || stem_lower.contains("light_map")
        || stem_lower.contains("materialmap")
        || stem_lower.contains("material_map")
        || is_gimi_swapped_shadow;
    if !is_light_or_mat {
        return None;
    }
    let dir = mod_root.join(parent);
    if !dir.is_dir() {
        return None;
    }
    let t_key = normalize_match_key(&strip_role_token(stem));
    let t_base = strip_trailing_digits(&t_key);
    let mut base_fallback: Option<String> = None;

    for entry in std::fs::read_dir(&dir).ok()?.filter_map(Result::ok) {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let ext_ok = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("dds"))
            .unwrap_or(false);
        if !ext_ok {
            continue;
        }
        let Some(c_stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let c_lower = c_stem.to_ascii_lowercase();
        let Some(matched_tok) = role_tokens.iter().find(|tok| c_lower.contains(*tok)) else {
            continue;
        };
        let c_key = normalize_match_key(&c_lower.replace(matched_tok, ""));
        if c_key == t_key {
            return try_rel_unix_inside(mod_root, &path);
        }
        if base_fallback.is_none() && t_base.len() >= 3 && strip_trailing_digits(&c_key) == t_base {
            base_fallback = try_rel_unix_inside(mod_root, &path);
        }
    }
    base_fallback
}

/// Case-insensitive resolver for a NormalMap DDS (also matches common `nomalmap` typo and
/// Genshin 4.x/5.x ORFix swapped linear `*Diffuse.dds` normal maps paired with `*Shadow.dds`).
pub(crate) fn resolve_paired_normal_map(mod_root: &Path, target_rel: &str) -> Option<String> {
    if let Some(found) = resolve_paired_aux_map(
        mod_root,
        target_rel,
        &["normalmap", "normal_map", "nomalmap", "nomal_map"],
    ) {
        return Some(found);
    }
    let lower = target_rel.to_ascii_lowercase();
    if lower.contains("shadow") && !lower.contains("shadowramp") {
        if let Some(cand) = resolve_paired_aux_map(mod_root, target_rel, &["diffuse"]) {
            let p = mod_root.join(&cand);
            let bak = backup_path_for(&p);
            let src = if bak.is_file() { bak } else { p };
            if inspect_dds_file(&src).is_ok_and(|h| !h.is_srgb) {
                return Some(cand);
            }
        }
    }
    None
}

/// Case-insensitive resolver for a paired MetalMap DDS (1,600+ real GIMI mods).
pub(crate) fn resolve_paired_metal_map(mod_root: &Path, target_rel: &str) -> Option<String> {
    resolve_paired_aux_map(mod_root, target_rel, &["metalmap", "metal_map"])
}

/// Case-insensitive resolver for a paired TransparencyMask / AlphaMask DDS.
pub(crate) fn resolve_paired_transparency_mask(
    mod_root: &Path,
    target_rel: &str,
) -> Option<String> {
    resolve_paired_aux_map(
        mod_root,
        target_rel,
        &[
            "transparencymask",
            "transparency_mask",
            "alphamask",
            "alpha_mask",
            "idmap",
        ],
    )
}

fn is_ignored_path(rel_path: &str) -> bool {
    let normalized = format!("/{}", rel_path.replace('\\', "/").to_ascii_lowercase());
    if normalized.ends_with(".bak") || normalized.ends_with(GLOSSY_BACKUP_SUFFIX) {
        return true;
    }
    if normalized
        .split('/')
        .any(|seg| !seg.is_empty() && is_disabled_or_hidden_entry(seg))
    {
        return true;
    }
    IGNORED_DIR_TOKENS
        .iter()
        .any(|token| normalized.contains(token))
}

/// Returns a forward-slash path relative to `root`, rejecting any path that escapes `root`
/// (including `..` traversals and symlinks pointing outside `root`).
pub(crate) fn try_rel_unix_inside(root: &Path, path: &Path) -> Option<String> {
    let canon_root = root.canonicalize().ok()?;
    let canon_path = path.canonicalize().ok()?;
    let rel = canon_path.strip_prefix(&canon_root).ok()?;
    if rel.as_os_str().is_empty()
        || rel.components().any(|c| {
            matches!(
                c,
                std::path::Component::ParentDir
                    | std::path::Component::RootDir
                    | std::path::Component::Prefix(_)
            )
        })
    {
        return None;
    }
    Some(rel.to_string_lossy().replace('\\', "/"))
}

#[derive(Clone)]
pub(crate) struct LightTargetEntry {
    pub rel_path: String,
    pub target_kind: GlossyTargetKind,
    pub paired_diffuse_rel_path: Option<String>,
}

#[derive(Clone)]
pub(crate) struct LightTargetPlan {
    pub has_own_face_diffuse: bool,
    pub entries: Vec<LightTargetEntry>,
}

const SCAN_TARGETS_CACHE_CAP: usize = 32;
const MAX_WATCHED_DIRS: usize = 64;
const MAX_WATCHED_FILES: usize = 256;

#[derive(Clone)]
struct CachedLightTargetPlan {
    watched_dirs: Vec<(PathBuf, u128)>,
    watched_files: Vec<(PathBuf, u64, u128)>,
    plan: LightTargetPlan,
}

fn scan_targets_cache() -> &'static Mutex<LruCache<(PathBuf, u8), CachedLightTargetPlan>> {
    static CACHE: OnceLock<Mutex<LruCache<(PathBuf, u8), CachedLightTargetPlan>>> = OnceLock::new();
    CACHE.get_or_init(|| {
        Mutex::new(LruCache::new(
            NonZeroUsize::new(SCAN_TARGETS_CACHE_CAP).expect("nonzero scan targets cache cap"),
        ))
    })
}

fn path_mtime_ns(path: &Path) -> Option<(u64, u128)> {
    let meta = std::fs::metadata(path).ok()?;
    let mtime_ns = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    Some((meta.len(), mtime_ns))
}

fn is_cached_light_plan_fresh(cached: &CachedLightTargetPlan) -> bool {
    for (dir, expected_mtime) in &cached.watched_dirs {
        let Some((_, mtime)) = path_mtime_ns(dir) else {
            return false;
        };
        if mtime != *expected_mtime {
            return false;
        }
    }
    for (file, expected_len, expected_mtime) in &cached.watched_files {
        let Some((len, mtime)) = path_mtime_ns(file) else {
            return false;
        };
        if len != *expected_len || mtime != *expected_mtime {
            return false;
        }
    }
    true
}

pub(crate) fn invalidate_scan_targets_light_cache(mod_root: Option<&Path>) {
    let Ok(mut guard) = scan_targets_cache().lock() else {
        return;
    };
    let Some(root) = mod_root else {
        guard.clear();
        return;
    };
    let canon = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let keys: Vec<(PathBuf, u8)> = guard
        .iter()
        .filter(|((p, _), _)| p == root || p == &canon)
        .map(|(k, _)| k.clone())
        .collect();
    for key in keys {
        guard.pop(&key);
    }
}

fn is_efmi_albedo_candidate(path: &Path, rel_lower: &str) -> bool {
    let file_name = rel_lower.rsplit(['/', '\\']).next().unwrap_or(rel_lower);
    if file_name.contains("9750205d")
        || file_name.contains("normal")
        || file_name.contains("nomal")
        || file_name.contains("lightmap")
        || file_name.contains("rampmap")
        || file_name.contains("metal")
        || file_name.contains("rough")
        || file_name.contains("shadow")
        || file_name.contains("mask")
        || file_name.contains("sdf")
        || is_excluded_non_skin_diffuse(rel_lower)
    {
        return false;
    }
    inspect_dds_file(path)
        .map(|h| {
            let is_efmi_eye_sheet =
                file_name.starts_with("components-") && h.width == 512 && h.height == 512;
            h.is_srgb && h.width >= 128 && h.height >= 128 && !is_efmi_eye_sheet
        })
        .unwrap_or(false)
}

fn is_standalone_face_diffuse(rel_lower: &str, game_type: GameType) -> bool {
    let file_name = rel_lower.rsplit(['/', '\\']).next().unwrap_or(rel_lower);
    if file_name.contains("face") {
        return true;
    }
    matches!(game_type, GameType::Srmi | GameType::Zzmi)
        && file_name.contains("head")
        && !file_name.contains("hair")
        && !file_name.contains("headless")
}

fn is_gimi_swapped_shadow_filename(rel_lower: &str) -> bool {
    let file_name = rel_lower.rsplit(['/', '\\']).next().unwrap_or(rel_lower);
    file_name.contains("shadow")
        && !file_name.contains("shadowramp")
        && !file_name.contains("ramp")
        && !file_name.contains("fx")
}

fn is_gimi_srgb_face_normal_override(path: &Path, rel_lower: &str) -> bool {
    let file_name = rel_lower.rsplit(['/', '\\']).next().unwrap_or(rel_lower);
    if !file_name.contains("face") || !file_name.contains("normal") {
        return false;
    }
    let bak = backup_path_for(path);
    let src = if bak.is_file() {
        bak
    } else {
        path.to_path_buf()
    };
    inspect_dds_file(&src).is_ok_and(|h| h.is_srgb)
}

fn dds_is_srgb_or_bak(mod_root: &Path, rel: &str) -> Option<bool> {
    let p = mod_root.join(rel);
    let bak = backup_path_for(&p);
    let src = if bak.is_file() { bak } else { p };
    inspect_dds_file(&src).ok().map(|h| h.is_srgb)
}

/// Fast candidate scan with zero DDS pixel decodes, zero PNG base64 masks, and zero HTTP calls.
/// Handles classic GIMI/SRMI/ZZMI/HIMI, EFMI sRGB albedos, and Genshin 4.x/5.x ORFix swapped-slot
/// mods (`*Diffuse`=linear NormalMap, `*LightMap`=sRGB Albedo, `*Shadow`=linear LightMap).
pub(crate) fn scan_targets_light(mod_root: &Path, game_type: GameType) -> LightTargetPlan {
    let cache_key = (
        mod_root
            .canonicalize()
            .unwrap_or_else(|_| mod_root.to_path_buf()),
        super::game_type_cache_key(game_type),
    );
    if let Ok(mut guard) = scan_targets_cache().lock() {
        if let Some(cached) = guard.get(&cache_key) {
            if is_cached_light_plan_fresh(cached) {
                return cached.plan.clone();
            }
        }
    }

    let cached = scan_targets_light_uncached(mod_root, game_type);
    let plan = cached.plan.clone();
    if !cached.watched_dirs.is_empty()
        && cached.watched_dirs.len() <= MAX_WATCHED_DIRS
        && cached.watched_files.len() <= MAX_WATCHED_FILES
    {
        if let Ok(mut guard) = scan_targets_cache().lock() {
            guard.put(cache_key, cached);
        }
    }
    plan
}

fn scan_targets_light_uncached(mod_root: &Path, game_type: GameType) -> CachedLightTargetPlan {
    let profile =
        crate::modules::library::application::mod_profile::profile_mod(mod_root, game_type).ok();
    let (mut candidates, mut diffuses) = collect_ini_declared_targets(mod_root, game_type);
    let mut gimi_shadows = BTreeSet::new();
    let mut watched_dirs: Vec<(PathBuf, u128)> = Vec::new();
    let mut watched_files: Vec<(PathBuf, u64, u128)> = Vec::new();
    for entry in WalkDir::new(mod_root)
        .max_depth(MAX_SCAN_DEPTH)
        .into_iter()
        .filter_map(Result::ok)
        .take(MAX_SCAN_FILES)
    {
        let path = entry.path();
        if entry.file_type().is_dir() {
            if watched_dirs.len() <= MAX_WATCHED_DIRS {
                if let Some((_, mtime)) = path_mtime_ns(path) {
                    watched_dirs.push((path.to_path_buf(), mtime));
                }
            }
            continue;
        }
        if !entry.file_type().is_file() {
            continue;
        }
        let ext_lower = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        if (ext_lower == "dds" || ext_lower == "ini") && watched_files.len() <= MAX_WATCHED_FILES {
            if let Some((len, mtime)) = path_mtime_ns(path) {
                watched_files.push((path.to_path_buf(), len, mtime));
            }
        }
        if ext_lower != "dds" {
            continue;
        }
        let Some(rel) = try_rel_unix_inside(mod_root, path) else {
            continue;
        };
        let in_profile = profile
            .as_ref()
            .is_some_and(|p| p.find_texture(&rel).is_some());
        if is_ignored_path(&rel) && !in_profile {
            continue;
        }
        // Skip non-POT UI/preview DDS cards and non-skin auxiliary maps verified by `ModProfile`.
        if let Some(ref prof) = profile {
            if let Some(tex) = prof.find_texture(&rel) {
                if matches!(
                    tex.role,
                    crate::modules::library::application::mod_profile::TextureSemanticRole::UiOrPreview
                        | crate::modules::library::application::mod_profile::TextureSemanticRole::EmissionOrFx
                        | crate::modules::library::application::mod_profile::TextureSemanticRole::ShadowRamp
                        | crate::modules::library::application::mod_profile::TextureSemanticRole::NormalMap
                        | crate::modules::library::application::mod_profile::TextureSemanticRole::MetalMap
                        | crate::modules::library::application::mod_profile::TextureSemanticRole::TransparencyMask
                        | crate::modules::library::application::mod_profile::TextureSemanticRole::StockingMap
                        | crate::modules::library::application::mod_profile::TextureSemanticRole::PointOrRampMap
                        | crate::modules::library::application::mod_profile::TextureSemanticRole::EyeOrFeatureMap
                ) && tex.confidence
                    != crate::modules::library::application::mod_profile::RoleConfidence::Ambiguous
                {
                    continue;
                }
                // Consume verified INI slot/CommandList roles for generic filenames (e.g. `tex_01.dds`).
                if tex.confidence
                    != crate::modules::library::application::mod_profile::RoleConfidence::Ambiguous
                {
                    match tex.role {
                        crate::modules::library::application::mod_profile::TextureSemanticRole::LightMap => {
                            let kind = match game_type {
                                GameType::Gimi => GlossyTargetKind::GimiLightMap,
                                GameType::Srmi => GlossyTargetKind::SrmiLightMap,
                                GameType::Himi => GlossyTargetKind::HimiLightMap,
                                GameType::Zzmi => GlossyTargetKind::ZzmiLightMap,
                                GameType::Efmi | GameType::Wwmi => GlossyTargetKind::BodyDiffuse,
                            };
                            if !kind.is_diffuse_only() {
                                candidates.entry(rel).or_insert(kind);
                                continue;
                            }
                        }
                        crate::modules::library::application::mod_profile::TextureSemanticRole::MaterialMap => {
                            if game_type == GameType::Zzmi {
                                candidates.entry(rel).or_insert(GlossyTargetKind::ZzmiMaterialMap);
                                continue;
                            }
                        }
                        crate::modules::library::application::mod_profile::TextureSemanticRole::BodyDiffuse
                        | crate::modules::library::application::mod_profile::TextureSemanticRole::HairDiffuse
                        | crate::modules::library::application::mod_profile::TextureSemanticRole::FaceDiffuse => {
                            let rel_low = rel.to_ascii_lowercase();
                            if !is_excluded_non_skin_diffuse(&rel_low) {
                                diffuses.insert(rel);
                            }
                            continue;
                        }
                        _ => {}
                    }
                }
            }
        }
        let lower = rel.to_ascii_lowercase();
        if let Some(kind) = classify_name(&rel, game_type) {
            candidates.entry(rel).or_insert(kind);
            continue;
        }
        if game_type == GameType::Gimi && is_gimi_swapped_shadow_filename(&lower) {
            gimi_shadows.insert(rel);
            continue;
        }
        if game_type == GameType::Gimi && is_gimi_srgb_face_normal_override(path, &lower) {
            diffuses.insert(rel);
            continue;
        }
        if is_diffuse_filename(&lower)
            || (game_type == GameType::Efmi && is_efmi_albedo_candidate(path, &lower))
        {
            diffuses.insert(rel);
        }
    }

    // Genshin 4.x/5.x (Fontaine/Natlan/ORFix) swapped-slot remapping:
    // Legacy exporters name `ps-t0` (linear NormalMap) as `*Diffuse.dds`, `ps-t1` (sRGB Albedo) as
    // `*LightMap.dds`, and `ps-t2` (linear LightMap) as `*Shadow.dds`. Remap by DXGI sRGB header!
    let mut swapped_entries: Vec<LightTargetEntry> = Vec::new();
    let mut swapped_lm_keys: BTreeSet<String> = BTreeSet::new();
    let mut linear_normal_diffuses: BTreeSet<String> = BTreeSet::new();
    let mut used_shadows: BTreeSet<String> = BTreeSet::new();
    if game_type == GameType::Gimi {
        let lm_keys: Vec<String> = candidates
            .iter()
            .filter(|(_, kind)| **kind == GlossyTargetKind::GimiLightMap)
            .map(|(rel, _)| rel.clone())
            .collect();
        for lm_rel in lm_keys {
            // Never falsely swap a texture that ModProfile verified as an accidental sRGB re-save
            // or flagged Ambiguous.
            if let Some(ref prof) = profile {
                if let Some(tex) = prof.find_texture(&lm_rel) {
                    if tex.has_srgb_mismatch_warning
                        || tex.confidence
                            == crate::modules::library::application::mod_profile::RoleConfidence::Ambiguous
                    {
                        continue;
                    }
                }
            }
            if dds_is_srgb_or_bak(mod_root, &lm_rel) != Some(true) {
                continue;
            }
            swapped_lm_keys.insert(lm_rel.clone());
            // Paired linear `*Diffuse.dds` is actually the NormalMap — never treat as Diffuse!
            if let Some(linear_diff) = find_paired_diffuse(&lm_rel, &diffuses) {
                if dds_is_srgb_or_bak(mod_root, &linear_diff) == Some(false) {
                    linear_normal_diffuses.insert(linear_diff);
                }
            }
            if let Some(shadow_rel) = find_paired_diffuse(&lm_rel, &gimi_shadows) {
                if dds_is_srgb_or_bak(mod_root, &shadow_rel) == Some(false)
                    && used_shadows.insert(shadow_rel.clone())
                {
                    swapped_entries.push(LightTargetEntry {
                        rel_path: shadow_rel,
                        target_kind: GlossyTargetKind::GimiLightMap,
                        paired_diffuse_rel_path: Some(lm_rel),
                    });
                    continue;
                }
            }
            // No paired linear `*Shadow.dds` -> promote sRGB `*LightMap.dds` to standalone Diffuse.
            diffuses.insert(lm_rel);
        }
        for key in &swapped_lm_keys {
            candidates.remove(key);
        }
        for norm_rel in &linear_normal_diffuses {
            diffuses.remove(norm_rel);
        }
    }

    let mut paired_diffuse_set = BTreeSet::new();
    let mut entries = Vec::with_capacity(candidates.len() + swapped_entries.len());
    for se in swapped_entries {
        if let Some(ref drel) = se.paired_diffuse_rel_path {
            paired_diffuse_set.insert(drel.clone());
        }
        entries.push(se);
    }
    for (rel_path, target_kind) in candidates {
        let paired_diffuse_rel_path = profile
            .as_ref()
            .and_then(|prof| prof.find_texture(&rel_path))
            .and_then(|tex| tex.paired_diffuse_rel.clone())
            .filter(|d| diffuses.contains(d) || mod_root.join(d).is_file())
            .or_else(|| find_paired_diffuse(&rel_path, &diffuses));
        // Never swallow a true FaceDiffuse (e.g. SRMI `RuanMeiHeadADiffuse.dds` paired with face SDF
        // `RuanMeiHeadAt3.dds` / `HeadALightMap.dds`) into a body-LightMap entry — HoYo face maps
        // are directional shadow SDFs, so faces must ALWAYS route through `FaceDiffuse`!
        let paired_is_face = paired_diffuse_rel_path.as_ref().is_some_and(|drel| {
            profile.as_ref().is_some_and(|p| {
                p.find_texture(drel).is_some_and(|t| {
                    t.role
                        == crate::modules::library::application::mod_profile::TextureSemanticRole::FaceDiffuse
                })
            }) || is_standalone_face_diffuse(&drel.to_ascii_lowercase(), game_type)
        });
        if paired_is_face {
            continue;
        }
        if let Some(ref drel) = paired_diffuse_rel_path {
            paired_diffuse_set.insert(drel.clone());
        }
        entries.push(LightTargetEntry {
            rel_path,
            target_kind,
            paired_diffuse_rel_path,
        });
    }
    for diff_rel in diffuses {
        if paired_diffuse_set.contains(&diff_rel) {
            continue;
        }
        let lower = diff_rel.to_ascii_lowercase();
        if is_excluded_non_skin_diffuse(&lower) {
            continue;
        }
        let prof_is_face = profile.as_ref().is_some_and(|p| {
            p.find_texture(&diff_rel).is_some_and(|t| {
                t.role
                    == crate::modules::library::application::mod_profile::TextureSemanticRole::FaceDiffuse
            })
        });
        let target_kind = if prof_is_face || is_standalone_face_diffuse(&lower, game_type) {
            GlossyTargetKind::FaceDiffuse
        } else {
            GlossyTargetKind::BodyDiffuse
        };
        entries.push(LightTargetEntry {
            rel_path: diff_rel,
            target_kind,
            paired_diffuse_rel_path: None,
        });
    }
    let has_own_face_diffuse = entries
        .iter()
        .any(|e| e.target_kind == GlossyTargetKind::FaceDiffuse);
    CachedLightTargetPlan {
        watched_dirs,
        watched_files,
        plan: LightTargetPlan {
            has_own_face_diffuse,
            entries,
        },
    }
}

fn classify_name(rel_path: &str, game_type: GameType) -> Option<GlossyTargetKind> {
    let lower = rel_path.to_ascii_lowercase();
    if lower.contains("lightmap") {
        return match game_type {
            GameType::Gimi => Some(GlossyTargetKind::GimiLightMap),
            GameType::Srmi => Some(GlossyTargetKind::SrmiLightMap),
            GameType::Himi => Some(GlossyTargetKind::HimiLightMap),
            GameType::Zzmi => Some(GlossyTargetKind::ZzmiLightMap),
            _ => None,
        };
    }
    if game_type == GameType::Zzmi && lower.contains("materialmap") {
        return Some(GlossyTargetKind::ZzmiMaterialMap);
    }
    None
}

fn is_albedo_role(stem_lower: &str) -> bool {
    // Match `albedo` as a texture role token (e.g. `BodyAlbedo`, `Body_Albedo`, `AlbedoBody_Albedo`),
    // never as a leading character name like `AlbedoBodyLightMap` or `AlbedoBodyDiffuse`.
    stem_lower.ends_with("albedo")
        || stem_lower.contains("_albedo")
        || stem_lower.contains("-albedo")
}

fn is_diffuse_filename(rel_or_name_lower: &str) -> bool {
    let file_stem = rel_or_name_lower
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(rel_or_name_lower);
    let stem = file_stem.strip_suffix(".dds").unwrap_or(file_stem);
    stem.contains("diffuse") || is_albedo_role(stem)
}

fn strip_role_token(stem: &str) -> String {
    let lower = stem.to_ascii_lowercase();
    for token in ["lightmap", "materialmap", "diffuse"] {
        if let Some(idx) = lower.find(token) {
            let mut out = String::with_capacity(stem.len());
            out.push_str(&stem[..idx]);
            out.push_str(&stem[idx + token.len()..]);
            return out.to_ascii_lowercase();
        }
    }
    if !lower.contains("shadowramp") {
        if let Some(idx) = lower.find("shadow") {
            let mut out = String::with_capacity(stem.len());
            out.push_str(&stem[..idx]);
            out.push_str(&stem[idx + "shadow".len()..]);
            return out.to_ascii_lowercase();
        }
    }
    if is_albedo_role(&lower) {
        if let Some(idx) = lower.rfind("albedo") {
            let mut out = String::with_capacity(stem.len());
            out.push_str(&stem[..idx]);
            out.push_str(&stem[idx + "albedo".len()..]);
            return out.to_ascii_lowercase();
        }
    }
    lower
}

fn collect_ini_declared_targets(
    mod_root: &Path,
    game_type: GameType,
) -> (BTreeMap<String, GlossyTargetKind>, BTreeSet<String>) {
    let mut targets = BTreeMap::new();
    let mut diffuses = BTreeSet::new();

    let Ok(ini_paths) = list_ini_files(mod_root) else {
        return (targets, diffuses);
    };

    for ini_path in ini_paths {
        let Ok(doc) = read_ini_document(&ini_path) else {
            continue;
        };
        let ini_dir = ini_path.parent().unwrap_or(mod_root);
        let mut current_section = String::new();

        for raw_line in &doc.raw_lines {
            let line = strip_3dmigoto_comment(raw_line);
            if line.is_empty() {
                continue;
            }
            if let Some(rest) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                current_section = rest.trim().to_ascii_lowercase();
                continue;
            }
            let Some((lhs, rhs)) = line.split_once('=') else {
                continue;
            };
            if !lhs.trim().eq_ignore_ascii_case("filename") {
                continue;
            }
            let raw_file = rhs.trim().trim_matches('"');
            if !raw_file.to_ascii_lowercase().ends_with(".dds") {
                continue;
            }
            let candidate = ini_dir.join(raw_file);
            if !candidate.is_file() {
                continue;
            }
            // Reject any INI filename that escapes `mod_root` (e.g. `..\..\other.dds`).
            let Some(rel) = try_rel_unix_inside(mod_root, &candidate) else {
                continue;
            };
            if is_ignored_path(&rel) {
                continue;
            }
            if current_section.contains("lightmap")
                || raw_file.to_ascii_lowercase().contains("lightmap")
            {
                let kind = match game_type {
                    GameType::Gimi => Some(GlossyTargetKind::GimiLightMap),
                    GameType::Srmi => Some(GlossyTargetKind::SrmiLightMap),
                    GameType::Himi => Some(GlossyTargetKind::HimiLightMap),
                    GameType::Zzmi => Some(GlossyTargetKind::ZzmiLightMap),
                    _ => None,
                };
                if let Some(k) = kind {
                    targets.insert(rel, k);
                }
            } else if game_type == GameType::Zzmi
                && (current_section.contains("materialmap")
                    || raw_file.to_ascii_lowercase().contains("materialmap"))
            {
                targets.insert(rel, GlossyTargetKind::ZzmiMaterialMap);
            } else if current_section.contains("diffuse")
                || raw_file.to_ascii_lowercase().contains("diffuse")
            {
                diffuses.insert(rel);
            }
        }
    }

    (targets, diffuses)
}

fn find_paired_diffuse(target_rel: &str, all_diffuses: &BTreeSet<String>) -> Option<String> {
    let target_path = Path::new(target_rel);
    let target_dir = target_path
        .parent()
        .map(|p| p.to_string_lossy().replace('\\', "/"));
    let target_stem = target_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    let target_key = strip_role_token(target_stem);

    // Exact stem + same directory match first
    for diff in all_diffuses {
        let diff_path = Path::new(diff);
        let diff_dir = diff_path
            .parent()
            .map(|p| p.to_string_lossy().replace('\\', "/"));
        let diff_stem = diff_path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        if diff_dir == target_dir && strip_role_token(diff_stem) == target_key {
            return Some(diff.clone());
        }
    }

    // Stem-only match across subdirs
    for diff in all_diffuses {
        let diff_stem = Path::new(diff)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        if strip_role_token(diff_stem) == target_key {
            return Some(diff.clone());
        }
    }

    // Prefix / base-stem match for multi-skin variants (e.g. BodyLightMap + BodyDiffuse_White)
    // and digit-stripped fallback for numbered LightMaps (e.g. ArlecchinoBodyLightMap1..4 -> BodyDiffuse).
    let target_base = strip_trailing_digits(&target_key);
    if target_key.len() >= 3 {
        for diff in all_diffuses {
            let diff_path = Path::new(diff);
            let diff_dir = diff_path
                .parent()
                .map(|p| p.to_string_lossy().replace('\\', "/"));
            let diff_stem = diff_path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            if diff_dir == target_dir && strip_role_token(diff_stem).starts_with(&target_key) {
                return Some(diff.clone());
            }
        }
        for diff in all_diffuses {
            let diff_stem = Path::new(diff)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("");
            if strip_role_token(diff_stem).starts_with(&target_key) {
                return Some(diff.clone());
            }
        }
    }
    if target_base.len() >= 3 && target_base != target_key {
        for diff in all_diffuses {
            let diff_path = Path::new(diff);
            let diff_dir = diff_path
                .parent()
                .map(|p| p.to_string_lossy().replace('\\', "/"));
            let diff_stem = diff_path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            let d_key = strip_role_token(diff_stem);
            if diff_dir == target_dir && strip_trailing_digits(&d_key) == target_base {
                return Some(diff.clone());
            }
        }
        for diff in all_diffuses {
            let diff_stem = Path::new(diff)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("");
            let d_key = strip_role_token(diff_stem);
            if strip_trailing_digits(&d_key) == target_base {
                return Some(diff.clone());
            }
        }
    }

    None
}

fn build_mask_preview_data_url(base: &RgbaImage, mask: &[u8]) -> Option<String> {
    let (w, h) = base.dimensions();
    if w == 0 || h == 0 || mask.len() != (w as usize) * (h as usize) {
        return None;
    }

    let mut overlay = base.clone();
    let raw = overlay.as_mut();
    for (idx, &m) in mask.iter().enumerate() {
        if m == 0 {
            continue;
        }
        let a = (m as f32 / 255.0) * 0.55;
        let inv = 1.0 - a;
        let p = idx * 4;
        raw[p] = (raw[p] as f32 * inv + 239.0 * a).round() as u8;
        raw[p + 1] = (raw[p + 1] as f32 * inv + 68.0 * a).round() as u8;
        raw[p + 2] = (raw[p + 2] as f32 * inv + 68.0 * a).round() as u8;
        raw[p + 3] = 255;
    }

    let max_preview = 512_u32;
    let thumb = if w > max_preview || h > max_preview {
        DynamicImage::ImageRgba8(overlay)
            .resize(max_preview, max_preview, FilterType::Triangle)
            .to_rgba8()
    } else {
        overlay
    };

    let mut png_bytes = Vec::new();
    DynamicImage::ImageRgba8(thumb)
        .write_to(&mut Cursor::new(&mut png_bytes), ImageFormat::Png)
        .ok()?;
    let encoded = base64::engine::general_purpose::STANDARD.encode(&png_bytes);
    Some(format!("data:image/png;base64,{encoded}"))
}

fn compute_quick_coverage_and_preview(
    game_type: GameType,
    target_kind: GlossyTargetKind,
    source_path: &Path,
    diffuse_path: Option<&Path>,
    render_thumb: bool,
) -> (f32, Option<String>) {
    let Ok((_, target_img)) = decode_dds_to_image_bounded(source_path, PREVIEW_MASK_MAX_DIM) else {
        return (0.0, None);
    };
    let target_rgba = target_img.to_rgba8();
    let (tw, th) = target_rgba.dimensions();
    let diffuse_rgba = diffuse_path.and_then(|dp| {
        decode_dds_to_image_bounded(dp, PREVIEW_MASK_MAX_DIM)
            .ok()
            .map(|(_, img)| {
                let rgba = img.to_rgba8();
                if rgba.dimensions() == (tw, th) {
                    rgba
                } else {
                    image::imageops::resize(&rgba, tw, th, FilterType::Triangle)
                }
            })
    });
    let (mask, pct) =
        compute_skin_mask(game_type, target_kind, &target_rgba, diffuse_rgba.as_ref());
    let preview_url = if render_thumb {
        let base_for_preview = diffuse_rgba.as_ref().unwrap_or(&target_rgba);
        build_mask_preview_data_url(base_for_preview, &mask)
    } else {
        None
    };
    ((pct * 10.0).round() / 10.0, preview_url)
}

/// Lightweight check for the active Glossy Skin metadata in `mod_root`
/// without decoding any DDS files (used for mod preview panel badge).
pub fn read_glossy_active_state(mod_root: &Path) -> Option<GlossyActiveState> {
    let meta_path = mod_root.join(GLOSSY_META_FILENAME);
    let raw = std::fs::read_to_string(meta_path).ok()?;
    serde_json::from_str::<GlossyActiveState>(&raw).ok()
}

/// Scans `mod_root` and builds a preview plan of candidate LightMap/MaterialMap textures.
pub fn preview_glossy_skin(
    mod_root: &Path,
    game_type: GameType,
    face_ctx: &FaceSyncContext,
) -> Result<GlossyPreviewPlan, AppError> {
    if !matches!(
        game_type,
        GameType::Gimi | GameType::Srmi | GameType::Zzmi | GameType::Himi | GameType::Efmi
    ) {
        return Ok(GlossyPreviewPlan {
            game_type,
            supported: false,
            unsupported_reason: Some(
                "Skin & Material Studio currently supports GIMI (Genshin), SRMI (HSR), ZZMI (ZZZ), HIMI (HI3), and EFMI (Endfield) only."
                    .to_string(),
            ),
            has_any_backup: false,
            has_own_face_diffuse: false,
            auto_face_available: false,
            auto_face_source: None,
            auto_face_hash: None,
            face_hash_conflicts: Vec::new(),
            has_zzmi_slotfix: false,
            has_unmatched_normal_map: false,
            mod_profile: None,
            active_state: None,
            entries: Vec::new(),
        });
    }

    let mod_profile =
        crate::modules::library::application::mod_profile::profile_mod(mod_root, game_type).ok();
    let mod_profile_summary = mod_profile.as_ref().map(|p| p.to_summary());
    let light_plan = scan_targets_light(mod_root, game_type);
    let mod_has_any_normal_map = mod_profile.as_ref().is_some_and(|p| {
        p.textures.iter().any(|t| {
            t.role
                == crate::modules::library::application::mod_profile::TextureSemanticRole::NormalMap
        })
    });
    let mut has_any_backup = false;
    let mut has_unmatched_normal_map = false;
    let mut entries = Vec::with_capacity(light_plan.entries.len());

    for (entry_idx, light_entry) in light_plan.entries.into_iter().enumerate() {
        let render_thumb = entry_idx < 16;
        let rel_path = light_entry.rel_path;
        let target_kind = light_entry.target_kind;
        let paired_diffuse_rel_path = light_entry.paired_diffuse_rel_path;
        let is_ambiguous = mod_profile
            .as_ref()
            .and_then(|p| p.find_texture(&rel_path))
            .is_some_and(|t| {
                t.confidence
                    == crate::modules::library::application::mod_profile::RoleConfidence::Ambiguous
            });
        let is_weapon = mod_profile.as_ref().is_some_and(|p| {
            p.texture_anatomy(&rel_path)
                == crate::modules::library::application::mod_profile::DrawAnatomyKind::Weapon
        });
        let abs_path = mod_root.join(&rel_path);
        if !abs_path.is_file() {
            continue;
        }
        let bak_path = backup_path_for(&abs_path);
        let has_lm_backup = bak_path.is_file();

        if target_kind.is_diffuse_only() {
            let has_backup = has_lm_backup;
            if has_backup {
                has_any_backup = true;
            }
            let inspect_path = if has_backup { &bak_path } else { &abs_path };
            let Ok(header) = inspect_dds_file(inspect_path) else {
                continue;
            };
            let (skin_coverage_pct, mask_preview_data_url) = compute_quick_coverage_and_preview(
                game_type,
                target_kind,
                inspect_path,
                None,
                render_thumb,
            );
            let is_face = target_kind == GlossyTargetKind::FaceDiffuse;
            let recommended = !is_ambiguous
                && !is_weapon
                && if is_face {
                    skin_coverage_pct >= 5.0
                } else if game_type == GameType::Efmi {
                    skin_coverage_pct >= 0.5 || (header.width >= 512 && header.height >= 512)
                } else {
                    skin_coverage_pct >= 1.5
                };
            entries.push(GlossyTargetEntry {
                rel_path,
                target_kind,
                paired_diffuse_rel_path: None,
                width: header.width,
                height: header.height,
                skin_coverage_pct,
                has_backup,
                recommended,
                mask_preview_data_url,
            });
            continue;
        }

        let has_diff_backup = paired_diffuse_rel_path
            .as_ref()
            .map(|rel| backup_path_for(&mod_root.join(rel)).is_file())
            .unwrap_or(false);
        let paired_nm_rel = mod_profile
            .as_ref()
            .and_then(|p| p.find_texture(&rel_path))
            .and_then(|t| t.paired_normal_rel.clone())
            .or_else(|| resolve_paired_normal_map(mod_root, &rel_path));
        // Only warn about unmatched normal maps when the mod actually ships a NormalMap on disk
        // (eliminates false-alarm spam on SRMI/GIMI mods that intentionally ship zero NormalMaps).
        if mod_has_any_normal_map && paired_nm_rel.is_none() {
            has_unmatched_normal_map = true;
        }
        let has_nm_backup = paired_nm_rel
            .map(|rel| backup_path_for(&mod_root.join(rel)).is_file())
            .unwrap_or(false);
        let has_backup = has_lm_backup || has_diff_backup || has_nm_backup;
        if has_backup {
            has_any_backup = true;
        }
        let inspect_path = if has_lm_backup { &bak_path } else { &abs_path };
        let Ok(header) = inspect_dds_file(inspect_path) else {
            continue;
        };

        let paired_diffuse_abs = paired_diffuse_rel_path.as_ref().map(|rel| {
            let dp = mod_root.join(rel);
            let dbak = backup_path_for(&dp);
            if dbak.is_file() {
                dbak
            } else {
                dp
            }
        });

        let (skin_coverage_pct, mask_preview_data_url) = compute_quick_coverage_and_preview(
            game_type,
            target_kind,
            inspect_path,
            paired_diffuse_abs.as_deref(),
            render_thumb,
        );

        let lower = rel_path.to_ascii_lowercase();
        let name_hint = lower.contains("body") || lower.contains("dress") || lower.contains("skin");
        let is_head_or_hair =
            lower.contains("head") || lower.contains("hair") || lower.contains("face");
        let srmi_body_hint = game_type == GameType::Srmi
            && name_hint
            && !is_head_or_hair
            && paired_diffuse_abs.is_some();
        // V5 Canonical Pairing Guard: when a LightMap has a matching paired sRGB `*Diffuse.dds`
        // (`YukongBodyALightMap`, `FurinaBodyLightMap`, `Citlali`), do not silently drop it purely
        // because an INI slot was commented out (`Ambiguous`).
        let has_srgb_paired_diffuse = paired_diffuse_abs
            .as_deref()
            .and_then(|p| inspect_dds_file(p).ok())
            .is_some_and(|h| h.is_srgb);
        let safe_override_ambiguous =
            is_ambiguous && has_srgb_paired_diffuse && (name_hint || srmi_body_hint);
        let gimi_head_neck_ear = game_type == GameType::Gimi
            && lower.contains("head")
            && !lower.contains("face")
            && has_srgb_paired_diffuse;
        let recommended = (!is_ambiguous || safe_override_ambiguous)
            && !is_weapon
            && (skin_coverage_pct >= 1.5
                || (is_head_or_hair && !lower.contains("face") && skin_coverage_pct >= 0.10)
                || gimi_head_neck_ear
                || (name_hint && !is_head_or_hair && skin_coverage_pct > 0.0)
                || (srmi_body_hint && skin_coverage_pct >= 0.0));

        entries.push(GlossyTargetEntry {
            rel_path,
            target_kind,
            paired_diffuse_rel_path,
            width: header.width,
            height: header.height,
            skin_coverage_pct,
            has_backup,
            recommended,
            mask_preview_data_url,
        });
    }

    // Prioritize primary body & head/face entries ahead of deep variant duplicates so capped
    // previews on mega-packs (e.g. `Rosaria2`, `Citlali`) never drop the active body diffuse.
    entries.sort_by_key(|e| {
        let low = e.rel_path.to_ascii_lowercase();
        let depth = low.matches('/').count();
        let role_rank: u8 = if e.target_kind == GlossyTargetKind::FaceDiffuse {
            1
        } else if low.contains("body") {
            0
        } else if low.contains("head") || low.contains("hair") {
            2
        } else if low.contains("dress") {
            3
        } else {
            4
        };
        (!e.recommended, role_rank, depth, low.len(), low)
    });

    let has_own_face_diffuse = entries
        .iter()
        .any(|e| e.target_kind == GlossyTargetKind::FaceDiffuse);
    let auto_face = resolve_auto_face(mod_root, game_type, face_ctx);
    let auto_face_hash = auto_face
        .as_ref()
        .and_then(|f| f.face_hash.clone())
        .or_else(|| extract_face_hash_from_mod_inis(mod_root));
    let face_hash_conflicts = auto_face_hash
        .as_deref()
        .map(|h| find_conflicting_active_face_mods(mod_root, h))
        .unwrap_or_default();

    let active_state = if has_any_backup {
        std::fs::read_to_string(mod_root.join(GLOSSY_META_FILENAME))
            .ok()
            .and_then(|raw| serde_json::from_str::<GlossyActiveState>(&raw).ok())
    } else {
        None
    };

    let has_zzmi_slotfix = if game_type == GameType::Zzmi {
        list_ini_files(mod_root)
            .ok()
            .map(|inis| {
                inis.iter().any(|p| {
                    read_ini_document(p)
                        .ok()
                        .map(|doc| {
                            doc.raw_lines.iter().any(|line| {
                                let l = line.to_ascii_lowercase();
                                l.contains("resource\\zzmi\\diffuse")
                                    || l.contains("commandlist\\zzmi\\settextures")
                            })
                        })
                        .unwrap_or(false)
                })
            })
            .unwrap_or(false)
    } else {
        false
    };

    Ok(GlossyPreviewPlan {
        game_type,
        supported: true,
        unsupported_reason: None,
        has_any_backup,
        has_own_face_diffuse,
        auto_face_available: !has_own_face_diffuse && auto_face.is_some(),
        auto_face_source: if has_own_face_diffuse {
            None
        } else {
            auto_face.as_ref().map(|f| f.source_label.clone())
        },
        auto_face_hash,
        face_hash_conflicts,
        has_zzmi_slotfix,
        has_unmatched_normal_map,
        mod_profile: mod_profile_summary,
        active_state,
        entries,
    })
}
