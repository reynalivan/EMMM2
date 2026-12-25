use super::{
    authority_root_key, DiskReconcileResult, DiskReconcileState, GameAuthorityState,
    InitialRecoveryBinding, InitialRecoveryClaim, InitialRecoveryGate, InitialRecoveryOutcome,
    InitialRecoveryReadiness, InitialRecoveryStart, InitialRecoveryStatus,
};
use crate::shared::errors::AppError;
use crate::shared::sync::lock;
use std::path::Path;
use std::sync::Arc;

impl DiskReconcileState {
    pub(super) fn initial_recovery_gate(&self, game_id: &str) -> Arc<InitialRecoveryGate> {
        let mut gates = lock(&self.initial_recovery);
        gates
            .entry(game_id.to_string())
            .or_insert_with(|| Arc::new(InitialRecoveryGate::default()))
            .clone()
    }

    pub fn initial_recovery_readiness(&self, game_id: &str) -> InitialRecoveryReadiness {
        let gate = self.initial_recovery_gate(game_id);
        let (generation, core_applied) = {
            let state = lock(&gate.state);
            match &state.status {
                InitialRecoveryStatus::Unstarted => {
                    return InitialRecoveryReadiness::Unstarted {
                        generation: state.generation,
                    };
                }
                InitialRecoveryStatus::Pending => {
                    return InitialRecoveryReadiness::Syncing {
                        generation: state.generation,
                    };
                }
                InitialRecoveryStatus::Finished(InitialRecoveryOutcome::Failed(_)) => {
                    return InitialRecoveryReadiness::Failed {
                        generation: state.generation,
                    };
                }
                InitialRecoveryStatus::Finished(InitialRecoveryOutcome::Completed(result)) => {
                    (state.generation, result.status.applied())
                }
            }
        };
        if core_applied {
            InitialRecoveryReadiness::Ready { generation }
        } else {
            InitialRecoveryReadiness::Failed { generation }
        }
    }

    pub fn ensure_core_ready_for_mutation(&self, game_id: &str) -> Result<(), AppError> {
        match self.initial_recovery_readiness(game_id) {
            InitialRecoveryReadiness::Ready { .. } => {
                let revision = lock(&self.games)
                    .get(game_id)
                    .and_then(|game| game.last_result.as_ref())
                    .map(|result| result.reconcile_revision);
                let clean = lock(&self.authority).get(game_id).is_some_and(|state| {
                    state.trusted
                        && state.coverage_is_valid()
                        && !state.dropped_events
                        && state.dirty_roots.is_empty()
                        && Some(state.reconcile_revision) == revision
                });
                if clean {
                    Ok(())
                } else {
                    Err(AppError::Io("Disk watcher authority needs repair before this operation; core indexing is already complete".to_string()))
                }
            }
            InitialRecoveryReadiness::Unstarted { .. }
            | InitialRecoveryReadiness::Syncing { .. }
            | InitialRecoveryReadiness::Failed { .. } => Err(AppError::Io(
                "Game indexing is not ready. Wait for indexing or retry it before modifying mods."
                    .to_string(),
            )),
        }
    }

    /// A preflight may repair dirty watcher authority, but it must not run
    /// before the first core disk observation has completed successfully.
    pub fn ensure_core_recovery_allows_preflight(&self, game_id: &str) -> Result<(), AppError> {
        let gate = self.initial_recovery_gate(game_id);
        let completed_revision = match &lock(&gate.state).status {
            InitialRecoveryStatus::Finished(InitialRecoveryOutcome::Completed(result))
                if result.status.applied() =>
            {
                Some(result.reconcile_revision)
            }
            _ => None,
        };
        let current_result_exists = lock(&self.games)
            .get(game_id)
            .and_then(|game| game.last_result.as_ref())
            .is_some_and(|result| {
                completed_revision.is_some_and(|revision| result.reconcile_revision >= revision)
            });
        if completed_revision.is_some() && current_result_exists {
            Ok(())
        } else {
            Err(AppError::Io(
                "Game indexing is not ready. Wait for indexing or retry it before modifying mods."
                    .to_string(),
            ))
        }
    }

