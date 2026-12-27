//! Thin Tauri adapter for disk-first toggle projection commands and event emission.

use std::sync::Arc;
use tauri::{Emitter, Manager, State};

use crate::modules::mutation::api::MutationCoordinator;
use crate::modules::reconciliation::adapters::sqlite::read_projection_checkpoint;
use crate::modules::reconciliation::application::disk_reconcile::orchestrator::{
    DiskReconcileProgressReporter, DiskReconcileState,
};
use crate::modules::reconciliation::application::disk_reconcile::types::{
    DiskReconcileReason, DiskReconcileResult,
};
use crate::modules::reconciliation::application::ports::{ReconcileEventSink, ReconcileServices};
use crate::modules::reconciliation::application::toggle_projection_worker::{
    complete_reconciled_toggle_projection_with_services,
    run_workspace_switch_projection_with_services,
};
pub(crate) use crate::modules::reconciliation::application::toggle_projection_worker::{
    ensure_projection_epoch, projection_source_epoch,
};
use crate::modules::settings::api::config::ConfigService;
use crate::modules::system::api::app::post_apply::RuntimeSyncRequest;
use crate::modules::workspace::api::scanner::watcher::WatcherState;
use crate::shared::errors::AppError;

#[cfg(test)]
#[path = "toggle_projection/tests.rs"]
mod tests;

#[cfg(test)]
use crate::modules::reconciliation::adapters::sqlite::persist_projection_checkpoint;
#[cfg(test)]
use crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileStatus;
#[cfg(test)]
use crate::modules::reconciliation::application::toggle_projection::{
    legacy_projection_matches_root, projection_rename_proof, proven_projection_events,
    rename_confirmation_operation_ids, trusted_projection_paths, ProjectionRenameProof,
};
#[cfg(test)]
use std::time::Duration;

#[cfg(test)]
use crate::modules::reconciliation::application::toggle_projection_worker::{
    checkpoint_current_projection, next_projection_retry_delay, project_toggle_scope,
    projection_revision_before_repairs,
};

#[derive(Clone, serde::Serialize)]
struct WorkspaceSwitchProjected {
    game_id: String,
    source_epoch: String,
    disk_revision: u64,
}

#[derive(Clone, serde::Serialize, specta::Type)]
pub struct WorkspaceSwitchSnapshot {
    game_id: String,
    source_epoch: String,
    disk_revision: u64,
    projected_revision: u64,
    projection_repair_reason: Option<String>,
}

struct TauriReconcileEventSink {
    app: tauri::AppHandle,
    pool: sqlx::SqlitePool,
}

impl ReconcileEventSink for TauriReconcileEventSink {
    fn emit_reconcile_result(&self, game_id: &str, result: &DiskReconcileResult) {
        if let Err(error) = self.app.emit("disk_reconcile:result", result) {
            log::warn!("Could not emit completed workspace projection for '{game_id}': {error}");
        }
    }

    fn emit_switch_projected(&self, game_id: &str, source_epoch: &str, disk_revision: u64) {
        if let Err(error) = self.app.emit(
            "workspace_switch:projected",
            WorkspaceSwitchProjected {
                game_id: game_id.to_string(),
                source_epoch: source_epoch.to_string(),
                disk_revision,
            },
        ) {
            log::warn!("Could not emit workspace projection revision for '{game_id}': {error}");
        }
    }

    fn enqueue_effective_mods_runtime_sync(&self, game_id: &str, request: RuntimeSyncRequest) {
        crate::modules::reconciliation::api::enqueue_runtime_sync_scoped(
            &self.app,
            &self.pool,
            game_id,
            crate::modules::reconciliation::api::RuntimeSyncCause::EffectiveModsChanged,
            request,
        );
    }

    fn progress_reporter(
        &self,
        game_id: &str,
        reason: DiskReconcileReason,
    ) -> Option<Arc<DiskReconcileProgressReporter>> {
        Some(Arc::new(DiskReconcileProgressReporter::new(
            self.app.clone(),
            game_id,
            reason,
        )))
    }
}

pub(crate) async fn complete_reconciled_toggle_projection(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    coordinator: &MutationCoordinator,
    game_id: &str,
    expected_epoch: &str,
    pending_ids: &[String],
    revision: Option<u64>,
) -> Result<(), AppError> {
    let config = app.state::<ConfigService>();
    let state = app.state::<DiskReconcileState>();
    let watcher = app.state::<WatcherState>();
    let services = ReconcileServices {
        pool,
        config: config.inner(),
        state: state.inner(),
        watcher: watcher.inner(),
        coordinator,
    };
    let sink = TauriReconcileEventSink {
        app: app.clone(),
        pool: pool.clone(),
    };
    complete_reconciled_toggle_projection_with_services(
        services,
        &sink,
        game_id,
        expected_epoch,
        pending_ids,
        revision,
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn get_workspace_switch_snapshot(
    game_id: String,
    config: State<'_, ConfigService>,
    pool: State<'_, sqlx::SqlitePool>,
    coordinator: State<'_, MutationCoordinator>,
) -> Result<WorkspaceSwitchSnapshot, AppError> {
    let source_epoch = projection_source_epoch(config.inner(), &game_id)?;
    let mut projected_revision =
        read_projection_checkpoint(pool.inner(), &game_id, &source_epoch).await?;
    let repair = coordinator.earliest_toggle_projection_repair(&game_id, &source_epoch)?;
    if let Some((revision, _)) = &repair {
        projected_revision = projected_revision.min(revision.saturating_sub(1));
    }
    let disk_revision =
        coordinator.latest_toggle_disk_revision_in_epoch(&game_id, Some(&source_epoch))?;
    ensure_projection_epoch(config.inner(), &game_id, &source_epoch)?;
    Ok(WorkspaceSwitchSnapshot {
        game_id,
        source_epoch,
        disk_revision,
        projected_revision,
        projection_repair_reason: repair.map(|(_, reason)| reason),
    })
}

pub(crate) fn queue_toggle_projection(
    app: tauri::AppHandle,
    pool: sqlx::SqlitePool,
    game_id: String,
) {
    let state = app.state::<DiskReconcileState>();
    state.projection_wakeup(&game_id).notify_one();
    if !state.try_claim_switch_projection(&game_id) {
        return;
    }
    tauri::async_runtime::spawn(async move {
        struct RunningProjectionGuard {
            app: tauri::AppHandle,
            game_id: String,
        }
        impl Drop for RunningProjectionGuard {
            fn drop(&mut self) {
                self.app
                    .state::<DiskReconcileState>()
                    .release_switch_projection(&self.game_id);
            }
        }
        let _guard = RunningProjectionGuard {
            app: app.clone(),
            game_id: game_id.clone(),
        };
        let config = app.state::<ConfigService>();
        let state = app.state::<DiskReconcileState>();
        let watcher = app.state::<WatcherState>();
        let coordinator = app.state::<MutationCoordinator>();
        let services = ReconcileServices {
            pool: &pool,
            config: config.inner(),
            state: state.inner(),
            watcher: watcher.inner(),
            coordinator: coordinator.inner(),
        };
        let sink = TauriReconcileEventSink {
            app: app.clone(),
            pool: pool.clone(),
        };
        run_workspace_switch_projection_with_services(services, &sink, &game_id).await;
    });
}
