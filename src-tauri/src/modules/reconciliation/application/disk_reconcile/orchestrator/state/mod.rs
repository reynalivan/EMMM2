//! Per-game reconcile locks, activation cache, and runtime-effect state.

mod mutation_lease;

pub use mutation_lease::DiskMutationLease;
pub(crate) use mutation_lease::ToggleStorageProof;

use crate::shared::errors::AppError;
use crate::shared::path_key::physical_namespace_path;
use crate::shared::sync::lock;
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};

use tokio::sync::{Mutex, Notify, OwnedMutexGuard};

use crate::modules::reconciliation::application::disk_reconcile::types::{
    DiskReconcileResult, DiskReconcileScanScope, PendingRuntimeEffects,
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

    pub(crate) fn current_for(game_id: &str) -> Option<Self> {
        let epoch = lock(&ACTIVATION_EPOCH);
        (epoch.game_id.as_deref() == Some(game_id)).then(|| Self {
            epoch: Arc::clone(&ACTIVATION_EPOCH),
            generation: epoch.generation,
            game_id: game_id.to_string(),
        })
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

#[derive(Default)]
pub struct DiskReconcileState {
    activation_lock: Mutex<()>,
    activation_intent: AtomicU64,
    activation: std::sync::Mutex<ActivationCoordinatorState>,
    locks: std::sync::Mutex<HashMap<String, Arc<Mutex<()>>>>,
    games: std::sync::Mutex<HashMap<String, GameSyncState>>,
    initial_recovery: std::sync::Mutex<HashMap<String, Arc<InitialRecoveryGate>>>,
    authority: std::sync::Mutex<HashMap<String, GameAuthorityState>>,
    projection_wakes: std::sync::Mutex<HashMap<String, Arc<Notify>>>,
}

#[derive(Debug, Default)]
struct ActivationCoordinatorState {
    generation: u64,
    game_id: Option<String>,
}

#[derive(Debug, Default)]
struct ActivationEpochState {
    generation: u64,
    game_id: Option<String>,
}

static ACTIVATION_EPOCH: LazyLock<Arc<std::sync::Mutex<ActivationEpochState>>> =
    LazyLock::new(|| Arc::new(std::sync::Mutex::new(ActivationEpochState::default())));

#[cfg(test)]
static ACTIVATION_EPOCH_TEST_LOCK: LazyLock<Arc<tokio::sync::Mutex<()>>> =
    LazyLock::new(|| Arc::new(tokio::sync::Mutex::new(())));

#[cfg(test)]
pub(crate) fn activation_epoch_test_guard() -> tokio::sync::OwnedMutexGuard<()> {
    Arc::clone(&ACTIVATION_EPOCH_TEST_LOCK).blocking_lock_owned()
}

#[cfg(test)]
pub(crate) async fn activation_epoch_test_guard_async() -> tokio::sync::OwnedMutexGuard<()> {
    Arc::clone(&ACTIVATION_EPOCH_TEST_LOCK).lock_owned().await
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AuthorityCatchUp {
    Clean {
        reconcile_revision: u64,
        observed_generation: u64,
    },
    Scoped {
        changed_paths: Vec<String>,
        observed_generation: u64,
    },
    Full {
        observed_generation: u64,
    },
}

#[derive(Debug, Default)]
struct GameAuthorityState {
    root_key: String,
    root_identity: Option<String>,
    watcher_session: u64,
    event_generation: u64,
    reconcile_revision: u64,
    dirty_roots: BTreeSet<PathBuf>,
    dropped_events: bool,
    trusted: bool,
    identity_cache_validity: Option<Arc<AtomicBool>>,
    coverage_ended: bool,
}

impl GameAuthorityState {
    fn coverage_is_valid(&self) -> bool {
        !self.coverage_ended && self.identity_cache_is_valid()
    }

    fn identity_cache_is_valid(&self) -> bool {
        self.identity_cache_validity
            .as_ref()
            .is_none_or(|validity| validity.load(Ordering::Acquire))
    }
}

pub(super) const MAX_SCOPED_DIRTY_ROOTS: usize = 512;

#[derive(Debug, Clone)]
pub(crate) struct TrustedAuthorityEvidence {
    game_id: String,
    mods_root: PathBuf,
    root_key: String,
    root_identity: String,
    watcher_session: u64,
    observed_generation: u64,
}

fn authority_root_key(root: &Path) -> String {
    crate::shared::path_key::canonical_path_key_for_path(root)
}

fn affected_top_root(mods_root: &Path, changed_path: &Path) -> Option<PathBuf> {
    let mods_root = physical_namespace_path(mods_root).ok()?;
    let changed_path = physical_namespace_path(changed_path).ok()?;
    let relative = changed_path.strip_prefix(&mods_root).ok()?;
    let first = relative.components().next()?;
    let name = first.as_os_str().to_string_lossy();
    if name.is_empty() || name.starts_with('.') {
        return None;
    }
    Some(mods_root.join(first.as_os_str()))
}

struct InitialRecoveryGate {
    state: std::sync::Mutex<InitialRecoveryState>,
    notify: Notify,
}

#[derive(Debug, Clone)]
enum InitialRecoveryStatus {
    Unstarted,
    Pending,
    Finished(InitialRecoveryOutcome),
}

#[derive(Debug, Clone)]
struct InitialRecoveryState {
    generation: u64,
    status: InitialRecoveryStatus,
    core_root_identity: Option<String>,
    binding: Option<InitialRecoveryBinding>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InitialRecoveryBinding {
    mods_root: PathBuf,
    runtime_config_path: PathBuf,
    root_key: String,
    runtime_config_key: String,
    root_identity: String,
    runtime_parent_identity: String,
}

impl InitialRecoveryBinding {
    fn capture(mods_root: &Path, runtime_config_path: &Path) -> Option<Self> {
        Some(Self {
            mods_root: mods_root.to_path_buf(),
            runtime_config_path: runtime_config_path.to_path_buf(),
            root_key: crate::shared::path_key::exact_location_key_for_path(mods_root),
            runtime_config_key: crate::shared::path_key::exact_location_key_for_path(
                runtime_config_path,
            ),
            root_identity: crate::platform::fs::file_utils::filesystem_identity(mods_root)?,
            runtime_parent_identity: crate::platform::fs::file_utils::filesystem_identity(
                runtime_config_path.parent()?,
            )?,
        })
    }

    fn matches(&self, mods_root: &Path, runtime_config_path: &Path) -> bool {
        Self::capture(mods_root, runtime_config_path).is_some_and(|current| {
            self.root_key == current.root_key
                && self.runtime_config_key == current.runtime_config_key
                && self.root_identity == current.root_identity
                && self.runtime_parent_identity == current.runtime_parent_identity
        })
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
        let generation = {
            let mut epoch = lock(&ACTIVATION_EPOCH);
            epoch.generation = epoch.generation.saturating_add(1);
            epoch.game_id = game_id.clone();
            epoch.generation
        };
        let mut activation = lock(&self.activation);
        activation.generation = generation;
        activation.game_id = game_id;
        generation
    }

    pub fn activation_is_current(&self, game_id: Option<&str>, generation: u64) -> bool {
        let activation = lock(&self.activation);
        activation.generation == generation && activation.game_id.as_deref() == game_id
    }

    pub(crate) fn activation_authority_for(&self, game_id: &str) -> Option<ActivationAuthority> {
        let generation = {
            let activation = lock(&self.activation);
            (activation.game_id.as_deref() == Some(game_id)).then_some(activation.generation)?
        };
        self.activation_authority_for_generation(game_id, generation)
    }

    pub(crate) fn activation_authority_for_generation(
        &self,
        game_id: &str,
        generation: u64,
    ) -> Option<ActivationAuthority> {
        {
            let activation = lock(&self.activation);
            if activation.game_id.as_deref() != Some(game_id) || activation.generation != generation
            {
                return None;
            }
        }
        let authority = ActivationAuthority::current_for(game_id)?;
        (authority.generation == generation).then_some(authority)
    }

    /// Trusted internal mutations may use regional validation only while the
    /// watcher-backed authority for this exact root is complete and clean.
    /// Any gap, unknown identity, or pending external change falls back to the
    /// conservative collector before disk is mutated.
    pub(crate) fn trusted_regional_mutation_allowed(
        &self,
        game_id: &str,
        mods_root: &Path,
    ) -> bool {
        let root_identity = crate::modules::reconciliation::application::disk_reconcile::disk_snapshot::filesystem_identity(mods_root);
        let authority = lock(&self.authority);
        authority.get(game_id).is_some_and(|state| {
            state.root_key == authority_root_key(mods_root)
                && root_identity.is_some()
                && state.root_identity == root_identity
                && state.trusted
                && state.coverage_is_valid()
                && !state.dropped_events
                && state.dirty_roots.is_empty()
        })
    }

    pub(crate) fn toggle_scope_is_ready(
        &self,
        game_id: &str,
        mods_root: &Path,
        paths: &[String],
    ) -> bool {
        self.toggle_scope_is_ready_for_session(game_id, mods_root, paths, None)
    }

    pub(crate) fn capture_toggle_storage_proof(
        &self,
        game_id: &str,
        mods_root: &Path,
        paths: &[PathBuf],
        watcher: &crate::modules::workspace::api::scanner::watcher::WatcherState,
    ) -> Result<Option<ToggleStorageProof>, AppError> {
        let Some(session) = watcher.current_session_for_root(mods_root) else {
            return Ok(None);
        };
        if paths.is_empty()
            || !self.toggle_storage_coverage_is_ready(game_id, mods_root, session.generation())
            || watcher.suppressor.has_unrepaired_drops()
            || watcher.suppressor.pending_repair(&session).is_some()
        {
            return Ok(None);
        }
        Ok(Some(ToggleStorageProof {
            session,
            namespace: Arc::new(
                crate::platform::fs::file_utils::FilesystemNamespaceProof::capture(
                    mods_root, paths,
                )?,
            ),
        }))
    }

    pub(crate) fn validate_toggle_storage_proof(
        &self,
        game_id: &str,
        mods_root: &Path,
        paths: &[String],
        proof: &ToggleStorageProof,
        watcher: &crate::modules::workspace::api::scanner::watcher::WatcherState,
    ) -> Result<(), AppError> {
        if paths.is_empty()
            || watcher.current_session_for_root(mods_root).as_ref() != Some(&proof.session)
            || !self.toggle_storage_coverage_is_ready(
                game_id,
                mods_root,
                proof.session.generation(),
            )
            || watcher.suppressor.has_unrepaired_drops()
            || watcher.suppressor.pending_repair(&proof.session).is_some()
        {
            #[cfg(debug_assertions)]
            {
                let identity = crate::platform::fs::file_utils::filesystem_identity(mods_root);
                let (trusted, dropped, root_matches) = lock(&self.authority)
                    .get(game_id)
                    .map(|state| {
                        (
                            state.trusted,
                            state.dropped_events,
                            state.root_identity == identity,
                        )
                    })
                    .unwrap_or((false, false, false));
                log::info!("toggle storage proof rejected game_id={} session={} current_session_matches={} indexed_root={} suppressor_repair={} authority_trusted={} authority_dropped={} root_matches={}",
                    game_id, proof.session.generation(), watcher.current_session_for_root(mods_root).as_ref() == Some(&proof.session),
                    self.ensure_indexed_root(game_id, mods_root).is_ok(), watcher.suppressor.has_unrepaired_drops(),
                    trusted, dropped, root_matches);
            }
            return Err(AppError::Io(
                "Toggle watcher coverage changed; repair indexing before retrying".into(),
            ));
        }
        proof
            .namespace
            .validate_paths(&paths.iter().map(PathBuf::from).collect::<Vec<_>>())
    }

    fn toggle_storage_coverage_is_ready(
        &self,
        game_id: &str,
        mods_root: &Path,
        watcher_session: u64,
    ) -> bool {
        if self.ensure_indexed_root(game_id, mods_root).is_err() {
            return false;
        }
        let current_identity = crate::platform::fs::file_utils::filesystem_identity(mods_root);
        lock(&self.authority).get(game_id).is_some_and(|state| {
            state.root_key == authority_root_key(mods_root)
                && state.watcher_session == watcher_session
                && state.root_identity.is_some()
                && state.root_identity == current_identity
                && state.trusted
                && state.coverage_is_valid()
                && !state.dropped_events
        })
    }

    pub(crate) fn trusted_toggle_session_is_ready(
        &self,
        game_id: &str,
        mods_root: &Path,
        paths: &[String],
        watcher_session: u64,
    ) -> bool {
        self.toggle_scope_is_ready_for_session(game_id, mods_root, paths, Some(watcher_session))
    }

    fn toggle_scope_is_ready_for_session(
        &self,
        game_id: &str,
        mods_root: &Path,
        paths: &[String],
        watcher_session: Option<u64>,
    ) -> bool {
        if self.ensure_indexed_root(game_id, mods_root).is_err() || paths.is_empty() {
            return false;
        }
        let Ok(paths) = paths
            .iter()
            .map(|path| physical_namespace_path(Path::new(path)))
            .collect::<std::io::Result<Vec<_>>>()
        else {
            return false;
        };
        let identity = crate::platform::fs::file_utils::filesystem_identity(mods_root);
        lock(&self.authority).get(game_id).is_some_and(|state| {
            state.root_key == authority_root_key(mods_root)
                && watcher_session.is_none_or(|session| state.watcher_session == session)
                && identity.is_some()
                && state.root_identity == identity
                && state.trusted
                && state.coverage_is_valid()
                && !state.dropped_events
                && !state.dirty_roots.iter().any(|dirty| {
                    paths
                        .iter()
                        .any(|path| path.starts_with(dirty) || dirty.starts_with(path))
                })
        })
    }

    pub(crate) fn ensure_indexed_root(
        &self,
        game_id: &str,
        mods_root: &Path,
    ) -> Result<(), AppError> {
        self.ensure_core_recovery_allows_preflight(game_id)?;
        let current = crate::platform::fs::file_utils::filesystem_identity(mods_root);
        let gate = self.initial_recovery_gate(game_id);
        let proof = lock(&gate.state).core_root_identity.clone();
        if current.is_some() && proof == current {
            Ok(())
        } else {
            Err(AppError::Io("Mods root identity changed or core proof is unavailable; index this game before modifying mods".to_string()))
        }
    }

    /// Starts watcher coverage without continuity proof. A full catch-up is
    /// required before this session may become authoritative.
    #[cfg(test)]
    pub(crate) fn begin_authority_session(
        &self,
        game_id: &str,
        mods_root: &Path,
        watcher_session: u64,
    ) {
        self.begin_authority_session_with_validity(game_id, mods_root, watcher_session, None);
    }

    pub(crate) fn begin_authority_session_with_coverage(
        &self,
        game_id: &str,
        mods_root: &Path,
        session: &crate::modules::workspace::api::scanner::watcher::WatcherSession,
    ) {
        self.begin_authority_session_with_validity(
            game_id,
            mods_root,
            session.generation(),
            Some(session.identity_cache_validity()),
        );
    }

    fn begin_authority_session_with_validity(
        &self,
        game_id: &str,
        mods_root: &Path,
        watcher_session: u64,
        identity_cache_validity: Option<Arc<AtomicBool>>,
    ) {
        let root_key = authority_root_key(mods_root);
        let root_identity = crate::modules::reconciliation::application::disk_reconcile::disk_snapshot::filesystem_identity(mods_root);
        let mut authority = lock(&self.authority);
        let state = authority.entry(game_id.to_string()).or_default();
        if watcher_session < state.watcher_session
            || (watcher_session == state.watcher_session && state.coverage_ended)
        {
            return;
        }
        *state = GameAuthorityState {
            root_key,
            root_identity,
            watcher_session,
            identity_cache_validity,
            dropped_events: true,
            ..GameAuthorityState::default()
        };
        self.projection_wakeup(game_id).notify_one();
    }

    /// Moves the existing observation to an overlapping watcher without
    /// acknowledging any events or changing its reconcile revision.
    #[cfg(test)]
    pub(crate) fn handoff_authority_session(
        &self,
        game_id: &str,
        mods_root: &Path,
        covered_session: u64,
        watcher_session: u64,
    ) -> bool {
        self.handoff_authority_session_with_validity(
            game_id,
            mods_root,
            covered_session,
            watcher_session,
            None,
        )
    }

    pub(crate) fn handoff_authority_session_with_coverage(
        &self,
        game_id: &str,
        mods_root: &Path,
        covered_session: u64,
        session: &crate::modules::workspace::api::scanner::watcher::WatcherSession,
    ) -> bool {
        self.handoff_authority_session_with_validity(
            game_id,
            mods_root,
            covered_session,
            session.generation(),
            Some(session.identity_cache_validity()),
        )
    }

    fn handoff_authority_session_with_validity(
        &self,
        game_id: &str,
        mods_root: &Path,
        covered_session: u64,
        watcher_session: u64,
        identity_cache_validity: Option<Arc<AtomicBool>>,
    ) -> bool {
        let root_key = authority_root_key(mods_root);
        let root_identity = crate::modules::reconciliation::application::disk_reconcile::disk_snapshot::filesystem_identity(mods_root);
        let mut authority = lock(&self.authority);
        let Some(state) = authority.get_mut(game_id) else {
            return false;
        };
        if watcher_session <= covered_session
            || state.watcher_session != covered_session
            || state.root_key != root_key
            || root_identity.is_none()
            || state.root_identity != root_identity
            || !state.coverage_is_valid()
        {
            return false;
        }
        state.watcher_session = watcher_session;
        if let Some(validity) = identity_cache_validity {
            state.identity_cache_validity = Some(validity);
        }
        true
    }

    pub(crate) fn invalidate_authority(&self, game_id: &str, mods_root: &Path) {
        let root_key = authority_root_key(mods_root);
        let root_identity = crate::modules::reconciliation::application::disk_reconcile::disk_snapshot::filesystem_identity(mods_root);
        let mut authority = lock(&self.authority);
        let state = authority.entry(game_id.to_string()).or_default();
        if state.root_key != root_key || state.root_identity != root_identity {
            *state = GameAuthorityState {
                root_key,
                root_identity,
                dropped_events: true,
                ..GameAuthorityState::default()
            };
            return;
        }
        state.event_generation = state.event_generation.saturating_add(1);
        state.dropped_events = true;
        state.trusted = false;
    }

    pub(crate) fn trusted_internal_mutation_evidence(
        &self,
        game_id: &str,
        mods_root: &Path,
        watcher_session: u64,
    ) -> Option<TrustedAuthorityEvidence> {
        let root_key = authority_root_key(mods_root);
        let root_identity = crate::modules::reconciliation::application::disk_reconcile::disk_snapshot::filesystem_identity(mods_root)?;
        let authority = lock(&self.authority);
        let state = authority.get(game_id)?;
        (state.root_key == root_key
            && state.root_identity.as_deref() == Some(root_identity.as_str())
            && state.watcher_session == watcher_session
            && state.trusted
            && state.coverage_is_valid()
            && !state.dropped_events
            && state.dirty_roots.is_empty())
        .then(|| TrustedAuthorityEvidence {
            game_id: game_id.to_string(),
            mods_root: mods_root.to_path_buf(),
            root_key,
            root_identity,
            watcher_session,
            observed_generation: state.event_generation,
        })
    }

    pub(crate) fn mark_trusted_internal_mutation_reconciled(
        &self,
        evidence: &TrustedAuthorityEvidence,
        result: &DiskReconcileResult,
        changed_paths: &[String],
    ) -> bool {
        if authority_root_key(&evidence.mods_root) != evidence.root_key
            || crate::modules::reconciliation::application::disk_reconcile::disk_snapshot::filesystem_identity(&evidence.mods_root)
                .as_deref()
                != Some(evidence.root_identity.as_str())
        {
            return false;
        }
        self.mark_authority_reconciled(
            &evidence.game_id,
            &evidence.mods_root,
            evidence.watcher_session,
            evidence.observed_generation,
            result,
            changed_paths,
        )
    }

    /// Records watcher evidence before suppression or batching. This makes a
    /// clean token conservative: app-owned writes may make it dirty, but no
    /// filesystem write can silently preserve a stale clean token.
    pub(crate) fn observe_authority_event(
        &self,
        game_id: &str,
        watcher_session: u64,
        mods_root: &Path,
        paths: &[PathBuf],
        events_lost: bool,
    ) {
        let root_key = authority_root_key(mods_root);
        let root_identity = crate::modules::reconciliation::application::disk_reconcile::disk_snapshot::filesystem_identity(mods_root);
        let mut authority = lock(&self.authority);
        let state = authority.entry(game_id.to_string()).or_default();
        if watcher_session == state.watcher_session
            && state.coverage_ended
            && state.root_key != root_key
        {
            state.event_generation = state.event_generation.saturating_add(1);
            state.dropped_events = true;
            return;
        }
        if watcher_session < state.watcher_session {
            if state.root_key == root_key {
                state.event_generation = state.event_generation.saturating_add(1);
                state.dropped_events = true;
            }
            return;
        }
        if watcher_session > state.watcher_session || state.root_key != root_key {
            *state = GameAuthorityState {
                root_key,
                root_identity,
                watcher_session,
                dropped_events: true,
                ..GameAuthorityState::default()
            };
        }
        state.event_generation = state.event_generation.saturating_add(1);
        state.dropped_events |= events_lost;
        let physical_root = physical_namespace_path(mods_root);
        for path in paths {
            if let Some(root) = affected_top_root(mods_root, path) {
                state.dirty_roots.insert(root);
                if state.dirty_roots.len() > MAX_SCOPED_DIRTY_ROOTS {
                    state.dirty_roots.clear();
                    state.dropped_events = true;
                    break;
                }
            } else if physical_root
                .as_ref()
                .ok()
                .zip(physical_namespace_path(path).ok())
                .is_none_or(|(root, path)| path == *root || !path.starts_with(root))
            {
                // Importer/settings changes sit outside Mods and can alter the
                // effective runtime roots. A root-only event is equally
                // ambiguous because it may summarize unknown descendant work.
                state.dropped_events = true;
            }
        }
    }

    pub(crate) fn end_authority_session(
        &self,
        game_id: &str,
        watcher_session: u64,
        mods_root: &Path,
    ) {
        let mut authority = lock(&self.authority);
        if let Some(state) = authority.get_mut(game_id) {
            if state.watcher_session == watcher_session
                && state.root_key == authority_root_key(mods_root)
            {
                state.event_generation = state.event_generation.saturating_add(1);
                state.dropped_events = true;
                state.coverage_ended = true;
            }
        }
    }

    pub(crate) fn authority_catch_up(
        &self,
        game_id: &str,
        mods_root: &Path,
        watcher_session: u64,
    ) -> AuthorityCatchUp {
        let root_identity = crate::modules::reconciliation::application::disk_reconcile::disk_snapshot::filesystem_identity(mods_root);
        let authority = lock(&self.authority);
        let Some(state) = authority.get(game_id) else {
            return AuthorityCatchUp::Full {
                observed_generation: 0,
            };
        };
        let observed_generation = state.event_generation;
        if state.watcher_session != watcher_session
            || state.root_key != authority_root_key(mods_root)
            || root_identity.is_none()
            || state.root_identity != root_identity
            || !state.trusted
            || !state.coverage_is_valid()
            || state.dropped_events
        {
            return AuthorityCatchUp::Full {
                observed_generation,
            };
        }
        if state.dirty_roots.is_empty() {
            return AuthorityCatchUp::Clean {
                reconcile_revision: state.reconcile_revision,
                observed_generation,
            };
        }
        AuthorityCatchUp::Scoped {
            changed_paths: state
                .dirty_roots
                .iter()
                .map(|path| path.to_string_lossy().into_owned())
                .collect(),
            observed_generation,
        }
    }

    pub(crate) fn authority_event_generation(
        &self,
        game_id: &str,
        watcher_session: u64,
    ) -> Option<u64> {
        lock(&self.authority)
            .get(game_id)
            .filter(|state| state.watcher_session == watcher_session)
            .map(|state| state.event_generation)
    }

    /// Accepts a reconcile as authority only if no watcher observation arrived
    /// after its input snapshot. Newer evidence remains dirty for the next
    /// batch instead of being accidentally acknowledged.
    pub(crate) fn mark_authority_reconciled(
        &self,
        game_id: &str,
        mods_root: &Path,
        watcher_session: u64,
        observed_generation: u64,
        result: &DiskReconcileResult,
        changed_paths: &[String],
    ) -> bool {
        let root_identity = crate::modules::reconciliation::application::disk_reconcile::disk_snapshot::filesystem_identity(mods_root);
        let games = lock(&self.games);
        if games
            .get(game_id)
            .and_then(|game| game.last_result.as_ref())
            .is_none_or(|latest| latest.reconcile_revision != result.reconcile_revision)
        {
            return false;
        }
        let mut authority = lock(&self.authority);
        let Some(state) = authority.get_mut(game_id) else {
            return false;
        };
        if state.watcher_session != watcher_session
            || state.event_generation != observed_generation
            || state.root_key != authority_root_key(mods_root)
            || root_identity.is_none()
            || state.root_identity != root_identity
            || !result.status.applied()
            || !state.coverage_is_valid()
            || result.reconcile_revision < state.reconcile_revision
        {
            return false;
        }

        match result.scan_scope {
            crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileScanScope::Full => {
                state.dirty_roots.clear();
                state.dropped_events = false;
            }
            crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileScanScope::Scoped => {
                for changed_path in changed_paths {
                    if let Some(root) = affected_top_root(mods_root, Path::new(changed_path)) {
                        state.dirty_roots.remove(&root);
                    }
                }
            }
            crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileScanScope::None => {}
        }
        state.reconcile_revision = result.reconcile_revision;
        state.trusted = true;
        self.projection_wakeup(game_id).notify_one();
        if let Some(gate) = lock(&self.initial_recovery).get(game_id).cloned() {
            let mut core = lock(&gate.state);
            if core.core_root_identity.is_none()
                && matches!(&core.status,
                InitialRecoveryStatus::Finished(InitialRecoveryOutcome::Completed(result)) if result.status.applied())
            {
                core.core_root_identity = state.root_identity.clone();
            }
        }
        true
    }

    pub(crate) fn authoritative_result(&self, game_id: &str) -> Option<DiskReconcileResult> {
        lock(&self.games)
            .get(game_id)
            .and_then(|state| state.last_result.clone())
    }

    pub(crate) fn clean_authoritative_result(
        &self,
        game_id: &str,
        mods_root: &Path,
        watcher_session: u64,
    ) -> Option<DiskReconcileResult> {
        let (reconcile_revision, observed_generation) =
            match self.authority_catch_up(game_id, mods_root, watcher_session) {
                AuthorityCatchUp::Clean {
                    reconcile_revision,
                    observed_generation,
                } => (reconcile_revision, observed_generation),
                AuthorityCatchUp::Scoped { .. } | AuthorityCatchUp::Full { .. } => return None,
            };
        let mut result = self.authoritative_result(game_id)?;
        if !result.status.applied() || result.reconcile_revision != reconcile_revision {
            return None;
        }
        if !matches!(
            self.authority_catch_up(game_id, mods_root, watcher_session),
            AuthorityCatchUp::Clean {
                reconcile_revision: current_revision,
                observed_generation: current_generation,
            } if current_revision == reconcile_revision && current_generation == observed_generation
        ) {
            return None;
        }
        result.scan_scope = DiskReconcileScanScope::None;
        Some(result)
    }

    fn initial_recovery_gate(&self, game_id: &str) -> Arc<InitialRecoveryGate> {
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

#[cfg(test)]
mod tests;
