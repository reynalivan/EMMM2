use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) async fn bulk_toggle_mods_chunk(
    app: &AppHandle,
    config: &ConfigService,
    pool: &sqlx::SqlitePool,
    state: &WatcherState,
    disk_reconcile: &crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    op_lock: &MutationCoordinator,
    game_id: &str,
    paths: Vec<String>,
    enable: bool,
    operation_id: &str,
    source_epoch: &str,
    intent_revision: Option<u64>,
    chunk_index: usize,
    chunk_count: usize,
    admission_elapsed: std::time::Duration,
    command_started_at: Instant,
    expected_identities: Option<Vec<(String, String)>>,
    admission: &crate::modules::mutation::coordinator::IntentAdmission,
    storage_proof: Option<
        &crate::modules::reconciliation::api::disk_reconcile::orchestrator::ToggleStorageProof,
    >,
    cancel: &AtomicBool,
    retry_budget: &mut crate::platform::fs::retry::RetryBudget,
    telemetry: &Option<crate::modules::system::api::telemetry::TelemetrySink>,
) -> Result<
    (
        bulk::BulkResult,
        Vec<crate::modules::history::api::NewHistoryStep>,
    ),
    AppError,
> {
    let started_at = Instant::now();
    let diagnostics_enabled = config.get_settings().diagnostics.telemetry_enabled;
    let trace_enabled = cfg!(debug_assertions) || diagnostics_enabled;
    let mods_root = config
        .mods_root_for(game_id)
        .ok_or_else(|| AppError::NotFound("Game mods path not found".to_string()))?;
    // Containment failures reject the entire request. Stale folders are local
    // failures, so a multi-select remains useful when one entry disappeared.
    let (validated, stale_paths) =
        crate::platform::fs::guard::validate_mod_toggle_paths(config, game_id, &paths)?;
    let (validated, overlapping_paths) = normalize_toggle_paths(validated);
    let (stale_paths, superseded_stale_paths): (Vec<_>, Vec<_>) = stale_paths
        .into_iter()
        .partition(|(path, _)| admission.is_current_path(game_id, Path::new(path)));
    let (overlapping_paths, superseded_overlaps): (Vec<_>, Vec<_>) = overlapping_paths
        .into_iter()
        .partition(|failure| admission.is_current_path(game_id, Path::new(&failure.path)));
    let mut superseded_count = superseded_stale_paths.len() + superseded_overlaps.len();
    let mut preflight_failures = stale_paths
        .into_iter()
        .map(|(path, error)| bulk::BulkActionError { path, error })
        .collect::<Vec<_>>();
    preflight_failures.extend(overlapping_paths);
    if validated.is_empty() {
        let result = settle_superseded_bulk_items(
            bulk::BulkResult::new(Vec::new(), preflight_failures),
            paths.len(),
            superseded_count,
        );
        record_bulk_toggle_result(telemetry, &result);
        return Ok((result, Vec::new()));
    }
    let _foreground_intent = op_lock.inner_lock().foreground_intent();
    let lock_wait_started_at = Instant::now();
    let game_guard = disk_reconcile.game_lock(game_id).lock_owned().await;
    if crate::platform::fs::file_utils::filesystem_identity(&mods_root).as_deref()
        != Some(source_epoch)
    {
        return Err(AppError::ExplorerSnapshotExpired);
    }
    crate::modules::reconciliation::api::ensure_projection_epoch(config, game_id, source_epoch)?;
    let (validated, superseded_paths): (Vec<_>, Vec<_>) = validated
        .into_iter()
        .partition(|path| admission.is_current_path(game_id, Path::new(path.original())));
    superseded_count += superseded_paths.len();
    let current_identities = expected_identities.as_deref().map(|identities| {
        identities
            .iter()
            .filter(|(path, _)| admission.is_current_path(game_id, Path::new(path)))
            .cloned()
            .collect::<Vec<_>>()
    });
    validate_snapshot_identities(current_identities.as_deref())?;
    for path in &validated {
        admission.validate_resolved_path(&mods_root.join(path.original()), path.as_ref())?;
    }
    if validated.is_empty() {
        let processed = preflight_failures.len();
        let result = bulk::BulkResult::new(Vec::new(), preflight_failures).with_execution_state(
            superseded_count > 0,
            processed,
            paths.len(),
        );
        record_bulk_toggle_result(telemetry, &result);
        return Ok((result, Vec::new()));
    }
    let validated = if enable && config.get_settings().safety.runtime_safe_mode_for(game_id) {
        let root_str = mods_root.to_string_lossy();
        let chunk_keys: Vec<String> = validated
            .iter()
            .map(|p| {
                crate::shared::path_key::folder_path_key(
                    &p.as_ref().to_string_lossy(),
                    Some(root_str.as_ref()),
                )
            })
            .collect();
        let unsafe_keys =
            crate::modules::library::adapters::sqlite::mods::find_unsafe_subtree_keys(
                pool,
                game_id,
                &chunk_keys,
            )
            .await?;
        if !unsafe_keys.is_empty() {
            let mut allowed = Vec::with_capacity(validated.len());
            for (path, key) in validated.into_iter().zip(chunk_keys) {
                if unsafe_keys.contains(&key) {
                    preflight_failures.push(bulk::BulkActionError {
                        path: path.as_ref().to_string_lossy().into_owned(),
                        error: AppError::Validation(
                            "Cannot enable unsafe mods while Safe Mode is active".to_string(),
                        ),
                    });
                } else {
                    allowed.push(path);
                }
            }
            if allowed.is_empty() {
                let processed = preflight_failures.len();
                let result = bulk::BulkResult::new(Vec::new(), preflight_failures)
                    .with_execution_state(superseded_count > 0, processed, paths.len());
                record_bulk_toggle_result(telemetry, &result);
                return Ok((result, Vec::new()));
            }
            allowed
        } else {
            validated
        }
    } else {
        validated
    };
    let lock_wait_elapsed = lock_wait_started_at.elapsed();
    let validation_paths = validated
        .iter()
        .map(|path| path.as_ref().to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    let storage_proof = crate::modules::reconciliation::api::validate_or_degrade_storage_proof(
        disk_reconcile,
        state,
        game_id,
        &mods_root,
        &validation_paths,
        storage_proof,
        &format!("bulk toggle chunk {}/{}", chunk_index + 1, chunk_count),
    )?;
    crate::modules::reconciliation::api::disk_reconcile::emit::ensure_initial_recovery_allows_preflight(
        app,
        game_id,
    )?;
    let initial_paths = validated
        .iter()
        .map(|path| path.as_ref().to_path_buf())
        .collect::<Vec<_>>();
    let initial_prepared =
        tokio::task::spawn_blocking(move || bulk::prepare_bulk_toggle(&initial_paths, enable))
            .await
            .map_err(crate::platform::fs::retry::blocking_error)?;
    let initial_steps = initial_prepared.planned_steps_with_identity();
    if initial_steps.is_empty() {
        disk_reconcile.ensure_indexed_root(game_id, &mods_root)?;
        let _lock = op_lock
            .acquire_exempt(
                crate::modules::mutation::coordinator::MutationExemption::LibraryMetadata,
            )
            .await?;
        let mut result = bulk::execute_prepared_bulk_toggle_silent(
            app,
            state,
            &initial_prepared,
            cancel,
            operation_id,
            retry_budget,
        )
        .await
        .result;
        append_preflight_failures(&mut result, preflight_failures);
        let result = settle_superseded_bulk_items(result, paths.len(), superseded_count);
        record_bulk_toggle_result(telemetry, &result);
        return Ok((result, Vec::new()));
    }
    let trusted_scope = trusted_bulk_toggle_scope(&initial_steps, &mods_root);
    let storage_fast_path = trusted_scope
        && (storage_proof.is_some()
            || disk_reconcile.toggle_scope_is_ready(
                game_id,
                &mods_root,
                &toggle_step_paths(&initial_steps),
            ));
    let preflight_started_at = Instant::now();
    let validated = if storage_fast_path {
        validated
    } else {
        let preflight_guard = op_lock
            .acquire_exempt(
                crate::modules::mutation::coordinator::MutationExemption::Reconciliation,
            )
            .await?;
        let preflight = crate::modules::reconciliation::api::disk_reconcile::emit::mutation_preflight_report_under_game_lock(
            app,
            pool,
            game_id,
            toggle_step_paths(&initial_steps),
            trusted_scope && disk_reconcile.trusted_regional_mutation_allowed(game_id, &mods_root),
            &game_guard,
            preflight_guard.op_guard(),
        )
        .await?;
        drop(preflight_guard);
        let (validated, folder_conflict_failures) =
            partition_toggle_paths(validated, &preflight.folder_conflicts, trusted_scope);
        preflight_failures.extend(folder_conflict_failures);
        validated
    };
    let preflight_elapsed = preflight_started_at.elapsed();
    if validated.is_empty() {
        let result = settle_superseded_bulk_items(
            bulk::BulkResult::new(Vec::new(), preflight_failures),
            paths.len(),
            superseded_count,
        );
        record_bulk_toggle_result(telemetry, &result);
        return Ok((result, Vec::new()));
    }
    let validated_paths = validated
        .iter()
        .map(|path| path.as_ref().to_path_buf())
        .collect::<Vec<_>>();
    let mut prepared = if storage_fast_path {
        initial_prepared
    } else {
        tokio::task::spawn_blocking(move || bulk::prepare_bulk_toggle(&validated_paths, enable))
            .await
            .map_err(crate::platform::fs::retry::blocking_error)?
    };
    if let Some(proof) = storage_proof.filter(|_| trusted_scope) {
        prepared.set_namespace_proof(proof.namespace());
    }
    let planned_steps = prepared.planned_steps_with_identity();
    if planned_steps.is_empty() {
        let _lock = op_lock
            .acquire_exempt(
                crate::modules::mutation::coordinator::MutationExemption::LibraryMetadata,
            )
            .await?;
        let mut result = bulk::execute_prepared_bulk_toggle_silent(
            app,
            state,
            &prepared,
            cancel,
            operation_id,
            retry_budget,
        )
        .await
        .result;
        append_preflight_failures(&mut result, preflight_failures);
        let result = settle_superseded_bulk_items(result, paths.len(), superseded_count);
        record_bulk_toggle_result(telemetry, &result);
        return Ok((result, Vec::new()));
    }

    let planned_sequences = prepared.planned_sequences();
    let journal_steps = planned_steps
        .iter()
        .map(|step| {
            crate::modules::mutation::api::PlannedStep::rename(
                step.sequence,
                step.old_path.clone(),
                step.new_path.clone(),
            )
            .with_expected_identity(Some(step.expected_identity.clone()))
        })
        .collect();
    let journal_started_at = Instant::now();
    let operation_guard = op_lock
        .acquire_operation(
            crate::modules::mutation::api::OperationPlan::new(
                "bulk-toggle",
                game_id.to_string(),
                journal_steps,
            )
            .with_source_epoch(source_epoch.to_string()),
        )
        .await?;
    let journal_elapsed = journal_started_at.elapsed();
    let mutation_lease = crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskMutationLease::from_toggle_scope_guard(
        disk_reconcile,
        game_id,
        &mods_root,
        &toggle_step_paths(&planned_steps),
        game_guard,
        operation_guard,
        storage_proof.filter(|_| trusted_scope).map(|proof| (proof, state)),
        async |game_guard, operation_guard| {
            crate::modules::reconciliation::api::disk_reconcile::emit::mutation_preflight_report_under_game_lock(
                app,
                pool,
                game_id,
                toggle_step_paths(&planned_steps),
                trusted_scope && disk_reconcile.trusted_regional_mutation_allowed(game_id, &mods_root),
                game_guard,
                operation_guard.op_guard(),
            ).await?;
            Ok(())
        },
    ).await?;
    if validated
        .iter()
        .any(|path| !admission.is_current_path(game_id, Path::new(path.original())))
    {
        mutation_lease.begin_rollback()?;
        let settlements = planned_sequences
            .iter()
            .map(|sequence| (*sequence, StepSettlement::RolledBack))
            .collect::<Vec<_>>();
        mutation_lease.settle_steps(&settlements)?;
        mutation_lease.finish_rollback()?;
        let mut result = bulk::BulkResult::new(Vec::new(), Vec::new());
        append_preflight_failures(&mut result, preflight_failures);
        let result = settle_superseded_bulk_items(result, paths.len(), paths.len());
        return Ok((result, Vec::new()));
    }
    if let Err(error) = validate_bulk_toggle_source_bindings(
        config,
        game_id,
        &validated,
        current_identities.as_deref(),
    )
    .and_then(|_| prepared.validate_identities())
    .and_then(|_| {
        for path in &validated {
            admission.validate_resolved_path(&mods_root.join(path.original()), path.as_ref())?;
        }
        crate::modules::reconciliation::api::ensure_projection_epoch(config, game_id, source_epoch)
    }) {
        mutation_lease.begin_rollback()?;
        let settlements = planned_sequences
            .iter()
            .map(|sequence| (*sequence, StepSettlement::RolledBack))
            .collect::<Vec<_>>();
        mutation_lease.settle_steps(&settlements)?;
        mutation_lease.finish_rollback()?;
        return Err(error);
    }
    let trusted_mutation = trusted_bulk_toggle_scope(&planned_steps, &mods_root)
        .then(|| state.current_session_for_root(&mods_root))
        .flatten()
        .filter(|session| {
            storage_proof.is_some_and(|proof| proof.session() == session)
                || disk_reconcile.trusted_toggle_session_is_ready(
                    game_id,
                    &mods_root,
                    &toggle_step_paths(&planned_steps),
                    session.generation(),
                )
        });
    let expected_echo_evidence = trusted_mutation.as_ref().map(|session| {
        state.suppressor.expect_rename_echoes(
            game_id,
            session,
            planned_steps.iter().map(|step| {
                crate::modules::workspace::api::scanner::watcher::ExpectedRenameEcho {
                    old_path: step.old_path.clone(),
                    new_path: step.new_path.clone(),
                    expected_identity: step.expected_identity.clone(),
                }
            }),
        )
    });
    let storage_started_at = Instant::now();
    let rename_started_at = Instant::now();
    let mut execution = bulk::execute_prepared_bulk_toggle_silent(
        app,
        state,
        &prepared,
        cancel,
        operation_id,
        retry_budget,
    )
    .await;
    let rename_elapsed = rename_started_at.elapsed();
    append_preflight_failures(&mut execution.result, preflight_failures);

    let applied_sequences = execution
        .applied_sequences
        .iter()
        .copied()
        .collect::<HashSet<_>>();
    if let Some(evidence) = &expected_echo_evidence {
        state.suppressor.retain_expected_rename_echoes(
            evidence,
            planned_steps
                .iter()
                .filter(|step| applied_sequences.contains(&step.sequence))
                .map(|step| (step.old_path.as_path(), step.new_path.as_path())),
        );
    }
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
    if let Err(error) = mutation_lease.settle_steps(&settlements) {
        if let Some(evidence) = &expected_echo_evidence {
            state.suppressor.discard_expected_rename_echoes(evidence);
        }
        disk_reconcile.invalidate_authority(game_id, &mods_root);
        return Err(error);
    }

    if execution.applied_sequences.is_empty() {
        if let Some(evidence) = &expected_echo_evidence {
            state.suppressor.discard_expected_rename_echoes(evidence);
        }
        mutation_lease.begin_rollback()?;
        mutation_lease.finish_rollback()?;
        let result = settle_superseded_bulk_items(execution.result, paths.len(), superseded_count);
        record_bulk_toggle_result(telemetry, &result);
        return Ok((result, Vec::new()));
    }

    let receipt_steps = planned_steps.clone();
    let receipt_applied = execution.applied_sequences.clone();
    let receipt_check = tokio::task::spawn_blocking(move || {
        verify_bulk_toggle_disk_receipt(&receipt_steps, &receipt_applied)
    })
    .await
    .map_err(|err| AppError::from(crate::platform::fs::retry::blocking_error(err)))
    .and_then(|res| res);
    let disk_revision = match receipt_check.and_then(|_| mutation_lease.mark_disk_committed()) {
        Ok(revision) => revision,
        Err(error) => {
            if let Some(evidence) = &expected_echo_evidence {
                state.suppressor.discard_expected_rename_echoes(evidence);
            }
            let rollback_started = mutation_lease.begin_rollback();
            if let Err(rollback_error) =
                bulk::rollback_prepared_bulk_toggle(state, &prepared, &execution.applied_sequences)
                    .await
            {
                let message = format!(
                    "Bulk disk settlement failed: {error}; filesystem rollback failed: {rollback_error}"
                );
                disk_reconcile.invalidate_authority(game_id, &mods_root);
                if let Err(journal_error) = mutation_lease.fail(message.clone()) {
                    return Err(AppError::Io(format!(
                        "{message}; could not record failed operation: {journal_error}"
                    )));
                }
                return Err(AppError::Io(message));
            }
            if let Err(rollback_error) = rollback_started {
                disk_reconcile.invalidate_authority(game_id, &mods_root);
                return Err(AppError::Io(format!(
                    "Bulk disk settlement failed: {error}; could not mark rollback started: {rollback_error}"
                )));
            }
            for sequence in &execution.applied_sequences {
                mutation_lease.mark_step_rolled_back(*sequence)?;
            }
            mutation_lease.finish_rollback()?;
            disk_reconcile.invalidate_authority(game_id, &mods_root);
            return Err(error);
        }
    };
    let storage_durable_elapsed = storage_started_at.elapsed();
    execution.result.disk_revision = Some(disk_revision);
    execution.result.source_epoch = Some(source_epoch.to_string());
    let diagnostic_operation_id =
        crate::modules::reconciliation::api::finalize_committed_toggle_projection(
            app,
            pool,
            disk_reconcile,
            state,
            op_lock,
            game_id,
            &mods_root,
            disk_revision,
            trusted_mutation.is_some(),
            expected_echo_evidence.as_ref(),
            mutation_lease,
            trace_enabled,
        );
    if trace_enabled {
        log::info!(
            "bulk toggle span outcome=disk_committed game_id={} source_epoch={} intent_revision={:?} command_operation_id={} operation_id={} disk_revision={} chunk={}/{} rename_count={} trusted_scope={} storage_fast_path={} trusted_echo={} admission_us={} game_lease_wait_us={} preflight_us={} operation_lease_and_journal_us={} rename_us={} storage_durable_us={} chunk_total_us={} command_total_us={}",
            game_id,
            source_epoch,
            intent_revision,
            operation_id,
            diagnostic_operation_id.as_deref().unwrap_or("unavailable"),
            disk_revision,
            chunk_index + 1,
            chunk_count,
            execution.applied_sequences.len(),
            trusted_scope,
            storage_fast_path,
            trusted_mutation.is_some(),
            admission_elapsed.as_micros(),
            lock_wait_elapsed.as_micros(),
            preflight_elapsed.as_micros(),
            journal_elapsed.as_micros(),
            rename_elapsed.as_micros(),
            storage_durable_elapsed.as_micros(),
            started_at.elapsed().as_micros(),
            command_started_at.elapsed().as_micros(),
        );
    }
    let result = settle_superseded_bulk_items(execution.result, paths.len(), superseded_count);
    let applied_set: std::collections::HashSet<u32> =
        execution.applied_sequences.iter().copied().collect();
    let toggle_steps: Vec<crate::modules::history::api::NewHistoryStep> = planned_steps
        .iter()
        .filter(|s| applied_set.contains(&s.sequence))
        .map(|s| crate::modules::history::api::NewHistoryStep {
            sequence: 0,
            step_kind: "toggle_prefix".to_string(),
            target_scope: "mod".to_string(),
            old_path: Some(s.old_path.to_string_lossy().into_owned()),
            new_path: Some(s.new_path.to_string_lossy().into_owned()),
            quarantine_path: None,
            expected_identity: Some(s.expected_identity.clone()),
            before_json: None,
            after_json: None,
        })
        .collect();
    record_bulk_toggle_result(telemetry, &result);
    Ok((result, toggle_steps))
}
