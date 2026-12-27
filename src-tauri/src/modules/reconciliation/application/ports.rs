//! Tauri-free dependency bundle and event sink port for reconciliation workflows.

use std::sync::Arc;

use sqlx::SqlitePool;

use crate::modules::mutation::api::MutationCoordinator;
use crate::modules::reconciliation::application::disk_reconcile::orchestrator::{
    DiskReconcileProgressReporter, DiskReconcileState,
};
use crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileResult;
use crate::modules::settings::api::config::ConfigService;
use crate::modules::system::api::app::post_apply::RuntimeSyncRequest;
use crate::modules::workspace::api::scanner::watcher::WatcherState;

/// Explicit service dependencies for reconciliation application logic,
/// replacing dynamic `tauri::AppHandle::state::<T>()` lookups.
#[derive(Clone, Copy)]
pub(crate) struct ReconcileServices<'a> {
    pub pool: &'a SqlitePool,
    pub config: &'a ConfigService,
    pub state: &'a DiskReconcileState,
    pub watcher: &'a WatcherState,
    pub coordinator: &'a MutationCoordinator,
}

/// Narrow side-effect port implemented by the Tauri adapter in production
/// and by lightweight fakes in in-process tests.
pub(crate) trait ReconcileEventSink: Send + Sync {
    fn emit_reconcile_result(&self, game_id: &str, result: &DiskReconcileResult);
    fn emit_switch_projected(&self, game_id: &str, source_epoch: &str, disk_revision: u64);
    fn enqueue_effective_mods_runtime_sync(&self, game_id: &str, request: RuntimeSyncRequest);
    fn progress_reporter(
        &self,
        _game_id: &str,
        _reason: crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileReason,
    ) -> Option<Arc<DiskReconcileProgressReporter>> {
        None
    }
}
