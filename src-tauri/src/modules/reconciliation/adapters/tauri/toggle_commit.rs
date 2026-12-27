use crate::modules::mutation::coordinator::MutationCoordinator;
use crate::modules::reconciliation::application::disk_reconcile::orchestrator::{
    DiskMutationLease, DiskReconcileState,
};
use crate::modules::workspace::api::scanner::watcher::{
    TrustedWatcherMutationEvidence, WatcherState,
};
use crate::shared::errors::AppError;
use sqlx::SqlitePool;
use std::path::Path;
use tauri::AppHandle;

pub(crate) use crate::modules::reconciliation::application::toggle_commit::{
    commit_verified_toggle_disk_mutation, migrate_user_ini_for_renames,
    prepare_trusted_toggle_echoes, rollback_unexecuted_toggle_lease,
    validate_or_degrade_storage_proof, ToggleCommitOutcome,
};

#[allow(clippy::too_many_arguments)]
pub(crate) async fn commit_toggle_disk_and_queue_projection<F, Fut>(
    app: &AppHandle,
    pool: &SqlitePool,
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
    Fut: std::future::Future<Output = Result<(), AppError>>,
{
    let outcome = commit_verified_toggle_disk_mutation(
        disk_reconcile_state,
        watcher_state,
        op_lock,
        game_id,
        mods_root,
        receipt_check,
        applied_sequences,
        trusted_mutation,
        expected_echo_evidence,
        mutation_lease,
        trace_enabled,
        context_label,
        rollback_fs,
    )
    .await?;
    super::toggle_projection::queue_toggle_projection(
        app.clone(),
        pool.clone(),
        game_id.to_string(),
    );
    Ok(outcome)
}
