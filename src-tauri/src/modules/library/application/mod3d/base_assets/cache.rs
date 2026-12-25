use crate::shared::errors::AppError;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub(super) const BASE_ASSETS_CACHE_DIR_NAME: &str = "mod3d-base-assets";

#[derive(Debug, Clone, Copy, Serialize, Deserialize, specta::Type)]
pub struct BaseAssetsCacheStats {
    pub character_count: u32,
    pub file_count: u32,
    #[specta(type = f64)]
    pub total_bytes: u64,
}

fn collect_cache_dir_stats(dir: &Path, file_count: &mut u32, total_bytes: &mut u64) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            collect_cache_dir_stats(&entry.path(), file_count, total_bytes);
        } else if ft.is_file() {
            *file_count += 1;
            if let Ok(meta) = entry.metadata() {
                *total_bytes = total_bytes.saturating_add(meta.len());
            }
        }
    }
}

/// Returns total cached characters, files, and disk bytes under `<app_data_dir>/mod3d-base-assets`.
pub fn get_base_assets_cache_stats(app_data_dir: &Path) -> BaseAssetsCacheStats {
    let root = base_assets_cache_root(app_data_dir);
    if !root.is_dir() {
        return BaseAssetsCacheStats {
            character_count: 0,
            file_count: 0,
            total_bytes: 0,
        };
    }
    let mut character_count: u32 = 0;
    let mut file_count: u32 = 0;
    let mut total_bytes: u64 = 0;
    if let Ok(games) = std::fs::read_dir(&root) {
        for game_entry in games.flatten() {
            let Ok(ft) = game_entry.file_type() else {
                continue;
            };
            if ft.is_symlink() || !ft.is_dir() {
                continue;
            }
            let name = game_entry.file_name().to_string_lossy().to_string();
            if name == "_converted" {
                collect_cache_dir_stats(&game_entry.path(), &mut file_count, &mut total_bytes);
                continue;
            }
            if let Ok(chars) = std::fs::read_dir(game_entry.path()) {
                for char_entry in chars.flatten() {
                    if char_entry
                        .file_type()
                        .is_ok_and(|c| c.is_dir() && !c.is_symlink())
                    {
                        character_count += 1;
                    }
                }
            }
            collect_cache_dir_stats(&game_entry.path(), &mut file_count, &mut total_bytes);
        }
    }
    BaseAssetsCacheStats {
        character_count,
        file_count,
        total_bytes,
    }
}

/// Clears all cached/converted/imported base assets under `<app_data_dir>/mod3d-base-assets`.
pub fn clear_base_assets_cache(app_data_dir: &Path) -> Result<u32, AppError> {
    let root = base_assets_cache_root(app_data_dir);
    if !root.is_dir() {
        return Ok(0);
    }
    let stats = get_base_assets_cache_stats(app_data_dir);
    std::fs::remove_dir_all(&root)?;
    Ok(stats.file_count)
}

pub fn base_assets_cache_root(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join(BASE_ASSETS_CACHE_DIR_NAME)
}

/// Returns the user-configured local Base Assets directory when present on disk.
pub fn resolve_effective_base_assets_dir(configured_dir: Option<&Path>) -> Option<PathBuf> {
    configured_dir
        .filter(|dir| dir.is_dir())
        .map(Path::to_path_buf)
}

pub(super) fn sanitize_filename(name: &str) -> Option<String> {
    if name.is_empty() || name.contains("..") || name.contains('/') || name.contains('\\') {
        return None;
    }
    Some(name.to_string())
}
