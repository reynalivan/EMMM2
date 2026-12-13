use super::*;

pub(super) async fn execute_workspace_switch_request_once(
    app: tauri::AppHandle,
    mut request: WorkspaceSwitchRequest,
    intent_revision: Option<u64>,
    expected_epoch: &str,
    object_ownership: Option<&ObjectSwitchOwnership>,
    command_started_at: Instant,
    recovery_id: Option<&str>,
) -> Result<WorkspaceSwitchResult, AppError> {
    let config = app.state::<ConfigService>();
    let pool = app.state::<sqlx::SqlitePool>();
    let watcher_state = app.state::<WatcherState>();
    let disk_reconcile_state = app.state::<
        crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState,
    >();
    let op_lock = app.state::<MutationCoordinator>();
    let diagnostics_enabled = config.get_settings().diagnostics.telemetry_enabled;
    let trace_enabled = cfg!(debug_assertions) || diagnostics_enabled;
    let started_at = command_started_at;
    let game_id = request.game_id().to_string();
    if let WorkspaceSwitchRequest::Single(input) = &mut request {
        if input.target.kind
            == crate::modules::workspace::domain::workspace::WorkspaceSwitchTargetKind::ModPath
        {
            let root = config
                .mods_root_for(&game_id)
                .ok_or_else(|| AppError::NotFound("Game mods path not found".to_string()))?;
            input.target.value = root
                .join(&input.target.value)
                .to_string_lossy()
                .into_owned();
            input.target.value = crate::modules::workspace::application::workspace::switch::resolve_expected_switch_path(
                &root, std::path::Path::new(&input.target.value), input.target.expected_identity.as_deref(),
            )?.to_string_lossy().into_owned();
        }
    }
    let admission_started_at = Instant::now();
    ensure_projection_epoch(config.inner(), &game_id, expected_epoch)?;
    let source_epoch = expected_epoch.to_string();
    let admission = op_lock.admit_intents_in_epoch(
        &game_id,
        Some(&source_epoch),
        intent_revision,
        request.intent_targets(),
    );
    let admission_elapsed = admission_started_at.elapsed();
    if !admission.is_current() {
        return Ok(superseded_switch_result());
    }
    let _foreground_intent = op_lock.inner_lock().foreground_intent();
    let storage_proof = if request.is_direct_prefix_toggle() {
        let WorkspaceSwitchRequest::Single(input) = &request else {
            unreachable!("normal mod path request");
        };
        let root = config
            .mods_root_for(&game_id)
            .ok_or_else(|| AppError::NotFound("Game mods path not found".into()))?;
        disk_reconcile_state.capture_toggle_storage_proof(
            &game_id,
            &root,
            &[std::path::PathBuf::from(&input.target.value)],
            watcher_state.inner(),
        )?
    } else {
        None
    };
    let lock_wait_started_at = Instant::now();
    let game_guard = disk_reconcile_state.game_lock(&game_id).lock_owned().await;
    ensure_projection_epoch(config.inner(), &game_id, &source_epoch)?;
    if !admission.is_current() {
        return Ok(superseded_switch_result());
    }
    if let Some(ownership) = object_ownership {
        ownership.validate_request(&request, config.inner())?;
    }
    let lock_wait_elapsed = lock_wait_started_at.elapsed();
    crate::modules::reconciliation::application::disk_reconcile::emit::ensure_initial_recovery_allows_preflight(
        &app,
        &game_id,
    )?;
    let mods_root = config
        .mods_root_for(&game_id)
        .ok_or_else(|| AppError::NotFound("Game mods path not found".to_string()))?;
    let prepare_started_at = Instant::now();
    let mut prepared = request.prepare(config.inner(), pool.inner()).await?;
    request.validate_admitted_target(&admission, &prepared)?;
    if let Some(ownership) = object_ownership {
        ownership.validate_prepared(&prepared)?;
    }
    if !admission.is_current() {
        return Ok(superseded_switch_result());
    }
    let prepare_elapsed = prepare_started_at.elapsed();
    if let Some(result) = prepared.immediate_result() {
        if diagnostics_enabled {
            log::debug!(
                "workspace switch span outcome=immediate game_id={} source_epoch={} intent_revision={:?} admission_us={} game_lease_wait_us={} prepare_us={} total_us={}",
                game_id,
                source_epoch,
                intent_revision,
                admission_elapsed.as_micros(),
                lock_wait_elapsed.as_micros(),
                prepare_elapsed.as_micros(),
                started_at.elapsed().as_micros(),
            );
        }
        return Ok(result);
    }
    let mut scope = prepared.mutation_scope(&mods_root)?;
    let storage_proof = storage_proof.filter(|_| {
        direct_prefix_storage_fast_path(request.is_direct_prefix_toggle(), &scope, &mods_root)
    });
    let storage_proof = crate::modules::reconciliation::api::validate_or_degrade_storage_proof(
        disk_reconcile_state.inner(),
        watcher_state.inner(),
        &game_id,
        &mods_root,
        &scope.changed_paths,
        storage_proof.as_ref(),
        "single switch",
    )?;
    if let Some(proof) = storage_proof {
        prepared.set_mod_namespace_proof(proof.namespace());
    }
    if scope.renames.is_empty() {
        disk_reconcile_state.ensure_core_recovery_allows_preflight(&game_id)?;
        let _guard = op_lock
            .acquire_exempt(
                crate::modules::mutation::coordinator::MutationExemption::WorkspaceConfiguration,
            )
            .await?;
        let execute_started_at = Instant::now();
        if let Some(ownership) = object_ownership {
            ownership.validate_request(&request, config.inner())?;
            ownership.validate_prepared(&prepared)?;
        }
        let result = prepared.execute(&app, &watcher_state).await;
        if diagnostics_enabled {
            log::debug!(
                "workspace switch span outcome=exempt game_id={} source_epoch={} intent_revision={:?} admission_us={} game_lease_wait_us={} prepare_us={} execute_us={} total_us={}",
                game_id,
                source_epoch,
                intent_revision,
                admission_elapsed.as_micros(),
                lock_wait_elapsed.as_micros(),
                prepare_elapsed.as_micros(),
                execute_started_at.elapsed().as_micros(),
                started_at.elapsed().as_micros(),
            );
        }
        return result;
    }
    scope.validate_identities()?;
    let storage_fast_path =
        direct_prefix_storage_fast_path(request.is_direct_prefix_toggle(), &scope, &mods_root)
            && (storage_proof.is_some()
                || disk_reconcile_state.toggle_scope_is_ready(
                    &game_id,
                    &mods_root,
                    &scope.changed_paths,
                ));
    let preflight_started_at = Instant::now();
    if !storage_fast_path {
        let trusted_preflight_scope = trusted_toggle_scope(&scope, &mods_root)
            && disk_reconcile_state.trusted_regional_mutation_allowed(&game_id, &mods_root);
        let preflight_guard = op_lock
            .acquire_exempt(
                crate::modules::mutation::coordinator::MutationExemption::Reconciliation,
            )
            .await?;
        let mut preflight = crate::modules::reconciliation::application::disk_reconcile::emit::mutation_preflight_report_under_game_lock(
        &app,
        pool.inner(),
        &game_id,
        scope.changed_paths.clone(),
        trusted_preflight_scope,
        &game_guard,
        preflight_guard.op_guard(),
    )
    .await?;
        drop(preflight_guard);

        if let Some(ownership) = object_ownership {
            ownership.validate_request(&request, config.inner())?;
        }
        prepared = request.prepare(config.inner(), pool.inner()).await?;
        request.validate_admitted_target(&admission, &prepared)?;
        if let Some(ownership) = object_ownership {
            ownership.validate_prepared(&prepared)?;
        }
        if let Some(result) = prepared.immediate_result() {
            return Ok(result);
        }
        let refreshed_scope = prepared.mutation_scope(&mods_root)?;
        if !same_mutation_paths(&scope.changed_paths, &refreshed_scope.changed_paths) {
            refreshed_scope.validate_identities()?;
            let trusted_refreshed_scope = trusted_toggle_scope(&refreshed_scope, &mods_root)
                && disk_reconcile_state.trusted_regional_mutation_allowed(&game_id, &mods_root);
            let second_preflight_guard = op_lock
                .acquire_exempt(
                    crate::modules::mutation::coordinator::MutationExemption::Reconciliation,
                )
                .await?;
            preflight = crate::modules::reconciliation::application::disk_reconcile::emit::mutation_preflight_report_under_game_lock(
            &app,
            pool.inner(),
            &game_id,
            refreshed_scope.changed_paths.clone(),
            trusted_refreshed_scope,
            &game_guard,
            second_preflight_guard.op_guard(),
        )
        .await?;
            drop(second_preflight_guard);
            if let Some(ownership) = object_ownership {
                ownership.validate_request(&request, config.inner())?;
            }
            prepared = request.prepare(config.inner(), pool.inner()).await?;
            request.validate_admitted_target(&admission, &prepared)?;
            if let Some(ownership) = object_ownership {
                ownership.validate_prepared(&prepared)?;
            }
            if let Some(result) = prepared.immediate_result() {
                return Ok(result);
            }
            let final_scope = prepared.mutation_scope(&mods_root)?;
            if !same_mutation_paths(&refreshed_scope.changed_paths, &final_scope.changed_paths) {
                return Err(AppError::Io(
                    "Workspace changed repeatedly during regional preflight; retry the switch"
                        .to_string(),
                ));
            }
            scope = final_scope;
        } else {
            scope = refreshed_scope;
        }
        if scope.renames.is_empty() {
            disk_reconcile_state.ensure_core_recovery_allows_preflight(&game_id)?;
            let _guard = op_lock
            .acquire_exempt(
                crate::modules::mutation::coordinator::MutationExemption::WorkspaceConfiguration,
            )
            .await?;
            if let Some(ownership) = object_ownership {
                ownership.validate_request(&request, config.inner())?;
                ownership.validate_prepared(&prepared)?;
            }
            return prepared.execute(&app, &watcher_state).await;
        }
        if !trusted_toggle_scope(&scope, &mods_root) && crate::modules::reconciliation::application::disk_reconcile::emit::conflicts_intersect_paths(
        &preflight.folder_conflicts,
        &scope.changed_paths,
    ) {
        return Err(
            crate::modules::reconciliation::application::disk_reconcile::emit::folder_conflict_mutation_error(),
        );
    }
    }
    enforce_safe_mode_for_switch(
        pool.inner(),
        &config.get_settings(),
        &game_id,
        &mods_root,
        &scope.renames,
    )
    .await?;
    let preflight_elapsed = preflight_started_at.elapsed();
    if !admission.is_current() {
        return Ok(superseded_switch_result());
    }
    scope.validate_identities()?;
    let trusted_scope_candidate = trusted_toggle_scope(&scope, &mods_root);
    let journal_steps = scope
        .renames
        .iter()
        .map(|rename| {
            crate::modules::mutation::api::PlannedStep::rename(
                rename.sequence,
                rename.old_path.clone(),
                rename.new_path.clone(),
            )
            .with_expected_identity(rename.expected_identity.clone())
        })
        .collect::<Vec<_>>();
    let journal_started_at = Instant::now();
    let original_recovery_scope =
        crate::modules::mutation::api::original_file_lock_scope(&journal_steps)?;
    let operation_guard = op_lock
        .acquire_operation(
            crate::modules::mutation::api::OperationPlan::new(
                "workspace-switch",
                game_id.clone(),
                journal_steps,
            )
            .with_source_epoch(source_epoch.clone()),
        )
        .await?;
    let journal_prepare_elapsed = journal_started_at.elapsed();
    let mutation_lease = crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskMutationLease::from_toggle_scope_guard(
        disk_reconcile_state.inner(),
        &game_id,
        &mods_root,
        &scope.changed_paths,
        game_guard,
        operation_guard,
        storage_proof.map(|proof| (proof, watcher_state.inner())),
        async |game_guard, operation_guard| {
            let preflight = crate::modules::reconciliation::application::disk_reconcile::emit::mutation_preflight_report_under_game_lock(
                &app,
                pool.inner(),
                &game_id,
                scope.changed_paths.clone(),
                trusted_toggle_scope(&scope, &mods_root)
                    && disk_reconcile_state.trusted_regional_mutation_allowed(&game_id, &mods_root),
                game_guard,
                operation_guard.op_guard(),
            ).await?;
            if !trusted_toggle_scope(&scope, &mods_root)
                && crate::modules::reconciliation::application::disk_reconcile::emit::conflicts_intersect_paths(
                    &preflight.folder_conflicts,
                    &scope.changed_paths,
                )
            {
                return Err(crate::modules::reconciliation::application::disk_reconcile::emit::folder_conflict_mutation_error());
            }
            Ok(())
        },
    ).await?;
    if !admission.is_current() {
        mutation_lease.begin_rollback()?;
        let settlements = scope
            .renames
            .iter()
            .map(|rename| (rename.sequence, StepSettlement::RolledBack))
            .collect::<Vec<_>>();
        mutation_lease.settle_steps(&settlements)?;
        mutation_lease.finish_rollback()?;
        return Ok(superseded_switch_result());
    }
    let retry_validation = scope
        .validate_identities()
        .and_then(|()| match recovery_id {
            Some(id) => crate::modules::system::api::validate_file_lock_replay_scope(
                id,
                &original_recovery_scope,
            ),
            None => Ok(()),
        });
    if let Err(error) = retry_validation {
        mutation_lease.begin_rollback()?;
        let settlements = scope
            .renames
            .iter()
            .map(|rename| (rename.sequence, StepSettlement::RolledBack))
            .collect::<Vec<_>>();
        mutation_lease.settle_steps(&settlements)?;
        mutation_lease.finish_rollback()?;
        return Err(error);
    }
    let trusted_mutation = trusted_scope_candidate
        .then(|| watcher_state.current_session_for_root(&mods_root))
        .flatten()
        .filter(|session| {
            storage_proof.as_ref().is_some_and(|proof| proof.session() == session)
                || disk_reconcile_state.trusted_toggle_session_is_ready(
                &game_id,
                &mods_root,
                &scope.changed_paths,
                session.generation(),
            )
        })
        .and_then(|session| {
            let renames = scope
                .renames
                .iter()
                .map(|rename| {
                    rename.expected_identity.clone().map(|expected_identity| {
                        crate::modules::workspace::application::scanner::watcher::ExpectedRenameEcho {
                            old_path: rename.old_path.clone(),
                            new_path: rename.new_path.clone(),
                            expected_identity,
                        }
                    })
                })
                .collect::<Option<Vec<_>>>()?;
            Some((session, renames))
        });
    let expected_echo_evidence = trusted_mutation.as_ref().map(|(session, renames)| {
        watcher_state
            .suppressor
            .expect_rename_echoes(&game_id, session, renames.clone())
    });
    let storage_started_at = Instant::now();
    let execute_started_at = Instant::now();
    let ownership_validation = ensure_projection_epoch(config.inner(), &game_id, &source_epoch)
        .and_then(|()| {
            if let Some(ownership) = object_ownership {
                ownership.validate_request(&request, config.inner())?;
                ownership.validate_prepared(&prepared)?;
            }
            Ok(())
        });
    if let Err(error) = ownership_validation {
        if let Some(evidence) = &expected_echo_evidence {
            watcher_state
                .suppressor
                .discard_expected_rename_echoes(evidence);
        }
        mutation_lease.abort_unapplied()?;
        return Err(error);
    }
    let mut result = match prepared.execute_with_outcome(&app, &watcher_state).await {
        Ok(result) => result,
        Err(PreparedWorkspaceExecutionError::Apply(error)) => {
            if let Some(evidence) = &expected_echo_evidence {
                watcher_state
                    .suppressor
                    .discard_expected_rename_echoes(evidence);
            }
            disk_reconcile_state.invalidate_authority(&game_id, &mods_root);
            mutation_lease.begin_rollback()?;
            let settlements = scope
                .renames
                .iter()
                .map(|rename| (rename.sequence, StepSettlement::RolledBack))
                .collect::<Vec<_>>();
            mutation_lease.settle_steps(&settlements)?;
            mutation_lease.finish_rollback()?;
            return Err(crate::modules::system::api::bind_file_lock_scope(
                error,
                &original_recovery_scope,
            ));
        }
        Err(PreparedWorkspaceExecutionError::Compensation(error)) => {
            if let Some(evidence) = &expected_echo_evidence {
                watcher_state
                    .suppressor
                    .discard_expected_rename_echoes(evidence);
            }
            disk_reconcile_state.invalidate_authority(&game_id, &mods_root);
            mutation_lease.fail(format!(
                "Workspace compensation failed; recovery is required: {error}"
            ))?;
            return Err(error);
        }
    };
    let execute_elapsed = execute_started_at.elapsed();
    let applied_settlements = scope
        .renames
        .iter()
        .map(|rename| (rename.sequence, StepSettlement::Applied))
        .collect::<Vec<_>>();
    if let Err(error) = mutation_lease.settle_steps(&applied_settlements) {
        if let Some(evidence) = &expected_echo_evidence {
            watcher_state
                .suppressor
                .discard_expected_rename_echoes(evidence);
        }
        disk_reconcile_state.invalidate_authority(&game_id, &mods_root);
        return Err(error);
    }
    let disk_revision = match verify_switch_storage_outcome(&scope)
        .and_then(|()| mutation_lease.mark_disk_committed())
    {
        Ok(revision) => revision,
        Err(error) => {
            if let Some(evidence) = &expected_echo_evidence {
                watcher_state
                    .suppressor
                    .discard_expected_rename_echoes(evidence);
            }
            let rollback_started = mutation_lease.begin_rollback();
            let rollback_result = prepared.rollback(&watcher_state).await;
            if let Err(rollback_error) = rollback_result {
                let message = format!(
                    "Storage verification or commit failed: {error}; filesystem rollback failed: {rollback_error}"
                );
                disk_reconcile_state.invalidate_authority(&game_id, &mods_root);
                let _ = mutation_lease.fail(message.clone());
                return Err(AppError::Io(message));
            }
            rollback_started?;
            for rename in &scope.renames {
                mutation_lease.mark_step_rolled_back(rename.sequence)?;
            }
            mutation_lease.finish_rollback()?;
            disk_reconcile_state.invalidate_authority(&game_id, &mods_root);
            return Err(error);
        }
    };
    let storage_durable_elapsed = storage_started_at.elapsed();
    result.disk_revision = Some(disk_revision);
    result.source_epoch = Some(source_epoch);
    let diagnostic_operation_id =
        crate::modules::reconciliation::api::finalize_committed_toggle_projection(
            &app,
            pool.inner(),
            disk_reconcile_state.inner(),
            watcher_state.inner(),
            op_lock.inner(),
            &game_id,
            &mods_root,
            disk_revision,
            trusted_mutation.is_some(),
            expected_echo_evidence.as_ref(),
            mutation_lease,
            trace_enabled,
        );
    if trace_enabled {
        log::info!(
            "workspace switch span outcome=disk_committed game_id={} source_epoch={} intent_revision={:?} operation_id={} disk_revision={} admission_us={} game_lease_wait_us={} prepare_us={} preflight_us={} operation_lease_and_journal_us={} rename_us={} storage_durable_us={} total_us={}",
            game_id,
            result.source_epoch.as_deref().unwrap_or(expected_epoch),
            intent_revision,
            diagnostic_operation_id.as_deref().unwrap_or("unavailable"),
            disk_revision,
            admission_elapsed.as_micros(),
            lock_wait_elapsed.as_micros(),
            prepare_elapsed.as_micros(),
            preflight_elapsed.as_micros(),
            journal_prepare_elapsed.as_micros(),
            execute_elapsed.as_micros(),
            storage_durable_elapsed.as_micros(),
            started_at.elapsed().as_micros(),
        );
    }
    if diagnostics_enabled && started_at.elapsed() >= SLOW_WORKSPACE_SWITCH_THRESHOLD {
        log::info!(
            "slow workspace switch disk commit game_id={} source_epoch={} intent_revision={:?} operation_id={} disk_revision={} preflight_ms={} lock_wait_ms={} prepare_ms={} journal_prepare_ms={} apply_ms={} storage_durable_ms={} total_ms={}",
            game_id,
            result.source_epoch.as_deref().unwrap_or(expected_epoch),
            intent_revision,
            diagnostic_operation_id.as_deref().unwrap_or("unavailable"),
            disk_revision,
            preflight_elapsed.as_millis(),
            lock_wait_elapsed.as_millis(),
            prepare_elapsed.as_millis(),
            journal_prepare_elapsed.as_millis(),
            execute_elapsed.as_millis(),
            storage_durable_elapsed.as_millis(),
            started_at.elapsed().as_millis(),
        );
    }
    Ok(result)
}

