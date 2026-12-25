use crate::modules::ingestion::application::import_batch::types::{
    CreateModInboxBatchInput, DeleteProcessedModInboxSourcesInput, ImportBatch, ModInboxSnapshot,
};
use crate::shared::errors::AppError;
use std::path::PathBuf;
use tauri::State;

async fn resolve_validated_mod_inbox_root(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    game_id: &str,
) -> Result<PathBuf, AppError> {
    let root = crate::modules::ingestion::application::import_batch::ready_to_move::resolve_mod_inbox_root(
        app, pool, game_id, None,
    )
    .await?;
    crate::modules::ingestion::application::import_batch::ready_to_move::validate_mod_inbox_root(
        pool, game_id, &root,
    )
    .await?;
    Ok(root)
}

#[tauri::command]
#[specta::specta]
pub async fn get_mod_inbox(
    app: tauri::AppHandle,
    pool: State<'_, sqlx::SqlitePool>,
    game_id: String,
) -> Result<ModInboxSnapshot, AppError> {
    let root = resolve_validated_mod_inbox_root(&app, pool.inner(), &game_id).await?;
    crate::modules::ingestion::application::import_batch::mod_inbox::build_mod_inbox_snapshot(
        pool.inner(),
        &game_id,
        &root,
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn create_mod_inbox_folder(
    app: tauri::AppHandle,
    pool: State<'_, sqlx::SqlitePool>,
    game_id: String,
) -> Result<ModInboxSnapshot, AppError> {
    let root = resolve_validated_mod_inbox_root(&app, pool.inner(), &game_id).await?;
    let root_to_create = root.clone();
    tokio::task::spawn_blocking(move || std::fs::create_dir_all(&root_to_create)).await??;
    crate::modules::ingestion::application::import_batch::mod_inbox::build_mod_inbox_snapshot(
        pool.inner(),
        &game_id,
        &root,
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn open_mod_inbox_folder(
    app: tauri::AppHandle,
    pool: State<'_, sqlx::SqlitePool>,
    game_id: String,
) -> Result<(), AppError> {
    let root = resolve_validated_mod_inbox_root(&app, pool.inner(), &game_id).await?;
    tokio::task::spawn_blocking(move || {
        let canonical_root = root.canonicalize().map_err(|error| {
            AppError::Validation(format!("Mod Inbox folder is unavailable: {error}"))
        })?;
        if !canonical_root.is_dir() {
            return Err(AppError::Validation(format!(
                "Mod Inbox path is not a directory: {}",
                canonical_root.display()
            )));
        }
        crate::platform::process::reveal_in_file_manager(&canonical_root)
    })
    .await?
}

#[tauri::command]
#[specta::specta]
pub async fn create_mod_inbox_batch(
    app: tauri::AppHandle,
    pool: State<'_, sqlx::SqlitePool>,
    disk_reconcile_state: State<
        '_,
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    >,
    input: CreateModInboxBatchInput,
) -> Result<ImportBatch, AppError> {
    disk_reconcile_state.ensure_core_ready_for_mutation(&input.game_id)?;
    let root = resolve_validated_mod_inbox_root(&app, pool.inner(), &input.game_id).await?;
    crate::modules::ingestion::application::import_batch::mod_inbox::create_mod_inbox_batch(
        pool.inner(),
        &input.game_id,
        &root,
        &input.entry_keys,
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn delete_processed_mod_inbox_sources(
    app: tauri::AppHandle,
    pool: State<'_, sqlx::SqlitePool>,
    input: DeleteProcessedModInboxSourcesInput,
) -> Result<ModInboxSnapshot, AppError> {
    let root = resolve_validated_mod_inbox_root(&app, pool.inner(), &input.game_id).await?;
    crate::modules::ingestion::application::import_batch::mod_inbox::delete_processed_sources(
        pool.inner(),
        &input.game_id,
        &root,
        &input.source_ids,
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn start_mod_inbox_watcher(
    app: tauri::AppHandle,
    pool: State<'_, sqlx::SqlitePool>,
    state: State<
        '_,
        crate::modules::ingestion::application::import_batch::mod_inbox_watcher::ModInboxWatcherState,
    >,
    game_id: String,
) -> Result<(), AppError> {
    let root = resolve_validated_mod_inbox_root(&app, pool.inner(), &game_id).await?;
    let watcher_state = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        crate::modules::ingestion::application::import_batch::mod_inbox_watcher::start(
            app,
            &watcher_state,
            &game_id,
            &root,
        )
    })
    .await
    .map_err(|error| AppError::Io(format!("Mod Inbox watcher task failed: {error}")))?
}

#[tauri::command]
#[specta::specta]
pub async fn stop_mod_inbox_watcher(
    state: State<
        '_,
        crate::modules::ingestion::application::import_batch::mod_inbox_watcher::ModInboxWatcherState,
    >,
    game_id: String,
    root_path: String,
) -> Result<(), AppError> {
    let watcher_state = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        crate::modules::ingestion::application::import_batch::mod_inbox_watcher::stop(
            &watcher_state,
            &game_id,
            &root_path,
        );
    })
    .await
    .map_err(|error| AppError::Io(format!("Mod Inbox watcher stop task failed: {error}")))?;
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn set_mod_inbox_path(
    app: tauri::AppHandle,
    pool: State<'_, sqlx::SqlitePool>,
    config: State<'_, crate::modules::settings::api::config::ConfigService>,
    game_id: String,
    path: Option<String>,
) -> Result<crate::modules::settings::api::config::AppSettings, AppError> {
    let normalized = path
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    let resolved = crate::modules::ingestion::application::import_batch::ready_to_move::resolve_mod_inbox_root(
        &app,
        pool.inner(),
        &game_id,
        normalized.as_deref(),
    )
    .await?;
    crate::modules::ingestion::application::import_batch::ready_to_move::validate_mod_inbox_root(
        pool.inner(),
        &game_id,
        &resolved,
    )
    .await?;
    config.set_mod_inbox_path(&game_id, normalized)
}
