use crate::modules::ingestion::application::import_batch::types::{
    CreateModInboxBatchInput, DeleteProcessedModInboxSourcesInput, ImportBatch, ModInboxSnapshot,
};
use crate::shared::errors::AppError;
use tauri::State;

#[tauri::command]
#[specta::specta]
pub async fn get_mod_inbox(
    app: tauri::AppHandle,
    pool: State<'_, sqlx::SqlitePool>,
    game_id: String,
) -> Result<ModInboxSnapshot, AppError> {
    let root = crate::modules::ingestion::application::import_batch::ready_to_move::resolve_mod_inbox_root(
        &app,
        pool.inner(),
        &game_id,
        None,
    )
    .await?;
    crate::modules::ingestion::application::import_batch::ready_to_move::validate_mod_inbox_root(
        pool.inner(),
        &game_id,
        &root,
    )
    .await?;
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
    let root = crate::modules::ingestion::application::import_batch::ready_to_move::resolve_mod_inbox_root(
        &app,
        pool.inner(),
        &game_id,
        None,
    )
    .await?;
    crate::modules::ingestion::application::import_batch::ready_to_move::validate_mod_inbox_root(
        pool.inner(),
        &game_id,
        &root,
    )
    .await?;
    std::fs::create_dir_all(&root)?;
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
    let root = crate::modules::ingestion::application::import_batch::ready_to_move::resolve_mod_inbox_root(
        &app,
        pool.inner(),
        &game_id,
        None,
    )
    .await?;
    crate::modules::ingestion::application::import_batch::ready_to_move::validate_mod_inbox_root(
        pool.inner(),
        &game_id,
        &root,
    )
    .await?;
    let canonical_root = root.canonicalize().map_err(|error| {
        AppError::Validation(format!("Mod Inbox folder is unavailable: {error}"))
    })?;
    if !canonical_root.is_dir() {
        return Err(AppError::Validation(format!(
            "Mod Inbox path is not a directory: {}",
            canonical_root.display()
        )));
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .arg(&canonical_root)
            .spawn()
            .map_err(|error| AppError::Io(format!("Failed to open Mod Inbox: {error}")))?;
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    Err(AppError::Io(
        "Open Mod Inbox is only supported on Windows".to_string(),
    ))
}

#[tauri::command]
#[specta::specta]
pub async fn create_mod_inbox_batch(
    app: tauri::AppHandle,
    pool: State<'_, sqlx::SqlitePool>,
    disk_reconcile_state: State<
        '_,
        crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState,
    >,
    input: CreateModInboxBatchInput,
) -> Result<ImportBatch, AppError> {
    disk_reconcile_state.ensure_core_ready_for_mutation(&input.game_id)?;
    let root = crate::modules::ingestion::application::import_batch::ready_to_move::resolve_mod_inbox_root(
        &app,
        pool.inner(),
        &input.game_id,
        None,
    )
    .await?;
    crate::modules::ingestion::application::import_batch::ready_to_move::validate_mod_inbox_root(
        pool.inner(),
        &input.game_id,
        &root,
    )
    .await?;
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
    let root = crate::modules::ingestion::application::import_batch::ready_to_move::resolve_mod_inbox_root(
        &app,
        pool.inner(),
        &input.game_id,
        None,
    )
    .await?;
    crate::modules::ingestion::application::import_batch::ready_to_move::validate_mod_inbox_root(
        pool.inner(),
        &input.game_id,
        &root,
    )
    .await?;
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
    state: State<'_, crate::modules::ingestion::application::import_batch::mod_inbox_watcher::ModInboxWatcherState>,
    game_id: String,
) -> Result<(), AppError> {
    let root = crate::modules::ingestion::application::import_batch::ready_to_move::resolve_mod_inbox_root(
        &app,
        pool.inner(),
        &game_id,
        None,
    )
    .await?;
    crate::modules::ingestion::application::import_batch::ready_to_move::validate_mod_inbox_root(
        pool.inner(),
        &game_id,
        &root,
    )
    .await?;
    crate::modules::ingestion::application::import_batch::mod_inbox_watcher::start(
        app,
        state.inner(),
        &game_id,
        &root,
    )
}

#[tauri::command]
#[specta::specta]
pub async fn stop_mod_inbox_watcher(
    state: State<'_, crate::modules::ingestion::application::import_batch::mod_inbox_watcher::ModInboxWatcherState>,
    game_id: String,
    root_path: String,
) -> Result<(), AppError> {
    crate::modules::ingestion::application::import_batch::mod_inbox_watcher::stop(
        state.inner(),
        &game_id,
        &root_path,
    );
    Ok(())
}
