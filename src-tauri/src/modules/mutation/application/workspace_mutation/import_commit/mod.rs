use crate::modules::ingestion::application::import_batch::placement::{
    append_target_subpath, resolve_existing_object_directory,
};
use crate::modules::ingestion::application::import_batch::types::{
    CommitImportBatchInput, ImportBatchReport, ImportDecision, ImportFlow, ImportItem,
    ImportItemStatus, SourceFingerprint,
};
use crate::modules::matching::application::deep_matcher::{EntryKind, MasterDb};
use crate::modules::workspace::application::scanner::watcher::WatcherState;
use crate::shared::errors::AppError;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};
use tauri::{Emitter, Manager};

mod planning;
mod proofs;
use planning::*;
pub use proofs::*;

pub fn rollback_move_journal(journal: &[MoveJournalEntry]) -> Result<(), AppError> {
    let mut failures = Vec::new();
    for entry in journal.iter().rev() {
        if !entry.target.exists() {
            continue;
        }
        let Some(target_proof) = entry.target_proof.as_ref() else {
            failures.push(format!(
                "rollback target ownership is unavailable: {}",
                entry.target.display()
            ));
            continue;
        };
        if target_proof.validate(&entry.target).is_err() {
            failures.push(format!(
                "rollback target identity changed: {}",
                entry.target.display()
            ));
            continue;
        }
        if entry.source.exists() {
            if entry.source_identity.is_none()
                || crate::platform::fs::file_utils::filesystem_identity(&entry.source)
                    != entry.source_identity
            {
                failures.push(format!(
                    "rollback source was reoccupied: {}",
                    entry.source.display()
                ));
                continue;
            }
            let cleanup =
                crate::platform::fs::file_utils::remove_owned_path(&entry.target, target_proof);
            if let Err(error) = cleanup {
                failures.push(format!(
                    "could not remove owned rollback target '{}': {error}",
                    entry.target.display()
                ));
            }
            continue;
        }
        if let Some(parent) = entry.source.parent() {
            if let Err(error) = std::fs::create_dir_all(parent) {
                failures.push(format!(
                    "could not recreate '{}': {error}",
                    parent.display()
                ));
                continue;
            }
        }
        if let Err(error) = crate::platform::fs::file_utils::rename_cross_drive_fallback(
            &entry.target,
            &entry.source,
        ) {
            failures.push(format!(
                "{} -> {}: {error}",
                entry.target.display(),
                entry.source.display()
            ));
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(AppError::Io(format!(
            "Import rollback was incomplete: {}",
            failures.join("; ")
        )))
    }
}

pub async fn commit_import_batch(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    input: CommitImportBatchInput,
    master_db: &MasterDb,
) -> Result<ImportBatchReport, AppError> {
    let mut batch =
        crate::modules::ingestion::adapters::sqlite::import_batch::get_batch(pool, &input.batch_id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("Import batch '{}'", input.batch_id)))?;
    let requested_ids = validate_selected_items(&batch.items, &input.item_ids)?;
    let archive_pending_ids = batch
        .items
        .iter()
        .filter(|item| {
            requested_ids.contains(&item.id) && item.result.as_deref() == Some("archive_pending")
        })
        .map(|item| item.id.clone())
        .collect::<BTreeSet<_>>();
    if batch.flow == ImportFlow::ReadyToMove && !archive_pending_ids.is_empty() {
        return resume_ready_to_move_archive_finalization(app, pool, &batch).await;
    }
    let mods_root =
        crate::modules::games::adapters::sqlite::game::get_mod_path(pool, &batch.game_id)
            .await?
            .ok_or_else(|| AppError::Validation("Game has no configured mods path".to_string()))?;
    let canonical_root = Path::new(&mods_root).canonicalize().map_err(|error| {
        AppError::Validation(format!("Configured mods path is unavailable: {error}"))
    })?;
    let root_proof =
        crate::platform::fs::file_utils::FilesystemIdentityProof::capture(&canonical_root)?;
    let _admission = crate::modules::mutation::api::admit_immutable_mutation(
        &batch.game_id,
        crate::modules::mutation::api::ImmutableMutationKind::StructuralMutation,
    )?;
    let safe_mode_active = app
        .state::<crate::modules::settings::application::config::ConfigService>()
        .get_settings()
        .safety
        .runtime_safe_mode_for(&batch.game_id);
    if batch
        .items
        .iter()
        .any(|item| requested_ids.contains(&item.id) && item.status == ImportItemStatus::Committing)
    {
        recover_interrupted_commits(
            app,
            pool,
            &batch,
            &requested_ids,
            master_db,
            &canonical_root,
            safe_mode_active,
        )
        .await?;
        batch = crate::modules::ingestion::adapters::sqlite::import_batch::get_batch(
            pool,
            &input.batch_id,
        )
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Import batch '{}'", input.batch_id)))?;
    }
    let recovery_ids = batch
        .items
        .iter()
        .filter(|item| {
            requested_ids.contains(&item.id)
                && matches!(
                    item.status,
                    ImportItemStatus::Partial
                        | ImportItemStatus::Reconciling
                        | ImportItemStatus::MetadataPending
                        | ImportItemStatus::FinalizingMetadata
                )
        })
        .map(|item| item.id.clone())
        .collect::<BTreeSet<_>>();
    if !recovery_ids.is_empty() {
        return resume_committed_items(
            app,
            pool,
            &batch,
            &recovery_ids,
            master_db,
            &mods_root,
            &canonical_root,
        )
        .await;
    }
    let recovered_collisions = batch
        .items
        .iter()
        .filter(|item| {
            requested_ids.contains(&item.id) && item.result.as_deref() == Some("collision")
        })
        .count() as u32;
    let recovered_failures = batch
        .items
        .iter()
        .filter(|item| requested_ids.contains(&item.id) && item.status == ImportItemStatus::Failed)
        .count() as u32;
    let selected_ids = batch
        .items
        .iter()
        .filter(|item| requested_ids.contains(&item.id) && item.status == ImportItemStatus::Ready)
        .map(|item| item.id.clone())
        .collect::<BTreeSet<_>>();
    if selected_ids.is_empty() {
        crate::modules::ingestion::adapters::sqlite::import_batch::finish_batch_from_items(
            pool, &batch.id,
        )
        .await?;
        return Ok(ImportBatchReport {
            batch_id: batch.id,
            moved: 0,
            reallocated: 0,
            created_canonical_folders: 0,
            skipped: recovered_collisions,
            collisions: recovered_collisions,
            metadata_pending: 0,
            failed: recovered_failures,
        });
    }
    let staging_root = app.path().app_data_dir()?.join("import-staging");
    let ready_to_move_root = if batch.flow == ImportFlow::ReadyToMove {
        Some(
            crate::modules::ingestion::api::import_batch::ready_to_move::resolve_mod_inbox_root(
                app,
                pool,
                &batch.game_id,
                None,
            )
            .await?,
        )
    } else {
        None
    };
    let mut plans = Vec::with_capacity(selected_ids.len());
    for item in batch
        .items
        .iter()
        .filter(|item| selected_ids.contains(&item.id))
    {
        plans.push(
            resolve_plan(
                pool,
                &batch,
                item,
                master_db,
                &canonical_root,
                &staging_root,
                ready_to_move_root.as_deref(),
                safe_mode_active,
            )
            .await?,
        );
    }
    validate_unique_targets(&plans)?;
    for plan in &plans {
        validate_preview_fingerprint(plan)?;
    }

    let preflight_paths = plans
        .iter()
        .filter(|plan| !plan.target.exists())
        .map(|plan| plan.target.to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    if !preflight_paths.is_empty() {
        crate::modules::reconciliation::application::disk_reconcile::emit::ensure_mutation_preflight_for_paths(
            app,
            pool,
            &batch.game_id,
            Some(&preflight_paths),
        )
        .await?;
    }
    let operation_lock = app
        .try_state::<crate::modules::mutation::coordinator::MutationCoordinator>()
        .ok_or_else(|| {
            AppError::Internal("MutationCoordinator state is unavailable".to_string())
        })?;
    let disk_reconcile_state = app
        .try_state::<crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState>()
        .ok_or_else(|| AppError::Internal("DiskReconcileState is unavailable".to_string()))?;
    let game_guard = disk_reconcile_state
        .game_lock(&batch.game_id)
        .lock_owned()
        .await;
    disk_reconcile_state.ensure_core_ready_for_mutation(&batch.game_id)?;
    let current_root =
        match crate::modules::games::adapters::sqlite::game::get_mod_path(pool, &batch.game_id)
            .await
        {
            Ok(Some(root)) => root,
            Ok(None) => {
                return Err(AppError::NotFound("Game mods path not found".into()));
            }
            Err(error) => {
                return Err(error.into());
            }
        };
    validate_import_root(&root_proof, &canonical_root, Path::new(&current_root))?;
    for plan in &plans {
        plan.source_proof.validate(&plan.source)?;
        if let Some(proof) = &plan.source_root_proof {
            proof.validate()?;
        }
        plan.destination_proof.validate(&plan.target)?;
    }
    let operation_guard = operation_lock
        .acquire_operation(
            crate::modules::mutation::api::OperationPlan::new(
                "import-commit",
                batch.game_id.clone(),
                plans
                    .iter()
                    .enumerate()
                    .map(|(sequence, plan)| {
                        let step = crate::modules::mutation::api::PlannedStep::rename(
                            sequence as u32,
                            plan.source.clone(),
                            plan.target.clone(),
                        )
                        .with_expected_identity(Some(plan.source_proof.identity().to_string()));
                        match &plan.source_root_proof {
                            Some(proof) => {
                                step.with_source_root_identity(proof.proof.identity().to_string())
                            }
                            None => step,
                        }
                    })
                    .collect(),
            )
            .with_source_epoch(root_proof.identity().to_string()),
        )
        .await?;
    let mutation_lease = crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskMutationLease::from_ready_durable_guard(
        disk_reconcile_state.inner(),
        &batch.game_id,
        game_guard,
        operation_guard,
    )?;
    let current_root =
        match crate::modules::games::adapters::sqlite::game::get_mod_path(pool, &batch.game_id)
            .await
        {
            Ok(Some(root)) => root,
            Ok(None) => {
                return abort_unapplied_lease(
                    mutation_lease,
                    AppError::NotFound("Game mods path not found".into()),
                );
            }
            Err(error) => return abort_unapplied_lease(mutation_lease, error),
        };
    if let Err(error) = validate_import_root(&root_proof, &canonical_root, Path::new(&current_root))
    {
        return abort_unapplied_lease(mutation_lease, error);
    }
    for plan in &plans {
        if let Err(error) = plan.source_proof.validate(&plan.source).and_then(|_| {
            plan.source_root_proof
                .as_ref()
                .map_or(Ok(()), SourceRootProof::validate)
        }) {
            return abort_unapplied_lease(mutation_lease, error);
        }
        if let Err(error) = plan.destination_proof.validate(&plan.target) {
            return abort_unapplied_lease(mutation_lease, error);
        }
    }
    let Some(target_manifest_index) = app
        .try_state::<crate::modules::ingestion::application::import_batch::target_manifest_index::TargetManifestIndexState>()
    else {
        return abort_unapplied_lease(
            mutation_lease,
            AppError::Internal("TargetManifestIndexState is unavailable".to_string()),
        );
    };
    if let Err(error) = validate_targets_still_available(
        &plans,
        &canonical_root,
        &batch.game_id,
        target_manifest_index.inner(),
    ) {
        return rollback_unmoved_lease(mutation_lease, plans.len(), error);
    }
    let selected_id_list = selected_ids.iter().cloned().collect::<Vec<_>>();
    let begun = match crate::modules::ingestion::adapters::sqlite::import_batch::begin_batch_commit(
        pool,
        &batch.id,
        &selected_id_list,
    )
    .await
    {
        Ok(begun) => begun,
        Err(error) => return abort_unapplied_lease(mutation_lease, error),
    };
    if !begun {
        return rollback_unmoved_lease(
            mutation_lease,
            plans.len(),
            AppError::Validation(
                "Import batch changed after preview; refresh it before committing".to_string(),
            ),
        );
    }
    let Some(watcher) =
        app.try_state::<crate::modules::workspace::application::scanner::watcher::WatcherState>()
    else {
        return abort_unapplied_lease(
            mutation_lease,
            AppError::Internal("WatcherState is unavailable".to_string()),
        );
    };
    let suppression = watcher
        .suppressor
        .suppress_paths(import_mutation_suppression_paths(&plans, &[]));
    let mut journal = Vec::new();
    let mut created_directories = Vec::new();
    for plan in &plans {
        if let Err(error) =
            crate::modules::ingestion::adapters::sqlite::import_batch::set_commit_item_state(
                pool,
                &plan.item.id,
                ImportItemStatus::Committing,
                Some(&plan.target.to_string_lossy()),
                Some("planned"),
                None,
            )
            .await
        {
            mutation_lease.abort_unapplied()?;
            return Err(error.into());
        }
    }
    let mutation_result = execute_moves(&plans, &mut journal, &mut created_directories).await;

    if let Err(move_error) = mutation_result {
        let rollback = rollback_move_journal(&journal);
        let rollback_succeeded = rollback.is_ok();
        cleanup_created_directories(&created_directories);
        for plan in &plans {
            if rollback_succeeded {
                crate::modules::ingestion::adapters::sqlite::import_batch::restore_item_after_rollback(
                    pool,
                    &plan.item.id,
                    &move_error.to_string(),
                )
                .await?;
            } else {
                crate::modules::ingestion::adapters::sqlite::import_batch::set_commit_item_state(
                    pool,
                    &plan.item.id,
                    ImportItemStatus::Failed,
                    None,
                    None,
                    Some(&move_error.to_string()),
                )
                .await?;
            }
        }
        crate::modules::ingestion::adapters::sqlite::import_batch::finish_batch_from_items(
            pool, &batch.id,
        )
        .await?;
        drop(suppression);
        if rollback_succeeded {
            for sequence in 0..plans.len() {
                mutation_lease.mark_step_rolled_back(sequence as u32)?;
            }
            mutation_lease.begin_rollback()?;
        }
        let recovery =
            crate::modules::reconciliation::application::disk_reconcile::emit::run_full_internal_disk_reconcile_under_lease(
                app,
                pool,
                &batch.game_id,
                &mutation_lease,
            )
            .await;
        return match (rollback, recovery) {
            (Ok(()), Ok(_)) => {
                mutation_lease.finish_rollback()?;
                Err(move_error)
            }
            (rollback, recovery) => {
                let combined = format!(
                    "Import move failed: {move_error}; rollback: {}; recovery reconcile: {}",
                    result_label(rollback),
                    result_label(recovery)
                );
                mutation_lease.fail(combined.clone())?;
                Err(AppError::Internal(combined))
            }
        };
    }

    for sequence in 0..plans.len() {
        mutation_lease.mark_step_applied(sequence as u32)?;
    }

    for plan in &plans {
        if let Err(error) =
            crate::modules::ingestion::adapters::sqlite::import_batch::set_commit_item_state(
                pool,
                &plan.item.id,
                ImportItemStatus::Reconciling,
                Some(&plan.target.to_string_lossy()),
                Some("moved"),
                None,
            )
            .await
        {
            drop(suppression);
            let combined = AppError::Internal(format!(
                "Import commit failed while recording moved state for '{}': {error}",
                plan.item.id
            ));
            rollback_import_after_reconcile_failure(
                app,
                pool,
                &batch,
                &plans,
                &journal,
                &created_directories,
                &watcher,
                &mutation_lease,
                &combined,
            )
            .await?;
            return Err(combined);
        }
    }
    drop(suppression);

    let changed_paths = journal
        .iter()
        .flat_map(|entry| {
            [
                entry.source.to_string_lossy().into_owned(),
                entry.target.to_string_lossy().into_owned(),
            ]
        })
        .collect::<Vec<_>>();
    let path_hints = plans
        .iter()
        .filter_map(|plan| {
            plan.item.destination_object_id.as_ref().map(|object_id| {
                crate::modules::library::application::mods::organizer_move::OrganizerMovePathHint {
                    old_path: plan.source.to_string_lossy().into_owned(),
                    new_path: plan.target.to_string_lossy().into_owned(),
                    target_object_id: object_id.clone(),
                }
            })
        })
        .collect();
    let reconcile =
        crate::modules::reconciliation::application::disk_reconcile::emit::run_internal_disk_reconcile_with_path_hints_under_lease(
            app,
            pool,
            &batch.game_id,
            changed_paths,
            path_hints,
            &mutation_lease,
        )
        .await;
    match reconcile {
        Ok(result) if result.status.applied() => {
            mutation_lease.mark_db_committed()?;
            mutation_lease.commit()?;
            let _ = app.emit("disk_reconcile:result", &result);
        }
        Ok(result) => {
            let error = AppError::Io(format!(
                "Disk reconcile requires attention after import: {:?}",
                result.status
            ));
            if let Err(rollback_error) = rollback_import_after_reconcile_failure(
                app,
                pool,
                &batch,
                &plans,
                &journal,
                &created_directories,
                watcher.inner(),
                &mutation_lease,
                &error,
            )
            .await
            {
                mutation_lease.fail(rollback_error.to_string())?;
                return Err(rollback_error);
            }
            mutation_lease.finish_rollback()?;
            return Err(error);
        }
        Err(error) => {
            if let Err(rollback_error) = rollback_import_after_reconcile_failure(
                app,
                pool,
                &batch,
                &plans,
                &journal,
                &created_directories,
                watcher.inner(),
                &mutation_lease,
                &error,
            )
            .await
            {
                mutation_lease.fail(rollback_error.to_string())?;
                return Err(rollback_error);
            }
            mutation_lease.finish_rollback()?;
            return Err(error);
        }
    };

    let mut aliases_changed = false;
    let mut metadata_pending = 0_u32;
    for plan in &plans {
        crate::modules::ingestion::adapters::sqlite::import_batch::set_commit_item_state(
            pool,
            &plan.item.id,
            ImportItemStatus::FinalizingMetadata,
            Some(&plan.target.to_string_lossy()),
            Some("reconciled"),
            None,
        )
        .await?;
        let projection = async {
            let object_id =
                resolve_reconciled_object_id(pool, &batch.game_id, &mods_root, plan).await?;
            let mod_id = resolve_reconciled_mod_id(pool, &batch.game_id, &plan.target).await?;
            crate::modules::ingestion::adapters::sqlite::import_batch::bind_reconciled_destination(
                pool,
                &plan.item.id,
                &object_id,
                &mod_id,
            )
            .await?;
            Ok::<String, AppError>(object_id)
        }
        .await;
        let object_id = match projection {
            Ok(object_id) => object_id,
            Err(error) => {
                metadata_pending += 1;
                crate::modules::ingestion::adapters::sqlite::import_batch::set_commit_item_state(
                    pool,
                    &plan.item.id,
                    ImportItemStatus::MetadataPending,
                    Some(&plan.target.to_string_lossy()),
                    Some("metadata_pending"),
                    Some(&error.to_string()),
                )
                .await?;
                continue;
            }
        };
        let classification =
            apply_item_classification(pool, &batch.game_id, &plan.item, object_id).await;
        match classification {
            Ok(result) => {
                aliases_changed |= result.aliases_changed;
                crate::modules::ingestion::adapters::sqlite::import_batch::set_commit_item_state(
                    pool,
                    &plan.item.id,
                    ImportItemStatus::Done,
                    Some(&plan.target.to_string_lossy()),
                    Some("done"),
                    None,
                )
                .await?;
            }
            Err(error) => {
                metadata_pending += 1;
                crate::modules::ingestion::adapters::sqlite::import_batch::set_commit_item_state(
                    pool,
                    &plan.item.id,
                    ImportItemStatus::MetadataPending,
                    Some(&plan.target.to_string_lossy()),
                    Some("metadata_pending"),
                    Some(&error.to_string()),
                )
                .await?;
            }
        }
    }
    if aliases_changed {
        crate::modules::workspace::application::scanner::master_db::MasterDbCache::invalidate(app)
            .await;
    }
    settle_runtime_effects(app, pool, &batch.game_id).await;
    let archive_failed = finalize_batch_after_metadata(app, pool, &batch).await?;
    let mut report = report_for(&batch.id, &plans, &created_directories);
    report.skipped += recovered_collisions;
    report.collisions += recovered_collisions;
    report.failed += recovered_failures;
    report.failed += u32::from(archive_failed);
    report.metadata_pending = metadata_pending;
    Ok(report)
}

#[allow(clippy::too_many_arguments)]
async fn rollback_import_after_reconcile_failure(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    batch: &crate::modules::ingestion::application::import_batch::types::ImportBatch,
    plans: &[PlannedMove],
    journal: &[MoveJournalEntry],
    created_directories: &[PathBuf],
    watcher: &WatcherState,
    mutation_lease: &crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskMutationLease,
    reconcile_error: &AppError,
) -> Result<(), AppError> {
    let _suppression = watcher
        .suppressor
        .suppress_paths(import_mutation_suppression_paths(
            plans,
            created_directories,
        ));
    mutation_lease.begin_rollback()?;
    if let Err(rollback_error) = rollback_move_journal(journal) {
        let combined = format!("{reconcile_error}; import rollback failed: {rollback_error}");
        return Err(AppError::Io(combined));
    }
    cleanup_created_directories(created_directories);
    for (sequence, plan) in plans.iter().enumerate() {
        mutation_lease.mark_step_rolled_back(sequence as u32)?;
        crate::modules::ingestion::adapters::sqlite::import_batch::restore_item_after_rollback(
            pool,
            &plan.item.id,
            &reconcile_error.to_string(),
        )
        .await?;
    }
    crate::modules::ingestion::adapters::sqlite::import_batch::finish_batch_from_items(
        pool, &batch.id,
    )
    .await?;
    crate::modules::reconciliation::application::disk_reconcile::emit::run_full_internal_disk_reconcile_under_lease(
        app,
        pool,
        &batch.game_id,
        mutation_lease,
    )
    .await
    .map_err(|rollback_reconcile_error| {
        AppError::Io(format!(
            "{reconcile_error}; rollback projection failed: {rollback_reconcile_error}"
        ))
    })?;
    Ok(())
}

async fn apply_item_classification(
    pool: &sqlx::SqlitePool,
    game_id: &str,
    item: &ImportItem,
    object_id: String,
) -> Result<
    crate::modules::catalog::application::objects::classification::ClassificationWriteResult,
    AppError,
> {
    if item.decision != ImportDecision::CreateCanonical {
        if item.destination_object_id.as_deref() != Some(object_id.as_str()) {
            return Err(AppError::Validation(format!(
                "Import item '{}' no longer points at destination object '{}'",
                item.id, object_id
            )));
        }
        let (owner_game_id, _) =
            crate::modules::catalog::adapters::sqlite::object::get_game_id_and_folder_path(
                pool, &object_id,
            )
            .await?
            .ok_or_else(|| AppError::NotFound(format!("Destination object '{object_id}'")))?;
        if owner_game_id != game_id {
            return Err(AppError::Security(
                "Destination object belongs to a different game".to_string(),
            ));
        }
        return Ok(crate::modules::catalog::application::objects::classification::ClassificationWriteResult {
            object_id,
            child_mods_updated: 0,
            aliases_changed: false,
        });
    }
    crate::modules::catalog::application::objects::classification::apply_object_classification(
        pool,
        crate::modules::catalog::application::objects::classification::ObjectClassificationInput {
            game_id: game_id.to_string(),
            object_id,
            category: item
                .match_category
                .ok_or_else(|| {
                    AppError::Validation(format!(
                        "Import item '{}' lost its category decision",
                        item.id
                    ))
                })?
                .as_str()
                .to_string(),
            subcategory: item.sub_category.clone(),
            metadata: item.classification_metadata.clone(),
            canonical_match: item.selected_entry_key.as_ref().map(|entry_key| {
                crate::modules::catalog::application::objects::classification::CanonicalClassificationMatch {
                    entry_key: entry_key.clone(),
                    alias_name: item.selected_alias_name.clone(),
                    confidence: Some(f64::from(item.confidence_percentage) / 100.0),
                    reason: Some(
                        serde_json::to_string(&item.evidence).unwrap_or_else(|_| "[]".to_string()),
                    ),
                    source: "match_wizard".to_string(),
                }
            }),
            confirmed_source_alias: item.selected_entry_key.as_ref().map(|_| {
                crate::modules::catalog::application::match_engine::inspection::source_display_name(&item.planned_name)
            }),
        },
    )
    .await
}

async fn recover_interrupted_commits(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    batch: &crate::modules::ingestion::application::import_batch::types::ImportBatch,
    requested_ids: &BTreeSet<String>,
    master_db: &MasterDb,
    mods_root: &Path,
    force_disabled: bool,
) -> Result<(), AppError> {
    let interrupted = batch
        .items
        .iter()
        .filter(|item| {
            requested_ids.contains(&item.id) && item.status == ImportItemStatus::Committing
        })
        .collect::<Vec<_>>();
    if interrupted.is_empty() {
        return Ok(());
    }
    let mut paths = Vec::with_capacity(interrupted.len());
    for item in &interrupted {
        let source = PathBuf::from(
            item.staging_path
                .as_deref()
                .unwrap_or(item.source_path.as_str()),
        );
        let (object_dir, _) = resolve_object_dir(pool, batch, item, master_db, mods_root).await?;
        let target = append_target_subpath(&object_dir, batch.target_subpath.as_deref())?
            .join(physical_import_name(&item.planned_name, force_disabled));
        ensure_target_under_root(mods_root, &target, true)?;
        paths.push(((*item).clone(), source, target));
    }

    let preflight_paths = paths
        .iter()
        .filter(|(_, _, target)| !target.exists())
        .map(|(_, _, target)| target.to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    if !preflight_paths.is_empty() {
        crate::modules::reconciliation::application::disk_reconcile::emit::ensure_mutation_preflight_for_paths(
            app,
            pool,
            &batch.game_id,
            Some(&preflight_paths),
        )
        .await?;
    }
    let operation_lock = app
        .try_state::<crate::modules::mutation::coordinator::MutationCoordinator>()
        .ok_or_else(|| {
            AppError::Internal("MutationCoordinator state is unavailable".to_string())
        })?;
    let disk_state = app
        .try_state::<crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState>()
        .ok_or_else(|| AppError::Internal("DiskReconcileState is unavailable".to_string()))?;
    let lease = disk_state
        .acquire_mutation_lease(&batch.game_id, operation_lock.inner_lock())
        .await?;
    let watcher = app
        .try_state::<crate::modules::workspace::application::scanner::watcher::WatcherState>()
        .ok_or_else(|| AppError::Internal("WatcherState is unavailable".to_string()))?;
    let suppression = watcher.suppressor.suppress_paths(
        paths
            .iter()
            .flat_map(|(_, source, target)| [source.as_path(), target.as_path()]),
    );
    for (item, source, target) in &paths {
        match (source.exists(), target.exists()) {
            (true, false) => {
                crate::modules::ingestion::adapters::sqlite::import_batch::set_commit_item_state(
                    pool,
                    &item.id,
                    ImportItemStatus::Ready,
                    None,
                    Some("recovered_ready"),
                    None,
                )
                .await?;
            }
            (false, true) => {
                mark_unproven_recovery_target(pool, &item.id, target).await?;
            }
            (true, true) => {
                crate::modules::ingestion::adapters::sqlite::import_batch::set_commit_item_state(
                    pool,
                    &item.id,
                    ImportItemStatus::Skipped,
                    None,
                    Some("collision"),
                    Some("Destination appeared while the interrupted import was recovering"),
                )
                .await?;
            }
            (false, false) => {
                crate::modules::ingestion::adapters::sqlite::import_batch::set_commit_item_state(
                    pool,
                    &item.id,
                    ImportItemStatus::Failed,
                    None,
                    Some("recovery_failed"),
                    Some("Neither the import source nor its planned destination exists"),
                )
                .await?;
            }
        }
    }
    drop(suppression);
    crate::modules::ingestion::adapters::sqlite::import_batch::finish_batch_from_items(
        pool, &batch.id,
    )
    .await?;
    drop(lease);
    Ok(())
}

async fn mark_unproven_recovery_target(
    pool: &sqlx::SqlitePool,
    item_id: &str,
    target: &Path,
) -> Result<(), AppError> {
    crate::modules::ingestion::adapters::sqlite::import_batch::set_commit_item_state(
        pool,
        item_id,
        ImportItemStatus::Failed,
        Some(&target.to_string_lossy()),
        Some("recovery_requires_repair"),
        Some(
            "The interrupted import destination exists without durable ownership proof. It was left unchanged; inspect the destination and run workspace repair before retrying.",
        ),
    )
    .await?;
    Ok(())
}

async fn resume_committed_items(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    batch: &crate::modules::ingestion::application::import_batch::types::ImportBatch,
    item_ids: &BTreeSet<String>,
    master_db: &MasterDb,
    mods_root: &str,
    canonical_root: &Path,
) -> Result<ImportBatchReport, AppError> {
    let items = batch
        .items
        .iter()
        .filter(|item| item_ids.contains(&item.id))
        .cloned()
        .collect::<Vec<_>>();
    let needs_reconcile = items.iter().any(|item| {
        matches!(
            item.status,
            ImportItemStatus::Partial | ImportItemStatus::Reconciling
        )
    });
    let mut lease = None;
    if needs_reconcile {
        crate::modules::reconciliation::application::disk_reconcile::emit::ensure_mutation_preflight(app, pool, &batch.game_id)
            .await?;
        let operation_lock = app
            .try_state::<crate::modules::mutation::coordinator::MutationCoordinator>()
            .ok_or_else(|| {
                AppError::Internal("MutationCoordinator state is unavailable".to_string())
            })?;
        let disk_state = app
            .try_state::<crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState>()
            .ok_or_else(|| AppError::Internal("DiskReconcileState is unavailable".to_string()))?;
        lease = Some(
            disk_state
                .acquire_mutation_lease(&batch.game_id, operation_lock.inner_lock())
                .await?,
        );
    }
    let ids = item_ids.iter().cloned().collect::<Vec<_>>();
    if !crate::modules::ingestion::adapters::sqlite::import_batch::prepare_items_for_recovery(
        pool, &batch.id, &ids,
    )
    .await?
    {
        return Err(AppError::Validation(
            "Import recovery state changed; reload the batch before retrying".to_string(),
        ));
    }

    if let Some(active_lease) = lease.as_ref() {
        let changed_paths = items
            .iter()
            .filter(|item| {
                matches!(
                    item.status,
                    ImportItemStatus::Partial | ImportItemStatus::Reconciling
                )
            })
            .flat_map(|item| {
                [
                    item.source_path.clone(),
                    item.destination_path.clone().unwrap_or_default(),
                ]
            })
            .filter(|path| !path.is_empty())
            .collect::<Vec<_>>();
        let hints = items
            .iter()
            .filter_map(|item| {
                item.destination_object_id.as_ref().and_then(|object_id| {
                    item.destination_path.as_ref().map(|destination| {
                        crate::modules::library::application::mods::organizer_move::OrganizerMovePathHint {
                            old_path: item.source_path.clone(),
                            new_path: destination.clone(),
                            target_object_id: object_id.clone(),
                        }
                    })
                })
            })
            .collect();
        let reconcile = crate::modules::reconciliation::application::disk_reconcile::emit::run_internal_disk_reconcile_with_path_hints_under_lease(
            app,
            pool,
            &batch.game_id,
            changed_paths,
            hints,
            active_lease,
        )
        .await;
        match reconcile {
            Ok(result) if result.status.applied() => {
                let _ = app.emit("disk_reconcile:result", &result);
            }
            Ok(result) => {
                let warning = format!(
                    "Disk reconcile still requires attention: {:?}",
                    result.status
                );
                for item in &items {
                    crate::modules::ingestion::adapters::sqlite::import_batch::set_commit_item_state(
                        pool,
                        &item.id,
                        ImportItemStatus::Partial,
                        item.destination_path.as_deref(),
                        Some("committed_with_warning"),
                        Some(&warning),
                    )
                    .await?;
                }
                crate::modules::ingestion::adapters::sqlite::import_batch::finish_batch_from_items(
                    pool, &batch.id,
                )
                .await?;
                return Ok(recovery_report(&batch.id, 0, 1));
            }
            Err(error) => {
                let warning = format!("Disk reconcile retry failed: {error}");
                for item in &items {
                    crate::modules::ingestion::adapters::sqlite::import_batch::set_commit_item_state(
                        pool,
                        &item.id,
                        ImportItemStatus::Partial,
                        item.destination_path.as_deref(),
                        Some("committed_with_warning"),
                        Some(&warning),
                    )
                    .await?;
                }
                crate::modules::ingestion::adapters::sqlite::import_batch::finish_batch_from_items(
                    pool, &batch.id,
                )
                .await?;
                return Ok(recovery_report(&batch.id, 0, 1));
            }
        }
    }
    drop(lease);

    let mut aliases_changed = false;
    let mut metadata_pending = 0_u32;
    for item in &items {
        crate::modules::ingestion::adapters::sqlite::import_batch::set_commit_item_state(
            pool,
            &item.id,
            ImportItemStatus::FinalizingMetadata,
            item.destination_path.as_deref(),
            Some("reconciled"),
            None,
        )
        .await?;
        let projection = async {
            let object_id =
                resolve_recovery_object_id(pool, batch, item, master_db, mods_root, canonical_root)
                    .await?;
            let destination_path = item.destination_path.as_deref().ok_or_else(|| {
                AppError::Internal(format!(
                    "Import item '{}' has no reconciled destination path",
                    item.id
                ))
            })?;
            let mod_id =
                resolve_reconciled_mod_id(pool, &batch.game_id, Path::new(destination_path))
                    .await?;
            crate::modules::ingestion::adapters::sqlite::import_batch::bind_reconciled_destination(
                pool, &item.id, &object_id, &mod_id,
            )
            .await?;
            Ok::<String, AppError>(object_id)
        }
        .await;
        let object_id = match projection {
            Ok(object_id) => object_id,
            Err(error) => {
                metadata_pending += 1;
                crate::modules::ingestion::adapters::sqlite::import_batch::set_commit_item_state(
                    pool,
                    &item.id,
                    ImportItemStatus::MetadataPending,
                    item.destination_path.as_deref(),
                    Some("metadata_pending"),
                    Some(&error.to_string()),
                )
                .await?;
                continue;
            }
        };
        match apply_item_classification(pool, &batch.game_id, item, object_id).await {
            Ok(result) => {
                aliases_changed |= result.aliases_changed;
                crate::modules::ingestion::adapters::sqlite::import_batch::set_commit_item_state(
                    pool,
                    &item.id,
                    ImportItemStatus::Done,
                    item.destination_path.as_deref(),
                    Some("done"),
                    None,
                )
                .await?;
            }
            Err(error) => {
                metadata_pending += 1;
                crate::modules::ingestion::adapters::sqlite::import_batch::set_commit_item_state(
                    pool,
                    &item.id,
                    ImportItemStatus::MetadataPending,
                    item.destination_path.as_deref(),
                    Some("metadata_pending"),
                    Some(&error.to_string()),
                )
                .await?;
            }
        }
    }
    if aliases_changed {
        crate::modules::workspace::application::scanner::master_db::MasterDbCache::invalidate(app)
            .await;
    }
    settle_runtime_effects(app, pool, &batch.game_id).await;
    let archive_failed = finalize_batch_after_metadata(app, pool, batch).await?;
    Ok(recovery_report(
        &batch.id,
        metadata_pending,
        u32::from(archive_failed),
    ))
}

async fn resolve_recovery_object_id(
    pool: &sqlx::SqlitePool,
    batch: &crate::modules::ingestion::application::import_batch::types::ImportBatch,
    item: &ImportItem,
    master_db: &MasterDb,
    mods_root: &str,
    canonical_root: &Path,
) -> Result<String, AppError> {
    if let Some(object_id) = &item.destination_object_id {
        return Ok(object_id.clone());
    }
    let (object_dir, _) = resolve_object_dir(pool, batch, item, master_db, canonical_root).await?;
    let key =
        crate::shared::path_key::folder_path_key(&object_dir.to_string_lossy(), Some(mods_root));
    let mut connection = pool.acquire().await?;
    crate::modules::catalog::adapters::sqlite::object::get_object_id_by_folder_key(
        &mut connection,
        &batch.game_id,
        &key,
    )
    .await?
    .ok_or_else(|| {
        AppError::Internal(format!(
            "Disk reconcile did not create an object for '{}'",
            object_dir.display()
        ))
    })
}

fn recovery_report(batch_id: &str, metadata_pending: u32, failed: u32) -> ImportBatchReport {
    ImportBatchReport {
        batch_id: batch_id.to_string(),
        moved: 0,
        reallocated: 0,
        created_canonical_folders: 0,
        skipped: 0,
        collisions: 0,
        metadata_pending,
        failed,
    }
}

fn cleanup_import_staging(app: &tauri::AppHandle, batch_id: &str) -> Result<(), AppError> {
    let root = app.path().app_data_dir()?.join("import-staging");
    crate::modules::ingestion::application::import_batch::staging::cleanup_batch_staging(
        &root, batch_id,
    )?;
    Ok(())
}

async fn execute_moves(
    plans: &[PlannedMove],
    journal: &mut Vec<MoveJournalEntry>,
    created_directories: &mut Vec<PathBuf>,
) -> Result<(), AppError> {
    let mut destination_pins = DestinationDirectoryPins::default();
    let mut source_root_pins = Vec::with_capacity(plans.len());
    for plan in plans {
        plan.source_proof.validate(&plan.source)?;
        source_root_pins.push(match &plan.source_root_proof {
            Some(proof) => {
                proof.validate()?;
                Some(proof.pin()?)
            }
            None => None,
        });
        plan.destination_proof.validate(&plan.target)?;
        if plan.target.exists() {
            return Err(AppError::Validation(format!(
                "target_changed: destination '{}' became occupied during commit",
                plan.target.display()
            )));
        }
        plan.destination_proof.prepare_parent(
            &plan.target,
            &mut destination_pins,
            created_directories,
        )?;
    }
    let mut retry_budget = crate::platform::fs::retry::RetryBudget::default();
    for (plan, source_root_pin) in plans.iter().zip(&source_root_pins) {
        plan.source_proof.validate(&plan.source)?;
        if let Some(proof) = &plan.source_root_proof {
            proof.validate()?;
            if source_root_pin
                .as_ref()
                .is_none_or(|pin| pin.identity() != proof.proof.identity())
            {
                return Err(AppError::Security(
                    "Import source root changed before publication".to_string(),
                ));
            }
        }
        plan.destination_proof.validate(&plan.target)?;
        let destination_parent = destination_pins.get_parent(&plan.target)?;
        let direct = retry_budget
            .run(|| {
                std::future::ready(publish_import_source_once(
                    plan,
                    destination_parent,
                    || {},
                    || {},
                ))
            })
            .await;
        match direct {
            Ok(()) => {
                journal.push(MoveJournalEntry::from_owned_move(
                    plan.source.clone(),
                    plan.target.clone(),
                    &plan.source_proof,
                    &plan.source_proof,
                ));
                continue;
            }
            Err(error) if matches!(error.raw_os_error(), Some(17 | 18)) => {}
            Err(error) => {
                return Err(crate::platform::fs::retry::map_file_error_with_identity(
                    &plan.source,
                    plan.source_proof.identity(),
                    "publish imported folder",
                    error,
                ))
            }
        }
        // Cross-volume copy/publication can already own a target when it fails;
        // it runs once and keeps that committed evidence in the journal.
        match crate::platform::fs::file_utils::rename_cross_drive_fallback_owned_into(
            &plan.source,
            &plan.target,
            destination_parent,
            &plan.source_proof,
        ) {
            Ok(target_proof) => journal.push(MoveJournalEntry::from_owned_move(
                plan.source.clone(),
                plan.target.clone(),
                &plan.source_proof,
                &target_proof,
            )),
            Err(error) => {
                if let Some(target_proof) = error.target_proof() {
                    journal.push(MoveJournalEntry::from_owned_move(
                        plan.source.clone(),
                        error
                            .target_path()
                            .unwrap_or(plan.target.as_path())
                            .to_path_buf(),
                        &plan.source_proof,
                        target_proof,
                    ));
                }
                let target_owned = error.target_is_owned();
                let error = error.into_io_error();
                return Err(if target_owned {
                    AppError::Io(format!("Import publication requires recovery: {error}"))
                } else {
                    crate::platform::fs::retry::map_file_error_with_identity(
                        &plan.source,
                        plan.source_proof.identity(),
                        "publish imported folder",
                        error,
                    )
                });
            }
        }
    }
    Ok(())
}

fn publish_import_source_once(
    plan: &PlannedMove,
    destination_parent: &crate::platform::fs::rename::PinnedDirectory,
    before_source_binding: impl FnOnce(),
    before_publication: impl FnOnce(),
) -> std::io::Result<()> {
    plan.source_proof
        .validate(&plan.source)
        .map_err(|error| std::io::Error::other(error.to_string()))?;
    if let Some(proof) = &plan.source_root_proof {
        proof
            .validate()
            .map_err(|error| std::io::Error::other(error.to_string()))?;
    }
    plan.destination_proof
        .validate(&plan.target)
        .map_err(|error| std::io::Error::other(error.to_string()))?;
    before_source_binding();
    let source_parent = crate::platform::fs::rename::PinnedDirectory::open(
        plan.source
            .parent()
            .ok_or_else(|| std::io::Error::other("Import source has no parent"))?,
    )?;
    let source_name = plan
        .source
        .file_name()
        .ok_or_else(|| std::io::Error::other("Import source has no filename"))?;
    let owned_source = crate::platform::fs::rename::PinnedDirectory::open_for_rename(
        &source_parent.stable_path().join(source_name),
    )?;
    if owned_source.identity() != plan.source_proof.identity() {
        return Err(std::io::Error::other(
            "Import source changed while binding publication",
        ));
    }
    before_publication();
    owned_source.rename_into(
        destination_parent,
        plan.target
            .file_name()
            .ok_or_else(|| std::io::Error::other("Import destination has no filename"))?,
    )
}

fn import_mutation_suppression_paths(
    plans: &[PlannedMove],
    created_directories: &[PathBuf],
) -> Vec<PathBuf> {
    let mut paths = Vec::with_capacity(plans.len() * 4 + created_directories.len());
    for plan in plans {
        paths.push(plan.source.clone());
        paths.push(plan.target.clone());
        paths.push(plan.object_dir.clone());
        if let Some(parent) = plan.target.parent() {
            paths.push(parent.to_path_buf());
        }
    }
    paths.extend(created_directories.iter().cloned());
    paths
}

fn cleanup_created_directories(paths: &[PathBuf]) {
    for path in paths.iter().rev() {
        if path.is_dir() {
            if let Err(error) = std::fs::remove_dir(path) {
                log::warn!(
                    "Could not remove empty import rollback directory '{}': {error}",
                    path.display()
                );
            }
        }
    }
}

async fn resolve_reconciled_object_id(
    pool: &sqlx::SqlitePool,
    game_id: &str,
    mods_root: &str,
    plan: &PlannedMove,
) -> Result<String, AppError> {
    if let Some(object_id) = &plan.item.destination_object_id {
        return Ok(object_id.clone());
    }
    let key = crate::shared::path_key::folder_path_key(
        &plan.object_dir.to_string_lossy(),
        Some(mods_root),
    );
    let mut connection = pool.acquire().await?;
    crate::modules::catalog::adapters::sqlite::object::get_object_id_by_folder_key(
        &mut connection,
        game_id,
        &key,
    )
    .await?
    .ok_or_else(|| {
        AppError::Internal(format!(
            "Disk reconcile did not create an object for '{}'",
            plan.object_dir.display()
        ))
    })
}

async fn resolve_reconciled_mod_id(
    pool: &sqlx::SqlitePool,
    game_id: &str,
    destination: &Path,
) -> Result<String, AppError> {
    crate::modules::library::adapters::sqlite::mods::get_mod_id_and_object_id_by_path(
        pool,
        &destination.to_string_lossy(),
        game_id,
    )
    .await?
    .map(|(mod_id, _)| mod_id)
    .ok_or_else(|| {
        AppError::Internal(format!(
            "Disk reconcile did not create a mod for '{}'",
            destination.display()
        ))
    })
}

async fn settle_runtime_effects(app: &tauri::AppHandle, pool: &sqlx::SqlitePool, game_id: &str) {
    let Some(config) =
        app.try_state::<crate::modules::settings::application::config::ConfigService>()
    else {
        log::warn!("Classification completed but ConfigService is unavailable");
        return;
    };
    let Some(state) =
        app.try_state::<crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState>()
    else {
        log::warn!("Classification completed but DiskReconcileState is unavailable");
        return;
    };
    let settlement = crate::modules::system::api::app::runtime_effects::settle_committed_runtime_effects(
        state.inner(),
        crate::modules::system::api::app::runtime_effects::RuntimeSideEffects {
            pool,
            config: config.inner(),
            game_id,
            collections_dirty: true,
            overlay_refresh: true,
            overlay_cause: crate::modules::system::api::app::post_apply::OverlaySyncCause::EffectiveModsChanged,
            overlay_roots: None,
        },
    )
    .await;
    if let Some(warning) = settlement.warning {
        log::warn!("Import runtime effects pending: {warning}");
    }
}

pub(super) async fn finalize_ready_to_move_archives(
    pool: &sqlx::SqlitePool,
    batch_id: &str,
) -> Result<(), AppError> {
    let Some(batch) =
        crate::modules::ingestion::adapters::sqlite::import_batch::get_batch(pool, batch_id)
            .await?
    else {
        return Ok(());
    };
    let mut groups = BTreeMap::<String, Vec<&ImportItem>>::new();
    for item in &batch.items {
        groups
            .entry(item.source_path.clone())
            .or_default()
            .push(item);
    }
    for (source_path, items) in groups {
        if !items.iter().all(|item| {
            item.status == ImportItemStatus::Done
                || (item.status == ImportItemStatus::Partial
                    && item.result.as_deref() == Some("archive_pending"))
        }) {
            continue;
        }
        let state = crate::modules::ingestion::adapters::sqlite::import_batch::get_mod_inbox_source_processing_state(
            pool,
            batch_id,
            &source_path,
        )
        .await?;
        if state
            .as_ref()
            .is_some_and(|state| state.source_processed_at.is_some())
        {
            continue;
        }
        let source = PathBuf::from(&source_path);
        let retains_source = items.iter().any(|item| item.staging_path.is_some());
        if !retains_source {
            crate::modules::ingestion::adapters::sqlite::import_batch::complete_mod_inbox_source_processing(
                pool,
                batch_id,
                &source_path,
                None,
            )
            .await?;
            continue;
        }
        let parent = source.parent().ok_or_else(|| {
            AppError::Validation("Mod Inbox source has no parent directory".to_string())
        })?;
        let canonical_inbox = parent.canonicalize()?;
        let processed = parent.join("Processed");
        std::fs::create_dir_all(&processed)?;
        let canonical_processed = processed.canonicalize()?;
        let file_name = source
            .file_name()
            .and_then(|value| value.to_str())
            .ok_or_else(|| AppError::Validation("Mod Inbox source name is invalid".to_string()))?;
        let mut target = state
            .and_then(|state| state.processed_source_path)
            .map(PathBuf::from)
            .unwrap_or_else(|| collision_safe_file(&processed, file_name));
        validate_processed_target(&canonical_inbox, &canonical_processed, &target)?;

        match (source.exists(), target.exists()) {
            (false, true) => {}
            (true, false) => {
                crate::modules::ingestion::adapters::sqlite::import_batch::plan_mod_inbox_source_processing(
                    pool,
                    batch_id,
                    &source_path,
                    &target.to_string_lossy(),
                )
                .await?;
                crate::platform::fs::file_utils::rename_cross_drive_fallback(&source, &target)?;
            }
            (true, true) => {
                target = collision_safe_file(&processed, file_name);
                validate_processed_target(&canonical_inbox, &canonical_processed, &target)?;
                crate::modules::ingestion::adapters::sqlite::import_batch::plan_mod_inbox_source_processing(
                    pool,
                    batch_id,
                    &source_path,
                    &target.to_string_lossy(),
                )
                .await?;
                crate::platform::fs::file_utils::rename_cross_drive_fallback(&source, &target)?;
            }
            (false, false) => {
                return Err(AppError::Validation(format!(
                    "Mod Inbox source and its planned Processed target are both unavailable: {}",
                    source.display()
                )));
            }
        }
        crate::modules::ingestion::adapters::sqlite::import_batch::complete_mod_inbox_source_processing(
            pool,
            batch_id,
            &source_path,
            Some(&target.to_string_lossy()),
        )
        .await?;
    }
    Ok(())
}

pub(super) fn validate_processed_target(
    inbox_root: &Path,
    processed_root: &Path,
    target: &Path,
) -> Result<(), AppError> {
    if processed_root.parent() != Some(inbox_root) {
        return Err(AppError::Security(format!(
            "Processed folder escaped the Mod Inbox: {}",
            processed_root.display()
        )));
    }
    let parent = target.parent().ok_or_else(|| {
        AppError::Validation("Processed target has no parent directory".to_string())
    })?;
    let canonical_parent = parent.canonicalize()?;
    if canonical_parent == processed_root {
        Ok(())
    } else {
        Err(AppError::Security(format!(
            "Planned Processed target escapes the Mod Inbox: {}",
            target.display()
        )))
    }
}

async fn finalize_batch_after_metadata(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    batch: &crate::modules::ingestion::application::import_batch::types::ImportBatch,
) -> Result<bool, AppError> {
    if batch.flow == ImportFlow::ReadyToMove {
        if let Err(error) = finalize_ready_to_move_archives(pool, &batch.id).await {
            crate::modules::ingestion::adapters::sqlite::import_batch::mark_ready_to_move_archive_pending(
                pool,
                &batch.id,
                &error.to_string(),
            )
            .await?;
            return Ok(true);
        }
        crate::modules::ingestion::adapters::sqlite::import_batch::complete_ready_to_move_archive_pending(pool, &batch.id)
            .await?;
    }
    let final_status =
        crate::modules::ingestion::adapters::sqlite::import_batch::finish_batch_from_items(
            pool, &batch.id,
        )
        .await?;
    if final_status
        == crate::modules::ingestion::application::import_batch::types::ImportBatchStatus::Done
    {
        cleanup_import_staging(app, &batch.id)?;
    }
    Ok(false)
}

async fn resume_ready_to_move_archive_finalization(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    batch: &crate::modules::ingestion::application::import_batch::types::ImportBatch,
) -> Result<ImportBatchReport, AppError> {
    let _admission = crate::modules::mutation::api::admit_immutable_mutation(
        &batch.game_id,
        crate::modules::mutation::api::ImmutableMutationKind::StructuralMutation,
    )?;
    let archive_failed = finalize_batch_after_metadata(app, pool, batch).await?;
    Ok(recovery_report(&batch.id, 0, u32::from(archive_failed)))
}

fn collision_safe_file(parent: &Path, file_name: &str) -> PathBuf {
    let direct = parent.join(file_name);
    if !direct.exists() {
        return direct;
    }
    let path = Path::new(file_name);
    let stem = path
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("archive");
    let extension = path.extension().and_then(|value| value.to_str());
    for index in 2..=999 {
        let name = match extension {
            Some(extension) => format!("{stem} ({index}).{extension}"),
            None => format!("{stem} ({index})"),
        };
        let candidate = parent.join(name);
        if !candidate.exists() {
            return candidate;
        }
    }
    parent.join(format!("{stem} ({}).zip", uuid::Uuid::new_v4()))
}

fn report_for(
    batch_id: &str,
    plans: &[PlannedMove],
    created_directories: &[PathBuf],
) -> ImportBatchReport {
    ImportBatchReport {
        batch_id: batch_id.to_string(),
        moved: plans.len() as u32,
        reallocated: plans
            .iter()
            .filter(|plan| plan.item.decision == ImportDecision::Reallocate)
            .count() as u32,
        created_canonical_folders: plans
            .iter()
            .filter(|plan| plan.creates_object && created_directories.contains(&plan.object_dir))
            .map(|plan| &plan.object_dir)
            .collect::<BTreeSet<_>>()
            .len() as u32,
        skipped: 0,
        collisions: 0,
        metadata_pending: 0,
        failed: 0,
    }
}

fn abort_unapplied_lease<T>(
    lease: crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskMutationLease,
    error: impl Into<AppError>,
) -> Result<T, AppError> {
    lease.abort_unapplied()?;
    Err(error.into())
}

fn rollback_unmoved_lease<T>(
    lease: crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskMutationLease,
    plan_count: usize,
    error: impl Into<AppError>,
) -> Result<T, AppError> {
    for sequence in 0..plan_count {
        lease.mark_step_rolled_back(sequence as u32)?;
    }
    lease.begin_rollback()?;
    lease.finish_rollback()?;
    Err(error.into())
}

fn result_label<T, E: std::fmt::Display>(result: Result<T, E>) -> String {
    match result {
        Ok(_) => "ok".to_string(),
        Err(error) => error.to_string(),
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
#[path = "../import_commit_tests.rs"]
mod import_commit_tests;
