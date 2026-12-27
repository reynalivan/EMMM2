//! Deep Tauri-free disk-first toggle commit transaction helpers.
//!
//! Centralizes the shared invariant sequence for both single/object switches
//! (`switch_exec.rs`) and bulk toggle chunks (`toggle_chunk.rs`):
//! - storage-proof validation/degradation
//! - trusted watcher rename-echo registration
//! - pre-execution lease rollback
//! - disk receipt verification -> `DiskCommitted` -> atomic rollback on failure
//! - `d3dx_user.ini` path migration + echo commit + runtime-effect staging.

use std::future::Future;
use std::path::{Path, PathBuf};

use crate::modules::mutation::api::{MutationCoordinator, StepSettlement};
use crate::modules::reconciliation::application::disk_reconcile::orchestrator::{
    DiskMutationLease, DiskReconcileState, ToggleStorageProof,
};
use crate::modules::reconciliation::application::disk_reconcile::types::PendingRuntimeEffects;
use crate::modules::settings::api::config::ConfigService;
use crate::modules::workspace::api::scanner::watcher::{
    ExpectedRenameEcho, TrustedWatcherMutationEvidence, WatcherState,
};
use crate::shared::errors::AppError;

pub(crate) struct ToggleCommitOutcome {
    pub disk_revision: u64,
    pub diagnostic_operation_id: Option<String>,
}

