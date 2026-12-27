use crate::modules::library::application::texture_tools::{
    delete_texture_backups, execute_texture_batch, inspect_texture_backups, preview_texture_batch,
    restore_texture_backups, TextureBackupSummary, TextureBatchOptions, TextureBatchPlan,
    TextureBatchResult, TexturePlanEntry,
};
use crate::modules::mutation::coordinator::{MutationCoordinator, MutationExemption};
use crate::modules::settings::api::config::ConfigService;
use crate::modules::workspace::api::scanner::watcher::WatcherState;
use crate::platform::fs::guard::validate_path;
use crate::shared::errors::AppError;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager, State};

#[derive(Default)]
pub struct TextureToolsCancelState(Mutex<HashMap<String, Arc<AtomicBool>>>);

impl TextureToolsCancelState {
    fn register(&self, job_id: &str) -> Arc<AtomicBool> {
        let flag = Arc::new(AtomicBool::new(false));
        if let Ok(mut map) = self.0.lock() {
            map.insert(job_id.to_string(), Arc::clone(&flag));
        }
        flag
    }

    fn cancel(&self, job_id: &str) -> bool {
        self.0
            .lock()
            .ok()
            .and_then(|map| map.get(job_id).cloned())
            .map(|flag| {
                flag.store(true, Ordering::Relaxed);
                true
            })
            .unwrap_or(false)
    }

    fn remove(&self, job_id: &str) {
        if let Ok(mut map) = self.0.lock() {
            map.remove(job_id);
        }
    }
}

#[specta::specta]
#[tauri::command]
pub async fn texture_tools_preview_batch(
    config: State<'_, ConfigService>,
    game_id: String,
    target_path: String,
    max_dimension: u32,
) -> Result<TextureBatchPlan, AppError> {
    let target = validate_path(&config, &game_id, &target_path)?.into_path_buf();
    tokio::task::spawn_blocking(move || preview_texture_batch(&target, max_dimension)).await?
}

#[specta::specta]
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn texture_tools_execute_batch(
    app: AppHandle,
    config: State<'_, ConfigService>,
    op_lock: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    cancel_state: State<'_, TextureToolsCancelState>,
    game_id: String,
    job_id: String,
    target_path: String,
    entries: Vec<TexturePlanEntry>,
    options: TextureBatchOptions,
) -> Result<TextureBatchResult, AppError> {
    let target = validate_path(&config, &game_id, &target_path)?.into_path_buf();
    let _guard = op_lock
        .acquire_exempt(MutationExemption::PreviewFile)
        .await?;
    let _watcher_guard = watcher.suppressor.suppress_paths([&target]);
    let cancel_flag = cancel_state.register(&job_id);
    let create_backup = options.create_backup;
    let result = tokio::task::spawn_blocking(move || {
        execute_texture_batch(&target, &entries, &options, &cancel_flag)
    })
    .await?;
    cancel_state.remove(&job_id);
    let batch_result = result?;
    if batch_result.completed > 0 {
        if let Some(pool) = Manager::try_state::<sqlx::SqlitePool>(&app) {
            let summary = format!(
                "Processed {} texture(s) ({} skipped, {} failed)",
                batch_result.completed, batch_result.skipped, batch_result.failed
            );
            let rec = if create_backup {
                crate::modules::history::api::NewHistoryRecord::undoable(
                    game_id,
                    crate::modules::history::api::HistoryCategory::Tooling,
                    "texture-batch",
                    summary,
                )
                .with_delegated_rollback("texture_tools_restore_backups")
            } else {
                crate::modules::history::api::NewHistoryRecord::info_only(
                    game_id,
                    crate::modules::history::api::HistoryCategory::Tooling,
                    "texture-batch",
                    summary,
                )
            }
            .with_params(
                serde_json::json!({
                    "completed": batch_result.completed,
                    "skipped": batch_result.skipped,
                    "failed": batch_result.failed,
                    "create_backup": create_backup,
                })
                .to_string(),
            )
            .with_step(crate::modules::history::api::NewHistoryStep::tool(
                "texture",
                None,
                Some(target_path),
            ));
            let _ = crate::modules::history::api::record_best_effort(pool.inner(), rec).await;
        }
    }
    Ok(batch_result)
}

#[specta::specta]
#[tauri::command]
pub async fn texture_tools_cancel_batch(
    cancel_state: State<'_, TextureToolsCancelState>,
    job_id: String,
) -> Result<bool, AppError> {
    Ok(cancel_state.cancel(&job_id))
}

#[specta::specta]
#[tauri::command]
pub async fn texture_tools_restore_backups(
    config: State<'_, ConfigService>,
    op_lock: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    game_id: String,
    target_path: String,
) -> Result<u32, AppError> {
    let target = validate_path(&config, &game_id, &target_path)?.into_path_buf();
    let _guard = op_lock
        .acquire_exempt(MutationExemption::PreviewFile)
        .await?;
    let _watcher_guard = watcher.suppressor.suppress_paths([&target]);
    tokio::task::spawn_blocking(move || restore_texture_backups(&target)).await?
}

#[specta::specta]
#[tauri::command]
pub async fn texture_tools_inspect_backups(
    config: State<'_, ConfigService>,
    game_id: String,
    target_path: String,
) -> Result<TextureBackupSummary, AppError> {
    let target = validate_path(&config, &game_id, &target_path)?.into_path_buf();
    tokio::task::spawn_blocking(move || inspect_texture_backups(&target)).await?
}

#[specta::specta]
#[tauri::command]
pub async fn texture_tools_delete_backups(
    config: State<'_, ConfigService>,
    op_lock: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    game_id: String,
    target_path: String,
) -> Result<TextureBackupSummary, AppError> {
    if config.get_settings().safety.runtime_safe_mode_for(&game_id) {
        return Err(AppError::Validation(
            "Cannot delete texture backups while Safe Mode is active".to_string(),
        ));
    }
    let target = validate_path(&config, &game_id, &target_path)?.into_path_buf();
    let _guard = op_lock
        .acquire_exempt(MutationExemption::PreviewFile)
        .await?;
    let _watcher_guard = watcher.suppressor.suppress_paths([&target]);
    tokio::task::spawn_blocking(move || delete_texture_backups(&target)).await?
}
