use sqlx::SqlitePool;
use tauri::{AppHandle, State};

use crate::modules::collections::api::domain::collection::CollectionSummary;
use crate::modules::history::adapters::sqlite as repo;
use crate::modules::history::application::{
    checkpoints, ini_diff, recycle_bin, redo_engine, undo_engine,
};
use crate::modules::history::domain::{
    ActionCheckpointSummary, ActionHistoryDetail, ActionHistoryFilter, ActionHistoryPage,
    CheckpointRestoreOptions, CheckpointRestorePreview, CheckpointRestoreResult,
    CollectionRevisionSummary, IniBackupDiff, UndoActionResult, UndoExecutionOptions,
    UndoPreviewReport,
};
use crate::modules::settings::api::config::ConfigService;
use crate::shared::errors::AppError;

#[specta::specta]
#[tauri::command]
pub async fn list_action_history(
    pool: State<'_, SqlitePool>,
    config: State<'_, ConfigService>,
    filter: ActionHistoryFilter,
) -> Result<ActionHistoryPage, AppError> {
    let safe_mode_active = config
        .get_settings()
        .safety
        .runtime_safe_mode_for(&filter.game_id);
    repo::list_history_with_safety(pool.inner(), &filter, safe_mode_active).await
}

#[specta::specta]
#[tauri::command]
pub async fn get_action_history_detail(
    pool: State<'_, SqlitePool>,
    history_id: String,
) -> Result<ActionHistoryDetail, AppError> {
    repo::get_history_detail(pool.inner(), &history_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("History entry '{history_id}' not found")))
}

#[specta::specta]
#[tauri::command]
pub async fn preview_undo_history_action(
    pool: State<'_, SqlitePool>,
    config: State<'_, ConfigService>,
    history_id: String,
) -> Result<UndoPreviewReport, AppError> {
    undo_engine::preview_undo(pool.inner(), config.inner(), &history_id).await
}

#[specta::specta]
#[tauri::command]
pub async fn undo_history_action(
    app: AppHandle,
    pool: State<'_, SqlitePool>,
    config: State<'_, ConfigService>,
    history_id: String,
    options: UndoExecutionOptions,
) -> Result<UndoActionResult, AppError> {
    undo_engine::execute_undo(&app, pool.inner(), config.inner(), &history_id, options).await
}

#[specta::specta]
#[tauri::command]
pub async fn preview_redo_history_action(
    pool: State<'_, SqlitePool>,
    config: State<'_, ConfigService>,
    history_id: String,
) -> Result<UndoPreviewReport, AppError> {
    redo_engine::preview_redo(pool.inner(), config.inner(), &history_id).await
}

#[specta::specta]
#[tauri::command]
pub async fn redo_history_action(
    app: AppHandle,
    pool: State<'_, SqlitePool>,
    config: State<'_, ConfigService>,
    history_id: String,
    options: UndoExecutionOptions,
) -> Result<UndoActionResult, AppError> {
    redo_engine::execute_redo(&app, pool.inner(), config.inner(), &history_id, options).await
}

#[specta::specta]
#[tauri::command]
pub async fn list_action_checkpoints(
    pool: State<'_, SqlitePool>,
    game_id: String,
) -> Result<Vec<ActionCheckpointSummary>, AppError> {
    repo::list_checkpoints(pool.inner(), &game_id).await
}

#[specta::specta]
#[tauri::command]
pub async fn create_manual_checkpoint(
    pool: State<'_, SqlitePool>,
    config: State<'_, ConfigService>,
    game_id: String,
    label: String,
) -> Result<ActionCheckpointSummary, AppError> {
    let trimmed = label.trim();
    if trimmed.is_empty() {
        return Err(AppError::Validation(
            "Checkpoint label cannot be empty".to_string(),
        ));
    }
    let safe_mode_enabled = config.get_settings().safety.runtime_safe_mode_for(&game_id);
    checkpoints::create_checkpoint_for_trigger(
        pool.inner(),
        &game_id,
        "manual",
        trimmed,
        safe_mode_enabled,
        true,
    )
    .await
}

#[specta::specta]
#[tauri::command]
pub async fn preview_checkpoint_restore(
    pool: State<'_, SqlitePool>,
    config: State<'_, ConfigService>,
    checkpoint_id: String,
) -> Result<CheckpointRestorePreview, AppError> {
    checkpoints::preview_checkpoint_restore(pool.inner(), config.inner(), &checkpoint_id).await
}

#[specta::specta]
#[tauri::command]
pub async fn restore_action_checkpoint(
    app: AppHandle,
    pool: State<'_, SqlitePool>,
    config: State<'_, ConfigService>,
    checkpoint_id: String,
    options: CheckpointRestoreOptions,
) -> Result<CheckpointRestoreResult, AppError> {
    checkpoints::restore_checkpoint(&app, pool.inner(), config.inner(), &checkpoint_id, options)
        .await
}

