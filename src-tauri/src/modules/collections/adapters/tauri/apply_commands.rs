use super::{
    collection_apply_changed_disk, ensure_current_runtime_snapshot_preflight,
    record_collection_operation,
};
use crate::modules::collections::application::collection;
use crate::modules::collections::domain::collection::ApplyResult;
use crate::modules::mutation::coordinator::MutationCoordinator;
use crate::shared::errors::AppError;
use sqlx::SqlitePool;
use tauri::Emitter;
use tauri::{AppHandle, State};
#[tauri::command]
#[specta::specta]
#[allow(clippy::too_many_arguments)] // Tauri command boundary: states plus the IPC payload.
pub async fn apply_collection(
    app: AppHandle,
    pool: State<'_, SqlitePool>,
    config: State<'_, crate::modules::settings::api::config::ConfigService>,
    watcher_state: State<'_, crate::modules::workspace::api::scanner::watcher::WatcherState>,
    disk_reconcile: State<
        '_,
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    >,
    op_lock: State<'_, MutationCoordinator>,
    game_id: String,
    collection_id: String,
    ignore_missing: Option<bool>,
    recovery_id: Option<String>,
) -> Result<ApplyResult, AppError> {
    let _admission = crate::modules::mutation::api::admit_immutable_mutation(
        &game_id,
        crate::modules::mutation::api::ImmutableMutationKind::CollectionApply,
    )?;
    let started_at = std::time::Instant::now();
    let telemetry = crate::modules::system::api::telemetry::capture_background_telemetry(&app);
    let settings = config.get_settings();
    let diagnostics_enabled = settings.diagnostics.telemetry_enabled;
    let game = settings
        .games
        .iter()
        .find(|g| g.id == game_id)
        .ok_or_else(|| {
            AppError::RuntimeState(crate::shared::errors::RuntimeStateError::GameNotFound {
                game_id: game_id.clone(),
            })
        })?;
    let mods_path = game.mod_path.clone();
    let root_proof = crate::platform::fs::file_utils::FilesystemIdentityProof::capture(&mods_path)?;
    let mutation_lease = acquire_apply_mutation_lease(
        &app,
        pool.inner(),
        config.inner(),
        disk_reconcile.inner(),
        op_lock.inner(),
        &game_id,
        &collection_id,
        &mods_path,
        &root_proof,
        "Mods changed repeatedly while applying the collection; retry once switching settles",
    )
    .await?;
    let settings = config.get_settings();
    let mods_path = settings
        .games
        .iter()
        .find(|g| g.id == game_id)
        .ok_or_else(|| {
            AppError::RuntimeState(crate::shared::errors::RuntimeStateError::GameNotFound {
                game_id: game_id.clone(),
            })
        })?
        .mod_path
        .clone();
    root_proof.validate(&mods_path)?;
    if let Some(id) = &recovery_id {
        crate::modules::system::api::validate_file_lock_recovery_for_game(id, &game_id)?;
    }

    let safe_mode_for_cp = settings.safety.runtime_safe_mode_for(&game_id);
    let pre_apply_checkpoint_id = crate::modules::history::api::create_checkpoint_for_trigger(
        pool.inner(),
        &game_id,
        "auto_collection",
        &format!("Before applying collection {collection_id}"),
        safe_mode_for_cp,
        false,
    )
    .await
    .ok()
    .map(|cp| cp.id);
    let pre_apply_revision_id = crate::modules::history::api::record_collection_revision_from_db(
        pool.inner(),
        &game_id,
        &collection_id,
        "pre_apply",
        None,
    )
    .await
    .ok()
    .flatten();

    let mut result = collection::apply_collection_durable_with_recovery(
        collection::ApplyCollectionRequest {
            pool: pool.inner(),
            game_id: &game_id,
            collection_id: &collection_id,
            capture_last_changes: true,
            mods_path: mods_path.clone(),
            suppressor: watcher_state.suppressor.clone(),
            ignore_missing: ignore_missing.unwrap_or(false),
            settings,
        },
        op_lock.inner(),
        recovery_id,
    )
    .await;

    let mut should_cleanup_pre_apply = result.is_err();
    if let Ok(applied) = &mut result {
        let mut post_commit_warnings = Vec::new();
        if let Err(err) = collection::restore_collection_ini_preferences(
            pool.inner(),
            config.inner(),
            &game_id,
            &collection_id,
        )
        .await
        {
            log::warn!("Could not restore collection INI preferences on apply: {err}");
            post_commit_warnings.push(format!("INI preferences: {err}"));
        }
        let swaplock_changed = match collection::enforce_collection_swaplock_policy(
            pool.inner(),
            config.inner(),
            watcher_state.inner(),
            &game_id,
            &collection_id,
        )
        .await
        {
            Ok(changed) => changed,
            Err(err) => {
                log::warn!("Could not apply collection SwapLock policy on apply: {err}");
                post_commit_warnings.push(format!("SwapLock policy: {err}"));
                false
            }
        };
        let disk_changed = collection_apply_changed_disk(applied) || swaplock_changed;
        finalize_collection_disk_apply(
            &app,
            pool.inner(),
            &game_id,
            &mods_path,
            &mutation_lease,
            disk_changed,
            applied,
        )
        .await;
        if !post_commit_warnings.is_empty() && applied.sync_warning.is_none() {
            applied.sync_warning = Some(
                crate::modules::reconciliation::api::disk_reconcile::types::CommittedMutationSyncWarning {
                    kind: crate::modules::reconciliation::api::disk_reconcile::types::CommittedMutationSyncWarningKind::RuntimeSyncPending,
                    message: format!(
                        "Collection applied, but some follow-up settings failed: {}",
                        post_commit_warnings.join("; ")
                    ),
                },
            );
        }
        let changed_count = applied.mods_enabled + applied.mods_disabled;
        if disk_changed {
            crate::modules::automation::api::hotkeys::deferred_reload::mark_pending_reload_if_enabled(
                &app, &game_id,
            );
            let mut rec = crate::modules::history::api::NewHistoryRecord::info_only(
                game_id.clone(),
                crate::modules::history::api::HistoryCategory::Collection,
                "apply-collection",
                format!("Applied collection ({changed_count} changed)"),
            )
            .with_params(
                serde_json::json!({
                    "collection_id": collection_id,
                    "changed": changed_count,
                    "enabled": applied.mods_enabled,
                    "disabled": applied.mods_disabled,
                })
                .to_string(),
            )
            .with_checkpoint(pre_apply_checkpoint_id.clone());
            rec.can_undo = pre_apply_checkpoint_id.is_some();
            let _ = crate::modules::history::api::record_best_effort(pool.inner(), rec).await;
        } else {
            should_cleanup_pre_apply = true;
        }
    }

    drop(mutation_lease);
    if should_cleanup_pre_apply {
        cleanup_collection_pre_apply_records(
            pool.inner(),
            &game_id,
            pre_apply_checkpoint_id.as_deref(),
            pre_apply_revision_id.as_deref(),
        )
        .await;
    }
    if result.is_err() {
        emit_recovery_required_if_pending(&app, pool.inner(), &game_id).await;
    }
    record_collection_operation(
        &telemetry,
        diagnostics_enabled,
        crate::modules::system::api::telemetry::TelemetryOperation::CollectionApply,
        result.is_ok(),
        started_at,
    )
    .await;
    result.map_err(Into::into)
}

