pub mod rename_confirmation_cmds;
pub mod source_recovery_cmds;

#[cfg(test)]
use rename_confirmation_cmds::checked_resolution_path;
#[cfg(test)]
use source_recovery_cmds::{restart_source_watcher, SourceWatcherScope, SourceWatcherTarget};

use crate::shared::errors::AppError;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{Emitter, Manager, State};

use crate::modules::reconciliation::application::disk_reconcile::orchestrator::InitialRecoveryReadiness;
use crate::modules::reconciliation::application::disk_reconcile::types::{
    DiskReconcileReason, DiskReconcileStatus,
};
use crate::modules::system::api::app::post_apply::RuntimeSyncRequest;

#[derive(Default)]
pub(super) struct OnboardingSnapshotTelemetryState {
    preparation_started_at: Option<Instant>,
}

pub(super) fn onboarding_progress_run_id(session_id: &str, game_id: &str, attempt: u64) -> String {
    if attempt == 0 {
        format!("{session_id}:{game_id}")
    } else {
        format!("{session_id}:{game_id}:{attempt}")
    }
}

pub(super) fn snapshot_rechecking_progress(
    session_id: String,
    game_id: String,
) -> crate::modules::reconciliation::application::disk_reconcile::types::OnboardingIndexingSnapshotProgress{
    crate::modules::reconciliation::application::disk_reconcile::types::OnboardingIndexingSnapshotProgress {
        session_id,
        game_id,
        phase: crate::modules::reconciliation::application::disk_reconcile::types::OnboardingIndexingSnapshotPhase::Rechecking,
        completed_games: 0,
        total_games: 0,
        completed_roots: 0,
        total_roots: 0,
        folders_classified: 0,
        current_root: None,
        elapsed_ms: 0,
    }
}

pub(super) fn record_onboarding_telemetry(
    sink: &Option<crate::modules::system::api::telemetry::TelemetrySink>,
    operation: crate::modules::system::api::telemetry::TelemetryOperation,
    outcome: crate::modules::system::api::telemetry::TelemetryOutcome,
    error_code: crate::modules::system::api::telemetry::TelemetryErrorCode,
    duration: Duration,
) {
    if let Some(sink) = sink {
        sink.try_enqueue(
            [crate::modules::system::api::telemetry::TelemetryEvent::new(
                operation, outcome, error_code,
            )
            .with_duration(duration)],
        );
    }
}

pub(super) fn background_phase_for_reconcile_status(
    status: &DiskReconcileStatus,
) -> crate::modules::reconciliation::application::disk_reconcile::types::OnboardingIndexingBackgroundPhase{
    if status.applied() {
        crate::modules::reconciliation::application::disk_reconcile::types::OnboardingIndexingBackgroundPhase::Ready
    } else {
        crate::modules::reconciliation::application::disk_reconcile::types::OnboardingIndexingBackgroundPhase::NeedsAttention
    }
}

pub(super) struct OnboardingRecoveryGuard<'a> {
    state: &'a crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState,
    game_id: &'a str,
    generation: u64,
    completed: bool,
}

impl<'a> OnboardingRecoveryGuard<'a> {
    fn new(
        state: &'a crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState,
        game_id: &'a str,
    ) -> Self {
        Self {
            state,
            game_id,
            generation: state.mark_initial_recovery_pending(game_id),
            completed: false,
        }
    }

    fn complete_verified(
        &mut self,
        result: &crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileResult,
    ) -> bool {
        self.completed =
            self.state
                .complete_verified_onboarding_recovery(self.game_id, self.generation, result);
        self.completed
    }

    fn complete_unapplied(
        &mut self,
        result: &crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileResult,
    ) {
        self.state.finish_initial_recovery(
            self.game_id,
            self.generation,
            crate::modules::reconciliation::application::disk_reconcile::orchestrator::InitialRecoveryOutcome::Completed(Box::new(result.clone())),
        );
        self.completed = true;
    }
}

