//! Read-only Space Explorer aggregating disk usage by category and per-mod size.

use std::collections::HashMap;
use std::path::Path;

use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use walkdir::WalkDir;

use crate::modules::duplicates::application::cold_storage::archive::COLD_DIR_NAME;
use crate::modules::workspace::api::domain::normalizer::is_disabled_folder;
use crate::modules::workspace::api::scanner::core::walker;
use crate::shared::errors::AppError;
use crate::shared::path_key::exact_location_key_for_path;

#[derive(Debug, Clone, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct StorageCategoryBreakdownDto {
    #[specta(type = f64)]
    pub dds_bytes: u64,
    #[specta(type = f64)]
    pub buf_bytes: u64,
    #[specta(type = f64)]
    pub preview_bytes: u64,
    #[specta(type = f64)]
    pub backup_junk_bytes: u64,
    #[specta(type = f64)]
    pub archive_bytes: u64,
    #[specta(type = f64)]
    pub other_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ModSpaceEntryDto {
    pub mod_id: Option<String>,
    pub mod_name: String,
    pub folder_path: String,
    pub relative_path: String,
    pub is_enabled: bool,
    pub is_safe: bool,
    #[specta(type = f64)]
    pub total_bytes: u64,
    #[specta(type = f64)]
    pub dds_bytes: u64,
    #[specta(type = f64)]
    pub buf_bytes: u64,
    #[specta(type = f64)]
    pub junk_bytes: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SpaceExplorerReportDto {
    #[specta(type = f64)]
    pub total_bytes: u64,
    pub hidden_unsafe_count: u32,
    pub categories: StorageCategoryBreakdownDto,
    pub mods: Vec<ModSpaceEntryDto>,
}

fn is_preview_image(name_lower: &str) -> bool {
    let is_img = name_lower.ends_with(".png")
        || name_lower.ends_with(".jpg")
        || name_lower.ends_with(".jpeg")
        || name_lower.ends_with(".webp")
        || name_lower.ends_with(".gif");
    if !is_img {
        return false;
    }
    name_lower.starts_with("preview")
        || name_lower.starts_with("minitile")
        || name_lower.starts_with("catprev")
        || name_lower.starts_with("catmini")
}

fn is_backup_or_junk(name_lower: &str) -> bool {
    name_lower.ends_with(".bak")
        || name_lower.ends_with(".tmp")
        || name_lower.ends_with(".part")
        || name_lower.ends_with(".zip")
        || name_lower.ends_with(".rar")
        || name_lower.ends_with(".7z")
}

fn accumulate_file(
    name_lower: &str,
    size: u64,
    categories: &mut StorageCategoryBreakdownDto,
    mod_entry: Option<&mut ModSpaceEntryDto>,
) {
    if name_lower.ends_with(".dds") {
        categories.dds_bytes = categories.dds_bytes.saturating_add(size);
        if let Some(m) = mod_entry {
            m.dds_bytes = m.dds_bytes.saturating_add(size);
        }
        return;
    }
    if name_lower.ends_with(".buf") {
        categories.buf_bytes = categories.buf_bytes.saturating_add(size);
        if let Some(m) = mod_entry {
            m.buf_bytes = m.buf_bytes.saturating_add(size);
        }
        return;
    }
    if is_preview_image(name_lower) {
        categories.preview_bytes = categories.preview_bytes.saturating_add(size);
        return;
    }
    if is_backup_or_junk(name_lower) {
        categories.backup_junk_bytes = categories.backup_junk_bytes.saturating_add(size);
        if let Some(m) = mod_entry {
            m.junk_bytes = m.junk_bytes.saturating_add(size);
        }
        return;
    }
    if name_lower.ends_with(".emcs") {
        categories.archive_bytes = categories.archive_bytes.saturating_add(size);
        return;
    }
    categories.other_bytes = categories.other_bytes.saturating_add(size);
}

pub fn scan_space_explorer_blocking(
    mods_root: &Path,
    path_to_mod: &HashMap<String, (String, bool)>,
    safe_mode_active: bool,
) -> Result<SpaceExplorerReportDto, AppError> {
    let canonical_root = mods_root
        .canonicalize()
        .map_err(|e| AppError::NotFound(format!("Mods root unavailable: {e}")))?;
    let candidates = walker::scan_mod_folders(&canonical_root)?;
    let mut categories = StorageCategoryBreakdownDto::default();
    let mut mods = Vec::new();
    let mut hidden_unsafe_count = 0_u32;

    // Count cold storage archives separately.
    let cold_dir = canonical_root.join(COLD_DIR_NAME);
    if cold_dir.is_dir() {
        for entry in WalkDir::new(&cold_dir)
            .follow_links(false)
            .into_iter()
            .filter_map(Result::ok)
        {
            if entry.file_type().is_file() {
                let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                categories.archive_bytes = categories.archive_bytes.saturating_add(size);
            }
        }
    }

    let scan_results: Vec<(Option<ModSpaceEntryDto>, StorageCategoryBreakdownDto, bool)> =
        candidates
            .into_par_iter()
            .map(|candidate| {
                let key = exact_location_key_for_path(&candidate.path);
                let (mod_id, is_safe) = path_to_mod
                    .get(&key)
                    .map(|(id, safe)| (Some(id.clone()), *safe))
                    .unwrap_or((None, true));
                if safe_mode_active && !is_safe {
                    return (None, StorageCategoryBreakdownDto::default(), true);
                }
                let dir_name = candidate
                    .path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or_default();
                let relative_path = candidate
                    .path
                    .strip_prefix(&canonical_root)
                    .unwrap_or(&candidate.path)
                    .to_string_lossy()
                    .replace('\\', "/");

                let mut local_categories = StorageCategoryBreakdownDto::default();
                let mut mod_dto = ModSpaceEntryDto {
                    mod_id,
                    mod_name: candidate.display_name,
                    folder_path: candidate.path.to_string_lossy().into_owned(),
                    relative_path,
                    is_enabled: !is_disabled_folder(dir_name),
                    is_safe,
                    total_bytes: 0,
                    dds_bytes: 0,
                    buf_bytes: 0,
                    junk_bytes: 0,
                };

                for entry in WalkDir::new(&candidate.path)
                    .follow_links(false)
                    .into_iter()
                    .filter_map(Result::ok)
                {
                    if !entry.file_type().is_file() {
                        continue;
                    }
                    let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                    mod_dto.total_bytes = mod_dto.total_bytes.saturating_add(size);
                    let name_lower = entry.file_name().to_string_lossy().to_ascii_lowercase();
                    accumulate_file(&name_lower, size, &mut local_categories, Some(&mut mod_dto));
                }

                (Some(mod_dto), local_categories, false)
            })
            .collect();

    for (maybe_mod, local_categories, skipped_unsafe) in scan_results {
        if skipped_unsafe {
            hidden_unsafe_count = hidden_unsafe_count.saturating_add(1);
            continue;
        }
        categories.dds_bytes = categories
            .dds_bytes
            .saturating_add(local_categories.dds_bytes);
        categories.buf_bytes = categories
            .buf_bytes
            .saturating_add(local_categories.buf_bytes);
        categories.preview_bytes = categories
            .preview_bytes
            .saturating_add(local_categories.preview_bytes);
        categories.backup_junk_bytes = categories
            .backup_junk_bytes
            .saturating_add(local_categories.backup_junk_bytes);
        categories.archive_bytes = categories
            .archive_bytes
            .saturating_add(local_categories.archive_bytes);
        categories.other_bytes = categories
            .other_bytes
            .saturating_add(local_categories.other_bytes);
        if let Some(mod_dto) = maybe_mod {
            mods.push(mod_dto);
        }
    }

    mods.sort_by(|a, b| {
        b.total_bytes
            .cmp(&a.total_bytes)
            .then_with(|| a.mod_name.cmp(&b.mod_name))
    });

    let total_bytes = categories
        .dds_bytes
        .saturating_add(categories.buf_bytes)
        .saturating_add(categories.preview_bytes)
        .saturating_add(categories.backup_junk_bytes)
        .saturating_add(categories.archive_bytes)
        .saturating_add(categories.other_bytes);

    Ok(SpaceExplorerReportDto {
        total_bytes,
        hidden_unsafe_count,
        categories,
        mods,
    })
}

pub async fn get_space_explorer(
    db: &SqlitePool,
    mods_root: &Path,
    game_id: &str,
    safe_mode_active: bool,
) -> Result<SpaceExplorerReportDto, AppError> {
    let path_to_mod =
        crate::modules::duplicates::application::load_mod_path_map(db, mods_root, game_id).await?;
    let root = mods_root.to_path_buf();
    tokio::task::spawn_blocking(move || {
        scan_space_explorer_blocking(&root, &path_to_mod, safe_mode_active)
    })
    .await
    .map_err(|err| AppError::Io(format!("Space explorer scan failed: {err}")))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn aggregates_categories_and_sorts_mods_largest_first() {
        let dir = tempfile::tempdir().unwrap();
        let big = dir.path().join("BigMod");
        let small = dir.path().join("DISABLED SmallMod");
        fs::create_dir_all(&big).unwrap();
        fs::create_dir_all(&small).unwrap();
        fs::write(big.join("mod.ini"), "[TextureOverride]\n").unwrap();
        fs::write(big.join("body.dds"), vec![1_u8; 4096]).unwrap();
        fs::write(big.join("body.dds.bak"), vec![2_u8; 1024]).unwrap();
        fs::write(small.join("mod.ini"), "[TextureOverride]\n").unwrap();
        fs::write(small.join("vb.buf"), vec![3_u8; 512]).unwrap();
        fs::write(small.join("preview.png"), vec![4_u8; 256]).unwrap();

        let report = scan_space_explorer_blocking(dir.path(), &HashMap::new(), false).unwrap();
        assert_eq!(report.mods.len(), 2);
        assert_eq!(report.mods[0].mod_name, "BigMod");
        assert!(report.mods[0].is_enabled);
        assert_eq!(report.mods[1].mod_name, "SmallMod");
        assert!(!report.mods[1].is_enabled);
        assert_eq!(report.categories.dds_bytes, 4096);
        assert_eq!(report.categories.backup_junk_bytes, 1024);
        assert_eq!(report.categories.buf_bytes, 512);
        assert_eq!(report.categories.preview_bytes, 256);
    }
}
