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
use crate::modules::library::application::mods::dds_decoder::decode_dds_to_image_bounded;
use crate::modules::library::application::mods::dds_inspector::inspect_dds_file;
use crate::shared::errors::AppError;
use base64::Engine;
use image::{imageops::FilterType, DynamicImage, ImageFormat, RgbaImage};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Cursor;
use std::path::{Path, PathBuf};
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
/// supporting typo tokens (e.g. `nomalmap`) and digit-stripped variant fallback (`LightMap2` → base).
fn resolve_paired_aux_map(
    mod_root: &Path,
    target_rel: &str,
    role_tokens: &[&str],
) -> Option<String> {
    let target_path = Path::new(target_rel);
    let parent = target_path.parent()?;
    let stem = target_path.file_stem()?.to_str()?;
    let stem_lower = stem.to_ascii_lowercase();
    let is_light_or_mat = stem_lower.contains("lightmap")
        || stem_lower.contains("light_map")
        || stem_lower.contains("materialmap")
        || stem_lower.contains("material_map");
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

/// Case-insensitive resolver for a NormalMap DDS (also matches common `nomalmap` typo).
pub(crate) fn resolve_paired_normal_map(mod_root: &Path, target_rel: &str) -> Option<String> {
    resolve_paired_aux_map(
        mod_root,
        target_rel,
        &["normalmap", "normal_map", "nomalmap", "nomal_map"],
    )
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
        .any(|seg| seg.starts_with("disabled ") || seg.starts_with("disabled_"))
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

fn to_rel_unix(root: &Path, path: &Path) -> String {
    try_rel_unix_inside(root, path).unwrap_or_default()
}

pub(crate) struct LightTargetEntry {
    pub rel_path: String,
    pub target_kind: GlossyTargetKind,
    pub paired_diffuse_rel_path: Option<String>,
}

pub(crate) struct LightTargetPlan {
    pub has_own_face_diffuse: bool,
    pub entries: Vec<LightTargetEntry>,
}

/// Fast candidate scan with zero DDS pixel decodes, zero PNG base64 masks, and zero HTTP calls.
pub(crate) fn scan_targets_light(mod_root: &Path, game_type: GameType) -> LightTargetPlan {
    let (mut candidates, mut diffuses) = collect_ini_declared_targets(mod_root, game_type);
    for entry in WalkDir::new(mod_root)
        .max_depth(MAX_SCAN_DEPTH)
        .into_iter()
        .filter_map(Result::ok)
        .take(MAX_SCAN_FILES)
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| !e.eq_ignore_ascii_case("dds"))
            .unwrap_or(true)
        {
            continue;
        }
        let Some(rel) = try_rel_unix_inside(mod_root, path) else {
            continue;
        };
        if is_ignored_path(&rel) {
            continue;
        }
        let lower = rel.to_ascii_lowercase();
        if let Some(kind) = classify_name(&rel, game_type) {
            candidates.entry(rel).or_insert(kind);
            continue;
        }
        if is_diffuse_filename(&lower) {
            diffuses.insert(rel);
        }
    }

    let mut paired_diffuse_set = BTreeSet::new();
    let mut entries = Vec::with_capacity(candidates.len());
    for (rel_path, target_kind) in candidates {
        let paired_diffuse_rel_path = find_paired_diffuse(&rel_path, &diffuses);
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
        let target_kind = if lower.contains("face") || lower.contains("head") {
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
    LightTargetPlan {
        has_own_face_diffuse,
        entries,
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
    let base_for_preview = diffuse_rgba.as_ref().unwrap_or(&target_rgba);
    let preview_url = build_mask_preview_data_url(base_for_preview, &mask);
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
        GameType::Gimi | GameType::Srmi | GameType::Zzmi | GameType::Himi
    ) {
        return Ok(GlossyPreviewPlan {
            game_type,
            supported: false,
            unsupported_reason: Some(
                "Skin & Material Studio currently supports GIMI (Genshin), SRMI (HSR), ZZMI (ZZZ), and HIMI (HI3) only."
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
            active_state: None,
            entries: Vec::new(),
        });
    }

    let (mut candidates, mut diffuses) = collect_ini_declared_targets(mod_root, game_type);

    for entry in WalkDir::new(mod_root)
        .max_depth(MAX_SCAN_DEPTH)
        .into_iter()
        .filter_map(Result::ok)
        .take(MAX_SCAN_FILES)
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| !e.eq_ignore_ascii_case("dds"))
            .unwrap_or(true)
        {
            continue;
        }
        let rel = to_rel_unix(mod_root, path);
        if is_ignored_path(&rel) {
            continue;
        }
        let lower = rel.to_ascii_lowercase();
        // Always classify LightMap / MaterialMap BEFORE Diffuse / Albedo so a character
        // literally named "Albedo" (e.g. `AlbedoBodyLightMap.dds`) is never misclassified.
        if let Some(kind) = classify_name(&rel, game_type) {
            candidates.entry(rel).or_insert(kind);
            continue;
        }
        if is_diffuse_filename(&lower) {
            diffuses.insert(rel);
        }
    }

    let mut has_any_backup = false;
    let mut has_unmatched_normal_map = false;
    let mut paired_diffuse_set = BTreeSet::new();
    let mut entries = Vec::with_capacity(candidates.len());

    for (rel_path, target_kind) in candidates {
        let abs_path = mod_root.join(&rel_path);
        if !abs_path.is_file() {
            continue;
        }
        let bak_path = backup_path_for(&abs_path);
        let has_lm_backup = bak_path.is_file();
        let paired_diffuse_rel_path = find_paired_diffuse(&rel_path, &diffuses);
        let has_diff_backup = paired_diffuse_rel_path
            .as_ref()
            .map(|rel| backup_path_for(&mod_root.join(rel)).is_file())
            .unwrap_or(false);
        let paired_nm_rel = resolve_paired_normal_map(mod_root, &rel_path);
        if paired_nm_rel.is_none() {
            has_unmatched_normal_map = true;
        }
        let has_nm_backup = paired_nm_rel
            .map(|rel| backup_path_for(&mod_root.join(rel)).is_file())
            .unwrap_or(false);
        let has_backup = has_lm_backup || has_diff_backup || has_nm_backup;
        if has_backup {
            has_any_backup = true;
        }
        if let Some(ref drel) = paired_diffuse_rel_path {
            paired_diffuse_set.insert(drel.clone());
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
        );

        let lower = rel_path.to_ascii_lowercase();
        let name_hint = lower.contains("body") || lower.contains("dress") || lower.contains("skin");
        let is_head_or_hair =
            lower.contains("head") || lower.contains("hair") || lower.contains("face");
        let recommended = skin_coverage_pct >= 1.5
            || (is_head_or_hair && !lower.contains("face") && skin_coverage_pct >= 0.25)
            || (name_hint && !is_head_or_hair && skin_coverage_pct > 0.0);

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

    // Include standalone Face/Head and multi-skin Body Diffuse variants as Tan-Only targets.
    for diff_rel in diffuses {
        if paired_diffuse_set.contains(&diff_rel) {
            continue;
        }
        let lower = diff_rel.to_ascii_lowercase();
        if is_excluded_non_skin_diffuse(&lower) {
            continue;
        }
        let is_face = lower.contains("face") || lower.contains("head");
        let target_kind = if is_face {
            GlossyTargetKind::FaceDiffuse
        } else {
            GlossyTargetKind::BodyDiffuse
        };
        let abs_path = mod_root.join(&diff_rel);
        if !abs_path.is_file() {
            continue;
        }
        let bak_path = backup_path_for(&abs_path);
        let has_backup = bak_path.is_file();
        if has_backup {
            has_any_backup = true;
        }
        let inspect_path = if has_backup { &bak_path } else { &abs_path };
        let Ok(header) = inspect_dds_file(inspect_path) else {
            continue;
        };
        let (skin_coverage_pct, mask_preview_data_url) =
            compute_quick_coverage_and_preview(game_type, target_kind, inspect_path, None);
        let recommended = if is_face {
            skin_coverage_pct >= 5.0
        } else {
            skin_coverage_pct >= 1.5
        };
        entries.push(GlossyTargetEntry {
            rel_path: diff_rel,
            target_kind,
            paired_diffuse_rel_path: None,
            width: header.width,
            height: header.height,
            skin_coverage_pct,
            has_backup,
            recommended,
            mask_preview_data_url,
        });
    }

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
        active_state,
        entries,
    })
}