pub(super) fn verify_switch_storage_outcome(
    scope: &crate::modules::workspace::application::workspace::switch::WorkspaceMutationScope,
) -> Result<(), AppError> {
    for (index, rename) in scope.renames.iter().enumerate() {
        let mut final_path = rename.new_path.clone();
        for later in scope.renames.iter().skip(index + 1) {
            if let Ok(suffix) = final_path.strip_prefix(&later.old_path) {
                final_path = later.new_path.join(suffix);
            }
        }
        let expected = rename.expected_identity.as_deref().ok_or_else(|| {
            AppError::Validation("Switch rename has no source identity".to_string())
        })?;
        let actual = crate::modules::reconciliation::application::disk_reconcile::disk_snapshot::filesystem_identity(&final_path);
        if actual.as_deref() != Some(expected) {
            return Err(AppError::Io(format!(
                "Switched folder did not settle at expected disk path: {}",
                final_path.display()
            )));
        }
    }
    Ok(())
}

fn superseded_switch_result() -> WorkspaceSwitchResult {
    use crate::modules::workspace::domain::workspace::{WorkspaceImpact, WorkspaceSwitchStatus};

    WorkspaceSwitchResult {
        status: WorkspaceSwitchStatus::Noop,
        primary_path: None,
        changed_folder_paths: Vec::new(),
        changed_object_ids: Vec::new(),
        duplicates: Vec::new(),
        parent_enable_requirement: None,
        impact: WorkspaceImpact {
            rewrites: Vec::new(),
            changed_object_ids: Vec::new(),
            changed_folder_paths: Vec::new(),
            refresh_scopes: Vec::new(),
            warnings: Vec::new(),
        },
        sync_warning: None,
        runtime_sync_generation: None,
        source_epoch: None,
        disk_revision: None,
    }
}

