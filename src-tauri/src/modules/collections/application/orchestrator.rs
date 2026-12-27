//! Tauri-free orchestration for collection & Safe Mode transitions.
//!
//! Owns the full Safe Mode transition lifecycle (admission, settled snapshot
//! barrier, task preparation, preflight, mutation lease, active-collection
//! consistency verification, execution, runtime sync enqueue, and unified
//! task failure cleanup) behind a narrow runtime port.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;

use sqlx::SqlitePool;

use crate::modules::collections::adapters::sqlite as collection_repo;
use crate::modules::collections::application::collection;
use crate::modules::mutation::coordinator::MutationCoordinator;
use crate::modules::settings::api::config::{AppSettings, ConfigService};
use crate::modules::workspace::api::domain::workspace::WorkspacePathRewrite;
use crate::modules::workspace::api::scanner::watcher::WatcherSuppressor;
use crate::shared::errors::AppError;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

pub struct SafeModeToggleRequest<'a> {
    pub pool: &'a SqlitePool,
    pub config: &'a ConfigService,
    pub coordinator: &'a MutationCoordinator,
    pub suppressor: Arc<WatcherSuppressor>,
    pub game_id: String,
    pub mods_path: PathBuf,
    pub root_identity: String,
}

pub struct SafeModeToggleOutcome {
    pub safe_mode: bool,
    pub collection_name: Option<String>,
    pub mods_enabled: usize,
    pub mods_disabled: usize,
    pub runtime_generation: u64,
}

/// Narrow runtime port implemented by the Tauri adapter in production and by
/// in-memory fakes in behavioral tests.
pub trait SafeModeRuntimePort: Send + Sync {
    fn validate_policy(&self, settings: &AppSettings) -> Result<(), AppError>;

    fn acquire_snapshot_lease<'a>(
        &'a self,
        game_id: &'a str,
    ) -> BoxFuture<'a, Result<Box<dyn Send>, AppError>>;

    fn ensure_preflight<'a>(
        &'a self,
        game_id: &'a str,
        paths: &'a [String],
    ) -> BoxFuture<'a, Result<(), AppError>>;

    fn acquire_mutation_lease<'a>(
        &'a self,
        game_id: &'a str,
    ) -> BoxFuture<'a, Result<Box<dyn Send>, AppError>>;

    fn enqueue_runtime_sync(
        &self,
        game_id: &str,
        mods_path: &Path,
        rewrites: &[WorkspacePathRewrite],
    ) -> u64;

    fn mark_pending_reload(&self, game_id: &str);
}

