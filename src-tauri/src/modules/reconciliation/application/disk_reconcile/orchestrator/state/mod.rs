//! Per-game reconcile locks, activation cache, and runtime-effect state.

mod authority;
mod mutation_lease;

pub(crate) use authority::AuthorityCatchUp;
#[cfg(test)]
pub(super) use authority::MAX_SCOPED_DIRTY_ROOTS;
use authority::{authority_root_key, GameAuthorityState};
pub use mutation_lease::DiskMutationLease;
pub(crate) use mutation_lease::ToggleStorageProof;

use crate::shared::errors::AppError;
use crate::shared::sync::lock;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use tokio::sync::{Mutex, Notify, OwnedMutexGuard, Semaphore};

use crate::modules::reconciliation::application::disk_reconcile::types::{
    DiskReconcileResult, PendingRuntimeEffects,
};

#[derive(Debug, Default)]
struct GameSyncState {
    last_result: Option<DiskReconcileResult>,
    reconcile_revision: u64,
    pending_runtime_effects: PendingRuntimeEffects,
    runtime_effects_generation: u64,
    runtime_sync_generation: u64,
    queued_runtime_sync: Option<QueuedRuntimeSync>,
    runtime_sync_worker_running: bool,
}

#[derive(Debug)]
struct QueuedRuntimeSync {
    generation: u64,
    cause: String,
    publication_revision: Option<u64>,
    activation_authority: Option<ActivationAuthority>,
    reply: Option<tokio::sync::oneshot::Sender<RuntimeSyncReply>>,
}

#[derive(Debug)]
pub(crate) struct RuntimeSyncJob {
    pub(crate) generation: u64,
    pub(crate) cause: String,
    pub(crate) publication_revision: Option<u64>,
    pub(crate) activation_authority: Option<ActivationAuthority>,
    pub(crate) reply: Option<tokio::sync::oneshot::Sender<RuntimeSyncReply>>,
}

#[derive(Debug)]
pub(crate) enum RuntimeSyncReply {
    Completed(
        Result<
            crate::modules::system::api::app::post_apply::RuntimeSyncResult,
            crate::shared::errors::AppError,
        >,
    ),
    Superseded,
}

#[derive(Debug, Clone)]
pub(crate) struct ActivationAuthority {
    epoch: Arc<std::sync::Mutex<ActivationEpochState>>,
    generation: u64,
    game_id: String,
}

