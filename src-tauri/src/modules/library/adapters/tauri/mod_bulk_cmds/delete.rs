use super::*;

#[allow(clippy::too_many_arguments)]
pub(crate) async fn bulk_delete_mods_from_snapshot(
    app: AppHandle,
    config: State<'_, ConfigService>,
    pool: tauri::State<'_, sqlx::SqlitePool>,
    state: tauri::State<'_, WatcherState>,
    disk_reconcile: State<
        '_,
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    >,
    op_lock: State<'_, MutationCoordinator>,
    cancel_state: State<'_, BulkCancelState>,
    game_id: String,
    paths: Vec<String>,
    operation_id: String,
    expected_identities: Vec<(String, String)>,
) -> Result<bulk::BulkResult, AppError> {
    bulk_delete_mods_impl(
        app,
        config,
        pool,
        state,
        disk_reconcile,
        op_lock,
        cancel_state,
        game_id,
        paths,
        operation_id,
        Some(expected_identities),
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn bulk_delete_mods_impl(
    app: AppHandle,
    config: State<'_, ConfigService>,
    pool: tauri::State<'_, sqlx::SqlitePool>,
    state: tauri::State<'_, WatcherState>,
    disk_reconcile: State<
        '_,
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    >,
    op_lock: State<'_, MutationCoordinator>,
    cancel_state: State<'_, BulkCancelState>,
    game_id: String,
    paths: Vec<String>,
    operation_id: String,
    expected_identities: Option<Vec<(String, String)>>,
) -> Result<bulk::BulkResult, AppError> {
    validate_bulk_size(&paths)?;
    let cancellation = cancel_state.register(&operation_id)?;
    // Required, like `delete_mod`: it names the mods root the paths must sit
    // inside, and the game whose index rows may be pruned. Optional, it let a
    // caller skip containment entirely.
    let (validated, stale_paths) =
        crate::platform::fs::guard::validate_mod_toggle_paths(&config, &game_id, &paths)?;
    let (validated, overlapping_paths) = normalize_toggle_paths(validated);
    let _admission = crate::modules::mutation::api::admit_immutable_mutation(
        &game_id,
        crate::modules::mutation::api::ImmutableMutationKind::StructuralMutation,
    )?;
    let source_proofs = validated
        .iter()
        .map(|folder| crate::platform::fs::file_utils::FilesystemIdentityProof::capture(folder))
        .collect::<Result<Vec<_>, _>>()?;
    let root = config
        .mods_root_for(&game_id)
        .ok_or_else(|| AppError::NotFound("Game mods path not found".into()))?;
    let root_proof = crate::platform::fs::file_utils::FilesystemIdentityProof::capture(&root)?;
    let mut preflight_failures = stale_paths
        .into_iter()
        .map(|(path, error)| bulk::BulkActionError { path, error })
        .collect::<Vec<_>>();
    preflight_failures.extend(overlapping_paths);
    if validated.is_empty() {
        return Ok(
            bulk::BulkResult::new(Vec::new(), preflight_failures).with_execution_state(false, 0, 0)
        );
    }
    let preflight_paths = validated
        .iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    crate::modules::reconciliation::api::disk_reconcile::emit::ensure_mutation_preflight_for_paths(
        &app,
        pool.inner(),
        &game_id,
        Some(&preflight_paths),
    )
    .await?;

    let game_guard = acquire_snapshot_game_guard(
        disk_reconcile.inner(),
        &game_id,
        expected_identities.as_deref(),
    )
    .await?;
    root_proof.validate(
        &config
            .mods_root_for(&game_id)
            .ok_or_else(|| AppError::NotFound("Game mods path not found".into()))?,
    )?;
    root_proof.validate(&root)?;
    for (folder, proof) in validated.iter().zip(&source_proofs) {
        proof.validate(folder)?;
    }
    let prepared = bulk::prepare_bulk_delete(&validated)?;
    let planned_sequences = prepared
        .journal_steps()
        .into_iter()
        .map(|(sequence, _, _, _)| sequence)
        .collect::<Vec<_>>();
    let journal_steps = prepared
        .journal_steps()
        .into_iter()
        .map(|(sequence, source, quarantine, expected_identity)| {
            crate::modules::mutation::api::PlannedStep::rename(sequence, source, quarantine)
                .with_expected_identity(Some(expected_identity))
        })
        .collect();
    let operation_guard = op_lock
        .acquire_operation(
            crate::modules::mutation::api::OperationPlan::new(
                "bulk-delete",
                game_id.clone(),
                journal_steps,
            )
            .with_source_epoch(root_proof.identity().to_string()),
        )
        .await?;
    let mutation_lease = crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskMutationLease::from_ready_durable_guard(
        disk_reconcile.inner(),
        &game_id,
        game_guard,
        operation_guard,
    )?;
    if let Err(error) = root_proof
        .validate(&root)
        .and_then(|()| {
            root_proof.validate(
                &config
                    .mods_root_for(&game_id)
                    .ok_or_else(|| AppError::NotFound("Game mods path not found".into()))?,
            )
        })
        .and_then(|()| {
            validated
                .iter()
                .zip(&source_proofs)
                .try_for_each(|(path, proof)| proof.validate(path))
        })
    {
        mutation_lease.abort_unapplied()?;
        return Err(error);
    }
    let mut execution = bulk::execute_prepared_bulk_delete(
        &app,
        &state,
        &prepared,
        cancellation.flag(),
        &operation_id,
    )
    .await;
    append_preflight_failures(&mut execution.result, preflight_failures);
    let applied_sequences = execution
        .applied_sequences
        .iter()
        .copied()
        .collect::<HashSet<_>>();
    let settlements = planned_sequences
        .iter()
        .map(|sequence| {
            let settlement = if applied_sequences.contains(sequence) {
                StepSettlement::Applied
            } else {
                StepSettlement::Skipped
            };
            (*sequence, settlement)
        })
        .collect::<Vec<_>>();
    mutation_lease.settle_steps(&settlements)?;
    if execution.applied_sequences.is_empty() {
        mutation_lease.begin_rollback()?;
        mutation_lease.finish_rollback()?;
        return Ok(execution.result);
    }
    let changed_paths = prepared
        .journal_steps()
        .into_iter()
        .filter(|(sequence, _, _, _)| applied_sequences.contains(sequence))
        .flat_map(|(_, source, quarantine, _)| {
            [
                source.to_string_lossy().into_owned(),
                quarantine.to_string_lossy().into_owned(),
            ]
        })
        .collect();
    let reconcile = crate::modules::reconciliation::api::disk_reconcile::emit::run_deferred_internal_disk_reconcile_with_path_hints_under_lease(
        &app,
        pool.inner(),
        &game_id,
        changed_paths,
        Vec::new(),
        &mutation_lease,
    )
    .await
    .and_then(require_applied_reconcile);
    let reconcile = match reconcile {
        Ok(reconcile) => reconcile,
        Err(error) => {
            mutation_lease.begin_rollback()?;
            if let Err(rollback_error) =
                bulk::rollback_prepared_bulk_delete(&state, &prepared, &execution.applied_sequences)
                    .await
            {
                let combined = format!("{error}; bulk delete rollback failed: {rollback_error}");
                mutation_lease.fail(combined.clone())?;
                return Err(AppError::Io(combined));
            }
            let rolled_back_settlements = execution
                .applied_sequences
                .iter()
                .map(|sequence| (*sequence, StepSettlement::RolledBack))
                .collect::<Vec<_>>();
            mutation_lease.settle_steps(&rolled_back_settlements)?;
            if let Err(rollback_reconcile_error) = crate::modules::reconciliation::api::disk_reconcile::emit::run_full_internal_disk_reconcile_under_lease(
                &app,
                pool.inner(),
                &game_id,
                &mutation_lease,
            )
            .await.and_then(require_applied_reconcile) {
                let combined =
                    format!("{error}; rollback projection failed: {rollback_reconcile_error}");
                mutation_lease.fail(combined.clone())?;
                return Err(AppError::Io(combined));
            }
            mutation_lease.finish_rollback()?;
            return Err(error);
        }
    };
    execution.result.sync_warning =
        crate::modules::reconciliation::api::disk_reconcile::emit::settle_committed_reconcile(Ok(
            reconcile.clone(),
        ))
        .sync_warning;
    mutation_lease.mark_db_committed()?;
    mutation_lease.commit()?;
    let generation = crate::modules::reconciliation::api::enqueue_runtime_sync_scoped(
        &app,
        pool.inner(),
        &game_id,
        crate::modules::reconciliation::api::RuntimeSyncCause::EffectiveModsChanged,
        crate::modules::reconciliation::api::runtime_sync_request_for_roots(
            &reconcile.changed_roots,
        ),
    );
    execution.result.runtime_sync_generation = Some(generation);
    execution
        .result
        .collection_impact
        .merge(reconcile.collection_reference_impact);
    if let Err(error) = bulk::finalize_prepared_bulk_delete(&prepared, &execution.applied_sequences)
    {
        if let Some(warning) = &mut execution.result.sync_warning {
            warning.message = format!("{}; cleanup pending: {error}", warning.message);
        } else {
            execution.result.sync_warning = Some(
                crate::modules::reconciliation::api::disk_reconcile::types::CommittedMutationSyncWarning {
                kind: crate::modules::reconciliation::api::disk_reconcile::types::CommittedMutationSyncWarningKind::CleanupPending,
                message: error.to_string(),
                },
            );
        }
    }
    let deleted_sources: Vec<std::path::PathBuf> = prepared
        .journal_steps()
        .into_iter()
        .filter(|(seq, _, _, _)| applied_sequences.contains(seq))
        .map(|(_, src, _, _)| src)
        .collect();
    let safety_by_rel: std::collections::HashMap<String, (bool, String)> =
        crate::modules::history::api::lookup_mod_safety_for_paths(
            pool.inner(),
            &game_id,
            &root,
            &deleted_sources,
        )
        .await
        .into_iter()
        .map(|(rel, safe, src)| (rel, (safe, src)))
        .collect();
    let delete_steps: Vec<crate::modules::history::api::NewHistoryStep> = prepared
        .journal_steps()
        .into_iter()
        .filter(|(seq, _, _, _)| applied_sequences.contains(seq))
        .enumerate()
        .map(|(idx, (_, source, quarantine, expected_identity))| {
            let rel_key = source
                .strip_prefix(&root)
                .ok()
                .map(|p| p.to_string_lossy().replace('\\', "/").to_ascii_lowercase())
                .unwrap_or_default();
            let before_json = safety_by_rel.get(&rel_key).map(|(is_safe, src)| {
                serde_json::json!({ "is_safe": is_safe, "safety_source": src }).to_string()
            });
            crate::modules::history::api::NewHistoryStep {
                sequence: idx as u32,
                step_kind: "move_to_recycle_bin".to_string(),
                target_scope: "mod".to_string(),
                old_path: Some(source.to_string_lossy().into_owned()),
                new_path: None,
                quarantine_path: Some(quarantine.to_string_lossy().into_owned()),
                expected_identity: Some(expected_identity),
                before_json,
                after_json: None,
            }
        })
        .collect();
    if !delete_steps.is_empty() {
        let count = delete_steps.len();
        execution.result.history_id = crate::modules::history::api::record_best_effort(
            pool.inner(),
            crate::modules::history::api::NewHistoryRecord::undoable(
                game_id.clone(),
                crate::modules::history::api::HistoryCategory::Delete,
                "bulk-delete-mods",
                format!("Deleted {count} mod(s)"),
            )
            .with_params(serde_json::json!({ "count": count }).to_string())
            .with_source_epoch(Some(root_proof.identity().to_string()))
            .with_steps(delete_steps),
        )
        .await;
    }
    Ok(execution.result)
}
