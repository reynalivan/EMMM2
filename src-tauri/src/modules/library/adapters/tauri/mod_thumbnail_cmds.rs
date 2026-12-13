use crate::modules::library::application::mods::metadata;
use crate::modules::mutation::coordinator::MutationCoordinator;
use crate::modules::settings::application::config::ConfigService;
use crate::modules::workspace::application::scanner::watcher::WatcherState;
use crate::platform::fs::guard::{validate_path, ModFolderIdentityProof};
use crate::shared::errors::AppError;

#[specta::specta]
#[tauri::command]
#[allow(clippy::too_many_arguments)] // Tauri boundary: injected states plus the thumbnail payload.
pub async fn update_mod_thumbnail(
    app: tauri::AppHandle,
    config: tauri::State<'_, ConfigService>,
    watcher: tauri::State<'_, WatcherState>,
    op_lock: tauri::State<'_, MutationCoordinator>,
    game_id: String,
    folder_path: String,
    source_path: String,
) -> Result<String, AppError> {
    let folder = validate_path(&config, &game_id, &folder_path)?;
    let folder_proof = ModFolderIdentityProof::capture(&config, &folder)?;
    crate::modules::reconciliation::application::disk_reconcile::emit::ensure_initial_recovery_allows_mutation(
        &app,
        &game_id,
    )?;
    let lock = op_lock
        .acquire_exempt(crate::modules::mutation::coordinator::MutationExemption::Thumbnail)
        .await?;
    crate::modules::reconciliation::application::disk_reconcile::emit::ensure_initial_recovery_allows_mutation(&app, &game_id)?;
    folder_proof.validate(&config)?;
    let guard = watcher.suppressor.suppress_paths([folder.as_ref()]);
    let abs_path =
        tokio::task::spawn_blocking(move || metadata::update_mod_thumbnail(&folder, &source_path))
            .await
            .map_err(|error| AppError::Io(error.to_string()))??;
    drop(lock);
    drop(guard);

    // Return the absolute path directly
    Ok(abs_path)
}

#[specta::specta]
#[tauri::command]
#[allow(clippy::too_many_arguments)] // Tauri boundary: injected states plus the thumbnail payload.
pub async fn paste_thumbnail(
    app: tauri::AppHandle,
    config: tauri::State<'_, ConfigService>,
    watcher: tauri::State<'_, WatcherState>,
    op_lock: tauri::State<'_, MutationCoordinator>,
    game_id: String,
    folder_path: String,
    image_data: Vec<u8>,
) -> Result<String, AppError> {
    let folder = validate_path(&config, &game_id, &folder_path)?;
    let folder_proof = ModFolderIdentityProof::capture(&config, &folder)?;
    crate::modules::reconciliation::application::disk_reconcile::emit::ensure_initial_recovery_allows_mutation(
        &app,
        &game_id,
    )?;
    let lock = op_lock
        .acquire_exempt(crate::modules::mutation::coordinator::MutationExemption::Thumbnail)
        .await?;
    crate::modules::reconciliation::application::disk_reconcile::emit::ensure_initial_recovery_allows_mutation(&app, &game_id)?;
    folder_proof.validate(&config)?;
    let guard = watcher.suppressor.suppress_paths([folder.as_ref()]);
    let saved_path =
        paste_thumbnail_inner(&config, game_id.clone(), folder_path, image_data).await?;
    drop(lock);
    drop(guard);
    Ok(saved_path)
}

pub async fn paste_thumbnail_inner(
    config: &ConfigService,
    game_id: String,
    folder_path: String,
    image_data: Vec<u8>,
) -> Result<String, AppError> {
    if image_data.len() > 10 * 1024 * 1024 {
        return Err(AppError::Validation(
            "Image too large. Max 10MB.".to_string(),
        ));
    }
    let path = validate_path(config, &game_id, &folder_path)?;
    let saved = tokio::task::spawn_blocking(move || -> Result<String, AppError> {
        let encoded =
            crate::modules::library::application::mods::preview_ops::normalize_thumbnail_png(
                &image_data,
            )?;
        let target_path =
            crate::modules::library::application::mods::preview_image::write_custom_thumbnail(
                &path,
                &encoded,
            )?;

        Ok(target_path.to_string_lossy().to_string())
    })
    .await
    .map_err(|error| AppError::Io(error.to_string()))??;

    Ok(saved)
}

#[cfg(test)]
#[path = "tests/mod_thumbnail_cmds_tests.rs"]
mod tests;
