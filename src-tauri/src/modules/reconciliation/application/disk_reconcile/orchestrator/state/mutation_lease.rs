use super::DiskReconcileState;
use crate::shared::errors::AppError;
use std::path::Path;
use std::sync::Arc;
use tokio::sync::OwnedMutexGuard;

/// Owned proof that a disk mutation holds both serialization locks in the
/// only supported order: per-game first, then the global operation lock.
pub struct DiskMutationLease {
    _game_guard: OwnedMutexGuard<()>,
    operation_guard: DiskMutationOperationGuard,
}

pub(crate) struct ToggleStorageProof {
    pub(super) session: crate::modules::workspace::api::scanner::watcher::WatcherSession,
    pub(super) namespace: Arc<crate::platform::fs::file_utils::FilesystemNamespaceProof>,
}

impl ToggleStorageProof {
    pub(crate) fn session(
        &self,
    ) -> &crate::modules::workspace::api::scanner::watcher::WatcherSession {
        &self.session
    }

    pub(crate) fn namespace(
        &self,
    ) -> Arc<crate::platform::fs::file_utils::FilesystemNamespaceProof> {
        Arc::clone(&self.namespace)
    }
}

enum DiskMutationOperationGuard {
    LockOnly {
        _guard: crate::platform::fs::operation_lock::OpGuard,
    },
    Exempt(crate::modules::mutation::coordinator::MutationExemptionGuard),
    Durable(crate::modules::mutation::coordinator::MutationGuard),
}

impl DiskMutationLease {
    pub(crate) fn from_reconcile_guard(
        game_guard: OwnedMutexGuard<()>,
        operation_guard: crate::platform::fs::operation_lock::OpGuard,
    ) -> Self {
        Self {
            _game_guard: game_guard,
            operation_guard: DiskMutationOperationGuard::LockOnly {
                _guard: operation_guard,
            },
        }
    }

    pub(crate) fn from_exempt_guard(
        game_guard: OwnedMutexGuard<()>,
        operation_guard: crate::modules::mutation::coordinator::MutationExemptionGuard,
    ) -> Self {
        Self {
            _game_guard: game_guard,
            operation_guard: DiskMutationOperationGuard::Exempt(operation_guard),
        }
    }

    pub(crate) fn from_durable_guard(
        game_guard: OwnedMutexGuard<()>,
        operation_guard: crate::modules::mutation::coordinator::MutationGuard,
    ) -> Self {
        Self {
            _game_guard: game_guard,
            operation_guard: DiskMutationOperationGuard::Durable(operation_guard),
        }
    }