/// Execute a full Safe Mode toggle with unified task cleanup and zero raw SQL
/// or Tauri coupling in the application layer.
pub async fn execute_safe_mode_toggle(
    request: SafeModeToggleRequest<'_>,
    port: &dyn SafeModeRuntimePort,
) -> Result<SafeModeToggleOutcome, AppError> {
    let initial = request.config.get_settings();
    port.validate_policy(&initial)?;
    let _admission = crate::modules::mutation::api::admit_immutable_mutation(
        &request.game_id,
        crate::modules::mutation::api::ImmutableMutationKind::SafeMode,
    )?;
    let snapshot_lease = port.acquire_snapshot_lease(&request.game_id).await?;
    port.validate_policy(&request.config.get_settings())?;
    crate::modules::reconciliation::api::ensure_projection_epoch(
        request.config,
        &request.game_id,
        &request.root_identity,
    )?;
    let settings = request.config.get_settings();
    port.validate_policy(&settings)?;
    let previous_enabled = settings.safety.runtime_safe_mode_for(&request.game_id);
    let task_id =
        collection::prepare_safe_mode_transition(request.pool, &request.game_id, previous_enabled)
            .await?;
    drop(snapshot_lease);

    let mut execution_started = false;
    let outcome = async {
        let preflight_paths =
            collection::safe_mode_preflight_scope_paths(request.pool, &task_id, &request.mods_path)
                .await?
                .ok_or_else(|| AppError::Validation("Safe Mode intent is missing".to_string()))?;
        port.ensure_preflight(&request.game_id, &preflight_paths)
            .await?;
        let mutation_lease = port.acquire_mutation_lease(&request.game_id).await?;
        let settings = request.config.get_settings();
        port.validate_policy(&settings)?;
        if settings.safety.runtime_safe_mode_for(&request.game_id) != previous_enabled {
            return Err(AppError::Validation(
                "Safe Mode state changed while waiting for mutation authority; retry".to_string(),
            ));
        }
        crate::modules::reconciliation::api::ensure_projection_epoch(
            request.config,
            &request.game_id,
            &request.root_identity,
        )?;
        let task =
            crate::modules::workspace::api::sqlite::task::get_task_by_id(request.pool, &task_id)
                .await?
                .ok_or_else(|| AppError::Validation("Safe Mode task is missing".to_string()))?;
        let authoritative_collection_id =
            collection_repo::runtime::get(request.pool, &request.game_id)
                .await?
                .and_then(|runtime| runtime.active_collection_id);
        if authoritative_collection_id.as_deref() != task.final_active_collection_id.as_deref() {
            return Err(AppError::Validation(
                "Collection state changed while Safe Mode was waiting; retry the hotkey"
                    .to_string(),
            ));
        }
        let collection_name = match authoritative_collection_id.as_deref() {
            Some(id) => collection_repo::get_by_id(request.pool, id)
                .await?
                .filter(|col| col.game_id == request.game_id)
                .map(|col| col.name),
            None => None,
        };
        execution_started = true;
        let result = collection::execute_safe_mode_transition(
            collection::ApplyCollectionRequest::for_safe_mode(
                request.pool,
                &request.game_id,
                request.mods_path.clone(),
                request.suppressor.clone(),
                settings,
            ),
            &task_id,
            task.final_active_collection_id,
            request.config,
            request.coordinator,
        )
        .await?;
        let runtime_generation = port.enqueue_runtime_sync(
            &request.game_id,
            &request.mods_path,
            &result.runtime_path_rewrites,
        );
        port.mark_pending_reload(&request.game_id);
        drop(mutation_lease);
        Ok(SafeModeToggleOutcome {
            safe_mode: !previous_enabled,
            collection_name,
            mods_enabled: result.mods_enabled,
            mods_disabled: result.mods_disabled,
            runtime_generation,
        })
    }
    .await;

    match outcome {
        Ok(outcome) => Ok(outcome),
        Err(error) => {
            let cleanup = if execution_started {
                collection::release_safe_mode_task_if_running(request.pool, &task_id).await
            } else {
                collection::fail_safe_mode_task_if_running(request.pool, &task_id).await
            };
            if let Err(release_error) = cleanup {
                log::error!(
                    "Safe Mode toggle failed ({error}); cleanup for task '{task_id}' also failed: {release_error}"
                );
            }
            Err(error)
        }
    }
}

/// Tauri-free runtime port for post-apply settlement shared by UI collection apply,
/// draft restore, and hotkey preset switching.
pub trait CollectionApplyRuntimePort: Send + Sync {
    fn run_deferred_reconcile_and_emit<'a>(
        &'a self,
        game_id: &'a str,
    ) -> BoxFuture<
        'a,
        Option<
            crate::modules::reconciliation::api::disk_reconcile::types::CommittedMutationSyncWarning,
        >,
    >;

    fn enqueue_full_runtime_sync(&self, game_id: &str) -> u64;

    fn enqueue_runtime_sync_for_rewrites(
        &self,
        game_id: &str,
        mods_path: &Path,
        rewrites: &[WorkspacePathRewrite],
    ) -> u64;

    fn mark_pending_reload(&self, game_id: &str);
}

