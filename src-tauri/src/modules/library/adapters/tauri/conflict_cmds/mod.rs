use std::path::Path;

use tauri::{AppHandle, State};

use crate::modules::mutation::coordinator::MutationCoordinator;
use crate::modules::workspace::api::scanner::watcher::WatcherState;

use crate::modules::library::application::mods::core_ops::FolderConflictRename;
use crate::modules::settings::api::config::ConfigService;
use crate::platform::fs::guard::validate_path;
use crate::shared::errors::AppError;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct FolderConflictSummary {
    pub path: String,
    pub folder_name: String,
    pub is_enabled: bool,
    #[specta(type = f64)]
    pub total_size: u64,
    #[specta(type = f64)]
    pub file_count: usize,
    pub partial: bool,
    pub warnings: Vec<String>,
    pub created_at: Option<u64>,
    pub modified_at: Option<u64>,
    pub files: Vec<String>,
    pub thumbnail_path: Option<String>,
    #[serde(default)]
    pub content_fingerprint: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct FolderConflictMutationResult {
    pub reconcile:
        Option<crate::modules::reconciliation::api::disk_reconcile::types::DiskReconcileResult>,
    pub sync_warning: Option<
        crate::modules::reconciliation::api::disk_reconcile::types::CommittedMutationSyncWarning,
    >,
}

fn settle_committed_conflict_trash(
    outcome: Result<
        crate::modules::reconciliation::api::disk_reconcile::types::DiskReconcileResult,
        AppError,
    >,
) -> FolderConflictMutationResult {
    let settlement =
        crate::modules::reconciliation::api::disk_reconcile::emit::settle_committed_reconcile(
            outcome,
        );
    FolderConflictMutationResult {
        reconcile: settlement.reconcile,
        sync_warning: settlement.sync_warning,
    }
}

async fn rollback_conflict_rename_plan(
    state: &WatcherState,
    plan: &crate::modules::library::application::mods::core_ops::FolderConflictRenamePlan,
) -> Result<(), AppError> {
    let suppressor = state.suppressor.clone();
    let plan = plan.clone();
    crate::modules::library::application::mods::core_ops::rollback_folder_conflict_rename_plan_with_retry(
            &suppressor,
            &plan,
        )
    .await
}

fn mark_conflict_steps_rolled_back(
    mutation_lease: crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskMutationLease,
    step_count: usize,
) -> Result<(), AppError> {
    for sequence in (0..step_count).rev() {
        mutation_lease.mark_step_rolled_back(sequence as u32)?;
    }
    mutation_lease.finish_rollback()
}

async fn ensure_conflict_mutation_authority(
    app: &AppHandle,
    pool: &sqlx::SqlitePool,
    disk_reconcile: &crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    coordinator: &MutationCoordinator,
    game_id: &str,
    paths: Vec<String>,
    game_guard: &tokio::sync::OwnedMutexGuard<()>,
) -> Result<(), AppError> {
    disk_reconcile.ensure_core_recovery_allows_preflight(game_id)?;
    if disk_reconcile
        .ensure_core_ready_for_mutation(game_id)
        .is_ok()
    {
        return Ok(());
    }
    let guard = coordinator
        .acquire_exempt(crate::modules::mutation::coordinator::MutationExemption::Reconciliation)
        .await?;
    crate::modules::reconciliation::api::disk_reconcile::emit::mutation_preflight_report_under_game_lock(
        app,
        pool,
        game_id,
        paths,
        false,
        game_guard,
        guard.op_guard(),
    )
    .await?;
    Ok(())
}

#[specta::specta]
#[tauri::command]
pub async fn get_folder_conflict_details(
    config: State<'_, ConfigService>,
    game_id: String,
    paths: Vec<String>,
) -> Result<Vec<FolderConflictSummary>, AppError> {
    let validated = crate::platform::fs::guard::validate_paths(&config, &game_id, &paths)?;
    tokio::task::spawn_blocking(move || {
        let mut summaries = paths
            .into_iter()
            .zip(validated.iter())
            .map(|(requested_path, validated_path)| {
                let validated_str = validated_path.to_string_lossy();
                let mut detail = scan_folder_summary(
                    &validated_str,
                    path_is_enabled(Path::new(validated_str.as_ref())),
                )?;
                detail.path = requested_path;
                Ok(detail)
            })
            .collect::<Result<Vec<_>, AppError>>()?;

        let mut shape_counts: std::collections::HashMap<(u64, usize), usize> =
            std::collections::HashMap::new();
        for summary in &summaries {
            if !summary.partial && summary.file_count > 0 {
                *shape_counts
                    .entry((summary.total_size, summary.file_count))
                    .or_insert(0) += 1;
            }
        }
        for (summary, validated_path) in summaries.iter_mut().zip(validated.iter()) {
            if !summary.partial
                && summary.file_count > 0
                && shape_counts
                    .get(&(summary.total_size, summary.file_count))
                    .copied()
                    .unwrap_or(0)
                    >= 2
            {
                summary.content_fingerprint = compute_folder_content_fingerprint(validated_path);
            }
        }

        Ok(summaries)
    })
    .await?
}

/// Opens a current folder-name-conflict candidate for inspection.
///
/// This is read-only, but cannot use the ordinary Explorer command because
/// that command intentionally rejects unresolved conflict paths.
#[specta::specta]
#[tauri::command]
pub async fn open_folder_conflict_candidate(
    config: State<'_, ConfigService>,
    game_id: String,
    group_id: String,
    path: String,
) -> Result<(), AppError> {
    let candidate_path = validate_path(&config, &game_id, &path)?;
    let mods_root = config.require_mods_root(&game_id)?;
    let census_game_id = game_id.clone();
    let census_group_id = group_id.clone();
    let census_candidate_path = candidate_path.clone();
    let is_current_candidate = tokio::task::spawn_blocking(move || {
        let census = crate::modules::reconciliation::api::disk_reconcile::disk_snapshot::collect_disk_identity_census(
            &mods_root,
        )
        .map_err(|error| AppError::Internal(error.into_message()))?;
        let conflicts = crate::modules::reconciliation::api::disk_reconcile::identity_conflicts::detect_folder_name_conflicts_from_census(
            &census_game_id,
            &census,
        );
        Ok::<_, AppError>(conflict_group_contains_candidate(
            &conflicts,
            &census_group_id,
            &census_candidate_path,
        ))
    })
    .await??;
    if !is_current_candidate {
        return Err(AppError::NotFound(
            "Folder conflict is stale or already resolved".to_string(),
        ));
    }

    crate::platform::process::reveal_in_file_manager(&candidate_path)
}

#[specta::specta]
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn resolve_folder_name_conflict(
    app: AppHandle,
    config: State<'_, ConfigService>,
    pool: State<'_, sqlx::SqlitePool>,
    state: State<'_, WatcherState>,
    disk_reconcile: State<
        '_,
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    >,
    op_lock: State<'_, MutationCoordinator>,
    game_id: String,
    group_id: String,
    renames: Vec<FolderConflictRename>,
    recovery_id: Option<String>,
) -> Result<crate::modules::reconciliation::api::disk_reconcile::types::DiskReconcileResult, AppError>
{
    let _admission = crate::modules::mutation::api::admit_immutable_mutation(
        &game_id,
        crate::modules::mutation::api::ImmutableMutationKind::FolderConflictFix,
    )?;
    let paths = renames
        .iter()
        .map(|rename| rename.path.clone())
        .collect::<Vec<_>>();
    let validated = crate::platform::fs::guard::validate_paths(&config, &game_id, &paths)?;
    let source_proofs = validated
        .iter()
        .map(|path| crate::platform::fs::file_utils::FilesystemIdentityProof::capture(path))
        .collect::<Result<Vec<_>, _>>()?;
    let mods_root = config.require_mods_root(&game_id)?;
    let canonical_root = mods_root
        .canonicalize()
        .map_err(|error| AppError::Security(format!("Invalid mods path: {error}")))?;
    let root_proof =
        crate::platform::fs::file_utils::FilesystemIdentityProof::capture(&canonical_root)?;
    let game_guard = disk_reconcile.game_lock(&game_id).lock_owned().await;
    root_proof.validate(&canonical_root)?;
    for (path, proof) in validated.iter().zip(&source_proofs) {
        proof.validate(path)?;
    }
    root_proof.validate(&config.require_mods_root(&game_id)?)?;
    ensure_conflict_mutation_authority(
        &app,
        pool.inner(),
        disk_reconcile.inner(),
        op_lock.inner(),
        &game_id,
        paths,
        &game_guard,
    )
    .await?;
    let rename_root = canonical_root.clone();
    let rename_game_id = game_id.clone();
    let rename_group_id = group_id.clone();
    let rename_requests = renames.clone();
    let rename_plan = tokio::task::spawn_blocking(move || {
        crate::modules::library::application::mods::core_ops::plan_folder_conflict_renames(
            &rename_root,
            &rename_game_id,
            &rename_group_id,
            &rename_requests,
        )
    })
    .await??;
    if rename_plan.is_empty() {
        return Err(AppError::Validation(
            "Folder conflict resolution did not produce any filesystem changes".to_string(),
        ));
    }
    let rewrites = rename_plan.rewrites();

    let explicit_path_updates = match rewrites
        .iter()
        .map(|rewrite| {
            let from = Path::new(&rewrite.old_path)
                .strip_prefix(&canonical_root)
                .map_err(|_| {
                    AppError::Security("Conflict rewrite escapes the mods directory".to_string())
                })?
                .to_string_lossy()
                .to_string();
            let to = Path::new(&rewrite.new_path)
                .strip_prefix(&canonical_root)
                .map_err(|_| {
                    AppError::Security("Conflict rewrite escapes the mods directory".to_string())
                })?
                .to_string_lossy()
                .to_string();
            let kind = if Path::new(&from).components().count() == 1 {
                crate::modules::reconciliation::api::disk_reconcile::types::DiskReconcilePathKind::Object
            } else {
                crate::modules::reconciliation::api::disk_reconcile::types::DiskReconcilePathKind::Mod
            };
            Ok(crate::modules::reconciliation::api::disk_reconcile::types::DiskReconcilePathUpdate { from, to, kind })
        })
        .collect::<Result<Vec<_>, AppError>>()
    {
        Ok(updates) => updates,
        Err(error) => return Err(error),
    };

    let journal_steps = rename_plan
        .journal_paths()
        .into_iter()
        .enumerate()
        .map(
            |(sequence, (old_path, stage_path, new_path, expected_identity))| {
                crate::modules::mutation::api::PlannedStep::rename(
                    sequence as u32,
                    old_path,
                    new_path,
                )
                .with_stage_path(stage_path)
                .with_expected_identity(Some(expected_identity))
            },
        )
        .collect::<Vec<_>>();
    let original_recovery_scope =
        crate::modules::mutation::api::original_file_lock_scope(&journal_steps)?;
    let operation_guard = op_lock
        .acquire_operation(
            crate::modules::mutation::api::OperationPlan::new(
                "folder-conflict-rename",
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
    let suppressor = state.suppressor.clone();
    let apply_plan = rename_plan.clone();
    if let Err(error) = root_proof
        .validate(&canonical_root)
        .and_then(|()| root_proof.validate(&config.require_mods_root(&game_id)?))
        .and_then(|()| {
            validated
                .iter()
                .zip(&source_proofs)
                .try_for_each(|(path, proof)| proof.validate(path))
        })
        .and_then(|()| match recovery_id.as_deref() {
            Some(id) => crate::modules::system::api::validate_file_lock_recovery_for_paths(
                id,
                &validated
                    .iter()
                    .map(|path| path.to_path_buf())
                    .collect::<Vec<_>>(),
            ),
            None => Ok(()),
        })
    {
        mutation_lease.abort_unapplied()?;
        return Err(error);
    }
    let apply_result = crate::modules::library::application::mods::core_ops::apply_folder_conflict_rename_plan_with_retry(
            &suppressor,
            &apply_plan,
        )
    .await;
    if let Err(error) = apply_result {
        if rename_plan.is_rolled_back() {
            mark_conflict_steps_rolled_back(mutation_lease, rewrites.len())?;
            return Err(crate::modules::system::api::bind_file_lock_scope(
                error,
                &original_recovery_scope,
            ));
        } else {
            mutation_lease.fail(error.to_string())?;
        }
        return Err(error);
    }
    for sequence in 0..rewrites.len() {
        mutation_lease.mark_step_applied(sequence as u32)?;
    }

    let mut result =
        match crate::modules::reconciliation::api::disk_reconcile::emit::run_deferred_full_internal_disk_reconcile_under_lease(
            &app,
            pool.inner(),
            &game_id,
            &mutation_lease,
        )
        .await
        .and_then(
            crate::modules::reconciliation::api::disk_reconcile::emit::require_applied_reconcile,
        )
        {
            Ok(result) => result,
            Err(error) => {
                mutation_lease.begin_rollback()?;
                if let Err(rollback_error) =
                    rollback_conflict_rename_plan(&state, &rename_plan).await
                {
                    let combined = format!(
                        "{error}; conflict rename rollback failed: {rollback_error}"
                    );
                    mutation_lease.fail(combined.clone())?;
                    return Err(AppError::Io(combined));
                }
                if let Err(rollback_reconcile_error) = crate::modules::reconciliation::api::disk_reconcile::emit::run_full_internal_disk_reconcile_under_lease(
                    &app,
                    pool.inner(),
                    &game_id,
                    &mutation_lease,
                )
                .await
                .and_then(
                    crate::modules::reconciliation::api::disk_reconcile::emit::require_applied_reconcile,
                )
                {
                    let combined = format!(
                        "{error}; rollback projection failed: {rollback_reconcile_error}"
                    );
                    mutation_lease.fail(combined.clone())?;
                    return Err(AppError::Io(combined));
                }
                mark_conflict_steps_rolled_back(mutation_lease, rewrites.len())?;
                return Err(error);
            }
        };
    mutation_lease.mark_db_committed()?;
    mutation_lease.commit()?;
    let runtime_changed_paths = rewrites
        .iter()
        .map(|rewrite| rewrite.new_path.clone())
        .collect::<Vec<_>>();
    let runtime_request =
        crate::modules::reconciliation::api::runtime_sync_request_for_changed_paths(
            pool.inner(),
            &game_id,
            &canonical_root,
            &runtime_changed_paths,
            &result.changed_roots,
        )
        .await;
    crate::modules::reconciliation::api::enqueue_runtime_sync_scoped(
        &app,
        pool.inner(),
        &game_id,
        crate::modules::reconciliation::api::RuntimeSyncCause::EffectiveModsChanged,
        runtime_request,
    );
    result.path_updates.extend(explicit_path_updates);
    if !rewrites.is_empty() {
        let steps = rewrites
            .iter()
            .enumerate()
            .map(
                |(sequence, rewrite)| crate::modules::history::api::NewHistoryStep {
                    sequence: sequence as u32,
                    step_kind: "rename_path".to_string(),
                    target_scope: "folder".to_string(),
                    old_path: Some(rewrite.old_path.clone()),
                    new_path: Some(rewrite.new_path.clone()),
                    quarantine_path: None,
                    expected_identity: None,
                    before_json: None,
                    after_json: None,
                },
            )
            .collect();
        let _ = crate::modules::history::api::record_best_effort(
            pool.inner(),
            crate::modules::history::api::NewHistoryRecord::undoable(
                game_id,
                crate::modules::history::api::HistoryCategory::Rename,
                "resolve-folder-conflict",
                format!("Resolved {} folder name conflict rename(s)", rewrites.len()),
            )
            .with_params(serde_json::json!({ "count": rewrites.len() }).to_string())
            .with_steps(steps),
        )
        .await;
    }
    Ok(result)
}

#[specta::specta]
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn trash_folder_conflict_candidate(
    app: AppHandle,
    config: State<'_, ConfigService>,
    pool: State<'_, sqlx::SqlitePool>,
    state: State<'_, WatcherState>,
    disk_reconcile: State<
        '_,
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    >,
    op_lock: State<'_, MutationCoordinator>,
    game_id: String,
    path: String,
    recovery_id: Option<String>,
) -> Result<FolderConflictMutationResult, AppError> {
    let _admission = crate::modules::mutation::api::admit_immutable_mutation(
        &game_id,
        crate::modules::mutation::api::ImmutableMutationKind::FolderConflictFix,
    )?;
    let validated = validate_path(&config, &game_id, &path)?;
    let source_proof =
        crate::platform::fs::file_utils::FilesystemIdentityProof::capture(&validated)?;
    let mods_root = config.require_mods_root(&game_id)?;
    let root_proof = crate::platform::fs::file_utils::FilesystemIdentityProof::capture(&mods_root)?;
    let game_guard = disk_reconcile.game_lock(&game_id).lock_owned().await;
    root_proof.validate(&mods_root)?;
    root_proof.validate(&config.require_mods_root(&game_id)?)?;
    source_proof.validate(&validated)?;
    ensure_conflict_mutation_authority(
        &app,
        pool.inner(),
        disk_reconcile.inner(),
        op_lock.inner(),
        &game_id,
        vec![path.clone()],
        &game_guard,
    )
    .await?;
    let census_root = mods_root.clone();
    let census_game_id = game_id.clone();
    let candidate_path = validated.as_ref().to_path_buf();
    let census_candidate_path = candidate_path.clone();
    let belongs_to_active_conflict = tokio::task::spawn_blocking(move || {
        let census =
            crate::modules::reconciliation::api::disk_reconcile::disk_snapshot::collect_disk_identity_census(
                &census_root,
            )
            .map_err(|error| AppError::Internal(error.into_message()))?;
        Ok::<_, AppError>(
            crate::modules::reconciliation::api::disk_reconcile::identity_conflicts::detect_folder_name_conflicts_from_census(
                &census_game_id,
                &census,
            )
            .iter()
            .flat_map(|group| group.candidates.iter())
            .any(|candidate| {
                paths_refer_to_same_entry(&census_candidate_path, Path::new(&candidate.path))
            }),
        )
    })
    .await??;
    if !belongs_to_active_conflict {
        return Err(AppError::NotFound(
            "Folder conflict is stale or already resolved".to_string(),
        ));
    }
    let prepared =
        crate::modules::library::application::mods::trash::prepare_trash_move(&candidate_path)?;
    let operation_guard = op_lock
        .acquire_operation(
            crate::modules::mutation::api::OperationPlan::new(
                "trash-folder-conflict-candidate",
                game_id.clone(),
                vec![crate::modules::mutation::api::PlannedStep::rename(
                    0,
                    prepared.source().to_path_buf(),
                    prepared.quarantine().to_path_buf(),
                )
                .with_expected_identity(Some(source_proof.identity().to_string()))],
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
        .validate(&config.require_mods_root(&game_id)?)
        .and_then(|()| root_proof.validate(&mods_root))
        .and_then(|()| source_proof.validate(&validated))
        .and_then(|()| match recovery_id.as_deref() {
            Some(id) => crate::modules::system::api::validate_file_lock_recovery_for_paths(
                id,
                &[validated.to_path_buf()],
            ),
            None => Ok(()),
        })
    {
        mutation_lease.abort_unapplied()?;
        return Err(error);
    }
    if let Err(error) = prepared.execute_with_retry(&state).await {
        mutation_lease.mark_step_rolled_back(0)?;
        mutation_lease.begin_rollback()?;
        mutation_lease.finish_rollback()?;
        return Err(crate::modules::system::api::bind_file_lock_scope(
            error,
            &[(validated.to_path_buf(), source_proof.identity().to_string())],
        ));
    }
    mutation_lease.mark_step_applied(0)?;
    let reconcile = crate::modules::reconciliation::api::disk_reconcile::emit::run_full_internal_disk_reconcile_under_lease(
            &app,
            pool.inner(),
            &game_id,
            &mutation_lease,
        )
        .await;
    let reconcile = match reconcile {
        Ok(reconcile) if reconcile.status.applied() => reconcile,
        outcome => {
            let error = match outcome {
                Ok(reconcile) => AppError::Io(format!(
                    "Conflict trash reconcile requires attention: {:?}",
                    reconcile.status
                )),
                Err(error) => error,
            };
            mutation_lease.begin_rollback()?;
            if let Err(rollback_error) = prepared.rollback_with_retry(&state).await {
                let combined = format!("{error}; conflict trash rollback failed: {rollback_error}");
                mutation_lease.fail(combined.clone())?;
                return Err(AppError::Io(combined));
            }
            mutation_lease.mark_step_rolled_back(0)?;
            if let Err(rb_reconcile_error) = crate::modules::reconciliation::api::disk_reconcile::emit::run_full_internal_disk_reconcile_under_lease(
                &app,
                pool.inner(),
                &game_id,
                &mutation_lease,
            )
            .await
            .and_then(crate::modules::reconciliation::api::disk_reconcile::emit::require_applied_reconcile)
            {
                let combined = format!(
                    "{error}; conflict trash rollback reconcile failed: {rb_reconcile_error}"
                );
                mutation_lease.fail(combined.clone())?;
                return Err(AppError::Io(combined));
            }
            mutation_lease.finish_rollback()?;
            return Err(error);
        }
    };
    mutation_lease.mark_db_committed()?;
    mutation_lease.commit()?;
    let mut result = settle_committed_conflict_trash(Ok(reconcile));
    let quarantine_path = prepared.quarantine().to_string_lossy().into_owned();
    if let Err(error) = prepared.finalize() {
        result.sync_warning = Some(
            crate::modules::reconciliation::api::disk_reconcile::types::CommittedMutationSyncWarning {
                kind: crate::modules::reconciliation::api::disk_reconcile::types::CommittedMutationSyncWarningKind::CleanupPending,
                message: error.to_string(),
            },
        );
    }
    let mut step = crate::modules::history::api::NewHistoryStep::simple(
        0,
        "delete_conflict_candidate",
        "folder",
        Some(path.clone()),
        None,
    );
    step.quarantine_path = Some(quarantine_path);
    let _ = crate::modules::history::api::record_best_effort(
        pool.inner(),
        crate::modules::history::api::NewHistoryRecord::info_only(
            game_id,
            crate::modules::history::api::HistoryCategory::Delete,
            "trash-folder-conflict",
            format!("Removed conflict candidate '{path}'"),
        )
        .with_params(serde_json::json!({ "path": path }).to_string())
        .with_step(step),
    )
    .await;
    Ok(result)
}

mod folder_scan;
use folder_scan::*;

#[specta::specta]
#[tauri::command]
pub async fn ignore_object_conflict(
    pool: State<'_, sqlx::SqlitePool>,
    game_id: String,
    object_id: String,
    mod_ids: Vec<String>,
) -> Result<(), AppError> {
    crate::modules::workspace::api::sqlite::conflict::ignore_object_conflict(
        &pool, &game_id, &object_id, &mod_ids,
    )
    .await?;
    Ok(())
}

#[specta::specta]
#[tauri::command]
pub async fn revoke_object_conflict(
    pool: State<'_, sqlx::SqlitePool>,
    game_id: String,
    object_id: String,
) -> Result<(), AppError> {
    crate::modules::workspace::api::sqlite::conflict::revoke_object_conflict(
        &pool, &game_id, &object_id,
    )
    .await?;
    Ok(())
}

#[specta::specta]
#[tauri::command]
pub async fn list_ignored_object_conflicts(
    pool: State<'_, sqlx::SqlitePool>,
    game_id: String,
) -> Result<Vec<crate::modules::workspace::api::domain::conflicts::IgnoredConflict>, AppError> {
    let list = crate::modules::workspace::api::sqlite::conflict::list_ignored_object_conflicts(
        &pool, &game_id,
    )
    .await?;
    Ok(list)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::reconciliation::api::disk_reconcile::types::CommittedMutationSyncWarningKind;

    #[test]
    fn conflict_membership_accepts_ordinary_and_canonical_path_spellings() {
        let temp = tempfile::TempDir::new().unwrap();
        let candidate = temp.path().join("DISABLED Candidate");
        std::fs::create_dir(&candidate).unwrap();
        let canonical = candidate.canonicalize().unwrap();

        assert!(paths_refer_to_same_entry(&canonical, &candidate));
        assert!(paths_refer_to_same_entry(&canonical, &canonical));
    }

    #[test]
    fn conflict_candidate_must_belong_to_the_active_group() {
        use crate::modules::reconciliation::api::disk_reconcile::types::{
            FolderNameConflictCandidate, FolderNameConflictGroup,
        };

        let temp = tempfile::TempDir::new().unwrap();
        let candidate = temp.path().join("DISABLED Candidate");
        std::fs::create_dir(&candidate).unwrap();
        let canonical = candidate.canonicalize().unwrap();
        let groups = vec![FolderNameConflictGroup {
            group_id: "current".to_string(),
            identity: "candidate".to_string(),
            display_name: "Candidate".to_string(),
            candidates: vec![FolderNameConflictCandidate {
                path: candidate.to_string_lossy().to_string(),
                folder_name: "DISABLED Candidate".to_string(),
                base_name: "Candidate".to_string(),
                is_enabled: false,
            }],
        }];

        assert!(conflict_group_contains_candidate(
            &groups, "current", &canonical
        ));
        assert!(!conflict_group_contains_candidate(
            &groups, "stale", &canonical
        ));
    }

    #[test]
    fn committed_trash_reconcile_failure_is_returned_as_typed_data() {
        let result = settle_committed_conflict_trash(Err(AppError::Io(
            "injected terminal reconcile failure".to_string(),
        )));

        assert!(result.reconcile.is_none());
        let warning = result
            .sync_warning
            .expect("committed trash must return a retryable projection warning");
        assert_eq!(
            warning.kind,
            CommittedMutationSyncWarningKind::ReconcileFailed
        );
        assert!(warning
            .message
            .contains("injected terminal reconcile failure"));
    }

    #[test]
    fn grouped_rename_defers_runtime_sync_until_after_projection_commit() {
        let source = include_str!("mod.rs");
        let start = source
            .find("pub async fn resolve_folder_name_conflict")
            .unwrap();
        let end = source[start..]
            .find("pub async fn trash_folder_conflict_candidate")
            .map(|offset| start + offset)
            .unwrap();
        let command = &source[start..end];

        let game_lock = command.find("game_lock").unwrap();
        let admission = command.find("admit_immutable_mutation").unwrap();
        assert!(admission < game_lock);
        let plan = command.find("plan_folder_conflict_renames").unwrap();
        let lease = command.find("acquire_operation").unwrap();
        let rename = command.find("apply_folder_conflict_rename_plan").unwrap();
        let reconcile = command
            .find("run_deferred_full_internal_disk_reconcile_under_lease")
            .unwrap();
        let rollback = command.rfind("rollback_conflict_rename_plan").unwrap();
        let db_committed = command.find("mark_db_committed").unwrap();
        let commit = command.find("mutation_lease.commit").unwrap();
        let runtime_enqueue = command.find("enqueue_runtime_sync_scoped").unwrap();

        assert!(game_lock < plan && plan < lease && lease < rename);
        assert!(rename < reconcile && reconcile < rollback);
        assert!(reconcile < db_committed && db_committed < commit);
        assert!(commit < runtime_enqueue);
        assert!(!command.contains("drop(mutation_lease)"));
    }

    #[test]
    fn conflict_trash_admission_precedes_waiting_for_storage_locks() {
        let source = include_str!("mod.rs");
        let command = &source[source
            .find("pub async fn trash_folder_conflict_candidate")
            .unwrap()..];
        assert!(
            command.find("admit_immutable_mutation").unwrap() < command.find("game_lock").unwrap()
        );
    }
}
