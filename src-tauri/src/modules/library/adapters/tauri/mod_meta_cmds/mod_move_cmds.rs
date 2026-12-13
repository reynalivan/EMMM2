use super::mod_info_cmds::object_absolute_path;
use crate::modules::mutation::coordinator::MutationCoordinator;
use crate::modules::settings::application::config::ConfigService;
use crate::modules::workspace::application::scanner::watcher::WatcherState;
use crate::shared::errors::AppError;
use tauri::Manager;

#[derive(serde::Deserialize, specta::Type)]
pub struct MoveModsToObjectInput {
    pub game_id: String,
    pub folder_paths: Vec<String>,
    pub target_object_id: String,
    pub target_subpath: Option<String>,
    pub status: Option<String>,
}

#[specta::specta]
#[tauri::command]
pub async fn list_move_targets_for_object(
    pool: tauri::State<'_, sqlx::SqlitePool>,
    game_id: String,
    object_id: String,
) -> Result<
    Vec<crate::modules::library::application::mods::organizer_ext::WorkspaceMoveTarget>,
    AppError,
> {
    crate::modules::library::application::mods::organizer_ext::list_move_targets_for_object_service(
        pool.inner(),
        &game_id,
        &object_id,
    )
    .await
}

#[specta::specta]
#[tauri::command]
pub async fn move_mods_to_object(
    app: tauri::AppHandle,
    config: tauri::State<'_, ConfigService>,
    op_lock: tauri::State<'_, MutationCoordinator>,
    disk_reconcile_state: tauri::State<
        '_,
        crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState,
    >,
    watcher: tauri::State<'_, WatcherState>,
    input: MoveModsToObjectInput,
    recovery_ids: Option<Vec<String>>,
) -> Result<crate::modules::library::application::mods::bulk::BulkResult, AppError> {
    let state_owner = app.clone();
    let pool = state_owner.state::<sqlx::SqlitePool>();
    let expected_identities = recovery_ids
        .as_deref()
        .map(|ids| {
            crate::modules::system::api::file_lock_retry_identities(ids, &input.folder_paths)
        })
        .transpose()?;
    move_mods_to_object_impl(
        app,
        config,
        pool,
        op_lock,
        disk_reconcile_state,
        watcher,
        input,
        expected_identities,
        recovery_ids,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn move_mods_to_object_from_snapshot(
    app: tauri::AppHandle,
    config: tauri::State<'_, ConfigService>,
    pool: tauri::State<'_, sqlx::SqlitePool>,
    op_lock: tauri::State<'_, MutationCoordinator>,
    disk_reconcile_state: tauri::State<
        '_,
        crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState,
    >,
    watcher: tauri::State<'_, WatcherState>,
    input: MoveModsToObjectInput,
    expected_identities: Vec<(String, String)>,
) -> Result<crate::modules::library::application::mods::bulk::BulkResult, AppError> {
    move_mods_to_object_impl(
        app,
        config,
        pool,
        op_lock,
        disk_reconcile_state,
        watcher,
        input,
        Some(expected_identities),
        None,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn move_mods_to_object_impl(
    app: tauri::AppHandle,
    config: tauri::State<'_, ConfigService>,
    pool: tauri::State<'_, sqlx::SqlitePool>,
    op_lock: tauri::State<'_, MutationCoordinator>,
    disk_reconcile_state: tauri::State<
        '_,
        crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState,
    >,
    watcher: tauri::State<'_, WatcherState>,
    input: MoveModsToObjectInput,
    expected_identities: Option<Vec<(String, String)>>,
    recovery_ids: Option<Vec<String>>,
) -> Result<crate::modules::library::application::mods::bulk::BulkResult, AppError> {
    let _admission = crate::modules::mutation::api::admit_immutable_mutation(
        &input.game_id,
        crate::modules::mutation::api::ImmutableMutationKind::StructuralMutation,
    )?;
    let folders =
        crate::platform::fs::guard::validate_paths(&config, &input.game_id, &input.folder_paths)?;
    let source_proofs = folders
        .iter()
        .map(|folder| crate::platform::fs::file_utils::FilesystemIdentityProof::capture(folder))
        .collect::<Result<Vec<_>, _>>()?;
    let root = config
        .mods_root_for(&input.game_id)
        .ok_or_else(|| AppError::NotFound("Game mods path not found".into()))?;
    let root_proof = crate::platform::fs::file_utils::FilesystemIdentityProof::capture(&root)?;
    let mut preflight_paths = folders
        .iter()
        .map(|path| path.to_string_lossy().to_string())
        .collect::<Vec<_>>();
    preflight_paths
        .push(object_absolute_path(pool.inner(), &input.game_id, &input.target_object_id).await?);
    crate::modules::reconciliation::application::disk_reconcile::emit::ensure_mutation_preflight_for_paths(
        &app,
        pool.inner(),
        &input.game_id,
        Some(&preflight_paths),
    )
    .await?;
    let game_guard = disk_reconcile_state
        .game_lock(&input.game_id)
        .lock_owned()
        .await;
    disk_reconcile_state.ensure_core_ready_for_mutation(&input.game_id)?;
    root_proof.validate(&root)?;
    root_proof.validate(
        &config
            .mods_root_for(&input.game_id)
            .ok_or_else(|| AppError::NotFound("Game mods path not found".into()))?,
    )?;
    for (folder, proof) in folders.iter().zip(&source_proofs) {
        proof.validate(folder)?;
    }
    if let Some(expected_identities) = expected_identities.as_deref() {
        crate::modules::workspace::application::explorer::listing::validate_workspace_explorer_selection_identities(
            expected_identities,
        )?;
    }
    if let Some(ids) = recovery_ids.as_deref() {
        let paths = folders
            .iter()
            .map(|folder| folder.to_path_buf())
            .collect::<Vec<_>>();
        for id in ids {
            crate::modules::system::api::validate_file_lock_recovery_for_paths(id, &paths)?;
        }
    }
    let prepared =
        crate::modules::library::application::mods::organizer_move::prepare_move_mods_to_object(
            pool.inner(),
            crate::modules::library::application::mods::organizer_ext::MoveModsToObjectParams {
                game_id: &input.game_id,
                folder_paths: &folders,
                target_object_id: &input.target_object_id,
                target_subpath: input.target_subpath.as_deref(),
                status: input.status.as_deref(),
            },
        )
        .await?;
    let journal_steps = prepared.durable_journal_steps();
    let selected_original_sources = folders
        .iter()
        .zip(&source_proofs)
        .map(|(folder, proof)| (folder.to_path_buf(), proof.identity().to_string()))
        .collect::<Vec<_>>();
    let original_recovery_scope =
        crate::modules::mutation::api::original_file_lock_scope_with_selection(
            &journal_steps,
            &selected_original_sources,
        )?;
    if journal_steps.is_empty() {
        let _guard = op_lock
            .acquire_exempt(
                crate::modules::mutation::coordinator::MutationExemption::LibraryMetadata,
            )
            .await?;
        return Ok(
            crate::modules::library::application::mods::organizer_move::execute_prepared_move(
                &watcher, &prepared,
            )
            .await?
            .result,
        );
    }
    let operation_guard = op_lock
        .acquire_operation(
            crate::modules::mutation::api::OperationPlan::new(
                "organizer-move",
                input.game_id.clone(),
                journal_steps,
            )
            .with_source_epoch(root_proof.identity().to_string()),
        )
        .await?;
    let mutation_lease = crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskMutationLease::from_ready_durable_guard(
        disk_reconcile_state.inner(),
        &input.game_id,
        game_guard,
        operation_guard,
    )?;
    if let Err(error) = root_proof.validate(&root).and_then(|()| {
        root_proof
            .validate(
                &config
                    .mods_root_for(&input.game_id)
                    .ok_or_else(|| AppError::NotFound("Game mods path not found".into()))?,
            )
            .and_then(|()| {
                folders
                    .iter()
                    .zip(&source_proofs)
                    .try_for_each(|(path, proof)| proof.validate(path))
            })
            .and_then(|()| {
                if let Some(ids) = recovery_ids.as_deref() {
                    let paths = folders
                        .iter()
                        .map(|folder| folder.to_path_buf())
                        .collect::<Vec<_>>();
                    for id in ids {
                        crate::modules::system::api::validate_file_lock_recovery_for_paths(
                            id, &paths,
                        )?;
                        crate::modules::system::api::validate_file_lock_replay_scope(
                            id,
                            &original_recovery_scope,
                        )?;
                    }
                }
                Ok(())
            })
    }) {
        mutation_lease.abort_unapplied()?;
        return Err(error);
    }
    let organizer =
        match crate::modules::library::application::mods::organizer_move::execute_prepared_move(
            &watcher, &prepared,
        )
        .await
        {
            Ok(outcome) => outcome,
            Err(error) => {
                if !prepared.is_rolled_back() {
                    mutation_lease.fail(error.to_string())?;
                    return Err(error);
                }
                for (sequence, _, _) in prepared.journal_steps() {
                    mutation_lease.mark_step_rolled_back(sequence)?;
                }
                mutation_lease.begin_rollback()?;
                mutation_lease.finish_rollback()?;
                return Err(crate::modules::system::api::bind_file_lock_scope(
                    error,
                    &original_recovery_scope,
                ));
            }
        };
    for (sequence, _, _) in prepared.journal_steps() {
        mutation_lease.mark_step_applied(sequence)?;
    }
    let mut result = organizer.result;

    // Convergence: reconcile source and destination roots after the move.
    // The target root is included explicitly: a partial failure can leave a
    // folder already renamed under the target while its path is absent from
    // `success`, and reconciling only the sources would prune its row.
    let mut changed_paths = prepared.changed_paths();
    if let Some(target_obj) =
        crate::modules::catalog::adapters::sqlite::object::get_game_object_by_id(
            pool.inner(),
            &input.target_object_id,
        )
        .await?
    {
        if let Some(mods_path) = crate::modules::games::adapters::sqlite::game::get_mod_path(
            pool.inner(),
            &input.game_id,
        )
        .await?
        {
            changed_paths.push(
                std::path::Path::new(&mods_path)
                    .join(&target_obj.folder_path)
                    .to_string_lossy()
                    .to_string(),
            );
        }
    }
    // Quiet: the move's caller publishes its own refresh from the result.
    let reconcile = crate::modules::reconciliation::application::disk_reconcile::emit::run_internal_disk_reconcile_with_path_hints_under_lease(
            &app,
            pool.inner(),
            &input.game_id,
            changed_paths,
            organizer.path_hints,
            &mutation_lease,
        )
        .await;
    let settlement = match reconcile {
        Ok(reconcile) if reconcile.status.applied() => {
            mutation_lease.mark_db_committed()?;
            mutation_lease.commit()?;
            crate::modules::reconciliation::application::disk_reconcile::emit::settle_committed_reconcile(Ok(reconcile))
        }
        Ok(reconcile) => {
            let error = AppError::Io(format!(
                "Organizer reconcile requires attention: {:?}",
                reconcile.status
            ));
            mutation_lease.begin_rollback()?;
            if let Err(rollback_error) =
                crate::modules::library::application::mods::organizer_move::rollback_prepared_move(
                    &watcher, &prepared,
                )
                .await
            {
                let combined = format!("{error}; organizer rollback failed: {rollback_error}");
                mutation_lease.fail(combined.clone())?;
                return Err(AppError::Io(combined));
            }
            for (sequence, _, _) in prepared.journal_steps() {
                mutation_lease.mark_step_rolled_back(sequence)?;
            }
            crate::modules::reconciliation::application::disk_reconcile::emit::run_full_internal_disk_reconcile_under_lease(
                &app,
                pool.inner(),
                &input.game_id,
                &mutation_lease,
            )
            .await?;
            mutation_lease.finish_rollback()?;
            return Err(error);
        }
        Err(error) => {
            mutation_lease.begin_rollback()?;
            if let Err(rollback_error) =
                crate::modules::library::application::mods::organizer_move::rollback_prepared_move(
                    &watcher, &prepared,
                )
                .await
            {
                let combined = format!("{error}; organizer rollback failed: {rollback_error}");
                mutation_lease.fail(combined.clone())?;
                return Err(AppError::Io(combined));
            }
            for (sequence, _, _) in prepared.journal_steps() {
                mutation_lease.mark_step_rolled_back(sequence)?;
            }
            crate::modules::reconciliation::application::disk_reconcile::emit::run_full_internal_disk_reconcile_under_lease(
                &app,
                pool.inner(),
                &input.game_id,
                &mutation_lease,
            )
            .await?;
            mutation_lease.finish_rollback()?;
            return Err(error);
        }
    };
    if let Some(reconcile) = settlement.reconcile {
        result
            .collection_impact
            .merge(reconcile.collection_reference_impact);
        for update in reconcile.path_updates {
            if !result.path_rewrites.iter().any(|rewrite| {
                rewrite.old_path.eq_ignore_ascii_case(&update.from)
                    && rewrite.new_path.eq_ignore_ascii_case(&update.to)
            }) {
                result.path_rewrites.push(
                    crate::modules::workspace::domain::workspace::WorkspacePathRewrite {
                        old_path: update.from,
                        new_path: update.to,
                    },
                );
            }
        }
    }
    result.sync_warning = settlement.sync_warning;

    Ok(result)
}
