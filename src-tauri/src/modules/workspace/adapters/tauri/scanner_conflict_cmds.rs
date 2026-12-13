//! Epic 5: Advanced Mod Management Commands
//!
//! Commands that require DB access for "Enable Only This" and conflict checks.
//! Separated from mod_cmds.rs to keep file sizes manageable.

use crate::modules::workspace::application::scanner::conflict::ConflictInfo;
use crate::shared::errors::AppError;
use std::path::PathBuf;

/// Detect shader/buffer hash conflicts across INI files.
///
/// # Covers: US-2.Z, TC-2.4-01
#[specta::specta]
#[tauri::command]
pub async fn detect_conflicts_cmd(ini_paths: Vec<String>) -> Result<Vec<ConflictInfo>, AppError> {
    let paths: Vec<(PathBuf, PathBuf)> = ini_paths
        .into_iter()
        .map(|p| {
            let pb = PathBuf::from(p);
            let root = pb
                .parent()
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|| pb.clone());
            (root, pb)
        })
        .collect();
    tokio::task::spawn_blocking(move || {
        crate::modules::workspace::application::scanner::conflict::detect_conflicts(&paths)
    })
    .await
    .map_err(|error| AppError::Io(error.to_string()))
}

/// Detect conflicts by scanning the entire mods folder for INI files.
///
/// More efficient for frontend usage as it avoids passing thousands of paths.
/// # Covers: US-2.Z
#[specta::specta]
#[tauri::command]
pub async fn detect_conflicts_in_folder_cmd(
    mods_path: String,
    config: tauri::State<'_, crate::modules::settings::application::config::ConfigService>,
) -> Result<Vec<ConflictInfo>, AppError> {
    let path = crate::platform::fs::guard::validate_dir_in_configured_roots(&config, &mods_path)?;
    let conflicts = tokio::task::spawn_blocking(move || {
        crate::modules::workspace::application::scanner::conflict::detect::detect_conflicts_in_folder_service(&path)
    })
    .await
    .map_err(|error| AppError::Io(error.to_string()))??;
    Ok(conflicts)
}

#[cfg(test)]
#[path = "tests/scanner_conflict_cmds_tests.rs"]
mod tests;
