use super::proofs::{DestinationDirectoryPins, MoveJournalEntry, PlannedMove};
use crate::modules::ingestion::api::import_batch::types::{ImportBatch, ImportItemStatus};
use crate::modules::workspace::api::scanner::watcher::WatcherState;
use crate::shared::errors::AppError;
use std::path::PathBuf;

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

pub(super) async fn rollback_move_journal_owned(
    journal: Vec<MoveJournalEntry>,
    created_directories: Vec<PathBuf>,
) -> Result<(), AppError> {
    tokio::task::spawn_blocking(move || {
        let result = rollback_move_journal(&journal);
        cleanup_created_directories(&created_directories);
        result
    })
    .await
    .map_err(|error| AppError::Io(format!("Import rollback worker failed: {error}")))?
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn rollback_import_after_reconcile_failure(
    _app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    batch: &ImportBatch,
    plans: &[PlannedMove],
    journal: &[MoveJournalEntry],
    created_directories: &[PathBuf],
    watcher: &WatcherState,
    watcher_session: Option<&crate::modules::workspace::api::scanner::watcher::WatcherSession>,
    mutation_lease: &crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskMutationLease,
    reconcile_error: &AppError,
) -> Result<(), AppError> {
    let suppression_paths = import_mutation_suppression_paths(plans, created_directories);
    let suppression = watcher.suppressor.suppress_paths(suppression_paths.clone());
    let rollback =
        rollback_move_journal_owned(journal.to_vec(), created_directories.to_vec()).await;
    for plan in plans {
        if rollback.is_ok() {
            crate::modules::ingestion::api::sqlite::import_batch::restore_item_after_rollback(
                pool,
                &plan.item.id,
                &reconcile_error.to_string(),
            )
            .await?;
        } else {
            crate::modules::ingestion::api::sqlite::import_batch::set_commit_item_state(
                pool,
                &plan.item.id,
                ImportItemStatus::Partial,
                Some(&plan.target.to_string_lossy()),
                Some("committed_with_warning"),
                Some(&reconcile_error.to_string()),
            )
            .await?;
        }
    }
    crate::modules::ingestion::api::sqlite::import_batch::finish_batch_from_items(pool, &batch.id)
        .await?;
    if let Some(session) = watcher_session {
        watcher
            .suppressor
            .commit_scoped_echoes(session, suppression_paths);
    }
    drop(suppression);
    for sequence in 0..plans.len() {
        mutation_lease.mark_step_rolled_back(sequence as u32)?;
    }
    mutation_lease.begin_rollback()?;
    rollback
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn finish_reconcile_failure_rollback<T>(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    batch: &ImportBatch,
    plans: &[PlannedMove],
    journal: &[MoveJournalEntry],
    created_directories: &[PathBuf],
    watcher: &WatcherState,
    watcher_session: Option<&crate::modules::workspace::api::scanner::watcher::WatcherSession>,
    mutation_lease: crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskMutationLease,
    failure: AppError,
) -> Result<T, AppError> {
    if let Err(rollback_error) = rollback_import_after_reconcile_failure(
        app,
        pool,
        batch,
        plans,
        journal,
        created_directories,
        watcher,
        watcher_session,
        &mutation_lease,
        &failure,
    )
    .await
    {
        mutation_lease.fail(rollback_error.to_string())?;
        return Err(rollback_error);
    }
    mutation_lease.finish_rollback()?;
    Err(failure)
}

pub(super) async fn execute_moves_owned(
    plans: std::sync::Arc<Vec<PlannedMove>>,
    journal: &mut Vec<MoveJournalEntry>,
    created_directories: &mut Vec<PathBuf>,
) -> Result<(), AppError> {
    let (result, moved_journal, moved_dirs) =
        tokio::task::spawn_blocking(move || execute_moves_blocking(&plans))
            .await
            .map_err(|error| AppError::Io(format!("Import move worker failed: {error}")))?;
    journal.extend(moved_journal);
    created_directories.extend(moved_dirs);
    result
}

#[cfg(test)]
pub(super) async fn execute_moves(
    plans: &[PlannedMove],
    journal: &mut Vec<MoveJournalEntry>,
    created_directories: &mut Vec<PathBuf>,
) -> Result<(), AppError> {
    let (result, moved_journal, moved_dirs) = execute_moves_blocking(plans);
    journal.extend(moved_journal);
    created_directories.extend(moved_dirs);
    result
}

fn execute_moves_blocking(
    plans: &[PlannedMove],
) -> (Result<(), AppError>, Vec<MoveJournalEntry>, Vec<PathBuf>) {
    let mut journal = Vec::with_capacity(plans.len());
    let mut created_directories = Vec::new();
    let result = (|| -> Result<(), AppError> {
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
                &mut created_directories,
            )?;
        }
        let mut manifest_hashes: Vec<Option<String>> = Vec::with_capacity(plans.len());
        for plan in plans {
            manifest_hashes.push(super::proofs::compute_dir_manifest_hash(&plan.source).ok());
        }
        for ((plan, source_root_pin), expected_hash) in
            plans.iter().zip(&source_root_pins).zip(&manifest_hashes)
        {
            let mut retry_budget = crate::platform::fs::retry::RetryBudget::default();
            plan.source_proof.validate(&plan.source)?;
            if let Some(expected_hex) = expected_hash.as_deref() {
                super::proofs::verify_dir_manifest_hash(&plan.source, expected_hex)?;
            }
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
            let direct = loop {
                match publish_import_source_once(plan, destination_parent, || {}, || {}) {
                    Ok(()) => break Ok(()),
                    Err(error) => match retry_budget.next_delay(&error) {
                        Some(delay) => std::thread::sleep(delay),
                        None => break Err(error),
                    },
                }
            };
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
                    ));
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
    })();
    (result, journal, created_directories)
}

pub(super) fn publish_import_source_once(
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

pub(super) fn import_mutation_suppression_paths(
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

pub(super) fn cleanup_created_directories(paths: &[PathBuf]) {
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

pub(super) fn abort_unapplied_lease<T>(
    lease: crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskMutationLease,
    error: impl Into<AppError>,
) -> Result<T, AppError> {
    lease.abort_unapplied()?;
    Err(error.into())
}

pub(super) fn rollback_unmoved_lease<T>(
    lease: crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskMutationLease,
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

pub(super) fn result_label<T, E: std::fmt::Display>(result: Result<T, E>) -> String {
    match result {
        Ok(_) => "ok".to_string(),
        Err(error) => error.to_string(),
    }
}
