use crate::modules::library::application::mods::metadata;
use crate::modules::mutation::coordinator::MutationCoordinator;
use crate::modules::reconciliation::api::disk_reconcile::emit::{
    require_applied_reconcile, settle_committed_reconcile,
};
use crate::modules::settings::api::config::ConfigService;
use crate::modules::workspace::api::scanner::watcher::WatcherState;
use crate::shared::errors::AppError;

#[specta::specta]
#[tauri::command]
pub async fn suggest_random_mods(
    config: tauri::State<'_, ConfigService>,
    pool: tauri::State<'_, sqlx::SqlitePool>,
    mut input: metadata::SuggestRandomModsInput,
) -> Result<Vec<metadata::RandomModProposal>, AppError> {
    let safe_mode_active = config
        .get_settings()
        .safety
        .runtime_safe_mode_for(&input.game_id);
    if safe_mode_active {
        input.safety_filter = metadata::RandomizerSafetyFilter::Safe;
    }
    metadata::suggest_random_mods_for_mode(pool.inner(), &input, safe_mode_active).await
}

#[specta::specta]
#[tauri::command]
pub async fn preview_randomized_loadout(
    config: tauri::State<'_, ConfigService>,
    pool: tauri::State<'_, sqlx::SqlitePool>,
    mut input: metadata::PreviewRandomizedLoadoutInput,
) -> Result<metadata::RandomizedLoadoutPreview, AppError> {
    if config
        .get_settings()
        .safety
        .runtime_safe_mode_for(&input.game_id)
    {
        input.safety_filter = metadata::RandomizerSafetyFilter::Safe;
    }
    metadata::preview_randomized_loadout(config.inner(), pool.inner(), &input).await
}