    pub(crate) fn reject_untrusted_reconcile(&self, game_id: &str, reconcile_revision: u64) {
        let gate = self.initial_recovery_gate(game_id);
        let mut recovery = lock(&gate.state);
        if matches!(
            &recovery.status,
            InitialRecoveryStatus::Finished(InitialRecoveryOutcome::Completed(result))
                if result.reconcile_revision == reconcile_revision
        ) {
            recovery.status = InitialRecoveryStatus::Finished(InitialRecoveryOutcome::Failed(
                "Disk changed before indexing could be validated".to_string(),
            ));
            gate.notify.notify_waiters();
        }
    }

    /// Starts recovery exactly once without making a read caller wait for it.
    /// The caller owning `Run` must finish the same generation.
    pub fn start_initial_recovery(&self, game_id: &str) -> InitialRecoveryStart {
        let gate = self.initial_recovery_gate(game_id);
        let mut state = lock(&gate.state);
        match &state.status {
            InitialRecoveryStatus::Unstarted => {
                state.generation += 1;
                state.status = InitialRecoveryStatus::Pending;
                InitialRecoveryStart::Run {
                    generation: state.generation,
                }
            }
            InitialRecoveryStatus::Pending => InitialRecoveryStart::Syncing {
                generation: state.generation,
            },
            InitialRecoveryStatus::Finished(outcome) => {
                InitialRecoveryStart::Finished(outcome.clone())
            }
        }
    }

    pub fn mark_initial_recovery_pending(&self, game_id: &str) -> u64 {
        self.mark_initial_recovery_pending_with_binding(game_id, None)
    }

    pub(crate) fn mark_initial_recovery_pending_for_root(
        &self,
        game_id: &str,
        mods_root: &Path,
        runtime_config_path: &Path,
    ) -> u64 {
        self.mark_initial_recovery_pending_with_binding(
            game_id,
            InitialRecoveryBinding::capture(mods_root, runtime_config_path),
        )
    }

    fn mark_initial_recovery_pending_with_binding(
        &self,
        game_id: &str,
        binding: Option<InitialRecoveryBinding>,
    ) -> u64 {
        let gate = self.initial_recovery_gate(game_id);
        let generation = {
            let mut state = lock(&gate.state);
            state.generation += 1;
            state.status = InitialRecoveryStatus::Pending;
            state.binding = binding;
            state.generation
        };
        gate.notify.notify_waiters();
        generation
    }

    pub fn reset_initial_recovery(&self, game_id: &str) {
        let gate = self.initial_recovery_gate(game_id);
        let gate = {
            let mut state = lock(&gate.state);
            state.generation += 1;
            state.status = InitialRecoveryStatus::Unstarted;
            state.core_root_identity = None;
            state.binding = None;
            Arc::clone(&gate)
        };
        gate.notify.notify_waiters();
    }

    pub fn finish_initial_recovery(
        &self,
        game_id: &str,
        generation: u64,
        outcome: InitialRecoveryOutcome,
    ) -> bool {
        let core_root_identity = lock(&self.authority)
            .get(game_id)
            .filter(|authority| {
                authority.trusted && authority.coverage_is_valid() && !authority.dropped_events
            })
            .and_then(|authority| authority.root_identity.clone());
        let gate = lock(&self.initial_recovery).get(game_id).cloned();
        if let Some(gate) = gate {
            let (accepted, finished) = {
                let mut state = lock(&gate.state);
                if state.generation != generation
                    || !matches!(state.status, InitialRecoveryStatus::Pending)
                {
                    (false, false)
                } else if state
                    .binding
                    .as_ref()
                    .is_some_and(|binding| !binding.still_current())
                {
                    state.status = InitialRecoveryStatus::Finished(InitialRecoveryOutcome::Failed(
                        "Recovery root or runtime coverage changed; retry indexing".into(),
                    ));
                    state.core_root_identity = None;
                    (false, true)
                } else {
                    state.status = InitialRecoveryStatus::Finished(outcome);
                    state.core_root_identity = core_root_identity;
                    (true, true)
                }
            };
            if finished {
                gate.notify.notify_waiters();
            }
            accepted
        } else {
            false
        }
    }