pub(crate) fn validate_or_degrade_storage_proof<'a>(
    disk_reconcile_state: &DiskReconcileState,
    watcher_state: &WatcherState,
    game_id: &str,
    mods_root: &Path,
    paths: &[String],
    storage_proof: Option<&'a ToggleStorageProof>,
    context_label: &str,
) -> Result<Option<&'a ToggleStorageProof>, AppError> {
    let Some(proof) = storage_proof else {
        return Ok(None);
    };
    match disk_reconcile_state.validate_toggle_storage_proof(
        game_id,
        mods_root,
        paths,
        proof,
        watcher_state,
    ) {
        Ok(()) => Ok(Some(proof)),
        Err(AppError::Io(ref msg)) if msg.starts_with("Toggle watcher coverage changed") => {
            log::debug!("Degrading {context_label} storage_proof to regional preflight: {msg}");
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn prepare_trusted_toggle_echoes(
    disk_reconcile_state: &DiskReconcileState,
    watcher_state: &WatcherState,
    game_id: &str,
    mods_root: &Path,
    step_paths: &[String],
    trusted_scope: bool,
    storage_proof: Option<&ToggleStorageProof>,
    echoes: impl IntoIterator<Item = ExpectedRenameEcho>,
) -> (bool, Option<TrustedWatcherMutationEvidence>) {
    let trusted_session = trusted_scope
        .then(|| watcher_state.current_session_for_root(mods_root))
        .flatten()
        .filter(|session| {
            storage_proof.is_some_and(|proof| proof.session() == session)
                || disk_reconcile_state.trusted_toggle_session_is_ready(
                    game_id,
                    mods_root,
                    step_paths,
                    session.generation(),
                )
        });
    let expected_echo_evidence = trusted_session.as_ref().map(|session| {
        watcher_state
            .suppressor
            .expect_rename_echoes(game_id, session, echoes)
    });
    (trusted_session.is_some(), expected_echo_evidence)
}

pub(crate) fn rollback_unexecuted_toggle_lease(
    mutation_lease: DiskMutationLease,
    planned_sequences: &[u32],
) -> Result<(), AppError> {
    mutation_lease.begin_rollback()?;
    let settlements = planned_sequences
        .iter()
        .map(|sequence| (*sequence, StepSettlement::RolledBack))
        .collect::<Vec<_>>();
    mutation_lease.settle_steps(&settlements)?;
    mutation_lease.finish_rollback()
}

pub(crate) fn migrate_user_ini_for_renames(
    config: &ConfigService,
    game_id: &str,
    mods_root: &Path,
    renames: &[(PathBuf, PathBuf)],
) {
    if renames.is_empty() {
        return;
    }
    if let Some(instance_path) = config
        .get_settings()
        .games
        .iter()
        .find(|game| game.id == game_id)
        .map(|game| game.instance_path.clone())
        .filter(|path| !path.as_os_str().is_empty())
    {
        let pairs: Vec<(&Path, &Path)> = renames
            .iter()
            .map(|(old_path, new_path)| (old_path.as_path(), new_path.as_path()))
            .collect();
        let _ = crate::modules::library::api::ini::user_ini::migrate_mod_paths_in_user_ini(
            &instance_path,
            mods_root,
            &pairs,
        );
    }
}

/// Complete disk-first toggle durability: verify receipt, commit journal
/// `DiskCommitted` (or atomically roll back filesystem + journal + echoes on
/// error), commit rename echoes, stage runtime effects, and release the lease.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn commit_verified_toggle_disk_mutation<F, Fut>(
    disk_reconcile_state: &DiskReconcileState,
    watcher_state: &WatcherState,
    op_lock: &MutationCoordinator,
    game_id: &str,
    mods_root: &Path,
    receipt_check: Result<(), AppError>,
    applied_sequences: &[u32],
    trusted_mutation: bool,
    expected_echo_evidence: Option<&TrustedWatcherMutationEvidence>,
    mutation_lease: DiskMutationLease,
    trace_enabled: bool,
    context_label: &str,
    rollback_fs: F,
) -> Result<ToggleCommitOutcome, AppError>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<(), AppError>>,
{
    let disk_revision = match receipt_check.and_then(|()| mutation_lease.mark_disk_committed()) {
        Ok(revision) => revision,
        Err(error) => {
            if let Some(evidence) = expected_echo_evidence {
                watcher_state
                    .suppressor
                    .discard_expected_rename_echoes(evidence);
            }
            let rollback_started = mutation_lease.begin_rollback();
            if let Err(rollback_error) = rollback_fs().await {
                let message = format!(
                    "{context_label} failed: {error}; filesystem rollback failed: {rollback_error}"
                );
                disk_reconcile_state.invalidate_authority(game_id, mods_root);
                if let Err(journal_error) = mutation_lease.fail(message.clone()) {
                    return Err(AppError::Io(format!(
                        "{message}; could not record failed operation: {journal_error}"
                    )));
                }
                return Err(AppError::Io(message));
            }
            if let Err(rollback_error) = rollback_started {
                disk_reconcile_state.invalidate_authority(game_id, mods_root);
                return Err(AppError::Io(format!(
                    "{context_label} failed: {error}; could not mark rollback started: {rollback_error}"
                )));
            }
            for sequence in applied_sequences {
                mutation_lease.mark_step_rolled_back(*sequence)?;
            }
            mutation_lease.finish_rollback()?;
            disk_reconcile_state.invalidate_authority(game_id, mods_root);
            return Err(error);
        }
    };

    if let Some(evidence) = expected_echo_evidence {
        if !watcher_state
            .suppressor
            .commit_expected_rename_echoes(evidence)
        {
            disk_reconcile_state.invalidate_authority(game_id, mods_root);
        }
    }
    if !trusted_mutation {
        disk_reconcile_state.invalidate_authority(game_id, mods_root);
    }
    disk_reconcile_state.stage_runtime_effects(
        game_id,
        PendingRuntimeEffects {
            collections_dirty: true,
            overlay_refresh: true,
        },
    );
    drop(mutation_lease);
    let diagnostic_operation_id = trace_enabled.then(|| {
        op_lock
            .pending_disk_commits()
            .ok()
            .and_then(|operations| {
                operations
                    .into_iter()
                    .find(|operation| operation.disk_revision == Some(disk_revision))
            })
            .map(|operation| operation.id)
            .unwrap_or_else(|| "unavailable".to_string())
    });

    Ok(ToggleCommitOutcome {
        disk_revision,
        diagnostic_operation_id,
    })
}
