//! Short-lived disk snapshots used by the onboarding indexer.
//!
//! The session watcher starts before the initial scan. A clean session can
//! therefore project the captured discovery directly; any uncertain watcher
//! state falls back to the normal full reconcile path.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::num::NonZeroUsize;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use tokio::sync::{oneshot, Notify};
use uuid::Uuid;

use crate::modules::reconciliation::application::disk_reconcile::disk_snapshot::{
    collect_onboarding_disk_discovery_with_parallelism, collect_scoped_onboarding_disk_discovery,
    DiskProjectionError, DiskScopedDiscovery, OnboardingDiscoveryPhase,
    OnboardingDiscoveryProgress, ONBOARDING_ROOT_PARALLELISM,
};
use crate::modules::reconciliation::application::disk_reconcile::types::{
    OnboardingIndexingBackgroundGameStatus, OnboardingIndexingBackgroundPhase,
    OnboardingIndexingBackgroundStatus, OnboardingIndexingSession, OnboardingIndexingSnapshotPhase,
    OnboardingIndexingSnapshotProgress,
};
use crate::modules::settings::application::config::GameConfig;
use crate::shared::errors::AppError;

const SESSION_TTL: Duration = Duration::from_secs(15 * 60);
const PROGRESS_EMIT_INTERVAL: Duration = Duration::from_millis(250);

#[derive(Clone)]
pub struct OnboardingIndexingSessionStore {
    sessions: Arc<Mutex<HashMap<String, OnboardingSession>>>,
    background_statuses: Arc<Mutex<HashMap<String, OnboardingIndexingBackgroundStatus>>>,
    activation_claims: Arc<Mutex<HashSet<(String, String)>>>,
    activation_claim_released: Arc<Notify>,
    background_status_changed: Arc<Notify>,
}

impl Default for OnboardingIndexingSessionStore {
    fn default() -> Self {
        Self {
            sessions: Arc::new(Mutex::new(HashMap::new())),
            background_statuses: Arc::new(Mutex::new(HashMap::new())),
            activation_claims: Arc::new(Mutex::new(HashSet::new())),
            activation_claim_released: Arc::new(Notify::new()),
            background_status_changed: Arc::new(Notify::new()),
        }
    }
}

struct OnboardingSession {
    created_at: Instant,
    games: HashMap<String, PendingGame>,
    background_game_ids: BTreeSet<String>,
    cancelled: Arc<AtomicBool>,
    background_started: bool,
    active_work: usize,
    journal_revision: Option<u64>,
    scan_priority: Arc<ScanPriority>,
}

#[derive(Default)]
struct ScanPriority {
    state: Mutex<ScanPriorityState>,
    wake: Condvar,
}

#[derive(Default)]
struct ScanPriorityState {
    queue: Vec<String>,
    pending: HashSet<String>,
    preferred: Option<String>,
    busy: bool,
    cancelled: bool,
}

struct ScanPermit {
    priority: Arc<ScanPriority>,
}

impl Drop for ScanPermit {
    fn drop(&mut self) {
        let mut state = crate::shared::sync::lock(&self.priority.state);
        state.busy = false;
        self.priority.wake.notify_all();
    }
}

impl ScanPriority {
    fn new(game_ids: impl IntoIterator<Item = String>) -> Arc<Self> {
        let queue = game_ids.into_iter().collect::<Vec<_>>();
        let pending = queue.iter().cloned().collect::<HashSet<_>>();
        let preferred = queue.first().cloned();
        Arc::new(Self {
            state: Mutex::new(ScanPriorityState {
                queue,
                pending,
                preferred,
                ..ScanPriorityState::default()
            }),
            wake: Condvar::new(),
        })
    }

    fn prefer(&self, game_id: &str) {
        let mut state = crate::shared::sync::lock(&self.state);
        if state.pending.contains(game_id) {
            state.preferred = Some(game_id.to_string());
            self.wake.notify_all();
        }
    }

    fn finish(&self, game_id: &str) {
        let mut state = crate::shared::sync::lock(&self.state);
        state.pending.remove(game_id);
        if state.preferred.as_deref() == Some(game_id) {
            state.preferred = state
                .queue
                .iter()
                .find(|candidate| state.pending.contains(*candidate))
                .cloned();
        }
        self.wake.notify_all();
    }

    fn cancel(&self) {
        let mut state = crate::shared::sync::lock(&self.state);
        state.cancelled = true;
        self.wake.notify_all();
    }