    pub(crate) fn initial_recovery_generation_is_pending(
        &self,
        game_id: &str,
        generation: u64,
    ) -> bool {
        let gate = self.initial_recovery_gate(game_id);
        let recovery = lock(&gate.state);
        recovery.generation == generation
            && matches!(recovery.status, InitialRecoveryStatus::Pending)
            && recovery
                .binding
                .as_ref()
                .is_none_or(InitialRecoveryBinding::still_current)
    }

    pub(crate) fn joinable_initial_recovery_binding(
        &self,
        game_id: &str,
        mods_root: &Path,
        runtime_config_path: &Path,
    ) -> Option<(u64, InitialRecoveryBinding)> {
        let root_identity = crate::platform::fs::file_utils::filesystem_identity(mods_root);
        let (cache_valid, live_coverage) = {
            let authority = lock(&self.authority);
            let observed = authority.get(game_id);
            (
                observed.is_none_or(GameAuthorityState::identity_cache_is_valid),
                observed.is_some_and(|state| {
                    state.watcher_session > 0
                        && state.coverage_is_valid()
                        && state.root_key == authority_root_key(mods_root)
                        && root_identity.is_some()
                        && state.root_identity == root_identity
                }),
            )
        };
        if !cache_valid {
            return None;
        }
        let gate = self.initial_recovery_gate(game_id);
        let recovery = lock(&gate.state);
        let joinable = matches!(recovery.status, InitialRecoveryStatus::Pending)
            || matches!(&recovery.status, InitialRecoveryStatus::Finished(InitialRecoveryOutcome::Completed(result)) if result.status.applied() && live_coverage);
        if !joinable {
            return None;
        }
        let binding = recovery.binding.as_ref()?.clone();
        binding
            .matches(mods_root, runtime_config_path)
            .then_some((recovery.generation, binding))
    }

    pub(crate) fn initial_recovery_owner_matches_configuration(
        &self,
        game_id: &str,
        generation: u64,
        mods_root: &Path,
        runtime_config_path: &Path,
    ) -> bool {
        let gate = self.initial_recovery_gate(game_id);
        let recovery = lock(&gate.state);
        recovery.generation == generation
            && matches!(recovery.status, InitialRecoveryStatus::Pending)
            && recovery
                .binding
                .as_ref()
                .is_none_or(|binding| binding.matches(mods_root, runtime_config_path))
    }

    pub(crate) fn initial_recovery_generation_is_current(
        &self,
        game_id: &str,
        generation: u64,
    ) -> bool {
        let gate = self.initial_recovery_gate(game_id);
        let recovery = lock(&gate.state);
        recovery.generation == generation
            && recovery
                .binding
                .as_ref()
                .is_none_or(InitialRecoveryBinding::still_current)
    }

    pub(crate) fn initial_recovery_binding_is_current(
        &self,
        game_id: &str,
        generation: u64,
        binding: &InitialRecoveryBinding,
        mods_root: &Path,
        runtime_config_path: &Path,
    ) -> bool {
        let gate = self.initial_recovery_gate(game_id);
        let recovery = lock(&gate.state);
        recovery.generation == generation
            && recovery.binding.as_ref() == Some(binding)
            && binding.matches(mods_root, runtime_config_path)
    }

    pub(crate) fn with_initial_recovery_owner<T>(
        &self,
        game_id: &str,
        generation: u64,
        mods_root: &Path,
        runtime_config_path: &Path,
        publish: impl FnOnce() -> T,
    ) -> Option<T> {
        let gate = self.initial_recovery_gate(game_id);
        let recovery = lock(&gate.state);
        if recovery.generation != generation
            || !matches!(
                recovery.status,
                InitialRecoveryStatus::Finished(InitialRecoveryOutcome::Completed(_))
            )
            || recovery
                .binding
                .as_ref()
                .is_some_and(|binding| !binding.matches(mods_root, runtime_config_path))
        {
            return None;
        }
        Some(publish())
    }

