use tauri::{Manager, State};

use crate::shared::errors::AppError;

use crate::modules::catalog::domain::objects::{
    CategoryCount, CreateObjectInput, GetObjectsResult, ObjectFilter, UpdateObjectInput,
};

async fn absolute_object_path(
    pool: &sqlx::SqlitePool,
    game_id: &str,
    folder_path: &str,
) -> Result<String, AppError> {
    crate::modules::catalog::application::objects::mutate::validate_relative_object_folder(
        folder_path,
    )?;
    let mods_path = crate::modules::games::api::sqlite::game::get_mod_path(pool, game_id)
        .await?
        .ok_or_else(|| AppError::NotFound("Game mods path not found".to_string()))?;
    let mods_root = std::path::Path::new(&mods_path);
    let candidate = mods_root.join(folder_path);
    if std::fs::symlink_metadata(&candidate).is_ok() {
        crate::platform::fs::file_utils::ensure_non_symlink_within(mods_root, &candidate)?;
    }
    Ok(candidate.to_string_lossy().to_string())
}

type MutationLease =
    crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskMutationLease;

fn object_path_hint(
    old_path: &std::path::Path,
    new_path: &std::path::Path,
    object_id: &str,
) -> crate::modules::library::api::mods::organizer_move::OrganizerMovePathHint {
    crate::modules::library::api::mods::organizer_move::OrganizerMovePathHint {
        old_path: old_path.to_string_lossy().into_owned(),
        new_path: new_path.to_string_lossy().into_owned(),
        target_object_id: object_id.to_string(),
    }
}

async fn reconcile_object_create(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    game_id: &str,
    prepared: &crate::modules::catalog::application::objects::mutate::PreparedObjectCreate,
    object_id: &str,
    lease: &MutationLease,
) -> Result<crate::modules::reconciliation::api::disk_reconcile::types::DiskReconcileResult, AppError>
{
    crate::modules::reconciliation::api::disk_reconcile::emit::run_internal_disk_reconcile_with_path_hints_under_lease(
        app,
        pool,
        game_id,
        vec![
            prepared.stage_path().to_string_lossy().into_owned(),
            prepared.target_path().to_string_lossy().into_owned(),
        ],
        vec![object_path_hint(
            prepared.stage_path(),
            prepared.target_path(),
            object_id,
        )],
        lease,
    )
    .await
    .and_then(crate::modules::reconciliation::api::disk_reconcile::emit::require_applied_reconcile)
}

async fn reconcile_object_delete(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    game_id: &str,
    prepared: &crate::modules::catalog::application::objects::mutate::PreparedObjectDelete,
    lease: &MutationLease,
) -> Result<crate::modules::reconciliation::api::disk_reconcile::types::DiskReconcileResult, AppError>
{
    crate::modules::reconciliation::api::disk_reconcile::emit::run_internal_disk_reconcile_with_path_hints_under_lease(
        app,
        pool,
        game_id,
        vec![prepared.source_path().to_string_lossy().into_owned()],
        Vec::new(),
        lease,
    )
    .await
    .and_then(crate::modules::reconciliation::api::disk_reconcile::emit::require_applied_reconcile)
}

async fn rollback_object_create(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    game_id: &str,
    lease: MutationLease,
    prepared: &crate::modules::catalog::application::objects::mutate::PreparedObjectCreate,
    created_outcome: Option<
        &crate::modules::catalog::application::objects::mutate::CreatedObjectOutcome,
    >,
    original_error: AppError,
) -> AppError {
    if let Err(error) = lease.begin_rollback() {
        let message = format!("{original_error}; object create rollback could not start: {error}");
        let _ = lease.fail(message.clone());
        return AppError::Io(message);
    }
    if let Some(outcome) = created_outcome {
        if let Err(error) =
            crate::modules::catalog::application::objects::mutate::rollback_created_object_record(
                pool, outcome,
            )
            .await
        {
            let message = format!("{original_error}; object DB/thumbnail rollback failed: {error}");
            let _ = lease.fail(message.clone());
            return AppError::Io(message);
        }
    }
    if let Err(error) = prepared.rollback() {
        let message = format!("{original_error}; object create rollback failed: {error}");
        let _ = lease.fail(message.clone());
        return AppError::Io(message);
    }
    if let Err(error) = lease.mark_step_rolled_back(0) {
        let message = format!("{original_error}; object create journal rollback failed: {error}");
        let _ = lease.fail(message.clone());
        return AppError::Io(message);
    }
    if let Err(error) = crate::modules::reconciliation::api::disk_reconcile::emit::run_full_internal_disk_reconcile_under_lease(
        app, pool, game_id, &lease,
    )
    .await
    .and_then(crate::modules::reconciliation::api::disk_reconcile::emit::require_applied_reconcile)
    {
        let message = format!("{original_error}; object create rollback reconcile failed: {error}");
        let _ = lease.fail(message.clone());
        return AppError::Io(message);
    }
    if let Err(error) = lease.finish_rollback() {
        return AppError::Io(format!(
            "{original_error}; object create rollback finalization failed: {error}"
        ));
    }
    original_error
}

