use sqlx::SqlitePool;
use tauri::{AppHandle, Manager};

use crate::modules::collections::application::collection;
use crate::modules::collections::domain::collection::ApplyResult;
use crate::modules::mutation::coordinator::MutationCoordinator;
use crate::shared::errors::AppError;

pub(super) async fn record_collection_operation(
    telemetry: &Option<crate::modules::system::api::telemetry::TelemetryStore>,
    enabled: bool,
    operation: crate::modules::system::api::telemetry::TelemetryOperation,
    succeeded: bool,
    started_at: std::time::Instant,
) {
    if !enabled || !succeeded {
        return;
    }
    let Some(telemetry) = telemetry else {
        return;
    };
    let event = crate::modules::system::api::telemetry::TelemetryEvent::new(
        operation,
        crate::modules::system::api::telemetry::TelemetryOutcome::Success,
        crate::modules::system::api::telemetry::TelemetryErrorCode::None,
    )
    .with_duration(started_at.elapsed());
    let _ = telemetry
        .record_rollup(env!("CARGO_PKG_VERSION"), event, chrono::Utc::now())
        .await;
}

pub(super) fn collection_apply_changed_disk(result: &ApplyResult) -> bool {
    result.mods_enabled + result.mods_disabled > 0 || !result.runtime_path_rewrites.is_empty()
}

pub(super) async fn ensure_current_runtime_snapshot_preflight(
    app: &AppHandle,
    pool: &SqlitePool,
    game_id: &str,
) -> Result<(), AppError> {
    let result = crate::modules::reconciliation::api::disk_reconcile::emit::mutation_preflight_report_for_paths(
        app, pool, game_id, None,
    )
    .await?;
    if result.status
        == crate::modules::reconciliation::api::disk_reconcile::types::DiskReconcileStatus::AppliedWithFolderConflicts
    {
        let active_paths = collection::active_runtime_snapshot_scope_paths(pool, game_id).await?;
        if current_runtime_snapshot_conflicts_block(&result.folder_conflicts, &active_paths) {
            return Err(
                crate::modules::reconciliation::api::disk_reconcile::emit::folder_conflict_mutation_error(),
            );
        }
    }
    Ok(())
}

pub(super) async fn acquire_current_snapshot_guard(
    app: &AppHandle,
    pool: &SqlitePool,
    coordinator: &MutationCoordinator,
    game_id: &str,
) -> Result<CurrentSnapshotGuard, AppError> {
    let admission = crate::modules::mutation::api::admit_immutable_mutation(
        game_id,
        crate::modules::mutation::api::ImmutableMutationKind::CollectionCapture,
    )?;
    let mutation = acquire_current_snapshot_lease(app, pool, coordinator, game_id).await?;
    Ok(CurrentSnapshotGuard {
        _mutation: mutation,
        _admission: admission,
    })
}

pub(super) async fn acquire_settled_toggle_lease<F, Fut>(
    app: &AppHandle,
    pool: &SqlitePool,
    coordinator: &MutationCoordinator,
    game_id: &str,
    retry_error: &str,
    mut run_preflight: F,
) -> Result<
    crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskMutationLease,
    AppError,
>
where
    F: FnMut(&[String]) -> Fut,
    Fut: std::future::Future<Output = Result<String, AppError>>,
{
    let disk_reconcile = app.state::<
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    >();
    for _ in 0..3 {
        let pending_before = coordinator.pending_toggle_disk_commit_ids(game_id)?;
        let source_epoch = run_preflight(&pending_before).await?;
        let guard = disk_reconcile
            .acquire_nested_mutation_lease(game_id, coordinator)
            .await?;
        let pending_after = coordinator.pending_toggle_disk_commit_ids(game_id)?;
        if pending_after.iter().all(|id| pending_before.contains(id)) {
            let projected_revision = coordinator
                .pending_disk_commits()?
                .into_iter()
                .filter(|operation| pending_after.contains(&operation.id))
                .filter_map(|operation| operation.disk_revision)
                .max();
            crate::modules::reconciliation::api::complete_reconciled_toggle_projection(
                app,
                pool,
                coordinator,
                game_id,
                &source_epoch,
                &pending_after,
                projected_revision,
            )
            .await?;
            return Ok(guard);
        }
        drop(guard);
    }
    Err(AppError::Io(retry_error.to_string()))
}

pub(super) async fn acquire_current_snapshot_lease(
    app: &AppHandle,
    pool: &SqlitePool,
    coordinator: &MutationCoordinator,
    game_id: &str,
) -> Result<
    crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskMutationLease,
    AppError,
> {
    acquire_settled_toggle_lease(
        app,
        pool,
        coordinator,
        game_id,
        "Mods changed repeatedly while capturing the collection; retry once switching settles",
        |_pending_before| async move {
            let source_epoch = crate::modules::reconciliation::api::projection_source_epoch(
                &app.state::<crate::modules::settings::api::config::ConfigService>(),
                game_id,
            )?;
            ensure_current_runtime_snapshot_preflight(app, pool, game_id).await?;
            Ok(source_epoch)
        },
    )
    .await
}

struct TauriSafeModeRuntimePort<'a, F> {
    app: &'a AppHandle,
    pool: &'a SqlitePool,
    coordinator: &'a MutationCoordinator,
    validate: F,
}

impl<F> crate::modules::collections::application::orchestrator::SafeModeRuntimePort
    for TauriSafeModeRuntimePort<'_, F>