impl Drop for OnboardingRecoveryGuard<'_> {
    fn drop(&mut self) {
        if !self.completed {
            self.state.finish_initial_recovery(
                self.game_id,
                self.generation,
                crate::modules::reconciliation::application::disk_reconcile::orchestrator::InitialRecoveryOutcome::Failed(
                    "Onboarding indexing did not complete".to_string(),
                ),
            );
        }
    }
}

pub(super) fn telemetry_outcome_for_error(
    error: &AppError,
) -> crate::modules::system::api::telemetry::TelemetryOutcome {
    if matches!(error, AppError::Cancelled) {
        crate::modules::system::api::telemetry::TelemetryOutcome::Cancelled
    } else {
        crate::modules::system::api::telemetry::TelemetryOutcome::Failed
    }
}

fn should_wait_for_initial_recovery(
    reason: &DiskReconcileReason,
    readiness: InitialRecoveryReadiness,
) -> bool {
    matches!(
        reason,
        DiskReconcileReason::ModsViewEntered | DiskReconcileReason::GameSwitched
    ) && matches!(readiness, InitialRecoveryReadiness::Syncing { .. })
}

fn clean_focus_snapshot(
    mut result: crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileResult,
    reason: DiskReconcileReason,
) -> crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileResult {
    result.reason = reason;
    result.scan_scope =
        crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileScanScope::None;
    result.changed_roots.clear();
    result.objects_changed = false;
    result.folders_changed = false;
    result.collections_changed = false;
    result.runtime_file_changed = false;
    result.thumbnail_roots.clear();
    result.cleared_selection_paths.clear();
    result.path_updates.clear();
    result.collection_reference_impact = Default::default();
    result.change_summary = Default::default();
    result.pending_runtime_effects = Default::default();
    result.warnings.clear();
    result
}

fn manual_reconcile_runtime_request(
    scan_scope: crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileScanScope,
    changed_roots: &[String],
) -> RuntimeSyncRequest {
    if scan_scope
        == crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileScanScope::Full
        || changed_roots.is_empty()
    {
        RuntimeSyncRequest::Full
    } else {
        crate::modules::reconciliation::api::runtime_sync_request_for_roots(changed_roots)
    }
}

pub(super) fn enqueue_runtime_sync_after_manual_reconcile(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    config: &crate::modules::settings::api::config::ConfigService,
    result: &crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileResult,
) {
    if !result.status.applied()
        || (!result.folders_changed && !result.runtime_file_changed)
        || config.get_settings().active_game_id.as_deref() != Some(result.game_id.as_str())
    {
        return;
    }

    let request =
        manual_reconcile_runtime_request(result.scan_scope.clone(), &result.changed_roots);
    match request {
        RuntimeSyncRequest::Full => crate::modules::reconciliation::api::enqueue_runtime_sync(
            app,
            pool,
            &result.game_id,
            crate::modules::reconciliation::api::RuntimeSyncCause::Recovery,
        ),
        request => crate::modules::reconciliation::api::enqueue_runtime_sync_scoped(
            app,
            pool,
            &result.game_id,
            crate::modules::reconciliation::api::RuntimeSyncCause::Recovery,
            request,
        ),
    };
}

#[allow(clippy::too_many_arguments)]
pub(super) struct OnboardingReconcileServices<'a> {
    app: &'a tauri::AppHandle,
    pool: &'a sqlx::SqlitePool,
    config: &'a crate::modules::settings::api::config::ConfigService,
    watcher: &'a crate::modules::workspace::api::scanner::watcher::WatcherState,
    disk_reconcile_state: &'a crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState,
    operation_lock: &'a crate::modules::mutation::coordinator::MutationCoordinator,
    sessions: &'a crate::modules::reconciliation::application::disk_reconcile::onboarding_session::OnboardingIndexingSessionStore,
}

async fn reconcile_onboarding_indexing_game_with_status(
    services: &OnboardingReconcileServices<'_>,
    session_id: &str,
    game_id: &str,
    allow_missing_snapshot_fallback: bool,
) -> Result<
    crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileResult,
    AppError,
