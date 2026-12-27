//! Non-destructive Multi-Variant Studio manager.
//!
//! Persists `.emmm_variants.json`, writes isolated DDS/Position buffers per variant under
//! `.emmm_variants/<id>/`, and generates a single cycle sidecar `.emmm_glossy_variant.ini`
//! (`$emmm_variant = 0..N`) without ever overwriting original mod files.

use super::processor::{apply_glossy_skin, invalidate_glossy_preview_caches, write_atomic};
use super::variant_ini::{
    sanitize_variant_hotkey_with_default, write_multi_variant_sidecar_ini, GLOSSY_VARIANT_DIR,
    GLOSSY_VARIANT_INI,
};
use super::{FaceSyncContext, GlossySkinParams, GLOSSY_META_FILENAME};
use crate::modules::games::api::domain::models::GameType;
use crate::modules::library::application::body_shape::{
    apply_body_shape, BodyShapeParams, BODY_SHAPE_META_FILENAME, BODY_SHAPE_VARIANT_DIR,
    BODY_SHAPE_VARIANT_INI,
};
use crate::shared::errors::AppError;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

pub const VARIANTS_META_FILENAME: &str = ".emmm_variants.json";
pub const VARIANTS_DIR: &str = ".emmm_variants";
pub const DEFAULT_CYCLE_KEY: &str = "ctrl alt v";
pub const DEFAULT_CYCLE_BACK: &str = "ctrl alt shift v";

fn default_cycle_key() -> String {
    DEFAULT_CYCLE_KEY.to_string()
}

