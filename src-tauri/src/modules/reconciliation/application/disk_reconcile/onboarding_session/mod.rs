//! Short-lived disk snapshots used by the onboarding indexer.
//!
//! The session watcher starts before the initial scan. A clean session can
//! therefore project the captured discovery directly; any uncertain watcher
//! state falls back to the normal full reconcile path.

mod progress;
mod raw_watcher;
mod scan_priority;
mod snapshot_ops;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::sync::{oneshot, Notify};
use uuid::Uuid;

use progress::OnboardingSnapshotProgressReporter;
#[cfg(test)]
use raw_watcher::RawOnboardingWatcher;
#[cfg(test)]
use scan_priority::ScanPermit;
use scan_priority::ScanPriority;
#[cfg(test)]
use snapshot_ops::paths_contain_unmapped_path;
use snapshot_ops::{prepare_game, PendingGame};
pub use snapshot_ops::{
    ActivationClaimGuard, ClaimedOnboardingSnapshot, ConsumedOnboardingSnapshot,
    OnboardingSnapshotLease, OnboardingWorkGuard,
};
#[cfg(test)]
use std::path::Path;

use crate::modules::reconciliation::application::disk_reconcile::disk_snapshot::ONBOARDING_ROOT_PARALLELISM;
#[cfg(test)]
use crate::modules::reconciliation::application::disk_reconcile::disk_snapshot::{
    collect_onboarding_disk_discovery_with_parallelism, DiskProjectionError, DiskScopedDiscovery,
    OnboardingDiscoveryPhase, OnboardingDiscoveryProgress,
};
use crate::modules::reconciliation::application::disk_reconcile::types::{
    OnboardingIndexingBackgroundGameStatus, OnboardingIndexingBackgroundPhase,
    OnboardingIndexingBackgroundStatus, OnboardingIndexingSession, OnboardingIndexingSnapshotPhase,
    OnboardingIndexingSnapshotProgress,
};
use crate::modules::settings::api::config::GameConfig;
use crate::shared::errors::AppError;

pub(super) const SESSION_TTL: Duration = Duration::from_secs(15 * 60);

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

impl OnboardingSession {
    fn is_expired(&self, ttl: Duration) -> bool {
        !self.background_started && self.active_work == 0 && self.created_at.elapsed() >= ttl
    }
}

impl OnboardingIndexingSessionStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn hold_for_application(&self, session_id: &str) -> Option<OnboardingWorkGuard> {
        let mut sessions = crate::shared::sync::lock(&self.sessions);
        let session = sessions.get_mut(session_id)?;
        if session.is_expired(SESSION_TTL) {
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

    fn apply_background_phase_in_status(
        &self,
        status: &mut OnboardingIndexingBackgroundStatus,
        game_id: &str,
        phase: OnboardingIndexingBackgroundPhase,
    ) -> Option<OnboardingIndexingBackgroundStatus> {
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
        self.apply_background_phase_in_status(status, game_id, phase)
            .ok_or_else(|| {
                AppError::NotFound(format!(
                    "Game '{game_id}' is not available in this onboarding indexing session"
                ))
            })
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
        self.apply_background_phase_in_status(status, game_id, phase)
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
            let expired = sessions
                .get(session_id)
                .is_some_and(|session| session.is_expired(SESSION_TTL));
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
            let expired = session.is_expired(SESSION_TTL);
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
                let expired = sessions
                    .get(&session_id)
                    .is_some_and(|session| session.is_expired(delay));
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

pub(crate) fn update_onboarding_background_phase(
    app: &tauri::AppHandle,
    sessions: &OnboardingIndexingSessionStore,
    session_id: &str,
    game_id: &str,
    phase: OnboardingIndexingBackgroundPhase,
) -> Result<(), AppError> {
    use tauri::Emitter;
    let status = sessions.set_background_phase(session_id, game_id, phase)?;
    if let Err(error) = app.emit("onboarding_indexing:background_status", status) {
        log::debug!("Could not emit onboarding background indexing status: {error}");
    }
    Ok(())
}

#[cfg(test)]
#[path = "../onboarding_performance_tests.rs"]
mod performance_tests;

#[cfg(test)]
mod tests;
