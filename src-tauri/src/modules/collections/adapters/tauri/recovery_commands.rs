use crate::modules::mutation::coordinator::MutationCoordinator;
use crate::shared::errors::AppError;
use sqlx::SqlitePool;
use tauri::{AppHandle, State};
#[tauri::command]
#[specta::specta]
#[allow(clippy::too_many_arguments)] // Tauri boundary: injected states plus two IPC fields.
pub async fn resolve_recovery_task(
    app: AppHandle,
    pool: State<'_, SqlitePool>,
    config: State<'_, crate::modules::settings::api::config::ConfigService>,
    watcher_state: State<'_, crate::modules::workspace::api::scanner::watcher::WatcherState>,
    disk_reconcile: State<
        '_,
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    >,
    op_lock: State<'_, MutationCoordinator>,
    task_id: String,
    action: crate::modules::workspace::api::domain::task::RecoveryAction,
) -> Result<(), AppError> {
    if action == crate::modules::workspace::api::domain::task::RecoveryAction::Ignore {
        return crate::modules::workspace::api::recovery::resolve_recovery_task(
            crate::modules::workspace::api::recovery::RecoveryTaskRequest {
                pool: pool.inner(),
                config: config.inner(),
                watcher_state: watcher_state.inner(),
                coordinator: op_lock.inner(),
                task_id: &task_id,
                action,
            },
        )
        .await;
    }

    let task = crate::modules::workspace::api::sqlite::task::get_task_by_id(pool.inner(), &task_id)
        .await?
        .ok_or_else(|| AppError::Validation(format!("Task {task_id} not found")))?;
    let _admission = crate::modules::mutation::api::admit_immutable_mutation(
        &task.game_id,
        crate::modules::mutation::api::ImmutableMutationKind::Recovery,
    )?;
    let mods_path = config
        .get_settings()
        .games
        .into_iter()
        .find(|game| game.id == task.game_id)
        .map(|game| game.mod_path);
    let scoped_paths = if let Some(mods_path) = mods_path.as_deref() {
        if let Some(paths) =
            crate::modules::collections::application::collection::safe_mode_preflight_scope_paths(
                pool.inner(),
                &task_id,
                mods_path,
            )
            .await?
        {
            Some(paths)
        } else {
            let collection_id = match action {
                crate::modules::workspace::api::domain::task::RecoveryAction::Retry => {
                    task.target_id.as_deref()
                }
                crate::modules::workspace::api::domain::task::RecoveryAction::Rollback => {
                    task.rollback_collection_id.as_deref()
                }
                crate::modules::workspace::api::domain::task::RecoveryAction::Ignore => None,
            };
            if let Some(collection_id) = collection_id {
                Some(
                    crate::modules::collections::application::collection::collection_preflight_scope_paths(
                        pool.inner(),
                        &task.game_id,
                        collection_id,
                        mods_path,
                    )
                    .await?,
                )
            } else {
                None
            }
        }
    } else {
        None
    };
    crate::modules::reconciliation::api::disk_reconcile::emit::ensure_mutation_preflight_for_paths(
        &app,
        pool.inner(),
        &task.game_id,
        scoped_paths.as_deref(),
    )
    .await?;
    let mutation_lease = disk_reconcile
        .acquire_nested_mutation_lease(&task.game_id, op_lock.inner())
        .await?;

    crate::modules::workspace::api::recovery::resolve_recovery_task(
        crate::modules::workspace::api::recovery::RecoveryTaskRequest {
            pool: pool.inner(),
            config: config.inner(),
            watcher_state: watcher_state.inner(),
            coordinator: op_lock.inner(),
            task_id: &task_id,
            action,
        },
    )
    .await?;
    crate::modules::reconciliation::api::enqueue_runtime_sync(
        &app,
        pool.inner(),
        &task.game_id,
        crate::modules::reconciliation::api::RuntimeSyncCause::Recovery,
    );
    let _ = crate::modules::history::api::record_best_effort(
        pool.inner(),
        crate::modules::history::api::NewHistoryRecord::info_only(
            task.game_id.clone(),
            crate::modules::history::api::HistoryCategory::Tooling,
            "recovery-task-resolved",
            format!("Resolved recovery task '{task_id}' ({action:?})"),
        )
        .with_params(
            serde_json::json!({
                "task_id": task_id,
                "action": format!("{action:?}"),
            })
            .to_string(),
        ),
    )
    .await;
    drop(mutation_lease);
    Ok(())
}
