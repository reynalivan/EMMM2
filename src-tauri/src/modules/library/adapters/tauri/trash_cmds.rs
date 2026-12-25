use crate::modules::library::application::mods::core_ops::{
    is_cleanable_empty_folder, scan_empty_mod_folders_in_root, CleanEmptyFolderFailure,
    CleanEmptyFoldersResult, EmptyModFolderEntry,
};
use crate::modules::library::application::mods::trash;
use crate::modules::mutation::coordinator::MutationCoordinator;
use crate::modules::settings::api::config::ConfigService;
use crate::modules::workspace::api::scanner::watcher::WatcherState;
use crate::platform::fs::guard::validate_mod_target_path;
use crate::shared::errors::AppError;
use tauri::{AppHandle, Manager};

#[specta::specta]
#[tauri::command]
pub async fn delete_mod(
    app: AppHandle,
    path: String,
    game_id: String,
    recovery_id: Option<String>,
) -> Result<trash::DeleteModResult, AppError> {
    let config = app.state::<ConfigService>();
    let pool = app.state::<sqlx::SqlitePool>();
    let state = app.state::<WatcherState>();
    let disk_reconcile = app.state::<
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    >();
    let op_lock = app.state::<MutationCoordinator>();
    let _admission = crate::modules::mutation::api::admit_immutable_mutation(
        &game_id,
        crate::modules::mutation::api::ImmutableMutationKind::StructuralMutation,
    )?;

    // `game_id` is required: it names the mods root the path must sit inside.
    // Without it the delete used to skip containment entirely and trash any
    // absolute path the caller sent.
    let validated = validate_mod_target_path(&config, &game_id, &path)?;
    if let Some(id) = &recovery_id {
        crate::modules::system::api::validate_file_lock_recovery(id, &validated)?;
    }
    let source_proof =
        crate::platform::fs::file_utils::FilesystemIdentityProof::capture(&validated)?;
    let root = config.require_mods_root(&game_id)?;
    let root_proof = crate::platform::fs::file_utils::FilesystemIdentityProof::capture(&root)?;
    let preflight_paths = [validated.to_string_lossy().to_string()];
    crate::modules::reconciliation::api::disk_reconcile::emit::ensure_mutation_preflight_for_paths(
        &app,
        pool.inner(),
        &game_id,
        Some(&preflight_paths),
    )
    .await?;

    let game_guard = disk_reconcile.game_lock(&game_id).lock_owned().await;
    root_proof.validate(&root)?;
    root_proof.validate(&config.require_mods_root(&game_id)?)?;
    source_proof.validate(&validated)?;
    disk_reconcile.ensure_core_ready_for_mutation(&game_id)?;
    let prepared = trash::prepare_trash_move(validated.as_ref())?;
    let operation_guard = op_lock
        .acquire_operation(
            crate::modules::mutation::api::OperationPlan::new(
                "delete-mod",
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
        .and_then(|()| root_proof.validate(&root))
        .and_then(|()| source_proof.validate(&validated))
        .and_then(|()| match &recovery_id {
            Some(id) => crate::modules::system::api::validate_file_lock_recovery(id, &validated),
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
        return Err(error);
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
                    "Delete reconcile requires attention: {:?}",
                    reconcile.status
                )),
                Err(error) => error,
            };
            mutation_lease.begin_rollback()?;
            if let Err(rollback_error) = prepared.rollback_with_retry(&state).await {
                let combined = format!("{error}; delete rollback failed: {rollback_error}");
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
                let combined = format!("{error}; delete rollback reconcile failed: {rb_reconcile_error}");
                mutation_lease.fail(combined.clone())?;
                return Err(AppError::Io(combined));
            }
            mutation_lease.finish_rollback()?;
            return Err(error);
        }
    };
    mutation_lease.mark_db_committed()?;
    mutation_lease.commit()?;

    // Capture deterministic Recycle Bin restore metadata in Action History (fail-open).
    let raw_info_json = std::fs::read(prepared.quarantine().join("info.json"))
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok());
    let delete_safety = crate::modules::history::api::lookup_mod_safety_for_paths(
        pool.inner(),
        &game_id,
        &root,
        &[prepared.source().to_path_buf()],
    )
    .await
    .into_iter()
    .next();
    let (is_safe, safety_source) = delete_safety
        .map(|(_, s, src)| (Some(s), Some(src)))
        .unwrap_or((None, None));
    let mod_meta = serde_json::json!({
        "raw_info_json": raw_info_json,
        "is_safe": is_safe,
        "safety_source": safety_source,
    })
    .to_string();
    let delete_name = prepared
        .source()
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("mod");
    let mut del_step = crate::modules::history::api::NewHistoryStep::simple(
        0,
        "move_to_recycle_bin",
        "mod",
        Some(prepared.source().to_string_lossy().into_owned()),
        None,
    )
    .with_before_json(Some(mod_meta));
    del_step.quarantine_path = Some(prepared.quarantine().to_string_lossy().into_owned());
    del_step.expected_identity = Some(source_proof.identity().to_string());
    let history_id = crate::modules::history::api::record_best_effort(
        pool.inner(),
        crate::modules::history::api::NewHistoryRecord::undoable(
            game_id.clone(),
            crate::modules::history::api::HistoryCategory::Delete,
            "delete-mod",
            format!("Deleted {delete_name}"),
        )
        .with_params(serde_json::json!({ "name": delete_name }).to_string())
        .with_source_epoch(Some(root_proof.identity().to_string()))
        .with_step(del_step),
    )
    .await;

    let mut result = trash::DeleteModResult {
        collection_impact: reconcile.collection_reference_impact,
        sync_warning: None,
        history_id,
    };
    if let Err(error) = prepared.finalize() {
        result.sync_warning = Some(
            crate::modules::reconciliation::api::disk_reconcile::types::CommittedMutationSyncWarning {
                kind: crate::modules::reconciliation::api::disk_reconcile::types::CommittedMutationSyncWarningKind::CleanupPending,
                message: error.to_string(),
            },
        );
    }
    Ok(result)
}

