use super::preview_cmds::{run_exempt_suppressed_folder_mutation, FolderMutationOutput};
use crate::modules::library::application::mods::preview_image::write_custom_thumbnail;
use crate::modules::library::application::mods::preview_ops::{
    ensure_image_size, normalize_thumbnail_png, read_bounded_image_bytes,
    validate_thumbnail_source_path,
};
use crate::modules::mutation::coordinator::{MutationCoordinator, MutationExemption};
use crate::modules::reconciliation::api::disk_reconcile::path_classifier::VISIBILITY_FILE;
use crate::modules::settings::api::config::ConfigService;
use crate::modules::workspace::api::scanner::watcher::WatcherState;
use crate::platform::fs::guard::{validate_mod_target_path, ValidatedPath};
use crate::shared::errors::AppError;

#[specta::specta]
#[tauri::command]
#[allow(clippy::too_many_arguments)] // Tauri boundary: injected states plus the thumbnail payload.
pub async fn update_mod_thumbnail(
    app: tauri::AppHandle,
    config: tauri::State<'_, ConfigService>,
    pool: tauri::State<'_, sqlx::SqlitePool>,
    watcher: tauri::State<'_, WatcherState>,
    op_lock: tauri::State<'_, MutationCoordinator>,
    game_id: String,
    folder_path: String,
    source_path: String,
) -> Result<String, AppError> {
    let folder = validate_mod_target_path(&config, &game_id, &folder_path)?;
    let normalized = tokio::task::spawn_blocking(move || -> Result<Vec<u8>, AppError> {
        let canonical = validate_thumbnail_source_path(&source_path)?;
        let raw_bytes = read_bounded_image_bytes(&canonical)?;
        normalize_thumbnail_png(&raw_bytes)
    })
    .await
    .map_err(|error| AppError::Io(error.to_string()))??;
    let target = run_exempt_suppressed_folder_mutation(
        &app,
        &config,
        pool.inner(),
        &op_lock,
        &watcher,
        &game_id,
        &folder,
        MutationExemption::Thumbnail,
        || Ok(()),
        move |root| {
            let target_path = write_custom_thumbnail(root, &normalized)?;
            let echo_paths = vec![target_path.clone(), root.join(VISIBILITY_FILE)];
            Ok(FolderMutationOutput {
                value: target_path.to_string_lossy().to_string(),
                echo_paths,
            })
        },
    )
    .await?;
    let _ = crate::modules::history::api::record_best_effort(
        pool.inner(),
        crate::modules::history::api::NewHistoryRecord::info_only(
            game_id,
            crate::modules::history::api::HistoryCategory::Classification,
            "mod-thumbnail-update",
            "Updated mod thumbnail",
        )
        .with_step(crate::modules::history::api::NewHistoryStep::simple(
            0,
            "metadata",
            "mod",
            None,
            Some(folder_path),
        )),
    )
    .await;
    Ok(target)
}

#[specta::specta]
#[tauri::command]
#[allow(clippy::too_many_arguments)] // Tauri boundary: injected states plus the thumbnail payload.
pub async fn paste_thumbnail(
    app: tauri::AppHandle,
    config: tauri::State<'_, ConfigService>,
    pool: tauri::State<'_, sqlx::SqlitePool>,
    watcher: tauri::State<'_, WatcherState>,
    op_lock: tauri::State<'_, MutationCoordinator>,
    game_id: String,
    folder_path: String,
    image_data: Vec<u8>,
) -> Result<String, AppError> {
    ensure_image_size(&image_data)?;
    let folder = validate_mod_target_path(&config, &game_id, &folder_path)?;
    let normalized = tokio::task::spawn_blocking(move || normalize_thumbnail_png(&image_data))
        .await
        .map_err(|error| AppError::Io(error.to_string()))??;
    run_exempt_suppressed_folder_mutation(
        &app,
        &config,
        pool.inner(),
        &op_lock,
        &watcher,
        &game_id,
        &folder,
        MutationExemption::Thumbnail,
        || Ok(()),
        move |root| {
            let target_path = write_custom_thumbnail(root, &normalized)?;
            let echo_paths = vec![target_path.clone(), root.join(VISIBILITY_FILE)];
            Ok(FolderMutationOutput {
                value: target_path.to_string_lossy().to_string(),
                echo_paths,
            })
        },
    )
    .await
}

#[allow(dead_code)]
async fn write_normalized_thumbnail(
    folder: &ValidatedPath,
    normalized: Vec<u8>,
) -> Result<String, AppError> {
    let path = folder.clone();
    tokio::task::spawn_blocking(move || -> Result<String, AppError> {
        let target_path = write_custom_thumbnail(&path, &normalized)?;
        Ok(target_path.to_string_lossy().to_string())
    })
    .await
    .map_err(|error| AppError::Io(error.to_string()))?
}

#[allow(dead_code)]
pub async fn paste_thumbnail_inner(
    config: &ConfigService,
    game_id: String,
    folder_path: String,
    image_data: Vec<u8>,
) -> Result<String, AppError> {
    ensure_image_size(&image_data)?;
    let path = validate_mod_target_path(config, &game_id, &folder_path)?;
    let normalized = tokio::task::spawn_blocking(move || normalize_thumbnail_png(&image_data))
        .await
        .map_err(|error| AppError::Io(error.to_string()))??;
    write_normalized_thumbnail(&path, normalized).await
}

#[cfg(test)]
#[path = "tests/mod_thumbnail_cmds_tests.rs"]
mod tests;
