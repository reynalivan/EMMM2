//! Rename a mod folder on disk. The command's trailing disk reconcile owns
//! the DB, stable-ID, runtime projection, and collection rewrite.

use super::naming::{
    find_existing_sibling_case_insensitive, rename_conflict_error, validate_folder_base_name,
};
use crate::modules::collections::api::domain::collection::CollectionReferenceImpact;
use crate::modules::settings::api::config::ConfigService;
use crate::modules::workspace::api::scanner::watcher::WatcherState;
use crate::platform::fs::guard::ValidatedPath;
use crate::shared::errors::AppError;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct RenameResult {
    pub old_path: String,
    pub new_path: String,
    pub new_name: String,
    pub collection_impact: CollectionReferenceImpact,
    pub sync_warning: Option<
        crate::modules::reconciliation::api::disk_reconcile::types::CommittedMutationSyncWarning,
    >,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[specta(optional)]
    pub history_id: Option<String>,
}

pub async fn rename_mod_folder_inner(
    state: &WatcherState,
    folder_path: String,
    new_name: String,
) -> Result<RenameResult, AppError> {
    let path = Path::new(&folder_path);
    if !path.exists() || !path.is_dir() {
        return Err(AppError::Io(format!(
            "Folder does not exist: {folder_path}"
        )));
    }

    validate_folder_base_name(&new_name)?;

    let parent = path
        .parent()
        .ok_or_else(|| AppError::Io("Cannot determine parent directory".to_string()))?;
    let old_folder_name = path
        .file_name()
        .ok_or_else(|| AppError::Io("Invalid folder name".to_string()))?
        .to_string_lossy()
        .to_string();

    let new_folder_name =
        if crate::modules::workspace::api::domain::normalizer::is_disabled_folder(&old_folder_name)
        {
            format!("{}{}", crate::DISABLED_PREFIX, new_name)
        } else {
            new_name.clone()
        };

    let new_path = parent.join(&new_folder_name);
    if let Some(existing_path) =
        find_existing_sibling_case_insensitive(parent, &new_folder_name, path)
    {
        let base_name = crate::modules::workspace::api::domain::normalizer::normalize_display_name(
            &old_folder_name,
        );
        return Err(rename_conflict_error(&new_path, &existing_path, &base_name));
    }

    // A real rename changes identity, so both sides need their own entry
    // during the rename; echo suppression is handled by `expect_rename_echoes`.
    let _guard = state.suppressor.suppress_paths([path, new_path.as_path()]);

    let source_proof = crate::platform::fs::file_utils::FilesystemIdentityProof::capture(path)?;
    let parent_proof = crate::platform::fs::file_utils::FilesystemIdentityProof::capture(parent)?;
    let mut budget = crate::platform::fs::retry::RetryBudget::default();
    budget
        .run(|| {
            let source = path.to_path_buf();
            let destination = new_path.clone();
            let source_proof = source_proof.clone();
            let parent_proof = parent_proof.clone();
            async move {
                tokio::task::spawn_blocking(move || {
                    source_proof
                        .validate(&source)
                        .map_err(|error| std::io::Error::other(error.to_string()))?;
                    parent_proof
                        .validate(source.parent().expect("parent checked above"))
                        .map_err(|error| std::io::Error::other(error.to_string()))?;
                    crate::platform::fs::rename::rename_no_replace(&source, &destination)
                })
                .await
                .map_err(crate::platform::fs::retry::blocking_error)?
            }
        })
        .await
        .map_err(|error| {
            crate::platform::fs::retry::map_file_error_with_identity(
                path,
                source_proof.identity(),
                "rename folder",
                error,
            )
        })?;

    update_info_json_name(&new_path, &new_name);

    log::info!("Renamed '{}' -> '{}'", old_folder_name, new_folder_name);

    Ok(RenameResult {
        old_path: folder_path,
        new_path: new_path.to_string_lossy().to_string(),
        new_name,
        collection_impact: CollectionReferenceImpact::default(),
        sync_warning: None,
        history_id: None,
    })
}

fn update_info_json_name(folder_path: &Path, new_name: &str) {
    use crate::modules::library::application::mods::info_json;
    if folder_path.join("info.json").exists() {
        let update = info_json::ModInfoUpdate {
            actual_name: Some(new_name.to_string()),
            ..Default::default()
        };
        if let Err(error) = info_json::update_info_json(folder_path, &update) {
            log::warn!(
                "Failed to update info.json actual_name in '{}': {error}",
                folder_path.display()
            );
        }
    }
}

pub(crate) fn validate_rename_path_length(
    parent: &Path,
    old_folder_name: &str,
    new_name: &str,
) -> Result<(), AppError> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::ffi::OsStrExt;
        let target_folder_name =
            if crate::modules::workspace::api::domain::normalizer::is_disabled_folder(
                old_folder_name,
            ) {
                format!("{}{}", crate::DISABLED_PREFIX, new_name)
            } else {
                new_name.to_string()
            };
        let new_abs_path = parent.join(&target_folder_name);
        let utf16_len = new_abs_path.as_os_str().encode_wide().count();
        if utf16_len >= 260 {
            return Err(AppError::Io(format!(
                "Windows path limit exceeded ({} UTF-16 code units). Please use a shorter name.",
                utf16_len
            )));
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = (parent, old_folder_name, new_name);
    Ok(())
}

pub async fn rename_mod_folder_inner_service(
    _config: &ConfigService,
    _pool: &sqlx::SqlitePool,
    state: &WatcherState,
    _op_guard: &crate::platform::fs::operation_lock::OpGuard,
    old_path: &ValidatedPath,
    new_name: String,
    _game_id: &str,
) -> Result<RenameResult, AppError> {
    let canonical_path = old_path;

    // AC-21.1.6: Windows path limit check (260 characters)
    let parent = canonical_path.parent().unwrap_or_else(|| Path::new(""));
    let old_folder_name = canonical_path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    validate_rename_path_length(parent, old_folder_name, &new_name)?;

    rename_mod_folder_inner(
        state,
        canonical_path.to_string_lossy().to_string(),
        new_name.clone(),
    )
    .await
}
