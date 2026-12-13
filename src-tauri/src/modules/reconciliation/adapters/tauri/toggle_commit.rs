use crate::modules::mutation::coordinator::MutationCoordinator;
use crate::modules::reconciliation::application::disk_reconcile::orchestrator::{
    DiskMutationLease, DiskReconcileState, ToggleStorageProof,
};
use crate::modules::workspace::application::scanner::watcher::{
    TrustedWatcherMutationEvidence, WatcherState,
};
use crate::shared::errors::AppError;
use sqlx::SqlitePool;
use std::path::Path;
use tauri::AppHandle;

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
pub(crate) fn finalize_committed_toggle_projection(
    app: &AppHandle,
    pool: &SqlitePool,
    disk_reconcile_state: &DiskReconcileState,
    watcher_state: &WatcherState,
    op_lock: &MutationCoordinator,
    game_id: &str,
    mods_root: &Path,
    disk_revision: u64,
    trusted_mutation: bool,
    expected_echo_evidence: Option<&TrustedWatcherMutationEvidence>,
    mutation_lease: DiskMutationLease,
    trace_enabled: bool,
) -> Option<String> {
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
    if let Err(error) =
        crate::modules::system::api::app::post_apply::reserve_overlay_sync_revision_for_request(
            game_id,
            crate::modules::reconciliation::api::RuntimeSyncRequest::Full,
        )
    {
        log::error!("Could not invalidate runtime publication after disk commit: {error}");
    }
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
    super::toggle_projection::queue_toggle_projection(
        app.clone(),
        pool.clone(),
        game_id.to_string(),
    );
    diagnostic_operation_id
}