#[specta::specta]
#[tauri::command]
#[allow(clippy::too_many_arguments)] // Tauri boundary: injected runtime services plus the batch payload.
pub async fn apply_randomized_loadout(
    app: tauri::AppHandle,
    config: tauri::State<'_, ConfigService>,
    pool: tauri::State<'_, sqlx::SqlitePool>,
    watcher: tauri::State<'_, WatcherState>,
    disk_reconcile_state: tauri::State<
        '_,
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    >,
    op_lock: tauri::State<'_, MutationCoordinator>,
    mut input: metadata::ApplyRandomizedLoadoutInput,
) -> Result<metadata::ApplyRandomizedLoadoutResult, AppError> {
    if config
        .get_settings()
        .safety
        .runtime_safe_mode_for(&input.game_id)
    {
        input.safety_filter = metadata::RandomizerSafetyFilter::Safe;
    }
    let _admission = crate::modules::mutation::api::admit_immutable_mutation(
        &input.game_id,
        crate::modules::mutation::api::ImmutableMutationKind::RandomizerApply,
    )?;
    let root = config.require_mods_root(&input.game_id)?;
    let root_proof = crate::platform::fs::file_utils::FilesystemIdentityProof::capture(&root)?;
    let preflight = crate::modules::reconciliation::api::disk_reconcile::emit::mutation_preflight_report_for_paths(
        &app,
        pool.inner(),
        &input.game_id,
        None,
    )
    .await?;
    let game_guard = disk_reconcile_state
        .game_lock(&input.game_id)
        .lock_owned()
        .await;
    disk_reconcile_state.ensure_core_ready_for_mutation(&input.game_id)?;
    root_proof.validate(&root)?;
    root_proof.validate(&config.require_mods_root(&input.game_id)?)?;
    let preview_input = metadata::PreviewRandomizedLoadoutInput {
        game_id: input.game_id.clone(),
        mod_ids: input.mod_ids.clone(),
        safety_filter: input.safety_filter,
        scope: input.scope.clone(),
        vanilla_object_ids: input.vanilla_object_ids.clone(),
    };
    let preview =
        metadata::preview_randomized_loadout(config.inner(), pool.inner(), &preview_input).await?;
    if preview.fingerprint != input.preview_fingerprint {
        return Err(AppError::Validation(
            "The randomizer review is stale. Review changes again before applying.".to_string(),
        ));
    }
    let safe_mode_active = config
        .get_settings()
        .safety
        .runtime_safe_mode_for(&input.game_id);
    let target_paths =
        metadata::validate_randomized_loadout_for_mode(pool.inner(), &input, safe_mode_active)
            .await?;
    let exclusive_object_ids = preview
        .items
        .iter()
        .filter(|item| item.mode == metadata::RandomizerLoadoutMode::Exclusive)
        .map(|item| item.object_id.clone())
        .collect::<std::collections::HashSet<_>>();

    let backup = if let Some(backup) = input.backup.as_ref() {
        let name = backup.collection_name.trim();
        if name.is_empty() {
            return Err(AppError::Validation(
                "A backup collection name is required".to_string(),
            ));
        }
        let _backup_guard = op_lock
            .acquire_exempt(
                crate::modules::mutation::coordinator::MutationExemption::CollectionMetadata,
            )
            .await?;
        let snapshot = crate::modules::collections::api::collection::snapshot_live_state_passively(
            pool.inner(),
            &input.game_id,
            name,
        )
        .await
        .map_err(|error| AppError::Validation(error.to_string()))?;
        Some(metadata::RandomizedLoadoutBackupResult {
            collection_id: snapshot.collection_id,
            collection_name: snapshot.collection_name,
            reused: !snapshot.created,
        })
    } else {
        None
    };

    let prepared =
        crate::modules::workspace::api::workspace::switch::prepare_randomized_loadout_switch(
            config.inner(),
            pool.inner(),
            &input.game_id,
            &target_paths,
            &exclusive_object_ids,
        )
        .await?;
    let planned_renames = prepared.journal_steps();
    let preflight_paths = planned_renames
        .iter()
        .flat_map(|(_, old_path, new_path)| {
            [
                old_path.to_string_lossy().into_owned(),
                new_path.to_string_lossy().into_owned(),
            ]
        })
        .collect::<Vec<_>>();
    if crate::modules::reconciliation::api::disk_reconcile::emit::conflicts_intersect_paths(
        &preflight.folder_conflicts,
        &preflight_paths,
    ) {
        return Err(
            crate::modules::reconciliation::api::disk_reconcile::emit::folder_conflict_mutation_error(),
        );
    }
    let journal_steps = planned_renames
        .into_iter()
        .map(|(sequence, old_path, new_path)| {
            let identity =
                crate::platform::fs::file_utils::FilesystemIdentityProof::capture(&old_path)?;
            Ok(
                crate::modules::mutation::api::PlannedStep::rename(sequence, old_path, new_path)
                    .with_expected_identity(Some(identity.identity().to_string())),
            )
        })
        .collect::<Result<Vec<_>, AppError>>()?;
    let original_recovery_scope =
        crate::modules::mutation::api::original_file_lock_scope(&journal_steps)?;
    if journal_steps.is_empty() {
        let _guard = op_lock
            .acquire_exempt(
                crate::modules::mutation::coordinator::MutationExemption::WorkspaceConfiguration,
            )
            .await?;
        let result = prepared.execute(&app, &watcher).await?;
        let history_warning =
            crate::modules::library::adapters::sqlite::mods::record_randomizer_history(
                pool.inner(),
                &input.game_id,
                &preview
                    .items
                    .iter()
                    .filter(|item| !item.is_vanilla)
                    .map(|item| (item.object_id.clone(), item.selected_mod_id.clone()))
                    .collect::<Vec<_>>(),
            )
            .await
            .err()
            .map(|error| {
                format!("Loadout was applied, but anti-repeat history was not saved: {error}")
            });
        return Ok(metadata::ApplyRandomizedLoadoutResult {
            impact: result.impact,
            backup,
            sync_warning: result.sync_warning,
            history_warning,
        });
    }

    let operation_guard = op_lock
        .acquire_operation(
            crate::modules::mutation::api::OperationPlan::new(
                "randomized-loadout",
                input.game_id.clone(),
                journal_steps,
            )
            .with_source_epoch(root_proof.identity().to_string()),
        )
        .await?;
    let mutation_lease = crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskMutationLease::from_ready_durable_guard(
        disk_reconcile_state.inner(),
        &input.game_id,
        game_guard,
        operation_guard,
    )?;
    if let Err(error) = root_proof
        .validate(&root)
        .and_then(|()| root_proof.validate(&config.require_mods_root(&input.game_id)?))
    {
        mutation_lease.abort_unapplied()?;
        return Err(error);
    }
    let result = match prepared.execute_with_outcome(&app, &watcher).await {
        Ok(result) => result,
        Err(
            crate::modules::workspace::api::workspace::switch::PreparedWorkspaceExecutionError::Apply(error),
        ) => {
            for (sequence, _, _) in prepared.journal_steps() {
                mutation_lease.mark_step_rolled_back(sequence)?;
            }
            mutation_lease.begin_rollback()?;
            mutation_lease.finish_rollback()?;
            return Err(crate::modules::system::api::bind_file_lock_scope(error, &original_recovery_scope));
        }
        Err(
            crate::modules::workspace::api::workspace::switch::PreparedWorkspaceExecutionError::Compensation(error),
        ) => {
            mutation_lease.fail(format!(
                "Randomized loadout compensation failed; workspace requires recovery: {error}"
            ))?;
            return Err(error);
        }
    };
    for (sequence, _, _) in prepared.journal_steps() {
        mutation_lease.mark_step_applied(sequence)?;
    }
    match crate::modules::reconciliation::api::disk_reconcile::emit::run_full_internal_disk_reconcile_under_lease(
        &app,
        pool.inner(),
        &input.game_id,
        &mutation_lease,
    )
    .await
    .and_then(require_applied_reconcile)
    {
        Ok(reconcile) => {
            mutation_lease.mark_db_committed()?;
            mutation_lease.commit()?;
            crate::modules::automation::api::hotkeys::deferred_reload::mark_pending_reload_if_enabled(
                &app,
                &input.game_id,
            );
            let history_warning = crate::modules::library::adapters::sqlite::mods::record_randomizer_history(
                pool.inner(),
                &input.game_id,
                &preview.items.iter().filter(|item| !item.is_vanilla).map(|item| (item.object_id.clone(), item.selected_mod_id.clone())).collect::<Vec<_>>(),
            ).await.err().map(|error| format!("Loadout was applied, but anti-repeat history was not saved: {error}"));
            let steps: Vec<crate::modules::history::api::NewHistoryStep> = prepared
                .journal_steps()
                .into_iter()
                .enumerate()
                .map(|(idx, (_, old_path, new_path))| crate::modules::history::api::NewHistoryStep {
                    sequence: idx as u32,
                    step_kind: "toggle_prefix".to_string(),
                    target_scope: "mod".to_string(),
                    old_path: Some(old_path.to_string_lossy().into_owned()),
                    new_path: Some(new_path.to_string_lossy().into_owned()),
                    quarantine_path: None,
                    expected_identity: None,
                    before_json: None,
                    after_json: None,
                })
                .collect();
            if !steps.is_empty() {
                let count = steps.len();
                let _ = crate::modules::history::api::record_best_effort(
                    pool.inner(),
                    crate::modules::history::api::NewHistoryRecord::undoable(
                        input.game_id.clone(),
                        crate::modules::history::api::HistoryCategory::Toggle,
                        "apply-randomized-loadout",
                        format!("Applied randomized loadout ({count} changed)"),
                    )
                    .with_params(serde_json::json!({ "count": count }).to_string())
                    .with_source_epoch(Some(root_proof.identity().to_string()))
                    .with_steps(steps),
                )
                .await;
            }
            Ok(metadata::ApplyRandomizedLoadoutResult {
                impact: result.impact,
                backup,
                sync_warning: settle_committed_reconcile(Ok(reconcile)).sync_warning,
                history_warning,
            })
        }
        Err(error) => {
            mutation_lease.begin_rollback()?;
            if let Err(rollback_error) = prepared.rollback(&watcher).await {
                let combined = format!("{error}; randomized loadout rollback failed: {rollback_error}");
                mutation_lease.fail(combined.clone())?;
                return Err(AppError::Io(combined));
            }
            for (sequence, _, _) in prepared.journal_steps() {
                mutation_lease.mark_step_rolled_back(sequence)?;
            }
            if let Err(rollback_reconcile_error) = crate::modules::reconciliation::api::disk_reconcile::emit::run_full_internal_disk_reconcile_under_lease(
                &app,
                pool.inner(),
                &input.game_id,
                &mutation_lease,
            )
            .await.and_then(require_applied_reconcile) {
                let combined = format!(
                    "{error}; randomized loadout rollback projection failed: {rollback_reconcile_error}"
                );
                mutation_lease.fail(combined.clone())?;
                return Err(AppError::Io(combined));
            }
            mutation_lease.finish_rollback()?;
            Err(error)
        }
    }
}