#[tauri::command]
#[specta::specta]
#[allow(clippy::too_many_arguments)]
pub async fn restore_last_changes(
    app: AppHandle,
    pool: State<'_, SqlitePool>,
    config: State<'_, crate::modules::settings::api::config::ConfigService>,
    watcher_state: State<'_, crate::modules::workspace::api::scanner::watcher::WatcherState>,
    disk_reconcile: State<
        '_,
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    >,
    op_lock: State<'_, MutationCoordinator>,
    game_id: String,
) -> Result<ApplyResult, AppError> {
    let _admission = crate::modules::mutation::api::admit_immutable_mutation(
        &game_id,
        crate::modules::mutation::api::ImmutableMutationKind::CollectionApply,
    )?;
    let started_at = std::time::Instant::now();
    let telemetry = crate::modules::system::api::telemetry::capture_background_telemetry(&app);
    let runtime =
        crate::modules::collections::adapters::sqlite::runtime::get(pool.inner(), &game_id)
            .await?
            .ok_or_else(|| AppError::Validation("No Last changes snapshot exists".to_string()))?;
    let draft_id = runtime
        .draft_collection_id
        .ok_or_else(|| AppError::Validation("No Last changes snapshot exists".to_string()))?;
    let settings = config.get_settings();
    let diagnostics_enabled = settings.diagnostics.telemetry_enabled;
    let mods_path = settings
        .games
        .iter()
        .find(|game| game.id == game_id)
        .ok_or_else(|| AppError::NotFound(format!("Game '{game_id}' not found")))?
        .mod_path
        .clone();
    let root_proof = crate::platform::fs::file_utils::FilesystemIdentityProof::capture(&mods_path)?;
    let mutation_lease = acquire_apply_mutation_lease(
        &app,
        pool.inner(),
        config.inner(),
        disk_reconcile.inner(),
        op_lock.inner(),
        &game_id,
        &draft_id,
        &mods_path,
        &root_proof,
        "Mods changed repeatedly while restoring last changes; retry once switching settles",
    )
    .await?;
    let runtime =
        crate::modules::collections::adapters::sqlite::runtime::get(pool.inner(), &game_id)
            .await?
            .ok_or_else(|| AppError::Validation("No Last changes snapshot exists".to_string()))?;
    let draft_id = runtime
        .draft_collection_id
        .ok_or_else(|| AppError::Validation("No Last changes snapshot exists".to_string()))?;
    let settings = config.get_settings();
    let mods_path = settings
        .games
        .iter()
        .find(|game| game.id == game_id)
        .ok_or_else(|| AppError::NotFound(format!("Game '{game_id}' not found")))?
        .mod_path
        .clone();
    root_proof.validate(&mods_path)?;
    let restored_baseline = collection::valid_active_baseline(
        pool.inner(),
        &game_id,
        runtime.draft_base_collection_id.as_deref(),
    )
    .await?;
    let restore_result = collection::restore_collection_with_baseline_durable(
        collection::ApplyCollectionRequest {
            pool: pool.inner(),
            game_id: &game_id,
            collection_id: &draft_id,
            capture_last_changes: false,
            mods_path: mods_path.clone(),
            suppressor: watcher_state.suppressor.clone(),
            ignore_missing: false,
            settings: settings.clone(),
        },
        restored_baseline,
        op_lock.inner(),
    )
    .await;
    let mut result = match restore_result {
        Ok(result) => result,
        Err(error) => {
            drop(mutation_lease);
            emit_recovery_required_if_pending(&app, pool.inner(), &game_id).await;
            record_collection_operation(
                &telemetry,
                diagnostics_enabled,
                crate::modules::system::api::telemetry::TelemetryOperation::Restore,
                false,
                started_at,
            )
            .await;
            return Err(error.into());
        }
    };
    finalize_collection_disk_apply(
        &app,
        pool.inner(),
        &game_id,
        &mods_path,
        &mutation_lease,
        collection_apply_changed_disk(&result),
        &mut result,
    )
    .await;
    drop(mutation_lease);
    record_collection_operation(
        &telemetry,
        diagnostics_enabled,
        crate::modules::system::api::telemetry::TelemetryOperation::Restore,
        true,
        started_at,
    )
    .await;
    Ok(result)
}