> {
    let result = reconcile_onboarding_indexing_game_impl(
        services,
        session_id,
        game_id,
        allow_missing_snapshot_fallback,
    )
    .await;
    if allow_missing_snapshot_fallback && matches!(result, Err(AppError::Cancelled)) {
        return result;
    }
    let phase = match &result {
        Ok(result) => background_phase_for_reconcile_status(&result.status),
        Err(_) => {
            crate::modules::reconciliation::application::disk_reconcile::types::OnboardingIndexingBackgroundPhase::Failed
        }
    };
    if let Err(error) = crate::modules::reconciliation::api::update_onboarding_background_phase(
        services.app,
        services.sessions,
        session_id,
        game_id,
        phase,
    ) {
        log::debug!("Could not update onboarding background indexing status: {error}");
    }
    result
}

#[tauri::command]
#[specta::specta]
#[allow(clippy::too_many_arguments)]
pub async fn reconcile_onboarding_indexing_game(
    app: tauri::AppHandle,
    session_id: String,
    game_id: String,
    pool: State<'_, sqlx::SqlitePool>,
    config: State<'_, crate::modules::settings::api::config::ConfigService>,
    watcher: State<'_, crate::modules::workspace::api::scanner::watcher::WatcherState>,
    disk_reconcile_state: State<
        '_,
        crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState,
    >,
    operation_lock: State<'_, crate::modules::mutation::coordinator::MutationCoordinator>,
    sessions: State<'_, crate::modules::reconciliation::application::disk_reconcile::onboarding_session::OnboardingIndexingSessionStore>,
) -> Result<
    crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileResult,
    AppError,
> {
    let services = OnboardingReconcileServices {
        app: &app,
        pool: pool.inner(),
        config: config.inner(),
        watcher: watcher.inner(),
        disk_reconcile_state: disk_reconcile_state.inner(),
        operation_lock: operation_lock.inner(),
        sessions: sessions.inner(),
    };
    reconcile_onboarding_indexing_game_with_status(&services, &session_id, &game_id, false).await
}

#[tauri::command]
#[specta::specta]
pub async fn continue_onboarding_indexing_in_background(
    app: tauri::AppHandle,
    session_id: String,
    game_ids: Vec<String>,
    pool: State<'_, sqlx::SqlitePool>,
    sessions: State<'_, crate::modules::reconciliation::application::disk_reconcile::onboarding_session::OnboardingIndexingSessionStore>,
) -> Result<(), AppError> {
    sessions.mark_background_started(&session_id, &game_ids)?;
    if let Err(error) =
        persist_pending_background_games(pool.inner(), sessions.inner(), &session_id, &game_ids)
            .await
    {
        let _ = sessions.cancel(&session_id);
        return Err(error);
    }
    let worker_app = app.clone();
    let worker_sessions = sessions.inner().clone();
    tokio::spawn(async move {
        for game_id in game_ids {
            let mut retried_activation_claim = false;
            loop {
                worker_sessions
                    .wait_for_activation_claim(&session_id, &game_id)
                    .await;
                if worker_sessions.background_game_is_ready(&session_id, &game_id) {
                    break;
                }
                let pool = worker_app.state::<sqlx::SqlitePool>();
                let config =
                    worker_app.state::<crate::modules::settings::api::config::ConfigService>();
                let watcher = worker_app
                    .state::<crate::modules::workspace::api::scanner::watcher::WatcherState>(
                );
                let disk_reconcile_state = worker_app.state::<
                    crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState,
                >();
                let operation_lock = worker_app
                    .state::<crate::modules::mutation::coordinator::MutationCoordinator>(
                );
                let services = OnboardingReconcileServices {
                    app: &worker_app,
                    pool: pool.inner(),
                    config: config.inner(),
                    watcher: watcher.inner(),
                    disk_reconcile_state: disk_reconcile_state.inner(),
                    operation_lock: operation_lock.inner(),
                    sessions: &worker_sessions,
                };
                match reconcile_onboarding_indexing_game_with_status(
                    &services,
                    &session_id,
                    &game_id,
                    true,
                )
                .await
                {
                    Ok(result) if result.status.applied() => {
                        if let Err(error) = crate::modules::reconciliation::application::disk_reconcile::onboarding_recovery::remove_pending_game_id(
                            pool.inner(),
                            &game_id,
                        )
                        .await
                        {
                            log::warn!(
                                "Could not clear completed background onboarding game {game_id}: {error}"
                            );
                        }
                    }
                    Ok(result) => {
                        log::warn!(
                            "Background onboarding indexing needs attention for game {game_id}: {:?}",
                            result.status
                        );
                    }
                    Err(AppError::Cancelled) if !retried_activation_claim => {
                        retried_activation_claim = true;
                        continue;
                    }
                    Err(error) => {
                        log::warn!(
                            "Background onboarding indexing failed for game {game_id}: {error}"
                        );
                    }
                }
                break;
            }
        }
    });
    Ok(())
}