async fn rollback_object_delete(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    game_id: &str,
    lease: MutationLease,
    prepared: &crate::modules::catalog::application::objects::mutate::PreparedObjectDelete,
    watcher: &crate::modules::workspace::api::scanner::watcher::WatcherState,
    original_error: AppError,
) -> AppError {
    if let Err(error) = lease.begin_rollback() {
        let message = format!("{original_error}; object delete rollback could not start: {error}");
        let _ = lease.fail(message.clone());
        return AppError::Io(message);
    }
    if let Err(error) = prepared.rollback_with_retry(watcher).await {
        let message = format!("{original_error}; object delete rollback failed: {error}");
        let _ = lease.fail(message.clone());
        return AppError::Io(message);
    }
    if let Err(error) = lease.mark_step_rolled_back(0) {
        let message = format!("{original_error}; object delete journal rollback failed: {error}");
        let _ = lease.fail(message.clone());
        return AppError::Io(message);
    }
    if let Err(error) = crate::modules::reconciliation::api::disk_reconcile::emit::run_full_internal_disk_reconcile_under_lease(
        app, pool, game_id, &lease,
    )
    .await
    .and_then(crate::modules::reconciliation::api::disk_reconcile::emit::require_applied_reconcile)
    {
        let message = format!("{original_error}; object delete rollback reconcile failed: {error}");
        let _ = lease.fail(message.clone());
        return AppError::Io(message);
    }
    if let Err(error) = lease.finish_rollback() {
        return AppError::Io(format!(
            "{original_error}; object delete rollback finalization failed: {error}"
        ));
    }
    original_error
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct CreateObjectResult {
    pub id: String,
    pub sync_warning: Option<
        crate::modules::reconciliation::api::disk_reconcile::types::CommittedMutationSyncWarning,
    >,
}

#[tauri::command]
#[specta::specta]
pub async fn get_objects_cmd(
    filter: ObjectFilter,
    config: State<'_, crate::modules::settings::api::config::ConfigService>,
    pool: State<'_, sqlx::SqlitePool>,
) -> Result<GetObjectsResult, AppError> {
    let safe_mode_active = config
        .get_settings()
        .safety
        .runtime_safe_mode_for(&filter.game_id);
    get_objects_cmd_inner_for_mode(filter, &pool, safe_mode_active).await
}

#[allow(dead_code)]
pub async fn get_objects_cmd_inner(
    filter: ObjectFilter,
    pool: &sqlx::SqlitePool,
) -> Result<GetObjectsResult, AppError> {
    get_objects_cmd_inner_for_mode(filter, pool, false).await
}

pub async fn get_objects_cmd_inner_for_mode(
    filter: ObjectFilter,
    pool: &sqlx::SqlitePool,
    safe_mode_active: bool,
) -> Result<GetObjectsResult, AppError> {
    let objects =
        crate::modules::catalog::application::objects::query::get_filtered_objects_with_conflict_check_for_mode(
            pool,
            &filter,
            safe_mode_active,
        )
        .await?;

    Ok(objects)
}

#[tauri::command]
#[specta::specta]
pub async fn get_category_counts_cmd(
    game_id: String,
    pool: State<'_, sqlx::SqlitePool>,
) -> Result<Vec<CategoryCount>, AppError> {
    let counts = crate::modules::catalog::application::objects::query::get_category_counts_service(
        &pool, &game_id,
    )
    .await?;

    Ok(counts)
}

#[tauri::command]
#[specta::specta]
pub async fn create_object_cmd(
    input: CreateObjectInput,
    pool: State<'_, sqlx::SqlitePool>,
    app: tauri::AppHandle,
    watcher: State<'_, crate::modules::workspace::api::scanner::watcher::WatcherState>,
    disk_reconcile: State<
        '_,
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    >,
    op_lock: State<'_, crate::modules::mutation::coordinator::MutationCoordinator>,
) -> Result<CreateObjectResult, AppError> {
    let game_id = input.game_id.clone();
    let folder_path = input.folder_path.as_deref().unwrap_or(&input.name);
    let preflight_paths = [absolute_object_path(pool.inner(), &game_id, folder_path).await?];
    crate::modules::reconciliation::api::disk_reconcile::emit::ensure_mutation_preflight_for_paths(
        &app,
        pool.inner(),
        &game_id,
        Some(&preflight_paths),
    )
    .await?;
    let asset_root = app
        .path()
        .app_data_dir()
        .ok()
        .map(|path| path.join("asset-pack"));
    let prepared = crate::modules::catalog::application::objects::mutate::prepare_object_create(
        pool.inner(),
        &input,
    )
    .await?;
    let prepared_thumbnail =
        crate::modules::catalog::application::objects::mutate::prepare_object_thumbnail(
            &input,
            asset_root.as_deref(),
        )
        .await?;
    let game_guard = disk_reconcile.game_lock(&game_id).lock_owned().await;
    disk_reconcile.ensure_core_ready_for_mutation(&game_id)?;
    let suppression = watcher
        .suppressor
        .suppress_paths(prepared.suppression_paths());
    let operation_guard = match op_lock
        .acquire_prepared_operation(|| {
            disk_reconcile.ensure_core_ready_for_mutation(&game_id)?;
            prepared.prepare()?;
            Ok(crate::modules::mutation::journal::OperationPlan::new(
                crate::modules::mutation::api::FOLDER_CREATE_OPERATION_KIND,
                &game_id,
                vec![prepared.journal_step()?],
            )
            .with_source_epoch(prepared.source_epoch().to_string()))
        })
        .await
    {
        Ok(guard) => guard,
        Err(error) => {
            return match prepared.rollback() {
                Ok(()) => Err(error),
                Err(rollback) => Err(AppError::Io(format!(
                    "{error}; object create staging cleanup failed: {rollback}"
                ))),
            };
        }
    };
    let mutation_lease = match crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskMutationLease::from_ready_durable_guard(
        disk_reconcile.inner(),
        &game_id,
        game_guard,
        operation_guard,
    ) {
        Ok(lease) => lease,
        Err(error) => {
            prepared.rollback()?;
            return Err(error);
        }
    };
    if let Err(error) = prepared.promote() {
        let error = rollback_object_create(
            &app,
            pool.inner(),
            &game_id,
            mutation_lease,
            &prepared,
            None,
            error,
        )
        .await;
        drop(suppression);
        return Err(error);
    }
    if let Err(error) = mutation_lease.mark_step_applied(0) {
        let error = rollback_object_create(
            &app,
            pool.inner(),
            &game_id,
            mutation_lease,
            &prepared,
            None,
            error,
        )
        .await;
        drop(suppression);
        return Err(error);
    }
    let target_pins = match prepared.pin_target() {
        Ok(pins) => pins,
        Err(error) => {
            return Err(rollback_object_create(
                &app,
                pool.inner(),
                &game_id,
                mutation_lease,
                &prepared,
                None,
                error,
            )
            .await);
        }
    };
    let result = crate::modules::catalog::application::objects::mutate::create_object_cmd_inner_with_outcome(
        pool.inner(),
        input,
        prepared_thumbnail,
        Some(&prepared),
    )
    .await;
    match result {
        Ok(outcome) => {
            let reconcile = match reconcile_object_create(
                &app,
                pool.inner(),
                &game_id,
                &prepared,
                &outcome.id,
                &mutation_lease,
            )
            .await
            {
                Ok(result) => result,
                Err(error) => {
                    drop(target_pins);
                    let error = rollback_object_create(
                        &app,
                        pool.inner(),
                        &game_id,
                        mutation_lease,
                        &prepared,
                        Some(&outcome),
                        error,
                    )
                    .await;
                    drop(suppression);
                    return Err(error);
                }
            };
            mutation_lease.mark_db_committed()?;
            mutation_lease.commit()?;
            let sync_warning = crate::modules::reconciliation::api::disk_reconcile::emit::settle_committed_reconcile(Ok(reconcile)).sync_warning;
            drop(suppression);
            let _ = crate::modules::history::api::record_best_effort(
                pool.inner(),
                crate::modules::history::api::NewHistoryRecord::info_only(
                    game_id,
                    crate::modules::history::api::HistoryCategory::Classification,
                    "object-create",
                    format!("Created object '{}'", outcome.id),
                )
                .with_params(serde_json::json!({ "object_id": outcome.id }).to_string()),
            )
            .await;
            Ok(CreateObjectResult {
                id: outcome.id,
                sync_warning,
            })
        }
        Err(error) => {
            drop(target_pins);
            let error = rollback_object_create(
                &app,
                pool.inner(),
                &game_id,
                mutation_lease,
                &prepared,
                None,
                error,
            )
            .await;
            drop(suppression);
            Err(error)
        }
    }
}

#[tauri::command]
#[specta::specta]
pub async fn update_object_cmd(
    id: String,
    updates: UpdateObjectInput,
    pool: State<'_, sqlx::SqlitePool>,
    app: tauri::AppHandle,
    disk_reconcile_state: State<
        '_,
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    >,
) -> Result<(), AppError> {
    let (game_id, folder_path) =
        crate::modules::catalog::adapters::sqlite::object::get_game_id_and_folder_path(
            pool.inner(),
            &id,
        )
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Object not found: {id}")))?;
    let folder_path =
        folder_path.ok_or_else(|| AppError::NotFound(format!("Object folder not found: {id}")))?;
    let preflight_paths = [absolute_object_path(pool.inner(), &game_id, &folder_path).await?];
    crate::modules::reconciliation::api::disk_reconcile::emit::ensure_mutation_preflight_for_paths(
        &app,
        pool.inner(),
        &game_id,
        Some(&preflight_paths),
    )
    .await?;
    let touches_aliases = updates.custom_skins.is_some();
    let touches_skin_hashes = updates.hash_db.is_some() || updates.custom_skins.is_some();
    let game_lock = disk_reconcile_state.game_lock(&game_id);
    let game_guard = game_lock.lock().await;
    disk_reconcile_state.ensure_core_ready_for_mutation(&game_id)?;
    crate::modules::catalog::application::objects::mutate::update_object(&pool, &id, &updates)
        .await?;
    drop(game_guard);

    // The MasterDB is cached parsed, with user aliases already folded in, so an
    // edited alias would otherwise not reach the matcher until a restart.
    if touches_aliases {
        crate::modules::workspace::api::scanner::master_db::MasterDbCache::invalidate(&app).await;
    }
    if touches_skin_hashes {
        if let Ok(Some(mods_path)) =
            crate::modules::games::api::sqlite::game::get_mod_path(pool.inner(), &game_id).await
        {
            let pool_clone = pool.inner().clone();
            let game_id_clone = game_id.clone();
            let object_id_clone = id.clone();
            let mods_root = std::path::PathBuf::from(mods_path);
            let _ = crate::modules::library::api::ini::skin_inference::reinfer_auto_target_skins_for_object(
                &pool_clone,
                &game_id_clone,
                &object_id_clone,
                &mods_root,
                None,
            )
            .await;
        }
    }
    let _ = crate::modules::history::api::record_best_effort(
        pool.inner(),
        crate::modules::history::api::NewHistoryRecord::info_only(
            game_id,
            crate::modules::history::api::HistoryCategory::Classification,
            "object-update",
            format!("Updated object '{id}'"),
        )
        .with_params(serde_json::json!({ "object_id": id }).to_string()),
    )
    .await;
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn delete_object_cmd(
    id: String,
    force: bool,
    app: tauri::AppHandle,
    state: State<'_, crate::modules::workspace::api::scanner::watcher::WatcherState>,
    disk_reconcile: State<
        '_,
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    >,
    op_lock: State<'_, crate::modules::mutation::coordinator::MutationCoordinator>,
    recovery_id: Option<String>,
) -> Result<
    crate::modules::reconciliation::api::disk_reconcile::types::CommittedMutationResult,
    AppError,
> {
    let pool = app.state::<sqlx::SqlitePool>();
    let (game_id, folder_path) =
        crate::modules::catalog::adapters::sqlite::object::get_game_id_and_folder_path(
            pool.inner(),
            &id,
        )
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Object not found: {id}")))?;
    let folder_path =
        folder_path.ok_or_else(|| AppError::NotFound(format!("Object folder not found: {id}")))?;
    let preflight_paths = [absolute_object_path(pool.inner(), &game_id, &folder_path).await?];
    crate::modules::reconciliation::api::disk_reconcile::emit::ensure_mutation_preflight_for_paths(
        &app,
        pool.inner(),
        &game_id,
        Some(&preflight_paths),
    )
    .await?;
    let game_guard = disk_reconcile.game_lock(&game_id).lock_owned().await;
    disk_reconcile.ensure_core_ready_for_mutation(&game_id)?;
    let prepared = crate::modules::catalog::application::objects::mutate::prepare_object_delete(
        pool.inner(),
        &id,
        force,
    )
    .await?;
    let Some(prepared) = prepared else {
        let operation_guard = op_lock.acquire_nested_operation_lock().await?;
        disk_reconcile.ensure_core_ready_for_mutation(&game_id)?;
        let lease = MutationLease::from_reconcile_guard(game_guard, operation_guard);
        let settlement = crate::modules::reconciliation::api::disk_reconcile::emit::settle_committed_reconcile(
            crate::modules::reconciliation::api::disk_reconcile::emit::run_full_internal_disk_reconcile_under_lease(
                &app,
                pool.inner(),
                &game_id,
                &lease,
            )
            .await,
        );
        return Ok(
            crate::modules::reconciliation::api::disk_reconcile::types::CommittedMutationResult {
                sync_warning: settlement.sync_warning,
            },
        );
    };
    let operation_guard = op_lock
        .acquire_operation(crate::modules::mutation::journal::OperationPlan::new(
            "object-delete",
            &game_id,
            vec![prepared.journal_step()],
        ))
        .await?;
    let mutation_lease = crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskMutationLease::from_ready_durable_guard(
        disk_reconcile.inner(),
        &game_id,
        game_guard,
        operation_guard,
    )?;
    let suppression = state
        .suppressor
        .suppress_paths(prepared.suppression_paths());
    if let Some(id) = &recovery_id {
        if let Err(error) =
            crate::modules::system::api::validate_file_lock_recovery(id, prepared.source_path())
        {
            mutation_lease.abort_unapplied()?;
            return Err(error);
        }
    }
    if let Err(error) = prepared.execute_with_retry(&state).await {
        let error = rollback_object_delete(
            &app,
            pool.inner(),
            &game_id,
            mutation_lease,
            &prepared,
            &state,
            error,
        )
        .await;
        drop(suppression);
        return Err(error);
    }
    if let Err(error) = mutation_lease.mark_step_applied(0) {
        let error = rollback_object_delete(
            &app,
            pool.inner(),
            &game_id,
            mutation_lease,
            &prepared,
            &state,
            error,
        )
        .await;
        drop(suppression);
        return Err(error);
    }
    if let Err(error) =
        reconcile_object_delete(&app, pool.inner(), &game_id, &prepared, &mutation_lease).await
    {
        let error = rollback_object_delete(
            &app,
            pool.inner(),
            &game_id,
            mutation_lease,
            &prepared,
            &state,
            error,
        )
        .await;
        drop(suppression);
        return Err(error);
    }
    mutation_lease.mark_db_committed()?;
    mutation_lease.commit()?;
    drop(suppression);
    let sync_warning = prepared.finalize().err().map(|error| {
        crate::modules::reconciliation::api::disk_reconcile::types::CommittedMutationSyncWarning {
            kind: crate::modules::reconciliation::api::disk_reconcile::types::CommittedMutationSyncWarningKind::CleanupPending,
            message: error.to_string(),
        }
    });
    let _ = crate::modules::history::api::record_best_effort(
        pool.inner(),
        crate::modules::history::api::NewHistoryRecord::info_only(
            game_id,
            crate::modules::history::api::HistoryCategory::Delete,
            "delete-object",
            format!("Deleted object {folder_path}"),
        )
        .with_params(serde_json::json!({ "object_id": id, "folder": folder_path }).to_string()),
    )
    .await;
    Ok(
        crate::modules::reconciliation::api::disk_reconcile::types::CommittedMutationResult {
            sync_warning,
        },
    )
}

#[cfg(test)]
#[path = "tests/object_cmds_tests.rs"]
mod tests;
