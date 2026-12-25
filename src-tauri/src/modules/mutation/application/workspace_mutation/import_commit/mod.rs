use crate::modules::ingestion::api::import_batch::placement::{
    append_target_subpath, resolve_existing_object_directory,
};
use crate::modules::ingestion::api::import_batch::types::{
    CommitImportBatchInput, ImportBatchReport, ImportDecision, ImportFlow, ImportItem,
    ImportItemStatus, SourceFingerprint,
};
use crate::modules::matching::api::deep_matcher::{EntryKind, MasterDb};
use crate::shared::errors::AppError;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};
use tauri::{Emitter, Manager};

mod execution;
mod finalization;
mod planning;
mod proofs;
mod recovery;

use execution::*;
use finalization::*;
use planning::*;
pub use proofs::*;
use recovery::*;

pub use execution::rollback_move_journal;
#[cfg(test)]
pub(crate) use finalization::{finalize_ready_to_move_archives, validate_processed_target};

pub async fn commit_import_batch(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    input: CommitImportBatchInput,
    master_db: &MasterDb,
) -> Result<ImportBatchReport, AppError> {
    let mut batch =
        crate::modules::ingestion::api::sqlite::import_batch::get_batch(pool, &input.batch_id)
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
    let mods_root = crate::modules::games::api::sqlite::game::get_mod_path(pool, &batch.game_id)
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
        .state::<crate::modules::settings::api::config::ConfigService>()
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
        batch =
            crate::modules::ingestion::api::sqlite::import_batch::get_batch(pool, &input.batch_id)
                .await?
                .ok_or_else(|| AppError::NotFound(format!("Import batch '{}'", input.batch_id)))?;
    }
    if batch.items.iter().any(|item| {
        requested_ids.contains(&item.id) && item.status == ImportItemStatus::Reconciling
    }) && recover_reconciling_rollbacks(pool, &batch, &requested_ids, &canonical_root).await?
    {
        batch =
            crate::modules::ingestion::api::sqlite::import_batch::get_batch(pool, &input.batch_id)
                .await?
                .ok_or_else(|| AppError::NotFound(format!("Import batch '{}'", input.batch_id)))?;
    }
    let recovery_ids = batch
        .items
        .iter()
        .filter(|item| {
            requested_ids.contains(&item.id)
                && item.result.as_deref() != Some("archive_pending")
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
        if batch.flow == ImportFlow::ReadyToMove && !archive_pending_ids.is_empty() {
            return resume_ready_to_move_archive_finalization(app, pool, &batch).await;
        }
        if batch.flow == ImportFlow::ReadyToMove {
            let archive_failed = finalize_batch_after_metadata(app, pool, &batch).await?;
            return Ok(ImportBatchReport {
                batch_id: batch.id,
                moved: 0,
                reallocated: 0,
                created_canonical_folders: 0,
                skipped: recovered_collisions,
                collisions: recovered_collisions,
                metadata_pending: 0,
                failed: recovered_failures + u32::from(archive_failed),
            });
        }
        crate::modules::ingestion::api::sqlite::import_batch::finish_batch_from_items(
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
    let plans = std::sync::Arc::new(plans);
    let plans_for_fingerprints = std::sync::Arc::clone(&plans);
    tokio::task::spawn_blocking(move || -> Result<(), AppError> {
        for plan in plans_for_fingerprints.iter() {
            validate_preview_fingerprint(plan)?;
        }
        Ok(())
    })
    .await
    .map_err(|error| AppError::Io(format!("Import preview check worker failed: {error}")))??;

    let preflight_paths = plans
        .iter()
        .filter(|plan| !plan.target.exists())
        .map(|plan| plan.target.to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    if !preflight_paths.is_empty() {
        crate::modules::reconciliation::api::disk_reconcile::emit::ensure_mutation_preflight_for_paths(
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
        .try_state::<crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState>()
        .ok_or_else(|| AppError::Internal("DiskReconcileState is unavailable".to_string()))?;
    let game_guard = disk_reconcile_state
        .game_lock(&batch.game_id)
        .lock_owned()
        .await;
    disk_reconcile_state.ensure_core_ready_for_mutation(&batch.game_id)?;
    let current_root =
        match crate::modules::games::api::sqlite::game::get_mod_path(pool, &batch.game_id).await {
            Ok(Some(root)) => root,
            Ok(None) => {
                return Err(AppError::NotFound("Game mods path not found".into()));
            }
            Err(error) => {
                return Err(error.into());
            }
        };
    validate_import_root(&root_proof, &canonical_root, Path::new(&current_root))?;
    for plan in plans.iter() {
        plan.source_proof.validate(&plan.source)?;
        if let Some(proof) = &plan.source_root_proof {
            proof.validate()?;
        }
        plan.destination_proof.validate(&plan.target)?;
    }
    let plans_for_manifest = std::sync::Arc::clone(&plans);
    let precomputed_manifests =
        tokio::task::spawn_blocking(move || precompute_plan_manifests(&plans_for_manifest))
            .await
            .map_err(|error| {
                AppError::Io(format!(
                    "Import payload manifest verification failed: {error}"
                ))
            })??;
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
    let mutation_lease = crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskMutationLease::from_ready_durable_guard(
        disk_reconcile_state.inner(),
        &batch.game_id,
        game_guard,
        operation_guard,
    )?;
    let current_root =
        match crate::modules::games::api::sqlite::game::get_mod_path(pool, &batch.game_id).await {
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
    for plan in plans.iter() {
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
        .try_state::<crate::modules::ingestion::api::import_batch::target_manifest_index::TargetManifestIndexState>()
    else {
        return abort_unapplied_lease(
            mutation_lease,
            AppError::Internal("TargetManifestIndexState is unavailable".to_string()),
        );
    };
    let plans_for_availability = std::sync::Arc::clone(&plans);
    let batch_id_for_availability = batch.id.clone();
    let game_id_for_availability = batch.game_id.clone();
    let mods_root_for_availability = canonical_root.clone();
    let target_index_for_availability = target_manifest_index.inner().clone();
    let availability = tokio::task::spawn_blocking(move || -> Result<(), AppError> {
        let snapshot = target_index_for_availability.observe_root(
            &batch_id_for_availability,
            &game_id_for_availability,
            &mods_root_for_availability,
        )?;
        validate_targets_still_available_with_manifests(
            &plans_for_availability,
            &precomputed_manifests,
            &snapshot,
            &target_index_for_availability,
        )
    })
    .await
    .map_err(|error| AppError::Io(format!("Import target availability check failed: {error}")))?;
    if let Err(error) = availability {
        return rollback_unmoved_lease(mutation_lease, plans.len(), error);
    }
    let selected_id_list = selected_ids.iter().cloned().collect::<Vec<_>>();
    let begun = match crate::modules::ingestion::api::sqlite::import_batch::begin_batch_commit(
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
        app.try_state::<crate::modules::workspace::api::scanner::watcher::WatcherState>()
    else {
        return abort_unapplied_lease(
            mutation_lease,
            AppError::Internal("WatcherState is unavailable".to_string()),
        );
    };
    let watcher_session = watcher.current_session_for_root(&canonical_root);
    let suppression = watcher
        .suppressor
        .suppress_paths(import_mutation_suppression_paths(&plans, &[]));
    let mut journal = Vec::new();
    let mut created_directories = Vec::new();
    let mut flipped_committing: Vec<String> = Vec::with_capacity(plans.len());
    for plan in plans.iter() {
        if let Err(error) =
            crate::modules::ingestion::api::sqlite::import_batch::set_commit_item_state(
                pool,
                &plan.item.id,
                ImportItemStatus::Committing,
                Some(&plan.target.to_string_lossy()),
                Some("planned"),
                None,
            )
            .await
        {
            for item_id in &flipped_committing {
                let _ = crate::modules::ingestion::api::sqlite::import_batch::restore_item_after_rollback(
                    pool,
                    item_id,
                    &error.to_string(),
                )
                .await;
            }
            let _ = crate::modules::ingestion::api::sqlite::import_batch::finish_batch_from_items(
                pool, &batch.id,
            )
            .await;
            mutation_lease.abort_unapplied()?;
            return Err(error.into());
        }
        flipped_committing.push(plan.item.id.clone());
    }
    let mutation_result = execute_moves_owned(
        std::sync::Arc::clone(&plans),
        &mut journal,
        &mut created_directories,
    )
    .await;

    if let Err(move_error) = mutation_result {
        let rollback = rollback_move_journal_owned(journal, created_directories.clone()).await;
        let rollback_succeeded = rollback.is_ok();
        for plan in plans.iter() {
            if rollback_succeeded {
                crate::modules::ingestion::api::sqlite::import_batch::restore_item_after_rollback(
                    pool,
                    &plan.item.id,
                    &move_error.to_string(),
                )
                .await?;
            } else {
                crate::modules::ingestion::api::sqlite::import_batch::set_commit_item_state(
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
        crate::modules::ingestion::api::sqlite::import_batch::finish_batch_from_items(
            pool, &batch.id,
        )
        .await?;
        if let Some(session) = watcher_session.as_ref() {
            watcher.suppressor.commit_scoped_echoes(
                session,
                import_mutation_suppression_paths(&plans, &created_directories),
            );
        }
        drop(suppression);
        if rollback_succeeded {
            for sequence in 0..plans.len() {
                mutation_lease.mark_step_rolled_back(sequence as u32)?;
            }
            mutation_lease.begin_rollback()?;
        }
        let recovery =
            crate::modules::reconciliation::api::disk_reconcile::emit::run_full_internal_disk_reconcile_under_lease(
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

    for plan in plans.iter() {
        if let Err(error) =
            crate::modules::ingestion::api::sqlite::import_batch::set_commit_item_state(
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
            return finish_reconcile_failure_rollback(
                app,
                pool,
                &batch,
                &plans,
                &journal,
                &created_directories,
                watcher.inner(),
                watcher_session.as_ref(),
                mutation_lease,
                combined,
            )
            .await;
        }
    }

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
                crate::modules::library::api::mods::organizer_move::OrganizerMovePathHint {
                    old_path: plan.source.to_string_lossy().into_owned(),
                    new_path: plan.target.to_string_lossy().into_owned(),
                    target_object_id: object_id.clone(),
                }
            })
        })
        .collect();
    let reconcile =
        crate::modules::reconciliation::api::disk_reconcile::emit::run_internal_disk_reconcile_with_path_hints_under_lease(
            app,
            pool,
            &batch.game_id,
            changed_paths,
            path_hints,
            &mutation_lease,
        )
        .await;
    let _game_guard = match reconcile {
        Ok(result) if result.status.applied() => {
            mutation_lease.mark_db_committed()?;
            let game_guard = mutation_lease.commit_keeping_game_lock()?;
            let _ = app.emit("disk_reconcile:result", &result);
            game_guard
        }
        Ok(result) => {
            drop(suppression);
            let error = AppError::Io(format!(
                "Disk reconcile requires attention after import: {:?}",
                result.status
            ));
            return finish_reconcile_failure_rollback(
                app,
                pool,
                &batch,
                &plans,
                &journal,
                &created_directories,
                watcher.inner(),
                watcher_session.as_ref(),
                mutation_lease,
                error,
            )
            .await;
        }
        Err(error) => {
            drop(suppression);
            return finish_reconcile_failure_rollback(
                app,
                pool,
                &batch,
                &plans,
                &journal,
                &created_directories,
                watcher.inner(),
                watcher_session.as_ref(),
                mutation_lease,
                error,
            )
            .await;
        }
    };

    let thumbnail_paths = carry_over_discover_thumbnails_async(std::sync::Arc::clone(&plans)).await;
    if let Some(session) = watcher_session.as_ref() {
        let mut echoed = import_mutation_suppression_paths(&plans, &created_directories);
        echoed.extend(thumbnail_paths);
        watcher.suppressor.commit_scoped_echoes(session, echoed);
    }
    drop(suppression);

    let mut aliases_changed = false;
    let mut metadata_pending = 0_u32;
    let relink_collection_references = input.relink_collection_references;
    for plan in plans.iter() {
        let resolved_object_id =
            resolve_reconciled_object_id(pool, &batch.game_id, &mods_root, plan).await;
        let (item_aliases_changed, item_pending) = finalize_reconciled_item_metadata(
            pool,
            &batch.game_id,
            &plan.item,
            &plan.target.to_string_lossy(),
            resolved_object_id,
            relink_collection_references,
        )
        .await?;
        aliases_changed |= item_aliases_changed;
        if item_pending {
            metadata_pending += 1;
        }
    }
    let archive_failed =
        finish_committed_metadata_phase(app, pool, &batch, aliases_changed).await?;
    let mut report = report_for(&batch.id, &plans, &created_directories);
    report.skipped += recovered_collisions;
    report.collisions += recovered_collisions;
    report.failed += recovered_failures;
    report.failed += u32::from(archive_failed);
    report.metadata_pending = metadata_pending;
    Ok(report)
}

async fn carry_over_discover_thumbnails_async(
    plans: std::sync::Arc<Vec<PlannedMove>>,
) -> Vec<PathBuf> {
    tokio::task::spawn_blocking(move || carry_over_discover_thumbnails(&plans))
        .await
        .unwrap_or_default()
}

fn carry_over_discover_thumbnails(plans: &[PlannedMove]) -> Vec<PathBuf> {
    let mut created = Vec::new();
    for plan in plans {
        if !plan.target.is_dir() {
            continue;
        }
        let Some(local_thumb) = plan
            .item
            .source_metadata
            .get("gamebanana")
            .and_then(|gb| gb.get("localThumbnailPath"))
            .and_then(|v| v.as_str())
        else {
            continue;
        };
        let thumb_src = Path::new(local_thumb);
        let Ok(thumb_meta) = std::fs::symlink_metadata(thumb_src) else {
            continue;
        };
        if thumb_meta.file_type().is_symlink() || !thumb_meta.is_file() {
            continue;
        }
        let has_root_preview =
            crate::modules::workspace::api::scanner::core::thumbnail::find_thumbnail(&plan.target)
                .is_some_and(|found| found.parent() == Some(plan.target.as_path()));
        if has_root_preview {
            continue;
        }
        let ext = thumb_src
            .extension()
            .and_then(|e| e.to_str())
            .filter(|e| {
                matches!(
                    e.to_ascii_lowercase().as_str(),
                    "png" | "jpg" | "jpeg" | "webp"
                )
            })
            .unwrap_or("png");
        let dest = plan.target.join(format!("preview.{ext}"));
        match std::fs::copy(thumb_src, &dest) {
            Ok(_) => created.push(dest),
            Err(err) => log::warn!(
                "Failed to carry over Discover thumbnail '{}' to '{}': {err}",
                thumb_src.display(),
                dest.display()
            ),
        }
    }
    created
}

#[cfg(test)]
mod tests;

#[cfg(test)]
#[path = "../import_commit_tests.rs"]
mod import_commit_tests;