#[specta::specta]
#[tauri::command]
pub async fn scan_empty_mod_folders(
    app: AppHandle,
    game_id: String,
) -> Result<Vec<EmptyModFolderEntry>, AppError> {
    let config = app.state::<ConfigService>();
    let root = config.require_mods_root(&game_id)?;
    tokio::task::spawn_blocking(move || scan_empty_mod_folders_in_root(&root))
        .await
        .map_err(|error| AppError::Io(format!("Empty folder scan failed: {error}")))?
}

struct PreparedEmptyFolder {
    original_path: String,
    canonical_path: std::path::PathBuf,
    proof: crate::platform::fs::file_utils::FilesystemIdentityProof,
    prepared: trash::PreparedTrashMove,
}

async fn rollback_prepared_empty_folders(
    items: &[PreparedEmptyFolder],
    applied_count: usize,
    state: &WatcherState,
    mutation_lease: &crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskMutationLease,
    root_cause: AppError,
) -> Result<AppError, String> {
    if let Err(err) = mutation_lease.begin_rollback() {
        return Ok(AppError::Io(format!(
            "{root_cause}; could not begin rollback: {err}"
        )));
    }
    for index in (0..applied_count).rev() {
        if let Err(err) = items[index].prepared.rollback_with_retry(state).await {
            return Err(format!("{root_cause}; empty folder rollback failed: {err}"));
        }
        if let Err(err) =
            mutation_lease.mark_step_rolled_back(u32::try_from(index).unwrap_or(u32::MAX))
        {
            return Err(format!(
                "{root_cause}; rollback step bookkeeping failed: {err}"
            ));
        }
    }
    Ok(root_cause)
}

