use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::modules::reconciliation::application::disk_reconcile::disk_snapshot::{
    OnboardingDiscoveryPhase, OnboardingDiscoveryProgress,
};
use crate::modules::reconciliation::application::disk_reconcile::types::{
    OnboardingIndexingSnapshotPhase, OnboardingIndexingSnapshotProgress,
};

const PROGRESS_EMIT_INTERVAL: Duration = Duration::from_millis(250);

pub(super) struct OnboardingSnapshotProgressReporter {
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
    pub(super) fn new(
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
    pub(super) fn emit(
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

    pub(super) fn report_discovery(&self, progress: OnboardingDiscoveryProgress) {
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