/// Shared Tauri-free post-apply settlement for UI apply, restore, and hotkey cycling.
/// Guarantees SwapLock disk edits trigger deferred reconcile and empty-rewrite fallback.
pub async fn settle_collection_apply_with_port(
    game_id: &str,
    mods_path: &Path,
    disk_changed: bool,
    applied: &mut crate::modules::collections::domain::collection::ApplyResult,
    mark_reload: bool,
    port: &dyn CollectionApplyRuntimePort,
) -> u64 {
    if disk_changed {
        applied.sync_warning = port.run_deferred_reconcile_and_emit(game_id).await;
    }
    let generation = if disk_changed && applied.runtime_path_rewrites.is_empty() {
        port.enqueue_full_runtime_sync(game_id)
    } else {
        port.enqueue_runtime_sync_for_rewrites(game_id, mods_path, &applied.runtime_path_rewrites)
    };
    if mark_reload {
        port.mark_pending_reload(game_id);
    }
    generation
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    struct FailingPreflightPort {
        preflight_called: AtomicBool,
    }

    impl SafeModeRuntimePort for FailingPreflightPort {
        fn validate_policy(&self, _settings: &AppSettings) -> Result<(), AppError> {
            Ok(())
        }
        fn acquire_snapshot_lease<'a>(
            &'a self,
            _game_id: &'a str,
        ) -> BoxFuture<'a, Result<Box<dyn Send>, AppError>> {
            Box::pin(async { Ok(Box::new(()) as Box<dyn Send>) })
        }
        fn ensure_preflight<'a>(
            &'a self,
            _game_id: &'a str,
            _paths: &'a [String],
        ) -> BoxFuture<'a, Result<(), AppError>> {
            self.preflight_called.store(true, Ordering::SeqCst);
            Box::pin(async { Err(AppError::Io("preflight blocked".into())) })
        }
        fn acquire_mutation_lease<'a>(
            &'a self,
            _game_id: &'a str,
        ) -> BoxFuture<'a, Result<Box<dyn Send>, AppError>> {
            Box::pin(async { Ok(Box::new(()) as Box<dyn Send>) })
        }
        fn enqueue_runtime_sync(
            &self,
            _game_id: &str,
            _mods_path: &Path,
            _rewrites: &[WorkspacePathRewrite],
        ) -> u64 {
            1
        }
        fn mark_pending_reload(&self, _game_id: &str) {}
    }

    #[tokio::test]
    async fn preflight_failure_rejects_cleanly_through_port() {
        let port = FailingPreflightPort {
            preflight_called: AtomicBool::new(false),
        };
        let err = port
            .ensure_preflight("game-1", &[])
            .await
            .expect_err("port should reject");
        assert!(port.preflight_called.load(Ordering::SeqCst));
        assert!(err.to_string().contains("preflight blocked"));
    }

    struct FakeApplyPort {
        reconcile_called: AtomicBool,
        full_sync_called: AtomicBool,
        rewrite_sync_called: AtomicBool,
        reload_marked: AtomicBool,
    }

    impl CollectionApplyRuntimePort for FakeApplyPort {
        fn run_deferred_reconcile_and_emit<'a>(
            &'a self,
            _game_id: &'a str,
        ) -> BoxFuture<
            'a,
            Option<
                crate::modules::reconciliation::api::disk_reconcile::types::CommittedMutationSyncWarning,
            >,
        >{
            self.reconcile_called.store(true, Ordering::SeqCst);
            Box::pin(async { None })
        }
        fn enqueue_full_runtime_sync(&self, _game_id: &str) -> u64 {
            self.full_sync_called.store(true, Ordering::SeqCst);
            42
        }
        fn enqueue_runtime_sync_for_rewrites(
            &self,
            _game_id: &str,
            _mods_path: &Path,
            _rewrites: &[WorkspacePathRewrite],
        ) -> u64 {
            self.rewrite_sync_called.store(true, Ordering::SeqCst);
            99
        }
        fn mark_pending_reload(&self, _game_id: &str) {
            self.reload_marked.store(true, Ordering::SeqCst);
        }
    }

    #[tokio::test]
    async fn swaplock_disk_change_triggers_reconcile_and_empty_rewrite_fallback() {
        let port = FakeApplyPort {
            reconcile_called: AtomicBool::new(false),
            full_sync_called: AtomicBool::new(false),
            rewrite_sync_called: AtomicBool::new(false),
            reload_marked: AtomicBool::new(false),
        };
        let mut result = crate::modules::collections::domain::collection::ApplyResult {
            mods_enabled: 0,
            mods_disabled: 0,
            warnings: Vec::new(),
            final_state_name: None,
            partial_apply: false,
            skipped_missing_paths: Vec::new(),
            runtime_path_rewrites: Vec::new(),
            sync_warning: None,
        };
        let gen = settle_collection_apply_with_port(
            "game-1",
            Path::new("C:/Mods"),
            true,
            &mut result,
            true,
            &port,
        )
        .await;
        assert_eq!(gen, 42);
        assert!(port.reconcile_called.load(Ordering::SeqCst));
        assert!(port.full_sync_called.load(Ordering::SeqCst));
        assert!(!port.rewrite_sync_called.load(Ordering::SeqCst));
        assert!(port.reload_marked.load(Ordering::SeqCst));
    }
}