#[allow(clippy::too_many_arguments)]
async fn acquire_apply_mutation_lease(
    app: &AppHandle,
    pool: &SqlitePool,
    config: &crate::modules::settings::api::config::ConfigService,
    disk_reconcile: &crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    op_lock: &MutationCoordinator,
    game_id: &str,
    target_collection_id: &str,
    mods_path: &std::path::Path,
    root_proof: &crate::platform::fs::file_utils::FilesystemIdentityProof,
    retry_error: &str,
) -> Result<
    crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskMutationLease,
    AppError,
> {
    for _ in 0..3 {
        let source_epoch = root_proof.identity();
        root_proof.validate(mods_path)?;
        crate::modules::reconciliation::api::ensure_projection_epoch(
            config,
            game_id,
            source_epoch,
        )?;
        let pending_before = op_lock.pending_toggle_disk_commit_ids(game_id)?;
        if !pending_before.is_empty() {
            ensure_current_runtime_snapshot_preflight(app, pool, game_id).await?;
        }
        let preflight_paths = collection::collection_preflight_scope_paths(
            pool,
            game_id,
            target_collection_id,
            mods_path,
        )
        .await?;
        crate::modules::reconciliation::api::disk_reconcile::emit::ensure_mutation_preflight_for_paths(
            app,
            pool,
            game_id,
            Some(&preflight_paths),
        )
        .await?;
        let lease = disk_reconcile
            .acquire_nested_mutation_lease(game_id, op_lock)
            .await?;
        root_proof.validate(mods_path)?;
        crate::modules::reconciliation::api::ensure_projection_epoch(
            config,
            game_id,
            source_epoch,
        )?;
        let pending_after = op_lock.pending_toggle_disk_commit_ids(game_id)?;
        if pending_after.iter().all(|id| pending_before.contains(id)) {
            let projected_revision = op_lock
                .pending_disk_commits()?
                .into_iter()
                .filter(|operation| pending_after.contains(&operation.id))
                .filter_map(|operation| operation.disk_revision)
                .max();
            crate::modules::reconciliation::api::complete_reconciled_toggle_projection(
                app,
                pool,
                op_lock,
                game_id,
                source_epoch,
                &pending_after,
                projected_revision,
            )
            .await?;
            return Ok(lease);
        }
        drop(lease);
    }
    Err(AppError::Io(retry_error.to_string()))
}