    fn acquire(self: &Arc<Self>, game_id: &str) -> Result<ScanPermit, DiskProjectionError> {
        let mut state = crate::shared::sync::lock(&self.state);
        loop {
            if state.cancelled {
                return Err(DiskProjectionError::Failed(
                    "Onboarding indexing was cancelled".to_string(),
                ));
            }
            if !state.busy
                && state
                    .preferred
                    .as_deref()
                    .is_none_or(|preferred| preferred == game_id)
            {
                state.busy = true;
                return Ok(ScanPermit {
                    priority: Arc::clone(self),
                });
            }
            state = self
                .wake
                .wait(state)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
    }
}

struct PendingGame {
    prepared: oneshot::Receiver<Result<PreparedGame, AppError>>,
    start: Option<oneshot::Sender<()>>,
}

struct PreparedGame {
    game: GameConfig,
    discovery: DiskScopedDiscovery,
    // This raw watcher deliberately bypasses workspace debounce/filtering so
    // every asset change invalidates the snapshot.
    watcher: RawOnboardingWatcher,
}

struct OnboardingSnapshotProgressReporter {
    session_id: String,
    game_id: String,
    prepared_games: Arc<AtomicU64>,
    total_games: u64,
    started_at: Instant,
    emission: Mutex<SnapshotProgressEmission>,
    on_progress: Arc<dyn Fn(OnboardingIndexingSnapshotProgress) + Send + Sync>,
}

#[derive(Default)]
struct SnapshotProgressEmission {
    last_emitted_at: Option<Duration>,
    phase: Option<OnboardingIndexingSnapshotPhase>,
    completed_roots: usize,
    folders_classified: usize,
}

impl OnboardingSnapshotProgressReporter {
    fn new(
        session_id: String,
        game_id: String,
        prepared_games: Arc<AtomicU64>,
        total_games: u64,
        on_progress: Arc<dyn Fn(OnboardingIndexingSnapshotProgress) + Send + Sync>,
    ) -> Self {
        Self {
            session_id,
            game_id,
            prepared_games,
            total_games,
            started_at: Instant::now(),
            emission: Mutex::new(SnapshotProgressEmission::default()),
            on_progress,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn emit(
        &self,
        phase: OnboardingIndexingSnapshotPhase,
        completed_roots: usize,
        total_roots: usize,
        folders_classified: usize,
        current_root: Option<String>,
        force: bool,
    ) {
        let mut emission = crate::shared::sync::lock(&self.emission);
        if emission.phase.as_ref().is_some_and(|last| {
            &phase < last
                || (&phase == last
                    && (phase == OnboardingIndexingSnapshotPhase::Ready
                        || completed_roots < emission.completed_roots))
        }) {
            return;
        }
        let phase_changed = emission.phase.as_ref() != Some(&phase);
        if phase_changed {
            emission.completed_roots = 0;
            emission.folders_classified = 0;
        }
        emission.phase = Some(phase.clone());
        emission.completed_roots = completed_roots;
        emission.folders_classified = emission.folders_classified.max(folders_classified);
        let elapsed = self.started_at.elapsed();
        let completed_games = if matches!(phase, OnboardingIndexingSnapshotPhase::Ready) {
            self.prepared_games.fetch_add(1, Ordering::Relaxed) + 1
        } else {
            self.prepared_games.load(Ordering::Relaxed)
        };
        if !force
            && !phase_changed
            && emission
                .last_emitted_at
                .is_some_and(|last| elapsed.saturating_sub(last) < PROGRESS_EMIT_INTERVAL)
        {
            return;
        }
        emission.last_emitted_at = Some(elapsed);

        (self.on_progress)(OnboardingIndexingSnapshotProgress {
            session_id: self.session_id.clone(),
            game_id: self.game_id.clone(),
            phase,
            completed_games,
            total_games: self.total_games,
            completed_roots: u64::try_from(completed_roots).unwrap_or(u64::MAX),
            total_roots: u64::try_from(total_roots).unwrap_or(u64::MAX),
            folders_classified: u64::try_from(emission.folders_classified).unwrap_or(u64::MAX),
            current_root,
            elapsed_ms: elapsed.as_millis().min(u64::MAX as u128) as u64,
        });
    }

    fn report_discovery(&self, progress: OnboardingDiscoveryProgress) {
        let phase = match progress.phase {
            OnboardingDiscoveryPhase::Metadata => OnboardingIndexingSnapshotPhase::Metadata,
            OnboardingDiscoveryPhase::Classifying => OnboardingIndexingSnapshotPhase::Classifying,
        };
        let is_phase_start = progress.completed_roots == 0 && progress.folders_classified == 0;
        let force = is_phase_start || progress.is_terminal;
        self.emit(
            phase,
            progress.completed_roots,
            progress.total_roots,
            progress.folders_classified,
            progress.current_root,
            force,
        );
    }
}

const RAW_WATCH_EVENT_CAPACITY: usize = 8_192;
const RAW_WATCH_SETTLE_TIME: Duration = Duration::from_millis(50);

struct RawOnboardingWatcher {
    _watcher: RecommendedWatcher,
    state: Arc<RawOnboardingWatchState>,
}

#[derive(Default)]
struct RawOnboardingWatchState {
    changed_paths: Mutex<Vec<String>>,
    requires_full_reconcile: AtomicBool,
}

impl RawOnboardingWatcher {
    fn start(path: &Path) -> Result<Self, AppError> {
        let state = Arc::new(RawOnboardingWatchState::default());
        let callback_state = Arc::clone(&state);
        let mut watcher = notify::recommended_watcher(
            move |result: notify::Result<notify::Event>| match result {
                Ok(event) if event.need_rescan() || event.paths.is_empty() => {
                    callback_state
                        .requires_full_reconcile
                        .store(true, Ordering::Release);
                }
                Ok(event) => {
                    let mut changed_paths =
                        crate::shared::sync::lock(&callback_state.changed_paths);
                    if changed_paths.len().saturating_add(event.paths.len())
                        > RAW_WATCH_EVENT_CAPACITY
                    {
                        callback_state
                            .requires_full_reconcile
                            .store(true, Ordering::Release);
                        changed_paths.clear();
                        return;
                    }
                    changed_paths.extend(
                        event
                            .paths
                            .into_iter()
                            .map(|path| path.to_string_lossy().to_string()),
                    );
                }
                Err(_) => {
                    callback_state
                        .requires_full_reconcile
                        .store(true, Ordering::Release);
                }
            },
        )
        .map_err(|error| AppError::Io(format!("Onboarding watcher failed: {error}")))?;
        watcher
            .watch(path, RecursiveMode::Recursive)
            .map_err(|error| AppError::Io(format!("Onboarding watcher failed: {error}")))?;
        Ok(Self {
            _watcher: watcher,
            state,
        })
    }

    fn take_changes(&self) -> Result<Vec<String>, ()> {
        if self
            .state
            .requires_full_reconcile
            .swap(false, Ordering::AcqRel)
        {
            crate::shared::sync::lock(&self.state.changed_paths).clear();
            return Err(());
        }
        Ok(std::mem::take(&mut *crate::shared::sync::lock(
            &self.state.changed_paths,
        )))
    }
}

pub enum ConsumedOnboardingSnapshot {
    Snapshot(Box<OnboardingSnapshotLease>),
    FullFallback,
}

/// Keeps the transient watcher alive while the captured discovery is applied.
/// If it observes another event before commit, the command runs a terminal
/// full reconcile after the snapshot projection.
pub struct OnboardingSnapshotLease {
    prepared: PreparedGame,
    journal_revision: Option<u64>,
    _work: OnboardingWorkGuard,
}

pub struct ClaimedOnboardingSnapshot {
    pending: PendingGame,
    journal_revision: Option<u64>,
    work: OnboardingWorkGuard,
}

pub struct OnboardingWorkGuard {
    store: OnboardingIndexingSessionStore,
    session_id: String,
    cancelled: Arc<AtomicBool>,
}

impl OnboardingWorkGuard {
    pub fn ensure_not_cancelled(&self) -> Result<(), AppError> {
        if self.cancelled.load(Ordering::Acquire) {
            Err(AppError::Cancelled)
        } else {
            Ok(())
        }
    }
}

impl Drop for OnboardingWorkGuard {
    fn drop(&mut self) {
        let expiry = {
            let mut sessions = crate::shared::sync::lock(&self.store.sessions);
            let Some(session) = sessions.get_mut(&self.session_id) else {
                return;
            };
            session.active_work -= 1;
            if session.active_work != 0 {
                return;
            }
            if session.background_started && session.games.is_empty() {
                sessions.remove(&self.session_id);
                None
            } else if !session.background_started {
                // The inactivity TTL starts after the last application owner finishes.
                session.created_at = Instant::now();
                Some(Arc::clone(&session.cancelled))
            } else {
                None
            }
        };
        if let Some(cancelled) = expiry {
            self.store
                .schedule_expiration(self.session_id.clone(), SESSION_TTL, cancelled);
        }
    }
}

pub struct ActivationClaimGuard {
    session_id: String,
    game_id: String,
    claims: Arc<Mutex<HashSet<(String, String)>>>,
    released: Arc<Notify>,
    _work: Option<OnboardingWorkGuard>,
}

impl Drop for ActivationClaimGuard {
    fn drop(&mut self) {
        crate::shared::sync::lock(&self.claims)
            .remove(&(self.session_id.clone(), self.game_id.clone()));
        self.released.notify_waiters();
    }
}

impl ClaimedOnboardingSnapshot {
    pub async fn resolve(self) -> Result<ConsumedOnboardingSnapshot, AppError> {
        let mut prepared = self
            .pending
            .prepared
            .await
            .map_err(|_| AppError::Cancelled)??;
        self.work.ensure_not_cancelled()?;
        let changed_paths = match prepared.watcher.take_changes() {
            Ok(paths) => paths,
            Err(()) => return Ok(ConsumedOnboardingSnapshot::FullFallback),
        };
        if paths_contain_unmapped_path(&changed_paths, &prepared.game.mod_path)
            || paths_include_direct_root_path(
                &changed_paths,
                &prepared.game.mod_path,
                &prepared.discovery,
            )
        {
            return Ok(ConsumedOnboardingSnapshot::FullFallback);
        }
        if !changed_paths.is_empty() {
            refresh_changed_roots(&mut prepared, &changed_paths).await?;
        }
        self.work.ensure_not_cancelled()?;
        Ok(ConsumedOnboardingSnapshot::Snapshot(Box::new(
            OnboardingSnapshotLease {
                prepared,
                journal_revision: self.journal_revision,
                _work: self.work,
            },
        )))
    }
}

impl OnboardingSnapshotLease {
    pub fn matches_root(&self, root: &Path) -> bool {
        self.prepared.game.mod_path == root
    }

    pub fn journal_revision(&self) -> Option<u64> {
        self.journal_revision
    }

    pub fn journal_allows_game_snapshot(
        &self,
        coordinator: &crate::modules::mutation::coordinator::MutationCoordinator,
        game_id: &str,
    ) -> bool {
        let Some(captured) = self.journal_revision else {
            return false;
        };
        let Ok(current) = coordinator.current_journal_revision() else {
            return false;
        };
        if captured == current {
            return true;
        }
        // This watcher observes changes to this root, including committed
        // mutations. An unrelated game's journal entry must not force this
        // complete snapshot to be discarded. An unsettled commit for this
        // game still requires the full recovery path.
        coordinator
            .pending_disk_commits()
            .is_ok_and(|pending| pending.iter().all(|operation| operation.game_id != game_id))
    }

    pub fn discovery(&self) -> DiskScopedDiscovery {
        self.prepared.discovery.clone()
    }

    pub async fn observed_changes_during_apply(&self) -> bool {
        // The raw watcher has no debounce delay. Allow its callback queue one
        // brief turn before dropping the native registration after commit.
        tokio::time::sleep(RAW_WATCH_SETTLE_TIME).await;
        match self.prepared.watcher.take_changes() {
            Err(()) => true,
            Ok(paths) => !paths.is_empty(),
        }
    }
}

impl OnboardingIndexingSessionStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn hold_for_application(&self, session_id: &str) -> Option<OnboardingWorkGuard> {
        let mut sessions = crate::shared::sync::lock(&self.sessions);
        let session = sessions.get_mut(session_id)?;
        if !session.background_started
            && session.active_work == 0
            && session.created_at.elapsed() >= SESSION_TTL
        {
            return None;
        }
        session.active_work += 1;
        Some(OnboardingWorkGuard {
            store: self.clone(),
            session_id: session_id.to_string(),
            cancelled: Arc::clone(&session.cancelled),
        })
    }

    pub fn background_statuses(&self) -> Vec<OnboardingIndexingBackgroundStatus> {
        self.purge_expired();
        let mut statuses = crate::shared::sync::lock(&self.background_statuses)
            .values()
            .cloned()
            .collect::<Vec<_>>();
        statuses.sort_by(|left, right| left.session_id.cmp(&right.session_id));
        statuses
    }

    pub fn promote_game(&self, game_id: &str) {
        let priorities = crate::shared::sync::lock(&self.sessions)
            .values()
            .map(|session| Arc::clone(&session.scan_priority))
            .collect::<Vec<_>>();
        for priority in priorities {
            priority.prefer(game_id);
        }
    }

    pub fn has_unfinished_game(&self, game_id: &str) -> bool {
        crate::shared::sync::lock(&self.background_statuses)
            .values()
            .flat_map(|status| status.games.iter())
            .any(|game| {
                game.game_id == game_id
                    && matches!(
                        game.phase,
                        OnboardingIndexingBackgroundPhase::Queued
                            | OnboardingIndexingBackgroundPhase::Preparing
                            | OnboardingIndexingBackgroundPhase::Prepared
                            | OnboardingIndexingBackgroundPhase::Applying
                    )
            })
    }

    /// Register persisted onboarding work resumed after an app restart. The
    /// original snapshots no longer exist, so this tracks only the serial
    /// full-reconcile lifecycle exposed to the dashboard.
    pub fn begin_resumed_background(
        &self,
        game_ids: &[String],
    ) -> Result<OnboardingIndexingBackgroundStatus, AppError> {
        if game_ids.is_empty() {
            return Err(AppError::Validation(
                "At least one resumed onboarding game is required".to_string(),
            ));
        }
        let unique_ids = game_ids.iter().collect::<BTreeSet<_>>();
        if unique_ids.len() != game_ids.len() || game_ids.iter().any(|game_id| game_id.is_empty()) {
            return Err(AppError::Validation(
                "Resumed onboarding game IDs must be unique and non-empty".to_string(),
            ));
        }

        let status = OnboardingIndexingBackgroundStatus {
            session_id: Uuid::new_v4().to_string(),
            completed_games: 0,
            total_games: game_ids.len() as u64,
            games: game_ids
                .iter()
                .cloned()
                .map(|game_id| OnboardingIndexingBackgroundGameStatus {
                    game_id,
                    phase: OnboardingIndexingBackgroundPhase::Queued,
                })
                .collect(),
        };
        crate::shared::sync::lock(&self.background_statuses)
            .insert(status.session_id.clone(), status.clone());
        Ok(status)
    }

    pub fn record_snapshot_progress(
        &self,
        progress: &OnboardingIndexingSnapshotProgress,
    ) -> Option<OnboardingIndexingBackgroundStatus> {
        let phase = match progress.phase {
            OnboardingIndexingSnapshotPhase::Metadata
            | OnboardingIndexingSnapshotPhase::Classifying => {
                OnboardingIndexingBackgroundPhase::Preparing
            }
            OnboardingIndexingSnapshotPhase::Ready => OnboardingIndexingBackgroundPhase::Prepared,
            OnboardingIndexingSnapshotPhase::Rechecking => {
                OnboardingIndexingBackgroundPhase::Applying
            }
        };
        self.set_background_phase(&progress.session_id, &progress.game_id, phase)
            .ok()
    }

    pub fn set_background_phase(
        &self,
        session_id: &str,
        game_id: &str,
        phase: OnboardingIndexingBackgroundPhase,
    ) -> Result<OnboardingIndexingBackgroundStatus, AppError> {
        let mut statuses = crate::shared::sync::lock(&self.background_statuses);
        let status = statuses.get_mut(session_id).ok_or_else(|| {
            AppError::NotFound("Onboarding indexing session was not found".to_string())
        })?;
        let game = status
            .games
            .iter_mut()
            .find(|game| game.game_id == game_id)
            .ok_or_else(|| {
                AppError::NotFound(format!(
                    "Game '{game_id}' is not available in this onboarding indexing session"
                ))
            })?;
        game.phase = phase;
        status.completed_games = status
            .games
            .iter()
            .filter(|game| matches!(game.phase, OnboardingIndexingBackgroundPhase::Ready))
            .count() as u64;
        let updated = status.clone();
        self.background_status_changed.notify_waiters();
        Ok(updated)
    }

    /// Update the one in-memory onboarding status that owns `game_id`. This
    /// is used when an explicit game activation finishes its recovery outside
    /// the original onboarding worker.
    pub fn set_background_phase_for_game(
        &self,
        game_id: &str,
        phase: OnboardingIndexingBackgroundPhase,
    ) -> Option<OnboardingIndexingBackgroundStatus> {
        let mut statuses = crate::shared::sync::lock(&self.background_statuses);
        let status = statuses
            .values_mut()
            .find(|status| status.games.iter().any(|game| game.game_id == game_id))?;
        let game = status
            .games
            .iter_mut()
            .find(|game| game.game_id == game_id)?;
        game.phase = phase;
        status.completed_games = status
            .games
            .iter()
            .filter(|game| matches!(game.phase, OnboardingIndexingBackgroundPhase::Ready))
            .count() as u64;
        let updated = status.clone();
        self.background_status_changed.notify_waiters();
        Some(updated)
    }

    pub fn mark_background_started(
        &self,
        session_id: &str,
        game_ids: &[String],
    ) -> Result<(), AppError> {
        if game_ids.is_empty() {
            return Err(AppError::Validation(
                "At least one queued onboarding game is required".to_string(),
            ));
        }
        let requested_games = game_ids.iter().collect::<BTreeSet<_>>();
        if requested_games.len() != game_ids.len() {
            return Err(AppError::Validation(
                "Background onboarding game IDs must be unique".to_string(),
            ));
        }

        let mut sessions = crate::shared::sync::lock(&self.sessions);
        let session = sessions.get_mut(session_id).ok_or_else(|| {
            AppError::NotFound("Onboarding indexing session was not found".to_string())
        })?;
        if session.background_started {
            return Err(AppError::Validation(
                "Background onboarding indexing has already started".to_string(),
            ));
        }
        if requested_games != session.background_game_ids.iter().collect::<BTreeSet<_>>() {
            return Err(AppError::Validation(
                "Background onboarding games must match the original background games".to_string(),
            ));
        }
        session.background_started = true;
        for game in session.games.values_mut() {
            if let Some(start) = game.start.take() {
                let _ = start.send(());
            }
        }
        if session.games.is_empty() && session.active_work == 0 {
            sessions.remove(session_id);
        }
        Ok(())
    }

    pub async fn begin(
        &self,
        games: Vec<GameConfig>,
    ) -> Result<OnboardingIndexingSession, AppError> {
        self.begin_with_progress(games, |_| {}).await
    }

    pub async fn begin_with_progress<F>(
        &self,
        games: Vec<GameConfig>,
        on_progress: F,
    ) -> Result<OnboardingIndexingSession, AppError>
    where
        F: Fn(OnboardingIndexingSnapshotProgress) + Send + Sync + 'static,
    {
        self.begin_with_progress_at_revision(games, None, on_progress)
            .await
    }

    pub async fn begin_with_progress_at_revision<F>(
        &self,
        games: Vec<GameConfig>,
        journal_revision: Option<u64>,
        on_progress: F,
    ) -> Result<OnboardingIndexingSession, AppError>
    where
        F: Fn(OnboardingIndexingSnapshotProgress) + Send + Sync + 'static,
    {
        self.begin_with_parallelism(
            games,
            journal_revision,
            on_progress,
            ONBOARDING_ROOT_PARALLELISM,
        )
        .await
    }

    async fn begin_with_parallelism<F>(
        &self,
        games: Vec<GameConfig>,
        journal_revision: Option<u64>,
        on_progress: F,
        parallelism: NonZeroUsize,
    ) -> Result<OnboardingIndexingSession, AppError>
    where
        F: Fn(OnboardingIndexingSnapshotProgress) + Send + Sync + 'static,
    {
        if games.is_empty() {
            return Err(AppError::Validation(
                "At least one game is required for onboarding indexing".to_string(),
            ));
        }
        let unique_ids = games
            .iter()
            .map(|game| game.id.as_str())
            .collect::<BTreeSet<_>>();
        if unique_ids.len() != games.len() {
            return Err(AppError::Validation(
                "Onboarding indexing game IDs must be unique".to_string(),
            ));
        }

        let session_id = Uuid::new_v4().to_string();
        let total_games = games.len() as u64;
        let background_status = OnboardingIndexingBackgroundStatus {
            session_id: session_id.clone(),
            completed_games: 0,
            total_games,
            games: games
                .iter()
                .map(|game| OnboardingIndexingBackgroundGameStatus {
                    game_id: game.id.clone(),
                    phase: OnboardingIndexingBackgroundPhase::Queued,
                })
                .collect(),
        };
        let on_progress: Arc<dyn Fn(OnboardingIndexingSnapshotProgress) + Send + Sync> =
            Arc::new(on_progress);
        let cancelled = Arc::new(AtomicBool::new(false));
        let scan_priority = ScanPriority::new(games.iter().map(|game| game.id.clone()));
        scan_priority.prefer(&games[0].id);
        let background_game_ids = games.iter().skip(1).map(|game| game.id.clone()).collect();
        let mut pending_games = HashMap::with_capacity(games.len());
        let mut queued_games = Vec::with_capacity(games.len());
        for (index, game) in games.into_iter().enumerate() {
            let (sender, receiver) = oneshot::channel();
            let (start, wait_for_start) = if index == 0 {
                (None, None)
            } else {
                let (start, wait_for_start) = oneshot::channel();
                (Some(start), Some(wait_for_start))
            };
            pending_games.insert(
                game.id.clone(),
                PendingGame {
                    prepared: receiver,
                    start,
                },
            );
            queued_games.push((game, sender, wait_for_start));
        }
        self.purge_expired();
        let mut sessions = crate::shared::sync::lock(&self.sessions);
        sessions.insert(
            session_id.clone(),
            OnboardingSession {
                created_at: Instant::now(),
                games: pending_games,
                background_game_ids,
                cancelled: Arc::clone(&cancelled),
                background_started: false,
                active_work: 0,
                journal_revision,
                scan_priority: Arc::clone(&scan_priority),
            },
        );
        drop(sessions);
        crate::shared::sync::lock(&self.background_statuses)
            .insert(session_id.clone(), background_status);
        self.schedule_expiration(session_id.clone(), SESSION_TTL, Arc::clone(&cancelled));

        let prepared_games = Arc::new(AtomicU64::new(0));
        let worker_session_id = session_id.clone();
        for (game, sender, wait_for_start) in queued_games {
            let cancelled = Arc::clone(&cancelled);
            let scan_priority = Arc::clone(&scan_priority);
            let on_progress = Arc::clone(&on_progress);
            let prepared_games = Arc::clone(&prepared_games);
            let worker_session_id = worker_session_id.clone();
            tokio::spawn(async move {
                if let Some(wait_for_start) = wait_for_start {
                    let _ = wait_for_start.await;
                }
                let progress_reporter = Arc::new(OnboardingSnapshotProgressReporter::new(
                    worker_session_id,
                    game.id.clone(),
                    prepared_games,
                    total_games,
                    on_progress,
                ));
                let game_id = game.id.clone();
                let preparation = if cancelled.load(Ordering::Acquire) {
                    Err(AppError::Cancelled)
                } else {
                    prepare_game(
                        game,
                        Arc::clone(&progress_reporter),
                        Arc::clone(&scan_priority),
                        Arc::clone(&cancelled),
                        parallelism,
                    )
                    .await
                };
                scan_priority.finish(&game_id);
                match preparation {
                    Ok(prepared) => {
                        progress_reporter.emit(
                            OnboardingIndexingSnapshotPhase::Ready,
                            prepared.discovery.census.top_level_roots,
                            prepared.discovery.census.top_level_roots,
                            prepared.discovery.scan_counts.classified_directories,
                            None,
                            true,
                        );
                        let _ = sender.send(Ok(prepared));
                    }
                    Err(error) => {
                        let _ = sender.send(Err(error));
                    }
                }
            });
        }

        Ok(OnboardingIndexingSession { session_id })
    }

    /// Removes a game from its session before reconciliation. This makes each
    /// snapshot single-use and guarantees its native watcher is stopped on all
    /// terminal paths.
    pub async fn consume(
        &self,
        session_id: &str,
        game_id: &str,
    ) -> Result<ConsumedOnboardingSnapshot, AppError> {
        self.claim(session_id, game_id, false)?.resolve().await
    }

    pub fn claim_for_activation(
        &self,
        game_id: &str,
    ) -> Option<(ClaimedOnboardingSnapshot, ActivationClaimGuard)> {
        let session_id = crate::shared::sync::lock(&self.sessions)
            .iter()
            .find(|(_, session)| session.games.contains_key(game_id))
            .map(|(session_id, _)| session_id.clone())?;
        let claimed = self.claim(&session_id, game_id, true).ok()?;
        let guard = ActivationClaimGuard {
            _work: self.hold_for_application(&session_id),
            session_id,
            game_id: game_id.to_string(),
            claims: Arc::clone(&self.activation_claims),
            released: Arc::clone(&self.activation_claim_released),
        };
        Some((claimed, guard))
    }

    pub fn is_claimed_by_activation(&self, session_id: &str, game_id: &str) -> bool {
        crate::shared::sync::lock(&self.activation_claims)
            .contains(&(session_id.to_string(), game_id.to_string()))
    }

    pub async fn wait_for_activation_claim(&self, session_id: &str, game_id: &str) {
        loop {
            let released = self.activation_claim_released.notified();
            tokio::pin!(released);
            released.as_mut().enable();
            if !self.is_claimed_by_activation(session_id, game_id) {
                return;
            }
            released.await;
        }
    }

    pub fn background_game_is_ready(&self, session_id: &str, game_id: &str) -> bool {
        crate::shared::sync::lock(&self.background_statuses)
            .get(session_id)
            .is_some_and(|status| {
                status.games.iter().any(|game| {
                    game.game_id == game_id
                        && game.phase == OnboardingIndexingBackgroundPhase::Ready
                })
            })
    }

    /// Returns a terminal phase only when the background worker already owns
    /// this game's prepared job. A queued job still owned by the session is
    /// instead claimed directly by activation.
    pub async fn wait_for_background_claimed_game(
        &self,
        game_id: &str,
    ) -> Option<OnboardingIndexingBackgroundPhase> {
        loop {
            let changed = self.background_status_changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            let phase = {
                let statuses = crate::shared::sync::lock(&self.background_statuses);
                statuses
                    .values()
                    .flat_map(|status| &status.games)
                    .find(|game| game.game_id == game_id)
                    .map(|game| game.phase.clone())
            }?;
            match phase {
                OnboardingIndexingBackgroundPhase::Ready
                | OnboardingIndexingBackgroundPhase::NeedsAttention
                | OnboardingIndexingBackgroundPhase::Failed => return Some(phase),
                _ => changed.await,
            }
        }
    }

    fn claim(
        &self,
        session_id: &str,
        game_id: &str,
        activation: bool,
    ) -> Result<ClaimedOnboardingSnapshot, AppError> {
        let (pending, journal_revision, cancelled) = {
            let mut sessions = crate::shared::sync::lock(&self.sessions);
            let expired = sessions.get(session_id).is_some_and(|session| {
                !session.background_started
                    && session.active_work == 0
                    && session.created_at.elapsed() >= SESSION_TTL
            });
            if expired {
                if let Some(session) = sessions.remove(session_id) {
                    session.cancelled.store(true, Ordering::Release);
                    session.scan_priority.cancel();
                }
                crate::shared::sync::lock(&self.background_statuses).remove(session_id);
                return Err(AppError::Cancelled);
            }
            let session = sessions.get_mut(session_id).ok_or_else(|| {
                if self.is_claimed_by_activation(session_id, game_id) {
                    AppError::Cancelled
                } else {
                    AppError::NotFound("Onboarding indexing session was not found".to_string())
                }
            })?;
            let mut pending = session.games.remove(game_id).ok_or_else(|| {
                if self.is_claimed_by_activation(session_id, game_id) {
                    AppError::Cancelled
                } else {
                    AppError::NotFound(format!(
                        "Game '{game_id}' is not available in this onboarding indexing session"
                    ))
                }
            })?;
            if activation {
                crate::shared::sync::lock(&self.activation_claims)
                    .insert((session_id.to_string(), game_id.to_string()));
            }
            if let Some(start) = pending.start.take() {
                let _ = start.send(());
            }
            let journal_revision = session.journal_revision;
            session.active_work += 1;
            (pending, journal_revision, Arc::clone(&session.cancelled))
        };
        Ok(ClaimedOnboardingSnapshot {
            pending,
            journal_revision,
            work: OnboardingWorkGuard {
                store: self.clone(),
                session_id: session_id.to_string(),
                cancelled,
            },
        })
    }

    pub fn cancel(&self, session_id: &str) -> Result<(), AppError> {
        if let Some(session) = crate::shared::sync::lock(&self.sessions).remove(session_id) {
            session.cancelled.store(true, Ordering::Release);
            session.scan_priority.cancel();
        }
        crate::shared::sync::lock(&self.background_statuses).remove(session_id);
        self.background_status_changed.notify_waiters();
        Ok(())
    }

    fn purge_expired(&self) {
        let mut expired_session_ids = Vec::new();
        crate::shared::sync::lock(&self.sessions).retain(|session_id, session| {
            let expired = !session.background_started
                && session.active_work == 0
                && session.created_at.elapsed() >= SESSION_TTL;
            if expired {
                session.cancelled.store(true, Ordering::Release);
                session.scan_priority.cancel();
                expired_session_ids.push(session_id.clone());
            }
            !expired
        });
        if !expired_session_ids.is_empty() {
            let mut statuses = crate::shared::sync::lock(&self.background_statuses);
            for session_id in expired_session_ids {
                statuses.remove(&session_id);
            }
        }
    }

    fn schedule_expiration(&self, session_id: String, delay: Duration, cancelled: Arc<AtomicBool>) {
        let sessions = Arc::clone(&self.sessions);
        let background_statuses = Arc::clone(&self.background_statuses);
        tokio::spawn(async move {
            tokio::time::sleep(delay).await;
            let expired = {
                let mut sessions = crate::shared::sync::lock(&sessions);
                let expired = sessions.get(&session_id).is_some_and(|session| {
                    !session.background_started
                        && session.active_work == 0
                        && session.created_at.elapsed() >= delay
                });
                if expired {
                    if let Some(session) = sessions.remove(&session_id) {
                        session.scan_priority.cancel();
                    }
                }
                expired
            };
            if expired {
                cancelled.store(true, Ordering::Release);
                crate::shared::sync::lock(&background_statuses).remove(&session_id);
            }
        });
    }
}

async fn prepare_game(
    game: GameConfig,
    progress_reporter: Arc<OnboardingSnapshotProgressReporter>,
    scan_priority: Arc<ScanPriority>,
    cancelled: Arc<AtomicBool>,
    parallelism: NonZeroUsize,
) -> Result<PreparedGame, AppError> {
    let preparation_started = Instant::now();
    tokio::task::spawn_blocking(move || {
        progress_reporter.emit(OnboardingIndexingSnapshotPhase::Metadata, 0, 0, 0, None, true);
        if cancelled.load(Ordering::Acquire) { return Err(AppError::Cancelled); }
        let registration_started = Instant::now();
        let watcher = RawOnboardingWatcher::start(&game.mod_path)?;
        let registration_wall = registration_started.elapsed();
        let discovery_started = Instant::now();
        let on_progress = |progress| progress_reporter.report_discovery(progress);
        let gate = || {
            scan_priority
                .acquire(&game.id)
                .map(|permit| Box::new(permit) as Box<dyn Send>)
        };
        let onboarding = collect_onboarding_disk_discovery_with_parallelism(
            &game.mod_path,
            Some(&on_progress),
            Some(&gate),
            Some(cancelled.as_ref()),
            parallelism,
        )
        .map_err(|error| if cancelled.load(Ordering::Acquire) {
            AppError::Cancelled
        } else { snapshot_error(error) })?;
        log::info!("onboarding preparation timing game_id={} registration_wall_ms={} discovery_wall_ms={} preparation_wall_ms={} census_work_ms={} classification_work_ms={}",
            game.id, registration_wall.as_millis(), discovery_started.elapsed().as_millis(),
            preparation_started.elapsed().as_millis(), onboarding.discovery.timings.census_ms,
            onboarding.discovery.timings.classification_ms);
        Ok::<_, AppError>(PreparedGame { game, discovery: onboarding.discovery, watcher })
    })
    .await?
}

async fn refresh_changed_roots(
    prepared: &mut PreparedGame,
    changed_paths: &[String],
) -> Result<(), AppError> {
    let changed_roots = crate::modules::reconciliation::application::disk_reconcile::path_classifier::collect_changed_roots(
        &prepared.game.mod_path,
        changed_paths,
    );
    if changed_roots.is_empty() {
        return Err(AppError::Internal(
            "Onboarding watcher events did not identify a changed root".to_string(),
        ));
    }
    let mods_path = prepared.game.mod_path.clone();
    let roots_for_scan = changed_roots.clone();
    let refreshed = tokio::task::spawn_blocking(move || {
        let onboarding = collect_scoped_onboarding_disk_discovery(&mods_path, &roots_for_scan)
            .map_err(snapshot_error)?;
        Ok::<_, AppError>(onboarding.discovery)
    })
    .await??;

    // A cross-root identity collision correctly promotes the discovery to a
    // full scan. Otherwise compose the changed roots into the original full
    // projection so the writer can retain full-scan prune semantics.
    if refreshed.scoped {
        let root_keys = changed_roots
            .iter()
            .map(|root| crate::shared::path_key::folder_path_key(root, None))
            .collect::<std::collections::HashSet<_>>();
        prepared
            .discovery
            .projection
            .objects
            .retain(|entry| !root_keys.contains(&entry.folder_path_key));
        prepared
            .discovery
            .projection
            .mods
            .retain(|entry| !root_keys.contains(&entry.object_folder_path_key));
        prepared
            .discovery
            .projection
            .objects
            .extend(refreshed.projection.objects);
        prepared
            .discovery
            .projection
            .mods
            .extend(refreshed.projection.mods);
        prepared.discovery.census = refreshed.census;
        prepared.discovery.scoped = false;
    } else {
        // Scoped discovery already performed a complete scan when cross-root
        // ambiguity was found. Reuse it rather than walking the disk again.
        prepared.discovery = refreshed;
    }

    Ok(())
}

fn paths_contain_unmapped_path(paths: &[String], mods_path: &Path) -> bool {
    paths
        .iter()
        .any(|path| !Path::new(path).starts_with(mods_path))
}

fn paths_include_direct_root_path(
    paths: &[String],
    mods_path: &Path,
    discovery: &DiskScopedDiscovery,
) -> bool {
    paths.iter().any(|path| {
        let path = Path::new(path);
        let Ok(relative) = path.strip_prefix(mods_path) else {
            return false;
        };
        if relative.components().count() != 1 {
            return false;
        }
        if path.is_dir() {
            return false;
        }
        let root_name = relative.to_string_lossy();
        !discovery
            .census
            .entries
            .iter()
            .any(|entry| entry.folder_path.eq_ignore_ascii_case(&root_name))
    })
}

fn snapshot_error(error: DiskProjectionError) -> AppError {
    match error {
        DiskProjectionError::SourceUnavailable(message) => AppError::Io(message),
        DiskProjectionError::Failed(message) => AppError::Internal(message),
    }
}

#[cfg(test)]
#[cfg(test)]
#[path = "../onboarding_performance_tests.rs"]
mod performance_tests;

#[cfg(test)]
mod tests;