pub(super) fn trusted_toggle_scope(
    scope: &crate::modules::workspace::application::workspace::switch::WorkspaceMutationScope,
    mods_root: &std::path::Path,
) -> bool {
    if !scope.has_trusted_identities() {
        return false;
    }
    let Ok(mods_root) = crate::shared::path_key::physical_namespace_path(mods_root) else {
        return false;
    };
    scope.renames.iter().all(|rename| {
        crate::shared::path_key::is_same_parent_toggle_rename_in_root(
            &mods_root,
            &rename.old_path,
            &rename.new_path,
        )
    })
}

pub(super) fn direct_prefix_storage_fast_path(
    is_direct_prefix_toggle: bool,
    scope: &crate::modules::workspace::application::workspace::switch::WorkspaceMutationScope,
    mods_root: &std::path::Path,
) -> bool {
    is_direct_prefix_toggle && scope.renames.len() == 1 && trusted_toggle_scope(scope, mods_root)
}

async fn enforce_safe_mode_for_switch(
    pool: &sqlx::SqlitePool,
    settings: &crate::modules::settings::api::config::AppSettings,
    game_id: &str,
    mods_root: &std::path::Path,
    renames: &[crate::modules::workspace::application::workspace::switch::WorkspaceMutationRename],
) -> Result<(), AppError> {
    if !settings.safety.runtime_safe_mode_for(game_id) {
        return Ok(());
    }
    let root_str = mods_root.to_string_lossy();
    let enabling_keys: Vec<String> = renames
        .iter()
        .filter(|rename| {
            let old_name = rename
                .old_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default();
            let new_name = rename
                .new_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default();
            crate::modules::workspace::domain::normalizer::is_disabled_folder(old_name)
                && !crate::modules::workspace::domain::normalizer::is_disabled_folder(new_name)
        })
        .map(|rename| {
            crate::shared::path_key::folder_path_key(
                &rename.old_path.to_string_lossy(),
                Some(root_str.as_ref()),
            )
        })
        .collect();
    if crate::modules::library::adapters::sqlite::mods::any_unsafe_mod_in_subtrees(
        pool,
        game_id,
        &enabling_keys,
    )
    .await?
    {
        return Err(AppError::Validation(
            "Cannot enable unsafe mods while Safe Mode is active".to_string(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn safe_mode_blocks_enabling_unsafe_mod_even_when_direct_prefix_fast_path_applies() {
        let context = crate::test_utils::init_test_db().await;
        let pool = &context.pool;
        let game_id = "g-safe";
        let mods_root = std::path::Path::new("E:/Mods");
        sqlx::query(
            "INSERT INTO games (id, name, game_type, path, mods_path) VALUES (?, 'Game', 1, 'E:/Game', ?)",
        )
        .bind(game_id)
        .bind(mods_root.to_string_lossy().as_ref())
        .execute(pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO objects (id, game_id, name, folder_path, object_type) VALUES ('obj-1', ?, 'Char', 'Char', 'Character')")
            .bind(game_id)
            .execute(pool)
            .await
            .unwrap();
        let old_path = mods_root.join("Char/DISABLED UnsafeMod");
        let new_path = mods_root.join("Char/UnsafeMod");
        let key =
            crate::shared::path_key::folder_path_key(&old_path.to_string_lossy(), Some("E:/Mods"));
        sqlx::query(
            "INSERT INTO mods (id, game_id, object_id, actual_name, folder_path, folder_path_key, status, is_safe) VALUES ('mod-1', ?, 'obj-1', 'UnsafeMod', 'Char/DISABLED UnsafeMod', ?, 0, 0)",
        )
        .bind(game_id)
        .bind(&key)
        .execute(pool)
        .await
        .unwrap();

        let mut settings = crate::modules::settings::api::config::AppSettings::default();
        settings
            .safety
            .runtime_safe_mode_by_game
            .insert(game_id.to_string(), true);

        let renames = vec![
            crate::modules::workspace::application::workspace::switch::WorkspaceMutationRename {
                sequence: 0,
                old_path,
                new_path,
                identity_path: std::path::PathBuf::new(),
                expected_identity: None,
            },
        ];

        let err = enforce_safe_mode_for_switch(pool, &settings, game_id, mods_root, &renames)
            .await
            .unwrap_err();
        assert!(matches!(err, AppError::Validation(_)));
    }

    #[tokio::test]
    async fn safe_mode_blocks_enabling_object_root_with_active_unsafe_descendant_only() {
        let context = crate::test_utils::init_test_db().await;
        let pool = &context.pool;
        let game_id = "g-safe-sub";
        let mods_root = std::path::Path::new("E:/Mods");
        sqlx::query(
            "INSERT INTO games (id, name, game_type, path, mods_path) VALUES (?, 'Game', 1, 'E:/Game', ?)",
        )
        .bind(game_id)
        .bind(mods_root.to_string_lossy().as_ref())
        .execute(pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO objects (id, game_id, name, folder_path, object_type) VALUES ('obj-1', ?, 'Alice', 'DISABLED Alice', 'Character')")
            .bind(game_id)
            .execute(pool)
            .await
            .unwrap();

        let child_disabled_key = crate::shared::path_key::folder_path_key(
            &mods_root.join("DISABLED Alice/DISABLED nsfw").to_string_lossy(),
            Some("E:/Mods"),
        );
        sqlx::query(
            "INSERT INTO mods (id, game_id, object_id, actual_name, folder_path, folder_path_key, status, is_safe) VALUES ('mod-disabled', ?, 'obj-1', 'nsfw', 'DISABLED Alice/DISABLED nsfw', ?, 0, 0)",
        )
        .bind(game_id)
        .bind(&child_disabled_key)
        .execute(pool)
        .await
        .unwrap();

        let mut settings = crate::modules::settings::api::config::AppSettings::default();
        settings
            .safety
            .runtime_safe_mode_by_game
            .insert(game_id.to_string(), true);

        let renames = vec![
            crate::modules::workspace::application::workspace::switch::WorkspaceMutationRename {
                sequence: 0,
                old_path: mods_root.join("DISABLED Alice"),
                new_path: mods_root.join("Alice"),
                identity_path: std::path::PathBuf::new(),
                expected_identity: None,
            },
        ];

        // Child is itself DISABLED -> stays inactive when parent is enabled -> allowed
        enforce_safe_mode_for_switch(pool, &settings, game_id, mods_root, &renames)
            .await
            .expect("disabled unsafe child must remain allowed");

        // Now add an active-named unsafe child under DISABLED Alice -> must be blocked
        let child_active_key = crate::shared::path_key::folder_path_key(
            &mods_root.join("DISABLED Alice/nsfw_active").to_string_lossy(),
            Some("E:/Mods"),
        );
        sqlx::query(
            "INSERT INTO mods (id, game_id, object_id, actual_name, folder_path, folder_path_key, status, is_safe) VALUES ('mod-active', ?, 'obj-1', 'nsfw_active', 'DISABLED Alice/nsfw_active', ?, 1, 0)",
        )
        .bind(game_id)
        .bind(&child_active_key)
        .execute(pool)
        .await
        .unwrap();

        let err = enforce_safe_mode_for_switch(pool, &settings, game_id, mods_root, &renames)
            .await
            .unwrap_err();
        assert!(matches!(err, AppError::Validation(_)));
    }
}