/// Moves confirmed empty or sidecar-only folders into the OS Recycle Bin under transactional mutation guards.
#[specta::specta]
#[tauri::command]
pub async fn clean_empty_mod_folders(
    app: AppHandle,
    game_id: String,
    paths: Vec<String>,
) -> Result<CleanEmptyFoldersResult, AppError> {
    if paths.is_empty() {
        return Ok(CleanEmptyFoldersResult {
            deleted_paths: Vec::new(),
            failed: Vec::new(),
            sync_warning: None,
        });
    }

    let config = app.state::<ConfigService>();
    let pool = app.state::<sqlx::SqlitePool>();
    let state = app.state::<WatcherState>();
    let disk_reconcile = app.state::<
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    >();
    let op_lock = app.state::<MutationCoordinator>();
    let _admission = crate::modules::mutation::api::admit_immutable_mutation(
        &game_id,
        crate::modules::mutation::api::ImmutableMutationKind::StructuralMutation,
    )?;

    let root = config.require_mods_root(&game_id)?;
    let canonical_root = root.canonicalize()?;
    let mut validated_targets = Vec::with_capacity(paths.len());
    for raw_path in &paths {
        let validated = validate_mod_target_path(&config, &game_id, raw_path)?;
        validated_targets.push(validated);
    }

    validated_targets.sort_by_key(|item| item.components().count());
    let mut unique_targets = Vec::new();
    for candidate in validated_targets {
        let covered_by_parent =
            unique_targets
                .iter()
                .any(|kept: &crate::platform::fs::guard::ValidatedPath| {
                    candidate.starts_with(kept.as_ref())
                });
        if !covered_by_parent {
            unique_targets.push(candidate);
        }
    }

    let preflight_paths: Vec<String> = unique_targets
        .iter()
        .map(|item| item.to_string_lossy().into_owned())
        .collect();
    crate::modules::reconciliation::api::disk_reconcile::emit::ensure_mutation_preflight_for_paths(
        &app,
        pool.inner(),
        &game_id,
        Some(&preflight_paths),
    )
    .await?;

    let game_guard = disk_reconcile.game_lock(&game_id).lock_owned().await;
    let root_proof = crate::platform::fs::file_utils::FilesystemIdentityProof::capture(&root)?;
    root_proof.validate(&root)?;
    root_proof.validate(&config.require_mods_root(&game_id)?)?;
    disk_reconcile.ensure_core_ready_for_mutation(&game_id)?;

    let mut prepared_items = Vec::new();
    let mut failed = Vec::new();
    for validated in unique_targets {
        let display_path = validated.original().to_string();
        if !validated.exists() {
            failed.push(CleanEmptyFolderFailure {
                path: display_path,
                error: "Folder no longer exists".to_string(),
            });
            continue;
        }
        let validated_path_for_check = validated.as_ref().to_path_buf();
        let root_for_check = canonical_root.clone();
        let is_cleanable = tokio::task::spawn_blocking(move || {
            is_cleanable_empty_folder(&validated_path_for_check, &root_for_check)
        })
        .await
        .map_err(|error| AppError::Internal(format!("Empty folder check failed: {error}")))??;
        if !is_cleanable {
            failed.push(CleanEmptyFolderFailure {
                path: display_path,
                error: "Folder is not empty or contains protected files".to_string(),
            });
            continue;
        }
        let proof =
            crate::platform::fs::file_utils::FilesystemIdentityProof::capture(validated.as_ref())?;
        let prepared = trash::prepare_trash_move(validated.as_ref())?;
        prepared_items.push(PreparedEmptyFolder {
            original_path: display_path,
            canonical_path: validated.into_path_buf(),
            proof,
            prepared,
        });
    }

    if prepared_items.is_empty() {
        return Ok(CleanEmptyFoldersResult {
            deleted_paths: Vec::new(),
            failed,
            sync_warning: None,
        });
    }

    let steps = prepared_items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            crate::modules::mutation::api::PlannedStep::rename(
                u32::try_from(index).unwrap_or(u32::MAX),
                item.prepared.source().to_path_buf(),
                item.prepared.quarantine().to_path_buf(),
            )
            .with_expected_identity(Some(item.proof.identity().to_string()))
        })
        .collect();

    let operation_guard = op_lock
        .acquire_operation(
            crate::modules::mutation::api::OperationPlan::new(
                "delete-empty-folders",
                game_id.clone(),
                steps,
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

    let items_for_verify: Vec<(
        String,
        std::path::PathBuf,
        crate::platform::fs::file_utils::FilesystemIdentityProof,
    )> = prepared_items
        .iter()
        .map(|item| {
            (
                item.original_path.clone(),
                item.canonical_path.clone(),
                item.proof.clone(),
            )
        })
        .collect();
    let root_for_verify = canonical_root.clone();
    let item_validation = tokio::task::spawn_blocking(move || {
        for (original_path, canonical_path, proof) in items_for_verify {
            proof.validate(&canonical_path)?;
            if !is_cleanable_empty_folder(&canonical_path, &root_for_verify)? {
                return Err(AppError::Validation(format!(
                    "Folder changed before cleanup and is no longer empty: {original_path}"
                )));
            }
        }
        Ok::<(), AppError>(())
    })
    .await
    .map_err(|error| AppError::Internal(format!("Empty folder verify failed: {error}")))?;
    let lease_validation = config
        .require_mods_root(&game_id)
        .and_then(|current_root| root_proof.validate(&current_root))
        .and_then(|()| root_proof.validate(&root))
        .and(item_validation);
    if let Err(error) = lease_validation {
        mutation_lease.abort_unapplied()?;
        return Err(error);
    }

    for (index, item) in prepared_items.iter().enumerate() {
        if let Err(error) = item.prepared.execute_with_retry(&state).await {
            match rollback_prepared_empty_folders(
                &prepared_items,
                index,
                &state,
                &mutation_lease,
                error,
            )
            .await
            {
                Ok(final_error) => {
                    let _ = mutation_lease.finish_rollback();
                    return Err(final_error);
                }
                Err(fatal) => {
                    mutation_lease.fail(fatal.clone())?;
                    return Err(AppError::Io(fatal));
                }
            }
        }
        mutation_lease.mark_step_applied(u32::try_from(index).unwrap_or(u32::MAX))?;
    }

    let reconcile_paths: Vec<String> = prepared_items
        .iter()
        .map(|item| item.canonical_path.to_string_lossy().into_owned())
        .collect();
    let reconcile = crate::modules::reconciliation::api::disk_reconcile::emit::run_internal_disk_reconcile_with_path_hints_under_lease(
        &app,
        pool.inner(),
        &game_id,
        reconcile_paths,
        Vec::new(),
        &mutation_lease,
    )
    .await;

    let reconcile_error = match reconcile {
        Ok(result) if result.status.applied() => None,
        Ok(result) => Some(AppError::Io(format!(
            "Empty folder cleanup reconcile requires attention: {:?}",
            result.status
        ))),
        Err(error) => Some(error),
    };
    if let Some(error) = reconcile_error {
        let rollback_err = match rollback_prepared_empty_folders(
            &prepared_items,
            prepared_items.len(),
            &state,
            &mutation_lease,
            error,
        )
        .await
        {
            Ok(err) => err,
            Err(fatal) => {
                mutation_lease.fail(fatal.clone())?;
                return Err(AppError::Io(fatal));
            }
        };
        if let Err(rb_reconcile_error) = crate::modules::reconciliation::api::disk_reconcile::emit::run_full_internal_disk_reconcile_under_lease(
            &app,
            pool.inner(),
            &game_id,
            &mutation_lease,
        )
        .await
        .and_then(crate::modules::reconciliation::api::disk_reconcile::emit::require_applied_reconcile)
        {
            let combined = format!("{rollback_err}; rollback reconcile failed: {rb_reconcile_error}");
            mutation_lease.fail(combined.clone())?;
            return Err(AppError::Io(combined));
        }
        mutation_lease.finish_rollback()?;
        return Err(rollback_err);
    }

    mutation_lease.mark_db_committed()?;
    mutation_lease.commit()?;

    let mut deleted_paths = Vec::with_capacity(prepared_items.len());
    let mut finalize_warnings = Vec::new();
    for item in &prepared_items {
        deleted_paths.push(item.original_path.clone());
        if let Err(error) = item.prepared.finalize() {
            finalize_warnings.push(format!("{}: {}", item.original_path, error));
        }
    }

    let sync_warning = (!finalize_warnings.is_empty()).then(|| {
        crate::modules::reconciliation::api::disk_reconcile::types::CommittedMutationSyncWarning {
            kind: crate::modules::reconciliation::api::disk_reconcile::types::CommittedMutationSyncWarningKind::CleanupPending,
            message: finalize_warnings.join("; "),
        }
    });

    if !deleted_paths.is_empty() {
        let steps: Vec<crate::modules::history::api::NewHistoryStep> = prepared_items
            .iter()
            .enumerate()
            .map(|(idx, item)| crate::modules::history::api::NewHistoryStep {
                sequence: idx as u32,
                step_kind: "move_to_recycle_bin".to_string(),
                target_scope: "folder".to_string(),
                old_path: Some(item.original_path.clone()),
                new_path: None,
                quarantine_path: Some(item.prepared.quarantine().to_string_lossy().into_owned()),
                expected_identity: Some(item.proof.identity().to_string()),
                before_json: None,
                after_json: None,
            })
            .collect();
        let count = steps.len();
        let _ = crate::modules::history::api::record_best_effort(
            pool.inner(),
            crate::modules::history::api::NewHistoryRecord::undoable(
                game_id,
                crate::modules::history::api::HistoryCategory::Delete,
                "clean-empty-folders",
                format!("Cleaned {count} empty folder(s)"),
            )
            .with_params(serde_json::json!({ "count": count }).to_string())
            .with_source_epoch(Some(root_proof.identity().to_string()))
            .with_steps(steps),
        )
        .await;
    }

    Ok(CleanEmptyFoldersResult {
        deleted_paths,
        failed,
        sync_warning,
    })
}

#[cfg(test)]
#[path = "tests/trash_cmds_tests.rs"]
mod tests;