async fn persist_pending_background_games(
    pool: &sqlx::SqlitePool,
    sessions: &crate::modules::reconciliation::application::disk_reconcile::onboarding_session::OnboardingIndexingSessionStore,
    session_id: &str,
    game_ids: &[String],
) -> Result<(), AppError> {
    use crate::modules::reconciliation::application::disk_reconcile::onboarding_recovery::{
        remove_pending_game_id, replace_pending_game_ids,
    };

    replace_pending_game_ids(pool, game_ids).await?;
    // Activation can finish before or during the durable write. Recheck only
    // after persistence so an already-ready game is never resurrected.
    for game_id in game_ids {
        if sessions.background_game_is_ready(session_id, game_id) {
            remove_pending_game_id(pool, game_id).await?;
        }
    }
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn get_onboarding_indexing_background_status(
    sessions: State<'_, crate::modules::reconciliation::application::disk_reconcile::onboarding_session::OnboardingIndexingSessionStore>,
) -> Result<
    Vec<crate::modules::reconciliation::application::disk_reconcile::types::OnboardingIndexingBackgroundStatus>,
    AppError,
>{
    Ok(sessions.background_statuses())
}

#[tauri::command]
#[specta::specta]
#[allow(clippy::too_many_arguments)] // Tauri command boundary keeps the existing IPC payload stable.
pub async fn reconcile_disk_state_cmd(
    app: tauri::AppHandle,
    game_id: String,
    reason: crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileReason,
    changed_paths: Option<Vec<String>>,
    force_full: Option<bool>,
    pool: State<'_, sqlx::SqlitePool>,
    config: State<'_, crate::modules::settings::api::config::ConfigService>,
    watcher: State<'_, crate::modules::workspace::api::scanner::watcher::WatcherState>,
    disk_reconcile_state: State<
        '_,
        crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState,
    >,
    operation_lock: State<'_, crate::modules::mutation::coordinator::MutationCoordinator>,
) -> Result<
    crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileResult,
    AppError,
> {
    let diagnostics_enabled = config.get_settings().diagnostics.telemetry_enabled;
    let started_at = std::time::Instant::now();
    let telemetry = app
        .state::<crate::modules::system::api::telemetry::TelemetryStore>()
        .inner()
        .capture();
    // Opening Mods can race the workspace query which starts initial recovery.
    // Reuse that single pass instead of queueing a second full scan behind it.
    if should_wait_for_initial_recovery(
        &reason,
        disk_reconcile_state.initial_recovery_readiness(&game_id),
    ) {
        return match crate::modules::reconciliation::application::disk_reconcile::emit::ensure_initial_disk_recovery(
            &app,
            pool.inner(),
            disk_reconcile_state.inner(),
            &game_id,
        )
        .await
        {
            crate::modules::reconciliation::application::disk_reconcile::orchestrator::InitialRecoveryOutcome::Completed(
                result,
            ) => Ok(*result),
            crate::modules::reconciliation::application::disk_reconcile::orchestrator::InitialRecoveryOutcome::Failed(
                error,
            ) => Err(AppError::Io(error)),
        };
    }
    if matches!(
        &reason,
        DiskReconcileReason::ModsViewEntered | DiskReconcileReason::WindowRefocused
    ) && force_full != Some(true)
        && changed_paths.as_ref().is_none_or(Vec::is_empty)
        && matches!(
            disk_reconcile_state.initial_recovery_readiness(&game_id),
            InitialRecoveryReadiness::Ready { .. }
        )
    {
        if let Some(_guard) = operation_lock.inner_lock().try_acquire_for_reconcile() {
            if !operation_lock.has_pending_disk_commit_for_game(&game_id)? {
                if let Some(mods_root) = config.mods_root_for(&game_id) {
                    if let Some(session) = watcher.current_session_for_root(&mods_root) {
                        if watcher.suppressor.pending_repair(&session).is_none() {
                            if let Some(result) = disk_reconcile_state.clean_authoritative_result(
                                &game_id,
                                &mods_root,
                                session.generation(),
                            ) {
                                if watcher.is_current_session(&session)
                                    && watcher.suppressor.pending_repair(&session).is_none()
                                {
                                    return Ok(clean_focus_snapshot(result, reason));
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    let progress_reporter = std::sync::Arc::new(
        crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileProgressReporter::new(
            app.clone(),
            game_id.clone(),
            reason.clone(),
        ),
    );
    let mods_root = config
        .mods_root_for(&game_id)
        .ok_or_else(|| AppError::NotFound("Game mods path not found".to_string()))?;
    let result = crate::modules::reconciliation::application::disk_reconcile::orchestrator::reconcile_disk_state_with_authority(
        crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileContext {
            pool: pool.inner(),
            config: config.inner(),
            state: disk_reconcile_state.inner(),
            watcher_suppressor: watcher.suppressor.clone(),
            operation_lock: operation_lock.inner().inner_lock(),
            progress_reporter: Some(progress_reporter),
        },
        crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileRequest::manual(
            game_id,
            reason,
            changed_paths.unwrap_or_default(),
            force_full.unwrap_or(false),
        )
        .defer_overlay_sync(),
        watcher.inner(),
        &mods_root,
    )
    .await;
    if let Ok(reconcile) = &result {
        // `reconcile_disk_state` has returned, so its game and operation
        // guards are gone before a reconstructible runtime refresh is queued.
        enqueue_runtime_sync_after_manual_reconcile(&app, pool.inner(), config.inner(), reconcile);
    }
    if diagnostics_enabled && result.is_ok() {
        let event = crate::modules::system::api::telemetry::TelemetryEvent::new(
            crate::modules::system::api::telemetry::TelemetryOperation::Reconcile,
            crate::modules::system::api::telemetry::TelemetryOutcome::Success,
            crate::modules::system::api::telemetry::TelemetryErrorCode::None,
        )
        .with_duration(started_at.elapsed());
        let _ = telemetry
            .record_rollup(env!("CARGO_PKG_VERSION"), event, chrono::Utc::now())
            .await;
    }
    result
}

#[tauri::command]
#[specta::specta]
pub async fn begin_onboarding_indexing(
    app: tauri::AppHandle,
    game_ids: Vec<String>,
    config: State<'_, crate::modules::settings::api::config::ConfigService>,
    sessions: State<'_, crate::modules::reconciliation::application::disk_reconcile::onboarding_session::OnboardingIndexingSessionStore>,
    operation_lock: State<'_, crate::modules::mutation::coordinator::MutationCoordinator>,
) -> Result<
    crate::modules::reconciliation::application::disk_reconcile::types::OnboardingIndexingSession,
    AppError,
> {
    let configured_games = config.get_settings().games;
    let requested_games = game_ids
        .iter()
        .map(|game_id| {
            configured_games
                .iter()
                .find(|game| game.id == *game_id)
                .cloned()
                .ok_or_else(|| AppError::NotFound(format!("Game '{game_id}' not found")))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let progress_app = app.clone();
    let progress_sessions = sessions.inner().clone();
    let diagnostics_enabled = config.get_settings().diagnostics.telemetry_enabled;
    let telemetry_sink = diagnostics_enabled
        .then(|| {
            app.try_state::<crate::modules::system::api::telemetry::TelemetrySink>()
                .map(|sink| sink.inner().capture())
        })
        .flatten();
    let phase_state = Arc::new(Mutex::new(HashMap::<
        String,
        OnboardingSnapshotTelemetryState,
    >::new()));
    let prepare_started_at = Instant::now();
    let progress_telemetry_sink = telemetry_sink.clone();
    let progress_phase_state = Arc::clone(&phase_state);
    let result = sessions
        .begin_with_progress_at_revision(
            requested_games,
            operation_lock.current_journal_revision().ok(),
            move |progress| {
            if let Some(status) = progress_sessions.record_snapshot_progress(&progress) {
                if let Err(error) =
                    progress_app.emit("onboarding_indexing:background_status", status)
                {
                    log::debug!("Could not emit onboarding background indexing status: {error}");
                }
            }
            if let Some(sink) = &progress_telemetry_sink {
                let event = {
                    let mut state = crate::shared::sync::lock(&progress_phase_state);
                    let game_state = state.entry(progress.game_id.clone()).or_default();
                    match progress.phase {
                        crate::modules::reconciliation::application::disk_reconcile::types::OnboardingIndexingSnapshotPhase::Metadata
                            if game_state.preparation_started_at.is_none() => {
                                game_state.preparation_started_at = Some(Instant::now());
                                None
                            }
                        crate::modules::reconciliation::application::disk_reconcile::types::OnboardingIndexingSnapshotPhase::Ready => {
                            game_state.preparation_started_at.take().map(|started_at| {
                                crate::modules::system::api::telemetry::TelemetryEvent::new(
                                    crate::modules::system::api::telemetry::TelemetryOperation::OnboardingPreparation,
                                    crate::modules::system::api::telemetry::TelemetryOutcome::Success,
                                    crate::modules::system::api::telemetry::TelemetryErrorCode::None,
                                )
                                .with_duration(started_at.elapsed())
                            })
                        }
                        _ => None,
                    }
                };
                if let Some(event) = event {
                    sink.try_enqueue([event]);
                }
            }
            if let Err(error) = progress_app.emit("onboarding_indexing:snapshot_progress", progress)
            {
                log::debug!("Could not emit onboarding snapshot progress: {error}");
            }
            },
        )
        .await;
    if let (Some(sink), Err(error)) = (&telemetry_sink, &result) {
        let duration = {
            let state = crate::shared::sync::lock(&phase_state);
            state
                .values()
                .filter_map(|game_state| game_state.preparation_started_at)
                .max()
                .map(|started_at| started_at.elapsed())
                .unwrap_or_else(|| prepare_started_at.elapsed())
        };
        sink.try_enqueue(
            [crate::modules::system::api::telemetry::TelemetryEvent::new(
                crate::modules::system::api::telemetry::TelemetryOperation::OnboardingPreparation,
                telemetry_outcome_for_error(error),
                crate::modules::system::api::telemetry::TelemetryErrorCode::from_app_error(error),
            )
            .with_duration(duration)],
        );
    }
    result
}

mod onboarding_recheck;
#[cfg(test)]
use onboarding_recheck::ensure_onboarding_handoff_if_applied;
use onboarding_recheck::reconcile_onboarding_indexing_game_impl;

#[tauri::command]
#[specta::specta]
pub async fn cancel_onboarding_indexing(
    session_id: String,
    sessions: State<'_, crate::modules::reconciliation::application::disk_reconcile::onboarding_session::OnboardingIndexingSessionStore>,
) -> Result<(), AppError> {
    sessions.cancel(&session_id)
}

#[cfg(test)]
mod tests;