fn default_cycle_back() -> String {
    DEFAULT_CYCLE_BACK.to_string()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct StudioVariantEntry {
    pub id: String,
    pub name: String,
    pub glossy_params: GlossySkinParams,
    #[serde(default)]
    pub body_params: Option<BodyShapeParams>,
    #[serde(default)]
    pub target_paths: Vec<String>,
    #[serde(default)]
    pub body_paths: Vec<String>,
    /// Map of original mod relative path -> filename stored in `.emmm_variants/<id>/`.
    #[serde(default)]
    pub styled_files: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct StudioVariantsManifest {
    #[serde(default = "default_cycle_key")]
    pub cycle_key: String,
    #[serde(default = "default_cycle_back")]
    pub cycle_back: String,
    #[serde(default)]
    pub variants: Vec<StudioVariantEntry>,
}

impl Default for StudioVariantsManifest {
    fn default() -> Self {
        Self {
            cycle_key: default_cycle_key(),
            cycle_back: default_cycle_back(),
            variants: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct StudioVariantUpsertInput {
    pub id: Option<String>,
    pub name: String,
    pub glossy_params: GlossySkinParams,
    pub body_params: Option<BodyShapeParams>,
    pub target_paths: Vec<String>,
    pub body_paths: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct StudioVariantOpResult {
    pub manifest: StudioVariantsManifest,
    pub warning: Option<String>,
}

fn sanitize_variant_id(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(36)
        .collect();
    if cleaned.is_empty() {
        format!("var_{}", uuid::Uuid::new_v4().simple())
    } else {
        cleaned
    }
}

fn save_manifest(mod_root: &Path, manifest: &StudioVariantsManifest) -> Result<(), AppError> {
    let bytes = serde_json::to_vec_pretty(manifest).map_err(|e| AppError::Io(e.to_string()))?;
    write_atomic(&mod_root.join(VARIANTS_META_FILENAME), &bytes)
}

pub fn list_variants(mod_root: &Path) -> StudioVariantsManifest {
    let path = mod_root.join(VARIANTS_META_FILENAME);
    let Ok(bytes) = fs::read(&path) else {
        return StudioVariantsManifest::default();
    };
    serde_json::from_slice(&bytes).unwrap_or_default()
}

fn regenerate_multi_ini(
    mod_root: &Path,
    manifest: &StudioVariantsManifest,
) -> Result<Option<String>, AppError> {
    let pairs: Vec<(String, BTreeMap<String, String>)> = manifest
        .variants
        .iter()
        .map(|v| (v.id.clone(), v.styled_files.clone()))
        .collect();
    write_multi_variant_sidecar_ini(
        mod_root,
        VARIANTS_DIR,
        &manifest.cycle_key,
        &manifest.cycle_back,
        &pairs,
    )
}

fn move_dir_files_into(src_dir: &Path, dst_dir: &Path) -> Result<Vec<String>, AppError> {
    let mut moved = Vec::new();
    if !src_dir.is_dir() {
        return Ok(moved);
    }
    fs::create_dir_all(dst_dir).map_err(|e| AppError::Io(e.to_string()))?;
    for entry in fs::read_dir(src_dir).map_err(|e| AppError::Io(e.to_string()))? {
        let entry = entry.map_err(|e| AppError::Io(e.to_string()))?;
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let Some(fname) = p.file_name().and_then(|n| n.to_str()).map(String::from) else {
            continue;
        };
        let target = dst_dir.join(&fname);
        if target.exists() {
            let _ = fs::remove_file(&target);
        }
        fs::rename(&p, &target)
            .or_else(|_| fs::copy(&p, &target).map(|_| ()))
            .map_err(|e| AppError::Io(e.to_string()))?;
        moved.push(fname);
    }
    let _ = fs::remove_dir_all(src_dir);
    Ok(moved)
}

/// Parses exact `(orig_rel_unix, var_basename)` pairs from a single-mode staging sidecar INI
/// (`[Resource<prefix>Orig_N]` / `[Resource<prefix>Var_N]`, case-insensitive) so paths with
/// spaces or special characters map losslessly without string heuristics.
fn parse_stage_variant_ini_pairs(ini_path: &Path, resource_prefix: &str) -> Vec<(String, String)> {
    let Ok(text) = fs::read_to_string(ini_path) else {
        return Vec::new();
    };
    let prefix_lower = resource_prefix.to_ascii_lowercase();
    let orig_prefix = format!("resource{prefix_lower}orig_");
    let var_prefix = format!("resource{prefix_lower}var_");
    let mut origs: BTreeMap<usize, String> = BTreeMap::new();
    let mut vars: BTreeMap<usize, String> = BTreeMap::new();
    let mut section: Option<(bool, usize)> = None;
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if let Some(inner) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            let lower = inner.trim().to_ascii_lowercase();
            if let Some(idx) = lower
                .strip_prefix(&orig_prefix)
                .and_then(|s| s.parse::<usize>().ok())
            {
                section = Some((true, idx));
            } else if let Some(idx) = lower
                .strip_prefix(&var_prefix)
                .and_then(|s| s.parse::<usize>().ok())
            {
                section = Some((false, idx));
            } else {
                section = None;
            }
            continue;
        }
        let Some((is_orig, idx)) = section else {
            continue;
        };
        if let Some((k, v)) = line.split_once('=') {
            if k.trim().eq_ignore_ascii_case("filename") {
                let val = v.trim().replace('\\', "/");
                if is_orig {
                    origs.insert(idx, val);
                } else if let Some(fname) = val.rsplit('/').next() {
                    vars.insert(idx, fname.to_string());
                }
            }
        }
    }
    origs
        .into_iter()
        .filter_map(|(idx, orig_rel)| vars.get(&idx).map(|vf| (orig_rel, vf.clone())))
        .collect()
}

struct TmpDirGuard {
    path: PathBuf,
    armed: bool,
}

impl TmpDirGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, armed: true }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for TmpDirGuard {
    fn drop(&mut self) {
        if self.armed && self.path.exists() {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}

/// Creates or updates a saved variant in `.emmm_variants/<id>/` without touching original mod files.
pub fn upsert_variant(
    mod_root: &Path,
    game_type: GameType,
    input: StudioVariantUpsertInput,
    face_ctx: &FaceSyncContext,
) -> Result<StudioVariantOpResult, AppError> {
    let trimmed_name = input.name.trim();
    if trimmed_name.is_empty() {
        return Err(AppError::Validation("Variant name cannot be empty.".into()));
    }
    let id = match input.id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(existing) => sanitize_variant_id(existing),
        None => format!("v_{}", &uuid::Uuid::new_v4().simple().to_string()[..8]),
    };

    let mut manifest = list_variants(mod_root);
    let variants_root = mod_root.join(VARIANTS_DIR);
    let var_dir = variants_root.join(&id);
    // Fast-path: renaming an existing variant without changing params/targets skips re-encoding.
    if let Some(existing) = manifest.variants.iter_mut().find(|v| v.id == id) {
        if existing.glossy_params == input.glossy_params
            && existing.body_params == input.body_params
            && existing.target_paths == input.target_paths
            && existing.body_paths == input.body_paths
            && var_dir.is_dir()
        {
            existing.name = trimmed_name.to_string();
            save_manifest(mod_root, &manifest)?;
            return Ok(StudioVariantOpResult {
                manifest,
                warning: None,
            });
        }
    }

    fs::create_dir_all(&variants_root).map_err(|e| AppError::Io(e.to_string()))?;
    let tmp_dir = variants_root.join(format!(".tmp_{id}_{}", uuid::Uuid::new_v4().simple()));
    fs::create_dir_all(&tmp_dir).map_err(|e| AppError::Io(e.to_string()))?;
    let mut tmp_guard = TmpDirGuard::new(tmp_dir.clone());

    // Preserve active single-mode metadata files if present so variant generation never clobbers them.
    struct VariantMetadataGuard<'a> {
        mod_root: &'a Path,
        saved_glossy_meta: Option<Vec<u8>>,
        saved_body_meta: Option<Vec<u8>>,
        saved_single_ini: Option<Vec<u8>>,
        armed: bool,
    }

    impl VariantMetadataGuard<'_> {
        fn restore_metadata(&self) {
            match &self.saved_glossy_meta {
                Some(bytes) => {
                    let _ = write_atomic(&self.mod_root.join(GLOSSY_META_FILENAME), bytes);
                }
                None => {
                    let _ = fs::remove_file(self.mod_root.join(GLOSSY_META_FILENAME));
                }
            }
            match &self.saved_body_meta {
                Some(bytes) => {
                    let _ = write_atomic(&self.mod_root.join(BODY_SHAPE_META_FILENAME), bytes);
                }
                None => {
                    let _ = fs::remove_file(self.mod_root.join(BODY_SHAPE_META_FILENAME));
                }
            }
            match &self.saved_single_ini {
                Some(bytes) => {
                    let _ = write_atomic(&self.mod_root.join(GLOSSY_VARIANT_INI), bytes);
                }
                None => {
                    let _ = fs::remove_file(self.mod_root.join(GLOSSY_VARIANT_INI));
                }
            }
        }

        fn cleanup_staging_artifacts(&self) {
            let _ = fs::remove_dir_all(self.mod_root.join(GLOSSY_VARIANT_DIR));
            let _ = fs::remove_dir_all(self.mod_root.join(BODY_SHAPE_VARIANT_DIR));
            let _ = fs::remove_file(self.mod_root.join(BODY_SHAPE_VARIANT_INI));
        }

        fn restore_and_disarm(mut self) {
            self.restore_metadata();
            self.cleanup_staging_artifacts();
            self.armed = false;
        }
    }

    impl Drop for VariantMetadataGuard<'_> {
        fn drop(&mut self) {
            if self.armed {
                self.restore_metadata();
                self.cleanup_staging_artifacts();
            }
        }
    }

    let meta_guard = VariantMetadataGuard {
        mod_root,
        saved_glossy_meta: fs::read(mod_root.join(GLOSSY_META_FILENAME)).ok(),
        saved_body_meta: fs::read(mod_root.join(BODY_SHAPE_META_FILENAME)).ok(),
        saved_single_ini: fs::read(mod_root.join(GLOSSY_VARIANT_INI)).ok(),
        armed: true,
    };
    let mut styled_files: BTreeMap<String, String> = BTreeMap::new();

    if !input.target_paths.is_empty() {
        let mut g_params = input.glossy_params.clone();
        g_params.variant_mode = true;
        g_params.variant_hotkey = Some(manifest.cycle_key.clone());
        let g_res = apply_glossy_skin(
            mod_root,
            game_type,
            &input.target_paths,
            &g_params,
            face_ctx,
        )?;
        if g_res.failed > 0 {
            let msg = if g_res.errors.is_empty() {
                format!(
                    "Skin & Material variant stage failed ({} target(s))",
                    g_res.failed
                )
            } else {
                g_res.errors.join("; ")
            };
            return Err(AppError::Io(msg));
        }
        let stage_ini_pairs =
            parse_stage_variant_ini_pairs(&mod_root.join(GLOSSY_VARIANT_INI), "emmm_gloss");
        let stage_dir = mod_root.join(GLOSSY_VARIANT_DIR);
        let moved = move_dir_files_into(&stage_dir, &tmp_dir)?;
        for (orig_rel, var_fname) in stage_ini_pairs {
            if moved.contains(&var_fname) {
                styled_files.insert(orig_rel, var_fname);
            }
        }
        for orig_rel in &input.target_paths {
            let expected = super::variant_ini::variant_dds_filename(orig_rel);
            if moved.contains(&expected) {
                styled_files.entry(orig_rel.clone()).or_insert(expected);
            }
        }
        // Fallback for any paired diffuse/normal/face emitted outside the INI scan.
        for fname in &moved {
            if !styled_files.values().any(|v| v == fname) {
                let guessed_orig = fname.replace("__", "/");
                if mod_root.join(&guessed_orig).is_file() {
                    styled_files.insert(guessed_orig, fname.clone());
                }
            }
        }
    }

    if let Some(ref b_params_raw) = input.body_params {
        if !b_params_raw.is_neutral() && !input.body_paths.is_empty() {
            let mut b_params = b_params_raw.clone();
            b_params.variant_mode = true;
            b_params.variant_hotkey = Some(manifest.cycle_key.clone());
            let b_res = apply_body_shape(mod_root, game_type, &input.body_paths, &b_params)?;
            if b_res.failed > 0 {
                let msg = if b_res.errors.is_empty() {
                    format!(
                        "Body Shape variant stage failed ({} buffer(s))",
                        b_res.failed
                    )
                } else {
                    b_res.errors.join("; ")
                };
                return Err(AppError::Io(msg));
            }
            let b_ini_path = mod_root.join(BODY_SHAPE_VARIANT_INI);
            let b_ini_pairs = parse_stage_variant_ini_pairs(&b_ini_path, "emmm_bodyshape");
            let b_stage = mod_root.join(BODY_SHAPE_VARIANT_DIR);
            let moved_b = move_dir_files_into(&b_stage, &tmp_dir)?;
            let _ = fs::remove_file(&b_ini_path);
            for (orig_rel, var_fname) in b_ini_pairs {
                if moved_b.contains(&var_fname) {
                    styled_files.insert(orig_rel, var_fname);
                }
            }
            for orig_rel in &input.body_paths {
                let expected = super::variant_ini::variant_asset_filename(orig_rel, "buf");
                if moved_b.contains(&expected) {
                    styled_files.entry(orig_rel.clone()).or_insert(expected);
                }
            }
            // Fallback for any paired Blend.buf emitted by chest jiggle outside INI scan.
            for fname in &moved_b {
                if !styled_files.values().any(|v| v == fname) {
                    let guessed_orig = fname.replace("__", "/");
                    if mod_root.join(&guessed_orig).is_file() {
                        styled_files.insert(guessed_orig, fname.clone());
                    }
                }
            }
        }
    }

    // Restore prior single-mode metadata files and remove any leftover staging artifacts.
    meta_guard.restore_and_disarm();

    // Atomically swap staged `tmp_dir` into `var_dir` so prior saved variants are never lost on failure.
    let old_dir = if var_dir.exists() {
        let backup = variants_root.join(format!(".old_{id}_{}", uuid::Uuid::new_v4().simple()));
        fs::rename(&var_dir, &backup).map_err(|e| {
            AppError::Io(format!(
                "Failed to preserve existing variant directory: {e}"
            ))
        })?;
        Some(backup)
    } else {
        None
    };

    if let Err(e) = fs::rename(&tmp_dir, &var_dir) {
        if let Some(ref backup) = old_dir {
            let _ = fs::rename(backup, &var_dir);
        }
        return Err(AppError::Io(format!(
            "Failed to commit variant directory: {e}"
        )));
    }
    tmp_guard.disarm();

    let entry = StudioVariantEntry {
        id: id.clone(),
        name: trimmed_name.to_string(),
        glossy_params: input.glossy_params,
        body_params: input.body_params,
        target_paths: input.target_paths,
        body_paths: input.body_paths,
        styled_files,
    };

    if let Some(existing) = manifest.variants.iter_mut().find(|v| v.id == id) {
        *existing = entry;
    } else {
        manifest.variants.push(entry);
    }

    if let Err(e) = save_manifest(mod_root, &manifest) {
        let _ = fs::remove_dir_all(&var_dir);
        if let Some(ref backup) = old_dir {
            let _ = fs::rename(backup, &var_dir);
        }
        return Err(e);
    }
    if let Some(backup) = old_dir {
        let _ = fs::remove_dir_all(backup);
    }
    let warning = regenerate_multi_ini(mod_root, &manifest)?;
    invalidate_glossy_preview_caches(Some(mod_root));
    crate::modules::library::application::mod_profile::invalidate_mod_caches(Some(mod_root));
    Ok(StudioVariantOpResult { manifest, warning })
}

pub fn delete_variant(mod_root: &Path, id: &str) -> Result<StudioVariantOpResult, AppError> {
    let clean_id = sanitize_variant_id(id);
    let mut manifest = list_variants(mod_root);
    manifest.variants.retain(|v| v.id != clean_id);
    let var_dir = mod_root.join(VARIANTS_DIR).join(&clean_id);
    if var_dir.is_dir() {
        let _ = fs::remove_dir_all(&var_dir);
    }
    if manifest.variants.is_empty() {
        let _ = fs::remove_dir_all(mod_root.join(VARIANTS_DIR));
        let _ = fs::remove_file(mod_root.join(VARIANTS_META_FILENAME));
    } else {
        save_manifest(mod_root, &manifest)?;
    }
    let warning = regenerate_multi_ini(mod_root, &manifest)?;
    invalidate_glossy_preview_caches(Some(mod_root));
    crate::modules::library::application::mod_profile::invalidate_mod_caches(Some(mod_root));
    Ok(StudioVariantOpResult { manifest, warning })
}

pub fn set_variant_hotkeys(
    mod_root: &Path,
    cycle_key: &str,
    cycle_back: &str,
) -> Result<StudioVariantOpResult, AppError> {
    let mut manifest = list_variants(mod_root);
    manifest.cycle_key = sanitize_variant_hotkey_with_default(Some(cycle_key), DEFAULT_CYCLE_KEY);
    manifest.cycle_back =
        sanitize_variant_hotkey_with_default(Some(cycle_back), DEFAULT_CYCLE_BACK);
    save_manifest(mod_root, &manifest)?;
    let warning = regenerate_multi_ini(mod_root, &manifest)?;
    crate::modules::library::application::mod_profile::invalidate_mod_caches(Some(mod_root));
    Ok(StudioVariantOpResult { manifest, warning })
}
