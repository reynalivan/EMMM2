use std::path::Path;

use tauri::{AppHandle, State};

use crate::modules::mutation::coordinator::MutationCoordinator;
use crate::modules::workspace::application::scanner::watcher::WatcherState;

use crate::modules::library::application::mods::core_ops::FolderConflictRename;
use crate::modules::settings::application::config::ConfigService;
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
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct FolderConflictMutationResult {
    pub reconcile: Option<crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileResult>,
    pub sync_warning: Option<crate::modules::reconciliation::application::disk_reconcile::types::CommittedMutationSyncWarning>,
}

fn settle_committed_conflict_trash(
    outcome: Result<
        crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileResult,
        AppError,
    >,
) -> FolderConflictMutationResult {
    let settlement = crate::modules::reconciliation::application::disk_reconcile::emit::settle_committed_reconcile(outcome);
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
    mutation_lease: crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskMutationLease,
    step_count: usize,
) -> Result<(), AppError> {
    mutation_lease.begin_rollback()?;
    for sequence in (0..step_count).rev() {
        mutation_lease.mark_step_rolled_back(sequence as u32)?;
    }
    mutation_lease.finish_rollback()
}

async fn ensure_conflict_mutation_authority(
    app: &AppHandle,
    pool: &sqlx::SqlitePool,
    disk_reconcile: &crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState,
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
    crate::modules::reconciliation::application::disk_reconcile::emit::mutation_preflight_report_under_game_lock(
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
        paths
            .into_iter()
            .zip(validated)
            .map(|(requested_path, validated_path)| {
                let validated_path = validated_path.to_string_lossy();
                let mut detail = scan_folder_summary(
                    &validated_path,
                    path_is_enabled(Path::new(validated_path.as_ref())),
                )?;
                detail.path = requested_path;
                Ok(detail)
            })
            .collect::<Result<Vec<_>, AppError>>()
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
    let mods_root = config
        .mods_root_for(&game_id)
        .ok_or_else(|| AppError::NotFound("Game mods path not found".to_string()))?;
    let census_game_id = game_id.clone();
    let census_group_id = group_id.clone();
    let census_candidate_path = candidate_path.clone();
    let is_current_candidate = tokio::task::spawn_blocking(move || {
        let census = crate::modules::reconciliation::application::disk_reconcile::disk_snapshot::collect_disk_identity_census(
            &mods_root,
        )
        .map_err(|error| AppError::Internal(error.into_message()))?;
        let conflicts = crate::modules::reconciliation::application::disk_reconcile::identity_conflicts::detect_folder_name_conflicts_from_census(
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
    disk_reconcile: State<'_, crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState>,
    op_lock: State<'_, MutationCoordinator>,
    game_id: String,
    group_id: String,
    renames: Vec<FolderConflictRename>,
    recovery_id: Option<String>,
) -> Result<
    crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileResult,
    AppError,
> {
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
    let mods_root = config
        .mods_root_for(&game_id)
        .ok_or_else(|| AppError::NotFound("Game mods path not found".to_string()))?;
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
    root_proof.validate(
        &config
            .mods_root_for(&game_id)
            .ok_or_else(|| AppError::NotFound("Game mods path not found".into()))?,
    )?;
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
                crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcilePathKind::Object
            } else {
                crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcilePathKind::Mod
            };
            Ok(crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcilePathUpdate { from, to, kind })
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
    let mutation_lease = crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskMutationLease::from_ready_durable_guard(
        disk_reconcile.inner(),
        &game_id,
        game_guard,
        operation_guard,
    )?;
    let suppressor = state.suppressor.clone();
    let apply_plan = rename_plan.clone();
    if let Err(error) = root_proof
        .validate(&canonical_root)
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
        match crate::modules::reconciliation::application::disk_reconcile::emit::run_deferred_full_internal_disk_reconcile_under_lease(
            &app,
            pool.inner(),
            &game_id,
            &mutation_lease,
        )
        .await
        .and_then(
            crate::modules::reconciliation::application::disk_reconcile::emit::require_applied_reconcile,
        )
        {
            Ok(result) => result,
            Err(error) => {
                if let Err(rollback_error) =
                    rollback_conflict_rename_plan(&state, &rename_plan).await
                {
                    let combined = format!(
                        "{error}; conflict rename rollback failed: {rollback_error}"
                    );
                    mutation_lease.fail(combined.clone())?;
                    return Err(AppError::Io(combined));
                }
                if let Err(rollback_reconcile_error) = crate::modules::reconciliation::application::disk_reconcile::emit::run_full_internal_disk_reconcile_under_lease(
                    &app,
                    pool.inner(),
                    &game_id,
                    &mutation_lease,
                )
                .await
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
    disk_reconcile: State<'_, crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState>,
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
    let mods_root = config
        .mods_root_for(&game_id)
        .ok_or_else(|| AppError::NotFound("Game mods path not found".to_string()))?;
    let root_proof = crate::platform::fs::file_utils::FilesystemIdentityProof::capture(&mods_root)?;
    let game_guard = disk_reconcile.game_lock(&game_id).lock_owned().await;
    root_proof.validate(&mods_root)?;
    root_proof.validate(
        &config
            .mods_root_for(&game_id)
            .ok_or_else(|| AppError::NotFound("Game mods path not found".into()))?,
    )?;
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
            crate::modules::reconciliation::application::disk_reconcile::disk_snapshot::collect_disk_identity_census(
                &census_root,
            )
            .map_err(|error| AppError::Internal(error.into_message()))?;
        Ok::<_, AppError>(
            crate::modules::reconciliation::application::disk_reconcile::identity_conflicts::detect_folder_name_conflicts_from_census(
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
    let mutation_lease = crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskMutationLease::from_ready_durable_guard(
        disk_reconcile.inner(),
        &game_id,
        game_guard,
        operation_guard,
    )?;
    if let Err(error) = root_proof
        .validate(
            &config
                .mods_root_for(&game_id)
                .ok_or_else(|| AppError::NotFound("Game mods path not found".into()))?,
        )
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
    let reconcile = crate::modules::reconciliation::application::disk_reconcile::emit::run_full_internal_disk_reconcile_under_lease(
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
            if let Err(rb_reconcile_error) = crate::modules::reconciliation::application::disk_reconcile::emit::run_full_internal_disk_reconcile_under_lease(
                &app,
                pool.inner(),
                &game_id,
                &mutation_lease,
            )
            .await
            .and_then(crate::modules::reconciliation::application::disk_reconcile::emit::require_applied_reconcile)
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
    if let Err(error) = prepared.finalize() {
        result.sync_warning = Some(
            crate::modules::reconciliation::application::disk_reconcile::types::CommittedMutationSyncWarning {
                kind: crate::modules::reconciliation::application::disk_reconcile::types::CommittedMutationSyncWarningKind::CleanupPending,
                message: error.to_string(),
            },
        );
    }
    Ok(result)
}

fn paths_refer_to_same_entry(canonical_path: &Path, candidate: &Path) -> bool {
    candidate
        .canonicalize()
        .is_ok_and(|canonical_candidate| canonical_candidate == canonical_path)
}

fn conflict_group_contains_candidate(
    groups: &[crate::modules::reconciliation::application::disk_reconcile::types::FolderNameConflictGroup],
    group_id: &str,
    candidate_path: &Path,
) -> bool {
    groups
        .iter()
        .find(|group| group.group_id == group_id)
        .is_some_and(|group| {
            group.candidates.iter().any(|candidate| {
                paths_refer_to_same_entry(candidate_path, Path::new(&candidate.path))
            })
        })
}

fn path_is_enabled(path: &Path) -> bool {
    !path.components().any(|component| {
        component
            .as_os_str()
            .to_str()
            .is_some_and(crate::modules::workspace::domain::normalizer::is_disabled_folder)
    })
}

fn scan_folder_summary(
    path_str: &str,
    is_enabled: bool,
) -> Result<FolderConflictSummary, AppError> {
    let path = Path::new(path_str);
    let folder_name = folder_name_for_scan(path, path_str)?;
    let scan = scan_folder(path)?;

    Ok(FolderConflictSummary {
        path: path_str.to_string(),
        folder_name,
        is_enabled,
        total_size: scan.total_size,
        file_count: scan.file_count,
        partial: scan.partial,
        warnings: scan.warnings,
        created_at: scan.created_at,
        modified_at: scan.modified_at,
        files: scan.files,
        thumbnail_path: scan.thumbnail_path,
    })
}

fn folder_name_for_scan(path: &Path, path_str: &str) -> Result<String, AppError> {
    if !path.exists() || !path.is_dir() {
        return Err(AppError::Io(format!(
            "Path does not exist or is not a directory: {path_str}"
        )));
    }
    Ok(path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default())
}

struct FolderScan {
    total_size: u64,
    file_count: usize,
    partial: bool,
    warnings: Vec<String>,
    created_at: Option<u64>,
    modified_at: Option<u64>,
    files: Vec<String>,
    thumbnail_path: Option<String>,
}

fn scan_folder(path: &Path) -> Result<FolderScan, AppError> {
    const MAX_SCANNED_FILES: usize = 100_000;
    let mut total_size: u64 = 0;
    let mut file_count = 0usize;
    let mut partial = false;
    let mut warnings = Vec::new();
    let mut files = Vec::new();
    let mut thumbnail_path = None;

    let (created_at, modified_at) = path
        .metadata()
        .ok()
        .map(|m| {
            let created = m
                .created()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as u64);
            let modified = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as u64);
            (created, modified)
        })
        .unwrap_or((None, None));

    for entry in walkdir::WalkDir::new(path).follow_links(false) {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                partial = true;
                if warnings.is_empty() {
                    warnings.push(format!("Some entries could not be read: {error}"));
                }
                continue;
            }
        };
        if !entry.file_type().is_file() {
            continue;
        }
        if file_count >= MAX_SCANNED_FILES {
            partial = true;
            warnings.push(format!(
                "Folder detail scan stopped after {MAX_SCANNED_FILES} files"
            ));
            break;
        }
        file_count += 1;
        let entry_path = entry.path();
        let name = entry_path
            .strip_prefix(path)
            .unwrap_or(entry_path)
            .to_string_lossy()
            .to_string();

        let name_lower = name.to_lowercase();
        if thumbnail_path.is_none()
            && (name_lower == "preview.png"
                || name_lower == "preview.jpg"
                || name_lower == "thumbnail.png"
                || name_lower == "thumbnail.jpg")
            && !name.contains('/')
            && !name.contains('\\')
        {
            thumbnail_path = Some(entry_path.to_string_lossy().to_string());
        }
        if files.len() < 15 {
            files.push(name.clone());
        }

        let size = match entry.metadata() {
            Ok(metadata) => metadata.len(),
            Err(error) => {
                partial = true;
                if warnings.len() < 3 {
                    warnings.push(format!("Could not read metadata for '{name}': {error}"));
                }
                0
            }
        };
        total_size = total_size.saturating_add(size);
    }

    Ok(FolderScan {
        total_size,
        file_count,
        partial,
        warnings,
        created_at,
        modified_at,
        files,
        thumbnail_path,
    })
}

#[specta::specta]
#[tauri::command]
pub async fn ignore_object_conflict(
    pool: State<'_, sqlx::SqlitePool>,
    game_id: String,
    object_id: String,
    mod_ids: Vec<String>,
) -> Result<(), AppError> {
    crate::modules::workspace::adapters::sqlite::conflict::ignore_object_conflict(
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
    crate::modules::workspace::adapters::sqlite::conflict::revoke_object_conflict(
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
) -> Result<Vec<crate::modules::workspace::domain::conflicts::IgnoredConflict>, AppError> {
    let list =
        crate::modules::workspace::adapters::sqlite::conflict::list_ignored_object_conflicts(
            &pool, &game_id,
        )
        .await?;
    Ok(list)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::reconciliation::application::disk_reconcile::types::CommittedMutationSyncWarningKind;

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
        use crate::modules::reconciliation::application::disk_reconcile::types::{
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
        let source = include_str!("conflict_cmds.rs");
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
        let source = include_str!("conflict_cmds.rs");
        let command = &source[source
            .find("pub async fn trash_folder_conflict_candidate")
            .unwrap()..];
        assert!(
            command.find("admit_immutable_mutation").unwrap() < command.find("game_lock").unwrap()
        );
    }
}