    pub(crate) fn from_ready_durable_guard(
        state: &DiskReconcileState,
        game_id: &str,
        game_guard: OwnedMutexGuard<()>,
        operation_guard: crate::modules::mutation::coordinator::MutationGuard,
    ) -> Result<Self, AppError> {
        let lease = Self::from_durable_guard(game_guard, operation_guard);
        if let Err(error) = state.ensure_core_ready_for_mutation(game_id) {
            lease.abort_unapplied()?;
            return Err(error);
        }
        Ok(lease)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn from_toggle_scope_guard(
        state: &DiskReconcileState,
        game_id: &str,
        mods_root: &Path,
        paths: &[String],
        game_guard: OwnedMutexGuard<()>,
        operation_guard: crate::modules::mutation::coordinator::MutationGuard,
        storage_proof: Option<(
            &ToggleStorageProof,
            &crate::modules::workspace::api::scanner::watcher::WatcherState,
        )>,
        repair: impl AsyncFnOnce(
            &OwnedMutexGuard<()>,
            &crate::modules::mutation::coordinator::MutationGuard,
        ) -> Result<(), AppError>,
    ) -> Result<Self, AppError> {
        if let Some((proof, watcher)) = storage_proof {
            let validation =
                state.validate_toggle_storage_proof(game_id, mods_root, paths, proof, watcher);
            if let Err(error) = validation {
                operation_guard.abort_unapplied()?;
                return Err(error);
            }
            return Ok(Self::from_durable_guard(game_guard, operation_guard));
        }
        // Watcher observations can arrive while the durable plan is written.
        // Repair once under the same guards without rebinding that plan.
        if !state.toggle_scope_is_ready(game_id, mods_root, paths) {
            if let Err(error) = repair(&game_guard, &operation_guard).await {
                operation_guard.abort_unapplied()?;
                return Err(error);
            }
        }
        let lease = Self::from_durable_guard(game_guard, operation_guard);
        if !state.toggle_scope_is_ready(game_id, mods_root, paths) {
            lease.abort_unapplied()?;
            return Err(AppError::Io(
                "Target disk authority changed during switch preparation; retry after repair"
                    .to_string(),
            ));
        }
        Ok(lease)
    }

    pub(crate) fn operation_guard(&self) -> &crate::platform::fs::operation_lock::OpGuard {
        match &self.operation_guard {
            DiskMutationOperationGuard::LockOnly { _guard } => _guard,
            DiskMutationOperationGuard::Exempt(guard) => guard.op_guard(),
            DiskMutationOperationGuard::Durable(guard) => guard.op_guard(),
        }
    }

    fn durable_guard(
        &self,
    ) -> Result<&crate::modules::mutation::coordinator::MutationGuard, AppError> {
        match &self.operation_guard {
            DiskMutationOperationGuard::Durable(guard) => Ok(guard),
            DiskMutationOperationGuard::LockOnly { .. } | DiskMutationOperationGuard::Exempt(_) => {
                Err(AppError::Internal(
                    "Mutation lease has no durable operation plan".to_string(),
                ))
            }
        }
    }

    fn into_durable_guard(
        self,
    ) -> Result<crate::modules::mutation::coordinator::MutationGuard, AppError> {
        match self.operation_guard {
            DiskMutationOperationGuard::Durable(guard) => Ok(guard),
            DiskMutationOperationGuard::LockOnly { .. } | DiskMutationOperationGuard::Exempt(_) => {
                Err(AppError::Internal(
                    "Mutation lease has no durable operation plan".to_string(),
                ))
            }
        }
    }

    pub(crate) fn mark_step_applied(&self, sequence: u32) -> Result<(), AppError> {
        self.durable_guard()?.mark_step_applied(sequence)
    }

    pub(crate) fn settle_steps(
        &self,
        settlements: &[(u32, crate::modules::mutation::api::StepSettlement)],
    ) -> Result<(), AppError> {
        self.durable_guard()?.settle_steps(settlements)
    }

    pub(crate) fn mark_db_committed(&self) -> Result<(), AppError> {
        self.durable_guard()?.mark_db_committed()
    }

    pub(crate) fn mark_disk_committed(&self) -> Result<u64, AppError> {
        self.durable_guard()?.mark_disk_committed()
    }

    pub(crate) fn begin_rollback(&self) -> Result<(), AppError> {
        self.durable_guard()?.begin_rollback()
    }

    pub(crate) fn abort_unapplied(self) -> Result<(), AppError> {
        self.into_durable_guard()?.abort_unapplied()
    }

    pub(crate) fn mark_step_rolled_back(&self, sequence: u32) -> Result<(), AppError> {
        self.durable_guard()?.mark_step_rolled_back(sequence)
    }

    pub(crate) fn finish_rollback(self) -> Result<(), AppError> {
        self.into_durable_guard()?.finish_rollback()
    }

    pub(crate) fn commit(self) -> Result<(), AppError> {
        self.into_durable_guard()?.commit()
    }

    /// Commits the durable operation journal and releases the global operation
    /// lock while keeping the per-game lock active for post-reconcile
    /// metadata, cache, and archive finalization.
    pub(crate) fn commit_keeping_game_lock(self) -> Result<OwnedMutexGuard<()>, AppError> {
        let Self {
            _game_guard,
            operation_guard,
        } = self;
        match operation_guard {
            DiskMutationOperationGuard::Durable(guard) => {
                guard.commit()?;
                Ok(_game_guard)
            }
            DiskMutationOperationGuard::LockOnly { .. } | DiskMutationOperationGuard::Exempt(_) => {
                Err(AppError::Internal(
                    "Mutation lease has no durable operation plan".to_string(),
                ))
            }
        }
    }

    /// Releases a non-durable lock-only operation guard while retaining the
    /// per-game lock across post-reconcile metadata and archive cleanup.
    pub(crate) fn into_game_lock(self) -> Result<OwnedMutexGuard<()>, AppError> {
        let Self {
            _game_guard,
            operation_guard,
        } = self;
        match operation_guard {
            DiskMutationOperationGuard::LockOnly { .. } => Ok(_game_guard),
            DiskMutationOperationGuard::Durable(_) | DiskMutationOperationGuard::Exempt(_) => {
                Err(AppError::Internal(
                    "Mutation lease must commit or abort before releasing".to_string(),
                ))
            }
        }
    }

    pub(crate) fn fail(self, error: impl Into<String>) -> Result<(), AppError> {
        self.into_durable_guard()?.fail(error)
    }
}