async fn finalize_collection_disk_apply(
    app: &AppHandle,
    pool: &SqlitePool,
    game_id: &str,
    mods_path: &std::path::Path,
    mutation_lease: &crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskMutationLease,
    disk_changed: bool,
    applied: &mut ApplyResult,
) {
    if disk_changed {
        let settlement = crate::modules::reconciliation::api::disk_reconcile::emit::settle_committed_reconcile(
            crate::modules::reconciliation::api::disk_reconcile::emit::run_deferred_full_internal_disk_reconcile_under_lease(
                app,
                pool,
                game_id,
                mutation_lease,
            )
            .await,
        );
        if let Some(reconcile) = settlement.reconcile {
            if let Err(error) = app.emit("disk_reconcile:result", &reconcile) {
                log::warn!("Could not emit collection disk reconcile result: {error}");
            }
        }
        applied.sync_warning = settlement.sync_warning;
    }
    if disk_changed && applied.runtime_path_rewrites.is_empty() {
        crate::modules::reconciliation::api::enqueue_runtime_sync(
            app,
            pool,
            game_id,
            crate::modules::reconciliation::api::RuntimeSyncCause::CollectionApplied,
        );
    } else {
        crate::modules::reconciliation::api::enqueue_runtime_sync_for_rewrites(
            app,
            pool,
            game_id,
            mods_path,
            crate::modules::reconciliation::api::RuntimeSyncCause::CollectionApplied,
            &applied.runtime_path_rewrites,
        );
    }
}

async fn cleanup_collection_pre_apply_records(
    pool: &SqlitePool,
    game_id: &str,
    checkpoint_id: Option<&str>,
    revision_id: Option<&str>,
) {
    if let Some(cp_id) = checkpoint_id {
        if let Err(err) = sqlx::query("DELETE FROM action_checkpoints WHERE id = ?")
            .bind(cp_id)
            .execute(pool)
            .await
        {
            log::warn!(
                "Failed to remove rollback action checkpoint '{cp_id}' for game '{game_id}': {err}"
            );
        }
    }
    if let Some(rev_id) = revision_id {
        if let Err(err) = sqlx::query("DELETE FROM collection_revisions WHERE id = ?")
            .bind(rev_id)
            .execute(pool)
            .await
        {
            log::warn!(
                "Failed to remove rollback collection revision '{rev_id}' for game '{game_id}': {err}"
            );
        }
    }
}

async fn emit_recovery_required_if_pending(app: &AppHandle, pool: &SqlitePool, game_id: &str) {
    if let Ok(tasks) =
        crate::modules::workspace::api::recovery::get_startup_recovery_tasks(pool).await
    {
        if tasks.iter().any(|task| task.game_id == game_id) {
            if let Err(error) = app.emit("recovery:required", game_id) {
                log::warn!("Could not emit in-session recovery:required event: {error}");
            }
        }
    }
}
