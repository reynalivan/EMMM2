use super::finalization::{
    finalize_batch_after_metadata, finalize_reconciled_item_metadata,
    finish_committed_metadata_phase,
};
use super::planning::{ensure_target_under_root, physical_import_name, resolve_object_dir};
use crate::modules::ingestion::api::import_batch::placement::append_target_subpath;
use crate::modules::ingestion::api::import_batch::types::{
    ImportBatch, ImportBatchReport, ImportItem, ImportItemStatus,
};
use crate::modules::matching::api::deep_matcher::MasterDb;
use crate::shared::errors::AppError;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use tauri::{Emitter, Manager};

pub(super) async fn recover_interrupted_commits(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    batch: &ImportBatch,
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
        let target = if let Some(destination) = item
            .destination_path
            .as_deref()
            .filter(|value| !value.trim().is_empty())
        {
            PathBuf::from(destination)
        } else {
            let (object_dir, _) =
                resolve_object_dir(pool, batch, item, master_db, mods_root).await?;
            append_target_subpath(&object_dir, batch.target_subpath.as_deref())?
                .join(physical_import_name(&item.planned_name, force_disabled))
        };
        ensure_target_under_root(mods_root, &target, true)?;
        paths.push(((*item).clone(), source, target));
    }

    let preflight_paths = paths
        .iter()
        .filter(|(_, _, target)| !target.exists())
        .map(|(_, _, target)| target.to_string_lossy().into_owned())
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
    let disk_state = app
        .try_state::<crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState>()
        .ok_or_else(|| AppError::Internal("DiskReconcileState is unavailable".to_string()))?;
    let lease = disk_state
        .acquire_mutation_lease(&batch.game_id, operation_lock.inner_lock())
        .await?;
    let watcher = app
        .try_state::<crate::modules::workspace::api::scanner::watcher::WatcherState>()
        .ok_or_else(|| AppError::Internal("WatcherState is unavailable".to_string()))?;
    let suppression = watcher.suppressor.suppress_paths(
        paths
            .iter()
            .flat_map(|(_, source, target)| [source.as_path(), target.as_path()]),
    );
    for (item, source, target) in &paths {
        match (source.exists(), target.exists()) {
            (true, false) => {
                crate::modules::ingestion::api::sqlite::import_batch::set_commit_item_state(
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
                crate::modules::ingestion::api::sqlite::import_batch::set_commit_item_state(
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
                crate::modules::ingestion::api::sqlite::import_batch::set_commit_item_state(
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
    crate::modules::ingestion::api::sqlite::import_batch::finish_batch_from_items(pool, &batch.id)
        .await?;
    drop(lease);
    Ok(())
}

/// Restores `'reconciling'` items whose disk move was rolled back on startup
/// (`target` missing, `source` still on disk) back to `'ready'` so commit
/// retries the move instead of stranding them in `'metadata_pending'`.
pub(super) async fn recover_reconciling_rollbacks(
    pool: &sqlx::SqlitePool,
    batch: &ImportBatch,
    requested_ids: &BTreeSet<String>,
    mods_root: &Path,
) -> Result<bool, AppError> {
    let mut restored_any = false;
    for item in &batch.items {
        if !requested_ids.contains(&item.id) || item.status != ImportItemStatus::Reconciling {
            continue;
        }
        let Some(destination) = item
            .destination_path
            .as_deref()
            .filter(|value| !value.trim().is_empty())
        else {
            continue;
        };
        let target = PathBuf::from(destination);
        if ensure_target_under_root(mods_root, &target, true).is_err() {
            continue;
        }
        let source = PathBuf::from(
            item.staging_path
                .as_deref()
                .unwrap_or(item.source_path.as_str()),
        );
        if !target.exists() && source.exists() {
            crate::modules::ingestion::api::sqlite::import_batch::restore_item_after_rollback(
                pool,
                &item.id,
                "Recovered interrupted import after startup rollback",
            )
            .await?;
            restored_any = true;
        }
    }
    if restored_any {
        crate::modules::ingestion::api::sqlite::import_batch::finish_batch_from_items(
            pool, &batch.id,
        )
        .await?;
    }
    Ok(restored_any)
}

pub(super) async fn mark_unproven_recovery_target(
    pool: &sqlx::SqlitePool,
    item_id: &str,
    target: &Path,
) -> Result<(), AppError> {
    crate::modules::ingestion::api::sqlite::import_batch::set_commit_item_state(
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

pub(super) async fn resume_committed_items(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    batch: &ImportBatch,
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
        crate::modules::reconciliation::api::disk_reconcile::emit::ensure_mutation_preflight(
            app,
            pool,
            &batch.game_id,
        )
        .await?;
        let operation_lock = app
            .try_state::<crate::modules::mutation::coordinator::MutationCoordinator>()
            .ok_or_else(|| {
                AppError::Internal("MutationCoordinator state is unavailable".to_string())
            })?;
        let disk_state = app
            .try_state::<crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState>()
            .ok_or_else(|| AppError::Internal("DiskReconcileState is unavailable".to_string()))?;
        lease = Some(
            disk_state
                .acquire_mutation_lease(&batch.game_id, operation_lock.inner_lock())
                .await?,
        );
    }
    let ids = item_ids.iter().cloned().collect::<Vec<_>>();
    if !crate::modules::ingestion::api::sqlite::import_batch::prepare_items_for_recovery(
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
                let source = item
                    .staging_path
                    .clone()
                    .unwrap_or_else(|| item.source_path.clone());
                [source, item.destination_path.clone().unwrap_or_default()]
            })
            .filter(|path| !path.is_empty())
            .collect::<Vec<_>>();
        let hints = items
            .iter()
            .filter_map(|item| {
                let old_path = item
                    .staging_path
                    .clone()
                    .unwrap_or_else(|| item.source_path.clone());
                item.destination_object_id.as_ref().and_then(|object_id| {
                    item.destination_path.as_ref().map(|destination| {
                        crate::modules::library::api::mods::organizer_move::OrganizerMovePathHint {
                            old_path,
                            new_path: destination.clone(),
                            target_object_id: object_id.clone(),
                        }
                    })
                })
            })
            .collect();
        let reconcile = crate::modules::reconciliation::api::disk_reconcile::emit::run_internal_disk_reconcile_with_path_hints_under_lease(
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
                    crate::modules::ingestion::api::sqlite::import_batch::set_commit_item_state(
                        pool,
                        &item.id,
                        ImportItemStatus::Partial,
                        item.destination_path.as_deref(),
                        Some("committed_with_warning"),
                        Some(&warning),
                    )
                    .await?;
                }
                crate::modules::ingestion::api::sqlite::import_batch::finish_batch_from_items(
                    pool, &batch.id,
                )
                .await?;
                return Ok(recovery_report(&batch.id, 0, 1));
            }
            Err(error) => {
                let warning = format!("Disk reconcile retry failed: {error}");
                for item in &items {
                    crate::modules::ingestion::api::sqlite::import_batch::set_commit_item_state(
                        pool,
                        &item.id,
                        ImportItemStatus::Partial,
                        item.destination_path.as_deref(),
                        Some("committed_with_warning"),
                        Some(&warning),
                    )
                    .await?;
                }
                crate::modules::ingestion::api::sqlite::import_batch::finish_batch_from_items(
                    pool, &batch.id,
                )
                .await?;
                return Ok(recovery_report(&batch.id, 0, 1));
            }
        }
    }
    let _game_guard = match lease {
        Some(active_lease) => active_lease.into_game_lock()?,
        None => {
            let disk_state = app
                .try_state::<crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState>()
                .ok_or_else(|| AppError::Internal("DiskReconcileState is unavailable".to_string()))?;
            disk_state.game_lock(&batch.game_id).lock_owned().await
        }
    };

    let mut aliases_changed = false;
    let mut metadata_pending = 0_u32;
    for item in &items {
        let Some(destination_path) = item.destination_path.clone() else {
            metadata_pending += 1;
            crate::modules::ingestion::api::sqlite::import_batch::set_commit_item_state(
                pool,
                &item.id,
                ImportItemStatus::MetadataPending,
                None,
                Some("metadata_pending"),
                Some(&format!(
                    "Import item '{}' has no reconciled destination path",
                    item.id
                )),
            )
            .await?;
            continue;
        };
        let resolved_object_id =
            resolve_recovery_object_id(pool, batch, item, master_db, mods_root, canonical_root)
                .await;
        let (item_aliases_changed, item_pending) = finalize_reconciled_item_metadata(
            pool,
            &batch.game_id,
            item,
            &destination_path,
            resolved_object_id,
            false,
        )
        .await?;
        aliases_changed |= item_aliases_changed;
        if item_pending {
            metadata_pending += 1;
        }
    }
    let archive_failed = finish_committed_metadata_phase(app, pool, batch, aliases_changed).await?;
    Ok(recovery_report(
        &batch.id,
        metadata_pending,
        u32::from(archive_failed),
    ))
}

async fn resolve_recovery_object_id(
    pool: &sqlx::SqlitePool,
    batch: &ImportBatch,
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
    crate::modules::catalog::api::sqlite::object::get_object_id_by_folder_key(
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

pub(super) fn recovery_report(
    batch_id: &str,
    metadata_pending: u32,
    failed: u32,
) -> ImportBatchReport {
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

pub(super) async fn resume_ready_to_move_archive_finalization(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    batch: &ImportBatch,
) -> Result<ImportBatchReport, AppError> {
    let _admission = crate::modules::mutation::api::admit_immutable_mutation(
        &batch.game_id,
        crate::modules::mutation::api::ImmutableMutationKind::StructuralMutation,
    )?;
    let disk_state = app
        .try_state::<crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState>()
        .ok_or_else(|| AppError::Internal("DiskReconcileState is unavailable".to_string()))?;
    let _game_guard = disk_state.game_lock(&batch.game_id).lock_owned().await;
    let archive_failed = finalize_batch_after_metadata(app, pool, batch).await?;
    Ok(recovery_report(&batch.id, 0, u32::from(archive_failed)))
}
