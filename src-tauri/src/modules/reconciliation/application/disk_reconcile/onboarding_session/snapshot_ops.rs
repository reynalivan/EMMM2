use std::collections::HashSet;
use std::num::NonZeroUsize;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use tokio::sync::{oneshot, Notify};

use super::progress::OnboardingSnapshotProgressReporter;
use super::raw_watcher::{RawOnboardingWatcher, RAW_WATCH_SETTLE_TIME};
use super::scan_priority::ScanPriority;
use super::{OnboardingIndexingSessionStore, SESSION_TTL};
use crate::modules::reconciliation::application::disk_reconcile::disk_snapshot::{
    collect_onboarding_disk_discovery_with_parallelism, collect_scoped_onboarding_disk_discovery,
    DiskProjectionError, DiskScopedDiscovery,
};
use crate::modules::reconciliation::application::disk_reconcile::types::OnboardingIndexingSnapshotPhase;
use crate::modules::settings::api::config::GameConfig;
use crate::shared::errors::AppError;

pub(super) struct PendingGame {
    pub(super) prepared: oneshot::Receiver<Result<PreparedGame, AppError>>,
    pub(super) start: Option<oneshot::Sender<()>>,
}

pub(super) struct PreparedGame {
    pub(super) game: GameConfig,
    pub(super) discovery: DiskScopedDiscovery,
    pub(super) watcher: RawOnboardingWatcher,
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
    pub(super) pending: PendingGame,
    pub(super) journal_revision: Option<u64>,
    pub(super) work: OnboardingWorkGuard,
}

pub struct OnboardingWorkGuard {
    pub(super) store: OnboardingIndexingSessionStore,
    pub(super) session_id: String,
    pub(super) cancelled: Arc<AtomicBool>,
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
    pub(super) session_id: String,
    pub(super) game_id: String,
    pub(super) claims: Arc<Mutex<HashSet<(String, String)>>>,
    pub(super) released: Arc<Notify>,
    pub(super) _work: Option<OnboardingWorkGuard>,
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
        coordinator
            .pending_disk_commits()
            .is_ok_and(|pending| pending.iter().all(|operation| operation.game_id != game_id))
    }

    pub fn discovery(&self) -> DiskScopedDiscovery {
        self.prepared.discovery.clone()
    }

    pub async fn observed_changes_during_apply(&self) -> bool {
        tokio::time::sleep(RAW_WATCH_SETTLE_TIME).await;
        match self.prepared.watcher.take_changes() {
            Err(()) => true,
            Ok(paths) => !paths.is_empty(),
        }
    }
}

pub(super) async fn prepare_game(
    game: GameConfig,
    progress_reporter: Arc<OnboardingSnapshotProgressReporter>,
    scan_priority: Arc<ScanPriority>,
    cancelled: Arc<AtomicBool>,
    parallelism: NonZeroUsize,
) -> Result<PreparedGame, AppError> {
    let preparation_started = Instant::now();
    tokio::task::spawn_blocking(move || {
        progress_reporter.emit(OnboardingIndexingSnapshotPhase::Metadata, 0, 0, 0, None, true);
        if cancelled.load(Ordering::Acquire) {
            return Err(AppError::Cancelled);
        }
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
        .map_err(|error| {
            if cancelled.load(Ordering::Acquire) {
                AppError::Cancelled
            } else {
                snapshot_error(error)
            }
        })?;
        log::info!(
            "onboarding preparation timing game_id={} registration_wall_ms={} discovery_wall_ms={} preparation_wall_ms={} census_work_ms={} classification_work_ms={}",
            game.id,
            registration_wall.as_millis(),
            discovery_started.elapsed().as_millis(),
            preparation_started.elapsed().as_millis(),
            onboarding.discovery.timings.census_ms,
            onboarding.discovery.timings.classification_ms
        );
        Ok::<_, AppError>(PreparedGame {
            game,
            discovery: onboarding.discovery,
            watcher,
        })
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
        prepared.discovery = refreshed;
    }

    Ok(())
}

pub(super) fn paths_contain_unmapped_path(paths: &[String], mods_path: &Path) -> bool {
    paths
        .iter()
        .any(|path| !Path::new(path).starts_with(mods_path))
}

pub(super) fn paths_include_direct_root_path(
    paths: &[String],
    mods_path: &Path,
    discovery: &DiskScopedDiscovery,
) -> bool {
    paths.iter().any(|path| {
        let path = Path::new(path);
        let Ok(relative) = path.strip_prefix(mods_path) else {
            return false;
        };
        if relative.components().count() != 1 || path.is_dir() {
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
        DiskProjectionError::Cancelled => AppError::Cancelled,
        DiskProjectionError::Failed(message) => AppError::Internal(message),
    }
}
