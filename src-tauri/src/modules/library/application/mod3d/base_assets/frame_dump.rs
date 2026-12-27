use super::cache::{base_assets_cache_root, sanitize_filename};
use super::download::MAX_DOWNLOAD_TOTAL_BYTES;
use super::matching::{
    collect_face_hashes_from_mod, extract_character_token, game_slug, is_target_file_name,
};
use crate::modules::games::api::domain::models::GameType;
use crate::shared::errors::AppError;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_IMPORT_FILES: usize = 12;

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct FrameDumpImportResult {
    pub character_name: String,
    pub imported_files: u32,
    pub source_dir: String,
}

#[derive(Default)]
struct FrameDrawGroup {
    vb0: Option<(PathBuf, String, u64)>,
    ib: Option<(PathBuf, String, u64)>,
    ps_t0: Option<(PathBuf, String, u64)>,
}

fn parse_frame_analysis_filename(name: &str) -> Option<(String, &'static str, String)> {
    let lower = name.to_ascii_lowercase();
    let (draw_id, rest) = lower.split_once('-')?;
    if draw_id.is_empty() || !draw_id.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    if let Some(hash_part) = rest.strip_prefix("vb0=") {
        let hash = hash_part.strip_suffix(".txt")?;
        if hash.len() == 8 && hash.chars().all(|c| c.is_ascii_hexdigit()) {
            return Some((draw_id.to_string(), "vb0", hash.to_string()));
        }
    } else if let Some(hash_part) = rest.strip_prefix("ib=") {
        let hash = hash_part.strip_suffix(".txt")?;
        if hash.len() == 8 && hash.chars().all(|c| c.is_ascii_hexdigit()) {
            return Some((draw_id.to_string(), "ib", hash.to_string()));
        }
    } else if let Some(hash_part) = rest.strip_prefix("ps-t0=") {
        let hash = hash_part
            .strip_suffix(".dds")
            .or_else(|| hash_part.strip_suffix(".png"))?;
        if hash.len() == 8 && hash.chars().all(|c| c.is_ascii_hexdigit()) {
            return Some((draw_id.to_string(), "ps_t0", hash.to_string()));
        }
    }
    None
}

fn find_newest_frame_analysis_dir(search_roots: &[PathBuf]) -> Option<PathBuf> {
    let mut best: Option<(SystemTime, PathBuf)> = None;
    for root in search_roots {
        let Ok(entries) = std::fs::read_dir(root) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() || !ft.is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.to_ascii_lowercase().starts_with("frameanalysis-") {
                continue;
            }
            let modified = entry
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(UNIX_EPOCH);
            if best.as_ref().is_none_or(|(prev, _)| modified > *prev) {
                best = Some((modified, entry.path()));
            }
        }
    }
    best.map(|(_, path)| path)
}