impl ActivationAuthority {
    pub(crate) fn with_current<T>(&self, commit: impl FnOnce() -> T) -> Option<T> {
        let epoch = lock(&self.epoch);
        (epoch.generation == self.generation && epoch.game_id.as_deref() == Some(&self.game_id))
            .then(commit)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RuntimeSyncEnqueue {
    pub(crate) generation: u64,
    pub(crate) start_worker: bool,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct StagedRuntimeEffects {
    pub(crate) pending: PendingRuntimeEffects,
    generation: u64,
}

impl PendingRuntimeEffects {
    fn merge(&mut self, other: Self) {
        self.collections_dirty |= other.collections_dirty;
        self.overlay_refresh |= other.overlay_refresh;
    }
}

pub struct DiskReconcileState {
    activation_lock: Mutex<()>,
    activation_intent: AtomicU64,
    activation: Arc<std::sync::Mutex<ActivationEpochState>>,
    locks: std::sync::Mutex<HashMap<String, Arc<Mutex<()>>>>,
    games: std::sync::Mutex<HashMap<String, GameSyncState>>,
    initial_recovery: std::sync::Mutex<HashMap<String, Arc<InitialRecoveryGate>>>,
    authority: std::sync::Mutex<HashMap<String, GameAuthorityState>>,
    projection_wakes: std::sync::Mutex<HashMap<String, Arc<Notify>>>,
    running_switch_projections: std::sync::Mutex<HashSet<String>>,
    runtime_enqueue_lock: std::sync::Mutex<()>,
    runtime_work_permits: Arc<Semaphore>,
}

impl Default for DiskReconcileState {
    fn default() -> Self {
        Self {
            activation_lock: Mutex::new(()),
            activation_intent: AtomicU64::new(0),
            activation: Arc::new(std::sync::Mutex::new(ActivationEpochState::default())),
            locks: std::sync::Mutex::new(HashMap::new()),
            games: std::sync::Mutex::new(HashMap::new()),
            initial_recovery: std::sync::Mutex::new(HashMap::new()),
            authority: std::sync::Mutex::new(HashMap::new()),
            projection_wakes: std::sync::Mutex::new(HashMap::new()),
            running_switch_projections: std::sync::Mutex::new(HashSet::new()),
            runtime_enqueue_lock: std::sync::Mutex::new(()),
            runtime_work_permits: Arc::new(Semaphore::new(2)),
        }
    }
}

#[derive(Debug, Default)]
struct ActivationEpochState {
    generation: u64,
    game_id: Option<String>,
}

pub(super) struct InitialRecoveryGate {
    state: std::sync::Mutex<InitialRecoveryState>,
    notify: Notify,
}

#[derive(Debug, Clone)]
pub(super) enum InitialRecoveryStatus {
    Unstarted,
    Pending,
    Finished(InitialRecoveryOutcome),
}

#[derive(Debug, Clone)]
pub(super) struct InitialRecoveryState {
    generation: u64,
    status: InitialRecoveryStatus,
    core_root_identity: Option<String>,
    binding: Option<InitialRecoveryBinding>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InitialRecoveryBinding {
    mods_root: PathBuf,
    runtime_config_path: PathBuf,
    binding: crate::modules::workspace::api::scanner::watcher::WatcherBinding,
}

impl InitialRecoveryBinding {
    fn capture(mods_root: &Path, runtime_config_path: &Path) -> Option<Self> {
        let binding = crate::modules::workspace::api::scanner::watcher::WatcherBinding::capture(
            mods_root,
            Some(runtime_config_path),
        );
        if !binding.has_full_coverage_identities() {
            return None;
        }
        Some(Self {
            mods_root: mods_root.to_path_buf(),
            runtime_config_path: runtime_config_path.to_path_buf(),
            binding,
        })
    }

    fn matches(&self, mods_root: &Path, runtime_config_path: &Path) -> bool {
        let current = crate::modules::workspace::api::scanner::watcher::WatcherBinding::capture(
            mods_root,
            Some(runtime_config_path),
        );
        self.binding.matches_coverage(&current)
    }

    fn still_current(&self) -> bool {
        self.matches(&self.mods_root, &self.runtime_config_path)
    }
}

impl Default for InitialRecoveryGate {
    fn default() -> Self {
        Self {
            state: std::sync::Mutex::new(InitialRecoveryState {
                generation: 0,
                status: InitialRecoveryStatus::Unstarted,
                core_root_identity: None,
                binding: None,
            }),
            notify: Notify::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub enum InitialRecoveryOutcome {
    Completed(Box<DiskReconcileResult>),
    Failed(String),
}

#[derive(Debug, Clone)]
pub enum InitialRecoveryClaim {
    Run { generation: u64 },
    Finished(InitialRecoveryOutcome),
}

#[derive(Debug, Clone)]
pub enum InitialRecoveryStart {
    Run { generation: u64 },
    Syncing { generation: u64 },
    Finished(InitialRecoveryOutcome),
}

/// A non-blocking view of a game's initial disk recovery. Readers use this to
/// render a last-valid workspace while the recovery owner continues to make
/// the disk-authoritative projection. It deliberately carries no result data:
/// callers must wait for the terminal reconcile result before mutating disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InitialRecoveryReadiness {
    Unstarted { generation: u64 },
    Syncing { generation: u64 },
    Ready { generation: u64 },
    Failed { generation: u64 },
}

impl DiskReconcileState {
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) fn projection_wakeup(&self, game_id: &str) -> Arc<Notify> {
        lock(&self.projection_wakes)
            .entry(game_id.to_string())
            .or_insert_with(|| Arc::new(Notify::new()))
            .clone()
    }

    pub async fn acquire_nested_mutation_lease(
        &self,
        game_id: &str,
        coordinator: &crate::modules::mutation::coordinator::MutationCoordinator,
    ) -> Result<DiskMutationLease, AppError> {
        let game_guard = self.lock_for_game(game_id).lock_owned().await;
        self.ensure_core_ready_for_mutation(game_id)?;
        let operation_guard = coordinator.acquire_nested_operation_lock().await?;
        self.ensure_core_ready_for_mutation(game_id)?;
        Ok(DiskMutationLease::from_reconcile_guard(
            game_guard,
            operation_guard,
        ))
    }

    pub async fn acquire_mutation_lease(
        &self,
        game_id: &str,
        operation_lock: &crate::platform::fs::operation_lock::OperationLock,
    ) -> Result<DiskMutationLease, AppError> {
        let game_guard = self.lock_for_game(game_id).lock_owned().await;
        let operation_guard =
            crate::modules::mutation::coordinator::MutationCoordinator::acquire_nested_operation_on(
                operation_lock,
            )
            .await?;
        Ok(DiskMutationLease::from_reconcile_guard(
            game_guard,
            operation_guard,
        ))
    }

    /// User-initiated writes must recheck readiness after acquiring the game
    /// lock. Recovery of a previously journaled write uses the ungated lease.
    pub async fn acquire_ready_mutation_lease(
        &self,
        game_id: &str,
        operation_lock: &crate::platform::fs::operation_lock::OperationLock,
    ) -> Result<DiskMutationLease, AppError> {
        let game_guard = self.lock_for_game(game_id).lock_owned().await;
        self.ensure_core_ready_for_mutation(game_id)?;
        let operation_guard =
            crate::modules::mutation::coordinator::MutationCoordinator::acquire_nested_operation_on(
                operation_lock,
            )
            .await?;
        self.ensure_core_ready_for_mutation(game_id)?;
        Ok(DiskMutationLease::from_reconcile_guard(
            game_guard,
            operation_guard,
        ))
    }

    pub(super) fn lock_for_game(&self, game_id: &str) -> Arc<Mutex<()>> {
        let mut locks = lock(&self.locks);
        locks
            .entry(game_id.to_string())
            .or_insert_with(|| Arc::new(Mutex::new(())))
            .clone()
    }

    pub(crate) fn try_game_guard(&self, game_id: &str) -> Option<OwnedMutexGuard<()>> {
        self.lock_for_game(game_id).try_lock_owned().ok()
    }

    pub(crate) fn stage_runtime_effects(
        &self,
        game_id: &str,
        requested: PendingRuntimeEffects,
    ) -> PendingRuntimeEffects {
        self.stage_runtime_effects_for_settlement(game_id, requested)
            .pending
    }

    pub(crate) fn stage_runtime_effects_for_settlement(
        &self,
        game_id: &str,
        requested: PendingRuntimeEffects,
    ) -> StagedRuntimeEffects {
        let mut games = lock(&self.games);
        let state = games.entry(game_id.to_string()).or_default();
        state.pending_runtime_effects.merge(requested);
        state.runtime_effects_generation += 1;
        StagedRuntimeEffects {
            pending: state.pending_runtime_effects,
            generation: state.runtime_effects_generation,
        }
    }

    pub(crate) fn acknowledge_runtime_effects(
        &self,
        game_id: &str,
        staged: StagedRuntimeEffects,
    ) -> PendingRuntimeEffects {
        let mut games = lock(&self.games);
        let Some(state) = games.get_mut(game_id) else {
            return PendingRuntimeEffects::default();
        };
        if state.runtime_effects_generation == staged.generation {
            state.pending_runtime_effects = PendingRuntimeEffects::default();
        }
        state.pending_runtime_effects
    }

    #[cfg(test)]
    pub(crate) fn enqueue_runtime_sync(
        &self,
        game_id: &str,
        cause: impl Into<String>,
        publication_revision: Option<u64>,
        activation_authority: Option<ActivationAuthority>,
    ) -> RuntimeSyncEnqueue {
        self.enqueue_runtime_sync_with_reply(
            game_id,
            cause,
            publication_revision,
            activation_authority,
            None,
        )
    }

    pub(crate) fn enqueue_runtime_sync_with_reply(
        &self,
        game_id: &str,
        cause: impl Into<String>,
        publication_revision: Option<u64>,
        activation_authority: Option<ActivationAuthority>,
        reply: Option<tokio::sync::oneshot::Sender<RuntimeSyncReply>>,
    ) -> RuntimeSyncEnqueue {
        let mut games = lock(&self.games);
        let state = games.entry(game_id.to_string()).or_default();
        state.runtime_sync_generation = state.runtime_sync_generation.saturating_add(1);
        let generation = state.runtime_sync_generation;
        if let Some(previous) = state.queued_runtime_sync.take() {
            if let Some(reply) = previous.reply {
                let _ = reply.send(RuntimeSyncReply::Superseded);
            }
        }
        state.queued_runtime_sync = Some(QueuedRuntimeSync {
            generation,
            cause: cause.into(),
            publication_revision,
            activation_authority,
            reply,
        });
        let start_worker = !state.runtime_sync_worker_running;
        state.runtime_sync_worker_running = true;
        RuntimeSyncEnqueue {
            generation,
            start_worker,
        }
    }

    pub(crate) fn claim_latest_runtime_sync(&self, game_id: &str) -> Option<RuntimeSyncJob> {
        let mut games = lock(&self.games);
        let state = games.get_mut(game_id)?;
        state
            .queued_runtime_sync
            .take()
            .map(|queued| RuntimeSyncJob {
                generation: queued.generation,
                cause: queued.cause,
                publication_revision: queued.publication_revision,
                activation_authority: queued.activation_authority,
                reply: queued.reply,
            })
    }

    pub(crate) fn runtime_sync_is_current(&self, game_id: &str, generation: u64) -> bool {
        lock(&self.games)
            .get(game_id)
            .is_some_and(|state| state.runtime_sync_generation == generation)
    }

    /// Returns true only when this generation is still authoritative and the
    /// worker may stop. A newer queued request keeps the same worker alive.
    pub(crate) fn finish_runtime_sync(&self, game_id: &str, generation: u64) -> bool {
        let mut games = lock(&self.games);
        let Some(state) = games.get_mut(game_id) else {
            return true;
        };
        if state.runtime_sync_generation == generation && state.queued_runtime_sync.is_none() {
            state.runtime_sync_worker_running = false;
            true
        } else {
            false
        }
    }

    /// The per-game reconcile mutex, for a flow that must run
    /// `reconcile_disk_projection` inline without interleaving with a public
    /// reconcile for the same game.
    pub fn game_lock(&self, game_id: &str) -> Arc<Mutex<()>> {
        self.lock_for_game(game_id)
    }

    /// Serializes active-game selection through recovery and any rollback.
    /// Without this lease, a late failed activation could restore an older
    /// selection over a newer successful activation.
    pub async fn activation_guard(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.activation_lock.lock().await
    }

    pub(crate) fn try_activation_guard(&self) -> Option<tokio::sync::MutexGuard<'_, ()>> {
        self.activation_lock.try_lock().ok()
    }

    pub fn reserve_activation_intent(&self) -> u64 {
        self.activation_intent.fetch_add(1, Ordering::AcqRel) + 1
    }

    pub fn activation_intent_is_current(&self, intent: u64) -> bool {
        self.activation_intent.load(Ordering::Acquire) == intent
    }

    pub fn begin_activation(&self, game_id: Option<String>) -> u64 {
        let mut activation = lock(&self.activation);
        activation.generation = activation.generation.saturating_add(1);
        activation.game_id = game_id;
        activation.generation
    }

    pub fn activation_is_current(&self, game_id: Option<&str>, generation: u64) -> bool {
        let activation = lock(&self.activation);
        activation.generation == generation && activation.game_id.as_deref() == game_id
    }

    pub(crate) fn activation_authority_for(&self, game_id: &str) -> Option<ActivationAuthority> {
        let activation = lock(&self.activation);
        (activation.game_id.as_deref() == Some(game_id)).then(|| ActivationAuthority {
            epoch: Arc::clone(&self.activation),
            generation: activation.generation,
            game_id: game_id.to_string(),
        })
    }

    pub(crate) fn activation_authority_for_generation(
        &self,
        game_id: &str,
        generation: u64,
    ) -> Option<ActivationAuthority> {
        let activation = lock(&self.activation);
        (activation.game_id.as_deref() == Some(game_id) && activation.generation == generation)
            .then(|| ActivationAuthority {
                epoch: Arc::clone(&self.activation),
                generation,
                game_id: game_id.to_string(),
            })
    }

    pub(crate) fn try_claim_switch_projection(&self, game_id: &str) -> bool {
        lock(&self.running_switch_projections).insert(game_id.to_string())
    }

    pub(crate) fn release_switch_projection(&self, game_id: &str) {
        lock(&self.running_switch_projections).remove(game_id);
    }

    pub(crate) fn finish_switch_projection_if<F>(&self, game_id: &str, can_finish: F) -> bool
    where
        F: FnOnce() -> bool,
    {
        let mut running = lock(&self.running_switch_projections);
        if can_finish() {
            running.remove(game_id);
            true
        } else {
            false
        }
    }

    pub(crate) fn runtime_enqueue_guard(&self) -> std::sync::MutexGuard<'_, ()> {
        lock(&self.runtime_enqueue_lock)
    }

    pub(crate) fn runtime_work_permits(&self) -> Arc<Semaphore> {
        Arc::clone(&self.runtime_work_permits)
    }
}

mod recovery_gate;

#[cfg(test)]
mod tests;
