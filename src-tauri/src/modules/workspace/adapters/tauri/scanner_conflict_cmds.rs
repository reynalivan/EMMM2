//! Epic 5: Advanced Mod Management Commands
//!
//! Commands that require DB access for "Enable Only This" and conflict checks.
//! Separated from mod_cmds.rs to keep file sizes manageable.

use crate::modules::workspace::application::scanner::conflict::ConflictInfo;
use crate::shared::errors::AppError;
use std::path::PathBuf;

const MAX_CONFLICT_INI_PATHS: usize = 5_000;

fn validate_conflict_ini_path(
    config: &crate::modules::settings::application::config::ConfigService,
    raw_path: &str,
) -> Result<(PathBuf, PathBuf), AppError> {
    use std::path::{Component, Prefix};

    let pb = PathBuf::from(raw_path);
    if pb.components().any(|component| {
        matches!(
            component,
            Component::Prefix(prefix)
                if matches!(
                    prefix.kind(),
                    Prefix::UNC(..) | Prefix::VerbatimUNC(..) | Prefix::DeviceNS(..)
                )
        )
    }) {
        return Err(AppError::Validation(
            "Network and device paths are not permitted".into(),
        ));
    }
    let is_ini = pb
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("ini"));
    if !is_ini {
        return Err(AppError::Validation(format!(
            "Conflict detection only supports .ini files: {raw_path}"
        )));
    }
    let parent = pb.parent().ok_or_else(|| {
        AppError::Validation(format!("Invalid .ini path without parent: {raw_path}"))
    })?;
    let parent_str = parent.to_string_lossy();
    let validated_root =
        crate::platform::fs::guard::validate_dir_in_configured_roots(config, &parent_str)?;
    let canonical_ini = pb.canonicalize()?;
    if !canonical_ini.starts_with(validated_root.as_ref()) {
        return Err(AppError::Validation(format!(
            "Path escapes configured mod root: {raw_path}"
        )));
    }
    Ok((validated_root.to_path_buf(), canonical_ini))
}

/// Detect shader/buffer hash conflicts across INI files.
///
/// # Covers: US-2.Z, TC-2.4-01
#[specta::specta]
#[tauri::command]
pub async fn detect_conflicts_cmd(
    ini_paths: Vec<String>,
    config: tauri::State<'_, crate::modules::settings::application::config::ConfigService>,
) -> Result<Vec<ConflictInfo>, AppError> {
    if ini_paths.len() > MAX_CONFLICT_INI_PATHS {
        return Err(AppError::Validation(format!(
            "Too many .ini paths for direct conflict scan (max {MAX_CONFLICT_INI_PATHS})"
        )));
    }
    let paths: Vec<(PathBuf, PathBuf)> = ini_paths
        .iter()
        .map(|p| validate_conflict_ini_path(&config, p))
        .collect::<Result<Vec<_>, _>>()?;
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