where
    F: Fn(&crate::modules::settings::api::config::AppSettings) -> Result<(), AppError>
        + Send
        + Sync,
{
    fn validate_policy(
        &self,
        settings: &crate::modules::settings::api::config::AppSettings,
    ) -> Result<(), AppError> {
        (self.validate)(settings)
    }

    fn acquire_snapshot_lease<'a>(
        &'a self,
        game_id: &'a str,
    ) -> crate::modules::collections::application::orchestrator::BoxFuture<
        'a,
        Result<Box<dyn Send>, AppError>,
    > {
        Box::pin(async move {
            let lease =
                acquire_current_snapshot_lease(self.app, self.pool, self.coordinator, game_id)
                    .await?;
            Ok(Box::new(lease) as Box<dyn Send>)
        })
    }

    fn ensure_preflight<'a>(
        &'a self,
        game_id: &'a str,
        paths: &'a [String],
    ) -> crate::modules::collections::application::orchestrator::BoxFuture<'a, Result<(), AppError>>
    {
        Box::pin(async move {
            crate::modules::reconciliation::api::disk_reconcile::emit::ensure_mutation_preflight_for_paths(
                self.app,
                self.pool,
                game_id,
                Some(paths),
            )
            .await
        })
    }

    fn acquire_mutation_lease<'a>(
        &'a self,
        game_id: &'a str,
    ) -> crate::modules::collections::application::orchestrator::BoxFuture<
        'a,
        Result<Box<dyn Send>, AppError>,
    > {
        Box::pin(async move {
            let disk_reconcile = self.app.state::<
                crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
            >();
            let lease = disk_reconcile
                .acquire_ready_mutation_lease(game_id, self.coordinator.inner_lock())
                .await?;
            Ok(Box::new(lease) as Box<dyn Send>)
        })
    }

    fn enqueue_runtime_sync(
        &self,
        game_id: &str,
        mods_path: &std::path::Path,
        rewrites: &[crate::modules::workspace::api::domain::workspace::WorkspacePathRewrite],
    ) -> u64 {
        crate::modules::reconciliation::api::enqueue_runtime_sync_for_rewrites(
            self.app,
            self.pool,
            game_id,
            mods_path,
            crate::modules::reconciliation::api::RuntimeSyncCause::SafeModeChanged,
            rewrites,
        )
    }

    fn mark_pending_reload(&self, game_id: &str) {
        crate::modules::automation::api::hotkeys::deferred_reload::mark_pending_reload_if_enabled(
            self.app, game_id,
        );
    }
}

pub(crate) async fn execute_safe_mode_toggle_for_app<F>(
    app: &AppHandle,
    game_id: String,
    mods_path: std::path::PathBuf,
    root_identity: String,
    validate_policy: F,
) -> Result<crate::modules::collections::application::orchestrator::SafeModeToggleOutcome, AppError>
where
    F: Fn(&crate::modules::settings::api::config::AppSettings) -> Result<(), AppError>
        + Send
        + Sync,
{
    let config = app
        .try_state::<crate::modules::settings::api::config::ConfigService>()
        .ok_or_else(|| AppError::Internal("ConfigService not available".to_string()))?;
    let pool = app
        .try_state::<SqlitePool>()
        .ok_or_else(|| AppError::Internal("SqlitePool not available".to_string()))?;
    let watcher = app
        .try_state::<crate::modules::workspace::api::scanner::watcher::WatcherState>()
        .ok_or_else(|| AppError::Internal("WatcherState not available".to_string()))?;
    let coordinator = app
        .try_state::<MutationCoordinator>()
        .ok_or_else(|| AppError::Internal("MutationCoordinator not available".to_string()))?;
    let port = TauriSafeModeRuntimePort {
        app,
        pool: pool.inner(),
        coordinator: coordinator.inner(),
        validate: validate_policy,
    };
    crate::modules::collections::application::orchestrator::execute_safe_mode_toggle(
        crate::modules::collections::application::orchestrator::SafeModeToggleRequest {
            pool: pool.inner(),
            config: config.inner(),
            coordinator: coordinator.inner(),
            suppressor: watcher.suppressor.clone(),
            game_id,
            mods_path,
            root_identity,
        },
        &port,
    )
    .await
}

pub(super) struct CurrentSnapshotGuard {
    _mutation: crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskMutationLease,
    _admission: crate::modules::mutation::api::ImmutableMutationPermit,
}

fn current_runtime_snapshot_conflicts_block(
    conflicts: &[crate::modules::reconciliation::api::disk_reconcile::types::FolderNameConflictGroup],
    active_paths: &[String],
) -> bool {
    crate::modules::reconciliation::api::disk_reconcile::emit::conflicts_intersect_paths(
        conflicts,
        active_paths,
    )
}

// ============================================================================
// Runtime state commands
// ============================================================================

#[path = "runtime_commands.rs"]
mod runtime_commands;
pub use runtime_commands::*;

#[path = "capture_commands.rs"]
mod capture_commands;
pub use capture_commands::*;

#[path = "apply_commands.rs"]
mod apply_commands;
pub use apply_commands::*;

#[path = "preview_commands.rs"]
mod preview_commands;
pub use preview_commands::*;

#[path = "recovery_commands.rs"]
mod recovery_commands;
pub use recovery_commands::*;

#[cfg(test)]
#[path = "command_tests.rs"]
mod tests;

#[path = "save_changes.rs"]
mod save_changes;
pub use save_changes::*;