    pub(crate) async fn wait_initial_recovery_generation(
        &self,
        game_id: &str,
        generation: u64,
        binding: &InitialRecoveryBinding,
    ) -> Option<InitialRecoveryOutcome> {
        let gate = self.initial_recovery_gate(game_id);
        loop {
            let notified = gate.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            {
                let recovery = lock(&gate.state);
                if recovery.generation != generation
                    || recovery.binding.as_ref() != Some(binding)
                    || !binding.still_current()
                {
                    return None;
                }
                match &recovery.status {
                    InitialRecoveryStatus::Finished(outcome) => return Some(outcome.clone()),
                    InitialRecoveryStatus::Unstarted => return None,
                    InitialRecoveryStatus::Pending => {}
                }
            }
            tokio::select! {
                () = &mut notified => {}
                () = tokio::time::sleep(std::time::Duration::from_millis(250)) => {}
            }
        }
    }

    pub(crate) fn complete_verified_onboarding_recovery(
        &self,
        game_id: &str,
        generation: u64,
        result: &DiskReconcileResult,
    ) -> bool {
        if result.game_id != game_id || !result.status.applied() {
            return false;
        }
        let games = lock(&self.games);
        if games
            .get(game_id)
            .and_then(|game| game.last_result.as_ref())
            .is_none_or(|latest| {
                latest.reconcile_revision != result.reconcile_revision || !latest.status.applied()
            })
        {
            return false;
        }
        let authority = lock(&self.authority);
        if authority.get(game_id).is_none_or(|state| {
            !state.trusted
                || !state.coverage_is_valid()
                || state.dropped_events
                || !state.dirty_roots.is_empty()
                || state.reconcile_revision != result.reconcile_revision
        }) {
            return false;
        }
        let gate = self.initial_recovery_gate(game_id);
        let mut recovery = lock(&gate.state);
        if recovery.generation != generation {
            return false;
        }
        if recovery
            .binding
            .as_ref()
            .is_some_and(|binding| !binding.still_current())
        {
            return false;
        }
        if matches!(
            &recovery.status,
            InitialRecoveryStatus::Finished(InitialRecoveryOutcome::Completed(current))
                if current.reconcile_revision == result.reconcile_revision
        ) {
            return true;
        }
        if !matches!(recovery.status, InitialRecoveryStatus::Pending) {
            return false;
        }
        recovery.status = InitialRecoveryStatus::Finished(InitialRecoveryOutcome::Completed(
            Box::new(result.clone()),
        ));
        recovery.core_root_identity = authority
            .get(game_id)
            .and_then(|state| state.root_identity.clone());
        drop(recovery);
        gate.notify.notify_waiters();
        true
    }

    pub async fn claim_initial_recovery(&self, game_id: &str) -> InitialRecoveryClaim {
        loop {
            let gate = self.initial_recovery_gate(game_id);
            let notified = gate.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            match self.start_initial_recovery(game_id) {
                InitialRecoveryStart::Run { generation } => {
                    return InitialRecoveryClaim::Run { generation };
                }
                InitialRecoveryStart::Finished(outcome) => {
                    return InitialRecoveryClaim::Finished(outcome);
                }
                InitialRecoveryStart::Syncing { .. } => {}
            }
            notified.await;
        }
    }

    pub(crate) fn record_result(&self, game_id: &str, result: &mut DiskReconcileResult) {
        {
            let mut games = lock(&self.games);
            let state = games.entry(game_id.to_string()).or_default();
            state.reconcile_revision = state.reconcile_revision.saturating_add(1);
            result.reconcile_revision = state.reconcile_revision;
            state.last_result = Some(result.clone());
        }

        // The first applied core index remains the preflight entitlement even
        // if a later watcher pass cannot read the source. Latest disk truth and
        // watcher authority are checked separately for mutation readiness.
        if let Some(gate) = lock(&self.initial_recovery).get(game_id).cloned() {
            let updated = {
                let mut recovery = lock(&gate.state);
                let can_upgrade_core = match &recovery.status {
                    InitialRecoveryStatus::Finished(InitialRecoveryOutcome::Failed(_)) => true,
                    InitialRecoveryStatus::Finished(InitialRecoveryOutcome::Completed(
                        previous,
                    )) => !previous.status.applied(),
                    _ => false,
                };
                if result.status.applied() && can_upgrade_core {
                    recovery.status = InitialRecoveryStatus::Finished(
                        InitialRecoveryOutcome::Completed(Box::new(result.clone())),
                    );
                    true
                } else {
                    false
                }
            };
            if updated {
                gate.notify.notify_waiters();
            }
        }
    }
}