#[specta::specta]
#[tauri::command]
pub async fn delete_action_checkpoint(
    pool: State<'_, SqlitePool>,
    checkpoint_id: String,
) -> Result<(), AppError> {
    repo::delete_checkpoint(pool.inner(), &checkpoint_id).await
}

#[specta::specta]
#[tauri::command]
pub async fn set_action_checkpoint_pinned(
    pool: State<'_, SqlitePool>,
    checkpoint_id: String,
    is_pinned: bool,
) -> Result<bool, AppError> {
    repo::set_checkpoint_pinned(pool.inner(), &checkpoint_id, is_pinned).await
}

#[specta::specta]
#[tauri::command]
pub async fn list_collection_revisions(
    pool: State<'_, SqlitePool>,
    game_id: String,
    collection_id: Option<String>,
) -> Result<Vec<CollectionRevisionSummary>, AppError> {
    repo::list_collection_revisions(pool.inner(), &game_id, collection_id.as_deref()).await
}

#[specta::specta]
#[tauri::command]
pub async fn restore_collection_revision(
    pool: State<'_, SqlitePool>,
    revision_id: String,
) -> Result<CollectionSummary, AppError> {
    let (game_id, entry) = repo::load_collection_revision(pool.inner(), &revision_id).await?;
    let locked: Option<i64> = sqlx::query_scalar("SELECT is_locked FROM collections WHERE id = ?")
        .bind(&entry.id)
        .fetch_optional(pool.inner())
        .await?;
    if locked == Some(1) {
        return Err(AppError::Validation(
            "Collection is locked. Unlock it before restoring a revision.".to_string(),
        ));
    }
    checkpoints::upsert_collection_entry(pool.inner(), &game_id, &entry).await?;
    let active_id: Option<String> = sqlx::query_scalar(
        "SELECT active_collection_id FROM collection_runtime_state WHERE game_id = ?",
    )
    .bind(&game_id)
    .fetch_optional(pool.inner())
    .await?
    .flatten();
    let collection = crate::modules::collections::api::sqlite::get_by_id(pool.inner(), &entry.id)
        .await
        .map_err(|e| AppError::Db(e.to_string()))?
        .ok_or_else(|| AppError::NotFound("Restored collection missing".to_string()))?;
    Ok(crate::modules::collections::api::sqlite::to_summary(
        &collection,
        active_id.as_deref(),
    ))
}

#[specta::specta]
#[tauri::command]
pub async fn diff_ini_backup(
    config: State<'_, ConfigService>,
    game_id: String,
    folder_path: String,
    file_name: String,
    generation: u32,
) -> Result<IniBackupDiff, AppError> {
    crate::modules::library::api::mods::preview_ops::validate_ini_filename(&file_name)?;
    let mod_root = crate::platform::fs::guard::validate_path(&config, &game_id, &folder_path)?;
    tokio::task::spawn_blocking(move || {
        let ini_path = crate::modules::library::api::mods::preview_ops::resolve_ini_path(
            &mod_root, &file_name,
        )?;
        ini_diff::diff_ini_backup_file(&ini_path, &file_name, generation as usize)
    })
    .await
    .map_err(|e| AppError::Io(e.to_string()))?
}

#[specta::specta]
#[tauri::command]
pub async fn restore_keyviewer_backup(
    config: State<'_, ConfigService>,
    op_lock: State<'_, crate::modules::mutation::coordinator::MutationCoordinator>,
    game_id: String,
) -> Result<(), AppError> {
    let mods_root = config
        .mods_root_for(&game_id)
        .ok_or_else(|| AppError::NotFound("Game mods path not found".into()))?;
    let _guard = op_lock
        .acquire_exempt(crate::modules::mutation::coordinator::MutationExemption::LibraryMetadata)
        .await?;
    tokio::task::spawn_blocking(move || {
        let data_dir = mods_root.join(".emmm_data");
        let target = data_dir.join("KeyViewer.ini");
        let candidates = [
            data_dir.join("KeyViewer.ini.emmm-legacy-backup"),
            data_dir.join("KeyViewer.ini.emmm-disabled"),
        ];
        let source = candidates
            .into_iter()
            .find(|p| p.is_file())
            .ok_or_else(|| {
                AppError::NotFound("No KeyViewer backup found in .emmm_data/".to_string())
            })?;
        for path in [&source, &target] {
            if let Ok(meta) = std::fs::symlink_metadata(path) {
                if crate::platform::fs::file_utils::is_reparse_or_symlink(&meta) {
                    return Err(AppError::Security(format!(
                        "Refusing to access symlink or reparse point: {}",
                        path.display()
                    )));
                }
            }
        }
        let bytes = std::fs::read(&source)?;
        crate::platform::fs::atomic_file::atomic_write(&target, &bytes)?;
        Ok::<(), AppError>(())
    })
    .await
    .map_err(|e| AppError::Io(e.to_string()))?
}

#[specta::specta]
#[tauri::command]
pub async fn open_recycle_bin() -> Result<(), AppError> {
    recycle_bin::open_system_recycle_bin()
}