/// Imports missing Face/Head mesh files from either a 3DMigoto `FrameAnalysis-*` dump
/// folder or a character asset folder into `<app_data_dir>/mod3d-base-assets/<game>/<char>/`.
pub fn import_face_from_frame_dump(
    app_data_dir: &Path,
    mods_root: Option<&Path>,
    game_exe: Option<&Path>,
    game_type: GameType,
    character_name: &str,
    explicit_dir: Option<&Path>,
    mod_folder_path: Option<&Path>,
) -> Result<FrameDumpImportResult, AppError> {
    let slug = game_slug(game_type).ok_or_else(|| {
        AppError::Validation("Face import is not supported for this game profile".to_string())
    })?;
    let clean_char: String = extract_character_token(character_name).unwrap_or_else(|| {
        character_name
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .collect()
    });
    if clean_char.len() < 2 {
        return Err(AppError::Validation(
            "Character name must contain at least 2 alphanumeric characters".to_string(),
        ));
    }

    let source_dir = if let Some(dir) = explicit_dir {
        let text = dir.to_string_lossy();
        let trimmed = text.trim();
        if trimmed.starts_with("\\\\") || trimmed.starts_with("//") {
            return Err(AppError::Validation(
                "Import folder cannot be a network UNC path".to_string(),
            ));
        }
        if !dir.is_absolute() || !dir.is_dir() {
            return Err(AppError::NotFound(format!(
                "Import folder not found: {}",
                dir.display()
            )));
        }
        dir.canonicalize()?
    } else {
        let mut search_roots = Vec::new();
        if let Some(root) = mods_root {
            if let Some(parent) = root.parent() {
                search_roots.push(parent.to_path_buf());
            }
        }
        if let Some(exe) = game_exe {
            if let Some(parent) = exe.parent() {
                search_roots.push(parent.to_path_buf());
            }
        }
        find_newest_frame_analysis_dir(&search_roots)
            .ok_or_else(|| {
                AppError::NotFound(
                    "No FrameAnalysis-* folder found automatically. Press F8 in-game or pick a folder manually."
                        .to_string(),
                )
            })?
            .canonicalize()?
    };

    let dest_dir = base_assets_cache_root(app_data_dir)
        .join(slug)
        .join(&clean_char);
    let mut candidates: Vec<(PathBuf, String, u64)> = Vec::new();
    let mut draw_groups: BTreeMap<String, FrameDrawGroup> = BTreeMap::new();
    let entries = std::fs::read_dir(&source_dir)?;
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() || !ft.is_file() {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let name = entry.file_name().to_string_lossy().to_string();
        let lower = name.to_ascii_lowercase();
        let is_supported_ext = lower.ends_with(".buf")
            || lower.ends_with(".vb")
            || lower.ends_with(".ib")
            || lower.ends_with(".txt")
            || lower.ends_with(".dds")
            || lower.ends_with(".png")
            || lower == "hash.json";
        if !is_supported_ext {
            continue;
        }
        if lower == "hash.json" || is_target_file_name(&lower, game_type) {
            if sanitize_filename(&name).is_some() {
                candidates.push((entry.path(), name, meta.len()));
            }
            continue;
        }
        if let Some((draw_id, kind, hash)) = parse_frame_analysis_filename(&name) {
            let group = draw_groups.entry(draw_id).or_default();
            match kind {
                "vb0" => group.vb0 = Some((entry.path(), hash, meta.len())),
                "ib" => group.ib = Some((entry.path(), hash, meta.len())),
                "ps_t0" => group.ps_t0 = Some((entry.path(), hash, meta.len())),
                _ => {}
            }
        }
    }

    if candidates.is_empty() && !draw_groups.is_empty() {
        let face_hashes = mod_folder_path
            .map(collect_face_hashes_from_mod)
            .unwrap_or_default();
        let chosen = if !face_hashes.is_empty() {
            draw_groups.values().find(|g| {
                g.vb0.is_some()
                    && g.ib.is_some()
                    && (g
                        .ps_t0
                        .as_ref()
                        .is_some_and(|(_, h, _)| face_hashes.contains(h))
                        || g.ib
                            .as_ref()
                            .is_some_and(|(_, h, _)| face_hashes.contains(h))
                        || g.vb0
                            .as_ref()
                            .is_some_and(|(_, h, _)| face_hashes.contains(h)))
            })
        } else {
            None
        }
        .or_else(|| {
            // Never pick an arbitrary UI quad or skybox draw call #1; only fall back if a draw
            // has plausible character face/head geometry and texture sizes.
            draw_groups
                .values()
                .filter(|g| {
                    let vb_ok = g
                        .vb0
                        .as_ref()
                        .is_some_and(|(_, _, sz)| (16_000..=6_000_000).contains(sz));
                    let ib_ok =
                        g.ib.as_ref()
                            .is_some_and(|(_, _, sz)| (1_500..=2_000_000).contains(sz));
                    let tex_ok = g.ps_t0.as_ref().is_some_and(|(_, _, sz)| *sz >= 8_192);
                    vb_ok && ib_ok && tex_ok
                })
                .min_by_key(|g| g.vb0.as_ref().map_or(u64::MAX, |(_, _, sz)| *sz))
        });

        if let Some(group) = chosen {
            if let Some((p, h, sz)) = &group.vb0 {
                candidates.push((p.clone(), format!("{clean_char}Face-vb0={h}.txt"), *sz));
            }
            if let Some((p, h, sz)) = &group.ib {
                candidates.push((p.clone(), format!("{clean_char}Face-ib={h}.txt"), *sz));
            }
            if let Some((p, _, sz)) = &group.ps_t0 {
                let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("dds");
                candidates.push((p.clone(), format!("{clean_char}FaceDiffuse.{ext}"), *sz));
            }
        }
    }

    if candidates.is_empty() {
        return Err(AppError::NotFound(format!(
            "No Face/Head mesh or texture files found in {}",
            source_dir.display()
        )));
    }

    std::fs::create_dir_all(&dest_dir)?;
    let mut total_bytes: u64 = 0;
    let mut imported_files: u32 = 0;
    for (src, name, size) in candidates.into_iter().take(MAX_IMPORT_FILES) {
        total_bytes = total_bytes.saturating_add(size);
        if total_bytes > MAX_DOWNLOAD_TOTAL_BYTES {
            return Err(AppError::Validation(
                "Face import exceeded 30 MB limit".to_string(),
            ));
        }
        let dest = dest_dir.join(&name);
        std::fs::copy(&src, &dest)?;
        imported_files += 1;
    }

    Ok(FrameDumpImportResult {
        character_name: clean_char,
        imported_files,
        source_dir: source_dir.to_string_lossy().to_string(),
    })
}
